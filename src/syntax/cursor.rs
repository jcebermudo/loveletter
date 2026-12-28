//! Steps through tokens. Shared by the program parser and the label parser.

use super::ast::{Name, TextPart};
use super::lexer::{Token, tokenize};
use crate::diagnostic::{Diagnostic, Result, Span};

const KEYWORDS: [&str; 17] = [
    "agent", "allow", "and", "ask", "elif", "else", "false", "for", "if", "in", "not", "or",
    "record", "return", "server", "true", "with",
];

pub struct Cursor {
    tokens: Vec<(Token, Span)>,
    next: usize,
}

impl Cursor {
    pub fn new(source: &str) -> Result<Cursor> {
        let tokens = tokenize(source)?;
        Ok(Cursor { tokens, next: 0 })
    }

    pub fn peek(&self) -> &Token {
        &self.tokens[self.next].0
    }

    /// The token after the next one.
    pub fn peek_second(&self) -> &Token {
        let last = self.tokens.len() - 1;
        &self.tokens[(self.next + 1).min(last)].0
    }

    /// Where the next token is.
    pub fn span(&self) -> Span {
        self.tokens[self.next].1
    }

    /// Where the token before the next one is.
    pub fn previous_span(&self) -> Span {
        self.tokens[self.next.saturating_sub(1)].1
    }

    pub fn advance(&mut self) -> (Token, Span) {
        let token = self.tokens[self.next].clone();
        // The last token is always `End`, and we stay on it.
        self.next = (self.next + 1).min(self.tokens.len() - 1);
        token
    }

    /// Whether the next token is this keyword or symbol.
    pub fn at(&self, expected: &str) -> bool {
        match self.peek() {
            Token::Word(word) => word == expected,
            Token::Symbol(symbol) => *symbol == expected,
            _ => false,
        }
    }

    pub fn at_end(&self) -> bool {
        matches!(self.peek(), Token::End)
    }

    /// Steps past this keyword or symbol if it's next.
    pub fn eat(&mut self, expected: &str) -> bool {
        let found = self.at(expected);
        if found {
            self.advance();
        }
        found
    }

    pub fn expect(&mut self, expected: &str) -> Result<Span> {
        if self.at(expected) {
            return Ok(self.advance().1);
        }
        Err(self.unexpected(&format!("`{expected}`"), &format!("add `{expected}` here")))
    }

    /// Reads a name that isn't a keyword.
    pub fn name(&mut self, what: &str) -> Result<Name> {
        match self.peek() {
            Token::Word(word) if KEYWORDS.contains(&word.as_str()) => Err(Diagnostic::new(
                self.span(),
                format!("`{word}` is a keyword, so it can't be {what}"),
                "pick another name",
            )),
            _ => self.word(what),
        }
    }

    /// Reads any word, even a keyword. Tools and fields can use these because
    /// they always follow a `.` or start a line in `tools.letter`.
    pub fn word(&mut self, what: &str) -> Result<Name> {
        match self.peek().clone() {
            Token::Word(text) => {
                let (_, span) = self.advance();
                Ok(Name { text, span })
            }
            _ => Err(self.unexpected(what, &format!("add {what} here"))),
        }
    }

    /// Reads text that has no `{values}` in it.
    pub fn plain_text(&mut self, what: &str) -> Result<Name> {
        let Token::Text(parts) = self.peek().clone() else {
            return Err(self.unexpected(&format!("{what} in quotes"), &format!("add {what} here")));
        };
        let (_, span) = self.advance();
        match &parts[..] {
            [TextPart::Literal(text)] => Ok(Name {
                text: text.clone(),
                span,
            }),
            _ => Err(Diagnostic::new(
                span,
                format!("{what} has to be plain text"),
                "write it without `{...}`",
            )),
        }
    }

    pub fn end_line(&mut self) -> Result<()> {
        match self.peek() {
            Token::Newline => {
                self.advance();
                Ok(())
            }
            _ => Err(self.unexpected("the end of the line", "put the rest on its own line")),
        }
    }

    /// Reads one or more items separated by commas.
    pub fn list<T>(&mut self, item: impl Fn(&mut Cursor) -> Result<T>) -> Result<Vec<T>> {
        let mut items = vec![item(self)?];
        while self.eat(",") {
            items.push(item(self)?);
        }
        Ok(items)
    }

    /// Reads items up to a closing bracket. A comma after the last one is fine.
    pub fn list_until<T>(
        &mut self,
        close: &str,
        item: impl Fn(&mut Cursor) -> Result<T>,
    ) -> Result<Vec<T>> {
        let mut items = Vec::new();
        while !self.at(close) {
            items.push(item(self)?);
            if !self.eat(",") {
                break;
            }
        }
        self.expect(close)?;
        Ok(items)
    }

    /// Reads `:` and the indented lines after it.
    pub fn block<T>(&mut self, line: impl Fn(&mut Cursor) -> Result<T>) -> Result<Vec<T>> {
        self.open_block()?;
        self.rest_of_block(line)
    }

    pub fn open_block(&mut self) -> Result<()> {
        self.expect(":")?;
        self.end_line()?;
        match self.peek() {
            Token::Indent => {
                self.advance();
                Ok(())
            }
            _ => Err(self.unexpected("an indented line", "indent the block by 4 spaces")),
        }
    }

    pub fn rest_of_block<T>(&mut self, line: impl Fn(&mut Cursor) -> Result<T>) -> Result<Vec<T>> {
        let mut lines = Vec::new();
        while !matches!(self.peek(), Token::Dedent) {
            lines.push(line(self)?);
        }
        self.advance();
        Ok(lines)
    }

    pub fn unexpected(&self, expected: &str, fix: &str) -> Diagnostic {
        let found = match self.peek() {
            Token::Word(word) => format!("`{word}`"),
            Token::Symbol(symbol) => format!("`{symbol}`"),
            Token::Number(number) => format!("`{number}`"),
            Token::Text(_) => "text".to_string(),
            Token::Newline => "the end of the line".to_string(),
            Token::Indent => "extra indentation".to_string(),
            Token::Dedent => "the end of the block".to_string(),
            Token::End => "the end of the file".to_string(),
        };
        let message = format!("expected {expected}, but found {found}");
        Diagnostic::new(self.span(), message, fix)
    }
}
