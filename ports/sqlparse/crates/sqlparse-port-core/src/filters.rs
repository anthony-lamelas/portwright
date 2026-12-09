//! Text helpers for the simple filters.

/// Python's `re.search(r'([\r\n]+) *$', text)`: the first group, if any.
///
/// `$` matches at the end of the text and before a final `\n`.
#[must_use]
pub fn trailing_line_breaks(text: &[char]) -> Option<String> {
    let len = text.len();
    let is_break = |c: char| c == '\r' || c == '\n';
    let at_end = |m: usize| m == len || (m + 1 == len && text.get(m) == Some(&'\n'));
    for start in 0..len {
        if !text.get(start).is_some_and(|&c| is_break(c)) {
            continue;
        }
        let mut run_end = start;
        while text.get(run_end).is_some_and(|&c| is_break(c)) {
            run_end += 1;
        }
        // Greedy with backtracking: the group shrinks only if the rest fails.
        for group_end in (start + 1..=run_end).rev() {
            let mut space_end = group_end;
            while text.get(space_end) == Some(&' ') {
                space_end += 1;
            }
            if (group_end..=space_end).rev().any(at_end) {
                return Some(text[start..group_end].iter().collect());
            }
        }
    }
    None
}

/// True for the characters `str.splitlines()` breaks lines on.
fn is_line_break(c: char) -> bool {
    matches!(
        c,
        '\n' | '\r'
            | '\x0b'
            | '\x0c'
            | '\x1c'
            | '\x1d'
            | '\x1e'
            | '\u{85}'
            | '\u{2028}'
            | '\u{2029}'
    )
}

/// The char lengths of the pieces of `text` between line breaks (`\r\n` is one break).
/// There is always one piece more than there are breaks; the last may be empty.
#[must_use]
pub fn break_segments(text: &str) -> Vec<usize> {
    let mut out = Vec::new();
    let mut cur = 0usize;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if is_line_break(c) {
            if c == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            out.push(cur);
            cur = 0;
        } else {
            cur += 1;
        }
    }
    out.push(cur);
    out
}

/// One step of `ReindentFilter._current_line_len` for a non-empty leaf `value`.
/// Returns `Ok(new_length)` to continue or `Err(width)` when the walk ends.
pub fn line_len_step(value: &str, length: usize) -> Result<usize, usize> {
    let segs = break_segments(value);
    if segs.len() == 1 {
        return Ok(length + value.chars().count());
    }
    let last = segs.last().copied().unwrap_or(0);
    let tail = last + length;
    if tail != 0 {
        return Err(tail);
    }
    if segs.len() > 2 {
        return Err(segs.get(segs.len() - 2).copied().unwrap_or(0));
    }
    Ok(segs.first().copied().unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(s: &str) -> Option<String> {
        trailing_line_breaks(&s.chars().collect::<Vec<_>>())
    }

    #[test]
    fn matches_like_python() {
        assert_eq!(run("-- a\n"), Some("\n".into()));
        assert_eq!(run("-- a\n  "), Some("\n".into()));
        assert_eq!(run("-- a"), None);
        assert_eq!(run("a\n\nb"), None);
        assert_eq!(run("a\r\n"), Some("\r\n".into()));
        assert_eq!(run("a\n\n"), Some("\n\n".into()));
    }
}
