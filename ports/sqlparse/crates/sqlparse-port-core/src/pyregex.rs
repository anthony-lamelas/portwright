//! Translation of Python (`re`, `IGNORECASE | UNICODE`) patterns to `fancy-regex`.
//!
//! The differences that matter for the lexer are handled here: `\w`, `\d`, `\s` and `\b`
//! follow CPython's tables, `$` also matches before a final newline, `.` is any character
//! but `\n`, and case-insensitive literals and classes follow CPython's simple case mapping
//! (including its `i`/`ı` and `s`/`ſ` equivalences) instead of Rust's case folding.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use fancy_regex::Regex;

use crate::unicode_tables::{DIGIT, SPACE, WORD};

type Ranges = Vec<(u32, u32)>;

const MAX_CHAR: u32 = 0x10_FFFF;

/// CPython's `_equivalences`: characters that match each other under `IGNORECASE`
/// although they are not simple case variants.
const EQUIVALENCES: &[&[u32]] = &[
    &[0x69, 0x131],
    &[0x73, 0x17f],
    &[0xb5, 0x3bc],
    &[0x345, 0x3b9, 0x1fbe],
    &[0x390, 0x1fd3],
    &[0x3b0, 0x1fe3],
    &[0x3b2, 0x3d0],
    &[0x3b5, 0x3f5],
    &[0x3b8, 0x3d1],
    &[0x3ba, 0x3f0],
    &[0x3c0, 0x3d6],
    &[0x3c1, 0x3f1],
    &[0x3c2, 0x3c3],
    &[0x3c6, 0x3d5],
    &[0x1e61, 0x1e9b],
    &[0xfb05, 0xfb06],
];

/// Simple (single character) lowercase mapping, as `Py_UNICODE_TOLOWER`.
fn simple_lower(c: char) -> char {
    if c == '\u{130}' {
        return 'i';
    }
    let mut it = c.to_lowercase();
    match (it.next(), it.next()) {
        (Some(l), None) => l,
        _ => c,
    }
}

/// All characters whose lowercase differs from themselves, as `(char, lowercase)`.
fn lower_pairs() -> &'static [(u32, u32)] {
    static PAIRS: OnceLock<Vec<(u32, u32)>> = OnceLock::new();
    PAIRS.get_or_init(|| {
        let mut v = Vec::new();
        for cp in 0..=MAX_CHAR {
            if let Some(c) = char::from_u32(cp) {
                let l = simple_lower(c);
                if l != c {
                    v.push((cp, l as u32));
                }
            }
        }
        v
    })
}

/// Membership test in a normalised (sorted, merged) range list.
pub fn in_ranges(r: &[(u32, u32)], c: u32) -> bool {
    let i = r.partition_point(|&(_, hi)| hi < c);
    r.get(i).is_some_and(|&(lo, _)| lo <= c)
}

/// Normalise: sort and merge overlapping or adjacent ranges.
fn normalize(mut r: Ranges) -> Ranges {
    r.sort_unstable();
    let mut out: Ranges = Vec::with_capacity(r.len());
    for (lo, hi) in r {
        match out.last_mut() {
            Some(last) if lo <= last.1.saturating_add(1) => last.1 = last.1.max(hi),
            _ => out.push((lo, hi)),
        }
    }
    out
}

fn complement(r: &[(u32, u32)]) -> Ranges {
    let r = normalize(r.to_vec());
    let mut out = Vec::new();
    let mut next = 0u32;
    for (lo, hi) in r {
        if lo > next {
            out.push((next, lo - 1));
        }
        next = hi + 1;
    }
    if next <= MAX_CHAR {
        out.push((next, MAX_CHAR));
    }
    out
}

/// Set of characters matched by a class with the given members under `IGNORECASE`:
/// every `ch` whose lowercase is the lowercase of a member, or an equivalent of one.
pub fn ignore_case_closure(members: Ranges) -> Ranges {
    let members = normalize(members);
    let pairs = lower_pairs();
    let mut lowered = members.clone();
    for &(ch, l) in pairs {
        if in_ranges(&members, ch) {
            lowered.push((l, l));
        }
    }
    let mut lowered = normalize(lowered);
    for g in EQUIVALENCES {
        if g.iter().any(|&x| in_ranges(&lowered, x)) {
            lowered.extend(g.iter().map(|&x| (x, x)));
        }
    }
    let mut lowered = normalize(lowered);
    let upper: Ranges = pairs
        .iter()
        .filter(|&&(_, l)| in_ranges(&lowered, l))
        .map(|&(ch, _)| (ch, ch))
        .collect();
    lowered.extend(upper);
    normalize(lowered)
}

fn push_cp(out: &mut String, cp: u32) {
    use std::fmt::Write;
    let _ = write!(out, "\\x{{{cp:x}}}");
}

fn push_ranges(out: &mut String, r: &[(u32, u32)]) {
    for &(lo, hi) in r {
        // Surrogates cannot be written in a pattern and never occur in a Rust string.
        let parts: [(u32, u32); 2] = [(lo, hi.min(0xD7FF)), (lo.max(0xE000), hi)];
        for (a, b) in parts {
            if a <= b && !(0xD800..=0xDFFF).contains(&a) {
                push_cp(out, a);
                if b > a {
                    out.push('-');
                    push_cp(out, b);
                }
            }
        }
    }
}

fn class_text(r: &[(u32, u32)], negated: bool) -> String {
    let mut body = String::new();
    push_ranges(&mut body, r);
    if body.is_empty() {
        return if negated {
            String::from("[\\x{0}-\\x{10ffff}]")
        } else {
            String::from("[^\\x{0}-\\x{10ffff}]")
        };
    }
    format!("[{}{}]", if negated { "^" } else { "" }, body)
}

fn table(t: &[(u32, u32)]) -> Ranges {
    t.to_vec()
}

fn word_boundary(negated: bool) -> String {
    let w = class_text(&table(WORD), false);
    if negated {
        format!("(?:(?<={w})(?={w})|(?<!{w})(?!{w}))")
    } else {
        format!("(?:(?<={w})(?!{w})|(?<!{w})(?={w}))")
    }
}

struct Translator {
    fold: bool,
    chars: Vec<char>,
    pos: usize,
    out: String,
}

type TResult<T> = Result<T, String>;

impl Translator {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn peek_at(&self, off: usize) -> Option<char> {
        self.chars.get(self.pos + off).copied()
    }

    fn literal(&mut self, c: char) {
        let cp = c as u32;
        let set = if self.fold {
            ignore_case_closure(vec![(cp, cp)])
        } else {
            vec![(cp, cp)]
        };
        if set.len() == 1 && set[0] == (cp, cp) {
            push_cp(&mut self.out, cp);
        } else {
            let t = class_text(&set, false);
            self.out.push_str(&t);
        }
    }

    fn hex(&mut self, n: usize) -> TResult<u32> {
        let mut v = 0u32;
        for _ in 0..n {
            let d = self
                .peek()
                .and_then(|c| c.to_digit(16))
                .ok_or_else(|| String::from("incomplete escape"))?;
            v = v * 16 + d;
            self.pos += 1;
        }
        Ok(v)
    }

    /// Parses an escape that denotes a single character; `e` is the character after `\`.
    fn char_escape(&mut self, e: char) -> TResult<Option<u32>> {
        Ok(Some(match e {
            'n' => 10,
            'r' => 13,
            't' => 9,
            'f' => 12,
            'v' => 11,
            'a' => 7,
            'x' => self.hex(2)?,
            'u' => self.hex(4)?,
            'U' => self.hex(8)?,
            '0' => {
                let mut v = 0;
                let mut n = 0;
                while n < 2 {
                    match self.peek().and_then(|c| c.to_digit(8)) {
                        Some(d) => {
                            v = v * 8 + d;
                            self.pos += 1;
                            n += 1;
                        }
                        None => break,
                    }
                }
                v
            }
            c if c.is_ascii_alphanumeric() => return Ok(None),
            c => c as u32,
        }))
    }

    fn escape(&mut self) -> TResult<()> {
        let e = self
            .peek()
            .ok_or_else(|| String::from("bad escape (end of pattern)"))?;
        self.pos += 1;
        match e {
            'd' => self.out.push_str(&class_text(&table(DIGIT), false)),
            'D' => self.out.push_str(&class_text(&table(DIGIT), true)),
            's' => self.out.push_str(&class_text(&table(SPACE), false)),
            'S' => self.out.push_str(&class_text(&table(SPACE), true)),
            'w' => self.out.push_str(&class_text(&table(WORD), false)),
            'W' => self.out.push_str(&class_text(&table(WORD), true)),
            'b' => self.out.push_str(&word_boundary(false)),
            'B' => self.out.push_str(&word_boundary(true)),
            'A' => self.out.push_str("\\A"),
            'Z' => self.out.push_str("\\z"),
            '1'..='9' => {
                self.out.push('\\');
                self.out.push(e);
                while let Some(d) = self.peek().filter(char::is_ascii_digit) {
                    self.out.push(d);
                    self.pos += 1;
                }
            }
            _ => match self.char_escape(e)? {
                Some(cp) => {
                    let c = char::from_u32(cp).ok_or_else(|| String::from("bad escape"))?;
                    self.literal(c);
                }
                None => return Err(format!("bad escape \\{e}")),
            },
        }
        Ok(())
    }

    fn class(&mut self) -> TResult<()> {
        let mut negated = false;
        if self.peek() == Some('^') {
            negated = true;
            self.pos += 1;
        }
        let mut ranges: Ranges = Vec::new();
        let mut first = true;
        loop {
            let c = self
                .peek()
                .ok_or_else(|| String::from("unterminated character set"))?;
            self.pos += 1;
            if c == ']' && !first {
                break;
            }
            first = false;
            let lo = match self.class_atom(c)? {
                Atom::Set(s) => {
                    ranges.extend(s);
                    continue;
                }
                Atom::Char(x) => x,
            };
            if self.peek() == Some('-') && self.peek_at(1).is_some_and(|n| n != ']') {
                self.pos += 1;
                let c2 = self
                    .peek()
                    .ok_or_else(|| String::from("unterminated character set"))?;
                self.pos += 1;
                match self.class_atom(c2)? {
                    Atom::Char(hi) => {
                        if hi < lo {
                            return Err(String::from("bad character range"));
                        }
                        ranges.push((lo, hi));
                    }
                    Atom::Set(_) => return Err(String::from("bad character range")),
                }
            } else {
                ranges.push((lo, lo));
            }
        }
        let set = if self.fold {
            ignore_case_closure(ranges)
        } else {
            normalize(ranges)
        };
        self.out.push_str(&class_text(&set, negated));
        Ok(())
    }

    fn class_atom(&mut self, c: char) -> TResult<Atom> {
        if c != '\\' {
            return Ok(Atom::Char(c as u32));
        }
        let e = self
            .peek()
            .ok_or_else(|| String::from("bad escape (end of pattern)"))?;
        self.pos += 1;
        Ok(match e {
            'd' => Atom::Set(table(DIGIT)),
            'D' => Atom::Set(complement(DIGIT)),
            's' => Atom::Set(table(SPACE)),
            'S' => Atom::Set(complement(SPACE)),
            'w' => Atom::Set(table(WORD)),
            'W' => Atom::Set(complement(WORD)),
            'b' => Atom::Char(8),
            _ => match self.char_escape(e)? {
                Some(cp) => Atom::Char(cp),
                None => return Err(format!("bad escape \\{e}")),
            },
        })
    }

    fn group(&mut self) -> TResult<()> {
        // `(` consumed.
        if self.peek() != Some('?') {
            self.out.push('(');
            return Ok(());
        }
        self.pos += 1;
        match self.peek() {
            Some(':' | '=' | '!' | '>') => {
                let c = self.chars[self.pos];
                self.pos += 1;
                self.out.push_str("(?");
                self.out.push(c);
            }
            Some('<') => {
                let n = self.peek_at(1);
                if matches!(n, Some('=' | '!')) {
                    self.out.push_str("(?<");
                    self.out.push(self.chars[self.pos + 1]);
                    self.pos += 2;
                } else {
                    return Err(String::from("unknown extension ?<"));
                }
            }
            Some('P') => {
                self.pos += 1;
                match self.peek() {
                    Some('<') => {
                        self.pos += 1;
                        let mut name = String::new();
                        loop {
                            let c = self
                                .peek()
                                .ok_or_else(|| String::from("missing >, unterminated name"))?;
                            self.pos += 1;
                            if c == '>' {
                                break;
                            }
                            name.push(c);
                        }
                        self.out.push_str(&format!("(?P<{name}>"));
                    }
                    Some('=') => {
                        self.pos += 1;
                        let mut name = String::new();
                        loop {
                            let c = self
                                .peek()
                                .ok_or_else(|| String::from("missing ), unterminated name"))?;
                            self.pos += 1;
                            if c == ')' {
                                break;
                            }
                            name.push(c);
                        }
                        self.out.push_str(&format!("\\k<{name}>"));
                    }
                    _ => return Err(String::from("unknown extension ?P")),
                }
            }
            Some('#') => loop {
                let c = self
                    .peek()
                    .ok_or_else(|| String::from("missing ), unterminated comment"))?;
                self.pos += 1;
                if c == ')' {
                    // A comment matches the empty string.
                    self.out.push_str("(?:)");
                    break;
                }
            },
            _ => {
                // Inline flags: copy the supported ones verbatim up to `)` or `:`.
                let mut flags = String::new();
                while let Some(c) = self.peek() {
                    if c.is_ascii_alphabetic() || c == '-' {
                        if matches!(c, 'i' | 'm' | 's' | '-') {
                            flags.push(c);
                        }
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
                match self.peek() {
                    Some(')') if flags.is_empty() || flags == "-" => {
                        self.pos += 1;
                        self.out.push_str("(?:)");
                    }
                    Some(c @ (')' | ':')) => {
                        self.pos += 1;
                        self.out.push_str("(?");
                        self.out.push_str(&flags);
                        self.out.push(c);
                    }
                    _ => return Err(String::from("unknown extension")),
                }
            }
        }
        Ok(())
    }

    fn run(&mut self) -> TResult<()> {
        while let Some(c) = self.peek() {
            self.pos += 1;
            match c {
                '\\' => self.escape()?,
                '[' => self.class()?,
                '(' => self.group()?,
                '.' => self.out.push_str("[^\\n]"),
                '$' => self.out.push_str("(?:(?=\\n?\\z))"),
                '^' => self.out.push_str("\\A"),
                '|' | ')' | '*' | '+' | '?' => self.out.push(c),
                '{' => {
                    let rest: String = self.chars[self.pos..].iter().collect();
                    match rest.find('}') {
                        Some(end)
                            if rest[..end].chars().all(|d| d.is_ascii_digit() || d == ',')
                                && rest[..end].chars().any(|d| d.is_ascii_digit()) =>
                        {
                            self.out.push('{');
                            let body: String = rest[..end].to_string();
                            let body = if let Some(stripped) = body.strip_prefix(',') {
                                format!("0,{stripped}")
                            } else {
                                body
                            };
                            self.out.push_str(&body);
                            self.out.push('}');
                            self.pos += rest[..end].chars().count() + 1;
                        }
                        _ => self.literal('{'),
                    }
                }
                _ => self.literal(c),
            }
        }
        Ok(())
    }
}

enum Atom {
    Char(u32),
    Set(Ranges),
}

/// Translate a Python pattern (compiled with `IGNORECASE | UNICODE`) to `fancy-regex` syntax.
///
/// # Errors
/// Returns a message describing the first syntax error found.
pub fn translate(pattern: &str) -> Result<String, String> {
    translate_with(pattern, true)
}

/// Like [`translate`], with `IGNORECASE` switched by `fold`.
///
/// # Errors
/// Returns a message describing the first syntax error found.
pub fn translate_with(pattern: &str, fold: bool) -> Result<String, String> {
    let mut t = Translator {
        fold,
        chars: pattern.chars().collect(),
        pos: 0,
        out: String::new(),
    };
    t.run()?;
    Ok(t.out)
}

/// Compile a Python pattern, caching the result by pattern text.
///
/// # Errors
/// Returns a message when the pattern is invalid.
pub fn compile(pattern: &str) -> Result<Regex, String> {
    compile_with(pattern, true)
}

/// Like [`compile`], with `IGNORECASE` switched by `fold`.
///
/// # Errors
/// Returns a message when the pattern is invalid.
pub fn compile_with(pattern: &str, fold: bool) -> Result<Regex, String> {
    static CACHE: OnceLock<Mutex<HashMap<(bool, String), Regex>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some(r) = guard.get(&(fold, pattern.to_string())) {
            return Ok(r.clone());
        }
    }
    let translated = translate_with(pattern, fold)?;
    let regex = fancy_regex::RegexBuilder::new(&translated)
        .backtrack_limit(usize::MAX)
        .build()
        .map_err(|e| e.to_string())?;
    if let Ok(mut guard) = cache.lock() {
        guard.insert((fold, pattern.to_string()), regex.clone());
    }
    Ok(regex)
}

/// Conservative first-character filter for an anchored match: a character it rejects
/// can never start a match. It is a superset of the real first-character set (look-around
/// assertions are ignored, which only widens it).
#[derive(Debug, Clone)]
pub struct FirstFilter {
    ascii: [bool; 128],
    non_ascii: bool,
}

impl FirstFilter {
    /// Whether a match could start with `c`.
    #[inline]
    pub fn admits(&self, c: char) -> bool {
        if c.is_ascii() {
            self.ascii[c as usize]
        } else {
            self.non_ascii
        }
    }
}

/// A compiled pattern with its optional first-character filter.
#[derive(Debug, Clone)]
pub struct Compiled {
    /// The program.
    pub regex: Regex,
    /// First-character filter, when one could be derived.
    pub filter: Option<FirstFilter>,
}

/// Compile `pattern` (as [`compile`]) and derive its filter.
///
/// # Errors
/// Returns a message when the pattern is invalid.
pub fn compile_filtered(pattern: &str) -> Result<Compiled, String> {
    let regex = compile(pattern)?;
    let filter = translate_with(pattern, true)
        .ok()
        .and_then(|t| first_filter(&t));
    Ok(Compiled { regex, filter })
}

/// Remove look-around groups from a translated pattern; `None` when the text uses a
/// construct this scan does not understand.
fn strip_lookarounds(p: &str) -> Option<String> {
    let chars: Vec<char> = p.chars().collect();
    let mut out = String::with_capacity(p.len());
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '\\' => {
                out.push('\\');
                out.push(*chars.get(i + 1)?);
                i += 2;
            }
            '[' => {
                // Flat classes only (the translator emits `\x{..}` escapes).
                out.push('[');
                i += 1;
                while *chars.get(i)? != ']' {
                    match chars[i] {
                        '\\' => {
                            out.push('\\');
                            out.push(*chars.get(i + 1)?);
                            i += 2;
                        }
                        '[' => return None,
                        c => {
                            out.push(c);
                            i += 1;
                        }
                    }
                }
                out.push(']');
                i += 1;
            }
            '(' if chars.get(i + 1) == Some(&'?') => {
                let rest: String = chars[i + 2..chars.len().min(i + 5)].iter().collect();
                if rest.starts_with(':') {
                    out.push_str("(?:");
                    i += 3;
                } else if rest.starts_with('=')
                    || rest.starts_with('!')
                    || rest.starts_with("<=")
                    || rest.starts_with("<!")
                {
                    // Skip to the matching close paren.
                    let mut depth = 0usize;
                    loop {
                        match *chars.get(i)? {
                            '\\' => i += 2,
                            '[' => {
                                i += 1;
                                while *chars.get(i)? != ']' {
                                    if chars[i] == '\\' {
                                        i += 1;
                                    }
                                    i += 1;
                                }
                                i += 1;
                            }
                            '(' => {
                                depth += 1;
                                i += 1;
                            }
                            ')' => {
                                depth -= 1;
                                i += 1;
                                if depth == 0 {
                                    break;
                                }
                            }
                            _ => i += 1,
                        }
                    }
                } else {
                    return None;
                }
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    Some(out)
}

/// First-character set of `hir` plus whether it can match the empty string.
fn first_of(hir: &regex_syntax::hir::Hir, set: &mut Ranges) -> Option<bool> {
    use regex_syntax::hir::{Class, HirKind};
    match hir.kind() {
        HirKind::Empty | HirKind::Look(_) => Some(true),
        HirKind::Literal(l) => {
            let s = std::str::from_utf8(&l.0).ok()?;
            let c = s.chars().next()? as u32;
            set.push((c, c));
            Some(false)
        }
        HirKind::Class(Class::Unicode(u)) => {
            for r in u.iter() {
                set.push((r.start() as u32, r.end() as u32));
            }
            Some(false)
        }
        HirKind::Class(Class::Bytes(_)) => None,
        HirKind::Repetition(r) => {
            let nullable = first_of(&r.sub, set)?;
            Some(nullable || r.min == 0)
        }
        HirKind::Capture(c) => first_of(&c.sub, set),
        HirKind::Concat(v) => {
            for h in v {
                if !first_of(h, set)? {
                    return Some(false);
                }
            }
            Some(true)
        }
        HirKind::Alternation(v) => {
            let mut any = false;
            for h in v {
                any |= first_of(h, set)?;
            }
            Some(any)
        }
    }
}

fn first_filter(translated: &str) -> Option<FirstFilter> {
    let stripped = strip_lookarounds(translated)?;
    let hir = regex_syntax::ParserBuilder::new()
        .build()
        .parse(&stripped)
        .ok()?;
    let mut set = Ranges::new();
    if first_of(&hir, &mut set)? {
        return None;
    }
    let mut ascii = [false; 128];
    let mut non_ascii = false;
    for (lo, hi) in set {
        for c in lo..=hi.min(127) {
            ascii[c as usize] = true;
        }
        if hi > 127 {
            non_ascii = true;
        }
    }
    Some(FirstFilter { ascii, non_ascii })
}
