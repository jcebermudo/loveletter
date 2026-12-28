//! Loads an agent's files. A loaded project has always passed its checks.

use crate::check_text;
use crate::diagnostic::Source;
use crate::labels::Labels;
use crate::syntax::ast::{Agent, Program};
use std::path::{Path, PathBuf};
use std::{fs, io};

const LABELS_FILE: &str = "tools.letter";

pub struct Project {
    pub path: PathBuf,
    pub source: Source,
    pub program: Program,
    pub labels: Labels,
    pub labels_file: Source,
}

pub enum LoadError {
    Unreadable(io::Error),
    /// Problems in the files, ready to print.
    Problems(Vec<String>),
}

impl Project {
    /// Loads a `.letter` file, or the one named after a folder.
    pub fn load(path: &Path) -> Result<Project, LoadError> {
        let path = program_file(path).map_err(LoadError::Unreadable)?;
        let source = Source::read(&path).map_err(LoadError::Unreadable)?;
        let labels_file = match Source::read(&path.with_file_name(LABELS_FILE)) {
            // Without the file no server is known, so any use of a tool is an error.
            Err(error) if error.kind() == io::ErrorKind::NotFound => Source::default(),
            other => other.map_err(LoadError::Unreadable)?,
        };

        let labels = Labels::parse(&labels_file.text)
            .map_err(|problem| LoadError::Problems(vec![labels_file.render(&problem)]))?;
        let folder = path.parent().unwrap_or(Path::new(""));
        let program = check_text(&source.text, &labels, folder).map_err(|problems| {
            LoadError::Problems(problems.iter().map(|p| source.render(p)).collect())
        })?;
        Ok(Project {
            path,
            source,
            program,
            labels,
            labels_file,
        })
    }

    pub fn folder(&self) -> &Path {
        self.path.parent().unwrap_or(Path::new(""))
    }

    /// The agent named after the file, which is the one that runs.
    pub fn main_agent(&self) -> Result<&Agent, String> {
        let name = self.path.file_stem().unwrap_or_default().to_string_lossy();
        let agent = self.program.agent(&name);
        agent.ok_or(format!(
            "{} has no agent called `{name}`. The agent that runs is the one named after its file",
            self.path.display()
        ))
    }
}

fn program_file(path: &Path) -> io::Result<PathBuf> {
    if !path.is_dir() {
        return Ok(path.to_path_buf());
    }
    let folder = fs::canonicalize(path)?;
    let name = folder.file_name().unwrap_or_default().to_string_lossy();
    Ok(path.join(format!("{name}.letter")))
}
