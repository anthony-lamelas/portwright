//! Core logic for the `parser` task: the date-string lexer and the POSIX-ish TZ string parser.

mod lexer;
mod tzparse;

pub use lexer::{CharSource, LexState, Lexer};
pub use tzparse::{parse_tz, TzAttr, TzParsed};
