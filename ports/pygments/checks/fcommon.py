"""Helpers for formatter / filter / style / util checks."""
from hypothesis import strategies as st
from common import *

STYLE_NAMES = ['abap', 'algol', 'algol_nu', 'arduino', 'autumn', 'bw', 'borland', 'coffee', 'colorful', 'default', 'dracula', 'emacs',
               'friendly_grayscale', 'friendly', 'fruity', 'github-dark', 'gruvbox-dark', 'gruvbox-light', 'igor', 'inkpot', 'lightbulb',
               'lilypond', 'lovelace', 'manni', 'material', 'monokai', 'murphy', 'native', 'night-owl', 'nord-darker', 'nord', 'one-dark',
               'paraiso-dark', 'paraiso-light', 'pastie', 'perldoc', 'rainbow_dash', 'rrt', 'sas', 'solarized-dark', 'solarized-light',
               'staroffice', 'stata-dark', 'stata-light', 'tango', 'trac', 'vim', 'vs', 'xcode', 'zenburn']
style_name = st.sampled_from(STYLE_NAMES)

FRAGS = ["\n", " ", "\t", "\r\n", "a\nb\n", "\n\n", "  x  ", "<&>\"'", "line1\nline2", "\\", "é\n日本", "\x0c", " x", "\U0001f600",
         "TODO: x", "XXX", "def", "print", "\\<longrightarrow>", "\\<alpha>", "\\<^bsub>", "", "a" * 30, "\x00", "\ud800"]
tok_text = st.one_of(st.sampled_from(FRAGS), text(max_size=12))
FMT_TOKS = ["Token", "Text", "Whitespace", "Error", "Keyword", "Keyword.Type", "Name", "Name.Function", "Name.Class", "Name.Namespace",
            "Name.Builtin", "Name.Decorator", "Name.Foo", "String", "String.Doc", "String.Escape", "Number.Integer", "Comment",
            "Comment.Single", "Comment.Preproc", "Comment.Special", "Operator.Word", "Generic.Heading", "Generic.Deleted",
            "Generic.Inserted", "Generic.Prompt", "Generic.Subheading", "Generic.Error", "Name.Tag", "Name.Variable", "Name.Constant",
            "Name.Attribute", "Name.Exception", "Keyword.Constant", "Literal", "Other", "Punctuation", "Custom.Thing", "Generic.Strong"]


@st.composite
def token_items(draw, max_size=10):
    n = draw(st.integers(0, max_size))
    return [(draw(st.sampled_from(FMT_TOKS)), draw(tok_text)) for _ in range(n)]


@st.composite
def lexed(draw, max_len=250):
    lang = draw(st.sampled_from(["python", "c", "css", "json", "diff", "sql", "bash", "yaml", "html", "js", "md", "console"]))
    code = draw(snippet([lang], max_len=max_len))
    alias = {"js": "javascript", "md": "markdown"}.get(lang, lang)
    return PE(f"list(__import__('pygments.lexers', fromlist=['_']).get_lexer_by_name({alias!r}).get_tokens({code!r}))")


@st.composite
def token_stream(draw, as_iter=True):
    kind = draw(st.integers(0, 3))
    if kind == 0:
        return draw(lexed())
    items = draw(token_items())
    pe = tokens_pe(items)
    if as_iter and draw(st.integers(0, 3)) == 0:
        return PE(f"iter({pe_src(items)})")
    return pe


def pe_src(items):
    return f"(lambda T: [{', '.join(f'({tsrc(n)}, {t!r})' for n, t in items)}])({I('token')})"


def maybe(draw_strategy):
    return draw_strategy


def mixed_bool():
    return st.one_of(st.booleans(), st.booleans(), st.booleans(), st.sampled_from(["yes", "no", "True", "off", "1", "0", "ON", "maybe", "", 2, 0, None, 1.5, []]))


def small_int_opt():
    return st.one_of(st.integers(-5, 40), st.integers(-5, 40), st.sampled_from(["3", " 7 ", "x", "", None, 2.7, "٣", True, [], "1_0", -0]))


def text_opt():
    return st.one_of(st.sampled_from(["", "a", "my-class", "<b>", "x y", "p_", "é", b"bytes", b"\xff", None, 5]), text(max_size=6))


def src(v):
    """Python source for a value that may contain PythonExpressions."""
    if isinstance(v, PE):
        return v.source
    if isinstance(v, dict):
        return "{" + ", ".join(f"{src(k)}: {src(x)}" for k, x in v.items()) + "}"
    if isinstance(v, list):
        return "[" + ", ".join(src(x) for x in v) + "]"
    if isinstance(v, tuple):
        return "(" + "".join(src(x) + ", " for x in v) + ")"
    return repr(v)


def inst(path, *args, **opts):
    """PE that builds ``path(*args, **opts)`` on each side."""
    mod, cls = path.rsplit(".", 1)
    a = ", ".join([src(x) for x in args] + [f"**{src(opts)}"])
    return PE(f"{I(mod)}.{cls}({a})")


class Bound:
    """Like a Pair, but calls methods unbound (``same('mod.Class.method', instance, ...)``) so each manifest API is credited."""

    def __init__(self, path, args, opts):
        self.path, self.args, self.opts = path, args, opts
        self.pair = same(path, *args, **opts)

    def call(self, method, *a, **k):
        if self.pair is None:  # construction raised: a PE that raises would kill the worker
            return None
        return same(f"{self.path}.{method}", inst(self.path, *self.args, **self.opts), *a, **k)

    def get(self, attr):
        return None if self.pair is None else self.pair.get(attr)


def new(path, *a, **kw):
    return Bound(path, a, kw)


SAFE = "def safe(f):\n    try:\n        return f()\n    except BaseException as e:\n        return ('EXC', type(e).__name__, str(e))\n"


def code_safe(src, result):
    """Like code_pe, but exceptions while running ``src``/``result`` come back as a value: a PE that raises kills the worker."""
    return PE(f"(lambda ns: (ns.update(ns=ns), exec({SAFE!r}, ns), ns.update(SRC={PRELUDE + src!r}, RES={result!r}), "
              f"eval('safe(lambda: (exec(SRC, ns), eval(RES, ns))[1])', ns))[-1])({{'__builtins__': __builtins__}})")


def constructs(path, *a, **kw):
    """True if ``path(*a, **kw)`` returns on both sides (checked through the API, which may raise safely)."""
    return same(path, *a, **kw) is not None
