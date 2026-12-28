//! Runs the `letter` command the way a person would.

use std::fs;
use std::path::Path;
use std::process::Command;

const OUTREACH: &str = "examples/outreach/outreach.letter";

/// Runs `letter` and returns its exit code and everything it printed.
fn letter(args: &[&str]) -> (i32, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_letter"))
        .args(args)
        .output()
        .unwrap();
    let printed = [output.stdout, output.stderr].concat();
    let code = output.status.code().unwrap();
    (code, String::from_utf8(printed).unwrap())
}

/// Writes a program and its labels to a new folder, and returns the program's path.
fn folder(name: &str, program: &str, labels: Option<&str>) -> String {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    fs::create_dir_all(&folder).unwrap();
    if let Some(labels) = labels {
        fs::write(folder.join("tools.letter"), labels).unwrap();
    }
    let path = folder.join("program.letter");
    fs::write(&path, program).unwrap();
    path.display().to_string()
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
    let program = fs::read_to_string(OUTREACH).unwrap();
    let labels = fs::read_to_string("examples/outreach/tools.letter").unwrap();
    let unapproved = program.replace(" with approval", "");
    assert_ne!(program, unapproved);

    let path = folder("unapproved", &unapproved, Some(&labels));
    let (code, printed) = letter(&["check", &path]);
    let expected = "\
error: untrusted data reaches `email.send` without approval
  --> program.letter:15:5
15 |     email.send(to, draft.subject, draft.body)
   |     ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
why: line 10: `web.search` is labeled untrusted
why: line 9: so `notes` is untrusted
why: line 13: so `draft` is untrusted
fix: add `with approval` after the call

";
    assert_eq!(printed.replace(&path, "program.letter"), expected);
    assert_eq!(code, 1);
}

#[test]
fn refuses_tools_when_there_are_no_labels() {
    let program = "agent a():\n    allow web.read\n    web.read(\"x\")\n";
    let (code, printed) = letter(&["check", &folder("unlabeled", program, None)]);
    assert_eq!(code, 1);
    assert!(printed.contains("no server called `web`"), "{printed}");
}

#[test]
fn reports_mistakes_in_the_labels_file() {
    let path = folder("bad_labels", "", Some("server a = \"run\":\n    b: fine\n"));
    let (code, printed) = letter(&["check", &path]);
    assert_eq!(code, 1);
    assert!(printed.contains("tools.letter:2:8"), "{printed}");
}

#[test]
fn explains_when_it_cannot_run() {
    let (code, printed) = letter(&[]);
    assert_eq!(code, 2);
    assert!(printed.starts_with("Usage:"));

    let (code, printed) = letter(&["check", "missing.letter"]);
    assert_eq!(code, 2);
    assert!(printed.contains("can't read missing.letter"), "{printed}");
}
