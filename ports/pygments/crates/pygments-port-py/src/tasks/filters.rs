//! Python layer of plan task `filters`: `pygments.filter` and `pygments.filters`.
//!
//! Streams are Python iterables, so every filter's `filter()` returns a lazy
//! iterator object that pulls from the upstream stream one item at a time.

use std::collections::VecDeque;
use std::sync::{Arc, OnceLock};

use pc_re_port_core::Pattern;
use pyo3::exceptions::{PyException, PyNotImplementedError, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::pyclass_init::PyClassInitializer;
use pyo3::types::{PyDict, PyIterator, PyList, PyString, PyTuple, PyType};
use pyo3::{create_exception, intern};

use pygments_port_core::filters as core;
use pygments_port_core::TokenType;

use super::core_misc::{pystr_from_slice, pystr_to_vec, token_to_py};
use super::util::{to_pyerr, ClassNotFound, OptionError};
use crate::Mods;

include!("filters_docs.inc");

create_exception!(pygments.filters, ErrorToken, PyException);

struct Ctx {
    filters_mod: Py<PyAny>,
    get_list_opt: Py<PyAny>,
    get_int_opt: Py<PyAny>,
    get_bool_opt: Py<PyAny>,
    get_choice_opt: Py<PyAny>,
    string_to_tokentype: Py<PyAny>,
    find_plugin_filters: Py<PyAny>,
    string_doc: Py<PyAny>,
    comment: Py<PyAny>,
    comment_preproc: Py<PyAny>,
    comment_special: Py<PyAny>,
    keyword: Py<PyAny>,
    name: Py<PyAny>,
    name_function: Py<PyAny>,
    error: Py<PyAny>,
    whitespace: Py<PyAny>,
}

static CTX: OnceLock<Ctx> = OnceLock::new();

fn ctx() -> PyResult<&'static Ctx> {
    CTX.get()
        .ok_or_else(|| pyo3::exceptions::PyRuntimeError::new_err("filters are not initialised"))
}

fn doc_of(name: &str) -> &'static str {
    DOCS.iter()
        .find(|(k, _)| *k == name)
        .map_or("", |(_, v)| *v)
}

// ------------------------------------------------------------------ helpers

trait AttrExt<'py> {
    /// `getattr(self, name)` with the missing-attribute message CPython gives
    /// for Python-level classes (`tp_name` of our classes is dotted).
    fn attr(&self, name: &str) -> PyResult<Bound<'py, PyAny>>;
}

impl<'py> AttrExt<'py> for Bound<'py, PyAny> {
    fn attr(&self, name: &str) -> PyResult<Bound<'py, PyAny>> {
        self.getattr(name).map_err(|e| {
            let py = self.py();
            let prefix = format!("'builtins.{}' object has no attribute", type_name(self));
            if e.is_instance_of::<pyo3::exceptions::PyAttributeError>(py)
                && e.value(py).to_string().starts_with(&prefix)
            {
                pyo3::exceptions::PyAttributeError::new_err(format!(
                    "'{}' object has no attribute '{name}'",
                    type_name(self)
                ))
            } else {
                e
            }
        })
    }
}

type Step = Box<dyn for<'py> FnMut(Python<'py>) -> PyResult<Option<Py<PyAny>>> + Send + Sync>;

/// A lazy iterator (the stand-in for the original's generators).
#[pyclass(name = "generator")]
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

fn make_gen(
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

/// The lazily created iterator over an upstream stream.
struct Upstream {
    stream: Py<PyAny>,
    iter: Option<Py<PyIterator>>,
}

impl Upstream {
    fn new(stream: Py<PyAny>) -> Self {
        Self { stream, iter: None }
    }

    fn next_raw<'py>(&mut self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyAny>>> {
        if self.iter.is_none() {
            self.iter = Some(self.stream.bind(py).try_iter()?.unbind());
        }
        match &self.iter {
            Some(it) => it.bind(py).clone().next().transpose(),
            None => Ok(None),
        }
    }

    /// The next `(ttype, value)` pair (`for ttype, value in stream`).
    fn next_pair<'py>(
        &mut self,
        py: Python<'py>,
    ) -> PyResult<Option<(Bound<'py, PyAny>, Bound<'py, PyAny>)>> {
        match self.next_raw(py)? {
            Some(item) => unpack2(&item).map(Some),
            None => Ok(None),
        }
    }
}

/// `a, b = item`.
fn unpack2<'py>(item: &Bound<'py, PyAny>) -> PyResult<(Bound<'py, PyAny>, Bound<'py, PyAny>)> {
    if let Ok(t) = item.cast::<PyTuple>() {
        if t.len() == 2 {
            return Ok((t.get_item(0)?, t.get_item(1)?));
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
        if got.len() > 2 {
            return Err(PyValueError::new_err(
                "too many values to unpack (expected 2)",
            ));
        }
    }
    if got.len() < 2 {
        return Err(PyValueError::new_err(format!(
            "not enough values to unpack (expected 2, got {})",
            got.len()
        )));
    }
    let b = got.remove(1);
    let a = got.remove(0);
    Ok((a, b))
}

fn type_name(o: &Bound<'_, PyAny>) -> String {
    o.get_type()
        .name()
        .map_or_else(|_| "object".to_owned(), |n| n.to_string())
}

fn pair(py: Python<'_>, a: &Bound<'_, PyAny>, b: &Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    Ok(PyTuple::new(py, [a, b])?.into_any().unbind())
}

/// A `str` argument of `regex.finditer(value)`.
fn regex_text(value: &Bound<'_, PyAny>) -> PyResult<Vec<u32>> {
    if value.is_instance_of::<PyString>() {
        return pystr_to_vec(value);
    }
    let bytes_like = value.is_instance_of::<pyo3::types::PyBytes>()
        || value.is_instance_of::<pyo3::types::PyByteArray>()
        || value.is_instance_of::<pyo3::types::PyMemoryView>();
    if bytes_like {
        Err(PyTypeError::new_err(
            "cannot use a string pattern on a bytes-like object",
        ))
    } else {
        Err(PyTypeError::new_err(format!(
            "expected string or bytes-like object, got '{}'",
            type_name(value)
        )))
    }
}

type WsConf = (bool, Py<PyAny>, Py<PyAny>, Py<PyAny>);

/// Queues the items `_replace_special` yields.
#[allow(
    clippy::too_many_arguments,
    reason = "mirrors the original's parameters"
)]
fn replace_special<'py, R>(
    py: Python<'py>,
    pending: &mut VecDeque<Py<PyAny>>,
    ttype: &Bound<'py, PyAny>,
    value: &Bound<'py, PyAny>,
    regex: &Arc<Pattern>,
    special: &Bound<'py, PyAny>,
    replace: &mut R,
) -> PyResult<()>
where
    R: FnMut(Python<'py>, &[u32]) -> PyResult<Bound<'py, PyAny>>,
{
    let text = regex_text(value)?;
    let pieces = core::split_special(regex, &text).map_err(to_pyerr)?;
    for p in pieces {
        if p.special {
            let repl = replace(py, &p.text)?;
            pending.push_back(pair(py, special, &repl)?);
        } else {
            let s = pystr_from_slice(py, &p.text)?;
            pending.push_back(pair(py, ttype, s.as_any())?);
        }
    }
    Ok(())
}

fn options_dict<'py>(
    py: Python<'py>,
    kwargs: Option<&Bound<'py, PyDict>>,
) -> PyResult<Bound<'py, PyDict>> {
    let d = PyDict::new(py);
    if let Some(k) = kwargs {
        d.update(k.as_mapping())?;
    }
    Ok(d)
}

fn base_init<'py>(
    slf: &Bound<'py, PyAny>,
    kwargs: Option<&Bound<'py, PyDict>>,
) -> PyResult<Bound<'py, PyDict>> {
    let opts = options_dict(slf.py(), kwargs)?;
    slf.setattr(intern!(slf.py(), "options"), &opts)?;
    Ok(opts)
}

/// A compiled regular expression held by a filter (`tag_re`).
#[pyclass(name = "Pattern")]
struct Regex {
    pattern: Arc<Pattern>,
}

#[pymethods]
impl Regex {
    #[getter]
    fn pattern<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyString>> {
        pystr_from_slice(py, self.pattern.pattern())
    }

    #[getter]
    fn flags(&self) -> i32 {
        self.pattern.flags()
    }

    fn __reduce__<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyTuple>> {
        let rebuild = ctx()?.filters_mod.bind(py).getattr("_rebuild_pattern")?;
        let args = PyTuple::new(
            py,
            [
                pystr_from_slice(py, self.pattern.pattern())?.into_any(),
                self.pattern.flags().into_pyobject(py)?.into_any(),
            ],
        )?;
        PyTuple::new(py, [rebuild, args.into_any()])
    }
}

/// Rebuild a pattern pickled by `Pattern.__reduce__`.
#[pyfunction]
fn _rebuild_pattern(text: &Bound<'_, PyAny>, flags: i32) -> PyResult<Regex> {
    let src = pystr_to_vec(text)?;
    let pattern = core::compile_with_flags(&src, flags).map_err(to_pyerr)?;
    Ok(Regex { pattern })
}

type MethodFn = fn(Python<'_>, &[Bound<'_, PyAny>]) -> PyResult<Py<PyAny>>;

/// A plain function stored in a class: callable on any object, binds like one.
#[pyclass(name = "function")]
struct PyMethod {
    qualname: &'static str,
    params: &'static [&'static str],
    f: MethodFn,
}

#[pyclass(name = "method")]
struct BoundPyMethod {
    meth: Py<PyMethod>,
    obj: Py<PyAny>,
}

fn plural(n: usize) -> &'static str {
    if n == 1 {
        ""
    } else {
        "s"
    }
}

impl PyMethod {
    fn invoke<'py>(
        &self,
        py: Python<'py>,
        args: Vec<Bound<'py, PyAny>>,
        kwargs: Option<&Bound<'py, PyDict>>,
    ) -> PyResult<Py<PyAny>> {
        let total = self.params.len();
        let given = args.len();
        if given > total {
            return Err(PyTypeError::new_err(format!(
                "{}() takes {total} positional argument{} but {given} {} given",
                self.qualname,
                plural(total),
                if given == 1 { "was" } else { "were" }
            )));
        }
        let mut slots: Vec<Option<Bound<'py, PyAny>>> = args.into_iter().map(Some).collect();
        slots.resize(total, None);
        if let Some(kw) = kwargs {
            for (k, v) in kw.iter() {
                let key: String = k.extract()?;
                match self.params.iter().position(|p| *p == key) {
                    Some(idx) if slots[idx].is_none() => slots[idx] = Some(v),
                    Some(_) => {
                        return Err(PyTypeError::new_err(format!(
                            "{}() got multiple values for argument '{key}'",
                            self.qualname
                        )))
                    }
                    None => {
                        return Err(PyTypeError::new_err(format!(
                            "{}() got an unexpected keyword argument '{key}'",
                            self.qualname
                        )))
                    }
                }
            }
        }
        let missing: Vec<String> = self
            .params
            .iter()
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
                self.qualname,
                missing.len(),
                plural(missing.len())
            )));
        }
        let full: Vec<Bound<'py, PyAny>> = slots.into_iter().flatten().collect();
        (self.f)(py, &full)
    }
}

#[pymethods]
impl PyMethod {
    #[pyo3(signature = (*args, **kwargs))]
    fn __call__<'py>(
        &self,
        py: Python<'py>,
        args: &Bound<'py, PyTuple>,
        kwargs: Option<&Bound<'py, PyDict>>,
    ) -> PyResult<Py<PyAny>> {
        self.invoke(py, args.iter().collect(), kwargs)
    }

    fn __get__(
        slf: &Bound<'_, Self>,
        obj: Option<&Bound<'_, PyAny>>,
        _owner: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Py<PyAny>> {
        match obj {
            Some(o) if !o.is_none() => Ok(Bound::new(
                slf.py(),
                BoundPyMethod {
                    meth: slf.clone().unbind(),
                    obj: o.clone().unbind(),
                },
            )?
            .into_any()
            .unbind()),
            _ => Ok(slf.clone().into_any().unbind()),
        }
    }

    #[getter]
    fn __name__(&self) -> &str {
        self.qualname.rsplit('.').next().unwrap_or(self.qualname)
    }

    #[getter]
    fn __qualname__(&self) -> &str {
        self.qualname
    }
}

#[pymethods]
impl BoundPyMethod {
    #[pyo3(signature = (*args, **kwargs))]
    fn __call__<'py>(
        &self,
        py: Python<'py>,
        args: &Bound<'py, PyTuple>,
        kwargs: Option<&Bound<'py, PyDict>>,
    ) -> PyResult<Py<PyAny>> {
        let mut all = vec![self.obj.bind(py).clone()];
        all.extend(args.iter());
        self.meth.bind(py).borrow().invoke(py, all, kwargs)
    }
}

// ------------------------------------------------------------------ Filter

/// Default filter.
#[pyclass(name = "Filter", subclass, dict, weakref)]
struct Filter {}

#[pymethods]
impl Filter {
    #[new]
    #[pyo3(signature = (*_args, **_kwargs))]
    fn new(_args: &Bound<'_, PyTuple>, _kwargs: Option<&Bound<'_, PyDict>>) -> Self {
        Self {}
    }

    #[pyo3(signature = (**options))]
    fn __init__(slf: &Bound<'_, Self>, options: Option<&Bound<'_, PyDict>>) -> PyResult<()> {
        base_init(slf.as_any(), options)?;
        Ok(())
    }

    /// Pickle by reconstruction with `copyreg.__newobj__` (works at every protocol).
    fn __reduce__<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyTuple>> {
        let py = slf.py();
        let probe = py.import("builtins")?.getattr("object")?.call0()?;
        let newobj = probe.call_method1("__reduce_ex__", (2,))?.get_item(0)?;
        let state = slf.call_method0("__getstate__")?;
        let cls = slf.get_type();
        PyTuple::new(
            py,
            [
                newobj,
                PyTuple::new(py, [cls.into_any()])?.into_any(),
                state,
            ],
        )
    }

    /// Pickle state: the instance dict (without native-only values).
    fn __getstate__<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyDict>> {
        let py = slf.py();
        let state = PyDict::new(py);
        let dict = slf.getattr("__dict__")?;
        for (k, v) in dict.cast::<PyDict>()?.iter() {
            if !v.is_instance_of::<Regex>() {
                state.set_item(k, v)?;
            }
        }
        Ok(state)
    }
}

/// Abstract class used by `simplefilter` to create simple function filters.
#[pyclass(name = "FunctionFilter", extends = Filter, subclass)]
struct FunctionFilter {}

#[pymethods]
impl FunctionFilter {
    #[new]
    #[pyo3(signature = (*_args, **_kwargs))]
    fn new(
        _args: &Bound<'_, PyTuple>,
        _kwargs: Option<&Bound<'_, PyDict>>,
    ) -> PyClassInitializer<Self> {
        PyClassInitializer::from(Filter {}).add_subclass(Self {})
    }

    #[pyo3(signature = (**options))]
    fn __init__(slf: &Bound<'_, Self>, options: Option<&Bound<'_, PyDict>>) -> PyResult<()> {
        if !slf.hasattr(intern!(slf.py(), "function"))? {
            let cls = slf.get_type().name()?;
            let repr = PyString::new(slf.py(), &cls.to_string()).repr()?;
            return Err(PyTypeError::new_err(format!(
                "{repr} used without bound function"
            )));
        }
        base_init(slf.as_any(), options)?;
        Ok(())
    }
}

#[doc = r####"
    Use this method to apply an iterable of filters to
    a stream. If lexer is given it's forwarded to the
    filter, otherwise the filter receives `None`.
    "####]
#[pyfunction]
#[pyo3(signature = (stream, filters, lexer = None))]
fn apply_filters(
    py: Python<'_>,
    stream: Py<PyAny>,
    filters: &Bound<'_, PyAny>,
    lexer: Option<Py<PyAny>>,
) -> PyResult<Py<PyAny>> {
    let lexer = lexer.unwrap_or_else(|| py.None());
    let mut stream = stream;
    for filter_ in filters.try_iter()? {
        let filter_ = filter_?.unbind();
        let upstream = stream;
        let lexer = lexer.clone_ref(py);
        let mut inner: Option<Py<PyIterator>> = None;
        stream = make_gen(py, move |py| {
            if inner.is_none() {
                let r = filter_
                    .bind(py)
                    .call_method1(intern!(py, "filter"), (lexer.bind(py), upstream.bind(py)))?;
                inner = Some(r.try_iter()?.unbind());
            }
            match &inner {
                Some(it) => Ok(it.bind(py).clone().next().transpose()?.map(Bound::unbind)),
                None => Ok(None),
            }
        })?;
    }
    Ok(stream)
}

#[doc = r####"
    Decorator that converts a function into a filter::

        @simplefilter
        def lowercase(self, lexer, stream, options):
            for ttype, value in stream:
                yield ttype, value.lower()
    "####]
#[pyfunction]
fn simplefilter(py: Python<'_>, f: &Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    let name = f.getattr("__name__")?;
    let ns = PyDict::new(py);
    ns.set_item("__module__", f.getattr("__module__")?)?;
    ns.set_item("__doc__", f.getattr("__doc__")?)?;
    ns.set_item("function", f)?;
    let bases = PyTuple::new(py, [py.get_type::<FunctionFilter>()])?;
    Ok(py
        .import("builtins")?
        .getattr("type")?
        .call1((name, bases, ns))?
        .unbind())
}

// ------------------------------------------------------------------ lookup

fn plugin_filters<'py>(py: Python<'py>) -> PyResult<Bound<'py, PyIterator>> {
    ctx()?.find_plugin_filters.bind(py).call0()?.try_iter()
}

#[doc = r####"Lookup a filter by name. Return None if not found."####]
#[pyfunction]
fn find_filter_class(py: Python<'_>, filtername: &Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    let filters = ctx()?.filters_mod.bind(py).getattr("FILTERS")?;
    if filters.contains(filtername)? {
        return Ok(filters.get_item(filtername)?.unbind());
    }
    for item in plugin_filters(py)? {
        let (name, cls) = unpack2(&item?)?;
        if name.eq(filtername)? {
            return Ok(cls.unbind());
        }
    }
    Ok(py.None())
}

#[doc = r####"Return an instantiated filter.

    Options are passed to the filter initializer if wanted.
    Raise a ClassNotFound if not found.
    "####]
#[pyfunction]
#[pyo3(signature = (filtername, **options))]
fn get_filter_by_name(
    py: Python<'_>,
    filtername: &Bound<'_, PyAny>,
    options: Option<&Bound<'_, PyDict>>,
) -> PyResult<Py<PyAny>> {
    let cls = find_filter_class(py, filtername)?;
    let cls = cls.bind(py);
    if cls.is_truthy()? {
        return Ok(cls.call((), options)?.unbind());
    }
    Err(ClassNotFound::new_err(format!(
        "filter {} not found",
        filtername.repr()?
    )))
}

#[doc = r####"Return a generator of all filter names."####]
#[pyfunction]
fn get_all_filters(py: Python<'_>) -> PyResult<Py<PyAny>> {
    let mut first: Option<Py<PyIterator>> = None;
    let mut second: Option<Py<PyIterator>> = None;
    make_gen(py, move |py| {
        if second.is_none() {
            if first.is_none() {
                let f = ctx()?.filters_mod.bind(py).getattr("FILTERS")?;
                first = Some(f.try_iter()?.unbind());
            }
            if let Some(it) = &first {
                if let Some(v) = it.bind(py).clone().next().transpose()? {
                    return Ok(Some(v.unbind()));
                }
            }
            second = Some(plugin_filters(py)?.unbind());
        }
        if let Some(it) = &second {
            if let Some(item) = it.bind(py).clone().next().transpose()? {
                let (name, _) = unpack2(&item)?;
                return Ok(Some(name.unbind()));
            }
        }
        Ok(None)
    })
}

// ------------------------------------------------------------------ filters

fn opt_call<'py>(
    f: &Py<PyAny>,
    py: Python<'py>,
    args: impl pyo3::call::PyCallArgs<'py>,
) -> PyResult<Bound<'py, PyAny>> {
    f.bind(py).call1(args)
}

/// Highlight special code tags in comments and docstrings.
#[pyclass(name = "CodeTagFilter", extends = Filter, subclass)]
struct CodeTagFilter {}

#[pymethods]
impl CodeTagFilter {
    #[new]
    #[pyo3(signature = (*_args, **_kwargs))]
    fn new(
        _args: &Bound<'_, PyTuple>,
        _kwargs: Option<&Bound<'_, PyDict>>,
    ) -> PyClassInitializer<Self> {
        PyClassInitializer::from(Filter {}).add_subclass(Self {})
    }

    #[pyo3(signature = (**options))]
    fn __init__(slf: &Bound<'_, Self>, options: Option<&Bound<'_, PyDict>>) -> PyResult<()> {
        let opts = base_init(slf.as_any(), options)?;
        build_tag_re(slf, &opts)
    }

    fn __setstate__(slf: &Bound<'_, Self>, state: &Bound<'_, PyDict>) -> PyResult<()> {
        let dict = slf.getattr("__dict__")?;
        let dict = dict.cast::<PyDict>()?;
        for (k, v) in state.iter() {
            dict.set_item(k, v)?;
        }
        if !dict.contains("tag_re")? {
            if let Some(opts) = dict.get_item("options")? {
                build_tag_re(slf, opts.cast::<PyDict>()?)?;
            }
        }
        Ok(())
    }
}

fn build_tag_re(slf: &Bound<'_, CodeTagFilter>, opts: &Bound<'_, PyDict>) -> PyResult<()> {
    {
        let py = slf.py();
        let default = PyList::new(py, ["XXX", "TODO", "FIXME", "BUG", "NOTE"])?;
        let tags = opt_call(&ctx()?.get_list_opt, py, (opts, "codetags", default))?;
        let mut tag_list = Vec::new();
        for t in tags.try_iter()? {
            let t = t?;
            if t.is_truthy()? {
                tag_list.push(regex_text_for_escape(&t)?);
            }
        }
        // `re.escape(tag) for tag in tags if tag`: the tags are `str`s.
        let pat = core::code_tag_pattern(&tag_list).map_err(to_pyerr)?;
        slf.setattr("tag_re", Bound::new(py, Regex { pattern: pat })?)?;
        Ok(())
    }
}

fn regex_text_for_escape(tag: &Bound<'_, PyAny>) -> PyResult<Vec<u32>> {
    if tag.is_instance_of::<PyString>() {
        pystr_to_vec(tag)
    } else {
        Err(PyTypeError::new_err(format!(
            "expected str instance, {} found",
            type_name(tag)
        )))
    }
}

/// Convert mathematical symbols into Unicode characters.
#[pyclass(name = "SymbolFilter", extends = Filter, subclass)]
struct SymbolFilter {}

fn symbol_dict<'py>(py: Python<'py>, lang: &str) -> PyResult<Bound<'py, PyDict>> {
    let d = PyDict::new(py);
    for (k, v) in core::symbol_table(lang).unwrap_or_default() {
        d.set_item(k, v)?;
    }
    Ok(d)
}

#[pymethods]
impl SymbolFilter {
    #[new]
    #[pyo3(signature = (*_args, **_kwargs))]
    fn new(
        _args: &Bound<'_, PyTuple>,
        _kwargs: Option<&Bound<'_, PyDict>>,
    ) -> PyClassInitializer<Self> {
        PyClassInitializer::from(Filter {}).add_subclass(Self {})
    }

    #[pyo3(signature = (**options))]
    fn __init__(slf: &Bound<'_, Self>, options: Option<&Bound<'_, PyDict>>) -> PyResult<()> {
        let py = slf.py();
        let opts = base_init(slf.as_any(), options)?;
        let choices = PyList::new(py, ["isabelle", "latex"])?;
        let lang = opt_call(
            &ctx()?.get_choice_opt,
            py,
            (&opts, "lang", choices, "isabelle"),
        )?;
        let map = slf.getattr("lang_map")?;
        slf.setattr("symbols", map.get_item(lang)?)?;
        Ok(())
    }
}

/// Convert keywords to lowercase or uppercase or capitalize them.
#[pyclass(name = "KeywordCaseFilter", extends = Filter, subclass)]
struct KeywordCaseFilter {}

#[pymethods]
impl KeywordCaseFilter {
    #[new]
    #[pyo3(signature = (*_args, **_kwargs))]
    fn new(
        _args: &Bound<'_, PyTuple>,
        _kwargs: Option<&Bound<'_, PyDict>>,
    ) -> PyClassInitializer<Self> {
        PyClassInitializer::from(Filter {}).add_subclass(Self {})
    }

    #[pyo3(signature = (**options))]
    fn __init__(slf: &Bound<'_, Self>, options: Option<&Bound<'_, PyDict>>) -> PyResult<()> {
        let py = slf.py();
        let opts = base_init(slf.as_any(), options)?;
        let choices = PyList::new(py, ["lower", "upper", "capitalize"])?;
        let case = opt_call(
            &ctx()?.get_choice_opt,
            py,
            (&opts, "case", choices, "lower"),
        )?;
        let str_type = py.import("builtins")?.getattr("str")?;
        slf.setattr("convert", str_type.getattr(case.cast::<PyString>()?)?)?;
        Ok(())
    }
}

/// Highlight a normal Name (and Name.*) token with a different token type.
#[pyclass(name = "NameHighlightFilter", extends = Filter, subclass)]
struct NameHighlightFilter {}

#[pymethods]
impl NameHighlightFilter {
    #[new]
    #[pyo3(signature = (*_args, **_kwargs))]
    fn new(
        _args: &Bound<'_, PyTuple>,
        _kwargs: Option<&Bound<'_, PyDict>>,
    ) -> PyClassInitializer<Self> {
        PyClassInitializer::from(Filter {}).add_subclass(Self {})
    }

    #[pyo3(signature = (**options))]
    fn __init__(slf: &Bound<'_, Self>, options: Option<&Bound<'_, PyDict>>) -> PyResult<()> {
        let py = slf.py();
        let c = ctx()?;
        let opts = base_init(slf.as_any(), options)?;
        let names = opt_call(&c.get_list_opt, py, (&opts, "names", PyList::empty(py)))?;
        let set = py.import("builtins")?.getattr("set")?.call1((names,))?;
        slf.setattr("names", set)?;
        let tokentype = opts.get_item("tokentype")?;
        match tokentype {
            Some(t) if t.is_truthy()? => {
                slf.setattr("tokentype", c.string_to_tokentype.bind(py).call1((t,))?)?;
            }
            _ => slf.setattr("tokentype", c.name_function.bind(py))?,
        }
        Ok(())
    }
}

/// Raise an exception when the lexer generates an error token.
#[pyclass(name = "RaiseOnErrorTokenFilter", extends = Filter, subclass)]
struct RaiseOnErrorTokenFilter {}

#[pymethods]
impl RaiseOnErrorTokenFilter {
    #[new]
    #[pyo3(signature = (*_args, **_kwargs))]
    fn new(
        _args: &Bound<'_, PyTuple>,
        _kwargs: Option<&Bound<'_, PyDict>>,
    ) -> PyClassInitializer<Self> {
        PyClassInitializer::from(Filter {}).add_subclass(Self {})
    }

    #[pyo3(signature = (**options))]
    fn __init__(slf: &Bound<'_, Self>, options: Option<&Bound<'_, PyDict>>) -> PyResult<()> {
        let py = slf.py();
        let opts = base_init(slf.as_any(), options)?;
        let exc = match opts.get_item("excclass")? {
            Some(e) => e,
            None => py.get_type::<ErrorToken>().into_any(),
        };
        slf.setattr("exception", &exc)?;
        let builtins = py.import("builtins")?;
        let checked = builtins
            .getattr("issubclass")?
            .call1((&exc, builtins.getattr("Exception")?))
            .and_then(|r| {
                if r.is_truthy()? {
                    Ok(())
                } else {
                    Err(PyTypeError::new_err(()))
                }
            });
        match checked {
            Ok(()) => Ok(()),
            Err(e) if e.is_instance_of::<PyTypeError>(py) => Err(OptionError::new_err(
                "excclass option is not an exception class",
            )),
            Err(e) => Err(e),
        }
    }
}

/// Convert tabs, newlines and/or spaces to visible characters.
#[pyclass(name = "VisibleWhitespaceFilter", extends = Filter, subclass)]
struct VisibleWhitespaceFilter {}

#[pymethods]
impl VisibleWhitespaceFilter {
    #[new]
    #[pyo3(signature = (*_args, **_kwargs))]
    fn new(
        _args: &Bound<'_, PyTuple>,
        _kwargs: Option<&Bound<'_, PyDict>>,
    ) -> PyClassInitializer<Self> {
        PyClassInitializer::from(Filter {}).add_subclass(Self {})
    }

    #[pyo3(signature = (**options))]
    fn __init__(slf: &Bound<'_, Self>, options: Option<&Bound<'_, PyDict>>) -> PyResult<()> {
        let py = slf.py();
        let c = ctx()?;
        let opts = base_init(slf.as_any(), options)?;
        for (name, default) in [("spaces", "·"), ("tabs", "»"), ("newlines", "¶")] {
            let opt = match opts.get_item(name)? {
                Some(o) => o,
                None => false.into_pyobject(py)?.to_owned().into_any(),
            };
            let single = match opt.cast::<PyString>() {
                Ok(s) => s.len()? == 1,
                Err(_) => false,
            };
            if single {
                slf.setattr(name, &opt)?;
            } else if opt.is_truthy()? {
                slf.setattr(name, default)?;
            } else {
                slf.setattr(name, "")?;
            }
        }
        let tabsize = opt_call(&c.get_int_opt, py, (&opts, "tabsize", 8))?;
        let tabs = slf.getattr("tabs")?;
        if tabs.is_truthy()? {
            let pad = PyString::new(py, " ").mul(tabsize.sub(1)?)?;
            slf.setattr("tabs", tabs.add(pad)?)?;
        }
        let newlines = slf.getattr("newlines")?;
        if newlines.is_truthy()? {
            slf.setattr("newlines", newlines.add("\n")?)?;
        }
        slf.setattr(
            "wstt",
            opt_call(&c.get_bool_opt, py, (&opts, "wstokentype", true))?,
        )?;
        Ok(())
    }
}

/// Gobble source code lines (eats initial characters).
#[pyclass(name = "GobbleFilter", extends = Filter, subclass)]
struct GobbleFilter {}

#[pymethods]
impl GobbleFilter {
    #[new]
    #[pyo3(signature = (*_args, **_kwargs))]
    fn new(
        _args: &Bound<'_, PyTuple>,
        _kwargs: Option<&Bound<'_, PyDict>>,
    ) -> PyClassInitializer<Self> {
        PyClassInitializer::from(Filter {}).add_subclass(Self {})
    }

    #[pyo3(signature = (**options))]
    fn __init__(slf: &Bound<'_, Self>, options: Option<&Bound<'_, PyDict>>) -> PyResult<()> {
        let py = slf.py();
        let opts = base_init(slf.as_any(), options)?;
        slf.setattr("n", opt_call(&ctx()?.get_int_opt, py, (&opts, "n", 0))?)?;
        Ok(())
    }
}

/// Merge consecutive tokens with the same token type in the output stream.
#[pyclass(name = "TokenMergeFilter", extends = Filter, subclass)]
struct TokenMergeFilter {}

#[pymethods]
impl TokenMergeFilter {
    #[new]
    #[pyo3(signature = (*_args, **_kwargs))]
    fn new(
        _args: &Bound<'_, PyTuple>,
        _kwargs: Option<&Bound<'_, PyDict>>,
    ) -> PyClassInitializer<Self> {
        PyClassInitializer::from(Filter {}).add_subclass(Self {})
    }

    #[pyo3(signature = (**options))]
    fn __init__(slf: &Bound<'_, Self>, options: Option<&Bound<'_, PyDict>>) -> PyResult<()> {
        base_init(slf.as_any(), options)?;
        Ok(())
    }
}

// ------------------------------------------------------------------ module

#[allow(clippy::too_many_lines, reason = "one registration list")]
pub fn register(mods: &Mods<'_>) -> PyResult<()> {
    let py = mods.root().py();
    let util = mods.get("util");
    let token = mods.get("token");
    let plugin = mods.get("plugin");
    let fm = mods.get("filters");
    let tk = |p: &str| token_to_py(py, TokenType::from_path(p));
    let ctx = Ctx {
        filters_mod: fm.clone().into_any().unbind(),
        get_list_opt: util.getattr("get_list_opt")?.unbind(),
        get_int_opt: util.getattr("get_int_opt")?.unbind(),
        get_bool_opt: util.getattr("get_bool_opt")?.unbind(),
        get_choice_opt: util.getattr("get_choice_opt")?.unbind(),
        string_to_tokentype: token.getattr("string_to_tokentype")?.unbind(),
        find_plugin_filters: plugin.getattr("find_plugin_filters")?.unbind(),
        string_doc: tk("String.Doc"),
        comment: tk("Comment"),
        comment_preproc: tk("Comment.Preproc"),
        comment_special: tk("Comment.Special"),
        keyword: tk("Keyword"),
        name: tk("Name"),
        name_function: tk("Name.Function"),
        error: tk("Error"),
        whitespace: tk("Text.Whitespace"),
    };
    let _ = CTX.set(ctx);

    let fl = mods.get("filter");
    fl.add_class::<Filter>()?;
    fl.add_class::<FunctionFilter>()?;
    fl.add_function(wrap_pyfunction!(apply_filters, fl)?)?;
    fl.add_function(wrap_pyfunction!(simplefilter, fl)?)?;
    let ff = py.get_type::<FunctionFilter>();
    ff.setattr("function", py.None())?;

    fm.add_function(wrap_pyfunction!(_rebuild_pattern, fm)?)?;
    fm.add("ErrorToken", py.get_type::<ErrorToken>())?;
    macro_rules! add {
        ($($t:ty),*) => {$( fm.add_class::<$t>()?; )*};
    }
    add!(
        CodeTagFilter,
        SymbolFilter,
        KeywordCaseFilter,
        NameHighlightFilter,
        RaiseOnErrorTokenFilter,
        VisibleWhitespaceFilter,
        GobbleFilter,
        TokenMergeFilter
    );
    install_methods(py, mods)?;
    fm.add_function(wrap_pyfunction!(find_filter_class, fm)?)?;
    fm.add_function(wrap_pyfunction!(get_filter_by_name, fm)?)?;
    fm.add_function(wrap_pyfunction!(get_all_filters, fm)?)?;

    // Class attributes of SymbolFilter.
    let sf = py.get_type::<SymbolFilter>();
    let latex = symbol_dict(py, "latex")?;
    let isabelle = symbol_dict(py, "isabelle")?;
    let lang_map = PyDict::new(py);
    lang_map.set_item("isabelle", &isabelle)?;
    lang_map.set_item("latex", &latex)?;
    sf.setattr("latex_symbols", latex)?;
    sf.setattr("isabelle_symbols", isabelle)?;
    sf.setattr("lang_map", lang_map)?;

    // FILTERS, in the original's order.
    let table = PyDict::new(py);
    for (key, cls) in [
        ("codetagify", py.get_type::<CodeTagFilter>().into_any()),
        ("keywordcase", py.get_type::<KeywordCaseFilter>().into_any()),
        ("highlight", py.get_type::<NameHighlightFilter>().into_any()),
        (
            "raiseonerror",
            py.get_type::<RaiseOnErrorTokenFilter>().into_any(),
        ),
        (
            "whitespace",
            py.get_type::<VisibleWhitespaceFilter>().into_any(),
        ),
        ("gobble", py.get_type::<GobbleFilter>().into_any()),
        ("tokenmerge", py.get_type::<TokenMergeFilter>().into_any()),
        ("symbols", py.get_type::<SymbolFilter>().into_any()),
    ] {
        table.set_item(key, cls)?;
    }
    fm.add("FILTERS", table)?;

    // Docstrings of the classes.
    for (module, names) in [
        ("filter", vec!["Filter", "FunctionFilter"]),
        (
            "filters",
            vec![
                "CodeTagFilter",
                "SymbolFilter",
                "KeywordCaseFilter",
                "NameHighlightFilter",
                "RaiseOnErrorTokenFilter",
                "VisibleWhitespaceFilter",
                "GobbleFilter",
                "TokenMergeFilter",
            ],
        ),
    ] {
        let m = mods.get(module);
        for n in names {
            let cls = m.getattr(n)?.cast_into::<PyType>()?;
            cls.setattr("__doc__", doc_of(n))?;
            cls.setattr("__module__", format!("pygments.{module}"))?;
        }
    }
    Ok(())
}

// ---- method bodies (callable on any object, as plain functions are)

fn function_filter_filter(
    slf: &Bound<'_, PyAny>,
    lexer: Py<PyAny>,
    stream: Py<PyAny>,
) -> PyResult<Py<PyAny>> {
    let me: Py<PyAny> = slf.clone().into_any().unbind();
    let mut inner: Option<Py<PyIterator>> = None;
    make_gen(slf.py(), move |py| {
        if inner.is_none() {
            let me = me.bind(py);
            let func = me.attr("function")?;
            let opts = me.attr("options")?;
            let r = func.call1((lexer.bind(py), stream.bind(py), opts))?;
            inner = Some(r.try_iter()?.unbind());
        }
        match &inner {
            Some(it) => Ok(it.bind(py).clone().next().transpose()?.map(Bound::unbind)),
            None => Ok(None),
        }
    })
}

fn code_tag_filter_filter(
    slf: &Bound<'_, PyAny>,
    _lexer: Py<PyAny>,
    stream: Py<PyAny>,
) -> PyResult<Py<PyAny>> {
    let me = slf.clone().unbind();
    let mut up = Upstream::new(stream);
    let mut pending: VecDeque<Py<PyAny>> = VecDeque::new();
    let mut regex: Option<Arc<Pattern>> = None;
    make_gen(slf.py(), move |py| {
        let c = ctx()?;
        if regex.is_none() {
            let attr = me.bind(py).attr("tag_re")?;
            regex = Some(attr.cast::<Regex>()?.borrow().pattern.clone());
        }
        let Some(regex) = regex.as_ref() else {
            return Ok(None);
        };
        loop {
            if let Some(p) = pending.pop_front() {
                return Ok(Some(p));
            }
            let Some((ttype, value)) = up.next_pair(py)? else {
                return Ok(None);
            };
            let hit = c.string_doc.bind(py).contains(&ttype)?
                || (c.comment.bind(py).contains(&ttype)?
                    && !c.comment_preproc.bind(py).contains(&ttype)?);
            if hit {
                let special = c.comment_special.bind(py);
                replace_special(
                    py,
                    &mut pending,
                    &ttype,
                    &value,
                    regex,
                    special,
                    &mut |py, t| Ok(pystr_from_slice(py, t)?.into_any()),
                )?;
            } else {
                pending.push_back(pair(py, &ttype, &value)?);
            }
        }
    })
}

fn symbol_filter_filter(
    slf: &Bound<'_, PyAny>,
    _lexer: Py<PyAny>,
    stream: Py<PyAny>,
) -> PyResult<Py<PyAny>> {
    let me: Py<PyAny> = slf.clone().into_any().unbind();
    let mut up = Upstream::new(stream);
    make_gen(slf.py(), move |py| {
        let Some((ttype, value)) = up.next_pair(py)? else {
            return Ok(None);
        };
        let symbols = me.bind(py).attr("symbols")?;
        if symbols.contains(&value)? {
            let r = symbols.get_item(&value)?;
            pair(py, &ttype, &r).map(Some)
        } else {
            pair(py, &ttype, &value).map(Some)
        }
    })
}

fn keyword_case_filter_filter(
    slf: &Bound<'_, PyAny>,
    _lexer: Py<PyAny>,
    stream: Py<PyAny>,
) -> PyResult<Py<PyAny>> {
    let me: Py<PyAny> = slf.clone().into_any().unbind();
    let mut up = Upstream::new(stream);
    make_gen(slf.py(), move |py| {
        let Some((ttype, value)) = up.next_pair(py)? else {
            return Ok(None);
        };
        if ctx()?.keyword.bind(py).contains(&ttype)? {
            let conv = me.bind(py).attr("convert")?;
            let v = conv.call1((&value,))?;
            pair(py, &ttype, &v).map(Some)
        } else {
            pair(py, &ttype, &value).map(Some)
        }
    })
}

fn name_highlight_filter_filter(
    slf: &Bound<'_, PyAny>,
    _lexer: Py<PyAny>,
    stream: Py<PyAny>,
) -> PyResult<Py<PyAny>> {
    let me: Py<PyAny> = slf.clone().into_any().unbind();
    let mut up = Upstream::new(stream);
    make_gen(slf.py(), move |py| {
        let Some((ttype, value)) = up.next_pair(py)? else {
            return Ok(None);
        };
        let me = me.bind(py);
        if ctx()?.name.bind(py).contains(&ttype)? && me.attr("names")?.contains(&value)? {
            let tt = me.attr("tokentype")?;
            pair(py, &tt, &value).map(Some)
        } else {
            pair(py, &ttype, &value).map(Some)
        }
    })
}

fn raise_on_error_token_filter_filter(
    slf: &Bound<'_, PyAny>,
    _lexer: Py<PyAny>,
    stream: Py<PyAny>,
) -> PyResult<Py<PyAny>> {
    let me: Py<PyAny> = slf.clone().into_any().unbind();
    let mut up = Upstream::new(stream);
    make_gen(slf.py(), move |py| {
        let Some((ttype, value)) = up.next_pair(py)? else {
            return Ok(None);
        };
        if ttype.is(ctx()?.error.bind(py)) {
            let exc = me.bind(py).attr("exception")?.call1((&value,))?;
            return Err(PyErr::from_value(exc));
        }
        pair(py, &ttype, &value).map(Some)
    })
}

fn visible_whitespace_filter_filter(
    slf: &Bound<'_, PyAny>,
    _lexer: Py<PyAny>,
    stream: Py<PyAny>,
) -> PyResult<Py<PyAny>> {
    let me: Py<PyAny> = slf.clone().into_any().unbind();
    let mut up = Upstream::new(stream);
    let mut pending: VecDeque<Py<PyAny>> = VecDeque::new();
    // (wstt, spaces, tabs, newlines) read at the first `next()`.
    let mut conf: Option<WsConf> = None;
    let mut ws_regex: Option<Arc<Pattern>> = None;
    make_gen(slf.py(), move |py| {
        let c = ctx()?;
        let meb = me.bind(py);
        if conf.is_none() {
            let wstt = meb.attr("wstt")?.is_truthy()?;
            let (mut spaces, mut tabs, mut newlines) = (
                meb.attr("spaces")?,
                meb.attr("tabs")?,
                meb.attr("newlines")?,
            );
            if wstt {
                if !spaces.is_truthy()? {
                    spaces = PyString::new(py, " ").into_any();
                }
                if !tabs.is_truthy()? {
                    tabs = PyString::new(py, "\t").into_any();
                }
                if !newlines.is_truthy()? {
                    newlines = PyString::new(py, "\n").into_any();
                }
            }
            conf = Some((wstt, spaces.unbind(), tabs.unbind(), newlines.unbind()));
        }
        let Some((wstt, spaces, tabs, newlines)) = conf.as_ref() else {
            return Ok(None);
        };
        loop {
            if let Some(p) = pending.pop_front() {
                return Ok(Some(p));
            }
            let Some((ttype, value)) = up.next_pair(py)? else {
                return Ok(None);
            };
            if *wstt {
                let regex = match &ws_regex {
                    Some(r) => r.clone(),
                    None => {
                        let r = core::whitespace_pattern().map_err(to_pyerr)?;
                        ws_regex = Some(r.clone());
                        r
                    }
                };
                let ws = c.whitespace.bind(py);
                replace_special(
                    py,
                    &mut pending,
                    &ttype,
                    &value,
                    &regex,
                    ws,
                    &mut |py, t| {
                        let pick = match t {
                            [32] => Some(spaces),
                            [9] => Some(tabs),
                            [10] => Some(newlines),
                            _ => None,
                        };
                        match pick {
                            Some(p) => Ok(p.bind(py).clone()),
                            None => Ok(pystr_from_slice(py, t)?.into_any()),
                        }
                    },
                )?;
            } else {
                let mut value = value;
                for (needle, rep) in [(" ", spaces), ("\t", tabs), ("\n", newlines)] {
                    let rep = rep.bind(py);
                    if rep.is_truthy()? {
                        value = value.call_method1("replace", (needle, rep))?;
                    }
                }
                pending.push_back(pair(py, &ttype, &value)?);
            }
        }
    })
}

fn gobble_filter_gobble<'py>(
    py: Python<'py>,
    _slf: &Bound<'py, PyAny>,
    value: &Bound<'py, PyAny>,
    left: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyTuple>> {
    let lt = left.lt(value.len()?)?;
    if lt {
        let slice = py
            .import("builtins")?
            .getattr("slice")?
            .call1((left, py.None()))?;
        let sliced = value.get_item(slice)?;
        return PyTuple::new(py, [sliced, 0usize.into_pyobject(py)?.into_any()]);
    }
    let rest = left.sub(value.len()?)?;
    PyTuple::new(py, [PyString::new(py, "").into_any(), rest])
}

fn gobble_filter_filter(
    slf: &Bound<'_, PyAny>,
    _lexer: Py<PyAny>,
    stream: Py<PyAny>,
) -> PyResult<Py<PyAny>> {
    let me: Py<PyAny> = slf.clone().into_any().unbind();
    let mut up = Upstream::new(stream);
    let mut left: Option<Py<PyAny>> = None;
    make_gen(slf.py(), move |py| {
        let meb = me.bind(py);
        let n = meb.attr("n")?;
        let mut cur = match &left {
            Some(l) => l.bind(py).clone(),
            None => n.clone(),
        };
        loop {
            let Some((ttype, value)) = up.next_pair(py)? else {
                left = Some(cur.unbind());
                return Ok(None);
            };
            let parts = value.call_method1("split", ("\n",))?;
            let parts = parts.cast::<PyList>().map_err(PyErr::from)?;
            let (p0, l) = unpack2(&meb.call_method1("gobble", (parts.get_item(0)?, &cur))?)?;
            parts.set_item(0, p0)?;
            cur = l;
            for i in 1..parts.len() {
                let (p, l) = unpack2(&meb.call_method1("gobble", (parts.get_item(i)?, &n))?)?;
                parts.set_item(i, p)?;
                cur = l;
            }
            let joined = PyString::new(py, "\n").call_method1("join", (parts,))?;
            left = Some(cur.clone().unbind());
            if !joined.eq("")? {
                return pair(py, &ttype, &joined).map(Some);
            }
        }
    })
}

fn token_merge_filter_filter(
    slf: &Bound<'_, PyAny>,
    _lexer: Py<PyAny>,
    stream: Py<PyAny>,
) -> PyResult<Py<PyAny>> {
    let mut up = Upstream::new(stream);
    let mut cur: Option<(Py<PyAny>, Py<PyAny>)> = None;
    let mut finished = false;
    make_gen(slf.py(), move |py| {
        if finished {
            return Ok(None);
        }
        loop {
            let Some((ttype, value)) = up.next_pair(py)? else {
                finished = true;
                return match cur.take() {
                    Some((t, v)) if !t.bind(py).is_none() => {
                        pair(py, t.bind(py), v.bind(py)).map(Some)
                    }
                    _ => Ok(None),
                };
            };
            let (ct, cv) = match cur.take() {
                Some(x) => x,
                None => (py.None(), py.None()),
            };
            if ttype.is(ct.bind(py)) {
                let nv = cv.bind(py).add(&value)?;
                cur = Some((ct, nv.unbind()));
            } else {
                cur = Some((ttype.clone().unbind(), value.unbind()));
                if !ct.bind(py).is_none() {
                    return pair(py, ct.bind(py), cv.bind(py)).map(Some);
                }
            }
        }
    })
}

fn filter_base(_py: Python<'_>, _a: &[Bound<'_, PyAny>]) -> PyResult<Py<PyAny>> {
    Err(PyNotImplementedError::new_err(()))
}

macro_rules! filter_wrapper {
    ($name:ident, $target:ident) => {
        fn $name(_py: Python<'_>, a: &[Bound<'_, PyAny>]) -> PyResult<Py<PyAny>> {
            let [slf, lexer, stream] = a else {
                return Err(PyTypeError::new_err("filter() takes 3 arguments"));
            };
            $target(slf, lexer.clone().unbind(), stream.clone().unbind())
        }
    };
}
filter_wrapper!(w_function, function_filter_filter);
filter_wrapper!(w_codetag, code_tag_filter_filter);
filter_wrapper!(w_symbol, symbol_filter_filter);
filter_wrapper!(w_keyword, keyword_case_filter_filter);
filter_wrapper!(w_name, name_highlight_filter_filter);
filter_wrapper!(w_raise, raise_on_error_token_filter_filter);
filter_wrapper!(w_ws, visible_whitespace_filter_filter);
filter_wrapper!(w_gobble, gobble_filter_filter);
filter_wrapper!(w_merge, token_merge_filter_filter);

fn w_gobble_method(py: Python<'_>, a: &[Bound<'_, PyAny>]) -> PyResult<Py<PyAny>> {
    let [slf, value, left] = a else {
        return Err(PyTypeError::new_err("gobble() takes 3 arguments"));
    };
    Ok(gobble_filter_gobble(py, slf, value, left)?
        .into_any()
        .unbind())
}

fn install_methods(py: Python<'_>, mods: &Mods<'_>) -> PyResult<()> {
    let table: [(&str, &str, &'static str, &'static [&'static str], MethodFn); 11] = [
        (
            "filter",
            "Filter",
            "Filter.filter",
            &["self", "lexer", "stream"],
            filter_base,
        ),
        (
            "filter",
            "FunctionFilter",
            "FunctionFilter.filter",
            &["self", "lexer", "stream"],
            w_function,
        ),
        (
            "filters",
            "CodeTagFilter",
            "CodeTagFilter.filter",
            &["self", "lexer", "stream"],
            w_codetag,
        ),
        (
            "filters",
            "SymbolFilter",
            "SymbolFilter.filter",
            &["self", "lexer", "stream"],
            w_symbol,
        ),
        (
            "filters",
            "KeywordCaseFilter",
            "KeywordCaseFilter.filter",
            &["self", "lexer", "stream"],
            w_keyword,
        ),
        (
            "filters",
            "NameHighlightFilter",
            "NameHighlightFilter.filter",
            &["self", "lexer", "stream"],
            w_name,
        ),
        (
            "filters",
            "RaiseOnErrorTokenFilter",
            "RaiseOnErrorTokenFilter.filter",
            &["self", "lexer", "stream"],
            w_raise,
        ),
        (
            "filters",
            "VisibleWhitespaceFilter",
            "VisibleWhitespaceFilter.filter",
            &["self", "lexer", "stream"],
            w_ws,
        ),
        (
            "filters",
            "GobbleFilter",
            "GobbleFilter.filter",
            &["self", "lexer", "stream"],
            w_gobble,
        ),
        (
            "filters",
            "TokenMergeFilter",
            "TokenMergeFilter.filter",
            &["self", "lexer", "stream"],
            w_merge,
        ),
        (
            "filters",
            "GobbleFilter",
            "GobbleFilter.gobble",
            &["self", "value", "left"],
            w_gobble_method,
        ),
    ];
    for (module, class, qualname, params, f) in table {
        let cls = mods.get(module).getattr(class)?;
        let attr = qualname.rsplit('.').next().unwrap_or("filter");
        cls.setattr(
            attr,
            Bound::new(
                py,
                PyMethod {
                    qualname,
                    params,
                    f,
                },
            )?,
        )?;
    }
    Ok(())
}
