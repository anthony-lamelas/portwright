from hypothesis import given, settings, strategies as st
from common import *
from lexgen import lexer_source, lex_text

OPTS = st.fixed_dictionaries({}, optional={
    "stripnl": st.booleans(), "stripall": st.booleans(), "ensurenl": st.booleans(), "tabsize": st.integers(-1, 8),
    "filters": st.sampled_from([[], ["whitespace"], ["keywordcase"], ["tokenmerge"]]),
})


def inst(src, opts=None, cls="L"):
    return code_pe(src, f"{cls}(**{(opts or {})!r})")


@settings(deadline=None)
@given(lexer_source(ext=False), lex_text, OPTS)
def test_regex_lexer(src, code, opts):
    lx = inst(src, opts)
    same("lexer.Lexer.get_tokens", lx, code)
    same("lexer.RegexLexer.get_tokens_unprocessed", lx, code)
    same("lexer.RegexLexer.get_tokens_unprocessed", lx, code, PE("('root', 's1')"))


@given(lexer_source(ext=True), lex_text, OPTS)
def test_extended_lexer(src, code, opts):
    lx = inst(src, opts)
    same("lexer.Lexer.get_tokens", lx, code)
    same("lexer.ExtendedRegexLexer.get_tokens_unprocessed", lx, code)


@given(lexer_source(ext=True), lex_text, st.integers(0, 6), st.sampled_from([["root"], ["root", "s1"], ["root", "s2", "s3"], None, ["bogus"]]),
       st.one_of(st.none(), st.integers(0, 30)))
def test_extended_context(src, code, pos, stack, end):
    lx = inst(src)
    ctx = same("lexer.LexerContext", code, pos, stack, end)
    ctx_pe = PE(f"__import__('pygments.lexer', fromlist=['_']).LexerContext({code!r}, {pos!r}, {stack!r}, {end!r})")
    same("lexer.ExtendedRegexLexer.get_tokens_unprocessed", lx, None, ctx_pe)
    same("lexer.ExtendedRegexLexer.get_tokens_unprocessed", lx, code, ctx_pe)


@given(lexer_source(ext=False, allow_bad=True), lex_text)
def test_regex_lexer_bad_rules(src, code):
    same("lexer.RegexLexer.get_tokens_unprocessed", inst(src), code)


@given(lexer_source(ext=False, name="A"), lexer_source(ext=False, name="L", base="A", sub=True), lex_text)
def test_inheritance(a, b, code):
    # B inherits A's states (possibly through `inherit`)
    both = a + "\n" + b
    lx = inst(both)
    same("lexer.RegexLexer.get_tokens_unprocessed", lx, code)
    same("lexer.RegexLexerMeta.get_tokendefs", PE(f"(lambda ns: (exec({PRELUDE + both!r}, ns), ns['L'])[1])({{'__builtins__': __builtins__}})"))


META = '''
class M(RegexLexerMeta):
    def _process_regex(cls, regex, rflags, state):
        if isinstance(regex, Future):
            regex = regex.get()
        return (regex, rflags)
'''


@given(lexer_source(ext=False, allow_bad=False, plain=True), st.sampled_from(["", "x", "root"]))
def test_process_tokendef(src, name):
    cls_src = src.replace("class L(RegexLexer)", "class L(RegexLexer, metaclass=M)")
    cls = code_pe(META + cls_src + "\nL._all_tokens = {}\nL._tmpname = 0\n", "L")
    same("lexer.RegexLexerMeta.process_tokendef", cls, name)
    same("lexer.RegexLexerMeta.process_tokendef", cls, name, code_pe("", "{'root': [(r'a', Name, '#push'), (r'b', Text, ('root','#pop'))], 'x': [default('#pop')]}"))


@given(st.sampled_from([
    "{'root': [(r'a', Name, 'nope')]}", "{'root': [(r'a', 5)]}", "{'root': [(r'a', Name, 5)]}", "{'root': [(r'a',)]}", "{'root': ['a']}",
    "{'root': [include('root')]}", "{'root': [(r'a', Name, ('nope',))]}", "{'#bad': [(r'a', Name)]}", "{'root': [(r'a', Name, '#pop:x')]}",
    "{'root': [(r'a', Name, combined('root', 'nope'))]}", "{'root': [(r'(', Name)]}", "{'root': [(r'a', Name, '#nonsense')]}",
    "{'root': [(r'a', Name, 'root'), (r'b', lambda l, m: iter(()))]}", "{'root': [(r'a', Name), include('x')], 'x': [(r'b', Name)]}",
    "{'root': [inherit, (r'a', Name)]}", "{'root': [(r'a', Name), inherit, inherit]}", "{'root': [(words(('a', 'b')), Name, '#pop:2')]}",
    "{'root': [(r'a', Name, combined('s', 's'))], 's': [(r'b', Name)]}", "{1: []}", "{'root': (r'a', Name)}",
    "{'root': [(r'a', Name, ('root', 'root', '#push', '#pop'))]}",
]))
def test_tokendef_errors(tokens):
    cls = code_pe(META + f"class L(RegexLexer, metaclass=M):\n    tokens = {tokens}\nL._all_tokens = {{}}\nL._tmpname = 0\n", "L")
    same("lexer.RegexLexerMeta.process_tokendef", cls, "", code_pe("", tokens))
    same("lexer.RegexLexerMeta.get_tokendefs", cls)
    same("lexer.RegexLexer.get_tokens_unprocessed", code_pe(f"class L(RegexLexer):\n    tokens = {tokens}\n", "L()"), "ab\nba")
    same("lexer.RegexLexer.get_tokens_unprocessed", code_pe(f"class L(RegexLexer):\n    tokens = {tokens}\n", "L()"), "ab\nba", ("root", "x"))


@given(st.sampled_from([
    "A.tokens = {'root': [(r'a', Name), inherit]}", "A.tokens = {'root': [inherit, (r'a', Name), inherit]}"]), st.booleans(), lex_text)
def test_inherit_chain(extra, three, code):
    src = (
        "class A(RegexLexer):\n    tokens = {'root': [(r'a+', Name), (r'b', Number, 's')], 's': [(r'c', String, '#pop'), (r'\\w', Text)]}\n"
        "class B(A):\n    tokens = {'root': [(r'x', Keyword), inherit], 's': [inherit, (r'd', Comment)], 'new': [(r'q', Text)]}\n"
        "class C(B):\n    tokens = {'root': [inherit, (r'y', Operator)], 's': [(r'e', Error), inherit]}\n"
        "class L(C if %r else B):\n    tokens = {'root': [(r'z', Name.Builtin), inherit]}\n" % three
    )
    lx = code_pe(src, "L()")
    same("lexer.RegexLexer.get_tokens_unprocessed", lx, code)
    same("lexer.RegexLexerMeta.get_tokendefs", code_pe(src, "L"))
    same("lexer.RegexLexerMeta.get_tokendefs", code_pe(src, "B"))


# --- handwritten lexers exercising `this`, bygroups of callables, using(...) with kwargs, combined, default, words

HAND = '''
def up(lexer, match, ctx=None):
    yield match.start(), Name, match.group().upper()
    if ctx:
        ctx.pos = match.end()
class Inner(RegexLexer):
    tokens = {'root': [(r'\\d+', Number), (r'\\w+', Name), (r'\\s+', Whitespace), (r'.', Punctuation)],
              'str': [(r'[^"]+', String), (r'"', String, '#pop')]}
class L(RegexLexer):
    flags = re.M
    tokens = {
        'root': [
            (r'(\\()([^()\\n]*)(\\))', bygroups(Punctuation, using(this), Punctuation)),
            (r'(\\[)([^\\]\\n]*)(\\])', bygroups(Punctuation, using(Inner), Punctuation)),
            (r'(\\{)([^}\\n]*)(\\})', bygroups(Punctuation, using(Inner, state='str'), Punctuation)),
            (r'(<)([^>\\n]*)(>)', bygroups(Punctuation, using(this, state='cm'), Punctuation)),
            (r'(a)(b)?(c)', bygroups(Name, up, None)),
            (r'(k)(v)', bygroups(Name, using(this, stripall=True))),
            (r'"', String, combined('q', 'esc')),
            (words(('let', 'lambda', 'lam', 'if'), suffix=r'\\b'), Keyword, 'k'),
            (r'#', Comment, ('c1', 'c2')),
            (r'\\w+', Name), (r'\\s+', Whitespace),
            (r'[^\\w\\s]', Operator),
        ],
        'cm': [(r'[a-z]+', Comment), (r'.', Text)],
        'k': [(r'\\s+', Whitespace), default('#pop')],
        'q': [(r'[^"\\\\]+', String), (r'"', String, '#pop')],
        'esc': [(r'\\\\.', String.Escape)],
        'c1': [(r'\\n', Whitespace, '#pop:2'), (r'.', Comment.Single)],
        'c2': [(r'!', Comment.Special, '#pop'), default('#push')] if False else [(r'!', Comment.Special, '#pop')],
    }
'''


@given(lex_text | st.lists(st.sampled_from(["(a b)", "(1 (2))", "[x 1]", "{ab\\\"}", "{a\"b", "<abc d>", "abc", "ac", "kv", "k v", "let ", "lambda x", "lam", "\"s\\\"t\"",
                                              "\"x", "# c\n", "# c!", "if(", "((", "))", "\n", " ", "\"a\\n"]), max_size=15).map("".join), OPTS)
def test_hand_lexer(code, opts):
    lx = code_pe(HAND, f"L(**{opts!r})")
    same("lexer.Lexer.get_tokens", lx, code)
    same("lexer.RegexLexer.get_tokens_unprocessed", lx, code)
    same("lexer.RegexLexer.get_tokens_unprocessed", lx, code, PE("['root', 'cm']"))
    same("lexer.Lexer.get_tokens", lx, code, True)
    same("lexer.Lexer.get_tokens", lx, code, unfiltered=True)


EXT = '''
def mark(lexer, match, ctx):
    yield match.start(), Name, match.group()
    ctx.stack.append('b')
    ctx.pos = match.end()
def jump(lexer, match, ctx):
    yield match.start(), Keyword, match.group()
    ctx.pos = match.end()
    ctx.stack[:] = ['root']
def bump(lexer, match, ctx):
    ctx.pos = match.end()
    ctx.end = min(ctx.end, ctx.pos + 3)
    return
    yield
class L(ExtendedRegexLexer):
    tokens = {
        'root': [(r'a+', mark), (r'(x)(y)', bygroups(Name, jump)), (r'(p)(q)', bygroups(Name, bump)), (r'[^\\s]', Text), (r'\\s+', Whitespace)],
        'b': [(r'b+', Number, '#pop'), (r'c', jump, 'root'), (r'\\s', Whitespace), (r'z', Text, '#pop:5'), (r'\\w', Punctuation)],
    }
'''


@given(st.lists(st.sampled_from(["a", "b", "c", "x", "y", "xy", "pq", "pqrstuv", " ", "\n", "z", "aab", "q", "ac"]), max_size=14).map("".join))
def test_hand_extended(code):
    lx = code_pe(EXT, "L()")
    same("lexer.ExtendedRegexLexer.get_tokens_unprocessed", lx, code)
    same("lexer.Lexer.get_tokens", lx, code)
