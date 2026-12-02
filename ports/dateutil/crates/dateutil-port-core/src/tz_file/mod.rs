//! Core logic for the `tz_file` task: TZif parsing, POSIX TZ footer rules and transition lookup.

mod data;
mod loader;
mod tzstr;

pub use data::{BuildError, Found, TzAfter, TzData};
pub use loader::{load_data, LoadError, MemStream, RawData, Stream};
pub use tzstr::{Rule, TzStr};

/// A local time type: UTC offset and DST offset in seconds, plus the abbreviation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ttinfo {
    /// Offset from UTC in seconds.
    pub utcoff: i64,
    /// DST offset in seconds.
    pub dstoff: i64,
    /// Abbreviation.
    pub tzname: String,
}

/// Days from 1970-01-01 to January 1st of `year` (Python `//` semantics).
pub(crate) fn post_epoch_days_before_year(year: i64) -> i64 {
    let y = year - 1;
    y * 365 + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + 1 - EPOCH_ORDINAL
}

/// `date(1970, 1, 1).toordinal()`.
pub(crate) const EPOCH_ORDINAL: i64 = 719_163;

pub(crate) fn is_leap(year: i64) -> bool {
    year.rem_euclid(4) == 0 && (year.rem_euclid(100) != 0 || year.rem_euclid(400) == 0)
}
