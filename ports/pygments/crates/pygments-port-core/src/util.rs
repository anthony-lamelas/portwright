//! `pygments.util`: text helpers on code-point strings.

use std::sync::{Arc, OnceLock};

use num_bigint::BigInt;
use pc_re_port_core::matching::{Match, Mode};
use pc_re_port_core::pyrepr::str_repr;
use pc_re_port_core::unicode::is_space;
use pc_re_port_core::Pattern;

use crate::error::{Error, Result};
use crate::modeline::splitlines;
use crate::text::{cps, PyStr};

const DOCTYPE_LOOKUP: &str = "\n    <!DOCTYPE\\s+(\n     [a-zA-Z_][a-zA-Z0-9]*\n     (?: \\s+      # optional in HTML5\n     [a-zA-Z_][a-zA-Z0-9]*\\s+\n     \"[^\"]*\")?\n     )\n     [^>]*>\n";
const TAG: &str = "<([a-zA-Z][a-zA-Z0-9._:-]*)(\\s[^>]*)?>.*?</\\1\\s*>";
const XML_DECL: &str = "\\s*<\\?xml[^>]*\\?>";

const IGNORECASE: i64 = 2;
const MULTILINE: i64 = 8;
const DOTALL: i64 = 16;
const VERBOSE: i64 = 64;

type Cached = std::result::Result<Arc<Pattern>, String>;

fn build(source: &str, flags: i64) -> Cached {
    Pattern::compile(&cps(source), &BigInt::from(flags))
        .map(Arc::new)
        .map_err(|e| e.to_string())
}

fn cached(cell: &'static OnceLock<Cached>, source: &str, flags: i64) -> Result<Arc<Pattern>> {
    cell.get_or_init(|| build(source, flags))
        .clone()
        .map_err(Error::Runtime)
}

/// Runs a compiled pattern over `text[..end]`.
///
/// # Errors
/// If the regex engine fails.
pub fn run(pat: &Arc<Pattern>, text: &[u32], end: usize, mode: Mode) -> Result<Option<Match>> {
    let text: Arc<[u32]> = Arc::from(text);
    let end = end.min(text.len());
    Match::run(pat, &text, 0, end, mode).map_err(|e| Error::Runtime(e.to_string()))
}

/// Matches `xml_decl_re` at the start.
///
/// # Errors
/// If the regex engine fails.
pub fn xml_decl_match(text: &[u32]) -> Result<bool> {
    static P: OnceLock<Cached> = OnceLock::new();
    let pat = cached(&P, XML_DECL, IGNORECASE)?;
    Ok(run(&pat, text, text.len(), Mode::Match)?.is_some())
}

/// `doctype_lookup_re.search(text)`, group 1.
///
/// # Errors
/// If the regex engine fails.
pub fn doctype_lookup(text: &[u32]) -> Result<Option<PyStr>> {
    static P: OnceLock<Cached> = OnceLock::new();
    let pat = cached(&P, DOCTYPE_LOOKUP, DOTALL | MULTILINE | VERBOSE)?;
    Ok(run(&pat, text, text.len(), Mode::Search)?.and_then(|m| m.group_text(1)))
}

/// `tag_re.search(text[:1000])`.
///
/// # Errors
/// If the regex engine fails.
pub fn tag_search(text: &[u32]) -> Result<bool> {
    static P: OnceLock<Cached> = OnceLock::new();
    let pat = cached(&P, TAG, IGNORECASE | DOTALL | MULTILINE)?;
    Ok(run(&pat, text, 1000, Mode::Search)?.is_some())
}

/// `looks_like_xml` (without the original's hash-keyed cache).
///
/// # Errors
/// If the regex engine fails.
pub fn looks_like_xml(text: &[u32]) -> Result<bool> {
    if xml_decl_match(text)? {
        return Ok(true);
    }
    if doctype_lookup(text)?.is_some() {
        return Ok(true);
    }
    tag_search(text)
}

/// `str.lower()`.
#[must_use]
pub fn lower(s: &[u32]) -> PyStr {
    if let Some(text) = crate::text::to_string(s) {
        return text.to_lowercase().chars().map(u32::from).collect();
    }
    // Lone surrogates: lower each valid run separately.
    let mut out = Vec::with_capacity(s.len());
    let mut run = String::new();
    for &c in s {
        match char::from_u32(c) {
            Some(ch) => run.push(ch),
            None => {
                out.extend(run.to_lowercase().chars().map(u32::from));
                run.clear();
                out.push(c);
            }
        }
    }
    out.extend(run.to_lowercase().chars().map(u32::from));
    out
}

/// `str.strip()`.
#[must_use]
pub fn strip(s: &[u32]) -> &[u32] {
    lstrip(s).trim_end_with()
}

trait TrimEnd {
    fn trim_end_with(&self) -> &Self;
}

impl TrimEnd for [u32] {
    fn trim_end_with(&self) -> &Self {
        let mut end = self.len();
        while end > 0 && is_space(self[end - 1]) {
            end -= 1;
        }
        &self[..end]
    }
}

/// `str.lstrip()`.
#[must_use]
pub fn lstrip(s: &[u32]) -> &[u32] {
    let start = s.iter().position(|&c| !is_space(c)).unwrap_or(s.len());
    &s[start..]
}

/// `str.split()` with no arguments.
#[must_use]
pub fn split_whitespace(s: &[u32]) -> Vec<PyStr> {
    s.split(|&c| is_space(c))
        .filter(|p| !p.is_empty())
        .map(<[u32]>::to_vec)
        .collect()
}

/// The last path-like part of the shebang line, if the text has one.
/// `None` when the text has no shebang or nothing usable follows it.
#[must_use]
pub fn shebang_found(text: &[u32]) -> Option<PyStr> {
    let first = match text.iter().position(|&c| c == 0x0a) {
        Some(i) => &text[..i],
        None => text,
    };
    let first = lower(first);
    if !first.starts_with(&[0x23, 0x21]) {
        return None;
    }
    let rest = strip(&first[2..]);
    rest.split(|&c| matches!(c, 0x2f | 0x5c | 0x20))
        .rfind(|x| !x.is_empty() && x.first() != Some(&0x2d))
        .map(<[u32]>::to_vec)
}

/// Source of the pattern `shebang_matches` compiles from `regex`.
#[must_use]
pub fn shebang_regex_source(regex: &[u32]) -> PyStr {
    let mut out = cps("^");
    out.extend_from_slice(regex);
    out.extend(cps("(\\.(exe|cmd|bat|bin))?$"));
    out
}

/// `html.escape(s, quote)`.
#[must_use]
pub fn html_escape(s: &[u32], quote: bool) -> PyStr {
    let mut out = Vec::with_capacity(s.len());
    for &c in s {
        match c {
            0x26 => out.extend(cps("&amp;")),
            0x3c => out.extend(cps("&lt;")),
            0x3e => out.extend(cps("&gt;")),
            0x22 if quote => out.extend(cps("&quot;")),
            0x27 if quote => out.extend(cps("&#x27;")),
            _ => out.push(c),
        }
    }
    out
}

/// The text of `repr(item + '"')` with the final quote mark removed, as
/// `format_lines` writes it.
#[must_use]
pub fn quoted_item(item: &[u32]) -> PyStr {
    let mut s = item.to_vec();
    s.push(0x22);
    let r = str_repr(&s);
    let mut out = Vec::with_capacity(r.len());
    if r.len() >= 2 {
        out.extend_from_slice(&r[..r.len() - 2]);
        out.push(r[r.len() - 1]);
    }
    out
}

/// `docstring_headline` for a docstring.
#[must_use]
pub fn docstring_headline(doc: &[u32]) -> PyStr {
    let mut res: PyStr = Vec::new();
    for line in splitlines(strip(doc)) {
        let line = strip(&line);
        if line.is_empty() {
            break;
        }
        res.push(0x20);
        res.extend_from_slice(line);
    }
    lstrip(&res).to_vec()
}

/// What a string means as a boolean option.
#[must_use]
pub fn bool_word(s: &[u32]) -> Option<bool> {
    let l = lower(s);
    let text = crate::text::to_string(&l)?;
    match text.as_str() {
        "1" | "yes" | "true" | "on" => Some(true),
        "0" | "no" | "false" | "off" => Some(false),
        _ => None,
    }
}

/// `min(1.0, max(0.0, x))` with Python's argument-order tie rules.
#[must_use]
pub fn clamp_score(x: f64) -> f64 {
    let m = if x > 0.0 { x } else { 0.0 };
    if m < 1.0 {
        m
    } else {
        1.0
    }
}
