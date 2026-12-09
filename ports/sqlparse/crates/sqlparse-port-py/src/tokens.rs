//! Python bindings for `sqlparse.tokens`: the `_TokenType` tuple subclass and the
//! token-type constants.

use pyo3::exceptions::PyAttributeError;
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::{PyCFunction, PyDict, PyString, PyTuple};
use sqlparse_port_core::TokenType;

static TOKEN_CLASS: PyOnceLock<Py<PyAny>> = PyOnceLock::new();
static ROOT: PyOnceLock<Py<PyAny>> = PyOnceLock::new();

const MODULE: &str = "sqlparse.tokens";

#[derive(Clone, Copy)]
enum Kind {
    Contains,
    GetAttr,
    Repr,
}

/// Descriptor that binds one of the `_TokenType` special methods.
#[pyclass(name = "_Method", module = "sqlparse.tokens", frozen)]
struct Method {
    kind: Kind,
}

#[pymethods]
impl Method {
    fn __get__(
        slf: Bound<'_, Self>,
        instance: Option<Bound<'_, PyAny>>,
        _owner: Option<Bound<'_, PyAny>>,
    ) -> PyResult<Py<PyAny>> {
        let py = slf.py();
        let Some(obj) = instance.filter(|o| !o.is_none()) else {
            return Ok(slf.into_any().unbind());
        };
        let kind = slf.get().kind;
        let obj = obj.unbind();
        let f = PyCFunction::new_closure(
            py,
            None,
            None,
            move |args: &Bound<'_, PyTuple>,
                  _kw: Option<&Bound<'_, PyDict>>|
                  -> PyResult<Py<PyAny>> {
                let py = args.py();
                let this = obj.bind(py);
                match kind {
                    Kind::Contains => contains(this, &args.get_item(0)?),
                    Kind::GetAttr => get_attr(this, &args.get_item(0)?.extract::<String>()?),
                    Kind::Repr => repr(this),
                }
            },
        )?;
        Ok(f.into_any().unbind())
    }
}

fn contains(this: &Bound<'_, PyAny>, item: &Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    let py = this.py();
    let result = if item.is_none() {
        false
    } else if this.is(item) {
        true
    } else {
        let n = this.len()?;
        let head = item.get_item(pyo3::types::PySlice::new(py, 0, n as isize, 1))?;
        head.eq(this)?
    };
    Ok(pyo3::types::PyBool::new(py, result)
        .to_owned()
        .into_any()
        .unbind())
}

fn get_attr(this: &Bound<'_, PyAny>, name: &str) -> PyResult<Py<PyAny>> {
    let py = this.py();
    if name.starts_with("__") {
        return Err(PyAttributeError::new_err(
            "'super' object has no attribute '__getattr__'",
        ));
    }
    let suffix = PyTuple::new(py, [name])?;
    let joined = this.add(suffix)?;
    let class = TOKEN_CLASS
        .get(py)
        .ok_or_else(|| PyAttributeError::new_err("token class missing"))?;
    let new = class.bind(py).call1((joined,))?;
    this.setattr(name, &new)?;
    new.setattr("parent", this)?;
    Ok(new.unbind())
}

fn repr(this: &Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    let py = this.py();
    let mut out = String::from("Token");
    for part in this.try_iter()? {
        out.push('.');
        out.push_str(&part?.extract::<String>()?);
    }
    Ok(PyString::new(py, &out).into_any().unbind())
}

/// The root `Token` object of the token-type tree.
///
/// # Errors
/// Fails if the module was not initialised.
pub fn root(py: Python<'_>) -> PyResult<Bound<'_, PyAny>> {
    ROOT.get(py)
        .map(|r| r.bind(py).clone())
        .ok_or_else(|| PyAttributeError::new_err("sqlparse.tokens is not initialised"))
}

/// Python token-type object for a core token type (identity-stable).
///
/// # Errors
/// Propagates attribute errors.
pub fn to_py<'py>(py: Python<'py>, tt: TokenType) -> PyResult<Bound<'py, PyAny>> {
    let mut cur = root(py)?;
    for seg in tt.path() {
        cur = cur.getattr(*seg)?;
    }
    Ok(cur)
}

/// Whether `obj` is an instance of `_TokenType`.
pub fn is_token_type(obj: &Bound<'_, PyAny>) -> PyResult<bool> {
    match TOKEN_CLASS.get(obj.py()) {
        Some(c) => obj.is_instance(c.bind(obj.py())),
        None => Ok(false),
    }
}

/// Fill the module `tokens`.
pub fn populate(module: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = module.py();
    module.setattr("__name__", "sqlparse.tokens")?;
    let builtins = py.import("builtins")?;
    let dict = PyDict::new(py);
    dict.set_item("__module__", MODULE)?;
    dict.set_item("parent", py.None())?;
    for (name, kind) in [
        ("__contains__", Kind::Contains),
        ("__getattr__", Kind::GetAttr),
        ("__repr__", Kind::Repr),
    ] {
        dict.set_item(name, Bound::new(py, Method { kind })?)?;
    }
    let tuple_type = builtins.getattr("tuple")?;
    let class =
        builtins
            .getattr("type")?
            .call1(("_TokenType", PyTuple::new(py, [tuple_type])?, dict))?;
    let root = class.call0()?;
    // Only the first initialisation wins; a second import reuses the same objects.
    let _ = TOKEN_CLASS.set(py, class.clone().unbind());
    let _ = ROOT.set(py, root.clone().unbind());
    let class = TOKEN_CLASS
        .get(py)
        .map(|c| c.bind(py).clone())
        .unwrap_or(class);
    let root = self::root(py)?;
    module.add("_TokenType", class)?;
    module.add("Token", &root)?;
    let get = |path: &[&str]| -> PyResult<Bound<'_, PyAny>> {
        let mut cur = root.clone();
        for seg in path {
            cur = cur.getattr(*seg)?;
        }
        Ok(cur)
    };
    let entries: [(&str, &[&str]); 21] = [
        ("Text", &["Text"]),
        ("Whitespace", &["Text", "Whitespace"]),
        ("Newline", &["Text", "Whitespace", "Newline"]),
        ("Error", &["Error"]),
        ("Other", &["Other"]),
        ("Keyword", &["Keyword"]),
        ("Name", &["Name"]),
        ("Literal", &["Literal"]),
        ("String", &["Literal", "String"]),
        ("Number", &["Literal", "Number"]),
        ("Punctuation", &["Punctuation"]),
        ("Operator", &["Operator"]),
        ("Comparison", &["Operator", "Comparison"]),
        ("Wildcard", &["Wildcard"]),
        ("Comment", &["Comment"]),
        ("Assignment", &["Assignment"]),
        ("Generic", &["Generic"]),
        ("Command", &["Generic", "Command"]),
        ("DML", &["Keyword", "DML"]),
        ("DDL", &["Keyword", "DDL"]),
        ("CTE", &["Keyword", "CTE"]),
    ];
    for (name, path) in entries {
        let value = get(path)?;
        module.add(name, value)?;
        if name == "Command" {
            root.setattr("Token", &root)?;
            root.setattr("String", module.getattr("String")?)?;
            root.setattr("Number", module.getattr("Number")?)?;
        }
    }
    Ok(())
}
