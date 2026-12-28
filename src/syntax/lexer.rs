//! Splits text into tokens, one line at a time. Indentation becomes `Indent`
//! and `Dedent` tokens.

use super::ast::{Expr, ExprKind, Name, TextPart};
use crate::diagnostic::{Diagnostic, Result, Span};
use std::mem;

const INDENT: usize = 4;

/// Longer symbols come first, so `->` isn't read as `-`.
const SYMBOLS: [&str; 19] = [
    "->", "==", "!=", "<=", ">=", "(", ")", "[", "]", ":", ",", ".", "=", "<", ">", "+", "-", "*",
    "/",
];

#[derive(Clone, Debug)]
pub enum Token {
    Word(String),
    Number(f64),
    Text(Vec<TextPart>),
    Symbol(&'static str),
    Newline,
    Indent,
    Dedent,
    End,
}

pub fn tokenize(source: &str) -> Result<Vec<(Token, Span)>> {
    reject_reordered_text(source)?;
    let mut lexer = Lexer {
        rest: "",
        position: 0,
        depth: 0,
        brackets: Vec::new(),
        tokens: Vec::new(),
    };
    let mut start = 0;
    for line in source.split_inclusive('\n') {
        lexer.line(line.trim_end(), start)?;
        start += line.len();
    }
    lexer.finish()
}

/// Rejects invisible characters that change the order text is displayed in.
/// They can make a program look different to a reviewer than it does to us.
fn reject_reordered_text(source: &str) -> Result<()> {
    let reorders = |c| matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}');
    match source.char_indices().find(|(_, c)| reorders(*c)) {
        None => Ok(()),
        Some((start, c)) => Err(Diagnostic::new(
            Span {
                start,
                end: start + c.len_utf8(),
            },
            "there's an invisible character here that changes how the line is displayed",
            "delete it",
        )),
    }
}

fn is_word(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Reads a prompt file. Its values get the span of the file's name in the
/// program, since that's the file problems are shown in.
pub fn template(text: &str, span: Span) -> Result<Vec<TextPart>> {
    reject_reordered_text(text).map_err(|problem| Diagnostic { span, ..problem })?;
    let mut parts = Vec::new();
    let mut literal = String::new();
    let mut rest = text;
    while let Some(next) = rest.chars().next() {
        if rest.starts_with(r"\{") || rest.starts_with(r"\}") {
            literal.push_str(&rest[1..2]);
            rest = &rest[2..];
        } else if next == '{' {
            let length = rest.find('}').map_or(rest.len(), |i| i + 1);
            let Some(value) = value_from(&rest[..length], |_, _| span) else {
                let line = text[..text.len() - rest.len()].matches('\n').count() + 1;
                return Err(bad_value(
                    span,
                    &format!("braces on line {line} of this file"),
                ));
            };
            parts.push(TextPart::Literal(mem::take(&mut literal)));
            parts.push(TextPart::Value(value));
            rest = &rest[length..];
        } else {
            literal.push(next);
            rest = &rest[next.len_utf8()..];
        }
    }
    parts.push(TextPart::Literal(literal));
    Ok(parts)
}

/// Reads `{name}` or `{name.field}`. `span_of` turns the offset and length of
/// each word into a span.
fn value_from(hole: &str, span_of: impl Fn(usize, usize) -> Span) -> Option<Expr> {
    let path = hole.strip_prefix('{')?.strip_suffix('}')?;
    let mut offset = 0;
    let mut value: Option<Expr> = None;
    for word in path.split('.') {
        if !is_word(word) {
            return None;
        }
        let (text, span) = (word.to_string(), span_of(offset, word.len()));
        offset += word.len() + 1;
        value = Some(match value {
            None => Expr {
                kind: ExprKind::Name(text),
                span,
            },
            Some(inner) => Expr {
                span: inner.span.to(span),
                kind: ExprKind::Field(Box::new(inner), Name { text, span }),
            },
        });
    }
    value
}

fn bad_value(span: Span, what: &str) -> Diagnostic {
    Diagnostic::new(
        span,
        format!("{what} can only hold a name or a field, like `{{topic}}` or `{{draft.body}}`"),
        r"give the value a name first, or write `\{` for a plain brace",
    )
}

struct Lexer<'a> {
    /// What's left of the current line.
    rest: &'a str,
    /// Where `rest` starts in the source.
    position: usize,
    /// How many blocks deep the current line is.
    depth: usize,
    /// Open brackets. Line breaks inside them don't end a statement.
    brackets: Vec<Span>,
    tokens: Vec<(Token, Span)>,
}

impl<'a> Lexer<'a> {
    fn line(&mut self, line: &'a str, start: usize) -> Result<()> {
        self.rest = line;
        self.position = start;
        let (spaces, span) = self.take_while(|c| c == ' ');
        if self.at_line_end() {
            return Ok(());
        }
        if self.brackets.is_empty() {
            self.indentation(spaces.len(), span)?;
        }
        while !self.at_line_end() {
            self.token()?;
            self.take_while(|c| c == ' ');
        }
        if self.brackets.is_empty() {
            self.push(Token::Newline, self.here());
        }
        Ok(())
    }

    fn finish(mut self) -> Result<Vec<(Token, Span)>> {
        if let Some(bracket) = self.brackets.last() {
            return Err(Diagnostic::new(
                *bracket,
                "this bracket is never closed",
                "add the closing bracket",
            ));
        }
        let end = self.here();
        for _ in 0..self.depth {
            self.push(Token::Dedent, end);
        }
        self.push(Token::End, end);
        Ok(self.tokens)
    }

    fn indentation(&mut self, spaces: usize, span: Span) -> Result<()> {
        let depth = spaces / INDENT;
        if !spaces.is_multiple_of(INDENT) || depth > self.depth + 1 {
            return Err(Diagnostic::new(
                span,
                format!("this line is indented by {spaces} spaces, which doesn't match a block"),
                format!("indent each block by {INDENT} spaces more than the line above it"),
            ));
        }
        if depth > self.depth {
            self.push(Token::Indent, self.here());
        }
        for _ in depth..self.depth {
            self.push(Token::Dedent, self.here());
        }
        self.depth = depth;
        Ok(())
    }

    fn token(&mut self) -> Result<()> {
        if self.rest.starts_with('"') {
            return self.text();
        }
        if self.rest.starts_with(|c: char| c.is_ascii_digit()) {
            return self.number();
        }
        let (word, span) = self.take_while(|c| c.is_ascii_alphanumeric() || c == '_');
        if !word.is_empty() {
            self.push(Token::Word(word.to_string()), span);
            return Ok(());
        }
        let Some(symbol) = SYMBOLS.into_iter().find(|s| self.rest.starts_with(s)) else {
            let character = self.rest.chars().next().unwrap_or_default();
            let (_, span) = self.take(character.len_utf8());
            return Err(match character {
                '\t' => Diagnostic::new(span, "there's a tab here", "use spaces instead"),
                _ => Diagnostic::new(
                    span,
                    format!("`{character}` isn't part of the language"),
                    "remove it, or put it inside quotes if it's text",
                ),
            });
        };
        let (_, span) = self.take(symbol.len());
        match symbol {
            "(" | "[" => self.brackets.push(span),
            ")" | "]" => {
                self.brackets.pop();
            }
            _ => {}
        }
        self.push(Token::Symbol(symbol), span);
        Ok(())
    }

    fn number(&mut self) -> Result<()> {
        let (digits, mut span) = self.take_while(|c| c.is_ascii_digit());
        let mut number = digits.to_string();
        let has_decimals = self
            .rest
            .strip_prefix('.')
            .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()));
        if has_decimals {
            self.take(1);
            let (decimals, end) = self.take_while(|c| c.is_ascii_digit());
            number = format!("{number}.{decimals}");
            span = span.to(end);
        }
        let value = number.parse().expect("digits always form a number");
        self.push(Token::Number(value), span);
        Ok(())
    }

    fn text(&mut self) -> Result<()> {
        let (_, start) = self.take(1);
        let mut parts = Vec::new();
        let mut literal = String::new();
        loop {
            match self.rest.chars().next() {
                Some('"') => break,
                Some('\\') => literal.push(self.escape()?),
                Some('{') => {
                    if !literal.is_empty() {
                        parts.push(TextPart::Literal(mem::take(&mut literal)));
                    }
                    parts.push(TextPart::Value(self.value_in_text()?));
                }
                Some(other) => {
                    literal.push(other);
                    self.take(other.len_utf8());
                }
                None => {
                    return Err(Diagnostic::new(
                        start.to(self.here()),
                        "this text has no closing quote",
                        "add `\"` at the end. Text has to fit on one line",
                    ));
                }
            }
        }
        let (_, end) = self.take(1);
        if !literal.is_empty() {
            parts.push(TextPart::Literal(literal));
        }
        self.push(Token::Text(parts), start.to(end));
        Ok(())
    }

    fn escape(&mut self) -> Result<char> {
        let escaped = match self.rest.chars().nth(1) {
            Some('n') => '\n',
            Some(c @ ('"' | '\\' | '{' | '}')) => c,
            _ => {
                return Err(Diagnostic::new(
                    self.take(1).1,
                    "this backslash doesn't start a known escape",
                    r#"use `\n`, `\"`, `\{`, `\}`, or `\\` for a plain backslash"#,
                ));
            }
        };
        self.take(2);
        Ok(escaped)
    }

    /// Reads `{name}` or `{name.field}` inside text.
    fn value_in_text(&mut self) -> Result<Expr> {
        let length = self.rest.find('}').map_or(self.rest.len(), |i| i + 1);
        let (hole, span) = self.take(length);
        let start = span.start + 1;
        value_from(hole, |offset, length| Span {
            start: start + offset,
            end: start + offset + length,
        })
        .ok_or_else(|| bad_value(span, "braces in text"))
    }

    fn at_line_end(&self) -> bool {
        self.rest.is_empty() || self.rest.starts_with('#')
    }

    fn here(&self) -> Span {
        Span {
            start: self.position,
            end: self.position,
        }
    }

    fn take(&mut self, length: usize) -> (&'a str, Span) {
        let (taken, rest) = self.rest.split_at(length);
        let start = self.position;
        self.rest = rest;
        self.position += length;
        let end = self.position;
        (taken, Span { start, end })
    }

    fn take_while(&mut self, matches: impl Fn(char) -> bool) -> (&'a str, Span) {
        let length = self.rest.find(|c| !matches(c)).unwrap_or(self.rest.len());
        self.take(length)
    }

    fn push(&mut self, token: Token, span: Span) {
        self.tokens.push((token, span));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_text_that_displays_out_of_order() {
        let problem = tokenize("# safe \u{202E} evil").unwrap_err();
        assert!(problem.message.contains("invisible character"));
    }

    #[test]
    fn brackets_can_span_lines() {
        let tokens = tokenize("f(\n  1,\n  2,\n)\n").unwrap();
        let newlines = tokens.iter().filter(|(t, _)| matches!(t, Token::Newline));
        assert_eq!(newlines.count(), 1);
    }

    #[test]
    fn text_spans_point_at_the_name_inside() {
        let source = r#""é {draft.body}""#;
        let tokens = tokenize(source).unwrap();
        let Token::Text(parts) = &tokens[0].0 else {
            panic!("expected text")
        };
        let TextPart::Value(value) = &parts[1] else {
            panic!("expected a value")
        };
        assert_eq!(&source[value.span.start..value.span.end], "draft.body");
    }
}
