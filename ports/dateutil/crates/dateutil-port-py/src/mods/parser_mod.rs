//! Python bindings for the `parser` task: `parser`, `parserinfo`, `parse`, `ParserError`,
//! `UnknownTimezoneWarning` and the private `_timelex` / `_tzparser` machinery.
//!
//! Classes are built with `type(name, bases, ns)` like in `tz_core`, so subclasses and
//! unbound calls behave like the original's plain Python classes. Strings are handled as
//! Rust `String`s; lone surrogates are mapped into a private-use range and back.

use dateutil_port_core::parser::{parse_tz, CharSource, LexState, Lexer, TzAttr, TzParsed};
use pyo3::exceptions::{
    PyAssertionError, PyAttributeError, PyIndexError, PyKeyError, PyStopIteration, PyTypeError,
    PyValueError,
};
use pyo3::prelude::*;
use pyo3::pyclass::CompareOp;
use pyo3::sync::PyOnceLock;
use pyo3::types::{
    PyByteArray, PyBytes, PyCFunction, PyDict, PyInt, PyList, PyString, PyTuple, PyTzInfo,
};

use super::tz_core::{
    bind, bool_obj, enfold, method, method_from, none, opt, string, tz_classes, v, Ns, Obj, Vals,
};

#[path = "parser_docs.rs"]
mod parser_docs;

const MODULE: &str = "dateutil.parser._parser";
const MODULE_DOC: &str = include_str!("parser_doc.txt");

// ---------------------------------------------------------------------------
// Statics
// ---------------------------------------------------------------------------

static LEX_CLASS: PyOnceLock<Py<PyAny>> = PyOnceLock::new();
static INFO_CLASS: PyOnceLock<Py<PyAny>> = PyOnceLock::new();
static PARSER_CLASS: PyOnceLock<Py<PyAny>> = PyOnceLock::new();
static PARSER_ERROR: PyOnceLock<Py<PyAny>> = PyOnceLock::new();
static UNKNOWN_WARNING: PyOnceLock<Py<PyAny>> = PyOnceLock::new();
static TZ_RESULT: PyOnceLock<Py<PyAny>> = PyOnceLock::new();
static TZ_ATTR: PyOnceLock<Py<PyAny>> = PyOnceLock::new();
static DEFAULT_TZPARSER: PyOnceLock<Py<PyAny>> = PyOnceLock::new();
static DEFAULT_PARSER: PyOnceLock<Py<PyAny>> = PyOnceLock::new();

fn cls<'py>(py: Python<'py>, cell: &PyOnceLock<Py<PyAny>>) -> PyResult<Obj<'py>> {
    cell.get(py)
        .map(|c| c.bind(py).clone())
        .ok_or_else(|| PyTypeError::new_err("dateutil.parser is not initialised"))
}

// ---------------------------------------------------------------------------
// Small helpers
// ---------------------------------------------------------------------------

const SURR_BASE: u32 = 0x10_D800;

/// A Python `str` to a Rust `String`; lone surrogates are mapped to private-use characters.
pub(crate) fn rs(o: &Obj<'_>) -> PyResult<String> {
    let s = o.cast::<PyString>()?;
    if let Ok(t) = s.to_str() {
        return Ok(t.to_string());
    }
    let raw = o.call_method1("encode", ("utf-32-le", "surrogatepass"))?;
    let bytes = raw.cast::<PyBytes>()?;
    let mut out = String::new();
    for chunk in bytes.as_bytes().as_chunks::<4>().0 {
        let cp = u32::from_le_bytes(*chunk);
        let cp = if (0xD800..=0xDFFF).contains(&cp) {
            cp - 0xD800 + SURR_BASE
        } else {
            cp
        };
        out.push(char::from_u32(cp).unwrap_or('\u{FFFD}'));
    }
    Ok(out)
}

/// A Rust `String` (as produced by [`rs`]) back to a Python `str`.
pub(crate) fn pys<'py>(py: Python<'py>, s: &str) -> PyResult<Obj<'py>> {
    if !s
        .chars()
        .any(|c| (SURR_BASE..SURR_BASE + 0x800).contains(&(c as u32)))
    {
        return Ok(PyString::new(py, s).into_any());
    }
    let mut raw: Vec<u8> = Vec::new();
    for c in s.chars() {
        let cp = c as u32;
        let cp = if (SURR_BASE..SURR_BASE + 0x800).contains(&cp) {
            cp - SURR_BASE + 0xD800
        } else {
            cp
        };
        raw.extend_from_slice(&cp.to_le_bytes());
    }
    PyBytes::new(py, &raw).call_method1("decode", ("utf-32-le", "surrogatepass"))
}

fn int_obj<'py>(py: Python<'py>, n: i64) -> Obj<'py> {
    PyInt::new(py, n).into_any()
}

fn builtin<'py>(py: Python<'py>, name: &str) -> PyResult<Obj<'py>> {
    py.import("builtins")?.getattr(name)
}

/// `int(s)` for a string.
fn int_of_str<'py>(py: Python<'py>, s: &str) -> PyResult<Obj<'py>> {
    builtin(py, "int")?.call1((pys(py, s)?,))
}

/// `int(o)`.
fn int_of<'py>(o: &Obj<'py>) -> PyResult<Obj<'py>> {
    builtin(o.py(), "int")?.call1((o,))
}

fn cmp_i(a: &Obj<'_>, op: CompareOp, n: i64) -> PyResult<bool> {
    a.rich_compare(n, op)?.is_truthy()
}

fn eq_i(a: &Obj<'_>, n: i64) -> PyResult<bool> {
    cmp_i(a, CompareOp::Eq, n)
}

fn is_py_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r' | 0x1c..=0x1f)
}

/// `str.isalpha` / `isdigit` / `isspace` with CPython's Unicode rules.
fn str_pred(py: Python<'_>, s: &str, name: &str) -> PyResult<bool> {
    if s.is_empty() {
        return Ok(false);
    }
    if s.is_ascii() {
        let b = s.as_bytes();
        return Ok(match name {
            "isalpha" => b.iter().all(u8::is_ascii_alphabetic),
            "isdigit" => b.iter().all(u8::is_ascii_digit),
            "isspace" => b.iter().all(|c| is_py_space(*c)),
            _ => false,
        });
    }
    pys(py, s)?.call_method0(name)?.is_truthy()
}

fn char_count(s: &str) -> usize {
    s.chars().count()
}

fn prefix(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

fn suffix(s: &str, n: usize) -> String {
    s.chars().skip(n).collect()
}

fn tok(l: &[String], i: usize) -> PyResult<&String> {
    l.get(i)
        .ok_or_else(|| PyIndexError::new_err("list index out of range"))
}

fn value_err<T>(msg: impl Into<String>) -> PyResult<T> {
    Err(PyValueError::new_err(msg.into()))
}

fn getattr_opt<'py>(o: &Obj<'py>, name: &str) -> PyResult<Option<Obj<'py>>> {
    match o.getattr(name) {
        Ok(v) => Ok(Some(v)),
        Err(e) if e.is_instance_of::<PyAttributeError>(o.py()) => Ok(None),
        Err(e) => Err(e),
    }
}

fn type_name(o: &Obj<'_>) -> String {
    o.get_type()
        .name()
        .map(|n| n.to_string())
        .unwrap_or_default()
}

fn opt_obj<'py>(py: Python<'py>, a: Vals<'_, 'py>, i: usize) -> Obj<'py> {
    opt(a, i).cloned().unwrap_or_else(|| none(py))
}

// ---------------------------------------------------------------------------
// StringIO stand-in and _timelex
// ---------------------------------------------------------------------------

/// What `StringIO(str)` provides to the lexer: `read(n)`.
#[pyclass(name = "StringIO", module = "_io")]
struct StrStream {
    chars: Vec<char>,
    pos: usize,
}

#[pymethods]
impl StrStream {
    #[pyo3(signature = (size=None))]
    fn read(&mut self, size: Option<i64>) -> String {
        let rest = self.chars.len().saturating_sub(self.pos);
        let n = match size {
            Some(n) if n >= 0 => usize::try_from(n).unwrap_or(usize::MAX).min(rest),
            _ => rest,
        };
        let out: String = self.chars.iter().skip(self.pos).take(n).copied().collect();
        self.pos += n;
        out
    }
}

struct PySource<'a, 'py> {
    slf: &'a Obj<'py>,
    stream: Obj<'py>,
    /// `type(self)` is `_timelex` itself, so the default predicates apply.
    plain: bool,
}

impl PySource<'_, '_> {
    fn call_pred(&self, name: &str, c: &str) -> PyResult<bool> {
        let py = self.slf.py();
        if self.plain {
            let method = match name {
                "isword" => "isalpha",
                "isnum" => "isdigit",
                _ => "isspace",
            };
            return str_pred(py, c, method);
        }
        self.slf.call_method1(name, (pys(py, c)?,))?.is_truthy()
    }
}

impl CharSource for PySource<'_, '_> {
    type Err = PyErr;

    fn read1(&mut self) -> PyResult<String> {
        if let Ok(s) = self.stream.cast::<StrStream>() {
            return Ok(s.borrow_mut().read(Some(1)));
        }
        let r = self.stream.call_method1("read", (1,))?;
        if r.is_instance_of::<PyString>() {
            rs(&r)
        } else {
            Err(PyTypeError::new_err("read() did not return a str"))
        }
    }

    fn isword(&mut self, c: &str) -> PyResult<bool> {
        self.call_pred("isword", c)
    }

    fn isnum(&mut self, c: &str) -> PyResult<bool> {
        self.call_pred("isnum", c)
    }

    fn isspace(&mut self, c: &str) -> PyResult<bool> {
        self.call_pred("isspace", c)
    }
}

fn timelex_init<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let (slf, instream) = (v(a, 0)?, v(a, 1)?.clone());
    let mut instream = instream;
    if instream.is_instance_of::<PyBytes>() || instream.is_instance_of::<PyByteArray>() {
        instream = instream.call_method0("decode")?;
    }
    if instream.is_instance_of::<PyString>() {
        let s = rs(&instream)?;
        instream = Bound::new(
            py,
            StrStream {
                chars: s.chars().collect(),
                pos: 0,
            },
        )?
        .into_any();
    } else if getattr_opt(&instream, "read")?.is_none_or(|r| r.is_none()) {
        return Err(PyTypeError::new_err(format!(
            "Parser must be a string or character stream, not {}",
            instream.getattr("__class__")?.getattr("__name__")?
        )));
    }
    slf.setattr("instream", instream)?;
    slf.setattr("charstack", PyList::empty(py))?;
    slf.setattr("tokenstack", PyList::empty(py))?;
    slf.setattr("eof", false)?;
    Ok(none(py))
}

fn str_list(o: &Obj<'_>) -> PyResult<Vec<String>> {
    o.try_iter()?.map(|x| rs(&x?)).collect()
}

fn to_py_list<'py>(py: Python<'py>, items: &[String]) -> PyResult<Obj<'py>> {
    let l = PyList::empty(py);
    for i in items {
        l.append(pys(py, i)?)?;
    }
    Ok(l.into_any())
}

fn timelex_get_token<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    let mut lexer = Lexer {
        state: LexState {
            charstack: str_list(&slf.getattr("charstack")?)?,
            tokenstack: str_list(&slf.getattr("tokenstack")?)?,
            eof: slf.getattr("eof")?.is_truthy()?,
        },
    };
    let plain = slf.get_type().as_any().is(&cls(py, &LEX_CLASS)?);
    let mut src = PySource {
        slf,
        stream: slf.getattr("instream")?,
        plain,
    };
    let result = lexer.get_token(&mut src);
    slf.setattr("charstack", to_py_list(py, &lexer.state.charstack)?)?;
    slf.setattr("tokenstack", to_py_list(py, &lexer.state.tokenstack)?)?;
    slf.setattr("eof", lexer.state.eof)?;
    match result? {
        Some(t) => pys(py, &t),
        None => Ok(none(py)),
    }
}

fn timelex_iter<'py>(_py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    Ok(v(a, 0)?.clone())
}

fn timelex_next<'py>(_py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let t = v(a, 0)?.call_method0("get_token")?;
    if t.is_none() {
        return Err(PyStopIteration::new_err(()));
    }
    Ok(t)
}

fn timelex_split<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let (c, s) = (v(a, 0)?, v(a, 1)?);
    builtin(py, "list")?.call1((c.call1((s,))?,))
}

fn timelex_pred<'py>(a: Vals<'_, 'py>, name: &str) -> PyResult<Obj<'py>> {
    let c = v(a, 1)?;
    c.call_method0(name)
}

fn timelex_isword<'py>(_py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    timelex_pred(a, "isalpha")
}

fn timelex_isnum<'py>(_py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    timelex_pred(a, "isdigit")
}

fn timelex_isspace<'py>(_py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    timelex_pred(a, "isspace")
}

fn classmethod<'py>(py: Python<'py>, f: Obj<'py>) -> PyResult<Obj<'py>> {
    builtin(py, "classmethod")?.call1((f,))
}

fn build_timelex<'py>(py: Python<'py>) -> PyResult<Obj<'py>> {
    let ns = Ns::new(py, MODULE, "")?;
    ns.set("__doc__", py.None())?;
    ns.method(
        "__init__",
        "_timelex.__init__",
        &["self", "instream"],
        2,
        timelex_init,
    )?;
    ns.method(
        "get_token",
        "_timelex.get_token",
        &["self"],
        1,
        timelex_get_token,
    )?;
    ns.method("__iter__", "_timelex.__iter__", &["self"], 1, timelex_iter)?;
    ns.method("__next__", "_timelex.__next__", &["self"], 1, timelex_next)?;
    for (name, qual, body) in [
        (
            "isword",
            "_timelex.isword",
            timelex_isword as super::tz_core::Body,
        ),
        ("isnum", "_timelex.isnum", timelex_isnum),
        ("isspace", "_timelex.isspace", timelex_isspace),
    ] {
        let f = method(py, qual, &["cls", "nextchar"], 2, body)?;
        ns.set(name, classmethod(py, f)?)?;
    }
    let f = method(py, "_timelex.split", &["cls", "s"], 2, timelex_split)?;
    ns.set("split", classmethod(py, f)?)?;
    ns.build("_timelex", &[], None)
}

// ---------------------------------------------------------------------------
// parserinfo
// ---------------------------------------------------------------------------

fn str_list_obj<'py>(py: Python<'py>, items: &[&str]) -> PyResult<Obj<'py>> {
    Ok(PyList::new(py, items)?.into_any())
}

fn tuple_list<'py>(py: Python<'py>, items: &[&[&str]]) -> PyResult<Obj<'py>> {
    let l = PyList::empty(py);
    for t in items {
        l.append(PyTuple::new(py, t.iter().copied())?)?;
    }
    Ok(l.into_any())
}

fn now_year(py: Python<'_>) -> PyResult<i64> {
    py.import("datetime")?
        .getattr("datetime")?
        .call_method0("now")?
        .getattr("year")?
        .extract()
}

fn info_init<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    for (attr, src) in [
        ("_jump", "JUMP"),
        ("_weekdays", "WEEKDAYS"),
        ("_months", "MONTHS"),
        ("_hms", "HMS"),
        ("_ampm", "AMPM"),
        ("_utczone", "UTCZONE"),
        ("_pertain", "PERTAIN"),
    ] {
        let conv = slf.call_method1("_convert", (slf.getattr(src)?,))?;
        slf.setattr(attr, conv)?;
    }
    let fals = bool_obj(py, false);
    slf.setattr("dayfirst", opt(a, 1).unwrap_or(&fals))?;
    slf.setattr("yearfirst", opt(a, 2).unwrap_or(&fals))?;
    let year = now_year(py)?;
    slf.setattr("_year", year)?;
    slf.setattr("_century", year.div_euclid(100) * 100)?;
    Ok(none(py))
}

fn info_convert<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let lst = v(a, 1)?;
    let dct = PyDict::new(py);
    for (i, item) in lst.try_iter()?.enumerate() {
        let item = item?;
        if item.is_instance_of::<PyTuple>() {
            for w in item.try_iter()? {
                dct.set_item(w?.call_method0("lower")?, i)?;
            }
        } else {
            dct.set_item(item.call_method0("lower")?, i)?;
        }
    }
    Ok(dct.into_any())
}

fn info_contains<'py>(a: Vals<'_, 'py>, attr: &str) -> PyResult<Obj<'py>> {
    let (slf, name) = (v(a, 0)?, v(a, 1)?);
    let key = name.call_method0("lower")?;
    let yes = slf.getattr(attr)?.contains(key)?;
    Ok(bool_obj(slf.py(), yes))
}

fn info_lookup<'py>(slf: &Obj<'py>, attr: &str, name: &Obj<'py>) -> PyResult<Option<Obj<'py>>> {
    let key = name.call_method0("lower")?;
    match slf.getattr(attr)?.get_item(key) {
        Ok(v) => Ok(Some(v)),
        Err(e) if e.is_instance_of::<PyKeyError>(slf.py()) => Ok(None),
        Err(e) => Err(e),
    }
}

fn info_jump<'py>(_py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    info_contains(a, "_jump")
}

fn info_weekday<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    Ok(info_lookup(v(a, 0)?, "_weekdays", v(a, 1)?)?.unwrap_or_else(|| none(py)))
}

fn info_month<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    match info_lookup(v(a, 0)?, "_months", v(a, 1)?)? {
        Some(m) => m.add(1),
        None => Ok(none(py)),
    }
}

fn info_hms<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    Ok(info_lookup(v(a, 0)?, "_hms", v(a, 1)?)?.unwrap_or_else(|| none(py)))
}

fn info_ampm<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    Ok(info_lookup(v(a, 0)?, "_ampm", v(a, 1)?)?.unwrap_or_else(|| none(py)))
}

fn info_pertain<'py>(_py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    info_contains(a, "_pertain")
}

fn info_utczone<'py>(_py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    info_contains(a, "_utczone")
}

fn info_tzoffset<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let (slf, name) = (v(a, 0)?, v(a, 1)?);
    if slf.getattr("_utczone")?.contains(name)? {
        return Ok(int_obj(py, 0));
    }
    slf.getattr("TZOFFSET")?.call_method1("get", (name,))
}

fn info_convertyear<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let (slf, year) = (v(a, 0)?, v(a, 1)?);
    let spec = match opt(a, 2) {
        Some(s) => s.is_truthy()?,
        None => false,
    };
    if !cmp_i(year, CompareOp::Ge, 0)? {
        return Err(PyAssertionError::new_err(()));
    }
    let mut year = year.clone();
    if cmp_i(&year, CompareOp::Lt, 100)? && !spec {
        year = year.add(slf.getattr("_century")?)?;
        let cur = slf.getattr("_year")?;
        if year
            .rich_compare(cur.add(50)?, CompareOp::Ge)?
            .is_truthy()?
        {
            year = year.sub(100)?;
        } else if year
            .rich_compare(cur.sub(50)?, CompareOp::Lt)?
            .is_truthy()?
        {
            year = year.add(100)?;
        }
    }
    let _ = py;
    Ok(year)
}

fn info_validate<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let (slf, res) = (v(a, 0)?, v(a, 1)?);
    let year = res.getattr("year")?;
    if !year.is_none() {
        let y = slf.call_method1("convertyear", (year, res.getattr("century_specified")?))?;
        res.setattr("year", y)?;
    }
    let tzoffset = res.getattr("tzoffset")?;
    let tzname = res.getattr("tzname")?;
    let zero_utc = eq_i(&tzoffset, 0)? && !tzname.is_truthy()?;
    let is_z = tzname.eq("Z")? || tzname.eq("z")?;
    if zero_utc || is_z {
        res.setattr("tzname", "UTC")?;
        res.setattr("tzoffset", 0)?;
    } else if !eq_i(&tzoffset, 0)?
        && tzname.is_truthy()?
        && slf.call_method1("utczone", (tzname,))?.is_truthy()?
    {
        res.setattr("tzoffset", 0)?;
    }
    Ok(bool_obj(py, true))
}

fn build_parserinfo<'py>(py: Python<'py>) -> PyResult<Obj<'py>> {
    let ns = Ns::new(py, MODULE, parser_docs::PARSERINFO_DOC)?;
    ns.set(
        "JUMP",
        str_list_obj(
            py,
            &[
                " ", ".", ",", ";", "-", "/", "'", "at", "on", "and", "ad", "m", "t", "of", "st",
                "nd", "rd", "th",
            ],
        )?,
    )?;
    ns.set(
        "WEEKDAYS",
        tuple_list(
            py,
            &[
                &["Mon", "Monday"],
                &["Tue", "Tuesday"],
                &["Wed", "Wednesday"],
                &["Thu", "Thursday"],
                &["Fri", "Friday"],
                &["Sat", "Saturday"],
                &["Sun", "Sunday"],
            ],
        )?,
    )?;
    ns.set(
        "MONTHS",
        tuple_list(
            py,
            &[
                &["Jan", "January"],
                &["Feb", "February"],
                &["Mar", "March"],
                &["Apr", "April"],
                &["May", "May"],
                &["Jun", "June"],
                &["Jul", "July"],
                &["Aug", "August"],
                &["Sep", "Sept", "September"],
                &["Oct", "October"],
                &["Nov", "November"],
                &["Dec", "December"],
            ],
        )?,
    )?;
    ns.set(
        "HMS",
        tuple_list(
            py,
            &[
                &["h", "hour", "hours"],
                &["m", "minute", "minutes"],
                &["s", "second", "seconds"],
            ],
        )?,
    )?;
    ns.set("AMPM", tuple_list(py, &[&["am", "a"], &["pm", "p"]])?)?;
    ns.set("UTCZONE", str_list_obj(py, &["UTC", "GMT", "Z", "z"])?)?;
    ns.set("PERTAIN", str_list_obj(py, &["of"])?)?;
    ns.set("TZOFFSET", PyDict::new(py))?;
    ns.method(
        "__init__",
        "parserinfo.__init__",
        &["self", "dayfirst", "yearfirst"],
        1,
        info_init,
    )?;
    ns.method(
        "_convert",
        "parserinfo._convert",
        &["self", "lst"],
        2,
        info_convert,
    )?;
    const SN: &[&str] = &["self", "name"];
    ns.method("jump", "parserinfo.jump", SN, 2, info_jump)?;
    ns.method("weekday", "parserinfo.weekday", SN, 2, info_weekday)?;
    ns.method("month", "parserinfo.month", SN, 2, info_month)?;
    ns.method("hms", "parserinfo.hms", SN, 2, info_hms)?;
    ns.method("ampm", "parserinfo.ampm", SN, 2, info_ampm)?;
    ns.method("pertain", "parserinfo.pertain", SN, 2, info_pertain)?;
    ns.method("utczone", "parserinfo.utczone", SN, 2, info_utczone)?;
    ns.method("tzoffset", "parserinfo.tzoffset", SN, 2, info_tzoffset)?;
    ns.method(
        "convertyear",
        "parserinfo.convertyear",
        &["self", "year", "century_specified"],
        2,
        info_convertyear,
    )?;
    ns.method(
        "validate",
        "parserinfo.validate",
        &["self", "res"],
        2,
        info_validate,
    )?;
    ns.build("parserinfo", &[], None)
}

// ---------------------------------------------------------------------------
// Result objects
// ---------------------------------------------------------------------------

fn resbase_init<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    for attr in slot_names(slf)? {
        slf.setattr(attr, py.None())?;
    }
    Ok(none(py))
}

fn slot_names(slf: &Obj<'_>) -> PyResult<Vec<String>> {
    slf.getattr("__slots__")?
        .try_iter()?
        .map(|x| x?.extract::<String>())
        .collect()
}

fn resbase_repr_inner<'py>(slf: &Obj<'py>, classname: &Obj<'py>) -> PyResult<Obj<'py>> {
    let py = slf.py();
    let mut parts: Vec<String> = Vec::new();
    for attr in slot_names(slf)? {
        let value = slf.getattr(attr.as_str())?;
        if !value.is_none() {
            parts.push(format!("{}={}", attr, value.repr()?));
        }
    }
    Ok(string(
        py,
        &format!("{}({})", classname.str()?, parts.join(", ")),
    ))
}

fn resbase_repr_method<'py>(_py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    resbase_repr_inner(v(a, 0)?, v(a, 1)?)
}

fn resbase_len<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    let mut n = 0i64;
    for attr in slot_names(slf)? {
        if !slf.getattr(attr.as_str())?.is_none() {
            n += 1;
        }
    }
    Ok(int_obj(py, n))
}

fn resbase_repr<'py>(_py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    resbase_repr_inner(slf, &slf.getattr("__class__")?.getattr("__name__")?)
}

fn build_resbase<'py>(py: Python<'py>) -> PyResult<Obj<'py>> {
    let ns = Ns::new(py, MODULE, "")?;
    ns.set("__doc__", py.None())?;
    ns.method(
        "__init__",
        "_resultbase.__init__",
        &["self"],
        1,
        resbase_init,
    )?;
    ns.method(
        "_repr",
        "_resultbase._repr",
        &["self", "classname"],
        2,
        resbase_repr_method,
    )?;
    ns.method("__len__", "_resultbase.__len__", &["self"], 1, resbase_len)?;
    ns.method(
        "__repr__",
        "_resultbase.__repr__",
        &["self"],
        1,
        resbase_repr,
    )?;
    ns.build("_resultbase", &[], None)
}

fn build_slotted<'py>(
    py: Python<'py>,
    name: &str,
    qual_module: &str,
    base: &Obj<'py>,
    slots: &[&str],
    ns_extra: impl FnOnce(&Ns<'py>) -> PyResult<()>,
) -> PyResult<Obj<'py>> {
    let ns = Ns::new(py, qual_module, "")?;
    ns.set("__doc__", py.None())?;
    ns.set("__slots__", PyList::new(py, slots)?)?;
    ns_extra(&ns)?;
    ns.build(name, std::slice::from_ref(base), None)
}

// ---------------------------------------------------------------------------
// _ymd
// ---------------------------------------------------------------------------

/// `calendar.monthrange(year, month)[1]`.
fn month_days(year: &Obj<'_>, month: &Obj<'_>) -> PyResult<i64> {
    let ok = cmp_i(month, CompareOp::Ge, 1)? && cmp_i(month, CompareOp::Le, 12)?;
    if !ok {
        return Err(super::relativedelta::illegal_month_error(
            month.py(),
            month,
        )?);
    }
    let m: i64 = month.extract()?;
    let r: i64 = year.rem(400)?.extract()?;
    let leap = r % 4 == 0 && (r % 100 != 0 || r == 0);
    let days = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => 28 + i64::from(leap),
    };
    Ok(days)
}

enum Val<'a, 'py> {
    Str(&'a str),
    Num(&'a Obj<'py>),
}

#[derive(Default)]
struct Ymd<'py> {
    vals: Vec<Obj<'py>>,
    century_specified: bool,
    dstridx: Option<usize>,
    mstridx: Option<usize>,
    ystridx: Option<usize>,
}

type Triple<'py> = (Option<Obj<'py>>, Option<Obj<'py>>, Option<Obj<'py>>);

impl<'py> Ymd<'py> {
    fn at(&self, i: i64) -> PyResult<&Obj<'py>> {
        let n = i64::try_from(self.vals.len()).unwrap_or(0);
        let j = if i < 0 { i + n } else { i };
        usize::try_from(j)
            .ok()
            .and_then(|j| self.vals.get(j))
            .ok_or_else(|| PyIndexError::new_err("list index out of range"))
    }

    fn at_u(&self, i: usize) -> PyResult<&Obj<'py>> {
        self.at(i64::try_from(i).unwrap_or(i64::MAX))
    }

    fn could_be_day(&self, value: &Obj<'py>) -> PyResult<bool> {
        let upper = if self.dstridx.is_some() {
            return Ok(false);
        } else if let Some(m) = self.mstridx {
            let month = self.at_u(m)?;
            if !cmp_i(value, CompareOp::Ge, 1)? {
                return Ok(false);
            }
            let year = match self.ystridx {
                None => int_obj(value.py(), 2000),
                Some(y) => self.at_u(y)?.clone(),
            };
            int_obj(value.py(), month_days(&year, month)?)
        } else {
            if !cmp_i(value, CompareOp::Ge, 1)? {
                return Ok(false);
            }
            int_obj(value.py(), 31)
        };
        value.rich_compare(upper, CompareOp::Le)?.is_truthy()
    }

    fn append(&mut self, py: Python<'py>, val: Val<'_, 'py>, label: Option<char>) -> PyResult<()> {
        let mut label = label;
        let century = match &val {
            Val::Str(s) => str_pred(py, s, "isdigit")? && char_count(s) > 2,
            Val::Num(o) => cmp_i(o, CompareOp::Gt, 100)?,
        };
        if century {
            self.century_specified = true;
            if !matches!(label, None | Some('Y')) {
                return value_err(label.map(String::from).unwrap_or_default());
            }
            label = Some('Y');
        }
        let iv = match val {
            Val::Str(s) => int_of_str(py, s)?,
            Val::Num(o) => int_of(o)?,
        };
        self.vals.push(iv);
        let idx = self.vals.len() - 1;
        match label {
            Some('M') => {
                if self.mstridx.is_some() {
                    return value_err("Month is already set");
                }
                self.mstridx = Some(idx);
            }
            Some('D') => {
                if self.dstridx.is_some() {
                    return value_err("Day is already set");
                }
                self.dstridx = Some(idx);
            }
            Some('Y') => {
                if self.ystridx.is_some() {
                    return value_err("Year is already set");
                }
                self.ystridx = Some(idx);
            }
            _ => {}
        }
        Ok(())
    }

    fn resolve_from_stridxs(
        &self,
        y: Option<usize>,
        m: Option<usize>,
        d: Option<usize>,
    ) -> PyResult<Triple<'py>> {
        let mut ids = [y, m, d];
        let present = ids.iter().flatten().count();
        if self.vals.len() == 3 && present == 2 {
            let missing: Vec<usize> = (0..3).filter(|x| !ids.contains(&Some(*x))).collect();
            let slot = ids.iter().position(Option::is_none);
            match (slot, missing.first()) {
                (Some(s), Some(&val)) if missing.len() == 1 => {
                    if let Some(e) = ids.get_mut(s) {
                        *e = Some(val);
                    }
                }
                _ => return Err(PyAssertionError::new_err(())),
            }
        }
        if self.vals.len() != ids.iter().flatten().count() {
            return Err(PyAssertionError::new_err(()));
        }
        let get = |i: Option<usize>| -> PyResult<Option<Obj<'py>>> {
            i.map(|i| self.at_u(i).cloned()).transpose()
        };
        Ok((get(ids[0])?, get(ids[1])?, get(ids[2])?))
    }

    fn resolve(&self, yearfirst: bool, dayfirst: bool) -> PyResult<Triple<'py>> {
        let len_ymd = self.vals.len();
        let n_strids = [self.ystridx, self.mstridx, self.dstridx]
            .iter()
            .flatten()
            .count();
        if (len_ymd == n_strids && n_strids > 0) || (len_ymd == 3 && n_strids == 2) {
            return self.resolve_from_stridxs(self.ystridx, self.mstridx, self.dstridx);
        }
        let mstridx = self.mstridx;
        let (mut year, mut month, mut day): Triple<'py> = (None, None, None);
        let gt = |i: i64, n: i64| -> PyResult<bool> { cmp_i(self.at(i)?, CompareOp::Gt, n) };
        let le = |i: i64, n: i64| -> PyResult<bool> { cmp_i(self.at(i)?, CompareOp::Le, n) };
        let g = |i: i64| -> PyResult<Option<Obj<'py>>> { Ok(Some(self.at(i)?.clone())) };
        if len_ymd > 3 {
            return value_err("More than three YMD values");
        } else if len_ymd == 1 || (mstridx.is_some() && len_ymd == 2) {
            let other;
            if let Some(m) = mstridx {
                let mi = i64::try_from(m).unwrap_or(0);
                month = g(mi)?;
                other = self.at(mi - 1)?.clone();
            } else {
                other = self.at(0)?.clone();
            }
            if len_ymd > 1 || mstridx.is_none() {
                if cmp_i(&other, CompareOp::Gt, 31)? {
                    year = Some(other);
                } else {
                    day = Some(other);
                }
            }
        } else if len_ymd == 2 {
            if gt(0, 31)? {
                year = g(0)?;
                month = g(1)?;
            } else if gt(1, 31)? {
                month = g(0)?;
                year = g(1)?;
            } else if dayfirst && le(1, 12)? {
                day = g(0)?;
                month = g(1)?;
            } else {
                month = g(0)?;
                day = g(1)?;
            }
        } else if len_ymd == 3 {
            match mstridx {
                Some(0) => {
                    if gt(1, 31)? {
                        month = g(0)?;
                        year = g(1)?;
                        day = g(2)?;
                    } else {
                        month = g(0)?;
                        day = g(1)?;
                        year = g(2)?;
                    }
                }
                Some(1) => {
                    if gt(0, 31)? || (yearfirst && le(2, 31)?) {
                        year = g(0)?;
                        month = g(1)?;
                        day = g(2)?;
                    } else {
                        day = g(0)?;
                        month = g(1)?;
                        year = g(2)?;
                    }
                }
                Some(2) => {
                    if gt(1, 31)? {
                        day = g(0)?;
                        year = g(1)?;
                        month = g(2)?;
                    } else {
                        year = g(0)?;
                        day = g(1)?;
                        month = g(2)?;
                    }
                }
                _ => {
                    if gt(0, 31)?
                        || self.ystridx == Some(0)
                        || (yearfirst && le(1, 12)? && le(2, 31)?)
                    {
                        if dayfirst && le(2, 12)? {
                            year = g(0)?;
                            day = g(1)?;
                            month = g(2)?;
                        } else {
                            year = g(0)?;
                            month = g(1)?;
                            day = g(2)?;
                        }
                    } else if gt(0, 12)? || (dayfirst && le(1, 12)?) {
                        day = g(0)?;
                        month = g(1)?;
                        year = g(2)?;
                    } else {
                        month = g(0)?;
                        day = g(1)?;
                        year = g(2)?;
                    }
                }
            }
        }
        Ok((year, month, day))
    }
}

// ---------------------------------------------------------------------------
// _ymd as a Python class (a `list` subclass), for `dateutil.parser._parser._ymd`
// ---------------------------------------------------------------------------

fn ymd_load<'py>(slf: &Obj<'py>) -> PyResult<Ymd<'py>> {
    let idx = |name: &str| -> PyResult<Option<usize>> {
        let o = slf.getattr(name)?;
        if o.is_none() {
            Ok(None)
        } else {
            Ok(Some(o.extract()?))
        }
    };
    Ok(Ymd {
        vals: slf.try_iter()?.collect::<PyResult<Vec<_>>>()?,
        century_specified: slf.getattr("century_specified")?.is_truthy()?,
        dstridx: idx("dstridx")?,
        mstridx: idx("mstridx")?,
        ystridx: idx("ystridx")?,
    })
}

fn ymd_init<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    let mut args: Vec<Obj<'py>> = vec![slf.clone()];
    args.extend(opt(a, 1).cloned());
    py.get_type::<pyo3::types::PyList>()
        .getattr("__init__")?
        .call1(PyTuple::new(py, args)?)?;
    slf.setattr("century_specified", false)?;
    slf.setattr("dstridx", py.None())?;
    slf.setattr("mstridx", py.None())?;
    slf.setattr("ystridx", py.None())?;
    Ok(none(py))
}

fn ymd_has<'py>(a: Vals<'_, 'py>, name: &str) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    Ok(bool_obj(slf.py(), !slf.getattr(name)?.is_none()))
}

fn ymd_has_year<'py>(_py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    ymd_has(a, "ystridx")
}

fn ymd_has_month<'py>(_py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    ymd_has(a, "mstridx")
}

fn ymd_has_day<'py>(_py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    ymd_has(a, "dstridx")
}

fn ymd_could_be_day<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let y = ymd_load(v(a, 0)?)?;
    Ok(bool_obj(py, y.could_be_day(v(a, 1)?)?))
}

fn ymd_append<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    let val = v(a, 1)?;
    let label: Option<char> = match opt(a, 2) {
        Some(l) if !l.is_none() => l.extract::<String>().ok().and_then(|s| s.chars().next()),
        _ => None,
    };
    let mut y = ymd_load(slf)?;
    let has_len = val.hasattr("__len__")?;
    if has_len {
        // `val.isdigit() and len(val) > 2`, on whatever `val` is.
        let digit = val.call_method0("isdigit")?.is_truthy()? && val.len()? > 2;
        if digit {
            y.century_specified = true;
            if !matches!(label, None | Some('Y')) {
                return Err(PyValueError::new_err(
                    opt(a, 2)
                        .map(|l| l.str().map(|s| s.to_string()))
                        .transpose()?
                        .unwrap_or_default(),
                ));
            }
        }
        let iv = int_of(val)?;
        finish_append(py, slf, &mut y, iv, if digit { Some('Y') } else { label })?;
    } else {
        let century = cmp_i(val, CompareOp::Gt, 100)?;
        if century {
            y.century_specified = true;
            if !matches!(label, None | Some('Y')) {
                return Err(PyValueError::new_err(
                    opt(a, 2)
                        .map(|l| l.str().map(|s| s.to_string()))
                        .transpose()?
                        .unwrap_or_default(),
                ));
            }
        }
        let iv = int_of(val)?;
        finish_append(py, slf, &mut y, iv, if century { Some('Y') } else { label })?;
    }
    Ok(none(py))
}

fn finish_append<'py>(
    py: Python<'py>,
    slf: &Obj<'py>,
    y: &mut Ymd<'py>,
    iv: Obj<'py>,
    label: Option<char>,
) -> PyResult<()> {
    let _ = py;
    slf.setattr("century_specified", y.century_specified)?;
    py_list_append(slf, &iv)?;
    let idx = slf.len()? - 1;
    let (attr, msg) = match label {
        Some('M') => ("mstridx", "Month is already set"),
        Some('D') => ("dstridx", "Day is already set"),
        Some('Y') => ("ystridx", "Year is already set"),
        _ => return Ok(()),
    };
    if !slf.getattr(attr)?.is_none() {
        return value_err(msg);
    }
    slf.setattr(attr, idx)
}

fn py_list_append<'py>(slf: &Obj<'py>, item: &Obj<'py>) -> PyResult<()> {
    slf.py()
        .get_type::<pyo3::types::PyList>()
        .getattr("append")?
        .call1((slf, item))?;
    Ok(())
}

fn ymd_resolve_from_stridxs<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    let strids = v(a, 1)?.cast::<PyDict>()?.clone();
    let get = |k: &str| -> PyResult<Option<usize>> {
        strids.get_item(k)?.map(|o| o.extract()).transpose()
    };
    let y = ymd_load(slf)?;
    let (r, m, d) = y.resolve_from_stridxs(get("y")?, get("m")?, get("d")?)?;
    let o = |x: Option<Obj<'py>>| x.unwrap_or_else(|| none(py));
    Ok(PyTuple::new(py, [o(r), o(m), o(d)])?.into_any())
}

fn ymd_resolve_ymd<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let y = ymd_load(v(a, 0)?)?;
    let (r, m, d) = y.resolve(v(a, 1)?.is_truthy()?, v(a, 2)?.is_truthy()?)?;
    let o = |x: Option<Obj<'py>>| x.unwrap_or_else(|| none(py));
    Ok(PyTuple::new(py, [o(r), o(m), o(d)])?.into_any())
}

fn build_ymd<'py>(py: Python<'py>) -> PyResult<Obj<'py>> {
    let ns = Ns::new(py, MODULE, "")?;
    ns.set("__doc__", py.None())?;
    ns.method("__init__", "_ymd.__init__", &["self", "args"], 1, ymd_init)?;
    ns.property("has_year", "_ymd.has_year", ymd_has_year)?;
    ns.property("has_month", "_ymd.has_month", ymd_has_month)?;
    ns.property("has_day", "_ymd.has_day", ymd_has_day)?;
    ns.method(
        "could_be_day",
        "_ymd.could_be_day",
        &["self", "value"],
        2,
        ymd_could_be_day,
    )?;
    ns.method(
        "append",
        "_ymd.append",
        &["self", "val", "label"],
        2,
        ymd_append,
    )?;
    ns.method(
        "_resolve_from_stridxs",
        "_ymd._resolve_from_stridxs",
        &["self", "strids"],
        2,
        ymd_resolve_from_stridxs,
    )?;
    ns.method(
        "resolve_ymd",
        "_ymd.resolve_ymd",
        &["self", "yearfirst", "dayfirst"],
        3,
        ymd_resolve_ymd,
    )?;
    ns.build("_ymd", &[builtin(py, "list")?], None)
}

// ---------------------------------------------------------------------------
// parser: helpers (the original's `_parse*` methods)
// ---------------------------------------------------------------------------

fn call_info<'py>(info: &Obj<'py>, name: &str, token: &str) -> PyResult<Obj<'py>> {
    info.call_method1(name, (pys(info.py(), token)?,))
}

fn info_some<'py>(info: &Obj<'py>, name: &str, token: &str) -> PyResult<Option<Obj<'py>>> {
    let r = call_info(info, name, token)?;
    Ok(if r.is_none() { None } else { Some(r) })
}

fn info_true(info: &Obj<'_>, name: &str, token: &str) -> PyResult<bool> {
    call_info(info, name, token)?.is_truthy()
}

/// `self._to_decimal(val)`.
fn to_decimal<'py>(py: Python<'py>, val: &str) -> PyResult<Obj<'py>> {
    let attempt = || -> PyResult<Obj<'py>> {
        let d = py
            .import("decimal")?
            .getattr("Decimal")?
            .call1((pys(py, val)?,))?;
        if !d.call_method0("is_finite")?.is_truthy()? {
            return value_err("Converted decimal value is infinite or NaN");
        }
        Ok(d)
    };
    attempt().or_else(|_| value_err(format!("Could not convert {val} to decimal")))
}

fn parse_min_sec<'py>(py: Python<'py>, value: &Obj<'py>) -> PyResult<(Obj<'py>, Obj<'py>)> {
    let minute = int_of(value)?;
    let mut second = none(py);
    let rem = value.rem(1)?;
    if rem.is_truthy()? {
        second = int_of(&int_obj(py, 60).mul(rem)?)?;
    }
    Ok((minute, second))
}

fn parsems<'py>(py: Python<'py>, value: &str) -> PyResult<(Obj<'py>, Obj<'py>)> {
    if !value.contains('.') {
        return Ok((int_of_str(py, value)?, int_obj(py, 0)));
    }
    let parts: Vec<&str> = value.split('.').collect();
    match parts.as_slice() {
        [i, f] => {
            let mut f: String = f.to_string();
            while char_count(&f) < 6 {
                f.push('0');
            }
            Ok((int_of_str(py, i)?, int_of_str(py, &prefix(&f, 6))?))
        }
        [_] | [] => value_err("not enough values to unpack (expected 2, got 1)"),
        more => value_err(format!(
            "too many values to unpack (expected 2, got {})",
            more.len()
        )),
    }
}

fn adjust_ampm<'py>(py: Python<'py>, hour: &Obj<'py>, ampm: &Obj<'py>) -> PyResult<Obj<'py>> {
    if cmp_i(hour, CompareOp::Lt, 12)? && eq_i(ampm, 1)? {
        hour.add(12)
    } else if eq_i(hour, 12)? && eq_i(ampm, 0)? {
        Ok(int_obj(py, 0))
    } else {
        Ok(hour.clone())
    }
}

fn ampm_valid(hour: &Obj<'_>, ampm: &Obj<'_>, fuzzy: bool) -> PyResult<bool> {
    let mut valid = true;
    if fuzzy && !ampm.is_none() {
        valid = false;
    }
    if hour.is_none() {
        if fuzzy {
            valid = false;
        } else {
            return value_err("No hour specified with AM or PM flag.");
        }
    } else if !(cmp_i(hour, CompareOp::Ge, 0)? && cmp_i(hour, CompareOp::Le, 12)?) {
        if fuzzy {
            valid = false;
        } else {
            return value_err("Invalid hour specified for 12-hour clock.");
        }
    }
    Ok(valid)
}

fn could_be_tzname(
    info: &Obj<'_>,
    hour: &Obj<'_>,
    tzname: &Obj<'_>,
    tzoffset: &Obj<'_>,
    token: &str,
) -> PyResult<bool> {
    if hour.is_none() || !tzname.is_none() || !tzoffset.is_none() || char_count(token) > 5 {
        return Ok(false);
    }
    if token.chars().all(|c| c.is_ascii_uppercase()) {
        return Ok(true);
    }
    info.getattr("UTCZONE")?.contains(pys(info.py(), token)?)
}

fn find_hms_idx(
    idx: usize,
    tokens: &[String],
    info: &Obj<'_>,
    allow_jump: bool,
) -> PyResult<Option<usize>> {
    let len_l = tokens.len();
    let has_hms =
        |i: usize| -> PyResult<bool> { Ok(info_some(info, "hms", tok(tokens, i)?)?.is_some()) };
    if idx + 1 < len_l && has_hms(idx + 1)? {
        Ok(Some(idx + 1))
    } else if allow_jump && idx + 2 < len_l && tok(tokens, idx + 1)? == " " && has_hms(idx + 2)? {
        Ok(Some(idx + 2))
    } else if idx > 0 && has_hms(idx - 1)? {
        Ok(Some(idx - 1))
    } else if 1 < idx && idx == len_l - 1 && tok(tokens, idx - 1)? == " " && has_hms(idx - 2)? {
        Ok(Some(idx - 2))
    } else {
        Ok(None)
    }
}

fn parse_hms<'py>(
    idx: usize,
    tokens: &[String],
    info: &Obj<'py>,
    hms_idx: Option<usize>,
) -> PyResult<(usize, Option<Obj<'py>>)> {
    let py = info.py();
    let _ = py;
    match hms_idx {
        None => Ok((idx, None)),
        Some(h) if h > idx => {
            let r = call_info(info, "hms", tok(tokens, h)?)?;
            Ok((h, if r.is_none() { None } else { Some(r) }))
        }
        Some(h) => {
            let r = call_info(info, "hms", tok(tokens, h)?)?.add(1)?;
            Ok((idx, Some(r)))
        }
    }
}

fn rset<'py>(res: &Obj<'py>, name: &str, val: impl IntoPyObject<'py>) -> PyResult<()> {
    res.setattr(name, val)
}

fn assign_hms<'py>(
    py: Python<'py>,
    res: &Obj<'py>,
    value_repr: &str,
    hms: &Obj<'py>,
) -> PyResult<()> {
    let value = to_decimal(py, value_repr)?;
    if eq_i(hms, 0)? {
        rset(res, "hour", int_of(&value)?)?;
        let rem = value.rem(1)?;
        if rem.is_truthy()? {
            rset(res, "minute", int_of(&int_obj(py, 60).mul(value.rem(1)?)?)?)?;
        }
    } else if eq_i(hms, 1)? {
        let (m, s) = parse_min_sec(py, &value)?;
        rset(res, "minute", m)?;
        rset(res, "second", s)?;
    } else if eq_i(hms, 2)? {
        let (s, us) = parsems(py, value_repr)?;
        rset(res, "second", s)?;
        rset(res, "microsecond", us)?;
    }
    Ok(())
}

#[allow(
    clippy::too_many_arguments,
    reason = "mirrors the original's signature"
)]
fn parse_numeric_token<'py>(
    py: Python<'py>,
    tokens: &[String],
    mut idx: usize,
    info: &Obj<'py>,
    ymd: &mut Ymd<'py>,
    res: &Obj<'py>,
    fuzzy: bool,
) -> PyResult<usize> {
    let value_repr = tok(tokens, idx)?.clone();
    let mut value = to_decimal(py, &value_repr).or_else(|_| value_err("Unknown numeric token"))?;
    let len_li = char_count(&value_repr);
    let len_l = tokens.len();
    let s = value_repr.clone();

    let hour_unset = res.getattr("hour")?.is_none();
    let cond1 = ymd.vals.len() == 3
        && (len_li == 2 || len_li == 4)
        && hour_unset
        && (idx + 1 >= len_l
            || (tok(tokens, idx + 1)? != ":"
                && info_some(info, "hms", tok(tokens, idx + 1)?)?.is_none()));
    if cond1 {
        rset(res, "hour", int_of_str(py, &prefix(&s, 2))?)?;
        if len_li == 4 {
            rset(res, "minute", int_of_str(py, &suffix(&s, 2))?)?;
        }
    } else if len_li == 6 || (len_li > 6 && s.chars().position(|c| c == '.') == Some(6)) {
        if ymd.vals.is_empty() && !s.contains('.') {
            ymd.append(py, Val::Str(&prefix(&s, 2)), None)?;
            ymd.append(py, Val::Str(&prefix(&suffix(&s, 2), 2)), None)?;
            ymd.append(py, Val::Str(&suffix(&s, 4)), None)?;
        } else {
            rset(res, "hour", int_of_str(py, &prefix(&s, 2))?)?;
            rset(res, "minute", int_of_str(py, &prefix(&suffix(&s, 2), 2))?)?;
            let (sec, us) = parsems(py, &suffix(&s, 4))?;
            rset(res, "second", sec)?;
            rset(res, "microsecond", us)?;
        }
    } else if matches!(len_li, 8 | 12 | 14) {
        ymd.append(py, Val::Str(&prefix(&s, 4)), Some('Y'))?;
        ymd.append(py, Val::Str(&prefix(&suffix(&s, 4), 2)), None)?;
        ymd.append(py, Val::Str(&prefix(&suffix(&s, 6), 2)), None)?;
        if len_li > 8 {
            rset(res, "hour", int_of_str(py, &prefix(&suffix(&s, 8), 2))?)?;
            rset(res, "minute", int_of_str(py, &prefix(&suffix(&s, 10), 2))?)?;
            if len_li > 12 {
                rset(res, "second", int_of_str(py, &suffix(&s, 12))?)?;
            }
        }
    } else if find_hms_idx(idx, tokens, info, true)?.is_some() {
        let hms_idx = find_hms_idx(idx, tokens, info, true)?;
        let (new_idx, hms) = parse_hms(idx, tokens, info, hms_idx)?;
        idx = new_idx;
        if let Some(h) = hms {
            assign_hms(py, res, &value_repr, &h)?;
        }
    } else if idx + 2 < len_l && tok(tokens, idx + 1)? == ":" {
        rset(res, "hour", int_of(&value)?)?;
        value = to_decimal(py, tok(tokens, idx + 2)?)?;
        let (m, sec) = parse_min_sec(py, &value)?;
        rset(res, "minute", m)?;
        rset(res, "second", sec)?;
        if idx + 4 < len_l && tok(tokens, idx + 3)? == ":" {
            let (sec, us) = parsems(py, tok(tokens, idx + 4)?)?;
            rset(res, "second", sec)?;
            rset(res, "microsecond", us)?;
            idx += 2;
        }
        idx += 2;
    } else if idx + 1 < len_l && matches!(tok(tokens, idx + 1)?.as_str(), "-" | "/" | ".") {
        let sep = tok(tokens, idx + 1)?.clone();
        ymd.append(py, Val::Str(&value_repr), None)?;
        if idx + 2 < len_l && !info_true(info, "jump", tok(tokens, idx + 2)?)? {
            let t2 = tok(tokens, idx + 2)?;
            if str_pred(py, t2, "isdigit")? {
                ymd.append(py, Val::Str(t2), None)?;
            } else {
                match info_some(info, "month", t2)? {
                    Some(m) => ymd.append(py, Val::Num(&m), Some('M'))?,
                    None => return value_err(""),
                }
            }
            if idx + 3 < len_l && *tok(tokens, idx + 3)? == sep {
                let t4 = tok(tokens, idx + 4)?;
                match info_some(info, "month", t4)? {
                    Some(m) => ymd.append(py, Val::Num(&m), Some('M'))?,
                    None => ymd.append(py, Val::Str(t4), None)?,
                }
                idx += 2;
            }
            idx += 1;
        }
        idx += 1;
    } else if idx + 1 >= len_l || info_true(info, "jump", tok(tokens, idx + 1)?)? {
        let ampm2 = if idx + 2 < len_l {
            info_some(info, "ampm", tok(tokens, idx + 2)?)?
        } else {
            None
        };
        if idx + 2 < len_l && ampm2.is_some() {
            let hour = int_of(&value)?;
            let ap = call_info(info, "ampm", tok(tokens, idx + 2)?)?;
            rset(res, "hour", adjust_ampm(py, &hour, &ap)?)?;
            idx += 1;
        } else {
            ymd.append(py, Val::Num(&value), None)?;
        }
        idx += 1;
    } else if info_some(info, "ampm", tok(tokens, idx + 1)?)?.is_some()
        && cmp_i(&value, CompareOp::Ge, 0)?
        && cmp_i(&value, CompareOp::Lt, 24)?
    {
        let hour = int_of(&value)?;
        let ap = call_info(info, "ampm", tok(tokens, idx + 1)?)?;
        rset(res, "hour", adjust_ampm(py, &hour, &ap)?)?;
        idx += 1;
    } else if ymd.could_be_day(&value)? {
        ymd.append(py, Val::Num(&value), None)?;
    } else if !fuzzy {
        return value_err("");
    }
    Ok(idx)
}

fn recombine_skipped(tokens: &[String], skipped: &[usize]) -> PyResult<Vec<String>> {
    let mut sorted = skipped.to_vec();
    sorted.sort_unstable();
    let mut out: Vec<String> = Vec::new();
    for (i, &idx) in sorted.iter().enumerate() {
        let adjacent = i > 0 && skipped.get(i - 1).is_some_and(|p| idx == p + 1);
        if adjacent {
            if let Some(last) = out.last_mut() {
                last.push_str(tok(tokens, idx)?);
                continue;
            }
        }
        out.push(tok(tokens, idx)?.clone());
    }
    Ok(out)
}

/// `parser._parse`: returns `(res, skipped_tokens)`.
#[allow(
    clippy::too_many_lines,
    reason = "one state machine, as in the original"
)]
fn parse_impl<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let (slf, timestr) = (v(a, 0)?, v(a, 1)?);
    let dayfirst = opt_obj(py, a, 2);
    let yearfirst = opt_obj(py, a, 3);
    let fuzzy_o = opt(a, 4).cloned().unwrap_or_else(|| bool_obj(py, false));
    let fwt = match opt(a, 5) {
        Some(o) => o.is_truthy()?,
        None => false,
    };
    let fuzzy = fwt || fuzzy_o.is_truthy()?;
    let info = slf.getattr("info")?;
    let dayfirst = if dayfirst.is_none() {
        info.getattr("dayfirst")?
    } else {
        dayfirst
    };
    let yearfirst = if yearfirst.is_none() {
        info.getattr("yearfirst")?
    } else {
        yearfirst
    };
    let res = slf.getattr("_result")?.call0()?;
    let lex = cls(py, &LEX_CLASS)?;
    let mut l = str_list(&lex.call_method1("split", (timestr,))?)?;
    let l_obj_len = l.len();
    let mut skipped: Vec<usize> = Vec::new();
    let mut ymd = Ymd::default();

    let body =
        |l: &mut Vec<String>, skipped: &mut Vec<usize>, ymd: &mut Ymd<'py>| -> PyResult<()> {
            let len_l = l_obj_len;
            let mut i = 0usize;
            while i < len_l {
                let cur = tok(l, i)?.clone();
                let is_num = builtin(py, "float")?.call1((pys(py, &cur)?,)).is_ok();
                if is_num {
                    i = parse_numeric_token(py, l, i, &info, ymd, &res, fuzzy)?;
                } else if info_some(&info, "weekday", &cur)?.is_some() {
                    let value = call_info(&info, "weekday", &cur)?;
                    rset(&res, "weekday", value)?;
                } else if info_some(&info, "month", &cur)?.is_some() {
                    let value = call_info(&info, "month", &cur)?;
                    ymd.append(py, Val::Num(&value), Some('M'))?;
                    if i + 1 < len_l {
                        let next = tok(l, i + 1)?.clone();
                        if next == "-" || next == "/" {
                            let sep = next;
                            ymd.append(py, Val::Str(tok(l, i + 2)?), None)?;
                            if i + 3 < len_l && *tok(l, i + 3)? == sep {
                                ymd.append(py, Val::Str(tok(l, i + 4)?), None)?;
                                i += 2;
                            }
                            i += 2;
                        } else if i + 4 < len_l
                            && next == " "
                            && *tok(l, i + 3)? == " "
                            && info_true(&info, "pertain", tok(l, i + 2)?)?
                        {
                            let t4 = tok(l, i + 4)?.clone();
                            if str_pred(py, &t4, "isdigit")? {
                                let value = int_of_str(py, &t4)?;
                                let y = info.call_method1("convertyear", (value,))?;
                                let ys = y.str()?.to_string();
                                ymd.append(py, Val::Str(&ys), Some('Y'))?;
                            }
                            i += 4;
                        }
                    }
                } else if info_some(&info, "ampm", &cur)?.is_some() {
                    let value = call_info(&info, "ampm", &cur)?;
                    let hour = res.getattr("hour")?;
                    let valid = ampm_valid(&hour, &res.getattr("ampm")?, fuzzy)?;
                    if valid {
                        rset(&res, "hour", adjust_ampm(py, &hour, &value)?)?;
                        rset(&res, "ampm", value)?;
                    } else if fuzzy {
                        skipped.push(i);
                    }
                } else if could_be_tzname(
                    &slf.getattr("info")?,
                    &res.getattr("hour")?,
                    &res.getattr("tzname")?,
                    &res.getattr("tzoffset")?,
                    &cur,
                )? {
                    rset(&res, "tzname", pys(py, &cur)?)?;
                    let off = call_info(&info, "tzoffset", &cur)?;
                    rset(&res, "tzoffset", off)?;
                    if i + 1 < len_l && matches!(tok(l, i + 1)?.as_str(), "+" | "-") {
                        let flipped = if tok(l, i + 1)? == "+" { "-" } else { "+" };
                        if let Some(slot) = l.get_mut(i + 1) {
                            *slot = flipped.to_string();
                        }
                        rset(&res, "tzoffset", py.None())?;
                        if info_true(
                            &info,
                            "utczone",
                            &res.getattr("tzname")?
                                .extract::<String>()
                                .unwrap_or_default(),
                        )? {
                            rset(&res, "tzname", py.None())?;
                        }
                    }
                } else if !res.getattr("hour")?.is_none() && matches!(cur.as_str(), "+" | "-") {
                    let signal: i64 = if cur == "+" { 1 } else { -1 };
                    let next = tok(l, i + 1)?.clone();
                    let len_li = char_count(&next);
                    let hour_offset;
                    let min_offset;
                    if len_li == 4 {
                        hour_offset = int_of_str(py, &prefix(&next, 2))?;
                        min_offset = int_of_str(py, &suffix(&next, 2))?;
                    } else if i + 2 < len_l && tok(l, i + 2)? == ":" {
                        hour_offset = int_of_str(py, &next)?;
                        min_offset = int_of_str(py, tok(l, i + 3)?)?;
                        i += 2;
                    } else if len_li <= 2 {
                        hour_offset = int_of_str(py, &prefix(&next, 2))?;
                        min_offset = int_of(&int_obj(py, 0))?;
                    } else {
                        return value_err(rs(timestr).unwrap_or_default());
                    }
                    let secs = hour_offset.mul(3600)?.add(min_offset.mul(60)?)?;
                    rset(&res, "tzoffset", int_obj(py, signal).mul(secs)?)?;
                    if i + 5 < len_l
                        && info_true(&info, "jump", tok(l, i + 2)?)?
                        && tok(l, i + 3)? == "("
                        && tok(l, i + 5)? == ")"
                        && 3 <= char_count(tok(l, i + 4)?)
                        && could_be_tzname(
                            &slf.getattr("info")?,
                            &res.getattr("hour")?,
                            &res.getattr("tzname")?,
                            &none(py),
                            tok(l, i + 4)?,
                        )?
                    {
                        rset(&res, "tzname", pys(py, tok(l, i + 4)?)?)?;
                        i += 4;
                    }
                    i += 1;
                } else if !(info_true(&info, "jump", &cur)? || fuzzy) {
                    return value_err(rs(timestr).unwrap_or_default());
                } else {
                    skipped.push(i);
                }
                i += 1;
            }
            let (year, month, day) = ymd.resolve(yearfirst.is_truthy()?, dayfirst.is_truthy()?)?;
            rset(&res, "century_specified", ymd.century_specified)?;
            rset(&res, "year", year)?;
            rset(&res, "month", month)?;
            rset(&res, "day", day)?;
            Ok(())
        };
    if let Err(e) = body(&mut l, &mut skipped, &mut ymd) {
        if e.is_instance_of::<PyIndexError>(py) || e.is_instance_of::<PyValueError>(py) {
            return Ok(PyTuple::new(py, [none(py), none(py)])?.into_any());
        }
        return Err(e);
    }
    if !info.call_method1("validate", (&res,))?.is_truthy()? {
        return Ok(PyTuple::new(py, [none(py), none(py)])?.into_any());
    }
    if fwt {
        let toks = slf.call_method1(
            "_recombine_skipped",
            (to_py_list(py, &l)?, PyList::new(py, &skipped)?),
        )?;
        let t = builtin(py, "tuple")?.call1((toks,))?;
        Ok(PyTuple::new(py, [res, t])?.into_any())
    } else {
        Ok(PyTuple::new(py, [res, none(py)])?.into_any())
    }
}

// ---------------------------------------------------------------------------
// parser: building results
// ---------------------------------------------------------------------------

fn parser_init<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    let info = opt_obj(py, a, 1);
    let info = if info.is_truthy()? {
        info
    } else {
        cls(py, &INFO_CLASS)?.call0()?
    };
    slf.setattr("info", info)?;
    Ok(none(py))
}

fn local_tznames() -> (String, String) {
    dateutil_port_core::tz_core::LocalZone::host().tzname
}

fn build_tzinfo<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let (tzinfos, tzname, tzoffset) = (v(a, 1)?, v(a, 2)?, v(a, 3)?);
    let tzdata = if tzinfos.is_callable() {
        tzinfos.call1((tzname, tzoffset))?
    } else {
        tzinfos.call_method1("get", (tzname,))?
    };
    if tzdata.is_instance_of::<PyTzInfo>() || tzdata.is_none() {
        Ok(tzdata)
    } else if tzdata.is_instance_of::<PyString>() {
        super::tz_parser::tzstr_class(py)?.call1((tzdata,))
    } else if tzdata.is_instance_of::<PyInt>() {
        tz_classes(py)?.tzoffset.bind(py).call1((tzname, tzdata))
    } else {
        Err(PyTypeError::new_err(
            "Offset must be tzinfo subclass, tz string, or int offset.",
        ))
    }
}

fn replace_tz<'py>(dt: &Obj<'py>, tzinfo: &Obj<'py>) -> PyResult<Obj<'py>> {
    let d = PyDict::new(dt.py());
    d.set_item("tzinfo", tzinfo)?;
    dt.call_method("replace", (), Some(&d))
}

fn assign_tzname<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let (dt, tzname) = (v(a, 1)?, v(a, 2)?);
    let _ = py;
    if !dt.call_method0("tzname")?.eq(tzname)? {
        let new_dt = enfold(dt, 1)?;
        if new_dt.call_method0("tzname")?.eq(tzname)? {
            return Ok(new_dt);
        }
    }
    Ok(dt.clone())
}

fn utc_obj<'py>(py: Python<'py>) -> PyResult<Obj<'py>> {
    tz_classes(py)?.tzutc.bind(py).call0()
}

fn build_tzaware<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let (slf, naive, res, tzinfos) = (v(a, 0)?, v(a, 1)?, v(a, 2)?, opt_obj(py, a, 3));
    let tzname = res.getattr("tzname")?;
    let tzoffset = res.getattr("tzoffset")?;
    let use_tzinfos =
        tzinfos.is_callable() || (tzinfos.is_truthy()? && tzinfos.contains(&tzname)?);
    if use_tzinfos {
        let tzinfo = slf.call_method1("_build_tzinfo", (&tzinfos, &tzname, &tzoffset))?;
        let aware = replace_tz(naive, &tzinfo)?;
        return slf.call_method1("_assign_tzname", (aware, &tzname));
    }
    let (n0, n1) = local_tznames();
    let in_local = tzname.is_truthy()? && (tzname.eq(&n0)? || tzname.eq(&n1)?);
    if in_local {
        let local = tz_classes(py)?.tzlocal.bind(py).call0()?;
        let aware = replace_tz(naive, &local)?;
        let mut aware = slf.call_method1("_assign_tzname", (aware, &tzname))?;
        if !aware.call_method0("tzname")?.eq(&tzname)?
            && slf.getattr("info")?.getattr("UTCZONE")?.contains(&tzname)?
        {
            aware = replace_tz(&aware, &utc_obj(py)?)?;
        }
        return Ok(aware);
    }
    if eq_i(&tzoffset, 0)? {
        return replace_tz(naive, &utc_obj(py)?);
    }
    if tzoffset.is_truthy()? {
        let z = tz_classes(py)?
            .tzoffset
            .bind(py)
            .call1((&tzname, &tzoffset))?;
        return replace_tz(naive, &z);
    }
    if !tzname.is_truthy()? && !tzoffset.is_truthy()? {
        return Ok(naive.clone());
    }
    if tzname.is_truthy()? {
        let cat = cls(py, &UNKNOWN_WARNING)?;
        let msg = format!(
            "tzname {} identified but not understood.  Pass `tzinfos` argument in order to correctly return a timezone-aware datetime.  In a future version, this will raise an exception.",
            tzname.str()?
        );
        PyErr::warn(
            py,
            &cat,
            &std::ffi::CString::new(msg)
                .map_err(|_| PyValueError::new_err("embedded null character"))?,
            1,
        )?;
        return Ok(naive.clone());
    }
    Err(PyTypeError::new_err(
        "cannot access local variable 'aware' where it is not associated with a value",
    ))
}

fn build_naive<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let (res, default) = (v(a, 1)?, v(a, 2)?);
    let repl = PyDict::new(py);
    for attr in [
        "year",
        "month",
        "day",
        "hour",
        "minute",
        "second",
        "microsecond",
    ] {
        let value = res.getattr(attr)?;
        if !value.is_none() {
            repl.set_item(attr, value)?;
        }
    }
    if !repl.contains("day")? {
        let pick = |attr: &str| -> PyResult<Obj<'py>> {
            let r = res.getattr(attr)?;
            if r.is_none() {
                default.getattr(attr)
            } else {
                Ok(r)
            }
        };
        let (cyear, cmonth, cday) = (pick("year")?, pick("month")?, pick("day")?);
        let last = month_days(&cyear, &cmonth)?;
        if cday.rich_compare(last, CompareOp::Gt)?.is_truthy()? {
            repl.set_item("day", month_days(&cyear, &cmonth)?)?;
        }
    }
    let mut naive = default.call_method("replace", (), Some(&repl))?;
    let weekday = res.getattr("weekday")?;
    if !weekday.is_none() && !res.getattr("day")?.is_truthy()? {
        let kw = PyDict::new(py);
        kw.set_item("weekday", weekday)?;
        let delta = super::relativedelta::make_relativedelta(py, &kw)?;
        naive = naive.add(delta)?;
    }
    Ok(naive)
}

fn recombine_method<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let tokens = str_list(v(a, 1)?)?;
    let mut idxs: Vec<usize> = Vec::new();
    for i in v(a, 2)?.try_iter()? {
        idxs.push(i?.extract()?);
    }
    let out = recombine_skipped(&tokens, &idxs)?;
    to_py_list(py, &out)
}

fn make_parser_error<'py>(py: Python<'py>, fmt: &str, timestr: &Obj<'py>) -> PyResult<PyErr> {
    let e = cls(py, &PARSER_ERROR)?.call1((fmt, timestr))?;
    Ok(PyErr::from_value(e))
}

/// `parser.parse(self, timestr, default=None, ignoretz=False, tzinfos=None, **kwargs)`.
fn parser_parse<'py>(
    args: &Bound<'py, PyTuple>,
    kwargs: Option<&Bound<'py, PyDict>>,
) -> PyResult<Py<PyAny>> {
    let py = args.py();
    const PARAMS: [&str; 5] = ["self", "timestr", "default", "ignoretz", "tzinfos"];
    let named = PyDict::new(py);
    let extra = PyDict::new(py);
    if let Some(k) = kwargs {
        for (key, val) in k.iter() {
            let is_param = key
                .extract::<String>()
                .map(|s| PARAMS.contains(&s.as_str()))
                .unwrap_or(false);
            if is_param {
                named.set_item(key, val)?;
            } else {
                extra.set_item(key, val)?;
            }
        }
    }
    let vals = bind("parser.parse", &PARAMS, 2, args, Some(&named))?;
    let (slf, timestr) = (v(&vals, 0)?, v(&vals, 1)?);
    let mut default = opt_obj(py, &vals, 2);
    let ignoretz = match opt(&vals, 3) {
        Some(o) => o.is_truthy()?,
        None => false,
    };
    let tzinfos = opt_obj(py, &vals, 4);
    if default.is_none() {
        let kw = PyDict::new(py);
        for k in ["hour", "minute", "second", "microsecond"] {
            kw.set_item(k, 0)?;
        }
        default = py
            .import("datetime")?
            .getattr("datetime")?
            .call_method0("now")?
            .call_method("replace", (), Some(&kw))?;
    }
    let pair = slf.call_method("_parse", (timestr,), Some(&extra))?;
    let items: Vec<Obj<'py>> = pair.try_iter()?.collect::<PyResult<_>>()?;
    let (res, skipped) = match items.as_slice() {
        [r, s] => (r.clone(), s.clone()),
        other => {
            return Err(PyValueError::new_err(if other.len() > 2 {
                format!(
                    "too many values to unpack (expected 2, got {})",
                    other.len()
                )
            } else {
                format!(
                    "not enough values to unpack (expected 2, got {})",
                    other.len()
                )
            }))
        }
    };
    if res.is_none() {
        return Err(make_parser_error(py, "Unknown string format: %s", timestr)?);
    }
    if res.len()? == 0 {
        return Err(make_parser_error(
            py,
            "String does not contain a date: %s",
            timestr,
        )?);
    }
    let mut ret = match slf.call_method1("_build_naive", (&res, &default)) {
        Ok(r) => r,
        Err(e) if e.is_instance_of::<PyValueError>(py) => {
            let text = e.value(py).str()?.to_string();
            let err = make_parser_error(py, &format!("{text}: %s"), timestr)?;
            err.set_cause(py, Some(e));
            return Err(err);
        }
        Err(e) => return Err(e),
    };
    if !ignoretz {
        ret = slf.call_method1("_build_tzaware", (ret, &res, &tzinfos))?;
    }
    let wanted = match extra.get_item("fuzzy_with_tokens")? {
        Some(f) => f.is_truthy()?,
        None => false,
    };
    if wanted {
        Ok(PyTuple::new(py, [ret, skipped])?.into_any().unbind())
    } else {
        Ok(ret.unbind())
    }
}

// thin method wrappers for the helper methods of the original
fn m_parsems<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let (i, f) = parsems(py, &rs(v(a, 1)?)?)?;
    Ok(PyTuple::new(py, [i, f])?.into_any())
}

fn m_to_decimal<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let val = v(a, 1)?;
    match val.cast::<PyString>() {
        Ok(_) => to_decimal(py, &rs(val)?),
        Err(_) => py
            .import("decimal")?
            .getattr("Decimal")?
            .call1((val,))
            .or_else(|_| value_err(format!("Could not convert {} to decimal", val.str()?))),
    }
}

fn m_adjust_ampm<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    adjust_ampm(py, v(a, 1)?, v(a, 2)?)
}

fn m_ampm_valid<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let fuzzy = v(a, 3)?.is_truthy()?;
    Ok(bool_obj(py, ampm_valid(v(a, 1)?, v(a, 2)?, fuzzy)?))
}

fn m_could_be_tzname<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    let token = rs(v(a, 4)?)?;
    Ok(bool_obj(
        py,
        could_be_tzname(&slf.getattr("info")?, v(a, 1)?, v(a, 2)?, v(a, 3)?, &token)?,
    ))
}

fn m_parse_min_sec<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let (m, s) = parse_min_sec(py, v(a, 1)?)?;
    Ok(PyTuple::new(py, [m, s])?.into_any())
}

fn m_find_hms_idx<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let idx: usize = v(a, 1)?.extract()?;
    let tokens = str_list(v(a, 2)?)?;
    let allow = v(a, 4)?.is_truthy()?;
    Ok(match find_hms_idx(idx, &tokens, v(a, 3)?, allow)? {
        Some(i) => int_obj(py, i64::try_from(i).unwrap_or(0)),
        None => none(py),
    })
}

fn m_parse_hms<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let idx: usize = v(a, 1)?.extract()?;
    let tokens = str_list(v(a, 2)?)?;
    let h = v(a, 4)?;
    let hms_idx: Option<usize> = if h.is_none() {
        None
    } else {
        Some(h.extract()?)
    };
    let (i, hms) = parse_hms(idx, &tokens, v(a, 3)?, hms_idx)?;
    Ok(PyTuple::new(
        py,
        [
            int_obj(py, i64::try_from(i).unwrap_or(0)),
            hms.unwrap_or_else(|| none(py)),
        ],
    )?
    .into_any())
}

fn m_assign_hms<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let repr = rs(v(a, 2)?)?;
    assign_hms(py, v(a, 1)?, &repr, v(a, 3)?)?;
    Ok(none(py))
}

fn build_parser_class<'py>(py: Python<'py>, resbase: &Obj<'py>) -> PyResult<Obj<'py>> {
    let ns = Ns::new(py, MODULE, "")?;
    ns.set("__doc__", py.None())?;
    ns.method(
        "__init__",
        "parser.__init__",
        &["self", "info"],
        1,
        parser_init,
    )?;
    let parse_fn = PyCFunction::new_closure(
        py,
        Some(c"parse"),
        None,
        |args: &Bound<'_, PyTuple>, kw: Option<&Bound<'_, PyDict>>| -> PyResult<Py<PyAny>> {
            parser_parse(args, kw)
        },
    )?;
    parse_fn.setattr("__module__", MODULE).ok();
    ns.set("parse", method_from(py, parse_fn.into_any())?)?;
    let res = build_slotted(
        py,
        "_result",
        MODULE,
        resbase,
        &[
            "year",
            "month",
            "day",
            "weekday",
            "hour",
            "minute",
            "second",
            "microsecond",
            "tzname",
            "tzoffset",
            "ampm",
            "any_unused_tokens",
        ],
        |n| n.set("__qualname__", "parser._result"),
    )?;
    ns.set("_result", res)?;
    ns.method(
        "_parse",
        "parser._parse",
        &[
            "self",
            "timestr",
            "dayfirst",
            "yearfirst",
            "fuzzy",
            "fuzzy_with_tokens",
        ],
        2,
        parse_impl,
    )?;
    ns.method(
        "_find_hms_idx",
        "parser._find_hms_idx",
        &["self", "idx", "tokens", "info", "allow_jump"],
        5,
        m_find_hms_idx,
    )?;
    ns.method(
        "_assign_hms",
        "parser._assign_hms",
        &["self", "res", "value_repr", "hms"],
        4,
        m_assign_hms,
    )?;
    ns.method(
        "_could_be_tzname",
        "parser._could_be_tzname",
        &["self", "hour", "tzname", "tzoffset", "token"],
        5,
        m_could_be_tzname,
    )?;
    ns.method(
        "_ampm_valid",
        "parser._ampm_valid",
        &["self", "hour", "ampm", "fuzzy"],
        4,
        m_ampm_valid,
    )?;
    ns.method(
        "_adjust_ampm",
        "parser._adjust_ampm",
        &["self", "hour", "ampm"],
        3,
        m_adjust_ampm,
    )?;
    ns.method(
        "_parse_min_sec",
        "parser._parse_min_sec",
        &["self", "value"],
        2,
        m_parse_min_sec,
    )?;
    ns.method(
        "_parse_hms",
        "parser._parse_hms",
        &["self", "idx", "tokens", "info", "hms_idx"],
        5,
        m_parse_hms,
    )?;
    ns.method(
        "_parsems",
        "parser._parsems",
        &["self", "value"],
        2,
        m_parsems,
    )?;
    ns.method(
        "_to_decimal",
        "parser._to_decimal",
        &["self", "val"],
        2,
        m_to_decimal,
    )?;
    ns.method(
        "_build_tzinfo",
        "parser._build_tzinfo",
        &["self", "tzinfos", "tzname", "tzoffset"],
        4,
        build_tzinfo,
    )?;
    ns.method(
        "_build_tzaware",
        "parser._build_tzaware",
        &["self", "naive", "res", "tzinfos"],
        4,
        build_tzaware,
    )?;
    ns.method(
        "_build_naive",
        "parser._build_naive",
        &["self", "res", "default"],
        3,
        build_naive,
    )?;
    ns.method(
        "_assign_tzname",
        "parser._assign_tzname",
        &["self", "dt", "tzname"],
        3,
        assign_tzname,
    )?;
    ns.method(
        "_recombine_skipped",
        "parser._recombine_skipped",
        &["self", "tokens", "skipped_idxs"],
        3,
        recombine_method,
    )?;
    ns.build("parser", &[], None)
}

// ---------------------------------------------------------------------------
// Exceptions
// ---------------------------------------------------------------------------

fn perr_str<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    let args = slf.getattr("args")?;
    let attempt = || -> PyResult<Obj<'py>> {
        let first = args.get_item(0)?;
        let rest = args.get_item(pyo3::types::PySlice::new(py, 1, isize::MAX, 1))?;
        first.rem(rest)
    };
    match attempt() {
        Ok(s) => Ok(s),
        Err(e) if e.is_instance_of::<PyTypeError>(py) || e.is_instance_of::<PyIndexError>(py) => py
            .get_type::<PyValueError>()
            .getattr("__str__")?
            .call1((slf,)),
        Err(e) => Err(e),
    }
}

fn perr_repr<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    let mut parts: Vec<String> = Vec::new();
    for arg in slf.getattr("args")?.try_iter()? {
        parts.push(string(py, "'%s'").rem(arg?)?.to_string());
    }
    let name = slf.getattr("__class__")?.getattr("__name__")?;
    Ok(string(py, &format!("{}({})", name, parts.join(", "))))
}

fn build_exceptions<'py>(py: Python<'py>) -> PyResult<()> {
    let ns = Ns::new(py, MODULE, parser_docs::PARSERERROR_DOC)?;
    ns.method("__str__", "ParserError.__str__", &["self"], 1, perr_str)?;
    ns.method("__repr__", "ParserError.__repr__", &["self"], 1, perr_repr)?;
    let value_error = py.get_type::<PyValueError>().into_any();
    let e = ns.build("ParserError", &[value_error], None)?;
    let _ = PARSER_ERROR.set(py, e.unbind());
    let ns = Ns::new(py, MODULE, parser_docs::UNKNOWNTIMEZONEWARNING_DOC)?;
    let base = builtin(py, "RuntimeWarning")?;
    let w = ns.build("UnknownTimezoneWarning", &[base], None)?;
    let _ = UNKNOWN_WARNING.set(py, w.unbind());
    Ok(())
}

// ---------------------------------------------------------------------------
// _tzparser
// ---------------------------------------------------------------------------

/// What `re.split(pattern_str, s)` accepts as its string argument.
pub(crate) fn tz_input(o: &Obj<'_>) -> PyResult<String> {
    if o.is_instance_of::<PyString>() {
        return rs(o);
    }
    let bytes_like = o.is_instance_of::<PyBytes>()
        || o.is_instance_of::<PyByteArray>()
        || o.is_instance_of::<pyo3::types::PyMemoryView>();
    if bytes_like {
        return Err(PyTypeError::new_err(
            "cannot use a string pattern on a bytes-like object",
        ));
    }
    Err(PyTypeError::new_err(format!(
        "expected string or bytes-like object, got '{}'",
        type_name(o)
    )))
}

/// The warning for the deprecated comma format, issued like the original.
pub(crate) fn warn_deprecated_format(py: Python<'_>, tzstr: &Obj<'_>) -> PyResult<()> {
    let cat = super::tz_parser::deprecated_format_warning(py)?;
    let msg = format!(
        "Parsed time zone \"{}\"is in a non-standard dateutil-specific format, which is now deprecated; support for parsing this format will be removed in future versions. It is recommended that you switch to a standard format like the GNU TZ variable format.",
        tzstr.str()?
    );
    PyErr::warn(
        py,
        &cat,
        &std::ffi::CString::new(msg)
            .map_err(|_| PyValueError::new_err("embedded null character"))?,
        1,
    )
}

/// Run the core parser on a Python object, with the original's side effects.
pub(crate) fn tz_parse(py: Python<'_>, o: &Obj<'_>) -> PyResult<Option<TzParsed>> {
    let s = tz_input(o)?;
    let Some(res) = parse_tz(&s) else {
        return Ok(None);
    };
    if res.none_plus_int {
        return Err(PyTypeError::new_err(
            "unsupported operand type(s) for +: 'NoneType' and 'int'",
        ));
    }
    if res.deprecated_format {
        warn_deprecated_format(py, o)?;
    }
    Ok(Some(res))
}

fn opt_int<'py>(py: Python<'py>, v: Option<i64>) -> Obj<'py> {
    match v {
        Some(n) => int_obj(py, n),
        None => none(py),
    }
}

pub(crate) fn attr_obj<'py>(py: Python<'py>, a: &TzAttr) -> PyResult<Obj<'py>> {
    let o = cls(py, &TZ_ATTR)?.call0()?;
    for (name, val) in [
        ("month", a.month),
        ("week", a.week),
        ("weekday", a.weekday),
        ("yday", a.yday),
        ("jyday", a.jyday),
        ("day", a.day),
        ("time", a.time),
    ] {
        o.setattr(name, opt_int(py, val))?;
    }
    Ok(o)
}

fn tz_result_obj<'py>(py: Python<'py>, r: &TzParsed) -> PyResult<Obj<'py>> {
    let o = cls(py, &TZ_RESULT)?.call0()?;
    let s = |x: &Option<String>| -> PyResult<Obj<'py>> {
        Ok(match x {
            Some(t) => pys(py, t)?,
            None => none(py),
        })
    };
    o.setattr("stdabbr", s(&r.stdabbr)?)?;
    o.setattr("stdoffset", opt_int(py, r.stdoffset))?;
    o.setattr("dstabbr", s(&r.dstabbr)?)?;
    o.setattr("dstoffset", opt_int(py, r.dstoffset))?;
    o.setattr("start", attr_obj(py, &r.start)?)?;
    o.setattr("end", attr_obj(py, &r.end)?)?;
    o.setattr("any_unused_tokens", r.any_unused_tokens)?;
    Ok(o)
}

fn tzparser_parse<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    match tz_parse(py, v(a, 1)?)? {
        Some(r) => tz_result_obj(py, &r),
        None => Ok(none(py)),
    }
}

fn tzres_init<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    for attr in slot_names(slf)? {
        slf.setattr(attr, py.None())?;
    }
    slf.setattr("start", cls(py, &TZ_ATTR)?.call0()?)?;
    slf.setattr("end", cls(py, &TZ_ATTR)?.call0()?)?;
    Ok(none(py))
}

fn tzres_repr<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    resbase_repr_inner(v(a, 0)?, &string(py, ""))
}

fn build_tzparser<'py>(py: Python<'py>, resbase: &Obj<'py>) -> PyResult<Obj<'py>> {
    let attr = build_slotted(
        py,
        "_attr",
        MODULE,
        resbase,
        &["month", "week", "weekday", "yday", "jyday", "day", "time"],
        |n| n.set("__qualname__", "_tzparser._result._attr"),
    )?;
    let _ = TZ_ATTR.set(py, attr.clone().unbind());
    let res = build_slotted(
        py,
        "_result",
        MODULE,
        resbase,
        &[
            "stdabbr",
            "stdoffset",
            "dstabbr",
            "dstoffset",
            "start",
            "end",
        ],
        |n| {
            n.set("__qualname__", "_tzparser._result")?;
            n.set("_attr", &attr)?;
            n.method(
                "__repr__",
                "_tzparser._result.__repr__",
                &["self"],
                1,
                tzres_repr,
            )?;
            n.method(
                "__init__",
                "_tzparser._result.__init__",
                &["self"],
                1,
                tzres_init,
            )
        },
    )?;
    let _ = TZ_RESULT.set(py, res.clone().unbind());
    let ns = Ns::new(py, MODULE, "")?;
    ns.set("__doc__", py.None())?;
    ns.set("_result", res)?;
    ns.method(
        "parse",
        "_tzparser.parse",
        &["self", "tzstr"],
        2,
        tzparser_parse,
    )?;
    ns.build("_tzparser", &[], None)
}

// ---------------------------------------------------------------------------
// Module level
// ---------------------------------------------------------------------------

#[pyfunction(name = "parse")]
#[pyo3(signature = (*args, **kwargs))]
pub(crate) fn module_parse(
    args: &Bound<'_, PyTuple>,
    kwargs: Option<&Bound<'_, PyDict>>,
) -> PyResult<Py<PyAny>> {
    let py = args.py();
    const PARAMS: [&str; 2] = ["timestr", "parserinfo"];
    let named = PyDict::new(py);
    let extra = PyDict::new(py);
    if let Some(k) = kwargs {
        for (key, val) in k.iter() {
            let is_param = key
                .extract::<String>()
                .map(|s| PARAMS.contains(&s.as_str()))
                .unwrap_or(false);
            if is_param {
                named.set_item(key, val)?;
            } else {
                extra.set_item(key, val)?;
            }
        }
    }
    let vals = bind("parse", &PARAMS, 1, args, Some(&named))?;
    let timestr = v(&vals, 0)?;
    let info = opt_obj(py, &vals, 1);
    let p = if info.is_truthy()? {
        cls(py, &PARSER_CLASS)?.call1((info,))?
    } else {
        cls(py, &DEFAULT_PARSER)?
    };
    Ok(p.call_method("parse", (timestr,), Some(&extra))?.unbind())
}

fn deprecation_warn(py: Python<'_>, msg: &str) -> PyResult<()> {
    let cat = builtin(py, "DeprecationWarning")?;
    PyErr::warn(
        py,
        &cat,
        &std::ffi::CString::new(msg)
            .map_err(|_| PyValueError::new_err("embedded null character"))?,
        1,
    )
}

/// `__deprecate_private_class(c)`.
fn deprecated_class<'py>(py: Python<'py>, c: &Obj<'py>) -> PyResult<Obj<'py>> {
    let name: String = c.getattr("__name__")?.extract()?;
    let msg = format!(
        "{name} is a private class and may break without warning, it will be moved and or renamed in future versions."
    );
    let base = c.clone().unbind();
    let init = PyCFunction::new_closure(
        py,
        None,
        None,
        move |args: &Bound<'_, PyTuple>, kw: Option<&Bound<'_, PyDict>>| -> PyResult<Py<PyAny>> {
            let py = args.py();
            deprecation_warn(py, &msg)?;
            let init = base.bind(py).getattr("__init__")?;
            Ok(init.call(args, kw)?.unbind())
        },
    )?;
    let ns = Ns::new(py, "dateutil.parser", "")?;
    ns.set("__doc__", c.getattr("__doc__")?)?;
    ns.set(
        "__qualname__",
        "__deprecate_private_class.<locals>.private_class",
    )?;
    ns.set("__init__", method_from(py, init.into_any())?)?;
    let k = ns.build("private_class", std::slice::from_ref(c), None)?;
    k.setattr("__name__", name)?;
    Ok(k)
}

fn parsetz_call<'py>(
    args: &Bound<'py, PyTuple>,
    kw: Option<&Bound<'py, PyDict>>,
) -> PyResult<Py<PyAny>> {
    let py = args.py();
    let vals = bind("_parsetz", &["tzstr"], 1, args, kw)?;
    let parser = cls(py, &DEFAULT_TZPARSER)?;
    Ok(parser.call_method1("parse", (v(&vals, 0)?,))?.unbind())
}

#[pyfunction(name = "_parsetz")]
#[pyo3(signature = (*args, **kwargs))]
fn parsetz_plain(
    args: &Bound<'_, PyTuple>,
    kwargs: Option<&Bound<'_, PyDict>>,
) -> PyResult<Py<PyAny>> {
    parsetz_call(args, kwargs)
}

#[pyfunction(name = "_parsetz")]
#[pyo3(signature = (*args, **kwargs))]
fn parsetz_deprecated(
    args: &Bound<'_, PyTuple>,
    kwargs: Option<&Bound<'_, PyDict>>,
) -> PyResult<Py<PyAny>> {
    deprecation_warn(
        args.py(),
        "_parsetz is a private function and may break without warning, it will be moved and or renamed in future versions.",
    )?;
    parsetz_call(args, kwargs)
}

/// Add this task's classes, functions and constants to its module.
pub fn populate(module: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = module.py();
    py.get_type::<StrStream>().setattr("__module__", "_io")?;
    build_exceptions(py)?;
    let lex = build_timelex(py)?;
    let _ = LEX_CLASS.set(py, lex.clone().unbind());
    let resbase = build_resbase(py)?;
    let info = build_parserinfo(py)?;
    let _ = INFO_CLASS.set(py, info.clone().unbind());
    let parser_cls = build_parser_class(py, &resbase)?;
    let _ = PARSER_CLASS.set(py, parser_cls.clone().unbind());
    let default = parser_cls.call0()?;
    let _ = DEFAULT_PARSER.set(py, default.clone().unbind());
    let tzparser = build_tzparser(py, &resbase)?;
    let default_tz = tzparser.call0()?;
    let _ = DEFAULT_TZPARSER.set(py, default_tz.clone().unbind());
    let parsetz = wrap_pyfunction!(parsetz_plain, module)?;
    parsetz.setattr("__module__", MODULE).ok();
    let parse_fn = wrap_pyfunction!(module_parse, module)?;
    parse_fn.setattr("__module__", MODULE).ok();

    let err = cls(py, &PARSER_ERROR)?;
    let warning = cls(py, &UNKNOWN_WARNING)?;

    // dateutil.parser._parser: the private module with the undeprecated names.
    let private = PyModule::new(py, MODULE)?;
    private.setattr("__doc__", MODULE_DOC)?;
    for (n, o) in [
        ("_timelex", &lex),
        ("_resultbase", &resbase),
        ("_ymd", &build_ymd(py)?),
        ("_tzparser", &tzparser),
        ("parserinfo", &info),
        ("parser", &parser_cls),
        ("DEFAULTPARSER", &default),
        ("DEFAULTTZPARSER", &default_tz),
        ("_parsetz", parsetz.as_any()),
        ("parse", parse_fn.as_any()),
        ("ParserError", &err),
        ("UnknownTimezoneWarning", &warning),
    ] {
        private.add(n, o)?;
    }
    module.add("_parser", &private)?;

    module.add("__doc__", MODULE_DOC)?;
    module.add("ParserError", &err)?;
    module.add("UnknownTimezoneWarning", &warning)?;
    module.add("parserinfo", &info)?;
    module.add("parser", &parser_cls)?;
    module.add("parse", &parse_fn)?;
    module.add("DEFAULTPARSER", &default)?;
    module.add("DEFAULTTZPARSER", &default_tz)?;
    module.add("_timelex", deprecated_class(py, &lex)?)?;
    module.add("_tzparser", deprecated_class(py, &tzparser)?)?;
    module.add("_resultbase", deprecated_class(py, &resbase)?)?;
    let dep = wrap_pyfunction!(parsetz_deprecated, module)?;
    dep.setattr("__module__", MODULE).ok();
    module.add("_parsetz", dep)?;
    module.add(
        "__all__",
        vec![
            "parse",
            "parser",
            "parserinfo",
            "isoparse",
            "isoparser",
            "ParserError",
            "UnknownTimezoneWarning",
        ],
    )?;
    super::isoparser::populate_parser(module)
}
