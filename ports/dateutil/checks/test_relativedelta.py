from hypothesis import given, strategies as st
from portwright.compare import same, get, PythonExpression as PE
from portwright.compare.strategies import text
from portwright.compare.session import Pair
from helpers import *

RD = mod("relativedelta")
WK = st.one_of(st.integers(0, 6), st.sampled_from(["MO", "TU", "WE", "TH", "FR", "SA", "SU"]).flatmap(
    lambda n: st.one_of(st.just(PE(f"{RD}.{n}")), st.integers(-5, 5).map(lambda k: PE(f"{RD}.{n}({k})")))))
ints = st.one_of(st.integers(-30, 30), st.integers(-10**6, 10**6), st.integers(-10**12, 10**12), st.integers(-2**70, 2**70))
floats = st.floats(allow_nan=False, allow_infinity=False, min_value=-1e6, max_value=1e6)
nums = st.one_of(ints, floats)


@st.composite
def rd_kwargs(draw):
    kw = {}
    names = ["years", "months", "days", "leapdays", "weeks", "hours", "minutes", "seconds", "microseconds"]
    for n in names:
        if draw(st.integers(0, 3)) == 0:
            kw[n] = draw(st.one_of(ints, floats, st.integers(-3000, 3000)))
    absn = {"year": st.integers(-5, 12000), "month": st.integers(-1, 14), "day": st.integers(-1, 33),
            "hour": st.integers(-1, 25), "minute": st.integers(-1, 61), "second": st.integers(-1, 61),
            "microsecond": st.integers(-1, 1000001), "yearday": st.integers(-2, 400), "nlyearday": st.integers(-2, 400),
            "weekday": WK}
    for n, s in absn.items():
        if draw(st.integers(0, 5)) == 0:
            kw[n] = draw(s)
    return kw


@st.composite
def rd_kwargs_valid(draw):
    kw = {}
    for n in ["years", "months", "days", "weeks", "hours", "minutes", "seconds", "microseconds", "leapdays"]:
        if draw(st.integers(0, 2)) == 0:
            kw[n] = draw(st.integers(-1000, 1000))
    for n, hi in [("year", 2100), ("month", 12), ("day", 31), ("hour", 23), ("minute", 59), ("second", 59), ("microsecond", 999999)]:
        if draw(st.integers(0, 4)) == 0:
            kw[n] = draw(st.integers(1 if n in ("year", "month", "day") else 0, hi))
    if draw(st.booleans()):
        kw["weekday"] = draw(WK)
    return kw


rd_any = st.one_of(rd_kwargs_valid(), rd_kwargs())


def mk(kw):
    return same("relativedelta.relativedelta", **kw)


@given(rd_any)
def test_ctor(kw):
    r = mk(kw)
    if not isinstance(r, Pair):
        return
    for a in ["years", "months", "days", "leapdays", "hours", "minutes", "seconds", "microseconds", "year", "month", "day",
              "weekday", "hour", "minute", "second", "microsecond", "weeks"]:
        r.get(a)
    r.call("normalized")
    same("relativedelta.normalized", r)
    r.call("__repr__")
    r.call("__bool__")
    r.call("__neg__")
    r.call("__abs__")
    pass
    r.call("__eq__", r)


@given(rd_any, junk)
def test_ctor_pos(kw, j):
    same("relativedelta.relativedelta", j, **kw)
    same("relativedelta.relativedelta", j, j)
    same("relativedelta.relativedelta", dt1=j)
    same("relativedelta.relativedelta", years=j)
    same("relativedelta.relativedelta", weekday=j)


def test_ctor_empty():
    get("relativedelta")
    r = same("relativedelta.relativedelta")
    r.call("weeks")  if False else None
    r.get("weeks")
    same("relativedelta.normalized", r)
    same("relativedelta.relativedelta", 1, 2)


@given(dts(naive_only=True), dts(naive_only=True))
def test_ctor_dates(a, b):
    r = same("relativedelta.relativedelta", a, b)
    if not isinstance(r, Pair):
        return
    r.call("normalized")
    r.get("weeks")
    r.get("months")
    r.get("days")
    same("relativedelta.relativedelta", dt1=a, dt2=b)


@given(dts(), dts())
def test_ctor_dates_tz(a, b):
    same("relativedelta.relativedelta", a, b)
    same("relativedelta.relativedelta", a)
    same("relativedelta.relativedelta", dt1=a)


@given(st.integers(1, 9999), st.integers(1, 12), st.integers(1, 28), st.integers(1, 9999), st.integers(1, 12), st.integers(1, 28))
def test_ctor_plain_dates(y, m, d, y2, m2, d2):
    a, b = date(y, m, d), date(y2, m2, d2)
    r = same("relativedelta.relativedelta", a, b)
    if isinstance(r, Pair):
        r.call("__add__", a)
    same("relativedelta.relativedelta", a, dt(y2, m2, d2))
    same("relativedelta.relativedelta", dt(y, m, d), b)


@given(rd_any, st.one_of(dts(naive_only=True), dts(), st.just(date(2020, 2, 29)), st.builds(date, st.integers(1, 9999), st.integers(1, 12), st.integers(1, 28)),
                         st.integers(-100, 100).map(lambda n: td(days=n)), junk))
def test_apply(kw, x):
    r = mk(kw)
    if not isinstance(r, Pair):
        return
    r.call("__add__", x)
    r.call("__radd__", x)
    r.call("__sub__", x)
    r.call("__rsub__", x)


@given(rd_any, rd_any)
def test_rd_rd(a, b):
    r, s = mk(a), mk(b)
    if not isinstance(r, Pair) or not isinstance(s, Pair):
        return
    for op in ["__add__", "__sub__", "__radd__", "__rsub__", "__eq__", "__ne__"]:
        r.call(op, s)


@given(rd_any, st.one_of(nums, junk, st.integers(0, 3).map(float)))
def test_scalar(kw, n):
    r = mk(kw)
    if not isinstance(r, Pair):
        return
    for op in ["__mul__", "__rmul__", "__truediv__"]:
        r.call(op, n)
    r.call("__eq__", n)
    r.call("__ne__", n)


@given(rd_any, st.integers(-5, 5))
def test_ops_edge(kw, n):
    r = mk(kw)
    if not isinstance(r, Pair):
        return
    r.call("__mul__", n); r.call("__truediv__", n); r.call("__add__", td(days=n, seconds=n * 7777))


@given(WK, WK)
def test_weekday_obj(a, b):
    pass


def test_weekday_consts():
    for n in ["MO", "TU", "WE", "TH", "FR", "SA", "SU"]:
        w = get(f"relativedelta.{n}")
        for k in (None, 0, 1, -1, 3, "x", 1.5):
            same(f"relativedelta.{n}", k) if k is not None else same(f"relativedelta.{n}")
        same(f"relativedelta.{n}", 1, 2)
        same(f"relativedelta.{n}", n=2)


@given(st.integers(0, 6), st.one_of(st.none(), st.integers(-5, 5), junk))
def test_weekday_class(wd, n):
    w = same("rrule.weekday", wd, n)
    if not isinstance(w, Pair):
        return
    w.get("weekday"); w.get("n")
    w.call("__repr__"); w.call("__str__"); pass
    w.call("__eq__", w)
    w.call("__eq__", wd)
    w.call("__eq__", PE(f"{RD}.MO"))
    w.call("__ne__", PE(f"{RD}.FR(2)"))
    w.call("__call__", n)
    w.call("__call__")
    w.call("__call__", 0)
    w.call("__call__", 1.5)
    w.call("__call__", w.get("n"))


@given(st.sampled_from(["MO", "TU", "WE", "TH", "FR", "SA", "SU"]), st.integers(-3, 3), st.sampled_from(["MO", "FR", "SU"]), st.integers(-2, 2))
def test_weekday_cmp(a, i, b, j):
    x = same("rrule.weekday", 0)
    w1 = same(f"relativedelta.{a}", i)
    w2 = same(f"relativedelta.{b}", j)
    if not isinstance(w1, Pair) or not isinstance(w2, Pair):
        return
    w1.call("__eq__", w2)
    pass
    w1.call("__repr__")
    w1.call("__str__")
    w1.get("n")
    w1.get("weekday")


@given(dts(naive_only=True, ymin=100, ymax=9000), st.integers(-30, 30), st.integers(-400, 400), st.integers(-100000, 100000), WK)
def test_apply_structured(d, months, days, secs, wk):
    r = same("relativedelta.relativedelta", months=months, days=days, seconds=secs, weekday=wk)
    if not isinstance(r, Pair):
        return
    r.call("__add__", d)
    r.call("__rsub__", d)
    r2 = same("relativedelta.relativedelta", years=months, leapdays=days % 3, day=days % 31, weekday=wk)
    if isinstance(r2, Pair):
        r2.call("__radd__", d)
        r2.call("__add__", r)
