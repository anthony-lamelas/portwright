//! Python layer of plan task `lexers_c`: `pygments.lexers.c_cpp` (`CFamilyLexer`, `CLexer`).
//!
//! The rule tables are built as ordinary Python `tokens` dicts out of the objects of
//! `pygments.lexer`, so that user subclasses can extend them; matching is done by the
//! `lexer_regex` machinery.

use std::sync::Arc;

use num_bigint::BigInt;
use pc_re_port_core::api::compile_cached;
use pc_re_port_core::matching::Mode;
use pc_re_port_core::{Match as CoreMatch, Value};
use pyo3::exceptions::{PyStopIteration, PyTypeError};
use pyo3::prelude::*;
use pyo3::types::{PyAny, PyDict, PyList, PySet, PyString, PyTuple};
use pyo3::IntoPyObjectExt;

use super::core_misc::{pystr_to_vec, token_to_py};
use super::lexer_base::{arg, class_dict, make_gen, pyfn, Sig};
use crate::Mods;
use pygments_port_core::token::TokenType;

const CFAMILY_DOC: &str = r####"
    For C family source code.  This is used as a base class to avoid repetitious
    definitions.
    "####;

const CLEXER_DOC: &str = r####"
    For C source code with preprocessor directives.

    Additional options accepted:

    `stdlibhighlighting`
        Highlight common types found in the C/C++ standard library (e.g. `size_t`).
        (default: ``True``).

    `c99highlighting`
        Highlight common types found in the C99 standard library (e.g. `int8_t`).
        Actually, this includes all fixed-width integer types.
        (default: ``True``).

    `c11highlighting`
        Highlight atomic types found in the C11 standard library (e.g. `atomic_bool`).
        (default: ``True``).

    `platformhighlighting`
        Highlight common types found in the platform SDK headers (e.g. `clockid_t` on Linux).
        (default: ``True``).
    "####;

const STDLIB_TYPES: &[&str] = &[
    "size_t",
    "ssize_t",
    "off_t",
    "wchar_t",
    "ptrdiff_t",
    "sig_atomic_t",
    "fpos_t",
    "clock_t",
    "time_t",
    "va_list",
    "jmp_buf",
    "FILE",
    "DIR",
    "div_t",
    "ldiv_t",
    "mbstate_t",
    "wctrans_t",
    "wint_t",
    "wctype_t",
    "byte",
];
const C99_TYPES: &[&str] = &[
    "int8_t",
    "int16_t",
    "int32_t",
    "int64_t",
    "uint8_t",
    "uint16_t",
    "uint32_t",
    "uint64_t",
    "int_least8_t",
    "int_least16_t",
    "int_least32_t",
    "int_least64_t",
    "uint_least8_t",
    "uint_least16_t",
    "uint_least32_t",
    "uint_least64_t",
    "int_fast8_t",
    "int_fast16_t",
    "int_fast32_t",
    "int_fast64_t",
    "uint_fast8_t",
    "uint_fast16_t",
    "uint_fast32_t",
    "uint_fast64_t",
    "intptr_t",
    "uintptr_t",
    "intmax_t",
    "uintmax_t",
];
const LINUX_TYPES: &[&str] = &[
    "clockid_t",
    "cpu_set_t",
    "cpumask_t",
    "dev_t",
    "gid_t",
    "id_t",
    "ino_t",
    "key_t",
    "mode_t",
    "nfds_t",
    "pid_t",
    "rlim_t",
    "sig_t",
    "sighandler_t",
    "siginfo_t",
    "sigset_t",
    "sigval_t",
    "socklen_t",
    "timer_t",
    "uid_t",
];
const C11_TYPES: &[&str] = &[
    "atomic_bool",
    "atomic_char",
    "atomic_schar",
    "atomic_uchar",
    "atomic_short",
    "atomic_ushort",
    "atomic_int",
    "atomic_uint",
    "atomic_long",
    "atomic_ulong",
    "atomic_llong",
    "atomic_ullong",
    "atomic_char16_t",
    "atomic_char32_t",
    "atomic_wchar_t",
    "atomic_int_least8_t",
    "atomic_uint_least8_t",
    "atomic_int_least16_t",
    "atomic_uint_least16_t",
    "atomic_int_least32_t",
    "atomic_uint_least32_t",
    "atomic_int_least64_t",
    "atomic_uint_least64_t",
    "atomic_int_fast8_t",
    "atomic_uint_fast8_t",
    "atomic_int_fast16_t",
    "atomic_uint_fast16_t",
    "atomic_int_fast32_t",
    "atomic_uint_fast32_t",
    "atomic_int_fast64_t",
    "atomic_uint_fast64_t",
    "atomic_intptr_t",
    "atomic_uintptr_t",
    "atomic_size_t",
    "atomic_ptrdiff_t",
    "atomic_intmax_t",
    "atomic_uintmax_t",
];

const WS1: &str = r"\s*(?:/[*].*?[*]/\s*)?";
const HEXPART: &str = r"[0-9a-fA-F]('?[0-9a-fA-F])*";
const DECPART: &str = r"\d('?\d)*";
const INTSUFFIX: &str = r"(([uU]?[zZ])|([zZ][uU])|([uU][lL]{0,2})|([lL]{1,2}[uU]?))?";
const IDENT: &str = r"(?!\d)(?:[\w$]|\\u[0-9a-fA-F]{4}|\\U[0-9a-fA-F]{8})+";
const NS_IDENT: &str = r"(?!\d)(?:[\w$]|\\u[0-9a-fA-F]{4}|\\U[0-9a-fA-F]{8}|::)+";
const COMMENT_SINGLE: &str = r"//(?:.|(?<=\\)\n)*\n";
const COMMENT_MULTI: &str = r"/(?:\\\n)?[*](?:[^*]|[*](?!(?:\\\n)?/))*[*](?:\\\n)?/";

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

    fn using_this(&self, state: Option<&str>) -> PyResult<Bound<'py, PyAny>> {
        let kw = PyDict::new(self.py);
        if let Some(s) = state {
            kw.set_item("state", s)?;
        }
        self.lexer.getattr("using")?.call((&self.this,), Some(&kw))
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
        state: Option<&str>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let pat = pat.into_bound_py_any(self.py)?;
        let t = match state {
            Some(s) => PyTuple::new(self.py, [pat, action, PyString::new(self.py, s).into_any()])?,
            None => PyTuple::new(self.py, [pat, action])?,
        };
        Ok(t.into_any())
    }

    fn state(&self, rules: Vec<Bound<'py, PyAny>>) -> PyResult<Bound<'py, PyAny>> {
        Ok(PyList::new(self.py, rules)?.into_any())
    }
}

fn string_set<'py>(py: Python<'py>, items: &[&str]) -> PyResult<Bound<'py, PySet>> {
    PySet::new(py, items.iter().copied())
}

fn build_tokens<'py>(c: &Ctx<'py>) -> PyResult<Bound<'py, PyDict>> {
    let t = |p: &str| c.tok(p);
    let comment_pre = t("Comment.Preproc");
    let ws_tok = t("Text.Whitespace");
    let text = t("Text");
    let punct = t("Punctuation");
    let ut = || c.using_this(None);
    let tokens = PyDict::new(c.py);

    // whitespace
    let whitespace = c.state(vec![
        c.rule(r"^#if\s+0", comment_pre.clone(), Some("if0"))?,
        c.rule("^#", comment_pre.clone(), Some("macro"))?,
        c.rule(
            format!(r"^({WS1})(#if\s+0)"),
            c.bygroups(vec![ut()?, comment_pre.clone()])?,
            Some("if0"),
        )?,
        c.rule(
            format!(r"^({WS1})(#)"),
            c.bygroups(vec![ut()?, comment_pre.clone()])?,
            Some("macro"),
        )?,
        c.rule(
            format!(r"(^[ \t]*)(?!(?:public|private|protected|default)\b)({IDENT})(\s*)(:)(?!:)"),
            c.bygroups(vec![
                ws_tok.clone(),
                t("Name.Label"),
                ws_tok.clone(),
                punct.clone(),
            ])?,
            None,
        )?,
        c.rule(r"\n", ws_tok.clone(), None)?,
        c.rule(r"[^\S\n]+", ws_tok.clone(), None)?,
        c.rule(r"\\\n", text.clone(), None)?,
        c.rule(COMMENT_SINGLE, t("Comment.Single"), None)?,
        c.rule(COMMENT_MULTI, t("Comment.Multiline"), None)?,
        c.rule(r"/(\\\n)?[*][\w\W]*", t("Comment.Multiline"), None)?,
    ])?;
    tokens.set_item("whitespace", whitespace)?;

    // statements
    let statements = c.state(vec![
        c.inc("keywords")?,
        c.inc("types")?,
        c.rule(
            r#"([LuU]|u8)?(")"#,
            c.bygroups(vec![t("String.Affix"), t("String")])?,
            Some("string"),
        )?,
        c.rule(
            r"([LuU]|u8)?(')(\\.|\\[0-7]{1,3}|\\x[a-fA-F0-9]{1,2}|[^\\\'\n])(')",
            c.bygroups(vec![
                t("String.Affix"),
                t("String.Char"),
                t("String.Char"),
                t("String.Char"),
            ])?,
            None,
        )?,
        c.rule(
            format!(r"0[xX]({HEXPART}\.{HEXPART}|\.{HEXPART}|{HEXPART})[pP][+-]?{HEXPART}[lL]?"),
            t("Number.Float"),
            None,
        )?,
        c.rule(
            format!(r"(-)?({DECPART}\.{DECPART}|\.{DECPART}|{DECPART})[eE][+-]?{DECPART}[fFlL]?"),
            t("Number.Float"),
            None,
        )?,
        c.rule(
            format!(r"(-)?(({DECPART}\.({DECPART})?|\.{DECPART})[fFlL]?)|({DECPART}[fFlL])"),
            t("Number.Float"),
            None,
        )?,
        c.rule(
            format!(r"(-)?0[xX]{HEXPART}{INTSUFFIX}"),
            t("Number.Hex"),
            None,
        )?,
        c.rule(
            format!(r"(-)?0[bB][01]('?[01])*{INTSUFFIX}"),
            t("Number.Bin"),
            None,
        )?,
        c.rule(
            format!(r"(-)?0('?[0-7])+{INTSUFFIX}"),
            t("Number.Oct"),
            None,
        )?,
        c.rule(
            format!(r"(-)?{DECPART}{INTSUFFIX}"),
            t("Number.Integer"),
            None,
        )?,
        c.rule(r"[~!%^&*+=|?:<>/-]", t("Operator"), None)?,
        c.rule(r"[()\[\],.]", punct.clone(), None)?,
        c.rule(r"(true|false|NULL|nullptr)\b", t("Name.Builtin"), None)?,
        c.rule(IDENT, t("Name"), None)?,
    ])?;
    tokens.set_item("statements", statements)?;

    // types
    let types = c.state(vec![
        c.rule(
            c.words(&["int8", "int16", "int32", "int64", "wchar_t"], "__", r"\b")?,
            t("Keyword.Reserved"),
            None,
        )?,
        c.rule(
            c.words(
                &[
                    "bool", "int", "long", "float", "short", "double", "char", "unsigned",
                    "signed", "void", "_BitInt", "__int128",
                ],
                "",
                r"\b",
            )?,
            t("Keyword.Type"),
            None,
        )?,
    ])?;
    tokens.set_item("types", types)?;

    // keywords
    let keywords = c.state(vec![
        c.rule(
            r"(struct|union)(\s+)",
            c.bygroups(vec![t("Keyword"), ws_tok.clone()])?,
            Some("classname"),
        )?,
        c.rule(r"case\b", t("Keyword"), Some("case-value"))?,
        c.rule(
            c.words(
                &[
                    "asm",
                    "auto",
                    "break",
                    "const",
                    "constexpr",
                    "continue",
                    "countof",
                    "default",
                    "defer",
                    "do",
                    "else",
                    "enum",
                    "extern",
                    "for",
                    "goto",
                    "if",
                    "register",
                    "restricted",
                    "return",
                    "sizeof",
                    "struct",
                    "static",
                    "switch",
                    "typedef",
                    "typeof",
                    "typeof_unqual",
                    "volatile",
                    "while",
                    "union",
                    "thread_local",
                    "alignas",
                    "alignof",
                    "static_assert",
                    "_Pragma",
                    "fortran",
                ],
                "",
                r"\b",
            )?,
            t("Keyword"),
            None,
        )?,
        c.rule(
            c.words(
                &[
                    "inline", "_inline", "__inline", "naked", "restrict", "thread",
                ],
                "",
                r"\b",
            )?,
            t("Keyword.Reserved"),
            None,
        )?,
        c.rule(r"(__m(128i|128d|128|64))\b", t("Keyword.Reserved"), None)?,
        c.rule(
            c.words(
                &[
                    "asm",
                    "based",
                    "except",
                    "stdcall",
                    "cdecl",
                    "fastcall",
                    "declspec",
                    "finally",
                    "try",
                    "leave",
                    "w64",
                    "unaligned",
                    "raise",
                    "noop",
                    "identifier",
                    "forceinline",
                    "assume",
                    "null",
                ],
                "__",
                r"\b",
            )?,
            t("Keyword.Reserved"),
            None,
        )?,
    ])?;
    tokens.set_item("keywords", keywords)?;

    // root
    let possible_comments = format!(r"\s*(?:(?:(?:{COMMENT_SINGLE})|(?:{COMMENT_MULTI}))\s*)*");
    let pc = &possible_comments;
    let groups = |c: &Ctx<'py>| -> PyResult<Bound<'py, PyAny>> {
        c.bygroups(vec![
            c.using_this(None)?,
            c.using_this(Some("whitespace"))?,
            c.tok("Name.Function"),
            c.using_this(Some("whitespace"))?,
            c.using_this(None)?,
            c.using_this(Some("whitespace"))?,
            c.using_this(None)?,
            c.tok("Punctuation"),
        ])
    };
    let root = c.state(vec![
        c.inc("whitespace")?,
        c.inc("keywords")?,
        c.rule(
            format!(
                r#"({NS_IDENT}(?:[&*\s])+)({pc})({NS_IDENT})({pc})(\([^;"\')]*?\))({pc})([^;{{/"\']*)(\{{)"#
            ),
            groups(c)?,
            Some("function"),
        )?,
        c.rule(
            format!(
                r#"({NS_IDENT}(?:[&*\s])+)({pc})({NS_IDENT})({pc})(\([^;"\')]*?\))({pc})([^;/"\']*)(;)"#
            ),
            groups(c)?,
            None,
        )?,
        c.inc("types")?,
        c.lexer.getattr("default")?.call1(("statement",))?,
    ])?;
    tokens.set_item("root", root)?;

    tokens.set_item(
        "statement",
        c.state(vec![
            c.inc("whitespace")?,
            c.inc("statements")?,
            c.rule(r"\}", punct.clone(), None)?,
            c.rule(r"[{;]", punct.clone(), Some("#pop"))?,
        ])?,
    )?;
    tokens.set_item(
        "function",
        c.state(vec![
            c.inc("whitespace")?,
            c.inc("statements")?,
            c.rule(";", punct.clone(), None)?,
            c.rule(r"\{", punct.clone(), Some("#push"))?,
            c.rule(r"\}", punct.clone(), Some("#pop"))?,
        ])?,
    )?;
    tokens.set_item(
        "string",
        c.state(vec![
            c.rule(r#"""#, t("String"), Some("#pop"))?,
            c.rule(
                r#"\\([\\abfnrtv"\']|x[a-fA-F0-9]{2,4}|u[a-fA-F0-9]{4}|U[a-fA-F0-9]{8}|[0-7]{1,3})"#,
                t("String.Escape"),
                None,
            )?,
            c.rule(r#"[^\\"\n]+"#, t("String"), None)?,
            c.rule(r"\\\n", t("String"), None)?,
            c.rule(r"\\", t("String"), None)?,
        ])?,
    )?;
    tokens.set_item(
        "macro",
        c.state(vec![
            c.rule(
                format!(
                    r#"({WS1})(include)({WS1})("[^"]+"|<[^>]+>)([^\S\n]*)([^/\n]*/[*][\s\S]*?[*]/)"#
                ),
                c.bygroups(vec![
                    ut()?,
                    comment_pre.clone(),
                    ut()?,
                    t("Comment.PreprocFile"),
                    ut()?,
                    t("Comment.Multiline"),
                ])?,
                None,
            )?,
            c.rule(
                format!(r#"({WS1})(include)({WS1})("[^"]+"|<[^>]+>)([^\S\n]*)([^\n]*)"#),
                c.bygroups(vec![
                    ut()?,
                    comment_pre.clone(),
                    ut()?,
                    t("Comment.PreprocFile"),
                    ut()?,
                    t("Comment.Single"),
                ])?,
                None,
            )?,
            c.rule(r"[^/\n]+", comment_pre.clone(), None)?,
            c.rule(r"/[*][\s\S]*?[*]/", t("Comment.Multiline"), None)?,
            c.rule(r"//.*?\n", t("Comment.Single"), Some("#pop"))?,
            c.rule("/", comment_pre.clone(), None)?,
            c.rule(r"(?<=\\)\n", comment_pre.clone(), None)?,
            c.rule(r"\n", comment_pre.clone(), Some("#pop"))?,
        ])?,
    )?;
    tokens.set_item(
        "if0",
        c.state(vec![
            c.rule(r"^\s*#if.*?(?<!\\)\n", comment_pre.clone(), Some("#push"))?,
            c.rule(r"^\s*#el(?:se|if).*\n", comment_pre.clone(), Some("#pop"))?,
            c.rule(r"^\s*#endif.*?(?<!\\)\n", comment_pre.clone(), Some("#pop"))?,
            c.rule(r".*?\n", t("Comment"), None)?,
        ])?,
    )?;
    tokens.set_item(
        "classname",
        c.state(vec![
            c.inc("whitespace")?,
            c.rule(r"\[\[(?=[^\[\]]*\]\])", punct.clone(), Some("attribute"))?,
            c.rule(IDENT, t("Name.Class"), Some("#pop"))?,
            c.rule(r"\s*(?=>)", text.clone(), Some("#pop"))?,
            c.lexer.getattr("default")?.call1(("#pop",))?,
        ])?,
    )?;
    tokens.set_item(
        "case-value",
        c.state(vec![
            c.rule(r"(?<!:)(:)(?!:)", punct.clone(), Some("#pop"))?,
            c.rule(IDENT, t("Name.Constant"), None)?,
            c.inc("whitespace")?,
            c.inc("statements")?,
        ])?,
    )?;
    tokens.set_item(
        "attribute",
        c.state(vec![
            c.rule(r"\]\]", punct.clone(), Some("#pop"))?,
            c.rule(IDENT, t("Name.Attribute"), None)?,
            c.rule(r"\(", punct.clone(), Some("attribute-args"))?,
            c.rule("::", punct.clone(), None)?,
            c.rule(",", punct.clone(), None)?,
            c.inc("whitespace")?,
        ])?,
    )?;
    tokens.set_item(
        "attribute-args",
        c.state(vec![
            c.rule(r"\)", punct.clone(), Some("#pop"))?,
            c.rule(r"\(", punct.clone(), Some("#push"))?,
            c.inc("statements")?,
        ])?,
    )?;
    Ok(tokens)
}

fn build_c_tokens<'py>(c: &Ctx<'py>) -> PyResult<Bound<'py, PyDict>> {
    let inherit = c.lexer.getattr("inherit")?;
    let tokens = PyDict::new(c.py);
    tokens.set_item(
        "statements",
        c.state(vec![
            c.rule(
                r"\[\[(?=[^\[\]]*\]\])",
                c.tok("Punctuation"),
                Some("attribute"),
            )?,
            inherit.clone(),
        ])?,
    )?;
    tokens.set_item(
        "keywords",
        c.state(vec![
            c.rule(
                c.words(
                    &[
                        "_Alignas",
                        "_Alignof",
                        "_Noreturn",
                        "_Countof",
                        "_Generic",
                        "_Thread_local",
                        "_Static_assert",
                        "_Imaginary",
                        "noreturn",
                        "imaginary",
                        "complex",
                    ],
                    "",
                    r"\b",
                )?,
                c.tok("Keyword"),
                None,
            )?,
            inherit.clone(),
        ])?,
    )?;
    tokens.set_item(
        "types",
        c.state(vec![
            c.rule(
                c.words(
                    &[
                        "_Bool",
                        "_Complex",
                        "_Atomic",
                        "_Decimal32",
                        "_Decimal64",
                        "_Decimal128",
                    ],
                    "",
                    r"\b",
                )?,
                c.tok("Keyword.Type"),
                None,
            )?,
            inherit,
        ])?,
    )?;
    Ok(tokens)
}

fn tuple_arg<'py>(py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
    Ok(PyTuple::new(py, ["root"])?.into_any())
}

/// `re.search(pattern, text, re.MULTILINE)` truthiness; `text` must be a `str`.
fn search_multiline(text: &Bound<'_, PyAny>, pattern: &str) -> PyResult<bool> {
    if !text.is_instance_of::<PyString>() {
        return Err(PyTypeError::new_err(format!(
            "expected string or bytes-like object, got '{}'",
            super::lexer_base::type_name(text)
        )));
    }
    let src: Vec<u32> = pattern.chars().map(u32::from).collect();
    let pat = compile_cached(&src, &Value::Int(BigInt::from(8)))
        .map_err(|e| super::util::compile_err(text.py(), e))?;
    let arc: Arc<[u32]> = Arc::from(pystr_to_vec(text)?);
    let found = CoreMatch::run(&pat, &arc, 0, arc.len(), Mode::Search)
        .map_err(|e| super::util::compile_err(text.py(), e))?;
    Ok(found.is_some())
}

pub fn register(mods: &Mods<'_>) -> PyResult<()> {
    let m = mods.get("lexers.c_cpp");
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

    // names imported by the original module
    for n in [
        "RegexLexer",
        "include",
        "bygroups",
        "using",
        "this",
        "inherit",
        "default",
        "words",
    ] {
        m.add(n, lexer.getattr(n)?)?;
    }
    m.add("get_bool_opt", util.getattr("get_bool_opt")?)?;
    for n in [
        "Text",
        "Comment",
        "Operator",
        "Keyword",
        "Name",
        "String",
        "Number",
        "Punctuation",
        "Whitespace",
    ] {
        m.add(n, tokmod.getattr(n)?)?;
    }
    m.add("__all__", PyList::new(py, ["CLexer"])?)?;

    let mod_name = "pygments.lexers.c_cpp";
    let regex_lexer = lexer.getattr("RegexLexer")?;
    let meta = regex_lexer.get_type();

    // ---- CFamilyLexer
    let d = class_dict(py, mod_name, "CFamilyLexer", CFAMILY_DOC)?;
    d.set_item("_ws1", WS1)?;
    d.set_item("_hexpart", HEXPART)?;
    d.set_item("_decpart", DECPART)?;
    d.set_item("_intsuffix", INTSUFFIX)?;
    d.set_item("_ident", IDENT)?;
    d.set_item("_namespaced_ident", NS_IDENT)?;
    d.set_item("_comment_single", COMMENT_SINGLE)?;
    d.set_item("_comment_multiline", COMMENT_MULTI)?;
    d.set_item(
        "_possible_comments",
        format!(r"\s*(?:(?:(?:{COMMENT_SINGLE})|(?:{COMMENT_MULTI}))\s*)*"),
    )?;
    d.set_item("tokens", build_tokens(&c)?)?;
    d.set_item("stdlib_types", string_set(py, STDLIB_TYPES)?)?;
    d.set_item("c99_types", string_set(py, C99_TYPES)?)?;
    d.set_item("linux_types", string_set(py, LINUX_TYPES)?)?;
    d.set_item("c11_atomic_types", string_set(py, C11_TYPES)?)?;

    let get_bool = util.getattr("get_bool_opt")?.unbind();
    let rl = regex_lexer.clone().unbind();
    d.set_item(
        "__init__",
        pyfn(py, "CFamilyLexer.__init__", move |a, k| {
            const SIG: Sig = Sig {
                qual: "CFamilyLexer.__init__",
                params: &["self"],
                required: 1,
                var_kw: true,
            };
            let py = a.py();
            let (slots, extra) = SIG.bind(a, k)?;
            let this = arg(&slots, 0)?;
            let options = extra.unwrap_or_else(|| PyDict::new(py));
            for name in [
                "stdlibhighlighting",
                "c99highlighting",
                "c11highlighting",
                "platformhighlighting",
            ] {
                let v = get_bool.bind(py).call1((&options, name, true))?;
                this.setattr(name, v)?;
            }
            rl.bind(py)
                .getattr("__init__")?
                .call((this,), Some(&options))?;
            Ok(py.None())
        })?,
    )?;

    let rl = regex_lexer.clone().unbind();
    let name_tok = token_to_py(py, TokenType::from_path("Name"));
    let kw_type = token_to_py(py, TokenType::from_path("Keyword.Type"));
    d.set_item(
        "get_tokens_unprocessed",
        pyfn(py, "CFamilyLexer.get_tokens_unprocessed", move |a, k| {
            const SIG: Sig = Sig {
                qual: "CFamilyLexer.get_tokens_unprocessed",
                params: &["self", "text", "stack"],
                required: 2,
                var_kw: false,
            };
            let py = a.py();
            let (slots, _) = SIG.bind(a, k)?;
            let this = arg(&slots, 0)?.clone().unbind();
            let text = arg(&slots, 1)?.clone();
            let stack = match slots.get(2).and_then(Option::as_ref) {
                Some(s) => s.clone(),
                None => tuple_arg(py)?,
            };
            let name_tok = name_tok.clone_ref(py);
            let kw_type = kw_type.clone_ref(py);
            let rl = rl.clone_ref(py);
            let text = text.unbind();
            let stack = stack.unbind();
            let mut inner: Option<Py<PyAny>> = None;
            make_gen(py, move |py| {
                if inner.is_none() {
                    let it = rl.bind(py).getattr("get_tokens_unprocessed")?.call1((
                        this.bind(py),
                        text.bind(py),
                        stack.bind(py),
                    ))?;
                    inner = Some(it.call_method0("__iter__")?.unbind());
                }
                let Some(it) = inner.as_ref() else {
                    return Ok(None);
                };
                let item = match it.bind(py).call_method0("__next__") {
                    Ok(v) => v,
                    Err(e) if e.is_instance_of::<PyStopIteration>(py) => return Ok(None),
                    Err(e) => return Err(e),
                };
                let [index, mut token, value] = super::lexer_base::unpack3(&item)?;
                let this = this.bind(py);
                if token.is(name_tok.bind(py)) {
                    let checks = [
                        ("stdlibhighlighting", "stdlib_types"),
                        ("c99highlighting", "c99_types"),
                        ("c11highlighting", "c11_atomic_types"),
                        ("platformhighlighting", "linux_types"),
                    ];
                    for (flag, set) in checks {
                        if super::lexer_base::truthy(&this.getattr(flag)?)?
                            && this.getattr(set)?.contains(&value)?
                        {
                            token = kw_type.bind(py).clone();
                            break;
                        }
                    }
                }
                Ok(Some(
                    PyTuple::new(py, [index, token, value])?.into_any().unbind(),
                ))
            })
        })?,
    )?;
    let cfamily = meta.call1(("CFamilyLexer", (&regex_lexer,), d))?;
    m.add("CFamilyLexer", &cfamily)?;

    // ---- CLexer
    let d = class_dict(py, mod_name, "CLexer", CLEXER_DOC)?;
    d.set_item("name", "C")?;
    d.set_item("aliases", PyList::new(py, ["c"])?)?;
    d.set_item(
        "filenames",
        PyList::new(py, ["*.c", "*.h", "*.idc", "*.x[bp]m"])?,
    )?;
    d.set_item(
        "mimetypes",
        PyList::new(
            py,
            [
                "text/x-chdr",
                "text/x-csrc",
                "image/x-xbitmap",
                "image/x-xpixmap",
            ],
        )?,
    )?;
    d.set_item(
        "url",
        "https://en.wikipedia.org/wiki/C_(programming_language)",
    )?;
    d.set_item("version_added", "")?;
    d.set_item("priority", 0.1)?;
    d.set_item("tokens", build_c_tokens(&c)?)?;
    d.set_item(
        "analyse_text",
        pyfn(py, "CLexer.analyse_text", |a, k| {
            const SIG: Sig = Sig {
                qual: "CLexer.analyse_text",
                params: &["text"],
                required: 1,
                var_kw: false,
            };
            let py = a.py();
            let (slots, _) = SIG.bind(a, k)?;
            let text = arg(&slots, 0)?;
            if search_multiline(text, r#"^\s*#include [<"]"#)?
                || search_multiline(text, r"^\s*#ifn?def ")?
            {
                return Ok(0.1f64.into_pyobject(py)?.into_any().unbind());
            }
            Ok(py.None())
        })?,
    )?;
    let clexer = meta.call1(("CLexer", (&cfamily,), d))?;
    m.add("CLexer", clexer)?;
    Ok(())
}
