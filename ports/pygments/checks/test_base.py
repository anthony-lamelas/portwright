"""Bases RegexLexer / ExtendedRegexLexer / ProfilingRegexLexer can't be built without `tokens`, so give them some for the call."""
from hypothesis import given, settings, strategies as st
from common import *
from lexgen import lex_text

L = "__import__('pygments.lexer', fromlist=['_'])"
T = "__import__('pygments.token', fromlist=['_'])"
TOKS = ("{'root': [(r'[a-z]+', T.Name, 's'), (r'\\s+', T.Whitespace), (r'\"[^\"]*\"?', T.String), (r'#.*', T.Comment), (r'.', T.Punctuation)], "
        "'s': [(r'\\d+', T.Number), (r'[A-Z]', T.Keyword), (r'\\n', T.Whitespace, '#pop'), m.default('#pop')]}")
TICK = "(lambda c: __import__('types').SimpleNamespace(time=lambda: c.append(c[-1] + 0.001) or c[-1]))([0.0])"


def setup_pe(cls):
    return PE(f"(lambda m, T: (setattr(m.{cls}, 'tokens', {TOKS}), setattr(m, 'time', {TICK}), True)[-1])({L}, {T})")


_TD = (
    "for c in (m.RegexLexer, m.ExtendedRegexLexer, m.ProfilingRegexLexer):\n"
    "    for n in ('_tokens', '_all_tokens', '_tmpname'):\n"
    "        if n in c.__dict__: delattr(c, n)\n"
    "    if c is not m.RegexLexer and 'tokens' in c.__dict__: delattr(c, 'tokens')\n"
    "m.RegexLexer.tokens = {}\n"
    "m.ProfilingRegexLexer._prof_data = []\n"
    "import time\nm.time = time\n")
TEARDOWN = PE(f"(lambda m: (exec({_TD!r}, {{'m': m}}), True)[-1])({L})")

OPT = st.fixed_dictionaries({}, optional={"stripnl": st.booleans(), "stripall": st.booleans(), "ensurenl": st.booleans(), "tabsize": st.integers(0, 4),
                                          "filters": st.sampled_from([[], ["whitespace"], ["tokenmerge"]])})
CODE = st.one_of(lex_text, st.lists(st.sampled_from(["abc", " ", "\n", "A1", "12", "\"q", "\"s\"", "# c", "x\ny", "é"]), max_size=12).map("".join))


@settings(deadline=None, max_examples=60)
@given(st.sampled_from(["RegexLexer", "ExtendedRegexLexer", "ProfilingRegexLexer"]), CODE, OPT, st.booleans())
def test_base_lexers(cls, code, opts, unf):
    try:
        p = same(f"lexer.{cls}", _pw_setup=setup_pe(cls), **opts)
        if p is not None:
            p.call("get_tokens", code)
            p.call("get_tokens", code, unfiltered=unf)
            p.call("get_tokens_unprocessed", code)
            p.call("get_tokens_unprocessed", code, PE("['root', 's']"))
            p.call("get_tokens_unprocessed", code, PE("['nope']"))
            p.call("analyse_text", code)
            p.call("add_filter", "whitespace")
            p.call("get_tokens", code)
            p.call("__repr__")
    finally:
        same("util.html_escape", TEARDOWN)
