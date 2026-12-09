//! `dateutil._tzdata_impl` and `dateutil._version`.
//!
//! The resource lookups go through `importlib.resources`, as in the original, so that a
//! blocked or missing `tzdata` package behaves the same.
use super::tz_core::{star_method, Obj};
use pyo3::exceptions::{
    PyFileNotFoundError, PyImportError, PyIsADirectoryError, PyModuleNotFoundError, PyTypeError,
    PyUnicodeEncodeError, PyValueError,
};
use pyo3::prelude::*;
use pyo3::types::{PyCFunction, PyDict, PyList, PyModule, PyString, PyTuple, PyType};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

static IMPL: Mutex<Option<Py<PyModule>>> = Mutex::new(None);

/// `dateutil._tzdata_impl._load_tzdata`, looked up on the module at call time.
pub(crate) fn load_tzdata<'py>(py: Python<'py>, key: &Obj<'py>) -> PyResult<Obj<'py>> {
    let module = {
        let guard = IMPL
            .lock()
            .map_err(|_| PyValueError::new_err("_tzdata_impl lock poisoned"))?;
        guard.as_ref().map(|m| m.clone_ref(py))
    };
    match module {
        Some(m) => m.bind(py).getattr("_load_tzdata")?.call1((key,)),
        None => Err(PyTypeError::new_err("dateutil is not initialised")),
    }
}

/// `dateutil._tzdata_impl._load_tzdata_keys()`.
pub(crate) fn load_tzdata_keys<'py>(py: Python<'py>) -> PyResult<Obj<'py>> {
    let module = {
        let guard = IMPL
            .lock()
            .map_err(|_| PyValueError::new_err("_tzdata_impl lock poisoned"))?;
        guard.as_ref().map(|m| m.clone_ref(py))
    };
    match module {
        Some(m) => m.bind(py).getattr("_load_tzdata_keys")?.call0(),
        None => Err(PyTypeError::new_err("dateutil is not initialised")),
    }
}

/// `with ctx as value: body(value)`.
pub(crate) fn with_context<'py, T>(
    ctx: &Obj<'py>,
    body: impl FnOnce(&Obj<'py>) -> PyResult<T>,
) -> PyResult<T> {
    let py = ctx.py();
    let exit = ctx.get_type().getattr("__exit__")?;
    let value = ctx.get_type().getattr("__enter__")?.call1((ctx,))?;
    match body(&value) {
        Ok(r) => {
            exit.call1((ctx, py.None(), py.None(), py.None()))?;
            Ok(r)
        }
        Err(e) => {
            let ty = e.get_type(py);
            let val = e.value(py).clone();
            let tb = e.traceback(py);
            let suppress = exit.call1((ctx, ty, val, tb))?.is_truthy()?;
            if suppress {
                Err(PyValueError::new_err("exception suppressed by __exit__"))
            } else {
                Err(e)
            }
        }
    }
}

/// The directory of a `tzdata[.sub.package]` package, found through the real `tzdata` module
/// (so a blocked or missing `tzdata` raises the import error). `None` for other packages.
fn tzdata_package_dir(py: Python<'_>, package: &Obj<'_>) -> PyResult<Option<PathBuf>> {
    let Ok(name) = package.extract::<String>() else {
        return Ok(None);
    };
    let mut parts = name.split('.');
    if parts.next() != Some("tzdata") {
        return Ok(None);
    }
    let tzdata = py.import("tzdata")?;
    let first = tzdata
        .getattr("__path__")?
        .try_iter()?
        .next()
        .transpose()?
        .map(|p| p.extract::<String>())
        .transpose()?;
    let missing =
        |prefix: &str| PyModuleNotFoundError::new_err(format!("No module named '{prefix}'"));
    let mut dir = PathBuf::from(first.ok_or_else(|| missing("tzdata"))?);
    let mut prefix = String::from("tzdata");
    for part in parts {
        dir.push(part);
        prefix.push('.');
        prefix.push_str(part);
        if !dir.is_dir() {
            return Err(missing(&prefix));
        }
    }
    Ok(Some(dir))
}

fn open_in_dir<'py>(
    py: Python<'py>,
    dir: &Path,
    resource: &Obj<'py>,
    text: bool,
) -> PyResult<Obj<'py>> {
    let resource: String = resource.extract()?;
    let path = dir.join(&resource);
    if path.is_dir() {
        return Err(PyIsADirectoryError::new_err(format!(
            "[Errno 21] Is a directory: '{}'",
            path.display()
        )));
    }
    let open = py.import("builtins")?.getattr("open")?;
    let path = path.to_string_lossy().into_owned();
    if text {
        let kwargs = PyDict::new(py);
        kwargs.set_item("encoding", "utf-8")?;
        open.call((path, "r"), Some(&kwargs))
    } else {
        open.call1((path, "rb"))
    }
}

fn files<'py>(py: Python<'py>, package: &Obj<'py>) -> PyResult<Obj<'py>> {
    py.import("importlib.resources")?
        .getattr("files")?
        .call1((package,))
}

fn open_text<'py>(py: Python<'py>, package: &Obj<'py>, resource: &Obj<'py>) -> PyResult<Obj<'py>> {
    if let Some(dir) = tzdata_package_dir(py, package)? {
        return open_in_dir(py, &dir, resource, true);
    }
    let kwargs = PyDict::new(py);
    kwargs.set_item("encoding", "utf-8")?;
    files(py, package)?
        .call_method1("joinpath", (resource,))?
        .call_method("open", ("r",), Some(&kwargs))
}

fn open_binary<'py>(
    py: Python<'py>,
    package: &Obj<'py>,
    resource: &Obj<'py>,
) -> PyResult<Obj<'py>> {
    if let Some(dir) = tzdata_package_dir(py, package)? {
        return open_in_dir(py, &dir, resource, false);
    }
    files(py, package)?
        .call_method1("joinpath", (resource,))?
        .call_method1("open", ("rb",))
}

fn is_package_directory<'py>(
    py: Python<'py>,
    package: &Obj<'py>,
    resource: &Obj<'py>,
) -> PyResult<bool> {
    let r = match tzdata_package_dir(py, package) {
        Ok(Some(dir)) => resource.extract::<String>().map(|r| dir.join(r).is_dir()),
        Ok(None) => files(py, package)
            .and_then(|f| f.call_method1("joinpath", (resource,)))
            .and_then(|f| f.call_method0("is_dir"))
            .and_then(|b| b.is_truthy()),
        Err(e) => Err(e),
    };
    match r {
        Err(e) if e.is_instance_of::<PyImportError>(py) => Ok(false),
        other => other,
    }
}

fn closure<'py>(
    module: &Bound<'py, PyModule>,
    name: &'static std::ffi::CStr,
    f: impl for<'a> Fn(&Bound<'a, PyTuple>) -> PyResult<Py<PyAny>> + Send + Sync + 'static,
) -> PyResult<()> {
    let func = PyCFunction::new_closure(
        module.py(),
        Some(name),
        None,
        move |args: &Bound<'_, PyTuple>, kw: Option<&Bound<'_, PyDict>>| -> PyResult<Py<PyAny>> {
            if kw.is_some_and(|k| !k.is_empty()) {
                return Err(PyTypeError::new_err(format!(
                    "{}() takes no keyword arguments",
                    name.to_string_lossy()
                )));
            }
            f(args)
        },
    )?;
    func.setattr("__module__", "dateutil._tzdata_impl")?;
    module.add(name.to_string_lossy().as_ref(), func)
}

fn two_args<'py>(fname: &str, args: &Bound<'py, PyTuple>) -> PyResult<(Obj<'py>, Obj<'py>)> {
    if args.len() != 2 {
        return Err(PyTypeError::new_err(format!(
            "{fname}() takes 2 positional arguments but {} were given",
            args.len()
        )));
    }
    Ok((args.get_item(0)?, args.get_item(1)?))
}

/// Build `dateutil._tzdata_impl`.
pub fn populate_impl(module: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = module.py();
    let ve = py.import("builtins")?.getattr("ValueError")?;
    let ns = PyDict::new(py);
    ns.set_item("__module__", "dateutil._tzdata_impl")?;
    ns.set_item(
        "__doc__",
        "Indicates that a time zone file isn't present in tzdata.",
    )?;
    ns.set_item(
        "__init__",
        star_method(py, |slf, args, kwargs| {
            let py = slf.py();
            let Some(msg) = args.iter().next() else {
                return Err(PyTypeError::new_err(
                    "TZFileNotFound.__init__() missing 1 required positional argument: 'msg'",
                ));
            };
            let mut zone_key = None;
            if let Some(kw) = kwargs {
                for (k, val) in kw.iter() {
                    if k.extract::<String>().is_ok_and(|k| k == "zone_key") {
                        zone_key = Some(val);
                    } else {
                        return Err(PyTypeError::new_err(format!(
                            "TZFileNotFound.__init__() got an unexpected keyword argument {}",
                            k.repr()?
                        )));
                    }
                }
            }
            let Some(zone_key) = zone_key else {
                return Err(PyTypeError::new_err(
                    "TZFileNotFound.__init__() missing 1 required keyword-only argument: 'zone_key'",
                ));
            };
            let text = msg.call_method1("__mod__", (&zone_key,))?;
            let mut rest: Vec<Obj<'_>> = vec![slf.clone(), text];
            rest.extend(args.iter().skip(1));
            let base = py.import("builtins")?.getattr("ValueError")?;
            base.getattr("__init__")?
                .call1(PyTuple::new(py, rest)?)?;
            slf.setattr("zone_key", zone_key)?;
            Ok(py.None().into_bound(py))
        })?,
    )?;
    let cls = py
        .get_type::<PyType>()
        .call1(("TZFileNotFound", PyTuple::new(py, [ve])?, ns))?;
    module.add("TZFileNotFound", &cls)?;

    closure(module, c"_open_text", |args| {
        let py = args.py();
        let (p, r) = two_args("_open_text", args)?;
        Ok(open_text(py, &p, &r)?.unbind())
    })?;
    closure(module, c"_open_binary", |args| {
        let py = args.py();
        let (p, r) = two_args("_open_binary", args)?;
        Ok(open_binary(py, &p, &r)?.unbind())
    })?;
    closure(module, c"_is_package_directory", |args| {
        let py = args.py();
        let (p, r) = two_args("_is_package_directory", args)?;
        Ok(is_package_directory(py, &p, &r)?
            .into_pyobject(py)?
            .to_owned()
            .into_any()
            .unbind())
    })?;
    let cls_ref = cls.clone().unbind();
    closure(module, c"_load_tzdata", move |args| {
        let py = args.py();
        if args.len() != 1 {
            return Err(PyTypeError::new_err(format!(
                "_load_tzdata() takes 1 positional argument but {} were given",
                args.len()
            )));
        }
        let key = args.get_item(0)?;
        let not_found = |key: &Obj<'_>| -> PyResult<PyErr> {
            let kw = PyDict::new(py);
            kw.set_item("zone_key", key)?;
            let exc = cls_ref
                .bind(py)
                .call(("Time zone not found: %s",), Some(&kw))?;
            Ok(PyErr::from_value(exc))
        };
        let components = key.call_method1("split", ("/",))?;
        let list = components.cast::<PyList>()?;
        let n = list.len();
        let last = list.get_item(n - 1)?;
        let mut package: Vec<Obj<'_>> = vec![PyString::new(py, "tzdata.zoneinfo").into_any()];
        package.extend(list.iter().take(n - 1));
        let package_name =
            PyString::new(py, ".").call_method1("join", (PyList::new(py, package)?,))?;
        let mut bad = false;
        for c in list.iter() {
            if c.eq("")? || c.eq(".")? || c.eq("..")? {
                bad = true;
                break;
            }
        }
        if bad || is_package_directory(py, &package_name, &last)? {
            return Err(not_found(&key)?);
        }
        match open_binary(py, &package_name, &last) {
            Ok(f) => Ok(f.unbind()),
            Err(e)
                if e.is_instance_of::<PyImportError>(py)
                    || e.is_instance_of::<PyFileNotFoundError>(py)
                    || e.is_instance_of::<PyUnicodeEncodeError>(py)
                    || e.is_instance_of::<PyIsADirectoryError>(py)
                    || e.is_instance_of::<PyValueError>(py) =>
            {
                let err = not_found(&key)?;
                err.set_cause(py, None);
                Err(err)
            }
            Err(e) => Err(e),
        }
    })?;
    closure(module, c"_load_tzdata_keys", |args| {
        let py = args.py();
        if !args.is_empty() {
            return Err(PyTypeError::new_err(format!(
                "_load_tzdata_keys() takes 0 positional arguments but {} were given",
                args.len()
            )));
        }
        let f = open_text(
            py,
            &PyString::new(py, "tzdata").into_any(),
            &PyString::new(py, "zones").into_any(),
        )?;
        let out = with_context(&f, |f| {
            let mut keys: Vec<Obj<'_>> = Vec::new();
            for line in f.try_iter()? {
                let stripped = line?.call_method0("strip")?;
                if stripped.is_truthy()? {
                    keys.push(stripped);
                }
            }
            Ok(PyList::new(py, keys)?.into_any().unbind())
        })?;
        Ok(out)
    })?;
    if let Ok(mut g) = IMPL.lock() {
        *g = Some(module.clone().unbind());
    }
    Ok(())
}

/// Build `dateutil._version`.
pub fn populate_version(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add(
        "__all__",
        vec![
            "__version__",
            "__version_tuple__",
            "version",
            "version_tuple",
        ],
    )?;
    module.add("__version__", "4.0.0")?;
    module.add("version", "4.0.0")?;
    module.add("__version_tuple__", (4, 0, 0))?;
    module.add("version_tuple", (4, 0, 0))?;
    Ok(())
}
