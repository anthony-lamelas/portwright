import pytest
from portwright.compare import PythonExpression as P, same

DOCS = ["a = 1_0.5e+1_0", "a = 1e400", "a = -1e400", "a = -0.0", "a = 1_0e+1_0", "a = 1__0.5", "a = 1.5e", "a = 1e+_1",
        "a = -9223372036854775808", "a = 9223372036854775808", "a = 0x8000000000000000", "a = -0x1", "a = 0b_1",
        "a = 0o8", "a = 00", "a = +0", "a = -0", "a = 0x_f", "a = 0xffffffffffffffffffff",
        "a = 2000-02-29", "a = 1900-02-29", "a = 2024-02-29T24:00:00", "a = 07:32:60", "a = 1979-05-27T07:32:00+24:00",
        "a = 1979-05-27T07:32:00.9999999-23:59", "a = 0001-01-01T00:00:00+01:00", "a = 1979-05-27 07:32:00z"]

@pytest.mark.parametrize("d", DOCS)
@pytest.mark.parametrize("pf", [None, "float", "str", "lambda s: {}", "lambda s: []",
                                "lambda s: type('D',(dict,),{})()", "lambda s: type('L',(list,),{})()", "lambda s: None"])
def test_review_docs(d, pf):
    if pf is None:
        same("loads", d)
    else:
        same("loads", d, parse_float=P(pf))

@pytest.mark.parametrize("n", [399, 400, 401])
def test_nest_styles(n):
    same("loads", "a=" + "[" * n + "]" * n)
    same("loads", "a=" + "{b=" * n + "1" + "}" * n)
    same("loads", "[" + ".".join(["a"] * n) + "]")
    same("loads", "a=" + "[" * n + "{b=1}" + "]" * n)

def test_many_package_tables():
    doc = "".join('[[package]]\nname="p%d"\nversion="1.%d"\n[package.deps]\nx=[%d]\n' % (i, i, i) for i in range(300))
    same("loads", doc)
    same("loads", doc + "[package]\n")
    same("loads", doc + "[[package.deps]]\n")
    same("loads", doc + "[package.deps]\n")
