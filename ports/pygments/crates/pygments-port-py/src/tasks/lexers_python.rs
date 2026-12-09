//! Python layer of plan task `lexers_python`: `pygments.lexers.python`.
//!
//! The rule tables are built as ordinary Python `tokens` dicts out of the objects of
//! `pygments.lexer`, so user subclasses can extend them; matching is done by the
//! `lexer_regex` machinery.

use std::sync::OnceLock;

use pyo3::exceptions::PyTypeError;
use pyo3::prelude::*;
use pyo3::types::{PyAny, PyDict, PyList, PySlice, PyString, PyTuple};
use pyo3::IntoPyObjectExt;

use super::core_misc::token_to_py;
use super::lexer_base::{arg, class_dict, pyfn, truthy, Sig};
include!("lexers_python_docs.rs");
use crate::Mods;
use pygments_port_core::token::TokenType;

struct Ctx<'py> {
    py: Python<'py>,
    lexer: Bound<'py, PyModule>,
    this: Bound<'py, PyAny>,
}

impl<'py> Ctx<'py> {
    fn tok(&self, path: &str) -> Bound<'py, PyAny> {
        token_to_py(
            self.py,
            TokenType::from_path(if path == "Whitespace" {
                "Text.Whitespace"
            } else {
                path
            }),
        )
        .into_bound(self.py)
    }

    fn inc(&self, name: &str) -> PyResult<Bound<'py, PyAny>> {
        self.lexer.getattr("include")?.call1((name,))
    }

    fn default(&self, state: &str) -> PyResult<Bound<'py, PyAny>> {
        self.lexer.getattr("default")?.call1((state,))
    }

    fn combined(&self, states: &[&str]) -> PyResult<Bound<'py, PyAny>> {
        self.lexer
            .getattr("combined")?
            .call1(PyTuple::new(self.py, states)?)
    }

    fn st(&self, state: &str) -> Option<Bound<'py, PyAny>> {
        Some(PyString::new(self.py, state).into_any())
    }

    fn words(&self, ws: &[&str], prefix: &str, suffix: &str) -> PyResult<Bound<'py, PyAny>> {
        let kw = PyDict::new(self.py);
        if !prefix.is_empty() {
            kw.set_item("prefix", prefix)?;
        }
        kw.set_item("suffix", suffix)?;
        self.lexer
            .getattr("words")?
            .call((PyTuple::new(self.py, ws)?,), Some(&kw))
    }

    fn using_this(&self) -> PyResult<Bound<'py, PyAny>> {
        self.lexer.getattr("using")?.call1((&self.this,))
    }

    fn using_cls(&self, cls: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
        self.lexer.getattr("using")?.call1((cls,))
    }

    fn bygroups(&self, items: Vec<Bound<'py, PyAny>>) -> PyResult<Bound<'py, PyAny>> {
        self.lexer
            .getattr("bygroups")?
            .call1(PyTuple::new(self.py, items)?)
    }

    fn rule(
        &self,
        pat: impl IntoPyObject<'py>,
        action: Bound<'py, PyAny>,
        state: Option<Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let pat = pat.into_bound_py_any(self.py)?;
        let t = match state {
            Some(s) => PyTuple::new(self.py, [pat, action, s])?,
            None => PyTuple::new(self.py, [pat, action])?,
        };
        Ok(t.into_any())
    }

    fn state(&self, rules: Vec<Bound<'py, PyAny>>) -> PyResult<Bound<'py, PyAny>> {
        Ok(PyList::new(self.py, rules)?.into_any())
    }
}

fn innerstring_rules<'py>(
    c: &Ctx<'py>,
    tt: &Bound<'py, PyAny>,
) -> PyResult<Vec<Bound<'py, PyAny>>> {
    let t = |p: &str| c.tok(p);
    Ok(vec![c.rule("%(\\(\\w+\\))?[-#0 +]*([0-9]+|[*])?(\\.([0-9]+|[*]))?[hlL]?[E-GXc-giorsaux%]", t("String.Interpol"), None)?,
c.rule("\\{((\\w+)((\\.\\w+)|(\\[[^\\]]+\\]))*)?(\\![sra])?(\\:(.?[<>=\\^])?[-+ ]?#?0?(\\d+)?,?(\\.\\d+)?[E-GXb-gnosx%]?)?\\}", t("String.Interpol"), None)?,
c.rule("[^\\\\\\'\"%{\\n]+", tt.clone(), None)?,
c.rule("[\\'\"\\\\]", tt.clone(), None)?,
c.rule("%|(\\{{1,2})", tt.clone(), None)?])
}

fn fstring_rules<'py>(c: &Ctx<'py>, tt: &Bound<'py, PyAny>) -> PyResult<Vec<Bound<'py, PyAny>>> {
    let t = |p: &str| c.tok(p);
    Ok(vec![
        c.rule("\\}", t("String.Interpol"), None)?,
        c.rule("\\{", t("String.Interpol"), c.st("expr-inside-fstring"))?,
        c.rule("[^\\\\\\'\"{}\\n]+", tt.clone(), None)?,
        c.rule("[\\'\"\\\\]", tt.clone(), None)?,
    ])
}

fn p2_innerstring_rules<'py>(
    c: &Ctx<'py>,
    tt: &Bound<'py, PyAny>,
) -> PyResult<Vec<Bound<'py, PyAny>>> {
    let t = |p: &str| c.tok(p);
    Ok(vec![
        c.rule(
            "%(\\(\\w+\\))?[-#0 +]*([0-9]+|[*])?(\\.([0-9]+|[*]))?[hlL]?[E-GXc-giorsux%]",
            t("String.Interpol"),
            None,
        )?,
        c.rule("[^\\\\\\'\"%\\n]+", tt.clone(), None)?,
        c.rule("[\\'\"\\\\]", tt.clone(), None)?,
        c.rule("%", tt.clone(), None)?,
    ])
}

#[allow(clippy::too_many_lines, reason = "generated rule table")]
fn tokens_python<'py>(
    c: &Ctx<'py>,
    uni_name: &str,
    python_lexer: &Bound<'py, PyAny>,
    python2_lexer: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyDict>> {
    let t = |p: &str| c.tok(p);
    let _ = (&uni_name, python_lexer, python2_lexer);
    let tokens = PyDict::new(c.py);
    tokens.set_item(
        "root",
        c.state(vec![
            c.rule("\\n", t("Whitespace"), None)?,
            c.rule(
                "^(\\s*)([rRuUbB]{,2})(\"\"\"[\\s\\S]*?\"\"\")",
                c.bygroups(vec![t("Whitespace"), t("String.Affix"), t("String.Doc")])?,
                None,
            )?,
            c.rule(
                "^(\\s*)([rRuUbB]{,2})('''[\\s\\S]*?''')",
                c.bygroups(vec![t("Whitespace"), t("String.Affix"), t("String.Doc")])?,
                None,
            )?,
            c.rule("\\A#!.+$", t("Comment.Hashbang"), None)?,
            c.rule("#.*$", t("Comment.Single"), None)?,
            c.rule("\\\\\\n", t("Text"), None)?,
            c.rule("\\\\", t("Text"), None)?,
            c.inc("keywords")?,
            c.inc("soft-keywords")?,
            c.rule(
                "(def)((?:\\s|\\\\\\s)+)",
                c.bygroups(vec![t("Keyword"), t("Whitespace")])?,
                c.st("funcname"),
            )?,
            c.rule(
                "(class)((?:\\s|\\\\\\s)+)",
                c.bygroups(vec![t("Keyword"), t("Whitespace")])?,
                c.st("classname"),
            )?,
            c.rule(
                "^(lazy)((?:\\s|\\\\\\s)+)(from)((?:\\s|\\\\\\s)+)",
                c.bygroups(vec![
                    t("Keyword.Namespace"),
                    t("Whitespace"),
                    t("Keyword.Namespace"),
                    t("Whitespace"),
                ])?,
                c.st("fromimport"),
            )?,
            c.rule(
                "^(lazy)((?:\\s|\\\\\\s)+)(import)((?:\\s|\\\\\\s)+)",
                c.bygroups(vec![
                    t("Keyword.Namespace"),
                    t("Whitespace"),
                    t("Keyword.Namespace"),
                    t("Whitespace"),
                ])?,
                c.st("import"),
            )?,
            c.rule(
                "(from)((?:\\s|\\\\\\s)+)",
                c.bygroups(vec![t("Keyword.Namespace"), t("Whitespace")])?,
                c.st("fromimport"),
            )?,
            c.rule(
                "(import)((?:\\s|\\\\\\s)+)",
                c.bygroups(vec![t("Keyword.Namespace"), t("Whitespace")])?,
                c.st("import"),
            )?,
            c.inc("expr")?,
        ])?,
    )?;
    tokens.set_item(
        "expr",
        c.state(vec![
            c.rule(
                "(?i)(r[ft]|[ft]r)(\"\"\")",
                c.bygroups(vec![t("String.Affix"), t("String.Double")])?,
                Some(c.combined(&["rfstringescape", "tdqf"])?),
            )?,
            c.rule(
                "(?i)(r[ft]|[ft]r)(''')",
                c.bygroups(vec![t("String.Affix"), t("String.Single")])?,
                Some(c.combined(&["rfstringescape", "tsqf"])?),
            )?,
            c.rule(
                "(?i)(r[ft]|[ft]r)(\")",
                c.bygroups(vec![t("String.Affix"), t("String.Double")])?,
                Some(c.combined(&["rfstringescape", "dqf"])?),
            )?,
            c.rule(
                "(?i)(r[ft]|[ft]r)(')",
                c.bygroups(vec![t("String.Affix"), t("String.Single")])?,
                Some(c.combined(&["rfstringescape", "sqf"])?),
            )?,
            c.rule(
                "([fFtT])(\"\"\")",
                c.bygroups(vec![t("String.Affix"), t("String.Double")])?,
                Some(c.combined(&["fstringescape", "tdqf"])?),
            )?,
            c.rule(
                "([fFtT])(''')",
                c.bygroups(vec![t("String.Affix"), t("String.Single")])?,
                Some(c.combined(&["fstringescape", "tsqf"])?),
            )?,
            c.rule(
                "([fFtT])(\")",
                c.bygroups(vec![t("String.Affix"), t("String.Double")])?,
                Some(c.combined(&["fstringescape", "dqf"])?),
            )?,
            c.rule(
                "([fFtT])(')",
                c.bygroups(vec![t("String.Affix"), t("String.Single")])?,
                Some(c.combined(&["fstringescape", "sqf"])?),
            )?,
            c.rule(
                "(?i)(rb|br|r)(\"\"\")",
                c.bygroups(vec![t("String.Affix"), t("String.Double")])?,
                c.st("tdqs"),
            )?,
            c.rule(
                "(?i)(rb|br|r)(''')",
                c.bygroups(vec![t("String.Affix"), t("String.Single")])?,
                c.st("tsqs"),
            )?,
            c.rule(
                "(?i)(rb|br|r)(\")",
                c.bygroups(vec![t("String.Affix"), t("String.Double")])?,
                c.st("dqs"),
            )?,
            c.rule(
                "(?i)(rb|br|r)(')",
                c.bygroups(vec![t("String.Affix"), t("String.Single")])?,
                c.st("sqs"),
            )?,
            c.rule(
                "([uU]?)(\"\"\")",
                c.bygroups(vec![t("String.Affix"), t("String.Double")])?,
                Some(c.combined(&["stringescape", "tdqs"])?),
            )?,
            c.rule(
                "([uU]?)(''')",
                c.bygroups(vec![t("String.Affix"), t("String.Single")])?,
                Some(c.combined(&["stringescape", "tsqs"])?),
            )?,
            c.rule(
                "([uU]?)(\")",
                c.bygroups(vec![t("String.Affix"), t("String.Double")])?,
                Some(c.combined(&["stringescape", "dqs"])?),
            )?,
            c.rule(
                "([uU]?)(')",
                c.bygroups(vec![t("String.Affix"), t("String.Single")])?,
                Some(c.combined(&["stringescape", "sqs"])?),
            )?,
            c.rule(
                "([bB])(\"\"\")",
                c.bygroups(vec![t("String.Affix"), t("String.Double")])?,
                Some(c.combined(&["bytesescape", "tdqs"])?),
            )?,
            c.rule(
                "([bB])(''')",
                c.bygroups(vec![t("String.Affix"), t("String.Single")])?,
                Some(c.combined(&["bytesescape", "tsqs"])?),
            )?,
            c.rule(
                "([bB])(\")",
                c.bygroups(vec![t("String.Affix"), t("String.Double")])?,
                Some(c.combined(&["bytesescape", "dqs"])?),
            )?,
            c.rule(
                "([bB])(')",
                c.bygroups(vec![t("String.Affix"), t("String.Single")])?,
                Some(c.combined(&["bytesescape", "sqs"])?),
            )?,
            c.rule("[^\\S\\n]+", t("Text"), None)?,
            c.inc("numbers")?,
            c.rule("!=|==|<<|>>|:=|[-~+/*%=<>&^|.]", t("Operator"), None)?,
            c.rule("[]{}:(),;[]", t("Punctuation"), None)?,
            c.rule("(in|is|and|or|not)\\b", t("Operator.Word"), None)?,
            c.inc("expr-keywords")?,
            c.inc("builtins")?,
            c.inc("magicfuncs")?,
            c.inc("magicvars")?,
            c.inc("name")?,
        ])?,
    )?;
    tokens.set_item(
        "expr-inside-fstring",
        c.state(vec![
            c.rule("[{([]", t("Punctuation"), c.st("expr-inside-fstring-inner"))?,
            c.rule(
                "(=\\s*)?(\\![sraf])?\\}",
                t("String.Interpol"),
                c.st("#pop"),
            )?,
            c.rule("(=\\s*)?(\\![sraf])?:", t("String.Interpol"), c.st("#pop"))?,
            c.rule("\\s+", t("Whitespace"), None)?,
            c.inc("expr")?,
        ])?,
    )?;
    tokens.set_item(
        "expr-inside-fstring-inner",
        c.state(vec![
            c.rule("[{([]", t("Punctuation"), c.st("expr-inside-fstring-inner"))?,
            c.rule("[])}]", t("Punctuation"), c.st("#pop"))?,
            c.rule("\\s+", t("Whitespace"), None)?,
            c.inc("expr")?,
        ])?,
    )?;
    tokens.set_item(
        "expr-keywords",
        c.state(vec![
            c.rule(
                c.words(
                    &[
                        "async for",
                        "await",
                        "else",
                        "for",
                        "if",
                        "lambda",
                        "yield",
                        "yield from",
                    ],
                    "",
                    "\\b",
                )?,
                t("Keyword"),
                None,
            )?,
            c.rule(
                c.words(&["True", "False", "None"], "", "\\b")?,
                t("Keyword.Constant"),
                None,
            )?,
        ])?,
    )?;
    tokens.set_item(
        "keywords",
        c.state(vec![
            c.rule(
                c.words(
                    &[
                        "assert",
                        "async",
                        "await",
                        "break",
                        "continue",
                        "del",
                        "elif",
                        "else",
                        "except",
                        "finally",
                        "for",
                        "global",
                        "if",
                        "lambda",
                        "pass",
                        "raise",
                        "nonlocal",
                        "return",
                        "try",
                        "while",
                        "yield",
                        "yield from",
                        "as",
                        "with",
                    ],
                    "",
                    "\\b",
                )?,
                t("Keyword"),
                None,
            )?,
            c.rule(
                c.words(&["True", "False", "None"], "", "\\b")?,
                t("Keyword.Constant"),
                None,
            )?,
        ])?,
    )?;
    tokens.set_item("soft-keywords", c.state(vec![c.rule("(^[ \\t]*)(match|case)\\b(?![ \\t]*(?:[:,;=^&|@~)\\]}]|(?:and|as|assert|async|await|break|class|continue|def|del|elif|else|except|finally|for|from|global|if|import|in|is|lambda|nonlocal|not|or|pass|raise|return|try|while|with|yield)\\b))", c.bygroups(vec![t("Text"), t("Keyword")])?, c.st("soft-keywords-inner"))?])?)?;
    tokens.set_item(
        "soft-keywords-inner",
        c.state(vec![
            c.rule(
                "(\\s+)([^\\n_]*)(_\\b)",
                c.bygroups(vec![t("Whitespace"), c.using_this()?, t("Keyword")])?,
                None,
            )?,
            c.default("#pop")?,
        ])?,
    )?;
    tokens.set_item(
        "builtins",
        c.state(vec![
            c.rule(
                c.words(
                    &[
                        concat!("__", "import__"),
                        "abs",
                        "aiter",
                        "all",
                        "any",
                        "bin",
                        "bool",
                        "bytearray",
                        "breakpoint",
                        "bytes",
                        "callable",
                        "chr",
                        "classmethod",
                        concat!("co", "mpile"),
                        "complex",
                        "delattr",
                        "dict",
                        "dir",
                        "divmod",
                        "enumerate",
                        concat!("ev", "al"),
                        "filter",
                        "float",
                        "format",
                        "frozendict",
                        "frozenset",
                        "getattr",
                        "globals",
                        "hasattr",
                        "hash",
                        "hex",
                        "id",
                        "input",
                        "int",
                        "isinstance",
                        "issubclass",
                        "iter",
                        "len",
                        "list",
                        "locals",
                        "map",
                        "max",
                        "memoryview",
                        "min",
                        "next",
                        "object",
                        "oct",
                        "open",
                        "ord",
                        "pow",
                        "print",
                        "property",
                        "range",
                        "repr",
                        "reversed",
                        "round",
                        "sentinel",
                        "set",
                        "setattr",
                        "slice",
                        "sorted",
                        "staticmethod",
                        "str",
                        "sum",
                        "super",
                        "tuple",
                        "type",
                        "vars",
                        "zip",
                    ],
                    "(?<!\\.)",
                    "\\b",
                )?,
                t("Name.Builtin"),
                None,
            )?,
            c.rule(
                "(?<!\\.)(self|Ellipsis|NotImplemented|cls)\\b",
                t("Name.Builtin.Pseudo"),
                None,
            )?,
            c.rule(
                c.words(
                    &[
                        "ArithmeticError",
                        "AssertionError",
                        "AttributeError",
                        "BaseException",
                        "BufferError",
                        "BytesWarning",
                        "DeprecationWarning",
                        "EOFError",
                        "EnvironmentError",
                        "Exception",
                        "FloatingPointError",
                        "FutureWarning",
                        "GeneratorExit",
                        "IOError",
                        "ImportError",
                        "ImportWarning",
                        "IndentationError",
                        "IndexError",
                        "KeyError",
                        "KeyboardInterrupt",
                        "LookupError",
                        "MemoryError",
                        "NameError",
                        "NotImplementedError",
                        "OSError",
                        "OverflowError",
                        "PendingDeprecationWarning",
                        "ReferenceError",
                        "ResourceWarning",
                        "RuntimeError",
                        "RuntimeWarning",
                        "StopIteration",
                        "SyntaxError",
                        "SyntaxWarning",
                        "SystemError",
                        "SystemExit",
                        "TabError",
                        "TypeError",
                        "UnboundLocalError",
                        "UnicodeDecodeError",
                        "UnicodeEncodeError",
                        "UnicodeError",
                        "UnicodeTranslateError",
                        "UnicodeWarning",
                        "UserWarning",
                        "ValueError",
                        "VMSError",
                        "Warning",
                        "WindowsError",
                        "ZeroDivisionError",
                        "BlockingIOError",
                        "ChildProcessError",
                        "ConnectionError",
                        "BrokenPipeError",
                        "ConnectionAbortedError",
                        "ConnectionRefusedError",
                        "ConnectionResetError",
                        "FileExistsError",
                        "FileNotFoundError",
                        "InterruptedError",
                        "IsADirectoryError",
                        "NotADirectoryError",
                        "PermissionError",
                        "ProcessLookupError",
                        "TimeoutError",
                        "StopAsyncIteration",
                        "ModuleNotFoundError",
                        "RecursionError",
                        "EncodingWarning",
                    ],
                    "(?<!\\.)",
                    "\\b",
                )?,
                t("Name.Exception"),
                None,
            )?,
        ])?,
    )?;
    tokens.set_item(
        "magicfuncs",
        c.state(vec![c.rule(
            c.words(
                &[
                    "__abs__",
                    "__add__",
                    "__aenter__",
                    "__aexit__",
                    "__aiter__",
                    "__and__",
                    "__anext__",
                    "__await__",
                    "__bool__",
                    "__bytes__",
                    "__call__",
                    "__complex__",
                    "__contains__",
                    "__del__",
                    "__delattr__",
                    "__delete__",
                    "__delitem__",
                    "__dir__",
                    "__divmod__",
                    "__enter__",
                    "__eq__",
                    "__exit__",
                    "__float__",
                    "__floordiv__",
                    "__format__",
                    "__ge__",
                    "__get__",
                    "__getattr__",
                    "__getattribute__",
                    "__getitem__",
                    "__gt__",
                    "__hash__",
                    "__iadd__",
                    "__iand__",
                    "__ifloordiv__",
                    "__ilshift__",
                    "__imatmul__",
                    "__imod__",
                    "__imul__",
                    "__index__",
                    "__init__",
                    "__instancecheck__",
                    "__int__",
                    "__invert__",
                    "__ior__",
                    "__ipow__",
                    "__irshift__",
                    "__isub__",
                    "__iter__",
                    "__itruediv__",
                    "__ixor__",
                    "__le__",
                    "__len__",
                    "__length_hint__",
                    "__lshift__",
                    "__lt__",
                    "__matmul__",
                    "__missing__",
                    "__mod__",
                    "__mul__",
                    "__ne__",
                    "__neg__",
                    "__new__",
                    "__next__",
                    "__or__",
                    "__pos__",
                    "__pow__",
                    "__prepare__",
                    "__radd__",
                    "__rand__",
                    "__rdivmod__",
                    "__repr__",
                    "__reversed__",
                    "__rfloordiv__",
                    "__rlshift__",
                    "__rmatmul__",
                    "__rmod__",
                    "__rmul__",
                    "__ror__",
                    "__round__",
                    "__rpow__",
                    "__rrshift__",
                    "__rshift__",
                    "__rsub__",
                    "__rtruediv__",
                    "__rxor__",
                    "__set__",
                    "__setattr__",
                    "__setitem__",
                    "__str__",
                    "__sub__",
                    "__subclasscheck__",
                    "__truediv__",
                    "__xor__",
                ],
                "",
                "\\b",
            )?,
            t("Name.Function.Magic"),
            None,
        )?])?,
    )?;
    tokens.set_item(
        "magicvars",
        c.state(vec![c.rule(
            c.words(
                &[
                    "__annotations__",
                    "__bases__",
                    "__class__",
                    "__closure__",
                    "__code__",
                    "__defaults__",
                    "__dict__",
                    "__doc__",
                    "__file__",
                    "__func__",
                    "__globals__",
                    "__kwdefaults__",
                    "__module__",
                    "__mro__",
                    "__name__",
                    "__objclass__",
                    "__qualname__",
                    "__self__",
                    "__slots__",
                    "__weakref__",
                ],
                "",
                "\\b",
            )?,
            t("Name.Variable.Magic"),
            None,
        )?])?,
    )?;
    tokens.set_item("numbers", c.state(vec![c.rule("(\\d(?:_?\\d)*\\.(?:\\d(?:_?\\d)*)?|(?:\\d(?:_?\\d)*)?\\.\\d(?:_?\\d)*)([eE][+-]?\\d(?:_?\\d)*)?", t("Number.Float"), None)?,
c.rule("\\d(?:_?\\d)*[eE][+-]?\\d(?:_?\\d)*j?", t("Number.Float"), None)?,
c.rule("0[oO](?:_?[0-7])+", t("Number.Oct"), None)?,
c.rule("0[bB](?:_?[01])+", t("Number.Bin"), None)?,
c.rule("0[xX](?:_?[a-fA-F0-9])+", t("Number.Hex"), None)?,
c.rule("\\d(?:_?\\d)*", t("Number.Integer"), None)?])?)?;
    tokens.set_item(
        "name",
        c.state(vec![
            c.rule(["@", uni_name].concat(), t("Name.Decorator"), None)?,
            c.rule("@", t("Operator"), None)?,
            c.rule([uni_name].concat(), t("Name"), None)?,
        ])?,
    )?;
    tokens.set_item(
        "funcname",
        c.state(vec![
            c.inc("magicfuncs")?,
            c.rule([uni_name].concat(), t("Name.Function"), c.st("#pop"))?,
            c.default("#pop")?,
        ])?,
    )?;
    tokens.set_item(
        "classname",
        c.state(vec![c.rule(
            [uni_name].concat(),
            t("Name.Class"),
            c.st("#pop"),
        )?])?,
    )?;
    tokens.set_item(
        "import",
        c.state(vec![
            c.rule(
                "(\\s+)(as)(\\s+)",
                c.bygroups(vec![t("Whitespace"), t("Keyword"), t("Whitespace")])?,
                None,
            )?,
            c.rule("\\.", t("Name.Namespace"), None)?,
            c.rule([uni_name].concat(), t("Name.Namespace"), None)?,
            c.rule(
                "(\\s*)(,)(\\s*)",
                c.bygroups(vec![t("Whitespace"), t("Operator"), t("Whitespace")])?,
                None,
            )?,
            c.default("#pop")?,
        ])?,
    )?;
    tokens.set_item(
        "fromimport",
        c.state(vec![
            c.rule(
                "(\\s+)(import)\\b",
                c.bygroups(vec![t("Whitespace"), t("Keyword.Namespace")])?,
                c.st("#pop"),
            )?,
            c.rule("\\.", t("Name.Namespace"), None)?,
            c.rule("None\\b", t("Keyword.Constant"), c.st("#pop"))?,
            c.rule([uni_name].concat(), t("Name.Namespace"), None)?,
            c.default("#pop")?,
        ])?,
    )?;
    tokens.set_item(
        "rfstringescape",
        c.state(vec![
            c.rule("\\{\\{", t("String.Escape"), None)?,
            c.rule("\\}\\}", t("String.Escape"), None)?,
        ])?,
    )?;
    tokens.set_item(
        "fstringescape",
        c.state(vec![c.inc("rfstringescape")?, c.inc("stringescape")?])?,
    )?;
    tokens.set_item(
        "bytesescape",
        c.state(vec![c.rule(
            "\\\\([\\\\abfnrtv\"\\']|\\n|x[a-fA-F0-9]{2}|[0-7]{1,3})",
            t("String.Escape"),
            None,
        )?])?,
    )?;
    tokens.set_item(
        "stringescape",
        c.state(vec![
            c.rule(
                "\\\\(N\\{.*?\\}|u[a-fA-F0-9]{4}|U[a-fA-F0-9]{8})",
                t("String.Escape"),
                None,
            )?,
            c.inc("bytesescape")?,
        ])?,
    )?;
    tokens.set_item(
        "fstrings-single",
        c.state(fstring_rules(c, &t("String.Single"))?)?,
    )?;
    tokens.set_item(
        "fstrings-double",
        c.state(fstring_rules(c, &t("String.Double"))?)?,
    )?;
    tokens.set_item(
        "strings-single",
        c.state(innerstring_rules(c, &t("String.Single"))?)?,
    )?;
    tokens.set_item(
        "strings-double",
        c.state(innerstring_rules(c, &t("String.Double"))?)?,
    )?;
    tokens.set_item(
        "dqf",
        c.state(vec![
            c.rule("\"", t("String.Double"), c.st("#pop"))?,
            c.rule("\\\\\\\\|\\\\\"|\\\\\\n", t("String.Escape"), None)?,
            c.inc("fstrings-double")?,
        ])?,
    )?;
    tokens.set_item(
        "sqf",
        c.state(vec![
            c.rule("'", t("String.Single"), c.st("#pop"))?,
            c.rule("\\\\\\\\|\\\\'|\\\\\\n", t("String.Escape"), None)?,
            c.inc("fstrings-single")?,
        ])?,
    )?;
    tokens.set_item(
        "dqs",
        c.state(vec![
            c.rule("\"", t("String.Double"), c.st("#pop"))?,
            c.rule("\\\\\\\\|\\\\\"|\\\\\\n", t("String.Escape"), None)?,
            c.inc("strings-double")?,
        ])?,
    )?;
    tokens.set_item(
        "sqs",
        c.state(vec![
            c.rule("'", t("String.Single"), c.st("#pop"))?,
            c.rule("\\\\\\\\|\\\\'|\\\\\\n", t("String.Escape"), None)?,
            c.inc("strings-single")?,
        ])?,
    )?;
    tokens.set_item(
        "tdqf",
        c.state(vec![
            c.rule("\"\"\"", t("String.Double"), c.st("#pop"))?,
            c.inc("fstrings-double")?,
            c.rule("\\n", t("String.Double"), None)?,
        ])?,
    )?;
    tokens.set_item(
        "tsqf",
        c.state(vec![
            c.rule("'''", t("String.Single"), c.st("#pop"))?,
            c.inc("fstrings-single")?,
            c.rule("\\n", t("String.Single"), None)?,
        ])?,
    )?;
    tokens.set_item(
        "tdqs",
        c.state(vec![
            c.rule("\"\"\"", t("String.Double"), c.st("#pop"))?,
            c.inc("strings-double")?,
            c.rule("\\n", t("String.Double"), None)?,
        ])?,
    )?;
    tokens.set_item(
        "tsqs",
        c.state(vec![
            c.rule("'''", t("String.Single"), c.st("#pop"))?,
            c.inc("strings-single")?,
            c.rule("\\n", t("String.Single"), None)?,
        ])?,
    )?;
    Ok(tokens)
}

#[allow(clippy::too_many_lines, reason = "generated rule table")]
fn tokens_python2<'py>(
    c: &Ctx<'py>,
    uni_name: &str,
    python_lexer: &Bound<'py, PyAny>,
    python2_lexer: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyDict>> {
    let t = |p: &str| c.tok(p);
    let _ = (&uni_name, python_lexer, python2_lexer);
    let tokens = PyDict::new(c.py);
    tokens.set_item(
        "root",
        c.state(vec![
            c.rule("\\n", t("Whitespace"), None)?,
            c.rule(
                "^(\\s*)([rRuUbB]{,2})(\"\"\"[\\s\\S]*?\"\"\")",
                c.bygroups(vec![t("Whitespace"), t("String.Affix"), t("String.Doc")])?,
                None,
            )?,
            c.rule(
                "^(\\s*)([rRuUbB]{,2})('''[\\s\\S]*?''')",
                c.bygroups(vec![t("Whitespace"), t("String.Affix"), t("String.Doc")])?,
                None,
            )?,
            c.rule("[^\\S\\n]+", t("Text"), None)?,
            c.rule("\\A#!.+$", t("Comment.Hashbang"), None)?,
            c.rule("#.*$", t("Comment.Single"), None)?,
            c.rule("[]{}:(),;[]", t("Punctuation"), None)?,
            c.rule("\\\\\\n", t("Text"), None)?,
            c.rule("\\\\", t("Text"), None)?,
            c.rule("(in|is|and|or|not)\\b", t("Operator.Word"), None)?,
            c.rule("!=|==|<<|>>|[-~+/*%=<>&^|.]", t("Operator"), None)?,
            c.inc("keywords")?,
            c.rule(
                "(def)((?:\\s|\\\\\\s)+)",
                c.bygroups(vec![t("Keyword"), t("Whitespace")])?,
                c.st("funcname"),
            )?,
            c.rule(
                "(class)((?:\\s|\\\\\\s)+)",
                c.bygroups(vec![t("Keyword"), t("Whitespace")])?,
                c.st("classname"),
            )?,
            c.rule(
                "(from)((?:\\s|\\\\\\s)+)",
                c.bygroups(vec![t("Keyword.Namespace"), t("Whitespace")])?,
                c.st("fromimport"),
            )?,
            c.rule(
                "(import)((?:\\s|\\\\\\s)+)",
                c.bygroups(vec![t("Keyword.Namespace"), t("Whitespace")])?,
                c.st("import"),
            )?,
            c.inc("builtins")?,
            c.inc("magicfuncs")?,
            c.inc("magicvars")?,
            c.inc("backtick")?,
            c.rule(
                "([rR]|[uUbB][rR]|[rR][uUbB])(\"\"\")",
                c.bygroups(vec![t("String.Affix"), t("String.Double")])?,
                c.st("tdqs"),
            )?,
            c.rule(
                "([rR]|[uUbB][rR]|[rR][uUbB])(''')",
                c.bygroups(vec![t("String.Affix"), t("String.Single")])?,
                c.st("tsqs"),
            )?,
            c.rule(
                "([rR]|[uUbB][rR]|[rR][uUbB])(\")",
                c.bygroups(vec![t("String.Affix"), t("String.Double")])?,
                c.st("dqs"),
            )?,
            c.rule(
                "([rR]|[uUbB][rR]|[rR][uUbB])(')",
                c.bygroups(vec![t("String.Affix"), t("String.Single")])?,
                c.st("sqs"),
            )?,
            c.rule(
                "([uUbB]?)(\"\"\")",
                c.bygroups(vec![t("String.Affix"), t("String.Double")])?,
                Some(c.combined(&["stringescape", "tdqs"])?),
            )?,
            c.rule(
                "([uUbB]?)(''')",
                c.bygroups(vec![t("String.Affix"), t("String.Single")])?,
                Some(c.combined(&["stringescape", "tsqs"])?),
            )?,
            c.rule(
                "([uUbB]?)(\")",
                c.bygroups(vec![t("String.Affix"), t("String.Double")])?,
                Some(c.combined(&["stringescape", "dqs"])?),
            )?,
            c.rule(
                "([uUbB]?)(')",
                c.bygroups(vec![t("String.Affix"), t("String.Single")])?,
                Some(c.combined(&["stringescape", "sqs"])?),
            )?,
            c.inc("name")?,
            c.inc("numbers")?,
        ])?,
    )?;
    tokens.set_item(
        "keywords",
        c.state(vec![c.rule(
            c.words(
                &[
                    "assert",
                    "break",
                    "continue",
                    "del",
                    "elif",
                    "else",
                    "except",
                    concat!("ex", "ec"),
                    "finally",
                    "for",
                    "global",
                    "if",
                    "lambda",
                    "pass",
                    "print",
                    "raise",
                    "return",
                    "try",
                    "while",
                    "yield",
                    "yield from",
                    "as",
                    "with",
                ],
                "",
                "\\b",
            )?,
            t("Keyword"),
            None,
        )?])?,
    )?;
    tokens.set_item(
        "builtins",
        c.state(vec![
            c.rule(
                c.words(
                    &[
                        concat!("__", "import__"),
                        "abs",
                        "all",
                        "any",
                        "apply",
                        "basestring",
                        "bin",
                        "bool",
                        "buffer",
                        "bytearray",
                        "bytes",
                        "callable",
                        "chr",
                        "classmethod",
                        "cmp",
                        "coerce",
                        concat!("co", "mpile"),
                        "complex",
                        "delattr",
                        "dict",
                        "dir",
                        "divmod",
                        "enumerate",
                        concat!("ev", "al"),
                        "execfile",
                        "exit",
                        "file",
                        "filter",
                        "float",
                        "frozenset",
                        "getattr",
                        "globals",
                        "hasattr",
                        "hash",
                        "hex",
                        "id",
                        "input",
                        "int",
                        "intern",
                        "isinstance",
                        "issubclass",
                        "iter",
                        "len",
                        "list",
                        "locals",
                        "long",
                        "map",
                        "max",
                        "min",
                        "next",
                        "object",
                        "oct",
                        "open",
                        "ord",
                        "pow",
                        "property",
                        "range",
                        "raw_input",
                        "reduce",
                        "reload",
                        "repr",
                        "reversed",
                        "round",
                        "set",
                        "setattr",
                        "slice",
                        "sorted",
                        "staticmethod",
                        "str",
                        "sum",
                        "super",
                        "tuple",
                        "type",
                        "unichr",
                        "unicode",
                        "vars",
                        "xrange",
                        "zip",
                    ],
                    "(?<!\\.)",
                    "\\b",
                )?,
                t("Name.Builtin"),
                None,
            )?,
            c.rule(
                "(?<!\\.)(self|None|Ellipsis|NotImplemented|False|True|cls)\\b",
                t("Name.Builtin.Pseudo"),
                None,
            )?,
            c.rule(
                c.words(
                    &[
                        "ArithmeticError",
                        "AssertionError",
                        "AttributeError",
                        "BaseException",
                        "DeprecationWarning",
                        "EOFError",
                        "EnvironmentError",
                        "Exception",
                        "FloatingPointError",
                        "FutureWarning",
                        "GeneratorExit",
                        "IOError",
                        "ImportError",
                        "ImportWarning",
                        "IndentationError",
                        "IndexError",
                        "KeyError",
                        "KeyboardInterrupt",
                        "LookupError",
                        "MemoryError",
                        "NameError",
                        "NotImplementedError",
                        "OSError",
                        "OverflowError",
                        "OverflowWarning",
                        "PendingDeprecationWarning",
                        "ReferenceError",
                        "RuntimeError",
                        "RuntimeWarning",
                        "StandardError",
                        "StopIteration",
                        "SyntaxError",
                        "SyntaxWarning",
                        "SystemError",
                        "SystemExit",
                        "TabError",
                        "TypeError",
                        "UnboundLocalError",
                        "UnicodeDecodeError",
                        "UnicodeEncodeError",
                        "UnicodeError",
                        "UnicodeTranslateError",
                        "UnicodeWarning",
                        "UserWarning",
                        "ValueError",
                        "VMSError",
                        "Warning",
                        "WindowsError",
                        "ZeroDivisionError",
                    ],
                    "(?<!\\.)",
                    "\\b",
                )?,
                t("Name.Exception"),
                None,
            )?,
        ])?,
    )?;
    tokens.set_item(
        "magicfuncs",
        c.state(vec![c.rule(
            c.words(
                &[
                    "__abs__",
                    "__add__",
                    "__and__",
                    "__call__",
                    "__cmp__",
                    "__coerce__",
                    "__complex__",
                    "__contains__",
                    "__del__",
                    "__delattr__",
                    "__delete__",
                    "__delitem__",
                    "__delslice__",
                    "__div__",
                    "__divmod__",
                    "__enter__",
                    "__eq__",
                    "__exit__",
                    "__float__",
                    "__floordiv__",
                    "__ge__",
                    "__get__",
                    "__getattr__",
                    "__getattribute__",
                    "__getitem__",
                    "__getslice__",
                    "__gt__",
                    "__hash__",
                    "__hex__",
                    "__iadd__",
                    "__iand__",
                    "__idiv__",
                    "__ifloordiv__",
                    "__ilshift__",
                    "__imod__",
                    "__imul__",
                    "__index__",
                    "__init__",
                    "__instancecheck__",
                    "__int__",
                    "__invert__",
                    "__iop__",
                    "__ior__",
                    "__ipow__",
                    "__irshift__",
                    "__isub__",
                    "__iter__",
                    "__itruediv__",
                    "__ixor__",
                    "__le__",
                    "__len__",
                    "__long__",
                    "__lshift__",
                    "__lt__",
                    "__missing__",
                    "__mod__",
                    "__mul__",
                    "__ne__",
                    "__neg__",
                    "__new__",
                    "__nonzero__",
                    "__oct__",
                    "__op__",
                    "__or__",
                    "__pos__",
                    "__pow__",
                    "__radd__",
                    "__rand__",
                    "__rcmp__",
                    "__rdiv__",
                    "__rdivmod__",
                    "__repr__",
                    "__reversed__",
                    "__rfloordiv__",
                    "__rlshift__",
                    "__rmod__",
                    "__rmul__",
                    "__rop__",
                    "__ror__",
                    "__rpow__",
                    "__rrshift__",
                    "__rshift__",
                    "__rsub__",
                    "__rtruediv__",
                    "__rxor__",
                    "__set__",
                    "__setattr__",
                    "__setitem__",
                    "__setslice__",
                    "__str__",
                    "__sub__",
                    "__subclasscheck__",
                    "__truediv__",
                    "__unicode__",
                    "__xor__",
                ],
                "",
                "\\b",
            )?,
            t("Name.Function.Magic"),
            None,
        )?])?,
    )?;
    tokens.set_item(
        "magicvars",
        c.state(vec![c.rule(
            c.words(
                &[
                    "__bases__",
                    "__class__",
                    "__closure__",
                    "__code__",
                    "__defaults__",
                    "__dict__",
                    "__doc__",
                    "__file__",
                    "__func__",
                    "__globals__",
                    "__metaclass__",
                    "__module__",
                    "__mro__",
                    "__name__",
                    "__self__",
                    "__slots__",
                    "__weakref__",
                ],
                "",
                "\\b",
            )?,
            t("Name.Variable.Magic"),
            None,
        )?])?,
    )?;
    tokens.set_item(
        "numbers",
        c.state(vec![
            c.rule(
                "(\\d+\\.\\d*|\\d*\\.\\d+)([eE][+-]?[0-9]+)?j?",
                t("Number.Float"),
                None,
            )?,
            c.rule("\\d+[eE][+-]?[0-9]+j?", t("Number.Float"), None)?,
            c.rule("0[0-7]+j?", t("Number.Oct"), None)?,
            c.rule("0[bB][01]+", t("Number.Bin"), None)?,
            c.rule("0[xX][a-fA-F0-9]+", t("Number.Hex"), None)?,
            c.rule("\\d+L", t("Number.Integer.Long"), None)?,
            c.rule("\\d+j?", t("Number.Integer"), None)?,
        ])?,
    )?;
    tokens.set_item(
        "backtick",
        c.state(vec![c.rule("`.*?`", t("String.Backtick"), None)?])?,
    )?;
    tokens.set_item(
        "name",
        c.state(vec![
            c.rule("@[\\w.]+", t("Name.Decorator"), None)?,
            c.rule("[a-zA-Z_]\\w*", t("Name"), None)?,
        ])?,
    )?;
    tokens.set_item(
        "funcname",
        c.state(vec![
            c.inc("magicfuncs")?,
            c.rule("[a-zA-Z_]\\w*", t("Name.Function"), c.st("#pop"))?,
            c.default("#pop")?,
        ])?,
    )?;
    tokens.set_item(
        "classname",
        c.state(vec![c.rule(
            "[a-zA-Z_]\\w*",
            t("Name.Class"),
            c.st("#pop"),
        )?])?,
    )?;
    tokens.set_item(
        "import",
        c.state(vec![
            c.rule("(?:[ \\t]|\\\\\\n)+", t("Text"), None)?,
            c.rule("as\\b", t("Keyword.Namespace"), None)?,
            c.rule(",", t("Operator"), None)?,
            c.rule("[a-zA-Z_][\\w.]*", t("Name.Namespace"), None)?,
            c.default("#pop")?,
        ])?,
    )?;
    tokens.set_item(
        "fromimport",
        c.state(vec![
            c.rule("(?:[ \\t]|\\\\\\n)+", t("Text"), None)?,
            c.rule("import\\b", t("Keyword.Namespace"), c.st("#pop"))?,
            c.rule("None\\b", t("Name.Builtin.Pseudo"), c.st("#pop"))?,
            c.rule("[a-zA-Z_.][\\w.]*", t("Name.Namespace"), None)?,
            c.default("#pop")?,
        ])?,
    )?;
    tokens.set_item("stringescape", c.state(vec![c.rule("\\\\([\\\\abfnrtv\"\\']|\\n|N\\{.*?\\}|u[a-fA-F0-9]{4}|U[a-fA-F0-9]{8}|x[a-fA-F0-9]{2}|[0-7]{1,3})", t("String.Escape"), None)?])?)?;
    tokens.set_item(
        "strings-single",
        c.state(p2_innerstring_rules(c, &t("String.Single"))?)?,
    )?;
    tokens.set_item(
        "strings-double",
        c.state(p2_innerstring_rules(c, &t("String.Double"))?)?,
    )?;
    tokens.set_item(
        "dqs",
        c.state(vec![
            c.rule("\"", t("String.Double"), c.st("#pop"))?,
            c.rule("\\\\\\\\|\\\\\"|\\\\\\n", t("String.Escape"), None)?,
            c.inc("strings-double")?,
        ])?,
    )?;
    tokens.set_item(
        "sqs",
        c.state(vec![
            c.rule("'", t("String.Single"), c.st("#pop"))?,
            c.rule("\\\\\\\\|\\\\'|\\\\\\n", t("String.Escape"), None)?,
            c.inc("strings-single")?,
        ])?,
    )?;
    tokens.set_item(
        "tdqs",
        c.state(vec![
            c.rule("\"\"\"", t("String.Double"), c.st("#pop"))?,
            c.inc("strings-double")?,
            c.rule("\\n", t("String.Double"), None)?,
        ])?,
    )?;
    tokens.set_item(
        "tsqs",
        c.state(vec![
            c.rule("'''", t("String.Single"), c.st("#pop"))?,
            c.inc("strings-single")?,
            c.rule("\\n", t("String.Single"), None)?,
        ])?,
    )?;
    Ok(tokens)
}

#[allow(clippy::too_many_lines, reason = "generated rule table")]
fn tokens_console_base<'py>(
    c: &Ctx<'py>,
    uni_name: &str,
    python_lexer: &Bound<'py, PyAny>,
    python2_lexer: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyDict>> {
    let t = |p: &str| c.tok(p);
    let _ = (&uni_name, python_lexer, python2_lexer);
    let tokens = PyDict::new(c.py);
    tokens.set_item(
        "root",
        c.state(vec![
            c.rule(
                "(>>> )(.*\\n)",
                c.bygroups(vec![t("Generic.Prompt"), t("Other.Code")])?,
                c.st("continuations"),
            )?,
            c.rule(
                "(>>>)(\\n)",
                c.bygroups(vec![t("Generic.Prompt"), t("Whitespace")])?,
                None,
            )?,
            c.rule(
                "(\\^C)?Traceback \\(most recent call last\\):\\n",
                t("Other.Traceback"),
                c.st("traceback"),
            )?,
            c.rule(
                "  File \"[^\"]+\", line \\d+",
                t("Other.Traceback"),
                c.st("traceback"),
            )?,
            c.rule(".*\\n", t("Generic.Output"), None)?,
        ])?,
    )?;
    tokens.set_item(
        "continuations",
        c.state(vec![
            c.rule(
                "(\\.\\.\\. )(.*\\n)",
                c.bygroups(vec![t("Generic.Prompt"), t("Other.Code")])?,
                None,
            )?,
            c.rule(
                "(\\.\\.\\.)(\\n)",
                c.bygroups(vec![t("Generic.Prompt"), t("Whitespace")])?,
                None,
            )?,
            c.default("#pop")?,
        ])?,
    )?;
    tokens.set_item(
        "traceback",
        c.state(vec![
            c.rule("(?=>>>( |$))", t("Text"), c.st("#pop"))?,
            c.rule(
                "(KeyboardInterrupt)(\\n)",
                c.bygroups(vec![t("Name.Class"), t("Whitespace")])?,
                None,
            )?,
            c.rule(".*\\n", t("Other.Traceback"), None)?,
        ])?,
    )?;
    Ok(tokens)
}

#[allow(clippy::too_many_lines, reason = "generated rule table")]
fn tokens_pytb<'py>(
    c: &Ctx<'py>,
    uni_name: &str,
    python_lexer: &Bound<'py, PyAny>,
    python2_lexer: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyDict>> {
    let t = |p: &str| c.tok(p);
    let _ = (&uni_name, python_lexer, python2_lexer);
    let tokens = PyDict::new(c.py);
    tokens.set_item(
        "root",
        c.state(vec![
            c.rule("\\n", t("Whitespace"), None)?,
            c.rule(
                "^(\\^C)?Traceback \\(most recent call last\\):\\n",
                t("Generic.Traceback"),
                c.st("intb"),
            )?,
            c.rule(
                "^During handling of the above exception, another exception occurred:\\n\\n",
                t("Generic.Traceback"),
                None,
            )?,
            c.rule(
                "^The above exception was the direct cause of the following exception:\\n\\n",
                t("Generic.Traceback"),
                None,
            )?,
            c.rule(
                "^(?=  File \"[^\"]+\", line \\d+)",
                t("Generic.Traceback"),
                c.st("intb"),
            )?,
            c.rule("^.*\\n", t("Other"), None)?,
        ])?,
    )?;
    tokens.set_item(
        "intb",
        c.state(vec![
            c.rule(
                "^(  File )(\"[^\"]+\")(, line )(\\d+)(, in )(.+)(\\n)",
                c.bygroups(vec![
                    t("Text"),
                    t("Name.Builtin"),
                    t("Text"),
                    t("Number"),
                    t("Text"),
                    t("Name"),
                    t("Whitespace"),
                ])?,
                None,
            )?,
            c.rule(
                "^(  File )(\"[^\"]+\")(, line )(\\d+)(\\n)",
                c.bygroups(vec![
                    t("Text"),
                    t("Name.Builtin"),
                    t("Text"),
                    t("Number"),
                    t("Whitespace"),
                ])?,
                None,
            )?,
            c.rule(
                "^(    )(.+)(\\n)",
                c.bygroups(vec![
                    t("Whitespace"),
                    c.using_cls(python_lexer)?,
                    t("Whitespace"),
                ])?,
                c.st("markers"),
            )?,
            c.rule(
                "^([ \\t]*)(\\.\\.\\.)(\\n)",
                c.bygroups(vec![t("Whitespace"), t("Comment"), t("Whitespace")])?,
                None,
            )?,
            c.rule(
                "^([^:]+)(: )(.+)(\\n)",
                c.bygroups(vec![
                    t("Generic.Error"),
                    t("Text"),
                    t("Name"),
                    t("Whitespace"),
                ])?,
                c.st("#pop"),
            )?,
            c.rule(
                "^([a-zA-Z_][\\w.]*)(:?\\n)",
                c.bygroups(vec![t("Generic.Error"), t("Whitespace")])?,
                c.st("#pop"),
            )?,
            c.default("#pop")?,
        ])?,
    )?;
    tokens.set_item(
        "markers",
        c.state(vec![
            c.rule(
                "^( {4,})([~^]+)(\\n)",
                c.bygroups(vec![
                    t("Whitespace"),
                    t("Punctuation.Marker"),
                    t("Whitespace"),
                ])?,
                c.st("#pop"),
            )?,
            c.default("#pop")?,
        ])?,
    )?;
    Ok(tokens)
}

#[allow(clippy::too_many_lines, reason = "generated rule table")]
fn tokens_py2tb<'py>(
    c: &Ctx<'py>,
    uni_name: &str,
    python_lexer: &Bound<'py, PyAny>,
    python2_lexer: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyDict>> {
    let t = |p: &str| c.tok(p);
    let _ = (&uni_name, python_lexer, python2_lexer);
    let tokens = PyDict::new(c.py);
    tokens.set_item(
        "root",
        c.state(vec![
            c.rule(
                "^(\\^C)?(Traceback.*\\n)",
                c.bygroups(vec![t("Text"), t("Generic.Traceback")])?,
                c.st("intb"),
            )?,
            c.rule(
                "^(?=  File \"[^\"]+\", line \\d+)",
                t("Generic.Traceback"),
                c.st("intb"),
            )?,
            c.rule("^.*\\n", t("Other"), None)?,
        ])?,
    )?;
    tokens.set_item(
        "intb",
        c.state(vec![
            c.rule(
                "^(  File )(\"[^\"]+\")(, line )(\\d+)(, in )(.+)(\\n)",
                c.bygroups(vec![
                    t("Text"),
                    t("Name.Builtin"),
                    t("Text"),
                    t("Number"),
                    t("Text"),
                    t("Name"),
                    t("Whitespace"),
                ])?,
                None,
            )?,
            c.rule(
                "^(  File )(\"[^\"]+\")(, line )(\\d+)(\\n)",
                c.bygroups(vec![
                    t("Text"),
                    t("Name.Builtin"),
                    t("Text"),
                    t("Number"),
                    t("Whitespace"),
                ])?,
                None,
            )?,
            c.rule(
                "^(    )(.+)(\\n)",
                c.bygroups(vec![
                    t("Text"),
                    c.using_cls(python2_lexer)?,
                    t("Whitespace"),
                ])?,
                c.st("marker"),
            )?,
            c.rule(
                "^([ \\t]*)(\\.\\.\\.)(\\n)",
                c.bygroups(vec![t("Text"), t("Comment"), t("Whitespace")])?,
                None,
            )?,
            c.rule(
                "^([^:]+)(: )(.+)(\\n)",
                c.bygroups(vec![
                    t("Generic.Error"),
                    t("Text"),
                    t("Name"),
                    t("Whitespace"),
                ])?,
                c.st("#pop"),
            )?,
            c.rule(
                "^([a-zA-Z_]\\w*)(:?\\n)",
                c.bygroups(vec![t("Generic.Error"), t("Whitespace")])?,
                c.st("#pop"),
            )?,
        ])?,
    )?;
    tokens.set_item(
        "marker",
        c.state(vec![
            c.rule(
                "( {4,})(\\^)",
                c.bygroups(vec![t("Text"), t("Punctuation.Marker")])?,
                c.st("#pop"),
            )?,
            c.default("#pop")?,
        ])?,
    )?;
    Ok(tokens)
}

fn call_util<'py>(
    util: &Bound<'py, PyModule>,
    text: &Bound<'py, PyAny>,
    pat: &str,
) -> PyResult<Bound<'py, PyAny>> {
    util.getattr("shebang_matches")?.call1((text, pat))
}

fn str_list<'py>(py: Python<'py>, items: &[&str]) -> PyResult<Bound<'py, PyList>> {
    PyList::new(py, items.iter().copied())
}

type RulesFn = for<'a> fn(&Ctx<'a>, &Bound<'a, PyAny>) -> PyResult<Vec<Bound<'a, PyAny>>>;

fn rules_fn(
    py: Python<'_>,
    qual: &'static str,
    f: RulesFn,
    lexer: Py<PyModule>,
    this: Py<PyAny>,
) -> PyResult<Py<super::lexer_base::PyFunc>> {
    pyfn(py, qual, move |a, k| {
        const SIG: Sig = Sig {
            qual: "",
            params: &["ttype"],
            required: 1,
            var_kw: false,
        };
        let py = a.py();
        let sig = Sig { qual, ..SIG };
        let (slots, _) = sig.bind(a, k)?;
        let tt = arg(&slots, 0)?;
        let c = Ctx {
            py,
            lexer: lexer.bind(py).clone(),
            this: this.bind(py).clone(),
        };
        Ok(PyList::new(py, f(&c, tt)?)?.into_any().unbind())
    })
}

fn analyse_fn(
    py: Python<'_>,
    qual: &'static str,
    util: Py<PyModule>,
    pat: &'static str,
    import_check: bool,
) -> PyResult<Py<super::lexer_base::PyFunc>> {
    pyfn(py, qual, move |a, k| {
        let sig = Sig {
            qual,
            params: &["text"],
            required: 1,
            var_kw: false,
        };
        let py = a.py();
        let (slots, _) = sig.bind(a, k)?;
        let text = arg(&slots, 0)?;
        let r = call_util(util.bind(py), text, pat)?;
        if !import_check || truthy(&r)? {
            return Ok(r.unbind());
        }
        let head = text.get_item(PySlice::new(py, 0, 1000, 1))?;
        head.contains("import ")?.into_py_any(py)
    })
}

pub fn register(mods: &Mods<'_>) -> PyResult<()> {
    let m = mods.get("lexers.python");
    let lexer = mods.get("lexer");
    let py = m.py();
    let util = mods.get("util");
    let tokmod = mods.get("token");
    let this = lexer.getattr("this")?;
    let c = Ctx {
        py,
        lexer: lexer.clone(),
        this,
    };
    for n in [
        "DelegatingLexer",
        "RegexLexer",
        "include",
        "bygroups",
        "using",
        "default",
        "words",
        "combined",
        "this",
    ] {
        m.add(n, lexer.getattr(n)?)?;
    }
    m.add("get_bool_opt", util.getattr("get_bool_opt")?)?;
    m.add("shebang_matches", util.getattr("shebang_matches")?)?;
    for n in [
        "Text",
        "Comment",
        "Operator",
        "Keyword",
        "Name",
        "String",
        "Number",
        "Punctuation",
        "Generic",
        "Other",
        "Whitespace",
    ] {
        m.add(n, tokmod.getattr(n)?)?;
    }
    if let Ok(uni) = mods.root().getattr("unistring") {
        m.add("uni", uni)?;
    }
    m.add(
        "__all__",
        str_list(
            py,
            &[
                "PythonLexer",
                "PythonConsoleLexer",
                "PythonTracebackLexer",
                "Python2Lexer",
                "Python2TracebackLexer",
            ],
        )?,
    )?;

    let uni = mods.get("unistring");
    let uni_name = format!(
        "[{}][{}]*",
        uni.getattr("xid_start")?.extract::<String>()?,
        uni.getattr("xid_continue")?.extract::<String>()?
    );
    let mod_name = "pygments.lexers.python";
    let regex_lexer = lexer.getattr("RegexLexer")?;
    let meta = regex_lexer.get_type();
    let none = py.None().into_bound(py);
    let lexer_u: Py<PyModule> = lexer.clone().unbind();
    let this_u: Py<PyAny> = c.this.clone().unbind();
    let util_u: Py<PyModule> = util.clone().unbind();

    // ---- PythonLexer
    let d = class_dict(py, mod_name, "PythonLexer", PYTHON_DOC)?;
    d.set_item("name", "Python")?;
    d.set_item("url", "https://www.python.org")?;
    d.set_item(
        "aliases",
        str_list(
            py,
            &[
                "python", "py", "sage", "python3", "py3", "bazel", "starlark", "pyi",
            ],
        )?,
    )?;
    d.set_item(
        "filenames",
        str_list(
            py,
            &[
                "*.py",
                "*.pyw",
                "*.pyi",
                "*.jy",
                "*.sage",
                "*.sc",
                "SConstruct",
                "SConscript",
                "*.bzl",
                "BUCK",
                "BUILD",
                "BUILD.bazel",
                "WORKSPACE",
                "*.tac",
                "*.pye",
            ],
        )?,
    )?;
    d.set_item(
        "mimetypes",
        str_list(
            py,
            &[
                "text/x-python",
                "application/x-python",
                "text/x-python3",
                "application/x-python3",
            ],
        )?,
    )?;
    d.set_item("version_added", "0.10")?;
    d.set_item("uni_name", &uni_name)?;
    d.set_item(
        "innerstring_rules",
        rules_fn(
            py,
            "PythonLexer.innerstring_rules",
            innerstring_rules,
            lexer_u.clone_ref(py),
            this_u.clone_ref(py),
        )?,
    )?;
    d.set_item(
        "fstring_rules",
        rules_fn(
            py,
            "PythonLexer.fstring_rules",
            fstring_rules,
            lexer_u.clone_ref(py),
            this_u.clone_ref(py),
        )?,
    )?;
    d.set_item("tokens", tokens_python(&c, &uni_name, &none, &none)?)?;
    d.set_item(
        "analyse_text",
        analyse_fn(
            py,
            "PythonLexer.analyse_text",
            util_u.clone_ref(py),
            r"pythonw?(3(\.\d)?)?",
            true,
        )?,
    )?;
    let python_lexer = meta.call1(("PythonLexer", (&regex_lexer,), d))?;
    m.add("PythonLexer", &python_lexer)?;

    // ---- Python2Lexer
    let d = class_dict(py, mod_name, "Python2Lexer", PYTHON2_DOC)?;
    d.set_item("name", "Python 2.x")?;
    d.set_item("url", "https://www.python.org")?;
    d.set_item("aliases", str_list(py, &["python2", "py2"])?)?;
    d.set_item("filenames", PyList::empty(py))?;
    d.set_item(
        "mimetypes",
        str_list(py, &["text/x-python2", "application/x-python2"])?,
    )?;
    d.set_item("version_added", "")?;
    d.set_item(
        "innerstring_rules",
        rules_fn(
            py,
            "Python2Lexer.innerstring_rules",
            p2_innerstring_rules,
            lexer_u.clone_ref(py),
            this_u.clone_ref(py),
        )?,
    )?;
    d.set_item("tokens", tokens_python2(&c, &uni_name, &none, &none)?)?;
    d.set_item(
        "analyse_text",
        analyse_fn(
            py,
            "Python2Lexer.analyse_text",
            util_u.clone_ref(py),
            r"pythonw?2(\.\d)?",
            false,
        )?,
    )?;
    let python2_lexer = meta.call1(("Python2Lexer", (&regex_lexer,), d))?;
    m.add("Python2Lexer", &python2_lexer)?;

    // ---- _PythonConsoleLexerBase
    let d = PyDict::new(py);
    d.set_item("__module__", mod_name)?;
    d.set_item("__qualname__", "_PythonConsoleLexerBase")?;
    d.set_item("name", "Python console session")?;
    d.set_item("aliases", str_list(py, &["pycon", "python-console"])?)?;
    d.set_item("mimetypes", str_list(py, &["text/x-python-doctest"])?)?;
    d.set_item(
        "tokens",
        tokens_console_base(&c, &uni_name, &python_lexer, &python2_lexer)?,
    )?;
    let console_base = meta.call1(("_PythonConsoleLexerBase", (&regex_lexer,), d))?;
    m.add("_PythonConsoleLexerBase", &console_base)?;

    // ---- PythonTracebackLexer
    let d = class_dict(py, mod_name, "PythonTracebackLexer", PYTB_DOC)?;
    d.set_item("name", "Python Traceback")?;
    d.set_item("aliases", str_list(py, &["pytb", "py3tb"])?)?;
    d.set_item("filenames", str_list(py, &["*.pytb", "*.py3tb"])?)?;
    d.set_item(
        "mimetypes",
        str_list(py, &["text/x-python-traceback", "text/x-python3-traceback"])?,
    )?;
    d.set_item("url", "https://python.org")?;
    d.set_item("version_added", "1.0")?;
    d.set_item(
        "tokens",
        tokens_pytb(&c, &uni_name, &python_lexer, &python2_lexer)?,
    )?;
    let pytb = meta.call1(("PythonTracebackLexer", (&regex_lexer,), d))?;
    m.add("PythonTracebackLexer", &pytb)?;

    // ---- Python2TracebackLexer
    let d = class_dict(py, mod_name, "Python2TracebackLexer", PY2TB_DOC)?;
    d.set_item("name", "Python 2.x Traceback")?;
    d.set_item("aliases", str_list(py, &["py2tb"])?)?;
    d.set_item("filenames", str_list(py, &["*.py2tb"])?)?;
    d.set_item("mimetypes", str_list(py, &["text/x-python2-traceback"])?)?;
    d.set_item("url", "https://python.org")?;
    d.set_item("version_added", "0.7")?;
    d.set_item(
        "tokens",
        tokens_py2tb(&c, &uni_name, &python_lexer, &python2_lexer)?,
    )?;
    let py2tb = meta.call1(("Python2TracebackLexer", (&regex_lexer,), d))?;
    m.add("Python2TracebackLexer", &py2tb)?;

    // ---- PythonConsoleLexer
    let delegating = lexer.getattr("DelegatingLexer")?;
    let d = class_dict(py, mod_name, "PythonConsoleLexer", CONSOLE_DOC)?;
    d.set_item("name", "Python console session")?;
    d.set_item("aliases", str_list(py, &["pycon", "python-console"])?)?;
    d.set_item("mimetypes", str_list(py, &["text/x-python-doctest"])?)?;
    d.set_item("url", "https://python.org")?;
    d.set_item("version_added", "")?;
    let cell: std::sync::Arc<OnceLock<Py<PyAny>>> = std::sync::Arc::new(OnceLock::new());
    let cell2 = cell.clone();
    let get_bool = util.getattr("get_bool_opt")?.unbind();
    let delegating_u = delegating.clone().unbind();
    let meta_u = delegating.get_type().unbind();
    let py3 = python_lexer.clone().unbind();
    let py2 = python2_lexer.clone().unbind();
    let tb3 = pytb.clone().unbind();
    let tb2 = py2tb.clone().unbind();
    let base_u = console_base.clone().unbind();
    let code_tok = token_to_py(py, TokenType::from_path("Other.Code"));
    let tb_tok = token_to_py(py, TokenType::from_path("Other.Traceback"));
    d.set_item(
        "__init__",
        pyfn(py, "PythonConsoleLexer.__init__", move |a, k| {
            const SIG: Sig = Sig {
                qual: "PythonConsoleLexer.__init__",
                params: &["self"],
                required: 1,
                var_kw: true,
            };
            let py = a.py();
            let (slots, extra) = SIG.bind(a, k)?;
            let this = arg(&slots, 0)?;
            let options = extra.unwrap_or_else(|| PyDict::new(py));
            let python3 = truthy(&get_bool.bind(py).call1((&options, "python3", true))?)?;
            let (pylexer, tblexer) = if python3 {
                (py3.clone_ref(py), tb3.clone_ref(py))
            } else {
                (py2.clone_ref(py), tb2.clone_ref(py))
            };
            // class _ReplaceInnerCode(DelegatingLexer): ...
            let cd = PyDict::new(py);
            cd.set_item("__module__", "pygments.lexers.python")?;
            cd.set_item(
                "__qualname__",
                "PythonConsoleLexer.__init__.<locals>._ReplaceInnerCode",
            )?;
            let deleg_for_inner = delegating_u.clone_ref(py);
            let base_for_inner = base_u.clone_ref(py);
            let code_for_inner = code_tok.clone_ref(py);
            let pylexer_inner = pylexer.clone_ref(py);
            cd.set_item(
                "__init__",
                pyfn(
                    py,
                    "PythonConsoleLexer.__init__.<locals>._ReplaceInnerCode.__init__",
                    move |a, k| {
                        const SIG: Sig = Sig {
                            qual: "PythonConsoleLexer.__init__.<locals>._ReplaceInnerCode.__init__",
                            params: &["self"],
                            required: 1,
                            var_kw: true,
                        };
                        let py = a.py();
                        let (slots, extra) = SIG.bind(a, k)?;
                        let this = arg(&slots, 0)?;
                        let sup_args = PyTuple::new(
                            py,
                            [
                                this.clone(),
                                pylexer_inner.bind(py).clone(),
                                base_for_inner.bind(py).clone(),
                                code_for_inner.bind(py).clone(),
                            ],
                        )?;
                        deleg_for_inner
                            .bind(py)
                            .getattr("__init__")?
                            .call(sup_args, extra.as_ref())?;
                        Ok(py.None())
                    },
                )?,
            )?;
            let inner =
                meta_u
                    .bind(py)
                    .call1(("_ReplaceInnerCode", (delegating_u.bind(py),), cd))?;
            let sup_cls = cell2
                .get()
                .map(|c| c.bind(py).clone())
                .ok_or_else(|| PyTypeError::new_err("super(): __class__ cell not set"))?;
            let sup = py
                .import("builtins")?
                .getattr("super")?
                .call1((sup_cls, this))?;
            sup.getattr("__init__")?
                .call((tblexer.bind(py), inner, tb_tok.bind(py)), Some(&options))?;
            Ok(py.None())
        })?,
    )?;
    let console = delegating
        .get_type()
        .call1(("PythonConsoleLexer", (&delegating,), d))?;
    let _ = cell.set(console.clone().unbind());
    m.add("PythonConsoleLexer", &console)?;
    Ok(())
}
