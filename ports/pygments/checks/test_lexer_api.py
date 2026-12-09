from hypothesis import given, settings, strategies as st
from fcommon import *
from portwright.compare import get

TOKS = ["Text", "Name", "Keyword", "String", "Comment", "Number", "Operator", "Error", "Punctuation", "Other", "Generic.Output", "Name.Foo", "Token"]
tk = st.sampled_from(TOKS)

CTX = '''
import re
class Ctx(__import__('pygments.lexers.data', fromlist=['_']).YamlLexerContext):
    def __repr__(self):
        return 'Ctx(%r)' % ((self.text, self.pos, self.end, self.stack, self.indent_stack, self.indent, self.next_indent, self.block_scalar_indent),)
class LCtx(LexerContext):
    def __repr__(self):
        return 'LCtx(%r)' % ((self.text, self.pos, self.end, self.stack),)
'''


def rm(pattern, text, pos):
    return f"re.compile({pattern!r}).match({text!r}, {pos})"


# ---- bygroups / using / this

PATTERNS = [r"(a)(b)?(c)", r"(\w+)(\s*)(=)", r"(x)|(y)", r"(\d)(\d)?", r"()(a)", r"(a*)(b*)", r"(.)(.)(.)", r"((a)b)", r"(\s*)(\w+)(\s*)"]
TEXTS = ["abc", "ac", "foo = 1", "x", "y", "12", "1", "aab", "  hi  ", "bbb", "a", ""]


@st.composite
def actions(draw):
    n = draw(st.integers(0, 4))
    out = []
    for _ in range(n):
        k = draw(st.integers(0, 5))
        if k == 0:
            out.append("None")
        elif k == 1:
            out.append("using(this)")
        elif k == 2:
            out.append("using(this, state='root')")
        elif k == 3:
            out.append("bygroups(Name, Text)")
        elif k == 4:
            out.append("using(TextLexer)")
        else:
            out.append(draw(tk))
    return out


@settings(deadline=None, max_examples=50)
@given(actions(), st.sampled_from(PATTERNS), st.sampled_from(TEXTS), st.booleans(), st.sampled_from(["PythonLexer", "TextLexer", "CssLexer", "JsonLexer"]))
def test_bygroups(acts, pattern, text_, with_ctx, lexcls):
    pre = f"from pygments.lexers import {lexcls}, TextLexer\n" + CTX
    pre = "from pygments.lexers import PythonLexer, CssLexer, JsonLexer, TextLexer\n" + CTX
    a = ", ".join(acts)
    cb = code_pe(pre, f"bygroups({a})")
    p = same("lexer.bygroups", *[code_pe(pre, x) for x in acts])
    if p is None:
        return
    m = f"re.compile({pattern!r}).match({text_!r})"
    # call the callback directly with a lexer, match and (optional) context
    ctx = f"LCtx({text_!r}, 0)" if with_ctx else "None"
    p.call("__call__", code_pe(pre, f"{lexcls}()"), code_pe(pre, m), code_pe(pre, ctx))
    same("util.html_escape", code_safe(pre, f"(lambda ctx: (list(bygroups({a})({lexcls}(), {m}, ctx)), ctx))({ctx})"))


@settings(deadline=None)
@given(st.sampled_from(["this", "TextLexer", "PythonLexer", "CssLexer"]), st.sampled_from(["", "state='root'", "state=('root',)", "state='nope'", "stripall=True", "ensurenl=False, state='root'", "tabsize=2"]),
       st.sampled_from(["x = 1", "a b", "  \n", "", "def f(): pass\n", "a{b:c}"]), st.booleans(), st.sampled_from(["PythonLexer", "CssLexer", "TextLexer"]))
def test_using(other, kw, text_, with_ctx, lexcls):
    pre = "from pygments.lexers import PythonLexer, CssLexer, JsonLexer, TextLexer\n" + CTX
    other_pe = code_pe(pre, other)
    kws = {}
    for part in [x for x in kw.split(", ") if x]:
        k, v = part.split("=", 1)
        kws[k] = v
    p = same("lexer.using", other_pe, **{k: code_pe(pre, v) for k, v in kws.items()})
    if p is None:
        return
    m = f"re.compile('.+', re.S).match({text_!r})"
    ctx = f"LCtx({text_!r}, 0)" if with_ctx else "None"
    p.call("__call__", code_pe(pre, f"{lexcls}()"), code_pe(pre, m), code_pe(pre, ctx))


@given(st.sampled_from(["this", "5", "None", "object"]))
def test_using_odd(o):
    same("lexer.using", code_pe("", o))
    same("lexer.using", code_pe("", o), state="x")


def test_constants():
    get("lexer.inherit")
    get("lexer.this")
    get("lexer.line_re")
    same("util.html_escape", code_pe("", "(repr(inherit), type(this).__name__, line_re.pattern, line_re.flags, line_re.findall('a\\nb\\r\\nc\\n\\nd'))"))


@given(st.lists(st.one_of(st.sampled_from(["root", "a", "#pop", "x y", ""]), st.integers(), st.none()), max_size=4))
def test_combined_include_default(args):
    same("lexer.combined", *args)
    for a in args[:2]:
        same("lexer.include", a)
        p = same("lexer.default", a)
        if p is not None:
            p.get("state")
    same("lexer.include")
    same("lexer.default")
    same("lexer.combined")
    same("util.html_escape", code_pe("", f"(combined(*{args!r}), len(combined(*{args!r})), isinstance(combined(), tuple), include('x') == 'x', isinstance(include('q'), str))"))


WORDS = st.one_of(st.lists(st.sampled_from(["if", "else", "elif", "a", "ab", "abc", "", "(", "x.y", "é", "if_", "in", "int"]), max_size=7),
                  st.lists(text(max_size=3), max_size=5), st.tuples(st.just("a"), st.just("ab")), st.just("abc"), st.just(5), st.just(None))
AFFIX = st.sampled_from(["", "\\b", "(?i)", "^", "x", "(", None, 5])


@given(WORDS, AFFIX, AFFIX)
def test_words(w, p, s):
    pe = code_pe("", f"words({w!r}, {p!r}, {s!r})")
    same("lexer.words", w, p, s)
    same("lexer.words", w)
    same("lexer.words", w, prefix=p)
    same("lexer.words", w, suffix=s)
    same("lexer.words.get", pe)
    same("lexer.words.get", code_pe("", f"words({w!r})"))
    q = same("lexer.words", w, p, s)
    if q is not None:
        for a in ("words", "prefix", "suffix"):
            q.get(a)


def test_words_odd():
    same("lexer.words")
    same("lexer.words.get", code_pe("", "Future()"))
    same("lexer.words.get", code_pe("", "words(('a',))"))


# ---- do_insertions

@st.composite
def ins_case(draw):
    pieces = draw(st.lists(st.sampled_from(["ab", "c", "def", "\n", "", "x y", " ", "é"]), max_size=5))
    pos = 0
    toks = []
    for p in pieces:
        toks.append((pos, draw(tk), p))
        pos += len(p)
    total = pos
    n = draw(st.integers(0, 4))
    idxs = sorted(draw(st.integers(0, total + 2)) for _ in range(n)) if draw(st.integers(0, 6)) else [draw(st.integers(0, 5)) for _ in range(n)]
    ins = []
    for ix in idxs:
        its = []
        q = 0
        for _ in range(draw(st.integers(0, 3))):
            v = draw(st.sampled_from(["I", "II", "", "ins", "\n"]))
            its.append((q, draw(tk), v))
            q += len(v)
        ins.append((ix, its))
    return toks, ins


@given(ins_case(), st.booleans())
def test_do_insertions(case, as_iter):
    toks, ins = case
    tp = "[" + ", ".join(f"({i}, {t}, {v!r})" for i, t, v in toks) + "]"
    ip = "[" + ", ".join(f"({ix}, [" + ", ".join(f"({i}, {t}, {v!r})" for i, t, v in its) + "])" for ix, its in ins) + "]"
    ti = f"iter({tp})" if as_iter else tp
    same("lexer.do_insertions", code_pe("", ip), code_pe("", ti))
    same("lexer.do_insertions", code_pe("", f"iter({ip})"), code_pe("", tp))


@given(st.sampled_from(["[]", "None", "5", "[(0, [])]", "[(0,)]", "[(0, 5)]", "[('x', [])]", "[(1, [(0, Text, 'a')]), (0, [(0, Text, 'b')])]", "[(1, [(0, Text)])]"]),
       st.sampled_from(["[]", "None", "[(0, Text, 'ab')]", "[(0, Text)]", "[(5, Text, 'ab')]", "[(0, Text, 5)]", "iter([(0, Text, 'abc')])"]))
def test_do_insertions_odd(i, t):
    same("lexer.do_insertions", code_pe("", i), code_pe("", t))


# ---- DelegatingLexer

DELEG = '''
class Lang(RegexLexer):
    tokens = {'root': [(r'\\{\\{.*?\\}\\}', Name.Variable), (r'\\{%.*?%\\}', Keyword), (r'[^{]+', Other), (r'\\{', Other)]}
class Lang2(RegexLexer):
    tokens = {'root': [(r'<<\\w*>>', Comment), (r'.|\\n', Other)]}
class AllOther(RegexLexer):
    tokens = {'root': [(r'.|\\n', Other)]}
class NoOther(RegexLexer):
    tokens = {'root': [(r'.|\\n', Text)]}
from pygments.lexers import PythonLexer, TextLexer, CssLexer, CLexer, JsonLexer
'''
DTEXTS = ["x = {{ a }} + 1\n", "{{a}}{{b}}", "plain\n", "", "{% if %}def f(): pass{% end %}\n", "a { {{c}} } b\n", "{{", "x{{y}}z{{w}}", "<<a>> text <<b>>", "{{a}}\n\n{{b}}", "  {{ q }}\n", "{", "{{a}}{{b}}c", "ab\n{{x}}\ncd"]
OPT = st.fixed_dictionaries({}, optional={"stripnl": st.booleans(), "stripall": st.booleans(), "ensurenl": st.booleans(), "tabsize": st.integers(0, 4)})


@settings(deadline=None)
@given(st.sampled_from(["PythonLexer", "TextLexer", "CssLexer", "CLexer", "JsonLexer"]), st.sampled_from(["Lang", "Lang2", "AllOther", "NoOther"]), st.sampled_from(["", "Name.Variable", "Text", "Keyword", "Comment"]),
       st.one_of(st.sampled_from(DTEXTS), text(max_size=20)), OPT)
def test_delegating(root, lang, needle, t, opts):
    n = f", {needle}" if needle else ""
    cls = f"DelegatingLexer({root}, {lang}{n}, **{opts!r})"
    same("lexer.DelegatingLexer", code_pe(DELEG, root), code_pe(DELEG, lang), **opts)
    same("lexer.DelegatingLexer.get_tokens_unprocessed", code_pe(DELEG, cls), t)
    same("lexer.Lexer.get_tokens", code_pe(DELEG, cls), t)
    same("lexer.DelegatingLexer", code_pe(DELEG, root), code_pe(DELEG, lang), code_pe(DELEG, needle or "Other"), **opts)


@given(st.sampled_from(["5", "None", "object", "PythonLexer()", "Lang"]), st.sampled_from(["5", "None", "Lang", "PythonLexer()"]))
def test_delegating_bad(r, l):
    same("lexer.DelegatingLexer", code_pe(DELEG, r), code_pe(DELEG, l))
    same("lexer.DelegatingLexer")


# ---- metaclasses

@settings(deadline=None, max_examples=50)
@given(st.sampled_from(["LexerMeta", "RegexLexerMeta", "ProfilingRegexLexerMeta"]), st.sampled_from(["N", "Lx"]),
       st.sampled_from(["Lexer", "RegexLexer", "ProfilingRegexLexer", "object", "ExtendedRegexLexer"]),
       st.sampled_from(["{}", "{'analyse_text': lambda text: 0.5}", "{'analyse_text': lambda text: 7}", "{'analyse_text': lambda text: 1/0}", "{'tokens': {'root': [(r'a', Name)]}}",
                        "{'tokens': {'root': [(r'a', Name), inherit]}}", "{'name': 'x', 'analyse_text': lambda t: 'x'}", "{'analyse_text': 5}", "{'analyse_text': staticmethod(lambda t: .25)}"]))
def test_lexer_meta(meta, name, base, ns):
    pre = "from pygments.lexer import ProfilingRegexLexerMeta, ProfilingRegexLexer\n"
    same(f"lexer.{meta}", name, code_pe(pre, f"({base},)"), code_pe(pre, ns))
    same("util.html_escape", code_safe(pre, f"(lambda C: (C.__name__, C.__mro__[1].__name__, C.analyse_text('abc') if hasattr(C, 'analyse_text') else None, type(C).__name__))(type({meta})({name!r}, ({base},), {ns}))"))


BASE_TOKENS = {"A": "{'root': [(r'a', Name), (r'.|\\n', Text)]}", "B": "{'root': [(r'[a-c]+', Name), (words(('if', 'in')), Keyword), (r'.|\\n', Text)]}"}


@settings(deadline=None, max_examples=50)
@given(st.sampled_from(["Lexer", "RegexLexer", "ExtendedRegexLexer", "ProfilingRegexLexer"]), st.sampled_from(["{}", "A", "B"]), st.sampled_from(["aabc if in x\n", "", "zzz"]), OPT)
def test_base_lexers_get_tokens(base, ns, t, opts):
    pre = "from pygments.lexer import ProfilingRegexLexer\nimport types, pygments.lexer as _pl\n_c = [0.0]\ndef _tick():\n    _c[0] += 0.001\n    return _c[0]\n_pl.time = types.SimpleNamespace(time=_tick)\n"
    if base != "Lexer" and ns == "{}":
        ns = "A"
    body = "    pass\n" if base == "Lexer" else f"    tokens = {BASE_TOKENS[ns]}\n"
    lx = code_pe(pre + f"class L({base}):\n{body}", f"L(**{opts!r})")
    same("lexer.Lexer.get_tokens_unprocessed", lx, t)
    if base == "ProfilingRegexLexer":
        same("lexer.ProfilingRegexLexer.get_tokens_unprocessed", lx, t)
    elif base == "ExtendedRegexLexer":
        same("lexer.ExtendedRegexLexer.get_tokens_unprocessed", lx, t)
    elif base == "RegexLexer":
        same("lexer.RegexLexer.get_tokens_unprocessed", lx, t)


PROF = '''
import types, pygments.lexer as _pl
_c = [0.0]
def _tick():
    _c[0] += 0.001
    return _c[0]
_pl.time = types.SimpleNamespace(time=_tick)
class P(ProfilingRegexLexer):
    tokens = {'root': [(r'[a-c]+', Name), (words(('if', 'in')), Keyword), (r'\\s+', Text), (r'\\w+', Text, 's'), (r'.', Error)], 's': [(r'z', Name, '#pop'), (r'.|\\n', Text, '#pop')]}
class P2(P):
    _prof_sort_index = 1
'''


@settings(deadline=None)
@given(st.sampled_from(["P", "P2"]), st.one_of(st.sampled_from(["aabc if in x\n", "", "zzz", "abc abc abc", "if in ?!"]), text(max_size=15)), OPT)
def test_profiling(cls, t, opts):
    # the profiling table printed after lexing uses a deterministic clock here
    lx = code_pe(PROF, f"{cls}(**{opts!r})")
    same("lexer.ProfilingRegexLexer.get_tokens_unprocessed", lx, t)
    same("lexer.ProfilingRegexLexer.get_tokens_unprocessed", lx, t, PE("('root', 's')"))
    same("lexer.Lexer.get_tokens", lx, t)


# ---- add_filter via unbound call on a lexer whose repr shows filters and output

ADDF = '''
from pygments.lexers import get_lexer_by_name as G
class RL:
    pass
def mk(name):
    lx = G(name)
    cls = type(lx)
    class V(cls):
        def __repr__(self):
            return 'V(%r, %r)' % ([type(f).__name__ + repr(sorted(f.options.items())) for f in self.filters], list(self.get_tokens('x = 1 # TODO fix\\n\\tdef print\\n')))
    return V()
'''


@settings(deadline=None)
@given(st.sampled_from(["python", "text", "c"]), st.sampled_from(["whitespace", "keywordcase", "codetagify", "gobble", "tokenmerge", "symbols", "raiseonerror", "highlight", "nonexistent", ""]),
       st.sampled_from([{}, {"spaces": True}, {"case": "upper"}, {"n": 2}, {"names": ["x"]}, {"lang": "latex"}, {"case": "bad"}, {"n": "q"}, {"tabs": True, "tabsize": 3}, {"newlines": "!"}]))
def test_add_filter_unbound(lang, name, opts):
    same("lexer.Lexer.add_filter", code_pe(ADDF, f"mk({lang!r})"), name, **opts)


@given(st.sampled_from(["python", "text"]), st.sampled_from(["KeywordCaseFilter(case='lower')", "TokenMergeFilter()", "VisibleWhitespaceFilter(spaces=True)", "GobbleFilter(n=1)", "CodeTagFilter()"]),
       st.sampled_from([None, 5, "x"]))
def test_add_filter_instance(lang, f, other):
    pre = ADDF + "import pygments.filters as PF\n"
    same("lexer.Lexer.add_filter", code_pe(pre, f"mk({lang!r})"), code_pe(pre, f"PF.{f}"))
    same("lexer.Lexer.add_filter", code_pe(pre, f"mk({lang!r})"), code_pe(pre, "PF.TokenMergeFilter()"), **({} if other is None else {"zz": other}))


# ---- get_tokens_unprocessed for concrete lexers

CONCRETE = {"lexers.c_cpp.CFamilyLexer": "c", "lexers.c_cpp.CLexer": "c", "lexers.data.JsonLdLexer": "json", "lexers.data.JsonLexer": "json", "lexers.data.JsonBareObjectLexer": "json",
            "lexers.data.YamlLexer": "yaml", "lexers.shell.ShellSessionBaseLexer": "console", "lexers.shell.BashSessionLexer": "console", "lexers.special.OutputLexer": "text",
            "lexers.special.TextLexer": "text", "lexers.css.CssLexer": "css", "lexers.html.HtmlLexer": "html", "lexers.javascript.JavascriptLexer": "js", "lexers.markup.MarkdownLexer": "md",
            "lexers.python.PythonLexer": "python", "lexers.python.Python2Lexer": "python2", "lexers.python.PythonConsoleLexer": "pycon", "lexers.python.PythonTracebackLexer": "pytb",
            "lexers.python.Python2TracebackLexer": "py2tb", "lexers.shell.BashLexer": "bash", "lexers.sql.SqlLexer": "sql", "lexers.diff.DiffLexer": "diff"}


@settings(deadline=None)
@given(st.sampled_from(sorted(CONCRETE)), st.data(), OPT)
def test_get_tokens_unprocessed_concrete(path, data, opts):
    lang = CONCRETE[path]
    t = data.draw(st.one_of(snippet([lang]), text(max_size=30)) if lang in CORPUS else text(max_size=30))
    same(path + ".get_tokens_unprocessed", inst(INST_OVERRIDE.get(path, path), **opts), t)


INST_OVERRIDE = {"lexers.shell.ShellSessionBaseLexer": "lexers.shell.BashSessionLexer", "lexers.c_cpp.CFamilyLexer": "lexers.c_cpp.CLexer"}


def test_each_concrete_once():
    for path, lang in sorted(CONCRETE.items()):
        code = CORPUS[lang][0] if lang in CORPUS else "x = 1\n"
        same(path + ".get_tokens_unprocessed", inst(INST_OVERRIDE.get(path, path)), code)
        same(path + ".get_tokens_unprocessed", inst(path), code)
    for name in sorted(YCB):
        args = ["Name"] + (["Text"] if name == "parse_block_scalar_empty_line" else []) + (["True"] if name in ("save_indent", "set_indent") else [])
        same("lexers.data.YamlLexer." + name, *[code_pe("", a) for a in args])


@settings(deadline=None)
@given(st.sampled_from(["lexers.data.YamlLexer"]), st.one_of(snippet(["yaml"]), text(max_size=20)), st.one_of(st.none(), st.just(PE("None"))))
def test_yaml_unprocessed_ctx(path, t, ctx):
    same("lexers.data.YamlLexer.get_tokens_unprocessed", inst(path), t, ctx)
    same("lexers.data.YamlLexer.get_tokens_unprocessed", inst(path), t, code_pe(CTX, f"Ctx({t!r}, 0)"))
    same("lexers.data.YamlLexer.get_tokens_unprocessed", inst(path), None, code_pe(CTX, f"Ctx({t!r}, min(2, len({t!r})))"))
    same("lexers.data.YamlLexer.get_tokens_unprocessed", inst(path))


@given(st.sampled_from(["lexers.special.TextLexer", "lexers.special.OutputLexer", "lexers.c_cpp.CLexer", "lexers.data.JsonLexer", "lexers.data.JsonLdLexer", "lexers.shell.BashSessionLexer", "lexers.python.PythonLexer"]),
       st.one_of(st.none(), st.integers(), st.just(b"x = 1"), st.just(["a"])))
def test_get_tokens_unprocessed_badtype(path, t):
    same(path + ".get_tokens_unprocessed", inst(path), t)


# ---- RawTokenLexer

def raw_line(draw):
    t = draw(st.sampled_from(["Token.Name", "Token.Text", "Token", "Token.Literal.String.Double", "Token.Name.Foo", "Token.Generic.Output", "Name", "Token.name", "Token..X", "Token.", "", "Token.Name.", "Token.Éa", "Foo.Bar", "Token.Error", "Token.Other"]))
    v = draw(st.one_of(st.sampled_from(["'a'", "\"a\"", "'a\\n'", "'\\x41\\u00e9\\U0001f600'", "'\\101\\7'", "u'x'", "r'\\d'", "'a\\\\b'", "'\\''", "\"'\"", "''", "'\\t\\r\\a\\b\\f\\v'", "'\\0'",
                                         "'\\x4'", "'abc", "abc", "5", "b'x'", "None", "'a' 'b'", "['a']", "''''", "'\\q'", "'é'", "'\\ud800'", "\"\\\"\"", "'\\\n'", "r'\\''", "ur'x'", "'a\tb'", "(1)", "'x' + 'y'", "\"\"\"x\"\"\"", "'\\N{BULLET}'"]),
                       text(max_size=6).map(repr), text(max_size=6).map(repr)))
    sep = draw(st.sampled_from(["\t", "\t", "\t", " ", "", "\t\t", "\t "]))
    return t + sep + v


@st.composite
def raw_text(draw):
    lines = [raw_line(draw) for _ in range(draw(st.integers(0, 5)))]
    nl = draw(st.sampled_from(["\n", "\n", "\r\n", "\n\n"]))
    return nl.join(lines) + draw(st.sampled_from(["", "\n", "\n\n", "  \n"]))


@settings(deadline=None, max_examples=50)
@given(raw_text(), st.sampled_from(["", "none", "gz", "bz2", "zip"]))
def test_rawtoken_lexer(t, comp):
    if comp and not constructs("lexers.special.RawTokenLexer", compress=comp):
        return
    lx = inst("lexers.special.RawTokenLexer", compress=comp) if comp else inst("lexers.special.RawTokenLexer")
    same("lexers.special.RawTokenLexer.get_tokens", lx, t)
    same("lexers.special.RawTokenLexer.get_tokens_unprocessed", lx, t)
    same("lexers.special.RawTokenLexer.get_tokens_unprocessed", lx, t + "\n")


@settings(deadline=None)
@given(raw_text(), st.sampled_from(["gz", "bz2"]), st.sampled_from(["ok", "corrupt", "truncated", "empty", "text"]), st.booleans())
def test_rawtoken_lexer_compressed(t, comp, mode, as_str):
    mod = "gzip" if comp == "gz" else "bz2"
    comp_expr = f"gzip.compress({t!r}.encode('utf-8', 'surrogatepass'), mtime=0)" if comp == "gz" else f"bz2.compress({t!r}.encode('utf-8', 'surrogatepass'))"
    data = {"ok": comp_expr, "corrupt": f"b'garbage' + {comp_expr}[7:]", "truncated": f"{comp_expr}[:-6]", "empty": "b''", "text": repr(t)}[mode]
    if as_str and mode != "text":
        data = f"({data}).decode('latin1')"
    d = code_pe("import gzip, bz2\n", data)
    lx = inst("lexers.special.RawTokenLexer", compress=comp)
    same("lexers.special.RawTokenLexer.get_tokens", lx, d)
    same("lexers.special.RawTokenLexer.get_tokens_unprocessed", lx, code_pe("", repr(t)))


@settings(deadline=None)
@given(st.lists(st.tuples(st.sampled_from(FMT_TOKS), tok_text), max_size=6))
def test_rawtoken_roundtrip(items):
    # what RawTokenFormatter writes, RawTokenLexer reads back
    pe = tokens_pe(items)
    raw = code_pe("", f"b''.join(b'%r\\t%r\\n' % (t, v) for t, v in {pe_src(items)})")
    same("lexers.special.RawTokenLexer.get_tokens", inst("lexers.special.RawTokenLexer"), raw)


# ---- python lexer rules helpers

@given(st.sampled_from(TOKS))
def test_python_rule_helpers(t):
    for p in ("lexers.python.PythonLexer.innerstring_rules", "lexers.python.PythonLexer.fstring_rules", "lexers.python.Python2Lexer.innerstring_rules"):
        same(p, tok(t))


def test_python_rule_helpers_odd():
    same("lexers.python.PythonLexer.innerstring_rules", None)
    same("lexers.python.PythonLexer.fstring_rules", "x")
    same("lexers.python.Python2Lexer.innerstring_rules", 5)
    same("lexers.python.PythonLexer.innerstring_rules")


# ---- YAML callbacks

YCB = {
    "something": ("({t},)", "(lexer, match, context)"), "reset_indent": ("({t},)", ""), "save_indent": ("({t}, {b})", ""), "set_indent": ("({t}, {b})", ""),
    "set_block_scalar_indent": ("({t},)", ""), "parse_block_scalar_empty_line": ("({t}, {t2})", ""), "parse_block_scalar_indent": ("({t},)", ""), "parse_plain_scalar_indent": ("({t},)", ""),
}
YTEXT = ["", " ", "   ", "  a", "\n", "  \n", "\n\n  x", "key: v", " \t", "    text\n  more", "x\n", "   \n   \n", "\t", "a b c", "          ", "  - x"]
YPAT = [r"[ ]*", r" *", r"\n+", r"[^\n]*", r"\s+", r"[ ]+", r"\n[ ]*", r"[ ]*\n", r".*", r"[^ \n]+", r"(?:[ ]*\n)*"]


@settings(deadline=None)
@given(st.sampled_from(sorted(YCB)), tk, tk, st.booleans(), st.sampled_from(YPAT), st.sampled_from(YTEXT), st.integers(0, 3),
       st.integers(-1, 6), st.integers(0, 6), st.lists(st.integers(-1, 5), max_size=3), st.one_of(st.none(), st.integers(0, 6)))
def test_yaml_callbacks(name, t, t2, b, pat, text_, pos, indent, nxt, stack, bsi):
    path = "lexers.data.YamlLexer." + name
    args = [tok(t)] + ([tok(t2)] if name == "parse_block_scalar_empty_line" else []) + ([b] if name in ("save_indent", "set_indent") else [])
    p = same(path, *args)
    if p is None:
        return
    pos = min(pos, len(text_))
    stack = sorted({x for x in stack if -1 <= x < indent})
    m = f"(re.compile({pat!r}).match({text_!r}, {pos}) or re.compile('').match({text_!r}, {pos}))"
    ctx = (f"(lambda c: (setattr(c, 'indent', {indent}), setattr(c, 'next_indent', {nxt}), setattr(c, 'indent_stack', {stack!r}), "
           f"setattr(c, 'block_scalar_indent', {bsi!r}), c)[-1])(Ctx({text_!r}, {pos}))")
    lexer = code_pe(CTX, "__import__('pygments.lexers.data', fromlist=['_']).YamlLexer()")
    c = code_pe(CTX, ctx)
    asrc = f"{t}, " + (f"{t2}, " if name == "parse_block_scalar_empty_line" else "") + (f"{b}, " if name in ("save_indent", "set_indent") else "")
    pre = CTX + "YL = __import__('pygments.lexers.data', fromlist=['_']).YamlLexer\n"
    same("util.html_escape", code_safe(pre, f"(lambda c: (list(YL.{name}({asrc})(None, {m}, c) or []), c))({ctx})"))


@given(st.text(max_size=6), st.integers(0, 8), st.one_of(st.none(), st.lists(st.sampled_from(["root", "a"]), max_size=2)), st.one_of(st.none(), st.integers(0, 8)))
def test_yaml_context(t, pos, stack, end):
    same("lexers.data.YamlLexerContext", t, pos, stack, end)
    same("lexers.data.YamlLexerContext", t, pos)
    same("lexers.data.YamlLexerContext", t)
    same("lexers.data.YamlLexerContext")
    same("util.html_escape", code_pe(CTX, f"Ctx({t!r}, {pos})"))


@given(st.text(max_size=6), st.integers(0, 8), st.one_of(st.none(), st.lists(st.sampled_from(["root", "a"]), max_size=2)), st.one_of(st.none(), st.integers(0, 8)))
def test_lexer_context(t, pos, stack, end):
    same("lexer.LexerContext", t, pos, stack, end)
    same("lexer.LexerContext", t, pos)
