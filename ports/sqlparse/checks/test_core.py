import sys, os
sys.path.insert(0, os.path.dirname(__file__))
from hypothesis import given, settings, strategies as st
from portwright.compare import same, get, PythonExpression
from portwright.compare.strategies import text
from sqlgen import *

SETTINGS = settings(deadline=None)

bools = st.sampled_from([True, False, True, False, 0, 1, 1.0, 0.0, None, "x", "", [], 2, -1])
cases = st.sampled_from([None, "upper", "lower", "capitalize", "UPPER", "", "title", 1, True, False, "Lower"])
ints = st.one_of(st.integers(-5, 100), st.integers(-10**20, 10**20), st.sampled_from(
    ["4", "0", "-1", " 7 ", "x", "", "٣", "1_0", "0x10", "2.5", None, True, False, 2.7, 1.0, float("nan"), [], "１２"]))
opt_items = st.fixed_dictionaries({}, optional={
    "keyword_case": cases, "identifier_case": cases,
    "output_format": st.sampled_from([None, "sql", "python", "php", "PHP", "Python", "", "java", 3]),
    "strip_comments": bools, "use_space_around_operators": bools, "strip_whitespace": bools,
    "truncate_strings": ints, "truncate_char": st.one_of(st.none(), text(max_size=4), st.just("[...]"), st.integers()),
    "indent_columns": bools, "reindent": bools, "reindent_aligned": bools, "indent_after_first": bools,
    "indent_tabs": bools, "indent_width": ints, "wrap_after": ints, "comma_first": bools, "compact": bools,
    "right_margin": ints, "encoding": encodings, "unknown_opt": st.integers(), "reindent_x": bools,
})
good_bools = st.booleans()
good_opts = st.fixed_dictionaries({}, optional={
    "keyword_case": st.sampled_from([None, "upper", "lower", "capitalize"]),
    "identifier_case": st.sampled_from([None, "upper", "lower", "capitalize"]),
    "output_format": st.sampled_from([None, "sql", "python", "php"]),
    "strip_comments": good_bools, "use_space_around_operators": good_bools, "strip_whitespace": good_bools,
    "truncate_strings": st.sampled_from([None, 2, 3, 5, 10, "4"]), "truncate_char": st.sampled_from(["…", "", "[...]", "..", "\ud800"]),
    "indent_columns": good_bools, "reindent": good_bools, "reindent_aligned": good_bools,
    "indent_after_first": good_bools, "indent_tabs": good_bools,
    "indent_width": st.integers(1, 8), "wrap_after": st.integers(0, 40), "comma_first": good_bools,
    "compact": good_bools, "right_margin": st.sampled_from([None, 10, 20, 79]), "encoding": st.just(None),
})
any_opts = st.one_of(good_opts, good_opts, good_opts, opt_items)


@SETTINGS
@given(sql_input, encodings)
def test_parse(sql, enc):
    same("parse", sql, enc)
    same("parse", sql)


@SETTINGS
@given(sql_text)
def test_parse_tuple_shape(sql):
    same("parse", sql)
    same("split", sql)


@SETTINGS
@given(sql_input, encodings)
def test_parsestream(sql, enc):
    same("parsestream", sql, enc)
    same("parsestream", sql)


@SETTINGS
@given(sql_input, st.one_of(encodings, st.none()), st.sampled_from([True, False, 0, 1, None, "x"]))
def test_split(sql, enc, strip):
    same("split", sql, enc, strip)
    same("split", sql)
    same("split", sql, strip_semicolon=strip)
    same("split", sql, encoding=enc)


@SETTINGS
@given(sql_text, any_opts)
def test_format(sql, opts):
    same("format", sql, **opts)
    same("format", sql)


@SETTINGS
@given(sql_input, encodings, good_opts)
def test_format_inputs(sql, enc, opts):
    same("format", sql, enc, **opts)


@SETTINGS
@given(sql_text, good_opts, st.sampled_from(["upper", "lower", "capitalize"]))
def test_format_combo(sql, opts, case):
    same("format", sql, keyword_case=case, identifier_case=case, reindent=True, **{k: v for k, v in opts.items() if k not in ("keyword_case", "identifier_case", "reindent")})
    same("format", sql, reindent=True, indent_columns=True, wrap_after=10, comma_first=True, **{})
    same("format", sql, reindent_aligned=True, **{k: v for k, v in opts.items() if k not in ("reindent_aligned",)})
    same("format", sql, output_format="python", reindent=True)
    same("format", sql, output_format="php", reindent=True)
    same("format", sql, strip_comments=True, reindent=True, use_space_around_operators=True)


@SETTINGS
@given(any_opts)
def test_validate_options(opts):
    same("formatter.validate_options", opts)
    same("formatter.validate_options", {})


@SETTINGS
@given(st.one_of(st.none(), st.integers(), st.lists(st.integers(), max_size=2), st.just("x")))
def test_validate_options_bad_type(o):
    same("formatter.validate_options", o)


@SETTINGS
@given(sql_text, any_opts, st.booleans(), st.booleans())
def test_build_filter_stack(sql, opts, validated, strip):
    stack = inst("engine.FilterStack", strip)
    if validated:
        o = same("formatter.validate_options", dict(opts))
        opts2 = PythonExpression(f"__import__('sqlparse').formatter.validate_options({opts!r})") if _literal(opts) else dict(opts)
    else:
        opts2 = dict(opts)
    if stack is None:
        return
    r = same("formatter.build_filter_stack", stack, opts2)
    if r is None:
        return
    for a in ("preprocess", "stmtprocess", "postprocess", "_grouping"):
        stack.get(a)
    m("engine.FilterStack.run", stack, sql)
    m("engine.FilterStack.enable_grouping", stack)
    stack.get("_grouping")


def _literal(o):
    return all(not isinstance(v, float) and not isinstance(v, list) for v in o.values()) and \
        all(isinstance(v, (str, int, bool, type(None))) and not (isinstance(v, str) and "\ud800" in v) for v in o.values())


@SETTINGS
@given(sql_input, encodings, st.booleans(), st.booleans())
def test_filter_stack(sql, enc, strip, group):
    stack = inst("engine.FilterStack", strip)
    if group:
        m("engine.FilterStack.enable_grouping", stack)
    m("engine.FilterStack.run", stack, sql, enc)
    m("engine.FilterStack.run", stack, sql)
    m("engine.filter_stack.FilterStack.run", stack, sql)
    stack.get("stmtprocess")
    stack.get("_grouping")


@SETTINGS
@given(sql_input, encodings)
def test_filter_stack_via_engine(sql, enc):
    m("engine.filter_stack.FilterStack.run", inst("engine.filter_stack.FilterStack", strip_semicolon=True), sql, enc)
    s = inst("engine.FilterStack")
    m("engine.filter_stack.FilterStack.enable_grouping", s)
    m("engine.filter_stack.FilterStack.run", s, sql, encoding=enc)


@SETTINGS
@given(st.one_of(st.none(), st.integers(), st.just("x"), st.lists(st.integers())))
def test_filter_stack_bad_args(x):
    same("engine.FilterStack", x)
    m("engine.FilterStack.run", inst("engine.FilterStack", strip_semicolon=x), x)
    s = inst("engine.FilterStack")
    m("engine.FilterStack.run", s, x, x)
    m("engine.FilterStack.run", s)
    m("engine.FilterStack.enable_grouping", s, x)


@SETTINGS
@given(sql_input, encodings)
def test_tokenize(sql, enc):
    same("lexer.tokenize", sql, enc)
    same("lexer.tokenize", sql)


@SETTINGS
@given(sql_text)
def test_tokenize_text(sql):
    same("lexer.tokenize", sql)
    m("lexer.Lexer.get_tokens", inst("lexer.Lexer.get_default_instance"), sql)


@SETTINGS
@given(sql_input, encodings)
def test_splitter(sql, enc):
    toks = PythonExpression(f"__import__('sqlparse').lexer.tokenize({ascii(sql)}, {enc!r})") if isinstance(sql, str) else None
    sp = inst("engine.StatementSplitter")
    sp2 = inst("engine.statement_splitter.StatementSplitter")
    if toks is not None:
        m("engine.StatementSplitter.process", sp, toks)
        m("engine.statement_splitter.StatementSplitter.process", sp2, toks)
    m("engine.StatementSplitter.process", sp, sql)
    m("engine.StatementSplitter.process", sp, [])


@SETTINGS
@given(st.lists(st.tuples(st.sampled_from(["Keyword", "Name", "Punctuation", "Whitespace", "Text", "Keyword.DML",
                                          "Keyword.DDL", "Keyword.CTE", "Comment.Single", "Newline" if False else "Whitespace.Newline",
                                          "Literal.String.Single", "Operator", "Error"]),
                          st.sampled_from(["begin", "end", "if", "end if", "loop", "end loop", "case", "end case",
                                           "for", "while", "do", "declare", "create", "or replace", "function", "procedure",
                                           "as", ";", "x", " ", "\n", "select", "BEGIN", "End", "foreach", "if not exists",
                                           "TRIGGER", "package", "body", "(", ")", "then", "else", "elsif", "repeat",
                                           "until", "go", "$$", "language", "handler for", "exception", "when", "returns"]))
                 , max_size=20))
def test_splitter_tokens(pairs):
    # token streams built directly, so keyword/ttype combinations the lexer never yields are covered
    expr = PythonExpression("[(getattr(__import__('sqlparse').tokens, %s) if '.' not in %s else __import__('functools').reduce(getattr, %s.split('.'), __import__('sqlparse').tokens), %s) for %s, %s in %s]" % ("t", "t", "t", "v", "t", "v", repr([list(p) for p in pairs])))
    m("engine.StatementSplitter.process", inst("engine.StatementSplitter"), expr)


# keyword-case / identifier / truncate filters over token streams
@SETTINGS
@given(sql_text, st.one_of(cases, st.just(None)))
def test_token_filters(sql, case):
    stream = PythonExpression(f"__import__('sqlparse').lexer.tokenize({ascii(sql)})")
    m("filters.KeywordCaseFilter.process", inst("filters.KeywordCaseFilter", case), stream)
    m("filters.IdentifierCaseFilter.process", inst("filters.IdentifierCaseFilter", case), stream)
    m("filters.tokens.KeywordCaseFilter.process", inst("filters.tokens.KeywordCaseFilter", case), stream)
    m("filters.tokens.IdentifierCaseFilter.process", inst("filters.tokens.IdentifierCaseFilter", case), stream)
    m("filters.KeywordCaseFilter.process", inst("filters.KeywordCaseFilter"), stream)
    m("filters.IdentifierCaseFilter.process", inst("filters.IdentifierCaseFilter"), stream)
    m("filters.IdentifierCaseFilter.process", inst("filters.IdentifierCaseFilter", case), [])


@SETTINGS
@given(sql_text, st.one_of(st.integers(-3, 12), st.sampled_from([None, "3", 0.5])), st.one_of(text(max_size=4), st.just("[...]"), st.none()))
def test_truncate_filter(sql, width, char):
    stream = PythonExpression(f"__import__('sqlparse').lexer.tokenize({ascii(sql)})")
    f = inst("filters.TruncateStringFilter", width, char)
    m("filters.TruncateStringFilter.process", f, stream)
    m("filters.TruncateStringFilter.process", f, PythonExpression("[(__import__('sqlparse').tokens.String.Single, \"''abcdef''\"), (__import__('sqlparse').tokens.String.Single, \"'abcdefg'\"), (__import__('sqlparse').tokens.String.Single, \"''\"), (__import__('sqlparse').tokens.Name, 'x')]"))
    m("filters.tokens.TruncateStringFilter.process", inst("filters.tokens.TruncateStringFilter", width=width, char=char), stream)
    m("filters.TruncateStringFilter.process", inst("filters.TruncateStringFilter", width=2, char=""), stream)


@SETTINGS
@given(st.lists(st.tuples(st.sampled_from(["Keyword", "Name", "String.Symbol", "Name.Builtin", "Text", "String.Single"]),
                          text(max_size=5)), max_size=6), cases)
def test_case_filter_values(pairs, case):
    expr = PythonExpression("[(reduce(getattr, t.split('.'), tk), v) for t, v in %s]".replace("reduce", "__import__('functools').reduce").replace("tk", "__import__('sqlparse').tokens") % repr([list(p) for p in pairs]) if False else
                            "[(__import__('functools').reduce(getattr, t.split('.'), __import__('sqlparse').tokens), v) for t, v in %s]" % ascii([list(p) for p in pairs]))
    m("filters.IdentifierCaseFilter.process", inst("filters.IdentifierCaseFilter", case), expr)
    m("filters.KeywordCaseFilter.process", inst("filters.KeywordCaseFilter", case), expr)


# ---------------------------------------------------------------- misc small modules

@SETTINGS
@given(st.one_of(text(max_size=10), st.sampled_from(["'a'", '"a"', "`a`", "'a\"", "''", "'", "\"\"", "`", "x", "'x'y'", '"a"b"', "'\n'"]),
                 st.none(), st.integers(), st.just(b"'a'"), st.lists(st.text(max_size=2), max_size=2)))
def test_remove_quotes(v):
    same("utils.remove_quotes", v)


@SETTINGS
@given(st.one_of(sql_text, st.sampled_from(["'a\nb'\nc", "\"x\ry\"\r\nz", "a\r\nb\rc\nd", "'unclosed\n'x\n", "''\n''", "'a\\'\nb'",
                                           "\"\n\"\n'\n'", "\n", "\r\n", "", "'" * 5 + "\n" + "'" * 5, "a b\x85c\x0bd\x0ce"]),
                 st.lists(st.sampled_from(["'", '"', "\n", "\r", "\r\n", "a", " ", "''"]), max_size=40).map("".join),
                 st.none(), st.integers(), st.lists(st.integers(), max_size=2)))
def test_split_unquoted_newlines(s):
    same("utils.split_unquoted_newlines", s)


@SETTINGS
@given(sql_text, st.integers(0, 6))
def test_split_unquoted_newlines_stmt(sql, i):
    same("utils.split_unquoted_newlines", stmt_expr(sql))
    same("filters.SerializerUnicode.process", stmt_expr(sql))
    same("filters.others.SerializerUnicode.process", stmt_expr(sql))
    m("filters.others.SerializerUnicode.process", inst("filters.SerializerUnicode"), stmt_expr(sql)) if False else None
    inst("filters.SerializerUnicode")
    inst("filters.others.SerializerUnicode")
    same("filters.others.SerializerUnicode.process", stmt_expr(sql))
    same("filters.SerializerUnicode.process", sql)


@SETTINGS
@given(st.integers(-3, 30), st.one_of(st.none(), st.integers(-3, 30), st.just("x")))
def test_consume(size, n):
    it = PythonExpression(f"iter(range({size}))")
    same("utils.consume", it, n)
    same("utils.consume", PythonExpression("iter('abc')"), n)


@SETTINGS
@given(st.integers(-5, 5), st.integers(-5, 5), st.sampled_from(["offset", "indent"]), st.booleans())
def test_offset_indent(a, b, which, aligned):
    f = inst("filters.AlignedIndentFilter" if aligned else "filters.ReindentFilter")
    cm = inst("utils." + which, f, a)
    if cm is None:
        return
    cm.call("__enter__")
    f.get(which)
    inner = inst("utils." + which, f, b)
    inner.call("__enter__")
    f.get(which)
    inner.call("__exit__", None, None, None)
    cm.call("__exit__", None, None, None)
    f.get(which)
    same("utils." + which, f)
    same("utils." + which, f, "x")
    same("utils." + which, None, 1)


tt_names = ["Keyword", "Name", "Punctuation", "Whitespace", "Text", "Keyword.DML", "Comment", "Comment.Single", "Literal.String.Single",
            "Operator", "Operator.Comparison", "Number.Integer", "Wildcard", "Name.Placeholder", "Token"]
cls_names = ["Identifier", "Statement", "TokenList", "Parenthesis", "Comparison", "Where", "Function", "Case", "IdentifierList"]


@SETTINGS
@given(sql_text, st.lists(st.integers(0, 4), max_size=3),
       st.one_of(st.none(), st.sampled_from(cls_names).map(cls), st.lists(st.sampled_from(cls_names).map(cls), max_size=2).map(tuple), st.just(3)),
       st.one_of(st.none(), st.just((PythonExpression("__import__('sqlparse').tokens.Keyword"), "select")), st.just(
           [(PythonExpression("__import__('sqlparse').tokens.Keyword"), "FROM"), (PythonExpression("__import__('sqlparse').tokens.Name"), "a")]),
           st.just(("a", "b")), st.just([])),
       st.one_of(st.none(), st.sampled_from(tt_names).map(ttype), st.lists(st.sampled_from(tt_names).map(ttype), max_size=2),
                 st.lists(st.sampled_from(tt_names).map(ttype), max_size=2).map(tuple), st.just(1)))
def test_imt(sql, path, i, m, t):
    node = stmt_expr(sql, path)
    same("utils.imt", node, i, m, t)
    same("utils.imt", node, i=i)
    same("utils.imt", node, m=m)
    same("utils.imt", node, t=t)
    same("utils.imt", None, i, m, t)
    same("utils.imt", node)


@SETTINGS
@given(sql_text, st.lists(st.sampled_from(cls_names), max_size=3))
def test_recurse(sql, names):
    deco = inst("utils.recurse", *[cls(n) for n in names])
    if deco is None:
        return
    wrapped = deco.call("__call__", PythonExpression("lambda t: t.tokens.append(__import__('sqlparse').sql.Token(__import__('sqlparse').tokens.Text, '!'))"))
    st_ = grouped_stmt(sql)
    if st_ is None or wrapped is None:
        return
    wrapped.call("__call__", st_)
    st_.call("__str__")
    st_.call("_pprint_tree")
    wrapped.call("__call__", None)
    wrapped.call("__call__", PythonExpression("[]"))
    d2 = inst("utils.recurse")
    w2 = d2.call("__call__", PythonExpression("lambda t: 1")) if d2 else None
    st2 = grouped_stmt(sql)
    if w2 and st2:
        w2.call("__call__", st2)


@SETTINGS
@given(text(max_size=40), st.sampled_from([0, 1, 2]))
def test_delimited_spans(t, k):
    base = ["/*", "*/", "$$", "$a$", "$", "/*+", "'", "--", "\n", "x", " ", "$é$", "a", "$_$", "\"", "*", "/"]
    s = t if k == 0 else "".join(t[i:i + 1] if i % 3 else base[ord(c) % len(base)] for i, c in enumerate(t))
    sp = inst("keywords.find_delimited_spans", s)
    if sp is None:
        return
    sp.get("openers")
    sp.get("_closers")
    for pos in range(-1, len(s) + 1):
        m("keywords.DelimitedSpans.resolve", sp, pos)


@SETTINGS
@given(st.lists(st.sampled_from(["/*", "*/", "$$", "$a$", "$a$", "/*+", "x", " ", "$", "$é$", "$1$", "a$$", "--", "\n", "'"]), max_size=14))
def test_delimited_spans_structured(parts):
    s = "".join(parts)
    sp = inst("keywords.find_delimited_spans", s)
    sp.get("openers")
    for pos in sorted(set(range(len(s) + 1))):
        m("keywords.DelimitedSpans.resolve", sp, pos)
    m("keywords.DelimitedSpans.resolve", inst("keywords.DelimitedSpans", {0: (2, "/*", PythonExpression("__import__('sqlparse').tokens.Comment"))}, {"/*": ([5, 9], [7, 11])}), 0)
    m("keywords.DelimitedSpans.resolve", inst("keywords.DelimitedSpans", {}, {}), 0)
    m("keywords.DelimitedSpans.resolve", inst("keywords.DelimitedSpans", {3: (4, "$$", None)}, {"$$": ([], [])}), 3)
    m("keywords.DelimitedSpans.resolve", inst("keywords.DelimitedSpans", {3: (4, "$$", None)}, {}), 3)


@SETTINGS
@given(st.sampled_from(["Keyword", "Name", "Comment.Multiline", "Foo.Bar", "Literal.String", "Token", "Number.Float", "Text.Whitespace", "Operator"]))
def test_tokens_module(n):
    t = ttype(n)
    same("tokens.Keyword.__contains__", t) if False else None
    get("tokens.Keyword")
    get("tokens.Token")
    get("tokens.String")
    get("tokens.Comparison")
    get("tokens.Assignment")
    get("tokens.Keyword.TZCast")
    get("tokens.Command")
    get("tokens.DML")
    get("tokens.Number")
    get("tokens.Whitespace")
    get("tokens.Newline")
    get("tokens.Wildcard")
    get("tokens.Error")
    get("tokens.CTE")
    get("tokens.DDL")
    same("tokens.Keyword.__contains__", t)
    same("tokens.Token.__contains__", t)
    same("tokens.Comment.Multiline.__contains__", t)
    same("tokens.Keyword.__contains__", None)
    same("tokens.Keyword.__contains__", ("Keyword",))
    same("tokens.Token.__getattr__", n.split(".")[0])
    same("tokens.Keyword.__getattr__", "Foo")
    same("tokens.Keyword.__getattr__", "__foo__")
    same("tokens.Keyword.__getattr__", "")


@SETTINGS
@given(text(max_size=8), st.one_of(st.none(), text(max_size=8)), st.lists(text(max_size=5), max_size=3))
def test_exceptions(msg, m2, rest):
    same("exceptions.SQLParseError", msg)
    same("exceptions.SQLParseError", msg, m2, *rest)
    same("exceptions.SQLParseError")
    same("exceptions.SQLParseError.__str__", PythonExpression("__import__('sqlparse').exceptions.SQLParseError('a', 'b')"))
    same("format", "select 1", keyword_case=msg)
    same("format", "select 1", output_format=msg)
    same("format", "select 1", indent_width=msg)


def test_modules_present():
    for name in ("cli", "engine", "filters", "formatter", "sql", "tokens", "utils", "lexer", "keywords", "exceptions", "engine.grouping",
                 "engine.filter_stack", "engine.statement_splitter", "filters.others", "filters.output", "filters.reindent",
                 "filters.aligned_indent", "filters.right_margin", "filters.tokens", "__version__", "__all__"):
        get(name)
