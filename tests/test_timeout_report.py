"""A check run that times out says which check was running (#133), and each check gets
fresh workers (#134).

The differential gate used to report only "check run timed out", so in sqlparse's
harden phase two debuggers sped up code they guessed at without knowing which check
had used the 30 minutes.
"""

import json
import sys

from portwright.gates.differential import run_checks, timed_out_report


def test_report_names_the_running_check_and_the_slowest_finished(tmp_path):
    progress = tmp_path / "progress.json"
    progress.write_text(json.dumps({
        "running": "test_toy.py::test_long",
        "started": 0,
        "finished": {"test_toy.py::test_quick": 0.2, "test_toy.py::test_medium": 41.0},
    }))
    text = timed_out_report(progress, 1800)
    assert "timed out after 1800s" in text
    assert "still running: test_toy.py::test_long" in text
    assert text.index("test_medium") < text.index("test_quick")


def test_report_without_progress_says_nothing_started(tmp_path):
    assert "no check had started" in timed_out_report(tmp_path / "missing.json", 60)


def test_a_timed_out_run_reports_the_hanging_check(tmp_path):
    library = tmp_path / "toy"
    library.mkdir()
    (library / "toy.py").write_text("def f(x):\n    return x\n")
    side = {"path": str(library), "module": "toy", "python": sys.executable}
    checks = tmp_path / "checks"
    checks.mkdir()
    (checks / "test_toy.py").write_text(
        "import time\n"
        "from portwright.compare import same\n"
        "def test_quick():\n"
        "    same('f', 1)\n"
        "def test_hangs():\n"
        "    time.sleep(600)\n"
    )
    run = run_checks(checks, side, side, max_examples=5, run_timeout=30)
    assert run.exit_status == -1
    assert "still running: test_toy.py::test_hangs" in run.output
    assert "test_toy.py::test_quick" in run.output


def test_each_check_gets_fresh_workers(tmp_path):
    """Workers keep every object calls return, so one worker per run piled them up
    toward the memory cap until the port's died on an unrelated call (#134)."""
    library = tmp_path / "toy"
    library.mkdir()
    (library / "toy.py").write_text("kept = []\ndef push():\n    kept.append(bytearray(1000))\n    return len(kept)\n")
    side = {"path": str(library), "module": "toy", "python": sys.executable}
    checks = tmp_path / "checks"
    checks.mkdir()
    (checks / "test_toy.py").write_text(
        "from portwright.compare import same\n"
        "def test_first():\n"
        "    assert same('push') == {'t': 'int', 'v': '1'}\n"
        "def test_second():\n"
        "    assert same('push') == {'t': 'int', 'v': '1'}\n"
    )
    run = run_checks(checks, side, side, max_examples=5)
    assert run.exit_status == 0, run.output
    assert run.stats["push"]["calls"] == 2


def test_parametrized_cases_share_workers(tmp_path):
    """Restarting the workers for each of a replay's thousands of cases timed the gate
    out (#135), so a function's cases share them."""
    library = tmp_path / "toy"
    library.mkdir()
    (library / "toy.py").write_text("kept = []\ndef push():\n    kept.append(1)\n    return len(kept)\n")
    side = {"path": str(library), "module": "toy", "python": sys.executable}
    checks = tmp_path / "checks"
    checks.mkdir()
    (checks / "test_toy.py").write_text(
        "import pytest\n"
        "from portwright.compare import same\n"
        "@pytest.mark.parametrize('n', [1, 2, 3])\n"
        "def test_cases(n):\n"
        "    assert same('push') == {'t': 'int', 'v': str(n)}\n"
        "def test_after():\n"
        "    assert same('push') == {'t': 'int', 'v': '1'}\n"
    )
    run = run_checks(checks, side, side, max_examples=5)
    assert run.exit_status == 0, run.output
