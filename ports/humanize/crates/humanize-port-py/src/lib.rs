//! Thin Python layer over humanize-port-core. Python-specific behavior belongs here.
#![forbid(unsafe_code)]

mod catalogs;
mod filesize;
mod i18n;
mod lists;
mod number;
mod portwright_submodules;
mod time;

use pyo3::prelude::*;
use pyo3::types::PyModule;

const ROOT_ALL: [&str; 20] = [
    "__version__",
    "activate",
    "apnumber",
    "clamp",
    "deactivate",
    "decimal_separator",
    "fractional",
    "intcomma",
    "intword",
    "metric",
    "natural_list",
    "naturaldate",
    "naturalday",
    "naturaldelta",
    "naturalsize",
    "naturaltime",
    "ordinal",
    "precisedelta",
    "scientific",
    "thousands_separator",
];

const SUBMODULES: [&str; 6] = ["_version", "filesize", "i18n", "lists", "number", "time"];

#[pymodule(name = "humanize")]
fn module_init(root: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = root.py();
    let version = "4.17.0";
    root.add("__version__", version)?;

    let mut subs = Vec::new();
    for name in SUBMODULES {
        let sub = PyModule::new(py, name)?;
        root.add_submodule(&sub)?;
        subs.push(sub);
    }
    // `humanize._version` module content.
    subs[0].add("__version__", version)?;
    subs[0].add("version", version)?;
    subs[0].add("__version_tuple__", (4, 17, 0))?;
    subs[0].add("version_tuple", (4, 17, 0))?;
    subs[0].add(
        "__all__",
        (
            "__version__",
            "__version_tuple__",
            "version",
            "version_tuple",
        ),
    )?;

    filesize::init(root, &subs[1])?;
    i18n::init(root, &subs[2])?;
    lists::init(root, &subs[3])?;
    number::init(root, &subs[4])?;
    time::init(root, &subs[5])?;

    // Temporary scaffold: skip names no task has defined yet (see run decisions).
    let mut all: Vec<&str> = Vec::new();
    for name in ROOT_ALL.iter().chain(SUBMODULES.iter()) {
        if root.hasattr(*name)? {
            all.push(name);
        }
    }
    root.add("__all__", pyo3::types::PyList::new(py, all)?)?;
    portwright_submodules::register_submodules(root)?;
    Ok(())
}
