//! Python layer of plan task `style`: `pygments.style` (`StyleMeta`, `Style`).
//!
//! `StyleMeta` is built at runtime with `type("StyleMeta", (type,), {...})`:
//! `__new__` is a `PyCFunction` closure and the other methods are wrapped in
//! [`MetaMethod`] descriptors (builtin functions don't bind as methods).

use pygments_port_core::style::{StyleDef, WrongColor, ANSIMAP, DEPRECATED_ANSICOLORS};
use pyo3::exceptions::{PyAssertionError, PyKeyError, PyTypeError};
use pyo3::prelude::*;
use pyo3::types::{PyCFunction, PyDict, PyList, PySet, PyTuple};

use super::core_misc::{pystr_from_slice, pystr_to_vec};
use crate::Mods;

type Callable = Py<PyAny>;

/// Descriptor that binds a `(cls, *args)` function to the metaclass instance.
#[pyclass(module = "pygments.style", name = "_MetaMethod")]
struct MetaMethod {
    func: Callable,
    name: &'static std::ffi::CStr,
}

#[pymethods]
impl MetaMethod {
    fn __get__(
        &self,
        py: Python<'_>,
        obj: Option<Bound<'_, PyAny>>,
        _owner: Option<Bound<'_, PyAny>>,
    ) -> PyResult<Callable> {
        let Some(obj) = obj.filter(|o| !o.is_none()) else {
            return Ok(self.func.clone_ref(py));
        };
        let func = self.func.clone_ref(py);
        let obj = obj.unbind();
        let bound = PyCFunction::new_closure(
            py,
            Some(self.name),
            None,
            move |args: &Bound<'_, PyTuple>, kwargs: Option<&Bound<'_, PyDict>>| {
                let py = args.py();
                let mut full = vec![obj.clone_ref(py)];
                full.extend(args.iter().map(Bound::unbind));
                func.bind(py)
                    .call(PyTuple::new(py, full)?, kwargs)
                    .map(Bound::unbind)
            },
        )?;
        Ok(bound.into_any().unbind())
    }
}

fn wrong_color(py: Python<'_>, e: &WrongColor) -> PyErr {
    match pystr_from_slice(py, &e.0).and_then(|s| s.repr()) {
        Ok(r) => PyAssertionError::new_err(format!("wrong color format {r}")),
        Err(err) => err,
    }
}

fn def_from_list(l: &Bound<'_, PyAny>) -> PyResult<StyleDef> {
    let s = |i: usize| -> PyResult<Vec<u32>> { pystr_to_vec(&l.get_item(i)?) };
    let n = |i: usize| -> PyResult<i64> { l.get_item(i)?.extract() };
    Ok(StyleDef {
        color: s(0)?,
        bold: n(1)?,
        italic: n(2)?,
        underline: n(3)?,
        bgcolor: s(4)?,
        border: s(5)?,
        roman: n(6)?,
        sans: n(7)?,
        mono: n(8)?,
    })
}

fn def_to_list<'py>(py: Python<'py>, d: &StyleDef) -> PyResult<Bound<'py, PyList>> {
    let l = PyList::empty(py);
    l.append(pystr_from_slice(py, &d.color)?)?;
    l.append(d.bold)?;
    l.append(d.italic)?;
    l.append(d.underline)?;
    l.append(pystr_from_slice(py, &d.bgcolor)?)?;
    l.append(pystr_from_slice(py, &d.border)?)?;
    l.append(d.roman)?;
    l.append(d.sans)?;
    l.append(d.mono)?;
    Ok(l)
}

fn token_attr<'py>(tokmod: &Py<PyAny>, py: Python<'py>, name: &str) -> PyResult<Bound<'py, PyAny>> {
    tokmod.bind(py).getattr(name)
}

fn meta_new(tokmod: &Py<PyAny>, args: &Bound<'_, PyTuple>) -> PyResult<Callable> {
    let py = args.py();
    if args.len() > 4 {
        return Err(PyTypeError::new_err(format!(
            "StyleMeta.__new__() takes 4 positional arguments but {} were given",
            args.len()
        )));
    }
    if args.len() < 4 {
        let missing: Vec<String> = ["mcs", "name", "bases", "dct"][args.len()..]
            .iter()
            .map(|n| format!("'{n}'"))
            .collect();
        let list = match missing.as_slice() {
            [one] => one.clone(),
            [a, b] => format!("{a} and {b}"),
            [init @ .., last] => format!("{}, and {last}", init.join(", ")),
            [] => String::new(),
        };
        return Err(PyTypeError::new_err(format!(
            "StyleMeta.__new__() missing {} required positional argument{}: {list}",
            missing.len(),
            if missing.len() == 1 { "" } else { "s" }
        )));
    }
    let new = py.get_type::<pyo3::types::PyType>().getattr("__new__")?;
    // `type.__new__` runs in the original's `pygments.style` frame, which names
    // the module when the namespace doesn't.
    let mut call_args = args.clone();
    if let Ok(d) = args.get_item(3)?.cast::<PyDict>() {
        if !d.contains("__module__")? {
            let copy = d.copy()?;
            copy.set_item("__module__", "pygments.style")?;
            call_args = PyTuple::new(
                py,
                [
                    args.get_item(0)?,
                    args.get_item(1)?,
                    args.get_item(2)?,
                    copy.into_any(),
                ],
            )?;
        }
    }
    let obj = new.call1(call_args)?;
    let styles = obj.getattr("styles")?;
    for token in token_attr(tokmod, py, "STANDARD_TYPES")?.try_iter()? {
        let token = token?;
        if !styles.contains(&token)? {
            styles.set_item(&token, "")?;
        }
    }
    let token_root = token_attr(tokmod, py, "Token")?;
    let table = PyDict::new(py);
    obj.setattr("_styles", &table)?;
    for ttype in styles.try_iter()? {
        for token in ttype?.call_method0("split")?.try_iter()? {
            let token = token?;
            if table.contains(&token)? {
                continue;
            }
            let ndef_py = table.get_item(token.getattr("parent")?)?;
            let raw = styles.call_method1("get", (&token, ""))?;
            let mut defs = Vec::new();
            for d in raw.call_method0("split")?.try_iter()? {
                defs.push(pystr_to_vec(&d?)?);
            }
            let noinherit: Vec<u32> = "noinherit".chars().map(u32::from).collect();
            let mut ndef = match ndef_py {
                None => StyleDef::empty(),
                Some(p) if p.len()? == 0 => StyleDef::empty(),
                Some(_) if defs.contains(&noinherit) && !token.is(&token_root) => {
                    match table.get_item(&token_root)? {
                        Some(r) => def_from_list(&r)?,
                        None => return Err(PyKeyError::new_err(token_root.unbind())),
                    }
                }
                Some(p) => def_from_list(&p)?,
            };
            for d in &defs {
                ndef.apply(d).map_err(|e| wrong_color(py, &e))?;
            }
            table.set_item(&token, def_to_list(py, &ndef)?)?;
        }
    }
    Ok(obj.unbind())
}

fn opt_str(py: Python<'_>, s: Option<&[u32]>) -> PyResult<Py<PyAny>> {
    match s {
        Some(s) => Ok(pystr_from_slice(py, s)?.into_any().unbind()),
        None => Ok(py.None()),
    }
}

fn nonempty(s: &[u32]) -> Option<&[u32]> {
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

fn one_arg<'py>(
    args: &Bound<'py, PyTuple>,
    name: &str,
    param: &str,
) -> PyResult<Bound<'py, PyAny>> {
    if args.len() == 2 {
        args.get_item(1)
    } else if args.len() < 2 {
        Err(PyTypeError::new_err(format!(
            "StyleMeta.{name}() missing 1 required positional argument: '{param}'"
        )))
    } else {
        Err(PyTypeError::new_err(format!(
            "StyleMeta.{name}() takes 2 positional arguments but {} were given",
            args.len()
        )))
    }
}

fn style_for_token(args: &Bound<'_, PyTuple>) -> PyResult<Callable> {
    let py = args.py();
    let token = one_arg(args, "style_for_token", "token")?;
    let table = args.get_item(0)?.getattr("_styles")?;
    let t = def_from_list(&table.get_item(token)?)?;
    let r = t.resolve();
    let d = PyDict::new(py);
    d.set_item("color", opt_str(py, nonempty(&r.color))?)?;
    d.set_item("bold", r.bold)?;
    d.set_item("italic", r.italic)?;
    d.set_item("underline", r.underline)?;
    d.set_item("bgcolor", opt_str(py, nonempty(&r.bgcolor))?)?;
    d.set_item("border", opt_str(py, nonempty(&t.border))?)?;
    let flag = |py: Python<'_>, b: bool| -> Py<PyAny> {
        if b {
            pyo3::types::PyBool::new(py, true)
                .to_owned()
                .into_any()
                .unbind()
        } else {
            py.None()
        }
    };
    d.set_item("roman", flag(py, r.roman))?;
    d.set_item("sans", flag(py, r.sans))?;
    d.set_item("mono", flag(py, r.mono))?;
    d.set_item("ansicolor", opt_str(py, r.ansicolor.as_deref())?)?;
    d.set_item("bgansicolor", opt_str(py, r.bgansicolor.as_deref())?)?;
    Ok(d.into_any().unbind())
}

fn make_method<F>(py: Python<'_>, name: &'static std::ffi::CStr, f: F) -> PyResult<Py<MetaMethod>>
where
    F: Fn(&Bound<'_, PyTuple>) -> PyResult<Callable> + Send + Sync + 'static,
{
    let func = PyCFunction::new_closure(
        py,
        Some(name),
        None,
        move |args: &Bound<'_, PyTuple>, _kw: Option<&Bound<'_, PyDict>>| f(args),
    )?;
    Py::new(
        py,
        MetaMethod {
            func: func.into_any().unbind(),
            name,
        },
    )
}

/// Adds this task's classes, functions and constants to their modules.
pub fn register(mods: &Mods<'_>) -> PyResult<()> {
    let m = mods.get("style");
    let py = m.py();
    let tokmod: Callable = mods.get("token").clone().into_any().unbind();

    let ansimap = PyDict::new(py);
    for (k, v) in ANSIMAP {
        ansimap.set_item(k, v)?;
    }
    let deprecated = PyDict::new(py);
    for (k, v) in DEPRECATED_ANSICOLORS {
        deprecated.set_item(k, v)?;
    }
    let ansicolors = PySet::new(py, ANSIMAP.iter().map(|(k, _)| *k))?;
    m.add("_ansimap", ansimap)?;
    m.add("_deprecated_ansicolors", deprecated)?;
    m.add("ansicolors", ansicolors)?;

    let dct = PyDict::new(py);
    dct.set_item("__module__", "pygments.style")?;
    dct.set_item("__qualname__", "StyleMeta")?;
    let tm = tokmod.clone_ref(py);
    let new = PyCFunction::new_closure(
        py,
        Some(c"__new__"),
        None,
        move |args: &Bound<'_, PyTuple>, kw: Option<&Bound<'_, PyDict>>| {
            if let Some(kw) = kw {
                if let Some((key, _)) = kw.iter().next() {
                    return Err(PyTypeError::new_err(format!(
                        "StyleMeta.__new__() got an unexpected keyword argument '{key}'"
                    )));
                }
            }
            meta_new(&tm, args)
        },
    )?;
    dct.set_item("__new__", new)?;
    dct.set_item(
        "style_for_token",
        make_method(py, c"style_for_token", style_for_token)?,
    )?;
    dct.set_item(
        "list_styles",
        make_method(py, c"list_styles", |args| {
            let py = args.py();
            let cls = args.get_item(0)?;
            if args.len() > 1 {
                return Err(PyTypeError::new_err(format!(
                    "StyleMeta.list_styles() takes 1 positional argument but {} were given",
                    args.len()
                )));
            }
            Ok(py
                .import("builtins")?
                .getattr("list")?
                .call1((cls,))?
                .unbind())
        })?,
    )?;
    dct.set_item(
        "styles_token",
        make_method(py, c"styles_token", |args| {
            let py = args.py();
            let ttype = one_arg(args, "styles_token", "ttype")?;
            let found = args.get_item(0)?.getattr("_styles")?.contains(ttype)?;
            Ok(pyo3::types::PyBool::new(py, found)
                .to_owned()
                .into_any()
                .unbind())
        })?,
    )?;
    dct.set_item(
        "__iter__",
        make_method(py, c"__iter__", |args| {
            let py = args.py();
            let cls = args.get_item(0)?;
            let out = PyList::empty(py);
            for token in cls.getattr("_styles")?.try_iter()? {
                let token = token?;
                let st = cls.call_method1("style_for_token", (&token,))?;
                out.append((token, st))?;
            }
            Ok(out.try_iter()?.into_any().unbind())
        })?,
    )?;
    dct.set_item(
        "__len__",
        make_method(py, c"__len__", |args| {
            let py = args.py();
            let n = args.get_item(0)?.getattr("_styles")?.len()?;
            Ok(n.into_pyobject(py)?.into_any().unbind())
        })?,
    )?;
    let type_obj = py.get_type::<pyo3::types::PyType>();
    let meta = type_obj.call1(("StyleMeta", (&type_obj,), dct))?;
    m.add("StyleMeta", &meta)?;

    let sd = PyDict::new(py);
    sd.set_item("__module__", "pygments.style")?;
    sd.set_item("__qualname__", "Style")?;
    sd.set_item("background_color", "#ffffff")?;
    sd.set_item("highlight_color", "#ffffcc")?;
    sd.set_item("line_number_color", "inherit")?;
    sd.set_item("line_number_background_color", "transparent")?;
    sd.set_item("line_number_special_color", "#000000")?;
    sd.set_item("line_number_special_background_color", "#ffffc0")?;
    sd.set_item("styles", PyDict::new(py))?;
    sd.set_item("name", "unnamed")?;
    sd.set_item("aliases", PyList::empty(py))?;
    sd.set_item("web_style_gallery_exclude", false)?;
    let object = py.import("builtins")?.getattr("object")?;
    let style = meta.call1(("Style", (object,), sd))?;
    m.add("Style", style)?;
    Ok(())
}
