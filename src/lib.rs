//! Loveletter, a small language for AI agents that people can review.
//!
//! `project` loads an agent's files, `syntax` turns a program into a tree,
//! `check` finds problems in it, and `run` runs it.

pub mod check;
pub mod confirm;
pub mod diagnostic;
pub mod labels;
pub mod project;
mod prompts;
pub mod run;
pub mod settings;
pub mod syntax;
pub mod terminal;

use diagnostic::Diagnostic;
use labels::Labels;
use std::path::Path;
use syntax::ast::Program;

/// Turns text into a checked program, or returns its problems in the order
/// they appear. Prompt files are read from `folder`.
pub fn check_text(text: &str, labels: &Labels, folder: &Path) -> Result<Program, Vec<Diagnostic>> {
    let mut program = syntax::parse(text).map_err(|problem| vec![problem])?;
    prompts::fill_in(&mut program, folder).map_err(|problem| vec![problem])?;
    let problems = check::check(&program, labels);
    if problems.is_empty() {
        Ok(program)
    } else {
        Err(problems)
    }
}
