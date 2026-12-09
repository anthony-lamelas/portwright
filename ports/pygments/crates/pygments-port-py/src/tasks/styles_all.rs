//! Python layer of plan task `styles_all`: `pygments.styles` and every built-in style module.
//!
//! The style classes are created at registration through `StyleMeta` from the
//! data tables in the core, so users can subclass them like upstream's.

use std::sync::OnceLock;

use pygments_port_core::styles_data::{MODULES, STYLE_MAP};
use pygments_port_core::styles_model::{StyleClass, Val, SOLARIZED_TEMPLATE};
use pygments_port_core::TokenType;
use pyo3::exceptions::PyTypeError;
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList, PyString, PyTuple};

use super::core_misc::token_to_py;
use crate::Mods;

static BUILT: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());

static STYLES_MOD: OnceLock<Py<PyAny>> = OnceLock::new();

fn token_obj(py: Python<'_>, path: &str) -> Py<PyAny> {
    let below = path.strip_prefix("Token").unwrap_or(path);
    token_to_py(py, TokenType::from_path(below.trim_start_matches('.')))
}

fn val_to_py(py: Python<'_>, v: &Val) -> PyResult<Py<PyAny>> {
    Ok(match v {
        Val::Str(s) => PyString::new(py, s).into_any().unbind(),
        Val::Bool(b) => pyo3::types::PyBool::new(py, *b)
            .to_owned()
            .into_any()
            .unbind(),
        Val::Int(i) => i.into_pyobject(py)?.into_any().unbind(),
        Val::Dict(d) => {
            let out = PyDict::new(py);
            for (k, x) in *d {
                out.set_item(k, x)?;
            }
            out.into_any().unbind()
        }
        Val::Token(p) => token_obj(py, p),
    })
}

fn build_class(
    py: Python<'_>,
    meta: &Bound<'_, PyAny>,
    module: &Bound<'_, PyModule>,
    leaf: &str,
    c: &StyleClass,
    style_base: &Bound<'_, PyAny>,
) -> PyResult<()> {
    let base = match c.base {
        Some(b) => module.getattr(b)?,
        None => style_base.clone(),
    };
    let dct = PyDict::new(py);
    dct.set_item("__module__", format!("pygments.styles.{leaf}"))?;
    dct.set_item("__qualname__", c.name)?;
    dct.set_item("__doc__", c.doc)?;
    for (k, v) in c.attrs {
        dct.set_item(k, val_to_py(py, v)?)?;
    }
    let styles = PyDict::new(py);
    for (k, v) in c.styles {
        styles.set_item(token_obj(py, k), v)?;
    }
    dct.set_item("styles", styles)?;
    let cls = meta.call1((c.name, PyTuple::new(py, [base])?, dct))?;
    module.add(c.name, cls)?;
    Ok(())
}

#[doc = r####"
    Return a style class by its short name. The names of the builtin styles
    are listed in :data:`pygments.styles.STYLE_MAP`.

    Will raise :exc:`pygments.util.ClassNotFound` if no style of that name is
    found.
    "####]
#[pyfunction]
fn get_style_by_name(py: Python<'_>, name: &Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    let Ok(s) = name.cast::<PyString>() else {
        name.hash()?;
        return Err(PyTypeError::new_err(format!(
            "can only concatenate str (not \"{}\") to str",
            name.get_type().name()?
        )));
    };
    let styles = STYLES_MOD
        .get()
        .ok_or_else(|| pyo3::exceptions::PyRuntimeError::new_err("styles not initialised"))?
        .bind(py);
    let key = s.to_str().ok();
    if let Some((cls, module, _, _)) = key.and_then(|k| STYLE_MAP.iter().find(|e| e.2 == k)) {
        let leaf = module.rsplit('.').next().unwrap_or(module);
        return Ok(styles.getattr(leaf)?.getattr(*cls)?.unbind());
    }
    let full = PyString::new(py, "pygments.styles.").call_method1("__add__", (s,))?;
    let known = key.and_then(|k| {
        MODULES
            .iter()
            .find(|m| m.module == k && !k.starts_with('_'))
    });
    let Some(m) = known else {
        return Err(super::util::ClassNotFound::new_err(format!(
            "Could not find style module {}.",
            full.repr()?
        )));
    };
    let cls = format!("{}Style", s.call_method0("title")?.str()?);
    let module = styles.getattr(m.module)?;
    match module.getattr(cls.as_str()) {
        Ok(c) => Ok(c.unbind()),
        Err(e) if e.is_instance_of::<pyo3::exceptions::PyAttributeError>(py) => {
            Err(super::util::ClassNotFound::new_err(format!(
                "Could not find style class {} in style module.",
                PyString::new(py, &cls).repr()?
            )))
        }
        Err(e) => Err(e),
    }
}

/// Return a generator for all styles by name, both builtin and plugin.
#[pyfunction]
fn get_all_styles(py: Python<'_>) -> PyResult<Py<PyAny>> {
    let names = PyList::new(py, STYLE_MAP.iter().map(|e| e.2))?;
    Ok(names.try_iter()?.into_any().unbind())
}

#[pyfunction]
fn make_style(py: Python<'_>, colors: &Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    let out = PyDict::new(py);
    for (path, prefix, key) in SOLARIZED_TEMPLATE {
        let value: Bound<'_, PyAny> = match (prefix, key) {
            (None, Some(k)) => colors.get_item(k)?,
            (Some(p), Some(k)) => {
                let v = colors.get_item(k)?;
                PyString::new(py, p)
                    .call_method1("__add__", (&v,))
                    .or_else(|_| {
                        Err(PyTypeError::new_err(format!(
                            "can only concatenate str (not \"{}\") to str",
                            v.get_type().name()?
                        )))
                    })?
            }
            (Some(p), None) => PyString::new(py, p).into_any(),
            (None, None) => continue,
        };
        out.set_item(token_obj(py, path), value)?;
    }
    Ok(out.into_any().unbind())
}

/// Adds this task's classes, functions and constants to their modules.
pub fn register(mods: &Mods<'_>) -> PyResult<()> {
    let sm = mods.get("styles");
    let py = sm.py();
    let style_mod = mods.get("style");
    let style_base = style_mod.getattr("Style")?;
    let meta = style_mod.getattr("StyleMeta")?;
    for md in MODULES {
        let module = mods.get(&format!("styles.{}", md.module));
        module.setattr("__doc__", md.doc)?;
        module.add("__all__", PyList::new(py, md.all)?)?;
        // The original creates a style module's tokens when the module is first
        // imported, so build its classes on first attribute access.
        let meta = meta.clone().unbind();
        let style_base = style_base.clone().unbind();
        let target = module.clone().unbind();
        let mod_name = format!("pygments.styles.{}", md.module);
        let hook = pyo3::types::PyCFunction::new_closure(
            py,
            None,
            None,
            move |args: &Bound<'_, PyTuple>,
                  _kw: Option<&Bound<'_, PyDict>>|
                  -> PyResult<Py<PyAny>> {
                let py = args.py();
                let name: String = args.get_item(0)?.extract()?;
                let module = target.bind(py);
                let first = !name.starts_with("__") && {
                    let mut built = BUILT
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    let fresh = !built.contains(&md.module);
                    if fresh {
                        built.push(md.module);
                    }
                    fresh
                };
                if first {
                    for (k, v) in md.globals {
                        module.add(*k, val_to_py(py, v)?)?;
                    }
                    for c in md.classes {
                        build_class(py, meta.bind(py), module, md.module, c, style_base.bind(py))?;
                    }
                    if let Some(v) = module.dict().get_item(name.as_str())? {
                        return Ok(v.unbind());
                    }
                }
                Err(pyo3::exceptions::PyAttributeError::new_err(format!(
                    "module '{mod_name}' has no attribute '{name}'"
                )))
            },
        )?;
        module.setattr("__getattr__", hook)?;
    }
    let solar = mods.get("styles.solarized");
    solar.add_function(wrap_pyfunction!(make_style, solar)?)?;

    let styles = PyDict::new(py);
    let name_map = PyDict::new(py);
    let rev = PyDict::new(py);
    for (cls, module, name, aliases) in STYLE_MAP {
        let al = PyTuple::new(py, aliases.iter())?;
        styles.set_item(cls, (module, name, al))?;
        let leaf = module.rsplit('.').next().unwrap_or(module);
        name_map.set_item(name, format!("{leaf}::{cls}"))?;
        rev.set_item(name, (module, cls))?;
    }
    sm.setattr("__doc__", "\n    pygments.styles\n    ~~~~~~~~~~~~~~~\n\n    Contains built-in styles.\n\n    :copyright: Copyright 2006-present by the Pygments team, see AUTHORS.\n    :license: BSD, see LICENSE for details.\n")?;
    sm.add("STYLES", styles)?;
    sm.add("STYLE_MAP", name_map)?;
    sm.add("_STYLE_NAME_TO_MODULE_MAP", rev)?;
    sm.add("ClassNotFound", py.get_type::<super::util::ClassNotFound>())?;
    if let Ok(f) = mods.get("plugin").getattr("find_plugin_styles") {
        sm.add("find_plugin_styles", f)?;
    }
    sm.add_function(wrap_pyfunction!(get_style_by_name, sm)?)?;
    sm.add_function(wrap_pyfunction!(get_all_styles, sm)?)?;
    let _ = STYLES_MOD.set(sm.clone().into_any().unbind());
    Ok(())
}
