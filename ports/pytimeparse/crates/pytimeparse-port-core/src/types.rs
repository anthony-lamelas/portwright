//! Shared types for the port. Frozen: tasks must not edit this file.

use num_bigint::BigInt;

/// The `granularity` argument of `timeparse`, already reduced to what the
/// original tests: `granularity == "minutes"`.
///
/// The bindings map a `str` equal to `"minutes"` to `Minutes`, any other `str`
/// or `None` to `Seconds`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Granularity {
    /// Any value that is not equal to `"minutes"`.
    #[default]
    Seconds,
    /// `granularity == "minutes"`.
    Minutes,
}

/// A parsed number of seconds: an `int` (unbounded) or a `float`.
#[derive(Debug, Clone, PartialEq)]
pub enum Seconds {
    /// Python `int`; may exceed 64 bits.
    Int(BigInt),
    /// Python `float`; may be infinite (overflow gives `inf`, not an error).
    Float(f64),
}
