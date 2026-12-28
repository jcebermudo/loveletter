//! Follows untrusted data through a program.
//!
//! 1. A value is untrusted if it comes from an untrusted tool, or from
//!    anything else that's untrusted.
//! 2. A line is untrusted if untrusted data decides whether it runs.
//! 3. A risky tool needs approval if its inputs or its line are untrusted.
//!
//! This assumes `types` passed, so names are defined and agents don't loop.

use crate::diagnostic::{Diagnostic, Reason, Span};
use crate::labels::Labels;
use crate::syntax::ast::*;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

/// Checks each agent as if a person started it, with trusted inputs. Agents
/// called by others are also checked with whatever they're given.
pub fn check(program: &Program, labels: &Labels) -> Vec<Diagnostic> {
    let mut flow = Flow {
        program,
        labels,
        results: HashMap::new(),
        problems: BTreeMap::new(),
    };
    for agent in &program.agents {
        let inputs = vec![Trust::Trusted; agent.inputs.len()];
        flow.agent(agent, inputs, Trust::Trusted);
    }
    flow.problems.into_values().collect()
}

#[derive(Clone)]
enum Trust {
    Trusted,
    Untrusted(Rc<Cause>),
}

/// Why something is untrusted, as a chain that leads back to a tool.
struct Cause {
    reason: Reason,
    earlier: Option<Rc<Cause>>,
}

impl Trust {
    fn untrusted(span: Span, message: String, earlier: Option<Rc<Cause>>) -> Trust {
        let reason = Reason { span, message };
        Trust::Untrusted(Rc::new(Cause { reason, earlier }))
    }

    /// Untrusted if either one is.
    fn or(&self, other: &Trust) -> Trust {
        match self {
            Trust::Untrusted(_) => self.clone(),
            Trust::Trusted => other.clone(),
        }
    }

    /// Adds a step to the explanation. Trusted stays trusted.
    fn then(self, span: Span, message: impl Into<String>) -> Trust {
        match self {
            Trust::Trusted => Trust::Trusted,
            Trust::Untrusted(cause) => Trust::untrusted(span, message.into(), Some(cause)),
        }
    }

    /// Where the latest step in the explanation is.
    fn position(&self) -> Option<usize> {
        match self {
            Trust::Trusted => None,
            Trust::Untrusted(cause) => Some(cause.reason.span.start),
        }
    }
}

impl Cause {
    /// The explanation in order, starting from the tool.
    fn steps(&self) -> Vec<Reason> {
        let mut steps = match &self.earlier {
            Some(earlier) => earlier.steps(),
            None => Vec::new(),
        };
        steps.push(self.reason.clone());
        steps
    }
}

/// What's known at one point in an agent.
#[derive(Clone)]
struct Scope {
    values: HashMap<String, Trust>,
    /// Untrusted if untrusted data decided that this block runs.
    block: Trust,
    /// Untrusted if untrusted data may have made the agent return already.
    returned: Trust,
    /// The trust of what the agent returns.
    output: Trust,
}

impl Scope {
    /// Whether untrusted data decides if the current line runs.
    fn line(&self) -> Trust {
        self.block.or(&self.returned)
    }

    /// Combines two paths. A value is untrusted if it is on either path.
    fn merge(&mut self, other: Scope) {
        for (name, trust) in other.values {
            let value = self.values.entry(name).or_insert(Trust::Trusted);
            *value = value.or(&trust);
        }
        self.returned = self.returned.or(&other.returned);
        self.output = self.output.or(&other.output);
    }

    fn untrusted_count(&self) -> usize {
        let values = self.values.values();
        let all = values.chain([&self.returned, &self.output]);
        all.filter(|trust| matches!(trust, Trust::Untrusted(_)))
            .count()
    }
}

/// An agent, with where the trust of its inputs and its call came from.
type Call = (String, Vec<Option<usize>>, Option<usize>);

struct Flow<'a> {
    program: &'a Program,
    labels: &'a Labels,
    /// Finished calls, so each one is only followed once.
    results: HashMap<Call, Trust>,
    /// One problem per risky call, by position.
    problems: BTreeMap<usize, Diagnostic>,
}

impl Flow<'_> {
    /// Follows one call to an agent, and returns the trust of its output.
    fn agent(&mut self, agent: &Agent, inputs: Vec<Trust>, line: Trust) -> Trust {
        let positions = inputs.iter().map(Trust::position).collect();
        let call = (agent.name.text.clone(), positions, line.position());
        if let Some(output) = self.results.get(&call) {
            return output.clone();
        }
        let names = agent.inputs.iter().map(|input| input.name.text.clone());
        let mut scope = Scope {
            values: names.zip(inputs).collect(),
            block: line,
            returned: Trust::Trusted,
            output: Trust::Trusted,
        };
        self.block(&agent.body, &mut scope);
        self.results.insert(call, scope.output.clone());
        scope.output
    }

    fn block(&mut self, block: &[Statement], scope: &mut Scope) {
        for statement in block {
            self.statement(statement, scope);
        }
    }

    fn statement(&mut self, statement: &Statement, scope: &mut Scope) {
        match statement {
            Statement::Assign { name, value } => {
                let message = format!("so `{}` is untrusted", name.text);
                let trust = self.expr(value, scope).or(&scope.line());
                let trust = trust.then(name.span, message);
                scope.values.insert(name.text.clone(), trust);
            }
            Statement::Call(call) => {
                self.expr(call, scope);
            }
            Statement::If {
                condition,
                then,
                otherwise,
            } => {
                let trust = self.expr(condition, scope);
                let trust = trust.then(condition.span, "so this condition is untrusted");
                let before = scope.block.clone();
                scope.block = before.or(&trust);
                let mut other = scope.clone();
                self.block(then, scope);
                self.block(otherwise, &mut other);
                scope.merge(other);
                scope.block = before;
            }
            Statement::For { item, list, body } => {
                let trust = self.expr(list, scope);
                let trust = trust.then(list.span, "so the items in this `for` are untrusted");
                let before = scope.block.clone();
                scope.block = before.or(&trust);
                // One pass can make a value untrusted for the next, so repeat
                // until nothing changes.
                loop {
                    let count = scope.untrusted_count();
                    let mut pass = scope.clone();
                    pass.values.insert(item.text.clone(), trust.clone());
                    self.block(body, &mut pass);
                    scope.merge(pass);
                    if scope.untrusted_count() == count {
                        break;
                    }
                }
                scope.block = before;
            }
            Statement::Return { value, span } => {
                let line = scope.line();
                if let Some(value) = value {
                    let trust = self.expr(value, scope);
                    scope.output = scope.output.or(&trust);
                }
                scope.output = scope.output.or(&line);
                let returned = line.then(*span, "so the agent may have stopped here");
                scope.returned = scope.returned.or(&returned);
            }
        }
    }

    fn expr(&mut self, expr: &Expr, scope: &Scope) -> Trust {
        match &expr.kind {
            ExprKind::Name(name) => scope.values[name].clone(),
            ExprKind::Binary(Operator::And | Operator::Or, left, right) => {
                // The left side decides whether the right side runs.
                let left_trust = self.expr(left, scope);
                let decided = left_trust
                    .clone()
                    .then(left.span, "so this condition is untrusted");
                let mut right_scope = scope.clone();
                right_scope.block = scope.block.or(&decided);
                left_trust.or(&self.expr(right, &right_scope))
            }
            ExprKind::CallTool {
                tool,
                inputs,
                approval,
            } => {
                let trust = self.any(inputs.iter().map(|i| &i.value), scope);
                if self.labels.of(tool).risky && !approval {
                    self.needs_approval(tool, expr.span, &trust, &scope.line());
                }
                trust.or(&self.tool_output(tool))
            }
            ExprKind::CallAgent { agent, inputs } => self.call_agent(agent, inputs, scope),
            ExprKind::Ask(ask) => {
                let prompt = self.expr(&ask.prompt, scope);
                let tools = ask.tools.iter().map(|tool| self.tool_output(tool));
                tools.fold(prompt, |trust, tool| trust.or(&tool))
            }
            _ => self.any(expr.children(), scope),
        }
    }

    /// Untrusted if any of these are.
    fn any<'e>(&mut self, exprs: impl IntoIterator<Item = &'e Expr>, scope: &Scope) -> Trust {
        let mut trust = Trust::Trusted;
        for expr in exprs {
            trust = trust.or(&self.expr(expr, scope));
        }
        trust
    }

    fn tool_output(&self, tool: &Tool) -> Trust {
        let label = self.labels.of(tool);
        let message = match label.listed {
            true => format!("`{tool}` is labeled untrusted"),
            false => format!("`{tool}` has no label, so it counts as untrusted and risky"),
        };
        match label.untrusted {
            true => Trust::untrusted(tool.span, message, None),
            false => Trust::Trusted,
        }
    }

    fn call_agent(&mut self, name: &Name, inputs: &[Expr], scope: &Scope) -> Trust {
        let program = self.program;
        let agent = program.agent(&name.text).expect("`types` checks this");
        let mut trusts = Vec::new();
        for (value, input) in inputs.iter().zip(&agent.inputs) {
            let message = format!("so `{}` gets an untrusted `{}`", name.text, input.name.text);
            trusts.push(self.expr(value, scope).then(value.span, message));
        }
        let message = format!("so untrusted data decides whether `{}` runs", name.text);
        let line = scope.line().then(name.span, message);
        let message = format!("so what `{}` returns is untrusted", name.text);
        self.agent(agent, trusts, line).then(name.span, message)
    }

    fn needs_approval(&mut self, tool: &Tool, span: Span, inputs: &Trust, line: &Trust) {
        let (cause, message) = match (inputs, line) {
            (Trust::Untrusted(cause), _) => (
                cause,
                format!("untrusted data reaches `{tool}` without approval"),
            ),
            (_, Trust::Untrusted(cause)) => (
                cause,
                format!("untrusted data decides whether `{tool}` runs, without approval"),
            ),
            _ => return,
        };
        let mut problem = Diagnostic::new(span, message, "add `with approval` after the call");
        problem.why = cause.steps();
        self.problems.entry(span.start).or_insert(problem);
    }
}
