//! Loveletter, a small language for AI agents that people can review.
//!
//! A program's text goes through `syntax` to become a tree, then through
//! `check` to find problems. `labels` holds what `tools.letter` says about
//! each tool.

pub mod check;
pub mod diagnostic;
pub mod labels;
pub mod syntax;

use diagnostic::{Diagnostic, Source};
use labels::Labels;
use std::io;
use std::path::Path;

const LABELS_FILE: &str = "tools.letter";

/// Checks a program against the `tools.letter` next to it, and returns each
/// problem ready to print.
pub fn check_file(path: &Path) -> io::Result<Vec<String>> {
    let program = Source::read(path)?;
    if path.file_name().is_some_and(|name| name == LABELS_FILE) {
        let problem = Labels::parse(&program.text).err();
        return Ok(problem.iter().map(|p| program.render(p)).collect());
    }

    let labels_file = match Source::read(&path.with_file_name(LABELS_FILE)) {
        // Without the file no server is known, so any use of a tool is an error.
        Err(error) if error.kind() == io::ErrorKind::NotFound => Source::default(),
        other => other?,
    };
    match Labels::parse(&labels_file.text) {
        Err(problem) => Ok(vec![labels_file.render(&problem)]),
        Ok(labels) => Ok(check_text(&program.text, &labels)
            .iter()
            .map(|p| program.render(p))
            .collect()),
    }
}

/// Checks a program's text and returns its problems in the order they appear.
pub fn check_text(program: &str, labels: &Labels) -> Vec<Diagnostic> {
    match syntax::parse(program) {
        Ok(program) => check::check(&program, labels),
        Err(problem) => vec![problem],
    }
}
