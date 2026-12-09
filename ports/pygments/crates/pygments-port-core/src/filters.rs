//! `pygments.filters`: the pure text logic of the built-in filters.

use std::sync::Arc;

use num_bigint::BigInt;
use num_traits::Zero;
use pc_re_port_core::api::escape_text;
use pc_re_port_core::scan;
use pc_re_port_core::Pattern;

use crate::error::{Error, Result};
use crate::symbols_data::{ISABELLE_SYMBOLS, LATEX_SYMBOLS};
use crate::text::{cps, PyStr};

/// The `(symbol, replacement)` table for `lang` (`"isabelle"` or `"latex"`).
#[must_use]
pub fn symbol_table(lang: &str) -> Option<&'static [(&'static str, &'static str)]> {
    match lang {
        "isabelle" => Some(ISABELLE_SYMBOLS),
        "latex" => Some(LATEX_SYMBOLS),
        _ => None,
    }
}

fn compile(source: &[u32]) -> Result<Arc<Pattern>> {
    Pattern::compile(source, &BigInt::zero())
        .map(Arc::new)
        .map_err(|e| Error::Runtime(e.to_string()))
}

/// `re._compile(pattern, flags)`, used to rebuild a pickled pattern.
///
/// # Errors
/// If the regex engine rejects the pattern.
pub fn compile_with_flags(source: &[u32], flags: i32) -> Result<Arc<Pattern>> {
    Pattern::compile(source, &BigInt::from(flags))
        .map(Arc::new)
        .map_err(|e| Error::Runtime(e.to_string()))
}

/// `re.compile(r'\b({})\b'.format('|'.join(re.escape(t) for t in tags if t)))`.
///
/// # Errors
/// If the regex engine rejects the pattern.
pub fn code_tag_pattern(tags: &[PyStr]) -> Result<Arc<Pattern>> {
    let mut src = cps("\\b(");
    let mut first = true;
    for tag in tags.iter().filter(|t| !t.is_empty()) {
        if !first {
            src.push(u32::from('|'));
        }
        first = false;
        src.extend(escape_text(tag));
    }
    src.extend(cps(")\\b"));
    compile(&src)
}

/// The pattern `\s`.
///
/// # Errors
/// If the regex engine rejects the pattern.
pub fn whitespace_pattern() -> Result<Arc<Pattern>> {
    compile(&cps("\\s"))
}

/// One piece of `_replace_special`: plain text or a special match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    /// Whether this is a regex match (yielded with the special token type).
    pub special: bool,
    /// The text of the piece.
    pub text: PyStr,
}

/// The pieces `_replace_special` yields for `value`.
///
/// # Errors
/// If the regex engine fails.
pub fn split_special(pattern: &Arc<Pattern>, value: &[u32]) -> Result<Vec<Piece>> {
    let arc: Arc<[u32]> = Arc::from(value);
    let matches =
        scan::finditer(pattern, &arc, 0, value.len()).map_err(|e| Error::Runtime(e.to_string()))?;
    let mut out = Vec::new();
    let mut last = 0usize;
    for m in matches {
        let (a, b) = m.span_of(0);
        let (start, end) = (
            usize::try_from(a).unwrap_or(0),
            usize::try_from(b).unwrap_or(0),
        );
        if start != last {
            out.push(Piece {
                special: false,
                text: value.get(last..start).unwrap_or_default().to_vec(),
            });
        }
        out.push(Piece {
            special: true,
            text: value.get(start..end).unwrap_or_default().to_vec(),
        });
        last = end;
    }
    if last != value.len() {
        out.push(Piece {
            special: false,
            text: value.get(last..).unwrap_or_default().to_vec(),
        });
    }
    Ok(out)
}
