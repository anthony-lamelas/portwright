//! Python layer of plan task `util`: `pygments.util` and the shared error mapping.

use std::sync::{Arc, OnceLock};

use num_bigint::BigInt;
use pc_re_port_core::matching::Mode;
use pc_re_port_core::Pattern;
use pygments_port_core::text::{cps, PyStr};
use pygments_port_core::util as cu;
use pygments_port_core::Error;
use pyo3::exceptions::{
    PyAssertionError, PyAttributeError, PyException, PyKeyError, PyLookupError,
    PyNotImplementedError, PyOSError, PyRecursionError, PyRuntimeError, PyTypeError, PyValueError,
};
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyCFunction, PyDict, PyInt, PyList, PyString, PyTuple, PyType};
use pyo3::{create_exception, intern};

use super::core_misc::{pystr_from_slice, pystr_to_vec};
use crate::Mods;

create_exception!(
    pygments.util,
    ClassNotFound,
    PyValueError,
    "Raised if one of the lookup functions didn't find a matching class."
);
create_exception!(
    pygments.util,
    OptionError,
    PyException,
    "\n    This exception will be raised by all option processing functions if\n    the type or value of the argument is not correct.\n    "
);

static FILTERS: OnceLock<Py<PyAny>> = OnceLock::new();

/// Maps a core error to its Python exception.
pub fn to_pyerr(e: Error) -> PyErr {
    match e {
        Error::ClassNotFound(m) => ClassNotFound::new_err(m),
        Error::OptionError(m) => OptionError::new_err(m),
        Error::ErrorToken(m) => Python::attach(|py| {
            let cls = FILTERS
                .get()
                .ok_or_else(|| PyRuntimeError::new_err("ErrorToken is not registered"))
                .and_then(|m| m.bind(py).getattr("ErrorToken"))
                .and_then(|c| c.cast_into::<PyType>().map_err(PyErr::from));
            match cls {
                Ok(c) => PyErr::from_type(c, m),
                Err(e) => e,
            }
        }),
        Error::Value(m) => PyValueError::new_err(m),
        Error::Type(m) => PyTypeError::new_err(m),
        Error::Key(m) => PyKeyError::new_err(m),
        Error::Attribute(m) => PyAttributeError::new_err(m),
        Error::Assertion(m) => PyAssertionError::new_err(m),
        Error::Runtime(m) => PyRuntimeError::new_err(m),
        Error::NotImplemented(m) => PyNotImplementedError::new_err(m),
        Error::Lookup(m) => PyLookupError::new_err(m),
        Error::Os { errno, message } => PyOSError::new_err((errno, message)),
        Error::Recursion(m) => PyRecursionError::new_err(m),
        Error::Foreign(b) => match b.downcast::<PyErr>() {
            Ok(p) => *p,
            Err(other) => PyRuntimeError::new_err(other.to_string()),
        },
        other => PyRuntimeError::new_err(other.to_string()),
    }
}

fn builtin<'py>(py: Python<'py>, name: &str) -> PyResult<Bound<'py, PyAny>> {
    py.import("builtins")?.getattr(name)
}

fn core(e: Error) -> PyErr {
    to_pyerr(e)
}

// ------------------------------------------------------------------ regex glue

static RE_ERROR: OnceLock<Py<PyAny>> = OnceLock::new();

fn re_error_class(py: Python<'_>) -> PyResult<Bound<'_, PyAny>> {
    if let Some(c) = RE_ERROR.get() {
        return Ok(c.bind(py).clone());
    }
    let dict = PyDict::new(py);
    dict.set_item("__module__", "re")?;
    let cls = builtin(py, "type")?.call1(("error", (py.get_type::<PyException>(),), dict))?;
    Ok(RE_ERROR.get_or_init(|| cls.unbind()).bind(py).clone())
}

pub(super) fn compile_err(py: Python<'_>, e: pc_re_port_core::Error) -> PyErr {
    use pc_re_port_core::Error as E;
    match e {
        E::Re(r) => (|| -> PyResult<PyErr> {
            let cls = re_error_class(py)?;
            let msg = pystr_from_slice(py, &r.message())?;
            let inst = cls.call1((&msg,))?;
            inst.setattr("msg", pystr_from_slice(py, &r.msg)?)?;
            match &r.pattern {
                Some(p) => inst.setattr("pattern", pystr_from_slice(py, p)?)?,
                None => inst.setattr("pattern", py.None())?,
            }
            inst.setattr("pos", r.pos)?;
            inst.setattr("lineno", r.lineno())?;
            inst.setattr("colno", r.colno())?;
            Ok(PyErr::from_value(inst))
        })()
        .unwrap_or_else(|e| e),
        E::Type(m) => PyTypeError::new_err(m),
        E::Value(m) => PyValueError::new_err(m),
        E::Overflow(m) => pyo3::exceptions::PyOverflowError::new_err(m),
        E::Index(m) => pyo3::exceptions::PyIndexError::new_err(m),
        E::Attribute(m) => PyAttributeError::new_err(m),
        E::Recursion(m) => PyRecursionError::new_err(m),
        E::Memory(m) => pyo3::exceptions::PyMemoryError::new_err(m),
        other => PyRuntimeError::new_err(other.to_string()),
    }
}

fn compile(py: Python<'_>, source: &[u32], flags: i64) -> PyResult<Arc<Pattern>> {
    let res = Pattern::compile(source, &BigInt::from(flags));
    for w in pc_re_port_core::warnings::take() {
        PyErr::warn(
            py,
            &py.get_type::<pyo3::exceptions::PyFutureWarning>(),
            &std::ffi::CString::new(w).map_err(|e| PyValueError::new_err(e.to_string()))?,
            1,
        )?;
    }
    res.map(Arc::new).map_err(|e| compile_err(py, e))
}

/// The error `re` raises for a subject that isn't a str.
fn subject_error(subject: &Bound<'_, PyAny>) -> PyErr {
    use pyo3::types::{PyByteArray, PyBytes};
    if subject.is_instance_of::<PyBytes>() || subject.is_instance_of::<PyByteArray>() {
        PyTypeError::new_err("cannot use a string pattern on a bytes-like object")
    } else {
        let name = subject
            .get_type()
            .name()
            .map(|n| n.to_string())
            .unwrap_or_default();
        PyTypeError::new_err(format!(
            "expected string or bytes-like object, got '{name}'"
        ))
    }
}

fn str_arg(obj: &Bound<'_, PyAny>) -> PyResult<PyStr> {
    if obj.is_instance_of::<PyString>() {
        pystr_to_vec(obj)
    } else {
        Err(subject_error(obj))
    }
}

fn py_bool(py: Python<'_>, b: bool) -> Bound<'_, PyAny> {
    PyBool::new(py, b).to_owned().into_any()
}

// ------------------------------------------------------------------ functions

#[doc = r####"Check if the given regular expression matches the last part of the
    shebang if one exists.

        >>> from pygments.util import shebang_matches
        >>> shebang_matches('#!/usr/bin/env python', r'python(2\.\d)?')
        True
        >>> shebang_matches('#!/usr/bin/python2.4', r'python(2\.\d)?')
        True
        >>> shebang_matches('#!/usr/bin/python-ruby', r'python(2\.\d)?')
        False
        >>> shebang_matches('#!/usr/bin/python/ruby', r'python(2\.\d)?')
        False
        >>> shebang_matches('#!/usr/bin/startsomethingwith python',
        ...                 r'python(2\.\d)?')
        True

    It also checks for common windows executable file extensions::

        >>> shebang_matches('#!C:\\Python2.4\\Python.exe', r'python(2\.\d)?')
        True

    Parameters (``'-f'`` or ``'--foo'`` are ignored so ``'perl'`` does
    the same as ``'perl -e'``)

    Note that this method automatically searches the whole string (eg:
    the regular expression is wrapped in ``'^$'``)
    "####]
#[pyfunction]
fn shebang_matches(
    py: Python<'_>,
    text: &Bound<'_, PyAny>,
    regex: &Bound<'_, PyAny>,
) -> PyResult<bool> {
    if !text.is_instance_of::<PyString>() {
        // Python's own `text.find('\n')` gives the right error.
        text.call_method1("find", ("\n",))?;
        return Err(subject_error(text));
    }
    let Some(found) = cu::shebang_found(&pystr_to_vec(text)?) else {
        return Ok(false);
    };
    let regex_s = pystr_to_vec(regex.str()?.as_any())?;
    let pat = compile(py, &cu::shebang_regex_source(&regex_s), 2)?;
    let found: Arc<[u32]> = Arc::from(found);
    let n = found.len();
    Ok(
        pc_re_port_core::Match::run(&pat, &found, 0, n, Mode::Search)
            .map_err(|e| compile_err(py, e))?
            .is_some(),
    )
}

#[doc = r####"Check if the doctype matches a regular expression (if present).

    Note that this method only checks the first part of a DOCTYPE.
    eg: 'html PUBLIC "-//W3C//DTD XHTML 1.0 Strict//EN"'
    "####]
#[pyfunction]
fn doctype_matches(
    py: Python<'_>,
    text: &Bound<'_, PyAny>,
    regex: &Bound<'_, PyAny>,
) -> PyResult<bool> {
    let t = str_arg(text)?;
    let Some(doctype) = cu::doctype_lookup(&t).map_err(core)? else {
        return Ok(false);
    };
    if !regex.is_instance_of::<PyString>() {
        return Err(PyTypeError::new_err(
            "first argument must be string or compiled pattern",
        ));
    }
    let pat = compile(py, &pystr_to_vec(regex)?, 2)?;
    let doctype: Arc<[u32]> = Arc::from(cu::strip(&doctype));
    let n = doctype.len();
    Ok(
        pc_re_port_core::Match::run(&pat, &doctype, 0, n, Mode::Match)
            .map_err(|e| compile_err(py, e))?
            .is_some(),
    )
}

#[doc = r####"Check if the file looks like it has a html doctype."####]
#[pyfunction]
fn html_doctype_matches(py: Python<'_>, text: &Bound<'_, PyAny>) -> PyResult<bool> {
    doctype_matches(py, text, PyString::new(py, "html").as_any())
}

#[doc = r####"Check if a doctype exists or if we have some tags."####]
#[pyfunction]
fn looks_like_xml(text: &Bound<'_, PyAny>) -> PyResult<bool> {
    let t = str_arg(text)?;
    cu::looks_like_xml(&t).map_err(core)
}

/// An optional argument where an explicit `None` is a real value.
struct Arg<'py>(Option<Bound<'py, PyAny>>);

impl<'a, 'py> FromPyObject<'a, 'py> for Arg<'py> {
    type Error = PyErr;

    fn extract(obj: Borrowed<'a, 'py, PyAny>) -> Result<Self, Self::Error> {
        Ok(Self(Some(obj.to_owned())))
    }
}

#[doc = r####"Given a unicode character code with length greater than 16 bits,
    return the two 16 bit surrogate pair.
    "####]
#[pyfunction]
fn surrogatepair<'py>(py: Python<'py>, c: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyTuple>> {
    let hi = 0xd7c0_i64
        .into_pyobject(py)?
        .into_any()
        .add(c.rshift(10)?)?;
    let lo = 0xdc00_i64
        .into_pyobject(py)?
        .into_any()
        .add(c.bitand(0x3ff)?)?;
    PyTuple::new(py, [hi, lo])
}

#[doc = r####"Formats a sequence of strings for output."####]
#[pyfunction]
#[pyo3(signature = (var_name, seq, raw=Arg(None), indent_level=Arg(None)))]
fn format_lines<'py>(
    py: Python<'py>,
    var_name: &Bound<'py, PyAny>,
    seq: &Bound<'py, PyAny>,
    raw: Arg<'py>,
    indent_level: Arg<'py>,
) -> PyResult<Bound<'py, PyAny>> {
    let zero = 0_i64.into_pyobject(py)?.into_any();
    let level = indent_level.0.as_ref().unwrap_or(&zero);
    let space = PyString::new(py, " ").into_any();
    let base = space.mul(level)?.mul(4)?;
    let inner = space.mul(level.add(1)?)?.mul(4)?;
    let is_raw = match &raw.0 {
        Some(r) => r.is_truthy()?,
        None => false,
    };
    let mut lines: Vec<Bound<'py, PyAny>> = Vec::new();
    lines.push(base.add(var_name)?.add(" = (")?);
    if is_raw {
        for i in seq.try_iter()? {
            lines.push(inner.add(i?)?.add(",")?);
        }
    } else {
        for i in seq.try_iter()? {
            let i = i?;
            let quote = PyString::new(py, "\"");
            let item = if i.is_instance_of::<PyString>() {
                let q = cu::quoted_item(&pystr_to_vec(&i)?);
                pystr_from_slice(py, &q)?.into_any()
            } else {
                let r = i.add(&quote)?.repr()?;
                let r = pystr_to_vec(r.as_any())?;
                let n = r.len();
                let mut out: PyStr = Vec::new();
                if n >= 2 {
                    out.extend_from_slice(&r[..n - 2]);
                    out.push(r[n - 1]);
                }
                pystr_from_slice(py, &out)?.into_any()
            };
            lines.push(inner.add(item)?.add(",")?);
        }
    }
    lines.push(base.add(")")?);
    PyString::new(py, "\n").call_method1("join", (lines,))
}

#[doc = r####"
    Returns a list with duplicates removed from the iterable `it`.

    Order is preserved.
    "####]
#[pyfunction]
#[pyo3(signature = (it, already_seen=Arg(None)))]
fn duplicates_removed<'py>(
    py: Python<'py>,
    it: &Bound<'py, PyAny>,
    already_seen: Arg<'py>,
) -> PyResult<Bound<'py, PyList>> {
    let empty = PyTuple::empty(py).into_any();
    let already = already_seen.0.as_ref().unwrap_or(&empty);
    let lst = PyList::empty(py);
    let seen = pyo3::types::PySet::empty(py)?;
    for i in it.try_iter()? {
        let i = i?;
        if seen.contains(&i)? || already.contains(&i)? {
            continue;
        }
        lst.append(&i)?;
        seen.add(&i)?;
    }
    Ok(lst)
}

#[doc = r####"Return a safe version of the passed `string`,
    and an empty string if `None`.

    `NoneType` is not supported by `html.escape`, as `html.escape`
    uses the built-in `replace` function on `string`, so we need to
    check for it first.

    Optional flag quote is true by default, which also escapes
    double and single quotes.
    See https://docs.python.org/3/library/html.html#html.escape for more details.
    "####]
#[pyfunction]
#[pyo3(signature = (string, quote=Arg(None)))]
fn html_escape<'py>(
    py: Python<'py>,
    string: &Bound<'py, PyAny>,
    quote: Arg<'py>,
) -> PyResult<Bound<'py, PyAny>> {
    if string.is_none() {
        return Ok(PyString::new(py, "").into_any());
    }
    let s = string.str()?;
    let quote = match &quote.0 {
        Some(q) => q.is_truthy()?,
        None => true,
    };
    let out = cu::html_escape(&pystr_to_vec(s.as_any())?, quote);
    Ok(pystr_from_slice(py, &out)?.into_any())
}

#[pyfunction]
fn docstring_headline<'py>(
    py: Python<'py>,
    obj: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyAny>> {
    let doc = obj.getattr("__doc__")?;
    if !doc.is_truthy()? {
        return Ok(PyString::new(py, "").into_any());
    }
    let stripped = doc.call_method0("strip")?;
    let lines = stripped.call_method0("splitlines")?;
    let space = PyString::new(py, " ");
    let mut parts: Vec<Bound<'py, PyAny>> = Vec::new();
    for line in lines.try_iter()? {
        let line = line?;
        let l = line.call_method0("strip")?;
        if !l.is_truthy()? {
            break;
        }
        let l = line.call_method0("strip")?;
        parts.push(space.as_any().add(&l)?);
    }
    let joined = PyString::new(py, "").call_method1("join", (parts,))?;
    joined.call_method0("lstrip")
}

// ------------------------------------------------------------------ options

fn opt_get<'py>(
    options: &Bound<'py, PyAny>,
    optname: &Bound<'py, PyAny>,
    default: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyAny>> {
    options.call_method1("get", (optname, default))
}

fn lower_obj<'py>(py: Python<'py>, s: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    if s.is_exact_instance_of::<PyString>() {
        let l = cu::lower(&pystr_to_vec(s)?);
        Ok(pystr_from_slice(py, &l)?.into_any())
    } else {
        s.call_method0("lower")
    }
}

#[doc = r####"
    If the key `optname` from the dictionary is not in the sequence
    `allowed`, raise an error, otherwise return it.
    "####]
#[pyfunction]
#[pyo3(signature = (options, optname, allowed, default=None, normcase=None))]
fn get_choice_opt<'py>(
    py: Python<'py>,
    options: &Bound<'py, PyAny>,
    optname: &Bound<'py, PyAny>,
    allowed: &Bound<'py, PyAny>,
    default: Option<&Bound<'py, PyAny>>,
    normcase: Option<&Bound<'py, PyAny>>,
) -> PyResult<Bound<'py, PyAny>> {
    let none = py.None().into_bound(py);
    let mut string = opt_get(options, optname, default.unwrap_or(&none))?;
    if let Some(n) = normcase {
        if n.is_truthy()? {
            string = lower_obj(py, &string)?;
        }
    }
    if !allowed.contains(&string)? {
        let mut names = Vec::new();
        for a in allowed.try_iter()? {
            names.push(a?.str()?.to_string());
        }
        return Err(OptionError::new_err(format!(
            "Value for option {} must be one of {}",
            optname.str()?,
            names.join(", ")
        )));
    }
    Ok(string)
}

#[doc = r####"
    Intuitively, this is `options.get(optname, default)`, but restricted to
    Boolean value. The Booleans can be represented as string, in order to accept
    Boolean value from the command line arguments. If the key `optname` is
    present in the dictionary `options` and is not associated with a Boolean,
    raise an `OptionError`. If it is absent, `default` is returned instead.

    The valid string values for ``True`` are ``1``, ``yes``, ``true`` and
    ``on``, the ones for ``False`` are ``0``, ``no``, ``false`` and ``off``
    (matched case-insensitively).
    "####]
#[pyfunction]
#[pyo3(signature = (options, optname, default=None))]
fn get_bool_opt<'py>(
    py: Python<'py>,
    options: &Bound<'py, PyAny>,
    optname: &Bound<'py, PyAny>,
    default: Option<&Bound<'py, PyAny>>,
) -> PyResult<Bound<'py, PyAny>> {
    let none = py.None().into_bound(py);
    let string = opt_get(options, optname, default.unwrap_or(&none))?;
    if string.is_instance_of::<PyBool>() {
        return Ok(string);
    }
    if string.is_instance_of::<PyInt>() {
        return Ok(py_bool(py, string.is_truthy()?));
    }
    if !string.is_instance_of::<PyString>() {
        return Err(OptionError::new_err(format!(
            "Invalid type {} for option {}; use 1/0, yes/no, true/false, on/off",
            string.repr()?,
            optname.str()?
        )));
    }
    // `string.lower()` is evaluated up to twice in the original; results are the same.
    let lowered = lower_obj(py, &string)?;
    if lowered.is_instance_of::<PyString>() {
        if let Some(b) = cu::bool_word(&pystr_to_vec(&lowered)?) {
            return Ok(py_bool(py, b));
        }
    } else {
        for (words, val) in [
            (["1", "yes", "true", "on"], true),
            (["0", "no", "false", "off"], false),
        ] {
            for w in words {
                if lowered.eq(w)? {
                    return Ok(py_bool(py, val));
                }
            }
        }
    }
    Err(OptionError::new_err(format!(
        "Invalid value {} for option {}; use 1/0, yes/no, true/false, on/off",
        string.repr()?,
        optname.str()?
    )))
}

#[doc = r####"As :func:`get_bool_opt`, but interpret the value as an integer."####]
#[pyfunction]
#[pyo3(signature = (options, optname, default=None))]
fn get_int_opt<'py>(
    py: Python<'py>,
    options: &Bound<'py, PyAny>,
    optname: &Bound<'py, PyAny>,
    default: Option<&Bound<'py, PyAny>>,
) -> PyResult<Bound<'py, PyAny>> {
    let none = py.None().into_bound(py);
    let string = opt_get(options, optname, default.unwrap_or(&none))?;
    match builtin(py, "int")?.call1((&string,)) {
        Ok(v) => Ok(v),
        Err(e) if e.is_instance_of::<PyTypeError>(py) => Err(OptionError::new_err(format!(
            "Invalid type {} for option {}; you must give an integer value",
            string.repr()?,
            optname.str()?
        ))),
        Err(e) if e.is_instance_of::<PyValueError>(py) => Err(OptionError::new_err(format!(
            "Invalid value {} for option {}; you must give an integer value",
            string.repr()?,
            optname.str()?
        ))),
        Err(e) => Err(e),
    }
}

#[doc = r####"
    If the key `optname` from the dictionary `options` is a string,
    split it at whitespace and return it. If it is already a list
    or a tuple, it is returned as a list.
    "####]
#[pyfunction]
#[pyo3(signature = (options, optname, default=None))]
fn get_list_opt<'py>(
    py: Python<'py>,
    options: &Bound<'py, PyAny>,
    optname: &Bound<'py, PyAny>,
    default: Option<&Bound<'py, PyAny>>,
) -> PyResult<Bound<'py, PyAny>> {
    let none = py.None().into_bound(py);
    let val = opt_get(options, optname, default.unwrap_or(&none))?;
    if val.is_instance_of::<PyString>() {
        if val.is_exact_instance_of::<PyString>() {
            let parts = cu::split_whitespace(&pystr_to_vec(&val)?);
            let list = PyList::empty(py);
            for p in parts {
                list.append(pystr_from_slice(py, &p)?)?;
            }
            return Ok(list.into_any());
        }
        return val.call_method0("split");
    }
    if val.is_instance_of::<PyList>() || val.is_instance_of::<PyTuple>() {
        return builtin(py, "list")?.call1((&val,));
    }
    Err(OptionError::new_err(format!(
        "Invalid type {} for option {}; you must give a list value",
        val.repr()?,
        optname.str()?
    )))
}

// ------------------------------------------------------------------ make_analysator

#[pyclass(name = "text_analyse", module = "pygments.util", dict)]
struct TextAnalyse {
    f: Py<PyAny>,
}

#[pymethods]
impl TextAnalyse {
    fn __call__(&self, py: Python<'_>, text: Py<PyAny>) -> PyResult<f64> {
        let rv = match self.f.call1(py, (text,)) {
            Ok(v) => v.into_bound(py),
            Err(e) if e.is_instance_of::<PyException>(py) => return Ok(0.0),
            Err(e) => return Err(e),
        };
        if !rv.is_truthy()? {
            return Ok(0.0);
        }
        match builtin(py, "float")?.call1((&rv,)) {
            Ok(v) => Ok(cu::clamp_score(v.extract::<f64>()?)),
            Err(e)
                if e.is_instance_of::<PyValueError>(py) || e.is_instance_of::<PyTypeError>(py) =>
            {
                Ok(0.0)
            }
            Err(e) => Err(e),
        }
    }
}

#[doc = r####"Return a static text analyser function that returns float values."####]
#[pyfunction]
fn make_analysator<'py>(py: Python<'py>, f: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    let obj = Bound::new(
        py,
        TextAnalyse {
            f: f.clone().unbind(),
        },
    )?;
    let any = obj.as_any();
    any.setattr("__doc__", f.getattr("__doc__")?)?;
    any.setattr("__name__", "text_analyse")?;
    any.setattr("__qualname__", "make_analysator.<locals>.text_analyse")?;
    builtin(py, "staticmethod")?.call1((any,))
}

// ------------------------------------------------------------------ Future

#[doc = "Generic class to defer some work.\n\n    Handled specially in RegexLexerMeta, to support regex string construction at\n    first use.\n    "]
#[pyclass(subclass, dict, weakref)]
struct Future;

#[pymethods]
impl Future {
    #[new]
    #[pyo3(signature = (*_args, **_kwargs))]
    fn new(_args: &Bound<'_, PyTuple>, _kwargs: Option<&Bound<'_, PyDict>>) -> Self {
        Self
    }

    #[pyo3(signature = (*args, **kwargs))]
    fn __init__(
        slf: &Bound<'_, Self>,
        args: &Bound<'_, PyTuple>,
        kwargs: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<()> {
        if !args.is_empty() || kwargs.is_some_and(|k| !k.is_empty()) {
            let name = slf.get_type().name()?;
            return Err(PyTypeError::new_err(format!("{name}() takes no arguments")));
        }
        Ok(())
    }

    fn __reduce__<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyTuple>> {
        let py = slf.py();
        // `copyreg.__newobj__`, as `object.__reduce_ex__(2)` hands it out.
        let new = builtin(py, "object")?
            .call0()?
            .call_method1("__reduce_ex__", (2,))?
            .get_item(0)?;
        let state = slf.getattr("__dict__")?;
        let state = if state.is_truthy()? {
            state
        } else {
            py.None().into_bound(py)
        };
        PyTuple::new(
            py,
            [new, PyTuple::new(py, [slf.get_type()])?.into_any(), state],
        )
    }
}

/// `Future.get`: a plain function in the original, so unbound calls take any
/// object and the error comes from the arity check or `NotImplementedError`.
#[pyclass(name = "function")]
struct FutureGet {
    bound: Option<Py<PyAny>>,
}

#[pymethods]
impl FutureGet {
    fn __get__(
        slf: &Bound<'_, Self>,
        obj: Option<&Bound<'_, PyAny>>,
        _owner: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Py<PyAny>> {
        let py = slf.py();
        match obj {
            Some(o) if !o.is_none() => Ok(Bound::new(
                py,
                FutureGet {
                    bound: Some(o.clone().unbind()),
                },
            )?
            .into_any()
            .unbind()),
            _ => Ok(slf.clone().into_any().unbind()),
        }
    }

    #[pyo3(signature = (*args, **kwargs))]
    fn __call__(
        &self,
        args: &Bound<'_, PyTuple>,
        kwargs: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<()> {
        let given = args.len() + usize::from(self.bound.is_some());
        let named_self = kwargs.is_some_and(|k| k.contains("self").unwrap_or(false));
        if kwargs.is_some_and(|k| !k.is_empty()) && !(named_self && given == 0) {
            let key = kwargs
                .and_then(|k| k.keys().iter().find(|k| k.to_string() != "self"))
                .map(|k| k.to_string());
            if let Some(key) = key {
                return Err(PyTypeError::new_err(format!(
                    "Future.get() got an unexpected keyword argument '{key}'"
                )));
            }
        }
        if given == 0 && !named_self {
            return Err(PyTypeError::new_err(
                "Future.get() missing 1 required positional argument: 'self'",
            ));
        }
        if given > 1 {
            return Err(PyTypeError::new_err(format!(
                "Future.get() takes 1 positional argument but {given} were given"
            )));
        }
        Err(PyNotImplementedError::new_err(()))
    }
}

// ------------------------------------------------------------------ encodings

fn encoding_of<'py>(term: &Bound<'py, PyAny>) -> PyResult<Option<Bound<'py, PyAny>>> {
    let enc = match term.getattr(intern!(term.py(), "encoding")) {
        Ok(v) => v,
        Err(e) if e.is_instance_of::<PyAttributeError>(term.py()) => return Ok(None),
        Err(e) => return Err(e),
    };
    Ok(if enc.is_truthy()? { Some(enc) } else { None })
}

fn preferred<'py>(py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
    // Same value as `locale.getpreferredencoding()` (what `open` uses by default).
    let f = builtin(py, "open")?.call1(("/dev/null",))?;
    let enc = f.getattr("encoding")?;
    f.call_method0("close")?;
    Ok(enc)
}

fn tuple2<'py>(
    py: Python<'py>,
    a: Bound<'py, PyAny>,
    b: Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyAny>> {
    Ok(PyTuple::new(py, [a, b])?.into_any())
}

#[doc = r####"Decode *text* with guessed encoding.

    First try UTF-8; this should fail for non-UTF-8 encodings.
    Then try the preferred locale encoding.
    Fall back to latin-1, which always works.
    "####]
#[pyfunction]
fn guess_decode<'py>(py: Python<'py>, text: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    match text.call_method1("decode", ("utf-8",)) {
        Ok(s) => return tuple2(py, s, PyString::new(py, "utf-8").into_any()),
        Err(e) if e.is_instance_of::<pyo3::exceptions::PyUnicodeDecodeError>(py) => {}
        Err(e) => return Err(e),
    }
    let attempt = (|| -> PyResult<Bound<'py, PyAny>> {
        let enc = preferred(py)?;
        let s = text.call_method1("decode", (&enc,))?;
        tuple2(py, s, enc)
    })();
    match attempt {
        Ok(v) => Ok(v),
        Err(e)
            if e.is_instance_of::<pyo3::exceptions::PyUnicodeDecodeError>(py)
                || e.is_instance_of::<PyLookupError>(py) =>
        {
            let s = text.call_method1("decode", ("latin1",))?;
            tuple2(py, s, PyString::new(py, "latin1").into_any())
        }
        Err(e) => Err(e),
    }
}

#[doc = r####"Decode *text* coming from terminal *term*.

    First try the terminal encoding, if given.
    Then try UTF-8.  Then try the preferred locale encoding.
    Fall back to latin-1, which always works.
    "####]
#[pyfunction]
fn guess_decode_from_terminal<'py>(
    py: Python<'py>,
    text: &Bound<'py, PyAny>,
    term: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyAny>> {
    if let Some(enc) = encoding_of(term)? {
        // The original reads `term.encoding` again for each use.
        match text.call_method1("decode", (term.getattr("encoding")?,)) {
            Ok(s) => return tuple2(py, s, term.getattr("encoding")?),
            Err(e) if e.is_instance_of::<pyo3::exceptions::PyUnicodeDecodeError>(py) => {}
            Err(e) => return Err(e),
        }
        drop(enc);
    }
    guess_decode(py, text)
}

#[doc = r####"Return our best guess of encoding for the given *term*."####]
#[pyfunction]
fn terminal_encoding<'py>(
    py: Python<'py>,
    term: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyAny>> {
    if encoding_of(term)?.is_some() {
        return term.getattr("encoding");
    }
    preferred(py)
}

// ------------------------------------------------------------------ UnclosingTextIOWrapper

#[pyclass(name = "_CloseMethod", module = "pygments.util")]
struct CloseMethod;

#[pymethods]
impl CloseMethod {
    fn __get__(
        slf: &Bound<'_, Self>,
        obj: Option<Bound<'_, PyAny>>,
        _owner: Option<Bound<'_, PyAny>>,
    ) -> PyResult<Py<PyAny>> {
        let py = slf.py();
        match obj {
            Some(o) if !o.is_none() => {
                let o = o.unbind();
                let f = PyCFunction::new_closure(
                    py,
                    Some(c"close"),
                    None,
                    move |args: &Bound<'_, PyTuple>, _kw: Option<&Bound<'_, PyDict>>| {
                        let py = args.py();
                        if !args.is_empty() {
                            return Err(PyTypeError::new_err(format!(
                                "close() takes 1 positional argument but {} were given",
                                args.len() + 1
                            )));
                        }
                        o.bind(py).call_method0("flush")?;
                        Ok(py.None())
                    },
                )?;
                Ok(f.into_any().unbind())
            }
            _ => Ok(slf.clone().into_any().unbind()),
        }
    }

    fn __call__(&self, obj: &Bound<'_, PyAny>) -> PyResult<()> {
        obj.call_method0("flush")?;
        Ok(())
    }
}

pub fn register(mods: &Mods<'_>) -> PyResult<()> {
    let m = mods.get("util");
    let py = m.py();
    m.add("ClassNotFound", py.get_type::<ClassNotFound>())?;
    m.add("OptionError", py.get_type::<OptionError>())?;
    m.add_class::<Future>()?;
    py.get_type::<Future>()
        .setattr("__module__", "pygments.util")?;
    py.get_type::<Future>()
        .setattr("get", Bound::new(py, FutureGet { bound: None })?)?;
    m.add_function(wrap_pyfunction!(get_choice_opt, m)?)?;
    m.add_function(wrap_pyfunction!(get_bool_opt, m)?)?;
    m.add_function(wrap_pyfunction!(get_int_opt, m)?)?;
    m.add_function(wrap_pyfunction!(get_list_opt, m)?)?;
    m.add_function(wrap_pyfunction!(docstring_headline, m)?)?;
    m.add_function(wrap_pyfunction!(make_analysator, m)?)?;
    m.add_function(wrap_pyfunction!(shebang_matches, m)?)?;
    m.add_function(wrap_pyfunction!(doctype_matches, m)?)?;
    m.add_function(wrap_pyfunction!(html_doctype_matches, m)?)?;
    m.add_function(wrap_pyfunction!(looks_like_xml, m)?)?;
    m.add_function(wrap_pyfunction!(surrogatepair, m)?)?;
    m.add_function(wrap_pyfunction!(format_lines, m)?)?;
    m.add_function(wrap_pyfunction!(duplicates_removed, m)?)?;
    m.add_function(wrap_pyfunction!(guess_decode, m)?)?;
    m.add_function(wrap_pyfunction!(guess_decode_from_terminal, m)?)?;
    m.add_function(wrap_pyfunction!(terminal_encoding, m)?)?;
    m.add_function(wrap_pyfunction!(html_escape, m)?)?;

    FILTERS.get_or_init(|| mods.get("filters").clone().into_any().unbind());
    let probe = builtin(py, "open")?.call1(("/dev/null",))?;
    let wrapper = probe.get_type().into_any();
    probe.call_method0("close")?;
    let dict = PyDict::new(py);
    dict.set_item("__module__", "pygments.util")?;
    dict.set_item("close", Bound::new(py, CloseMethod)?)?;
    let cls = py.import("builtins")?.getattr("type")?.call1((
        "UnclosingTextIOWrapper",
        (wrapper,),
        dict,
    ))?;
    m.add("UnclosingTextIOWrapper", cls)?;

    let _ = cps;
    Ok(())
}
