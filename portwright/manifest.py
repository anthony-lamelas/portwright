"""Lists a library's public API by reading its source, without importing it.

Harness code builds this list, not an agent, so an agent can't quietly leave part
of the API out of a port.
"""

from __future__ import annotations

import ast
from pathlib import Path


def _is_public(name: str) -> bool:
    return not name.startswith("_")


def _dunder_all(tree: ast.Module) -> list[str] | None:
    for node in tree.body:
        if isinstance(node, ast.Assign) and any(
            isinstance(target, ast.Name) and target.id == "__all__" for target in node.targets
        ):
            try:
                return [str(item) for item in ast.literal_eval(node.value)]
            except ValueError:
                return None
    return None


def _class_members(node: ast.ClassDef) -> list[str]:
    members = [node.name]
    for item in node.body:
        if isinstance(item, (ast.FunctionDef, ast.AsyncFunctionDef)) and _is_public(item.name):
            members.append(f"{node.name}.{item.name}")
    return members


def _root_names(package_dir: Path) -> set[str]:
    """Names the package root offers: its __all__ plus anything it imports by name."""
    init = package_dir / "__init__.py"
    if not init.exists():
        return set()
    tree = ast.parse(init.read_text(encoding="utf-8"))
    exported = _dunder_all(tree) or []
    names = set(exported)
    for node in tree.body:
        if isinstance(node, ast.ImportFrom):
            names.update(alias.asname or alias.name for alias in node.names if alias.name != "*")
    return {name for name in names if _is_public(name) or name in exported}


def extract_api(package_dir: str | Path) -> list[str]:
    """Return public functions, classes, and methods, as sorted dotted names.

    Names are paths from the package root, the way callers reach them:
    ``naturaltime`` if the root re-exports it, ``time.Unit`` if it lives only in
    the ``time`` submodule.
    """
    package_dir = Path(package_dir)
    at_root = _root_names(package_dir)
    found: set[str] = set()
    for path in sorted(package_dir.rglob("*.py")):
        relative = path.relative_to(package_dir)
        if any(part.startswith("_") and part != "__init__.py" for part in relative.parts):
            continue
        parts = list(relative.with_suffix("").parts)
        if parts[-1] == "__init__":
            parts.pop()
        prefix = ".".join(parts)

        def place(name: str, prefix: str = prefix) -> str:
            return name if not prefix or name.split(".")[0] in at_root else f"{prefix}.{name}"

        tree = ast.parse(path.read_text(encoding="utf-8"))
        if _windows_only(tree):
            continue
        shadow = _shadowing(package_dir, relative, parts)
        if shadow is _UNREACHABLE:
            continue
        # __all__ only says what `import *` brings in. Libraries often document public
        # names outside it, so a port must cover both.
        exported = _dunder_all(tree) or []
        before = set(found)
        for node in tree.body:
            if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)):
                if node.name in exported or _is_public(node.name):
                    found.add(place(node.name))
            elif isinstance(node, ast.ClassDef):
                if node.name in exported or _is_public(node.name):
                    found.update(place(member) for member in _class_members(node))
        found.update(place(name) for name in exported)
        if shadow is not None:
            # The package binds the submodule's name to one of its objects, so
            # ``pkg.sub.x`` reaches that object's attributes, not the module's.
            hidden = prefix + "." + shadow
            listed = {name for name in found - before if name.startswith(prefix + ".")}
            found -= listed
            found |= {prefix + name[len(hidden):] for name in listed if name == hidden or name.startswith(hidden + ".")}
    found.update(_renamed_at_root(package_dir, found))
    return sorted(found)


# Standard-library modules that exist only on Windows. A module importing one at its
# top level can't be imported on the Linux gates, so nothing in it can be called there
# (dateutil's tz/win.py imports winreg; dateutil.tz offers tzwin = None instead).
_WINDOWS_ONLY = frozenset({"winreg", "_winreg", "msvcrt", "_winapi", "winsound", "_overlapped", "nt"})


def _windows_only(tree: ast.Module) -> bool:
    for node in tree.body:
        if isinstance(node, ast.Import) and any(alias.name.split(".")[0] in _WINDOWS_ONLY for alias in node.names):
            return True
        if isinstance(node, ast.ImportFrom) and node.level == 0 and (node.module or "").split(".")[0] in _WINDOWS_ONLY:
            return True
    return False


_UNREACHABLE = object()


def _bound_names(init: Path) -> dict[str, str | None]:
    """Top-level names a package's __init__ binds, mapped to the relative module they come from."""
    bound: dict[str, str | None] = {}
    for node in ast.parse(init.read_text(encoding="utf-8")).body:
        if isinstance(node, ast.ImportFrom):
            origin = node.module if node.level == 1 else None
            for alias in node.names:
                if alias.name != "*":
                    bound[alias.asname or alias.name] = origin if (alias.asname or alias.name) == alias.name else None
        elif isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
            bound[node.name] = None
        elif isinstance(node, ast.Assign):
            for target in node.targets:
                if isinstance(target, ast.Name):
                    bound[target.id] = None
    return bound


def _shadowing(package_dir: Path, relative: Path, parts: list[str]):
    """Whether the parent package rebinds this submodule's name, hiding the module.

    dateutil.parser does ``from .isoparser import isoparse, isoparser``, so
    ``dateutil.parser.isoparser`` is the class and ``parser.isoparser.isoparser``
    names nothing a caller can reach. Returns None when the module isn't hidden,
    the name to keep when the parent binds the module's own same-named object, or
    _UNREACHABLE when the binding comes from elsewhere.
    """
    if not parts:
        return None
    module_dir = relative.parent if relative.name != "__init__.py" else relative.parent.parent
    init = package_dir / module_dir / "__init__.py"
    if not init.exists():
        return None
    name = parts[-1]
    bound = _bound_names(init)
    if name not in bound:
        return None
    return name if bound[name] == name else _UNREACHABLE


def _renamed_at_root(package_dir: Path, found: set[str]) -> set[str]:
    """Public names the root re-exports under another name, as callers reach them.

    pytimeparse's root does ``from .timeparse import timeparse as parse``. Callers use
    ``pytimeparse.parse``, but only ``timeparse.timeparse`` was listed, so the name
    they use was never required of a port or of the checks.
    """
    init = package_dir / "__init__.py"
    if not init.exists():
        return set()
    added = set()
    for node in ast.parse(init.read_text(encoding="utf-8")).body:
        if not (isinstance(node, ast.ImportFrom) and node.level == 1 and node.module):
            continue
        for alias in node.names:
            if not alias.asname or alias.asname == alias.name or not _is_public(alias.asname):
                continue
            source = f"{node.module}.{alias.name}"
            for name in found:
                if name == source or name.startswith(source + "."):
                    added.add(alias.asname + name[len(source):])
    return added


def _only_raises(node: ast.FunctionDef | ast.AsyncFunctionDef) -> bool:
    """Whether a function's body, past its docstring, is a single raise, as abstract methods are."""
    body = node.body
    if body and isinstance(body[0], ast.Expr) and isinstance(body[0].value, ast.Constant) and isinstance(body[0].value.value, str):
        body = body[1:]
    return len(body) == 1 and isinstance(body[0], ast.Raise)


def raise_only_api(package_dir: str | Path) -> list[str]:
    """API names, as ``extract_api`` gives them, whose original body only raises.

    Pygments' ``Filter.filter``, ``Lexer.get_tokens_unprocessed`` and ``Future.get``
    are ``raise NotImplementedError``: no check can make them return normally (#108).
    """
    package_dir = Path(package_dir)
    at_root = _root_names(package_dir)
    found: set[str] = set()
    for path in sorted(package_dir.rglob("*.py")):
        relative = path.relative_to(package_dir)
        if any(part.startswith("_") and part != "__init__.py" for part in relative.parts):
            continue
        parts = list(relative.with_suffix("").parts)
        if parts[-1] == "__init__":
            parts.pop()
        prefix = ".".join(parts)

        def place(name: str, prefix: str = prefix) -> str:
            return name if not prefix or name.split(".")[0] in at_root else f"{prefix}.{name}"

        for node in ast.parse(path.read_text(encoding="utf-8")).body:
            functions = []
            if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)):
                functions.append((node.name, node))
            elif isinstance(node, ast.ClassDef):
                functions += [(f"{node.name}.{item.name}", item) for item in node.body
                              if isinstance(item, (ast.FunctionDef, ast.AsyncFunctionDef))]
            found.update(place(name) for name, function in functions if _only_raises(function))
    found |= _renamed_at_root(package_dir, found)
    return sorted(found & set(extract_api(package_dir)))
