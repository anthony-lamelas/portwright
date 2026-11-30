//! Python bindings for the `tz_file` task: `tzfile`, `TZPATH`, `reset_tzpath`,
//! `available_iana_timezones`, `DeprecatedTzKeyWarning`, and the `tzwin*` placeholders.
//!
//! `tzfile` is built at import with `type(name, (_tzinfo,), ns)` like the classes of
//! `tz_core`, so it can be subclassed, called unbound, and pickled like the original.

use dateutil_port_core::error::DateutilError;
use dateutil_port_core::tz_core::{bind_args, Source};
use dateutil_port_core::tz_file::{
    load_data, BuildError, LoadError, MemStream, RawData, Stream, Ttinfo, TzAfter, TzData,
};
use pyo3::exceptions::{PyAttributeError, PyIndexError, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::{
    PyAnyMethods, PyByteArray, PyBytes, PyCFunction, PyDateTime, PyDelta, PyDict, PyList, PySet,
    PyString, PyTuple, PyType,
};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

type Obj<'py> = Bound<'py, PyAny>;
type Vals<'a, 'py> = &'a [Option<Obj<'py>>];
type Body = for<'py> fn(Python<'py>, Vals<'_, 'py>) -> PyResult<Obj<'py>>;

/// Module of `tzfile` and `_unpickle` in the original.
const MODULE: &str = "dateutil.tz._tzfile";
const CORE_ATTR: &str = "_tzfile_core";
/// `tzfile._UNPICKLE_ATTRS`.
const UNPICKLE_ATTRS: [&str; 12] = [
    "_filename",
    "_fixed_offset",
    "_isdst",
    "_key",
    "_trans_idx",
    "_trans_local",
    "_trans_utc",
    "_tti_before",
    "_ttinfo_list",
    "_ttinfos",
    "_tz_after",
    "_tz_str",
];

// ---------------------------------------------------------------------------
// plumbing (the same technique as tz_core)
// ---------------------------------------------------------------------------

fn map_err(e: DateutilError) -> PyErr {
    match e {
        DateutilError::Type(m) => PyTypeError::new_err(m),
        other => PyValueError::new_err(other.to_string()),
    }
}

fn bind<'py>(
    fname: &str,
    params: &[&str],
    required: usize,
    args: &Bound<'py, PyTuple>,
    kwargs: Option<&Bound<'py, PyDict>>,
) -> PyResult<Vec<Option<Obj<'py>>>> {
    let names: Vec<String> = match kwargs {
        None => Vec::new(),
        Some(k) => k
            .keys()
            .iter()
            .map(|n| n.extract::<String>())
            .collect::<PyResult<_>>()?,
    };
    if args.len() > params.len() && required < params.len() {
        // `bind_args` words this case as if every parameter were required.
        return Err(PyTypeError::new_err(format!(
            "{fname}() takes from {required} to {} positional arguments but {} {} given",
            params.len(),
            args.len(),
            if args.len() == 1 { "was" } else { "were" }
        )));
    }
    let plan = bind_args(fname, params, required, args.len(), &names).map_err(map_err)?;
    let mut out = Vec::with_capacity(plan.len());
    for s in plan {
        out.push(match s {
            None => None,
            Some(Source::Pos(i)) => Some(args.get_item(i)?),
            Some(Source::Kw(k)) => {
                let name = names
                    .get(k)
                    .ok_or_else(|| PyValueError::new_err("bad keyword"))?;
                let v = kwargs
                    .and_then(|d| d.get_item(name).transpose())
                    .transpose()?
                    .ok_or_else(|| PyValueError::new_err("bad keyword"))?;
                Some(v)
            }
        });
    }
    Ok(out)
}

fn v<'a, 'py>(vals: Vals<'a, 'py>, i: usize) -> PyResult<&'a Obj<'py>> {
    vals.get(i)
        .and_then(|o| o.as_ref())
        .ok_or_else(|| PyTypeError::new_err("missing argument"))
}

fn opt<'a, 'py>(vals: Vals<'a, 'py>, i: usize) -> Option<&'a Obj<'py>> {
    vals.get(i).and_then(|o| o.as_ref())
}

/// A Python-level function object that binds `self` like `types.FunctionType` does.
#[pyclass(frozen, name = "function")]
struct MethodDescr {
    func: Py<PyAny>,
}

#[pymethods]
impl MethodDescr {
    fn __get__<'py>(
        &self,
        py: Python<'py>,
        obj: Option<Obj<'py>>,
        _owner: Option<Obj<'py>>,
    ) -> PyResult<Obj<'py>> {
        let func = self.func.clone_ref(py);
        match obj {
            Some(o) if !o.is_none() => {
                let o = o.unbind();
                let bound = PyCFunction::new_closure(
                    py,
                    None,
                    None,
                    move |args: &Bound<'_, PyTuple>,
                          kwargs: Option<&Bound<'_, PyDict>>|
                          -> PyResult<Py<PyAny>> {
                        let py = args.py();
                        let mut all = vec![o.clone_ref(py).into_bound(py)];
                        all.extend(args.iter());
                        Ok(func.bind(py).call(PyTuple::new(py, all)?, kwargs)?.unbind())
                    },
                )?;
                Ok(bound.into_any())
            }
            _ => Ok(func.into_bound(py)),
        }
    }
}

fn method<'py>(
    py: Python<'py>,
    qual: &'static str,
    params: &'static [&'static str],
    required: usize,
    body: Body,
) -> PyResult<Obj<'py>> {
    let func = PyCFunction::new_closure(
        py,
        None,
        None,
        move |args: &Bound<'_, PyTuple>,
              kwargs: Option<&Bound<'_, PyDict>>|
              -> PyResult<Py<PyAny>> {
            let vals = bind(qual, params, required, args, kwargs)?;
            Ok(body(args.py(), &vals)?.unbind())
        },
    )?;
    Ok(Bound::new(
        py,
        MethodDescr {
            func: func.into_any().unbind(),
        },
    )?
    .into_any())
}

fn property<'py>(py: Python<'py>, qual: &'static str, body: Body) -> PyResult<Obj<'py>> {
    let fget = PyCFunction::new_closure(
        py,
        None,
        None,
        move |args: &Bound<'_, PyTuple>,
              kwargs: Option<&Bound<'_, PyDict>>|
              -> PyResult<Py<PyAny>> {
            let vals = bind(qual, &["self"], 1, args, kwargs)?;
            Ok(body(args.py(), &vals)?.unbind())
        },
    )?;
    py.import("builtins")?.getattr("property")?.call1((fget,))
}

fn none<'py>(py: Python<'py>) -> Obj<'py> {
    py.None().into_bound(py)
}

fn type_name(o: &Obj<'_>) -> String {
    o.get_type()
        .name()
        .map(|n| n.to_string())
        .unwrap_or_default()
}

/// `getattr(o, name)` that turns `AttributeError` into `None` (what `hasattr` does).
fn getattr_opt<'py>(o: &Obj<'py>, name: &str) -> PyResult<Option<Obj<'py>>> {
    match o.getattr(name) {
        Ok(v) => Ok(Some(v)),
        Err(e) if e.is_instance_of::<PyAttributeError>(o.py()) => Ok(None),
        Err(e) => Err(e),
    }
}

// ---------------------------------------------------------------------------
// TZPATH
// ---------------------------------------------------------------------------

static TZPATH: Mutex<Option<Py<PyTuple>>> = Mutex::new(None);
/// `sysconfig.get_config_var("TZPATH")` of the gate interpreter.
const DEFAULT_TZPATH: &str =
    "/usr/share/zoneinfo:/usr/lib/zoneinfo:/usr/share/lib/zoneinfo:/etc/zoneinfo";

/// The current `TZPATH` entries that are `str`.
pub fn tzpath(py: Python<'_>) -> Vec<String> {
    let guard = TZPATH.lock().ok();
    guard
        .and_then(|g| g.as_ref().map(|t| t.clone_ref(py)))
        .map(|t| {
            t.bind(py)
                .iter()
                .filter_map(|e| e.extract::<String>().ok())
                .collect()
        })
        .unwrap_or_default()
}

fn fspath<'py>(o: &Obj<'py>) -> PyResult<Obj<'py>> {
    if o.is_instance_of::<PyString>() || o.is_instance_of::<PyBytes>() {
        return Ok(o.clone());
    }
    match getattr_opt(&o.get_type().into_any(), "__fspath__")? {
        Some(f) => {
            let r = f.call1((o,))?;
            if r.is_instance_of::<PyString>() || r.is_instance_of::<PyBytes>() {
                Ok(r)
            } else {
                Err(PyTypeError::new_err(format!(
                    "expected {}.__fspath__() to return str or bytes, not {}",
                    type_name(o),
                    type_name(&r)
                )))
            }
        }
        None => Err(PyTypeError::new_err(format!(
            "expected str, bytes or os.PathLike object, not {}",
            type_name(o)
        ))),
    }
}

fn isabs(o: &Obj<'_>) -> PyResult<bool> {
    let p = fspath(o)?;
    if let Ok(b) = p.cast::<PyBytes>() {
        Ok(b.as_bytes().first() == Some(&b'/'))
    } else {
        Ok(p.extract::<String>()
            .map(|s| s.starts_with('/'))
            .unwrap_or(false))
    }
}

fn invalid_paths_message(items: &Obj<'_>) -> PyResult<String> {
    let mut out = String::from("Paths should be absolute but found the following relative paths:");
    for p in items.try_iter()? {
        let p = p?;
        if !isabs(&p)? {
            out.push_str("\n    ");
            let s = fspath(&p)?;
            out.push_str(&s.extract::<String>().unwrap_or_default());
        }
    }
    Ok(out)
}

fn set_tzpath(t: Bound<'_, PyTuple>) {
    if let Ok(mut g) = TZPATH.lock() {
        *g = Some(t.unbind());
    }
}

static INVALID_WARNING: PyOnceLock<Py<PyAny>> = PyOnceLock::new();

/// `zoneinfo.InvalidTZPathWarning`, a `RuntimeWarning` subclass.
fn invalid_tzpath_warning(py: Python<'_>) -> PyResult<Obj<'_>> {
    if let Some(c) = INVALID_WARNING.get(py) {
        return Ok(c.bind(py).clone());
    }
    let ns = PyDict::new(py);
    ns.set_item("__module__", "zoneinfo._tzpath")?;
    let base = py.import("builtins")?.getattr("RuntimeWarning")?;
    let cls =
        py.get_type::<PyType>()
            .call1(("InvalidTZPathWarning", PyTuple::new(py, [base])?, ns))?;
    let _ = INVALID_WARNING.set(py, cls.clone().unbind());
    Ok(cls)
}

fn reset_from_env(py: Python<'_>, stacklevel: usize) -> PyResult<()> {
    let env = std::env::var_os("PYTHONTZPATH")
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| DEFAULT_TZPATH.to_string());
    let mut kept: Vec<String> = Vec::new();
    if !env.is_empty() {
        let raw: Vec<&str> = env.split(':').collect();
        kept = raw
            .iter()
            .filter(|p| p.starts_with('/'))
            .map(|p| (*p).to_string())
            .collect();
        if kept.len() != raw.len() {
            let list = PyList::new(py, &raw)?;
            let msg = invalid_paths_message(list.as_any())?;
            let cat = invalid_tzpath_warning(py)?;
            PyErr::warn(
                py,
                &cat,
                &std::ffi::CString::new(format!(
                    "Invalid paths specified in PYTHONTZPATH environment variable. {msg}"
                ))
                .map_err(|_| PyValueError::new_err("embedded null character"))?,
                i32::try_from(stacklevel).unwrap_or(2),
            )?;
        }
    }
    set_tzpath(PyTuple::new(py, kept)?);
    Ok(())
}

/// Reset global TZPATH.
fn reset_tzpath_impl(py: Python<'_>, to: Option<Obj<'_>>) -> PyResult<()> {
    let Some(to) = to.filter(|t| !t.is_none()) else {
        return reset_from_env(py, 4);
    };
    if to.is_instance_of::<PyString>() || to.is_instance_of::<PyBytes>() {
        return Err(PyTypeError::new_err(format!(
            "tzpaths must be a list or tuple, not {}: {}",
            to.get_type().repr()?,
            to.repr()?
        )));
    }
    for p in to.try_iter()? {
        if !isabs(&p?)? {
            return Err(PyValueError::new_err(invalid_paths_message(&to)?));
        }
    }
    let items: Vec<Obj<'_>> = to.try_iter()?.collect::<PyResult<_>>()?;
    set_tzpath(PyTuple::new(py, items)?);
    Ok(())
}

fn tz_getattr<'py>(py: Python<'py>, name: &str) -> PyResult<Obj<'py>> {
    if name == "TZPATH" {
        let g = TZPATH
            .lock()
            .map_err(|_| PyValueError::new_err("TZPATH lock poisoned"))?;
        Ok(match g.as_ref() {
            Some(t) => t.bind(py).clone().into_any(),
            None => PyTuple::empty(py).into_any(),
        })
    } else {
        Err(PyAttributeError::new_err(format!(
            "Module 'dateutil.tz' has no attribute {}",
            PyString::new(py, name).repr()?
        )))
    }
}

// ---------------------------------------------------------------------------
// available_iana_timezones
// ---------------------------------------------------------------------------

fn is_tzif(path: &Path) -> bool {
    use std::io::Read;
    let Ok(mut f) = std::fs::File::open(path) else {
        return false;
    };
    let mut magic = [0u8; 4];
    let mut got = 0;
    while got < 4 {
        match f.read(magic.get_mut(got..).unwrap_or_default()) {
            Ok(0) => break,
            Ok(n) => got += n,
            Err(_) => return false,
        }
    }
    got == 4 && &magic == b"TZif"
}

fn walk(root: &Path, dir: &Path, top: bool, zones: &mut Vec<String>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut files: Vec<PathBuf> = Vec::new();
    for entry in rd.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let is_dir = std::fs::metadata(&path)
            .map(|m| m.is_dir())
            .unwrap_or(false);
        if is_dir {
            if top && (name == "right" || name == "posix") {
                continue;
            }
            let is_link = entry.file_type().map(|t| t.is_symlink()).unwrap_or(false);
            if !is_link {
                dirs.push(path);
            }
        } else {
            files.push(path);
        }
    }
    for f in files {
        let Ok(rel) = f.strip_prefix(root) else {
            continue;
        };
        let parts: Option<Vec<&str>> = rel.components().map(|c| c.as_os_str().to_str()).collect();
        let Some(parts) = parts else { continue };
        let key = parts.join("/");
        if key.is_empty() || zones.contains(&key) {
            continue;
        }
        if is_tzif(&f) {
            zones.push(key);
        }
    }
    for d in dirs {
        walk(root, &d, false, zones);
    }
}

/// Where the `tzdata` package may be installed in the gate image.
const TZDATA_DIRS: [&str; 3] = [
    "/usr/local/lib/python3.12/site-packages",
    "/usr/lib/python3/dist-packages",
    "/usr/lib/python3.12/site-packages",
];

/// Returns a set containing all available IANA time zones keys.
fn available_iana_timezones_impl(py: Python<'_>) -> PyResult<Bound<'_, PySet>> {
    let mut zones: Vec<String> = Vec::new();
    for site in TZDATA_DIRS {
        let path = Path::new(site).join("tzdata").join("zones");
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        if let Ok(text) = String::from_utf8(bytes) {
            for line in text.lines() {
                let l = line.trim();
                if !l.is_empty() && !zones.iter().any(|z| z == l) {
                    zones.push(l.to_string());
                }
            }
        }
        break;
    }
    for root in tzpath(py) {
        let root_path = PathBuf::from(&root);
        if !root_path.exists() {
            continue;
        }
        // `os.path.relpath` normalizes the root; strip redundant trailing separators.
        let trimmed = PathBuf::from(root.trim_end_matches('/'));
        let root_path = if trimmed.as_os_str().is_empty() {
            PathBuf::from("/")
        } else {
            trimmed
        };
        walk(&root_path, &root_path, true, &mut zones);
    }
    zones.retain(|z| z != "posixrules" && z != "localtime");
    PySet::new(py, zones)
}

// ---------------------------------------------------------------------------
// tzfile
// ---------------------------------------------------------------------------

/// The parsed data, kept in the instance `__dict__` under a private name.
#[pyclass(frozen, name = "_TzData", module = "dateutil.tz._tzfile")]
struct Handle {
    data: TzData,
}

static CLASS: PyOnceLock<Py<PyAny>> = PyOnceLock::new();
static UNPICKLE: PyOnceLock<Py<PyAny>> = PyOnceLock::new();

pub(crate) fn tzfile_class(py: Python<'_>) -> PyResult<Obj<'_>> {
    CLASS
        .get(py)
        .map(|c| c.bind(py).clone())
        .ok_or_else(|| PyTypeError::new_err("dateutil.tz is not initialised"))
}

fn timedelta<'py>(py: Python<'py>, seconds: i64) -> PyResult<Obj<'py>> {
    let days = seconds.div_euclid(86400);
    let secs = seconds.rem_euclid(86400);
    let days = i32::try_from(days).map_err(|_| {
        pyo3::exceptions::PyOverflowError::new_err("days=; must have magnitude <= 999999999")
    })?;
    Ok(PyDelta::new(py, days, i32::try_from(secs).unwrap_or(0), 0, false)?.into_any())
}

fn missing(slf: &Obj<'_>, name: &str) -> PyErr {
    PyAttributeError::new_err(format!(
        "'{}' object has no attribute '{}'",
        type_name(slf),
        name
    ))
}

/// The parsed data of `slf`; `attr` is the attribute the original would have missed.
fn data_of<'py>(slf: &Obj<'py>, attr: &str) -> PyResult<Bound<'py, Handle>> {
    match getattr_opt(slf, CORE_ATTR)? {
        Some(h) => h.cast_into::<Handle>().map_err(|_| missing(slf, attr)),
        None => Err(missing(slf, attr)),
    }
}

fn py_i64(o: &Obj<'_>) -> PyResult<i64> {
    o.extract::<i64>()
}

fn local_timestamp(dt: &Obj<'_>) -> PyResult<i64> {
    let ord = py_i64(&dt.call_method0("toordinal")?)?;
    let h = py_i64(&dt.getattr("hour")?)?;
    let m = py_i64(&dt.getattr("minute")?)?;
    let s = py_i64(&dt.getattr("second")?)?;
    Ok((ord - 719_163) * 86400 + h * 3600 + m * 60 + s)
}

fn dt_year(dt: &Obj<'_>) -> PyResult<i64> {
    py_i64(&dt.getattr("year")?)
}

fn find_trans(
    slf: &Obj<'_>,
    dt: &Obj<'_>,
    fold: Option<i64>,
    ts: Option<i64>,
) -> PyResult<Option<Ttinfo>> {
    if dt.is_none() {
        let h = data_of(slf, "_fixed_offset")?;
        return Ok(h.get().data.find_trans_none().cloned());
    }
    let ts = match ts {
        Some(t) => t,
        None => local_timestamp(dt)?,
    };
    let fold = match fold {
        Some(f) => f,
        None => py_i64(&dt.getattr("fold")?)?,
    };
    let h = data_of(slf, "_trans_local")?;
    h.get().data.find_trans(ts, fold, || dt_year(dt))
}

fn opt_secs<'py>(py: Python<'py>, t: Option<Ttinfo>, f: fn(&Ttinfo) -> i64) -> PyResult<Obj<'py>> {
    match t {
        Some(t) => timedelta(py, f(&t)),
        None => Ok(none(py)),
    }
}

fn tz_utcoffset<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let t = find_trans(v(a, 0)?, v(a, 1)?, None, None)?;
    opt_secs(py, t, |t| t.utcoff)
}

fn tz_dst<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let t = find_trans(v(a, 0)?, v(a, 1)?, None, None)?;
    opt_secs(py, t, |t| t.dstoff)
}

fn tz_tzname<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    match find_trans(v(a, 0)?, v(a, 1)?, None, None)? {
        Some(t) => Ok(PyString::new(py, &t.tzname).into_any()),
        None => Ok(none(py)),
    }
}

fn tz_is_ambiguous_or_imaginary<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let (slf, dt) = (v(a, 0)?, v(a, 1)?);
    if dt.is_none() {
        return Ok(0i64.into_pyobject(py)?.into_any());
    }
    let h = data_of(slf, "_fixed_offset")?;
    if h.get().data.fixed_offset {
        return Ok(0i64.into_pyobject(py)?.into_any());
    }
    let ts = local_timestamp(dt)?;
    let r = h.get().data.is_ambiguous_or_imaginary(ts, || dt_year(dt))?;
    Ok(r.into_pyobject(py)?.into_any())
}

fn tz_is_ambiguous<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let r = v(a, 0)?.call_method1("_is_ambiguous_or_imaginary", (v(a, 1)?,))?;
    Ok(pyo3::types::PyBool::new(py, r.eq(1)?).to_owned().into_any())
}

fn tz_fromutc<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let (slf, dt) = (v(a, 0)?, v(a, 1)?);
    if !dt.is_instance_of::<PyDateTime>() {
        return Err(PyTypeError::new_err(
            "fromutc() requires a datetime argument",
        ));
    }
    if !dt.getattr("tzinfo")?.is(slf) {
        return Err(PyValueError::new_err("dt.tzinfo is not self"));
    }
    let ts = local_timestamp(dt)?;
    let h = data_of(slf, "_trans_utc")?;
    let Some((tti, fold)) = h.get().data.fromutc(ts, || dt_year(dt))? else {
        return Err(PyAttributeError::new_err(
            "'NoneType' object has no attribute 'utcoff'",
        ));
    };
    let new = dt.add(timedelta(py, tti.utcoff)?)?;
    if fold {
        let kw = PyDict::new(py);
        kw.set_item("fold", 1)?;
        new.call_method("replace", (), Some(&kw))
    } else {
        Ok(new)
    }
}

// ---- loading ---------------------------------------------------------------------------

struct PyStream<'py> {
    obj: Obj<'py>,
}

fn to_bytes(o: &Obj<'_>) -> PyResult<Vec<u8>> {
    if let Ok(b) = o.cast::<PyBytes>() {
        return Ok(b.as_bytes().to_vec());
    }
    if o.is_instance_of::<PyByteArray>() || o.is_instance_of::<pyo3::types::PyMemoryView>() {
        return o.extract::<Vec<u8>>();
    }
    Err(PyTypeError::new_err(format!(
        "a bytes-like object is required, not '{}'",
        type_name(o)
    )))
}

impl Stream for PyStream<'_> {
    type Err = PyErr;

    fn read(&mut self, n: i64) -> PyResult<Vec<u8>> {
        // A text file returns `str`, which never equals the magic bytes or unpacks.
        Ok(to_bytes(&self.obj.call_method1("read", (n,))?).unwrap_or_default())
    }

    fn seek_cur(&mut self, off: i64) -> PyResult<()> {
        self.obj.call_method1("seek", (off, 1))?;
        Ok(())
    }

    fn readline(&mut self) -> PyResult<Vec<u8>> {
        to_bytes(&self.obj.call_method0("readline")?)
    }
}

fn load_err(py: Python<'_>, e: LoadError<PyErr>) -> PyErr {
    match e {
        LoadError::Value(m) => PyValueError::new_err(m),
        LoadError::BadVersion(b) => {
            let r = PyBytes::new(py, &b)
                .repr()
                .map(|r| r.to_string())
                .unwrap_or_default();
            PyValueError::new_err(format!("invalid literal for int() with base 10: {r}"))
        }
        LoadError::Decode(b) => decode_err(py, &b),
        LoadError::Stream(e) => e,
    }
}

/// The exception `bytes.decode()` raises for these bytes.
fn decode_err(py: Python<'_>, b: &[u8]) -> PyErr {
    match PyBytes::new(py, b).call_method0("decode") {
        Err(e) => e,
        Ok(_) => PyValueError::new_err("invalid data"),
    }
}

fn is_seekable(f: &Obj<'_>) -> PyResult<bool> {
    if getattr_opt(f, "seek")?.is_none() {
        return Ok(false);
    }
    if let Some(s) = getattr_opt(f, "seekable")? {
        if !s.is_none() && !s.call0()?.is_truthy()? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn load_file(py: Python<'_>, f: &Obj<'_>) -> PyResult<RawData> {
    let seekable = is_seekable(f)?;
    if !seekable || getattr_opt(f, "readline")?.is_none() {
        let data = to_bytes(&f.call_method0("read")?)?;
        return load_data(&mut MemStream::new(data)).map_err(|e| match e {
            LoadError::Stream(never) => match never {},
            other => load_err(py, other.map_stream()),
        });
    }
    load_data(&mut PyStream { obj: f.clone() }).map_err(|e| load_err(py, e))
}

trait MapStream {
    fn map_stream(self) -> LoadError<PyErr>;
}

impl MapStream for LoadError<std::convert::Infallible> {
    fn map_stream(self) -> LoadError<PyErr> {
        match self {
            LoadError::Value(m) => LoadError::Value(m),
            LoadError::BadVersion(b) => LoadError::BadVersion(b),
            LoadError::Decode(b) => LoadError::Decode(b),
            LoadError::Stream(never) => match never {},
        }
    }
}

fn tuple_of<'py, T: IntoPyObject<'py> + Copy>(py: Python<'py>, xs: &[T]) -> PyResult<Obj<'py>> {
    Ok(PyTuple::new(py, xs.iter().copied())?.into_any())
}

/// Port of `_load_from_data` plus the attribute assignments.
fn install(
    py: Python<'_>,
    slf: &Obj<'_>,
    raw: &RawData,
    objs: Option<[Obj<'_>; 4]>,
) -> PyResult<()> {
    let data = TzData::build(raw).map_err(|e| match e {
        BuildError::Value(m) => PyValueError::new_err(m),
        BuildError::Decode(b) => decode_err(py, &b),
        BuildError::Index => PyIndexError::new_err("list index out of range"),
    })?;
    let fixed = data.fixed_offset;
    let [idx, utc, isdst, tz_str] = match objs {
        Some(o) => o,
        None => [
            tuple_of(py, &raw.trans_idx)?,
            tuple_of(py, &raw.trans_utc)?,
            tuple_of(py, &raw.isdst)?,
            match &raw.tz_str {
                Some(b) => PyBytes::new(py, b).into_any(),
                None => none(py),
            },
        ],
    };
    slf.setattr(CORE_ATTR, Bound::new(py, Handle { data })?)?;
    slf.setattr("_trans_idx", idx)?;
    slf.setattr("_isdst", isdst)?;
    slf.setattr("_trans_utc", utc)?;
    slf.setattr("_tz_str", tz_str)?;
    slf.setattr("_fixed_offset", fixed)?;
    Ok(())
}

fn tz_init<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    let fileobj = v(a, 1)?;
    let filename = opt(a, 2).filter(|o| !o.is_none());
    let key = opt(a, 3).filter(|o| !o.is_none());

    let builtins = py.import("builtins")?;
    builtins
        .getattr("super")?
        .call1((tzfile_class(py)?, slf))?
        .call_method0("__init__")?;

    let mut opened: Option<Obj<'py>> = None;
    if fileobj.is_instance_of::<PyString>() {
        slf.setattr("_filename", fileobj)?;
        opened = Some(builtins.getattr("open")?.call1((fileobj, "rb"))?);
    } else if let Some(f) = filename {
        slf.setattr("_filename", f)?;
    } else if let Some(n) = getattr_opt(fileobj, "name")? {
        slf.setattr("_filename", n)?;
    } else if let Some(k) = key {
        slf.setattr("_filename", k)?;
    } else {
        slf.setattr("_filename", fileobj.repr()?)?;
    }

    if !fileobj.is_none() {
        match &opened {
            Some(f) => {
                let stream = f.call_method0("__enter__")?;
                let r = load_file(py, &stream).and_then(|raw| install(py, slf, &raw, None));
                match r {
                    Ok(()) => {
                        f.call_method1("__exit__", (py.None(), py.None(), py.None()))?;
                    }
                    Err(e) => {
                        let val = e.value(py).clone();
                        let ty = val.get_type();
                        let tb = e.traceback(py).map(|t| t.into_any());
                        f.call_method1("__exit__", (ty, val, tb))?;
                        return Err(e);
                    }
                }
            }
            None => {
                let raw = load_file(py, fileobj)?;
                install(py, slf, &raw, None)?;
            }
        }
    }
    slf.setattr("_key", key.cloned().unwrap_or_else(|| none(py)))?;
    Ok(none(py))
}

fn tz_key<'py>(_py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    v(a, 0)?.getattr("_key")
}

fn tz_repr<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    let name = slf.getattr("__class__")?.getattr("__name__")?;
    let r = slf.getattr("_filename")?.repr()?;
    Ok(PyString::new(py, &format!("{name}({r})")).into_any())
}

fn tz_eq<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let (slf, other) = (v(a, 0)?, v(a, 1)?);
    if !other.is_instance(&tzfile_class(py)?)? {
        return Ok(py.NotImplemented().into_bound(py));
    }
    let h1 = data_of(slf, "_trans_utc")?;
    let h2 = data_of(other, "_trans_utc")?;
    let (x, y) = (&h1.get().data, &h2.get().data);
    let fallback = match (&x.tz_after, &y.tz_after) {
        (TzAfter::Fixed(p), TzAfter::Fixed(q)) => p == q,
        (TzAfter::Rule(_), TzAfter::Rule(_)) => x.tz_str == y.tz_str,
        _ => false,
    };
    let eq = x.trans_utc == y.trans_utc
        && x.trans_local == y.trans_local
        && x.ttinfos == y.ttinfos
        && x.tti_before == y.tti_before
        && fallback;
    Ok(pyo3::types::PyBool::new(py, eq).to_owned().into_any())
}

fn tz_reduce<'py>(_py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    slf.call_method1("__reduce_ex__", (slf.py().None(),))
}

fn tz_reduce_ex<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    let h = data_of(slf, "_ttinfo_list")?;
    let utcoff: Vec<i64> = h.get().data.ttinfo_list.iter().map(|t| t.utcoff).collect();
    let abbr: Vec<&str> = h
        .get()
        .data
        .ttinfo_list
        .iter()
        .map(|t| t.tzname.as_str())
        .collect();
    let trans_idx = slf.getattr("_trans_idx")?;
    let isdst = slf.getattr("_isdst")?;
    let trans_utc = slf.getattr("_trans_utc")?;
    let tz_str = slf.getattr("_tz_str")?;
    let data = PyTuple::new(
        py,
        [
            trans_idx,
            trans_utc,
            PyList::new(py, utcoff)?.into_any(),
            isdst,
            PyList::new(py, abbr)?.into_any(),
            tz_str,
        ],
    )?;
    let unpickle = UNPICKLE
        .get(py)
        .map(|f| f.bind(py).clone())
        .ok_or_else(|| PyTypeError::new_err("dateutil.tz is not initialised"))?;
    let args = PyTuple::new(
        py,
        [
            slf.getattr("__class__")?,
            slf.getattr("_key")?,
            slf.getattr("_filename")?,
            data.into_any(),
        ],
    )?;
    let state = PyDict::new(py);
    let vars = py.import("builtins")?.getattr("vars")?.call1((slf,))?;
    let items = vars.call_method0("items")?;
    for item in items.try_iter()? {
        let item = item?;
        let (k, val): (Obj<'_>, Obj<'_>) = (item.get_item(0)?, item.get_item(1)?);
        let skip = match k.extract::<String>() {
            Ok(name) => name == CORE_ATTR || UNPICKLE_ATTRS.contains(&name.as_str()),
            Err(_) => false,
        };
        if !skip {
            state.set_item(k, val)?;
        }
    }
    if state.is_empty() {
        Ok(PyTuple::new(py, [unpickle, args.into_any()])?.into_any())
    } else {
        Ok(PyTuple::new(py, [unpickle, args.into_any(), state.into_any()])?.into_any())
    }
}

/// `_unpickle(cls, key, filename, data)`.
#[pyfunction]
fn _unpickle<'py>(
    py: Python<'py>,
    cls: Obj<'py>,
    key: Obj<'py>,
    filename: Obj<'py>,
    data: Obj<'py>,
) -> PyResult<Obj<'py>> {
    let obj = cls.call_method1("__new__", (&cls,))?;
    obj.setattr("_key", key)?;
    obj.setattr("_filename", filename)?;
    // `trans_idx, trans_utc, utcoff, isdst, abbr, tz_str = data`
    let items: Vec<Obj<'py>> = data.try_iter()?.collect::<PyResult<_>>()?;
    let [idx, utc, utcoff, isdst, abbr, tz_str]: [Obj<'py>; 6] =
        items.try_into().map_err(|items: Vec<Obj<'py>>| {
            if items.len() < 6 {
                PyValueError::new_err(format!(
                    "not enough values to unpack (expected 6, got {})",
                    items.len()
                ))
            } else {
                PyValueError::new_err(format!(
                    "too many values to unpack (expected 6, got {})",
                    items.len()
                ))
            }
        })?;
    let ints = |o: &Obj<'py>| -> PyResult<Vec<i64>> {
        o.try_iter()?.map(|x| x?.extract::<i64>()).collect()
    };
    let trans_idx: Vec<u8> = ints(&idx)?
        .into_iter()
        .map(|i| u8::try_from(i).map_err(|_| PyIndexError::new_err("list index out of range")))
        .collect::<PyResult<_>>()?;
    let raw = RawData {
        trans_idx,
        trans_utc: ints(&utc)?,
        utcoff: ints(&utcoff)?,
        isdst: ints(&isdst)?,
        abbr: abbr
            .try_iter()?
            .map(|x| x?.extract::<String>())
            .collect::<PyResult<_>>()?,
        tz_str: if tz_str.is_none() {
            None
        } else {
            Some(to_bytes(&tz_str)?)
        },
    };
    install(py, &obj, &raw, Some([idx, utc, isdst, tz_str]))?;
    Ok(obj)
}

fn build_class(py: Python<'_>) -> PyResult<Obj<'_>> {
    let ns = PyDict::new(py);
    ns.set_item("__module__", MODULE)?;
    ns.set_item("__doc__", include_str!("tz_file_doc.txt"))?;
    let set = |name: &str, f: PyResult<Obj<'_>>| ns.set_item(name, f?);
    set(
        "__init__",
        method(
            py,
            "tzfile.__init__",
            &["self", "fileobj", "filename", "key"],
            2,
            tz_init,
        ),
    )?;
    set("key", property(py, "tzfile.key", tz_key))?;
    set(
        "is_ambiguous",
        method(
            py,
            "tzfile.is_ambiguous",
            &["self", "dt"],
            2,
            tz_is_ambiguous,
        ),
    )?;
    set(
        "_is_ambiguous_or_imaginary",
        method(
            py,
            "tzfile._is_ambiguous_or_imaginary",
            &["self", "dt"],
            2,
            tz_is_ambiguous_or_imaginary,
        ),
    )?;
    set(
        "utcoffset",
        method(py, "tzfile.utcoffset", &["self", "dt"], 2, tz_utcoffset),
    )?;
    set("dst", method(py, "tzfile.dst", &["self", "dt"], 2, tz_dst))?;
    set(
        "tzname",
        method(py, "tzfile.tzname", &["self", "dt"], 2, tz_tzname),
    )?;
    set(
        "fromutc",
        method(py, "tzfile.fromutc", &["self", "dt"], 2, tz_fromutc),
    )?;
    set(
        "__reduce__",
        method(py, "tzfile.__reduce__", &["self"], 1, tz_reduce),
    )?;
    set(
        "__reduce_ex__",
        method(
            py,
            "tzfile.__reduce_ex__",
            &["self", "protocol"],
            2,
            tz_reduce_ex,
        ),
    )?;
    set(
        "__eq__",
        method(py, "tzfile.__eq__", &["self", "other"], 2, tz_eq),
    )?;
    set(
        "__repr__",
        method(py, "tzfile.__repr__", &["self"], 1, tz_repr),
    )?;
    ns.set_item("__hash__", py.None())?;
    let frozen = py.import("builtins")?.getattr("frozenset")?;
    ns.set_item("_UNPICKLE_ATTRS", frozen.call1((UNPICKLE_ATTRS.to_vec(),))?)?;
    let base = super::tz_core::tz_classes(py)?.tzinfo_base.bind(py).clone();
    py.get_type::<PyType>()
        .call1(("tzfile", PyTuple::new(py, [base])?, ns))
}

// ---------------------------------------------------------------------------
// module population
// ---------------------------------------------------------------------------

/// Add this task's names to both `dateutil.tz` and `dateutil.tz.tz` (same objects in each).
pub fn populate(tz: &Bound<'_, PyModule>, tz_tz: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = tz.py();
    py.get_type::<MethodDescr>()
        .setattr("__module__", "builtins")?;
    py.get_type::<Handle>().setattr("__module__", MODULE)?;

    let cls = build_class(py)?;
    let _ = CLASS.set(py, cls.clone().unbind());

    // Registering this module in `sys.modules` needs the frozen lib.rs (see requests/).
    let tzfile_mod = PyModule::new(py, MODULE)?;
    let unpickle = wrap_pyfunction!(_unpickle, &tzfile_mod)?;
    let _ = UNPICKLE.set(py, unpickle.clone().into_any().unbind());
    tzfile_mod.add("tzfile", &cls)?;
    tzfile_mod.add("_unpickle", &unpickle)?;
    tz.add("_tzfile", &tzfile_mod)?;

    reset_from_env(py, 2)?;

    let warn_ns = PyDict::new(py);
    warn_ns.set_item("__module__", "dateutil.tz.tz")?;
    warn_ns.set_item(
        "__doc__",
        "Warning raised when :func:`gettz` is given a key outside of TZPATH.\n\n    Relative keys like ``\"../../etc/localtime\"`` resolve to files outside of\n    every directory on :data:`TZPATH`. Support for these is deprecated, and a\n    warnings filter turns this warning into an error by default. To keep the\n    old behavior for now, filter it out, e.g.::\n\n        warnings.filterwarnings(\n            \"ignore\", category=dateutil.tz.DeprecatedTzKeyWarning\n        )\n\n    Absolute paths to TZif files are not affected.\n    ",
    )?;
    let future = py.import("builtins")?.getattr("FutureWarning")?;
    let warning = py.get_type::<PyType>().call1((
        "DeprecatedTzKeyWarning",
        PyTuple::new(py, [future])?,
        warn_ns,
    ))?;

    let reset = PyCFunction::new_closure(
        py,
        Some(c"reset_tzpath"),
        None,
        |args: &Bound<'_, PyTuple>, kw: Option<&Bound<'_, PyDict>>| -> PyResult<Py<PyAny>> {
            let vals = bind("reset_tzpath", &["to"], 0, args, kw)?;
            reset_tzpath_impl(args.py(), opt(&vals, 0).cloned())?;
            Ok(args.py().None())
        },
    )?;
    reset.setattr("__module__", "zoneinfo._tzpath").ok();
    let avail = PyCFunction::new_closure(
        py,
        Some(c"available_iana_timezones"),
        None,
        |args: &Bound<'_, PyTuple>, kw: Option<&Bound<'_, PyDict>>| -> PyResult<Py<PyAny>> {
            bind("available_iana_timezones", &[], 0, args, kw)?;
            Ok(available_iana_timezones_impl(args.py())?
                .into_any()
                .unbind())
        },
    )?;
    avail.setattr("__module__", "dateutil.tz.tz").ok();
    let getattr_fn = PyCFunction::new_closure(
        py,
        Some(c"__getattr__"),
        None,
        |args: &Bound<'_, PyTuple>, _kw: Option<&Bound<'_, PyDict>>| -> PyResult<Py<PyAny>> {
            let name: String = args.get_item(0)?.extract()?;
            Ok(tz_getattr(args.py(), &name)?.unbind())
        },
    )?;

    for m in [tz, tz_tz] {
        m.add("tzfile", &cls)?;
        m.add("tzwin", py.None())?;
        m.add("tzwinlocal", py.None())?;
        m.add("DeprecatedTzKeyWarning", &warning)?;
        m.add("available_iana_timezones", &avail)?;
    }
    tz.add("reset_tzpath", &reset)?;
    tz.add("__getattr__", &getattr_fn)?;
    Ok(())
}
