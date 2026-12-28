//! The `letter` command.

use std::path::Path;
use std::process::ExitCode;

const USAGE: &str = "Usage: letter check <program.letter>";

/// Exit codes: 0 means no problems, 1 means problems found, 2 means the check couldn't run.
fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["check", file] => check(file),
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn check(file: &str) -> ExitCode {
    match loveletter::check_file(Path::new(file)) {
        Ok(problems) if problems.is_empty() => {
            println!("{file}: no problems found");
            ExitCode::SUCCESS
        }
        Ok(problems) => {
            eprintln!("{}", problems.join("\n"));
            ExitCode::from(1)
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(2)
        }
    }
}
