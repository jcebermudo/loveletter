//! Runs a program, and continues runs that stopped to wait.
//!
//! A run can stop at any moment and continue in another process, so the same
//! program works in a terminal, on a server or in a serverless function.

mod ask;
pub mod claude;
pub mod fake;
pub mod interpreter;
mod log;
pub mod mcp;
pub mod outside;
pub mod real;
pub mod value;

use crate::project::Project;
use interpreter::Stop;
use log::{Log, Logged};
use outside::Outside;
use serde_json::{Map, Value as Json, json};
use std::path::{Path, PathBuf};
use value::Value;

pub struct Run {
    pub log: PathBuf,
    /// What the agent returned, or why it stopped.
    pub result: Result<Option<Value>, Stop>,
}

/// What a log says about how its run started.
pub struct Started {
    pub program: PathBuf,
    /// Whether the model and tools are fake. A run has to continue the way it
    /// started, or a rehearsal could end by sending a real email.
    pub fake: bool,
}

/// Starts a run. An error means it never started.
pub fn start(
    project: &Project,
    inputs: Map<String, Json>,
    fake: bool,
    outside: &mut dyn Outside,
) -> Result<Run, String> {
    let values = read_inputs(project, &inputs)?;
    let program = project.path.file_name().unwrap_or_default();
    let program = program.to_string_lossy();
    let first = json!({"start": {"program": program, "fake": fake, "inputs": inputs}});
    let log = Log::create(&logs_folder(project), first)
        .map_err(|error| format!("can't create a log: {error}"))?;
    run(project, values, log, outside)
}

fn logs_folder(project: &Project) -> PathBuf {
    project.folder().join("runs")
}

pub fn started(log: &Path) -> Result<Started, String> {
    let start = log::read_start(log)?;
    let (Some(program), Some(fake)) = (start["program"].as_str(), start["fake"].as_bool()) else {
        return Err("this log doesn't say how its run started".to_string());
    };
    // Logs are kept in `runs`, inside the agent's folder.
    let folder = log.parent().unwrap_or(Path::new("")).join("..");
    let program = folder.join(program);
    Ok(Started { program, fake })
}

/// Continues a run from its log.
pub fn resume(project: &Project, log: &Path, outside: &mut dyn Outside) -> Result<Run, String> {
    let start = log::read_start(log)?;
    let inputs = start["inputs"]
        .as_object()
        .ok_or("this log has no inputs")?;
    let values = read_inputs(project, inputs)?;
    run(project, values, Log::open(log)?, outside)
}

fn run(
    project: &Project,
    inputs: Vec<Value>,
    mut log: Log,
    outside: &mut dyn Outside,
) -> Result<Run, String> {
    let agent = project.main_agent()?;
    let mut logged = Logged::new(&mut log, outside);
    let result = interpreter::run(
        &project.program,
        &project.labels,
        agent,
        inputs,
        &mut logged,
    );
    let last = match &result {
        Ok(output) => Some(json!({"done": output.as_ref().map(Value::to_json)})),
        Err(Stop::Failed(problem)) => Some(json!({"failed": problem.message})),
        Err(Stop::Paused(_) | Stop::Waiting) => None,
    };
    if let Some(last) = last {
        log.write(&last)
            .map_err(|error| format!("the run ended, but its log can't be written: {error}"))?;
    }
    Ok(Run {
        log: log.path,
        result,
    })
}

/// Turns the main agent's inputs into values, or says what's wrong with them.
pub fn read_inputs(project: &Project, inputs: &Map<String, Json>) -> Result<Vec<Value>, String> {
    let (agent, program) = (project.main_agent()?, &project.program);
    let known = |name: &String| agent.inputs.iter().any(|input| input.name.text == *name);
    if let Some(name) = inputs.keys().find(|name| !known(name)) {
        return Err(format!(
            "`{}` has no input called `{name}`",
            agent.name.text
        ));
    }
    let values = agent.inputs.iter().map(|input| {
        let name = &input.name.text;
        let json = inputs
            .get(name)
            .ok_or(format!("the input `{name}` is missing"))?;
        Value::from_json(json, &input.ty.ty, program).map_err(|error| format!("`{name}`: {error}"))
    });
    values.collect()
}
