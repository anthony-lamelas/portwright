//! Errors of the core. The bindings map each variant to one Python exception.
//! Messages are built here, the bindings only translate.

use std::error::Error as StdError;

/// Boxed error from caller code (a Python callback). The bindings put a
/// `PyErr` in here and take it out again unchanged.
pub type Foreign = Box<dyn StdError + Send + Sync + 'static>;

/// What went wrong, one variant per Python exception type.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// `pygments.util.ClassNotFound` (a `ValueError`).
    #[error("{0}")]
    ClassNotFound(String),
    /// `pygments.util.OptionError` (an `Exception`).
    #[error("{0}")]
    OptionError(String),
    /// `pygments.filters.ErrorToken` (an `Exception`).
    #[error("{0}")]
    ErrorToken(String),
    /// `ValueError`
    #[error("{0}")]
    Value(String),
    /// `TypeError`
    #[error("{0}")]
    Type(String),
    /// `KeyError` (message is the already-`repr`ed key text).
    #[error("{0}")]
    Key(String),
    /// `AttributeError`
    #[error("{0}")]
    Attribute(String),
    /// `AssertionError`
    #[error("{0}")]
    Assertion(String),
    /// `RuntimeError`
    #[error("{0}")]
    Runtime(String),
    /// `NotImplementedError`
    #[error("{0}")]
    NotImplemented(String),
    /// `LookupError` (unknown codec and the like).
    #[error("{0}")]
    Lookup(String),
    /// `OSError` with an errno.
    #[error("{message}")]
    Os { errno: i32, message: String },
    /// `RecursionError`
    #[error("{0}")]
    Recursion(String),
    /// An error raised by caller code; passed through untouched.
    #[error("error in caller code: {0}")]
    Foreign(Foreign),
}

/// Result alias of the core.
pub type Result<T> = std::result::Result<T, Error>;
