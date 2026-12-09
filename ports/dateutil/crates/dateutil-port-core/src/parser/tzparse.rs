//! `dateutil.parser._tzparser`: parses TZ-variable style strings.

use pc_re_port_core::unicode::decimal_value;

/// `_tzparser._result._attr`: one DST transition rule.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TzAttr {
    /// Month.
    pub month: Option<i64>,
    /// Week.
    pub week: Option<i64>,
    /// Weekday.
    pub weekday: Option<i64>,
    /// Zero-based day of year plus one.
    pub yday: Option<i64>,
    /// Julian day.
    pub jyday: Option<i64>,
    /// Day of month.
    pub day: Option<i64>,
    /// Seconds after midnight.
    pub time: Option<i64>,
}

/// The parse result.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TzParsed {
    /// Standard abbreviation.
    pub stdabbr: Option<String>,
    /// Standard offset in seconds.
    pub stdoffset: Option<i64>,
    /// DST abbreviation.
    pub dstabbr: Option<String>,
    /// DST offset in seconds.
    pub dstoffset: Option<i64>,
    /// Start rule.
    pub start: TzAttr,
    /// End rule.
    pub end: TzAttr,
    /// Whether some token was not consumed.
    pub any_unused_tokens: bool,
    /// Whether the deprecated comma format was used (the caller warns).
    pub deprecated_format: bool,
    /// The original raises `TypeError` (`None + int`) instead of returning.
    pub none_plus_int: bool,
}

/// Python `int(s)` for the strings this parser produces; `None` where it raises.
fn py_int(s: &str) -> Option<i64> {
    let t = s.trim_matches(|c: char| c.is_whitespace() || ('\x1c'..='\x1f').contains(&c));
    let (neg, digits) = match t.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    if digits.is_empty() || digits.starts_with('_') || digits.ends_with('_') {
        return None;
    }
    let mut v: i64 = 0;
    let mut prev_us = false;
    for c in digits.chars() {
        if c == '_' {
            if prev_us {
                return None;
            }
            prev_us = true;
            continue;
        }
        prev_us = false;
        let d = i64::from(decimal_value(c as u32)?);
        v = v.checked_mul(10)?.checked_add(d)?;
    }
    Some(if neg { -v } else { v })
}

/// `re.split(r'([,:.]|[a-zA-Z]+|[0-9]+)', s)` without the empty strings.
fn split_tokens(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut gap = String::new();
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while let Some(&c) = chars.get(i) {
        let class = |c: char| -> u8 {
            if c.is_ascii_alphabetic() {
                1
            } else if c.is_ascii_digit() {
                2
            } else {
                0
            }
        };
        if matches!(c, ',' | ':' | '.') || class(c) != 0 {
            if !gap.is_empty() {
                out.push(std::mem::take(&mut gap));
            }
            let mut tok = String::from(c);
            if class(c) != 0 {
                while let Some(&n) = chars.get(i + 1) {
                    if class(n) == class(c) {
                        tok.push(n);
                        i += 1;
                    } else {
                        break;
                    }
                }
            }
            out.push(tok);
        } else {
            gap.push(c);
        }
        i += 1;
    }
    if !gap.is_empty() {
        out.push(gap);
    }
    out
}

fn has_digit_start(s: &str) -> bool {
    s.chars().next().is_some_and(|c| c.is_ascii_digit())
}

fn mul(a: i64, b: i64) -> Option<i64> {
    a.checked_mul(b)
}

fn char_prefix(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

fn char_suffix(s: &str, n: usize) -> String {
    s.chars().skip(n).collect()
}

/// `_tzparser.parse`. `None` is the original's `None` return.
pub fn parse_tz(tzstr: &str) -> Option<TzParsed> {
    parse_inner(tzstr).flatten()
}

/// `Some(None)` is a clean `return None`; `None` is an internal failure (also `None` result).
#[allow(
    clippy::field_reassign_with_default,
    reason = "fields are filled in as the original's attributes are discovered"
)]
fn parse_inner(tzstr: &str) -> Option<Option<TzParsed>> {
    let mut res = TzParsed::default();
    let mut l = split_tokens(tzstr);
    let len_l = l.len();
    let mut used: Vec<usize> = Vec::new();
    let mut i = 0usize;

    while i < len_l {
        let mut j = i;
        while j < len_l && !l.get(j)?.chars().any(|x| "0123456789:,-+".contains(x)) {
            j += 1;
        }
        if j != i {
            let abbr: String = l.get(i..j)?.concat();
            let is_std = res.stdabbr.as_deref().is_none_or(str::is_empty);
            if is_std {
                res.stdabbr = Some(abbr);
            } else {
                res.dstabbr = Some(abbr);
            }
            used.extend(0..j);
            i = j;
            if i < len_l && (matches!(l.get(i)?.as_str(), "+" | "-") || has_digit_start(l.get(i)?))
            {
                let signal: i64;
                if matches!(l.get(i)?.as_str(), "+" | "-") {
                    signal = if l.get(i)? == "+" { -1 } else { 1 };
                    used.push(i);
                    i += 1;
                } else {
                    signal = -1;
                }
                let li = l.get(i)?.clone();
                let len_li = li.chars().count();
                let value: i64;
                if len_li == 4 {
                    value = (mul(py_int(&char_prefix(&li, 2))?, 3600)?
                        + mul(py_int(&char_suffix(&li, 2))?, 60)?)
                        * signal;
                } else if i + 1 < len_l && l.get(i + 1)? == ":" {
                    value = (mul(py_int(&li)?, 3600)? + mul(py_int(l.get(i + 2)?)?, 60)?) * signal;
                    used.push(i);
                    i += 2;
                } else if len_li <= 2 {
                    value = mul(py_int(&char_prefix(&li, 2))?, 3600)? * signal;
                } else {
                    return Some(None);
                }
                if is_std {
                    res.stdoffset = Some(value);
                } else {
                    res.dstoffset = Some(value);
                }
                used.push(i);
                i += 1;
            }
            if res.dstabbr.as_deref().is_some_and(|s| !s.is_empty()) {
                break;
            }
        } else {
            break;
        }
    }

    if i < len_l {
        for j in i..len_l {
            if l.get(j)? == ";" {
                *l.get_mut(j)? = ",".to_string();
            }
        }
        if l.get(i)? != "," {
            return None;
        }
        i += 1;
    }

    let commas = l.iter().filter(|x| x.as_str() == ",").count();
    if i >= len_l {
        // nothing more
    } else if (8..=9).contains(&commas)
        && l.get(i..)?
            .iter()
            .filter(|x| x.as_str() != ",")
            .all(|x| x.chars().all(|y| "0123456789+-".contains(y)))
    {
        for which in 0..2 {
            let mut x = TzAttr::default();
            x.month = Some(py_int(l.get(i)?)?);
            used.push(i);
            i += 2;
            let value;
            if l.get(i)? == "-" {
                value = py_int(l.get(i + 1)?)?.checked_neg()?;
                used.push(i);
                i += 1;
            } else {
                value = py_int(l.get(i)?)?;
            }
            used.push(i);
            i += 2;
            if value != 0 {
                x.week = Some(value);
                x.weekday = Some((py_int(l.get(i)?)? - 1).rem_euclid(7));
            } else {
                x.day = Some(py_int(l.get(i)?)?);
            }
            used.push(i);
            i += 2;
            x.time = Some(py_int(l.get(i)?)?);
            used.push(i);
            i += 2;
            if which == 0 {
                res.start = x;
            } else {
                res.end = x;
            }
        }
        if i < len_l {
            let signal;
            if matches!(l.get(i)?.as_str(), "-" | "+") {
                signal = if l.get(i)? == "+" { 1 } else { -1 };
                used.push(i);
                i += 1;
            } else {
                signal = 1;
            }
            used.push(i);
            let delta = mul(py_int(l.get(i)?)?, signal)?;
            match res.stdoffset {
                Some(std) => res.dstoffset = Some(std.checked_add(delta)?),
                // `None + int` raises TypeError in the original.
                None => res.none_plus_int = true,
            }
        }
        res.deprecated_format = true;
    } else if commas == 2
        && l.get(i..)?.iter().filter(|x| x.as_str() == "/").count() <= 2
        && l.get(i..)?
            .iter()
            .filter(|x| !matches!(x.as_str(), "," | "/" | "J" | "M" | "." | "-" | ":"))
            .all(|x| x.chars().all(|y| y.is_ascii_digit()))
    {
        for which in 0..2 {
            let mut x = TzAttr::default();
            let t = l.get(i)?.clone();
            if t == "J" {
                used.push(i);
                i += 1;
                x.jyday = Some(py_int(l.get(i)?)?);
            } else if t == "M" {
                used.push(i);
                i += 1;
                x.month = Some(py_int(l.get(i)?)?);
                used.push(i);
                i += 1;
                if !matches!(l.get(i)?.as_str(), "-" | ".") {
                    return None;
                }
                used.push(i);
                i += 1;
                let mut w = py_int(l.get(i)?)?;
                if w == 5 {
                    w = -1;
                }
                x.week = Some(w);
                used.push(i);
                i += 1;
                if !matches!(l.get(i)?.as_str(), "-" | ".") {
                    return None;
                }
                used.push(i);
                i += 1;
                x.weekday = Some((py_int(l.get(i)?)? - 1).rem_euclid(7));
            } else {
                x.yday = Some(py_int(l.get(i)?)?.checked_add(1)?);
            }
            used.push(i);
            i += 1;

            if i < len_l && l.get(i)? == "/" {
                used.push(i);
                i += 1;
                let li = l.get(i)?.clone();
                let len_li = li.chars().count();
                if len_li == 4 {
                    x.time = Some(
                        mul(py_int(&char_prefix(&li, 2))?, 3600)?
                            + mul(py_int(&char_suffix(&li, 2))?, 60)?,
                    );
                } else if i + 1 < len_l && l.get(i + 1)? == ":" {
                    let mut t = mul(py_int(&li)?, 3600)? + mul(py_int(l.get(i + 2)?)?, 60)?;
                    used.push(i);
                    i += 2;
                    if i + 1 < len_l && l.get(i + 1)? == ":" {
                        used.push(i);
                        i += 2;
                        t = t.checked_add(py_int(l.get(i)?)?)?;
                    }
                    x.time = Some(t);
                } else if len_li <= 2 {
                    x.time = Some(mul(py_int(&char_prefix(&li, 2))?, 3600)?);
                } else {
                    return Some(None);
                }
                used.push(i);
                i += 1;
            }
            if !(i == len_l || l.get(i)? == ",") {
                return None;
            }
            i += 1;
            if which == 0 {
                res.start = x;
            } else {
                res.end = x;
            }
        }
        if i < len_l {
            return None;
        }
    }

    res.any_unused_tokens = (0..len_l)
        .filter(|n| !used.contains(n))
        .any(|n| !matches!(l.get(n).map(String::as_str), Some(",") | Some(":")));
    Some(Some(res))
}
