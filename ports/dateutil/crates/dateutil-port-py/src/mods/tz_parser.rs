//! Python bindings for the `tz_parser` task: `tzstr` and `gettz`, added to both
//! `dateutil.tz` and `dateutil.tz.tz` (same objects in each).

use pyo3::exceptions::{PyOSError, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::{PyBytes, PyDict, PyList, PyString, PyTuple, PyWeakrefReference};

use super::parser_mod::{pys, rs, tz_parse};
use super::tz_core::{bool_obj, none, opt, tz_classes, v, Ns, Obj, Vals};

const TZ: &str = "dateutil.tz.tz";
const FACT: &str = "dateutil.tz._factories";

static TZSTR: PyOnceLock<Py<PyAny>> = PyOnceLock::new();
static TZFILE: PyOnceLock<Py<PyAny>> = PyOnceLock::new();
static DEPRECATED_FORMAT: PyOnceLock<Py<PyAny>> = PyOnceLock::new();
static KEY_WARNING: PyOnceLock<Py<PyAny>> = PyOnceLock::new();

fn stored<'py>(py: Python<'py>, cell: &PyOnceLock<Py<PyAny>>) -> PyResult<Obj<'py>> {
    cell.get(py)
        .map(|c| c.bind(py).clone())
        .ok_or_else(|| PyTypeError::new_err("dateutil.tz is not initialised"))
}

/// The `tzstr` class.
pub(crate) fn tzstr_class(py: Python<'_>) -> PyResult<Obj<'_>> {
    stored(py, &TZSTR)
}

/// `dateutil.tz.DeprecatedTzFormatWarning`.
pub(crate) fn deprecated_format_warning(py: Python<'_>) -> PyResult<Obj<'_>> {
    stored(py, &DEPRECATED_FORMAT)
}

fn builtin<'py>(py: Python<'py>, name: &str) -> PyResult<Obj<'py>> {
    py.import("builtins")?.getattr(name)
}

// ---------------------------------------------------------------------------
// tzstr
// ---------------------------------------------------------------------------

fn tzstr_init<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let (slf, s) = (v(a, 0)?, v(a, 1)?);
    let posix_offset = match opt(a, 2) {
        Some(p) => p.is_truthy()?,
        None => false,
    };
    slf.setattr("_s", s)?;
    let res = match tz_parse(py, s)? {
        Some(r) if !r.any_unused_tokens => r,
        _ => return Err(PyValueError::new_err("unknown string format")),
    };
    let mut stdoffset = res.stdoffset;
    let gmt = matches!(res.stdabbr.as_deref(), Some("GMT") | Some("UTC"));
    if gmt && !posix_offset {
        match stdoffset {
            Some(o) => stdoffset = Some(-o),
            None => {
                return Err(PyTypeError::new_err(
                    "unsupported operand type(s) for *=: 'NoneType' and 'int'",
                ))
            }
        }
    }
    let opt_s = |x: &Option<String>| -> PyResult<Obj<'py>> {
        Ok(match x {
            Some(t) => pys(py, t)?,
            None => none(py),
        })
    };
    let opt_i = |x: Option<i64>| -> Obj<'py> {
        match x {
            Some(n) => pyo3::types::PyInt::new(py, n).into_any(),
            None => none(py),
        }
    };
    let kw = PyDict::new(py);
    kw.set_item("start", false)?;
    kw.set_item("end", false)?;
    let range_init = tz_classes(py)?.tzrange.bind(py).getattr("__init__")?;
    range_init.call(
        (
            slf,
            opt_s(&res.stdabbr)?,
            opt_i(stdoffset),
            opt_s(&res.dstabbr)?,
            opt_i(res.dstoffset),
        ),
        Some(&kw),
    )?;
    let has_dst = res.dstabbr.as_deref().is_some_and(|s| !s.is_empty());
    if !has_dst {
        slf.setattr("_start_delta", py.None())?;
        slf.setattr("_end_delta", py.None())?;
    } else {
        let start = slf.call_method1("_delta", (super::parser_mod::attr_obj(py, &res.start)?,))?;
        slf.setattr("_start_delta", &start)?;
        if start.is_truthy()? {
            let kw = PyDict::new(py);
            kw.set_item("isend", 1)?;
            let end = slf.call_method(
                "_delta",
                (super::parser_mod::attr_obj(py, &res.end)?,),
                Some(&kw),
            )?;
            slf.setattr("_end_delta", end)?;
        }
    }
    let hasdst = slf.getattr("_start_delta")?.is_truthy()?;
    slf.setattr("hasdst", hasdst)?;
    Ok(none(py))
}

fn truthy_attr(x: &Obj<'_>, name: &str) -> PyResult<Option<Obj<'static>>> {
    let _ = (x, name);
    Ok(None)
}

fn tzstr_delta<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let _ = truthy_attr;
    let (slf, x) = (v(a, 0)?, v(a, 1)?);
    let isend = match opt(a, 2) {
        Some(o) => o.is_truthy()?,
        None => false,
    };
    let get = |n: &str| x.getattr(n);
    let kwargs = PyDict::new(py);
    let month = get("month")?;
    if !month.is_none() {
        kwargs.set_item("month", &month)?;
        let weekday = get("weekday")?;
        if !weekday.is_none() {
            let week = get("week")?;
            let class = super::relativedelta::weekday_instances(py)?
                .get_item(0)?
                .get_type();
            kwargs.set_item("weekday", class.call1((&weekday, &week))?)?;
            if week.gt(0)? {
                kwargs.set_item("day", 1)?;
            } else {
                kwargs.set_item("day", 31)?;
            }
        } else {
            let day = get("day")?;
            if day.is_truthy()? {
                kwargs.set_item("day", day)?;
            }
        }
    } else {
        let yday = get("yday")?;
        if !yday.is_none() {
            kwargs.set_item("yearday", yday)?;
        } else {
            let jyday = get("jyday")?;
            if !jyday.is_none() {
                kwargs.set_item("nlyearday", jyday)?;
            }
        }
    }
    if kwargs.is_empty() {
        let wd = super::relativedelta::weekday_instances(py)?.get_item(6)?;
        if !isend {
            kwargs.set_item("month", 4)?;
            kwargs.set_item("day", 1)?;
            kwargs.set_item("weekday", wd.call1((1,))?)?;
        } else {
            kwargs.set_item("month", 10)?;
            kwargs.set_item("day", 31)?;
            kwargs.set_item("weekday", wd.call1((-1,))?)?;
        }
    }
    let time = get("time")?;
    let mut seconds = if time.is_none() {
        pyo3::types::PyInt::new(py, 7200).into_any()
    } else {
        time
    };
    if isend {
        let delta = slf
            .getattr("_dst_offset")?
            .sub(slf.getattr("_std_offset")?)?;
        let adj = delta
            .getattr("seconds")?
            .add(delta.getattr("days")?.mul(86400)?)?;
        seconds = seconds.sub(adj)?;
    }
    kwargs.set_item("seconds", seconds)?;
    super::relativedelta::make_relativedelta(py, &kwargs)
}

fn tzstr_repr<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    let name = slf.getattr("__class__")?.getattr("__name__")?;
    Ok(PyString::new(py, &format!("{}({})", name, slf.getattr("_s")?.repr()?)).into_any())
}

// -- factory metaclass -------------------------------------------------------

const STRONG_CACHE_SIZE: usize = 8;

fn factory_init<'py>(
    cls: &Obj<'py>,
    _args: &Bound<'py, PyTuple>,
    _kwargs: Option<&Bound<'py, PyDict>>,
) -> PyResult<Obj<'py>> {
    let py = cls.py();
    cls.setattr("_TzStrFactory__instances", PyDict::new(py))?;
    cls.setattr("_TzStrFactory__strong_cache", PyDict::new(py))?;
    cls.setattr("_TzStrFactory__strong_cache_size", STRONG_CACHE_SIZE)?;
    cls.setattr("_TzStrFactory__cache_lock", Bound::new(py, Lock {})?)?;
    Ok(none(py))
}

fn weak_get<'py>(weak: &Bound<'py, PyDict>, key: &Obj<'py>) -> PyResult<Option<Obj<'py>>> {
    match weak.get_item(key)? {
        Some(r) => Ok(r.cast_into::<PyWeakrefReference>()?.upgrade()),
        None => Ok(None),
    }
}

fn lru_touch<'py>(
    strong: &Bound<'py, PyDict>,
    key: &Obj<'py>,
    value: &Obj<'py>,
    size: usize,
) -> PyResult<()> {
    let existing = strong.get_item(key)?;
    if existing.is_some() {
        strong.del_item(key)?;
    }
    strong.set_item(key, existing.unwrap_or_else(|| value.clone()))?;
    if strong.len() > size {
        if let Some(first) = strong.keys().iter().next() {
            strong.del_item(first)?;
        }
    }
    Ok(())
}

fn factory_call<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let (cls, s) = (v(a, 0)?, v(a, 1)?);
    let posix = opt(a, 2).cloned().unwrap_or_else(|| bool_obj(py, false));
    let key = PyTuple::new(py, [s.clone(), posix.clone()])?.into_any();
    let weak = cls
        .getattr("_TzStrFactory__instances")?
        .cast_into::<PyDict>()?;
    let strong = cls
        .getattr("_TzStrFactory__strong_cache")?
        .cast_into::<PyDict>()?;
    let size: usize = cls
        .getattr("_TzStrFactory__strong_cache_size")?
        .extract()
        .unwrap_or(STRONG_CACHE_SIZE);
    let instance = match weak_get(&weak, &key)? {
        Some(i) => i,
        None => {
            let inst = cls.call_method1("instance", (s, &posix))?;
            if weak.len() > 64 {
                let mut dead = Vec::new();
                for (k, val) in weak.iter() {
                    if val.cast_into::<PyWeakrefReference>()?.upgrade().is_none() {
                        dead.push(k);
                    }
                }
                for k in dead {
                    weak.del_item(k)?;
                }
            }
            weak.set_item(&key, PyWeakrefReference::new(&inst)?)?;
            inst
        }
    };
    lru_touch(&strong, &key, &instance, size)?;
    Ok(instance)
}

/// A stand-in for `_thread.allocate_lock()`.
#[pyclass(name = "lock", module = "_thread", frozen)]
struct Lock {}

#[pymethods]
impl Lock {
    fn __enter__(&self) -> bool {
        true
    }

    #[pyo3(signature = (*_args))]
    fn __exit__(&self, _args: &Bound<'_, PyTuple>) -> bool {
        false
    }

    #[pyo3(signature = (blocking=true, timeout=-1.0))]
    fn acquire(&self, blocking: bool, timeout: f64) -> bool {
        let _ = (blocking, timeout);
        true
    }

    fn release(&self) {}

    fn locked(&self) -> bool {
        false
    }
}

fn build_tzstr<'py>(py: Python<'py>) -> PyResult<Obj<'py>> {
    let c = tz_classes(py)?;
    let type_cls = py.get_type::<pyo3::types::PyType>().into_any();
    let factory_base = c
        .tzoffset
        .bind(py)
        .get_type()
        .getattr("__mro__")?
        .get_item(1)?;
    // Metaclass `_TzStrFactory(_TzFactory)`.
    let ns = Ns::new(py, FACT, "")?;
    ns.set("__init__", super::tz_core::star_method(py, factory_init)?)?;
    ns.method(
        "__call__",
        "_TzStrFactory.__call__",
        &["cls", "s", "posix_offset"],
        2,
        factory_call,
    )?;
    let meta = ns.build("_TzStrFactory", &[factory_base], None)?;
    let _ = type_cls;

    let ns = Ns::new(py, TZ, TZSTR_DOC)?;
    ns.method(
        "__init__",
        "tzstr.__init__",
        &["self", "s", "posix_offset"],
        2,
        tzstr_init,
    )?;
    ns.method(
        "_delta",
        "tzstr._delta",
        &["self", "x", "isend"],
        2,
        tzstr_delta,
    )?;
    ns.method("__repr__", "tzstr.__repr__", &["self"], 1, tzstr_repr)?;
    ns.build("tzstr", &[c.tzrange.bind(py).clone()], Some(&meta))
}

const TZSTR_DOC: &str = "\n    ``tzstr`` objects are time zone objects specified by a time-zone string as\n    it would be passed to a ``TZ`` variable on POSIX-style systems (see\n    the `GNU C Library: TZ Variable`_ for more details).\n\n    There is one notable exception, which is that POSIX-style time zones use an\n    inverted offset format, so normally ``GMT+3`` would be parsed as an offset\n    3 hours *behind* GMT. The ``tzstr`` time zone object will parse this as an\n    offset 3 hours *ahead* of GMT. If you would like to maintain the POSIX\n    behavior, pass a ``True`` value to ``posix_offset``.\n\n    The :class:`tzrange` object provides the same functionality, but is\n    specified using :class:`relativedelta.relativedelta` objects. rather than\n    strings.\n\n    :param s:\n        A time zone string in ``TZ`` variable format. This can be a\n        :class:`bytes`, :class:`str` or a stream emitting Unicode characters\n        (e.g. :class:`StringIO`).\n\n    :param posix_offset:\n        Optional. If set to ``True``, interpret strings such as ``GMT+3`` or\n        ``UTC+3`` as being 3 hours *behind* UTC rather than ahead, per the\n        POSIX standard.\n\n    .. caution::\n\n        Prior to version 2.7.0, this function also supported time zones\n        in the format:\n\n            * ``EST5EDT,4,0,6,7200,10,0,26,7200,3600``\n            * ``EST5EDT,4,1,0,7200,10,-1,0,7200,3600``\n\n        This format is non-standard and has been deprecated; this function\n        will raise a :class:`DeprecatedTZFormatWarning` until\n        support is removed in a future version.\n\n    .. _`GNU C Library: TZ Variable`:\n        https://www.gnu.org/software/libc/manual/html_node/TZ-Variable.html\n    ";

// ---------------------------------------------------------------------------
// gettz
// ---------------------------------------------------------------------------

const TZFILES: [&str; 2] = ["/etc/localtime", "localtime"];

fn is_file(p: &str) -> bool {
    !p.contains('\0') && std::fs::metadata(p).is_ok_and(|m| m.is_file())
}

fn join(base: &str, name: &str) -> String {
    if name.starts_with('/') {
        name.to_string()
    } else if base.is_empty() || base.ends_with('/') {
        format!("{base}{name}")
    } else {
        format!("{base}/{name}")
    }
}

/// `os.path.normpath(name).split('/', 1)[0] == '..'` for a relative path.
fn escapes_tzpath(name: &str) -> bool {
    let mut comps: Vec<&str> = Vec::new();
    for c in name.split('/') {
        if c.is_empty() || c == "." {
            continue;
        }
        if c != ".." || (comps.is_empty() && !name.starts_with('/')) || comps.last() == Some(&"..")
        {
            comps.push(c);
        } else if !comps.is_empty() {
            comps.pop();
        }
    }
    comps.first() == Some(&"..")
}

fn call_tzfile<'py>(
    py: Python<'py>,
    target: &Obj<'py>,
    key: Option<&Obj<'py>>,
) -> PyResult<Obj<'py>> {
    let cls = stored(py, &TZFILE)?;
    match key {
        Some(k) => {
            let kw = PyDict::new(py);
            kw.set_item("key", k)?;
            cls.call((target,), Some(&kw))
        }
        None => cls.call1((target,)),
    }
}

fn is_os_or_value(py: Python<'_>, e: &PyErr) -> bool {
    e.is_instance_of::<PyOSError>(py) || e.is_instance_of::<PyValueError>(py)
}

fn nocache_impl<'py>(py: Python<'py>, name: Option<Obj<'py>>) -> PyResult<Obj<'py>> {
    let c = tz_classes(py)?;
    let mut name: Obj<'py> = name.unwrap_or_else(|| none(py));
    if !name.is_truthy()? {
        if let Some(t) = std::env::var_os("TZ") {
            name = PyString::new(py, &t.to_string_lossy()).into_any();
        }
    }
    let blank = name.is_none() || name.eq("")? || name.eq(":")?;
    let tzpath = super::tz_file::tzpath(py);
    if blank {
        for filepath in TZFILES {
            let mut filepath = filepath.to_string();
            if !filepath.starts_with('/') {
                let filename = filepath.clone();
                let mut found = false;
                for path in &tzpath {
                    filepath = join(path, &filename);
                    if is_file(&filepath) {
                        found = true;
                        break;
                    }
                }
                if !found {
                    continue;
                }
            }
            if is_file(&filepath) {
                match call_tzfile(py, &PyString::new(py, &filepath).into_any(), None) {
                    Ok(t) => return Ok(t),
                    Err(e) if is_os_or_value(py, &e) => {}
                    Err(e) => return Err(e),
                }
            }
        }
        return c.tzlocal.bind(py).call0();
    }
    match name.call_method1("startswith", (":",)) {
        Ok(r) => {
            if r.is_truthy()? {
                name = name.get_item(pyo3::types::PySlice::new(py, 1, isize::MAX, 1))?;
            }
        }
        Err(e) if e.is_instance_of::<PyTypeError>(py) => {
            if name.is_instance_of::<PyBytes>() {
                let new = PyTypeError::new_err("gettz argument should be str, not bytes");
                new.set_cause(py, Some(e));
                return Err(new);
            }
            return Err(e);
        }
        Err(e) => return Err(e),
    }
    if name.contains("\0")? {
        return Ok(none(py));
    }
    let nm = rs(&name).map_err(|_| {
        PyTypeError::new_err(format!(
            "expected str, bytes or os.PathLike object, not {}",
            name.get_type()
                .name()
                .map(|n| n.to_string())
                .unwrap_or_default()
        ))
    })?;
    if nm.starts_with('/') {
        if is_file(&nm) {
            return call_tzfile(py, &name, None);
        }
        return Ok(none(py));
    }
    if escapes_tzpath(&nm) {
        let cat = stored(py, &KEY_WARNING)?;
        let msg = format!(
            "gettz({}) refers to a file outside of TZPATH; support for keys like this is deprecated and will be removed in a future version. Use an absolute path instead.",
            name.repr()?
        );
        let cmsg = std::ffi::CString::new(msg.as_str())
            .map_err(|_| PyValueError::new_err("embedded null character"))?;
        // The original appends an "error" filter for this category before
        // warning, so a warning no filter claims becomes an exception.
        // The "default" action, which only happens when no filter matched,
        // records the warning in the caller's `__warningregistry__`;
        // "ignore" and "always" leave no record.
        PyErr::warn(py, &cat, &cmsg, 1)?;
        let globals = py.import("builtins")?.getattr("globals")?.call0()?;
        let recorded = match globals.get_item("__warningregistry__") {
            Ok(reg) => reg.try_iter()?.any(|k| {
                k.and_then(|k| k.get_item(0))
                    .and_then(|t| t.extract::<String>())
                    .is_ok_and(|t| t == msg)
            }),
            Err(_) => false,
        };
        if recorded {
            return Err(PyErr::from_value(cat.call1((msg,))?));
        }
    }
    for path in &tzpath {
        let mut filepath = join(path, &nm);
        if !is_file(&filepath) {
            filepath = filepath.replace(' ', "_");
            if !is_file(&filepath) {
                continue;
            }
        }
        match call_tzfile(py, &PyString::new(py, &filepath).into_any(), Some(&name)) {
            Ok(t) => return Ok(t),
            Err(e) if is_os_or_value(py, &e) => {}
            Err(e) => return Err(e),
        }
    }
    let mut candidates = vec![nm.clone()];
    if nm.contains(' ') {
        candidates.push(nm.replace(' ', "_"));
    }
    for cand in candidates {
        let cand = PyString::new(py, &cand).into_any();
        let f = match super::tzdata_impl::load_tzdata(py, &cand) {
            Ok(f) => f,
            Err(e) if e.is_instance_of::<PyValueError>(py) => continue,
            Err(e) => return Err(e),
        };
        match super::tzdata_impl::with_context(&f, |stream| call_tzfile(py, stream, Some(&name))) {
            Ok(t) => return Ok(t),
            Err(e) if e.is_instance_of::<PyValueError>(py) => {}
            Err(e) => return Err(e),
        }
    }
    if nm.chars().any(|ch| ch.is_ascii_digit()) {
        match stored(py, &TZSTR)?.call1((&name,)) {
            Ok(t) => return Ok(t),
            Err(e) if e.is_instance_of::<PyValueError>(py) => return Ok(none(py)),
            Err(e) => return Err(e),
        }
    }
    if nm == "GMT" || nm == "UTC" {
        return c.tzutc.bind(py).call0();
    }
    let (n0, n1) = dateutil_port_core::tz_core::LocalZone::host().tzname;
    if nm == n0 || nm == n1 {
        return c.tzlocal.bind(py).call0();
    }
    Ok(none(py))
}

fn gettz_init<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    slf.setattr("_GettzFunc__instances", PyDict::new(py))?;
    slf.setattr("_GettzFunc__strong_cache_size", STRONG_CACHE_SIZE)?;
    slf.setattr("_GettzFunc__strong_cache", PyDict::new(py))?;
    slf.setattr("_cache_lock", Bound::new(py, Lock {})?)?;
    Ok(none(py))
}

fn gettz_call<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    let name = opt(a, 1).cloned().unwrap_or_else(|| none(py));
    let weak = slf
        .getattr("_GettzFunc__instances")?
        .cast_into::<PyDict>()?;
    let strong = slf
        .getattr("_GettzFunc__strong_cache")?
        .cast_into::<PyDict>()?;
    let mut rv = weak_get(&weak, &name)?;
    if rv.is_none() {
        let kw = PyDict::new(py);
        kw.set_item("name", &name)?;
        let fresh = slf.call_method("nocache", (), Some(&kw))?;
        let is_local = fresh.is_instance(tz_classes(py)?.tzlocal.bind(py))?;
        if !(name.is_none() || is_local || fresh.is_none()) {
            weak.set_item(&name, PyWeakrefReference::new(&fresh)?)?;
            rv = Some(fresh);
        } else {
            return Ok(fresh);
        }
    }
    let rv = rv.unwrap_or_else(|| none(py));
    let size: usize = slf
        .getattr("_GettzFunc__strong_cache_size")?
        .extract()
        .unwrap_or(STRONG_CACHE_SIZE);
    lru_touch(&strong, &name, &rv, size)?;
    Ok(rv)
}

fn gettz_set_cache_size<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let (slf, size) = (v(a, 0)?, v(a, 1)?);
    slf.setattr("_GettzFunc__strong_cache_size", size)?;
    let strong = slf
        .getattr("_GettzFunc__strong_cache")?
        .cast_into::<PyDict>()?;
    while size.lt(strong.len())? {
        if let Some(first) = strong.keys().iter().next() {
            strong.del_item(first)?;
        } else {
            break;
        }
    }
    Ok(none(py))
}

fn gettz_cache_clear<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    slf.setattr("_GettzFunc__instances", PyDict::new(py))?;
    slf.getattr("_GettzFunc__strong_cache")?
        .call_method0("clear")?;
    Ok(none(py))
}

fn gettz_nocache<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    nocache_impl(py, opt(a, 0).cloned())
}

const GETTZ_DOC: &str = "\n        Retrieve a time zone object from a string representation\n\n        This function is intended to retrieve the :py:class:`tzinfo` subclass\n        that best represents the time zone that would be used if a POSIX\n        `TZ variable`_ were set to the same value.\n\n        If no argument or an empty string is passed to ``gettz``, local time\n        is returned:\n\n        .. code-block:: python3\n\n            >>> gettz()\n            tzfile('/etc/localtime')\n\n        This function is also the preferred way to map IANA tz database keys\n        to :class:`tzfile` objects. It searches for these keys in the\n        following order:\n\n        1. On the search path defined in :data:`TZPATH`.\n        2. In the `tzdata <https://pypi.org/project/tzdata/>`_ Python package.\n        3. Using the system-specific mechanisms (e.g. the Windows registry).\n\n        .. code-block:: python3\n\n            >>> gettz('Pacific/Kiritimati')\n            tzfile('/usr/share/zoneinfo/Pacific/Kiritimati')\n\n        On Windows, the standard is extended to include the Windows-specific\n        zone names provided by the operating system:\n\n        .. code-block:: python3\n\n            >>> gettz('Egypt Standard Time')\n            tzwin('Egypt Standard Time')\n\n        Passing a GNU ``TZ`` style string time zone specification returns a\n        :class:`tzstr` object:\n\n        .. code-block:: python3\n\n            >>> gettz('AEST-10AEDT-11,M10.1.0/2,M4.1.0/3')\n            tzstr('AEST-10AEDT-11,M10.1.0/2,M4.1.0/3')\n\n        :param name:\n            A time zone name (IANA, or, on Windows, Windows keys), location of\n            a ``tzfile(5)`` zoneinfo file or ``TZ`` variable style time zone\n            specifier. An empty string, no argument or ``None`` is interpreted\n            as local time.\n\n        :return:\n            Returns an instance of one of ``dateutil``'s :py:class:`tzinfo`\n            subclasses.\n\n        .. versionchanged:: 2.7.0\n\n            After version 2.7.0, any two calls to ``gettz`` using the same\n            input strings will return the same object:\n\n            .. code-block:: python3\n\n                >>> tz.gettz('America/Chicago') is tz.gettz('America/Chicago')\n                True\n\n            In addition to improving performance, this ensures that\n            `\"same zone\" semantics`_ are used for datetimes in the same zone.\n\n\n        .. _`TZ variable`:\n            https://www.gnu.org/software/libc/manual/html_node/TZ-Variable.html\n\n        .. _`\"same zone\" semantics`:\n            https://blog.ganssle.io/articles/2018/02/aware-datetime-arithmetic.html\n        ";

fn build_gettz<'py>(py: Python<'py>) -> PyResult<Obj<'py>> {
    let ns = Ns::new(py, TZ, GETTZ_DOC)?;
    ns.set("__qualname__", "__get_gettz.<locals>.GettzFunc")?;
    ns.method(
        "__init__",
        "__get_gettz.<locals>.GettzFunc.__init__",
        &["self"],
        1,
        gettz_init,
    )?;
    ns.method(
        "__call__",
        "__get_gettz.<locals>.GettzFunc.__call__",
        &["self", "name"],
        1,
        gettz_call,
    )?;
    ns.method(
        "set_cache_size",
        "__get_gettz.<locals>.GettzFunc.set_cache_size",
        &["self", "size"],
        2,
        gettz_set_cache_size,
    )?;
    ns.method(
        "cache_clear",
        "__get_gettz.<locals>.GettzFunc.cache_clear",
        &["self"],
        1,
        gettz_cache_clear,
    )?;
    let nocache = pyo3::types::PyCFunction::new_closure(
        py,
        Some(c"nocache"),
        None,
        |args: &Bound<'_, PyTuple>, kw: Option<&Bound<'_, PyDict>>| -> PyResult<Py<PyAny>> {
            let vals = super::tz_core::bind(
                "__get_gettz.<locals>.GettzFunc.nocache",
                &["name"],
                0,
                args,
                kw,
            )?;
            Ok(gettz_nocache(args.py(), &vals)?.unbind())
        },
    )?;
    nocache.setattr("__module__", TZ).ok();
    ns.set("nocache", builtin(py, "staticmethod")?.call1((nocache,))?)?;
    let cls = ns.build("GettzFunc", &[], None)?;
    cls.call0()
}

/// Add this task's names to both `dateutil.tz` and `dateutil.tz.tz` (same objects in each).
pub fn populate(tz: &Bound<'_, PyModule>, tz_tz: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = tz.py();
    py.get_type::<Lock>().setattr("__module__", "_thread")?;
    let _ = PyList::empty;
    let _ = TZFILES.len();
    let _ = TZSTR.set(py, build_tzstr(py)?.unbind());
    let _ = TZFILE.set(py, tz.getattr("tzfile")?.unbind());
    let _ = DEPRECATED_FORMAT.set(py, tz.getattr("DeprecatedTzFormatWarning")?.unbind());
    let _ = KEY_WARNING.set(py, tz.getattr("DeprecatedTzKeyWarning")?.unbind());
    let gettz = build_gettz(py)?;
    for m in [tz, tz_tz] {
        m.add("tzstr", stored(py, &TZSTR)?)?;
        m.add("gettz", &gettz)?;
    }
    let tzfiles = PyList::new(py, TZFILES)?;
    tz_tz.add("TZFILES", &tzfiles)?;
    tz.add("TZFILES", &tzfiles)?;
    tz_tz.add("_TzStrFactory", stored(py, &TZSTR)?.get_type())?;
    super::rrule::populate_tz(tz, tz_tz)?;
    tz.setattr(
        "__all__",
        PyList::new(
            py,
            [
                "tzutc",
                "tzoffset",
                "tzlocal",
                "tzfile",
                "tzrange",
                "tzstr",
                "tzical",
                "tzwin",
                "tzwinlocal",
                "gettz",
                "enfold",
                "datetime_ambiguous",
                "datetime_exists",
                "resolve_imaginary",
                "available_iana_timezones",
                "UTC",
                "TZPATH",
                "reset_tzpath",
                "DeprecatedTzFormatWarning",
                "DeprecatedTzKeyWarning",
            ],
        )?,
    )?;
    Ok(())
}
