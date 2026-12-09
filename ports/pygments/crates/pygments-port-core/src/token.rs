//! Token types (`pygments.token`) and the token item every lexer yields.
//!
//! A [`TokenType`] is an interned node of the tree rooted at `Token`:
//! equal types are the same node, so `==` and hashing are pointer-based and
//! the bindings can keep one Python object per node (identity is observable:
//! `Token.Name is Token.Name`). Nodes are never freed.

use std::collections::HashMap;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::{Mutex, OnceLock};

use crate::text::PyStr;

struct Node {
    /// Name parts below the root, e.g. `["Name", "Builtin"]`.
    parts: Vec<String>,
    parent: Option<&'static Node>,
}

fn registry() -> &'static Mutex<HashMap<Vec<String>, &'static Node>> {
    static REG: OnceLock<Mutex<HashMap<Vec<String>, &'static Node>>> = OnceLock::new();
    REG.get_or_init(|| Mutex::new(HashMap::new()))
}

/// An interned token type such as `Token.Name.Builtin`.
#[derive(Clone, Copy)]
pub struct TokenType(&'static Node);

impl TokenType {
    /// The root, `Token`.
    #[must_use]
    pub fn root() -> Self {
        Self::from_parts::<&str>(&[])
    }

    /// Interns the type with these name parts (empty slice = `Token`),
    /// creating missing ancestors.
    #[must_use]
    pub fn from_parts<S: AsRef<str>>(parts: &[S]) -> Self {
        let key: Vec<String> = parts.iter().map(|p| p.as_ref().to_owned()).collect();
        let mut reg = registry()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Self(Self::intern(&mut reg, key))
    }

    fn intern(reg: &mut HashMap<Vec<String>, &'static Node>, key: Vec<String>) -> &'static Node {
        if let Some(node) = reg.get(&key) {
            return node;
        }
        let parent = if key.is_empty() {
            None
        } else {
            Some(Self::intern(reg, key[..key.len() - 1].to_vec()))
        };
        let node: &'static Node = Box::leak(Box::new(Node {
            parts: key.clone(),
            parent,
        }));
        reg.insert(key, node);
        node
    }

    /// Interns from a dotted path below the root (`"Name.Builtin"`; `""` is the root).
    /// No validation: callers decide which names are allowed.
    #[must_use]
    pub fn from_path(path: &str) -> Self {
        if path.is_empty() {
            return Self::root();
        }
        let parts: Vec<&str> = path.split('.').collect();
        Self::from_parts(&parts)
    }

    /// `ttype.parent`; `None` for the root.
    #[must_use]
    pub fn parent(self) -> Option<Self> {
        self.0.parent.map(Self)
    }

    /// The tuple elements of the Python type: the name parts below `Token`.
    #[must_use]
    pub fn parts(&self) -> &[String] {
        &self.0.parts
    }

    /// `ttype.split()`: root first, `self` last.
    #[must_use]
    pub fn split(self) -> Vec<Self> {
        let mut out = Vec::new();
        let mut cur = Some(self.0);
        while let Some(n) = cur {
            out.push(Self(n));
            cur = n.parent;
        }
        out.reverse();
        out
    }
}

impl PartialEq for TokenType {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self.0, other.0)
    }
}
impl Eq for TokenType {}

impl Hash for TokenType {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::ptr::hash(self.0, state);
    }
}

impl fmt::Display for TokenType {
    /// `str(ttype)`: `Token.Name.Builtin`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token")?;
        for p in &self.0.parts {
            write!(f, ".{p}")?;
        }
        Ok(())
    }
}

impl fmt::Debug for TokenType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self}")
    }
}

/// One lexer output item as `(ttype, value)`. `get_tokens_unprocessed` items
/// also carry `index`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    /// Offset of `value` in the input (code points); 0 when unused.
    pub index: usize,
    /// The token type.
    pub ttype: TokenType,
    /// The text.
    pub value: PyStr,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interning() {
        let a = TokenType::from_path("Name.Builtin");
        assert_eq!(a.to_string(), "Token.Name.Builtin");
        assert_eq!(a.split().len(), 3);
    }
}
