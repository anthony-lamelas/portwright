//! Python bindings for `humanize.i18n`.
//!
//! The translation catalogs are parsed by the core crate; the Python-visible
//! `NullTranslations` / `GNUTranslations` classes behave like CPython's `gettext` ones.
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::Arc;

use humanize_port_core::i18n as core;
use pyo3::exceptions::{
    PyAttributeError, PyFileNotFoundError, PyLookupError, PyOSError, PyOverflowError, PyTypeError,
    PyValueError, PyZeroDivisionError,
};
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::{PyDict, PyString, PyTuple};

static TRANSLATIONS: PyOnceLock<Py<PyDict>> = PyOnceLock::new();
static CURRENT: PyOnceLock<Py<Local>> = PyOnceLock::new();
static THOUSANDS: PyOnceLock<Py<PyDict>> = PyOnceLock::new();
static DECIMAL: PyOnceLock<Py<PyDict>> = PyOnceLock::new();
static ROOT: PyOnceLock<Py<PyModule>> = PyOnceLock::new();
static SUB: PyOnceLock<Py<PyModule>> = PyOnceLock::new();

const LOCALES: [&str; 7] = ["de_DE", "fr_FR", "it_IT", "pt_BR", "hu_HU", "lv", "tr_TR"];

thread_local! {
    static LOCALE: RefCell<Option<Py<PyAny>>> = const { RefCell::new(None) };
}

static PICKLING_ERROR: PyOnceLock<Py<PyAny>> = PyOnceLock::new();

/// Stand-in for `pickle.PicklingError` (the `pickle` module may not be imported).
fn pickling_error(py: Python<'_>) -> PyResult<Bound<'_, PyAny>> {
    let cls = PICKLING_ERROR.get_or_try_init(py, || -> PyResult<Py<PyAny>> {
        let b = py.import("builtins")?;
        let ns = PyDict::new(py);
        ns.set_item("__module__", "_pickle")?;
        let c = b
            .getattr("type")?
            .call1(("PicklingError", (b.getattr("Exception")?,), ns))?;
        Ok(c.unbind())
    })?;
    Ok(cls.bind(py).clone())
}

/// Reconstructs a translations object: the pickle target (the classes themselves live
/// in `gettext`, which this crate does not import, so pickle cannot look them up).
#[pyfunction]
fn _unpickle_translations(py: Python<'_>) -> PyResult<Py<PyAny>> {
    Ok(Bound::new(py, NullTranslations::new(py, None))?
        .into_any()
        .unbind())
}

static REDUCER: PyOnceLock<Py<PyAny>> = PyOnceLock::new();

/// Per-thread storage standing in for `threading.local()`.
#[pyclass(name = "_local", module = "_thread")]
struct Local;

#[pymethods]
impl Local {
    #[getter]
    fn locale(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        LOCALE
            .with(|l| l.borrow().as_ref().map(|v| v.clone_ref(py)))
            .ok_or_else(|| {
                PyAttributeError::new_err("'_thread._local' object has no attribute 'locale'")
            })
    }

    #[setter]
    fn set_locale(&self, value: Py<PyAny>) {
        LOCALE.with(|l| *l.borrow_mut() = Some(value));
    }
}

fn set_current(value: Py<PyAny>) {
    LOCALE.with(|l| *l.borrow_mut() = Some(value));
}

/// `getattr(_CURRENT, "locale", None)`.
fn current_locale(py: Python<'_>) -> Bound<'_, PyAny> {
    LOCALE
        .with(|l| l.borrow().as_ref().map(|v| v.clone_ref(py)))
        .map_or_else(|| py.None().into_bound(py), |v| v.into_bound(py))
}

// ---------------------------------------------------------------------------
// Translation objects

struct Base {
    info: Py<PyDict>,
    charset: Option<String>,
    fallback: Option<Py<PyAny>>,
}

impl Base {
    fn new(py: Python<'_>) -> Self {
        Self {
            info: PyDict::new(py).unbind(),
            charset: None,
            fallback: None,
        }
    }

    fn live_fallback<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyAny>>> {
        match &self.fallback {
            Some(f) if f.bind(py).is_truthy()? => Ok(Some(f.bind(py).clone())),
            _ => Ok(None),
        }
    }
}

fn one_or_many<'py>(
    n: &Bound<'py, PyAny>,
    one: &Bound<'py, PyAny>,
    many: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyAny>> {
    Ok(if n.eq(1)? { one.clone() } else { many.clone() })
}

macro_rules! translations_impl {
    ($ty:ty { $($extra:tt)* }) => {
        #[pymethods]
        impl $ty {
        fn add_fallback(&mut self, py: Python<'_>, fallback: Py<PyAny>) -> PyResult<()> {
            match self.base.live_fallback(py)? {
                Some(f) => {
                    f.call_method1("add_fallback", (fallback,))?;
                }
                None => self.base.fallback = Some(fallback),
            }
            Ok(())
        }

        fn info(&self, py: Python<'_>) -> Py<PyDict> {
            self.base.info.clone_ref(py)
        }

        fn charset(&self) -> Option<String> {
            self.base.charset.clone()
        }

        #[getter(_info)]
        fn get_info(&self, py: Python<'_>) -> Py<PyDict> {
            self.base.info.clone_ref(py)
        }

        #[getter(_charset)]
        fn get_charset(&self) -> Option<String> {
            self.base.charset.clone()
        }

        #[getter(_fallback)]
        fn get_fallback(&self, py: Python<'_>) -> Option<Py<PyAny>> {
            self.base.fallback.as_ref().map(|f| f.clone_ref(py))
        }

        #[setter(_fallback)]
        fn set_fallback(&mut self, value: Option<Py<PyAny>>) {
            self.base.fallback = value;
        }

        $($extra)*
        }
    };
}

/// Translations that return messages unchanged (`gettext.NullTranslations`).
#[pyclass(name = "NullTranslations", module = "gettext", subclass)]
struct NullTranslations {
    base: Base,
}

translations_impl!(NullTranslations {
    fn __reduce__<'py>(slf: &Bound<'py, Self>) -> PyResult<(Bound<'py, PyAny>, Bound<'py, PyTuple>)> {
        let py = slf.py();
        let reducer = REDUCER
            .get(py)
            .ok_or_else(|| PyTypeError::new_err("cannot pickle translations"))?;
        Ok((reducer.bind(py).clone(), PyTuple::empty(py)))
    }

    fn __copy__(slf: Py<Self>) -> Py<Self> {
        slf
    }

    #[pyo3(signature = (memo=None))]
    fn __deepcopy__(slf: Py<Self>, memo: Option<Bound<'_, PyAny>>) -> Py<Self> {
        let _ = memo;
        slf
    }

    #[new]
    #[pyo3(signature = (fp=None))]
    fn new(py: Python<'_>, fp: Option<Bound<'_, PyAny>>) -> Self {
        let _ = fp;
        Self { base: Base::new(py) }
    }

    fn gettext<'py>(&self, py: Python<'py>, message: Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
        if let Some(f) = self.base.live_fallback(py)? {
            return f.call_method1("gettext", (message,));
        }
        Ok(message)
    }

    fn ngettext<'py>(
        &self,
        py: Python<'py>,
        msgid1: Bound<'py, PyAny>,
        msgid2: Bound<'py, PyAny>,
        n: Bound<'py, PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        if let Some(f) = self.base.live_fallback(py)? {
            return f.call_method1("ngettext", (msgid1, msgid2, n));
        }
        one_or_many(&n, &msgid1, &msgid2)
    }

    fn pgettext<'py>(
        &self,
        py: Python<'py>,
        context: Bound<'py, PyAny>,
        message: Bound<'py, PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        if let Some(f) = self.base.live_fallback(py)? {
            return f.call_method1("pgettext", (context, message));
        }
        Ok(message)
    }

    fn npgettext<'py>(
        &self,
        py: Python<'py>,
        context: Bound<'py, PyAny>,
        msgid1: Bound<'py, PyAny>,
        msgid2: Bound<'py, PyAny>,
        n: Bound<'py, PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        if let Some(f) = self.base.live_fallback(py)? {
            return f.call_method1("npgettext", (context, msgid1, msgid2, n));
        }
        one_or_many(&n, &msgid1, &msgid2)
    }
});

/// Translations read from a GNU `.mo` file (`gettext.GNUTranslations`).
#[pyclass(name = "GNUTranslations", module = "gettext", extends = NullTranslations)]
struct GnuTranslations {
    base: Base,
    catalog: Arc<core::Catalog>,
}

fn mo_error(py: Python<'_>, e: core::MoError, filename: &str) -> PyErr {
    use core::MoError as E;
    match e {
        E::Unpack(n) => {
            pyo3::exceptions::PyException::new_err(format!("unpack requires a buffer of {n} bytes"))
        }
        E::BadMagic => PyOSError::new_err((0, "Bad magic number", filename.to_string())),
        E::BadVersion(v) => {
            PyOSError::new_err((0, format!("Bad version number {v}"), filename.to_string()))
        }
        E::Corrupt => PyOSError::new_err((0, "File is corrupt", filename.to_string())),
        E::Decode {
            encoding,
            data,
            start,
            end,
            reason,
        } => {
            match pyo3::exceptions::PyUnicodeDecodeError::new(
                py,
                &std::ffi::CString::new(encoding).unwrap_or_default(),
                &data,
                start..end,
                &std::ffi::CString::new(reason).unwrap_or_default(),
            ) {
                Ok(x) => PyErr::from_value(x.into_any()),
                Err(e) => e,
            }
        }
        E::UnknownEncoding(n) => PyLookupError::new_err(format!("unknown encoding: {n}")),
        E::Index => pyo3::exceptions::PyIndexError::new_err("list index out of range"),
        E::Value(m) => PyValueError::new_err(m),
    }
}

fn eval_error(e: core::EvalError) -> PyErr {
    match e {
        core::EvalError::ZeroDivision(m) => PyZeroDivisionError::new_err(m),
        core::EvalError::Overflow => PyOverflowError::new_err("plural expression result too large"),
    }
}

impl GnuTranslations {
    fn init(self, py: Python<'_>) -> PyClassInitializer<Self> {
        PyClassInitializer::from(NullTranslations::new(py, None)).add_subclass(self)
    }

    fn from_bytes(py: Python<'_>, buf: &[u8], filename: &str) -> PyResult<Self> {
        let cat = core::Catalog::parse(buf).map_err(|e| mo_error(py, e, filename))?;
        let base = Base::new(py);
        for (k, v) in &cat.info {
            base.info.bind(py).set_item(k, v)?;
        }
        Ok(Self {
            base: Base {
                charset: cat.charset.clone(),
                ..base
            },
            catalog: Arc::new(cat),
        })
    }

    /// `self.plural(n)` for the argument as Python would receive it.
    fn plural(&self, py: Python<'_>, n: &Bound<'_, PyAny>) -> PyResult<i128> {
        let value = if let Ok(i) = n.extract::<i128>() {
            i
        } else if n.is_instance_of::<pyo3::types::PyInt>() {
            if n.gt(0)? {
                i128::MAX
            } else {
                i128::MIN
            }
        } else {
            let builtins = py.import("builtins")?;
            if builtins.getattr("round")?.call1((n,)).is_err() {
                let name = n.get_type().name()?;
                return Err(PyTypeError::new_err(format!(
                    "Plural value must be an integer, got {name}"
                )));
            }
            let name = n.get_type().name()?;
            PyErr::warn(
                py,
                &py.get_type::<pyo3::exceptions::PyDeprecationWarning>(),
                &std::ffi::CString::new(format!("Plural value must be an integer, got {name}"))
                    .unwrap_or_default(),
                2,
            )?;
            builtins.getattr("int")?.call1((n,))?.extract::<i128>()?
        };
        self.catalog.plural.eval(value).map_err(eval_error)
    }

    /// Singular lookup shared by `gettext` and `pgettext`.
    fn lookup(&self, py: Python<'_>, key: &Bound<'_, PyAny>) -> PyResult<Option<String>> {
        let Ok(s) = key.extract::<String>() else {
            key.hash()?;
            return Ok(None);
        };
        if let Some(v) = self.catalog.singular.get(&s) {
            return Ok(Some(v.clone()));
        }
        let idx = self.catalog.plural.eval(1).map_err(eval_error)?;
        let _ = py;
        Ok(self.catalog.plural_entries.get(&(s, idx)).cloned())
    }

    fn plural_lookup(
        &self,
        py: Python<'_>,
        key: &Bound<'_, PyAny>,
        n: &Bound<'_, PyAny>,
    ) -> PyResult<Option<String>> {
        let idx = self.plural(py, n)?;
        let Ok(s) = key.extract::<String>() else {
            key.hash()?;
            return Ok(None);
        };
        Ok(self.catalog.plural_entries.get(&(s, idx)).cloned())
    }
}

translations_impl!(GnuTranslations {
    fn __reduce__(slf: &Bound<'_, Self>) -> PyResult<()> {
        let py = slf.py();
        let err = pickling_error(py)?;
        Err(PyErr::from_value(err.call1((
            "Can't pickle local object 'GNUTranslations._parse.<locals>.<lambda>'",
        ))?))
    }

    fn __copy__(slf: Py<Self>) -> Py<Self> {
        slf
    }

    #[pyo3(signature = (memo=None))]
    fn __deepcopy__(slf: Py<Self>, memo: Option<Bound<'_, PyAny>>) -> Py<Self> {
        let _ = memo;
        slf
    }

    #[new]
    #[pyo3(signature = (fp=None))]
    fn new(py: Python<'_>, fp: Option<Bound<'_, PyAny>>) -> PyResult<PyClassInitializer<Self>> {
        let Some(fp) = fp else {
            return Ok(Self {
                base: Base::new(py),
                catalog: Arc::new(core::Catalog::parse(&[]).or_else(|_| empty_catalog())?),
            }
            .init(py));
        };
        let name = fp
            .getattr("name")
            .ok()
            .map(|n| n.str().map(|s| s.to_string()))
            .transpose()?
            .unwrap_or_default();
        let buf: Vec<u8> = fp.call_method0("read")?.extract()?;
        Ok(Self::from_bytes(py, &buf, &name)?.init(py))
    }

    #[getter(_catalog)]
    fn get_catalog<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let d = PyDict::new(py);
        for (k, v) in &self.catalog.singular {
            d.set_item(k, v)?;
        }
        for ((k, i), v) in &self.catalog.plural_entries {
            d.set_item((k, *i), v)?;
        }
        Ok(d)
    }

    #[pyo3(name = "plural")]
    fn plural_py(&self, py: Python<'_>, n: Bound<'_, PyAny>) -> PyResult<i128> {
        self.plural(py, &n)
    }

    fn gettext<'py>(&self, py: Python<'py>, message: Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
        if let Some(t) = self.lookup(py, &message)? {
            return Ok(PyString::new(py, &t).into_any());
        }
        if let Some(f) = self.base.live_fallback(py)? {
            return f.call_method1("gettext", (message,));
        }
        Ok(message)
    }

    fn ngettext<'py>(
        &self,
        py: Python<'py>,
        msgid1: Bound<'py, PyAny>,
        msgid2: Bound<'py, PyAny>,
        n: Bound<'py, PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        if let Some(t) = self.plural_lookup(py, &msgid1, &n)? {
            return Ok(PyString::new(py, &t).into_any());
        }
        if let Some(f) = self.base.live_fallback(py)? {
            return f.call_method1("ngettext", (msgid1, msgid2, n));
        }
        one_or_many(&n, &msgid1, &msgid2)
    }

    fn pgettext<'py>(
        &self,
        py: Python<'py>,
        context: Bound<'py, PyAny>,
        message: Bound<'py, PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let key = PyString::new(py, &format!("{}\u{4}{}", context.str()?, message.str()?));
        if let Some(t) = self.lookup(py, key.as_any())? {
            return Ok(PyString::new(py, &t).into_any());
        }
        if let Some(f) = self.base.live_fallback(py)? {
            return f.call_method1("pgettext", (context, message));
        }
        Ok(message)
    }

    fn npgettext<'py>(
        &self,
        py: Python<'py>,
        context: Bound<'py, PyAny>,
        msgid1: Bound<'py, PyAny>,
        msgid2: Bound<'py, PyAny>,
        n: Bound<'py, PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let key = PyString::new(py, &format!("{}\u{4}{}", context.str()?, msgid1.str()?));
        if let Some(t) = self.plural_lookup(py, key.as_any(), &n)? {
            return Ok(PyString::new(py, &t).into_any());
        }
        if let Some(f) = self.base.live_fallback(py)? {
            return f.call_method1("npgettext", (context, msgid1, msgid2, n));
        }
        one_or_many(&n, &msgid1, &msgid2)
    }
});

fn empty_catalog() -> PyResult<core::Catalog> {
    // A catalog with no entries and no header: a minimal valid little-endian .mo file.
    let mut b = Vec::new();
    b.extend_from_slice(&0x9504_12de_u32.to_le_bytes());
    for v in [0u32, 0, 28, 28] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    core::Catalog::parse(&b).map_err(|_| PyValueError::new_err("internal error"))
}

// ---------------------------------------------------------------------------
// Module state

fn translations(py: Python<'_>) -> PyResult<&Bound<'_, PyDict>> {
    Ok(TRANSLATIONS
        .get_or_try_init(py, || -> PyResult<Py<PyDict>> {
            let d = PyDict::new(py);
            d.set_item(py.None(), Bound::new(py, NullTranslations::new(py, None))?)?;
            Ok(d.unbind())
        })?
        .bind(py))
}

fn current(py: Python<'_>) -> PyResult<&Bound<'_, Local>> {
    Ok(CURRENT
        .get_or_try_init(py, || -> PyResult<Py<Local>> {
            Ok(Bound::new(py, Local)?.unbind())
        })?
        .bind(py))
}

fn table<'a>(
    py: Python<'a>,
    cell: &'static PyOnceLock<Py<PyDict>>,
    thousands: bool,
) -> PyResult<&'a Bound<'a, PyDict>> {
    Ok(cell
        .get_or_try_init(py, || -> PyResult<Py<PyDict>> {
            let d = PyDict::new(py);
            for k in LOCALES {
                let v = if thousands {
                    core::thousands_separator(Some(k))
                } else {
                    core::decimal_separator(Some(k))
                };
                d.set_item(k, v)?;
            }
            Ok(d.unbind())
        })?
        .bind(py))
}

/// The package directory's `locale` folder, derived from where the compiled module lives.
fn default_locale_path(py: Python<'_>) -> PyResult<Option<PathBuf>> {
    let Some(root) = ROOT.get(py) else {
        return Ok(None);
    };
    // `package = __spec__ and __spec__.parent`
    let Some(sub) = SUB.get(py) else {
        return Ok(None);
    };
    let Ok(spec) = sub.bind(py).getattr("__spec__") else {
        return Ok(None);
    };
    if !spec.is_truthy()? || !spec.getattr("parent")?.is_truthy()? {
        return Ok(None);
    }
    let Ok(file) = root.bind(py).getattr("__file__") else {
        return Ok(None);
    };
    let file: PathBuf = file.extract()?;
    Ok(file.parent().map(|p| p.join("locale")))
}

#[pyfunction]
#[pyo3(name = "_get_default_locale_path")]
fn py_get_default_locale_path(py: Python<'_>) -> PyResult<Option<String>> {
    Ok(default_locale_path(py)?.map(|p| p.to_string_lossy().into_owned()))
}

/// Return the translation object for the calling thread's locale.
#[pyfunction]
fn get_translation(py: Python<'_>) -> PyResult<Bound<'_, PyAny>> {
    translation(py)
}

pub(crate) fn translation(py: Python<'_>) -> PyResult<Bound<'_, PyAny>> {
    let t = translations(py)?;
    let key = current_locale(py);
    match t.get_item(&key)? {
        Some(v) => Ok(v),
        None => t.as_any().get_item(py.None()),
    }
}

/// `os.fspath(p)`, rejecting bytes the way `os.path.join(p, "str")` does.
fn fspath<'py>(p: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    let mix = || PyTypeError::new_err("Can't mix strings and bytes in path components");
    if p.is_instance_of::<PyString>() {
        return Ok(p.clone());
    }
    if p.is_instance_of::<pyo3::types::PyBytes>() {
        return Err(mix());
    }
    let ty = p.get_type();
    let Ok(method) = ty.getattr("__fspath__") else {
        return Err(PyTypeError::new_err(format!(
            "expected str, bytes or os.PathLike object, not {}",
            ty.name()?
        )));
    };
    let r = method.call1((p,))?;
    if r.is_instance_of::<PyString>() {
        Ok(r)
    } else if r.is_instance_of::<pyo3::types::PyBytes>() {
        Err(mix())
    } else {
        Err(PyTypeError::new_err(format!(
            "expected {}.__fspath__() to return str or bytes, not {}",
            ty.name()?,
            r.get_type().name()?
        )))
    }
}

/// `gettext.translation("humanize", path, [locale])`. Without `path` the catalogs shipped
/// inside the compiled module (the original's `humanize/locale`) are searched.
fn load_translation<'py>(
    py: Python<'py>,
    path: Option<&std::path::Path>,
    locale: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyAny>> {
    let lang: String = match locale.extract() {
        Ok(l) => l,
        Err(_) => locale.str()?.to_string_lossy().into_owned(),
    };
    let mut found: Vec<(String, Vec<u8>)> = Vec::new();
    for dir in core::candidate_dirs(&[&lang]) {
        match path {
            Some(path) => {
                let mofile = path.join(&dir).join("LC_MESSAGES").join("humanize.mo");
                if mofile.exists() {
                    found.push((
                        mofile.to_string_lossy().into_owned(),
                        std::fs::read(&mofile)?,
                    ));
                }
            }
            None => {
                if let Some((_, data)) = crate::catalogs::CATALOGS
                    .iter()
                    .find(|(n, _)| *n == dir.as_str())
                {
                    found.push((format!("{dir}/LC_MESSAGES/humanize.mo"), data.to_vec()));
                }
            }
        }
    }
    if found.is_empty() {
        return Err(PyFileNotFoundError::new_err((
            2,
            "No translation file found for domain",
            "humanize",
        )));
    }
    let mut result: Option<Bound<'py, PyAny>> = None;
    for (name, buf) in found {
        let t = GnuTranslations::from_bytes(py, &buf, &name)?;
        let t = Bound::new(py, t.init(py))?.into_any();
        match &result {
            None => result = Some(t),
            Some(r) => {
                r.call_method1("add_fallback", (t,))?;
            }
        }
    }
    result.ok_or_else(|| PyValueError::new_err("no translation"))
}

/// Activate internationalisation for the calling thread.
#[pyfunction]
#[pyo3(signature = (locale, path=None))]
fn activate<'py>(
    py: Python<'py>,
    locale: &Bound<'py, PyAny>,
    path: Option<Bound<'py, PyAny>>,
) -> PyResult<Bound<'py, PyAny>> {
    let t = translations(py)?;
    let is_en = locale.is_none() || locale.call_method1("startswith", ("en",))?.is_truthy()?;
    if is_en {
        set_current(py.None());
        return t.as_any().get_item(py.None());
    }
    let explicit = path.filter(|p| !p.is_none());
    let default = match explicit {
        Some(_) => None,
        None => default_locale_path(py)?,
    };
    if explicit.is_none() && default.is_none() {
        return Err(PyFileNotFoundError::new_err(
            "Humanize cannot determinate the default location of the 'locale' folder. You need to pass the path explicitly.",
        ));
    }
    if !t.as_any().contains(locale)? {
        let source = match &explicit {
            Some(p) => match fspath(p).and_then(|p| p.extract::<PathBuf>()) {
                Ok(p) => Some(p),
                // os.path.exists() is False for a path that can't be encoded.
                Err(e) if e.is_instance_of::<pyo3::exceptions::PyUnicodeEncodeError>(py) => {
                    return Err(PyFileNotFoundError::new_err((
                        2,
                        "No translation file found for domain",
                        "humanize",
                    )));
                }
                Err(e) => return Err(e),
            },
            None => None,
        };
        let tr = load_translation(py, source.as_deref(), locale)?;
        t.set_item(locale, tr)?;
    }
    set_current(locale.clone().unbind());
    t.as_any().get_item(locale)
}

/// Deactivate internationalisation for the calling thread.
#[pyfunction]
fn deactivate(py: Python<'_>) {
    set_current(py.None());
}

#[pyfunction]
fn _gettext<'py>(py: Python<'py>, message: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    translation(py)?.call_method1("gettext", (message,))
}

#[pyfunction]
fn _pgettext<'py>(
    py: Python<'py>,
    msgctxt: &Bound<'py, PyAny>,
    message: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyAny>> {
    translation(py)?.call_method1("pgettext", (msgctxt, message))
}

#[pyfunction]
fn _ngettext<'py>(
    py: Python<'py>,
    message: &Bound<'py, PyAny>,
    plural: &Bound<'py, PyAny>,
    num: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyAny>> {
    translation(py)?.call_method1("ngettext", (message, plural, num))
}

#[pyfunction]
fn _gettext_noop(message: Py<PyAny>) -> Py<PyAny> {
    message
}

#[pyfunction]
fn _ngettext_noop<'py>(
    py: Python<'py>,
    singular: Py<PyAny>,
    plural: Py<PyAny>,
) -> PyResult<Bound<'py, PyTuple>> {
    PyTuple::new(py, [singular, plural])
}

#[pyfunction]
fn _pgettext_noop<'py>(
    py: Python<'py>,
    msgctxt: Py<PyAny>,
    message: Py<PyAny>,
) -> PyResult<Bound<'py, PyTuple>> {
    PyTuple::new(py, [msgctxt, message])
}

fn separator<'py>(
    py: Python<'py>,
    cell: &'static PyOnceLock<Py<PyDict>>,
    thousands: bool,
    default: &str,
) -> PyResult<Bound<'py, PyAny>> {
    let t = table(py, cell, thousands)?;
    let key = current_locale(py);
    match t.get_item(&key)? {
        Some(v) => Ok(v),
        None => Ok(PyString::new(py, default).into_any()),
    }
}

/// Return the thousands separator for a locale, default to comma.
#[pyfunction]
fn thousands_separator(py: Python<'_>) -> PyResult<Bound<'_, PyAny>> {
    separator(py, &THOUSANDS, true, ",")
}

/// Return the decimal separator for a locale, default to dot.
#[pyfunction]
fn decimal_separator(py: Python<'_>) -> PyResult<Bound<'_, PyAny>> {
    separator(py, &DECIMAL, false, ".")
}

/// Thousands separator (for other tasks).
#[allow(dead_code, reason = "shared helper for other tasks")]
pub(crate) fn thousands_sep(py: Python<'_>) -> PyResult<Bound<'_, PyAny>> {
    separator(py, &THOUSANDS, true, ",")
}

/// Decimal separator (for other tasks).
#[allow(dead_code, reason = "shared helper for other tasks")]
pub(crate) fn decimal_sep(py: Python<'_>) -> PyResult<Bound<'_, PyAny>> {
    separator(py, &DECIMAL, false, ".")
}

/// Write the shipped catalogs once to a per-version temp folder laid out like the original
/// package (`humanize/i18n.py`, `humanize/locale/<name>/LC_MESSAGES/humanize.mo`), so the
/// i18n module has a real `__file__` whose sibling `locale` folder exists.
fn materialize_package_dir() -> Option<PathBuf> {
    let base = std::env::temp_dir().join(format!("humanize-port-{}", env!("CARGO_PKG_VERSION")));
    let pkg = base.join("humanize");
    let marker = pkg.join("i18n.py");
    if !marker.is_file() {
        let staging = base.join(format!("staging-{}", std::process::id()));
        for (name, data) in crate::catalogs::CATALOGS {
            let dir = staging
                .join("humanize")
                .join("locale")
                .join(name)
                .join("LC_MESSAGES");
            std::fs::create_dir_all(&dir).ok()?;
            std::fs::write(dir.join("humanize.mo"), data).ok()?;
        }
        std::fs::write(staging.join("humanize").join("i18n.py"), b"").ok()?;
        // Another process may have won the race; either result is complete.
        let _ = std::fs::remove_dir_all(&pkg);
        if std::fs::rename(staging.join("humanize"), &pkg).is_err() && !marker.is_file() {
            return None;
        }
        let _ = std::fs::remove_dir_all(&staging);
    }
    Some(marker)
}

pub fn init(root: &Bound<'_, PyModule>, sub: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = root.py();
    if let Some(file) = materialize_package_dir() {
        sub.setattr("__file__", file.to_string_lossy().as_ref())?;
    }
    let _ = ROOT.set(py, root.clone().unbind());
    let _ = SUB.set(py, sub.clone().unbind());
    let spec_type = py.get_type::<pyo3::types::PyType>();
    let attrs = PyDict::new(py);
    attrs.set_item("name", "humanize.i18n")?;
    attrs.set_item("parent", "humanize")?;
    let spec = spec_type.call1(("ModuleSpec", PyTuple::empty(py), attrs))?;
    sub.setattr("__spec__", spec.call0()?)?;
    let public = [
        wrap_pyfunction!(activate, sub)?,
        wrap_pyfunction!(deactivate, sub)?,
        wrap_pyfunction!(decimal_separator, sub)?,
        wrap_pyfunction!(thousands_separator, sub)?,
    ];
    let private = [
        wrap_pyfunction!(get_translation, sub)?,
        wrap_pyfunction!(py_get_default_locale_path, sub)?,
        wrap_pyfunction!(_gettext, sub)?,
        wrap_pyfunction!(_pgettext, sub)?,
        wrap_pyfunction!(_ngettext, sub)?,
        wrap_pyfunction!(_gettext_noop, sub)?,
        wrap_pyfunction!(_ngettext_noop, sub)?,
        wrap_pyfunction!(_pgettext_noop, sub)?,
    ];
    for f in public.iter().chain(private.iter()) {
        f.setattr("__module__", "humanize.i18n")?;
        sub.add(f.getattr("__name__")?.extract::<String>()?, f)?;
    }
    for f in &public {
        root.add(f.getattr("__name__")?.extract::<String>()?, f)?;
    }
    sub.add("_TRANSLATIONS", translations(py)?)?;
    let reducer = wrap_pyfunction!(_unpickle_translations, sub)?;
    reducer.setattr("__module__", "humanize.i18n")?;
    sub.add("_unpickle_translations", &reducer)?;
    let _ = REDUCER.set(py, reducer.into_any().unbind());
    sub.add("_CURRENT", current(py)?)?;
    sub.add("_THOUSANDS_SEPARATOR", table(py, &THOUSANDS, true)?)?;
    sub.add("_DECIMAL_SEPARATOR", table(py, &DECIMAL, false)?)?;
    sub.add("TYPE_CHECKING", false)?;
    sub.add(
        "__all__",
        vec![
            "activate",
            "deactivate",
            "decimal_separator",
            "thousands_separator",
        ],
    )?;
    Ok(())
}
