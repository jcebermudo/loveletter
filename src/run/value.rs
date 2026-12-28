//! Values in a running program, and how they become JSON and back.

use crate::syntax::ast::{Program, Type};
use serde_json::{Map, Value as Json, json};
use std::fmt;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Text(String),
    Number(f64),
    Bool(bool),
    List(Vec<Value>),
    /// Fields in the order the record declares them.
    Record(Vec<(String, Value)>),
}

impl Value {
    pub fn to_json(&self) -> Json {
        // Every whole number up to here has an exact f64.
        const MAX_WHOLE: f64 = 9_007_199_254_740_992.0;
        match self {
            Value::Text(text) => json!(text),
            Value::Number(n) if n.fract() == 0.0 && n.abs() <= MAX_WHOLE => json!(*n as i64),
            Value::Number(n) => json!(n),
            Value::Bool(value) => json!(value),
            Value::List(items) => items.iter().map(Value::to_json).collect(),
            Value::Record(fields) => {
                let fields = fields.iter().map(|(name, v)| (name.clone(), v.to_json()));
                Json::Object(fields.collect())
            }
        }
    }

    pub fn from_json(json: &Json, ty: &Type, program: &Program) -> Result<Value, String> {
        let value = match (ty, json) {
            (Type::Text, Json::String(text)) => Some(Value::Text(text.clone())),
            (Type::Number, Json::Number(n)) => n.as_f64().map(Value::Number),
            (Type::Bool, Json::Bool(value)) => Some(Value::Bool(*value)),
            (Type::List(item), Json::Array(items)) => {
                let items = items.iter().map(|i| Value::from_json(i, item, program));
                Some(Value::List(items.collect::<Result<_, _>>()?))
            }
            (Type::Record(name), Json::Object(fields)) => Some(record(name, fields, program)?),
            _ => None,
        };
        value.ok_or_else(|| format!("expected {ty}, but got {json}"))
    }
}

fn record(name: &str, json: &Map<String, Json>, program: &Program) -> Result<Value, String> {
    let record = program.record(name).expect("`declarations` checks this");
    let fields = record.fields.iter().map(|field| {
        let name = &field.name.text;
        let json = json
            .get(name)
            .ok_or(format!("the field `{name}` is missing"))?;
        let value = Value::from_json(json, &field.ty.ty, program)
            .map_err(|error| format!("`{name}`: {error}"))?;
        Ok((name.clone(), value))
    });
    Ok(Value::Record(fields.collect::<Result<_, String>>()?))
}

/// How a value looks inside text. Lists and records are shown as JSON.
impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Value::Text(text) => write!(f, "{text}"),
            other => write!(f, "{}", other.to_json()),
        }
    }
}

/// The JSON Schema for a type, which tells a model what shape to answer in.
pub fn schema(ty: &Type, program: &Program) -> Json {
    match ty {
        Type::Text => json!({"type": "string"}),
        Type::Number => json!({"type": "number"}),
        Type::Bool => json!({"type": "boolean"}),
        Type::List(item) => json!({"type": "array", "items": schema(item, program)}),
        Type::Record(name) => {
            let record = program.record(name).expect("`declarations` checks this");
            let fields = record.fields.iter();
            let names: Vec<_> = fields.clone().map(|f| &f.name.text).collect();
            let types = fields.map(|f| (f.name.text.clone(), schema(&f.ty.ty, program)));
            json!({
                "type": "object",
                "properties": Json::Object(types.collect()),
                "required": names,
                "additionalProperties": false,
            })
        }
        Type::Nothing | Type::Unknown => unreachable!("these can't be written in a program"),
    }
}
