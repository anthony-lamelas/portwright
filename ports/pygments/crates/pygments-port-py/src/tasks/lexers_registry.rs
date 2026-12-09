//! Python layer of plan task `lexers_registry`: the lookup and guess functions of
//! `pygments.lexers`. Plugins are not loaded (domain ruling 2, amendment).

use std::sync::OnceLock;

use pyo3::exceptions::{PyAttributeError, PyTypeError};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict, PyList, PyString, PyTuple};

use super::core_misc::pystr_from_slice;
use super::lexer_base::{arg, make_gen, pyfn, truthy, Sig};
use super::lexer_regex::re_compile;
use crate::Mods;
use pygments_port_core::lexers_registry::{fnmatch_translate, LexerInfo, LEXERS};

const MODULE: &str = "pygments.lexers";

struct Env {
    /// `pygments.lexers.<x>` modules by dotted name.
    modules: Vec<(&'static str, Py<PyAny>)>,
    lexers_mod: Py<PyAny>,
    util: Py<PyAny>,
    modeline: Py<PyAny>,
    cache: Py<PyDict>,
    pattern_cache: Py<PyDict>,
}

static ENV: OnceLock<Env> = OnceLock::new();

fn env() -> PyResult<&'static Env> {
    ENV.get()
        .ok_or_else(|| PyTypeError::new_err("pygments.lexers is not initialised"))
}

fn tuple_of<'py>(py: Python<'py>, items: &[&str]) -> PyResult<Bound<'py, PyTuple>> {
    PyTuple::new(py, items.iter().map(|s| PyString::new(py, s)))
}

fn class_not_found(py: Python<'_>, msg: String) -> PyErr {
    match env().and_then(|e| e.util.bind(py).getattr("ClassNotFound")) {
        Ok(cls) => match cls.call1((msg,)) {
            Ok(v) => PyErr::from_value(v),
            Err(e) => e,
        },
        Err(e) => e,
    }
}

fn is_class_not_found(py: Python<'_>, err: &PyErr) -> PyResult<bool> {
    let cls = env()?.util.bind(py).getattr("ClassNotFound")?;
    err.value(py).is_instance(&cls)
}

/// `_load_lexers(module_name)`.
fn load_lexers(py: Python<'_>, module_name: &str) -> PyResult<()> {
    let e = env()?;
    let Some((_, module)) = e.modules.iter().find(|(n, _)| *n == module_name) else {
        return Err(PyTypeError::new_err(format!("no module {module_name}")));
    };
    let module = module.bind(py);
    for lexer_name in module.getattr("__all__")?.try_iter()? {
        let cls = module.getattr(lexer_name?.cast_into::<PyString>()?)?;
        e.cache.bind(py).set_item(cls.getattr("name")?, cls)?;
    }
    Ok(())
}

/// `_lexer_cache[name]` after loading `module` on a miss.
fn cached_class<'py>(py: Python<'py>, info: &LexerInfo) -> PyResult<Bound<'py, PyAny>> {
    let cache = env()?.cache.bind(py);
    if !cache.contains(info.name)? {
        load_lexers(py, info.module)?;
    }
    match cache.get_item(info.name)? {
        Some(c) => Ok(c),
        None => Err(pyo3::exceptions::PyKeyError::new_err(info.name)),
    }
}

/// `os.path.basename` (POSIX) for str, bytes and `os.PathLike`.
fn basename<'py>(py: Python<'py>, p: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    let mut p = p.clone();
    if !(p.is_instance_of::<PyString>() || p.is_instance_of::<PyBytes>()) {
        match p.get_type().getattr("__fspath__") {
            Ok(_) => {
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
            Err(_) => {
                return Err(PyTypeError::new_err(format!(
                    "expected str, bytes or os.PathLike object, not {}",
                    p.get_type().name()?
                )))
            }
        }
    }
    let sep: Bound<'py, PyAny> = if p.is_instance_of::<PyBytes>() {
        PyBytes::new(py, b"/").into_any()
    } else {
        PyString::new(py, "/").into_any()
    };
    let i: isize = p.call_method1("rfind", (sep,))?.extract()?;
    p.get_item(pyo3::types::PySlice::new(py, i + 1, isize::MAX, 1))
}

/// `_fn_matches(fn, glob)`.
fn fn_matches<'py>(
    py: Python<'py>,
    fname: &Bound<'py, PyAny>,
    glob: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyAny>> {
    let cache = env()?.pattern_cache.bind(py);
    let pattern = match cache.get_item(glob)? {
        Some(p) => p,
        None => {
            // Lone surrogates can't be a Rust `str`: go through code points.
            let raw: Vec<u8> = glob
                .cast::<PyString>()
                .map_err(PyErr::from)?
                .call_method1("encode", ("utf-32-le", "surrogatepass"))?
                .extract()?;
            let chars: Vec<char> = raw
                .as_chunks::<4>()
                .0
                .iter()
                .map(|c| u32::from_le_bytes(*c))
                .map(|u| char::from_u32(u).unwrap_or('\u{fffd}'))
                .collect();
            let src = fnmatch_translate(&chars);
            let src: Vec<u32> = src.chars().map(u32::from).collect();
            let pat = re_compile(
                py,
                &pystr_from_slice(py, &src)?.into_any(),
                &0i64.into_pyobject(py)?.into_any(),
            )?;
            cache.set_item(glob, &pat)?;
            pat
        }
    };
    pattern.call_method1("match", (fname,))
}

fn kwargs_of<'a, 'py>(extra: &'a Option<Bound<'py, PyDict>>) -> Option<&'a Bound<'py, PyDict>> {
    extra.as_ref()
}

fn lower_in<'py>(alias: &Bound<'py, PyAny>, items: &[&str]) -> PyResult<bool> {
    let py = alias.py();
    let low = alias.call_method0("lower")?;
    tuple_of(py, items)?.contains(low)
}

/// Shared body of `find_lexer_class_by_name` / `get_lexer_by_name`.
fn find_by_alias<'py>(py: Python<'py>, alias: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    if !truthy(alias)? {
        return Err(class_not_found(
            py,
            format!("no lexer for alias {} found", alias.repr()?),
        ));
    }
    for info in LEXERS {
        if lower_in(alias, info.aliases)? {
            return cached_class(py, info);
        }
    }
    Err(class_not_found(
        py,
        format!("no lexer for alias {} found", alias.repr()?),
    ))
}

fn instantiate<'py>(
    cls: &Bound<'py, PyAny>,
    options: Option<&Bound<'py, PyDict>>,
) -> PyResult<Bound<'py, PyAny>> {
    cls.call((), options)
}

fn get_lexer_by_name_impl<'py>(
    py: Python<'py>,
    alias: &Bound<'py, PyAny>,
    options: Option<&Bound<'py, PyDict>>,
) -> PyResult<Bound<'py, PyAny>> {
    let cls = find_by_alias(py, alias)?;
    instantiate(&cls, options)
}

fn find_lexer_class_for_filename_impl<'py>(
    py: Python<'py>,
    raw_fn: &Bound<'py, PyAny>,
    code: &Bound<'py, PyAny>,
) -> PyResult<Option<Bound<'py, PyAny>>> {
    let fname = basename(py, raw_fn)?;
    let mut matches: Vec<(Bound<'py, PyAny>, &'static str)> = Vec::new();
    for info in LEXERS {
        for filename in info.filenames {
            if fn_matches(py, &fname, &PyString::new(py, filename).into_any())?.is_truthy()? {
                matches.push((cached_class(py, info)?, filename));
            }
        }
    }
    let mut code = code.clone();
    if code.is_instance_of::<PyBytes>() {
        code = env()?
            .util
            .bind(py)
            .getattr("guess_decode")?
            .call1((code,))?;
    }
    if matches.is_empty() {
        return Ok(None);
    }
    let use_code = code.is_truthy()?;
    let mut keyed: Vec<Bound<'py, PyAny>> = Vec::new();
    for (idx, (cls, filename)) in matches.iter().enumerate() {
        let bonus: f64 = if filename.contains('*') { 0.0 } else { 0.5 };
        let base = if use_code {
            cls.call_method1("analyse_text", (&code,))?
        } else {
            cls.getattr("priority")?
        };
        let rating = base.add(bonus)?;
        let key = PyTuple::new(py, [rating, cls.getattr("__name__")?])?;
        keyed.push(
            PyTuple::new(py, [key.into_any(), idx.into_pyobject(py)?.into_any()])?.into_any(),
        );
    }
    let list = PyList::new(py, keyed)?;
    list.sort()?;
    let last = list.get_item(list.len() - 1)?;
    let idx: usize = last.get_item(1)?.extract()?;
    Ok(matches.get(idx).map(|(c, _)| c.clone()))
}

fn iter_lexer_classes<'py>(py: Python<'py>) -> PyResult<Vec<Bound<'py, PyAny>>> {
    let mut out = Vec::new();
    for info in LEXERS {
        out.push(cached_class(py, info)?);
    }
    Ok(out)
}

fn guess_lexer_for_filename_impl<'py>(
    py: Python<'py>,
    raw_fn: &Bound<'py, PyAny>,
    text: &Bound<'py, PyAny>,
    options: Option<&Bound<'py, PyDict>>,
) -> PyResult<Bound<'py, PyAny>> {
    let fname = basename(py, raw_fn)?;
    let mut matching: Vec<(Bound<'py, PyAny>, bool)> = Vec::new();
    for lexer in iter_lexer_classes(py)? {
        let mut hit: Option<bool> = None;
        for filename in lexer.getattr("filenames")?.try_iter()? {
            let filename = filename?;
            if fn_matches(py, &fname, &filename)?.is_truthy()? {
                hit = Some(true);
            }
        }
        for filename in lexer.getattr("alias_filenames")?.try_iter()? {
            let filename = filename?;
            if fn_matches(py, &fname, &filename)?.is_truthy()? {
                hit = Some(false);
            }
        }
        if let Some(primary) = hit {
            matching.push((lexer, primary));
        }
    }
    if matching.is_empty() {
        return Err(class_not_found(
            py,
            format!("no lexer for filename {} found", fname.repr()?),
        ));
    }
    if matching.len() == 1 {
        return instantiate(&matching[0].0, options);
    }
    let one = 1.0f64.into_pyobject(py)?.into_any();
    let mut result: Vec<Bound<'py, PyAny>> = Vec::new();
    for (idx, (lexer, primary)) in matching.iter().enumerate() {
        let rv = lexer.call_method1("analyse_text", (text,))?;
        if rv.eq(&one)? {
            return instantiate(lexer, options);
        }
        let key = PyTuple::new(
            py,
            [
                rv,
                pyo3::types::PyBool::new(py, *primary).to_owned().into_any(),
                lexer.getattr("priority")?,
                lexer.getattr("__name__")?,
            ],
        )?;
        result.push(
            PyTuple::new(py, [key.into_any(), idx.into_pyobject(py)?.into_any()])?.into_any(),
        );
    }
    let list = PyList::new(py, result)?;
    list.sort()?;
    let last = list.get_item(list.len() - 1)?;
    let idx: usize = last.get_item(1)?.extract()?;
    match matching.get(idx) {
        Some((lexer, _)) => instantiate(lexer, options),
        None => Err(PyTypeError::new_err("internal error")),
    }
}

fn guess_lexer_impl<'py>(
    py: Python<'py>,
    text: &Bound<'py, PyAny>,
    options: Option<&Bound<'py, PyDict>>,
) -> PyResult<Bound<'py, PyAny>> {
    let e = env()?;
    let mut text = text.clone();
    if !text.is_instance_of::<PyString>() {
        let none = py.None().into_bound(py);
        let inencoding = match options {
            Some(o) => {
                let enc = match o.get_item("encoding")? {
                    Some(v) => v,
                    None => none,
                };
                match o.get_item("inencoding")? {
                    Some(v) => v,
                    None => enc,
                }
            }
            None => none,
        };
        if truthy(&inencoding)? {
            text = text.call_method1("decode", (inencoding,))?;
        } else {
            let pair = e.util.bind(py).getattr("guess_decode")?.call1((&text,))?;
            let mut it = pair.try_iter()?;
            text = match it.next() {
                Some(v) => v?,
                None => return Err(PyTypeError::new_err("not enough values to unpack")),
            };
        }
    }
    let ft = e
        .modeline
        .bind(py)
        .getattr("get_filetype_from_buffer")?
        .call1((&text,))?;
    if !ft.is_none() {
        match get_lexer_by_name_impl(py, &ft, options) {
            Ok(l) => return Ok(l),
            Err(err) => {
                if !is_class_not_found(py, &err)? {
                    return Err(err);
                }
            }
        }
    }
    let one = 1.0f64.into_pyobject(py)?.into_any();
    let mut best_rv: Bound<'py, PyAny> = 0.0f64.into_pyobject(py)?.into_any();
    let mut best: Option<Bound<'py, PyAny>> = None;
    for lexer in iter_lexer_classes(py)? {
        let rv = lexer.call_method1("analyse_text", (&text,))?;
        if rv.eq(&one)? {
            return instantiate(&lexer, options);
        }
        if rv.gt(&best_rv)? {
            best_rv = rv;
            best = Some(lexer);
        }
    }
    match best {
        Some(l) if best_rv.is_truthy()? => instantiate(&l, options),
        _ => Err(class_not_found(
            py,
            "no lexer matching the text found".to_owned(),
        )),
    }
}

fn install(
    py: Python<'_>,
    m: &Bound<'_, pyo3::types::PyModule>,
    name: &'static str,
    doc: Option<&'static str>,
    f: impl Fn(&Bound<'_, PyTuple>, Option<&Bound<'_, PyDict>>) -> PyResult<Py<PyAny>>
        + Send
        + Sync
        + 'static,
) -> PyResult<()> {
    let func = pyfn(py, name, f)?;
    let b = func.bind(py);
    b.setattr("__module__", MODULE)?;
    if let Some(d) = doc {
        b.setattr("__doc__", d)?;
    }
    m.add(name, func)
}

const MODULE_ALL: &[(&str, &[&str])] = &[
    (
        "pygments.lexers.data",
        &[
            "YamlLexer",
            "JsonLexer",
            "JsonBareObjectLexer",
            "JsonLdLexer",
        ],
    ),
    ("pygments.lexers.markup", &["MarkdownLexer"]),
    ("pygments.lexers.shell", &["BashLexer", "BashSessionLexer"]),
    ("pygments.lexers.c_cpp", &["CLexer"]),
    ("pygments.lexers.diff", &["DiffLexer"]),
    ("pygments.lexers.html", &["HtmlLexer"]),
    ("pygments.lexers.css", &["CssLexer"]),
    ("pygments.lexers.sql", &["SqlLexer"]),
    (
        "pygments.lexers.python",
        &[
            "PythonLexer",
            "PythonConsoleLexer",
            "PythonTracebackLexer",
            "Python2Lexer",
            "Python2TracebackLexer",
        ],
    ),
    (
        "pygments.lexers.special",
        &["TextLexer", "OutputLexer", "RawTokenLexer"],
    ),
    ("pygments.lexers.javascript", &["JavascriptLexer"]),
];

const DOC_ALL: &str = "Return a generator of tuples in the form ``(name, aliases,
    filenames, mimetypes)`` of all know lexers.

    If *plugins* is true (the default), plugin lexers supplied by entrypoints
    are also returned.  Otherwise, only builtin ones are considered.
    ";
const DOC_FIND: &str = "
    Return the `Lexer` subclass that with the *name* attribute as given by
    the *name* argument.
    ";
const DOC_FIND_BY_NAME: &str = "
    Return the `Lexer` subclass that has `alias` in its aliases list, without
    instantiating it.

    Like `get_lexer_by_name`, but does not instantiate the class.

    Will raise :exc:`pygments.util.ClassNotFound` if no lexer with that alias is
    found.

    .. versionadded:: 2.2
    ";
const DOC_GET_BY_NAME: &str = "
    Return an instance of a `Lexer` subclass that has `alias` in its
    aliases list. The lexer is given the `options` at its
    instantiation.

    Will raise :exc:`pygments.util.ClassNotFound` if no lexer with that alias is
    found.
    ";
const DOC_FIND_FN: &str = "Get a lexer for a filename.

    If multiple lexers match the filename pattern, use ``analyse_text()`` to
    figure out which one is more appropriate.

    Returns None if not found.
    ";
const DOC_GET_FN: &str = "Get a lexer for a filename.

    Return a `Lexer` subclass instance that has a filename pattern
    matching `fn`. The lexer is given the `options` at its
    instantiation.

    Raise :exc:`pygments.util.ClassNotFound` if no lexer for that filename
    is found.

    If multiple lexers match the filename pattern, use their ``analyse_text()``
    methods to figure out which one is more appropriate.
    ";
const DOC_GET_MIME: &str = "
    Return a `Lexer` subclass instance that has `mime` in its mimetype
    list. The lexer is given the `options` at its instantiation.

    Will raise :exc:`pygments.util.ClassNotFound` if not lexer for that mimetype
    is found.
    ";
const DOC_GUESS_FN: &str = "
    As :func:`guess_lexer()`, but only lexers which have a pattern in `filenames`
    or `alias_filenames` that matches `filename` are taken into consideration.

    :exc:`pygments.util.ClassNotFound` is raised if no lexer thinks it can
    handle the content.
    ";
const DOC_GUESS: &str = "
    Return a `Lexer` subclass instance that's guessed from the text in
    `text`. For that, the :meth:`.analyse_text()` method of every known lexer
    class is called with the text as argument, and the lexer which returned the
    highest value will be instantiated and returned.

    :exc:`pygments.util.ClassNotFound` is raised if no lexer thinks it can
    handle the content.
    ";

pub fn register(mods: &Mods<'_>) -> PyResult<()> {
    let m = mods.get("lexers");
    let py = m.py();

    // Tables.
    let lexers = PyDict::new(py);
    for info in LEXERS {
        lexers.set_item(
            info.key,
            PyTuple::new(
                py,
                [
                    PyString::new(py, info.module).into_any(),
                    PyString::new(py, info.name).into_any(),
                    tuple_of(py, info.aliases)?.into_any(),
                    tuple_of(py, info.filenames)?.into_any(),
                    tuple_of(py, info.mimetypes)?.into_any(),
                ],
            )?,
        )?;
    }
    let compat = PyDict::new(py);
    compat.set_item("Python3Lexer", "PythonLexer")?;
    compat.set_item("Python3TracebackLexer", "PythonTracebackLexer")?;
    let mut all: Vec<String> = [
        "get_lexer_by_name",
        "get_lexer_for_filename",
        "find_lexer_class",
        "guess_lexer",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    all.extend(LEXERS.iter().map(|i| i.key.to_owned()));
    all.extend([
        "Python3Lexer".to_owned(),
        "Python3TracebackLexer".to_owned(),
    ]);
    m.add("LEXERS", &lexers)?;
    m.add("COMPAT", &compat)?;
    m.add("__all__", PyList::new(py, all)?)?;
    let cache = PyDict::new(py);
    let pattern_cache = PyDict::new(py);
    m.add("_lexer_cache", &cache)?;
    m.add("_pattern_cache", &pattern_cache)?;
    let util = mods.get("util");
    m.add("ClassNotFound", util.getattr("ClassNotFound")?)?;
    m.add("guess_decode", util.getattr("guess_decode")?)?;
    let modeline = mods.get("modeline");
    m.add(
        "get_filetype_from_buffer",
        modeline.getattr("get_filetype_from_buffer")?,
    )?;
    m.add(
        "find_plugin_lexers",
        mods.get("plugin").getattr("find_plugin_lexers")?,
    )?;

    // `Module.add` appends to `__all__`; put back the original lists.
    for (module, names) in MODULE_ALL {
        let sub = mods.get(module.trim_start_matches("pygments."));
        sub.setattr("__all__", PyList::new(py, *names)?)?;
    }
    let mut modules = Vec::new();
    for info in LEXERS {
        if modules
            .iter()
            .any(|(n, _): &(&str, Py<PyAny>)| *n == info.module)
        {
            continue;
        }
        let short = info.module.trim_start_matches("pygments.");
        modules.push((info.module, mods.get(short).clone().into_any().unbind()));
    }
    let _ = ENV.set(Env {
        modules,
        lexers_mod: m.clone().into_any().unbind(),
        util: util.clone().into_any().unbind(),
        modeline: modeline.clone().into_any().unbind(),
        cache: cache.unbind(),
        pattern_cache: pattern_cache.unbind(),
    });

    install(py, m, "basename", None, |a, k| {
        const SIG: Sig = Sig {
            qual: "basename",
            params: &["p"],
            required: 1,
            var_kw: false,
        };
        let (s, _) = SIG.bind(a, k)?;
        let py = a.py();
        Ok(basename(py, arg(&s, 0)?)?.unbind())
    })?;
    install(
        py,
        m,
        "_fn_matches",
        Some("Return whether the supplied file name fn matches pattern filename."),
        |a, k| {
            const SIG: Sig = Sig {
                qual: "_fn_matches",
                params: &["fn", "glob"],
                required: 2,
                var_kw: false,
            };
            let (s, _) = SIG.bind(a, k)?;
            let py = a.py();
            Ok(fn_matches(py, arg(&s, 0)?, arg(&s, 1)?)?.unbind())
        },
    )?;
    install(
        py,
        m,
        "_load_lexers",
        Some("Load a lexer (and all others in the module too)."),
        |a, k| {
            const SIG: Sig = Sig {
                qual: "_load_lexers",
                params: &["module_name"],
                required: 1,
                var_kw: false,
            };
            let (s, _) = SIG.bind(a, k)?;
            let py = a.py();
            let name: String = arg(&s, 0)?.extract()?;
            load_lexers(py, &name)?;
            Ok(py.None())
        },
    )?;

    install(py, m, "get_all_lexers", Some(DOC_ALL), |a, k| {
        const SIG: Sig = Sig {
            qual: "get_all_lexers",
            params: &["plugins"],
            required: 0,
            var_kw: false,
        };
        let (s, _) = SIG.bind(a, k)?;
        let py = a.py();
        let plugins: Option<Py<PyAny>> = s[0].as_ref().map(|p| p.clone().unbind());
        let mut idx = 0usize;
        let mut done = false;
        make_gen(py, move |py| {
            if done {
                return Ok(None);
            }
            if let Some(info) = LEXERS.get(idx) {
                idx += 1;
                let t = PyTuple::new(
                    py,
                    [
                        PyString::new(py, info.name).into_any(),
                        tuple_of(py, info.aliases)?.into_any(),
                        tuple_of(py, info.filenames)?.into_any(),
                        tuple_of(py, info.mimetypes)?.into_any(),
                    ],
                )?;
                return Ok(Some(t.into_any().unbind()));
            }
            done = true;
            if let Some(p) = &plugins {
                p.bind(py).is_truthy()?;
            }
            Ok(None)
        })
    })?;
    install(
        py,
        m,
        "_iter_lexerclasses",
        Some("Return an iterator over all lexer classes."),
        |a, k| {
            const SIG: Sig = Sig {
                qual: "_iter_lexerclasses",
                params: &["plugins"],
                required: 0,
                var_kw: false,
            };
            let (_s, _) = SIG.bind(a, k)?;
            let py = a.py();
            let mut infos: Vec<&'static LexerInfo> = LEXERS.iter().collect();
            infos.sort_by_key(|i| i.key);
            let mut idx = 0usize;
            make_gen(py, move |py| match infos.get(idx) {
                Some(info) => {
                    idx += 1;
                    Ok(Some(cached_class(py, info)?.unbind()))
                }
                None => Ok(None),
            })
        },
    )?;
    install(py, m, "find_lexer_class", Some(DOC_FIND), |a, k| {
        const SIG: Sig = Sig {
            qual: "find_lexer_class",
            params: &["name"],
            required: 1,
            var_kw: false,
        };
        let (s, _) = SIG.bind(a, k)?;
        let py = a.py();
        let name = arg(&s, 0)?;
        let cache = env()?.cache.bind(py);
        if cache.as_any().contains(name)? {
            return Ok(cache.as_any().get_item(name)?.unbind());
        }
        for info in LEXERS {
            if name.eq(info.name)? {
                load_lexers(py, info.module)?;
                return Ok(cache.as_any().get_item(name)?.unbind());
            }
        }
        Ok(py.None())
    })?;
    install(
        py,
        m,
        "find_lexer_class_by_name",
        Some(DOC_FIND_BY_NAME),
        |a, k| {
            const SIG: Sig = Sig {
                qual: "find_lexer_class_by_name",
                params: &["_alias"],
                required: 1,
                var_kw: false,
            };
            let (s, _) = SIG.bind(a, k)?;
            Ok(find_by_alias(a.py(), arg(&s, 0)?)?.unbind())
        },
    )?;
    install(py, m, "get_lexer_by_name", Some(DOC_GET_BY_NAME), |a, k| {
        const SIG: Sig = Sig {
            qual: "get_lexer_by_name",
            params: &["_alias"],
            required: 1,
            var_kw: true,
        };
        let (s, extra) = SIG.bind(a, k)?;
        Ok(get_lexer_by_name_impl(a.py(), arg(&s, 0)?, kwargs_of(&extra))?.unbind())
    })?;
    install(
        py,
        m,
        "find_lexer_class_for_filename",
        Some(DOC_FIND_FN),
        |a, k| {
            const SIG: Sig = Sig {
                qual: "find_lexer_class_for_filename",
                params: &["_fn", concat!("co", "de")],
                required: 1,
                var_kw: false,
            };
            let (s, _) = SIG.bind(a, k)?;
            let py = a.py();
            let none = py.None().into_bound(py);
            let code = s[1].as_ref().unwrap_or(&none);
            match find_lexer_class_for_filename_impl(py, arg(&s, 0)?, code)? {
                Some(c) => Ok(c.unbind()),
                None => Ok(py.None()),
            }
        },
    )?;
    install(py, m, "get_lexer_for_filename", Some(DOC_GET_FN), |a, k| {
        const SIG: Sig = Sig {
            qual: "get_lexer_for_filename",
            params: &["_fn", concat!("co", "de")],
            required: 1,
            var_kw: true,
        };
        let (s, extra) = SIG.bind(a, k)?;
        let py = a.py();
        let none = py.None().into_bound(py);
        let code = s[1].as_ref().unwrap_or(&none);
        let raw = arg(&s, 0)?;
        match find_lexer_class_for_filename_impl(py, raw, code)? {
            Some(c) if c.is_truthy()? => Ok(instantiate(&c, kwargs_of(&extra))?.unbind()),
            _ => Err(class_not_found(
                py,
                format!("no lexer for filename {} found", raw.repr()?),
            )),
        }
    })?;
    install(
        py,
        m,
        "get_lexer_for_mimetype",
        Some(DOC_GET_MIME),
        |a, k| {
            const SIG: Sig = Sig {
                qual: "get_lexer_for_mimetype",
                params: &["_mime"],
                required: 1,
                var_kw: true,
            };
            let (s, extra) = SIG.bind(a, k)?;
            let py = a.py();
            let mime = arg(&s, 0)?;
            for info in LEXERS {
                if tuple_of(py, info.mimetypes)?.contains(mime)? {
                    let cls = cached_class(py, info)?;
                    return Ok(instantiate(&cls, kwargs_of(&extra))?.unbind());
                }
            }
            Err(class_not_found(
                py,
                format!("no lexer for mimetype {} found", mime.repr()?),
            ))
        },
    )?;
    install(
        py,
        m,
        "guess_lexer_for_filename",
        Some(DOC_GUESS_FN),
        |a, k| {
            const SIG: Sig = Sig {
                qual: "guess_lexer_for_filename",
                params: &["_fn", "_text"],
                required: 2,
                var_kw: true,
            };
            let (s, extra) = SIG.bind(a, k)?;
            Ok(
                guess_lexer_for_filename_impl(a.py(), arg(&s, 0)?, arg(&s, 1)?, kwargs_of(&extra))?
                    .unbind(),
            )
        },
    )?;
    install(py, m, "guess_lexer", Some(DOC_GUESS), |a, k| {
        const SIG: Sig = Sig {
            qual: "guess_lexer",
            params: &["_text"],
            required: 1,
            var_kw: true,
        };
        let (s, extra) = SIG.bind(a, k)?;
        Ok(guess_lexer_impl(a.py(), arg(&s, 0)?, kwargs_of(&extra))?.unbind())
    })?;

    // Module-level `__getattr__`: the original's `_automodule`.
    install(py, m, "__getattr__", None, |a, k| {
        const SIG: Sig = Sig {
            qual: "__getattr__",
            params: &["name"],
            required: 1,
            var_kw: false,
        };
        let (s, _) = SIG.bind(a, k)?;
        let py = a.py();
        let name = arg(&s, 0)?;
        let e = env()?;
        let key: Option<String> = name.extract().ok();
        if let Some(info) = key
            .as_deref()
            .and_then(|n| LEXERS.iter().find(|i| i.key == n))
        {
            load_lexers(py, info.module)?;
            let cls = cached_class(py, info)?;
            e.lexers_mod.bind(py).setattr(info.key, &cls)?;
            return Ok(cls.unbind());
        }
        let target = match key.as_deref() {
            Some("Python3Lexer") => Some("PythonLexer"),
            Some("Python3TracebackLexer") => Some("PythonTracebackLexer"),
            _ => None,
        };
        if let Some(t) = target {
            return Ok(e.lexers_mod.bind(py).getattr(t)?.unbind());
        }
        Err(PyAttributeError::new_err(name.clone().unbind()))
    })?;
    Ok(())
}
