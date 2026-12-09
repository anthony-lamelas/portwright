//! Python bindings for `sqlparse.filters` (the simple filters).

use std::collections::VecDeque;

use pyo3::exceptions::{PyNotImplementedError, PyStopIteration};
use pyo3::prelude::*;
use pyo3::pyclass_init::PyClassInitializer;
use pyo3::types::{PyDict, PyList, PyModule, PyString, PyTuple};
use sqlparse_port_core::filters::trailing_line_breaks;
use sqlparse_port_core::utils::split_unquoted_newlines;

use crate::utils::{chars_of, py_string, unpack};

type Obj<'py> = Bound<'py, PyAny>;

mod indent;

// ---------------------------------------------------------------------------------------
// helpers

fn ttype<'py>(py: Python<'py>, path: &[&str]) -> PyResult<Obj<'py>> {
    let mut cur = crate::top::root(py)?.getattr("tokens")?.getattr("Token")?;
    for seg in path {
        cur = cur.getattr(*seg)?;
    }
    Ok(cur)
}

fn sql_attr<'py>(py: Python<'py>, name: &str) -> PyResult<Obj<'py>> {
    crate::top::root(py)?.getattr("sql")?.getattr(name)
}

fn new_token<'py>(py: Python<'py>, tt: &Obj<'py>, value: &str) -> PyResult<Obj<'py>> {
    sql_attr(py, "Token")?.call1((tt, py_string(py, value)?))
}

fn tok<'py>(py: Python<'py>, path: &[&str], value: &str) -> PyResult<Obj<'py>> {
    new_token(py, &ttype(py, path)?, value)
}

fn tokens_list<'py>(tlist: &Obj<'py>) -> PyResult<Bound<'py, PyList>> {
    crate::utils::tokens_as_list(tlist.getattr("tokens")?)
}

fn set_tokens(tlist: &Obj<'_>, list: &Bound<'_, PyList>) -> PyResult<()> {
    tlist.setattr("tokens", list)
}

fn kw<'py>(py: Python<'py>, items: &[(&str, Obj<'py>)]) -> PyResult<Bound<'py, PyDict>> {
    let d = PyDict::new(py);
    for (k, v) in items {
        d.set_item(*k, v)?;
    }
    Ok(d)
}

fn sublists<'py>(stmt: &Obj<'py>) -> PyResult<Vec<Obj<'py>>> {
    stmt.call_method0("get_sublists")?
        .try_iter()?
        .collect::<PyResult<_>>()
}

fn s(text: &Obj<'_>) -> PyResult<String> {
    Ok(chars_of(&text.str()?)?.into_iter().collect())
}

// ---------------------------------------------------------------------------------------
// others

#[pyclass(
    name = "StripCommentsFilter",
    module = "sqlparse.filters.others",
    subclass,
    dict,
    weakref
)]
struct StripCommentsFilter;

fn insert_token<'py>(py: Python<'py>, token: &Obj<'py>) -> PyResult<Obj<'py>> {
    let value = token.getattr("value")?;
    let chars = chars_of(&value.cast::<PyString>()?.clone())?;
    match trailing_line_breaks(&chars) {
        Some(m) => tok(py, &["Text", "Whitespace", "Newline"], &m),
        None => tok(py, &["Text", "Whitespace"], " "),
    }
}

#[pymethods]
impl StripCommentsFilter {
    fn __reduce__<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyTuple>> {
        crate::utils::reduce_with_dict(slf.as_any())
    }

    #[new]
    #[pyo3(signature = (*_args, **_kwargs))]
    fn new(_args: &Bound<'_, PyTuple>, _kwargs: Option<&Bound<'_, PyDict>>) -> Self {
        Self
    }

    #[staticmethod]
    fn _process<'py>(tlist: &Obj<'py>) -> PyResult<()> {
        let py = tlist.py();
        let comment_cls = sql_attr(py, "Comment")?;
        let t_comment = ttype(py, &["Comment"])?;
        let get_next = |idx: Obj<'py>| -> PyResult<(Obj<'py>, Obj<'py>)> {
            let k = kw(
                py,
                &[
                    ("i", comment_cls.clone()),
                    ("t", t_comment.clone()),
                    ("idx", idx),
                ],
            )?;
            let r = tlist.call_method("token_next_by", (), Some(&k))?;
            let mut v = unpack(&r, 2)?;
            let token = v
                .pop()
                .ok_or_else(|| pyo3::exceptions::PyValueError::new_err("unpack"))?;
            let tidx = v
                .pop()
                .ok_or_else(|| pyo3::exceptions::PyValueError::new_err("unpack"))?;
            Ok((tidx, token))
        };
        let punct = ttype(py, &["Punctuation"])?;
        let hints = PyTuple::new(
            py,
            [
                ttype(py, &["Comment", "Multiline", "Hint"])?,
                ttype(py, &["Comment", "Single", "Hint"])?,
            ],
        )?;
        let (mut tidx, mut token) = get_next((-1_i64).into_pyobject(py)?.into_any())?;
        while token.is_truthy()? {
            let mut is_hint = false;
            if hints.contains(token.getattr("ttype")?)? {
                is_hint = true;
            } else if token.is_instance(&comment_cls)? {
                let ct = token.getattr("tokens")?;
                if ct.len()? > 0 && hints.contains(ct.get_item(0)?.getattr("ttype")?)? {
                    is_hint = true;
                }
            }
            if is_hint {
                (tidx, token) = get_next(tidx)?;
                continue;
            }
            let k = kw(
                py,
                &[("skip_ws", false.into_pyobject(py)?.to_owned().into_any())],
            )?;
            let r = tlist.call_method("token_prev", (&tidx,), Some(&k))?;
            let prev_ = unpack(&r, 2)?.remove(1);
            let r = tlist.call_method("token_next", (&tidx,), Some(&k))?;
            let next_ = unpack(&r, 2)?.remove(1);
            let open =
                prev_.is_none() || prev_.getattr("match")?.call1((&punct, "("))?.is_truthy()?;
            let must_replace = prev_.is_none()
                || next_.is_none()
                || prev_.getattr("is_whitespace")?.is_truthy()?
                || open
                || next_.getattr("is_whitespace")?.is_truthy()?
                || next_.getattr("match")?.call1((&punct, ")"))?.is_truthy()?;
            let list = tokens_list(tlist)?;
            if must_replace {
                if !prev_.is_none() && !open {
                    list.call_method1("insert", (&tidx, insert_token(py, &token)?))?;
                }
                list.call_method1("remove", (&token,))?;
                set_tokens(tlist, &list)?;
                tidx = tidx.call_method1("__sub__", (1,))?;
            } else {
                list.as_any().set_item(&tidx, insert_token(py, &token)?)?;
                set_tokens(tlist, &list)?;
            }
            (tidx, token) = get_next(tidx)?;
        }
        Ok(())
    }

    fn process<'py>(slf: &Bound<'py, Self>, stmt: &Obj<'py>) -> PyResult<Obj<'py>> {
        for sg in sublists(stmt)? {
            slf.call_method1("process", (sg,))?;
        }
        slf.get_type().call_method1("_process", (stmt,))?;
        Ok(stmt.clone())
    }
}

#[pyclass(
    name = "StripWhitespaceFilter",
    module = "sqlparse.filters.others",
    subclass,
    dict,
    weakref
)]
struct StripWhitespaceFilter;

#[pymethods]
impl StripWhitespaceFilter {
    fn __reduce__<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyTuple>> {
        crate::utils::reduce_with_dict(slf.as_any())
    }

    #[new]
    #[pyo3(signature = (*_args, **_kwargs))]
    fn new(_args: &Bound<'_, PyTuple>, _kwargs: Option<&Bound<'_, PyDict>>) -> Self {
        Self
    }

    fn _stripws(slf: &Bound<'_, Self>, tlist: &Obj<'_>) -> PyResult<()> {
        let name = tlist.get_type().name()?.to_cow()?.to_lowercase();
        let func_name = format!("_stripws_{name}");
        match slf.getattr(func_name.as_str()) {
            Ok(f) => f.call1((tlist,))?,
            Err(e) if e.is_instance_of::<pyo3::exceptions::PyAttributeError>(slf.py()) => {
                slf.getattr("_stripws_default")?.call1((tlist,))?
            }
            Err(e) => return Err(e),
        };
        Ok(())
    }

    #[staticmethod]
    fn _stripws_default(tlist: &Obj<'_>) -> PyResult<()> {
        let mut last_was_ws = false;
        let mut is_first = true;
        for token in tlist.getattr("tokens")?.try_iter()? {
            let token = token?;
            let ws = token.getattr("is_whitespace")?;
            let is_ws = ws.is_truthy()?;
            if is_ws {
                let v = if last_was_ws || is_first { "" } else { " " };
                token.setattr("value", v)?;
            }
            last_was_ws = is_ws;
            is_first = false;
        }
        Ok(())
    }

    fn _stripws_identifierlist(slf: &Bound<'_, Self>, tlist: &Obj<'_>) -> PyResult<()> {
        let py = slf.py();
        let punct = ttype(py, &["Punctuation"])?;
        let snapshot: Vec<Obj<'_>> = tlist
            .getattr("tokens")?
            .try_iter()?
            .collect::<PyResult<_>>()?;
        let mut last_nl: Option<Obj<'_>> = None;
        for token in snapshot {
            if let Some(nl) = &last_nl {
                if nl.is_truthy()?
                    && token.getattr("ttype")?.is(&punct)
                    && token.getattr("value")?.eq(",")?
                {
                    let list = tokens_list(tlist)?;
                    list.call_method1("remove", (nl,))?;
                    set_tokens(tlist, &list)?;
                }
            }
            last_nl = if token.getattr("is_whitespace")?.is_truthy()? {
                Some(token.clone())
            } else {
                None
            };
        }
        slf.call_method1("_stripws_default", (tlist,))?;
        Ok(())
    }

    fn _stripws_parenthesis(slf: &Bound<'_, Self>, tlist: &Obj<'_>) -> PyResult<()> {
        let py = slf.py();
        let punct = ttype(py, &["Punctuation"])?;
        let list = tokens_list(tlist)?;
        let well_formed = list.len() >= 2
            && list
                .get_item(0)?
                .getattr("match")?
                .call1((&punct, "("))?
                .is_truthy()?
            && list
                .get_item(list.len() - 1)?
                .getattr("match")?
                .call1((&punct, ")"))?
                .is_truthy()?;
        if well_formed {
            let res = (|| -> PyResult<()> {
                while list.get_item(1)?.getattr("is_whitespace")?.is_truthy()? {
                    list.call_method1("pop", (1,))?;
                }
                while list
                    .as_any()
                    .get_item(-2)?
                    .getattr("is_whitespace")?
                    .is_truthy()?
                {
                    list.call_method1("pop", (-2,))?;
                }
                let inner = list.as_any().get_item(-2)?;
                if inner.getattr("is_group")?.is_truthy()? {
                    let it = tokens_list(&inner)?;
                    let r = (|| -> PyResult<()> {
                        while it
                            .as_any()
                            .get_item(-1)?
                            .getattr("is_whitespace")?
                            .is_truthy()?
                        {
                            it.call_method1("pop", (-1,))?;
                        }
                        Ok(())
                    })();
                    set_tokens(&inner, &it)?;
                    r?;
                }
                Ok(())
            })();
            set_tokens(tlist, &list)?;
            res?;
        }
        slf.call_method1("_stripws_default", (tlist,))?;
        Ok(())
    }

    #[pyo3(signature = (stmt, depth=None))]
    fn process<'py>(
        slf: &Bound<'py, Self>,
        stmt: &Obj<'py>,
        depth: Option<Obj<'py>>,
    ) -> PyResult<Obj<'py>> {
        let py = slf.py();
        let depth = match depth {
            Some(d) => d,
            None => 0_i64.into_pyobject(py)?.into_any(),
        };
        for sg in sublists(stmt)? {
            slf.call_method1("process", (sg, depth.call_method1("__add__", (1,))?))?;
        }
        slf.call_method1("_stripws", (stmt,))?;
        if depth.eq(0)? {
            let list = tokens_list(stmt)?;
            if !list.is_empty()
                && list
                    .as_any()
                    .get_item(-1)?
                    .getattr("is_whitespace")?
                    .is_truthy()?
            {
                list.call_method1("pop", (-1,))?;
                set_tokens(stmt, &list)?;
            }
        }
        Ok(stmt.clone())
    }
}

#[pyclass(
    name = "SpacesAroundOperatorsFilter",
    module = "sqlparse.filters.others",
    subclass,
    dict,
    weakref
)]
struct SpacesAroundOperatorsFilter;

#[pymethods]
impl SpacesAroundOperatorsFilter {
    fn __reduce__<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyTuple>> {
        crate::utils::reduce_with_dict(slf.as_any())
    }

    #[new]
    #[pyo3(signature = (*_args, **_kwargs))]
    fn new(_args: &Bound<'_, PyTuple>, _kwargs: Option<&Bound<'_, PyDict>>) -> Self {
        Self
    }

    #[staticmethod]
    fn _process<'py>(tlist: &Obj<'py>) -> PyResult<()> {
        let py = tlist.py();
        let ttypes = PyTuple::new(
            py,
            [
                ttype(py, &["Operator"])?,
                ttype(py, &["Operator", "Comparison"])?,
            ],
        )?;
        let ws_t = ttype(py, &["Text", "Whitespace"])?;
        let get_next = |idx: Option<Obj<'py>>| -> PyResult<(Obj<'py>, Obj<'py>)> {
            let k = PyDict::new(py);
            k.set_item("t", &ttypes)?;
            if let Some(i) = idx {
                k.set_item("idx", i)?;
            }
            let r = tlist.call_method("token_next_by", (), Some(&k))?;
            let mut v = unpack(&r, 2)?;
            let token = v
                .pop()
                .ok_or_else(|| pyo3::exceptions::PyValueError::new_err("unpack"))?;
            let tidx = v
                .pop()
                .ok_or_else(|| pyo3::exceptions::PyValueError::new_err("unpack"))?;
            Ok((tidx, token))
        };
        let k = kw(
            py,
            &[("skip_ws", false.into_pyobject(py)?.to_owned().into_any())],
        )?;
        let (mut tidx, mut token) = get_next(None)?;
        while token.is_truthy()? {
            let r = tlist.call_method("token_next", (&tidx,), Some(&k))?;
            let next_ = unpack(&r, 2)?.remove(1);
            if next_.is_truthy()? && next_.getattr("ttype")?.ne(&ws_t)? {
                tlist.call_method1("insert_after", (&tidx, new_token(py, &ws_t, " ")?))?;
            }
            let r = tlist.call_method("token_prev", (&tidx,), Some(&k))?;
            let prev_ = unpack(&r, 2)?.remove(1);
            if prev_.is_truthy()? && prev_.getattr("ttype")?.ne(&ws_t)? {
                tlist.call_method1("insert_before", (&tidx, new_token(py, &ws_t, " ")?))?;
                tidx = tidx.call_method1("__add__", (1,))?;
            }
            (tidx, token) = get_next(Some(tidx))?;
        }
        Ok(())
    }

    fn process<'py>(slf: &Bound<'py, Self>, stmt: &Obj<'py>) -> PyResult<Obj<'py>> {
        for sg in sublists(stmt)? {
            slf.call_method1("process", (sg,))?;
        }
        slf.get_type().call_method1("_process", (stmt,))?;
        Ok(stmt.clone())
    }
}

#[pyclass(
    name = "StripTrailingSemicolonFilter",
    module = "sqlparse.filters.others",
    subclass,
    dict,
    weakref
)]
struct StripTrailingSemicolonFilter;

#[pymethods]
impl StripTrailingSemicolonFilter {
    fn __reduce__<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyTuple>> {
        crate::utils::reduce_with_dict(slf.as_any())
    }

    #[new]
    #[pyo3(signature = (*_args, **_kwargs))]
    fn new(_args: &Bound<'_, PyTuple>, _kwargs: Option<&Bound<'_, PyDict>>) -> Self {
        Self
    }

    fn process<'py>(&self, stmt: &Obj<'py>) -> PyResult<Obj<'py>> {
        loop {
            let list = tokens_list(stmt)?;
            if list.is_empty() {
                break;
            }
            let last = list.as_any().get_item(-1)?;
            if last.getattr("is_whitespace")?.is_truthy()? || last.getattr("value")?.eq(";")? {
                list.call_method0("pop")?;
                set_tokens(stmt, &list)?;
            } else {
                break;
            }
        }
        Ok(stmt.clone())
    }
}

#[pyclass(
    name = "SerializerUnicode",
    module = "sqlparse.filters.others",
    subclass,
    dict,
    weakref
)]
struct SerializerUnicode;

#[pymethods]
impl SerializerUnicode {
    fn __reduce__<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyTuple>> {
        crate::utils::reduce_with_dict(slf.as_any())
    }

    #[new]
    #[pyo3(signature = (*_args, **_kwargs))]
    fn new(_args: &Bound<'_, PyTuple>, _kwargs: Option<&Bound<'_, PyDict>>) -> Self {
        Self
    }

    #[staticmethod]
    fn process<'py>(stmt: &Obj<'py>) -> PyResult<Obj<'py>> {
        let py = stmt.py();
        let chars = chars_of(&stmt.str()?)?;
        let mut out = Vec::new();
        for line in split_unquoted_newlines(&chars) {
            out.push(py_string(py, &line)?.call_method0("rstrip")?);
        }
        py_string(py, "\n")?.call_method1("join", (out,))
    }
}

// ---------------------------------------------------------------------------------------
// tokens

#[pyclass(
    name = "_CaseFilter",
    module = "sqlparse.filters.tokens",
    subclass,
    dict,
    weakref
)]
struct CaseFilter;

#[pymethods]
impl CaseFilter {
    fn __reduce__<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyTuple>> {
        crate::utils::reduce_with_dict(slf.as_any())
    }

    #[new]
    #[pyo3(signature = (*_args, **_kwargs))]
    fn new(_args: &Bound<'_, PyTuple>, _kwargs: Option<&Bound<'_, PyDict>>) -> Self {
        Self
    }

    #[classattr]
    fn ttype(py: Python<'_>) -> Py<PyAny> {
        py.None()
    }

    #[pyo3(signature = (case=None))]
    fn __init__(slf: &Bound<'_, Self>, case: Option<Obj<'_>>) -> PyResult<()> {
        let py = slf.py();
        let case = match case {
            Some(c) if c.is_truthy()? => c,
            _ => PyString::new(py, "upper").into_any(),
        };
        let convert = py
            .import("builtins")?
            .getattr("getattr")?
            .call1((py.get_type::<PyString>(), case))?;
        slf.setattr("convert", convert)
    }

    fn process(slf: &Bound<'_, Self>, stream: Obj<'_>) -> PairGen {
        PairGen {
            filter: slf.clone().into_any().unbind(),
            stream: stream.unbind(),
            it: None,
            mode: Mode::Case,
        }
    }
}

#[pyclass(name = "KeywordCaseFilter", module = "sqlparse.filters.tokens", extends = CaseFilter, subclass, dict, weakref)]
struct KeywordCaseFilter;

#[pymethods]
impl KeywordCaseFilter {
    #[new]
    #[pyo3(signature = (*_args, **_kwargs))]
    fn new(
        _args: &Bound<'_, PyTuple>,
        _kwargs: Option<&Bound<'_, PyDict>>,
    ) -> PyClassInitializer<Self> {
        PyClassInitializer::from(CaseFilter).add_subclass(Self)
    }

    // The token types do not exist yet while the classes are created.
    #[getter]
    fn ttype(slf: &Bound<'_, Self>) -> PyResult<Py<PyAny>> {
        Ok(ttype(slf.py(), &["Keyword"])?.unbind())
    }
}

#[pyclass(name = "IdentifierCaseFilter", module = "sqlparse.filters.tokens", extends = CaseFilter, subclass, dict, weakref)]
struct IdentifierCaseFilter;

#[pymethods]
impl IdentifierCaseFilter {
    #[new]
    #[pyo3(signature = (*_args, **_kwargs))]
    fn new(
        _args: &Bound<'_, PyTuple>,
        _kwargs: Option<&Bound<'_, PyDict>>,
    ) -> PyClassInitializer<Self> {
        PyClassInitializer::from(CaseFilter).add_subclass(Self)
    }

    #[getter]
    fn ttype(slf: &Bound<'_, Self>) -> PyResult<Py<PyAny>> {
        let py = slf.py();
        Ok(PyTuple::new(
            py,
            [ttype(py, &["Name"])?, ttype(py, &["String", "Symbol"])?],
        )?
        .into_any()
        .unbind())
    }

    fn process(slf: &Bound<'_, Self>, stream: Obj<'_>) -> PairGen {
        PairGen {
            filter: slf.clone().into_any().unbind(),
            stream: stream.unbind(),
            it: None,
            mode: Mode::Identifier,
        }
    }
}

#[pyclass(
    name = "TruncateStringFilter",
    module = "sqlparse.filters.tokens",
    subclass,
    dict,
    weakref
)]
struct TruncateStringFilter;

#[pymethods]
impl TruncateStringFilter {
    fn __reduce__<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyTuple>> {
        crate::utils::reduce_with_dict(slf.as_any())
    }

    #[new]
    #[pyo3(signature = (*_args, **_kwargs))]
    fn new(_args: &Bound<'_, PyTuple>, _kwargs: Option<&Bound<'_, PyDict>>) -> Self {
        Self
    }

    fn __init__(slf: &Bound<'_, Self>, width: Obj<'_>, char: Obj<'_>) -> PyResult<()> {
        slf.setattr("width", width)?;
        slf.setattr("char", char)
    }

    fn process(slf: &Bound<'_, Self>, stream: Obj<'_>) -> PairGen {
        PairGen {
            filter: slf.clone().into_any().unbind(),
            stream: stream.unbind(),
            it: None,
            mode: Mode::Truncate,
        }
    }
}

#[derive(Clone, Copy)]
enum Mode {
    Case,
    Identifier,
    Truncate,
}

/// Lazy `(ttype, value)` stream, like the original generators.
#[pyclass(name = "generator", module = "builtins")]
struct PairGen {
    filter: Py<PyAny>,
    stream: Py<PyAny>,
    it: Option<Py<PyAny>>,
    mode: Mode,
}

fn slice<'py>(py: Python<'py>, a: Option<i64>, b: Option<Obj<'py>>) -> PyResult<Obj<'py>> {
    let none = py.None().into_bound(py);
    let a = match a {
        Some(a) => a.into_pyobject(py)?.into_any(),
        None => none.clone(),
    };
    py.import("builtins")?
        .getattr("slice")?
        .call1((a, b.unwrap_or(none)))
}

fn sub<'py>(v: &Obj<'py>, a: Option<i64>, b: Option<i64>) -> PyResult<Obj<'py>> {
    let py = v.py();
    let b = match b {
        Some(b) => Some(b.into_pyobject(py)?.into_any()),
        None => None,
    };
    v.get_item(slice(py, a, b)?)
}

#[pymethods]
impl PairGen {
    #[getter]
    fn __class__<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        crate::utils::generator_type(py)
    }

    fn __iter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> {
        slf
    }

    fn __next__<'py>(&mut self, py: Python<'py>) -> PyResult<Obj<'py>> {
        let it = match &self.it {
            Some(i) => i.bind(py).clone(),
            None => {
                let i = self.stream.bind(py).try_iter()?.into_any();
                self.it = Some(i.clone().unbind());
                i
            }
        };
        let item = match it.call_method0("__next__") {
            Ok(i) => i,
            Err(e) if e.is_instance_of::<PyStopIteration>(py) => return Err(e),
            Err(e) => return Err(e),
        };
        let mut pair = unpack(&item, 2)?;
        let mut value = pair.pop().ok_or_else(|| PyStopIteration::new_err(()))?;
        let tt = pair.pop().ok_or_else(|| PyStopIteration::new_err(()))?;
        let f = self.filter.bind(py);
        match self.mode {
            Mode::Case => {
                if f.getattr("ttype")?.contains(&tt)? {
                    value = f.getattr("convert")?.call1((&value,))?;
                }
            }
            Mode::Identifier => {
                let t = f.getattr("ttype")?;
                if t.contains(&tt)? && !value.call_method0("strip")?.get_item(0)?.eq("\"")? {
                    value = f.getattr("convert")?.call1((&value,))?;
                }
            }
            Mode::Truncate => {
                let single = ttype(py, &["Literal", "String", "Single"])?;
                if tt.ne(&single)? {
                    return PyTuple::new(py, [tt, value]).map(Bound::into_any);
                }
                let (inner, quote) = if sub(&value, None, Some(2))?.eq("''")? {
                    (sub(&value, Some(2), Some(-2))?, "''")
                } else {
                    (sub(&value, Some(1), Some(-1))?, "'")
                };
                let width = f.getattr("width")?;
                if inner.len()?.into_pyobject(py)?.gt(&width)? {
                    let head = inner.get_item(slice(py, None, Some(width))?)?;
                    let parts = PyTuple::new(
                        py,
                        [
                            PyString::new(py, quote).into_any(),
                            head,
                            f.getattr("char")?,
                            PyString::new(py, quote).into_any(),
                        ],
                    )?;
                    value = py_string(py, "")?.call_method1("join", (parts,))?;
                }
            }
        }
        PyTuple::new(py, [tt, value]).map(Bound::into_any)
    }
}

// ---------------------------------------------------------------------------------------
// output

#[pyclass(
    name = "OutputFilter",
    module = "sqlparse.filters.output",
    subclass,
    dict,
    weakref
)]
struct OutputFilter;

#[pymethods]
impl OutputFilter {
    fn __reduce__<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyTuple>> {
        crate::utils::reduce_with_dict(slf.as_any())
    }

    #[new]
    #[pyo3(signature = (*_args, **_kwargs))]
    fn new(_args: &Bound<'_, PyTuple>, _kwargs: Option<&Bound<'_, PyDict>>) -> Self {
        Self
    }

    #[classattr]
    fn varname_prefix() -> &'static str {
        ""
    }

    #[pyo3(signature = (varname=None))]
    fn __init__(slf: &Bound<'_, Self>, varname: Option<Obj<'_>>) -> PyResult<()> {
        let py = slf.py();
        let varname = match varname {
            Some(v) => v,
            None => PyString::new(py, "sql").into_any(),
        };
        let name = slf
            .getattr("varname_prefix")?
            .call_method1("__add__", (varname,))?;
        slf.setattr("varname", name)?;
        slf.setattr("count", 0)
    }

    fn _process(
        &self,
        _stream: Obj<'_>,
        _varname: Obj<'_>,
        _has_nl: Obj<'_>,
    ) -> PyResult<Py<PyAny>> {
        Err(PyNotImplementedError::new_err(()))
    }

    fn process<'py>(slf: &Bound<'py, Self>, stmt: &Obj<'py>) -> PyResult<Obj<'py>> {
        let count = slf.getattr("count")?.call_method1("__add__", (1,))?;
        slf.setattr("count", &count)?;
        let varname = if count.gt(1)? {
            let name = slf.getattr("varname")?;
            let suffix = count.str()?;
            name.call_method1("__add__", (suffix,))?
        } else {
            slf.getattr("varname")?
        };
        let text = stmt
            .str()?
            .call_method0("strip")?
            .call_method0("splitlines")?;
        let has_nl = text.len()? > 1;
        let stream = stmt.getattr("tokens")?;
        let out = slf.call_method1("_process", (stream, varname, has_nl))?;
        stmt.setattr("tokens", out)?;
        Ok(stmt.clone())
    }
}

#[pyclass(name = "OutputPythonFilter", module = "sqlparse.filters.output", extends = OutputFilter, subclass, dict, weakref)]
struct OutputPythonFilter;

#[pyclass(name = "OutputPHPFilter", module = "sqlparse.filters.output", extends = OutputFilter, subclass, dict, weakref)]
struct OutputPHPFilter;

#[derive(Clone, Copy, PartialEq)]
enum OutKind {
    Python,
    Php,
    RightMargin,
}

macro_rules! output_subclass {
    ($t:ident, $kind:expr) => {
        #[pymethods]
        impl $t {
            #[new]
            #[pyo3(signature = (*_args, **_kwargs))]
            fn new(
                _args: &Bound<'_, PyTuple>,
                _kwargs: Option<&Bound<'_, PyDict>>,
            ) -> PyClassInitializer<Self> {
                PyClassInitializer::from(OutputFilter).add_subclass(Self)
            }

            fn _process(
                slf: &Bound<'_, Self>,
                stream: Obj<'_>,
                varname: Obj<'_>,
                has_nl: Obj<'_>,
            ) -> TokenGen {
                TokenGen::new(
                    slf.clone().into_any(),
                    $kind,
                    stream,
                    Some(varname),
                    Some(has_nl),
                )
            }
        }
    };
}

output_subclass!(OutputPythonFilter, OutKind::Python);

#[pymethods]
impl OutputPHPFilter {
    #[new]
    #[pyo3(signature = (*_args, **_kwargs))]
    fn new(
        _args: &Bound<'_, PyTuple>,
        _kwargs: Option<&Bound<'_, PyDict>>,
    ) -> PyClassInitializer<Self> {
        PyClassInitializer::from(OutputFilter).add_subclass(Self)
    }

    #[classattr]
    fn varname_prefix() -> &'static str {
        "$"
    }

    fn _process(
        slf: &Bound<'_, Self>,
        stream: Obj<'_>,
        varname: Obj<'_>,
        has_nl: Obj<'_>,
    ) -> TokenGen {
        TokenGen::new(
            slf.clone().into_any(),
            OutKind::Php,
            stream,
            Some(varname),
            Some(has_nl),
        )
    }
}

/// Lazy token generator for the output and right-margin filters.
#[pyclass(name = "generator", module = "builtins")]
struct TokenGen {
    filter: Py<PyAny>,
    kind: OutKind,
    stream: Py<PyAny>,
    varname: Option<Py<PyAny>>,
    has_nl: Option<Py<PyAny>>,
    it: Option<Py<PyAny>>,
    started: bool,
    closed: bool,
    queue: VecDeque<Py<PyAny>>,
}

impl TokenGen {
    fn new(
        filter: Obj<'_>,
        kind: OutKind,
        stream: Obj<'_>,
        varname: Option<Obj<'_>>,
        has_nl: Option<Obj<'_>>,
    ) -> Self {
        Self {
            filter: filter.unbind(),
            kind,
            stream: stream.unbind(),
            varname: varname.map(Bound::unbind),
            has_nl: has_nl.map(Bound::unbind),
            it: None,
            started: false,
            closed: false,
            queue: VecDeque::new(),
        }
    }

    fn push(&mut self, t: Obj<'_>) {
        self.queue.push_back(t.unbind());
    }

    fn header(&mut self, py: Python<'_>) -> PyResult<()> {
        let f = self.filter.bind(py);
        let count_gt1 = f.getattr("count")?.gt(1)?;
        let varname = match &self.varname {
            Some(v) => v.bind(py).clone(),
            None => return Ok(()),
        };
        let vn = s(&varname)?;
        let has_nl = match &self.has_nl {
            Some(h) => h.bind(py).is_truthy()?,
            None => false,
        };
        if count_gt1 {
            self.push(tok(py, &["Text", "Whitespace"], "\n")?);
        }
        self.push(tok(py, &["Name"], &vn)?);
        self.push(tok(py, &["Text", "Whitespace"], " ")?);
        if self.kind == OutKind::Python {
            self.push(tok(py, &["Operator"], "=")?);
            self.push(tok(py, &["Text", "Whitespace"], " ")?);
            if has_nl {
                self.push(tok(py, &["Operator"], "(")?);
            }
            self.push(tok(py, &["Text"], "'")?);
        } else {
            if has_nl {
                self.push(tok(py, &["Text", "Whitespace"], " ")?);
            }
            self.push(tok(py, &["Operator"], "=")?);
            self.push(tok(py, &["Text", "Whitespace"], " ")?);
            self.push(tok(py, &["Text"], "\"")?);
        }
        Ok(())
    }

    fn footer(&mut self, py: Python<'_>) -> PyResult<()> {
        let has_nl = match &self.has_nl {
            Some(h) => h.bind(py).is_truthy()?,
            None => false,
        };
        if self.kind == OutKind::Python {
            self.push(tok(py, &["Text"], "'")?);
            if has_nl {
                self.push(tok(py, &["Operator"], ")")?);
            }
        } else {
            self.push(tok(py, &["Text"], "\"")?);
            self.push(tok(py, &["Punctuation"], ";")?);
        }
        Ok(())
    }

    fn handle(&mut self, py: Python<'_>, token: &Obj<'_>) -> PyResult<()> {
        if self.kind == OutKind::RightMargin {
            return self.handle_margin(py, token);
        }
        let value = token.getattr("value")?;
        if token.getattr("is_whitespace")?.is_truthy()? && value.contains("\n")? {
            let vn = match &self.varname {
                Some(v) => v.bind(py).clone(),
                None => return Ok(()),
            };
            if self.kind == OutKind::Python {
                self.push(tok(py, &["Text"], " '")?);
                self.push(tok(py, &["Text", "Whitespace"], "\n")?);
                let pad = " ".repeat(vn.len()? + 4);
                self.push(tok(py, &["Text", "Whitespace"], &pad)?);
                self.push(tok(py, &["Text"], "'")?);
            } else {
                self.push(tok(py, &["Text"], " \";")?);
                self.push(tok(py, &["Text", "Whitespace"], "\n")?);
                self.push(new_token(py, &ttype(py, &["Name"])?, &s(&vn)?)?);
                self.push(tok(py, &["Text", "Whitespace"], " ")?);
                self.push(tok(py, &["Operator"], ".=")?);
                self.push(tok(py, &["Text", "Whitespace"], " ")?);
                self.push(tok(py, &["Text"], "\"")?);
            }
            let after = value.call_method1("split", ("\n", 1))?.get_item(1)?;
            if after.is_truthy()? {
                self.push(
                    sql_attr(py, "Token")?.call1((ttype(py, &["Text", "Whitespace"])?, after))?,
                );
            }
            return Ok(());
        }
        let mut v = value.call_method1("replace", ("\\", "\\\\"))?;
        if self.kind == OutKind::Python {
            v = v.call_method1("replace", ("'", "\\'"))?;
        } else {
            v = v
                .call_method1("replace", ("\"", "\\\""))?
                .call_method1("replace", ("$", "\\$"))?;
        }
        token.setattr("value", &v)?;
        self.push(sql_attr(py, "Token")?.call1((ttype(py, &["Text"])?, v))?);
        Ok(())
    }

    fn handle_margin(&mut self, py: Python<'_>, token: &Obj<'_>) -> PyResult<()> {
        let f = self.filter.bind(py).clone();
        let value = token.getattr("value")?;
        if token.getattr("is_whitespace")?.is_truthy()? && value.contains("\n")? {
            if value.call_method1("endswith", ("\n",))?.is_truthy()? {
                f.setattr("line", "")?;
            } else {
                let last = value.call_method0("splitlines")?.get_item(-1)?;
                f.setattr("line", last)?;
            }
        } else if token.getattr("is_group")?.is_truthy()?
            && !f.getattr("keep_together")?.contains(token.get_type())?
        {
            let sub = f.call_method1("_process", (token, token.getattr("tokens")?))?;
            token.setattr("tokens", sub)?;
        } else {
            let val = token.str()?;
            let line = f.getattr("line")?;
            let total = line.len()? + val.len()?;
            if total.into_pyobject(py)?.gt(f.getattr("width")?)? {
                let indent = leading_spaces(&line)?;
                let ws = format!("\n{indent}");
                self.push(tok(py, &["Text", "Whitespace"], &ws)?);
                f.setattr("line", py_string(py, &indent)?)?;
            }
            let line = f.getattr("line")?;
            f.setattr("line", line.call_method1("__add__", (val,))?)?;
        }
        self.push(token.clone());
        Ok(())
    }
}

/// `re.search(r'^ +', line).group()` or `''`.
fn leading_spaces(line: &Obj<'_>) -> PyResult<String> {
    let chars = chars_of(&line.cast::<PyString>()?.clone())?;
    Ok(chars.iter().take_while(|&&c| c == ' ').collect())
}

#[pymethods]
impl TokenGen {
    #[getter]
    fn __class__<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        crate::utils::generator_type(py)
    }

    fn __iter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> {
        slf
    }

    fn __next__<'py>(&mut self, py: Python<'py>) -> PyResult<Obj<'py>> {
        loop {
            if let Some(t) = self.queue.pop_front() {
                return Ok(t.into_bound(py));
            }
            if self.closed {
                return Err(PyStopIteration::new_err(()));
            }
            if !self.started {
                self.started = true;
                if self.kind != OutKind::RightMargin {
                    self.header(py)?;
                }
                let i = self.stream.bind(py).try_iter()?.into_any();
                self.it = Some(i.unbind());
                continue;
            }
            let it = match &self.it {
                Some(i) => i.bind(py).clone(),
                None => return Err(PyStopIteration::new_err(())),
            };
            match it.call_method0("__next__") {
                Ok(token) => self.handle(py, &token)?,
                Err(e) if e.is_instance_of::<PyStopIteration>(py) => {
                    self.closed = true;
                    if self.kind != OutKind::RightMargin {
                        self.footer(py)?;
                    }
                }
                Err(e) => return Err(e),
            }
        }
    }
}

// ---------------------------------------------------------------------------------------
// right margin

#[pyclass(
    name = "RightMarginFilter",
    module = "sqlparse.filters.right_margin",
    subclass,
    dict,
    weakref
)]
struct RightMarginFilter;

#[pymethods]
impl RightMarginFilter {
    fn __reduce__<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyTuple>> {
        crate::utils::reduce_with_dict(slf.as_any())
    }

    #[new]
    #[pyo3(signature = (*_args, **_kwargs))]
    fn new(_args: &Bound<'_, PyTuple>, _kwargs: Option<&Bound<'_, PyDict>>) -> Self {
        Self
    }

    #[classattr]
    fn keep_together(py: Python<'_>) -> PyResult<Py<PyAny>> {
        Ok(PyTuple::empty(py).into_any().unbind())
    }

    #[pyo3(signature = (width=None))]
    fn __init__(slf: &Bound<'_, Self>, width: Option<Obj<'_>>) -> PyResult<()> {
        let py = slf.py();
        match width {
            Some(w) => slf.setattr("width", w)?,
            None => slf.setattr("width", 79)?,
        }
        slf.setattr("line", PyString::new(py, ""))
    }

    fn _process(slf: &Bound<'_, Self>, _group: Obj<'_>, stream: Obj<'_>) -> TokenGen {
        TokenGen::new(
            slf.clone().into_any(),
            OutKind::RightMargin,
            stream,
            None,
            None,
        )
    }

    fn process(&self, _group: Obj<'_>) -> PyResult<Py<PyAny>> {
        Err(PyNotImplementedError::new_err(()))
    }
}

// ---------------------------------------------------------------------------------------

fn submodule<'py>(py: Python<'py>, name: &str) -> PyResult<Bound<'py, PyModule>> {
    let m = PyModule::new(py, name)?;
    m.setattr("__name__", format!("sqlparse.filters.{name}"))?;
    Ok(m)
}

/// Fill the module `filters`.
pub fn populate(module: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = module.py();
    module.setattr("__name__", "sqlparse.filters")?;
    // Token types are needed at call time; `filters` is populated before `tokens`.
    crate::tokens::populate(&PyModule::new(py, "tokens")?)?;

    let others = submodule(py, "others")?;
    others.add_class::<StripCommentsFilter>()?;
    others.add_class::<StripWhitespaceFilter>()?;
    others.add_class::<SpacesAroundOperatorsFilter>()?;
    others.add_class::<StripTrailingSemicolonFilter>()?;
    others.add_class::<SerializerUnicode>()?;
    let output = submodule(py, "output")?;
    output.add_class::<OutputFilter>()?;
    output.add_class::<OutputPythonFilter>()?;
    output.add_class::<OutputPHPFilter>()?;
    let margin = submodule(py, "right_margin")?;
    margin.add_class::<RightMarginFilter>()?;
    let tokens = submodule(py, "tokens")?;
    tokens.add_class::<CaseFilter>()?;
    tokens.add_class::<KeywordCaseFilter>()?;
    tokens.add_class::<IdentifierCaseFilter>()?;
    tokens.add_class::<TruncateStringFilter>()?;

    module.add_class::<StripCommentsFilter>()?;
    module.add_class::<StripWhitespaceFilter>()?;
    module.add_class::<SpacesAroundOperatorsFilter>()?;
    module.add_class::<StripTrailingSemicolonFilter>()?;
    module.add_class::<SerializerUnicode>()?;
    module.add_class::<OutputPythonFilter>()?;
    module.add_class::<OutputPHPFilter>()?;
    module.add_class::<RightMarginFilter>()?;
    module.add_class::<KeywordCaseFilter>()?;
    module.add_class::<IdentifierCaseFilter>()?;
    module.add_class::<TruncateStringFilter>()?;
    module.add("others", others)?;
    module.add("output", output)?;
    module.add("right_margin", margin)?;
    module.add("tokens", tokens)?;
    let reindent = submodule(py, "reindent")?;
    let aligned = submodule(py, "aligned_indent")?;
    indent::populate(py, module, &reindent, &aligned)?;
    Ok(())
}
