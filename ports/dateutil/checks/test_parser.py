from hypothesis import given, strategies as st, settings
from portwright.compare import same, get, PythonExpression as PE
from portwright.compare.strategies import text
from portwright.compare.session import Pair
from helpers import *

PM = mod("parser")


@st.composite
def date_part(draw):
    y = draw(st.integers(1, 9999)); yy = y % 100
    m = draw(st.integers(1, 12)); d = draw(st.integers(1, 31))
    mon = draw(st.sampled_from(MONTHS))
    sfx = draw(st.sampled_from(["", "st", "nd", "rd", "th"]))
    fmt = draw(st.sampled_from([
        "{y}-{m:02d}-{d:02d}", "{y}/{m}/{d}", "{d}/{m}/{y}", "{m}/{d}/{yy:02d}", "{m}.{d}.{y}", "{d}-{mon}-{y}", "{d} {mon} {y}",
        "{mon} {d}, {y}", "{mon} {d}{sfx}", "{d}{sfx} of {mon}", "{mon} {y}", "{y}{m:02d}{d:02d}", "{yy:02d}{m:02d}{d:02d}", "{mon}-{d}",
        "{d} {mon}", "{mon}{d}", "{y}", "{m}/{d}", "{mon} {yy:02d}", "{y} {mon} {d}", "{d}.{m}.{yy:02d}", "{y}.{m}.{d}", "{y}{mon}{d}",
        "{d}{mon}{yy:02d}", "{y}-{m}", "{m}-{y}", "{mon}.{d}.{y}", "'{yy:02d}", "{d} {mon} '{yy:02d}", "{y}-W{m:02d}", "{m}/{d}/{y}",
        "{wd} {mon} {d} {y}", "{wd}, {d} {mon} {y}", "{wd}", "{wd} {d}", "{y} {m} {d}", "{d} {m} {y}", "{m}-{d}-{y}", "{y}/{mon}/{d}",
        "{mon} {d} {y} A.D.", "{mon} {d} {y} BC", "{y}{m:02d}", "{yy:02d}-{m}-{d}", "{y}, {mon} {d}",
    ]))
    return fmt.format(y=y if draw(st.integers(0, 5)) else draw(st.integers(1900, 2100)), yy=yy, m=m, d=d, mon=mon, sfx=sfx, wd=draw(st.sampled_from(WDAYS)))


@st.composite
def time_part(draw):
    h = draw(st.integers(0, 24)); mi = draw(st.integers(0, 59)); s = draw(st.integers(0, 61)); f = draw(st.integers(0, 999999))
    ap = draw(st.sampled_from(["am", "pm", "AM", "PM", "a.m.", "p.m.", "a", "p", " am", " PM", ""]))
    h12 = draw(st.integers(0, 13))
    return draw(st.sampled_from([
        "{h:02d}:{mi:02d}", "{h:02d}:{mi:02d}:{s:02d}", "{h:02d}:{mi:02d}:{s:02d}.{f:06d}", "{h12}{ap}", "{h12}:{mi:02d}{ap}", "{h12}:{mi:02d}:{s:02d} {ap}",
        "{h:02d}{mi:02d}", "{h:02d}{mi:02d}{s:02d}", "{h:02d}.{mi:02d}", "{h}h{mi}m{s}s", "{h}h", "{mi} minutes", "{h:02d}:{mi:02d}:{s:02d},{f}",
        "T{h:02d}:{mi:02d}:{s:02d}", "{h:02d}:{mi:02d}:{s:02d}.{f:03d}", "{h:02d}:{mi:02d}.{s}", "{h:02d}:{mi:02d}:{s:02d}.", "{h:02d}{mi:02d}{s:02d}.{f}",
        "{h12} o'clock", "noon", "{h12} {ap}", "{h}:{mi}:{s}", "{h:02d}:{mi:02d}:{s:02d}:{f}", "{s}.{f}",
    ])).format(h=h, mi=mi, s=s, f=f, ap=ap, h12=h12)


tz_part = st.sampled_from(["", "", "", " UTC", " Z", "Z", " EST", " EDT", " PST", " GMT", " +0530", " -05:00", "+05", " GMT+3", " UTC-05:00", " (EST)",
                           " XYZ", " America/New_York", " BRT", "+1", " -0800", " UT", " CET", " JST", " utc", " Zulu", "-07:30", "+00:00", " +24:00", " -2400",
                           " +99:99", " GMT-0", " UTC+5.5", " (PST)", " +0100 (CET)", "+05:30:15", "−05:00"])


@st.composite
def dt_string(draw):
    parts = [draw(date_part())] if draw(st.integers(0, 9)) else []
    if draw(st.integers(0, 3)):
        parts.append(draw(time_part()))
    sep = draw(st.sampled_from([" ", " ", "T", ", ", "  ", " at ", " on ", "\t"]))
    if draw(st.integers(0, 6)) == 0:
        parts.reverse()
    s = sep.join(parts) + draw(tz_part)
    if draw(st.integers(0, 5)) == 0:
        s = draw(st.sampled_from(["Today is ", "on ", "the ", "foo ", "(", "Date: ", "approx "])) + s + draw(st.sampled_from(["", " foo", " bar baz", ")", "."]))
    if draw(st.integers(0, 6)) == 0:
        s = draw(maybe_mutate(st.just(s)))
    return s


DEFAULTS = st.one_of(st.none(), st.just(dt(2003, 9, 25)), st.just(dt(2000, 2, 29, 1, 2, 3, 4)), st.just(dt(2001, 1, 31, 5, 6, 7, tz=f"{mod('tz')}.tzutc()")),
                     st.just(dt(1999, 12, 31, 23, 59, 59, 999999)), st.just(dt(2019, 3, 31)), st.just(dt(2015, 5, 30, tz=f"{mod('tz')}.gettz('America/New_York')")))
TZINFOS = st.one_of(st.none(), st.none(), st.just({"EST": -18000, "XYZ": 3600}), st.just({"BRST": -10800, "EST": PE(f"{mod('tz')}.gettz('America/New_York')"), "XYZ": PE(f"{mod('tz')}.tzoffset('XYZ', 7200)")}),
                    st.just({"EST": 18000.5, "UTC": PE(f"{mod('tz')}.UTC")}), st.just({"XYZ": "bad"}), st.just({"EST": None}),
                    st.just(PE("lambda name, off: 3600 if name == 'XYZ' else None")),
                    st.just(PE(f"lambda name, off: {mod('tz')}.tzoffset(name, off or 0) if name else None")),
                    st.just(PE("lambda name, off: (_ for _ in ()).throw(KeyError(name))")), st.just(PE("lambda name, off: 'x'")),
                    st.just(PE("{}")), st.just(PE("__import__('collections').defaultdict(lambda: 1800)")), st.just(5), st.just([]))


@given(dt_string(), DEFAULTS, st.one_of(st.none(), st.booleans()), st.one_of(st.none(), st.booleans()), st.booleans(), st.booleans(), TZINFOS)
@settings(max_examples=400)
def test_parse(s, default, dayfirst, yearfirst, ignoretz, fuzzy, tzinfos):
    kw = {}
    if default is not None: kw["default"] = default
    if dayfirst is not None: kw["dayfirst"] = dayfirst
    if yearfirst is not None: kw["yearfirst"] = yearfirst
    if ignoretz: kw["ignoretz"] = True
    if fuzzy: kw["fuzzy"] = True
    if tzinfos is not None: kw["tzinfos"] = tzinfos
    same("parser.parse", s, **kw)


@given(dt_string(), DEFAULTS, st.booleans(), st.booleans())
@settings(max_examples=200)
def test_parse_fuzzy_tokens(s, default, dayfirst, yearfirst):
    kw = {"fuzzy_with_tokens": True, "dayfirst": dayfirst, "yearfirst": yearfirst}
    if default is not None: kw["default"] = default
    same("parser.parse", s, **kw)
    same("parser.parse", s, fuzzy_with_tokens=True, fuzzy=False)


@given(dt_string())
def test_parse_plain(s):
    same("parser.parse", s)
    same("parser.parse", s, default=dt(2000, 1, 1))
    same("parser.parse", s, None)


@given(st.text(alphabet="0123456789 :/-.,+apmAPMTZ'()٣ 　", max_size=20), DEFAULTS, st.booleans(), st.booleans(), st.booleans())
@settings(max_examples=300)
def test_parse_dense(s, default, dayfirst, yearfirst, fuzzy):
    kw = dict(dayfirst=dayfirst, yearfirst=yearfirst, fuzzy=fuzzy)
    if default is not None: kw["default"] = default
    same("parser.parse", s, **kw)


@given(text(max_size=20), DEFAULTS, st.booleans())
def test_parse_text(s, default, fuzzy):
    kw = {"fuzzy": fuzzy}
    if default is not None: kw["default"] = default
    same("parser.parse", s, **kw)
    same("parser.parse", "Jan 5 2020 " + s, **kw)
    same("parser.parse", "10:30 " + s, default=dt(2000, 1, 1), **{"fuzzy": fuzzy})


@given(junk, junk)
def test_parse_junk(a, b):
    same("parser.parse", a)
    same("parser.parse", "2020-01-01", default=a)
    same("parser.parse", "2020-01-01", tzinfos=a)
    same("parser.parse", "2020-01-01", parserinfo=a)
    same("parser.parse", "2020-01-01", dayfirst=a, yearfirst=b)
    same("parser.parse", "10 EST", tzinfos=a, default=dt(2000, 1, 1))
    same("parser.parse")


@given(st.sampled_from(["2020-01-01", "Jan 1 2020 10:00", "10:30", "5/6/7", "2020-01-01T10:00:00Z"]), st.sampled_from(
    [b"2020-01-01", bytearray(b"1 Jan 2020"), b"", 20200101, 1.5, ["2020"], ("2020",), True, None, PE("__import__('io').StringIO('2020-01-01')"),
     PE("type('S', (str,), {})('2020-01-01')")]))
def test_parse_types(_, x):
    same("parser.parse", x)
    same("parser.parse", x, fuzzy=True)


@given(st.sampled_from(["Jan 5 2020", "2020-02-30", "31 Feb 2020", "2019-02-29", "Feb 29 2020", "00:00:60", "24:00", "24:00:01", "2020-13-01", "0000-01-01",
                        "10000-01-01", "5 5 5", "99", "100", "1e5", "12345678901234567890", "1 2 3 4", "Sat", "Sunday", "monday 5", "12 am", "12 pm",
                        "0 am", "13 pm", "10 oclock", "0:0:0.0000001", "1.5", "T", "  ", "", "\x00", "a", "of", "Jan of 2020", "10 AM EST", "10 A.M.",
                        "2020-01-01 +25:00", "2020-01-01 -00:00", "2020-01-01 Z", "2020-01-01 UTC+3", "2020-01-01 UTC-3", "10:00 GMT+5:30", "10:00 +05:30:00",
                        "1/1/1/1", "2020 jan 1 1", "Thu Sep 25 10:36:28 BRST 2003", "Thu Sep 25 10:36:28 2003", "2003-09-25T10:49:41.5-03:00", "20030925T104941-0300",
                        "10:36:28.0000001", "10.5.30", "1 hr 3 min", "3 weeks", "0:0", "29 Feb 1900", "29 Feb 2000", "Feb 29 100", "1 jan 99", "1 jan 49", "1 jan 50",
                        "1/2/3", "03/04/05", "99/12/31", "2000-1-1", "12/31/99", "31/12/99", "00-01-02", "'99", "1999 12 31 11:59 PM", "12:59:59 PM", "7.30pm"]),
       DEFAULTS, st.one_of(st.none(), st.booleans()), st.one_of(st.none(), st.booleans()), st.booleans())
def test_parse_fixed(s, default, df, yf, fuzzy):
    kw = {"fuzzy": fuzzy}
    if default is not None: kw["default"] = default
    if df is not None: kw["dayfirst"] = df
    if yf is not None: kw["yearfirst"] = yf
    same("parser.parse", s, **kw)


# ---------- parserinfo ----------
@given(st.booleans(), st.booleans(), st.one_of(st.sampled_from(["jan", "Mon", "am", "pm", "of", "at", "UTC", "z", "est", "h", "Hours", "second", "x", "", "st", "Sept", "ad", "bc", " ", "."]), text(max_size=5), junk))
def test_parserinfo(df, yf, w):
    p = same("parser.parserinfo", df, yf)
    if not isinstance(p, Pair):
        return
    for m in ("jump", "weekday", "month", "hms", "ampm", "pertain", "utczone", "tzoffset"):
        p.call(m, w)
    p.call("convertyear", 5)
    p.call("convertyear", 99, True)
    p.call("convertyear", 1999)
    p.call("convertyear", 49); p.call("convertyear", 50); p.call("convertyear", 0); p.call("convertyear", w)
    p.get("dayfirst"); p.get("yearfirst")
    same("parser.parse", "10 Jan 05 3pm EST", parserinfo=p)
    same("parser.parse", "01/02/03", parserinfo=p)
    same("parser.parse", "Sat 5th of x", parserinfo=p, fuzzy=True)


@given(dt_string(), st.booleans(), st.booleans())
@settings(max_examples=150)
def test_parse_with_parserinfo(s, df, yf):
    p = same("parser.parserinfo", dayfirst=df, yearfirst=yf)
    if not isinstance(p, Pair):
        return
    same("parser.parse", s, parserinfo=p, default=dt(2003, 9, 25))
    same("parser.parse", s, parserinfo=p, default=dt(2003, 9, 25), dayfirst=not df)
    same("parser.parse", s, parserinfo=p, fuzzy=True, default=dt(2003, 9, 25))


CUSTOM = (f"type('PI',({PM}.parserinfo,),{{'MONTHS':[('Eno','Enero'),('Feb','Febrero'),('Mar','Marzo'),('Abr','Abril'),('May','Mayo'),('Jun','Junio'),"
          "('Jul','Julio'),('Ago','Agosto'),('Sep','Septiembre'),('Oct','Octubre'),('Nov','Noviembre'),('Dic','Diciembre')],"
          "'WEEKDAYS':[('Lun','Lunes'),('Mar','Martes'),('Mie','Miercoles'),('Jue','Jueves'),('Vie','Viernes'),('Sab','Sabado'),('Dom','Domingo')],"
          "'JUMP':[' ','.',',',';','-','/',\"'\",'de','y'],'AMPM':[('am','a'),('pm','p')],'UTCZONE':['UTC','GMT','Z','UT','ZULU'],'PERTAIN':['del'],"
          "'HMS':[('h','hr','hrs'),('m','min'),('s','sec')]})")
CUSTOM_STRS = st.sampled_from(["15 de Enero de 2020", "Lun 3 Abr 2021 10:30", "5 Ago 99 3pm", "Dom 12 Dic", "1 del Mar", "10 Sept 2020", "Jan 5 2020", "10 h 5 min 3 sec",
                               "Martes 10 de Octubre del 2000 10:00 GMT", "UT 10:00", "3 y 4 y 5", "2020 Feb 29"])


@settings(max_examples=15)
@given(CUSTOM_STRS, st.booleans(), st.booleans(), st.booleans())
def test_custom_parserinfo(s, df, yf, fuzzy):
    p = same("parser.parserinfo") if False else None
    kw = {"parserinfo": PE(f"{CUSTOM}(dayfirst={df}, yearfirst={yf})"), "fuzzy": fuzzy, "default": dt(2003, 9, 25)}
    same("parser.parse", s, **kw)
    same("parser.parse", s, parserinfo=PE(f"{CUSTOM}()"), default=dt(2003, 9, 25))
    same("parser.parse", s, parserinfo=PE(f"{PM}.parserinfo"), default=dt(2003, 9, 25))
    same("parser.parse", s, parserinfo=PE(f"{PM}.parserinfo(True, False)"), default=dt(2003, 9, 25))


@given(st.sampled_from(["jan", "feb", "Marzo", "lun", "de", "am", "sec", "z", "Ago", "mie", "del", "x"]))
def test_custom_parserinfo_methods(w):
    p = same("parser.parserinfo")
    # methods of an instance of a subclass are only reachable through parse; exercise lookup on the base
    if isinstance(p, Pair):
        for m in ("jump", "weekday", "month", "hms", "ampm", "pertain", "utczone", "tzoffset"):
            p.call(m, w)


@given(junk, junk)
def test_parserinfo_junk(a, b):
    same("parser.parserinfo", a, b)
    same("parser.parserinfo", dayfirst=a)
    same("parser.parserinfo", 1, 2, 3)
    p = same("parser.parserinfo")
    if isinstance(p, Pair):
        for m in ("jump", "weekday", "month", "hms", "ampm", "pertain", "utczone", "tzoffset", "convertyear"):
            p.call(m, a)
            p.call(m)
        p.call("convertyear", 5, a)


# ---------- ParserError / warning ----------
@given(st.one_of(text(max_size=8), junk), st.one_of(text(max_size=8), junk))
def test_exceptions(a, b):
    same("parser.ParserError", a)
    same("parser.ParserError", a, b)
    same("parser.ParserError")
    same("parser.UnknownTimezoneWarning", a)
    same("parser.UnknownTimezoneWarning", a, b)
    same("parser.UnknownTimezoneWarning")


def test_modules():
    get("parser")
    get("parser.parse")
    get("parser.ParserError")


@given(st.sampled_from(["10:00 XYZ", "10:00 PDT", "2020-01-01 10:00 foo", "Jan 1 2020 12:00 CEST", "1 Jan 2020 ABC+3", "10 BST", "10 IST", "10 JST", "10 AEST"]))
def test_unknown_tz_warning(s):
    same("parser.parse", s, default=dt(2000, 1, 1))
    same("parser.parse", s, default=dt(2000, 1, 1), tzinfos={"XYZ": 3600})
    same("parser.parse", s, default=dt(2000, 1, 1), ignoretz=True)
