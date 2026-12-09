"""Creates the empty Rust workspace agents start from: a core crate and a PyO3 crate."""

from __future__ import annotations

import subprocess
from pathlib import Path

from portwright.gates.license import write_attribution


# Written into every port's bindings crate. Python finds `pkg.sub` through
# sys.modules, so `import isodate.duration` and pickling a class whose module is
# "isodate.duration" need this. Reaching `sys` would let bindings load the original
# library, so the integrity gate accepts this one use only while the file is
# exactly this text (#64).
SUBMODULES_FILE = "portwright_submodules.rs"
SUBMODULES_RS = """//! Written by Portwright. Don't edit: the integrity gate accepts this file only unchanged.
//! Registers the module's submodules in `sys.modules`, so `import pkg.sub` and
//! `from pkg.sub import name` work as they do for the original, and so does pickling
//! a class whose module is `pkg.sub`. Call it at the end of the `#[pymodule]` function.

use pyo3::prelude::*;
use pyo3::types::PyModule;

/// Add each submodule attribute of `root` to `sys.modules` as `<package>.<attribute>`.
/// maturin loads the extension as `<package>.<package>`, so the package is the first
/// part of the name, and every entry stays inside the port's own package.
pub fn register_submodules(root: &Bound<'_, PyModule>) -> PyResult<()> {
    let modules = root.py().import("sys")?.getattr("modules")?;
    let name = root.name()?.to_cow()?.into_owned();
    let package = name.split('.').next().unwrap_or(&name);
    for (key, value) in root.dict().iter() {
        if value.is_instance_of::<PyModule>() {
            let key: String = key.extract()?;
            modules.set_item(format!("{package}.{key}"), value)?;
        }
    }
    Ok(())
}
"""


# The package root a port ships (open item AD, #120). maturin's own __init__.py re-exports
# only the compiled module's __all__, so a port could never give its package a __version__,
# an importable submodule kept out of __all__, or a module __getattr__, as dateutil's root
# has. This one also copies the names the compiled module lists in __wrapper_names__, and
# does nothing else. The integrity gate accepts it only as written, and maturin packs it
# through python-source.
PACKAGE_ROOT_DIR = "python"


def package_root(module: str) -> str:
    """The text of a port's ``<module>/__init__.py``."""
    return f'''"""Written by Portwright. The integrity gate accepts this file only unchanged.

The package root of a Rust port: it copies names from the compiled module and runs nothing
else of its own. The port decides what the package shows: its __all__, as maturin's own root
does, the names in __wrapper_names__ (such as __version__ or a module __getattr__), and the
submodules in __wrapper_lazy__, which its __wrapper_load__(name, stacklevel) builds when they
are first imported, with the stacklevel of the code that imported them, for its warnings.
`python -m <package>.<sub>` runs the callable __wrapper_main__[sub], if there is one, and
`python -m <package>` runs __wrapper_main__["__main__"].
"""
from . import {module} as _portwright_native
from .{module} import *

__doc__ = _portwright_native.__doc__
if hasattr(_portwright_native, "__all__"):
    __all__ = _portwright_native.__all__
# Never the import machinery's own names: a __path__ from elsewhere would load another
# package's Python as this package's submodules.
globals().update({{_name: getattr(_portwright_native, _name)
                  for _name in getattr(_portwright_native, "__wrapper_names__", ())
                  if _name not in ("__path__", "__spec__", "__loader__", "__name__", "__package__",
                                   "__file__", "__cached__", "__builtins__")}})


def _portwright_install(scope, native, run_main):
    import importlib
    import importlib.machinery
    import sys
    import types

    package = scope["__name__"]
    lazy = tuple(str(name) for name in getattr(native, "__wrapper_lazy__", ()))
    mains = getattr(native, "__wrapper_main__", None) or {{}}
    load = getattr(native, "__wrapper_load__", None)
    here = scope["__file__"]

    def stacklevel():
        # How far up the code that asked for the import is, counted as the warnings
        # machinery counts from the loader: importlib's _bootstrap frames don't count,
        # and this file and importlib.import_module are plumbing, not the importer.
        level, frame = 1, sys._getframe(2)
        while frame is not None:
            filename = frame.f_code.co_filename
            if "importlib" in filename and "_bootstrap" in filename:
                frame = frame.f_back
                continue
            level += 1
            if filename != here and filename != importlib.__file__:
                return level
            frame = frame.f_back
        return level

    class Loader:
        # runpy needs a spec and get_code() to run a module as `python -m` (#138). The code
        # is run_main's, which calls the port's __wrapper_main__ entry for that module.
        def create_module(self, spec):
            name = spec.name.rpartition(".")[2]
            if name in lazy:
                return load(name, stacklevel())
            return None

        def exec_module(self, module):
            pass

        def is_package(self, fullname):
            return False

        def get_code(self, fullname):
            return run_main.__code__

        def get_source(self, fullname):
            return None

    # The compiled module registers its submodules once, when it is first loaded. A package
    # imported again after its modules were dropped from sys.modules gets them back here.
    for name, value in vars(native).items():
        if isinstance(value, types.ModuleType) and name not in lazy:
            sys.modules.setdefault(package + "." + name, value)
            if getattr(value, "__spec__", None) is None:
                value.__spec__ = importlib.machinery.ModuleSpec(package + "." + name, Loader())
    # The bindings may not import sys, which reaches every loaded module, the original's
    # too. A port whose original reads the standard streams or argv when it is called,
    # as a CLI does under a test's capsys or monkeypatch, gets them from this function
    # instead (#129). It holds no reference to sys: no closure, no default, and sys isn't
    # in its globals; it imports sys afresh each call and returns only these four.
    use_streams = getattr(native, "__wrapper_use_streams__", None)
    if use_streams is not None:
        use_streams(_portwright_streams)
    if not lazy and "__main__" not in mains:
        return

    class Finder:
        portwright_package = package

        def find_spec(self, fullname, path=None, target=None):
            parent, _, name = fullname.rpartition(".")
            if parent == package and (name in lazy or (name == "__main__" and name in mains)):
                return importlib.machinery.ModuleSpec(fullname, Loader())
            return None

    sys.meta_path[:] = [finder for finder in sys.meta_path if getattr(finder, "portwright_package", None) != package]
    sys.meta_path.insert(0, Finder())
    fallback = scope.get("__getattr__")

    def __getattr__(name):
        if name in lazy:
            return importlib.import_module("." + name, package)
        if fallback is not None:
            return fallback(name)
        raise AttributeError(f"module {{package!r}} has no attribute {{name!r}}")

    scope["__getattr__"] = __getattr__


def _portwright_run_main():
    # Run by runpy in the namespace of the module `python -m` names: it runs the port's
    # entry for that module, as the original's `if __name__ == "__main__":` block does.
    import importlib
    native = importlib.import_module("{module}.{module}")
    main = (getattr(native, "__wrapper_main__", None) or {{}}).get(__spec__.name.rpartition(".")[2])
    if __name__ == "__main__" and main is not None:
        main()


def _portwright_streams():
    """(sys.stdin, sys.stdout, sys.stderr, sys.argv), as they are now."""
    import sys
    return sys.stdin, sys.stdout, sys.stderr, sys.argv


_portwright_install(globals(), _portwright_native, _portwright_run_main)
del _portwright_install, _portwright_streams, _portwright_run_main, _portwright_native
'''


def package_root_path(py_crate: str, module: str) -> str:
    return f"crates/{py_crate}/{PACKAGE_ROOT_DIR}/{module}/__init__.py"


def crate_names(lib: str) -> tuple[str, str]:
    """Port crates use their own names, so they can't be mistaken for official ones."""
    safe = lib.replace("_", "-")
    return f"{safe}-port-core", f"{safe}-port-py"


# Strict bindings build against a PyO3 whose Display and Debug of Python objects only
# name the type, so a port can't reach CPython's str() or repr() through them (open
# item AB). The toolchain image holds it; its version must match Cargo.lock.
STRICT_PYO3_PATH = "/opt/pyo3-strict"
STRICT_PYO3_VERSION = "0.29.3"
STRICT_PATCH = f"""
[patch.crates-io]
# Strict bindings: formatting a Python object never runs CPython's str() or repr().
pyo3 = {{ path = "{STRICT_PYO3_PATH}" }}
"""


def write_scaffold(port: str | Path, lib: str, module: str, license_text: str, url: str, commit: str, *, description: str = "",
                   strict: bool = False) -> None:
    port = Path(port)
    core, py = crate_names(lib)
    core_lib = core.replace("-", "_")
    files = {
        ".gitignore": "target/\n__pycache__/\n*.so\n",
        "Cargo.toml": f"""[workspace]
resolver = "2"
members = ["crates/{core}", "crates/{py}"]

[workspace.package]
version = "0.1.0"
edition = "2021"
license = "MIT"
publish = false

[profile.release]
# Python integers never overflow, so an unexpected overflow must never wrap silently.
overflow-checks = true
""" + (STRICT_PATCH if strict else ""),
        f"crates/{core}/Cargo.toml": f"""[package]
name = "{core}"
version.workspace = true
edition.workspace = true
license.workspace = true
publish.workspace = true
description = "Experimental, unofficial Rust port of {lib}."

[dependencies]
""",
        f"crates/{core}/src/lib.rs": f"//! Experimental, unofficial Rust port of {lib}. Contains no Python.\n#![forbid(unsafe_code)]\n",
        f"crates/{py}/Cargo.toml": f"""[package]
name = "{py}"
version.workspace = true
edition.workspace = true
license.workspace = true
publish.workspace = true
description = "Python bindings for the experimental, unofficial Rust port of {lib}."

[lib]
name = "{module}"
crate-type = ["cdylib"]

[dependencies]
{core} = {{ path = "../{core}" }}
pyo3 = {{ version = "{'=' + STRICT_PYO3_VERSION if strict else '0.29'}", features = ["extension-module"] }}
""",
        f"crates/{py}/pyproject.toml": f"""[build-system]
requires = ["maturin>=1.7,<2"]
build-backend = "maturin"

[project]
name = "{lib.replace('_', '-')}-rust-port"
version = "0.1.0"
requires-python = ">=3.12"
description = "Experimental, unofficial Rust port of {lib}."

[tool.maturin]
module-name = "{module}"
python-source = "{PACKAGE_ROOT_DIR}"
""",
        f"crates/{py}/src/lib.rs": f"""//! Thin Python layer over {core}. Python-specific behavior belongs here.
#![forbid(unsafe_code)]

use pyo3::prelude::*;

#[pymodule(name = "{module}")]
fn module_init(_module: &Bound<'_, PyModule>) -> PyResult<()> {{
    let _ = std::any::type_name::<{core_lib}::Placeholder>();
    Ok(())
}}
""",
    }
    files[f"crates/{core}/src/lib.rs"] += "\n/// Replaced when the port begins.\npub struct Placeholder;\n"
    files[f"crates/{py}/src/{SUBMODULES_FILE}"] = SUBMODULES_RS
    files[package_root_path(py, module)] = package_root(module)
    for relative, content in files.items():
        path = port / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(content, encoding="utf-8")
    write_attribution(port, license_text, lib, url, commit)


def init_repo(port: str | Path) -> None:
    port = Path(port)
    identity = ["-c", "user.name=portwright", "-c", "user.email=portwright@users.noreply.github.com", "-c", "commit.gpgsign=false"]
    subprocess.run(["git", "init", "-q", "-b", "main", str(port)], check=True, capture_output=True)
    subprocess.run(["git", *identity, "add", "-A"], cwd=port, check=True, capture_output=True)
    subprocess.run(["git", *identity, "commit", "-qm", "Start port from scaffold"], cwd=port, check=True, capture_output=True)
