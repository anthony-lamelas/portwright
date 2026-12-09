import sys, os
sys.path.insert(0, os.path.dirname(__file__))
from hypothesis import given, settings, strategies as st, HealthCheck
from hypothesis.stateful import RuleBasedStateMachine, rule, initialize, precondition
from portwright.compare import same, get, PythonExpression
from portwright.compare.strategies import text
from sqlgen import *

SETTINGS = settings(deadline=None, suppress_health_check=list(HealthCheck))

GROUP_CLASSES = ["Statement", "Identifier", "IdentifierList", "TypedLiteral", "Parenthesis", "SquareBrackets", "Assignment",
                 "If", "For", "Comparison", "Comment", "Where", "Over", "Having", "Case", "Function", "Begin", "Operation",
                 "Values", "Command", "TokenList"]
TT = ["Keyword", "Name", "Punctuation", "Whitespace", "Keyword.DML", "Comment", "Comment.Single", "Literal.String.Single",
      "Operator", "Operator.Comparison", "Literal.Number.Integer", "Wildcard", "Name.Placeholder", "Keyword.Order",
      "Literal.String.Symbol", "Keyword.TZCast", "Assignment", "Token", "Text"]
FUNCS = ["lambda t: t.is_whitespace", "lambda t: t.is_group", "lambda t: t.ttype is None", "lambda t: False",
         "lambda t: True", "lambda t: t.is_keyword", "lambda t: str(t) == ','", "lambda t: 1/0", "lambda t: t.value[0] == '('"]
MATCH = [None, (PythonExpression(IMP + ".tokens.Keyword"), "select"), (PythonExpression(IMP + ".tokens.Punctuation"), "."),
         (PythonExpression(IMP + ".tokens.Keyword"), ("FROM", "WHERE")), (PythonExpression(IMP + ".tokens.Punctuation"), ","),
         [(PythonExpression(IMP + ".tokens.Keyword"), "AS"), (PythonExpression(IMP + ".tokens.Punctuation"), "(")],
         (PythonExpression(IMP + ".tokens.Operator.Comparison"), "="), (PythonExpression(IMP + ".tokens.Keyword"), "END")]

idx = st.one_of(st.integers(-2, 8), st.integers(0, 3), st.just(None), st.just(-1), st.sampled_from(["x", 1.5, True]))
tts = st.one_of(st.none(), st.sampled_from(TT).map(ttype), st.lists(st.sampled_from(TT).map(ttype), max_size=2),
                st.lists(st.sampled_from(TT).map(ttype), max_size=2).map(tuple))
clss = st.one_of(st.none(), st.sampled_from(GROUP_CLASSES).map(cls), st.lists(st.sampled_from(GROUP_CLASSES).map(cls), max_size=2).map(tuple),
                 st.lists(st.sampled_from(GROUP_CLASSES).map(cls), max_size=2))
funcs = st.one_of(st.sampled_from(FUNCS).map(PythonExpression), st.lists(st.sampled_from(FUNCS).map(PythonExpression), max_size=3),
                  st.lists(st.sampled_from(FUNCS).map(PythonExpression), max_size=2).map(tuple), st.just(None))
match_args = st.sampled_from(MATCH)
bool_ = st.sampled_from([True, False, True, False, None, 0, 1])


def children(pair):
    r = pair.get("tokens")
    if not isinstance(r, dict) or r.get("t") != "list":
        return []
    return [(i, c.get("class") if isinstance(c, dict) else None) for i, c in enumerate(r["v"])]


def child(pair, i):
    return m("sql.TokenList.__getitem__", pair, i)


def battery(p, name, d):
    """Call every query method on one node. `d` supplies argument choices."""
    i0, i1, b0, b1, off = d["i0"], d["i1"], d["b0"], d["b1"], d["off"]
    m("sql.Token.flatten", p)
    m("sql.Token.__str__", p)
    m("sql.Token.match", p, d["tt"], d["m"], d["regex"]) if False else None
    for a in ("ttype", "value", "normalized", "is_group", "is_keyword", "is_whitespace", "is_newline", "parent"):
        p.get(a)
    m("sql.Token.match", p, d["tt0"], d["vals"], d["regex"])
    m("sql.Token.match", p, d["tt0"], d["vals"])
    m("sql.Token.match", p, d["tt0"], None)
    m("sql.Token.within", p, d["cls"])
    m("sql.Token.is_child_of", p, d["other"])
    m("sql.Token.has_ancestor", p, d["other"])
    if name == "Token" and not d["parent_ok"]:
        return
    # TokenList API (raises AttributeError on plain tokens: equal on both sides)
    m("sql.TokenList.flatten", p)
    m("sql.TokenList.get_sublists", p)
    m("sql.TokenList.get_token_at_offset", p, off)
    m("sql.TokenList.token_first", p, b0, b1)
    m("sql.TokenList.token_first", p)
    m("sql.TokenList.token_next_by", p, d["cls"], d["m"], d["tt"], i0, i1)
    m("sql.TokenList.token_next_by", p, i=d["cls"])
    m("sql.TokenList.token_next_by", p, m=d["m"])
    m("sql.TokenList.token_next_by", p, t=d["tt"], idx=i0)
    m("sql.TokenList.token_not_matching", p, d["funcs"], i0)
    m("sql.TokenList.token_matching", p, d["funcs"], i0)
    m("sql.TokenList.token_prev", p, i0, b0, b1)
    m("sql.TokenList.token_prev", p, i0)
    m("sql.TokenList.token_next", p, i0, b0, b1)
    m("sql.TokenList.token_next", p, i0)
    m("sql.TokenList.has_alias", p)
    m("sql.TokenList.get_alias", p)
    m("sql.TokenList.get_name", p)
    m("sql.TokenList.get_real_name", p)
    m("sql.TokenList.get_parent_name", p)
    probe = d["parent_ok"]  # occasionally call class-specific methods on the wrong class too
    if name in ("Function", "Identifier") or probe:
        m("sql.NameAliasMixin.get_alias", p)
        m("sql.NameAliasMixin.get_real_name", p)
    if name == "Statement" or probe:
        m("sql.Statement.get_type", p)
    if name == "Identifier" or probe:
        m("sql.Identifier.is_wildcard", p)
        m("sql.Identifier.get_typecast", p)
        m("sql.Identifier.get_ordering", p)
        m("sql.Identifier.get_array_indices", p)
    if name == "IdentifierList" or probe:
        m("sql.IdentifierList.get_identifiers", p)
    if name == "Comment" or probe:
        m("sql.Comment.is_multiline", p)
    if name == "Case" or probe:
        m("sql.Case.get_cases", p)
        m("sql.Case.get_cases", p, b0)
    if name == "Function":
        m("sql.Function.get_parameters", p)
        m("sql.Function.get_window", p)
    if name == "Comparison":
        p.get("left")
        p.get("right")
    if name == "Comparison" or probe:
        m("sql.Comparison.left.fget", p)
        m("sql.Comparison.right.fget", p)


@st.composite
def draw_params(draw):
    return {"i0": draw(idx), "i1": draw(idx), "b0": draw(bool_), "b1": draw(bool_), "off": draw(st.integers(-2, 60)),
            "tt": draw(tts), "tt0": draw(st.one_of(st.sampled_from(TT).map(ttype), st.none())), "m": draw(match_args),
            "vals": draw(st.one_of(st.none(), st.sampled_from(["select", "FROM", "x", ".", ","]), st.lists(st.sampled_from(["select", "from", "x", "(", "SELECT", "as"]), max_size=3),
                                   st.sampled_from(["^sel", "ele", "[a-z]+", "(", "\\.", ""]), st.lists(st.sampled_from(["^s", "(", "k$"]), max_size=2))),
            "regex": draw(bool_), "cls": draw(clss), "funcs": draw(funcs), "other": draw(st.sampled_from([None, "x", 1])),
            "parent_ok": draw(st.sampled_from([False] * 7 + [True]))}


@SETTINGS
@given(small_sql, draw_params(), st.randoms(use_true_random=False))
def test_walk_tree(sql, d, rnd):
    root = grouped_stmt(sql)
    if root is None:
        return
    queue = [(root, "Statement")]
    seen = 0
    while queue and seen < 24:
        p, name = queue.pop(0)
        seen += 1
        battery(p, name, d)
        if name != "Token":
            kids = children(p)
            if not kids:
                continue
            m("sql.TokenList.token_index", p, child(p, rnd.randrange(len(kids))), 0)
            m("sql.TokenList.token_index", p, child(p, rnd.randrange(len(kids))))
            m("sql.TokenList.token_index", p, child(p, 0), None)
            m("sql.TokenList.token_index", p, None)
            for i, cn in kids:
                c = child(p, i)
                if c is not None:
                    m("sql.Token.is_child_of", c, p)
                    m("sql.Token.has_ancestor", c, p)
                    m("sql.Token.has_ancestor", c, root)
                    m("sql.Token.within", c, cls("Identifier"))
                    m("sql.Token.within", c, cls("Function"))
                    m("sql.Token.within", c, cls("Statement"))
                    if len(queue) < 30 and (cn != "Token" or len(queue) < 12):
                        queue.append((c, cn))
    m("sql.TokenList.__getitem__", root, 99)
    m("sql.TokenList.__getitem__", root, -1)
    m("sql.TokenList.__iter__", root)
    root.call("_pprint_tree", 1)
    root.call("_pprint_tree", None, 0)


@SETTINGS
@given(small_sql, st.lists(st.integers(0, 5), max_size=3), draw_params())
def test_unbound_paths(sql, path, d):
    """Direct unbound calls on expression-built nodes."""
    n = stmt_expr(sql, path)
    for pth in ("sql.TokenList.flatten", "sql.Token.flatten", "sql.TokenList.get_sublists", "sql.TokenList.has_alias",
                "sql.TokenList.get_alias", "sql.TokenList.get_name", "sql.TokenList.get_real_name", "sql.TokenList.get_parent_name",
                "sql.TokenList.token_first",
                "sql.Token.__str__"):
        same(pth, n)
    same("sql.TokenList.get_token_at_offset", n, d["off"])
    same("sql.Token.match", n, d["tt0"], d["vals"], d["regex"])
    same("sql.Token.within", n, d["cls"])
    same("sql.Token.is_child_of", n, d["other"])
    same("sql.Token.has_ancestor", n, d["other"])
    same("sql.TokenList.token_next", n, d["i0"], d["b0"], d["b1"])
    same("sql.TokenList.token_prev", n, d["i0"], d["b0"], d["b1"])
    same("sql.TokenList.token_next_by", n, d["cls"], d["m"], d["tt"], d["i0"], d["i1"])
    same("sql.TokenList.token_matching", n, d["funcs"], d["i0"])
    same("sql.TokenList.token_not_matching", n, d["funcs"], d["i0"])
    same("sql.TokenList.token_index", n, None)
    same("sql.Statement.get_type", stmt_expr(sql))
    same("sql.Case.get_cases", n, True)


@SETTINGS
@given(st.sampled_from(TT), text(max_size=6), st.one_of(text(max_size=6), st.integers(), st.none(), st.just(b"x"), st.lists(st.integers(), max_size=2)),
       draw_params())
def test_token_ctor(tt, value, v2, d):
    for v in (value, v2):
        t = inst("sql.Token", ttype(tt), v)
        if t is None:
            continue
        for a in ("ttype", "value", "normalized", "is_group", "is_keyword", "is_whitespace", "is_newline", "parent"):
            t.get(a)
        m("sql.Token.__str__", t)
        m("sql.Token.flatten", t)
        m("sql.Token.match", t, d["tt0"], d["vals"], d["regex"])
        m("sql.Token.match", t, ttype(tt), d["vals"], d["regex"])
        m("sql.Token.match", t, ttype(tt), value, False)
        m("sql.Token.match", t, ttype(tt), [value], True)
        m("sql.Token.within", t, d["cls"])
        m("sql.Token.is_child_of", t, t)
        m("sql.Token.is_child_of", t, None)
        m("sql.Token.has_ancestor", t, t)
        m("sql.Token.has_ancestor", t, None)
    same("sql.Token", ttype(tt))
    same("sql.Token")


@SETTINGS
@given(small_sql, st.sampled_from(GROUP_CLASSES), st.lists(st.integers(0, 4), max_size=2), draw_params(), st.booleans())
def test_group_class_ctors(sql, name, path, d, raw):
    toks = raw_tokens_expr(sql) if raw else tokens_expr(sql, path)
    g = inst("sql." + name, toks)
    if g is None:
        return
    battery(g, name, d)
    m("sql.TokenList._pprint_tree", g)
    g.call("__str__")
    for sub in ("Statement", "Identifier", "Where", "Function", "Case"):
        inst("sql." + sub)
    kids = children(g)
    if kids:
        c = child(g, 0)
        m("sql.TokenList.token_index", g, c)
        battery(c, kids[0][1], d) if c is not None else None
    for sub in ("NameAliasMixin",):
        inst("sql." + sub)
    same("sql.TokenList", None)
    same("sql.TokenList", [])
    same("sql.TokenList", 5)


# ------------------------------------------------------------------------ mutation

@st.composite
def mutations(draw):
    ops = []
    for _ in range(draw(st.integers(1, 4))):
        k = draw(st.sampled_from(["before", "after", "group", "after_tok", "before_tok"]))
        ops.append((k, draw(st.integers(-2, 6)), draw(st.integers(-2, 6)), draw(st.sampled_from(GROUP_CLASSES[1:])),
                    draw(st.booleans()), draw(st.booleans()), draw(st.sampled_from(["Keyword", "Whitespace", "Name", "Punctuation"])),
                    draw(st.text(alphabet="x ;,", max_size=3)), draw(st.integers(0, 3))))
    return ops


def dump(p):
    if p is None:
        return
    p.call("__str__")
    p.call("_pprint_tree")
    p.get("tokens")


@SETTINGS
@given(small_sql, mutations(), st.booleans())
def test_mutations(sql, ops, raw):
    root = raw_stmt(sql) if raw else grouped_stmt(sql)
    if root is None:
        return
    for k, a, b, cn, f1, f2, tt, val, depth in ops:
        target = root
        for _ in range(depth % 3):
            kids = [i for i, c in children(target) if c not in (None, "Token")]
            if not kids:
                break
            nxt = child(target, kids[(a + b) % len(kids)])
            if nxt is None:
                break
            target = nxt
        if k == "before":
            m("sql.TokenList.insert_before", target, a, tok(tt, val))
        elif k == "after":
            m("sql.TokenList.insert_after", target, a, tok(tt, val), f1)
            m("sql.TokenList.insert_after", target, b, tok(tt, val))
        elif k == "before_tok":
            c = child(target, a)
            m("sql.TokenList.insert_before", target, c, tok(tt, val))
        elif k == "after_tok":
            c = child(target, a)
            m("sql.TokenList.insert_after", target, c, tok(tt, val), f1)
        else:
            m("sql.TokenList.group_tokens", target, cls(cn), a, b, f1, f2)
            m("sql.TokenList.group_tokens", target, cls(cn), a, b)
        dump(target)
        dump(root)


# ------------------------------------------------------------------------ grouping

GROUP_FUNCS = ["align_comments", "group_aliased", "group_arrays", "group_as", "group_assignment", "group_begin", "group_brackets",
               "group_case", "group_comments", "group_comparison", "group_for", "group_functions", "group_identifier",
               "group_identifier_list", "group_if", "group_operator", "group_order", "group_over", "group_parenthesis",
               "group_period", "group_typecasts", "group_typed_literal", "group_tzcasts", "group_values", "group_where"]
# the order group() applies them in
DEFAULT_ORDER = ["group_comments", "group_brackets", "group_parenthesis", "group_case", "group_if", "group_for", "group_begin",
                 "group_functions", "group_where", "group_period", "group_arrays", "group_identifier", "group_order",
                 "group_typecasts", "group_tzcasts", "group_typed_literal", "group_operator", "group_comparison", "group_as",
                 "group_aliased", "group_assignment", "align_comments", "group_identifier_list", "group_values"]


@SETTINGS
@given(sql_text)
def test_group_full(sql):
    s = raw_stmt(sql)
    if s is None:
        return
    m("engine.grouping.group", s)
    dump(s)
    m("engine.grouping.group", s)  # grouping twice
    dump(s)
    same("engine.grouping.group", None)
    same("engine.grouping.group", 5)


@SETTINGS
@given(small_sql, st.lists(st.sampled_from(GROUP_FUNCS), min_size=1, max_size=8), st.booleans())
def test_group_functions_random_order(sql, order, raw):
    s = raw_stmt(sql) if raw else grouped_stmt(sql)
    if s is None:
        return
    for fn in order:
        m("engine.grouping." + fn, s)
        dump(s)


@SETTINGS
@given(small_sql, st.sampled_from(GROUP_FUNCS), st.integers(0, 3))
def test_group_functions_default_prefix(sql, fn, n):
    """Run the real pipeline's order up to a point, then one function (alone and again)."""
    s = raw_stmt(sql)
    if s is None:
        return
    pre = DEFAULT_ORDER[:DEFAULT_ORDER.index(fn) if fn in DEFAULT_ORDER else 0]
    for f in pre:
        m("engine.grouping." + f, s)
    m("engine.grouping." + fn, s)
    dump(s)
    m("engine.grouping." + fn, s)
    dump(s)
    kids = [i for i, c in children(s) if c not in (None, "Token")]
    if kids:
        sub = child(s, kids[n % len(kids)])
        m("engine.grouping." + fn, sub)
        dump(s)


@SETTINGS
@given(small_sql, st.sampled_from(GROUP_FUNCS))
def test_group_function_bad_args(sql, fn):
    same("engine.grouping." + fn, None)
    same("engine.grouping." + fn, [])
    same("engine.grouping." + fn, sql)
    same("engine.grouping." + fn, stmt_expr(sql))
    get("engine.grouping")
    get("engine")


# ------------------------------------------------------------------------ filters

FILTERS = ["StripCommentsFilter", "StripWhitespaceFilter", "SpacesAroundOperatorsFilter", "StripTrailingSemicolonFilter",
           "ReindentFilter", "AlignedIndentFilter", "OutputPythonFilter", "OutputPHPFilter", "RightMarginFilter"]
LOCATION = {"StripCommentsFilter": "others", "StripWhitespaceFilter": "others", "SpacesAroundOperatorsFilter": "others",
            "StripTrailingSemicolonFilter": "others", "ReindentFilter": "reindent", "AlignedIndentFilter": "aligned_indent",
            "OutputPythonFilter": "output", "OutputPHPFilter": "output", "RightMarginFilter": "right_margin"}


@st.composite
def filter_spec(draw):
    name = draw(st.sampled_from(FILTERS))
    kw = {}
    if name == "ReindentFilter":
        kw = draw(st.fixed_dictionaries({}, optional={
            "width": st.one_of(st.integers(0, 6), st.just(1), st.just(8)), "char": st.sampled_from([" ", "\t", "ab", ""]),
            "wrap_after": st.integers(0, 30), "n": st.sampled_from(["\n", "\r\n", " ", ""]), "comma_first": st.booleans(),
            "indent_after_first": st.booleans(), "indent_columns": st.booleans(), "compact": st.booleans()}))
    elif name == "AlignedIndentFilter":
        kw = draw(st.fixed_dictionaries({}, optional={"char": st.sampled_from([" ", "\t", ".", ""]), "n": st.sampled_from(["\n", "\r\n", " "])}))
    elif name in ("OutputPythonFilter", "OutputPHPFilter"):
        kw = draw(st.fixed_dictionaries({}, optional={"varname": st.sampled_from(["sql", "q", "", "$x", "é"])}))
    elif name == "RightMarginFilter":
        kw = draw(st.fixed_dictionaries({}, optional={"width": st.integers(0, 100)}))
    return name, draw(st.booleans()), kw


@SETTINGS
@given(small_sql, st.lists(filter_spec(), min_size=1, max_size=4), st.booleans())
def test_filters_chain(sql, specs, raw):
    s = raw_stmt(sql) if raw else grouped_stmt(sql)
    if s is None:
        return
    for name, short, kw in specs:
        path = f"filters.{name}" if short else f"filters.{LOCATION[name]}.{name}"
        f = inst(path, **kw)
        if f is None:
            continue
        m(f"filters.{LOCATION[name]}.{name}.process", f, s)
        m(path + ".process", f, s)
        dump(s)
        for a in ("offset", "indent", "n", "char", "width", "count", "varname", "line"):
            pass
    # ctor with positional args
    inst("filters.ReindentFilter", 4, "\t", 3, "\n", True, True, True, True)
    inst("filters.AlignedIndentFilter", " ", "\n")
    inst("filters.OutputPythonFilter", "v")
    inst("filters.RightMarginFilter", 10)


@SETTINGS
@given(small_sql, st.booleans())
def test_filters_single_defaults(sql, raw):
    for name in FILTERS:
        for short in (True, False):
            s = raw_stmt(sql) if raw else grouped_stmt(sql)
            if s is None:
                return
            path = f"filters.{name}" if short else f"filters.{LOCATION[name]}.{name}"
            f = inst(path)
            m(path + ".process", f, s)
            dump(s)
    same("filters.output.OutputFilter.process", inst("filters.output.OutputFilter"), grouped_stmt(sql))
    inst("filters.output.OutputFilter", "x")
    m("filters.output.OutputFilter.process", inst("filters.output.OutputFilter", "x"), grouped_stmt(sql))
    m("filters.output.OutputFilter.process", inst("filters.output.OutputFilter"), None)
    f = inst("filters.StripWhitespaceFilter")
    m("filters.others.StripWhitespaceFilter.process", f, grouped_stmt(sql), 1)
    m("filters.others.StripWhitespaceFilter.process", f, grouped_stmt(sql), 5)
    for nm in ("StripWhitespaceFilter", "StripCommentsFilter", "SpacesAroundOperatorsFilter", "ReindentFilter", "AlignedIndentFilter",
               "OutputPythonFilter", "StripTrailingSemicolonFilter", "RightMarginFilter"):
        m(f"filters.{LOCATION[nm]}.{nm}.process", inst("filters." + nm), None)
        m(f"filters.{LOCATION[nm]}.{nm}.process", inst("filters." + nm), sql)


@SETTINGS
@given(small_sql, st.sampled_from(FILTERS[:5]), st.booleans())
def test_filters_twice_and_formatted(sql, name, raw):
    """Applying the same filter instance to several statements (instance state carries over)."""
    f = inst("filters." + name)
    for stmt_sql in (sql, sql + ";\n" + sql, "select 1"):
        s = raw_stmt(stmt_sql) if raw else grouped_stmt(stmt_sql)
        m(f"filters.{LOCATION[name]}.{name}.process", f, s)
        dump(s)
        for a in ("offset", "indent", "_curr_stmt", "_last_stmt", "_last_func"):
            if name == "ReindentFilter":
                f.get(a)


@SETTINGS
@given(st.integers(-3, 12), st.integers(0, 4), st.integers(-3, 4), st.sampled_from([" ", "\t", "-", ""]), st.integers(0, 3), st.booleans(),
       st.one_of(st.integers(-2, 5), st.sampled_from(["", "ab", "abcdef"]), st.none(), st.just(2.5)))
def test_indent_helpers(width, off, ind, char, aftfirst, comma, nlarg):
    f = inst("filters.ReindentFilter", width, char, 0, "\n", comma, bool(aftfirst))
    if f is not None:
        f.get("leading_ws")
        same("filters.reindent.ReindentFilter.leading_ws.fget", f)
        get("filters.reindent.ReindentFilter.leading_ws")
        same("filters.ReindentFilter.leading_ws.fget", f)
        m("filters.reindent.ReindentFilter.nl", f)
        m("filters.reindent.ReindentFilter.nl", f, nlarg)
        m("filters.ReindentFilter.nl", f, off)
        cm = inst("utils.offset", f, off)
        if cm:
            cm.call("__enter__")
            f.get("leading_ws")
            m("filters.reindent.ReindentFilter.nl", f, nlarg)
            cm.call("__exit__", None, None, None)
        cm = inst("utils.indent", f, ind)
        if cm:
            cm.call("__enter__")
            f.get("leading_ws")
            m("filters.reindent.ReindentFilter.nl", f, nlarg)
            cm.call("__exit__", None, None, None)
    a = inst("filters.AlignedIndentFilter", char)
    if a is not None:
        m("filters.aligned_indent.AlignedIndentFilter.nl", a)
        m("filters.aligned_indent.AlignedIndentFilter.nl", a, nlarg)
        m("filters.AlignedIndentFilter.nl", a, off)
        cm = inst("utils.indent", a, ind)
        if cm:
            cm.call("__enter__")
            m("filters.aligned_indent.AlignedIndentFilter.nl", a, nlarg)
            cm.call("__exit__", None, None, None)
        cm = inst("utils.offset", a, off)
        if cm:
            cm.call("__enter__")
            m("filters.aligned_indent.AlignedIndentFilter.nl", a, nlarg)
            cm.call("__exit__", None, None, None)


@SETTINGS
@given(st.sampled_from(["select", "bogus"]), small_sql)
def test_right_margin_raises(_, sql):
    s = grouped_stmt(sql)
    f = inst("filters.right_margin.RightMarginFilter", 20)
    m("filters.right_margin.RightMarginFilter.process", f, s)
    m("filters.RightMarginFilter.process", f, s)
    same("filters.right_margin.RightMarginFilter", "x")
    same("filters.right_margin.RightMarginFilter", width=None)


@SETTINGS
@given(sql_text, st.lists(st.sampled_from(["keyword_case", "identifier_case", "strip_comments", "reindent", "reindent_aligned",
                                           "use_space_around_operators", "truncate_strings", "output_format_py", "output_format_php",
                                           "indent_columns", "comma_first", "wrap_after", "indent_tabs", "indent_after_first", "compact",
                                           "right_margin", "strip_whitespace"]), max_size=6),
       st.sampled_from(["upper", "lower", "capitalize"]))
def test_format_flags(sql, flags, case):
    opts = {}
    for f in flags:
        if f in ("keyword_case", "identifier_case"):
            opts[f] = case
        elif f == "truncate_strings":
            opts[f] = 3
        elif f == "output_format_py":
            opts["output_format"] = "python"
        elif f == "output_format_php":
            opts["output_format"] = "php"
        elif f == "wrap_after":
            opts[f] = 12
        elif f == "right_margin":
            opts[f] = 30
        else:
            opts[f] = True
    same("format", sql, **opts)


# ------------------------------------------------------------------------ lexer

TOKEN_RX = [r"\s+", r"\w+", r"[;,.()]", r".", r"'[^']*'", r"--.*", r"(?i)select", r"\w+(?=\()", r"(", r"[", r"\d+", r"", r"\b",
            r"(?<=a)b", r"\*", r"x*", r"[a-z]+\.[a-z]+"]
TT_EXPR = ["Keyword", "Name", "Punctuation", "Whitespace", "Literal.String.Single", "Comment.Single", "Number.Integer", "Error", "Operator"]


@st.composite
def regex_list(draw):
    out = []
    for _ in range(draw(st.integers(0, 5))):
        if draw(st.booleans()):
            out.append((draw(st.sampled_from(TOKEN_RX)), ttype(draw(st.sampled_from(TT_EXPR)))))
        else:
            out.append((draw(st.sampled_from(TOKEN_RX)), PythonExpression(IMP + ".keywords.PROCESS_AS_KEYWORD")))
    if draw(st.booleans()):
        out.append((r"\s+", ttype("Whitespace")))
        out.append((r"\w+", PythonExpression(IMP + ".keywords.PROCESS_AS_KEYWORD")))
    return draw(st.sampled_from([list, tuple]))(out)


@st.composite
def kw_dict(draw):
    return draw(st.dictionaries(st.sampled_from(["FOO", "bar", "SELECT", "X", "ß", "É", "a", "FROM", "ſ"]),
                                st.sampled_from(TT_EXPR).map(ttype), max_size=4))


class LexerMachine(RuleBasedStateMachine):
    @initialize()
    def setup(self):
        self.lx = inst("lexer.Lexer")
        self.fresh = True

    @rule()
    def default_init(self):
        m("lexer.Lexer.default_initialization", self.lx)

    @rule()
    def clear(self):
        m("lexer.Lexer.clear", self.lx)

    @rule(rx=regex_list())
    def set_regex(self, rx):
        m("lexer.Lexer.set_SQL_REGEX", self.lx, rx)

    @rule(kw=kw_dict())
    def add_kw(self, kw):
        m("lexer.Lexer.add_keywords", self.lx, kw)

    @rule(w=st.one_of(st.sampled_from(["foo", "FOO", "bar", "select", "SELECT", "x", "ß", "ſ", "É", "é", ""]), text(max_size=4)))
    def is_keyword(self, w):
        m("lexer.Lexer.is_keyword", self.lx, w)

    @rule(w=st.one_of(st.none(), st.integers()))
    def is_keyword_bad(self, w):
        m("lexer.Lexer.is_keyword", self.lx, w)

    @rule(sql=sql_input, enc=encodings)
    def tokens(self, sql, enc):
        m("lexer.Lexer.get_tokens", self.lx, sql, enc)
        m("lexer.Lexer.get_tokens", self.lx, sql)

    @rule()
    def state(self):
        self.lx.get("_SQL_REGEX") if False else None
        self.lx.get("_keywords")


TestLexerMachine = LexerMachine.TestCase
TestLexerMachine.settings = settings(max_examples=40, stateful_step_count=12, deadline=None, suppress_health_check=list(HealthCheck))


@SETTINGS
@given(sql_text)
def test_lexer_default(sql):
    lx = inst("lexer.Lexer.get_default_instance")
    m("lexer.Lexer.get_tokens", lx, sql)
    lx2 = inst("lexer.Lexer")
    m("lexer.Lexer.default_initialization", lx2)
    m("lexer.Lexer.get_tokens", lx2, sql)
    m("lexer.Lexer.get_tokens", lx2, 5)
    m("lexer.Lexer.get_tokens", lx2, None)
    m("lexer.Lexer.get_tokens", lx2, ["a"])
    m("lexer.Lexer.get_tokens", inst("lexer.Lexer"), sql)  # uninitialised lexer
    m("lexer.Lexer.is_keyword", inst("lexer.Lexer"), "select")
    same("lexer.tokenize", 5)
    same("lexer.tokenize", None)
    same("lexer.tokenize", ["x"])


@SETTINGS
@given(st.sampled_from(["select", "SELECT", "from", "foo", "begin", "BEGIN", "Create", "values", "ORDER BY", "x", "int", "text", "date", "ß",
                        "count", "now", "primary key", "nulls", "asc", "is", "interval", "explode", "go", "returns", "execute", "merge",
                        "recursive", "lateral", "with", "ilike", "stack", "NOT NULL", "not", "limit", "sysdate", "rowid", "bigint", "uuid", "boolean",
                        "json", "partition", "window", "qualify", "unnest", "struct", "array", "pivot", "variant"]))
def test_is_keyword_words(w):
    lx = inst("lexer.Lexer.get_default_instance")
    m("lexer.Lexer.is_keyword", lx, w)
    m("lexer.Lexer.is_keyword", lx, w.lower())
    m("lexer.Lexer.is_keyword", lx, w + " ")


FUNC_SQL = st.lists(st.tuples(
    st.sampled_from(["f", "count", "sum", "coalesce", "x.f", "max", "row_number", "lag", "COUNT", "f ", "ŝ"]),
    st.sampled_from(["", "*", "a", "a, b", "1, 'x'", "a + 1", "g(x)", "g(x), y", "a::int", "distinct a", "(a)", "a b", "a, b, c", "'s', 2.5",
                     "x.y", "case when a then b end", "a as c", "a, (b)", "select 1"]),
    st.sampled_from(["", "", " over ()", " over (partition by a)", " over (order by b desc)", " over (partition by a order by b)",
                     " over w", " over(w)", " filter (where x) over ()", " as z", " z", " over (rows between 1 preceding and current row)",
                     " over (partition by a) as z", " over w as z", " over", " over ()  ", "::int", " desc"])),
    min_size=1, max_size=3).map(lambda l: "select " + ", ".join(f + "(" + a + ")" + o for f, a, o in l) + " from t")


@SETTINGS
@given(st.one_of(FUNC_SQL, FUNC_SQL, small_sql), draw_params())
def test_function_nodes(sql, d):
    root = grouped_stmt(sql)
    if root is None:
        return
    queue = [(root, "Statement")]
    n = 0
    while queue and n < 40:
        p, name = queue.pop(0)
        n += 1
        if name == "Function":
            battery(p, name, d)
            m("sql.Function.get_parameters", p)
            m("sql.Function.get_window", p)
            m("sql.NameAliasMixin.get_alias", p)
            m("sql.NameAliasMixin.get_real_name", p)
            m("sql.TokenList.get_parent_name", p)
        elif name == "Identifier":
            for pth in ("sql.Identifier.is_wildcard", "sql.Identifier.get_typecast", "sql.Identifier.get_ordering",
                        "sql.NameAliasMixin.get_alias", "sql.NameAliasMixin.get_real_name", "sql.Identifier.get_array_indices"):
                m(pth, p)
        elif name == "IdentifierList":
            m("sql.IdentifierList.get_identifiers", p)
        if name != "Token":
            for i, cn in children(p):
                c = child(p, i)
                if c is not None:
                    queue.append((c, cn))


@SETTINGS
@given(small_sql, draw_params())
def test_every_class_ctor(sql, d):
    for name in GROUP_CLASSES + ["NameAliasMixin"]:
        for toks in (tokens_expr(sql), raw_tokens_expr(sql), tokens_expr(sql, [0]), []):
            g = inst("sql." + name, toks)
            if g is not None and name != "NameAliasMixin":
                m("sql.TokenList.get_name", g)
                m("sql.Token.flatten", g)
                m("sql.TokenList._pprint_tree", g)
                g.call("__str__")
        inst("sql." + name)
    same("sql.Comparison.left.fget", inst("sql.Comparison", tokens_expr(sql)))
    get("sql.Comparison.left")
    get("sql.Comparison.right")
    get("sql.Comparison")
    for c in ("Over", "Begin", "Command", "For", "TypedLiteral", "Values"):
        c2 = inst("sql." + c, tokens_expr(sql))
        if c2 is not None:
            battery(c2, c, d)


@SETTINGS
@given(small_sql, st.sampled_from(["", "q", "é"]), st.integers(1, 3))
def test_output_filter_subclass(sql, vn, reps):
    """Base OutputFilter.process only returns with a subclass defining _process."""
    kinds = ["iter(stream)", "iter([])", "(t for t in stream)",
             f"iter([{IMP}.sql.Token({IMP}.tokens.Name, varname + ('\\n' if has_nl else ''))])"]
    for k in kinds:
        e = (f"(lambda B: type('Sub', (B,), {{'varname_prefix': 'p_', '_process': "
             f"lambda self, stream, varname, has_nl: {k}}})({vn!r}))({IMP}.filters.output.OutputFilter)")
        o = PythonExpression(e)
        for _ in range(reps):
            s = grouped_stmt(sql)
            if s is None:
                return
            m("filters.output.OutputFilter.process", o, s)
            dump(s)
