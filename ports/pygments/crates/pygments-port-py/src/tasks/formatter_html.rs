//! Python layer of plan task `formatter_html`: `pygments.formatters.html`.
//!
//! `HtmlFormatter` has to be a subclass of the Python-visible `Formatter`, so
//! the class is built with `type(...)` out of method descriptors; the
//! generators of the original are small iterator classes.

use std::collections::VecDeque;
use std::sync::OnceLock;

use pygments_port_core::formatter_html as core;
use pyo3::exceptions::{
    PyAttributeError, PyOverflowError, PyRuntimeError, PyStopIteration, PyTypeError, PyValueError,
    PyZeroDivisionError,
};
use pyo3::prelude::*;
use pyo3::types::{PyCFunction, PyDict, PyIterator, PyList, PyString, PyTuple};

use crate::Mods;

struct Own {
    util: Py<PyAny>,
    token: Py<PyAny>,
    formatter: Py<PyAny>,
}

static OWN: OnceLock<Own> = OnceLock::new();

fn own() -> PyResult<&'static Own> {
    OWN.get()
        .ok_or_else(|| PyRuntimeError::new_err("formatters.html not registered"))
}

fn builtin<'py>(py: Python<'py>, name: &str) -> PyResult<Bound<'py, PyAny>> {
    py.import("builtins")?.getattr(name)
}

/// Escape character of the lossless `str` <-> `String` mapping below.
const ESC: char = '\u{10FFFF}';

/// Python `str` -> Rust `String`. Lone surrogates survive as `ESC` followed by
/// a plane-15 private-use char; a genuine `ESC` is doubled.
fn to_rs(s: &Bound<'_, PyString>) -> PyResult<String> {
    let py = s.py();
    if let Ok(t) = s.to_str() {
        if !t.contains(ESC) {
            return Ok(t.to_owned());
        }
    }
    let bytes = s.call_method1("encode", ("utf-32-le", "surrogatepass"))?;
    let raw = bytes.extract::<Vec<u8>>()?;
    let _ = py;
    let mut out = String::with_capacity(raw.len() / 4);
    for c in raw.as_chunks::<4>().0 {
        let cp = u32::from_le_bytes(*c);
        match char::from_u32(cp) {
            Some(ESC) => {
                out.push(ESC);
                out.push(ESC);
            }
            Some(ch) => out.push(ch),
            None => {
                out.push(ESC);
                out.push(char::from_u32(0xF0000 + (cp - 0xD800)).unwrap_or('\u{FFFD}'));
            }
        }
    }
    Ok(out)
}

/// Rust `String` -> Python `str` (inverse of [`to_rs`]).
fn pystr<'py>(py: Python<'py>, s: &str) -> Bound<'py, PyAny> {
    if !s.contains(ESC) {
        return PyString::new(py, s).into_any();
    }
    let mut raw: Vec<u8> = Vec::with_capacity(s.len() * 4);
    let mut it = s.chars();
    while let Some(ch) = it.next() {
        let cp = if ch == ESC {
            match it.next() {
                Some(ESC) | None => ESC as u32,
                Some(n) => (n as u32).wrapping_sub(0xF0000).wrapping_add(0xD800),
            }
        } else {
            ch as u32
        };
        raw.extend_from_slice(&cp.to_le_bytes());
    }
    let bytes = pyo3::types::PyBytes::new(py, &raw);
    bytes
        .call_method1("decode", ("utf-32-le", "surrogatepass"))
        .unwrap_or_else(|_| PyString::new(py, "\u{FFFD}").into_any())
}

/// `str(obj)` as a Rust string (lone surrogates become U+FFFD).
fn sstr(o: &Bound<'_, PyAny>) -> PyResult<String> {
    to_rs(&o.str()?)
}

/// `'; '.join` item: only `str` is accepted, as in CPython.
fn jstr(o: &Bound<'_, PyAny>, idx: usize) -> PyResult<String> {
    if o.is_instance_of::<pyo3::types::PyString>() {
        to_rs(o.cast::<pyo3::types::PyString>()?)
    } else {
        Err(pyo3::exceptions::PyTypeError::new_err(format!(
            "sequence item {idx}: expected str instance, {} found",
            o.get_type().name()?
        )))
    }
}

fn tup<'py>(py: Python<'py>, t: i64, s: &str) -> PyResult<Py<PyAny>> {
    Ok(
        PyTuple::new(py, [t.into_pyobject(py)?.into_any(), pystr(py, s)])?
            .into_any()
            .unbind(),
    )
}

fn truthy(slf: &Bound<'_, PyAny>, name: &str) -> PyResult<bool> {
    slf.getattr(name)?.is_truthy()
}

fn tname(o: &Bound<'_, PyAny>) -> String {
    o.get_type()
        .name()
        .map(|n| n.to_string())
        .unwrap_or_default()
}

/// `prefix + line` where `line` must be a str.
fn concat_str(prefix: &str, line: &Bound<'_, PyAny>) -> PyResult<String> {
    match line.cast::<PyString>() {
        Ok(s) => Ok(format!("{prefix}{}", to_rs(s)?)),
        Err(_) => Err(PyTypeError::new_err(format!(
            "can only concatenate str (not \"{}\") to str",
            tname(line)
        ))),
    }
}

fn unpack2<'py>(item: &Bound<'py, PyAny>) -> PyResult<(Bound<'py, PyAny>, Bound<'py, PyAny>)> {
    let Ok(mut it) = item.try_iter() else {
        return Err(PyTypeError::new_err(format!(
            "cannot unpack non-iterable {} object",
            tname(item)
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

fn get_i64(o: &Bound<'_, PyAny>) -> PyResult<i64> {
    o.extract::<i64>().map_err(|e| {
        if e.is_instance_of::<PyOverflowError>(o.py()) {
            PyOverflowError::new_err("Python int too large to convert to C long")
        } else {
            e
        }
    })
}

// ------------------------------------------------------------------ templates

const CSSFILE_HEAD: &str = "/*\ngenerated by Pygments <https://pygments.org/>\nCopyright 2006-present by the Pygments team.\nLicensed under the BSD license, see LICENSE for details.\n*/\n";

fn cssfile_template(styledefs: &str) -> String {
    format!("{CSSFILE_HEAD}{styledefs}\n")
}

const DOC_FOOTER: &str = "</body>\n</html>\n";

fn doc_header(title: &str, styledefs: &str, encoding: &str) -> String {
    format!(
        "<!DOCTYPE html PUBLIC \"-//W3C//DTD HTML 4.01//EN\"\n   \"http://www.w3.org/TR/html4/strict.dtd\">\n<!--\ngenerated by Pygments <https://pygments.org/>\nCopyright 2006-present by the Pygments team.\nLicensed under the BSD license, see LICENSE for details.\n-->\n<html>\n<head>\n  <title>{title}</title>\n  <meta http-equiv=\"content-type\" content=\"text/html; charset={encoding}\">\n  <style type=\"text/css\">\n{}\n  </style>\n</head>\n<body>\n<h2>{title}</h2>\n\n",
        cssfile_template(styledefs)
    )
}

fn doc_header_external(title: &str, cssfile: &str, encoding: &str) -> String {
    format!(
        "<!DOCTYPE html PUBLIC \"-//W3C//DTD HTML 4.01//EN\"\n   \"http://www.w3.org/TR/html4/strict.dtd\">\n\n<html>\n<head>\n  <title>{title}</title>\n  <meta http-equiv=\"content-type\" content=\"text/html; charset={encoding}\">\n  <link rel=\"stylesheet\" href=\"{cssfile}\" type=\"text/css\">\n</head>\n<body>\n<h2>{title}</h2>\n\n"
    )
}

// ------------------------------------------------------------------ methods

type MethodFn =
    for<'a> fn(&Bound<'a, PyAny>, &[Option<Bound<'a, PyAny>>]) -> PyResult<Bound<'a, PyAny>>;

/// A method descriptor: `Class.method(self, ...)` and `obj.method(...)`.
#[pyclass(name = "function", module = "builtins")]
struct Method {
    name: &'static str,
    params: &'static [&'static str],
    required: usize,
    func: MethodFn,
}

fn call_method(
    m: &Method,
    slf: &Bound<'_, PyAny>,
    args: &[Bound<'_, PyAny>],
    kw: Option<&Bound<'_, PyDict>>,
) -> PyResult<Py<PyAny>> {
    let py = slf.py();
    let qual = format!("HtmlFormatter.{}", m.name);
    if args.len() > m.params.len() {
        let n = m.params.len() + 1;
        return Err(PyTypeError::new_err(format!(
            "{qual}() takes {n} positional argument{} but {} {} given",
            if n == 1 { "" } else { "s" },
            args.len() + 1,
            if args.len() + 1 == 1 { "was" } else { "were" }
        )));
    }
    let mut vals: Vec<Option<Bound<'_, PyAny>>> = vec![None; m.params.len()];
    for (i, a) in args.iter().enumerate() {
        vals[i] = Some(a.clone());
    }
    if let Some(kw) = kw {
        for (k, v) in kw.iter() {
            let key = sstr(&k)?;
            match m.params.iter().position(|p| *p == key) {
                Some(i) => {
                    if vals[i].is_some() {
                        return Err(PyTypeError::new_err(format!(
                            "{qual}() got multiple values for argument '{key}'"
                        )));
                    }
                    vals[i] = Some(v);
                }
                None => {
                    return Err(PyTypeError::new_err(format!(
                        "{qual}() got an unexpected keyword argument '{key}'"
                    )))
                }
            }
        }
    }
    let missing: Vec<&str> = m
        .params
        .iter()
        .take(m.required)
        .zip(vals.iter())
        .filter(|(_, v)| v.is_none())
        .map(|(p, _)| *p)
        .collect();
    if !missing.is_empty() {
        let quoted: Vec<String> = missing.iter().map(|p| format!("'{p}'")).collect();
        let list = match quoted.len() {
            1 => quoted[0].clone(),
            2 => format!("{} and {}", quoted[0], quoted[1]),
            n => format!("{}, and {}", quoted[..n - 1].join(", "), quoted[n - 1]),
        };
        return Err(PyTypeError::new_err(format!(
            "{qual}() missing {} required positional argument{}: {list}",
            missing.len(),
            if missing.len() == 1 { "" } else { "s" }
        )));
    }
    let r = (m.func)(slf, &vals)?;
    let _ = py;
    Ok(r.unbind())
}

#[pymethods]
impl Method {
    fn __get__(
        slf: &Bound<'_, Self>,
        obj: Option<Bound<'_, PyAny>>,
        _owner: Option<Bound<'_, PyAny>>,
    ) -> PyResult<Py<PyAny>> {
        let py = slf.py();
        match obj {
            Some(o) if !o.is_none() => {
                let o = o.unbind();
                let me = slf.clone().unbind();
                let f = PyCFunction::new_closure(
                    py,
                    Some(c"method"),
                    None,
                    move |args: &Bound<'_, PyTuple>, kw: Option<&Bound<'_, PyDict>>| {
                        let py = args.py();
                        let items: Vec<Bound<'_, PyAny>> = args.iter().collect();
                        let m = me.bind(py).borrow();
                        call_method(&m, o.bind(py), &items, kw)
                    },
                )?;
                Ok(f.into_any().unbind())
            }
            _ => Ok(slf.clone().into_any().unbind()),
        }
    }

    #[pyo3(signature = (*args, **kwargs))]
    fn __call__(
        &self,
        args: &Bound<'_, PyTuple>,
        kwargs: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<Py<PyAny>> {
        let items: Vec<Bound<'_, PyAny>> = args.iter().collect();
        let Some((slf, rest)) = items.split_first() else {
            return Err(PyTypeError::new_err(format!(
                "HtmlFormatter.{}() missing 1 required positional argument: 'self'",
                self.name
            )));
        };
        call_method(self, slf, rest, kwargs)
    }
}

// ------------------------------------------------------------------ generators

enum Kind {
    Div,
    Pre,
    Code,
    Full(Py<PyAny>),
    LineAnchors { s: String, i: i64 },
    LineSpans { s: String, i: i64 },
    Inline(Option<InlineState>),
    Table,
    Highlight { hls: Py<PyAny>, i: i64 },
    Lines(Option<LinesState>),
}

struct InlineState {
    list: Vec<Py<PyAny>>,
    pos: usize,
    num: i64,
    mw: usize,
    numbering: core::Numbering,
    anchor: String,
    aln: bool,
    nocls: bool,
}

struct LinesState {
    nocls: bool,
    lsep: String,
    tagsfile: bool,
    openers: Py<PyAny>,
    translate: Py<PyAny>,
    builder: core::LineBuilder,
}

#[pyclass(name = "generator", module = "builtins")]
struct HtmlGen {
    slf: Py<PyAny>,
    inner: Py<PyAny>,
    iter: Option<Py<PyIterator>>,
    kind: Kind,
    phase: u8,
    pending: VecDeque<Py<PyAny>>,
    done: bool,
}

impl HtmlGen {
    fn next_inner<'py>(&mut self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyAny>>> {
        if self.iter.is_none() {
            self.iter = Some(self.inner.bind(py).try_iter()?.unbind());
        }
        match &self.iter {
            Some(it) => it.bind(py).clone().next().transpose(),
            None => Ok(None),
        }
    }

    fn push(&mut self, py: Python<'_>, t: i64, s: &str) -> PyResult<()> {
        self.pending.push_back(tup(py, t, s)?);
        Ok(())
    }

    /// The `yield from inner` phase shared by the wrapper generators.
    fn passthrough(&mut self, py: Python<'_>, footer: &str) -> PyResult<()> {
        match self.next_inner(py)? {
            Some(item) => self.pending.push_back(item.unbind()),
            None => {
                self.push(py, 0, footer)?;
                self.done = true;
            }
        }
        Ok(())
    }

    fn advance(&mut self, py: Python<'_>) -> PyResult<()> {
        let slf = self.slf.clone_ref(py).into_bound(py);
        let mut prefetched = if matches!(
            self.kind,
            Kind::LineAnchors { .. } | Kind::LineSpans { .. } | Kind::Highlight { .. }
        ) {
            match self.next_inner(py)? {
                Some(i) => Some(i),
                None => {
                    self.done = true;
                    return Ok(());
                }
            }
        } else {
            None
        };
        match &mut self.kind {
            Kind::Div => {
                if self.phase == 0 {
                    self.phase = 1;
                    let mut style: Vec<String> = Vec::new();
                    let st = slf.getattr("style")?;
                    if truthy(&slf, "noclasses")? && !truthy(&slf, "nobackground")? {
                        let bg = st.getattr("background_color")?;
                        if !bg.is_none() {
                            style.push(format!("background: {}", sstr(&bg)?));
                        }
                    }
                    let cssstyles = slf.getattr("cssstyles")?;
                    if cssstyles.is_truthy()? {
                        style.push(jstr(&cssstyles, style.len())?);
                    }
                    let style = style.join("; ");
                    let cssclass = slf.getattr("cssclass")?;
                    let mut out = String::from("<div");
                    if cssclass.is_truthy()? {
                        out.push_str(&format!(" class=\"{}\"", sstr(&cssclass)?));
                    }
                    if !style.is_empty() {
                        out.push_str(&format!(" style=\"{style}\""));
                    }
                    out.push('>');
                    self.push(py, 0, &out)
                } else {
                    self.passthrough(py, "</div>\n")
                }
            }
            Kind::Pre => {
                if self.phase == 0 {
                    self.phase = 1;
                    let mut style: Vec<String> = Vec::new();
                    let prestyles = slf.getattr("prestyles")?;
                    if prestyles.is_truthy()? {
                        style.push(jstr(&prestyles, style.len())?);
                    }
                    if truthy(&slf, "noclasses")? {
                        let ps = slf.getattr("_pre_style")?;
                        style.push(jstr(&ps, style.len())?);
                    }
                    let style = style.join("; ");
                    let filename = slf.getattr("filename")?;
                    if filename.is_truthy()? && slf.getattr("linenos")?.ne(1)? {
                        self.push(
                            py,
                            0,
                            &format!("<span class=\"filename\">{}</span>", sstr(&filename)?),
                        )?;
                    }
                    let st = if style.is_empty() {
                        String::new()
                    } else {
                        format!(" style=\"{style}\"")
                    };
                    self.push(py, 0, &format!("<pre{st}><span></span>"))
                } else {
                    self.passthrough(py, "</pre>")
                }
            }
            Kind::Code => {
                if self.phase == 0 {
                    self.phase = 1;
                    self.push(py, 0, "<code>")
                } else {
                    self.passthrough(py, "</code>")
                }
            }
            Kind::Full(outfile) => {
                if self.phase == 0 {
                    self.phase = 1;
                    let outfile = outfile.clone_ref(py).into_bound(py);
                    let header = full_header(&slf, &outfile)?;
                    self.push(py, 0, &header)
                } else {
                    self.passthrough(py, DOC_FOOTER)
                }
            }
            Kind::LineAnchors { s, i } => {
                if self.phase == 0 {
                    self.phase = 1;
                    *s = sstr(&slf.getattr("lineanchors")?)?;
                    *i = get_i64(&slf.getattr("linenostart")?)?.saturating_sub(1);
                }
                let Some(item) = prefetched.take() else {
                    return Ok(());
                };
                let (t, line) = unpack2(&item)?;
                if t.is_truthy()? {
                    *i += 1;
                    let href = if truthy(&slf, "linenos")? {
                        String::new()
                    } else {
                        format!(" href=\"#{s}-{i}\"")
                    };
                    let pre = format!("<a id=\"{s}-{i}\" name=\"{s}-{i}\"{href}></a>");
                    let text = concat_str(&pre, &line)?;
                    self.push(py, 1, &text)
                } else {
                    self.pending.push_back(
                        PyTuple::new(py, [0i32.into_pyobject(py)?.into_any(), line])?
                            .into_any()
                            .unbind(),
                    );
                    Ok(())
                }
            }
            Kind::LineSpans { s, i } => {
                if self.phase == 0 {
                    self.phase = 1;
                    *s = sstr(&slf.getattr("linespans")?)?;
                    *i = get_i64(&slf.getattr("linenostart")?)?.saturating_sub(1);
                }
                let Some(item) = prefetched.take() else {
                    return Ok(());
                };
                let (t, line) = unpack2(&item)?;
                if t.is_truthy()? {
                    *i += 1;
                    let text = format!("<span id=\"{s}-{i}\">{}</span>", sstr(&line)?);
                    self.push(py, 1, &text)
                } else {
                    self.pending.push_back(
                        PyTuple::new(py, [0i32.into_pyobject(py)?.into_any(), line])?
                            .into_any()
                            .unbind(),
                    );
                    Ok(())
                }
            }
            Kind::Inline(state) => {
                if state.is_none() {
                    let list: Vec<Py<PyAny>> = self
                        .inner
                        .bind(py)
                        .try_iter()?
                        .map(|r| r.map(Bound::unbind))
                        .collect::<PyResult<_>>()?;
                    let numbering = core::Numbering {
                        special: get_i64(&slf.getattr("linenospecial")?)?,
                        step: get_i64(&slf.getattr("linenostep")?)?,
                    };
                    let num = get_i64(&slf.getattr("linenostart")?)?;
                    let n = i64::try_from(list.len()).unwrap_or(i64::MAX);
                    let mw = core::number_width(n.saturating_add(num).saturating_sub(1));
                    let a = slf.getattr("lineanchors")?;
                    let anchor = if a.is_truthy()? {
                        sstr(&a)?
                    } else {
                        sstr(&slf.getattr("linespans")?)?
                    };
                    *state = Some(InlineState {
                        list,
                        pos: 0,
                        num,
                        mw,
                        numbering,
                        anchor,
                        aln: truthy(&slf, "anchorlinenos")?,
                        nocls: truthy(&slf, "noclasses")?,
                    });
                }
                let Some(st) = state.as_mut() else {
                    return Ok(());
                };
                let Some(item) = st.list.get(st.pos) else {
                    self.done = true;
                    return Ok(());
                };
                let item = item.clone_ref(py).into_bound(py);
                st.pos += 1;
                let (_, inner_line) = unpack2(&item)?;
                let (print, special) = st
                    .numbering
                    .flags(st.num)
                    .ok_or_else(|| PyZeroDivisionError::new_err("integer modulo by zero"))?;
                let line = core::number_text(st.mw, st.num, print);
                let style = if st.nocls {
                    let prop = if special {
                        "_linenos_special_style"
                    } else {
                        "_linenos_style"
                    };
                    format!(" style=\"{}\"", sstr(&slf.getattr(prop)?)?)
                } else if special {
                    " class=\"linenos special\"".to_owned()
                } else {
                    " class=\"linenos\"".to_owned()
                };
                let linenos = format!("<span{style}>{line}</span>");
                let prefix = if st.aln {
                    format!("<a href=\"#{}-{}\">{linenos}</a>", st.anchor, st.num)
                } else {
                    linenos
                };
                st.num += 1;
                let text = concat_str(&prefix, &inner_line)?;
                self.push(py, 1, &text)
            }
            Kind::Table => {
                self.done = true;
                let mut dummy = String::new();
                let mut lncount: i64 = 0;
                while let Some(item) = self.next_inner(py)? {
                    let (t, line) = unpack2(&item)?;
                    if t.is_truthy()? {
                        lncount += 1;
                    }
                    match line.cast::<PyString>() {
                        Ok(s) => dummy.push_str(&to_rs(s)?),
                        Err(_) => {
                            return Err(PyTypeError::new_err(format!(
                                "string argument expected, got '{}'",
                                tname(&line)
                            )))
                        }
                    }
                }
                let fl = get_i64(&slf.getattr("linenostart")?)?;
                let mw = core::number_width(lncount.saturating_add(fl).saturating_sub(1));
                let numbering = core::Numbering {
                    special: get_i64(&slf.getattr("linenospecial")?)?,
                    step: get_i64(&slf.getattr("linenostep")?)?,
                };
                let a = slf.getattr("lineanchors")?;
                let anchor = if a.is_truthy()? {
                    sstr(&a)?
                } else {
                    sstr(&slf.getattr("linespans")?)?
                };
                let aln = truthy(&slf, "anchorlinenos")?;
                let nocls = truthy(&slf, "noclasses")?;
                let mut lines: Vec<String> = Vec::new();
                for i in fl..fl.saturating_add(lncount) {
                    let (print, special) = numbering
                        .flags(i)
                        .ok_or_else(|| PyZeroDivisionError::new_err("integer modulo by zero"))?;
                    let mut line = core::number_text(mw, i, print);
                    if print && aln {
                        line = format!("<a href=\"#{anchor}-{i}\">{line}</a>");
                    }
                    let style = if nocls {
                        let prop = if special {
                            "_linenos_special_style"
                        } else {
                            "_linenos_style"
                        };
                        format!(" style=\"{}\"", sstr(&slf.getattr(prop)?)?)
                    } else if special {
                        " class=\"special\"".to_owned()
                    } else {
                        " class=\"normal\"".to_owned()
                    };
                    lines.push(format!("<span{style}>{line}</span>"));
                }
                let ls = lines.join("\n");
                let filename = slf.getattr("filename")?;
                let filename_tr = if filename.is_truthy()? {
                    format!(
                        "<tr><th colspan=\"2\" class=\"filename\"><span class=\"filename\">{}</span></th></tr>",
                        sstr(&filename)?
                    )
                } else {
                    String::new()
                };
                let cssclass = sstr(&slf.getattr("cssclass")?)?;
                self.push(
                    py,
                    0,
                    &format!(
                        "<table class=\"{cssclass}table\">{filename_tr}<tr><td class=\"linenos\"><div class=\"linenodiv\"><pre>{ls}</pre></div></td><td class=\"code\">"
                    ),
                )?;
                self.push(py, 0, "<div>")?;
                self.push(py, 0, &dummy)?;
                self.push(py, 0, "</div>")?;
                self.push(py, 0, "</td></tr></table>")
            }
            Kind::Highlight { hls, i } => {
                let hls = hls.clone_ref(py).into_bound(py);
                let Some(item) = prefetched.take() else {
                    return Ok(());
                };
                let idx = *i;
                *i += 1;
                let (t, value) = unpack2(&item)?;
                if t.ne(1)? {
                    self.pending
                        .push_back(PyTuple::new(py, [t, value.clone()])?.into_any().unbind());
                }
                if hls.contains(idx + 1)? {
                    let text = if truthy(&slf, "noclasses")? {
                        let hc = slf.getattr("style")?.getattr("highlight_color")?;
                        let style = if hc.is_none() {
                            String::new()
                        } else {
                            format!(" style=\"background-color: {}\"", sstr(&hc)?)
                        };
                        format!("<span{style}>{}</span>", sstr(&value)?)
                    } else {
                        format!("<span class=\"hll\">{}</span>", sstr(&value)?)
                    };
                    self.push(py, 1, &text)
                } else {
                    self.pending.push_back(
                        PyTuple::new(py, [1i32.into_pyobject(py)?.into_any(), value])?
                            .into_any()
                            .unbind(),
                    );
                    Ok(())
                }
            }
            Kind::Lines(state) => {
                if state.is_none() {
                    *state = Some(LinesState {
                        nocls: truthy(&slf, "noclasses")?,
                        lsep: sstr(&slf.getattr("lineseparator")?)?,
                        tagsfile: truthy(&slf, "tagsfile")?,
                        openers: slf.getattr("span_element_openers")?.unbind(),
                        translate: slf.getattr("_translate_parts")?.unbind(),
                        builder: core::LineBuilder::new(),
                    });
                }
                let item = match &self.iter {
                    Some(_) => self.next_inner(py)?,
                    None => self.next_inner(py)?,
                };
                let Kind::Lines(Some(st)) = &mut self.kind else {
                    return Ok(());
                };
                let Some(item) = item else {
                    self.done = true;
                    if let Some(line) = st.builder.finish(&st.lsep) {
                        self.pending.push_back(tup(py, 1, &line)?);
                    }
                    return Ok(());
                };
                let (ttype, value) = unpack2(&item)?;
                let openers = st.openers.bind(py).cast::<PyDict>()?.clone();
                let cspan = match openers.get_item(&ttype)? {
                    Some(c) => sstr(&c)?,
                    None => {
                        let title = if truthy(&slf, "debug_token_types")? {
                            let joined = pystr(py, ".").call_method1("join", (&ttype,))?;
                            format!(" title=\"{}\"", sstr(&joined)?)
                        } else {
                            String::new()
                        };
                        let cspan = if st.nocls {
                            let css_style =
                                slf.call_method1("_get_css_inline_styles", (&ttype,))?;
                            if css_style.is_truthy()? {
                                let c2s = slf.getattr("class2style")?;
                                let s = sstr(&c2s.get_item(&css_style)?.get_item(0)?)?;
                                format!("<span style=\"{s}\"{title}>")
                            } else {
                                String::new()
                            }
                        } else {
                            let css_class = slf.call_method1("_get_css_classes", (&ttype,))?;
                            if css_class.is_truthy()? {
                                format!("<span class=\"{}\"{title}>", sstr(&css_class)?)
                            } else {
                                String::new()
                            }
                        };
                        openers.set_item(&ttype, pystr(py, &cspan))?;
                        cspan
                    }
                };
                let parts_obj = st.translate.bind(py).call1((&value,))?;
                let mut parts: Vec<String> = Vec::new();
                for p in parts_obj.try_iter()? {
                    parts.push(sstr(&p?)?);
                }
                if st.tagsfile {
                    let name = own()?.token.bind(py).getattr("Token")?.getattr("Name")?;
                    if name.contains(&ttype)? {
                        slf.call_method1("_lookup_ctag", (&value,))?;
                    }
                }
                let lines = st.builder.push(&cspan, &parts, &st.lsep);
                for l in lines {
                    self.pending.push_back(tup(py, 1, &l)?);
                }
                Ok(())
            }
        }
    }
}

#[pymethods]
impl HtmlGen {
    fn __iter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> {
        slf
    }

    fn __next__(&mut self, py: Python<'_>) -> PyResult<Option<Py<PyAny>>> {
        loop {
            if let Some(item) = self.pending.pop_front() {
                return Ok(Some(item));
            }
            if self.done {
                return Ok(None);
            }
            if let Err(e) = self.advance(py) {
                self.done = true;
                self.pending.clear();
                if e.is_instance_of::<PyStopIteration>(py) {
                    return Err(PyRuntimeError::new_err("generator raised StopIteration"));
                }
                return Err(e);
            }
        }
    }
}

fn gen_of<'py>(
    slf: &Bound<'py, PyAny>,
    inner: &Bound<'py, PyAny>,
    kind: Kind,
) -> PyResult<Bound<'py, PyAny>> {
    let py = slf.py();
    Ok(Bound::new(
        py,
        HtmlGen {
            slf: slf.clone().unbind(),
            inner: inner.clone().unbind(),
            iter: None,
            kind,
            phase: 0,
            pending: VecDeque::new(),
            done: false,
        },
    )?
    .into_any())
}

// ------------------------------------------------------------------ _wrap_full

fn print_note(py: Python<'_>) {
    let go = || -> PyResult<()> {
        let loader = builtin(py, "__loader__")?;
        let sys = loader
            .getattr("find_spec")?
            .getattr("__globals__")?
            .get_item("sys")?;
        let err = sys.getattr("stderr")?;
        let kw = PyDict::new(py);
        kw.set_item("file", err)?;
        builtin(py, "print")?.call(
            (
                "Note: Cannot determine output file name, using current directory as base for the CSS file name",
            ),
            Some(&kw),
        )?;
        Ok(())
    };
    let _ = go();
}

fn str_arg(o: &Bound<'_, PyAny>) -> PyResult<String> {
    match o.cast::<PyString>() {
        Ok(s) => to_rs(s),
        Err(_) => Err(PyTypeError::new_err(format!(
            "expected str, bytes or os.PathLike object, not {}",
            tname(o)
        ))),
    }
}

fn full_header<'py>(slf: &Bound<'py, PyAny>, outfile: &Bound<'py, PyAny>) -> PyResult<String> {
    let py = slf.py();
    let cssfile = slf.getattr("cssfile")?;
    let title = sstr(&slf.getattr("title")?)?;
    let encoding = sstr(&slf.getattr("encoding")?)?;
    if cssfile.is_truthy()? {
        let cf = str_arg(&cssfile)?;
        let cssfilename = if core::posix_isabs(&cf) {
            cf.clone()
        } else {
            let name = match outfile.getattr("name") {
                Ok(n) => Some(n),
                Err(e) if e.is_instance_of::<PyAttributeError>(py) => None,
                Err(e) => return Err(e),
            };
            let usable = match name {
                Some(n) if n.is_truthy()? => {
                    let first = n.get_item(0)?;
                    if first.eq("<")? {
                        None
                    } else {
                        Some(n)
                    }
                }
                _ => None,
            };
            match usable {
                Some(n) => core::posix_join(&core::posix_dirname(&str_arg(&n)?), &cf),
                None => {
                    print_note(py);
                    cf.clone()
                }
            }
        };
        let exists = std::path::Path::new(&cssfilename).exists();
        if !exists || !truthy(slf, "noclobber_cssfile")? {
            let write = || -> PyResult<()> {
                let kw = PyDict::new(py);
                kw.set_item("encoding", "utf-8")?;
                let f = builtin(py, "open")?.call((&cssfilename, "w"), Some(&kw))?;
                let res = (|| -> PyResult<()> {
                    let defs = sstr(&slf.call_method1("get_style_defs", ("body",))?)?;
                    f.call_method1("write", (pystr(py, &cssfile_template(&defs)),))?;
                    Ok(())
                })();
                match res {
                    Ok(()) => {
                        f.call_method0("close")?;
                        Ok(())
                    }
                    Err(e) => {
                        let _ = f.call_method0("close");
                        Err(e)
                    }
                }
            };
            if let Err(err) = write() {
                if err.is_instance_of::<pyo3::exceptions::PyOSError>(py) {
                    let val = err.value(py);
                    let strerror = val.getattr("strerror")?;
                    val.setattr(
                        "strerror",
                        pystr(py, "Error writing CSS file: ").add(strerror)?,
                    )?;
                }
                return Err(err);
            }
        }
        Ok(doc_header_external(&title, &sstr(&cssfile)?, &encoding))
    } else {
        let defs = sstr(&slf.call_method1("get_style_defs", ("body",))?)?;
        Ok(doc_header(&title, &defs, &encoding))
    }
}

// ------------------------------------------------------------------ Method bodies

type A<'a> = [Option<Bound<'a, PyAny>>];

fn arg<'a, 'b>(a: &'b A<'a>, i: usize) -> Option<&'b Bound<'a, PyAny>> {
    a.get(i).and_then(|o| o.as_ref())
}

fn none_if_missing<'a>(py: Python<'a>, a: &A<'a>, i: usize) -> Bound<'a, PyAny> {
    match arg(a, i) {
        Some(v) => v.clone(),
        None => py.None().into_bound(py),
    }
}

fn get_ttype_class<'py>(py: Python<'py>, ttype: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    let st = own()?.token.bind(py).getattr("STANDARD_TYPES")?;
    let mut ttype = ttype.clone();
    let mut fname = st.call_method1("get", (&ttype,))?;
    if fname.is_truthy()? {
        return Ok(fname);
    }
    let mut aname = String::new();
    while fname.is_none() {
        aname = format!("-{}{aname}", sstr(&ttype.get_item(-1)?)?);
        ttype = ttype.getattr("parent")?;
        fname = st.call_method1("get", (&ttype,))?;
    }
    fname.add(aname)
}

fn m_get_css_class<'a>(slf: &Bound<'a, PyAny>, a: &A<'a>) -> PyResult<Bound<'a, PyAny>> {
    let py = slf.py();
    let ttype = none_if_missing(py, a, 0);
    let cls = get_ttype_class(py, &ttype)?;
    if cls.is_truthy()? {
        slf.getattr("classprefix")?.add(cls)
    } else {
        Ok(pystr(py, ""))
    }
}

fn m_get_css_classes<'a>(slf: &Bound<'a, PyAny>, a: &A<'a>) -> PyResult<Bound<'a, PyAny>> {
    let py = slf.py();
    let mut ttype = none_if_missing(py, a, 0);
    let mut cls = slf.call_method1("_get_css_class", (&ttype,))?;
    let st = own()?.token.bind(py).getattr("STANDARD_TYPES")?;
    while !st.contains(&ttype)? {
        ttype = ttype.getattr("parent")?;
        cls = slf
            .call_method1("_get_css_class", (&ttype,))?
            .add(" ")?
            .add(cls)?;
    }
    if cls.is_truthy()? {
        Ok(cls)
    } else {
        Ok(pystr(py, ""))
    }
}

fn m_get_css_inline_styles<'a>(slf: &Bound<'a, PyAny>, a: &A<'a>) -> PyResult<Bound<'a, PyAny>> {
    let py = slf.py();
    let mut ttype = none_if_missing(py, a, 0);
    let t2c = slf.getattr("ttype2class")?;
    let mut cclass = t2c.call_method1("get", (&ttype,))?;
    while cclass.is_none() {
        ttype = ttype.getattr("parent")?;
        cclass = t2c.call_method1("get", (&ttype,))?;
    }
    if cclass.is_truthy()? {
        Ok(cclass)
    } else {
        Ok(pystr(py, ""))
    }
}

fn webify_obj<'py>(color: &Bound<'py, PyAny>) -> PyResult<String> {
    match color.cast::<PyString>() {
        Ok(s) => Ok(core::webify(&to_rs(s)?)),
        Err(_) => {
            if !color.eq("transparent")? {
                color.call_method1("startswith", ("calc",))?;
            }
            Err(PyAttributeError::new_err(format!(
                "'{}' object has no attribute 'upper'",
                tname(color)
            )))
        }
    }
}

fn m_create_stylesheet<'a>(slf: &Bound<'a, PyAny>, _a: &A<'a>) -> PyResult<Bound<'a, PyAny>> {
    let py = slf.py();
    let t2c = PyDict::new(py);
    t2c.set_item(own()?.token.bind(py).getattr("Token")?, "")?;
    let c2s = PyDict::new(py);
    slf.setattr("ttype2class", &t2c)?;
    slf.setattr("class2style", &c2s)?;
    for item in slf.getattr("style")?.try_iter()? {
        let (ttype, ndef) = unpack2(&item?)?;
        let name = slf.call_method1("_get_css_class", (&ttype,))?;
        let mut style = String::new();
        let color = ndef.get_item("color")?;
        if color.is_truthy()? {
            style.push_str(&format!("color: {}; ", webify_obj(&color)?));
        }
        if ndef.get_item("bold")?.is_truthy()? {
            style.push_str("font-weight: bold; ");
        }
        if ndef.get_item("italic")?.is_truthy()? {
            style.push_str("font-style: italic; ");
        }
        if ndef.get_item("underline")?.is_truthy()? {
            style.push_str("text-decoration: underline; ");
        }
        let bg = ndef.get_item("bgcolor")?;
        if bg.is_truthy()? {
            style.push_str(&format!("background-color: {}; ", webify_obj(&bg)?));
        }
        let border = ndef.get_item("border")?;
        if border.is_truthy()? {
            style.push_str(&format!("border: 1px solid {}; ", webify_obj(&border)?));
        }
        if !style.is_empty() {
            t2c.set_item(&ttype, &name)?;
            let trimmed: String = {
                let n = style.chars().count();
                style.chars().take(n - 2).collect()
            };
            let len = ttype.len()?;
            c2s.set_item(
                &name,
                PyTuple::new(
                    py,
                    [
                        pystr(py, &trimmed),
                        ttype.clone(),
                        len.into_pyobject(py)?.into_any(),
                    ],
                )?,
            )?;
        }
    }
    Ok(py.None().into_bound(py))
}

fn extend_lines(lines: &Bound<'_, PyList>, more: Bound<'_, PyAny>) -> PyResult<()> {
    lines.call_method1("extend", (more,))?;
    Ok(())
}

fn m_get_style_defs<'a>(slf: &Bound<'a, PyAny>, a: &A<'a>) -> PyResult<Bound<'a, PyAny>> {
    let py = slf.py();
    let argv = none_if_missing(py, a, 0);
    let lines = PyList::empty(py);
    extend_lines(&lines, slf.call_method0("get_linenos_style_defs")?)?;
    extend_lines(
        &lines,
        slf.call_method1("get_background_style_defs", (&argv,))?,
    )?;
    extend_lines(&lines, slf.call_method1("get_token_style_defs", (&argv,))?)?;
    pystr(py, "\n").call_method1("join", (lines,))
}

fn m_get_token_style_defs<'a>(slf: &Bound<'a, PyAny>, a: &A<'a>) -> PyResult<Bound<'a, PyAny>> {
    let py = slf.py();
    let argv = none_if_missing(py, a, 0);
    let prefix = slf.call_method1("get_css_prefix", (&argv,))?;
    let styles = PyList::empty(py);
    let items = slf.getattr("class2style")?.call_method0("items")?;
    for it in items.try_iter()? {
        let (cls, val) = unpack2(&it?)?;
        let mut vi = val.try_iter()?;
        let mut next3 = || -> PyResult<Bound<'a, PyAny>> {
            match vi.next() {
                Some(v) => v,
                None => Err(PyValueError::new_err(
                    "not enough values to unpack (expected 3)",
                )),
            }
        };
        let style = next3()?;
        let ttype = next3()?;
        let level = next3()?;
        if cls.is_truthy()? && style.is_truthy()? {
            styles.append(PyTuple::new(py, [level, ttype, cls, style])?)?;
        }
    }
    styles.call_method0("sort")?;
    let out = PyList::empty(py);
    for t in styles.iter() {
        let ttype = t.get_item(1)?;
        let cls = t.get_item(2)?;
        let style = sstr(&t.get_item(3)?)?;
        let pre = sstr(&prefix.call1((cls,))?)?;
        let r: String = sstr(&ttype.repr()?.into_any())?.chars().skip(6).collect();
        out.append(pystr(py, &format!("{pre} {{ {style} }} /* {r} */")))?;
    }
    Ok(out.into_any())
}

fn m_get_background_style_defs<'a>(
    slf: &Bound<'a, PyAny>,
    a: &A<'a>,
) -> PyResult<Bound<'a, PyAny>> {
    let py = slf.py();
    let argv = none_if_missing(py, a, 0);
    let prefix = slf.call_method1("get_css_prefix", (&argv,))?;
    let style = slf.getattr("style")?;
    let bg_color = style.getattr("background_color")?;
    let hl_color = style.getattr("highlight_color")?;
    let lines = PyList::empty(py);
    if argv.is_truthy()? && !truthy(slf, "nobackground")? && !bg_color.is_none() {
        let mut text_style = String::new();
        let t2c = slf.getattr("ttype2class")?;
        let text = own()?.token.bind(py).getattr("Text")?;
        if t2c.contains(&text)? {
            let c2s = slf.getattr("class2style")?;
            let cls = t2c.get_item(&text)?;
            text_style = format!(" {}", sstr(&c2s.get_item(cls)?.get_item(0)?)?);
        }
        let p = sstr(&prefix.call1(("",))?)?;
        lines.insert(
            0,
            pystr(
                py,
                &format!("{p}{{ background: {};{text_style} }}", sstr(&bg_color)?),
            ),
        )?;
    }
    if !hl_color.is_none() {
        let p = sstr(&prefix.call1(("hll",))?)?;
        lines.insert(
            0,
            pystr(
                py,
                &format!("{p} {{ background-color: {} }}", sstr(&hl_color)?),
            ),
        )?;
    }
    Ok(lines.into_any())
}

fn m_get_linenos_style_defs<'a>(slf: &Bound<'a, PyAny>, _a: &A<'a>) -> PyResult<Bound<'a, PyAny>> {
    let py = slf.py();
    let pre = sstr(&slf.getattr("_pre_style")?)?;
    let ls = sstr(&slf.getattr("_linenos_style")?)?;
    let lsp = sstr(&slf.getattr("_linenos_special_style")?)?;
    let items = [
        format!("pre {{ {pre} }}"),
        format!("td.linenos .normal {{ {ls} }}"),
        format!("span.linenos {{ {ls} }}"),
        format!("td.linenos .special {{ {lsp} }}"),
        format!("span.linenos.special {{ {lsp} }}"),
    ];
    let objs: Vec<_> = items.iter().map(|t| pystr(py, t)).collect();
    Ok(PyList::new(py, objs)?.into_any())
}

fn m_get_css_prefix<'a>(slf: &Bound<'a, PyAny>, a: &A<'a>) -> PyResult<Bound<'a, PyAny>> {
    let py = slf.py();
    let mut argv = none_if_missing(py, a, 0);
    if argv.is_none() {
        let opts = slf.getattr("options")?;
        argv = if opts.contains("cssclass")? {
            let c = pystr(py, ".").add(slf.getattr("cssclass")?)?;
            if c.is_truthy()? {
                c
            } else {
                pystr(py, "")
            }
        } else {
            pystr(py, "")
        };
    }
    let args: Vec<Py<PyAny>> = if argv.is_instance_of::<PyString>() {
        vec![argv.unbind()]
    } else {
        argv.try_iter()?
            .map(|r| r.map(Bound::unbind))
            .collect::<PyResult<_>>()?
    };
    Ok(Bound::new(py, PrefixFn { args })?.into_any())
}

fn m_decodeifneeded<'a>(slf: &Bound<'a, PyAny>, a: &A<'a>) -> PyResult<Bound<'a, PyAny>> {
    let py = slf.py();
    let v = none_if_missing(py, a, 0);
    if v.is_instance_of::<pyo3::types::PyBytes>() {
        let enc = slf.getattr("encoding")?;
        if enc.is_truthy()? {
            return v.call_method1("decode", (enc,));
        }
        return v.call_method0("decode");
    }
    Ok(v)
}

fn m_wrap_full<'a>(slf: &Bound<'a, PyAny>, a: &A<'a>) -> PyResult<Bound<'a, PyAny>> {
    let py = slf.py();
    let inner = none_if_missing(py, a, 0);
    let outfile = none_if_missing(py, a, 1);
    gen_of(slf, &inner, Kind::Full(outfile.unbind()))
}

fn wrap_kind<'a>(slf: &Bound<'a, PyAny>, a: &A<'a>, kind: Kind) -> PyResult<Bound<'a, PyAny>> {
    let py = slf.py();
    let inner = none_if_missing(py, a, 0);
    gen_of(slf, &inner, kind)
}

fn m_wrap_table<'a>(slf: &Bound<'a, PyAny>, a: &A<'a>) -> PyResult<Bound<'a, PyAny>> {
    wrap_kind(slf, a, Kind::Table)
}
fn m_wrap_inline<'a>(slf: &Bound<'a, PyAny>, a: &A<'a>) -> PyResult<Bound<'a, PyAny>> {
    wrap_kind(slf, a, Kind::Inline(None))
}
fn m_wrap_lineanchors<'a>(slf: &Bound<'a, PyAny>, a: &A<'a>) -> PyResult<Bound<'a, PyAny>> {
    // The generator body (including these reads) only runs on first `next`.
    let py = slf.py();
    let inner = none_if_missing(py, a, 0);
    let g = gen_of(
        slf,
        &inner,
        Kind::LineAnchors {
            s: String::new(),
            i: 0,
        },
    )?;
    Ok(g)
}
fn m_wrap_linespans<'a>(slf: &Bound<'a, PyAny>, a: &A<'a>) -> PyResult<Bound<'a, PyAny>> {
    let py = slf.py();
    let inner = none_if_missing(py, a, 0);
    gen_of(
        slf,
        &inner,
        Kind::LineSpans {
            s: String::new(),
            i: 0,
        },
    )
}
fn m_wrap_div<'a>(slf: &Bound<'a, PyAny>, a: &A<'a>) -> PyResult<Bound<'a, PyAny>> {
    wrap_kind(slf, a, Kind::Div)
}
fn m_wrap_pre<'a>(slf: &Bound<'a, PyAny>, a: &A<'a>) -> PyResult<Bound<'a, PyAny>> {
    wrap_kind(slf, a, Kind::Pre)
}
fn m_wrap_code<'a>(slf: &Bound<'a, PyAny>, a: &A<'a>) -> PyResult<Bound<'a, PyAny>> {
    wrap_kind(slf, a, Kind::Code)
}

fn m_translate_parts<'a>(slf: &Bound<'a, PyAny>, a: &A<'a>) -> PyResult<Bound<'a, PyAny>> {
    let py = slf.py();
    let v = none_if_missing(py, a, 0);
    match v.cast::<PyString>() {
        Ok(s) => {
            let parts = core::translate_parts(&to_rs(s)?);
            let objs: Vec<_> = parts.iter().map(|p| pystr(py, p)).collect();
            Ok(PyList::new(py, objs)?.into_any())
        }
        Err(_) => {
            v.hash()?;
            let r = v
                .call_method1("replace", ("&", "&amp;"))?
                .call_method1("replace", ("<", "&lt;"))?
                .call_method1("replace", (">", "&gt;"))?;
            r.call_method1("split", ("\n",))
        }
    }
}

fn m_format_lines<'a>(slf: &Bound<'a, PyAny>, a: &A<'a>) -> PyResult<Bound<'a, PyAny>> {
    wrap_kind(slf, a, Kind::Lines(None))
}

fn m_lookup_ctag<'a>(slf: &Bound<'a, PyAny>, _a: &A<'a>) -> PyResult<Bound<'a, PyAny>> {
    let _ = slf;
    Err(PyAttributeError::new_err(
        "'NoneType' object has no attribute 'TagEntry'",
    ))
}

fn m_highlight_lines<'a>(slf: &Bound<'a, PyAny>, a: &A<'a>) -> PyResult<Bound<'a, PyAny>> {
    let py = slf.py();
    let inner = none_if_missing(py, a, 0);
    let hls = slf.getattr("hl_lines")?;
    gen_of(
        slf,
        &inner,
        Kind::Highlight {
            hls: hls.unbind(),
            i: 0,
        },
    )
}

fn m_wrap<'a>(slf: &Bound<'a, PyAny>, a: &A<'a>) -> PyResult<Bound<'a, PyAny>> {
    let py = slf.py();
    let mut output = none_if_missing(py, a, 0);
    if truthy(slf, "wrapcode")? {
        output = slf.call_method1("_wrap_code", (output,))?;
    }
    slf.call_method1("_wrap_pre", (output,))
}

fn m_format_unencoded<'a>(slf: &Bound<'a, PyAny>, a: &A<'a>) -> PyResult<Bound<'a, PyAny>> {
    let py = slf.py();
    let tokensource = none_if_missing(py, a, 0);
    let outfile = none_if_missing(py, a, 1);
    let mut source = slf.call_method1("_format_lines", (tokensource,))?;
    let nowrap = truthy(slf, "nowrap")?;
    if !nowrap && slf.getattr("linenos")?.eq(2)? {
        source = slf.call_method1("_wrap_inlinelinenos", (source,))?;
    }
    if truthy(slf, "hl_lines")? {
        source = slf.call_method1("_highlight_lines", (source,))?;
    }
    if !nowrap {
        if truthy(slf, "lineanchors")? {
            source = wrap_anchor(slf, &source, true)?;
        }
        if truthy(slf, "linespans")? {
            source = wrap_anchor(slf, &source, false)?;
        }
        source = slf.call_method1("wrap", (source,))?;
        if slf.getattr("linenos")?.eq(1)? {
            source = slf.call_method1("_wrap_tablelinenos", (source,))?;
        }
        source = slf.call_method1("_wrap_div", (source,))?;
        if truthy(slf, "full")? {
            source = slf.call_method1("_wrap_full", (source, &outfile))?;
        }
    }
    for item in source.try_iter()? {
        let (_, piece) = unpack2(&item?)?;
        outfile.call_method1("write", (piece,))?;
    }
    Ok(py.None().into_bound(py))
}

/// `self._wrap_lineanchors(source)` / `self._wrap_linespans(source)`.
fn wrap_anchor<'py>(
    slf: &Bound<'py, PyAny>,
    source: &Bound<'py, PyAny>,
    anchors: bool,
) -> PyResult<Bound<'py, PyAny>> {
    slf.call_method1(
        if anchors {
            "_wrap_lineanchors"
        } else {
            "_wrap_linespans"
        },
        (source,),
    )
}

// ------------------------------------------------------------------ __init__

fn init<'py>(
    slf: &Bound<'py, PyAny>,
    args: &Bound<'py, PyTuple>,
    kwargs: Option<&Bound<'py, PyDict>>,
) -> PyResult<Py<PyAny>> {
    let py = slf.py();
    if !args.is_empty() {
        return Err(PyTypeError::new_err(format!(
            "HtmlFormatter.__init__() takes 1 positional argument but {} were given",
            args.len() + 1
        )));
    }
    let options = match kwargs {
        Some(k) => k.copy()?,
        None => PyDict::new(py),
    };
    let o = own()?;
    let base_init = o.formatter.bind(py).getattr("__init__")?;
    base_init.call((slf,), Some(&options))?;
    let util = o.util.bind(py);
    let get_bool = util.getattr("get_bool_opt")?;
    let get_int = util.getattr("get_int_opt")?;
    let get_list = util.getattr("get_list_opt")?;
    let html_escape = util.getattr("html_escape")?;
    fn opt_of<'p>(
        options: &Bound<'p, PyDict>,
        name: &str,
        default: Bound<'p, PyAny>,
    ) -> PyResult<Bound<'p, PyAny>> {
        match options.get_item(name)? {
            Some(v) => Ok(v),
            None => Ok(default),
        }
    }
    let opt = |name: &str, default: Bound<'py, PyAny>| opt_of(&options, name, default);
    let dec = |v: Bound<'py, PyAny>| -> PyResult<Bound<'py, PyAny>> {
        slf.call_method1("_decodeifneeded", (v,))
    };
    let empty = || pystr(py, "");
    slf.setattr("title", dec(slf.getattr("title")?)?)?;
    slf.setattr("nowrap", get_bool.call1((&options, "nowrap", false))?)?;
    slf.setattr("noclasses", get_bool.call1((&options, "noclasses", false))?)?;
    slf.setattr("classprefix", opt("classprefix", empty())?)?;
    slf.setattr(
        "cssclass",
        html_escape.call1((dec(opt("cssclass", pystr(py, "highlight"))?)?,))?,
    )?;
    slf.setattr(
        "cssstyles",
        html_escape.call1((dec(opt("cssstyles", empty())?)?,))?,
    )?;
    slf.setattr("prestyles", dec(opt("prestyles", empty())?)?)?;
    slf.setattr("cssfile", dec(opt("cssfile", empty())?)?)?;
    slf.setattr(
        "noclobber_cssfile",
        get_bool.call1((&options, "noclobber_cssfile", false))?,
    )?;
    slf.setattr("tagsfile", dec(opt("tagsfile", empty())?)?)?;
    slf.setattr("tagurlformat", dec(opt("tagurlformat", empty())?)?)?;
    slf.setattr(
        "filename",
        html_escape.call1((dec(opt("filename", empty())?)?,))?,
    )?;
    slf.setattr("wrapcode", get_bool.call1((&options, "wrapcode", false))?)?;
    slf.setattr("span_element_openers", PyDict::new(py))?;
    slf.setattr(
        "debug_token_types",
        get_bool.call1((&options, "debug_token_types", false))?,
    )?;
    if truthy(slf, "tagsfile")? {
        return Err(PyRuntimeError::new_err(
            "The \"ctags\" package must to be installed to be able to use the \"tagsfile\" feature.",
        ));
    }
    let linenos = opt("linenos", false.into_pyobject(py)?.to_owned().into_any())?;
    let ln: i64 = if linenos.eq("inline")? {
        2
    } else if linenos.is_truthy()? {
        1
    } else {
        0
    };
    slf.setattr("linenos", ln)?;
    let abs = builtin(py, "abs")?;
    slf.setattr(
        "linenostart",
        abs.call1((get_int.call1((&options, "linenostart", 1))?,))?,
    )?;
    slf.setattr(
        "linenostep",
        abs.call1((get_int.call1((&options, "linenostep", 1))?,))?,
    )?;
    slf.setattr(
        "linenospecial",
        abs.call1((get_int.call1((&options, "linenospecial", 0))?,))?,
    )?;
    slf.setattr(
        "nobackground",
        get_bool.call1((&options, "nobackground", false))?,
    )?;
    slf.setattr(
        "lineseparator",
        html_escape.call1((opt("lineseparator", pystr(py, "\n"))?,))?,
    )?;
    slf.setattr(
        "lineanchors",
        html_escape.call1((opt("lineanchors", empty())?,))?,
    )?;
    slf.setattr(
        "linespans",
        html_escape.call1((opt("linespans", empty())?,))?,
    )?;
    slf.setattr(
        "anchorlinenos",
        get_bool.call1((&options, "anchorlinenos", false))?,
    )?;
    let hl = builtin(py, "set")?.call0()?;
    slf.setattr("hl_lines", &hl)?;
    for lineno in get_list
        .call1((&options, "hl_lines", PyList::empty(py)))?
        .try_iter()?
    {
        match builtin(py, "int")?.call1((lineno?,)) {
            Ok(v) => {
                hl.call_method1("add", (v,))?;
            }
            Err(e) if e.is_instance_of::<PyValueError>(py) => {}
            Err(e) => return Err(e),
        }
    }
    slf.call_method0("_create_stylesheet")?;
    Ok(py.None())
}

// ------------------------------------------------------------------ webify

fn webify_fn(color: &Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    let py = color.py();
    Ok(pystr(py, &webify_obj_full(color)?).unbind())
}

fn webify_obj_full(color: &Bound<'_, PyAny>) -> PyResult<String> {
    match color.cast::<PyString>() {
        Ok(s) => Ok(core::webify(&to_rs(s)?)),
        Err(_) => {
            if color.eq("transparent")? {
                return sstr(color);
            }
            if color.call_method1("startswith", ("calc",))?.is_truthy()?
                || color.call_method1("startswith", ("var",))?.is_truthy()?
            {
                return sstr(color);
            }
            Err(PyAttributeError::new_err(format!(
                "'{}' object has no attribute 'upper'",
                tname(color)
            )))
        }
    }
}

// ------------------------------------------------------------------ registration

const METHODS: &[(&str, &[&str], usize, MethodFn)] = &[
    ("_get_css_class", &["ttype"], 1, m_get_css_class),
    ("_get_css_classes", &["ttype"], 1, m_get_css_classes),
    (
        "_get_css_inline_styles",
        &["ttype"],
        1,
        m_get_css_inline_styles,
    ),
    ("_create_stylesheet", &[], 0, m_create_stylesheet),
    ("get_style_defs", &["arg"], 0, m_get_style_defs),
    ("get_token_style_defs", &["arg"], 0, m_get_token_style_defs),
    (
        "get_background_style_defs",
        &["arg"],
        0,
        m_get_background_style_defs,
    ),
    ("get_linenos_style_defs", &[], 0, m_get_linenos_style_defs),
    ("get_css_prefix", &["arg"], 1, m_get_css_prefix),
    ("_decodeifneeded", &["value"], 1, m_decodeifneeded),
    ("_wrap_full", &["inner", "outfile"], 2, m_wrap_full),
    ("_wrap_tablelinenos", &["inner"], 1, m_wrap_table),
    ("_wrap_inlinelinenos", &["inner"], 1, m_wrap_inline),
    ("_wrap_lineanchors", &["inner"], 1, m_wrap_lineanchors),
    ("_wrap_linespans", &["inner"], 1, m_wrap_linespans),
    ("_wrap_div", &["inner"], 1, m_wrap_div),
    ("_wrap_pre", &["inner"], 1, m_wrap_pre),
    ("_wrap_code", &["inner"], 1, m_wrap_code),
    ("_translate_parts", &["value"], 1, m_translate_parts),
    ("_format_lines", &["tokensource"], 1, m_format_lines),
    ("_lookup_ctag", &["token"], 1, m_lookup_ctag),
    ("_highlight_lines", &["tokensource"], 1, m_highlight_lines),
    ("wrap", &["source"], 1, m_wrap),
    (
        "format_unencoded",
        &["tokensource", "outfile"],
        2,
        m_format_unencoded,
    ),
];

pub fn register(mods: &Mods<'_>) -> PyResult<()> {
    let py = mods.root().py();
    let m = mods.get("formatters.html");
    let _ = OWN.set(Own {
        util: mods.get("util").clone().into_any().unbind(),
        token: mods.get("token").clone().into_any().unbind(),
        formatter: mods.get("formatter").getattr("Formatter")?.unbind(),
    });
    let ns = PyDict::new(py);
    ns.set_item("__module__", "pygments.formatters.html")?;
    ns.set_item("__qualname__", "HtmlFormatter")?;
    ns.set_item("__doc__", include_str!("html_doc.txt"))?;
    ns.set_item("name", "HTML")?;
    ns.set_item("aliases", vec!["html"])?;
    ns.set_item("filenames", vec!["*.html", "*.htm"])?;
    let init_fn = PyCFunction::new_closure(
        py,
        Some(c"__init__"),
        None,
        |args: &Bound<'_, PyTuple>, kw: Option<&Bound<'_, PyDict>>| {
            let py = args.py();
            let Some(slf) = args.iter().next() else {
                return Err(PyTypeError::new_err(
                    "HtmlFormatter.__init__() missing 1 required positional argument: 'self'",
                ));
            };
            let rest = PyTuple::new(py, args.iter().skip(1))?;
            init(&slf, &rest, kw)
        },
    )?;
    ns.set_item(
        "__init__",
        Bound::new(
            py,
            InitMethod {
                f: init_fn.into_any().unbind(),
            },
        )?,
    )?;
    for (name, params, required, func) in METHODS {
        ns.set_item(
            *name,
            Bound::new(
                py,
                Method {
                    name,
                    params,
                    required: *required,
                    func: *func,
                },
            )?,
        )?;
    }
    let property = builtin(py, "property")?;
    for (attr, which) in [
        ("_pre_style", 0u8),
        ("_linenos_style", 1),
        ("_linenos_special_style", 2),
    ] {
        let getter = PyCFunction::new_closure(
            py,
            Some(c"fget"),
            None,
            move |args: &Bound<'_, PyTuple>, _kw: Option<&Bound<'_, PyDict>>| {
                let py = args.py();
                let slf = args.get_item(0)?;
                let text = match which {
                    0 => "line-height: 125%;".to_owned(),
                    _ => {
                        let st = slf.getattr("style")?;
                        let (c, b) = if which == 1 {
                            ("line_number_color", "line_number_background_color")
                        } else {
                            (
                                "line_number_special_color",
                                "line_number_special_background_color",
                            )
                        };
                        let color = sstr(&st.getattr(c)?)?;
                        let bg = sstr(&st.getattr(b)?)?;
                        format!(
                            "color: {color}; background-color: {bg}; padding-left: 5px; padding-right: 5px;"
                        )
                    }
                };
                Ok::<Py<PyAny>, PyErr>(pystr(py, &text).unbind())
            },
        )?;
        ns.set_item(attr, property.call1((getter,))?)?;
    }
    let cls = builtin(py, "type")?.call1(("HtmlFormatter", (own()?.formatter.bind(py),), ns))?;
    m.add("HtmlFormatter", cls)?;
    m.add_function(wrap_pyfunction!(webify, m)?)?;
    m.add("CSSFILE_TEMPLATE", cssfile_template("%(styledefs)s"))?;
    m.add(
        "DOC_HEADER",
        doc_header("%(title)s", "%(styledefs)s", "%(encoding)s"),
    )?;
    m.add(
        "DOC_HEADER_EXTERNALCSS",
        doc_header_external("%(title)s", "%(cssfile)s", "%(encoding)s"),
    )?;
    m.add("DOC_FOOTER", DOC_FOOTER)?;
    m.add("__all__", vec!["HtmlFormatter"])?;
    Ok(())
}

#[pyfunction]
fn webify(color: &Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    webify_fn(color)
}

#[pyclass(name = "function", module = "builtins")]
struct InitMethod {
    f: Py<PyAny>,
}

#[pymethods]
impl InitMethod {
    fn __get__(
        slf: &Bound<'_, Self>,
        obj: Option<Bound<'_, PyAny>>,
        _owner: Option<Bound<'_, PyAny>>,
    ) -> PyResult<Py<PyAny>> {
        let py = slf.py();
        match obj {
            Some(o) if !o.is_none() => {
                let o = o.unbind();
                let me = slf.clone().unbind();
                let f = PyCFunction::new_closure(
                    py,
                    Some(c"__init__"),
                    None,
                    move |args: &Bound<'_, PyTuple>, kw: Option<&Bound<'_, PyDict>>| {
                        let py = args.py();
                        {
                            let _ = &me;
                            init(o.bind(py), args, kw)
                        }
                    },
                )?;
                Ok(f.into_any().unbind())
            }
            _ => Ok(slf.borrow().f.clone_ref(py)),
        }
    }
}

/// The `prefix` closure returned by `get_css_prefix`.
#[pyclass(name = "function", module = "builtins")]
struct PrefixFn {
    args: Vec<Py<PyAny>>,
}

#[pymethods]
impl PrefixFn {
    #[getter]
    fn __qualname__(&self) -> &'static str {
        "HtmlFormatter.get_css_prefix.<locals>.prefix"
    }

    #[getter]
    fn __name__(&self) -> &'static str {
        "prefix"
    }

    #[getter]
    fn __module__(&self) -> &'static str {
        "pygments.formatters.html"
    }

    #[pyo3(signature = (*ca, **kw))]
    fn __call__(
        &self,
        py: Python<'_>,
        ca: &Bound<'_, PyTuple>,
        kw: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<Py<PyAny>> {
        let mut cls = match (ca.len(), kw) {
            (1, None) => ca.get_item(0)?,
            (0, Some(k)) if k.len() == 1 && k.contains("cls")? => k
                .get_item("cls")?
                .ok_or_else(|| PyTypeError::new_err("missing cls"))?,
            (0, _) => {
                return Err(PyTypeError::new_err(
                    "HtmlFormatter.get_css_prefix.<locals>.prefix() missing 1 required positional argument: 'cls'",
                ))
            }
            (n, _) => {
                return Err(PyTypeError::new_err(format!(
                    "HtmlFormatter.get_css_prefix.<locals>.prefix() takes 1 positional argument but {n} were given"
                )))
            }
        };
        if cls.is_truthy()? {
            cls = pystr(py, ".").add(cls)?;
        }
        let tmp = PyList::empty(py);
        for x in &self.args {
            let x = x.bind(py);
            let lead = if x.is_truthy()? {
                x.add(" ")?
            } else {
                pystr(py, "")
            };
            tmp.append(lead.add(&cls)?)?;
        }
        Ok(pystr(py, ", ").call_method1("join", (tmp,))?.unbind())
    }
}
