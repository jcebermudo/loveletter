//! What a program can ask of the outside world. Everything else it does is
//! the same every time, which is what lets a run continue from its log.

use serde_json::{Value as Json, json};

#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    /// Get a model's next reply in an `ask`. The reply has one of these:
    /// - `answer`: the answer, as JSON
    /// - `use`: a list of tools to use, each with an `id`, `tool` and `inputs`,
    ///   next to `message`, which is the whole reply as the model gave it
    /// - `no_answer`: why the reply can't be used
    AskModel {
        conversation: Conversation,
        /// Counts every reply in this `ask`, from 1.
        step: u32,
    },
    /// Ask a person whether a tool can be used with these inputs. The reply is
    /// true or false.
    Approve {
        tool: String,
        inputs: Vec<(String, Json)>,
    },
    /// Use a tool. The reply is its text, or an object with an `error`.
    UseTool {
        tool: String,
        inputs: Vec<(String, Json)>,
        risky: bool,
    },
}

/// An `ask` so far. It only ever grows, because models can reject a
/// conversation whose past has changed.
#[derive(Clone, Debug, PartialEq)]
pub struct Conversation {
    pub prompt: String,
    /// The JSON Schema the answer has to fit.
    pub schema: Json,
    pub tools: Vec<String>,
    pub max_steps: Option<u32>,
    pub turns: Vec<Turn>,
}

/// A reply that used tools, and what they returned.
#[derive(Clone, Debug, PartialEq)]
pub struct Turn {
    pub message: Json,
    pub results: Vec<ToolResult>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ToolResult {
    pub id: String,
    pub text: String,
    pub failed: bool,
}

pub enum Reply {
    Ready(Json),
    /// Nobody is there to answer yet.
    Waiting,
    /// It didn't work for now, and asking again later is safe.
    Paused {
        message: String,
        fix: String,
    },
    Failed {
        message: String,
        fix: String,
    },
}

impl Reply {
    /// A person's answer, or `None` if nobody is there.
    pub fn from_person(answer: Option<bool>) -> Reply {
        answer.map_or(Reply::Waiting, |answer| Reply::Ready(json!(answer)))
    }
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
            Request::AskModel {
                conversation,
                step: 1,
            } => json!({
                "ask": conversation.prompt,
                "schema": conversation.schema,
                "tools": conversation.tools,
                "max_steps": conversation.max_steps,
            }),
            // The lines above it in the log already hold the rest.
            Request::AskModel { step, .. } => json!({"ask_step": step}),
            Request::Approve { tool, inputs } => {
                json!({"approve": tool, "inputs": object(inputs)})
            }
            Request::UseTool { tool, inputs, .. } => {
                json!({"use": tool, "inputs": object(inputs)})
            }
        }
    }
}
