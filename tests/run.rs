//! Runs programs with a stand-in for the outside world.

use loveletter::labels::Labels;
use loveletter::project::Project;
use loveletter::run::interpreter::{self, Stop};
use loveletter::run::outside::{Reply, Request};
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
        Err(Stop::Waiting) => "waiting".to_string(),
    }
}

fn nothing_outside(request: &Request) -> Reply {
    panic!("nothing should be needed from outside, but got {request:?}")
}

/// Runs a program that needs nothing from outside.
fn run_alone(name: &str, program: &str) -> String {
    let project = project(name, program);
    outcome(&run::start(&project, Map::new(), &mut nothing_outside).unwrap())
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
            Request::Ask { .. } => Reply::Ready(json!({"title": "Bees", "lines": ["Buzz"]})),
            Request::UseTool { tool, .. } => Reply::Ready(json!(format!("{tool} result"))),
            Request::Approve { .. } => match approval {
                Some(answer) => Reply::Ready(json!(answer)),
                None => Reply::Waiting,
            },
        }
    }
}

fn start_news(name: &str, seen: &mut Vec<Json>, approval: Option<bool>) -> (Project, Run) {
    let program = NEWS.replace("agent news", &format!("agent {name}"));
    let project = project(name, &program);
    let to = inputs(json!({"to": "ana@example.com"}));
    let run = run::start(&project, to, &mut world(seen, approval)).unwrap();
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
    crash_after(&run.log, 4, r#"{"reply": {"title": "Be"#);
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
    let mut answer = |_: &Request| Reply::Ready(json!([1, "two"]));
    let run = run::start(&project, Map::new(), &mut answer).unwrap();
    assert!(outcome(&run).contains(r#"expected Number, but got "two""#));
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
        let error = run::start(&project, inputs(json), &mut nothing_outside).err();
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
    let to = inputs(json!({"to": "ana@example.com"}));
    let run = run::start(&project, to, &mut world(&mut seen, None)).unwrap();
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
            _ => Reply::Ready(json!("yes")),
        };
        match interpreter::run(&program, &labels, agent, vec![], &mut outside) {
            Err(Stop::Failed(problem)) => assert!(problem.message.contains("safety rule")),
            _ => panic!("should have stopped:\n{text}"),
        }
    }
}
