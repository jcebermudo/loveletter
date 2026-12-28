//! Runs a program, and continues runs that stopped to wait.
//!
//! A run can stop at any moment and continue in another process, so the same
//! program works in a terminal, on a server or in a serverless function.

pub mod fake;
pub mod interpreter;
mod log;
pub mod outside;
pub mod value;

use crate::project::Project;
use crate::syntax::ast::{Agent, Program};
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

/// Starts a run. An error means it never started.
pub fn start(
    project: &Project,
    inputs: Map<String, Json>,
    outside: &mut dyn Outside,
) -> Result<Run, String> {
    let values = read_inputs(project.main_agent()?, &inputs, &project.program)?;
    let program = project.path.file_name().unwrap_or_default();
    let first = json!({"start": {"program": program.to_string_lossy(), "inputs": inputs}});
    let log = Log::create(&project.folder().join("runs"), first)
        .map_err(|error| format!("can't create a log: {error}"))?;
    run(project, values, log, outside)
}

/// The program a log belongs to.
pub fn program_of(log: &Path) -> Result<PathBuf, String> {
    let start = log::read_start(log)?;
    let program = start["program"].as_str().ok_or("this log has no program")?;
    // Logs are kept in `runs`, inside the agent's folder.
    let folder = log.parent().unwrap_or(Path::new("")).join("..");
    Ok(folder.join(program))
}

/// Continues a run from its log.
pub fn resume(project: &Project, log: &Path, outside: &mut dyn Outside) -> Result<Run, String> {
    let start = log::read_start(log)?;
    let inputs = start["inputs"]
        .as_object()
        .ok_or("this log has no inputs")?;
    let values = read_inputs(project.main_agent()?, inputs, &project.program)?;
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
        Err(Stop::Waiting) => None,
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

fn read_inputs(
    agent: &Agent,
    inputs: &Map<String, Json>,
    program: &Program,
) -> Result<Vec<Value>, String> {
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
