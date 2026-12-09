//! `pygments.modeline`: a simple vim modeline parser.

use std::sync::{Arc, OnceLock};

use num_bigint::BigInt;
use pc_re_port_core::matching::{Match, Mode};
use pc_re_port_core::Pattern;

use crate::error::{Error, Result};
use crate::text::{cps, PyStr};

/// Source of `modeline.modeline_re` (a verbose pattern).
pub const MODELINE_SOURCE: &str = "\n    (?: vi | vim | ex ) (?: [<=>]? \\d* )? :\n    .* (?: ft | filetype | syn | syntax ) = ( [^:\\s]+ )\n";

/// `re.VERBOSE`.
pub const VERBOSE: i64 = 64;

fn pattern() -> Result<&'static Arc<Pattern>> {
    static PAT: OnceLock<std::result::Result<Arc<Pattern>, String>> = OnceLock::new();
    PAT.get_or_init(|| {
        Pattern::compile(&cps(MODELINE_SOURCE), &BigInt::from(VERBOSE))
            .map(Arc::new)
            .map_err(|e| e.to_string())
    })
    .as_ref()
    .map_err(|e| Error::Runtime(e.clone()))
}

/// The compiled `modeline_re`.
///
/// # Errors
/// Never in practice; the pattern is constant.
pub fn modeline_pattern() -> Result<Arc<Pattern>> {
    pattern().cloned()
}

/// `get_filetype_from_line`.
///
/// # Errors
/// If the regex engine fails.
pub fn get_filetype_from_line(line: &[u32]) -> Result<Option<PyStr>> {
    let pat = pattern()?;
    let text: Arc<[u32]> = Arc::from(line);
    let found = Match::run(pat, &text, 0, line.len(), Mode::Search)
        .map_err(|e| Error::Runtime(e.to_string()))?;
    Ok(found.and_then(|m| m.group_text(1)))
}

/// `str.splitlines()`.
#[must_use]
pub fn splitlines(s: &[u32]) -> Vec<PyStr> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        let is_break = matches!(
            c,
            0x0a | 0x0b | 0x0c | 0x0d | 0x1c | 0x1d | 0x1e | 0x85 | 0x2028 | 0x2029
        );
        if is_break {
            out.push(s[start..i].to_vec());
            if c == 0x0d && s.get(i + 1) == Some(&0x0a) {
                i += 1;
            }
            start = i + 1;
        }
        i += 1;
    }
    if start < s.len() {
        out.push(s[start..].to_vec());
    }
    out
}

/// `get_filetype_from_buffer` on already split lines.
///
/// # Errors
/// If the regex engine fails.
pub fn get_filetype_from_buffer(lines: &[PyStr], max_lines: i64) -> Result<Option<PyStr>> {
    let n = i128::try_from(lines.len()).unwrap_or(i128::MAX);
    let max = i128::from(max_lines);
    // lines[-1:-max_lines-1:-1]
    let mut stop = -max - 1;
    if stop < 0 {
        stop += n;
        if stop < 0 {
            stop = -1;
        }
    } else if stop >= n {
        stop = n - 1;
    }
    let mut idx = n - 1;
    while idx > stop {
        if let Some(line) = usize::try_from(idx).ok().and_then(|i| lines.get(i)) {
            if let Some(r) = get_filetype_from_line(line)? {
                return Ok(Some(r));
            }
        }
        idx -= 1;
    }
    // for i in range(max_lines, -1, -1)
    let mut i = max.min(n - 1);
    while i >= 0 {
        {
            if let Some(line) = usize::try_from(i).ok().and_then(|i| lines.get(i)) {
                if let Some(r) = get_filetype_from_line(line)? {
                    return Ok(Some(r));
                }
            }
        }
        i -= 1;
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line() {
        let r = get_filetype_from_line(&cps("# vim: set ft=python:")).unwrap_or(None);
        assert_eq!(r, Some(cps("python")));
        assert_eq!(splitlines(&cps("a\r\nb\n")).len(), 2);
    }
}
