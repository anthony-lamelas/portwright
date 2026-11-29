//! Thin Python layer over pytimeparse-port-core. Python-specific behavior belongs here.
#![forbid(unsafe_code)]

mod portwright_submodules;

use pyo3::exceptions::PyTypeError;
use pyo3::prelude::*;
use pyo3::types::{PyList, PyString};
use pytimeparse_port_core::{self as core, Seconds};

const VERSION: &str = "1.1.10";

/// `str` to code points, keeping lone surrogates.
fn code_points(s: &Bound<'_, PyString>) -> PyResult<Vec<u32>> {
    // Fast path: valid UTF-8 (no lone surrogates).
    if let Ok(t) = s.to_str() {
        return Ok(t.chars().map(u32::from).collect());
    }
    let bytes: Vec<u8> = s
        .call_method1("encode", ("utf-32-le", "surrogatepass"))?
        .extract()?;
    Ok(bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| u32::from_le_bytes(*c))
        .collect())
}

/// `granularity == "minutes"` for `str`, `None`, or any other object.
fn is_minutes(obj: &Bound<'_, PyAny>) -> PyResult<bool> {
    if let Ok(s) = obj.cast::<PyString>() {
        Ok(s.to_str().is_ok_and(|t| t == "minutes"))
    } else if obj.is_none() {
        Ok(false)
    } else {
        obj.eq("minutes")
    }
}

/// Parse a time expression, returning it as a number of seconds.
#[pyfunction]
#[pyo3(signature = (sval, granularity = None))]
fn timeparse(
    py: Python<'_>,
    sval: &Bound<'_, PyAny>,
    granularity: Option<&Bound<'_, PyAny>>,
) -> PyResult<Py<PyAny>> {
    let Ok(text) = sval.cast::<PyString>() else {
        if sval.cast::<pyo3::types::PyBytes>().is_ok()
            || sval.cast::<pyo3::types::PyByteArray>().is_ok()
            || sval.cast::<pyo3::types::PyMemoryView>().is_ok()
        {
            return Err(PyTypeError::new_err(
                "cannot use a string pattern on a bytes-like object",
            ));
        }
        let ty = sval.get_type().name()?;
        return Err(PyTypeError::new_err(format!(
            "expected string or bytes-like object, got '{ty}'"
        )));
    };
    let chars = code_points(text)?;
    let parsed = core::parse_with(&chars, || match granularity {
        Some(g) => is_minutes(g),
        None => Ok(false),
    })?;
    Ok(match parsed {
        None => py.None(),
        Some(Seconds::Int(i)) => match i64::try_from(&i) {
            Ok(v) => v.into_pyobject(py)?.into_any().unbind(),
            Err(_) => i.into_pyobject(py)?.into_any().unbind(),
        },
        Some(Seconds::Float(f)) => f.into_pyobject(py)?.into_any().unbind(),
    })
}

#[pymodule(name = "pytimeparse")]
fn module_init(module: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = module.py();
    let sub = PyModule::new(py, "timeparse")?;
    sub.add_function(wrap_pyfunction!(timeparse, &sub)?)?;
    for (name, value) in [
        ("SIGN", core::SIGN),
        ("WEEKS", core::WEEKS),
        ("DAYS", core::DAYS),
        ("HOURS", core::HOURS),
        ("MINS", core::MINS),
        ("SECS", core::SECS),
        ("SEPARATORS", core::SEPARATORS),
        ("SECCLOCK", core::SECCLOCK),
        ("MINCLOCK", core::MINCLOCK),
        ("HOURCLOCK", core::HOURCLOCK),
        ("DAYCLOCK", core::DAYCLOCK),
    ] {
        sub.add(name, value)?;
    }
    sub.add("TIMEFORMATS", PyList::new(py, core::timeformats())?)?;
    module.add_submodule(&sub)?;
    module.add("parse", sub.getattr("timeparse")?)?;
    module.add("__version__", VERSION)?;
    module.add(
        "__all__",
        PyList::new(py, ["parse", "timeparse", "__version__"])?,
    )?;
    portwright_submodules::register_submodules(module)?;
    Ok(())
}
