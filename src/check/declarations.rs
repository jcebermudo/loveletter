//! Checks names, types and loops across the whole program.

use crate::diagnostic::Diagnostic;
use crate::syntax::ast::*;
use std::collections::{HashMap, HashSet};

pub fn check(program: &Program) -> Vec<Diagnostic> {
    let mut problems = Vec::new();
    let records = program.records.iter().map(|r| &r.name);
    let agents = program.agents.iter().map(|a| &a.name);
    unique(records.chain(agents), &mut problems);
    for record in &program.records {
        if ["Text", "Number", "Bool", "List"].contains(&record.name.text.as_str()) {
            problems.push(Diagnostic::new(
                record.name.span,
                format!("`{}` is a built-in type", record.name.text),
                "pick another name for the record",
            ));
        }
        unique(record.fields.iter().map(|f| &f.name), &mut problems);
    }
    for agent in &program.agents {
        unique(agent.inputs.iter().map(|i| &i.name), &mut problems);
    }
    for ty in written_types(program) {
        known_record(program, ty, &mut problems);
    }
    no_loops(program, &mut problems);
    problems
}

fn unique<'a>(names: impl Iterator<Item = &'a Name>, problems: &mut Vec<Diagnostic>) {
    let mut seen = HashSet::new();
    for name in names {
        if !seen.insert(&name.text) {
            problems.push(Diagnostic::new(
                name.span,
                format!("`{}` is already used", name.text),
                "pick another name",
            ));
        }
    }
}

/// Every type written anywhere in the program.
fn written_types(program: &Program) -> Vec<&TypeName> {
    let mut types: Vec<_> = program
        .records
        .iter()
        .flat_map(|record| &record.fields)
        .map(|field| &field.ty)
        .collect();
    for agent in &program.agents {
        types.extend(agent.inputs.iter().map(|input| &input.ty));
        types.extend(&agent.output);
        for expr in expressions(&agent.body) {
            if let ExprKind::Ask(ask) = &expr.kind {
                types.extend(&ask.output);
            }
        }
    }
    types
}

fn known_record(program: &Program, written: &TypeName, problems: &mut Vec<Diagnostic>) {
    if let Some(name) = record_in(&written.ty)
        && program.record(name).is_none()
    {
        problems.push(Diagnostic::new(
            written.span,
            format!("there's no type called `{name}`"),
            format!("use Text, Number, Bool or List[...], or add `record {name}:`"),
        ));
    }
}

/// The record a type refers to, if any. `List[Draft]` refers to `Draft`.
fn record_in(ty: &Type) -> Option<&str> {
    match ty {
        Type::Record(name) => Some(name),
        Type::List(item) => record_in(item),
        _ => None,
    }
}

/// Agents can't call themselves and records can't contain themselves.
fn no_loops(program: &Program, problems: &mut Vec<Diagnostic>) {
    let mut uses: HashMap<&str, Vec<&str>> = HashMap::new();
    for record in &program.records {
        let fields = record.fields.iter();
        let inner = fields.filter_map(|field| record_in(&field.ty.ty)).collect();
        uses.insert(&record.name.text, inner);
    }
    for agent in &program.agents {
        let calls = expressions(&agent.body).into_iter();
        let called = calls.filter_map(|expr| match &expr.kind {
            ExprKind::CallAgent { agent, .. } => Some(agent.text.as_str()),
            _ => None,
        });
        uses.insert(&agent.name.text, called.collect());
    }

    for record in &program.records {
        if uses_itself(&record.name.text, &uses) {
            problems.push(Diagnostic::new(
                record.name.span,
                format!("record `{}` ends up containing itself", record.name.text),
                "remove the field that leads back to it",
            ));
        }
    }
    for agent in &program.agents {
        if uses_itself(&agent.name.text, &uses) {
            problems.push(Diagnostic::new(
                agent.name.span,
                format!("agent `{}` ends up calling itself", agent.name.text),
                "remove the call that leads back to it, or use `for` to repeat work",
            ));
        }
    }
}

fn uses_itself(name: &str, uses: &HashMap<&str, Vec<&str>>) -> bool {
    let mut seen = HashSet::new();
    let mut next = uses[name].clone();
    while let Some(used) = next.pop() {
        if used == name {
            return true;
        }
        if seen.insert(used) {
            next.extend(uses.get(used).into_iter().flatten());
        }
    }
    false
}
