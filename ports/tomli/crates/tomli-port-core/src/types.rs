//! Shared core types. Text is a sequence of Unicode code points (`u32`, lone surrogates
//! allowed), because Python `str` is not always valid UTF-8.
use indexmap::IndexMap;

/// A Python-`str`-like text: code points, surrogates 0xD800..=0xDFFF allowed.
pub type Text = Vec<u32>;

/// An insertion-ordered TOML table.
pub type Table = IndexMap<Text, Value>;

/// Argument to be rendered with Python `repr` and spliced into an error message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReprArg {
    /// `repr(str)`.
    Str(Text),
    /// `repr(tuple_of_str)`.
    Tuple(Vec<Text>),
}

/// Error raised by the parser. Final message: `msg + repr(arg) + suffix`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ParseError {
    pub kind: ErrorKind,
    pub msg: String,
    pub arg: Option<ReprArg>,
    pub suffix: &'static str,
    /// Code-point position in the (newline-normalised) document.
    pub pos: usize,
}

/// Which Python exception a [`ParseError`] maps to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ErrorKind {
    /// `TOMLDecodeError`.
    Decode,
    /// `TOMLDecodeError('Invalid date or datetime')` with a `ValueError` cause carrying `msg`.
    InvalidDate,
    /// Python `RecursionError` (message is final).
    Recursion,
    /// Plain `ValueError` (message is final).
    Value,
}

/// Parser failure: either a document error or an error from the host callback.
#[derive(Debug)]
pub enum Failure<E> {
    Parse(ParseError),
    Host(E),
}

impl<E> From<ParseError> for Failure<E> {
    fn from(e: ParseError) -> Self {
        Failure::Parse(e)
    }
}

/// A parsed TOML value.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Value {
    Str(Text),
    Int(i64),
    /// Integer too large for `i64`: `sign`, radix and digits (no underscores or prefix).
    BigInt {
        negative: bool,
        radix: u32,
        digits: String,
    },
    Float(f64),
    /// Result of a host `parse_float` callback, by host-side handle.
    Custom(usize),
    Bool(bool),
    Array(Vec<Value>),
    Table(Table),
    Temporal(Temporal),
}

/// Offset of a timezone-aware datetime, in minutes east of UTC (0 means UTC).
pub type OffsetMinutes = i32;

/// Date/time values, already validated like the `datetime` constructors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Temporal {
    Date {
        year: i32,
        month: u8,
        day: u8,
    },
    Time {
        hour: u8,
        minute: u8,
        second: u8,
        micro: u32,
    },
    DateTime {
        year: i32,
        month: u8,
        day: u8,
        hour: u8,
        minute: u8,
        second: u8,
        micro: u32,
        offset_minutes: Option<OffsetMinutes>,
        /// True when written as `Z`/`z` (maps to `timezone.utc`).
        zulu: bool,
    },
}

/// Host hook for float literals (the binding calls Python's `parse_float`).
pub trait FloatHost {
    type Error;
    /// Convert a float literal (underscores intact) to a value.
    fn parse_float(&mut self, literal: &str) -> Result<Value, Self::Error>;
}
