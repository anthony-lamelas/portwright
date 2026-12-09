"""Targeted rules added in the strengthen stage: inputs chosen from the Python source's branches."""
import random as _random

from hypothesis import given, settings, strategies as st
from fcommon import *

L = "__import__('pygments.lexer', fromlist=['_'])"


# ---------------------------------------------------------------- fnmatch translation (lexers._fn_matches)
GLOB_PIECES = ["*", "?", "[", "]", "!", "-", "a", "b", "c", "x", ".", "\\", "[!", "[]", "[!]", "[a-c]", "[!a-c]", "[a-]", "[-a]", "[c-a]", "[a-c-e]",
               "[a-cx-z]", "[]a]", "[!]a]", "[^a]", "[a\\]", "**", "é", "|", "(", "+", "~", "&&", "[a-b-c]", "[!-a]", "[--/]", "[z-a]"]
GLOBS = st.one_of(st.lists(st.sampled_from(GLOB_PIECES), max_size=6).map("".join), st.sampled_from(["*.x[bp]m", "*.py", "[!a]*", "[!]]x", "a[!b]c", "[]]", "[!]", "[!"]), text(max_size=5))
NAMES = st.one_of(st.lists(st.sampled_from(["a", "b", "c", "x", ".", "]", "!", "-", "\\", "m", "xbm", "é", "[", "^", "d", "z", "/"]), max_size=6).map("".join),
                  st.sampled_from(["a.xbm", "a.xpm", "a.xzm", "b", "", "x", "]", "!"]))


@settings(deadline=None)
@given(NAMES, GLOBS)
def test_fn_matches(name, glob):
    same("lexers._fn_matches", name, glob)
    same("lexers._fn_matches", PE(f"{name!r}"), glob)


# ---------------------------------------------------------------- stream items that are not 2-tuples (unpacking `for t, v in stream`)
ITEM_SHAPES = ["[T.Keyword, 'if']", "[T.Name, 'x']", "(T.Name, 'x')", "[T.Keyword, 'a', 'b']", "[T.Keyword]", "[]", "'ab'", "'abc'", "'a'", "5", "None",
               "iter((T.Name, 'foo'))", "iter((T.Name, 'foo', 1))", "iter((T.Name,))", "{T.Name: 1, T.Keyword: 2}", "{T.Name: 1}", "(T.Name, 'x', 'y')",
               "(T.Name,)", "range(2)", "range(3)", "{1, 2}", "b'ab'", "[T.Text, 'TODO x']", "[T.Comment, 'TODO x']", "[T.Text, ' ']", "[T.Text, '\\t']", "[T.Text, '\\\\<alpha>']"]


@settings(deadline=None)
@given(st.sampled_from(["filters.CodeTagFilter", "filters.KeywordCaseFilter", "filters.NameHighlightFilter", "filters.RaiseOnErrorTokenFilter",
                        "filters.VisibleWhitespaceFilter", "filters.GobbleFilter", "filters.TokenMergeFilter", "filters.SymbolFilter"]),
       st.lists(st.sampled_from(ITEM_SHAPES), min_size=1, max_size=4), st.booleans(), st.sampled_from(["", "x", "iter"]))
def test_filter_item_shapes(path, items, lead, wrap):
    body = "[" + ", ".join(items) + "]"
    if lead:
        body = "[(T.Name, 'foo'), (T.Keyword, 'if')] + " + body
    if wrap == "iter":
        body = f"iter({body})"
    stream = PE(f"(lambda T: {body})({I('token')})")
    opts = {"filters.NameHighlightFilter": {"names": ["foo"]}, "filters.GobbleFilter": {"n": 1}}.get(path, {})
    f = new(path, **opts)
    f.call("filter", None, stream)


@settings(deadline=None)
@given(st.lists(st.sampled_from(ITEM_SHAPES), min_size=1, max_size=3), st.sampled_from(["list", "iter"]))
def test_apply_filters_shapes(items, wrap):
    stream = PE(f"(lambda T: {wrap}([(T.Name, 'a')] + [" + ", ".join(items) + f"]))({I('token')})")
    same("filter.apply_filters", stream, [PE(f"{I('filters')}.TokenMergeFilter()"), PE(f"{I('filters')}.VisibleWhitespaceFilter(spaces='.')")])
    same("filter.apply_filters", stream, [PE(f"{I('filters')}.KeywordCaseFilter()")])


# ---------------------------------------------------------------- regex_opt branches (common prefix / suffix / runs of first letters)
def uniq_words(alpha, lo, hi, n):
    return st.lists(st.text(alphabet=alpha, min_size=lo, max_size=hi), min_size=2, max_size=n)


SUFFIXY = st.builds(lambda ps, ss: [p + s for p in ps for s in ss], st.lists(st.sampled_from(["a", "b", "c", "ab", "x", "ca"]), min_size=1, max_size=3, unique=True),
                    st.lists(st.sampled_from(["z", "yz", "xyz", "b", "ing", "ed", "s", "ab"]), min_size=1, max_size=3, unique=True))
OPT_WORDS = st.one_of(uniq_words("ab", 1, 4, 8), uniq_words("abc", 1, 3, 7), uniq_words("abcd", 2, 4, 8), SUFFIXY,
                      st.lists(st.sampled_from(["ab", "ac", "bd", "bc", "ad", "ba", "cb", "db", "cd", "aab", "bab", "xb", "yb", "zb", "ax", "bx"]), min_size=2, max_size=7))


@settings(deadline=None, max_examples=300)
@given(OPT_WORDS, st.sampled_from(["", "(", "(?:"]))
def test_regex_opt_branches(w, op):
    same("regexopt.regex_opt_inner", w, op)
    same("regexopt.regex_opt_inner", sorted(w), op)
    same("regexopt.regex_opt_inner", sorted(set(w)), op)
    same("regexopt.regex_opt", w)
    same("regexopt.regex_opt", w, "\\b", "\\b")
    same("regexopt.regex_opt", [x[::-1] for x in w])
    same("regexopt.commonprefix", w)


# ---------------------------------------------------------------- LexerContext's attributes
@given(st.sampled_from(["", "abc", "hello world", "é日本"]), st.one_of(st.integers(-3, 12), st.sampled_from([None, 0, "1", 1.5, True])),
       st.sampled_from([None, [], ["root"], ["a", "b"], ("x",), "", "ab", 0, 3]),
       st.sampled_from([None, 0, 1, 2, 3, 5, 100, -1, False, True, "", "abc", [], [1], 2.5, 0.0]))
def test_lexer_context_attrs(text_, pos, stack, end):
    ctx = same("lexer.LexerContext", text_, pos, stack, end)
    if ctx is not None:
        for a in ("text", "pos", "stack", "end"):
            ctx.get(a)
    ctx = same("lexer.LexerContext", text_, pos, stack)
    if ctx is not None:
        for a in ("end", "stack"):
            ctx.get(a)
    ctx = same("lexer.LexerContext", text_, pos, end=end)
    if ctx is not None:
        ctx.get("end")
    ctx = same("lexer.LexerContext", text_, pos, stack=stack)
    if ctx is not None:
        ctx.get("stack")
    same("lexers.data.YamlLexerContext", text_, pos, stack, end)


# ---------------------------------------------------------------- RawTokenLexer values with parentheses / comments / spaces
RAW_VALS = ["('a')", "( 'a' )", "(('a'))", "('a'", "'a')", "(('a')", "('a') # c", "'a' # c", "'a'#c", "( 'a' ) ", "(\t'a'\t)\t", "('a' )x", "('a')('b')",
            "()", "(", ")", "( )", "('a')\x0c", "(\x0c'a')", "(('a' ) )", "'a'\x0c", "('é')", "(u'a')", "(r'\\d')", "('a'\n)", "'a' ) ", "((('a')))", "(('a'))) ", "# x", "'a'  # c d"]


@settings(deadline=None)
@given(st.lists(st.tuples(st.sampled_from(["Token.Name", "Token.Text", "Token.Literal.String", "Token"]), st.sampled_from(["\t", "\t\t"]), st.sampled_from(RAW_VALS)), min_size=1, max_size=4),
       st.sampled_from(["\n", "\r\n"]))
def test_rawtoken_values(rows, nl):
    t = nl.join(a + b + c for a, b, c in rows) + "\n"
    lx = inst("lexers.special.RawTokenLexer")
    same("lexers.special.RawTokenLexer.get_tokens", lx, t)
    same("lexers.special.RawTokenLexer.get_tokens_unprocessed", lx, t)


# ---------------------------------------------------------------- gzip streams built from random DEFLATE blocks (inflate / Huffman table validation)
ORDER = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15]


class BitW:
    def __init__(self):
        self.bits = []

    def put(self, v, n):
        for i in range(n):
            self.bits.append((v >> i) & 1)

    def huff(self, code, n):
        for i in range(n - 1, -1, -1):
            self.bits.append((code >> i) & 1)

    def bytes(self):
        b = self.bits + [0] * (-len(self.bits) % 8)
        return bytes(sum(b[i + j] << j for j in range(8)) for i in range(0, len(b), 8))


def canon(lengths):
    mx = max(lengths + [0])
    cnt = [0] * (mx + 2)
    for l in lengths:
        if l:
            cnt[l] += 1
    nxt, code = [0] * (mx + 2), 0
    for b in range(1, mx + 1):
        code = (code + cnt[b - 1]) << 1
        nxt[b] = code
    out = []
    for l in lengths:
        if l:
            out.append(nxt[l])
            nxt[l] += 1
        else:
            out.append(None)
    return out


def tree(rnd, n, maxd):
    """Complete prefix code with n leaves (depths), n >= 1."""
    if n == 1:
        return [1]
    leaves = [0]
    while len(leaves) < n:
        i = rnd.choice([k for k, d in enumerate(leaves) if d < maxd] or [0])
        d = leaves.pop(i)
        leaves += [d + 1, d + 1]
    rnd.shuffle(leaves)
    return leaves


def perturb(rnd, lens, mode):
    lens = list(lens)
    if mode == 1 and any(lens):  # incomplete: lengthen one code or drop it
        i = rnd.choice([k for k, l in enumerate(lens) if l])
        lens[i] = 0 if rnd.random() < 0.5 else min(lens[i] + 1, 15)
    elif mode == 2:  # oversubscribed
        i = rnd.randrange(len(lens))
        lens[i] = max(1, lens[i] - 1) if lens[i] else 1
    elif mode == 3:
        lens[rnd.randrange(len(lens))] = rnd.randrange(16)
    return lens


@st.composite
def deflate_stream(draw):
    rnd = draw(st.randoms(use_true_random=False))
    w = BitW()
    for _ in range(draw(st.integers(1, 2))):
        kind = draw(st.sampled_from([2, 2, 2, 2, 1, 0, 3]))
        final = draw(st.booleans())
        w.put(int(final), 1)
        w.put(kind, 2)
        if kind == 0:
            w.bits += [0] * (-len(w.bits) % 8)
            n = draw(st.integers(0, 5))
            w.put(n, 16)
            w.put(draw(st.sampled_from([n ^ 0xFFFF, n, 0])), 16)
            for _ in range(n):
                w.put(rnd.randrange(256), 8)
        elif kind == 1:
            for _ in range(draw(st.integers(0, 12))):
                w.put(rnd.randrange(2), 1)
            w.huff(0, 7)  # end of block
        elif kind == 2:
            nlen = draw(st.one_of(st.integers(257, 286), st.integers(257, 288)))
            nd = draw(st.one_of(st.integers(1, 30), st.integers(1, 32)))
            lm, dm, cm = (draw(st.sampled_from([0, 0, 0, 1, 2, 3])) for _ in range(3))
            lit = tree(rnd, rnd.randint(2, nlen), 15)
            lit = (lit + [0] * nlen)[:nlen]
            rnd.shuffle(lit)
            if lit[256] == 0:
                lit[256] = 15 if sum(2.0 ** -l for l in lit if l) < 1 - 2.0 ** -15 else 0
            dd = draw(st.sampled_from(["tree", "one", "none"]))
            if dd == "tree":
                dist = (tree(rnd, rnd.randint(2, nd) if nd > 1 else 1, 15) + [0] * nd)[:nd]
                rnd.shuffle(dist)
            elif dd == "one":
                dist = [0] * nd
                dist[rnd.randrange(nd)] = 1
            else:
                dist = [0] * nd
            lit, dist = perturb(rnd, lit, lm), perturb(rnd, dist, dm)
            seq = lit + dist
            used = sorted(set(seq))
            cl_n = max(2, len(used) + draw(st.integers(0, 2)))
            cl_t = tree(rnd, min(cl_n, 19), 7)
            cl = [0] * 19
            slots = list(used) + [s for s in range(19) if s not in used]
            for s, d in zip(slots, cl_t):
                cl[s] = d
            cl = perturb(rnd, cl, cm)
            last = max([ORDER.index(s) for s in range(19) if cl[s]] + [3])
            ncode = last + 1 if draw(st.booleans()) else draw(st.integers(4, 19))
            w.put(nlen - 257, 5)
            w.put(nd - 1, 5)
            w.put(ncode - 4, 4)
            for s in ORDER[:ncode]:
                w.put(cl[s], 3)
            ccodes = canon(cl)
            for v in seq:
                if ccodes[v] is not None:
                    w.huff(ccodes[v], cl[v])
            lc = canon(lit)
            for _ in range(draw(st.integers(0, 6))):
                s = rnd.choice([i for i, l in enumerate(lit) if l and i < 256] or [0])
                if lc[s] is not None:
                    w.huff(lc[s], lit[s])
            if lc[256] is not None:
                w.huff(lc[256], lit[256])
        else:
            w.put(rnd.getrandbits(16), 16)
        if final:
            break
    tail = w.bytes() + bytes(draw(st.lists(st.integers(0, 255), max_size=4)))
    trailer = draw(st.sampled_from([b"\0" * 8, b"\x00\x00\x00\x00\x00\x00\x00\x00", bytes(range(8))]))
    return b"\x1f\x8b\x08\x00\x00\x00\x00\x00\x00\xff" + tail + trailer


@settings(deadline=None, max_examples=300)
@given(deflate_stream())
def test_inflate_random_blocks(data):
    lx = inst("lexers.special.RawTokenLexer", compress="gz")
    same("lexers.special.RawTokenLexer.get_tokens", lx, data)
    same("lexers.special.RawTokenLexer.get_tokens", lx, data.decode("latin1"))


@settings(deadline=None, max_examples=200)
@given(st.binary(max_size=40), st.integers(0, 255), st.sampled_from(["gz", "bz2"]))
def test_inflate_random_bytes(b, first, comp):
    hdr = b"\x1f\x8b\x08\x00\x00\x00\x00\x00\x00\xff" if comp == "gz" else b"BZh9"
    lx = inst("lexers.special.RawTokenLexer", compress=comp)
    same("lexers.special.RawTokenLexer.get_tokens", lx, hdr + bytes([first]) + b)


@settings(deadline=None, max_examples=60)
@given(st.lists(st.sampled_from(["a", "b", "c", "ab", "ba", "aab", "abc", "cab", "TODO", "x" * 20, " ", "\n"]), min_size=0, max_size=40).map("".join),
       st.sampled_from(["bz2", "gz"]), st.sampled_from([1, 2, 3, 4]))
def test_rawtoken_formatter_compress_sizes(s, comp, rep):
    items = [("Name", s * rep), ("Keyword", s[::-1] * rep), ("Text", s[:3] * (rep * 40)), ("Comment", s[1::2] * (rep * 7)), ("Name", "z")]
    out = code_pe(OUTF + "import bz2, gzip\nclass OD(io.BytesIO):\n    def __repr__(self):\n        d = self.getvalue()\n"
                  "        try: return 'OD' + repr((bz2 if d[:2] == b'BZ' else gzip).decompress(d))\n"
                  "        except Exception as e: return 'ODbad' + type(e).__name__\n", "OD()")
    new("formatters.other.RawTokenFormatter", compress=comp).call("format", tokens_pe(items), out)


# ---------------------------------------------------------------- user inner lexer that fails while a shell-session lexer drains it
SHELL_SRC = (
    "from pygments.lexers.shell import ShellSessionBaseLexer\n"
    "class Inner(Lexer):\n"
    "    def get_tokens_unprocessed(self, text):\n"
    "        for i in range(%(n)d):\n"
    "            yield i, Text, text[i:i+1]\n"
    "        %(act)s\n"
    "class L(ShellSessionBaseLexer):\n"
    "    _innerLexerCls = Inner\n"
    "    _ps1rgx = re.compile(r'^(\\$ )(.*\\n?)')\n"
    "    _ps2 = '> '\n"
)


@settings(deadline=None)
@given(st.integers(0, 3), st.sampled_from(["raise ValueError('boom')", "raise KeyError('k')", "raise RuntimeError", "raise StopIteration", "pass", "return", "1/0"]),
       st.sampled_from(["$ ls\nout\n", "$ a\n$ b\n", "$ abc\n", "x\n$ ab\nmore\n$ abcd\n", "$ a\\\n> b\n", "$ \n", "", "plain\n", "$ ab"]))
def test_shell_session_inner_errors(n, act, text_):
    same("lexers.shell.ShellSessionBaseLexer.get_tokens_unprocessed", code_pe(SHELL_SRC % {"n": n, "act": act}, "L()"), text_)
    same("lexer.Lexer.get_tokens", code_pe(SHELL_SRC % {"n": n, "act": act}, "L()"), text_)


# ---------------------------------------------------------------- class attributes of formatters, and registry lookups through them
FMT_CLASSES = ["formatters.html.HtmlFormatter", "formatters.other.NullFormatter", "formatters.other.RawTokenFormatter", "formatters.other.TestcaseFormatter",
               "formatters.terminal.TerminalFormatter", "formatters.terminal256.Terminal256Formatter", "formatters.terminal256.TerminalTrueColorFormatter"]


@settings(deadline=None)
@given(st.sampled_from(FMT_CLASSES))
def test_formatter_attrs(path):
    f = new(path)
    for a in ("name", "aliases", "filenames", "unicodeoutput", "options", "encoding", "style", "full", "title"):
        f.get(a)
    same("util.docstring_headline", PE(f"{I(path.rsplit('.', 1)[0])}.{path.rsplit('.', 1)[1]}"))
    same("builtins.vars", PE(f"{I(path.rsplit('.', 1)[0])}.{path.rsplit('.', 1)[1]}.aliases")) if False else None
    for a in ("aliases", "filenames", "name"):
        same("util.get_list_opt", PE(f"{{'v': {I(path.rsplit('.', 1)[0])}.{path.rsplit('.', 1)[1]}.{a}}}"), "v", [])


@settings(deadline=None)
@given(st.sampled_from(["terminal", "console", "terminal256", "256", "terminal16m", "16m", "html", "null", "text", "raw", "tokens", "testcase", "", "Terminal", "CONSOLE", "x"]))
def test_formatter_lookup_names(name):
    same("formatters.get_formatter_by_name", name)
    same("formatters.find_formatter_class", name)


@settings(deadline=None)
@given(st.sampled_from(["", " ", "a", "x.html", "x.htm", "x.txt", "x.raw", "x.tex", "x.svg", "x.rtf", "x.bbcode", "x.ansi", "x.term", "x.console", "x.terminal",
                        "term", "terminal", "console", "Terminal", "*", "x.jpg", "x.png", "x.bmp", "x.gif", "x.irc", "x.out", "x.log", "x.test"]))
def test_formatter_lookup_filenames(fn):
    same("formatters.get_formatter_for_filename", fn)
    same("formatters.get_formatter_for_filename", fn, encoding="utf-8")


def test_all_formatters():
    same("formatters.get_all_formatters")
    same("formatters.get_all_formatters")


# ---------------------------------------------------------------- review: compressor edge sizes (empty, 1 byte, 255+ runs, >64k)
from hypothesis import example as _ex


@settings(deadline=None, max_examples=40)
@given(st.sampled_from(["", "a", "ab", "a" * 4, "a" * 5, "a" * 254, "a" * 255, "a" * 256, "a" * 259, "a" * 1000, "ab" * 40000, "a" * 70000,
                        "".join(chr(65 + (i * 7919) % 50) for i in range(70000))]),
       st.sampled_from(["bz2", "gz"]))
@_ex("", "gz")
@_ex("", "bz2")
@_ex("a" * 255, "bz2")
@_ex("a" * 70000, "gz")
def test_rawtoken_formatter_compress_edge_sizes(s, comp):
    items = [("Name", s)] if s else []
    out = code_pe(OUTF + "import bz2, gzip\nclass OD(io.BytesIO):\n    def __repr__(self):\n        d = self.getvalue()\n"
                  "        try: return 'OD' + repr((bz2 if d[:2] == b'BZ' else gzip).decompress(d))\n"
                  "        except Exception as e: return 'ODbad' + type(e).__name__\n", "OD()")
    new("formatters.other.RawTokenFormatter", compress=comp).call("format", tokens_pe(items), out)
