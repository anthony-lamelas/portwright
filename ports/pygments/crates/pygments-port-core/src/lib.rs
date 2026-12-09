//! Experimental, unofficial Rust port of pygments. Contains no Python.
//!
//! Each plan task adds its own modules below (append only; keep sorted).
#![forbid(unsafe_code)]

pub mod compress;
pub mod console;
pub mod decompress;
pub mod error;
pub mod filters;
pub mod formatter_html;
pub mod formatters_other;
pub mod lexer_base;
pub mod modeline;
pub mod regexopt;
pub mod standard_types;
pub mod style;
mod symbols_data;
pub mod text;
pub mod token;
pub mod unistring;
mod unistring_data;
pub mod util;

pub use error::{Error, Result};
pub use text::PyStr;
pub use token::{Token, TokenType};
pub mod formatters_terminal;
pub mod lexer_regex;
pub mod lexers_data;
pub mod lexers_registry;
pub mod styles_data;
pub mod styles_model;
