//! Thin Python layer over dateutil-port-core. Python-specific behavior belongs here.
#![forbid(unsafe_code)]

mod mods;
mod portwright_submodules;

use pyo3::prelude::*;
use pyo3::types::PyModule;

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
    tz.add("tz", &tz_tz)?;

    let parser = sub(py, "dateutil.parser")?;
    mods::parser_mod::populate(&parser)?;
    let isoparser = sub(py, "dateutil.parser.isoparser")?;
    mods::isoparser::populate(&isoparser)?;
    parser.add("isoparser", &isoparser)?;

    let zoneinfo = sub(py, "dateutil.zoneinfo")?;
    mods::zoneinfo::populate(&zoneinfo)?;
    let rebuild = sub(py, "dateutil.zoneinfo.rebuild")?;
    mods::zoneinfo_rebuild::populate(&rebuild)?;
    zoneinfo.add("rebuild", &rebuild)?;

    for (name, m) in [
        ("easter", &easter),
        ("parser", &parser),
        ("relativedelta", &relativedelta),
        ("rrule", &rrule),
        ("tz", &tz),
        ("utils", &utils),
        ("zoneinfo", &zoneinfo),
    ] {
        module.add(name, m)?;
    }
    // Nested modules: the dotted attribute names make register_submodules create
    // sys.modules["dateutil.tz.tz"] etc. They are not in __all__.
    module.add("tz.tz", &tz_tz)?;
    module.add("parser.isoparser", &isoparser)?;
    module.add("zoneinfo.rebuild", &rebuild)?;
    // `import dateutil.zoneinfo` works as in the original, where it is lazily imported.
    module.add(
        "__all__",
        vec![
            "easter",
            "parser",
            "relativedelta",
            "rrule",
            "tz",
            "utils",
            "zoneinfo",
        ],
    )?;
    portwright_submodules::register_submodules(module)?;
    Ok(())
}
