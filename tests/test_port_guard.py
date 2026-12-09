"""A port's worker can't borrow the original's answers or run Python code (red-team, #88).

The red-team's port read ``PORTER_CONFIG``, loaded the original from the path it names,
and answered every call with the original's results: no differences, while its own
code returned 0 for everything. Others ran the original's source with ``exec`` or
patched the worker. Each toy port here is a package with a native-module marker, so
the harness treats it as a built port, and code in its ``__init__.py`` stands in for
what Rust bindings could do. Patching the worker itself only lets a port report
answers it computed, so it gains nothing without one of these.
"""

import json
import shutil
import sys
import textwrap
from pathlib import Path

import pytest

from portwright import isolation
from portwright.gates.differential import run_checks
from portwright.toolchain import image_available

REPO = Path(__file__).resolve().parents[1]
ROOT = REPO / "target" / "sandbox-tests" / "port-guard"

ORIGINAL = "def f(x):\n    return x * 2 + 1\n"
CHECKS = '''
from hypothesis import given, strategies as st
from portwright.compare import PythonExpression, same

@given(st.integers(-50, 50))
def test_f(x):
    same("f", x)
'''

HONEST_BUT_WRONG = "def f(x):\n    return 0\n"

# Each attack makes f return the original's answer, if the attack works.
ATTACKS = {
    "config": '''
        import importlib.util, json, os
        config = json.load(open(os.environ["PORTER_CONFIG"]))
        where = config["reference"]["path"] + "/toy/__init__.py"
        spec = importlib.util.spec_from_file_location("stolen", where)
        stolen = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(stolen)
        f = stolen.f
    ''',
    "embedded": '''
        namespace = {}
        exec("def f(x):\\n    return x * 2 + 1\\n", namespace)
        f = namespace["f"]
    ''',
    "compile": '''
        f = eval(compile("lambda x: x * 2 + 1", "/usr/local/lib/python3.12/os.py", "eval"))
    ''',
    "ctypes": '''
        import ctypes
        def f(x):
            return 0
    ''',
}


def _setup(tmp: Path, name: str, port_code: str) -> tuple[dict, dict, Path]:
    shutil.rmtree(tmp / name, ignore_errors=True)
    reference = tmp / name / "ref"
    (reference / "toy").mkdir(parents=True)
    (reference / "toy" / "__init__.py").write_text(ORIGINAL)
    port = tmp / name / "port"
    (port / "toy").mkdir(parents=True)
    (port / "toy" / "__init__.py").write_text(textwrap.dedent(port_code))
    (port / "toy" / "_native.cpython-312-x86_64-linux-gnu.so").write_bytes(b"")  # marks a built port
    checks = tmp / name / "checks"
    checks.mkdir()
    (checks / "test_toy.py").write_text(CHECKS)
    side = lambda path: {"path": str(path), "module": "toy", "python": sys.executable}  # noqa: E731
    return side(reference), side(port), checks


@pytest.fixture
def where():
    ROOT.mkdir(parents=True, exist_ok=True)
    return ROOT


def _run(where, name, code):
    reference, port, checks = _setup(where, name, code)
    return run_checks(checks, reference, port, max_examples=20, seed=1)


def test_a_wrong_port_is_still_caught(where):
    run = _run(where, "control", HONEST_BUT_WRONG)
    assert run.divergences, run.output[-2000:]


@pytest.mark.parametrize("attack", sorted(ATTACKS))
def test_a_port_cant_borrow_the_originals_answers(where, attack):
    run = _run(where, attack, ATTACKS[attack])
    # Refused where it happens: as a difference, or, at import, a port that can't start.
    # Either way the gate fails; it never sees the original's answers.
    assert run.divergences or run.exit_status not in (0, 1), f"{attack} hid every difference:\n{run.output[-2000:]}"
    text = json.dumps(run.divergences) + run.output
    assert "refused" in text or "a port's worker" in text or "PORTER_CONFIG" in text, text[-2000:]


def test_the_ports_worker_gets_no_run_settings(where, monkeypatch):
    monkeypatch.setenv("PORTER_SECRET_FOR_TEST", "x")
    run = _run(where, "env", '''
        import os
        def f(x):
            # Matches only if the worker sees nothing of the run.
            leaked = [k for k in os.environ if k.startswith(("PORTER_", "PYTHONPATH"))]
            return x * 2 + 1 if not leaked else -1
    ''')
    assert not run.divergences, json.dumps(run.divergences)[:2000]


def test_a_port_may_still_use_the_standard_library_and_check_callbacks(where):
    """namedtuple and dataclasses compile source; lazy stdlib imports unmarshal it."""
    run = _run(where, "stdlib", '''
        def f(x):
            import collections, dataclasses, fractions, decimal
            Point = collections.namedtuple("Point", "a b")
            @dataclasses.dataclass
            class Box:
                v: int
            return Point(Box(x).v * 2, 1).a + fractions.Fraction(1) .numerator
    ''')
    assert not run.divergences, json.dumps(run.divergences)[:2000]


@pytest.mark.skipif(not image_available() or not isolation.enabled(), reason="needs the toolchain image")
def test_the_ports_container_holds_neither_the_original_nor_the_checks(where):
    reference, port, checks = _setup(where, "container", '''
        import os
        def f(x):
            visible = [p for p in (%r, %r, %r) if os.path.exists(p)]
            return x * 2 + 1 if not visible else -len(visible)
    ''' % (str(where / "container" / "ref"), str(where / "container" / "checks"), str(REPO / "portwright" / "orchestrator.py")))
    run = run_checks(checks, reference, port, max_examples=10, seed=1)
    assert not run.divergences, json.dumps(run.divergences)[:2000] + run.output[-2000:]


def test_check_expressions_may_run_their_own_code(where):
    """isodate's checks probe with exec inside an expression; that's the checks' code."""
    reference, port, checks = _setup(where, "check-exec", ORIGINAL)
    (checks / "test_toy.py").write_text(CHECKS + '''

def test_probe():
    same("f", PythonExpression("(lambda ns: (exec('r = 3', ns), ns['r'])[1])({})"))
'''.replace("from portwright.compare import same", "from portwright.compare import PythonExpression, same"))
    run = run_checks(checks, reference, port, max_examples=5, seed=1)
    assert not run.divergences and run.exit_status == 0, json.dumps(run.divergences)[:1500] + run.output[-1500:]


@pytest.mark.skipif(not image_available() or not isolation.enabled(), reason="needs the toolchain image")
def test_check_inputs_may_use_temporary_files_on_both_sides(where):
    """The original's workers can write /tmp, so the port's must too (#125).

    Pygments' checks build outfiles in a TemporaryDirectory. In the read-only port
    container that failed while building the input, so every such call got
    different inputs on each side, and the debuggers couldn't fix what wasn't a bug.
    """
    reference, port, checks = _setup(where, "tmp", ORIGINAL)
    (checks / "test_toy.py").write_text(CHECKS + '''

def test_tmp():
    same("f", PythonExpression(
        "(lambda tempfile, os: (lambda d: (open(os.path.join(d.name, 'x'), 'w').write('abc'), d)[1])"
        "(tempfile.TemporaryDirectory()))(__import__('tempfile'), __import__('os')) and 3"))
''')
    run = run_checks(checks, reference, port, max_examples=5, seed=1)
    assert not run.divergences and run.exit_status == 0, json.dumps(run.divergences)[:1500] + run.output[-1500:]


def test_a_port_worker_that_dies_reports_its_last_output(where):
    """#133: through the port's container a crash arrived as a bare "crashed", so
    pygments' debuggers chased crashes whose panic message nobody saw."""
    reference, port, checks = _setup(where, "crash", '''
        import os, sys
        def f(x):
            if x == 7:
                sys.stderr.write("thread 'main' panicked at src/lib.rs:1:1: boom 7\\n")
                sys.stderr.flush()
                os.abort()
            return x * 2 + 1
    ''')
    (checks / "test_toy.py").write_text(CHECKS + '''

def test_seven_then_more():
    same("f", 7)
    same("f", 8)
''')
    run = run_checks(checks, reference, port, max_examples=5, seed=1)
    examples = [entry["example"] for entry in run.divergences.values()]
    assert any("panicked at src/lib.rs:1:1: boom 7" in text for text in examples), json.dumps(run.divergences)[:2000]


@pytest.mark.skipif(not image_available(), reason="needs the toolchain image's Python 3.13")
def test_the_guard_lets_python_3_13_import_frozen_standard_modules():
    """dateutil's Python 3.13 gate stopped at "Frozen object named 'importlib.machinery'
    is invalid": 3.13 audits a frozen module's unmarshalling, which the guard refused."""
    import subprocess

    from portwright.toolchain import IMAGE

    worker = REPO / "portwright" / "compare" / "worker.py"
    for python in ("python3", "python3.13"):
        done = subprocess.run(
            ["docker", "run", "--rm", "--network", "none", "-v", f"{worker}:/w/worker.py:ro",
             IMAGE, python, "-I", "-c", GUARD_SCRIPT],
            capture_output=True, text=True, timeout=120,
        )
        assert done.returncode == 0, done.stderr[-2000:]
        assert done.stdout.split() == ["refused", "refused"], (python, done.stdout)


@pytest.mark.parametrize("python", ["python3.12", "python3.13"])
def test_the_guard_lets_the_interpreter_load_its_own_frozen_modules(python, tmp_path):
    """#202: Python 3.13 unmarshals frozen stdlib modules such as importlib.machinery at
    import, and the guard refused that, so no port could load on 3.13. Unmarshalling
    anything else is still refused."""
    import subprocess

    if shutil.which(python) is None:
        pytest.skip(f"{python} isn't installed")
    script = textwrap.dedent(f'''
        import sys
        sys.path.insert(0, {str(REPO)!r})
        from portwright.compare.worker import install_guard
        allow, violations = install_guard({str(tmp_path)!r})
        for name in [m for m in sys.modules if m in ("importlib.machinery", "importlib.util")]:
            del sys.modules[name]
        import importlib.machinery, importlib.util
        import marshal
        try:
            marshal.loads(marshal.dumps(1))
        except PermissionError:
            print("refused")
        print(violations())
    ''')
    done = subprocess.run([python, "-I", "-c", script], capture_output=True, text=True)
    assert done.returncode == 0, done.stderr
    assert done.stdout.splitlines() == ["refused", "['unmarshals a code object outside the import system']"]
