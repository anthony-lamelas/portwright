//! Python layer of plan task `lexers_web`: `pygments.lexers.css`, `.javascript`, `.html`
//! and `.markup`.
//!
//! The rule tables are built as ordinary Python `tokens` dicts out of the objects of
//! `pygments.lexer`, so that user subclasses can extend them; matching is done by the
//! `lexer_regex` machinery.

use pyo3::exceptions::PyStopIteration;
use pyo3::prelude::*;
use pyo3::types::{PyAny, PyDict, PyList, PyString, PyTuple};
use pyo3::IntoPyObjectExt;

use super::core_misc::token_to_py;
use super::lexer_base::{arg, class_dict, make_gen, pyfn, truthy, Sig};
use crate::Mods;
use pygments_port_core::token::TokenType;

#[path = "lexers_web_data.rs"]
mod data;

const CSS_DOC: &str = "\n    For CSS (Cascading Style Sheets).\n    ";
const JS_DOC: &str = "\n    For JavaScript source code.\n    ";
const HTML_DOC: &str = "\n    For HTML 4 and XHTML 1 markup. Nested JavaScript and CSS is highlighted\n    by the appropriate lexer.\n    ";
const MD_DOC: &str = "\n    For Markdown markup.\n    ";
const SHIFT_DOC: &str = "Re-base token indices yielded by a delegated sub-lexer.\n\n    A sub-lexer's ``get_tokens_unprocessed`` returns indices relative to the\n    snippet it was given (starting at 0), but the surrounding lexer must yield\n    indices that are absolute within the whole input text.\n    ";

struct Ctx<'py> {
    py: Python<'py>,
    lexer: Bound<'py, PyModule>,
}

type B<'py> = Bound<'py, PyAny>;

impl<'py> Ctx<'py> {
    fn tok(&self, path: &str) -> B<'py> {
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

    fn inc(&self, name: &str) -> PyResult<B<'py>> {
        self.lexer.getattr("include")?.call1((name,))
    }

    fn default(&self, state: &str) -> PyResult<B<'py>> {
        self.lexer.getattr("default")?.call1((state,))
    }

    fn words(&self, ws: &[&str], suffix: Option<&str>) -> PyResult<B<'py>> {
        let kw = PyDict::new(self.py);
        if let Some(s) = suffix {
            kw.set_item("suffix", s)?;
        }
        self.lexer
            .getattr("words")?
            .call((PyTuple::new(self.py, ws)?,), Some(&kw))
    }

    fn using(&self, cls: &B<'py>) -> PyResult<B<'py>> {
        self.lexer.getattr("using")?.call1((cls,))
    }

    fn bygroups(&self, items: Vec<B<'py>>) -> PyResult<B<'py>> {
        self.lexer
            .getattr("bygroups")?
            .call1(PyTuple::new(self.py, items)?)
    }

    /// `bygroups` over token paths.
    fn bg(&self, paths: &[&str]) -> PyResult<B<'py>> {
        self.bygroups(paths.iter().map(|p| self.tok(p)).collect())
    }

    fn rule(
        &self,
        pat: impl IntoPyObject<'py>,
        action: B<'py>,
        state: Option<B<'py>>,
    ) -> PyResult<B<'py>> {
        let pat = pat.into_bound_py_any(self.py)?;
        let t = match state {
            Some(s) => PyTuple::new(self.py, [pat, action, s])?,
            None => PyTuple::new(self.py, [pat, action])?,
        };
        Ok(t.into_any())
    }

    /// `(pat, Token)` rule.
    fn r(&self, pat: &str, tok: &str) -> PyResult<B<'py>> {
        self.rule(pat, self.tok(tok), None)
    }

    /// `(pat, Token, 'state')` rule.
    fn rs(&self, pat: &str, tok: &str, state: &str) -> PyResult<B<'py>> {
        self.rule(pat, self.tok(tok), Some(self.st(state)))
    }

    fn st(&self, state: &str) -> B<'py> {
        PyString::new(self.py, state).into_any()
    }

    fn states(&self, names: &[&str]) -> PyResult<B<'py>> {
        Ok(PyTuple::new(self.py, names)?.into_any())
    }

    fn list(&self, rules: Vec<B<'py>>) -> PyResult<B<'py>> {
        Ok(PyList::new(self.py, rules)?.into_any())
    }
}

fn str_tuple<'py>(py: Python<'py>, items: &[&str]) -> PyResult<B<'py>> {
    Ok(PyTuple::new(py, items)?.into_any())
}

fn str_list<'py>(py: Python<'py>, items: &[&str]) -> PyResult<B<'py>> {
    Ok(PyList::new(py, items)?.into_any())
}

// ------------------------------------------------------------------------------ CSS

const STRING_D: &str = r#""(\\\\|\\[^\\]|[^"\\])*""#;
const STRING_S: &str = r"'(\\\\|\\[^\\]|[^'\\])*'";
const CSS_COMMENT: &str = r"/\*[\s\S]*?\*/";

#[allow(clippy::too_many_lines, reason = "rule table")]
fn css_tokens<'py>(c: &Ctx<'py>) -> PyResult<B<'py>> {
    let d = PyDict::new(c.py);
    let join = |ws: &[&str]| ws.join("|");
    let props = join(data::CSS_PROPERTIES);
    let funcs = join(data::FUNCTIONAL_NOTATION_KEYWORD_VALUES);

    d.set_item("root", c.list(vec![c.inc("basics")?])?)?;
    d.set_item(
        "basics",
        c.list(vec![
            c.r(r"\s+", "Whitespace")?,
            c.r(CSS_COMMENT, "Comment")?,
            c.rs(r"\{", "Punctuation", "content")?,
            c.rule(
                r"(\:{1,2})([\w-]+)",
                c.bg(&["Punctuation", "Name.Decorator"])?,
                None,
            )?,
            c.rule(r"(\.)([\w-]+)", c.bg(&["Punctuation", "Name.Class"])?, None)?,
            c.rule(
                r"(\#)([\w-]+)",
                c.bg(&["Punctuation", "Name.Namespace"])?,
                None,
            )?,
            c.rule(
                r"(@)([\w-]+)",
                c.bg(&["Punctuation", "Keyword"])?,
                Some(c.st("atrule")),
            )?,
            c.r(r"[\w-]+", "Name.Tag")?,
            c.r(r"[~^*!%&$\[\]()<>|+=@:;,./?-]", "Operator")?,
            c.r(STRING_D, "String.Double")?,
            c.r(STRING_S, "String.Single")?,
        ])?,
    )?;
    d.set_item(
        "atrule",
        c.list(vec![
            c.rs(r"\{", "Punctuation", "atcontent")?,
            c.rs(r";", "Punctuation", "#pop")?,
            c.inc("basics")?,
        ])?,
    )?;
    d.set_item(
        "atcontent",
        c.list(vec![
            c.inc("basics")?,
            c.rs(r"\}", "Punctuation", "#pop:2")?,
        ])?,
    )?;
    d.set_item(
        "content",
        c.list(vec![
            c.r(r"\s+", "Whitespace")?,
            c.rs(r"\}", "Punctuation", "#pop")?,
            c.r(r";", "Punctuation")?,
            c.r(r"^@.*?$", "Comment.Preproc")?,
            c.rule(
                c.words(data::VENDOR_PREFIXES, None)?,
                c.tok("Keyword.Pseudo"),
                None,
            )?,
            c.rule(
                format!(r"({props})(\s*)(\:)"),
                c.bg(&["Keyword", "Whitespace", "Punctuation"])?,
                Some(c.st("value-start")),
            )?,
            c.rule(
                r"([-]+[a-zA-Z_][\w-]*)(\s*)(\:)",
                c.bg(&["Name.Variable", "Whitespace", "Punctuation"])?,
                Some(c.st("value-start")),
            )?,
            c.rule(
                r"([a-zA-Z_][\w-]*)(\s*)(\:)",
                c.bg(&["Name", "Whitespace", "Punctuation"])?,
                Some(c.st("value-start")),
            )?,
            c.r(CSS_COMMENT, "Comment")?,
        ])?,
    )?;
    d.set_item(
        "value-start",
        c.list(vec![
            c.r(r"\s+", "Whitespace")?,
            c.rule(
                c.words(data::VENDOR_PREFIXES, None)?,
                c.tok("Name.Builtin.Pseudo"),
                None,
            )?,
            c.inc("urls")?,
            c.rule(
                format!(r"({funcs})(\()"),
                c.bg(&["Name.Builtin", "Punctuation"])?,
                Some(c.st("function-start")),
            )?,
            c.rule(
                r"([a-zA-Z_][\w-]+)(\()",
                c.bg(&["Name.Function", "Punctuation"])?,
                Some(c.st("function-start")),
            )?,
            c.rule(
                c.words(data::KEYWORD_VALUES, Some(r"\b"))?,
                c.tok("Keyword.Constant"),
                None,
            )?,
            c.rule(
                c.words(data::OTHER_KEYWORD_VALUES, Some(r"\b"))?,
                c.tok("Keyword.Constant"),
                None,
            )?,
            c.rule(
                c.words(data::COLOR_KEYWORDS, Some(r"\b"))?,
                c.tok("Keyword.Constant"),
                None,
            )?,
            c.rule(
                c.words(data::CSS_PROPERTIES, Some(r"\b"))?,
                c.tok("Keyword"),
                None,
            )?,
            c.r(r"\!important", "Comment.Preproc")?,
            c.r(CSS_COMMENT, "Comment")?,
            c.inc("numeric-values")?,
            c.r(r"[~^*!%&<>|+=@:./?-]+", "Operator")?,
            c.r(r"[\[\](),]+", "Punctuation")?,
            c.r(STRING_D, "String.Double")?,
            c.r(STRING_S, "String.Single")?,
            c.r(r"[a-zA-Z_][\w-]*", "Name")?,
            c.rs(r";", "Punctuation", "#pop")?,
            c.rs(r"\}", "Punctuation", "#pop:2")?,
        ])?,
    )?;
    d.set_item(
        "function-start",
        c.list(vec![
            c.r(r"\s+", "Whitespace")?,
            c.r(r"[-]+([A-Za-z][\w+]*[-]*)+", "Name.Variable")?,
            c.inc("urls")?,
            c.rule(
                c.words(data::VENDOR_PREFIXES, None)?,
                c.tok("Keyword.Pseudo"),
                None,
            )?,
            c.rule(
                c.words(data::KEYWORD_VALUES, Some(r"\b"))?,
                c.tok("Keyword.Constant"),
                None,
            )?,
            c.rule(
                c.words(data::OTHER_KEYWORD_VALUES, Some(r"\b"))?,
                c.tok("Keyword.Constant"),
                None,
            )?,
            c.rule(
                c.words(data::COLOR_KEYWORDS, Some(r"\b"))?,
                c.tok("Keyword.Constant"),
                None,
            )?,
            c.rule(
                format!(r"({funcs})(\()"),
                c.bg(&["Name.Builtin", "Punctuation"])?,
                Some(c.st("function-start")),
            )?,
            c.rule(
                r"([a-zA-Z_][\w-]+)(\()",
                c.bg(&["Name.Function", "Punctuation"])?,
                Some(c.st("function-start")),
            )?,
            c.r(CSS_COMMENT, "Comment")?,
            c.inc("numeric-values")?,
            c.r(r"[*+/-]", "Operator")?,
            c.r(r",", "Punctuation")?,
            c.r(STRING_D, "String.Double")?,
            c.r(STRING_S, "String.Single")?,
            c.r(r"[a-zA-Z_-]\w*", "Name")?,
            c.rs(r"\)", "Punctuation", "#pop")?,
        ])?,
    )?;
    d.set_item(
        "urls",
        c.list(vec![
            c.rule(
                r#"(url)(\()(".*?")(\))"#,
                c.bg(&[
                    "Name.Builtin",
                    "Punctuation",
                    "String.Double",
                    "Punctuation",
                ])?,
                None,
            )?,
            c.rule(
                r"(url)(\()('.*?')(\))",
                c.bg(&[
                    "Name.Builtin",
                    "Punctuation",
                    "String.Single",
                    "Punctuation",
                ])?,
                None,
            )?,
            c.rule(
                r"(url)(\()(.*?)(\))",
                c.bg(&["Name.Builtin", "Punctuation", "String.Other", "Punctuation"])?,
                None,
            )?,
        ])?,
    )?;
    d.set_item(
        "numeric-values",
        c.list(vec![
            c.r(r"\#[a-zA-Z0-9]{1,6}", "Number.Hex")?,
            c.rs(r"[+\-]?[0-9]*[.][0-9]+", "Number.Float", "numeric-end")?,
            c.rs(r"[+\-]?[0-9]+", "Number.Integer", "numeric-end")?,
        ])?,
    )?;
    d.set_item(
        "numeric-end",
        c.list(vec![
            c.rule(
                c.words(data::ALL_UNITS, Some(r"\b"))?,
                c.tok("Keyword.Type"),
                None,
            )?,
            c.r(r"%", "Keyword.Type")?,
            c.default("#pop")?,
        ])?,
    )?;
    Ok(d.into_any())
}

fn register_css(mods: &Mods<'_>, c: &Ctx<'_>) -> PyResult<()> {
    let m = mods.get("lexers.css");
    let py = c.py;
    let lexer = &c.lexer;
    let tokmod = mods.get("token");
    for n in ["RegexLexer", "include", "bygroups", "default", "words"] {
        m.add(n, lexer.getattr(n)?)?;
    }
    for n in [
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
    m.add("_css_properties", str_tuple(py, data::CSS_PROPERTIES)?)?;
    m.add("__all__", PyList::new(py, ["CssLexer"])?)?;
    m.add("_vendor_prefixes", str_tuple(py, data::VENDOR_PREFIXES)?)?;
    m.add("_color_keywords", str_tuple(py, data::COLOR_KEYWORDS)?)?;
    m.add("_keyword_values", str_tuple(py, data::KEYWORD_VALUES)?)?;
    m.add(
        "_other_keyword_values",
        str_tuple(py, data::OTHER_KEYWORD_VALUES)?,
    )?;
    m.add(
        "_functional_notation_keyword_values",
        str_tuple(py, data::FUNCTIONAL_NOTATION_KEYWORD_VALUES)?,
    )?;
    m.add(
        "_angle_units",
        str_tuple(py, &["deg", "grad", "rad", "turn"])?,
    )?;
    m.add("_frequency_units", str_tuple(py, &["Hz", "kHz"])?)?;
    m.add(
        "_length_units",
        str_tuple(
            py,
            &[
                "em", "ex", "ch", "rem", "vh", "vw", "vmin", "vmax", "px", "mm", "cm", "in", "pt",
                "pc", "q",
            ],
        )?,
    )?;
    m.add(
        "_resolution_units",
        str_tuple(py, &["dpi", "dpcm", "dppx"])?,
    )?;
    m.add("_time_units", str_tuple(py, &["s", "ms"])?)?;
    m.add("_all_units", str_tuple(py, data::ALL_UNITS)?)?;

    let meta = lexer.getattr("RegexLexer")?.get_type();
    let d = class_dict(py, "pygments.lexers.css", "CssLexer", CSS_DOC)?;
    d.set_item("name", "CSS")?;
    d.set_item("url", "https://www.w3.org/TR/CSS/#css")?;
    d.set_item("aliases", str_list(py, &["css"])?)?;
    d.set_item("filenames", str_list(py, &["*.css"])?)?;
    d.set_item("mimetypes", str_list(py, &["text/css"])?)?;
    d.set_item("version_added", "")?;
    d.set_item("tokens", css_tokens(c)?)?;
    let cls = meta.call1(("CssLexer", (lexer.getattr("RegexLexer")?,), d))?;
    m.add("CssLexer", cls)?;
    Ok(())
}

// ------------------------------------------------------------------------------ JavaScript

fn js_tokens<'py>(c: &Ctx<'py>, ident: &str) -> PyResult<B<'py>> {
    let d = PyDict::new(c.py);
    d.set_item(
        "commentsandwhitespace",
        c.list(vec![
            c.r(r"\s+", "Whitespace")?,
            c.r(r"<!--", "Comment")?,
            c.r(r"//.*?$", "Comment.Single")?,
            c.r(r"/\*.*?\*/", "Comment.Multiline")?,
        ])?,
    )?;
    d.set_item(
        "slashstartsregex",
        c.list(vec![
            c.inc("commentsandwhitespace")?,
            c.rs(
                r"/(\\.|[^[/\\\n]|\[(\\.|[^\]\\\n])*])+/([gimuysd]+\b|\B)",
                "String.Regex",
                "#pop",
            )?,
            c.rule(
                r"(?=/)",
                c.tok("Text"),
                Some(c.states(&["#pop", "badregex"])?),
            )?,
            c.default("#pop")?,
        ])?,
    )?;
    d.set_item(
        "badregex",
        c.list(vec![c.rs(r"\n", "Whitespace", "#pop")?])?,
    )?;
    let ssr = "slashstartsregex";
    d.set_item(
        "root",
        c.list(vec![
            c.r(r"\A#! ?/.*?$", "Comment.Hashbang")?,
            c.rs(r"^(?=\s|/|<!--)", "Text", ssr)?,
            c.inc("commentsandwhitespace")?,
            c.r(r"0[bB][01]+n?", "Number.Bin")?,
            c.r(r"0[oO]?[0-7]+n?", "Number.Oct")?,
            c.r(r"0[xX][0-9a-fA-F]+n?", "Number.Hex")?,
            c.r(r"[0-9]+n", "Number.Integer")?,
            c.r(r"(\.[0-9]+|[0-9]+\.[0-9]*|[0-9]+)([eE][-+]?[0-9]+)?", "Number.Float")?,
            c.r(r"\.\.\.|=>", "Punctuation")?,
            c.rs(
                r"\+\+|--|~|\?\?=?|\?|:|\\(?=\n)|(<<|>>>?|==?|!=?|(?:\*\*|\|\||&&|[-<>+*%&|^/]))=?",
                "Operator",
                ssr,
            )?,
            c.rs(r"[{(\[;,]", "Punctuation", ssr)?,
            c.r(r"[})\].]", "Punctuation")?,
            c.rs(r"(typeof|instanceof|in|void|delete|new)\b", "Operator.Word", ssr)?,
            c.r(r"\b(constructor|from|as)\b", "Keyword.Reserved")?,
            c.rs(
                r"(for|in|while|do|break|return|continue|switch|case|default|if|else|throw|try|catch|finally|yield|await|async|this|of|static|export|import|debugger|extends|super)\b",
                "Keyword",
                ssr,
            )?,
            c.rs(r"(var|let|const|with|function|class)\b", "Keyword.Declaration", ssr)?,
            c.r(
                r"(abstract|boolean|byte|char|double|enum|final|float|goto|implements|int|interface|long|native|package|private|protected|public|short|synchronized|throws|transient|volatile)\b",
                "Keyword.Reserved",
            )?,
            c.r(r"(true|false|null|NaN|Infinity|undefined)\b", "Keyword.Constant")?,
            c.r(
                r"(Array|Boolean|Date|BigInt|Function|Math|ArrayBuffer|Number|Object|RegExp|String|Promise|Proxy|decodeURI|decodeURIComponent|encodeURI|encodeURIComponent|eval|isFinite|isNaN|parseFloat|parseInt|DataView|document|window|globalThis|global|arguments|Symbol|Intl|WeakSet|WeakMap|Set|Map|Reflect|JSON|Atomics|Int(?:8|16|32)Array|BigInt64Array|Float32Array|Float64Array|Uint8ClampedArray|Uint(?:8|16|32)Array|BigUint64Array)\b",
                "Name.Builtin",
            )?,
            c.r(r"((?:Eval|Internal|Range|Reference|Syntax|Type|URI)?Error)\b", "Name.Exception")?,
            c.rule(
                r"(super)(\s*)(\([\w,?.$\s]+\s*\))",
                c.bg(&["Keyword", "Whitespace"])?,
                Some(c.st(ssr)),
            )?,
            c.rs(r"([a-zA-Z_?.$][\w?.$]*)(?=\(\) \{)", "Name.Other", ssr)?,
            c.r(ident, "Name.Other")?,
            c.r(STRING_D, "String.Double")?,
            c.r(STRING_S, "String.Single")?,
            c.rs(r"`", "String.Backtick", "interp")?,
            c.r(r"#[a-zA-Z_]\w*", "Name")?,
        ])?,
    )?;
    d.set_item(
        "interp",
        c.list(vec![
            c.rs(r"`", "String.Backtick", "#pop")?,
            c.r(r"\\.", "String.Backtick")?,
            c.rs(r"\$\{", "String.Interpol", "interp-inside")?,
            c.r(r"\$", "String.Backtick")?,
            c.r(r"[^`\\$]+", "String.Backtick")?,
        ])?,
    )?;
    d.set_item(
        "interp-inside",
        c.list(vec![
            c.rs(r"\}", "String.Interpol", "#pop")?,
            c.inc("root")?,
        ])?,
    )?;
    Ok(d.into_any())
}

fn register_js(mods: &Mods<'_>, c: &Ctx<'_>) -> PyResult<()> {
    let m = mods.get("lexers.javascript");
    let py = c.py;
    let lexer = &c.lexer;
    let tokmod = mods.get("token");
    let uni = mods.get("unistring");
    for n in ["bygroups", "default", "include", "RegexLexer"] {
        m.add(n, lexer.getattr(n)?)?;
    }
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
    m.add("__all__", PyList::new(py, ["JavascriptLexer"])?)?;
    let combine = uni.getattr("combine")?;
    m.add("uni", uni)?;
    let start_cls: String = combine
        .call1(("Lu", "Ll", "Lt", "Lm", "Lo", "Nl"))?
        .extract()?;
    let part_cls: String = combine
        .call1(("Lu", "Ll", "Lt", "Lm", "Lo", "Nl", "Mn", "Mc", "Nd", "Pc"))?
        .extract()?;
    let start = format!("(?:[$_{start_cls}]|\\\\u[a-fA-F0-9]{{4}})");
    let part = format!("(?:[${part_cls}\u{200c}\u{200d}]|\\\\u[a-fA-F0-9]{{4}})");
    let ident = format!("{start}(?:{part})*");
    m.add("JS_IDENT_START", &start)?;
    m.add("JS_IDENT_PART", &part)?;
    m.add("JS_IDENT", &ident)?;

    let meta = lexer.getattr("RegexLexer")?.get_type();
    let d = class_dict(py, "pygments.lexers.javascript", "JavascriptLexer", JS_DOC)?;
    d.set_item("name", "JavaScript")?;
    d.set_item(
        "url",
        "https://www.ecma-international.org/publications-and-standards/standards/ecma-262/",
    )?;
    d.set_item("aliases", str_list(py, &["javascript", "js"])?)?;
    d.set_item(
        "filenames",
        str_list(py, &["*.js", "*.jsm", "*.mjs", "*.cjs"])?,
    )?;
    d.set_item(
        "mimetypes",
        str_list(
            py,
            &[
                "application/javascript",
                "application/x-javascript",
                "text/x-javascript",
                "text/javascript",
            ],
        )?,
    )?;
    d.set_item("version_added", "")?;
    d.set_item("flags", 24)?;
    d.set_item("tokens", js_tokens(c, &ident)?)?;
    let cls = meta.call1(("JavascriptLexer", (lexer.getattr("RegexLexer")?,), d))?;
    m.add("JavascriptLexer", cls)?;
    Ok(())
}

// ------------------------------------------------------------------------------ HTML

fn html_tokens<'py>(c: &Ctx<'py>, js: &B<'py>, css: &B<'py>) -> PyResult<B<'py>> {
    let d = PyDict::new(c.py);
    let closing = |name: &str| -> PyResult<B<'py>> {
        let _ = name;
        c.bg(&[
            "Punctuation",
            "Text",
            "Punctuation",
            "Text",
            "Name.Tag",
            "Text",
            "Punctuation",
        ])
    };
    d.set_item(
        "root",
        c.list(vec![
            c.r("[^<&]+", "Text")?,
            c.r(r"&\S*?;", "Name.Entity")?,
            c.r(r"\<\!\[CDATA\[.*?\]\]\>", "Comment.Preproc")?,
            c.r(r"<!--.*?-->", "Comment.Multiline")?,
            c.r(r"<\?.*?\?>", "Comment.Preproc")?,
            c.r("<![^>]*>", "Comment.Preproc")?,
            c.rule(
                r"(<)(\s*)(script)(\s*)",
                c.bg(&["Punctuation", "Text", "Name.Tag", "Text"])?,
                Some(c.states(&["script-content", "tag"])?),
            )?,
            c.rule(
                r"(<)(\s*)(style)(\s*)",
                c.bg(&["Punctuation", "Text", "Name.Tag", "Text"])?,
                Some(c.states(&["style-content", "tag"])?),
            )?,
            c.rule(
                r"(<)(\s*)([\w:.-]+)",
                c.bg(&["Punctuation", "Text", "Name.Tag"])?,
                Some(c.st("tag")),
            )?,
            c.rule(
                r"(<)(\s*)(/)(\s*)([\w:.-]+)(\s*)(>)",
                {
                    c.bg(&[
                        "Punctuation",
                        "Text",
                        "Punctuation",
                        "Text",
                        "Name.Tag",
                        "Text",
                        "Punctuation",
                    ])?
                },
                None,
            )?,
        ])?,
    )?;
    d.set_item(
        "tag",
        c.list(vec![
            c.r(r"\s+", "Text")?,
            c.rule(
                r"([\w:-]+\s*)(=)(\s*)",
                c.bg(&["Name.Attribute", "Operator", "Text"])?,
                Some(c.st("attr")),
            )?,
            c.r(r"[\w:-]+", "Name.Attribute")?,
            c.rule(
                r"(/?)(\s*)(>)",
                c.bg(&["Punctuation", "Text", "Punctuation"])?,
                Some(c.st("#pop")),
            )?,
        ])?,
    )?;
    d.set_item(
        "script-content",
        c.list(vec![
            c.rule(
                r"(<)(\s*)(/)(\s*)(script)(\s*)(>)",
                closing("script")?,
                Some(c.st("#pop")),
            )?,
            c.rule(r".+?(?=<\s*/\s*script\s*>)", c.using(js)?, None)?,
            c.rule(r".+?\n", c.using(js)?, Some(c.st("#pop")))?,
            c.rule(r".+", c.using(js)?, Some(c.st("#pop")))?,
        ])?,
    )?;
    d.set_item(
        "style-content",
        c.list(vec![
            c.rule(
                r"(<)(\s*)(/)(\s*)(style)(\s*)(>)",
                closing("style")?,
                Some(c.st("#pop")),
            )?,
            c.rule(r".+?(?=<\s*/\s*style\s*>)", c.using(css)?, None)?,
            c.rule(r".+?\n", c.using(css)?, Some(c.st("#pop")))?,
            c.rule(r".+", c.using(css)?, Some(c.st("#pop")))?,
        ])?,
    )?;
    d.set_item(
        "attr",
        c.list(vec![
            c.rs(r#"".*?""#, "String", "#pop")?,
            c.rs("'.*?'", "String", "#pop")?,
            c.rs(r"[^\s>]+", "String", "#pop")?,
        ])?,
    )?;
    Ok(d.into_any())
}

fn register_html(mods: &Mods<'_>, c: &Ctx<'_>) -> PyResult<()> {
    let m = mods.get("lexers.html");
    let py = c.py;
    let lexer = &c.lexer;
    let tokmod = mods.get("token");
    let util = mods.get("util");
    for n in ["RegexLexer", "bygroups", "using"] {
        m.add(n, lexer.getattr(n)?)?;
    }
    for n in [
        "Text",
        "Comment",
        "Operator",
        "Name",
        "String",
        "Punctuation",
    ] {
        m.add(n, tokmod.getattr(n)?)?;
    }
    m.add(
        "html_doctype_matches",
        util.getattr("html_doctype_matches")?,
    )?;
    let js = mods.get("lexers.javascript").getattr("JavascriptLexer")?;
    let css = mods.get("lexers.css").getattr("CssLexer")?;
    m.add("JavascriptLexer", &js)?;
    m.add("CssLexer", &css)?;
    m.add("__all__", PyList::new(py, ["HtmlLexer"])?)?;

    let meta = lexer.getattr("RegexLexer")?.get_type();
    let d = class_dict(py, "pygments.lexers.html", "HtmlLexer", HTML_DOC)?;
    d.set_item("name", "HTML")?;
    d.set_item("url", "https://html.spec.whatwg.org/")?;
    d.set_item("aliases", str_list(py, &["html"])?)?;
    d.set_item(
        "filenames",
        str_list(py, &["*.html", "*.htm", "*.xhtml", "*.xslt"])?,
    )?;
    d.set_item(
        "mimetypes",
        str_list(py, &["text/html", "application/xhtml+xml"])?,
    )?;
    d.set_item("version_added", "")?;
    d.set_item("flags", 18)?;
    d.set_item("tokens", html_tokens(c, &js, &css)?)?;
    let dm = util.getattr("html_doctype_matches")?.unbind();
    d.set_item(
        "analyse_text",
        pyfn(py, "HtmlLexer.analyse_text", move |a, k| {
            const SIG: Sig = Sig {
                qual: "HtmlLexer.analyse_text",
                params: &["text"],
                required: 1,
                var_kw: false,
            };
            let py = a.py();
            let (slots, _) = SIG.bind(a, k)?;
            let text = arg(&slots, 0)?;
            if truthy(&dm.bind(py).call1((text,))?)? {
                return Ok(0.5f64.into_pyobject(py)?.into_any().unbind());
            }
            Ok(py.None())
        })?,
    )?;
    let cls = meta.call1(("HtmlLexer", (lexer.getattr("RegexLexer")?,), d))?;
    m.add("HtmlLexer", cls)?;
    Ok(())
}

// ------------------------------------------------------------------------------ Markdown

fn md_tokens<'py>(c: &Ctx<'py>, codeblock: B<'py>) -> PyResult<B<'py>> {
    let d = PyDict::new(c.py);
    let this = c.lexer.getattr("this")?;
    let using_inline = || -> PyResult<B<'py>> {
        let kw = PyDict::new(c.py);
        kw.set_item("state", "inline")?;
        c.lexer.getattr("using")?.call((&this,), Some(&kw))
    };
    let g = |p: &str| c.tok(p);
    d.set_item(
        "root",
        c.list(vec![
            c.rule(r"(^#[^#].+)(\n)", c.bg(&["Generic.Heading", "Text"])?, None)?,
            c.rule(
                r"(^#{2,6}[^#].+)(\n)",
                c.bg(&["Generic.Subheading", "Text"])?,
                None,
            )?,
            c.rule(
                r"^(.+)(\n)(=+)(\n)",
                c.bg(&["Generic.Heading", "Text", "Generic.Heading", "Text"])?,
                None,
            )?,
            c.rule(
                r"^(.+)(\n)(-+)(\n)",
                c.bg(&["Generic.Subheading", "Text", "Generic.Subheading", "Text"])?,
                None,
            )?,
            c.rule(
                r"^(\s*)([*-] )(\[[ xX]\])( .+\n)",
                c.bygroups(vec![g("Whitespace"), g("Keyword"), g("Keyword"), using_inline()?])?,
                None,
            )?,
            c.rule(
                r"^(\s*)([*-])(\s)(.+\n)",
                c.bygroups(vec![g("Whitespace"), g("Keyword"), g("Whitespace"), using_inline()?])?,
                None,
            )?,
            c.rule(
                r"^(\s*)([0-9]+\.)( .+\n)",
                c.bygroups(vec![g("Whitespace"), g("Keyword"), using_inline()?])?,
                None,
            )?,
            c.rule(r"^(\s*>\s)(.+\n)", c.bg(&["Keyword", "Generic.Emph"])?, None)?,
            c.r(r"^(\s*```\n[\w\W]*?^\s*```$\n)", "String.Backtick")?,
            c.rule(
                "(?x)\n              ^(?P<initial>\\s*```)\n              (?P<lang>[\\w\\-]+)\n              (?P<afterlang>\n                 (?P<whitespace>[^\\S\\n]+)\n                 (?P<extra>.*))?\n              (?P<newline>\\n)\n              (?P<code>([\\s\\S])*?)\n              (?P<terminator>^\\s*```$\\n)\n              ",
                codeblock,
                None,
            )?,
            c.inc("inline")?,
        ])?,
    )?;
    let emph =
        |pat: &str, tok: &str| -> PyResult<B<'py>> { c.rule(pat, c.bg(&["Text", tok])?, None) };
    d.set_item(
        "inline",
        c.list(vec![
            c.r(r"\\.", "Text")?,
            emph(r"([^`]?)(`[^`\n]+`)", "String.Backtick")?,
            emph(
                r"([^\*]?)(\*\*\*[^* \n][^*\n]*\*\*\*)",
                "Generic.EmphStrong",
            )?,
            emph(r"([^_]?)(___[^_ \n][^_\n]*___)", "Generic.EmphStrong")?,
            emph(r"([^\*]?)(\*\*[^* \n][^*\n]*\*\*)", "Generic.Strong")?,
            emph(r"([^_]?)(__[^_ \n][^_\n]*__)", "Generic.Strong")?,
            emph(r"([^\*]?)(\*[^* \n][^*\n]*\*)", "Generic.Emph")?,
            emph(r"([^_]?)(_[^_ \n][^_\n]*_)", "Generic.Emph")?,
            emph(r"([^~]?)(~~[^~ \n][^~\n]*~~)", "Generic.Deleted")?,
            c.r(r"[@#][\w/:-]+", "Name.Entity")?,
            c.rule(
                r"(!?\[)([^]]+)(\])(\()([^)]+)(\))",
                c.bg(&["Text", "Name.Tag", "Text", "Text", "Name.Attribute", "Text"])?,
                None,
            )?,
            c.rule(
                r"(\[)([^]]+)(\])(\[)([^]]*)(\])",
                c.bg(&["Text", "Name.Tag", "Text", "Text", "Name.Label", "Text"])?,
                None,
            )?,
            c.rule(
                r"^(\s*\[)([^]]*)(\]:\s*)(.+)",
                c.bg(&["Text", "Name.Label", "Text", "Name.Attribute"])?,
                None,
            )?,
            c.r(r"[^\\\s]+", "Text")?,
            c.r(r".", "Text")?,
        ])?,
    )?;
    Ok(d.into_any())
}

fn next_item<'py>(it: &B<'py>) -> PyResult<Option<B<'py>>> {
    match it.call_method0("__next__") {
        Ok(v) => Ok(Some(v)),
        Err(e) if e.is_instance_of::<PyStopIteration>(it.py()) => Ok(None),
        Err(e) => Err(e),
    }
}

fn register_markup(mods: &Mods<'_>, c: &Ctx<'_>) -> PyResult<()> {
    let m = mods.get("lexers.markup");
    let py = c.py;
    let lexer = &c.lexer;
    let tokmod = mods.get("token");
    let util = mods.get("util");
    let lexers_mod = mods.get("lexers");
    for n in [
        "RegexLexer",
        "include",
        "bygroups",
        "using",
        "this",
        "do_insertions",
    ] {
        m.add(n, lexer.getattr(n)?)?;
    }
    for n in ["Text", "Keyword", "Name", "String", "Generic", "Whitespace"] {
        m.add(n, tokmod.getattr(n)?)?;
    }
    m.add("get_bool_opt", util.getattr("get_bool_opt")?)?;
    m.add("ClassNotFound", util.getattr("ClassNotFound")?)?;
    m.add("__all__", PyList::new(py, ["MarkdownLexer"])?)?;

    // _shift_indices
    let shift = pyfn(py, "_shift_indices", |a, k| {
        const SIG: Sig = Sig {
            qual: "_shift_indices",
            params: &["tokens", "offset"],
            required: 2,
            var_kw: false,
        };
        let py = a.py();
        let (slots, _) = SIG.bind(a, k)?;
        let tokens = arg(&slots, 0)?.clone().unbind();
        let offset = arg(&slots, 1)?.clone().unbind();
        let mut it: Option<Py<PyAny>> = None;
        make_gen(py, move |py| {
            if it.is_none() {
                it = Some(tokens.bind(py).call_method0("__iter__")?.unbind());
            }
            let Some(iter) = it.as_ref() else {
                return Ok(None);
            };
            let Some(item) = next_item(iter.bind(py))? else {
                return Ok(None);
            };
            let [index, token, value] = super::lexer_base::unpack3(&item)?;
            let index = index.add(offset.bind(py))?;
            Ok(Some(
                PyTuple::new(py, [index, token, value])?.into_any().unbind(),
            ))
        })
    })?;
    shift.bind(py).setattr("__doc__", SHIFT_DOC)?;
    m.add("_shift_indices", &shift)?;

    // _handle_codeblock
    let do_ins = lexer.getattr("do_insertions")?.unbind();
    let cnf = util.getattr("ClassNotFound")?.unbind();
    let lex_mod = lexers_mod.clone().unbind();
    let shift_fn = shift.clone_ref(py).into_any();
    let handle = pyfn(py, "MarkdownLexer._handle_codeblock", move |a, k| {
        const SIG: Sig = Sig {
            qual: "MarkdownLexer._handle_codeblock",
            params: &["self", "match"],
            required: 2,
            var_kw: false,
        };
        let py = a.py();
        let (slots, _) = SIG.bind(a, k)?;
        let this = arg(&slots, 0)?.clone().unbind();
        let mat = arg(&slots, 1)?.clone().unbind();
        let do_ins = do_ins.clone_ref(py);
        let cnf = cnf.clone_ref(py);
        let lex_mod = lex_mod.clone_ref(py);
        let shift_fn = shift_fn.clone_ref(py);
        // stage 0: initial items; 1: sub-lexer tokens; 2: terminator; 3: done
        let mut stage = 0u8;
        let mut queue: std::collections::VecDeque<Py<PyAny>> = Default::default();
        let mut inner: Option<Py<PyAny>> = None;
        make_gen(py, move |py| {
            let mat = mat.bind(py);
            let tok = |p: &str| {
                token_to_py(
                    py,
                    TokenType::from_path(if p == "Whitespace" {
                        "Text.Whitespace"
                    } else {
                        p
                    }),
                )
                .into_bound(py)
            };
            let item = |start: &str, t: B<'_>, grp: &str| -> PyResult<Py<PyAny>> {
                let s = mat.call_method1("start", (start,))?;
                let v = mat.call_method1("group", (grp,))?;
                Ok(PyTuple::new(py, [s, t, v])?.into_any().unbind())
            };
            loop {
                if let Some(x) = queue.pop_front() {
                    return Ok(Some(x));
                }
                match stage {
                    0 => {
                        stage = 1;
                        queue.push_back(item("initial", tok("String.Backtick"), "initial")?);
                        queue.push_back(item("lang", tok("String.Backtick"), "lang")?);
                        if !mat.call_method1("group", ("afterlang",))?.is_none() {
                            queue.push_back(item("whitespace", tok("Whitespace"), "whitespace")?);
                            queue.push_back(item("extra", tok("Text"), "extra")?);
                        }
                        queue.push_back(item("newline", tok("Whitespace"), "newline")?);
                    }
                    1 => {
                        stage = 2;
                        let this = this.bind(py);
                        let mut lexer_obj: Option<B<'_>> = None;
                        if truthy(&this.getattr("handlecodeblocks")?)? {
                            let get = lex_mod.bind(py).getattr("get_lexer_by_name")?;
                            let lang = mat.call_method1("group", ("lang",))?;
                            let lang = lang.call_method0("strip")?;
                            match get.call1((lang,)) {
                                Ok(l) => lexer_obj = Some(l),
                                Err(e) if e.matches(py, cnf.bind(py))? => {}
                                Err(e) => return Err(e),
                            }
                        }
                        let code = mat.call_method1("group", (7,))?;
                        match lexer_obj {
                            None => {
                                let s = mat.call_method1("start", (7,))?;
                                queue.push_back(
                                    PyTuple::new(py, [s, tok("String"), code])?
                                        .into_any()
                                        .unbind(),
                                );
                            }
                            Some(l) => {
                                let toks = l.call_method1("get_tokens_unprocessed", (code,))?;
                                let ins = do_ins.bind(py).call1((PyList::empty(py), toks))?;
                                let start = mat.call_method1("start", (7,))?;
                                let g = shift_fn.bind(py).call1((ins, start))?;
                                inner = Some(g.call_method0("__iter__")?.unbind());
                            }
                        }
                    }
                    2 => {
                        if let Some(it) = inner.as_ref() {
                            if let Some(x) = next_item(it.bind(py))? {
                                return Ok(Some(x.unbind()));
                            }
                        }
                        stage = 3;
                        queue.push_back(item("terminator", tok("String.Backtick"), "terminator")?);
                    }
                    _ => return Ok(None),
                }
            }
        })
    })?;

    let meta = lexer.getattr("RegexLexer")?.get_type();
    let d = class_dict(py, "pygments.lexers.markup", "MarkdownLexer", MD_DOC)?;
    d.set_item("name", "Markdown")?;
    d.set_item("url", "https://daringfireball.net/projects/markdown/")?;
    d.set_item("aliases", str_list(py, &["markdown", "md"])?)?;
    d.set_item("filenames", str_list(py, &["*.md", "*.markdown"])?)?;
    d.set_item("mimetypes", str_list(py, &["text/x-markdown"])?)?;
    d.set_item("version_added", "2.2")?;
    d.set_item("flags", 8)?;
    d.set_item("_handle_codeblock", &handle)?;
    d.set_item(
        "tokens",
        md_tokens(c, handle.clone_ref(py).into_any().into_bound(py))?,
    )?;
    let get_bool = util.getattr("get_bool_opt")?.unbind();
    let rl = lexer.getattr("RegexLexer")?.unbind();
    d.set_item(
        "__init__",
        pyfn(py, "MarkdownLexer.__init__", move |a, k| {
            const SIG: Sig = Sig {
                qual: "MarkdownLexer.__init__",
                params: &["self"],
                required: 1,
                var_kw: true,
            };
            let py = a.py();
            let (slots, extra) = SIG.bind(a, k)?;
            let this = arg(&slots, 0)?;
            let options = extra.unwrap_or_else(|| PyDict::new(py));
            let v = get_bool
                .bind(py)
                .call1((&options, "handlecodeblocks", true))?;
            this.setattr("handlecodeblocks", v)?;
            rl.bind(py)
                .getattr("__init__")?
                .call((this,), Some(&options))?;
            Ok(py.None())
        })?,
    )?;
    let cls = meta.call1(("MarkdownLexer", (lexer.getattr("RegexLexer")?,), d))?;
    m.add("MarkdownLexer", cls)?;
    Ok(())
}

/// Adds this task's classes, functions and constants to their modules.
pub fn register(mods: &Mods<'_>) -> PyResult<()> {
    let lexer = mods.get("lexer");
    let c = Ctx {
        py: lexer.py(),
        lexer: lexer.clone(),
    };
    register_css(mods, &c)?;
    register_js(mods, &c)?;
    register_html(mods, &c)?;
    register_markup(mods, &c)?;
    Ok(())
}
