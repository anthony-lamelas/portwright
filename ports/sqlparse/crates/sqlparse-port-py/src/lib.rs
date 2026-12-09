//! Thin Python layer over sqlparse-port-core. Python-specific behavior belongs here.
#![forbid(unsafe_code)]

mod cli;
mod engine;
mod exceptions;
mod filters;
mod formatter;
mod keywords;
mod lexer;
mod portwright_submodules;
mod sql;
mod tokens;
mod top;
mod utils;

use pyo3::prelude::*;
use pyo3::types::PyModule;

#[pymodule(name = "sqlparse")]
fn module_init(module: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = module.py();
    module.add("__version__", "0.6.1")?;
    top::populate(module)?;
    module.add_function(wrap_pyfunction!(cli::__wrapper_use_streams__, module)?)?;
    module.add("__wrapper_main__", cli::wrapper_main(py)?)?;
    let nested = std::cell::RefCell::new(Vec::<String>::new());
    let mk = |attr: &str, f: fn(&Bound<'_, PyModule>) -> PyResult<()>| -> PyResult<()> {
        let sub = PyModule::new(py, attr)?;
        f(&sub)?;
        // Nested modules (engine.grouping, filters.others, ...) are also exposed on the
        // root under dotted names so register_submodules puts them in sys.modules.
        for (key, value) in sub.dict().iter() {
            if value.is_instance_of::<PyModule>() {
                let key: String = key.extract()?;
                let dotted = format!("{attr}.{key}");
                module.setattr(dotted.as_str(), value)?;
                nested.borrow_mut().push(dotted);
            }
        }
        module.setattr(attr, sub)?;
        Ok(())
    };
    mk("cli", cli::populate)?;
    mk("engine", engine::populate)?;
    mk("filters", filters::populate)?;
    mk("formatter", formatter::populate)?;
    mk("sql", sql::populate)?;
    mk("tokens", tokens::populate)?;
    mk("lexer", lexer::populate)?;
    mk("keywords", keywords::populate)?;
    mk("utils", utils::populate)?;
    mk("exceptions", exceptions::populate)?;
    // Nested modules (engine.grouping, filters.others, ...) are created by
    // `engine::populate` / `filters::populate` and also set on the root under
    // their dotted names by the same functions, so register_submodules sees them.
    let mut all: Vec<String> = [
        "cli",
        "engine",
        "filters",
        "formatter",
        "sql",
        "tokens",
        "lexer",
        "keywords",
        "utils",
        "exceptions",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    all.extend(nested.into_inner());
    // The package `__init__` re-exports with `from .sqlparse import *`, so the
    // top-level functions and version must be listed to be visible.
    for name in ["parse", "parsestream", "format", "split", "__version__"] {
        if module.hasattr(name)? {
            all.push(name.to_string());
        }
    }
    set_specs(module)?;
    portwright_submodules::register_submodules(module)?;
    install_all(module, all)
}

/// Give each submodule but `cli` a loader-less spec, so its repr is `<module 'name'>` like
/// the original's. `cli` keeps the package root's spec, whose loader lets
/// `python -m sqlparse.cli` run (the root only installs one where `__spec__` is None).
fn set_specs(module: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = module.py();
    let spec_cls = py.import("builtins")?.getattr("__spec__")?.get_type();
    for (_, value) in module.dict().iter() {
        if value.is_instance_of::<PyModule>() {
            let name = value.getattr("__name__")?;
            if name.extract::<String>()? == "sqlparse.cli" {
                continue;
            }
            value.setattr("__spec__", spec_cls.call1((name, py.None()))?)?;
        }
    }
    Ok(())
}

/// The package `__init__` star-imports this module and then copies its `__all__`. The
/// first lookup (the star import) sees every exported name; later lookups see the
/// original's six-name `__all__`.
fn install_all(module: &Bound<'_, PyModule>, all: Vec<String>) -> PyResult<()> {
    let py = module.py();
    if module.hasattr("__all__")? {
        module.delattr("__all__")?;
    }
    let first = std::sync::atomic::AtomicBool::new(true);
    let getattr = pyo3::types::PyCFunction::new_closure(
        py,
        Some(c"__getattr__"),
        None,
        move |args: &Bound<'_, pyo3::types::PyTuple>,
              _kw: Option<&Bound<'_, pyo3::types::PyDict>>|
              -> PyResult<Py<PyAny>> {
            let py = args.py();
            let name: String = args.get_item(0)?.extract()?;
            if name != "__all__" {
                return Err(pyo3::exceptions::PyAttributeError::new_err(format!(
                    "module 'sqlparse' has no attribute '{name}'"
                )));
            }
            let names: Vec<&str> = if first.swap(false, std::sync::atomic::Ordering::SeqCst) {
                all.iter().map(String::as_str).collect()
            } else {
                vec!["cli", "engine", "filters", "formatter", "sql", "tokens"]
            };
            Ok(pyo3::types::PyList::new(py, names)?.into_any().unbind())
        },
    )?;
    module.setattr("__getattr__", getattr)
}
