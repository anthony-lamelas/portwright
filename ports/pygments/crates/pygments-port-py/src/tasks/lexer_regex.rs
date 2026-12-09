//! Python layer of plan task `lexer_regex`: the regex lexers of `pygments.lexer`
//! (`RegexLexerMeta`, `RegexLexer`, `ExtendedRegexLexer`, `ProfilingRegexLexer`,
//! `LexerContext`, `include`, `inherit`, `combined`, `bygroups`, `using`, `this`,
//! `default`, `words`, `do_insertions`).
//!
//! Like `lexer_base`, the classes are made at runtime with `type()` so that user classes
//! subclass them (and `RegexLexerMeta`) as in the original. Rules are matched with the
//! vendored `pc_re` engine; the matching function stored in `_tokens` is the bound
//! `match` of a native `re.Pattern`, which the lexing loops recognise and call directly.

use std::collections::HashMap;
use std::ffi::CString;
use std::sync::{Arc, Mutex, OnceLock};

use num_bigint::BigInt;
use pc_re_port_core::api::compile_cached;
use pc_re_port_core::matching::Mode;
use pc_re_port_core::{Match as CoreMatch, Pattern, Value};
use pygments_port_core::lexer_regex::{has_pop_prefix, int_pop_start, name_kind, NameKind};
use pyo3::exceptions::{PyAssertionError, PyException, PyIndexError, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{
    PyBool, PyCFunction, PyDict, PyFloat, PyInt, PyIterator, PyList, PySlice, PyString, PyTuple,
    PyType,
};

use super::core_misc::{pystr_from_slice, pystr_to_vec};
use super::lexer_base::{arg, class_dict, make_gen, pyfn, truthy, unpack3, PyFunc, Sig};
use super::util::compile_err;
use crate::Mods;

include!("lexer_regex_docs.rs");

const MODULE: &str = "pygments.lexer";

// ------------------------------------------------------------------ shared objects

struct Env {
    lexer_mod: Py<PyAny>,
    token_cls: Py<PyAny>,
    future: Py<PyAny>,
    regexopt: Py<PyAny>,
    error_tok: Py<PyAny>,
    text_tok: Py<PyAny>,
    whitespace_tok: Py<PyAny>,
    inherit_cls: Py<PyAny>,
    inherit: Py<PyAny>,
    this: Py<PyAny>,
    include_cls: Py<PyAny>,
    default_cls: Py<PyAny>,
    combined_cls: Py<PyAny>,
    words_cls: Py<PyAny>,
    ctx_cls: Py<PyAny>,
    pseudo_cls: Py<PyAny>,
    regex_lexer: Py<PyAny>,
}

static ENV: OnceLock<Env> = OnceLock::new();

fn env() -> PyResult<&'static Env> {
    ENV.get()
        .ok_or_else(|| pyo3::exceptions::PyRuntimeError::new_err("pygments.lexer not ready"))
}

fn builtin<'py>(py: Python<'py>, name: &str) -> PyResult<Bound<'py, PyAny>> {
    py.import("builtins")?.getattr(name)
}

fn repr_of(o: &Bound<'_, PyAny>) -> PyResult<String> {
    Ok(o.repr()?.to_string())
}

fn is_type_exact(o: &Bound<'_, PyAny>, cls: &Py<PyAny>) -> bool {
    o.get_type().as_any().is(cls)
}

fn is_instance(o: &Bound<'_, PyAny>, cls: &Py<PyAny>) -> PyResult<bool> {
    o.is_instance(cls.bind(o.py()))
}

fn assertion(msg: String) -> PyErr {
    PyAssertionError::new_err(msg)
}

fn tuple_of<'py, const N: usize>(
    py: Python<'py>,
    items: [Bound<'py, PyAny>; N],
) -> PyResult<Py<PyAny>> {
    Ok(PyTuple::new(py, items)?.into_any().unbind())
}

// ------------------------------------------------------------------ re.Pattern / re.Match

/// The text of the last subject converted, so a lexer that calls `match` once per token
/// doesn't copy its whole input each time.
type LastText = Option<(Py<PyAny>, Arc<[u32]>)>;
static LAST_TEXT: Mutex<LastText> = Mutex::new(None);

fn text_arc(obj: &Bound<'_, PyAny>) -> PyResult<Arc<[u32]>> {
    {
        let guard = LAST_TEXT
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((o, a)) = guard.as_ref() {
            if o.bind(obj.py()).is(obj) {
                return Ok(Arc::clone(a));
            }
        }
    }
    let a: Arc<[u32]> = Arc::from(pystr_to_vec(obj)?);
    *LAST_TEXT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) =
        Some((obj.clone().unbind(), Arc::clone(&a)));
    Ok(a)
}

fn subject_error(subject: &Bound<'_, PyAny>) -> PyErr {
    use pyo3::types::{PyByteArray, PyBytes, PyMemoryView};
    if subject.is_instance_of::<PyBytes>()
        || subject.is_instance_of::<PyByteArray>()
        || subject.is_instance_of::<PyMemoryView>()
    {
        PyTypeError::new_err("cannot use a string pattern on a bytes-like object")
    } else {
        PyTypeError::new_err(format!(
            "expected string or bytes-like object, got '{}'",
            super::lexer_base::type_name(subject)
        ))
    }
}

#[pyclass(name = "Pattern", module = "re", frozen)]
struct PyPattern {
    pat: Arc<Pattern>,
}

#[pyclass(name = "Match", module = "re", frozen)]
struct PyMatch {
    m: Arc<CoreMatch>,
    string: Py<PyAny>,
}

fn to_value(o: &Bound<'_, PyAny>) -> Value {
    if let Ok(b) = o.cast::<PyBool>() {
        return Value::Bool(b.is_true());
    }
    if o.is_instance_of::<PyInt>() {
        let text = o
            .py()
            .import("builtins")
            .and_then(|b| b.getattr("int"))
            .and_then(|i| i.call1((o,)))
            .and_then(|n| n.str())
            .map(|s| s.to_string());
        if let Some(n) = text.ok().and_then(|t| t.parse::<BigInt>().ok()) {
            return Value::Int(n);
        }
    }
    if o.is_instance_of::<PyString>() {
        if let Ok(s) = pystr_to_vec(o) {
            return Value::Str(s);
        }
    }
    if o.is_none() {
        return Value::None;
    }
    if let Ok(f) = o.cast::<PyFloat>() {
        return Value::Float(f.value());
    }
    if o.is_instance_of::<PyList>() {
        return Value::List(Vec::new());
    }
    if o.is_instance_of::<PyDict>() {
        return Value::Dict(Vec::new());
    }
    Value::Other(super::lexer_base::type_name(o))
}

fn emit_warnings(py: Python<'_>) -> PyResult<()> {
    for w in pc_re_port_core::warnings::take() {
        let msg = CString::new(w).map_err(|e| PyValueError::new_err(e.to_string()))?;
        PyErr::warn(
            py,
            &py.get_type::<pyo3::exceptions::PyFutureWarning>(),
            &msg,
            1,
        )?;
    }
    Ok(())
}

fn compile_str(py: Python<'_>, source: &[u32], flags: &Bound<'_, PyAny>) -> PyResult<Arc<Pattern>> {
    let res = compile_cached(source, &to_value(flags));
    emit_warnings(py)?;
    res.map_err(|e| compile_err(py, e))
}

fn is_re_pattern(o: &Bound<'_, PyAny>) -> bool {
    let t = o.get_type();
    t.name().is_ok_and(|n| n == "Pattern")
        && t.getattr("__module__").is_ok_and(|m| m.to_string() == "re")
}

/// `re.compile(regex, flags)`.
pub(super) fn re_compile<'py>(
    py: Python<'py>,
    regex: &Bound<'py, PyAny>,
    flags: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyAny>> {
    if regex.is_instance_of::<PyString>() {
        let pat = compile_str(py, &pystr_to_vec(regex)?, flags)?;
        return Ok(Bound::new(py, PyPattern { pat })?.into_any());
    }
    if is_re_pattern(regex) {
        if truthy(flags)? {
            return Err(PyValueError::new_err(
                "cannot process flags argument with a compiled pattern",
            ));
        }
        return Ok(regex.clone());
    }
    Err(PyTypeError::new_err(
        "first argument must be string or compiled pattern",
    ))
}

fn run_pattern(
    slf: &Bound<'_, PyPattern>,
    string: &Bound<'_, PyAny>,
    pos: isize,
    endpos: isize,
    mode: Mode,
) -> PyResult<Option<PyMatch>> {
    let py = slf.py();
    if !string.is_instance_of::<PyString>() {
        return Err(subject_error(string));
    }
    let arc = text_arc(string)?;
    let len = arc.len();
    let pat = Arc::clone(&slf.get().pat);
    let found = CoreMatch::run(
        &pat,
        &arc,
        pc_re_port_core::matching::clamp(pos, len),
        pc_re_port_core::matching::clamp(endpos, len),
        mode,
    )
    .map_err(|e| compile_err(py, e))?;
    Ok(found.map(|m| PyMatch {
        m: Arc::new(m),
        string: string.clone().unbind(),
    }))
}

#[pymethods]
impl PyPattern {
    #[getter]
    fn pattern<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyString>> {
        pystr_from_slice(py, self.pat.pattern())
    }

    #[getter]
    fn flags(&self) -> i32 {
        self.pat.flags()
    }

    #[getter]
    fn groups(&self) -> usize {
        self.pat.groups()
    }

    #[getter]
    fn groupindex<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let d = PyDict::new(py);
        for (k, v) in self.pat.groupindex() {
            d.set_item(pystr_from_slice(py, k)?, *v)?;
        }
        let proxy = py.get_type::<PyType>().getattr("__dict__")?.get_type();
        proxy.call1((d,))
    }

    fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
        Ok(pystr_from_slice(py, &self.pat.repr())?.to_string())
    }

    #[pyo3(name = "match", signature = (string, pos=0, endpos=isize::MAX))]
    fn match_(
        slf: &Bound<'_, Self>,
        string: &Bound<'_, PyAny>,
        pos: isize,
        endpos: isize,
    ) -> PyResult<Option<PyMatch>> {
        run_pattern(slf, string, pos, endpos, Mode::Match)
    }

    #[pyo3(signature = (string, pos=0, endpos=isize::MAX))]
    fn search(
        slf: &Bound<'_, Self>,
        string: &Bound<'_, PyAny>,
        pos: isize,
        endpos: isize,
    ) -> PyResult<Option<PyMatch>> {
        run_pattern(slf, string, pos, endpos, Mode::Search)
    }

    #[pyo3(signature = (string, pos=0, endpos=isize::MAX))]
    fn fullmatch(
        slf: &Bound<'_, Self>,
        string: &Bound<'_, PyAny>,
        pos: isize,
        endpos: isize,
    ) -> PyResult<Option<PyMatch>> {
        run_pattern(slf, string, pos, endpos, Mode::FullMatch)
    }
}

impl PyMatch {
    fn index(&self, py: Python<'_>, g: &Bound<'_, PyAny>) -> PyResult<usize> {
        self.m
            .group_index(&to_value(g))
            .map_err(|e| compile_err(py, e))
    }

    fn text<'py>(&self, py: Python<'py>, g: usize) -> PyResult<Bound<'py, PyAny>> {
        match self.m.group_text(g) {
            Some(t) => Ok(pystr_from_slice(py, &t)?.into_any()),
            None => Ok(py.None().into_bound(py)),
        }
    }
}

#[pymethods]
impl PyMatch {
    #[pyo3(signature = (*groups))]
    fn group<'py>(
        &self,
        py: Python<'py>,
        groups: &Bound<'py, PyTuple>,
    ) -> PyResult<Bound<'py, PyAny>> {
        match groups.len() {
            0 => self.text(py, 0),
            1 => {
                let g = self.index(py, &groups.get_item(0)?)?;
                self.text(py, g)
            }
            _ => {
                let mut out = Vec::new();
                for g in groups.iter() {
                    let i = self.index(py, &g)?;
                    out.push(self.text(py, i)?);
                }
                Ok(PyTuple::new(py, out)?.into_any())
            }
        }
    }

    fn __getitem__<'py>(
        &self,
        py: Python<'py>,
        g: &Bound<'py, PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let i = self.index(py, g)?;
        self.text(py, i)
    }

    #[pyo3(signature = (default=None))]
    fn groups<'py>(
        &self,
        py: Python<'py>,
        default: Option<Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, PyTuple>> {
        let mut out = Vec::new();
        for g in 1..=self.m.re().groups() {
            match self.m.group_text(g) {
                Some(t) => out.push(pystr_from_slice(py, &t)?.into_any()),
                None => out.push(default.clone().unwrap_or_else(|| py.None().into_bound(py))),
            }
        }
        PyTuple::new(py, out)
    }

    #[pyo3(signature = (default=None))]
    fn groupdict<'py>(
        &self,
        py: Python<'py>,
        default: Option<Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, PyDict>> {
        let d = PyDict::new(py);
        for (name, &g) in self.m.re().groupindex() {
            let v = match self.m.group_text(g) {
                Some(t) => pystr_from_slice(py, &t)?.into_any(),
                None => default.clone().unwrap_or_else(|| py.None().into_bound(py)),
            };
            d.set_item(pystr_from_slice(py, name)?, v)?;
        }
        Ok(d)
    }

    #[pyo3(signature = (group=None))]
    fn start(&self, py: Python<'_>, group: Option<Bound<'_, PyAny>>) -> PyResult<isize> {
        let g = match group {
            Some(g) => self.index(py, &g)?,
            None => 0,
        };
        Ok(self.m.span_of(g).0)
    }

    #[pyo3(signature = (group=None))]
    fn end(&self, py: Python<'_>, group: Option<Bound<'_, PyAny>>) -> PyResult<isize> {
        let g = match group {
            Some(g) => self.index(py, &g)?,
            None => 0,
        };
        Ok(self.m.span_of(g).1)
    }

    #[pyo3(signature = (group=None))]
    fn span(&self, py: Python<'_>, group: Option<Bound<'_, PyAny>>) -> PyResult<(isize, isize)> {
        let g = match group {
            Some(g) => self.index(py, &g)?,
            None => 0,
        };
        Ok(self.m.span_of(g))
    }

    #[getter]
    fn pos(&self) -> usize {
        self.m.bounds().0
    }

    #[getter]
    fn endpos(&self) -> usize {
        self.m.bounds().1
    }

    #[getter]
    fn lastindex(&self) -> Option<usize> {
        self.m.lastindex()
    }

    #[getter]
    fn lastgroup<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyString>>> {
        self.m
            .lastgroup()
            .map(|g| pystr_from_slice(py, g))
            .transpose()
    }

    #[getter]
    fn string(&self, py: Python<'_>) -> Py<PyAny> {
        self.string.clone_ref(py)
    }

    #[getter]
    fn re(&self, py: Python<'_>) -> PyResult<Py<PyPattern>> {
        Py::new(
            py,
            PyPattern {
                pat: Arc::new(self.m.re().clone()),
            },
        )
    }

    #[getter]
    fn regs<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyTuple>> {
        let n = self.m.re().groups();
        PyTuple::new(py, (0..=n).map(|g| self.m.span_of(g)).collect::<Vec<_>>())
    }

    fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
        Ok(pystr_from_slice(py, &self.m.repr())?.to_string())
    }

    fn __copy__(slf: &Bound<'_, Self>) -> Py<Self> {
        slf.clone().unbind()
    }

    fn __deepcopy__(slf: &Bound<'_, Self>, _memo: &Bound<'_, PyAny>) -> Py<Self> {
        slf.clone().unbind()
    }
}

// ------------------------------------------------------------------ rules

enum Elem {
    Pop,
    Push,
    State(Py<PyAny>),
}

enum Ns {
    None,
    Tuple(Vec<Elem>),
    Int(i64),
    Push,
    Bad,
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Ak {
    None,
    Token,
    Callable,
}

struct Rule {
    rex: Py<PyAny>,
    fast: Option<Arc<Pattern>>,
    action: Py<PyAny>,
    akind: Ak,
    ns_obj: Py<PyAny>,
    ns: Ns,
    ns_truthy: bool,
}

enum RuleEntry {
    Ok(Rule),
    BadItem(Py<PyAny>),
    IterErr(PyErr),
}

type Rules = Arc<Vec<RuleEntry>>;

#[allow(
    clippy::type_complexity,
    reason = "one process-wide cache of converted rule lists"
)]
static RULE_CACHE: Mutex<Option<HashMap<usize, (Py<PyAny>, usize, Rules)>>> = Mutex::new(None);

fn classify_ns(py: Python<'_>, new_state: &Bound<'_, PyAny>) -> PyResult<Ns> {
    if new_state.is_none() {
        return Ok(Ns::None);
    }
    if let Ok(t) = new_state.cast::<PyTuple>() {
        let mut elems = Vec::new();
        for state in t.iter() {
            if state.eq("#pop")? {
                elems.push(Elem::Pop);
            } else if state.eq("#push")? {
                elems.push(Elem::Push);
            } else {
                elems.push(Elem::State(state.unbind()));
            }
        }
        return Ok(Ns::Tuple(elems));
    }
    if new_state.is_instance_of::<PyInt>() {
        let n = new_state.extract::<i64>().unwrap_or_else(|_| {
            if new_state.gt(0).unwrap_or(false) {
                i64::MAX
            } else {
                i64::MIN
            }
        });
        return Ok(Ns::Int(n));
    }
    let _ = py;
    if new_state.eq("#push")? {
        return Ok(Ns::Push);
    }
    Ok(Ns::Bad)
}

fn make_rule(
    py: Python<'_>,
    env: &Env,
    rex: Bound<'_, PyAny>,
    action: Bound<'_, PyAny>,
    new_state: Bound<'_, PyAny>,
) -> PyResult<Rule> {
    let fast = rex
        .getattr("__self__")
        .ok()
        .and_then(|s| s.cast_into::<PyPattern>().ok())
        .filter(|_| {
            rex.getattr("__name__")
                .is_ok_and(|n| n.to_string() == "match")
        })
        .map(|p| Arc::clone(&p.get().pat));
    let akind = if action.is_none() {
        Ak::None
    } else if is_type_exact(&action, &env.token_cls) {
        Ak::Token
    } else {
        Ak::Callable
    };
    let ns = classify_ns(py, &new_state)?;
    let ns_truthy = truthy(&new_state)?;
    Ok(Rule {
        rex: rex.unbind(),
        fast,
        action: action.unbind(),
        akind,
        ns_obj: new_state.unbind(),
        ns,
        ns_truthy,
    })
}

fn build_rules(py: Python<'_>, env: &Env, statetokens: &Bound<'_, PyAny>) -> Rules {
    let mut out = Vec::new();
    match statetokens.try_iter() {
        Err(e) => out.push(RuleEntry::IterErr(e)),
        Ok(it) => {
            for item in it {
                match item {
                    Err(e) => {
                        out.push(RuleEntry::IterErr(e));
                        break;
                    }
                    Ok(item) => match unpack3(&item) {
                        Err(_) => {
                            out.push(RuleEntry::BadItem(item.unbind()));
                            break;
                        }
                        Ok([rex, action, ns]) => match make_rule(py, env, rex, action, ns) {
                            Ok(r) => out.push(RuleEntry::Ok(r)),
                            Err(e) => {
                                out.push(RuleEntry::IterErr(e));
                                break;
                            }
                        },
                    },
                }
            }
        }
    }
    Arc::new(out)
}

/// The converted rules of `tokendefs[state]`.
fn rules_for(
    py: Python<'_>,
    env: &Env,
    tokendefs: &Bound<'_, PyAny>,
    state: &Bound<'_, PyAny>,
) -> PyResult<Rules> {
    let statetokens = tokendefs.get_item(state)?;
    let key = statetokens.as_ptr() as usize;
    let len = statetokens.len().unwrap_or(usize::MAX);
    {
        let guard = RULE_CACHE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((_, l, rules)) = guard.as_ref().and_then(|m| m.get(&key)) {
            if *l == len {
                return Ok(Arc::clone(rules));
            }
        }
    }
    let rules = build_rules(py, env, &statetokens);
    if statetokens.is_instance_of::<PyList>() {
        RULE_CACHE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_or_insert_with(HashMap::new)
            .insert(key, (statetokens.unbind(), len, Arc::clone(&rules)));
    }
    Ok(rules)
}

/// The matched part of a rule attempt.
enum MatchVal {
    Fast(Arc<CoreMatch>, Py<PyAny>),
    Gen(Py<PyAny>),
}

impl MatchVal {
    fn group0<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        match self {
            MatchVal::Fast(m, _) => {
                Ok(pystr_from_slice(py, &m.group_text(0).unwrap_or_default())?.into_any())
            }
            MatchVal::Gen(g) => g.bind(py).call_method0("group"),
        }
    }

    fn end<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        match self {
            MatchVal::Fast(m, _) => {
                let e = usize::try_from(m.span_of(0).1).unwrap_or(0);
                Ok(e.into_pyobject(py)?.into_any())
            }
            MatchVal::Gen(g) => g.bind(py).call_method0("end"),
        }
    }

    fn to_py(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        match self {
            MatchVal::Fast(m, s) => Ok(Bound::new(
                py,
                PyMatch {
                    m: Arc::clone(m),
                    string: s.clone_ref(py),
                },
            )?
            .into_any()
            .unbind()),
            MatchVal::Gen(g) => Ok(g.clone_ref(py)),
        }
    }
}

/// `m = rexmatch(text, pos[, end])`; `None` when it doesn't match.
fn try_match(
    py: Python<'_>,
    rule: &Rule,
    text: &Py<PyAny>,
    arc: Option<&Arc<[u32]>>,
    pos: &Bound<'_, PyAny>,
    end: Option<&Bound<'_, PyAny>>,
) -> PyResult<Option<MatchVal>> {
    if let (Some(pat), Some(arc)) = (&rule.fast, arc) {
        let p = pos.extract::<isize>();
        let e = match end {
            None => Ok(isize::MAX),
            Some(e) => e.extract::<isize>(),
        };
        if let (Ok(p), Ok(e)) = (p, e) {
            let len = arc.len();
            let found = CoreMatch::run(
                pat,
                arc,
                pc_re_port_core::matching::clamp(p, len),
                pc_re_port_core::matching::clamp(e, len),
                Mode::Match,
            )
            .map_err(|e| compile_err(py, e))?;
            return Ok(found.map(|m| MatchVal::Fast(Arc::new(m), text.clone_ref(py))));
        }
    }
    let rex = rule.rex.bind(py);
    let r = match end {
        None => rex.call1((text.bind(py), pos))?,
        Some(e) => rex.call1((text.bind(py), pos, e))?,
    };
    if r.is_truthy()? {
        Ok(Some(MatchVal::Gen(r.unbind())))
    } else {
        Ok(None)
    }
}

// ---- state stack transitions

fn wrong_state_def(rule: &Rule, py: Python<'_>) -> PyErr {
    match repr_of(rule.ns_obj.bind(py)) {
        Ok(r) => assertion(format!("wrong state def: {r}")),
        Err(e) => e,
    }
}

fn index_error() -> PyErr {
    PyIndexError::new_err("list index out of range")
}

/// `RegexLexer`'s transition on its own `statestack` list.
fn transition_vec(py: Python<'_>, rule: &Rule, stack: &mut Vec<Py<PyAny>>) -> PyResult<()> {
    match &rule.ns {
        Ns::Tuple(elems) => {
            for e in elems {
                match e {
                    Elem::Pop => {
                        if stack.len() > 1 {
                            stack.pop();
                        }
                    }
                    Elem::Push => {
                        let top = stack.last().ok_or_else(index_error)?.clone_ref(py);
                        stack.push(top);
                    }
                    Elem::State(s) => stack.push(s.clone_ref(py)),
                }
            }
        }
        Ns::Int(n) => {
            let start = int_pop_start(stack.len(), *n);
            stack.truncate(start);
        }
        Ns::Push => {
            let top = stack.last().ok_or_else(index_error)?.clone_ref(py);
            stack.push(top);
        }
        Ns::None | Ns::Bad => return Err(wrong_state_def(rule, py)),
    }
    Ok(())
}

/// `ExtendedRegexLexer`'s transition on `ctx.stack`.
fn transition_ctx(py: Python<'_>, rule: &Rule, ctx: &Bound<'_, PyAny>) -> PyResult<()> {
    match &rule.ns {
        Ns::Tuple(elems) => {
            for e in elems {
                match e {
                    Elem::Pop => {
                        let stack = ctx.getattr("stack")?;
                        if stack.len()? > 1 {
                            stack.call_method0("pop")?;
                        }
                    }
                    Elem::Push => {
                        let stack = ctx.getattr("stack")?;
                        let top = ctx.getattr("stack")?.get_item(-1)?;
                        stack.call_method1("append", (top,))?;
                    }
                    Elem::State(s) => {
                        ctx.getattr("stack")?
                            .call_method1("append", (s.bind(py),))?;
                    }
                }
            }
        }
        Ns::Int(n) => {
            let stack = ctx.getattr("stack")?;
            let start = int_pop_start(stack.len()?, *n);
            stack.del_item(PySlice::new(
                py,
                isize::try_from(start).unwrap_or(isize::MAX),
                isize::MAX,
                1,
            ))?;
        }
        Ns::Push => {
            let stack = ctx.getattr("stack")?;
            let top = ctx.getattr("stack")?.get_item(-1)?;
            stack.call_method1("append", (top,))?;
        }
        Ns::None | Ns::Bad => return Err(wrong_state_def(rule, py)),
    }
    Ok(())
}

/// `text[pos]` for the failure path: `Ok(None)` for IndexError.
fn char_at<'py>(
    text: &Bound<'py, PyAny>,
    pos: &Bound<'py, PyAny>,
) -> PyResult<Option<Bound<'py, PyAny>>> {
    match text.get_item(pos) {
        Ok(c) => Ok(Some(c)),
        Err(e) if e.is_instance_of::<PyIndexError>(text.py()) => Ok(None),
        Err(e) => Err(e),
    }
}

fn next_item<'py>(py: Python<'py>, it: &Py<PyIterator>) -> PyResult<Option<Bound<'py, PyAny>>> {
    it.bind(py).clone().next().transpose()
}

// ------------------------------------------------------------------ RegexLexer.get_tokens_unprocessed

enum RxPhase {
    Init,
    Scan,
    Sub {
        it: Py<PyIterator>,
        m: MatchVal,
        rules: Rules,
        idx: usize,
    },
    Post {
        m: MatchVal,
        rules: Rules,
        idx: usize,
    },
    Done,
}

struct RxGen {
    this: Py<PyAny>,
    text: Py<PyAny>,
    stack_arg: Option<Py<PyAny>>,
    phase: RxPhase,
    tokendefs: Option<Py<PyAny>>,
    statestack: Vec<Py<PyAny>>,
    rules: Option<Rules>,
    arc: Option<Arc<[u32]>>,
    pos: usize,
    bump: bool,
}

impl RxGen {
    fn tokendefs<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.tokendefs
            .as_ref()
            .map(|t| t.bind(py).clone())
            .ok_or_else(index_error)
    }

    fn set_state_tokens(&mut self, py: Python<'_>, env: &Env) -> PyResult<()> {
        let top = self
            .statestack
            .last()
            .ok_or_else(index_error)?
            .clone_ref(py);
        let td = self.tokendefs(py)?;
        self.rules = Some(rules_for(py, env, &td, top.bind(py))?);
        Ok(())
    }

    fn step(&mut self, py: Python<'_>) -> PyResult<Option<Py<PyAny>>> {
        let env = env()?;
        loop {
            match std::mem::replace(&mut self.phase, RxPhase::Done) {
                RxPhase::Done => return Ok(None),
                RxPhase::Init => {
                    let td = self.this.bind(py).getattr("_tokens")?;
                    self.tokendefs = Some(td.unbind());
                    let stack = match &self.stack_arg {
                        Some(s) => s.bind(py).clone(),
                        None => PyTuple::new(py, ["root"])?.into_any(),
                    };
                    let list = builtin(py, "list")?.call1((stack,))?;
                    self.statestack = list
                        .try_iter()?
                        .map(|x| x.map(Bound::unbind))
                        .collect::<PyResult<_>>()?;
                    self.set_state_tokens(py, env)?;
                    let text = self.text.bind(py);
                    self.arc = if text.is_instance_of::<PyString>() {
                        Some(text_arc(text)?)
                    } else {
                        None
                    };
                    self.phase = RxPhase::Scan;
                }
                RxPhase::Scan => {
                    if self.bump {
                        self.bump = false;
                        self.pos += 1;
                    }
                    let rules = self.rules.clone().ok_or_else(index_error)?;
                    let pos_obj = self.pos.into_pyobject(py)?.into_any();
                    let mut matched = None;
                    for (idx, entry) in rules.iter().enumerate() {
                        let rule = match entry {
                            RuleEntry::Ok(r) => r,
                            RuleEntry::BadItem(item) => {
                                unpack3(item.bind(py))?;
                                return Err(index_error());
                            }
                            RuleEntry::IterErr(e) => return Err(e.clone_ref(py)),
                        };
                        if let Some(m) =
                            try_match(py, rule, &self.text, self.arc.as_ref(), &pos_obj, None)?
                        {
                            matched = Some((idx, m));
                            break;
                        }
                    }
                    let Some((idx, m)) = matched else {
                        // all rules failed
                        let text = self.text.bind(py);
                        let Some(c) = char_at(text, &pos_obj)? else {
                            return Ok(None);
                        };
                        if c.eq("\n")? {
                            self.statestack = vec![PyString::new(py, "root").into_any().unbind()];
                            let td = self.tokendefs(py)?;
                            self.rules =
                                Some(rules_for(py, env, &td, PyString::new(py, "root").as_any())?);
                            self.phase = RxPhase::Scan;
                            self.bump = true;
                            return Ok(Some(tuple_of(
                                py,
                                [
                                    pos_obj,
                                    env.whitespace_tok.bind(py).clone(),
                                    PyString::new(py, "\n").into_any(),
                                ],
                            )?));
                        }
                        self.phase = RxPhase::Scan;
                        self.bump = true;
                        return Ok(Some(tuple_of(
                            py,
                            [pos_obj, env.error_tok.bind(py).clone(), c],
                        )?));
                    };
                    let RuleEntry::Ok(rule) = &rules[idx] else {
                        return Err(index_error());
                    };
                    match rule.akind {
                        Ak::None => {
                            self.phase = RxPhase::Post {
                                m,
                                rules: Arc::clone(&rules),
                                idx,
                            }
                        }
                        Ak::Token => {
                            let item = tuple_of(
                                py,
                                [pos_obj, rule.action.bind(py).clone(), m.group0(py)?],
                            )?;
                            self.phase = RxPhase::Post {
                                m,
                                rules: Arc::clone(&rules),
                                idx,
                            };
                            return Ok(Some(item));
                        }
                        Ak::Callable => {
                            let mobj = m.to_py(py)?;
                            let r = rule
                                .action
                                .bind(py)
                                .call1((self.this.bind(py), mobj.bind(py)))?;
                            let it = r.try_iter()?.unbind();
                            self.phase = RxPhase::Sub {
                                it,
                                m,
                                rules: Arc::clone(&rules),
                                idx,
                            };
                        }
                    }
                }
                RxPhase::Sub { it, m, rules, idx } => match next_item(py, &it)? {
                    Some(item) => {
                        self.phase = RxPhase::Sub { it, m, rules, idx };
                        return Ok(Some(item.unbind()));
                    }
                    None => self.phase = RxPhase::Post { m, rules, idx },
                },
                RxPhase::Post { m, rules, idx } => {
                    let end = m.end(py)?;
                    self.pos = end.extract::<usize>()?;
                    let RuleEntry::Ok(rule) = &rules[idx] else {
                        return Err(index_error());
                    };
                    if !matches!(rule.ns, Ns::None) {
                        transition_vec(py, rule, &mut self.statestack)?;
                        self.set_state_tokens(py, env)?;
                    }
                    self.phase = RxPhase::Scan;
                }
            }
        }
    }
}

fn regex_get_tokens_unprocessed(
    args: &Bound<'_, PyTuple>,
    kw: Option<&Bound<'_, PyDict>>,
) -> PyResult<Py<PyAny>> {
    const SIG: Sig = Sig {
        qual: "RegexLexer.get_tokens_unprocessed",
        params: &["self", "text", "stack"],
        required: 2,
        var_kw: false,
    };
    let py = args.py();
    let (slots, _) = SIG.bind(args, kw)?;
    let mut g = RxGen {
        this: arg(&slots, 0)?.clone().unbind(),
        text: arg(&slots, 1)?.clone().unbind(),
        stack_arg: slots
            .get(2)
            .and_then(Option::as_ref)
            .map(|s| s.clone().unbind()),
        phase: RxPhase::Init,
        tokendefs: None,
        statestack: Vec::new(),
        rules: None,
        arc: None,
        pos: 0,
        bump: false,
    };
    make_gen(py, move |py| g.step(py))
}

// ------------------------------------------------------------------ ExtendedRegexLexer.get_tokens_unprocessed

enum ExPhase {
    Init,
    Scan,
    Sub {
        it: Py<PyIterator>,
        m: MatchVal,
        rules: Rules,
        idx: usize,
    },
    Post {
        m: MatchVal,
        rules: Rules,
        idx: usize,
        token: bool,
    },
    Bump,
    Done,
}

struct ExGen {
    this: Py<PyAny>,
    text: Py<PyAny>,
    context: Py<PyAny>,
    phase: ExPhase,
    tokendefs: Option<Py<PyAny>>,
    ctx: Option<Py<PyAny>>,
    rules: Option<Rules>,
    arc: Option<Arc<[u32]>>,
}

impl ExGen {
    fn refresh(&mut self, py: Python<'_>, env: &Env) -> PyResult<()> {
        let ctx = self.ctx.as_ref().ok_or_else(index_error)?.bind(py).clone();
        let top = ctx.getattr("stack")?.get_item(-1)?;
        let td = self
            .tokendefs
            .as_ref()
            .ok_or_else(index_error)?
            .bind(py)
            .clone();
        self.rules = Some(rules_for(py, env, &td, &top)?);
        Ok(())
    }

    fn step(&mut self, py: Python<'_>) -> PyResult<Option<Py<PyAny>>> {
        let env = env()?;
        loop {
            match std::mem::replace(&mut self.phase, ExPhase::Done) {
                ExPhase::Done => return Ok(None),
                ExPhase::Init => {
                    let td = self.this.bind(py).getattr("_tokens")?;
                    self.tokendefs = Some(td.clone().unbind());
                    if !truthy(self.context.bind(py))? {
                        let ctx = env.ctx_cls.bind(py).call1((self.text.bind(py), 0))?;
                        self.ctx = Some(ctx.unbind());
                        self.rules =
                            Some(rules_for(py, env, &td, PyString::new(py, "root").as_any())?);
                    } else {
                        let ctx = self.context.bind(py).clone();
                        self.ctx = Some(ctx.clone().unbind());
                        self.refresh(py, env)?;
                        self.text = ctx.getattr("text")?.unbind();
                    }
                    let text = self.text.bind(py);
                    self.arc = if text.is_instance_of::<PyString>() {
                        Some(text_arc(text)?)
                    } else {
                        None
                    };
                    self.phase = ExPhase::Scan;
                }
                ExPhase::Bump => {
                    let ctx = self.ctx.as_ref().ok_or_else(index_error)?.bind(py).clone();
                    let p = ctx.getattr("pos")?.add(1)?;
                    ctx.setattr("pos", p)?;
                    self.phase = ExPhase::Scan;
                }
                ExPhase::Scan => {
                    let ctx = self.ctx.as_ref().ok_or_else(index_error)?.bind(py).clone();
                    let rules = self.rules.clone().ok_or_else(index_error)?;
                    let pos_obj = ctx.getattr("pos")?;
                    let end_obj = ctx.getattr("end")?;
                    let mut matched = None;
                    for (idx, entry) in rules.iter().enumerate() {
                        let rule = match entry {
                            RuleEntry::Ok(r) => r,
                            RuleEntry::BadItem(item) => {
                                unpack3(item.bind(py))?;
                                return Err(index_error());
                            }
                            RuleEntry::IterErr(e) => return Err(e.clone_ref(py)),
                        };
                        if let Some(m) = try_match(
                            py,
                            rule,
                            &self.text,
                            self.arc.as_ref(),
                            &pos_obj,
                            Some(&end_obj),
                        )? {
                            matched = Some((idx, m));
                            break;
                        }
                    }
                    let Some((idx, m)) = matched else {
                        if pos_obj.ge(&end_obj)? {
                            return Ok(None);
                        }
                        let text = self.text.bind(py);
                        let Some(c) = char_at(text, &pos_obj)? else {
                            return Ok(None);
                        };
                        if c.eq("\n")? {
                            ctx.setattr("stack", PyList::new(py, ["root"])?)?;
                            let td = self
                                .tokendefs
                                .as_ref()
                                .ok_or_else(index_error)?
                                .bind(py)
                                .clone();
                            self.rules =
                                Some(rules_for(py, env, &td, PyString::new(py, "root").as_any())?);
                            self.phase = ExPhase::Bump;
                            return Ok(Some(tuple_of(
                                py,
                                [
                                    pos_obj,
                                    env.text_tok.bind(py).clone(),
                                    PyString::new(py, "\n").into_any(),
                                ],
                            )?));
                        }
                        let Some(c2) = char_at(text, &pos_obj)? else {
                            return Ok(None);
                        };
                        self.phase = ExPhase::Bump;
                        return Ok(Some(tuple_of(
                            py,
                            [pos_obj, env.error_tok.bind(py).clone(), c2],
                        )?));
                    };
                    let RuleEntry::Ok(rule) = &rules[idx] else {
                        return Err(index_error());
                    };
                    match rule.akind {
                        Ak::None => {
                            self.phase = ExPhase::Post {
                                m,
                                rules: Arc::clone(&rules),
                                idx,
                                token: false,
                            }
                        }
                        Ak::Token => {
                            let item = tuple_of(
                                py,
                                [pos_obj, rule.action.bind(py).clone(), m.group0(py)?],
                            )?;
                            self.phase = ExPhase::Post {
                                m,
                                rules: Arc::clone(&rules),
                                idx,
                                token: true,
                            };
                            return Ok(Some(item));
                        }
                        Ak::Callable => {
                            let mobj = m.to_py(py)?;
                            let r = rule.action.bind(py).call1((
                                self.this.bind(py),
                                mobj.bind(py),
                                &ctx,
                            ))?;
                            let it = r.try_iter()?.unbind();
                            self.phase = ExPhase::Sub {
                                it,
                                m,
                                rules: Arc::clone(&rules),
                                idx,
                            };
                        }
                    }
                }
                ExPhase::Sub { it, m, rules, idx } => match next_item(py, &it)? {
                    Some(item) => {
                        self.phase = ExPhase::Sub { it, m, rules, idx };
                        return Ok(Some(item.unbind()));
                    }
                    None => {
                        let RuleEntry::Ok(rule) = &rules[idx] else {
                            return Err(index_error());
                        };
                        if !rule.ns_truthy {
                            self.refresh(py, env)?;
                        }
                        self.finish(py, env, &m, &rules, idx, false)?;
                    }
                },
                ExPhase::Post {
                    m,
                    rules,
                    idx,
                    token,
                } => {
                    self.finish(py, env, &m, &rules, idx, token)?;
                }
            }
        }
    }

    fn finish(
        &mut self,
        py: Python<'_>,
        env: &Env,
        m: &MatchVal,
        rules: &Rules,
        idx: usize,
        token: bool,
    ) -> PyResult<()> {
        let ctx = self.ctx.as_ref().ok_or_else(index_error)?.bind(py).clone();
        if token {
            ctx.setattr("pos", m.end(py)?)?;
        }
        let RuleEntry::Ok(rule) = &rules[idx] else {
            return Err(index_error());
        };
        if !matches!(rule.ns, Ns::None) {
            transition_ctx(py, rule, &ctx)?;
            self.refresh(py, env)?;
        }
        self.phase = ExPhase::Scan;
        Ok(())
    }
}

fn extended_get_tokens_unprocessed(
    args: &Bound<'_, PyTuple>,
    kw: Option<&Bound<'_, PyDict>>,
) -> PyResult<Py<PyAny>> {
    const SIG: Sig = Sig {
        qual: "ExtendedRegexLexer.get_tokens_unprocessed",
        params: &["self", "text", "context"],
        required: 1,
        var_kw: false,
    };
    let py = args.py();
    let (slots, _) = SIG.bind(args, kw)?;
    let none = || py.None();
    let mut g = ExGen {
        this: arg(&slots, 0)?.clone().unbind(),
        text: slots
            .get(1)
            .and_then(Option::as_ref)
            .map_or_else(none, |s| s.clone().unbind()),
        context: slots
            .get(2)
            .and_then(Option::as_ref)
            .map_or_else(none, |s| s.clone().unbind()),
        phase: ExPhase::Init,
        tokendefs: None,
        ctx: None,
        rules: None,
        arc: None,
    };
    make_gen(py, move |py| g.step(py))
}

// ------------------------------------------------------------------ bygroups / using

fn pseudo_match<'py>(
    py: Python<'py>,
    env: &Env,
    start: Bound<'py, PyAny>,
    text: Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyAny>> {
    env.pseudo_cls.bind(py).call1((start, text))
}

struct ByGen {
    args: Py<PyTuple>,
    lexer: Py<PyAny>,
    match_: Py<PyAny>,
    ctx: Py<PyAny>,
    i: usize,
    sub: Option<Py<PyIterator>>,
    done: bool,
}

impl ByGen {
    fn step(&mut self, py: Python<'_>) -> PyResult<Option<Py<PyAny>>> {
        let env = env()?;
        let args = self.args.bind(py).clone();
        let m = self.match_.bind(py).clone();
        loop {
            if let Some(it) = &self.sub {
                match next_item(py, it)? {
                    Some(item) => {
                        if item.is_truthy()? {
                            return Ok(Some(item.unbind()));
                        }
                        continue;
                    }
                    None => {
                        self.sub = None;
                        self.i += 1;
                        continue;
                    }
                }
            }
            if self.i >= args.len() {
                if self.done {
                    return Ok(None);
                }
                self.done = true;
                let ctx = self.ctx.bind(py);
                if truthy(ctx)? {
                    ctx.setattr("pos", m.call_method0("end")?)?;
                }
                return Ok(None);
            }
            let action = args.get_item(self.i)?;
            let n = self.i + 1;
            if action.is_none() {
                self.i += 1;
            } else if is_type_exact(&action, &env.token_cls) {
                let data = m.call_method1("group", (n,))?;
                self.i += 1;
                if truthy(&data)? {
                    let start = m.call_method1("start", (n,))?;
                    return Ok(Some(tuple_of(py, [start, action, data])?));
                }
            } else {
                let data = m.call_method1("group", (n,))?;
                if data.is_none() {
                    self.i += 1;
                    continue;
                }
                let ctx = self.ctx.bind(py);
                if truthy(ctx)? {
                    ctx.setattr("pos", m.call_method1("start", (n,))?)?;
                }
                let pm = pseudo_match(py, env, m.call_method1("start", (n,))?, data)?;
                let r = action.call1((self.lexer.bind(py), pm, ctx))?;
                self.sub = Some(r.try_iter()?.unbind());
            }
        }
    }
}

fn bygroups(args: &Bound<'_, PyTuple>, kw: Option<&Bound<'_, PyDict>>) -> PyResult<Py<PyAny>> {
    let py = args.py();
    if let Some(k) = kw {
        if let Some((key, _)) = k.iter().next() {
            return Err(PyTypeError::new_err(format!(
                "bygroups() got an unexpected keyword argument '{}'",
                key.str()?
            )));
        }
    }
    let actions: Py<PyTuple> = args.clone().unbind();
    let cb = fnm(
        py,
        "bygroups.<locals>.callback",
        move |a: &Bound<'_, PyTuple>, k: Option<&Bound<'_, PyDict>>| -> PyResult<Py<PyAny>> {
            const SIG: Sig = Sig {
                qual: "bygroups.<locals>.callback",
                params: &["lexer", "match", "ctx"],
                required: 2,
                var_kw: false,
            };
            let py = a.py();
            let (slots, _) = SIG.bind(a, k)?;
            let mut g = ByGen {
                args: actions.clone_ref(py),
                lexer: arg(&slots, 0)?.clone().unbind(),
                match_: arg(&slots, 1)?.clone().unbind(),
                ctx: slots
                    .get(2)
                    .and_then(Option::as_ref)
                    .map_or_else(|| py.None(), |c| c.clone().unbind()),
                i: 0,
                sub: None,
                done: false,
            };
            make_gen(py, move |py| g.step(py))
        },
    )?;
    Ok(cb.into_any())
}

struct UsingGen {
    other: Py<PyAny>,
    kwargs: Py<PyDict>,
    gt_kwargs: Py<PyDict>,
    lexer: Py<PyAny>,
    match_: Py<PyAny>,
    ctx: Py<PyAny>,
    it: Option<Py<PyIterator>>,
    s: Option<Py<PyAny>>,
    finished: bool,
}

impl UsingGen {
    fn step(&mut self, py: Python<'_>) -> PyResult<Option<Py<PyAny>>> {
        let env = env()?;
        let m = self.match_.bind(py).clone();
        if self.it.is_none() {
            if self.finished {
                return Ok(None);
            }
            let lexer = self.lexer.bind(py).clone();
            let kwargs = self.kwargs.bind(py);
            let lx = if self.other.bind(py).is(env.this.bind(py)) {
                if !kwargs.is_empty() {
                    let d = builtin(py, "dict")?.call1((lexer.getattr("options")?,))?;
                    d.call_method1("update", (kwargs,))?;
                    lexer
                        .getattr("__class__")?
                        .call((), Some(d.cast::<PyDict>()?))?
                } else {
                    lexer
                }
            } else {
                let d = builtin(py, "dict")?.call1((lexer.getattr("options")?,))?;
                d.call_method1("update", (kwargs,))?;
                self.other.bind(py).call((), Some(d.cast::<PyDict>()?))?
            };
            let s = m.call_method0("start")?;
            let text = m.call_method0("group")?;
            let raw = lx.call_method(
                "get_tokens_unprocessed",
                (text,),
                Some(self.gt_kwargs.bind(py)),
            )?;
            self.it = Some(raw.try_iter()?.unbind());
            self.s = Some(s.unbind());
        }
        let Some(it) = &self.it else {
            return Ok(None);
        };
        match next_item(py, it)? {
            Some(item) => {
                let [i, t, v] = unpack3(&item)?;
                let s = self.s.as_ref().ok_or_else(index_error)?.bind(py);
                Ok(Some(tuple_of(py, [i.add(s)?, t, v])?))
            }
            None => {
                self.it = None;
                self.finished = true;
                let ctx = self.ctx.bind(py);
                if truthy(ctx)? {
                    ctx.setattr("pos", m.call_method0("end")?)?;
                }
                Ok(None)
            }
        }
    }
}

fn using(args: &Bound<'_, PyTuple>, kw: Option<&Bound<'_, PyDict>>) -> PyResult<Py<PyAny>> {
    const SIG: Sig = Sig {
        qual: "using",
        params: &["_other"],
        required: 1,
        var_kw: true,
    };
    let py = args.py();
    let (slots, extra) = SIG.bind(args, kw)?;
    let other = arg(&slots, 0)?.clone().unbind();
    let kwargs = extra.unwrap_or_else(|| PyDict::new(py));
    let gt_kwargs = PyDict::new(py);
    if kwargs.contains("state")? {
        let s = kwargs.call_method1("pop", ("state",))?;
        if s.is_instance_of::<PyList>() || s.is_instance_of::<PyTuple>() {
            gt_kwargs.set_item("stack", s)?;
        } else {
            gt_kwargs.set_item(
                "stack",
                PyTuple::new(py, [PyString::new(py, "root").into_any(), s])?,
            )?;
        }
    }
    let kwargs = kwargs.unbind();
    let gt_kwargs = gt_kwargs.unbind();
    let cb = fnm(
        py,
        "using.<locals>.callback",
        move |a: &Bound<'_, PyTuple>, k: Option<&Bound<'_, PyDict>>| -> PyResult<Py<PyAny>> {
            const SIG2: Sig = Sig {
                qual: "using.<locals>.callback",
                params: &["lexer", "match", "ctx"],
                required: 2,
                var_kw: false,
            };
            let py = a.py();
            let (slots, _) = SIG2.bind(a, k)?;
            let mut g = UsingGen {
                other: other.clone_ref(py),
                kwargs: kwargs.clone_ref(py),
                gt_kwargs: gt_kwargs.clone_ref(py),
                lexer: arg(&slots, 0)?.clone().unbind(),
                match_: arg(&slots, 1)?.clone().unbind(),
                ctx: slots
                    .get(2)
                    .and_then(Option::as_ref)
                    .map_or_else(|| py.None(), |c| c.clone().unbind()),
                it: None,
                s: None,
                finished: false,
            };
            make_gen(py, move |py| g.step(py))
        },
    )?;
    Ok(cb.into_any())
}

// ------------------------------------------------------------------ do_insertions

enum Pend {
    None,
    Add(Py<PyAny>),
    AddRest(Py<PyAny>, Py<PyAny>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum IPhase {
    Start,
    Pass,
    NextTok,
    While,
    InsLoopStart,
    InsLoop,
    AfterWhile,
    Leftover,
    LeftoverIter,
    Done,
}

struct InsGen {
    insertions: Py<PyAny>,
    tokens: Py<PyAny>,
    phase: IPhase,
    ins_it: Option<Py<PyIterator>>,
    tok_it: Option<Py<PyIterator>>,
    sub_it: Option<Py<PyIterator>>,
    index: Option<Py<PyAny>>,
    itokens: Option<Py<PyAny>>,
    realpos: Option<Py<PyAny>>,
    insleft: bool,
    cur: Option<[Py<PyAny>; 3]>,
    oldi: Option<Py<PyAny>>,
    pend: Pend,
}

fn unpack2<'py>(item: &Bound<'py, PyAny>) -> PyResult<[Bound<'py, PyAny>; 2]> {
    let it = item.try_iter().map_err(|_| {
        PyTypeError::new_err(format!(
            "cannot unpack non-iterable {} object",
            super::lexer_base::type_name(item)
        ))
    })?;
    let mut got = Vec::new();
    for x in it {
        got.push(x?);
        if got.len() > 2 {
            return Err(PyValueError::new_err(
                "too many values to unpack (expected 2)",
            ));
        }
    }
    let n = got.len();
    let mut i = got.into_iter();
    match (i.next(), i.next()) {
        (Some(a), Some(b)) => Ok([a, b]),
        _ => Err(PyValueError::new_err(format!(
            "not enough values to unpack (expected 2, got {n})"
        ))),
    }
}

impl InsGen {
    fn next_insertion(&mut self, py: Python<'_>) -> PyResult<bool> {
        let it = self.ins_it.as_ref().ok_or_else(index_error)?;
        match next_item(py, it)? {
            Some(item) => {
                let [index, itokens] = unpack2(&item)?;
                self.index = Some(index.unbind());
                self.itokens = Some(itokens.unbind());
                Ok(true)
            }
            None => Ok(false),
        }
    }

    fn apply_pending(&mut self, py: Python<'_>) -> PyResult<()> {
        match std::mem::replace(&mut self.pend, Pend::None) {
            Pend::None => {}
            Pend::Add(v) => {
                let n = v.bind(py).len()?;
                let rp = self
                    .realpos
                    .as_ref()
                    .ok_or_else(index_error)?
                    .bind(py)
                    .clone();
                self.realpos = Some(rp.add(n)?.unbind());
            }
            Pend::AddRest(v, oldi) => {
                let n = v.bind(py).len()?;
                let rest = n.into_pyobject(py)?.into_any().sub(oldi.bind(py))?;
                let rp = self
                    .realpos
                    .as_ref()
                    .ok_or_else(index_error)?
                    .bind(py)
                    .clone();
                self.realpos = Some(rp.add(rest)?.unbind());
            }
        }
        Ok(())
    }

    fn realpos<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        Ok(self
            .realpos
            .as_ref()
            .ok_or_else(index_error)?
            .bind(py)
            .clone())
    }

    fn step(&mut self, py: Python<'_>) -> PyResult<Option<Py<PyAny>>> {
        self.apply_pending(py)?;
        loop {
            match self.phase {
                IPhase::Done => return Ok(None),
                IPhase::Start => {
                    self.ins_it = Some(self.insertions.bind(py).try_iter()?.unbind());
                    if self.next_insertion(py)? {
                        self.tok_it = Some(self.tokens.bind(py).try_iter()?.unbind());
                        self.phase = IPhase::NextTok;
                    } else {
                        self.tok_it = Some(self.tokens.bind(py).try_iter()?.unbind());
                        self.phase = IPhase::Pass;
                    }
                }
                IPhase::Pass => {
                    let it = self.tok_it.as_ref().ok_or_else(index_error)?;
                    match next_item(py, it)? {
                        Some(item) => return Ok(Some(item.unbind())),
                        None => self.phase = IPhase::Done,
                    }
                }
                IPhase::NextTok => {
                    let it = self.tok_it.as_ref().ok_or_else(index_error)?;
                    match next_item(py, it)? {
                        None => {
                            self.phase = IPhase::Leftover;
                        }
                        Some(item) => {
                            let [i, t, v] = unpack3(&item)?;
                            if self.realpos.is_none() {
                                self.realpos = Some(i.clone().unbind());
                            }
                            self.cur = Some([i.unbind(), t.unbind(), v.unbind()]);
                            self.oldi = Some(0i64.into_pyobject(py)?.into_any().unbind());
                            self.phase = IPhase::While;
                        }
                    }
                }
                IPhase::While => {
                    let [i, _, v] = self.cur.as_ref().ok_or_else(index_error)?;
                    let (i, v) = (i.bind(py), v.bind(py));
                    let mut go = self.insleft;
                    if go {
                        let index = self.index.as_ref().ok_or_else(index_error)?.bind(py);
                        go = i.add(v.len()?)?.ge(index)?;
                    }
                    if !go {
                        self.phase = IPhase::AfterWhile;
                        continue;
                    }
                    let index = self.index.as_ref().ok_or_else(index_error)?.bind(py);
                    let oldi = self.oldi.as_ref().ok_or_else(index_error)?.bind(py);
                    let slice = builtin(py, "slice")?.call1((oldi, index.sub(i)?))?;
                    let tmpval = v.get_item(slice)?;
                    self.phase = IPhase::InsLoopStart;
                    if tmpval.is_truthy()? {
                        let [_, t, _] = self.cur.as_ref().ok_or_else(index_error)?;
                        let item =
                            tuple_of(py, [self.realpos(py)?, t.bind(py).clone(), tmpval.clone()])?;
                        self.pend = Pend::Add(tmpval.unbind());
                        return Ok(Some(item));
                    }
                }
                IPhase::InsLoopStart => {
                    let itokens = self.itokens.as_ref().ok_or_else(index_error)?.bind(py);
                    self.sub_it = Some(itokens.try_iter()?.unbind());
                    self.phase = IPhase::InsLoop;
                }
                IPhase::InsLoop => {
                    let it = self.sub_it.as_ref().ok_or_else(index_error)?;
                    match next_item(py, it)? {
                        Some(item) => {
                            let [_, tok, val] = unpack3(&item)?;
                            let out = tuple_of(py, [self.realpos(py)?, tok, val.clone()])?;
                            self.pend = Pend::Add(val.unbind());
                            return Ok(Some(out));
                        }
                        None => {
                            let [i, _, _] = self.cur.as_ref().ok_or_else(index_error)?;
                            let index = self.index.as_ref().ok_or_else(index_error)?.bind(py);
                            let oldi = index.sub(i.bind(py))?;
                            self.oldi = Some(oldi.unbind());
                            if self.next_insertion(py)? {
                                self.phase = IPhase::While;
                            } else {
                                self.insleft = false;
                                self.phase = IPhase::AfterWhile;
                            }
                        }
                    }
                }
                IPhase::AfterWhile => {
                    let [_, t, v] = self.cur.as_ref().ok_or_else(index_error)?;
                    let (t, v) = (t.bind(py), v.bind(py));
                    let oldi = self.oldi.as_ref().ok_or_else(index_error)?.bind(py);
                    self.phase = IPhase::NextTok;
                    if oldi.lt(v.len()?)? {
                        let slice = builtin(py, "slice")?.call1((oldi, py.None()))?;
                        let out = tuple_of(py, [self.realpos(py)?, t.clone(), v.get_item(slice)?])?;
                        self.pend = Pend::AddRest(v.clone().unbind(), oldi.clone().unbind());
                        return Ok(Some(out));
                    }
                }
                IPhase::Leftover => {
                    if !self.insleft {
                        self.phase = IPhase::Done;
                        continue;
                    }
                    let rp = match &self.realpos {
                        Some(r) if r.bind(py).is_truthy()? => r.clone_ref(py),
                        _ => 0i64.into_pyobject(py)?.into_any().unbind(),
                    };
                    self.realpos = Some(rp);
                    let itokens = self.itokens.as_ref().ok_or_else(index_error)?.bind(py);
                    self.sub_it = Some(itokens.try_iter()?.unbind());
                    self.phase = IPhase::LeftoverIter;
                }
                IPhase::LeftoverIter => {
                    let it = self.sub_it.as_ref().ok_or_else(index_error)?;
                    match next_item(py, it)? {
                        Some(item) => {
                            let [_, t, v] = unpack3(&item)?;
                            let out = tuple_of(py, [self.realpos(py)?, t, v.clone()])?;
                            self.pend = Pend::Add(v.unbind());
                            return Ok(Some(out));
                        }
                        None => {
                            if self.next_insertion(py)? {
                                self.phase = IPhase::Leftover;
                            } else {
                                self.insleft = false;
                                self.phase = IPhase::Done;
                            }
                        }
                    }
                }
            }
        }
    }
}

fn do_insertions(args: &Bound<'_, PyTuple>, kw: Option<&Bound<'_, PyDict>>) -> PyResult<Py<PyAny>> {
    const SIG: Sig = Sig {
        qual: "do_insertions",
        params: &["insertions", "tokens"],
        required: 2,
        var_kw: false,
    };
    let py = args.py();
    let (slots, _) = SIG.bind(args, kw)?;
    let mut g = InsGen {
        insertions: arg(&slots, 0)?.clone().unbind(),
        tokens: arg(&slots, 1)?.clone().unbind(),
        phase: IPhase::Start,
        ins_it: None,
        tok_it: None,
        sub_it: None,
        index: None,
        itokens: None,
        realpos: None,
        insleft: true,
        cur: None,
        oldi: None,
        pend: Pend::None,
    };
    make_gen(py, move |py| g.step(py))
}

// ------------------------------------------------------------------ RegexLexerMeta

/// `getattr` whose missing-attribute message names the class without the
/// `builtins.` prefix PyO3 puts into `tp_name` of our own classes.
fn bare_attr<'py>(obj: &Bound<'py, PyAny>, name: &str) -> PyResult<Bound<'py, PyAny>> {
    obj.getattr(name).map_err(|e| {
        let py = obj.py();
        let tn = obj
            .get_type()
            .name()
            .map(|n| n.to_string())
            .unwrap_or_default();
        let prefix = format!("'builtins.{tn}' object has no attribute");
        if e.is_instance_of::<pyo3::exceptions::PyAttributeError>(py)
            && e.value(py).to_string().starts_with(&prefix)
        {
            pyo3::exceptions::PyAttributeError::new_err(format!(
                "'{tn}' object has no attribute '{name}'"
            ))
        } else {
            e
        }
    })
}

fn process_regex(args: &Bound<'_, PyTuple>, kw: Option<&Bound<'_, PyDict>>) -> PyResult<Py<PyAny>> {
    const SIG: Sig = Sig {
        qual: "RegexLexerMeta._process_regex",
        params: &["cls", "regex", "rflags", "state"],
        required: 4,
        var_kw: false,
    };
    let py = args.py();
    let (slots, _) = SIG.bind(args, kw)?;
    let env = env()?;
    let mut regex = arg(&slots, 1)?.clone();
    if is_instance(&regex, &env.future)? {
        regex = regex.call_method0("get")?;
    }
    let compiled = re_compile(py, &regex, arg(&slots, 2)?)?;
    Ok(compiled.getattr("match")?.unbind())
}

fn process_token(args: &Bound<'_, PyTuple>, kw: Option<&Bound<'_, PyDict>>) -> PyResult<Py<PyAny>> {
    const SIG: Sig = Sig {
        qual: "RegexLexerMeta._process_token",
        params: &["cls", "token"],
        required: 2,
        var_kw: false,
    };
    let (slots, _) = SIG.bind(args, kw)?;
    let env = env()?;
    let token = arg(&slots, 1)?;
    if !(is_type_exact(token, &env.token_cls) || token.is_callable()) {
        return Err(assertion(format!(
            "token type must be simple type or callable, not {}",
            repr_of(token)?
        )));
    }
    Ok(token.clone().unbind())
}

fn process_new_state(
    args: &Bound<'_, PyTuple>,
    kw: Option<&Bound<'_, PyDict>>,
) -> PyResult<Py<PyAny>> {
    const SIG: Sig = Sig {
        qual: "RegexLexerMeta._process_new_state",
        params: &["cls", "new_state", "unprocessed", "processed"],
        required: 4,
        var_kw: false,
    };
    let py = args.py();
    let (slots, _) = SIG.bind(args, kw)?;
    let env = env()?;
    let cls = arg(&slots, 0)?;
    let new_state = arg(&slots, 1)?;
    let unprocessed = arg(&slots, 2)?;
    let processed = arg(&slots, 3)?;
    if new_state.is_instance_of::<PyString>() {
        let text = pystr_to_vec(new_state)?;
        if name_kind(&text) == NameKind::Pop {
            return Ok((-1i64).into_pyobject(py)?.into_any().unbind());
        } else if unprocessed.contains(new_state)? {
            return Ok(PyTuple::new(py, [new_state.clone()])?.into_any().unbind());
        } else if new_state.eq("#push")? {
            return Ok(new_state.clone().unbind());
        } else if has_pop_prefix(&text) {
            // `new_state[:5] == '#pop:'`
            let rest = new_state.get_item(PySlice::new(py, 5, isize::MAX, 1))?;
            let n = builtin(py, "int")?.call1((rest,))?;
            return Ok(n.neg()?.unbind());
        }
        return Err(assertion(format!(
            "unknown new state {}",
            repr_of(new_state)?
        )));
    }
    if is_instance(new_state, &env.combined_cls)? {
        let tmpname = cls.getattr("_tmpname")?;
        let tmp_state = PyString::new(py, "_tmp_%d").call_method1("__mod__", (&tmpname,))?;
        cls.setattr("_tmpname", cls.getattr("_tmpname")?.add(1)?)?;
        let itokens = PyList::empty(py);
        for istate in new_state.try_iter()? {
            let istate = istate?;
            if istate.eq(new_state)? {
                return Err(assertion(format!(
                    "circular state ref {}",
                    repr_of(&istate)?
                )));
            }
            let r = cls.call_method1("_process_state", (unprocessed, processed, &istate))?;
            itokens.call_method1("extend", (r,))?;
        }
        processed.set_item(&tmp_state, itokens)?;
        return Ok(PyTuple::new(py, [tmp_state])?.into_any().unbind());
    }
    if new_state.is_instance_of::<PyTuple>() {
        for istate in new_state.try_iter()? {
            let istate = istate?;
            let ok = unprocessed.contains(&istate)? || {
                let pair = PyTuple::new(py, ["#pop", "#push"])?;
                pair.contains(&istate)?
            };
            if !ok {
                let msg = PyString::new(py, "unknown new state ").add(&istate)?;
                return Err(assertion(msg.str()?.to_string()));
            }
        }
        return Ok(new_state.clone().unbind());
    }
    Err(assertion(format!(
        "unknown new state def {}",
        repr_of(new_state)?
    )))
}

fn process_state(args: &Bound<'_, PyTuple>, kw: Option<&Bound<'_, PyDict>>) -> PyResult<Py<PyAny>> {
    const SIG: Sig = Sig {
        qual: "RegexLexerMeta._process_state",
        params: &["cls", "unprocessed", "processed", "state"],
        required: 4,
        var_kw: false,
    };
    let py = args.py();
    let (slots, _) = SIG.bind(args, kw)?;
    let env = env()?;
    let cls = arg(&slots, 0)?;
    let unprocessed = arg(&slots, 1)?;
    let processed = arg(&slots, 2)?;
    let state = arg(&slots, 3)?;
    if !state.is_instance_of::<PyString>() {
        return Err(assertion(format!("wrong state name {}", repr_of(state)?)));
    }
    if state.get_item(0)?.eq("#")? {
        return Err(assertion(format!("invalid state name {}", repr_of(state)?)));
    }
    if processed.contains(state)? {
        return Ok(processed.get_item(state)?.unbind());
    }
    let tokens = PyList::empty(py);
    processed.set_item(state, &tokens)?;
    let rflags = cls.getattr("flags")?;
    for tdef in unprocessed.get_item(state)?.try_iter()? {
        let tdef = tdef?;
        if is_instance(&tdef, &env.include_cls)? {
            if tdef.eq(state)? {
                return Err(assertion(format!(
                    "circular state reference {}",
                    repr_of(state)?
                )));
            }
            let name = builtin(py, "str")?.call1((&tdef,))?;
            let r = cls.call_method1("_process_state", (unprocessed, processed, name))?;
            tokens.call_method1("extend", (r,))?;
            continue;
        }
        if is_instance(&tdef, &env.inherit_cls)? {
            continue;
        }
        if is_instance(&tdef, &env.default_cls)? {
            let new_state = cls.call_method1(
                "_process_new_state",
                (tdef.getattr("state")?, unprocessed, processed),
            )?;
            let empty = re_compile(
                py,
                PyString::new(py, "").as_any(),
                &0i64.into_pyobject(py)?.into_any(),
            )?;
            tokens.append(PyTuple::new(
                py,
                [empty.getattr("match")?, py.None().into_bound(py), new_state],
            )?)?;
            continue;
        }
        if !tdef.get_type().is(py.get_type::<PyTuple>()) {
            return Err(assertion(format!("wrong rule def {}", repr_of(&tdef)?)));
        }
        let rex = (|| -> PyResult<Bound<'_, PyAny>> {
            let r0 = tdef.get_item(0)?;
            cls.call_method1("_process_regex", (r0, &rflags, state))
        })();
        let rex = match rex {
            Ok(r) => r,
            Err(err) => {
                if !err.is_instance_of::<PyException>(py) {
                    return Err(err);
                }
                let msg = (|| -> PyResult<String> {
                    let a = repr_of(&tdef.get_item(0)?)?;
                    let b = repr_of(state)?;
                    let c = repr_of(cls)?;
                    let e = err.value(py).str()?;
                    Ok(format!("uncompilable regex {a} in state {b} of {c}: {e}"))
                })();
                let new = PyValueError::new_err(msg?);
                new.set_cause(py, Some(err));
                return Err(new);
            }
        };
        let token = cls.call_method1("_process_token", (tdef.get_item(1)?,))?;
        let new_state = if tdef.len()? == 2 {
            py.None().into_bound(py)
        } else {
            cls.call_method1(
                "_process_new_state",
                (tdef.get_item(2)?, unprocessed, processed),
            )?
        };
        tokens.append(PyTuple::new(py, [rex, token, new_state])?)?;
    }
    Ok(tokens.into_any().unbind())
}

fn process_tokendef(
    args: &Bound<'_, PyTuple>,
    kw: Option<&Bound<'_, PyDict>>,
) -> PyResult<Py<PyAny>> {
    const SIG: Sig = Sig {
        qual: "RegexLexerMeta.process_tokendef",
        params: &["cls", "name", "tokendefs"],
        required: 2,
        var_kw: false,
    };
    let py = args.py();
    let (slots, _) = SIG.bind(args, kw)?;
    let cls = arg(&slots, 0)?;
    let name = arg(&slots, 1)?;
    let processed = PyDict::new(py);
    cls.getattr("_all_tokens")?.set_item(name, &processed)?;
    let given = slots.get(2).and_then(Option::as_ref);
    let tokendefs = match given {
        Some(t) if truthy(t)? => t.clone(),
        _ => cls.getattr("tokens")?.get_item(name)?,
    };
    let states = builtin(py, "list")?.call1((&tokendefs,))?;
    for state in states.try_iter()? {
        cls.call_method1("_process_state", (&tokendefs, &processed, state?))?;
    }
    Ok(processed.into_any().unbind())
}

fn get_tokendefs(args: &Bound<'_, PyTuple>, kw: Option<&Bound<'_, PyDict>>) -> PyResult<Py<PyAny>> {
    const SIG: Sig = Sig {
        qual: "RegexLexerMeta.get_tokendefs",
        params: &["cls"],
        required: 1,
        var_kw: false,
    };
    let py = args.py();
    let (slots, _) = SIG.bind(args, kw)?;
    let env = env()?;
    let cls = arg(&slots, 0)?;
    let tokens = PyDict::new(py);
    let inheritable = PyDict::new(py);
    let inherit = env.inherit.bind(py);
    let empty = PyDict::new(py);
    for c in cls.getattr("__mro__")?.try_iter()? {
        let c = c?;
        let toks = c
            .getattr("__dict__")?
            .call_method1("get", ("tokens", &empty))?;
        for pair in toks.call_method0("items")?.try_iter()? {
            let [state, items] = unpack2(&pair?)?;
            let curitems = tokens.call_method1("get", (&state,))?;
            if curitems.is_none() {
                tokens.set_item(&state, &items)?;
                match items.call_method1("index", (inherit,)) {
                    Ok(ndx) => inheritable.set_item(&state, ndx)?,
                    Err(e) if e.is_instance_of::<PyValueError>(py) => {}
                    Err(e) => return Err(e),
                }
                continue;
            }
            let inherit_ndx = inheritable.call_method1("pop", (&state, py.None()))?;
            if inherit_ndx.is_none() {
                continue;
            }
            let slice = builtin(py, "slice")?.call1((&inherit_ndx, inherit_ndx.add(1)?))?;
            curitems.set_item(slice, &items)?;
            match items.call_method1("index", (inherit,)) {
                Ok(new_ndx) => inheritable.set_item(&state, inherit_ndx.add(new_ndx)?)?,
                Err(e) if e.is_instance_of::<PyValueError>(py) => {}
                Err(e) => return Err(e),
            }
        }
    }
    Ok(tokens.into_any().unbind())
}

fn meta_call(args: &Bound<'_, PyTuple>, kw: Option<&Bound<'_, PyDict>>) -> PyResult<Py<PyAny>> {
    let py = args.py();
    if args.is_empty() {
        return Err(PyTypeError::new_err(
            "RegexLexerMeta.__call__() missing 1 required positional argument: 'cls'",
        ));
    }
    let cls = args.get_item(0)?;
    let in_dict = cls.getattr("__dict__")?.contains("_tokens")?;
    if !in_dict {
        cls.setattr("_all_tokens", PyDict::new(py))?;
        cls.setattr("_tmpname", 0)?;
        let variants = match cls.getattr("token_variants") {
            Ok(v) => truthy(&v)?,
            Err(e) if e.is_instance_of::<pyo3::exceptions::PyAttributeError>(py) => false,
            Err(e) => return Err(e),
        };
        if !variants {
            let defs = cls.call_method0("get_tokendefs")?;
            let toks = cls.call_method1("process_tokendef", ("", defs))?;
            cls.setattr("_tokens", toks)?;
        }
    }
    let type_call = py.get_type::<PyType>().getattr("__call__")?;
    Ok(type_call.call(args, kw)?.unbind())
}

// ------------------------------------------------------------------ Profiling

/// `time.time()` as the module-level name `time` of `pygments.lexer` gives it (callers may
/// replace it); the system clock when that name isn't there.
fn now(py: Python<'_>) -> PyResult<Bound<'_, PyAny>> {
    let module = env()?.lexer_mod.bind(py);
    match module.getattr("time") {
        Ok(t) => t.call_method0("time"),
        Err(e) if e.is_instance_of::<pyo3::exceptions::PyAttributeError>(py) => {
            let secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0.0, |d| d.as_secs_f64());
            Ok(PyFloat::new(py, secs).into_any())
        }
        Err(e) => Err(e),
    }
}

fn profiling_process_regex(
    args: &Bound<'_, PyTuple>,
    kw: Option<&Bound<'_, PyDict>>,
) -> PyResult<Py<PyAny>> {
    const SIG: Sig = Sig {
        qual: "ProfilingRegexLexerMeta._process_regex",
        params: &["cls", "regex", "rflags", "state"],
        required: 4,
        var_kw: false,
    };
    let py = args.py();
    let (slots, _) = SIG.bind(args, kw)?;
    let env = env()?;
    let cls = arg(&slots, 0)?.clone().unbind();
    let regex = arg(&slots, 1)?;
    let rflags = arg(&slots, 2)?;
    let state = arg(&slots, 3)?.clone().unbind();
    let rex = if is_instance(regex, &env.words_cls)? {
        let f = env.regexopt.bind(py).getattr("regex_opt")?;
        let words = regex.getattr("words")?;
        let kw = PyDict::new(py);
        kw.set_item("prefix", regex.getattr("prefix")?)?;
        kw.set_item("suffix", regex.getattr("suffix")?)?;
        f.call((words,), Some(&kw))?
    } else {
        regex.clone()
    };
    let compiled = re_compile(py, &rex, rflags)?.unbind();
    let rex = rex.unbind();
    let f = fnm(
        py,
        "ProfilingRegexLexerMeta._process_regex.<locals>.match_func",
        move |a: &Bound<'_, PyTuple>, k: Option<&Bound<'_, PyDict>>| -> PyResult<Py<PyAny>> {
            const SIG2: Sig = Sig {
                qual: "ProfilingRegexLexerMeta._process_regex.<locals>.match_func",
                params: &["text", "pos", "endpos"],
                required: 2,
                var_kw: false,
            };
            let py = a.py();
            let (slots, _) = SIG2.bind(a, k)?;
            let text = arg(&slots, 0)?;
            let pos = arg(&slots, 1)?;
            let endpos = match slots.get(2).and_then(Option::as_ref) {
                Some(e) => e.clone(),
                None => isize::MAX.into_pyobject(py)?.into_any(),
            };
            let data = cls.bind(py).getattr("_prof_data")?.get_item(-1)?;
            let key = PyTuple::new(py, [state.bind(py).clone(), rex.bind(py).clone()])?;
            let fresh = PyList::new(
                py,
                [
                    0i64.into_pyobject(py)?.into_any(),
                    0.0f64.into_pyobject(py)?.into_any(),
                ],
            )?;
            let info = data.call_method1("setdefault", (key, fresh))?;
            let t0 = now(py)?;
            let res = compiled
                .bind(py)
                .call_method1("match", (text, pos, endpos))?;
            let t1 = now(py)?;
            info.set_item(0, info.get_item(0)?.add(1)?)?;
            info.set_item(1, info.get_item(1)?.add(t1.sub(t0)?)?)?;
            Ok(res.unbind())
        },
    )?;
    Ok(f.into_any())
}

enum PfPhase {
    Init,
    Run(Py<PyIterator>),
    Done,
}

struct PfGen {
    this: Py<PyAny>,
    text: Py<PyAny>,
    stack: Py<PyAny>,
    phase: PfPhase,
}

impl PfGen {
    fn step(&mut self, py: Python<'_>) -> PyResult<Option<Py<PyAny>>> {
        let env = env()?;
        loop {
            match std::mem::replace(&mut self.phase, PfPhase::Done) {
                PfPhase::Done => return Ok(None),
                PfPhase::Init => {
                    let this = self.this.bind(py);
                    this.getattr("__class__")?
                        .getattr("_prof_data")?
                        .call_method1("append", (PyDict::new(py),))?;
                    let f = env.regex_lexer.bind(py).getattr("get_tokens_unprocessed")?;
                    let inner = f.call1((this, self.text.bind(py), self.stack.bind(py)))?;
                    self.phase = PfPhase::Run(inner.try_iter()?.unbind());
                }
                PfPhase::Run(it) => match next_item(py, &it)? {
                    Some(item) => {
                        self.phase = PfPhase::Run(it);
                        return Ok(Some(item.unbind()));
                    }
                    None => {
                        self.report(py)?;
                        return Ok(None);
                    }
                },
            }
        }
    }

    fn report(&self, py: Python<'_>) -> PyResult<()> {
        let this = self.this.bind(py);
        let rawdata = this
            .getattr("__class__")?
            .getattr("_prof_data")?
            .call_method0("pop")?;
        let data = PyList::empty(py);
        for item in rawdata.call_method0("items")?.try_iter()? {
            let [key, val] = unpack2(&item?)?;
            let [s, r] = unpack2(&key)?;
            let [n, t] = unpack2(&val)?;
            let rr = r
                .repr()?
                .call_method1("strip", ("u'",))?
                .call_method1("replace", ("\\\\", "\\"))?;
            let rr = rr.get_item(PySlice::new(py, 0, 65, 1))?;
            let t1000 = PyInt::new(py, 1000).into_any().mul(&t)?;
            let percall = t1000.div(&n)?;
            data.append(PyTuple::new(py, [s, rr, n, t1000, percall])?)?;
        }
        let idx_src: Py<PyAny> = this.clone().unbind();
        let key = PyCFunction::new_closure(
            py,
            None,
            None,
            move |a: &Bound<'_, PyTuple>, _k: Option<&Bound<'_, PyDict>>| -> PyResult<Py<PyAny>> {
                let x = a.get_item(0)?;
                Ok(
                    x.get_item(idx_src.bind(a.py()).getattr("_prof_sort_index")?)?
                        .unbind(),
                )
            },
        )?;
        let kw = PyDict::new(py);
        kw.set_item("key", key)?;
        kw.set_item("reverse", true)?;
        let data = builtin(py, "sorted")?.call((data,), Some(&kw))?;
        let col3 = PyList::empty(py);
        for x in data.try_iter()? {
            col3.append(x?.get_item(3)?)?;
        }
        let sum_total = builtin(py, "sum")?.call1((col3,))?;
        let print = builtin(py, "print")?;
        fn fmt<'py>(py: Python<'py>, s: &str, a: Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
            PyString::new(py, s).call_method1("__mod__", (a,))
        }
        print.call0()?;
        let name = this.getattr("__class__")?.getattr("__name__")?;
        let n_chars = self.text.bind(py).len()?;
        print.call1((fmt(
            py,
            "Profiling result for %s lexing %d chars in %.3f ms",
            PyTuple::new(py, [name, n_chars.into_pyobject(py)?.into_any(), sum_total])?.into_any(),
        )?,))?;
        print.call1(("=".repeat(110),))?;
        print.call1((fmt(
            py,
            "%-20s %-64s ncalls  tottime  percall",
            PyTuple::new(py, ["state", "regex"])?.into_any(),
        )?,))?;
        print.call1(("-".repeat(110),))?;
        for d in data.try_iter()? {
            print.call1((fmt(py, "%-20s %-65s %5d %8.4f %8.4f", d?)?,))?;
        }
        print.call1(("=".repeat(110),))?;
        Ok(())
    }
}

fn profiling_get_tokens_unprocessed(
    args: &Bound<'_, PyTuple>,
    kw: Option<&Bound<'_, PyDict>>,
) -> PyResult<Py<PyAny>> {
    const SIG: Sig = Sig {
        qual: "ProfilingRegexLexer.get_tokens_unprocessed",
        params: &["self", "text", "stack"],
        required: 2,
        var_kw: false,
    };
    let py = args.py();
    let (slots, _) = SIG.bind(args, kw)?;
    let stack = match slots.get(2).and_then(Option::as_ref) {
        Some(s) => s.clone(),
        None => PyTuple::new(py, ["root"])?.into_any(),
    };
    let mut g = PfGen {
        this: arg(&slots, 0)?.clone().unbind(),
        text: arg(&slots, 1)?.clone().unbind(),
        stack: stack.unbind(),
        phase: PfPhase::Init,
    };
    make_gen(py, move |py| g.step(py))
}

// ------------------------------------------------------------------ small classes

fn mk_class<'py>(
    py: Python<'py>,
    name: &str,
    base: &Bound<'py, PyAny>,
    doc: &str,
    methods: Vec<(&str, Py<PyFunc>)>,
    extra: &[(&str, Bound<'py, PyAny>)],
) -> PyResult<Bound<'py, PyAny>> {
    let d = class_dict(py, MODULE, name, doc)?;
    for (k, f) in methods {
        d.set_item(k, f)?;
    }
    for (k, v) in extra {
        d.set_item(*k, v)?;
    }
    let tup = PyTuple::new(py, [base])?;
    py.get_type::<PyType>().call1((name, tup, d))
}

fn simple_init(
    qual: &'static str,
    params: &'static [&'static str],
    required: usize,
    names: &'static [&'static str],
) -> impl Fn(&Bound<'_, PyTuple>, Option<&Bound<'_, PyDict>>) -> PyResult<Py<PyAny>>
       + Send
       + Sync
       + 'static {
    move |args, kw| {
        let py = args.py();
        let sig = Sig {
            qual,
            params,
            required,
            var_kw: false,
        };
        let (slots, _) = sig.bind(args, kw)?;
        let this = arg(&slots, 0)?;
        for (i, n) in names.iter().enumerate() {
            if let Some(Some(v)) = slots.get(i + 1) {
                this.setattr(*n, v)?;
            }
        }
        Ok(py.None())
    }
}

/// Adds this task's classes, functions and constants to their modules.
pub fn register(mods: &Mods<'_>) -> PyResult<()> {
    let m = mods.get("lexer");
    let py = m.py();
    let object = builtin(py, "object")?;

    // re.Pattern / re.Match are only reachable through `rule[0].__self__`.
    // include
    let include = mk_class(py, "include", &builtin(py, "str")?, INCLUDE, vec![], &[])?;
    m.add("include", &include)?;

    // _inherit / inherit
    let inherit_repr = fnm(py, "_inherit.__repr__", |a, _k| {
        let _ = a;
        Ok(PyString::new(a.py(), "inherit").into_any().unbind())
    })?;
    let inherit_cls = mk_class(
        py,
        "_inherit",
        &object,
        INHERIT_CLS,
        vec![("__repr__", inherit_repr)],
        &[],
    )?;
    let inherit = inherit_cls.call0()?;
    m.add("_inherit", &inherit_cls)?;
    m.add("inherit", &inherit)?;

    // combined
    let new = PyCFunction::new_closure(
        py,
        Some(c"__new__"),
        None,
        |a: &Bound<'_, PyTuple>, k: Option<&Bound<'_, PyDict>>| -> PyResult<Py<PyAny>> {
            let py = a.py();
            if let Some((key, _)) = k.and_then(|k| k.iter().next()) {
                return Err(PyTypeError::new_err(format!(
                    "combined.__new__() got an unexpected keyword argument '{}'",
                    key.str()?
                )));
            }
            if a.is_empty() {
                return Err(PyTypeError::new_err(
                    "combined.__new__() missing 1 required positional argument: 'cls'",
                ));
            }
            let cls = a.get_item(0)?;
            let rest = a.get_slice(1, a.len());
            Ok(py
                .get_type::<PyTuple>()
                .getattr("__new__")?
                .call1((cls, rest))?
                .unbind())
        },
    )?;
    let init_noop = fnm(py, "combined.__init__", |a, _k| Ok(a.py().None()))?;
    let combined = mk_class(
        py,
        "combined",
        &builtin(py, "tuple")?,
        COMBINED,
        vec![("__init__", init_noop)],
        &[("__new__", new.into_any())],
    )?;
    m.add("combined", &combined)?;

    // _PseudoMatch
    let pm_init = fnm(py, "_PseudoMatch.__init__", |a, k| {
        const SIG: Sig = Sig {
            qual: "_PseudoMatch.__init__",
            params: &["self", "start", "text"],
            required: 3,
            var_kw: false,
        };
        let (slots, _) = SIG.bind(a, k)?;
        let this = arg(&slots, 0)?;
        this.setattr("_text", arg(&slots, 2)?)?;
        this.setattr("_start", arg(&slots, 1)?)?;
        Ok(a.py().None())
    })?;
    let pm_start = fnm(py, "_PseudoMatch.start", |a, k| {
        const SIG: Sig = Sig {
            qual: "_PseudoMatch.start",
            params: &["self", "arg"],
            required: 1,
            var_kw: false,
        };
        let (slots, _) = SIG.bind(a, k)?;
        Ok(arg(&slots, 0)?.getattr("_start")?.unbind())
    })?;
    let pm_end = fnm(py, "_PseudoMatch.end", |a, k| {
        const SIG: Sig = Sig {
            qual: "_PseudoMatch.end",
            params: &["self", "arg"],
            required: 1,
            var_kw: false,
        };
        let (slots, _) = SIG.bind(a, k)?;
        let this = arg(&slots, 0)?;
        let n = this.getattr("_text")?.len()?;
        Ok(this.getattr("_start")?.add(n)?.unbind())
    })?;
    let pm_group = fnm(py, "_PseudoMatch.group", |a, k| {
        const SIG: Sig = Sig {
            qual: "_PseudoMatch.group",
            params: &["self", "arg"],
            required: 1,
            var_kw: false,
        };
        let (slots, _) = SIG.bind(a, k)?;
        if let Some(Some(g)) = slots.get(1) {
            if g.is_truthy()? {
                return Err(PyIndexError::new_err("No such group"));
            }
        }
        Ok(arg(&slots, 0)?.getattr("_text")?.unbind())
    })?;
    let pm_groups = fnm(py, "_PseudoMatch.groups", |a, k| {
        const SIG: Sig = Sig {
            qual: "_PseudoMatch.groups",
            params: &["self"],
            required: 1,
            var_kw: false,
        };
        let (slots, _) = SIG.bind(a, k)?;
        let t = arg(&slots, 0)?.getattr("_text")?;
        Ok(PyTuple::new(a.py(), [t])?.into_any().unbind())
    })?;
    let pm_groupdict = fnm(py, "_PseudoMatch.groupdict", |a, k| {
        const SIG: Sig = Sig {
            qual: "_PseudoMatch.groupdict",
            params: &["self"],
            required: 1,
            var_kw: false,
        };
        SIG.bind(a, k)?;
        Ok(PyDict::new(a.py()).into_any().unbind())
    })?;
    let pseudo = mk_class(
        py,
        "_PseudoMatch",
        &object,
        PSEUDOMATCH,
        vec![
            ("__init__", pm_init),
            ("start", pm_start),
            ("end", pm_end),
            ("group", pm_group),
            ("groups", pm_groups),
            ("groupdict", pm_groupdict),
        ],
        &[],
    )?;
    m.add("_PseudoMatch", &pseudo)?;

    // bygroups / using
    m.add("bygroups", fnmd(py, "bygroups", BYGROUPS, bygroups)?)?;
    m.add("using", fnmd(py, "using", USING, using)?)?;
    m.add(
        "do_insertions",
        fnmd(py, "do_insertions", DO_INSERTIONS, |a, k| {
            do_insertions(a, k)
        })?,
    )?;

    // _This / this
    let this_cls = mk_class(py, "_This", &object, THIS_CLS, vec![], &[])?;
    let this = this_cls.call0()?;
    m.add("_This", &this_cls)?;
    m.add("this", &this)?;

    // default
    let default_init = fnm(
        py,
        "default.__init__",
        simple_init("default.__init__", &["self", "state"], 2, &["state"]),
    )?;
    let default_cls = mk_class(
        py,
        "default",
        &object,
        DEFAULT,
        vec![("__init__", default_init)],
        &[],
    )?;
    m.add("default", &default_cls)?;

    // words(Future)
    let util = mods.get("util");
    let future = util.getattr("Future")?;
    let words_init = fnm(py, "words.__init__", |a, k| {
        const SIG: Sig = Sig {
            qual: "words.__init__",
            params: &["self", "words", "prefix", "suffix"],
            required: 2,
            var_kw: false,
        };
        let py = a.py();
        let (slots, _) = SIG.bind(a, k)?;
        let this = arg(&slots, 0)?;
        this.setattr("words", arg(&slots, 1)?)?;
        let empty = PyString::new(py, "").into_any();
        this.setattr(
            "prefix",
            slots.get(2).and_then(Option::as_ref).unwrap_or(&empty),
        )?;
        this.setattr(
            "suffix",
            slots.get(3).and_then(Option::as_ref).unwrap_or(&empty),
        )?;
        Ok(py.None())
    })?;
    let words_get = fnm(py, "words.get", |a, k| {
        const SIG: Sig = Sig {
            qual: "words.get",
            params: &["self"],
            required: 1,
            var_kw: false,
        };
        let py = a.py();
        let (slots, _) = SIG.bind(a, k)?;
        let this = arg(&slots, 0)?;
        let f = env()?.regexopt.bind(py).getattr("regex_opt")?;
        let words = bare_attr(this, "words")?;
        let kw = PyDict::new(py);
        kw.set_item("prefix", bare_attr(this, "prefix")?)?;
        kw.set_item("suffix", bare_attr(this, "suffix")?)?;
        Ok(f.call((words,), Some(&kw))?.unbind())
    })?;
    let words_cls = mk_class(
        py,
        "words",
        &future,
        WORDS,
        vec![("__init__", words_init), ("get", words_get)],
        &[],
    )?;
    m.add("words", &words_cls)?;

    // RegexLexerMeta
    let lexer_meta = m.getattr("LexerMeta")?;
    let meta_methods = vec![
        (
            "_process_regex",
            fnm(py, "RegexLexerMeta._process_regex", process_regex)?,
        ),
        (
            "_process_token",
            fnm(py, "RegexLexerMeta._process_token", process_token)?,
        ),
        (
            "_process_new_state",
            fnm(py, "RegexLexerMeta._process_new_state", process_new_state)?,
        ),
        (
            "_process_state",
            fnm(py, "RegexLexerMeta._process_state", process_state)?,
        ),
        (
            "process_tokendef",
            fnm(py, "RegexLexerMeta.process_tokendef", process_tokendef)?,
        ),
        (
            "get_tokendefs",
            fnm(py, "RegexLexerMeta.get_tokendefs", get_tokendefs)?,
        ),
        ("__call__", fnm(py, "RegexLexerMeta.__call__", meta_call)?),
    ];
    let rmeta = mk_class(
        py,
        "RegexLexerMeta",
        &lexer_meta,
        REGEXLEXERMETA,
        meta_methods,
        &[],
    )?;
    m.add("RegexLexerMeta", &rmeta)?;

    // RegexLexer
    let lexer_cls = m.getattr("Lexer")?;
    let d = class_dict(py, MODULE, "RegexLexer", REGEXLEXER)?;
    d.set_item("flags", 8)?;
    d.set_item("tokens", PyDict::new(py))?;
    d.set_item(
        "get_tokens_unprocessed",
        fnm(
            py,
            "RegexLexer.get_tokens_unprocessed",
            regex_get_tokens_unprocessed,
        )?,
    )?;
    let regex_lexer = rmeta.call1(("RegexLexer", PyTuple::new(py, [lexer_cls])?, d))?;
    m.add("RegexLexer", &regex_lexer)?;

    // LexerContext
    let ctx_init = fnm(py, "LexerContext.__init__", |a, k| {
        const SIG: Sig = Sig {
            qual: "LexerContext.__init__",
            params: &["self", "text", "pos", "stack", "end"],
            required: 3,
            var_kw: false,
        };
        let py = a.py();
        let (slots, _) = SIG.bind(a, k)?;
        let this = arg(&slots, 0)?;
        let text = arg(&slots, 1)?;
        this.setattr("text", text)?;
        this.setattr("pos", arg(&slots, 2)?)?;
        let end = match slots.get(4).and_then(Option::as_ref) {
            Some(e) if truthy(e)? => e.clone(),
            _ => text.len()?.into_pyobject(py)?.into_any(),
        };
        this.setattr("end", end)?;
        let stack = match slots.get(3).and_then(Option::as_ref) {
            Some(s) if truthy(s)? => s.clone(),
            _ => PyList::new(py, ["root"])?.into_any(),
        };
        this.setattr("stack", stack)?;
        Ok(py.None())
    })?;
    let ctx_repr = fnm(py, "LexerContext.__repr__", |a, k| {
        const SIG: Sig = Sig {
            qual: "LexerContext.__repr__",
            params: &["self"],
            required: 1,
            var_kw: false,
        };
        let py = a.py();
        let (slots, _) = SIG.bind(a, k)?;
        let this = arg(&slots, 0)?;
        let s = format!(
            "LexerContext({}, {}, {})",
            repr_of(&this.getattr("text")?)?,
            repr_of(&this.getattr("pos")?)?,
            repr_of(&this.getattr("stack")?)?
        );
        Ok(PyString::new(py, &s).into_any().unbind())
    })?;
    let ctx_cls = mk_class(
        py,
        "LexerContext",
        &object,
        LEXERCONTEXT,
        vec![("__init__", ctx_init), ("__repr__", ctx_repr)],
        &[],
    )?;
    m.add("LexerContext", &ctx_cls)?;

    // ExtendedRegexLexer
    let d = class_dict(py, MODULE, "ExtendedRegexLexer", EXTENDEDREGEXLEXER)?;
    d.set_item(
        "get_tokens_unprocessed",
        fnm(
            py,
            "ExtendedRegexLexer.get_tokens_unprocessed",
            extended_get_tokens_unprocessed,
        )?,
    )?;
    let ext = rmeta.call1((
        "ExtendedRegexLexer",
        PyTuple::new(py, [regex_lexer.clone()])?,
        d,
    ))?;
    m.add("ExtendedRegexLexer", &ext)?;

    // ProfilingRegexLexerMeta / ProfilingRegexLexer
    let pmeta = mk_class(
        py,
        "ProfilingRegexLexerMeta",
        &rmeta,
        PROFILINGMETA,
        vec![(
            "_process_regex",
            fnm(
                py,
                "ProfilingRegexLexerMeta._process_regex",
                profiling_process_regex,
            )?,
        )],
        &[],
    )?;
    m.add("ProfilingRegexLexerMeta", &pmeta)?;
    let d = class_dict(py, MODULE, "ProfilingRegexLexer", PROFILING)?;
    d.set_item("_prof_data", PyList::empty(py))?;
    d.set_item("_prof_sort_index", 4)?;
    d.set_item(
        "get_tokens_unprocessed",
        fnm(
            py,
            "ProfilingRegexLexer.get_tokens_unprocessed",
            profiling_get_tokens_unprocessed,
        )?,
    )?;
    let prof = pmeta.call1((
        "ProfilingRegexLexer",
        PyTuple::new(py, [regex_lexer.clone()])?,
        d,
    ))?;
    m.add("ProfilingRegexLexer", &prof)?;

    // Names the original's module imports.
    let token = mods.get("token");
    let token_cls = token.getattr("_TokenType")?;
    let imports: [(&str, Bound<'_, PyAny>); 6] = [
        ("Error", token.getattr("Error")?),
        ("Text", token.getattr("Text")?),
        ("Other", token.getattr("Other")?),
        ("Whitespace", token.getattr("Whitespace")?),
        ("_TokenType", token_cls.clone()),
        ("Future", future.clone()),
    ];
    for (name, obj) in &imports {
        if !m.hasattr(*name)? {
            m.add(*name, obj)?;
        }
    }
    if !m.hasattr("regex_opt")? {
        m.add("regex_opt", mods.get("regexopt").getattr("regex_opt")?)?;
    }
    {
        // `add` appends every name to `__all__`; the original lists only these.
        m.setattr(
            "__all__",
            PyList::new(
                py,
                [
                    "Lexer",
                    "RegexLexer",
                    "ExtendedRegexLexer",
                    "DelegatingLexer",
                    "LexerContext",
                    "include",
                    "inherit",
                    "bygroups",
                    "using",
                    "this",
                    "default",
                    "words",
                    "line_re",
                ],
            )?,
        )?;
    }

    let env = Env {
        lexer_mod: m.clone().into_any().unbind(),
        token_cls: token_cls.unbind(),
        future: future.unbind(),
        regexopt: mods.get("regexopt").clone().into_any().unbind(),
        error_tok: token.getattr("Error")?.unbind(),
        text_tok: token.getattr("Text")?.unbind(),
        whitespace_tok: token.getattr("Whitespace")?.unbind(),
        inherit_cls: inherit_cls.unbind(),
        inherit: inherit.unbind(),
        this: this.unbind(),
        include_cls: include.unbind(),
        default_cls: default_cls.unbind(),
        combined_cls: combined.unbind(),
        words_cls: words_cls.unbind(),
        ctx_cls: ctx_cls.unbind(),
        pseudo_cls: pseudo.unbind(),
        regex_lexer: regex_lexer.unbind(),
    };
    let _ = ENV.set(env);
    Ok(())
}

/// A native function that reports `pygments.lexer` as its module.
fn fnm(
    py: Python<'_>,
    qualname: &str,
    f: impl Fn(&Bound<'_, PyTuple>, Option<&Bound<'_, PyDict>>) -> PyResult<Py<PyAny>>
        + Send
        + Sync
        + 'static,
) -> PyResult<Py<PyFunc>> {
    let func = pyfn(py, qualname, f)?;
    func.bind(py).setattr("__module__", MODULE)?;
    Ok(func)
}

/// [`fnm`] with a docstring.
fn fnmd(
    py: Python<'_>,
    qualname: &str,
    doc: &'static str,
    f: impl Fn(&Bound<'_, PyTuple>, Option<&Bound<'_, PyDict>>) -> PyResult<Py<PyAny>>
        + Send
        + Sync
        + 'static,
) -> PyResult<Py<PyFunc>> {
    let func = pyfn(py, qualname, f)?;
    func.bind(py).setattr("__module__", MODULE)?;
    func.bind(py).setattr("__doc__", doc)?;
    Ok(func)
}
