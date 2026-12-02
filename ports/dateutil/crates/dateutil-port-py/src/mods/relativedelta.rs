//! Python bindings for the `relativedelta` task.
//!
//! Attribute values are arbitrary Python numbers (ints, floats, Decimals...), so the
//! arithmetic runs on Python objects; only integer fast paths use the core crate.

use super::tz_core::{Body, Vals};
use dateutil_port_core::relativedelta::{is_leap, month_length, sign};
use pyo3::exceptions::{PyAssertionError, PyIndexError, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::{PyDict, PyInt, PyList, PyString, PyTuple};

type Obj<'py> = Bound<'py, PyAny>;

static MAKER: PyOnceLock<Py<PyAny>> = PyOnceLock::new();
static WEEKDAYS: PyOnceLock<Py<PyTuple>> = PyOnceLock::new();

/// `dateutil._common.weekday`.
#[pyclass(name = "weekday", module = "dateutil._common", subclass)]
pub struct Weekday {
    #[pyo3(get, set)]
    weekday: Py<PyAny>,
    #[pyo3(get, set)]
    n: Py<PyAny>,
}

#[pymethods]
impl Weekday {
    #[new]
    #[pyo3(signature = (*_args, **_kwargs))]
    fn new(
        py: Python<'_>,
        _args: &Bound<'_, PyTuple>,
        _kwargs: Option<&Bound<'_, PyDict>>,
    ) -> Self {
        Self {
            weekday: py.None(),
            n: py.None(),
        }
    }

    #[pyo3(signature = (weekday, n=None))]
    fn __init__(&mut self, weekday: Py<PyAny>, n: Option<Py<PyAny>>, py: Python<'_>) {
        self.weekday = weekday;
        self.n = n.unwrap_or_else(|| py.None());
    }

    #[pyo3(signature = (*args, **kwargs))]
    fn __call__(
        slf: &Bound<'_, Self>,
        args: &Bound<'_, PyTuple>,
        kwargs: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<Py<PyAny>> {
        let py = slf.py();
        let mut given: Option<Obj<'_>> = args.get_item(0).ok();
        if args.len() > 1 {
            return Err(PyTypeError::new_err(format!(
                "weekday.__call__() takes 2 positional arguments but {} were given",
                args.len() + 1
            )));
        }
        if let Some(kw) = kwargs {
            for (k, v) in kw.iter() {
                if k.eq("n")? {
                    if given.is_some() {
                        return Err(PyTypeError::new_err(
                            "weekday.__call__() got multiple values for argument 'n'",
                        ));
                    }
                    given = Some(v);
                } else {
                    return Err(PyTypeError::new_err(format!(
                        "weekday.__call__() got an unexpected keyword argument '{}'",
                        k.str()?
                    )));
                }
            }
        }
        let Some(n) = given else {
            return Err(PyTypeError::new_err(
                "weekday.__call__() missing 1 required positional argument: 'n'",
            ));
        };
        let n = &n;
        let (w, cur) = {
            let b = slf.borrow();
            (b.weekday.clone_ref(py), b.n.clone_ref(py))
        };
        if n.eq(cur.bind(py))? {
            Ok(slf.clone().into_any().unbind())
        } else {
            Ok(slf.get_type().call1((w, n))?.unbind())
        }
    }

    fn __richcmp__(
        slf: &Bound<'_, Self>,
        other: &Obj<'_>,
        op: pyo3::basic::CompareOp,
    ) -> PyResult<Py<PyAny>> {
        use pyo3::basic::CompareOp;
        let py = slf.py();
        let eq = match op {
            CompareOp::Eq | CompareOp::Ne => weekday_eq(slf, other)?,
            _ => return Ok(py.NotImplemented()),
        };
        Ok(
            pyo3::types::PyBool::new(py, eq == matches!(op, CompareOp::Eq))
                .to_owned()
                .into_any()
                .unbind(),
        )
    }

    fn __hash__(slf: &Bound<'_, Self>) -> PyResult<isize> {
        let py = slf.py();
        let (w, n) = {
            let b = slf.borrow();
            (b.weekday.clone_ref(py), b.n.clone_ref(py))
        };
        PyTuple::new(py, [w, n])?.hash()
    }

    fn __repr__(slf: &Bound<'_, Self>) -> PyResult<String> {
        let py = slf.py();
        let (w, n) = {
            let b = slf.borrow();
            (b.weekday.clone_ref(py), b.n.clone_ref(py))
        };
        let names = PyTuple::new(py, ["MO", "TU", "WE", "TH", "FR", "SA", "SU"])?;
        let s = names.as_any().get_item(w.bind(py))?;
        if !n.bind(py).is_truthy()? {
            return s.extract();
        }
        PyString::new(py, "%s(%+d)")
            .call_method1("__mod__", ((s, n),))?
            .extract()
    }

    fn __reduce__(slf: &Bound<'_, Self>) -> PyResult<Py<PyAny>> {
        let py = slf.py();
        let (w, n) = {
            let b = slf.borrow();
            (b.weekday.clone_ref(py), b.n.clone_ref(py))
        };
        Ok((MAKER.get(py), (w, n))
            .into_pyobject(py)?
            .into_any()
            .unbind())
    }
}

fn weekday_eq(slf: &Bound<'_, Weekday>, other: &Obj<'_>) -> PyResult<bool> {
    let py = slf.py();
    let (w, n) = {
        let b = slf.borrow();
        (b.weekday.clone_ref(py), b.n.clone_ref(py))
    };
    let r = (|| -> PyResult<bool> {
        Ok(!(w.bind(py).ne(other.getattr("weekday")?)? || n.bind(py).ne(other.getattr("n")?)?))
    })();
    match r {
        Err(e) if e.is_instance_of::<pyo3::exceptions::PyAttributeError>(py) => Ok(false),
        other => other,
    }
}

/// Wrapper distinguishing "argument omitted" (default `0`) from an explicit value.
pub struct ZeroDefault(Option<Py<PyAny>>);

impl<'a, 'py> FromPyObject<'a, 'py> for ZeroDefault {
    type Error = PyErr;
    fn extract(obj: Borrowed<'a, 'py, PyAny>) -> Result<Self, Self::Error> {
        Ok(Self(Some(obj.to_owned().unbind())))
    }
}

impl ZeroDefault {
    fn get(self, py: Python<'_>) -> Obj<'_> {
        match self.0 {
            Some(o) => o.into_bound(py),
            None => 0i32
                .into_pyobject(py)
                .map(Bound::into_any)
                .unwrap_or_else(|e| match e {}),
        }
    }
}

const FIELDS: [&str; 16] = [
    "years",
    "months",
    "days",
    "leapdays",
    "hours",
    "minutes",
    "seconds",
    "microseconds",
    "year",
    "month",
    "day",
    "weekday",
    "hour",
    "minute",
    "second",
    "microsecond",
];

/// `relativedelta`.
#[pyclass(
    name = "relativedelta",
    module = "dateutil.relativedelta",
    subclass,
    dict,
    weakref
)]
pub struct RelativeDelta {
    #[pyo3(get, set)]
    years: Py<PyAny>,
    #[pyo3(get, set)]
    months: Py<PyAny>,
    #[pyo3(get, set)]
    days: Py<PyAny>,
    #[pyo3(get, set)]
    leapdays: Py<PyAny>,
    #[pyo3(get, set)]
    hours: Py<PyAny>,
    #[pyo3(get, set)]
    minutes: Py<PyAny>,
    #[pyo3(get, set)]
    seconds: Py<PyAny>,
    #[pyo3(get, set)]
    microseconds: Py<PyAny>,
    #[pyo3(get, set)]
    year: Py<PyAny>,
    #[pyo3(get, set)]
    month: Py<PyAny>,
    #[pyo3(get, set)]
    day: Py<PyAny>,
    #[pyo3(get, set)]
    weekday: Py<PyAny>,
    #[pyo3(get, set)]
    hour: Py<PyAny>,
    #[pyo3(get, set)]
    minute: Py<PyAny>,
    #[pyo3(get, set)]
    second: Py<PyAny>,
    #[pyo3(get, set)]
    microsecond: Py<PyAny>,
    #[pyo3(get, set, name = "_has_time")]
    has_time: Py<PyAny>,
}

// ---- Python-number helpers -------------------------------------------------

fn builtin<'py>(py: Python<'py>, name: &str) -> PyResult<Obj<'py>> {
    py.import("builtins")?.getattr(name)
}

fn to_int<'py>(py: Python<'py>, x: &Obj<'py>) -> PyResult<Obj<'py>> {
    py.get_type::<PyInt>().call1((x,))
}

/// `_sign(x)`: `int(copysign(1, x))`.
fn py_sign<'py>(py: Python<'py>, x: &Obj<'py>) -> PyResult<Obj<'py>> {
    let f: f64 = x.extract()?;
    Ok(sign(f).into_pyobject(py)?.into_any())
}

fn divmod<'py>(py: Python<'py>, a: &Obj<'py>, b: i64) -> PyResult<(Obj<'py>, Obj<'py>)> {
    let t = builtin(py, "divmod")?.call1((a, b))?;
    Ok((t.get_item(0)?, t.get_item(1)?))
}

fn is_none(o: &Obj<'_>) -> bool {
    o.is_none()
}

fn or_<'py>(a: Obj<'py>, b: impl FnOnce() -> PyResult<Obj<'py>>) -> PyResult<Obj<'py>> {
    if a.is_truthy()? {
        Ok(a)
    } else {
        b()
    }
}

/// `a if a is not None else b`.
fn some_or<'py>(a: Obj<'py>, b: impl FnOnce() -> PyResult<Obj<'py>>) -> PyResult<Obj<'py>> {
    if is_none(&a) {
        b()
    } else {
        Ok(a)
    }
}

fn carry(slf: &Obj<'_>, field: &str, limit: i64, modulus: i64, up: &str) -> PyResult<()> {
    let py = slf.py();
    let v = slf.getattr(field)?;
    if v.abs()?.gt(limit)? {
        let s = py_sign(py, &v)?;
        let (div, m) = divmod(py, &v.mul(&s)?, modulus)?;
        slf.setattr(field, m.mul(&s)?)?;
        let u = slf.getattr(up)?;
        slf.setattr(up, u.add(div.mul(&s)?)?)?;
    }
    Ok(())
}

fn fix(slf: &Obj<'_>) -> PyResult<()> {
    carry(slf, "microseconds", 999_999, 1_000_000, "seconds")?;
    carry(slf, "seconds", 59, 60, "minutes")?;
    carry(slf, "minutes", 59, 60, "hours")?;
    carry(slf, "hours", 23, 24, "days")?;
    carry(slf, "months", 11, 12, "years")?;
    let mut has_time = false;
    for f in ["hours", "minutes", "seconds", "microseconds"] {
        if slf.getattr(f)?.is_truthy()? {
            has_time = true;
            break;
        }
    }
    if !has_time {
        for f in ["hour", "minute", "second", "microsecond"] {
            if !is_none(&slf.getattr(f)?) {
                has_time = true;
                break;
            }
        }
    }
    slf.setattr("_has_time", i32::from(has_time))
}

fn set_months(slf: &Obj<'_>, months: &Obj<'_>) -> PyResult<()> {
    let py = slf.py();
    slf.setattr("months", months)?;
    let months = slf.getattr("months")?;
    if months.abs()?.gt(11)? {
        let s = py_sign(py, &months)?;
        let (div, m) = divmod(py, &months.mul(&s)?, 12)?;
        slf.setattr("months", m.mul(&s)?)?;
        slf.setattr("years", div.mul(&s)?)?;
    } else {
        slf.setattr("years", 0)?;
    }
    Ok(())
}

fn month_len<'py>(py: Python<'py>, year: &Obj<'py>, month: &Obj<'py>) -> PyResult<Obj<'py>> {
    if year.is_exact_instance_of::<PyInt>() && month.is_exact_instance_of::<PyInt>() {
        if let (Ok(y), Ok(m)) = (year.extract::<i64>(), month.extract::<i64>()) {
            if let Some(n) = month_length(y, m) {
                return Ok(n.into_pyobject(py)?.into_any());
            }
        }
    }
    month_len_generic(py, year, month)
}

static ILLEGAL_MONTH: PyOnceLock<Py<PyAny>> = PyOnceLock::new();

/// `calendar.IllegalMonthError(month)` as a ready-to-raise error.
pub(crate) fn illegal_month_error(py: Python<'_>, month: &Obj<'_>) -> PyResult<PyErr> {
    let cls = ILLEGAL_MONTH.get_or_try_init(py, || -> PyResult<Py<PyAny>> {
        let b = py.import("builtins")?;
        let ns = PyDict::new(py);
        ns.set_item("__module__", "calendar")?;
        ns.set_item(
            "__str__",
            super::tz_core::method(
                py,
                "IllegalMonthError.__str__",
                &["self"],
                1,
                illegal_month_str,
            )?,
        )?;
        let bases = PyTuple::new(py, [b.getattr("ValueError")?, b.getattr("IndexError")?])?;
        Ok(b.getattr("type")?
            .call1(("IllegalMonthError", bases, ns))?
            .unbind())
    })?;
    let inst = cls.bind(py).call1((month,))?;
    inst.setattr("month", month)?;
    Ok(PyErr::from_value(inst))
}

fn illegal_month_str<'py>(_py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = a
        .first()
        .and_then(|o| o.clone())
        .ok_or_else(|| PyTypeError::new_err("missing argument"))?;
    let month = slf.getattr("month")?;
    Ok(PyString::new(
        slf.py(),
        &format!("bad month number {}; must be 1-12", month.repr()?),
    )
    .into_any())
}

/// `calendar.monthrange(year, month)[1]` for arbitrary objects.
fn month_len_generic<'py>(
    py: Python<'py>,
    year: &Obj<'py>,
    month: &Obj<'py>,
) -> PyResult<Obj<'py>> {
    if !(month.ge(1)? && month.le(12)?) {
        return Err(illegal_month_error(py, month)?);
    }
    let y = if year.ge(1)? && year.le(9999)? {
        year.clone()
    } else {
        year.rem(400)?.add(2000)?
    };
    py.import("datetime")?
        .getattr("date")?
        .call1((y, month, 1))?;
    const MDAYS: [i64; 13] = [0, 31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let list = PyList::new(py, MDAYS)?;
    let n = list.as_any().get_item(month)?;
    if month.eq(2)? && py_isleap(year)? {
        return n.add(1);
    }
    Ok(n)
}

fn py_isleap(year: &Obj<'_>) -> PyResult<bool> {
    if year.is_exact_instance_of::<PyInt>() {
        if let Ok(y) = year.extract::<i64>() {
            return Ok(is_leap(y));
        }
    }
    if !year.rem(4)?.eq(0)? {
        return Ok(false);
    }
    Ok(year.rem(100)?.ne(0)? || year.rem(400)?.eq(0)?)
}

fn new_like<'py>(slf: &Obj<'py>, kw: Vec<(&str, Obj<'py>)>) -> PyResult<Obj<'py>> {
    let d = PyDict::new(slf.py());
    for (k, v) in kw {
        d.set_item(k, v)?;
    }
    slf.getattr("__class__")?.call((), Some(&d))
}

/// Keyword arguments carrying `slf`'s absolute fields (and leapdays).
fn absolute_kw<'py>(slf: &Obj<'py>) -> PyResult<Vec<(&'static str, Obj<'py>)>> {
    let mut v = Vec::new();
    for f in [
        "leapdays",
        "year",
        "month",
        "day",
        "weekday",
        "hour",
        "minute",
        "second",
        "microsecond",
    ] {
        v.push((f, slf.getattr(f)?));
    }
    Ok(v)
}

fn timedelta<'py>(py: Python<'py>, kw: &[(&str, &Obj<'py>)]) -> PyResult<Obj<'py>> {
    let d = PyDict::new(py);
    for (k, v) in kw {
        d.set_item(k, v)?;
    }
    py.import("datetime")?
        .getattr("timedelta")?
        .call((), Some(&d))
}

fn rd_add<'py>(slf: &Obj<'py>, other: &Obj<'py>) -> PyResult<Py<PyAny>> {
    let py = slf.py();
    let dt = py.import("datetime")?;
    if other.is_instance_of::<RelativeDelta>() {
        let a = |n: &str| slf.getattr(n);
        let o = |n: &str| other.getattr(n);
        let mut kw: Vec<(&str, Obj<'py>)> = Vec::new();
        for f in [
            "years",
            "months",
            "days",
            "hours",
            "minutes",
            "seconds",
            "microseconds",
        ] {
            kw.push((f, o(f)?.add(a(f)?)?));
        }
        kw.push(("leapdays", or_(o("leapdays")?, || a("leapdays"))?));
        for f in [
            "year",
            "month",
            "day",
            "weekday",
            "hour",
            "minute",
            "second",
            "microsecond",
        ] {
            kw.push((f, some_or(o(f)?, || a(f))?));
        }
        return Ok(new_like(slf, kw)?.unbind());
    }
    if other.is_instance(&dt.getattr("timedelta")?)? {
        let a = |n: &str| slf.getattr(n);
        let mut kw: Vec<(&str, Obj<'py>)> = vec![
            ("years", a("years")?),
            ("months", a("months")?),
            ("days", a("days")?.add(other.getattr("days")?)?),
            ("hours", a("hours")?),
            ("minutes", a("minutes")?),
            ("seconds", a("seconds")?.add(other.getattr("seconds")?)?),
            (
                "microseconds",
                a("microseconds")?.add(other.getattr("microseconds")?)?,
            ),
        ];
        kw.extend(absolute_kw(slf)?);
        return Ok(new_like(slf, kw)?.unbind());
    }
    let date_t = dt.getattr("date")?;
    let datetime_t = dt.getattr("datetime")?;
    if !other.is_instance(&date_t)? {
        return Ok(py.NotImplemented());
    }
    let mut other = other.clone();
    if slf.getattr("_has_time")?.is_truthy()? && !other.is_instance(&datetime_t)? {
        other = datetime_t.call_method1("fromordinal", (other.call_method0("toordinal")?,))?;
    }
    let mut year =
        or_(slf.getattr("year")?, || other.getattr("year"))?.add(slf.getattr("years")?)?;
    let mut month = or_(slf.getattr("month")?, || other.getattr("month"))?;
    let months = slf.getattr("months")?;
    if months.is_truthy()? {
        let am = months.abs()?;
        if !(am.ge(1)? && am.le(12)?) {
            return Err(PyAssertionError::new_err(()));
        }
        month = month.add(&months)?;
        if month.gt(12)? {
            year = year.add(1)?;
            month = month.sub(12)?;
        } else if month.lt(1)? {
            year = year.sub(1)?;
            month = month.add(12)?;
        }
    }
    let day = builtin(py, "min")?.call1((
        month_len(py, &year, &month)?,
        or_(slf.getattr("day")?, || other.getattr("day"))?,
    ))?;
    let repl = PyDict::new(py);
    repl.set_item("year", &year)?;
    repl.set_item("month", &month)?;
    repl.set_item("day", day)?;
    for attr in ["hour", "minute", "second", "microsecond"] {
        let v = slf.getattr(attr)?;
        if !is_none(&v) {
            repl.set_item(attr, v)?;
        }
    }
    let mut days = slf.getattr("days")?;
    if slf.getattr("leapdays")?.is_truthy()? && month.gt(2)? && py_isleap(&year)? {
        days = days.add(slf.getattr("leapdays")?)?;
    }
    let replaced = other.call_method("replace", (), Some(&repl))?;
    let td = timedelta(
        py,
        &[
            ("days", &days),
            ("hours", &slf.getattr("hours")?),
            ("minutes", &slf.getattr("minutes")?),
            ("seconds", &slf.getattr("seconds")?),
            ("microseconds", &slf.getattr("microseconds")?),
        ],
    )?;
    let mut ret = replaced.add(td)?;
    let wd = slf.getattr("weekday")?;
    if wd.is_truthy()? {
        let weekday = wd.getattr("weekday")?;
        let nth = or_(wd.getattr("n")?, || Ok(1i32.into_pyobject(py)?.into_any()))?;
        let mut jump = nth.abs()?.sub(1)?.mul(7)?;
        let rw = ret.call_method0("weekday")?;
        if nth.gt(0)? {
            let t = py_int(py, 7)?.sub(&rw)?.add(&weekday)?.rem(7)?;
            jump = jump.add(t)?;
        } else {
            jump = jump.add(rw.sub(&weekday)?.rem(7)?)?;
            jump = jump.mul(-1)?;
        }
        ret = ret.add(timedelta(py, &[("days", &jump)])?)?;
    }
    Ok(ret.unbind())
}

fn py_int(py: Python<'_>, v: i64) -> PyResult<Obj<'_>> {
    Ok(v.into_pyobject(py)?.into_any())
}

fn rd_mul<'py>(slf: &Obj<'py>, other: &Obj<'py>) -> PyResult<Py<PyAny>> {
    let py = slf.py();
    let f = match builtin(py, "float")?.call1((other,)) {
        Ok(f) => f,
        Err(e) if e.is_instance_of::<PyTypeError>(py) => return Ok(py.NotImplemented()),
        Err(e) => return Err(e),
    };
    let mut kw = Vec::new();
    for n in [
        "years",
        "months",
        "days",
        "hours",
        "minutes",
        "seconds",
        "microseconds",
    ] {
        kw.push((n, to_int(py, &slf.getattr(n)?.mul(&f)?)?));
    }
    kw.extend(absolute_kw(slf)?);
    Ok(new_like(slf, kw)?.unbind())
}

fn rd_unary<'py>(slf: &Obj<'py>, op: fn(&Obj<'py>) -> PyResult<Obj<'py>>) -> PyResult<Py<PyAny>> {
    let mut kw = Vec::new();
    for n in [
        "years",
        "months",
        "days",
        "hours",
        "minutes",
        "seconds",
        "microseconds",
    ] {
        kw.push((n, op(&slf.getattr(n)?)?));
    }
    kw.extend(absolute_kw(slf)?);
    Ok(new_like(slf, kw)?.unbind())
}

fn rd_eq<'py>(slf: &Obj<'py>, other: &Obj<'py>) -> PyResult<Option<bool>> {
    if !other.is_instance_of::<RelativeDelta>() {
        return Ok(None);
    }
    let sw = slf.getattr("weekday")?;
    let ow = other.getattr("weekday")?;
    if sw.is_truthy()? || ow.is_truthy()? {
        if !sw.is_truthy()? || !ow.is_truthy()? {
            return Ok(Some(false));
        }
        if sw.getattr("weekday")?.ne(ow.getattr("weekday")?)? {
            return Ok(Some(false));
        }
        let n1 = sw.getattr("n")?;
        let n2 = ow.getattr("n")?;
        if n1.ne(&n2)? {
            let one = |n: &Obj<'_>| -> PyResult<bool> { Ok(!n.is_truthy()? || n.eq(1)?) };
            if !(one(&n1)? && one(&n2)?) {
                return Ok(Some(false));
            }
        }
    }
    for f in FIELDS {
        if f == "weekday" {
            continue;
        }
        if !slf.getattr(f)?.eq(other.getattr(f)?)? {
            return Ok(Some(false));
        }
    }
    Ok(Some(true))
}

#[pymethods]
impl RelativeDelta {
    #[new]
    #[pyo3(signature = (*_args, **_kwargs))]
    fn new(
        py: Python<'_>,
        _args: &Bound<'_, PyTuple>,
        _kwargs: Option<&Bound<'_, PyDict>>,
    ) -> Self {
        let n = || py.None();
        Self {
            years: n(),
            months: n(),
            days: n(),
            leapdays: n(),
            hours: n(),
            minutes: n(),
            seconds: n(),
            microseconds: n(),
            year: n(),
            month: n(),
            day: n(),
            weekday: n(),
            hour: n(),
            minute: n(),
            second: n(),
            microsecond: n(),
            has_time: n(),
        }
    }

    #[pyo3(signature = (
        dt1=None, dt2=None,
        years=ZeroDefault(None), months=ZeroDefault(None), days=ZeroDefault(None),
        leapdays=ZeroDefault(None), weeks=ZeroDefault(None), hours=ZeroDefault(None),
        minutes=ZeroDefault(None), seconds=ZeroDefault(None), microseconds=ZeroDefault(None),
        year=None, month=None, day=None, weekday=None, yearday=None, nlyearday=None,
        hour=None, minute=None, second=None, microsecond=None
    ))]
    #[allow(clippy::too_many_arguments, reason = "mirrors the original signature")]
    fn __init__<'py>(
        slf: &Bound<'py, Self>,
        dt1: Option<Obj<'py>>,
        dt2: Option<Obj<'py>>,
        years: ZeroDefault,
        months: ZeroDefault,
        days: ZeroDefault,
        leapdays: ZeroDefault,
        weeks: ZeroDefault,
        hours: ZeroDefault,
        minutes: ZeroDefault,
        seconds: ZeroDefault,
        microseconds: ZeroDefault,
        year: Option<Obj<'py>>,
        month: Option<Obj<'py>>,
        day: Option<Obj<'py>>,
        weekday: Option<Obj<'py>>,
        yearday: Option<Obj<'py>>,
        nlyearday: Option<Obj<'py>>,
        hour: Option<Obj<'py>>,
        minute: Option<Obj<'py>>,
        second: Option<Obj<'py>>,
        microsecond: Option<Obj<'py>>,
    ) -> PyResult<()> {
        let py = slf.py();
        let s: &Obj<'py> = slf.as_any();
        let none = py.None().into_bound(py);
        let opt = |o: Option<Obj<'py>>| o.unwrap_or_else(|| none.clone());

        let both = match &dt1 {
            Some(d1) if d1.is_truthy()? => match &dt2 {
                Some(d2) => d2.is_truthy()?,
                None => false,
            },
            _ => false,
        };
        if both {
            let (Some(mut dt1), Some(mut dt2)) = (dt1, dt2) else {
                return Ok(());
            };
            let dtm_mod = py.import("datetime")?;
            let date_t = dtm_mod.getattr("date")?;
            let datetime_t = dtm_mod.getattr("datetime")?;
            if !(dt1.is_instance(&date_t)? && dt2.is_instance(&date_t)?) {
                return Err(PyTypeError::new_err(
                    "relativedelta only diffs datetime/date",
                ));
            }
            let i1 = dt1.is_instance(&datetime_t)?;
            let i2 = dt2.is_instance(&datetime_t)?;
            if i1 != i2 {
                if !i1 {
                    dt1 = datetime_t
                        .call_method1("fromordinal", (dt1.call_method0("toordinal")?,))?;
                } else if !i2 {
                    dt2 = datetime_t
                        .call_method1("fromordinal", (dt2.call_method0("toordinal")?,))?;
                }
            }
            for f in [
                "years",
                "months",
                "days",
                "leapdays",
                "hours",
                "minutes",
                "seconds",
                "microseconds",
            ] {
                s.setattr(f, 0)?;
            }
            for f in [
                "year",
                "month",
                "day",
                "weekday",
                "hour",
                "minute",
                "second",
                "microsecond",
            ] {
                s.setattr(f, &none)?;
            }
            s.setattr("_has_time", 0)?;

            let mut m = dt1
                .getattr("year")?
                .sub(dt2.getattr("year")?)?
                .mul(12)?
                .add(dt1.getattr("month")?.sub(dt2.getattr("month")?)?)?;
            set_months(s, &m)?;
            let mut dtm = s.call_method1("__radd__", (&dt2,))?;
            let (increase, bump) = if dt1.lt(&dt2)? {
                (true, 1)
            } else {
                (false, -1)
            };
            loop {
                let go = if increase {
                    dt1.gt(&dtm)?
                } else {
                    dt1.lt(&dtm)?
                };
                if !go {
                    break;
                }
                m = m.add(bump)?;
                set_months(s, &m)?;
                dtm = s.call_method1("__radd__", (&dt2,))?;
                py.check_signals()?;
            }
            let delta = dt1.sub(&dtm)?;
            s.setattr(
                "seconds",
                delta
                    .getattr("seconds")?
                    .add(delta.getattr("days")?.mul(86400)?)?,
            )?;
            s.setattr("microseconds", delta.getattr("microseconds")?)?;
        } else {
            let years = years.get(py);
            let months = months.get(py);
            for x in [&years, &months] {
                if !is_none(x) && x.ne(to_int(py, x)?)? {
                    return Err(PyValueError::new_err(
                        "Non-integer years and months are ambiguous and not currently supported.",
                    ));
                }
            }
            s.setattr("years", to_int(py, &years)?)?;
            s.setattr("months", to_int(py, &months)?)?;
            s.setattr("days", days.get(py).add(weeks.get(py).mul(7)?)?)?;
            s.setattr("leapdays", leapdays.get(py))?;
            s.setattr("hours", hours.get(py))?;
            s.setattr("minutes", minutes.get(py))?;
            s.setattr("seconds", seconds.get(py))?;
            s.setattr("microseconds", microseconds.get(py))?;

            let (year, month, day) = (opt(year), opt(month), opt(day));
            let (hour, minute, second, microsecond) =
                (opt(hour), opt(minute), opt(second), opt(microsecond));
            s.setattr("year", &year)?;
            s.setattr("month", &month)?;
            s.setattr("day", &day)?;
            s.setattr("hour", &hour)?;
            s.setattr("minute", &minute)?;
            s.setattr("second", &second)?;
            s.setattr("microsecond", &microsecond)?;

            for x in [&year, &month, &day, &hour, &minute, &second, &microsecond] {
                if !is_none(x) && to_int(py, x)?.ne(x)? {
                    PyErr::warn(
                        py,
                        &py.get_type::<pyo3::exceptions::PyDeprecationWarning>(),
                        c"Non-integer value passed as absolute information. This is not a well-defined condition and will raise errors in future versions.",
                        1,
                    )?;
                    break;
                }
            }

            match weekday {
                Some(w) if w.is_instance_of::<PyInt>() => {
                    let tbl = WEEKDAYS
                        .get(py)
                        .ok_or_else(|| PyIndexError::new_err("tuple index out of range"))?;
                    s.setattr("weekday", tbl.bind(py).as_any().get_item(&w)?)?;
                }
                other => s.setattr("weekday", opt(other))?,
            }

            let mut yday: Option<Obj<'py>> = None;
            if let Some(n) = nlyearday.filter(|v| v.is_truthy().unwrap_or(false)) {
                yday = Some(n);
            } else if let Some(y) = yearday.filter(|v| v.is_truthy().unwrap_or(false)) {
                if y.gt(59)? && y.lt(366)? {
                    s.setattr("leapdays", -1)?;
                }
                yday = Some(y);
            }
            if let Some(yday) = yday {
                const IDX: [i64; 12] = [31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334, 366];
                let mut found = false;
                for (i, ydays) in IDX.iter().enumerate() {
                    if yday.le(*ydays)? {
                        s.setattr("month", i + 1)?;
                        if i == 0 {
                            s.setattr("day", &yday)?;
                        } else {
                            s.setattr("day", yday.sub(IDX[i - 1])?)?;
                        }
                        found = true;
                        break;
                    }
                }
                if !found {
                    let msg = PyString::new(py, "invalid year day (%d)")
                        .call_method1("__mod__", (&yday,))?;
                    return Err(PyValueError::new_err(msg.extract::<String>()?));
                }
            }
        }
        fix(s)
    }

    #[getter]
    fn weeks<'py>(slf: &Bound<'py, Self>) -> PyResult<Obj<'py>> {
        let py = slf.py();
        let d = slf.getattr("days")?;
        to_int(py, &d.div(7.0f64)?)
    }

    #[setter]
    fn set_weeks<'py>(slf: &Bound<'py, Self>, value: Obj<'py>) -> PyResult<()> {
        let days = slf.getattr("days")?;
        let w = slf.getattr("weeks")?;
        slf.setattr("days", days.sub(w.mul(7)?)?.add(value.mul(7)?)?)
    }

    fn _fix(slf: &Bound<'_, Self>) -> PyResult<()> {
        fix(slf.as_any())
    }

    fn _set_months(slf: &Bound<'_, Self>, months: &Obj<'_>) -> PyResult<()> {
        set_months(slf.as_any(), months)
    }

    fn normalized<'py>(slf: &Bound<'py, Self>) -> PyResult<Py<PyAny>> {
        let py = slf.py();
        let s: &Obj<'py> = slf.as_any();
        let round = builtin(py, "round")?;
        let days_a = s.getattr("days")?;
        let days = to_int(py, &days_a)?;
        let hours_f = round.call1((s.getattr("hours")?.add(days_a.sub(&days)?.mul(24)?)?, 11))?;
        let hours = to_int(py, &hours_f)?;
        let minutes_f = round.call1((
            s.getattr("minutes")?.add(hours_f.sub(&hours)?.mul(60)?)?,
            10,
        ))?;
        let minutes = to_int(py, &minutes_f)?;
        let seconds_f = round.call1((
            s.getattr("seconds")?
                .add(minutes_f.sub(&minutes)?.mul(60)?)?,
            8,
        ))?;
        let seconds = to_int(py, &seconds_f)?;
        let micro = round.call1((s
            .getattr("microseconds")?
            .add(seconds_f.sub(&seconds)?.mul(1e6f64)?)?,))?;
        let mut kw = vec![
            ("years", s.getattr("years")?),
            ("months", s.getattr("months")?),
            ("days", days),
            ("hours", hours),
            ("minutes", minutes),
            ("seconds", seconds),
            ("microseconds", micro),
        ];
        kw.extend(absolute_kw(s)?);
        Ok(new_like(s, kw)?.unbind())
    }

    fn __add__(slf: &Bound<'_, Self>, other: &Obj<'_>) -> PyResult<Py<PyAny>> {
        rd_add(slf.as_any(), other)
    }

    fn __radd__(slf: &Bound<'_, Self>, other: &Obj<'_>) -> PyResult<Py<PyAny>> {
        rd_add(slf.as_any(), other)
    }

    fn __rsub__(slf: &Bound<'_, Self>, other: &Obj<'_>) -> PyResult<Py<PyAny>> {
        slf.call_method0("__neg__")?
            .call_method1("__radd__", (other,))
            .map(Bound::unbind)
    }

    fn __sub__(slf: &Bound<'_, Self>, other: &Obj<'_>) -> PyResult<Py<PyAny>> {
        let py = slf.py();
        if !other.is_instance_of::<RelativeDelta>() {
            return Ok(py.NotImplemented());
        }
        let s: &Obj<'_> = slf.as_any();
        let mut kw: Vec<(&str, Obj<'_>)> = Vec::new();
        for f in [
            "years",
            "months",
            "days",
            "hours",
            "minutes",
            "seconds",
            "microseconds",
        ] {
            kw.push((f, s.getattr(f)?.sub(other.getattr(f)?)?));
        }
        kw.push((
            "leapdays",
            or_(s.getattr("leapdays")?, || other.getattr("leapdays"))?,
        ));
        for f in [
            "year",
            "month",
            "day",
            "weekday",
            "hour",
            "minute",
            "second",
            "microsecond",
        ] {
            kw.push((f, some_or(s.getattr(f)?, || other.getattr(f))?));
        }
        Ok(new_like(s, kw)?.unbind())
    }

    fn __abs__(slf: &Bound<'_, Self>) -> PyResult<Py<PyAny>> {
        rd_unary(slf.as_any(), |x| x.abs())
    }

    fn __neg__(slf: &Bound<'_, Self>) -> PyResult<Py<PyAny>> {
        rd_unary(slf.as_any(), |x| x.neg())
    }

    fn __bool__(slf: &Bound<'_, Self>) -> PyResult<bool> {
        for f in [
            "years",
            "months",
            "days",
            "hours",
            "minutes",
            "seconds",
            "microseconds",
            "leapdays",
        ] {
            if slf.getattr(f)?.is_truthy()? {
                return Ok(true);
            }
        }
        for f in [
            "year",
            "month",
            "day",
            "weekday",
            "hour",
            "minute",
            "second",
            "microsecond",
        ] {
            if !is_none(&slf.getattr(f)?) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn __mul__(slf: &Bound<'_, Self>, other: &Obj<'_>) -> PyResult<Py<PyAny>> {
        rd_mul(slf.as_any(), other)
    }

    fn __rmul__(slf: &Bound<'_, Self>, other: &Obj<'_>) -> PyResult<Py<PyAny>> {
        rd_mul(slf.as_any(), other)
    }

    fn __truediv__(slf: &Bound<'_, Self>, other: &Obj<'_>) -> PyResult<Py<PyAny>> {
        let py = slf.py();
        let f = match builtin(py, "float")?.call1((other,)) {
            Ok(f) => f,
            Err(e) if e.is_instance_of::<PyTypeError>(py) => return Ok(py.NotImplemented()),
            Err(e) => return Err(e),
        };
        let recip = py_int(py, 1)?.div(f)?;
        slf.call_method1("__mul__", (recip,)).map(Bound::unbind)
    }

    fn __richcmp__(
        slf: &Bound<'_, Self>,
        other: &Obj<'_>,
        op: pyo3::basic::CompareOp,
    ) -> PyResult<Py<PyAny>> {
        use pyo3::basic::CompareOp;
        let py = slf.py();
        let eq = match op {
            CompareOp::Eq | CompareOp::Ne => rd_eq(slf.as_any(), other)?,
            _ => return Ok(py.NotImplemented()),
        };
        match eq {
            None => Ok(py.NotImplemented()),
            Some(b) => Ok(
                pyo3::types::PyBool::new(py, b == matches!(op, CompareOp::Eq))
                    .to_owned()
                    .into_any()
                    .unbind(),
            ),
        }
    }

    fn __hash__(slf: &Bound<'_, Self>) -> PyResult<isize> {
        let py = slf.py();
        let mut items = vec![slf.getattr("weekday")?];
        for f in FIELDS {
            if f != "weekday" {
                items.push(slf.getattr(f)?);
            }
        }
        PyTuple::new(py, items)?.hash()
    }

    fn __repr__(slf: &Bound<'_, Self>) -> PyResult<String> {
        let py = slf.py();
        let fmt = builtin(py, "format")?;
        let repr = builtin(py, "repr")?;
        let mut parts: Vec<String> = Vec::new();
        for attr in [
            "years",
            "months",
            "days",
            "leapdays",
            "hours",
            "minutes",
            "seconds",
            "microseconds",
        ] {
            let v = slf.getattr(attr)?;
            if v.is_truthy()? {
                let t: String = fmt.call1((&v, "+g"))?.extract()?;
                parts.push(format!("{attr}={t}"));
            }
        }
        for attr in [
            "year",
            "month",
            "day",
            "weekday",
            "hour",
            "minute",
            "second",
            "microsecond",
        ] {
            let v = slf.getattr(attr)?;
            if !is_none(&v) {
                let t: String = repr.call1((&v,))?.extract()?;
                parts.push(format!("{attr}={t}"));
            }
        }
        let name: String = slf.getattr("__class__")?.getattr("__name__")?.extract()?;
        Ok(format!("{name}({})", parts.join(", ")))
    }

    fn __getstate__<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyDict>> {
        let d = PyDict::new(slf.py());
        for f in FIELDS {
            d.set_item(f, slf.getattr(f)?)?;
        }
        d.set_item("_has_time", slf.getattr("_has_time")?)?;
        Ok(d)
    }

    fn __reduce__<'py>(slf: &Bound<'py, Self>) -> PyResult<Py<PyAny>> {
        let py = slf.py();
        let state = Self::__getstate__(slf)?;
        Ok((slf.get_type(), PyTuple::empty(py), state)
            .into_pyobject(py)?
            .into_any()
            .unbind())
    }

    fn __setstate__(slf: &Bound<'_, Self>, state: &Bound<'_, PyDict>) -> PyResult<()> {
        for (k, v) in state.iter() {
            slf.setattr(k.cast::<PyString>()?, v)?;
        }
        Ok(())
    }
}

/// Unpickling helper: builds `cls(weekday, n)` (the class itself lives in an
/// unregistered module, so pickles refer to this function instead).
#[pyfunction]
fn _make_weekday<'py>(
    py: Python<'py>,
    weekday: Py<PyAny>,
    n: Py<PyAny>,
) -> PyResult<Bound<'py, Weekday>> {
    Bound::new(py, Weekday { weekday, n })
}

/// The seven weekday instances, MO..SU, shared with `rrule`.
pub fn weekday_instances(py: Python<'_>) -> PyResult<Bound<'_, PyTuple>> {
    if let Some(t) = WEEKDAYS.get(py) {
        return Ok(t.bind(py).clone());
    }
    let mut v = Vec::new();
    for i in 0..7i64 {
        v.push(Bound::new(
            py,
            Weekday {
                weekday: i.into_pyobject(py)?.into_any().unbind(),
                n: py.None(),
            },
        )?);
    }
    let t = PyTuple::new(py, v)?;
    let _ = WEEKDAYS.set(py, t.clone().unbind());
    Ok(t)
}

/// Builds a real `relativedelta` from keyword arguments, for other modules.
pub fn make_relativedelta<'py>(
    py: Python<'py>,
    kwargs: &Bound<'py, pyo3::types::PyDict>,
) -> PyResult<Bound<'py, PyAny>> {
    py.get_type::<RelativeDelta>().call((), Some(kwargs))
}

/// Add this task's classes, functions and constants to its module.
fn radd_body<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let (slf, other) = two(py, a)?;
    slf.call_method1("__add__", (other,))
}

fn rsub_body<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let (slf, other) = two(py, a)?;
    slf.call_method0("__neg__")?
        .call_method1("__radd__", (other,))
}

fn rmul_body<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let (slf, other) = two(py, a)?;
    slf.call_method1("__mul__", (other,))
}

fn two<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<(Obj<'py>, Obj<'py>)> {
    let get = |i: usize| -> PyResult<Obj<'py>> {
        a.get(i)
            .and_then(|o| o.clone())
            .ok_or_else(|| PyTypeError::new_err("missing argument"))
    };
    let _ = py;
    Ok((get(0)?, get(1)?))
}

pub fn populate(module: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = module.py();
    let wds = weekday_instances(py)?;
    module.add_class::<RelativeDelta>()?;
    module.add_class::<Weekday>()?;
    // Plain methods, so `rd.__radd__(x)` keeps `self` first as in the original (PyO3's
    // reflected slot wrappers swap the operands on an explicit call).
    let cls = py.get_type::<RelativeDelta>();
    for (name, qual, body) in [
        ("__radd__", "relativedelta.__radd__", radd_body as Body),
        ("__rsub__", "relativedelta.__rsub__", rsub_body as Body),
        ("__rmul__", "relativedelta.__rmul__", rmul_body as Body),
    ] {
        cls.setattr(
            name,
            super::tz_core::method(py, qual, &["self", "other"], 2, body)?,
        )?;
    }
    for (name, i) in ["MO", "TU", "WE", "TH", "FR", "SA", "SU"]
        .into_iter()
        .zip(0..)
    {
        module.add(name, wds.get_item(i)?)?;
    }
    module.add("weekdays", wds)?;
    let maker = wrap_pyfunction!(_make_weekday, module)?;
    let _ = MAKER.set(py, maker.clone().into_any().unbind());
    module.add_function(maker)?;
    module.add(
        "__all__",
        vec!["relativedelta", "MO", "TU", "WE", "TH", "FR", "SA", "SU"],
    )?;
    Ok(())
}
