//! Runs programs with a stand-in for the outside world.

use loveletter::labels::Labels;
use loveletter::project::Project;
use loveletter::run::interpreter::{self, Stop};
use loveletter::run::outside::{Conversation, Outside, Reply, Request};
use loveletter::run::{self, Run};
use loveletter::syntax;
use serde_json::{Map, Value as Json, json};
use std::fs::{self, File};
use std::path::Path;

/// Creates a fresh agent folder with one program in it.
fn project(name: &str, program: &str) -> Project {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    fs::copy("tests/tools.letter", folder.join("tools.letter")).unwrap();
    fs::write(folder.join(format!("{name}.letter")), program).unwrap();
    load(&folder)
}

fn load(folder: &Path) -> Project {
    match Project::load(folder) {
        Ok(project) => project,
        Err(_) => panic!("{} should load", folder.display()),
    }
}

fn inputs(json: Json) -> Map<String, Json> {
    json.as_object().unwrap().clone()
}

/// What a run returned, or the message it failed with.
fn outcome(run: &Run) -> String {
    match &run.result {
        Ok(output) => output.as_ref().map_or("nothing".into(), |v| v.to_string()),
        Err(Stop::Failed(problem)) => problem.message.clone(),
        Err(Stop::Paused(problem)) => format!("paused: {}", problem.message),
        Err(Stop::Waiting) => "waiting".to_string(),
    }
}

fn start(project: &Project, json: Json, outside: &mut dyn Outside) -> Run {
    run::start(project, inputs(json), true, outside).unwrap()
}

fn nothing_outside(request: &Request) -> Reply {
    panic!("nothing should be needed from outside, but got {request:?}")
}

/// Runs a program that needs nothing from outside.
fn run_alone(name: &str, program: &str) -> String {
    let project = project(name, program);
    outcome(&start(&project, json!({}), &mut nothing_outside))
}

#[test]
fn works_out_expressions() {
    let cases = [
        ("1 + 2 * 3", "7"),
        ("(1 + 2) * 3", "9"),
        ("10 - 2 - 3", "5"),
        ("1 / 4", "0.25"),
        ("-2 * -3", "6"),
        ("0.1 + 0.2", "0.30000000000000004"),
        ("2 > 1 and 2 >= 2 and 1 < 2 and 1 <= 1", "true"),
        ("not 1 == 2", "true"),
        ("\"a\" != \"a\"", "false"),
        ("true or 1 / 0 == 1", "true"),
        ("false and 1 / 0 == 1", "false"),
        ("false or true", "true"),
        ("[1] + [2, 3]", "[1,2,3]"),
        ("\"say \\\"hi\\\" \\{ok\\}\"", "say \"hi\" {ok}"),
        ("1 / 0 == 1", "this doesn't give a usable number"),
    ];
    for (expression, expected) in cases {
        let program =
            format!("agent expressions() -> Text:\n    x = {expression}\n    return \"{{x}}\"\n");
        assert_eq!(run_alone("expressions", &program), expected, "{expression}");
    }
}

#[test]
fn follows_control_flow() {
    let program = r#"
agent control() -> List[Text]:
    found = []
    for n in [1, 2, 3, 4]:
        found = found + [describe(n)]
    quiet()
    return found

agent describe(n: Number) -> Text:
    if n == 1:
        return "one"
    elif n == 2:
        word = "two"
    else:
        for m in [3, 4]:
            if m == n:
                return "found {m}"
        word = "other"
    return word

agent quiet():
    return
"#;
    let expected = r#"["one","two","found 3","found 4"]"#;
    assert_eq!(run_alone("control", program), expected);
}

const NEWS: &str = r#"
record Draft:
    title: Text
    lines: List[Text]

agent news(to: Text) -> Text:
    allow web.read, email.send
    page = web.read(url: "example.com")
    draft = ask "Shorten {page}" -> Draft
    email.send(to: to, body: "{draft.title}: {draft.lines}") with approval
    return "Sent"
"#;

/// Answers every request, and keeps a list of them. `approval` is what the
/// person says, or `None` if nobody is there.
fn world(seen: &mut Vec<Json>, approval: Option<bool>) -> impl FnMut(&Request) -> Reply {
    move |request| {
        seen.push(request.to_json());
        match request {
            Request::AskModel { .. } => {
                Reply::Ready(json!({"answer": {"title": "Bees", "lines": ["Buzz"]}}))
            }
            Request::UseTool { tool, .. } => Reply::Ready(json!(format!("{tool} result"))),
            Request::Approve { .. } => Reply::from_person(approval),
        }
    }
}

fn start_news(name: &str, seen: &mut Vec<Json>, approval: Option<bool>) -> (Project, Run) {
    let program = NEWS.replace("agent news", &format!("agent {name}"));
    let project = project(name, &program);
    let to = json!({"to": "ana@example.com"});
    let run = start(&project, to, &mut world(seen, approval));
    (project, run)
}

fn email() -> Json {
    json!({"to": "ana@example.com", "body": "Bees: [\"Buzz\"]"})
}

#[test]
fn approval_shows_exactly_what_runs() {
    let mut seen = Vec::new();
    let (_, run) = start_news("approved", &mut seen, Some(true));
    assert_eq!(outcome(&run), "Sent");
    assert_eq!(seen[1]["ask"], "Shorten web.read result");
    assert_eq!(seen[2], json!({"approve": "email.send", "inputs": email()}));
    assert_eq!(seen[3], json!({"use": "email.send", "inputs": email()}));
}

#[test]
fn a_no_stops_the_run() {
    let mut seen = Vec::new();
    let (_, run) = start_news("refused", &mut seen, Some(false));
    assert!(outcome(&run).contains("wasn't approved"));
    assert!(!seen.iter().any(|request| request["use"] == "email.send"));
}

#[test]
fn a_waiting_run_continues_without_repeating_anything() {
    let mut seen = Vec::new();
    let (project, run) = start_news("waits", &mut seen, None);
    assert_eq!(outcome(&run), "waiting");

    // Still nobody there. Only the approval is asked for again.
    let mut seen = Vec::new();
    let run = run::resume(&project, &run.log, &mut world(&mut seen, None)).unwrap();
    assert_eq!(outcome(&run), "waiting");
    assert_eq!(seen.len(), 1);

    let mut seen = Vec::new();
    let run = run::resume(&project, &run.log, &mut world(&mut seen, Some(true))).unwrap();
    assert_eq!(outcome(&run), "Sent");
    assert_eq!(
        seen,
        [
            json!({"approve": "email.send", "inputs": email()}),
            json!({"use": "email.send", "inputs": email()}),
        ]
    );

    let error = run::resume(&project, &run.log, &mut nothing_outside).err();
    assert_eq!(error.unwrap(), "this run has already finished");
}

/// Keeps the first lines of a log, as if the run had crashed there.
fn crash_after(log: &Path, lines: usize, extra: &str) {
    let text = fs::read_to_string(log).unwrap();
    let kept: String = text.split_inclusive('\n').take(lines).collect();
    fs::write(log, kept + extra).unwrap();
}

#[test]
fn a_crash_never_repeats_a_risky_tool() {
    let (project, run) = start_news("risky_crash", &mut Vec::new(), Some(true));
    // start, then a request and a reply for each of: read, ask, approve. The
    // eighth line is the request to send, and its reply is lost.
    crash_after(&run.log, 8, "");
    let run = run::resume(&project, &run.log, &mut nothing_outside).unwrap();
    assert!(outcome(&run).contains("may or may not have finished"));
}

#[test]
fn a_crash_repeats_a_harmless_request() {
    let (project, run) = start_news("harmless_crash", &mut Vec::new(), Some(true));
    crash_after(&run.log, 4, r#"{"reply": {"answer": {"title": "Be"#);
    let mut seen = Vec::new();
    let run = run::resume(&project, &run.log, &mut world(&mut seen, Some(true))).unwrap();
    assert_eq!(outcome(&run), "Sent");
    assert_eq!(seen[0]["ask"], "Shorten web.read result");
    assert_eq!(seen.len(), 3);
    // The half line is gone, so every line can still be read.
    for line in fs::read_to_string(&run.log).unwrap().lines() {
        serde_json::from_str::<Json>(line).unwrap();
    }
}

#[test]
fn a_changed_program_cannot_continue_an_old_run() {
    let (project, run) = start_news("changed", &mut Vec::new(), None);
    let program = fs::read_to_string(&project.path).unwrap();
    fs::write(&project.path, program.replace("Shorten", "Expand")).unwrap();
    let project = load(project.folder());
    let run = run::resume(&project, &run.log, &mut nothing_outside).unwrap();
    assert!(outcome(&run).contains("the program has changed"));
}

#[test]
fn a_run_cannot_continue_in_two_places() {
    let (project, run) = start_news("twice", &mut Vec::new(), None);
    let elsewhere = File::open(&run.log).unwrap();
    elsewhere.lock().unwrap();
    let error = run::resume(&project, &run.log, &mut nothing_outside).err();
    assert!(error.unwrap().contains("already going"));
}

#[test]
fn logs_stay_out_of_git() {
    let (_, run) = start_news("ignored", &mut Vec::new(), None);
    let ignore = fs::read_to_string(run.log.with_file_name(".gitignore"));
    assert_eq!(ignore.unwrap(), "*\n");
}

#[test]
fn an_answer_has_to_fit_its_type() {
    let program = "agent count() -> List[Number]:\n    return ask \"Count\" -> List[Number]\n";
    let project = project("count", program);
    let mut asked = 0;
    let mut answer = |_: &Request| {
        asked += 1;
        Reply::Ready(json!({"answer": [1, "two"]}))
    };
    let run = start(&project, json!({}), &mut answer);
    assert!(outcome(&run).contains(r#"expected Number, but got "two""#));
    assert_eq!(asked, 3);

    let mut replies = vec![
        json!({"answer": [1, 2]}),
        json!({"no_answer": "it's empty"}),
        json!({"answer": "one"}),
    ];
    let mut answer = |_: &Request| Reply::Ready(replies.pop().unwrap());
    assert_eq!(outcome(&start(&project, json!({}), &mut answer)), "[1,2]");
}

const FACTS: &str = r#"
agent facts() -> Text:
    allow web.search, web.read
    return ask "Find a fact":
        tools: web.search, web.read
        max_steps: 3
"#;

/// A model's reply that uses tools.
fn uses(tools: &[(&str, Json)]) -> Json {
    let uses = tools
        .iter()
        .enumerate()
        .map(|(i, (tool, inputs))| json!({"id": format!("id{i}"), "tool": tool, "inputs": inputs}));
    json!({"use": uses.collect::<Vec<_>>(), "message": {"tools": tools.len()}})
}

/// Answers model requests from a list, and keeps each conversation it saw.
fn model(
    replies: Vec<Json>,
    seen: &mut Vec<Conversation>,
    used: &mut Vec<Json>,
) -> impl FnMut(&Request) -> Reply {
    let mut replies = replies.into_iter();
    move |request| match request {
        Request::AskModel { conversation, .. } => {
            seen.push(conversation.clone());
            replies.next().map_or(
                Reply::Paused {
                    message: "no internet".into(),
                    fix: "wait".into(),
                },
                Reply::Ready,
            )
        }
        Request::UseTool { tool, .. } => {
            used.push(request.to_json());
            Reply::Ready(match tool.as_str() {
                "web.read" => json!({"error": "page not found"}),
                _ => json!(format!("{tool} result")),
            })
        }
        Request::Approve { .. } => panic!("nothing here needs approval"),
    }
}

#[test]
fn a_model_can_use_the_tools_it_was_given() {
    let project = project("facts", FACTS);
    let (mut seen, mut used) = (Vec::new(), Vec::new());
    let replies = vec![
        uses(&[
            ("web.search", json!({"query": "bees"})),
            ("web.read", json!({"url": "bees.com"})),
        ]),
        uses(&[
            ("email.send", json!({"to": "eve"})),
            ("web.search", json!("bees")),
        ]),
        json!({"answer": "Bees dance."}),
    ];
    let run = start(
        &project,
        json!({}),
        &mut model(replies, &mut seen, &mut used),
    );
    assert_eq!(outcome(&run), "Bees dance.");

    // A tool that wasn't offered never runs, even if the agent has others.
    let expected = [
        json!({"use": "web.search", "inputs": {"query": "bees"}}),
        json!({"use": "web.read", "inputs": {"url": "bees.com"}}),
    ];
    assert_eq!(used, expected);

    let results = |turn: usize| -> Vec<(&str, &str, bool)> {
        let results = seen[2].turns[turn].results.iter();
        results
            .map(|r| (r.id.as_str(), r.text.as_str(), r.failed))
            .collect()
    };
    assert_eq!(
        results(0),
        [
            ("id0", "web.search result", false),
            ("id1", "page not found", true)
        ]
    );
    assert_eq!(
        results(1),
        [
            ("id0", "there's no tool called email.send", true),
            ("id1", "the inputs have to be an object", true)
        ]
    );
    // Each step sees everything the step before it saw.
    assert_eq!(seen[1].turns[..], seen[2].turns[..1]);
    assert_eq!(seen[1].turns[0].message, json!({"tools": 2}));
}

#[test]
fn a_model_that_never_answers_is_stopped() {
    let search = || uses(&[("web.search", json!({"query": "bees"}))]);
    let cases = [
        (FACTS.to_string(), vec![search(), search(), search()], 3, 2),
        // Without tools there's no `max_steps`, but there's still a limit.
        (
            "agent facts() -> Text:\n    return ask \"Hi\"\n".to_string(),
            vec![search(), search(), search(), search()],
            3,
            0,
        ),
    ];
    for (program, replies, asked, tools) in cases {
        let project = project("facts_forever", &program.replace("facts", "facts_forever"));
        let (mut seen, mut used) = (Vec::new(), Vec::new());
        let run = start(
            &project,
            json!({}),
            &mut model(replies, &mut seen, &mut used),
        );
        let message = outcome(&run);
        assert!(message.contains("used all 3 steps"), "{message}");
        // Nobody would read what the last step's tools return, so they don't run.
        assert_eq!((seen.len(), used.len()), (asked, tools), "{program}");
    }
}

/// Steps left over for tools aren't spent on asking for the same answer again.
#[test]
fn unusable_answers_have_their_own_limit() {
    let program = FACTS.replace("facts", "facts_unusable");
    let program = program.replace("max_steps: 3", "max_steps: 10");
    let project = project("facts_unusable", &program);
    let (mut seen, mut used) = (Vec::new(), Vec::new());
    let replies = vec![json!({"no_answer": "it's empty"}); 10];
    let run = start(
        &project,
        json!({}),
        &mut model(replies, &mut seen, &mut used),
    );
    let message = outcome(&run);
    assert!(message.contains("can't be used: it's empty"), "{message}");
    assert_eq!(seen.len(), 3);
}

/// Losing the connection halfway through an `ask` doesn't lose the work.
#[test]
fn an_ask_continues_from_the_middle() {
    let program = FACTS.replace("facts", "facts_paused");
    let project = project("facts_paused", &program);
    let (mut seen, mut used) = (Vec::new(), Vec::new());
    let replies = vec![uses(&[("web.search", json!({"query": "bees"}))])];
    let run = start(
        &project,
        json!({}),
        &mut model(replies, &mut seen, &mut used),
    );
    assert_eq!(outcome(&run), "paused: no internet");
    let before = seen.last().unwrap().clone();

    let (mut seen, mut used) = (Vec::new(), Vec::new());
    let replies = vec![json!({"answer": "Bees dance."})];
    let mut outside = model(replies, &mut seen, &mut used);
    let run = run::resume(&project, &run.log, &mut outside).unwrap();
    drop(outside);
    assert_eq!(outcome(&run), "Bees dance.");
    assert_eq!(seen, [before]);
    assert!(used.is_empty());
}

#[test]
fn a_failed_tool_stops_the_run() {
    let program = "agent reads() -> Text:\n    allow web.read\n    return web.read(url: \"a\")\n";
    let project = project("reads", program);
    let run = start(
        &project,
        json!({}),
        &mut model(vec![], &mut vec![], &mut vec![]),
    );
    assert_eq!(outcome(&run), "`web.read` failed: page not found");
}

#[test]
fn a_log_says_whether_its_run_was_fake() {
    let project = project("rehearsal", "agent rehearsal():\n    return\n");
    for fake in [true, false] {
        let run = run::start(&project, Map::new(), fake, &mut nothing_outside).unwrap();
        assert_eq!(run::started(&run.log).unwrap().fake, fake);
    }
}

#[test]
fn inputs_have_to_match() {
    let project = project("takes", "agent takes(n: Number):\n    return\n");
    let cases = [
        (json!({}), "the input `n` is missing"),
        (json!({"n": "1"}), "`n`: expected Number, but got \"1\""),
        (json!({"n": 1, "m": 2}), "`takes` has no input called `m`"),
    ];
    for (json, expected) in cases {
        let error = run::start(&project, inputs(json), true, &mut nothing_outside).err();
        assert_eq!(error.unwrap(), expected);
    }
}

#[test]
fn trusts_lines_after_an_untrusted_block() {
    let program = r#"
agent after(to: Text):
    allow web.read, email.send
    if web.read(url: "a") == "web.read result":
        x = 1
    for y in [web.read(url: "a")]:
        x = 1
    email.send(to: to)
"#;
    let project = project("after", program);
    let mut seen = Vec::new();
    let to = json!({"to": "ana@example.com"});
    let run = start(&project, to, &mut world(&mut seen, None));
    assert_eq!(outcome(&run), "nothing");
}

/// Runs programs the checker would refuse, to test the second safety net.
#[test]
fn stops_unsafe_programs_even_without_the_checker() {
    let labels = fs::read_to_string("tests/tools.letter").unwrap();
    let labels = Labels::parse(&labels).unwrap();
    let programs = [
        "email.send(to: \"a\", body: web.read(url: \"b\"))",
        "x = ask \"Shorten {x}\"\n    email.send(to: x)",
        "bank.pay(to: \"a\")",
        "if web.read(url: \"b\") == \"yes\":\n        email.send(to: \"a\")",
        "for x in [web.read(url: \"b\")]:\n        email.send(to: \"a\")",
        "x = web.read(url: \"b\") == \"yes\" and send()",
        "x = ask \"Hi\":\n        tools: email.send\n        max_steps: 1",
        "x = ask \"Hi\":\n        tools: web.search\n        max_steps: 1",
    ];
    for body in programs {
        let text = format!(
            "agent unsafe():\n    allow web.read, email.send\n    x = web.read(url: \"a\")\n    {body}\n\n\
             agent send() -> Bool:\n    allow email.send\n    email.send(to: \"a\")\n    return true\n"
        );
        let program = syntax::parse(&text).unwrap_or_else(|p| panic!("{}\n{text}", p.message));
        let agent = program.agent("unsafe").unwrap();
        let mut outside = |request: &Request| match request {
            Request::UseTool { risky: true, .. } => panic!("used a risky tool in:\n{text}"),
            Request::AskModel { .. } => Reply::Ready(json!({"answer": "yes"})),
            _ => Reply::Ready(json!("yes")),
        };
        match interpreter::run(&program, &labels, agent, vec![], &mut outside) {
            Err(Stop::Failed(problem)) => assert!(problem.message.contains("safety rule")),
            _ => panic!("should have stopped:\n{text}"),
        }
    }
}
