//! Error type shared by all core modules.

use std::fmt;

/// Errors raised by the core. The Python layer maps each variant to an exception.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum SqlParseError {
    /// Python `SQLParseError` (e.g. invalid formatting option); carries the message.
    Parse(String),
    /// Python `TypeError` with the given message.
    Type(String),
    /// Python `ValueError` with the given message.
    Value(String),
    /// Python `RecursionError` (depth limit exceeded).
    Recursion,
}

impl fmt::Display for SqlParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Parse(m) | Self::Type(m) | Self::Value(m) => f.write_str(m),
            Self::Recursion => f.write_str("maximum recursion depth exceeded"),
        }
    }
}

impl std::error::Error for SqlParseError {}

/// Result alias for the core.
pub type Result<T> = std::result::Result<T, SqlParseError>;
