//! Text helpers from `sqlparse.utils`.

use std::collections::HashMap;

/// End of the unclosed-quote-aware string content starting at `pos` (after the opening
/// quote): consumes `(?:[^q\\]|\\.)*` where `.` is any character but `\n`.
fn string_content_end(chars: &[char], mut pos: usize, quote: char) -> usize {
    while pos < chars.len() {
        let c = chars[pos];
        if c == quote {
            break;
        }
        if c == '\\' {
            if pos + 1 < chars.len() && chars[pos + 1] != '\n' {
                pos += 2;
                continue;
            }
            // A backslash before a newline or at the end cannot be consumed.
            break;
        }
        pos += 1;
    }
    pos
}

/// Split on all unquoted newlines (`\r`, `\n`, `\r\n`); newlines inside a closed string
/// literal are kept. A quote that is never closed is plain text.
pub fn split_unquoted_newlines(chars: &[char]) -> Vec<String> {
    let length = chars.len();
    let mut lines = Vec::new();
    let mut line_start = 0;
    let mut pos = 0;
    let mut unclosed_before: HashMap<char, usize> = HashMap::from([('"', 0), ('\'', 0)]);
    while pos < length {
        let c = chars[pos];
        if c == '\r' || c == '\n' {
            lines.push(chars[line_start..pos].iter().collect());
            pos += if c == '\r' && chars.get(pos + 1) == Some(&'\n') {
                2
            } else {
                1
            };
            line_start = pos;
        } else if c == '"' || c == '\'' {
            let limit = unclosed_before.get(&c).copied().unwrap_or(0);
            if pos >= limit {
                let end = string_content_end(chars, pos + 1, c);
                if end < length && chars[end] == c {
                    pos = end + 1;
                    continue;
                }
                unclosed_before.insert(c, end);
            }
            pos += 1;
        } else {
            while pos < length && !matches!(chars[pos], '\r' | '\n' | '\'' | '"') {
                pos += 1;
            }
        }
    }
    lines.push(chars[line_start..].iter().collect());
    lines
}

/// Remove matching surrounding quotes (`"`, `'` or `` ` ``). `None` for empty input,
/// where Python raises `IndexError`.
pub fn remove_quotes(val: &str) -> Option<&str> {
    let first = val.chars().next()?;
    let last = val.chars().next_back()?;
    if matches!(first, '"' | '\'' | '`') && first == last {
        // Python slices `val[1:-1]`; a single quote character yields "".
        let inner = &val[first.len_utf8()..];
        let cut = inner.char_indices().next_back().map_or(0, |(i, _)| i);
        return Some(&inner[..cut]);
    }
    Some(val)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes() {
        assert_eq!(remove_quotes("'a'"), Some("a"));
        assert_eq!(remove_quotes("'"), Some(""));
        assert_eq!(remove_quotes("''"), Some(""));
        assert_eq!(remove_quotes(""), None);
        assert_eq!(remove_quotes("'a\""), Some("'a\""));
    }

    #[test]
    fn split() {
        let c: Vec<char> = "a\r\nb'c\nd'".chars().collect();
        assert_eq!(split_unquoted_newlines(&c), vec!["a", "b'c\nd'"]);
    }
}
