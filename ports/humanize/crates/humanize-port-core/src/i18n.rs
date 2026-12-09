//! Core (Python-free) logic for `humanize.i18n`: locale-name expansion as done by
//! `gettext.find`, the `.mo` catalog parser of `gettext.GNUTranslations` and the
//! plural-forms expression compiler of `gettext.c2py`.

mod tables;

use std::collections::HashMap;
use tables::{ENCODING_ALIAS, LOCALE_ALIAS};

/// Thousands separator for a locale (`None` is "no locale").
#[must_use]
pub fn thousands_separator(locale: Option<&str>) -> &'static str {
    match locale {
        Some("de_DE" | "it_IT" | "pt_BR" | "tr_TR") => ".",
        Some("fr_FR" | "hu_HU" | "lv") => " ",
        _ => ",",
    }
}

/// Decimal separator for a locale (`None` is "no locale").
#[must_use]
pub fn decimal_separator(locale: Option<&str>) -> &'static str {
    match locale {
        Some("de_DE" | "fr_FR" | "it_IT" | "pt_BR" | "hu_HU" | "lv" | "tr_TR") => ",",
        _ => ".",
    }
}

fn alias(key: &str) -> Option<&'static str> {
    LOCALE_ALIAS
        .binary_search_by(|(k, _)| (*k).cmp(key))
        .ok()
        .map(|i| LOCALE_ALIAS[i].1)
}

fn replace_encoding(code: &str, encoding: &str) -> String {
    let lang = code.split('.').next().unwrap_or(code);
    let norm: String = encoding
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '.' {
                c
            } else {
                '_'
            }
        })
        .collect::<String>()
        .to_lowercase();
    let stripped = norm.replace(['_', '-'], "");
    let found = ENCODING_ALIAS
        .iter()
        .find(|(k, _)| *k == norm)
        .or_else(|| ENCODING_ALIAS.iter().find(|(k, _)| *k == stripped));
    match found {
        Some((_, v)) => format!("{lang}.{v}"),
        None => format!("{lang}.{norm}"),
    }
}

fn append_modifier(code: &str, modifier: &str) -> String {
    if modifier == "euro" {
        match code.split_once('.') {
            None => return format!("{code}.ISO8859-15"),
            Some((_, "ISO8859-15" | "UTF-8")) => return code.to_string(),
            Some((_, "ISO8859-1")) => return replace_encoding(code, "ISO8859-15"),
            Some(_) => {}
        }
    }
    format!("{code}@{modifier}")
}

/// `locale.normalize`.
#[must_use]
pub fn normalize_locale(name: &str) -> String {
    let mut code = name.to_lowercase().replace(':', ".");
    let mut modifier = String::new();
    if let Some((c, m)) = code.clone().split_once('@') {
        code = c.to_string();
        modifier = m.to_string();
    }
    let (langname, encoding) = match code.split('.').collect::<Vec<_>>().as_slice() {
        [l] => ((*l).to_string(), String::new()),
        [l, e, ..] => ((*l).to_string(), (*e).to_string()),
        [] => (String::new(), String::new()),
    };
    let mut lang_enc = langname.clone();
    if !encoding.is_empty() {
        lang_enc.push('.');
        lang_enc.push_str(&encoding.replace(['-', '_'], ""));
    }
    let mut lookup = lang_enc.clone();
    if !modifier.is_empty() {
        lookup.push('@');
        lookup.push_str(&modifier);
    }
    if let Some(c) = alias(&lookup) {
        return c.to_string();
    }
    if !modifier.is_empty() {
        if let Some(c) = alias(&lang_enc) {
            match c.split_once('@') {
                None => return append_modifier(c, &modifier),
                Some((_, m)) if m.to_lowercase() == modifier => return c.to_string(),
                Some(_) => {}
            }
        }
    }
    if !encoding.is_empty() {
        let mut lookup = langname.clone();
        if !modifier.is_empty() {
            lookup.push('@');
            lookup.push_str(&modifier);
        }
        if let Some(c) = alias(&lookup) {
            return match c.split_once('@') {
                None => replace_encoding(c, &encoding),
                Some((c, m)) => format!("{}@{m}", replace_encoding(c, &encoding)),
            };
        }
        if !modifier.is_empty() {
            if let Some(c) = alias(&langname) {
                match c.split_once('@') {
                    None => return append_modifier(&replace_encoding(c, &encoding), &modifier),
                    Some((c, m)) if m.to_lowercase() == modifier => {
                        return format!("{}@{m}", replace_encoding(c, &encoding));
                    }
                    Some(_) => {}
                }
            }
        }
    }
    name.to_string()
}

/// `gettext._expand_lang`.
#[must_use]
pub fn expand_lang(loc: &str) -> Vec<String> {
    let mut loc = normalize_locale(loc);
    let mut mask = 0usize;
    let mut modifier = String::new();
    if let Some(p) = loc.find('@') {
        modifier = loc[p..].to_string();
        loc.truncate(p);
        mask |= 4;
    }
    let mut codeset = String::new();
    if let Some(p) = loc.find('.') {
        codeset = loc[p..].to_string();
        loc.truncate(p);
        mask |= 1;
    }
    let mut territory = String::new();
    if let Some(p) = loc.find('_') {
        territory = loc[p..].to_string();
        loc.truncate(p);
        mask |= 2;
    }
    let mut ret = Vec::new();
    for i in 0..=mask {
        if i & !mask == 0 {
            let mut val = loc.clone();
            if i & 2 != 0 {
                val.push_str(&territory);
            }
            if i & 1 != 0 {
                val.push_str(&codeset);
            }
            if i & 4 != 0 {
                val.push_str(&modifier);
            }
            ret.push(val);
        }
    }
    ret.reverse();
    ret
}

/// Directory names (in search order) `gettext.find` tries for the given languages.
#[must_use]
pub fn candidate_dirs(languages: &[&str]) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    for lang in languages {
        for n in expand_lang(lang) {
            if !seen.contains(&n) {
                seen.push(n);
            }
        }
    }
    let end = seen.iter().position(|l| l == "C").unwrap_or(seen.len());
    seen.truncate(end);
    seen
}

// ---------------------------------------------------------------------------
// Plural-forms expressions (`gettext.c2py`).

/// Failure while compiling a plural expression: a `ValueError` message.
pub type PluralError = String;

struct Tokens<'a> {
    chars: Vec<char>,
    pos: usize,
    done: bool,
    _src: &'a str,
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

impl<'a> Tokens<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            chars: src.chars().collect(),
            pos: 0,
            done: false,
            _src: src,
        }
    }

    fn next_token(&mut self) -> Result<String, PluralError> {
        loop {
            let Some(&c) = self.chars.get(self.pos) else {
                self.done = true;
                return Ok(String::new());
            };
            if c == ' ' || c == '\t' {
                self.pos += 1;
                continue;
            }
            let rest = &self.chars[self.pos..];
            let word_len = rest.iter().take_while(|c| is_word(**c)).count();
            if c.is_ascii_digit() {
                let n = rest.iter().take_while(|c| c.is_ascii_digit()).count();
                if rest.get(n).is_none_or(|c| !is_word(*c)) {
                    self.pos += n;
                    return Ok(rest[..n].iter().collect());
                }
            } else if c == 'n' && rest.get(1).is_none_or(|c| !is_word(*c)) {
                self.pos += 1;
                return Ok("n".into());
            }
            let two: String = rest.iter().take(2).collect();
            let tok = if c == '(' || c == ')' || "-*/%+?:".contains(c) {
                Some(c.to_string())
            } else if "><!".contains(c) {
                Some(if two.ends_with('=') {
                    two
                } else {
                    c.to_string()
                })
            } else if two == "==" || two == "&&" || two == "||" {
                Some(two)
            } else {
                None
            };
            if let Some(t) = tok {
                self.pos += t.chars().count();
                return Ok(t);
            }
            let n = if word_len > 0 { word_len } else { 1 };
            let bad: String = rest[..n].iter().collect();
            self.pos += n;
            return Err(format!("invalid token in plural form: {bad}"));
        }
    }
}

fn unexpected(tok: &str) -> PluralError {
    if tok.is_empty() {
        "unexpected end of plural form".into()
    } else {
        format!("unexpected token in plural form: {tok}")
    }
}

fn binary_priority(op: &str) -> Option<i32> {
    Some(match op {
        "||" => 1,
        "&&" => 2,
        "==" | "!=" => 3,
        "<" | ">" | "<=" | ">=" => 4,
        "+" | "-" => 5,
        "*" | "/" | "%" => 6,
        _ => return None,
    })
}

const TOO_COMPLEX: &str = "plural form expression is too complex";

fn parse(
    tokens: &mut Tokens<'_>,
    priority: i32,
    depth: usize,
) -> Result<(String, String), PluralError> {
    if depth > 200 {
        return Err(TOO_COMPLEX.into());
    }
    let mut result = String::new();
    let mut next = tokens.next_token()?;
    while next == "!" {
        result.push_str("not ");
        next = tokens.next_token()?;
    }
    if next == "(" {
        let (sub, n) = parse(tokens, -1, depth + 1)?;
        result = format!("{result}({sub})");
        next = n;
        if next != ")" {
            return Err("unbalanced parenthesis in plural form".into());
        }
    } else if next == "n" {
        result.push('n');
    } else {
        if next.is_empty() || !next.bytes().all(|b| b.is_ascii_digit()) {
            return Err(unexpected(&next));
        }
        let v = next.trim_start_matches('0');
        result.push_str(if v.is_empty() { "0" } else { v });
    }
    next = tokens.next_token()?;
    let mut j = 100;
    while let Some(i) = binary_priority(&next) {
        if i < priority {
            break;
        }
        if (i == 3 || i == 4) && (j == 3 || j == 4) {
            result = format!("({result})");
        }
        let op = match next.as_str() {
            "||" => "or",
            "&&" => "and",
            "/" => "//",
            o => o,
        }
        .to_string();
        let (right, n) = parse(tokens, i + 1, depth + 1)?;
        next = n;
        result = format!("{result} {op} {right}");
        j = i;
    }
    if j == priority && priority == 4 {
        result = format!("({result})");
    }
    if next == "?" && priority <= 0 {
        let (if_true, n) = parse(tokens, 0, depth + 1)?;
        next = n;
        if next != ":" {
            return Err(unexpected(&next));
        }
        let (if_false, n) = parse(tokens, -1, depth + 1)?;
        next = n;
        result = format!("{if_true} if {result} else {if_false}");
        if priority == 0 {
            result = format!("({result})");
        }
    }
    Ok((result, next))
}

#[derive(Debug, Clone)]
enum Expr {
    Num(i128),
    N,
    Not(Box<Expr>),
    Or(Box<Expr>, Box<Expr>),
    And(Box<Expr>, Box<Expr>),
    Cmp(Box<Expr>, Vec<(String, Expr)>),
    Bin(Box<Expr>, char, Box<Expr>),
    FloorDiv(Box<Expr>, Box<Expr>),
    If(Box<Expr>, Box<Expr>, Box<Expr>),
}

/// Parser for the Python subset `parse` emits.
struct PyParser {
    toks: Vec<String>,
    pos: usize,
}

impl PyParser {
    fn new(src: &str) -> Self {
        let mut toks = Vec::new();
        let chars: Vec<char> = src.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            if c == ' ' {
                i += 1;
            } else if c.is_alphanumeric() {
                let s = i;
                while i < chars.len() && chars[i].is_alphanumeric() {
                    i += 1;
                }
                toks.push(chars[s..i].iter().collect());
            } else {
                let two: String = chars[i..].iter().take(2).collect();
                if ["//", "<=", ">=", "==", "!="].contains(&two.as_str()) {
                    toks.push(two);
                    i += 2;
                } else {
                    toks.push(c.to_string());
                    i += 1;
                }
            }
        }
        Self { toks, pos: 0 }
    }

    fn peek(&self) -> &str {
        self.toks.get(self.pos).map_or("", String::as_str)
    }

    fn eat(&mut self, t: &str) -> bool {
        if self.peek() == t {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn expr(&mut self) -> Result<Expr, PluralError> {
        let body = self.or_test()?;
        if self.eat("if") {
            let cond = self.or_test()?;
            if !self.eat("else") {
                return Err("invalid syntax".into());
            }
            let other = self.expr()?;
            return Ok(Expr::If(Box::new(cond), Box::new(body), Box::new(other)));
        }
        Ok(body)
    }

    fn or_test(&mut self) -> Result<Expr, PluralError> {
        let mut l = self.and_test()?;
        while self.eat("or") {
            l = Expr::Or(Box::new(l), Box::new(self.and_test()?));
        }
        Ok(l)
    }

    fn and_test(&mut self) -> Result<Expr, PluralError> {
        let mut l = self.not_test()?;
        while self.eat("and") {
            l = Expr::And(Box::new(l), Box::new(self.not_test()?));
        }
        Ok(l)
    }

    fn not_test(&mut self) -> Result<Expr, PluralError> {
        if self.eat("not") {
            return Ok(Expr::Not(Box::new(self.not_test()?)));
        }
        let first = self.arith()?;
        let mut rest = Vec::new();
        while ["<", ">", "<=", ">=", "==", "!="].contains(&self.peek()) {
            let op = self.peek().to_string();
            self.pos += 1;
            rest.push((op, self.arith()?));
        }
        Ok(if rest.is_empty() {
            first
        } else {
            Expr::Cmp(Box::new(first), rest)
        })
    }

    fn arith(&mut self) -> Result<Expr, PluralError> {
        let mut l = self.term()?;
        loop {
            let op = match self.peek() {
                "+" => '+',
                "-" => '-',
                _ => return Ok(l),
            };
            self.pos += 1;
            l = Expr::Bin(Box::new(l), op, Box::new(self.term()?));
        }
    }

    fn term(&mut self) -> Result<Expr, PluralError> {
        let mut l = self.atom()?;
        loop {
            let op = match self.peek() {
                "*" => '*',
                "%" => '%',
                "//" => '/',
                _ => return Ok(l),
            };
            self.pos += 1;
            let r = self.atom()?;
            l = if op == '/' {
                Expr::FloorDiv(Box::new(l), Box::new(r))
            } else {
                Expr::Bin(Box::new(l), op, Box::new(r))
            };
        }
    }

    fn atom(&mut self) -> Result<Expr, PluralError> {
        let t = self.peek().to_string();
        self.pos += 1;
        if t == "n" {
            Ok(Expr::N)
        } else if t == "(" {
            let e = self.expr()?;
            if self.eat(")") {
                Ok(e)
            } else {
                Err("invalid syntax".into())
            }
        } else if !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()) {
            Ok(Expr::Num(t.parse().unwrap_or(i128::MAX)))
        } else {
            Err("invalid syntax".into())
        }
    }
}

/// Error raised while evaluating a plural expression.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EvalError {
    /// `ZeroDivisionError` with the given message.
    ZeroDivision(&'static str),
    /// The arithmetic overflowed the 128-bit evaluator.
    Overflow,
}

/// A compiled plural-forms expression.
#[derive(Debug, Clone)]
pub struct Plural(Option<Expr>);

impl Plural {
    /// The default (Germanic) rule: `int(n != 1)`.
    #[must_use]
    pub fn germanic() -> Self {
        Self(None)
    }

    /// Compile the C expression of a `plural=` header (`gettext.c2py`).
    ///
    /// # Errors
    /// Returns the `ValueError` message for an invalid expression.
    pub fn compile(plural: &str) -> Result<Self, PluralError> {
        if plural.chars().count() > 1000 {
            return Err("plural form expression is too long".into());
        }
        let mut tokens = Tokens::new(plural);
        let (result, next) = parse(&mut tokens, -1, 0)?;
        if !next.is_empty() {
            return Err(unexpected(&next));
        }
        let mut depth = 0;
        for c in result.chars() {
            if c == '(' {
                depth += 1;
                if depth > 20 {
                    return Err(TOO_COMPLEX.into());
                }
            } else if c == ')' {
                depth -= 1;
            }
        }
        let mut p = PyParser::new(&result);
        let e = p.expr()?;
        if p.pos != p.toks.len() {
            return Err("invalid syntax".into());
        }
        Ok(Self(Some(e)))
    }

    /// Evaluate for `n`.
    ///
    /// # Errors
    /// Division by zero or arithmetic overflow.
    pub fn eval(&self, n: i128) -> Result<i128, EvalError> {
        match &self.0 {
            None => Ok(i128::from(n != 1)),
            Some(e) => eval(e, n),
        }
    }
}

fn floor_div(a: i128, b: i128) -> Result<i128, EvalError> {
    if b == 0 {
        return Err(EvalError::ZeroDivision(
            "integer division or modulo by zero",
        ));
    }
    let q = a.checked_div(b).ok_or(EvalError::Overflow)?;
    Ok(if a % b != 0 && ((a < 0) != (b < 0)) {
        q - 1
    } else {
        q
    })
}

fn modulo(a: i128, b: i128) -> Result<i128, EvalError> {
    if b == 0 {
        return Err(EvalError::ZeroDivision("integer modulo by zero"));
    }
    let r = a.checked_rem(b).ok_or(EvalError::Overflow)?;
    Ok(if r != 0 && ((r < 0) != (b < 0)) {
        r + b
    } else {
        r
    })
}

fn eval(e: &Expr, n: i128) -> Result<i128, EvalError> {
    Ok(match e {
        Expr::Num(v) => *v,
        Expr::N => n,
        Expr::Not(x) => i128::from(eval(x, n)? == 0),
        Expr::Or(a, b) => {
            let l = eval(a, n)?;
            if l != 0 {
                l
            } else {
                eval(b, n)?
            }
        }
        Expr::And(a, b) => {
            let l = eval(a, n)?;
            if l == 0 {
                l
            } else {
                eval(b, n)?
            }
        }
        Expr::Cmp(first, rest) => {
            let mut left = eval(first, n)?;
            let mut ok = true;
            for (op, r) in rest {
                let right = eval(r, n)?;
                ok = match op.as_str() {
                    "<" => left < right,
                    ">" => left > right,
                    "<=" => left <= right,
                    ">=" => left >= right,
                    "==" => left == right,
                    _ => left != right,
                };
                if !ok {
                    break;
                }
                left = right;
            }
            i128::from(ok)
        }
        Expr::Bin(a, op, b) => {
            let (l, r) = (eval(a, n)?, eval(b, n)?);
            match op {
                '+' => l.checked_add(r),
                '-' => l.checked_sub(r),
                '*' => l.checked_mul(r),
                _ => return modulo(l, r),
            }
            .ok_or(EvalError::Overflow)?
        }
        Expr::FloorDiv(a, b) => floor_div(eval(a, n)?, eval(b, n)?)?,
        Expr::If(c, t, f) => {
            if eval(c, n)? != 0 {
                eval(t, n)?
            } else {
                eval(f, n)?
            }
        }
    })
}

// ---------------------------------------------------------------------------
// .mo catalogs (`gettext.GNUTranslations._parse`).

/// Why a `.mo` file could not be parsed; the binding layer maps each to the exception
/// CPython raises.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MoError {
    /// `struct.error`: fewer bytes than needed.
    Unpack(usize),
    /// `OSError(0, 'Bad magic number', filename)`.
    BadMagic,
    /// `OSError(0, 'Bad version number N', filename)`.
    BadVersion(u32),
    /// `OSError(0, 'File is corrupt', filename)`.
    Corrupt,
    /// `UnicodeDecodeError`.
    Decode {
        /// Codec name.
        encoding: &'static str,
        /// The bytes being decoded.
        data: Vec<u8>,
        /// Start of the bad range.
        start: usize,
        /// End of the bad range.
        end: usize,
        /// Reason text.
        reason: &'static str,
    },
    /// `LookupError: unknown encoding: X`.
    UnknownEncoding(String),
    /// `IndexError: list index out of range`.
    Index,
    /// `ValueError` with a message.
    Value(String),
}

/// Parsed contents of a `.mo` file.
#[derive(Debug, Clone)]
pub struct Catalog {
    /// Singular entries (including `ctx\x04msgid` keys).
    pub singular: HashMap<String, String>,
    /// Plural entries keyed by `(msgid, form index)`.
    pub plural_entries: HashMap<(String, i128), String>,
    /// Header fields in insertion order.
    pub info: Vec<(String, String)>,
    /// Charset from the Content-Type header.
    pub charset: Option<String>,
    /// Plural rule.
    pub plural: Plural,
}

fn decode(bytes: &[u8], charset: &str) -> Result<String, MoError> {
    let norm = charset.to_lowercase().replace(['-', ' '], "_");
    match norm.as_str() {
        "utf_8" | "utf8" | "u8" | "utf" | "utf8_ucs2" | "utf8_ucs4" | "cp65001" => {
            match std::str::from_utf8(bytes) {
                Ok(s) => Ok(s.to_string()),
                Err(e) => {
                    let start = e.valid_up_to();
                    let (end, reason) = match e.error_len() {
                        None => (bytes.len(), "unexpected end of data"),
                        Some(l) => (
                            start + l,
                            if bytes[start] >= 0xC2 && bytes[start] < 0xF5 {
                                "invalid continuation byte"
                            } else {
                                "invalid start byte"
                            },
                        ),
                    };
                    Err(MoError::Decode {
                        encoding: "utf-8",
                        data: bytes.to_vec(),
                        start,
                        end,
                        reason,
                    })
                }
            }
        }
        "ascii" | "us_ascii" | "646" | "ansi_x3.4_1968" => {
            match bytes.iter().position(|b| *b >= 0x80) {
                None => Ok(bytes.iter().map(|b| char::from(*b)).collect()),
                Some(p) => Err(MoError::Decode {
                    encoding: "ascii",
                    data: bytes.to_vec(),
                    start: p,
                    end: p + 1,
                    reason: "ordinal not in range(128)",
                }),
            }
        }
        "latin_1" | "latin1" | "iso_8859_1" | "iso8859_1" | "l1" | "latin" | "8859" | "cp819"
        | "iso8859" | "iso_8859_1_1987" | "ibm819" => {
            Ok(bytes.iter().map(|b| char::from(*b)).collect())
        }
        _ => Err(MoError::UnknownEncoding(charset.to_string())),
    }
}

fn u32_at(buf: &[u8], pos: usize, big: bool) -> Option<u32> {
    let b: [u8; 4] = buf.get(pos..pos.checked_add(4)?)?.try_into().ok()?;
    Some(if big {
        u32::from_be_bytes(b)
    } else {
        u32::from_le_bytes(b)
    })
}

impl Catalog {
    /// Parse the bytes of a `.mo` file.
    ///
    /// # Errors
    /// See [`MoError`].
    pub fn parse(buf: &[u8]) -> Result<Self, MoError> {
        let mut cat = Self {
            singular: HashMap::new(),
            plural_entries: HashMap::new(),
            info: Vec::new(),
            charset: None,
            plural: Plural::germanic(),
        };
        let buflen = buf.len();
        let magic = u32_at(buf, 0, false).ok_or(MoError::Unpack(4))?;
        let big = match magic {
            0x9504_12de => false,
            0xde12_0495 => true,
            _ => return Err(MoError::BadMagic),
        };
        let hdr = |i: usize| u32_at(buf, 4 + 4 * i, big);
        let (Some(version), Some(msgcount), Some(mut masteridx), Some(mut transidx)) =
            (hdr(0), hdr(1), hdr(2), hdr(3))
        else {
            return Err(MoError::Unpack(16));
        };
        let major = version >> 16;
        if major > 1 {
            return Err(MoError::BadVersion(major));
        }
        for _ in 0..msgcount {
            let pair = |idx: u32| -> Result<(usize, usize), MoError> {
                let i = idx as usize;
                match (u32_at(buf, i, big), u32_at(buf, i + 4, big)) {
                    (Some(l), Some(o)) => Ok((l as usize, o as usize)),
                    _ => Err(MoError::Unpack(8)),
                }
            };
            let (mlen, moff) = pair(masteridx)?;
            let (tlen, toff) = pair(transidx)?;
            let (mend, tend) = (moff + mlen, toff + tlen);
            if !(mend < buflen && tend < buflen) {
                return Err(MoError::Corrupt);
            }
            let msg = &buf[moff..mend];
            let tmsg = &buf[toff..tend];
            if mlen == 0 {
                cat.parse_header(tmsg)?;
            }
            let charset = cat.charset.clone().unwrap_or_else(|| "ascii".into());
            if msg.contains(&0) {
                let mut parts = msg.split(|b| *b == 0);
                let (Some(id1), Some(_), None) = (parts.next(), parts.next(), parts.next()) else {
                    return Err(MoError::Value(
                        "too many values to unpack (expected 2)".into(),
                    ));
                };
                let id1 = decode(id1, &charset)?;
                for (i, x) in tmsg.split(|b| *b == 0).enumerate() {
                    cat.plural_entries
                        .insert((id1.clone(), i as i128), decode(x, &charset)?);
                }
            } else {
                cat.singular
                    .insert(decode(msg, &charset)?, decode(tmsg, &charset)?);
            }
            masteridx = masteridx.wrapping_add(8);
            transidx = transidx.wrapping_add(8);
        }
        Ok(cat)
    }

    fn parse_header(&mut self, tmsg: &[u8]) -> Result<(), MoError> {
        let mut lastk: Option<String> = None;
        for b_item in tmsg.split(|b| *b == b'\n') {
            let item = decode(b_item, "utf-8")?.trim().to_string();
            if item.is_empty() {
                continue;
            }
            if item.starts_with("#-#-#-#-#") && item.ends_with("#-#-#-#-#") {
                continue;
            }
            let mut k: Option<String> = None;
            let mut v = String::new();
            if let Some((a, b)) = item.split_once(':') {
                let key = a.trim().to_lowercase();
                v = b.trim().to_string();
                match self.info.iter_mut().find(|(ek, _)| *ek == key) {
                    Some(e) => e.1.clone_from(&v),
                    None => self.info.push((key.clone(), v.clone())),
                }
                lastk = Some(key.clone());
                k = Some(key);
            } else if let Some(lk) = &lastk {
                if let Some(e) = self.info.iter_mut().find(|(ek, _)| ek == lk) {
                    e.1.push('\n');
                    e.1.push_str(&item);
                }
            }
            match k.as_deref() {
                Some("content-type") => {
                    self.charset = Some(
                        v.split("charset=")
                            .nth(1)
                            .ok_or(MoError::Index)?
                            .to_string(),
                    );
                }
                Some("plural-forms") => {
                    let second = v.split(';').nth(1).ok_or(MoError::Index)?;
                    let expr = second.split("plural=").nth(1).ok_or(MoError::Index)?;
                    self.plural = Plural::compile(expr).map_err(MoError::Value)?;
                }
                _ => {}
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expand() {
        assert_eq!(
            expand_lang("de_DE"),
            ["de_DE.ISO8859-1", "de_DE", "de.ISO8859-1", "de"]
        );
        assert_eq!(candidate_dirs(&["fr"])[1], "fr_FR");
    }

    #[test]
    fn plural() {
        let p = Plural::compile("n==1 ? 0 : n%10>=2 && n%10<=4 && (n%100<10 || n%100>=20) ? 1 : 2");
        assert!(p.is_ok());
        let p = p.unwrap_or_else(|_| Plural::germanic());
        assert_eq!(p.eval(3), Ok(1));
        assert_eq!(p.eval(5), Ok(2));
        assert_eq!(p.eval(1), Ok(0));
        assert!(Plural::compile("n=1").is_err());
    }
}
