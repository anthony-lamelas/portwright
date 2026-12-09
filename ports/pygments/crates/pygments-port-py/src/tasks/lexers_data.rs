//! Python layer of plan task `lexers_data`: `pygments.lexers.data`.

use std::sync::{Arc, OnceLock};

use pygments_port_core::lexers_data::{json_ld_tokens, json_tokens, JsonToken};
use pyo3::exceptions::PyTypeError;
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList, PySet, PyString, PyTuple};

use super::core_misc::{pystr_from_slice, pystr_to_vec, token_to_py};
use super::lexer_base::{arg, class_dict, make_gen, pyfn, truthy, PyFunc, Sig};
use crate::Mods;

const MODULE: &str = "pygments.lexers.data";

const YAML_CTX_DOC: &str = "Indentation context for the YAML lexer.";
const YAML_DOC: &str = r#"
    Lexer for YAML, a human-friendly data serialization
    language.
    "#;
const JSON_DOC: &str = r#"
    For JSON data structures.

    Javascript-style comments are supported (like ``/* */`` and ``//``),
    though comments are not part of the JSON specification.
    This allows users to highlight JSON as it is used in the wild.

    No validation is performed on the input JSON document.
    "#;
const JSON_BARE_DOC: &str = r#"
    For JSON data structures (with missing object curly braces).

    .. deprecated:: 2.8.0

       Behaves the same as `JsonLexer` now.
    "#;
const JSON_LD_DOC: &str = r#"
    For JSON-LD linked data.
    "#;

static YAML_CLS: OnceLock<Py<PyAny>> = OnceLock::new();
static YAML_CTX_CLS: OnceLock<Py<PyAny>> = OnceLock::new();
static JSON_CLS: OnceLock<Py<PyAny>> = OnceLock::new();
static JSON_LD_CLS: OnceLock<Py<PyAny>> = OnceLock::new();

fn builtin<'py>(py: Python<'py>, name: &str) -> PyResult<Bound<'py, PyAny>> {
    py.import("builtins")?.getattr(name)
}

fn tok(py: Python<'_>, path: &str) -> Py<PyAny> {
    let path = if path == "Whitespace" {
        "Text.Whitespace"
    } else {
        path
    };
    token_to_py(py, pygments_port_core::TokenType::from_path(path))
}

// ------------------------------------------------------------------ JSON

/// Items of the lexer's `text` (code points) plus, for non-`str` input, the original items.
type JsonInput = (Vec<u32>, Option<Vec<Py<PyAny>>>);

fn json_input(text: &Bound<'_, PyAny>) -> PyResult<JsonInput> {
    if text.is_instance_of::<PyString>() {
        return Ok((pystr_to_vec(text)?, None));
    }
    let it = builtin(text.py(), "iter")?.call1((text,))?;
    let mut chars = Vec::new();
    let mut items = Vec::new();
    for x in it.try_iter()? {
        let x = x?;
        if let Ok(s) = x.cast::<PyString>() {
            let v = pystr_to_vec(s)?;
            chars.push(if v.len() == 1 {
                v.first().copied().unwrap_or(0x11_0000)
            } else {
                0x11_0000
            });
        } else {
            // hashing is part of `character in set`
            x.hash()?;
            chars.push(0x11_0000);
        }
        items.push(x.unbind());
    }
    Ok((chars, Some(items)))
}

fn json_values(
    py: Python<'_>,
    tokens: &[JsonToken],
    text: &[u32],
    items: Option<&[Py<PyAny>]>,
) -> PyResult<Vec<Py<PyAny>>> {
    let mut out = Vec::with_capacity(tokens.len());
    for t in tokens {
        let value: Py<PyAny> = match items {
            Some(items) if t.end == t.start + 1 => match items.get(t.start) {
                Some(it) => it.clone_ref(py),
                None => py.None(),
            },
            _ => {
                let s = text.get(t.start..t.end).unwrap_or(&[]);
                pystr_from_slice(py, s)?.into_any().unbind()
            }
        };
        let tup = PyTuple::new(
            py,
            [
                t.start.into_pyobject(py)?.into_any(),
                token_to_py(py, t.kind.token_type()).into_bound(py),
                value.into_bound(py),
            ],
        )?;
        out.push(tup.into_any().unbind());
    }
    Ok(out)
}

fn json_gen(
    qual: &'static str,
    f: fn(&[u32]) -> Vec<JsonToken>,
) -> impl Fn(&Bound<'_, PyTuple>, Option<&Bound<'_, PyDict>>) -> PyResult<Py<PyAny>> + Send + Sync {
    move |a, k| {
        let sig = Sig {
            qual,
            params: &["self", "text"],
            required: 2,
            var_kw: false,
        };
        let py = a.py();
        let (slots, _) = sig.bind(a, k)?;
        let text = arg(&slots, 1)?.clone().unbind();
        let mut queue: Option<std::vec::IntoIter<Py<PyAny>>> = None;
        make_gen(py, move |py| {
            if queue.is_none() {
                let (chars, items) = json_input(text.bind(py))?;
                let toks = f(&chars);
                queue = Some(json_values(py, &toks, &chars, items.as_deref())?.into_iter());
            }
            Ok(queue.as_mut().and_then(Iterator::next))
        })
    }
}

fn char_set<'py>(py: Python<'py>, chars: &str) -> PyResult<Bound<'py, PySet>> {
    PySet::new(py, chars.chars().map(|c| c.to_string()))
}

// ------------------------------------------------------------------ YAML callbacks

type Body = dyn for<'py> Fn(Python<'py>, &Bound<'py, PyAny>, &Bound<'py, PyAny>) -> PyResult<Vec<Py<PyAny>>>
    + Send
    + Sync;

fn make_callback(py: Python<'_>, qual: &str, body: Arc<Body>) -> PyResult<Py<PyAny>> {
    let f = pyfn(py, qual, move |a, k| {
        const SIG: Sig = Sig {
            qual: "callback",
            params: &["lexer", "match", "context"],
            required: 3,
            var_kw: false,
        };
        let py = a.py();
        let (slots, _) = SIG.bind(a, k)?;
        let m = arg(&slots, 1)?.clone().unbind();
        let ctx = arg(&slots, 2)?.clone().unbind();
        let body = body.clone();
        let mut queue: Option<std::vec::IntoIter<Py<PyAny>>> = None;
        make_gen(py, move |py| {
            if queue.is_none() {
                queue = Some(body(py, m.bind(py), ctx.bind(py))?.into_iter());
            }
            Ok(queue.as_mut().and_then(Iterator::next))
        })
    })?;
    f.bind(py).setattr("__module__", MODULE)?;
    Ok(f.into_any())
}

fn group0(m: &Bound<'_, PyAny>) -> PyResult<Vec<u32>> {
    pystr_to_vec(&m.call_method0("group")?)
}

fn geti(ctx: &Bound<'_, PyAny>, name: &str) -> PyResult<i64> {
    ctx.getattr(name)?.extract()
}

fn norm(i: i64, len: usize) -> usize {
    let len_i = i64::try_from(len).unwrap_or(i64::MAX);
    let j = if i < 0 {
        (i + len_i).max(0)
    } else {
        i.min(len_i)
    };
    usize::try_from(j).unwrap_or(len)
}

/// `text[lo:hi]` with Python's slice semantics.
fn pyslice(text: &[u32], lo: Option<i64>, hi: Option<i64>) -> &[u32] {
    let l = lo.map_or(0, |v| norm(v, text.len()));
    let h = hi.map_or(text.len(), |v| norm(v, text.len()));
    if h <= l {
        &[]
    } else {
        text.get(l..h).unwrap_or(&[])
    }
}

fn len_i(text: &[u32]) -> i64 {
    i64::try_from(text.len()).unwrap_or(i64::MAX)
}

fn item(
    py: Python<'_>,
    start: &Bound<'_, PyAny>,
    offset: i64,
    tc: &Py<PyAny>,
    text: &[u32],
) -> PyResult<Py<PyAny>> {
    let start = if offset == 0 {
        start.clone()
    } else {
        start.add(offset)?
    };
    let t = PyTuple::new(
        py,
        [
            start,
            tc.bind(py).clone(),
            pystr_from_slice(py, text)?.into_any(),
        ],
    )?;
    Ok(t.into_any().unbind())
}

fn set_pos(m: &Bound<'_, PyAny>, ctx: &Bound<'_, PyAny>) -> PyResult<()> {
    ctx.setattr("pos", m.call_method0("end")?)
}

fn pop_two(ctx: &Bound<'_, PyAny>) -> PyResult<()> {
    let stack = ctx.getattr("stack")?;
    stack.call_method0("pop")?;
    stack.call_method0("pop")?;
    Ok(())
}

fn cb_something(py: Python<'_>, tc: Py<PyAny>) -> PyResult<Py<PyAny>> {
    make_callback(
        py,
        "YamlLexer.something.<locals>.callback",
        Arc::new(move |py, m, ctx| {
            let text = group0(m)?;
            if text.is_empty() {
                return Ok(vec![]);
            }
            let r = item(py, &m.call_method0("start")?, 0, &tc, &text)?;
            set_pos(m, ctx)?;
            Ok(vec![r])
        }),
    )
}

fn cb_reset_indent(py: Python<'_>, tc: Py<PyAny>) -> PyResult<Py<PyAny>> {
    make_callback(
        py,
        "YamlLexer.reset_indent.<locals>.callback",
        Arc::new(move |py, m, ctx| {
            let text = group0(m)?;
            ctx.setattr("indent_stack", PyList::empty(py))?;
            ctx.setattr("indent", -1)?;
            ctx.setattr("next_indent", 0)?;
            ctx.setattr("block_scalar_indent", py.None())?;
            let r = item(py, &m.call_method0("start")?, 0, &tc, &text)?;
            set_pos(m, ctx)?;
            Ok(vec![r])
        }),
    )
}

fn cb_save_indent(py: Python<'_>, tc: Py<PyAny>, start: bool) -> PyResult<Py<PyAny>> {
    make_callback(
        py,
        "YamlLexer.save_indent.<locals>.callback",
        Arc::new(move |py, m, ctx| {
            let mut text = group0(m)?;
            let mut extra: Vec<u32> = Vec::new();
            if start {
                let next = len_i(&text);
                ctx.setattr("next_indent", next)?;
                if next < geti(ctx, "indent")? {
                    while next < geti(ctx, "indent")? {
                        let v = ctx.getattr("indent_stack")?.call_method0("pop")?;
                        ctx.setattr("indent", v)?;
                    }
                    let indent = geti(ctx, "indent")?;
                    if next > indent {
                        extra = pyslice(&text, Some(indent), None).to_vec();
                        text = pyslice(&text, None, Some(indent)).to_vec();
                    }
                }
            } else {
                let n = geti(ctx, "next_indent")? + len_i(&text);
                ctx.setattr("next_indent", n)?;
            }
            let mut out = Vec::new();
            let s = m.call_method0("start")?;
            if !text.is_empty() {
                out.push(item(py, &s, 0, &tc, &text)?);
            }
            if !extra.is_empty() {
                let err = tc.bind(py).getattr("Error")?.unbind();
                out.push(item(py, &s, len_i(&text), &err, &extra)?);
            }
            set_pos(m, ctx)?;
            Ok(out)
        }),
    )
}

fn cb_set_indent(py: Python<'_>, tc: Py<PyAny>, implicit: bool) -> PyResult<Py<PyAny>> {
    make_callback(
        py,
        "YamlLexer.set_indent.<locals>.callback",
        Arc::new(move |py, m, ctx| {
            let text = group0(m)?;
            if geti(ctx, "indent")? < geti(ctx, "next_indent")? {
                let cur = ctx.getattr("indent")?;
                ctx.getattr("indent_stack")?
                    .call_method1("append", (cur,))?;
                ctx.setattr("indent", ctx.getattr("next_indent")?)?;
            }
            if !implicit {
                let n = geti(ctx, "next_indent")? + len_i(&text);
                ctx.setattr("next_indent", n)?;
            }
            let r = item(py, &m.call_method0("start")?, 0, &tc, &text)?;
            set_pos(m, ctx)?;
            Ok(vec![r])
        }),
    )
}

fn cb_set_block_scalar_indent(py: Python<'_>, tc: Py<PyAny>) -> PyResult<Py<PyAny>> {
    make_callback(
        py,
        "YamlLexer.set_block_scalar_indent.<locals>.callback",
        Arc::new(move |py, m, ctx| {
            let text = group0(m)?;
            ctx.setattr("block_scalar_indent", py.None())?;
            if text.is_empty() {
                return Ok(vec![]);
            }
            let increment = m.call_method1("group", (1,))?;
            if truthy(&increment)? {
                let current = geti(ctx, "indent")?.max(0);
                let inc = builtin(py, "int")?.call1((increment,))?;
                ctx.setattr("block_scalar_indent", inc.add(current)?)?;
            }
            let r = item(py, &m.call_method0("start")?, 0, &tc, &text)?;
            set_pos(m, ctx)?;
            Ok(vec![r])
        }),
    )
}

fn cb_empty_line(py: Python<'_>, itc: Py<PyAny>, ctc: Py<PyAny>) -> PyResult<Py<PyAny>> {
    make_callback(
        py,
        "YamlLexer.parse_block_scalar_empty_line.<locals>.callback",
        Arc::new(move |py, m, ctx| {
            let text = group0(m)?;
            let bsi = ctx.getattr("block_scalar_indent")?;
            let s = m.call_method0("start")?;
            let mut out = Vec::new();
            let short = bsi.is_none() || len_i(&text).into_pyobject(py)?.le(&bsi)?;
            if short {
                if !text.is_empty() {
                    out.push(item(py, &s, 0, &itc, &text)?);
                }
            } else {
                let b: i64 = bsi.extract()?;
                let indentation = pyslice(&text, None, Some(b));
                let content = pyslice(&text, Some(b), None);
                out.push(item(py, &s, 0, &itc, indentation)?);
                out.push(item(py, &s, b, &ctc, content)?);
            }
            set_pos(m, ctx)?;
            Ok(out)
        }),
    )
}

fn cb_block_scalar_indent(py: Python<'_>, tc: Py<PyAny>) -> PyResult<Py<PyAny>> {
    make_callback(
        py,
        "YamlLexer.parse_block_scalar_indent.<locals>.callback",
        Arc::new(move |py, m, ctx| {
            let text = group0(m)?;
            let bsi = ctx.getattr("block_scalar_indent")?;
            let n = len_i(&text);
            if bsi.is_none() {
                if n <= geti(ctx, "indent")?.max(0) {
                    pop_two(ctx)?;
                    return Ok(vec![]);
                }
                ctx.setattr("block_scalar_indent", n)?;
            } else if n.into_pyobject(py)?.lt(&bsi)? {
                pop_two(ctx)?;
                return Ok(vec![]);
            }
            if text.is_empty() {
                return Ok(vec![]);
            }
            let r = item(py, &m.call_method0("start")?, 0, &tc, &text)?;
            set_pos(m, ctx)?;
            Ok(vec![r])
        }),
    )
}

fn cb_plain_scalar_indent(py: Python<'_>, tc: Py<PyAny>) -> PyResult<Py<PyAny>> {
    make_callback(
        py,
        "YamlLexer.parse_plain_scalar_indent.<locals>.callback",
        Arc::new(move |py, m, ctx| {
            let text = group0(m)?;
            if len_i(&text) <= geti(ctx, "indent")? {
                pop_two(ctx)?;
                return Ok(vec![]);
            }
            if text.is_empty() {
                return Ok(vec![]);
            }
            let r = item(py, &m.call_method0("start")?, 0, &tc, &text)?;
            set_pos(m, ctx)?;
            Ok(vec![r])
        }),
    )
}

// ------------------------------------------------------------------ factories (class-body functions)

fn factory(
    py: Python<'_>,
    qual: &'static str,
    doc: &'static str,
    params: &'static [&'static str],
    required: usize,
    f: impl Fn(Python<'_>, &[Option<Bound<'_, PyAny>>]) -> PyResult<Py<PyAny>> + Send + Sync + 'static,
) -> PyResult<Py<PyFunc>> {
    let func = pyfn(py, qual, move |a, k| {
        let sig = Sig {
            qual,
            params,
            required,
            var_kw: false,
        };
        let (slots, _) = sig.bind(a, k)?;
        f(a.py(), &slots)
    })?;
    func.bind(py).setattr("__module__", MODULE)?;
    func.bind(py).setattr("__doc__", doc)?;
    Ok(func)
}

fn flag(slots: &[Option<Bound<'_, PyAny>>], i: usize) -> PyResult<bool> {
    match slots.get(i).and_then(Option::as_ref) {
        Some(v) => truthy(v),
        None => Ok(false),
    }
}

fn tc_arg(slots: &[Option<Bound<'_, PyAny>>], i: usize) -> PyResult<Py<PyAny>> {
    Ok(arg(slots, i)?.clone().unbind())
}

/// Builds the rule table of `YamlLexer`.
#[allow(clippy::too_many_lines, reason = "one literal table")]
fn yaml_tokens<'py>(
    py: Python<'py>,
    funcs: &Funcs,
    lexer_mod: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyDict>> {
    let include = lexer_mod.getattr("include")?;
    let bygroups = lexer_mod.getattr("bygroups")?;
    let t = |p: &str| tok(py, p);
    let call = |f: &Py<PyFunc>, args: Vec<Py<PyAny>>| -> PyResult<Py<PyAny>> {
        f.call1(py, PyTuple::new(py, args)?)
    };
    let something = |p: &str| call(&funcs.something, vec![t(p)]);
    let by = |v: Vec<Py<PyAny>>| -> PyResult<Py<PyAny>> {
        Ok(bygroups.call1(PyTuple::new(py, v)?)?.unbind())
    };
    let inc = |n: &str| -> PyResult<Py<PyAny>> { Ok(include.call1((n,))?.unbind()) };
    let st = |v: &[&str]| -> PyResult<Py<PyAny>> { Ok(PyTuple::new(py, v)?.into_any().unbind()) };
    let rule = |re: &str, act: Py<PyAny>, ns: Option<Py<PyAny>>| -> PyResult<Py<PyAny>> {
        let mut v: Vec<Py<PyAny>> = vec![PyString::new(py, re).into_any().unbind(), act];
        if let Some(n) = ns {
            v.push(n);
        }
        Ok(PyTuple::new(py, v)?.into_any().unbind())
    };
    let s = |x: &str| -> Py<PyAny> { PyString::new(py, x).into_any().unbind() };
    let set_indent = |p: &str, implicit: bool| -> PyResult<Py<PyAny>> {
        call(
            &funcs.set_indent,
            vec![
                t(p),
                pyo3::types::PyBool::new(py, implicit)
                    .to_owned()
                    .into_any()
                    .unbind(),
            ],
        )
    };
    let save_indent = |p: &str, start: bool| -> PyResult<Py<PyAny>> {
        call(
            &funcs.save_indent,
            vec![
                t(p),
                pyo3::types::PyBool::new(py, start)
                    .to_owned()
                    .into_any()
                    .unbind(),
            ],
        )
    };
    let reset = |p: &str| call(&funcs.reset_indent, vec![t(p)]);
    let sbsi = || {
        call(
            &funcs.set_block_scalar_indent,
            vec![t("Punctuation.Indicator")],
        )
    };

    let d = PyDict::new(py);
    let put = |name: &str, rules: Vec<Py<PyAny>>| -> PyResult<()> {
        d.set_item(name, PyList::new(py, rules)?)
    };

    put(
        "root",
        vec![
            rule(r"[ ]+(?=#|$)", t("Whitespace"), None)?,
            rule(r"\n+", t("Whitespace"), None)?,
            rule(r"#[^\n]*", t("Comment.Single"), None)?,
            rule(
                r"^%YAML(?=[ ]|$)",
                reset("Name.Tag")?,
                Some(s("yaml-directive")),
            )?,
            rule(
                r"^%TAG(?=[ ]|$)",
                reset("Name.Tag")?,
                Some(s("tag-directive")),
            )?,
            rule(
                r"^(?:---|\.\.\.)(?=[ ]|$)",
                reset("Name.Namespace")?,
                Some(s("block-line")),
            )?,
            rule(
                r"[ ]*(?!\s|$)",
                save_indent("Whitespace", true)?,
                Some(st(&["block-line", "indentation"])?),
            )?,
        ],
    )?;
    put(
        "ignored-line",
        vec![
            rule(r"[ ]+(?=#|$)", t("Whitespace"), None)?,
            rule(r"#[^\n]*", t("Comment.Single"), None)?,
            rule(r"\n", t("Whitespace"), Some(s("#pop:2")))?,
        ],
    )?;
    put(
        "yaml-directive",
        vec![rule(
            r"([ ]+)([0-9]+\.[0-9]+)",
            by(vec![t("Whitespace"), t("Number")])?,
            Some(s("ignored-line")),
        )?],
    )?;
    put(
        "tag-directive",
        vec![rule(
            r##"([ ]+)(!|![\w-]*!)([ ]+)(!|!?[\w;/?:@&=+$,.!~*\'()\[\]%-]+)"##,
            by(vec![
                t("Whitespace"),
                t("Keyword.Type"),
                t("Whitespace"),
                t("Keyword.Type"),
            ])?,
            Some(s("ignored-line")),
        )?],
    )?;
    put(
        "indentation",
        vec![
            rule(r"[ ]*$", something("Whitespace")?, Some(s("#pop:2")))?,
            rule(
                r"[ ]+(?=[?:-](?:[ ]|$))",
                save_indent("Whitespace", false)?,
                None,
            )?,
            rule(
                r"[?:-](?=[ ]|$)",
                set_indent("Punctuation.Indicator", false)?,
                None,
            )?,
            rule(r"[ ]*", save_indent("Whitespace", false)?, Some(s("#pop")))?,
        ],
    )?;
    put(
        "block-line",
        vec![
            rule(r"[ ]*(?=#|$)", something("Whitespace")?, Some(s("#pop")))?,
            rule(r"[ ]+", t("Whitespace"), None)?,
            rule(
                r##"([^#,?\[\]{}"'\n]+)(:)(?=[ ]|$)"##,
                by(vec![t("Name.Tag"), set_indent("Punctuation", true)?])?,
                None,
            )?,
            inc("descriptors")?,
            inc("block-nodes")?,
            inc("flow-nodes")?,
            rule(
                r##"(?=[^\s?:,\[\]{}#&*!|>\'"%@`-]|[?:-]\S)"##,
                something("Name.Variable")?,
                Some(s("plain-scalar-in-block-context")),
            )?,
        ],
    )?;
    put(
        "descriptors",
        vec![
            rule(
                r##"!<[\w#;/?:@&=+$,.!~*\'()\[\]%-]+>"##,
                t("Keyword.Type"),
                None,
            )?,
            rule(
                r##"!(?:[\w-]+!)?[\w#;/?:@&=+$,.!~*\'()\[\]%-]*"##,
                t("Keyword.Type"),
                None,
            )?,
            rule(r"&[\w-]+", t("Name.Label"), None)?,
            rule(r"\*[\w-]+", t("Name.Variable"), None)?,
        ],
    )?;
    put(
        "block-nodes",
        vec![
            rule(
                r":(?=[ ]|$)",
                set_indent("Punctuation.Indicator", true)?,
                None,
            )?,
            rule(
                r"[|>]",
                t("Punctuation.Indicator"),
                Some(st(&["block-scalar-content", "block-scalar-header"])?),
            )?,
        ],
    )?;
    put(
        "flow-nodes",
        vec![
            rule(r"\[", t("Punctuation.Indicator"), Some(s("flow-sequence")))?,
            rule(r"\{", t("Punctuation.Indicator"), Some(s("flow-mapping")))?,
            rule(r"\'", t("String"), Some(s("single-quoted-scalar")))?,
            rule(r#"\""#, t("String"), Some(s("double-quoted-scalar")))?,
        ],
    )?;
    put(
        "flow-collection",
        vec![
            rule(r"[ ]+", t("Whitespace"), None)?,
            rule(r"\n+", t("Whitespace"), None)?,
            rule(r"#[^\n]*", t("Comment.Single"), None)?,
            rule(r"[?:,]", t("Punctuation.Indicator"), None)?,
            inc("descriptors")?,
            inc("flow-nodes")?,
            rule(
                r##"(?=[^\s?:,\[\]{}#&*!|>\'"%@`])"##,
                something("Name.Variable")?,
                Some(s("plain-scalar-in-flow-context")),
            )?,
        ],
    )?;
    put(
        "flow-sequence",
        vec![
            inc("flow-collection")?,
            rule(r"\]", t("Punctuation.Indicator"), Some(s("#pop")))?,
        ],
    )?;
    put(
        "flow-mapping",
        vec![
            rule(
                r##"([^,:?\[\]{}"'\n]+)(:)(?=[ ]|$)"##,
                by(vec![t("Name.Tag"), t("Punctuation")])?,
                None,
            )?,
            inc("flow-collection")?,
            rule(r"\}", t("Punctuation.Indicator"), Some(s("#pop")))?,
        ],
    )?;
    put(
        "block-scalar-content",
        vec![
            rule(r"\n", t("Whitespace"), None)?,
            rule(
                r"^[ ]+$",
                call(
                    &funcs.parse_block_scalar_empty_line,
                    vec![t("Whitespace"), t("Name.Constant")],
                )?,
                None,
            )?,
            rule(
                r"^[ ]*",
                call(&funcs.parse_block_scalar_indent, vec![t("Whitespace")])?,
                None,
            )?,
            rule(r"[\S\t ]+", t("Name.Constant"), None)?,
        ],
    )?;
    put(
        "block-scalar-header",
        vec![
            rule(r"([1-9])?[+-]?(?=[ ]|$)", sbsi()?, Some(s("ignored-line")))?,
            rule(r"[+-]?([1-9])?(?=[ ]|$)", sbsi()?, Some(s("ignored-line")))?,
        ],
    )?;
    put(
        "quoted-scalar-whitespaces",
        vec![
            rule(r"^[ ]+", t("Whitespace"), None)?,
            rule(r"[ ]+$", t("Whitespace"), None)?,
            rule(r"\n+", t("Whitespace"), None)?,
            rule(r"[ \xa0]+", t("Name.Variable"), None)?,
        ],
    )?;
    put(
        "single-quoted-scalar",
        vec![
            inc("quoted-scalar-whitespaces")?,
            rule(r"\'\'", t("String.Escape"), None)?,
            rule(r"[^\s\']+", t("String"), None)?,
            rule(r"\'", t("String"), Some(s("#pop")))?,
        ],
    )?;
    put(
        "double-quoted-scalar",
        vec![
            inc("quoted-scalar-whitespaces")?,
            rule(r##"\\[0abt\tn\nvfre "\\N_LP]"##, t("String"), None)?,
            rule(
                r"\\(?:x[0-9A-Fa-f]{2}|u[0-9A-Fa-f]{4}|U[0-9A-Fa-f]{8})",
                t("String.Escape"),
                None,
            )?,
            rule(r#"[^\s"\\]+"#, t("String"), None)?,
            rule(r#"""#, t("String"), Some(s("#pop")))?,
        ],
    )?;
    put(
        "plain-scalar-in-block-context-new-line",
        vec![
            rule(r"^[ ]+$", t("Whitespace"), None)?,
            rule(r"\n+", t("Whitespace"), None)?,
            rule(
                r"^(?=---|\.\.\.)",
                something("Name.Namespace")?,
                Some(s("#pop:3")),
            )?,
            rule(
                r"^[ ]*",
                call(&funcs.parse_plain_scalar_indent, vec![t("Whitespace")])?,
                Some(s("#pop")),
            )?,
        ],
    )?;
    put(
        "plain-scalar-in-block-context",
        vec![
            rule(
                r"[ ]*(?=:[ ]|:$)",
                something("Whitespace")?,
                Some(s("#pop")),
            )?,
            rule(r"[ ]+(?=#)", t("Whitespace"), Some(s("#pop")))?,
            rule(r"[ ]+$", t("Whitespace"), None)?,
            rule(
                r"\n+",
                t("Whitespace"),
                Some(s("plain-scalar-in-block-context-new-line")),
            )?,
            rule(r"[ \xa0]+", t("Literal.Scalar.Plain"), None)?,
            rule(r"(?::(?!\s)|[^\s:])+", t("Literal.Scalar.Plain"), None)?,
        ],
    )?;
    put(
        "plain-scalar-in-flow-context",
        vec![
            rule(
                r"[ ]*(?=[,:?\[\]{}])",
                something("Whitespace")?,
                Some(s("#pop")),
            )?,
            rule(r"[ ]+(?=#)", t("Whitespace"), Some(s("#pop")))?,
            rule(r"^[ ]+", t("Whitespace"), None)?,
            rule(r"[ ]+$", t("Whitespace"), None)?,
            rule(r"\n+", t("Whitespace"), None)?,
            rule(r"[ \xa0]+", t("Name.Variable"), None)?,
            rule(r"[^\s,:?\[\]{}]+", t("Name.Variable"), None)?,
        ],
    )?;
    Ok(d)
}

struct Funcs {
    something: Py<PyFunc>,
    reset_indent: Py<PyFunc>,
    save_indent: Py<PyFunc>,
    set_indent: Py<PyFunc>,
    set_block_scalar_indent: Py<PyFunc>,
    parse_block_scalar_empty_line: Py<PyFunc>,
    parse_block_scalar_indent: Py<PyFunc>,
    parse_plain_scalar_indent: Py<PyFunc>,
}

fn make_funcs(py: Python<'_>) -> PyResult<Funcs> {
    Ok(Funcs {
        something: factory(
            py,
            "YamlLexer.something",
            "Do not produce empty tokens.",
            &["token_class"],
            1,
            |py, s| cb_something(py, tc_arg(s, 0)?),
        )?,
        reset_indent: factory(
            py,
            "YamlLexer.reset_indent",
            "Reset the indentation levels.",
            &["token_class"],
            1,
            |py, s| cb_reset_indent(py, tc_arg(s, 0)?),
        )?,
        save_indent: factory(
            py,
            "YamlLexer.save_indent",
            "Save a possible indentation level.",
            &["token_class", "start"],
            1,
            |py, s| cb_save_indent(py, tc_arg(s, 0)?, flag(s, 1)?),
        )?,
        set_indent: factory(
            py,
            "YamlLexer.set_indent",
            "Set the previously saved indentation level.",
            &["token_class", "implicit"],
            1,
            |py, s| cb_set_indent(py, tc_arg(s, 0)?, flag(s, 1)?),
        )?,
        set_block_scalar_indent: factory(
            py,
            "YamlLexer.set_block_scalar_indent",
            "Set an explicit indentation level for a block scalar.",
            &["token_class"],
            1,
            |py, s| cb_set_block_scalar_indent(py, tc_arg(s, 0)?),
        )?,
        parse_block_scalar_empty_line: factory(
            py,
            "YamlLexer.parse_block_scalar_empty_line",
            "Process an empty line in a block scalar.",
            &["indent_token_class", "content_token_class"],
            2,
            |py, s| cb_empty_line(py, tc_arg(s, 0)?, tc_arg(s, 1)?),
        )?,
        parse_block_scalar_indent: factory(
            py,
            "YamlLexer.parse_block_scalar_indent",
            "Process indentation spaces in a block scalar.",
            &["token_class"],
            1,
            |py, s| cb_block_scalar_indent(py, tc_arg(s, 0)?),
        )?,
        parse_plain_scalar_indent: factory(
            py,
            "YamlLexer.parse_plain_scalar_indent",
            "Process indentation spaces in a plain scalar.",
            &["token_class"],
            1,
            |py, s| cb_plain_scalar_indent(py, tc_arg(s, 0)?),
        )?,
    })
}

fn strlist<'py>(py: Python<'py>, v: &[&str]) -> PyResult<Bound<'py, PyList>> {
    PyList::new(py, v)
}

/// Adds this task's classes, functions and constants to their modules.
#[allow(clippy::too_many_lines, reason = "class tables")]
pub fn register(mods: &Mods<'_>) -> PyResult<()> {
    let m = mods.get("lexers.data");
    let py = m.py();
    let lexer_mod = mods.get("lexer");
    let lexer_cls = lexer_mod.getattr("Lexer")?;
    let ext_cls = lexer_mod.getattr("ExtendedRegexLexer")?;
    let ctx_base = lexer_mod.getattr("LexerContext")?;
    let meta = lexer_cls.get_type();
    let ext_meta = ext_cls.get_type();
    let type_ = builtin(py, "type")?;

    for n in ["Lexer", "ExtendedRegexLexer", "LexerContext"] {
        m.add(n, lexer_mod.getattr(n)?)?;
    }
    for n in ["include", "bygroups"] {
        m.add(n, lexer_mod.getattr(n)?)?;
    }
    let tokmod = mods.get("token");
    for n in [
        "Comment",
        "Error",
        "Keyword",
        "Literal",
        "Name",
        "Number",
        "Punctuation",
        "String",
        "Whitespace",
    ] {
        m.add(n, tokmod.getattr(n)?)?;
    }

    // YamlLexerContext
    let d = class_dict(py, MODULE, "YamlLexerContext", YAML_CTX_DOC)?;
    let base_init = ctx_base.getattr("__init__")?.unbind();
    let init = pyfn(py, "YamlLexerContext.__init__", move |a, k| {
        let py = a.py();
        let this = a.get_item(0).map_err(|_| {
            PyTypeError::new_err(
                "YamlLexerContext.__init__() missing 1 required positional argument: 'self'",
            )
        })?;
        let rest = a.get_slice(1, a.len());
        let mut v: Vec<Bound<'_, PyAny>> = vec![this.clone()];
        v.extend(rest.iter());
        base_init.bind(py).call(PyTuple::new(py, v)?, k)?;
        this.setattr("indent_stack", PyList::empty(py))?;
        this.setattr("indent", -1)?;
        this.setattr("next_indent", 0)?;
        this.setattr("block_scalar_indent", py.None())?;
        Ok(py.None())
    })?;
    init.bind(py).setattr("__module__", MODULE)?;
    d.set_item("__init__", init)?;
    let ctx_cls = type_.call1(("YamlLexerContext", (&ctx_base,), d))?;
    m.add("YamlLexerContext", &ctx_cls)?;
    let _ = YAML_CTX_CLS.set(ctx_cls.clone().unbind());

    // YamlLexer
    let d = class_dict(py, MODULE, "YamlLexer", YAML_DOC)?;
    d.set_item("name", "YAML")?;
    d.set_item("url", "http://yaml.org/")?;
    d.set_item("aliases", strlist(py, &["yaml", "yml"])?)?;
    d.set_item("filenames", strlist(py, &["*.yaml", "*.yml"])?)?;
    d.set_item("mimetypes", strlist(py, &["text/x-yaml"])?)?;
    d.set_item("version_added", "0.11")?;
    let funcs = make_funcs(py)?;
    d.set_item("something", &funcs.something)?;
    d.set_item("reset_indent", &funcs.reset_indent)?;
    d.set_item("save_indent", &funcs.save_indent)?;
    d.set_item("set_indent", &funcs.set_indent)?;
    d.set_item("set_block_scalar_indent", &funcs.set_block_scalar_indent)?;
    d.set_item(
        "parse_block_scalar_empty_line",
        &funcs.parse_block_scalar_empty_line,
    )?;
    d.set_item(
        "parse_block_scalar_indent",
        &funcs.parse_block_scalar_indent,
    )?;
    d.set_item(
        "parse_plain_scalar_indent",
        &funcs.parse_plain_scalar_indent,
    )?;
    d.set_item("tokens", yaml_tokens(py, &funcs, lexer_mod)?)?;
    let gtu = pyfn(py, "YamlLexer.get_tokens_unprocessed", move |a, k| {
        const SIG: Sig = Sig {
            qual: "YamlLexer.get_tokens_unprocessed",
            params: &["self", "text", "context"],
            required: 1,
            var_kw: false,
        };
        let py = a.py();
        let (slots, _) = SIG.bind(a, k)?;
        let this = arg(&slots, 0)?;
        let none = py.None().into_bound(py);
        let text = slots.get(1).and_then(Option::as_ref).unwrap_or(&none);
        let mut context = slots
            .get(2)
            .and_then(Option::as_ref)
            .unwrap_or(&none)
            .clone();
        if context.is_none() {
            let cls = YAML_CTX_CLS
                .get()
                .ok_or_else(|| PyTypeError::new_err("YamlLexerContext missing"))?;
            context = cls.bind(py).call1((text, 0))?;
        }
        let cls = YAML_CLS
            .get()
            .ok_or_else(|| PyTypeError::new_err("YamlLexer missing"))?;
        let sup = builtin(py, "super")?.call1((cls.bind(py), this))?;
        Ok(sup
            .getattr("get_tokens_unprocessed")?
            .call1((text, context))?
            .unbind())
    })?;
    gtu.bind(py).setattr("__module__", MODULE)?;
    d.set_item("get_tokens_unprocessed", gtu)?;
    let yaml = ext_meta.call1(("YamlLexer", (&ext_cls,), d))?;
    m.add("YamlLexer", &yaml)?;
    let _ = YAML_CLS.set(yaml.unbind());

    // JsonLexer
    let d = class_dict(py, MODULE, "JsonLexer", JSON_DOC)?;
    d.set_item("name", "JSON")?;
    d.set_item("url", "https://www.json.org")?;
    d.set_item("aliases", strlist(py, &["json", "json-object"])?)?;
    d.set_item(
        "filenames",
        strlist(
            py,
            &[
                "*.json",
                "*.jsonl",
                "*.ndjson",
                "Pipfile.lock",
                "*.module",
                "*.xc",
            ],
        )?,
    )?;
    d.set_item(
        "mimetypes",
        strlist(
            py,
            &[
                "application/json",
                "application/json-object",
                "application/x-ndjson",
                "application/jsonl",
                "application/json-seq",
            ],
        )?,
    )?;
    d.set_item("version_added", "1.5")?;
    d.set_item("integers", char_set(py, "-0123456789")?)?;
    d.set_item("floats", char_set(py, ".eE+")?)?;
    d.set_item("constants", char_set(py, "truefalsenull")?)?;
    d.set_item("hexadecimals", char_set(py, "0123456789abcdefABCDEF")?)?;
    d.set_item("punctuations", char_set(py, "{}[],")?)?;
    d.set_item("whitespaces", PySet::new(py, [" ", "\n", "\r", "\t"])?)?;
    let f = pyfn(
        py,
        "JsonLexer.get_tokens_unprocessed",
        json_gen("JsonLexer.get_tokens_unprocessed", json_tokens),
    )?;
    f.bind(py).setattr("__module__", MODULE)?;
    f.bind(py).setattr("__doc__", "Parse JSON data.")?;
    d.set_item("get_tokens_unprocessed", f)?;
    let json = meta.call1(("JsonLexer", (&lexer_cls,), d))?;
    m.add("JsonLexer", &json)?;
    let _ = JSON_CLS.set(json.clone().unbind());

    // JsonBareObjectLexer
    let d = class_dict(py, MODULE, "JsonBareObjectLexer", JSON_BARE_DOC)?;
    d.set_item("name", "JSONBareObject")?;
    d.set_item("aliases", PyList::empty(py))?;
    d.set_item("filenames", PyList::empty(py))?;
    d.set_item("mimetypes", PyList::empty(py))?;
    d.set_item("version_added", "2.2")?;
    m.add(
        "JsonBareObjectLexer",
        meta.call1(("JsonBareObjectLexer", (&json,), d))?,
    )?;

    // JsonLdLexer
    let d = class_dict(py, MODULE, "JsonLdLexer", JSON_LD_DOC)?;
    d.set_item("name", "JSON-LD")?;
    d.set_item("url", "https://json-ld.org/")?;
    d.set_item("aliases", strlist(py, &["jsonld", "json-ld"])?)?;
    d.set_item("filenames", strlist(py, &["*.jsonld"])?)?;
    d.set_item("mimetypes", strlist(py, &["application/ld+json"])?)?;
    d.set_item("version_added", "2.0")?;
    let kws = [
        "base",
        "container",
        "context",
        "direction",
        "graph",
        "id",
        "import",
        "included",
        "index",
        "json",
        "language",
        "list",
        "nest",
        "none",
        "prefix",
        "propagate",
        "protected",
        "reverse",
        "set",
        "type",
        "value",
        "version",
        "vocab",
    ];
    d.set_item(
        "json_ld_keywords",
        PySet::new(py, kws.iter().map(|k| format!("\"@{k}\"")))?,
    )?;
    let f = pyfn(
        py,
        "JsonLdLexer.get_tokens_unprocessed",
        json_gen("JsonLdLexer.get_tokens_unprocessed", json_ld_tokens),
    )?;
    f.bind(py).setattr("__module__", MODULE)?;
    d.set_item("get_tokens_unprocessed", f)?;
    let ld = meta.call1(("JsonLdLexer", (&json,), d))?;
    m.add("JsonLdLexer", &ld)?;
    let _ = JSON_LD_CLS.set(ld.unbind());

    m.add(
        "__all__",
        strlist(
            py,
            &[
                "YamlLexer",
                "JsonLexer",
                "JsonBareObjectLexer",
                "JsonLdLexer",
            ],
        )?,
    )?;
    Ok(())
}
