//! `TOMLDecodeError`: a `ValueError` subclass with `msg`, `doc`, `pos`, `lineno`, `colno`.
use pyo3::exceptions::{PyDeprecationWarning, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyInt, PyString, PyTuple};

#[pyclass(extends = PyValueError, subclass, name = "TOMLDecodeError", module = "tomli._parser")]
pub struct TomlDecodeError;

const NAMES: [&str; 3] = ["msg", "doc", "pos"];

#[pymethods]
impl TomlDecodeError {
    #[new]
    #[pyo3(signature = (*_args, **_kwargs))]
    fn new(_args: &Bound<'_, PyTuple>, _kwargs: Option<&Bound<'_, PyDict>>) -> Self {
        TomlDecodeError
    }

    #[pyo3(signature = (*args, **kwargs))]
    fn __init__(
        slf: &Bound<'_, Self>,
        args: &Bound<'_, PyTuple>,
        kwargs: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<()> {
        let py = slf.py();
        let mut slots: [Option<Bound<'_, PyAny>>; 3] = [None, None, None];
        let mut extra: Vec<Bound<'_, PyAny>> = Vec::new();
        for (i, a) in args.iter().enumerate() {
            if i < 3 {
                slots[i] = Some(a);
            } else {
                extra.push(a);
            }
        }
        if let Some(kw) = kwargs {
            for (k, v) in kw.iter() {
                let name: String = k.extract().unwrap_or_default();
                match NAMES.iter().position(|n| *n == name) {
                    Some(i) => {
                        if slots[i].is_some() {
                            return Err(PyTypeError::new_err(format!(
                                "TOMLDecodeError.__init__() got multiple values for argument '{name}'"
                            )));
                        }
                        slots[i] = Some(v);
                    }
                    None => {
                        return Err(PyTypeError::new_err(format!(
                            "TOMLDecodeError.__init__() got an unexpected keyword argument '{name}'"
                        )));
                    }
                }
            }
        }
        let [msg, doc, pos] = slots;
        let ok = extra.is_empty()
            && msg.as_ref().is_some_and(|m| m.is_instance_of::<PyString>())
            && doc.as_ref().is_some_and(|m| m.is_instance_of::<PyString>())
            && pos.as_ref().is_some_and(|m| m.is_instance_of::<PyInt>());
        let value_error = py.get_type::<PyValueError>();
        if !ok {
            PyErr::warn(
                py,
                &py.get_type::<PyDeprecationWarning>(),
                c"Free-form arguments for TOMLDecodeError are deprecated. Please set 'msg' (str), 'doc' (str) and 'pos' (int) arguments only.",
                1,
            )?;
            let mut all: Vec<Bound<'_, PyAny>> = vec![slf.clone().into_any()];
            all.extend(msg);
            all.extend(doc);
            all.extend(pos);
            all.extend(extra);
            value_error.call_method1("__init__", PyTuple::new(py, all)?)?;
            return Ok(());
        }
        let (Some(msg), Some(doc), Some(pos)) = (msg, doc, pos) else {
            return Ok(());
        };
        let lineno = doc.call_method1("count", ("\n", 0, &pos))?.add(1)?;
        let colno = if lineno.eq(1)? {
            pos.add(1)?
        } else {
            let idx = doc.call_method1("rindex", ("\n", 0, &pos))?;
            pos.sub(idx)?
        };
        let coord = if pos.ge(doc.len()?)? {
            "end of document".to_string()
        } else {
            format!(
                "line {}, column {}",
                lineno.str()?.to_str()?,
                colno.str()?.to_str()?
            )
        };
        let errmsg = msg.str()?.add(" (at ")?.add(coord)?.add(")")?;
        value_error.call_method1("__init__", (slf, errmsg))?;
        slf.setattr("msg", msg)?;
        slf.setattr("doc", doc)?;
        slf.setattr("pos", pos)?;
        slf.setattr("lineno", lineno)?;
        slf.setattr("colno", colno)?;
        Ok(())
    }
}
