//! Checks every program in `tests/accepted` and `tests/rejected`.
//!
//! A rejected program marks each line that should fail with `# error: ` and
//! part of the message. Every problem needs a mark, and every mark a problem.

use loveletter::check_text;
use loveletter::diagnostic::{Diagnostic, Source};
use loveletter::labels::Labels;
use std::fs;
use std::path::{Path, PathBuf};

const MARK: &str = "# error: ";

fn programs(folder: &str) -> Vec<Source> {
    let mut paths: Vec<PathBuf> = fs::read_dir(format!("tests/{folder}"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e == "letter"))
        .collect();
    paths.sort();
    assert!(!paths.is_empty());
    paths.iter().map(|p| Source::read(p).unwrap()).collect()
}

fn labels() -> Labels {
    Labels::parse(&fs::read_to_string("tests/tools.letter").unwrap()).unwrap()
}

fn problems(program: &Source, labels: &Labels) -> Vec<Diagnostic> {
    let folder = Path::new(&program.name).parent().unwrap();
    check_text(&program.text, labels, folder)
        .err()
        .unwrap_or_default()
}

/// The marks in a program, with their line numbers.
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
        let problems = problems(&program, &labels());
        let shown: String = problems.iter().map(|p| program.render(p)).collect();
        assert!(problems.is_empty(), "{shown}");
    }
}

#[test]
fn rejects_bad_programs() {
    let mut failures = Vec::new();
    for program in programs("rejected") {
        let expected = marks(&program);
        assert!(!expected.is_empty(), "{} has no marks", program.name);
        let mut found: Vec<(usize, String)> = problems(&program, &labels())
            .into_iter()
            .map(|p| (program.line_number(p.span.start), p.message))
            .collect();
        for (line, mark) in expected {
            let matches = |(at, message): &(usize, String)| *at == line && message.contains(&mark);
            match found.iter().position(matches) {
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
    let labels = labels();
    for program in [programs("accepted"), programs("rejected")].concat() {
        let text = &program.text;
        let cut = text.char_indices().map(|(i, _)| text[..i].to_string());
        let lines: Vec<&str> = text.lines().collect();
        let without = |i| [&lines[..i], &lines[i + 1..]].concat().join("\n");
        for text in cut.chain((0..lines.len()).map(without)) {
            let name = program.name.clone();
            let broken = Source { name, text };
            for problem in problems(&broken, &labels) {
                broken.render(&problem);
            }
        }
    }
}
