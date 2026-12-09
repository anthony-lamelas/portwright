from hypothesis import given, strategies as st, settings
from portwright.compare import same, get, PythonExpression as PE
from portwright.compare.strategies import text
from portwright.compare.session import Pair
from helpers import *

RR = mod("rrule")
WKS = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"]
wkexpr = st.one_of(st.integers(0, 6), st.sampled_from(WKS).map(lambda n: PE(f"{RR}.{n}")),
                   st.builds(lambda n, k: PE(f"{RR}.{n}({k})"), st.sampled_from(WKS), st.integers(-5, 5).filter(lambda k: k != 0)))


def seq(strategy, lo=0, hi=3):
    return st.one_of(strategy, st.lists(strategy, min_size=lo, max_size=hi).map(tuple), st.lists(strategy, min_size=lo, max_size=hi))


import datetime as _d
import re

_UNITS = [("days", 365 * 30), ("days", 365 * 3), ("days", 7 * 100), ("days", 200), ("hours", 100), ("minutes", 300), ("seconds", 300)]


def _until(draw, y, mo, d, h, mi, sec, freq, tzsrc, min_days=0):
    unit, amt = _UNITS[freq]
    if y >= 9990:
        end = _d.datetime(y, mo, d)
    else:
        n = draw(st.integers(0, amt))
        delta = _d.timedelta(**{unit: n}) + _d.timedelta(days=min_days)
        end = _d.datetime(y, mo, d, h, mi, sec) + delta
        if end.year > 9999:
            end = _d.datetime(9999, 1, 1)
    return dt(end.year, end.month, end.day, end.hour, end.minute, end.second, 0,
              None if tzsrc is None or draw(st.booleans()) else tzsrc)


# modes:
#  safe   - filters that always match soon, so each call is quick (used with many operations)
#  filter - every filter, but only freq <= DAILY and a long window (used with a few operations)
@st.composite
def rrule_kwargs(draw, bounded=True, wild=False, unbounded_safe=False, mode=None):
    mode = mode or "safe"
    kw = {}
    freq = draw(st.integers(0, 6))
    if freq >= 4 and draw(st.booleans()):
        freq = draw(st.integers(0, 3))
    if unbounded_safe:
        freq = draw(st.integers(0, 3))
    if mode == "filter":
        freq = draw(st.integers(0, 2))
    kw["freq"] = freq
    y = draw(st.one_of(st.integers(1990, 2030), st.integers(1950, 2060)))
    if mode == "filter":
        y = draw(st.integers(9800, 9990))  # never-matching rules scan to year 9999: keep that short
    mo, d = draw(st.integers(1, 12)), draw(st.integers(1, 28))
    h, mi, sec = draw(st.integers(0, 23)), draw(st.integers(0, 59)), draw(st.integers(0, 59))
    us = draw(st.sampled_from([0, 0, 0, 1, 999999]))
    tzsrc = draw(st.sampled_from(TZ_SRC)) if draw(st.integers(0, 5)) == 0 else None
    # dtstart is always given: the default would depend on the clock
    kw["dtstart"] = dt(y, mo, d, h, mi, sec, us, tzsrc)
    if draw(st.integers(0, 2)) == 0:
        kw["interval"] = draw(st.integers(1, 5))
    if draw(st.integers(0, 4)) == 0:
        kw["wkst"] = draw(wkexpr)
    min_days = 800 if mode == "filter" else 0
    if bounded:
        kind = draw(st.integers(0, 3))
        until = _until(draw, y, mo, d, h, mi, sec, freq, tzsrc, min_days)
        if kind == 0:
            kw["count"] = draw(st.integers(0, 12))
            if draw(st.booleans()) or freq >= 4:
                kw["until"] = until
        elif kind == 1:
            kw["until"] = until
        else:
            kw["count"] = draw(st.integers(1, 20))
            kw["until"] = until
    else:
        kw["count"] = draw(st.integers(1, 10))
    if mode == "filter":
        kw["count"] = min(kw.get("count", 8), 8)
        names = ["bysetpos", "bymonth", "bymonthday", "byyearday", "byeaster", "byweekno", "byweekday", "byhour", "byminute", "bysecond"]
        for n in draw(st.lists(st.sampled_from(names), min_size=1, max_size=2, unique=True)):
            kw[n] = draw({
                "bysetpos": seq(st.integers(-5, 5), 1), "bymonth": seq(st.integers(1, 12), 1),
                "bymonthday": seq(st.integers(-31, 31).filter(lambda x: x != 0), 1), "byyearday": seq(st.integers(-366, 366).filter(lambda x: x != 0), 1),
                "byeaster": seq(st.integers(-3, 3), 1), "byweekno": seq(st.integers(-53, 53).filter(lambda x: x != 0), 1),
                "byweekday": seq(wkexpr, 1), "byhour": seq(st.integers(0, 23), 1), "byminute": seq(st.integers(0, 59), 1),
                "bysecond": seq(st.integers(0, 59), 1)}[n])
        return kw
    sub = freq >= 4
    def maybe(name, strat, p=4):
        if draw(st.integers(0, p)) == 0:
            kw[name] = draw(strat)
    maybe("byhour", seq(st.integers(0, 23), 1))
    maybe("byminute", seq(st.integers(0, 59), 1))
    maybe("bysecond", seq(st.integers(0, 59), 1))
    if not sub:
        maybe("byweekday", seq(st.one_of(st.integers(0, 6), st.sampled_from(WKS).map(lambda n: PE(f"{RR}.{n}"))), 1))
        if not unbounded_safe:
            maybe("bymonthday", seq(st.integers(1, 28), 1))
    if draw(st.integers(0, 6)) == 0:
        kw["cache"] = draw(st.booleans())
    return kw


WILD = {
    "interval": [0, -1, 400, 1.5, "2", None, True], "wkst": [7, -1, 1.5, "MO", None], "count": [-1, -100, 1.5, "3", None, True],
    "bysetpos": [0, 367, -367, [0], [1, 400], 1.5, "1", ()], "bymonth": [0, 13, -1, [0], [14], "3", 1.5, ()],
    "bymonthday": [0, 32, -32, [0, 5], 1.5, "1"], "byyearday": [0, 367, -367, [400]], "byeaster": [367, -367, 1.5, "0"],
    "byweekno": [0, 54, -54, [60]], "byweekday": [7, -1, 1.5, "MO", [8], [PE(f"{RR}.MO(+54)")], PE(f"{RR}.MO(+54)")],
    "byhour": [24, -1, 100, [25], 1.5], "byminute": [60, -1, [61]], "bysecond": [60, -1, [100]],
    "until": [PE("5"), "2020-01-01", PE("__import__('datetime').date(2020,1,1)"), dt(1900, 1, 1)], "dtstart": [PE("5"), "2020-01-01", PE("__import__('datetime').date(2020,1,1)")],
    "freq": [-1, 7, 1.5, "1", None, True, 100], "cache": [1, "x", None, []],
}


@st.composite
def rrule_wild(draw):
    kw = {"freq": draw(st.integers(0, 3)), "dtstart": dt(9990, 5, 6, 7, 8, 9), "count": 3}
    k = draw(st.sampled_from(sorted(WILD)))
    kw[k] = draw(st.sampled_from(WILD[k]))
    return kw


def build(kw):
    return same("rrule.rrule", **kw)


def exercise(r, anchor):
    r.call("count")
    same("rrule.rrulebase.count", r)
    r.call("__iter__")
    r.call("__getitem__", 0)
    r.call("__getitem__", -1)
    r.call("__getitem__", PE("slice(1,6,2)"))
    r.call("__getitem__", PE("slice(None,None,-1)"))
    r.call("__contains__", anchor)
    r.call("__len__") if False else None
    r.call("before", anchor)
    r.call("before", anchor, True)
    r.call("after", anchor)
    r.call("after", anchor, inc=True)
    same("rrule.rrulebase.after", r, anchor)
    same("rrule.rrulebase.before", r, anchor, True)
    r.call("between", anchor, dt(2031, 6, 1))
    r.call("between", anchor, dt(2031, 6, 1), True)
    same("rrule.rrulebase.between", r, anchor, dt(2031, 6, 1))
    same("rrule.rrulebase.between", r, anchor, dt(2031, 6, 1), True)
    r.call("xafter", anchor)
    same("rrule.rrulebase.xafter", r, anchor, 3)
    same("rrule.rrulebase.xafter", r, anchor, 3, True)
    r.call("xafter", anchor, count=2, inc=True)


@given(rrule_kwargs(), dts(naive_only=True, ymin=1980, ymax=2050))
@settings(max_examples=80)
def test_rrule_valid(kw, anchor):
    r = build(kw)
    if not isinstance(r, Pair):
        return
    exercise(r, anchor)
    r.call("__str__")
    r.call("replace", count=3)
    r.call("replace", freq=3, interval=2)
    same("rrule.replace", r) if False else None


@given(rrule_kwargs(bounded=False, unbounded_safe=True), dts(naive_only=True, ymin=1980, ymax=2050))
@settings(max_examples=60)
def test_rrule_unbounded(kw, anchor):
    r = build(kw)
    if not isinstance(r, Pair):
        return
    r.call("__iter__")
    r.call("before", anchor)
    r.call("after", anchor)
    r.call("xafter", anchor, 3)
    r.call("between", anchor, dt(2012, 1, 1))
    r.call("__getitem__", PE("slice(0,5)"))
    r.call("__getitem__", 3)


@given(rrule_wild())
@settings(max_examples=120)
def test_rrule_wild(kw):
    r = build(kw)
    if not isinstance(r, Pair):
        return
    r.call("__iter__")


@given(rrule_kwargs(mode="filter"))
@settings(max_examples=25)
def test_rrule_filters(kw):
    r = build(kw)
    if not isinstance(r, Pair):
        return
    r.call("__iter__")
    r.call("count")
    r.call("after", dt(2000, 1, 1))


@given(st.integers(0, 3), st.integers(1, 10), st.integers(1, 3), dts(naive_only=True), dts())
@settings(max_examples=60)
def test_rrule_aware(freq, count, interval, a, b):
    kw = {"freq": freq, "count": count, "interval": interval, "dtstart": b}
    r = build(kw)
    if not isinstance(r, Pair):
        return
    r.call("__iter__")
    r.call("after", a)
    r.call("before", b)
    r.call("between", b, a)


@given(rrule_kwargs(), junk, junk)
@settings(max_examples=40)
def test_rrule_bad_args(kw, a, b):
    r = build(kw)
    if not isinstance(r, Pair):
        return
    r.call("after", a)
    r.call("before", a, b)
    r.call("between", a, b)
    r.call("xafter", a, b)
    r.call("__getitem__", a)
    r.call("__contains__", a)
    r.call("replace", a=b)
    r.call("replace", freq=a)
    r.call("replace", count=a, until=b)


@given(junk, junk, junk, junk)
def test_rrule_junk_ctor(a, b, c, d):
    same("rrule.rrule", a)
    same("rrule.rrule", 1, a, b)
    same("rrule.rrule", 2, count=3, bymonth=a)
    same("rrule.rrule", 2, count=3, byweekday=a)
    same("rrule.rrule", 2, count=3, wkst=a)
    same("rrule.rrule", 2, count=3, until=a)
    same("rrule.rrule", 2, count=a)
    same("rrule.rrule", 2, dtstart=a, count=2)
    same("rrule.rrule", 2, interval=a, count=2)
    same("rrule.rrule", 2, byhour=[a], count=2)
    same("rrule.rrule", 2, bysetpos=[a], count=2)
    same("rrule.rrule")
    same("rrule.rrule", 1, 2, 3, 4, 5, 6)
    same("rrule.rrule", 1, foo=2)


@given(st.integers(0, 6), st.integers(-3, 3))
def test_rrule_special(freq, n):
    # leap days, month ends, easter, negative weekno and setpos
    same("rrule.rrule", 0, dtstart=dt(2020, 2, 29), count=4)
    same("rrule.rrule", 1, dtstart=dt(2020, 1, 31), count=14)
    same("rrule.rrule", 1, dtstart=dt(2019, 12, 31), count=5, bymonthday=-1)
    same("rrule.rrule", 0, dtstart=dt(1997, 1, 1), count=5, byeaster=n)
    same("rrule.rrule", 0, dtstart=dt(2020, 1, 1), count=5, byweekno=n or 1, byweekday=PE(f"{RR}.MO"))
    same("rrule.rrule", 0, dtstart=dt(2020, 1, 1), count=5, byweekno=-1, wkst=6)
    same("rrule.rrule", 1, dtstart=dt(2020, 1, 1), count=6, byweekday=PE(f"{RR}.FR(-1)"), bysetpos=n or 1)
    same("rrule.rrule", freq, dtstart=dt(2020, 1, 31, 23, 59, 59), count=5)
    same("rrule.rrule", 0, dtstart=dt(9998, 1, 1), count=5)
    same("rrule.rrule", 3, dtstart=dt(9999, 12, 30), count=5)
    same("rrule.rrule", 6, dtstart=dt(9999, 12, 31, 23, 59, 58), count=5)
    same("rrule.rrule", 0, dtstart=dt(2020, 2, 29), count=3, bymonth=2, bymonthday=29)
    same("rrule.rrule", 0, dtstart=dt(1, 1, 1), count=3, byyearday=-1)


@st.composite
def rruleset_ops(draw):
    ops = []
    for _ in range(draw(st.integers(0, 5))):
        kind = draw(st.sampled_from(["rrule", "rdate", "exdate", "exrule", "rrule", "rdate"]))
        if kind in ("rdate", "exdate"):
            ops.append((kind, draw(dts(naive_only=True, ymin=1995, ymax=2025) if draw(st.integers(0, 9)) else junk)))
        else:
            ops.append((kind, draw(rrule_kwargs(unbounded_safe=True))))
    return ops


@given(rruleset_ops(), st.one_of(st.none(), st.booleans()), dts(naive_only=True, ymin=1995, ymax=2025))
@settings(max_examples=120)
def test_rruleset(ops, cache, anchor):
    s = same("rrule.rruleset") if cache is None else same("rrule.rruleset", cache)
    if not isinstance(s, Pair):
        return
    for kind, arg in ops:
        if kind in ("rrule", "exrule"):
            r = build(arg)
            if not isinstance(r, Pair):
                continue
            s.call(kind, r)
            same("rrule.rruleset." + kind, s, r)
        else:
            s.call(kind, arg)
            same("rrule.rruleset." + kind, s, arg)
    exercise(s, anchor)


@given(junk, junk)
def test_rruleset_bad(a, b):
    s = same("rrule.rruleset", a)
    if not isinstance(s, Pair):
        return
    for k in ("rrule", "exrule", "rdate", "exdate"):
        s.call(k, b)
        same("rrule.rruleset." + k, s, b)
    s.call("count")
    s.call("__iter__")
    s.call("after", a)
    same("rrule.rrulebase", a)


def test_rrulebase():
    same("rrule.rrulebase")
    same("rrule.rrulebase", True)
    b = same("rrule.rrulebase", False)


def test_consts():
    get("rrule")
    for n in ["YEARLY", "MONTHLY", "WEEKLY", "DAILY", "HOURLY", "MINUTELY", "SECONDLY", "MO", "TU", "WE", "TH", "FR", "SA", "SU"]:
        get(f"rrule.{n}")
    for n in WKS:
        for k in (None, 1, -2):
            same(f"rrule.{n}", k) if k is not None else same(f"rrule.{n}")
        same(f"rrule.{n}", 0)
        same(f"rrule.{n}", "x")


# ---------- rrulestr ----------
@st.composite
def rrule_line(draw, wild=False):
    parts = []
    parts.append("FREQ=@")
    if draw(st.booleans()):
        parts.append(f"COUNT={draw(st.integers(0, 15))}")
    elif draw(st.booleans()):
        parts.append("UNTIL=" + draw(st.sampled_from(["20211231T000000Z", "20300101", "20250101T120000", "19991231T235959Z", "x"])))
    opts = [("INTERVAL", st.integers(1, 4).map(str)), ("BYMONTH", st.lists(st.integers(1, 12), min_size=1, max_size=3).map(lambda l: ",".join(map(str, l)))),
            ("BYMONTHDAY", st.lists(st.integers(-28, 28).filter(bool), min_size=1, max_size=3).map(lambda l: ",".join(map(str, l)))),
            ("BYDAY", st.lists(st.sampled_from(["MO", "TU", "WE", "TH", "FR", "SA", "SU", "1MO", "-1FR", "+2SU", "XX", "2"]), min_size=1, max_size=3).map(",".join)),
            ("WKST", st.sampled_from(["MO", "SU", "TU", "XX"])), ("BYHOUR", st.lists(st.integers(0, 23), min_size=1, max_size=2).map(lambda l: ",".join(map(str, l)))),
            ("BYMINUTE", st.integers(0, 59).map(str)), ("BYSECOND", st.integers(0, 59).map(str)),
            ("BYWEEKDAY", st.sampled_from(["MO", "FR"])), ("BYXXX", st.just("1")), ("X-FOO", st.just("1"))]
    for name, strat in opts:
        if draw(st.integers(0, 4)) == 0:
            parts.append(f"{name}={draw(strat)}")
    if draw(st.integers(0, 7)) == 0:
        # at most one of these, they make some rules never match (the original then scans to year 9999)
        name, strat = draw(st.sampled_from([("BYYEARDAY", st.integers(-300, 300).filter(bool).map(str)), ("BYWEEKNO", st.integers(-52, 52).filter(bool).map(str)),
                                            ("BYEASTER", st.integers(-2, 2).map(str)), ("BYSETPOS", st.lists(st.integers(-3, 3), min_size=1, max_size=2).map(lambda l: ",".join(map(str, l))))]))
        parts.append(f"{name}={draw(strat)}")
    only_time = all(p.split("=")[0] in ("FREQ", "COUNT", "UNTIL", "INTERVAL", "BYHOUR", "BYMINUTE", "BYSECOND", "X-FOO", "BYXXX", "WKST") for p in parts)
    freq = draw(st.sampled_from(["YEARLY", "MONTHLY", "WEEKLY", "DAILY", "yearly"] if only_time else ["YEARLY", "MONTHLY", "WEEKLY", "yearly"]))
    parts[0] = f"FREQ={freq}"
    draw(st.randoms()).shuffle(parts)
    sep = draw(st.sampled_from([";"] * 6 + [","]))
    pre = draw(st.sampled_from(["RRULE:", "RRULE:", "", "rrule:", "EXRULE:"]))
    return pre + sep.join(parts)


@st.composite
def rrulestr_text(draw, wild=False):
    lines = []
    if draw(st.integers(0, 2)):
        lines.append(draw(st.sampled_from(["DTSTART:19970902T090000", "DTSTART:20200101T000000Z", "DTSTART;TZID=America/New_York:19970902T090000",
                                           "DTSTART:20200229", "DTSTART;VALUE=DATE:20200131", "DTSTART:bad", "DTSTART;TZID=UTC:20200101T010101"])))
    for _ in range(draw(st.integers(1, 2))):
        lines.append(draw(rrule_line(wild)))
    if draw(st.integers(0, 3)) == 0:
        lines.append(draw(st.sampled_from(["RDATE:20210101T000000Z,20220101T000000Z", "EXDATE:20200102T000000", "EXDATE;VALUE=DATE:20200103", "RDATE;TZID=Europe/London:20200105T100000", "EXDATE:x"])))
    if draw(st.integers(0, 3)) == 0:
        lines.append(draw(st.sampled_from(["EXRULE:FREQ=DAILY;COUNT=2", "EXRULE:FREQ=WEEKLY;BYDAY=MO"])))
    nl = draw(st.sampled_from(["\n", "\n", "\r\n", " "]))
    if re.search(r"BY(MONTH|MONTHDAY|DAY|YEARDAY|WEEKNO|EASTER|SETPOS|WEEKDAY)=", " ".join(lines)):
        # a rule that can never match makes the original scan to year 9999 (seconds): start late
        lines = [re.sub(r"(DTSTART[^:]*:)\d{4}", r"\g<1>9985", l) for l in lines]
        if not any(l.startswith("DTSTART") for l in lines):
            lines.insert(0, "DTSTART:99850101T000000")
    s = nl.join(lines)
    if draw(st.integers(0, 6)) == 0 and len(s) > 10:
        i = draw(st.integers(1, len(s) - 1))
        s = s[:i] + draw(st.sampled_from(["\n ", "\r\n\t", "\n"])) + s[i:]
    return s


@given(rrulestr_text(), st.booleans(), st.booleans(), st.booleans(), st.booleans(), st.sampled_from([None, None, "dtstart"]),
       st.sampled_from([None, "dict", "func"]))
@settings(max_examples=60)
def test_rrulestr(s, unfold, forceset, compat, ignoretz, ds, tzids):
    kw = {}
    if unfold: kw["unfold"] = True
    if forceset: kw["forceset"] = True
    if compat: kw["compatible"] = True
    if ignoretz: kw["ignoretz"] = True
    if ds: kw["dtstart"] = dt(9985 if re.search(r"BY(MONTH|MONTHDAY|DAY|YEARDAY|WEEKNO|EASTER|SETPOS|WEEKDAY)=", s) else 2001, 2, 3, 4, 5, 6)
    if tzids == "dict": kw["tzids"] = {"America/New_York": PE(f"{mod('tz')}.gettz('America/New_York')"), "UTC": PE(f"{mod('tz')}.UTC")}
    if tzids == "func": kw["tzids"] = PE(f"lambda n: {mod('tz')}.gettz(n)")
    r = same("rrule.rrulestr", s, **kw)
    if not isinstance(r, Pair):
        return
    r.call("__iter__")
    r.call("count") if "COUNT" in s.upper() else None
    r.call("after", dt(2000, 1, 1))
    r.call("before", dt(2030, 1, 1))


@given(text(max_size=30), st.booleans())
def test_rrulestr_text(s, forceset):
    same("rrule.rrulestr", s)
    same("rrule.rrulestr", s, forceset=forceset, unfold=True)
    same("rrule.rrulestr", "RRULE:FREQ=DAILY;COUNT=2;" + s)
    same("rrule.rrulestr", "DTSTART:" + s + "\nRRULE:FREQ=DAILY;COUNT=2")


@given(junk, junk)
def test_rrulestr_junk(a, b):
    same("rrule.rrulestr", a)
    same("rrule.rrulestr", "FREQ=DAILY;COUNT=3", dtstart=a)
    same("rrule.rrulestr", "FREQ=DAILY;COUNT=3", tzids=a)
    same("rrule.rrulestr", "FREQ=DAILY;COUNT=3", forceset=a, unfold=b)
    same("rrule.rrulestr", "FREQ=DAILY;COUNT=3", foo=a)
    same("rrule.rrulestr")


@given(st.sampled_from(["FREQ=DAILY;COUNT=3", "FREQ=MONTHLY;BYDAY=1MO,-1FR;COUNT=6", "DTSTART:20200101T000000\nRRULE:FREQ=WEEKLY;COUNT=4\nEXDATE:20200108T000000",
                        "RRULE:FREQ=YEARLY;COUNT=2\nRRULE:FREQ=MONTHLY;COUNT=2", "RDATE:20200101T000000", "EXRULE:FREQ=DAILY;COUNT=2",
                        "DTSTART:20200101T000000\nRDATE:20200101T000000,20200301T000000\nEXDATE:20200101T000000", "", "\n", " ", "RRULE:", "FREQ=DAILY"]),
       st.booleans(), st.booleans())
def test_rrulestr_fixed(s, fs, cm):
    r = same("rrule.rrulestr", s, forceset=fs, compatible=cm)
    if isinstance(r, Pair):
        r.call("__iter__")
    r = same("rrule.rrulestr", s, dtstart=dt(2022, 5, 5, 5, 5), forceset=fs, unfold=True)
    if isinstance(r, Pair):
        r.call("__iter__")
