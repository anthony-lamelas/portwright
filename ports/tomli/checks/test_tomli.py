import glob
import os
import random

import pytest
from hypothesis import given, settings, strategies as st
from portwright.compare import PythonExpression as P, same
from portwright.compare.strategies import text

HERE = os.path.dirname(os.path.abspath(__file__))
CORPUS = []
for p in sorted(glob.glob(os.path.join(HERE, "data", "**", "*.toml"), recursive=True)):
    with open(p, "rb") as f:
        try:
            CORPUS.append(f.read().decode("utf-8"))
        except UnicodeDecodeError:
            pass
CORPUS = [c for c in CORPUS if len(c) < 20000]

# ---------- structured generators ----------
ws = st.sampled_from(["", " ", "  ", "\t", " \t"])
bare = st.from_regex(r"[A-Za-z0-9_-]{1,8}", fullmatch=True)
esc = st.sampled_from(["\\n", "\\t", "\\b", "\\f", "\\r", "\\e", '\\"', "\\\\", "\\x41", "\\u00e9",
                       "\\U0001F600", "\\uD800", "\\U00110000", "\\q", "\\xZ1", "\\u12", "\\ "])
safe_ch = st.sampled_from(list("abcXYZ019 _-.,:;!?#[]{}=+é€☃😀'\t")) | text(max_size=1)
def _str_body(multi=False):
    return st.lists(safe_ch | esc | (st.sampled_from(["\n", "\\\n  ", '"', '""']) if multi else st.nothing()), max_size=8).map("".join)
basic_str = _str_body().map(lambda s: '"' + s + '"')
lit_str = st.lists(safe_ch, max_size=8).map(lambda l: "'" + "".join(l) + "'")
ml_basic = _str_body(True).map(lambda s: '"""' + s + '"""')
ml_lit = st.lists(safe_ch | st.sampled_from(["\n", "''", "'"]), max_size=8).map(lambda l: "'''" + "".join(l) + "'''")
key_part = bare | basic_str | lit_str | st.sampled_from(['""', "''", "a b", "1.2", "é"])
key = st.lists(key_part, min_size=1, max_size=4).flatmap(
    lambda ps: st.sampled_from([".", " . ", " .", ". "]).map(lambda sep: sep.join(ps)))

digits = st.from_regex(r"[0-9]{1,8}", fullmatch=True)
def under(s): return s
integer = st.one_of(
    st.integers(-10**30, 10**30).map(str),
    st.integers(0, 2**70).map(lambda i: "0x%x" % i), st.integers(0, 2**70).map(lambda i: "0o%o" % i),
    st.integers(0, 2**70).map(lambda i: "0b%s" % bin(i)[2:]),
    st.integers(0, 2**40).map(lambda i: "0X%x" % i),
    st.integers(1, 10**9).map(lambda i: "{:,}".format(i).replace(",", "_")),
    st.sampled_from(["+0", "-0", "00", "01", "+1", "1_", "_1", "1__0", "0x", "0x_1", "0xA_f", "0b2", "0o8",
                     "0x1_", "-0x1", "+0x1", "0_0", "٣", "1e", "0b_1", "0xfg"]),
)
floats = st.one_of(
    st.tuples(st.sampled_from(["", "+", "-"]), digits, st.sampled_from(["", "." + "5", ".25", ".0", "."]),
              st.sampled_from(["", "e5", "E-3", "e+10", "e", "e_1", "e1_0", "e999", "e-999"]))
    .map(lambda t: "".join(t)),
    st.sampled_from(["inf", "+inf", "-inf", "nan", "+nan", "-nan", "infx", "NaN", "Inf", "1_000.5", "1._5", "1.5_",
                     "0.0", "-0.0", "-0e0", "1e400", "-1e400", "5e-324", "1e-400", "0.1", "3.14159265358979323846264338",
                     ".5", "5.", "1.e3", "+.5", "00.5", "1E+2", "9_9.9_9e9_9"]),
)
two = lambda lo, hi: st.integers(lo, hi).map("{:02d}".format)
date_s = st.one_of(
    st.tuples(st.integers(0, 9999), two(0, 13), two(0, 32)).map(lambda t: "%04d-%s-%s" % t),
    st.sampled_from(["1988-02-29", "1900-02-29", "2000-02-29", "2001-02-29", "0001-01-01", "0000-01-01",
                     "9999-12-31", "2021-04-31", "2021-06-31", "1979-05-27", "2021-1-1", "٢٠٢١-01-01"]))
time_s = st.tuples(two(0, 25), two(0, 61), st.sampled_from(["", ":00", ":59", ":60", ":07"]),
                   st.sampled_from(["", ".1", ".123456", ".1234567", ".9999999999", ".", ".000000"])).map(
    lambda t: t[0] + ":" + t[1] + (t[2] + t[3] if t[2] else (t[3] if False else "")))
off = st.sampled_from(["", "Z", "z", "+00:00", "-00:00", "+05:30", "-08:00", "+23:59", "-23:59", "+24:00",
                       "+01:60", "+1:00", "+0100", "+01"])
datetime_s = st.one_of(
    date_s, time_s,
    st.tuples(date_s, st.sampled_from(["T", "t", " ", "  ", "_"]), time_s, off).map("".join),
    st.sampled_from(["1979-05-27T07:32:00Z", "1979-05-27 07:32:00", "1979-05-27T24:00:00", "1979-05-27T07:32",
                     "1979-05-27T07:32Z", "1979-05-27 ", "1979-05-27T", "07:32", "07:32:00.5", "1979-05-27T00:32:00.999999-07:00"]))

SCALARS = st.one_of(basic_str, lit_str, ml_basic, ml_lit, integer, floats, datetime_s,
                    st.sampled_from(["true", "false", "True", "tru", "trueX", "falsey", "", "@", "-", "+"]))
def _rec(children):
    arr = st.tuples(st.lists(children, max_size=4), st.sampled_from(["", ",", " , ", ",\n", "\n,"]),
                    st.sampled_from(["", " ", "\n", " # c\n", "\n# c\n"])).map(
        lambda t: "[" + t[2] + (", ".join(t[0]) if t[0] else "") + (t[1] if t[0] else "") + t[2] + "]")
    bad_arr = st.lists(children, min_size=1, max_size=3).map(lambda l: "[" + " ".join(l) + "]")
    it = st.lists(st.tuples(key, children), max_size=4).flatmap(
        lambda kv: st.sampled_from(["", ",", " ,"]).map(
            lambda tr: "{" + ", ".join(k + " = " + v for k, v in kv) + (tr if kv else "") + "}"))
    return st.one_of(arr, arr, it, it, bad_arr)
value = st.recursive(SCALARS, _rec, max_leaves=10)
comment = st.one_of(st.just(""), text(max_size=6).map(lambda s: " #" + s))
eol = st.sampled_from(["\n", "\n", "\n", "\r\n", "\r", "\n\n", "  \n", "\t\n"])
kv_line = st.tuples(ws, key, ws, st.sampled_from(["=", "=", "=", ":", " = "]), ws, value, ws, comment).map("".join)
header = st.tuples(st.sampled_from(["[", "[", "[[", "[[ "]), key, st.sampled_from(["]", "]", "]]", " ]", ""]), comment).map("".join)
# keep a small pool of keys so duplicates / redefinitions happen
pool_key = st.sampled_from(["a", "b", "a.b", "a.b.c", "b.c", '"a"', "'a'.b", "a . b", "c", "x.y", "a.c"])
pool_header = st.tuples(st.sampled_from(["[", "[", "[["]), pool_key, st.sampled_from(["]", "]", "]]"])).map(
    lambda t: t[0] + t[1] + t[2] if (t[0], t[2]) in (("[", "]"), ("[[", "]]")) or True else "")
pool_kv = st.tuples(pool_key, st.sampled_from(["1", "{}", "[]", "[{}]", "{c=1}", "{c.d=1}", "[1]", '"s"', "{a={}}"])).map(
    lambda t: t[0] + " = " + t[1])
line = st.one_of(kv_line, kv_line, header, pool_header, pool_kv, pool_kv, comment, st.just(""),
                 text(max_size=10))
doc = st.lists(line, max_size=10).flatmap(lambda ls: eol.map(lambda e: e.join(ls) + (e if ls else "")))

# valid-ish documents: well-formed lines only
good_scalar = st.one_of(
    st.integers(-10**20, 10**20).map(str), st.floats(allow_nan=False, allow_infinity=False).map(repr),
    basic_str.filter(lambda s: "\\u" not in s and "\\U" not in s and "\\q" not in s and "\\xZ" not in s and "\\ " not in s),
    lit_str, st.sampled_from(["true", "false", "inf", "-nan", "1979-05-27", "07:32:00", "1979-05-27T07:32:00-08:00", "0xdead_BEEF"]))
good_value = st.recursive(good_scalar, lambda c: st.one_of(
    st.lists(c, max_size=4).map(lambda l: "[" + ", ".join(l) + "]"),
    st.dictionaries(bare, c, max_size=3).map(lambda d: "{" + ", ".join(k + "=" + v for k, v in d.items()) + "}")), max_leaves=8)
good_doc = st.lists(st.one_of(
    st.tuples(bare, good_value).map(lambda t: "%s = %s" % t),
    st.tuples(st.lists(bare, min_size=1, max_size=3).map(".".join), good_value).map(lambda t: "%s = %s" % t),
    st.lists(bare, min_size=1, max_size=3).map(lambda l: "[" + ".".join(l) + "]"),
    st.lists(bare, min_size=1, max_size=3).map(lambda l: "[[" + ".".join(l) + "]]"),
), max_size=12).map("\n".join)

PF = st.sampled_from([None, "float", "decimal", "str", "list", "dict", "raise", "tuple", "none", "lambda_int"])
PFEXPR = {
    "float": "float", "decimal": "__import__('decimal').Decimal", "str": "str", "list": "lambda s: [s]",
    "dict": "lambda s: {}", "raise": "lambda s: 1/0", "tuple": "lambda s: (s,)", "none": "lambda s: None",
    "lambda_int": "lambda s: len(s)",
}
def call_loads(s, pf):
    if pf is None:
        return same("loads", s)
    return same("loads", s, parse_float=P(PFEXPR[pf]))

S = settings(max_examples=300, deadline=None)

@S
@given(doc, PF)
def test_loads_structured(s, pf): call_loads(s, pf)

@S
@given(good_doc, PF)
def test_loads_good(s, pf): call_loads(s, pf)

@S
@given(value, st.sampled_from(["", " ", "  # c"]))
def test_single_value(v, c): same("loads", "k = " + v + c)

@S
@given(st.lists(kv_line, max_size=5), st.sampled_from(["\n", "\r\n"]))
def test_kv_lines(ls, e): same("loads", e.join(ls))

@S
@given(text(max_size=40))
def test_loads_any_text(s): same("loads", s)

@S
@given(text(max_size=20), text(max_size=10))
def test_unicode_in_values(a, b):
    same("loads", 'k = "%s"\n# %s\n' % (a, b))
    same("loads", "k = '%s'\n" % a)
    same("loads", "k = '''%s'''\n" % a)
    same("loads", 'k = """%s"""\n' % a)
    same("loads", "'%s' = 1\n" % a)
    same("loads", '"%s" = 1\n' % a)
    same("loads", "# %s\n" % a)
    same("loads", "k = [%s]\n" % a)
    same("loads", "k = {%s}\n" % a)
    same("loads", "[%s]\n" % a)

@S
@given(st.sampled_from(CORPUS), st.data(), PF)
def test_corpus_mutation(base, data, pf):
    s = base
    for _ in range(data.draw(st.integers(0, 3))):
        if not s: break
        i = data.draw(st.integers(0, len(s)))
        op = data.draw(st.sampled_from(["del", "ins", "dup", "trunc", "swap"]))
        if op == "del": s = s[:i] + s[i + data.draw(st.integers(1, 5)):]
        elif op == "ins": s = s[:i] + data.draw(st.sampled_from(list("[]{}\"'=,.#\\\n \t\r0aT:-+") + ["\x00", "\x7f", "\ud800", "é", "'''", '"""', "[[", "]]"])) + s[i:]
        elif op == "dup": s = s[:i] + s[i:i + 20] + s[i:]
        elif op == "trunc": s = s[:i]
        else:
            j = data.draw(st.integers(0, len(s)))
            s = s[:min(i, j)] + s[max(i, j):] + s[min(i, j):max(i, j)]
    call_loads(s, pf)

@pytest.mark.parametrize("i", range(len(CORPUS)))
def test_corpus_exact(i):
    same("loads", CORPUS[i])
    same("loads", CORPUS[i].replace("\n", "\r\n"))
    same("loads", CORPUS[i], parse_float=P("__import__('decimal').Decimal"))

@S
@given(st.sampled_from(CORPUS))
def test_corpus_load_bytes(s):
    same("load", P("__import__('io').BytesIO(%r)" % s.encode("utf-8")))

# ---------- load ----------
@S
@given(st.one_of(doc, good_doc), PF)
def test_load_bytesio(s, pf):
    e = P("__import__('io').BytesIO(%r)" % s.encode("utf-8", "surrogatepass"))
    if pf is None: same("load", e)
    else: same("load", e, parse_float=P(PFEXPR[pf]))

@S
@given(st.binary(max_size=40))
def test_load_raw_bytes(b):
    same("load", P("__import__('io').BytesIO(%r)" % b))
    same("load", P("__import__('io').BytesIO(b'\\xef\\xbb\\xbf' + %r)" % b))

@S
@given(good_doc)
def test_load_wrong_modes(s):
    same("load", P("__import__('io').StringIO(%r)" % s))
    b = s.encode("utf-8", "surrogatepass")
    same("load", P("__import__('io').BytesIO(%r)" % b), parse_float=P("float"))
    same("load", P("__import__('io').BytesIO(%r)" % b), parse_float=P("lambda s: {}"))

def test_load_misc_objects():
    for e in ["None", "1", "'a=1'", "b'a=1'", "[]", "object()", "bytearray(b'a=1')",
              "__import__('io').BytesIO(b'')", "__import__('io').BytesIO(b'a=1\\r\\nb=2')",
              "type('R',(),{'read':lambda self: type('B',(),{'decode':lambda self: 'a = 1'})()})()",
              "type('R',(),{'read':lambda self: type('B',(),{'decode':lambda self: 5})()})()",
              "type('R',(),{'read':lambda self: type('B',(),{'decode':lambda self: 1/0})()})()",
              "type('R',(),{'read':lambda self: 1/0})()",
              "type('R',(),{'read':lambda self: 'a=1'})()",
              "type('R',(),{'read':lambda self: type('B',(str,),{})('x=1')})()",
              "type('R',(),{})()"]:
        same("load", P(e))

@given(st.one_of(st.none(), st.integers(), st.floats(), st.binary(max_size=5), st.lists(st.integers(), max_size=2),
                 st.dictionaries(st.text(max_size=2), st.integers(), max_size=2), st.booleans(), st.frozensets(st.integers(), max_size=2)))
def test_loads_wrong_types(x): same("loads", x)

def test_loads_caller_objects():
    for e in ["type('S',(str,),{})('a = 1')", "type('S',(str,),{'replace':lambda self,a,b: 'a = 2'})('x')",
              "type('S',(str,),{'replace':lambda self,a,b: 1/0})('x')",
              "type('S',(str,),{'replace':lambda self,a,b: 5})('x')",
              "type('S',(),{'replace':lambda self,a,b: 'q = [1]'})()",
              "type('S',(),{'replace':lambda self,a,b: (_ for _ in ()).throw(TypeError('t'))})()",
              "type('S',(),{'replace':lambda self,a,b: (_ for _ in ()).throw(AttributeError('t'))})()",
              "type('S',(),{'replace':lambda self,a,b: (_ for _ in ()).throw(KeyError('t'))})()",
              "b'a=1'", "bytearray(b'a=1')", "type('Foo',(),{})()", "None"]:
        same("loads", P(e))

# parse_float behaviours
def test_parse_float_cases():
    doc_ = "a = 1.5\nb = [inf, -inf, nan, +nan, 1e3, 1_0.5]\nc = {d = 2.5e-3}\ne = 7\nf=0x1.0\n"
    for e in ["float", "str", "__import__('decimal').Decimal", "lambda s: s.upper()", "lambda s: []", "lambda s: {}",
              "lambda s: [1]", "lambda s: 1/0", "lambda s: None", "lambda s: type('D',(dict,),{})()",
              "lambda s: type('L',(list,),{})()", "lambda s: (1,)", "lambda s: set()", "int", "lambda s: float(s)*2",
              "lambda s: (_ for _ in ()).throw(KeyError(s))", "lambda s: print(s) or 1", "len", "None", "5",
              "__import__('fractions').Fraction", "type('F',(float,),{})", "lambda s: s.encode()"]:
        same("loads", doc_, parse_float=P(e))
        same("loads", "x = 1.5", parse_float=P(e))
    same("loads", "x=1", parse_float=P("None"))
    same("loads", "x=1.0", parse_float=P("None"))
    same("loads", "x=1.0", parse_float=None)
    same("loads", "x=1.0", parse_float=1)

@given(st.sampled_from(["1.5", "inf", "nan", "-inf", "+nan", "1e3"]), st.sampled_from(["float", "str", "len"]))
def test_parse_float_small(v, e):
    same("loads", "x = " + v, parse_float=P(PFEXPR.get(e, e)))

def test_kwargs_and_calls():
    same("loads")
    same("loads", "a=1", "b")
    same("loads", "a=1", parse_float=P("float"), foo=1)
    same("loads", __s="a=1")
    same("load")
    same("load", P("__import__('io').BytesIO(b'a=1')"), P("float"))
    same("load", P("__import__('io').BytesIO(b'a=1')"), parse_float=P("float"), x=1)
    same("load", __fp=P("__import__('io').BytesIO(b'a=1')"))

# ---------- limits / recursion ----------
@given(st.integers(0, 450), st.sampled_from(["[", "{a="]))
def test_nesting(n, op):
    cl = "]" if op == "[" else "}"
    same("loads", "k = " + op * n + "1" + cl * n)

@pytest.mark.parametrize("n", [1, 399, 400, 401, 402, 500, 1000, 5000])
@pytest.mark.parametrize("kind", ["arr", "tbl", "mixed", "unclosed"])
def test_nesting_fixed(n, kind):
    if kind == "arr": s = "k = " + "[" * n + "]" * n
    elif kind == "tbl": s = "k = " + "{a=" * n + "1" + "}" * n
    elif kind == "mixed": s = "k = " + "[{a=" * (n // 2) + "1" + "}]" * (n // 2)
    else: s = "k = " + "[" * n
    same("loads", s)

@pytest.mark.parametrize("n", [1, 999, 1000, 1001, 1002, 1500, 3000])
@pytest.mark.parametrize("form", ["kv", "header", "list", "inline"])
def test_key_parts(n, form):
    k = ".".join(["a"] * n)
    s = {"kv": k + " = 1", "header": "[" + k + "]", "list": "[[" + k + "]]", "inline": "x = {" + k + " = 1}"}[form]
    same("loads", s)
    same("loads", ".".join(f'"{i}"' for i in range(n)) + " = 1")

@pytest.mark.parametrize("n", [1, 4299, 4300, 4301, 5000, 10000])
def test_big_ints(n):
    for pre in ["", "-", "+"]:
        same("loads", "a = %s1%s" % (pre, "0" * (n - 1)))
        same("loads", "a = %s%s" % (pre, "9" * n))
    same("loads", "a = 0x" + "f" * n)
    same("loads", "a = 0b" + "1" * (n * 4))
    same("loads", "a = 0o" + "7" * n)
    same("loads", "a = 1." + "5" * n)
    same("loads", "a = 1_" + "0_" * 100 + "0")
    same("loads", "a = 1" + "_0" * (n // 2))

@pytest.mark.parametrize("s", [
    "a = 9223372036854775807", "a = 9223372036854775808", "a = -9223372036854775808", "a = -9223372036854775809",
    "a = 18446744073709551616", "a = 0xffffffffffffffff", "a = 1e308", "a = 1e309", "a = -1e309", "a = 1e-324", "a = 2.5e-324",
    "a = 0.1e1", "a = 123456789012345678901234567890.123456789e-5", "a = -0.0", "a = +0.0", "a = 0e0", "a = 0e-0",
    "a=1_000", "a=1_000.000_1", "a=1e1_0", "a=-inf", "a=+inf", "a=nan", "a=inf", "a=-nan", "a=+nan", "a=infinity", "a=nanx",
    "a = 1__0", "a = 1_", "a = 0_1", "a = 1.", "a = .1", "a = 1.e1", "a = 1e", "a = 1e+", "a = 0x", "a = 0xG", "a = 0b102", "a=0o78",
    "a = 0x_1", "a = 0xDEAD_beef", "a = 0Xff", "a = 0B1", "a = 0O7", "a = +0x1", "a = -0b1", "a = 00", "a = +00", "a = 1 2",
    "a = 1,", "a = 1.5.5", "a = 1e5e5", "a = 12abc", "a = 1979-05-27x", "a = 1979-05-27T07:32:00Zx", "a = 1979-05-27 07:32:00 +05:30",
    "a = 2021-02-29", "a = 2020-02-29", "a = 2021-13-01", "a = 2021-00-10", "a = 2021-04-31", "a = 0000-01-01", "a = 9999-12-31T23:59:59.999999-23:59",
    "a = 9999-12-31T23:59:59Z", "a = 0001-01-01T00:00:00+23:59", "a = 0001-01-01T00:00:00+00:00",
    "a = 1979-05-27T07:32:00.1234567891Z", "a = 07:32", "a = 07:32:00.123456789", "a = 24:00", "a = 23:60", "a = 23:59:60", "a = 7:32",
    "a = 1979-05-27T07:32:00+05:30\nb = 1979-05-27T07:32:00+05:30\n", "a=1979-05-27t07:32:00z", "a=1979-05-27 07:32",
    "a=1979-05-27T07:32:00.Z", "a=1979-05-27T07:32:00,5", "a=1979-5-27", "a = 1979-05-27 # c", "a = 1979-05-27T", "a = 1979-05-27 T07:32",
    "a = ٣", "a = ١٢", "a = 1٢", "a = 0x٣", "a = 1.٣", "a = ٢٠٢١-٠١-٠١", "a = 1e٣", "a = ０", "a = 2021-01-01T٠٧:32:00",
    "a = true", "a = false", "a = True", "a = trueish", "a = t", "a = [true,false]", "a = tru", "a=fals",
])
def test_scalars_fixed(s):
    same("loads", s)
    same("loads", s, parse_float=P("str"))

def test_tz_identity():
    # equal offsets reuse the same timezone object in the original
    same("loads", "a = 1979-05-27T07:32:00+05:30\nb = 1979-06-27T07:32:00+05:30\nc=1979-05-27T07:32:00-05:30\nd=1979-05-27T07:32:00Z\ne=1979-05-27T07:32:00+00:00\nf=1979-05-27T07:32:00-00:00")
    same("loads", "a = [1979-05-27T07:32:00+05:30, 1979-05-27T07:32:00+05:30, 1979-05-27T07:32:00+05:30]")

# ---------- fixed structure cases ----------
STRUCT = [
    "", "\n", "\n\n\n", "   ", "\t", "# c", "# c\n", "#\x00", "# \x7f", "# \x1f\n", "#\t\n", "#\r", "#\r\n", "\r\n", "\r", "a=1\r\nb=2\r\n", "a=1\rb=2",
    "a = 1\n\x00", "\ufeffa = 1", "a = 1 \ufeff", "a\u00a0= 1", "a =\u00a01", "a = 1\u2028", "a = 1 # \u2028\u0085", "\x0b", "\x0c", "a=1\x0c",
    "a = 1 b = 2", "a = 1 # c\nb = 2", "a =", "a", "= 1", "a = = 1", "a == 1", "a b = 1", "a.b.c = 1\na.b.d = 2", "a.b = 1\na = 2", "a = 1\na.b = 2",
    "a = 1\na = 2", "a = 1\n[a]", "[a]\n[a]", "[a]\n[a.b]\n[a]", "[a.b]\n[a]", "[a]\nb.c = 1\n[a.b]", "[a]\nb.c = 1\n[a.b.d]", "[a]\nb.c=1\n[a.b.c]",
    "a.b.c = 1\n[a.b]", "a.b.c = 1\n[a]", "a.b = 1\n[a]\nc = 2", "[a]\n[b]\n[a.c]\n[a.c.d]", "[[a]]\n[a]", "[a]\n[[a]]", "[[a]]\n[[a]]\nb=1\n[[a.c]]",
    "[[a]]\nb = 1\n[[a]]\nb = 2", "[[a.b]]\n[[a.b]]", "[a]\nb=1\n[[a.b]]", "a = [1]\n[[a]]", "a = [{b=1}]\n[[a]]", "a = []\n[[a]]", "a = {}\n[a]", "a = {}\n[a.b]",
    "a = {b=1}\n[a.c]", "a = {b={}}\na.b.c = 1", "a = {b=1}\na.c = 2", "a={}\na.b=1", "a = [{b=1}]\n[a.c]", "[[a]]\n[a.b]\n[a.b.c]\n[[a]]\n[a.b]", "[[a]]\nb.c=1\n[a.b]",
    "[[a]]\n[[a.b]]\n[[a]]\n[[a.b]]", "[a.b]\n[a]\n", "[a]\nb=1\n[a]", "[ a . b ]\nc=1", "[a . b]\n[ a.b ]", "[a]b=1", "[a] b=1", "[a] # c", "[a]]", "[[a]", "[[a]]]", "[a", "[[a", "[", "[[", "[]", "[[]]", "[ ]", "[.a]", "[a.]", "[a..b]",
    "[\"a\"]\n[a]", "['a']\n[\"a\"]", "[a.\"b\"]\n[a.b]", "[\"a.b\"]\n[a.b]", "[a]\n\"b\" = 1\nb = 2", "'' = 1\n\"\" = 2", "'' = 1\n'' = 2", "\"\".\"\" = 1",
    "a = [1, 2,]", "a = [1, 2,,]", "a = [,]", "a = [,1]", "a = [1 2]", "a = [1,\n2\n]", "a = [\n# c\n1, # c\n 2 # c\n,\n]", "a = [1, \"a\"]", "a = [[1],[\"a\"]]", "a = [", "a = [1", "a = [1,", "a = [#c", "a = [1 # c", "a=[ ]", "a=[\n]", "a = [[[]]]", "a = [[],[],]",
    "a = {}", "a = { }", "a = {\n}", "a = {b=1,}", "a = {b=1, c=2}", "a = {b=1,,c=2}", "a = {,}", "a = {b=1\n}", "a = {\nb=1,\nc=2\n}", "a = {b=1 # c\n}", "a = {b}", "a = {b=}", "a = {b=1 c=2}", "a = {b=1", "a = {b=1,", "a = {b=1, b=2}", "a = {b.c=1, b.d=2}",
    "a = {b.c=1, b={}}", "a = {b={}, b.c=1}", "a = {b={c=1}, b.d=2}", "a = {b=[1], b.c=2}", "a = {b.c=1, b.c.d=2}", "a = {b=1, b.c=2}", "a = {b.c.d=1, b.c=2}", "a = {b={c=1}, d=2}", "a = {\"b\"=1, 'b'=2}", "a = {b.c = 1, b . d = 2}",
    "a = {b = {c = {d = [{e = 1}]}}}", "a = [{b=1},{b=2}]", "a = {b = [1,2,{c=3}]}", "a = {b=[]}\na.b = 1", "a = {b=[]}\n[a.b]", "a = {b={}}\n[a.b]", "a.b=[]\na.b.c=1", "a = [[]]\n[[a]]", "a=[]\na.b=1",
    "a = 1\n[a.b]", "a = 1\n[[a]]", "a = 1\n[[a.b]]", "a.b = 1\n[[a.b.c]]", "[a]\nb = 1\n[a.b.c]", "[a]\nb = 1\n[[a.b]]", "[a.b]\nc=1\n[a]\nb.c = 2", "[a]\nb.c = 1\n[a]", "a.b.c=1\na.b.d=2\n[a.e]\n[a.b.f]",
    "a.b=1\n[x]\na.c=2\n[a]\nd=3", "[a]\nb.c=1\n[d]\n[a.b.e]", "[a.b.c]\n[a]\nb.d=1", "[a.b.c]\n[a]\nd=1\nb.e = 1", "[x.y.z]\n[x]\ny.w = 1", "[x.y.z]\n[x]\ny.z.w = 1",
    'a = "x"', 'a = "', 'a = "x', 'a = "x\ny"', 'a = "x\\', 'a = "\\"', 'a = "\\"\\""', 'a = "\\u00"', 'a = "\\u00zz"', 'a = "\\uD800"', 'a = "\\uDFFF"', 'a = "\\uE000"', 'a = "\\U0010FFFF"', 'a = "\\U00110000"', 'a = "\\UFFFFFFFF"', 'a = "\\U0000D800"', 'a = "\\x41"', 'a = "\\x4"', 'a = "\\e"', 'a = "\\a"', 'a = "\\v"', 'a = "\\0"', 'a = "\\/"', 'a = "\\ "', 'a = "\\\n"', 'a = "\\\t"',
    'a = "\\u0000\\u007f\\u001f"', 'a = "\t"', 'a = "\x00"', 'a = "\x1f"', 'a = "\x7f"', 'a = "\x80"', 'a = "\ud800"', 'a = "\udfff"', 'a = "é😀"', 'a = "\\u00E9\\u00e9"', 'a = "\\uFFFF"', 'a = "\\uFEFF"',
    'a = """"""', 'a = """\n"""', 'a = """\n\n"""', 'a = """\r\nx"""', 'a = """x"""', 'a = """x""""', 'a = """x"""""', 'a = """x""""""', 'a = """x""""""""', 'a = """x"y""""', 'a = """"x"""', 'a = """""x"""', 'a = """x', 'a = """x""', 'a = """x"',
    'a = """\\\n   x"""', 'a = """x\\\n\n\n   y"""', 'a = """x \\   \n y"""', 'a = """x \\ y"""', 'a = """x \\   """', 'a = """x\\\t"""', 'a = """x\\ """', 'a = """x \\\ty"""', 'a = """x\\ \n"""', 'a = """x\\  \ny"""', 'a = """x\\\r\ny"""',
    'a = """\t\n\x00"""', 'a = """\x7f"""', 'a = """\r"""', 'a = """\\q"""', 'a = """\\u12"""', 'a = """\\\\"""', 'a = """\\"""""', 'a = """\\""""', 'a = """ ""\\"" """', 'a = """\\\n"""', 'a = """\\ \\\n\\\n"""', 'a = """\\',
    "a = ''", "a = 'x'", "a = '", "a = 'x\ny'", "a = '\\'", "a = '\t'", "a = '\x00'", "a = '\x7f'", "a = '\x1f'", "a = 'é\ud800'", "a = '\"'", "a = '\\n'",
    "a = ''''''", "a = '''\n'''", "a = '''\n\n'''", "a = '''x'''", "a = '''x''''", "a = '''x'''''", "a = '''x''''''", "a = '''x'y''''", "a = ''''x'''", "a = '''''x'''", "a = '''x", "a = '''x''", "a = '''\\\n'''", "a = '''\t\n'''", "a = '''\x00'''", "a = '''\x7f'''", "a = '''\r\n'''", "a = '''\r'''",
    "a = '''\nx\ny\n'''", "a = '''x\\'''", "a = ''' ''x'' '''",
    "'a' = 1", "\"a\" = 1", "'a b' = 1", "\"a\\tb\" = 1", "\"a\\u00e9\" = 1", "a-b_c1 = 1", "1 = 1", "-1 = 1", "_ = 1", "1.2 = 3", "a. b . c = 1", "a .b = 1", "'a'.\"b\".c = 1", "é = 1", "a\u0661 = 1", "ß = 1", "'' = 1", "\"\" = 1", "\"\\\n\" = 1", "'\n' = 1", "\"\n\" = 1", "\"\x00\"=1", "'\x00'=1", "a.'b'.\"c\" = 1", "a.\"b\"c = 1", "'a''b' = 1", "\"a\"\"b\" = 1", "\"a\"b = 1", "a'b' = 1", "a\"b\" = 1", "'''a''' = 1", '"""a""" = 1', "a. = 1", ".a = 1", "a..b = 1", "a.\n b = 1", "a = 1.2.3", "\"\\ud800\" = 1", "'\ud800' = 1",
    "a = inf\nb = -inf\nc = +inf\nd = nan\ne = -nan\nf = +nan", "a = infx", "a = inff", "a = in", "a = na", "a = -in", "a = +na", "a = Inf", "a = nan nan", "a = -", "a = +", "a = @", "a = ", "a = \n", "a = # c", "a = \"x\" \"y\"", "a = 'x' 'y'", "a = 1 # \u0000", "a = 1 # \x7f", "a = 1 # é\ud800\n", "a = 1 #\x00\n", "a = 1 #\x1f", "a = 1 #\x08",
]

@pytest.mark.parametrize("i", range(len(STRUCT)))
def test_struct_fixed(i):
    s = STRUCT[i]
    same("loads", s)
    same("loads", s.replace("\n", "\r\n"))
    same("loads", s, parse_float=P("str"))

# ---------- TOMLDecodeError ----------
ERR_ARGS = st.tuples(
    st.one_of(text(max_size=8), st.sampled_from(["", "m", "msg 'q'"])),
    st.one_of(text(max_size=12), st.sampled_from(["", "a\nb\nc", "\n", "x\n\ny", "\r\n", "abc\n"])),
    st.one_of(st.integers(-8, 20), st.sampled_from([0, 1, 2**70, -2**70, True, False])))

@S
@given(ERR_ARGS)
def test_error_ctor(t):
    msg, d, pos = t
    pair = same("TOMLDecodeError", msg, d, pos)
    for a in ["msg", "doc", "pos", "lineno", "colno", "args"]:
        pair.get(a)

@S
@given(ERR_ARGS)
def test_error_ctor_kw(t):
    msg, d, pos = t
    same("TOMLDecodeError", msg=msg, doc=d, pos=pos)
    same("TOMLDecodeError", msg, doc=d, pos=pos)
    same("TOMLDecodeError", msg, d, pos=pos)

@S
@given(st.lists(st.one_of(st.none(), st.integers(-3, 3), text(max_size=4), st.floats(), st.binary(max_size=3), st.booleans(),
                          st.lists(st.integers(), max_size=2)), max_size=5))
def test_error_free_form(args):
    same("TOMLDecodeError", *args)

def test_error_misc():
    for a in [(), ("m",), ("m", "d"), ("m", "d", 1, 2), ("m", "d", 1.5), ("m", 1, 2), (1, "d", 2), ("m", "d", None), ("m", "d", 5), ("m", "abc", 3),
              ("m", "abc", 2), ("m", "a\nb", 2), ("m", "a\nb", 1), ("m", "a\nb", -1), ("m", "abc", -1), ("m", "\nabc", -4), ("m", "a\nb\nc", -2),
              ("m", "a\nb", True), (b"m", "d", 1), ("m", b"d", 1), ("m", "d", 1, "x", "y"), ("m", "d", 2**64), ("m", "a\n", 2)]:
        same("TOMLDecodeError", *a)
    same("TOMLDecodeError", "m", "d", 1, extra=1)
    same("TOMLDecodeError", "m", "d", pos=1, bogus=2)
    same("TOMLDecodeError", msg=None)
    same("TOMLDecodeError", doc="d")
    same("TOMLDecodeError", pos=3)
    same("TOMLDecodeError", "m", pos=3)
    same("TOMLDecodeError", "m", "x", pos="3")
    for e in ["type('I',(int,),{})(2)", "type('S',(str,),{})('abc')"]:
        if "I" in e: same("TOMLDecodeError", "m", "abc", P(e))
        else: same("TOMLDecodeError", P(e), "abc", 1)
    same("TOMLDecodeError", "m", P("type('S',(str,),{})('a\\nb')"), 2)

@S
@given(st.one_of(doc, good_doc))
def test_error_attrs_from_parse(s):
    # the exception attributes are compared as part of the exception by same(); exercise both CRLF and LF
    same("loads", s)
    same("loads", s.replace("\n", "\r\n"))
    same("loads", s + "\n=")
    same("loads", "\n" * 3 + s + "\x00")

def test_error_subclass_use():
    pair = same("TOMLDecodeError", "m", "a\nb", 3)
    for m in ["__str__", "__repr__", "with_traceback"]:
        try:
            pair.call(m) if m != "with_traceback" else pair.call(m, None)
        except Exception:
            pass
    same("TOMLDecodeError", "Invalid value", "a = ?", 4)
    same("TOMLDecodeError", "m", "a\r\nb", 3)


# ---------- recursion boundary with quoted-string leaves (strengthen) ----------
_LEAVES = ['"s"', "'s'", '"""s"""', "'''s'''", '"\\n"', '1', 'true', '1.5', '1979-05-27', '[]', '{}']

@pytest.mark.parametrize("leaf", _LEAVES)
@pytest.mark.parametrize("kind", ["arr", "tbl", "mixed"])
def test_nesting_leaf_boundary(leaf, kind):
    for n in range(385, 406):
        if kind == "arr":
            s = "k = " + "[" * n + leaf + "]" * n
        elif kind == "tbl":
            s = "k = " + "{a=" * n + leaf + "}" * n
        else:
            m = n // 2
            s = "k = " + "[{a=" * m + leaf + "}]" * m
        same("loads", s)

@pytest.mark.parametrize("leaf", _LEAVES)
def test_nesting_leaf_boundary_multi(leaf):
    for n in range(385, 406):
        same("loads", "k = " + "[" * n + leaf + ", " + leaf + "]" * 0 + "]" * n)
        same("loads", "k = " + "[" * n + leaf + "]" * n + "\nj = " + leaf)
        same("loads", "[t]\nk = " + "{a=" * n + leaf + "}" * n)
        same("loads", "[[t]]\nk = " + "[" * n + leaf + "]" * n)
