from hypothesis import given, settings, strategies as st
from fcommon import *

FILTER_TOKS = ["Token", "Text", "Whitespace", "Error", "Keyword", "Keyword.Type", "Keyword.Constant", "Name", "Name.Function", "Name.Class",
               "Name.Builtin", "Name.Foo", "String", "String.Doc", "String.Double", "Number", "Comment", "Comment.Single", "Comment.Multiline",
               "Comment.Preproc", "Comment.PreprocFile", "Comment.Special", "Operator", "Punctuation", "Generic.Error", "Other", "Literal"]
POOL = ["TODO", " ", "XXX", "fixme", "FIXME", "NOTE:", "BUG", "x", "\n", "\t", "\\<alpha>", "\\<longrightarrow>", "\\<^bsub>", "\\<Rightarrow>",
        "\\<forall>", "\\<zeta>", "foo", "bar", "baz", "def", "DEF", "Foo", "ǅ", "ß", "İ", "ǆ", "ὈΔΥΣΣΕΎΣ", "ﬁ", "TODOS", "XTODO", "a.b",
        "\r\n", " ", " ", "\x0b", "\x0c", "é", "(", "[", "a+b", "\\", "", "  ", "\n\n", "\n  x", "    ", "  \t "]


@st.composite
def fstream(draw, max_size=8):
    n = draw(st.integers(0, max_size))
    out = []
    for _ in range(n):
        t = draw(st.sampled_from(FILTER_TOKS))
        parts = draw(st.lists(st.one_of(st.sampled_from(POOL), text(max_size=4)), max_size=4))
        out.append((t, "".join(parts)))
    if draw(st.integers(0, 4)) == 0:
        return PE("iter(" + pe_src(out) + ")")
    return tokens_pe(out)


LEXER = st.sampled_from([None, None, PE(f"{I('lexers')}.TextLexer()"), PE(f"{I('lexers')}.PythonLexer()"), 5])
NAMES_ST = st.one_of(st.lists(st.sampled_from(["foo", "bar", "baz", "print", "x", "", "Foo"]), max_size=4), st.sampled_from(["foo bar", "x\tbaz\ny", "", "  "]),
                     st.tuples(st.just("foo"), st.just("bar")))


def or_bad(good, bad):
    return st.one_of(good, good, good, st.sampled_from(bad))


OPTS = {
    "filters.CodeTagFilter": st.fixed_dictionaries({}, optional={"codetags": or_bad(
        st.one_of(st.lists(st.sampled_from(["TODO", "XXX", "fixme", "BUG", "NOTE", "", "a.b", "(", "x+", "\\", "é", "TODOS", "ß"]), max_size=4), st.sampled_from(["TODO XXX", "a b", ""])),
        [5, None, {"a": 1}, b"x", 1.5]), "other": st.integers()}),
    "filters.KeywordCaseFilter": st.fixed_dictionaries({}, optional={"case": or_bad(st.sampled_from(["lower", "upper", "capitalize"]), ["Lower", "title", "", None, 5, "swapcase"])}),
    "filters.NameHighlightFilter": st.fixed_dictionaries({}, optional={
        "names": or_bad(NAMES_ST, [5, None, 7]),
        "tokentype": st.sampled_from(["Name.Class", "Token.Name.Class", "Keyword", "Name.Foo", "String.Doc", "Name", "", None, "Error", "Comment.Special", "Token", "Literal.String", "name", "Foo.Bar"]) | st.just(tok("Name.Builtin"))}),
    "filters.RaiseOnErrorTokenFilter": st.fixed_dictionaries({}, optional={"excclass": or_bad(
        st.sampled_from([PE("ValueError"), PE("KeyError"), PE("Exception"), PE("RuntimeError"), PE(f"{I('util')}.OptionError"), PE(f"{I('filters')}.ErrorToken"), PE("OSError"), PE("UnicodeError")]),
        [PE("BaseException"), PE("int"), 5, "x", None, PE("object()"), PE("KeyboardInterrupt"), PE("type"), PE("lambda: 1")])}),
    "filters.VisibleWhitespaceFilter": st.fixed_dictionaries({}, optional={
        "spaces": st.sampled_from([True, False, "x", "ab", "", 1, 0, None, "é", "\n", "\ud800"]), "tabs": st.sampled_from([True, False, "t", "tt", "", 1, None, "\t"]),
        "newlines": st.sampled_from([True, False, "n", "nn", "", 1, None, "\n"]), "tabsize": or_bad(st.integers(-2, 10), ["x", None, "3", 2.5]),
        "wstokentype": or_bad(st.booleans(), ["no", "yes", 3, None, "maybe"])}),
    "filters.GobbleFilter": st.fixed_dictionaries({}, optional={"n": or_bad(st.integers(-3, 8), ["2", "x", None, 1.9, " 3 ", [] ])}),
    "filters.TokenMergeFilter": st.fixed_dictionaries({}, optional={"x": st.integers()}),
    "filters.SymbolFilter": st.fixed_dictionaries({}, optional={"lang": or_bad(st.sampled_from(["isabelle", "latex"]), ["Isabelle", "", None, "x", 3])}),
}


@settings(deadline=None)
@given(st.sampled_from(sorted(OPTS)), st.data(), LEXER, fstream())
def test_filter_classes(path, data, lexer, stream):
    opts = data.draw(OPTS[path])
    f = new(path, **opts)
    f.call("filter", lexer, stream)


@given(st.sampled_from(["filters.GobbleFilter"]), st.integers(-2, 6), st.text(max_size=6) | st.sampled_from(["abc", "", "a\nb"]), st.integers(-3, 10))
def test_gobble_method(path, n, value, left):
    new(path, n=n).call("gobble", value, left)
    new(path).call("gobble", value, left)


@given(st.sampled_from(sorted(OPTS)), st.one_of(st.integers(), st.none()))
def test_filter_options_attr(path, _):
    f = new(path)
    f.get("options")


@settings(deadline=None, max_examples=50)
@given(fstream(), LEXER)
def test_default_filters(stream, lexer):
    for p in sorted(OPTS):
        new(p).call("filter", lexer, stream)


@given(st.text(max_size=3), st.sampled_from([5, None, 2.5]))
def test_errortoken(msg, other):
    e = same("filters.ErrorToken", msg)
    same("filters.ErrorToken")
    same("filters.ErrorToken", msg, other)


@given(st.sampled_from(["codetagify", "keywordcase", "highlight", "raiseonerror", "whitespace", "gobble", "tokenmerge", "symbols", "nonexistent", "", "Gobble", "ſymbols"]))
def test_find_filter_class(name):
    same("filters.find_filter_class", name)


@given(st.sampled_from(["codetagify", "keywordcase", "highlight", "raiseonerror", "whitespace", "gobble", "tokenmerge", "symbols", "nonexistent", "", "Gobble"]),
       st.one_of(st.just({}), st.just({"n": 2}), st.just({"case": "upper"}), st.just({"spaces": True, "tabs": True, "newlines": True}),
                 st.just({"names": ["a"]}), st.just({"lang": "latex"}), st.just({"codetags": ["TODO"]}), st.just({"case": "bad"}), st.just({"excclass": ValueError.__name__ and None})))
def test_get_filter_by_name(name, opts):
    same("filters.get_filter_by_name", name, **opts)


def test_get_all_filters():
    same("filters.get_all_filters")


def test_get_filter_by_name_stream():
    pass


@given(st.sampled_from(["whitespace", "gobble", "keywordcase", "tokenmerge", "codetagify", "symbols"]), fstream(), LEXER)
def test_filter_by_name_use(name, stream, lexer):
    f = same("filters.get_filter_by_name", name)
    f.call("filter", lexer, stream)


# ---------------- base Filter, FunctionFilter, simplefilter, apply_filters

FILT_SRC = '''
@simplefilter
def upper(self, lexer, stream, options):
    for t, v in stream:
        yield t, v.upper()
@simplefilter
def opt(self, lexer, stream, options):
    yield Text, repr(sorted(options.items(), key=repr)) + repr(lexer is None) + type(self).__name__
    for t, v in stream:
        yield t, v
@simplefilter
def drop_ws(self, lexer, stream, options):
    for t, v in stream:
        if v.strip():
            yield t, v
@simplefilter
def boom(self, lexer, stream, options):
    n = options.get('after', 1)
    for i, (t, v) in enumerate(stream):
        if i >= n:
            raise ValueError('boom %d' % i)
        yield t, v
@simplefilter
def notgen(self, lexer, stream, options):
    return [(Text, 'x')]
@simplefilter
def bad(self, lexer, stream, options):
    return 5
@simplefilter
def doc(self, lexer, stream, options):
    """Some doc."""
    return iter(())
class MyFilter(Filter):
    def filter(self, lexer, stream):
        for t, v in stream:
            yield t, v[::-1]
class Base2(Filter):
    pass
class Counting(Filter):
    def __init__(self, **options):
        Filter.__init__(self, **options)
        self.k = options.get('k', 0)
    def filter(self, lexer, stream):
        for t, v in stream:
            yield t, v * self.k
'''


def fil(expr):
    return code_pe(FILT_SRC, expr)


FILTER_EXPRS = ["upper()", "opt(a=1)", "opt()", "drop_ws()", "boom()", "boom(after=0)", "boom(after=3)", "notgen()", "bad()", "doc()", "MyFilter()", "Base2()",
                "Counting(k=2)", "Counting()", "Counting(k='x')", "upper(x=2)", "FunctionFilter()", "FunctionFilter(a=1)", "Filter()", "Filter(a=2)"]
BUILTIN_EXPRS = ["__import__('pygments.filters', fromlist=['_']).%s" % c for c in
                 ["KeywordCaseFilter(case='upper')", "TokenMergeFilter()", "VisibleWhitespaceFilter(spaces=True, tabs=True, newlines=True)",
                  "GobbleFilter(n=2)", "CodeTagFilter()", "NameHighlightFilter(names=['x', 'foo'])", "SymbolFilter()", "RaiseOnErrorTokenFilter()"]]
ALL_EXPRS = FILTER_EXPRS + BUILTIN_EXPRS


@settings(deadline=None)
@given(fstream(), st.lists(st.sampled_from(ALL_EXPRS), max_size=4), LEXER)
def test_apply_filters(stream, exprs, lexer):
    fs = PE("[" + ", ".join(exprs) + "]") if False else None
    pe = code_pe(FILT_SRC + "\nimport pygments.filters as PF\n", "[" + ", ".join(e.replace("__import__('pygments.filters', fromlist=['_'])", "PF") for e in exprs) + "]")
    same("filter.apply_filters", stream, pe, lexer)
    same("filter.apply_filters", stream, pe)
    same("filter.apply_filters", stream, [])


@given(fstream(), st.sampled_from(ALL_EXPRS), LEXER)
def test_filter_filter(stream, expr, lexer):
    f = fil(expr) if expr in FILTER_EXPRS else PE(expr)
    same("filter.Filter.filter", f, lexer, stream)
    same("filter.FunctionFilter.filter", f, lexer, stream)


@given(st.sampled_from(["upper", "opt", "drop_ws", "doc", "notgen"]))
def test_simplefilter_attrs(name):
    # the decorator builds a class
    p = same("filter.simplefilter", PE("lambda self, lexer, stream, options: iter(())"))
    c = code_pe(FILT_SRC, f"({name}.__name__, {name}.__doc__, {name}.__module__, {name}.__mro__[1].__name__, {name}.function.__name__)")
    same("filter.apply_filters", [], [], c)
    same("filter.Filter", **{"a": 1})
    same("filter.FunctionFilter")
    same("filter.simplefilter", PE("len"))
    same("filter.simplefilter", PE("print"))
    same("filter.simplefilter", PE("5"))
    same("filter.simplefilter", PE("type('F', (), {'__doc__': 'd'})"))


@given(st.sampled_from(["upper()", "opt(b=2)", "drop_ws()", "doc()"]), fstream(), st.sampled_from([None, 5]))
def test_simplefilter_instance(expr, stream, lexer):
    f = fil(expr)
    same("filter.FunctionFilter.filter", f, lexer, stream)
    same("filter.apply_filters", stream, PE("[]"), lexer)


# ---------------- Lexer.add_filter / filters option

@settings(deadline=None)
@given(st.sampled_from(["python", "c", "css", "json", "diff", "sql", "bash", "text", "html", "yaml"]), st.sampled_from(
    [("whitespace", {"spaces": True}), ("whitespace", {"tabs": True, "newlines": True, "tabsize": 4}), ("keywordcase", {"case": "upper"}),
     ("keywordcase", {}), ("codetagify", {}), ("gobble", {"n": 1}), ("tokenmerge", {}), ("symbols", {}), ("raiseonerror", {}), ("highlight", {"names": ["x"]}),
     ("nonexistent", {}), ("gobble", {"n": "x"}), ("keywordcase", {"case": "bad"})]),
    st.data())
def test_add_filter(lang, spec, data):
    code = data.draw(snippet([lang]) if lang in CORPUS else st.just("x = 1\n"))
    lx = same("lexers.get_lexer_by_name", lang)
    name, opts = spec
    lx.call("add_filter", name, **opts)
    lx.call("get_tokens", code)
    lx.call("add_filter", PE(f"{I('filters')}.KeywordCaseFilter(case='capitalize')"))
    lx.call("get_tokens", code)
    lx.call("get_tokens_unprocessed", code)
    lx.get("filters")


@given(st.sampled_from(["python", "text", "c"]), st.sampled_from(ALL_EXPRS), st.data())
def test_add_filter_user(lang, expr, data):
    code = data.draw(snippet([lang]) if lang in CORPUS else st.just("a b\n"))
    lx = code_pe(FILT_SRC + "\nimport pygments.filters as PF\n", f"(lambda lx: (lx.add_filter({expr.replace(chr(95)*0 + '__import__(' + repr('pygments.filters') + ', fromlist=[' + repr('_') + '])', 'PF')}), lx)[1])(__import__('pygments.lexers', fromlist=['_']).get_lexer_by_name({lang!r}))")
    same("lexer.Lexer.get_tokens", lx, code)
    same("lexer.Lexer.get_tokens", lx, code, True)


@given(st.sampled_from(["python", "text"]), st.sampled_from(ALL_EXPRS), st.data())
def test_lexer_filters_option(lang, expr, data):
    code = data.draw(snippet([lang]) if lang in CORPUS else st.just("a b\n"))
    e = expr.replace("__import__('pygments.filters', fromlist=['_'])", "PF")
    lx = code_pe(FILT_SRC + "\nimport pygments.filters as PF\nfrom pygments.lexers import get_lexer_by_name as G\n", f"G({lang!r}, filters=[{e}, 'whitespace'])")
    same("lexer.Lexer.get_tokens", lx, code)
