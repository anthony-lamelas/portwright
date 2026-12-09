//! Syntax tree of `sqlparse.sql`: an arena of tokens and token groups.
//!
//! Nodes are addressed by [`NodeId`]. Indices follow Python list semantics (negative
//! indices count from the end, slices clamp), because the original exposes them.

use std::fmt;

use crate::tokens::{self, TokenType};
use crate::utils::remove_quotes;

/// Index of a node in a [`Tree`].
pub type NodeId = usize;

/// The class of a node (the `sqlparse.sql` class hierarchy).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NodeKind {
    /// `Token`: a leaf.
    Token,
    /// `TokenList`.
    TokenList,
    /// `NameAliasMixin` (as a concrete base class).
    NameAlias,
    /// `Statement`.
    Statement,
    /// `Identifier`.
    Identifier,
    /// `IdentifierList`.
    IdentifierList,
    /// `TypedLiteral`.
    TypedLiteral,
    /// `Parenthesis`.
    Parenthesis,
    /// `SquareBrackets`.
    SquareBrackets,
    /// `Assignment`.
    Assignment,
    /// `If`.
    If,
    /// `For`.
    For,
    /// `Comparison`.
    Comparison,
    /// `Comment`.
    Comment,
    /// `Where`.
    Where,
    /// `Over`.
    Over,
    /// `Having`.
    Having,
    /// `Case`.
    Case,
    /// `Function`.
    Function,
    /// `Begin`.
    Begin,
    /// `Operation`.
    Operation,
    /// `Values`.
    Values,
    /// `Command`.
    Command,
}

impl NodeKind {
    /// Python class name.
    pub fn name(self) -> &'static str {
        match self {
            Self::Token => "Token",
            Self::TokenList => "TokenList",
            Self::NameAlias => "NameAliasMixin",
            Self::Statement => "Statement",
            Self::Identifier => "Identifier",
            Self::IdentifierList => "IdentifierList",
            Self::TypedLiteral => "TypedLiteral",
            Self::Parenthesis => "Parenthesis",
            Self::SquareBrackets => "SquareBrackets",
            Self::Assignment => "Assignment",
            Self::If => "If",
            Self::For => "For",
            Self::Comparison => "Comparison",
            Self::Comment => "Comment",
            Self::Where => "Where",
            Self::Over => "Over",
            Self::Having => "Having",
            Self::Case => "Case",
            Self::Function => "Function",
            Self::Begin => "Begin",
            Self::Operation => "Operation",
            Self::Values => "Values",
            Self::Command => "Command",
        }
    }

    /// Whether instances of this class are groups.
    pub fn is_group(self) -> bool {
        self != Self::Token
    }

    /// Python `issubclass(self, base)`.
    pub fn is_subclass_of(self, base: Self) -> bool {
        self == base
            || base == Self::Token
            || (base == Self::TokenList && self != Self::Token)
            || (base == Self::NameAlias && matches!(self, Self::Identifier | Self::Function))
    }

    /// All kinds, for lookups by name.
    pub const ALL: [Self; 23] = [
        Self::Token,
        Self::TokenList,
        Self::NameAlias,
        Self::Statement,
        Self::Identifier,
        Self::IdentifierList,
        Self::TypedLiteral,
        Self::Parenthesis,
        Self::SquareBrackets,
        Self::Assignment,
        Self::If,
        Self::For,
        Self::Comparison,
        Self::Comment,
        Self::Where,
        Self::Over,
        Self::Having,
        Self::Case,
        Self::Function,
        Self::Begin,
        Self::Operation,
        Self::Values,
        Self::Command,
    ];
}

/// Errors raised by tree operations, mapped to Python exceptions by the binding.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum SqlError {
    /// `IndexError` with a message.
    Index(String),
    /// `ValueError` with a message.
    Value(String),
}

impl fmt::Display for SqlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Index(m) | Self::Value(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for SqlError {}

fn list_index_error() -> SqlError {
    SqlError::Index("list index out of range".to_string())
}

/// Resolve a Python list index (negative counts from the end).
///
/// # Errors
/// `IndexError` when out of range.
pub fn resolve_index(len: usize, i: isize) -> Result<usize, SqlError> {
    let len_i = isize::try_from(len).map_err(|_| list_index_error())?;
    let r = if i < 0 { i + len_i } else { i };
    if r < 0 || r >= len_i {
        return Err(list_index_error());
    }
    Ok(r as usize)
}

/// Bounds `(lo, hi)` of the Python slice `[start:end]` on a list of `len` items.
pub fn slice_bounds(len: usize, start: Option<isize>, end: Option<isize>) -> (usize, usize) {
    let len_i = len as isize;
    let clamp = |v: isize| -> usize {
        let v = if v < 0 { v + len_i } else { v };
        v.clamp(0, len_i) as usize
    };
    let lo = start.map_or(0, clamp);
    let hi = end.map_or(len, clamp);
    (lo, hi.max(lo))
}

/// Indexes visited by `_token_matching`: `range(start, end)` or, reversed,
/// `range(start - 2, -1, -1)`.
pub fn scan_indexes(
    len: usize,
    start: isize,
    end: Option<isize>,
    reverse: bool,
) -> Box<dyn Iterator<Item = isize>> {
    if reverse {
        Box::new((0..=start.saturating_sub(2)).rev())
    } else {
        let end = end.unwrap_or(len as isize);
        Box::new(start..end)
    }
}

/// A `(ttype, values)` pair as passed to `Token.match`.
#[derive(Clone, Copy, Debug)]
pub struct MatchSpec<'a> {
    /// Token type that must be identical.
    pub ttype: TokenType,
    /// Allowed values, or `None` for any.
    pub values: Option<&'a [&'a str]>,
}

/// Arguments of `imt`.
#[derive(Clone, Copy, Debug, Default)]
pub struct Imt<'a> {
    /// Classes (`isinstance`).
    pub i: &'a [NodeKind],
    /// `Token.match` argument pairs.
    pub m: &'a [MatchSpec<'a>],
    /// Token types (`ttype in t`).
    pub t: &'a [TokenType],
}

/// One node of the tree.
#[derive(Clone, Debug)]
pub struct Node {
    /// Class of the node.
    pub kind: NodeKind,
    /// Token type (`None` for groups).
    pub ttype: Option<TokenType>,
    /// `value` attribute.
    pub value: String,
    /// `normalized` attribute.
    pub normalized: String,
    /// Parent node.
    pub parent: Option<NodeId>,
    /// Child nodes (groups only).
    pub children: Vec<NodeId>,
    /// `is_group` attribute.
    pub is_group: bool,
    /// `is_keyword` attribute.
    pub is_keyword: bool,
    /// `is_whitespace` attribute.
    pub is_whitespace: bool,
    /// `is_newline` attribute.
    pub is_newline: bool,
}

/// Arena holding nodes.
#[derive(Clone, Debug, Default)]
pub struct Tree {
    nodes: Vec<Node>,
}

fn ttype_in(container: TokenType, ttype: Option<TokenType>) -> bool {
    ttype.is_some_and(|t| container.contains(t))
}

impl Tree {
    /// An empty arena.
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of nodes ever allocated.
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// The node `id`.
    ///
    /// # Panics
    /// Never for ids handed out by this tree; callers must not forge ids.
    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id]
    }

    /// Releases spare arena capacity.
    pub fn shrink(&mut self) {
        self.nodes.shrink_to_fit();
    }

    /// Mutable access to the node `id`.
    pub fn node_mut(&mut self, id: NodeId) -> &mut Node {
        &mut self.nodes[id]
    }

    /// `Token(ttype, value)`.
    pub fn new_leaf(&mut self, ttype: Option<TokenType>, value: &str) -> NodeId {
        self.nodes
            .push(Self::make(NodeKind::Token, ttype, value.to_string()));
        self.nodes.len() - 1
    }

    fn make(kind: NodeKind, ttype: Option<TokenType>, value: String) -> Node {
        let is_keyword = ttype_in(tokens::KEYWORD, ttype);
        Node {
            kind,
            ttype,
            normalized: if is_keyword {
                value.to_uppercase()
            } else {
                value.clone()
            },
            value,
            parent: None,
            children: Vec::new(),
            is_group: kind.is_group(),
            is_keyword,
            is_whitespace: ttype_in(tokens::WHITESPACE, ttype),
            is_newline: ttype_in(tokens::NEWLINE, ttype),
        }
    }

    /// `kind(children)`: a group whose value is the children's values joined.
    pub fn new_group(&mut self, kind: NodeKind, children: Vec<NodeId>) -> NodeId {
        let value: String = children
            .iter()
            .map(|&c| self.nodes[c].value.as_str())
            .collect();
        let id = self.nodes.len();
        let mut node = Self::make(kind, None, value);
        node.is_group = true;
        for &c in &children {
            self.nodes[c].parent = Some(id);
        }
        node.children = children;
        self.nodes.push(node);
        id
    }

    /// Copy the subtree rooted at `root` of `other` into this tree (parent links inside
    /// the subtree are kept; the root's parent is cleared). Returns `(old, new)` pairs.
    pub fn import_subtree(&mut self, other: &Tree, root: NodeId) -> Vec<(NodeId, NodeId)> {
        let mut map: Vec<(NodeId, NodeId)> = Vec::new();
        let mut stack = vec![root];
        while let Some(old) = stack.pop() {
            if map.iter().any(|&(o, _)| o == old) {
                continue;
            }
            let new = self.nodes.len();
            let mut node = other.nodes[old].clone();
            node.parent = None;
            self.nodes.push(node);
            map.push((old, new));
            stack.extend(other.nodes[old].children.iter().copied());
        }
        let lookup: std::collections::HashMap<NodeId, NodeId> = map.iter().copied().collect();
        for &(_, new) in &map {
            let node = &mut self.nodes[new];
            let kids: Vec<NodeId> = node
                .children
                .iter()
                .map(|c| lookup.get(c).copied().unwrap_or(*c))
                .collect();
            node.children = kids;
        }
        for &(_, new) in &map {
            let kids = self.nodes[new].children.clone();
            for k in kids {
                self.nodes[k].parent = Some(new);
            }
        }
        map
    }

    /// `Token.flatten`: the leaves below `id` in order (`id` itself for a leaf).
    pub fn flatten(&self, id: NodeId) -> Vec<NodeId> {
        let mut out = Vec::new();
        if self.nodes[id].kind == NodeKind::Token {
            out.push(id);
            return out;
        }
        let mut stack: Vec<NodeId> = self.nodes[id].children.iter().rev().copied().collect();
        while let Some(n) = stack.pop() {
            let node = &self.nodes[n];
            if node.is_group && node.kind != NodeKind::Token {
                stack.extend(node.children.iter().rev().copied());
            } else {
                out.push(n);
            }
        }
        out
    }

    /// `str(token)`.
    pub fn text(&self, id: NodeId) -> String {
        if self.nodes[id].kind == NodeKind::Token {
            return self.nodes[id].value.clone();
        }
        self.flatten(id)
            .iter()
            .map(|&l| self.nodes[l].value.as_str())
            .collect()
    }

    /// `Token.match` without regular expressions.
    pub fn token_match(&self, id: NodeId, ttype: TokenType, values: Option<&[&str]>) -> bool {
        let node = &self.nodes[id];
        if node.ttype != Some(ttype) {
            return false;
        }
        let Some(values) = values else { return true };
        if node.is_keyword {
            values.iter().any(|v| v.to_uppercase() == node.normalized)
        } else {
            values.iter().any(|v| *v == node.normalized)
        }
    }

    /// `Token.match(ttype, patterns, regex=True)`.
    ///
    /// # Errors
    /// The first invalid pattern's message.
    pub fn token_match_regex(
        &self,
        id: NodeId,
        ttype: TokenType,
        patterns: &[&str],
    ) -> Result<bool, String> {
        let node = &self.nodes[id];
        if node.ttype != Some(ttype) {
            return Ok(false);
        }
        for p in patterns {
            let re = crate::pyregex::compile_with(p, node.is_keyword)?;
            if re.is_match(&node.normalized).unwrap_or(false) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// `utils.imt`.
    pub fn imt(&self, id: NodeId, spec: &Imt<'_>) -> bool {
        let node = &self.nodes[id];
        spec.i.iter().any(|&k| node.kind.is_subclass_of(k))
            || spec
                .m
                .iter()
                .any(|m| self.token_match(id, m.ttype, m.values))
            || spec.t.iter().any(|&t| ttype_in(t, node.ttype))
    }

    /// `Token.within(group_cls)` for a class given as kinds.
    pub fn within(&self, id: NodeId, classes: &[NodeKind]) -> bool {
        let mut p = self.nodes[id].parent;
        while let Some(n) = p {
            if classes
                .iter()
                .any(|&k| self.nodes[n].kind.is_subclass_of(k))
            {
                return true;
            }
            p = self.nodes[n].parent;
        }
        false
    }

    /// `Token.has_ancestor(other)`.
    pub fn has_ancestor(&self, id: NodeId, other: NodeId) -> bool {
        let mut p = self.nodes[id].parent;
        while let Some(n) = p {
            if n == other {
                return true;
            }
            p = self.nodes[n].parent;
        }
        false
    }

    /// Children of a group.
    pub fn children(&self, id: NodeId) -> &[NodeId] {
        &self.nodes[id].children
    }

    /// `_groupable_tokens`.
    pub fn groupable_tokens(&self, id: NodeId) -> &[NodeId] {
        let c = &self.nodes[id].children;
        match self.nodes[id].kind {
            NodeKind::Parenthesis | NodeKind::SquareBrackets => {
                if c.len() >= 2 {
                    &c[1..c.len() - 1]
                } else {
                    &[]
                }
            }
            _ => c,
        }
    }

    /// `get_sublists`.
    pub fn sublists(&self, id: NodeId) -> Vec<NodeId> {
        self.nodes[id]
            .children
            .iter()
            .copied()
            .filter(|&c| self.nodes[c].is_group)
            .collect()
    }

    /// `_token_matching`: first `(index, child)` for which `pred` holds.
    ///
    /// # Errors
    /// `IndexError` when the scanned range leaves the list.
    pub fn find_token<F>(
        &self,
        parent: NodeId,
        start: isize,
        end: Option<isize>,
        reverse: bool,
        mut pred: F,
    ) -> Result<Option<(isize, NodeId)>, SqlError>
    where
        F: FnMut(&Tree, NodeId) -> bool,
    {
        let kids = &self.nodes[parent].children;
        for idx in scan_indexes(kids.len(), start, end, reverse) {
            let child = kids[resolve_index(kids.len(), idx)?];
            if pred(self, child) {
                return Ok(Some((idx, child)));
            }
        }
        Ok(None)
    }

    fn skip_matcher(&self, id: NodeId, skip_ws: bool, skip_cm: bool) -> bool {
        let n = &self.nodes[id];
        !((skip_ws && n.is_whitespace)
            || (skip_cm
                && (n.kind.is_subclass_of(NodeKind::Comment)
                    || ttype_in(tokens::COMMENT, n.ttype))))
    }

    /// `token_first`.
    pub fn token_first(&self, parent: NodeId, skip_ws: bool, skip_cm: bool) -> Option<NodeId> {
        let r = self.find_token(parent, 0, None, false, |t, c| {
            t.skip_matcher(c, skip_ws, skip_cm)
        });
        r.ok().flatten().map(|(_, c)| c)
    }

    /// `token_next` / `token_prev`.
    ///
    /// # Errors
    /// `IndexError` for out-of-range scans.
    pub fn token_next(
        &self,
        parent: NodeId,
        idx: Option<isize>,
        skip_ws: bool,
        skip_cm: bool,
        reverse: bool,
    ) -> Result<Option<(isize, NodeId)>, SqlError> {
        let Some(idx) = idx else { return Ok(None) };
        self.find_token(parent, idx.saturating_add(1), None, reverse, |t, c| {
            t.skip_matcher(c, skip_ws, skip_cm)
        })
    }

    /// `token_next_by(i, m, t, idx, end)`.
    ///
    /// # Errors
    /// `IndexError` for out-of-range scans.
    pub fn token_next_by(
        &self,
        parent: NodeId,
        spec: &Imt<'_>,
        idx: isize,
        end: Option<isize>,
    ) -> Result<Option<(isize, NodeId)>, SqlError> {
        self.find_token(parent, idx.saturating_add(1), end, false, |t, c| {
            t.imt(c, spec)
        })
    }

    /// First occurrence of `target` among the children from the Python slice `[start:]`:
    /// `start + tokens[start:].index(token)`.
    ///
    /// # Errors
    /// Returns `None` when absent (the caller raises `ValueError`).
    pub fn token_index(&self, parent: NodeId, target: NodeId, start: isize) -> Option<isize> {
        let kids = &self.nodes[parent].children;
        let (lo, _) = slice_bounds(kids.len(), Some(start), None);
        kids[lo..]
            .iter()
            .position(|&c| c == target)
            .map(|p| start.saturating_add(p as isize))
    }

    /// `group_tokens(grp_cls, start, end, include_end, extend)` for a built-in class;
    /// `extend` must already include the `isinstance(start, grp_cls)` test.
    ///
    /// # Errors
    /// `IndexError` when `start` is out of range.
    pub fn group_tokens(
        &mut self,
        parent: NodeId,
        kind: NodeKind,
        start: isize,
        end: isize,
        include_end: bool,
        extend: bool,
    ) -> Result<NodeId, SqlError> {
        let len = self.nodes[parent].children.len();
        let start_idx = resolve_index(len, start).map(|_| start)?;
        let first = self.nodes[parent].children[resolve_index(len, start_idx)?];
        let end_idx = end.saturating_add(isize::from(include_end));
        if extend {
            let (lo, hi) = slice_bounds(len, Some(start_idx.saturating_add(1)), Some(end_idx));
            let sub: Vec<NodeId> = self.nodes[parent].children.drain(lo..hi).collect();
            let extra: String = sub.iter().map(|&c| self.nodes[c].value.as_str()).collect();
            self.nodes[first].children.extend(sub.iter().copied());
            self.nodes[first].value.push_str(&extra);
            for c in sub {
                self.nodes[c].parent = Some(first);
            }
            Ok(first)
        } else {
            let (lo, hi) = slice_bounds(len, Some(start_idx), Some(end_idx));
            let sub: Vec<NodeId> = self.nodes[parent].children[lo..hi].to_vec();
            let grp = self.new_group(kind, sub);
            self.nodes[parent].children.splice(lo..hi, [grp]);
            self.nodes[grp].parent = Some(parent);
            Ok(grp)
        }
    }

    /// `list.insert(where, token)` plus `token.parent = parent`.
    pub fn insert_at(&mut self, parent: NodeId, at: isize, token: NodeId) {
        let len = self.nodes[parent].children.len() as isize;
        let at = if at < 0 {
            (at + len).max(0)
        } else {
            at.min(len)
        };
        self.nodes[token].parent = Some(parent);
        self.nodes[parent].children.insert(at as usize, token);
    }

    /// `insert_after` with an integer position.
    ///
    /// # Errors
    /// `IndexError` for out-of-range scans.
    pub fn insert_after(
        &mut self,
        parent: NodeId,
        at: isize,
        token: NodeId,
        skip_ws: bool,
    ) -> Result<(), SqlError> {
        let next = self.token_next(parent, Some(at), skip_ws, false, false)?;
        match next {
            None => {
                self.nodes[token].parent = Some(parent);
                self.nodes[parent].children.push(token);
            }
            Some((nidx, _)) => self.insert_at(parent, nidx, token),
        }
        Ok(())
    }

    /// `get_token_at_offset` over code points; `offset` as a comparison on indices.
    pub fn token_at_offset(&self, id: NodeId, offset: i128) -> Option<NodeId> {
        let mut idx: i128 = 0;
        for leaf in self.flatten(id) {
            let end = idx + self.nodes[leaf].value.chars().count() as i128;
            if idx <= offset && offset < end {
                return Some(leaf);
            }
            idx = end;
        }
        None
    }

    fn is_name_alias(&self, id: NodeId) -> bool {
        self.nodes[id].kind.is_subclass_of(NodeKind::NameAlias)
    }

    fn quoted_name(value: &str) -> Result<String, SqlError> {
        remove_quotes(value)
            .map(str::to_string)
            .ok_or_else(|| SqlError::Index("string index out of range".to_string()))
    }

    /// `_get_first_name`.
    fn first_name(
        &self,
        id: NodeId,
        idx: Option<isize>,
        reverse: bool,
        keywords: bool,
        real_name: bool,
    ) -> Result<Option<String>, SqlError> {
        let kids = &self.nodes[id].children;
        let (lo, _) = match idx {
            Some(i) if i != 0 => slice_bounds(kids.len(), Some(i), None),
            _ => (0, kids.len()),
        };
        let slice = &kids[lo..];
        let ordered: Vec<NodeId> = if reverse {
            slice.iter().rev().copied().collect()
        } else {
            slice.to_vec()
        };
        for t in ordered {
            let n = &self.nodes[t];
            let named = n.ttype.is_some_and(|tt| {
                tt == tokens::NAME
                    || tt == tokens::WILDCARD
                    || tt == tokens::STRING_SYMBOL
                    || (keywords && tt == tokens::KEYWORD)
            });
            if named {
                return Self::quoted_name(&n.value).map(Some);
            }
            if n.kind.is_subclass_of(NodeKind::Identifier)
                || n.kind.is_subclass_of(NodeKind::Function)
            {
                return if real_name {
                    self.get_real_name(t)
                } else {
                    self.get_name(t)
                };
            }
        }
        Ok(None)
    }

    /// `get_real_name`.
    ///
    /// # Errors
    /// `IndexError` if a name token has an empty value.
    pub fn get_real_name(&self, id: NodeId) -> Result<Option<String>, SqlError> {
        if !self.is_name_alias(id) {
            return Ok(None);
        }
        self.mixin_real_name(id)
    }

    /// `NameAliasMixin.get_real_name` applied to any group, as an unbound call allows.
    ///
    /// # Errors
    /// `IndexError` if a name token has an empty value.
    pub fn mixin_real_name(&self, id: NodeId) -> Result<Option<String>, SqlError> {
        let mut dot_idx = None;
        for (i, &c) in self.nodes[id].children.iter().enumerate() {
            if self.token_match(c, tokens::PUNCTUATION, Some(&["."])) {
                dot_idx = Some(i as isize);
            }
        }
        self.first_name(id, dot_idx, false, false, true)
    }

    /// `get_alias`.
    ///
    /// # Errors
    /// `IndexError` if a name token has an empty value.
    pub fn get_alias(&self, id: NodeId) -> Result<Option<String>, SqlError> {
        if !self.is_name_alias(id) {
            return Ok(None);
        }
        self.mixin_alias(id)
    }

    /// `NameAliasMixin.get_alias` applied to any group, as an unbound call allows.
    ///
    /// # Errors
    /// `IndexError` if a name token has an empty value.
    pub fn mixin_alias(&self, id: NodeId) -> Result<Option<String>, SqlError> {
        let as_kw = [MatchSpec {
            ttype: tokens::KEYWORD,
            values: Some(&["AS"]),
        }];
        let spec = Imt {
            m: &as_kw,
            ..Imt::default()
        };
        if let Some((kw_idx, _)) = self.token_next_by(id, &spec, -1, None)? {
            return self.first_name(id, Some(kw_idx + 1), false, true, false);
        }
        let ws = [tokens::WHITESPACE];
        let spec = Imt {
            t: &ws,
            ..Imt::default()
        };
        let has_ws = self.token_next_by(id, &spec, -1, None)?.is_some();
        if self.nodes[id].children.len() > 2 && has_ws {
            return self.first_name(id, None, true, false, false);
        }
        Ok(None)
    }

    /// `get_name`: alias or real name (Python `or`).
    ///
    /// # Errors
    /// `IndexError` if a name token has an empty value.
    pub fn get_name(&self, id: NodeId) -> Result<Option<String>, SqlError> {
        let alias = self.get_alias(id)?;
        if alias.as_deref().is_some_and(|a| !a.is_empty()) {
            return Ok(alias);
        }
        self.get_real_name(id)
    }

    /// `get_parent_name`.
    ///
    /// # Errors
    /// `IndexError` on scanning errors or an empty name.
    pub fn get_parent_name(&self, id: NodeId) -> Result<Option<String>, SqlError> {
        let dot = [MatchSpec {
            ttype: tokens::PUNCTUATION,
            values: Some(&["."]),
        }];
        let spec = Imt {
            m: &dot,
            ..Imt::default()
        };
        let dot_idx = self.token_next_by(id, &spec, -1, None)?.map(|(i, _)| i);
        match self.token_next(id, dot_idx, true, false, true)? {
            Some((_, prev)) => Self::quoted_name(&self.nodes[prev].value).map(Some),
            None => Ok(None),
        }
    }

    /// `Statement.get_type`.
    pub fn statement_type(&self, id: NodeId) -> String {
        let unknown = || "UNKNOWN".to_string();
        let Some(token) = self.token_first(id, true, true) else {
            return unknown();
        };
        let tt = self.nodes[token].ttype;
        if tt == Some(tokens::DML) || tt == Some(tokens::DDL) {
            return self.nodes[token].normalized.clone();
        }
        if tt == Some(tokens::CTE) {
            let Some(mut tidx) = self.token_index(id, token, 0) else {
                return unknown();
            };
            while let Ok(Some((i, tok))) = self.token_next(id, Some(tidx), true, false, false) {
                tidx = i;
                let mut tok = tok;
                if matches!(
                    self.nodes[tok].kind,
                    NodeKind::Identifier | NodeKind::IdentifierList
                ) {
                    let Ok(Some((i2, t2))) = self.token_next(id, Some(tidx), true, false, false)
                    else {
                        break;
                    };
                    tidx = i2;
                    tok = t2;
                    if self.nodes[tok].ttype == Some(tokens::DML) {
                        return self.nodes[tok].normalized.clone();
                    }
                }
            }
        }
        unknown()
    }

    /// `Case.get_cases`: `(condition, value)` pairs; condition `None` for ELSE.
    pub fn case_cases(&self, id: NodeId, skip_ws: bool) -> Vec<(Option<Vec<NodeId>>, Vec<NodeId>)> {
        #[derive(PartialEq, Clone, Copy)]
        enum Mode {
            Condition,
            Value,
            Done,
        }
        let mut ret: Vec<(Option<Vec<NodeId>>, Vec<NodeId>)> = Vec::new();
        let mut mode = Mode::Condition;
        for &token in &self.nodes[id].children {
            let n = &self.nodes[token];
            if self.token_match(token, tokens::KEYWORD, Some(&["CASE"]))
                || (skip_ws && ttype_in(tokens::WHITESPACE, n.ttype))
            {
                continue;
            } else if self.token_match(token, tokens::KEYWORD, Some(&["WHEN"])) {
                ret.push((Some(Vec::new()), Vec::new()));
                mode = Mode::Condition;
            } else if self.token_match(token, tokens::KEYWORD, Some(&["THEN"])) {
                mode = Mode::Value;
            } else if self.token_match(token, tokens::KEYWORD, Some(&["ELSE"])) {
                ret.push((None, Vec::new()));
                mode = Mode::Value;
            } else if self.token_match(token, tokens::KEYWORD, Some(&["END"])) {
                mode = Mode::Done;
            }
            if mode != Mode::Done && ret.is_empty() {
                ret.push((Some(Vec::new()), Vec::new()));
            }
            if let Some(last) = ret.last_mut() {
                match mode {
                    Mode::Condition => {
                        if let Some(cond) = last.0.as_mut() {
                            cond.push(token);
                        }
                    }
                    Mode::Value => last.1.push(token),
                    Mode::Done => {}
                }
            }
        }
        ret
    }

    /// `Identifier.is_wildcard`.
    pub fn is_wildcard(&self, id: NodeId) -> bool {
        let t = [tokens::WILDCARD];
        let spec = Imt {
            t: &t,
            ..Imt::default()
        };
        matches!(self.token_next_by(id, &spec, -1, None), Ok(Some(_)))
    }

    /// `Identifier.get_typecast`.
    pub fn get_typecast(&self, id: NodeId) -> Option<String> {
        let m = [MatchSpec {
            ttype: tokens::PUNCTUATION,
            values: Some(&["::"]),
        }];
        let spec = Imt {
            m: &m,
            ..Imt::default()
        };
        let midx = self
            .token_next_by(id, &spec, -1, None)
            .ok()
            .flatten()
            .map(|(i, _)| i);
        let next = self
            .token_next(id, midx, false, false, false)
            .ok()
            .flatten();
        next.map(|(_, n)| self.nodes[n].value.clone())
    }

    /// `Identifier.get_ordering`.
    pub fn get_ordering(&self, id: NodeId) -> Option<String> {
        let t = [tokens::KEYWORD_ORDER];
        let spec = Imt {
            t: &t,
            ..Imt::default()
        };
        let r = self.token_next_by(id, &spec, -1, None).ok().flatten();
        r.map(|(_, n)| self.nodes[n].normalized.clone())
    }

    /// `Identifier.get_array_indices`: children of each square bracket without the brackets.
    pub fn array_indices(&self, id: NodeId) -> Vec<Vec<NodeId>> {
        self.nodes[id]
            .children
            .iter()
            .filter(|&&c| self.nodes[c].kind.is_subclass_of(NodeKind::SquareBrackets))
            .map(|&c| {
                let k = &self.nodes[c].children;
                let (lo, hi) = slice_bounds(k.len(), Some(1), Some(-1));
                k[lo..hi].to_vec()
            })
            .collect()
    }

    /// `IdentifierList.get_identifiers`.
    pub fn identifiers(&self, id: NodeId) -> Vec<NodeId> {
        self.nodes[id]
            .children
            .iter()
            .copied()
            .filter(|&c| {
                !(self.nodes[c].is_whitespace
                    || self.token_match(c, tokens::PUNCTUATION, Some(&[","])))
            })
            .collect()
    }

    /// `Comment.is_multiline`: `Some(bool)`, or `None` for the empty-list result.
    pub fn is_multiline(&self, id: NodeId) -> Option<bool> {
        let first = *self.nodes[id].children.first()?;
        Some(self.nodes[first].ttype == Some(tokens::COMMENT_MULTILINE))
    }
}

/// Python-style message (`re.error` text) for the common syntax errors of a pattern, or
/// `None` when the pattern looks valid to this scan.
pub fn python_regex_error(pattern: &str) -> Option<String> {
    let chars: Vec<char> = pattern.chars().collect();
    let mut open: Vec<usize> = Vec::new();
    // 0: nothing repeatable, 1: an atom, 2: repeated, 3: repeat with a modifier.
    let mut state = 0u8;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '\\' => {
                let Some(&n) = chars.get(i + 1) else {
                    return Some(format!("bad escape (end of pattern) at position {i}"));
                };
                if n.is_ascii_alphabetic() && !"AbBdDsSwWZafnrtvxuUN".contains(n) {
                    return Some(format!("bad escape \\{n} at position {i}"));
                }
                i += 2;
                state = u8::from(!matches!(n, 'A' | 'b' | 'B' | 'Z'));
                continue;
            }
            '[' => {
                let start = i;
                i += 1;
                if chars.get(i) == Some(&'^') {
                    i += 1;
                }
                let mut first = true;
                loop {
                    match chars.get(i) {
                        None => {
                            return Some(format!("unterminated character set at position {start}"))
                        }
                        Some(']') if !first => break,
                        Some('\\') => i += 1,
                        _ => {}
                    }
                    first = false;
                    i += 1;
                }
                i += 1;
                state = 1;
                continue;
            }
            '(' => {
                open.push(i);
                state = 0;
                if chars.get(i + 1) == Some(&'?') {
                    // Group extension such as `(?:`, `(?P<n>` or `(?i)`: skip the marker.
                    i += 2;
                    while matches!(chars.get(i), Some(c) if !matches!(c, ')' | '(' | '\\' | '[' | '|'))
                        && !matches!(chars.get(i - 1), Some(':' | '=' | '!' | '>' | '#'))
                    {
                        i += 1;
                    }
                    continue;
                }
            }
            ')' => {
                if open.pop().is_none() {
                    return Some(format!("unbalanced parenthesis at position {i}"));
                }
                state = 1;
            }
            '|' => state = 0,
            '*' | '+' | '?' => {
                state = match state {
                    0 => return Some(format!("nothing to repeat at position {i}")),
                    1 => 2,
                    2 if c != '*' => 3,
                    _ => return Some(format!("multiple repeat at position {i}")),
                };
            }
            '^' | '$' => state = 0,
            _ => state = 1,
        }
        i += 1;
    }
    open.pop()
        .map(|p| format!("missing ), unterminated subpattern at position {p}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_and_name() {
        let mut t = Tree::new();
        let a = t.new_leaf(Some(tokens::NAME), "a");
        let dot = t.new_leaf(Some(tokens::PUNCTUATION), ".");
        let b = t.new_leaf(Some(tokens::NAME), "\"b\"");
        let g = t.new_group(NodeKind::Identifier, vec![a, dot, b]);
        assert_eq!(t.text(g), "a.\"b\"");
        assert_eq!(t.get_real_name(g), Ok(Some("b".to_string())));
        assert_eq!(t.get_parent_name(g), Ok(Some("a".to_string())));
    }

    #[test]
    fn grouping_replaces_range() {
        let mut t = Tree::new();
        let kids: Vec<NodeId> = (0..4)
            .map(|_| t.new_leaf(Some(tokens::NAME), "x"))
            .collect();
        let root = t.new_group(NodeKind::Statement, kids);
        let g = t.group_tokens(root, NodeKind::Identifier, 1, 2, true, false);
        assert!(g.is_ok());
        assert_eq!(t.children(root).len(), 3);
    }
}
