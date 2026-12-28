//! Fills in prompts that are kept in their own files.

use crate::diagnostic::{Diagnostic, Result};
use crate::syntax::ast::*;
use crate::syntax::template;
use std::fs;
use std::path::{Component, Path};

/// Reads every `ask file "..."` in a program from the agent's folder.
pub fn fill_in(program: &mut Program, folder: &Path) -> Result<()> {
    for agent in &mut program.agents {
        for ask in asks(&mut agent.body) {
            if let Some(file) = &ask.file {
                ask.prompt.kind = ExprKind::Text(read(file, folder)?);
            }
        }
    }
    Ok(())
}

fn read(file: &Name, folder: &Path) -> Result<Vec<TextPart>> {
    let path = Path::new(&file.text);
    if !path.components().all(|c| matches!(c, Component::Normal(_))) {
        return Err(Diagnostic::new(
            file.span,
            "a prompt file has to be inside the agent's folder",
            "move the file there, and write its path without `..` or a leading `/`",
        ));
    }
    match fs::read_to_string(folder.join(path)) {
        Ok(text) => template(&text, file.span),
        Err(error) => Err(Diagnostic::new(
            file.span,
            format!("can't read `{}`: {error}", file.text),
            "check the name, or create the file in the agent's folder",
        )),
    }
}

/// Every `ask` in a block. The parser only allows them after `=` and `return`.
fn asks(block: &mut [Statement]) -> Vec<&mut Ask> {
    let mut found = Vec::new();
    for statement in block {
        match statement {
            Statement::Assign { value, .. }
            | Statement::Return {
                value: Some(value), ..
            } => {
                if let ExprKind::Ask(ask) = &mut value.kind {
                    found.push(&mut **ask);
                }
            }
            Statement::If {
                then, otherwise, ..
            } => {
                found.extend(asks(then));
                found.extend(asks(otherwise));
            }
            Statement::For { body, .. } => found.extend(asks(body)),
            Statement::Call(_) | Statement::Return { value: None, .. } => {}
        }
    }
    found
}
