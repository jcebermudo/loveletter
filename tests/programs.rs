//! Checks every program in `tests/accepted` and `tests/rejected`.
//!
//! A rejected program marks each line that should fail with `# error: ` and
//! part of the message. Every problem needs a mark, and every mark a problem.

use loveletter::check_text;
use loveletter::diagnostic::Source;
use loveletter::labels::Labels;
use std::fs;
use std::path::PathBuf;

const MARK: &str = "# error: ";

fn programs(folder: &str) -> Vec<Source> {
    let mut paths: Vec<PathBuf> = fs::read_dir(format!("tests/{folder}"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    paths.sort();
    assert!(!paths.is_empty());
    paths.iter().map(|p| Source::read(p).unwrap()).collect()
}

/// The problems in a program, as line numbers and messages.
fn problems(program: &Source) -> Vec<(usize, String)> {
    let labels = Labels::parse(&fs::read_to_string("tests/tools.letter").unwrap()).unwrap();
    check_text(&program.text, &labels)
        .into_iter()
        .map(|p| (program.line_number(p.span.start), p.message))
        .collect()
}

fn marks(program: &Source) -> Vec<(usize, String)> {
    let mut marks = Vec::new();
    for (index, line) in program.text.lines().enumerate() {
        for mark in line.split(MARK).skip(1) {
            marks.push((index + 1, mark.trim().to_string()));
        }
    }
    marks
}

#[test]
fn accepts_good_programs() {
    for program in programs("accepted") {
        assert_eq!(problems(&program), [], "in {}", program.name);
    }
}

#[test]
fn rejects_bad_programs() {
    let mut failures = Vec::new();
    for program in programs("rejected") {
        let expected = marks(&program);
        assert!(!expected.is_empty(), "{} has no marks", program.name);
        let mut found = problems(&program);
        for (line, mark) in expected {
            match found
                .iter()
                .position(|(at, message)| *at == line && message.contains(&mark))
            {
                Some(index) => drop(found.remove(index)),
                None => failures.push(format!("{}:{line} missing: {mark}", program.name)),
            }
        }
        for (line, message) in found {
            failures.push(format!("{}:{line} unexpected: {message}", program.name));
        }
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

/// Cuts each program short at every character, and removes each line in turn.
#[test]
fn never_crashes_on_broken_programs() {
    let labels = Labels::default();
    for program in [programs("accepted"), programs("rejected")].concat() {
        let cut = program
            .text
            .char_indices()
            .map(|(i, _)| program.text[..i].to_string());
        let lines: Vec<&str> = program.text.lines().collect();
        let shortened =
            (0..lines.len()).map(|i| [&lines[..i], &lines[i + 1..]].concat().join("\n"));
        for text in cut.chain(shortened) {
            let name = program.name.clone();
            let broken = Source { name, text };
            for problem in check_text(&broken.text, &labels) {
                broken.render(&problem);
            }
        }
    }
}
