from hypothesis import given, strategies as st
from common import *

CLASSES = ["lexers.c_cpp.CFamilyLexer", "lexers.c_cpp.CLexer", "lexers.css.CssLexer", "lexers.data.JsonBareObjectLexer",
           "lexers.data.JsonLdLexer", "lexers.data.JsonLexer", "lexers.data.YamlLexer", "lexers.diff.DiffLexer",
           "lexers.html.HtmlLexer", "lexers.javascript.JavascriptLexer", "lexers.markup.MarkdownLexer",
           "lexers.python.Python2Lexer", "lexers.python.Python2TracebackLexer", "lexers.python.PythonConsoleLexer",
           "lexers.python.PythonLexer", "lexers.python.PythonTracebackLexer", "lexers.shell.BashLexer",
           "lexers.shell.BashSessionLexer", "lexers.shell.ShellSessionBaseLexer", "lexers.special.OutputLexer",
           "lexers.special.RawTokenLexer", "lexers.special.TextLexer", "lexers.sql.SqlLexer", "lexer.Lexer",
           "lexer.RegexLexer", "lexer.ExtendedRegexLexer", "lexer.DelegatingLexer", "lexer.ProfilingRegexLexer"]
ANALYSE = ["lexers.c_cpp.CLexer", "lexers.diff.DiffLexer", "lexers.html.HtmlLexer", "lexers.python.Python2Lexer",
           "lexers.python.PythonLexer", "lexers.shell.BashLexer", "lexers.sql.SqlLexer", "lexers.special.TextLexer", "lexer.Lexer",
           "lexers.python.PythonConsoleLexer", "lexers.data.JsonLexer", "lexers.data.YamlLexer", "lexers.css.CssLexer",
           "lexers.markup.MarkdownLexer", "lexers.javascript.JavascriptLexer", "lexers.shell.BashSessionLexer", "lexers.c_cpp.CFamilyLexer"]
OPTS = st.fixed_dictionaries({}, optional={
    "stripnl": st.booleans(), "stripall": st.booleans(), "ensurenl": st.booleans(), "tabsize": st.integers(-2, 9),
    "encoding": st.sampled_from(["utf-8", "guess", "chardet", "latin1", "bogus"]),
    "foo": st.integers(), "filters": st.sampled_from([[], ["whitespace"], ["keywordcase"], [], ["nonexistent"]]),
})
FILENAMES = ["a.py", "x/y/b.pyw", "z.c", "q.h", "a.css", "a.json", "b.jsonld", "c.diff", "d.patch", "e.html", "e.xhtml", "f.js", "g.md",
             "h.sql", "i.sh", ".bashrc", "PKGBUILD", "BUILD", "j.yaml", "k.yml", "l.txt", "m.pyi", "n.pytb", "o.sh-session", "x.unknown", "", "a.PY",
             "dir/", "SConstruct", "a.xpm", "a.x", "a.jsonl", "a.mjs", "a.bzl", "Pipfile.lock", "bash_x", ".bash_profile", "a.ebuild", "a.zsh"]
MIMES = ["text/x-python", "application/x-python", "text/css", "application/json", "text/html", "text/x-sql", "text/plain", "text/x-markdown",
         "application/javascript", "text/x-diff", "text/x-shellscript", "application/ld+json", "text/x-yaml", "nothing/here", "", "TEXT/CSS",
         "application/x-pygments-tokens", "text/x-chdr"]
ALIASES = ["python", "PY", "Python3", "bash", "C", "css", "JSON", "json-ld", "console", "pycon", "pytb", "text", "yaml", "yml", "html", "js", "md",
           "sql", "diff", "output", "starlark", "bazel", "openrc", "sage", "py3tb", "python-console", "shell-session", "nonexistent", "", "İ", "ſql", "SQL "]
NAMES = ["Python", "C", "CSS", "JSON", "JSON-LD", "Bash", "Bash Session", "YAML", "SQL", "Text only", "Markdown", "HTML", "JavaScript", "Diff",
         "Python 2.x", "Python Traceback", "Python console session", "Text output", "Raw token data", "JSONBareObject", "python", "", "Nope"]


@given(st.sampled_from(CLASSES), OPTS)
def test_construct(path, opts):
    same(path, **opts)


@given(st.sampled_from(ANALYSE), st.one_of(snippet(), text(max_size=40)))
def test_analyse_text(path, code):
    same(path + ".analyse_text", code)


@given(st.sampled_from([c for c in CLASSES if c.rsplit(".", 1)[1] not in ("RegexLexer", "ExtendedRegexLexer", "DelegatingLexer", "ProfilingRegexLexer")]), st.one_of(snippet(), text(max_size=40)))
def test_analyse_text_instance(path, code):
    same(path).call("analyse_text", code)


@given(st.sampled_from(ANALYSE), st.one_of(st.none(), st.integers(), st.binary(max_size=20), st.just(b"#!/bin/bash\n")))
def test_analyse_text_bad(path, v):
    same(path + ".analyse_text", v)


@given(snippet(), st.sampled_from(["", "x", "utf-8", "ascii"]))
def test_guess_lexer(code, enc):
    same("lexers.guess_lexer", code)
    same("lexers.guess_lexer", code, stripnl=False)
    same("lexers.guess_lexer", code.encode("utf-8", "replace"))
    same("lexers.guess_lexer", code.encode("utf-8", "replace"), encoding="utf-8")
    same("lexers.guess_lexer", code.encode("utf-8", "replace"), inencoding="latin1")


@given(st.one_of(snippet(), text(max_size=50), st.sampled_from([
    "#!/usr/bin/python\n", "#!/usr/bin/env python3\nx", "<?xml version='1.0'?>\n<a/>", "<!DOCTYPE html>\n<html>", "#!/bin/sh\n",
    "# -*- coding: utf-8 -*-\n", "/* vim: set ft=c : */", "-*- mode: python -*-", "# vim: filetype=sql:", "// vi: set ft=js", "#!/usr/bin/env bash",
    "<?php echo 1;", "--- a\n+++ b\n@@ -1 +1 @@\n", "SELECT 1 FROM x;", "#include <x.h>\nint main(void) {}", "{\"a\": 1}", ">>> 1\n", "$ ls\n", "﻿<html>"])),
       st.one_of(st.none(), st.integers(), st.binary(max_size=10)))
def test_guess_misc(code, junk):
    same("lexers.guess_lexer", code)
    if junk is not None:
        same("lexers.guess_lexer", junk)


@given(st.sampled_from(FILENAMES), st.one_of(snippet(), st.sampled_from(["", "x"]), st.binary(max_size=30)), OPTS)
def test_guess_for_filename(fn, code, opts):
    same("lexers.guess_lexer_for_filename", fn, code)
    same("lexers.guess_lexer_for_filename", fn, code, **{k: v for k, v in opts.items() if k in ("stripnl", "stripall", "ensurenl")})


@given(st.sampled_from(FILENAMES) | text(max_size=12), st.one_of(st.none(), snippet(), st.just(""), st.binary(max_size=20)))
def test_for_filename(fn, code):
    same("lexers.find_lexer_class_for_filename", fn)
    same("lexers.find_lexer_class_for_filename", fn, code)
    same("lexers.get_lexer_for_filename", fn)
    same("lexers.get_lexer_for_filename", fn, code, stripnl=False)


@given(st.sampled_from(MIMES) | text(max_size=12), OPTS)
def test_mimetype(m, opts):
    same("lexers.get_lexer_for_mimetype", m, **opts)


@given(st.sampled_from(ALIASES) | text(max_size=8), OPTS)
def test_alias(a, opts):
    same("lexers.get_lexer_by_name", a, **opts)
    same("lexers.find_lexer_class_by_name", a)


@given(st.sampled_from(NAMES) | text(max_size=8))
def test_find_class(n):
    same("lexers.find_lexer_class", n)


@given(st.one_of(st.none(), st.integers(), st.lists(st.integers()), st.just(b"python")))
def test_registry_bad_types(v):
    same("lexers.find_lexer_class", v)
    same("lexers.find_lexer_class_by_name", v)
    same("lexers.get_lexer_by_name", v)
    same("lexers.get_lexer_for_mimetype", v)
    same("lexers.find_lexer_class_for_filename", v)
    same("lexers.get_lexer_for_filename", v)
    same("lexers.guess_lexer_for_filename", v, "x")
    same("lexers.guess_lexer_for_filename", "a.py", v)


def test_get_all():
    same("lexers.get_all_lexers")
    same("lexers.get_all_lexers", plugins=False)
    same("lexers.get_all_lexers", False)
    same("lexers.get_all_lexers", True)
    same("lexers.get_all_lexers", 1, 2)
