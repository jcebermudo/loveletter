//! A small MCP server for tests. It speaks the protocol by hand, so it also
//! checks that we understand servers built without our library.
//!
//! Its one argument is a file, where `send` adds a line for each email.

use serde_json::{Value as Json, json};
use std::fs::OpenOptions;
use std::io::{self, BufRead, Write};

fn main() {
    // This would clear the screen if it ever reached a terminal.
    eprintln!("\u{1b}[2Jready");
    for line in io::stdin().lock().lines() {
        let request: Json = serde_json::from_str(&line.unwrap()).unwrap();
        let Some(id) = request.get("id") else {
            continue;
        };
        let reply = match answer(&request) {
            Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
            Err(message) => {
                json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32602, "message": message}})
            }
        };
        println!("{reply}");
    }
}

fn answer(request: &Json) -> Result<Json, String> {
    match request["method"].as_str().unwrap() {
        "initialize" => Ok(json!({
            "protocolVersion": request["params"]["protocolVersion"],
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "test", "version": "1"},
        })),
        "tools/list" => {
            let tool = |name: &str, input: &str| {
                json!({
                    "name": name,
                    "description": format!("The {name} tool"),
                    "inputSchema": {"type": "object", "properties": {input: {"type": "string"}}},
                })
            };
            Ok(json!({"tools": [
                tool("search-pages", "query"),
                tool("send", "to"),
                tool("sees", "variable"),
                tool("fails", "how"),
            ]}))
        }
        "tools/call" => use_tool(&request["params"]),
        method => Err(format!("unknown method {method}")),
    }
}

fn use_tool(params: &Json) -> Result<Json, String> {
    let inputs = &params["arguments"];
    let text = match params["name"].as_str().unwrap() {
        "search-pages" => format!("a page about {}", inputs["query"].as_str().unwrap()),
        "send" => {
            let path = std::env::args().nth(1).unwrap();
            let mut options = OpenOptions::new();
            let mut file = options.create(true).append(true).open(path).unwrap();
            writeln!(file, "{inputs}").unwrap();
            "sent".to_string()
        }
        "sees" => {
            let value = std::env::var(inputs["variable"].as_str().unwrap());
            value.unwrap_or("nothing".to_string())
        }
        _ if inputs["how"] == "refuse" => return Err("bad inputs".to_string()),
        _ if inputs["how"] == "crash" => std::process::exit(1),
        _ => {
            let content = json!([{"type": "text", "text": "it broke\u{1b}[2J"}]);
            return Ok(json!({"content": content, "isError": true}));
        }
    };
    io::stdout().flush().unwrap();
    Ok(json!({"content": [{"type": "text", "text": text}]}))
}
