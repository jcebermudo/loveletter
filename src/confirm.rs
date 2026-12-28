//! Remembers which `tools.letter` files a person has confirmed.
//!
//! The labels decide what needs approval, so an agent that edits them could
//! get around every other rule. Copies are kept in the person's home folder.

use crate::diagnostic::Source;
use serde_json::{Map, Value as Json};
use std::path::PathBuf;
use std::{env, fs, io};

/// What changed since a person last confirmed the labels, one line each.
/// `None` means nothing has.
pub fn changes(labels: &Source) -> io::Result<Option<Vec<String>>> {
    let confirmed = read()?;
    let old = confirmed.get(&key(labels)?).and_then(Json::as_str);
    if old == Some(&labels.text) || labels.text.is_empty() {
        return Ok(None);
    }
    let old: Vec<&str> = old.unwrap_or_default().lines().collect();
    let new: Vec<&str> = labels.text.lines().collect();
    let removed = old.iter().filter(|line| !new.contains(line));
    let added = new.iter().filter(|line| !old.contains(line));
    let removed = removed.map(|line| format!("- {line}"));
    Ok(Some(
        removed
            .chain(added.map(|line| format!("+ {line}")))
            .collect(),
    ))
}

pub fn confirm(labels: &Source) -> io::Result<()> {
    let mut confirmed = read()?;
    confirmed.insert(key(labels)?, Json::from(labels.text.as_str()));
    let path = store()?;
    fs::create_dir_all(path.with_file_name(""))?;
    fs::write(path, Json::Object(confirmed).to_string())
}

fn read() -> io::Result<Map<String, Json>> {
    match fs::read_to_string(store()?) {
        Ok(text) => Ok(serde_json::from_str(&text)?),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Map::new()),
        Err(error) => Err(error),
    }
}

fn store() -> io::Result<PathBuf> {
    let home = env::home_dir().ok_or(io::Error::other("can't find your home folder"))?;
    Ok(home.join(".loveletter").join("confirmed.json"))
}

fn key(labels: &Source) -> io::Result<String> {
    if labels.text.is_empty() {
        return Ok(String::new());
    }
    Ok(fs::canonicalize(&labels.name)?.display().to_string())
}
