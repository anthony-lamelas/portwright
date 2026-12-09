//! Python layer of plan task `formatters_terminal`: `pygments.formatters.terminal`
//! and `pygments.formatters.terminal256`.

use std::sync::OnceLock;

use pygments_port_core::formatters_terminal as core;
use pyo3::exceptions::{PyKeyError, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList, PySlice, PyString, PyTuple};

use super::formatters_basic::Formatter;
use crate::Mods;

struct Own {
    util: Py<PyAny>,
    console: Py<PyAny>,
    style: Py<PyAny>,
    token: Py<PyAny>,
    formatter: Py<PyAny>,
    terminal: Py<PyAny>,
}

static OWN: OnceLock<Own> = OnceLock::new();

fn own() -> PyResult<&'static Own> {
    OWN.get()
        .ok_or_else(|| pyo3::exceptions::PyRuntimeError::new_err("formatters not registered"))
}

const TERMINAL_DOC: &str = "\n    Format tokens with ANSI color sequences, for output in a text console.\n    Color sequences are terminated at newlines, so that paging the output\n    works correctly.\n\n    The `get_style_defs()` method doesn't do anything special since there is\n    no support for common styles.\n\n    Options accepted:\n\n    `bg`\n        Set to ``\"light\"`` or ``\"dark\"`` depending on the terminal's background\n        (default: ``\"light\"``).\n\n    `colorscheme`\n        A dictionary mapping token types to (lightbg, darkbg) color names or\n        ``None`` (default: ``None`` = use builtin colorscheme).\n\n    `linenos`\n        Set to ``True`` to have line numbers on the terminal output as well\n        (default: ``False`` = no line numbers).\n    ";
const T256_DOC: &str = "\n    Format tokens with ANSI color sequences, for output in a 256-color\n    terminal or console.  Like in `TerminalFormatter` color sequences\n    are terminated at newlines, so that paging the output works correctly.\n\n    The formatter takes colors from a style defined by the `style` option\n    and converts them to nearest ANSI 256-color escape sequences. Bold and\n    underline attributes from the style are preserved (and displayed).\n\n    .. versionadded:: 0.9\n\n    .. versionchanged:: 2.2\n       If the used style defines foreground colors in the form ``#ansi*``, then\n       `Terminal256Formatter` will map these to non extended foreground color.\n       See :ref:`AnsiTerminalStyle` for more information.\n\n    .. versionchanged:: 2.4\n       The ANSI color names have been updated with names that are easier to\n       understand and align with colornames of other projects and terminals.\n       See :ref:`this table <new-ansi-color-names>` for more information.\n\n\n    Options accepted:\n\n    `style`\n        The style to use, can be a string or a Style subclass (default:\n        ``'default'``).\n\n    `linenos`\n        Set to ``True`` to have line numbers on the terminal output as well\n        (default: ``False`` = no line numbers).\n    ";
const TC_DOC: &str = "\n    Format tokens with ANSI color sequences, for output in a true-color\n    terminal or console.  Like in `TerminalFormatter` color sequences\n    are terminated at newlines, so that paging the output works correctly.\n\n    .. versionadded:: 2.1\n\n    Options accepted:\n\n    `style`\n        The style to use, can be a string or a Style subclass (default:\n        ``'default'``).\n    ";

fn builtin<'py>(py: Python<'py>, name: &str) -> PyResult<Bound<'py, PyAny>> {
    py.import("builtins")?.getattr(name)
}

/// `for a, b in iterable` unpacking of one item.
fn unpack2<'py>(item: &Bound<'py, PyAny>) -> PyResult<(Bound<'py, PyAny>, Bound<'py, PyAny>)> {
    let Ok(mut it) = item.try_iter() else {
        let name = item.get_type().name()?;
        return Err(PyTypeError::new_err(format!(
            "cannot unpack non-iterable {name} object"
        )));
    };
    let mut got = Vec::with_capacity(2);
    for _ in 0..2 {
        match it.next() {
            Some(v) => got.push(v?),
            None => break,
        }
    }
    if got.len() < 2 {
        return Err(PyValueError::new_err(format!(
            "not enough values to unpack (expected 2, got {})",
            got.len()
        )));
    }
    if it.next().transpose()?.is_some() {
        return Err(PyValueError::new_err(
            "too many values to unpack (expected 2)",
        ));
    }
    let b = got.pop();
    let a = got.pop();
    match (a, b) {
        (Some(a), Some(b)) => Ok((a, b)),
        _ => Err(PyValueError::new_err("unpack failed")),
    }
}

fn reduce<'py>(slf: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyTuple>> {
    let py = slf.py();
    let new = builtin(py, "object")?
        .call0()?
        .call_method1("__reduce_ex__", (2,))?
        .get_item(0)?;
    let state = slf.getattr("__dict__")?;
    let state = if state.is_truthy()? {
        state
    } else {
        py.None().into_bound(py)
    };
    PyTuple::new(
        py,
        [new, PyTuple::new(py, [slf.get_type()])?.into_any(), state],
    )
}

fn options_or_empty<'py>(
    py: Python<'py>,
    options: Option<&Bound<'py, PyDict>>,
) -> Bound<'py, PyDict> {
    match options {
        Some(o) => o.clone(),
        None => PyDict::new(py),
    }
}

fn base_init(slf: &Bound<'_, PyAny>, options: &Bound<'_, PyDict>) -> PyResult<()> {
    let py = slf.py();
    let cls = own()?.formatter.bind(py).getattr("Formatter")?;
    cls.getattr("__init__")?
        .call((slf,), Some(options))
        .map(|_| ())
}

fn write_lineno(slf: &Bound<'_, PyAny>, outfile: &Bound<'_, PyAny>) -> PyResult<()> {
    let py = slf.py();
    let n = slf.getattr("_lineno")?.add(1)?;
    slf.setattr("_lineno", &n)?;
    let prefix = if n.ne(1)? { "\n" } else { "" };
    let s = PyString::new(py, "%s%04d: ")
        .rem(PyTuple::new(py, [PyString::new(py, prefix).into_any(), n])?)?;
    outfile.call_method1("write", (s,))?;
    Ok(())
}

// ---------------------------------------------------------------- TerminalFormatter

#[pyclass(extends=Formatter, subclass, dict, weakref, name = "TerminalFormatter")]
struct TerminalFormatter;

#[pymethods]
impl TerminalFormatter {
    #[new]
    #[pyo3(signature = (*_args, **_kwargs))]
    fn new(
        _args: &Bound<'_, PyTuple>,
        _kwargs: Option<&Bound<'_, PyDict>>,
    ) -> PyClassInitializer<Self> {
        PyClassInitializer::from(Formatter).add_subclass(Self)
    }

    #[classattr]
    fn name() -> &'static str {
        "Terminal"
    }
    #[classattr]
    fn aliases() -> Vec<&'static str> {
        vec!["terminal", "console"]
    }
    #[classattr]
    fn filenames() -> Vec<&'static str> {
        vec![]
    }

    #[pyo3(signature = (**options))]
    fn __init__(slf: &Bound<'_, Self>, options: Option<&Bound<'_, PyDict>>) -> PyResult<()> {
        let py = slf.py();
        let options = options_or_empty(py, options);
        let o = own()?;
        base_init(slf.as_any(), &options)?;
        let choices = PyList::new(py, ["light", "dark"])?;
        let bg = o
            .util
            .bind(py)
            .getattr("get_choice_opt")?
            .call1((&options, "bg", choices, "light"))?;
        slf.setattr("darkbg", bg.eq("dark")?)?;
        let cs = options.get_item("colorscheme")?;
        let cs = match cs {
            Some(c) if c.is_truthy()? => c,
            _ => o.terminal.bind(py).getattr("TERMINAL_COLORS")?,
        };
        slf.setattr("colorscheme", cs)?;
        let linenos = match options.get_item("linenos")? {
            Some(v) => v,
            None => false.into_pyobject(py)?.to_owned().into_any(),
        };
        slf.setattr("linenos", linenos)?;
        slf.setattr("_lineno", 0)?;
        Ok(())
    }

    fn format<'py>(
        slf: &Bound<'py, Self>,
        tokensource: &Bound<'py, PyAny>,
        outfile: &Bound<'py, PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let py = slf.py();
        own()?
            .formatter
            .bind(py)
            .getattr("Formatter")?
            .getattr("format")?
            .call1((slf, tokensource, outfile))
    }

    fn _write_lineno(slf: &Bound<'_, Self>, outfile: &Bound<'_, PyAny>) -> PyResult<()> {
        write_lineno(slf.as_any(), outfile)
    }

    fn _get_color<'py>(
        slf: &Bound<'py, Self>,
        ttype: &Bound<'py, PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let cs = slf.getattr("colorscheme")?;
        let mut ttype = ttype.clone();
        let mut colors = cs.call_method1("get", (&ttype,))?;
        while colors.is_none() {
            ttype = ttype.getattr("parent")?;
            colors = cs.call_method1("get", (&ttype,))?;
        }
        colors.get_item(slf.getattr("darkbg")?)
    }

    fn format_unencoded(
        slf: &Bound<'_, Self>,
        tokensource: &Bound<'_, PyAny>,
        outfile: &Bound<'_, PyAny>,
    ) -> PyResult<()> {
        let py = slf.py();
        let ansiformat = own()?.console.bind(py).getattr("ansiformat")?;
        if slf.getattr("linenos")?.is_truthy()? {
            slf.call_method1("_write_lineno", (outfile,))?;
        }
        for item in tokensource.try_iter()? {
            let (ttype, value) = unpack2(&item?)?;
            let color = slf.call_method1("_get_color", (ttype,))?;
            let lines = value.call_method1("splitlines", (true,))?;
            for line in lines.try_iter()? {
                let line = line?;
                let stripped = line.call_method1("rstrip", ("\n",))?;
                if color.is_truthy()? {
                    outfile.call_method1("write", (ansiformat.call1((&color, stripped))?,))?;
                } else {
                    outfile.call_method1("write", (stripped,))?;
                }
                if line.call_method1("endswith", ("\n",))?.is_truthy()? {
                    if slf.getattr("linenos")?.is_truthy()? {
                        slf.call_method1("_write_lineno", (outfile,))?;
                    } else {
                        outfile.call_method1("write", ("\n",))?;
                    }
                }
            }
        }
        if slf.getattr("linenos")?.is_truthy()? {
            outfile.call_method1("write", ("\n",))?;
        }
        Ok(())
    }
}

// ---------------------------------------------------------------- EscapeSequence

#[pyclass(subclass, dict, weakref, name = "EscapeSequence")]
struct EscapeSequence;

fn flag(slf: &Bound<'_, EscapeSequence>, name: &str) -> PyResult<bool> {
    slf.getattr(name)?.is_truthy()
}

fn style_flags(slf: &Bound<'_, EscapeSequence>, attrs: &Bound<'_, PyList>) -> PyResult<()> {
    if flag(slf, "bold")? {
        attrs.append("01")?;
    }
    if flag(slf, "underline")? {
        attrs.append("04")?;
    }
    if flag(slf, "italic")? {
        attrs.append("03")?;
    }
    Ok(())
}

#[pymethods]
impl EscapeSequence {
    #[new]
    #[pyo3(signature = (*_args, **_kwargs))]
    fn new(_args: &Bound<'_, PyTuple>, _kwargs: Option<&Bound<'_, PyDict>>) -> Self {
        Self
    }

    #[pyo3(signature = (fg=None, bg=None, bold=None, underline=None, italic=None))]
    fn __init__(
        slf: &Bound<'_, Self>,
        fg: Option<Bound<'_, PyAny>>,
        bg: Option<Bound<'_, PyAny>>,
        bold: Option<Bound<'_, PyAny>>,
        underline: Option<Bound<'_, PyAny>>,
        italic: Option<Bound<'_, PyAny>>,
    ) -> PyResult<()> {
        let py = slf.py();
        let none = || py.None().into_bound(py);
        let f = || false.into_pyobject(py).map(|b| b.to_owned().into_any());
        slf.setattr("fg", fg.unwrap_or_else(none))?;
        slf.setattr("bg", bg.unwrap_or_else(none))?;
        slf.setattr("bold", bold.map_or_else(f, Ok)?)?;
        slf.setattr("underline", underline.map_or_else(f, Ok)?)?;
        slf.setattr("italic", italic.map_or_else(f, Ok)?)?;
        Ok(())
    }

    fn escape(&self, py: Python<'_>, attrs: &Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
        let n: usize = builtin(py, "len")?.call1((attrs,))?.extract()?;
        if n != 0 {
            let joined = PyString::new(py, ";").call_method1("join", (attrs,))?;
            let s = PyString::new(py, "\x1b[").add(joined)?.add("m")?;
            return Ok(s.unbind());
        }
        Ok(PyString::new(py, "").into_any().unbind())
    }

    fn color_string(slf: &Bound<'_, Self>) -> PyResult<Py<PyAny>> {
        let py = slf.py();
        let o = own()?;
        let ansicolors = o.style.bind(py).getattr("ansicolors")?;
        let codes = o.console.bind(py).getattr("codes")?;
        let attrs = PyList::empty(py);
        let fg = slf.getattr("fg")?;
        if !fg.is_none() {
            if ansicolors.contains(&fg)? {
                let esc = codes.get_item(fg.call_method1("replace", ("ansi", ""))?)?;
                if esc.contains(";01m")? {
                    slf.setattr("bold", true)?;
                }
                attrs.append(esc.get_item(PySlice::new(py, 2, 4, 1))?)?;
            } else {
                attrs.append("38")?;
                attrs.append("5")?;
                attrs.append(PyString::new(py, "%i").rem(&fg)?)?;
            }
        }
        let bg = slf.getattr("bg")?;
        if !bg.is_none() {
            if ansicolors.contains(&bg)? {
                let esc = codes.get_item(bg.call_method1("replace", ("ansi", ""))?)?;
                let n = builtin(py, "int")?.call1((esc.get_item(PySlice::new(py, 2, 4, 1))?,))?;
                attrs.append(builtin(py, "str")?.call1((n.add(10)?,))?)?;
            } else {
                attrs.append("48")?;
                attrs.append("5")?;
                attrs.append(PyString::new(py, "%i").rem(&bg)?)?;
            }
        }
        style_flags(slf, &attrs)?;
        Ok(slf.call_method1("escape", (attrs,))?.unbind())
    }

    fn true_color_string(slf: &Bound<'_, Self>) -> PyResult<Py<PyAny>> {
        let py = slf.py();
        let str_ = builtin(py, "str")?;
        let attrs = PyList::empty(py);
        for (name, code) in [("fg", "38"), ("bg", "48")] {
            let c = slf.getattr(name)?;
            if c.is_truthy()? {
                attrs.append(code)?;
                attrs.append("2")?;
                for i in 0..3 {
                    attrs.append(str_.call1((c.get_item(i)?,))?)?;
                }
            }
        }
        style_flags(slf, &attrs)?;
        Ok(slf.call_method1("escape", (attrs,))?.unbind())
    }

    fn reset_string(slf: &Bound<'_, Self>) -> PyResult<Py<PyAny>> {
        let py = slf.py();
        let attrs = PyList::empty(py);
        if !slf.getattr("fg")?.is_none() {
            attrs.append("39")?;
        }
        if !slf.getattr("bg")?.is_none() {
            attrs.append("49")?;
        }
        if flag(slf, "bold")? || flag(slf, "underline")? || flag(slf, "italic")? {
            attrs.append("00")?;
        }
        Ok(slf.call_method1("escape", (attrs,))?.unbind())
    }

    fn __reduce__<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyTuple>> {
        reduce(slf.as_any())
    }
}

// ---------------------------------------------------------------- Terminal256Formatter

#[pyclass(extends=Formatter, subclass, dict, weakref, name = "Terminal256Formatter")]
struct Terminal256Formatter;

fn int_triple(t: &Bound<'_, PyAny>) -> Option<(i64, i64, i64)> {
    t.extract().ok()
}

#[pymethods]
impl Terminal256Formatter {
    #[new]
    #[pyo3(signature = (*_args, **_kwargs))]
    fn new(
        _args: &Bound<'_, PyTuple>,
        _kwargs: Option<&Bound<'_, PyDict>>,
    ) -> PyClassInitializer<Self> {
        PyClassInitializer::from(Formatter).add_subclass(Self)
    }

    #[classattr]
    fn name() -> &'static str {
        "Terminal256"
    }
    #[classattr]
    fn aliases() -> Vec<&'static str> {
        vec!["terminal256", "console256", "256"]
    }
    #[classattr]
    fn filenames() -> Vec<&'static str> {
        vec![]
    }

    #[pyo3(signature = (**options))]
    fn __init__(slf: &Bound<'_, Self>, options: Option<&Bound<'_, PyDict>>) -> PyResult<()> {
        let py = slf.py();
        let options = options_or_empty(py, options);
        base_init(slf.as_any(), &options)?;
        slf.setattr("xterm_colors", PyList::empty(py))?;
        slf.setattr("best_match", PyDict::new(py))?;
        slf.setattr("style_string", PyDict::new(py))?;
        slf.setattr("usebold", !options.contains("nobold")?)?;
        slf.setattr("useunderline", !options.contains("nounderline")?)?;
        slf.setattr("useitalic", !options.contains("noitalic")?)?;
        slf.call_method0("_build_color_table")?;
        slf.call_method0("_setup_styles")?;
        let linenos = match options.get_item("linenos")? {
            Some(v) => v,
            None => false.into_pyobject(py)?.to_owned().into_any(),
        };
        slf.setattr("linenos", linenos)?;
        slf.setattr("_lineno", 0)?;
        Ok(())
    }

    fn _build_color_table(slf: &Bound<'_, Self>) -> PyResult<()> {
        let list = slf.getattr("xterm_colors")?;
        for t in core::xterm_colors() {
            list.call_method1("append", (t,))?;
        }
        Ok(())
    }

    fn _closest_color(
        slf: &Bound<'_, Self>,
        r: &Bound<'_, PyAny>,
        g: &Bound<'_, PyAny>,
        b: &Bound<'_, PyAny>,
    ) -> PyResult<Py<PyAny>> {
        let py = slf.py();
        let table = slf.getattr("xterm_colors")?;
        // Fast path: plain ints everywhere.
        if let (Ok(r_), Ok(g_), Ok(b_), Ok(rows)) = (
            r.extract::<i64>(),
            g.extract::<i64>(),
            b.extract::<i64>(),
            table.try_iter().and_then(|it| {
                it.map(|x| {
                    x.and_then(|x| {
                        int_triple(&x).ok_or_else(|| PyTypeError::new_err("not a triple"))
                    })
                })
                .collect::<PyResult<Vec<_>>>()
            }),
        ) {
            if let Some(i) = core::closest_color(&rows, r_, g_, b_) {
                return Ok(i.into_pyobject(py)?.into_any().unbind());
            }
        }
        // Generic path, with Python arithmetic.
        let mut distance = (257i64 * 257 * 3).into_pyobject(py)?.into_any();
        let mut found = 0usize;
        for i in 0..256usize {
            let values = table.get_item(i)?;
            let rd = r.sub(values.get_item(0)?)?;
            let gd = g.sub(values.get_item(1)?)?;
            let bd = b.sub(values.get_item(2)?)?;
            let d = rd.mul(&rd)?.add(gd.mul(&gd)?)?.add(bd.mul(&bd)?)?;
            if d.lt(&distance)? {
                found = i;
                distance = d;
            }
        }
        Ok(found.into_pyobject(py)?.into_any().unbind())
    }

    fn _color_index(slf: &Bound<'_, Self>, color: &Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
        let py = slf.py();
        let o = own()?;
        let best = slf.getattr("best_match")?;
        let mut index = best.call_method1("get", (color, py.None()))?;
        let ansicolors = o.style.bind(py).getattr("ansicolors")?;
        if ansicolors.contains(color)? {
            index = color.clone();
            best.set_item(color, &index)?;
        }
        if index.is_none() {
            let text = builtin(py, "str")?.call1((color,))?;
            let rgb = match builtin(py, "int")?.call1((text, 16)) {
                Ok(v) => v,
                Err(e) if e.is_instance_of::<PyValueError>(py) => {
                    0i32.into_pyobject(py)?.into_any()
                }
                Err(e) => return Err(e),
            };
            let mask = 0xff;
            let r = rgb.rshift(16)?.bitand(mask)?;
            let g = rgb.rshift(8)?.bitand(mask)?;
            let b = rgb.bitand(mask)?;
            index = slf.call_method1("_closest_color", (r, g, b))?;
            best.set_item(color, &index)?;
        }
        Ok(index.unbind())
    }

    fn _setup_styles(slf: &Bound<'_, Self>) -> PyResult<()> {
        let py = slf.py();
        let esc_cls = py.get_type::<EscapeSequence>();
        for item in slf.getattr("style")?.try_iter()? {
            let (ttype, ndef) = unpack2(&item?)?;
            let escape = esc_cls.call0()?;
            let get = |k: &str| ndef.get_item(k);
            if get("ansicolor")?.is_truthy()? {
                escape.setattr(
                    "fg",
                    slf.call_method1("_color_index", (get("ansicolor")?,))?,
                )?;
            } else if get("color")?.is_truthy()? {
                escape.setattr("fg", slf.call_method1("_color_index", (get("color")?,))?)?;
            }
            if get("bgansicolor")?.is_truthy()? {
                escape.setattr(
                    "bg",
                    slf.call_method1("_color_index", (get("bgansicolor")?,))?,
                )?;
            } else if get("bgcolor")?.is_truthy()? {
                escape.setattr("bg", slf.call_method1("_color_index", (get("bgcolor")?,))?)?;
            }
            for (opt, key) in [
                ("usebold", "bold"),
                ("useunderline", "underline"),
                ("useitalic", "italic"),
            ] {
                if slf.getattr(opt)?.is_truthy()? && get(key)?.is_truthy()? {
                    escape.setattr(key, true)?;
                }
            }
            let pair = PyTuple::new(
                py,
                [
                    escape.call_method0("color_string")?,
                    escape.call_method0("reset_string")?,
                ],
            )?;
            let key = builtin(py, "str")?.call1((ttype,))?;
            slf.getattr("style_string")?.set_item(key, pair)?;
        }
        Ok(())
    }

    fn _write_lineno(slf: &Bound<'_, Self>, outfile: &Bound<'_, PyAny>) -> PyResult<()> {
        write_lineno(slf.as_any(), outfile)
    }

    fn format<'py>(
        slf: &Bound<'py, Self>,
        tokensource: &Bound<'py, PyAny>,
        outfile: &Bound<'py, PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let py = slf.py();
        own()?
            .formatter
            .bind(py)
            .getattr("Formatter")?
            .getattr("format")?
            .call1((slf, tokensource, outfile))
    }

    fn format_unencoded(
        slf: &Bound<'_, Self>,
        tokensource: &Bound<'_, PyAny>,
        outfile: &Bound<'_, PyAny>,
    ) -> PyResult<()> {
        let py = slf.py();
        let str_ = builtin(py, "str")?;
        if slf.getattr("linenos")?.is_truthy()? {
            slf.call_method1("_write_lineno", (outfile,))?;
        }
        for item in tokensource.try_iter()? {
            let (ttype0, value) = unpack2(&item?)?;
            let mut ttype = ttype0;
            let mut not_found = true;
            while ttype.is_truthy()? && not_found {
                let attempt = || -> PyResult<()> {
                    let key = str_.call1((&ttype,))?;
                    let (on, off) = unpack2(&slf.getattr("style_string")?.get_item(key)?)?;
                    let spl = value.call_method1("split", ("\n",))?;
                    let n: usize = builtin(py, "len")?.call1((&spl,))?.extract()?;
                    for line in spl.get_item(PySlice::new(py, 0, -1, 1))?.try_iter()? {
                        let line = line?;
                        if line.is_truthy()? {
                            outfile.call_method1("write", (on.add(&line)?.add(&off)?,))?;
                        }
                        if slf.getattr("linenos")?.is_truthy()? {
                            slf.call_method1("_write_lineno", (outfile,))?;
                        } else {
                            outfile.call_method1("write", ("\n",))?;
                        }
                    }
                    let last = spl.get_item(n.saturating_sub(1))?;
                    if last.is_truthy()? {
                        outfile.call_method1("write", (on.add(&last)?.add(&off)?,))?;
                    }
                    Ok(())
                };
                match attempt() {
                    Ok(()) => not_found = false,
                    Err(e) if e.is_instance_of::<PyKeyError>(py) => {
                        ttype = ttype.getattr("parent")?;
                    }
                    Err(e) => return Err(e),
                }
            }
            if not_found {
                outfile.call_method1("write", (value,))?;
            }
        }
        if slf.getattr("linenos")?.is_truthy()? {
            outfile.call_method1("write", ("\n",))?;
        }
        Ok(())
    }
}

// ---------------------------------------------------------------- TerminalTrueColorFormatter

#[pyclass(extends=Terminal256Formatter, subclass, dict, weakref, name = "TerminalTrueColorFormatter")]
struct TerminalTrueColorFormatter;

#[pymethods]
impl TerminalTrueColorFormatter {
    #[new]
    #[pyo3(signature = (*_args, **_kwargs))]
    fn new(
        _args: &Bound<'_, PyTuple>,
        _kwargs: Option<&Bound<'_, PyDict>>,
    ) -> PyClassInitializer<Self> {
        PyClassInitializer::from(Formatter)
            .add_subclass(Terminal256Formatter)
            .add_subclass(Self)
    }

    #[classattr]
    fn name() -> &'static str {
        "TerminalTrueColor"
    }
    #[classattr]
    fn aliases() -> Vec<&'static str> {
        vec!["terminal16m", "console16m", "16m"]
    }
    #[classattr]
    fn filenames() -> Vec<&'static str> {
        vec![]
    }

    fn _build_color_table(&self) {}

    fn _color_tuple(&self, py: Python<'_>, color: &Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
        let text = builtin(py, "str")?.call1((color,))?;
        let rgb = match builtin(py, "int")?.call1((text, 16)) {
            Ok(v) => v,
            Err(e) if e.is_instance_of::<PyValueError>(py) => return Ok(py.None()),
            Err(e) => return Err(e),
        };
        let r = rgb.rshift(16)?.bitand(0xff)?;
        let g = rgb.rshift(8)?.bitand(0xff)?;
        let b = rgb.bitand(0xff)?;
        Ok(PyTuple::new(py, [r, g, b])?.into_any().unbind())
    }

    fn _setup_styles(slf: &Bound<'_, Self>) -> PyResult<()> {
        let py = slf.py();
        let esc_cls = py.get_type::<EscapeSequence>();
        for item in slf.getattr("style")?.try_iter()? {
            let (ttype, ndef) = unpack2(&item?)?;
            let escape = esc_cls.call0()?;
            let get = |k: &str| ndef.get_item(k);
            if get("color")?.is_truthy()? {
                escape.setattr("fg", slf.call_method1("_color_tuple", (get("color")?,))?)?;
            }
            if get("bgcolor")?.is_truthy()? {
                escape.setattr("bg", slf.call_method1("_color_tuple", (get("bgcolor")?,))?)?;
            }
            for (opt, key) in [
                ("usebold", "bold"),
                ("useunderline", "underline"),
                ("useitalic", "italic"),
            ] {
                if slf.getattr(opt)?.is_truthy()? && get(key)?.is_truthy()? {
                    escape.setattr(key, true)?;
                }
            }
            let pair = PyTuple::new(
                py,
                [
                    escape.call_method0("true_color_string")?,
                    escape.call_method0("reset_string")?,
                ],
            )?;
            let key = builtin(py, "str")?.call1((ttype,))?;
            slf.getattr("style_string")?.set_item(key, pair)?;
        }
        Ok(())
    }
}

/// Adds this task's classes, functions and constants to their modules.
pub fn register(mods: &Mods<'_>) -> PyResult<()> {
    let py = mods.root().py();
    let tm = mods.get("formatters.terminal");
    let _ = OWN.set(Own {
        util: mods.get("util").clone().into_any().unbind(),
        console: mods.get("console").clone().into_any().unbind(),
        style: mods.get("style").clone().into_any().unbind(),
        token: mods.get("token").clone().into_any().unbind(),
        formatter: mods.get("formatter").clone().into_any().unbind(),
        terminal: tm.clone().into_any().unbind(),
    });
    let o = own()?;
    // TERMINAL_COLORS (keys are token objects).
    let colors = PyDict::new(py);
    for (path, light, dark) in core::TERMINAL_COLORS {
        let mut t = o.token.bind(py).getattr("Token")?;
        for part in path.split('.').filter(|p| !p.is_empty()) {
            t = t.getattr(part)?;
        }
        colors.set_item(t, (*light, *dark))?;
    }
    tm.add("TERMINAL_COLORS", colors)?;
    tm.add_class::<TerminalFormatter>()?;
    tm.getattr("TerminalFormatter")?
        .setattr("__module__", "pygments.formatters.terminal")?;
    tm.add("__all__", vec!["TerminalFormatter"])?;
    tm.getattr("TerminalFormatter")?
        .setattr("__doc__", TERMINAL_DOC)?;

    let t2 = mods.get("formatters.terminal256");
    t2.add_class::<EscapeSequence>()?;
    t2.getattr("EscapeSequence")?
        .setattr("__module__", "pygments.formatters.terminal256")?;
    t2.add_class::<Terminal256Formatter>()?;
    t2.getattr("Terminal256Formatter")?
        .setattr("__module__", "pygments.formatters.terminal256")?;
    t2.add_class::<TerminalTrueColorFormatter>()?;
    t2.getattr("TerminalTrueColorFormatter")?
        .setattr("__module__", "pygments.formatters.terminal256")?;
    t2.add(
        "__all__",
        vec!["Terminal256Formatter", "TerminalTrueColorFormatter"],
    )?;
    t2.getattr("Terminal256Formatter")?
        .setattr("__doc__", T256_DOC)?;
    t2.getattr("TerminalTrueColorFormatter")?
        .setattr("__doc__", TC_DOC)?;
    Ok(())
}
