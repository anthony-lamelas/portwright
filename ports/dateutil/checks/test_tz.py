from hypothesis import given, strategies as st, settings
from portwright.compare import same, get, PythonExpression as PE
from portwright.compare.strategies import text
from portwright.compare.session import Pair
from helpers import *

TZ = mod("tz")
ZN = ["UTC", "GMT", "America/New_York", "Europe/London", "Europe/Dublin", "Australia/Sydney", "Australia/Lord_Howe", "Asia/Kolkata", "Asia/Tokyo",
      "America/St_Johns", "Pacific/Apia", "Africa/Casablanca", "America/Sao_Paulo", "Europe/Moscow", "Etc/GMT+5", "EST5EDT", "US/Pacific", "Pacific/Kiritimati",
      "America/Argentina/Buenos_Aires", "Antarctica/Troll", "Europe/Amsterdam", "Asia/Tehran", "Pacific/Chatham", "America/Caracas", "Asia/Kathmandu"]
FIX = ["EST5EDT", "EST5EDT,M3.2.0,M11.1.0", "CET-1CEST", "CET-1CEST,M3.5.0,M10.5.0/3", "UTC", "UTC+3", "GMT+3", "GMT-3", "EST", "EST5", "AEST-10AEDT,M10.1.0,M4.1.0/3",
       "PST8PDT", "<+03>-3", "XXX3YYY", "XXX3YYY,J60,J300", "XXX3YYY,60,300", "EST5EDT4,M3.2.0/2,M11.1.0/2", "JST-9", "IST-5:30", "NZST-12NZDT", "BRST+3BRDT",
       "UTC+3:30", "", " ", "X", "5", "EST5EDT,", "EST5EDT,M3.2.0", "GMT+3 (x)", "EST 5 EDT", "est5edt", "UTC0", "AAA+1BBB-2", "EST+5EDT", "EST-5EDT",
       "EST5EDT,M3.6.0,M11.1.0", "EST5EDT,J1,J365", "A1B,M1.1.1,M2.2.2", "CST6CDT,M3.2.0/-1,M11.1.0", "EST5EDT,M3.2.0/26,M11.1.0"]


@st.composite
def tzspec(draw, mutated=True):
    if draw(st.integers(0, 3)):
        return draw(st.sampled_from(FIX))
    abbr = draw(st.sampled_from(["EST", "CET", "ABC", "UTC", "GMT", "A", "xy"]))
    off = draw(st.sampled_from(["", "+", "-"])) + draw(st.sampled_from(["0", "3", "5", "10", "11:30", "530", "0530", "13", "1:2:3"]))
    s = abbr + off
    if draw(st.booleans()):
        s += draw(st.sampled_from(["EDT", "CEST", "XYZ", "DDD", "EDT4", "EDT+3", "EDT-2:30"]))
        if draw(st.booleans()):
            r = lambda: draw(st.sampled_from(["M3.2.0", "M10.5.0/3", "J60", "60", "M11.1.0/2", "M3.5.0/-1", "M1.1.1/26", "M3.2.0/2:30", "M9.1.6", "M0.1.1", "J366", "0"]))
            s += "," + r() + "," + r()
    import re
    if not mutated:
        return s
    return draw(st.one_of(st.just(s), mutate(s, "0123456789,MJ./:+-ABCEDT <>")).filter(lambda x: not re.search(r"M(1[3-9]|[2-9]\d)", x)))


def gettz_names():
    return st.one_of(st.sampled_from(ZN + FIX), st.sampled_from(ZN).map(lambda n: ":" + n),
                     st.sampled_from(["", ":", "/etc/localtime", "localtime", "/usr/share/zoneinfo/Europe/Paris", "zoneinfo/UTC", "../zoneinfo/UTC",
                                      "/nonexistent", "Nope/Nada", "America", "America/", "/", ".", "..", "UTC\x00", "utc", "america/new_york", "EST", "MST", "HST", "Z",
                                      "Etc/UTC", "GMT0", "GMT+1", "UTC+3", "Asia/Kolkata ", "Europe//London", "Europe/London/", "posix/UTC", "right/UTC", "posixrules",
                                      "tzdata.zi", "zone.tab", "leapseconds", "iso3166.tab", "UCT", "Universal", "Zulu", "Factory", "localtime ", "EST5EDT4,M3.2.0,M11.1.0"]),
                     tzspec(), text(max_size=8), st.none())


# ---------- gettz ----------
@given(gettz_names())
@settings(max_examples=300)
def test_gettz(n):
    r = same("tz.gettz", n)
    if isinstance(r, Pair) and n not in (None,):
        r.call("utcoffset", dt(2020, 7, 1)); r.call("tzname", dt(2020, 7, 1)); r.call("dst", dt(2020, 1, 1))


def test_gettz_default():
    r = same("tz.gettz")
    if isinstance(r, Pair):
        r.call("utcoffset", dt(2020, 1, 1))
    same("tz.gettz", name=None)
    same("tz.gettz", "UTC", 1)
    for i in range(2):
        same("tz.gettz", "America/New_York")


@given(junk)
def test_gettz_junk(x):
    same("tz.gettz", x)


@given(st.sampled_from(ZN), dts(naive_only=True, ymin=1800, ymax=2100))
@settings(max_examples=250)
def test_gettz_zone_behaviour(n, d):
    z = same("tz.gettz", n)
    if not isinstance(z, Pair):
        return
    z.call("utcoffset", d)
    z.call("dst", d)
    z.call("tzname", d)
    z.call("is_ambiguous", d)
    z.call("__repr__")
    z.call("__eq__", z)
    z.call("__reduce__")
    z.call("utcoffset", None)
    z.call("tzname", None)
    z.call("dst", None)


def d_year(d):
    return 2000


@given(st.sampled_from(ZN), st.integers(1700, 2150), st.integers(1, 12), st.integers(1, 28), st.integers(0, 23), st.integers(0, 59), st.integers(0, 1))
@settings(max_examples=300)
def test_zone_dt(n, y, m, d, h, mi, fold):
    z = same("tz.gettz", n)
    if not isinstance(z, Pair):
        return
    for f in (0, 1):
        x = dt(y, m, d, h, mi, 0, 0, None, f)
        z.call("utcoffset", x); z.call("dst", x); z.call("tzname", x); z.call("is_ambiguous", x)
    same("tz.datetime_exists", dt(y, m, d, h, mi), z)
    same("tz.datetime_ambiguous", dt(y, m, d, h, mi, 0, 0, None, fold), z)
    z.call("fromutc", PE(f"__import__('datetime').datetime({y},{m},{d},{h},{mi},tzinfo={TZ}.gettz({n!r}))"))


# ---------- tzutc / tzoffset / tzlocal ----------
@given(dts(), st.one_of(dts(), junk))
def test_tzutc(d, o):
    u = same("tz.tz.tzutc")
    same("tz.tzutc")
    if not isinstance(u, Pair):
        return
    for n in ("utcoffset", "dst", "tzname", "is_ambiguous"):
        u.call(n, d)
        same(f"tz.tz.tzutc.{n}", u, d)
    u.call("utcoffset", o); u.call("tzname", o)
    same("tz.tz.tzutc.fromutc", u, o)
    same("tz.tz.tzutc.fromutc", u, dt(2020, 1, 1, tz=f"{TZ}.tzoffset(None, 3600)"))
    same("tz.tz.tzutc.fromutc", u, dt(2020, 1, 1, tz=f"{TZ}.tzutc()"))
    same("tz.tz.tzutc.fromutc", u, dt(1, 1, 1, tz=f"{TZ}.tzutc()"))
    same("tz.tz.tzutc.fromutc", u, dt(9999, 12, 31, 23, 59, 59, 999999, tz=f"{TZ}.tzutc()", fold=1))
    u.call("__eq__", o); u.call("__ne__", o); u.call("__repr__"); u.call("__reduce__")
    u.call("__eq__", PE(f"{TZ}.tzoffset(None,0)")); u.call("__eq__", PE(f"{TZ}.tzoffset('x',0)"))
    u.call("__eq__", PE(f"{TZ}.tzoffset(None,1)")); u.call("__eq__", PE("__import__('datetime').timezone.utc"))
    u.call("__eq__", u)


def test_tzutc_misc():
    get("tz")
    get("tz.UTC")
    same("tz.tzutc", 1)
    u = same("tz.tzutc")
    same("tz.tz.tzutc", 1)
    same("tz.tz.tzutc.utcoffset", u)
    same("tz.tz.tzutc.utcoffset", None, None)
    u.call("__call__") if False else None


offsets = st.one_of(st.integers(-86400 * 2, 86400 * 2), st.floats(-90000, 90000, allow_nan=False), st.integers(-3600, 3600).map(lambda s: td(seconds=s)),
                    st.integers(-10**10, 10**10), st.none(), st.just(td(days=1)), st.just(td(hours=-23, minutes=-59, seconds=-59, microseconds=-999999)),
                    st.just(td(hours=24)), st.just(td(microseconds=1)), st.just(td(seconds=0.5)), junk,
                    st.just(float("nan")), st.just(float("inf")), st.just(-0.0), st.integers(0, 40).map(lambda s: s * 900), st.sampled_from([Decimal("3600")]) if False else st.just(3600))
names = st.one_of(st.none(), text(max_size=5), st.sampled_from(["UTC", "EST", "X", ""]), junk)


@given(names, offsets, dts(), st.one_of(dts(), junk))
@settings(max_examples=200)
def test_tzoffset(name, off, d, o):
    u = same("tz.tz.tzoffset", name, off)
    same("tz.tzoffset", name, off)
    if not isinstance(u, Pair):
        return
    for n in ("utcoffset", "dst", "tzname", "is_ambiguous"):
        u.call(n, d)
        same(f"tz.tz.tzoffset.{n}", u, d)
    same("tz.tz.tzoffset.fromutc", u, o)
    if isinstance(name, (str, type(None))) and isinstance(off, (int, float)) and abs(off) < 86000:
        same("tz.tz.tzoffset.fromutc", u, dt(2020, 1, 31, 23, 59, 59, 999999, tz=f"{TZ}.tzoffset({name!r}, {off!r})"))
        same("tz.tz.tzoffset.fromutc", u, dt(1, 1, 1, tz=f"{TZ}.tzoffset({name!r}, {off!r})"))
        same("tz.tz.tzoffset.fromutc", u, dt(9999, 12, 31, 23, 59, 59, 999999, tz=f"{TZ}.tzoffset({name!r}, {off!r})"))
    u.call("utcoffset", o); u.call("tzname", None); u.call("dst", None)
    u.call("__eq__", u); u.call("__eq__", o); u.call("__ne__", o); u.call("__repr__"); u.call("__reduce__")
    u.call("__eq__", PE(f"{TZ}.tzutc()")); u.call("__eq__", PE(f"{TZ}.tzoffset({name!r}, 3600)") if isinstance(name, (str, type(None))) else None)


@given(names, offsets)
def test_tzoffset_identity(name, off):
    same("tz.tzoffset", name, off)
    same("tz.tzoffset", name)
    same("tz.tzoffset", name, offset=off)
    same("tz.tzoffset", offset=off)
    same("tz.tzoffset")
    same("tz.tz.tzoffset", name, off, 1)


@given(st.sampled_from([0, 3600, -3600, 19800, 3601]), st.sampled_from([None, "A", "UTC"]))
def test_tzoffset_cache(off, name):
    # factory caching: same args give the same instance
    a = same("tz.tzoffset", name, off)
    b = same("tz.tzoffset", name, off)
    if a is not None:
        a.call("__eq__", b)
        a.call("__eq__", PE(f"{TZ}.tzoffset({name!r}, {off})"))
        a.call("__eq__", PE(f"{TZ}.tzoffset(None, {off})"))
    same("tz.tzoffset", PE("str('x')"), off)
    same("tz.tzutc")


@given(dts(), st.one_of(dts(), junk), st.integers(0, 1))
@settings(max_examples=150)
def test_tzlocal(d, o, _):
    z = same("tz.tz.tzlocal")
    same("tz.tzlocal")
    if not isinstance(z, Pair):
        return
    for n in ("utcoffset", "dst", "tzname", "is_ambiguous"):
        z.call(n, d)
        same(f"tz.tz.tzlocal.{n}", z, d)
        z.call(n, o)
    same("utils.default_tzinfo", PE(f"(lambda z: z.fromutc(__import__('datetime').datetime(2020,7,1,12,tzinfo=z)))({TZ}.tzlocal())"), PE(f"{TZ}.tzutc()"))
    same("utils.default_tzinfo", PE(f"(lambda z: z.fromutc(__import__('datetime').datetime(1,1,1,tzinfo=z)))({TZ}.tzlocal())"), PE(f"{TZ}.tzutc()"))
    z.call("__repr__"); z.call("__eq__", z); z.call("__eq__", o); z.call("__ne__", o); z.call("__reduce__")
    z.call("__eq__", PE(f"{TZ}.tzutc()")); z.call("__eq__", PE(f"{TZ}.tzoffset(None, 0)"))
    z.call("__eq__", PE(f"{TZ}.tzlocal()")); z.call("__eq__", PE(f"{TZ}.tzoffset('UTC', 0)"))
    z.call("utcoffset", None); z.call("dst", None); z.call("tzname", None); z.call("is_ambiguous", None)


# ---------- tzstr / tzrange ----------
@given(tzspec(), st.booleans(), dts(naive_only=True, ymin=1, ymax=9999), st.integers(0, 1))
@settings(max_examples=300)
def test_tzstr(s, posix, d, fold):
    z = same("tz.tz.tzstr", s, posix)
    same("tz.tzstr", s)
    if not isinstance(z, Pair):
        return
    for n in ("utcoffset", "dst", "tzname", "is_ambiguous"):
        z.call(n, d)
    z.call("transitions", 2020)
    z.call("transitions", d.source and 2021)
    z.call("__repr__"); z.call("__eq__", z); z.call("__reduce__")
    z.get("hasdst")
    z.call("utcoffset", None)
    for y in (1, 2000, 9999):
        z.call("transitions", y)
        same("tz.tz.tzrange.transitions", z, y)
    same("tz.tzstr", s, posix_offset=posix)
    for x in (dt(2020, 3, 8, 2, 30, 0, 0, None, 0), dt(2020, 3, 8, 3, 30), dt(2020, 11, 1, 1, 30, 0, 0, None, fold), dt(2020, 10, 25, 2, 30, 0, 0, None, fold), dt(2020, 3, 29, 2, 30), dt(2020, 12, 31, 23, 59, 59, 999999)):
        z.call("utcoffset", x); z.call("dst", x); z.call("tzname", x); z.call("is_ambiguous", x)
        same("tz.datetime_exists", x, z)
        same("tz.datetime_ambiguous", x, z)


@given(tzspec(mutated=False), st.booleans())
@settings(max_examples=100)
def test_tzstr_fromutc(s, posix):
    z = same("tz.tz.tzstr", s, posix)
    if not isinstance(z, Pair):
        return
    z.call("fromutc", PE(f"__import__('datetime').datetime(2020,3,8,7,30,tzinfo={TZ}.tzstr({s!r}, {posix}))"))
    z.call("fromutc", dt(2020, 11, 1, 5, 30, 0, 0, f"{TZ}.tzstr({s!r}, {posix})"))
    z.call("fromutc", dt(2020, 10, 25, 0, 30, 0, 0, f"{TZ}.tzstr({s!r}, {posix})"))
    z.call("fromutc", dt(1, 1, 1, 0, 30, 0, 0, f"{TZ}.tzstr({s!r}, {posix})"))
    z.call("fromutc", dt(9999, 12, 31, 23, 30, 0, 0, f"{TZ}.tzstr({s!r}, {posix})"))


@given(junk, junk)
def test_tzstr_junk(a, b):
    same("tz.tzstr", a)
    same("tz.tzstr", "EST5EDT", a)
    same("tz.tzstr", "EST5EDT", posix_offset=a)
    same("tz.tzstr")
    z = same("tz.tzstr", "EST5EDT")
    if isinstance(z, Pair):
        z.call("transitions", a)
        same("tz.tz.tzrange.transitions", z, a)


@given(text(max_size=12))
def test_tzstr_text(s):
    same("tz.tzstr", s)
    same("tz.tzstr", "EST5EDT," + s)
    same("tz.tz.tzstr", s, True)


@st.composite
def reldelta_expr(draw):
    kind = draw(st.sampled_from(["month", "weekday", "yearday", "plain", "junk"]))
    h = draw(st.integers(0, 4))
    if kind == "month":
        return PE(f"{mod('relativedelta')}.relativedelta(hours=+{h}, month={draw(st.integers(1, 12))}, day=1, weekday={mod('relativedelta')}.SU(+{draw(st.integers(1, 5))}))")
    if kind == "weekday":
        return PE(f"{mod('relativedelta')}.relativedelta(hours=+{h}, month={draw(st.integers(1, 12))}, day=31, weekday={mod('relativedelta')}.SU(-1))")
    if kind == "yearday":
        return PE(f"{mod('relativedelta')}.relativedelta(hours=+{h}, yearday={draw(st.integers(1, 366))})")
    if kind == "plain":
        return PE(f"{mod('relativedelta')}.relativedelta(month={draw(st.integers(1, 12))}, day={draw(st.integers(1, 28))}, hour={h})")
    return draw(junk)


@given(st.one_of(st.sampled_from(["EST", "AAA", "", "X"]), junk), st.one_of(st.none(), offsets), st.one_of(st.none(), st.sampled_from(["EDT", "BBB", ""]), junk),
       st.one_of(st.none(), offsets), st.one_of(st.none(), reldelta_expr()), st.one_of(st.none(), reldelta_expr()), st.one_of(st.none(), st.booleans()), dts(naive_only=True, ymin=1990, ymax=2030))
@settings(max_examples=300)
def test_tzrange(sa, so, da, do, start, end, hasdst, d):
    kw = {}
    if so is not None: kw["stdoffset"] = so
    if da is not None: kw["dstabbr"] = da
    if do is not None: kw["dstoffset"] = do
    if start is not None: kw["start"] = start
    if end is not None: kw["end"] = end
    if hasdst is not None: kw["hasdst"] = hasdst
    z = same("tz.tz.tzrange", sa, **kw)
    same("tz.tzrange", sa, **kw)
    if not isinstance(z, Pair):
        return
    for n in ("utcoffset", "dst", "tzname", "is_ambiguous"):
        z.call(n, d)
    z.call("transitions", 2020)
    z.call("transitions", d.source and 1999)
    same("tz.tz.tzrange.transitions", z, 2021)
    z.call("__repr__"); z.call("__eq__", z); z.call("__ne__", z); z.call("__reduce__")
    z.call("__eq__", PE(f"{TZ}.tzrange('EST',-18000,'EDT')"))
    z.get("hasdst")
    for x in (dt(2020, 4, 5, 2, 30), dt(2020, 10, 25, 1, 30), dt(2020, 10, 25, 1, 30, 0, 0, None, 1), dt(2020, 4, 5, 2, 30, 0, 0, None, 1)):
        z.call("utcoffset", x); z.call("is_ambiguous", x)
        z.call("dst", x)
        z.call("tzname", x)


@given(st.integers(-4, 4), st.integers(0, 3), st.integers(-3, 3), dts(naive_only=True, ymin=1990, ymax=2030))
def test_tzrange_default(a, b, c, d):
    for z in (same("tz.tzrange", "EST", -18000, "EDT"), same("tz.tzrange", "AAA", a * 3600, "BBB", (a + c) * 3600), same("tz.tzrange", "XXX"),
              same("tz.tzrange", "XXX", None, "YYY"), same("tz.tzrange", "XXX", 3600, "YYY", None), same("tz.tzrange", "A", td(hours=a), "B", td(hours=a + 1)),
              same("tz.tzrange", "A", 0, "B", 3600, hasdst=False)):
        if not isinstance(z, Pair):
            continue
        for n in ("utcoffset", "dst", "tzname", "is_ambiguous"):
            z.call(n, d)
        z.call("transitions", d.source and 2000)
        z.call("utcoffset", None)


# ---------- tzfile ----------
@given(st.sampled_from(ZN), dts(naive_only=True, ymin=1800, ymax=2200), st.integers(0, 1))
@settings(max_examples=250)
def test_tzfile(n, d, fold):
    p = f"/usr/share/zoneinfo/{n}"
    z = same("tz.tzfile", p)
    z2 = same("tz.tzfile", PE(f"open({p!r},'rb')"))
    z3 = same("tz.tzfile", PE(f"open({p!r},'rb')"), "myname")
    if not isinstance(z, Pair):
        return
    for zz in (z, z2, z3):
        if not isinstance(zz, Pair):
            continue
        for f in (0, fold):
            x = dt(d.source and 2000, 1, 1)
        for n_ in ("utcoffset", "dst", "tzname", "is_ambiguous"):
            zz.call(n_, d)
        zz.call("__repr__"); zz.call("__eq__", z); zz.call("__ne__", z); zz.call("__reduce__")
        zz.get("_filename") if False else None
    z.call("utcoffset", None)


@given(st.binary(max_size=60), st.sampled_from([b"", b"TZif", b"TZif2", b"TZif\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x01\x00\x00\x00\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x04UTC\x00"]))
@settings(max_examples=150)
def test_tzfile_bytes(b, pre):
    z = same("tz.tzfile", PE(f"__import__('io').BytesIO({pre + b!r})"))
    if isinstance(z, Pair):
        z.call("utcoffset", dt(2020, 1, 1))
    same("tz.tzfile", PE(f"__import__('io').BytesIO({pre + b!r})"), "name")


@given(st.binary(max_size=40), st.integers(0, 3))
def test_tzfile_mutated(b, k):
    import random
    z = same("tz.tzfile", PE(f"(lambda d: __import__('io').BytesIO(d[:{k * 37}] + {b!r} + d[{k * 37 + len(b)}:]))(open('/usr/share/zoneinfo/Europe/London','rb').read())"))
    if isinstance(z, Pair):
        z.call("utcoffset", dt(2020, 7, 1)); z.call("tzname", dt(1970, 1, 1))


@given(junk, junk)
def test_tzfile_junk(a, b):
    same("tz.tzfile", a)
    same("tz.tzfile", "/usr/share/zoneinfo/UTC", a)
    same("tz.tzfile", "/nonexistent/x")
    same("tz.tzfile", "/usr/share/zoneinfo")
    same("tz.tzfile", "")
    same("tz.tzfile")
    same("tz.tzfile", PE("open('/usr/share/zoneinfo/UTC')"))


# ---------- tzical ----------
@st.composite
def ical_text(draw):
    lines = ["BEGIN:VCALENDAR"] if draw(st.integers(0, 3)) else []
    for i in range(draw(st.integers(0, 2))):
        tzid = draw(st.sampled_from(["Test/Zone"] * 5 + ["EST", "America/New_York", "X", ""]))
        lines += ["BEGIN:VTIMEZONE", f"TZID:{tzid}"]
        for j in range(draw(st.integers(0, 3))):
            kind = draw(st.sampled_from(["STANDARD", "DAYLIGHT", "STANDARD", "BOGUS"]))
            lines.append(f"BEGIN:{kind}")
            lines.append("DTSTART:" + draw(st.sampled_from(["19700101T000000", "20070311T020000", "19701025T020000", "20000101T000000Z", "bad", "20070311"])))
            lines.append("TZOFFSETFROM:" + draw(st.sampled_from(["-0500", "-0400", "+0000", "+0100", "+0530", "-053000", "x", "0500", "+05", "-0800"])))
            lines.append("TZOFFSETTO:" + draw(st.sampled_from(["-0500", "-0400", "+0000", "+0100", "+0530", "-053000", "x", "0500", "+05", "-0800"])))
            if draw(st.booleans()):
                lines.append("TZNAME:" + draw(st.sampled_from(["EST", "EDT", "XYZ", ""])))
            if draw(st.booleans()):
                lines.append("RRULE:" + draw(st.sampled_from(["FREQ=YEARLY;BYMONTH=3;BYDAY=2SU", "FREQ=YEARLY;BYMONTH=11;BYDAY=1SU", "FREQ=YEARLY;COUNT=3", "FREQ=DAILY", "FREQ=YEARLY;BYMONTH=10;BYDAY=-1SU;UNTIL=20201231T000000Z", "BOGUS"])))
            if draw(st.integers(0, 4)) == 0:
                lines.append("RDATE:" + draw(st.sampled_from(["20200101T000000", "20210101T000000,20220101T000000", "x"])))
            if draw(st.integers(0, 6)) == 0:
                lines.append(draw(st.sampled_from(["X-FOO:1", "COMMENT:hi", " continued", "\tcont"])))
            lines.append(f"END:{kind if draw(st.integers(0, 9)) else 'STANDARD'}")
        lines.append("END:VTIMEZONE")
    if lines and lines[0] == "BEGIN:VCALENDAR":
        lines.append("END:VCALENDAR")
    nl = draw(st.sampled_from(["\n", "\r\n"]))
    s = nl.join(lines)
    if draw(st.integers(0, 5)) == 0:
        s = draw(mutate(s))
    return s


@given(ical_text(), st.one_of(st.none(), st.sampled_from(["Test/Zone"] * 6 + ["EST", "America/New_York", "X", ""])), dts(naive_only=True, ymin=1960, ymax=2040))
@settings(max_examples=250)
def test_tzical(s, key, d):
    f = f"__import__('io').StringIO({s!r})"
    c = same("tz.tz.tzical", PE(f))
    same("tz.tzical", PE(f))
    if not isinstance(c, Pair):
        return
    c.call("keys")
    same("tz.tz.tzical.keys", c)
    if key is None:
        c.call("get"); same("tz.tz.tzical.get", c)
    else:
        c.call("get", key); same("tz.tz.tzical.get", c, key)
    c.call("get", "Test/Zone")
    z = c.call("get", key or "Test/Zone")
    if isinstance(z, Pair):
        for n in ("utcoffset", "dst", "tzname"):
            z.call(n, d)
        z.call("__repr__")


@given(junk, st.one_of(junk, st.none()))
def test_tzical_junk(a, k):
    same("tz.tzical", a)
    same("tz.tzical", PE("__import__('io').StringIO('')"))
    same("tz.tzical", PE("__import__('io').BytesIO(b'BEGIN:VTIMEZONE\\nTZID:A\\nEND:VTIMEZONE')"))
    same("tz.tzical", "/nonexistent")
    same("tz.tzical")
    c = same("tz.tzical", PE("__import__('io').StringIO('BEGIN:VTIMEZONE\\nTZID:A\\nBEGIN:STANDARD\\nDTSTART:20070101T000000\\nTZOFFSETFROM:+0100\\nTZOFFSETTO:+0200\\nEND:STANDARD\\nEND:VTIMEZONE\\n')"))
    if isinstance(c, Pair):
        c.call("get", k); c.call("get", a); c.call("keys")
        z = c.call("get", "A")
        c.call("get", "A", 1)
        same("tz.tz.tzical.get", c, "A")


# ---------- tz helpers ----------
@given(st.one_of(dts(), edge_dts()), opt_tz)
@settings(max_examples=300)
def test_datetime_exists(d, tz):
    same("tz.datetime_exists", d, tz) if tz is not None else same("tz.datetime_exists", d)
    same("tz.tz.datetime_exists", d, tz)
    same("tz.datetime_ambiguous", d, tz) if tz is not None else same("tz.datetime_ambiguous", d)
    same("tz.tz.datetime_ambiguous", d, tz)
    same("tz.resolve_imaginary", d)
    same("tz.tz.resolve_imaginary", d)


@given(st.integers(0, 1), st.integers(1, 12), st.integers(1, 31), st.integers(0, 3), st.sampled_from(ZN), st.integers(0, 1))
@settings(max_examples=300)
def test_dst_edges(_, m, d, h, n, fold):
    for y in (2007, 2019, 2020, 2021, 2023):
        x = dt(y, m, min(d, 28), h, 30, 0, 0, f"{TZ}.gettz({n!r})", fold)
        same("tz.datetime_exists", x)
        same("tz.datetime_ambiguous", x)
        same("tz.resolve_imaginary", x)
        same("tz.enfold", x, fold)
        same("tz.enfold", x)


@given(st.sampled_from(["America/New_York", "Europe/London", "Australia/Lord_Howe", "Europe/Dublin"]), st.sampled_from([(3, 8), (3, 9), (3, 10), (3, 29), (3, 31), (10, 25), (11, 1), (11, 7), (4, 5), (10, 4), (4, 1), (10, 31), (3, 14), (11, 6)]),
       st.integers(0, 4), st.sampled_from([0, 30]), st.integers(0, 1), st.sampled_from([2019, 2020, 2021]))
@settings(max_examples=300)
def test_dst_exact(n, md, h, mi, fold, y):
    x = dt(y, md[0], md[1], h, mi, 0, 0, f"{TZ}.gettz({n!r})", fold)
    same("tz.datetime_exists", x)
    same("tz.datetime_ambiguous", x)
    same("tz.resolve_imaginary", x)
    same("tz.tz.resolve_imaginary", x)
    x = dt(y, md[0], md[1], h, mi)
    z = f"{TZ}.gettz({n!r})"
    same("tz.datetime_exists", x, PE(z)); same("tz.datetime_ambiguous", x, PE(z))


@given(junk, junk)
def test_helpers_junk(a, b):
    same("tz.datetime_exists", a, b)
    same("tz.datetime_ambiguous", a, b)
    same("tz.resolve_imaginary", a)
    same("tz.enfold", a, b)
    same("tz.enfold", dt(2020, 1, 1), a)
    same("tz.datetime_exists", dt(2020, 1, 1), a)
    same("tz.datetime_ambiguous", dt(2020, 1, 1), a)
    same("tz.datetime_exists", dt(2020, 1, 1), PE("object()"))


@given(dts(), st.sampled_from([0, 1, 2, -1, 5, True, False]))
def test_enfold(d, f):
    same("tz.enfold", d, f)
    same("tz.enfold", d, fold=f)
    same("tz.enfold", d)


def test_available_and_paths():
    same("tz.available_iana_timezones")
    same("tz.tz.available_iana_timezones")
    same("tz.available_iana_timezones", True)
    get("tz.TZPATH")
    same("tz.reset_tzpath")
    same("tz.reset_tzpath", ["/usr/share/zoneinfo"])
    get("tz.TZPATH")
    same("tz.reset_tzpath", to=["/x", "relative", "/usr/share/zoneinfo"])
    get("tz.TZPATH")
    same("tz.reset_tzpath", 5)
    same("tz.reset_tzpath", "x")
    same("tz.reset_tzpath", [])
    get("tz.TZPATH")
    same("tz.gettz", "America/New_York")
    same("tz.reset_tzpath", None)
    get("tz.TZPATH")
    same("tz.reset_tzpath", ["/usr/share/zoneinfo", "/usr/lib/zoneinfo", "/usr/share/lib/zoneinfo", "/etc/zoneinfo"])


def test_warnings_classes():
    for n in ("tz.DeprecatedTzFormatWarning", "tz.DeprecatedTzKeyWarning", "tz.tz.DeprecatedTzKeyWarning"):
        same(n)
        same(n, "x")
        same(n, "x", 2)


@given(st.sampled_from(["../UTC", "/etc/passwd", "UTC/../UTC", "America/../UTC", "./UTC", "a/b/../../UTC", "\x00", "UTC\x00", "..", "Europe/.", "Etc/GMT-14", "Etc/GMT-15"]))
def test_gettz_escapes(n):
    same("tz.gettz", n)
    z = same("tz.tzfile", n)
