from hypothesis import given, settings, strategies as st
from fcommon import *

OUT_CLASSES = '''
import tempfile, os
class OF(io.StringIO):
    def __init__(self, pre=None, cssname='x.css'):
        super().__init__()
        self.td = tempfile.TemporaryDirectory()
        self.name = self.td.name + '/out.html'
        self.cssname = cssname
        if pre is not None:
            with open(self.td.name + '/x.css', 'w', encoding='utf-8', errors='surrogatepass') as f: f.write(pre)
    def __repr__(self):
        p = self.td.name + '/' + self.cssname
        css = open(p, encoding='utf-8', errors='backslashreplace').read() if os.path.exists(p) else None
        return 'OF' + repr(self.getvalue()) + repr(css)
class ON(io.StringIO):
    name = '<fdopen>'
class OFB(io.BytesIO):
    def __init__(self):
        super().__init__()
        self.name = '/nonexistent-dir-xyz/out.html'
class OBW(io.BytesIO):
    def __repr__(self): return 'OBW' + repr(self.getvalue())
class OBad:
    def write(self, s): raise ValueError('boom')
class ONone:
    def write(self, s): return None
    def flush(self): pass
    def __repr__(self): return 'ONone'
'''


def out_pe(kind):
    return code_pe(OUT_CLASSES + OUTF, kind)


@st.composite
def outfile(draw, binary=None):
    if binary is None:
        binary = draw(st.booleans())
    return out_pe("OB()" if binary else "O()")


STYLE_OPT = st.one_of(style_name, style_name, st.sampled_from(["nonexistent", "", "default "]),
                      style_name.map(lambda n: PE(f"__import__('pygments.styles', fromlist=['_']).get_style_by_name({n!r})")))
ENC = st.sampled_from([None, None, "", "utf-8", "ascii", "latin1", "guess", "chardet", "utf-16", "cp1252", "nonexistent-codec"])

BASE = {
    "style": STYLE_OPT, "full": mixed_bool(), "title": text_opt(), "encoding": ENC, "outencoding": ENC,
}


CLEAN_BASE = {
    "style": style_name, "full": st.booleans(), "title": st.sampled_from(["", "T", "a<b"]) | text(max_size=5),
    "encoding": st.sampled_from([None, "utf-8", "ascii", "latin1", "utf-16"]), "outencoding": st.sampled_from([None, "utf-8", "latin1"]),
}


def opts_strategy(extra, clean=None):
    noisy = st.fixed_dictionaries({}, optional={**BASE, **extra})
    if clean is None:
        return noisy
    ok = st.fixed_dictionaries({}, optional={**CLEAN_BASE, **clean})
    return st.one_of(ok, ok, ok, noisy)


HTML_CLEAN = {
    "nowrap": st.booleans(), "noclasses": st.booleans(), "classprefix": st.sampled_from(["", "pre-", "x"]), "cssclass": st.sampled_from(["highlight", "c", "a b"]),
    "cssstyles": st.sampled_from(["", "color: red"]), "prestyles": st.sampled_from(["", "margin:0"]), "filename": st.sampled_from(["", "f.py"]),
    "tagurlformat": st.just(""), "wrapcode": st.booleans(), "debug_token_types": st.booleans(),
    "linenos": st.sampled_from([False, True, "inline", "table"]), "linenostart": st.integers(-3, 20), "linenostep": st.integers(0, 5),
    "linenospecial": st.integers(0, 5), "nobackground": st.booleans(), "lineseparator": st.sampled_from(["\n", "", "<br>", "\r\n"]),
    "lineanchors": st.sampled_from(["", "L", "a&b"]), "linespans": st.sampled_from(["", "line"]), "anchorlinenos": st.booleans(),
    "hl_lines": st.lists(st.integers(-1, 8), max_size=4),
}
HTML_OPTS = opts_strategy({
    "nowrap": mixed_bool(), "noclasses": mixed_bool(), "classprefix": text_opt(), "cssclass": text_opt(), "cssstyles": text_opt(),
    "prestyles": text_opt(), "cssfile": st.sampled_from(["", None, "x.css"]), "noclobber_cssfile": mixed_bool(),
    "tagsfile": st.sampled_from(["", None, "tags", "x"]), "tagurlformat": text_opt(), "filename": text_opt(),
    "wrapcode": mixed_bool(), "debug_token_types": mixed_bool(),
    "linenos": st.sampled_from([False, True, "inline", "table", "", 0, 1, None, "no", "yes"]),
    "linenostart": small_int_opt(), "linenostep": small_int_opt(), "linenospecial": small_int_opt(),
    "nobackground": mixed_bool(), "lineseparator": st.sampled_from(["\n", "", "<br>", "\r\n", "&", None, "\\n"]),
    "lineanchors": text_opt(), "linespans": text_opt(), "anchorlinenos": mixed_bool(),
    "hl_lines": st.one_of(st.lists(st.one_of(st.integers(-2, 12), st.sampled_from(["1", "x", "3", " 2"])), max_size=5),
                          st.sampled_from(["1 3", "2 x 4", "", (1, 2), 5, None])),
    "bogus": st.integers(),
}, HTML_CLEAN)


def html_fast(o):
    # keep the common case plausible: no encodings / full most of the time
    return o


@settings(deadline=None, max_examples=50)
@given(HTML_OPTS, token_stream(), outfile())
def test_html_format(opts, toks, out):
    if opts.get("cssfile"):
        opts = {k: v for k, v in opts.items() if k not in ("tagsfile",)}
    if not constructs("formatters.html.HtmlFormatter", **opts):
        return
    same("formatter.Formatter.format", inst("formatters.html.HtmlFormatter", **opts), toks, out)


@settings(deadline=None, max_examples=50)
@given(HTML_OPTS, token_stream(), st.sampled_from(["O()", "OB()", "ONone()", "OBad()", "ON()"]))
def test_html_format_unencoded(opts, toks, kind):
    opts = {k: v for k, v in opts.items() if k not in ("tagsfile", "cssfile")}
    fmt = new("formatters.html.HtmlFormatter", **opts)
    fmt.call("format_unencoded", toks, out_pe(kind))


@settings(deadline=None, max_examples=50)
@given(st.fixed_dictionaries({"full": st.just(True)}, optional={
    "style": STYLE_OPT, "title": text_opt(), "encoding": st.sampled_from([None, "utf-8"]), "nowrap": mixed_bool(),
    "noclasses": st.booleans(), "linenos": st.sampled_from([False, True, "inline"]), "nobackground": st.booleans(),
    "cssclass": text_opt(), "noclobber_cssfile": st.booleans(),
}), st.sampled_from(["x.css", "", "x.css"]), st.one_of(st.none(), text(max_size=20)), st.sampled_from(["OF", "ON", "OFB"]),
    token_stream(), st.booleans())
def test_html_cssfile(opts, css, pre, kind, toks, binary):
    opts = dict(opts, cssfile=css)
    fmt = new("formatters.html.HtmlFormatter", **opts)
    if kind == "OF":
        out = code_pe(OUT_CLASSES + OUTF, f"OF({pre!r}, {css!r})")
    else:
        out = code_pe(OUT_CLASSES + OUTF, kind + "()")
    fmt.call("format_unencoded", toks, out)


@settings(deadline=None, max_examples=50)
@given(HTML_OPTS, st.one_of(st.none(), text_opt(), st.sampled_from(["body", ".x", "#id", "", "div.hl pre", "a, b"]), st.integers(), st.lists(st.sampled_from(["a", "b"]), max_size=2)))
def test_html_style_defs(opts, arg):
    opts = {k: v for k, v in opts.items() if k not in ("tagsfile", "cssfile")}
    fmt = new("formatters.html.HtmlFormatter", **opts)
    fmt.call("get_style_defs", arg)
    fmt.call("get_style_defs")
    fmt.call("get_token_style_defs", arg)
    fmt.call("get_token_style_defs")
    fmt.call("get_background_style_defs", arg)
    fmt.call("get_background_style_defs")
    fmt.call("get_linenos_style_defs")
    fmt.call("get_css_prefix", arg)
    fmt.call("get_css_prefix", None)
    fmt.call("get_css_prefix", "")


@settings(deadline=None, max_examples=50)
@given(HTML_OPTS, st.lists(st.tuples(st.sampled_from([0, 1, 2]), tok_text), max_size=6))
def test_html_wrap(opts, parts):
    opts = {k: v for k, v in opts.items() if k not in ("tagsfile", "cssfile")}
    fmt = new("formatters.html.HtmlFormatter", **opts)
    fmt.call("wrap", PE(f"iter({parts!r})"))
    fmt.call("wrap", PE(f"{parts!r}"))


@given(st.one_of(st.sampled_from(["#fff", "#FFF", "#ffffff", "ansired", "", "#abc", "#abcdef", "#123456", "var(--x)", "transparent", "#12", "#ansired", "aabbcc", "AABBCC", "ababab", "calc(1)", "abcdef", "ı", "ß"]),
                 text(max_size=8), text(max_size=8), text(max_size=8), st.none()))
def test_webify(c):
    same("formatters.html.webify", c)


@given(st.sampled_from(["#fff", "#FFF", "#ffffff", "ansired", "", "abc", "var(--x)", "#ansigreen"]))
def test_webify2(c):
    same("formatters.html.webify", c)


# ---------------- other formatters

@settings(deadline=None, max_examples=50)
@given(opts_strategy({}, {}), token_stream(), outfile())
def test_null_format(opts, toks, out):
    new("formatters.other.NullFormatter", **opts).call("format", toks, out)


@settings(deadline=None, max_examples=50)
@given(opts_strategy({}), token_stream(), st.booleans())
def test_null_highlight(opts, toks, _):
    o = {k: v for k, v in opts.items() if not isinstance(v, PE)}
    if constructs("formatters.other.NullFormatter", **o):
        same("format", toks, inst("formatters.other.NullFormatter", **o))


RAW_OPTS = st.one_of(st.fixed_dictionaries({}, optional={
    "compress": st.sampled_from(["", "none", "gz", "bz2"]),
    "error_color": st.sampled_from([None, True, "red", "blue", "", "brightgreen", "bold", "white", "gray", "underline"]),
    "encoding": st.sampled_from([None, "utf-8"]), "style": style_name,
}), st.fixed_dictionaries({}, optional={
    "compress": st.sampled_from(["", "none", "gz", "bz2", "gz", "bz2", "zip", None, "GZ"]),
    "error_color": st.sampled_from([None, True, "red", "blue", "", "brightgreen", "nonexistent", "bold", "*red*", False, "white"]),
    "encoding": ENC, "style": style_name,
}))


@st.composite
def raw_out(draw):
    kind = draw(st.sampled_from(["OB()", "OB()", "O()", "OBW()", "OG()", "OBad()", "ONone()"]))
    return code_pe(OUT_CLASSES + OUTF + (
        "import gzip\nclass OG(io.BytesIO):\n    def __repr__(self):\n        try: return 'OG' + repr(gzip.decompress(self.getvalue()))\n"
        "        except Exception as e: return 'OGbad' + type(e).__name__\n"), kind)


@settings(deadline=None, max_examples=50)
@given(RAW_OPTS, token_stream(), raw_out())
def test_raw_format(opts, toks, out):
    new("formatters.other.RawTokenFormatter", **opts).call("format", toks, out)


@settings(deadline=None)
@given(RAW_OPTS.map(lambda o: {k: v for k, v in o.items() if k != "compress" or v not in ("gz",)}), token_stream())
def test_raw_via_format(opts, toks):
    opts = {k: v for k, v in opts.items() if k != "encoding"}
    if constructs("formatters.other.RawTokenFormatter", **opts):
        same("format", toks, inst("formatters.other.RawTokenFormatter", **opts))


@settings(deadline=None, max_examples=50)
@given(token_items(), st.sampled_from(["str", "bytes"]))
def test_raw_repr_exact(items, _):
    # repr of any str: quotes, escapes, non-printables, surrogates
    same("format", tokens_pe(items), inst("formatters.other.RawTokenFormatter"))


@given(st.lists(st.tuples(st.sampled_from(FMT_TOKS), st.text(alphabet=st.characters(codec="utf-8", categories=["Cc", "Cf", "Zs", "Zl", "Co", "Mn", "Lu", "Nd", "So"]) | st.sampled_from(["'", '"', "\\", "\ud800", "\U0010ffff", "\x7f", "\x85", "\xa0", " ", "﻿", "͸", "\U000e0001"]), max_size=6)), max_size=6))
def test_raw_repr_unicode(items):
    same("format", tokens_pe(items), inst("formatters.other.RawTokenFormatter"))
    same("format", tokens_pe(items), inst("formatters.other.TestcaseFormatter"))


@settings(deadline=None, max_examples=50)
@given(opts_strategy({}, {}), token_stream(), outfile())
def test_testcase(opts, toks, out):
    new("formatters.other.TestcaseFormatter", **opts).call("format", toks, out)


@settings(deadline=None, max_examples=50)
@given(st.sampled_from([None, "utf-8", "ascii", "latin1", ""]), token_stream())
def test_testcase_highlight(enc, toks):
    o = {} if enc is None else {"encoding": enc}
    if constructs("formatters.other.TestcaseFormatter", **o):
        same("format", toks, inst("formatters.other.TestcaseFormatter", **o))


# ---------------- terminal

TERM_OPTS = opts_strategy({
    "bg": st.sampled_from(["light", "dark", "", "x", None, "DARK"]),
    "colorscheme": st.sampled_from([None, {}, PE(f"{{{I('token')}.Token: ('', ''), {I('token')}.Keyword: ('red', 'brightred'), {I('token')}.String: ('_blue_', '*green*'), {I('token')}.Comment: ('**', '+cyan+')}}"),
                                    PE(f"{{{I('token')}.Token: ('gray', 'white')}}"), PE(f"{{{I('token')}.Keyword: ('red', 'blue')}}"),
                                    PE(f"{{{I('token')}.Token: ('nocolor', 'x')}}")]),
    "linenos": mixed_bool(),
}, {"bg": st.sampled_from(["light", "dark"]), "linenos": st.booleans(), "colorscheme": st.sampled_from([None, None, {}])})


@settings(deadline=None, max_examples=50)
@given(TERM_OPTS, token_stream(), outfile())
def test_terminal_format(opts, toks, out):
    new("formatters.terminal.TerminalFormatter", **opts).call("format", toks, out)


@settings(deadline=None, max_examples=50)
@given(TERM_OPTS, token_stream(), st.sampled_from(["O()", "OB()", "OBad()", "ONone()"]))
def test_terminal_unencoded(opts, toks, kind):
    f = new("formatters.terminal.TerminalFormatter", **opts)
    f.call("format_unencoded", toks, out_pe(kind))


@settings(deadline=None, max_examples=50)
@given(TERM_OPTS, token_stream())
def test_terminal_twice(opts, toks):
    # the line counter persists across calls
    f = same("formatters.terminal.TerminalFormatter", **opts)
    if f is None:
        return
    o = out_pe("O()")
    f.call("format_unencoded", toks, o)
    f.call("format_unencoded", toks, o)
    f.call("get_style_defs")
    f.call("get_style_defs", "x")
    same("formatter.Formatter.get_style_defs", inst("formatters.terminal.TerminalFormatter", **opts), "a")


T256_OPTS = opts_strategy({
    "linenos": mixed_bool(), "nobold": st.just(1), "nounderline": st.just(0), "noitalic": st.just(None),
}, {"linenos": st.booleans(), "nobold": st.just(1), "nounderline": st.just(0), "noitalic": st.just(None)})


@settings(deadline=None, max_examples=50)
@given(T256_OPTS, token_stream(), outfile())
def test_t256_format(opts, toks, out):
    new("formatters.terminal256.Terminal256Formatter", **opts).call("format", toks, out)


@settings(deadline=None, max_examples=50)
@given(T256_OPTS, token_stream(), outfile())
def test_t256_true(opts, toks, out):
    new("formatters.terminal256.TerminalTrueColorFormatter", **opts).call("format", toks, out)


@settings(deadline=None, max_examples=50)
@given(T256_OPTS, token_stream(), st.sampled_from(["O()", "OB()", "OBad()", "ONone()"]), st.booleans())
def test_t256_unencoded(opts, toks, kind, tc):
    cls = "TerminalTrueColorFormatter" if tc else "Terminal256Formatter"
    if tc and kind != "ONone()":
        kind = "O()"
    f = new("formatters.terminal256." + cls, **opts)
    f.call("format_unencoded", toks, out_pe(kind))
    f.call("format_unencoded", toks, out_pe(kind))


@settings(deadline=None)
@given(T256_OPTS, token_stream())
def test_t256_attrs(opts, toks):
    for cls in ("Terminal256Formatter", "TerminalTrueColorFormatter"):
        f = new("formatters.terminal256." + cls, **opts)
        f.get("style_string")
        f.get("xterm_colors") if cls == "Terminal256Formatter" else None


ESC_COLORS = st.one_of(st.none(), st.integers(0, 255), st.integers(-3, 300), st.sampled_from(["ansired", "ansibrightblack", "ansiwhite", "ansigray", "ansiblack", "ansibrightcyan", "ansiyellow", "ansiblue", "ansimagenta", "ansigreen", "ansicyan", "ansibrightmagenta", "ansibrightyellow", "ansibrightblue", "ansibrightgreen", "ansibrightred", "bogus", ""]))
RGB = st.one_of(st.none(), st.just(()), st.tuples(st.integers(0, 255), st.integers(0, 255), st.integers(0, 255)), st.tuples(st.integers(0, 255), st.integers(0, 255)),
                st.lists(st.integers(0, 255), min_size=3, max_size=3), st.integers(0, 3), st.tuples(st.integers(-1, 300), st.integers(0, 255), st.integers(0, 255)))
BOOL = st.sampled_from([True, False, 0, 1, None, "x", ""])


@given(ESC_COLORS, ESC_COLORS, BOOL, BOOL, BOOL)
def test_escape_sequence(fg, bg, b, u, i):
    e = new("formatters.terminal256.EscapeSequence", fg, bg, b, u, i)
    e.call("color_string")
    e.call("reset_string")


@given(RGB, RGB, BOOL, BOOL, BOOL)
def test_escape_true(fg, bg, b, u, i):
    e = new("formatters.terminal256.EscapeSequence", fg, bg, b, u, i)
    e.call("true_color_string")
    e.call("reset_string")
    e2 = new("formatters.terminal256.EscapeSequence", fg=fg, bg=bg, bold=b)
    e2.call("true_color_string")


def test_escape_defaults():
    e = new("formatters.terminal256.EscapeSequence")
    e.call("color_string"); e.call("true_color_string"); e.call("reset_string")
    same("formatters.terminal256.EscapeSequence.escape", e.get("__class__") if False else PE(f"{I('formatters.terminal256')}.EscapeSequence()"), [])


@given(st.lists(st.one_of(st.sampled_from(["01", "38", "5", "0", ""]), text(max_size=3), st.integers(0, 3)), max_size=6) | st.sampled_from([(), "ab", ("1",), None, 5]))
def test_escape_escape(attrs):
    same("formatters.terminal256.EscapeSequence.escape", PE(f"{I('formatters.terminal256')}.EscapeSequence()"), attrs)


# ---------------- registry

ALIASES_F = ["html", "HTML", "text", "null", "raw", "tokens", "testcase", "terminal", "console", "terminal256", "console256", "256", "terminal16m",
             "console16m", "16m", "bbcode", "bb", "rtf", "latex", "tex", "svg", "irc", "IRC", "groff", "pango", "img", "png", "jpg", "gif", "bmp",
             "nonexistent", "", "Html", "ſvg", " html"]


@given(st.sampled_from(ALIASES_F), opts_strategy({"bg": st.sampled_from(["light", "dark"])}))
def test_get_formatter_by_name(alias, opts):
    same("formatters.get_formatter_by_name", alias, **{k: v for k, v in opts.items() if k in ("style", "full", "title", "encoding", "bg")})
    same("formatters.get_formatter_by_name", alias)


@given(st.sampled_from(ALIASES_F + [None, 5, b"html"]))
def test_find_formatter_class(alias):
    same("formatters.find_formatter_class", alias)


@given(st.sampled_from(["a.html", "x/y.htm", "a.txt", "a.raw", "a.tex", "a.rtf", "a.svg", "a.png", "a.jpg", "a.jpeg", "a.gif", "a.bmp", "a.1", "a.man",
                        "a.pdf", "", "a.HTML", "dir/", "a.", ".html", "a.unknown", "a.bb", "a.tokens", "a.irc", "a.pango"]), st.booleans())
def test_formatter_for_filename(fn, withopt):
    same("formatters.get_formatter_for_filename", fn, **({"style": "monokai"} if withopt else {}))


@given(st.sampled_from([None, 5, b"a.html"]))
def test_formatter_for_filename_bad(fn):
    same("formatters.get_formatter_for_filename", fn)


def test_all_formatters():
    same("formatters.get_all_formatters")


# ---------------- base Formatter and caller subclasses

FMT_SUB = '''
class F1(Formatter):
    name = 'F1'; aliases = ['f1']
    def format(self, tokensource, outfile):
        for t, v in tokensource:
            outfile.write('%s=%s;' % (t, v))
class F2(Formatter):
    def format_unencoded(self, tokensource, outfile):
        outfile.write(repr(list(tokensource)))
    def get_style_defs(self, arg=''):
        return 'defs:' + arg
class F3(F2):
    def __init__(self, **options):
        Formatter.__init__(self, **options)
        self.extra = options.get('extra', 1)
'''


@settings(deadline=None, max_examples=50)
@given(opts_strategy({"extra": st.integers()}), st.sampled_from(["F1", "F2", "F3", "Formatter"]), token_stream(), outfile())
def test_formatter_base(opts, cls, toks, out):
    o = {k: v for k, v in opts.items() if not isinstance(v, PE)}
    if not constructs("formatter.Formatter", **o):
        return
    f = code_pe(FMT_SUB, f"{cls}(**{o!r})")
    same("formatter.Formatter.format", f, toks, out)
    same("formatter.Formatter.get_style_defs", f)
    same("formatter.Formatter.get_style_defs", f, "arg")
    same("format", toks, f)
    same("highlight", "x = 1\n", PE(f"{I('lexers')}.PythonLexer()"), f)


@given(opts_strategy({}))
def test_formatter_construct(opts):
    same("formatter.Formatter", **opts)


@given(st.sampled_from(["F1", "F2"]), token_stream(), st.sampled_from(["O()", "OBad()", "ONone()", "OB()"]))
def test_format_outfile(cls, toks, kind):
    f = code_pe(FMT_SUB, f"{cls}()")
    same("format", toks, f, out_pe(kind))
    same("highlight", "a b\n", PE(f"{I('lexers')}.TextLexer()"), f, out_pe(kind))


def test_format_class_mistake():
    same("format", [], PE(f"{I('formatters.html')}.HtmlFormatter"))
    same("format", [], PE(f"{I('formatters.other')}.NullFormatter"), out_pe("O()"))
    same("lex", "x", PE(f"{I('lexers.python')}.PythonLexer"))
    same("lex", "x", PE(f"{I('lexer')}.RegexLexer"))
    same("lex", "x", PE("object()"))
    same("lex", 5, PE(f"{I('lexers.python')}.PythonLexer()"))
    same("format", 5, PE(f"{I('formatters.other')}.NullFormatter()"))
