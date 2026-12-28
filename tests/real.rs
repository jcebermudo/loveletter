//! Runs the `letter` command from end to end, with a stand-in for Claude on
//! this computer and a real MCP server from `tests/servers`.

use serde_json::{Value as Json, json};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::thread;

const LABELS: &str = r#"
server web = "SERVER 'sent emails.txt'":
    search_pages: untrusted
    sees: untrusted
    fails: untrusted
    send: risky
"#;

/// An agent's folder.
struct Agent {
    folder: PathBuf,
    name: String,
    signed_in: bool,
}

impl Agent {
    fn new(name: &str, body: &str) -> Agent {
        let home = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("real_{name}"));
        let _ = fs::remove_dir_all(&home);
        let folder = home.join(name);
        fs::create_dir_all(home.join(".loveletter")).unwrap();
        fs::create_dir(&folder).unwrap();

        let letter = Path::new(env!("CARGO_BIN_EXE_letter"));
        let server = letter.with_file_name("examples").join("test_mcp_server");
        let missing = "plain `cargo test` builds the test server, but `--test real` doesn't";
        assert!(server.exists(), "{missing}");
        let labels = LABELS.replace("SERVER", server.to_str().unwrap());
        let program = format!(
            "agent {name}() -> Text:\n    \
             allow web.search_pages, web.sees, web.fails, web.send\n{body}"
        );
        fs::write(folder.join(format!("{name}.letter")), program).unwrap();
        fs::write(folder.join("settings.letter"), "model = \"test-model\"\n").unwrap();
        let name = name.to_string();
        let agent = Agent {
            folder,
            name,
            signed_in: true,
        };
        agent.label(&labels);
        agent
    }

    /// Writes the labels, and confirms them the way a person would.
    fn label(&self, labels: &str) {
        let file = self.folder.join("tools.letter");
        fs::write(&file, labels).unwrap();
        let file = file.canonicalize().unwrap();
        let confirmed = json!({file.to_str().unwrap(): labels});
        let home = self.folder.parent().unwrap();
        fs::write(
            home.join(".loveletter/confirmed.json"),
            confirmed.to_string(),
        )
        .unwrap();
    }

    /// Runs `letter` with nobody at the terminal. Returns its exit code and
    /// what it printed.
    fn letter(&self, args: &[&str], claude: &str) -> (i32, String) {
        let mut command = Command::new(env!("CARGO_BIN_EXE_letter"));
        // Nothing from the real environment, such as a real sign-in.
        command.env_clear().stdin(Stdio::null()).args(args);
        command.env("HOME", self.folder.parent().unwrap());
        command.env("ANTHROPIC_BASE_URL", claude);
        command.env("WEATHER_KEY", "sunny");
        if self.signed_in {
            command.env("ANTHROPIC_API_KEY", "secret");
        }
        let output = command.output().unwrap();
        let printed = [output.stdout, output.stderr].concat();
        let code = output.status.code().unwrap();
        (code, String::from_utf8(printed).unwrap())
    }

    fn run(&self, claude: &str) -> (i32, String) {
        self.letter(&["run", self.folder.to_str().unwrap()], claude)
    }

    fn resume(&self, claude: &str) -> (i32, String) {
        self.letter(&["resume", self.log().to_str().unwrap()], claude)
    }

    fn log(&self) -> PathBuf {
        self.folder.join("runs/1.jsonl")
    }

    fn sent(&self) -> String {
        fs::read_to_string(self.folder.join("sent emails.txt")).unwrap_or_default()
    }
}

/// Nothing listens here, so using it fails.
const NOWHERE: &str = "http://127.0.0.1:9";

/// Stands in for the Claude API. Gives these replies in order, and passes on
/// each request's body.
fn claude(replies: Vec<Json>) -> (String, Receiver<Json>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let (send, received) = channel();
    thread::spawn(move || {
        for reply in replies {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream);
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line.trim().is_empty() {
                    break;
                }
                let line = line.to_lowercase();
                if let Some(value) = line.strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let _ = send.send(serde_json::from_slice(&body).unwrap());
            let reply = reply.to_string();
            let mut stream = reader.into_inner();
            write!(
                stream,
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\n\
                 content-length: {}\r\nconnection: close\r\n\r\n{reply}",
                reply.len()
            )
            .unwrap();
        }
    });
    (address, received)
}

fn reply(stop_reason: &str, content: Json) -> Json {
    json!({
        "id": "msg_1", "type": "message", "role": "assistant", "model": "test-model",
        "content": content, "stop_reason": stop_reason, "stop_sequence": null,
        "usage": {"input_tokens": 1, "output_tokens": 1},
    })
}

fn answer(text: &str) -> Json {
    reply("end_turn", json!([{"type": "text", "text": text}]))
}

const RESEARCH: &str = r#"
    note = ask "Find a fact":
        tools: web.search_pages
        max_steps: 3
    web.send(to: note) with approval
    return note
"#;

/// The first "done" test in DESIGN.md, with a stand-in for Claude.
#[test]
fn researches_waits_for_approval_then_sends_once() {
    let agent = Agent::new("research", RESEARCH);
    let search = json!([{
        "type": "tool_use", "id": "a", "name": "web-search_pages", "input": {"query": "bees"},
    }]);
    let (address, requests) = claude(vec![reply("tool_use", search), answer("Bees dance.")]);
    let (code, printed) = agent.run(&address);
    assert_eq!(code, 3, "{printed}");
    assert!(printed.contains("letter resume"), "{printed}");
    assert_eq!(agent.sent(), "");

    let first = requests.recv().unwrap();
    assert_eq!(first["tools"][0]["description"], "The search-pages tool");
    assert!(first["tools"][0]["input_schema"]["properties"]["query"].is_object());
    let second = requests.recv().unwrap();
    let result = &second["messages"][2]["content"][0];
    assert_eq!(result["content"], "a page about bees");

    // Every model call and tool call is in the log.
    let log = fs::read_to_string(agent.log()).unwrap();
    for part in [
        r#""ask":"Find a fact""#,
        r#""use":"web.search_pages""#,
        r#""ask_step":2"#,
        r#""approve":"web.send""#,
    ] {
        assert!(log.contains(part), "{part} isn't in {log}");
    }

    // Answer the approval the way the terminal would. Claude isn't needed again.
    fs::write(agent.log(), log + "{\"reply\":true}\n").unwrap();
    let (code, printed) = agent.resume(NOWHERE);
    assert_eq!(code, 0, "{printed}");
    assert!(printed.contains("Bees dance."), "{printed}");
    assert_eq!(agent.sent(), "{\"to\":\"Bees dance.\"}\n");

    let (code, printed) = agent.resume(NOWHERE);
    assert_eq!(code, 2);
    assert!(printed.contains("already finished"), "{printed}");
    assert_eq!(agent.sent().lines().count(), 1);
}

#[test]
fn continues_after_losing_the_connection() {
    let agent = Agent::new("offline", "    return ask \"Hi\"\n");
    let (code, printed) = agent.run(NOWHERE);
    assert_eq!(code, 3, "{printed}");
    assert!(printed.contains("Claude couldn't be asked"), "{printed}");
    assert!(printed.contains("letter resume"), "{printed}");

    let (address, _requests) = claude(vec![answer("Hello")]);
    let (code, printed) = agent.resume(&address);
    assert_eq!(code, 0, "{printed}");
    assert!(printed.contains("Hello"), "{printed}");
}

#[test]
fn explains_how_to_sign_in() {
    let mut agent = Agent::new("stranger", "    return ask \"Hi\"\n");
    agent.signed_in = false;
    let (code, printed) = agent.run(NOWHERE);
    assert_eq!(code, 3, "{printed}");
    assert!(printed.contains("you aren't signed in"), "{printed}");
    assert!(printed.contains("ANTHROPIC_API_KEY"), "{printed}");
}

/// The commands in `tools.letter` can do anything you can, so none of them
/// runs before a person has seen it.
#[test]
fn starts_no_server_until_its_labels_are_confirmed() {
    let agent = Agent::new("unconfirmed", "    return \"ok\"\n");
    let home = agent.folder.parent().unwrap();
    fs::remove_file(home.join(".loveletter/confirmed.json")).unwrap();
    let (code, printed) = agent.run(NOWHERE);
    assert_eq!(code, 2, "{printed}");
    assert!(printed.contains("a person has to confirm it"), "{printed}");
    assert!(!agent.folder.join("runs").exists());
}

#[test]
fn keeps_our_key_from_servers_but_passes_on_yours() {
    let body = "    a = web.sees(variable: \"ANTHROPIC_API_KEY\")\n    \
                b = web.sees(variable: \"WEATHER_KEY\")\n    return \"{a} {b}\"\n";
    let agent = Agent::new("keys", body);
    let (code, printed) = agent.run(NOWHERE);
    assert_eq!(code, 0, "{printed}");
    assert!(printed.contains("nothing sunny"), "{printed}");
}

/// Servers can repeat text from web pages, which could imitate our questions.
#[test]
fn keeps_what_servers_print_off_the_screen() {
    let agent = Agent::new("noisy", "    return \"ok\"\n");
    let (code, printed) = agent.run(NOWHERE);
    assert_eq!(code, 0, "{printed}");
    assert!(!printed.contains("ready"), "{printed}");
    let log = fs::read_to_string(agent.folder.join("runs/web.log")).unwrap();
    assert!(log.contains("ready"));
}

#[test]
fn says_how_a_tool_failed() {
    let cases = [
        // The server's reply tries to clear the screen.
        ("break", 1, "`web.fails` failed: it broke\\u{1b}[2J"),
        ("refuse", 1, "`web.fails` failed: bad inputs"),
        // The server is gone, but a tool that isn't risky can be used again.
        ("crash", 3, "`web.fails` didn't answer"),
    ];
    for (how, expected_code, expected) in cases {
        let body = format!("    return web.fails(how: \"{how}\")\n");
        let agent = Agent::new(&format!("fails_{how}"), &body);
        let (code, printed) = agent.run(NOWHERE);
        assert_eq!(code, expected_code, "{printed}");
        assert!(printed.contains(expected), "{printed}");
        assert!(!printed.contains('\u{1b}'), "{printed}");
    }
}

#[test]
fn a_risky_tool_that_crashes_is_never_used_again() {
    let agent = Agent::new("crash", "    return web.fails(how: \"crash\")\n");
    let labels = fs::read_to_string(agent.folder.join("tools.letter")).unwrap();
    agent.label(&labels.replace("fails: untrusted", "fails: risky"));

    let (code, printed) = agent.run(NOWHERE);
    assert_eq!(code, 1, "{printed}");
    assert!(
        printed.contains("may or may not have finished"),
        "{printed}"
    );
    assert_eq!(agent.resume(NOWHERE).0, 2);
}

#[test]
fn finds_mistakes_before_a_run_starts() {
    let change = |name: &str, file: &str, from: &str, to: &str| {
        let agent = Agent::new(name, "    return \"ok\"\n");
        let path = agent.folder.join(file.replace("NAME", &agent.name));
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains(from));
        fs::write(&path, text.replace(from, to)).unwrap();
        let (code, printed) = agent.run(NOWHERE);
        assert!(!agent.log().exists(), "{printed}");
        (code, printed)
    };
    let (code, printed) = change("typo", "NAME.letter", "web.sees", "web.see");
    assert_eq!(code, 2, "{printed}");
    assert!(printed.contains("no tool called `see`"), "{printed}");
    assert!(printed.contains("search_pages, send, sees"), "{printed}");

    let (code, printed) = change("no_model", "settings.letter", "model", "modle");
    assert_eq!(code, 1, "{printed}");
    assert!(printed.contains("settings.letter:1:1"), "{printed}");

    let agent = Agent::new("no_settings", "    return \"ok\"\n");
    fs::remove_file(agent.folder.join("settings.letter")).unwrap();
    let (code, printed) = agent.run(NOWHERE);
    assert_eq!(code, 2);
    assert!(printed.contains("model = \"claude-opus-5-6\""), "{printed}");
}

#[test]
fn explains_when_a_server_cannot_start() {
    let cases = [
        ("missing", "no-such-program", "No such file"),
        ("quote", "run 'this", "missing a quote"),
        ("quits", "true", "runs/web.log"),
    ];
    for (name, command, expected) in cases {
        let agent = Agent::new(&format!("server_{name}"), "    return \"ok\"\n");
        let labels = LABELS.replace("SERVER 'sent emails.txt'", command);
        agent.label(&labels);
        let (code, printed) = agent.run(NOWHERE);
        assert_eq!(code, 2, "{printed}");
        assert!(
            printed.contains("can't start the server `web`"),
            "{printed}"
        );
        assert!(printed.contains(expected), "{name}: {printed}");
    }
}
