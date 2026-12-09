import itertools
import pytest
from portwright.compare import same

HEX = ["", "0", "41", "0041", "004", "00e9", "D800", "dfff", "10FFFF", "110000", "FFFFFFFF",
       "0000", "zzzz", "00G1", "0041x", "1F600", "0000000", "0000004", "000000411", "FFFF", "fffe"]


@pytest.mark.parametrize("esc", ["u", "U"])
@pytest.mark.parametrize("h", HEX)
@pytest.mark.parametrize("tail", ['"', '"\nx=1', '" # c', '', 'abc"'])
@pytest.mark.parametrize("pre", ["", "ab", "é\n"])
def test_hex_escapes(esc, h, tail, pre):
    same("loads", pre + 'k = "a\\' + esc + h + tail)
    same("loads", pre + 'k = """a\\' + esc + h + tail.replace('"', '"""'))


@pytest.mark.parametrize("esc,n", [("u", 4), ("U", 8)])
def test_hex_valid_and_short(esc, n):
    for k in range(0, n + 3):
        for ch in "0aF":
            same("loads", 'k = "\\' + esc + ch * k + '"')
            same("loads", 'k = "\\' + esc + "0" * k + "41" + '"')
    same("loads", 'k = "\\u0041\\U00000042\\u00e9"')
    same("loads", 'k = "\\u')
    same("loads", 'k = "\\U0001')


ITEMS = ["a=1", "a.b=1", "a={}", "a={b=1}", "a=[]", "a=[1]", "a=[{b=1}]", "b=2", "a.b.c=1",
         "a.b=2", "b.c=3", 'a="x"', "a=1,", "a={x=1}", "a.x=1"]
SEPS = [",", ", ", " , ", ",\n", ",,", "", " ", " # c\n,", ",#c\n"]
ENDS = ["}", " }", ",}", ", }", ",\n}", "", "]", "\n}", " #c\n}"]


@pytest.mark.parametrize("a,b", list(itertools.product(ITEMS, repeat=2)))
@pytest.mark.parametrize("sep", [",", ",\n", ", # c\n"])
def test_inline_pairs(a, b, sep):
    same("loads", "t = {" + a + sep + b + "}")
    same("loads", "t = {" + a + sep + b + ",}")


@pytest.mark.parametrize("a,b,c", list(itertools.product(ITEMS, repeat=3)))
def test_inline_triples(a, b, c):
    same("loads", "t = {" + a + "," + b + "," + c + "}")


@pytest.mark.parametrize("a", ITEMS)
@pytest.mark.parametrize("sep", SEPS)
@pytest.mark.parametrize("end", ENDS)
def test_inline_seps(a, sep, end):
    same("loads", "t = {" + a + sep + "b=2" + end)
    same("loads", "t = {" + a + end)
    same("loads", "t = {" + sep + end)
    same("loads", "x=1\n\nt = {\n" + a + sep + "c=3" + end + "\ny=2")


@pytest.mark.parametrize("pre", ["", "\n", "é\n", "x=1\n"])
@pytest.mark.parametrize("body", ["a={b=1}, a.c=2", "a={b=1}, a.b=2", "a=[{b=1}], a.c=1", "a=[1], a[0]=1",
                                   "a.b={c=1}, a.b.d=2", "a={b={c=1}}, a.b.c=2", "a=1, a.b=2",
                                   "a={b=1}, a={c=1}", "a.b=1, a.b.c=2", "a={}, a.b=1", "a=[], a.b=1",
                                   "a.b={}, a.c=1, a.b.d=2", "a = {b = 1} , c = [ {d=1} ] , c.e = 2"])
def test_inline_frozen(pre, body):
    same("loads", pre + "t = {" + body + "}")
    same("loads", pre + "t = {" + body + ",}")
    same("loads", pre + "t = {\n" + body.replace(", ", ",\n") + "\n}")
