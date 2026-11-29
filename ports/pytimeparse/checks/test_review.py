from hypothesis import given, example, settings, strategies as st
from portwright.compare import same
from portwright.compare.strategies import text

EX = ["١٢ s", "1 mın", "1 MİN", "1 ſ", "١٢:٣٤", "1٣ m", "٣.٥ h", "1 h ١٢ m ٣ s", "1 s", "1\x85m", "1 s",
      "1" + "0" * 308 + "s", "1" + "0" * 308 + ".5s", "9" * 400 + ".5w", "1" + "0" * 400 + ".5s 1 w",
      "9" * 27 + ".5 h", "9" * 28 + ".5 h", "9" * 28 + ".5 w 1 s", "1" * 27 + "5.5 m", "99999999999999999999999999.5 m",
      "1" * 4300 + " s", "1" * 4301 + " s", "1" * 4300 + ".5 s", "1" * 4301 + ".5 s", "1" * 4300 + ".5 m", "1" * 4301 + ".5 m",
      "1." + "1" * 4300 + " m", "1" * 4300 + ".5 m 1.5 s", "1.5 w 2.5 d 3.5 h 4.5 m 5.5 s", "1e308 s", "٩" * 4300 + " s", "٩" * 4301 + " s"]

@given(st.sampled_from(EX), st.sampled_from(["", "-", "+", " - "]), st.sampled_from(["seconds", "minutes", None]))
def test_examples(s, sg, g):
    same("parse", sg + s, g)
    same("parse", sg + s)

@given(st.sampled_from([" ", "\t", " ", "\n", "\x85"]), st.integers(0, 3000), st.sampled_from(["1{w}m{w}30{w}s", "{w}1{w}:{w}", "1{w}h{w},{w}2{w}m", "{w}-{w}1{w}s{w}", "1{w}:30", "1:30{w}"]))
def test_whitespace_runs(w, n, tpl):
    s = tpl.format(w=w * n)
    same("parse", s)
    same("parse", s, "minutes")
    same("parse", s.replace(w * n, w))

@settings(max_examples=150, deadline=None)
@given(st.integers(1, 20000), st.integers(0, 20000), st.sampled_from(["1", "9", "5", "٧"]), st.sampled_from([" h", " s", " m", "w 1s", "d 2m"]))
def test_long_numeric(a, b, d, u):
    same("parse", d * a + "." + "3" * b + u)
    same("parse", "1 w " + d * a + "." + "5" * b + u)

@settings(max_examples=300, deadline=None)
@given(st.text("0123456789٣٤", min_size=1, max_size=40), st.text("0123456789٣٤", max_size=40), st.sampled_from(["w", "d", "h", "m", "s"]), st.sampled_from(["", " 7 s", " 0.5 s"]))
def test_mixed_digits(i, f, u, t):
    s = i + ("." + f if f else "") + " " + u + t
    same("parse", s)
    same("parse", s, "minutes")

@given(text(max_size=20), st.sampled_from(["s", "m", "h", "w", "d"]))
def test_text_unit(t, u):
    same("parse", "1" + t + u)
    same("parse", t + " 1 " + u + t)


from portwright.compare import PythonExpression

RAISING = PythonExpression("type('R',(),{'__eq__':lambda s,o:(_ for _ in ()).throw(RuntimeError('eq'))})()")
TRUTHY = PythonExpression("type('T',(),{'__eq__':lambda s,o:True})()")


@given(st.sampled_from(["", "abc", "1 s", "1:30", "1:30:00", "1 m", "x", "1 mın", "١٢:٣٤"]),
       st.sampled_from([RAISING, TRUTHY]))
@example("abc", RAISING)
@example("", RAISING)
@example("1:30", RAISING)
def test_granularity_object(s, g):
    same("parse", s, g)


@given(st.one_of(st.none(), st.integers(), st.floats(), st.binary(max_size=6), st.lists(st.integers(), max_size=2),
                 st.just(b"1 s"), st.just(bytearray(b"1 s"))),
       st.sampled_from(["seconds", "minutes", None]))
@example(None, "seconds")
@example(b"1 s", "seconds")
def test_non_str(s, g):
    same("parse", s, g)


@given(st.sampled_from(["1:30", "1:30:00", "0:05", "1:30.5", "-1:30", "١:٣٠", "1 : 30", "1:30 s", "1.5:30"]),
       st.sampled_from(["minutes", "seconds", None]))
@example("1:30", "minutes")
def test_minutes_clock(s, g):
    same("parse", s, g)
    same("parse", " " * 5 + s + "\t" * 3, g)


@given(st.sampled_from([" ", " ", "　", "​", " ", "\x1c"]), st.integers(0, 5), st.integers(0, 5))
def test_unicode_ws_only(w, a, b):
    same("parse", w * a)
    same("parse", w * a + "-" + w * b)
    same("parse", w * a + "1" + w * b + "s")
