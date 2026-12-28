//! Turns program text into a tree: `lexer` makes tokens, `cursor` steps
//! through them, and `parser` builds the types in `ast`.

pub mod ast;
pub mod cursor;
mod lexer;
mod parser;

pub use lexer::template;
pub use parser::parse;
