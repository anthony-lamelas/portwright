//! Thin Python layer over tomli-port-core. Python-specific behavior belongs here.
#![forbid(unsafe_code)]

mod api;
mod decode_error;
mod portwright_submodules;

use pyo3::prelude::*;
use pyo3::types::{PyModule, PyTuple};

#[pymodule(name = "tomli")]
fn module_init(module: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = module.py();
    module.add_class::<decode_error::TomlDecodeError>()?;
    module.add_function(api::wrapped_loads(module)?)?;
    module.add_function(api::wrapped_load(module)?)?;
    module.setattr("__version__", "2.5.0")?;
    module.setattr("__wrapper_names__", PyTuple::new(py, ["__version__"])?)?;
    module.setattr(
        "__all__",
        PyTuple::new(py, ["loads", "load", "TOMLDecodeError"])?,
    )?;
    let types_mod = PyModule::new(py, "_types")?;
    let str_type = py.get_type::<pyo3::types::PyString>();
    types_mod.setattr("ParseFloat", py.import("builtins")?.getattr("callable")?)?;
    let key_params = PyTuple::new(py, [str_type.into_any(), py.Ellipsis().into_bound(py)])?;
    types_mod.setattr("Key", py.get_type::<PyTuple>().get_item(key_params)?)?;
    types_mod.setattr("Pos", py.get_type::<pyo3::types::PyInt>())?;
    types_mod.setattr("__name__", "tomli._types")?;
    module.setattr("_types", types_mod)?;
    portwright_submodules::register_submodules(module)?;
    let _ = std::any::type_name::<tomli_port_core::Value>();
    Ok(())
}
