//! Python bindings for `sqlparse.sql`.
//!
//! Python objects are handles `{Sh, NodeId}` into an arena owned by the core.
//! A handle is cached (weakly) per node so that `token.parent is parent` keeps holding while
//! a caller holds the object. Tokens built separately live in separate arenas; when a token
//! is put into another list its subtree is copied over and its live handles are re-pointed.
//! Never call Python while holding a tree lock.

use std::collections::HashMap;
use std::ops::Deref;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use pyo3::exceptions::{PyAttributeError, PyIndexError, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::pyclass_init::PyClassInitializer;
use pyo3::sync::PyOnceLock;
use pyo3::types::{PyBool, PyDict, PyInt, PyList, PyTuple, PyWeakrefReference};
use sqlparse_port_core::sql::{self as core, Imt, MatchSpec, NodeId, NodeKind, SqlError, Tree};
use sqlparse_port_core::{tokens as ct, TokenType};

use crate::tokens as pytokens;
use crate::utils::{chars_of, py_string};

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Arena plus the weak handle cache. It is a Python object so that the cycle between
/// pinned subclass instances and their arena can be collected.
#[pyclass(name = "_Tree", frozen)]
pub(crate) struct Shared {
    tree: Mutex<Tree>,
    handles: Mutex<HashMap<NodeId, Py<PyAny>>>,
    /// Lists handed out by `TokenList.tokens` that callers may still mutate.
    lives: Mutex<Vec<Live>>,
    /// Nodes whose lazily assigned `tokens` iterator has been read.
    drained: Mutex<std::collections::HashSet<NodeId>>,
    reconciling: AtomicBool,
    /// Instances of user subclasses, kept alive for as long as the arena is.
    pinned: Mutex<Vec<Py<PyAny>>>,
}

#[pymethods]
impl Shared {
    fn __traverse__(&self, visit: pyo3::PyVisit<'_>) -> Result<(), pyo3::PyTraverseError> {
        if let Ok(p) = self.pinned.try_lock() {
            for o in p.iter() {
                visit.call(o)?;
            }
        }
        Ok(())
    }

    fn __clear__(&self) {
        if let Ok(mut p) = self.pinned.try_lock() {
            p.clear();
        }
    }
}

/// Reference to a [`Shared`] arena.
pub(crate) struct Sh(Py<Shared>);

impl Sh {
    pub(crate) fn new(py: Python<'_>, tree: Tree) -> PyResult<Sh> {
        Ok(Sh(Py::new(
            py,
            Shared {
                tree: Mutex::new(tree),
                handles: Mutex::new(HashMap::new()),
                lives: Mutex::new(Vec::new()),
                drained: Mutex::new(std::collections::HashSet::new()),
                reconciling: AtomicBool::new(false),
                pinned: Mutex::new(Vec::new()),
            },
        )?))
    }

    fn same(&self, other: &Sh) -> bool {
        self.0.as_ptr() == other.0.as_ptr()
    }
}

impl Clone for Sh {
    fn clone(&self) -> Self {
        Python::attach(|py| Sh(self.0.clone_ref(py)))
    }
}

impl Deref for Sh {
    type Target = Shared;
    fn deref(&self) -> &Shared {
        self.0.get()
    }
}

#[derive(Clone)]
struct Loc {
    shared: Sh,
    id: NodeId,
}

/// The handle data stored in every `Token` object.
#[pyclass(name = "Token", subclass, weakref, frozen)]
pub struct PyToken {
    loc: Mutex<Option<Loc>>,
    /// A not-yet-consumed iterator assigned to `tokens` (Python keeps it lazy).
    pending: Mutex<Option<Py<PyAny>>>,
    kind: NodeKind,
}

/// A resolved handle.
#[derive(Clone)]
pub(crate) struct H {
    pub(crate) shared: Sh,
    pub(crate) id: NodeId,
}

pub(crate) fn map_err(e: SqlError) -> PyErr {
    match e {
        SqlError::Index(m) => PyIndexError::new_err(m),
        SqlError::Value(m) => PyValueError::new_err(m),
        _ => PyValueError::new_err(e.to_string()),
    }
}

fn as_token<'a, 'py>(obj: &'a Bound<'py, PyAny>) -> Option<&'a Bound<'py, PyToken>> {
    obj.cast::<PyToken>().ok()
}

impl H {
    pub(crate) fn of(obj: &Bound<'_, PyAny>, attr: &str) -> PyResult<H> {
        let missing = || {
            PyAttributeError::new_err(format!(
                "'{}' object has no attribute '{attr}'",
                obj.get_type()
                    .name()
                    .map(|n| n.to_string())
                    .unwrap_or_default()
            ))
        };
        let tok = as_token(obj).ok_or_else(missing)?;
        let loc = lock(&tok.get().loc).clone().ok_or_else(missing)?;
        let h = H {
            shared: loc.shared,
            id: loc.id,
        };
        let pending = lock(&tok.get().pending)
            .as_ref()
            .map(|p| p.clone_ref(obj.py()));
        if let Some(it) = pending {
            // The first read consumes the iterator assigned to `tokens`; it stays assigned
            // (exhausted), so later reads see no tokens.
            let py = obj.py();
            let first = lock(&h.shared.drained).insert(h.id);
            let mut ids = Vec::new();
            if first {
                let items: Vec<Bound<'_, PyAny>> =
                    it.bind(py).try_iter()?.collect::<PyResult<_>>()?;
                for item in &items {
                    ids.push(adopt(py, &h, item, "value")?);
                }
            }
            h.tree().node_mut(h.id).children = ids;
        }
        Ok(h)
    }

    pub(crate) fn tree(&self) -> MutexGuard<'_, Tree> {
        if !lock(&self.shared.lives).is_empty() {
            Shared::reconcile(&self.shared);
        }
        lock(&self.shared.tree)
    }

    /// The arena without reconciling the live lists.
    fn tree_raw(&self) -> MutexGuard<'_, Tree> {
        lock(&self.shared.tree)
    }

    fn at<'py>(&self, py: Python<'py>, id: NodeId) -> PyResult<Bound<'py, PyAny>> {
        handle(py, &self.shared, id)
    }

    fn ats<'py>(&self, py: Python<'py>, ids: &[NodeId]) -> PyResult<Vec<Bound<'py, PyAny>>> {
        let weaks: Vec<Option<Py<PyAny>>> = {
            let map = lock(&self.shared.handles);
            ids.iter()
                .map(|i| map.get(i).map(|w| w.clone_ref(py)))
                .collect()
        };
        ids.iter()
            .zip(weaks)
            .map(|(&i, w)| {
                if let Some(w) = w {
                    let o = w.bind(py).call0()?;
                    if !o.is_none() {
                        return Ok(o);
                    }
                }
                self.at(py, i)
            })
            .collect()
    }
}

fn register(py: Python<'_>, shared: &Sh, id: NodeId, obj: &Bound<'_, PyAny>) -> PyResult<()> {
    let weak = PyWeakrefReference::new(obj)?;
    lock(&shared.handles).insert(id, weak.into_any().unbind());
    if builtin_kind(py, obj.get_type().as_any()).is_none() {
        lock(&shared.pinned).push(obj.clone().unbind());
    }
    Ok(())
}

/// The Python object for a node (cached while alive).
pub(crate) fn handle<'py>(py: Python<'py>, shared: &Sh, id: NodeId) -> PyResult<Bound<'py, PyAny>> {
    let existing = lock(&shared.handles).get(&id).map(|w| w.clone_ref(py));
    if let Some(w) = existing {
        let o = w.bind(py).call0()?;
        if !o.is_none() {
            return Ok(o);
        }
    }
    let kind = lock(&shared.tree).node(id).kind;
    let obj = new_object(
        py,
        kind,
        Some(Loc {
            shared: shared.clone(),
            id,
        }),
    )?;
    register(py, shared, id, &obj)?;
    Ok(obj)
}

pub(crate) fn ttype_to_core(obj: &Bound<'_, PyAny>) -> Option<TokenType> {
    if obj.is_none() {
        return None;
    }
    let t = obj.cast::<PyTuple>().ok()?;
    let mut path = Vec::new();
    for item in t.iter() {
        path.push(item.extract::<String>().ok()?);
    }
    Some(intern(path))
}

fn intern(path: Vec<String>) -> TokenType {
    static TABLE: OnceLock<Mutex<HashMap<Vec<String>, TokenType>>> = OnceLock::new();
    let table = TABLE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = lock(table);
    if let Some(t) = guard.get(&path) {
        return *t;
    }
    let segs: Vec<&'static str> = path
        .iter()
        .map(|s| &*Box::leak(s.clone().into_boxed_str()))
        .collect();
    let tt = TokenType(Box::leak(segs.into_boxed_slice()));
    guard.insert(path, tt);
    tt
}

fn ttype_to_py<'py>(py: Python<'py>, tt: Option<TokenType>) -> PyResult<Bound<'py, PyAny>> {
    match tt {
        None => Ok(py.None().into_bound(py)),
        Some(t) => pytokens::to_py(py, t),
    }
}

pub(crate) fn rust_string(obj: &Bound<'_, PyAny>) -> PyResult<String> {
    let s = obj.str()?;
    Ok(chars_of(&s)?.into_iter().collect())
}

fn opt_str<'py>(py: Python<'py>, s: Option<String>) -> PyResult<Bound<'py, PyAny>> {
    match s {
        Some(s) => py_string(py, &s),
        None => Ok(py.None().into_bound(py)),
    }
}

fn opt_obj<'py>(h: &H, py: Python<'py>, id: Option<NodeId>) -> PyResult<Bound<'py, PyAny>> {
    match id {
        Some(i) => h.at(py, i),
        None => Ok(py.None().into_bound(py)),
    }
}

fn truthy(o: Option<&Bound<'_, PyAny>>, default: bool) -> PyResult<bool> {
    match o {
        Some(o) => o.is_truthy(),
        None => Ok(default),
    }
}

/// Python integer argument; huge values saturate (they only ever select empty ranges).
fn int_arg(obj: &Bound<'_, PyAny>) -> PyResult<isize> {
    match obj.extract::<isize>() {
        Ok(v) => Ok(v),
        Err(e) => {
            if obj.is_instance_of::<PyInt>() {
                Ok(if obj.lt(0)? { isize::MIN } else { isize::MAX })
            } else {
                Err(e)
            }
        }
    }
}

/// How the original uses `self.tokens`, which matters while it is an iterator.
#[derive(Clone, Copy)]
enum Seq {
    Len,
    Subscript,
    Index,
}

/// Raise what the original raises when `self.tokens` was assigned an iterator and the
/// method needs a sequence.
fn gen_guard(slf: &Bound<'_, PyAny>, how: Seq) -> PyResult<()> {
    let Some(tok) = as_token(slf) else {
        return Ok(());
    };
    let Some(it) = lock(&tok.get().pending)
        .as_ref()
        .map(|p| p.clone_ref(slf.py()))
    else {
        return Ok(());
    };
    let name = it.bind(slf.py()).get_type().name()?.to_string();
    Err(match how {
        Seq::Len => PyTypeError::new_err(format!("object of type '{name}' has no len()")),
        Seq::Subscript => PyTypeError::new_err(format!("'{name}' object is not subscriptable")),
        Seq::Index => {
            PyAttributeError::new_err(format!("'{name}' object has no attribute 'index'"))
        }
    })
}

/// Argument that is either omitted (use the Python default) or an explicit object (even `None`).
enum Dflt {
    Absent,
    Given(Py<PyAny>),
}

impl<'a, 'py> FromPyObject<'a, 'py> for Dflt {
    type Error = PyErr;

    fn extract(ob: Borrowed<'a, 'py, PyAny>) -> Result<Self, Self::Error> {
        Ok(Dflt::Given(ob.to_owned().unbind()))
    }
}

fn truthy_d(py: Python<'_>, o: &Dflt, default: bool) -> PyResult<bool> {
    match o {
        Dflt::Given(v) => v.bind(py).is_truthy(),
        Dflt::Absent => Ok(default),
    }
}

/// `idx += 1` as CPython reports it (in-place add error text).
fn inc_one<'py>(o: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    o.add(1).map_err(|e| {
        let py = o.py();
        if e.is_instance_of::<PyTypeError>(py) {
            let m = e.value(py).to_string();
            if let Some(rest) = m.strip_prefix("unsupported operand type(s) for +:") {
                return PyTypeError::new_err(format!("unsupported operand type(s) for +=:{rest}"));
            }
        }
        e
    })
}

fn pair<'py>(py: Python<'py>, h: &H, r: Option<(isize, NodeId)>) -> PyResult<Bound<'py, PyAny>> {
    match r {
        Some((i, id)) => {
            Ok(PyTuple::new(py, [i.into_pyobject(py)?.into_any(), h.at(py, id)?])?.into_any())
        }
        None => {
            Ok(PyTuple::new(py, [py.None().into_bound(py), py.None().into_bound(py)])?.into_any())
        }
    }
}

/// `TokenList.flatten`, a plain Python function in the original: it accepts
/// any `self` and fails lazily (on first iteration) when `tokens` is missing.
#[pyfunction]
#[pyo3(name = "flatten")]
fn tokenlist_flatten<'py>(slf: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    let py = slf.py();
    let group = H::of(slf, "tokens").ok().filter(|h| {
        let t = h.tree();
        t.node(h.id).kind != NodeKind::Token
    });
    let Some(h) = group else {
        let builtins = py.import("builtins")?;
        let tname = slf
            .get_type()
            .name()
            .map(|n| n.to_string())
            .unwrap_or_default();
        let fail = pyo3::types::PyCFunction::new_closure(
            py,
            Some(c"flatten"),
            None,
            move |_args, _kw| -> PyResult<()> {
                Err(PyAttributeError::new_err(format!(
                    "'{tname}' object has no attribute 'tokens'"
                )))
            },
        )?;
        let objs = PyList::new(py, [0])?;
        return builtins.getattr("map")?.call1((fail, objs));
    };
    let ids = h.tree().flatten(h.id);
    list_iter(py, h.ats(py, &ids)?)
}

fn group_handle(slf: &Bound<'_, PyAny>) -> PyResult<H> {
    let h = H::of(slf, "tokens")?;
    if h.tree().node(h.id).kind == NodeKind::Token {
        return Err(PyAttributeError::new_err(format!(
            "'{}' object has no attribute 'tokens'",
            slf.get_type()
                .name()
                .map(|n| n.to_string())
                .unwrap_or_default()
        )));
    }
    Ok(h)
}

#[pyfunction]
#[pyo3(name = "get_sublists")]
fn tokenlist_get_sublists<'py>(slf: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    let py = slf.py();
    match group_handle(slf) {
        Ok(h) => {
            let ids = h.tree().sublists(h.id);
            list_iter(py, h.ats(py, &ids)?)
        }
        Err(e) => {
            let fail = pyo3::types::PyCFunction::new_closure(
                py,
                Some(c"get_sublists"),
                None,
                move |_args, _kw| -> PyResult<()> { Python::attach(|py| Err(e.clone_ref(py))) },
            )?;
            let objs = PyList::new(py, [0])?;
            py.import("builtins")?.getattr("map")?.call1((fail, objs))
        }
    }
}

#[pyfunction]
#[pyo3(name = "get_cases", signature = (slf, skip_ws=None))]
fn case_get_cases<'py>(
    slf: &Bound<'py, PyAny>,
    skip_ws: Option<&Bound<'py, PyAny>>,
) -> PyResult<Bound<'py, PyAny>> {
    let py = slf.py();
    let h = group_handle(slf)?;
    let ws = truthy(skip_ws, false)?;
    let cases = h.tree().case_cases(h.id, ws);
    let mut out = Vec::new();
    for (cond, val) in cases {
        let c = match cond {
            Some(c) => PyList::new(py, h.ats(py, &c)?)?.into_any(),
            None => py.None().into_bound(py),
        };
        let v = PyList::new(py, h.ats(py, &val)?)?.into_any();
        out.push(PyTuple::new(py, [c, v])?.into_any());
    }
    Ok(PyList::new(py, out)?.into_any())
}

#[pyfunction]
fn alias_get_real_name<'py>(slf: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    // The original's first statement iterates `self.tokens`.
    slf.getattr("tokens")?;
    let h = H::of(slf, "tokens")?;
    let r = h.tree().mixin_real_name(h.id);
    opt_str(slf.py(), first_name_err(r)?)
}

#[pyfunction]
fn alias_get_alias<'py>(slf: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    // The original's first statement calls `self.token_next_by`.
    slf.getattr("token_next_by")?;
    let h = H::of(slf, "tokens")?;
    let r = h.tree().mixin_alias(h.id);
    opt_str(slf.py(), first_name_err(r)?)
}

#[pyfunction]
fn tl_has_alias(slf: &Bound<'_, PyAny>) -> PyResult<bool> {
    Ok(!slf.call_method0("get_alias")?.is_none())
}

#[pyfunction]
fn tl_get_alias<'py>(slf: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    Ok(slf.py().None().into_bound(slf.py()))
}

#[pyfunction]
fn tl_get_real_name<'py>(slf: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    Ok(slf.py().None().into_bound(slf.py()))
}

#[pyfunction]
fn tl_get_name<'py>(slf: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    let alias = slf.call_method0("get_alias")?;
    if alias.is_truthy()? {
        return Ok(alias);
    }
    slf.call_method0("get_real_name")
}

#[pyfunction]
fn ident_get_ordering<'py>(slf: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    let py = slf.py();
    let kw = PyDict::new(py);
    kw.set_item("t", pytokens::to_py(py, ct::KEYWORD_ORDER)?)?;
    let r = slf.call_method("token_next_by", (), Some(&kw))?;
    let tok = r.get_item(1)?;
    if tok.is_truthy()? {
        tok.getattr("normalized")
    } else {
        Ok(py.None().into_bound(py))
    }
}

#[pyfunction]
fn ident_is_wildcard(slf: &Bound<'_, PyAny>) -> PyResult<bool> {
    let py = slf.py();
    let kw = PyDict::new(py);
    kw.set_item("t", pytokens::to_py(py, ct::WILDCARD)?)?;
    let r = slf.call_method("token_next_by", (), Some(&kw))?;
    let tok = r.get_item(1)?;
    Ok(!tok.is_none())
}

#[pyfunction]
fn ident_get_typecast<'py>(slf: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    let py = slf.py();
    let kw = PyDict::new(py);
    let m = PyTuple::new(
        py,
        [pytokens::to_py(py, ct::PUNCTUATION)?, py_string(py, "::")?],
    )?;
    kw.set_item("m", m)?;
    let r = slf.call_method("token_next_by", (), Some(&kw))?;
    let midx = r.get_item(0)?;
    let kw2 = PyDict::new(py);
    kw2.set_item("skip_ws", false)?;
    let r2 = slf.call_method("token_next", (midx,), Some(&kw2))?;
    let next = r2.get_item(1)?;
    if next.is_truthy()? {
        next.getattr("value")
    } else {
        Ok(py.None().into_bound(py))
    }
}

/// `TokenList.get_token_at_offset` for any `self` (a plain `Token` flattens to itself).
#[pyfunction]
#[pyo3(name = "get_token_at_offset")]
fn tokenlist_get_token_at_offset<'py>(
    slf: &Bound<'py, PyAny>,
    offset: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyAny>> {
    use pyo3::basic::CompareOp;
    let py = slf.py();
    let mut idx = 0usize;
    for token in slf.call_method0("flatten")?.try_iter()? {
        let token = token?;
        let end = idx + token.getattr("value")?.len()?;
        let idx_obj = idx.into_pyobject(py)?;
        if idx_obj.rich_compare(offset, CompareOp::Le)?.is_truthy()?
            && offset
                .rich_compare(end.into_pyobject(py)?, CompareOp::Lt)?
                .is_truthy()?
        {
            return Ok(token);
        }
        idx = end;
    }
    Ok(py.None().into_bound(py))
}

/// Descriptor giving a free function method-like binding for any `self`.
#[pyclass(name = "_function", frozen)]
struct AnySelfMethod {
    func: Py<PyAny>,
}

#[pymethods]
impl AnySelfMethod {
    fn __get__<'py>(
        &self,
        py: Python<'py>,
        obj: &Bound<'py, PyAny>,
        _owner: Option<&Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, PyAny>> {
        if obj.is_none() {
            return Ok(self.func.bind(py).clone());
        }
        let func = self.func.clone_ref(py);
        let target = obj.clone().unbind();
        let bound = pyo3::types::PyCFunction::new_closure(
            py,
            Some(c"flatten"),
            None,
            move |args, kw| -> PyResult<Py<PyAny>> {
                let py = args.py();
                let mut all = vec![target.bind(py).clone()];
                all.extend(args.iter());
                let tup = PyTuple::new(py, all)?;
                Ok(func.bind(py).call(tup, kw)?.unbind())
            },
        )?;
        Ok(bound.into_any())
    }
}

/// Descriptor for `TokenList` methods: unbound calls on a plain `Token` fail
/// like the original (missing attribute) instead of a descriptor `TypeError`.
#[pyclass(name = "_guard", frozen)]
struct GuardMethod {
    orig: Py<PyAny>,
    attr: &'static str,
    name: &'static str,
    owner: Py<PyAny>,
}

#[pymethods]
impl GuardMethod {
    fn __get__<'py>(
        &self,
        py: Python<'py>,
        obj: &Bound<'py, PyAny>,
        owner: Option<&Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let orig = self.orig.bind(py);
        if !obj.is_none() {
            let ty = match owner {
                Some(o) => o.clone(),
                None => obj.get_type().into_any(),
            };
            return orig.call_method1("__get__", (obj, ty));
        }
        let o = match owner {
            Some(o) => o.clone(),
            None => self.owner.bind(py).clone(),
        };
        let inner = orig.call_method1("__get__", (py.None(), o))?.unbind();
        let owner = self.owner.clone_ref(py);
        let attr = self.attr;
        let name = self.name;
        let f = pyo3::types::PyCFunction::new_closure(
            py,
            Some(c"method"),
            None,
            move |args, kw| -> PyResult<Py<PyAny>> {
                let py = args.py();
                if let Ok(first) = args.get_item(0) {
                    if !first.is_instance(owner.bind(py))? {
                        // Early exits of the original that happen before `self` is used.
                        let (pos, kwname) = match name {
                            "token_next" => (1, "idx"),
                            "_token_matching" => (2, "start"),
                            "token_next_by" => (4, "idx"),
                            _ => (usize::MAX, ""),
                        };
                        let arg_none = if pos == usize::MAX {
                            false
                        } else if let Ok(v) = args.get_item(pos) {
                            v.is_none()
                        } else if let Some(v) = kw.and_then(|k| k.get_item(kwname).ok().flatten()) {
                            v.is_none()
                        } else {
                            false
                        };
                        if arg_none {
                            match name {
                                "token_next" => {
                                    return Ok(PyTuple::new(py, [py.None(), py.None()])?
                                        .into_any()
                                        .unbind())
                                }
                                "_token_matching" => return Ok(py.None()),
                                _ => {
                                    return Err(PyTypeError::new_err(
                                        "unsupported operand type(s) for +=: 'NoneType' and 'int'",
                                    ))
                                }
                            }
                        }
                        let get = |pos: usize, kwn: &str| -> Option<Bound<'_, PyAny>> {
                            args.get_item(pos)
                                .ok()
                                .or_else(|| kw.and_then(|k| k.get_item(kwn).ok().flatten()))
                        };
                        if name == "token_next_by" {
                            // `idx += 1`, then the `self._token_matching` lookup.
                            if let Some(v) = get(4, "idx") {
                                inc_one(&v)?;
                            }
                        }
                        if name == "_token_matching" {
                            let rev = match get(4, "reverse") {
                                Some(r) => r.is_truthy()?,
                                None => false,
                            };
                            let end = get(3, "end").filter(|e| !e.is_none());
                            if rev {
                                if end.is_some() {
                                    return Err(pyo3::exceptions::PyAssertionError::new_err(""));
                                }
                                if let Some(s) = get(2, "start") {
                                    s.sub(2)?;
                                }
                            } else if let (Some(e), Some(s)) = (end, get(2, "start")) {
                                py.import("builtins")?.getattr("range")?.call1((s, e))?;
                            }
                        }
                        if name == "token_next" {
                            // `idx += 1` runs before the original touches `self`.
                            let v = match args.get_item(1) {
                                Ok(v) => Some(v),
                                Err(_) => kw.and_then(|k| k.get_item("idx").ok().flatten()),
                            };
                            if let Some(v) = v {
                                inc_one(&v)?;
                            }
                        }
                        first.getattr(attr)?;
                    }
                }
                Ok(inner.bind(py).call(args, kw)?.unbind())
            },
        )?;
        Ok(f.into_any())
    }
}

/// Generator that raises its error on the first `next`.
#[pyclass(name = "generator", module = "builtins")]
struct ErrIter {
    err: Mutex<Option<PyErr>>,
}

#[pymethods]
impl ErrIter {
    #[getter]
    fn __class__<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        crate::utils::generator_type(py)
    }

    fn __iter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> {
        slf
    }

    fn __next__(&self) -> PyResult<Option<Py<PyAny>>> {
        match lock(&self.err).take() {
            Some(e) => Err(e),
            None => Ok(None),
        }
    }
}

/// Generator-like wrapper over a list iterator (the original's methods are generators).
#[pyclass(name = "generator", module = "builtins")]
struct ListGen {
    it: Py<PyAny>,
}

#[pymethods]
impl ListGen {
    #[getter]
    fn __class__<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        crate::utils::generator_type(py)
    }

    fn __iter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> {
        slf
    }

    fn __next__(&self, py: Python<'_>) -> PyResult<Option<Py<PyAny>>> {
        match self.it.bind(py).call_method0("__next__") {
            Ok(v) => Ok(Some(v.unbind())),
            Err(e) if e.is_instance_of::<pyo3::exceptions::PyStopIteration>(py) => Ok(None),
            Err(e) => Err(e),
        }
    }
}

fn list_iter<'py>(py: Python<'py>, items: Vec<Bound<'py, PyAny>>) -> PyResult<Bound<'py, PyAny>> {
    let it = PyList::new(py, items)?.call_method0("__iter__")?.unbind();
    Ok(Bound::new(py, ListGen { it })?.into_any())
}

/// Copy `obj`'s subtree into the tree of `dest` unless it already lives there.
fn adopt(py: Python<'_>, dest: &H, obj: &Bound<'_, PyAny>, attr: &str) -> PyResult<NodeId> {
    let src = H::of(obj, attr)?;
    if src.shared.same(&dest.shared) {
        return Ok(src.id);
    }
    let map = {
        let st = lock(&src.shared.tree);
        let mut dt = lock(&dest.shared.tree);
        dt.import_subtree(&st, src.id)
    };
    let mut sh = lock(&src.shared.handles);
    let mut dh = lock(&dest.shared.handles);
    for &(old, new) in &map {
        if let Some(w) = sh.remove(&old) {
            let live = w.bind(py).call0()?;
            if let Some(t) = as_token(&live) {
                *lock(&t.get().loc) = Some(Loc {
                    shared: dest.shared.clone(),
                    id: new,
                });
                let mut sp = lock(&src.shared.pinned);
                if let Some(pos) = sp.iter().position(|p| p.as_ptr() == live.as_ptr()) {
                    let p = sp.remove(pos);
                    lock(&dest.shared.pinned).push(p);
                }
                dh.insert(new, w);
            }
        }
    }
    Ok(map.first().map_or(src.id, |&(_, n)| n))
}

fn builtin_kind(py: Python<'_>, cls: &Bound<'_, PyAny>) -> Option<NodeKind> {
    CLASSES
        .get(py)?
        .iter()
        .find(|(c, _)| c.bind(py).is(cls))
        .map(|(_, k)| *k)
}

static REBUILD: PyOnceLock<Py<PyAny>> = PyOnceLock::new();
static CLASSES: PyOnceLock<Vec<(Py<PyAny>, NodeKind)>> = PyOnceLock::new();

// ---------------------------------------------------------------------------------------
// Token

fn is_py_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

fn collapse_ws(s: &str) -> String {
    let mut out = String::new();
    let mut in_ws = false;
    for c in s.chars() {
        if is_py_space(c) {
            if !in_ws {
                out.push(' ');
            }
            in_ws = true;
        } else {
            out.push(c);
            in_ws = false;
        }
    }
    out
}

fn init_leaf(
    slf: &Bound<'_, PyAny>,
    ttype: &Bound<'_, PyAny>,
    value: &Bound<'_, PyAny>,
) -> PyResult<()> {
    let tok = as_token(slf).ok_or_else(|| PyTypeError::new_err("not a Token"))?;
    let value = rust_string(value)?;
    let mut tree = Tree::new();
    let id = tree.new_leaf(ttype_to_core(ttype), &value);
    let shared = Sh::new(slf.py(), tree)?;
    *lock(&tok.get().loc) = Some(Loc {
        shared: shared.clone(),
        id,
    });
    register(slf.py(), &shared, id, slf)
}

#[pymethods]
impl PyToken {
    fn __getattr__(slf: &Bound<'_, Self>, name: &str) -> PyResult<Py<PyAny>> {
        let py = slf.py();
        let cls = slf.get_type().getattr("__name__")?;
        let err = pyo3::exceptions::PyAttributeError::new_err(format!(
            "'{}' object has no attribute '{}'",
            cls, name
        ));
        let val = err.value(py);
        val.setattr("name", name)?;
        val.setattr("obj", slf)?;
        Err(err)
    }

    fn __traverse__(&self, visit: pyo3::PyVisit<'_>) -> Result<(), pyo3::PyTraverseError> {
        if let Ok(g) = self.loc.try_lock() {
            if let Some(l) = g.as_ref() {
                visit.call(&l.shared.0)?;
            }
        }
        Ok(())
    }

    #[new]
    #[pyo3(signature = (*_args, **_kwargs))]
    fn new(_args: &Bound<'_, PyTuple>, _kwargs: Option<&Bound<'_, PyDict>>) -> Self {
        Self {
            loc: Mutex::new(None),
            pending: Mutex::new(None),
            kind: NodeKind::Token,
        }
    }

    fn __init__(
        slf: &Bound<'_, Self>,
        ttype: &Bound<'_, PyAny>,
        value: &Bound<'_, PyAny>,
    ) -> PyResult<()> {
        init_leaf(slf.as_any(), ttype, value)
    }

    fn __str__<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyAny>> {
        let pending = lock(&slf.get().pending)
            .as_ref()
            .map(|p| p.clone_ref(slf.py()));
        if let Some(it) = pending {
            // Reading consumes the lazily assigned iterator, as in Python; `tokens` stays
            // that (now exhausted) iterator.
            let mut out = String::new();
            if let Some(loc) = lock(&slf.get().loc).clone() {
                lock(&loc.shared.drained).insert(loc.id);
            }
            for item in it.bind(slf.py()).try_iter()? {
                out.push_str(&rust_string(&item?.str()?.into_any())?);
            }
            return py_string(slf.py(), &out);
        }
        let h = H::of(slf.as_any(), "value")?;
        let s = h.tree().text(h.id);
        py_string(slf.py(), &s)
    }

    fn __repr__<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyAny>> {
        let any = slf.as_any();
        // The value is read first: it is the read that consumes a lazily assigned
        // `tokens` iterator, which the class-name lookup must not drain.
        let value = rust_string(&any.call_method0("_get_repr_value")?)?;
        let cls = rust_string(&any.call_method0("_get_repr_name")?)?;
        let q = if value.starts_with('\'') && value.ends_with('\'') {
            '"'
        } else {
            '\''
        };
        let text = format!("<{cls} {q}{value}{q} at 0x{:2X}>", slf.as_ptr() as usize);
        py_string(slf.py(), &text)
    }

    fn _get_repr_name<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyAny>> {
        let h = H::of(slf.as_any(), "ttype")?;
        if slf.get().kind.is_group() {
            return Ok(slf.get_type().name()?.into_any());
        }
        let tt = h.tree_raw().node(h.id).ttype;
        let name = match tt {
            None => "None".to_string(),
            Some(t) => t
                .path()
                .last()
                .map_or("Token".to_string(), |s| (*s).to_string()),
        };
        py_string(slf.py(), &name)
    }

    fn _get_repr_value<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyAny>> {
        let raw = rust_string(slf.as_any())?;
        let raw = if raw.chars().count() > 7 {
            let head: String = raw.chars().take(6).collect();
            format!("{head}...")
        } else {
            raw
        };
        py_string(slf.py(), &collapse_ws(&raw))
    }

    fn flatten<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyAny>> {
        list_iter(slf.py(), vec![slf.clone().into_any()])
    }

    #[pyo3(name = "match", signature = (ttype, values, regex=None))]
    fn match_(
        slf: &Bound<'_, Self>,
        ttype: &Bound<'_, PyAny>,
        values: &Bound<'_, PyAny>,
        regex: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<bool> {
        match_impl(slf.as_any(), ttype, values, truthy(regex, false)?)
    }

    fn within(slf: &Bound<'_, Self>, group_cls: &Bound<'_, PyAny>) -> PyResult<bool> {
        let py = slf.py();
        let mut cur = parent_of(py, slf.as_any())?;
        while let Some(p) = cur {
            if p.is_instance(group_cls)? {
                return Ok(true);
            }
            cur = parent_of(py, &p)?;
        }
        Ok(false)
    }

    fn is_child_of(slf: &Bound<'_, Self>, other: &Bound<'_, PyAny>) -> PyResult<bool> {
        let py = slf.py();
        match parent_of(py, slf.as_any())? {
            Some(p) => p.eq(other),
            None => py.None().into_bound(py).eq(other),
        }
    }

    fn has_ancestor(slf: &Bound<'_, Self>, other: &Bound<'_, PyAny>) -> PyResult<bool> {
        let py = slf.py();
        let mut cur = parent_of(py, slf.as_any())?;
        while let Some(p) = cur {
            if p.eq(other)? {
                return Ok(true);
            }
            cur = parent_of(py, &p)?;
        }
        Ok(false)
    }

    #[getter]
    fn value<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyAny>> {
        let h = H::of(slf.as_any(), "value")?;
        let v = h.tree_raw().node(h.id).value.clone();
        py_string(slf.py(), &v)
    }

    #[setter]
    fn set_value(slf: &Bound<'_, Self>, value: &Bound<'_, PyAny>) -> PyResult<()> {
        let h = H::of(slf.as_any(), "value")?;
        let v = chars_of(
            value
                .cast::<pyo3::types::PyString>()
                .map_err(|_| PyTypeError::new_err("value must be str"))?,
        )?;
        h.tree_raw().node_mut(h.id).value = v.into_iter().collect();
        Ok(())
    }

    #[getter]
    fn normalized<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyAny>> {
        let h = H::of(slf.as_any(), "normalized")?;
        let v = h.tree_raw().node(h.id).normalized.clone();
        py_string(slf.py(), &v)
    }

    #[setter]
    fn set_normalized(slf: &Bound<'_, Self>, value: &Bound<'_, PyAny>) -> PyResult<()> {
        let h = H::of(slf.as_any(), "normalized")?;
        let v = chars_of(
            value
                .cast::<pyo3::types::PyString>()
                .map_err(|_| PyTypeError::new_err("normalized must be str"))?,
        )?;
        h.tree_raw().node_mut(h.id).normalized = v.into_iter().collect();
        Ok(())
    }

    #[getter]
    fn ttype<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyAny>> {
        let h = H::of(slf.as_any(), "ttype")?;
        let t = h.tree_raw().node(h.id).ttype;
        ttype_to_py(slf.py(), t)
    }

    #[setter]
    fn set_ttype(slf: &Bound<'_, Self>, value: &Bound<'_, PyAny>) -> PyResult<()> {
        let h = H::of(slf.as_any(), "ttype")?;
        h.tree_raw().node_mut(h.id).ttype = ttype_to_core(value);
        Ok(())
    }

    #[getter]
    fn parent<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyAny>> {
        let py = slf.py();
        Ok(parent_of(py, slf.as_any())?.unwrap_or_else(|| py.None().into_bound(py)))
    }

    #[setter]
    fn set_parent(slf: &Bound<'_, Self>, value: &Bound<'_, PyAny>) -> PyResult<()> {
        let py = slf.py();
        let h = H::of(slf.as_any(), "parent")?;
        if value.is_none() {
            h.tree_raw().node_mut(h.id).parent = None;
            return Ok(());
        }
        let p = H::of(value, "tokens")?;
        if p.shared.same(&h.shared) {
            h.tree_raw().node_mut(h.id).parent = Some(p.id);
        } else {
            let new = adopt(py, &p, slf.as_any(), "parent")?;
            p.tree().node_mut(new).parent = Some(p.id);
        }
        Ok(())
    }

    #[getter]
    fn is_group(slf: &Bound<'_, Self>) -> PyResult<bool> {
        let h = H::of(slf.as_any(), "is_group")?;
        let v = h.tree_raw().node(h.id).is_group;
        Ok(v)
    }

    #[setter]
    fn set_is_group(slf: &Bound<'_, Self>, value: &Bound<'_, PyAny>) -> PyResult<()> {
        let h = H::of(slf.as_any(), "is_group")?;
        h.tree_raw().node_mut(h.id).is_group = value.is_truthy()?;
        Ok(())
    }

    #[getter]
    fn is_keyword(slf: &Bound<'_, Self>) -> PyResult<bool> {
        let h = H::of(slf.as_any(), "is_keyword")?;
        let v = h.tree_raw().node(h.id).is_keyword;
        Ok(v)
    }

    #[setter]
    fn set_is_keyword(slf: &Bound<'_, Self>, value: &Bound<'_, PyAny>) -> PyResult<()> {
        let h = H::of(slf.as_any(), "is_keyword")?;
        h.tree_raw().node_mut(h.id).is_keyword = value.is_truthy()?;
        Ok(())
    }

    #[getter]
    fn is_newline(slf: &Bound<'_, Self>) -> PyResult<bool> {
        let h = H::of(slf.as_any(), "is_newline")?;
        let v = h.tree_raw().node(h.id).is_newline;
        Ok(v)
    }

    #[setter]
    fn set_is_newline(slf: &Bound<'_, Self>, value: &Bound<'_, PyAny>) -> PyResult<()> {
        let h = H::of(slf.as_any(), "is_newline")?;
        h.tree_raw().node_mut(h.id).is_newline = value.is_truthy()?;
        Ok(())
    }

    #[getter]
    fn is_whitespace(slf: &Bound<'_, Self>) -> PyResult<bool> {
        let h = H::of(slf.as_any(), "is_whitespace")?;
        let v = h.tree_raw().node(h.id).is_whitespace;
        Ok(v)
    }

    #[setter]
    fn set_is_whitespace(slf: &Bound<'_, Self>, value: &Bound<'_, PyAny>) -> PyResult<()> {
        let h = H::of(slf.as_any(), "is_whitespace")?;
        h.tree_raw().node_mut(h.id).is_whitespace = value.is_truthy()?;
        Ok(())
    }

    fn __copy__<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyAny>> {
        let h = H::of(slf.as_any(), "value")?;
        let (tree, id) = {
            let t = h.tree();
            let mut nt = Tree::new();
            let map = nt.import_subtree(&t, h.id);
            (nt, map.first().map_or(0, |&(_, n)| n))
        };
        clone_object(slf.as_any(), Sh::new(slf.py(), tree)?, id)
    }

    fn __deepcopy__<'py>(
        slf: &Bound<'py, Self>,
        memo: &Bound<'py, PyDict>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let py = slf.py();
        let h = H::of(slf.as_any(), "value")?;
        let key = h.shared.0.as_ptr() as usize;
        let shared = match memo.get_item(key)? {
            Some(any) => H::of(&any, "value")?.shared,
            None => {
                let copy = h.tree().clone();
                let shared = Sh::new(py, copy)?;
                // Keep the copy alive for the rest of this deepcopy via a handle of node 0.
                let anchor = new_object(
                    py,
                    NodeKind::Token,
                    Some(Loc {
                        shared: shared.clone(),
                        id: 0,
                    }),
                )?;
                memo.set_item(key, anchor)?;
                shared
            }
        };
        let n = slf.as_any();
        let out = clone_object(n, shared, h.id)?;
        memo.set_item(n.as_ptr() as usize, &out)?;
        Ok(out)
    }

    fn __reduce__<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyAny>> {
        let py = slf.py();
        let h = H::of(slf.as_any(), "value")?;
        let nodes = {
            let t = h.tree();
            let mut rows = Vec::new();
            for i in 0..t.node_count() {
                let n = t.node(i);
                let tt: Option<Vec<String>> = n
                    .ttype
                    .map(|t| t.path().iter().map(|s| (*s).to_string()).collect());
                rows.push((
                    n.kind.name().to_string(),
                    tt,
                    n.value.clone(),
                    n.normalized.clone(),
                    n.parent,
                    n.children.clone(),
                    [n.is_group, n.is_keyword, n.is_whitespace, n.is_newline],
                ));
            }
            rows
        };
        let rebuild = REBUILD
            .get(py)
            .ok_or_else(|| PyValueError::new_err("sql module not initialised"))?
            .bind(py)
            .clone();
        let args = (slf.get_type(), nodes, h.id);
        Ok(PyTuple::new(py, [rebuild, args.into_pyobject(py)?.into_any()])?.into_any())
    }
}

fn clone_object<'py>(
    like: &Bound<'py, PyAny>,
    shared: Sh,
    id: NodeId,
) -> PyResult<Bound<'py, PyAny>> {
    let py = like.py();
    let cls = like.get_type();
    let obj = cls.call_method1("__new__", (&cls,))?;
    let tok = as_token(&obj).ok_or_else(|| PyTypeError::new_err("not a Token"))?;
    *lock(&tok.get().loc) = Some(Loc {
        shared: shared.clone(),
        id,
    });
    register(py, &shared, id, &obj)?;
    Ok(obj)
}

type Row = (
    String,
    Option<Vec<String>>,
    String,
    String,
    Option<usize>,
    Vec<usize>,
    [bool; 4],
);

#[pyfunction]
fn _rebuild<'py>(
    cls: &Bound<'py, PyAny>,
    nodes: Vec<Row>,
    id: usize,
) -> PyResult<Bound<'py, PyAny>> {
    let mut tree = Tree::new();
    for (kind, tt, value, normalized, parent, children, flags) in nodes {
        let k = NodeKind::ALL
            .iter()
            .copied()
            .find(|k| k.name() == kind)
            .ok_or_else(|| PyValueError::new_err("bad kind"))?;
        let nid = if k.is_group() {
            tree.new_group(k, Vec::new())
        } else {
            tree.new_leaf(tt.clone().map(intern), "")
        };
        let n = tree.node_mut(nid);
        n.ttype = tt.map(intern);
        n.value = value;
        n.normalized = normalized;
        n.parent = parent;
        n.children = children;
        n.is_group = flags[0];
        n.is_keyword = flags[1];
        n.is_whitespace = flags[2];
        n.is_newline = flags[3];
    }
    if id >= tree.node_count() {
        return Err(PyValueError::new_err("bad node id"));
    }
    let obj = cls.call_method1("__new__", (cls,))?;
    let tok = as_token(&obj).ok_or_else(|| PyTypeError::new_err("not a Token"))?;
    let shared = Sh::new(cls.py(), tree)?;
    *lock(&tok.get().loc) = Some(Loc {
        shared: shared.clone(),
        id,
    });
    register(cls.py(), &shared, id, &obj)?;
    Ok(obj)
}

fn parent_of<'py>(py: Python<'py>, obj: &Bound<'py, PyAny>) -> PyResult<Option<Bound<'py, PyAny>>> {
    let h = H::of(obj, "parent")?;
    let p = h.tree().node(h.id).parent;
    p.map(|p| h.at(py, p)).transpose()
}

/// A stand-in for `re.error` (the original's exception type for invalid patterns).
fn re_error(py: Python<'_>, msg: &str, pattern: &str) -> PyErr {
    static CLASS: PyOnceLock<Py<PyAny>> = PyOnceLock::new();
    let make = || -> PyResult<Py<PyAny>> {
        let ns = PyDict::new(py);
        ns.set_item("__module__", "re")?;
        let bases = PyTuple::new(py, [py.get_type::<pyo3::exceptions::PyException>()])?;
        Ok(py
            .import("builtins")?
            .getattr("type")?
            .call1(("error", bases, ns))?
            .unbind())
    };
    let cls = match CLASS.get_or_try_init(py, make) {
        Ok(c) => c.bind(py).clone(),
        Err(e) => return e,
    };
    // `msg` reads "<text> at position <n>"; mirror `re.error.__init__`.
    let (text, pos) = match msg.rsplit_once(" at position ") {
        Some((t, p)) => (t, p.parse::<usize>().ok()),
        None => (msg, None),
    };
    let build = || -> PyResult<PyErr> {
        let chars: Vec<char> = pattern.chars().collect();
        let mut full = text.to_string();
        let mut lineno_colno = None;
        if let Some(p) = pos {
            full = format!("{text} at position {p}");
            let head = &chars[..p.min(chars.len())];
            let lineno = head.iter().filter(|&&c| c == '\n').count() + 1;
            let colno = match head.iter().rposition(|&c| c == '\n') {
                Some(i) => p - i,
                None => p + 1,
            };
            if chars.contains(&'\n') {
                full = format!("{full} (line {lineno}, column {colno})");
            }
            lineno_colno = Some((lineno, colno));
        }
        let exc = cls.call1((py_string(py, &full)?,))?;
        exc.setattr("msg", py_string(py, text)?)?;
        exc.setattr("pattern", py_string(py, pattern)?)?;
        exc.setattr("pos", pos)?;
        match lineno_colno {
            Some((l, c)) => {
                exc.setattr("lineno", l)?;
                exc.setattr("colno", c)?;
            }
            None => {
                exc.setattr("lineno", py.None())?;
                exc.setattr("colno", py.None())?;
            }
        }
        Ok(PyErr::from_value(exc))
    };
    build().unwrap_or_else(|e| e)
}

fn match_impl(
    slf: &Bound<'_, PyAny>,
    ttype: &Bound<'_, PyAny>,
    values: &Bound<'_, PyAny>,
    regex: bool,
) -> PyResult<bool> {
    let py = slf.py();
    let h = H::of(slf, "ttype")?;
    let (node_tt, is_kw, normalized) = {
        let t = h.tree();
        let n = t.node(h.id);
        (n.ttype, n.is_keyword, n.normalized.clone())
    };
    let matched = match (node_tt, ttype.is_none()) {
        (None, true) => true,
        (Some(a), false) => ttype_to_core(ttype) == Some(a) && pytokens::is_token_type(ttype)?,
        _ => false,
    };
    if !matched || values.is_none() {
        return Ok(matched);
    }
    let single;
    let values = if values.is_instance_of::<pyo3::types::PyString>() {
        single = PyTuple::new(py, [values])?;
        single.as_any()
    } else {
        values
    };
    let it = values.try_iter()?;
    if regex {
        for v in it {
            let v = v?;
            let s = v.cast::<pyo3::types::PyString>().map_err(|_| {
                PyTypeError::new_err("first argument must be string or compiled pattern")
            })?;
            let pattern: String = chars_of(s)?.into_iter().collect();
            let re = sqlparse_port_core::pyregex::compile_with(&pattern, is_kw).map_err(|m| {
                re_error(
                    py,
                    &core::python_regex_error(&pattern).unwrap_or(m),
                    &pattern,
                )
            })?;
            if re.is_match(&normalized).unwrap_or(false) {
                return Ok(true);
            }
        }
        return Ok(false);
    }
    let target = py_string(py, &normalized)?;
    for v in it {
        let mut v = v?;
        if is_kw {
            v = v.call_method0("upper")?;
        }
        if v.is(&target) || v.eq(&target)? {
            return Ok(true);
        }
    }
    Ok(false)
}

// ---------------------------------------------------------------------------------------
// Live `tokens` lists

/// A list handed out by `TokenList.tokens`, reconciled with the tree on every access.
pub(crate) struct Live {
    id: NodeId,
    list: Py<PyList>,
    snap: Vec<NodeId>,
    /// Items of the list as of the last reconcile (kept alive so pointer equality is sound).
    objs: Vec<Py<PyAny>>,
}

fn list_ids(shared: &Sh, list: &Bound<'_, PyList>) -> Option<Vec<NodeId>> {
    let mut out = Vec::with_capacity(list.len());
    for item in list.iter() {
        let tok = as_token(&item)?;
        let loc = lock(&tok.get().loc).clone()?;
        if !loc.shared.same(shared) {
            return None;
        }
        out.push(loc.id);
    }
    Some(out)
}

fn refresh_list(py: Python<'_>, h: &H, list: &Bound<'_, PyList>) -> PyResult<Vec<NodeId>> {
    let ids = h.tree_raw().node(h.id).children.clone();
    let items = h.ats(py, &ids)?;
    list.set_slice(0, list.len(), PyList::new(py, items)?.as_any())?;
    Ok(ids)
}

impl Shared {
    /// Bring the live `tokens` lists and the tree in line (the list wins when both changed).
    fn reconcile(shared: &Sh) {
        if shared.reconciling.swap(true, Ordering::SeqCst) {
            return;
        }
        Python::attach(|py| {
            let entries = std::mem::take(&mut *lock(&shared.lives));
            let mut keep = Vec::new();
            for mut e in entries {
                let list = e.list.bind(py).clone();
                let h = H {
                    shared: shared.clone(),
                    id: e.id,
                };
                let unchanged = list.len() == e.objs.len()
                    && list
                        .iter()
                        .zip(e.objs.iter())
                        .all(|(a, b)| a.as_ptr() == b.as_ptr())
                    && h.tree_raw().node(h.id).children == e.snap;
                if unchanged {
                    #[allow(deprecated, reason = "no safe replacement for reading the refcount")]
                    let shared_with_caller = list.get_refcnt() > 2;
                    if shared_with_caller {
                        keep.push(e);
                    }
                    continue;
                }
                let ids = list_ids(shared, &list);
                let tree_ids = h.tree_raw().node(h.id).children.clone();
                let result = if ids.as_ref() == Some(&e.snap) {
                    if tree_ids == e.snap {
                        Ok(())
                    } else {
                        refresh_list(py, &h, &list).map(|n| e.snap = n)
                    }
                } else {
                    let items: Vec<Bound<'_, PyAny>> = list.iter().collect();
                    let mut new_ids = Vec::new();
                    let mut r = Ok(());
                    for it in &items {
                        match adopt(py, &h, it, "value") {
                            Ok(id) => new_ids.push(id),
                            Err(err) => {
                                r = Err(err);
                                break;
                            }
                        }
                    }
                    if r.is_ok() {
                        h.tree_raw().node_mut(h.id).children = new_ids;
                        r = refresh_list(py, &h, &list).map(|n| e.snap = n);
                    }
                    r
                };
                if result.is_err() {
                    e.snap = tree_ids;
                    e.objs = Vec::new();
                } else {
                    e.objs = list.iter().map(Bound::unbind).collect();
                }
                #[allow(deprecated, reason = "no safe replacement for reading the refcount")]
                let shared_with_caller = list.get_refcnt() > 2;
                if shared_with_caller {
                    keep.push(e);
                }
            }
            let mut lives = lock(&shared.lives);
            keep.append(&mut lives);
            *lives = keep;
        });
        shared.reconciling.store(false, Ordering::SeqCst);
    }
}

// ---------------------------------------------------------------------------------------
// TokenList

fn tokens_snapshot<'py>(py: Python<'py>, h: &H) -> PyResult<Vec<Bound<'py, PyAny>>> {
    let ids = h.tree().node(h.id).children.clone();
    h.ats(py, &ids)
}

/// `_token_matching` with Python callbacks. `None` result stands for Python's bare `None`.
fn py_token_matching<'py>(
    py: Python<'py>,
    h: &H,
    funcs: &[Bound<'py, PyAny>],
    start: isize,
    end: Option<isize>,
    reverse: bool,
    negate: bool,
) -> PyResult<Option<(isize, Bound<'py, PyAny>)>> {
    let len = h.tree().node(h.id).children.len();
    for idx in core::scan_indexes(len, start, end, reverse) {
        let child = {
            let t = h.tree();
            let kids = &t.node(h.id).children;
            kids[core::resolve_index(kids.len(), idx).map_err(map_err)?]
        };
        let token = h.at(py, child)?;
        for f in funcs {
            let r = f.call1((&token,))?.is_truthy()?;
            if r != negate {
                return Ok(Some((idx, token)));
            }
        }
    }
    Ok(None)
}

/// Argument operations of `_token_matching` in the original's order, before
/// anything touches `self.tokens` (except `len(self.tokens)` when `end` is None).
fn pre_range(
    slf: &Bound<'_, PyAny>,
    start: &Bound<'_, PyAny>,
    end: Option<&Bound<'_, PyAny>>,
    reverse: bool,
) -> PyResult<(isize, Option<isize>)> {
    if reverse {
        if end.is_some_and(|e| !e.is_none()) {
            return Err(pyo3::exceptions::PyAssertionError::new_err(""));
        }
        start.sub(2)?;
        return Ok((int_arg(start)?, None));
    }
    slf.getattr("_token_matching")?;
    match end {
        Some(e) if !e.is_none() => {
            let s = int_arg(start)?;
            Ok((s, Some(int_arg(e)?)))
        }
        _ => {
            H::of(slf, "tokens")?;
            Ok((int_arg(start)?, None))
        }
    }
}

fn funcs_of<'py>(funcs: &Bound<'py, PyAny>) -> PyResult<Vec<Bound<'py, PyAny>>> {
    if funcs.is_instance_of::<PyList>() || funcs.is_instance_of::<PyTuple>() {
        funcs.try_iter()?.collect()
    } else {
        Ok(vec![funcs.clone()])
    }
}

fn index_of(h: &H, token: &Bound<'_, PyAny>, start: isize) -> PyResult<isize> {
    let found = as_token(token)
        .and_then(|_| H::of(token, "value").ok())
        .filter(|t| t.shared.same(&h.shared))
        .and_then(|t| h.tree().token_index(h.id, t.id, start));
    match found {
        Some(i) => Ok(i),
        None => Err(PyValueError::new_err(format!(
            "{} is not in list",
            token.repr()?
        ))),
    }
}

fn where_index(h: &H, where_: &Bound<'_, PyAny>) -> PyResult<isize> {
    if where_.is_instance_of::<PyInt>() {
        int_arg(where_)
    } else {
        index_of(h, where_, 0)
    }
}

fn imt_args<'a>(i: &'a [NodeKind], m: &'a [MatchSpec<'a>], t: &'a [TokenType]) -> Imt<'a> {
    Imt { i, m, t }
}

fn make_list_init(
    py: Python<'_>,
    slf: &Bound<'_, PyAny>,
    tokens: Option<&Bound<'_, PyAny>>,
) -> PyResult<()> {
    let tok = as_token(slf).ok_or_else(|| PyTypeError::new_err("not a Token"))?;
    let kind = tok.get().kind;
    let items: Vec<Bound<'_, PyAny>> = match tokens {
        Some(t) if t.is_truthy()? => t.try_iter()?.collect::<PyResult<_>>()?,
        _ => Vec::new(),
    };
    let shared = Sh::new(py, Tree::new())?;
    let dest = H {
        shared: shared.clone(),
        id: 0,
    };
    let mut ids = Vec::with_capacity(items.len());
    for item in &items {
        ids.push(adopt(py, &dest, item, "parent")?);
    }
    let id = lock(&shared.tree).new_group(kind, ids);
    *lock(&tok.get().loc) = Some(Loc {
        shared: shared.clone(),
        id,
    });
    register(py, &shared, id, slf)
}

#[pyclass(extends = PyToken, name = "TokenList", subclass, frozen)]
pub struct PyTokenList;

impl PyTokenList {
    fn init(loc: Option<Loc>, kind: NodeKind) -> PyClassInitializer<Self> {
        PyClassInitializer::from(PyToken {
            loc: Mutex::new(loc),
            pending: Mutex::new(None),
            kind,
        })
        .add_subclass(PyTokenList)
    }
}

fn first_name_err<T>(r: Result<T, SqlError>) -> PyResult<T> {
    r.map_err(map_err)
}

#[pymethods]
impl PyTokenList {
    #[new]
    #[pyo3(signature = (*_args, **_kwargs))]
    fn new(
        _args: &Bound<'_, PyTuple>,
        _kwargs: Option<&Bound<'_, PyDict>>,
    ) -> PyClassInitializer<Self> {
        Self::init(None, NodeKind::TokenList)
    }

    #[pyo3(signature = (tokens=None))]
    fn __init__(slf: &Bound<'_, Self>, tokens: Option<&Bound<'_, PyAny>>) -> PyResult<()> {
        make_list_init(slf.py(), slf.as_any(), tokens)
    }

    fn __iter__<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyAny>> {
        let py = slf.py();
        let h = H::of(slf.as_any(), "tokens")?;
        list_iter(py, tokens_snapshot(py, &h)?)
    }

    fn __getitem__<'py>(
        slf: &Bound<'py, Self>,
        item: &Bound<'py, PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let py = slf.py();
        gen_guard(slf.as_any(), Seq::Subscript)?;
        let h = H::of(slf.as_any(), "tokens")?;
        if item.is_instance_of::<PyInt>() {
            let i = int_arg(item)?;
            let id = {
                let t = h.tree();
                let kids = &t.node(h.id).children;
                kids[core::resolve_index(kids.len(), i)
                    .map_err(|_| PyIndexError::new_err("list index out of range"))?]
            };
            return h.at(py, id);
        }
        PyList::new(py, tokens_snapshot(py, &h)?)?
            .into_any()
            .get_item(item)
    }

    #[getter]
    fn tokens<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyAny>> {
        let py = slf.py();
        if let Some(tok) = as_token(slf.as_any()) {
            if let Some(it) = lock(&tok.get().pending).as_ref() {
                return Ok(it.bind(py).clone());
            }
        }
        let h = H::of(slf.as_any(), "tokens")?;
        let ids = h.tree().node(h.id).children.clone();
        let existing = lock(&h.shared.lives)
            .iter()
            .find(|e| e.id == h.id)
            .map(|e| e.list.clone_ref(py));
        if let Some(list) = existing {
            return Ok(list.into_bound(py).into_any());
        }
        let list = PyList::new(py, h.ats(py, &ids)?)?;
        lock(&h.shared.lives).push(Live {
            id: h.id,
            list: list.clone().unbind(),
            snap: ids,
            objs: list.iter().map(Bound::unbind).collect(),
        });
        Ok(list.into_any())
    }

    #[setter]
    fn set_tokens(slf: &Bound<'_, Self>, value: &Bound<'_, PyAny>) -> PyResult<()> {
        let py = slf.py();
        let h = H::of(slf.as_any(), "tokens")?;
        lock(&h.shared.drained).remove(&h.id);
        if let Some(tok) = as_token(slf.as_any()) {
            *lock(&tok.get().pending) = None;
        }
        let eager = value.is_instance_of::<PyList>() || value.is_instance_of::<PyTuple>();
        // The old list object stays as it was (Python rebinds the attribute).
        drop(h.tree());
        lock(&h.shared.lives).retain(|e| e.id != h.id);
        let items: Vec<Bound<'_, PyAny>> = if eager {
            value.try_iter()?.collect::<PyResult<_>>()?
        } else {
            // Other iterators are not drained by the assignment in Python; the first
            // reader consumes them.
            if let Some(tok) = as_token(slf.as_any()) {
                *lock(&tok.get().pending) = Some(value.clone().unbind());
            }
            h.tree().node_mut(h.id).children = Vec::new();
            return Ok(());
        };
        let mut ids = Vec::new();
        for it in &items {
            ids.push(adopt(py, &h, it, "value")?);
        }
        h.tree().node_mut(h.id).children = ids;
        Ok(())
    }

    #[getter]
    fn _groupable_tokens<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyAny>> {
        let py = slf.py();
        let h = H::of(slf.as_any(), "tokens")?;
        let ids = h.tree().groupable_tokens(h.id).to_vec();
        Ok(PyList::new(py, h.ats(py, &ids)?)?.into_any())
    }

    #[pyo3(signature = (max_depth=None, depth=0, f=None, _pre=""))]
    fn _pprint_tree(
        slf: &Bound<'_, Self>,
        max_depth: Option<&Bound<'_, PyAny>>,
        depth: i64,
        f: Option<&Bound<'_, PyAny>>,
        _pre: &str,
    ) -> PyResult<()> {
        let py = slf.py();
        // `len(self.tokens)` comes first: it fails while `tokens` holds an iterator.
        let live = slf.getattr("tokens")?;
        if live.len().is_err() {
            return Err(PyTypeError::new_err(format!(
                "object of type '{}' has no len()",
                live.get_type().name()?
            )));
        }
        let h = H::of(slf.as_any(), "tokens")?;
        let tokens = tokens_snapshot(py, &h)?;
        let count = tokens.len();
        let print = py.import("builtins")?.getattr("print")?;
        for (idx, token) in tokens.iter().enumerate() {
            let cls = rust_string(&token.call_method0("_get_repr_name")?)?;
            let value = rust_string(&token.call_method0("_get_repr_value")?)?;
            let last = idx + 1 == count;
            let pre = if last { "`- " } else { "|- " };
            let q = if value.starts_with('\'') && value.ends_with('\'') {
                '"'
            } else {
                '\''
            };
            let line = py_string(py, &format!("{_pre}{pre}{idx} {cls} {q}{value}{q}"))?;
            let kw = PyDict::new(py);
            kw.set_item("file", f)?;
            print.call((line,), Some(&kw))?;
            if token.getattr("is_group")?.is_truthy()?
                && match max_depth {
                    None => true,
                    Some(m) if m.is_none() => true,
                    Some(m) => depth.into_pyobject(py)?.lt(m)?,
                }
            {
                let parent_pre = if last { "   " } else { "|  " };
                token.call_method1(
                    "_pprint_tree",
                    (max_depth, depth + 1, f, format!("{_pre}{parent_pre}")),
                )?;
            }
        }
        Ok(())
    }

    #[pyo3(signature = (funcs, start=None, end=None, reverse=None))]
    fn _token_matching<'py>(
        slf: &Bound<'py, Self>,
        funcs: &Bound<'py, PyAny>,
        start: Option<&Bound<'py, PyAny>>,
        end: Option<&Bound<'py, PyAny>>,
        reverse: Option<&Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let py = slf.py();
        let reverse = truthy(reverse, false)?;
        let start = match start {
            Some(s) if s.is_none() => return Ok(py.None().into_bound(py)),
            Some(s) => s.clone(),
            None => 0i64.into_pyobject(py)?.into_any(),
        };
        let fs = funcs_of(funcs)?;
        let (start, end) = pre_range(slf.as_any(), &start, end, reverse)?;
        let h = H::of(slf.as_any(), "tokens")?;
        let r = py_token_matching(py, &h, &fs, start, end, reverse, false)?;
        tuple_of(py, r)
    }

    #[pyo3(signature = (skip_ws=Dflt::Absent, skip_cm=None))]
    fn token_first<'py>(
        slf: &Bound<'py, Self>,
        skip_ws: Dflt,
        skip_cm: Option<&Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let py = slf.py();
        gen_guard(slf.as_any(), Seq::Len)?;
        let h = H::of(slf.as_any(), "tokens")?;
        let (ws, cm) = (truthy_d(py, &skip_ws, true)?, truthy(skip_cm, false)?);
        let r = h.tree().token_first(h.id, ws, cm);
        opt_obj(&h, py, r)
    }

    #[pyo3(signature = (i=None, m=None, t=None, idx=Dflt::Absent, end=None))]
    fn token_next_by<'py>(
        slf: &Bound<'py, Self>,
        i: Option<&Bound<'py, PyAny>>,
        m: Option<&Bound<'py, PyAny>>,
        t: Option<&Bound<'py, PyAny>>,
        idx: Dflt,
        end: Option<&Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let py = slf.py();
        let idx = match idx {
            Dflt::Given(i) => inc_one(i.bind(py))?,
            Dflt::Absent => 0i64.into_pyobject(py)?.into_any(),
        };
        slf.as_any().getattr("_token_matching")?;
        gen_guard(slf.as_any(), Seq::Len)?;
        let (idx, end) = pre_range(slf.as_any(), &idx, end, false)?;
        let h = H::of(slf.as_any(), "tokens")?;
        let len = h.tree().node(h.id).children.len();
        for k in core::scan_indexes(len, idx, end, false) {
            let child = {
                let tr = h.tree();
                let kids = &tr.node(h.id).children;
                kids[core::resolve_index(kids.len(), k).map_err(map_err)?]
            };
            let token = h.at(py, child)?;
            if crate::utils::imt(&token, i, m, t)? {
                return pair(py, &h, Some((k, child)));
            }
        }
        pair(py, &h, None)
    }

    fn token_not_matching<'py>(
        slf: &Bound<'py, Self>,
        funcs: &Bound<'py, PyAny>,
        idx: &Bound<'py, PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let py = slf.py();
        let fs = funcs_of(funcs)?;
        slf.as_any().getattr("_token_matching")?;
        if idx.is_none() {
            return Ok(py.None().into_bound(py));
        }
        gen_guard(slf.as_any(), Seq::Len)?;
        let (start, _) = pre_range(slf.as_any(), idx, None, false)?;
        let h = H::of(slf.as_any(), "tokens")?;
        let r = py_token_matching(py, &h, &fs, start, None, false, true)?;
        tuple_of(py, r)
    }

    fn token_matching<'py>(
        slf: &Bound<'py, Self>,
        funcs: &Bound<'py, PyAny>,
        idx: &Bound<'py, PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let py = slf.py();
        let fs = funcs_of(funcs)?;
        slf.as_any().getattr("_token_matching")?;
        if idx.is_none() {
            return Err(PyTypeError::new_err(
                "'NoneType' object is not subscriptable",
            ));
        }
        gen_guard(slf.as_any(), Seq::Len)?;
        let (start, _) = pre_range(slf.as_any(), idx, None, false)?;
        let h = H::of(slf.as_any(), "tokens")?;
        let r = py_token_matching(py, &h, &fs, start, None, false, false)?;
        Ok(r.map_or_else(|| py.None().into_bound(py), |(_, t)| t))
    }

    #[pyo3(signature = (idx, skip_ws=Dflt::Absent, skip_cm=None))]
    fn token_prev<'py>(
        slf: &Bound<'py, Self>,
        idx: &Bound<'py, PyAny>,
        skip_ws: Dflt,
        skip_cm: Option<&Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, PyAny>> {
        // The original dispatches through self.token_next.
        slf.as_any().getattr("token_next")?;
        token_next_impl(slf.as_any(), idx, skip_ws, skip_cm, true)
    }

    #[pyo3(signature = (idx, skip_ws=Dflt::Absent, skip_cm=None, _reverse=None))]
    fn token_next<'py>(
        slf: &Bound<'py, Self>,
        idx: &Bound<'py, PyAny>,
        skip_ws: Dflt,
        skip_cm: Option<&Bound<'py, PyAny>>,
        _reverse: Option<&Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let rev = truthy(_reverse, false)?;
        token_next_impl(slf.as_any(), idx, skip_ws, skip_cm, rev)
    }

    #[pyo3(signature = (token, start=Dflt::Absent))]
    fn token_index(
        slf: &Bound<'_, Self>,
        token: &Bound<'_, PyAny>,
        start: Dflt,
    ) -> PyResult<isize> {
        gen_guard(slf.as_any(), Seq::Index)?;
        let h = H::of(slf.as_any(), "tokens")?;
        let start = match start {
            Dflt::Absent => 0,
            Dflt::Given(s) => {
                let s = s.bind(slf.py());
                if s.is_instance_of::<PyInt>() {
                    int_arg(s)?
                } else {
                    index_of(&h, s, 0)?
                }
            }
        };
        index_of(&h, token, start)
    }

    #[pyo3(signature = (grp_cls, start, end, include_end=None, extend=None))]
    fn group_tokens<'py>(
        slf: &Bound<'py, Self>,
        grp_cls: &Bound<'py, PyAny>,
        start: &Bound<'py, PyAny>,
        end: &Bound<'py, PyAny>,
        include_end: Option<&Bound<'py, PyAny>>,
        extend: Option<&Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let py = slf.py();
        let h = H::of(slf.as_any(), "tokens")?;
        let start_idx = int_arg(start)?;
        let first = {
            let t = h.tree();
            let kids = &t.node(h.id).children;
            kids[core::resolve_index(kids.len(), start_idx).map_err(map_err)?]
        };
        let include = match include_end {
            Some(o) => int_arg(o)?,
            None => 1,
        };
        let end_i = int_arg(end)?;
        let end_idx = end_i.saturating_add(include);
        let first_obj = h.at(py, first)?;
        let extend_ok = truthy(extend, false)? && first_obj.is_instance(grp_cls)?;
        let kind = builtin_kind(py, grp_cls).filter(|k| *k != NodeKind::Token);
        if extend_ok {
            let kind = kind.unwrap_or(NodeKind::TokenList);
            let g = h
                .tree()
                .group_tokens(h.id, kind, start_idx, end_i, include != 0, true);
            return h.at(py, first_name_err(g)?);
        }
        if let Some(kind) = kind {
            let g = h
                .tree()
                .group_tokens(h.id, kind, start_idx, end_i, include != 0, false);
            return h.at(py, first_name_err(g)?);
        }
        let (lo, hi) = core::slice_bounds(
            h.tree().node(h.id).children.len(),
            Some(start_idx),
            Some(end_idx),
        );
        let sub_ids: Vec<NodeId> = h.tree().node(h.id).children[lo..hi].to_vec();
        let subs = h.ats(py, &sub_ids)?;
        let grp = grp_cls.call1((PyList::new(py, &subs)?,))?;
        let gid = adopt(py, &h, &grp, "parent")?;
        {
            let mut t = h.tree();
            let len = t.node(h.id).children.len();
            let (lo, hi) = core::slice_bounds(len, Some(start_idx), Some(end_idx));
            t.node_mut(h.id).children.splice(lo..hi, [gid]);
            t.node_mut(gid).parent = Some(h.id);
        }
        for s in &subs {
            s.setattr("parent", &grp)?;
        }
        Ok(grp)
    }

    fn insert_before(
        slf: &Bound<'_, Self>,
        where_: &Bound<'_, PyAny>,
        token: &Bound<'_, PyAny>,
    ) -> PyResult<()> {
        let py = slf.py();
        let h = H::of(slf.as_any(), "tokens")?;
        let at = where_index(&h, where_)?;
        let id = adopt(py, &h, token, "parent")?;
        h.tree().insert_at(h.id, at, id);
        Ok(())
    }

    #[pyo3(signature = (where_, token, skip_ws=Dflt::Absent))]
    fn insert_after(
        slf: &Bound<'_, Self>,
        where_: &Bound<'_, PyAny>,
        token: &Bound<'_, PyAny>,
        skip_ws: Dflt,
    ) -> PyResult<()> {
        let py = slf.py();
        let h = H::of(slf.as_any(), "tokens")?;
        let at = where_index(&h, where_)?;
        let ws = truthy_d(py, &skip_ws, true)?;
        let id = adopt(py, &h, token, "parent")?;
        let r = h.tree().insert_after(h.id, at, id, ws);
        first_name_err(r)
    }

    fn get_parent_name<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyAny>> {
        gen_guard(slf.as_any(), Seq::Len)?;
        let h = H::of(slf.as_any(), "tokens")?;
        let r = h.tree().get_parent_name(h.id);
        opt_str(slf.py(), first_name_err(r)?)
    }
}

fn tuple_of<'py>(
    py: Python<'py>,
    r: Option<(isize, Bound<'py, PyAny>)>,
) -> PyResult<Bound<'py, PyAny>> {
    match r {
        Some((i, t)) => Ok(PyTuple::new(py, [i.into_pyobject(py)?.into_any(), t])?.into_any()),
        None => {
            Ok(PyTuple::new(py, [py.None().into_bound(py), py.None().into_bound(py)])?.into_any())
        }
    }
}

fn token_next_impl<'py>(
    slf: &Bound<'py, PyAny>,
    idx: &Bound<'py, PyAny>,
    skip_ws: Dflt,
    skip_cm: Option<&Bound<'py, PyAny>>,
    reverse: bool,
) -> PyResult<Bound<'py, PyAny>> {
    let py = slf.py();
    let idx = if idx.is_none() {
        None
    } else {
        Some(inc_one(idx)?)
    };
    if idx.is_some() {
        gen_guard(slf, Seq::Len)?;
    }
    let idx = match idx {
        None => None,
        Some(v) => {
            if reverse {
                v.sub(2)?;
                Some(int_arg(&v)? - 1)
            } else {
                H::of(slf, "tokens")?;
                Some(int_arg(&v)? - 1)
            }
        }
    };
    let h = H::of(slf, "tokens")?;
    let (ws, cm) = (truthy_d(py, &skip_ws, true)?, truthy(skip_cm, false)?);
    let r = h.tree().token_next(h.id, idx, ws, cm, reverse);
    pair(py, &h, first_name_err(r)?)
}

// ---------------------------------------------------------------------------------------
// Subclasses

macro_rules! group_class {
    ($rs:ident, $name:literal, $kind:expr, $base:ty, [$($mid:expr),*] ; $($methods:tt)*) => {
        #[pyclass(extends = $base, name = $name, subclass, dict, frozen)]
        pub struct $rs;

        impl $rs {
            fn init(loc: Option<Loc>) -> PyClassInitializer<Self> {
                let i = PyClassInitializer::from(PyToken { loc: Mutex::new(loc),
 pending: Mutex::new(None), kind: $kind });
                $( let i = i.add_subclass($mid); )*
                i.add_subclass($rs)
            }
        }

        #[pymethods]
        impl $rs {
            #[new]
            #[pyo3(signature = (*_args, **_kwargs))]
            fn new(_args: &Bound<'_, PyTuple>, _kwargs: Option<&Bound<'_, PyDict>>) -> PyClassInitializer<Self> {
                Self::init(None)
            }
            $($methods)*
        }
    };
}

#[pyclass(extends = PyTokenList, name = "_NameAlias", subclass, dict, frozen)]
pub struct PyNameAlias;

impl PyNameAlias {
    fn init(loc: Option<Loc>, kind: NodeKind) -> PyClassInitializer<Self> {
        PyClassInitializer::from(PyToken {
            loc: Mutex::new(loc),
            pending: Mutex::new(None),
            kind,
        })
        .add_subclass(PyTokenList)
        .add_subclass(PyNameAlias)
    }
}

#[pymethods]
impl PyNameAlias {
    #[new]
    #[pyo3(signature = (*_args, **_kwargs))]
    fn new(
        _args: &Bound<'_, PyTuple>,
        _kwargs: Option<&Bound<'_, PyDict>>,
    ) -> PyClassInitializer<Self> {
        Self::init(None, NodeKind::NameAlias)
    }

    fn get_real_name<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyAny>> {
        let h = H::of(slf.as_any(), "tokens")?;
        let r = h.tree().get_real_name(h.id);
        opt_str(slf.py(), first_name_err(r)?)
    }

    fn get_alias<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyAny>> {
        let h = H::of(slf.as_any(), "tokens")?;
        let r = h.tree().get_alias(h.id);
        opt_str(slf.py(), first_name_err(r)?)
    }
}

macro_rules! alias_class {
    ($rs:ident, $name:literal, $kind:expr ; $($methods:tt)*) => {
        #[pyclass(extends = PyTokenList, name = $name, subclass, dict, frozen)]
        pub struct $rs;

        impl $rs {
            fn init(loc: Option<Loc>) -> PyClassInitializer<Self> {
                let i = PyClassInitializer::from(PyToken { loc: Mutex::new(loc),
 pending: Mutex::new(None), kind: $kind })
                    .add_subclass(PyTokenList);
                i.add_subclass($rs)
            }
        }

        #[pymethods]
        impl $rs {
            #[new]
            #[pyo3(signature = (*_args, **_kwargs))]
            fn new(_args: &Bound<'_, PyTuple>, _kwargs: Option<&Bound<'_, PyDict>>) -> PyClassInitializer<Self> {
                Self::init(None)
            }
            $($methods)*
        }
    };
}

fn attr_tuple<'py>(
    py: Python<'py>,
    ttype: TokenType,
    values: &[&str],
) -> PyResult<Bound<'py, PyAny>> {
    let t = pytokens::to_py(py, ttype)?;
    let v: Bound<'py, PyAny> = match values {
        [one] => py_string(py, one)?,
        many => PyTuple::new(py, many.iter().copied())?.into_any(),
    };
    Ok(PyTuple::new(py, [t, v])?.into_any())
}

fn none_tuple<'py>(py: Python<'py>, ttype: TokenType) -> PyResult<Bound<'py, PyAny>> {
    Ok(PyTuple::new(py, [pytokens::to_py(py, ttype)?, py.None().into_bound(py)])?.into_any())
}

group_class!(PyStatement, "Statement", NodeKind::Statement, PyTokenList, [PyTokenList];);

#[pyfunction]
fn statement_get_type<'py>(slf: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    // The original's first statement calls `self.token_first`.
    slf.getattr("token_first")?;
    gen_guard(slf, Seq::Len)?;
    let h = H::of(slf, "tokens")?;
    let s = h.tree().statement_type(h.id);
    py_string(slf.py(), &s)
}

#[pyfunction]
fn identifier_get_array_indices<'py>(slf: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    let py = slf.py();
    // The original is a generator: reading `self.tokens` fails on the first `next`.
    if let Err(err) = slf.getattr("tokens") {
        return Ok(Bound::new(
            py,
            ErrIter {
                err: Mutex::new(Some(err)),
            },
        )?
        .into_any());
    }
    let h = H::of(slf, "tokens")?;
    let groups = h.tree().array_indices(h.id);
    let mut out = Vec::new();
    for g in groups {
        out.push(PyList::new(py, h.ats(py, &g)?)?.into_any());
    }
    list_iter(py, out)
}

alias_class!(PyIdentifier, "Identifier", NodeKind::Identifier;);

group_class!(PyIdentifierList, "IdentifierList", NodeKind::IdentifierList, PyTokenList, [PyTokenList];);

group_class!(PyTypedLiteral, "TypedLiteral", NodeKind::TypedLiteral, PyTokenList, [PyTokenList];
    #[classattr]
    #[allow(non_snake_case, reason = "Python class attribute name")]
    fn M_OPEN(py: Python<'_>) -> PyResult<Bound<'_, PyAny>> {
        let a = none_tuple(py, ct::NAME_BUILTIN)?;
        let b = attr_tuple(py, ct::KEYWORD, &["TIMESTAMP"])?;
        Ok(PyList::new(py, [a, b])?.into_any())
    }
    #[classattr]
    #[allow(non_snake_case, reason = "Python class attribute name")]
    fn M_CLOSE(py: Python<'_>) -> PyResult<Bound<'_, PyAny>> {
        none_tuple(py, ct::STRING_SINGLE)
    }
    #[classattr]
    #[allow(non_snake_case, reason = "Python class attribute name")]
    fn M_EXTEND(py: Python<'_>) -> PyResult<Bound<'_, PyAny>> {
        attr_tuple(py, ct::KEYWORD, &["DAY", "HOUR", "MINUTE", "MONTH", "SECOND", "YEAR"])
    }
);

macro_rules! open_close {
    ($rs:ident, $name:literal, $kind:expr, $open:expr, $close:expr) => {
        group_class!($rs, $name, $kind, PyTokenList, [PyTokenList];
            #[classattr]
            #[allow(non_snake_case, reason = "Python class attribute name")]
            fn M_OPEN(py: Python<'_>) -> PyResult<Bound<'_, PyAny>> {
                let (t, v): (TokenType, &[&str]) = $open;
                attr_tuple(py, t, v)
            }
            #[classattr]
            #[allow(non_snake_case, reason = "Python class attribute name")]
            fn M_CLOSE(py: Python<'_>) -> PyResult<Bound<'_, PyAny>> {
                let (t, v): (TokenType, &[&str]) = $close;
                attr_tuple(py, t, v)
            }
        );
    };
}

open_close!(
    PyParenthesis,
    "Parenthesis",
    NodeKind::Parenthesis,
    (ct::PUNCTUATION, &["("]),
    (ct::PUNCTUATION, &[")"])
);
open_close!(
    PySquareBrackets,
    "SquareBrackets",
    NodeKind::SquareBrackets,
    (ct::PUNCTUATION, &["["]),
    (ct::PUNCTUATION, &["]"])
);
open_close!(
    PyIf,
    "If",
    NodeKind::If,
    (ct::KEYWORD, &["IF"]),
    (ct::KEYWORD, &["END IF"])
);
open_close!(
    PyFor,
    "For",
    NodeKind::For,
    (ct::KEYWORD, &["FOR", "FOREACH"]),
    (ct::KEYWORD, &["END LOOP"])
);
open_close!(
    PyWhere,
    "Where",
    NodeKind::Where,
    (ct::KEYWORD, &["WHERE"]),
    (
        ct::KEYWORD,
        &[
            "ORDER BY",
            "GROUP BY",
            "LIMIT",
            "UNION",
            "UNION ALL",
            "EXCEPT",
            "INTERSECT",
            "HAVING",
            "RETURNING",
            "INTO"
        ]
    )
);
open_close!(
    PyHaving,
    "Having",
    NodeKind::Having,
    (ct::KEYWORD, &["HAVING"]),
    (ct::KEYWORD, &["ORDER BY", "LIMIT"])
);
open_close!(
    PyBegin,
    "Begin",
    NodeKind::Begin,
    (ct::KEYWORD, &["BEGIN"]),
    (ct::KEYWORD, &["END"])
);

group_class!(PyOver, "Over", NodeKind::Over, PyTokenList, [PyTokenList];
    #[classattr]
    #[allow(non_snake_case, reason = "Python class attribute name")]
    fn M_OPEN(py: Python<'_>) -> PyResult<Bound<'_, PyAny>> {
        attr_tuple(py, ct::KEYWORD, &["OVER"])
    }
);

group_class!(PyAssignment, "Assignment", NodeKind::Assignment, PyTokenList, [PyTokenList];);
group_class!(PyOperation, "Operation", NodeKind::Operation, PyTokenList, [PyTokenList];);
group_class!(PyValues, "Values", NodeKind::Values, PyTokenList, [PyTokenList];);
group_class!(PyCommand, "Command", NodeKind::Command, PyTokenList, [PyTokenList];);

group_class!(PyComparison, "Comparison", NodeKind::Comparison, PyTokenList, [PyTokenList];
    #[getter]
    fn left<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyAny>> {
        let h = H::of(slf.as_any(), "tokens")?;
        let id = h.tree().node(h.id).children.first().copied();
        match id {
            Some(i) => h.at(slf.py(), i),
            None => Err(PyIndexError::new_err("list index out of range")),
        }
    }

    #[getter]
    fn right<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyAny>> {
        let h = H::of(slf.as_any(), "tokens")?;
        let id = h.tree().node(h.id).children.last().copied();
        match id {
            Some(i) => h.at(slf.py(), i),
            None => Err(PyIndexError::new_err("list index out of range")),
        }
    }
);

group_class!(PyComment, "Comment", NodeKind::Comment, PyTokenList, [PyTokenList];);

group_class!(PyCase, "Case", NodeKind::Case, PyTokenList, [PyTokenList];
    #[classattr]
    #[allow(non_snake_case, reason = "Python class attribute name")]
    fn M_OPEN(py: Python<'_>) -> PyResult<Bound<'_, PyAny>> {
        attr_tuple(py, ct::KEYWORD, &["CASE"])
    }
    #[classattr]
    #[allow(non_snake_case, reason = "Python class attribute name")]
    fn M_CLOSE(py: Python<'_>) -> PyResult<Bound<'_, PyAny>> {
        attr_tuple(py, ct::KEYWORD, &["END"])
    }
);

alias_class!(PyFunction, "Function", NodeKind::Function;
);

fn new_object<'py>(
    py: Python<'py>,
    kind: NodeKind,
    loc: Option<Loc>,
) -> PyResult<Bound<'py, PyAny>> {
    macro_rules! mk {
        ($t:ident) => {
            Ok(Bound::new(py, $t::init(loc))?.into_any())
        };
    }
    match kind {
        NodeKind::Token => Ok(Bound::new(
            py,
            PyToken {
                loc: Mutex::new(loc),
                pending: Mutex::new(None),
                kind,
            },
        )?
        .into_any()),
        NodeKind::TokenList => Ok(Bound::new(py, PyTokenList::init(loc, kind))?.into_any()),
        NodeKind::NameAlias => Ok(Bound::new(py, PyNameAlias::init(loc, kind))?.into_any()),
        NodeKind::Statement => mk!(PyStatement),
        NodeKind::Identifier => mk!(PyIdentifier),
        NodeKind::IdentifierList => mk!(PyIdentifierList),
        NodeKind::TypedLiteral => mk!(PyTypedLiteral),
        NodeKind::Parenthesis => mk!(PyParenthesis),
        NodeKind::SquareBrackets => mk!(PySquareBrackets),
        NodeKind::Assignment => mk!(PyAssignment),
        NodeKind::If => mk!(PyIf),
        NodeKind::For => mk!(PyFor),
        NodeKind::Comparison => mk!(PyComparison),
        NodeKind::Comment => mk!(PyComment),
        NodeKind::Where => mk!(PyWhere),
        NodeKind::Over => mk!(PyOver),
        NodeKind::Having => mk!(PyHaving),
        NodeKind::Case => mk!(PyCase),
        NodeKind::Function => mk!(PyFunction),
        NodeKind::Begin => mk!(PyBegin),
        NodeKind::Operation => mk!(PyOperation),
        NodeKind::Values => mk!(PyValues),
        NodeKind::Command => mk!(PyCommand),
    }
}

fn eager_group(slf: &Bound<'_, PyAny>, attr: &str) -> PyResult<H> {
    let h = H::of(slf, attr)?;
    if h.tree().node(h.id).kind == NodeKind::Token {
        slf.getattr(attr)?;
    }
    group_handle(slf)
}

#[pyfunction]
#[pyo3(name = "get_identifiers")]
fn il_get_identifiers<'py>(slf: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    let py = slf.py();
    match group_handle(slf) {
        Ok(h) => {
            let ids = h.tree().identifiers(h.id);
            list_iter(py, h.ats(py, &ids)?)
        }
        Err(e) => {
            let fail = pyo3::types::PyCFunction::new_closure(
                py,
                Some(c"get_identifiers"),
                None,
                move |_args, _kw| -> PyResult<()> { Python::attach(|py| Err(e.clone_ref(py))) },
            )?;
            let objs = PyList::new(py, [0])?;
            py.import("builtins")?.getattr("map")?.call1((fail, objs))
        }
    }
}

#[pyfunction]
#[pyo3(name = "is_multiline")]
fn comment_is_multiline<'py>(slf: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    let py = slf.py();
    let h = eager_group(slf, "tokens")?;
    let r = h.tree().is_multiline(h.id);
    match r {
        Some(b) => Ok(PyBool::new(py, b).to_owned().into_any()),
        None => Ok(PyList::empty(py).into_any()),
    }
}

#[pyfunction]
#[pyo3(name = "get_parameters")]
fn function_get_parameters<'py>(slf: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    let py = slf.py();
    let h = eager_group(slf, "token_next_by")?;
    let paren = {
        let t = h.tree();
        let i = [NodeKind::Parenthesis];
        t.token_next_by(h.id, &imt_args(&i, &[], &[]), -1, None)
            .map_err(map_err)?
    };
    let Some((_, paren)) = paren else {
        return Err(PyAttributeError::new_err(
            "'NoneType' object has no attribute 'tokens'",
        ));
    };
    let (found, plain) = {
        let t = h.tree();
        let mut list = None;
        let mut plain = Vec::new();
        let i = [
            NodeKind::Function,
            NodeKind::Identifier,
            NodeKind::TypedLiteral,
        ];
        let lit = [ct::LITERAL];
        for &tok in t.children(paren) {
            if t.node(tok).kind.is_subclass_of(NodeKind::IdentifierList) {
                list = Some(t.identifiers(tok));
                break;
            } else if t.imt(tok, &imt_args(&i, &[], &lit)) {
                plain.push(tok);
            }
        }
        (list, plain)
    };
    match found {
        Some(ids) => list_iter(py, h.ats(py, &ids)?),
        None => Ok(PyList::new(py, h.ats(py, &plain)?)?.into_any()),
    }
}

#[pyfunction]
#[pyo3(name = "get_window")]
fn function_get_window<'py>(slf: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    let py = slf.py();
    let h = eager_group(slf, "token_next_by")?;
    let over = {
        let t = h.tree();
        let i = [NodeKind::Over];
        t.token_next_by(h.id, &imt_args(&i, &[], &[]), -1, None)
            .map_err(map_err)?
    };
    let Some((_, over)) = over else {
        return Err(PyAttributeError::new_err(
            "'NoneType' object has no attribute 'tokens'",
        ));
    };
    let last = h.tree().children(over).last().copied();
    match last {
        Some(l) => h.at(py, l),
        None => Err(PyIndexError::new_err("list index out of range")),
    }
}

/// Fill the module `sql`.
pub fn populate(module: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = module.py();
    module.setattr("__name__", "sqlparse.sql")?;
    // Class attributes need the token types, and `sql` is populated before `tokens`.
    crate::tokens::populate(&PyModule::new(py, "tokens")?)?;
    module.add_class::<PyToken>()?;
    module
        .getattr("Token")?
        .setattr("__module__", "sqlparse.sql")?;
    module.add_class::<PyTokenList>()?;
    module.add_class::<PyNameAlias>()?;
    module.add_class::<PyStatement>()?;
    module.add_class::<PyIdentifier>()?;
    module.add_class::<PyIdentifierList>()?;
    module.add_class::<PyTypedLiteral>()?;
    module.add_class::<PyParenthesis>()?;
    module.add_class::<PySquareBrackets>()?;
    module.add_class::<PyAssignment>()?;
    module.add_class::<PyIf>()?;
    module.add_class::<PyFor>()?;
    module.add_class::<PyComparison>()?;
    module.add_class::<PyComment>()?;
    module.add_class::<PyWhere>()?;
    module.add_class::<PyOver>()?;
    module.add_class::<PyHaving>()?;
    module.add_class::<PyCase>()?;
    module.add_class::<PyFunction>()?;
    module.add_class::<PyBegin>()?;
    module.add_class::<PyOperation>()?;
    module.add_class::<PyValues>()?;
    module.add_class::<PyCommand>()?;
    {
        let tl = module.getattr("TokenList")?;
        crate::utils::set_property(&tl, "_groupable_tokens", |o| o.getattr("tokens"))?;
        for sub in ["Parenthesis", "SquareBrackets"] {
            crate::utils::set_property(&module.getattr(sub)?, "_groupable_tokens", |o| {
                let py = o.py();
                let bounds = pyo3::types::PySlice::new(py, 1, -1, 1);
                o.getattr("tokens")?.get_item(bounds)
            })?;
        }
        let cmp = module.getattr("Comparison")?;
        crate::utils::set_property(&cmp, "left", |o| o.getattr("tokens")?.get_item(0))?;
        crate::utils::set_property(&cmp, "right", |o| o.getattr("tokens")?.get_item(-1))?;
    }
    {
        let func = wrap_pyfunction!(tokenlist_flatten, module)?;
        let desc = Bound::new(
            py,
            AnySelfMethod {
                func: func.into_any().unbind(),
            },
        )?;
        module.getattr("TokenList")?.setattr("flatten", desc)?;
        for (cls, attr, f) in [
            (
                "TokenList",
                "has_alias",
                wrap_pyfunction!(tl_has_alias, module)?,
            ),
            (
                "TokenList",
                "get_alias",
                wrap_pyfunction!(tl_get_alias, module)?,
            ),
            (
                "TokenList",
                "get_name",
                wrap_pyfunction!(tl_get_name, module)?,
            ),
            (
                "TokenList",
                "get_real_name",
                wrap_pyfunction!(tl_get_real_name, module)?,
            ),
            (
                "Identifier",
                "get_ordering",
                wrap_pyfunction!(ident_get_ordering, module)?,
            ),
            (
                "Identifier",
                "is_wildcard",
                wrap_pyfunction!(ident_is_wildcard, module)?,
            ),
            (
                "Identifier",
                "get_typecast",
                wrap_pyfunction!(ident_get_typecast, module)?,
            ),
        ] {
            let d = Bound::new(
                py,
                AnySelfMethod {
                    func: f.into_any().unbind(),
                },
            )?;
            module.getattr(cls)?.setattr(attr, d)?;
        }
        for (cls, attr, f) in [
            (
                "TokenList",
                "get_token_at_offset",
                wrap_pyfunction!(tokenlist_get_token_at_offset, module)?,
            ),
            (
                "TokenList",
                "get_sublists",
                wrap_pyfunction!(tokenlist_get_sublists, module)?,
            ),
            (
                "Statement",
                "get_type",
                wrap_pyfunction!(statement_get_type, module)?,
            ),
            (
                "Identifier",
                "get_array_indices",
                wrap_pyfunction!(identifier_get_array_indices, module)?,
            ),
            (
                "IdentifierList",
                "get_identifiers",
                wrap_pyfunction!(il_get_identifiers, module)?,
            ),
            (
                "Comment",
                "is_multiline",
                wrap_pyfunction!(comment_is_multiline, module)?,
            ),
            (
                "Function",
                "get_parameters",
                wrap_pyfunction!(function_get_parameters, module)?,
            ),
            (
                "Function",
                "get_window",
                wrap_pyfunction!(function_get_window, module)?,
            ),
            (
                "Case",
                "get_cases",
                wrap_pyfunction!(case_get_cases, module)?,
            ),
        ] {
            let d = Bound::new(
                py,
                AnySelfMethod {
                    func: f.into_any().unbind(),
                },
            )?;
            module.getattr(cls)?.setattr(attr, d)?;
        }
        {
            let tl = module.getattr("TokenList")?;
            for (name, attr) in [
                ("token_first", "_token_matching"),
                ("token_next_by", "_token_matching"),
                ("token_not_matching", "_token_matching"),
                ("token_matching", "_token_matching"),
                ("_token_matching", "tokens"),
                ("token_prev", "token_next"),
                ("token_next", "_token_matching"),
                ("token_index", "tokens"),
                ("group_tokens", "tokens"),
                ("insert_before", "tokens"),
                ("insert_after", "token_next"),
                ("get_parent_name", "token_next_by"),
            ] {
                let orig = tl.getattr("__dict__")?.get_item(name)?;
                let d = Bound::new(
                    py,
                    GuardMethod {
                        orig: orig.unbind(),
                        attr,
                        name,
                        owner: tl.clone().unbind(),
                    },
                )?;
                tl.setattr(name, d)?;
            }
        }
        let builtins = py.import("builtins")?;
        let ns = PyDict::new(py);
        ns.set_item("__module__", "sqlparse.sql")?;
        ns.set_item("__doc__", "Implements get_real_name and get_alias.")?;
        let mixin = builtins.getattr("type")?.call1((
            "NameAliasMixin",
            PyTuple::new(py, [builtins.getattr("object")?])?,
            ns,
        ))?;
        module.setattr("NameAliasMixin", &mixin)?;
        let tl = module.getattr("TokenList")?;
        for cls in ["Identifier", "Function"] {
            module
                .getattr(cls)?
                .setattr("__bases__", PyTuple::new(py, [mixin.clone(), tl.clone()])?)?;
        }
        let f1 = wrap_pyfunction!(alias_get_real_name, module)?;
        let f2 = wrap_pyfunction!(alias_get_alias, module)?;
        for (n, f) in [("get_real_name", f1), ("get_alias", f2)] {
            let d = Bound::new(
                py,
                AnySelfMethod {
                    func: f.into_any().unbind(),
                },
            )?;
            mixin.setattr(n, d)?;
        }
    }
    let rebuild = wrap_pyfunction!(_rebuild, module)?;
    rebuild.setattr("__module__", "sqlparse.sql")?;
    let _ = REBUILD.set(py, rebuild.clone().into_any().unbind());
    module.add_function(rebuild)?;
    let mut table = Vec::new();
    for kind in NodeKind::ALL {
        let cls = module.getattr(kind.name())?;
        cls.setattr("__module__", "sqlparse.sql")?;
        table.push((cls.unbind(), kind));
    }
    let _ = CLASSES.set(py, table);
    Ok(())
}
