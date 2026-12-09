//! Token types: the hierarchy of `sqlparse.tokens`.
//!
//! A token type is its path from the root, e.g. `Token.Keyword.DML` is
//! `["Keyword", "DML"]`. Python's `Token.Token`, `Token.String` and `Token.Number`
//! aliases map to the canonical paths (`String` is `Literal.String`).

use std::fmt;

/// A node in the token-type tree. Cheap to copy; equality is by path.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TokenType(pub &'static [&'static str]);

impl TokenType {
    /// Path segments below the root.
    pub fn path(&self) -> &'static [&'static str] {
        self.0
    }

    /// Python `item in self`: `item` is `self` or a descendant of it.
    pub fn contains(&self, item: TokenType) -> bool {
        item.0.starts_with(self.0)
    }

    /// Parent type; `None` for the root.
    pub fn parent(&self) -> Option<TokenType> {
        self.0.split_last().map(|(_, rest)| TokenType(rest))
    }
}

impl fmt::Display for TokenType {
    /// Python `repr`: `Token.Keyword.DML`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token")?;
        for p in self.0 {
            write!(f, ".{p}")?;
        }
        Ok(())
    }
}

impl fmt::Debug for TokenType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

macro_rules! tt {
    ($($name:ident = [$($seg:literal),*];)*) => {
        $(pub const $name: TokenType = TokenType(&[$($seg),*]);)*
    };
}

tt! {
    TOKEN = [];
    TEXT = ["Text"];
    WHITESPACE = ["Text", "Whitespace"];
    NEWLINE = ["Text", "Whitespace", "Newline"];
    ERROR = ["Error"];
    OTHER = ["Other"];
    KEYWORD = ["Keyword"];
    NAME = ["Name"];
    LITERAL = ["Literal"];
    STRING = ["Literal", "String"];
    NUMBER = ["Literal", "Number"];
    PUNCTUATION = ["Punctuation"];
    OPERATOR = ["Operator"];
    COMPARISON = ["Operator", "Comparison"];
    WILDCARD = ["Wildcard"];
    COMMENT = ["Comment"];
    ASSIGNMENT = ["Assignment"];
    GENERIC = ["Generic"];
    COMMAND = ["Generic", "Command"];
    DML = ["Keyword", "DML"];
    DDL = ["Keyword", "DDL"];
    CTE = ["Keyword", "CTE"];
    KEYWORD_ORDER = ["Keyword", "Order"];
    KEYWORD_TZCAST = ["Keyword", "TZCast"];
    NAME_PLACEHOLDER = ["Name", "Placeholder"];
    NAME_BUILTIN = ["Name", "Builtin"];
    STRING_SINGLE = ["Literal", "String", "Single"];
    STRING_SYMBOL = ["Literal", "String", "Symbol"];
    NUMBER_INTEGER = ["Literal", "Number", "Integer"];
    NUMBER_FLOAT = ["Literal", "Number", "Float"];
    NUMBER_HEXADECIMAL = ["Literal", "Number", "Hexadecimal"];
    COMMENT_SINGLE = ["Comment", "Single"];
    COMMENT_SINGLE_HINT = ["Comment", "Single", "Hint"];
    COMMENT_MULTILINE = ["Comment", "Multiline"];
    COMMENT_MULTILINE_HINT = ["Comment", "Multiline", "Hint"];
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contains_and_display() {
        assert!(KEYWORD.contains(DML));
        assert!(!DML.contains(KEYWORD));
        assert_eq!(DML.to_string(), "Token.Keyword.DML");
        assert_eq!(TOKEN.to_string(), "Token");
        assert!(TOKEN.contains(NAME));
    }
}
