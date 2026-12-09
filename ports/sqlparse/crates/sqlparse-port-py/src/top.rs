//! Python bindings for the top-level functions of `sqlparse`.

use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList, PyString, PyTuple};

use pyo3::sync::PyOnceLock;

use crate::engine::PyFilterStack;

static ROOT: PyOnceLock<Py<PyModule>> = PyOnceLock::new();

/// The top-level `sqlparse` module.
pub(crate) fn root(py: Python<'_>) -> PyResult<Bound<'_, PyModule>> {
    ROOT.get(py)
        .map(|m| m.bind(py).clone())
        .ok_or_else(|| pyo3::exceptions::PyRuntimeError::new_err("module not initialised"))
}

/// Parses sql statements from file-like object.
#[pyfunction]
#[pyo3(signature = (stream, encoding=None))]
fn parsestream<'py>(
    py: Python<'py>,
    stream: Bound<'py, PyAny>,
    encoding: Option<Bound<'py, PyAny>>,
) -> PyResult<Bound<'py, PyAny>> {
    let stack = py.get_type::<PyFilterStack>().call0()?;
    stack.call_method0("enable_grouping")?;
    stack.call_method1("run", (stream, encoding))
}

/// Parse sql and return a list of statements.
#[pyfunction]
#[pyo3(signature = (sql, encoding=None))]
fn parse<'py>(
    py: Python<'py>,
    sql: Bound<'py, PyAny>,
    encoding: Option<Bound<'py, PyAny>>,
) -> PyResult<Bound<'py, PyTuple>> {
    let gen = parsestream(py, sql, encoding)?;
    let items = gen.try_iter()?.collect::<PyResult<Vec<_>>>()?;
    PyTuple::new(py, items)
}

/// Split *sql* into single statements.
#[pyfunction]
#[pyo3(signature = (sql, encoding=None, strip_semicolon=None))]
fn split<'py>(
    py: Python<'py>,
    sql: Bound<'py, PyAny>,
    encoding: Option<Bound<'py, PyAny>>,
    strip_semicolon: Option<Bound<'py, PyAny>>,
) -> PyResult<Bound<'py, PyList>> {
    let kwargs = PyDict::new(py);
    kwargs.set_item(
        "strip_semicolon",
        strip_semicolon.unwrap_or(false.into_pyobject(py)?.to_owned().into_any()),
    )?;
    let stack = py.get_type::<PyFilterStack>().call((), Some(&kwargs))?;
    let gen = stack.call_method1("run", (sql, encoding))?;
    let out = PyList::empty(py);
    for stmt in gen.try_iter()? {
        out.append(stmt?.str()?.call_method0("strip")?)?;
    }
    Ok(out)
}

/// Format *sql* according to *options*.
#[pyfunction]
#[pyo3(signature = (sql, encoding=None, **options))]
fn format<'py>(
    py: Python<'py>,
    sql: Bound<'py, PyAny>,
    encoding: Option<Bound<'py, PyAny>>,
    options: Option<Bound<'py, PyDict>>,
) -> PyResult<Bound<'py, PyAny>> {
    let stack = py.get_type::<PyFilterStack>().call0()?;
    let options = match options {
        Some(o) => o,
        None => PyDict::new(py),
    };
    let options = crate::formatter::validate_options(options.into_any())?;
    let stack = crate::formatter::build_filter_stack(stack, options)?;
    let serializer = root(py)?
        .getattr("filters")?
        .getattr("SerializerUnicode")?
        .call0()?;
    stack
        .getattr("postprocess")?
        .call_method1("append", (serializer,))?;
    let gen = stack.call_method1("run", (sql, encoding))?;
    PyString::new(py, "").call_method1("join", (gen,))
}

/// Fill the module `top`.
pub fn populate(module: &Bound<'_, PyModule>) -> PyResult<()> {
    let _ = ROOT.set(module.py(), module.clone().unbind());
    module.add_function(wrap_pyfunction!(parse, module)?)?;
    module.add_function(wrap_pyfunction!(parsestream, module)?)?;
    module.add_function(wrap_pyfunction!(split, module)?)?;
    module.add_function(wrap_pyfunction!(format, module)?)?;
    Ok(())
}
