//! Starts the MCP servers in `tools.letter` and uses their tools.

use super::claude::ToolInfo;
use super::log;
use super::outside::Reply;
use crate::project::Project;
use rmcp::model::{
    CallToolRequestParams, CallToolResult, ClientCapabilities, ClientConfig, ContentBlock,
    Implementation, ResourceContents, Tool,
};
use rmcp::service::RunningService;
use rmcp::transport::TokioChildProcess;
use rmcp::{RoleClient, ServiceError, ServiceExt};
use serde_json::{Value as Json, json};
use std::collections::HashMap;
use std::fs::OpenOptions;
use std::path::Path;
use std::time::Duration;
use tokio::process::Command;
use tokio::time::timeout;

/// Long enough for a server that has to be downloaded first.
const START_TIMEOUT: Duration = Duration::from_secs(120);
const TOOL_TIMEOUT: Duration = Duration::from_secs(300);

/// Servers inherit your environment, except for what signs you in to Claude.
const PRIVATE_VARIABLES: [&str; 2] = ["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN"];

#[derive(Default)]
pub struct Servers {
    running: HashMap<String, Server>,
    /// Every tool the program is allowed to use, by names like `web.search`.
    tools: HashMap<String, FoundTool>,
}

struct Server {
    connection: RunningService<RoleClient, ClientConfig>,
    tools: Vec<Tool>,
}

struct FoundTool {
    server: String,
    /// What the server calls it.
    name: String,
    info: ToolInfo,
}

impl Servers {
    /// Starts the servers a program needs, and finds each tool on its `allow`
    /// lines, so a mistake shows up before the run does anything.
    pub async fn start(project: &Project) -> Result<Servers, String> {
        let mut servers = Servers::default();
        match servers.start_all(project).await {
            Ok(()) => Ok(servers),
            Err(error) => {
                servers.stop().await;
                Err(error)
            }
        }
    }

    async fn start_all(&mut self, project: &Project) -> Result<(), String> {
        for tool in project.program.agents.iter().flat_map(|a| &a.allow) {
            if !self.running.contains_key(&tool.server) {
                let command = project.labels.command(&tool.server);
                let command = command.expect("`permissions` checks this");
                let server = start_server(&tool.server, command, project.folder()).await?;
                self.running.insert(tool.server.clone(), server);
            }
            let found = find(&self.running[&tool.server].tools, &tool.name)
                .map_err(|error| format!("the server `{}` has {error}", tool.server))?;
            let info = ToolInfo {
                name: tool.to_string(),
                description: found.description.clone().unwrap_or_default().to_string(),
                inputs: Json::Object((*found.input_schema).clone()),
            };
            let found = FoundTool {
                server: tool.server.clone(),
                name: found.name.to_string(),
                info,
            };
            self.tools.insert(tool.to_string(), found);
        }
        Ok(())
    }

    pub fn info(&self, tool: &str) -> ToolInfo {
        self.tools[tool].info.clone()
    }

    pub async fn use_tool(&self, tool: &str, inputs: &[(String, Json)], risky: bool) -> Reply {
        let found = &self.tools[tool];
        let params = CallToolRequestParams::new(found.name.clone())
            .with_arguments(inputs.iter().cloned().collect());
        let call = self.running[&found.server].connection.call_tool(params);
        let problem = match timeout(TOOL_TIMEOUT, call).await {
            Ok(Ok(result)) if result.is_error == Some(true) => {
                return Reply::Ready(json!({"error": text(&result)}));
            }
            Ok(Ok(result)) => return Reply::Ready(json!(text(&result))),
            // The server turned the request down, so nothing happened.
            Ok(Err(ServiceError::McpError(error))) => {
                return Reply::Ready(json!({"error": error.message}));
            }
            Ok(Err(error)) => error.to_string(),
            Err(_) => "it took too long".to_string(),
        };
        if risky {
            return Reply::Failed {
                message: format!("`{tool}` may or may not have finished: {problem}"),
                fix: "check whether it happened, then start a new run".to_string(),
            };
        }
        Reply::Paused {
            message: format!("`{tool}` didn't answer: {problem}"),
            fix: format!("see what runs/{}.log says", found.server),
        }
    }

    /// Stops every server, giving each a moment to finish.
    pub async fn stop(&mut self) {
        for (_, server) in self.running.drain() {
            // It only fails if the server has already crashed.
            let _ = server.connection.cancel().await;
        }
    }
}

async fn start_server(name: &str, command: &str, folder: &Path) -> Result<Server, String> {
    let explain = |problem: String| {
        format!(
            "can't start the server `{name}`: {problem}\n\
             Its command in tools.letter is: {command}"
        )
    };
    let words = shlex::split(command).unwrap_or_default();
    let Some((program, arguments)) = words.split_first() else {
        return Err(explain("the command is empty or is missing a quote".into()));
    };
    let mut process = Command::new(program);
    process.args(arguments);
    if folder != Path::new("") {
        process.current_dir(folder);
    }
    for variable in PRIVATE_VARIABLES {
        process.env_remove(variable);
    }

    // What a server prints could imitate our questions, so keep it off the
    // screen.
    let logs = folder.join("runs");
    let log = log::create_folder(&logs).and_then(|()| {
        let mut options = OpenOptions::new();
        options
            .create(true)
            .append(true)
            .open(logs.join(format!("{name}.log")))
    });
    let log = log.map_err(|error| explain(format!("can't create its log: {error}")))?;
    let (process, _) = TokioChildProcess::builder(process)
        .stderr(log)
        .spawn()
        .map_err(|error| explain(error.to_string()))?;

    let us = Implementation::new("loveletter", env!("CARGO_PKG_VERSION"));
    let us = ClientConfig::new(ClientCapabilities::default(), us);
    let connect = async {
        let connection = us.serve(process).await.map_err(|error| error.to_string())?;
        let tools = connection.list_all_tools().await;
        let tools = tools.map_err(|error| error.to_string())?;
        Ok::<_, String>(Server { connection, tools })
    };
    let connected = timeout(START_TIMEOUT, connect).await;
    connected
        .unwrap_or(Err("it took too long".to_string()))
        .map_err(|problem| explain(format!("{problem}\nWhat it printed is in runs/{name}.log")))
}

/// Finds a tool by the name a program uses. Real names can have characters
/// that a program can't write, such as `-`, so there `_` stands for those.
fn find<'a>(tools: &'a [Tool], name: &str) -> Result<&'a Tool, String> {
    if let Some(tool) = tools.iter().find(|tool| tool.name == name) {
        return Ok(tool);
    }
    let same: Vec<&Tool> = tools.iter().filter(|t| written(&t.name) == name).collect();
    match same[..] {
        [tool] => Ok(tool),
        [] => {
            let names: Vec<String> = tools.iter().map(|tool| written(&tool.name)).collect();
            let names = names.join(", ");
            Err(format!("no tool called `{name}`. Its tools are: {names}"))
        }
        _ => Err(format!("more than one tool that `{name}` could mean")),
    }
}

/// How a program writes a tool's name.
fn written(name: &str) -> String {
    name.replace(|c: char| !c.is_ascii_alphanumeric(), "_")
}

/// Everything a tool returned, as text.
fn text(result: &CallToolResult) -> String {
    if let (true, Some(json)) = (result.content.is_empty(), &result.structured_content) {
        return json.to_string();
    }
    let blocks = result.content.iter().map(|block| match block {
        ContentBlock::Text(text) => text.text.clone(),
        ContentBlock::Image(_) => "[an image, left out]".to_string(),
        ContentBlock::Audio(_) => "[a sound, left out]".to_string(),
        ContentBlock::Resource(file) => match &file.resource {
            ResourceContents::TextResourceContents { text, .. } => text.clone(),
            ResourceContents::BlobResourceContents { uri, .. } => format!("[{uri}, left out]"),
            _ => "[a file, left out]".to_string(),
        },
        ContentBlock::ResourceLink(link) => format!("{}: {}", link.name, link.uri),
        _ => "[something else, left out]".to_string(),
    });
    blocks.collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn tools(names: &[&'static str]) -> Vec<Tool> {
        let tool = |name: &&'static str| Tool::new(*name, "", Arc::new(Default::default()));
        names.iter().map(tool).collect()
    }

    #[test]
    fn finds_tools_whose_names_cannot_be_written() {
        let tools = tools(&["read-page", "read_page", "get-sum", "a-b", "a.b"]);
        assert_eq!(find(&tools, "read_page").unwrap().name, "read_page");
        assert_eq!(find(&tools, "get_sum").unwrap().name, "get-sum");
        assert!(find(&tools, "a_b").unwrap_err().contains("more than one"));
        let error = find(&tools, "getsum").unwrap_err();
        assert!(error.contains("no tool called `getsum`"), "{error}");
        assert!(error.contains("get_sum"), "{error}");
    }

    #[test]
    fn turns_every_result_into_text() {
        let result = |json: Json| text(&serde_json::from_value(json).unwrap());
        let mixed = json!({"content": [
            {"type": "text", "text": "Bees"},
            {"type": "image", "data": "aGk=", "mimeType": "image/png"},
            {"type": "resource", "resource": {"uri": "file:///a", "text": "Honey"}},
            {"type": "resource", "resource": {"uri": "file:///b", "blob": "aGk="}},
            {"type": "resource_link", "name": "Wax", "uri": "file:///c"},
        ]});
        let expected = "Bees\n[an image, left out]\nHoney\n[file:///b, left out]\nWax: file:///c";
        assert_eq!(result(mixed), expected);
        assert_eq!(result(json!({"content": []})), "");
        let structured = json!({"content": [], "structuredContent": {"bees": 3}});
        assert_eq!(result(structured), r#"{"bees":3}"#);
    }
}
