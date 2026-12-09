"""Generate source text for user RegexLexer subclasses (structured valid programs)."""
from hypothesis import strategies as st
from common import TOKEN_NAMES, text

_M = {"Token", "Text", "Whitespace", "Escape", "Error", "Other", "Keyword", "Name", "Literal", "String", "Number", "Punctuation", "Operator", "Comment", "Generic"}
TT = [n if n.split(".")[0] in _M else "Token." + n for n in TOKEN_NAMES if n not in ("Token",)]
tok_s = st.sampled_from(TT)

RX0 = [r"[a-z]+", r"\d+", r"\s+", r"\n", r'"[^"\n]*"', r"#.*$", r'"', r"'", r"\(", r"\)", r"[A-Z][a-z]*", r"\w+", r"[^\s\"'()]+",
       r"\bfoo\b", r"(?i)ab+", r"/\*.*?\*/", r".", r"^\s*#.*\n", r"(?<=a)b", r"[ \t]+", r"\\.", r"[+\-*/=<>]+", r"(?:ab)+", r"x(?=y)", r"\d+\.\d*", r"é+", r"\S",
       r"[^\n]+", r"(?s)\{.*?\}", r"\{", r"\}", r"\[", r"\]", r"<<", r">>", r"(?m)^$\n", r"\bend\b", r"\w+(?=\()", r"(?<![a-z])[A-Z]+"]
RX2 = [r"(\w+)(\s*=)", r"([a-z]+)(\d+)", r'(")([^"]*)', r"(a)(b)?", r"(\s*)(#.*)", r"(\d+)(\.\d+)?", r"((?:a|b)+)(c*)", r"(\()(\))"]
RX3 = [r"(\()(.*?)(\))", r"(a)(b)(c)?", r"(\w+)(\s+)(\w+)", r"(')([^']*)(')", r"(\[)([^\]]*)(\])"]
RX1 = [r"(\w+)", r"(\d+)\.", r"x(y*)", r"\((.*?)\)", r"(a|b)", r"(?P<n>[a-z]+)"]
RXBAD = [r"(", r"[", r"*a", r"(?P<a>x)(?P<a>y)", r"\\", r"(?<=a+)b", r"a{2,1}"]
WORDS = ["foo", "bar", "baz", "foobar", "if", "else", "in", "int", "interface", "é", "a.b", "a+b", "x"]

STATES = ["s1", "s2", "s3"]


def gstate():
    return st.sampled_from(["'#pop'", "'#push'", "'#pop:2'", "'#pop:3'", "'s1'", "'s2'", "'s3'", "('s1', 's2')", "('s1', '#pop')",
                            "('#push', 's2')", "combined('s1', 's2')", "combined('s2', 's3', 'inc')", "'root'", "('root', 's3')"])


def callbacks(ext):
    c = ", ctx" if ext else ""
    e = "    ctx.pos = match.end()\n" if ext else ""
    return (
        "def cb_upper(lexer, match%s):\n    yield match.start(), Name, match.group().upper()\n%s" % (c, e)
        + "def cb_split(lexer, match%s):\n    g = match.group()\n    yield match.start(), String, g[:1]\n    if g[1:]:\n        yield match.start() + 1, Number, g[1:]\n%s" % (c, e)
        + "def cb_two(lexer, match%s):\n    yield match.start(), Keyword, match.group()[:2]\n    yield match.start() + 2, Comment, match.group()[2:] or '-'\n%s" % (c, e)
        + "def cb_empty(lexer, match%s):\n%s    return iter(())\n" % (c, e)
    )


@st.composite
def action(draw, ngroups, ext, plain=False):
    kind = draw(st.integers(0, 12))
    t = "%s" % draw(tok_s)
    if plain:
        return t
    if kind <= 5:
        return t
    if kind == 6:
        return draw(st.sampled_from(["cb_upper", "cb_split", "cb_two", "cb_empty"]))
    if kind == 7 and ngroups:
        n = ngroups + draw(st.sampled_from([0, 0, 0, -1, 1]))
        parts = []
        for _ in range(max(n, 0)):
            parts.append(draw(st.sampled_from([t, "Name", "None", "String",                                                "using(Other)", "using(Other, stripall=True)", "using(Other, state='s1')", "using(Other, state=('root', 's2'))", "cb_upper", "bygroups(Name, Number)"] + (["using(OtherX)"] if not ext else []))))
        return "bygroups(%s)" % ", ".join(parts)
    if kind == 8:
        return "using(Other, state='s2')"
    if kind == 9:
        return "using(Other, stripall=True)"
    if kind == 10:
        return "using(Other)"
    return t


@st.composite
def rule(draw, ext, allow_default, allow_bad, plain=False):
    kind = draw(st.integers(0, 9))
    if kind == 0:
        return "include('inc')"
    if kind == 1 and allow_default:
        return "default(%s)" % draw(st.sampled_from(["'#pop'", "'#pop:2'"]))
    if kind == 2:
        ws = draw(st.lists(st.sampled_from(WORDS), min_size=1, max_size=5, unique=True))
        pre = draw(st.sampled_from(["", r"\b", "(?i)"]))
        suf = draw(st.sampled_from(["", r"\b", r"(?=\()"]))
        a = draw(action(0, ext, plain))
        ns = draw(st.one_of(st.none(), gstate()))
        return "(words(%r, prefix=%r, suffix=%r), %s%s)" % (tuple(ws), pre, suf, a, "" if ns is None else ", " + ns)
    ng = draw(st.sampled_from([0, 0, 1, 2, 2, 3]))
    rx = draw(st.sampled_from({0: RX0, 1: RX1, 2: RX2, 3: RX3}[ng]))
    if allow_bad and draw(st.integers(0, 15)) == 0:
        rx = draw(st.sampled_from(RXBAD))
    a = draw(action(ng, ext, plain))
    ns = draw(st.one_of(st.none(), st.none(), gstate()))
    return "(%r, %s%s)" % (rx, a, "" if ns is None else ", " + ns)


@st.composite
def lexer_source(draw, ext=False, sub=False, allow_bad=False, allow_inherit=True, name="L", base=None, plain=False):
    """Returns python source defining ``L`` (and Other/OtherX helpers)."""
    lines = [callbacks(ext)]
    base_cls = base or ("ExtendedRegexLexer" if ext else "RegexLexer")
    lines.append("class Other(RegexLexer):\n    tokens = {'root': [(r'[a-z]+', Keyword), (r'\\s+', Whitespace), (r'.', Operator)], 's1': [(r'\\d+', Number), (r'.', Punctuation)], 's2': [(r'[^\\n]+', Text)]}\n")
    lines.append("class OtherX(ExtendedRegexLexer):\n    tokens = {'root': [(r'[a-z]+', Keyword), (r'.', Operator)]}\n")
    flags = draw(st.sampled_from(["re.MULTILINE", "re.MULTILINE | re.IGNORECASE", "0", "re.DOTALL | re.MULTILINE", "re.VERBOSE", "re.MULTILINE | re.UNICODE"]))
    states = {}
    states["inc"] = draw(st.lists(rule(ext, False, False, plain), min_size=1, max_size=3).map(lambda l: [r for r in l if not r.startswith("include")] or ["(r'.', Text)"]))
    for s in ["root"] + STATES:
        rules = draw(st.lists(rule(ext, s != "root", allow_bad, plain), min_size=0 if s != "root" else 1, max_size=5))
        if allow_inherit and sub and draw(st.booleans()):
            rules.insert(draw(st.integers(0, len(rules))), "inherit")
        if draw(st.integers(0, 8)):
            states[s] = rules
    if "root" not in states:
        states["root"] = ["(r'.', Text)"]
    body = ",\n".join("        %r: [%s]" % (k, ", ".join(v)) for k, v in states.items())
    lines.append("class %s(%s):\n    flags = %s\n    tokens = {\n%s\n    }\n" % (name, base_cls, flags, body))
    return "\n".join(lines)


lex_text = st.one_of(
    st.text(alphabet="abc xyzABC123\n\"'()#=.+/*_-{}[]<>é\t\\", max_size=80),
    st.lists(st.sampled_from(["foo", "bar", "if", " ", "\n", "(", ")", "ab", "abc", "xyz", "123", "1.5", "# c", "\"s\"", "'q'", "/* c */", "= ", "{ }", "end",
                              "x(", "\n\n", "é", "a.b", "a+b", "in", "interface", "Foo", "AB", "(a)", "[b]", "x=1"]), max_size=25).map("".join),
    text(max_size=20),
)
