//! The log of a run, which is also what lets the run continue later.
//!
//! Each line is a JSON object. The first is `start`. Then each thing the
//! program needed from outside is a `request` followed by its `reply`. A
//! finished run ends with `done` or `failed`.
//!
//! To continue a run, the program starts over and gets its earlier replies
//! from the log, so nothing that already happened is done twice.

use super::outside::{Outside, Reply, Request};
use serde_json::{Value as Json, json};
use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

pub struct Log {
    pub path: PathBuf,
    /// Locked, so a run can't continue in two places at once.
    file: File,
    past: VecDeque<Past>,
}

/// Something that already happened, or started to.
struct Past {
    request: Json,
    reply: Option<Json>,
}

impl Log {
    /// Creates the next log in a folder: `1.jsonl`, `2.jsonl` and so on.
    pub fn create(folder: &Path, first: Json) -> io::Result<Log> {
        create_folder(folder)?;
        let mut number = 1;
        let (path, file) = loop {
            let path = folder.join(format!("{number}.jsonl"));
            match OpenOptions::new().append(true).create_new(true).open(&path) {
                Ok(file) => break (path, file),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => number += 1,
                Err(error) => return Err(error),
            }
        };
        file.try_lock()?;
        let past = VecDeque::new();
        let mut log = Log { path, file, past };
        log.write(&first)?;
        Ok(log)
    }

    /// Opens the log of a run that hasn't finished.
    pub fn open(path: &Path) -> Result<Log, String> {
        let explain = |error: io::Error| format!("can't open {}: {error}", path.display());
        let mut options = OpenOptions::new();
        let mut file = options
            .read(true)
            .append(true)
            .open(path)
            .map_err(explain)?;
        file.try_lock()
            .map_err(|_| "this run is already going somewhere else".to_string())?;
        let mut text = String::new();
        file.read_to_string(&mut text).map_err(explain)?;

        // A crash can leave half a line at the end. It never took effect.
        let whole = text.rfind('\n').map_or(0, |i| i + 1);
        file.set_len(whole as u64).map_err(explain)?;

        let mut past: VecDeque<Past> = VecDeque::new();
        for line in text[..whole].lines().skip(1) {
            let mut line = parse(line)?;
            if line.get("done").is_some() || line.get("failed").is_some() {
                return Err("this run has already finished".to_string());
            }
            if line.get("request").is_some() {
                let request = line["request"].take();
                past.push_back(Past {
                    request,
                    reply: None,
                });
            } else if let Some(last) = past.back_mut() {
                last.reply = Some(line["reply"].take());
            }
        }
        let path = path.to_path_buf();
        Ok(Log { path, file, past })
    }

    /// Adds a line, and waits until it's safely on disk.
    pub fn write(&mut self, line: &Json) -> io::Result<()> {
        self.file.write_all(format!("{line}\n").as_bytes())?;
        self.file.sync_data()
    }
}

/// Creates the folder for logs. They can hold private data, so git ignores it.
pub fn create_folder(folder: &Path) -> io::Result<()> {
    fs::create_dir_all(folder)?;
    fs::write(folder.join(".gitignore"), "*\n")
}

pub fn read_start(path: &Path) -> Result<Json, String> {
    let text = fs::read_to_string(path)
        .map_err(|error| format!("can't read {}: {error}", path.display()))?;
    let mut first = parse(text.lines().next().unwrap_or_default())?;
    Ok(first["start"].take())
}

fn parse(line: &str) -> Result<Json, String> {
    let json: Json = serde_json::from_str(line).map_err(|_| "this isn't a run's log")?;
    match json.is_object() {
        true => Ok(json),
        false => Err("this isn't a run's log".to_string()),
    }
}

/// Answers from the log where it can, and otherwise asks and writes it down.
pub struct Logged<'a> {
    log: &'a mut Log,
    outside: &'a mut dyn Outside,
}

impl<'a> Logged<'a> {
    pub fn new(log: &'a mut Log, outside: &'a mut dyn Outside) -> Self {
        Logged { log, outside }
    }

    fn write(&mut self, line: Json) -> Result<(), Reply> {
        self.log.write(&line).map_err(|error| Reply::Failed {
            message: format!("can't write to the run's log: {error}"),
            fix: "check that there's space on the disk and the file can be changed".to_string(),
        })
    }

    fn answer(&mut self, request: &Request) -> Result<Json, Reply> {
        match self.log.past.pop_front() {
            // Write it down first, so a crash can't hide that it started.
            None => self.write(json!({"request": request.to_json()}))?,
            Some(past) if past.request != request.to_json() => {
                return Err(Reply::Failed {
                    message: "the program has changed since this run started".to_string(),
                    fix: "start a new run".to_string(),
                });
            }
            Some(past) => match (past.reply, request) {
                (Some(reply), _) => return Ok(reply),
                (
                    None,
                    Request::UseTool {
                        tool, risky: true, ..
                    },
                ) => {
                    return Err(Reply::Failed {
                        message: format!("`{tool}` may or may not have finished before a crash"),
                        fix: "check whether it happened, then start a new run".to_string(),
                    });
                }
                (None, _) => {}
            },
        }
        match self.outside.perform(request) {
            Reply::Ready(reply) => {
                self.write(json!({"reply": reply}))?;
                Ok(reply)
            }
            other => Err(other),
        }
    }
}

impl Outside for Logged<'_> {
    fn perform(&mut self, request: &Request) -> Reply {
        self.answer(request).map_or_else(|stop| stop, Reply::Ready)
    }
}
