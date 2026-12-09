//! Python bindings for `sqlparse.exceptions`.

use pyo3::exceptions::PyException;
use pyo3::prelude::*;

pyo3::create_exception!(
    sqlparse.exceptions,
    SQLParseError,
    PyException,
    "Base class for exceptions in this module."
);

/// Fill the module `exceptions`.
pub fn populate(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.setattr("__name__", "sqlparse.exceptions")?;
    module.add("SQLParseError", module.py().get_type::<SQLParseError>())?;
    Ok(())
}
