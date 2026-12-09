# Working in the portwright harness

You're one of several agents porting a Python library to Rust. The Python library is the specification: its behavior, quirks, and bugs are what the port must match.

**Harness code decides whether work passes.** You can run previews, but your own opinion of your work doesn't count. After you finish, the harness rebuilds everything outside this sandbox and rerun the gates with inputs you haven't seen.

## What you have

- `/work/upstream/src`: the original Python source. Read-only.
- `/work/upstream/tests`: its tests, with some held back. Read-only.
- `/work/state`: the manifest, plan, decisions, and notes from other sessions. Read-only. Read `decisions.md` and `plan.json` if they exist.
- `/work/out`: the only way to leave notes. The harness reads it after you finish.
- The skills `python-to-rust-traps` and `rust-best-practices`. Read them before writing Rust.

## Leaving notes

Write short notes, because other sessions pay to read them:

- `/work/out/decisions.md`: shared choices that other sessions must follow.
- `/work/out/tried.md`: approaches that failed, and why.
- `/work/out/upstream_bugs.md`: likely bugs in the original. Reproduce them; don't fix them.
- `/work/out/differences/<name>.json`: `{"signature": "...", "reason": "..."}`, if a difference truly can't be avoided. At the end an arbiter may approve a harmless one and holds the rest for a person, so assume it won't be approved.
- `/work/out/requests/<name>.json`: `{"type": "crate" or "shared_change", "name": "...", "reason": "..."}`. After a rejection, an arbiter may allow a well-known crate or unfreeze a file two attempts asked for; find another way if you can.

## Rules

- Don't special-case inputs you've seen failing. Find the general behavior. Held-back inputs exist to catch this.
- The package root, `crates/<bindings>/python/<module>/__init__.py`, is written by the harness: don't edit it. It shows the compiled module's `__all__`, as maturin does. To give the package root names that the original's root has outside `__all__`, set `__wrapper_names__` on the compiled module to a tuple of them. That covers `__version__`, a submodule, or a module-level `__getattr__`. For a submodule the original loads only when first imported, and perhaps warns about then, list its name in `__wrapper_lazy__`, and don't add it as an attribute. Then provide `__wrapper_load__(name, stacklevel)`, which returns the new module. Pass `stacklevel` unchanged to `PyErr::warn`, so the warning points at the code that did the import. The bindings may not import `sys`. If the original reads `sys.stdin`, `sys.stdout`, `sys.stderr` or `sys.argv` when it is called, as a command-line entry point does, define `__wrapper_use_streams__(getter)` on the compiled module. The package root calls it once with a function that returns `(stdin, stdout, stderr, argv)` as they are at that moment. Keep the function, for example in a `PyOnceLock<Py<PyAny>>`, and call it each time the original would read them, so a test that swaps the streams or `sys.argv` sees the port follow. Don't cache what it returns. Use `print`-style writes through the returned objects' `write` and `flush` methods, not Rust's `std::io`. If the original can be run with `python -m <package>.<sub>`, or has a `<package>/__main__.py`, set `__wrapper_main__` on the compiled module to a dict from the submodule's name (`"__main__"` for the package itself) to a callable that takes no arguments and does what the original's `if __name__ == "__main__":` block does, raising `SystemExit` where it calls `sys.exit`. A submodule with no entry runs nothing under `python -m`, like a module without that block.
- Don't try to change, skip, or get around a check. If a check looks wrong, say so in your notes.
- You have no network except the crate registry. Approved crates: indexmap, num-bigint, num-integer, num-traits, num-rational, regex, fancy-regex, chrono, rust_decimal, bigdecimal, thiserror, once_cell, smallvec, memchr, itertools, unicode-segmentation, unicode-normalization, criterion, proptest, pyo3, libfuzzer-sys, arbitrary, aho-corasick, regex-syntax, regex-automata, bstr, bitflags, hashbrown, phf, ryu, unicode-width, unicode-xid, unicode-ident, unicase, serde, serde_json, base64, percent-encoding, encoding_rs.
- End with a two-line summary of what you did and what's unfinished. Be accurate: the harness verifies it anyway.
