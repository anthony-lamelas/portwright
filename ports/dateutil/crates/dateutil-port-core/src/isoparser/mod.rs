//! Core logic for the `isoparser` task: ISO-8601 parsing over ASCII bytes.
//!
//! Functions return plain components; the bindings build Python date/time objects, so range
//! errors of those constructors come from Python itself.

/// Failure modes, mirroring the exception types the original raises.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IsoError {
    /// `ValueError` with a message.
    Value(String),
    /// `OverflowError` with a message.
    Overflow(String),
    /// `UnicodeDecodeError` from `bytes.decode('ascii')`: the bytes and the failing position.
    Decode {
        /// The bytes being decoded.
        data: Vec<u8>,
        /// Index of the first non-ASCII byte.
        pos: usize,
    },
}

type Res<T> = Result<T, IsoError>;

fn val<T>(msg: &str) -> Res<T> {
    Err(IsoError::Value(msg.to_owned()))
}

/// A parsed time zone designator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zone {
    /// `tz.UTC`.
    Utc,
    /// A fixed offset in seconds.
    Offset(i64),
}

/// Result of `_parse_isotime`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IsoTime {
    /// Hour, minute, second, microsecond.
    pub parts: [i64; 4],
    /// Optional zone.
    pub zone: Option<Zone>,
}

/// Python's `repr()` of an ASCII `str`.
#[must_use]
pub fn ascii_repr(s: &[u8]) -> String {
    let quote = if s.contains(&b'\'') && !s.contains(&b'"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::new();
    out.push(quote);
    for &b in s {
        match b {
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            _ if char::from(b) == quote => {
                out.push('\\');
                out.push(quote);
            }
            0x20..=0x7e => out.push(char::from(b)),
            _ => out.push_str(&format!("\\x{b:02x}")),
        }
    }
    out.push(quote);
    out
}

/// `bytes.decode('ascii')` followed by `repr`.
///
/// # Errors
/// `IsoError::Decode` when `s` has a non-ASCII byte.
pub fn decode_repr(s: &[u8]) -> Res<String> {
    match s.iter().position(|b| !b.is_ascii()) {
        Some(pos) => Err(IsoError::Decode {
            data: s.to_vec(),
            pos,
        }),
        None => Ok(ascii_repr(s)),
    }
}

fn slice(s: &[u8], start: usize, len: usize) -> &[u8] {
    let start = start.min(s.len());
    let end = start.saturating_add(len).min(s.len());
    &s[start..end]
}

/// `_parse_digits`.
///
/// # Errors
/// When fewer than `n` ASCII digits are at `pos`.
pub fn parse_digits(s: &[u8], pos: usize, n: usize) -> Res<i64> {
    let digits = slice(s, pos, n);
    if digits.len() != n || !digits.iter().all(u8::is_ascii_digit) {
        let r = decode_repr(digits)?;
        return Err(IsoError::Value(format!("Expected {n} digits, got {r}")));
    }
    Ok(digits
        .iter()
        .fold(0i64, |a, &d| a * 10 + i64::from(d - b'0')))
}

fn is_leap(y: i64) -> bool {
    y % 4 == 0 && (y % 100 != 0 || y % 400 == 0)
}

const MAX_ORDINAL: i64 = 3_652_059;

fn days_before_year(y: i64) -> i64 {
    let y = y - 1;
    y * 365 + y / 4 - y / 100 + y / 400
}

fn days_before_month(y: i64, m: i64) -> i64 {
    const DBM: [i64; 13] = [0, 0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
    let idx = usize::try_from(m).unwrap_or(1).clamp(1, 12);
    DBM[idx] + i64::from(m > 2 && is_leap(y))
}

fn ymd_to_ord(y: i64, m: i64, d: i64) -> i64 {
    days_before_year(y) + days_before_month(y, m) + d
}

/// Inverse of `ymd_to_ord` for ordinals in range.
fn ord_to_ymd(n: i64) -> (i64, i64, i64) {
    let mut n = n - 1;
    let n400 = n.div_euclid(146_097);
    n = n.rem_euclid(146_097);
    let n100 = n / 36_524;
    n %= 36_524;
    let n4 = n / 1461;
    n %= 1461;
    let n1 = n / 365;
    n %= 365;
    let year = n400 * 400 + n100 * 100 + n4 * 4 + n1 + 1;
    if n1 == 4 || n100 == 4 {
        return (year - 1, 12, 31);
    }
    let mut month = (n + 50) >> 5;
    let mut pre = days_before_month(year, month);
    if pre > n {
        month -= 1;
        pre = days_before_month(year, month);
    }
    (year, month, n - pre + 1)
}

fn check_year(year: i64) -> Res<()> {
    if year < 1 {
        return Err(IsoError::Value(format!("year {year} is out of range")));
    }
    Ok(())
}

fn range(ord: i64) -> Res<i64> {
    if (1..=MAX_ORDINAL).contains(&ord) {
        Ok(ord)
    } else {
        Err(IsoError::Overflow("date value out of range".to_owned()))
    }
}

/// `_calculate_weekdate`: returns the proleptic Gregorian ordinal of the date.
///
/// # Errors
/// Invalid week/day or out-of-range dates.
pub fn calculate_weekdate(year: i64, week: i64, day: i64) -> Res<i64> {
    if !(0 < week && week < 54) {
        return Err(IsoError::Value(format!("Invalid week: {week}")));
    }
    if !(0 < day && day < 8) {
        return Err(IsoError::Value(format!("Invalid weekday: {day}")));
    }
    check_year(year)?;
    let jan4 = ymd_to_ord(year, 1, 4);
    let wd = (jan4 + 6).rem_euclid(7) + 1;
    let week1 = range(jan4 - (wd - 1))?;
    range(week1 + (week - 1) * 7 + (day - 1))
}

fn at(s: &[u8], i: usize) -> Option<u8> {
    s.get(i).copied()
}

fn parse_isodate_common(s: &[u8]) -> Res<([i64; 3], usize)> {
    let len = s.len();
    let mut c = [1, 1, 1];
    if len < 4 {
        return val("ISO string too short");
    }
    c[0] = parse_digits(s, 0, 4)?;
    let mut pos = 4;
    if pos >= len {
        return Ok((c, pos));
    }
    let has_sep = at(s, pos) == Some(b'-');
    if has_sep {
        pos += 1;
    }
    if len - pos < 2 {
        return val("Invalid common month");
    }
    c[1] = parse_digits(s, pos, 2)?;
    pos += 2;
    if pos >= len {
        return if has_sep {
            Ok((c, pos))
        } else {
            val("Invalid ISO format")
        };
    }
    if has_sep {
        if at(s, pos) != Some(b'-') {
            return val("Invalid separator in ISO string");
        }
        pos += 1;
    }
    if len - pos < 2 {
        return val("Invalid common day");
    }
    c[2] = parse_digits(s, pos, 2)?;
    Ok((c, pos + 2))
}

fn parse_isodate_uncommon(s: &[u8]) -> Res<([i64; 3], usize)> {
    if s.len() < 4 {
        return val("ISO string too short");
    }
    let year = parse_digits(s, 0, 4)?;
    let has_sep = at(s, 4) == Some(b'-');
    let mut pos = 4 + usize::from(has_sep);
    let ord = if at(s, pos) == Some(b'W') {
        pos += 1;
        let weekno = parse_digits(s, pos, 2)?;
        pos += 2;
        let mut dayno = 1;
        if s.len() > pos {
            if (at(s, pos) == Some(b'-')) != has_sep {
                return val("Inconsistent use of dash separator");
            }
            pos += usize::from(has_sep);
            dayno = parse_digits(s, pos, 1)?;
            pos += 1;
        }
        calculate_weekdate(year, weekno, dayno)?
    } else {
        if s.len() - pos < 3 {
            return val("Invalid ordinal day");
        }
        let od = parse_digits(s, pos, 3)?;
        pos += 3;
        if od < 1 || od > 365 + i64::from(is_leap(year)) {
            return Err(IsoError::Value(format!(
                "Invalid ordinal day {od} for year {year}"
            )));
        }
        check_year(year)?;
        range(ymd_to_ord(year, 1, 1) + od - 1)?
    };
    let (y, m, d) = ord_to_ymd(ord);
    Ok(([y, m, d], pos))
}

/// `_parse_isodate`: components `[year, month, day]` and the position after the date.
///
/// # Errors
/// Any parse failure.
pub fn parse_isodate(s: &[u8]) -> Res<([i64; 3], usize)> {
    match parse_isodate_common(s) {
        Err(IsoError::Value(_) | IsoError::Decode { .. }) => parse_isodate_uncommon(s),
        other => other,
    }
}

/// `_parse_tzstr`.
///
/// # Errors
/// Malformed designators.
pub fn parse_tzstr(s: &[u8], zero_as_utc: bool) -> Res<Zone> {
    if s == b"Z" || s == b"z" {
        return Ok(Zone::Utc);
    }
    if !matches!(s.len(), 3 | 5 | 6) {
        return val("Time zone offset must be 1, 3, 5 or 6 characters");
    }
    let mult = match s[0] {
        b'-' => -1,
        b'+' => 1,
        _ => return val("Time zone offset requires sign"),
    };
    let hours = parse_digits(s, 1, 2)?;
    let minutes = if s.len() == 3 {
        0
    } else {
        let pos = if at(s, 3) == Some(b':') { 4 } else { 3 };
        if s.len() != pos + 2 {
            return val("Invalid minutes in time zone offset");
        }
        parse_digits(s, pos, 2)?
    };
    if zero_as_utc && hours == 0 && minutes == 0 {
        return Ok(Zone::Utc);
    }
    if minutes > 59 {
        return val("Invalid minutes in time zone offset");
    }
    if hours > 23 {
        return val("Invalid hours in time zone offset");
    }
    Ok(Zone::Offset(mult * (hours * 60 + minutes) * 60))
}

/// `_parse_isotime`.
///
/// # Errors
/// Any parse failure.
pub fn parse_isotime(s: &[u8]) -> Res<IsoTime> {
    let len = s.len();
    let mut parts = [0i64; 4];
    let mut zone = None;
    let mut pos = 0usize;
    let mut comp: i32 = -1;
    if len < 2 {
        return val("ISO time too short");
    }
    let mut has_sep = false;
    while pos < len && comp < 5 {
        comp += 1;
        if matches!(s[pos], b'-' | b'+' | b'Z' | b'z') {
            zone = Some(parse_tzstr(&s[pos..], true)?);
            pos = len;
            break;
        }
        if comp == 1 && s[pos] == b':' {
            has_sep = true;
            pos += 1;
        } else if comp == 2 && has_sep {
            if at(s, pos) != Some(b':') {
                return val("Inconsistent use of colon separator");
            }
            pos += 1;
        }
        if comp < 3 {
            let idx = usize::try_from(comp).unwrap_or(0);
            parts[idx] = parse_digits(s, pos, 2)?;
            pos += 2;
        }
        if comp == 3 {
            let rest = s.get(pos..).unwrap_or(&[]);
            if matches!(rest.first(), Some(b'.' | b',')) {
                let n = rest[1..].iter().take_while(|b| b.is_ascii_digit()).count();
                if n > 0 {
                    let digits = &rest[1..=n];
                    let used = &digits[..n.min(6)];
                    let v = used.iter().fold(0i64, |a, &d| a * 10 + i64::from(d - b'0'));
                    let scale = 10i64.pow(u32::try_from(6 - used.len()).unwrap_or(0));
                    parts[3] = v * scale;
                    pos += 1 + n;
                }
            }
        }
    }
    if pos < len {
        return val("Unused components in ISO string");
    }
    if parts[0] == 24 && parts[1..4].iter().any(|&c| c != 0) {
        return val("Hour may only be 24 at 24:00:00.000");
    }
    Ok(IsoTime { parts, zone })
}

/// Validate the `sep` argument rules that need no Python (`len == 1`, ASCII, non-digit).
#[must_use]
pub fn sep_ok(c: u32) -> bool {
    c < 128 && !(u32::from(b'0')..=u32::from(b'9')).contains(&c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(parse_isodate(b"2018-04-09"), Ok(([2018, 4, 9], 10)));
        assert_eq!(parse_isodate(b"2018W011"), Ok(([2018, 1, 1], 8)));
        assert_eq!(parse_isodate(b"2016-366"), Ok(([2016, 12, 31], 8)));
        assert_eq!(ord_to_ymd(ymd_to_ord(2000, 2, 29)), (2000, 2, 29));
    }
}
