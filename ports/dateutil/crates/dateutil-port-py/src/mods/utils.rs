//! Python bindings for the `utils` task.

use pyo3::prelude::*;
use pyo3::types::PyDict;

/// Midnight of the current day, in `tzinfo` if given.
#[pyfunction]
#[pyo3(signature = (tzinfo=None))]
fn today<'py>(py: Python<'py>, tzinfo: Option<Bound<'py, PyAny>>) -> PyResult<Bound<'py, PyAny>> {
    let dtm = py.import("datetime")?;
    let tz = match tzinfo {
        Some(t) => t,
        None => py.None().into_bound(py),
    };
    let dt = dtm.getattr("datetime")?.call_method1("now", (&tz,))?;
    let kwargs = PyDict::new(py);
    kwargs.set_item("tzinfo", &tz)?;
    let t = dtm.getattr("time")?.call((0,), Some(&kwargs))?;
    dtm.getattr("datetime")?
        .call_method1("combine", (dt.call_method0("date")?, t))
}

/// Set `tzinfo` on naive datetimes only.
#[pyfunction]
fn default_tzinfo<'py>(
    dt: Bound<'py, PyAny>,
    tzinfo: Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyAny>> {
    if !dt.getattr("tzinfo")?.is_none() {
        return Ok(dt);
    }
    let kwargs = PyDict::new(dt.py());
    kwargs.set_item("tzinfo", tzinfo)?;
    dt.call_method("replace", (), Some(&kwargs))
}

/// Whether two datetimes differ by at most `delta`.
#[pyfunction]
fn within_delta<'py>(
    dt1: Bound<'py, PyAny>,
    dt2: Bound<'py, PyAny>,
    delta: Bound<'py, PyAny>,
) -> PyResult<bool> {
    let py = dt1.py();
    let delta = py.import("builtins")?.getattr("abs")?.call1((delta,))?;
    let difference = dt1.sub(dt2)?;
    let neg = delta.neg()?;
    // chained comparison: -delta <= difference <= delta
    let first = neg.le(&difference)?;
    if !first {
        return Ok(false);
    }
    difference.le(&delta)
}

/// Add this task's classes, functions and constants to its module.
pub fn populate(module: &Bound<'_, PyModule>) -> PyResult<()> {
    for f in [
        wrap_pyfunction!(today, module)?,
        wrap_pyfunction!(default_tzinfo, module)?,
        wrap_pyfunction!(within_delta, module)?,
    ] {
        f.setattr("__module__", "dateutil.utils")?;
        module.add_function(f)?;
    }
    Ok(())
}
