from hypothesis import given, settings, strategies as st
from fcommon import *

STYLE_CLASSES = """styles.abap.AbapStyle styles.algol.AlgolStyle styles.algol_nu.Algol_NuStyle styles.arduino.ArduinoStyle styles.autumn.AutumnStyle
styles.borland.BorlandStyle styles.bw.BlackWhiteStyle styles.coffee.CoffeeStyle styles.colorful.ColorfulStyle styles.default.DefaultStyle
styles.dracula.DraculaStyle styles.emacs.EmacsStyle styles.friendly.FriendlyStyle styles.friendly_grayscale.FriendlyGrayscaleStyle
styles.fruity.FruityStyle styles.gh_dark.GhDarkStyle styles.gruvbox.GruvboxDarkStyle styles.gruvbox.GruvboxLightStyle styles.igor.IgorStyle
styles.inkpot.InkPotStyle styles.lightbulb.LightbulbStyle styles.lilypond.LilyPondStyle styles.lovelace.LovelaceStyle styles.manni.ManniStyle
styles.material.MaterialStyle styles.monokai.MonokaiStyle styles.murphy.MurphyStyle styles.native.NativeStyle styles.night_owl.NightOwlStyle
styles.nord.NordDarkerStyle styles.nord.NordStyle styles.onedark.OneDarkStyle styles.paraiso_dark.ParaisoDarkStyle
styles.paraiso_light.ParaisoLightStyle styles.pastie.PastieStyle styles.perldoc.PerldocStyle styles.rainbow_dash.RainbowDashStyle
styles.rrt.RrtStyle styles.sas.SasStyle styles.solarized.SolarizedDarkStyle styles.solarized.SolarizedLightStyle styles.staroffice.StarofficeStyle
styles.stata_dark.StataDarkStyle styles.stata_light.StataLightStyle styles.tango.TangoStyle styles.trac.TracStyle styles.vim.VimStyle
styles.vs.VisualStudioStyle styles.xcode.XcodeStyle styles.zenburn.ZenburnStyle""".split()
ATTRS = ["background_color", "highlight_color", "line_number_color", "line_number_background_color", "line_number_special_color",
         "line_number_special_background_color", "styles", "name", "aliases", "web_style_gallery_exclude", "_styles"]


def cls_pe(path):
    mod, cls = path.rsplit(".", 1)
    return PE(f"{I(mod)}.{cls}")


@given(st.sampled_from(STYLE_CLASSES), st.sampled_from(ATTRS))
def test_style_class_instances(path, attr):
    p = same(path)
    p.get(attr)


@settings(deadline=None, max_examples=50)
@given(st.sampled_from(STYLE_CLASSES), st.lists(token_name, max_size=6))
def test_style_meta_methods(path, toks):
    c = cls_pe(path)
    same("style.StyleMeta.list_styles", c)
    for t in toks:
        same("style.StyleMeta.style_for_token", c, tok(t))
        same("style.StyleMeta.styles_token", c, tok(t))


@given(st.sampled_from(STYLE_CLASSES))
def test_style_iter_len(path):
    same("util.html_escape", code_pe("", f"(len({I(path.rsplit('.', 1)[0])}.{path.rsplit('.', 1)[1]}), sorted(map(repr, {I(path.rsplit('.', 1)[0])}.{path.rsplit('.', 1)[1]}._styles)))"))


# ---- caller Style subclasses

DEFS = ["bold", "nobold", "italic", "noitalic", "underline", "nounderline", "roman", "sans", "mono", "noinherit",
        "#abc", "#ABCDEF", "#123", "#ansired", "#ansigreen", "#ansidarkblue", "ansicyan", "ansibrightred", "ansiwhite", "#ansibrown", "#ansiturquoise",
        "bg:#abc", "bg:#102030", "bg:#ansiblue", "bg:#ansipurple", "bg:ansiyellow", "border:#f00", "border:#eeeeee", "bg:transparent", "transparent",
        "var(--c)", "calc(1+2)", "bg:var(--x)", "border:calc(2)", "", "bg:", "#12345", "#zzz", "bg:#zzz", "red", "#abcdefg", "border:red", "bg:#12", "ansifoo", "#", "bg:#"]
SAFE_DEFS = [d for d in DEFS if d not in ("#12345", "#zzz", "red", "#abcdefg", "border:red", "bg:#12", "ansifoo", "#", "bg:#", "bg:", "bg:#zzz")]
STY_TOKS = ["Token", "Text", "Whitespace", "Error", "Keyword", "Keyword.Constant", "Name", "Name.Function", "Name.Function.Magic", "Name.Class", "String",
            "String.Doc", "String.Escape", "Number", "Number.Integer", "Comment", "Comment.Preproc", "Comment.Special", "Operator", "Operator.Word",
            "Generic", "Generic.Heading", "Punctuation", "Other", "Name.Foo", "Name.Foo.Bar", "Foo", "Foo.Bar", "Literal", "Literal.String", "Name.Builtin.Pseudo"]


@st.composite
def style_defs(draw, valid=True):
    n = draw(st.integers(0, 7))
    items = {}
    for _ in range(n):
        t = draw(st.sampled_from(STY_TOKS))
        pool = SAFE_DEFS if valid or draw(st.integers(0, 10)) else DEFS
        d = " ".join(draw(st.lists(st.sampled_from(pool), min_size=0, max_size=3)))
        items[t] = d
    return items


@st.composite
def style_source(draw, name="S", base="Style", valid=True):
    items = draw(style_defs(valid))
    body = ", ".join(f"{t}: {d!r}" for t, d in items.items())
    lines = [f"class {name}({base}):"]
    if draw(st.booleans()):
        lines.append(f"    background_color = {draw(st.sampled_from(['#ffffff', '#000', None, '', 'transparent', '#eee'])) !r}")
    if draw(st.booleans()):
        lines.append(f"    highlight_color = {draw(st.sampled_from(['#ffffcc', '#f00', None])) !r}")
    if draw(st.booleans()):
        lines.append(f"    line_number_color = {draw(st.sampled_from(['inherit', '#888', '#000000'])) !r}")
    if draw(st.booleans()):
        lines.append(f"    line_number_special_color = {draw(st.sampled_from(['#000000', '#fff', 'inherit'])) !r}")
    if draw(st.booleans()):
        lines.append(f"    line_number_background_color = {draw(st.sampled_from(['transparent', '#ddd'])) !r}")
    if draw(st.booleans()):
        lines.append(f"    line_number_special_background_color = {draw(st.sampled_from(['#ffffc0', '#fee'])) !r}")
    if draw(st.booleans()):
        lines.append(f"    name = {draw(st.sampled_from(['mine', 'x y'])) !r}")
    if draw(st.integers(0, 6)):
        lines.append(f"    styles = {{{body}}}")
    if len(lines) == 1:
        lines.append("    pass")
    return "\n".join(lines) + "\n"


def sty_pe(src, expr="S"):
    return code_pe(src, expr)


@settings(deadline=None)
@given(style_source(), st.lists(st.sampled_from(STY_TOKS), max_size=5))
def test_user_style(src, toks):
    c = sty_pe(src)
    same("style.StyleMeta.list_styles", c)
    for t in toks:
        same("style.StyleMeta.style_for_token", c, tok(t) if "." in t or t in TOKEN_NAMES else sty_pe(src, t))
        same("style.StyleMeta.styles_token", c, tok(t))
    same("util.html_escape", sty_pe(src, "(len(S), S.background_color, S.styles, S._styles)"))


@given(style_source(valid=False), style_source(name="T", base="S", valid=False))
def test_user_style_invalid(a, b):
    # bad colours raise AssertionError while the class is built; the error comes back as a value
    same("util.html_escape", code_safe(a, "(len(S), S._styles)"))
    same("util.html_escape", code_safe(a + b, "(len(T), T._styles)"))


@settings(deadline=None)
@given(style_source(), style_source(name="T", base="S"), st.lists(st.sampled_from(STY_TOKS), max_size=3), st.sampled_from(["T", "S"]))
def test_user_style_inherit(a, b, toks, which):
    src = a + b
    c = sty_pe(src, which)
    same("style.StyleMeta.list_styles", c)
    for t in toks:
        if "." in t or t in TOKEN_NAMES:
            same("style.StyleMeta.style_for_token", c, tok(t))
            same("style.StyleMeta.styles_token", c, tok(t))


@given(st.sampled_from(["", "x", "S"]), st.dictionaries(st.sampled_from(["styles", "background_color", "name", "foo"]), st.sampled_from([PE("{}"), PE("{Token: 'bold'}"), PE("{Name: '#fff', Name.Foo: 'bg:#000'}"), PE("{Token: '#12'}"), "x", None]), max_size=3))
def test_stylemeta_direct(name, ns):
    nsrc = "{" + ", ".join(f"{k!r}: {src(v)}" for k, v in ns.items()) + "}"
    same("util.html_escape", code_safe("", f"(lambda C: (len(C), C._styles))(StyleMeta({name!r}, (Style,), {nsrc}))"))
    same("util.html_escape", code_safe("", f"(lambda C: (len(C), C._styles))(StyleMeta({name!r}, (), {nsrc}))"))


def test_style_base():
    same("style.Style")
    p = same("style.Style")
    for a in ATTRS:
        p.get(a)
    same("style.StyleMeta.list_styles", PE(f"{I('style')}.Style"))


@given(st.sampled_from(["N", "Q"]), st.sampled_from(["Style", "object"]), st.sampled_from(["{}", "{Name: 'bold #fff'}", "{Token: ''}", "{Text: '#z'}", "{Name: 'noinherit italic', Name.Foo: 'underline bg:#abc'}"]))
def test_stylemeta_call(name, base, ns):
    same("style.StyleMeta", name, code_pe("", f"({base},)"), code_pe("", f"{{'styles': {ns}}}"))


# ---- solarized make_style, get_style_by_name, get_all_styles

COLORS = st.fixed_dictionaries({k: st.sampled_from(["#112233", "#fff", "", "x", "#aabbcc"]) for k in ["base03", "base02", "base01", "base00", "base0", "base1", "base2", "base3", "yellow", "orange", "red", "magenta", "violet", "blue", "cyan", "green"]})


@given(st.one_of(COLORS, st.just({}), st.just({"base0": "#fff"})))
def test_make_style(colors):
    same("styles.solarized.make_style", colors)


@given(st.sampled_from(STYLE_NAMES + ["nonexistent", "", "Default", "default ", "no-such_style", "xyz", "ABAP", "github_dark", "one_dark"]))
def test_get_style_by_name(name):
    same("styles.get_style_by_name", name)


def test_get_all_styles():
    same("styles.get_all_styles")


# ---- tokens

TOK_EXPR = ["{a}.parent", "{a}.split()", "sorted({a}.subtypes, key=repr)", "len({a})", "list({a})", "{a}[:1]", "{a} in {b}", "{b} in {a}", "{a} == {b}",
            "{a} != {b}", "{a} < {b}", "{a} >= {b}", "{a} is {b}", "hash({a}) == hash({b})", "repr({a})", "str({a})", "__import__('copy').copy({a}) is {a}",
            "__import__('copy').deepcopy({a}) is {a}", "__import__('copy').deepcopy([{a}, {b}]) == [{a}, {b}]", "sorted([{a}, {b}, Token])", "{a}.{attr}",
            "{a}.{attr}.{attr2}", "{a}.{attr} is {a}.{attr}", "{a}.{attr}.parent is {a}", "{a}.{attr} in {a}", "{a} in {a}.{attr}", "isinstance({a}, tuple)",
            "type({a}).__name__", "{a}.subtypes is {a}.subtypes", "{a}.parent.subtypes >= {{{a}}}", "{a}.{attr}.split()", "tuple({a})", "{a}.__contains__({b})",
            "{a} in (Token, {b})", "bool({a})", "{a} + ()", "{a}[-1:]", "dict([({a}, 1)])[{b}] if {a} == {b} else 0", "{{{a}: 1}}.get({b})", "{a}.index({b}) if False else 0",
            "(lambda r: sorted(r, key=repr) if isinstance(r, (set, frozenset)) else r)({a}.{attr3})", "{a}.Token", "{a}.String", "Token.Token.{attr}", "{a}.{attr}.{attr2}.parent.parent is {a}"]
ATTR = st.sampled_from(["Foo", "Bar", "X", "Name", "Keyword", "String", "Z9", "Éclair", "A_b", "Ünï", "Σ", "ǅx", "Number", "Token", "Escape"])


@settings(deadline=None)
@given(token_name, token_name, st.sampled_from(TOK_EXPR), ATTR, ATTR, st.sampled_from(["lower", "_x", "parent", "subtypes", "split", "Zeta"]))
def test_token_behaviour(a, b, expr, attr, attr2, attr3):
    e = expr.format(a=a, b=b, attr=attr, attr2=attr2, attr3=attr3)
    same("util.html_escape", code_safe("", f"({e})"))


@given(token_name, token_name)
def test_is_token_subtype(a, b):
    same("token.is_token_subtype", tok(a), tok(b))
    same("token.is_token_subtype", tok(b), tok(a))


@given(token_name, st.one_of(st.sampled_from([PE("5"), PE("None"), PE("'Name'"), PE("(1, 2)"), PE("('Name',)"), code_pe("", "Token.Name + ('Foo',)")]), token_name.map(tok)))
def test_is_token_subtype_odd(a, b):
    same("token.is_token_subtype", tok(a), b)
    same("token.is_token_subtype", b, tok(a))


DOTTED = st.lists(st.sampled_from(["Token", "Text", "Name", "Keyword", "String", "Number", "Comment", "Generic", "Literal", "Operator", "Punctuation", "Error", "Other",
                                   "Foo", "Bar", "Doc", "Double", "Single", "Function", "Class", "Whitespace", "Escape", "Z", "Éa", "Ǆ", "Integer", "Preproc"]), max_size=5).map(".".join)


@given(st.one_of(DOTTED, st.sampled_from(["", "Token", "String.Double", "Token.Literal.Number", "Token.Token.Token", "Name.Foo", "String.Name", "Number.String"]),
                 st.sampled_from(["foo", "Name.foo", "name", "Name..Foo", ".Name", "Name.", " Name", "Name.Foo ", "a.b", ".", "..", "Name.1", "1"])))
def test_string_to_tokentype(s):
    same("token.string_to_tokentype", s)


@given(token_name, st.sampled_from([PE("5"), PE("None"), PE("0"), PE("b'Name'"), PE("['Name']"), PE("()"), PE("('Name',)"), PE("1.5"), PE("False"), PE("True"), PE("[]")]))
def test_string_to_tokentype_obj(t, o):
    same("token.string_to_tokentype", tok(t))
    same("token.string_to_tokentype", o)


def test_every_style_once():
    for path in STYLE_CLASSES:
        p = same(path)
        p.get("background_color")
        c = cls_pe(path)
        same("style.StyleMeta.list_styles", c)
        same("style.StyleMeta.style_for_token", c, tok("Token"))
        same("style.StyleMeta.style_for_token", c, tok("Name.Foo"))
        same("style.StyleMeta.styles_token", c, tok("Comment"))
    for n in STYLE_NAMES:
        same("styles.get_style_by_name", n)
