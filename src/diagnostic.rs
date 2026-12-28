//! Errors that say what's wrong, where, why and how to fix it.

use std::path::Path;
use std::{fs, io};

pub type Result<T> = std::result::Result<T, Diagnostic>;

/// A range of bytes in a source file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    /// The range from the start of this span to the end of another.
    pub fn to(self, other: Span) -> Span {
        Span {
            start: self.start,
            end: other.end,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Diagnostic {
    pub span: Span,
    pub message: String,
    /// The steps that led to the problem, in order.
    pub why: Vec<Reason>,
    pub fix: String,
}

#[derive(Clone, Debug)]
pub struct Reason {
    pub span: Span,
    pub message: String,
}

impl Diagnostic {
    pub fn new(span: Span, message: impl Into<String>, fix: impl Into<String>) -> Self {
        Diagnostic {
            span,
            message: message.into(),
            why: Vec::new(),
            fix: fix.into(),
        }
    }
}

/// A source file, kept so that problems can quote it.
#[derive(Clone, Default)]
pub struct Source {
    pub name: String,
    pub text: String,
}

impl Source {
    pub fn read(path: &Path) -> io::Result<Source> {
        let name = path.display().to_string();
        match fs::read_to_string(path) {
            Ok(text) => Ok(Source { name, text }),
            Err(e) => Err(io::Error::new(e.kind(), format!("can't read {name}: {e}"))),
        }
    }

    /// The line an offset falls on, counting from 1.
    pub fn line_number(&self, offset: usize) -> usize {
        self.text[..offset].matches('\n').count() + 1
    }

    pub fn render(&self, problem: &Diagnostic) -> String {
        let Span { start, end } = problem.span;
        let line_start = self.text[..start].rfind('\n').map_or(0, |i| i + 1);
        let line = self.text[line_start..].lines().next().unwrap_or("");
        let before = self.text[line_start..start].chars().count();

        // Underline only the first line of a longer problem.
        let underline_end = end.min(line_start + line.len()).max(start);
        let width = self.text[start..underline_end].chars().count().max(1);

        let number = self.line_number(start);
        let margin = " ".repeat(number.to_string().len());
        let mut output = format!(
            "error: {}\n{margin}--> {}:{number}:{}\n{number} | {line}\n{margin} | {}{}\n",
            problem.message,
            self.name,
            before + 1,
            " ".repeat(before),
            "^".repeat(width),
        );
        for reason in &problem.why {
            let line = self.line_number(reason.span.start);
            output += &format!("why: line {line}: {}\n", reason.message);
        }
        output + &format!("fix: {}\n", problem.fix)
    }
}
