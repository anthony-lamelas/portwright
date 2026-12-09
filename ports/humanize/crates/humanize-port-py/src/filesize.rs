//! Python bindings for `humanize.filesize`.
use pyo3::prelude::*;
use pyo3::types::{PyAnyMethods, PyDict, PyTuple};

use crate::i18n::translation;

const DECIMAL: [&str; 10] = ["kB", "MB", "GB", "TB", "PB", "EB", "ZB", "YB", "RB", "QB"];
const BINARY: [&str; 10] = [
    "KiB", "MiB", "GiB", "TiB", "PiB", "EiB", "ZiB", "YiB", "RiB", "QiB",
];
const GNU: &str = "KMGTPEZYRQ";

fn gettext<'py>(py: Python<'py>, msg: Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    translation(py)?.call_method1("gettext", (msg,))
}

/// The `format` argument: distinguishes "omitted" from an explicit `None`.
enum FmtArg<'py> {
    Default,
    Given(Bound<'py, PyAny>),
}

impl<'a, 'py> FromPyObject<'a, 'py> for FmtArg<'py> {
    type Error = PyErr;
    fn extract(obj: Borrowed<'a, 'py, PyAny>) -> Result<Self, Self::Error> {
        Ok(FmtArg::Given(obj.to_owned()))
    }
}

/// Format a number of bytes like a human-readable filesize (e.g. 10 kB).
#[pyfunction]
#[pyo3(signature = (value, binary = None, gnu = None, format = FmtArg::Default))]
fn naturalsize<'py>(
    py: Python<'py>,
    value: Bound<'py, PyAny>,
    binary: Option<Bound<'py, PyAny>>,
    gnu: Option<Bound<'py, PyAny>>,
    format: FmtArg<'py>,
) -> PyResult<Bound<'py, PyAny>> {
    let format = match format {
        FmtArg::Given(f) => f,
        FmtArg::Default => "%.1f".into_pyobject(py)?.into_any(),
    };
    let builtins = crate::number::builtins(py)?;
    let gnu_t = match gnu {
        Some(g) => g.is_truthy()?,
        None => false,
    };
    let bin_t = match binary {
        Some(b) => b.is_truthy()?,
        None => false,
    };
    let suffix: Bound<'py, PyAny> = if gnu_t {
        GNU.into_pyobject(py)?.into_any()
    } else if bin_t {
        PyTuple::new(py, BINARY)?.into_any()
    } else {
        PyTuple::new(py, DECIMAL)?.into_any()
    };
    let base: i64 = if gnu_t || bin_t { 1024 } else { 1000 };
    let bytes_ = builtins.getattr("float")?.call1((&value,))?;
    let abs_bytes = builtins.getattr("abs")?.call1((&bytes_,))?;
    let int = builtins.getattr("int")?;

    if abs_bytes.eq(1)? && !gnu_t {
        let t = gettext(py, "%d Byte".into_pyobject(py)?.into_any())?;
        return t.rem(int.call1((&bytes_,))?);
    }
    if abs_bytes.lt(base)? {
        let i = int.call1((&bytes_,))?;
        if gnu_t {
            let s = format!("{}B", i.str()?.to_str()?);
            return Ok(s.into_pyobject(py)?.into_any());
        }
        let t = gettext(py, "%d Bytes".into_pyobject(py)?.into_any())?;
        return t.rem(i);
    }

    let len = suffix.len()?;
    let x: f64 = abs_bytes.extract()?;
    let logv = x.ln() / (base as f64).ln();
    let m = builtins.getattr("min")?.call1((logv, len))?;
    let mut exp: usize = int.call1((m,))?.extract()?;
    if exp < len {
        let denom = (base as i128).pow(exp as u32);
        let scaled = abs_bytes.div(denom)?;
        let s = format.rem(scaled)?;
        let f = builtins.getattr("float")?.call1((s,))?;
        let a = builtins.getattr("abs")?.call1((f,))?;
        if a.ge(base)? {
            exp += 1;
        }
    }
    let denom = (base as i128).pow(exp as u32);
    let scaled = bytes_.div(denom)?;
    let head = format.rem(scaled)?;
    let space = if gnu_t { "" } else { " " };
    let head = head.add(space)?;
    let sfx = suffix.get_item(exp as i64 - 1)?;
    head.add(gettext(py, sfx)?)
}

pub fn init(root: &Bound<'_, PyModule>, sub: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = root.py();
    let f = wrap_pyfunction!(naturalsize, sub)?;
    f.setattr("__module__", "humanize.filesize")?;
    sub.add("naturalsize", &f)?;
    root.add("naturalsize", &f)?;
    let d = PyDict::new(py);
    d.set_item("decimal", PyTuple::new(py, DECIMAL)?)?;
    d.set_item("binary", PyTuple::new(py, BINARY)?)?;
    d.set_item("gnu", GNU)?;
    sub.add("suffixes", d)?;
    Ok(())
}
