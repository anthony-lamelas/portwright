//! Plain data types several modules share. No Python.

/// `dateutil._common.weekday`: a day of week (Monday = 0) with an optional ordinal `n`
/// (`MO(+2)`). The original does no validation here (`n == 0` is accepted; relativedelta
/// and rrule check it themselves). The Python class takes arbitrary objects, so bindings
/// keep the original objects and use this only for the integer case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Weekday {
    /// 0 = Monday .. 6 = Sunday.
    pub weekday: i64,
    /// The occurrence, or `None` for the bare weekday.
    pub n: Option<i64>,
}

/// A naive wall-clock datetime with `fold`, as `datetime.datetime` without tzinfo.
/// Ranges follow `datetime`: year 1..=9999, microsecond 0..=999_999.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NaiveDateTime {
    /// 1..=9999.
    pub year: i32,
    /// 1..=12.
    pub month: u32,
    /// 1..=31.
    pub day: u32,
    /// 0..=23.
    pub hour: u32,
    /// 0..=59.
    pub minute: u32,
    /// 0..=59.
    pub second: u32,
    /// 0..=999_999.
    pub microsecond: u32,
    /// 0 or 1. Ignored by ordering only in Python; here it is last so it only breaks ties.
    pub fold: u8,
}

/// Days from 0001-01-01 (ordinal 1 is that day), the proleptic Gregorian ordinal.
pub fn ymd_to_ordinal(year: i32, month: u32, day: u32) -> i64 {
    let y = i64::from(year) - 1;
    let dbm = [0i64, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
    let mut n = y * 365 + y / 4 - y / 100 + y / 400 + dbm[(month - 1) as usize] + i64::from(day);
    if month > 2 && is_leap(year) {
        n += 1;
    }
    n
}

/// Gregorian leap year.
pub fn is_leap(year: i32) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

/// Days in a month, like `calendar.monthrange(year, month)[1]`.
pub fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        2 if is_leap(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// `date.weekday()` for a valid date (Monday = 0).
pub fn weekday_of(year: i32, month: u32, day: u32) -> u8 {
    ((ymd_to_ordinal(year, month, day) + 6) % 7) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinals_and_weekdays() {
        assert_eq!(ymd_to_ordinal(1, 1, 1), 1);
        assert_eq!(weekday_of(2024, 1, 1), 0);
        assert_eq!(days_in_month(1900, 2), 28);
        assert_eq!(
            Weekday {
                weekday: 0,
                n: None
            }
            .n,
            None
        );
    }
}
