//! Runs a checked program one line at a time.
//!
//! It also checks the safety rules again as it goes, in case the checker has
//! a bug. It only sees the path a run takes, so it's a second net and not a
//! replacement for `check`.

use super::outside::{Conversation, Outside, Reply, Request};
use super::value::{Value, schema};
use crate::diagnostic::{Diagnostic, Span};
use crate::labels::Labels;
use crate::syntax::ast::*;
use serde_json::Value as Json;
use std::collections::HashMap;

/// Why a run stopped before the end.
#[derive(Debug)]
pub enum Stop {
    Failed(Diagnostic),
    /// Something it needs isn't working for now. It can continue later.
    Paused(Diagnostic),
    /// It needs a person, and nobody is there. It can continue later.
    Waiting,
}

pub(super) type Result<T> = std::result::Result<T, Stop>;

pub fn run(
    program: &Program,
    labels: &Labels,
    agent: &Agent,
    inputs: Vec<Value>,
    outside: &mut dyn Outside,
) -> Result<Option<Value>> {
    let mut interpreter = Interpreter {
        program,
        labels,
        outside,
    };
    let inputs = inputs.into_iter().map(Tracked::trusted).collect();
    let output = interpreter.agent(agent, inputs, false)?;
    Ok(output.map(|output| output.value))
}

/// A value, and whether it's based on untrusted data.
#[derive(Clone)]
struct Tracked {
    value: Value,
    untrusted: bool,
}

impl Tracked {
    fn trusted(value: Value) -> Tracked {
        Tracked {
            value,
            untrusted: false,
        }
    }
}

struct Scope<'a> {
    agent: &'a Agent,
    names: HashMap<String, Tracked>,
    /// Whether untrusted data decided that the current line runs.
    untrusted_line: bool,
}

/// What to do after a line.
enum Next {
    Continue,
    Return(Option<Tracked>),
}

pub(super) struct Interpreter<'a> {
    pub(super) program: &'a Program,
    labels: &'a Labels,
    outside: &'a mut dyn Outside,
}

impl<'a> Interpreter<'a> {
    fn agent(
        &mut self,
        agent: &'a Agent,
        inputs: Vec<Tracked>,
        untrusted_line: bool,
    ) -> Result<Option<Tracked>> {
        let names = agent.inputs.iter().map(|input| input.name.text.clone());
        let mut scope = Scope {
            agent,
            names: names.zip(inputs).collect(),
            untrusted_line,
        };
        match self.block(&agent.body, &mut scope)? {
            Next::Return(output) => Ok(output),
            Next::Continue => Ok(None),
        }
    }

    fn block(&mut self, block: &'a [Statement], scope: &mut Scope<'a>) -> Result<Next> {
        for statement in block {
            if let Next::Return(output) = self.statement(statement, scope)? {
                return Ok(Next::Return(output));
            }
        }
        Ok(Next::Continue)
    }

    fn statement(&mut self, statement: &'a Statement, scope: &mut Scope<'a>) -> Result<Next> {
        match statement {
            Statement::Assign { name, value } => {
                let mut value = self.expr(value, scope)?;
                value.untrusted |= scope.untrusted_line;
                scope.names.insert(name.text.clone(), value);
            }
            Statement::Call(call) => {
                self.call(call, scope)?;
            }
            Statement::If {
                condition,
                then,
                otherwise,
            } => {
                let (condition, untrusted) = self.bool(condition, scope)?;
                let branch = if condition { then } else { otherwise };
                return self.decided_block(branch, untrusted, scope);
            }
            Statement::For { item, list, body } => {
                let list = self.expr(list, scope)?;
                let Value::List(items) = list.value else {
                    unreachable!("`types` checks this")
                };
                for value in items {
                    let untrusted = list.untrusted;
                    let value = Tracked { value, untrusted };
                    scope.names.insert(item.text.clone(), value);
                    let next = self.decided_block(body, untrusted, scope)?;
                    if let Next::Return(_) = next {
                        return Ok(next);
                    }
                }
            }
            Statement::Return { value, .. } => {
                let mut output = match value {
                    Some(value) => Some(self.expr(value, scope)?),
                    None => None,
                };
                if let Some(output) = &mut output {
                    output.untrusted |= scope.untrusted_line;
                }
                return Ok(Next::Return(output));
            }
        }
        Ok(Next::Continue)
    }

    /// Runs a block that a condition or list decided to run.
    fn decided_block(
        &mut self,
        block: &'a [Statement],
        untrusted: bool,
        scope: &mut Scope<'a>,
    ) -> Result<Next> {
        let before = scope.untrusted_line;
        scope.untrusted_line |= untrusted;
        let next = self.block(block, scope)?;
        scope.untrusted_line = before;
        Ok(next)
    }

    fn expr(&mut self, expr: &'a Expr, scope: &mut Scope<'a>) -> Result<Tracked> {
        let output = self.call(expr, scope)?;
        Ok(output.expect("`types` checks that this returns something"))
    }

    /// Like `expr`, but allows agents that don't return anything.
    fn call(&mut self, expr: &'a Expr, scope: &mut Scope<'a>) -> Result<Option<Tracked>> {
        let output = match &expr.kind {
            ExprKind::Text(parts) => self.text(parts, scope)?,
            ExprKind::Number(number) => Tracked::trusted(Value::Number(*number)),
            ExprKind::Bool(value) => Tracked::trusted(Value::Bool(*value)),
            ExprKind::Name(name) => scope.names[name].clone(),
            ExprKind::List(items) => {
                let (items, untrusted) = self.all(items, scope)?;
                let value = Value::List(items);
                Tracked { value, untrusted }
            }
            ExprKind::Field(record, field) => {
                let record = self.expr(record, scope)?;
                let untrusted = record.untrusted;
                let Value::Record(fields) = record.value else {
                    unreachable!("`types` checks this")
                };
                let found = fields.into_iter().find(|(name, _)| *name == field.text);
                let (_, value) = found.expect("`types` checks this");
                Tracked { value, untrusted }
            }
            ExprKind::Not(inner) => {
                let (value, untrusted) = self.bool(inner, scope)?;
                let value = Value::Bool(!value);
                Tracked { value, untrusted }
            }
            ExprKind::Negate(inner) => {
                let (number, untrusted) = self.number(inner, scope)?;
                let value = Value::Number(-number);
                Tracked { value, untrusted }
            }
            ExprKind::Binary(operator, left, right) => {
                self.binary(*operator, left, right, expr.span, scope)?
            }
            ExprKind::CallTool {
                tool,
                inputs,
                approval,
            } => self.use_tool(tool, inputs, *approval, expr.span, scope)?,
            ExprKind::CallAgent { agent, inputs } => {
                let program = self.program;
                let agent = program.agent(&agent.text).expect("`types` checks this");
                let mut values = Vec::new();
                for input in inputs {
                    values.push(self.expr(input, scope)?);
                }
                return self.agent(agent, values, scope.untrusted_line);
            }
            ExprKind::Ask(ask) => self.ask(ask, expr.span, scope)?,
        };
        Ok(Some(output))
    }

    fn all(
        &mut self,
        exprs: impl IntoIterator<Item = &'a Expr>,
        scope: &mut Scope<'a>,
    ) -> Result<(Vec<Value>, bool)> {
        let mut values = Vec::new();
        let mut untrusted = false;
        for expr in exprs {
            let output = self.expr(expr, scope)?;
            values.push(output.value);
            untrusted |= output.untrusted;
        }
        Ok((values, untrusted))
    }

    fn bool(&mut self, expr: &'a Expr, scope: &mut Scope<'a>) -> Result<(bool, bool)> {
        let output = self.expr(expr, scope)?;
        match output.value {
            Value::Bool(value) => Ok((value, output.untrusted)),
            _ => unreachable!("`types` checks this"),
        }
    }

    fn number(&mut self, expr: &'a Expr, scope: &mut Scope<'a>) -> Result<(f64, bool)> {
        let output = self.expr(expr, scope)?;
        match output.value {
            Value::Number(number) => Ok((number, output.untrusted)),
            _ => unreachable!("`types` checks this"),
        }
    }

    fn text(&mut self, parts: &'a [TextPart], scope: &mut Scope<'a>) -> Result<Tracked> {
        let mut text = String::new();
        let mut untrusted = false;
        for part in parts {
            match part {
                TextPart::Literal(literal) => text += literal,
                TextPart::Value(value) => {
                    let output = self.expr(value, scope)?;
                    text += &output.value.to_string();
                    untrusted |= output.untrusted;
                }
            }
        }
        let value = Value::Text(text);
        Ok(Tracked { value, untrusted })
    }

    fn binary(
        &mut self,
        operator: Operator,
        left: &'a Expr,
        right: &'a Expr,
        span: Span,
        scope: &mut Scope<'a>,
    ) -> Result<Tracked> {
        use Operator::*;
        if let And | Or = operator {
            let (value, untrusted) = self.bool(left, scope)?;
            // The right side only runs if the left side doesn't settle it.
            if value == (operator == Or) {
                let value = Value::Bool(value);
                return Ok(Tracked { value, untrusted });
            }
            let before = scope.untrusted_line;
            scope.untrusted_line |= untrusted;
            let mut output = self.expr(right, scope)?;
            scope.untrusted_line = before;
            output.untrusted |= untrusted;
            return Ok(output);
        }

        let left = self.expr(left, scope)?;
        let right = self.expr(right, scope)?;
        let untrusted = left.untrusted || right.untrusted;
        let value = match (operator, left.value, right.value) {
            (Equal, a, b) => Value::Bool(a == b),
            (NotEqual, a, b) => Value::Bool(a != b),
            (Add, Value::List(a), Value::List(b)) => Value::List([a, b].concat()),
            (_, Value::Number(a), Value::Number(b)) => match operator {
                Less => Value::Bool(a < b),
                LessOrEqual => Value::Bool(a <= b),
                Greater => Value::Bool(a > b),
                GreaterOrEqual => Value::Bool(a >= b),
                Add => finite(a + b, span)?,
                Subtract => finite(a - b, span)?,
                Multiply => finite(a * b, span)?,
                Divide => finite(a / b, span)?,
                Equal | NotEqual | And | Or => unreachable!("handled above"),
            },
            _ => unreachable!("`types` checks this"),
        };
        Ok(Tracked { value, untrusted })
    }

    fn use_tool(
        &mut self,
        tool: &'a Tool,
        inputs: &'a [ToolInput],
        approval: bool,
        span: Span,
        scope: &mut Scope<'a>,
    ) -> Result<Tracked> {
        let (values, untrusted) = self.all(inputs.iter().map(|i| &i.value), scope)?;
        let label = self.labels.of(tool);
        let needs_approval = label.risky && (untrusted || scope.untrusted_line);
        guard(scope.agent.allow.contains(tool), span)?;
        guard(approval || !needs_approval, span)?;

        let names = inputs.iter().map(|input| input.name.text.clone());
        let inputs: Vec<_> = names.zip(values.iter().map(Value::to_json)).collect();
        let name = tool.to_string();
        if approval {
            let (tool, inputs) = (name.clone(), inputs.clone());
            if self.request(Request::Approve { tool, inputs }, span)? != Json::Bool(true) {
                return Err(failed(
                    span,
                    format!("`{name}` wasn't approved, so it didn't run"),
                    "start a new run if you change your mind",
                ));
            }
        }
        let request = Request::UseTool {
            tool: name.clone(),
            inputs,
            risky: label.risky,
        };
        match self.use_tool_now(request, span)? {
            Ok(text) => Ok(Tracked {
                value: Value::Text(text),
                untrusted: untrusted || label.untrusted,
            }),
            Err(error) => Err(failed(
                span,
                format!("`{name}` failed: {error}"),
                "check the inputs it was given, then run it again",
            )),
        }
    }

    /// Returns the tool's text, or what the tool says went wrong.
    pub(super) fn use_tool_now(
        &mut self,
        request: Request,
        span: Span,
    ) -> Result<std::result::Result<String, String>> {
        let reply = self.request(request, span)?;
        Ok(match (reply.as_str(), reply["error"].as_str()) {
            (Some(text), _) => Ok(text.to_string()),
            (None, Some(error)) => Err(error.to_string()),
            (None, None) => Err(format!("it returned {reply} instead of text")),
        })
    }

    fn ask(&mut self, ask: &'a Ask, span: Span, scope: &mut Scope<'a>) -> Result<Tracked> {
        let prompt = self.expr(&ask.prompt, scope)?;
        let mut untrusted = prompt.untrusted;
        for tool in &ask.tools {
            let label = self.labels.of(tool);
            guard(scope.agent.allow.contains(tool) && !label.risky, span)?;
            untrusted |= label.untrusted;
        }
        let ty = ask.output.as_ref().map_or(&Type::Text, |output| &output.ty);
        let conversation = Conversation {
            prompt: prompt.value.to_string(),
            schema: schema(ty, self.program),
            tools: ask.tools.iter().map(Tool::to_string).collect(),
            max_steps: ask.max_steps,
            turns: Vec::new(),
        };
        let value = self.converse(conversation, ty, span)?;
        Ok(Tracked { value, untrusted })
    }

    pub(super) fn request(&mut self, request: Request, span: Span) -> Result<Json> {
        match self.outside.perform(&request) {
            Reply::Ready(reply) => Ok(reply),
            Reply::Waiting => Err(Stop::Waiting),
            Reply::Paused { message, fix } => {
                Err(Stop::Paused(Diagnostic::new(span, message, fix)))
            }
            Reply::Failed { message, fix } => Err(failed(span, message, fix)),
        }
    }
}

fn finite(number: f64, span: Span) -> Result<Value> {
    if number.is_finite() {
        return Ok(Value::Number(number));
    }
    let message = "this doesn't give a usable number";
    let fix = "check for a division by zero or a very large number";
    Err(failed(span, message, fix))
}

/// Stops if a rule is broken that `check` should have caught.
fn guard(holds: bool, span: Span) -> Result<()> {
    if holds {
        return Ok(());
    }
    let message = "stopped before breaking a safety rule that the checker missed";
    let fix = "this is a bug in Loveletter, so please report it";
    Err(failed(span, message, fix))
}

pub(super) fn failed(span: Span, message: impl Into<String>, fix: impl Into<String>) -> Stop {
    Stop::Failed(Diagnostic::new(span, message, fix))
}
