"""Catches ways a port could pass without being a real port."""

from __future__ import annotations

import hashlib
import stat
import os
import re
import tomllib
from pathlib import Path

from portwright.gates import GateResult
from portwright.gates.rust_source import RustFile, call_args, literal, read_rust
from portwright.gates.strict_bindings import bindings_problems, feature_problems, macro_problems
from portwright.scaffold import PACKAGE_ROOT_DIR, SUBMODULES_FILE, SUBMODULES_RS, package_root

# Common building blocks: maintained, widely used, permissively licensed, and none of
# them a Rust version of a library we port. Anything else needs an approved request,
# which the arbiter may give (#102) but never for a crate named after the library being
# ported. prompts/_shared.md lists the same set; a test keeps them in step.
APPROVED_CRATES = {
    "indexmap", "num-bigint", "num-integer", "num-traits", "num-rational", "regex", "fancy-regex",
    "chrono", "rust_decimal", "bigdecimal", "thiserror", "once_cell", "smallvec", "memchr", "itertools",
    "unicode-segmentation", "unicode-normalization", "criterion", "proptest", "pyo3", "libfuzzer-sys",
    "arbitrary",
    # Added 2026-11-29 for the text-heavy ports (sqlparse, Markdown, Pygments) and dateutil.
    "aho-corasick", "regex-syntax", "regex-automata", "bstr", "bitflags", "hashbrown", "phf", "ryu",
    "unicode-width", "unicode-xid", "unicode-ident", "unicase", "serde", "serde_json", "base64",
    "percent-encoding", "encoding_rs",
}
# Python modules the PyO3 layer may import, to build return types Python users expect.
ALLOWED_PYTHON_IMPORTS = {"datetime", "decimal", "builtins", "fractions"}

_INTERN = re.compile(r"\bintern!\s*\(\s*py\s*,\s*")
_IMPORT_CALL = re.compile(r"\bimport(?:_bound)?\s*\(")
_EXEC_PATTERNS = {
    "runs Python source": re.compile(r"\bfrom_code(?:_bound)?\b|\bpy\.(?:run|eval)(?:_bound)?\b|\bPython::(?:run|eval)\b|\bpy_run!"),
    "uses dynamic Python": re.compile(r'"(?:exec|eval|compile|__import__|importlib|runpy)"'),
    "embeds Python source": re.compile(r'include_(?:str|bytes)!\s*\(\s*"[^"]*\.py"'),
    "imports through the C API": re.compile(r"\bPyImport_\w+"),
}
# In every crate that can reach PyO3, strict or not. Each was a red-team way to run
# Python source or import a module that the narrower patterns above missed.
_PYTHON_LAYER_PATTERNS = {
    # PyO3's run and eval take the code first, as a C string; pc_re's Match::run doesn't.
    "runs Python source": re.compile(
        r"\bPython\s*>?\s*::\s*(?:run|eval)(?:_bound)?\b"
        r"|\.\s*(?:run|eval)(?:_bound)?\s*\(\s*&?\s*(?:[bc]?r?#*\"|[\w:]*\bC(?:Str|String)\b|c_str!)"),
    "runs or imports Python through a PyO3 helper": re.compile(
        r"\b(?:py_run\w*|import_exception\w*|ImportedExceptionTypeObject|PyCode|PyCodeInput)\b|\bimpl_\s*::"),
    "names an import function without calling it, so what it imports can't be checked": re.compile(
        r"(?:\.|::)\s*import(?:_bound)?\b(?!\s*(?:::\s*<[^()]*>\s*)?\()"),
    "calls a method or macro named by a macro argument, which can't be checked": re.compile(
        r"\.\s*\$\w+|\$\w+\s*!|\b(?:Py\w*|pyo3|Python|Bound|Borrowed|ffi)\s*::\s*\$\w+"),
}
# Strings that name a way to run code, compared after unescaping ("__im\x70ort__").
_DYNAMIC_NAMES = {"exec", "eval", "compile", "__import__", "importlib", "runpy", "__builtins__", "code", "marshal", "ctypes"}
_STRING = re.compile(r'(?<![\w"])(?:[bc]?r(#*)"[\s\S]*?"\1|[bc]?"(?:[^"\\]|\\[\s\S])*")')
_DEPENDENCY_SECTIONS = ("dependencies", "dev-dependencies", "build-dependencies")
# Build output, skipped only at the top of the workspace: anywhere else, a folder named
# target is the port's own code (maturin will pack one into the wheel if told to).
_TOP_LEVEL_SKIP = {"target"}
_SKIP = {".git"}
# Keys a port's pyproject.toml may set under [tool.maturin]. Others, such as
# python-source, include or data, would pack Python into the wheel.
_MATURIN_KEYS = {"module-name", "python-source"}
# Lines in the __init__.py maturin generates for a crate with no Python source.
_MATURIN_INIT = 'from .{0} import *\n\n__doc__ = {0}.__doc__\nif hasattr({0}, "__all__"):\n    __all__ = {0}.__all__'


def hash_tree(path: str | Path) -> dict[str, str]:
    """Return a hash for every file under ``path``, ignoring caches."""
    path = Path(path)
    hashes = {}
    for item in sorted(path.rglob("*")):
        if {"__pycache__", ".hypothesis", ".pytest_cache"} & set(item.parts):
            continue
        # Never follow a link or read a pipe or device: a FIFO named like a source file
        # hung the gate, and a link pointed it at files outside the port (red-team).
        mode = item.lstat().st_mode
        if stat.S_ISLNK(mode):
            hashes[str(item.relative_to(path))] = "link:" + os.readlink(item)
        elif stat.S_ISREG(mode):
            hashes[str(item.relative_to(path))] = hashlib.sha256(item.read_bytes()).hexdigest()
        elif not stat.S_ISDIR(mode):
            hashes[str(item.relative_to(path))] = "special"
    return hashes


def changed_files(expected: dict[str, str], current: dict[str, str]) -> list[str]:
    return sorted(
        name for name in set(expected) | set(current) if expected.get(name) != current.get(name)
    )


def _walk(workspace: Path):
    """Every regular file the port owns: all of the workspace but .git and the top-level
    target/. Links and special files are never read (see ``_unreadable``)."""
    for root, folders, files in os.walk(workspace):
        here = Path(root)
        folders[:] = [
            name for name in folders
            if name not in _SKIP and not (here == workspace and name in _TOP_LEVEL_SKIP)
        ]
        for name in files:
            if stat.S_ISREG((here / name).lstat().st_mode):
                yield here / name


def _unreadable(workspace: Path) -> list[str]:
    """Links and pipes, sockets or devices in the port. A FIFO named ``pipe.rs`` hung
    the host-side gate forever, and a link to a file outside the port crashed it."""
    found = []
    for root, folders, files in os.walk(workspace):
        here = Path(root)
        folders[:] = [name for name in folders if name not in _SKIP and not (here == workspace and name in _TOP_LEVEL_SKIP)]
        for name in [*files, *folders]:
            mode = (here / name).lstat().st_mode
            if stat.S_ISLNK(mode) or not (stat.S_ISREG(mode) or stat.S_ISDIR(mode)):
                found.append(f"{(here / name).relative_to(workspace)}: links and special files aren't allowed in a port")
    return found


def _files(workspace: Path, suffix: str):
    for path in _walk(workspace):
        if path.name.endswith(suffix):
            yield path


def _is_fuzz(relative: Path) -> bool:
    """The harness-written fuzz workspace at the top of the port, which is frozen."""
    return bool(relative.parts) and relative.parts[0] == "fuzz"


def _within(path: Path, folder: Path) -> bool:
    return path == folder or folder in path.parents


def _dependency_entries(manifest: dict):
    """(name, spec) for every dependency table, including target-specific ones."""
    tables = [manifest.get(section, {}) for section in _DEPENDENCY_SECTIONS]
    for target in manifest.get("target", {}).values():
        if isinstance(target, dict):
            tables += [target.get(section, {}) for section in _DEPENDENCY_SECTIONS]
    for table in tables:
        if isinstance(table, dict):
            yield from table.items()


def _package(name: str, spec, workspace_deps: dict) -> str:
    if isinstance(spec, dict) and spec.get("workspace"):
        spec = workspace_deps.get(name, spec)
    return spec.get("package", name) if isinstance(spec, dict) else name


def _dependencies(manifest: dict) -> set[str]:
    found = set()
    for name, value in _dependency_entries(manifest):
        package = value.get("package", name) if isinstance(value, dict) else name
        if isinstance(value, dict) and ("path" in value or value.get("workspace")):
            continue
        found.add(package)
    for name in manifest.get("workspace", {}).get("dependencies", {}):
        found.add(name)
    return found


class _Crate:
    """A manifest, the PyO3 dependency specs it has, and the crates it depends on by path."""

    def __init__(self, path: Path, relative: Path, manifest: dict, root: Path, workspace_deps: dict):
        self.directory = path.parent.resolve()
        self.relative = relative
        self.manifest = manifest
        self.name = manifest.get("package", {}).get("name")
        self.pyo3_specs = []
        self.path_deps: set[Path] = set()
        self.pyo3_names: set[str] = set()
        for name, spec in _dependency_entries(manifest):
            inherited = isinstance(spec, dict) and spec.get("workspace")
            resolved = workspace_deps.get(name, spec) if inherited else spec
            if inherited and isinstance(resolved, dict):
                # A crate adds features to what it inherits; dropping them hid rust_decimal.
                resolved = {**resolved, "features": [*resolved.get("features", []), *spec.get("features", [])]}
            if _package(name, spec, workspace_deps) in ("pyo3", "pyo3-ffi"):
                self.pyo3_specs.append(resolved)
                self.pyo3_names.add(name)
            if isinstance(resolved, dict) and "path" in resolved:
                self.path_deps.add(((root if inherited else path.parent) / resolved["path"]).resolve())
        # Source folders: the crate's own, and any a [lib] or [[bin]] path points elsewhere.
        self.source_dirs = {self.directory}
        targets = [manifest.get("lib", {})]
        for kind in ("bin", "test", "bench", "example"):
            targets += manifest.get(kind, []) if isinstance(manifest.get(kind), list) else []
        for target in targets:
            if isinstance(target, dict) and isinstance(target.get("path"), str):
                self.source_dirs.add((path.parent / target["path"]).resolve().parent)
        build = manifest.get("package", {}).get("build")
        self.build_script = isinstance(build, str) or (build is not False and (path.parent / "build.rs").is_file())


def _is_strict_patch(relative: Path, manifest: dict) -> bool:
    """The one override allowed: the root manifest pointing PyO3 at the strict build."""
    from portwright.scaffold import STRICT_PYO3_PATH

    return relative == Path("Cargo.toml") and manifest.get("patch") == {"crates-io": {"pyo3": {"path": STRICT_PYO3_PATH}}}


def _strict_pyo3_problems(workspace: Path) -> list[str]:
    """Strict bindings must build against the harness's PyO3 (open item AB)."""
    from portwright.scaffold import STRICT_PYO3_PATH, STRICT_PYO3_VERSION

    try:
        manifest = tomllib.loads((workspace / "Cargo.toml").read_text(encoding="utf-8"))
    except (OSError, tomllib.TOMLDecodeError):
        manifest = {}
    if not _is_strict_patch(Path("Cargo.toml"), manifest):
        return [f"Cargo.toml: strict bindings must build against the harness's PyO3: "
                f"[patch.crates-io] pyo3 = {{ path = \"{STRICT_PYO3_PATH}\" }}"]
    lock = workspace / "Cargo.lock"
    if lock.is_file():
        text = lock.read_text(encoding="utf-8", errors="replace")
        entry = re.search(r'\[\[package\]\]\nname = "pyo3"\nversion = "([^"]+)"\n(source = )?', text)
        if entry and (entry.group(2) or entry.group(1) != STRICT_PYO3_VERSION):
            return [f"Cargo.lock: pyo3 {entry.group(1)} isn't the harness's strict PyO3 {STRICT_PYO3_VERSION}; "
                    f"keep pyo3 at ={STRICT_PYO3_VERSION}"]
    return []


def _manifest_problems(workspace: Path, relative: Path, manifest: dict, strict: bool = False) -> list[str]:
    """Dependencies that come from somewhere other than crates.io or the port itself."""
    problems = []
    for key in ("patch", "replace"):
        if key in manifest and not (key == "patch" and strict and _is_strict_patch(relative, manifest)):
            problems.append(f"{relative}: [{key}] overrides dependencies, which isn't allowed")
    if "maturin" in manifest.get("package", {}).get("metadata", {}):
        problems.append(f"{relative}: [package.metadata.maturin] changes what the wheel holds, which isn't allowed")
    specs = list(_dependency_entries(manifest)) + list(manifest.get("workspace", {}).get("dependencies", {}).items())
    for name, spec in specs:
        if not isinstance(spec, dict):
            continue
        for source in ("git", "registry", "registry-index"):
            if source in spec:
                problems.append(f"{relative}: dependency {name} comes from {source} {spec[source]!r}, not crates.io")
        if "path" in spec:
            target = (workspace / relative).parent / spec["path"]
            resolved = target.resolve()
            if not _within(resolved, workspace.resolve()):
                problems.append(f"{relative}: dependency {name} is outside the port: {spec['path']}")
            elif _within(resolved, workspace.resolve() / "target"):
                problems.append(f"{relative}: dependency {name} is in build output: {spec['path']}")
    return problems


def _pyproject_problems(workspace: Path, module: str, bindings_dir: str | None) -> list[str]:
    """maturin reads [tool.maturin], and settings such as python-source pack Python into the wheel."""
    problems = []
    # maturin reads the one beside the crate's Cargo.toml, or else the one where it runs.
    read = [workspace / "pyproject.toml"]
    if bindings_dir:
        read.append(workspace / bindings_dir / "pyproject.toml")
    for path in (read if bindings_dir else _files(workspace, "pyproject.toml")):
        if not path.is_file():
            continue
        relative = path.relative_to(workspace)
        try:
            data = tomllib.loads(path.read_text(encoding="utf-8"))
        except tomllib.TOMLDecodeError as error:
            problems.append(f"{relative}: invalid TOML: {error}")
            continue
        settings = data.get("tool", {}).get("maturin", {})
        for key in sorted(set(settings) - _MATURIN_KEYS):
            problems.append(f"{relative}: [tool.maturin] {key} isn't allowed; the wheel may only hold the compiled module")
        if "module-name" in settings and settings["module-name"] != module:
            problems.append(f"{relative}: [tool.maturin] module-name must be {module}")
        if "python-source" in settings:
            if settings["python-source"] != PACKAGE_ROOT_DIR:
                problems.append(f"{relative}: [tool.maturin] python-source must be {PACKAGE_ROOT_DIR!r}, "
                                "which holds only the harness's package root")
            else:
                problems += _package_root_problems(workspace, path.parent / PACKAGE_ROOT_DIR, module)
    if bindings_dir and (workspace / bindings_dir / "Cargo.toml").is_file() and not (workspace / bindings_dir / "pyproject.toml").is_file():
        problems.append(f"{bindings_dir}/pyproject.toml is missing; restore the scaffold's")
    return problems


def _package_root_problems(workspace: Path, folder: Path, module: str) -> list[str]:
    """maturin packs everything under python-source, so it may hold only the package root
    the harness wrote, unchanged (open item AD, #120)."""
    problems = []
    root = folder / module / "__init__.py"
    for path in sorted(folder.rglob("*")) if folder.is_dir() else ():
        if path.is_dir() or "__pycache__" in path.parts:
            continue
        if path != root:
            problems.append(f"{path.relative_to(workspace)}: {PACKAGE_ROOT_DIR}/ may only hold {module}/__init__.py, "
                            "which maturin packs into the wheel")
    if not root.is_file():
        problems.append(f"{root.relative_to(workspace)} is missing; restore the scaffold's")
    elif root.read_text(encoding="utf-8", errors="replace") != package_root(module):
        problems.append(f"{root.relative_to(workspace)}: the package root is written by Portwright; restore it unchanged")
    return problems


def _is_package_root(path: Path, workspace: Path, module: str) -> bool:
    """The harness's package root at <crate>/python/<module>/__init__.py, checked with its pyproject."""
    parts = path.relative_to(workspace).parts
    return len(parts) >= 3 and parts[-3:] == (PACKAGE_ROOT_DIR, module, "__init__.py")


def _include_targets(workspace: Path, path: Path, file: RustFile, problems: list[str]) -> list[Path]:
    """Files a #[path] attribute or include! pulls in, which may lie outside any crate."""
    relative = path.relative_to(workspace)
    found = []
    for match in re.finditer(r"#\s*\[\s*cfg_attr\s*\([^\]]*\bpath\s*=", file.code):
        problems.append(f"{relative}:{file.line(match.start())}: chooses a module's file through cfg_attr, which can't be checked: {file.snippet(match.start())}")
    for match in re.finditer(r"#\s*\[\s*path\s*=\s*|\binclude\s*!\s*\(", file.code):
        if match.group().startswith("#"):
            value_text = file.src[match.end():file.code.find("]", match.end())]
        else:
            args, _ = call_args(file.code, match.end() - 1)
            value_text = file.src[args[0][0]:args[0][1]] if len(args) == 1 else ""
        value = literal(value_text)
        line = file.line(match.start())
        if value is None:
            problems.append(f"{relative}:{line}: includes code by a computed path, which can't be checked: {file.snippet(match.start())}")
            continue
        target = (path.parent / value).resolve()
        if not _within(target, workspace):
            problems.append(f"{relative}:{line}: includes {value}, which is outside the port")
        elif _within(target, workspace / "target"):
            problems.append(f"{relative}:{line}: includes {value}, which is build output")
        elif ".git" in target.relative_to(workspace).parts or (_is_fuzz(target.relative_to(workspace)) and not _is_fuzz(relative)):
            problems.append(f"{relative}:{line}: includes {value}, from a folder the scan skips")
        elif target.is_file():
            found.append(target)
        # Inside an inline module of a non-mod.rs file, #[path] starts from a folder named after the file.
        nested = (path.parent / path.stem / value).resolve()
        if match.group().startswith("#") and nested.is_file() and _within(nested, workspace) and not _within(nested, workspace / "target"):
            found.append(nested)
    return found


def _approved_import(imported: str, approved: set[str]) -> bool:
    """Whether ``imported`` is a module a person approved for this run, or inside one."""
    return any(imported == name or imported.startswith(name + ".") for name in approved)


def _import_problems(relative: Path, file: RustFile, module: str, strict: bool,
                     approved_imports: set[str] = frozenset()) -> list[str]:
    problems = []
    for match in _IMPORT_CALL.finditer(file.code):
        if re.search(r"\bfn\s*$", file.code[:match.start()]):
            continue
        args, _ = call_args(file.code, match.end() - 1)
        if not args:
            continue
        start, end = args[0] if len(args) == 1 else args[1]
        expression = file.src[start:end].strip()
        interned = _INTERN.match(expression)
        if interned:
            expression = expression[interned.end():].rstrip(") \n")
        imported = literal(expression, file.consts)
        line = file.line(match.start())
        if strict:
            problems.append(_strict_message(relative, file, match.start(), f"imports {imported or 'a module'}"))
        if imported is None:
            problems.append(f"{relative}:{line}: imports a Python module named by an expression, which can't be checked: {file.snippet(match.start())}")
            continue
        if imported.split(".")[0] == module:
            problems.append(f"{relative}: imports the original library {imported}")
        elif imported.split(".")[0] not in ALLOWED_PYTHON_IMPORTS and not _approved_import(imported, approved_imports):
            problems.append(f"{relative}: imports Python module {imported}, which isn't allowed")
    for match in _INTERN.finditer(file.code):
        args, _ = call_args(file.code, file.code.index("(", match.start()))
        value = literal(file.src[args[1][0]:args[1][1]], file.consts) if len(args) == 2 else None
        if value is not None and value.split(".")[0] == module:
            problems.append(f"{relative}: imports the original library {value}")
    return problems


def _python_layer_problems(relative: Path, file: RustFile, dynamic_names=_DYNAMIC_NAMES) -> list[str]:
    """Red-team holes in every crate that can reach PyO3, strict bindings or not."""
    problems = []
    for label, pattern in _PYTHON_LAYER_PATTERNS.items():
        for match in pattern.finditer(file.code):
            problems.append(f"{relative}:{file.line(match.start())}: {label}: {file.snippet(match.start())}")
    for match in _STRING.finditer(file.src):
        value = literal(match.group())
        if value is not None and value.strip() in dynamic_names:
            problems.append(f"{relative}:{file.line(match.start())}: names {value.strip()!r}, a way to run Python code: {file.snippet(match.start())}")
    return problems


def _strict_message(relative: Path, file: RustFile, offset: int, reason: str) -> str:
    return (
        f"{relative}:{file.line(offset)}: the bindings may only convert values and raise exceptions; "
        f"{reason}, which calls into Python: {file.snippet(offset)}"
    )


def integrity_gate(
    workspace: str | Path,
    module: str,
    *,
    core_crate: str,
    locked: dict[str, dict[str, dict[str, str]]] | None = None,
    approved_crates: set[str] | None = None,
    approved_imports: set[str] | None = None,
    strict_bindings: bool = False,
    bindings_dir: str | None = None,
    strict_pyo3: bool = False,
) -> GateResult:
    """Fail on any sign the port depends on Python logic instead of implementing it.

    ``locked`` maps a label to ``{"path": ..., "hashes": ...}`` for files that mustn't change.
    With ``strict_bindings``, every crate that can reach PyO3 may only convert values and
    raise exceptions: no Python imports and no calls into Python objects. Ports of
    Python's built-ins need this, or the bindings could hand the work back to CPython.
    ``bindings_dir`` is the PyO3 crate maturin builds; its pyproject.toml is checked.
    ``approved_imports`` are Python modules a person approved for this run's bindings
    (``approve --python-import``), for a library whose public API is built on them, as
    Python-Markdown's is on ``xml.etree.ElementTree`` and on importing extensions by name
    (#107). Approving ``importlib`` also stops the name counting as dynamic Python.
    With ``strict_pyo3`` (strict runs started since open item AB), the workspace must
    build against the harness's patched PyO3, and that patch is the one override allowed.
    """
    workspace = Path(workspace)
    root = workspace.resolve()
    problems: list[str] = []
    allowed_crates = APPROVED_CRATES | (approved_crates or set())
    approved_imports = set(approved_imports or ())
    dynamic_names = _DYNAMIC_NAMES - approved_imports
    exec_patterns = dict(_EXEC_PATTERNS)
    if "importlib" in approved_imports:
        exec_patterns["uses dynamic Python"] = re.compile(r'"(?:exec|eval|compile|__import__|runpy)"')

    problems += _unreadable(workspace)
    if strict_pyo3:
        problems += _strict_pyo3_problems(workspace)
    for path in _files(workspace, ".py"):
        if _is_package_root(path, workspace, module):
            # Its text and its folder are checked with the pyproject.toml that packs it.
            if not (path.parent.parent.parent / "pyproject.toml").is_file():
                problems.append(f"{path.relative_to(workspace)}: a package root outside the bindings crate")
            continue
        problems.append(f"{path.relative_to(workspace)}: Python source isn't allowed in a port")
    for path in _walk(workspace):
        if path.parent.name == ".cargo" and path.name in ("config", "config.toml"):
            problems.append(f"{path.relative_to(workspace)}: Cargo configuration in the port isn't allowed")
    problems += _pyproject_problems(workspace, module, bindings_dir)

    root_manifest_path = workspace / "Cargo.toml"
    workspace_deps = {}
    if root_manifest_path.is_file():
        try:
            workspace_deps = tomllib.loads(root_manifest_path.read_text(encoding="utf-8")).get("workspace", {}).get("dependencies", {})
        except tomllib.TOMLDecodeError:
            pass
    crates: dict[Path, _Crate] = {}
    core: _Crate | None = None
    for path in _files(workspace, "Cargo.toml"):
        relative = path.relative_to(workspace)
        if _is_fuzz(relative):
            continue
        try:
            manifest = tomllib.loads(path.read_text(encoding="utf-8"))
        except tomllib.TOMLDecodeError as error:
            problems.append(f"{relative}: invalid TOML: {error}")
            continue
        problems += _manifest_problems(workspace, relative, manifest, strict_pyo3)
        dependencies = _dependencies(manifest)
        for crate in sorted(dependencies - allowed_crates):
            problems.append(f"{relative}: crate {crate} isn't approved")
        crate = _Crate(path, relative, manifest, workspace, workspace_deps)
        crates[crate.directory] = crate
        if crate.build_script:
            problems.append(f"{relative}: build scripts run code at build time that the scan can't see, which isn't allowed")
        for folder in sorted(crate.source_dirs - {crate.directory}):
            if not _within(folder, root) or _within(folder, root / "target"):
                problems.append(f"{relative}: a build target's source is outside the port or in build output")
        if crate.name == core_crate:
            core = crate
            if crate.pyo3_specs:
                problems.append(f"{relative}: the core crate can't depend on PyO3")
            lib = path.parent / "src" / "lib.rs"
            if not lib.exists() or "forbid(unsafe_code)" not in lib.read_text(encoding="utf-8"):
                problems.append(f"{relative}: core must declare #![forbid(unsafe_code)]")
    if core is None:
        problems.append(f"core crate {core_crate} not found")

    # Every crate that can call PyO3: directly, or through a path dependency on one that can.
    python_crates = {directory for directory, crate in crates.items() if crate.pyo3_specs}
    while True:
        more = {d for d, crate in crates.items() if d not in python_crates and crate.path_deps & python_crates}
        if not more:
            break
        python_crates |= more
    if core is not None and core.directory in python_crates and not core.pyo3_specs:
        problems.append(f"{core.relative}: the core crate can't depend on PyO3, even through another crate")
    strict_dirs = {folder for d in python_crates for folder in crates[d].source_dirs} if strict_bindings else set()
    if strict_bindings:
        for directory in sorted(python_crates):
            crate = crates[directory]
            for spec in crate.pyo3_specs:
                for feature in feature_problems(spec, crate.manifest.get("features", {}), tuple(crate.pyo3_names)):
                    problems.append(f"{crate.relative}: PyO3 feature {feature} converts values by running Python code, which strict bindings don't allow")
    for crate in crates.values():
        # In every mode: a procedural macro can emit an import of the original that no scan sees.
        if crate.manifest.get("lib", {}).get("proc-macro") or crate.manifest.get("lib", {}).get("proc_macro"):
            problems.append(f"{crate.relative}: procedural macros generate code the scan can't see")
        for dependency in sorted(crate.path_deps):
            if dependency not in crates:
                where = dependency.relative_to(root) if _within(dependency, root) else dependency
                problems.append(f"{crate.relative}: depends on the crate at {where}, which the scan doesn't cover (inside .git, fuzz/, target/ or outside the port)")
    # Crates the bindings depend on: their macros expand inside the bindings.
    macro_dirs = set()
    for directory in python_crates if strict_bindings else ():
        for dependency in crates[directory].path_deps - python_crates:
            if dependency in crates:
                macro_dirs |= crates[dependency].source_dirs

    # Every Rust file, plus whatever #[path] and include! pull in from wherever they point.
    python_dirs = {folder for d in python_crates for folder in crates[d].source_dirs}
    queue = [
        (path.resolve(), any(_within(path.resolve(), d) for d in strict_dirs))
        for path in _files(workspace, ".rs") if not _is_fuzz(path.relative_to(workspace))
    ]
    files: dict[Path, RustFile] = {}
    strict_files: dict[Path, bool] = {}
    python_files: set[Path] = set()
    while queue:
        path, strict = queue.pop()
        if any(_within(path, d) for d in python_dirs):
            python_files.add(path)
        if path in strict_files and (strict_files[path] or not strict):
            continue
        strict_files[path] = strict
        if path not in files:
            files[path] = read_rust(path.read_text(encoding="utf-8", errors="replace"))
        targets = _include_targets(root, path, files[path], problems)
        if path in python_files:
            python_files.update(targets)
        queue += [(target, strict) for target in targets]
    for path, strict in sorted(strict_files.items()):
        relative = path.relative_to(root)
        file = files[path]
        if not (path.name == SUBMODULES_FILE and path.read_text(encoding="utf-8", errors="replace") == SUBMODULES_RS and not strict):
            problems += _import_problems(relative, file, module, strict, approved_imports)  # the harness's own file may import sys (#64)
        for label, pattern in exec_patterns.items():
            if pattern.search(file.src):
                problems.append(f"{relative}: {label}")
        if path in python_files:
            problems += _python_layer_problems(relative, file, dynamic_names)
        if strict:
            for offset, reason in sorted(bindings_problems(file)):
                problems.append(_strict_message(relative, file, offset, reason))
        elif any(_within(path, d) for d in macro_dirs):
            for offset, reason in sorted(macro_problems(file)):
                problems.append(_strict_message(relative, file, offset, f"a macro the bindings use {reason}"))

    for label, lock in (locked or {}).items():
        changed = changed_files(lock["hashes"], hash_tree(lock["path"]))
        if changed:
            problems.append(f"{label} changed: {', '.join(changed[:10])}")

    problems = list(dict.fromkeys(problems))
    summary = f"{len(problems)} integrity problems" if problems else "no integrity problems"
    return GateResult("integrity", not problems, summary, {"problems": problems})


def _is_maturin_reexport(text: str, module: str) -> bool:
    """Whether ``text`` only re-exports the compiled module, as maturin generates it.

    Checked by structure rather than exact text, so a maturin release that words the
    file differently still passes, while any other statement fails.
    """
    import ast

    try:
        tree = ast.parse(text)
    except SyntaxError:
        return False

    def is_attribute(node, attribute):
        return (isinstance(node, ast.Attribute) and node.attr == attribute
                and isinstance(node.value, ast.Name) and node.value.id == module)

    def is_copy(node, attribute):  # __doc__ = module.__doc__, __all__ = module.__all__
        return (isinstance(node, ast.Assign) and len(node.targets) == 1
                and isinstance(node.targets[0], ast.Name) and node.targets[0].id == attribute
                and is_attribute(node.value, attribute))

    for node in tree.body:
        if isinstance(node, ast.Expr) and isinstance(node.value, ast.Constant) and isinstance(node.value.value, str):
            continue  # a docstring
        if (isinstance(node, ast.ImportFrom) and node.level == 1 and node.module == module
                and all(alias.asname is None and alias.name in ("*", module) for alias in node.names)):
            continue
        if is_copy(node, "__doc__") or is_copy(node, "__all__"):
            continue
        if (isinstance(node, ast.If) and not node.orelse
                and isinstance(node.test, ast.Call) and isinstance(node.test.func, ast.Name) and node.test.func.id == "hasattr"
                and len(node.test.args) == 2 and isinstance(node.test.args[0], ast.Name) and node.test.args[0].id == module
                and isinstance(node.test.args[1], ast.Constant) and node.test.args[1].value == "__all__"
                and all(is_copy(inner, "__all__") for inner in node.body)):
            continue
        return False
    return True


def site_problems(site: str | Path, module: str) -> list[str]:
    """Anything in an unpacked wheel besides the compiled module and its .dist-info.

    maturin packs Python files when told to (python-source, include), and Python would
    import them. For a crate with no Python, a wheel holds ``<module>/__init__.py`` with
    maturin's fixed re-export, ``<module>/<module>.<tag>.so``, optionally a stub
    (``__init__.pyi``, ``py.typed``), and ``<dist>.dist-info`` with METADATA, WHEEL,
    RECORD, and sboms/ or licenses/.
    """
    site = Path(site)
    problems = []
    extensions = 0
    for path in sorted(site.rglob("*")):
        if path.is_dir():
            continue
        relative = path.relative_to(site)
        parts = relative.parts
        name = path.name
        allowed = False
        if len(parts) == 2 and parts[0] == module:
            if name == "__init__.py":
                text = path.read_text(encoding="utf-8", errors="replace")
                allowed = _is_maturin_reexport(text, module) or text == package_root(module)
            elif re.fullmatch(rf"{re.escape(module)}\.(?:cpython-[\w-]+|abi3)\.so", name):
                allowed = True
                extensions += 1
            else:
                allowed = name in ("__init__.pyi", "py.typed")
        elif len(parts) == 1 and re.fullmatch(rf"{re.escape(module)}\.(?:cpython-[\w-]+|abi3)\.so", name):
            allowed = True
            extensions += 1
        elif len(parts) >= 2 and parts[0].endswith(".dist-info") and path.suffix not in (".py", ".pyc", ".pth", ".so"):
            allowed = (len(parts) == 2 and name in ("METADATA", "WHEEL", "RECORD")) or parts[1] in ("sboms", "licenses")
        if not allowed:
            problems.append(f"{relative}: the wheel may only hold the compiled module and its metadata")
    if extensions != 1:
        problems.append(f"the wheel holds {extensions} compiled modules named {module}, not one")
    return problems
