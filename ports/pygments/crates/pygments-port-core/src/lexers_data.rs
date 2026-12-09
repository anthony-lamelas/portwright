//! Core of `pygments.lexers.data`: the hand-written JSON tokenizer.

use crate::TokenType;

/// The token types the JSON lexers produce.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JsonKind {
    StringDouble,
    NameTag,
    NameDecorator,
    Whitespace,
    KeywordConstant,
    NumberInteger,
    NumberFloat,
    Punctuation,
    CommentSingle,
    CommentMultiline,
    Error,
}

impl JsonKind {
    /// The token type for this kind.
    #[must_use]
    pub fn token_type(self) -> TokenType {
        TokenType::from_path(match self {
            Self::StringDouble => "String.Double",
            Self::NameTag => "Name.Tag",
            Self::NameDecorator => "Name.Decorator",
            Self::Whitespace => "Text.Whitespace",
            Self::KeywordConstant => "Keyword.Constant",
            Self::NumberInteger => "Number.Integer",
            Self::NumberFloat => "Number.Float",
            Self::Punctuation => "Punctuation",
            Self::CommentSingle => "Comment.Single",
            Self::CommentMultiline => "Comment.Multiline",
            Self::Error => "Error",
        })
    }
}

/// One token: `text[start..end]` of the given kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JsonToken {
    pub start: usize,
    pub kind: JsonKind,
    pub end: usize,
}

const JSON_LD_KEYWORDS: &[&str] = &[
    "base",
    "container",
    "context",
    "direction",
    "graph",
    "id",
    "import",
    "included",
    "index",
    "json",
    "language",
    "list",
    "nest",
    "none",
    "prefix",
    "propagate",
    "protected",
    "reverse",
    "set",
    "type",
    "value",
    "version",
    "vocab",
];

fn ch(c: char) -> u32 {
    u32::from(c)
}

fn is_ws(c: u32) -> bool {
    c == 0x20 || c == 0x0a || c == 0x0d || c == 0x09
}

fn is_integer(c: u32) -> bool {
    c == ch('-') || (ch('0')..=ch('9')).contains(&c)
}

fn is_float(c: u32) -> bool {
    c == ch('.') || c == ch('e') || c == ch('E') || c == ch('+')
}

fn is_constant(c: u32) -> bool {
    char::from_u32(c).is_some_and(|c| "truefalsenull".contains(c))
}

fn is_hex(c: u32) -> bool {
    char::from_u32(c).is_some_and(|c| c.is_ascii_hexdigit())
}

fn is_punct(c: u32) -> bool {
    char::from_u32(c).is_some_and(|c| "{}[],".contains(c))
}

/// `JsonLexer.get_tokens_unprocessed`.
#[must_use]
pub fn json_tokens(text: &[u32]) -> Vec<JsonToken> {
    let mut out: Vec<JsonToken> = Vec::new();
    let mut queue: Vec<JsonToken> = Vec::new();
    let mut in_string = false;
    let mut in_escape = false;
    let mut in_unicode_escape = 0u32;
    let mut in_whitespace = false;
    let mut in_constant = false;
    let mut in_number = false;
    let mut in_float = false;
    let mut in_punctuation = false;
    let mut in_comment_single = false;
    let mut in_comment_multiline = false;
    let mut expecting_second_comment_opener = false;
    let mut expecting_second_comment_closer = false;
    let mut start = 0usize;

    macro_rules! tok {
        ($s:expr, $k:expr, $e:expr) => {
            JsonToken {
                start: $s,
                kind: $k,
                end: $e,
            }
        };
    }

    for (stop, &c) in text.iter().enumerate() {
        if in_string {
            if in_unicode_escape > 0 {
                if is_hex(c) {
                    in_unicode_escape -= 1;
                    if in_unicode_escape == 0 {
                        in_escape = false;
                    }
                } else {
                    in_unicode_escape = 0;
                    in_escape = false;
                }
            } else if in_escape {
                if c == ch('u') {
                    in_unicode_escape = 4;
                } else {
                    in_escape = false;
                }
            } else if c == ch('\\') {
                in_escape = true;
            } else if c == ch('"') {
                queue.push(tok!(start, JsonKind::StringDouble, stop + 1));
                in_string = false;
                in_escape = false;
                in_unicode_escape = 0;
            }
            continue;
        } else if in_whitespace {
            if is_ws(c) {
                continue;
            }
            if queue.is_empty() {
                out.push(tok!(start, JsonKind::Whitespace, stop));
            } else {
                queue.push(tok!(start, JsonKind::Whitespace, stop));
            }
            in_whitespace = false;
        } else if in_constant {
            if is_constant(c) {
                continue;
            }
            out.push(tok!(start, JsonKind::KeywordConstant, stop));
            in_constant = false;
        } else if in_number {
            if is_integer(c) {
                continue;
            } else if is_float(c) {
                in_float = true;
                continue;
            }
            let kind = if in_float {
                JsonKind::NumberFloat
            } else {
                JsonKind::NumberInteger
            };
            out.push(tok!(start, kind, stop));
            in_number = false;
            in_float = false;
        } else if in_punctuation {
            if is_punct(c) {
                continue;
            }
            out.push(tok!(start, JsonKind::Punctuation, stop));
            in_punctuation = false;
        } else if in_comment_single {
            if c != 0x0a {
                continue;
            }
            if queue.is_empty() {
                out.push(tok!(start, JsonKind::CommentSingle, stop));
            } else {
                queue.push(tok!(start, JsonKind::CommentSingle, stop));
            }
            in_comment_single = false;
        } else if in_comment_multiline {
            if c == ch('*') {
                expecting_second_comment_closer = true;
            } else if expecting_second_comment_closer {
                expecting_second_comment_closer = false;
                if c == ch('/') {
                    if queue.is_empty() {
                        out.push(tok!(start, JsonKind::CommentMultiline, stop + 1));
                    } else {
                        queue.push(tok!(start, JsonKind::CommentMultiline, stop + 1));
                    }
                    in_comment_multiline = false;
                }
            }
            continue;
        } else if expecting_second_comment_opener {
            expecting_second_comment_opener = false;
            if c == ch('/') {
                in_comment_single = true;
                continue;
            } else if c == ch('*') {
                in_comment_multiline = true;
                continue;
            }
            out.append(&mut queue);
            out.push(tok!(start, JsonKind::Error, stop));
        }

        start = stop;

        if c == ch('"') {
            in_string = true;
        } else if is_ws(c) {
            in_whitespace = true;
        } else if c == ch('f') || c == ch('n') || c == ch('t') {
            out.append(&mut queue);
            in_constant = true;
        } else if is_integer(c) {
            out.append(&mut queue);
            in_number = true;
        } else if c == ch(':') {
            for mut t in queue.drain(..) {
                if t.kind == JsonKind::StringDouble {
                    t.kind = JsonKind::NameTag;
                }
                out.push(t);
            }
            in_punctuation = true;
        } else if is_punct(c) {
            out.append(&mut queue);
            in_punctuation = true;
        } else if c == ch('/') {
            expecting_second_comment_opener = true;
        } else {
            out.append(&mut queue);
            out.push(tok!(start, JsonKind::Error, stop + 1));
        }
    }

    out.append(&mut queue);
    let n = text.len();
    if in_string {
        out.push(tok!(start, JsonKind::Error, n));
    } else if in_float {
        out.push(tok!(start, JsonKind::NumberFloat, n));
    } else if in_number {
        out.push(tok!(start, JsonKind::NumberInteger, n));
    } else if in_constant {
        out.push(tok!(start, JsonKind::KeywordConstant, n));
    } else if in_whitespace {
        out.push(tok!(start, JsonKind::Whitespace, n));
    } else if in_punctuation {
        out.push(tok!(start, JsonKind::Punctuation, n));
    } else if in_comment_single {
        out.push(tok!(start, JsonKind::CommentSingle, n));
    } else if in_comment_multiline || expecting_second_comment_opener {
        out.push(tok!(start, JsonKind::Error, n));
    }
    out
}

/// `JsonLdLexer.get_tokens_unprocessed`: JSON-LD keyword keys become decorators.
#[must_use]
pub fn json_ld_tokens(text: &[u32]) -> Vec<JsonToken> {
    let mut v = json_tokens(text);
    for t in &mut v {
        if t.kind != JsonKind::NameTag {
            continue;
        }
        let Some(s) = text.get(t.start..t.end) else {
            continue;
        };
        let is_kw = JSON_LD_KEYWORDS.iter().any(|k| {
            s.len() == k.len() + 3
                && s.first() == Some(&ch('"'))
                && s.get(1) == Some(&ch('@'))
                && s.last() == Some(&ch('"'))
                && s.get(2..s.len() - 1)
                    .is_some_and(|m| m.iter().copied().eq(k.chars().map(ch)))
        });
        if is_kw {
            t.kind = JsonKind::NameDecorator;
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simple() {
        let t: Vec<u32> = "{\"a\": 1}".chars().map(u32::from).collect();
        let v = json_tokens(&t);
        assert_eq!(v.len(), 5 + 1);
    }
}
