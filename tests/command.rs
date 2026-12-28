//! Runs the `letter` command the way a person would.

use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const OUTREACH: &str = "examples/outreach";

/// Runs `letter` with nobody at the terminal, and returns its exit code and
/// everything it printed. `home` is where confirmed labels are kept.
fn letter_at(home: &Path, args: &[&str]) -> (i32, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_letter"))
        .args(args)
        .env("HOME", home)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let printed = [output.stdout, output.stderr].concat();
    let code = output.status.code().unwrap();
    (code, String::from_utf8(printed).unwrap())
}

fn letter(args: &[&str]) -> (i32, String) {
    letter_at(Path::new(env!("CARGO_TARGET_TMPDIR")), args)
}

/// Creates a fresh folder holding these files.
fn folder(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    for (file, text) in files {
        fs::write(folder.join(file), text).unwrap();
    }
    folder
}

fn read(file: &str) -> String {
    fs::read_to_string(Path::new(OUTREACH).join(file)).unwrap()
}

/// A copy of the example, with changes made to its program.
fn outreach(name: &str, change: impl Fn(String) -> String) -> PathBuf {
    let program = change(read("outreach.letter"));
    folder(
        name,
        &[
            (
                &format!("{name}.letter"),
                &program.replace("agent outreach", &format!("agent {name}")),
            ),
            ("tools.letter", &read("tools.letter")),
            ("research.md", &read("research.md")),
        ],
    )
}

#[test]
fn accepts_the_example() {
    let (code, printed) = letter(&["check", OUTREACH]);
    assert_eq!(
        (code, printed),
        (0, format!("{OUTREACH}: no problems found\n"))
    );
}

/// The second "done" test in DESIGN.md. It also pins down how errors look.
#[test]
fn refuses_the_example_without_approval() {
    let folder = outreach("unapproved", |program| {
        assert!(program.contains(" with approval"));
        program.replace(" with approval", "")
    });
    let (code, printed) = letter(&["check", folder.to_str().unwrap()]);
    let expected = "\
error: untrusted data reaches `email.send` without approval
  --> unapproved.letter:15:5
15 |     email.send(to: to, subject: draft.subject, body: draft.body)
   |     ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
why: line 10: `web.search` is labeled untrusted
why: line 9: so `notes` is untrusted
why: line 13: so `draft` is untrusted
fix: add `with approval` after the call

";
    let path = format!("{}/", folder.display());
    assert_eq!(printed.replace(&path, ""), expected);
    assert_eq!(code, 1);
}

#[test]
fn refuses_tools_when_there_are_no_labels() {
    let program = "agent a():\n    allow web.read\n    web.read(url: \"x\")\n";
    let folder = folder("no_labels", &[("no_labels.letter", program)]);
    let (code, printed) = letter(&["check", folder.to_str().unwrap()]);
    assert_eq!(code, 1);
    assert!(printed.contains("no server called `web`"), "{printed}");
}

#[test]
fn reports_mistakes_in_the_labels_file() {
    let labels = "server a = \"run\":\n    b: fine\n";
    let folder = folder(
        "bad_labels",
        &[("bad_labels.letter", ""), ("tools.letter", labels)],
    );
    let (code, printed) = letter(&["check", folder.to_str().unwrap()]);
    assert_eq!(code, 1);
    assert!(printed.contains("tools.letter:2:8"), "{printed}");
}

#[test]
fn explains_when_it_cannot_start() {
    let cases: [(&[&str], &str); 5] = [
        (&[], "Usage:"),
        (&["check", "missing.letter"], "can't read missing.letter"),
        (&["run", OUTREACH, "to=ana"], "the input `topic` is missing"),
        (
            &["run", OUTREACH, "--fake", "to"],
            "should look like name=value",
        ),
        (&["resume", "README.md"], "this isn't a run's log"),
    ];
    for (args, expected) in cases {
        let (code, printed) = letter(args);
        assert_eq!(code, 2, "{args:?}");
        assert!(printed.contains(expected), "{args:?} printed {printed}");
    }
}

/// With nobody there, new labels stop a run from starting, and an approval
/// makes it wait.
#[test]
fn needs_a_person_for_labels_and_approvals() {
    let agent = outreach("alone", |program| program);
    let home = folder("alone_home", &[]);
    let args = [
        "run",
        agent.to_str().unwrap(),
        "--fake",
        "topic=bees",
        "to=ana",
    ];
    let (code, printed) = letter_at(&home, &args);
    assert_eq!(code, 2);
    assert!(printed.contains("a person has to confirm it"), "{printed}");
    assert!(!agent.join("runs").exists());

    let labels = agent.join("tools.letter").canonicalize().unwrap();
    let confirmed = json!({labels.to_str().unwrap(): read("tools.letter")});
    fs::create_dir(home.join(".loveletter")).unwrap();
    fs::write(
        home.join(".loveletter/confirmed.json"),
        confirmed.to_string(),
    )
    .unwrap();
    let (code, printed) = letter_at(&home, &args);
    assert_eq!(code, 3);
    assert!(printed.contains("letter resume"), "{printed}");

    let log = agent.join("runs/1.jsonl");
    let (code, _) = letter_at(&home, &["resume", log.to_str().unwrap()]);
    assert_eq!(code, 3);
    let log = fs::read_to_string(log).unwrap();
    assert!(log.contains(r#""approve":"email.send""#), "{log}");
    assert!(!log.contains(r#""use":"email.send""#), "{log}");
}
