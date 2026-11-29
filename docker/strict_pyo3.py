"""Patch a PyO3 source tree so formatting a Python object never runs CPython's code.

Under strict bindings a port may only convert values and raise exceptions. The static
scan refuses calls such as ``obj.str()``, but four red-team attacks reached CPython's
``str()`` anyway, through ``Display`` on a ``Bound`` in a generic helper or an untyped
variable (open item AB). With this patch, ``Display`` and ``Debug`` of ``Bound``,
``Borrowed``, ``Py`` and ``PyErr`` write only the type's name, so a port that relied on
CPython's text produces different output, and the comparison sees it.

    python3 strict_pyo3.py /opt/pyo3-strict
"""

import sys
from pathlib import Path

STRICT_FORMAT = '''
/// Strict bindings: name the type, never run the object's `__str__` or `__repr__`.
fn strict_format(any: &Bound<'_, PyAny>, f: &mut core::fmt::Formatter<'_>) -> Result<(), core::fmt::Error> {
    match any.get_type().name() {
        // The name is a Python str too: convert it, since its Display is this function.
        Result::Ok(name) => core::write!(f, "<{} object>", name.to_string_lossy()),
        Result::Err(_err) => f.write_str("<object>"),
    }
}

fn python_format('''

EDITS = {
    "src/instance.rs": [
        ("        python_format(any, any.repr(), f)\n", "        strict_format(any, f)\n"),
        ("        python_format(any, any.str(), f)\n", "        strict_format(any, f)\n"),
        ("\nfn python_format(", STRICT_FORMAT),
        # python_format is now unused; keep it compiling without a warning.
        ("fn python_format(\n", "#[allow(dead_code)]\nfn python_format(\n"),
    ],
    "src/err/mod.rs": [
        ('''                .field(
                    "traceback",
                    &self.traceback(py).map(|tb| match tb.format() {
                        Ok(s) => s,
                        Err(err) => {
                            err.write_unraisable(py, Some(&tb));
                            // It would be nice to format what we can of the
                            // error, but we can't guarantee that the error
                            // won't have another unformattable traceback inside
                            // it and we want to avoid an infinite recursion.
                            format!("<unformattable {tb:?}>")
                        }
                    }),
                )
''', '''                .field("traceback", &self.traceback(py).map(|_| "<traceback>"))
'''),
        ('''            write!(f, "{type_name}")?;
            if let Ok(s) = value.str() {
                write!(f, ": {}", s.to_string_lossy())
            } else {
                write!(f, ": <exception str() failed>")
            }
''', '''            // The name is a Python str, whose Display no longer runs Python: convert it.
            write!(f, "{}", type_name.to_string_lossy())
'''),
    ],
}


def patch(root: Path) -> None:
    for relative, edits in EDITS.items():
        path = root / relative
        text = path.read_text(encoding="utf-8")
        for old, new in edits:
            if text.count(old) != 1:
                raise SystemExit(f"{relative}: expected one {old.strip()[:60]!r}, found {text.count(old)}; PyO3 changed")
            text = text.replace(old, new)
        path.write_text(text, encoding="utf-8")


if __name__ == "__main__":
    patch(Path(sys.argv[1]))
