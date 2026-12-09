//! Python layer of plan task `formatters_basic`: `pygments.formatter.Formatter`
//! and `pygments.formatters.other`.

use std::sync::OnceLock;

use pygments_port_core::formatters_other as fo;
use pyo3::exceptions::{PyAttributeError, PyKeyError, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict, PyList, PyString, PyTuple, PyType};

use crate::Mods;

/// Our own modules, resolved lazily at call time (they are filled by other tasks).
struct Own {
    util: Py<PyAny>,
    styles: Py<PyAny>,
    console: Py<PyAny>,
    token: Py<PyAny>,
}

static OWN: OnceLock<Own> = OnceLock::new();

fn own() -> PyResult<&'static Own> {
    OWN.get()
        .ok_or_else(|| pyo3::exceptions::PyRuntimeError::new_err("formatters not registered"))
}

fn builtin<'py>(py: Python<'py>, name: &str) -> PyResult<Bound<'py, PyAny>> {
    py.import("builtins")?.getattr(name)
}

const FORMATTER_DOC: &str = "\n    Converts a token stream to text.\n\n    Formatters should have attributes to help selecting them. These\n    are similar to the corresponding :class:`~pygments.lexer.Lexer`\n    attributes.\n\n    .. autoattribute:: name\n       :no-value:\n\n    .. autoattribute:: aliases\n       :no-value:\n\n    .. autoattribute:: filenames\n       :no-value:\n\n    You can pass options as keyword arguments to the constructor.\n    All formatters accept these basic options:\n\n    ``style``\n        The style to use, can be a string or a Style subclass\n        (default: \"default\"). Not used by e.g. the\n        TerminalFormatter.\n    ``full``\n        Tells the formatter to output a \"full\" document, i.e.\n        a complete self-contained document. This doesn't have\n        any effect for some formatters (default: false).\n    ``title``\n        If ``full`` is true, the title that should be used to\n        caption the document (default: '').\n    ``encoding``\n        If given, must be an encoding name. This will be used to\n        convert the Unicode token strings to byte strings in the\n        output. If it is \"\" or None, Unicode strings will be written\n        to the output file, which most file-like objects do not\n        support (default: None).\n    ``outencoding``\n        Overrides ``encoding`` if given.\n\n    ";
const NULL_DOC: &str = "\n    Output the text unchanged without any formatting.\n    ";
const RAW_DOC: &str = "\n    Format tokens as a raw representation for storing token streams.\n\n    The format is ``tokentype<TAB>repr(tokenstring)\\n``. The output can later\n    be converted to a token stream with the `RawTokenLexer`, described in the\n    :doc:`lexer list <lexers>`.\n\n    Only two options are accepted:\n\n    `compress`\n        If set to ``'gz'`` or ``'bz2'``, compress the output with the given\n        compression algorithm after encoding (default: ``''``).\n    `error_color`\n        If set to a color name, highlight error tokens using that color.  If\n        set but with no value, defaults to ``'red'``.\n\n        .. versionadded:: 0.11\n\n    ";
const TESTCASE_DOC: &str =
    "\n    Format tokens as appropriate for a new testcase.\n\n    .. versionadded:: 2.0\n    ";

/// `for ttype, value in tokensource` unpacking of one item.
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

fn str_join<'py>(py: Python<'py>, parts: Vec<Bound<'py, PyAny>>) -> PyResult<Bound<'py, PyAny>> {
    PyString::new(py, "").call_method1("join", (PyList::new(py, parts)?,))
}

fn init_base(slf: &Bound<'_, PyAny>, options: &Bound<'_, PyDict>) -> PyResult<()> {
    let py = slf.py();
    let o = own()?;
    let style = match options.get_item("style")? {
        Some(s) => s,
        None => PyString::new(py, "default").into_any(),
    };
    let style = if style.is_instance_of::<PyString>() {
        // `styles.get_style_by_name` belongs to a task that may not be merged yet;
        // until it exists the always-valid \"default\" name is kept as given.
        match o.styles.bind(py).getattr("get_style_by_name") {
            Ok(lookup) => lookup.call1((style,))?,
            Err(e) if e.is_instance_of::<PyAttributeError>(py) && style.eq("default")? => style,
            Err(e) => return Err(e),
        }
    } else {
        style
    };
    slf.setattr("style", style)?;
    let full = o
        .util
        .bind(py)
        .getattr("get_bool_opt")?
        .call1((options, "full", false))?;
    slf.setattr("full", full)?;
    let title = match options.get_item("title")? {
        Some(t) => t,
        None => PyString::new(py, "").into_any(),
    };
    slf.setattr("title", title)?;
    let mut enc = match options.get_item("encoding")? {
        Some(e) if e.is_truthy()? => e,
        _ => py.None().into_bound(py),
    };
    for guess in ["guess", "chardet"] {
        if enc.eq(guess)? {
            enc = PyString::new(py, "utf-8").into_any();
            break;
        }
    }
    let out = match options.get_item("outencoding")? {
        Some(e) if e.is_truthy()? => e,
        _ => enc,
    };
    slf.setattr("encoding", out)?;
    slf.setattr("options", options)?;
    Ok(())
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

/// Stand-in for `codecs.lookup(enc)[3](outfile)` (a `StreamWriter`).
#[pyclass(name = "StreamWriter", module = "encodings")]
struct StreamWriter {
    stream: Py<PyAny>,
    encoding: Py<PyAny>,
    /// Set after the first write: the codec for later writes.
    later: std::sync::Mutex<Option<Py<PyAny>>>,
}

impl StreamWriter {
    /// What a `StreamWriter` does after its first write: codecs with a BOM
    /// (`utf-16`, `utf-32`, `utf-8-sig`) switch to the bare codec, so the BOM
    /// is written once and errors name the bare codec.
    fn codec_after_first(&self, py: Python<'_>) -> Py<PyAny> {
        let enc = |codec: &Bound<'_, PyAny>, text: &str| -> Option<Vec<u8>> {
            PyString::new(py, text)
                .call_method1("encode", (codec,))
                .ok()?
                .extract::<Vec<u8>>()
                .ok()
        };
        let own = self.encoding.bind(py);
        if let (Some(one), Some(two)) = (enc(own, "a"), enc(own, "aa")) {
            if two.len() < 2 * one.len() {
                let bare = one[2 * one.len() - two.len()..].to_vec();
                for name in ["utf-16-le", "utf-16-be", "utf-32-le", "utf-32-be", "utf-8"] {
                    let name = PyString::new(py, name).into_any();
                    if enc(&name, "a").as_deref() == Some(bare.as_slice()) {
                        return name.unbind();
                    }
                }
            }
        }
        self.encoding.clone_ref(py)
    }
}

#[pymethods]
impl StreamWriter {
    fn write(&self, py: Python<'_>, object: &Bound<'_, PyAny>) -> PyResult<()> {
        let later = self
            .later
            .lock()
            .map_err(|_| pyo3::exceptions::PyRuntimeError::new_err("lock poisoned"))?
            .as_ref()
            .map(|c| c.clone_ref(py));
        let codec = later
            .as_ref()
            .map_or_else(|| self.encoding.bind(py).clone(), |c| c.bind(py).clone());
        let data = builtin(py, "str")?
            .getattr("encode")?
            .call1((object, codec))?;
        if later.is_none() {
            let next = self.codec_after_first(py);
            *self
                .later
                .lock()
                .map_err(|_| pyo3::exceptions::PyRuntimeError::new_err("lock poisoned"))? =
                Some(next);
        }
        self.stream.bind(py).call_method1("write", (data,))?;
        Ok(())
    }

    fn writelines(&self, py: Python<'_>, list: &Bound<'_, PyAny>) -> PyResult<()> {
        let joined = str_join(py, list.try_iter()?.collect::<PyResult<Vec<_>>>()?)?;
        self.write(py, &joined)
    }

    fn reset(&self) {}

    fn __getattr__(&self, py: Python<'_>, name: &str) -> PyResult<Py<PyAny>> {
        if name.starts_with("__") && name.ends_with("__") {
            return Err(PyAttributeError::new_err(name.to_owned()));
        }
        Ok(self.stream.bind(py).getattr(name)?.unbind())
    }
}

#[pyclass(subclass, dict, weakref, name = "Formatter")]
pub(crate) struct Formatter;

#[pymethods]
impl Formatter {
    #[new]
    #[pyo3(signature = (*_args, **_kwargs))]
    fn new(_args: &Bound<'_, PyTuple>, _kwargs: Option<&Bound<'_, PyDict>>) -> Self {
        Self
    }

    #[pyo3(signature = (**options))]
    fn __init__(slf: &Bound<'_, Self>, options: Option<&Bound<'_, PyDict>>) -> PyResult<()> {
        let empty;
        let options = match options {
            Some(o) => o,
            None => {
                empty = PyDict::new(slf.py());
                &empty
            }
        };
        init_base(slf.as_any(), options)
    }

    #[pyo3(signature = (arg=None))]
    fn get_style_defs<'py>(
        &self,
        py: Python<'py>,
        arg: Option<&Bound<'py, PyAny>>,
    ) -> Bound<'py, PyAny> {
        let _ = arg;
        PyString::new(py, "").into_any()
    }

    fn format<'py>(
        slf: &Bound<'py, Self>,
        tokensource: &Bound<'py, PyAny>,
        outfile: &Bound<'py, PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let py = slf.py();
        let enc = slf.getattr("encoding")?;
        let outfile = if enc.is_truthy()? {
            // Raises the same LookupError as `codecs.lookup` for unknown names.
            PyString::new(py, "").call_method1("encode", (&enc,))?;
            Bound::new(
                py,
                StreamWriter {
                    stream: outfile.clone().unbind(),
                    encoding: enc.unbind(),
                    later: std::sync::Mutex::new(None),
                },
            )?
            .into_any()
        } else {
            outfile.clone()
        };
        slf.getattr("format_unencoded")?
            .call1((tokensource, outfile))
    }

    #[classmethod]
    fn __class_getitem__<'py>(
        cls: &Bound<'py, PyType>,
        _name: &Bound<'py, PyAny>,
    ) -> Bound<'py, PyType> {
        cls.clone()
    }

    /// Only reached after normal lookup failed: gives CPython's message for
    /// Python-level classes (bare class name, not `builtins.Name`).
    fn __getattr__(slf: &Bound<'_, Self>, name: &Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
        let tn = slf.get_type().getattr("__name__")?;
        Err(pyo3::exceptions::PyAttributeError::new_err(format!(
            "'{tn}' object has no attribute '{name}'"
        )))
    }

    fn __reduce__<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyTuple>> {
        reduce(slf.as_any())
    }
}

#[pyclass(extends=Formatter, subclass, dict, weakref, name = "NullFormatter")]
struct NullFormatter;

#[pymethods]
impl NullFormatter {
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
        "Text only"
    }
    #[classattr]
    fn aliases() -> Vec<&'static str> {
        vec!["text", "null"]
    }
    #[classattr]
    fn filenames() -> Vec<&'static str> {
        vec!["*.txt"]
    }

    fn format(
        slf: &Bound<'_, Self>,
        tokensource: &Bound<'_, PyAny>,
        outfile: &Bound<'_, PyAny>,
    ) -> PyResult<()> {
        let enc = slf.getattr("encoding")?;
        let truthy = |e: &Bound<'_, PyAny>| e.is_truthy();
        for item in tokensource.try_iter()? {
            let (_ttype, value) = unpack2(&item?)?;
            if truthy(&enc)? {
                outfile.call_method1("write", (value.call_method1("encode", (&enc,))?,))?;
            } else {
                outfile.call_method1("write", (value,))?;
            }
        }
        Ok(())
    }

    fn __reduce__<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyTuple>> {
        reduce(slf.as_any())
    }
}

#[pyclass(extends=Formatter, subclass, dict, weakref, name = "RawTokenFormatter")]
struct RawTokenFormatter;

#[pymethods]
impl RawTokenFormatter {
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
        "Raw tokens"
    }
    #[classattr]
    fn aliases() -> Vec<&'static str> {
        vec!["raw", "tokens"]
    }
    #[classattr]
    fn filenames() -> Vec<&'static str> {
        vec!["*.raw"]
    }
    #[classattr]
    fn unicodeoutput() -> bool {
        false
    }

    #[pyo3(signature = (**options))]
    fn __init__(slf: &Bound<'_, Self>, options: Option<&Bound<'_, PyDict>>) -> PyResult<()> {
        let py = slf.py();
        let empty;
        let options = match options {
            Some(o) => o,
            None => {
                empty = PyDict::new(py);
                &empty
            }
        };
        init_base(slf.as_any(), options)?;
        slf.setattr("encoding", "ascii")?;
        let o = own()?;
        let allowed = PyList::new(py, ["", "none", "gz", "bz2"])?;
        let compress = o
            .util
            .bind(py)
            .getattr("get_choice_opt")?
            .call1((options, "compress", allowed, ""))?;
        slf.setattr("compress", compress)?;
        let mut color = match options.get_item("error_color")? {
            Some(c) => c,
            None => py.None().into_bound(py),
        };
        if color.is(pyo3::types::PyBool::new(py, true)) {
            color = PyString::new(py, "red").into_any();
        }
        slf.setattr("error_color", &color)?;
        if !color.is_none() {
            if let Err(e) = o.console.bind(py).getattr("colorize")?.call1((&color, "")) {
                if e.is_instance_of::<PyKeyError>(py) {
                    let r = color.repr()?;
                    return Err(PyValueError::new_err(format!(
                        "Invalid color {r} specified"
                    )));
                }
                return Err(e);
            }
        }
        Ok(())
    }

    fn format(
        slf: &Bound<'_, Self>,
        tokensource: &Bound<'_, PyAny>,
        outfile: &Bound<'_, PyAny>,
    ) -> PyResult<()> {
        let py = slf.py();
        if let Err(e) = outfile.call_method1("write", (PyBytes::new(py, b""),)) {
            if e.is_instance_of::<PyTypeError>(py) {
                return Err(PyTypeError::new_err(
                    "The raw tokens formatter needs a binary output file",
                ));
            }
            return Err(e);
        }
        let compress: String = slf.getattr("compress")?.extract().unwrap_or_default();
        let buffered = compress == "gz" || compress == "bz2";
        if compress == "gz" {
            outfile.call_method1(
                "write",
                (PyBytes::new(
                    py,
                    &pygments_port_core::compress::gzip_header(),
                ),),
            )?;
        }
        let pending = std::cell::RefCell::new(Vec::<u8>::new());
        let write = |data: &[u8]| -> PyResult<()> {
            if buffered {
                pending.borrow_mut().extend_from_slice(data);
            } else {
                outfile.call_method1("write", (PyBytes::new(py, data),))?;
            }
            Ok(())
        };
        let ascii = builtin(py, "ascii")?;
        let error_color = slf.getattr("error_color")?;
        let colored = error_color.is_truthy()?;
        let error_tok = if colored {
            Some(own()?.token.bind(py).getattr("Token")?.getattr("Error")?)
        } else {
            None
        };
        for item in tokensource.try_iter()? {
            let (ttype, value) = unpack2(&item?)?;
            let a: String = ascii.call1((&ttype,))?.extract()?;
            let b: String = ascii.call1((&value,))?.extract()?;
            let line = format!("{a}\t{b}\n");
            match &error_tok {
                Some(err) if ttype.is(err) => {
                    let c: String = own()?
                        .console
                        .bind(py)
                        .getattr("colorize")?
                        .call1((&error_color, line))?
                        .extract()?;
                    write(c.as_bytes())?;
                }
                _ => {
                    write(line.as_bytes())?;
                }
            }
        }
        if buffered {
            let data = pending.take();
            let out = if compress == "gz" {
                pygments_port_core::compress::gzip_body(&data)
            } else {
                pygments_port_core::compress::bzip2(&data)
            };
            outfile.call_method1("write", (PyBytes::new(py, &out),))?;
        }
        if compress != "gz" {
            outfile.call_method0("flush")?;
        }
        Ok(())
    }

    fn __reduce__<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyTuple>> {
        reduce(slf.as_any())
    }
}

#[pyclass(extends=Formatter, subclass, dict, weakref, name = "TestcaseFormatter")]
struct TestcaseFormatter;

#[pymethods]
impl TestcaseFormatter {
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
        "Testcase"
    }
    #[classattr]
    fn aliases() -> Vec<&'static str> {
        vec!["testcase"]
    }

    #[pyo3(signature = (**options))]
    fn __init__(slf: &Bound<'_, Self>, options: Option<&Bound<'_, PyDict>>) -> PyResult<()> {
        let empty;
        let options = match options {
            Some(o) => o,
            None => {
                empty = PyDict::new(slf.py());
                &empty
            }
        };
        init_base(slf.as_any(), options)?;
        let enc = slf.getattr("encoding")?;
        if !enc.is_none() && !enc.eq("utf-8")? {
            return Err(PyValueError::new_err(
                "Only None and utf-8 are allowed encodings.",
            ));
        }
        Ok(())
    }

    fn format(
        slf: &Bound<'_, Self>,
        tokensource: &Bound<'_, PyAny>,
        outfile: &Bound<'_, PyAny>,
    ) -> PyResult<()> {
        let py = slf.py();
        let fmt = builtin(py, "format")?;
        let mut rawbuf: Vec<Bound<'_, PyAny>> = Vec::new();
        let mut outbuf: Vec<Bound<'_, PyAny>> = Vec::new();
        for item in tokensource.try_iter()? {
            let (ttype, value) = unpack2(&item?)?;
            let line = str_join(
                py,
                vec![
                    PyString::new(py, "            (").into_any(),
                    fmt.call1((&ttype, ""))?,
                    PyString::new(py, ", ").into_any(),
                    value.repr()?.into_any(),
                    PyString::new(py, "),\n").into_any(),
                ],
            )?;
            rawbuf.push(value);
            outbuf.push(line);
        }
        let raw = str_join(py, rawbuf)?;
        let before = str_join(
            py,
            vec![
                PyString::new(py, fo::TESTCASE_BEFORE_PREFIX).into_any(),
                raw.repr()?.into_any(),
                PyString::new(py, fo::TESTCASE_BEFORE_SUFFIX).into_any(),
            ],
        )?;
        let during = str_join(py, outbuf)?;
        let after = PyString::new(py, fo::TESTCASE_AFTER).into_any();
        if slf.getattr("encoding")?.is_none() {
            let all = str_join(py, vec![before, during, after])?;
            outfile.call_method1("write", (all,))?;
        } else {
            for part in [before, during, after] {
                outfile.call_method1("write", (part.call_method1("encode", ("utf-8",))?,))?;
            }
        }
        outfile.call_method0("flush")?;
        Ok(())
    }

    fn __reduce__<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyTuple>> {
        reduce(slf.as_any())
    }
}

/// Adds this task's classes, functions and constants to their modules.
pub fn register(mods: &Mods<'_>) -> PyResult<()> {
    let py = mods.root().py();
    let _ = OWN.set(Own {
        util: mods.get("util").clone().into_any().unbind(),
        styles: mods.get("styles").clone().into_any().unbind(),
        console: mods.get("console").clone().into_any().unbind(),
        token: mods.get("token").clone().into_any().unbind(),
    });
    let fm = mods.get("formatter");
    fm.add_class::<Formatter>()?;
    fm.getattr("Formatter")?
        .setattr("__module__", "pygments.formatter")?;
    let cls = fm.getattr("Formatter")?;
    cls.setattr("__doc__", FORMATTER_DOC)?;
    cls.setattr("name", py.None())?;
    cls.setattr("aliases", PyList::empty(py))?;
    cls.setattr("filenames", PyList::empty(py))?;
    cls.setattr("unicodeoutput", true)?;
    let om = mods.get("formatters.other");
    om.add_class::<NullFormatter>()?;
    om.getattr("NullFormatter")?
        .setattr("__module__", "pygments.formatters.other")?;
    om.add_class::<RawTokenFormatter>()?;
    om.getattr("RawTokenFormatter")?
        .setattr("__module__", "pygments.formatters.other")?;
    om.add_class::<TestcaseFormatter>()?;
    om.getattr("TestcaseFormatter")?
        .setattr("__module__", "pygments.formatters.other")?;
    fm.add("__all__", vec!["Formatter"])?;
    om.add(
        "__all__",
        vec!["NullFormatter", "RawTokenFormatter", "TestcaseFormatter"],
    )?;
    om.getattr("NullFormatter")?.setattr("__doc__", NULL_DOC)?;
    om.getattr("RawTokenFormatter")?
        .setattr("__doc__", RAW_DOC)?;
    om.getattr("TestcaseFormatter")?
        .setattr("__doc__", TESTCASE_DOC)?;
    Ok(())
}
