//! Python bindings for `sqlparse.lexer`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use pyo3::exceptions::{PyAttributeError, PyTypeError, PyUnicodeDecodeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict, PyList, PyString, PyTuple, PyType};
use sqlparse_port_core::lexer::{SourceText, EMPTY_MATCH_MESSAGE};
use sqlparse_port_core::pyregex;
use sqlparse_port_core::tokens::ERROR;

use crate::keywords;
use crate::tokens;
use crate::utils::{chars_of, py_string, unpack};

/// Result of a successful match.
#[pyclass(name = "Match", module = "re", frozen)]
struct Match {
    value: String,
    start: usize,
    end: usize,
}

#[pymethods]
impl Match {
    #[pyo3(signature = (*groups))]
    fn group(&self, py: Python<'_>, groups: &Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> {
        let whole = py_string(py, &self.value)?.unbind();
        match groups.len() {
            0 => Ok(whole),
            _ => {
                let mut out = Vec::new();
                for g in groups.iter() {
                    if g.extract::<i64>().ok() != Some(0) {
                        return Err(pyo3::exceptions::PyIndexError::new_err("no such group"));
                    }
                    out.push(whole.clone_ref(py));
                }
                if out.len() == 1 {
                    Ok(out.remove(0))
                } else {
                    Ok(PyTuple::new(py, out)?.into_any().unbind())
                }
            }
        }
    }

    fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
        let value = py_string(py, &self.value)?.repr()?;
        Ok(format!(
            "<re.Match object; span=({}, {}), match={}>",
            self.start, self.end, value
        ))
    }

    fn start(&self) -> usize {
        self.start
    }

    fn end(&self) -> usize {
        self.end
    }

    fn span(&self) -> (usize, usize) {
        (self.start, self.end)
    }
}

/// `pattern.match` of a compiled rule.
#[pyclass(name = "match", module = "re", frozen)]
struct Matcher {
    regex: Arc<pyregex::Compiled>,
    pattern: String,
}

/// Bound on cached programs, so arbitrary caller patterns cannot grow memory forever.
const MAX_CACHED_PATTERNS: usize = 128;

/// One compiled program per pattern, shared by every lexer (like `re`'s cache).
fn shared_regex(pattern: &str) -> Result<Arc<pyregex::Compiled>, String> {
    static CACHE: OnceLock<Mutex<HashMap<String, Arc<pyregex::Compiled>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some(r) = guard.get(pattern) {
            return Ok(Arc::clone(r));
        }
    }
    let regex = Arc::new(pyregex::compile_filtered(pattern)?);
    if let Ok(mut guard) = cache.lock() {
        if guard.len() >= MAX_CACHED_PATTERNS {
            guard.clear();
        }
        guard.insert(pattern.to_string(), Arc::clone(&regex));
    }
    Ok(regex)
}

/// Rebuild a rule matcher when unpickling.
#[pyfunction]
#[pyo3(name = "_rule_matcher")]
fn rule_matcher(py: Python<'_>, pattern: &str) -> PyResult<Matcher> {
    let regex = shared_regex(pattern).map_err(|m| regex_error(py, pattern, &m))?;
    Ok(Matcher {
        regex,
        pattern: pattern.to_string(),
    })
}

#[pymethods]
impl Matcher {
    fn __reduce__<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyTuple>> {
        let module = crate::top::root(py)?.getattr("lexer")?;
        let func = module.getattr("_rule_matcher")?;
        PyTuple::new(
            py,
            [func, PyTuple::new(py, [self.pattern.as_str()])?.into_any()],
        )
    }

    #[pyo3(signature = (string, pos=0))]
    fn __call__(&self, string: &Bound<'_, PyString>, pos: isize) -> PyResult<Option<Match>> {
        let chars = chars_of(string)?;
        let text = SourceText::new(&chars);
        let pos = usize::try_from(pos).unwrap_or(0).min(text.len());
        let end = text
            .match_compiled(&self.regex, pos)
            .map_err(|e| PyValueError::new_err(e.to_string()))?;
        Ok(end.map(|end| Match {
            value: text.slice(pos, end).to_string(),
            start: pos,
            end,
        }))
    }
}

/// Minimal stand-in for `threading.Lock`.
#[pyclass(name = "lock", module = "_thread", frozen)]
struct Lock {
    held: AtomicBool,
}

#[pymethods]
impl Lock {
    #[pyo3(signature = (blocking=true, timeout=-1.0))]
    fn acquire(&self, blocking: bool, timeout: f64) -> bool {
        let _ = (blocking, timeout);
        !self.held.swap(true, Ordering::SeqCst)
    }

    fn release(&self) -> PyResult<()> {
        if self.held.swap(false, Ordering::SeqCst) {
            Ok(())
        } else {
            Err(pyo3::exceptions::PyRuntimeError::new_err(
                "release unlocked lock",
            ))
        }
    }

    fn locked(&self) -> bool {
        self.held.load(Ordering::SeqCst)
    }

    fn __enter__(&self) -> bool {
        self.acquire(true, -1.0)
    }

    #[pyo3(signature = (*_args))]
    fn __exit__(&self, _args: &Bound<'_, PyTuple>) -> PyResult<()> {
        self.release()
    }
}

/// The Lexer supports configurable syntax.
/// To add support for additional keywords, use the `add_keywords` method.
#[pyclass(name = "Lexer", module = "sqlparse.lexer", subclass, dict)]
pub struct Lexer {}

fn zero_tuple<'py>(py: Python<'py>) -> Bound<'py, PyList> {
    PyList::empty(py)
}

#[pymethods]
impl Lexer {
    #[new]
    #[pyo3(signature = (*_args, **_kwargs))]
    fn new(_args: &Bound<'_, PyTuple>, _kwargs: Option<&Bound<'_, PyDict>>) -> Self {
        Self {}
    }

    /// Called only after the normal lookup failed; reports the original's class name.
    fn __getattr__(slf: &Bound<'_, Self>, name: &str) -> PyResult<Py<PyAny>> {
        let err = PyAttributeError::new_err(format!("'Lexer' object has no attribute '{name}'"));
        let val = err.value(slf.py());
        val.setattr("name", name)?;
        val.setattr("obj", slf)?;
        Err(err)
    }

    fn __reduce__<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyTuple>> {
        let py = slf.py();
        let state = slf.getattr("__dict__")?;
        let state = if state.is_truthy()? {
            state
        } else {
            py.None().into_bound(py)
        };
        PyTuple::new(
            py,
            [
                slf.get_type().into_any(),
                PyTuple::empty(py).into_any(),
                state,
            ],
        )
    }

    #[classattr]
    fn _default_instance(py: Python<'_>) -> Py<PyAny> {
        py.None()
    }

    #[classattr]
    fn _lock() -> Lock {
        Lock {
            held: AtomicBool::new(false),
        }
    }

    /// Returns the lexer instance used internally by the sqlparse core functions.
    #[classmethod]
    fn get_default_instance(cls: &Bound<'_, PyType>) -> PyResult<Py<PyAny>> {
        let py = cls.py();
        let lock = cls.getattr("_lock")?;
        lock.call_method0("__enter__")?;
        let result = (|| -> PyResult<()> {
            if cls.getattr("_default_instance")?.is_none() {
                let inst = cls.call0()?;
                cls.setattr("_default_instance", &inst)?;
                inst.call_method0("default_initialization")?;
            }
            Ok(())
        })();
        let none = py.None();
        let exit = lock.call_method1("__exit__", (&none, &none, &none));
        result?;
        exit?;
        Ok(cls.getattr("_default_instance")?.unbind())
    }

    /// Initialize the lexer with default dictionaries.
    fn default_initialization(slf: &Bound<'_, Self>) -> PyResult<()> {
        let py = slf.py();
        let tables = keywords::tables(py)?;
        slf.call_method0("clear")?;
        slf.call_method1("set_SQL_REGEX", (tables.sql_regex.bind(py),))?;
        for d in &tables.keyword_dicts {
            slf.call_method1("add_keywords", (d.bind(py),))?;
        }
        Ok(())
    }

    /// Clear all syntax configurations.
    fn clear(slf: &Bound<'_, Self>) -> PyResult<()> {
        let py = slf.py();
        slf.setattr("_SQL_REGEX", zero_tuple(py))?;
        slf.setattr("_keywords", zero_tuple(py))?;
        Ok(())
    }

    /// Set the list of regex that will parse the SQL.
    #[pyo3(name = "set_SQL_REGEX")]
    fn set_sql_regex(slf: &Bound<'_, Self>, sql_regex: &Bound<'_, PyAny>) -> PyResult<()> {
        let py = slf.py();
        let out = PyList::empty(py);
        for entry in sql_regex.try_iter()? {
            let [rx, tt]: [Bound<'_, PyAny>; 2] = unpack(&entry?, 2)?
                .try_into()
                .map_err(|_| PyTypeError::new_err("unpack"))?;
            if rx.is_instance_of::<PyBytes>() {
                return Err(PyValueError::new_err(
                    "cannot use UNICODE flag with a bytes pattern",
                ));
            }
            let Ok(rx) = rx.cast::<PyString>() else {
                return Err(PyTypeError::new_err(
                    "first argument must be string or compiled pattern",
                ));
            };
            let pattern = rx.to_string_lossy();
            let regex = shared_regex(&pattern).map_err(|m| regex_error(py, &pattern, &m))?;
            let matcher = Bound::new(
                py,
                Matcher {
                    regex,
                    pattern: pattern.to_string(),
                },
            )?;
            out.append(PyTuple::new(py, [matcher.into_any(), tt])?)?;
        }
        slf.setattr("_SQL_REGEX", out)?;
        Ok(())
    }

    /// Add keyword dictionaries.
    fn add_keywords(slf: &Bound<'_, Self>, keywords: &Bound<'_, PyAny>) -> PyResult<()> {
        lexer_attr(slf.as_any(), "_keywords")?.call_method1("append", (keywords,))?;
        Ok(())
    }

    /// Checks for a keyword.
    fn is_keyword(slf: &Bound<'_, Self>, value: &Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
        is_keyword(slf.as_any(), value)
    }

    /// Return an iterable of (tokentype, value) pairs generated from `text`.
    #[pyo3(signature = (text, encoding=None))]
    fn get_tokens(
        slf: &Bound<'_, Self>,
        text: Py<PyAny>,
        encoding: Option<Py<PyAny>>,
    ) -> TokenIter {
        TokenIter {
            lexer: slf.clone().into_any().unbind(),
            text: Some(text),
            encoding,
            state: None,
            finished: false,
        }
    }
}

fn is_keyword(lexer: &Bound<'_, PyAny>, value: &Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    let py = lexer.py();
    let val = value.call_method0("upper")?;
    for kwdict in lexer_attr(lexer, "_keywords")?.try_iter()? {
        let kwdict = kwdict?;
        if let Ok(d) = kwdict.cast_exact::<PyDict>() {
            if let Some(v) = d.get_item(&val)? {
                return Ok(PyTuple::new(py, [v, value.clone()])?.into_any().unbind());
            }
        } else if kwdict.contains(&val)? {
            let v = kwdict.get_item(&val)?;
            return Ok(PyTuple::new(py, [v, value.clone()])?.into_any().unbind());
        }
    }
    let name = tokens::to_py(py, sqlparse_port_core::tokens::NAME)?;
    Ok(PyTuple::new(py, [name, value.clone()])?.into_any().unbind())
}

enum Act {
    Token(Py<PyAny>),
    Keyword,
    Skip,
}

enum Matching {
    Native(Py<Matcher>),
    Call(Py<PyAny>),
}

struct Rule {
    matching: Matching,
    act: Act,
}

struct State {
    src: SourceText,
    pos: usize,
    rules: Option<Vec<Rule>>,
    text_obj: Option<Py<PyAny>>,
    error_pending: bool,
}

/// Iterator returned by `get_tokens` (a generator in the original).
#[pyclass(name = "generator", module = "builtins")]
pub struct TokenIter {
    lexer: Py<PyAny>,
    text: Option<Py<PyAny>>,
    encoding: Option<Py<PyAny>>,
    state: Option<State>,
    finished: bool,
}

fn load_text(
    py: Python<'_>,
    text: Bound<'_, PyAny>,
    encoding: Option<&Bound<'_, PyAny>>,
) -> PyResult<Vec<char>> {
    let mut text = text;
    let io = py
        .import("builtins")?
        .getattr("open")?
        .getattr("__self__")?;
    if text.is_instance(&io.getattr("_TextIOBase")?)? {
        text = text.call_method0("read")?;
    }
    if let Ok(s) = text.cast::<PyString>() {
        return chars_of(s);
    }
    if text.is_instance_of::<PyBytes>() {
        let decoded = match encoding {
            Some(enc) if enc.is_truthy()? => text.call_method1("decode", (enc,))?,
            _ => match text.call_method1("decode", ("utf-8",)) {
                Ok(v) => v,
                Err(e) if e.is_instance_of::<PyUnicodeDecodeError>(py) => {
                    text.call_method1("decode", ("unicode-escape",))?
                }
                Err(e) => return Err(e),
            },
        };
        return chars_of(decoded.cast::<PyString>()?);
    }
    Err(PyTypeError::new_err(format!(
        "Expected text or file-like object, got {}",
        text.get_type().repr()?
    )))
}

fn snapshot_rules(py: Python<'_>, lexer: &Bound<'_, PyAny>) -> PyResult<Vec<Rule>> {
    let list = lexer_attr(lexer, "_SQL_REGEX")?;
    let marker = keywords::process_as_keyword(py)?;
    let mut rules = Vec::new();
    for entry in list.try_iter()? {
        let [matcher, action] = {
            let v = unpack(&entry?, 2)?;
            let mut it = v.into_iter();
            match (it.next(), it.next()) {
                (Some(a), Some(b)) => [a, b],
                _ => return Err(PyTypeError::new_err("unpack")),
            }
        };
        let matching = match matcher.cast_into_exact::<Matcher>() {
            Ok(m) => Matching::Native(m.unbind()),
            Err(e) => Matching::Call(e.into_inner().unbind()),
        };
        let act = if tokens::is_token_type(&action)? {
            Act::Token(action.unbind())
        } else if action.is(&marker) {
            Act::Keyword
        } else {
            Act::Skip
        };
        rules.push(Rule { matching, act });
    }
    Ok(rules)
}

impl TokenIter {
    fn step(&mut self, py: Python<'_>) -> PyResult<Option<Py<PyAny>>> {
        if self.state.is_none() {
            let text = self
                .text
                .take()
                .ok_or_else(|| PyTypeError::new_err("exhausted"))?;
            let encoding = self.encoding.take();
            let s = load_text(
                py,
                text.into_bound(py),
                encoding.as_ref().map(|e| e.bind(py)),
            )?;
            let chars = s;
            self.state = Some(State {
                src: SourceText::new(&chars),
                pos: 0,
                rules: None,
                text_obj: None,
                error_pending: false,
            });
        }
        let lexer = self.lexer.clone_ref(py);
        let exact = lexer.bind(py).get_type().is(py.get_type::<Lexer>());
        let Some(st) = self.state.as_mut() else {
            return Ok(None);
        };
        let n = st.src.len();
        loop {
            if st.error_pending {
                return Err(PyValueError::new_err(EMPTY_MATCH_MESSAGE));
            }
            if st.pos >= n {
                return Ok(None);
            }
            let pos = st.pos;
            if let Some((end, tt)) = st.src.spans().resolve(pos) {
                let value = py_string(py, st.src.slice(pos, end))?;
                st.pos = end;
                let t = tokens::to_py(py, tt)?;
                return Ok(Some(PyTuple::new(py, [t, value])?.into_any().unbind()));
            }
            if st.rules.is_none() {
                let rules = snapshot_rules(py, lexer.bind(py))?;
                st.rules = Some(rules);
            }
            let mut found = None;
            if let Some(rules) = st.rules.as_ref() {
                for rule in rules {
                    match &rule.matching {
                        Matching::Native(matcher) => {
                            let end = st
                                .src
                                .match_compiled(&matcher.get().regex, pos)
                                .map_err(|e| PyValueError::new_err(e.to_string()))?;
                            if let Some(end) = end {
                                found = Some((rule, end, None));
                                break;
                            }
                        }
                        Matching::Call(f) => {
                            if st.text_obj.is_none() {
                                st.text_obj =
                                    Some(py_string(py, st.src.slice(0, n))?.into_any().unbind());
                            }
                            let Some(text) = st.text_obj.as_ref() else {
                                continue;
                            };
                            let m = f.bind(py).call1((text.bind(py), pos))?;
                            if !m.is_truthy()? {
                                continue;
                            }
                            let end: usize = m.call_method0("end")?.extract()?;
                            let value = m.call_method0("group")?;
                            found = Some((rule, end, Some(value)));
                            break;
                        }
                    }
                }
            }
            let Some((rule, end, matched)) = found else {
                st.pos += 1;
                let value = py_string(py, st.src.slice(pos, pos + 1))?;
                let t = tokens::to_py(py, ERROR)?;
                return Ok(Some(PyTuple::new(py, [t, value])?.into_any().unbind()));
            };
            let value = match matched {
                Some(v) => v,
                None => py_string(py, st.src.slice(pos, end))?.into_any(),
            };
            let out = match &rule.act {
                Act::Token(t) => Some(
                    PyTuple::new(py, [t.bind(py).clone(), value])?
                        .into_any()
                        .unbind(),
                ),
                Act::Keyword => {
                    let r = if exact {
                        is_keyword(lexer.bind(py), &value)?
                    } else {
                        lexer
                            .bind(py)
                            .call_method1("is_keyword", (value,))?
                            .unbind()
                    };
                    Some(r)
                }
                Act::Skip => None,
            };
            if end == pos {
                if out.is_some() {
                    st.error_pending = true;
                    return Ok(out);
                }
                return Err(PyValueError::new_err(EMPTY_MATCH_MESSAGE));
            }
            st.pos = end;
            if out.is_some() {
                return Ok(out);
            }
        }
    }
}

#[pymethods]
impl TokenIter {
    #[getter]
    fn __class__<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        crate::utils::generator_type(py)
    }

    fn __iter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> {
        slf
    }

    fn __next__(&mut self, py: Python<'_>) -> PyResult<Option<Py<PyAny>>> {
        if self.finished {
            return Ok(None);
        }
        let r = self.step(py);
        if !matches!(r, Ok(Some(_))) {
            self.finished = true;
        }
        r
    }
}

/// Tokenize sql.
#[pyfunction]
#[pyo3(signature = (sql, encoding=None))]
pub(crate) fn tokenize(
    py: Python<'_>,
    sql: Py<PyAny>,
    encoding: Option<Py<PyAny>>,
) -> PyResult<Py<PyAny>> {
    let cls = py.get_type::<Lexer>();
    let inst = cls.call_method0("get_default_instance")?;
    Ok(inst.call_method1("get_tokens", (sql, encoding))?.unbind())
}

/// Fill the module `lexer`.
pub fn populate(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.setattr("__name__", "sqlparse.lexer")?;
    module.add_class::<Lexer>()?;
    module.add_function(wrap_pyfunction!(tokenize, module)?)?;
    module.add_function(wrap_pyfunction!(rule_matcher, module)?)?;
    Ok(())
}

/// Attribute lookup on the lexer with the original's error message (the Python class
/// reports its bare name).
fn lexer_attr<'py>(lexer: &Bound<'py, PyAny>, name: &str) -> PyResult<Bound<'py, PyAny>> {
    lexer.getattr(name).map_err(|e| {
        let py = lexer.py();
        if e.is_instance_of::<pyo3::exceptions::PyAttributeError>(py) {
            let msg = e
                .value(py)
                .to_string()
                .replace("'sqlparse.lexer.Lexer'", "'Lexer'");
            return pyo3::exceptions::PyAttributeError::new_err(msg);
        }
        e
    })
}

/// Build an exception like `re.error` for a pattern that failed to compile.
fn regex_error(py: Python<'_>, pattern: &str, core_message: &str) -> PyErr {
    let build = || -> PyResult<PyErr> {
        let message = python_style_message(pattern, core_message);
        let builtins = py.import("builtins")?;
        let dict = PyDict::new(py);
        dict.set_item("__module__", "re")?;
        let class = builtins.getattr("type")?.call1((
            "error",
            PyTuple::new(py, [builtins.getattr("Exception")?])?,
            dict,
        ))?;
        let err = class.call1((message.as_str(),))?;
        if let Some((msg, rest)) = message.split_once(" at position ") {
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            if let Ok(pos) = digits.parse::<usize>() {
                let before: Vec<char> = pattern.chars().take(pos).collect();
                let last_nl = before.iter().rposition(|c| *c == '\n');
                let lineno = before.iter().filter(|c| **c == '\n').count() + 1;
                let colno = last_nl.map_or(pos + 1, |i| pos - i);
                err.setattr("msg", msg)?;
                err.setattr("pattern", pattern)?;
                err.setattr("pos", pos)?;
                err.setattr("lineno", lineno)?;
                err.setattr("colno", colno)?;
            }
        }
        Ok(PyErr::from_value(err))
    };
    build().unwrap_or_else(|e| e)
}

/// Message of the `re.error` CPython raises for the common syntax errors.
fn python_style_message(pattern: &str, core_message: &str) -> String {
    let chars: Vec<char> = pattern.chars().collect();
    let mut opens: Vec<usize> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '\\' => i += 1,
            '[' => {
                let start = i;
                let mut j = i + 1;
                if chars.get(j) == Some(&'^') {
                    j += 1;
                }
                if chars.get(j) == Some(&']') {
                    j += 1;
                }
                loop {
                    match chars.get(j) {
                        None => return format!("unterminated character set at position {start}"),
                        Some('\\') => j += 2,
                        Some(']') => break,
                        Some(_) => j += 1,
                    }
                }
                i = j;
            }
            '(' => opens.push(i),
            ')' if opens.pop().is_none() => {
                return format!("unbalanced parenthesis at position {i}");
            }
            _ => {}
        }
        i += 1;
    }
    if let Some(p) = opens.last() {
        return format!("missing ), unterminated subpattern at position {p}");
    }
    core_message.to_string()
}
