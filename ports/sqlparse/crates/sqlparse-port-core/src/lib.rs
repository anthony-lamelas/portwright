//! Experimental, unofficial Rust port of sqlparse. Contains no Python.
#![forbid(unsafe_code)]

pub mod cli;
pub mod delimited;
pub mod error;
pub mod filters;
pub mod grouping;
pub mod keyword_tables;
pub mod lexer;
pub mod pyregex;
pub mod splitter;
pub mod sql;
pub mod tokens;
pub mod unicode_tables;
pub mod utils;

pub use error::SqlParseError;
pub use tokens::TokenType;
