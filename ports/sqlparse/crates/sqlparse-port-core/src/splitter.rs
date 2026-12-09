//! `sqlparse.engine.statement_splitter`: split a token stream into statements.

use crate::tokens::{self as t, TokenType};

/// A `(ttype, value)` pair as produced by the lexer.
pub type RawToken = (Option<TokenType>, String);

/// Python's `value.split()[0]` failed on a blank keyword value.
#[derive(Debug, Clone, Copy)]
pub struct EmptyKeywordValue;

/// State machine behind `StatementSplitter`.
#[derive(Debug, Clone, Default)]
pub struct Splitter {
    block_stack: Vec<&'static str>,
    parenthesis_level: usize,
    unconfirmed_start: Option<&'static str>,
    is_create: bool,
    seen_begin: bool,
    /// `consume_ws`.
    pub consume_ws: bool,
    /// Tokens of the statement being collected.
    pub tokens: Vec<RawToken>,
    /// Current split level.
    pub level: i64,
}

fn in_keyword(tt: Option<TokenType>) -> bool {
    tt.is_some_and(|x| t::KEYWORD.contains(x))
}

fn in_whitespace(tt: Option<TokenType>) -> bool {
    tt.is_some_and(|x| t::WHITESPACE.contains(x))
}

impl Splitter {
    /// A fresh splitter.
    pub fn new() -> Self {
        Self::default()
    }

    /// `_reset`.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    fn handle_nested_block(&mut self, unified: &str) -> Option<i64> {
        match unified {
            "FOR" => {
                self.unconfirmed_start = Some("FOR");
                return Some(0);
            }
            "WHILE" => {
                self.unconfirmed_start = Some("WHILE");
                return Some(0);
            }
            "LOOP" | "DO" => {
                if let Some(s) = self.unconfirmed_start {
                    self.block_stack.push(s);
                    self.unconfirmed_start = None;
                    return Some(1);
                }
                if unified == "LOOP" {
                    self.block_stack.push("LOOP");
                    return Some(1);
                }
            }
            _ => {}
        }
        if unified == "IF" || unified == "CASE" {
            self.block_stack
                .push(if unified == "IF" { "IF" } else { "CASE" });
            return Some(1);
        }
        None
    }

    fn handle_closing_keyword(&mut self, unified: &str) -> i64 {
        let top = self.block_stack.last().copied();
        let pop_if = |s: &mut Self, ok: bool| {
            if ok {
                s.block_stack.pop();
                -1
            } else {
                0
            }
        };
        match unified {
            "END IF" => pop_if(self, top == Some("IF")),
            "END FOR" => pop_if(self, top == Some("FOR")),
            "END WHILE" => pop_if(self, top == Some("WHILE")),
            "END LOOP" => pop_if(self, matches!(top, Some("LOOP" | "FOR" | "WHILE"))),
            "END CASE" => pop_if(self, top == Some("CASE")),
            "END" => {
                self.block_stack.pop();
                -1
            }
            _ => 0,
        }
    }

    fn change_splitlevel(&mut self, ttype: Option<TokenType>, value: &str) -> i64 {
        if ttype == Some(t::PUNCTUATION) && value == ";" {
            self.unconfirmed_start = None;
            if self.seen_begin {
                self.seen_begin = false;
                if self.block_stack.last() == Some(&"BEGIN") {
                    self.block_stack.pop();
                    return -1;
                }
            }
            return 0;
        }
        if ttype == Some(t::PUNCTUATION) && value == "(" {
            self.parenthesis_level += 1;
            return 1;
        } else if ttype == Some(t::PUNCTUATION) && value == ")" {
            self.parenthesis_level = self.parenthesis_level.saturating_sub(1);
            return -1;
        } else if !in_keyword(ttype) {
            return 0;
        }
        let unified = value.to_uppercase();
        if ttype == Some(t::DDL) && unified.starts_with("CREATE") {
            self.is_create = true;
            return 0;
        }
        if unified == "DECLARE" && self.is_create && self.block_stack.is_empty() {
            self.block_stack.push("DECLARE");
            return 1;
        }
        if unified == "BEGIN" {
            self.seen_begin = true;
            if self.block_stack.last() == Some(&"DECLARE") {
                self.block_stack.pop();
                self.block_stack.push("BEGIN");
                return 0;
            }
            self.block_stack.push("BEGIN");
            return 1;
        }
        if self.seen_begin
            && (ttype == Some(t::KEYWORD) || ttype == Some(t::NAME))
            && matches!(
                unified.as_str(),
                "TRANSACTION"
                    | "WORK"
                    | "TRAN"
                    | "DISTRIBUTED"
                    | "DEFERRED"
                    | "IMMEDIATE"
                    | "EXCLUSIVE"
            )
        {
            self.seen_begin = false;
            if self.block_stack.last() == Some(&"BEGIN") {
                self.block_stack.pop();
                return -1;
            }
            return 0;
        }
        if self.block_stack.contains(&"BEGIN") {
            if let Some(res) = self.handle_nested_block(&unified) {
                return res;
            }
        }
        self.handle_closing_keyword(&unified)
    }

    /// Whether the next token (of this type) first completes the pending statement.
    pub fn completes_statement(&self, ttype: Option<TokenType>) -> bool {
        self.consume_ws && ttype != Some(t::WHITESPACE) && ttype != Some(t::COMMENT_SINGLE)
    }

    /// Feed one token. Returns the finished statement when this token starts a new one.
    ///
    /// # Errors
    /// `EmptyKeywordValue` where Python's `value.split()[0]` raises `IndexError`.
    pub fn push(
        &mut self,
        ttype: Option<TokenType>,
        value: &str,
    ) -> Result<Option<Vec<RawToken>>, EmptyKeywordValue> {
        let mut done = None;
        if self.completes_statement(ttype) {
            done = Some(std::mem::take(&mut self.tokens));
            self.reset();
        }
        self.feed(ttype, value)?;
        Ok(done)
    }

    /// Process one token without the end-of-statement check.
    ///
    /// # Errors
    /// `EmptyKeywordValue` where Python's `value.split()[0]` raises `IndexError`.
    pub fn feed(&mut self, ttype: Option<TokenType>, value: &str) -> Result<(), EmptyKeywordValue> {
        self.level += self.change_splitlevel(ttype, value);
        self.tokens.push((ttype, value.to_string()));
        if ttype == Some(t::PUNCTUATION) && value == ";" {
            self.seen_begin = false;
            if self.level <= 0 && !self.block_stack.contains(&"BEGIN") {
                self.consume_ws = true;
            }
        } else if ttype == Some(t::KEYWORD)
            && python_split_first(value).ok_or(EmptyKeywordValue)? == "GO"
        {
            self.consume_ws = true;
        } else if !matches!(
            ttype,
            Some(x) if x == t::WHITESPACE || x == t::NEWLINE || x == t::COMMENT_SINGLE || x == t::COMMENT_MULTILINE
        ) && !(ttype == Some(t::KEYWORD) && value.to_uppercase() == "BEGIN")
        {
            self.seen_begin = false;
        }
        Ok(())
    }

    /// The pending statement at the end of the stream, if it has content.
    pub fn finish(&mut self) -> Option<Vec<RawToken>> {
        if !self.tokens.is_empty() && !self.tokens.iter().all(|(tt, _)| in_whitespace(*tt)) {
            // The original does not reset after the final yield.
            return Some(self.tokens.clone());
        }
        None
    }
}

/// `value.split()[0]`; `None` when the value is blank (Python raises `IndexError`).
pub fn python_split_first(value: &str) -> Option<&str> {
    value
        .split(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
        .find(|s| !s.is_empty())
}
