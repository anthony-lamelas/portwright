from hypothesis import given, strategies as st
from portwright.compare import same, get, PythonExpression as PE
from portwright.compare.strategies import text
from portwright.compare.session import Pair
from helpers import *

d2 = st.integers(0, 99).map(lambda n: f"{n:02d}")


@st.composite
def iso_date(draw, valid=False):
    y = f"{draw(st.one_of(st.integers(1, 9999), st.integers(1900, 2100)) if valid else st.one_of(st.integers(1, 9999), st.integers(1900, 2100), st.just(0))):04d}"
    kind = draw(st.sampled_from(["ymd", "ymd_c", "ym", "y", "wd", "wd_c", "w", "w_c"] + ([] if valid else ["bad"])))
    bad = [] if valid else [st.integers(0, 14)]
    m = draw(st.one_of(*[st.integers(1, 12)]*6, *bad)); d = draw(st.one_of(*[st.integers(1, 28)]*6, *([] if valid else [st.integers(0, 33)])))
    w = draw(st.one_of(*[st.integers(1, 52)]*6, *([] if valid else [st.integers(0, 55)]))); wd = draw(st.one_of(*[st.integers(1, 7)]*6, *([] if valid else [st.integers(0, 9)])))
    if kind == "ymd": return f"{y}{m:02d}{d:02d}"
    if kind == "ymd_c": return f"{y}-{m:02d}-{d:02d}"
    if kind == "ym": return f"{y}-{m:02d}"
    if kind == "y": return y
    if kind == "wd": return f"{y}W{w:02d}{wd}"
    if kind == "wd_c": return f"{y}-W{w:02d}-{wd}"
    if kind == "w": return f"{y}W{w:02d}"
    if kind == "w_c": return f"{y}-W{w:02d}"
    return draw(text(max_size=10))


@st.composite
def iso_tz(draw, valid=False):
    if valid:
        return draw(st.sampled_from(["", "Z", "+00:00", "-00:00", "+05:30", "-0800", "+01", "-12", "+0000", "+14:00", "+03:00", "-04:00", "+05:45"]))
    return draw(st.sampled_from(["", "", "Z", "Z", "+00:00", "+03:00", "-04:00", "+05:45", "-00:00", "+05:30", "-0800", "+01", "-12", "+0000", "+14:00", "+24:00", "+05:60", "z", "+5", "+05:3", "−05:00", "+99:99"]))


@st.composite
def iso_time(draw, valid=False):
    h = draw(st.one_of(*[st.integers(0, 23)]*6, *([] if valid else [st.integers(0, 30)]))); mi = draw(st.one_of(*[st.integers(0, 59)]*6, *([] if valid else [st.integers(0, 61)]))); s = draw(st.one_of(*[st.integers(0, 59)]*6, *([] if valid else [st.integers(0, 61)])))
    frac = draw(st.sampled_from(["", ".5", ".123456", ",25", ".000"] + ([] if valid else [".1234567891", "."])))
    kind = draw(st.sampled_from(["h", "hm", "hms", "hc", "hmc", "hmsc"]))
    t = {"h": f"{h:02d}", "hm": f"{h:02d}{mi:02d}", "hms": f"{h:02d}{mi:02d}{s:02d}", "hc": f"{h:02d}",
         "hmc": f"{h:02d}:{mi:02d}", "hmsc": f"{h:02d}:{mi:02d}:{s:02d}"}[kind]
    if kind in ("hms", "hmsc", "hm", "hmc") and draw(st.booleans()):
        t += frac
    return t + draw(iso_tz(valid))


@st.composite
def iso_full(draw, valid=False):
    s = draw(iso_date(valid))
    if draw(st.integers(0, 5)) > 0:
        s += draw(st.sampled_from(["T"] * 8 + ([] if valid else [" ", "t", "x"]))) + draw(iso_time(valid))
    return s if valid else draw(maybe_mutate(st.just(s)))


as_arg = lambda s: st.sampled_from([s, s.encode("utf-8", "surrogatepass") if False else s])


@given(iso_full())
def test_isoparse_func(s):
    same("parser.isoparse", s)


@given(iso_full(), st.sampled_from([None, "T", " ", "x", "TT", "", "é", "-"]))
def test_isoparser_class(s, sep):
    p = same("parser.isoparser", sep)
    if not isinstance(p, Pair):
        return
    p.call("isoparse", s)
    same("parser.isoparser.isoparse", p, s)


@given(iso_full())
def test_isoparse_bytes(s):
    try:
        b = s.encode("ascii")
    except UnicodeEncodeError:
        b = s.encode("utf-8", "surrogatepass")
    same("parser.isoparse", b)
    same("parser.isoparse", bytearray(b))
    p = same("parser.isoparser")
    if not isinstance(p, Pair):
        return
    p.call("isoparse", b)
    p.call("parse_isodate", b)


@given(junk)
def test_isoparse_junk(x):
    same("parser.isoparse", x)
    p = same("parser.isoparser")
    if not isinstance(p, Pair):
        return
    p.call("isoparse", x)


@given(text(max_size=24))
def test_isoparse_text(s):
    same("parser.isoparse", s)


@given(st.text(alphabet="0123456789-+:TZW.,/ ٣", max_size=20))
def test_isoparse_dense(s):
    same("parser.isoparse", s)
    p = same("parser.isoparser")
    if not isinstance(p, Pair):
        return
    p.call("parse_isodate", s)
    p.call("parse_isotime", s)
    p.call("parse_tzstr", s)
    same("parser.isoparser.parse_isodate", p, s)
    same("parser.isoparser.parse_isotime", p, s)
    same("parser.isoparser.parse_tzstr", p, s)


@given(iso_date())
def test_parse_isodate(s):
    p = same("parser.isoparser")
    if not isinstance(p, Pair):
        return
    p.call("parse_isodate", s)
    same("parser.isoparser.parse_isodate", p, s)


@given(maybe_mutate(iso_time()))
def test_parse_isotime(s):
    p = same("parser.isoparser")
    if not isinstance(p, Pair):
        return
    p.call("parse_isotime", s)
    same("parser.isoparser.parse_isotime", p, s)


@given(maybe_mutate(iso_tz()), st.booleans())
def test_parse_tzstr(s, z):
    p = same("parser.isoparser")
    if not isinstance(p, Pair):
        return
    p.call("parse_tzstr", s, z)
    p.call("parse_tzstr", s)
    p.call("parse_tzstr", s, zero_as_utc=z)
    same("parser.isoparser.parse_tzstr", p, s, z)


@given(iso_full(True), st.sampled_from([None, "T", " "]))
def test_valid_everywhere(s, sep):
    same("parser.isoparse", s)
    p = same("parser.isoparser", sep)
    if not isinstance(p, Pair):
        return
    p.call("isoparse", s)
    same("parser.isoparser.isoparse", p, s)
    same("parser.isoparser.isoparse", p, s.encode())
    if "T" in s:
        d, t = s.split("T", 1)
        p.call("parse_isodate", d); same("parser.isoparser.parse_isodate", p, d)
        p.call("parse_isotime", t); same("parser.isoparser.parse_isotime", p, t)
    else:
        p.call("parse_isodate", s); same("parser.isoparser.parse_isodate", p, s)


@given(iso_time(True))
def test_valid_time_tz(t):
    p = same("parser.isoparser")
    p.call("parse_isotime", t)
    same("parser.isoparser.parse_isotime", p, t)
    for i in range(len(t)):
        if t[i] in "Z+-":
            p.call("parse_tzstr", t[i:]); same("parser.isoparser.parse_tzstr", p, t[i:], False)
            p.call("parse_tzstr", t[i:], zero_as_utc=False)
            break
