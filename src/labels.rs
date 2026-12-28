//! The safety labels in `tools.letter`.

use crate::diagnostic::{Diagnostic, Result};
use crate::syntax::ast::{Name, TextPart, Tool};
use crate::syntax::cursor::Cursor;
use crate::syntax::lexer::Token;
use std::collections::HashMap;

/// Every server in `tools.letter`, by name.
#[derive(Default, Debug)]
pub struct Labels {
    servers: HashMap<String, Server>,
}

#[derive(Debug)]
struct Server {
    /// The command that starts the server.
    #[allow(dead_code, reason = "used once `letter run` exists")]
    command: String,
    tools: HashMap<String, Label>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Label {
    pub untrusted: bool,
    pub risky: bool,
    /// False if `tools.letter` doesn't mention the tool.
    pub listed: bool,
}

impl Label {
    /// We know nothing about an unlisted tool, so we assume the worst.
    const UNLISTED: Label = Label {
        untrusted: true,
        risky: true,
        listed: false,
    };
}

impl Labels {
    pub fn parse(source: &str) -> Result<Labels> {
        let mut c = Cursor::new(source)?;
        let mut servers = HashMap::new();
        while !c.at_end() {
            let (name, server) = server(&mut c)?;
            insert_once(&mut servers, name, server)?;
        }
        Ok(Labels { servers })
    }

    pub fn has_server(&self, name: &str) -> bool {
        self.servers.contains_key(name)
    }

    pub fn of(&self, tool: &Tool) -> Label {
        let server = self.servers.get(&tool.server);
        let label = server.and_then(|server| server.tools.get(&tool.name));
        label.copied().unwrap_or(Label::UNLISTED)
    }
}

fn server(c: &mut Cursor) -> Result<(Name, Server)> {
    c.expect("server")?;
    let name = c.name("a server name")?;
    c.expect("=")?;
    let command = command(c)?;
    let mut tools = HashMap::new();
    for (name, label) in c.block(tool_label)? {
        insert_once(&mut tools, name, label)?;
    }
    Ok((name, Server { command, tools }))
}

fn command(c: &mut Cursor) -> Result<String> {
    let text = match c.peek() {
        Token::Text(parts) => parts.clone(),
        _ => return Err(c.unexpected("a command in quotes", "write how to start the server")),
    };
    let (_, span) = c.advance();
    match &text[..] {
        [TextPart::Literal(command)] => Ok(command.clone()),
        _ => Err(Diagnostic::new(
            span,
            "a server's command has to be plain text",
            "write the command without `{...}`",
        )),
    }
}

fn tool_label(c: &mut Cursor) -> Result<(Name, Label)> {
    let name = c.word("a tool name")?;
    c.expect(":")?;
    let words = c.list(|c| c.word("a label"))?;
    c.end_line()?;

    let has = |label| words.iter().any(|word| word.text == label);
    let known = ["untrusted", "risky", "safe"];
    if let Some(word) = words.iter().find(|w| !known.contains(&w.text.as_str())) {
        return Err(Diagnostic::new(
            word.span,
            format!("`{}` isn't a label", word.text),
            "use `untrusted`, `risky`, both, or `safe`",
        ));
    }
    if has("safe") && words.len() > 1 {
        return Err(Diagnostic::new(
            words[0].span.to(words[words.len() - 1].span),
            "a `safe` tool can't have other labels",
            "remove `safe`, or keep only `safe`",
        ));
    }
    let label = Label {
        untrusted: has("untrusted"),
        risky: has("risky"),
        listed: true,
    };
    Ok((name, label))
}

fn insert_once<T>(map: &mut HashMap<String, T>, name: Name, value: T) -> Result<()> {
    if map.contains_key(&name.text) {
        return Err(Diagnostic::new(
            name.span,
            format!("`{}` is listed twice", name.text),
            "keep one of them",
        ));
    }
    map.insert(name.text, value);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostic::Span;

    fn label(source: &str, server: &str, name: &str) -> Label {
        let span = Span { start: 0, end: 0 };
        let (server, name) = (server.to_string(), name.to_string());
        let tool = Tool { server, name, span };
        Labels::parse(source).unwrap().of(&tool)
    }

    fn error(source: &str) -> String {
        Labels::parse(source).unwrap_err().message
    }

    const FILES: &str = "server files = \"run\":\n    fetch: untrusted, risky\n    list: safe\n";

    #[test]
    fn reads_labels() {
        let fetch = label(FILES, "files", "fetch");
        assert!(fetch.untrusted && fetch.risky && fetch.listed);
        let list = label(FILES, "files", "list");
        assert!(!list.untrusted && !list.risky && list.listed);
    }

    #[test]
    fn assumes_the_worst_about_unlisted_tools() {
        assert_eq!(label(FILES, "files", "delete"), Label::UNLISTED);
        assert_eq!(label(FILES, "other", "fetch"), Label::UNLISTED);
    }

    #[test]
    fn rejects_unclear_labels() {
        let tool = |labels: &str| error(&format!("server a = \"run\":\n    x: {labels}\n"));
        assert!(tool("trusted").contains("`trusted` isn't a label"));
        assert!(tool("safe, risky").contains("can't have other labels"));
        assert!(tool("safe\n    x: risky").contains("listed twice"));
        assert!(error("server a = \"{b}\":\n    x: safe\n").contains("plain text"));
        assert!(error("agent a():\n    return\n").contains("expected `server`"));
    }
}
