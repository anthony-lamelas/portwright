//! Error type shared by every module. The PyO3 layer maps each kind to a Python exception.

use thiserror::Error;

/// Result alias for the core.
pub type Result<T> = std::result::Result<T, DateutilError>;

/// An error the original raises. The message is exactly `str(exc)` of the original.
#[derive(Debug, Clone, PartialEq, Error)]
#[non_exhaustive]
pub enum DateutilError {
    /// `ValueError(msg)`.
    #[error("{0}")]
    Value(String),
    /// `TypeError(msg)`.
    #[error("{0}")]
    Type(String),
    /// `OverflowError(msg)`.
    #[error("{0}")]
    Overflow(String),
    /// `AttributeError(msg)`.
    #[error("{0}")]
    Attribute(String),
    /// `KeyError(msg)`.
    #[error("{0}")]
    Key(String),
    /// `IndexError(msg)`.
    #[error("{0}")]
    Index(String),
    /// `ZeroDivisionError(msg)`.
    #[error("{0}")]
    ZeroDivision(String),
    /// `OSError(msg)` (file not found and the like).
    #[error("{0}")]
    Os(String),
    /// `NotImplementedError(msg)`.
    #[error("{0}")]
    NotImplemented(String),
    /// `dateutil.parser.ParserError`, a `ValueError` subclass; args are `(fmt, *args)`
    /// and `str()` is `fmt % args`, so the formatted text is kept here.
    #[error("{0}")]
    Parser(String),
    /// `StopIteration`-free sentinel: a `tz.tzfile` / `tzical` data error, a `ValueError`.
    #[error("{0}")]
    Data(String),
}
