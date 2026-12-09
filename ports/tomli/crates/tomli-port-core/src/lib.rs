//! Experimental, unofficial Rust port of tomli. Contains no Python.
#![forbid(unsafe_code)]

pub mod parser;
pub mod types;

pub use types::{ParseError, Value};
