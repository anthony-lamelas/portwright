//! `sqlparse.filters.reindent` and `sqlparse.filters.aligned_indent`.
//!
//! The filters drive the tree through its Python methods, in the original's order, so
//! subclasses and caller-built objects behave as they do in Python.

use pyo3::exceptions::{PyAttributeError, PyIndexError, PyStopIteration};
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList, PyModule, PyString, PyTuple};
use sqlparse_port_core::filters::line_len_step;

use super::{kw, set_tokens, sql_attr, ttype};
use crate::utils::{chars_of, unpack};

type Obj<'py> = Bound<'py, PyAny>;

fn int<'py>(py: Python<'py>, n: i64) -> PyResult<Obj<'py>> {
    Ok(n.into_pyobject(py)?.into_any())
}

fn tt<'py>(py: Python<'py>, path: &[&str]) -> PyResult<Obj<'py>> {
    ttype(py, path)
}

fn whitespace<'py>(py: Python<'py>) -> PyResult<Obj<'py>> {
    tt(py, &["Text", "Whitespace"])
}

fn ws_token<'py>(py: Python<'py>, value: Obj<'py>) -> PyResult<Obj<'py>> {
    sql_attr(py, "Token")?.call1((whitespace(py)?, value))
}

fn str_token<'py>(py: Python<'py>, value: &str) -> PyResult<Obj<'py>> {
    ws_token(py, PyString::new(py, value).into_any())
}

fn tuple<'py>(py: Python<'py>, items: &[Obj<'py>]) -> PyResult<Obj<'py>> {
    Ok(PyTuple::new(py, items)?.into_any())
}

fn pair<'py>(r: &Obj<'py>) -> PyResult<(Obj<'py>, Obj<'py>)> {
    let mut v = unpack(r, 2)?;
    let b = v.pop().ok_or_else(|| PyIndexError::new_err("unpack"))?;
    let a = v.pop().ok_or_else(|| PyIndexError::new_err("unpack"))?;
    Ok((a, b))
}

fn next_by<'py>(tlist: &Obj<'py>, items: &[(&str, Obj<'py>)]) -> PyResult<(Obj<'py>, Obj<'py>)> {
    let k = kw(tlist.py(), items)?;
    pair(&tlist.call_method("token_next_by", (), Some(&k))?)
}

fn token_prev_raw<'py>(tlist: &Obj<'py>, idx: &Obj<'py>) -> PyResult<(Obj<'py>, Obj<'py>)> {
    let k = PyDict::new(tlist.py());
    k.set_item("skip_ws", false)?;
    pair(&tlist.call_method("token_prev", (idx,), Some(&k))?)
}

fn token_next_raw<'py>(tlist: &Obj<'py>, idx: &Obj<'py>) -> PyResult<(Obj<'py>, Obj<'py>)> {
    let k = PyDict::new(tlist.py());
    k.set_item("skip_ws", false)?;
    pair(&tlist.call_method("token_next", (idx,), Some(&k))?)
}

fn tokens_list<'py>(tlist: &Obj<'py>) -> PyResult<Bound<'py, PyList>> {
    crate::utils::tokens_as_list(tlist.getattr("tokens")?)
}

fn insert_at_front<'py>(tlist: &Obj<'py>, token: Obj<'py>) -> PyResult<()> {
    let list = tokens_list(tlist)?;
    list.insert(0, token)?;
    set_tokens(tlist, &list)
}

fn delete_token(tlist: &Obj<'_>, idx: &Obj<'_>) -> PyResult<()> {
    let list = tokens_list(tlist)?;
    list.as_any().del_item(idx)?;
    set_tokens(tlist, &list)
}

fn add_attr(slf: &Obj<'_>, name: &str, n: &Obj<'_>) -> PyResult<()> {
    let v = slf.getattr(name)?.add(n)?;
    slf.setattr(name, v)
}

fn sub_attr(slf: &Obj<'_>, name: &str, n: &Obj<'_>) -> PyResult<()> {
    let v = slf.getattr(name)?.sub(n)?;
    slf.setattr(name, v)
}

/// `with offset(filter, n): body`; like the original, nothing is restored on error.
fn with_attr<'py, T>(
    slf: &Obj<'py>,
    name: &str,
    n: &Obj<'py>,
    body: impl FnOnce() -> PyResult<T>,
) -> PyResult<T> {
    add_attr(slf, name, n)?;
    let r = body()?;
    sub_attr(slf, name, n)?;
    Ok(r)
}

fn dispatch(slf: &Obj<'_>, tlist: &Obj<'_>) -> PyResult<()> {
    let py = slf.py();
    let name = format!("_process_{}", tlist.get_type().name()?).to_lowercase();
    let default = slf.getattr("_process_default");
    let func = match slf.getattr(name.as_str()) {
        Ok(f) => f,
        Err(e) if e.is_instance_of::<PyAttributeError>(py) => default?,
        Err(e) => return Err(e),
    };
    func.call1((tlist,))?;
    Ok(())
}

fn next_item<'py>(it: &mut Bound<'py, pyo3::types::PyIterator>) -> PyResult<Obj<'py>> {
    match it.next() {
        Some(r) => r,
        None => Err(PyStopIteration::new_err(())),
    }
}

fn first_flat<'py>(token: &Obj<'py>) -> PyResult<Obj<'py>> {
    let mut it = token.call_method0("flatten")?.try_iter()?;
    next_item(&mut it)
}

fn value_len(token: &Obj<'_>) -> PyResult<usize> {
    token.getattr("value")?.len()
}

fn str_of(o: &Obj<'_>) -> PyResult<String> {
    Ok(chars_of(&o.str()?)?.into_iter().collect())
}

/// Python's `getattr` fetch of a sql class (`sql.Function`, ...).
fn sql_cls<'py>(py: Python<'py>, name: &str) -> PyResult<Obj<'py>> {
    sql_attr(py, name)
}

fn keyword_ttype<'py>(py: Python<'py>, sub: Option<&str>) -> PyResult<Obj<'py>> {
    match sub {
        Some(s) => tt(py, &["Keyword", s]),
        None => tt(py, &["Keyword"]),
    }
}

// ---------------------------------------------------------------------------------------
// ReindentFilter

#[pyclass(
    name = "ReindentFilter",
    module = "sqlparse.filters.reindent",
    subclass,
    dict,
    weakref
)]
pub struct ReindentFilter;

fn leading_ws<'py>(slf: &Obj<'py>) -> PyResult<Obj<'py>> {
    let off = slf.getattr("offset")?;
    let prod = slf.getattr("indent")?.mul(slf.getattr("width")?)?;
    off.add(prod)
}

fn current_line_len(slf: &Obj<'_>, token: &Obj<'_>) -> PyResult<usize> {
    let curr = slf.getattr("_curr_stmt")?;
    let mut length = 0usize;
    let mut node = token.clone();
    loop {
        if node.is(&curr) {
            break;
        }
        let parent = node.getattr("parent")?;
        if parent.is_none() {
            break;
        }
        let toks = parent.getattr("tokens")?;
        let idx: usize = toks.call_method1("index", (&node,))?.extract()?;
        let mut stack: Vec<Obj<'_>> = toks.try_iter()?.take(idx).collect::<PyResult<Vec<_>>>()?;
        while let Some(prev) = stack.pop() {
            if prev.getattr("is_group")?.is_truthy()? {
                for t in prev.getattr("tokens")?.try_iter()? {
                    stack.push(t?);
                }
                continue;
            }
            let value = prev.getattr("value")?;
            let text: String = match value.cast::<PyString>() {
                Ok(s) => chars_of(s)?.into_iter().collect(),
                Err(_) => str_of(&value)?,
            };
            if text.is_empty() {
                continue;
            }
            match line_len_step(&text, length) {
                Ok(l) => length = l,
                Err(w) => return Ok(w),
            }
        }
        node = parent;
    }
    Ok(length)
}

fn get_offset(slf: &Obj<'_>, token: &Obj<'_>) -> PyResult<i64> {
    let cur = i64::try_from(current_line_len(slf, token)?).unwrap_or(i64::MAX);
    let ws = leading_ws(slf)?;
    let l: i64 = slf.getattr("char")?.mul(ws)?.len()?.try_into().unwrap_or(0);
    Ok(cur - l)
}

/// An argument that is either omitted or an explicit object (even `None`).
enum Given {
    Absent,
    Value(Py<PyAny>),
}

impl Given {
    fn into_obj(self, py: Python<'_>) -> Option<Obj<'_>> {
        match self {
            Given::Absent => None,
            Given::Value(v) => Some(v.into_bound(py)),
        }
    }
}

impl<'a, 'py> FromPyObject<'a, 'py> for Given {
    type Error = PyErr;

    fn extract(ob: Borrowed<'a, 'py, PyAny>) -> Result<Self, Self::Error> {
        Ok(Given::Value(ob.to_owned().unbind()))
    }
}

fn nl_token<'py>(slf: &Obj<'py>, offset: Option<Obj<'py>>) -> PyResult<Obj<'py>> {
    let py = slf.py();
    let off = match offset {
        Some(o) => o,
        None => int(py, 0)?,
    };
    let total = leading_ws(slf)?.add(off)?;
    let k = if total.gt(0)? { total } else { int(py, 0)? };
    let text = slf.getattr("n")?.add(slf.getattr("char")?.mul(k)?)?;
    ws_token(py, text)
}

fn nl_i64<'py>(slf: &Obj<'py>, offset: i64) -> PyResult<Obj<'py>> {
    nl_token(slf, Some(int(slf.py(), offset)?))
}

fn re_next_token<'py>(
    slf: &Obj<'py>,
    tlist: &Obj<'py>,
    idx: Obj<'py>,
) -> PyResult<(Obj<'py>, Obj<'py>)> {
    let py = slf.py();
    let words = [
        "FROM",
        "STRAIGHT_JOIN$",
        "JOIN$",
        "AND",
        "OR",
        "GROUP BY",
        "ORDER BY",
        "UNION",
        "VALUES",
        "SET",
        "BETWEEN",
        "EXCEPT",
        "HAVING",
        "LIMIT",
    ];
    let words = PyTuple::new(py, words)?.into_any();
    let m = tuple(
        py,
        &[
            keyword_ttype(py, None)?,
            words,
            PyModule::import(py, "builtins")?.getattr("True")?,
        ],
    )?;
    let (mut tidx, mut token) = next_by(tlist, &[("m", m.clone()), ("idx", idx)])?;
    if token.is_truthy()? && token.getattr("normalized")?.eq("BETWEEN")? {
        (tidx, token) = re_next_token(slf, tlist, tidx)?;
        if token.is_truthy()? && token.getattr("normalized")?.eq("AND")? {
            (tidx, token) = re_next_token(slf, tlist, tidx)?;
        }
    }
    Ok((tidx, token))
}

fn re_split_kwds<'py>(slf: &Obj<'py>, tlist: &Obj<'py>) -> PyResult<()> {
    let py = slf.py();
    let (mut tidx, mut token) = re_next_token(slf, tlist, int(py, -1)?)?;
    while token.is_truthy()? {
        let (pidx, prev) = token_prev_raw(tlist, &tidx)?;
        let uprev = prev.str()?.to_string();
        let mut t: i64 = tidx.extract()?;
        if prev.is_truthy()? && prev.getattr("is_whitespace")?.is_truthy()? {
            delete_token(tlist, &pidx)?;
            t -= 1;
        }
        if !(uprev.ends_with('\n') || uprev.ends_with('\r')) {
            tlist.call_method1("insert_before", (t, nl_i64(slf, 0)?))?;
            t += 1;
        }
        (tidx, token) = re_next_token(slf, tlist, int(py, t)?)?;
    }
    Ok(())
}

fn re_split_statements<'py>(slf: &Obj<'py>, tlist: &Obj<'py>) -> PyResult<()> {
    let py = slf.py();
    let ttypes = tuple(
        py,
        &[
            keyword_ttype(py, Some("DML"))?,
            keyword_ttype(py, Some("DDL"))?,
        ],
    )?;
    let (mut tidx, mut token) = next_by(tlist, &[("t", ttypes.clone())])?;
    while token.is_truthy()? {
        let (pidx, prev) = token_prev_raw(tlist, &tidx)?;
        let mut t: i64 = tidx.extract()?;
        if prev.is_truthy()? && prev.getattr("is_whitespace")?.is_truthy()? {
            delete_token(tlist, &pidx)?;
            t -= 1;
        }
        if prev.is_truthy()? {
            tlist.call_method1("insert_before", (t, nl_i64(slf, 0)?))?;
            t += 1;
        }
        (tidx, token) = next_by(tlist, &[("t", ttypes.clone()), ("idx", int(py, t)?)])?;
    }
    Ok(())
}

fn sublists<'py>(tlist: &Obj<'py>) -> PyResult<Bound<'py, pyo3::types::PyIterator>> {
    tlist.call_method0("get_sublists")?.try_iter()
}

fn re_process_default<'py>(slf: &Obj<'py>, tlist: &Obj<'py>, stmts: bool) -> PyResult<()> {
    if stmts {
        re_split_statements(slf, tlist)?;
    }
    re_split_kwds(slf, tlist)?;
    for sgroup in sublists(tlist)? {
        dispatch(slf, &sgroup?)?;
    }
    Ok(())
}

fn str_join<'py>(items: &Obj<'py>) -> PyResult<String> {
    let mut out = String::new();
    for x in items.try_iter()? {
        out.push_str(&str_of(&x?)?);
    }
    Ok(out)
}

#[pymethods]
impl ReindentFilter {
    fn __reduce__<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyTuple>> {
        crate::utils::reduce_with_dict(slf.as_any())
    }

    #[new]
    #[pyo3(signature = (*_args, **_kwargs))]
    fn new(_args: &Bound<'_, PyTuple>, _kwargs: Option<&Bound<'_, PyDict>>) -> Self {
        Self
    }

    #[pyo3(signature = (width=None, char=None, wrap_after=None, n=None, comma_first=None,
        indent_after_first=None, indent_columns=None, compact=None))]
    #[allow(clippy::too_many_arguments, reason = "mirrors the original signature")]
    fn __init__<'py>(
        slf_: &Bound<'py, Self>,
        width: Option<Obj<'py>>,
        char: Option<Obj<'py>>,
        wrap_after: Option<Obj<'py>>,
        n: Option<Obj<'py>>,
        comma_first: Option<Obj<'py>>,
        indent_after_first: Option<Obj<'py>>,
        indent_columns: Option<Obj<'py>>,
        compact: Option<Obj<'py>>,
    ) -> PyResult<()> {
        let slf = slf_.as_any();
        let py = slf.py();
        let or = |v: Option<Obj<'py>>, d: Obj<'py>| v.unwrap_or(d);
        let s = |t: &str| -> Obj<'py> { PyString::new(py, t).into_any() };
        let b = |v: bool| -> Obj<'py> { pyo3::types::PyBool::new(py, v).to_owned().into_any() };
        slf.setattr("n", or(n, s("\n")))?;
        slf.setattr("width", or(width, int(py, 2)?))?;
        slf.setattr("char", or(char, s(" ")))?;
        let iaf = or(indent_after_first, b(false));
        slf.setattr("indent", i64::from(iaf.is_truthy()?))?;
        slf.setattr("offset", 0)?;
        slf.setattr("wrap_after", or(wrap_after, int(py, 0)?))?;
        slf.setattr("comma_first", or(comma_first, b(false)))?;
        slf.setattr("indent_columns", or(indent_columns, b(false)))?;
        slf.setattr("compact", or(compact, b(false)))?;
        slf.setattr("_curr_stmt", py.None())?;
        slf.setattr("_last_stmt", py.None())?;
        slf.setattr("_last_func", py.None())?;
        Ok(())
    }

    #[getter]
    fn leading_ws<'py>(slf_: &Bound<'py, Self>) -> PyResult<Obj<'py>> {
        let slf = slf_.as_any();
        leading_ws(slf)
    }

    fn _current_line_len(slf_: &Bound<'_, Self>, token: &Obj<'_>) -> PyResult<usize> {
        let slf = slf_.as_any();
        current_line_len(slf, token)
    }

    fn _get_offset(slf_: &Bound<'_, Self>, token: &Obj<'_>) -> PyResult<i64> {
        let slf = slf_.as_any();
        get_offset(slf, token)
    }

    #[pyo3(signature = (offset=Given::Absent))]
    fn nl<'py>(slf_: &Bound<'py, Self>, offset: Given) -> PyResult<Obj<'py>> {
        let slf = slf_.as_any();
        // An explicit `None` is an argument, not the default (it fails in the addition).
        nl_token(slf, offset.into_obj(slf.py()))
    }

    #[pyo3(signature = (tlist, idx=None))]
    fn _next_token<'py>(
        slf_: &Bound<'py, Self>,
        tlist: &Obj<'py>,
        idx: Option<Obj<'py>>,
    ) -> PyResult<Obj<'py>> {
        let slf = slf_.as_any();
        let py = slf.py();
        let idx = match idx {
            Some(i) => i,
            None => int(py, -1)?,
        };
        let (a, b) = re_next_token(slf, tlist, idx)?;
        tuple(py, &[a, b])
    }

    fn _split_kwds(slf_: &Bound<'_, Self>, tlist: &Obj<'_>) -> PyResult<()> {
        let slf = slf_.as_any();
        re_split_kwds(slf, tlist)
    }

    fn _split_statements(slf_: &Bound<'_, Self>, tlist: &Obj<'_>) -> PyResult<()> {
        let slf = slf_.as_any();
        re_split_statements(slf, tlist)
    }

    fn _process(slf_: &Bound<'_, Self>, tlist: &Obj<'_>) -> PyResult<()> {
        let slf = slf_.as_any();
        dispatch(slf, tlist)
    }

    fn _process_where<'py>(slf_: &Bound<'py, Self>, tlist: &Obj<'py>) -> PyResult<()> {
        let slf = slf_.as_any();
        let py = slf.py();
        let m = tuple(
            py,
            &[
                keyword_ttype(py, None)?,
                PyString::new(py, "WHERE").into_any(),
            ],
        )?;
        let (tidx, token) = next_by(tlist, &[("m", m)])?;
        if !token.is_truthy()? {
            return Ok(());
        }
        tlist.call_method1("insert_before", (tidx, nl_i64(slf, 0)?))?;
        with_attr(slf, "indent", &int(py, 1)?, || {
            re_process_default(slf, tlist, true)
        })
    }

    fn _process_parenthesis<'py>(slf_: &Bound<'py, Self>, tlist: &Obj<'py>) -> PyResult<()> {
        let slf = slf_.as_any();
        let py = slf.py();
        let ttypes = tuple(
            py,
            &[
                keyword_ttype(py, Some("DML"))?,
                keyword_ttype(py, Some("DDL"))?,
            ],
        )?;
        let (_, is_dml_dll) = next_by(tlist, &[("t", ttypes)])?;
        let m_open = sql_cls(py, "Parenthesis")?.getattr("M_OPEN")?;
        let (_, first) = next_by(tlist, &[("m", m_open)])?;
        if first.is_none() {
            return Ok(());
        }
        let dml = is_dml_dll.is_truthy()?;
        with_attr(slf, "indent", &int(py, i64::from(dml))?, || {
            if dml {
                insert_at_front(tlist, nl_i64(slf, 0)?)?;
            }
            let n = int(py, get_offset(slf, &first)? + 1)?;
            with_attr(slf, "offset", &n, || re_process_default(slf, tlist, !dml))
        })
    }

    fn _process_function<'py>(slf_: &Bound<'py, Self>, tlist: &Obj<'py>) -> PyResult<()> {
        let slf = slf_.as_any();
        slf.setattr("_last_func", tlist.get_item(0)?)?;
        re_process_default(slf, tlist, true)
    }

    fn _process_identifierlist<'py>(slf_: &Bound<'py, Self>, tlist: &Obj<'py>) -> PyResult<()> {
        let slf = slf_.as_any();
        let py = slf.py();
        let ids = PyList::new(
            py,
            tlist
                .call_method0("get_identifiers")?
                .try_iter()?
                .collect::<PyResult<Vec<_>>>()?,
        )?;
        let tab = slf.getattr("char")?.eq("\t")?;
        let num_offset = if slf.getattr("indent_columns")?.is_truthy()? {
            first_flat(&ids.get_item(0)?)?;
            if tab {
                int(py, 1)?
            } else {
                slf.getattr("width")?
            }
        } else {
            let head = ids.call_method1("pop", (0,))?;
            let first = first_flat(&head)?;
            if tab {
                int(py, 1)?
            } else {
                int(py, get_offset(slf, &first)?)?
            }
        };
        let identifiers: Vec<Obj<'py>> = ids.iter().collect();
        let in_func = tlist
            .call_method1("within", (sql_cls(py, "Function")?,))?
            .is_truthy()?;
        let in_values = in_func
            || tlist
                .call_method1("within", (sql_cls(py, "Values")?,))?
                .is_truthy()?;
        if !in_values {
            with_attr(slf, "offset", &num_offset, || {
                let mut position = int(py, 0)?;
                for token in &identifiers {
                    let mut token = token.clone();
                    position = position.add(value_len(&token)? + 1)?;
                    let limit = slf.getattr("wrap_after")?.sub(slf.getattr("offset")?)?;
                    if position.gt(limit)? {
                        let mut adjust = 0;
                        let comma_first = slf.getattr("comma_first")?.is_truthy()?;
                        if comma_first {
                            adjust = -2;
                            let idx = tlist.call_method1("token_index", (&token,))?;
                            let (_, comma) = pair(&tlist.call_method1("token_prev", (idx,))?)?;
                            if comma.is_none() {
                                continue;
                            }
                            token = comma;
                        }
                        tlist.call_method1("insert_before", (&token, nl_i64(slf, adjust)?))?;
                        if comma_first {
                            let idx = tlist.call_method1("token_index", (&token,))?;
                            let (_, ws) = token_next_raw(tlist, &idx)?;
                            if !ws.is_none() && !ws.getattr("ttype")?.is(&whitespace(py)?) {
                                tlist
                                    .call_method1("insert_after", (&token, str_token(py, " ")?))?;
                            }
                        }
                        position = int(py, 0)?;
                    }
                }
                Ok(())
            })?;
        } else {
            let mut i = 0usize;
            loop {
                let toks = tlist.getattr("tokens")?;
                if i >= toks.len()? {
                    break;
                }
                let token = toks.get_item(i)?;
                i += 1;
                let idx = tlist.call_method1("token_index", (&token,))?;
                let (_, next_ws) = token_next_raw(tlist, &idx)?;
                if token.getattr("value")?.eq(",")?
                    && !next_ws.getattr("is_whitespace")?.is_truthy()?
                {
                    tlist.call_method1("insert_after", (&token, str_token(py, " ")?))?;
                }
            }
            let mut total = 0usize;
            for t in &identifiers {
                total += value_len(t)? + 1;
            }
            let end_at = slf.getattr("offset")?.add(total)?;
            let mut adjusted = 0i64;
            let wrap = slf.getattr("wrap_after")?;
            if wrap.gt(0)?
                && end_at.gt(wrap.sub(slf.getattr("offset")?)?)?
                && slf.getattr("_last_func")?.is_truthy()?
            {
                let l = value_len(&slf.getattr("_last_func")?)?;
                adjusted = -i64::try_from(l).unwrap_or(0) - 1;
            }
            with_attr(slf, "offset", &int(py, adjusted)?, || {
                with_attr(slf, "indent", &int(py, 1)?, || {
                    if adjusted < 0 {
                        let first_id = identifiers
                            .first()
                            .ok_or_else(|| PyIndexError::new_err("list index out of range"))?;
                        tlist.call_method1("insert_before", (first_id, nl_i64(slf, 0)?))?;
                    }
                    let mut position = int(py, 0)?;
                    for token in &identifiers {
                        position = position.add(value_len(token)? + 1)?;
                        let wrap = slf.getattr("wrap_after")?;
                        if wrap.gt(0)? && position.gt(wrap.sub(slf.getattr("offset")?)?)? {
                            tlist.call_method1("insert_before", (token, nl_i64(slf, 0)?))?;
                            position = int(py, 0)?;
                        }
                    }
                    Ok(())
                })
            })?;
        }
        re_process_default(slf, tlist, true)
    }

    fn _process_case<'py>(slf_: &Bound<'py, Self>, tlist: &Obj<'py>) -> PyResult<()> {
        let slf = slf_.as_any();
        let py = slf.py();
        let mut iterable = tlist.call_method0("get_cases")?.try_iter()?;
        let (cond, _) = pair(&next_item(&mut iterable)?)?;
        let first = first_flat(&cond.get_item(0)?)?;
        let n1 = int(py, get_offset(slf, &tlist.get_item(0)?)?)?;
        with_attr(slf, "offset", &n1, || {
            let n2 = int(py, get_offset(slf, &first)?)?;
            with_attr(slf, "offset", &n2, || {
                for item in iterable {
                    let (cond, value) = pair(&item?)?;
                    let str_cond = if cond.is_truthy()? {
                        str_join(&cond)?
                    } else {
                        String::new()
                    };
                    let str_value = str_join(&value)?;
                    let end_pos = slf
                        .getattr("offset")?
                        .add(1)?
                        .add(str_cond.chars().count())?
                        .add(str_value.chars().count())?;
                    if !slf.getattr("compact")?.is_truthy()?
                        && end_pos.gt(slf.getattr("wrap_after")?)?
                    {
                        let token = if cond.is_none() {
                            value.get_item(0)?
                        } else {
                            cond.get_item(0)?
                        };
                        tlist.call_method1("insert_before", (token, nl_i64(slf, 0)?))?;
                    }
                }
                with_attr(slf, "offset", &int(py, 5)?, || {
                    re_process_default(slf, tlist, true)
                })
            })?;
            let m_close = sql_cls(py, "Case")?.getattr("M_CLOSE")?;
            let (end_idx, _) = next_by(tlist, &[("m", m_close)])?;
            if !end_idx.is_none() && !slf.getattr("compact")?.is_truthy()? {
                tlist.call_method1("insert_before", (end_idx, nl_i64(slf, 0)?))?;
            }
            Ok(())
        })
    }

    fn _process_values<'py>(slf_: &Bound<'py, Self>, tlist: &Obj<'py>) -> PyResult<()> {
        let slf = slf_.as_any();
        let py = slf.py();
        tlist.call_method1("insert_before", (0, nl_i64(slf, 0)?))?;
        let paren = sql_cls(py, "Parenthesis")?;
        let (mut tidx, mut token) = next_by(tlist, &[("i", paren.clone())])?;
        let first_token = token.clone();
        while token.is_truthy()? {
            let m = tuple(
                py,
                &[tt(py, &["Punctuation"])?, PyString::new(py, ",").into_any()],
            )?;
            let (_, ptoken) = next_by(tlist, &[("m", m), ("idx", tidx.clone())])?;
            if ptoken.is_truthy()? {
                if slf.getattr("comma_first")?.is_truthy()? {
                    let off = get_offset(slf, &first_token)? - 2;
                    tlist.call_method1("insert_before", (&ptoken, nl_i64(slf, off)?))?;
                } else {
                    let off = get_offset(slf, &token)?;
                    tlist.call_method1("insert_after", (&ptoken, nl_i64(slf, off)?))?;
                }
            }
            (tidx, token) = next_by(tlist, &[("i", paren.clone()), ("idx", tidx)])?;
        }
        Ok(())
    }

    #[pyo3(signature = (tlist, stmts=None))]
    fn _process_default<'py>(
        slf_: &Bound<'py, Self>,
        tlist: &Obj<'py>,
        stmts: Option<Obj<'py>>,
    ) -> PyResult<()> {
        let slf = slf_.as_any();
        let s = match stmts {
            Some(o) => o.is_truthy()?,
            None => true,
        };
        re_process_default(slf, tlist, s)
    }

    fn process<'py>(slf_: &Bound<'py, Self>, stmt: &Obj<'py>) -> PyResult<Obj<'py>> {
        let slf = slf_.as_any();
        let py = slf.py();
        slf.setattr("_curr_stmt", stmt)?;
        dispatch(slf, stmt)?;
        let last = slf.getattr("_last_stmt")?;
        if !last.is_none() {
            let nl = if last.str()?.to_string().ends_with('\n') {
                "\n"
            } else {
                "\n\n"
            };
            insert_at_front(stmt, str_token(py, nl)?)?;
        }
        slf.setattr("_last_stmt", stmt)?;
        Ok(stmt.clone())
    }
}

// ---------------------------------------------------------------------------------------
// AlignedIndentFilter

const JOIN_WORDS: &str =
    r"((LEFT\s+|RIGHT\s+|FULL\s+)?(INNER\s+|OUTER\s+|STRAIGHT\s+)?|(CROSS\s+|NATURAL\s+)?)?JOIN\b";
const BY_WORDS: &str = r"(GROUP|ORDER)\s+BY\b";

#[pyclass(
    name = "AlignedIndentFilter",
    module = "sqlparse.filters.aligned_indent",
    subclass,
    dict,
    weakref
)]
pub struct AlignedIndentFilter;

fn al_nl<'py>(slf: &Obj<'py>, offset: Option<Obj<'py>>) -> PyResult<Obj<'py>> {
    let py = slf.py();
    let off = match offset {
        None => int(py, 1)?,
        Some(o) if o.is_instance_of::<pyo3::types::PyInt>() => o,
        Some(o) => int(py, -i64::try_from(o.len()?).unwrap_or(0))?,
    };
    let kwd = slf.getattr("_max_kwd_len")?;
    let indent = slf.getattr("indent")?.mul(kwd.add(2)?.as_any().clone())?;
    let _ = &indent;
    let count = kwd.add(off)?.add(indent)?.add(slf.getattr("offset")?)?;
    ws_token(py, slf.getattr("n")?.add(slf.getattr("char")?.mul(count)?)?)
}

fn by_match<'py>(token: &Obj<'py>, words: &str) -> PyResult<bool> {
    let py = token.py();
    let k = PyDict::new(py);
    k.set_item("regex", true)?;
    token
        .call_method(
            "match",
            (keyword_ttype(py, None)?, PyString::new(py, words)),
            Some(&k),
        )?
        .is_truthy()
}

fn al_next_token<'py>(
    slf: &Obj<'py>,
    tlist: &Obj<'py>,
    idx: Obj<'py>,
) -> PyResult<(Obj<'py>, Obj<'py>)> {
    let py = slf.py();
    let m = tuple(
        py,
        &[
            keyword_ttype(py, None)?,
            slf.getattr("split_words")?,
            PyModule::import(py, "builtins")?.getattr("True")?,
        ],
    )?;
    let (mut tidx, mut token) = next_by(tlist, &[("m", m), ("idx", idx)])?;
    if token.is_truthy()? && token.getattr("normalized")?.eq("BETWEEN")? {
        (tidx, token) = al_next_token(slf, tlist, tidx)?;
        if token.is_truthy()? && token.getattr("normalized")?.eq("AND")? {
            (tidx, token) = al_next_token(slf, tlist, tidx)?;
        }
    }
    Ok((tidx, token))
}

fn al_split_kwds<'py>(slf: &Obj<'py>, tlist: &Obj<'py>) -> PyResult<()> {
    let py = slf.py();
    let (mut tidx, mut token) = al_next_token(slf, tlist, int(py, -1)?)?;
    while token.is_truthy()? {
        let join = slf.getattr("join_words")?.extract::<String>()?;
        let by = slf.getattr("by_words")?.extract::<String>()?;
        let indent_word: Obj<'py> = if by_match(&token, &join)? || by_match(&token, &by)? {
            token.getattr("value")?.call_method0("split")?.get_item(0)?
        } else {
            token.str()?.into_any()
        };
        tlist.call_method1("insert_before", (&token, al_nl(slf, Some(indent_word))?))?;
        let t: i64 = tidx.extract()?;
        (tidx, token) = al_next_token(slf, tlist, int(py, t + 1)?)?;
    }
    Ok(())
}

fn al_process_default<'py>(slf: &Obj<'py>, tlist: &Obj<'py>) -> PyResult<()> {
    let py = slf.py();
    al_split_kwds(slf, tlist)?;
    for sgroup in sublists(tlist)? {
        let sgroup = sgroup?;
        let idx = tlist.call_method1("token_index", (&sgroup,))?;
        let (_, prev) = pair(&tlist.call_method1("token_prev", (idx,))?)?;
        let by = slf.getattr("by_words")?.extract::<String>()?;
        let off = if prev.is_truthy()? && by_match(&prev, &by)? {
            3
        } else {
            0
        };
        with_attr(slf, "offset", &int(py, off)?, || dispatch(slf, &sgroup))?;
    }
    Ok(())
}

#[pymethods]
impl AlignedIndentFilter {
    fn __reduce__<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyTuple>> {
        crate::utils::reduce_with_dict(slf.as_any())
    }

    #[new]
    #[pyo3(signature = (*_args, **_kwargs))]
    fn new(_args: &Bound<'_, PyTuple>, _kwargs: Option<&Bound<'_, PyDict>>) -> Self {
        Self
    }

    #[classattr]
    fn join_words() -> &'static str {
        JOIN_WORDS
    }

    #[classattr]
    fn by_words() -> &'static str {
        BY_WORDS
    }

    #[classattr]
    fn split_words(py: Python<'_>) -> PyResult<Py<PyAny>> {
        let items = [
            "FROM", JOIN_WORDS, "ON", BY_WORDS, "WHERE", "AND", "OR", "HAVING", "LIMIT", "UNION",
            "VALUES", "SET", "BETWEEN", "EXCEPT",
        ];
        Ok(PyTuple::new(py, items)?.into_any().unbind())
    }

    #[pyo3(signature = (char=None, n=None))]
    fn __init__<'py>(
        slf_: &Bound<'py, Self>,
        char: Option<Obj<'py>>,
        n: Option<Obj<'py>>,
    ) -> PyResult<()> {
        let slf = slf_.as_any();
        let py = slf.py();
        slf.setattr("n", n.unwrap_or_else(|| PyString::new(py, "\n").into_any()))?;
        slf.setattr("offset", 0)?;
        slf.setattr("indent", 0)?;
        slf.setattr(
            "char",
            char.unwrap_or_else(|| PyString::new(py, " ").into_any()),
        )?;
        slf.setattr("_max_kwd_len", 6)?;
        Ok(())
    }

    #[pyo3(signature = (offset=Given::Absent))]
    fn nl<'py>(slf_: &Bound<'py, Self>, offset: Given) -> PyResult<Obj<'py>> {
        let slf = slf_.as_any();
        al_nl(slf, offset.into_obj(slf.py()))
    }

    fn _process_statement<'py>(slf_: &Bound<'py, Self>, tlist: &Obj<'py>) -> PyResult<()> {
        let slf = slf_.as_any();
        let toks = tlist.getattr("tokens")?;
        if crate::utils::py_len(&toks)? > 0
            && toks.get_item(0)?.getattr("is_whitespace")?.is_truthy()?
            && slf.getattr("indent")?.eq(0)?
        {
            let list = tokens_list(tlist)?;
            list.call_method1("pop", (0,))?;
            set_tokens(tlist, &list)?;
        }
        // The original wraps the same token list in a `TokenList`, which has no
        // `_process_*` method of its own: the default processing runs on it.
        al_process_default(slf, tlist)
    }

    fn _process_parenthesis<'py>(slf_: &Bound<'py, Self>, tlist: &Obj<'py>) -> PyResult<()> {
        let slf = slf_.as_any();
        let py = slf.py();
        let m = tuple(
            py,
            &[
                tt(py, &["Keyword", "DML"])?,
                PyString::new(py, "SELECT").into_any(),
            ],
        )?;
        let (_, token) = next_by(tlist, &[("m", m)])?;
        if !token.is_none() {
            with_attr(slf, "indent", &int(py, 1)?, || {
                let nl = al_nl(slf, Some(PyString::new(py, "SELECT").into_any()))?;
                tlist.call_method1("insert_after", (tlist.get_item(0)?, nl))?;
                al_process_default(slf, tlist)
            })?;
            tlist.call_method1("insert_before", (tlist.get_item(-1)?, al_nl(slf, None)?))?;
        }
        Ok(())
    }

    fn _process_identifierlist<'py>(slf_: &Bound<'py, Self>, tlist: &Obj<'py>) -> PyResult<()> {
        let slf = slf_.as_any();
        let py = slf.py();
        let ids = PyList::new(
            py,
            tlist
                .call_method0("get_identifiers")?
                .try_iter()?
                .collect::<PyResult<Vec<_>>>()?,
        )?;
        ids.call_method1("pop", (0,))?;
        for token in ids.iter() {
            tlist.call_method1("insert_before", (token, al_nl(slf, None)?))?;
        }
        al_process_default(slf, tlist)
    }

    fn _process_case<'py>(slf_: &Bound<'py, Self>, tlist: &Obj<'py>) -> PyResult<()> {
        let slf = slf_.as_any();
        let py = slf.py();
        let offset_ = 10i64;
        let k = PyDict::new(py);
        k.set_item("skip_ws", true)?;
        let cases = tlist.call_method("get_cases", (), Some(&k))?;
        let m = tuple(
            py,
            &[tt(py, &["Keyword"])?, PyString::new(py, "END").into_any()],
        )?;
        let end_token = next_by(tlist, &[("m", m)])?.1;
        if !end_token.is_none() {
            let v = PyList::new(py, [end_token])?;
            cases.call_method1(
                "append",
                (tuple(py, &[py.None().into_bound(py), v.into_any()])?,),
            )?;
        }
        let mut widths: Vec<usize> = Vec::new();
        let mut pairs = Vec::new();
        for item in cases.try_iter()? {
            let (cond, value) = pair(&item?)?;
            let w = if cond.is_truthy()? {
                let mut parts = Vec::new();
                for c in cond.try_iter()? {
                    parts.push(str_of(&c?)?);
                }
                parts.join(" ").chars().count()
            } else {
                0
            };
            widths.push(w);
            pairs.push((cond, value));
        }
        let max_w = widths.iter().copied().max().unwrap_or(0);
        for (i, (cond, value)) in pairs.iter().enumerate() {
            let stmt = if cond.is_truthy()? {
                cond.get_item(0)?
            } else {
                value.get_item(0)?
            };
            if i > 0 {
                let sl = i64::try_from(str_of(&stmt)?.chars().count()).unwrap_or(0);
                tlist.call_method1(
                    "insert_before",
                    (&stmt, al_nl(slf, Some(int(py, offset_ - sl)?))?),
                )?;
            }
            if cond.is_truthy()? {
                let pad = slf.getattr("char")?.mul(
                    max_w
                        .checked_sub(widths[i])
                        .map_or_else(|| -1i64, |d| i64::try_from(d).unwrap_or(0)),
                )?;
                let ws = ws_token(py, pad)?;
                tlist.call_method1("insert_after", (cond.get_item(-1)?, ws))?;
            }
        }
        Ok(())
    }

    #[pyo3(signature = (tlist, idx=None))]
    fn _next_token<'py>(
        slf_: &Bound<'py, Self>,
        tlist: &Obj<'py>,
        idx: Option<Obj<'py>>,
    ) -> PyResult<Obj<'py>> {
        let slf = slf_.as_any();
        let py = slf.py();
        let idx = match idx {
            Some(i) => i,
            None => int(py, -1)?,
        };
        let (a, b) = al_next_token(slf, tlist, idx)?;
        tuple(py, &[a, b])
    }

    fn _split_kwds(slf_: &Bound<'_, Self>, tlist: &Obj<'_>) -> PyResult<()> {
        let slf = slf_.as_any();
        al_split_kwds(slf, tlist)
    }

    fn _process_default(slf_: &Bound<'_, Self>, tlist: &Obj<'_>) -> PyResult<()> {
        let slf = slf_.as_any();
        al_process_default(slf, tlist)
    }

    fn _process(slf_: &Bound<'_, Self>, tlist: &Obj<'_>) -> PyResult<()> {
        let slf = slf_.as_any();
        dispatch(slf, tlist)
    }

    fn process<'py>(slf_: &Bound<'py, Self>, stmt: &Obj<'py>) -> PyResult<Obj<'py>> {
        let slf = slf_.as_any();
        dispatch(slf, stmt)?;
        Ok(stmt.clone())
    }
}

pub fn populate(
    _py: Python<'_>,
    module: &Bound<'_, PyModule>,
    reindent: &Bound<'_, PyModule>,
    aligned: &Bound<'_, PyModule>,
) -> PyResult<()> {
    reindent.add_class::<ReindentFilter>()?;
    aligned.add_class::<AlignedIndentFilter>()?;
    module.add_class::<ReindentFilter>()?;
    module.add_class::<AlignedIndentFilter>()?;
    crate::utils::set_property(&module.getattr("ReindentFilter")?, "leading_ws", |o| {
        leading_ws(o)
    })?;
    module.add("reindent", reindent)?;
    module.add("aligned_indent", aligned)?;
    Ok(())
}
