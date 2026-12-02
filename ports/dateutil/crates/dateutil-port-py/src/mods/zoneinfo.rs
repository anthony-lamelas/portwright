//! Python bindings for the deprecated `dateutil.zoneinfo` module.
//!
//! Zone data comes from the `tzdata` package, read as files like `tz_parser` does.

use dateutil_port_core::zoneinfo::inflate;
use dateutil_port_core::zoneinfo::json::{self, Json};
use dateutil_port_core::zoneinfo::tar;
use pyo3::exceptions::{
    PyAttributeError, PyImportError, PyNotImplementedError, PyTypeError, PyValueError,
};
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::{PyBool, PyBytes, PyCFunction, PyDict, PyList, PyString, PyTuple};

use super::tz_core::{bind, none, string, v, Body, Ns, Obj, Vals};
use super::tz_file::tzfile_class;

const METADATA_FN: &str = "METADATA";

static ZIF_CLS: PyOnceLock<Py<PyAny>> = PyOnceLock::new();

/// The `DeprecationWarning` of importing `dateutil.zoneinfo`.
pub(crate) fn warn_deprecated_import(py: Python<'_>, stacklevel: i32) -> PyResult<()> {
    let cat = py.get_type::<pyo3::exceptions::PyDeprecationWarning>();
    PyErr::warn(
        py,
        &cat,
        c"The `dateutil.zoneinfo` module has been replaced with a wrapper around the tzdata package, and its use is deprecated, to be removed in a future version. Use the standard library module `zoneinfo` or `dateutil.tz` instead.",
        stacklevel,
    )
}

fn warn(py: Python<'_>, msg: &str) -> PyResult<()> {
    let cat = py.get_type::<pyo3::exceptions::PyDeprecationWarning>();
    let msg = std::ffi::CString::new(msg).map_err(|e| PyValueError::new_err(e.to_string()))?;
    PyErr::warn(py, &cat, &msg, 1)
}

fn zif_new<'py>(py: Python<'py>) -> PyResult<Obj<'py>> {
    match ZIF_CLS.get(py) {
        Some(c) => c.bind(py).call0(),
        None => Err(PyTypeError::new_err("dateutil.zoneinfo is not initialised")),
    }
}

fn zoneinfofile_init<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    match a.get(1).and_then(|o| o.as_ref()) {
        Some(s) if !s.is_none() => slf.getattr("_load_legacy_zonefile_stream")?.call1((s,))?,
        _ => slf.getattr("_eager_load_tzdata")?.call0()?,
    };
    Ok(none(py))
}

fn eager_load<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    let tzdata = match py.import("tzdata") {
        Ok(m) => m,
        Err(e) if e.is_instance_of::<PyImportError>(py) => {
            let err = PyImportError::new_err(
                "The tzdata module is required to use ZoneInfoFile; either add a dependency on tzdata or migrate away from dateutil.zoneinfo.",
            );
            err.set_cause(py, Some(e));
            return Err(err);
        }
        Err(e) => return Err(e),
    };
    let tzfile = tzfile_class(py)?;
    let zone_dict = PyDict::new(py);
    for key in super::tzdata_impl::load_tzdata_keys(py)?.try_iter()? {
        let key = key?;
        let f = super::tzdata_impl::load_tzdata(py, &key)?;
        let value = super::tzdata_impl::with_context(&f, |stream| {
            let kw = PyDict::new(py);
            kw.set_item("key", &key)?;
            tzfile.call((stream,), Some(&kw))
        })?;
        zone_dict.set_item(&key, value)?;
    }
    slf.setattr("zones", zone_dict)?;
    let md = PyDict::new(py);
    md.set_item("metadata_version", "3.0")?;
    md.set_item("tzversion", tzdata.getattr("IANA_VERSION")?)?;
    slf.setattr("metadata", md)?;
    Ok(none(py))
}

/// What `TarFile.extractfile` returns for a regular member: a reader over its data.
#[pyclass(frozen, name = "ExFileObject", module = "tarfile")]
struct ExFileObject {
    data: Vec<u8>,
    pos: std::sync::atomic::AtomicUsize,
}

#[pymethods]
impl ExFileObject {
    #[pyo3(signature = (size=None))]
    fn read<'py>(&self, py: Python<'py>, size: Option<i64>) -> Bound<'py, PyBytes> {
        use std::sync::atomic::Ordering;
        let pos = self.pos.load(Ordering::Relaxed).min(self.data.len());
        let rest = self.data.len() - pos;
        let n = match size {
            Some(n) if n >= 0 => usize::try_from(n).unwrap_or(usize::MAX).min(rest),
            _ => rest,
        };
        self.pos.store(pos + n, Ordering::Relaxed);
        PyBytes::new(py, self.data.get(pos..pos + n).unwrap_or(&[]))
    }

    fn close(&self) {}
}

static TAR_ERRORS: PyOnceLock<(Py<PyAny>, Py<PyAny>)> = PyOnceLock::new();

/// `(tarfile.ReadError, json.JSONDecodeError)` look-alikes with the originals' names.
fn error_classes<'py>(py: Python<'py>) -> PyResult<(Obj<'py>, Obj<'py>)> {
    if let Some((r, j)) = TAR_ERRORS.get(py) {
        return Ok((r.bind(py).clone(), j.bind(py).clone()));
    }
    let builtins = py.import("builtins")?;
    let exc = builtins.getattr("Exception")?;
    let mk = |name: &str, module: &str, base: &Obj<'py>| -> PyResult<Obj<'py>> {
        let ns = Ns::new(py, module, "")?;
        ns.build(name, std::slice::from_ref(base), None)
    };
    let tar_error = mk("TarError", "tarfile", &exc)?;
    let read_error = mk("ReadError", "tarfile", &tar_error)?;
    let json_error = mk(
        "JSONDecodeError",
        "json.decoder",
        &builtins.getattr("ValueError")?,
    )?;
    let _ = TAR_ERRORS.set(
        py,
        (read_error.clone().unbind(), json_error.clone().unbind()),
    );
    Ok((read_error, json_error))
}

fn decode_surrogateescape<'py>(py: Python<'py>, b: &[u8]) -> PyResult<Obj<'py>> {
    PyBytes::new(py, b).call_method1("decode", ("utf-8", "surrogateescape"))
}

fn code_points<'py>(py: Python<'py>, cps: &[u32]) -> PyResult<Obj<'py>> {
    let bytes: Vec<u8> = cps.iter().flat_map(|c| c.to_le_bytes()).collect();
    PyBytes::new(py, &bytes).call_method1("decode", ("utf-32-le", "surrogatepass"))
}

fn json_to_py<'py>(py: Python<'py>, j: &Json) -> PyResult<Obj<'py>> {
    let builtins = py.import("builtins")?;
    Ok(match j {
        Json::Null => none(py),
        Json::Bool(b) => PyBool::new(py, *b).to_owned().into_any(),
        Json::Int(t) => builtins.getattr("int")?.call1((t,))?,
        Json::Float(t) => builtins.getattr("float")?.call1((t,))?,
        Json::Str(s) => code_points(py, s)?,
        Json::Array(items) => {
            let l = PyList::empty(py);
            for i in items {
                l.append(json_to_py(py, i)?)?;
            }
            l.into_any()
        }
        Json::Object(items) => {
            let d = PyDict::new(py);
            for (k, v) in items {
                d.set_item(code_points(py, k)?, json_to_py(py, v)?)?;
            }
            d.into_any()
        }
    })
}

fn json_loads<'py>(py: Python<'py>, text: &str) -> PyResult<Obj<'py>> {
    match json::loads(text) {
        Ok(j) => json_to_py(py, &j),
        Err(e) => {
            let (_, cls) = error_classes(py)?;
            let err = cls.call1((e.message(),))?;
            err.setattr("msg", e.msg)?;
            err.setattr("doc", text)?;
            err.setattr("pos", e.pos)?;
            err.setattr("lineno", e.lineno)?;
            err.setattr("colno", e.colno)?;
            Err(PyErr::from_value(err))
        }
    }
}

fn read_error<'py>(py: Python<'py>, msg: &str) -> PyResult<PyErr> {
    let (cls, _) = error_classes(py)?;
    Ok(PyErr::from_value(cls.call1((msg,))?))
}

fn load_legacy<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    let stream = v(a, 1)?;
    // The checks `tarfile.TarFile.open(fileobj=...)` makes before it reads anything.
    if !stream.is_truthy()? {
        return Err(PyValueError::new_err("nothing to open"));
    }
    let saved = stream.call_method0("tell")?;
    let raw = stream.call_method0("read")?;
    let mut bytes: Vec<u8> = match raw.cast::<PyBytes>() {
        Ok(b) => b.as_bytes().to_vec(),
        Err(_) => return Err(PyTypeError::new_err("can't concat str to bytes")),
    };
    let gz_total = if bytes.starts_with(&[0x1f, 0x8b]) {
        Some(bytes.len())
    } else {
        None
    };
    if gz_total.is_some() {
        match inflate::gunzip(&bytes) {
            Ok(d) => bytes = d,
            Err(_) => {
                stream.call_method1("seek", (&saved,))?;
                return Err(read_error(
                    py,
                    &tar::open_failure_message(&bytes, "bad gzip"),
                )?);
            }
        }
    }
    if tar::is_compressed(&bytes) {
        return Err(PyNotImplementedError::new_err(
            "compressed zoneinfo tarballs are not supported",
        ));
    }
    let archive = match tar::parse(&bytes) {
        Ok(m) => m,
        Err(tar::TarFailure::Open(m)) => {
            stream.call_method1("seek", (&saved,))?;
            return Err(read_error(py, &tar::open_failure_message(&bytes, &m))?);
        }
        Err(tar::TarFailure::Late(m)) => return Err(read_error(py, &m)?),
    };
    let members = archive.members;
    let mut last_pos = archive.end_pos;
    let tzfile = tzfile_class(py)?;
    let zones = PyDict::new(py);
    for m in members.iter().filter(|m| m.is_file()) {
        let name = decode_surrogateescape(py, &m.name)?;
        if name.eq(METADATA_FN)? {
            continue;
        }
        let kw = PyDict::new(py);
        kw.set_item("filename", &name)?;
        let f = Bound::new(
            py,
            ExFileObject {
                data: m.data.clone(),
                pos: 0.into(),
            },
        )?;
        last_pos = m.offset_data + m.data.len().min(8192);
        let built = tzfile.call((f,), Some(&kw));
        if built.is_err() {
            stream.call_method1("seek", (gz_total.unwrap_or(last_pos),))?;
        }
        zones.set_item(&name, built?)?;
    }
    let links = PyDict::new(py);
    for m in members
        .iter()
        .filter(|m| m.is_hard_link() || m.is_sym_link())
    {
        let target = zones
            .as_any()
            .get_item(decode_surrogateescape(py, &m.linkname)?)?;
        links.set_item(decode_surrogateescape(py, &m.name)?, target)?;
    }
    zones.call_method1("update", (links,))?;
    slf.setattr("zones", &zones)?;
    let meta = members
        .iter()
        .rev()
        .find(|m| m.name == METADATA_FN.as_bytes());
    match meta {
        None => slf.setattr("metadata", py.None())?,
        Some(m) => {
            let data = match m.is_file() {
                true => m.data.clone(),
                false => match resolve_link(&members, m) {
                    Some(t) => t.data.clone(),
                    None => {
                        return Err(PyAttributeError::new_err(
                            "'NoneType' object has no attribute 'read'",
                        ))
                    }
                },
            };
            if let Some(t) = resolve_link(&members, m) {
                last_pos = t.offset_data + t.data.len().min(8192);
            }
            let text = PyBytes::new(py, &data).call_method1("decode", ("UTF-8",))?;
            let text: String = text.extract()?;
            stream.call_method1("seek", (gz_total.unwrap_or(last_pos),))?;
            slf.setattr("metadata", json_loads(py, &text)?)?;
            return Ok(none(py));
        }
    }
    stream.call_method1("seek", (gz_total.unwrap_or(last_pos),))?;
    Ok(none(py))
}

fn resolve_link<'a>(members: &'a [tar::Member], m: &'a tar::Member) -> Option<&'a tar::Member> {
    let mut cur = m;
    for _ in 0..16 {
        if cur.is_file() {
            return Some(cur);
        }
        if !(cur.is_hard_link() || cur.is_sym_link()) {
            return None;
        }
        cur = members.iter().rev().find(|x| x.name == cur.linkname)?;
    }
    None
}

fn zif_get<'py>(_py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    let name = v(a, 1)?;
    let default = a
        .get(2)
        .and_then(|o| o.clone())
        .unwrap_or_else(|| none(slf.py()));
    slf.getattr("zones")?.call_method1("get", (name, default))
}

fn shared_instance<'py>(py: Python<'py>, list: &Obj<'py>) -> PyResult<Obj<'py>> {
    if list.len()? == 0 {
        list.call_method1("append", (zif_new(py)?,))?;
    }
    list.get_item(0)
}

const GETTZ_MSG: &str = "zoneinfo.gettz() will be removed in future versions, to use the dateutil-provided zoneinfo files, instantiate a ZoneInfoFile object and use ZoneInfoFile.zones.get() instead. See the documentation for details.";
const METADATA_MSG: &str = "zoneinfo.gettz_db_metadata() will be removed in future versions, to use the dateutil-provided zoneinfo files, ZoneInfoFile object and query the 'metadata' attribute instead. See the documentation for details.";

/// Add this task's classes, functions and constants to its module.
pub fn populate(module: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = module.py();
    let list = PyList::empty(py);
    let list_ref = list.clone().unbind();
    let tzfile = tzfile_class(py)?;
    let ns = Ns::new(py, "dateutil.zoneinfo", "")?;
    let methods: [(&str, &'static str, &'static [&'static str], usize, Body); 4] = [
        (
            "__init__",
            "ZoneInfoFile.__init__",
            &["self", "zonefile_stream"],
            1,
            zoneinfofile_init,
        ),
        (
            "_eager_load_tzdata",
            "ZoneInfoFile._eager_load_tzdata",
            &["self"],
            1,
            eager_load,
        ),
        (
            "_load_legacy_zonefile_stream",
            "ZoneInfoFile._load_legacy_zonefile_stream",
            &["self", "zonefile_stream"],
            2,
            load_legacy,
        ),
        (
            "get",
            "ZoneInfoFile.get",
            &["self", "name", "default"],
            2,
            zif_get,
        ),
    ];
    for (n, q, p, r, b) in methods {
        ns.method(n, q, p, r, b)?;
    }
    let cls = ns.build("ZoneInfoFile", &[], None)?;
    cls.getattr("get")?.setattr("__doc__", "\n        Wrapper for :func:`ZoneInfoFile.zones.get`. This is a convenience method\n        for retrieving zones from the zone dictionary.\n\n        :param name:\n            The name of the zone to retrieve. (Generally IANA zone names)\n\n        :param default:\n            The value to return in the event of a missing key.\n\n        .. versionadded:: 2.6.0\n\n        ").ok();
    module.add("ZoneInfoFile", &cls)?;
    module.add("tzfile", tzfile)?;
    module.add("ZONEFILENAME", py.None())?;
    module.add("METADATA_FN", METADATA_FN)?;
    module.add("_CLASS_ZONE_INSTANCE", &list)?;
    let _ = ZIF_CLS.set(py, cls.clone().unbind());
    module.add(
        "__all__",
        PyList::new(py, ["get_zonefile_instance", "gettz", "gettz_db_metadata"])?,
    )?;
    let _ = string;

    // get_zonefile_instance: a callable object so `_cached_instance` can be stored on it.
    let gz_ns = Ns::new(py, "dateutil.zoneinfo", "")?;
    gz_ns.set(
        "__call__",
        super::tz_core::star_method(py, |slf, args, kwargs| {
            let py = slf.py();
            let vals =
                super::tz_core::bind("get_zonefile_instance", &["new_instance"], 0, args, kwargs)?;
            let new_instance = match vals.first().and_then(|o| o.as_ref()) {
                Some(n) => n.is_truthy()?,
                None => false,
            };
            let mut zif = if new_instance {
                none(py)
            } else {
                slf.getattr("_cached_instance").unwrap_or_else(|_| none(py))
            };
            if zif.is_none() {
                zif = zif_new(py)?;
                slf.setattr("_cached_instance", &zif)?;
            }
            Ok(zif)
        })?,
    )?;
    gz_ns.set("__name__", "get_zonefile_instance")?;
    let gz_cls = gz_ns.build("function", &[], None)?;
    module.add("get_zonefile_instance", gz_cls.call0()?)?;

    let list_ref2 = list_ref.clone_ref(py);
    let gettz = PyCFunction::new_closure(
        py,
        Some(c"gettz"),
        None,
        move |args: &Bound<'_, PyTuple>,
              kwargs: Option<&Bound<'_, PyDict>>|
              -> PyResult<Py<PyAny>> {
            let py = args.py();
            let vals = bind("gettz", &["name"], 1, args, kwargs)?;
            warn(py, GETTZ_MSG)?;
            let inst = shared_instance(py, list_ref.bind(py))?;
            Ok(inst
                .getattr("zones")?
                .call_method1("get", (v(&vals, 0)?,))?
                .unbind())
        },
    )?;
    module.add("gettz", gettz)?;
    let meta = PyCFunction::new_closure(
        py,
        Some(c"gettz_db_metadata"),
        None,
        move |args: &Bound<'_, PyTuple>,
              kwargs: Option<&Bound<'_, PyDict>>|
              -> PyResult<Py<PyAny>> {
            let py = args.py();
            bind("gettz_db_metadata", &[], 0, args, kwargs)?;
            warn(py, METADATA_MSG)?;
            Ok(shared_instance(py, list_ref2.bind(py))?
                .getattr("metadata")?
                .unbind())
        },
    )?;
    module.add("gettz_db_metadata", meta)?;
    let _ = PyString::new(py, "");
    Ok(())
}
