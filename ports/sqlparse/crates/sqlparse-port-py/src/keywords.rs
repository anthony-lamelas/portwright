//! Python bindings for `sqlparse.keywords`: keyword tables, `SQL_REGEX` and the
//! delimited-span finder.

use pyo3::exceptions::{PyAttributeError, PyTypeError};
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::{PyDict, PyList, PyString, PyTuple};
use sqlparse_port_core::delimited::{self, DelimitedSpans as CoreSpans};
use sqlparse_port_core::keyword_tables::{self as kt, Action};
use sqlparse_port_core::TokenType;

use crate::tokens;
use crate::utils::unpack;

static PROCESS: PyOnceLock<Py<PyAny>> = PyOnceLock::new();
static NO_SPANS: PyOnceLock<Py<DelimitedSpans>> = PyOnceLock::new();
static TABLES: PyOnceLock<Tables> = PyOnceLock::new();

/// The default module-level tables, in the order `default_initialization` loads them.
pub struct Tables {
    /// `SQL_REGEX`
    pub sql_regex: Py<PyAny>,
    /// `KEYWORDS_COMMON` ... `KEYWORDS` in load order.
    pub keyword_dicts: Vec<Py<PyAny>>,
}

/// The default tables.
///
/// # Errors
/// Fails if the module was not initialised.
pub fn tables(py: Python<'_>) -> PyResult<&'static Tables> {
    TABLES
        .get(py)
        .ok_or_else(|| PyAttributeError::new_err("sqlparse.keywords is not initialised"))
}

/// The `PROCESS_AS_KEYWORD` marker object.
///
/// # Errors
/// Fails if the module was not initialised.
pub fn process_as_keyword(py: Python<'_>) -> PyResult<Bound<'_, PyAny>> {
    PROCESS
        .get(py)
        .map(|p| p.bind(py).clone())
        .ok_or_else(|| PyAttributeError::new_err("sqlparse.keywords is not initialised"))
}

/// Opener and closer positions of dollar-quoted literals and multiline comments.
#[pyclass(name = "DelimitedSpans", module = "sqlparse.keywords", subclass)]
pub struct DelimitedSpans {
    openers: Option<Py<PyAny>>,
    closers: Option<Py<PyAny>>,
}

fn unset(name: &str) -> PyErr {
    PyAttributeError::new_err(format!("'DelimitedSpans' object has no attribute '{name}'"))
}

#[pymethods]
impl DelimitedSpans {
    fn __reduce__<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyTuple>> {
        let py = slf.py();
        let cls = slf.get_type();
        let slots = PyDict::new(py);
        let this = slf.borrow();
        if let Some(o) = &this.openers {
            slots.set_item("openers", o)?;
        }
        if let Some(c) = &this.closers {
            slots.set_item("_closers", c)?;
        }
        let state = PyTuple::new(py, [py.None(), slots.into_any().unbind()])?;
        PyTuple::new(
            py,
            [
                cls.getattr("__new__")?,
                PyTuple::new(py, [cls.into_any()])?.into_any(),
                state.into_any(),
            ],
        )
    }

    /// Protocols 0 and 1 cannot pickle a class with `__slots__` and no `__getstate__`.
    #[pyo3(signature = (protocol=0))]
    fn __reduce_ex__<'py>(slf: &Bound<'py, Self>, protocol: i64) -> PyResult<Bound<'py, PyTuple>> {
        if protocol < 2 {
            return Err(PyTypeError::new_err(
                "a class that defines __slots__ without defining __getstate__ cannot be pickled",
            ));
        }
        Self::__reduce__(slf)
    }

    #[classattr]
    fn __slots__() -> (&'static str, &'static str) {
        ("_closers", "openers")
    }

    #[new]
    #[pyo3(signature = (*_args, **_kwargs))]
    fn new(_args: &Bound<'_, PyTuple>, _kwargs: Option<&Bound<'_, PyDict>>) -> Self {
        Self {
            openers: None,
            closers: None,
        }
    }

    #[pyo3(signature = (openers, closers))]
    fn __init__(&mut self, openers: Py<PyAny>, closers: Py<PyAny>) {
        self.openers = Some(openers);
        self.closers = Some(closers);
    }

    #[getter]
    fn get_openers(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        self.openers
            .as_ref()
            .map(|o| o.clone_ref(py))
            .ok_or_else(|| unset("openers"))
    }

    #[setter]
    fn set_openers(&mut self, value: Py<PyAny>) {
        self.openers = Some(value);
    }

    #[getter(_closers)]
    fn get_closers(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        self.closers
            .as_ref()
            .map(|o| o.clone_ref(py))
            .ok_or_else(|| unset("_closers"))
    }

    #[setter(_closers)]
    fn set_closers(&mut self, value: Py<PyAny>) {
        self.closers = Some(value);
    }

    /// Return ``(end offset, token type)`` for the span opening at `pos`, or None if
    /// its closing delimiter is missing.
    fn resolve(&self, py: Python<'_>, pos: &Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
        let openers = self.get_openers(py)?;
        let item = openers.bind(py).get_item(pos)?;
        let [opener_end, tag, ttype]: [Bound<'_, PyAny>; 3] = unpack(&item, 3)?
            .try_into()
            .map_err(|_| PyTypeError::new_err("unpack"))?;
        let closers = self.get_closers(py)?;
        let pair = closers.bind(py).get_item(tag)?;
        let [starts, ends]: [Bound<'_, PyAny>; 2] = unpack(&pair, 2)?
            .try_into()
            .map_err(|_| PyTypeError::new_err("unpack"))?;
        let mut lo = 0usize;
        let mut hi = starts.len()?;
        while lo < hi {
            let mid = (lo + hi) / 2;
            if starts.get_item(mid)?.lt(&opener_end)? {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        if lo == starts.len()? {
            return Ok(py.None());
        }
        Ok(PyTuple::new(py, [ends.get_item(lo)?, ttype])?
            .into_any()
            .unbind())
    }
}

/// `collections.defaultdict(lambda: ([], []))` as `find_delimited_spans` builds it.
#[pyclass(name = "defaultdict", module = "collections", extends = PyDict)]
struct DefaultDict {
    factory: Py<PyAny>,
}

fn new_default_dict(py: Python<'_>) -> PyResult<Bound<'_, DefaultDict>> {
    let inner = pyo3::types::PyCFunction::new_closure(
        py,
        Some(c"<lambda>"),
        None,
        |args: &Bound<'_, PyTuple>, _kw: Option<&Bound<'_, PyDict>>| -> PyResult<Py<PyAny>> {
            let py = args.py();
            Ok(PyTuple::new(py, [PyList::empty(py), PyList::empty(py)])?
                .into_any()
                .unbind())
        },
    )?;
    let factory = Bound::new(
        py,
        crate::utils::FnLike::new(
            inner.into_any().unbind(),
            "<lambda>",
            "find_delimited_spans.<locals>.<lambda>",
        ),
    )?;
    Bound::new(
        py,
        DefaultDict {
            factory: factory.into_any().unbind(),
        },
    )
}

#[pymethods]
impl DefaultDict {
    fn __missing__(slf: &Bound<'_, Self>, key: &Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
        let value = slf.borrow().factory.bind(slf.py()).call0()?;
        slf.as_any().set_item(key, &value)?;
        Ok(value.unbind())
    }

    #[getter]
    fn default_factory(&self, py: Python<'_>) -> Py<PyAny> {
        self.factory.clone_ref(py)
    }

    fn __repr__(slf: &Bound<'_, Self>) -> PyResult<String> {
        let py = slf.py();
        let items = py
            .get_type::<PyDict>()
            .call_method1("__repr__", (slf,))?
            .to_string();
        let factory = slf.borrow().factory.bind(py).repr()?;
        Ok(format!("defaultdict({factory}, {items})"))
    }

    fn __copy__<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, DefaultDict>> {
        let copy = new_default_dict(slf.py())?;
        copy.as_any().call_method1("update", (slf,))?;
        Ok(copy)
    }

    #[pyo3(signature = (_memo=None))]
    fn __deepcopy__<'py>(
        slf: &Bound<'py, Self>,
        _memo: Option<&Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, DefaultDict>> {
        let py = slf.py();
        let copy = new_default_dict(py)?;
        let list = py.get_type::<PyList>();
        let dict = slf.as_any().cast::<PyDict>()?;
        for (k, v) in dict.iter() {
            let pair = PyTuple::new(
                py,
                v.try_iter()?
                    .map(|part| part.and_then(|p| list.call1((p,))))
                    .collect::<PyResult<Vec<_>>>()?,
            )?;
            copy.as_any().set_item(k, pair)?;
        }
        Ok(copy)
    }

    /// The factory is a local function, so pickling fails like in the original.
    fn __reduce__(&self) -> PyResult<()> {
        Err(PyAttributeError::new_err(
            "Can't get local object 'find_delimited_spans.<locals>.<lambda>'",
        ))
    }
}

fn build_spans(py: Python<'_>, spans: &CoreSpans) -> PyResult<Py<DelimitedSpans>> {
    let openers = PyDict::new(py);
    for (pos, o) in &spans.openers {
        let value = PyTuple::new(
            py,
            [
                o.end.into_pyobject(py)?.into_any(),
                PyString::new(py, &o.tag).into_any(),
                tokens::to_py(py, o.ttype)?,
            ],
        )?;
        openers.set_item(*pos, value)?;
    }
    let closers = new_default_dict(py)?;
    for (tag, (starts, ends)) in &spans.closers {
        let pair = PyTuple::new(py, [PyList::new(py, starts)?, PyList::new(py, ends)?])?;
        closers.as_any().set_item(tag, pair)?;
    }
    Py::new(
        py,
        DelimitedSpans {
            openers: Some(openers.into_any().unbind()),
            closers: Some(closers.into_any().unbind()),
        },
    )
}

/// Locate the delimiters of dollar-quoted literals and multiline comments in `text`.
#[pyfunction]
fn find_delimited_spans(py: Python<'_>, text: &Bound<'_, PyAny>) -> PyResult<Py<DelimitedSpans>> {
    let Ok(s) = text.cast::<PyString>() else {
        return Err(PyTypeError::new_err(format!(
            "argument of type '{}' is not iterable",
            text.get_type().name()?
        )));
    };
    let chars: Vec<char> = crate::utils::chars_of(s)?;
    let spans = delimited::find_delimited_spans(&chars);
    if !chars.contains(&'$') && !chars.windows(2).any(|w| w == ['/', '*']) {
        if let Some(none) = NO_SPANS.get(py) {
            return Ok(none.clone_ref(py));
        }
    }
    build_spans(py, &spans)
}

fn action_to_py<'py>(py: Python<'py>, action: Action) -> PyResult<Bound<'py, PyAny>> {
    match action {
        Action::Token(t) => tokens::to_py(py, t),
        Action::ProcessAsKeyword => process_as_keyword(py),
    }
}

fn keyword_dict<'py>(py: Python<'py>, table: &[(&str, TokenType)]) -> PyResult<Bound<'py, PyDict>> {
    let d = PyDict::new(py);
    for (k, t) in table {
        d.set_item(k, tokens::to_py(py, *t)?)?;
    }
    Ok(d)
}

/// Fill the module `keywords`.
pub fn populate(module: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = module.py();
    module.setattr("__name__", "sqlparse.keywords")?;
    let marker = py.import("builtins")?.getattr("object")?.call0()?;
    let _ = PROCESS.set(py, marker.clone().unbind());
    let marker = process_as_keyword(py)?;
    module.add("PROCESS_AS_KEYWORD", marker)?;

    let none_spans = Py::new(
        py,
        DelimitedSpans {
            openers: Some(PyDict::new(py).into_any().unbind()),
            closers: Some(PyDict::new(py).into_any().unbind()),
        },
    )?;
    let _ = NO_SPANS.set(py, none_spans.clone_ref(py));
    module.add("_NO_SPANS", none_spans)?;
    module.add("_COMMENT_TAG", delimited::COMMENT_TAG)?;
    module.add_class::<DelimitedSpans>()?;
    module
        .getattr("DelimitedSpans")?
        .setattr("__module__", "sqlparse.keywords")?;
    module.add_function(wrap_pyfunction!(find_delimited_spans, module)?)?;
    module.add_class::<DefaultDict>()?;

    let rules = PyList::empty(py);
    for (pattern, action) in kt::SQL_REGEX {
        rules.append(PyTuple::new(
            py,
            [
                PyString::new(py, pattern).into_any(),
                action_to_py(py, *action)?,
            ],
        )?)?;
    }
    module.add("SQL_REGEX", &rules)?;
    let mut order = Vec::new();
    let named: [(&str, &[(&str, TokenType)]); 9] = [
        ("KEYWORDS", kt::KEYWORDS),
        ("KEYWORDS_COMMON", kt::KEYWORDS_COMMON),
        ("KEYWORDS_ORACLE", kt::KEYWORDS_ORACLE),
        ("KEYWORDS_MYSQL", kt::KEYWORDS_MYSQL),
        ("KEYWORDS_PLPGSQL", kt::KEYWORDS_PLPGSQL),
        ("KEYWORDS_HQL", kt::KEYWORDS_HQL),
        ("KEYWORDS_MSACCESS", kt::KEYWORDS_MSACCESS),
        ("KEYWORDS_SNOWFLAKE", kt::KEYWORDS_SNOWFLAKE),
        ("KEYWORDS_BIGQUERY", kt::KEYWORDS_BIGQUERY),
    ];
    let mut dicts = Vec::new();
    for (name, table) in named {
        let d = keyword_dict(py, table)?;
        module.add(name, &d)?;
        dicts.push((name, d));
    }
    for want in [
        "KEYWORDS_COMMON",
        "KEYWORDS_ORACLE",
        "KEYWORDS_MYSQL",
        "KEYWORDS_PLPGSQL",
        "KEYWORDS_HQL",
        "KEYWORDS_MSACCESS",
        "KEYWORDS_SNOWFLAKE",
        "KEYWORDS_BIGQUERY",
        "KEYWORDS",
    ] {
        if let Some((_, d)) = dicts.iter().find(|(n, _)| *n == want) {
            order.push(d.clone().into_any().unbind());
        }
    }
    let _ = TABLES.set(
        py,
        Tables {
            sql_regex: rules.into_any().unbind(),
            keyword_dicts: order,
        },
    );
    Ok(())
}
