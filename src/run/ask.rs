//! Runs one `ask`: the model replies, uses tools if it needs them, and answers.
//!
//! Each reply and each tool is its own request, so the log shows all of them
//! and a run can continue from the middle of an `ask`.

use super::interpreter::{Interpreter, Result, failed};
use super::outside::{Conversation, Request, ToolResult, Turn};
use super::value::Value;
use crate::diagnostic::Span;
use crate::syntax::ast::Type;
use serde_json::Value as Json;

/// How many unusable answers to accept before giving up.
const TRIES: u32 = 3;

impl Interpreter<'_> {
    pub(super) fn converse(
        &mut self,
        mut conversation: Conversation,
        ty: &Type,
        span: Span,
    ) -> Result<Value> {
        let steps = conversation.max_steps.unwrap_or(TRIES);
        let mut unusable = 0;
        let mut problem = None;
        for step in 1..=steps {
            let request = Request::AskModel {
                conversation: conversation.clone(),
                step,
            };
            let mut reply = self.request(request, span)?;
            if let Some(uses) = reply["use"].as_array() {
                problem = None;
                // No step is left to read what these tools would return.
                if step == steps {
                    break;
                }
                let mut results = Vec::new();
                for tool_use in uses {
                    results.push(self.use_for_model(tool_use, &conversation.tools, span)?);
                }
                let message = reply["message"].take();
                conversation.turns.push(Turn { message, results });
                continue;
            }
            let error = match reply.get("answer") {
                Some(answer) => match Value::from_json(answer, ty, self.program) {
                    Ok(value) => return Ok(value),
                    Err(error) => error,
                },
                None => reply["no_answer"].as_str().unwrap_or("empty").to_string(),
            };
            problem = Some(error);
            unusable += 1;
            if unusable == TRIES {
                break;
            }
        }
        Err(match problem {
            Some(problem) => failed(
                span,
                format!("the model's answer can't be used: {problem}"),
                "make the prompt clearer about what to answer, then run it again",
            ),
            None => failed(
                span,
                format!("the model used all {steps} steps without giving an answer"),
                "raise `max_steps`, or ask for less",
            ),
        })
    }

    /// Uses a tool the model asked for. If that fails, the model is told, so
    /// it can try something else.
    fn use_for_model(
        &mut self,
        tool_use: &Json,
        offered: &[String],
        span: Span,
    ) -> Result<ToolResult> {
        let text = |field: &str| tool_use[field].as_str().unwrap_or_default().to_string();
        let (id, tool) = (text("id"), text("tool"));
        let output = match tool_use["inputs"].as_object() {
            _ if !offered.contains(&tool) => Err(format!("there's no tool called {tool}")),
            None => Err("the inputs have to be an object".to_string()),
            Some(inputs) => {
                let request = Request::UseTool {
                    tool,
                    inputs: inputs.clone().into_iter().collect(),
                    // `ask` checked that none of the offered tools are risky.
                    risky: false,
                };
                self.use_tool_now(request, span)?
            }
        };
        let failed = output.is_err();
        let text = output.unwrap_or_else(|error| error);
        Ok(ToolResult { id, text, failed })
    }
}
