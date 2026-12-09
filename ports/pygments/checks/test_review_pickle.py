import pickle
from hypothesis import given, settings, strategies as st, example
from common import *
from fcommon import *

LEXERS = ["python", "text", "c", "bash", "console", "css", "json", "yaml", "html", "sql", "diff", "javascript", "markdown", "pycon", "raw"]
FILTERS = ["keywordcase", "codetagify", "whitespace", "highlight", "raiseonerror", "gobble", "tokenmerge", "symbols"]


def rt(obj_src, body):
    return code_safe("import pickle\n", f"(lambda o: {body})(pickle.loads(pickle.dumps({obj_src}, protocol=PROTO)))".replace("PROTO", "2"))


@settings(deadline=None, max_examples=40)
@given(st.sampled_from(LEXERS), st.sampled_from(["", "x = 1\n", "def f():\n  return 'a' # TODO\n", "$ ls\n"]), st.booleans(), st.integers(0, 4))
@example("python", "x = 1\n", True, 4)
def test_lexer_pickle(name, text, strip, proto):
    obj = f"__import__('pygments.lexers').lexers.get_lexer_by_name({name!r}, stripnl={strip})"
    same("util.html_escape", code_safe("import pickle\n",
         f"(lambda o: (type(o).__name__, o.stripnl, o.options, list(o.get_tokens({text!r}))))(pickle.loads(pickle.dumps({obj}, protocol={proto})))"))


@settings(deadline=None, max_examples=40)
@given(st.sampled_from(FILTERS), st.integers(0, 4), st.sampled_from(["a if b TODO\n", "  x\n\ty\n", ""]))
@example("keywordcase", 4, "if else\n")
def test_filter_pickle(name, proto, text):
    obj = f"__import__('pygments.filters').filters.get_filter_by_name({name!r})"
    body = (f"(lambda o: (type(o).__name__, o.options, "
            f"list(o.filter(__import__('pygments.lexers').lexers.get_lexer_by_name('python'), __import__('pygments.lexers').lexers.get_lexer_by_name('python').get_tokens_unprocessed({text!r})))))"
            f"(pickle.loads(pickle.dumps({obj}, protocol={proto})))")
    same("util.html_escape", code_safe("import pickle\n", body))


@settings(deadline=None, max_examples=20)
@given(st.integers(0, 4))
@example(4)
def test_user_lexer_filter_pickle(proto):
    src = ("class L(RegexLexer):\n    tokens = {'root': [(r'a', Name), (r'.|\\n', Text)]}\n"
           "@simplefilter\ndef f(self, lexer, stream, options):\n    for t, v in stream: yield t, v.upper()\n")
    same("util.html_escape", code_safe(src + "import pickle\n",
         f"(lambda a, b: (type(a).__name__, type(b).__name__))(pickle.loads(pickle.dumps(Lexer(), protocol={proto})), pickle.loads(pickle.dumps(Filter(x=1), protocol={proto})))"))
