//! Python bindings for `sqlparse.utils`.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, OnceLock};

use pyo3::exceptions::{
    PyAttributeError, PyIndexError, PyRecursionError, PyRuntimeError, PyValueError,
};
use pyo3::prelude::*;
use pyo3::types::{PyCFunction, PyDict, PyList, PyString, PyTuple};
use sqlparse_port_core::utils as core;

const ISLICE_MESSAGE: &str =
    "Stop argument for islice() must be None or an integer: 0 <= x <= sys.maxsize.";

/// Lone surrogates cannot be Rust `char`s: they travel as private-use stand-ins.
/// The stand-in base is 0 until a lone surrogate has been seen, so text without
/// lone surrogates is never rewritten; it moves if the text uses the range.
static STAND_IN_BASE: AtomicU32 = AtomicU32::new(0);
const DEFAULT_BASE: u32 = 0x10_D800;

fn pick_base(used: impl Iterator<Item = u32> + Clone) -> u32 {
    let cur = STAND_IN_BASE.load(Ordering::Relaxed);
    let candidates = [
        if cur == 0 { DEFAULT_BASE } else { cur },
        DEFAULT_BASE,
        0x10_F000,
        0x10_E000,
        0x10_D000,
        0xF_F000,
        0xF_E000,
    ];
    for base in candidates {
        let mut it = used.clone();
        if !it.any(|u| (base..base + 0x800).contains(&u)) {
            return base;
        }
    }
    DEFAULT_BASE
}

/// The characters of a Python `str`, lone surrogates mapped to stand-ins.
pub(crate) fn chars_of(s: &Bound<'_, PyString>) -> PyResult<Vec<char>> {
    if let Ok(t) = s.to_str() {
        let cur = STAND_IN_BASE.load(Ordering::Relaxed);
        if cur != 0 && t.chars().any(|c| (cur..cur + 0x800).contains(&(c as u32))) {
            STAND_IN_BASE.store(pick_base(t.chars().map(|c| c as u32)), Ordering::Relaxed);
        }
        return Ok(t.chars().collect());
    }
    let bytes: Vec<u8> = s
        .call_method1("encode", ("utf-32-le", "surrogatepass"))?
        .extract()?;
    let units: Vec<u32> = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| u32::from_le_bytes(*c))
        .collect();
    let base = pick_base(
        units
            .iter()
            .copied()
            .filter(|u| !(0xD800..0xE000).contains(u)),
    );
    STAND_IN_BASE.store(base, Ordering::Relaxed);
    Ok(units
        .iter()
        .map(|&u| {
            let mapped = if (0xD800..0xE000).contains(&u) {
                base + (u - 0xD800)
            } else {
                u
            };
            char::from_u32(mapped).unwrap_or('\u{FFFD}')
        })
        .collect())
}

/// A Python `str` for Rust text, stand-ins mapped back to lone surrogates.
pub(crate) fn py_string<'py>(py: Python<'py>, s: &str) -> PyResult<Bound<'py, PyAny>> {
    let base = STAND_IN_BASE.load(Ordering::Relaxed);
    let marked = base != 0
        && s.chars()
            .any(|c| (base..base + 0x800).contains(&(c as u32)));
    if !marked {
        return Ok(PyString::new(py, s).into_any());
    }
    let mut bytes = Vec::with_capacity(s.len() * 4);
    for c in s.chars() {
        let u = c as u32;
        let u = if (base..base + 0x800).contains(&u) {
            u - base + 0xD800
        } else {
            u
        };
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    pyo3::types::PyBytes::new(py, &bytes).call_method1("decode", ("utf-32-le", "surrogatepass"))
}

/// `str(obj)` as a list of chars.
fn str_chars(obj: &Bound<'_, PyAny>) -> PyResult<Vec<char>> {
    chars_of(&obj.str()?)
}

/// Split a string on all unquoted newlines.
#[pyfunction]
fn split_unquoted_newlines<'py>(stmt: &Bound<'py, PyAny>) -> PyResult<Vec<Bound<'py, PyAny>>> {
    core::split_unquoted_newlines(&str_chars(stmt)?)
        .iter()
        .map(|line| py_string(stmt.py(), line))
        .collect()
}

/// Helper that removes surrounding quotes from strings.
#[pyfunction]
fn remove_quotes(val: &Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    let py = val.py();
    if val.is_none() {
        return Ok(py.None());
    }
    if let Ok(s) = val.cast::<PyString>() {
        let text: String = chars_of(s)?.into_iter().collect();
        return match core::remove_quotes(&text) {
            Some(v) => Ok(py_string(py, v)?.unbind()),
            None => Err(PyIndexError::new_err("string index out of range")),
        };
    }
    let first = val.get_item(0)?;
    let quotes = ["\"", "'", "`"];
    let mut hit = false;
    for q in quotes {
        if first.eq(q)? {
            hit = true;
            break;
        }
    }
    if hit && first.eq(val.get_item(-1)?)? {
        let slice = pyo3::types::PySlice::new(py, 1, -1, 1);
        return Ok(val.get_item(slice)?.unbind());
    }
    Ok(val.clone().unbind())
}

/// Advance the iterator n-steps ahead. If n is none, consume entirely.
#[pyfunction]
pub fn consume(iterator: &Bound<'_, PyAny>, n: &Bound<'_, PyAny>) -> PyResult<()> {
    let limit: Option<usize> = if n.is_none() {
        None
    } else {
        match n.extract::<i64>() {
            Ok(v) if v >= 0 => Some(v as usize),
            Ok(v) if v < -1 => {
                return Err(PyValueError::new_err(
                    "Indices for islice() must be None or an integer: 0 <= x <= sys.maxsize.",
                ))
            }
            _ => return Err(PyValueError::new_err(ISLICE_MESSAGE)),
        }
    };
    let iter = iterator.try_iter()?;
    match limit {
        None => {
            for item in iter {
                item?;
            }
        }
        Some(k) => {
            for item in iter.take(k) {
                item?;
            }
        }
    }
    Ok(())
}

fn truthy(obj: &Bound<'_, PyAny>) -> PyResult<bool> {
    obj.is_truthy()
}

/// Helper function to simplify comparisons Instance, Match and TokenType.
#[pyfunction]
#[pyo3(signature = (token, i=None, m=None, t=None))]
pub(crate) fn imt(
    token: &Bound<'_, PyAny>,
    i: Option<&Bound<'_, PyAny>>,
    m: Option<&Bound<'_, PyAny>>,
    t: Option<&Bound<'_, PyAny>>,
) -> PyResult<bool> {
    let py = token.py();
    if token.is_none() {
        return Ok(false);
    }
    if let Some(i) = i {
        if truthy(i)? && token.is_instance(i)? {
            return Ok(true);
        }
    }
    if let Some(m) = m {
        if truthy(m)? {
            if m.is_instance_of::<PyList>() {
                for pattern in m.try_iter()? {
                    let args = pattern?.try_iter()?.collect::<PyResult<Vec<_>>>()?;
                    let args = PyTuple::new(py, args)?;
                    if token.call_method1("match", args)?.is_truthy()? {
                        return Ok(true);
                    }
                }
            } else {
                let args = PyTuple::new(py, m.try_iter()?.collect::<PyResult<Vec<_>>>()?)?;
                if token.call_method1("match", args)?.is_truthy()? {
                    return Ok(true);
                }
            }
        }
    }
    if let Some(t) = t {
        if truthy(t)? {
            if t.is_instance_of::<PyList>() {
                for ttype in t.try_iter()? {
                    if ttype?.contains(token.getattr("ttype")?)? {
                        return Ok(true);
                    }
                }
            } else if t.contains(token.getattr("ttype")?)? {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// Callable posing as a Python function (name and qualified name).
#[pyclass(name = "function", module = "sqlparse.utils")]
pub(crate) struct FnLike {
    inner: Py<PyAny>,
    name: &'static str,
    qualname: &'static str,
}

impl FnLike {
    pub(crate) fn new(inner: Py<PyAny>, name: &'static str, qualname: &'static str) -> Self {
        Self {
            inner,
            name,
            qualname,
        }
    }
}

#[pymethods]
impl FnLike {
    #[pyo3(signature = (*args, **kwargs))]
    fn __call__(
        &self,
        py: Python<'_>,
        args: &Bound<'_, PyTuple>,
        kwargs: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<Py<PyAny>> {
        Ok(self.inner.bind(py).call(args, kwargs)?.unbind())
    }

    #[getter]
    fn __name__(&self) -> &'static str {
        self.name
    }

    #[getter]
    fn __qualname__(&self) -> &'static str {
        self.qualname
    }

    fn __repr__(slf: &Bound<'_, Self>) -> String {
        let me = slf.borrow();
        format!("<function {} at {:#x}>", me.qualname, slf.as_ptr() as usize)
    }
}

/// Function decorator to help with recursion.
#[pyfunction]
#[pyo3(signature = (*cls))]
fn recurse<'py>(cls: Bound<'py, PyTuple>) -> PyResult<Bound<'py, FnLike>> {
    let py = cls.py();
    let cls = cls.unbind();
    let wrap = PyCFunction::new_closure(
        py,
        Some(c"wrap"),
        None,
        move |args: &Bound<'_, PyTuple>, _kw: Option<&Bound<'_, PyDict>>| -> PyResult<Py<PyAny>> {
            let py = args.py();
            if args.len() != 1 {
                return Err(pyo3::exceptions::PyTypeError::new_err(format!(
                    "wrap() takes 1 positional argument but {} were given",
                    args.len()
                )));
            }
            let f = args.get_item(0)?.unbind();
            let cls = cls.clone_ref(py);
            let slot: Arc<OnceLock<Py<PyAny>>> = Arc::new(OnceLock::new());
            let inner_slot = Arc::clone(&slot);
            let wrapped = PyCFunction::new_closure(
                py,
                Some(c"wrapped_f"),
                None,
                move |args: &Bound<'_, PyTuple>,
                      kw: Option<&Bound<'_, PyDict>>|
                      -> PyResult<Py<PyAny>> {
                    let py = args.py();
                    if args.len() != 1 || kw.is_some_and(|k| !k.is_empty()) {
                        return Err(pyo3::exceptions::PyTypeError::new_err(format!(
                            "wrapped_f() takes 1 positional argument but {} were given",
                            args.len()
                        )));
                    }
                    let tlist = args.get_item(0)?;
                    let _guard = DepthGuard::enter()?;
                    let me = inner_slot
                        .get()
                        .ok_or_else(|| PyRuntimeError::new_err("uninitialised"))?
                        .bind(py);
                    for sgroup in tlist.call_method0("get_sublists")?.try_iter()? {
                        let sgroup = sgroup?;
                        if !sgroup.is_instance(cls.bind(py))? {
                            me.call1((sgroup,)).map_err(|e| {
                                if e.is_instance_of::<PyRecursionError>(py) {
                                    PyRecursionError::new_err("maximum recursion depth exceeded")
                                } else {
                                    e
                                }
                            })?;
                        }
                    }
                    f.bind(py).call1((tlist,))?;
                    Ok(py.None())
                },
            )?;
            let wrapped = Bound::new(
                py,
                FnLike {
                    inner: wrapped.into_any().unbind(),
                    name: "wrapped_f",
                    qualname: "recurse.<locals>.wrap.<locals>.wrapped_f",
                },
            )?;
            let _ = slot.set(wrapped.clone().into_any().unbind());
            Ok(wrapped.into_any().unbind())
        },
    )?;
    Bound::new(
        py,
        FnLike {
            inner: wrap.into_any().unbind(),
            name: "wrap",
            qualname: "recurse.<locals>.wrap",
        },
    )
}

/// Stand-ins for contextlib's bases, so the MRO has the original's length.
#[pyclass(name = "ContextDecorator", module = "contextlib", subclass)]
struct CtxDecorator;

#[pyclass(name = "ABC", module = "abc", subclass, extends = CtxDecorator)]
struct CtxAbc;

#[pyclass(name = "AbstractContextManager", module = "contextlib", subclass, extends = CtxAbc)]
struct CtxAbstract;

#[pyclass(name = "_GeneratorContextManagerBase", module = "contextlib", subclass, extends = CtxAbstract)]
struct CtxBase;

/// Context manager changing one numeric attribute of a filter.
#[pyclass(name = "_GeneratorContextManager", module = "contextlib", extends = CtxBase)]
struct AttrContext {
    filter: Py<PyAny>,
    attr: &'static str,
    n: Py<PyAny>,
    entered: bool,
}

#[pymethods]
impl AttrContext {
    /// `copy.copy` shares the wrapped generator; the copy starts in the same state.
    fn __copy__(&self, py: Python<'_>) -> PyResult<Py<AttrContext>> {
        new_ctx(
            py,
            AttrContext {
                filter: self.filter.clone_ref(py),
                attr: self.attr,
                n: self.n.clone_ref(py),
                entered: self.entered,
            },
        )
    }

    /// Pickling and deep copies fail on the wrapped generator.
    fn __reduce__(&self) -> PyResult<()> {
        Err(pyo3::exceptions::PyTypeError::new_err(
            "cannot pickle 'generator' object",
        ))
    }

    fn __enter__(&mut self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        if self.entered {
            return Err(PyAttributeError::new_err(
                "'_GeneratorContextManager' object has no attribute 'args'",
            ));
        }
        let f = self.filter.bind(py);
        let new = f
            .getattr(self.attr)?
            .add(self.n.bind(py))
            .map_err(|e| augmented_error(py, e, "+=", "+"))?;
        f.setattr(self.attr, new)?;
        self.entered = true;
        Ok(py.None())
    }

    #[pyo3(signature = (typ=None, value=None, traceback=None))]
    fn __exit__(
        &mut self,
        py: Python<'_>,
        typ: Option<&Bound<'_, PyAny>>,
        value: Option<&Bound<'_, PyAny>>,
        traceback: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<bool> {
        let _ = (value, traceback);
        if typ.is_some_and(|t| !t.is_none()) {
            // The original has no `finally`: the change is not undone on errors.
            return Ok(false);
        }
        let f = self.filter.bind(py);
        let new = f
            .getattr(self.attr)?
            .sub(self.n.bind(py))
            .map_err(|e| augmented_error(py, e, "-=", "-"))?;
        f.setattr(self.attr, new)?;
        Ok(false)
    }
}

fn new_ctx(py: Python<'_>, ctx: AttrContext) -> PyResult<Py<AttrContext>> {
    let init = PyClassInitializer::from(CtxDecorator)
        .add_subclass(CtxAbc)
        .add_subclass(CtxAbstract)
        .add_subclass(CtxBase)
        .add_subclass(ctx);
    Py::new(py, init)
}

/// Context manager adding `n` to `filter_.offset`.
#[pyfunction]
#[pyo3(signature = (filter_, n=None))]
fn offset(py: Python<'_>, filter_: Py<PyAny>, n: Option<Py<PyAny>>) -> PyResult<Py<AttrContext>> {
    new_ctx(
        py,
        AttrContext {
            filter: filter_,
            attr: "offset",
            n: n.unwrap_or_else(|| {
                0_i32
                    .into_pyobject(py)
                    .map_or_else(|_| py.None(), |v| v.into_any().unbind())
            }),
            entered: false,
        },
    )
}

/// Context manager adding `n` to `filter_.indent`.
#[pyfunction]
#[pyo3(signature = (filter_, n=None))]
fn indent(py: Python<'_>, filter_: Py<PyAny>, n: Option<Py<PyAny>>) -> PyResult<Py<AttrContext>> {
    new_ctx(
        py,
        AttrContext {
            filter: filter_,
            attr: "indent",
            n: n.unwrap_or_else(|| {
                1_i32
                    .into_pyobject(py)
                    .map_or_else(|_| py.None(), |v| v.into_any().unbind())
            }),
            entered: false,
        },
    )
}

/// Fill the module `utils`.
pub fn populate(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.setattr("__name__", "sqlparse.utils")?;
    module.add_function(wrap_pyfunction!(split_unquoted_newlines, module)?)?;
    module.add_function(wrap_pyfunction!(remove_quotes, module)?)?;
    module.add_function(wrap_pyfunction!(recurse, module)?)?;
    module.add_function(wrap_pyfunction!(imt, module)?)?;
    module.add_function(wrap_pyfunction!(consume, module)?)?;
    module.add_function(wrap_pyfunction!(offset, module)?)?;
    module.add_function(wrap_pyfunction!(indent, module)?)?;
    Ok(())
}

/// Python tuple-unpacking `a, b, ... = obj` into exactly `n` items.
pub(crate) fn unpack<'py>(obj: &Bound<'py, PyAny>, n: usize) -> PyResult<Vec<Bound<'py, PyAny>>> {
    use pyo3::exceptions::PyTypeError;
    let iter = obj.try_iter().map_err(|_| {
        PyTypeError::new_err(format!(
            "cannot unpack non-iterable {} object",
            obj.get_type()
                .name()
                .map_or_else(|_| "?".to_string(), |n| n.to_string())
        ))
    })?;
    let mut items = Vec::with_capacity(n);
    for item in iter {
        if items.len() == n {
            return Err(PyValueError::new_err(format!(
                "too many values to unpack (expected {n})"
            )));
        }
        items.push(item?);
    }
    if items.len() < n {
        return Err(PyValueError::new_err(format!(
            "not enough values to unpack (expected {n}, got {})",
            items.len()
        )));
    }
    Ok(items)
}

/// Rewrite the message of a binary-operator `TypeError` to the augmented form.
fn augmented_error(py: Python<'_>, err: PyErr, aug: &str, plain: &str) -> PyErr {
    if err.is_instance_of::<pyo3::exceptions::PyTypeError>(py) {
        let msg = err.value(py).to_string();
        let from = format!("for {plain}:");
        if msg.contains(&from) {
            return pyo3::exceptions::PyTypeError::new_err(
                msg.replace(&from, &format!("for {aug}:")),
            );
        }
    }
    err
}

const MAX_DEPTH: usize = 940;

thread_local! {
    static DEPTH: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Tracks nesting of `wrapped_f` calls to stand in for Python's recursion limit.
struct DepthGuard;

impl DepthGuard {
    fn enter() -> PyResult<Self> {
        let depth = DEPTH.with(|d| {
            d.set(d.get() + 1);
            d.get()
        });
        let guard = Self;
        if depth > MAX_DEPTH {
            return Err(PyRecursionError::new_err(
                "maximum recursion depth exceeded",
            ));
        }
        Ok(guard)
    }
}

impl Drop for DepthGuard {
    fn drop(&mut self) {
        DEPTH.with(|d| d.set(d.get().saturating_sub(1)));
    }
}

/// `__reduce__` result for an instance whose state lives in its `__dict__`:
/// `(cls.__new__, (cls,), state)`, like the default `object.__reduce_ex__(2)`.
pub(crate) fn reduce_with_dict<'py>(obj: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyTuple>> {
    let py = obj.py();
    let cls = obj.get_type();
    let state = obj.getattr("__dict__")?;
    let state = if state.is_truthy()? {
        state.call_method0("copy")?
    } else {
        py.None().into_bound(py)
    };
    PyTuple::new(
        py,
        [
            cls.getattr("__new__")?,
            PyTuple::new(py, [cls.into_any()])?.into_any(),
            state,
        ],
    )
}

/// Install `cls.<name>` as a `property` whose getter is `get` (called with the instance),
/// like a Python `@property`, so the getter also works unbound on any object.
pub(crate) fn set_property<F>(cls: &Bound<'_, PyAny>, name: &str, get: F) -> PyResult<()>
where
    F: for<'py> Fn(&Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> + Send + Sync + 'static,
{
    let py = cls.py();
    let fget = PyCFunction::new_closure(
        py,
        Some(c"fget"),
        None,
        move |args: &Bound<'_, PyTuple>, _kw: Option<&Bound<'_, PyDict>>| -> PyResult<Py<PyAny>> {
            if args.len() != 1 {
                return Err(pyo3::exceptions::PyTypeError::new_err(format!(
                    "fget() takes 1 positional argument but {} were given",
                    args.len()
                )));
            }
            get(&args.get_item(0)?).map(Bound::unbind)
        },
    )?;
    let prop = py.import("builtins")?.getattr("property")?.call1((fget,))?;
    cls.setattr(name, prop)
}

/// `len(obj)` with CPython's message built from the bare type name (PyO3 classes have
/// dotted `tp_name`s).
pub(crate) fn py_len(obj: &Bound<'_, PyAny>) -> PyResult<usize> {
    obj.len().map_err(|e| {
        let py = obj.py();
        if e.is_instance_of::<pyo3::exceptions::PyTypeError>(py) {
            if let Ok(name) = obj.get_type().name() {
                return pyo3::exceptions::PyTypeError::new_err(format!(
                    "object of type '{name}' has no len()"
                ));
            }
        }
        e
    })
}

/// The `tokens` list for code that indexes or mutates it; an iterator fails like
/// `'generator' object is not subscriptable`.
pub(crate) fn tokens_as_list<'py>(tokens: Bound<'py, PyAny>) -> PyResult<Bound<'py, PyList>> {
    tokens.cast_into::<PyList>().map_err(|e| {
        let obj = e.into_inner();
        let name = obj
            .get_type()
            .name()
            .map_or_else(|_| String::from("object"), |n| n.to_string());
        pyo3::exceptions::PyTypeError::new_err(format!("'{name}' object is not subscriptable"))
    })
}

/// CPython's real `generator` type, found among `object.__subclasses__()`
/// (the non-heap type named `generator`), so `isinstance(x, types.GeneratorType)`
/// holds for the port's lazy iterators.
pub(crate) fn generator_type<'py>(py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
    let object = py.import("builtins")?.getattr("object")?;
    let subs = object.call_method0("__subclasses__")?;
    for sub in subs.try_iter()? {
        let sub = sub?;
        let name: String = sub.getattr("__name__")?.extract()?;
        let flags: u64 = sub.getattr("__flags__")?.extract()?;
        if name == "generator" && flags & (1 << 9) == 0 {
            return Ok(sub);
        }
    }
    Err(pyo3::exceptions::PyRuntimeError::new_err(
        "generator type not found",
    ))
}
