//! Core integer helpers for `relativedelta`.
//!
//! The Python object's attributes may hold floats or any number-like object, so the
//! binding layer applies Python arithmetic to them; only the exact-integer fast
//! paths live here.

/// Gregorian leap year for any integer year (Python `calendar.isleap`).
#[must_use]
pub fn is_leap(year: i64) -> bool {
    year.rem_euclid(4) == 0 && (year.rem_euclid(100) != 0 || year.rem_euclid(400) == 0)
}

/// Days in `month` of `year`, like `calendar.monthrange(year, month)[1]`.
///
/// Returns `None` when `month` is outside 1..=12 (the original raises there).
#[must_use]
pub fn month_length(year: i64, month: i64) -> Option<i64> {
    match month {
        2 if is_leap(year) => Some(29),
        2 => Some(28),
        4 | 6 | 9 | 11 => Some(30),
        1 | 3 | 5 | 7 | 8 | 10 | 12 => Some(31),
        _ => None,
    }
}

/// `int(copysign(1, x))`.
#[must_use]
pub fn sign(x: f64) -> i64 {
    if x.is_sign_negative() {
        -1
    } else {
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn month_lengths() {
        assert_eq!(month_length(1900, 2), Some(28));
        assert_eq!(month_length(2000, 2), Some(29));
        assert_eq!(month_length(-4, 2), Some(29));
        assert_eq!(month_length(2000, 13), None);
        assert_eq!(sign(-0.0), -1);
    }
}
