//! Text handling shared by all lexers (`Lexer._preprocess_lexer_input`, `line_re`) and
//! the literal parsing of `RawTokenLexer`.

use crate::PyStr;

/// `str.isspace()` for one code point (CPython's rules).
#[must_use]
pub fn is_space(c: u32) -> bool {
    matches!(c, 0x09..=0x0d | 0x1c..=0x20 | 0x85 | 0xa0 | 0x1680 | 0x2000..=0x200a | 0x2028 | 0x2029 | 0x202f | 0x205f | 0x3000)
}

const NL: u32 = 10;

/// Options of `Lexer` that influence preprocessing.
#[derive(Debug, Clone, Copy)]
pub struct Preprocess {
    /// Strip all leading and trailing whitespace.
    pub stripall: bool,
    /// Strip leading and trailing newlines.
    pub stripnl: bool,
    /// Tab size, expanded when greater than zero.
    pub tabsize: i64,
    /// Make sure the text ends with a newline.
    pub ensurenl: bool,
}

/// `str.expandtabs(tabsize)`.
fn expandtabs(text: &[u32], tabsize: usize) -> PyStr {
    let mut out = Vec::with_capacity(text.len());
    let mut col = 0usize;
    for &c in text {
        match c {
            9 => {
                if tabsize > 0 {
                    let n = tabsize - col % tabsize;
                    out.extend(std::iter::repeat_n(32, n));
                    col += n;
                }
            }
            10 | 13 => {
                out.push(c);
                col = 0;
            }
            _ => {
                out.push(c);
                col += 1;
            }
        }
    }
    out
}

/// The part of `Lexer._preprocess_lexer_input` that runs on a decoded `str`
/// (after BOM removal): newline normalisation, stripping, tabs, final newline.
#[must_use]
pub fn preprocess(text: &[u32], opts: Preprocess) -> PyStr {
    let mut t: PyStr = Vec::with_capacity(text.len() + 1);
    let mut i = 0;
    while let Some(&c) = text.get(i) {
        if c == 13 {
            t.push(NL);
            if text.get(i + 1) == Some(&NL) {
                i += 1;
            }
        } else {
            t.push(c);
        }
        i += 1;
    }
    let (mut s, mut e) = (0, t.len());
    if opts.stripall {
        while s < e && is_space(t[s]) {
            s += 1;
        }
        while e > s && is_space(t[e - 1]) {
            e -= 1;
        }
    } else if opts.stripnl {
        while s < e && t[s] == NL {
            s += 1;
        }
        while e > s && t[e - 1] == NL {
            e -= 1;
        }
    }
    let mut t: PyStr = t[s..e].to_vec();
    if opts.tabsize > 0 {
        t = expandtabs(&t, usize::try_from(opts.tabsize).unwrap_or(usize::MAX));
    }
    if opts.ensurenl && t.last() != Some(&NL) {
        t.push(NL);
    }
    t
}

/// `line_re.finditer(text)`: every `.*?\n` match as `(start, end)`.
#[must_use]
pub fn next_line(text: &[u32], from: usize) -> Option<(usize, usize)> {
    let rest = text.get(from..)?;
    let n = rest.iter().position(|&c| c == NL)?;
    Some((from, from + n + 1))
}

/// Result of parsing the value part of a raw token line.
#[derive(Debug, PartialEq, Eq)]
pub enum Literal {
    /// A `str` literal.
    Str(PyStr),
    /// Anything `ast.literal_eval` would reject, or a non-`str` value.
    Invalid,
}

fn text_of(s: &str) -> PyStr {
    s.chars().map(u32::from).collect()
}

fn hex(c: u32) -> Option<u32> {
    char::from_u32(c)?.to_digit(16)
}

/// Parses one `str` literal at `pos`. Returns the value and the position after it.
fn parse_one(
    s: &[u32],
    mut pos: usize,
    warns: &mut Vec<PyStr>,
    names: &mut dyn FnMut(&[u32]) -> Option<u32>,
) -> Option<(PyStr, usize)> {
    let at = |p: usize| s.get(p).copied();
    let mut raw = false;
    let mut seen_u = false;
    loop {
        match at(pos).and_then(char::from_u32) {
            Some('r' | 'R') if !raw && !seen_u => raw = true,
            Some('u' | 'U') if !raw && !seen_u => seen_u = true,
            _ => break,
        }
        pos += 1;
    }
    let q = at(pos)?;
    if q != 39 && q != 34 {
        return None;
    }
    let triple = at(pos + 1) == Some(q) && at(pos + 2) == Some(q);
    pos += if triple { 3 } else { 1 };
    let mut out: PyStr = Vec::new();
    // CPython warns once per literal, about its first invalid escape.
    let mut first_invalid: Option<PyStr> = None;
    let finish = |first: Option<PyStr>, warns: &mut Vec<PyStr>| {
        if let Some(w) = first {
            warns.push(w);
        }
    };
    loop {
        let c = at(pos)?;
        if c == q {
            if !triple {
                finish(first_invalid, warns);
                return Some((out, pos + 1));
            }
            if at(pos + 1) == Some(q) && at(pos + 2) == Some(q) {
                finish(first_invalid, warns);
                return Some((out, pos + 3));
            }
            out.push(c);
            pos += 1;
        } else if c == NL && !triple {
            return None;
        } else if c == 92 {
            let n = at(pos + 1)?;
            if raw {
                out.push(c);
                out.push(n);
                pos += 2;
                continue;
            }
            pos += 2;
            let simple = match char::from_u32(n) {
                Some('\\') => Some(92),
                Some('\'') => Some(39),
                Some('"') => Some(34),
                Some('a') => Some(7),
                Some('b') => Some(8),
                Some('f') => Some(12),
                Some('n') => Some(10),
                Some('r') => Some(13),
                Some('t') => Some(9),
                Some('v') => Some(11),
                _ => None,
            };
            if let Some(v) = simple {
                out.push(v);
                continue;
            }
            match char::from_u32(n) {
                Some('\n') => {}
                Some('0'..='7') => {
                    let mut v = n - 48;
                    let from = pos - 1;
                    for _ in 0..2 {
                        match at(pos) {
                            Some(d @ 48..=55) => {
                                v = v * 8 + (d - 48);
                                pos += 1;
                            }
                            _ => break,
                        }
                    }
                    if v > 0o377 && first_invalid.is_none() {
                        let mut w = text_of("invalid octal escape sequence '\\");
                        w.extend_from_slice(&s[from..pos]);
                        w.push(39);
                        first_invalid = Some(w);
                    }
                    out.push(v);
                }
                Some(k @ ('x' | 'u' | 'U')) => {
                    let digits = match k {
                        'x' => 2,
                        'u' => 4,
                        _ => 8,
                    };
                    let mut v: u32 = 0;
                    for _ in 0..digits {
                        v = v.checked_mul(16)?.checked_add(hex(at(pos)?)?)?;
                        pos += 1;
                    }
                    if v > 0x10ffff {
                        return None;
                    }
                    out.push(v);
                }
                Some('N') => {
                    if at(pos) != Some(123) {
                        return None;
                    }
                    let close = s.get(pos + 1..)?.iter().position(|&c| c == 125)? + pos + 1;
                    out.push(names(&s[pos + 1..close])?);
                    pos = close + 1;
                }
                _ => {
                    // A backslash before a non-ASCII character is kept silently.
                    if n < 128 && first_invalid.is_none() {
                        let mut w = text_of("invalid escape sequence '\\");
                        w.push(n);
                        w.push(39);
                        first_invalid = Some(w);
                    }
                    out.push(92);
                    out.push(n);
                }
            }
        } else {
            out.push(c);
            pos += 1;
        }
    }
}

/// `ast.literal_eval(text)` restricted to what can yield a `str`: string literals (implicitly
/// concatenated, possibly parenthesised, optionally followed by a comment).
#[must_use]
pub fn literal_eval_str(text: &[u32]) -> Literal {
    literal_eval_str_warn(text).0
}

/// As [`literal_eval_str`], also returning the `SyntaxWarning` messages CPython's
/// parser issues for invalid escape sequences, in order.
#[must_use]
pub fn literal_eval_str_warn(text: &[u32]) -> (Literal, Vec<PyStr>) {
    literal_eval_str_names(text, &mut |_| None)
}

/// As [`literal_eval_str_warn`], resolving `\N{name}` escapes through `names`.
#[must_use]
pub fn literal_eval_str_names(
    text: &[u32],
    names: &mut dyn FnMut(&[u32]) -> Option<u32>,
) -> (Literal, Vec<PyStr>) {
    let mut warns = Vec::new();
    let lit = literal_eval_inner(text, &mut warns, names);
    (lit, warns)
}

fn literal_eval_inner(
    text: &[u32],
    warns: &mut Vec<PyStr>,
    names: &mut dyn FnMut(&[u32]) -> Option<u32>,
) -> Literal {
    let mut start = 0;
    while matches!(text.get(start), Some(9 | 32)) {
        start += 1;
    }
    let s = &text[start..];
    if s.contains(&0) {
        return Literal::Invalid;
    }
    let skip_ws = |mut p: usize| {
        while matches!(s.get(p), Some(9 | 12 | 32)) {
            p += 1;
        }
        p
    };
    let mut pos = skip_ws(0);
    let mut parens = 0usize;
    while s.get(pos) == Some(&40) {
        parens += 1;
        pos = skip_ws(pos + 1);
    }
    let Some((mut value, mut p)) = parse_one(s, pos, warns, names) else {
        return Literal::Invalid;
    };
    loop {
        let q = skip_ws(p);
        match parse_one(s, q, warns, names) {
            Some((more, e)) if q != p || q == p => {
                value.extend(more);
                p = e;
            }
            _ => {
                p = q;
                break;
            }
        }
    }
    while parens > 0 {
        if s.get(p) != Some(&41) {
            return Literal::Invalid;
        }
        parens -= 1;
        p = skip_ws(p + 1);
    }
    match s.get(p) {
        None | Some(35) => Literal::Str(value),
        _ => Literal::Invalid,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::cps;

    #[test]
    fn literals() {
        assert_eq!(literal_eval_str(&cps("'a\\n'")), Literal::Str(cps("a\n")));
        assert_eq!(literal_eval_str(&cps("'a' 'b'")), Literal::Str(cps("ab")));
        assert_eq!(literal_eval_str(&cps("''''")), Literal::Invalid);
        assert_eq!(literal_eval_str(&cps("5")), Literal::Invalid);
        assert_eq!(literal_eval_str(&cps("r'\\''")), Literal::Str(cps("\\'")));
    }
}
