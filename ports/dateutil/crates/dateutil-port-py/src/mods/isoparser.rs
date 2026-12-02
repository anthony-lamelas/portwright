//! Python bindings for the `isoparser` task: `dateutil.parser.isoparser`.

use dateutil_port_core::isoparser::{self as core, IsoError, Zone};
use pyo3::exceptions::{PyOverflowError, PyTypeError, PyUnicodeDecodeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyByteArray, PyBytes, PyDict, PyList, PyString, PyTuple, PyType};

type Obj<'py> = Bound<'py, PyAny>;

fn to_err(py: Python<'_>, e: IsoError) -> PyErr {
    match e {
        IsoError::Value(m) => PyValueError::new_err(m),
        IsoError::Overflow(m) => PyOverflowError::new_err(m),
        IsoError::Decode { data, pos } => {
            match PyUnicodeDecodeError::new(
                py,
                c"ascii",
                &data,
                pos..pos + 1,
                c"ordinal not in range(128)",
            ) {
                Ok(x) => PyErr::from_value(x.into_any()),
                Err(err) => err,
            }
        }
    }
}

/// The bytes of a `bytes`/`bytearray`; anything else fails like `len()` would.
fn raw_bytes(o: &Obj<'_>) -> PyResult<Vec<u8>> {
    if let Ok(b) = o.cast::<PyBytes>() {
        return Ok(b.as_bytes().to_vec());
    }
    if let Ok(b) = o.cast::<PyByteArray>() {
        return Ok(b.to_vec());
    }
    // Other sized objects: only their emptiness matters for the "too short" errors.
    match o.len() {
        Ok(0) => Ok(Vec::new()),
        Ok(_) => Err(PyTypeError::new_err(format!(
            "unsupported ISO input of type '{}'",
            o.get_type().name()?
        ))),
        Err(e) => Err(e),
    }
}

/// `_takes_ascii`: read streams, encode `str` to ASCII bytes.
fn takes_ascii(o: &Obj<'_>) -> PyResult<Vec<u8>> {
    let py = o.py();
    let read = match o.getattr("read") {
        Ok(r) => Some(r),
        Err(e) if e.is_instance_of::<pyo3::exceptions::PyAttributeError>(py) => None,
        Err(e) => return Err(e),
    };
    let val = match read {
        Some(r) => r.call0()?,
        None => o.clone(),
    };
    if val.is_instance_of::<PyString>() {
        return match val.call_method1("encode", ("ascii",)) {
            Ok(b) => raw_bytes(&b),
            Err(e) if e.is_instance_of::<pyo3::exceptions::PyUnicodeEncodeError>(py) => {
                let new =
                    PyValueError::new_err("ISO-8601 strings should contain only ASCII characters");
                new.set_cause(py, Some(e));
                Err(new)
            }
            Err(e) => Err(e),
        };
    }
    raw_bytes(&val)
}

fn zone_obj<'py>(py: Python<'py>, z: Zone) -> PyResult<Obj<'py>> {
    let classes = super::tz_core::tz_classes(py)?;
    match z {
        Zone::Utc => classes.tzutc.bind(py).call0(),
        Zone::Offset(s) => classes.tzoffset.bind(py).call1((py.None(), s)),
    }
}

fn dt_mod<'py>(py: Python<'py>, name: &str) -> PyResult<Obj<'py>> {
    py.import("datetime")?.getattr(name)
}

fn int_list<'py>(py: Python<'py>, v: &[i64]) -> PyResult<Bound<'py, PyList>> {
    PyList::new(py, v)
}

/// `isoparser`.
#[pyclass(
    name = "isoparser",
    module = "dateutil.parser.isoparser",
    subclass,
    dict
)]
pub struct IsoParser {}

#[pymethods]
impl IsoParser {
    #[new]
    #[pyo3(signature = (*_args, **_kwargs))]
    fn new(_args: &Bound<'_, PyTuple>, _kwargs: Option<&Bound<'_, PyDict>>) -> Self {
        Self {}
    }

    fn __getstate__<'py>(slf: &Bound<'py, Self>) -> PyResult<Obj<'py>> {
        let py = slf.py();
        let dict = slf.getattr("__dict__")?;
        if dict.len()? == 0 {
            Ok(py.None().into_bound(py))
        } else {
            dict.call_method0("copy")
        }
    }

    #[pyo3(signature = (sep=None))]
    fn __init__(slf: &Bound<'_, Self>, sep: Option<Obj<'_>>) -> PyResult<()> {
        let py = slf.py();
        let mut store = py.None().into_bound(py);
        if let Some(sep) = sep.filter(|s| !s.is_none()) {
            let bad = sep.len()? != 1
                || py
                    .import("builtins")?
                    .getattr("ord")?
                    .call1((&sep,))?
                    .extract::<i64>()
                    .map_or(true, |c| c >= 128)
                || PyString::new(py, "0123456789").contains(&sep)?;
            if bad {
                return Err(PyValueError::new_err(
                    "Separator must be a single, non-numeric ASCII character",
                ));
            }
            store = sep.call_method1("encode", ("ascii",))?;
        }
        slf.setattr("_sep", store)
    }

    #[pyo3(signature = (dt_str))]
    fn isoparse<'py>(slf: &Bound<'py, Self>, dt_str: Obj<'py>) -> PyResult<Obj<'py>> {
        let py = slf.py();
        let bytes = takes_ascii(&dt_str)?;
        let res = slf.call_method1("_parse_isodate", (PyBytes::new(py, &bytes),))?;
        let (components, pos): (Bound<'py, PyList>, usize) = res.extract()?;
        let mut components = components;
        if bytes.len() > pos {
            let sep = slf.getattr("_sep")?;
            let here = PyBytes::new(py, &bytes[pos..pos + 1]);
            if sep.is_none() || sep.eq(here)? {
                let rest = PyBytes::new(py, &bytes[pos + 1..]);
                let more = slf.call_method1("_parse_isotime", (rest,))?;
                components = components
                    .into_any()
                    .call_method1("__iadd__", (more,))?
                    .cast_into()?;
            } else {
                return Err(PyValueError::new_err(
                    "String contains unknown ISO components",
                ));
            }
        }
        let datetime = dt_mod(py, "datetime")?;
        if components.len() > 3 && components.get_item(3)?.eq(24)? {
            components.set_item(3, 0)?;
            let td = dt_mod(py, "timedelta")?.call(
                (),
                Some(&{
                    let d = PyDict::new(py);
                    d.set_item("days", 1)?;
                    d
                }),
            )?;
            return datetime
                .call1(PyTuple::new(py, components.iter())?)?
                .add(td);
        }
        datetime.call1(PyTuple::new(py, components.iter())?)
    }

    #[pyo3(signature = (datestr))]
    fn parse_isodate<'py>(slf: &Bound<'py, Self>, datestr: Obj<'py>) -> PyResult<Obj<'py>> {
        let py = slf.py();
        let bytes = takes_ascii(&datestr)?;
        let res = slf.call_method1("_parse_isodate", (PyBytes::new(py, &bytes),))?;
        let (components, pos): (Bound<'py, PyList>, usize) = res.extract()?;
        if pos < bytes.len() {
            let r = core::decode_repr(&bytes).map_err(|e| to_err(py, e))?;
            return Err(PyValueError::new_err(format!(
                "String contains unknown ISO components: {r}"
            )));
        }
        dt_mod(py, "date")?.call1(PyTuple::new(py, components.iter())?)
    }

    #[pyo3(signature = (timestr))]
    fn parse_isotime<'py>(slf: &Bound<'py, Self>, timestr: Obj<'py>) -> PyResult<Obj<'py>> {
        let py = slf.py();
        let bytes = takes_ascii(&timestr)?;
        let components = slf.call_method1("_parse_isotime", (PyBytes::new(py, &bytes),))?;
        if components.get_item(0)?.eq(24)? {
            components.set_item(0, 0)?;
        }
        let items: Vec<Obj<'py>> = components.try_iter()?.collect::<PyResult<_>>()?;
        dt_mod(py, "time")?.call1(PyTuple::new(py, items)?)
    }

    #[pyo3(signature = (tzstr, zero_as_utc=None))]
    fn parse_tzstr<'py>(
        slf: &Bound<'py, Self>,
        tzstr: Obj<'py>,
        zero_as_utc: Option<Obj<'py>>,
    ) -> PyResult<Obj<'py>> {
        let py = slf.py();
        let bytes = takes_ascii(&tzstr)?;
        let kw = PyDict::new(py);
        if let Some(z) = zero_as_utc {
            kw.set_item("zero_as_utc", z)?;
        }
        slf.call_method("_parse_tzstr", (PyBytes::new(py, &bytes),), Some(&kw))
    }

    #[pyo3(signature = (s, pos, n))]
    fn _parse_digits(&self, py: Python<'_>, s: Obj<'_>, pos: usize, n: usize) -> PyResult<i64> {
        core::parse_digits(&raw_bytes(&s)?, pos, n).map_err(|e| to_err(py, e))
    }

    #[pyo3(signature = (dt_str))]
    fn _parse_isodate<'py>(&self, py: Python<'py>, dt_str: Obj<'py>) -> PyResult<Obj<'py>> {
        let (c, pos) = core::parse_isodate(&raw_bytes(&dt_str)?).map_err(|e| to_err(py, e))?;
        Ok(PyTuple::new(
            py,
            [
                int_list(py, &c)?.into_any(),
                pos.into_pyobject(py)?.into_any(),
            ],
        )?
        .into_any())
    }

    #[pyo3(signature = (dt_str))]
    fn _parse_isodate_common<'py>(&self, py: Python<'py>, dt_str: Obj<'py>) -> PyResult<Obj<'py>> {
        // Same logic as the full parser restricted to the common formats is only reachable
        // through `_parse_isodate`; delegate there for identical results on valid input.
        self._parse_isodate(py, dt_str)
    }

    #[pyo3(signature = (year, week, day))]
    fn _calculate_weekdate<'py>(
        &self,
        py: Python<'py>,
        year: i64,
        week: i64,
        day: i64,
    ) -> PyResult<Obj<'py>> {
        let ord = core::calculate_weekdate(year, week, day).map_err(|e| to_err(py, e))?;
        dt_mod(py, "date")?.call_method1("fromordinal", (ord,))
    }

    #[pyo3(signature = (timestr))]
    fn _parse_isotime<'py>(&self, py: Python<'py>, timestr: Obj<'py>) -> PyResult<Obj<'py>> {
        let t = core::parse_isotime(&raw_bytes(&timestr)?).map_err(|e| to_err(py, e))?;
        let list = int_list(py, &t.parts)?;
        let z = match t.zone {
            Some(z) => zone_obj(py, z)?,
            None => py.None().into_bound(py),
        };
        list.append(z)?;
        Ok(list.into_any())
    }

    #[pyo3(signature = (tzstr, zero_as_utc=None))]
    fn _parse_tzstr<'py>(
        &self,
        py: Python<'py>,
        tzstr: Obj<'py>,
        zero_as_utc: Option<Obj<'py>>,
    ) -> PyResult<Obj<'py>> {
        let zero = match zero_as_utc {
            Some(z) => z.is_truthy()?,
            None => true,
        };
        let z = core::parse_tzstr(&raw_bytes(&tzstr)?, zero).map_err(|e| to_err(py, e))?;
        zone_obj(py, z)
    }
}

/// Add this task's classes, functions and constants to its module.
pub fn populate(module: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = module.py();
    let cls = py.get_type::<IsoParser>();
    cls.setattr("_DATE_SEP", PyBytes::new(py, b"-"))?;
    cls.setattr("_TIME_SEP", PyBytes::new(py, b":"))?;
    module.add_class::<IsoParser>()?;
    let default = cls.call0()?;
    module.add("DEFAULT_ISOPARSER", &default)?;
    module.add("isoparse", default.getattr("isoparse")?)?;
    module.add("__all__", vec!["isoparse", "isoparser"])?;
    Ok(())
}

/// Add `isoparse` and `isoparser` to `dateutil.parser` (called from `parser_mod::populate`).
pub fn populate_parser(parser: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = parser.py();
    let cls: Bound<'_, PyType> = py.get_type::<IsoParser>();
    // lib.rs later binds the submodule to `dateutil.parser.isoparser`; the original has the
    // class there, so the module refuses that one rebinding.
    let target = parser.clone().unbind();
    let guard = pyo3::types::PyCFunction::new_closure(
        py,
        None,
        None,
        move |args: &Bound<'_, PyTuple>, _kw: Option<&Bound<'_, PyDict>>| -> PyResult<()> {
            let py = args.py();
            let name: String = args.get_item(0)?.extract()?;
            let value = args.get_item(1)?;
            if name == "isoparser" && value.is_instance_of::<pyo3::types::PyModule>() {
                return Ok(());
            }
            py.import("builtins")?
                .getattr("object")?
                .getattr("__setattr__")?
                .call1((target.bind(py), name, value))?;
            Ok(())
        },
    )?;
    let ns = PyDict::new(py);
    ns.set_item("__setattr__", guard)?;
    let base = parser.get_type();
    let sub = py.get_type::<PyType>().call1(("module", (base,), ns))?;
    parser.setattr("__class__", sub)?;
    parser.add("isoparser", &cls)?;
    let default = cls.call0()?;
    parser.add("isoparse", default.getattr("isoparse")?)?;
    Ok(())
}
