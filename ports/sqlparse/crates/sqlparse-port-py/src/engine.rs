//! Python bindings for `sqlparse.engine`.

use std::sync::Mutex;

use pyo3::exceptions::{PyAttributeError, PyIndexError, PyRecursionError, PyValueError};
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::{PyDict, PyIterator, PyList, PyModule, PyTuple};
use sqlparse_port_core::grouping::{self, GroupingError, Limits, Pass};
use sqlparse_port_core::splitter::{RawToken, Splitter};
use sqlparse_port_core::sql::{NodeKind, SqlError, Tree};

use crate::exceptions::SQLParseError;
use crate::sql::{handle, rust_string, ttype_to_core, Sh, H};
use crate::utils::unpack;

static GROUPING: PyOnceLock<Py<PyModule>> = PyOnceLock::new();

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

// ---------------------------------------------------------------------------------------
// grouping

fn opt_limit(module: &Bound<'_, PyModule>, name: &str, default: i64) -> PyResult<Option<i64>> {
    match module.getattr(name) {
        Ok(v) if v.is_none() => Ok(None),
        Ok(v) => Ok(Some(v.extract::<i64>().unwrap_or(default))),
        Err(_) => Ok(Some(default)),
    }
}

fn read_limits(module: &Bound<'_, PyModule>) -> PyResult<Limits> {
    Ok(Limits {
        max_depth: opt_limit(module, "MAX_GROUPING_DEPTH", 100)?,
        max_tokens: opt_limit(module, "MAX_GROUPING_TOKENS", 10000)?,
    })
}

fn group_err(e: GroupingError) -> PyErr {
    match e {
        GroupingError::Parse(m) => SQLParseError::new_err(m),
        GroupingError::Sql(SqlError::Index(m)) => PyIndexError::new_err(m),
        GroupingError::Sql(SqlError::Value(m)) => PyValueError::new_err(m),
        GroupingError::Recursion => PyRecursionError::new_err("maximum recursion depth exceeded"),
        _ => PyValueError::new_err("grouping failed"),
    }
}

/// The attribute the original touches first on a non-token-list argument.
fn first_attr(pass: Pass) -> &'static str {
    match pass {
        Pass::Identifier
        | Pass::Over
        | Pass::Comments
        | Pass::Where
        | Pass::Aliased
        | Pass::Functions
        | Pass::Order
        | Pass::AlignComments => "get_sublists",
        Pass::Values => "token_next_by",
        _ => "tokens",
    }
}

fn apply(py: Python<'_>, obj: &Bound<'_, PyAny>, passes: &[Pass]) -> PyResult<()> {
    let attr = passes.first().map_or("tokens", |&p| first_attr(p));
    let h = H::of(obj, attr)?;
    let is_leaf = h.tree().node(h.id).kind == NodeKind::Token;
    if is_leaf {
        return Err(PyAttributeError::new_err(format!(
            "'{}' object has no attribute '{attr}'",
            obj.get_type().name()?
        )));
    }
    let module = match GROUPING.get(py) {
        Some(m) => m.bind(py).clone(),
        None => return Ok(()),
    };
    let limits = read_limits(&module)?;
    let mut tree = h.tree();
    for &p in passes {
        grouping::run_pass(&mut tree, h.id, p, &limits).map_err(group_err)?;
    }
    tree.shrink();
    Ok(())
}

macro_rules! group_fns {
    ($($fname:ident => $pass:expr),* $(,)?) => {
        $(
            #[pyfunction]
            fn $fname(py: Python<'_>, tlist: &Bound<'_, PyAny>) -> PyResult<()> {
                apply(py, tlist, &[$pass])
            }
        )*
        fn add_group_fns(m: &Bound<'_, PyModule>) -> PyResult<()> {
            $( m.add_function(wrap_pyfunction!($fname, m)?)?; )*
            Ok(())
        }
    };
}

group_fns! {
    group_brackets => Pass::Brackets,
    group_parenthesis => Pass::Parenthesis,
    group_case => Pass::Case,
    group_if => Pass::If,
    group_for => Pass::For,
    group_begin => Pass::Begin,
    group_typecasts => Pass::Typecasts,
    group_tzcasts => Pass::Tzcasts,
    group_typed_literal => Pass::TypedLiteral,
    group_period => Pass::Period,
    group_as => Pass::As,
    group_assignment => Pass::Assignment,
    group_comparison => Pass::Comparison,
    group_identifier => Pass::Identifier,
    group_over => Pass::Over,
    group_arrays => Pass::Arrays,
    group_operator => Pass::Operator,
    group_identifier_list => Pass::IdentifierList,
    group_comments => Pass::Comments,
    group_where => Pass::Where,
    group_aliased => Pass::Aliased,
    group_functions => Pass::Functions,
    group_order => Pass::Order,
    align_comments => Pass::AlignComments,
    group_values => Pass::Values,
}

/// Group a statement.
#[pyfunction]
fn group<'py>(py: Python<'py>, stmt: Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    apply(py, &stmt, &grouping::GROUP_ORDER)?;
    Ok(stmt)
}

// ---------------------------------------------------------------------------------------
// StatementSplitter

fn make_statement<'py>(py: Python<'py>, toks: Vec<RawToken>) -> PyResult<Bound<'py, PyAny>> {
    let mut tree = Tree::new();
    let ids: Vec<_> = toks.iter().map(|(tt, v)| tree.new_leaf(*tt, v)).collect();
    let id = tree.new_group(NodeKind::Statement, ids);
    let shared = Sh::new(py, tree)?;
    handle(py, &shared, id)
}

/// Filter that split stream at individual statements.
#[pyclass(
    name = "StatementSplitter",
    module = "sqlparse.engine.statement_splitter",
    subclass,
    dict,
    weakref
)]
pub struct PyStatementSplitter {
    state: Mutex<Splitter>,
}

#[pymethods]
impl PyStatementSplitter {
    #[new]
    #[pyo3(signature = (*_args, **_kwargs))]
    fn new(_args: &Bound<'_, PyTuple>, _kwargs: Option<&Bound<'_, PyDict>>) -> Self {
        Self {
            state: Mutex::new(Splitter::new()),
        }
    }

    fn __init__(&self) {
        lock(&self.state).reset();
    }

    /// Process the stream.
    fn process(slf: &Bound<'_, Self>, stream: Py<PyAny>) -> SplitIter {
        SplitIter {
            splitter: slf.clone().unbind(),
            stream: Some(stream),
            iter: None,
            done: false,
            pending: None,
        }
    }

    fn _reset(&self) {
        lock(&self.state).reset();
    }

    #[getter]
    fn level(&self) -> i64 {
        lock(&self.state).level
    }

    #[getter]
    fn consume_ws(&self) -> bool {
        lock(&self.state).consume_ws
    }

    fn __reduce__<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyAny>> {
        let py = slf.py();
        Ok(PyTuple::new(
            py,
            [slf.get_type().into_any(), PyTuple::empty(py).into_any()],
        )?
        .into_any())
    }
}

/// Generator returned by `StatementSplitter.process`.
#[pyclass(name = "generator", module = "builtins")]
pub struct SplitIter {
    splitter: Py<PyStatementSplitter>,
    stream: Option<Py<PyAny>>,
    iter: Option<Py<PyAny>>,
    done: bool,
    pending: Option<(Option<sqlparse_port_core::TokenType>, String)>,
}

impl SplitIter {
    fn step<'py>(&mut self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyAny>>> {
        if self.iter.is_none() {
            let Some(stream) = self.stream.take() else {
                return Ok(None);
            };
            self.iter = Some(stream.bind(py).try_iter()?.into_any().unbind());
        }
        let Some(it) = self.iter.as_ref() else {
            return Ok(None);
        };
        let mut it = it.bind(py).clone().cast_into::<PyIterator>()?;
        let sp = self.splitter.bind(py).borrow();
        if let Some((tt, v)) = self.pending.take() {
            let mut st = lock(&sp.state);
            st.reset();
            st.feed(tt, &v)
                .map_err(|_| pyo3::exceptions::PyIndexError::new_err("list index out of range"))?;
        }
        loop {
            let Some(item) = it.next() else {
                self.done = true;
                let rest = lock(&sp.state).finish();
                return rest.map(|t| make_statement(py, t)).transpose();
            };
            let item = item?;
            let parts = unpack(&item, 2)?;
            let ttype = ttype_to_core(&parts[0]);
            let value = rust_string(&parts[1])?;
            let mut st = lock(&sp.state);
            if st.completes_statement(ttype) {
                let toks = st.tokens.clone();
                drop(st);
                self.pending = Some((ttype, value));
                return make_statement(py, toks).map(Some);
            }
            st.feed(ttype, &value)
                .map_err(|_| pyo3::exceptions::PyIndexError::new_err("list index out of range"))?;
        }
    }
}

#[pymethods]
impl SplitIter {
    #[getter]
    fn __class__<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        crate::utils::generator_type(py)
    }

    fn __iter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> {
        slf
    }

    fn __next__<'py>(&mut self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyAny>>> {
        if self.done {
            return Ok(None);
        }
        let r = self.step(py);
        if !matches!(r, Ok(Some(_))) {
            self.done = true;
        }
        r
    }
}

// ---------------------------------------------------------------------------------------
// FilterStack

/// Fallback for `filters.StripTrailingSemicolonFilter`.
#[pyclass(
    name = "StripTrailingSemicolonFilter",
    module = "sqlparse.filters.others"
)]
pub struct TrailingSemicolonStripper;

#[pymethods]
impl TrailingSemicolonStripper {
    fn process<'py>(&self, stmt: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
        let py = stmt.py();
        let tokens = crate::utils::tokens_as_list(stmt.getattr("tokens")?)?;
        let mut changed = false;
        while let Some(last) = tokens.iter().last() {
            if last.getattr("is_whitespace")?.is_truthy()? || last.getattr("value")?.eq(";")? {
                tokens.del_item(tokens.len() - 1)?;
                changed = true;
            } else {
                break;
            }
        }
        if changed {
            stmt.setattr("tokens", tokens)?;
        }
        let _ = py;
        Ok(stmt.clone())
    }
}

/// The filter stack.
#[pyclass(
    name = "FilterStack",
    module = "sqlparse.engine.filter_stack",
    subclass,
    dict,
    weakref
)]
pub struct PyFilterStack;

#[pymethods]
impl PyFilterStack {
    #[new]
    #[pyo3(signature = (*_args, **_kwargs))]
    fn new(_args: &Bound<'_, PyTuple>, _kwargs: Option<&Bound<'_, PyDict>>) -> Self {
        Self
    }

    #[pyo3(signature = (strip_semicolon=None))]
    fn __init__(slf: &Bound<'_, Self>, strip_semicolon: Option<&Bound<'_, PyAny>>) -> PyResult<()> {
        let py = slf.py();
        slf.setattr("preprocess", PyList::empty(py))?;
        let stmtprocess = PyList::empty(py);
        slf.setattr("stmtprocess", &stmtprocess)?;
        slf.setattr("postprocess", PyList::empty(py))?;
        slf.setattr("_grouping", false)?;
        if let Some(s) = strip_semicolon {
            if s.is_truthy()? {
                let filters = crate::top::root(py)?.getattr("filters")?;
                let filter = match filters.getattr("StripTrailingSemicolonFilter") {
                    Ok(cls) => cls.call0()?,
                    // The `filters` module is populated by another task; use the
                    // built-in equivalent while it is absent.
                    Err(_) => Bound::new(py, TrailingSemicolonStripper)?.into_any(),
                };
                stmtprocess.append(filter)?;
            }
        }
        Ok(())
    }

    fn enable_grouping(slf: &Bound<'_, Self>) -> PyResult<()> {
        slf.setattr("_grouping", true)
    }

    #[pyo3(signature = (sql, encoding=None))]
    fn run(slf: &Bound<'_, Self>, sql: Py<PyAny>, encoding: Option<Py<PyAny>>) -> RunIter {
        RunIter {
            stack: slf.clone().into_any().unbind(),
            sql: Some(sql),
            encoding,
            inner: None,
            done: false,
        }
    }

    fn __reduce__<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyAny>> {
        let py = slf.py();
        let state = slf.getattr("__dict__")?.call_method0("copy")?;
        Ok(PyTuple::new(
            py,
            [
                slf.get_type().into_any(),
                PyTuple::empty(py).into_any(),
                state,
            ],
        )?
        .into_any())
    }
}

/// Generator returned by `FilterStack.run`.
#[pyclass(name = "generator", module = "builtins")]
pub struct RunIter {
    stack: Py<PyAny>,
    sql: Option<Py<PyAny>>,
    encoding: Option<Py<PyAny>>,
    inner: Option<Py<PyAny>>,
    done: bool,
}

fn recursion_to_parse_error(py: Python<'_>, err: PyErr) -> PyErr {
    if err.is_instance_of::<PyRecursionError>(py) {
        let new = SQLParseError::new_err("Maximum recursion depth exceeded");
        new.set_cause(py, Some(err));
        new
    } else {
        err
    }
}

impl RunIter {
    fn start(&mut self, py: Python<'_>) -> PyResult<()> {
        let stack = self.stack.bind(py);
        let sql = self.sql.take().unwrap_or_else(|| py.None());
        let encoding = self.encoding.take().unwrap_or_else(|| py.None());
        let mut stream = crate::lexer::tokenize(py, sql, Some(encoding))?.into_bound(py);
        for filter in stack.getattr("preprocess")?.try_iter()? {
            stream = filter?.call_method1("process", (stream,))?;
        }
        let splitter = Bound::new(
            py,
            PyStatementSplitter {
                state: Mutex::new(Splitter::new()),
            },
        )?;
        let it = PyStatementSplitter::process(&splitter, stream.unbind());
        self.inner = Some(Bound::new(py, it)?.into_any().unbind());
        Ok(())
    }

    fn step<'py>(&mut self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyAny>>> {
        if self.inner.is_none() {
            self.start(py)?;
        }
        let Some(inner) = self.inner.as_ref() else {
            return Ok(None);
        };
        let mut it = inner.bind(py).clone().cast_into::<PyIterator>()?;
        let Some(stmt) = it.next() else {
            return Ok(None);
        };
        let mut stmt = stmt?;
        let stack = self.stack.bind(py);
        if stack.getattr("_grouping")?.is_truthy()? {
            apply(py, &stmt, &grouping::GROUP_ORDER)?;
        }
        for filter in stack.getattr("stmtprocess")?.try_iter()? {
            filter?.call_method1("process", (&stmt,))?;
        }
        for filter in stack.getattr("postprocess")?.try_iter()? {
            stmt = filter?.call_method1("process", (&stmt,))?;
        }
        Ok(Some(stmt))
    }
}

#[pymethods]
impl RunIter {
    #[getter]
    fn __class__<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        crate::utils::generator_type(py)
    }

    fn __iter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> {
        slf
    }

    fn __next__<'py>(&mut self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyAny>>> {
        if self.done {
            return Ok(None);
        }
        match self.step(py) {
            Ok(Some(s)) => Ok(Some(s)),
            Ok(None) => {
                self.done = true;
                Ok(None)
            }
            Err(e) => {
                self.done = true;
                Err(recursion_to_parse_error(py, e))
            }
        }
    }
}

// ---------------------------------------------------------------------------------------

/// Fill the module `engine`.
pub fn populate(module: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = module.py();
    module.setattr("__name__", "sqlparse.engine")?;
    // Token types are needed below, and `engine` is populated before `tokens`.
    crate::tokens::populate(&PyModule::new(py, "tokens")?)?;

    let grouping_mod = PyModule::new(py, "grouping")?;
    grouping_mod.setattr("__name__", "sqlparse.engine.grouping")?;
    add_group_fns(&grouping_mod)?;
    grouping_mod.add_function(wrap_pyfunction!(group, &grouping_mod)?)?;
    // `@recurse` wraps these in `utils`, whose module name the wrappers keep.
    for name in [
        "group_identifier",
        "group_over",
        "group_comments",
        "group_where",
        "group_aliased",
        "group_functions",
        "group_order",
        "align_comments",
    ] {
        grouping_mod
            .getattr(name)?
            .setattr("__module__", "sqlparse.utils")?;
    }
    grouping_mod.add("MAX_GROUPING_DEPTH", 100)?;
    grouping_mod.add("MAX_GROUPING_TOKENS", 10000)?;
    let tok = |paths: &[sqlparse_port_core::TokenType]| -> PyResult<Bound<'_, PyAny>> {
        let items = paths
            .iter()
            .map(|&t| crate::tokens::to_py(py, t))
            .collect::<PyResult<Vec<_>>>()?;
        Ok(PyTuple::new(py, items)?.into_any())
    };
    use sqlparse_port_core::tokens as ct;
    grouping_mod.add(
        "T_NUMERICAL",
        tok(&[ct::NUMBER, ct::NUMBER_INTEGER, ct::NUMBER_FLOAT])?,
    )?;
    grouping_mod.add(
        "T_STRING",
        tok(&[ct::STRING, ct::STRING_SINGLE, ct::STRING_SYMBOL])?,
    )?;
    grouping_mod.add("T_NAME", tok(&[ct::NAME, ct::NAME_PLACEHOLDER])?)?;
    let _ = GROUPING.set(py, grouping_mod.clone().unbind());

    let fs_mod = PyModule::new(py, "filter_stack")?;
    fs_mod.setattr("__name__", "sqlparse.engine.filter_stack")?;
    fs_mod.add_class::<PyFilterStack>()?;
    let ss_mod = PyModule::new(py, "statement_splitter")?;
    ss_mod.setattr("__name__", "sqlparse.engine.statement_splitter")?;
    ss_mod.add_class::<PyStatementSplitter>()?;

    module.add_class::<PyFilterStack>()?;
    module.add_class::<PyStatementSplitter>()?;
    module.add("grouping", grouping_mod)?;
    module.add("filter_stack", fs_mod)?;
    module.add("statement_splitter", ss_mod)?;
    Ok(())
}
