from hypothesis import given, settings, strategies as st
from fcommon import *

# ---------------- option helpers

ODD = ["type('O', (), {'__repr__': lambda s: 'O!'})()", "type('A', (), {'__repr__': lambda s: 'R!', '__int__': lambda s: 3})()", "type('A', (), {'__repr__': lambda s: 'R!', '__index__': lambda s: 4})()",
       "type('A', (), {'__repr__': lambda s: 1/0})()", "type('A', (), {'__str__': lambda s: 'z', '__repr__': lambda s: 'R'})()", "type('A', (), {'__repr__': lambda s: 'R!', '__len__': lambda s: 2})()",
       "b'12'", "bytearray(b'7')", "b'x'", "[1]", "(1,)", "{'a': 1}", "{1}", "1.5", "float('nan')", "float('inf')", "-0.0", "10**30", "-10**30", "'9' * 4301", "'9' * 4300",
       "1j", "None", "True", "False", "[]", "()", "{}", "slice(1)", "type('S', (str,), {})('on')", "type('I', (int,), {})(5)",
       "type('B', (), {'__repr__': lambda s: 'R!', '__bool__': lambda s: 1/0})()", "type('A', (), {'__repr__': lambda s: 'R!', '__int__': lambda s: 1/0})()", "type('A', (), {'__repr__': lambda s: 'R!', '__int__': lambda s: 'x'})()",
       "type('A', (), {'__repr__': lambda s: 'R!', '__trunc__': lambda s: 2})()", "type('A', (), {'__repr__': lambda s: 'R!', '__float__': lambda s: 2.5})()", "range(3)", "Ellipsis", "NotImplemented"]
odd = st.sampled_from(ODD).map(lambda e: code_pe("", e))
STRV = ["1", "0", "yes", "no", "true", "false", "on", "off", "YES", "True", "FALSE", "On", "OFF", " 1", "1 ", "", "x", "2", "-1", "+1", "1_0", "٣", "①", "１", "0x10", "1e3", "  7  ", "tRuE",
        "İ", "ſ", "ON", "oN", "yEs", "\u00a01", "1\n", "\x1c1", "２３", "-٣", "1__0", "_1", "1_", " ", "\t5\n", "TRUE ", "١٢٣", "０"]
VALS = st.one_of(st.sampled_from(STRV), st.integers(-3, 3), st.integers(), st.booleans(), st.none(), st.floats(allow_nan=True, allow_infinity=True), text(max_size=6),
                 odd, st.lists(st.sampled_from(["a", "b", "c d", 1]), max_size=3), st.tuples(st.just("x"), st.just("y")), st.binary(max_size=4))


@st.composite
def options(draw, name="opt"):
    if draw(st.integers(0, 4)) == 0:
        return {}
    d = {name: draw(VALS)}
    if draw(st.booleans()):
        d["other"] = draw(VALS)
    return d


NAME = st.sampled_from(["opt", "opt", "opt", "missing", "", "é", "other"])


@given(options(), NAME, st.one_of(st.none(), VALS))
def test_get_bool_opt(o, name, default):
    same("util.get_bool_opt", o, name, default)
    same("util.get_bool_opt", o, name)


@given(options(), NAME, st.one_of(st.none(), VALS))
def test_get_int_opt(o, name, default):
    same("util.get_int_opt", o, name, default)
    same("util.get_int_opt", o, name)


@given(options(), NAME, st.one_of(st.none(), VALS))
def test_get_list_opt(o, name, default):
    same("util.get_list_opt", o, name, default)
    same("util.get_list_opt", o, name)


ALLOWED = st.one_of(st.just(["a", "b"]), st.just(("lower", "upper")), st.just(["1", 2, None]), st.just([]), st.just("abc"), st.just(["Ab", "x y"]), st.just(["ß", "SS", "i̇"]),
                    st.lists(st.sampled_from(["a", "b", "A", "x", "İ", "ǅ"]), max_size=3), st.just(PE("{'a': 1}")), st.just(5), st.just(None))


@given(options(), NAME, ALLOWED, st.one_of(st.none(), st.sampled_from(["a", "b", "A", "x", "İ", "lower", "ß"]), VALS), st.booleans())
def test_get_choice_opt(o, name, allowed, default, norm):
    same("util.get_choice_opt", o, name, allowed, default, norm)
    same("util.get_choice_opt", o, name, allowed, default)
    same("util.get_choice_opt", o, name, allowed)
    same("util.get_choice_opt", {"opt": "A"}, "opt", ["a", "b"], None, True)
    same("util.get_choice_opt", {"opt": "A"}, "opt", ["a", "b"], normcase=True)


@given(st.sampled_from(["a", "b", "İ", "ǅ", "ß", "ſ", "K"]).map(lambda s: {"opt": s}), st.sampled_from([["a", "b", "i̇", "ǆ", "ss", "k", "s"], ["A"]]))
def test_get_choice_norm(o, allowed):
    same("util.get_choice_opt", o, "opt", allowed, None, True)


@given(st.one_of(st.none(), st.integers(), st.lists(st.integers(), max_size=2)))
def test_opt_non_dict(o):
    same("util.get_bool_opt", o, "x", True)
    same("util.get_int_opt", o, "x", 1)
    same("util.get_list_opt", o, "x", [])
    same("util.get_choice_opt", o, "x", ["a"], "a")


@given(st.sampled_from(["OptionError", "ClassNotFound"]), st.lists(st.one_of(st.text(max_size=5), st.integers(), st.none()), max_size=3))
def test_exceptions(name, args):
    same("util." + name, *args)
    same("util." + name)


# ---------------- docstring_headline

DOC_SEP = st.sampled_from(["\n", "\r\n", "\r", "\x0b", "\x0c", "\x1c", "\x1d", "\x1e", "\x85", "\u2028", "\u2029", "\n\n", "\n \n", "\n\t\n", "\n\u00a0\n", "\n\u3000\n", "\n"])
DOC = st.lists(st.one_of(st.sampled_from(["", " ", "  indented", "line one", "line two", "\tx", "é ü", "x  ", "\u3000y", "\u00a0z\u00a0"]), text(max_size=8)), max_size=6).flatmap(
    lambda parts: st.lists(DOC_SEP, min_size=len(parts), max_size=len(parts)).map(lambda seps: "".join(p + s for p, s in zip(parts, seps))))


@given(DOC | st.none() | st.just(""), st.sampled_from(["type", "func", "mod"]))
def test_docstring_headline(doc, kind):
    if kind == "type":
        o = code_pe("", f"type('A', (), {{'__doc__': {doc!r}}})")
    elif kind == "func":
        o = code_pe("", f"(lambda f: (setattr(f, '__doc__', {doc!r}), f)[1])(lambda: 0)")
    else:
        o = code_pe("", f"(lambda o: (setattr(o, '__doc__', {doc!r}), o)[1])(type('M', (), {{}})())")
    same("util.docstring_headline", o)


@given(st.sampled_from(["int", "len", "str", "dict", "type", "object()", "None", "5", "'abc'", "print", "__import__('os').path", "__import__('pygments.util', fromlist=['_']).get_int_opt",
                        "type('A', (), {})", "type('A', (), {'__doc__': 5})", "type('A', (), {'__doc__': b'x'})", "(lambda: 0)", "type('A', (), {'__doc__': type('S', (str,), {'strip': lambda s: 'x'})('q')})",
                        "type('B', (), {'__getattr__': lambda s, n: 1/0})()", "type('A', (), {'__doc__': property(lambda s: 'p\\nq')})()"]))
def test_docstring_headline_objs(e):
    same("util.docstring_headline", code_pe("", e))


# ---------------- make_analysator

RV = ["0.5", "1", "2", "-1", "0", "None", "True", "False", "'0.3'", "'x'", "''", "[]", "[1]", "1/0", "float('nan')", "float('inf')", "-float('inf')", "10**400", "(1,)", "'  .25 '", "b'0.5'",
      "len(text) / 10", "text.count('a') * 0.25", "0.999999", "1.0000001", "type('A', (), {'__float__': lambda s: 0.7})()", "type('A', (), {'__float__': lambda s: 1/0})()", "type('A', (), {'__bool__': lambda s: False})()", "1j", "'1e1'", "'nan'", "{}", "text", "int(text)", "text.index('z')"]


@given(st.sampled_from(RV), st.one_of(st.sampled_from(["", "a", "aaaa", "abc", "123", "z", "  "]), text(max_size=12)))
def test_make_analysator(rv, t):
    f = code_pe("", f"(lambda text: {rv})")
    p = same("util.make_analysator", f)
    if p is not None:
        p.call("__call__", t)
    same("util.make_analysator", code_pe("", f"(lambda text: {rv})"))


@given(st.sampled_from(["lambda t: 0.5", "lambda t: 1/0", "len", "str", "lambda t: t", "lambda t: 7", "lambda t: -2", "print", "bool", "int", "lambda *a: .1", "float"]),
       st.sampled_from(["", "1", "abc", "0.25", "x"]))
def test_make_analysator_fn(fn, t):
    p = same("util.make_analysator", PE(fn))
    if p is not None:
        p.call("__call__", t)
    same("util.make_analysator", PE("(lambda f: (setattr(f, '__doc__', 'docstring'), f)[1])(lambda t: 0.5)"))


# ---------------- shebang / doctype / xml

SHEBANG = st.one_of(st.sampled_from([
    "#!/usr/bin/env python", "#!/usr/bin/python2.4", "#!/usr/bin/python-ruby", "#!/usr/bin/python/ruby", "#!/usr/bin/startsomethingwith python",
    "#!C:\\Python2.4\\Python.exe", "#!/bin/bash -e\nx", "#! /bin/sh", "#!/usr/bin/env -S python3 -u", "#!python", "#!", "#!   ", "# !/bin/sh", "#!/usr/bin/env\n", "#!/usr/bin/perl -w",
    "#!/usr/local/bin/ZSH", "#!/usr/bin/PYTHON3.exe", "#!/bin/sh\r\nx", "\n#!/bin/sh", "#!/usr/bin/env python3.11", "#!/bin/csh.cmd", "#!/bin/ksh.bat", "#!/x/y/node.bin", "#!/x/node.com",
    "#!/usr/bin/env bash --posix", "#!\\bin\\sh", "#!/usr/bin/ python", "#!/bin/İsh", "#!/usr/bin/pytHon3", "#!/usr/bin/env -i -- python", "#!--", "#!/-x"]),
    st.tuples(st.sampled_from(["#!", "#! ", "#!/", "#!/usr/bin/", "#!/usr/bin/env ", "#!C:\\"]), st.sampled_from(["python", "bash", "sh", "perl", "ruby", "node", "zsh", "Python3", "python2.7", "env"]),
              st.sampled_from(["", ".exe", ".cmd", " -x", " --foo bar", "\n", "\nmore", "3", "-ruby", ".bin", " ", "\t"])).map("".join), text(max_size=15))
REGEX = st.sampled_from([r"python(2\.\d)?", r"python(3(\.\d+)?)?", "bash", "sh|zsh|ksh", r"(ba|z)?sh", "perl", "node", ".*", "", "python3?", "(", "*", "[", r"\d+", "ru?by", "(?i)sh", "a{2}", "İ", "env", "ſh", "python", "p.thon"])


@given(SHEBANG, REGEX)
def test_shebang_matches(t, r):
    same("util.shebang_matches", t, r)


DOCTYPES = ["<!DOCTYPE html>", "<!doctype HTML PUBLIC \"-//W3C//DTD XHTML 1.0 Strict//EN\" \"x\">", "  <!DOCTYPE html>", "<!DOCTYPE>", "<!DOCTYPE  html  >", "<!DOCTYPE\nhtml>",
            "<?xml version='1.0'?>\n<!DOCTYPE svg PUBLIC \"-//W3C//DTD SVG 1.1//EN\">", "<!-- c --><!DOCTYPE html>", "x <!DOCTYPE html>", "<!DOCTYPE html", "<!DOCTYPE HTML5>", "<!DOCTYPE svg>",
            "<!DOCTYPE  \"html\">", "<!DOCTYPE htmlx>", "<!DOCTYPE   >", "<!DOCTYPE \t html >", "<!DOCTYPEhtml>", "<!doctype\x0chtml>", "<!DOCTYPE ǅ>", "<!DOCTYPE İ>", "<!DOCTYPE ſvg>"]
XMLISH = ["<?xml version=\"1.0\"?><a/>", " \n<?xml?>", "<?XML x?>", "<a></a>", "<a b='1'>x</a>", "<a:b></a:b>", "<a>x</b>", "<a/>", "<a b>text</a >", "text <p>x</p>", "<p>x</P>", "<a>\n</a>",
          "<1>x</1>", "<a-b.c_d:e>x</a-b.c_d:e>", "plain", "", "<", "<a>", "<?xml", "x" * 1000 + "<a></a>", "x" * 990 + "<a></a>", "<é>x</é>", "<A>x</a>", "<a\n\tb=1>y</a>", "<a>\r\n</a>"]
XT = st.one_of(st.sampled_from(DOCTYPES + XMLISH), st.tuples(st.sampled_from(DOCTYPES + XMLISH), text(max_size=10)).map("".join),
               st.tuples(text(max_size=6), st.sampled_from(DOCTYPES + XMLISH)).map("".join), text(max_size=20))


@given(XT, st.sampled_from(["html", "svg", "html5?", "(", "x|html", ".*", "", "HTML", "ǆ", "i"]))
def test_doctype_matches(t, r):
    same("util.doctype_matches", t, r)


@given(XT)
def test_html_doctype_matches(t):
    same("util.html_doctype_matches", t)


@given(XT)
def test_looks_like_xml(t):
    same("util.looks_like_xml", t)
    same("util.looks_like_xml", t)


@given(st.one_of(st.none(), st.integers(), st.binary(max_size=5)))
def test_xml_bad_types(v):
    same("util.looks_like_xml", v)
    same("util.html_doctype_matches", v)
    same("util.doctype_matches", v, "x")
    same("util.shebang_matches", v, "x")


# ---------------- misc small util

@given(st.one_of(st.integers(-2, 0x120000), st.integers(), st.sampled_from([0x10000, 0xffff, 0x10ffff, 0x110000, 0x1f600, 0xd800, -1]), st.floats(), st.booleans(), st.none(), st.text(max_size=2)))
def test_surrogatepair(c):
    same("util.surrogatepair", c)


STRS = st.one_of(st.sampled_from(["a", "", "it's", 'say "hi"', "back\\slash", "é", "日本", "\U0001f600", "\ud800", "tab\t", "nl\n", "'\"", "'''", "\x00", "\x7f", "\xa0", "\u2028", "\ufeff", "\U000e0001", "\\'", "ß", "\"", "'"]),
                 text(max_size=6))


@given(st.sampled_from(["x", "ALL_CAPS", "", "é", "a b"]), st.lists(STRS, max_size=4), st.booleans(), st.one_of(st.integers(-2, 4), st.sampled_from([None, "1", 1.5, True])))
def test_format_lines(name, seq, raw, indent):
    same("util.format_lines", name, seq, raw, indent)
    same("util.format_lines", name, seq)
    same("util.format_lines", name, seq, raw)
    same("util.format_lines", name, seq, indent_level=indent if isinstance(indent, int) else 1)


@given(st.sampled_from(["x"]), st.one_of(st.just(PE("iter(['a', 'b'])")), st.just(PE("('a',)")), st.just(PE("'abc'")), st.just(5), st.just(None), st.just([1, 2]), st.just([b"x"]), st.just(PE("{'a': 1}")), st.just(PE("[['a']]"))), st.booleans())
def test_format_lines_odd(n, seq, raw):
    same("util.format_lines", n, seq, raw)


HASHABLE = st.one_of(st.integers(-3, 3), st.sampled_from(["a", "b", "", "ab", 1.0, 0.0, -0.0, True, False, None, (1,), (1, 2), b"a", "é", frozenset([1]), float("nan"), 2 ** 70]), text(max_size=3))


@given(st.lists(HASHABLE, max_size=10), st.one_of(st.just(()), st.lists(HASHABLE, max_size=4), st.lists(HASHABLE, max_size=4).map(tuple), st.lists(HASHABLE, max_size=3).map(frozenset), st.sampled_from(["ab", None, 5])))
def test_duplicates_removed(it, seen):
    same("util.duplicates_removed", it, seen)
    same("util.duplicates_removed", it)
    same("util.duplicates_removed", PE(f"iter({it!r})") if all(not isinstance(x, float) for x in it) else it)


@given(st.one_of(st.just([[1], 2]), st.just([{}, 1]), st.just("aabbc"), st.just(PE("(x for x in 'abca')")), st.just(PE("[type('E', (), {'__eq__': lambda s, o: 1/0, '__hash__': lambda s: 1})(), 1]")),
                 st.just(PE("[type('E', (), {'__hash__': lambda s: 1/0})()]")), st.just(5), st.just(None), st.just({"a": 1, "b": 2})))
def test_duplicates_removed_odd(it):
    same("util.duplicates_removed", it)
    same("util.duplicates_removed", it, ["a"])


def test_future():
    same("util.Future")
    same("util.Future.get", code_pe("", "Future()"))
    same("util.Future.get", code_pe("class F(Future):\n    def get(self): return 'x'\n", "F()"))
    same("util.Future.get", code_pe("", "5"))


@given(st.one_of(st.text(max_size=8).map(lambda s: s.encode("utf-8", "surrogatepass")), st.binary(max_size=10), st.sampled_from([b"", b"abc", b"\xff", b"\xe9", b"\xc3\xa9", b"\xef\xbb\xbfx", b"\x80", b"\xf0\x9f\x98\x80", b"\xed\xa0\x80", b"\xc0\x80", b"\x00"]),
                 st.text(max_size=3).map(lambda s: s.encode("utf-16", "surrogatepass")), st.just(bytearray(b"ab")), st.just(PE("bytearray(b'\\xe9')")), st.just(PE("memoryview(b'abc')")), st.just("str"), st.none(), st.integers()))
def test_guess_decode(b):
    same("util.guess_decode", b)


TERMS = ["type('T', (), {'encoding': 'utf-8'})()", "type('T', (), {'encoding': 'latin1'})()", "type('T', (), {'encoding': 'ascii'})()", "type('T', (), {'encoding': None})()", "type('T', (), {'encoding': ''})()",
         "type('T', (), {})()", "None", "object()", "type('T', (), {'encoding': 'nonexistent-enc'})()", "type('T', (), {'encoding': 'utf-16'})()", "type('T', (), {'encoding': 'cp1252'})()", "type('T', (), {'encoding': 5})()",
         "type('T', (), {'encoding': 'UTF8'})()", "type('T', (), {'encoding': 'utf_8'})()", "type('T', (), {'encoding': 'idna'})()", "type('T', (), {'encoding': 'rot13'})()", "type('T', (), {'encoding': 'hex'})()", "type('T', (), {'encoding': 'cp437'})()",
         "type('T', (), {'encoding': 'shift_jis'})()", "type('T', (), {'encoding': 'utf-7'})()", "type('T', (), {'encoding': 'ebcdic'})()", "type('T', (), {'encoding': 'cp037'})()", "type('T', (), {'encoding': 'mbcs'})()", "__import__('sys').stdout", "__import__('io').StringIO()"]
BYTES_ST = st.one_of(st.binary(max_size=8), st.sampled_from([b"abc", b"\xe9", b"\xc3\xa9", b"", b"\xff\xfe", b"a\x00b\x00", b"\x82\xa0", b"\xc1\xc2"]), st.text(max_size=3).map(lambda s: s.encode("utf-8", "surrogatepass")))


@given(BYTES_ST, st.sampled_from(TERMS))
def test_guess_decode_from_terminal(b, term):
    same("util.guess_decode_from_terminal", b, code_pe("", term))


@given(st.sampled_from(TERMS))
def test_terminal_encoding(term):
    same("util.terminal_encoding", code_pe("", term))


@given(st.one_of(st.none(), STRS, st.integers(), st.sampled_from(["<&>\"'", "&amp;", "&#39;", "a\x00b", "<script>"])), st.one_of(st.booleans(), st.none(), st.integers(0, 1)))
def test_html_escape(s, q):
    same("util.html_escape", s, q)
    same("util.html_escape", s)
    same("util.html_escape", s, quote=q)


@given(st.sampled_from(["b'x'", "1.5", "[1, '<']", "type('A', (), {'__str__': lambda s: '<&>'})()", "type('A', (), {'__str__': lambda s: 1/0})()", "type('A', (), {'__str__': lambda s: 5})()", "True", "{'a': '\"'}", "type('S', (str,), {})('<b>')", "(1, 2)", "0", "''", "()", "[]", "10**30"]))
def test_html_escape_objs(e):
    same("util.html_escape", code_pe("", e))
    same("util.html_escape", code_pe("", e), False)


UW = '''
import io
class RB(io.BytesIO):
    def __repr__(self): return 'RB(%r, closed=%r)' % (self.getvalue(), self.closed)
class W(__import__('pygments.util', fromlist=['_']).UnclosingTextIOWrapper):
    def __repr__(self): return 'W(%r)' % (self.buffer,)
'''


@given(st.sampled_from(["utf-8", "latin1", "ascii", "utf-16", "nonexistent", None]), st.lists(STRS, max_size=3), st.sampled_from(["strict", "replace", "ignore", "backslashreplace", "bogus"]),
       st.sampled_from(["", "\n", "\r\n"]), st.booleans())
def test_unclosing_wrapper(enc, writes, errors, nl, rb):
    body = "".join(f"w.write({w!r}); " for w in writes)
    src = f"(lambda b: (lambda w: ({body}w.close(), w.close(), w.closed, b.closed, b.getvalue())[-3:])(W(b, {enc!r}, {errors!r}, {nl!r})))(RB(b'abc'))"
    if constructs("util.UnclosingTextIOWrapper", code_pe(UW, "RB()"), enc, errors, nl):
        same("util.UnclosingTextIOWrapper.close", code_pe(UW, f"(lambda b: W(b, {enc!r}, {errors!r}, {nl!r}))(RB())"))
    same("util.html_escape", code_safe(UW, src))
    same("util.UnclosingTextIOWrapper", code_pe(UW, "RB()"), enc, errors)


def test_unclosing_misc():
    same("util.UnclosingTextIOWrapper", code_pe(UW, "RB()"))
    same("util.UnclosingTextIOWrapper", 5)
    same("util.UnclosingTextIOWrapper", code_pe(UW, "io.StringIO()"))
    same("util.UnclosingTextIOWrapper.close", code_pe(UW, "io.TextIOWrapper(RB(), 'utf-8')"))
    same("util.UnclosingTextIOWrapper.close", code_pe(UW, "(lambda w: (w.close(), w)[1])(__import__('pygments.util', fromlist=['_']).UnclosingTextIOWrapper(RB(), 'utf-8'))"))


# ---------------- console

KEYS = ["", "reset", "bold", "faint", "standout", "underline", "blink", "overline", "black", "red", "green", "yellow", "blue", "magenta", "cyan", "gray", "white",
        "brightblack", "brightred", "brightgreen", "brightyellow", "brightblue", "brightmagenta", "brightcyan", "nonexistent", "Red", "darkred", " red", "turquoise", "fuchsia"]
ATTRS_C = [f"{a}{k}{b}" for k in ["red", "blue", "", "bold", "gray", "brightcyan", "nope"] for a, b in [("", ""), ("*", "*"), ("_", "_"), ("+", "+"), ("*_", "_*"), ("+*", "*+"), ("*", ""), ("", "*"), ("_", "*"), ("+_*", "*_+"), ("**", "**"), ("*+", "+*"), ("+", "_")]]


@given(st.sampled_from(KEYS + [PE("5").source]), st.one_of(st.just(""), STRS, st.sampled_from(["x\n", "\x1b[0m"])))
def test_colorize(k, t):
    same("console.colorize", k, t)


@given(st.sampled_from(KEYS), st.one_of(st.none(), st.integers(), st.just(b"x")))
def test_colorize_bad(k, t):
    same("console.colorize", k, t)
    same("console.colorize", t, "x")


@given(st.one_of(st.sampled_from(ATTRS_C + KEYS + ["", "*", "**", "+", "++", "_", "__", "___", "*_", "_*", "+*_"]), text(max_size=4)), st.one_of(st.just(""), STRS))
def test_ansiformat(a, t):
    same("console.ansiformat", a, t)


@given(st.one_of(st.none(), st.integers(), st.just(b"red"), st.lists(st.just("red"), max_size=1)), st.one_of(st.just("t"), st.none(), st.integers()))
def test_ansiformat_bad(a, t):
    same("console.ansiformat", a, t)
    same("console.ansiformat", "red", t)


def test_reset_color():
    same("console.reset_color")


# ---------------- regexopt

SMALL = st.sampled_from(["a", "b", "c", "ab", "abc", "abd", "ba", "bc", "", "x", "xy", "xyz", "yz", "z", "aa", "aaa", "a.b", "a|b", "(", "[]", "\\", "-", "^", "é", "日本", "ß", "A", "ab-c", "*", "+", "?", "{", "}", "#", " ", "\n", "\x00", "\ud800", "\U0001f600"])
WORDS = st.one_of(st.lists(SMALL, max_size=8), st.lists(text(max_size=3), max_size=6), st.lists(st.text(alphabet="abc", max_size=4), max_size=10),
                  st.lists(st.sampled_from(["if", "else", "elif", "while", "for", "foreach", "function", "fun", "def", "class", "import", "from", "int", "integer", "interface", "in", "is", "not", "nor", "or", "and", "as", "assert", "async", "await", "break", "continue"]), max_size=15),
                  st.lists(st.sampled_from(list("abcdefghijklmnopqrstuvwxyz.-[]\\^")), max_size=12),
                  st.lists(st.text(alphabet="ab\\-]^", max_size=3), max_size=6))


@given(WORDS, st.sampled_from(["", "\\b", "(?i)", "^", "x"]), st.sampled_from(["", "\\b", "$", "y"]))
def test_regex_opt(w, p, s):
    same("regexopt.regex_opt", w, p, s)
    same("regexopt.regex_opt", w)
    same("regexopt.regex_opt", tuple(w), prefix=p)
    same("regexopt.regex_opt", PE(f"iter({w!r})"), suffix=s)


@given(WORDS, st.sampled_from(["", "(", "(?:", "x", "(?P<n>"]), st.booleans())
def test_regex_opt_inner(w, op, srt):
    same("regexopt.regex_opt_inner", sorted(set(w)) if srt else w, op)


@given(WORDS)
def test_commonprefix(w):
    same("regexopt.commonprefix", w)
    same("regexopt.commonprefix", sorted(w))
    same("regexopt.commonprefix", tuple(w))


@given(st.one_of(WORDS, st.text(max_size=6), st.just([]), st.just(()), st.just(""), st.just("abc"), st.just(5), st.just(None), st.just([b"a", b"b"])))
def test_commonprefix_odd(w):
    same("regexopt.commonprefix", w)
    same("regexopt.make_charset", w)
    same("regexopt.regex_opt", w)
    same("regexopt.regex_opt_inner", w, "(")


@given(st.one_of(WORDS, st.text(max_size=8), st.text(alphabet="[]^-\\a", max_size=8), st.just(PE("iter('a-b')"))))
def test_make_charset(letters):
    same("regexopt.make_charset", letters)


# ---------------- modeline

ML = st.sampled_from(["vim: ft=python", "# vim: set ft=python:", "/* vim: syntax=c */", "ex: filetype=sql", "vi: ft=x", "vim5: ft=y", "vim<7: ft=z", "vim>7: ft=z", "vim=7: ft=z", "vim<: ft=q", "vi5x: ft=1",
                      "vim: set ts=4 sw=4 ft=c :", "vim:ft=a:b", "vim: ft=", "vim: ft= x", "vim ft=x", "vim:syn=a ft=b", "VIM: ft=x", "xvim: ft=x", "vim:filetype=py ", "vim: foo=bar", "vim:ft=é", "vim: ft=日本:",
                      "vim: ft=a\tb", "ex:\u00a0ft=x", "vim: ft=x\u00a0", "# -*- vim: ft=x -*-", "vim:\tsyntax=tabbed", "vim12: ft=num", "vim\u0663: ft=x", "ex<\u0663: ft=y", "", " ", "no modeline", "vi:ft=a vi:ft=b", "vim: xft=notft", "vim: ft=a=b"])
LINE = st.one_of(ML, st.tuples(text(max_size=5), ML, text(max_size=5)).map("".join), text(max_size=15))


@given(LINE)
def test_filetype_from_line(l):
    same("modeline.get_filetype_from_line", l)


@given(st.one_of(st.none(), st.integers(), st.just(b"vim: ft=x")))
def test_filetype_from_line_bad(l):
    same("modeline.get_filetype_from_line", l)


@st.composite
def buffers(draw):
    n = draw(st.integers(0, 14))
    lines = [draw(LINE) if draw(st.integers(0, 3)) == 0 else draw(st.sampled_from(["", "x = 1", "#!/bin/sh", "int main()", "foo"])) for _ in range(n)]
    sep = draw(st.sampled_from(["\n", "\n", "\r\n", "\r", "\x0b", "\u2028"]))
    return sep.join(lines) + draw(st.sampled_from(["", "\n"]))


@given(buffers(), st.one_of(st.integers(-3, 12), st.just(5)))
def test_filetype_from_buffer(b, m):
    same("modeline.get_filetype_from_buffer", b, m)
    same("modeline.get_filetype_from_buffer", b)


@given(st.one_of(st.none(), st.integers(), st.just(b"x"), st.lists(st.just("vim: ft=x"), max_size=2)), st.one_of(st.just(5), st.none(), st.just("3"), st.just(1.5), st.booleans()))
def test_filetype_from_buffer_bad(b, m):
    same("modeline.get_filetype_from_buffer", b, m)
    same("modeline.get_filetype_from_buffer", "vim: ft=x\n" * 3, m)


# ---------------- plugin / unistring

def test_plugin():
    for g in ["pygments.lexers", "pygments.formatters", "pygments.styles", "pygments.filters", "nonexistent.group", ""]:
        same("plugin.iter_entry_points", g)
    same("plugin.find_plugin_lexers")
    same("plugin.find_plugin_formatters")
    same("plugin.find_plugin_styles")
    same("plugin.find_plugin_filters")


FAKE_EP = '''
import importlib.metadata as M
class EP:
    def __init__(self, name, target):
        self.name, self.target = name, target
    def load(self):
        return self.target
    def __repr__(self): return 'EP(%r)' % (self.name,)
class Eps:
    def __init__(self, d): self.d = d
    def select(self, group): return [e for g, e in self.d if g == group]
    def get(self, group, default=()): return [e for g, e in self.d if g == group] or default
def patch(group_items):
    orig = M.entry_points
    M.entry_points = lambda: Eps(group_items)
    return orig
'''


@given(st.sampled_from(["plugin.test.a", "plugin.test.b", "plugin.test.c"]), st.sampled_from(["name1", "x"]))
def test_plugin_fake_entry_points(group, name):
    src = FAKE_EP + f"\nimport pygments.plugin as P\norig = patch([({group!r}, EP({name!r}, 5))])\ntry:\n    r = list(P.iter_entry_points({group!r}))\nfinally:\n    M.entry_points = orig\n"
    same("util.html_escape", code_safe(src, "r"))


CATS = ["Cc", "Cf", "Cn", "Co", "Cs", "Ll", "Lm", "Lo", "Lt", "Lu", "Mc", "Me", "Mn", "Nd", "Nl", "No", "Pc", "Pd", "Pe", "Pf", "Pi", "Po", "Ps", "Sc", "Sk", "Sm", "So", "Zl", "Zp", "Zs", "xid_start", "xid_continue", "cats", "Xx", "", "combine", "allexcept"]


@given(st.lists(st.sampled_from(CATS), max_size=4))
def test_unistring(cs):
    same("unistring.combine", *cs)
    same("unistring.allexcept", *cs)


@given(st.lists(st.sampled_from(CATS[:30]), max_size=30, unique=True))
def test_unistring_unique(cs):
    same("unistring.combine", *cs)
    same("unistring.allexcept", *cs)
    same("unistring.allexcept", *cs, "Lu")
    same("unistring.combine", *cs, "Ll", "Ll")


@given(st.lists(st.one_of(st.integers(), st.none(), st.sampled_from(["Lu", "Ll"])), max_size=3))
def test_unistring_bad(cs):
    same("unistring.combine", *cs)
    same("unistring.allexcept", *cs)
