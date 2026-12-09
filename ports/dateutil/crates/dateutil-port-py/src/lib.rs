//! Thin Python layer over dateutil-port-core. Python-specific behavior belongs here.
#![forbid(unsafe_code)]

mod mods;
mod portwright_submodules;

use pyo3::exceptions::PyImportError;
use pyo3::prelude::*;
use pyo3::types::{PyCFunction, PyDict, PyModule, PyTuple};

fn sub<'py>(py: Python<'py>, name: &str) -> PyResult<Bound<'py, PyModule>> {
    PyModule::new(py, name)
}

#[pymodule(name = "dateutil")]
fn module_init(module: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = module.py();

    let easter = sub(py, "dateutil.easter")?;
    mods::easter::populate(&easter)?;
    let relativedelta = sub(py, "dateutil.relativedelta")?;
    mods::relativedelta::populate(&relativedelta)?;
    let utils = sub(py, "dateutil.utils")?;
    mods::utils::populate(&utils)?;
    let rrule = sub(py, "dateutil.rrule")?;
    mods::rrule::populate(&rrule)?;

    // dateutil.tz and dateutil.tz.tz hold the same objects.
    let tz = sub(py, "dateutil.tz")?;
    let tz_tz = sub(py, "dateutil.tz.tz")?;
    mods::tz_core::populate(&tz, &tz_tz)?;
    mods::tz_file::populate(&tz, &tz_tz)?;
    mods::tz_parser::populate(&tz, &tz_tz)?;
    tz.setattr("tz", &tz_tz)?;

    let parser = sub(py, "dateutil.parser")?;
    mods::parser_mod::populate(&parser)?;
    let isoparser = sub(py, "dateutil.parser.isoparser")?;
    mods::isoparser::populate(&isoparser)?;
    parser.add("isoparser", &isoparser)?;

    let rebuild = sub(py, "dateutil.zoneinfo.rebuild")?;
    mods::zoneinfo_rebuild::populate(&rebuild)?;

    let tzdata_impl = sub(py, "dateutil._tzdata_impl")?;
    mods::tzdata_impl::populate_impl(&tzdata_impl)?;
    let version = sub(py, "dateutil._version")?;
    mods::tzdata_impl::populate_version(&version)?;

    for (name, m) in [
        ("easter", &easter),
        ("parser", &parser),
        ("relativedelta", &relativedelta),
        ("rrule", &rrule),
        ("tz", &tz),
        ("utils", &utils),
        ("_tzdata_impl", &tzdata_impl),
        ("_version", &version),
    ] {
        module.add(name, m)?;
    }
    // Nested modules: the dotted attribute names make register_submodules create
    // sys.modules["dateutil.tz.tz"] etc. They are not in __all__.
    module.add("tz.tz", &tz_tz)?;
    module.add("parser.isoparser", &isoparser)?;
    module.add("zoneinfo.rebuild", &rebuild)?;
    module.add("tz._tzfile", tz.getattr("_tzfile")?)?;
    module.add("tz._tzpath", tz.getattr("_tzpath")?)?;
    module.add("parser._parser", parser.getattr("_parser")?)?;
    module.add("__version__", "4.0.0")?;
    // Registered first so `__all__` (set last) lists only the original's names; `zoneinfo`
    // is importable but, as in the original, not part of `__all__`.
    portwright_submodules::register_submodules(module)?;
    module.add(
        "__all__",
        vec!["easter", "parser", "relativedelta", "rrule", "tz", "utils"],
    )?;
    // Names the original's root has outside `__all__`; the package shim copies them.
    module.setattr("__wrapper_names__", ("__version__",))?;
    // `dateutil.zoneinfo` is built, and warns, when first imported.
    module.setattr("__wrapper_lazy__", ("zoneinfo",))?;
    let rebuild = rebuild.unbind();
    let load = PyCFunction::new_closure(
        py,
        Some(c"__wrapper_load__"),
        None,
        move |args: &Bound<'_, PyTuple>, _kw: Option<&Bound<'_, PyDict>>| -> PyResult<Py<PyAny>> {
            let py = args.py();
            let name: String = args.get_item(0)?.extract()?;
            let stacklevel: i32 = args.get_item(1)?.extract()?;
            if name != "zoneinfo" {
                return Err(PyImportError::new_err(format!("No module named {name:?}")));
            }
            let zoneinfo = sub(py, "dateutil.zoneinfo")?;
            mods::zoneinfo::populate(&zoneinfo)?;
            zoneinfo.add("rebuild", rebuild.bind(py))?;
            mods::zoneinfo::warn_deprecated_import(py, stacklevel)?;
            Ok(zoneinfo.into_any().unbind())
        },
    )?;
    module.setattr("__wrapper_load__", load)?;
    Ok(())
}
