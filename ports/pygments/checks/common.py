"""Shared helpers: expressions evaluated on each side, corpora, strategies."""
import json
import os
import random

from hypothesis import strategies as st
from portwright.compare import PythonExpression as PE, same
from portwright.compare.strategies import text

HERE = os.path.dirname(os.path.abspath(__file__))
CORPUS = json.load(open(os.path.join(HERE, "corpus", "corpus.json"), encoding="utf-8"))
for _n in ("seed_token", "seed_regexopt", "seed_filter"):
    CORPUS.setdefault("python", []).append(open(os.path.join(HERE, "corpus", _n + ".py.txt"), encoding="utf-8").read()[:9000])

CORPUS["sql"] = [
    "SELECT a, b FROM t WHERE x = 1 AND y <> 'it''s' ORDER BY a DESC LIMIT 10;\n",
    "-- comment\nCREATE TABLE foo (id INT PRIMARY KEY, name VARCHAR(20) NOT NULL);\n/* block\ncomment */ INSERT INTO foo VALUES (1, 'a'), (2, \"b\");\n",
    "UPDATE `tbl` SET a = a + 1.5e3, b = 0x1F WHERE c IN (1,2,3) OR d LIKE '%x%';\n",
    "BEGIN\n  DECLARE @x INT;\n  SET @x = :param;\nEND;\n",
    "SELECT * FROM a JOIN b ON a.id = b.id GROUP BY 1 HAVING count(*) > 2;\n",
    "$$ dollar $tag$ quoted $tag$ $$ E'esc\\'aped' U&'d\\0061t' B'101' N'nat'\n",
    "psql> \\d table\nmysql> select 1;\n+---+\n| 1 |\n+---+\n",
    "CREATE FUNCTION f() RETURNS int AS $$ BEGIN RETURN 1; END; $$ LANGUAGE plpgsql;\n",
    "SELECT 'a' || \"b\" , [x], @@v, ?, $1, a::int, a->>'k', 1.e5, .5, -- tail\n",
]
CORPUS["css"] = CORPUS.get("css", []) + [
    "@import url(foo.css);\n@media screen and (min-width: 100px) { a:hover > b { color: #fff !important; margin: -1.5em 2px; } }\n",
    "/* c */ .a, #b[href^='x'] ::before { background: url(\"x.png\") rgba(0,0,0,.5); font: 12px/1.5 'Foo', sans-serif }\n",
    "@font-face { src: local(x); unicode-range: U+0025-00FF } @keyframes k { from { top: 0 } 50% { top: 1px } }\n",
    "a { width: calc(100% - 2*var(--x)); content: '\\201C'; transition: all .2s ease-in-out }\n:root{--y:1} @supports (display:grid) {}\n",
]
CORPUS["js"] = CORPUS.get("js", []) + CORPUS.get("javascript", []) + [
    "const f = async (a, {b, ...c}) => { await x?.y ?? z; return `t ${a + 1} s`; };\n",
    "class A extends B { static #p = 1; get x() { return this.#p } constructor() { super(); } }\n",
    "var re = /ab+c/gi, n = 0x1F + 1e3 + 0b11 + 0o7 + 10n; // c\n/* b */ if (a) { b } else if (c) {} for (let i of x) label: for(;;) break label;\n",
    "import {a as b} from 'm'; export default function* g() { yield* h(); }\nx = a / b / c; y = a++ / 2; <!-- html comment\n",
    "'use strict'; var o = {a: 1, 'b': 2, [c]: 3, d() {}, get e() {}}; delete o.a; typeof o === 'object' ? 1 : 2\n",
]
CORPUS["c"] = CORPUS.get("c", []) + [
    "#include <stdio.h>\n#define X(a) ((a)*2)\nint main(int argc, char **argv) { printf(\"%d\\n\", X(3)); return 0; }\n",
    "struct s { unsigned int a : 3; float b[4]; } __attribute__((packed));\nstatic inline const char *f(void) { return L\"w\" u8\"x\"; }\n",
    "// c++\ntemplate<typename T> class A : public B<T> { public: virtual void f() override; namespace n { using x = int; } };\nauto l = [](int a) { return a; };\n",
    "#if defined(X) && 0x1Fu > 0b101\n#else\n#endif\nlong long x = 1.5e-3f + 'a' + '\\n' + 0777;\n",
]
CORPUS["diff"] = CORPUS.get("diff", []) + [
    "--- a/f.txt\t2020\n+++ b/f.txt\n@@ -1,3 +1,3 @@ ctx\n a\n-b\n+c\n \\ No newline at end of file\n",
    "diff --git a/x b/x\nindex 1..2 100644\n*** a\n--- b\n***************\n*** 1,2 ****\n! x\n- y\n+ z\n",
    "Index: f\n===================================================================\n1c1\n< a\n---\n> b\n",
]
CORPUS["yaml"] = CORPUS.get("yaml", []) + [
    "a: 1\nb:\n  - x\n  - {k: v, l: [1, 2]}\n  - ? complex\n    : val\nc: |\n  block\n   more\n\nd: >-\n  fold\n  ed\n...\n",
    "--- !tag &anchor\n- *anchor\n- !!str 'sq ''x'''\n- \"dq \\x41 \\u0042 \\n\"\n- plain text # comment\n%YAML 1.2\n",
    "key: [a,\n  b]\nk2: \"multi\n  line\"\n? |\n  lit\n: v\n- - nested\n  - seq\n",
    "a:\n  b:\n    c: |+\n      keep\n\n  d: 1\n",
]
CORPUS["html"] = CORPUS.get("html", []) + [
    "<!DOCTYPE html>\n<html><head><title>x</title><style>a{color:red}</style><script>var a = 1 < 2;</script></head>\n<body class=\"a\" id='b' data-x=y>&amp; &#x41; <!-- c --><br/><![CDATA[ x ]]></body></html>\n",
    "<?xml version=\"1.0\"?>\n<a:b xmlns:a=\"u\"><c/></a:b>\n<script type=\"text/javascript\">\n//<![CDATA[\nx()\n//]]>\n</script>\n",
    "<div style=\"color: red\" onclick=\"f()\">t</div>\n<p\n  a=b\n>\n</p>\n",
]
CORPUS["bash"] = CORPUS.get("bash", []) + [
    "#!/bin/bash\nfor i in $(seq 1 3); do echo \"${i}x\" | grep -v 'a' >> out.txt 2>&1; done\nif [[ -f $f && $x == a* ]]; then :; fi\n",
    "case $x in a|b) echo $((1+2));; *) ;; esac\nfunction f() { local a=1; read -r b <<< \"$a\"; }\ncat <<EOF\nhello $USER\nEOF\ncat <<'X'\nraw $x\nX\n",
    "x=(1 2 3) y=${x[@]:1:2} z=`ls`; echo $'a\\tb' ${!x} ${#x} $? $$ $@ &\n",
    "$ ls -l\ntotal 0\n$ echo hi\nhi\nuser@host:~$ cd /tmp\n[root@h ~]# pwd\n> cont\n",
]
CORPUS["console"] = CORPUS.get("console", []) + [
    "$ ls -l\ntotal 0\n$ echo hi\nhi\nuser@host:~$ cd /tmp\n[root@h ~]# pwd\n/tmp\n> cont\n(venv) $ x \\\n> y\n",
    "~/src> echo a\na\nPS C:\\> dir\nC:\\> type x\n% cmd\nroot@h:/# exit\n",
]
CORPUS["md"] = CORPUS.get("md", []) + [
    "# Title\n\nSome *emph* and **bold** and `code` and [link](http://x \"t\") ![img](a.png)\n\n- item\n* item2\n1. one\n\n```python\nx = 1\n```\n\n> quote\n\n~~~\nplain\n~~~\n",
    "Setext\n======\n\n    indented code\n\n***\n\n<b>html</b> _u_ __b__ ~~s~~ \\* esc\n",
    "```js\nvar a;\n```\n```\nno lang\n```\n``` weird lang x\nz\n",
]
CORPUS["json"] = CORPUS.get("json", []) + [
    '{"a": [1, -2.5e+3, true, false, null, "s\\n\\u00e9\\ud83d\\ude00"], "b": {}, "c": []}\n',
    '// c\n/* b */ {"a":1,} [1,2,,] "unterminated\n{"x": tru, 01, 1.e}\n',
    '{"@context": {"a": "http://x"}, "@id": "i", "@type": ["T"], "k": {"@value": 1}}\n',
    'a: 1, "b": 2, c : [x]\n',
]
CORPUS["pycon"] = CORPUS.get("pycon", []) + [
    ">>> x = 1\n>>> for i in x:\n...     print(i)\n...\nTraceback (most recent call last):\n  File \"<stdin>\", line 1, in <module>\nTypeError: bad\n>>> 'a'\n'a'\n",
    ">>> def f():\n...   pass\n\n>>> f()\n>>>\n... \n>>> [1,\n...  2]\n[1, 2]\n",
]
CORPUS["pytb"] = CORPUS.get("pytb", []) + [
    "Traceback (most recent call last):\n  File \"a.py\", line 3, in <module>\n    foo()\n  File \"<string>\", line 1\nValueError: bad value\n",
    "  File \"x.py\", line 2, in f\n    x = 1 +\n        ^\nSyntaxError: invalid syntax\n\nDuring handling of the above exception, another exception occurred:\n\nKeyError: 'a'\n",
]
CORPUS["py2tb"] = CORPUS.get("py2tb", []) + CORPUS["pytb"]
CORPUS["python2"] = CORPUS.get("python2", []) + [
    "print 'a' % b, \nexec 'x' in d\nx = ur'abc' + 0777L + `y` <> z\nraise E, 'm'\ndef f((a, b), c): pass\nprint >>f, x\n",
    "class A:\n    def f(self):\n        return u\"\\N{BULLET}\" + 10L\n",
]
CORPUS["python"] = CORPUS.get("python", []) + [
    "def f(a: int = 1, *args, b=2, **kw) -> None:\n    '''doc'''\n    return f'{a!r:>{b}} {{x}} {a=}' + rb'\\d' + b'\\x00' + 0x_1F + 1_0.5e-3j\n",
    "@dec\nasync def g():\n    async with a as b, c: await x\n    match p:\n        case [1, *r] if r: pass\n        case {'k': v}: pass\n        case _: pass\n",
    "x = lambda: (yield)\nprint(x if y else z, not a, a @ b, a // b, a ** -b, a := 1)\nclass C(metaclass=M): __slots__ = ()\n",
    "f\"\"\"{x:{'a'}} \"\"\" f'{a[\"b\"]}' f'{{' f'{x!s}' F\"{x\n}\" f'{lambda: 1}'\n",
    ">>> not a prompt\n#!/usr/bin/python\n# -*- coding: utf-8 -*-\nfrom . import x\nimport a.b as c\nprint 'py2'\n",
]
CORPUS["text"] = CORPUS.get("text", []) + ["plain text\n\twith tabs  \r\nand CRLF\rand CR\n", ""]

ALL_LANG = sorted(CORPUS)
PUNCT = list("{}[]()<>\"'`\\/*#$%&@!?:;,.-+=|^~_\n\t \r") + ["\r\n", "\x0c", "\x00", "\u2028", "é", "日本", "\U0001f600", "\ud800", "''", '"""', "---", "...", ">>>", "$(", "${", "<<", "/*", "*/", "<!--", "-->", "\\\n"]


def I(mod):
    return f"__import__({'pygments.' + mod!r}, fromlist=['_'])"


def pe(src):
    return PE(src)


_TOKMOD = {"Token", "Text", "Whitespace", "Escape", "Error", "Other", "Keyword", "Name", "Literal", "String", "Number", "Punctuation", "Operator", "Comment", "Generic"}


def tok_src(name):
    """Source for a token type; names whose first part isn't a pygments.token attribute hang off Token."""
    return f"{I('token')}.{name}" if name.split(".")[0] in _TOKMOD else f"{I('token')}.Token.{name}"


def tok(name):
    """PE for token type, name like 'Name.Builtin'."""
    return PE(tok_src(name))


def lexer_pe(path, **opts):
    mod, cls = path.rsplit(".", 1)
    return PE(f"{I(mod)}.{cls}(**{opts!r})")


def fmt_pe(path, **opts):
    mod, cls = path.rsplit(".", 1)
    return PE(f"{I(mod)}.{cls}(**{opts!r})")


PRELUDE = (
    "from pygments.lexer import Lexer, RegexLexer, ExtendedRegexLexer, DelegatingLexer, ProfilingRegexLexer, RegexLexerMeta, LexerContext, "
    "bygroups, using, this, combined, default, words, include, inherit, do_insertions, line_re\n"
    "from pygments.token import *\nfrom pygments.formatter import Formatter\nfrom pygments.util import Future\n"
    "from pygments.filter import Filter, simplefilter, FunctionFilter\nfrom pygments.style import Style, StyleMeta\nimport re, io\n"
)


_MK = (
    "def _pw_mk():\n"
    "    try:\n"
    "        exec(SRC, ns)\n"
    "        return eval(RES, ns)\n"
    "    except BaseException as e:\n"
    "        _pw_err = e\n"
    "    class _PwPoison(RegexLexer):\n"
    "        tokens = {'root': []}\n"
    "        @property\n"
    "        def _tokens(self):\n"
    "            raise _pw_err\n"
    "    return _PwPoison()\n"
)


def code_pe(src, result):
    """Exec ``src`` in a fresh namespace (with pygments imports) and evaluate ``result``.

    A PE that raises kills the worker (and its coverage data), so when running ``src`` or evaluating ``result``
    raises, a lexer-like object comes back whose use re-raises that exception."""
    return PE(f"(lambda ns: (ns.update(ns=ns, SRC={src!r}, RES={result!r}), exec({PRELUDE + _MK!r}, ns), eval('_pw_mk()', ns))[-1])({{'__builtins__': __builtins__}})")


OUTF = (
    "class O(io.StringIO):\n    def __repr__(self): return 'O' + repr(self.getvalue())\n"
    "class OB(io.BytesIO):\n    def __repr__(self): return 'OB' + repr(self.getvalue())\n"
)


def outfile_pe(binary=False):
    return code_pe(OUTF, "OB()" if binary else "O()")


def tsrc(n):
    return f"T.{n}" if n.split(".")[0] in _TOKMOD else f"T.Token.{n}"


def tokens_pe(items):
    """PE for a list of (token type, str) pairs; ``items`` is [(name, text)]."""
    inner = ", ".join(f"({n}, {t!r})" for n, t in items)
    return PE(f"(lambda T: [{', '.join(f'({tsrc(n)}, {t!r})' for n, t in items)}])({I('token')})")


TOKEN_NAMES = [
    "Token", "Text", "Text.Whitespace", "Whitespace", "Escape", "Error", "Other", "Keyword", "Keyword.Constant", "Keyword.Declaration",
    "Keyword.Namespace", "Keyword.Pseudo", "Keyword.Reserved", "Keyword.Type", "Name", "Name.Attribute", "Name.Builtin",
    "Name.Builtin.Pseudo", "Name.Class", "Name.Constant", "Name.Decorator", "Name.Entity", "Name.Exception", "Name.Function",
    "Name.Function.Magic", "Name.Label", "Name.Namespace", "Name.Other", "Name.Property", "Name.Tag", "Name.Variable",
    "Name.Variable.Class", "Name.Variable.Global", "Name.Variable.Instance", "Name.Variable.Magic", "Literal", "Literal.Date",
    "String", "String.Backtick", "String.Char", "String.Doc", "String.Double", "String.Escape", "String.Heredoc",
    "String.Interpol", "String.Other", "String.Regex", "String.Single", "String.Symbol", "Number", "Number.Bin", "Number.Float",
    "Number.Hex", "Number.Integer", "Number.Integer.Long", "Number.Oct", "Operator", "Operator.Word", "Punctuation",
    "Punctuation.Marker", "Comment", "Comment.Hashbang", "Comment.Multiline", "Comment.Preproc", "Comment.PreprocFile",
    "Comment.Single", "Comment.Special", "Generic", "Generic.Deleted", "Generic.Emph", "Generic.Error", "Generic.Heading",
    "Generic.Inserted", "Generic.Output", "Generic.Prompt", "Generic.Strong", "Generic.Subheading", "Generic.EmphStrong",
    "Generic.Traceback", "Name.Foo", "Keyword.Bar.Baz", "Custom", "String.Special.X",
]
token_name = st.sampled_from(TOKEN_NAMES)


@st.composite
def snippet(draw, langs=None, max_len=600):
    """A slice of a corpus text of one of ``langs``, spliced and mutated."""
    langs = langs or ALL_LANG
    lang = draw(st.sampled_from(langs))
    base = draw(st.sampled_from(CORPUS[lang]))
    n = len(base)
    a = draw(st.integers(0, n))
    b = draw(st.integers(a, min(n, a + max_len)))
    if draw(st.booleans()):
        a = 0
        b = min(n, draw(st.integers(0, max_len)))
    s = base[a:b]
    for _ in range(draw(st.integers(0, 3))):
        kind = draw(st.integers(0, 4))
        pos = draw(st.integers(0, len(s)))
        if kind == 0:
            s = s[:pos] + draw(st.sampled_from(PUNCT)) + s[pos:]
        elif kind == 1:
            s = s[:pos] + draw(text(max_size=4)) + s[pos:]
        elif kind == 2:
            end = draw(st.integers(pos, len(s)))
            s = s[:pos] + s[end:]
        elif kind == 3:
            other = draw(st.sampled_from(CORPUS[draw(st.sampled_from(langs))]))
            p2 = draw(st.integers(0, len(other)))
            s = s[:pos] + other[p2:p2 + draw(st.integers(0, 120))] + s[pos:]
        else:
            s = s.replace("\n", draw(st.sampled_from(["\r\n", "\r", "\n\n", "\n "])), draw(st.integers(1, 3)))
    return s


def src_snippet(langs=None):
    return snippet(langs)
