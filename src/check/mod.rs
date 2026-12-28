//! Finds problems in a program before it runs.
//!
//! | File           | Question it answers                                  |
//! |----------------|------------------------------------------------------|
//! | `declarations` | Do the agents and records make sense on their own?   |
//! | `types`        | Is every name defined, and every value the right type? |
//! | `permissions`  | Does each agent use only the tools it's allowed?     |
//! | `flow`         | Can untrusted data reach a risky tool unapproved?    |

mod declarations;
mod flow;
mod permissions;
mod types;

use crate::diagnostic::Diagnostic;
use crate::labels::Labels;
use crate::syntax::ast::Program;

/// Returns every problem found, in the order they appear in the program.
pub fn check(program: &Program, labels: &Labels) -> Vec<Diagnostic> {
    // Each step relies on the ones before it, so stop at the first that fails.
    let mut problems = declarations::check(program);
    if problems.is_empty() {
        problems = types::check(program);
    }
    if problems.is_empty() {
        problems = permissions::check(program, labels);
        problems.extend(flow::check(program, labels));
    }
    problems.sort_by_key(|problem| problem.span.start);
    problems
}
