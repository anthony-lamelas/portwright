from hypothesis import given, strategies as st, settings
from portwright.compare import same

digs = st.text("0123456789", min_size=1, max_size=40)
tie = st.builds(lambda p, z: p + "5" + "0" * z, st.text("0123456789", min_size=1, max_size=30), st.integers(0, 10))
def dotted(s, pos):
    pos = pos % (len(s) + 1)
    return s[:pos] + "." + s[pos:]
big = st.builds(dotted, st.one_of(digs, tie), st.integers(0, 45))
bigint = st.one_of(digs, tie)
num = st.one_of(big, bigint, st.sampled_from(["0.5", "0.25", "1.5", "2.5", "0.1", "0.3", "1e", "1.1", "0.7"]))
small = st.sampled_from(["0.1", "0.3", "1.1", "2.7", "0.25", "3.3", "1e-1".replace("e-1", ""), "0.000001", "7.9", "100.01", "123456789.123456789"])
UN = {"w": ["w", "weeks"], "d": ["d", "days"], "h": ["h", "hours"], "m": ["m", "min"], "s": ["s", "secs"]}

@st.composite
def expr(draw, nums, secs):
    keys = draw(st.lists(st.sampled_from("wdhm"), min_size=1, max_size=4, unique=True).map(lambda l: sorted(l, key="wdhm".index)))
    out = " ".join(draw(nums) + " " + draw(st.sampled_from(UN[k])) for k in keys)
    t = draw(secs)
    if t is not None:
        out += " " + t + " s"
    return out

secs_opts = st.one_of(st.none(), st.integers(0, 10**30).map(str), st.integers(0, 10**30).map(str))
fsecs = st.one_of(st.none(), small, big)
sg = st.sampled_from(["", "-", "+"])

@settings(max_examples=3000, deadline=None)
@given(sg, expr(num, secs_opts))
def test_decimal_rounding(sign, s):
    same("parse", sign + s)

@settings(max_examples=2000, deadline=None)
@given(sg, expr(small, secs_opts))
def test_decimal_small(sign, s):
    same("parse", sign + s)

@settings(max_examples=3000, deadline=None)
@given(sg, expr(st.one_of(small, num), st.one_of(small, big)))
def test_float_sum(sign, s):
    same("parse", sign + s)

@settings(max_examples=1000, deadline=None)
@given(st.lists(st.one_of(small, big), min_size=1, max_size=4), st.lists(st.sampled_from("wdhm"), min_size=4, max_size=4, unique=True))
def test_float_sum_mixed(ns, _):
    s = " ".join(f"{n} {u}" for n, u in zip(ns, ["w", "d", "h", "m"])) + " 0.3 s"
    same("parse", s)
    same("parse", "-" + s)

@given(st.sampled_from(["1.5.", ".5", "5.", ".", "..", "1..2", "1.2.3 m", "1.5 m", ".5 h 3 s", "5. m", "0.0 m", "00.00 d"]), st.sampled_from(["", " 2 s", " 2.5 s"]))
def test_dec_parse(a, b):
    same("parse", a + b)
    same("parse", "1 w " + a + " m" + b)
    same("parse", "1 w " + a + " d" + b)
