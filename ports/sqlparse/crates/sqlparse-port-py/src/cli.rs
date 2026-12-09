//! Python bindings for `cli`: an `argparse`-like parser implemented in Rust.

use pyo3::exceptions::{PyOSError, PyRuntimeError, PySystemExit, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::{PyDict, PyList, PyString, PyTuple};
use sqlparse_port_core::cli::{self as core, Sink, Stop, Ty};

use crate::exceptions::SQLParseError;
use crate::top;

const PLACEHOLDER: &str = "\u{0}non-str";
const VERSION: &str = "0.6.1";

/// `argparse.Namespace`.
#[pyclass(name = "Namespace", module = "argparse", dict, subclass, extends = NamespaceBase)]
pub struct Namespace;

/// `argparse._AttributeHolder` as the base of `Namespace`.
#[pyclass(name = "_AttributeHolder", module = "argparse", subclass)]
pub struct NamespaceBase;

#[pymethods]
impl Namespace {
    fn __reduce__<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyTuple>> {
        let py = slf.py();
        if !slf.get_type().is(py.get_type::<Namespace>()) {
            return crate::utils::reduce_with_dict(slf.as_any());
        }
        // The class is not importable as `argparse.Namespace` (it is not the real one), so
        // rebuild through a function of this package.
        let func = crate::top::root(py)?
            .getattr("cli")?
            .getattr("_make_namespace")?;
        let state = slf.getattr("__dict__")?.call_method0("copy")?;
        PyTuple::new(py, [func, PyTuple::new(py, [state])?.into_any()])
    }

    #[new]
    #[pyo3(signature = (**kwargs))]
    fn new(kwargs: Option<&Bound<'_, PyDict>>) -> PyClassInitializer<Self> {
        let _ = kwargs;
        PyClassInitializer::from(NamespaceBase).add_subclass(Self)
    }

    #[pyo3(signature = (**kwargs))]
    fn __init__(slf: &Bound<'_, Self>, kwargs: Option<&Bound<'_, PyDict>>) -> PyResult<()> {
        if let Some(kw) = kwargs {
            for (k, v) in kw.iter() {
                slf.setattr(k.cast::<PyString>()?, v)?;
            }
        }
        Ok(())
    }

    fn __repr__(slf: &Bound<'_, Self>) -> PyResult<String> {
        let d = slf.getattr("__dict__")?;
        let mut parts = Vec::new();
        for (k, v) in d.cast::<PyDict>()?.iter() {
            let k: String = k.extract()?;
            let v: String = v.repr()?.extract()?;
            parts.push(format!("{k}={v}"));
        }
        let name: String = slf.get_type().getattr("__name__")?.extract()?;
        Ok(format!("{name}({})", parts.join(", ")))
    }

    fn __eq__(slf: &Bound<'_, Self>, other: &Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
        let py = slf.py();
        if !other.is_instance_of::<Namespace>() {
            return Ok(py.NotImplemented());
        }
        let eq = slf.getattr("__dict__")?.eq(other.getattr("__dict__")?)?;
        Ok(eq.into_pyobject(py)?.to_owned().into_any().unbind())
    }

    fn __contains__(slf: &Bound<'_, Self>, key: &Bound<'_, PyAny>) -> PyResult<bool> {
        slf.getattr("__dict__")?.contains(key)
    }
}

fn columns() -> usize {
    std::env::var("COLUMNS")
        .ok()
        .and_then(|v| v.trim().parse::<i64>().ok())
        .filter(|c| *c > 0)
        .map_or(80, |c| c as usize)
}

fn write_stdout(py: Python<'_>, text: &str, flush: bool) -> PyResult<()> {
    let kw = PyDict::new(py);
    kw.set_item("end", "")?;
    kw.set_item("flush", flush)?;
    py.import("builtins")?
        .getattr("print")?
        .call((text,), Some(&kw))?;
    Ok(())
}

static STREAMS: PyOnceLock<Py<PyAny>> = PyOnceLock::new();

/// Remember the getter the package root hands over; it returns
/// `(stdin, stdout, stderr, argv)` as they are at call time.
#[pyfunction]
pub fn __wrapper_use_streams__(py: Python<'_>, getter: Bound<'_, PyAny>) -> PyResult<()> {
    let _ = STREAMS.set(py, getter.unbind());
    Ok(())
}

/// `(stdin, stdout, stderr, argv)` as they are now.
fn streams<'py>(py: Python<'py>) -> PyResult<Bound<'py, PyTuple>> {
    let getter = STREAMS
        .get(py)
        .ok_or_else(|| PyRuntimeError::new_err("standard streams are not available"))?;
    Ok(getter.bind(py).call0()?.cast_into::<PyTuple>()?)
}

fn write_stderr(py: Python<'_>, text: &str) -> PyResult<()> {
    streams(py)?.get_item(2)?.call_method1("write", (text,))?;
    Ok(())
}

struct PySink<'a, 'py> {
    py: Python<'py>,
    ns: &'a Bound<'py, PyAny>,
    failure: Option<PyErr>,
}

impl PySink<'_, '_> {
    fn set(&mut self, name: &str, value: Bound<'_, PyAny>) {
        if let Err(e) = self.ns.setattr(name, value) {
            self.failure.get_or_insert(e);
        }
    }
}

impl Sink for PySink<'_, '_> {
    fn flag(&mut self, opt: usize) {
        if let Some(dest) = core::OPTS.get(opt).and_then(|o| o.dest) {
            let t = pyo3::types::PyBool::new(self.py, true)
                .to_owned()
                .into_any();
            self.set(dest, t);
        }
    }

    fn value(&mut self, opt: usize, raw: &str) -> Result<(), String> {
        let Some(o) = core::OPTS.get(opt) else {
            return Ok(());
        };
        let Some(dest) = o.dest else {
            return Ok(());
        };
        let py = self.py;
        let builtins = py.import("builtins").map_err(|e| e.to_string())?;
        let s = PyString::new(py, raw);
        let value: Bound<'_, PyAny> = match o.ty {
            Ty::Str => s.into_any(),
            Ty::Int => match builtins.getattr("int").and_then(|f| f.call1((&s,))) {
                Ok(v) => v,
                Err(e)
                    if e.is_instance_of::<PyValueError>(py)
                        || e.is_instance_of::<PyTypeError>(py) =>
                {
                    return Err(format!("invalid int value: {}", core::py_repr(raw)));
                }
                Err(e) => {
                    self.failure.get_or_insert(e);
                    return Ok(());
                }
            },
            Ty::Bool => match builtins.getattr("bool").and_then(|f| f.call1((&s,))) {
                Ok(v) => v,
                Err(e) => {
                    self.failure.get_or_insert(e);
                    return Ok(());
                }
            },
        };
        if let Some(choices) = o.choices {
            if !choices.contains(&raw) {
                return Err(format!(
                    "invalid choice: {} (choose from {})",
                    core::py_repr(raw),
                    choices.join(", ")
                ));
            }
        }
        self.set(dest, value);
        Ok(())
    }

    fn positionals(&mut self, values: Vec<String>) {
        if let Ok(l) = PyList::new(self.py, values) {
            self.set("filename", l.into_any());
        }
    }
}

/// An `argparse.ArgumentParser`-like object for `sqlformat`.
#[pyclass(name = "ArgumentParser", module = "argparse", subclass, extends = AttributeHolder)]
pub struct ArgumentParser;

/// `argparse._AttributeHolder` (only to keep the class hierarchy).
#[pyclass(name = "_AttributeHolder", module = "argparse", subclass, extends = ActionsContainer)]
pub struct AttributeHolder;

/// `argparse._ActionsContainer` (only to keep the class hierarchy).
#[pyclass(name = "_ActionsContainer", module = "argparse", subclass)]
pub struct ActionsContainer;

fn exit_err(code: i32) -> PyErr {
    PySystemExit::new_err(code)
}

/// Rebuild an `argparse.Namespace` from its attributes (used when unpickling).
#[pyfunction]
fn _make_namespace<'py>(
    py: Python<'py>,
    state: &Bound<'py, PyDict>,
) -> PyResult<Bound<'py, PyAny>> {
    let ns = py.get_type::<Namespace>().call0()?;
    ns.getattr("__dict__")?.call_method1("update", (state,))?;
    Ok(ns)
}

#[pymethods]
impl ArgumentParser {
    /// The original holds a local function, so pickling fails like this.
    fn __reduce__(&self) -> PyResult<()> {
        Err(pyo3::exceptions::PyAttributeError::new_err(
            "Can't get local object 'ArgumentParser.__init__.<locals>.identity'",
        ))
    }

    fn __copy__<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyAny>> {
        let cls = slf.get_type();
        cls.call_method1("__new__", (&cls,))
    }

    #[pyo3(signature = (_memo=None))]
    fn __deepcopy__<'py>(
        slf: &Bound<'py, Self>,
        _memo: Option<&Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, PyAny>> {
        Self::__copy__(slf)
    }

    #[new]
    #[pyo3(signature = (*_args, **_kwargs))]
    fn new(
        _args: &Bound<'_, PyTuple>,
        _kwargs: Option<&Bound<'_, PyDict>>,
    ) -> PyClassInitializer<Self> {
        PyClassInitializer::from(ActionsContainer)
            .add_subclass(AttributeHolder)
            .add_subclass(Self)
    }

    #[getter]
    fn prog(&self) -> &'static str {
        core::PROG
    }

    #[getter]
    fn usage(&self) -> &'static str {
        core::USAGE
    }

    #[getter]
    fn description(&self) -> &'static str {
        core::DESCRIPTION
    }

    #[getter]
    fn epilog(&self) -> Option<&'static str> {
        None
    }

    #[getter]
    fn add_help(&self) -> bool {
        true
    }

    #[getter]
    fn allow_abbrev(&self) -> bool {
        true
    }

    #[getter]
    fn exit_on_error(&self) -> bool {
        true
    }

    #[getter]
    fn prefix_chars(&self) -> &'static str {
        "-"
    }

    fn __repr__(&self) -> String {
        format!(
            "ArgumentParser(prog='{}', usage='{}', description={}, formatter_class=<class 'argparse.HelpFormatter'>, conflict_handler='error', add_help=True)",
            core::PROG,
            core::USAGE,
            core::py_repr(core::DESCRIPTION)
        )
    }

    fn format_usage(&self) -> String {
        format!("{}\n", core::format_usage().trim_matches('\n'))
    }

    fn format_help(&self) -> String {
        core::format_help(columns())
    }

    #[pyo3(signature = (file=None))]
    fn print_usage(&self, py: Python<'_>, file: Option<Bound<'_, PyAny>>) -> PyResult<()> {
        self.print_to(py, &self.format_usage(), file)
    }

    #[pyo3(signature = (file=None))]
    fn print_help(&self, py: Python<'_>, file: Option<Bound<'_, PyAny>>) -> PyResult<()> {
        self.print_to(py, &self.format_help(), file)
    }

    #[pyo3(signature = (status=None, message=None))]
    fn exit(
        &self,
        py: Python<'_>,
        status: Option<Bound<'_, PyAny>>,
        message: Option<Bound<'_, PyAny>>,
    ) -> PyResult<()> {
        if let Some(m) = message {
            if m.is_truthy()? {
                write_stderr(py, &m.str()?.to_string_lossy())?;
            }
        }
        match status {
            Some(s) => Err(PySystemExit::new_err((s.unbind(),))),
            None => Err(exit_err(0)),
        }
    }

    fn error(&self, py: Python<'_>, message: &Bound<'_, PyAny>) -> PyResult<()> {
        write_stderr(py, &self.format_usage())?;
        let msg = message.str()?;
        write_stderr(
            py,
            &format!("{}: error: {}\n", core::PROG, msg.to_string_lossy()),
        )?;
        Err(exit_err(2))
    }

    #[pyo3(signature = (args=None, namespace=None))]
    fn parse_args<'py>(
        &self,
        py: Python<'py>,
        args: Option<Bound<'py, PyAny>>,
        namespace: Option<Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let (ns, extras) = self.parse_known_args(py, args, namespace)?;
        if !extras.is_empty() {
            return self
                .error_str(py, &format!("unrecognized arguments: {}", extras.join(" ")))
                .map(|()| ns);
        }
        Ok(ns)
    }

    #[pyo3(signature = (args=None, namespace=None))]
    fn parse_known_args<'py>(
        &self,
        py: Python<'py>,
        args: Option<Bound<'py, PyAny>>,
        namespace: Option<Bound<'py, PyAny>>,
    ) -> PyResult<(Bound<'py, PyAny>, Vec<String>)> {
        let mut others: Vec<Bound<'py, PyAny>> = Vec::new();
        let list: Vec<String> = match args {
            Some(a) => {
                let l = py.import("builtins")?.getattr("list")?.call1((a,))?;
                l.try_iter()?
                    .map(|x| {
                        let x = x?;
                        match x.extract::<String>() {
                            Ok(s) => Ok(s),
                            Err(_) => {
                                others.push(x);
                                Ok(PLACEHOLDER.to_string())
                            }
                        }
                    })
                    .collect::<PyResult<_>>()?
            }
            None => {
                let argv = streams(py)?.get_item(3)?;
                let rest = argv.get_item(pyo3::types::PySlice::new(py, 1, isize::MAX, 1))?;
                rest.try_iter()?
                    .map(|x| {
                        let x = x?;
                        match x.extract::<String>() {
                            Ok(s) => Ok(s),
                            Err(_) => {
                                others.push(x);
                                Ok(PLACEHOLDER.to_string())
                            }
                        }
                    })
                    .collect::<PyResult<_>>()?
            }
        };
        let ns = match namespace {
            Some(n) => n,
            None => py.get_type::<Namespace>().call0()?,
        };
        for dest in core::namespace_order() {
            if !ns.hasattr(dest)? {
                let default: Bound<'py, PyAny> = match dest {
                    "filename" | "outfile" | "keyword_case" | "identifier_case"
                    | "output_format" => py.None().into_bound(py),
                    "indent_width" => 2i64.into_pyobject(py)?.into_any(),
                    "wrap_after" => 0i64.into_pyobject(py)?.into_any(),
                    "encoding" => PyString::new(py, "utf-8").into_any(),
                    _ => false.into_pyobject(py)?.to_owned().into_any(),
                };
                ns.setattr(dest, default)?;
            }
        }
        let mut sink = PySink {
            py,
            ns: &ns,
            failure: None,
        };
        let result = core::parse(&list, &mut sink);
        if let Some(e) = sink.failure.take() {
            return Err(e);
        }
        if !others.is_empty() {
            if let Ok(f) = ns.getattr("filename") {
                if let Ok(l) = f.cast::<PyList>() {
                    let mut it = others.into_iter();
                    for i in 0..l.len() {
                        if l.get_item(i)?
                            .extract::<String>()
                            .is_ok_and(|v| v == PLACEHOLDER)
                        {
                            if let Some(o) = it.next() {
                                l.set_item(i, o)?;
                            }
                        }
                    }
                }
            }
        }
        match result {
            Ok(extras) => Ok((ns, extras)),
            Err(Stop::Error(m)) => self.error_str(py, &m).map(|()| (ns, Vec::new())),
            Err(Stop::Help) => {
                write_stdout(py, &self.format_help(), false)?;
                Err(exit_err(0))
            }
            Err(Stop::Version) => {
                write_stdout(py, &core::format_version(VERSION, columns()), false)?;
                Err(exit_err(0))
            }
        }
    }
}

impl ArgumentParser {
    fn print_to(&self, py: Python<'_>, text: &str, file: Option<Bound<'_, PyAny>>) -> PyResult<()> {
        match file {
            None => write_stdout(py, text, false),
            Some(f) if f.is_none() => write_stdout(py, text, false),
            Some(f) => {
                if !text.is_empty() {
                    let _ = f.call_method1("write", (text,));
                }
                Ok(())
            }
        }
    }

    fn error_str(&self, py: Python<'_>, msg: &str) -> PyResult<()> {
        self.error(py, PyString::new(py, msg).as_any())
    }
}

/// Build the command line parser.
#[pyfunction]
fn create_parser(py: Python<'_>) -> PyResult<Py<ArgumentParser>> {
    Py::new(
        py,
        PyClassInitializer::from(ActionsContainer)
            .add_subclass(AttributeHolder)
            .add_subclass(ArgumentParser),
    )
}

fn report(py: Python<'_>, msg: &str) -> PyResult<i64> {
    write_stderr(py, &format!("[ERROR] {msg}\n"))?;
    Ok(1)
}

fn read_input<'py>(
    py: Python<'py>,
    filename: &str,
    encoding: &Bound<'py, PyAny>,
) -> PyResult<Result<String, String>> {
    let builtins = py.import("builtins")?;
    let kw = PyDict::new(py);
    kw.set_item("encoding", encoding)?;
    if filename == "-" {
        let buffer = streams(py)?.get_item(0)?.getattr("buffer")?;
        let wrapper_cls = builtins
            .getattr("open")?
            .getattr("__self__")?
            .getattr("TextIOWrapper")?;
        let wrapper = wrapper_cls.call((buffer,), Some(&kw))?;
        let data = wrapper.call_method0("read");
        let _ = wrapper.call_method0("detach");
        return Ok(Ok(data?.extract()?));
    }
    let f = match builtins.getattr("open")?.call((filename,), Some(&kw)) {
        Ok(f) => f,
        Err(e) if e.is_instance_of::<PyOSError>(py) => {
            return Ok(Err(format!(
                "Failed to read {filename}: {}",
                e.value(py).str()?.to_string_lossy()
            )))
        }
        Err(e) => return Err(e),
    };
    let lines = f.call_method0("readlines");
    let _ = f.call_method0("close");
    match lines {
        Ok(l) => Ok(Ok(PyString::new(py, "")
            .call_method1("join", (l,))?
            .extract()?)),
        Err(e) if e.is_instance_of::<PyOSError>(py) => Ok(Err(format!(
            "Failed to read {filename}: {}",
            e.value(py).str()?.to_string_lossy()
        ))),
        Err(e) => Err(e),
    }
}

fn process_file(py: Python<'_>, filename: &str, args: &Bound<'_, PyAny>) -> PyResult<i64> {
    let inplace = args.getattr("inplace")?.is_truthy()?;
    if filename == "-" && inplace {
        return report(py, "Cannot use --in-place with stdin");
    }
    let encoding = args.getattr("encoding")?;
    let data = match read_input(py, filename, &encoding)? {
        Ok(d) => d,
        Err(m) => return report(py, &m),
    };

    let opts = args.getattr("__dict__")?;
    let opts = match crate::formatter::validate_options(opts) {
        Ok(o) => o,
        Err(e) if e.is_instance_of::<SQLParseError>(py) => {
            return report(
                py,
                &format!("Invalid options: {}", e.value(py).str()?.to_string_lossy()),
            );
        }
        Err(e) => return Err(e),
    };
    let kw = opts.cast::<PyDict>()?.copy()?;
    let format = top::root(py)?.getattr("format")?;
    let formatted = match format.call((data,), Some(&kw)) {
        Ok(s) => s,
        Err(e) if e.is_instance_of::<SQLParseError>(py) => {
            return report(
                py,
                &format!(
                    "Failed to format {filename}: {}",
                    e.value(py).str()?.to_string_lossy()
                ),
            );
        }
        Err(e) => return Err(e),
    };

    let outfile: Bound<'_, PyAny> = if inplace {
        PyString::new(py, filename).into_any()
    } else {
        let o = args.getattr("outfile")?;
        if o.is_truthy()? {
            o
        } else {
            write_stdout(py, &formatted.str()?.to_string_lossy(), true)?;
            return Ok(0);
        }
    };
    let kw = PyDict::new(py);
    kw.set_item("encoding", &encoding)?;
    let stream = match py
        .import("builtins")?
        .getattr("open")?
        .call((&outfile, "w"), Some(&kw))
    {
        Ok(f) => f,
        Err(e) if e.is_instance_of::<PyOSError>(py) => {
            return report(
                py,
                &format!("Failed to open {}: {}", outfile.str()?, e.value(py).str()?),
            );
        }
        Err(e) => return Err(e),
    };
    let written = stream.call_method1("write", (&formatted,));
    let closed = stream.call_method0("close");
    for r in [written, closed] {
        match r {
            Ok(_) => {}
            Err(e) if e.is_instance_of::<PyOSError>(py) => {
                return report(
                    py,
                    &format!("Failed to open {}: {}", outfile.str()?, e.value(py).str()?),
                );
            }
            Err(e) => return Err(e),
        }
    }
    Ok(0)
}

/// Run the command line app.
#[pyfunction]
#[pyo3(signature = (args=None))]
fn main(py: Python<'_>, args: Option<Bound<'_, PyAny>>) -> PyResult<i64> {
    let parser = create_parser(py)?;
    let parsed = parser.bind(py).call_method1("parse_args", (args,))?;
    let filenames = parsed.getattr("filename")?;
    let n = filenames.len()?;
    if n > 1 {
        if parsed.getattr("outfile")?.is_truthy()? {
            return report(py, "Cannot use -o/--outfile with multiple files");
        }
        if !parsed.getattr("inplace")?.is_truthy()? {
            return report(py, "Multiple files require --in-place flag");
        }
    }
    let mut exit_code = 0;
    for filename in filenames.try_iter()? {
        let filename = filename?;
        let Ok(filename) = filename.extract::<String>() else {
            let kw = PyDict::new(py);
            kw.set_item("encoding", parsed.getattr("encoding")?)?;
            py.import("builtins")?
                .getattr("open")?
                .call((filename,), Some(&kw))?;
            continue;
        };
        let result = process_file(py, &filename, &parsed)?;
        if result != 0 {
            exit_code = result;
        }
    }
    Ok(exit_code)
}

/// `python -m sqlparse`: `sys.exit(main())`.
#[pyfunction]
fn run_main(py: Python<'_>) -> PyResult<()> {
    let code = main(py, None)?;
    Err(PySystemExit::new_err(code))
}

/// `python -m sqlparse.cli`: the original module has no `__main__` block.
#[pyfunction]
fn run_nothing() {}

/// Entry points for `python -m`, keyed by submodule name.
pub fn wrapper_main(py: Python<'_>) -> PyResult<Bound<'_, PyDict>> {
    let d = PyDict::new(py);
    d.set_item("__main__", wrap_pyfunction!(run_main, py)?)?;
    d.set_item("cli", wrap_pyfunction!(run_nothing, py)?)?;
    Ok(d)
}

/// Fill the module `cli`.
pub fn populate(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.setattr("__name__", "sqlparse.cli")?;
    module.add_function(wrap_pyfunction!(create_parser, module)?)?;
    module.add_function(wrap_pyfunction!(main, module)?)?;
    module.add_function(wrap_pyfunction!(_make_namespace, module)?)?;
    Ok(())
}
