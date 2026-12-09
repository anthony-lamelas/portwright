//! `sqlparse.engine.grouping`: passes that turn a flat statement into a tree, in place.

use crate::sql::{resolve_index, NodeId, NodeKind, SqlError, Tree};
use crate::tokens::{self as t, TokenType};

/// Errors of the grouping passes.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum GroupingError {
    /// `SQLParseError` with a message.
    Parse(String),
    /// A tree error (`IndexError`/`ValueError`).
    Sql(SqlError),
    /// `RecursionError`.
    Recursion,
}

impl From<SqlError> for GroupingError {
    fn from(e: SqlError) -> Self {
        Self::Sql(e)
    }
}

type Res<T> = Result<T, GroupingError>;

/// The module level limits `MAX_GROUPING_DEPTH` and `MAX_GROUPING_TOKENS`.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Maximum nesting depth (`None` disables the check).
    pub max_depth: Option<i64>,
    /// Maximum number of tokens in one list (`None` disables the check).
    pub max_tokens: Option<i64>,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_depth: Some(100),
            max_tokens: Some(10000),
        }
    }
}

/// Depth after which the `@recurse` passes give up (CPython's limit is 1000 frames).
const RECURSION_LIMIT: usize = 900;

const T_NUMERICAL: [TokenType; 3] = [t::NUMBER, t::NUMBER_INTEGER, t::NUMBER_FLOAT];
const T_STRING: [TokenType; 3] = [t::STRING, t::STRING_SINGLE, t::STRING_SYMBOL];
const T_NAME: [TokenType; 2] = [t::NAME, t::NAME_PLACEHOLDER];

/// The grouping functions of the module.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Pass {
    /// `group_brackets`
    Brackets,
    /// `group_parenthesis`
    Parenthesis,
    /// `group_case`
    Case,
    /// `group_if`
    If,
    /// `group_for`
    For,
    /// `group_begin`
    Begin,
    /// `group_typecasts`
    Typecasts,
    /// `group_tzcasts`
    Tzcasts,
    /// `group_typed_literal`
    TypedLiteral,
    /// `group_period`
    Period,
    /// `group_as`
    As,
    /// `group_assignment`
    Assignment,
    /// `group_comparison`
    Comparison,
    /// `group_identifier`
    Identifier,
    /// `group_over`
    Over,
    /// `group_arrays`
    Arrays,
    /// `group_operator`
    Operator,
    /// `group_identifier_list`
    IdentifierList,
    /// `group_comments`
    Comments,
    /// `group_where`
    Where,
    /// `group_aliased`
    Aliased,
    /// `group_functions`
    Functions,
    /// `group_order`
    Order,
    /// `align_comments`
    AlignComments,
    /// `group_values`
    Values,
}

/// The order of `grouping.group`.
pub const GROUP_ORDER: [Pass; 25] = [
    Pass::Comments,
    Pass::Brackets,
    Pass::Parenthesis,
    Pass::Case,
    Pass::If,
    Pass::For,
    Pass::Begin,
    Pass::Over,
    Pass::Functions,
    Pass::Where,
    Pass::Period,
    Pass::Arrays,
    Pass::Identifier,
    Pass::Order,
    Pass::Typecasts,
    Pass::Tzcasts,
    Pass::TypedLiteral,
    Pass::Operator,
    Pass::Comparison,
    Pass::As,
    Pass::Aliased,
    Pass::Assignment,
    Pass::AlignComments,
    Pass::IdentifierList,
    Pass::Values,
];

/// `grouping.group(stmt)`.
///
/// # Errors
/// Limit violations and tree errors.
pub fn group(tree: &mut Tree, stmt: NodeId, limits: &Limits) -> Res<()> {
    for pass in GROUP_ORDER {
        run_pass(tree, stmt, pass, limits)?;
    }
    Ok(())
}

/// Run one grouping function on `tlist`.
///
/// # Errors
/// Limit violations and tree errors.
pub fn run_pass(tree: &mut Tree, tlist: NodeId, pass: Pass, limits: &Limits) -> Res<()> {
    match pass {
        Pass::Brackets => group_matching(tree, tlist, NodeKind::SquareBrackets, limits, 0),
        Pass::Parenthesis => group_matching(tree, tlist, NodeKind::Parenthesis, limits, 0),
        Pass::Case => group_matching(tree, tlist, NodeKind::Case, limits, 0),
        Pass::If => group_matching(tree, tlist, NodeKind::If, limits, 0),
        Pass::For => group_matching(tree, tlist, NodeKind::For, limits, 0),
        Pass::Begin => group_matching(tree, tlist, NodeKind::Begin, limits, 0),
        Pass::Typecasts => group_typecasts(tree, tlist, limits),
        Pass::Tzcasts => group_tzcasts(tree, tlist, limits),
        Pass::TypedLiteral => group_typed_literal(tree, tlist, limits),
        Pass::Period => group_period(tree, tlist, limits),
        Pass::As => group_as(tree, tlist, limits),
        Pass::Assignment => group_assignment(tree, tlist, limits),
        Pass::Comparison => group_comparison(tree, tlist, limits),
        Pass::Identifier => recurse(tree, tlist, &[NodeKind::Identifier], 0, &|tr, tl| {
            group_identifier(tr, tl)
        }),
        Pass::Over => recurse(tree, tlist, &[NodeKind::Over], 0, &|tr, tl| {
            group_over(tr, tl)
        }),
        Pass::Arrays => group_arrays(tree, tlist, limits),
        Pass::Operator => group_operator(tree, tlist, limits),
        Pass::IdentifierList => group_identifier_list(tree, tlist, limits),
        Pass::Comments => recurse(tree, tlist, &[NodeKind::Comment], 0, &|tr, tl| {
            group_comments(tr, tl)
        }),
        Pass::Where => recurse(tree, tlist, &[NodeKind::Where], 0, &|tr, tl| {
            group_where(tr, tl)
        }),
        Pass::Aliased => recurse(tree, tlist, &[], 0, &|tr, tl| group_aliased(tr, tl)),
        Pass::Functions => recurse(tree, tlist, &[NodeKind::Function], 0, &|tr, tl| {
            group_functions(tr, tl)
        }),
        Pass::Order => recurse(tree, tlist, &[NodeKind::Identifier], 0, &|tr, tl| {
            group_order(tr, tl)
        }),
        Pass::AlignComments => recurse(tree, tlist, &[], 0, &|tr, tl| align_comments(tr, tl)),
        Pass::Values => group_values(tree, tlist),
    }
}

// ---------------------------------------------------------------------------------------
// helpers

fn recurse(
    tree: &mut Tree,
    tlist: NodeId,
    exclude: &[NodeKind],
    depth: usize,
    f: &dyn Fn(&mut Tree, NodeId) -> Res<()>,
) -> Res<()> {
    if depth > RECURSION_LIMIT {
        return Err(GroupingError::Recursion);
    }
    for sg in tree.sublists(tlist) {
        let kind = tree.node(sg).kind;
        if !exclude.iter().any(|&k| kind.is_subclass_of(k)) {
            recurse(tree, sg, exclude, depth + 1, f)?;
        }
    }
    f(tree, tlist)
}

/// `ttype in (tuple of types)`: membership by equality.
fn exact(tt: Option<TokenType>, list: &[TokenType]) -> bool {
    tt.is_some_and(|x| list.contains(&x))
}

/// `ttype in TokenType`: `ttype` is the type or a descendant.
fn within(container: TokenType, tt: Option<TokenType>) -> bool {
    tt.is_some_and(|x| container.contains(x))
}

fn is_kind(tree: &Tree, id: NodeId, kinds: &[NodeKind]) -> bool {
    let k = tree.node(id).kind;
    kinds.iter().any(|&b| k.is_subclass_of(b))
}

type MatchPair<'a> = (TokenType, Option<&'a [&'a str]>);

/// `utils.imt` where tuple valued `t` compares by equality.
fn imt(
    tree: &Tree,
    id: Option<NodeId>,
    i: &[NodeKind],
    m: &[MatchPair<'_>],
    tuple_t: &[TokenType],
) -> bool {
    let Some(id) = id else { return false };
    is_kind(tree, id, i)
        || m.iter().any(|&(tt, v)| tree.token_match(id, tt, v))
        || exact(tree.node(id).ttype, tuple_t)
}

fn imt_in(tree: &Tree, id: Option<NodeId>, i: &[NodeKind], single_t: TokenType) -> bool {
    let Some(id) = id else { return false };
    is_kind(tree, id, i) || within(single_t, tree.node(id).ttype)
}

fn kw(tree: &Tree, id: NodeId, values: &[&str]) -> bool {
    tree.token_match(id, t::KEYWORD, Some(values))
}

fn next_tok(tree: &Tree, tlist: NodeId, idx: Option<isize>) -> Res<Option<(isize, NodeId)>> {
    Ok(tree.token_next(tlist, idx, true, false, false)?)
}

fn prev_tok(tree: &Tree, tlist: NodeId, idx: isize) -> Res<Option<(isize, NodeId)>> {
    Ok(tree.token_next(tlist, Some(idx), true, false, true)?)
}

fn next_by(
    tree: &Tree,
    tlist: NodeId,
    idx: isize,
    pred: &dyn Fn(&Tree, NodeId) -> bool,
) -> Res<Option<(isize, NodeId)>> {
    Ok(
        tree.find_token(tlist, idx.saturating_add(1), None, false, |tr, c| {
            pred(tr, c)
        })?,
    )
}

fn child_at(tree: &Tree, tlist: NodeId, idx: isize) -> Res<NodeId> {
    let kids = tree.children(tlist);
    Ok(kids[resolve_index(kids.len(), idx)?])
}

fn check_limits(tree: &Tree, tlist: NodeId, limits: &Limits, depth: i64) -> Res<()> {
    if let Some(max) = limits.max_depth {
        if depth > max {
            return Err(GroupingError::Parse(format!(
                "Maximum grouping depth exceeded ({max})."
            )));
        }
    }
    if let Some(max) = limits.max_tokens {
        if i64::try_from(tree.children(tlist).len()).unwrap_or(i64::MAX) > max {
            return Err(GroupingError::Parse(format!(
                "Maximum number of tokens exceeded ({max})."
            )));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------
// _group_matching

fn open_close(kind: NodeKind) -> (MatchPair<'static>, MatchPair<'static>) {
    match kind {
        NodeKind::SquareBrackets => (
            (t::PUNCTUATION, Some(&["["])),
            (t::PUNCTUATION, Some(&["]"])),
        ),
        NodeKind::Parenthesis => (
            (t::PUNCTUATION, Some(&["("])),
            (t::PUNCTUATION, Some(&[")"])),
        ),
        NodeKind::Case => ((t::KEYWORD, Some(&["CASE"])), (t::KEYWORD, Some(&["END"]))),
        NodeKind::If => ((t::KEYWORD, Some(&["IF"])), (t::KEYWORD, Some(&["END IF"]))),
        NodeKind::For => (
            (t::KEYWORD, Some(&["FOR", "FOREACH"])),
            (t::KEYWORD, Some(&["END LOOP"])),
        ),
        _ => ((t::KEYWORD, Some(&["BEGIN"])), (t::KEYWORD, Some(&["END"]))),
    }
}

fn group_matching(
    tree: &mut Tree,
    tlist: NodeId,
    cls: NodeKind,
    limits: &Limits,
    depth: i64,
) -> Res<()> {
    check_limits(tree, tlist, limits, depth)?;
    let (open, close) = open_close(cls);
    let mut opens: Vec<isize> = Vec::new();
    let mut offset: isize = 0;
    let snapshot: Vec<NodeId> = tree.children(tlist).to_vec();
    for (idx, &token) in snapshot.iter().enumerate() {
        let tidx = idx as isize - offset;
        let node = tree.node(token);
        if node.is_whitespace {
            continue;
        }
        if node.is_group && !node.kind.is_subclass_of(cls) {
            group_matching(tree, token, cls, limits, depth + 1)?;
            continue;
        }
        if tree.token_match(token, open.0, open.1) {
            opens.push(tidx);
        } else if tree.token_match(token, close.0, close.1) {
            let Some(open_idx) = opens.pop() else {
                continue;
            };
            tree.group_tokens(tlist, cls, open_idx, tidx, true, false)?;
            offset += tidx - open_idx;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------
// _group

type Valid<'a> = &'a dyn Fn(&Tree, Option<NodeId>) -> bool;
type Post<'a> =
    &'a dyn Fn(&mut Tree, NodeId, Option<isize>, isize, Option<isize>) -> Res<(isize, isize)>;

struct Spec<'a> {
    kind: NodeKind,
    extend: bool,
    recurse: bool,
    matcher: &'a dyn Fn(&Tree, NodeId) -> bool,
    valid_prev: Valid<'a>,
    valid_next: Valid<'a>,
    post: Post<'a>,
}

fn is_delimiter(tree: &Tree, tlist: NodeId, token: Option<NodeId>) -> bool {
    let Some(token) = token else { return false };
    let node = tree.node(tlist);
    matches!(
        node.kind,
        NodeKind::Parenthesis
            | NodeKind::SquareBrackets
            | NodeKind::Case
            | NodeKind::If
            | NodeKind::For
            | NodeKind::Begin
    ) && (node.children.first() == Some(&token) || node.children.last() == Some(&token))
}

fn group_generic(
    tree: &mut Tree,
    tlist: NodeId,
    spec: &Spec<'_>,
    limits: &Limits,
    depth: i64,
) -> Res<()> {
    check_limits(tree, tlist, limits, depth)?;
    let mut offset: isize = 0;
    let mut pidx: Option<isize> = None;
    let mut prev: Option<NodeId> = None;
    let snapshot: Vec<NodeId> = tree.children(tlist).to_vec();
    for (idx, &token) in snapshot.iter().enumerate() {
        let tidx = idx as isize - offset;
        if tidx < 0 {
            continue;
        }
        let node = tree.node(token);
        if node.is_whitespace {
            continue;
        }
        if spec.recurse && node.is_group && !node.kind.is_subclass_of(spec.kind) {
            group_generic(tree, token, spec, limits, depth + 1)?;
        }
        if (spec.matcher)(tree, token) {
            let (nidx, next) = match next_tok(tree, tlist, Some(tidx))? {
                Some((i, n)) => (Some(i), Some(n)),
                None => (None, None),
            };
            if let Some(p) = prev {
                if (spec.valid_prev)(tree, Some(p))
                    && (spec.valid_next)(tree, next)
                    && !is_delimiter(tree, tlist, Some(p))
                    && !is_delimiter(tree, tlist, next)
                {
                    let (from, to) = (spec.post)(tree, tlist, pidx, tidx, nidx)?;
                    let first = child_at(tree, tlist, from)?;
                    let extend = spec.extend && tree.node(first).kind.is_subclass_of(spec.kind);
                    let grp = tree.group_tokens(tlist, spec.kind, from, to, true, extend)?;
                    offset += to - from;
                    pidx = Some(from);
                    prev = Some(grp);
                    continue;
                }
            }
        }
        pidx = Some(tidx);
        prev = Some(token);
    }
    Ok(())
}

fn some_idx(i: Option<isize>) -> Res<isize> {
    i.ok_or_else(|| {
        GroupingError::Sql(SqlError::Value(
            "unsupported operand type(s): 'NoneType'".to_string(),
        ))
    })
}

fn is_some(_: &Tree, t: Option<NodeId>) -> bool {
    t.is_some()
}

fn post_p_n(
    _: &mut Tree,
    _: NodeId,
    p: Option<isize>,
    _: isize,
    n: Option<isize>,
) -> Res<(isize, isize)> {
    Ok((some_idx(p)?, some_idx(n)?))
}

fn group_typecasts(tree: &mut Tree, tlist: NodeId, limits: &Limits) -> Res<()> {
    let spec = Spec {
        kind: NodeKind::Identifier,
        extend: true,
        recurse: true,
        matcher: &|tr, id| tr.token_match(id, t::PUNCTUATION, Some(&["::"])),
        valid_prev: &is_some,
        valid_next: &is_some,
        post: &post_p_n,
    };
    group_generic(tree, tlist, &spec, limits, 0)
}

fn typed_literal_close(tree: &Tree, id: NodeId) -> bool {
    tree.token_match(id, t::STRING_SINGLE, None)
}

fn group_tzcasts(tree: &mut Tree, tlist: NodeId, limits: &Limits) -> Res<()> {
    let spec = Spec {
        kind: NodeKind::Identifier,
        extend: true,
        recurse: true,
        matcher: &|tr, id| tr.node(id).ttype == Some(t::KEYWORD_TZCAST),
        valid_prev: &is_some,
        valid_next: &|tr, id| {
            id.is_some_and(|id| {
                tr.node(id).is_whitespace || kw(tr, id, &["AS"]) || typed_literal_close(tr, id)
            })
        },
        post: &post_p_n,
    };
    group_generic(tree, tlist, &spec, limits, 0)
}

fn group_typed_literal(tree: &mut Tree, tlist: NodeId, limits: &Limits) -> Res<()> {
    let post = |_: &mut Tree, _: NodeId, _: Option<isize>, tidx: isize, n: Option<isize>| {
        Ok((tidx, some_idx(n)?))
    };
    let first = Spec {
        kind: NodeKind::TypedLiteral,
        extend: false,
        recurse: true,
        matcher: &|tr, id| {
            tr.token_match(id, t::NAME_BUILTIN, None)
                || tr.token_match(id, t::KEYWORD, Some(&["TIMESTAMP"]))
        },
        valid_prev: &is_some,
        valid_next: &|tr, id| id.is_some_and(|id| typed_literal_close(tr, id)),
        post: &post,
    };
    group_generic(tree, tlist, &first, limits, 0)?;
    let second = Spec {
        kind: NodeKind::TypedLiteral,
        extend: true,
        recurse: true,
        matcher: &|tr, id| tr.node(id).kind.is_subclass_of(NodeKind::TypedLiteral),
        valid_prev: &is_some,
        valid_next: &|tr, id| {
            id.is_some_and(|id| {
                kw(
                    tr,
                    id,
                    &["DAY", "HOUR", "MINUTE", "MONTH", "SECOND", "YEAR"],
                )
            })
        },
        post: &post,
    };
    group_generic(tree, tlist, &second, limits, 0)
}

fn group_period(tree: &mut Tree, tlist: NodeId, limits: &Limits) -> Res<()> {
    let spec = Spec {
        kind: NodeKind::Identifier,
        extend: true,
        recurse: true,
        matcher: &|tr, id| {
            tr.token_match(id, t::PUNCTUATION, Some(&["."]))
                || tr.token_match(id, t::OPERATOR, Some(&["->"]))
                || tr.token_match(id, t::OPERATOR, Some(&["->>"]))
        },
        valid_prev: &|tr, id| {
            imt(
                tr,
                id,
                &[NodeKind::SquareBrackets, NodeKind::Identifier],
                &[],
                &[t::NAME, t::STRING_SYMBOL],
            )
        },
        valid_next: &|_, _| true,
        post: &|tr, tlist, p, tidx, n| {
            let next = match n {
                Some(n) => Some(child_at(tr, tlist, n)?),
                None => None,
            };
            let ok = imt(
                tr,
                next,
                &[NodeKind::SquareBrackets, NodeKind::Function],
                &[],
                &[t::NAME, t::STRING_SYMBOL, t::WILDCARD, t::STRING_SINGLE],
            );
            if ok {
                Ok((some_idx(p)?, some_idx(n)?))
            } else {
                Ok((some_idx(p)?, tidx))
            }
        },
    };
    group_generic(tree, tlist, &spec, limits, 0)
}

fn group_as(tree: &mut Tree, tlist: NodeId, limits: &Limits) -> Res<()> {
    let spec = Spec {
        kind: NodeKind::Identifier,
        extend: true,
        recurse: true,
        matcher: &|tr, id| tr.node(id).is_keyword && tr.node(id).normalized == "AS",
        valid_prev: &|tr, id| {
            id.is_some_and(|id| tr.node(id).normalized == "NULL" || !tr.node(id).is_keyword)
        },
        valid_next: &|tr, id| !imt(tr, id, &[], &[], &[t::DML, t::DDL, t::CTE]) && id.is_some(),
        post: &post_p_n,
    };
    group_generic(tree, tlist, &spec, limits, 0)
}

fn group_assignment(tree: &mut Tree, tlist: NodeId, limits: &Limits) -> Res<()> {
    let valid =
        |tr: &Tree, id: Option<NodeId>| id.is_some_and(|id| tr.node(id).ttype != Some(t::KEYWORD));
    let spec = Spec {
        kind: NodeKind::Assignment,
        extend: true,
        recurse: true,
        matcher: &|tr, id| tr.token_match(id, t::ASSIGNMENT, Some(&[":="])),
        valid_prev: &valid,
        valid_next: &valid,
        post: &|tr, tlist, p, _, n| {
            let nidx = some_idx(n)?;
            let semi = next_by(tr, tlist, nidx, &|tr2, c| {
                tr2.token_match(c, t::PUNCTUATION, Some(&[";"]))
            })?;
            // `snidx or nidx`: an index of 0 can't occur after `nidx`.
            let end = semi.map_or(nidx, |(i, _)| i);
            Ok((some_idx(p)?, end))
        },
    };
    group_generic(tree, tlist, &spec, limits, 0)
}

fn group_comparison(tree: &mut Tree, tlist: NodeId, limits: &Limits) -> Res<()> {
    let classes = [
        NodeKind::Parenthesis,
        NodeKind::Function,
        NodeKind::Identifier,
        NodeKind::Operation,
        NodeKind::TypedLiteral,
    ];
    let ttypes: Vec<TokenType> = [&T_NUMERICAL[..], &T_STRING[..], &T_NAME[..]].concat();
    let valid = |tr: &Tree, id: Option<NodeId>| {
        imt(tr, id, &classes, &[], &ttypes)
            || id.is_some_and(|id| tr.node(id).is_keyword && tr.node(id).normalized == "NULL")
    };
    let spec = Spec {
        kind: NodeKind::Comparison,
        extend: false,
        recurse: true,
        matcher: &|tr, id| tr.node(id).ttype == Some(t::COMPARISON),
        valid_prev: &valid,
        valid_next: &valid,
        post: &post_p_n,
    };
    group_generic(tree, tlist, &spec, limits, 0)
}

fn group_arrays(tree: &mut Tree, tlist: NodeId, limits: &Limits) -> Res<()> {
    let spec = Spec {
        kind: NodeKind::Identifier,
        extend: true,
        recurse: false,
        matcher: &|tr, id| tr.node(id).kind.is_subclass_of(NodeKind::SquareBrackets),
        valid_prev: &|tr, id| {
            imt(
                tr,
                id,
                &[
                    NodeKind::SquareBrackets,
                    NodeKind::Identifier,
                    NodeKind::Function,
                ],
                &[],
                &[t::NAME, t::STRING_SYMBOL],
            )
        },
        valid_next: &|_, _| true,
        post: &|_, _, p, tidx, _| Ok((some_idx(p)?, tidx)),
    };
    group_generic(tree, tlist, &spec, limits, 0)
}

fn group_operator(tree: &mut Tree, tlist: NodeId, limits: &Limits) -> Res<()> {
    let ttypes: Vec<TokenType> = [&T_NUMERICAL[..], &T_STRING[..], &T_NAME[..]].concat();
    let classes = [
        NodeKind::SquareBrackets,
        NodeKind::Parenthesis,
        NodeKind::Function,
        NodeKind::Identifier,
        NodeKind::Operation,
        NodeKind::TypedLiteral,
    ];
    let valid = |tr: &Tree, id: Option<NodeId>| {
        imt(tr, id, &classes, &[], &ttypes)
            || id.is_some_and(|id| {
                kw(
                    tr,
                    id,
                    &["CURRENT_DATE", "CURRENT_TIME", "CURRENT_TIMESTAMP"],
                )
            })
    };
    let spec = Spec {
        kind: NodeKind::Operation,
        extend: false,
        recurse: true,
        matcher: &|tr, id| imt(tr, Some(id), &[], &[], &[t::OPERATOR, t::WILDCARD]),
        valid_prev: &valid,
        valid_next: &valid,
        post: &|tr, tlist, p, tidx, n| {
            let target = child_at(tr, tlist, tidx)?;
            tr.node_mut(target).ttype = Some(t::OPERATOR);
            Ok((some_idx(p)?, some_idx(n)?))
        },
    };
    group_generic(tree, tlist, &spec, limits, 0)
}

fn group_identifier_list(tree: &mut Tree, tlist: NodeId, limits: &Limits) -> Res<()> {
    let classes = [
        NodeKind::Function,
        NodeKind::Case,
        NodeKind::Identifier,
        NodeKind::Comparison,
        NodeKind::IdentifierList,
        NodeKind::Operation,
    ];
    let ttypes: Vec<TokenType> = [
        &T_NUMERICAL[..],
        &T_STRING[..],
        &T_NAME[..],
        &[t::KEYWORD, t::COMMENT, t::WILDCARD][..],
    ]
    .concat();
    let m: [MatchPair<'_>; 1] = [(t::KEYWORD, Some(&["null", "role"]))];
    let valid = |tr: &Tree, id: Option<NodeId>| imt(tr, id, &classes, &m, &ttypes);
    let spec = Spec {
        kind: NodeKind::IdentifierList,
        extend: true,
        recurse: true,
        matcher: &|tr, id| tr.token_match(id, t::PUNCTUATION, Some(&[","])),
        valid_prev: &valid,
        valid_next: &valid,
        post: &post_p_n,
    };
    group_generic(tree, tlist, &spec, limits, 0)
}

// ---------------------------------------------------------------------------------------
// @recurse passes

fn group_identifier(tree: &mut Tree, tlist: NodeId) -> Res<()> {
    let pred = |tr: &Tree, c: NodeId| exact(tr.node(c).ttype, &[t::STRING_SYMBOL, t::NAME]);
    let mut cur = next_by(tree, tlist, -1, &pred)?;
    while let Some((tidx, _)) = cur {
        tree.group_tokens(tlist, NodeKind::Identifier, tidx, tidx, true, false)?;
        cur = next_by(tree, tlist, tidx, &pred)?;
    }
    Ok(())
}

fn group_over(tree: &mut Tree, tlist: NodeId) -> Res<()> {
    let pred = |tr: &Tree, c: NodeId| kw(tr, c, &["OVER"]);
    let mut cur = next_by(tree, tlist, -1, &pred)?;
    while let Some((tidx, _)) = cur {
        let next = next_tok(tree, tlist, Some(tidx))?;
        if let Some((nidx, n)) = next {
            if imt_in(tree, Some(n), &[NodeKind::Parenthesis], t::NAME) {
                tree.group_tokens(tlist, NodeKind::Over, tidx, nidx, true, false)?;
            }
        }
        cur = next_by(tree, tlist, tidx, &pred)?;
    }
    Ok(())
}

fn group_comments(tree: &mut Tree, tlist: NodeId) -> Res<()> {
    let pred = |tr: &Tree, c: NodeId| within(t::COMMENT, tr.node(c).ttype);
    let mut cur = next_by(tree, tlist, -1, &pred)?;
    while let Some((tidx, _)) = cur {
        let end = tree.find_token(tlist, tidx, None, false, |tr, c| {
            !(within(t::COMMENT, tr.node(c).ttype) || tr.node(c).is_newline)
        })?;
        let Some((eidx, _)) = end else { break };
        let prev = prev_back(tree, tlist, eidx)?;
        tree.group_tokens(tlist, NodeKind::Comment, tidx, some_idx(prev)?, true, false)?;
        cur = next_by(tree, tlist, tidx, &pred)?;
    }
    Ok(())
}

/// `tlist.token_prev(eidx, skip_ws=False)`: index of the token before `eidx`.
fn prev_back(tree: &Tree, tlist: NodeId, eidx: isize) -> Res<Option<isize>> {
    Ok(tree
        .token_next(tlist, Some(eidx), false, false, true)?
        .map(|(i, _)| i))
}

fn group_where(tree: &mut Tree, tlist: NodeId) -> Res<()> {
    let open = |tr: &Tree, c: NodeId| kw(tr, c, &["WHERE"]);
    let close = |tr: &Tree, c: NodeId| {
        kw(
            tr,
            c,
            &[
                "ORDER BY",
                "GROUP BY",
                "LIMIT",
                "UNION",
                "UNION ALL",
                "EXCEPT",
                "INTERSECT",
                "HAVING",
                "RETURNING",
                "INTO",
            ],
        )
    };
    let mut cur = next_by(tree, tlist, -1, &open)?;
    while let Some((tidx, _)) = cur {
        let end = next_by(tree, tlist, tidx, &close)?;
        let end_tok = match end {
            None => {
                let g = tree.groupable_tokens(tlist);
                *g.last().ok_or_else(|| {
                    GroupingError::Sql(SqlError::Index("list index out of range".to_string()))
                })?
            }
            Some((eidx, _)) => child_at(tree, tlist, eidx - 1)?,
        };
        let eidx = tree
            .token_index(tlist, end_tok, 0)
            .ok_or_else(|| GroupingError::Sql(SqlError::Value("not in list".to_string())))?;
        tree.group_tokens(tlist, NodeKind::Where, tidx, eidx, true, false)?;
        cur = next_by(tree, tlist, tidx, &open)?;
    }
    Ok(())
}

fn group_aliased(tree: &mut Tree, tlist: NodeId) -> Res<()> {
    let classes = [
        NodeKind::Parenthesis,
        NodeKind::Function,
        NodeKind::Case,
        NodeKind::Identifier,
        NodeKind::Operation,
        NodeKind::Comparison,
    ];
    let pred = |tr: &Tree, c: NodeId| imt_in(tr, Some(c), &classes, t::NUMBER);
    let mut cur = next_by(tree, tlist, -1, &pred)?;
    while let Some((tidx, _)) = cur {
        if let Some((nidx, n)) = next_tok(tree, tlist, Some(tidx))? {
            if tree.node(n).kind.is_subclass_of(NodeKind::Identifier) {
                let first = child_at(tree, tlist, tidx)?;
                let extend = tree.node(first).kind.is_subclass_of(NodeKind::Identifier);
                tree.group_tokens(tlist, NodeKind::Identifier, tidx, nidx, true, extend)?;
            }
        }
        cur = next_by(tree, tlist, tidx, &pred)?;
    }
    Ok(())
}

fn group_functions(tree: &mut Tree, tlist: NodeId) -> Res<()> {
    let (mut has_create, mut has_table, mut has_as) = (false, false, false);
    for &c in tree.children(tlist) {
        let up = tree.node(c).value.to_uppercase();
        has_create |= up == "CREATE";
        has_table |= up == "TABLE";
        has_as |= up == "AS";
    }
    if has_create && has_table && !has_as {
        return Ok(());
    }
    let pred = |tr: &Tree, c: NodeId| within(t::NAME, tr.node(c).ttype);
    let mut cur = next_by(tree, tlist, -1, &pred)?;
    while let Some((tidx, _)) = cur {
        if let Some((nidx, n)) = next_tok(tree, tlist, Some(tidx))? {
            if tree.node(n).kind.is_subclass_of(NodeKind::Parenthesis) {
                let over = next_tok(tree, tlist, Some(nidx))?;
                let eidx = match over {
                    Some((oidx, o)) if tree.node(o).kind.is_subclass_of(NodeKind::Over) => oidx,
                    _ => nidx,
                };
                tree.group_tokens(tlist, NodeKind::Function, tidx, eidx, true, false)?;
            }
        }
        cur = next_by(tree, tlist, tidx, &pred)?;
    }
    Ok(())
}

fn group_order(tree: &mut Tree, tlist: NodeId) -> Res<()> {
    let pred = |tr: &Tree, c: NodeId| within(t::KEYWORD_ORDER, tr.node(c).ttype);
    let mut cur = next_by(tree, tlist, -1, &pred)?;
    while let Some((mut tidx, _)) = cur {
        if let Some((pidx, p)) = prev_tok(tree, tlist, tidx)? {
            if imt_in(tree, Some(p), &[NodeKind::Identifier], t::NUMBER) {
                tree.group_tokens(tlist, NodeKind::Identifier, pidx, tidx, true, false)?;
                tidx = pidx;
            }
        }
        cur = next_by(tree, tlist, tidx, &pred)?;
    }
    Ok(())
}

fn align_comments(tree: &mut Tree, tlist: NodeId) -> Res<()> {
    let pred = |tr: &Tree, c: NodeId| tr.node(c).kind.is_subclass_of(NodeKind::Comment);
    let mut cur = next_by(tree, tlist, -1, &pred)?;
    while let Some((mut tidx, _)) = cur {
        if let Some((pidx, p)) = prev_tok(tree, tlist, tidx)? {
            if tree.node(p).kind.is_group() {
                tree.group_tokens(tlist, NodeKind::TokenList, pidx, tidx, true, true)?;
                tidx = pidx;
            }
        }
        cur = next_by(tree, tlist, tidx, &pred)?;
    }
    Ok(())
}

fn group_values(tree: &mut Tree, tlist: NodeId) -> Res<()> {
    let pred = |tr: &Tree, c: NodeId| kw(tr, c, &["VALUES"]);
    let mut cur = next_by(tree, tlist, -1, &pred)?;
    let start_idx = cur.map(|(i, _)| i);
    let mut end_idx: isize = -1;
    while let Some((tidx, token)) = cur {
        if tree.node(token).kind.is_subclass_of(NodeKind::Parenthesis) {
            end_idx = tidx;
        }
        cur = next_tok(tree, tlist, Some(tidx))?;
    }
    if end_idx != -1 {
        let start = some_idx(start_idx)?;
        let first = child_at(tree, tlist, start)?;
        let extend = tree.node(first).kind.is_subclass_of(NodeKind::Values);
        tree.group_tokens(tlist, NodeKind::Values, start, end_idx, true, extend)?;
    }
    Ok(())
}
