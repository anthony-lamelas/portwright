//! Python layer of plan task `lexer_base`: `pygments.lexer` (`LexerMeta`, `Lexer`,
//! `DelegatingLexer`, `line_re`) and `pygments.lexers.special`.
//!
//! The classes are created at runtime through `LexerMeta`, like `StyleMeta` in `style.rs`;
//! their methods are native functions wrapped in [`PyFunc`], which binds like a Python
//! function does.

use std::collections::VecDeque;
use std::sync::Arc;

use pygments_port_core::decompress::{bz2_decompress, gzip_decompress, DecompressError};
use pygments_port_core::lexer_base::{
    is_space, literal_eval_str_names, next_line, preprocess, Literal, Preprocess,
};
use pyo3::exceptions::{
    PyEOFError, PyImportError, PyNotImplementedError, PyOSError, PyTypeError, PyValueError,
};
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::{PyByteArray, PyBytes, PyCFunction, PyDict, PyList, PyString, PyTuple, PyType};

use super::core_misc::{pystr_from_slice, pystr_to_vec};
use crate::Mods;

include!("lexer_base_docs.rs");

type NativeFn =
    dyn Fn(&Bound<'_, PyTuple>, Option<&Bound<'_, PyDict>>) -> PyResult<Py<PyAny>> + Send + Sync;

/// A plain function stored in a class: callable on its own, binds like a method.
#[pyclass(name = "function", module = "builtins", dict)]
pub(super) struct PyFunc {
    qualname: String,
    f: Arc<NativeFn>,
}

#[pymethods]
impl PyFunc {
    #[pyo3(signature = (*args, **kwargs))]
    fn __call__(
        &self,
        args: &Bound<'_, PyTuple>,
        kwargs: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<Py<PyAny>> {
        (self.f)(args, kwargs)
    }

    fn __get__(
        slf: &Bound<'_, Self>,
        obj: Option<&Bound<'_, PyAny>>,
        _owner: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Py<PyAny>> {
        let py = slf.py();
        let Some(obj) = obj.filter(|o| !o.is_none()) else {
            return Ok(slf.clone().into_any().unbind());
        };
        let f = slf.borrow().f.clone();
        let obj = obj.clone().unbind();
        let bound = PyCFunction::new_closure(
            py,
            None,
            None,
            move |args: &Bound<'_, PyTuple>, kwargs: Option<&Bound<'_, PyDict>>| {
                let py = args.py();
                let mut full = vec![obj.clone_ref(py)];
                full.extend(args.iter().map(Bound::unbind));
                f(&PyTuple::new(py, full)?, kwargs)
            },
        )?;
        Ok(bound.into_any().unbind())
    }

    #[getter]
    fn __name__(&self) -> &str {
        self.qualname.rsplit('.').next().unwrap_or(&self.qualname)
    }

    fn __repr__(slf: &Bound<'_, Self>) -> String {
        format!(
            "<function {} at {:#x}>",
            slf.borrow().qualname,
            slf.as_ptr() as usize
        )
    }

    #[getter]
    fn __qualname__(&self) -> &str {
        &self.qualname
    }
}

pub(super) fn pyfn(
    py: Python<'_>,
    qualname: &str,
    f: impl Fn(&Bound<'_, PyTuple>, Option<&Bound<'_, PyDict>>) -> PyResult<Py<PyAny>>
        + Send
        + Sync
        + 'static,
) -> PyResult<Py<PyFunc>> {
    Py::new(
        py,
        PyFunc {
            qualname: qualname.to_owned(),
            f: Arc::new(f),
        },
    )
}

// ------------------------------------------------------------------ argument binding

pub(super) struct Sig {
    pub(super) qual: &'static str,
    pub(super) params: &'static [&'static str],
    pub(super) required: usize,
    pub(super) var_kw: bool,
}

pub(super) type Bound2<'py> = (Vec<Option<Bound<'py, PyAny>>>, Option<Bound<'py, PyDict>>);

pub(super) fn plural(n: usize) -> &'static str {
    if n == 1 {
        ""
    } else {
        "s"
    }
}

impl Sig {
    pub(super) fn bind<'py>(
        &self,
        args: &Bound<'py, PyTuple>,
        kwargs: Option<&Bound<'py, PyDict>>,
    ) -> PyResult<Bound2<'py>> {
        let py = args.py();
        let total = self.params.len();
        let given = args.len();
        if given > total {
            let expected = if self.required == total {
                format!("{total} positional argument{}", plural(total))
            } else {
                format!("from {} to {total} positional arguments", self.required)
            };
            return Err(PyTypeError::new_err(format!(
                "{}() takes {expected} but {given} {} given",
                self.qual,
                if given == 1 { "was" } else { "were" }
            )));
        }
        let mut slots: Vec<Option<Bound<'py, PyAny>>> = args.iter().map(Some).collect();
        slots.resize(total, None);
        let extra = if self.var_kw {
            Some(PyDict::new(py))
        } else {
            None
        };
        if let Some(kw) = kwargs {
            for (k, v) in kw.iter() {
                let key: String = k.extract()?;
                match self.params.iter().position(|p| *p == key) {
                    Some(i) if slots[i].is_none() => slots[i] = Some(v),
                    Some(_) => {
                        return Err(PyTypeError::new_err(format!(
                            "{}() got multiple values for argument '{key}'",
                            self.qual
                        )))
                    }
                    None => match &extra {
                        Some(d) => d.set_item(k, v)?,
                        None => {
                            return Err(PyTypeError::new_err(format!(
                                "{}() got an unexpected keyword argument '{key}'",
                                self.qual
                            )))
                        }
                    },
                }
            }
        }
        let missing: Vec<String> = self
            .params
            .iter()
            .take(self.required)
            .zip(&slots)
            .filter(|(_, s)| s.is_none())
            .map(|(p, _)| format!("'{p}'"))
            .collect();
        if !missing.is_empty() {
            let list = match missing.as_slice() {
                [a] => a.clone(),
                [a, b] => format!("{a} and {b}"),
                [init @ .., last] => format!("{}, and {last}", init.join(", ")),
                [] => String::new(),
            };
            return Err(PyTypeError::new_err(format!(
                "{}() missing {} required positional argument{}: {list}",
                self.qual,
                missing.len(),
                plural(missing.len())
            )));
        }
        Ok((slots, extra))
    }
}

pub(super) fn arg<'a, 'py>(
    slots: &'a [Option<Bound<'py, PyAny>>],
    i: usize,
) -> PyResult<&'a Bound<'py, PyAny>> {
    slots
        .get(i)
        .and_then(Option::as_ref)
        .ok_or_else(|| PyTypeError::new_err("missing argument"))
}

// ------------------------------------------------------------------ generators

type Step = Box<dyn for<'py> FnMut(Python<'py>) -> PyResult<Option<Py<PyAny>>> + Send + Sync>;

/// A lazy iterator standing in for the original's generators.
#[pyclass(name = "generator", module = "builtins")]
struct Gen {
    step: Option<Step>,
}

#[pymethods]
impl Gen {
    fn __iter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> {
        slf
    }

    fn __next__(&mut self, py: Python<'_>) -> PyResult<Option<Py<PyAny>>> {
        let Some(step) = self.step.as_mut() else {
            return Ok(None);
        };
        match step(py) {
            Ok(Some(v)) => Ok(Some(v)),
            Ok(None) => {
                self.step = None;
                Ok(None)
            }
            Err(e) => {
                self.step = None;
                Err(e)
            }
        }
    }
}

pub(super) fn make_gen(
    py: Python<'_>,
    step: impl for<'py> FnMut(Python<'py>) -> PyResult<Option<Py<PyAny>>> + Send + Sync + 'static,
) -> PyResult<Py<PyAny>> {
    Ok(Bound::new(
        py,
        Gen {
            step: Some(Box::new(step)),
        },
    )?
    .into_any()
    .unbind())
}

pub(super) fn type_name(o: &Bound<'_, PyAny>) -> String {
    o.get_type()
        .name()
        .map(|n| n.to_string())
        .unwrap_or_default()
}

/// `for i, t, v in ...` unpacking of one item.
pub(super) fn unpack3<'py>(item: &Bound<'py, PyAny>) -> PyResult<[Bound<'py, PyAny>; 3]> {
    if let Ok(t) = item.cast::<PyTuple>() {
        if t.len() == 3 {
            return Ok([t.get_item(0)?, t.get_item(1)?, t.get_item(2)?]);
        }
    }
    let it = item.try_iter().map_err(|_| {
        PyTypeError::new_err(format!(
            "cannot unpack non-iterable {} object",
            type_name(item)
        ))
    })?;
    let mut got = Vec::new();
    for x in it {
        got.push(x?);
        if got.len() > 3 {
            return Err(PyValueError::new_err(
                "too many values to unpack (expected 3)",
            ));
        }
    }
    let n = got.len();
    let mut it = got.into_iter();
    match (it.next(), it.next(), it.next()) {
        (Some(a), Some(b), Some(c)) => Ok([a, b, c]),
        _ => Err(PyValueError::new_err(format!(
            "not enough values to unpack (expected 3, got {n})"
        ))),
    }
}

// ------------------------------------------------------------------ re.Pattern for line_re

/// Compiled regular expression object.
#[pyclass(name = "Pattern", module = "re", frozen)]
struct LineRe;

#[pyclass(name = "Match", module = "re", frozen)]
struct LineMatch {
    string: Py<PyAny>,
    start: usize,
    end: usize,
}

fn subject(s: &Bound<'_, PyAny>) -> PyResult<Vec<u32>> {
    if s.is_instance_of::<PyString>() {
        return pystr_to_vec(s);
    }
    if s.is_instance_of::<PyBytes>() || s.is_instance_of::<PyByteArray>() {
        return Err(PyTypeError::new_err(
            "cannot use a string pattern on a bytes-like object",
        ));
    }
    Err(PyTypeError::new_err(format!(
        "expected string or bytes-like object, got '{}'",
        type_name(s)
    )))
}

fn clamp(v: isize, len: usize) -> usize {
    usize::try_from(v.max(0)).map_or(0, |u| u.min(len))
}

#[pymethods]
impl LineRe {
    #[getter]
    fn pattern(&self) -> &'static str {
        ".*?\n"
    }

    #[getter]
    fn flags(&self) -> i32 {
        32
    }

    #[getter]
    fn groups(&self) -> usize {
        0
    }

    #[getter]
    fn groupindex<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        py.import("builtins")?.getattr("dict")?.call0()
    }

    fn __repr__(&self) -> &'static str {
        "re.compile('.*?\\n')"
    }

    #[pyo3(signature = (string, pos=0, endpos=isize::MAX))]
    fn finditer(
        &self,
        py: Python<'_>,
        string: &Bound<'_, PyAny>,
        pos: isize,
        endpos: isize,
    ) -> PyResult<Py<PyAny>> {
        let text = subject(string)?;
        let end = clamp(endpos, text.len());
        let mut at = clamp(pos, text.len());
        let string = string.clone().unbind();
        let text: Vec<u32> = text[..end.max(at.min(end))].to_vec();
        make_gen(py, move |py| {
            // `.` stops at a newline, so a match is a line ending in one.
            match next_line(&text, at) {
                Some((s, e)) => {
                    at = e;
                    Ok(Some(
                        Bound::new(
                            py,
                            LineMatch {
                                string: string.clone_ref(py),
                                start: s,
                                end: e,
                            },
                        )?
                        .into_any()
                        .unbind(),
                    ))
                }
                None => Ok(None),
            }
        })
    }

    #[pyo3(signature = (string, pos=0, endpos=isize::MAX))]
    fn findall<'py>(
        &self,
        py: Python<'py>,
        string: &Bound<'py, PyAny>,
        pos: isize,
        endpos: isize,
    ) -> PyResult<Bound<'py, PyList>> {
        let text = subject(string)?;
        let end = clamp(endpos, text.len());
        let mut at = clamp(pos, text.len());
        let text = &text[..end.max(at.min(end))];
        let out = PyList::empty(py);
        while let Some((s, e)) = next_line(text, at) {
            out.append(pystr_from_slice(py, &text[s..e])?)?;
            at = e;
        }
        Ok(out)
    }

    #[pyo3(signature = (string, pos=0, endpos=isize::MAX))]
    fn search(
        &self,
        py: Python<'_>,
        string: &Bound<'_, PyAny>,
        pos: isize,
        endpos: isize,
    ) -> PyResult<Option<Py<LineMatch>>> {
        let text = subject(string)?;
        let end = clamp(endpos, text.len());
        let at = clamp(pos, text.len());
        let text = &text[..end.max(at.min(end))];
        Ok(match next_line(text, at) {
            Some((s, e)) => Some(Py::new(
                py,
                LineMatch {
                    string: string.clone().unbind(),
                    start: s,
                    end: e,
                },
            )?),
            None => None,
        })
    }

    #[pyo3(name = "match", signature = (string, pos=0, endpos=isize::MAX))]
    fn match_(
        &self,
        py: Python<'_>,
        string: &Bound<'_, PyAny>,
        pos: isize,
        endpos: isize,
    ) -> PyResult<Option<Py<LineMatch>>> {
        let text = subject(string)?;
        let end = clamp(endpos, text.len());
        let at = clamp(pos, text.len());
        let text = &text[..end.max(at.min(end))];
        Ok(match next_line(text, at) {
            Some((s, e)) if s == at => Some(Py::new(
                py,
                LineMatch {
                    string: string.clone().unbind(),
                    start: s,
                    end: e,
                },
            )?),
            _ => None,
        })
    }
}

#[pymethods]
impl LineMatch {
    #[pyo3(signature = (*groups))]
    fn group(&self, py: Python<'_>, groups: &Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> {
        let text = pystr_to_vec(self.string.bind(py))?;
        let whole = pystr_from_slice(py, &text[self.start..self.end])?
            .into_any()
            .unbind();
        let one = |g: Bound<'_, PyAny>| -> PyResult<Py<PyAny>> {
            let i: isize = g
                .extract()
                .map_err(|_| pyo3::exceptions::PyIndexError::new_err("no such group"))?;
            if i == 0 {
                Ok(whole.clone_ref(py))
            } else {
                Err(pyo3::exceptions::PyIndexError::new_err("no such group"))
            }
        };
        match groups.len() {
            0 => Ok(whole),
            1 => one(groups.get_item(0)?),
            _ => {
                let mut v = Vec::new();
                for g in groups.iter() {
                    v.push(one(g)?);
                }
                Ok(PyTuple::new(py, v)?.into_any().unbind())
            }
        }
    }

    fn groups<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyTuple>> {
        PyTuple::new(py, Vec::<Py<PyAny>>::new())
    }

    fn start(&self) -> usize {
        self.start
    }

    fn end(&self) -> usize {
        self.end
    }

    fn span(&self) -> (usize, usize) {
        (self.start, self.end)
    }

    fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
        let text = pystr_to_vec(self.string.bind(py))?;
        let m = pystr_from_slice(py, &text[self.start..self.end])?.repr()?;
        Ok(format!(
            "<re.Match object; span=({}, {}), match={m}>",
            self.start, self.end
        ))
    }
}

// ------------------------------------------------------------------ environment

struct Env {
    util: Py<PyAny>,
    filter: Py<PyAny>,
    filters: Py<PyAny>,
    lexer: Py<PyAny>,
    special: Py<PyAny>,
    token: Py<PyAny>,
}

impl Env {
    fn token<'py>(&self, py: Python<'py>, path: &str) -> PyResult<Bound<'py, PyAny>> {
        let mut cur = self.token.bind(py).clone();
        for part in path.split('.') {
            cur = cur.getattr(part)?;
        }
        Ok(cur)
    }
}

fn zlib_error(py: Python<'_>) -> PyResult<Bound<'_, PyAny>> {
    static CLASS: PyOnceLock<Py<PyAny>> = PyOnceLock::new();
    let c = CLASS.get_or_try_init(py, || -> PyResult<Py<PyAny>> {
        let ns = PyDict::new(py);
        ns.set_item("__module__", "zlib")?;
        let exc = py.import("builtins")?.getattr("Exception")?;
        Ok(py
            .get_type::<PyType>()
            .call1(("error", (exc,), ns))?
            .unbind())
    })?;
    Ok(c.bind(py).clone())
}

fn decompress_err(py: Python<'_>, e: DecompressError) -> PyErr {
    match e {
        DecompressError::Os(m) => PyOSError::new_err(m),
        DecompressError::Eof(m) => PyEOFError::new_err(m),
        DecompressError::Value(m) => PyValueError::new_err(m),
        DecompressError::Zlib(m) => match zlib_error(py) {
            Ok(c) => match c.call1((m,)) {
                Ok(inst) => PyErr::from_value(inst),
                Err(e) => e,
            },
            Err(e) => e,
        },
        _ => PyValueError::new_err("decompression failed"),
    }
}

pub(super) fn truthy(o: &Bound<'_, PyAny>) -> PyResult<bool> {
    o.is_truthy()
}

// ------------------------------------------------------------------ Lexer

fn lexer_init(
    env: &Env,
    args: &Bound<'_, PyTuple>,
    kw: Option<&Bound<'_, PyDict>>,
) -> PyResult<Py<PyAny>> {
    const SIG: Sig = Sig {
        qual: "Lexer.__init__",
        params: &["self"],
        required: 1,
        var_kw: true,
    };
    let py = args.py();
    let (slots, extra) = SIG.bind(args, kw)?;
    let this = arg(&slots, 0)?;
    let options = extra.unwrap_or_else(|| PyDict::new(py));
    this.setattr("options", &options)?;
    let util = env.util.bind(py);
    this.setattr(
        "stripnl",
        util.call_method1("get_bool_opt", (&options, "stripnl", true))?,
    )?;
    this.setattr(
        "stripall",
        util.call_method1("get_bool_opt", (&options, "stripall", false))?,
    )?;
    this.setattr(
        "ensurenl",
        util.call_method1("get_bool_opt", (&options, "ensurenl", true))?,
    )?;
    this.setattr(
        "tabsize",
        util.call_method1("get_int_opt", (&options, "tabsize", 0))?,
    )?;
    this.setattr(
        "encoding",
        options.call_method1("get", ("encoding", "guess"))?,
    )?;
    let inenc = options.call_method1("get", ("inencoding",))?;
    if truthy(&inenc)? {
        this.setattr("encoding", inenc)?;
    }
    this.setattr("filters", PyList::empty(py))?;
    let empty = PyTuple::empty(py);
    let flt = util.call_method1("get_list_opt", (&options, "filters", empty))?;
    for f in flt.try_iter()? {
        this.call_method1("add_filter", (f?,))?;
    }
    Ok(py.None())
}

fn lexer_repr(args: &Bound<'_, PyTuple>, kw: Option<&Bound<'_, PyDict>>) -> PyResult<Py<PyAny>> {
    const SIG: Sig = Sig {
        qual: "Lexer.__repr__",
        params: &["self"],
        required: 1,
        var_kw: false,
    };
    let py = args.py();
    let (slots, _) = SIG.bind(args, kw)?;
    let this = arg(&slots, 0)?;
    let name: String = this.getattr("__class__")?.getattr("__name__")?.extract()?;
    let options = this.getattr("options")?;
    let s = if truthy(&options)? {
        format!("<pygments.lexers.{name} with {}>", options.repr()?)
    } else {
        format!("<pygments.lexers.{name}>")
    };
    Ok(PyString::new(py, &s).into_any().unbind())
}

fn add_filter(
    env: &Env,
    args: &Bound<'_, PyTuple>,
    kw: Option<&Bound<'_, PyDict>>,
) -> PyResult<Py<PyAny>> {
    const SIG: Sig = Sig {
        qual: "Lexer.add_filter",
        params: &["self", "filter_"],
        required: 2,
        var_kw: true,
    };
    let py = args.py();
    let (slots, extra) = SIG.bind(args, kw)?;
    let this = arg(&slots, 0)?;
    let mut filter_ = arg(&slots, 1)?.clone();
    let base = env.filter.bind(py).getattr("Filter")?;
    if !filter_.is_instance(&base)? {
        filter_ = env
            .filters
            .bind(py)
            .getattr("get_filter_by_name")?
            .call((&filter_,), extra.as_ref())?;
    }
    this.getattr("filters")?
        .call_method1("append", (filter_,))?;
    Ok(py.None())
}

fn chardet_missing(py: Python<'_>) -> PyErr {
    let err = PyImportError::new_err(
        "To enable chardet encoding guessing, please install the chardet library from http://chardet.feedparser.org/",
    );
    let cause = pyo3::exceptions::PyModuleNotFoundError::new_err("No module named 'chardet'");
    err.set_cause(py, Some(cause));
    err
}

fn preprocess_input(
    env: &Env,
    args: &Bound<'_, PyTuple>,
    kw: Option<&Bound<'_, PyDict>>,
) -> PyResult<Py<PyAny>> {
    const SIG: Sig = Sig {
        qual: "Lexer._preprocess_lexer_input",
        params: &["self", "text"],
        required: 2,
        var_kw: false,
    };
    let py = args.py();
    let (slots, _) = SIG.bind(args, kw)?;
    let this = arg(&slots, 0)?;
    let mut text = arg(&slots, 1)?.clone();
    let mut strip_bom = true;
    if !text.is_instance_of::<PyString>() {
        let enc = this.getattr("encoding")?;
        if enc.eq("guess")? {
            text = env
                .util
                .bind(py)
                .call_method1("guess_decode", (&text,))?
                .get_item(0)?;
            strip_bom = false;
        } else if enc.eq("chardet")? {
            return Err(chardet_missing(py));
        } else {
            text = text.call_method1("decode", (&enc,))?;
        }
    }
    let mut chars = pystr_to_vec(&text)?;
    if strip_bom && chars.first() == Some(&0xfeff) {
        chars.remove(0);
    }
    finish_preprocess(py, this, chars)
}

fn finish_preprocess(
    py: Python<'_>,
    this: &Bound<'_, PyAny>,
    chars: Vec<u32>,
) -> PyResult<Py<PyAny>> {
    // Attribute reads happen in the original's order: stripall, stripnl, tabsize, ensurenl.
    let stripall = truthy(&this.getattr("stripall")?)?;
    let stripnl = if stripall {
        false
    } else {
        truthy(&this.getattr("stripnl")?)?
    };
    let tabsize_obj = this.getattr("tabsize")?;
    let positive = tabsize_obj.gt(0)?;
    let tabsize: i64 = if positive {
        tabsize_obj.extract().unwrap_or(i64::MAX)
    } else {
        0
    };
    let ensurenl = truthy(&this.getattr("ensurenl")?)?;
    let out = preprocess(
        &chars,
        Preprocess {
            stripall,
            stripnl,
            tabsize,
            ensurenl,
        },
    );
    Ok(pystr_from_slice(py, &out)?.into_any().unbind())
}

/// The `streamer()` generator of `Lexer.get_tokens`.
fn streamer(py: Python<'_>, this: Py<PyAny>, text: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let mut iter: Option<Py<PyAny>> = None;
    make_gen(py, move |py| {
        let it = match &iter {
            Some(it) => it.bind(py).clone(),
            None => {
                let raw = this
                    .bind(py)
                    .call_method1("get_tokens_unprocessed", (text.bind(py),))?;
                let it = raw.try_iter()?.into_any();
                iter = Some(it.clone().unbind());
                it
            }
        };
        match it.cast::<pyo3::types::PyIterator>()?.clone().next() {
            Some(item) => {
                let [_, t, v] = unpack3(&item?)?;
                Ok(Some(PyTuple::new(py, [t, v])?.into_any().unbind()))
            }
            None => Ok(None),
        }
    })
}

fn get_tokens(
    env: &Env,
    args: &Bound<'_, PyTuple>,
    kw: Option<&Bound<'_, PyDict>>,
) -> PyResult<Py<PyAny>> {
    const SIG: Sig = Sig {
        qual: "Lexer.get_tokens",
        params: &["self", "text", "unfiltered"],
        required: 2,
        var_kw: false,
    };
    let py = args.py();
    let (slots, _) = SIG.bind(args, kw)?;
    let this = arg(&slots, 0)?;
    let text = this.call_method1("_preprocess_lexer_input", (arg(&slots, 1)?,))?;
    let stream = streamer(py, this.clone().unbind(), text.unbind())?;
    let unfiltered = match slots.get(2).and_then(Option::as_ref) {
        Some(u) => truthy(u)?,
        None => false,
    };
    if unfiltered {
        return Ok(stream);
    }
    let filters = this.getattr("filters")?;
    Ok(env
        .filter
        .bind(py)
        .getattr("apply_filters")?
        .call1((stream, filters, this))?
        .unbind())
}

fn not_implemented(
    args: &Bound<'_, PyTuple>,
    kw: Option<&Bound<'_, PyDict>>,
) -> PyResult<Py<PyAny>> {
    const SIG: Sig = Sig {
        qual: "Lexer.get_tokens_unprocessed",
        params: &["self", "text"],
        required: 2,
        var_kw: false,
    };
    SIG.bind(args, kw)?;
    Err(PyNotImplementedError::new_err(()))
}

// ------------------------------------------------------------------ DelegatingLexer

fn delegating_init(
    env: &Env,
    args: &Bound<'_, PyTuple>,
    kw: Option<&Bound<'_, PyDict>>,
) -> PyResult<Py<PyAny>> {
    const SIG: Sig = Sig {
        qual: "DelegatingLexer.__init__",
        params: &["self", "_root_lexer", "_language_lexer", "_needle"],
        required: 3,
        var_kw: true,
    };
    let py = args.py();
    let (slots, extra) = SIG.bind(args, kw)?;
    let this = arg(&slots, 0)?;
    let options = extra.unwrap_or_else(|| PyDict::new(py));
    let empty = PyTuple::empty(py);
    this.setattr("root_lexer", arg(&slots, 1)?.call(&empty, Some(&options))?)?;
    this.setattr(
        "language_lexer",
        arg(&slots, 2)?.call(&empty, Some(&options))?,
    )?;
    let needle = match slots.get(3).and_then(Option::as_ref) {
        Some(n) => n.clone(),
        None => env.token(py, "Other")?,
    };
    this.setattr("needle", needle)?;
    let lexer_cls = env.lexer.bind(py).getattr("Lexer")?;
    lexer_cls
        .getattr("__init__")?
        .call((this,), Some(&options))?;
    Ok(py.None())
}

fn delegating_tokens(
    env: &Env,
    args: &Bound<'_, PyTuple>,
    kw: Option<&Bound<'_, PyDict>>,
) -> PyResult<Py<PyAny>> {
    const SIG: Sig = Sig {
        qual: "DelegatingLexer.get_tokens_unprocessed",
        params: &["self", "text"],
        required: 2,
        var_kw: false,
    };
    let py = args.py();
    let (slots, _) = SIG.bind(args, kw)?;
    let this = arg(&slots, 0)?;
    let text = arg(&slots, 1)?;
    let mut buffered: Vec<u32> = Vec::new();
    let insertions = PyList::empty(py);
    let mut lng_buffer = PyList::empty(py);
    let lang = this.getattr("language_lexer")?;
    for item in lang
        .call_method1("get_tokens_unprocessed", (text,))?
        .try_iter()?
    {
        let [i, t, v] = unpack3(&item?)?;
        if t.is(&this.getattr("needle")?) {
            if lng_buffer.len() > 0 {
                insertions.append((buffered.len(), &lng_buffer))?;
                lng_buffer = PyList::empty(py);
            }
            if !v.is_instance_of::<PyString>() {
                return Err(PyTypeError::new_err(format!(
                    "can only concatenate str (not \"{}\") to str",
                    type_name(&v)
                )));
            }
            buffered.extend(pystr_to_vec(&v)?);
        } else {
            lng_buffer.append(PyTuple::new(py, [i, t, v])?)?;
        }
    }
    if lng_buffer.len() > 0 {
        insertions.append((buffered.len(), &lng_buffer))?;
    }
    let buffered = pystr_from_slice(py, &buffered)?;
    let root = this.getattr("root_lexer")?;
    let stream = root.call_method1("get_tokens_unprocessed", (buffered,))?;
    Ok(env
        .lexer
        .bind(py)
        .getattr("do_insertions")?
        .call1((insertions, stream))?
        .unbind())
}

// ------------------------------------------------------------------ special lexers

/// `get_tokens_unprocessed` of `TextLexer` and `OutputLexer`: one token with the text as is.
fn single_token(
    env: &Env,
    qual: &'static str,
    token: &'static str,
    args: &Bound<'_, PyTuple>,
    kw: Option<&Bound<'_, PyDict>>,
) -> PyResult<Py<PyAny>> {
    let py = args.py();
    let sig = Sig {
        qual,
        params: &["self", "text"],
        required: 2,
        var_kw: false,
    };
    let (slots, _) = sig.bind(args, kw)?;
    let text = arg(&slots, 1)?.clone().unbind();
    let ttype = env.token(py, token)?.unbind();
    let mut done = false;
    make_gen(py, move |py| {
        if done {
            return Ok(None);
        }
        done = true;
        Ok(Some(
            PyTuple::new(
                py,
                [
                    0usize.into_pyobject(py)?.into_any(),
                    ttype.bind(py).clone(),
                    text.bind(py).clone(),
                ],
            )?
            .into_any()
            .unbind(),
        ))
    })
}

fn raw_init(
    env: &Env,
    args: &Bound<'_, PyTuple>,
    kw: Option<&Bound<'_, PyDict>>,
) -> PyResult<Py<PyAny>> {
    const SIG: Sig = Sig {
        qual: "RawTokenLexer.__init__",
        params: &["self"],
        required: 1,
        var_kw: true,
    };
    let py = args.py();
    let (slots, extra) = SIG.bind(args, kw)?;
    let this = arg(&slots, 0)?;
    let options = extra.unwrap_or_else(|| PyDict::new(py));
    let choices = PyList::new(py, ["", "none", "gz", "bz2"])?;
    this.setattr(
        "compress",
        env.util
            .bind(py)
            .call_method1("get_choice_opt", (&options, "compress", choices, ""))?,
    )?;
    env.lexer
        .bind(py)
        .getattr("Lexer")?
        .getattr("__init__")?
        .call((this,), Some(&options))?;
    Ok(py.None())
}

fn bytes_like(o: &Bound<'_, PyAny>) -> PyResult<Vec<u8>> {
    if let Ok(b) = o.cast::<PyBytes>() {
        return Ok(b.as_bytes().to_vec());
    }
    if let Ok(b) = o.cast::<PyByteArray>() {
        return Ok(b.to_vec());
    }
    Err(PyTypeError::new_err(format!(
        "a bytes-like object is required, not '{}'",
        type_name(o)
    )))
}

/// The start of `RawTokenLexer.get_tokens`, up to the lexing. Returns the text that is lexed
/// and, when decompression failed with an `OSError`, the `Error` token to yield first.
fn raw_prepare<'py>(
    env: &Env,
    this: &Bound<'py, PyAny>,
    text: Bound<'py, PyAny>,
) -> PyResult<(Bound<'py, PyAny>, Option<Py<PyAny>>)> {
    let py = text.py();
    let mut text = text;
    let mut first = None;
    let compress = this.getattr("compress")?;
    if truthy(&compress)? {
        if text.is_instance_of::<PyString>() {
            text = text.call_method1("encode", ("latin1",))?;
        }
        let result = if compress.eq("gz")? {
            Some(gzip_decompress(&bytes_like(&text)?))
        } else if compress.eq("bz2")? {
            Some(bz2_decompress(&bytes_like(&text)?))
        } else {
            None
        };
        match result {
            Some(Ok(data)) => text = PyBytes::new(py, &data).into_any(),
            Some(Err(DecompressError::Os(_))) => {
                let decoded = text.call_method1("decode", ("latin1",))?;
                first = Some(
                    PyTuple::new(py, [env.token(py, "Error")?, decoded])?
                        .into_any()
                        .unbind(),
                );
            }
            Some(Err(e)) => return Err(decompress_err(py, e)),
            None => {}
        }
    }
    if text.is_instance_of::<PyBytes>() {
        text = text.call_method1("decode", ("latin1",))?;
    }
    let stripped = if text.is_instance_of::<PyString>() {
        let mut chars = pystr_to_vec(&text)?;
        let s = chars.iter().take_while(|&&c| c == 10).count();
        chars.drain(..s);
        while chars.last() == Some(&10) {
            chars.pop();
        }
        chars.push(10);
        pystr_from_slice(py, &chars)?.into_any()
    } else {
        text.call_method1("strip", ("\n",))?.add("\n")?
    };
    Ok((stripped, first))
}

fn raw_get_tokens(
    env: &Arc<Env>,
    args: &Bound<'_, PyTuple>,
    kw: Option<&Bound<'_, PyDict>>,
) -> PyResult<Py<PyAny>> {
    const SIG: Sig = Sig {
        qual: "RawTokenLexer.get_tokens",
        params: &["self", "text"],
        required: 2,
        var_kw: false,
    };
    let py = args.py();
    let (slots, _) = SIG.bind(args, kw)?;
    let this = arg(&slots, 0)?.clone().unbind();
    let text = arg(&slots, 1)?.clone().unbind();
    let env = env.clone();
    let mut pending: VecDeque<Py<PyAny>> = VecDeque::new();
    let mut iter: Option<Py<PyAny>> = None;
    make_gen(py, move |py| {
        if iter.is_none() {
            let this_b = this.bind(py);
            let (prepared, first) = raw_prepare(&env, this_b, text.bind(py).clone())?;
            pending.extend(first);
            let raw = this_b.call_method1("get_tokens_unprocessed", (prepared,))?;
            iter = Some(raw.try_iter()?.into_any().unbind());
        }
        if let Some(p) = pending.pop_front() {
            return Ok(Some(p));
        }
        let it = iter.as_ref().map(|i| i.bind(py).clone());
        let Some(it) = it else { return Ok(None) };
        match it.cast::<pyo3::types::PyIterator>()?.clone().next() {
            Some(item) => {
                let [_, t, v] = unpack3(&item?)?;
                Ok(Some(PyTuple::new(py, [t, v])?.into_any().unbind()))
            }
            None => Ok(None),
        }
    })
}

/// Resolves a token type name like `Token.Name.Foo`, or `None` for a malformed one.
fn resolve_ttype<'py>(
    env: &Env,
    cache: &Bound<'py, PyDict>,
    name: &[u32],
) -> PyResult<Option<Bound<'py, PyAny>>> {
    let py = cache.py();
    let key = pystr_from_slice(py, name)?;
    if let Some(found) = cache.get_item(&key)? {
        if truthy(&found)? {
            return Ok(Some(found));
        }
    }
    let mut ttype = env.token(py, "Token")?;
    for part in name.split(|&c| c == 46).skip(1) {
        let upper = part
            .first()
            .and_then(|&c| char::from_u32(c))
            .is_some_and(char::is_uppercase);
        if !upper {
            return Ok(None);
        }
        ttype = ttype.getattr(pystr_from_slice(py, part)?)?;
    }
    cache.set_item(&key, &ttype)?;
    Ok(Some(ttype))
}

fn raw_unprocessed(
    env: &Arc<Env>,
    args: &Bound<'_, PyTuple>,
    kw: Option<&Bound<'_, PyDict>>,
) -> PyResult<Py<PyAny>> {
    const SIG: Sig = Sig {
        qual: "RawTokenLexer.get_tokens_unprocessed",
        params: &["self", "text"],
        required: 2,
        var_kw: false,
    };
    let py = args.py();
    let (slots, _) = SIG.bind(args, kw)?;
    let text = arg(&slots, 1)?.clone().unbind();
    let env = env.clone();
    let mut state: Option<(Vec<u32>, usize, usize)> = None;
    make_gen(py, move |py| {
        if state.is_none() {
            state = Some((subject(text.bind(py))?, 0, 0));
        }
        let Some((chars, pos, length)) = state.as_mut() else {
            return Ok(None);
        };
        let Some((s, e)) = next_line(chars, *pos) else {
            return Ok(None);
        };
        *pos = e;
        let line = &chars[s..e];
        let mut end = line.len();
        while end > 0 && is_space(line[end - 1]) {
            end -= 1;
        }
        let trimmed = &line[..end];
        let cache = env.special.bind(py).getattr("_ttype_cache")?;
        let cache = cache.cast::<PyDict>()?;
        let mut parsed: Option<(Bound<'_, PyAny>, Vec<u32>)> = None;
        if let Some(tab) = trimmed.iter().position(|&c| c == 9) {
            if let Some(ttype) = resolve_ttype(&env, cache, &trimmed[..tab])? {
                let mut lookup = |name: &[u32]| -> Option<u32> {
                    let ok = name.iter().all(|&c| {
                        char::from_u32(c)
                            .is_some_and(|ch| ch.is_ascii_alphanumeric() || ch == ' ' || ch == '-')
                    });
                    if !ok {
                        return None;
                    }
                    let name: String = name.iter().filter_map(|&c| char::from_u32(c)).collect();
                    let src = format!("\\N{{{name}}}").into_bytes();
                    let v = pyo3::types::PyBytes::new(py, &src)
                        .call_method1("decode", ("unicode_escape",))
                        .ok()?;
                    let v: String = v.extract().ok()?;
                    let mut it = v.chars();
                    match (it.next(), it.next()) {
                        (Some(c), None) => Some(u32::from(c)),
                        _ => None,
                    }
                };
                let (lit, warns) = literal_eval_str_names(&trimmed[tab + 1..], &mut lookup);
                // A warning turned into an error is a `SyntaxError` in the original.
                let mut warned_ok = true;
                for w in &warns {
                    let msg = pystr_from_slice(py, w)?;
                    if PyErr::warn(
                        py,
                        &py.get_type::<pyo3::exceptions::PySyntaxWarning>(),
                        &std::ffi::CString::new(msg.to_string())
                            .map_err(|_| PyValueError::new_err("embedded null"))?,
                        1,
                    )
                    .is_err()
                    {
                        warned_ok = false;
                        break;
                    }
                }
                if let (Literal::Str(val), true) = (lit, warned_ok) {
                    parsed = Some((ttype, val));
                }
            }
        }
        let (ttype, val) = match parsed {
            Some(p) => p,
            None => (env.token(py, "Error")?, line.to_vec()),
        };
        let idx = *length;
        *length += val.len();
        Ok(Some(
            PyTuple::new(
                py,
                [
                    idx.into_pyobject(py)?.into_any(),
                    ttype,
                    pystr_from_slice(py, &val)?.into_any(),
                ],
            )?
            .into_any()
            .unbind(),
        ))
    })
}

// ------------------------------------------------------------------ registration

pub(super) fn class_dict<'py>(
    py: Python<'py>,
    module: &str,
    name: &str,
    doc: &str,
) -> PyResult<Bound<'py, PyDict>> {
    let d = PyDict::new(py);
    d.set_item("__module__", module)?;
    d.set_item("__qualname__", name)?;
    d.set_item("__doc__", doc)?;
    Ok(d)
}

fn analyse_default(py: Python<'_>) -> PyResult<Bound<'_, PyCFunction>> {
    PyCFunction::new_closure(
        py,
        Some(c"analyse_text"),
        Some(c"\n        A static method which is called for lexer guessing.\n\n        It should analyse the text and return a float in the range\n        from ``0.0`` to ``1.0``.  If it returns ``0.0``, the lexer\n        will not be selected as the most probable one, if it returns\n        ``1.0``, it will be selected immediately.  This is used by\n        `guess_lexer`.\n\n        The `LexerMeta` metaclass automatically wraps this function so\n        that it works like a static method (no ``self`` or ``cls``\n        parameter) and the return value is automatically converted to\n        `float`. If the return value is an object that is boolean `False`\n        it's the same as if the return values was ``0.0``.\n        "),
        |args: &Bound<'_, PyTuple>, kw: Option<&Bound<'_, PyDict>>| -> PyResult<Py<PyAny>> {
            const SIG: Sig = Sig { qual: "Lexer.analyse_text", params: &["text"], required: 1, var_kw: false };
            SIG.bind(args, kw)?;
            Ok(args.py().None())
        },
    )
}

/// Adds this task's classes, functions and constants to their modules.
pub fn register(mods: &Mods<'_>) -> PyResult<()> {
    let lexer_mod = mods.get("lexer");
    let special_mod = mods.get("lexers.special");
    let py = lexer_mod.py();
    let env = Arc::new(Env {
        util: mods.get("util").clone().into_any().unbind(),
        filter: mods.get("filter").clone().into_any().unbind(),
        filters: mods.get("filters").clone().into_any().unbind(),
        lexer: lexer_mod.clone().into_any().unbind(),
        special: special_mod.clone().into_any().unbind(),
        token: mods.get("token").clone().into_any().unbind(),
    });

    lexer_mod.add("line_re", Bound::new(py, LineRe)?)?;
    let enc_map = PyList::empty(py);
    for (bom, enc) in [
        (&b"\xef\xbb\xbf"[..], "utf-8"),
        (b"\xff\xfe\0\0", "utf-32"),
        (b"\0\0\xfe\xff", "utf-32be"),
        (b"\xff\xfe", "utf-16"),
        (b"\xfe\xff", "utf-16be"),
    ] {
        enc_map.append((PyBytes::new(py, bom), enc))?;
    }
    lexer_mod.add("_encoding_map", enc_map)?;

    // LexerMeta
    let meta_dict = class_dict(py, "pygments.lexer", "LexerMeta", LEXERMETA)?;
    let util = env.util.clone_ref(py);
    meta_dict.set_item(
        "__new__",
        PyCFunction::new_closure(
            py,
            Some(c"__new__"),
            None,
            move |args: &Bound<'_, PyTuple>,
                  _kw: Option<&Bound<'_, PyDict>>|
                  -> PyResult<Py<PyAny>> {
                let py = args.py();
                if args.len() > 4 {
                    return Err(PyTypeError::new_err(format!(
                        "LexerMeta.__new__() takes 4 positional arguments but {} were given",
                        args.len()
                    )));
                }
                let names = ["mcs", "name", "bases", "d"];
                let mut slots: Vec<Option<Bound<'_, PyAny>>> = Vec::new();
                for i in 0..4 {
                    slots.push(if i < args.len() {
                        Some(args.get_item(i)?)
                    } else {
                        None
                    });
                }
                if let Some(kw) = _kw {
                    for (k, v) in kw.iter() {
                        let key: String = k.extract()?;
                        match names.iter().position(|n| *n == key) {
                            Some(i) => {
                                if slots[i].is_some() {
                                    return Err(PyTypeError::new_err(format!(
                                        "LexerMeta.__new__() got multiple values for argument '{key}'"
                                    )));
                                }
                                slots[i] = Some(v);
                            }
                            None => {
                                return Err(PyTypeError::new_err(format!(
                                    "LexerMeta.__new__() got an unexpected keyword argument '{key}'"
                                )));
                            }
                        }
                    }
                }
                let missing: Vec<String> = names
                    .iter()
                    .zip(slots.iter())
                    .filter(|(_, s)| s.is_none())
                    .map(|(n, _)| format!("'{n}'"))
                    .collect();
                if !missing.is_empty() {
                    let list = match missing.as_slice() {
                        [a] => a.clone(),
                        [a, b] => format!("{a} and {b}"),
                        [init @ .., last] => format!("{}, and {last}", init.join(", ")),
                        [] => String::new(),
                    };
                    return Err(PyTypeError::new_err(format!(
                        "LexerMeta.__new__() missing {} required positional argument{}: {list}",
                        missing.len(),
                        plural(missing.len())
                    )));
                }
                let mut it = slots.into_iter().flatten();
                let (a0, a1, a2, a3) = match (it.next(), it.next(), it.next(), it.next()) {
                    (Some(a), Some(b), Some(c), Some(d)) => (a, b, c, d),
                    _ => return Err(PyTypeError::new_err("LexerMeta.__new__() bad arguments")),
                };
                let args = &PyTuple::new(py, [a0, a1, a2, a3])?;
                let d = args.get_item(3)?;
                if d.contains("analyse_text")? {
                    let wrapped = util
                        .bind(py)
                        .call_method1("make_analysator", (d.get_item("analyse_text")?,))?;
                    d.set_item("analyse_text", wrapped)?;
                }
                let new = py.get_type::<PyType>().getattr("__new__")?;
                // `type.__new__` is called from the original's `pygments.lexer` frame, which
                // names the module when the namespace doesn't.
                if !d.contains("__module__")? {
                    let copy = d.call_method0("copy")?;
                    copy.set_item("__module__", "pygments.lexer")?;
                    let args2 = PyTuple::new(
                        py,
                        [
                            args.get_item(0)?,
                            args.get_item(1)?,
                            args.get_item(2)?,
                            copy,
                        ],
                    )?;
                    return Ok(new.call1(args2)?.unbind());
                }
                Ok(new.call1(args)?.unbind())
            },
        )?,
    )?;
    let type_obj = py.get_type::<PyType>();
    let meta = type_obj.call1(("LexerMeta", (&type_obj,), meta_dict))?;
    lexer_mod.add("LexerMeta", &meta)?;

    // Lexer
    let d = class_dict(py, "pygments.lexer", "Lexer", LEXER)?;
    d.set_item("name", py.None())?;
    d.set_item("aliases", PyList::empty(py))?;
    d.set_item("filenames", PyList::empty(py))?;
    d.set_item("alias_filenames", PyList::empty(py))?;
    d.set_item("mimetypes", PyList::empty(py))?;
    d.set_item("priority", 0)?;
    d.set_item("url", py.None())?;
    d.set_item("version_added", py.None())?;
    d.set_item("_example", py.None())?;
    let e = env.clone();
    d.set_item(
        "__init__",
        pyfn(py, "Lexer.__init__", move |a, k| lexer_init(&e, a, k))?,
    )?;
    d.set_item("__repr__", pyfn(py, "Lexer.__repr__", lexer_repr)?)?;
    let e = env.clone();
    d.set_item(
        "add_filter",
        pyfn(py, "Lexer.add_filter", move |a, k| add_filter(&e, a, k))?,
    )?;
    d.set_item("analyse_text", analyse_default(py)?)?;
    let e = env.clone();
    d.set_item(
        "_preprocess_lexer_input",
        pyfn(py, "Lexer._preprocess_lexer_input", move |a, k| {
            preprocess_input(&e, a, k)
        })?,
    )?;
    let e = env.clone();
    d.set_item(
        "get_tokens",
        pyfn(py, "Lexer.get_tokens", move |a, k| get_tokens(&e, a, k))?,
    )?;
    d.set_item(
        "get_tokens_unprocessed",
        pyfn(py, "Lexer.get_tokens_unprocessed", |a, k| {
            not_implemented(a, k)
        })?,
    )?;
    let lexer_cls = meta.call1(("Lexer", (py.import("builtins")?.getattr("object")?,), d))?;
    lexer_mod.add("Lexer", &lexer_cls)?;

    // DelegatingLexer
    let d = class_dict(py, "pygments.lexer", "DelegatingLexer", DELEGATINGLEXER)?;
    let e = env.clone();
    d.set_item(
        "__init__",
        pyfn(py, "DelegatingLexer.__init__", move |a, k| {
            delegating_init(&e, a, k)
        })?,
    )?;
    let e = env.clone();
    d.set_item(
        "get_tokens_unprocessed",
        pyfn(py, "DelegatingLexer.get_tokens_unprocessed", move |a, k| {
            delegating_tokens(&e, a, k)
        })?,
    )?;
    let deleg = meta.call1(("DelegatingLexer", (&lexer_cls,), d))?;
    lexer_mod.add("DelegatingLexer", deleg)?;

    // lexers.special
    let sm = special_mod;
    sm.add("_ttype_cache", PyDict::new(py))?;
    sm.add("Lexer", &lexer_cls)?;
    sm.add("line_re", lexer_mod.getattr("line_re")?)?;
    let sm_name = "pygments.lexers.special";

    let d = class_dict(py, sm_name, "TextLexer", TEXTLEXER)?;
    d.set_item("name", "Text only")?;
    d.set_item("aliases", PyList::new(py, ["text"])?)?;
    d.set_item("filenames", PyList::new(py, ["*.txt"])?)?;
    d.set_item("mimetypes", PyList::new(py, ["text/plain"])?)?;
    d.set_item("url", "")?;
    d.set_item("version_added", "")?;
    d.set_item("priority", 0.01)?;
    let e = env.clone();
    d.set_item(
        "get_tokens_unprocessed",
        pyfn(py, "TextLexer.get_tokens_unprocessed", move |a, k| {
            single_token(&e, "TextLexer.get_tokens_unprocessed", "Text", a, k)
        })?,
    )?;
    let e = env.clone();
    d.set_item(
        "analyse_text",
        PyCFunction::new_closure(
            py,
            Some(c"analyse_text"),
            None,
            move |args: &Bound<'_, PyTuple>, kw: Option<&Bound<'_, PyDict>>| {
                const SIG: Sig = Sig {
                    qual: "TextLexer.analyse_text",
                    params: &["text"],
                    required: 1,
                    var_kw: false,
                };
                SIG.bind(args, kw)?;
                let py = args.py();
                e.special
                    .bind(py)
                    .getattr("TextLexer")?
                    .getattr("priority")
                    .map(Bound::unbind)
            },
        )?,
    )?;
    let text_lexer = meta.call1(("TextLexer", (&lexer_cls,), d))?;
    sm.add("TextLexer", text_lexer)?;

    let d = class_dict(py, sm_name, "OutputLexer", OUTPUTLEXER)?;
    d.set_item("name", "Text output")?;
    d.set_item("aliases", PyList::new(py, ["output"])?)?;
    d.set_item("url", "")?;
    d.set_item("version_added", "2.10")?;
    d.set_item("_example", "output/output")?;
    let e = env.clone();
    d.set_item(
        "get_tokens_unprocessed",
        pyfn(py, "OutputLexer.get_tokens_unprocessed", move |a, k| {
            single_token(
                &e,
                "OutputLexer.get_tokens_unprocessed",
                "Generic.Output",
                a,
                k,
            )
        })?,
    )?;
    sm.add(
        "OutputLexer",
        meta.call1(("OutputLexer", (&lexer_cls,), d))?,
    )?;

    let d = class_dict(py, sm_name, "RawTokenLexer", RAWTOKENLEXER)?;
    d.set_item("name", "Raw token data")?;
    d.set_item("aliases", PyList::empty(py))?;
    d.set_item("filenames", PyList::empty(py))?;
    d.set_item(
        "mimetypes",
        PyList::new(py, ["application/x-pygments-tokens"])?,
    )?;
    d.set_item(
        "url",
        "https://pygments.org/docs/formatters/#RawTokenFormatter",
    )?;
    d.set_item("version_added", "")?;
    let e = env.clone();
    d.set_item(
        "__init__",
        pyfn(py, "RawTokenLexer.__init__", move |a, k| raw_init(&e, a, k))?,
    )?;
    let e = env.clone();
    d.set_item(
        "get_tokens",
        pyfn(py, "RawTokenLexer.get_tokens", move |a, k| {
            raw_get_tokens(&e, a, k)
        })?,
    )?;
    let e = env.clone();
    d.set_item(
        "get_tokens_unprocessed",
        pyfn(py, "RawTokenLexer.get_tokens_unprocessed", move |a, k| {
            raw_unprocessed(&e, a, k)
        })?,
    )?;
    sm.add(
        "RawTokenLexer",
        meta.call1(("RawTokenLexer", (&lexer_cls,), d))?,
    )?;
    sm.add(
        "__all__",
        PyList::new(py, ["TextLexer", "OutputLexer", "RawTokenLexer"])?,
    )?;
    Ok(())
}
