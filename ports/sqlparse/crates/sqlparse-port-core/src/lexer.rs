//! The SQL lexer: ordered regex rules plus keyword dictionaries.

use std::collections::HashMap;

use fancy_regex::{Regex, RegexInput};

use crate::delimited::{find_delimited_spans, DelimitedSpans};
use crate::error::{Result, SqlParseError};
use crate::keyword_tables::{self as kt, Action};
use crate::pyregex;
use crate::tokens::{TokenType, ERROR, NAME};

/// Message of the `ValueError` Python raises when a rule matches the empty string
/// (`islice` rejects the negative step `consume` computes).
pub const EMPTY_MATCH_MESSAGE: &str =
    "Stop argument for islice() must be None or an integer: 0 <= x <= sys.maxsize.";

/// A compiled rule: regex plus what to do on a match.
#[derive(Debug, Clone)]
pub struct Rule<A> {
    /// Pattern compiled with Python semantics.
    pub regex: pyregex::Compiled,
    /// The action of the rule.
    pub action: A,
}

/// Compile one rule from a Python pattern.
///
/// # Errors
/// `SqlParseError::Value` carrying the pattern error message.
pub fn compile_rule<A>(pattern: &str, action: A) -> Result<Rule<A>> {
    let regex = pyregex::compile_filtered(pattern).map_err(SqlParseError::Value)?;
    Ok(Rule { regex, action })
}

/// Input text prepared for lexing: positions are character offsets.
#[derive(Debug, Clone)]
pub struct SourceText {
    text: String,
    /// Byte offset of every character, plus the total length.
    offsets: Vec<usize>,
    spans: DelimitedSpans,
}

impl SourceText {
    /// Prepare `chars` for lexing.
    pub fn new(chars: &[char]) -> Self {
        let text: String = chars.iter().collect();
        let mut offsets = Vec::with_capacity(chars.len() + 1);
        let mut at = 0;
        for c in chars {
            offsets.push(at);
            at += c.len_utf8();
        }
        offsets.push(at);
        Self {
            text,
            offsets,
            spans: find_delimited_spans(chars),
        }
    }

    /// Number of characters.
    pub fn len(&self) -> usize {
        self.offsets.len() - 1
    }

    /// Whether the text is empty.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Delimiter positions of the text.
    pub fn spans(&self) -> &DelimitedSpans {
        &self.spans
    }

    /// The characters `start..end` as a string.
    pub fn slice(&self, start: usize, end: usize) -> &str {
        let (a, b) = (self.offsets[start], self.offsets[end]);
        self.text.get(a..b).unwrap_or("")
    }

    /// Python `regex.match(text, pos)`: the end offset of a match starting exactly at `pos`.
    ///
    /// # Errors
    /// `SqlParseError::Value` when the regex engine fails at runtime.
    pub fn match_at(&self, regex: &Regex, pos: usize) -> Result<Option<usize>> {
        self.match_at_inner(regex, pos)
    }

    /// [`Self::match_at`] for a compiled pattern, skipping the regex engine when its
    /// first-character filter rules the character at `pos` out.
    ///
    /// # Errors
    /// `SqlParseError::Value` when the regex engine fails at runtime.
    pub fn match_compiled(&self, prog: &pyregex::Compiled, pos: usize) -> Result<Option<usize>> {
        if let Some(f) = &prog.filter {
            if let Some(c) = self
                .text
                .get(self.offsets[pos]..)
                .and_then(|t| t.chars().next())
            {
                if !f.admits(c) {
                    return Ok(None);
                }
            }
        }
        self.match_at_inner(&prog.regex, pos)
    }

    fn match_at_inner(&self, regex: &Regex, pos: usize) -> Result<Option<usize>> {
        let byte = self.offsets[pos];
        let input = RegexInput::new(self.text.as_str())
            .from_pos(byte)
            .anchored(true);
        match regex.find_input(input) {
            Ok(Some(m)) if m.start() == byte => {
                let end = self.offsets.partition_point(|&o| o < m.end());
                Ok(Some(end))
            }
            Ok(_) => Ok(None),
            Err(e) => Err(SqlParseError::Value(e.to_string())),
        }
    }

    /// First rule that matches at `pos`: its index and the end of the match.
    ///
    /// # Errors
    /// `SqlParseError::Value` when the regex engine fails at runtime.
    pub fn first_match<A>(&self, rules: &[Rule<A>], pos: usize) -> Result<Option<(usize, usize)>> {
        for (i, rule) in rules.iter().enumerate() {
            if let Some(end) = self.match_compiled(&rule.regex, pos)? {
                return Ok(Some((i, end)));
            }
        }
        Ok(None)
    }
}

/// Lexer with the default SQL syntax, or whatever was configured.
#[derive(Debug, Clone, Default)]
pub struct Lexer {
    rules: Vec<Rule<Action>>,
    keywords: Vec<HashMap<String, TokenType>>,
}

impl Lexer {
    /// An unconfigured lexer.
    pub fn new() -> Self {
        Self::default()
    }

    /// A lexer set up with the default rules and keyword tables.
    ///
    /// # Errors
    /// Fails if a default pattern does not compile.
    pub fn with_defaults() -> Result<Self> {
        let mut lexer = Self::new();
        lexer.default_initialization()?;
        Ok(lexer)
    }

    /// Reset to the default syntax.
    ///
    /// # Errors
    /// Fails if a default pattern does not compile.
    pub fn default_initialization(&mut self) -> Result<()> {
        self.clear();
        self.set_sql_regex(kt::SQL_REGEX)?;
        for table in [
            kt::KEYWORDS_COMMON,
            kt::KEYWORDS_ORACLE,
            kt::KEYWORDS_MYSQL,
            kt::KEYWORDS_PLPGSQL,
            kt::KEYWORDS_HQL,
            kt::KEYWORDS_MSACCESS,
            kt::KEYWORDS_SNOWFLAKE,
            kt::KEYWORDS_BIGQUERY,
            kt::KEYWORDS,
        ] {
            self.add_keywords(table);
        }
        Ok(())
    }

    /// Drop all rules and keyword tables.
    pub fn clear(&mut self) {
        self.rules.clear();
        self.keywords.clear();
    }

    /// Replace the rule list.
    ///
    /// # Errors
    /// `SqlParseError::Value` for an invalid pattern.
    pub fn set_sql_regex(&mut self, rules: &[(&str, Action)]) -> Result<()> {
        let mut compiled = Vec::with_capacity(rules.len());
        for (pattern, action) in rules {
            compiled.push(compile_rule(pattern, *action)?);
        }
        self.rules = compiled;
        Ok(())
    }

    /// Append a keyword table; tables are consulted in the order added.
    pub fn add_keywords(&mut self, table: &[(&str, TokenType)]) {
        let map = table.iter().map(|&(k, v)| (k.to_string(), v)).collect();
        self.keywords.push(map);
    }

    /// Token type for `value`: its keyword type, or `Name`.
    pub fn is_keyword(&self, value: &str) -> TokenType {
        let upper = value.to_uppercase();
        self.keywords
            .iter()
            .find_map(|d| d.get(&upper).copied())
            .unwrap_or(NAME)
    }

    /// Split `chars` into `(type, text)` pairs.
    ///
    /// # Errors
    /// `SqlParseError::Value` for a rule matching the empty string (as in Python) or a
    /// regex runtime failure.
    pub fn tokenize(&self, chars: &[char]) -> Result<Vec<(TokenType, String)>> {
        let text = SourceText::new(chars);
        let n = text.len();
        let mut out = Vec::new();
        let mut pos = 0;
        while pos < n {
            if let Some((end, ttype)) = text.spans().resolve(pos) {
                out.push((ttype, text.slice(pos, end).to_string()));
                pos = end;
                continue;
            }
            match text.first_match(&self.rules, pos)? {
                Some((i, end)) => {
                    let value = text.slice(pos, end);
                    match self.rules[i].action {
                        Action::Token(t) => out.push((t, value.to_string())),
                        Action::ProcessAsKeyword => {
                            out.push((self.is_keyword(value), value.to_string()));
                        }
                    }
                    if end == pos {
                        return Err(SqlParseError::Value(EMPTY_MATCH_MESSAGE.to_string()));
                    }
                    pos = end;
                }
                None => {
                    out.push((ERROR, text.slice(pos, pos + 1).to_string()));
                    pos += 1;
                }
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokens::{DML, WHITESPACE};

    #[test]
    fn basic() {
        let lexer = Lexer::with_defaults().unwrap_or_default();
        let chars: Vec<char> = "select a".chars().collect();
        let toks = lexer.tokenize(&chars).unwrap_or_default();
        assert_eq!(
            toks,
            vec![
                (DML, "select".to_string()),
                (WHITESPACE, " ".to_string()),
                (NAME, "a".to_string())
            ]
        );
    }

    #[test]
    fn filter_never_changes_matches() {
        let lexer = Lexer::with_defaults().unwrap_or_default();
        let alphabet: Vec<char> =
            "ab sSiIeEnNlLtT_.,;()'\"`[]$:?@#%-+*/<>=!\n\r\t0123456789xXéÀſıİ\u{2028}\u{a0}日"
                .chars()
                .collect();
        let mut seed = 12345u64;
        for _ in 0..3000 {
            let mut chars = Vec::new();
            for _ in 0..24 {
                seed = seed
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                chars.push(alphabet[(seed >> 33) as usize % alphabet.len()]);
            }
            let text = SourceText::new(&chars);
            for pos in 0..chars.len() {
                for rule in &lexer.rules {
                    assert_eq!(
                        text.match_compiled(&rule.regex, pos).ok(),
                        text.match_at(&rule.regex.regex, pos).ok()
                    );
                }
            }
        }
    }
}
