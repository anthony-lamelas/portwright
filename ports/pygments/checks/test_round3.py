import json
import os
from hypothesis import given, settings, strategies as st
from common import *
from fcommon import *
from test_formatters import out_pe

T = I("token")
CMT = [("Comment", "# c\n"), ("Keyword", "if"), ("Name.Class", "Foo"), ("Generic.Emph", "em"), ("Generic.Strong", "st"), ("Generic.Heading", "h"),
       ("String", "'s'"), ("Error", "e"), ("Comment.Preproc", "#x"), ("Keyword.Type", "int")]


def toks_pe(items):
    return PE("[" + ", ".join(f"({tok_src(n)}, {v!r})" for n, v in items) + "]")


@settings(deadline=None, max_examples=60)
@given(st.sampled_from(["formatters.terminal256.Terminal256Formatter", "formatters.terminal256.TerminalTrueColorFormatter"]),
       st.sampled_from(["default", "monokai", "emacs", "friendly", "native", "vim", "colorful", "perldoc", "tango", "zenburn", "xcode", "autumn"]),
       st.lists(st.sampled_from(["nobold", "noitalic", "nounderline"]), unique=True, max_size=3),
       st.lists(st.sampled_from(CMT), min_size=1, max_size=6), st.booleans())
def test_t256_noflags(path, style, flags, items, linenos):
    opts = {f: True for f in flags}
    new(path, style=style, linenos=linenos, **opts).call("format", toks_pe(items), out_pe("O()"))


@settings(deadline=None, max_examples=60)
@given(st.sampled_from(["python", "text", "c", "bash", "css", "yaml", "json"]), st.integers(-1, 9), st.booleans(), st.booleans(),
       st.lists(st.sampled_from(["\t", "a", " ", "\n", "x\ty", "\r\n", "\r", "def f():\n\treturn 1"]), max_size=8))
def test_tabsize(name, ts, snl, ens, parts):
    code = "".join(parts)
    lx = same("lexers.get_lexer_by_name", name, tabsize=ts, stripnl=snl, ensurenl=ens)
    lx.call("get_tokens", code)
    lx.call("get_tokens", "\t\tx\n\t" + code)


EXT = (
    "class L(ExtendedRegexLexer):\n    tokens = {'root': [(r'a', Name, 's1'), (r'.|\\n', Text)],\n"
    "      's1': [(r'b', Keyword), (r'c', Number, '#pop'), (r'.|\\n', String)],\n      's2': [(r'.|\\n', Comment)]}\n"
)


@settings(deadline=None, max_examples=60)
@given(st.text(alphabet="abcx\n", max_size=12), st.integers(0, 4), st.sampled_from([["root", "s1"], ["root", "s2"], ["root", "s1", "s2"], ["s2", "root"], ["root", "s2", "root"], ["s2"]]))
def test_ext_ctx_stack(text, pos, stack):
    lx = code_pe(EXT, "L()")
    ctx = PE(f"{I('lexer')}.LexerContext({text!r}, {pos}, {stack!r})")
    same("lexer.ExtendedRegexLexer.get_tokens_unprocessed", lx, None, ctx)


FILES = ["a.py", "a.pyi", "a.html", "a.htm", "a.h", "a.c", "a.css", "a.json", "a.jsonld", "a.md", "a.markdown", "a.sql", "a.yml", "a.yaml", "a.diff", "a.patch",
         "a.sh", "a.bash", "a.js", "a.txt", "a.pytb", "a.py2tb", "a.xhtml", "a.js.map", "a.tmpl", "a.out", "Makefile", "x.ebuild", "a.cgi", "a.tac", "a.bzl", "a.sage", "BUILD", "a.pyw", "a.rpy", "a.xsl", "a.con", "a.mjs", "a.ipynb", "a.cl"]
DOC2 = ["", "x", "<!DOCTYPE html>\n<html>", "#include <a.h>\nint main(){}\n", "SELECT * FROM t;\n", "#!/usr/bin/python\nprint('x')\n", "{\"a\": 1}\n",
        "--- a\n+++ b\n@@ -1 +1 @@\n-a\n+b\n", "<?xml version='1.0'?>\n<a/>", "# title\n", "def f():\n    pass\n", "print 'x'\n", "$ ls\n", "a: 1\n",
        ">>> 1\n2\n", "Traceback (most recent call last):\n  File \"x\", line 1\n", "#!/bin/bash\necho\n", "body { }\n", "var x = 1;\n"]


def test_guess_for_filename_grid():
    for f in FILES:
        for d in DOC2:
            same("lexers.guess_lexer_for_filename", f, d)
            same("lexers.guess_lexer_for_filename", f, d, stripnl=False)


@given(st.sampled_from(DOC2), st.sampled_from(["utf-8", "utf-16", "latin1", "ascii", "bogus", "", None, "utf-32"]), st.sampled_from(["encoding", "inencoding", "both", "none"]))
def test_guess_bytes(d, enc, how):
    opts = {}
    if how in ("encoding", "both"):
        opts["encoding"] = enc
    if how in ("inencoding", "both"):
        opts["inencoding"] = "utf-8" if how == "both" else enc
    for codec in ("utf-8", "utf-16"):
        try:
            b = d.encode(codec)
        except Exception:
            continue
        same("lexers.guess_lexer", b, **opts)
        same("lexers.guess_lexer_for_filename", "a.py", b, **opts)
        same("lexers.guess_lexer_for_filename", "a.h", b, **opts)


C_PRE = ["#if 0\nint a;\n#endif\n", "#if 0\n#if X\nint a;\n#else\nb\n#endif\nc\n#endif\nint z;\n", "#if 0\n#elif 1\nx\n#endif\n", "#if 0\n#if 1 \\\n  foo\nx\n#endif\n#endif\n",
         "#if 0\n#else\nint q;\n#endif\n", "  #  if 0\n  #endif\n", "#if 0\nfoo\n#endif // end\nint x;\n", "#if 0\n#endif\\\n\n#endif\nint r;\n", "#if 0\n#if 1\n#if 0\n#endif\n#endif\n#endif\n",
         "#if 1\nint a;\n#else\n#endif\n", "#if 0\n", "#if 0\n#elif\n#endif\n"]


@given(st.sampled_from(C_PRE), st.sampled_from(["c", "text"]), st.sampled_from(["", "int f() {\n", "}\n", "x\n"]))
def test_c_if0(code, _l, pre):
    same("lexers.c_cpp.CFamilyLexer.get_tokens_unprocessed", PE(f"{I('lexers.c_cpp')}.CLexer()"), pre + code + pre)
    same("lexers.c_cpp.CLexer.analyse_text", pre + code)
    new("lexers.c_cpp.CFamilyLexer").call("get_tokens_unprocessed", pre + code)


FN = ['attr', 'blackness', 'blend', 'blenda', 'blur', 'brightness', 'calc', 'circle', 'color-mod', 'contrast', 'counter', 'cubic-bezier', 'device-cmyk', 'drop-shadow',
      'ellipse', 'gray', 'grayscale', 'hsl', 'hsla', 'hue', 'hue-rotate', 'hwb', 'image', 'inset', 'invert', 'lightness', 'linear-gradient', 'matrix', 'matrix3d', 'opacity',
      'perspective', 'polygon', 'radial-gradient', 'rect', 'repeating-linear-gradient', 'repeating-radial-gradient', 'rgb', 'rgba', 'rotate', 'rotate3d', 'rotateX', 'rotateY',
      'rotateZ', 'saturate', 'saturation', 'scale', 'scale3d', 'scaleX', 'scaleY', 'scaleZ', 'sepia', 'shade', 'skewX', 'skewY', 'steps', 'tint', 'toggle', 'translate',
      'translate3d', 'translateX', 'translateY', 'translateZ', 'whiteness']


def test_css_functions():
    lx = new("lexers.css.CssLexer")
    for w in FN:
        for t in ("a { b: %s(1) }\n", "a { b: %s }\n", "a { b: x %s(1, 2) y; }\n"):
            lx.call("get_tokens", t % w)
            lx.call("get_tokens", (t % w).upper())


JSONS = ['{"a" /* c */ : 1}', '{"a": /* c */ 1, /* d */ "b" /* e */}', '[1, /* x */ 2 /* y */ ]', '/* a */ [ /* b */ ]', '{"a" // c\n : 1}', '{"a"/* c **/:1}', '["x" /* c * / */]',
         '{"a" /* c', '{"a" /* multi\nline */ : [1 /* z */, 2], /* q */}', '{"a"/*/*/:1}', '["a" /***/ , "b"]', '[/* c */"a"]', '{"k" /* c */ /* d */ : "v"}', '/* only */',
         '{"a": "b" /* c */}', '["a" //x\n]', '{"a\\"" /* */ : tru', '{"a" /* x */\n: 1}', '  {"a" /* c1 */  \n  /* c2 */ : null}']
JOPT = st.fixed_dictionaries({}, optional={"stripnl": st.booleans(), "ensurenl": st.booleans(), "tabsize": st.integers(0, 3), "stripall": st.booleans()})


@settings(deadline=None, max_examples=80)
@given(st.sampled_from(["lexers.data.JsonLexer", "lexers.data.JsonLdLexer", "lexers.data.JsonBareObjectLexer"]),
       st.one_of(st.sampled_from(JSONS), st.lists(st.sampled_from(['{', '}', '[', ']', '"a"', ':', ',', '/*', '*/', ' c ', '//', '\n', '1', 'true', '"', '\\', ' ', '1.5e3', '-', '\u00e9', '"@id"']), max_size=14).map("".join)), JOPT)
def test_json_direct(path, code, opts):
    lx = new(path, **opts)
    lx.call("get_tokens_unprocessed", code)
    lx.call("get_tokens", code)
    lx.call("get_tokens_unprocessed", code + "\n" + code)


@settings(deadline=None, max_examples=80)
@given(st.one_of(st.sampled_from(CORPUS.get("yaml", [""])), st.lists(st.sampled_from(["a: 1\n", "- x\n", "  - y\n", "k: |\n  t\n", "? a\n: b\n", "'q': \"d\"\n", "---\n", "...\n", "# c\n", "{a: [1, 2]}\n", "!!str x\n", "&a b\n", "*a\n", "k: >\n   f\n\n  g\n", "\t\n", "x: y # z\n", "  z: 1\n"]), max_size=8).map("".join)), JOPT)
def test_yaml_direct(code, opts):
    lx = new("lexers.data.YamlLexer", **opts)
    lx.call("get_tokens_unprocessed", code)
    lx.call("get_tokens", code)


@settings(deadline=None, max_examples=60)
@given(st.one_of(st.sampled_from(CORPUS.get("json", ["{}"])), st.sampled_from(JSONS)))
def test_json_via_formatter(code):
    same("highlight", code, PE(f"{I('lexers.data')}.JsonLexer()"), PE(f"{I('formatters.html')}.HtmlFormatter()"))
    same("lex", code, PE(f"{I('lexers.data')}.JsonLexer()"))
    same("highlight", code, PE(f"{I('lexers.data')}.YamlLexer()"), PE(f"{I('formatters.html')}.HtmlFormatter()"))
    same("lex", code, PE(f"{I('lexers.data')}.YamlLexer()"))


def test_python_aliases():
    for a in ['python', 'py', 'sage', 'python3', 'py3', 'bazel', 'starlark', 'pyi', 'PY', 'Python', 'python2', 'py2', 'pycon', 'pytb', 'py3tb', 'python3tb', 'py2tb', 'python2tb', 'pypy', 'cpython', 'jython', 'pyp', 'sage-session']:
        same("lexers.get_lexer_by_name", a)
        same("lexers.find_lexer_class_by_name", a)
    for fn in ["a.py", "a.pyi", "a.sage", "BUILD", "a.bzl", "a.pyw", "a.jy", "SConstruct", "a.sc", "x.tac", "a.gyp", "a.gypi", "a.wsgi", "a.rpy", "a.pyx", "WORKSPACE", "a.py2", "a.PY", "BUCK", "BUILD.bazel", "a.star", "a.cpy", "a.xpy"]:
        same("lexers.get_lexer_for_filename", fn)
        same("lexers.find_lexer_class_for_filename", fn)
    for m in ["text/x-python", "application/x-python", "text/x-python3", "application/x-python3", "text/x-python2", "application/x-python2", "x/y"]:
        same("lexers.get_lexer_for_mimetype", m)


PFX = ["", "r", "R", "u", "U", "b", "B", "f", "F", "rb", "Rb", "bR", "BR", "ur", "uR", "Ur", "rf", "fr", "Rf", "fR", "RF", "rt", "tr", "t", "T", "Rt", "tR", "br", "rB", "rU", "Br", "bU"]
QUO = ["'''", '"""', "'", '"']
BODY = ["x", "a\\nb", "{y}", "{{z}}", "\\{q}", "{a!r:>{w}}", "\n", "%s %d", "\\x41\\u00e9", "{", "}", "é", "\\\n", "{x:{y}}", "\\N{DASH}"]


@settings(deadline=None, max_examples=150)
@given(st.sampled_from(PFX), st.sampled_from(QUO), st.lists(st.sampled_from(BODY), max_size=4).map("".join), st.booleans(), st.sampled_from(["PythonLexer", "Python2Lexer"]))
def test_py_prefixes(p, q, b, close, cls):
    code = f"x = {p}{q}{b}{q if close else ''}\nz = 1\n"
    lx = new(f"lexers.python.{cls}", **({"python3": True} if False else {}))
    lx.call("get_tokens_unprocessed", code)
    lx.call("get_tokens_unprocessed", f"{p}{q}{b}{q}")


def test_py_prefixes_exhaustive():
    lx = new("lexers.python.PythonLexer")
    l2 = new("lexers.python.Python2Lexer")
    for p in PFX:
        for q in QUO:
            for b in ["x", "{y!r}", "a\\n{{}}", "\n{x}\n"]:
                code = f"{p}{q}{b}{q}\n"
                lx.call("get_tokens_unprocessed", code)
                l2.call("get_tokens_unprocessed", code)
                lx.call("get_tokens_unprocessed", f"{p}{q}{b}")


VENV = ["(venv) $ ls\nout\n", "(venv)$ ls\n", "(a b)  \t$ x\n", "(v)\n$ ls\n", "()  $ x\n", "(venv) # root\n", "(venv) user@host:~$ ls\nfile\n", "(venv)    \n", "(venv)\n",
        "(e) > x\n", "(e) $ a \\\nb\n", "(base) % echo\n", "(a)(b) $ x\n", " (a) $ x\n", "(venv) PS> dir\n", "(venv) C:\\> dir\n", "(venv)\t$ x\nout\n(w) $ y\n", "(x) >>> 1\n"]


@given(st.sampled_from(["shell.BashSessionLexer", "python.PythonConsoleLexer", "shell.ShellSessionBaseLexer"]), st.sampled_from(VENV), st.sampled_from(["", "$ pre\n"]))
def test_venv(path, code, pre):
    if path.endswith("ShellSessionBaseLexer"):
        same("lexers.shell.ShellSessionBaseLexer.get_tokens_unprocessed", PE(f"{I('lexers.shell')}.BashSessionLexer()"), pre + code)
    else:
        new("lexers." + path).call("get_tokens_unprocessed", pre + code)
    same("lexers.get_lexer_by_name", "console").call("get_tokens_unprocessed", pre + code)
    same("lexers.get_lexer_by_name", "pwsh-session") if False else None


@settings(deadline=None, max_examples=60)
@given(st.sampled_from(["", "L", "a&b", "x-y"]), st.sampled_from(["", "line", "lnk"]), st.sampled_from([False, True, 1, "table", "inline", 0]),
       st.sampled_from(["a = 1\nb = 2\n\nc\n", "x", "", "\n\n", "a\nb\nc\nd\ne\n"]), st.integers(0, 12), st.sampled_from([False, True]), st.sampled_from(["", "hl"]))
def test_lineanchors_nolinenos(la, ls, ln, code, start, anchorlinenos, noclasses):
    opts = dict(lineanchors=la, linespans=ls, linenos=ln, linenostart=start, anchorlinenos=anchorlinenos, noclasses=bool(noclasses))
    same("highlight", code, PE(f"{I('lexers.python')}.PythonLexer()"), PE(f"{I('formatters.html')}.HtmlFormatter(**{opts!r})"))
    toks = PE(f"list({I('lexers.python')}.PythonLexer().get_tokens({code!r}))")
    new("formatters.html.HtmlFormatter", **opts).call("format_unencoded", toks, out_pe("O()"))
