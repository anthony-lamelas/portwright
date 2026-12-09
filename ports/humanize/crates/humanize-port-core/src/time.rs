//! Core (Python-free) logic for `humanize.time`.

/// Member names of `Unit`, in value order (`MICROSECONDS` = 0 .. `YEARS` = 7).
pub const UNIT_NAMES: [&str; 8] = [
    "MICROSECONDS",
    "MILLISECONDS",
    "SECONDS",
    "MINUTES",
    "HOURS",
    "DAYS",
    "MONTHS",
    "YEARS",
];

/// Round to the nearest integer, ties to even (Python's `round`).
#[must_use]
pub fn round_half_even(x: f64) -> i64 {
    x.round_ties_even() as i64
}

/// Rounded number of fuzzy months in `days` (a 30.5-day month).
#[must_use]
pub fn fuzzy_months(days: i64) -> i64 {
    round_half_even(days as f64 / 30.5)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounding() {
        assert_eq!(round_half_even(0.5), 0);
        assert_eq!(round_half_even(1.5), 2);
        assert_eq!(fuzzy_months(61), 2);
    }
}
