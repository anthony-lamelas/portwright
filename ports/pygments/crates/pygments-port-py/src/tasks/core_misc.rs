//! Python layer of plan task `core_misc`: `token`, `unistring`, `regexopt`,
//! `console`, `modeline` and `plugin`.
//!
//! Other tasks use [`token_to_py`] / [`token_from_py`] to move between the
//! core's `TokenType` and the one Python object that stands for each node,
//! and [`pystr_to_vec`] / [`pystr_from_slice`] for `str` <-> code points.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use num_bigint::BigInt;
use pc_re_port_core::Pattern;
use pygments_port_core::console;
use pygments_port_core::modeline;
use pygments_port_core::regexopt::{self, RegexOptError};
use pygments_port_core::standard_types::STANDARD_TYPES;
use pygments_port_core::text::{cps, PyStr};
use pygments_port_core::unistring;
use pygments_port_core::TokenType;
use pyo3::exceptions::{
    PyIndexError, PyKeyError, PyRecursionError, PyRuntimeError, PyStopIteration, PyTypeError,
};
use pyo3::prelude::*;
use pyo3::types::{PyByteArray, PyBytes, PyDict, PyList, PyMemoryView, PySet, PyString, PyTuple};

use crate::Mods;

// ---------------------------------------------------------------- str <-> code points

/// The code points of a Python `str` (lone surrogates survive).
///
/// # Errors
/// If `s` isn't a `str`.
pub fn pystr_to_vec(s: &Bound<'_, PyAny>) -> PyResult<PyStr> {
    let s = s.cast::<PyString>()?;
    if let Ok(text) = s.to_str() {
        return Ok(text.chars().map(u32::from).collect());
    }
    let raw = s.call_method1("encode", ("utf-32-le", "surrogatepass"))?;
    let raw = raw.cast::<PyBytes>()?;
    Ok(raw
        .as_bytes()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| u32::from_le_bytes(*c))
        .collect())
}

/// A Python `str` from code points (lone surrogates allowed).
///
/// # Errors
/// If decoding fails (a code point above U+10FFFF).
pub fn pystr_from_slice<'py>(py: Python<'py>, s: &[u32]) -> PyResult<Bound<'py, PyString>> {
    let chars: Option<String> = s.iter().map(|&c| char::from_u32(c)).collect();
    if let Some(text) = chars {
        return Ok(PyString::new(py, &text));
    }
    let raw: Vec<u8> = s.iter().flat_map(|c| c.to_le_bytes()).collect();
    let decoded = PyBytes::new(py, &raw).call_method1("decode", ("utf-32-le", "surrogatepass"))?;
    Ok(decoded.cast_into::<PyString>()?)
}

fn py_str<'py>(py: Python<'py>, s: &str) -> Bound<'py, PyString> {
    PyString::new(py, s)
}

fn builtin<'py>(py: Python<'py>, name: &str) -> PyResult<Bound<'py, PyAny>> {
    py.import("builtins")?.getattr(name)
}

fn core_err(e: &pygments_port_core::Error) -> PyErr {
    PyRuntimeError::new_err(e.to_string())
}

fn regexopt_err(e: RegexOptError) -> PyErr {
    match e {
        RegexOptError::Index => PyIndexError::new_err("string index out of range"),
        RegexOptError::Recursion => PyRecursionError::new_err("maximum recursion depth exceeded"),
        _ => PyRuntimeError::new_err(e.to_string()),
    }
}

/// An optional argument where an explicit `None` is a real value.
struct Arg<'py>(Option<Bound<'py, PyAny>>);

impl<'a, 'py> FromPyObject<'a, 'py> for Arg<'py> {
    type Error = PyErr;

    fn extract(obj: Borrowed<'a, 'py, PyAny>) -> Result<Self, Self::Error> {
        Ok(Self(Some(obj.to_owned())))
    }
}

impl<'py> Arg<'py> {
    fn or<'a>(&'a self, default: &'a Bound<'py, PyAny>) -> &'a Bound<'py, PyAny> {
        self.0.as_ref().unwrap_or(default)
    }
}

// ---------------------------------------------------------------- method descriptor

/// Binds a native function to an instance, so closures can live in a class dict.
#[pyclass(name = "_Method", module = "pygments.token")]
struct Method {
    f: Py<PyAny>,
    qual: &'static str,
}

/// What `obj.method` gives: reprs and calls like a Python bound method.
#[pyclass(name = "method", module = "builtins")]
struct BoundMethod {
    f: Py<PyAny>,
    obj: Py<PyAny>,
    qual: &'static str,
}

#[pymethods]
impl BoundMethod {
    #[pyo3(signature = (*args, **kwargs))]
    fn __call__(
        &self,
        py: Python<'_>,
        args: &Bound<'_, PyTuple>,
        kwargs: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<Py<PyAny>> {
        let mut full: Vec<Py<PyAny>> = vec![self.obj.clone_ref(py)];
        full.extend(args.iter().map(Bound::unbind));
        self.f.call(py, PyTuple::new(py, full)?, kwargs)
    }

    fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
        Ok(format!(
            "<bound method {} of {}>",
            self.qual,
            self.obj.bind(py).repr()?
        ))
    }

    #[getter]
    fn __module__(&self) -> &'static str {
        "pygments.token"
    }

    #[getter]
    fn __self__(&self, py: Python<'_>) -> Py<PyAny> {
        self.obj.clone_ref(py)
    }

    #[getter]
    fn __func__(&self, py: Python<'_>) -> Py<PyAny> {
        self.f.clone_ref(py)
    }

    #[getter]
    fn __name__(&self) -> &str {
        self.qual.rsplit('.').next().unwrap_or(self.qual)
    }

    #[getter]
    fn __qualname__(&self) -> &str {
        self.qual
    }
}

#[pymethods]
impl Method {
    fn __get__(
        &self,
        py: Python<'_>,
        obj: Option<Bound<'_, PyAny>>,
        _owner: Option<Bound<'_, PyAny>>,
    ) -> PyResult<Py<PyAny>> {
        match obj {
            Some(o) if !o.is_none() => Ok(Bound::new(
                py,
                BoundMethod {
                    f: self.f.clone_ref(py),
                    obj: o.unbind(),
                    qual: self.qual,
                },
            )?
            .into_any()
            .unbind()),
            _ => Ok(self.f.clone_ref(py)),
        }
    }
}

fn method<'py, F>(py: Python<'py>, qual: &'static str, f: F) -> PyResult<Bound<'py, Method>>
where
    F: Fn(&Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> + Send + Sync + 'static,
{
    let func = pyo3::types::PyCFunction::new_closure(
        py,
        None,
        None,
        move |args: &Bound<'_, PyTuple>, _kwargs: Option<&Bound<'_, PyDict>>| f(args),
    )?;
    Bound::new(
        py,
        Method {
            f: func.into_any().unbind(),
            qual,
        },
    )
}

// ---------------------------------------------------------------- token types

#[allow(
    dead_code,
    reason = "the cache is read by `token_to_py`, which other tasks call"
)]
struct TokState {
    cls: Py<PyAny>,
    root: Py<PyAny>,
    cache: Mutex<HashMap<TokenType, Py<PyAny>>>,
}

static TOK: OnceLock<TokState> = OnceLock::new();

fn tok_state() -> PyResult<&'static TokState> {
    TOK.get()
        .ok_or_else(|| PyRuntimeError::new_err("token types are not initialised"))
}

/// The one Python object for a core token type.
///
/// Falls back to `Token` itself for a name that can't be created by
/// attribute access (a part not starting with an uppercase letter).
#[allow(dead_code, reason = "used by the other tasks' bindings")]
pub fn token_to_py(py: Python<'_>, tt: TokenType) -> Py<PyAny> {
    let Ok(state) = tok_state() else {
        return py.None();
    };
    let cached = state
        .cache
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&tt)
        .map(|o| o.clone_ref(py));
    if let Some(o) = cached {
        return o;
    }
    let walk = || -> PyResult<Py<PyAny>> {
        let mut obj = state.root.bind(py).clone();
        for part in tt.parts() {
            obj = obj.getattr(part.as_str())?;
        }
        Ok(obj.unbind())
    };
    let obj = walk().unwrap_or_else(|_| state.root.clone_ref(py));
    state
        .cache
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(tt, obj.clone_ref(py));
    obj
}

/// The core token type of a Python token object, or `None` if `obj` isn't one.
#[allow(dead_code, reason = "used by the other tasks' bindings")]
pub fn token_from_py(obj: &Bound<'_, PyAny>) -> Option<TokenType> {
    let state = tok_state().ok()?;
    if !obj.is_instance(state.cls.bind(obj.py())).ok()? {
        return None;
    }
    let parts: Vec<String> = obj.extract().ok()?;
    Some(TokenType::from_parts(&parts))
}

fn make_token_class(py: Python<'_>) -> PyResult<Bound<'_, PyAny>> {
    let ns = PyDict::new(py);
    ns.set_item("__module__", "pygments.token")?;
    ns.set_item("parent", py.None())?;
    ns.set_item(
        "split",
        method(py, "_TokenType.split", |args| {
            let py = args.py();
            if args.len() != 1 {
                return Err(pyo3::exceptions::PyTypeError::new_err(format!(
                    "_TokenType.split() takes 1 positional argument but {} were given",
                    args.len()
                )));
            }
            let mut buf: Vec<Bound<'_, PyAny>> = Vec::new();
            let mut node = args.get_item(0)?;
            while !node.is_none() {
                buf.push(node.clone());
                node = node.getattr("parent")?;
            }
            buf.reverse();
            Ok(PyList::new(py, buf)?.into_any().unbind())
        })?,
    )?;
    ns.set_item(
        "__init__",
        method(py, "_TokenType.__init__", |args| {
            let py = args.py();
            args.get_item(0)?.setattr("subtypes", PySet::empty(py)?)?;
            Ok(py.None())
        })?,
    )?;
    ns.set_item(
        "__contains__",
        method(py, "_TokenType.__contains__", |args| {
            let py = args.py();
            let this = args.get_item(0)?;
            let val = args.get_item(1)?;
            if this.is(&val) {
                return Ok(true.into_pyobject(py)?.to_owned().into_any().unbind());
            }
            let result = if val.get_type().is(this.get_type()) {
                let n = this.len()?;
                let slice = builtin(py, "slice")?.call1((py.None(), n))?;
                val.get_item(slice)?.eq(&this)?
            } else {
                false
            };
            Ok(result.into_pyobject(py)?.to_owned().into_any().unbind())
        })?,
    )?;
    ns.set_item(
        "__getattr__",
        method(py, "_TokenType.__getattr__", |args| {
            let py = args.py();
            let this = args.get_item(0)?;
            let val = args.get_item(1)?;
            let upper =
                val.is_truthy()? && val.get_item(0)?.call_method0("isupper")?.is_truthy()?;
            if !upper {
                let tuple_type = py.get_type::<PyTuple>();
                return Ok(tuple_type
                    .getattr("__getattribute__")?
                    .call1((&this, &val))?
                    .unbind());
            }
            let state = tok_state()?;
            let extended = this.add(PyTuple::new(py, [&val])?)?;
            let new = state.cls.bind(py).call1((extended,))?;
            this.setattr(val.cast::<PyString>()?, &new)?;
            this.getattr("subtypes")?.call_method1("add", (&new,))?;
            new.setattr("parent", &this)?;
            Ok(new.unbind())
        })?,
    )?;
    ns.set_item(
        "__repr__",
        method(py, "_TokenType.__repr__", |args| {
            let py = args.py();
            let this = args.get_item(0)?;
            let sep = if this.is_truthy()? { "." } else { "" };
            let joined = py_str(py, ".").call_method1("join", (&this,))?;
            Ok(py_str(py, "Token").add(sep)?.add(joined)?.unbind())
        })?,
    )?;
    ns.set_item(
        "__copy__",
        method(py, "_TokenType.__copy__", |args| {
            Ok(args.get_item(0)?.unbind())
        })?,
    )?;
    ns.set_item(
        "__deepcopy__",
        method(py, "_TokenType.__deepcopy__", |args| {
            Ok(args.get_item(0)?.unbind())
        })?,
    )?;
    let bases = PyTuple::new(py, [py.get_type::<PyTuple>()])?;
    builtin(py, "type")?.call1(("_TokenType", bases, ns))
}

#[doc = r####"
    Return True if ``ttype`` is a subtype of ``other``.

    exists for backwards compatibility. use ``ttype in other`` now.
    "####]
#[pyfunction]
fn is_token_subtype(ttype: &Bound<'_, PyAny>, other: &Bound<'_, PyAny>) -> PyResult<bool> {
    other.contains(ttype)
}

#[doc = r####"
    Convert a string into a token type::

        >>> string_to_token('String.Double')
        Token.Literal.String.Double
        >>> string_to_token('Token.Literal.Number')
        Token.Literal.Number
        >>> string_to_token('')
        Token

    Tokens that are already tokens are returned unchanged:

        >>> string_to_token(String)
        Token.Literal.String
    "####]
#[pyfunction]
fn string_to_tokentype(py: Python<'_>, s: &Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    let state = tok_state()?;
    if s.is_instance(state.cls.bind(py))? {
        return Ok(s.clone().unbind());
    }
    if !s.is_truthy()? {
        return Ok(state.root.clone_ref(py));
    }
    let getattr = builtin(py, "getattr")?;
    let mut node = state.root.bind(py).clone();
    if s.is_instance_of::<PyString>() {
        let text = pystr_to_vec(s)?;
        for item in text.split(|&c| c == u32::from('.')) {
            node = getattr.call1((&node, pystr_from_slice(py, item)?))?;
        }
    } else {
        let parts = s.call_method1("split", (".",))?;
        for item in parts.try_iter()? {
            node = getattr.call1((&node, item?))?;
        }
    }
    Ok(node.unbind())
}

fn register_token(mods: &Mods<'_>) -> PyResult<()> {
    let py = mods.root().py();
    let m = mods.get("token");
    let cls = make_token_class(py)?;
    let root = cls.call0()?;
    let _ = TOK.set(TokState {
        cls: cls.clone().unbind(),
        root: root.clone().unbind(),
        cache: Mutex::new(HashMap::new()),
    });
    m.add("_TokenType", &cls)?;
    m.add("Token", &root)?;
    let text = root.getattr("Text")?;
    m.add("Text", &text)?;
    m.add("Whitespace", text.getattr("Whitespace")?)?;
    for name in ["Escape", "Error", "Other", "Keyword", "Name", "Literal"] {
        m.add(name, root.getattr(name)?)?;
    }
    let literal = root.getattr("Literal")?;
    let string = literal.getattr("String")?;
    let number = literal.getattr("Number")?;
    m.add("String", &string)?;
    m.add("Number", &number)?;
    for name in ["Punctuation", "Operator", "Comment", "Generic"] {
        m.add(name, root.getattr(name)?)?;
    }
    root.setattr("Token", &root)?;
    root.setattr("String", &string)?;
    root.setattr("Number", &number)?;
    m.add_function(wrap_pyfunction!(is_token_subtype, m)?)?;
    m.add_function(wrap_pyfunction!(string_to_tokentype, m)?)?;
    let std = PyDict::new(py);
    for (path, short) in STANDARD_TYPES {
        std.set_item(token_to_py(py, TokenType::from_path(path)), *short)?;
    }
    m.add("STANDARD_TYPES", std)?;
    Ok(())
}

// ---------------------------------------------------------------- unistring

/// `"".join(parts)`. Our functions are native, but the original's are plain
/// Python functions, so its error names them `function`.
fn join_parts(py: Python<'_>, parts: Vec<Bound<'_, PyAny>>) -> PyResult<Py<PyAny>> {
    for (i, part) in parts.iter().enumerate() {
        if !part.is_instance_of::<PyString>() {
            let name = part.get_type().name()?.to_string();
            let name = if name == "builtin_function_or_method" {
                "function"
            } else {
                &name
            };
            return Err(PyTypeError::new_err(format!(
                "sequence item {i}: expected str instance, {name} found"
            )));
        }
    }
    Ok(py_str(py, "").call_method1("join", (parts,))?.unbind())
}

#[pyfunction(pass_module)]
#[pyo3(signature = (*args))]
fn combine(module: &Bound<'_, PyModule>, args: &Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> {
    let py = module.py();
    let globals = module.dict();
    let mut parts: Vec<Bound<'_, PyAny>> = Vec::new();
    for cat in args.iter() {
        match globals.get_item(&cat)? {
            Some(v) => parts.push(v),
            None => return Err(PyKeyError::new_err((cat.unbind(),))),
        }
    }
    join_parts(py, parts)
}

#[pyfunction(pass_module)]
#[pyo3(signature = (*args))]
fn allexcept(module: &Bound<'_, PyModule>, args: &Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> {
    let py = module.py();
    let globals = module.dict();
    let cats = match globals.get_item("cats")? {
        Some(c) => c,
        None => return Err(PyKeyError::new_err(("cats",))),
    };
    let newcats = cats.get_item(builtin(py, "slice")?.call1((py.None(),))?)?;
    for arg in args.iter() {
        newcats.call_method1("remove", (arg,))?;
    }
    let mut parts: Vec<Bound<'_, PyAny>> = Vec::new();
    for cat in newcats.try_iter()? {
        let cat = cat?;
        match globals.get_item(&cat)? {
            Some(v) => parts.push(v),
            None => return Err(PyKeyError::new_err((cat.unbind(),))),
        }
    }
    join_parts(py, parts)
}

fn register_unistring(mods: &Mods<'_>) -> PyResult<()> {
    let py = mods.root().py();
    let m = mods.get("unistring");
    let tables = unistring::tables();
    for (name, text) in tables.iter().take(unistring::CATS.len()) {
        m.add(*name, pystr_from_slice(py, text)?)?;
    }
    for (name, text) in tables.iter().skip(unistring::CATS.len()) {
        m.add(*name, pystr_from_slice(py, text)?)?;
    }
    m.add("cats", PyList::new(py, unistring::CATS)?)?;
    m.add_function(wrap_pyfunction!(combine, m)?)?;
    m.add_function(wrap_pyfunction!(allexcept, m)?)?;
    Ok(())
}

// ---------------------------------------------------------------- compiled patterns

/// Compiled regular expression object.
#[pyclass(name = "Pattern", module = "re", frozen)]
struct RePattern {
    pat: Arc<Pattern>,
}

fn subject_error(subject: &Bound<'_, PyAny>) -> PyErr {
    let bytes_like = subject.is_instance_of::<PyBytes>()
        || subject.is_instance_of::<PyByteArray>()
        || subject.is_instance_of::<PyMemoryView>();
    if bytes_like {
        PyTypeError::new_err("cannot use a string pattern on a bytes-like object")
    } else {
        let name = subject
            .get_type()
            .name()
            .map(|n| n.to_string())
            .unwrap_or_default();
        PyTypeError::new_err(format!(
            "expected string or bytes-like object, got '{name}'"
        ))
    }
}

impl RePattern {
    fn compile(source: &str, flags: i64) -> PyResult<Self> {
        let pat = Pattern::compile(&cps(source), &BigInt::from(flags))
            .map_err(|e| PyRuntimeError::new_err(e.to_string()))?;
        Ok(Self { pat: Arc::new(pat) })
    }
}

#[pymethods]
impl RePattern {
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

    fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
        Ok(pystr_from_slice(py, &self.pat.repr())?.to_string())
    }
}

// ---------------------------------------------------------------- console

#[pyfunction(pass_module)]
fn reset_color(module: &Bound<'_, PyModule>) -> PyResult<Py<PyAny>> {
    Ok(module.getattr("codes")?.get_item("reset")?.unbind())
}

#[pyfunction(pass_module)]
fn colorize(
    module: &Bound<'_, PyModule>,
    color_key: &Bound<'_, PyAny>,
    text: &Bound<'_, PyAny>,
) -> PyResult<Py<PyAny>> {
    let codes = module.getattr("codes")?;
    let head = codes.get_item(color_key)?;
    let body = head.add(text)?;
    Ok(body.add(codes.get_item("reset")?)?.unbind())
}

#[doc = r####"
    Format ``text`` with a color and/or some attributes::

        color       normal color
        *color*     bold color
        _color_     underlined color
        +color+     blinking color
    "####]
#[pyfunction(pass_module)]
fn ansiformat(
    module: &Bound<'_, PyModule>,
    attr: &Bound<'_, PyAny>,
    text: &Bound<'_, PyAny>,
) -> PyResult<Py<PyAny>> {
    let py = module.py();
    let codes = module.getattr("codes")?;
    let mut result: Vec<Bound<'_, PyAny>> = Vec::new();
    let key: Bound<'_, PyAny> = if attr.is_instance_of::<PyString>() {
        let (names, rest) = console::ansiformat_split(&pystr_to_vec(attr)?);
        for name in names {
            result.push(codes.get_item(name)?);
        }
        pystr_from_slice(py, &rest)?.into_any()
    } else {
        // Not a str: only the slicing can fail before the lookup does.
        attr.get_item(builtin(py, "slice")?.call1((py.None(), 1))?)?;
        attr.clone()
    };
    result.push(codes.get_item(key)?);
    result.push(text.clone());
    result.push(codes.get_item("reset")?);
    Ok(py_str(py, "").call_method1("join", (result,))?.unbind())
}

fn register_console(mods: &Mods<'_>) -> PyResult<()> {
    let py = mods.root().py();
    let m = mods.get("console");
    m.add("esc", console::ESC)?;
    let codes = PyDict::new(py);
    for (k, v) in console::codes() {
        codes.set_item(k, v)?;
    }
    m.add("codes", codes)?;
    m.add("dark_colors", PyList::new(py, console::DARK_COLORS)?)?;
    m.add("light_colors", PyList::new(py, console::LIGHT_COLORS)?)?;
    m.add_function(wrap_pyfunction!(reset_color, m)?)?;
    m.add_function(wrap_pyfunction!(colorize, m)?)?;
    m.add_function(wrap_pyfunction!(ansiformat, m)?)?;
    Ok(())
}

// ---------------------------------------------------------------- modeline

fn line_filetype<'py>(py: Python<'py>, line: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    if !line.is_instance_of::<PyString>() {
        return Err(subject_error(line));
    }
    match modeline::get_filetype_from_line(&pystr_to_vec(line)?).map_err(|e| core_err(&e))? {
        Some(t) => Ok(pystr_from_slice(py, &t)?.into_any()),
        None => Ok(py.None().into_bound(py)),
    }
}

#[pyfunction]
fn get_filetype_from_line<'py>(
    py: Python<'py>,
    l: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyAny>> {
    line_filetype(py, l)
}

#[doc = r####"
    Scan the buffer for modelines and return filetype if one is found.
    "####]
#[pyfunction]
#[pyo3(signature = (buf, max_lines=Arg(None)))]
fn get_filetype_from_buffer<'py>(
    py: Python<'py>,
    buf: &Bound<'py, PyAny>,
    max_lines: Arg<'py>,
) -> PyResult<Bound<'py, PyAny>> {
    let five = 5i64.into_pyobject(py)?.into_any();
    let max_lines = max_lines.or(&five);
    if buf.is_instance_of::<PyString>() && max_lines.is_instance_of::<pyo3::types::PyInt>() {
        if let Ok(max) = max_lines.extract::<i64>() {
            let lines = modeline::splitlines(&pystr_to_vec(buf)?);
            return match modeline::get_filetype_from_buffer(&lines, max)
                .map_err(|e| core_err(&e))?
            {
                Some(t) => Ok(pystr_from_slice(py, &t)?.into_any()),
                None => Ok(py.None().into_bound(py)),
            };
        }
    }
    // Anything else goes through Python's own operations, for its errors.
    let lines = buf.call_method0("splitlines")?;
    let stop = max_lines.neg()?.sub(1)?;
    let slice = builtin(py, "slice")?.call1((-1, stop, -1))?;
    for line in lines.get_item(slice)?.try_iter()? {
        let ret = line_filetype(py, &line?)?;
        if ret.is_truthy()? {
            return Ok(ret);
        }
    }
    let range = builtin(py, "range")?.call1((max_lines, -1, -1))?;
    let n = lines.len()?;
    for i in range.try_iter()? {
        let i = i?;
        if i.lt(n)? {
            let ret = line_filetype(py, &lines.get_item(&i)?)?;
            if ret.is_truthy()? {
                return Ok(ret);
            }
        }
    }
    Ok(py.None().into_bound(py))
}

fn register_modeline(mods: &Mods<'_>) -> PyResult<()> {
    let py = mods.root().py();
    let m = mods.get("modeline");
    m.add("__all__", PyList::new(py, ["get_filetype_from_buffer"])?)?;
    let pat = RePattern {
        pat: modeline::modeline_pattern().map_err(|e| core_err(&e))?,
    };
    m.add("modeline_re", Bound::new(py, pat)?)?;
    m.add_function(wrap_pyfunction!(get_filetype_from_line, m)?)?;
    m.add_function(wrap_pyfunction!(get_filetype_from_buffer, m)?)?;
    Ok(())
}

// ---------------------------------------------------------------- regexopt

/// `re.escape` for a str or bytes pattern.
fn g_escape<'py>(py: Python<'py>, obj: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    if obj.is_instance_of::<PyString>() {
        let esc = pc_re_port_core::api::escape_text(&pystr_to_vec(obj)?);
        return Ok(pystr_from_slice(py, &esc)?.into_any());
    }
    if let Ok(b) = obj.cast::<PyBytes>() {
        const SPECIAL: &[u8] = b"()[]{}?*+-|^$\\.&~# \t\n\r\x0b\x0c";
        let mut out = Vec::new();
        for &c in b.as_bytes() {
            if SPECIAL.contains(&c) {
                out.push(b'\\');
            }
            out.push(c);
        }
        return Ok(PyBytes::new(py, &out).into_any());
    }
    // `re.escape` decodes anything else with `str(pattern, 'latin1')`.
    builtin(py, "str")?.call1((obj, "latin1"))?;
    Err(PyTypeError::new_err("unsupported pattern type"))
}

fn slice_of<'py>(
    py: Python<'py>,
    a: Option<i64>,
    b: Option<i64>,
    c: Option<i64>,
) -> PyResult<Bound<'py, PyAny>> {
    builtin(py, "slice")?.call1((a, b, c))
}

fn g_make_charset<'py>(
    py: Python<'py>,
    letters: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyAny>> {
    let joined = py_str(py, "").call_method1("join", (letters,))?;
    let r = regexopt::make_charset(&[pystr_to_vec(&joined)?]);
    Ok(pystr_from_slice(py, &r)?.into_any())
}

fn g_commonprefix<'py>(py: Python<'py>, m: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    if !m.is_truthy()? {
        return Ok(py_str(py, "").into_any());
    }
    let s1 = builtin(py, "min")?.call1((m,))?;
    let s2 = builtin(py, "max")?.call1((m,))?;
    for (i, c) in s1.try_iter()?.enumerate() {
        let c = c?;
        if c.ne(s2.get_item(i)?)? {
            return s1.get_item(slice_of(py, None, i64::try_from(i).ok(), None)?);
        }
    }
    Ok(s1)
}

/// Python-operations version of `regex_opt_inner`, for inputs that aren't plain str lists.
fn g_inner<'py>(
    py: Python<'py>,
    strings: &Bound<'py, PyAny>,
    open: &Bound<'py, PyAny>,
    depth: usize,
) -> PyResult<Bound<'py, PyAny>> {
    if depth > 950 {
        return Err(PyRecursionError::new_err(
            "maximum recursion depth exceeded",
        ));
    }
    let close = py_str(py, if open.is_truthy()? { ")" } else { "" });
    if !strings.is_truthy()? {
        return Ok(py_str(py, "").into_any());
    }
    let first = strings.get_item(0)?;
    if strings.len()? == 1 {
        return open.add(g_escape(py, &first)?)?.add(&close);
    }
    if !first.is_truthy()? {
        let rest = strings.get_item(slice_of(py, Some(1), None, None)?)?;
        let r = g_inner(py, &rest, &py_str(py, "(?:").into_any(), depth + 1)?;
        return open.add(r)?.add("?")?.add(&close);
    }
    if first.len()? == 1 {
        let oneletter = PyList::empty(py);
        let rest = PyList::empty(py);
        for s in strings.try_iter()? {
            let s = s?;
            if s.len()? == 1 {
                oneletter.append(s)?;
            } else {
                rest.append(s)?;
            }
        }
        if oneletter.len() > 1 {
            if !rest.is_empty() {
                let r = g_inner(py, rest.as_any(), &py_str(py, "").into_any(), depth + 1)?;
                return open
                    .add(r)?
                    .add("|")?
                    .add(g_make_charset(py, oneletter.as_any())?)?
                    .add(&close);
            }
            return open
                .add(g_make_charset(py, oneletter.as_any())?)?
                .add(&close);
        }
    }
    let prefix = g_commonprefix(py, strings)?;
    if prefix.is_truthy()? {
        let plen = i64::try_from(prefix.len()?).unwrap_or(i64::MAX);
        let tails = PyList::empty(py);
        for s in strings.try_iter()? {
            tails.append(s?.get_item(slice_of(py, Some(plen), None, None)?)?)?;
        }
        let head = open.add(g_escape(py, &prefix)?)?;
        let r = g_inner(py, tails.as_any(), &py_str(py, "(?:").into_any(), depth + 1)?;
        return head.add(r)?.add(&close);
    }
    let rev = PyList::empty(py);
    for s in strings.try_iter()? {
        rev.append(s?.get_item(slice_of(py, None, None, Some(-1))?)?)?;
    }
    let suffix = g_commonprefix(py, rev.as_any())?;
    if suffix.is_truthy()? {
        let slen = i64::try_from(suffix.len()?).unwrap_or(i64::MAX);
        let heads = PyList::empty(py);
        for s in strings.try_iter()? {
            heads.append(s?.get_item(slice_of(py, None, Some(-slen), None)?)?)?;
        }
        let sorted = builtin(py, "sorted")?.call1((heads,))?;
        let r = g_inner(py, &sorted, &py_str(py, "(?:").into_any(), depth + 1)?;
        let fwd = suffix.get_item(slice_of(py, None, None, Some(-1))?)?;
        return open.add(r)?.add(g_escape(py, &fwd)?)?.add(&close);
    }
    let first0 = first.get_item(0)?;
    let parts = PyList::empty(py);
    let mut run: Vec<Bound<'py, PyAny>> = Vec::new();
    let mut run_key = false;
    for s in strings.try_iter()? {
        let s = s?;
        let key = s.get_item(0)?.eq(&first0)?;
        if !run.is_empty() && key != run_key {
            let l = PyList::new(py, std::mem::take(&mut run))?;
            parts.append(g_inner(
                py,
                l.as_any(),
                &py_str(py, "").into_any(),
                depth + 1,
            )?)?;
        }
        run_key = key;
        run.push(s);
    }
    if !run.is_empty() {
        let l = PyList::new(py, run)?;
        parts.append(g_inner(
            py,
            l.as_any(),
            &py_str(py, "").into_any(),
            depth + 1,
        )?)?;
    }
    let joined = py_str(py, "|").call_method1("join", (parts,))?;
    open.add(joined)?.add(&close)
}

/// The strings of a list/tuple/str made only of `str`, as code points.
fn plain_strings(obj: &Bound<'_, PyAny>) -> PyResult<Option<Vec<PyStr>>> {
    if obj.is_instance_of::<PyString>() {
        let text = pystr_to_vec(obj)?;
        return Ok(Some(text.into_iter().map(|c| vec![c]).collect()));
    }
    if !(obj.is_instance_of::<PyList>() || obj.is_instance_of::<PyTuple>()) {
        return Ok(None);
    }
    let mut out = Vec::new();
    for item in obj.try_iter()? {
        let item = item?;
        if !item.is_instance_of::<PyString>() {
            return Ok(None);
        }
        out.push(pystr_to_vec(&item)?);
    }
    Ok(Some(out))
}

fn inner_any<'py>(
    py: Python<'py>,
    strings: &Bound<'py, PyAny>,
    open: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyAny>> {
    if open.is_instance_of::<PyString>() {
        if let Some(list) = plain_strings(strings)? {
            let r = regexopt::regex_opt_inner(&list, &pystr_to_vec(open)?).map_err(regexopt_err)?;
            return Ok(pystr_from_slice(py, &r)?.into_any());
        }
    }
    g_inner(py, strings, open, 0)
}

#[doc = r####"Given an iterable of strings, returns the longest common leading substring"####]
#[pyfunction]
fn commonprefix<'py>(py: Python<'py>, m: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    if let Some(list) = plain_strings(m)? {
        let r = regexopt::commonprefix(&list);
        return Ok(pystr_from_slice(py, &r)?.into_any());
    }
    g_commonprefix(py, m)
}

#[pyfunction]
fn make_charset<'py>(py: Python<'py>, letters: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    g_make_charset(py, letters)
}

#[doc = r####"Return a regex that matches any string in the sorted list of strings."####]
#[pyfunction]
fn regex_opt_inner<'py>(
    py: Python<'py>,
    strings: &Bound<'py, PyAny>,
    open_paren: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyAny>> {
    inner_any(py, strings, open_paren)
}

#[doc = r####"Return a compiled regex that matches any string in the given list.

    The strings to match must be literal strings, not regexes.  They will be
    regex-escaped.

    *prefix* and *suffix* are pre- and appended to the final regex.
    "####]
#[pyfunction]
#[pyo3(signature = (strings, prefix=Arg(None), suffix=Arg(None)))]
fn regex_opt<'py>(
    py: Python<'py>,
    strings: &Bound<'py, PyAny>,
    prefix: Arg<'py>,
    suffix: Arg<'py>,
) -> PyResult<Bound<'py, PyAny>> {
    let empty = py_str(py, "").into_any();
    let prefix = prefix.or(&empty);
    let suffix = suffix.or(&empty);
    let set = builtin(py, "set")?.call1((strings,))?;
    let sorted = builtin(py, "sorted")?.call1((set,))?;
    let inner = inner_any(py, &sorted, &py_str(py, "(").into_any())?;
    prefix.add(inner)?.add(suffix)
}

fn register_regexopt(mods: &Mods<'_>) -> PyResult<()> {
    let py = mods.root().py();
    let m = mods.get("regexopt");
    let cs = RePattern::compile("[\\[\\^\\\\\\-\\]]", 0)?;
    m.add("CS_ESCAPE", Bound::new(py, cs)?)?;
    let first = pyo3::types::PyCFunction::new_closure(
        py,
        None,
        None,
        |args: &Bound<'_, PyTuple>, _k: Option<&Bound<'_, PyDict>>| {
            if args.len() != 1 {
                return Err(PyTypeError::new_err("itemgetter expected 1 argument"));
            }
            args.get_item(0)?.get_item(0).map(Bound::unbind)
        },
    )?;
    m.add("FIRST_ELEMENT", first)?;
    m.add_function(wrap_pyfunction!(commonprefix, m)?)?;
    m.add_function(wrap_pyfunction!(make_charset, m)?)?;
    m.add_function(wrap_pyfunction!(regex_opt_inner, m)?)?;
    m.add_function(wrap_pyfunction!(regex_opt, m)?)?;
    Ok(())
}

// ---------------------------------------------------------------- plugin

static ENTRY_POINT_CACHE: OnceLock<Py<PyDict>> = OnceLock::new();

#[pyfunction]
fn iter_entry_points<'py>(
    py: Python<'py>,
    group_name: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyAny>> {
    let cache = ENTRY_POINT_CACHE
        .get_or_init(|| PyDict::new(py).unbind())
        .bind(py);
    if let Some(hit) = cache.get_item(group_name)? {
        return Ok(hit);
    }
    // The integrity gate refuses `importlib.metadata` (see out/differences),
    // so no entry points are ever found: the result is an empty `EntryPoints`.
    let selected = PyTuple::empty(py).into_any();
    cache.set_item(group_name, &selected)?;
    Ok(selected)
}

/// What the `find_plugin_*` generators yield.
#[pyclass(name = "generator", module = "builtins")]
struct PluginIter {
    group: &'static str,
    named: bool,
    inner: Option<Py<PyAny>>,
}

#[pymethods]
impl PluginIter {
    fn __iter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> {
        slf
    }

    fn __next__(&mut self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        if self.inner.is_none() {
            let eps = iter_entry_points(py, &py_str(py, self.group).into_any())?;
            self.inner = Some(builtin(py, "iter")?.call1((eps,))?.unbind());
        }
        let Some(it) = self.inner.as_ref() else {
            return Err(PyStopIteration::new_err(()));
        };
        let ep = match builtin(py, "next")?.call1((it.bind(py),)) {
            Ok(ep) => ep,
            Err(e) => {
                if e.is_instance_of::<PyStopIteration>(py) {
                    self.inner = Some(builtin(py, "iter")?.call1((PyTuple::empty(py),))?.unbind());
                }
                return Err(e);
            }
        };
        let loaded = ep.call_method0("load")?;
        if self.named {
            let name = ep.getattr("name")?;
            Ok(PyTuple::new(py, [name, loaded])?.into_any().unbind())
        } else {
            Ok(loaded.unbind())
        }
    }
}

macro_rules! plugin_finder {
    ($name:ident, $group:literal, $named:literal) => {
        #[pyfunction]
        fn $name() -> PluginIter {
            PluginIter {
                group: $group,
                named: $named,
                inner: None,
            }
        }
    };
}

plugin_finder!(find_plugin_lexers, "pygments.lexers", false);
plugin_finder!(find_plugin_formatters, "pygments.formatters", true);
plugin_finder!(find_plugin_styles, "pygments.styles", true);
plugin_finder!(find_plugin_filters, "pygments.filters", true);

fn register_plugin(mods: &Mods<'_>) -> PyResult<()> {
    let m = mods.get("plugin");
    m.add("LEXER_ENTRY_POINT", "pygments.lexers")?;
    m.add("FORMATTER_ENTRY_POINT", "pygments.formatters")?;
    m.add("STYLE_ENTRY_POINT", "pygments.styles")?;
    m.add("FILTER_ENTRY_POINT", "pygments.filters")?;
    // Warm the cache, so the first `find_plugin_*` call finds it filled.
    for group in [
        "pygments.lexers",
        "pygments.formatters",
        "pygments.styles",
        "pygments.filters",
    ] {
        iter_entry_points(m.py(), &py_str(m.py(), group).into_any())?;
    }
    m.add_function(wrap_pyfunction!(iter_entry_points, m)?)?;
    m.add_function(wrap_pyfunction!(find_plugin_lexers, m)?)?;
    m.add_function(wrap_pyfunction!(find_plugin_formatters, m)?)?;
    m.add_function(wrap_pyfunction!(find_plugin_styles, m)?)?;
    m.add_function(wrap_pyfunction!(find_plugin_filters, m)?)?;
    Ok(())
}

/// Adds this task's classes, functions and constants to their modules.
pub fn register(mods: &Mods<'_>) -> PyResult<()> {
    register_token(mods)?;
    register_unistring(mods)?;
    register_console(mods)?;
    register_modeline(mods)?;
    register_regexopt(mods)?;
    register_plugin(mods)?;
    register_top_level_placeholders(mods)?;
    Ok(())
}

/// The root's frozen `__all__` names `lex`, `format` and `highlight`, so the
/// star import in the package `__init__` fails until they exist. The
/// `top_level` task registers later and replaces these placeholders.
fn register_top_level_placeholders(mods: &Mods<'_>) -> PyResult<()> {
    #[pyo3::pyfunction]
    #[pyo3(signature = (*_args, **_kwargs))]
    fn placeholder(
        _args: &Bound<'_, pyo3::types::PyTuple>,
        _kwargs: Option<&Bound<'_, pyo3::types::PyDict>>,
    ) -> PyResult<()> {
        Err(pyo3::exceptions::PyNotImplementedError::new_err(
            "provided by the top_level task",
        ))
    }
    let root = mods.root();
    for name in ["lex", "format", "highlight"] {
        let f = pyo3::wrap_pyfunction!(placeholder, root)?;
        root.add(name, f)?;
    }
    Ok(())
}
