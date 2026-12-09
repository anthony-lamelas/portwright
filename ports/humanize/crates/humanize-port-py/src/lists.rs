//! Python bindings for `humanize.lists`.
use pyo3::prelude::*;

use humanize_port_core::lists::join_natural;

/// Convert an iterable of items into a human-readable string with commas and 'and'.
#[pyfunction]
fn natural_list<'py>(items: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    let py = items.py();
    let mut strs = Vec::new();
    for item in items.try_iter()? {
        strs.push(item?.str()?);
    }
    // Fast path through the core; lone surrogates can't be a Rust `String`.
    let valid: Result<Vec<String>, _> =
        strs.iter().map(|s| s.to_str().map(str::to_owned)).collect();
    if let Ok(v) = valid {
        return Ok(join_natural(&v).into_pyobject(py)?.into_any());
    }
    let n = strs.len();
    if n == 1 {
        return Ok(strs[0].clone().into_any());
    }
    let head = pyo3::types::PyString::new(py, ", ").call_method1("join", (&strs[..n - 1],))?;
    let tail = pyo3::types::PyString::new(py, " and ");
    if n == 2 {
        return strs[0].add(tail)?.add(&strs[1]);
    }
    head.add(tail)?.add(&strs[n - 1])
}

pub fn init(root: &Bound<'_, PyModule>, sub: &Bound<'_, PyModule>) -> PyResult<()> {
    let f = wrap_pyfunction!(natural_list, sub)?;
    f.setattr("__module__", "humanize.lists")?;
    sub.add("natural_list", &f)?;
    sub.add("TYPE_CHECKING", false)?;
    root.add("natural_list", &f)?;
    sub.add("__all__", vec!["natural_list"])?;
    Ok(())
}
