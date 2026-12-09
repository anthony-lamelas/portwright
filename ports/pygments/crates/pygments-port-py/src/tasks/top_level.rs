//! Python layer of plan task `top_level`: `pygments.lex/format/highlight` and
//! the `pygments.formatters` registry functions.
//!
//! Third-party plugins are looked up through `pygments.plugin`, which finds none.

use std::sync::OnceLock;

use pyo3::exceptions::{PyAttributeError, PyTypeError};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict, PyList, PyString, PyTuple, PyType};

use crate::Mods;

/// One entry of `FORMATTERS`: key, module, name, aliases, filenames, doc.
type Info = (
    &'static str,
    &'static str,
    &'static str,
    &'static [&'static str],
    &'static [&'static str],
    &'static str,
);

const FORMATTERS: &[Info] = &[
    ("HtmlFormatter", "pygments.formatters.html", "HTML", &["html"], &["*.html", "*.htm"],
     "Format tokens as HTML 4 ``<span>`` tags. By default, the content is enclosed in a ``<pre>`` tag, itself wrapped in a ``<div>`` tag (but see the `nowrap` option). The ``<div>``'s CSS class can be set by the `cssclass` option."),
    ("NullFormatter", "pygments.formatters.other", "Text only", &["text", "null"], &["*.txt"],
     "Output the text unchanged without any formatting."),
    ("RawTokenFormatter", "pygments.formatters.other", "Raw tokens", &["raw", "tokens"], &["*.raw"],
     "Format tokens as a raw representation for storing token streams."),
    ("Terminal256Formatter", "pygments.formatters.terminal256", "Terminal256", &["terminal256", "console256", "256"], &[],
     "Format tokens with ANSI color sequences, for output in a 256-color terminal or console.  Like in `TerminalFormatter` color sequences are terminated at newlines, so that paging the output works correctly."),
    ("TerminalFormatter", "pygments.formatters.terminal", "Terminal", &["terminal", "console"], &[],
     "Format tokens with ANSI color sequences, for output in a text console. Color sequences are terminated at newlines, so that paging the output works correctly."),
    ("TerminalTrueColorFormatter", "pygments.formatters.terminal256", "TerminalTrueColor", &["terminal16m", "console16m", "16m"], &[],
     "Format tokens with ANSI color sequences, for output in a true-color terminal or console.  Like in `TerminalFormatter` color sequences are terminated at newlines, so that paging the output works correctly."),
    ("TestcaseFormatter", "pygments.formatters.other", "Testcase", &["testcase"], &[],
     "Format tokens as appropriate for a new testcase."),
];

struct Env {
    modules: Vec<(&'static str, Py<PyAny>)>,
    util: Py<PyAny>,
    plugin: Py<PyAny>,
    lexer: Py<PyAny>,
    formatter: Py<PyAny>,
}

static ENV: OnceLock<Env> = OnceLock::new();

fn env() -> PyResult<&'static Env> {
    ENV.get()
        .ok_or_else(|| PyTypeError::new_err("pygments is not initialised"))
}

fn builtin<'py>(py: Python<'py>, name: &str) -> PyResult<Bound<'py, PyAny>> {
    py.import("builtins")?.getattr(name)
}

// ---- minimal in-memory files (the bindings may not import `io`) ----

#[pyclass(name = "StringIO", module = "_io")]
struct StringIo {
    parts: Vec<Py<PyAny>>,
}

#[pymethods]
impl StringIo {
    fn flush(&self) {}

    fn close(&self) {}

    #[new]
    fn new() -> Self {
        Self { parts: Vec::new() }
    }

    fn write(&mut self, s: &Bound<'_, PyAny>) -> PyResult<usize> {
        if !s.is_instance_of::<PyString>() {
            return Err(PyTypeError::new_err(format!(
                "string argument expected, got '{}'",
                s.get_type().name()?
            )));
        }
        let n = s.len()?;
        self.parts.push(s.clone().unbind());
        Ok(n)
    }

    fn getvalue<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let parts: Vec<Bound<'py, PyAny>> = self.parts.iter().map(|p| p.bind(py).clone()).collect();
        PyString::new(py, "").call_method1("join", (parts,))
    }
}

#[pyclass(name = "BytesIO", module = "_io")]
struct BytesIo {
    data: Vec<u8>,
}

#[pymethods]
impl BytesIo {
    fn flush(&self) {}

    fn close(&self) {}

    #[new]
    fn new() -> Self {
        Self { data: Vec::new() }
    }

    fn write(&mut self, b: &Bound<'_, PyAny>) -> PyResult<usize> {
        let py = b.py();
        if b.is_instance_of::<PyString>() {
            return Err(PyTypeError::new_err(
                "a bytes-like object is required, not 'str'",
            ));
        }
        let bytes = builtin(py, "bytes")?.call1((b,))?;
        let v: Vec<u8> = bytes.extract()?;
        let n = v.len();
        self.data.extend_from_slice(&v);
        Ok(n)
    }

    fn getvalue<'py>(&self, py: Python<'py>) -> Bound<'py, PyBytes> {
        PyBytes::new(py, &self.data)
    }
}

// ---- pygments.lex / format / highlight ----

fn is_class_of(py: Python<'_>, obj: &Bound<'_, PyAny>, base: &Bound<'_, PyAny>) -> PyResult<bool> {
    if !obj.is_instance_of::<PyType>() {
        return Ok(false);
    }
    builtin(py, "issubclass")?.call1((obj, base))?.is_truthy()
}

fn lex_impl<'py>(
    py: Python<'py>,
    code: &Bound<'py, PyAny>,
    lexer: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyAny>> {
    match lexer.call_method1("get_tokens", (code,)) {
        Ok(v) => Ok(v),
        Err(e) if e.is_instance_of::<PyTypeError>(py) => {
            let base = env()?.lexer.bind(py).getattr("RegexLexer")?;
            if is_class_of(py, lexer, &base)? {
                return Err(PyTypeError::new_err(
                    "lex() argument must be a lexer instance, not a class",
                ));
            }
            Err(e)
        }
        Err(e) => Err(e),
    }
}

fn format_impl<'py>(
    py: Python<'py>,
    tokens: &Bound<'py, PyAny>,
    formatter: &Bound<'py, PyAny>,
    outfile: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyAny>> {
    let run = || -> PyResult<Bound<'py, PyAny>> {
        if !outfile.is_truthy()? {
            let enc = match formatter.getattr("encoding") {
                Ok(v) => Some(v),
                Err(e) if e.is_instance_of::<PyAttributeError>(py) => None,
                Err(e) => return Err(e),
            };
            let real: Bound<'py, PyAny> = match enc {
                Some(v) if v.is_truthy()? => Bound::new(py, BytesIo::new())?.into_any(),
                _ => Bound::new(py, StringIo::new())?.into_any(),
            };
            formatter.call_method1("format", (tokens, &real))?;
            real.call_method0("getvalue")
        } else {
            formatter.call_method1("format", (tokens, outfile))?;
            Ok(py.None().into_bound(py))
        }
    };
    match run() {
        Ok(v) => Ok(v),
        Err(e) if e.is_instance_of::<PyTypeError>(py) => {
            let base = env()?.formatter.bind(py).getattr("Formatter")?;
            if is_class_of(py, formatter, &base)? {
                return Err(PyTypeError::new_err(
                    "format() argument must be a formatter instance, not a class",
                ));
            }
            Err(e)
        }
        Err(e) => Err(e),
    }
}

#[pyfunction]
fn lex<'py>(
    py: Python<'py>,
    code: &Bound<'py, PyAny>,
    lexer: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyAny>> {
    lex_impl(py, code, lexer)
}

#[pyfunction]
#[pyo3(name = "format", signature = (tokens, formatter, outfile=None))]
fn format_<'py>(
    py: Python<'py>,
    tokens: &Bound<'py, PyAny>,
    formatter: &Bound<'py, PyAny>,
    outfile: Option<&Bound<'py, PyAny>>,
) -> PyResult<Bound<'py, PyAny>> {
    let none = py.None().into_bound(py);
    format_impl(py, tokens, formatter, outfile.unwrap_or(&none))
}

#[pyfunction]
#[pyo3(signature = (code, lexer, formatter, outfile=None))]
fn highlight<'py>(
    py: Python<'py>,
    code: &Bound<'py, PyAny>,
    lexer: &Bound<'py, PyAny>,
    formatter: &Bound<'py, PyAny>,
    outfile: Option<&Bound<'py, PyAny>>,
) -> PyResult<Bound<'py, PyAny>> {
    let none = py.None().into_bound(py);
    let tokens = lex_impl(py, code, lexer)?;
    format_impl(py, &tokens, formatter, outfile.unwrap_or(&none))
}

// ---- pygments.formatters ----

fn class_not_found(py: Python<'_>, msg: String) -> PyErr {
    match env().and_then(|e| e.util.bind(py).getattr("ClassNotFound")) {
        Ok(cls) => match cls.call1((msg,)) {
            Ok(v) => PyErr::from_value(v),
            Err(e) => e,
        },
        Err(e) => e,
    }
}

fn cls_of<'py>(py: Python<'py>, info: &Info) -> PyResult<Bound<'py, PyAny>> {
    let e = env()?;
    let Some((_, m)) = e.modules.iter().find(|(n, _)| *n == info.1) else {
        return Err(PyTypeError::new_err("no formatter module"));
    };
    m.bind(py).getattr(info.0)
}

fn plugin_formatters<'py>(
    py: Python<'py>,
) -> PyResult<Vec<(Bound<'py, PyAny>, Bound<'py, PyAny>)>> {
    let it = env()?
        .plugin
        .bind(py)
        .getattr("find_plugin_formatters")?
        .call0()?;
    let mut out = Vec::new();
    for item in it.try_iter()? {
        let item = item?;
        out.push((item.get_item(0)?, item.get_item(1)?));
    }
    Ok(out)
}

#[pyfunction]
fn get_all_formatters<'py>(py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
    let mut v = Vec::new();
    for info in FORMATTERS {
        v.push(cls_of(py, info)?);
    }
    for (_, f) in plugin_formatters(py)? {
        v.push(f);
    }
    PyList::new(py, v)?.try_iter().map(|i| i.into_any())
}

fn find_class<'py>(
    py: Python<'py>,
    alias: &Bound<'py, PyAny>,
) -> PyResult<Option<Bound<'py, PyAny>>> {
    for info in FORMATTERS {
        let aliases = PyTuple::new(py, info.3.iter().map(|s| PyString::new(py, s)))?;
        if aliases.contains(alias)? {
            return Ok(Some(cls_of(py, info)?));
        }
    }
    for (_, cls) in plugin_formatters(py)? {
        if cls.getattr("aliases")?.contains(alias)? {
            return Ok(Some(cls));
        }
    }
    Ok(None)
}

#[pyfunction]
fn find_formatter_class<'py>(
    py: Python<'py>,
    alias: &Bound<'py, PyAny>,
) -> PyResult<Option<Bound<'py, PyAny>>> {
    find_class(py, alias)
}

#[pyfunction]
#[pyo3(signature = (_alias, **options))]
fn get_formatter_by_name<'py>(
    py: Python<'py>,
    _alias: &Bound<'py, PyAny>,
    options: Option<&Bound<'py, PyDict>>,
) -> PyResult<Bound<'py, PyAny>> {
    let Some(cls) = find_class(py, _alias)? else {
        return Err(class_not_found(
            py,
            format!("no formatter found for name {}", _alias.repr()?),
        ));
    };
    cls.call((), options)
}

/// `os.path.basename` for str, bytes and path-like objects.
fn basename<'py>(py: Python<'py>, p: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    let mut p = p.clone();
    if !(p.is_instance_of::<PyString>() || p.is_instance_of::<PyBytes>()) {
        if p.get_type().getattr("__fspath__").is_err() {
            return Err(PyTypeError::new_err(format!(
                "expected str, bytes or os.PathLike object, not {}",
                p.get_type().name()?
            )));
        }
        let r = p.call_method0("__fspath__")?;
        if !(r.is_instance_of::<PyString>() || r.is_instance_of::<PyBytes>()) {
            return Err(PyTypeError::new_err(format!(
                "expected {}.__fspath__() to return str or bytes, not {}",
                p.get_type().name()?,
                r.get_type().name()?
            )));
        }
        p = r;
    }
    let sep: Bound<'py, PyAny> = if p.is_instance_of::<PyBytes>() {
        PyBytes::new(py, b"/").into_any()
    } else {
        PyString::new(py, "/").into_any()
    };
    let i: isize = p.call_method1("rfind", (sep,))?.extract()?;
    p.get_item(pyo3::types::PySlice::new(py, i + 1, isize::MAX, 1))
}

/// `fnmatch.translate(glob)` + `match`, with `*`, `?` and literal characters
/// (DOTALL, case-sensitive).
fn glob_match(text: &[char], glob: &[char]) -> bool {
    match glob.split_first() {
        None => text.is_empty(),
        Some(('*', rest)) => (0..=text.len()).any(|i| glob_match(&text[i..], rest)),
        Some(('?', rest)) => !text.is_empty() && glob_match(&text[1..], rest),
        Some((c, rest)) => text.first() == Some(c) && glob_match(&text[1..], rest),
    }
}

fn fn_matches(fname: &Bound<'_, PyAny>, glob: &str) -> PyResult<bool> {
    if !fname.is_instance_of::<PyString>() {
        return Err(PyTypeError::new_err(
            "cannot use a string pattern on a bytes-like object",
        ));
    }
    let s: String = fname.extract().unwrap_or_else(|_| {
        fname
            .str()
            .map(|v| v.to_string_lossy().into_owned())
            .unwrap_or_default()
    });
    let t: Vec<char> = s.chars().collect();
    let g: Vec<char> = glob.chars().collect();
    Ok(glob_match(&t, &g))
}

#[pyfunction]
#[pyo3(signature = (fn_, **options))]
fn get_formatter_for_filename<'py>(
    py: Python<'py>,
    fn_: &Bound<'py, PyAny>,
    options: Option<&Bound<'py, PyDict>>,
) -> PyResult<Bound<'py, PyAny>> {
    let fname = basename(py, fn_)?;
    for info in FORMATTERS {
        for pat in info.4 {
            if fn_matches(&fname, pat)? {
                return cls_of(py, info)?.call((), options);
            }
        }
    }
    for (_, cls) in plugin_formatters(py)? {
        for pat in cls.getattr("filenames")?.try_iter()? {
            let pat: String = pat?.extract()?;
            if fn_matches(&fname, &pat)? {
                return cls.call((), options);
            }
        }
    }
    Err(class_not_found(
        py,
        format!("no formatter found for file name {}", fname.repr()?),
    ))
}

const LEX_DOC: &str = "\n    Lex `code` with the `lexer` (must be a `Lexer` instance)\n    and return an iterable of tokens. Currently, this only calls\n    `lexer.get_tokens()`.\n    ";
const FORMAT_DOC: &str = "\n    Format ``tokens`` (an iterable of tokens) with the formatter ``formatter``\n    (a `Formatter` instance).\n\n    If ``outfile`` is given and a valid file object (an object with a\n    ``write`` method), the result will be written to it, otherwise it\n    is returned as a string.\n    ";
const HIGHLIGHT_DOC: &str = "\n    This is the most high-level highlighting function. It combines `lex` and\n    `format` in one function.\n    ";

/// Adds this task's functions to their modules.
pub fn register(mods: &Mods<'_>) -> PyResult<()> {
    let py = mods.root().py();
    let root = mods.root();
    let fs = mods.get("formatters");

    let mut modules = Vec::new();
    for info in FORMATTERS {
        if modules
            .iter()
            .any(|(n, _): &(&str, Py<PyAny>)| *n == info.1)
        {
            continue;
        }
        let short = info.1.trim_start_matches("pygments.");
        modules.push((info.1, mods.get(short).clone().into_any().unbind()));
    }
    let _ = ENV.set(Env {
        modules,
        util: mods.get("util").clone().into_any().unbind(),
        plugin: mods.get("plugin").clone().into_any().unbind(),
        lexer: mods.get("lexer").clone().into_any().unbind(),
        formatter: mods.get("formatter").clone().into_any().unbind(),
    });

    let put = |m: &Bound<'_, pyo3::types::PyModule>,
               f: Bound<'_, pyo3::types::PyCFunction>,
               modname: &str,
               doc: Option<&str>|
     -> PyResult<()> {
        let name: String = f.getattr("__name__")?.extract()?;
        let inner = f.clone().unbind();
        let wrapped = super::lexer_base::pyfn(py, &name, move |a, k| {
            Ok(inner.bind(a.py()).call(a, k)?.unbind())
        })?;
        let w = wrapped.bind(py);
        w.setattr("__module__", modname)?;
        if let Some(d) = doc {
            w.setattr("__doc__", d)?;
        }
        m.setattr(name.as_str(), w)
    };
    put(
        root,
        wrap_pyfunction!(lex, root)?,
        "pygments",
        Some(LEX_DOC),
    )?;
    put(
        root,
        wrap_pyfunction!(format_, root)?,
        "pygments",
        Some(FORMAT_DOC),
    )?;
    put(
        root,
        wrap_pyfunction!(highlight, root)?,
        "pygments",
        Some(HIGHLIGHT_DOC),
    )?;

    let fm = "pygments.formatters";
    put(
        fs,
        wrap_pyfunction!(get_all_formatters, fs)?,
        fm,
        Some("Return a generator for all formatter classes."),
    )?;
    put(
        fs,
        wrap_pyfunction!(find_formatter_class, fs)?,
        fm,
        Some("Lookup a formatter by alias.\n\n    Returns None if not found.\n    "),
    )?;
    put(fs, wrap_pyfunction!(get_formatter_by_name, fs)?, fm,
        Some("\n    Return an instance of a :class:`.Formatter` subclass that has `alias` in its\n    aliases list. The formatter is given the `options` at its instantiation.\n\n    Will raise :exc:`pygments.util.ClassNotFound` if no formatter with that\n    alias is found.\n    "))?;
    put(fs, wrap_pyfunction!(get_formatter_for_filename, fs)?, fm,
        Some("\n    Return a :class:`.Formatter` subclass instance that has a filename pattern\n    matching `fn`. The formatter is given the `options` at its instantiation.\n\n    Will raise :exc:`pygments.util.ClassNotFound` if no formatter for that filename\n    is found.\n    "))?;

    let mut all: Vec<&str> = vec![
        "get_formatter_by_name",
        "get_formatter_for_filename",
        "get_all_formatters",
    ];
    let table = PyDict::new(py);
    for info in FORMATTERS {
        all.push(info.0);
        fs.setattr(info.0, cls_of(py, info)?)?;
        let aliases = PyTuple::new(py, info.3.iter().map(|s| PyString::new(py, s)))?;
        let files = PyTuple::new(py, info.4.iter().map(|s| PyString::new(py, s)))?;
        table.set_item(info.0, (info.1, info.2, aliases, files, info.5))?;
    }
    fs.setattr("__all__", PyList::new(py, all)?)?;
    fs.setattr("FORMATTERS", table)?;
    fs.setattr("ClassNotFound", mods.get("util").getattr("ClassNotFound")?)?;
    fs.setattr(
        "find_plugin_formatters",
        mods.get("plugin").getattr("find_plugin_formatters")?,
    )?;
    fs.setattr("_formatter_cache", PyDict::new(py))?;
    fs.setattr("_pattern_cache", PyDict::new(py))?;
    reexport_imports(mods)?;
    Ok(())
}

/// Names the original modules import from sibling modules (`from pygments.x import y`),
/// which callers can reach as attributes of the importing module.
fn reexport_imports(mods: &Mods<'_>) -> PyResult<()> {
    let mut table: Vec<(&str, &str, Vec<&str>)> = vec![
        (
            "filters",
            "token",
            vec![
                "String",
                "Comment",
                "Keyword",
                "Name",
                "Error",
                "Whitespace",
                "string_to_tokentype",
            ],
        ),
        ("filters", "filter", vec!["Filter"]),
        (
            "filters",
            "util",
            vec![
                "get_list_opt",
                "get_int_opt",
                "get_bool_opt",
                "get_choice_opt",
                "ClassNotFound",
                "OptionError",
            ],
        ),
        ("filters", "plugin", vec!["find_plugin_filters"]),
        ("formatter", "util", vec!["get_bool_opt"]),
        ("formatter", "styles", vec!["get_style_by_name"]),
        ("formatters.html", "formatter", vec!["Formatter"]),
        (
            "formatters.html",
            "token",
            vec!["Token", "Text", "STANDARD_TYPES"],
        ),
        (
            "formatters.html",
            "util",
            vec!["get_bool_opt", "get_int_opt", "get_list_opt"],
        ),
        ("formatters.other", "formatter", vec!["Formatter"]),
        ("formatters.other", "util", vec!["get_choice_opt"]),
        ("formatters.other", "token", vec!["Token"]),
        ("formatters.other", "console", vec!["colorize"]),
        ("formatters.terminal", "formatter", vec!["Formatter"]),
        (
            "formatters.terminal",
            "token",
            vec![
                "Keyword",
                "Name",
                "Comment",
                "String",
                "Error",
                "Number",
                "Operator",
                "Generic",
                "Token",
                "Whitespace",
            ],
        ),
        ("formatters.terminal", "console", vec!["ansiformat"]),
        ("formatters.terminal", "util", vec!["get_choice_opt"]),
        ("formatters.terminal256", "formatter", vec!["Formatter"]),
        ("formatters.terminal256", "console", vec!["codes"]),
        ("formatters.terminal256", "style", vec!["ansicolors"]),
        ("lexer", "filter", vec!["apply_filters", "Filter"]),
        ("lexer", "filters", vec!["get_filter_by_name"]),
        (
            "lexer",
            "util",
            vec![
                "get_bool_opt",
                "get_int_opt",
                "get_list_opt",
                "make_analysator",
                "guess_decode",
            ],
        ),
        (
            "lexers.special",
            "token",
            vec!["Token", "Error", "Text", "Generic"],
        ),
        ("lexers.special", "util", vec!["get_choice_opt"]),
        ("style", "token", vec!["Token", "STANDARD_TYPES"]),
    ];
    for (dst, src, names) in table.drain(..) {
        let (d, s) = (mods.get(dst), mods.get(src));
        for name in names {
            if d.hasattr(name)? {
                continue;
            }
            if let Ok(v) = s.getattr(name) {
                d.setattr(name, v)?;
            }
        }
    }
    let style_cls = mods.get("style").getattr("Style");
    if let Ok(style_cls) = style_cls {
        for md in pygments_port_core::styles_data::MODULES {
            let m = mods.get(&format!("styles.{}", md.module));
            if !m.dict().contains("Style")? {
                m.setattr("Style", &style_cls)?;
            }
        }
    }
    Ok(())
}
