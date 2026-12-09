//! Python bindings for `formatter`.

use pyo3::prelude::*;
use pyo3::types::{PyDict, PyString};

use crate::exceptions::SQLParseError;
use crate::top;

fn err<T>(msg: String) -> PyResult<T> {
    Err(SQLParseError::new_err(msg))
}

/// Python's `x in [a, b, ...]`: identity first, then `==`.
fn in_list(x: &Bound<'_, PyAny>, candidates: &[Bound<'_, PyAny>]) -> PyResult<bool> {
    for c in candidates {
        if x.is(c) || x.eq(c)? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn get<'py>(
    options: &Bound<'py, PyAny>,
    key: &str,
    default: Option<Bound<'py, PyAny>>,
) -> PyResult<Bound<'py, PyAny>> {
    match default {
        Some(d) => options.call_method1("get", (key, d)),
        None => options.call_method1("get", (key,)),
    }
}

fn py_bool<'py>(py: Python<'py>, b: bool) -> PyResult<Bound<'py, PyAny>> {
    Ok(pyo3::types::PyBool::new(py, b).to_owned().into_any())
}

fn repr(x: &Bound<'_, PyAny>) -> PyResult<String> {
    x.repr()?.extract()
}

/// `int(x)` with `except (ValueError, TypeError)` mapped to `None`.
fn to_int<'py>(py: Python<'py>, x: &Bound<'py, PyAny>) -> PyResult<Option<Bound<'py, PyAny>>> {
    match py.import("builtins")?.getattr("int")?.call1((x,)) {
        Ok(v) => Ok(Some(v)),
        Err(e)
            if e.is_instance_of::<pyo3::exceptions::PyValueError>(py)
                || e.is_instance_of::<pyo3::exceptions::PyTypeError>(py) =>
        {
            Ok(None)
        }
        Err(e) => Err(e),
    }
}

fn check_bool<'py>(
    py: Python<'py>,
    options: &Bound<'py, PyAny>,
    key: &str,
    message: impl Fn(&str) -> String,
) -> PyResult<Bound<'py, PyAny>> {
    let v = get(options, key, Some(py_bool(py, false)?))?;
    let bools = [py_bool(py, true)?, py_bool(py, false)?];
    if !in_list(&v, &bools)? {
        return err(message(&repr(&v)?));
    }
    Ok(v)
}

fn case_check(options: &Bound<'_, PyAny>, key: &str, label: &str) -> PyResult<()> {
    let py = options.py();
    let v = get(options, key, None)?;
    let allowed = [
        py.None().into_bound(py),
        PyString::new(py, "upper").into_any(),
        PyString::new(py, "lower").into_any(),
        PyString::new(py, "capitalize").into_any(),
    ];
    if !in_list(&v, &allowed)? {
        return err(format!("{label}: {}", repr(&v)?));
    }
    Ok(())
}

/// Validates options.
#[pyfunction]
pub fn validate_options<'py>(options: Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    let py = options.py();
    let true_ = py_bool(py, true)?;
    case_check(&options, "keyword_case", "Invalid value for keyword_case")?;
    case_check(
        &options,
        "identifier_case",
        "Invalid value for identifier_case",
    )?;

    let ofrmt = get(&options, "output_format", None)?;
    let allowed = [
        py.None().into_bound(py),
        PyString::new(py, "sql").into_any(),
        PyString::new(py, "python").into_any(),
        PyString::new(py, "php").into_any(),
    ];
    if !in_list(&ofrmt, &allowed)? {
        return err(format!("Unknown output format: {}", repr(&ofrmt)?));
    }

    check_bool(py, &options, "strip_comments", |r| {
        format!("Invalid value for strip_comments: {r}")
    })?;
    check_bool(py, &options, "use_space_around_operators", |r| {
        format!("Invalid value for use_space_around_operators: {r}")
    })?;
    check_bool(py, &options, "strip_whitespace", |r| {
        format!("Invalid value for strip_whitespace: {r}")
    })?;

    let truncate = get(&options, "truncate_strings", None)?;
    if !truncate.is_none() {
        let Some(n) = to_int(py, &truncate)? else {
            return err(format!(
                "Invalid value for truncate_strings: {}",
                repr(&truncate)?
            ));
        };
        if n.le(1)? {
            return err(format!("Invalid value for truncate_strings: {}", repr(&n)?));
        }
        options.set_item("truncate_strings", &n)?;
        let ch = get(
            &options,
            "truncate_char",
            Some(PyString::new(py, "[...]").into_any()),
        )?;
        options.set_item("truncate_char", ch)?;
    }

    let indent_columns = check_bool(py, &options, "indent_columns", |r| {
        format!("Invalid value for indent_columns: {r}")
    })?;
    if indent_columns.is_truthy()? {
        options.set_item("reindent", &true_)?;
    }
    options.set_item("indent_columns", &indent_columns)?;

    let reindent = get(&options, "reindent", Some(py_bool(py, false)?))?;
    let bools = [py_bool(py, true)?, py_bool(py, false)?];
    if !in_list(&reindent, &bools)? {
        return err(format!("Invalid value for reindent: {}", repr(&reindent)?));
    } else if reindent.is_truthy()? {
        options.set_item("strip_whitespace", &true_)?;
    }

    let aligned = get(&options, "reindent_aligned", Some(py_bool(py, false)?))?;
    if !in_list(&aligned, &bools)? {
        // Upstream bug: formats `reindent`, not `reindent_aligned`.
        return err(format!(
            "Invalid value for reindent_aligned: {}",
            repr(&reindent)?
        ));
    } else if aligned.is_truthy()? {
        options.set_item("strip_whitespace", &true_)?;
    }

    let iaf = check_bool(py, &options, "indent_after_first", |r| {
        format!("Invalid value for indent_after_first: {r}")
    })?;
    options.set_item("indent_after_first", &iaf)?;

    let tabs = check_bool(py, &options, "indent_tabs", |r| {
        format!("Invalid value for indent_tabs: {r}")
    })?;
    if tabs.is_truthy()? {
        options.set_item("indent_char", "\t")?;
    } else {
        options.set_item("indent_char", " ")?;
    }

    let width = get(
        &options,
        "indent_width",
        Some(2i64.into_pyobject(py)?.into_any()),
    )?;
    let Some(width) = to_int(py, &width)? else {
        return err("indent_width requires an integer".to_string());
    };
    if width.lt(1)? {
        return err("indent_width requires a positive integer".to_string());
    }
    options.set_item("indent_width", &width)?;

    let wrap = get(
        &options,
        "wrap_after",
        Some(0i64.into_pyobject(py)?.into_any()),
    )?;
    let Some(wrap) = to_int(py, &wrap)? else {
        return err("wrap_after requires an integer".to_string());
    };
    if wrap.lt(0)? {
        return err("wrap_after requires a positive integer".to_string());
    }
    options.set_item("wrap_after", &wrap)?;

    for key in ["comma_first", "compact"] {
        let v = get(&options, key, Some(py_bool(py, false)?))?;
        if !in_list(&v, &bools)? {
            return err(format!("{key} requires a boolean value"));
        }
        options.set_item(key, &v)?;
    }

    let mut rm = get(&options, "right_margin", None)?;
    if !rm.is_none() {
        let Some(n) = to_int(py, &rm)? else {
            return err("right_margin requires an integer".to_string());
        };
        if n.lt(10)? {
            return err("right_margin requires an integer > 10".to_string());
        }
        rm = n;
    }
    options.set_item("right_margin", rm)?;
    Ok(options)
}

fn append(stack: &Bound<'_, PyAny>, list: &str, item: Bound<'_, PyAny>) -> PyResult<()> {
    stack.getattr(list)?.call_method1("append", (item,))?;
    Ok(())
}

/// Setup and return a filter stack.
#[pyfunction]
pub fn build_filter_stack<'py>(
    stack: Bound<'py, PyAny>,
    options: Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyAny>> {
    let py = stack.py();
    let filters = top::root(py)?.getattr("filters")?;
    let opt = |k: &str| get(&options, k, None);
    let item = |k: &str| options.get_item(k);
    let truthy = |k: &str| -> PyResult<bool> { opt(k)?.is_truthy() };

    if truthy("keyword_case")? {
        let f = filters
            .getattr("KeywordCaseFilter")?
            .call1((item("keyword_case")?,))?;
        append(&stack, "preprocess", f)?;
    }
    if truthy("identifier_case")? {
        let f = filters
            .getattr("IdentifierCaseFilter")?
            .call1((item("identifier_case")?,))?;
        append(&stack, "preprocess", f)?;
    }
    if truthy("truncate_strings")? {
        let kw = PyDict::new(py);
        kw.set_item("width", item("truncate_strings")?)?;
        kw.set_item("char", item("truncate_char")?)?;
        let f = filters
            .getattr("TruncateStringFilter")?
            .call((), Some(&kw))?;
        append(&stack, "preprocess", f)?;
    }
    if truthy("use_space_around_operators")? {
        stack.call_method0("enable_grouping")?;
        let f = filters.getattr("SpacesAroundOperatorsFilter")?.call0()?;
        append(&stack, "stmtprocess", f)?;
    }
    if truthy("strip_comments")? {
        stack.call_method0("enable_grouping")?;
        let f = filters.getattr("StripCommentsFilter")?.call0()?;
        append(&stack, "stmtprocess", f)?;
    }
    if truthy("strip_whitespace")? || truthy("reindent")? {
        stack.call_method0("enable_grouping")?;
        let f = filters.getattr("StripWhitespaceFilter")?.call0()?;
        append(&stack, "stmtprocess", f)?;
    }
    if truthy("reindent")? {
        stack.call_method0("enable_grouping")?;
        let kw = PyDict::new(py);
        kw.set_item("char", item("indent_char")?)?;
        kw.set_item("width", item("indent_width")?)?;
        kw.set_item("indent_after_first", item("indent_after_first")?)?;
        kw.set_item("indent_columns", item("indent_columns")?)?;
        kw.set_item("wrap_after", item("wrap_after")?)?;
        kw.set_item("comma_first", item("comma_first")?)?;
        kw.set_item("compact", item("compact")?)?;
        let f = filters.getattr("ReindentFilter")?.call((), Some(&kw))?;
        append(&stack, "stmtprocess", f)?;
    }
    if truthy("reindent_aligned")? {
        stack.call_method0("enable_grouping")?;
        let kw = PyDict::new(py);
        kw.set_item("char", item("indent_char")?)?;
        let f = filters
            .getattr("AlignedIndentFilter")?
            .call((), Some(&kw))?;
        append(&stack, "stmtprocess", f)?;
    }
    if truthy("right_margin")? {
        stack.call_method0("enable_grouping")?;
        let kw = PyDict::new(py);
        kw.set_item("width", item("right_margin")?)?;
        let f = filters.getattr("RightMarginFilter")?.call((), Some(&kw))?;
        append(&stack, "stmtprocess", f)?;
    }
    if truthy("output_format")? {
        let frmt = item("output_format")?;
        let lowered = frmt.call_method0("lower")?;
        let php = PyString::new(py, "php").into_any();
        let python = PyString::new(py, "python").into_any();
        let fltr = if lowered.eq(&php)? {
            Some(filters.getattr("OutputPHPFilter")?.call0()?)
        } else if lowered.eq(&python)? {
            Some(filters.getattr("OutputPythonFilter")?.call0()?)
        } else {
            None
        };
        if let Some(f) = fltr {
            append(&stack, "postprocess", f)?;
        }
    }
    Ok(stack)
}

/// Fill the module `formatter`.
pub fn populate(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.setattr("__name__", "sqlparse.formatter")?;
    module.add_function(wrap_pyfunction!(validate_options, module)?)?;
    module.add_function(wrap_pyfunction!(build_filter_stack, module)?)?;
    Ok(())
}
