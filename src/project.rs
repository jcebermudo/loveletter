//! Loads an agent's files. A loaded project has always passed its checks.

use crate::check_text;
use crate::diagnostic::Source;
use crate::labels::Labels;
use crate::settings::Settings;
use crate::syntax::ast::{Agent, Program};
use std::path::{Path, PathBuf};
use std::{fs, io};

const LABELS_FILE: &str = "tools.letter";
const SETTINGS_FILE: &str = "settings.letter";

pub struct Project {
    pub path: PathBuf,
    pub source: Source,
    pub program: Program,
    pub labels: Labels,
    pub labels_file: Source,
    /// Only needed to run with a real model.
    pub settings: Option<Settings>,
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
        // Without the file no server is known, so any use of a tool is an error.
        let labels_file = read_if_present(&path.with_file_name(LABELS_FILE))?.unwrap_or_default();
        let labels = Labels::parse(&labels_file.text)
            .map_err(|problem| LoadError::Problems(vec![labels_file.render(&problem)]))?;
        let settings = match read_if_present(&path.with_file_name(SETTINGS_FILE))? {
            None => None,
            Some(file) => Some(
                Settings::parse(&file.text)
                    .map_err(|problem| LoadError::Problems(vec![file.render(&problem)]))?,
            ),
        };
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
            settings,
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

fn read_if_present(path: &Path) -> Result<Option<Source>, LoadError> {
    match Source::read(path) {
        Ok(source) => Ok(Some(source)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(LoadError::Unreadable(error)),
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
