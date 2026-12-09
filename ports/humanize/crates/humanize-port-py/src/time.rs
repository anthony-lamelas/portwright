//! Python bindings for `humanize.time`.
use humanize_port_core::time as core;
use pyo3::basic::CompareOp;
use pyo3::exceptions::{
    PyAttributeError, PyIndexError, PyOverflowError, PyRuntimeError, PyTypeError, PyValueError,
};
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::{PyBool, PyCFunction, PyDict, PyString, PyTuple};

use crate::i18n::translation;
use crate::number::{intcomma, Arg};

type Obj<'py> = Bound<'py, PyAny>;

static UNIT: PyOnceLock<Py<PyAny>> = PyOnceLock::new();

fn unit_cls(py: Python<'_>) -> PyResult<Obj<'_>> {
    UNIT.get(py)
        .map(|u| u.bind(py).clone())
        .ok_or_else(|| PyRuntimeError::new_err("humanize.time.Unit is not initialised"))
}

static BUILTINS: PyOnceLock<Py<PyModule>> = PyOnceLock::new();
static DATETIME: PyOnceLock<Py<PyModule>> = PyOnceLock::new();

fn builtin<'py>(py: Python<'py>, name: &str) -> PyResult<Obj<'py>> {
    BUILTINS
        .get_or_try_init(py, || py.import("builtins").map(Bound::unbind))?
        .bind(py)
        .getattr(name)
}

fn dt<'py>(py: Python<'py>, name: &str) -> PyResult<Obj<'py>> {
    DATETIME
        .get_or_try_init(py, || py.import("datetime").map(Bound::unbind))?
        .bind(py)
        .getattr(name)
}

fn op<'py>(_py: Python<'py>, name: &str, a: &Obj<'py>, b: &Obj<'py>) -> PyResult<Obj<'py>> {
    match name {
        "add" => a.add(b),
        "sub" => a.sub(b),
        "mul" => a.mul(b),
        "mod" => a.rem(b),
        "truediv" => a.div(b),
        "lt" => a.rich_compare(b, CompareOp::Lt),
        "gt" => a.rich_compare(b, CompareOp::Gt),
        "ge" => a.rich_compare(b, CompareOp::Ge),
        _ => Err(PyRuntimeError::new_err("unknown operator")),
    }
}

fn int<'py>(py: Python<'py>, n: i64) -> PyResult<Obj<'py>> {
    Ok(n.into_pyobject(py)?.into_any())
}

fn flt<'py>(py: Python<'py>, x: f64) -> Obj<'py> {
    pyo3::types::PyFloat::new(py, x).into_any()
}

fn s<'py>(py: Python<'py>, text: &str) -> Obj<'py> {
    PyString::new(py, text).into_any()
}

fn pystr<'py>(x: &Obj<'py>) -> PyResult<Obj<'py>> {
    Ok(x.str()?.into_any())
}

fn gettext<'py>(py: Python<'py>, msg: &str) -> PyResult<Obj<'py>> {
    translation(py)?.call_method1("gettext", (msg,))
}

fn ngettext<'py>(py: Python<'py>, a: &str, b: &str, n: &Obj<'py>) -> PyResult<Obj<'py>> {
    translation(py)?.call_method1("ngettext", (a, b, n))
}

fn nfmt<'py>(py: Python<'py>, a: &str, b: &str, n: i64) -> PyResult<Obj<'py>> {
    let n = int(py, n)?;
    op(py, "mod", &ngettext(py, a, b, &n)?, &n)
}

fn is_vt(py: Python<'_>, e: &PyErr) -> bool {
    e.is_instance_of::<PyValueError>(py) || e.is_instance_of::<PyTypeError>(py)
}

fn get_i64(o: &Obj<'_>, attr: &str) -> PyResult<i64> {
    o.getattr(attr)?.extract()
}

fn now(py: Python<'_>) -> PyResult<Obj<'_>> {
    dt(py, "datetime")?.call_method0("now")
}

#[pyfunction]
#[pyo3(name = "_now")]
fn py_now(py: Python<'_>) -> PyResult<Obj<'_>> {
    now(py)
}

fn abs_td<'py>(py: Python<'py>, delta: &Obj<'py>) -> PyResult<Obj<'py>> {
    builtin(py, "abs")?.call1((delta,))
}

#[pyfunction]
#[pyo3(name = "_abs_timedelta")]
fn py_abs_timedelta<'py>(delta: Obj<'py>) -> PyResult<Obj<'py>> {
    abs_td(delta.py(), &delta)
}

fn timedelta_seconds<'py>(py: Python<'py>, v: &Obj<'py>) -> PyResult<Obj<'py>> {
    let kw = PyDict::new(py);
    kw.set_item("seconds", v)?;
    dt(py, "timedelta")?.call((), Some(&kw))
}

/// `_date_and_delta`: `(None, value)` when it cannot be done.
fn date_and_delta<'py>(
    py: Python<'py>,
    value: &Obj<'py>,
    now_arg: Option<Obj<'py>>,
    precise: bool,
) -> PyResult<(Obj<'py>, Obj<'py>)> {
    let now_v = match now_arg {
        Some(n) if n.is_truthy()? => n,
        _ => now(py)?,
    };
    if value.is_instance(&dt(py, "datetime")?)? {
        let delta = op(py, "sub", &now_v, value)?;
        return Ok((value.clone(), abs_td(py, &delta)?));
    }
    if value.is_instance(&dt(py, "timedelta")?)? {
        let date = op(py, "sub", &now_v, value)?;
        return Ok((date, abs_td(py, value)?));
    }
    let mut cur = value.clone();
    let r = {
        let mut attempt = || -> PyResult<(Obj<'py>, Obj<'py>)> {
            if !precise {
                cur = builtin(py, "round")?.call1((&cur,))?;
            }
            let delta = timedelta_seconds(py, &cur)?;
            let date = op(py, "sub", &now_v, &delta)?;
            Ok((date, delta))
        };
        attempt()
    };
    match r {
        Ok((date, delta)) => Ok((date, abs_td(py, &delta)?)),
        Err(e) if is_vt(py, &e) => Ok((py.None().into_bound(py), cur)),
        Err(e) => Err(e),
    }
}

#[pyfunction]
#[pyo3(name = "_date_and_delta", signature = (value, *, now = None, precise = false))]
fn py_date_and_delta<'py>(
    value: Obj<'py>,
    now: Option<Obj<'py>>,
    precise: bool,
) -> PyResult<Obj<'py>> {
    let py = value.py();
    let (a, b) = date_and_delta(py, &value, now.filter(|n| !n.is_none()), precise)?;
    Ok(PyTuple::new(py, [a, b])?.into_any())
}

fn naturaldelta_impl<'py>(
    py: Python<'py>,
    value: &Obj<'py>,
    months: &Obj<'py>,
    minimum_unit: &Obj<'py>,
) -> PyResult<Obj<'py>> {
    let tmp = unit_cls(py)?.get_item(minimum_unit.call_method0("upper")?)?;
    let min_idx: i64 = tmp.getattr("value")?.extract()?;
    if min_idx > 2 {
        let name = pystr(minimum_unit)?;
        return Err(PyValueError::new_err(format!(
            "Minimum unit '{}' not supported",
            name.extract::<String>()?
        )));
    }

    let delta = if value.is_instance(&dt(py, "timedelta")?)? {
        value.clone()
    } else {
        let mut cur = value.clone();
        let r = {
            let mut attempt = || -> PyResult<Obj<'py>> {
                builtin(py, "int")?.call1((&cur,))?;
                cur = builtin(py, "float")?.call1((&cur,))?;
                timedelta_seconds(py, &cur)
            };
            attempt()
        };
        match r {
            Ok(d) => d,
            Err(e) if is_vt(py, &e) => return pystr(&cur),
            Err(e) if e.is_instance_of::<PyOverflowError>(py) => {
                if !cur.extract::<f64>()?.is_finite() {
                    return pystr(&cur);
                }
                return Err(e);
            }
            Err(e) => return Err(e),
        }
    };

    let delta = abs_td(py, &delta)?;
    let total_days = get_i64(&delta, "days")?;
    let mut years = total_days.div_euclid(365);
    let days = total_days.rem_euclid(365);
    let num_months = core::fuzzy_months(days);
    let secs = get_i64(&delta, "seconds")?;
    let micros = get_i64(&delta, "microseconds")?;

    if years == 0 && days < 1 {
        if secs == 0 {
            if min_idx == 0 && micros < 1000 {
                return nfmt(py, "%d microsecond", "%d microseconds", micros);
            }
            if min_idx == 1 || (min_idx == 0 && (1000..1_000_000).contains(&micros)) {
                let ms = micros as f64 / 1000.0;
                let count = int(py, ms as i64)?;
                return op(
                    py,
                    "mod",
                    &ngettext(py, "%d millisecond", "%d milliseconds", &count)?,
                    &flt(py, ms),
                );
            }
            return gettext(py, "a moment");
        }
        if secs == 1 {
            return gettext(py, "a second");
        }
        if secs < 60 {
            return nfmt(py, "%d second", "%d seconds", secs);
        }
        if secs < 3600 {
            let minutes = core::round_half_even(secs as f64 / 60.0);
            if minutes == 1 {
                return gettext(py, "a minute");
            }
            if minutes == 60 {
                return gettext(py, "an hour");
            }
            return nfmt(py, "%d minute", "%d minutes", minutes);
        }
        let hours = core::round_half_even(secs as f64 / 3600.0);
        if hours == 1 {
            return gettext(py, "an hour");
        }
        if hours == 24 {
            return gettext(py, "a day");
        }
        return nfmt(py, "%d hour", "%d hours", hours);
    } else if years == 0 {
        if days == 1 {
            return gettext(py, "a day");
        }
        if !months.is_truthy()? || num_months == 0 {
            return nfmt(py, "%d day", "%d days", days);
        }
        if num_months == 1 {
            return gettext(py, "a month");
        }
        if num_months == 12 {
            return gettext(py, "a year");
        }
        return nfmt(py, "%d month", "%d months", num_months);
    } else if years == 1 {
        if num_months == 0 && days == 0 {
            return gettext(py, "a year");
        }
        if num_months == 0 {
            return nfmt(py, "1 year, %d day", "1 year, %d days", days);
        }
        if months.is_truthy()? {
            if num_months == 1 {
                return gettext(py, "1 year, 1 month");
            }
            if num_months == 12 {
                years += 1;
                return nfmt(py, "%d year", "%d years", years);
            }
            return nfmt(py, "1 year, %d month", "1 year, %d months", num_months);
        }
        return nfmt(py, "1 year, %d day", "1 year, %d days", days);
    }

    let years = core::round_half_even(total_days as f64 / 365.0);
    let yobj = int(py, years)?;
    let txt = ngettext(py, "%d year", "%d years", &yobj)?.call_method1("replace", ("%d", "%s"))?;
    op(py, "mod", &txt, &intcomma(yobj, None)?)
}

/// Return a natural representation of a timedelta or number of seconds.
#[pyfunction]
#[pyo3(name = "naturaldelta", signature = (value, months = Arg::Missing, minimum_unit = Arg::Missing))]
fn naturaldelta<'py>(
    value: Obj<'py>,
    months: Arg<'py>,
    minimum_unit: Arg<'py>,
) -> PyResult<Obj<'py>> {
    let py = value.py();
    let months = match months {
        Arg::Given(o) => o,
        Arg::Missing => PyBool_true(py),
    };
    let mu = match minimum_unit {
        Arg::Given(o) => o,
        Arg::Missing => s(py, "seconds"),
    };
    naturaldelta_impl(py, &value, &months, &mu)
}

#[allow(non_snake_case, reason = "mirrors Python's True literal")]
fn PyBool_true(py: Python<'_>) -> Obj<'_> {
    pyo3::types::PyBool::new(py, true).to_owned().into_any()
}

fn convert_aware<'py>(py: Python<'py>, value: &Obj<'py>) -> PyResult<Obj<'py>> {
    if value.is_none() {
        return Ok(value.clone());
    }
    if value.is_instance(&dt(py, "datetime")?)? && !value.getattr("tzinfo")?.is_none() {
        let ts = value.call_method0("timestamp")?;
        return dt(py, "datetime")?.call_method1("fromtimestamp", (ts,));
    }
    Ok(value.clone())
}

#[pyfunction]
#[pyo3(name = "_convert_aware_datetime")]
fn py_convert_aware<'py>(value: Obj<'py>) -> PyResult<Obj<'py>> {
    convert_aware(value.py(), &value)
}

/// Return a natural representation of a time in a resolution that makes sense.
#[pyfunction]
#[pyo3(signature = (value, future = Arg::Missing, months = Arg::Missing, minimum_unit = Arg::Missing, when = None))]
fn naturaltime<'py>(
    value: Obj<'py>,
    future: Arg<'py>,
    months: Arg<'py>,
    minimum_unit: Arg<'py>,
    when: Option<Obj<'py>>,
) -> PyResult<Obj<'py>> {
    let py = value.py();
    let months = match months {
        Arg::Given(o) => o,
        Arg::Missing => PyBool_true(py),
    };
    let mu = match minimum_unit {
        Arg::Given(o) => o,
        Arg::Missing => s(py, "seconds"),
    };
    let value = convert_aware(py, &value)?;
    let when = match when {
        Some(w) => convert_aware(py, &w)?,
        None => py.None().into_bound(py),
    };
    let now_v = if when.is_truthy()? { when } else { now(py)? };

    let (date, delta) = date_and_delta(py, &value, Some(now_v.clone()), false)?;
    if date.is_none() {
        return pystr(&value);
    }
    let future =
        if value.is_instance(&dt(py, "datetime")?)? || value.is_instance(&dt(py, "timedelta")?)? {
            op(py, "gt", &date, &now_v)?.is_truthy()?
        } else {
            match future {
                Arg::Given(f) => f.is_truthy()?,
                Arg::Missing => false,
            }
        };
    let ago = if future {
        gettext(py, "%s from now")?
    } else {
        gettext(py, "%s ago")?
    };
    let delta = naturaldelta_impl(py, &delta, &months, &mu)?;
    if delta.eq(gettext(py, "a moment")?)? {
        return gettext(py, "now");
    }
    pystr(&op(py, "mod", &ago, &delta)?)
}

/// Compute the date of `value` and today's date; `Err(Left(()))` when `str(value)` is to be returned.
fn date_and_today<'py>(
    py: Python<'py>,
    value: &Obj<'py>,
) -> PyResult<Option<(Obj<'py>, Obj<'py>)>> {
    let r = (|| -> PyResult<(Obj<'py>, Obj<'py>)> {
        let today =
            if value.is_instance(&dt(py, "datetime")?)? && !value.getattr("tzinfo")?.is_none() {
                dt(py, "datetime")?
                    .call_method1("now", (value.getattr("tzinfo")?,))?
                    .call_method0("date")?
            } else {
                dt(py, "date")?.call_method0("today")?
            };
        let date = dt(py, "date")?.call1((
            value.getattr("year")?,
            value.getattr("month")?,
            value.getattr("day")?,
        ))?;
        Ok((date, today))
    })();
    match r {
        Ok(v) => Ok(Some(v)),
        Err(e)
            if e.is_instance_of::<PyAttributeError>(py)
                || e.is_instance_of::<PyOverflowError>(py)
                || e.is_instance_of::<PyValueError>(py) =>
        {
            Ok(None)
        }
        Err(e) => Err(e),
    }
}

fn naturalday_impl<'py>(
    py: Python<'py>,
    value: &Obj<'py>,
    format: &Obj<'py>,
) -> PyResult<Obj<'py>> {
    let Some((date, today)) = date_and_today(py, value)? else {
        return pystr(value);
    };
    let delta = op(py, "sub", &date, &today)?;
    let days = get_i64(&delta, "days")?;
    match days {
        0 => gettext(py, "today"),
        1 => gettext(py, "tomorrow"),
        -1 => gettext(py, "yesterday"),
        _ => date.call_method1("strftime", (format,)),
    }
}

/// Return a natural day.
#[pyfunction]
#[pyo3(signature = (value, format = Arg::Missing))]
fn naturalday<'py>(value: Obj<'py>, format: Arg<'py>) -> PyResult<Obj<'py>> {
    let py = value.py();
    let format = match format {
        Arg::Given(o) => o,
        Arg::Missing => s(py, "%b %d"),
    };
    naturalday_impl(py, &value, &format)
}

/// Like `naturalday`, but append a year for dates more than ~five months away.
#[pyfunction]
fn naturaldate<'py>(value: Obj<'py>) -> PyResult<Obj<'py>> {
    let py = value.py();
    let Some((date, today)) = date_and_today(py, &value)? else {
        return pystr(&value);
    };
    let delta = abs_td(py, &op(py, "sub", &date, &today)?)?;
    let days = get_i64(&delta, "days")?;
    if days as f64 >= 5.0 * 365.0 / 12.0 {
        return naturalday_impl(py, &value, &s(py, "%b %d %Y"));
    }
    naturalday_impl(py, &value, &s(py, "%b %d"))
}

fn rounding_by_fmt<'py>(
    py: Python<'py>,
    format: &Obj<'py>,
    value: &Obj<'py>,
) -> PyResult<Obj<'py>> {
    let result = op(py, "mod", format, value)?;
    // `int()` always rejects a str containing '.', so skip building the ValueError.
    if result.is_exact_instance_of::<pyo3::types::PyString>()
        && result.extract::<&str>().is_ok_and(|s| s.contains('.'))
    {
        return builtin(py, "float")?.call1((&result,));
    }
    match builtin(py, "int")?.call1((&result,)) {
        Ok(v) => Ok(v),
        Err(e) if e.is_instance_of::<PyValueError>(py) => builtin(py, "float")?.call1((&result,)),
        Err(e) => Err(e),
    }
}

#[pyfunction]
#[pyo3(name = "_rounding_by_fmt")]
fn py_rounding_by_fmt<'py>(format: Obj<'py>, value: Obj<'py>) -> PyResult<Obj<'py>> {
    rounding_by_fmt(format.py(), &format, &value)
}

fn quotient_and_remainder<'py>(
    py: Python<'py>,
    value: &Obj<'py>,
    divisor: &Obj<'py>,
    unit: &Obj<'py>,
    minimum_unit: &Obj<'py>,
    suppress: &Obj<'py>,
    format: &Obj<'py>,
) -> PyResult<(Obj<'py>, Obj<'py>)> {
    if unit.eq(minimum_unit)? {
        let q = rounding_by_fmt(py, format, &op(py, "truediv", value, divisor)?)?;
        return Ok((q, int(py, 0)?));
    }
    if suppress.contains(unit)? {
        return Ok((int(py, 0)?, value.clone()));
    }
    let qr = builtin(py, "divmod")?.call1((value, divisor))?;
    let q = qr.get_item(0)?;
    let r = qr.get_item(1)?;
    Ok((q, builtin(py, "int")?.call1((r,))?))
}

#[pyfunction]
#[pyo3(name = "_quotient_and_remainder")]
fn py_quotient_and_remainder<'py>(
    value: Obj<'py>,
    divisor: Obj<'py>,
    unit: Obj<'py>,
    minimum_unit: Obj<'py>,
    suppress: Obj<'py>,
    format: Obj<'py>,
) -> PyResult<Obj<'py>> {
    let py = value.py();
    let (q, r) = quotient_and_remainder(
        py,
        &value,
        &divisor,
        &unit,
        &minimum_unit,
        &suppress,
        &format,
    )?;
    Ok(PyTuple::new(py, [q, r])?.into_any())
}

fn suitable_minimum_unit<'py>(
    py: Python<'py>,
    min_unit: &Obj<'py>,
    suppress: &Obj<'py>,
) -> PyResult<Obj<'py>> {
    if suppress.contains(min_unit)? {
        for unit in unit_cls(py)?.try_iter()? {
            let unit = unit?;
            if op(py, "gt", &unit, min_unit)?.is_truthy()? && !suppress.contains(&unit)? {
                return Ok(unit);
            }
        }
        return Err(PyValueError::new_err(
            "Minimum unit is suppressed and no suitable replacement was found",
        ));
    }
    Ok(min_unit.clone())
}

#[pyfunction]
#[pyo3(name = "_suitable_minimum_unit")]
fn py_suitable_minimum_unit<'py>(min_unit: Obj<'py>, suppress: Obj<'py>) -> PyResult<Obj<'py>> {
    suitable_minimum_unit(min_unit.py(), &min_unit, &suppress)
}

fn suppress_lower_units<'py>(
    py: Python<'py>,
    min_unit: &Obj<'py>,
    suppress: &Obj<'py>,
) -> PyResult<Obj<'py>> {
    let set = builtin(py, "set")?.call1((suppress,))?;
    for unit in unit_cls(py)?.try_iter()? {
        let unit = unit?;
        if unit.eq(min_unit)? {
            break;
        }
        set.call_method1("add", (unit,))?;
    }
    Ok(set)
}

#[pyfunction]
#[pyo3(name = "_suppress_lower_units")]
fn py_suppress_lower_units<'py>(min_unit: Obj<'py>, suppress: Obj<'py>) -> PyResult<Obj<'py>> {
    suppress_lower_units(min_unit.py(), &min_unit, &suppress)
}

/// Return a precise representation of a timedelta or number of seconds.
#[pyfunction]
#[pyo3(signature = (value, minimum_unit = Arg::Missing, suppress = Arg::Missing, format = Arg::Missing))]
fn precisedelta<'py>(
    value: Obj<'py>,
    minimum_unit: Arg<'py>,
    suppress: Arg<'py>,
    format: Arg<'py>,
) -> PyResult<Obj<'py>> {
    let py = value.py();
    let minimum_unit = match minimum_unit {
        Arg::Given(o) => o,
        Arg::Missing => s(py, "seconds"),
    };
    let suppress = match suppress {
        Arg::Given(o) => o,
        Arg::Missing => PyTuple::empty(py).into_any(),
    };
    let format = match format {
        Arg::Given(o) => o,
        Arg::Missing => s(py, "%0.2f"),
    };

    let (date, delta) = date_and_delta(py, &value, None, true)?;
    if date.is_none() {
        // `_date_and_delta` returned the (possibly converted) value; precise mode never converts.
        return pystr(&value);
    }

    let unit = unit_cls(py)?;
    let suppress_set = {
        let set = builtin(py, "set")?.call0()?;
        for item in suppress.try_iter()? {
            set.call_method1("add", (unit.get_item(item?.call_method0("upper")?)?,))?;
        }
        set
    };
    let min_unit = unit.get_item(minimum_unit.call_method0("upper")?)?;
    let min_unit = suitable_minimum_unit(py, &min_unit, &suppress_set)?;
    let suppress_set = suppress_lower_units(py, &min_unit, &suppress_set)?;

    let days0 = get_i64(&delta, "days")?;
    let secs0 = get_i64(&delta, "seconds")?;
    let usecs0 = get_i64(&delta, "microseconds")?;
    let u = |name: &str| unit.getattr(name);
    let (years_u, months_u, days_u, hours_u) = (u("YEARS")?, u("MONTHS")?, u("DAYS")?, u("HOURS")?);
    let (minutes_u, seconds_u, msecs_u) = (u("MINUTES")?, u("SECONDS")?, u("MILLISECONDS")?);

    let qr = |v: &Obj<'py>, d: Obj<'py>, un: &Obj<'py>| {
        quotient_and_remainder(py, v, &d, un, &min_unit, &suppress_set, &format)
    };
    let (mut years, days) = qr(&int(py, days0)?, int(py, 365)?, &years_u)?;
    let (mut months, days) = qr(&days, flt(py, 30.5), &months_u)?;

    let secs = op(
        py,
        "add",
        &op(
            py,
            "mul",
            &op(py, "mul", &days, &int(py, 24)?)?,
            &int(py, 3600)?,
        )?,
        &int(py, secs0)?,
    )?;
    let (mut days, secs) = qr(&secs, int(py, 24 * 3600)?, &days_u)?;
    let (mut hours, secs) = qr(&secs, int(py, 3600)?, &hours_u)?;
    let (mut minutes, secs) = qr(&secs, int(py, 60)?, &minutes_u)?;

    let usecs = op(
        py,
        "add",
        &op(py, "mul", &secs, &flt(py, 1e6))?,
        &int(py, usecs0)?,
    )?;
    let (mut secs, usecs) = qr(&usecs, flt(py, 1e6), &seconds_u)?;
    let (mut msecs, usecs) = qr(&usecs, int(py, 1000)?, &msecs_u)?;

    let one = int(py, 1)?;
    let ge =
        |a: &Obj<'py>, n: i64| -> PyResult<bool> { op(py, "ge", a, &int(py, n)?)?.is_truthy() };
    let sub_n = |a: &Obj<'py>, n: i64| -> PyResult<Obj<'py>> { op(py, "sub", a, &int(py, n)?) };
    if ge(&msecs, 1000)? && !suppress_set.contains(&seconds_u)? {
        msecs = sub_n(&msecs, 1000)?;
        secs = op(py, "add", &secs, &one)?;
    }
    if ge(&secs, 60)? && !suppress_set.contains(&minutes_u)? {
        secs = sub_n(&secs, 60)?;
        minutes = op(py, "add", &minutes, &one)?;
    }
    if ge(&minutes, 60)? && !suppress_set.contains(&hours_u)? {
        minutes = sub_n(&minutes, 60)?;
        hours = op(py, "add", &hours, &one)?;
    }
    if ge(&hours, 24)? && !suppress_set.contains(&days_u)? {
        hours = sub_n(&hours, 24)?;
        days = op(py, "add", &days, &one)?;
    }
    if ge(&days, 31)? && !suppress_set.contains(&months_u)? {
        days = sub_n(&days, 31)?;
        months = op(py, "add", &months, &one)?;
    }
    if ge(&months, 12)? && !suppress_set.contains(&years_u)? {
        months = sub_n(&months, 12)?;
        years = op(py, "add", &years, &one)?;
    }

    let fmts: [(&str, &str, Obj<'py>); 8] = [
        ("%d year", "%d years", years),
        ("%d month", "%d months", months),
        ("%d day", "%d days", days),
        ("%d hour", "%d hours", hours),
        ("%d minute", "%d minutes", minutes),
        ("%d second", "%d seconds", secs),
        ("%d millisecond", "%d milliseconds", msecs),
        ("%d microsecond", "%d microseconds", usecs),
    ];

    let modf0 = |x: &Obj<'py>| -> PyResult<Obj<'py>> {
        let v: f64 = x.extract()?;
        Ok(flt(py, if v.is_infinite() { 0.0 } else { v.fract() }))
    };
    let zero = int(py, 0)?;
    let mut texts: Vec<Obj<'py>> = Vec::new();
    for (name, (singular, plural, fmt_value)) in core::UNIT_NAMES.iter().rev().zip(fmts) {
        let cur_unit = u(name)?;
        let is_min = cur_unit.eq(&min_unit)?;
        let mut fmt_value = fmt_value;
        if op(py, "gt", &fmt_value, &zero)?.is_truthy()? || (texts.is_empty() && is_min) {
            let in_range = op(py, "lt", &one, &fmt_value)?.is_truthy()?
                && op(py, "lt", &fmt_value, &int(py, 2)?)?.is_truthy()?;
            let counted = if in_range {
                int(py, 2)?
            } else {
                builtin(py, "int")?.call1((&fmt_value,))?
            };
            let mut fmt_txt = ngettext(py, singular, plural, &counted)?;
            if is_min && op(py, "gt", &modf0(&fmt_value)?, &zero)?.is_truthy()? {
                fmt_txt = fmt_txt.call_method1("replace", ("%d", &format))?;
            } else if cur_unit.eq(&years_u)? {
                if modf0(&fmt_value)?.eq(&zero)? {
                    fmt_value = builtin(py, "int")?.call1((&fmt_value,))?;
                }
                fmt_txt = fmt_txt.call_method1("replace", ("%d", "%s"))?;
                texts.push(op(py, "mod", &fmt_txt, &intcomma(fmt_value, None)?)?);
                continue;
            }
            texts.push(op(py, "mod", &fmt_txt, &fmt_value)?);
        }
        if is_min {
            break;
        }
    }

    if texts.len() == 1 {
        return Ok(texts.swap_remove(0));
    }
    let Some(tail) = texts.pop() else {
        return Err(PyIndexError::new_err("list index out of range"));
    };
    let head = s(py, ", ").call_method1("join", (texts,))?;
    op(
        py,
        "mod",
        &gettext(py, "%s and %s")?,
        &PyTuple::new(py, [head, tail])?.into_any(),
    )
}

/// The comparison methods of `Unit`: `__lt__` as written, the rest as `functools.total_ordering`
/// derives them from it.
fn unit_cmp<'py>(py: Python<'py>, kind: u8, a: &Obj<'py>, b: &Obj<'py>) -> PyResult<Py<PyAny>> {
    let lt = if a.getattr("__class__")?.is(&b.getattr("__class__")?) {
        op(py, "lt", &a.getattr("value")?, &b.getattr("value")?)?
    } else {
        return Ok(py.NotImplemented());
    };
    let truthy = lt.is_truthy()?;
    let result: Obj<'py> = match kind {
        0 => lt,
        // __gt__: not lt and self != other
        1 => {
            if truthy {
                PyBool::new(py, false).to_owned().into_any()
            } else {
                a.rich_compare(b, CompareOp::Ne)?
            }
        }
        // __le__: lt or self == other
        2 => {
            if truthy {
                lt
            } else {
                a.rich_compare(b, CompareOp::Eq)?
            }
        }
        // __ge__: not lt
        _ => PyBool::new(py, !truthy).to_owned().into_any(),
    };
    Ok(result.unbind())
}

/// Non-data descriptor yielding a `Unit` comparison method (a function when unbound).
#[pyclass(frozen, module = "humanize.time")]
struct CmpDescriptor {
    kind: u8,
}

#[pymethods]
impl CmpDescriptor {
    fn __get__<'py>(
        slf: &Bound<'py, Self>,
        obj: Option<Obj<'py>>,
        _owner: Option<Obj<'py>>,
    ) -> PyResult<Obj<'py>> {
        let py = slf.py();
        let kind = slf.get().kind;
        let name = match kind {
            0 => c"__lt__",
            1 => c"__gt__",
            2 => c"__le__",
            _ => c"__ge__",
        };
        match obj.filter(|o| !o.is_none()) {
            None => Ok(PyCFunction::new_closure(
                py,
                Some(name),
                None,
                move |args: &Bound<'_, PyTuple>,
                      _kw: Option<&Bound<'_, PyDict>>|
                      -> PyResult<Py<PyAny>> {
                    if args.len() != 2 {
                        return Err(PyTypeError::new_err("comparison expected 2 arguments"));
                    }
                    unit_cmp(args.py(), kind, &args.get_item(0)?, &args.get_item(1)?)
                },
            )?
            .into_any()),
            Some(me) => {
                let me = me.unbind();
                Ok(PyCFunction::new_closure(
                    py,
                    Some(name),
                    None,
                    move |args: &Bound<'_, PyTuple>,
                          _kw: Option<&Bound<'_, PyDict>>|
                          -> PyResult<Py<PyAny>> {
                        let py = args.py();
                        if args.len() != 1 {
                            return Err(PyTypeError::new_err("comparison expected 1 argument"));
                        }
                        unit_cmp(py, kind, me.bind(py), &args.get_item(0)?)
                    },
                )?
                .into_any())
            }
        }
    }
}

/// Method descriptor for `Unit.__repr__` / `Unit.__str__` (`str` selects `Unit.NAME`).
#[pyclass(frozen, module = "humanize.time")]
struct ReprDescriptor {
    str_form: bool,
}

#[pymethods]
impl ReprDescriptor {
    fn __get__<'py>(
        slf: &Bound<'py, Self>,
        obj: Option<Obj<'py>>,
        _owner: Option<Obj<'py>>,
    ) -> PyResult<Obj<'py>> {
        let py = slf.py();
        let str_form = slf.get().str_form;
        let bound = obj.filter(|o| !o.is_none()).map(Bound::unbind);
        let f = PyCFunction::new_closure(
            py,
            Some(if str_form { c"__str__" } else { c"__repr__" }),
            None,
            move |args: &Bound<'_, PyTuple>, _kw: Option<&Bound<'_, PyDict>>| -> PyResult<String> {
                let py = args.py();
                let me = match &bound {
                    Some(b) => b.bind(py).clone(),
                    None => args.get_item(0)?,
                };
                let name: String = me.getattr("_name_")?.extract()?;
                if str_form {
                    Ok(format!("Unit.{name}"))
                } else {
                    let value = me.getattr("_value_")?.repr()?;
                    Ok(format!("<Unit.{name}: {value}>"))
                }
            },
        )?;
        Ok(f.into_any())
    }
}

fn make_unit(py: Python<'_>) -> PyResult<Obj<'_>> {
    let type_ = py.import("builtins")?.getattr("type")?;
    let object = py.import("builtins")?.getattr("object")?;
    let members = PyDict::new(py);
    let list = pyo3::types::PyList::empty(py);

    let m1 = members.clone().unbind();
    let getitem = PyCFunction::new_closure(
        py,
        Some(c"__getitem__"),
        None,
        move |args: &Bound<'_, PyTuple>, _kw: Option<&Bound<'_, PyDict>>| -> PyResult<Py<PyAny>> {
            let py = args.py();
            let key = args.get_item(args.len().saturating_sub(1))?;
            match m1.bind(py).get_item(&key)? {
                Some(v) => Ok(v.unbind()),
                None => Err(pyo3::exceptions::PyKeyError::new_err((key.unbind(),))),
            }
        },
    )?;
    let l1 = list.clone().unbind();
    let iter = PyCFunction::new_closure(
        py,
        Some(c"__iter__"),
        None,
        move |args: &Bound<'_, PyTuple>, _kw: Option<&Bound<'_, PyDict>>| -> PyResult<Py<PyAny>> {
            Ok(l1.bind(args.py()).try_iter()?.into_any().unbind())
        },
    )?;
    let l2 = list.clone().unbind();
    let len = PyCFunction::new_closure(
        py,
        Some(c"__len__"),
        None,
        move |args: &Bound<'_, PyTuple>, _kw: Option<&Bound<'_, PyDict>>| -> PyResult<usize> {
            Ok(l2.bind(args.py()).len())
        },
    )?;
    let l3 = list.clone().unbind();
    let call = PyCFunction::new_closure(
        py,
        Some(c"__call__"),
        None,
        move |args: &Bound<'_, PyTuple>, _kw: Option<&Bound<'_, PyDict>>| -> PyResult<Py<PyAny>> {
            let py = args.py();
            if args.is_empty() {
                return Err(PyTypeError::new_err(
                    "EnumType.__call__() missing 1 required positional argument: 'value'",
                ));
            }
            let value = args.get_item(args.len() - 1)?;
            for m in l3.bind(py).try_iter()? {
                let m = m?;
                if m.getattr("_value_")?.eq(&value)? {
                    return Ok(m.unbind());
                }
            }
            Err(PyValueError::new_err(format!(
                "{} is not a valid Unit",
                value.repr()?
            )))
        },
    )?;
    let meta_ns = PyDict::new(py);
    meta_ns.set_item("__call__", call)?;
    meta_ns.set_item("__getitem__", getitem)?;
    meta_ns.set_item("__iter__", iter)?;
    meta_ns.set_item("__len__", len)?;
    let meta = type_.call1(("EnumType", (&type_,), meta_ns))?;

    let ns = PyDict::new(py);
    ns.set_item("__module__", "humanize.time")?;
    ns.set_item("__qualname__", "Unit")?;
    for (i, name) in ["__lt__", "__gt__", "__le__", "__ge__"].iter().enumerate() {
        ns.set_item(*name, Bound::new(py, CmpDescriptor { kind: i as u8 })?)?;
    }
    ns.set_item(
        "__repr__",
        Bound::new(py, ReprDescriptor { str_form: false })?,
    )?;
    ns.set_item(
        "__str__",
        Bound::new(py, ReprDescriptor { str_form: true })?,
    )?;
    // Stand-in for `enum.Enum` (not importable here) so the MRO has the same length.
    let base_ns = PyDict::new(py);
    base_ns.set_item("__module__", "enum")?;
    let enum_init = PyCFunction::new_closure(
        py,
        Some(c"__init__"),
        None,
        |args: &Bound<'_, PyTuple>, _kw: Option<&Bound<'_, PyDict>>| -> PyResult<Py<PyAny>> {
            Ok(args.py().None())
        },
    )?;
    base_ns.set_item("__init__", enum_init)?;
    let base = type_.call1(("Enum", (&object,), base_ns))?;
    let cls = meta.call1(("Unit", (&base,), ns))?;
    let new = PyCFunction::new_closure(
        py,
        Some(c"__new__"),
        None,
        move |args: &Bound<'_, PyTuple>, _kw: Option<&Bound<'_, PyDict>>| -> PyResult<()> {
            let name = if args.len() > 1 {
                args.get_item(1)?.str()?.to_string()
            } else {
                String::new()
            };
            if let Ok(ns) = args.get_item(3) {
                if ns.get_type().name()? == "dict" {
                    return Err(PyAttributeError::new_err(
                        "'dict' object has no attribute '_member_names'",
                    ));
                }
            }
            Err(PyTypeError::new_err(format!(
                "<enum '{name}'> cannot extend <enum 'Unit'>"
            )))
        },
    )?;
    let ns_cls = type_
        .call1(("_EnumDict", (py.get_type::<PyDict>(),), PyDict::new(py)))?
        .unbind();
    let prepare = PyCFunction::new_closure(
        py,
        Some(c"__prepare__"),
        None,
        move |args: &Bound<'_, PyTuple>, _kw: Option<&Bound<'_, PyDict>>| -> PyResult<Py<PyAny>> {
            Ok(ns_cls.bind(args.py()).call0()?.unbind())
        },
    )?;
    meta.setattr("__prepare__", prepare)?;
    meta.setattr("__new__", new)?;
    for (i, name) in core::UNIT_NAMES.iter().enumerate() {
        let m = object.call_method1("__new__", (&cls,))?;
        m.setattr("_name_", *name)?;
        m.setattr("_value_", i)?;
        m.setattr("name", *name)?;
        m.setattr("value", i)?;
        cls.setattr(*name, &m)?;
        members.set_item(*name, &m)?;
        list.append(&m)?;
    }
    Ok(cls)
}

pub fn init(root: &Bound<'_, PyModule>, sub: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = root.py();
    let unit = make_unit(py)?;
    let _ = UNIT.set(py, unit.clone().unbind());
    sub.add("Unit", unit)?;

    macro_rules! reg {
        ($f:ident, $root:expr) => {{
            let f = wrap_pyfunction!($f, sub)?;
            f.setattr("__module__", "humanize.time")?;
            let name = f.getattr("__name__")?.extract::<String>()?;
            sub.add(&name, &f)?;
            if $root {
                root.add(&name, &f)?;
            }
        }};
    }
    reg!(naturaldelta, true);
    reg!(naturaltime, true);
    reg!(naturalday, true);
    reg!(naturaldate, true);
    reg!(precisedelta, true);
    reg!(py_now, false);
    reg!(py_abs_timedelta, false);
    reg!(py_date_and_delta, false);
    reg!(py_convert_aware, false);
    reg!(py_rounding_by_fmt, false);
    reg!(py_quotient_and_remainder, false);
    reg!(py_suitable_minimum_unit, false);
    reg!(py_suppress_lower_units, false);
    sub.add("TYPE_CHECKING", false)?;
    sub.add(
        "__all__",
        vec![
            "naturaldate",
            "naturalday",
            "naturaldelta",
            "naturaltime",
            "precisedelta",
        ],
    )?;
    Ok(())
}
