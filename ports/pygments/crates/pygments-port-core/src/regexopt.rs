//! `pygments.regexopt`: optimized regexes for lists of literal strings.

use pc_re_port_core::api::escape_text;

use crate::text::{cps, PyStr};

/// Recursion bound standing in for CPython's recursion limit.
const MAX_DEPTH: usize = 950;

/// Failures the original reports as Python exceptions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum RegexOptError {
    /// `IndexError: string index out of range` (an empty string where a
    /// first character was needed; only reachable with unsorted input).
    #[error("string index out of range")]
    Index,
    /// `RecursionError: maximum recursion depth exceeded`.
    #[error("maximum recursion depth exceeded")]
    Recursion,
}

/// `commonprefix` of a list of strings.
#[must_use]
pub fn commonprefix(m: &[PyStr]) -> PyStr {
    let (Some(s1), Some(s2)) = (m.iter().min(), m.iter().max()) else {
        return Vec::new();
    };
    let n = s1.iter().zip(s2.iter()).take_while(|(a, b)| a == b).count();
    s1[..n].to_vec()
}

/// `make_charset` of one-character (or any) strings.
#[must_use]
pub fn make_charset(letters: &[PyStr]) -> PyStr {
    let mut out = cps("[");
    for &c in letters.iter().flatten() {
        if matches!(char::from_u32(c), Some('[' | '^' | '\\' | '-' | ']')) {
            out.push(u32::from('\\'));
        }
        out.push(c);
    }
    out.push(u32::from(']'));
    out
}

/// `regex_opt_inner` of a list of strings (sorted by the caller).
///
/// # Errors
/// See [`RegexOptError`].
pub fn regex_opt_inner(strings: &[PyStr], open_paren: &[u32]) -> Result<PyStr, RegexOptError> {
    inner(strings, open_paren, 0)
}

fn cat(parts: &[&[u32]]) -> PyStr {
    parts.concat()
}

fn inner(strings: &[PyStr], open_paren: &[u32], depth: usize) -> Result<PyStr, RegexOptError> {
    if depth > MAX_DEPTH {
        return Err(RegexOptError::Recursion);
    }
    let close: PyStr = if open_paren.is_empty() {
        Vec::new()
    } else {
        cps(")")
    };
    let Some(first) = strings.first() else {
        return Ok(Vec::new());
    };
    if strings.len() == 1 {
        return Ok(cat(&[open_paren, &escape_text(first), &close]));
    }
    if first.is_empty() {
        let rest = inner(&strings[1..], &cps("(?:"), depth + 1)?;
        return Ok(cat(&[open_paren, &rest, &cps("?"), &close]));
    }
    if first.len() == 1 {
        let (oneletter, rest): (Vec<PyStr>, Vec<PyStr>) =
            strings.iter().cloned().partition(|s| s.len() == 1);
        if oneletter.len() > 1 {
            if rest.is_empty() {
                return Ok(cat(&[open_paren, &make_charset(&oneletter), &close]));
            }
            let r = inner(&rest, &[], depth + 1)?;
            return Ok(cat(&[
                open_paren,
                &r,
                &cps("|"),
                &make_charset(&oneletter),
                &close,
            ]));
        }
    }
    let prefix = commonprefix(strings);
    if !prefix.is_empty() {
        let tails: Vec<PyStr> = strings.iter().map(|s| s[prefix.len()..].to_vec()).collect();
        let r = inner(&tails, &cps("(?:"), depth + 1)?;
        return Ok(cat(&[open_paren, &escape_text(&prefix), &r, &close]));
    }
    let reversed: Vec<PyStr> = strings
        .iter()
        .map(|s| s.iter().rev().copied().collect())
        .collect();
    let suffix = commonprefix(&reversed);
    if !suffix.is_empty() {
        let mut heads: Vec<PyStr> = strings
            .iter()
            .map(|s| s[..s.len() - suffix.len()].to_vec())
            .collect();
        heads.sort();
        let r = inner(&heads, &cps("(?:"), depth + 1)?;
        let suffix_fwd: PyStr = suffix.iter().rev().copied().collect();
        return Ok(cat(&[open_paren, &r, &escape_text(&suffix_fwd), &close]));
    }
    // Last resort: runs of strings that share (or don't share) the first character.
    let first_char = first[0];
    let mut parts: Vec<PyStr> = Vec::new();
    let mut run: Vec<PyStr> = Vec::new();
    let mut run_key = false;
    for s in strings {
        let key = *s.first().ok_or(RegexOptError::Index)? == first_char;
        if !run.is_empty() && key != run_key {
            parts.push(inner(&run, &[], depth + 1)?);
            run.clear();
        }
        run_key = key;
        run.push(s.clone());
    }
    if !run.is_empty() {
        parts.push(inner(&run, &[], depth + 1)?);
    }
    let joined = parts.join(&u32::from('|'));
    Ok(cat(&[open_paren, &joined, &close]))
}

/// `regex_opt`: sorts and de-duplicates the strings, then optimizes.
///
/// # Errors
/// See [`RegexOptError`].
pub fn regex_opt(
    strings: &[PyStr],
    prefix: &[u32],
    suffix: &[u32],
) -> Result<PyStr, RegexOptError> {
    let mut v = strings.to_vec();
    v.sort();
    v.dedup();
    let r = inner(&v, &cps("("), 0)?;
    Ok(cat(&[prefix, &r, suffix]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(words: &[&str]) -> Vec<PyStr> {
        words.iter().map(|s| cps(s)).collect()
    }

    #[test]
    fn basic() {
        let r = regex_opt(&w(&["if", "else", "elif"]), &[], &[]).unwrap_or_default();
        assert_eq!(r, cps("(el(?:if|se)|if)"));
        assert_eq!(make_charset(&w(&["a", "]"])), cps("[a\\]]"));
    }
}
