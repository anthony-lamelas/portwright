//! Python layer of plan task `lexers_shell_sql_diff`: `pygments.lexers.shell`, `.sql`, `.diff`.
//!
//! Rule tables are built as ordinary Python `tokens` dicts out of the objects of
//! `pygments.lexer`; matching is done by the `lexer_regex` machinery.

use pyo3::exceptions::PyStopIteration;
use pyo3::prelude::*;
use pyo3::types::{PyAny, PyDict, PyList, PyModule, PySlice, PyString, PyTuple};

use super::core_misc::token_to_py;
use super::lexer_base::{arg, class_dict, make_gen, pyfn, truthy, unpack3, Sig};
use super::lexer_regex::re_compile;
use crate::Mods;
use pygments_port_core::token::TokenType;

const DIFF_DOC: &str = r####"
    Lexer for unified or context-style diffs or patches.
    "####;
const SQL_DOC: &str = r####"
    Lexer for Structured Query Language. Currently, this lexer does
    not recognize any special syntax except ANSI SQL.
    "####;
const BASH_DOC: &str = r####"
    Lexer for (ba|k|z|)sh shell scripts.
    "####;
const BASE_DOC: &str = r####"
    Base lexer for shell sessions.

    .. versionadded:: 2.1
    "####;
const SESSION_DOC: &str = r####"
    Lexer for Bash shell sessions, i.e. command lines, including a
    prompt, interspersed with output.
    "####;

struct Ctx<'py> {
    py: Python<'py>,
    lexer: Bound<'py, PyModule>,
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

    fn bygroups(&self, items: &[&str]) -> PyResult<Bound<'py, PyAny>> {
        let toks: Vec<_> = items.iter().map(|p| self.tok(p)).collect();
        self.lexer
            .getattr("bygroups")?
            .call1(PyTuple::new(self.py, toks)?)
    }

    fn words(&self, ws: &[&str], suffix: &str) -> PyResult<Bound<'py, PyAny>> {
        let kw = PyDict::new(self.py);
        kw.set_item("suffix", suffix)?;
        self.lexer
            .getattr("words")?
            .call((PyTuple::new(self.py, ws)?,), Some(&kw))
    }

    fn rule_any(
        &self,
        pat: Bound<'py, PyAny>,
        action: Bound<'py, PyAny>,
        state: Option<&str>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let t = match state {
            Some(s) => PyTuple::new(self.py, [pat, action, PyString::new(self.py, s).into_any()])?,
            None => PyTuple::new(self.py, [pat, action])?,
        };
        Ok(t.into_any())
    }

    /// A rule whose action is a plain token type.
    fn t(&self, pat: &str, tok: &str, state: Option<&str>) -> PyResult<Bound<'py, PyAny>> {
        self.rule_any(PyString::new(self.py, pat).into_any(), self.tok(tok), state)
    }

    fn bg(&self, pat: &str, groups: &[&str]) -> PyResult<Bound<'py, PyAny>> {
        self.rule_any(
            PyString::new(self.py, pat).into_any(),
            self.bygroups(groups)?,
            None,
        )
    }

    fn state(&self, rules: Vec<Bound<'py, PyAny>>) -> PyResult<Bound<'py, PyAny>> {
        Ok(PyList::new(self.py, rules)?.into_any())
    }
}

fn str_list<'py>(py: Python<'py>, items: &[&str]) -> PyResult<Bound<'py, PyList>> {
    PyList::new(py, items.iter().copied())
}

fn set_meta(
    d: &Bound<'_, PyDict>,
    name: &str,
    aliases: &[&str],
    filenames: &[&str],
    mimetypes: &[&str],
    url: &str,
    version: &str,
) -> PyResult<()> {
    let py = d.py();
    d.set_item("name", name)?;
    d.set_item("aliases", str_list(py, aliases)?)?;
    d.set_item("filenames", str_list(py, filenames)?)?;
    d.set_item("mimetypes", str_list(py, mimetypes)?)?;
    d.set_item("url", url)?;
    d.set_item("version_added", version)?;
    Ok(())
}

// ------------------------------------------------------------------ diff

fn diff_tokens<'py>(c: &Ctx<'py>) -> PyResult<Bound<'py, PyDict>> {
    let ws = "Text.Whitespace";
    let root = c.state(vec![
        c.bg(r"( )(.*)(\n)", &[ws, "Text", ws])?,
        c.bg(r"(!.*|---)(\n)", &["Generic.Strong", ws])?,
        c.bg(r"((?:< |-).*)(\n)", &["Generic.Deleted", ws])?,
        c.bg(r"((?:> |\+).*)(\n)", &["Generic.Inserted", ws])?,
        c.bg(
            r"(@.*|\d(?:,\d+)?(?:a|c|d)\d+(?:,\d+)?)(\n)",
            &["Generic.Subheading", ws],
        )?,
        c.bg(r"((?:[Ii]ndex|diff).*)(\n)", &["Generic.Heading", ws])?,
        c.bg(r"(=.*)(\n)", &["Generic.Heading", ws])?,
        c.bg(r"(.*)(\n)", &["Text", ws])?,
    ])?;
    let d = PyDict::new(c.py);
    d.set_item("root", root)?;
    Ok(d)
}

fn text_prefix_is(text: &Bound<'_, PyAny>, n: isize, lit: &str) -> PyResult<bool> {
    let sl = PySlice::new(text.py(), 0, n, 1);
    text.get_item(sl)?.eq(lit)
}

fn analyse_sig(qual: &'static str) -> Sig {
    Sig {
        qual,
        params: &["text"],
        required: 1,
        var_kw: false,
    }
}

// ------------------------------------------------------------------ sql

fn sql_tokens<'py>(c: &Ctx<'py>) -> PyResult<Bound<'py, PyDict>> {
    let root = c.state(vec![
        c.t(r"\s+", "Text.Whitespace", None)?,
        c.t(r"--.*\n?", "Comment.Single", None)?,
        c.t(r"/\*", "Comment.Multiline", Some("multiline-comments"))?,
        c.rule_any(c.words(SQL_KEYWORDS, r"\b")?, c.tok("Keyword"), None)?,
        c.rule_any(c.words(SQL_DATATYPES, r"\b")?, c.tok("Name.Builtin"), None)?,
        c.t(r"[+*/<>=~!@#%^&|`?-]", "Operator", None)?,
        c.t(r"[0-9]+", "Number.Integer", None)?,
        c.t(r"'(''|[^'])*'", "String.Single", None)?,
        c.t(r#""(""|[^"])*""#, "String.Symbol", None)?,
        c.t(r"[a-z_][\w$]*", "Name", None)?,
        c.t(r"[;:()\[\],.]", "Punctuation", None)?,
    ])?;
    let ml = c.state(vec![
        c.t(r"/\*", "Comment.Multiline", Some("multiline-comments"))?,
        c.t(r"\*/", "Comment.Multiline", Some("#pop"))?,
        c.t(r"[^/*]+", "Comment.Multiline", None)?,
        c.t(r"[/*]", "Comment.Multiline", None)?,
    ])?;
    let d = PyDict::new(c.py);
    d.set_item("root", root)?;
    d.set_item("multiline-comments", ml)?;
    Ok(d)
}

// ------------------------------------------------------------------ bash

fn bash_tokens<'py>(c: &Ctx<'py>) -> PyResult<Bound<'py, PyDict>> {
    let d = PyDict::new(c.py);
    d.set_item(
        "root",
        c.state(vec![
            c.inc("basic")?,
            c.t(r"`", "String.Backtick", Some("backticks"))?,
            c.inc("data")?,
            c.inc("interp")?,
        ])?,
    )?;
    d.set_item(
        "interp",
        c.state(vec![
            c.t(r"\$\(\(", "Keyword", Some("math"))?,
            c.t(r"\$\(", "Keyword", Some("paren"))?,
            c.t(r"\$\{#?", "String.Interpol", Some("curly"))?,
            c.t(r"\$[a-zA-Z_]\w*", "Name.Variable", None)?,
            c.t(r"\$(?:\d+|[#$?!_*@-])", "Name.Variable", None)?,
            c.t(r"\$", "Text", None)?,
        ])?,
    )?;
    d.set_item(
        "basic",
        c.state(vec![
            c.bg(
                concat!(
                    r"\b(if|fi|else|while|in|do|done|for|then|return|function|case|",
                    r"select|break|continue|until|esac|elif)(?![\w#$?!*@-])(\s*)"
                ),
                &["Keyword", "Text.Whitespace"],
            )?,
            c.t(
                concat!(
                    r"\b(alias|bg|bind|builtin|caller|cd|command|compgen|",
                    r"complete|declare|dirs|disown|echo|enable|eval|exec|exit|",
                    r"export|false|fc|fg|getopts|hash|help|history|jobs|kill|let|",
                    r"local|logout|popd|printf|pushd|pwd|read|readonly|set|shift|",
                    r"shopt|source|suspend|test|time|times|trap|true|type|typeset|",
                    r"ulimit|umask|unalias|unset|wait)(?=[\s)`])"
                ),
                "Name.Builtin",
                None,
            )?,
            c.t(r"\A#!.+\n", "Comment.Hashbang", None)?,
            c.t(r"#.*\n", "Comment.Single", None)?,
            c.t(r"\\[\w\W]", "String.Escape", None)?,
            c.bg(
                r"(\b\w+)(\s*)(\+?=)",
                &["Name.Variable", "Text.Whitespace", "Operator"],
            )?,
            c.t(r"[\[\]{}()=]", "Operator", None)?,
            c.t(r"<<<", "Operator", None)?,
            c.t(r"<<-?\s*(\'?)\\?(\w+)[\w\W]+?\2", "String", None)?,
            c.t(r"&&|\|\|", "Operator", None)?,
        ])?,
    )?;
    d.set_item(
        "data",
        c.state(vec![
            c.t(r#"(?s)\$?"(\\.|[^"\\$])*""#, "String.Double", None)?,
            c.t(r#"""#, "String.Double", Some("string"))?,
            c.t(
                r"(?s)\$'(\\\\|\\[0-7]+|\\.|[^'\\])*'",
                "String.Single",
                None,
            )?,
            c.t(r"(?s)'.*?'", "String.Single", None)?,
            c.t(r";", "Punctuation", None)?,
            c.t(r"&", "Punctuation", None)?,
            c.t(r"\|", "Punctuation", None)?,
            c.t(r"\s+", "Text.Whitespace", None)?,
            c.t(r"\d+\b", "Number", None)?,
            c.t(r#"[^=\s\[\]{}()$"\'`\\<&|;]+"#, "Text", None)?,
            c.t(r"<", "Text", None)?,
        ])?,
    )?;
    d.set_item(
        "string",
        c.state(vec![
            c.t(r#"""#, "String.Double", Some("#pop"))?,
            c.t(r#"(?s)(\\\\|\\[0-7]+|\\.|[^"\\$])+"#, "String.Double", None)?,
            c.inc("interp")?,
        ])?,
    )?;
    d.set_item(
        "curly",
        c.state(vec![
            c.t(r"\}", "String.Interpol", Some("#pop"))?,
            c.t(r":-", "Keyword", None)?,
            c.t(r"\w+", "Name.Variable", None)?,
            c.t(r#"[^}:"\'`$\\]+"#, "Punctuation", None)?,
            c.t(r":", "Punctuation", None)?,
            c.inc("root")?,
        ])?,
    )?;
    d.set_item(
        "paren",
        c.state(vec![c.t(r"\)", "Keyword", Some("#pop"))?, c.inc("root")?])?,
    )?;
    d.set_item(
        "math",
        c.state(vec![
            c.t(r"\)\)", "Keyword", Some("#pop"))?,
            c.t(r"\*\*|\|\||<<|>>|[-+*/%^|&<>]", "Operator", None)?,
            c.t(r"\d+#[\da-zA-Z]+", "Number", None)?,
            c.t(r"\d+#(?! )", "Number", None)?,
            c.t(r"0[xX][\da-fA-F]+", "Number", None)?,
            c.t(r"\d+", "Number", None)?,
            c.t(r"[a-zA-Z_]\w*", "Name.Variable", None)?,
            c.inc("root")?,
        ])?,
    )?;
    d.set_item(
        "backticks",
        c.state(vec![
            c.t(r"`", "String.Backtick", Some("#pop"))?,
            c.inc("root")?,
        ])?,
    )?;
    Ok(d)
}

// ------------------------------------------------------------------ shell session

fn prompt_insertion<'py>(
    py: Python<'py>,
    at: usize,
    tok: &str,
    text: Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyAny>> {
    let t = token_to_py(
        py,
        TokenType::from_path(if tok == "Whitespace" {
            "Text.Whitespace"
        } else {
            tok
        }),
    )
    .into_bound(py);
    let zero = 0usize.into_pyobject(py)?.into_any();
    let inner = PyList::new(py, [PyTuple::new(py, [zero, t, text])?])?;
    Ok(PyTuple::new(py, [at.into_pyobject(py)?.into_any(), inner.into_any()])?.into_any())
}

fn slice_from<'py>(s: &Bound<'py, PyAny>, start: usize) -> PyResult<Bound<'py, PyAny>> {
    let end = isize::try_from(s.len()?).unwrap_or(isize::MAX);
    let start = isize::try_from(start).unwrap_or(isize::MAX);
    s.get_item(PySlice::new(s.py(), start, end, 1))
}

fn slice_to<'py>(s: &Bound<'py, PyAny>, end: usize) -> PyResult<Bound<'py, PyAny>> {
    let end = isize::try_from(end).unwrap_or(isize::MAX);
    s.get_item(PySlice::new(s.py(), 0, end, 1))
}

struct Session {
    this: Py<PyAny>,
    text: Py<PyAny>,
    lexer_mod: Py<PyAny>,
    started: bool,
    lines: Option<Py<PyAny>>,
    inner: Option<Py<PyAny>>,
    pos: Py<PyAny>,
    curcode: Py<PyAny>,
    insertions: Py<PyList>,
    backslash: bool,
    pending: Option<Py<PyAny>>,
    after: Option<Py<PyAny>>,
    done: bool,
}

impl Session {
    fn flush_iter<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let inner = self
            .inner
            .as_ref()
            .ok_or_else(|| pyo3::exceptions::PyRuntimeError::new_err("no inner lexer"))?;
        let toks = inner
            .bind(py)
            .call_method1("get_tokens_unprocessed", (self.curcode.bind(py),))?;
        let it = self
            .lexer_mod
            .bind(py)
            .getattr("do_insertions")?
            .call1((self.insertions.bind(py), toks))?;
        it.call_method0("__iter__")
    }

    fn step(&mut self, py: Python<'_>) -> PyResult<Option<Py<PyAny>>> {
        if !self.started {
            self.started = true;
            let this = self.this.bind(py);
            let cls = this.getattr("_innerLexerCls")?;
            let opts = this.getattr("options")?;
            self.inner = Some(cls.call((), Some(opts.cast::<PyDict>()?))?.unbind());
            let line_re = self.lexer_mod.bind(py).getattr("line_re")?;
            let it = line_re.call_method1("finditer", (self.text.bind(py),))?;
            self.lines = Some(it.call_method0("__iter__")?.unbind());
        }
        loop {
            if let Some(p) = &self.pending {
                match p.bind(py).call_method0("__next__") {
                    Ok(item) => {
                        let [i, t, v] = unpack3(&item)?;
                        let i = self.pos.bind(py).add(i)?;
                        return Ok(Some(PyTuple::new(py, [i, t, v])?.into_any().unbind()));
                    }
                    Err(e) if e.is_instance_of::<PyStopIteration>(py) => {
                        self.pending = None;
                        continue;
                    }
                    Err(e) => return Err(e),
                }
            }
            if let Some(a) = self.after.take() {
                return Ok(Some(a));
            }
            if self.done {
                return Ok(None);
            }
            let next = match &self.lines {
                Some(l) => match l.bind(py).call_method0("__next__") {
                    Ok(m) => Some(m),
                    Err(e) if e.is_instance_of::<PyStopIteration>(py) => None,
                    Err(e) => return Err(e),
                },
                None => None,
            };
            let Some(mat) = next else {
                self.done = true;
                if self.insertions.bind(py).len() > 0 {
                    self.pending = Some(self.flush_iter(py)?.unbind());
                }
                continue;
            };
            self.line(py, &mat)?;
        }
    }

    fn cur_len(&self, py: Python<'_>) -> PyResult<usize> {
        self.curcode.bind(py).len()
    }

    fn append_code(&mut self, py: Python<'_>, add: Bound<'_, PyAny>) -> PyResult<()> {
        self.curcode = self.curcode.bind(py).add(add)?.unbind();
        Ok(())
    }

    fn ends_with_backslash(&self, py: Python<'_>) -> PyResult<bool> {
        truthy(&self.curcode.bind(py).call_method1("endswith", ("\\\n",))?)
    }

    fn line(&mut self, py: Python<'_>, mat: &Bound<'_, PyAny>) -> PyResult<()> {
        let this = self.this.bind(py).clone();
        let mut line = mat.call_method0("group")?;
        let ins = self.insertions.bind(py).clone();

        let venv = this.getattr("_venv")?.call_method1("match", (&line,))?;
        if truthy(&venv)? {
            let v = venv.call_method1("group", (1,))?;
            let ws = venv.call_method1("group", (2,))?;
            let at = self.cur_len(py)?;
            ins.append(prompt_insertion(py, at, "Generic.Prompt.VirtualEnv", v)?)?;
            if truthy(&ws)? {
                let at = self.cur_len(py)?;
                ins.append(prompt_insertion(py, at, "Text", ws)?)?;
            }
            let end: usize = venv.call_method0("end")?.extract()?;
            line = slice_from(&line, end)?;
        }

        let m = this.getattr("_ps1rgx")?.call_method1("match", (&line,))?;
        let ps2 = this.getattr("_ps2")?;
        if truthy(&m)? {
            if ins.len() == 0 {
                self.pos = mat.call_method0("start")?.unbind();
            }
            let at = self.cur_len(py)?;
            let p = m.call_method1("group", (1,))?;
            ins.append(prompt_insertion(py, at, "Generic.Prompt", p)?)?;
            self.append_code(py, m.call_method1("group", (2,))?)?;
            self.backslash = self.ends_with_backslash(py)?;
        } else if self.backslash {
            if truthy(&line.call_method1("startswith", (&ps2,))?)? {
                let n = ps2.len()?;
                let at = self.cur_len(py)?;
                ins.append(prompt_insertion(
                    py,
                    at,
                    "Generic.Prompt",
                    slice_to(&line, n)?,
                )?)?;
                self.append_code(py, slice_from(&line, n)?)?;
            } else {
                self.append_code(py, line)?;
            }
            self.backslash = self.ends_with_backslash(py)?;
        } else if truthy(&this.getattr("_bare_continuation")?)?
            && truthy(&line.call_method1("startswith", (&ps2,))?)?
        {
            let n = ps2.len()?;
            let at = self.cur_len(py)?;
            ins.append(prompt_insertion(
                py,
                at,
                "Generic.Prompt",
                slice_to(&line, n)?,
            )?)?;
            self.append_code(py, slice_from(&line, n)?)?;
        } else {
            if ins.len() > 0 {
                self.pending = Some(self.flush_iter(py)?.unbind());
            }
            let out = token_to_py(py, TokenType::from_path("Generic.Output")).into_bound(py);
            let start = mat.call_method0("start")?;
            self.after = Some(PyTuple::new(py, [start, out, line])?.into_any().unbind());
            self.insertions = PyList::empty(py).unbind();
            self.curcode = PyString::new(py, "").into_any().unbind();
        }
        Ok(())
    }
}

pub fn register(mods: &Mods<'_>) -> PyResult<()> {
    let lexer = mods.get("lexer");
    let py = lexer.py();
    let tokmod = mods.get("token");
    let util = mods.get("util");
    let c = Ctx {
        py,
        lexer: lexer.clone(),
    };
    let regex_lexer = lexer.getattr("RegexLexer")?;
    let meta = regex_lexer.get_type();
    let base_lexer = lexer.getattr("Lexer")?;
    let lexer_meta = base_lexer.get_type();
    let zero = 0i32.into_pyobject(py)?.into_any();

    // ---- diff
    let m = mods.get("lexers.diff");
    for n in ["RegexLexer", "bygroups"] {
        m.add(n, lexer.getattr(n)?)?;
    }
    for n in ["Text", "Generic", "Whitespace"] {
        m.add(n, tokmod.getattr(n)?)?;
    }
    m.add("__all__", PyList::new(py, ["DiffLexer"])?)?;
    let mn = "pygments.lexers.diff";
    let d = class_dict(py, mn, "DiffLexer", DIFF_DOC)?;
    set_meta(
        &d,
        "Diff",
        &["diff", "udiff"],
        &["*.diff", "*.patch"],
        &["text/x-diff", "text/x-patch"],
        "https://en.wikipedia.org/wiki/Diff",
        "",
    )?;
    d.set_item("tokens", diff_tokens(&c)?)?;
    d.set_item(
        "analyse_text",
        pyfn(py, "DiffLexer.analyse_text", |a, k| {
            let py = a.py();
            let (slots, _) = analyse_sig("DiffLexer.analyse_text").bind(a, k)?;
            let text = arg(&slots, 0)?;
            if text_prefix_is(text, 7, "Index: ")? || text_prefix_is(text, 5, "diff ")? {
                return Ok(true.into_pyobject(py)?.to_owned().into_any().unbind());
            }
            if text_prefix_is(text, 4, "--- ")? {
                return Ok(0.9f64.into_pyobject(py)?.into_any().unbind());
            }
            Ok(py.None())
        })?,
    )?;
    m.add("DiffLexer", meta.call1(("DiffLexer", (&regex_lexer,), d))?)?;

    // ---- sql
    let m = mods.get("lexers.sql");
    for n in ["RegexLexer", "words"] {
        m.add(n, lexer.getattr(n)?)?;
    }
    for n in [
        "Punctuation",
        "Whitespace",
        "Comment",
        "Operator",
        "Keyword",
        "Name",
        "String",
        "Number",
    ] {
        m.add(n, tokmod.getattr(n)?)?;
    }
    let sb = PyModule::new(py, "pygments.lexers._sql_builtins")?;
    sb.add("KEYWORDS", PyTuple::new(py, SQL_KEYWORDS.iter().copied())?)?;
    sb.add(
        "DATATYPES",
        PyTuple::new(py, SQL_DATATYPES.iter().copied())?,
    )?;
    m.add("_sql_builtins", sb)?;
    m.add("__all__", PyList::new(py, ["SqlLexer"])?)?;
    let mn = "pygments.lexers.sql";
    let d = class_dict(py, mn, "SqlLexer", SQL_DOC)?;
    set_meta(
        &d,
        "SQL",
        &["sql"],
        &["*.sql"],
        &["text/x-sql"],
        "https://en.wikipedia.org/wiki/SQL",
        "",
    )?;
    d.set_item("flags", 2)?;
    d.set_item("tokens", sql_tokens(&c)?)?;
    d.set_item(
        "analyse_text",
        pyfn(py, "SqlLexer.analyse_text", |a, k| {
            const SIG: Sig = Sig {
                qual: "SqlLexer.analyse_text",
                params: &["self", "text"],
                required: 2,
                var_kw: false,
            };
            let py = a.py();
            SIG.bind(a, k)?;
            Ok(py.None())
        })?,
    )?;
    m.add("SqlLexer", meta.call1(("SqlLexer", (&regex_lexer,), d))?)?;

    // ---- shell
    let m = mods.get("lexers.shell");
    for n in [
        "Lexer",
        "RegexLexer",
        "do_insertions",
        "bygroups",
        "include",
        "line_re",
    ] {
        m.add(n, lexer.getattr(n)?)?;
    }
    for n in [
        "Punctuation",
        "Whitespace",
        "Text",
        "Comment",
        "Operator",
        "Keyword",
        "Name",
        "String",
        "Number",
        "Generic",
    ] {
        m.add(n, tokmod.getattr(n)?)?;
    }
    m.add("shebang_matches", util.getattr("shebang_matches")?)?;
    m.add(
        "__all__",
        PyList::new(py, ["BashLexer", "BashSessionLexer"])?,
    )?;
    let mn = "pygments.lexers.shell";

    let d = class_dict(py, mn, "BashLexer", BASH_DOC)?;
    set_meta(
        &d,
        "Bash",
        &["bash", "sh", "ksh", "zsh", "shell", "openrc"],
        &[
            "*.sh",
            "*.ksh",
            "*.bash",
            "*.ebuild",
            "*.eclass",
            "*.exheres-0",
            "*.exlib",
            "*.zsh",
            ".bashrc",
            "bashrc",
            ".bash_*",
            "bash_*",
            "zshrc",
            ".zshrc",
            ".kshrc",
            "kshrc",
            "PKGBUILD",
        ],
        &[
            "application/x-sh",
            "application/x-shellscript",
            "text/x-shellscript",
        ],
        "https://www.gnu.org/software/bash/manual/bash.html",
        "0.6",
    )?;
    d.set_item("tokens", bash_tokens(&c)?)?;
    let shebang = util.getattr("shebang_matches")?.unbind();
    d.set_item(
        "analyse_text",
        pyfn(py, "BashLexer.analyse_text", move |a, k| {
            let py = a.py();
            let (slots, _) = analyse_sig("BashLexer.analyse_text").bind(a, k)?;
            let text = arg(&slots, 0)?;
            if truthy(&shebang.bind(py).call1((text, "(ba|z|)sh"))?)? {
                return Ok(1i32.into_pyobject(py)?.into_any().unbind());
            }
            if truthy(&text.call_method1("startswith", ("$ ",))?)? {
                return Ok(0.2f64.into_pyobject(py)?.into_any().unbind());
            }
            Ok(py.None())
        })?,
    )?;
    m.add("BashLexer", meta.call1(("BashLexer", (&regex_lexer,), d))?)?;
    let bash = m.getattr("BashLexer")?;

    let d = class_dict(py, mn, "ShellSessionBaseLexer", BASE_DOC)?;
    d.set_item("_bare_continuation", false)?;
    d.set_item(
        "_venv",
        re_compile(py, &PyString::new(py, r"^(\([^)]*\))(\s*)"), &zero)?,
    )?;
    let lexer_obj = lexer.clone().unbind();
    d.set_item(
        "get_tokens_unprocessed",
        pyfn(
            py,
            "ShellSessionBaseLexer.get_tokens_unprocessed",
            move |a, k| {
                const SIG: Sig = Sig {
                    qual: "ShellSessionBaseLexer.get_tokens_unprocessed",
                    params: &["self", "text"],
                    required: 2,
                    var_kw: false,
                };
                let py = a.py();
                let (slots, _) = SIG.bind(a, k)?;
                let mut s = Session {
                    this: arg(&slots, 0)?.clone().unbind(),
                    text: arg(&slots, 1)?.clone().unbind(),
                    lexer_mod: lexer_obj.clone_ref(py).into_any(),
                    started: false,
                    lines: None,
                    inner: None,
                    pos: 0i32.into_pyobject(py)?.into_any().unbind(),
                    curcode: PyString::new(py, "").into_any().unbind(),
                    insertions: PyList::empty(py).unbind(),
                    backslash: false,
                    pending: None,
                    after: None,
                    done: false,
                };
                make_gen(py, move |py| s.step(py))
            },
        )?,
    )?;
    let base = lexer_meta.call1(("ShellSessionBaseLexer", (&base_lexer,), d))?;
    m.add("ShellSessionBaseLexer", &base)?;

    let d = class_dict(py, mn, "BashSessionLexer", SESSION_DOC)?;
    set_meta(
        &d,
        "Bash Session",
        &["console", "shell-session"],
        &["*.sh-session", "*.shell-session"],
        &["application/x-shell-session", "application/x-sh-session"],
        "https://en.wikipedia.org/wiki/Unix_shell",
        "1.1",
    )?;
    d.set_item("_example", "console/example.sh-session")?;
    d.set_item("_innerLexerCls", &bash)?;
    d.set_item(
        "_ps1rgx",
        re_compile(
            py,
            &PyString::new(
                py,
                concat!(
                    r"^((?:(?:\[.*?\])|(?:\(\S+\))?(?:| |sh\S*?|\w+\S+[@:]\S+(?:\s+\S+)",
                    r"?|\[\S+[@:][^\n]+\].+))\s*[$#%❯]\s*)(.*\n?)"
                ),
            ),
            &zero,
        )?,
    )?;
    d.set_item("_ps2", "> ")?;
    m.add(
        "BashSessionLexer",
        lexer_meta.call1(("BashSessionLexer", (&base,), d))?,
    )?;
    Ok(())
}
const SQL_KEYWORDS: &[&str] = &[
    "ABORT",
    "ABS",
    "ABSOLUTE",
    "ACCESS",
    "ADA",
    "ADD",
    "ADMIN",
    "AFTER",
    "AGGREGATE",
    "ALIAS",
    "ALL",
    "ALLOCATE",
    "ALTER",
    "ANALYSE",
    "ANALYZE",
    "AND",
    "ANY",
    "ARE",
    "AS",
    "ASC",
    "ASENSITIVE",
    "ASSERTION",
    "ASSIGNMENT",
    "ASYMMETRIC",
    "AT",
    "ATOMIC",
    "AUTHORIZATION",
    "AVG",
    "BACKWARD",
    "BEFORE",
    "BEGIN",
    "BETWEEN",
    "BITVAR",
    "BIT_LENGTH",
    "BOTH",
    "BREADTH",
    "BY",
    "C",
    "CACHE",
    "CALL",
    "CALLED",
    "CARDINALITY",
    "CASCADE",
    "CASCADED",
    "CASE",
    "CAST",
    "CATALOG",
    "CATALOG_NAME",
    "CHAIN",
    "CHARACTERISTICS",
    "CHARACTER_LENGTH",
    "CHARACTER_SET_CATALOG",
    "CHARACTER_SET_NAME",
    "CHARACTER_SET_SCHEMA",
    "CHAR_LENGTH",
    "CHECK",
    "CHECKED",
    "CHECKPOINT",
    "CLASS",
    "CLASS_ORIGIN",
    "CLOB",
    "CLOSE",
    "CLUSTER",
    "COALESCE",
    "COBOL",
    "COLLATE",
    "COLLATION",
    "COLLATION_CATALOG",
    "COLLATION_NAME",
    "COLLATION_SCHEMA",
    "COLUMN",
    "COLUMN_NAME",
    "COMMAND_FUNCTION",
    "COMMAND_FUNCTION_CODE",
    "COMMENT",
    "COMMIT",
    "COMMITTED",
    "COMPLETION",
    "CONDITION_NUMBER",
    "CONNECT",
    "CONNECTION",
    "CONNECTION_NAME",
    "CONSTRAINT",
    "CONSTRAINTS",
    "CONSTRAINT_CATALOG",
    "CONSTRAINT_NAME",
    "CONSTRAINT_SCHEMA",
    "CONSTRUCTOR",
    "CONTAINS",
    "CONTINUE",
    "CONVERSION",
    "CONVERT",
    "COPY",
    "CORRESPONDING",
    "COUNT",
    "CREATE",
    "CREATEDB",
    "CREATEUSER",
    "CROSS",
    "CUBE",
    "CURRENT",
    "CURRENT_DATE",
    "CURRENT_PATH",
    "CURRENT_ROLE",
    "CURRENT_TIME",
    "CURRENT_TIMESTAMP",
    "CURRENT_USER",
    "CURSOR",
    "CURSOR_NAME",
    "CYCLE",
    "DATA",
    "DATABASE",
    "DATETIME_INTERVAL_CODE",
    "DATETIME_INTERVAL_PRECISION",
    "DAY",
    "DEALLOCATE",
    "DECLARE",
    "DEFAULT",
    "DEFAULTS",
    "DEFERRABLE",
    "DEFERRED",
    "DEFINED",
    "DEFINER",
    "DELETE",
    "DELIMITER",
    "DELIMITERS",
    "DEREF",
    "DESC",
    "DESCRIBE",
    "DESCRIPTOR",
    "DESTROY",
    "DESTRUCTOR",
    "DETERMINISTIC",
    "DIAGNOSTICS",
    "DICTIONARY",
    "DISCONNECT",
    "DISPATCH",
    "DISTINCT",
    "DO",
    "DOMAIN",
    "DROP",
    "DYNAMIC",
    "DYNAMIC_FUNCTION",
    "DYNAMIC_FUNCTION_CODE",
    "EACH",
    "ELSE",
    "ELSIF",
    "ENCODING",
    "ENCRYPTED",
    "END",
    "END-EXEC",
    "EQUALS",
    "ESCAPE",
    "EVERY",
    "EXCEPTION",
    "EXCEPT",
    "EXCLUDING",
    "EXCLUSIVE",
    "EXEC",
    "EXECUTE",
    "EXISTING",
    "EXISTS",
    "EXPLAIN",
    "EXTERNAL",
    "EXTRACT",
    "FALSE",
    "FETCH",
    "FINAL",
    "FIRST",
    "FOR",
    "FORCE",
    "FOREIGN",
    "FORTRAN",
    "FORWARD",
    "FOUND",
    "FREE",
    "FREEZE",
    "FROM",
    "FULL",
    "FUNCTION",
    "G",
    "GENERAL",
    "GENERATED",
    "GET",
    "GLOBAL",
    "GO",
    "GOTO",
    "GRANT",
    "GRANTED",
    "GROUP",
    "GROUPING",
    "HANDLER",
    "HAVING",
    "HIERARCHY",
    "HOLD",
    "HOST",
    "IDENTITY",
    "IF",
    "IGNORE",
    "ILIKE",
    "IMMEDIATE",
    "IMMEDIATELY",
    "IMMUTABLE",
    "IMPLEMENTATION",
    "IMPLICIT",
    "IN",
    "INCLUDING",
    "INCREMENT",
    "INDEX",
    "INDITCATOR",
    "INFIX",
    "INHERITS",
    "INITIALIZE",
    "INITIALLY",
    "INNER",
    "INOUT",
    "INPUT",
    "INSENSITIVE",
    "INSERT",
    "INSTANTIABLE",
    "INSTEAD",
    "INTERSECT",
    "INTO",
    "INVOKER",
    "IS",
    "ISNULL",
    "ISOLATION",
    "ITERATE",
    "JOIN",
    "KEY",
    "KEY_MEMBER",
    "KEY_TYPE",
    "LANCOMPILER",
    "LANGUAGE",
    "LARGE",
    "LAST",
    "LATERAL",
    "LEADING",
    "LEFT",
    "LENGTH",
    "LESS",
    "LEVEL",
    "LIKE",
    "LIMIT",
    "LISTEN",
    "LOAD",
    "LOCAL",
    "LOCALTIME",
    "LOCALTIMESTAMP",
    "LOCATION",
    "LOCATOR",
    "LOCK",
    "LOWER",
    "MAP",
    "MATCH",
    "MAX",
    "MAXVALUE",
    "MESSAGE_LENGTH",
    "MESSAGE_OCTET_LENGTH",
    "MESSAGE_TEXT",
    "METHOD",
    "MIN",
    "MINUTE",
    "MINVALUE",
    "MOD",
    "MODE",
    "MODIFIES",
    "MODIFY",
    "MONTH",
    "MORE",
    "MOVE",
    "MUMPS",
    "NAMES",
    "NATIONAL",
    "NATURAL",
    "NCHAR",
    "NCLOB",
    "NEW",
    "NEXT",
    "NO",
    "NOCREATEDB",
    "NOCREATEUSER",
    "NONE",
    "NOT",
    "NOTHING",
    "NOTIFY",
    "NOTNULL",
    "NULL",
    "NULLABLE",
    "NULLIF",
    "OBJECT",
    "OCTET_LENGTH",
    "OF",
    "OFF",
    "OFFSET",
    "OIDS",
    "OLD",
    "ON",
    "ONLY",
    "OPEN",
    "OPERATION",
    "OPERATOR",
    "OPTION",
    "OPTIONS",
    "OR",
    "ORDER",
    "ORDINALITY",
    "OUT",
    "OUTER",
    "OUTPUT",
    "OVERLAPS",
    "OVERLAY",
    "OVERRIDING",
    "OWNER",
    "PAD",
    "PARAMETER",
    "PARAMETERS",
    "PARAMETER_MODE",
    "PARAMETER_NAME",
    "PARAMETER_ORDINAL_POSITION",
    "PARAMETER_SPECIFIC_CATALOG",
    "PARAMETER_SPECIFIC_NAME",
    "PARAMETER_SPECIFIC_SCHEMA",
    "PARTIAL",
    "PASCAL",
    "PENDANT",
    "PERIOD",
    "PLACING",
    "PLI",
    "POSITION",
    "POSTFIX",
    "PRECEEDS",
    "PRECISION",
    "PREFIX",
    "PREORDER",
    "PREPARE",
    "PRESERVE",
    "PRIMARY",
    "PRIOR",
    "PRIVILEGES",
    "PROCEDURAL",
    "PROCEDURE",
    "PUBLIC",
    "READ",
    "READS",
    "RECHECK",
    "RECURSIVE",
    "REF",
    "REFERENCES",
    "REFERENCING",
    "REINDEX",
    "RELATIVE",
    "RENAME",
    "REPEATABLE",
    "REPLACE",
    "RESET",
    "RESTART",
    "RESTRICT",
    "RESULT",
    "RETURN",
    "RETURNED_LENGTH",
    "RETURNED_OCTET_LENGTH",
    "RETURNED_SQLSTATE",
    "RETURNS",
    "REVOKE",
    "RIGHT",
    "ROLE",
    "ROLLBACK",
    "ROLLUP",
    "ROUTINE",
    "ROUTINE_CATALOG",
    "ROUTINE_NAME",
    "ROUTINE_SCHEMA",
    "ROW",
    "ROWS",
    "ROW_COUNT",
    "RULE",
    "SAVE_POINT",
    "SCALE",
    "SCHEMA",
    "SCHEMA_NAME",
    "SCOPE",
    "SCROLL",
    "SEARCH",
    "SECOND",
    "SECURITY",
    "SELECT",
    "SELF",
    "SENSITIVE",
    "SERIALIZABLE",
    "SERVER_NAME",
    "SESSION",
    "SESSION_USER",
    "SET",
    "SETOF",
    "SETS",
    "SHARE",
    "SHOW",
    "SIMILAR",
    "SIMPLE",
    "SIZE",
    "SOME",
    "SOURCE",
    "SPACE",
    "SPECIFIC",
    "SPECIFICTYPE",
    "SPECIFIC_NAME",
    "SQL",
    "SQLCODE",
    "SQLERROR",
    "SQLEXCEPTION",
    "SQLSTATE",
    "SQLWARNINIG",
    "STABLE",
    "START",
    "STATE",
    "STATEMENT",
    "STATIC",
    "STATISTICS",
    "STDIN",
    "STDOUT",
    "STORAGE",
    "STRICT",
    "STRUCTURE",
    "STYPE",
    "SUBCLASS_ORIGIN",
    "SUBLIST",
    "SUBSTRING",
    "SUCCEEDS",
    "SUM",
    "SYMMETRIC",
    "SYSID",
    "SYSTEM",
    "SYSTEM_USER",
    "TABLE",
    "TABLE_NAME",
    " TEMP",
    "TEMPLATE",
    "TEMPORARY",
    "TERMINATE",
    "THAN",
    "THEN",
    "TIME",
    "TIMESTAMP",
    "TIMEZONE_HOUR",
    "TIMEZONE_MINUTE",
    "TO",
    "TOAST",
    "TRAILING",
    "TRANSACTION",
    "TRANSACTIONS_COMMITTED",
    "TRANSACTIONS_ROLLED_BACK",
    "TRANSACTION_ACTIVE",
    "TRANSFORM",
    "TRANSFORMS",
    "TRANSLATE",
    "TRANSLATION",
    "TREAT",
    "TRIGGER",
    "TRIGGER_CATALOG",
    "TRIGGER_NAME",
    "TRIGGER_SCHEMA",
    "TRIM",
    "TRUE",
    "TRUNCATE",
    "TRUSTED",
    "TYPE",
    "UNCOMMITTED",
    "UNDER",
    "UNENCRYPTED",
    "UNION",
    "UNIQUE",
    "UNKNOWN",
    "UNLISTEN",
    "UNNAMED",
    "UNNEST",
    "UNTIL",
    "UPDATE",
    "UPPER",
    "USAGE",
    "USER",
    "USER_DEFINED_TYPE_CATALOG",
    "USER_DEFINED_TYPE_NAME",
    "USER_DEFINED_TYPE_SCHEMA",
    "USING",
    "VACUUM",
    "VALID",
    "VALIDATOR",
    "VALUES",
    "VARIABLE",
    "VERBOSE",
    "VERSION",
    "VERSIONS",
    "VERSIONING",
    "VIEW",
    "VOLATILE",
    "WHEN",
    "WHENEVER",
    "WHERE",
    "WITH",
    "WITHOUT",
    "WORK",
    "WRITE",
    "YEAR",
    "ZONE",
];
const SQL_DATATYPES: &[&str] = &[
    "ARRAY",
    "BIGINT",
    "BINARY",
    "BIT",
    "BLOB",
    "BOOLEAN",
    "CHAR",
    "CHARACTER",
    "DATE",
    "DEC",
    "DECIMAL",
    "FLOAT",
    "INT",
    "INTEGER",
    "INTERVAL",
    "NUMBER",
    "NUMERIC",
    "REAL",
    "SERIAL",
    "SMALLINT",
    "VARCHAR",
    "VARYING",
    "INT8",
    "SERIAL8",
    "TEXT",
];
