//! `load` and `loads`.
use pyo3::exceptions::{PyAttributeError, PyRecursionError, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::{
    PyBool, PyBytes, PyDate, PyDateTime, PyDict, PyFloat, PyInt, PyList, PyString, PyTime, PyTuple,
    PyTzInfo,
};
use tomli_port_core::parser::parse;
use tomli_port_core::types::{ErrorKind, Failure, FloatHost, ParseError, ReprArg, Temporal, Value};

use crate::decode_error::TomlDecodeError;

/// The `parse_float` argument: omitted (defaults to `float`) or any object, including `None`.
pub enum ParseFloatArg {
    Default,
    Given(Py<PyAny>),
}

impl<'a, 'py> FromPyObject<'a, 'py> for ParseFloatArg {
    type Error = PyErr;

    fn extract(obj: Borrowed<'a, 'py, PyAny>) -> Result<Self, PyErr> {
        Ok(ParseFloatArg::Given(obj.to_owned().unbind()))
    }
}

struct PyHost<'py> {
    callable: Option<Bound<'py, PyAny>>,
    objs: Vec<Py<PyAny>>,
}

fn parse_f64(lit: &str) -> f64 {
    let cleaned: String = lit.chars().filter(|&c| c != '_').collect();
    let (neg, body) = match cleaned.as_bytes().first() {
        Some(b'-') => (true, &cleaned[1..]),
        Some(b'+') => (false, &cleaned[1..]),
        _ => (false, &cleaned[..]),
    };
    let v = match body {
        "nan" => f64::NAN,
        "inf" => f64::INFINITY,
        _ => body.parse::<f64>().unwrap_or(f64::NAN),
    };
    if neg {
        -v
    } else {
        v
    }
}

impl<'py> FloatHost for PyHost<'py> {
    type Error = PyErr;

    fn parse_float(&mut self, lit: &str) -> Result<Value, PyErr> {
        let Some(c) = &self.callable else {
            return Ok(Value::Float(parse_f64(lit)));
        };
        let r = c.call1((lit,))?;
        if r.is_instance_of::<PyDict>() || r.is_instance_of::<PyList>() {
            return Err(PyValueError::new_err(
                "parse_float must not return dicts or lists",
            ));
        }
        self.objs.push(r.unbind());
        Ok(Value::Custom(self.objs.len() - 1))
    }
}

/// Code points of a Python `str` (lone surrogates included).
fn code_points(s: &Bound<'_, PyString>) -> PyResult<Vec<u32>> {
    if let Ok(t) = s.to_str() {
        return Ok(t.chars().map(u32::from).collect());
    }
    let bytes = s.call_method1("encode", ("utf-32-le", "surrogatepass"))?;
    let bytes = bytes.cast::<PyBytes>()?;
    Ok(bytes
        .as_bytes()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| u32::from_le_bytes(*c))
        .collect())
}

fn text_to_py<'py>(py: Python<'py>, t: &[u32]) -> PyResult<Bound<'py, PyAny>> {
    if t.iter().all(|&c| c < 128) {
        let s: String = t.iter().map(|&c| char::from(c as u8)).collect();
        return Ok(PyString::new(py, &s).into_any());
    }
    let chars: Option<String> = t.iter().map(|&c| char::from_u32(c)).collect();
    if let Some(s) = chars {
        return Ok(PyString::new(py, &s).into_any());
    }
    let mut raw = Vec::with_capacity(t.len() * 4);
    for c in t {
        raw.extend_from_slice(&c.to_le_bytes());
    }
    PyBytes::new(py, &raw).call_method1("decode", ("utf-32-le", "surrogatepass"))
}

static TZ_CACHE: PyOnceLock<Py<PyDict>> = PyOnceLock::new();

fn tz_for_offset<'py>(py: Python<'py>, minutes: i32) -> PyResult<Bound<'py, PyAny>> {
    let cache = TZ_CACHE
        .get_or_init(py, || PyDict::new(py).unbind())
        .bind(py);
    if let Some(tz) = cache.get_item(minutes)? {
        return Ok(tz);
    }
    let dt = py.import("datetime")?;
    let delta = dt.getattr("timedelta")?.call1((0, 0, 0, 0, minutes))?;
    let tz = dt.getattr("timezone")?.call1((delta,))?;
    cache.set_item(minutes, &tz)?;
    Ok(tz)
}

fn to_py<'py>(py: Python<'py>, v: &Value, objs: &[Py<PyAny>]) -> PyResult<Bound<'py, PyAny>> {
    Ok(match v {
        Value::Str(t) => text_to_py(py, t)?,
        Value::Int(i) => i.into_pyobject(py)?.into_any(),
        Value::BigInt {
            negative,
            radix,
            digits,
        } => {
            let s = if *negative {
                format!("-{digits}")
            } else {
                digits.clone()
            };
            py.get_type::<PyInt>().call1((s, *radix))?
        }
        Value::Float(f) => PyFloat::new(py, *f).into_any(),
        Value::Custom(i) => match objs.get(*i) {
            Some(o) => o.bind(py).clone(),
            None => py.None().into_bound(py),
        },
        Value::Bool(b) => PyBool::new(py, *b).to_owned().into_any(),
        Value::Array(a) => {
            let l = PyList::empty(py);
            for x in a {
                l.append(to_py(py, x, objs)?)?;
            }
            l.into_any()
        }
        Value::Table(t) => {
            let d = PyDict::new(py);
            for (k, x) in t {
                d.set_item(text_to_py(py, k)?, to_py(py, x, objs)?)?;
            }
            d.into_any()
        }
        Value::Temporal(t) => match *t {
            Temporal::Date { year, month, day } => PyDate::new(py, year, month, day)?.into_any(),
            Temporal::Time {
                hour,
                minute,
                second,
                micro,
            } => PyTime::new(py, hour, minute, second, micro, None)?.into_any(),
            Temporal::DateTime {
                year,
                month,
                day,
                hour,
                minute,
                second,
                micro,
                offset_minutes,
                zulu,
            } => {
                let tz = match offset_minutes {
                    None => None,
                    Some(_) if zulu => Some(PyTzInfo::utc(py)?.to_owned()),
                    Some(m) => Some(tz_for_offset(py, m)?.cast_into::<PyTzInfo>()?),
                };
                PyDateTime::new(
                    py,
                    year,
                    month,
                    day,
                    hour,
                    minute,
                    second,
                    micro,
                    tz.as_ref(),
                )?
                .into_any()
            }
        },
        _ => py.None().into_bound(py),
    })
}

fn repr_arg<'py>(py: Python<'py>, a: &ReprArg) -> PyResult<String> {
    let obj = match a {
        ReprArg::Str(t) => text_to_py(py, t)?,
        ReprArg::Tuple(parts) => {
            let items = parts
                .iter()
                .map(|p| text_to_py(py, p))
                .collect::<PyResult<Vec<_>>>()?;
            PyTuple::new(py, items)?.into_any()
        }
    };
    Ok(obj.repr()?.to_str()?.to_owned())
}

fn convert_error(py: Python<'_>, e: ParseError, doc: &Bound<'_, PyString>) -> PyErr {
    let build = || -> PyResult<PyErr> {
        let mut msg = e.msg.clone();
        if let Some(a) = &e.arg {
            msg.push_str(&repr_arg(py, a)?);
        }
        msg.push_str(e.suffix);
        match e.kind {
            ErrorKind::Recursion => Ok(PyRecursionError::new_err(msg)),
            ErrorKind::Value => Ok(PyValueError::new_err(msg)),
            kind => {
                let shown = if kind == ErrorKind::InvalidDate {
                    "Invalid date or datetime".to_string()
                } else {
                    msg.clone()
                };
                let exc = py
                    .get_type::<TomlDecodeError>()
                    .call1((shown, doc, e.pos))?;
                let err = PyErr::from_value(exc);
                if kind == ErrorKind::InvalidDate {
                    err.set_cause(py, Some(PyValueError::new_err(msg)));
                }
                Ok(err)
            }
        }
    };
    match build() {
        Ok(e) | Err(e) => e,
    }
}

fn too_many_positional(name: &str, extra: &Bound<'_, PyTuple>) -> PyResult<()> {
    if extra.is_empty() {
        return Ok(());
    }
    Err(PyTypeError::new_err(format!(
        "{name}() takes 1 positional argument but {} were given",
        extra.len() + 1
    )))
}

fn loads_impl<'py>(
    py: Python<'py>,
    s: &Bound<'py, PyAny>,
    parse_float: ParseFloatArg,
) -> PyResult<Bound<'py, PyAny>> {
    let type_error = || {
        let name = s
            .get_type()
            .qualname()
            .map(|n| n.to_string())
            .unwrap_or_default();
        PyTypeError::new_err(format!("Expected str object, not '{name}'"))
    };
    let replaced = match s.call_method1("replace", ("\r\n", "\n")) {
        Ok(r) => r,
        Err(e)
            if e.is_instance_of::<PyAttributeError>(py) || e.is_instance_of::<PyTypeError>(py) =>
        {
            return Err(type_error());
        }
        Err(e) => return Err(e),
    };
    let Ok(src) = replaced.clone().cast_into::<PyString>() else {
        // The original indexes the result; mirror that first access.
        return match replaced.get_item(0) {
            Err(e) if e.is_instance_of::<pyo3::exceptions::PyIndexError>(py) => {
                Ok(pyo3::types::PyDict::new(py).into_any())
            }
            Err(e) => Err(e),
            Ok(_) => Err(type_error()),
        };
    };
    let callable = match parse_float {
        ParseFloatArg::Default => None,
        ParseFloatArg::Given(c) => {
            let c = c.into_bound(py);
            if c.is(py.get_type::<PyFloat>()) {
                None
            } else {
                Some(c)
            }
        }
    };
    let cps = code_points(&src)?;
    let mut host = PyHost {
        callable,
        objs: Vec::new(),
    };
    match parse(&cps, &mut host) {
        Ok(table) => to_py(py, &Value::Table(table), &host.objs),
        Err(Failure::Host(e)) => Err(e),
        Err(Failure::Parse(e)) => Err(convert_error(py, e, &src)),
    }
}

#[pyfunction]
#[pyo3(
    signature = (__s, *args, parse_float=ParseFloatArg::Default),
    text_signature = "(__s, *, parse_float=float)"
)]
pub fn loads<'py>(
    py: Python<'py>,
    __s: &Bound<'py, PyAny>,
    args: &Bound<'py, PyTuple>,
    parse_float: ParseFloatArg,
) -> PyResult<Bound<'py, PyAny>> {
    too_many_positional("loads", args)?;
    loads_impl(py, __s, parse_float)
}

#[pyfunction]
#[pyo3(
    signature = (__fp, *args, parse_float=ParseFloatArg::Default),
    text_signature = "(__fp, *, parse_float=float)"
)]
pub fn load<'py>(
    py: Python<'py>,
    __fp: &Bound<'py, PyAny>,
    args: &Bound<'py, PyTuple>,
    parse_float: ParseFloatArg,
) -> PyResult<Bound<'py, PyAny>> {
    too_many_positional("load", args)?;
    let b = __fp.call_method0("read")?;
    let s = match b.call_method0("decode") {
        Ok(s) => s,
        Err(e) if e.is_instance_of::<PyAttributeError>(py) => {
            return Err(PyTypeError::new_err(
                "File must be opened in binary mode, e.g. use `open('foo.toml', 'rb')`",
            ));
        }
        Err(e) => return Err(e),
    };
    loads_impl(py, &s, parse_float)
}

pub fn wrapped_loads<'py>(
    m: &Bound<'py, PyModule>,
) -> PyResult<Bound<'py, pyo3::types::PyCFunction>> {
    wrap_pyfunction!(loads, m)
}

pub fn wrapped_load<'py>(
    m: &Bound<'py, PyModule>,
) -> PyResult<Bound<'py, pyo3::types::PyCFunction>> {
    wrap_pyfunction!(load, m)
}
