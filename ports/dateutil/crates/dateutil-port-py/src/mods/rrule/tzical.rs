//! `tz.tzical` (an iCalendar `VTIMEZONE` reader) with its helper classes.

use pyo3::exceptions::{PyIndexError, PyValueError};
use pyo3::prelude::*;
use pyo3::pyclass::CompareOp;
use pyo3::sync::PyOnceLock;
use pyo3::types::{PyDict, PyList};

use super::{builtin, unpack2};
use crate::mods::tz_core::{
    bool_obj, none, opt, string, timedelta, tz_classes, v, zero, Ns, Obj, Vals,
};

const TZ: &str = "dateutil.tz.tz";

static DEFAULT_COMPS: PyOnceLock<Py<PyList>> = PyOnceLock::new();
static TZ_MODULE: PyOnceLock<Py<PyModule>> = PyOnceLock::new();

fn tz_module(py: Python<'_>) -> PyResult<Obj<'_>> {
    TZ_MODULE
        .get(py)
        .map(|m| m.bind(py).clone().into_any())
        .ok_or_else(|| PyValueError::new_err("dateutil.tz is not initialised"))
}

fn s_eq(o: &Obj<'_>, text: &str) -> PyResult<bool> {
    o.rich_compare(text, CompareOp::Eq)?.is_truthy()
}

fn err<'py>(py: Python<'py>, prefix: &str, tail: Option<&Obj<'py>>) -> PyResult<PyErr> {
    let msg = match tail {
        Some(t) => string(py, prefix).add(t)?,
        None => string(py, prefix),
    };
    Ok(PyErr::from_value(
        py.get_type::<PyValueError>().call1((msg,))?,
    ))
}

fn vtzcomp_init<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    let from = timedelta(py, &[("seconds", v(a, 1)?.clone())])?;
    let to = timedelta(py, &[("seconds", v(a, 2)?.clone())])?;
    slf.setattr("tzoffsetfrom", &from)?;
    slf.setattr("tzoffsetto", &to)?;
    slf.setattr("tzoffsetdiff", to.sub(&from)?)?;
    slf.setattr("isdst", v(a, 3)?)?;
    slf.setattr("tzname", opt(a, 4).cloned().unwrap_or_else(|| none(py)))?;
    slf.setattr("rrule", opt(a, 5).cloned().unwrap_or_else(|| none(py)))?;
    Ok(none(py))
}

fn vtz_init<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    tz_classes(py)?
        .tzinfo_base
        .bind(py)
        .getattr("__init__")?
        .call1((slf,))?;
    slf.setattr("_tzid", v(a, 1)?)?;
    let comps = match opt(a, 2) {
        Some(c) => c.clone(),
        None => DEFAULT_COMPS
            .get_or_init(py, || PyList::empty(py).unbind())
            .bind(py)
            .clone()
            .into_any(),
    };
    slf.setattr("_comps", comps)?;
    slf.setattr("_cachedate", PyList::empty(py))?;
    slf.setattr("_cachecomp", PyList::empty(py))?;
    slf.setattr("_cache_lock", super::new_lock(py)?)?;
    Ok(none(py))
}

fn find_compdt<'py>(comp: &Obj<'py>, dt: &Obj<'py>) -> PyResult<Obj<'py>> {
    let py = comp.py();
    let mut dt = dt.clone();
    let diff = comp.getattr("tzoffsetdiff")?;
    if diff.rich_compare(zero(py)?, CompareOp::Lt)?.is_truthy()?
        && dt.getattr("fold")?.is_truthy()?
    {
        dt = dt.sub(&diff)?;
    }
    let kw = PyDict::new(py);
    kw.set_item("inc", true)?;
    comp.getattr("rrule")?
        .call_method("before", (dt,), Some(&kw))
}

fn vtz_find_compdt<'py>(_py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    find_compdt(v(a, 1)?, v(a, 2)?)
}

fn find_comp<'py>(slf: &Obj<'py>, dt: &Obj<'py>) -> PyResult<Obj<'py>> {
    let py = slf.py();
    let comps = slf.getattr("_comps")?;
    if comps.len()? == 1 {
        return comps.get_item(0);
    }
    let kw = PyDict::new(py);
    kw.set_item("tzinfo", none(py))?;
    let dt = dt.call_method("replace", (), Some(&kw))?;
    let key = super::tuple_of(py, vec![dt.clone(), dt.getattr("fold")?])?;
    match slf.getattr("_cachedate")?.call_method1("index", (key,)) {
        Ok(i) => return slf.getattr("_cachecomp")?.get_item(i),
        Err(e) if e.is_instance_of::<PyValueError>(py) => {}
        Err(e) => return Err(e),
    }
    let mut lastcompdt = none(py);
    let mut lastcomp = none(py);
    for comp in comps.try_iter()? {
        let comp = comp?;
        let compdt = slf.call_method1("_find_compdt", (&comp, &dt))?;
        if compdt.is_truthy()?
            && (!lastcompdt.is_truthy()?
                || lastcompdt
                    .rich_compare(&compdt, CompareOp::Lt)?
                    .is_truthy()?)
        {
            lastcompdt = compdt;
            lastcomp = comp;
        }
    }
    if !lastcomp.is_truthy()? {
        let mut found = None;
        let mut last = None;
        for comp in comps.try_iter()? {
            let comp = comp?;
            if !comp.getattr("isdst")?.is_truthy()? {
                found = Some(comp);
                break;
            }
            last = Some(comp);
        }
        lastcomp =
            match (found, last) {
                (Some(c), _) => c,
                (None, Some(c)) => c.get_item(0)?,
                (None, None) => return Err(pyo3::exceptions::PyUnboundLocalError::new_err(
                    "cannot access local variable 'comp' where it is not associated with a value",
                )),
            };
    }
    let cachedate = slf.getattr("_cachedate")?;
    let cachecomp = slf.getattr("_cachecomp")?;
    cachedate.call_method1("insert", (0, key_of(&dt)?))?;
    cachecomp.call_method1("insert", (0, &lastcomp))?;
    if cachedate.len()? > 10 {
        cachedate.call_method0("pop")?;
        cachecomp.call_method0("pop")?;
    }
    Ok(lastcomp)
}

fn key_of<'py>(dt: &Obj<'py>) -> PyResult<Obj<'py>> {
    super::tuple_of(dt.py(), vec![dt.clone(), dt.getattr("fold")?])
}

fn vtz_utcoffset<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let dt = v(a, 1)?;
    if dt.is_none() {
        return Ok(none(py));
    }
    let c = slf_call(v(a, 0)?, dt)?;
    c.getattr("tzoffsetto")
}

/// `self._find_comp(dt)`, through the instance so subclasses can override it.
fn slf_call<'py>(slf: &Obj<'py>, dt: &Obj<'py>) -> PyResult<Obj<'py>> {
    slf.call_method1("_find_comp", (dt,))
}

fn vtz_find_comp<'py>(_py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    find_comp(v(a, 0)?, v(a, 1)?)
}

fn vtz_dst<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let comp = slf_call(v(a, 0)?, v(a, 1)?)?;
    if comp.getattr("isdst")?.is_truthy()? {
        comp.getattr("tzoffsetdiff")
    } else {
        zero(py)
    }
}

fn vtz_tzname<'py>(_py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    slf_call(v(a, 0)?, v(a, 1)?)?.getattr("tzname")
}

fn vtz_repr<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let r = v(a, 0)?.getattr("_tzid")?.repr()?;
    string(py, "<tzicalvtz ").add(r)?.add(">")
}

// ---------------------------------------------------------------------------
// tzical
// ---------------------------------------------------------------------------

fn tzical_init<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    let fileobj = v(a, 1)?;
    if let Some(m) = TZ_MODULE.get(py) {
        m.bind(py).setattr("rrule", super::module_obj(py)?)?;
    }
    if fileobj.is_instance_of::<pyo3::types::PyString>() {
        slf.setattr("_s", fileobj)?;
        let f = builtin(py, "open")?.call1((fileobj, "r"))?;
        let fobj = f.call_method0("__enter__")?;
        slf.setattr("_vtz", PyDict::new(py))?;
        let r = fobj
            .call_method0("read")
            .and_then(|text| slf.call_method1("_parse_rfc", (text,)));
        match r {
            Ok(_) => {
                f.call_method1("__exit__", (py.None(), py.None(), py.None()))?;
            }
            Err(e) => {
                let _ = f.call_method0("close");
                return Err(e);
            }
        }
    } else {
        let repr = fileobj.repr()?;
        let name = match fileobj.getattr("name") {
            Ok(n) => n,
            Err(e) if e.is_instance_of::<pyo3::exceptions::PyAttributeError>(py) => repr.into_any(),
            Err(e) => return Err(e),
        };
        slf.setattr("_s", name)?;
        slf.setattr("_vtz", PyDict::new(py))?;
        let text = fileobj.call_method0("read")?;
        slf.call_method1("_parse_rfc", (text,))?;
    }
    Ok(none(py))
}

fn tzical_keys<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let k = v(a, 0)?.getattr("_vtz")?.call_method0("keys")?;
    builtin(py, "list")?.call1((k,))
}

fn tzical_get<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    let mut tzid = opt(a, 1).cloned().unwrap_or_else(|| none(py));
    let vtz = slf.getattr("_vtz")?;
    if tzid.is_none() {
        let n = vtz.len()?;
        if n == 0 {
            return Err(PyValueError::new_err("no timezones defined"));
        } else if n > 1 {
            return Err(PyValueError::new_err("more than one timezone available"));
        }
        tzid = vtz
            .try_iter()?
            .next()
            .ok_or_else(|| PyIndexError::new_err("empty"))??;
    }
    vtz.call_method1("get", (tzid,))
}

fn parse_offset<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let int = builtin(py, "int")?;
    let mut s = v(a, 1)?.call_method0("strip")?;
    if !s.is_truthy()? {
        return Err(PyValueError::new_err("empty offset"));
    }
    let first = s.get_item(0)?;
    let signal: i64;
    if s_eq(&first, "+")? || s_eq(&first, "-")? {
        signal = if s_eq(&first, "+")? { 1 } else { -1 };
        s = s.get_item(pyo3::types::PySlice::new(py, 1, isize::MAX, 1))?;
    } else {
        signal = 1;
    }
    let ok = s.call_method0("isascii")?.is_truthy()? && s.call_method0("isdigit")?.is_truthy()?;
    if !ok {
        return Err(err(py, "invalid offset: ", Some(&s))?);
    }
    let sl = |x: isize, y: isize| s.get_item(pyo3::types::PySlice::new(py, x, y, 1));
    let n = s.len()?;
    let total = if n == 4 {
        int.call1((sl(0, 2)?,))?
            .mul(3600)?
            .add(int.call1((sl(2, isize::MAX)?,))?.mul(60)?)?
    } else if n == 6 {
        int.call1((sl(0, 2)?,))?
            .mul(3600)?
            .add(int.call1((sl(2, 4)?,))?.mul(60)?)?
            .add(int.call1((sl(4, isize::MAX)?,))?)?
    } else {
        return Err(err(py, "invalid offset: ", Some(&s))?);
    };
    total.mul(signal)
}

struct Comp<'py> {
    founddtstart: bool,
    tzoffsetfrom: Option<Obj<'py>>,
    tzoffsetto: Option<Obj<'py>>,
    rrulelines: Vec<Obj<'py>>,
    tzname: Obj<'py>,
}

fn tzical_parse_rfc<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    let s = v(a, 1)?;
    let mut lines: Vec<Obj<'py>> = Vec::new();
    for l in s.call_method0("splitlines")?.try_iter()? {
        lines.push(l?);
    }
    if lines.is_empty() {
        return Err(PyValueError::new_err("empty string"));
    }
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i].call_method0("rstrip")?;
        if !line.is_truthy()? {
            lines.remove(i);
        } else if i > 0 && s_eq(&line.get_item(0)?, " ")? {
            let tail = line.get_item(pyo3::types::PySlice::new(py, 1, isize::MAX, 1))?;
            let joined = lines[i - 1].add(tail)?;
            lines[i - 1] = joined;
            lines.remove(i);
        } else {
            i += 1;
        }
    }
    let mut tzid: Obj<'py> = none(py);
    let mut comps: Vec<Obj<'py>> = Vec::new();
    let mut invtz = false;
    let mut comptype: Obj<'py> = none(py);
    let mut cur = Comp {
        founddtstart: false,
        tzoffsetfrom: None,
        tzoffsetto: None,
        rrulelines: Vec::new(),
        tzname: none(py),
    };
    let tz_tz = tz_module(py)?;
    let comp_cls = tz_tz.getattr("_tzicalvtzcomp")?;
    let vtz_cls = tz_tz.getattr("_tzicalvtz")?;
    for line in &lines {
        if !line.is_truthy()? {
            continue;
        }
        let nv = line.call_method1("split", (":", 1))?;
        let (name0, value) = unpack2(&nv)?;
        let parms_all = name0.call_method1("split", (";",))?;
        let name = parms_all.get_item(0)?.call_method0("upper")?;
        let mut parms: Vec<Obj<'py>> = Vec::new();
        for p in parms_all.try_iter()?.skip(1) {
            parms.push(p?);
        }
        let is = |n: &str| s_eq(&name, n);
        if invtz {
            if is("BEGIN")? {
                if !(s_eq(&value, "STANDARD")? || s_eq(&value, "DAYLIGHT")?) {
                    return Err(err(py, "unknown component: ", Some(&value))?);
                }
                comptype = value.clone();
                cur = Comp {
                    founddtstart: false,
                    tzoffsetfrom: None,
                    tzoffsetto: None,
                    rrulelines: Vec::new(),
                    tzname: none(py),
                };
            } else if is("END")? {
                if s_eq(&value, "VTIMEZONE")? {
                    if comptype.is_truthy()? {
                        return Err(err(py, "component not closed: ", Some(&comptype))?);
                    }
                    if !tzid.is_truthy()? {
                        return Err(PyValueError::new_err("mandatory TZID not found"));
                    }
                    if comps.is_empty() {
                        return Err(PyValueError::new_err("at least one component is needed"));
                    }
                    let comp_list = PyList::new(py, comps.clone())?;
                    let vtz = vtz_cls.call1((&tzid, comp_list))?;
                    slf.getattr("_vtz")?.set_item(&tzid, vtz)?;
                    invtz = false;
                } else if value.rich_compare(&comptype, CompareOp::Eq)?.is_truthy()? {
                    if !cur.founddtstart {
                        return Err(PyValueError::new_err("mandatory DTSTART not found"));
                    }
                    let Some(from) = cur.tzoffsetfrom.clone() else {
                        return Err(PyValueError::new_err("mandatory TZOFFSETFROM not found"));
                    };
                    let Some(to) = cur.tzoffsetto.clone() else {
                        return Err(PyValueError::new_err("mandatory TZOFFSETFROM not found"));
                    };
                    let mut rr = none(py);
                    if !cur.rrulelines.is_empty() {
                        let text = string(py, "\n")
                            .call_method1("join", (PyList::new(py, cur.rrulelines.clone())?,))?;
                        let kw = PyDict::new(py);
                        kw.set_item("compatible", true)?;
                        kw.set_item("ignoretz", true)?;
                        kw.set_item("cache", true)?;
                        let rrulestr = super::module_obj(py)?.getattr("rrulestr")?;
                        rr = rrulestr.call((text,), Some(&kw))?;
                    }
                    let isdst = s_eq(&comptype, "DAYLIGHT")?;
                    let comp = comp_cls.call1((from, to, isdst, &cur.tzname, rr))?;
                    comps.push(comp);
                    comptype = none(py);
                } else {
                    return Err(err(py, "invalid component end: ", Some(&value))?);
                }
            } else if comptype.is_truthy()? {
                if is("DTSTART")? {
                    for parm in &parms {
                        if !s_eq(parm, "VALUE=DATE-TIME")? {
                            return Err(err(
                                py,
                                "Unsupported DTSTART param in VTIMEZONE: ",
                                Some(parm),
                            )?);
                        }
                    }
                    cur.rrulelines.push(line.clone());
                    cur.founddtstart = true;
                } else if is("RRULE")? || is("RDATE")? || is("EXRULE")? || is("EXDATE")? {
                    cur.rrulelines.push(line.clone());
                } else if is("TZOFFSETFROM")? {
                    if let Some(p) = parms.first() {
                        let msg = string(py, "unsupported ")
                            .add(&name)?
                            .add(" parm: ")?
                            .add(p)?
                            .add(" ")?;
                        return Err(PyErr::from_value(
                            py.get_type::<PyValueError>().call1((msg,))?,
                        ));
                    }
                    cur.tzoffsetfrom = Some(slf.call_method1("_parse_offset", (&value,))?);
                } else if is("TZOFFSETTO")? {
                    if let Some(p) = parms.first() {
                        return Err(err(py, "unsupported TZOFFSETTO parm: ", Some(p))?);
                    }
                    cur.tzoffsetto = Some(slf.call_method1("_parse_offset", (&value,))?);
                } else if is("TZNAME")? {
                    if let Some(p) = parms.first() {
                        return Err(err(py, "unsupported TZNAME parm: ", Some(p))?);
                    }
                    cur.tzname = value.clone();
                } else if is("COMMENT")? {
                } else {
                    return Err(err(py, "unsupported property: ", Some(&name))?);
                }
            } else if is("TZID")? {
                if let Some(p) = parms.first() {
                    return Err(err(py, "unsupported TZID parm: ", Some(p))?);
                }
                tzid = value.clone();
            } else if is("TZURL")? || is("LAST-MODIFIED")? || is("COMMENT")? {
            } else {
                return Err(err(py, "unsupported property: ", Some(&name))?);
            }
        } else if is("BEGIN")? && s_eq(&value, "VTIMEZONE")? {
            tzid = none(py);
            comps = Vec::new();
            invtz = true;
        }
    }
    Ok(none(py))
}

fn tzical_repr<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let slf = v(a, 0)?;
    let name = slf.getattr("__class__")?.getattr("__name__")?;
    let r = slf.getattr("_s")?.repr()?;
    string(py, "").add(&name)?.add("(")?.add(r)?.add(")")
}

pub(super) fn populate(tz: &Bound<'_, PyModule>, tz_tz: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = tz.py();
    let _ = TZ_MODULE.set(py, tz_tz.clone().unbind());
    let _ = bool_obj;

    let ns = Ns::new(py, TZ, "")?;
    ns.method(
        "__init__",
        "_tzicalvtzcomp.__init__",
        &[
            "self",
            "tzoffsetfrom",
            "tzoffsetto",
            "isdst",
            "tzname",
            "rrule",
        ],
        4,
        vtzcomp_init,
    )?;
    let comp = ns.build("_tzicalvtzcomp", &[], None)?;

    let ns = Ns::new(py, TZ, "")?;
    ns.method(
        "__init__",
        "_tzicalvtz.__init__",
        &["self", "tzid", "comps"],
        2,
        vtz_init,
    )?;
    ns.method(
        "_find_comp",
        "_tzicalvtz._find_comp",
        &["self", "dt"],
        2,
        vtz_find_comp,
    )?;
    ns.method(
        "_find_compdt",
        "_tzicalvtz._find_compdt",
        &["self", "comp", "dt"],
        3,
        vtz_find_compdt,
    )?;
    ns.method(
        "utcoffset",
        "_tzicalvtz.utcoffset",
        &["self", "dt"],
        2,
        vtz_utcoffset,
    )?;
    ns.method("dst", "_tzicalvtz.dst", &["self", "dt"], 2, vtz_dst)?;
    ns.method(
        "tzname",
        "_tzicalvtz.tzname",
        &["self", "dt"],
        2,
        vtz_tzname,
    )?;
    ns.method("__repr__", "_tzicalvtz.__repr__", &["self"], 1, vtz_repr)?;
    ns.set("__reduce__", builtin(py, "object")?.getattr("__reduce__")?)?;
    let vtz = ns.build(
        "_tzicalvtz",
        &[tz_classes(py)?.tzinfo_base.bind(py).clone()],
        None,
    )?;

    let ns = Ns::new(
        py,
        TZ,
        "\n    This object is designed to parse an iCalendar-style ``VTIMEZONE`` structure\n    as set out in `RFC 5545`_ Section 4.6.5 into one or more `tzinfo` objects.\n\n    :param `fileobj`:\n        A file or stream in iCalendar format, which should be UTF-8 encoded\n        with CRLF endings.\n\n    .. _`RFC 5545`: https://tools.ietf.org/html/rfc5545\n    ",
    )?;
    ns.method(
        "__init__",
        "tzical.__init__",
        &["self", "fileobj"],
        2,
        tzical_init,
    )?;
    ns.method("keys", "tzical.keys", &["self"], 1, tzical_keys)?;
    ns.method("get", "tzical.get", &["self", "tzid"], 1, tzical_get)?;
    ns.method(
        "_parse_offset",
        "tzical._parse_offset",
        &["self", "s"],
        2,
        parse_offset,
    )?;
    ns.method(
        "_parse_rfc",
        "tzical._parse_rfc",
        &["self", "s"],
        2,
        tzical_parse_rfc,
    )?;
    ns.method("__repr__", "tzical.__repr__", &["self"], 1, tzical_repr)?;
    let tzical = ns.build("tzical", &[], None)?;

    tz_tz.add("_tzicalvtzcomp", comp)?;
    tz_tz.add("_tzicalvtz", vtz)?;
    tz.add("tzical", &tzical)?;
    tz_tz.add("tzical", tzical)?;
    Ok(())
}
