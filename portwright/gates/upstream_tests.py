"""Runs the library's own tests, unmodified, against the original and the port."""

from __future__ import annotations

import ast
import hashlib
import os
import shutil
import sys
import xml.etree.ElementTree as ET
from pathlib import Path

from portwright import isolation
from portwright.gates import GateResult

MOCK_NAMES = {"mock", "Mock", "MagicMock", "patch", "monkeypatch"}


# pytest's own pattern plus unittest's (`test*.py`): pytimeparse names its tests
# `testtimeparse.py`, which pytest's default never collects, so none ran.
TEST_FILE_PATTERNS = ("test*.py", "*_test.py")


def _test_files(tests_dir: Path) -> list[Path]:
    return sorted(
        path for path in tests_dir.rglob("*.py")
        if path.name.startswith("test") or path.name.endswith("_test.py")
    )


def absolutize_package_imports(tests_dir: str | Path, location: list[str]) -> list[str]:
    """Rewrite relative imports that reach out of a tests folder into absolute ones.

    pytimeparse keeps its tests in ``pytimeparse/tests`` and imports with
    ``from .. import timeparse``, which only works while the tests are a subpackage of
    the library. Intake copies the tests on their own, so such an import becomes
    ``from pytimeparse import timeparse``. ``location`` is the tests folder's dotted
    place in the package (``["pytimeparse", "tests"]``). Imports within the tests stay
    relative. Returns the files changed.
    """
    tests_dir = Path(tests_dir)
    changed = []
    for path in sorted(tests_dir.rglob("*.py")):
        relative = path.relative_to(tests_dir).with_suffix("").parts
        here = [*location, *relative[:-1]]  # the package a module (or __init__) is in
        tree = ast.parse(path.read_text(encoding="utf-8"))
        touched = False
        for node in ast.walk(tree):
            if isinstance(node, ast.ImportFrom) and node.level:
                base = here[: len(here) - (node.level - 1)] if node.level - 1 <= len(here) else None
                if not base or base[: len(location)] == location:
                    continue  # stays inside the tests, or beyond the package
                node.module = ".".join([*base, *([node.module] if node.module else [])])
                node.level = 0
                touched = True
        if touched:
            path.write_text(ast.unparse(tree), encoding="utf-8")
            changed.append(str(path.relative_to(tests_dir)))
    return changed


def _held_out(name: str, seed: int, fraction: float) -> bool:
    digest = hashlib.sha256(f"{seed}:{name}".encode()).digest()
    return digest[0] / 256 < fraction


def strip_holdouts(tests_dir: str | Path, out_dir: str | Path, *, seed: int, fraction: float = 0.2) -> list[str]:
    """Copy tests to ``out_dir`` with some removed, and return the removed names.

    Agents only ever see the copy. The originals stay outside the sandbox.
    """
    tests_dir, out_dir = Path(tests_dir), Path(out_dir)
    shutil.copytree(tests_dir, out_dir, dirs_exist_ok=True)
    removed = []
    for path in _test_files(out_dir):
        tree = ast.parse(path.read_text(encoding="utf-8"))
        changed = False
        for owner in [tree, *[n for n in tree.body if isinstance(n, ast.ClassDef)]]:
            kept = []
            prefix = "" if owner is tree else f"{owner.name}."
            for node in owner.body:
                is_test = isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)) and node.name.startswith("test")
                if is_test and _held_out(f"{path.name}::{prefix}{node.name}", seed, fraction):
                    removed.append(f"{path.name}::{prefix}{node.name}")
                    changed = True
                else:
                    kept.append(node)
            owner.body = kept or [ast.Pass()]
        if changed:
            path.write_text(ast.unparse(tree), encoding="utf-8")
    return removed


def _reaches_internals(function, private_imports: set[str]) -> bool:
    """Whether a function body or its arguments touch private names or mocks."""
    for node in ast.walk(function):
        private = isinstance(node, ast.Attribute) and node.attr.startswith("_") and not node.attr.startswith("__")
        named = isinstance(node, ast.Name) and (node.id in private_imports or node.id in MOCK_NAMES)
        argument = isinstance(node, ast.arg) and node.arg in MOCK_NAMES
        if private or named or argument:
            return True
    return False


def _arguments(function) -> set[str]:
    return {arg.arg for arg in [*function.args.posonlyargs, *function.args.args, *function.args.kwonlyargs]}


def _is_fixture(function) -> bool:
    return any("fixture" in ast.unparse(decorator) for decorator in function.decorator_list)


def private_test_names(tests_dir: str | Path) -> set[str]:
    """Find tests that reach into private names or use mocks, which a port can't honor.

    A test can get its mock through a fixture, as isodate's ``test_format(tz_patch, ...)``
    does with a ``tz_patch`` fixture that monkeypatches module globals (#66). Fixtures in
    the test's file and in ``conftest.py`` files count, including through other fixtures.
    """
    tests_dir = Path(tests_dir)
    parsed = {path: ast.parse(path.read_text(encoding="utf-8")) for path in [*_test_files(tests_dir), *sorted(tests_dir.rglob("conftest.py"))]}
    imports = {
        path: {alias.asname or alias.name for node in ast.walk(tree) if isinstance(node, ast.ImportFrom)
               for alias in node.names if alias.name.startswith("_")}
        for path, tree in parsed.items()
    }
    functions = {
        path: [node for node in ast.walk(tree) if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef))]
        for path, tree in parsed.items()
    }

    def mocking_fixtures(path: Path) -> set[str]:
        visible = [(f, imports[path]) for f in functions[path] if _is_fixture(f)]
        visible += [(f, imports[other]) for other in parsed if other.name == "conftest.py"
                    and other.parent in (path.parent, *path.parent.parents) for f in functions[other] if _is_fixture(f)]
        found = {f.name for f, private in visible if _reaches_internals(f, private)}
        while True:  # a fixture that uses a mocking fixture mocks too
            more = {f.name for f, _ in visible if f.name not in found and _arguments(f) & found}
            if not more:
                return found
            found |= more

    names = set()
    for path in parsed:
        if path.name == "conftest.py":
            continue
        mocking = mocking_fixtures(path)
        for function in functions[path]:
            if not function.name.startswith("test"):
                continue
            if _reaches_internals(function, imports[path]) or _arguments(function) & mocking:
                names.add(function.name)
    return names

def _top_level_names(folder: str | Path) -> set[str]:
    """Names ``import`` could find directly in ``folder``: modules, packages, extensions."""
    names = set()
    for path in Path(folder).iterdir():
        if path.name.startswith("__"):  # __pycache__, __init__.py
            continue
        if path.is_dir() and path.name.isidentifier():
            names.add(path.name)
        elif path.suffix in (".py", ".so", ".pyd"):
            names.add(path.name.split(".")[0])
    return names


def run_tests(tests_dir: str | Path, side: dict, *, timeout: float = 900.0) -> dict[str, str]:
    """Run tests against one version and return ``{test id: passed|failed}``."""
    with isolation.scratch("porter-upstream-") as scratch:
        scratch = Path(scratch)
        tests = scratch / "tests"
        shutil.copytree(tests_dir, tests, dirs_exist_ok=True)
        report = scratch / "report.xml"
        library = str(Path(side["path"]).resolve())
        # Helpers beside the tests ("from common import ...") import as they would upstream.
        # The library comes first, and a tests folder reusing one of its names stays off the
        # path, since a namespace package would lose to a module of the same name.
        path = [library] if _top_level_names(tests) & _top_level_names(library) else [library, str(tests)]
        if isolation.enabled():
            env = {}
        else:
            env = {
                key: value for key, value in os.environ.items()
                if not key.startswith(("PORTER_", "PYTEST_"))
            }
        env["PYTHONPATH"] = os.pathsep.join(path)
        # Test IDs must name the same case in every run. pytest numbers cases built from a
        # set (isodate's TEST_CASES = {...}) in iteration order, which follows the per-process
        # string hash, so two runs of the same tests disagreed on IDs (#63).
        env["PYTHONHASHSEED"] = "0"
        done = isolation.run(
            [
                isolation.python(side.get("python", sys.executable)), "-m", "pytest", "tests",
                "-q", "-p", "no:cacheprovider", "--import-mode=importlib",
                # One module that won't collect must not stop the rest: pytest otherwise
                # interrupts the whole session, and no test counts as passing (#106).
                "--continue-on-collection-errors",
                "-o", f"python_files={' '.join(TEST_FILE_PATTERNS)}",
                "-c", os.devnull, "--rootdir", str(scratch), f"--junitxml={report}",
            ],
            cwd=scratch, env=env, timeout=timeout, read=[library],
        )
        if not report.exists():
            raise RuntimeError(f"tests didn't run: {(done.stdout + done.stderr)[-2000:]}")
        outcomes = {}
        for case in ET.parse(report).getroot().iter("testcase"):
            test_id = f"{case.get('classname')}::{case.get('name')}"
            outcomes[test_id] = "failed" if case.find("failure") is not None or case.find("error") is not None else (
                "skipped" if case.find("skipped") is not None else "passed"
            )
        return outcomes


def upstream_gate(tests_dir: str | Path, reference: dict, candidate: dict, *, name: str = "upstream_tests") -> GateResult:
    """Pass if every test that passes on the original also passes on the port.

    Tests using private names or mocks are reported, because they test the original's
    internals. They don't block, and they're never silently dropped.
    """
    baseline = run_tests(tests_dir, reference)
    outcome = run_tests(tests_dir, candidate)
    required = [test for test, status in baseline.items() if status == "passed"]
    if not required:
        return GateResult(name, False, "no upstream test passes on the original", {"baseline": baseline})
    private = private_test_names(tests_dir)

    def is_private(test_id: str) -> bool:
        return test_id.rsplit("::", 1)[-1].split("[")[0] in private

    failed = [test for test in required if outcome.get(test) != "passed"]
    blocking = [test for test in failed if not is_private(test)]
    details = {
        "required": len(required),
        "failed": blocking,
        "private_failed": [test for test in failed if is_private(test)],
        "private_total": sum(1 for test in required if is_private(test)),
        "not_passing_on_original": sorted(set(baseline) - set(required)),
    }
    passed_count = len(required) - len(failed)
    summary = f"{passed_count}/{len(required)} upstream tests pass"
    if details["private_failed"]:
        summary += f" ({len(details['private_failed'])} failures use private internals or mocks)"
    return GateResult(name, not blocking, summary, details)
