// Docstrings copied from the original (`__doc__` is observable).

pub const INCLUDE: &str = r####"
    Indicates that a state should include rules from another state.
    "####;

pub const INHERIT_CLS: &str = r####"
    Indicates that a state should inherit from its superclass.
    "####;

pub const COMBINED: &str = r####"
    Indicates a state combined from multiple states.
    "####;

pub const PSEUDOMATCH: &str = r####"
    A pseudo match object constructed from a string.
    "####;

pub const BYGROUPS: &str = r####"
    Callback that yields multiple actions for each group in the match.
    "####;

pub const THIS_CLS: &str = r####"
    Special singleton used for indicating the caller class.
    Used by ``using``.
    "####;

pub const USING: &str = r####"
    Callback that processes the match with a different lexer.

    The keyword arguments are forwarded to the lexer, except `state` which
    is handled separately.

    `state` specifies the state that the new lexer will start in, and can
    be an enumerable such as ('root', 'inline', 'string') or a simple
    string which is assumed to be on top of the root state.

    Note: For that to work, `_other` must not be an `ExtendedRegexLexer`.
    "####;

pub const DEFAULT: &str = r####"
    Indicates a state or state action (e.g. #pop) to apply.
    For example default('#pop') is equivalent to ('', Token, '#pop')
    Note that state tuples may be used as well.

    .. versionadded:: 2.0
    "####;

pub const WORDS: &str = r####"
    Indicates a list of literal words that is transformed into an optimized
    regex that matches any of the words.

    .. versionadded:: 2.0
    "####;

pub const REGEXLEXERMETA: &str = r####"
    Metaclass for RegexLexer, creates the self._tokens attribute from
    self.tokens on the first instantiation.
    "####;

pub const REGEXLEXER: &str = r####"
    Base for simple stateful regular expression-based lexers.
    Simplifies the lexing process so that you need only
    provide a list of states and regular expressions.
    "####;

pub const LEXERCONTEXT: &str = r####"
    A helper object that holds lexer position data.
    "####;

pub const EXTENDEDREGEXLEXER: &str = r####"
    A RegexLexer that uses a context object to store its state.
    "####;

pub const DO_INSERTIONS: &str = r####"
    Helper for lexers which must combine the results of several
    sublexers.

    ``insertions`` is a list of ``(index, itokens)`` pairs.
    Each ``itokens`` iterable should be inserted at position
    ``index`` into the token stream given by the ``tokens``
    argument.

    The result is a combined token stream.

    TODO: clean up the code here.
    "####;

pub const PROFILINGMETA: &str = r####"Metaclass for ProfilingRegexLexer, collects regex timing info."####;

pub const PROFILING: &str = r####"Drop-in replacement for RegexLexer that does profiling of its regexes."####;

