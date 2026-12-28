//! The `letter` command.

use loveletter::diagnostic::Source;
use loveletter::project::{LoadError, Project};
use loveletter::run::fake::Fake;
use loveletter::run::interpreter::Stop;
use loveletter::run::outside::Outside;
use loveletter::run::real::Real;
use loveletter::run::{self, Run};
use loveletter::syntax::ast::{Agent, Type};
use loveletter::{confirm, terminal};
use serde_json::{Map, Value as Json};
use std::io::{self, IsTerminal};
use std::path::Path;
use std::process::ExitCode;

const USAGE: &str = "\
Usage:
  letter check <agent>                            find problems
  letter run <agent> [name=value ...]             run with Claude and real tools
  letter run <agent> --fake [name=value ...]      run with a fake model and tools
  letter resume <log>                             continue a run that stopped to wait

<agent> is a folder like examples/outreach, or a .letter file.";

/// Why a command didn't finish. Each one has its own exit code.
enum Exit {
    /// 1: the program has problems, or its run failed.
    Problems(String),
    /// 2: the command couldn't start.
    CannotStart(String),
    /// 3: the run stopped partway, and can continue later.
    CanContinue(String),
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args[..] {
        ["check", agent] => check(agent),
        ["run", agent, "--fake", ref inputs @ ..] => start(agent, inputs, true),
        ["run", agent, ref inputs @ ..] => start(agent, inputs, false),
        ["resume", log] => resume(log),
        _ => Err(Exit::CannotStart(USAGE.to_string())),
    };
    let (code, message) = match result {
        Ok(()) => return ExitCode::SUCCESS,
        Err(Exit::Problems(message)) => (1, message),
        Err(Exit::CannotStart(message)) => (2, message),
        Err(Exit::CanContinue(message)) => (3, message),
    };
    // It can quote a model or a web page, so it's made safe to print.
    eprintln!("{}", terminal::printable(&message));
    ExitCode::from(code)
}

fn check(agent: &str) -> Result<(), Exit> {
    load(Path::new(agent))?;
    println!("{agent}: no problems found");
    Ok(())
}

fn start(agent: &str, inputs: &[&str], fake: bool) -> Result<(), Exit> {
    let project = load(Path::new(agent))?;
    let main_agent = project.main_agent().map_err(Exit::CannotStart)?;
    let inputs = read_inputs(main_agent, inputs).map_err(Exit::CannotStart)?;
    run::read_inputs(&project, &inputs).map_err(Exit::CannotStart)?;
    let mut world = world(&project, fake)?;
    let run = run::start(&project, inputs, fake, &mut *world).map_err(Exit::CannotStart)?;
    finish(&project, run)
}

fn resume(log: &str) -> Result<(), Exit> {
    let log = Path::new(log);
    let started = run::started(log).map_err(Exit::CannotStart)?;
    let project = load(&started.program)?;
    let mut world = world(&project, started.fake)?;
    let run = run::resume(&project, log, &mut *world).map_err(Exit::CannotStart)?;
    finish(&project, run)
}

/// Gets the model and tools ready. This can start programs named in
/// `tools.letter`, so a person has to confirm that file first.
fn world(project: &Project, fake: bool) -> Result<Box<dyn Outside>, Exit> {
    labels_confirmed(&project.labels_file)?;
    if fake {
        return Ok(Box::new(Fake));
    }
    let real = Real::start(project).map_err(Exit::CannotStart)?;
    Ok(Box::new(real))
}

fn load(path: &Path) -> Result<Project, Exit> {
    Project::load(path).map_err(|error| match error {
        LoadError::Unreadable(error) => Exit::CannotStart(error.to_string()),
        LoadError::Problems(problems) => Exit::Problems(problems.join("\n")),
    })
}

/// Reads `name=value` inputs. Text is taken as it is, and the rest is JSON.
fn read_inputs(agent: &Agent, inputs: &[&str]) -> Result<Map<String, Json>, String> {
    let mut values = Map::new();
    for input in inputs {
        let (name, value) = input
            .split_once('=')
            .ok_or(format!("`{input}` should look like name=value"))?;
        let declared = agent.inputs.iter().find(|i| i.name.text == name);
        let json = match declared.map(|input| &input.ty.ty) {
            Some(Type::Text) | None => Json::from(value),
            Some(ty) => serde_json::from_str(value)
                .map_err(|_| format!("`{name}` has to be a {ty} written as JSON"))?,
        };
        values.insert(name.to_string(), json);
    }
    Ok(values)
}

fn labels_confirmed(labels: &Source) -> Result<(), Exit> {
    let failed = |error| Exit::CannotStart(format!("can't check confirmed labels: {error}"));
    let Some(changes) = confirm::changes(labels).map_err(failed)? else {
        return Ok(());
    };
    match terminal::confirm_labels(&labels.name, &changes) {
        Some(true) => confirm::confirm(labels).map_err(failed),
        Some(false) => Err(Exit::CannotStart("Fix the labels, then run again.".into())),
        None => Err(Exit::CannotStart(format!(
            "{} is new or has changed, and a person has to confirm it. \
             Run this in a terminal first.",
            labels.name
        ))),
    }
}

fn finish(project: &Project, run: Run) -> Result<(), Exit> {
    let log = run.log.display();
    match run.result {
        Ok(output) => {
            match output.map(|output| output.to_string()) {
                Some(output) if io::stdout().is_terminal() => {
                    println!("{}", terminal::printable(&output));
                }
                Some(output) => println!("{output}"),
                None => {}
            }
            eprintln!("log: {log}");
            Ok(())
        }
        Err(Stop::Failed(problem)) => {
            let problem = project.source.render(&problem);
            Err(Exit::Problems(format!("{problem}log: {log}")))
        }
        Err(Stop::Paused(problem)) => {
            let problem = project.source.render(&problem);
            Err(Exit::CanContinue(format!(
                "{problem}Then continue the run. Nothing it already did is done again:\n  \
                 letter resume {log}"
            )))
        }
        Err(Stop::Waiting) => Err(Exit::CanContinue(format!(
            "Waiting for a person to approve the next step. To continue, run this in a terminal:\n  \
             letter resume {log}"
        ))),
    }
}
