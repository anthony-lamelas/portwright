//! Python bindings for the `tz_core` task: `tzutc`, `tzoffset`, `tzlocal`, `tzrange`, the
//! shared `_tzinfo` / `tzrangebase` machinery and the module-level datetime helpers.
//!
//! The classes are built at import time with `type(name, bases, namespace)` whose methods are
//! Rust closures behaving like plain Python functions (they accept any `self` and report
//! CPython's argument errors). That keeps `__name__`, `__mro__`, metaclasses, `__dict__`
//! state, hashing, pickling and copying identical to the original, so callers can subclass,
//! override attributes and call the methods unbound.

use dateutil_port_core::error::DateutilError;
use dateutil_port_core::tz_core::{bind_args, tzoffset_repr, LocalZone, Source};
use pyo3::exceptions::{
    PyAttributeError, PyException, PyNotImplementedError, PyTypeError, PyValueError,
};
use pyo3::prelude::*;
use pyo3::pyclass::CompareOp;
use pyo3::sync::PyOnceLock;
use pyo3::types::{PyAnyMethods, PyWeakrefMethods};
use pyo3::types::{
    PyBool, PyCFunction, PyDateTime, PyDelta, PyDict, PyInt, PyString, PyTuple, PyType, PyTzInfo,
    PyWeakrefReference,
};

pub(crate) type Obj<'py> = Bound<'py, PyAny>;
/// Bound parameters of a call, in signature order; `None` where a default applies.
pub(crate) type Vals<'a, 'py> = &'a [Option<Obj<'py>>];
/// The body of a Python-level function.
pub(crate) type Body = for<'py> fn(Python<'py>, Vals<'_, 'py>) -> PyResult<Obj<'py>>;

fn map_err(e: DateutilError) -> PyErr {
    PyTypeError::new_err(e.to_string())
}

// ---------------------------------------------------------------------------
// Helpers over Python objects
// ---------------------------------------------------------------------------

pub(crate) fn timedelta<'py>(py: Python<'py>, kw: &[(&str, Obj<'py>)]) -> PyResult<Obj<'py>> {
    let d = PyDict::new(py);
    for (k, v) in kw {
        d.set_item(*k, v)?;
    }
    py.import("datetime")?
        .getattr("timedelta")?
        .call((), Some(&d))
}

pub(crate) fn zero<'py>(py: Python<'py>) -> PyResult<Obj<'py>> {
    Ok(PyDelta::new(py, 0, 0, 0, false)?.into_any())
}

fn epoch<'py>(py: Python<'py>) -> PyResult<Obj<'py>> {
    py.import("datetime")?
        .getattr("datetime")?
        .call1((1970, 1, 1, 0, 0))
}

pub(crate) fn replace_kw<'py>(
    dt: &Obj<'py>,
    key: &str,
    val: impl IntoPyObject<'py>,
) -> PyResult<Obj<'py>> {
    let d = PyDict::new(dt.py());
    d.set_item(key, val)?;
    dt.call_method("replace", (), Some(&d))
}

pub(crate) fn enfold<'py>(dt: &Obj<'py>, fold: i64) -> PyResult<Obj<'py>> {
    replace_kw(dt, "fold", fold)
}

fn py_int<'py>(py: Python<'py>, o: &Obj<'py>) -> PyResult<Obj<'py>> {
    py.get_type::<PyInt>().call1((o,))
}

pub(crate) fn bool_obj<'py>(py: Python<'py>, b: bool) -> Obj<'py> {
    PyBool::new(py, b).to_owned().into_any()
}

pub(crate) fn type_name(o: &Obj<'_>) -> String {
    o.get_type()
        .name()
        .map(|n| n.to_string())
        .unwrap_or_default()
}

pub(crate) fn class_name(o: &Obj<'_>) -> PyResult<String> {
    o.getattr("__class__")?.getattr("__name__")?.extract()
}

/// `a, b = obj` with CPython's error messages.
fn unpack2<'py>(obj: &Obj<'py>) -> PyResult<(Obj<'py>, Obj<'py>)> {
    let it = obj.try_iter().map_err(|_| {
        PyTypeError::new_err(format!(
            "cannot unpack non-iterable {} object",
            type_name(obj)
        ))
    })?;
    let mut items = Vec::new();
    for item in it {
        items.push(item?);
        if items.len() > 2 {
            return Err(PyValueError::new_err(
                "too many values to unpack (expected 2)",
            ));
        }
    }
    if items.len() < 2 {
        return Err(PyValueError::new_err(format!(
            "not enough values to unpack (expected 2, got {})",
            items.len()
        )));
    }
    let b = items.pop();
    let a = items.pop();
    match (a, b) {
        (Some(a), Some(b)) => Ok((a, b)),
        _ => Err(PyValueError::new_err("unpack failed")),
    }
}

/// `a <op1> b <op2> c`, with Python's short-circuit chained-comparison semantics.
fn chain<'py>(
    a: &Obj<'py>,
    op1: CompareOp,
    b: &Obj<'py>,
    op2: CompareOp,
    c: &Obj<'py>,
) -> PyResult<Obj<'py>> {
    let r = a.rich_compare(b, op1)?;
    if !r.is_truthy()? {
        return Ok(r);
    }
    b.rich_compare(c, op2)
}

/// `x and y and ...` over lazily evaluated operands.
fn and_all<'py>(parts: Vec<Box<dyn FnOnce() -> PyResult<Obj<'py>> + '_>>) -> PyResult<Obj<'py>> {
    let mut last: Option<Obj<'py>> = None;
    for p in parts {
        let v = p()?;
        if !v.is_truthy()? {
            return Ok(v);
        }
        last = Some(v);
    }
    last.ok_or_else(|| PyValueError::new_err("empty chain"))
}

fn validate_fromutc(slf: &Obj<'_>, dt: &Obj<'_>) -> PyResult<()> {
    if !dt.is_instance_of::<PyDateTime>() {
        return Err(PyTypeError::new_err(
            "fromutc() requires a datetime argument",
        ));
    }
    if !dt.getattr("tzinfo")?.is(slf) {
        return Err(PyValueError::new_err("dt.tzinfo is not self"));
    }
    Ok(())
}

fn caught_attr_or_type(py: Python<'_>, e: &PyErr) -> bool {
    e.is_instance_of::<PyTypeError>(py) || e.is_instance_of::<PyAttributeError>(py)
}

/// `try: x = x.total_seconds() except (TypeError, AttributeError): pass`
fn total_seconds_or_same<'py>(x: &Obj<'py>) -> PyResult<Obj<'py>> {
    match x.call_method0("total_seconds") {
        Ok(v) => Ok(v),
        Err(e) if caught_attr_or_type(x.py(), &e) => Ok(x.clone()),
        Err(e) => Err(e),
    }
}

fn kw_names(kwargs: Option<&Bound<'_, PyDict>>) -> PyResult<Vec<String>> {
    match kwargs {
        None => Ok(Vec::new()),
        Some(k) => k.keys().iter().map(|n| n.extract::<String>()).collect(),
    }
}

/// Bind `(*args, **kwargs)` to `params` like CPython would for the Python function `fname`.
pub(crate) fn bind<'py>(
    fname: &str,
    params: &[&str],
    required: usize,
    args: &Bound<'py, PyTuple>,
    kwargs: Option<&Bound<'py, PyDict>>,
) -> PyResult<Vec<Option<Obj<'py>>>> {
    let names = kw_names(kwargs)?;
    let plan = bind_args(fname, params, required, args.len(), &names).map_err(map_err)?;
    let mut out = Vec::with_capacity(plan.len());
    for s in plan {
        out.push(match s {
            None => None,
            Some(Source::Pos(i)) => Some(args.get_item(i)?),
            Some(Source::Kw(k)) => {
                let name = names
                    .get(k)
                    .ok_or_else(|| PyValueError::new_err("bad keyword"))?;
                let v = kwargs
                    .and_then(|d| d.get_item(name).transpose())
                    .transpose()?
                    .ok_or_else(|| PyValueError::new_err("bad keyword"))?;
                Some(v)
            }
        });
    }
    Ok(out)
}

/// Required parameter `i`.
pub(crate) fn v<'a, 'py>(vals: Vals<'a, 'py>, i: usize) -> PyResult<&'a Obj<'py>> {
    vals.get(i)
        .and_then(|o| o.as_ref())
        .ok_or_else(|| PyTypeError::new_err("missing argument"))
}

/// Optional parameter `i`.
pub(crate) fn opt<'a, 'py>(vals: Vals<'a, 'py>, i: usize) -> Option<&'a Obj<'py>> {
    vals.get(i).and_then(|o| o.as_ref())
}

pub(crate) fn none<'py>(py: Python<'py>) -> Obj<'py> {
    py.None().into_bound(py)
}

pub(crate) fn not_implemented<'py>(py: Python<'py>) -> Obj<'py> {
    py.NotImplemented().into_bound(py)
}

pub(crate) fn string<'py>(py: Python<'py>, s: &str) -> Obj<'py> {
    PyString::new(py, s).into_any()
}

/// A Python-level function object that binds `self` like `types.FunctionType` does.
#[pyclass(frozen, name = "function")]
pub(crate) struct MethodDescr {
    func: Py<PyAny>,
}

#[pymethods]
impl MethodDescr {
    /// Called unbound, as a plain function is. Python 3.13's classmethod no longer
    /// calls the wrapped object's `__get__`; it calls the object with the class first.
    #[pyo3(signature = (*args, **kwargs))]
    fn __call__(
        &self,
        py: Python<'_>,
        args: &Bound<'_, PyTuple>,
        kwargs: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<Py<PyAny>> {
        Ok(self.func.bind(py).call(args, kwargs)?.unbind())
    }

    fn __get__<'py>(
        &self,
        py: Python<'py>,
        obj: Option<Obj<'py>>,
        _owner: Option<Obj<'py>>,
    ) -> PyResult<Obj<'py>> {
        let func = self.func.clone_ref(py);
        match obj {
            Some(o) if !o.is_none() => {
                let o = o.unbind();
                let bound = PyCFunction::new_closure(
                    py,
                    None,
                    None,
                    move |args: &Bound<'_, PyTuple>,
                          kwargs: Option<&Bound<'_, PyDict>>|
                          -> PyResult<Py<PyAny>> {
                        let py = args.py();
                        let mut all = vec![o.clone_ref(py).into_bound(py)];
                        all.extend(args.iter());
                        Ok(func.bind(py).call(PyTuple::new(py, all)?, kwargs)?.unbind())
                    },
                )?;
                Ok(bound.into_any())
            }
            _ => Ok(func.into_bound(py)),
        }
    }
}

/// Wrap an existing callable so it binds `self` like a Python function.
pub(crate) fn method_from<'py>(py: Python<'py>, func: Obj<'py>) -> PyResult<Obj<'py>> {
    Ok(Bound::new(
        py,
        MethodDescr {
            func: func.unbind(),
        },
    )?
    .into_any())
}

/// Build a Python-level method `qual(*params)` whose first `required` parameters have no default.
pub(crate) fn method<'py>(
    py: Python<'py>,
    qual: &'static str,
    params: &'static [&'static str],
    required: usize,
    body: Body,
) -> PyResult<Obj<'py>> {
    let func = PyCFunction::new_closure(
        py,
        None,
        None,
        move |args: &Bound<'_, PyTuple>,
              kwargs: Option<&Bound<'_, PyDict>>|
              -> PyResult<Py<PyAny>> {
            let vals = bind(qual, params, required, args, kwargs)?;
            Ok(body(args.py(), &vals)?.unbind())
        },
    )?;
    Ok(Bound::new(
        py,
        MethodDescr {
            func: func.into_any().unbind(),
        },
    )?
    .into_any())
}

/// `property(fget)` where `fget(self)` is `body`.
pub(crate) fn property<'py>(py: Python<'py>, qual: &'static str, body: Body) -> PyResult<Obj<'py>> {
    let fget = PyCFunction::new_closure(
        py,
        None,
        None,
        move |args: &Bound<'_, PyTuple>,
              kwargs: Option<&Bound<'_, PyDict>>|
              -> PyResult<Py<PyAny>> {
            let vals = bind(qual, &["self"], 1, args, kwargs)?;
            Ok(body(args.py(), &vals)?.unbind())
        },
    )?;
    py.import("builtins")?.getattr("property")?.call1((fget,))
}

pub(crate) struct Ns<'py> {
    pub(crate) dict: Bound<'py, PyDict>,
    pub(crate) py: Python<'py>,
}

impl<'py> Ns<'py> {
    pub(crate) fn new(py: Python<'py>, module: &str, doc: &str) -> PyResult<Self> {
        let dict = PyDict::new(py);
        dict.set_item("__module__", module)?;
        dict.set_item("__doc__", doc)?;
        Ok(Ns { dict, py })
    }

    pub(crate) fn method(
        &self,
        name: &str,
        qual: &'static str,
        params: &'static [&'static str],
        required: usize,
        body: Body,
    ) -> PyResult<()> {
        self.dict
            .set_item(name, method(self.py, qual, params, required, body)?)
    }

    pub(crate) fn property(&self, name: &str, qual: &'static str, body: Body) -> PyResult<()> {
        self.dict.set_item(name, property(self.py, qual, body)?)
    }

    pub(crate) fn set(&self, name: &str, value: impl IntoPyObject<'py>) -> PyResult<()> {
        self.dict.set_item(name, value)
    }

    pub(crate) fn build(
        self,
        name: &str,
        bases: &[Obj<'py>],
        meta: Option<&Obj<'py>>,
    ) -> PyResult<Obj<'py>> {
        let py = self.py;
        let bases = PyTuple::new(py, bases)?;
        match meta {
            Some(m) => m.call1((name, bases, self.dict)),
            None => py.get_type::<PyType>().call1((name, bases, self.dict)),
        }
    }
}

/// The classes of this module, created once at import.
pub struct TzClasses {
    /// `dateutil.tz._common._tzinfo`.
    pub tzinfo_base: Py<PyAny>,
    /// `dateutil.tz._common.tzrangebase`.
    pub tzrangebase: Py<PyAny>,
    /// `dateutil.tz.tz.tzutc`.
    pub tzutc: Py<PyAny>,
    /// `dateutil.tz.tz.tzoffset`.
    pub tzoffset: Py<PyAny>,
    /// `dateutil.tz.tz.tzlocal`.
    pub tzlocal: Py<PyAny>,
    /// `dateutil.tz.tz.tzrange`.
    pub tzrange: Py<PyAny>,
}

static CLASSES: PyOnceLock<TzClasses> = PyOnceLock::new();

/// The classes built by [`populate`].
pub fn tz_classes(py: Python<'_>) -> PyResult<&TzClasses> {
    CLASSES
        .get(py)
        .ok_or_else(|| PyTypeError::new_err("dateutil.tz is not initialised"))
}

pub(crate) fn is_instance_of_cls(obj: &Obj<'_>, cls: &Py<PyAny>) -> PyResult<bool> {
    obj.is_instance(cls.bind(obj.py()))
}

fn utc_instance<'py>(py: Python<'py>) -> PyResult<Obj<'py>> {
    tz_classes(py)?.tzutc.bind(py).call0()
}

/// `hash(obj)`-less helper: `object.__reduce__`.
fn object_reduce_fn<'py>(py: Python<'py>) -> PyResult<Obj<'py>> {
    py.import("builtins")?
        .getattr("object")?
        .getattr("__reduce__")
}

// ---------------------------------------------------------------------------
// _tzinfo
// ---------------------------------------------------------------------------

fn tzinfo_is_ambiguous<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    let dt = replace_kw(v(a, 1)?, "tzinfo", slf)?;
    let wall_0 = enfold(&dt, 0)?;
    let wall_1 = enfold(&dt, 1)?;
    let same_offset = wall_0
        .call_method0("utcoffset")?
        .rich_compare(wall_1.call_method0("utcoffset")?, CompareOp::Eq)?
        .is_truthy()?;
    let nothing = none(py);
    let same_dt = replace_kw(&wall_0, "tzinfo", &nothing)?
        .rich_compare(replace_kw(&wall_1, "tzinfo", &nothing)?, CompareOp::Eq)?
        .is_truthy()?;
    Ok(bool_obj(py, same_dt && !same_offset))
}

fn tzinfo_fold_status<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    let (dt_utc, dt_wall) = (v(a, 1)?, v(a, 2)?);
    if slf.call_method1("is_ambiguous", (dt_wall,))?.is_truthy()? {
        let delta_wall = dt_wall.sub(dt_utc)?;
        let rhs = dt_utc
            .call_method0("utcoffset")?
            .sub(dt_utc.call_method0("dst")?)?;
        let eq = delta_wall.rich_compare(rhs, CompareOp::Eq)?;
        py_int(py, &eq)
    } else {
        Ok(0_i64.into_pyobject(py)?.into_any())
    }
}

fn tzinfo_fromutc_inner<'py>(_py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let dt = v(a, 1)?;
    let dtoff = dt.call_method0("utcoffset")?;
    if dtoff.is_none() {
        return Err(PyValueError::new_err(
            "fromutc() requires a non-None utcoffset() result",
        ));
    }
    let dtdst = dt.call_method0("dst")?;
    if dtdst.is_none() {
        return Err(PyValueError::new_err(
            "fromutc() requires a non-None dst() result",
        ));
    }
    let delta = dtoff.sub(&dtdst)?;
    let dt = dt.add(delta)?;
    let dtdst = enfold(&dt, 1)?.call_method0("dst")?;
    if dtdst.is_none() {
        return Err(PyValueError::new_err(
            "fromutc(): dt.dst gave inconsistent results; cannot convert",
        ));
    }
    dt.add(dtdst)
}

fn tzinfo_fromutc<'py>(_py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let (slf, dt) = (v(a, 0)?, v(a, 1)?);
    validate_fromutc(slf, dt)?;
    let dt_wall = slf.call_method1("_fromutc", (dt,))?;
    let fold = slf.call_method1("_fold_status", (dt, &dt_wall))?;
    replace_kw(&dt_wall, "fold", fold)
}

// ---------------------------------------------------------------------------
// tzrangebase
// ---------------------------------------------------------------------------

fn rangebase_init<'py>(_py: Python<'py>, _a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    Err(PyNotImplementedError::new_err(
        "tzrangebase is an abstract base class",
    ))
}

fn rangebase_utcoffset<'py>(_py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    let isdst = slf.call_method1("_isdst", (v(a, 1)?,))?;
    if isdst.is_none() {
        Ok(isdst)
    } else if isdst.is_truthy()? {
        slf.getattr("_dst_offset")
    } else {
        slf.getattr("_std_offset")
    }
}

fn rangebase_dst<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    let isdst = slf.call_method1("_isdst", (v(a, 1)?,))?;
    if isdst.is_none() {
        Ok(isdst)
    } else if isdst.is_truthy()? {
        slf.getattr("_dst_base_offset")
    } else {
        zero(py)
    }
}

fn rangebase_tzname<'py>(_py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    if slf.call_method1("_isdst", (v(a, 1)?,))?.is_truthy()? {
        slf.getattr("_dst_abbr")
    } else {
        slf.getattr("_std_abbr")
    }
}

fn rangebase_fromutc<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let (slf, dt) = (v(a, 0)?, v(a, 1)?);
    if !dt.is_instance_of::<PyDateTime>() {
        return Err(PyTypeError::new_err(
            "fromutc() requires a datetime argument",
        ));
    }
    if !dt.getattr("tzinfo")?.is(slf) {
        return Err(PyValueError::new_err("dt.tzinfo is not self"));
    }
    let transitions = slf.call_method1("transitions", (dt.getattr("year")?,))?;
    if transitions.is_none() {
        return dt.add(slf.call_method1("utcoffset", (dt,))?);
    }
    let (dston, dstoff) = unpack2(&transitions)?;
    let std = slf.getattr("_std_offset")?;
    let dston = dston.sub(&std)?;
    let dstoff = dstoff.sub(&std)?;
    let utc_transitions = PyTuple::new(py, [&dston, &dstoff])?;
    let dt_utc = replace_kw(dt, "tzinfo", none(py))?;
    let isdst = slf.call_method1("_naive_isdst", (&dt_utc, utc_transitions))?;
    let isdst_t = isdst.is_truthy()?;
    let dt_wall = if isdst_t {
        dt.add(slf.getattr("_dst_offset")?)?
    } else {
        dt.add(slf.getattr("_std_offset")?)?
    };
    let fold = if isdst_t {
        0_i64.into_pyobject(py)?.into_any()
    } else {
        py_int(py, &slf.call_method1("is_ambiguous", (&dt_wall,))?)?
    };
    replace_kw(&dt_wall, "fold", fold)
}

fn rangebase_is_ambiguous<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let (slf, dt) = (v(a, 0)?, v(a, 1)?);
    if !slf.getattr("hasdst")?.is_truthy()? {
        return Ok(bool_obj(py, false));
    }
    let tr = slf.call_method1("transitions", (dt.getattr("year")?,))?;
    let (_start, end) = unpack2(&tr)?;
    let dt = replace_kw(dt, "tzinfo", none(py))?;
    let upper = end.add(slf.getattr("_dst_base_offset")?)?;
    chain(&end, CompareOp::Le, &dt, CompareOp::Lt, &upper)
}

fn rangebase_isdst<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let (slf, dt) = (v(a, 0)?, v(a, 1)?);
    if !slf.getattr("hasdst")?.is_truthy()? {
        return Ok(bool_obj(py, false));
    } else if dt.is_none() {
        return Ok(none(py));
    }
    let transitions = slf.call_method1("transitions", (dt.getattr("year")?,))?;
    if transitions.is_none() {
        return Ok(bool_obj(py, false));
    }
    let dt = replace_kw(dt, "tzinfo", none(py))?;
    let isdst = slf.call_method1("_naive_isdst", (&dt, &transitions))?;
    if !isdst.is_truthy()? && slf.call_method1("is_ambiguous", (&dt,))?.is_truthy()? {
        Ok(bool_obj(py, !dt.getattr("fold")?.is_truthy()?))
    } else {
        Ok(isdst)
    }
}

fn rangebase_naive_isdst<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let (dt, transitions) = (v(a, 1)?, v(a, 2)?);
    let (dston, dstoff) = unpack2(transitions)?;
    let dt = replace_kw(dt, "tzinfo", none(py))?;
    if dston.rich_compare(&dstoff, CompareOp::Lt)?.is_truthy()? {
        chain(&dston, CompareOp::Le, &dt, CompareOp::Lt, &dstoff)
    } else {
        let r = chain(&dstoff, CompareOp::Le, &dt, CompareOp::Lt, &dston)?;
        Ok(bool_obj(py, !r.is_truthy()?))
    }
}

fn rangebase_dst_base_offset<'py>(_py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    slf.getattr("_dst_offset")?.sub(slf.getattr("_std_offset")?)
}

fn repr_ellipsis<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    Ok(string(py, &format!("{}(...)", class_name(v(a, 0)?)?)))
}

fn repr_empty_call<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    Ok(string(py, &format!("{}()", class_name(v(a, 0)?)?)))
}

// ---------------------------------------------------------------------------
// Factories (metaclasses)
// ---------------------------------------------------------------------------

pub(crate) fn type_call<'py>(
    cls: &Obj<'py>,
    args: &Bound<'py, PyTuple>,
    kwargs: Option<&Bound<'py, PyDict>>,
) -> PyResult<Obj<'py>> {
    let py = cls.py();
    let mut all = vec![cls.clone()];
    all.extend(args.iter());
    py.get_type::<PyType>()
        .getattr("__call__")?
        .call(PyTuple::new(py, all)?, kwargs)
}

pub(crate) type StarFn =
    for<'a> fn(&Obj<'a>, &Bound<'a, PyTuple>, Option<&Bound<'a, PyDict>>) -> PyResult<Obj<'a>>;

/// Build a metaclass method taking `(cls, *args, **kwargs)`.
pub(crate) fn star_method<'py>(py: Python<'py>, f: StarFn) -> PyResult<Obj<'py>> {
    let func = PyCFunction::new_closure(
        py,
        None,
        None,
        move |args: &Bound<'_, PyTuple>,
              kwargs: Option<&Bound<'_, PyDict>>|
              -> PyResult<Py<PyAny>> {
            let py = args.py();
            if args.is_empty() {
                return Err(PyTypeError::new_err("descriptor requires a 'cls' argument"));
            }
            let cls = args.get_item(0)?;
            let rest = args.get_slice(1, args.len());
            let _ = py;
            Ok(f(&cls, &rest, kwargs)?.unbind())
        },
    )?;
    Ok(Bound::new(
        py,
        MethodDescr {
            func: func.into_any().unbind(),
        },
    )?
    .into_any())
}

fn singleton_init<'py>(
    cls: &Obj<'py>,
    args: &Bound<'py, PyTuple>,
    kwargs: Option<&Bound<'py, PyDict>>,
) -> PyResult<Obj<'py>> {
    let py = cls.py();
    cls.setattr("_TzSingleton__instance", none(py))?;
    let mut all = vec![cls.clone()];
    all.extend(args.iter());
    py.get_type::<PyType>()
        .getattr("__init__")?
        .call(PyTuple::new(py, all)?, kwargs)
}

fn singleton_call<'py>(a: Python<'py>, vals: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let cls = v(vals, 0)?;
    let current = cls.getattr("_TzSingleton__instance")?;
    if current.is_none() {
        let fresh = type_call(cls, &PyTuple::empty(a), None)?;
        cls.setattr("_TzSingleton__instance", &fresh)?;
        return Ok(fresh);
    }
    Ok(current)
}

fn factory_instance<'py>(
    cls: &Obj<'py>,
    args: &Bound<'py, PyTuple>,
    kwargs: Option<&Bound<'py, PyDict>>,
) -> PyResult<Obj<'py>> {
    type_call(cls, args, kwargs)
}

fn offset_factory_init<'py>(
    cls: &Obj<'py>,
    _args: &Bound<'py, PyTuple>,
    _kwargs: Option<&Bound<'py, PyDict>>,
) -> PyResult<Obj<'py>> {
    let py = cls.py();
    cls.setattr("_TzOffsetFactory__instances", PyDict::new(py))?;
    cls.setattr("_TzOffsetFactory__strong_cache", PyDict::new(py))?;
    cls.setattr("_TzOffsetFactory__strong_cache_size", 8)?;
    Ok(none(py))
}

const STRONG_CACHE_SIZE: usize = 8;

fn offset_factory_call<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let (cls, name, offset) = (v(a, 0)?, v(a, 1)?, v(a, 2)?);
    let key = if offset.is_instance_of::<PyDelta>() {
        PyTuple::new(py, [name.clone(), offset.call_method0("total_seconds")?])?
    } else {
        PyTuple::new(py, [name.clone(), offset.clone()])?
    };
    let weak = cls
        .getattr("_TzOffsetFactory__instances")?
        .cast_into::<PyDict>()?;
    let strong = cls
        .getattr("_TzOffsetFactory__strong_cache")?
        .cast_into::<PyDict>()?;
    let size: usize = cls
        .getattr("_TzOffsetFactory__strong_cache_size")?
        .extract()
        .unwrap_or(STRONG_CACHE_SIZE);
    let mut instance: Option<Obj<'py>> = None;
    if let Some(r) = weak.get_item(&key)? {
        instance = r.cast_into::<PyWeakrefReference>()?.upgrade();
    }
    let instance = match instance {
        Some(i) => i,
        None => {
            let inst = cls.call_method1("instance", (name, offset))?;
            if weak.len() > 64 {
                prune_dead(&weak)?;
            }
            weak.set_item(&key, PyWeakrefReference::new(&inst)?)?;
            inst
        }
    };
    // Move `key` to the end of the strong LRU cache, keeping an existing value.
    let existing = strong.get_item(&key)?;
    if existing.is_some() {
        strong.del_item(&key)?;
    }
    strong.set_item(&key, existing.unwrap_or_else(|| instance.clone()))?;
    if strong.len() > size {
        if let Some(first) = strong.keys().iter().next() {
            strong.del_item(first)?;
        }
    }
    Ok(instance)
}

fn prune_dead(weak: &Bound<'_, PyDict>) -> PyResult<()> {
    let mut dead = Vec::new();
    for (k, val) in weak.iter() {
        let r = val.cast_into::<PyWeakrefReference>()?;
        if r.upgrade().is_none() {
            dead.push(k);
        }
    }
    for k in dead {
        weak.del_item(k)?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// tzutc
// ---------------------------------------------------------------------------

fn utc_utcoffset<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let _ = a;
    zero(py)
}

fn utc_tzname<'py>(py: Python<'py>, _a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    Ok(string(py, "UTC"))
}

fn always_false<'py>(py: Python<'py>, _a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    Ok(bool_obj(py, false))
}

fn utc_fromutc<'py>(_py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let (slf, dt) = (v(a, 0)?, v(a, 1)?);
    validate_fromutc(slf, dt)?;
    Ok(dt.clone())
}

fn utc_eq<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let other = v(a, 1)?;
    let c = tz_classes(py)?;
    if is_instance_of_cls(other, &c.tzutc)? {
        Ok(bool_obj(py, true))
    } else if is_instance_of_cls(other, &c.tzoffset)? {
        other
            .getattr("_offset")?
            .rich_compare(zero(py)?, CompareOp::Eq)
    } else {
        Ok(not_implemented(py))
    }
}

fn utc_reduce<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    Ok(PyTuple::new(
        py,
        [slf.getattr("__class__")?, PyTuple::empty(py).into_any()],
    )?
    .into_any())
}

// ---------------------------------------------------------------------------
// tzoffset
// ---------------------------------------------------------------------------

fn offset_init<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let (slf, name, offset) = (v(a, 0)?, v(a, 1)?, v(a, 2)?);
    slf.setattr("_name", name)?;
    let offset = total_seconds_or_same(offset)?;
    slf.setattr("_offset", timedelta(py, &[("seconds", offset)])?)?;
    Ok(none(py))
}

fn offset_utcoffset<'py>(_py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    v(a, 0)?.getattr("_offset")
}

fn offset_dst<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let _ = a;
    zero(py)
}

fn offset_tzname<'py>(_py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    v(a, 0)?.getattr("_name")
}

fn offset_fromutc<'py>(_py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let (slf, dt) = (v(a, 0)?, v(a, 1)?);
    validate_fromutc(slf, dt)?;
    dt.add(slf.getattr("_offset")?)
}

fn offset_eq<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let (slf, other) = (v(a, 0)?, v(a, 1)?);
    if !is_instance_of_cls(other, &tz_classes(py)?.tzoffset)? {
        return Ok(not_implemented(py));
    }
    slf.getattr("_offset")?
        .rich_compare(other.getattr("_offset")?, CompareOp::Eq)
}

fn offset_repr<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    let cls = class_name(slf)?;
    let name_repr: String = slf.getattr("_name")?.repr()?.extract()?;
    let secs = slf.getattr("_offset")?.call_method0("total_seconds")?;
    let secs: i64 = py_int(py, &secs)?.extract()?;
    Ok(string(py, &tzoffset_repr(&cls, &name_repr, secs)))
}

fn offset_reduce<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    let args = PyTuple::new(py, [slf.getattr("_name")?, slf.getattr("_offset")?])?;
    Ok(PyTuple::new(py, [slf.getattr("__class__")?, args.into_any()])?.into_any())
}

// ---------------------------------------------------------------------------
// tzlocal
// ---------------------------------------------------------------------------

fn datetime_to_timestamp<'py>(py: Python<'py>, dt: &Obj<'py>) -> PyResult<Obj<'py>> {
    replace_kw(dt, "tzinfo", none(py))?
        .sub(epoch(py)?)?
        .call_method0("total_seconds")
}

fn local_init<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    let zone = LocalZone::host();
    let secs = |n: i64| -> PyResult<Obj<'py>> { Ok(n.into_pyobject(py)?.into_any()) };
    let std = timedelta(py, &[("seconds", secs(-zone.timezone)?)])?;
    slf.setattr("_std_offset", &std)?;
    let dst = if zone.daylight {
        timedelta(py, &[("seconds", secs(-zone.altzone)?)])?
    } else {
        std.clone()
    };
    slf.setattr("_dst_offset", &dst)?;
    let saved = dst.sub(&std)?;
    slf.setattr("_dst_saved", &saved)?;
    slf.setattr("_hasdst", saved.is_truthy()?)?;
    let names = PyTuple::new(py, [zone.tzname.0.as_str(), zone.tzname.1.as_str()])?;
    slf.setattr("_tznames", names)?;
    Ok(none(py))
}

fn local_utcoffset<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let (slf, dt) = (v(a, 0)?, v(a, 1)?);
    if dt.is_none() && slf.getattr("_hasdst")?.is_truthy()? {
        return Ok(none(py));
    }
    if slf.call_method1("_isdst", (dt,))?.is_truthy()? {
        slf.getattr("_dst_offset")
    } else {
        slf.getattr("_std_offset")
    }
}

fn local_dst<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let (slf, dt) = (v(a, 0)?, v(a, 1)?);
    if dt.is_none() && slf.getattr("_hasdst")?.is_truthy()? {
        return Ok(none(py));
    }
    if slf.call_method1("_isdst", (dt,))?.is_truthy()? {
        slf.getattr("_dst_offset")?.sub(slf.getattr("_std_offset")?)
    } else {
        zero(py)
    }
}

fn local_tzname<'py>(_py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let (slf, dt) = (v(a, 0)?, v(a, 1)?);
    let names = slf.getattr("_tznames")?;
    let idx = slf.call_method1("_isdst", (dt,))?;
    names.get_item(idx)
}

fn local_is_ambiguous<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let (slf, dt) = (v(a, 0)?, v(a, 1)?);
    let naive_dst = slf.call_method1("_naive_is_dst", (dt,))?;
    if naive_dst.is_truthy()? {
        return Ok(bool_obj(py, false));
    }
    let shifted = dt.sub(slf.getattr("_dst_saved")?)?;
    let other = slf.call_method1("_naive_is_dst", (shifted,))?;
    naive_dst.rich_compare(other, CompareOp::Ne)
}

fn local_naive_is_dst<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    // `time.localtime(timestamp + time.timezone).tm_isdst`, floored like CPython.
    let ts = datetime_to_timestamp(py, v(a, 1)?)?;
    let shifted: f64 = ts.add(LocalZone::host().timezone)?.extract()?;
    let Some(secs) = dateutil_port_core::tz_core::floor_to_i64(shifted) else {
        return Err(pyo3::exceptions::PyOverflowError::new_err(
            "timestamp out of range for platform time_t",
        ));
    };
    let isdst = dateutil_port_core::tz_core::local_isdst_at(secs);
    Ok(i64::from(isdst).into_pyobject(py)?.into_any())
}

fn local_isdst<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let (slf, dt) = (v(a, 0)?, v(a, 1)?);
    if !slf.getattr("_hasdst")?.is_truthy()? {
        return Ok(bool_obj(py, false));
    }
    let dstval = slf.call_method1("_naive_is_dst", (dt,))?;
    if slf.call_method1("is_ambiguous", (dt,))?.is_truthy()? {
        return Ok(bool_obj(py, !dt.getattr("fold")?.is_truthy()?));
    }
    Ok(dstval)
}

fn local_eq<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let (slf, other) = (v(a, 0)?, v(a, 1)?);
    let c = tz_classes(py)?;
    let eq = |x: &str, y: &str| -> PyResult<Obj<'py>> {
        slf.getattr(x)?
            .rich_compare(other.getattr(y)?, CompareOp::Eq)
    };
    if is_instance_of_cls(other, &c.tzlocal)? {
        let first = eq("_std_offset", "_std_offset")?;
        if first.is_truthy()? {
            eq("_dst_offset", "_dst_offset")
        } else {
            Ok(first)
        }
    } else if is_instance_of_cls(other, &c.tzutc)? {
        and_all(vec![
            Box::new(|| Ok(bool_obj(py, !slf.getattr("_hasdst")?.is_truthy()?))),
            Box::new(|| {
                let n0 = slf.getattr("_tznames")?.get_item(0)?;
                Ok(bool_obj(py, n0.eq("UTC")? || n0.eq("GMT")?))
            }),
            Box::new(|| {
                slf.getattr("_std_offset")?
                    .rich_compare(zero(py)?, CompareOp::Eq)
            }),
        ])
    } else if is_instance_of_cls(other, &c.tzoffset)? {
        and_all(vec![
            Box::new(|| Ok(bool_obj(py, !slf.getattr("_hasdst")?.is_truthy()?))),
            Box::new(|| {
                slf.getattr("_tznames")?
                    .get_item(0)?
                    .rich_compare(other.getattr("_name")?, CompareOp::Eq)
            }),
            Box::new(|| eq("_std_offset", "_offset")),
        ])
    } else {
        Ok(not_implemented(py))
    }
}

// ---------------------------------------------------------------------------
// tzrange
//
// The original builds its default DST rules with `dateutil.relativedelta`, which a port
// layer may not import. `DefaultDelta` is a private stand-in with the same effect when
// added to a datetime (`relativedelta(hours=H, month=M, day=D, weekday=SU(n))`).
// ---------------------------------------------------------------------------

fn range_init<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    let nothing = none(py);
    let get = |i: usize| opt(a, i).cloned().unwrap_or_else(|| nothing.clone());
    let stdabbr = v(a, 1)?;
    let (stdoffset, dstabbr, dstoffset) = (get(2), get(3), get(4));
    let (start, end) = (get(5), get(6));
    slf.setattr("_std_abbr", stdabbr)?;
    slf.setattr("_dst_abbr", &dstabbr)?;
    let stdoffset = total_seconds_or_same(&stdoffset)?;
    let dstoffset = total_seconds_or_same(&dstoffset)?;
    let std_off = if !stdoffset.is_none() {
        timedelta(py, &[("seconds", stdoffset.clone())])?
    } else {
        zero(py)?
    };
    slf.setattr("_std_offset", &std_off)?;
    let dst_off = if !dstoffset.is_none() {
        timedelta(py, &[("seconds", dstoffset)])?
    } else if dstabbr.is_truthy()? && !stdoffset.is_none() {
        let hour = timedelta(py, &[("hours", 1_i64.into_pyobject(py)?.into_any())])?;
        std_off.add(hour)?
    } else {
        zero(py)?
    };
    slf.setattr("_dst_offset", &dst_off)?;
    let mk = |hours: i64, month: u32, day: u32, nth: i64| -> PyResult<Obj<'py>> {
        let sunday = crate::mods::relativedelta::weekday_instances(py)?.get_item(6)?;
        let wd = sunday.call1((nth,))?;
        let d = PyDict::new(py);
        d.set_item("hours", hours)?;
        d.set_item("month", month)?;
        d.set_item("day", day)?;
        d.set_item("weekday", wd)?;
        crate::mods::relativedelta::make_relativedelta(py, &d)
    };
    let start_delta = if dstabbr.is_truthy()? && start.is_none() {
        mk(2, 4, 1, 1)?
    } else {
        start
    };
    slf.setattr("_start_delta", &start_delta)?;
    let end_delta = if dstabbr.is_truthy()? && end.is_none() {
        mk(1, 10, 31, -1)?
    } else {
        end
    };
    slf.setattr("_end_delta", &end_delta)?;
    slf.setattr("_dst_base_offset_", dst_off.sub(&std_off)?)?;
    slf.setattr("hasdst", start_delta.is_truthy()?)?;
    Ok(nothing)
}

fn range_transitions<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let (slf, year) = (v(a, 0)?, v(a, 1)?);
    if !slf.getattr("hasdst")?.is_truthy()? {
        return Ok(none(py));
    }
    let base_year = py
        .import("datetime")?
        .getattr("datetime")?
        .call1((year, 1, 1))?;
    let start = base_year.add(slf.getattr("_start_delta")?)?;
    let end = base_year.add(slf.getattr("_end_delta")?)?;
    Ok(PyTuple::new(py, [start, end])?.into_any())
}

fn range_eq<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let (slf, other) = (v(a, 0)?, v(a, 1)?);
    if !is_instance_of_cls(other, &tz_classes(py)?.tzrange)? {
        return Ok(not_implemented(py));
    }
    let names = [
        "_std_abbr",
        "_dst_abbr",
        "_std_offset",
        "_dst_offset",
        "_start_delta",
        "_end_delta",
    ];
    let parts: Vec<Box<dyn FnOnce() -> PyResult<Obj<'py>> + '_>> = names
        .iter()
        .map(|n| {
            let n = *n;
            Box::new(move || {
                slf.getattr(n)?
                    .rich_compare(other.getattr(n)?, CompareOp::Eq)
            }) as Box<dyn FnOnce() -> PyResult<Obj<'py>> + '_>
        })
        .collect();
    and_all(parts)
}

fn range_dst_base_offset<'py>(_py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    v(a, 0)?.getattr("_dst_base_offset_")
}

// ---------------------------------------------------------------------------
// Module-level functions
// ---------------------------------------------------------------------------

/// Returns a datetime with the ``fold`` attribute set to ``fold``.
#[pyfunction(name = "enfold")]
#[pyo3(signature=(*args, **kwargs))]
fn enfold_py<'py>(
    args: &Bound<'py, PyTuple>,
    kwargs: Option<&Bound<'py, PyDict>>,
) -> PyResult<Obj<'py>> {
    let vals = bind("enfold", &["dt", "fold"], 1, args, kwargs)?;
    let dt = v(&vals, 0)?;
    match opt(&vals, 1) {
        Some(f) => replace_kw(dt, "fold", f),
        None => replace_kw(dt, "fold", 1_i64),
    }
}

fn resolve_tz<'py>(dt: &Obj<'py>, tz: Option<Obj<'py>>) -> PyResult<Obj<'py>> {
    match tz {
        Some(t) if !t.is_none() => Ok(t),
        _ => {
            let t = dt.getattr("tzinfo")?;
            if t.is_none() {
                Err(PyValueError::new_err(
                    "Datetime is naive and no time zone provided.",
                ))
            } else {
                Ok(t)
            }
        }
    }
}

fn exists<'py>(dt: &Obj<'py>, tz: Option<Obj<'py>>) -> PyResult<bool> {
    let py = dt.py();
    let tz = resolve_tz(dt, tz)?;
    let none = py.None().into_bound(py);
    let dt = replace_kw(dt, "tzinfo", &none)?;
    let utc = utc_instance(py)?;
    let rt = replace_kw(&dt, "tzinfo", &tz)?
        .call_method1("astimezone", (&utc,))?
        .call_method1("astimezone", (&tz,))?;
    let rt = replace_kw(&rt, "tzinfo", &none)?;
    dt.rich_compare(rt, CompareOp::Eq)?.is_truthy()
}

/// Whether a datetime would fall in a gap (be imaginary) in `tz`.
#[pyfunction]
#[pyo3(signature=(dt, tz=None))]
fn datetime_exists<'py>(dt: &Obj<'py>, tz: Option<Obj<'py>>) -> PyResult<bool> {
    exists(dt, tz)
}

/// Whether a datetime is ambiguous in `tz`.
#[pyfunction]
#[pyo3(signature=(dt, tz=None))]
fn datetime_ambiguous<'py>(dt: &Obj<'py>, tz: Option<Obj<'py>>) -> PyResult<Obj<'py>> {
    let py = dt.py();
    let tz = resolve_tz(dt, tz)?;
    let has = match tz.getattr("is_ambiguous") {
        Ok(f) => Some(f),
        Err(e) if e.is_instance_of::<PyAttributeError>(py) => None,
        Err(e) => return Err(e),
    };
    if has.is_some() {
        match tz.call_method1("is_ambiguous", (dt,)) {
            Ok(v) => return Ok(v),
            Err(e) if e.is_instance_of::<PyException>(py) => {}
            Err(e) => return Err(e),
        }
    }
    let dt = replace_kw(dt, "tzinfo", &tz)?;
    let wall_0 = enfold(&dt, 0)?;
    let wall_1 = enfold(&dt, 1)?;
    let same_offset = wall_0
        .call_method0("utcoffset")?
        .rich_compare(wall_1.call_method0("utcoffset")?, CompareOp::Eq)?
        .is_truthy()?;
    let same_dst = wall_0
        .call_method0("dst")?
        .rich_compare(wall_1.call_method0("dst")?, CompareOp::Eq)?
        .is_truthy()?;
    Ok(bool_obj(py, !(same_offset && same_dst)))
}

/// Given a datetime that may be imaginary, return an existing datetime.
#[pyfunction]
fn resolve_imaginary<'py>(dt: &Obj<'py>) -> PyResult<Obj<'py>> {
    let py = dt.py();
    if !dt.getattr("tzinfo")?.is_none() && !exists(dt, None)? {
        let day = timedelta(py, &[("hours", 24_i64.into_pyobject(py)?.into_any())])?;
        let curr = dt.add(&day)?.call_method0("utcoffset")?;
        let old = dt.sub(&day)?.call_method0("utcoffset")?;
        return dt.add(curr.sub(old)?);
    }
    Ok(dt.clone())
}

fn build_classes(py: Python<'_>) -> PyResult<TzClasses> {
    const COMMON: &str = "dateutil.tz._common";
    const TZ: &str = "dateutil.tz.tz";
    const FACT: &str = "dateutil.tz._factories";
    const SELF_DT: &[&str] = &["self", "dt"];
    let tzinfo = py.get_type::<PyTzInfo>().into_any();
    let reduce = object_reduce_fn(py)?;
    let type_cls = py.get_type::<PyType>().into_any();

    // Metaclasses.
    let ns = Ns::new(py, FACT, "")?;
    ns.set("__init__", star_method(py, singleton_init)?)?;
    ns.method(
        "__call__",
        "_TzSingleton.__call__",
        &["cls"],
        1,
        singleton_call,
    )?;
    let singleton = ns.build("_TzSingleton", std::slice::from_ref(&type_cls), None)?;

    let ns = Ns::new(py, FACT, "")?;
    ns.set("instance", star_method(py, factory_instance)?)?;
    let factory = ns.build("_TzFactory", &[type_cls], None)?;

    let ns = Ns::new(py, FACT, "")?;
    ns.set("__init__", star_method(py, offset_factory_init)?)?;
    ns.method(
        "__call__",
        "_TzOffsetFactory.__call__",
        &["cls", "name", "offset"],
        3,
        offset_factory_call,
    )?;
    let offset_factory = ns.build("_TzOffsetFactory", std::slice::from_ref(&factory), None)?;

    // _tzinfo
    let ns = Ns::new(
        py,
        COMMON,
        "Base class for all ``dateutil`` ``tzinfo`` objects.",
    )?;
    ns.method(
        "is_ambiguous",
        "_tzinfo.is_ambiguous",
        SELF_DT,
        2,
        tzinfo_is_ambiguous,
    )?;
    ns.method(
        "_fold_status",
        "_tzinfo._fold_status",
        &["self", "dt_utc", "dt_wall"],
        3,
        tzinfo_fold_status,
    )?;
    ns.method(
        "_fromutc",
        "_tzinfo._fromutc",
        SELF_DT,
        2,
        tzinfo_fromutc_inner,
    )?;
    ns.method("fromutc", "_tzinfo.fromutc", SELF_DT, 2, tzinfo_fromutc)?;
    let base = ns.build("_tzinfo", std::slice::from_ref(&tzinfo), None)?;

    // tzrangebase
    let ns = Ns::new(
        py,
        COMMON,
        "This is an abstract base class for time zones represented by an annual\ntransition into and out of DST.",
    )?;
    ns.method(
        "__init__",
        "tzrangebase.__init__",
        &["self"],
        1,
        rangebase_init,
    )?;
    ns.method(
        "utcoffset",
        "tzrangebase.utcoffset",
        SELF_DT,
        2,
        rangebase_utcoffset,
    )?;
    ns.method("dst", "tzrangebase.dst", SELF_DT, 2, rangebase_dst)?;
    ns.method("tzname", "tzrangebase.tzname", SELF_DT, 2, rangebase_tzname)?;
    ns.method(
        "fromutc",
        "tzrangebase.fromutc",
        SELF_DT,
        2,
        rangebase_fromutc,
    )?;
    ns.method(
        "is_ambiguous",
        "tzrangebase.is_ambiguous",
        SELF_DT,
        2,
        rangebase_is_ambiguous,
    )?;
    ns.method("_isdst", "tzrangebase._isdst", SELF_DT, 2, rangebase_isdst)?;
    ns.method(
        "_naive_isdst",
        "tzrangebase._naive_isdst",
        &["self", "dt", "transitions"],
        3,
        rangebase_naive_isdst,
    )?;
    ns.property(
        "_dst_base_offset",
        "tzrangebase._dst_base_offset",
        rangebase_dst_base_offset,
    )?;
    ns.set("__hash__", py.None())?;
    ns.method(
        "__repr__",
        "tzrangebase.__repr__",
        &["self"],
        1,
        repr_ellipsis,
    )?;
    ns.set("__reduce__", &reduce)?;
    let rangebase = ns.build("tzrangebase", std::slice::from_ref(&base), None)?;

    // tzutc
    let ns = Ns::new(
        py,
        TZ,
        "This is a tzinfo object that represents the UTC time zone.",
    )?;
    ns.method("utcoffset", "tzutc.utcoffset", SELF_DT, 2, utc_utcoffset)?;
    ns.method("dst", "tzutc.dst", SELF_DT, 2, utc_utcoffset)?;
    ns.method("tzname", "tzutc.tzname", SELF_DT, 2, utc_tzname)?;
    ns.method(
        "is_ambiguous",
        "tzutc.is_ambiguous",
        SELF_DT,
        2,
        always_false,
    )?;
    ns.method("fromutc", "tzutc.fromutc", SELF_DT, 2, utc_fromutc)?;
    ns.method("__eq__", "tzutc.__eq__", &["self", "other"], 2, utc_eq)?;
    ns.set("__hash__", py.None())?;
    ns.method("__repr__", "tzutc.__repr__", &["self"], 1, repr_empty_call)?;
    ns.method("__reduce__", "tzutc.__reduce__", &["self"], 1, utc_reduce)?;
    let tzutc = ns.build("tzutc", std::slice::from_ref(&tzinfo), Some(&singleton))?;

    // tzoffset
    let ns = Ns::new(
        py,
        TZ,
        "A simple class for representing a fixed offset from UTC.",
    )?;
    ns.method(
        "__init__",
        "tzoffset.__init__",
        &["self", "name", "offset"],
        3,
        offset_init,
    )?;
    ns.method(
        "utcoffset",
        "tzoffset.utcoffset",
        SELF_DT,
        2,
        offset_utcoffset,
    )?;
    ns.method("dst", "tzoffset.dst", SELF_DT, 2, offset_dst)?;
    ns.method("tzname", "tzoffset.tzname", SELF_DT, 2, offset_tzname)?;
    ns.method("fromutc", "tzoffset.fromutc", SELF_DT, 2, offset_fromutc)?;
    ns.method(
        "is_ambiguous",
        "tzoffset.is_ambiguous",
        SELF_DT,
        2,
        always_false,
    )?;
    ns.method(
        "__eq__",
        "tzoffset.__eq__",
        &["self", "other"],
        2,
        offset_eq,
    )?;
    ns.set("__hash__", py.None())?;
    ns.method("__repr__", "tzoffset.__repr__", &["self"], 1, offset_repr)?;
    ns.method(
        "__reduce__",
        "tzoffset.__reduce__",
        &["self"],
        1,
        offset_reduce,
    )?;
    let tzoffset = ns.build("tzoffset", &[tzinfo], Some(&offset_factory))?;

    // tzlocal
    let ns = Ns::new(
        py,
        TZ,
        "A :class:`tzinfo` subclass built around the ``time`` timezone functions.",
    )?;
    ns.method("__init__", "tzlocal.__init__", &["self"], 1, local_init)?;
    ns.method(
        "utcoffset",
        "tzlocal.utcoffset",
        SELF_DT,
        2,
        local_utcoffset,
    )?;
    ns.method("dst", "tzlocal.dst", SELF_DT, 2, local_dst)?;
    ns.method("tzname", "tzlocal.tzname", SELF_DT, 2, local_tzname)?;
    ns.method(
        "is_ambiguous",
        "tzlocal.is_ambiguous",
        SELF_DT,
        2,
        local_is_ambiguous,
    )?;
    ns.method(
        "_naive_is_dst",
        "tzlocal._naive_is_dst",
        SELF_DT,
        2,
        local_naive_is_dst,
    )?;
    ns.method(
        "_isdst",
        "tzlocal._isdst",
        &["self", "dt", "fold_naive"],
        2,
        local_isdst,
    )?;
    ns.method("__eq__", "tzlocal.__eq__", &["self", "other"], 2, local_eq)?;
    ns.set("__hash__", py.None())?;
    ns.method(
        "__repr__",
        "tzlocal.__repr__",
        &["self"],
        1,
        repr_empty_call,
    )?;
    ns.set("__reduce__", &reduce)?;
    let tzlocal = ns.build("tzlocal", std::slice::from_ref(&base), None)?;

    // tzrange
    let ns = Ns::new(
        py,
        TZ,
        "The ``tzrange`` object is a time zone specified by a set of offsets and\nabbreviations, equivalent to the way the ``TZ`` variable can be specified\nin POSIX-like systems, but using Python delta objects to specify DST\nstart, end and offsets.",
    )?;
    ns.method(
        "__init__",
        "tzrange.__init__",
        &[
            "self",
            "stdabbr",
            "stdoffset",
            "dstabbr",
            "dstoffset",
            "start",
            "end",
        ],
        2,
        range_init,
    )?;
    ns.method(
        "transitions",
        "tzrange.transitions",
        &["self", "year"],
        2,
        range_transitions,
    )?;
    ns.method("__eq__", "tzrange.__eq__", &["self", "other"], 2, range_eq)?;
    ns.set("__hash__", py.None())?;
    ns.property(
        "_dst_base_offset",
        "tzrange._dst_base_offset",
        range_dst_base_offset,
    )?;
    let tzrange = ns.build("tzrange", std::slice::from_ref(&rangebase), None)?;

    Ok(TzClasses {
        tzinfo_base: base.unbind(),
        tzrangebase: rangebase.unbind(),
        tzutc: tzutc.unbind(),
        tzoffset: tzoffset.unbind(),
        tzlocal: tzlocal.unbind(),
        tzrange: tzrange.unbind(),
    })
}

pub fn populate(tz: &Bound<'_, PyModule>, tz_tz: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = tz.py();
    py.get_type::<MethodDescr>()
        .setattr("__module__", "builtins")?;
    if CLASSES.get(py).is_none() {
        let classes = build_classes(py)?;
        let _ = CLASSES.set(py, classes);
    }
    let c = tz_classes(py)?;
    let utc = utc_instance(py)?;
    let zero_td = zero(py)?;
    let epoch_dt = epoch(py)?;
    let enfold_f = wrap_pyfunction!(enfold_py, tz)?;
    let exists_f = wrap_pyfunction!(datetime_exists, tz)?;
    let ambig_f = wrap_pyfunction!(datetime_ambiguous, tz)?;
    let resolve_f = wrap_pyfunction!(resolve_imaginary, tz)?;
    for m in [tz, tz_tz] {
        m.add("tzutc", c.tzutc.bind(py))?;
        m.add("tzoffset", c.tzoffset.bind(py))?;
        m.add("tzlocal", c.tzlocal.bind(py))?;
        m.add("tzrange", c.tzrange.bind(py))?;
        m.add("tzrangebase", c.tzrangebase.bind(py))?;

        m.add("UTC", &utc)?;
        m.add("ZERO", &zero_td)?;
        m.add("EPOCH", &epoch_dt)?;
        m.add("enfold", &enfold_f)?;
        m.add("datetime_exists", &exists_f)?;
        m.add("datetime_ambiguous", &ambig_f)?;
        m.add("resolve_imaginary", &resolve_f)?;
    }
    tz_tz.add("_tzinfo", c.tzinfo_base.bind(py))?;
    tz_tz.add("_TzOffsetFactory", c.tzoffset.bind(py).get_type())?;
    tz_tz.add("_TzSingleton", c.tzutc.bind(py).get_type())?;
    // `dateutil.tz.DeprecatedTzFormatWarning` is defined in the package itself.
    let ns = PyDict::new(py);
    ns.set_item("__module__", "dateutil.tz")?;
    ns.set_item(
        "__doc__",
        "Warning raised when time zones are parsed from deprecated formats.",
    )?;
    let warning = py.import("builtins")?.getattr("Warning")?;
    let cls = py.get_type::<PyType>().call1((
        PyString::new(py, "DeprecatedTzFormatWarning"),
        PyTuple::new(py, [warning])?,
        ns,
    ))?;
    tz.add("DeprecatedTzFormatWarning", cls)?;
    Ok(())
}
