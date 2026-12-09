//! Python bindings for `dateutil.zoneinfo.rebuild`.

use pyo3::prelude::*;
use pyo3::types::{PyCFunction, PyDict, PyList, PyTuple};

use super::tz_core::{bind, none, Ns};

const WARNING_DOC: &str = "Warning raised by :func:`rebuild`, which no longer does anything.\n\n    A warnings filter turns this into an error by default. To keep calling\n    :func:`rebuild` as a no-op, filter it out, e.g.::\n\n        warnings.filterwarnings(\n            \"ignore\", category=dateutil.zoneinfo.rebuild.RebuildDeprecationWarning\n        )\n    ";

const REBUILD_DOC: &str = "Formerly rebuilt the zoneinfo tarball bundled with ``dateutil``.\n\n    ``dateutil`` no longer ships a zoneinfo tarball; it reads time zone data\n    from the system and from the `tzdata <https://pypi.org/project/tzdata/>`_\n    package instead. This function now does nothing except raise\n    :class:`RebuildDeprecationWarning`, which is an error unless a warnings\n    filter says otherwise.\n\n    .. deprecated:: 3.0.0\n    ";

/// Add this task's classes, functions and constants to its module.
pub fn populate(module: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = module.py();
    let builtins = py.import("builtins")?;
    let ns = Ns::new(py, "dateutil.zoneinfo.rebuild", WARNING_DOC)?;
    let category = ns.build(
        "RebuildDeprecationWarning",
        &[builtins.getattr("FutureWarning")?],
        None,
    )?;
    let cat = category.clone().unbind();
    let func = PyCFunction::new_closure(
        py,
        Some(c"rebuild"),
        Some(c"Formerly rebuilt the zoneinfo tarball bundled with ``dateutil``."),
        move |args: &Bound<'_, PyTuple>,
              kwargs: Option<&Bound<'_, PyDict>>|
              -> PyResult<Py<PyAny>> {
            let py = args.py();
            bind(
                "rebuild",
                &["filename", "tag", "format", "zonegroups", "metadata"],
                1,
                args,
                kwargs,
            )?;
            let category = cat.bind(py);
            let msg = c"dateutil.zoneinfo.rebuild() no longer does anything, because dateutil no longer ships a zoneinfo tarball. Use the tzdata package or the system time zone data instead.";
            // The original appends an "error" filter first, so a warning no
            // filter claims becomes an exception. The "default" action, which
            // only applies when no filter matched, records the warning in
            // the caller's `__warningregistry__`; detect that.
            PyErr::warn(py, category, msg, 1)?;
            let text = msg.to_string_lossy().into_owned();
            let globals = py.import("builtins")?.getattr("globals")?.call0()?;
            let recorded = match globals.get_item("__warningregistry__") {
                Ok(reg) => reg.try_iter()?.any(|k| {
                    k.and_then(|k| k.get_item(0))
                        .and_then(|t| t.extract::<String>())
                        .is_ok_and(|t| t == text)
                }),
                Err(_) => false,
            };
            if recorded {
                return Err(PyErr::from_value(category.call1((text,))?));
            }
            Ok(none(py).unbind())
        },
    )?;
    let _ = REBUILD_DOC;
    module.add("RebuildDeprecationWarning", category)?;
    module.add("rebuild", func)?;
    module.add(
        "__all__",
        PyList::new(py, ["rebuild", "RebuildDeprecationWarning"])?,
    )?;
    Ok(())
}
