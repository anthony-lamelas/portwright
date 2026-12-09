"""Exhaustive static-data checks: every word, alias, symbol, style the original knows, written down from the original."""
import json
import os

import pytest
from hypothesis import given, settings, strategies as st

from fcommon import *
from lexgen import lex_text
from test_formatters import out_pe

DATA = os.path.join(HERE, "corpus")
WORDS = json.load(open(os.path.join(DATA, "words.json"), encoding="utf-8"))
REG = json.load(open(os.path.join(DATA, "registry.json"), encoding="utf-8"))
SYMS = json.load(open(os.path.join(DATA, "symbols.json"), encoding="utf-8"))

MODS = {"CLexer": "c_cpp", "CFamilyLexer": "c_cpp", "CssLexer": "css", "PythonLexer": "python", "Python2Lexer": "python", "SqlLexer": "sql"}
WRAP = {
    "CssLexer": ["{w}\n", "a {{ {w}: 1; }}\n", "a {{ b: {w}; }}\n", "a {{ b: {w} !important }}\n", "@{w} x;\n", ":{w}\n"],
    "SqlLexer": ["{w} x\n", "SELECT {w} FROM t;\n", "x {w}\n"],
}
DEFAULT_WRAP = ["{w}\n", "x = {w} y\n", ".{w}\n", "({w})\n"]


def chunks(seq, n):
    for i in range(0, len(seq), n):
        yield seq[i:i + n]


@pytest.mark.parametrize("cls", sorted(k for k, v in WORDS.items() if v))
def test_every_word(cls):
    lx = lexer_pe(f"lexers.{MODS[cls]}.{cls}")
    for grp in WORDS[cls]:
        for ch in chunks(grp, 60):
            for wrap in WRAP.get(cls, DEFAULT_WRAP):
                code = "".join(wrap.format(w=w) for w in ch)
                same("lex", code, lx)
    # unprocessed positions as well, on a mixed text
    allw = [w for g in WORDS[cls] for w in g]
    p = same(f"lexers.{MODS[cls]}.{cls}")
    p.call("get_tokens_unprocessed", " ".join(allw[:200]) + "\n")
    p.call("get_tokens", "\n".join(allw[200:400]) + "\n")


def _pattern_name(pat):
    return pat.replace("*", "x").replace("?", "q").replace("[bp]", "b")


def test_registry_exhaustive():
    for name, aliases, fns, mimes in REG["lexers"]:
        same("lexers.find_lexer_class", name)
        same("lexers.find_lexer_class_by_name", name.lower())
        for a in aliases:
            same("lexers.get_lexer_by_name", a)
            same("lexers.get_lexer_by_name", a.upper())
            same("lexers.find_lexer_class_by_name", a)
        for fn in fns:
            f = _pattern_name(fn)
            same("lexers.get_lexer_for_filename", f)
            same("lexers.find_lexer_class_for_filename", "dir/" + f)
            same("lexers.guess_lexer_for_filename", f, "")
        for m in mimes:
            same("lexers.get_lexer_for_mimetype", m)
    for name, aliases, fns in REG["formatters"]:
        same("formatters.find_formatter_class", name)
        for a in aliases:
            same("formatters.get_formatter_by_name", a)
            same("formatters.find_formatter_class", a)
        for fn in fns:
            same("formatters.get_formatter_for_filename", _pattern_name(fn))
    for n in REG["filters"]:
        same("filters.get_filter_by_name", n)
        same("filters.find_filter_class", n)
    for n in REG["styles"]:
        same("styles.get_style_by_name", n)
    same("lexers.get_all_lexers")
    same("formatters.get_all_formatters")
    same("filters.get_all_filters")
    same("styles.get_all_styles")


SHEBANGS = ["python", "python2", "python3", "python3.11", "pypy", "pypy3", "jython", "bash", "sh", "zsh", "ksh", "dash", "perl", "ruby", "php",
            "node", "nodejs", "lua", "tclsh", "awk", "gawk", "sed", "Rscript", "ocaml", "php5", "pwsh", "fish", "csh", "env python", "env python3",
            "env bash", "env sh", "env -S python3 -u", "env node", "/usr/bin/env python"]
DOCS = ["<!DOCTYPE html>\n<html><head></head></html>", "<!DOCTYPE HTML PUBLIC \"-//W3C//DTD HTML 4.01//EN\">\n<p>", "<?xml version=\"1.0\"?>\n<a/>",
        "<html>\n<body>x</body></html>", "<?xml version='1.0'?>\n<!DOCTYPE html>", "<!doctype html><title>x", "<svg xmlns=...>", "<?php\n",
        "SELECT * FROM t;\n", "select 1;", ":name = 1\nSELECT 1", "\\connect x\nselect 1;", "#include <stdio.h>\nint main() {}\n", "#include \"x.h\"\n",
        "#ifdef X\n#endif\n", "--- a\n+++ b\n@@ -1 +1 @@\n-a\n+b\n", "diff -r a b\n--- a\n+++ b\n", "Index: x\n===\n", "*** a\n--- b\n", "$ ls\n", "$ \n",
        "print 'hello'\n", "print('x')\nimport os\n", "def f(self):\n  pass\n", "import numpy as np\n", "class A:\n    pass\n", "from x import y\n",
        ">>> 1 + 1\n2\n", "Traceback (most recent call last):\n", "{\"a\": [1, 2]}", "[1, 2, 3]", "a: 1\nb: 2\n", "---\nk: v\n", "# H\n\ntext\n",
        "x = 1;\n", "function f() {}\n", "var a = 1;\n", "plain words only\n", "", "\n", "u'x'\nur'y'\n", "exec 'x'\n", "print >>f, x\n", "raise E, 'x'\n"]


def test_guess_exhaustive():
    for sb in SHEBANGS:
        for rest in ["\n", "\nprint('x')\n", " -x\nx = 1\n", "\r\n"]:
            same("lexers.guess_lexer", f"#!/usr/bin/{sb}{rest}" if "env" not in sb else f"#!/usr/bin/{sb}{rest}")
            same("lexers.guess_lexer", f"#!{sb}{rest}")
    for d in DOCS:
        same("lexers.guess_lexer", d)
        same("lexers.guess_lexer", d + "\n" + d)
        same("lexers.guess_lexer", "\n \t" + d)
        for fn in ["a.py", "a.html", "a.txt", "x"]:
            same("lexers.guess_lexer_for_filename", fn, d)
    for path in ["lexers.python.PythonLexer", "lexers.python.Python2Lexer", "lexers.shell.BashLexer", "lexers.html.HtmlLexer", "lexers.sql.SqlLexer",
                 "lexers.c_cpp.CLexer", "lexers.diff.DiffLexer", "lexers.special.TextLexer"]:
        for sb in SHEBANGS:
            same(path + ".analyse_text", f"#!/usr/bin/{sb}\nx")
        for d in DOCS:
            same(path + ".analyse_text", d)


def test_symbol_filter_all():
    for lang, keys in SYMS.items():
        lx = PE(f"{I('lexers')}.TextLexer()")
        for tt in ["Name", "Text", "String", "Comment", "Name.Builtin"]:
            toks = tokens_pe([(tt, k) for k in keys])
            same("filters.SymbolFilter.filter", inst("filters.SymbolFilter", lang=lang), lx, toks)
            toks2 = tokens_pe([(tt, k + "x") for k in keys[:20]] + [(tt, " " + k) for k in keys[:20]])
            same("filters.SymbolFilter.filter", inst("filters.SymbolFilter", lang=lang), lx, toks2)
    # default language
    same("filters.SymbolFilter.filter", inst("filters.SymbolFilter"), PE(f"{I('lexers')}.TextLexer()"), tokens_pe([("Name", k) for k in SYMS["isabelle"]]))


ML = ["a\nb\n", "\n", "x", "a\nb", "\n\n", "p\n\nq\n", "  \n", "", "z\n", "\nlead", "a\n\n", " \n b"]
ML_T = ["Comment", "Name", "String.Doc", "Keyword", "Text", "Error", "Token", "Generic.Heading", "Name.Function", "Number.Integer"]
ml_stream = st.lists(st.tuples(st.sampled_from(ML_T), st.sampled_from(ML)), min_size=1, max_size=8).map(tokens_pe)
HTML_ML = st.fixed_dictionaries({}, optional={
    "nowrap": st.booleans(), "noclasses": st.booleans(), "linenos": st.sampled_from([False, True, "inline", "table"]), "linenostart": st.integers(-2, 12),
    "linenostep": st.integers(0, 4), "linenospecial": st.integers(0, 3), "lineanchors": st.sampled_from(["", "L", "a-b"]),
    "linespans": st.sampled_from(["", "ln"]), "anchorlinenos": st.booleans(), "hl_lines": st.lists(st.integers(0, 6), max_size=3),
    "lineseparator": st.sampled_from(["\n", "", "<br>"]), "wrapcode": st.booleans(), "style": st.sampled_from(["default", "monokai", "emacs", "borland"]),
    "cssclass": st.sampled_from(["highlight", "z"]), "prestyles": st.sampled_from(["", "m:0"]), "debug_token_types": st.booleans(),
})


@settings(deadline=None, max_examples=150)
@given(HTML_ML, ml_stream)
def test_html_multiline(opts, toks):
    f = new("formatters.html.HtmlFormatter", **opts)
    f.call("format_unencoded", toks, out_pe("O()"))
    same("format", toks, inst("formatters.html.HtmlFormatter", **opts))


T256 = st.fixed_dictionaries({}, optional={
    "style": style_name, "nobold": st.booleans(), "nounderline": st.booleans(), "noitalic": st.booleans(), "linenos": st.booleans(),
})
ALLTOK = lambda n: PE(f"(lambda S: [(t, 'ab c\\nd') for t, _ in S] + [(__import__('pygments.token', fromlist=['_']).Token, ' ')])({I('styles')}.get_style_by_name({n!r}))")


@settings(deadline=None, max_examples=150)
@given(T256, style_name, st.sampled_from(["formatters.terminal256.Terminal256Formatter", "formatters.terminal256.TerminalTrueColorFormatter"]),
       st.sampled_from(["format", "format_unencoded"]))
def test_t256_all_style_tokens(opts, tokstyle, path, meth):
    f = new(path, **opts)
    toks = ALLTOK(opts.get("style", "default") if True else tokstyle)
    f.call(meth, toks, out_pe("O()"))
    f.call(meth, ALLTOK(tokstyle), out_pe("O()"))


@settings(deadline=None, max_examples=60)
@given(st.sampled_from(["bash", "console", "pycon", "pytb"]), st.lists(st.sampled_from(
    ["(venv) $ ls\n", "(venv)  \t$ ls -l\n", "(v)$ x\n", "()$ y\n", "(a b)  user@host:~$ pwd\n", "(env)\n", "(e) > z\n", "$ cmd \\\n", "> more\n", "out\n",
     "(x)(y) $ q\n", "# root\n", "% csh\n", "[user@h ~]$ id\n", "(x) [user@h ~]$ id\n", "PS C:\\> dir\n", ">>> a\n", "... b\n", "(venv) >>> x\n"]), min_size=1, max_size=7).map("".join),
       st.booleans())
def test_sessions_unprocessed(name, code, strip):
    lx = same("lexers.get_lexer_by_name", name, stripall=strip)
    lx.call("get_tokens_unprocessed", code)
    lx.call("get_tokens", code)
    for path in ["lexers.shell.BashSessionLexer", "lexers.python.PythonConsoleLexer"]:
        p = same(path)
        p.call("get_tokens_unprocessed", code)
    same("lexers.shell.ShellSessionBaseLexer.get_tokens_unprocessed", PE(f"{I('lexers.shell')}.BashSessionLexer()"), code)


@pytest.mark.parametrize("enc", ["chardet", "guess", "utf-8", "latin1", "utf-8-sig", "ascii", "nonexistent"])
def test_bytes_encodings(enc):
    for data in [b"x = 1\n", b"caf\xc3\xa9 = 1\n", b"caf\xe9 = 1\n", b"\xef\xbb\xbfx = 1\n", b"\xff\xfe\x00", b"", b"\x80abc", b"# coding: latin1\nx\n"]:
        for lex in ["PythonLexer", "TextLexer", "CssLexer"]:
            same("lex", data, PE(f"{I('lexers')}.{lex}(encoding={enc!r})"))
            same("lexers.get_lexer_by_name", "python", encoding=enc)
            p = same("lexers.get_lexer_by_name", "text", encoding=enc, stripall=True)
            p.call("get_tokens", data)


STYLE_DUMP = ("(lambda S: (S.__name__, getattr(S, 'name', None), getattr(S, 'aliases', None), S.background_color, S.highlight_color, S.line_number_color, "
              "S.line_number_background_color, S.line_number_special_color, S.line_number_special_background_color, S.web_style_gallery_exclude, "
              "sorted((repr(t), sorted(d.items(), key=repr)) for t, d in S), [S.style_for_token(t) == S.style_for_token(t) for t in S.styles]))({cls})")


@pytest.mark.parametrize("sname", REG["styles"])
def test_style_dump(sname):
    same("util.html_escape", code_safe("", STYLE_DUMP.format(cls=f"__import__('pygments.styles', fromlist=['_']).get_style_by_name({sname!r})")))
