import math
from decimal import Decimal

from hypothesis import given, settings, strategies as st
from portwright.compare import same, get, PythonExpression as PE
from portwright.compare.strategies import text

settings.register_profile("p", max_examples=60, deadline=None)
settings.load_profile("p")

LOCALES = ["de_DE", "fr_FR", "it_IT", "pt_BR", "hu_HU", "lv", "tr_TR", "ru_RU", "pl_PL",
           "ja_JP", "ar", "sl_SI", "en_GB", "en", None, "xx_YY", "fr", "zh_CN", "uk_UA", "tlh", ""]

big_ints = st.one_of(st.integers(-50, 50), st.integers(-10**6, 10**6),
                     st.integers(-10**40, 10**40), st.integers(-10**105, 10**105),
                     st.sampled_from([10**3, 10**6, 10**9, 10**24, 10**24 - 1, 10**33, 10**100,
                                      999999, 999_950, 999_999_999, 10**100 - 1, -10**100, 0, 1, -1,
                                      10**4300, 10**4301]))
floats = st.one_of(st.floats(allow_nan=True, allow_infinity=True),
                   st.floats(-1e12, 1e12), st.floats(-1e-5, 1e-5),
                   st.sampled_from([0.0, -0.0, 1e308, -1e308, 5e-324, 0.5, 1.5, 2.5, 9.995, 999.9995,
                                    float("inf"), float("-inf"), float("nan")]))
num_str = st.one_of(
    st.integers(-10**12, 10**12).map(str),
    st.floats(-1e9, 1e9).map(repr),
    st.floats(-1e9, 1e9).map(lambda f: f"{f:,.2f}"),
    st.floats(-1e9, 1e9).map(lambda f: f"{f:,.2f}".replace(",", ".").replace(".", ",", 1)),
    st.sampled_from(["", " ", " 12 ", "1_000", "1e5", "-1e5", "inf", "-inf", "nan", "NaN", "Infinity",
                     "٣٤", "１２３", "1,000", "1.000,5", "1 000", "0x10", "+5", "--5", "1.", ".5", "-.5",
                     "1,2,3", "1.2.3", "12 345", "foo", "10" * 2200, "1" + "0" * 4400]),
    text(max_size=8))
weird = st.sampled_from([None, True, False, [], [1], (1,), {}, b"12", b"x", bytearray(b"7"),
                         Decimal("1234.5678"), Decimal("NaN"), Decimal("Infinity"), Decimal("-0"),
                         Decimal("1e30"), PE("__import__('fractions').Fraction(7,2)"), PE("__import__('fractions').Fraction(1,3)"), PE('1j'), PE('object'),
                         PE("__import__('datetime').timedelta(seconds=5)"),
                         PE("type('A',(),{'__int__':lambda s:7,'__float__':lambda s:7.5,'__str__':lambda s:'A!'})()"),
                         PE("type('B',(),{'__repr__':lambda s:'objB','__str__':lambda s:'objB','__float__':lambda s:1/0})()"),
                         PE("type('C',(),{'__repr__':lambda s:'objC','__str__':lambda s:'objC','__float__':lambda s:float('x')})()"),
                         PE("type('D',(),{'__repr__':lambda s:'objD','__str__':lambda s:'objD','__index__':lambda s:12})()"),
                         PE("type('E',(),{'__repr__':lambda s:'objE','__str__':lambda s:'objE','__int__':lambda s:'a','__float__':lambda s:3.0})()"),
                         PE("type('F',(int,),{'__str__':lambda s:'fstr'})(42)"),
                         PE("type('G',(float,),{})(2.5)")])
anynum = st.one_of(big_ints, floats, num_str, weird)
numish = st.one_of(big_ints, floats, num_str)


def with_locale(loc, fn):
    try:
        same("activate", loc)
        fn()
    finally:
        same("deactivate")


locales = st.sampled_from(LOCALES)


# ---- version / unit
def test_version():
    same("__version__") if False else get("__version__")


@given(st.one_of(st.integers(-3, 10), st.sampled_from(["MICROSECONDS", "years", 1.0, None, True]),
                 text(max_size=4)))
def test_unit_call(v):
    same("time.Unit", v)


def test_unit_members():
    for i in range(8):
        p = same("time.Unit", i)
        for attr in ("name", "value"):
            p.get(attr)
        for j in range(8):
            p.call("__lt__", PE(f"__import__('humanize').time.Unit({j})"))
            p.call("__le__", PE(f"__import__('humanize').time.Unit({j})"))
            p.call("__gt__", PE(f"__import__('humanize').time.Unit({j})"))
            p.call("__ge__", PE(f"__import__('humanize').time.Unit({j})"))
            p.call("__eq__", PE(f"__import__('humanize').time.Unit({j})"))
        for other in (1, "x", None, 2.5):
            p.call("__lt__", other)
            p.call("__ge__", other)
            p.call("__eq__", other)
        p.call("__repr__")
        p.call("__str__")


# ---- i18n
@given(locales)
def test_activate(loc):
    try:
        same("activate", loc)
        same("thousands_separator")
        same("decimal_separator")
        same("i18n.get_translation")
    finally:
        same("deactivate")


@given(st.one_of(locales, text(max_size=6), st.sampled_from([5, b"de", ["de_DE"], 1.5, PE('object')])),
       st.one_of(st.none(), st.sampled_from(["/nonexistent", "/tmp", "", "/work/upstream/src/humanize/locale", b"x", 5]),
                 text(max_size=5)))
def test_activate_path(loc, path):
    try:
        same("activate", loc, path)
        same("decimal_separator")
    finally:
        same("deactivate")


def test_activate_returns_translation():
    for loc in ("de_DE", "fr_FR", "ru_RU", "ar"):
        try:
            t = same("activate", loc)
            for m in ("gettext", "info", "charset"):
                try:
                    t.call(m, "one") if m == "gettext" else t.call(m)
                except Exception:
                    pass
            t.call("ngettext", "%d second", "%d seconds", 3)
            t.call("pgettext", "1 (male)", "st")
            same("activate", loc)
            same("i18n.get_translation")
        finally:
            same("deactivate")


def test_deactivate_idempotent():
    same("deactivate")
    same("deactivate")
    same("thousands_separator")
    same("decimal_separator")
    same("i18n.get_translation")


# ---- number
@given(anynum, st.sampled_from(["male", "female", "x", "", None, 5, "MALE"]) | st.none())
def test_ordinal(v, g):
    same("ordinal", v, g)


@given(anynum)
def test_ordinal_default(v):
    same("ordinal", v)


@given(st.integers(-1000, 1000))
def test_ordinal_small(v):
    same("ordinal", v)
    same("ordinal", v, "female")


@given(anynum, locales)
def test_ordinal_locale(v, loc):
    with_locale(loc, lambda: (same("ordinal", v), same("ordinal", v, gender="female")))


ndigits = st.one_of(st.none(), st.integers(-3, 12), st.integers(0, 30), st.sampled_from([True, 1.5, "2", 10**10, -1, 0]))


@given(anynum, ndigits)
def test_intcomma(v, n):
    same("intcomma", v, n)


@given(anynum)
def test_intcomma_default(v):
    same("intcomma", v)


@given(st.one_of(num_str, big_ints, floats), ndigits, locales)
def test_intcomma_locale(v, n, loc):
    with_locale(loc, lambda: (same("intcomma", v, n), same("intcomma", v)))


@given(st.integers(-10**9, 10**9), locales)
def test_intcomma_locale_str(i, loc):
    def f():
        for s in (f"{i:,}", f"{i}.5", f"{i:,}".replace(",", "."), f"{i:,}".replace(",", " "), f"{i:,}.25".replace(",", " ").replace(".25", ",25")):
            same("intcomma", s)
            same("intcomma", s, 1)
    with_locale(loc, f)


formats = st.one_of(st.sampled_from(["%.1f", "%0.3f", "%d", "%i", "%.0f", "%e", "%g", "%s", "%5.2f", "%+.1f",
                                     "%%", "%", "%z", "%d %d", "x%.1fy", "%(a)s", "%r", "%x", "%c", "", "%.100f", "%10.3E"]),
                    text(max_size=6), st.sampled_from([None, 5, b"%d"]))


@given(anynum, formats)
def test_intword(v, f):
    same("intword", v, f)


@given(anynum)
def test_intword_default(v):
    same("intword", v)


@given(st.one_of(big_ints, st.floats(-1e40, 1e40), num_str), st.sampled_from(["%.1f", "%.0f", "%d", "%.3f", "%.2e"]), locales)
def test_intword_locale(v, f, loc):
    with_locale(loc, lambda: (same("intword", v, f), same("intword", v)))


@given(st.integers(0, 105), st.sampled_from([1, 2, 5, 9]), st.sampled_from([-1, 0, 1]))
def test_intword_boundaries(e, m, d):
    for f in ("%.1f", "%.0f", "%.2f"):
        same("intword", m * 10**e + d, f)
        same("intword", 10**e - 1 + d, f)
        same("intword", 10**e - 10**max(e - 3, 0), f)
        same("intword", -(10**e) + d, f)
        same("intword", float(10**e - 1), f)


@given(anynum)
def test_apnumber(v):
    same("apnumber", v)


@given(st.one_of(st.integers(-3, 12), st.floats(-3, 12), st.integers(-3, 12).map(str)), locales)
def test_apnumber_locale(v, loc):
    with_locale(loc, lambda: same("apnumber", v))


@given(anynum)
def test_fractional(v):
    same("fractional", v)


@given(st.integers(-20, 20), st.integers(1, 2000))
def test_fractional_ratio(n, d):
    same("fractional", n / d)
    same("fractional", float(n) + 1 - 1e-9)
    same("fractional", PE(f"__import__('fractions').Fraction({n},{d})"))
    same("fractional", Decimal(n) / Decimal(d))
    same("fractional", f"{n}/{d}")


@given(anynum, st.one_of(st.integers(-3, 12), st.sampled_from([0, 1, 100, True, 2.5, "3", None, 10**30, -10**30])))
def test_scientific(v, p):
    same("scientific", v, p)


@given(anynum)
def test_scientific_default(v):
    same("scientific", v)


@given(st.floats(-1e300, 1e300), st.integers(0, 10))
def test_scientific_floats(v, p):
    same("scientific", v, p)
    same("scientific", v * 1e-300, p)


cl_fmt = st.one_of(st.sampled_from(["{:}", "{:.0%}", "{:.2f}", "{}", "{:,}", "{:>8}", "{!r}", "{0}", "{x}", "{", "}", "{:d}", "{:s}",
                                    "{:.3e}", "{0:.1f}{0:.2f}", "{:10.3f}", "no braces", "{:{}}", "{[0]}", "{.real}"]),
                   text(max_size=5),
                   st.sampled_from([PE("lambda v: str(v)"), PE("lambda v: f'<{v}>'"), PE("lambda v: 5"),
                                    PE("lambda v: 1/0"), PE("__import__('humanize').intword"), PE("__import__('humanize').metric"),
                                    PE("repr"), 5, None, b"x", ["{}"]]))
cl_num = st.one_of(st.none(), big_ints, floats, st.sampled_from([Decimal("1.5"), Decimal("NaN"), PE("__import__('fractions').Fraction(1,3)"), True, "5", "x", b"1", [1]]))


@given(cl_num, cl_fmt, cl_num, cl_num, st.sampled_from(["<", "", "under ", None, 5]), st.sampled_from([">", "", "over ", None, 5]))
def test_clamp(v, f, fl, ce, ft, ct):
    same("clamp", v, f, fl, ce, ft, ct)


@given(cl_num)
def test_clamp_default(v):
    same("clamp", v)


@given(st.floats(-100, 100), st.floats(-100, 100), st.floats(-100, 100))
def test_clamp_ordered(v, a, b):
    same("clamp", v, "{:.2f}", floor=a, ceil=b)
    same("clamp", v, floor=a)
    same("clamp", v, ceil=b, ceil_token="!")
    same("clamp", v, "{:.0%}", a, b, "lo:", "hi:")
    same("clamp", v, PE("lambda x: repr(x)"), a, b)
    same("clamp", int(v), "{:d}", int(a), int(b))


@given(st.one_of(big_ints, floats, st.sampled_from([Decimal("1.5"), PE("__import__('fractions').Fraction(3,2)"), True, "5", None, [1], PE('1j'), b"1",
                                                    PE("type('X',(),{'__repr__':lambda s:'objX','__str__':lambda s:'objX','__float__':lambda s:3.0})()")])),
       st.one_of(st.sampled_from(["", "V", "W", "°", "′", "″", "Hz"]), text(max_size=3), st.sampled_from([None, 5])),
       st.one_of(st.integers(-2, 12), st.sampled_from([0, 1, 3, 100, True, 2.5, "3", None])))
def test_metric(v, u, p):
    same("metric", v, u, p)


@given(st.one_of(st.floats(-1e35, 1e35), st.floats(-1e-28, 1e-28), st.integers(-10**35, 10**35)), st.integers(1, 8))
def test_metric_range(v, p):
    same("metric", v)
    same("metric", v, "m", p)
    same("metric", v, precision=p)


@given(st.integers(-35, 35), st.sampled_from([1, 9, 9.99, 9.995, 9.9995, 99.95, 999.5, 999.95, 1.5, 12.34, 123.4, 5]), st.integers(1, 6),
       st.sampled_from([1, -1]))
def test_metric_boundaries(e, m, p, s):
    for x in (m * 10.0**e * s, float(f"{m}e{e}") * s, (10.0**e - 10.0 ** (e - 6)) * s, 10.0**e * s):
        same("metric", x, "", p)
        same("metric", x, "B", p)
    same("metric", s * 10 ** max(e, 0), "x", p)


@given(st.sampled_from(["metric", "scientific"]), st.sampled_from([0, -0.0, 1e-30, 1e-31, 9.9999e-31, 1e33, 9.99e32, 9.9999999e32, 5e-324, 1.7976931348623157e308]))
def test_metric_edges(fn, v):
    same(fn, v)
    same(fn, -v)


# ---- lists
items = st.one_of(
    st.lists(st.one_of(text(max_size=5), st.integers(), st.none(), st.floats(), st.booleans()), max_size=6),
    st.lists(text(max_size=3), max_size=5).map(tuple),
    st.lists(st.integers(), max_size=5).map(set),
    st.lists(st.integers(), max_size=5).map(frozenset),
    text(max_size=6),
    st.sampled_from([[], (), "", {}, {"a": 1, "b": 2, "c": 3}, b"abc", bytearray(b"ab"), PE('range(4)'), 5, None, 1.5,
                     PE("(str(i) for i in range(4))"), PE("iter([1,2,3])"), PE("(x for x in ())"),
                     PE("map(str, [1,2])"), PE("{1:'a'}.values()"), PE("{1:'a',2:'b'}.items()"),
                     PE("(lambda: (yield from ['a', 1/0]))()"),
                     PE("type('S',(),{'__str__':lambda s:'S!','__repr__':lambda s:'objS'})()"),
                     [PE("type('R',(),{'__repr__':lambda s:'objR','__str__':lambda s:1/0})()"), "a"],
                     [PE("type('S',(),{'__str__':lambda s:'S!','__repr__':lambda s:'r'})()")] * 3,
                     [[1, 2], (3,), {4: 5}, None, "x"], [Decimal("1.50"), PE("__import__('fractions').Fraction(1,2)")]]))


@given(items)
def test_natural_list(i):
    same("natural_list", i)


@given(st.lists(st.integers(), min_size=0, max_size=6))
def test_natural_list_sizes(i):
    same("natural_list", i)
    same("natural_list", i + [None])
    same("natural_list", [str(x) for x in i])


# ---- filesize
sizes = st.one_of(big_ints, floats, num_str, weird)


@given(sizes, st.booleans(), st.booleans(), formats)
def test_naturalsize(v, b, g, f):
    same("naturalsize", v, b, g, f)


@given(sizes, st.one_of(st.booleans(), st.sampled_from([0, 1, None, "", "x"])))
def test_naturalsize_defaults(v, b):
    same("naturalsize", v)
    same("naturalsize", v, b)
    same("naturalsize", v, gnu=b)
    same("naturalsize", v, binary=b)


@given(st.integers(0, 105), st.sampled_from([-1, 0, 1]), st.booleans(), st.booleans(), st.sampled_from(["%.1f", "%.0f", "%.3f", "%d", "%.2e", "%g"]))
def test_naturalsize_boundaries(e, d, b, g, f):
    for base in (1000, 1024):
        for x in (base**(e % 12) + d, base**(e % 12) - 1 + d, 10**e + d, -(10**e) + d, base**(e % 12) * 999.95, base**(e % 12) * 1023.96):
            same("naturalsize", x, b, g, f)
    same("naturalsize", 999999, b, g, f)
    same("naturalsize", 1023999, b, g, f)
    same("naturalsize", 1, b, g, f)
    same("naturalsize", -1, b, g, f)
    same("naturalsize", 1.0, b, g, f)


@given(sizes, st.booleans(), st.booleans(), locales)
def test_naturalsize_locale(v, b, g, loc):
    with_locale(loc, lambda: same("naturalsize", v, b, g))


# ---- time
BASE = "__import__('datetime')"
tds = st.one_of(
    st.builds(lambda **k: PE(f"{BASE}.timedelta(" + ",".join(f"{a}={b!r}" for a, b in k.items()) + ")"),
              days=st.integers(-3000, 3000), seconds=st.integers(-100000, 100000), microseconds=st.integers(-2 * 10**6, 2 * 10**6)),
    st.builds(lambda d, s, u: PE(f"{BASE}.timedelta({d},{s},{u})"), st.integers(0, 800), st.integers(0, 86399), st.sampled_from([0, 1, 500, 999, 999999, 123000, 1000, 499999, 500000])),
    st.sampled_from([PE(f"{BASE}.timedelta(0)"), PE(f"{BASE}.timedelta.max"), PE(f"{BASE}.timedelta.min"),
                     PE(f"{BASE}.timedelta(days=364, hours=23, minutes=59, seconds=59)"),
                     PE(f"{BASE}.timedelta(days=365)"), PE(f"{BASE}.timedelta(days=547)"), PE(f"{BASE}.timedelta(days=730)"),
                     PE(f"{BASE}.timedelta(days=15,hours=6)"), PE(f"{BASE}.timedelta(microseconds=1)"), PE(f"{BASE}.timedelta(microseconds=999)"),
                     PE(f"{BASE}.timedelta(milliseconds=1)"), PE(f"{BASE}.timedelta(seconds=59.5)"), PE(f"{BASE}.timedelta(seconds=3599.6)")])
)
secs = st.one_of(st.integers(-10**9, 10**9), st.integers(-10**12, 10**12), st.floats(-1e6, 1e6), st.floats(-1e12, 1e12),
                 st.sampled_from([0, 0.0, -0.0, 1, 59, 60, 61, 3599, 3600, 86399, 86400, 31536000, 1e10, 1e15, 1e17, 1e19, 1e300, -1e300,
                                  float("inf"), float("-inf"), float("nan"), 10**18, 10**30, 0.4, 0.5, 1.5, 2.5, 0.0005, 0.000001, 1e-7,
                                  86400 * 365 * 1.5, 86400 * 30.5, 60 * 59.5, 3600 * 23.5, 3600 * 24 * 364.5, True, False]))
tvals = st.one_of(tds, secs, num_str, weird, st.sampled_from(["12", "1e3", "inf"]))
min_units = st.one_of(st.sampled_from(["seconds", "milliseconds", "microseconds", "SECONDS", "Seconds", "minutes", "hours", "days",
                                       "months", "years", "", "foo", "ſeconds", "microsecond"]),
                      st.sampled_from([None, 5, b"seconds", ["seconds"]]), text(max_size=4))


@given(tvals, st.booleans(), min_units)
def test_naturaldelta(v, m, mu):
    same("naturaldelta", v, m, mu)


@given(tvals)
def test_naturaldelta_default(v):
    same("naturaldelta", v)
    same("naturaldelta", v, months=False)
    same("naturaldelta", v, minimum_unit="milliseconds")
    same("naturaldelta", v, minimum_unit="microseconds")


@given(tvals, st.sampled_from([True, False, 0, 1, None, ""]), st.sampled_from(["seconds", "milliseconds", "microseconds"]))
def test_naturaldelta_units(v, m, mu):
    same("naturaldelta", v, m, mu)


@given(st.integers(0, 800 * 86400))
def test_naturaldelta_int_scan(s):
    same("naturaldelta", s)
    same("naturaldelta", s, False)
    same("naturaldelta", -s)


@given(st.integers(0, 20), st.integers(0, 400))
def test_naturaldelta_boundaries(y, d):
    for s in (0, -1, 1, 43200, 86399):
        t = (y * 365 + d) * 86400 + s
        same("naturaldelta", t)
        same("naturaldelta", t, True)
        same("naturaldelta", t, False)
    same("naturaldelta", (y * 365 + d) * 86400 - 1)
    same("naturaldelta", y * 365 * 86400 + 15 * 86400 + 86400 * (d % 40) / 7)


@given(st.integers(0, 5), st.integers(0, 999999), st.sampled_from(["seconds", "milliseconds", "microseconds"]))
def test_naturaldelta_subsecond(s, us, mu):
    same("naturaldelta", PE(f"{BASE}.timedelta(seconds={s}, microseconds={us})"), True, mu)
    same("naturaldelta", s + us / 1e6, True, mu)


@given(locales, tvals)
def test_naturaldelta_locale(loc, v):
    with_locale(loc, lambda: (same("naturaldelta", v), same("naturaldelta", v, True, "microseconds")))


@given(st.integers(0, 3000), st.sampled_from(["de_DE", "ru_RU", "pl_PL", "ar", "fr_FR", "sl_SI", "tlh", "ja_JP"]))
def test_naturaldelta_plurals(n, loc):
    def f():
        for k in (n, n * 60, n * 3600, n * 86400, n * 86400 * 30, n * 86400 * 365, n * 86400 * 400):
            same("naturaldelta", k)
    with_locale(loc, f)


# fixed "when" reference points
WHENS = [None, PE(f"{BASE}.datetime(2020,3,1,12,0,0)"), PE(f"{BASE}.datetime(2020,1,1)"), PE(f"{BASE}.datetime(1,1,2)"),
         PE(f"{BASE}.datetime(9999,12,30)"), PE(f"{BASE}.datetime(2024,2,29,23,59,59,999999)"),
         PE(f"{BASE}.datetime(2020,3,1,12,0,0,tzinfo={BASE}.timezone.utc)"),
         PE(f"{BASE}.datetime(2020,3,1,12,0,0,tzinfo={BASE}.timezone({BASE}.timedelta(hours=5,minutes=30)))"),
         PE(f"{BASE}.datetime(2020,3,1,12,0,0,tzinfo=__import__('zoneinfo').ZoneInfo('America/New_York'))"),
         0, "x", 5, PE(f"{BASE}.date(2020,1,1)")]
dts = st.one_of(
    st.builds(lambda y, mo, d, h, mi, s, u: PE(f"{BASE}.datetime({y},{mo},{d},{h},{mi},{s},{u})"),
              st.integers(1, 9999), st.integers(1, 12), st.integers(1, 28), st.integers(0, 23), st.integers(0, 59), st.integers(0, 59), st.sampled_from([0, 1, 999999, 500000])),
    st.builds(lambda dd, ss: PE(f"{BASE}.datetime(2020,3,1,12,0,0) + {BASE}.timedelta(days={dd}, seconds={ss})"), st.integers(-900, 900), st.integers(-90000, 90000)),
    st.builds(lambda dd, ss: PE(f"{BASE}.datetime(2020,3,1,12,0,0,tzinfo={BASE}.timezone.utc) + {BASE}.timedelta(days={dd}, seconds={ss})"), st.integers(-900, 900), st.integers(-90000, 90000)),
    st.builds(lambda dd, ss: PE(f"{BASE}.datetime(2020,3,1,12,0,0,tzinfo=__import__('zoneinfo').ZoneInfo('Asia/Kolkata')) + {BASE}.timedelta(days={dd}, seconds={ss})"), st.integers(-900, 900), st.integers(-90000, 90000)),
    st.sampled_from([PE(f"{BASE}.datetime.min"), PE(f"{BASE}.datetime.max"), PE(f"{BASE}.datetime.max.replace(tzinfo={BASE}.timezone.utc)"),
                     PE(f"{BASE}.datetime.min.replace(tzinfo={BASE}.timezone.utc)")]))


@given(st.one_of(dts, tvals), st.booleans(), st.booleans(), min_units, st.sampled_from(WHENS))
def test_naturaltime(v, fu, m, mu, w):
    same("naturaltime", v, fu, m, mu, w)


@given(st.one_of(dts, tvals))
def test_naturaltime_default(v):
    same("naturaltime", v)
    same("naturaltime", v, future=True)
    same("naturaltime", v, when=WHENS[1])
    same("naturaltime", v, True, False, "microseconds", WHENS[1])


@given(st.one_of(secs, tds), st.booleans(), st.sampled_from(WHENS[:3]))
def test_naturaltime_fixed(v, fu, w):
    same("naturaltime", v, fu, True, "seconds", w)
    same("naturaltime", v, fu, False, "milliseconds", w)


@given(st.one_of(dts, tds, secs), st.sampled_from(["de_DE", "ru_RU", "fr_FR", "pl_PL", "ar", "ja_JP", None]), st.booleans())
def test_naturaltime_locale(v, loc, fu):
    with_locale(loc, lambda: same("naturaltime", v, fu, True, "seconds", WHENS[1]))


days_off = st.integers(-1000, 1000)
dates = st.one_of(
    days_off.map(lambda n: PE(f"{BASE}.date.today() + {BASE}.timedelta(days={n})")),
    st.integers(-3, 3).map(lambda n: PE(f"{BASE}.datetime.now().replace(minute=30,second=0,microsecond=0) + {BASE}.timedelta(days={n}, hours=2)")),
    st.integers(-200, 200).map(lambda n: PE(f"{BASE}.datetime.now().replace(minute=30,second=0,microsecond=0) + {BASE}.timedelta(days={n})")),
    st.integers(-200, 200).map(lambda n: PE(f"{BASE}.datetime.now({BASE}.timezone.utc).replace(minute=30,second=0,microsecond=0) + {BASE}.timedelta(days={n})")),
    st.integers(-5, 5).map(lambda n: PE(f"{BASE}.datetime.now(__import__('zoneinfo').ZoneInfo('Pacific/Kiritimati')).replace(minute=30,second=0,microsecond=0) + {BASE}.timedelta(days={n})")),
    st.integers(-5, 5).map(lambda n: PE(f"{BASE}.datetime.now(__import__('zoneinfo').ZoneInfo('Pacific/Pago_Pago')).replace(minute=30,second=0,microsecond=0) + {BASE}.timedelta(days={n})")),
    st.integers(-5, 5).map(lambda n: PE(f"{BASE}.datetime.now({BASE}.timezone({BASE}.timedelta(hours=14))).replace(minute=30,second=0,microsecond=0) + {BASE}.timedelta(days={n})")),
    st.builds(lambda y, m, d: PE(f"{BASE}.date({y},{m},{d})"), st.integers(1, 9999), st.integers(1, 12), st.integers(1, 28)),
    st.sampled_from([PE(f"{BASE}.date.min"), PE(f"{BASE}.date.max"), PE(f"{BASE}.datetime.min"), PE(f"{BASE}.datetime.max"),
                     PE(f"{BASE}.date(2024,2,29)"), PE(f"{BASE}.date.today()"),
                     PE("type('D',(),{'__repr__':lambda s:'objD','__str__':lambda s:'objD','year':2020,'month':2,'day':30})()"),
                     PE("type('D',(),{'__repr__':lambda s:'objD','__str__':lambda s:'objD','year':2020,'month':2,'day':3,'__str__':lambda s:'dd'})()"),
                     PE("type('D',(),{'__repr__':lambda s:'objD','__str__':lambda s:'objD','year':0,'month':1,'day':1,'__str__':lambda s:'zero'})()"),
                     PE("type('D',(),{'__repr__':lambda s:'objD','__str__':lambda s:'objD','year':'x','month':1,'day':1})()"),
                     PE("type('D',(),{'__repr__':lambda s:'objD','__str__':lambda s:'objD','year':2020,'month':1})()"),
                     PE("type('D',(),{'__repr__':lambda s:'objD','__str__':lambda s:'objD','year':2020,'month':1,'day':1,'__str__':lambda s:1/0})()"),
                     PE("type('D',(),{'__repr__':lambda s:'objD','__str__':lambda s:'objD','year':10**30,'month':1,'day':1})()"),
                     PE("type('D',(),{'__repr__':lambda s:'objD','__str__':lambda s:'objD','year':2020.0,'month':1,'day':1})()"),
                     PE("type('D',(),{'__repr__':lambda s:'objD','__str__':lambda s:'objD','year':2020,'month':1,'day':1})()"),
                     PE(f"type('DD',({BASE}.date,),{{}})(2020,5,5)"),
                     None, 5, "2020-01-01", [], 1.5, b"x", PE(f"{BASE}.timedelta(1)")]))
dfmts = st.one_of(st.sampled_from(["%b %d", "%Y-%m-%d", "%A %B", "%c", "%x", "%j %U %w", "%y%%", "", "%", "%Q", "%-d", "%e", "%G-%V", "%s", "%Ez", "%z%Z", "%f", "%#d", "%10Y", "%_d", "%^b", "%P", "%:z", "\x00%Y", "%\udc80"]),
                  text(max_size=4), st.sampled_from([None, 5, b"%Y"]))


@given(dates, dfmts)
def test_naturalday(v, f):
    same("naturalday", v, f)


@given(dates)
def test_naturalday_default(v):
    same("naturalday", v)


@given(dates, st.sampled_from(["de_DE", "fr_FR", "ru_RU", "ja_JP", None]))
def test_naturalday_locale(v, loc):
    with_locale(loc, lambda: same("naturalday", v))


@given(dates)
def test_naturaldate(v):
    same("naturaldate", v)


@given(st.integers(140, 160))
def test_naturaldate_threshold(n):
    for s in (1, -1):
        same("naturaldate", PE(f"{BASE}.date.today() + {BASE}.timedelta(days={s * n})"))


@given(st.integers(-3, 3), st.integers(0, 3))
def test_naturalday_near(n, extra):
    same("naturalday", PE(f"{BASE}.date.today() + {BASE}.timedelta(days={n})"), "%Y/%m/%d")
    same("naturaldate", PE(f"{BASE}.date.today() + {BASE}.timedelta(days={n * 50 + extra})"))


# precisedelta
suppress_st = st.one_of(
    st.just(()),
    st.lists(st.sampled_from(["microseconds", "milliseconds", "seconds", "minutes", "hours", "days", "months", "years", "DAYS", "Hours"]), max_size=8),
    st.lists(st.sampled_from(["microseconds", "milliseconds", "seconds", "minutes", "hours", "days", "months", "years"]), max_size=8).map(tuple),
    st.lists(st.sampled_from(["days", "months", "years"]), max_size=3).map(set),
    st.sampled_from(["days", "d", "", "secs", None, 5, ["foo"], [5], [None], "seconds", "years", "monthsyears", PE("(x for x in ['days','hours'])"),
                     PE("iter(['days',1/0])")]))
pvals = st.one_of(tds, secs, st.none(), num_str, weird,
                  st.sampled_from([PE("[]"), PE("{}")]))
pformats = st.sampled_from(["%0.2f", "%d", "%i", "%.0f", "%0.4f", "%.1f", "%s", "%e", "%g", "%5.1f", "%.3f%%", "%", "abc", "%d %d", "%x", "%.10f"]) | text(max_size=4) | st.sampled_from([None, 5])


@given(pvals, min_units, suppress_st, pformats)
def test_precisedelta(v, mu, sp, f):
    same("precisedelta", v, mu, sp, f)


@given(pvals)
def test_precisedelta_default(v):
    same("precisedelta", v)


@given(st.one_of(tds, secs.filter(lambda x: not isinstance(x, float) or x == x)),
       st.sampled_from(["microseconds", "milliseconds", "seconds", "minutes", "hours", "days", "months", "years"]),
       st.lists(st.sampled_from(["microseconds", "milliseconds", "seconds", "minutes", "hours", "days", "months", "years"]), max_size=7),
       st.sampled_from(["%0.2f", "%d", "%.0f", "%0.4f", "%.1f", "%s", "%.3g"]))
def test_precisedelta_valid(v, mu, sp, f):
    same("precisedelta", v, mu, sp, f)
    same("precisedelta", v, mu, sp)
    same("precisedelta", v, mu)
    same("precisedelta", v, suppress=sp)
    same("precisedelta", v, format=f)


@given(st.sampled_from([0, 1, 59, 60, 3599, 3600, 86399, 86400, 86400 * 30, 86400 * 31, 86400 * 365, 86400 * 366, 86400 * 730, 86400 * 5000,
                        3599.5, 3599.99, 59.999, 59.9999999, 0.9999999, 86399.5, 86400 * 30.5, 86400 * 364.5, 86400 * 365 - 0.5, 1e-6, 5e-7, 1e-3, 0.0015, 123456789.123456,
                        86400 * 365 * 3 + 86400 * 31 + 3661.0005]),
       st.sampled_from(["microseconds", "milliseconds", "seconds", "minutes", "hours", "days", "months", "years"]),
       st.lists(st.sampled_from(["milliseconds", "seconds", "minutes", "hours", "days", "months", "years"]), max_size=4),
       st.sampled_from([1, -1]))
def test_precisedelta_boundaries(v, mu, sp, s):
    for f in ("%0.2f", "%d", "%.0f"):
        same("precisedelta", v * s, mu, sp, f)


@given(locales, pvals, st.sampled_from(["seconds", "microseconds", "hours", "years"]))
def test_precisedelta_locale(loc, v, mu):
    with_locale(loc, lambda: same("precisedelta", v, mu))


@given(st.integers(0, 10**10), st.sampled_from(["de_DE", "ru_RU", "fr_FR", "pl_PL", "ar"]))
def test_precisedelta_big_locale(s, loc):
    with_locale(loc, lambda: (same("precisedelta", s), same("precisedelta", s * 40, "minutes")))


@given(st.integers(0, 10**9), st.integers(0, 10**9))
def test_precisedelta_years_commas(a, b):
    same("precisedelta", PE(f"{BASE}.timedelta(days={a % 3_000_000})"))
    same("precisedelta", PE(f"{BASE}.timedelta(days={a % 3_000_000})"), "years")
    same("precisedelta", PE(f"{BASE}.timedelta(days={a % 3_000_000}, seconds={b % 86400})"), "days", ["years"])
    same("naturaldelta", PE(f"{BASE}.timedelta(days={a % 3_000_000})"))
