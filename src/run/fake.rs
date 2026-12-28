//! A stand-in for models and tools, for trying a program without either.
//! Approvals still go to a real person.

use super::outside::{Outside, Reply, Request};
use crate::terminal;
use serde_json::{Value as Json, json};

pub struct Fake;

impl Outside for Fake {
    fn perform(&mut self, request: &Request) -> Reply {
        match request {
            Request::AskModel { conversation, .. } => {
                Reply::Ready(json!({"answer": value(&conversation.schema, "answer")}))
            }
            Request::UseTool { tool, .. } => Reply::Ready(json!(format!("fake {tool} result"))),
            Request::Approve { tool, inputs } => {
                Reply::from_person(terminal::approve(tool, inputs))
            }
        }
    }
}

/// Makes up a value that fits a schema.
fn value(schema: &Json, name: &str) -> Json {
    match schema["type"].as_str() {
        Some("string") => json!(format!("fake {name}")),
        Some("number") => json!(1),
        Some("boolean") => json!(true),
        Some("array") => json!([value(&schema["items"], name)]),
        _ => {
            let fields = schema["properties"].as_object().into_iter().flatten();
            let fields = fields.map(|(name, schema)| (name.clone(), value(schema, name)));
            Json::Object(fields.collect())
        }
    }
}
