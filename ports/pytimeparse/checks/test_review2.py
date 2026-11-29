from hypothesis import given, example, settings, strategies as st
from portwright.compare import same
from portwright.compare.strategies import text

WS = ["", " ", "\t", "\n", "\x0b", "\x0c", "\r", "\x1c", "\x1f", "\x85", "\xa0", " ", " ", " ", "　", "​", "﻿"]
TOK = ["1", "12", ":", ".", "-", "+", "s", "m", "h", "w", "d", "min", ",", "/", "30", "٣", "ſ", "ı", "5.5", "\ud800", "x"]

@settings(max_examples=1500, deadline=None)
@given(st.lists(st.tuples(st.sampled_from(WS), st.integers(0, 4), st.sampled_from(TOK)), max_size=10),
       st.sampled_from(WS), st.integers(0, 600), st.sampled_from(["seconds", "minutes", None]))
@example([(" ", 1, "1"), (" ", 3, "m"), ("\xa0", 2, "30"), ("\x85", 1, "s")], " ", 5, "seconds")
def test_ws_token_mix(parts, tail, n, g):
    s = "".join(w * (k * n if k == 3 else k) + t for w, k, t in parts) + tail * n
    same("parse", s, g)
    same("parse", tail * n + s, g)

@settings(max_examples=500, deadline=None)
@given(st.lists(st.sampled_from(WS[1:]), min_size=1, max_size=3), st.integers(1, 1200),
       st.sampled_from(["1{a}w{a}2{a}d{a}3{a}h{a}4{a}m{a}5{a}s", "1{a}:{a}30", "-{a}1:30:00{a}", "1{a},{a}2{a}m{a}", "{a}", "1{a}.{a}5 s"]))
def test_run_mixed(ws, n, tpl):
    a = "".join(w * n for w in ws)
    s = tpl.format(a=a)
    same("parse", s)
    same("parse", s, "minutes")
    same("parse", tpl.format(a=ws[0]))

@settings(max_examples=800, deadline=None)
@given(st.integers(1, 30), st.integers(0, 30), st.sampled_from(["w", "d", "h", "m", "s"]), st.sampled_from(["", " 1 s", " 0.5 s", " 9.5 s"]),
       st.sampled_from(["", "-"]))
def test_carry_tie(a, b, u, t, sg):
    # 28/29 digit boundary, all-nine carry and half-even ties
    for body in ("9" * a + "." + "9" * b, "9" * a + "." + "5", "1" * a + "." + "5" + "0" * b, "0" * a + "." + "5" * (b + 1),
                 "9" * 27 + "." + "5" + "0" * b, "9" * 28 + "." + "5", "9" * 28 + ".4" + "9" * b):
        same("parse", sg + body + " " + u + " 1 w" + t)
        same("parse", sg + "1 w " + body + " " + u + t if u != "w" else sg + body + " w" + t)

@given(st.one_of(st.none(), st.integers(), st.floats(), st.booleans(), st.lists(st.text(), max_size=2), st.tuples(), st.dictionaries(st.text(), st.integers(), max_size=1), st.binary(max_size=4)),
       st.sampled_from(["seconds", "minutes", None, 5]))
def test_types(s, g):
    same("parse", s, g)
    same("timeparse.timeparse", s, g)

@given(text(max_size=12), st.sampled_from(["seconds", "minutes", None]))
def test_alias(s, g):
    same("timeparse.timeparse", s, g)
    same("timeparse.timeparse", "1" + s + "s", g)
