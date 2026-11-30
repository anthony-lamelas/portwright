//! `rrulestr` and its parser class `_rrulestr`.
//!
//! The text handling goes through the `str` methods of the caller's string, so non-ASCII
//! text, lone surrogates and Unicode case rules behave exactly like CPython's.

use pyo3::exceptions::{PyAttributeError, PyIndexError, PyKeyError, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyCFunction, PyDict, PyList, PySlice, PyTuple};

use super::{builtin, gettz, parse_date, rrule_cls, rruleset_cls, weekdays_tuple};
use crate::mods::tz_core::{bind, bool_obj, none, opt, string, type_name, v, Ns, Obj, Vals};

const MOD: &str = "dateutil.rrule";

fn get<'py>(a: Vals<'_, 'py>, i: usize, py: Python<'py>) -> Obj<'py> {
    opt(a, i).cloned().unwrap_or_else(|| none(py))
}

fn m<'py, A: pyo3::call::PyCallArgs<'py>>(o: &Obj<'py>, name: &str, args: A) -> PyResult<Obj<'py>> {
    o.call_method1(name, args)
}

fn slice<'py>(o: &Obj<'py>, a: Option<i64>, b: Option<i64>) -> PyResult<Obj<'py>> {
    let py = o.py();
    let sl = PySlice::new(
        py,
        a.unwrap_or(0) as isize,
        b.unwrap_or(isize::MAX as i64) as isize,
        1,
    );
    o.get_item(sl)
}

fn idx_of(o: &Obj<'_>) -> PyResult<i64> {
    o.extract()
}

fn unpack_n<'py>(o: &Obj<'py>, n: usize) -> PyResult<Vec<Obj<'py>>> {
    let mut items = Vec::new();
    for x in o.try_iter()? {
        items.push(x?);
        if items.len() > n {
            return Err(PyValueError::new_err(format!(
                "too many values to unpack (expected {n})"
            )));
        }
    }
    if items.len() < n {
        return Err(PyValueError::new_err(format!(
            "not enough values to unpack (expected {n}, got {})",
            items.len()
        )));
    }
    Ok(items)
}

fn freq_map(name: &str) -> Option<i64> {
    [
        "YEARLY", "MONTHLY", "WEEKLY", "DAILY", "HOURLY", "MINUTELY", "SECONDLY",
    ]
    .iter()
    .position(|n| *n == name)
    .map(|p| p as i64)
}

fn weekday_map(name: &str) -> Option<i64> {
    ["MO", "TU", "WE", "TH", "FR", "SA", "SU"]
        .iter()
        .position(|n| *n == name)
        .map(|p| p as i64)
}

/// Value of a `str` as Rust text when it is plain; used for dictionary-style lookups only.
fn lookup_key(o: &Obj<'_>) -> Option<String> {
    o.extract::<String>().ok()
}

fn handle<'py>(
    py: Python<'py>,
    name: &str,
    rrkwargs: &Bound<'py, PyDict>,
    value: &Obj<'py>,
    ignoretz: &Obj<'py>,
    tzinfos: &Obj<'py>,
) -> PyResult<()> {
    let key = name.to_lowercase();
    let int = builtin(py, "int")?;
    match name {
        "INTERVAL" | "COUNT" => {
            rrkwargs.set_item(key, int.call1((value,))?)?;
        }
        "BYSETPOS" | "BYMONTH" | "BYMONTHDAY" | "BYYEARDAY" | "BYEASTER" | "BYWEEKNO"
        | "BYHOUR" | "BYMINUTE" | "BYSECOND" => {
            let mut out = Vec::new();
            for x in m(value, "split", (",",))?.try_iter()? {
                out.push(int.call1((x?,))?);
            }
            rrkwargs.set_item(key, PyList::new(py, out)?)?;
        }
        "FREQ" => {
            let f = lookup_key(value).and_then(|k| freq_map(&k));
            match f {
                Some(f) => rrkwargs.set_item("freq", f)?,
                None => return Err(PyKeyError::new_err((value.clone().unbind(),))),
            }
        }
        "UNTIL" => match parse_date(py, value, ignoretz, tzinfos) {
            Ok(d) => rrkwargs.set_item("until", d)?,
            Err(e) if e.is_instance_of::<PyValueError>(py) => {
                return Err(PyValueError::new_err("invalid until date"))
            }
            Err(e) => return Err(e),
        },
        "WKST" => {
            let f = lookup_key(value).and_then(|k| weekday_map(&k));
            match f {
                Some(f) => rrkwargs.set_item("wkst", f)?,
                None => return Err(PyKeyError::new_err((value.clone().unbind(),))),
            }
        }
        "BYWEEKDAY" | "BYDAY" => {
            let wds = weekdays_tuple(py)?;
            let mut l = Vec::new();
            for wday in m(value, "split", (",",))?.try_iter()? {
                let wday = wday?;
                let (w, n): (Obj<'py>, Obj<'py>);
                if wday.contains("(")? {
                    let splt = m(&wday, "split", ("(",))?;
                    w = splt.get_item(0)?;
                    let tail = slice(&splt.get_item(1)?, None, Some(-1))?;
                    n = int.call1((tail,))?;
                } else if wday.len()? > 0 {
                    let len = wday.len()?;
                    let mut i = 0usize;
                    let digits = "+-0123456789";
                    for k in 0..len {
                        i = k;
                        let ch = wday.get_item(k)?;
                        if !string(py, digits).contains(&ch)? {
                            break;
                        }
                    }
                    let head = slice(&wday, None, Some(i as i64))?;
                    w = slice(&wday, Some(i as i64), None)?;
                    n = if head.is_truthy()? {
                        int.call1((head,))?
                    } else {
                        none(py)
                    };
                } else {
                    return Err(PyValueError::new_err(
                        "Invalid (empty) BYDAY specification.",
                    ));
                }
                let idx = lookup_key(&w).and_then(|k| weekday_map(&k));
                let Some(idx) = idx else {
                    return Err(PyKeyError::new_err((w.unbind(),)));
                };
                l.push(wds.get_item(idx)?.call1((n,))?);
            }
            rrkwargs.set_item("byweekday", PyList::new(py, l)?)?;
        }
        _ => return Err(PyAttributeError::new_err(name.to_string())),
    }
    Ok(())
}

fn parse_rfc_rrule<'py>(
    py: Python<'py>,
    line: &Obj<'py>,
    dtstart: &Obj<'py>,
    cache: &Obj<'py>,
    ignoretz: &Obj<'py>,
    tzinfos: &Obj<'py>,
) -> PyResult<Obj<'py>> {
    let mut value = line.clone();
    if idx_of(&m(line, "find", (":",))?)? != -1 {
        let parts = unpack_n(&m(line, "split", (":",))?, 2)?;
        let rule = string(py, "RRULE");
        if parts[0]
            .rich_compare(&rule, pyo3::pyclass::CompareOp::Ne)?
            .is_truthy()?
        {
            return Err(PyValueError::new_err("unknown parameter name"));
        }
        value = parts[1].clone();
    }
    let rrkwargs = PyDict::new(py);
    for pair in m(&value, "split", (";",))?.try_iter()? {
        let kv = unpack_n(&m(&pair?, "split", ("=",))?, 2)?;
        let name = m(&kv[0], "upper", ())?;
        let val = m(&kv[1], "upper", ())?;
        let r = match name.extract::<String>() {
            Ok(n) => handle(py, &n, &rrkwargs, &val, ignoretz, tzinfos),
            Err(_) => Err(PyAttributeError::new_err("handler")),
        };
        if let Err(e) = r {
            if e.is_instance_of::<PyAttributeError>(py) {
                let msg = string(py, "unknown parameter '").add(&name)?.add("'")?;
                return Err(PyErr::from_value(
                    py.get_type::<PyValueError>().call1((msg,))?,
                ));
            }
            if e.is_instance_of::<PyKeyError>(py) || e.is_instance_of::<PyValueError>(py) {
                let msg = string(py, "invalid '").add(&name)?.add("': ")?.add(&val)?;
                return Err(PyErr::from_value(
                    py.get_type::<PyValueError>().call1((msg,))?,
                ));
            }
            return Err(e);
        }
    }
    let kw = PyDict::new(py);
    kw.set_item("dtstart", dtstart)?;
    kw.set_item("cache", cache)?;
    kw.update(rrkwargs.as_mapping())?;
    rrule_cls(py)?.call((), Some(&kw))
}

fn parse_date_value<'py>(
    py: Python<'py>,
    date_value: &Obj<'py>,
    parms: &[Obj<'py>],
    rule_tzids: &Obj<'py>,
    ignoretz: &Obj<'py>,
    tzids: &Obj<'py>,
    tzinfos: &Obj<'py>,
) -> PyResult<Vec<Obj<'py>>> {
    let mut datevals = Vec::new();
    let mut value_found = false;
    let mut tzid: Obj<'py> = none(py);
    for parm in parms {
        if m(parm, "startswith", ("TZID=",))?.is_truthy()? {
            let last = m(parm, "split", ("TZID=",))?.get_item(-1)?;
            let tzkey = match rule_tzids.get_item(last) {
                Ok(k) => k,
                Err(e) if e.is_instance_of::<PyKeyError>(py) => continue,
                Err(e) => return Err(e),
            };
            let lookup: Obj<'py> = if tzids.is_none() {
                gettz(py)?
            } else if builtin(py, "callable")?.call1((tzids,))?.is_truthy()? {
                tzids.clone()
            } else {
                match tzids.getattr("get") {
                    Ok(g) => g,
                    Err(e) if e.is_instance_of::<PyAttributeError>(py) => {
                        let msg = string(py, "tzids must be a callable, mapping, or None, not ")
                            .add(tzids.str()?)?;
                        return Err(PyErr::from_value(
                            py.get_type::<PyValueError>().call1((msg,))?,
                        ));
                    }
                    Err(e) => return Err(e),
                }
            };
            tzid = lookup.call1((tzkey,))?;
            continue;
        }
        let ok = ["VALUE=DATE-TIME", "VALUE=DATE"]
            .iter()
            .map(|s| {
                parm.rich_compare(*s, pyo3::pyclass::CompareOp::Eq)?
                    .is_truthy()
            })
            .collect::<PyResult<Vec<bool>>>()?
            .contains(&true);
        if !ok {
            let msg = string(py, "unsupported parm: ").add(parm)?;
            return Err(PyErr::from_value(
                py.get_type::<PyValueError>().call1((msg,))?,
            ));
        }
        if value_found {
            let msg = string(py, "Duplicate value parameter found in: ").add(parm)?;
            return Err(PyErr::from_value(
                py.get_type::<PyValueError>().call1((msg,))?,
            ));
        }
        value_found = true;
    }
    for datestr in m(date_value, "split", (",",))?.try_iter()? {
        let mut date = parse_date(py, &datestr?, ignoretz, tzinfos)?;
        if !tzid.is_none() {
            if date.getattr("tzinfo")?.is_none() {
                let kw = PyDict::new(py);
                kw.set_item("tzinfo", &tzid)?;
                date = date.call_method("replace", (), Some(&kw))?;
            } else {
                return Err(PyValueError::new_err(
                    "DTSTART/EXDATE specifies multiple timezone",
                ));
            }
        }
        datevals.push(date);
    }
    Ok(datevals)
}

fn val_err<'py>(py: Python<'py>, prefix: &str, tail: &Obj<'py>) -> PyResult<PyErr> {
    let msg = string(py, prefix).add(tail)?;
    Ok(PyErr::from_value(
        py.get_type::<PyValueError>().call1((msg,))?,
    ))
}

fn type_str_err(s: &Obj<'_>) -> PyErr {
    let t = type_name(s);
    if ["bytes", "bytearray", "memoryview"].contains(&t.as_str()) {
        PyTypeError::new_err("cannot use a string pattern on a bytes-like object")
    } else {
        PyTypeError::new_err(format!("expected string or bytes-like object, got '{t}'"))
    }
}

fn parse_rfc<'py>(py: Python<'py>, a: Vals<'_, 'py>) -> PyResult<Obj<'py>> {
    let s0 = v(a, 1)?.clone();
    let dtstart = get(a, 2, py);
    let cache = opt(a, 3).cloned().unwrap_or_else(|| bool_obj(py, false));
    let mut unfold = opt(a, 4).cloned().unwrap_or_else(|| bool_obj(py, false));
    let mut forceset = opt(a, 5).cloned().unwrap_or_else(|| bool_obj(py, false));
    let compatible = opt(a, 6).cloned().unwrap_or_else(|| bool_obj(py, false));
    let ignoretz = opt(a, 7).cloned().unwrap_or_else(|| bool_obj(py, false));
    let tzids = get(a, 8, py);
    let tzinfos = get(a, 9, py);
    let mut dtstart = dtstart;
    if compatible.is_truthy()? {
        forceset = bool_obj(py, true);
        unfold = bool_obj(py, true);
    }
    // re.findall('TZID=(?P<name>[^:]+):', s)
    if !s0.is_instance_of::<pyo3::types::PyString>() {
        return Err(type_str_err(&s0));
    }
    let tzid_names = PyDict::new(py);
    let mut pos: i64 = 0;
    loop {
        let p = idx_of(&m(&s0, "find", ("TZID=", pos))?)?;
        if p < 0 {
            break;
        }
        let q = idx_of(&m(&s0, "find", (":", p + 5))?)?;
        if q < 0 {
            break;
        }
        if q == p + 5 {
            pos = p + 1;
            continue;
        }
        let name = slice(&s0, Some(p + 5), Some(q))?;
        tzid_names.set_item(m(&name, "upper", ())?, name)?;
        pos = q + 1;
    }
    let s = m(&s0, "upper", ())?;
    if !m(&s, "strip", ())?.is_truthy()? {
        return Err(PyValueError::new_err("empty string"));
    }
    let mut lines: Vec<Obj<'py>> = Vec::new();
    if unfold.is_truthy()? {
        for l in m(&s, "splitlines", ())?.try_iter()? {
            lines.push(l?);
        }
        let mut i = 0usize;
        while i < lines.len() {
            let line = m(&lines[i], "rstrip", ())?;
            if !line.is_truthy()? {
                lines.remove(i);
            } else if i > 0
                && line
                    .get_item(0)?
                    .rich_compare(" ", pyo3::pyclass::CompareOp::Eq)?
                    .is_truthy()?
            {
                let joined = lines[i - 1].add(slice(&line, Some(1), None)?)?;
                lines[i - 1] = joined;
                lines.remove(i);
            } else {
                // `line` was rstripped, but only the unfolding uses the stripped text.
                lines[i] = lines[i].clone();
                i += 1;
            }
        }
    } else {
        for l in m(&s, "split", ())?.try_iter()? {
            lines.push(l?);
        }
    }
    if !forceset.is_truthy()?
        && lines.len() == 1
        && (idx_of(&m(&s, "find", (":",))?)? == -1
            || m(&s, "startswith", ("RRULE:",))?.is_truthy()?)
    {
        return parse_rfc_rrule(py, &lines[0], &dtstart, &cache, &ignoretz, &tzinfos);
    }
    let mut rrulevals: Vec<Obj<'py>> = Vec::new();
    let mut rdatevals: Vec<Obj<'py>> = Vec::new();
    let mut exrulevals: Vec<Obj<'py>> = Vec::new();
    let mut exdatevals: Vec<Obj<'py>> = Vec::new();
    let tzid_names = tzid_names.into_any();
    for line in &lines {
        if !line.is_truthy()? {
            continue;
        }
        let (name, value): (Obj<'py>, Obj<'py>);
        if idx_of(&m(line, "find", (":",))?)? == -1 {
            name = string(py, "RRULE");
            value = line.clone();
        } else {
            let parts = m(line, "split", (":", 1))?;
            name = parts.get_item(0)?;
            value = parts.get_item(1)?;
        }
        let parms_all = m(&name, "split", (";",))?;
        let name = parms_all.get_item(0)?;
        let mut parms: Vec<Obj<'py>> = Vec::new();
        for p in parms_all.try_iter()?.skip(1) {
            parms.push(p?);
        }
        let is = |n: &str| -> PyResult<bool> {
            name.rich_compare(n, pyo3::pyclass::CompareOp::Eq)?
                .is_truthy()
        };
        if is("RRULE")? {
            for parm in &parms {
                if m(parm, "startswith", ("X-",))?.is_truthy()? {
                    continue;
                }
                return Err(val_err(py, "unsupported RRULE parm: ", parm)?);
            }
            rrulevals.push(value);
        } else if is("RDATE")? {
            for parm in &parms {
                if !parm
                    .rich_compare("VALUE=DATE-TIME", pyo3::pyclass::CompareOp::Eq)?
                    .is_truthy()?
                {
                    return Err(val_err(py, "unsupported RDATE parm: ", parm)?);
                }
            }
            rdatevals.push(value);
        } else if is("EXRULE")? {
            if let Some(parm) = parms.first() {
                return Err(val_err(py, "unsupported EXRULE parm: ", parm)?);
            }
            exrulevals.push(value);
        } else if is("EXDATE")? {
            exdatevals.extend(parse_date_value(
                py,
                &value,
                &parms,
                &tzid_names,
                &ignoretz,
                &tzids,
                &tzinfos,
            )?);
        } else if is("DTSTART")? {
            let dtvals =
                parse_date_value(py, &value, &parms, &tzid_names, &ignoretz, &tzids, &tzinfos)?;
            if dtvals.len() != 1 {
                return Err(val_err(py, "Multiple DTSTART values specified:", &value)?);
            }
            dtstart = dtvals[0].clone();
        } else {
            return Err(val_err(py, "unsupported property: ", &name)?);
        }
    }
    if forceset.is_truthy()?
        || rrulevals.len() > 1
        || !rdatevals.is_empty()
        || !exrulevals.is_empty()
        || !exdatevals.is_empty()
    {
        let kw = PyDict::new(py);
        kw.set_item("cache", &cache)?;
        let rset = rruleset_cls(py)?.call((), Some(&kw))?;
        for value in &rrulevals {
            let r = parse_rfc_rrule(
                py,
                value,
                &dtstart,
                &bool_obj(py, false),
                &ignoretz,
                &tzinfos,
            )?;
            rset.call_method1("rrule", (r,))?;
        }
        for value in &rdatevals {
            for datestr in m(value, "split", (",",))?.try_iter()? {
                let d = parse_date(py, &datestr?, &ignoretz, &tzinfos)?;
                rset.call_method1("rdate", (d,))?;
            }
        }
        for value in &exrulevals {
            let r = parse_rfc_rrule(
                py,
                value,
                &dtstart,
                &bool_obj(py, false),
                &ignoretz,
                &tzinfos,
            )?;
            rset.call_method1("exrule", (r,))?;
        }
        for value in &exdatevals {
            rset.call_method1("exdate", (value,))?;
        }
        if compatible.is_truthy()? && dtstart.is_truthy()? {
            rset.call_method1("rdate", (&dtstart,))?;
        }
        Ok(rset)
    } else {
        let first = rrulevals
            .first()
            .ok_or_else(|| PyIndexError::new_err("list index out of range"))?;
        parse_rfc_rrule(py, first, &dtstart, &cache, &ignoretz, &tzinfos)
    }
}

const PARSE_RFC: &[&str] = &[
    "self",
    "s",
    "dtstart",
    "cache",
    "unfold",
    "forceset",
    "compatible",
    "ignoretz",
    "tzids",
    "tzinfos",
];

pub(super) fn populate(module: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = module.py();
    let ns = Ns::new(py, MOD, RRULESTR_DOC)?;
    ns.method(
        "_parse_rfc",
        "_rrulestr._parse_rfc",
        PARSE_RFC,
        2,
        parse_rfc,
    )?;
    ns.method(
        "_parse_rfc_rrule",
        "_rrulestr._parse_rfc_rrule",
        &["self", "line", "dtstart", "cache", "ignoretz", "tzinfos"],
        2,
        |py, a| {
            let f = bool_obj(py, false);
            parse_rfc_rrule(
                py,
                v(a, 1)?,
                &get(a, 2, py),
                &opt(a, 3).cloned().unwrap_or_else(|| f.clone()),
                &opt(a, 4).cloned().unwrap_or(f),
                &get(a, 5, py),
            )
        },
    )?;
    ns.method(
        "_parse_date_value",
        "_rrulestr._parse_date_value",
        &[
            "self",
            "date_value",
            "parms",
            "rule_tzids",
            "ignoretz",
            "tzids",
            "tzinfos",
        ],
        7,
        |py, a| {
            let mut parms = Vec::new();
            for p in v(a, 2)?.try_iter()? {
                parms.push(p?);
            }
            let r = parse_date_value(py, v(a, 1)?, &parms, v(a, 3)?, v(a, 4)?, v(a, 5)?, v(a, 6)?)?;
            Ok(PyList::new(py, r)?.into_any())
        },
    )?;
    let call = PyCFunction::new_closure(
        py,
        None,
        None,
        |args: &Bound<'_, PyTuple>, kwargs: Option<&Bound<'_, PyDict>>| -> PyResult<Py<PyAny>> {
            let py = args.py();
            if args.len() < 2 {
                let _ = bind("_rrulestr.__call__", &["self", "s"], 2, args, None)?;
            }
            if args.len() > 2 {
                return Err(PyTypeError::new_err(format!(
                    "_rrulestr.__call__() takes 2 positional arguments but {} were given",
                    args.len()
                )));
            }
            let slf = args.get_item(0)?;
            let s = args.get_item(1)?;
            let kw = kwargs.cloned();
            let r = slf.call_method("_parse_rfc", (s,), kw.as_ref())?;
            let _ = py;
            Ok(r.unbind())
        },
    )?;
    ns.set(
        "__call__",
        crate::mods::tz_core::method_from(py, call.into_any())?,
    )?;
    let fm = PyDict::new(py);
    for (i, n) in [
        "YEARLY", "MONTHLY", "WEEKLY", "DAILY", "HOURLY", "MINUTELY", "SECONDLY",
    ]
    .iter()
    .enumerate()
    {
        fm.set_item(*n, i as i64)?;
    }
    ns.set("_freq_map", fm)?;
    let wm = PyDict::new(py);
    for (i, n) in ["MO", "TU", "WE", "TH", "FR", "SA", "SU"]
        .iter()
        .enumerate()
    {
        wm.set_item(*n, i as i64)?;
    }
    ns.set("_weekday_map", wm)?;
    let cls = ns.build("_rrulestr", &[], None)?;
    module.add("_rrulestr", &cls)?;
    module.add("rrulestr", cls.call0()?)?;
    Ok(())
}

const RRULESTR_DOC: &str =
    " Parses a string representation of a recurrence rule or set of\n    recurrence rules.\n";
