//! The real world: Claude, MCP servers and the person at the terminal.

use super::claude::Claude;
use super::mcp::Servers;
use super::outside::{Outside, Reply, Request};
use crate::project::Project;
use crate::terminal;
use anthropic::Client;
use tokio::runtime::{Builder, Runtime};

pub struct Real {
    runtime: Runtime,
    claude: Claude,
    servers: Servers,
}

impl Real {
    /// Starts the servers a program needs. Nothing is sent to Claude yet.
    pub fn start(project: &Project) -> Result<Real, String> {
        let settings = project.settings.clone().ok_or_else(|| {
            let file = project.folder().join("settings.letter");
            format!(
                "there's no settings file, so it isn't clear which model to use\n\
                 fix: create {} with the line: model = \"claude-opus-5-6\"",
                file.display()
            )
        })?;
        let client = Client::from_env().map_err(|error| format!("can't use Claude: {error}"))?;
        // A thread of its own keeps servers connected while a person decides.
        let runtime = Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .map_err(|error| format!("can't start: {error}"))?;
        let servers = runtime.block_on(Servers::start(project))?;
        let claude = Claude::new(client, settings);
        Ok(Real {
            runtime,
            claude,
            servers,
        })
    }
}

impl Outside for Real {
    fn perform(&mut self, request: &Request) -> Reply {
        match request {
            Request::AskModel { conversation, step } => {
                eprintln!("asking the model (step {step})");
                let tools = conversation.tools.iter();
                let tools: Vec<_> = tools.map(|tool| self.servers.info(tool)).collect();
                self.runtime
                    .block_on(self.claude.reply(conversation, &tools))
            }
            Request::UseTool {
                tool,
                inputs,
                risky,
            } => {
                eprintln!("using {tool}");
                self.runtime
                    .block_on(self.servers.use_tool(tool, inputs, *risky))
            }
            Request::Approve { tool, inputs } => {
                Reply::from_person(terminal::approve(tool, inputs))
            }
        }
    }
}

impl Drop for Real {
    fn drop(&mut self) {
        self.runtime.block_on(self.servers.stop());
    }
}
