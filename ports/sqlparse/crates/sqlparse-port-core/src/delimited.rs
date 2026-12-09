//! Dollar-quoted literals and multiline comments (`keywords.DelimitedSpans`).
//!
//! The lexer pairs openers and closers lazily, at the position it has actually reached.
//! All positions are character (code point) offsets.

use std::sync::OnceLock;

use indexmap::IndexMap;

use crate::pyregex::{ignore_case_closure, in_ranges};
use crate::tokens::{TokenType, COMMENT_MULTILINE, COMMENT_MULTILINE_HINT, LITERAL};
use crate::unicode_tables::WORD;

/// Tag shared by all multiline comments.
pub const COMMENT_TAG: &str = "/*";

/// An opening delimiter: where it ends, which closers pair with it, and what it yields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opener {
    /// Offset just behind the opener.
    pub end: usize,
    /// Closer bucket (`"/*"` or the dollar tag).
    pub tag: String,
    /// Token type of the resolved span.
    pub ttype: TokenType,
}

/// Ascending closer starts and ends of one tag.
pub type Closers = (Vec<usize>, Vec<usize>);

/// Opener and closer positions of a text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DelimitedSpans {
    /// Start offset to opener, in discovery order.
    pub openers: IndexMap<usize, Opener>,
    /// Tag to closer starts and ends.
    pub closers: IndexMap<String, Closers>,
}

impl DelimitedSpans {
    /// End offset and token type of the span opening at `pos`, or `None` when its closing
    /// delimiter is missing (or `pos` is not an opener).
    pub fn resolve(&self, pos: usize) -> Option<(usize, TokenType)> {
        let opener = self.openers.get(&pos)?;
        let (starts, ends) = self.closers.get(&opener.tag)?;
        let idx = starts.partition_point(|&s| s < opener.end);
        ends.get(idx).map(|&end| (end, opener.ttype))
    }
}

fn is_word(c: char) -> bool {
    in_ranges(WORD, c as u32)
}

/// `[_A-ZÀ-Ü]` under `IGNORECASE`.
fn is_tag_start(c: char) -> bool {
    static SET: OnceLock<Vec<(u32, u32)>> = OnceLock::new();
    let set = SET.get_or_init(|| {
        ignore_case_closure(vec![
            ('_' as u32, '_' as u32),
            ('A' as u32, 'Z' as u32),
            (0xC0, 0xDC),
        ])
    });
    in_ranges(set, c as u32)
}

/// Locate the delimiters of dollar-quoted literals and multiline comments in `text`.
pub fn find_delimited_spans(text: &[char]) -> DelimitedSpans {
    let has_dollar = text.contains(&'$');
    let has_comment_open = text.windows(2).any(|w| w == ['/', '*']);
    let mut spans = DelimitedSpans::default();
    if !has_dollar && !has_comment_open {
        return spans;
    }
    let n = text.len();
    if has_dollar {
        for start in 0..n {
            if text[start] != '$' {
                continue;
            }
            let mut end = None;
            if start + 1 < n && is_tag_start(text[start + 1]) {
                let mut j = start + 1;
                while j < n && is_word(text[j]) {
                    j += 1;
                }
                if j < n && text[j] == '$' {
                    end = Some(j + 1);
                }
            }
            if end.is_none() && start + 1 < n && text[start + 1] == '$' {
                end = Some(start + 2);
            }
            let Some(end) = end else { continue };
            let tag: String = text[start..end].iter().collect();
            let opener_ok =
                start == 0 || !(is_word(text[start - 1]) || matches!(text[start - 1], '"' | '$'));
            let entry = spans.closers.entry(tag.clone()).or_default();
            entry.0.push(start);
            entry.1.push(end);
            if opener_ok {
                spans.openers.insert(
                    start,
                    Opener {
                        end,
                        tag,
                        ttype: LITERAL,
                    },
                );
            }
        }
    }
    if has_comment_open {
        for i in 0..n.saturating_sub(2) {
            if text[i] == '/' && text[i + 1] == '*' && text[i + 2] == '+' {
                spans.openers.insert(
                    i,
                    Opener {
                        end: i + 3,
                        tag: COMMENT_TAG.to_string(),
                        ttype: COMMENT_MULTILINE_HINT,
                    },
                );
            }
        }
        for i in 0..n.saturating_sub(1) {
            if text[i] == '/' && text[i + 1] == '*' && text.get(i + 2) != Some(&'+') {
                spans.openers.insert(
                    i,
                    Opener {
                        end: i + 2,
                        tag: COMMENT_TAG.to_string(),
                        ttype: COMMENT_MULTILINE,
                    },
                );
            }
        }
        let entry = spans.closers.entry(COMMENT_TAG.to_string()).or_default();
        let mut i = 0;
        while i + 1 < n {
            if text[i] == '*' && text[i + 1] == '/' {
                entry.0.push(i);
                entry.1.push(i + 2);
                i += 2;
            } else {
                i += 1;
            }
        }
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chars(s: &str) -> Vec<char> {
        s.chars().collect()
    }

    #[test]
    fn comment_and_dollar() {
        let s = find_delimited_spans(&chars("a /* x */ $$y$$"));
        assert_eq!(s.resolve(2), Some((9, COMMENT_MULTILINE)));
        assert_eq!(s.resolve(10), Some((15, LITERAL)));
        assert_eq!(s.resolve(0), None);
    }
}
