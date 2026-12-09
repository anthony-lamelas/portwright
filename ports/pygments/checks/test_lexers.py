from hypothesis import given, settings, strategies as st
from common import *

LEXERS = {
    "python": "python", "python2": "python2", "pycon": "pycon", "pytb": "pytb", "py2tb": "py2tb", "bash": "bash",
    "console": "console", "c": "c", "css": "css", "json": "json", "jsonld": "jsonld", "diff": "diff", "html": "html",
    "js": "javascript", "markdown": "md", "sql": "sql", "text": "text", "yaml": "yaml", "output": "output",
}
NAMES = ["python", "py2", "pycon", "pytb", "py2tb", "bash", "zsh", "console", "c", "css", "json", "json-object", "jsonld", "diff", "udiff",
         "html", "js", "javascript", "md", "markdown", "sql", "text", "yaml", "yml", "output", "pyi", "starlark", "shell-session"]
OPTS = st.fixed_dictionaries({}, optional={
    "stripnl": st.booleans(), "stripall": st.booleans(), "ensurenl": st.booleans(),
    "tabsize": st.sampled_from([0, 1, 4, 8, -1]), "encoding": st.sampled_from(["utf-8", "latin1", "guess", "chardet"]),
})
OPTS_FULL = st.fixed_dictionaries({}, optional={
    "stripnl": st.booleans(), "stripall": st.booleans(), "ensurenl": st.booleans(), "tabsize": st.integers(-1, 9),
    "python3": st.booleans(), "handlecodeblocks": st.booleans(), "func_name_highlighting": st.booleans(),
    "disabled_modules": st.lists(st.sampled_from(["unicodedata", "builtins", "x"]), max_size=2),
    "ensurenl_": st.booleans(), "filters": st.just([]),
})


def lang_texts(name):
    key = [k for k, v in LEXERS.items() if v == name]
    return snippet([k for k in key if k in CORPUS] or None)


@given(st.sampled_from(sorted(NAMES)), OPTS, st.data())
def test_get_tokens(name, opts, data):
    lang = {"py2": "python2", "pyi": "python", "starlark": "python", "zsh": "bash", "udiff": "diff", "yml": "yaml", "javascript": "js",
            "json-object": "json", "shell-session": "console", "markdown": "md", "py2tb": "py2tb", "jsonld": "jsonld"}.get(name, name)
    if data.draw(st.integers(0, 4)) == 0:
        langs = None
    else:
        langs = [lang]
    code = data.draw(snippet(langs))
    lx = same("lexers.get_lexer_by_name", name, **opts)
    lx.call("get_tokens", code)
    if data.draw(st.booleans()):
        lx.call("get_tokens_unprocessed", code)


@given(st.sampled_from(sorted(NAMES)), st.data())
def test_get_tokens_arbitrary_text(name, data):
    code = data.draw(text(max_size=60))
    lx = same("lexers.get_lexer_by_name", name)
    lx.call("get_tokens", code)
