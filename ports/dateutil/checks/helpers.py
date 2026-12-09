from hypothesis import strategies as st
from portwright.compare import PythonExpression as PE
from portwright.compare.strategies import text

DU = "__import__('dateutil.{m}',fromlist=['x'])"


def mod(m):
    return DU.format(m=m)


def dt(y, mo=1, d=1, h=0, mi=0, s=0, us=0, tz=None, fold=0):
    args = f"{y},{mo},{d},{h},{mi},{s},{us}"
    if tz is not None:
        args += f",tzinfo={tz}"
    if fold:
        args += f",fold={fold}"
    return PE(f"__import__('datetime').datetime({args})")


def date(y, mo=1, d=1):
    return PE(f"__import__('datetime').date({y},{mo},{d})")


def td(**kw):
    a = ",".join(f"{k}={v!r}" for k, v in kw.items())
    return PE(f"__import__('datetime').timedelta({a})")


TZ_SRC = [
    f"{mod('tz')}.tzutc()",
    f"{mod('tz')}.UTC",
    f"{mod('tz')}.tzoffset(None,3600)",
    f"{mod('tz')}.tzoffset('X',-18000)",
    f"{mod('tz')}.tzoffset('Y',19800.5)",
    f"{mod('tz')}.gettz('America/New_York')",
    f"{mod('tz')}.gettz('Europe/London')",
    f"{mod('tz')}.gettz('Australia/Sydney')",
    f"{mod('tz')}.gettz('Asia/Kolkata')",
    f"{mod('tz')}.gettz('Europe/Dublin')",
    f"{mod('tz')}.gettz('UTC')",
    f"{mod('tz')}.tzstr('EST5EDT')",
    f"{mod('tz')}.tzstr('CET-1CEST,M3.5.0,M10.5.0/3')",
    f"{mod('tz')}.tzlocal()",
    f"{mod('tz')}.tzrange('EST',-18000,'EDT')",
    f"__import__('datetime').timezone.utc",
    f"__import__('datetime').timezone(__import__('datetime').timedelta(hours=-3))",
]
tzexpr = st.sampled_from(TZ_SRC).map(PE)
opt_tz = st.one_of(st.none(), tzexpr)


@st.composite
def dts(draw, naive_only=False, ymin=1, ymax=9999):
    y = draw(st.one_of(st.integers(ymin, ymax), st.integers(max(ymin, 1990), min(ymax, 2040))))
    mo = draw(st.integers(1, 12))
    d = draw(st.integers(1, 31))
    import calendar
    if y >= 1:
        d = min(d, calendar.monthrange(y, mo)[1])
    h = draw(st.integers(0, 23)); mi = draw(st.integers(0, 59)); s = draw(st.integers(0, 59))
    us = draw(st.one_of(st.just(0), st.integers(0, 999999)))
    tz = None if naive_only else draw(st.one_of(st.none(), st.sampled_from(TZ_SRC)))
    return dt(y, mo, d, h, mi, s, us, tz, draw(st.integers(0, 1)))


# transition-heavy datetimes (DST edges in 2020-ish)
@st.composite
def edge_dts(draw):
    y = draw(st.sampled_from([1970, 1999, 2007, 2019, 2020, 2021, 2037, 2038, 2100]))
    mo = draw(st.sampled_from([1, 3, 4, 10, 11]))
    d = draw(st.integers(1, 31)) if mo in (1, 3, 10) else draw(st.integers(1, 30))
    h = draw(st.integers(0, 4)); mi = draw(st.sampled_from([0, 30, 59]))
    tz = draw(st.sampled_from(TZ_SRC))
    return dt(y, mo, d, h, mi, 0, 0, tz, draw(st.integers(0, 1)))


junk = st.one_of(st.none(), st.integers(-5, 5), st.floats(allow_nan=True), st.booleans(), text(max_size=6),
                 st.binary(max_size=3), st.just([]), st.just(()), st.just({}))


@st.composite
def mutate(draw, s, alphabet="0123456789:-+TZ. /,WwabcAPMx\x00٣"):
    for _ in range(draw(st.integers(0, 2))):
        if not s:
            s = draw(st.text(alphabet=alphabet, max_size=3)); continue
        i = draw(st.integers(0, len(s) - 1))
        op = draw(st.sampled_from(["del", "rep", "ins", "dup"]))
        c = draw(st.sampled_from(alphabet))
        if op == "del": s = s[:i] + s[i + 1:]
        elif op == "rep": s = s[:i] + c + s[i + 1:]
        elif op == "ins": s = s[:i] + c + s[i:]
        else: s = s[:i] + s[i] + s[i:]
    return s


def maybe_mutate(strategy):
    return strategy.flatmap(lambda s: st.one_of(st.just(s), st.just(s), mutate(s)))


MONTHS = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December",
          "Jan", "Feb", "Mar", "Apr", "Jun", "Jul", "Aug", "Sep", "Sept", "Oct", "Nov", "Dec", "jan", "DECEMBER"]
WDAYS = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun", "mon", "SUNDAY"]
