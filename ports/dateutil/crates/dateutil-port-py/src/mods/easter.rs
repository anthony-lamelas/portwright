//! Python bindings for the `easter` task.

use dateutil_port_core::easter::{easter_float, easter_int};
use dateutil_port_core::error::DateutilError;
use pyo3::exceptions::{PyOverflowError, PyTypeError, PyValueError, PyZeroDivisionError};
use pyo3::prelude::*;
use pyo3::pyclass::CompareOp;
use pyo3::types::{PyBytes, PyDate, PyFloat, PyInt, PyString};

fn map_err(e: DateutilError) -> PyErr {
    match e {
        DateutilError::Overflow(m) => PyOverflowError::new_err(m),
        DateutilError::ZeroDivision(m) => PyZeroDivisionError::new_err(m),
        other => PyValueError::new_err(other.to_string()),
    }
}

fn type_name(obj: &Bound<'_, PyAny>) -> String {
    obj.get_type()
        .name()
        .map(|n| n.to_string())
        .unwrap_or_default()
}

/// The `method` argument: `None` inside means "omitted"; an explicit Python `None` is kept.
struct MethodArg<'py>(Option<Bound<'py, PyAny>>);

impl<'a, 'py> FromPyObject<'a, 'py> for MethodArg<'py> {
    type Error = PyErr;

    fn extract(obj: Borrowed<'a, 'py, PyAny>) -> Result<Self, Self::Error> {
        Ok(Self(Some(obj.to_owned())))
    }
}

/// `easter(year, method=EASTER_WESTERN)`: the date of Easter Sunday.
#[pyfunction]
#[pyo3(signature = (year, method=MethodArg(None)))]
fn easter<'py>(
    py: Python<'py>,
    year: &Bound<'py, PyAny>,
    method: MethodArg<'py>,
) -> PyResult<Bound<'py, PyDate>> {
    let default = 3_i64.into_pyobject(py)?.into_any();
    let method = method.0.as_ref().unwrap_or(&default);
    // `1 <= method <= 3`
    let one = 1_i64.into_pyobject(py)?;
    let three = 3_i64.into_pyobject(py)?;
    let ok = one
        .as_any()
        .rich_compare(method, CompareOp::Le)?
        .is_truthy()?
        && method.rich_compare(&three, CompareOp::Le)?.is_truthy()?;
    if !ok {
        return Err(PyValueError::new_err("invalid method"));
    }
    let m: f64 = method.extract()?;
    let (y, mo, d) = if year.is_instance_of::<PyFloat>() {
        easter_float(year.extract::<f64>()?, m).map_err(map_err)?
    } else if year.is_instance_of::<PyInt>() {
        match year.extract::<i64>() {
            Ok(v) => easter_int(i128::from(v), m).map_err(map_err)?,
            Err(_) => {
                return Err(PyOverflowError::new_err(
                    "Python int too large to convert to C long",
                ))
            }
        }
    } else if year.is_instance_of::<PyString>() {
        return Err(PyTypeError::new_err(
            "not all arguments converted during string formatting",
        ));
    } else if year.is_instance_of::<PyBytes>() {
        return Err(PyTypeError::new_err(
            "not all arguments converted during bytes formatting",
        ));
    } else {
        return Err(PyTypeError::new_err(format!(
            "unsupported operand type(s) for %: '{}' and 'int'",
            type_name(year)
        )));
    };
    PyDate::new(py, y, mo, d)
}

/// Add this task's classes, functions and constants to its module.
pub fn populate(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add_function(wrap_pyfunction!(easter, module)?)?;
    module.add("EASTER_JULIAN", 1)?;
    module.add("EASTER_ORTHODOX", 2)?;
    module.add("EASTER_WESTERN", 3)?;
    Ok(())
}
