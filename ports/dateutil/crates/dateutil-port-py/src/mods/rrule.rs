//! Python bindings for the `rrule` task: `rrulebase`, `rrule`, `rruleset`, `rrulestr`,
//! the weekday constants and `tz.tzical`.
//!
//! The classes are built with `type(name, bases, ns)` from Rust closures (like `tz_core`), so
//! state lives in the instance `__dict__` under the original's attribute names, and callers can
//! subclass, pickle and copy them. The iteration itself is the core crate's state machine.

mod gens;
mod rrulestr;
mod tzical;

use dateutil_port_core::rrule::{Fault, HOURLY, MINUTELY, MONTHLY, SECONDLY, YEARLY};
use pyo3::exceptions::{
    PyDeprecationWarning, PyIndexError, PyTypeError, PyValueError, PyZeroDivisionError,
};
use pyo3::prelude::*;
use pyo3::pyclass::CompareOp;
use pyo3::sync::PyOnceLock;
use pyo3::types::{PyCFunction, PyDict, PyList, PyModule, PySet, PyTuple};

use super::tz_core::{bind, bool_obj, method_from, none, opt, string, type_name, v, Ns, Obj, Vals};

pub(crate) use gens::Gen;

const MOD: &str = "dateutil.rrule";
const FREQNAMES: [&str; 7] = [
    "YEARLY", "MONTHLY", "WEEKLY", "DAILY", "HOURLY", "MINUTELY", "SECONDLY",
];

struct Classes {
    rrulebase: Py<PyAny>,
    rrule: Py<PyAny>,
    rruleset: Py<PyAny>,
    weekday: Py<PyAny>,
    module: Py<PyModule>,
}

static CLASSES: PyOnceLock<Classes> = PyOnceLock::new();

fn classes(py: Python<'_>) -> PyResult<&Classes> {
    CLASSES
        .get(py)
        .ok_or_else(|| PyTypeError::new_err("dateutil.rrule is not initialised"))
}

/// The `rrule.weekday` class.
fn weekday_cls(py: Python<'_>) -> PyResult<Obj<'_>> {
    Ok(classes(py)?.weekday.bind(py).clone())
}

pub(crate) fn rrule_cls(py: Python<'_>) -> PyResult<Obj<'_>> {
    Ok(classes(py)?.rrule.bind(py).clone())
}

pub(crate) fn rruleset_cls(py: Python<'_>) -> PyResult<Obj<'_>> {
    Ok(classes(py)?.rruleset.bind(py).clone())
}

pub(crate) fn weekdays_tuple(py: Python<'_>) -> PyResult<Obj<'_>> {
    classes(py)?.module.bind(py).getattr("weekdays")
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

pub(crate) fn builtin<'py>(py: Python<'py>, name: &str) -> PyResult<Obj<'py>> {
    py.import("builtins")?.getattr(name)
}

fn dt_attr<'py>(py: Python<'py>, name: &str) -> PyResult<Obj<'py>> {
    py.import("datetime")?.getattr(name)
}

/// `o[a:b]`.
pub(crate) fn sl<'py>(o: &Obj<'py>, a: isize, b: isize) -> PyResult<Obj<'py>> {
    o.get_item(pyo3::types::PySlice::new(o.py(), a, b, 1))
}

fn int<'py>(py: Python<'py>, n: i64) -> Obj<'py> {
    pyo3::types::PyInt::new(py, n).into_any()
}

fn cmp_i(o: &Obj<'_>, op: CompareOp, n: i64) -> PyResult<bool> {
    o.rich_compare(n, op)?.is_truthy()
}

fn is_int(o: &Obj<'_>) -> bool {
    o.is_instance_of::<pyo3::types::PyInt>()
}

fn is_datetime(o: &Obj<'_>) -> PyResult<bool> {
    let py = o.py();
    o.is_instance(&dt_attr(py, "datetime")?)
}

fn tuple_of<'py>(py: Python<'py>, items: Vec<Obj<'py>>) -> PyResult<Obj<'py>> {
    Ok(PyTuple::new(py, items)?.into_any())
}

/// `tuple(sorted(set(x)))`.
fn sorted_set_tuple<'py>(x: &Obj<'py>) -> PyResult<Obj<'py>> {
    let py = x.py();
    let s = builtin(py, "set")?.call1((x,))?;
    let sorted = builtin(py, "sorted")?.call1((s,))?;
    builtin(py, "tuple")?.call1((sorted,))
}

/// An integer taken from a Python value; anything that is not an integer never matches.
pub(crate) fn num(o: &Obj<'_>) -> i128 {
    if let Ok(n) = o.extract::<i128>() {
        return n;
    }
    if let Ok(f) = o.extract::<f64>() {
        if f.fract() == 0.0 && f.abs() < 1e30 {
            return f as i128;
        }
    }
    i128::MIN
}

/// An integer clamped into a range the machine can compute with.
fn clamped(o: &Obj<'_>) -> i128 {
    let lim: i128 = 1 << 100;
    num(o).clamp(-lim, lim)
}

fn nums(o: &Obj<'_>) -> PyResult<Vec<i128>> {
    let mut out = Vec::new();
    for item in o.try_iter()? {
        out.push(num(&item?));
    }
    Ok(out)
}

fn opt_nums(o: &Obj<'_>) -> PyResult<Option<Vec<i128>>> {
    if o.is_none() {
        Ok(None)
    } else {
        Ok(Some(nums(o)?))
    }
}

pub(crate) fn fault_err(f: Fault) -> PyErr {
    match f {
        Fault::Value(m) => PyValueError::new_err(m),
        Fault::Type(m) => PyTypeError::new_err(m),
        Fault::Index(m) => PyIndexError::new_err(m),
        Fault::ZeroDivision => PyZeroDivisionError::new_err(
            dateutil_port_core::rrule::zero_division_message().to_string(),
        ),
        _ => PyValueError::new_err("internal error"),
    }
}

/// Run `f` with a callback computing `easter.easter(year).toordinal()`.
pub(crate) fn with_easter<R>(
    py: Python<'_>,
    f: impl FnOnce(&mut dyn FnMut(i128) -> Result<i128, Fault>) -> Result<R, Fault>,
) -> PyResult<R> {
    let mut stash: Option<PyErr> = None;
    let r = {
        let mut cb = |year: i128| -> Result<i128, Fault> {
            match easter_ordinal(py, year) {
                Ok(o) => Ok(o),
                Err(e) => {
                    stash = Some(e);
                    Err(Fault::External)
                }
            }
        };
        f(&mut cb)
    };
    match r {
        Ok(v) => Ok(v),
        Err(Fault::External) => {
            Err(stash.unwrap_or_else(|| PyValueError::new_err("internal error")))
        }
        Err(f) => Err(fault_err(f)),
    }
}

pub(crate) fn module_obj(py: Python<'_>) -> PyResult<Obj<'_>> {
    Ok(classes(py)?.module.bind(py).clone().into_any())
}

#[allow(
    dead_code,
    reason = "module globals `easter` and `parser` stay None: the port cannot import its own modules"
)]
fn set_module_global(py: Python<'_>, name: &str, value: Obj<'_>) -> PyResult<()> {
    classes(py)?.module.bind(py).setattr(name, value)
}

fn easter_ordinal(_py: Python<'_>, year: i128) -> PyResult<i128> {
    let (y, m, d) = dateutil_port_core::easter::easter_int(year, 3.0)
        .map_err(|e| PyValueError::new_err(e.to_string()))?;
    dateutil_port_core::rrule::ymd_ordinal(i128::from(y), i128::from(m), i128::from(d))
        .map_err(fault_err)
}

/// `parser.parse(timestr, ignoretz=..., tzinfos=...)`.
pub(crate) fn parse_date<'py>(
    py: Python<'py>,
    value: &Obj<'py>,
    ignoretz: &Obj<'py>,
    tzinfos: &Obj<'py>,
) -> PyResult<Obj<'py>> {
    let kw = PyDict::new(py);
    kw.set_item("ignoretz", ignoretz)?;
    kw.set_item("tzinfos", tzinfos)?;
    let args = PyTuple::new(py, [value])?;
    Ok(super::parser_mod::module_parse(&args, Some(&kw))?.into_bound(py))
}

static GETTZ: PyOnceLock<Py<PyAny>> = PyOnceLock::new();

/// `tz.gettz`.
pub(crate) fn gettz<'py>(py: Python<'py>) -> PyResult<Obj<'py>> {
    GETTZ
        .get(py)
        .map(|g| g.bind(py).clone())
        .ok_or_else(|| PyTypeError::new_err("dateutil.tz is not initialised"))
}

fn warn_dep(py: Python<'_>, msg: &str) -> PyResult<()> {
    let cat = py.get_type::<PyDeprecationWarning>();
    PyErr::warn(
        py,
        cat.as_any(),
        &std::ffi::CString::new(msg).map_err(|_| PyValueError::new_err("embedded null"))?,
        1,
    )
}

// ---------------------------------------------------------------------------
// rrulebase
// ---------------------------------------------------------------------------

/// A stand-in for `_thread.allocate_lock()`.
#[pyclass(name = "lock", module = "_thread", frozen)]
pub(crate) struct Lock {}

#[pymethods]
impl Lock {
    fn __enter__(&self) -> bool {
        true
    }

    #[pyo3(signature = (*_args))]
    fn __exit__(&self, _args: &Bound<'_, PyTuple>) -> bool {
        false
    }

    #[pyo3(signature = (blocking=true, timeout=-1.0))]
    fn acquire(&self, blocking: bool, timeout: f64) -> bool {
        let _ = (blocking, timeout);
        true
    }

    fn release(&self) {}

    fn locked(&self) -> bool {
        false
    }
}

pub(crate) fn new_lock(py: Python<'_>) -> PyResult<Obj<'_>> {
    Ok(Bound::new(py, Lock {})?.into_any())
}

fn base_init<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    let cache = match opt(a, 1) {
        Some(c) => c.is_truthy()?,
        None => false,
    };
    if cache {
        slf.setattr("_cache", PyList::empty(py))?;
        slf.setattr("_cache_lock", new_lock(py)?)?;
        slf.call_method0("_invalidate_cache")?;
    } else {
        slf.setattr("_cache", none(py))?;
        slf.setattr("_cache_complete", false)?;
        slf.setattr("_len", none(py))?;
    }
    Ok(none(py))
}

fn base_reduce_ex<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    let protocol = v(a, 1)?;
    let rv = builtin(py, "object")?
        .getattr("__reduce_ex__")?
        .call1((slf, protocol))?;
    let mut state = rv.get_item(2)?;
    let mut slots: Option<Obj<'py>> = None;
    if state.is_instance_of::<PyTuple>() {
        slots = Some(state.get_item(1)?);
        state = state.get_item(0)?;
    }
    if !slf.getattr("_cache")?.is_none() {
        state = builtin(py, "dict")?.call1((state,))?;
        state.call_method1("pop", ("_cache_lock", none(py)))?;
        state.call_method1("pop", ("_cache_gen", none(py)))?;
        state.set_item("_cache", PyList::empty(py))?;
    }
    if let Some(s) = slots {
        state = tuple_of(py, vec![state, s])?;
    }
    let head = rv.cast::<PyTuple>()?.get_slice(0, 2);
    let tail = rv.cast::<PyTuple>()?.get_slice(3, rv.len()?);
    let mut all: Vec<Obj<'py>> = head.iter().collect();
    all.push(state);
    all.extend(tail.iter());
    tuple_of(py, all)
}

fn base_setstate<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    let mut state = v(a, 1)?.clone();
    if state.is_instance_of::<PyTuple>() {
        let (s, slots) = unpack2(&state)?;
        state = s;
        for item in slots.call_method0("items")?.try_iter()? {
            let item = item?;
            let (name, value) = unpack2(&item)?;
            builtin(py, "setattr")?.call1((slf, name, value))?;
        }
    }
    slf.getattr("__dict__")?.call_method1("update", (state,))?;
    if !slf.getattr("_cache")?.is_none() {
        slf.setattr("_cache_lock", new_lock(py)?)?;
        slf.call_method0("_invalidate_cache")?;
    }
    Ok(none(py))
}

pub(crate) fn unpack2<'py>(obj: &Obj<'py>) -> PyResult<(Obj<'py>, Obj<'py>)> {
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

fn base_iter<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    if slf.getattr("_cache_complete")?.is_truthy()? {
        return builtin(py, "iter")?.call1((slf.getattr("_cache")?,));
    }
    if slf.getattr("_cache")?.is_none() {
        slf.call_method0("_iter")
    } else {
        slf.call_method0("_iter_cached")
    }
}

fn base_invalidate<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    if !slf.getattr("_cache")?.is_none() {
        slf.setattr("_cache", PyList::empty(py))?;
        slf.setattr("_cache_complete", false)?;
        slf.setattr("_cache_gen", slf.call_method0("_iter")?)?;
        let lock = slf.getattr("_cache_lock")?;
        if lock.call_method0("locked")?.is_truthy()? {
            lock.call_method0("release")?;
        }
    }
    slf.setattr("_len", none(py))?;
    Ok(none(py))
}

fn base_iter_cached<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    Ok(Bound::new(py, Gen::cached(v(a, 0)?.clone().unbind()))?.into_any())
}

/// The `__index__`-style integer a slice bound or `islice` argument needs.
fn islice_arg(o: &Obj<'_>) -> Option<isize> {
    o.extract::<isize>().ok()
}

fn base_getitem<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    let item = v(a, 1)?;
    if slf.getattr("_cache_complete")?.is_truthy()? {
        return slf.getattr("_cache")?.get_item(item);
    }
    if item.is_instance_of::<pyo3::types::PySlice>() {
        let step = item.getattr("step")?;
        if step.is_truthy()? && step.rich_compare(0, CompareOp::Lt)?.is_truthy()? {
            let l = builtin(py, "list")?.call1((slf.try_iter()?,))?;
            return l.get_item(item);
        }
        let or = |o: Obj<'py>, d: Obj<'py>| -> PyResult<Obj<'py>> {
            if o.is_truthy()? {
                Ok(o)
            } else {
                Ok(d)
            }
        };
        let start = or(item.getattr("start")?, int(py, 0))?;
        let stop = or(item.getattr("stop")?, int(py, isize::MAX as i64))?;
        let step = or(step, int(py, 1))?;
        return islice(py, slf, &start, &stop, &step);
    }
    if item.rich_compare(0, CompareOp::Ge)?.is_truthy()? {
        let gen = slf.try_iter()?;
        let n = item.add(1)?;
        let n: u64 = match n.extract::<u64>() {
            Ok(n) => n,
            Err(_) if is_int(&n) => {
                return Err(pyo3::exceptions::PyOverflowError::new_err(
                    "Python int too large to convert to C long",
                ))
            }
            Err(_) => {
                return Err(PyTypeError::new_err(format!(
                    "'{}' object cannot be interpreted as an integer",
                    type_name(&n)
                )))
            }
        };
        let mut res = None;
        for _ in 0..n {
            match gen.clone().next() {
                Some(r) => res = Some(r?),
                None => return Err(PyIndexError::new_err(())),
            }
        }
        return res.ok_or_else(|| PyIndexError::new_err(()));
    }
    let l = builtin(py, "list")?.call1((slf.try_iter()?,))?;
    l.get_item(item)
}

/// `list(itertools.islice(slf, start, stop, step))`.
fn islice<'py>(
    py: Python<'py>,
    slf: &Obj<'py>,
    start: &Obj<'py>,
    stop: &Obj<'py>,
    step: &Obj<'py>,
) -> PyResult<Obj<'py>> {
    let idx_err = || {
        PyValueError::new_err(
            "Indices for islice() must be None or an integer: 0 <= x <= sys.maxsize.",
        )
    };
    let start = islice_arg(start).filter(|n| *n >= 0).ok_or_else(idx_err)?;
    let stop = islice_arg(stop).filter(|n| *n >= 0).ok_or_else(idx_err)?;
    let step = islice_arg(step).filter(|n| *n >= 1).ok_or_else(|| {
        PyValueError::new_err("Step for islice() must be a positive integer or None.")
    })?;
    let it = slf.try_iter()?;
    let out = PyList::empty(py);
    let mut cnt: isize = 0;
    let mut next = start;
    loop {
        while cnt < next {
            match it.clone().next() {
                Some(r) => {
                    r?;
                }
                None => return Ok(out.into_any()),
            }
            cnt += 1;
        }
        if cnt >= stop {
            return Ok(out.into_any());
        }
        match it.clone().next() {
            Some(r) => out.append(r?)?,
            None => return Ok(out.into_any()),
        }
        cnt += 1;
        let old = next;
        next = next.saturating_add(step);
        if next < old || next > stop {
            next = stop;
        }
    }
}

fn base_contains<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    let item = v(a, 1)?;
    if slf.getattr("_cache_complete")?.is_truthy()? {
        let r = slf.getattr("_cache")?.contains(item)?;
        return Ok(bool_obj(py, r));
    }
    for i in slf.try_iter()? {
        let i = i?;
        if i.rich_compare(item, CompareOp::Eq)?.is_truthy()? {
            return Ok(bool_obj(py, true));
        } else if i.rich_compare(item, CompareOp::Gt)?.is_truthy()? {
            return Ok(bool_obj(py, false));
        }
    }
    Ok(bool_obj(py, false))
}

fn base_count<'py>(_py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    if slf.getattr("_len")?.is_none() {
        for x in slf.try_iter()? {
            x?;
        }
    }
    slf.getattr("_len")
}

/// The source iterated by `before`, `after`, `xafter` and `between`.
fn gen_source<'py>(slf: &Obj<'py>) -> PyResult<Obj<'py>> {
    if slf.getattr("_cache_complete")?.is_truthy()? {
        slf.getattr("_cache")
    } else {
        Ok(slf.clone())
    }
}

fn base_before<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    let dt = v(a, 1)?;
    let inc = match opt(a, 2) {
        Some(i) => i.is_truthy()?,
        None => false,
    };
    let gen = gen_source(slf)?;
    let mut last = none(py);
    for i in gen.try_iter()? {
        let i = i?;
        let stop = if inc {
            i.rich_compare(dt, CompareOp::Gt)?
        } else {
            i.rich_compare(dt, CompareOp::Ge)?
        };
        if stop.is_truthy()? {
            break;
        }
        last = i;
    }
    Ok(last)
}

fn base_after<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    let dt = v(a, 1)?;
    let inc = match opt(a, 2) {
        Some(i) => i.is_truthy()?,
        None => false,
    };
    let gen = gen_source(slf)?;
    for i in gen.try_iter()? {
        let i = i?;
        let hit = if inc {
            i.rich_compare(dt, CompareOp::Ge)?
        } else {
            i.rich_compare(dt, CompareOp::Gt)?
        };
        if hit.is_truthy()? {
            return Ok(i);
        }
    }
    Ok(none(py))
}

fn base_xafter<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    let dt = v(a, 1)?;
    let count = opt(a, 2).cloned().unwrap_or_else(|| none(py));
    let inc = opt(a, 3).cloned().unwrap_or_else(|| bool_obj(py, false));
    Ok(Bound::new(
        py,
        Gen::xafter(
            slf.clone().unbind(),
            dt.clone().unbind(),
            count.unbind(),
            inc.unbind(),
        ),
    )?
    .into_any())
}

fn base_between<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    let after = v(a, 1)?;
    let before = v(a, 2)?;
    let inc = match opt(a, 3) {
        Some(i) => i.is_truthy()?,
        None => false,
    };
    let gen = gen_source(slf)?;
    let mut started = false;
    let l = PyList::empty(py);
    for i in gen.try_iter()? {
        let i = i?;
        let past = if inc {
            i.rich_compare(before, CompareOp::Gt)?
        } else {
            i.rich_compare(before, CompareOp::Ge)?
        };
        if past.is_truthy()? {
            break;
        } else if !started {
            let ok = if inc {
                i.rich_compare(after, CompareOp::Ge)?
            } else {
                i.rich_compare(after, CompareOp::Gt)?
            };
            if ok.is_truthy()? {
                started = true;
                l.append(i)?;
            }
        } else {
            l.append(i)?;
        }
    }
    Ok(l.into_any())
}

// ---------------------------------------------------------------------------
// rrule
// ---------------------------------------------------------------------------

const RRULE_PARAMS: &[&str] = &[
    "self",
    "freq",
    "dtstart",
    "interval",
    "wkst",
    "count",
    "until",
    "bysetpos",
    "bymonth",
    "bymonthday",
    "byyearday",
    "byeaster",
    "byweekno",
    "byweekday",
    "byhour",
    "byminute",
    "bysecond",
    "cache",
];

fn get<'a, 'py>(a: Vals<'a, 'py>, i: usize, py: Python<'py>) -> Obj<'py> {
    opt(a, i).cloned().unwrap_or_else(|| none(py))
}

fn gcd_i(a: i128, b: i128) -> i128 {
    let (mut a, mut b) = (a.abs(), b.abs());
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// `rr.__construct_byset(start, byxxx, base)` as a Python set.
fn construct_byset<'py>(
    py: Python<'py>,
    interval: &Obj<'py>,
    start: &Obj<'py>,
    byxxx: &Obj<'py>,
    base: i128,
) -> PyResult<Obj<'py>> {
    let cset = PySet::empty(py)?;
    let byxxx = if is_int(byxxx) {
        tuple_of(py, vec![byxxx.clone()])?
    } else {
        byxxx.clone()
    };
    for n in byxxx.try_iter()? {
        let n = n?;
        let iv: i128 = interval.extract().map_err(|_| {
            PyTypeError::new_err(format!(
                "'{}' object cannot be interpreted as an integer",
                type_name(interval)
            ))
        })?;
        let g = gcd_i(iv, base);
        let ok = g == 1 || {
            let d = n.sub(start)?;
            let dm = builtin(py, "divmod")?.call1((d, g as i64))?;
            dm.get_item(1)?
                .rich_compare(0, CompareOp::Eq)?
                .is_truthy()?
        };
        if ok {
            cset.add(n)?;
        }
    }
    if cset.is_empty() {
        return Err(PyValueError::new_err(
            "Invalid rrule byxxx generates an empty set.",
        ));
    }
    Ok(cset.into_any())
}

fn rrule_init<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    let freq = v(a, 1)?.clone();
    let cache = opt(a, 17).cloned().unwrap_or_else(|| bool_obj(py, false));
    classes(py)?
        .rrulebase
        .bind(py)
        .getattr("__init__")?
        .call1((slf, cache))?;
    let datetime = dt_attr(py, "datetime")?;
    let mut dtstart = get(a, 2, py);
    let until_in = get(a, 6, py);
    if !dtstart.is_truthy()? {
        if until_in.is_truthy()? && until_in.getattr("tzinfo")?.is_truthy()? {
            let kw = PyDict::new(py);
            kw.set_item("tz", until_in.getattr("tzinfo")?)?;
            dtstart = datetime.call_method("now", (), Some(&kw))?;
        } else {
            dtstart = datetime.call_method0("now")?;
        }
        let kw = PyDict::new(py);
        kw.set_item("microsecond", 0)?;
        dtstart = dtstart.call_method("replace", (), Some(&kw))?;
    } else if !is_datetime(&dtstart)? {
        let o = dtstart.call_method0("toordinal")?;
        dtstart = datetime.call_method1("fromordinal", (o,))?;
    } else {
        let kw = PyDict::new(py);
        kw.set_item("microsecond", 0)?;
        dtstart = dtstart.call_method("replace", (), Some(&kw))?;
    }
    slf.setattr("_dtstart", &dtstart)?;
    slf.setattr("_tzinfo", dtstart.getattr("tzinfo")?)?;
    slf.setattr("_freq", &freq)?;
    let interval = opt(a, 3).cloned().unwrap_or_else(|| int(py, 1));
    slf.setattr("_interval", &interval)?;
    let count = get(a, 5, py);
    slf.setattr("_count", &count)?;
    let orig = PyDict::new(py);
    slf.setattr("_original_rule", &orig)?;

    let mut until = until_in;
    if until.is_truthy()? && !is_datetime(&until)? {
        let o = until.call_method0("toordinal")?;
        until = datetime.call_method1("fromordinal", (o,))?;
    }
    slf.setattr("_until", &until)?;
    if dtstart.is_truthy()? && until.is_truthy()? {
        let a1 = !dtstart.getattr("tzinfo")?.is_none();
        let b1 = !until.getattr("tzinfo")?.is_none();
        if a1 != b1 {
            return Err(PyValueError::new_err(
                "RRULE UNTIL values must be specified in UTC when DTSTART is timezone-aware",
            ));
        }
    }
    if !count.is_none() && until.is_truthy()? {
        warn_dep(
            py,
            "Using both 'count' and 'until' is inconsistent with RFC 5545 and has been deprecated in dateutil. Future versions will raise an error.",
        )?;
    }

    // wkst
    let wkst = get(a, 4, py);
    if wkst.is_none() {
        slf.setattr("_wkst", 0)?;
    } else if is_int(&wkst) {
        slf.setattr("_wkst", &wkst)?;
    } else {
        slf.setattr("_wkst", wkst.getattr("weekday")?)?;
    }

    // bysetpos
    let bysetpos = get(a, 7, py);
    let bad_pos = |pos: &Obj<'py>| -> PyResult<bool> {
        if pos.rich_compare(0, CompareOp::Eq)?.is_truthy()? {
            return Ok(true);
        }
        let lo = (-366i64).into_pyobject(py)?;
        let r = lo.rich_compare(pos, CompareOp::Le)?;
        let inside = r.is_truthy()? && pos.rich_compare(366, CompareOp::Le)?.is_truthy()?;
        Ok(!inside)
    };
    const POS_MSG: &str = "bysetpos must be between 1 and 366, or between -366 and -1";
    if bysetpos.is_none() {
        slf.setattr("_bysetpos", none(py))?;
    } else if is_int(&bysetpos) {
        if bad_pos(&bysetpos)? {
            return Err(PyValueError::new_err(POS_MSG));
        }
        slf.setattr("_bysetpos", tuple_of(py, vec![bysetpos.clone()])?)?;
    } else {
        let t = builtin(py, "tuple")?.call1((&bysetpos,))?;
        slf.setattr("_bysetpos", &t)?;
        for pos in t.try_iter()? {
            if bad_pos(&pos?)? {
                return Err(PyValueError::new_err(POS_MSG));
            }
        }
    }
    let bp = slf.getattr("_bysetpos")?;
    if bp.is_truthy()? {
        orig.set_item("bysetpos", bp)?;
    }

    let mut bymonth = get(a, 8, py);
    let mut bymonthday = get(a, 9, py);
    let byyearday = get(a, 10, py);
    let byeaster = get(a, 11, py);
    let byweekno = get(a, 12, py);
    let mut byweekday = get(a, 13, py);
    let byhour = get(a, 14, py);
    let byminute = get(a, 15, py);
    let bysecond = get(a, 16, py);

    if byweekno.is_none()
        && byyearday.is_none()
        && bymonthday.is_none()
        && byweekday.is_none()
        && byeaster.is_none()
    {
        if cmp_i(&freq, CompareOp::Eq, YEARLY)? {
            if bymonth.is_none() {
                bymonth = dtstart.getattr("month")?;
                orig.set_item("bymonth", none(py))?;
            }
            bymonthday = dtstart.getattr("day")?;
            orig.set_item("bymonthday", none(py))?;
        } else if cmp_i(&freq, CompareOp::Eq, MONTHLY)? {
            bymonthday = dtstart.getattr("day")?;
            orig.set_item("bymonthday", none(py))?;
        } else if cmp_i(&freq, CompareOp::Eq, dateutil_port_core::rrule::WEEKLY)? {
            byweekday = dtstart.call_method0("weekday")?;
            orig.set_item("byweekday", none(py))?;
        }
    }

    // bymonth
    if bymonth.is_none() {
        slf.setattr("_bymonth", none(py))?;
    } else {
        if is_int(&bymonth) {
            bymonth = tuple_of(py, vec![bymonth.clone()])?;
        }
        let t = sorted_set_tuple(&bymonth)?;
        slf.setattr("_bymonth", &t)?;
        if !orig.contains("bymonth")? {
            orig.set_item("bymonth", t)?;
        }
    }

    // byyearday
    if byyearday.is_none() {
        slf.setattr("_byyearday", none(py))?;
    } else {
        let src = if is_int(&byyearday) {
            tuple_of(py, vec![byyearday.clone()])?
        } else {
            byyearday.clone()
        };
        let t = sorted_set_tuple(&src)?;
        slf.setattr("_byyearday", &t)?;
        orig.set_item("byyearday", t)?;
    }

    // byeaster
    if !byeaster.is_none() {
        let t = if is_int(&byeaster) {
            tuple_of(py, vec![byeaster.clone()])?
        } else {
            let s = builtin(py, "sorted")?.call1((&byeaster,))?;
            builtin(py, "tuple")?.call1((s,))?
        };
        slf.setattr("_byeaster", &t)?;
        orig.set_item("byeaster", t)?;
    } else {
        slf.setattr("_byeaster", none(py))?;
    }

    // bymonthday
    if bymonthday.is_none() {
        slf.setattr("_bymonthday", PyTuple::empty(py))?;
        slf.setattr("_bynmonthday", PyTuple::empty(py))?;
    } else {
        if is_int(&bymonthday) {
            bymonthday = tuple_of(py, vec![bymonthday.clone()])?;
        }
        let set = builtin(py, "set")?.call1((&bymonthday,))?;
        let mut pos: Vec<Obj<'py>> = Vec::new();
        for x in set.try_iter()? {
            let x = x?;
            if x.rich_compare(0, CompareOp::Gt)?.is_truthy()? {
                pos.push(x);
            }
        }
        let pos_t =
            builtin(py, "tuple")?.call1((builtin(py, "sorted")?.call1((tuple_of(py, pos)?,))?,))?;
        let mut neg: Vec<Obj<'py>> = Vec::new();
        for x in set.try_iter()? {
            let x = x?;
            if x.rich_compare(0, CompareOp::Lt)?.is_truthy()? {
                neg.push(x);
            }
        }
        let neg_t =
            builtin(py, "tuple")?.call1((builtin(py, "sorted")?.call1((tuple_of(py, neg)?,))?,))?;
        slf.setattr("_bymonthday", &pos_t)?;
        slf.setattr("_bynmonthday", &neg_t)?;
        if !orig.contains("bymonthday")? {
            let all: Vec<Obj<'py>> = pos_t
                .try_iter()?
                .chain(neg_t.try_iter()?)
                .collect::<PyResult<_>>()?;
            orig.set_item("bymonthday", tuple_of(py, all)?)?;
        }
    }

    // byweekno
    if byweekno.is_none() {
        slf.setattr("_byweekno", none(py))?;
    } else {
        let src = if is_int(&byweekno) {
            tuple_of(py, vec![byweekno.clone()])?
        } else {
            byweekno.clone()
        };
        let t = sorted_set_tuple(&src)?;
        slf.setattr("_byweekno", &t)?;
        orig.set_item("byweekno", t)?;
    }

    // byweekday / bynweekday
    if byweekday.is_none() {
        slf.setattr("_byweekday", none(py))?;
        slf.setattr("_bynweekday", none(py))?;
    } else {
        let has_n = match byweekday.getattr("n") {
            Ok(_) => true,
            Err(e) if e.is_instance_of::<pyo3::exceptions::PyAttributeError>(py) => false,
            Err(e) => return Err(e),
        };
        if is_int(&byweekday) || has_n {
            byweekday = tuple_of(py, vec![byweekday.clone()])?;
        }
        let set1 = PySet::empty(py)?;
        let set2 = PySet::empty(py)?;
        for wday in byweekday.try_iter()? {
            let wday = wday?;
            if is_int(&wday) {
                set1.add(&wday)?;
            } else if !wday.getattr("n")?.is_truthy()? || cmp_i(&freq, CompareOp::Gt, MONTHLY)? {
                set1.add(wday.getattr("weekday")?)?;
            } else {
                let pair = tuple_of(py, vec![wday.getattr("weekday")?, wday.getattr("n")?])?;
                set2.add(pair)?;
            }
        }
        let mut byw: Obj<'py> = set1.into_any();
        let mut bynw: Obj<'py> = set2.into_any();
        if !byw.is_truthy()? {
            byw = none(py);
        } else if !bynw.is_truthy()? {
            bynw = none(py);
        }
        let wd = weekday_cls(py)?;
        let mut orig_byw: Vec<Obj<'py>> = Vec::new();
        if !byw.is_none() {
            byw = builtin(py, "tuple")?.call1((builtin(py, "sorted")?.call1((&byw,))?,))?;
            for x in byw.try_iter()? {
                orig_byw.push(wd.call1((x?,))?);
            }
        }
        let mut orig_bynw: Vec<Obj<'py>> = Vec::new();
        if !bynw.is_none() {
            bynw = builtin(py, "tuple")?.call1((builtin(py, "sorted")?.call1((&bynw,))?,))?;
            for x in bynw.try_iter()? {
                let x = x?;
                orig_bynw.push(wd.call1(x.cast::<PyTuple>()?.clone())?);
            }
        }
        slf.setattr("_byweekday", &byw)?;
        slf.setattr("_bynweekday", &bynw)?;
        if !orig.contains("byweekday")? {
            orig_byw.extend(orig_bynw);
            orig.set_item("byweekday", tuple_of(py, orig_byw)?)?;
        }
    }

    // byhour
    let start_of = |name: &str| dtstart.getattr(name);
    if byhour.is_none() {
        if cmp_i(&freq, CompareOp::Lt, HOURLY)? {
            let s = PySet::empty(py)?;
            s.add(start_of("hour")?)?;
            slf.setattr("_byhour", s)?;
        } else {
            slf.setattr("_byhour", none(py))?;
        }
    } else {
        let src = if is_int(&byhour) {
            tuple_of(py, vec![byhour.clone()])?
        } else {
            byhour.clone()
        };
        let set = if cmp_i(&freq, CompareOp::Eq, HOURLY)? {
            construct_byset(py, &interval, &start_of("hour")?, &src, 24)?
        } else {
            builtin(py, "set")?.call1((&src,))?
        };
        let t = sorted_tuple(&set)?;
        slf.setattr("_byhour", &t)?;
        orig.set_item("byhour", t)?;
    }

    // byminute
    if byminute.is_none() {
        if cmp_i(&freq, CompareOp::Lt, MINUTELY)? {
            let s = PySet::empty(py)?;
            s.add(start_of("minute")?)?;
            slf.setattr("_byminute", s)?;
        } else {
            slf.setattr("_byminute", none(py))?;
        }
    } else {
        let src = if is_int(&byminute) {
            tuple_of(py, vec![byminute.clone()])?
        } else {
            byminute.clone()
        };
        let set = if cmp_i(&freq, CompareOp::Eq, MINUTELY)? {
            construct_byset(py, &interval, &start_of("minute")?, &src, 60)?
        } else {
            builtin(py, "set")?.call1((&src,))?
        };
        let t = sorted_tuple(&set)?;
        slf.setattr("_byminute", &t)?;
        orig.set_item("byminute", t)?;
    }

    // bysecond
    if bysecond.is_none() {
        if cmp_i(&freq, CompareOp::Lt, SECONDLY)? {
            slf.setattr("_bysecond", tuple_of(py, vec![start_of("second")?])?)?;
        } else {
            slf.setattr("_bysecond", none(py))?;
        }
    } else {
        let src = if is_int(&bysecond) {
            tuple_of(py, vec![bysecond.clone()])?
        } else {
            bysecond.clone()
        };
        let mut set = builtin(py, "set")?.call1((&src,))?;
        if cmp_i(&freq, CompareOp::Eq, SECONDLY)? {
            set = construct_byset(py, &interval, &start_of("second")?, &src, 60)?;
        }
        let t = sorted_tuple(&set)?;
        slf.setattr("_bysecond", &t)?;
        orig.set_item("bysecond", t)?;
    }

    // timeset
    if cmp_i(&slf.getattr("_freq")?, CompareOp::Ge, HOURLY)? {
        slf.setattr("_timeset", none(py))?;
    } else {
        let time_cls = dt_attr(py, "time")?;
        let tz = slf.getattr("_tzinfo")?;
        let mut times: Vec<Obj<'py>> = Vec::new();
        for hour in slf.getattr("_byhour")?.try_iter()? {
            let hour = hour?;
            for minute in slf.getattr("_byminute")?.try_iter()? {
                let minute = minute?;
                for second in slf.getattr("_bysecond")?.try_iter()? {
                    let kw = PyDict::new(py);
                    kw.set_item("tzinfo", &tz)?;
                    times.push(time_cls.call((&hour, &minute, second?), Some(&kw))?);
                }
            }
        }
        let list = PyList::new(py, times)?;
        list.sort()?;
        slf.setattr("_timeset", builtin(py, "tuple")?.call1((list,))?)?;
    }
    Ok(none(py))
}

fn sorted_tuple<'py>(set: &Obj<'py>) -> PyResult<Obj<'py>> {
    let py = set.py();
    builtin(py, "tuple")?.call1((builtin(py, "sorted")?.call1((set,))?,))
}

fn rrule_str<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    let mut output: Vec<Obj<'py>> = Vec::new();
    let dtstart = slf.getattr("_dtstart")?;
    if dtstart.is_truthy()? {
        output.push(dtstart.call_method1("strftime", ("DTSTART:%Y%m%dT%H%M%S",))?);
        let tt = dtstart.call_method0("timetuple")?;
        sl(&tt, 3, 6)?;
    }
    let freq = slf.getattr("_freq")?;
    let names = PyList::new(py, FREQNAMES)?;
    let mut parts: Vec<Obj<'py>> = vec![string(py, "FREQ=").add(names.as_any().get_item(&freq)?)?];
    let interval = slf.getattr("_interval")?;
    if interval.rich_compare(1, CompareOp::Ne)?.is_truthy()? {
        parts.push(string(py, "INTERVAL=").add(interval.str()?)?);
    }
    let wkst = slf.getattr("_wkst")?;
    if wkst.is_truthy()? {
        let r = weekday_cls(py)?.call1((&wkst,))?.repr()?;
        parts.push(string(py, "WKST=").add(sl(r.as_any(), 0, 2)?)?);
    }
    let count = slf.getattr("_count")?;
    if !count.is_none() {
        parts.push(string(py, "COUNT=").add(count.str()?)?);
    }
    let until = slf.getattr("_until")?;
    if until.is_truthy()? {
        parts.push(until.call_method1("strftime", ("UNTIL=%Y%m%dT%H%M%S",))?);
    }
    let orig_rule = slf.getattr("_original_rule")?;
    let original_rule: Obj<'py>;
    let byw = orig_rule.call_method1("get", ("byweekday",))?;
    if !byw.is_none() {
        let od = builtin(py, "dict")?.call1((&orig_rule,))?;
        let mut strs: Vec<Obj<'py>> = Vec::new();
        for wday in od.get_item("byweekday")?.try_iter()? {
            let wday = wday?;
            if wday.getattr("n")?.is_truthy()? {
                let kw = PyDict::new(py);
                kw.set_item("n", wday.getattr("n")?)?;
                kw.set_item("wday", sl(wday.repr()?.as_any(), 0, 2)?)?;
                strs.push(string(py, "{n:+d}{wday}").call_method("format", (), Some(&kw))?);
            } else {
                strs.push(wday.repr()?.into_any());
            }
        }
        od.set_item("byweekday", PyList::new(py, strs)?)?;
        original_rule = od;
    } else {
        original_rule = orig_rule;
    }
    for (name, key) in [
        ("BYSETPOS", "bysetpos"),
        ("BYMONTH", "bymonth"),
        ("BYMONTHDAY", "bymonthday"),
        ("BYYEARDAY", "byyearday"),
        ("BYWEEKNO", "byweekno"),
        ("BYDAY", "byweekday"),
        ("BYHOUR", "byhour"),
        ("BYMINUTE", "byminute"),
        ("BYSECOND", "bysecond"),
        ("BYEASTER", "byeaster"),
    ] {
        let value = original_rule.call_method1("get", (key,))?;
        if value.is_truthy()? {
            let mut strs: Vec<Obj<'py>> = Vec::new();
            for x in value.try_iter()? {
                strs.push(x?.str()?.into_any());
            }
            let joined = string(py, ",").call_method1("join", (PyList::new(py, strs)?,))?;
            parts.push(string(py, &format!("{name}=")).add(joined)?);
        }
    }
    let joined = string(py, ";").call_method1("join", (PyList::new(py, parts)?,))?;
    output.push(string(py, "RRULE:").add(joined)?);
    string(py, "\n").call_method1("join", (PyList::new(py, output)?,))
}

fn rrule_iter<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    Ok(Bound::new(py, Gen::rrule(v(a, 0)?.clone().unbind()))?.into_any())
}

fn rrule_replace<'py>(
    args: &Bound<'py, PyTuple>,
    kwargs: Option<&Bound<'py, PyDict>>,
) -> PyResult<Obj<'py>> {
    let py = args.py();
    let vals = bind("rrule.replace", &["self"], 1, args, None)?;
    let slf = v(&vals, 0)?;
    let nk = PyDict::new(py);
    nk.set_item("interval", slf.getattr("_interval")?)?;
    nk.set_item("count", slf.getattr("_count")?)?;
    nk.set_item("dtstart", slf.getattr("_dtstart")?)?;
    nk.set_item("freq", slf.getattr("_freq")?)?;
    nk.set_item("until", slf.getattr("_until")?)?;
    nk.set_item("wkst", slf.getattr("_wkst")?)?;
    nk.set_item("cache", !slf.getattr("_cache")?.is_none())?;
    nk.call_method1("update", (slf.getattr("_original_rule")?,))?;
    if let Some(k) = kwargs {
        nk.call_method1("update", (k,))?;
    }
    rrule_cls(py)?.call((), Some(&nk))
}

// ---------------------------------------------------------------------------
// rruleset
// ---------------------------------------------------------------------------

fn set_init<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    let cache = opt(a, 1).cloned().unwrap_or_else(|| bool_obj(py, false));
    classes(py)?
        .rrulebase
        .bind(py)
        .getattr("__init__")?
        .call1((slf, cache))?;
    slf.setattr("_rrule", PyList::empty(py))?;
    slf.setattr("_rdate", PyList::empty(py))?;
    slf.setattr("_exrule", PyList::empty(py))?;
    slf.setattr("_exdate", PyList::empty(py))?;
    Ok(none(py))
}

fn set_append<'py>(slf: &Obj<'py>, attr: &str, val: &Obj<'py>) -> PyResult<()> {
    slf.getattr(attr)?.call_method1("append", (val,))?;
    slf.call_method0("_invalidate_cache")?;
    Ok(())
}

fn set_rrule<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    set_append(v(a, 0)?, "_rrule", v(a, 1)?)?;
    Ok(none(py))
}

fn set_rdate<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    set_append(v(a, 0)?, "_rdate", v(a, 1)?)?;
    Ok(none(py))
}

fn set_exrule<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    set_append(v(a, 0)?, "_exrule", v(a, 1)?)?;
    Ok(none(py))
}

fn set_exdate<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    set_append(v(a, 0)?, "_exdate", v(a, 1)?)?;
    Ok(none(py))
}

fn set_iter<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    Ok(Bound::new(py, Gen::set(v(a, 0)?.clone().unbind()))?.into_any())
}

// ---------------------------------------------------------------------------
// Module
// ---------------------------------------------------------------------------

fn tuple_ints<'py>(py: Python<'py>, v: &[i64]) -> PyResult<Obj<'py>> {
    tuple_of(py, v.iter().map(|n| int(py, *n)).collect())
}

fn mask_tables<'py>(py: Python<'py>, module: &Bound<'py, PyModule>) -> PyResult<()> {
    const DAYS: [i64; 12] = [31, 29, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let (mut m366, mut md366, mut nmd366) = (Vec::new(), Vec::new(), Vec::new());
    for (i, d) in DAYS.iter().enumerate() {
        for k in 1..=*d {
            m366.push(i as i64 + 1);
            md366.push(k);
            nmd366.push(k - d - 1);
        }
    }
    for k in 0..7 {
        m366.push(1);
        md366.push(k + 1);
        nmd366.push(-31 + k);
    }
    let mut m365 = m366.clone();
    let mut md365 = md366.clone();
    let mut nmd365 = nmd366.clone();
    m365.remove(59);
    md365.remove(59);
    nmd365.remove(31);
    module.add("M366MASK", tuple_ints(py, &m366)?)?;
    module.add("M365MASK", tuple_ints(py, &m365)?)?;
    module.add("MDAY366MASK", tuple_ints(py, &md366)?)?;
    module.add("MDAY365MASK", tuple_ints(py, &md365)?)?;
    module.add("NMDAY366MASK", tuple_ints(py, &nmd366)?)?;
    module.add("NMDAY365MASK", PyList::new(py, nmd365)?)?;
    module.add(
        "M366RANGE",
        tuple_ints(
            py,
            &[0, 31, 60, 91, 121, 152, 182, 213, 244, 274, 305, 335, 366],
        )?,
    )?;
    module.add(
        "M365RANGE",
        tuple_ints(
            py,
            &[0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334, 365],
        )?,
    )?;
    let wd: Vec<i64> = (0..385).map(|i| i % 7).collect();
    module.add("WDAYMASK", PyList::new(py, wd)?)?;
    Ok(())
}

fn build_weekday<'py>(py: Python<'py>, base: Obj<'py>) -> PyResult<Obj<'py>> {
    let ns = Ns::new(
        py,
        MOD,
        "\n    This version of weekday does not allow n = 0.\n    ",
    )?;
    ns.method(
        "__init__",
        "weekday.__init__",
        &["self", "wkday", "n"],
        2,
        |py, a| {
            let slf = v(a, 0)?;
            let n = get(a, 2, py);
            if n.rich_compare(0, CompareOp::Eq)?.is_truthy()? {
                return Err(PyValueError::new_err("Can't create weekday with n==0"));
            }
            let wb = py.get_type::<super::relativedelta::Weekday>();
            wb.getattr("__init__")?.call1((slf, v(a, 1)?, n))?;
            Ok(none(py))
        },
    )?;
    ns.build("weekday", &[base], None)
}

fn build_classes<'py>(py: Python<'py>, module: &Bound<'py, PyModule>) -> PyResult<()> {
    // rrulebase
    let ns = Ns::new(py, MOD, "")?;
    ns.method(
        "__init__",
        "rrulebase.__init__",
        &["self", "cache"],
        1,
        base_init,
    )?;
    ns.method(
        "__reduce_ex__",
        "rrulebase.__reduce_ex__",
        &["self", "protocol"],
        2,
        base_reduce_ex,
    )?;
    ns.method(
        "__setstate__",
        "rrulebase.__setstate__",
        &["self", "state"],
        2,
        base_setstate,
    )?;
    ns.method("__iter__", "rrulebase.__iter__", &["self"], 1, base_iter)?;
    ns.method(
        "_invalidate_cache",
        "rrulebase._invalidate_cache",
        &["self"],
        1,
        base_invalidate,
    )?;
    ns.method(
        "_iter_cached",
        "rrulebase._iter_cached",
        &["self"],
        1,
        base_iter_cached,
    )?;
    ns.method(
        "__getitem__",
        "rrulebase.__getitem__",
        &["self", "item"],
        2,
        base_getitem,
    )?;
    ns.method(
        "__contains__",
        "rrulebase.__contains__",
        &["self", "item"],
        2,
        base_contains,
    )?;
    ns.method("count", "rrulebase.count", &["self"], 1, base_count)?;
    ns.method(
        "before",
        "rrulebase.before",
        &["self", "dt", "inc"],
        2,
        base_before,
    )?;
    ns.method(
        "after",
        "rrulebase.after",
        &["self", "dt", "inc"],
        2,
        base_after,
    )?;
    ns.method(
        "xafter",
        "rrulebase.xafter",
        &["self", "dt", "count", "inc"],
        2,
        base_xafter,
    )?;
    ns.method(
        "between",
        "rrulebase.between",
        &["self", "after", "before", "inc", "count"],
        3,
        base_between,
    )?;
    let rrulebase = ns.build("rrulebase", &[], None)?;

    // rrule
    let ns = Ns::new(py, MOD, RRULE_DOC)?;
    ns.method("__init__", "rrule.__init__", RRULE_PARAMS, 2, rrule_init)?;
    ns.method("__str__", "rrule.__str__", &["self"], 1, rrule_str)?;
    ns.method("_iter", "rrule._iter", &["self"], 1, rrule_iter)?;
    let replace = PyCFunction::new_closure(
        py,
        None,
        None,
        |args: &Bound<'_, PyTuple>, kwargs: Option<&Bound<'_, PyDict>>| -> PyResult<Py<PyAny>> {
            Ok(rrule_replace(args, kwargs)?.unbind())
        },
    )?;
    ns.set("replace", method_from(py, replace.into_any())?)?;
    let rrule = ns.build("rrule", std::slice::from_ref(&rrulebase), None)?;

    // rruleset
    let ns = Ns::new(
        py,
        MOD,
        " The rruleset type allows more complex recurrence setups, mixing\n    multiple rules, dates, exclusion rules, and exclusion dates. The type\n    constructor takes the following keyword arguments:\n\n    :param cache: If True, caching of results will be enabled, improving\n                  performance of multiple queries considerably. ",
    )?;
    ns.method(
        "__init__",
        "rruleset.__init__",
        &["self", "cache"],
        1,
        set_init,
    )?;
    ns.method("rrule", "rruleset.rrule", &["self", "rrule"], 2, set_rrule)?;
    ns.method("rdate", "rruleset.rdate", &["self", "rdate"], 2, set_rdate)?;
    ns.method(
        "exrule",
        "rruleset.exrule",
        &["self", "exrule"],
        2,
        set_exrule,
    )?;
    ns.method(
        "exdate",
        "rruleset.exdate",
        &["self", "exdate"],
        2,
        set_exdate,
    )?;
    ns.method("_iter", "rruleset._iter", &["self"], 1, set_iter)?;
    let rruleset = ns.build("rruleset", std::slice::from_ref(&rrulebase), None)?;

    let wbase = py.get_type::<super::relativedelta::Weekday>().into_any();
    let weekday = build_weekday(py, wbase.clone())?;
    let _ = CLASSES.set(
        py,
        Classes {
            rrulebase: rrulebase.clone().unbind(),
            rrule: rrule.clone().unbind(),
            rruleset: rruleset.clone().unbind(),
            weekday: weekday.clone().unbind(),
            module: module.clone().unbind(),
        },
    );
    module.add("rrulebase", rrulebase)?;
    module.add("rrule", rrule)?;
    module.add("rruleset", rruleset)?;
    module.add("weekday", &weekday)?;
    module.add("weekdaybase", wbase)?;
    Ok(())
}

const RRULE_DOC: &str = "\n    That's the base of the rrule operation. It accepts all the keywords\n    defined in the RFC as its constructor parameters (except byday,\n    which was renamed to byweekday) and more. The constructor prototype is::\n\n            rrule(freq)\n\n    Where freq must be one of YEARLY, MONTHLY, WEEKLY, DAILY, HOURLY, MINUTELY,\n    or SECONDLY.\n";

/// Add this task's classes, functions and constants to its module.
pub fn populate(module: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = module.py();
    py.get_type::<Lock>().setattr("__module__", "_thread")?;
    py.get_type::<Gen>().setattr("__module__", "builtins")?;
    build_classes(py, module)?;
    for (i, n) in FREQNAMES.iter().enumerate() {
        module.add(*n, i as i64)?;
    }
    module.add("FREQNAMES", PyList::new(py, FREQNAMES)?)?;
    mask_tables(py, module)?;
    let wd = weekday_cls(py)?;
    let mut all: Vec<Obj<'_>> = Vec::new();
    for (i, n) in ["MO", "TU", "WE", "TH", "FR", "SA", "SU"]
        .iter()
        .enumerate()
    {
        let w = wd.call1((i as i64,))?;
        module.add(*n, &w)?;
        all.push(w);
    }
    module.add("weekdays", tuple_of(py, all)?)?;
    module.add("easter", py.None())?;
    module.add("parser", py.None())?;
    rrulestr::populate(module)?;
    module.add(
        "__all__",
        vec![
            "rrule", "rruleset", "rrulestr", "YEARLY", "MONTHLY", "WEEKLY", "DAILY", "HOURLY",
            "MINUTELY", "SECONDLY", "MO", "TU", "WE", "TH", "FR", "SA", "SU",
        ],
    )?;
    Ok(())
}

/// Add `tzical` to `dateutil.tz` and `dateutil.tz.tz` (called from `tz_parser::populate`).
pub fn populate_tz(tz: &Bound<'_, PyModule>, tz_tz: &Bound<'_, PyModule>) -> PyResult<()> {
    let _ = GETTZ.set(tz.py(), tz.getattr("gettz")?.unbind());
    tzical::populate(tz, tz_tz)
}
