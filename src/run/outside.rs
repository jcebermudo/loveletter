//! What a program can ask of the outside world. Everything else it does is
//! the same every time, which is what lets a run continue from its log.

use serde_json::{Value as Json, json};

#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    /// Get an answer from a model.
    Ask {
        prompt: String,
        /// The JSON Schema the answer has to fit.
        schema: Json,
        tools: Vec<String>,
        max_steps: Option<u32>,
    },
    /// Ask a person whether a tool can be used with these inputs.
    Approve {
        tool: String,
        inputs: Vec<(String, Json)>,
    },
    UseTool {
        tool: String,
        inputs: Vec<(String, Json)>,
        risky: bool,
    },
}

pub enum Reply {
    Ready(Json),
    /// Nobody is there to answer yet.
    Waiting,
    Failed {
        message: String,
        fix: String,
    },
}

pub trait Outside {
    fn perform(&mut self, request: &Request) -> Reply;
}

/// Lets tests stand in for the outside world with a closure.
impl<F: FnMut(&Request) -> Reply> Outside for F {
    fn perform(&mut self, request: &Request) -> Reply {
        self(request)
    }
}

impl Request {
    /// How the request looks in a log.
    pub fn to_json(&self) -> Json {
        let object = |inputs: &[(String, Json)]| Json::Object(inputs.iter().cloned().collect());
        match self {
            Request::Ask {
                prompt,
                schema,
                tools,
                max_steps,
            } => json!({
                "ask": prompt, "schema": schema, "tools": tools, "max_steps": max_steps,
            }),
            Request::Approve { tool, inputs } => {
                json!({"approve": tool, "inputs": object(inputs)})
            }
            Request::UseTool { tool, inputs, .. } => {
                json!({"use": tool, "inputs": object(inputs)})
            }
        }
    }
}
