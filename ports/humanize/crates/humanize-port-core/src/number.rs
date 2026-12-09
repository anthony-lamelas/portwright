//! Core (Python-free) logic for `humanize.number`.

/// Superscript form of an ASCII digit or minus sign, if it has one.
#[must_use]
pub fn superscript(c: char) -> char {
    match c {
        '0' => '⁰',
        '1' => '¹',
        '2' => '²',
        '3' => '³',
        '4' => '⁴',
        '5' => '⁵',
        '6' => '⁶',
        '7' => '⁷',
        '8' => '⁸',
        '9' => '⁹',
        '-' => '⁻',
        other => other,
    }
}

/// Render `"1.23e+05"` style output as `"1.23 x 10⁵"`; `None` if malformed.
#[must_use]
pub fn scientific_from_exp_format(formatted: &str) -> Option<String> {
    let (mantissa, exp) = formatted.split_once('e')?;
    if exp.contains('e') {
        return None;
    }
    let exp: i64 = exp.parse().ok()?;
    let sup: String = exp.to_string().chars().map(superscript).collect();
    Some(format!("{mantissa} x 10{sup}"))
}

/// SI prefix for a metric exponent (`None` when no prefix applies).
#[must_use]
pub fn metric_prefix(exponent: i64) -> Option<char> {
    if exponent >= 3 {
        let idx = usize::try_from(exponent.div_euclid(3) - 1).ok()?;
        "kMGTPEZYRQ".chars().nth(idx)
    } else if exponent < 0 {
        let idx = usize::try_from((-exponent - 1).div_euclid(3)).ok()?;
        "mμnpfazyrq".chars().nth(idx)
    } else {
        None
    }
}

/// Ordinal suffix index (0..=9) for an integer's last two digits.
#[must_use]
pub fn ordinal_digit(mod100: i64, mod10: i64) -> usize {
    if matches!(mod100, 11..=13) {
        0
    } else {
        usize::try_from(mod10).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sci() {
        assert_eq!(
            scientific_from_exp_format("3.00e-01").as_deref(),
            Some("3.00 x 10⁻¹")
        );
    }

    #[test]
    fn prefixes() {
        assert_eq!(metric_prefix(3), Some('k'));
        assert_eq!(metric_prefix(-30), Some('q'));
        assert_eq!(metric_prefix(1), None);
    }
}
