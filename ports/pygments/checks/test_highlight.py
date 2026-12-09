from hypothesis import given, settings, strategies as st
from fcommon import *
from test_formatters import out_pe, HTML_OPTS, TERM_OPTS, T256_OPTS, opts_strategy

LANGS = {"python": "python", "c": "c", "css": "css", "json": "json", "diff": "diff", "sql": "sql", "bash": "bash", "yaml": "yaml", "html": "html", "js": "javascript",
         "md": "markdown", "console": "console", "text": "text", "pycon": "pycon", "pytb": "pytb"}
FORMATTERS = {
    "formatters.html.HtmlFormatter": HTML_OPTS, "formatters.terminal.TerminalFormatter": TERM_OPTS, "formatters.terminal256.Terminal256Formatter": T256_OPTS,
    "formatters.terminal256.TerminalTrueColorFormatter": T256_OPTS, "formatters.other.NullFormatter": opts_strategy({}, {}),
    "formatters.other.RawTokenFormatter": st.fixed_dictionaries({}, optional={"error_color": st.sampled_from([None, "red"]), "compress": st.sampled_from(["", "bz2"])}),
    "formatters.other.TestcaseFormatter": opts_strategy({}, {}),
}


@settings(deadline=None, max_examples=50)
@given(st.sampled_from(sorted(LANGS)), st.sampled_from(sorted(FORMATTERS)), st.data())
def test_highlight(lang, fpath, data):
    code = data.draw(snippet([lang], max_len=300) if lang in CORPUS else st.just("x = 1\n"))
    opts = data.draw(FORMATTERS[fpath])
    opts = {k: v for k, v in opts.items() if k not in ("cssfile", "tagsfile")}
    lx = PE(f"{I('lexers')}.get_lexer_by_name({LANGS[lang]!r})")
    if not constructs(fpath, **opts):
        return
    f = inst(fpath, **opts)
    same("highlight", code, lx, f)
    if data.draw(st.booleans()):
        kind = "OB()" if fpath.endswith("RawTokenFormatter") or opts.get("encoding") or opts.get("outencoding") else "O()"
        same("highlight", code, lx, f, out_pe(kind))
    if data.draw(st.booleans()):
        same("format", PE(f"{I('lexers')}.get_lexer_by_name({LANGS[lang]!r}).get_tokens({code!r})"), f)


@given(st.sampled_from(sorted(LANGS)), st.data())
def test_lex(lang, data):
    code = data.draw(snippet([lang]) if lang in CORPUS else st.just("x = 1\n"))
    same("lex", code, PE(f"{I('lexers')}.get_lexer_by_name({LANGS[lang]!r})"))
    same("lex", code, PE(f"{I('lexers')}.get_lexer_by_name({LANGS[lang]!r}, stripall=True, ensurenl=False)"))


@given(st.one_of(st.none(), st.integers(), st.just(b"x = 1"), text(max_size=8)))
def test_lex_inputs(code):
    same("lex", code, PE(f"{I('lexers')}.PythonLexer()"))
    same("highlight", code, PE(f"{I('lexers')}.PythonLexer()"), PE(f"{I('formatters.other')}.NullFormatter()"))


@given(st.data())
def test_highlight_bad_args(data):
    lx = PE(f"{I('lexers')}.PythonLexer()")
    fm = PE(f"{I('formatters.other')}.NullFormatter()")
    same("highlight", "x", lx, PE("object()"))
    same("highlight", "x", PE("object()"), fm)
    same("highlight", "x", PE(f"{I('lexers')}.PythonLexer"), fm)
    same("highlight", "x", lx, PE(f"{I('formatters.other')}.NullFormatter"))
    same("highlight", "x", lx, fm, PE("object()"))
    same("highlight", "x", lx, fm, PE("None"))
    same("highlight", "x", lx, fm, "")
    same("highlight", "x", lx, fm, 0)
    same("highlight", "x\n", lx, fm, out_pe("O()"))
    same("highlight", "x\n", lx, PE(f"{I('formatters.other')}.NullFormatter(encoding='utf-8')"), out_pe("OB()"))
    same("highlight", "x\n", lx, PE(f"{I('formatters.other')}.NullFormatter(encoding='utf-8')"))
    same("format", [(PE("1").source, "x")], fm)
    same("format", PE("[(Token.Text, 'a'), (Token.Name,)]"), fm) if False else None
    same("format", PE("5"), fm)
    same("format", PE("[1]"), fm)
    same("format", PE("[('a', 'b')]"), fm)
    same("format", PE("None"), fm)
