//! Checks which tools each agent uses, and what it lets a model do with them.

use crate::diagnostic::Diagnostic;
use crate::labels::Labels;
use crate::syntax::ast::*;

pub fn check(program: &Program, labels: &Labels) -> Vec<Diagnostic> {
    let mut problems = Vec::new();
    for agent in &program.agents {
        for tool in &agent.allow {
            if !labels.has_server(&tool.server) {
                problems.push(Diagnostic::new(
                    tool.span,
                    format!("there's no server called `{}` in tools.letter", tool.server),
                    "check the name, or ask a person to add the server",
                ));
            }
        }
        for expr in expressions(&agent.body) {
            match &expr.kind {
                ExprKind::CallTool { tool, .. } => allowed(tool, agent, &mut problems),
                ExprKind::Ask(ask) => {
                    for tool in &ask.tools {
                        allowed(tool, agent, &mut problems);
                        not_risky(tool, labels, &mut problems);
                    }
                    has_step_limit(ask, expr, &mut problems);
                }
                _ => {}
            }
        }
    }
    problems
}

fn allowed(tool: &Tool, agent: &Agent, problems: &mut Vec<Diagnostic>) {
    if !agent.allow.contains(tool) {
        problems.push(Diagnostic::new(
            tool.span,
            format!("`{}` isn't allowed to use `{tool}`", agent.name.text),
            format!("add `{tool}` to the agent's `allow` line if it needs it"),
        ));
    }
}

fn not_risky(tool: &Tool, labels: &Labels, problems: &mut Vec<Diagnostic>) {
    let label = labels.of(tool);
    if label.risky && label.listed {
        problems.push(Diagnostic::new(
            tool.span,
            format!("`{tool}` is risky, so a model can't use it inside `ask`"),
            "remove it here, and call it on its own line after the `ask`",
        ));
    } else if label.risky {
        problems.push(Diagnostic::new(
            tool.span,
            format!("`{tool}` has no label, so it counts as risky and can't be used inside `ask`"),
            "check the name, or ask a person to label it in tools.letter",
        ));
    }
}

fn has_step_limit(ask: &Ask, expr: &Expr, problems: &mut Vec<Diagnostic>) {
    match (ask.tools.is_empty(), ask.max_steps) {
        (false, None) => problems.push(Diagnostic::new(
            expr.span,
            "an `ask` with tools needs a step limit",
            "add a line such as `max_steps: 10` under `tools`",
        )),
        (true, Some(_)) => problems.push(Diagnostic::new(
            expr.span,
            "`max_steps` only makes sense when an `ask` has tools",
            "remove `max_steps`, or add a `tools` line",
        )),
        _ => {}
    }
}
