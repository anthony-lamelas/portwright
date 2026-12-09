//! Python bindings for `humanize.number`.
use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList, PyString, PyTuple};

use humanize_port_core::number as core;

use crate::i18n::{decimal_sep, thousands_sep, translation};

type Obj<'py> = Bound<'py, PyAny>;

pub(crate) fn builtins(py: Python<'_>) -> PyResult<Bound<'_, PyModule>> {
    static BUILTINS: pyo3::sync::PyOnceLock<Py<PyModule>> = pyo3::sync::PyOnceLock::new();
    Ok(BUILTINS
        .get_or_try_init(py, || py.import("builtins").map(Bound::unbind))?
        .bind(py)
        .clone())
}

fn pystr<'py>(py: Python<'py>, s: &str) -> Obj<'py> {
    PyString::new(py, s).into_any()
}

fn int_obj<'py>(py: Python<'py>, n: i64) -> PyResult<Obj<'py>> {
    Ok(n.into_pyobject(py)?.into_any())
}

/// An argument that distinguishes "omitted" from an explicit `None`.
pub(crate) enum Arg<'py> {
    Missing,
    Given(Obj<'py>),
}

impl<'a, 'py> FromPyObject<'a, 'py> for Arg<'py> {
    type Error = PyErr;
    fn extract(obj: Borrowed<'a, 'py, PyAny>) -> Result<Self, Self::Error> {
        Ok(Arg::Given(obj.to_owned()))
    }
}

impl<'py> Arg<'py> {
    fn or(self, default: impl FnOnce() -> PyResult<Obj<'py>>) -> PyResult<Obj<'py>> {
        match self {
            Arg::Given(o) => Ok(o),
            Arg::Missing => default(),
        }
    }
}

/// `f"{x}"`.
fn fmt<'py>(x: &Obj<'py>) -> PyResult<Obj<'py>> {
    if x.is_exact_instance_of::<pyo3::types::PyInt>() {
        return Ok(x.str()?.into_any());
    }
    if x.is_exact_instance_of::<PyString>() {
        return Ok(x.clone());
    }
    builtins(x.py())?.getattr("format")?.call1((x,))
}

fn is_conv_err(py: Python<'_>, e: &PyErr) -> bool {
    e.is_instance_of::<PyTypeError>(py) || e.is_instance_of::<PyValueError>(py)
}

fn is_finite<'py>(x: &Obj<'py>) -> PyResult<bool> {
    Ok(x.extract::<f64>()?.is_finite())
}

/// `_format_not_finite(value)`.
fn format_not_finite<'py>(value: &Obj<'py>) -> PyResult<Obj<'py>> {
    let py = value.py();
    if value.extract::<f64>()?.is_nan() {
        return Ok(pystr(py, "NaN"));
    }
    let zero = int_obj(py, 0)?;
    if value.extract::<f64>()?.is_infinite() && value.lt(&zero)? {
        return Ok(pystr(py, "-Inf"));
    }
    if value.extract::<f64>()?.is_infinite() && value.gt(&zero)? {
        return Ok(pystr(py, "+Inf"));
    }
    Ok(pystr(py, ""))
}

fn to_float<'py>(value: &Obj<'py>) -> PyResult<Obj<'py>> {
    if value.is_exact_instance_of::<pyo3::types::PyFloat>() {
        return Ok(value.clone());
    }
    builtins(value.py())?.getattr("float")?.call1((value,))
}

fn to_int<'py>(value: &Obj<'py>) -> PyResult<Obj<'py>> {
    if value.is_exact_instance_of::<pyo3::types::PyInt>() {
        return Ok(value.clone());
    }
    builtins(value.py())?.getattr("int")?.call1((value,))
}

/// Outcome of the shared `try: float(...) / int(...)` preamble.
enum Coerced<'py> {
    Int(Obj<'py>),
    Done(Obj<'py>),
}

/// `if not isfinite(float(v)): return _format_not_finite(float(v)); v = int(v)`
/// with `except (TypeError, ValueError): return str(v)`.
fn coerce_int<'py>(value: &Obj<'py>) -> PyResult<Coerced<'py>> {
    let py = value.py();
    if value.is_exact_instance_of::<pyo3::types::PyInt>() && value.extract::<i64>().is_ok() {
        return Ok(Coerced::Int(value.clone()));
    }
    let attempt = || -> PyResult<Coerced<'py>> {
        if !is_finite(&to_float(value)?)? {
            return Ok(Coerced::Done(format_not_finite(&to_float(value)?)?));
        }
        Ok(Coerced::Int(to_int(value)?))
    };
    match attempt() {
        Err(e) if is_conv_err(py, &e) => Ok(Coerced::Done(value.str()?.into_any())),
        other => other,
    }
}

/// Converts an integer to its ordinal as a string.
#[pyfunction]
#[pyo3(signature = (value, gender = Arg::Missing))]
fn ordinal<'py>(value: Obj<'py>, gender: Arg<'py>) -> PyResult<Obj<'py>> {
    let py = value.py();
    let n = match coerce_int(&value)? {
        Coerced::Done(s) => return Ok(s),
        Coerced::Int(n) => n,
    };
    let male = gender.or(|| Ok(pystr(py, "male")))?.eq(pystr(py, "male"))?;
    let g = if male { "male" } else { "female" };
    let m100: i64 = n.rem(100)?.extract()?;
    let m10: i64 = n.rem(10)?.extract()?;
    let digit = core::ordinal_digit(m100, m10);
    let suffix = translation(py)?.call_method1(
        "pgettext",
        (pystr(py, &format!("{digit} ({g})")), ORD_SUFFIXES[digit]),
    )?;
    let head = fmt(&n)?;
    head.add(fmt(&suffix)?)
}

const ORD_SUFFIXES: [&str; 10] = ["th", "st", "nd", "rd", "th", "th", "th", "th", "th", "th"];
const AP_WORDS: [&str; 10] = [
    "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine",
];

/// Converts an integer to a string containing commas every three digits.
#[pyfunction]
#[pyo3(signature = (value, ndigits = None))]
pub(crate) fn intcomma<'py>(value: Obj<'py>, ndigits: Option<Obj<'py>>) -> PyResult<Obj<'py>> {
    let py = value.py();
    let ts = thousands_sep(py)?;
    let ds = decimal_sep(py)?;
    let mut cur = value.clone();
    let mut attempt = || -> PyResult<Option<Obj<'py>>> {
        if cur.is_instance_of::<PyString>() {
            cur = cur
                .call_method1("replace", (&ts, ""))?
                .call_method1("replace", (&ds, "."))?;
            if !is_finite(&to_float(&cur)?)? {
                return Ok(Some(format_not_finite(&to_float(&cur)?)?));
            }
            if cur.contains(".")? {
                cur = to_float(&cur)?;
            } else {
                cur = to_int(&cur)?;
            }
        } else if !cur.is_instance(&py.get_type::<pyo3::types::PyInt>())? {
            if !is_finite(&to_float(&cur)?)? {
                return Ok(Some(format_not_finite(&to_float(&cur)?)?));
            }
            to_float(&cur)?;
        }
        Ok(None)
    };
    match attempt() {
        Err(e) if is_conv_err(py, &e) => return Ok(cur.str()?.into_any()),
        Err(e) => return Err(e),
        Ok(Some(done)) => return Ok(done),
        Ok(None) => {}
    }
    let b = builtins(py)?;
    let spec: Obj<'py> = match ndigits {
        Some(nd) if !nd.is_none() => {
            let n = fmt(&nd)?;
            pystr(py, ",.").add(n)?.add("f")?
        }
        _ => pystr(py, ","),
    };
    let mut result = b.getattr("format")?.call1((&cur, spec))?;
    if ts.ne(",")? || ds.ne(".")? {
        let table = b
            .getattr("str")?
            .call_method1("maketrans", (",.", ts.add(&ds)?))?;
        result = result.call_method1("translate", (table,))?;
    }
    Ok(result)
}

const HUMAN_POWERS: [&str; 12] = [
    "thousand",
    "million",
    "billion",
    "trillion",
    "quadrillion",
    "quintillion",
    "sextillion",
    "septillion",
    "octillion",
    "nonillion",
    "decillion",
    "googol",
];
const POWER_EXPS: [i64; 12] = [3, 6, 9, 12, 15, 18, 21, 24, 27, 30, 33, 100];

fn pow10<'py>(py: Python<'py>, e: i64) -> PyResult<Obj<'py>> {
    int_obj(py, 10)?.pow(int_obj(py, e)?, py.None())
}

/// Converts a large integer to a friendly text representation.
#[pyfunction]
#[pyo3(signature = (value, format = Arg::Missing))]
fn intword<'py>(value: Obj<'py>, format: Arg<'py>) -> PyResult<Obj<'py>> {
    let py = value.py();
    let format = format.or(|| Ok(pystr(py, "%.1f")))?;
    let mut value = match coerce_int(&value)? {
        Coerced::Done(s) => return Ok(s),
        Coerced::Int(n) => n,
    };
    let zero = int_obj(py, 0)?;
    let neg = if value.lt(&zero)? {
        value = value.mul(int_obj(py, -1)?)?;
        "-"
    } else {
        ""
    };
    let powers: Vec<Obj<'py>> = POWER_EXPS
        .iter()
        .map(|e| pow10(py, *e))
        .collect::<PyResult<_>>()?;
    if value.lt(&powers[0])? {
        return pystr(py, neg).add(fmt(&value)?);
    }
    // bisect_right
    let mut ordinal = 0usize;
    while ordinal < powers.len() && powers[ordinal].le(&value)? {
        ordinal += 1;
    }
    let largest = ordinal == powers.len();
    ordinal -= 1;
    let power = &powers[ordinal];
    let chopped = value.div(power)?;
    let mut rounded = to_float(&format.rem(&chopped)?)?;
    if !largest && rounded.eq(powers[ordinal + 1].floor_div(power)?)? {
        ordinal += 1;
        rounded = 1.0f64.into_pyobject(py)?.into_any();
    }
    let plural = HUMAN_POWERS[ordinal];
    let ceil = to_int(
        &rounded
            .extract::<f64>()?
            .ceil()
            .into_pyobject(py)?
            .into_any(),
    )?;
    let unit = translation(py)?.call_method1("ngettext", (plural, plural, ceil))?;
    let ds = decimal_sep(py)?;
    let number = format.rem(&rounded)?.call_method1("replace", (".", ds))?;
    pystr(py, neg)
        .add(fmt(&number)?)?
        .add(" ")?
        .add(fmt(&unit)?)
}

/// Converts an integer to Associated Press style.
#[pyfunction]
fn apnumber<'py>(value: Obj<'py>) -> PyResult<Obj<'py>> {
    let py = value.py();
    let n = match coerce_int(&value)? {
        Coerced::Done(s) => return Ok(s),
        Coerced::Int(n) => n,
    };
    if n.ge(0)? && n.lt(10)? {
        let i: usize = n.extract()?;
        return translation(py)?.call_method1("gettext", (AP_WORDS[i],));
    }
    Ok(n.str()?.into_any())
}

/// Convert to fractional number.
#[pyfunction]
fn fractional<'py>(value: Obj<'py>) -> PyResult<Obj<'py>> {
    let py = value.py();
    let attempt = || -> PyResult<Result<Obj<'py>, Obj<'py>>> {
        let number = to_float(&value)?;
        if !is_finite(&number)? {
            return Ok(Err(format_not_finite(&number)?));
        }
        Ok(Ok(number))
    };
    let number = match attempt() {
        Err(e) if is_conv_err(py, &e) => return Ok(value.str()?.into_any()),
        Err(e) => return Err(e),
        Ok(Err(done)) => return Ok(done),
        Ok(Ok(n)) => n,
    };
    let whole = to_int(&number)?;
    static FRACTIONS: pyo3::sync::PyOnceLock<Py<PyModule>> = pyo3::sync::PyOnceLock::new();
    let fraction_cls = FRACTIONS
        .get_or_try_init(py, || py.import("fractions").map(Bound::unbind))?
        .bind(py)
        .getattr("Fraction")?;
    let frac = fraction_cls
        .call1((number.sub(&whole)?,))?
        .call_method1("limit_denominator", (1000,))?;
    let num = frac.getattr("numerator")?;
    let den = frac.getattr("denominator")?;
    let f = builtins(py)?.getattr("format")?;
    if den.eq(1)? {
        return f.call1((whole.add(&num)?, ".0f"));
    }
    if !whole.is_truthy()? {
        return f
            .call1((&num, ".0f"))?
            .add("/")?
            .add(f.call1((&den, ".0f"))?);
    }
    let abs_num = builtins(py)?.getattr("abs")?.call1((&num,))?;
    f.call1((&whole, ".0f"))?
        .add(" ")?
        .add(f.call1((abs_num, ".0f"))?)?
        .add("/")?
        .add(f.call1((&den, ".0f"))?)
}

fn scientific_impl<'py>(value: &Obj<'py>, precision: &Obj<'py>) -> PyResult<Obj<'py>> {
    let py = value.py();
    let attempt = || -> PyResult<Result<Obj<'py>, Obj<'py>>> {
        let v = to_float(value)?;
        if !is_finite(&v)? {
            return Ok(Err(format_not_finite(&v)?));
        }
        Ok(Ok(v))
    };
    let v = match attempt() {
        Err(e) if is_conv_err(py, &e) => return Ok(value.str()?.into_any()),
        Err(e) => return Err(e),
        Ok(Err(done)) => return Ok(done),
        Ok(Ok(n)) => n,
    };
    let p = fmt(&to_int(precision)?)?;
    let spec = pystr(py, "{:.").add(p)?.add("e}")?;
    let n = spec.call_method1("format", (&v,))?;
    let parts = n.call_method1("split", ("e",))?;
    if parts.len()? != 2 {
        let msg = if parts.len()? < 2 {
            format!(
                "not enough values to unpack (expected 2, got {})",
                parts.len()?
            )
        } else {
            "too many values to unpack (expected 2)".to_string()
        };
        return Err(PyValueError::new_err(msg));
    }
    let part1 = parts.get_item(0)?;
    let part2 = parts.get_item(1)?;
    let exp = to_int(&part2)?;
    let sup: String = exp
        .str()?
        .to_str()?
        .chars()
        .map(core::superscript)
        .collect();
    part1.add(" x 10")?.add(sup)
}

/// Return number in string scientific notation z.wq x 10ⁿ.
#[pyfunction]
#[pyo3(signature = (value, precision = Arg::Missing))]
fn scientific<'py>(value: Obj<'py>, precision: Arg<'py>) -> PyResult<Obj<'py>> {
    let p = precision.or(|| int_obj(value.py(), 2))?;
    scientific_impl(&value, &p)
}

/// Returns number with the specified format, clamped between floor and ceil.
#[pyfunction]
#[pyo3(signature = (value, format = Arg::Missing, floor = None, ceil = None, floor_token = Arg::Missing, ceil_token = Arg::Missing))]
fn clamp<'py>(
    value: Obj<'py>,
    format: Arg<'py>,
    floor: Option<Obj<'py>>,
    ceil: Option<Obj<'py>>,
    floor_token: Arg<'py>,
    ceil_token: Arg<'py>,
) -> PyResult<Obj<'py>> {
    let py = value.py();
    if value.is_none() {
        return Ok(py.None().into_bound(py));
    }
    if !is_finite(&value)? {
        return format_not_finite(&value);
    }
    let mut value = value;
    let floor = floor.filter(|f| !f.is_none());
    let ceil = ceil.filter(|f| !f.is_none());
    let token: Obj<'py>;
    if floor
        .as_ref()
        .map(|f| value.lt(f))
        .transpose()?
        .unwrap_or(false)
    {
        value = floor.unwrap_or_else(|| value.clone());
        token = floor_token.or(|| Ok(pystr(py, "<")))?;
    } else if ceil
        .as_ref()
        .map(|c| value.gt(c))
        .transpose()?
        .unwrap_or(false)
    {
        value = ceil.unwrap_or_else(|| value.clone());
        token = ceil_token.or(|| Ok(pystr(py, ">")))?;
    } else {
        token = pystr(py, "");
    }
    let format = format.or(|| Ok(pystr(py, "{:}")))?;
    if format.is_instance_of::<PyString>() {
        return token.add(format.call_method1("format", (&value,))?);
    }
    if format.is_callable() {
        return token.add(format.call1((&value,))?);
    }
    Err(PyValueError::new_err(
        "Invalid format. Must be either a valid formatting string, or a function that accepts value and returns a string.",
    ))
}

/// Return a value with a metric SI unit-prefix appended.
#[pyfunction]
#[pyo3(signature = (value, unit = Arg::Missing, precision = Arg::Missing))]
fn metric<'py>(value: Obj<'py>, unit: Arg<'py>, precision: Arg<'py>) -> PyResult<Obj<'py>> {
    let py = value.py();
    let unit = unit.or(|| Ok(pystr(py, "")))?;
    let precision = precision.or(|| int_obj(py, 3))?;
    if !is_finite(&value)? {
        return format_not_finite(&value);
    }
    let b = builtins(py)?;
    let mut exponent: i64 = if value.ne(0)? {
        let a = b.getattr("abs")?.call1((&value,))?;
        let l = a.extract::<f64>()?.log10().floor();
        to_int(&l.into_pyobject(py)?.into_any())?.extract()?
    } else {
        0
    };
    if !(-30..33).contains(&exponent) {
        let p = precision.sub(1)?;
        return scientific_impl(&value, &p)?.add(&unit);
    }
    let old_bucket = exponent.div_euclid(3) * 3;
    let mut value = value.div(pow10(py, old_bucket)?)?;
    let calc_digits = |exp: i64| -> PyResult<Obj<'py>> {
        let t = precision.sub(exp.rem_euclid(3))?.sub(1)?;
        to_int(&b.getattr("max")?.call1((0, t))?)
    };
    let mut digits = calc_digits(exponent)?;
    if exponent < 30 {
        let abs_v = b.getattr("abs")?.call1((&value,))?;
        let rounded = b.getattr("round")?.call1((abs_v, &digits))?;
        if rounded.ge(pow10(py, exponent.rem_euclid(3) + 1)?)? {
            exponent += 1;
            let new_bucket = exponent.div_euclid(3) * 3;
            value = value.div(pow10(py, new_bucket - old_bucket)?)?;
            digits = calc_digits(exponent)?;
        }
    }
    let prefix = core::metric_prefix(exponent)
        .map(|c| c.to_string())
        .unwrap_or_default();
    let spec = pystr(py, ".").add(fmt(&digits)?)?.add("f")?;
    let value_ = b.getattr("format")?.call1((&value, spec))?;
    let specials = PyTuple::new(py, ["°", "′", "″"])?;
    let space = if !(unit.is_truthy()? || !prefix.is_empty()) || specials.contains(&unit)? {
        ""
    } else {
        " "
    };
    fmt(&value_)?
        .add(format!("{space}{prefix}"))?
        .add(fmt(&unit)?)
}

pub fn init(root: &Bound<'_, PyModule>, sub: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = root.py();
    macro_rules! reg {
        ($($f:ident),*) => {$(
            let f = wrap_pyfunction!($f, sub)?;
            f.setattr("__module__", "humanize.number")?;
            sub.add(f.getattr("__name__")?.extract::<String>()?, &f)?;
            root.add(f.getattr("__name__")?.extract::<String>()?, &f)?;
        )*};
    }
    reg!(ordinal, intcomma, intword, apnumber, fractional, scientific, clamp, metric);

    let map = PyDict::new(py);
    let trans = PyDict::new(py);
    for (i, c) in "0123456789-".chars().enumerate() {
        let sup = core::superscript(c).to_string();
        map.set_item(c.to_string(), &sup)?;
        let cp = if i < 10 { c as u32 } else { '-' as u32 };
        trans.set_item(cp, sup)?;
    }
    sub.add("_SUPERSCRIPT_MAP", map)?;
    sub.add("_SUPERSCRIPT_TRANS", trans)?;
    let ord = PyDict::new(py);
    for g in ["male", "female"] {
        let items: Vec<Obj<'_>> = (0..10)
            .map(|d| {
                PyTuple::new(py, [format!("{d} ({g})"), ORD_SUFFIXES[d].to_string()])
                    .map(Bound::into_any)
            })
            .collect::<PyResult<_>>()?;
        ord.set_item(g, PyTuple::new(py, items)?)?;
    }
    sub.add("_ORDINAL_SUFFIXES", ord)?;
    sub.add("_APNUMBER_WORDS", PyTuple::new(py, AP_WORDS)?)?;
    let powers: Vec<Obj<'_>> = POWER_EXPS
        .iter()
        .map(|e| pow10(py, *e))
        .collect::<PyResult<_>>()?;
    sub.add("powers", PyList::new(py, powers)?)?;
    let hp: Vec<Obj<'_>> = HUMAN_POWERS
        .iter()
        .map(|s| PyTuple::new(py, [*s, *s]).map(Bound::into_any))
        .collect::<PyResult<_>>()?;
    sub.add("human_powers", PyTuple::new(py, hp)?)?;
    sub.add("TYPE_CHECKING", false)?;
    Ok(())
}
