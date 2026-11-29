from hypothesis import given, strategies as st, settings
from portwright.compare import same, PythonExpression
from portwright.compare.strategies import text

num = st.one_of(
    st.integers(0, 10**6).map(str),
    st.integers(0, 999).map(lambda i: f"{i}.{i%7}"),
    st.from_regex(r"[0-9]{0,3}\.[0-9]{0,3}", fullmatch=True),
    st.from_regex(r"[0-9.]{1,6}", fullmatch=True),
    st.sampled_from(["0", "00", "٣", "١٢", "1٣", "4.1", "0.1", "2.5", "1e3", "٣.٥", "9" * 30, "0." + "9" * 30]),
    st.integers(0, 10**400).map(str),
)
units = {
    "w": ["w", "wk", "wks", "week", "weeks", "W", "WEEKS"],
    "d": ["d", "dy", "dys", "day", "days", "D", "Days"],
    "h": ["h", "hr", "hrs", "hour", "hours", "H", "HOURS"],
    "m": ["m", "min", "mins", "minute", "minutes", "M", "MIN", "mın", "MİN", "mınutes"],
    "s": ["s", "sec", "secs", "second", "seconds", "S", "ſ", "ſec", "SECONDS"],
}
ws = st.sampled_from(["", " ", "  ", "\t", "\n", "\r\n", " ", " ", "\x1c", "\x85", "　", "​"])
sep = st.sampled_from(["", ",", "/", ", ", " , ", " / ", ";", ",,"])

@st.composite
def unit_part(draw, k):
    return draw(num) + draw(ws) + draw(st.sampled_from(units[k]))

@st.composite
def unit_expr(draw):
    keys = draw(st.lists(st.sampled_from("wdhms"), max_size=5, unique=True).map(lambda l: sorted(l, key="wdhms".index)))
    out = ""
    for k in keys:
        out += draw(ws) + draw(unit_part(k)) + draw(sep) + draw(ws)
    return out

d2 = st.one_of(st.integers(0, 99).map(lambda i: f"{i:02d}"), st.integers(0, 999).map(str),
               st.integers(0, 99).map(lambda i: f"{i:02d}.{i}"), st.sampled_from(["٠٥", "5", "05.", "05.5٣", "60", "99.999"]))
d1 = st.one_of(st.integers(0, 99).map(str), st.integers(0, 10**5).map(str), st.sampled_from(["٣", "007", ""]))
clock = st.one_of(
    st.builds(lambda a, b: f"{a}:{b}", d1, d2),
    st.builds(lambda a, b: f":{b}", d1, d2),
    st.builds(lambda a, b, c: f"{a}:{b}:{c}", d1, d2, d2),
    st.builds(lambda a, b, c, d, s: f"{a}{s}{b}:{c}:{d}", d1, d2, d2, d2, st.sampled_from([":", "-", "-"])),
    st.builds(lambda u, a, b, c: f"{u}{a}:{b}:{c}", unit_expr(), d1, d2, d2),
)
sign = st.sampled_from(["", "", "+", "-", " - ", "\n+ ", "--", "+-", " - "])
body = st.one_of(unit_expr(), clock, text(max_size=12),
                 st.lists(st.sampled_from(list("0123456789.:-,/ ") + ["s", "m", "h", "d", "w", "min", "hours", "\n"]), max_size=12).map("".join))
trail = st.sampled_from(["", "", "", " ", "\n", "x", " ", "\x00"])
full = st.builds(lambda a, b, c, d: a + b + c + d, ws, sign, body, trail)
gran = st.sampled_from(["seconds", "minutes", "Minutes", "", "hours", None, "minute"])

@settings(max_examples=600, deadline=None)
@given(full)
def test_parse_default(s):
    same("parse", s)
    same("timeparse.timeparse", s)

@settings(max_examples=800, deadline=None)
@given(full, gran)
def test_gran(s, g):
    same("timeparse.timeparse", s, g)
    same("parse", s, granularity=g)

@settings(max_examples=300, deadline=None)
@given(full)
def test_minutes_kw(s):
    same("parse", s, "minutes")
    same("parse", sval=s, granularity="minutes")

@settings(max_examples=200, deadline=None)
@given(text(max_size=30), gran)
def test_arbitrary(s, g):
    same("parse", s, g)

@given(st.sampled_from(["1:24", ":22", "1 minute, 24 secs", "1m24s", "1.2 minutes", "1.2 seconds", "- 1 minute", "+ 1 minute",
    "4.1m", "0.1m", "1.1h", "1.5d2.5s", "1:30", "1:30.5", "1:2:3", "1-02:03:04", "1w2d3h4m5s", "1.2.3", ".", "", " ", "-", "1:", "1 m 1", "2:03:04.5",
    "1 hour\n2 minutes", "1 min 1.5 s", "\x00", "1\n2h", "1e5s", "1_0s"]), gran)
def test_known(s, g):
    same("parse", s, g)
    same("parse", s)

@settings(max_examples=100, deadline=None)
@given(st.one_of(st.integers(1, 5000), st.sampled_from([4299, 4300, 4301, 4302])), st.sampled_from(["", "s", " min", ".5s", ":00", "d", "m"]), st.sampled_from(["1", "9", "٣"]))
def test_bigdigits(n, suf, dg):
    same("parse", dg * n + suf)
    same("parse", dg * n + suf, "minutes")
    same("parse", "1:" + dg * n)

@given(st.sampled_from(["1.5s", "1e308s", "1" + "0"*308 + "s", "1" + "0"*308 + ".5s", "9"*400 + "w", "9"*400 + ".5w", "9"*30+".5h", "0."+"9"*40+"m", "1"+"0"*40+".5s",
    "1.0000000000000000000000000001w", "0.1w0.2d0.3h0.4m0.5s", "0.1h0.2m0.3s"]))
def test_numeric_edge(s):
    same("parse", s)
    same("parse", "-" + s)

@given(st.one_of(st.none(), st.integers(), st.floats(), st.binary(), st.lists(st.text(max_size=3), max_size=2), st.booleans(), st.just(b"1s"), st.just(bytearray(b"1s"))), gran)
def test_nonstr(x, g):
    same("parse", x, g)
    same("parse", x)

@given(st.sampled_from(["1:30", "1:30.5", "1h2:30", "5:00", "1d2:00", "1.5:30"]),
       st.one_of(gran, st.integers(), st.just(PythonExpression("type('E',(),{'__eq__':lambda s,o:True})()")),
                 st.just(PythonExpression("type('E',(),{'__eq__':lambda s,o:False})()"))))
def test_gran_values(s, g):
    same("parse", s, g)
