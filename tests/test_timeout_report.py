"""A check run that times out says which check was running (#302), and each check gets
fresh workers (#303).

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
    toward the memory cap until the port's died on an unrelated call (#303)."""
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
    out (#304), so a function's cases share them."""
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


def test_worker_host_reports_how_a_worker_died(tmp_path, monkeypatch):
    """Through the port host's socket a dead worker was only "crashed", with no exit
    status or output, so no debugger could tell an out-of-memory abort from a bug (#305)."""
    import json
    import socket
    import threading

    from portwright.compare import worker_host
    from portwright.compare.session import Side, Worker

    fake = tmp_path / "fake_worker.py"
    fake.write_text(
        "import json, os, sys\n"
        "print(json.dumps({'ready': True}), flush=True)\n"
        "for line in sys.stdin:\n"
        "    os.write(2, b'memory allocation of 4096 bytes failed\\n')\n"
        "    os.abort()\n"
    )
    monkeypatch.setattr(worker_host, "WORKER", str(fake))
    path = str(tmp_path / "host.sock")
    server = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    server.bind(path)
    server.listen(4)

    def accept():
        while True:
            connection, _ = server.accept()
            threading.Thread(target=worker_host.serve, args=(connection, "toy", str(tmp_path)), daemon=True).start()

    threading.Thread(target=accept, daemon=True).start()
    worker = Worker(Side(path=str(tmp_path), module="toy", connect=path), timeout=30)
    outcome = worker.request({"op": "call", "path": "f", "args": [], "kwargs": {}})
    assert outcome["kind"] == "crashed"
    assert outcome["returncode"] == -6
    assert "memory allocation of 4096 bytes failed" in outcome["stderr"]
    # The next call gets a new worker rather than a second, false crash.
    assert worker.process is None
    generation = worker.generation
    assert worker.request({"op": "call", "path": "f", "args": [], "kwargs": {}})["kind"] == "crashed"
    assert worker.generation == generation + 1


def test_a_crash_report_reaches_the_difference_shown_to_debuggers(tmp_path):
    import pytest

    from portwright.compare.session import Divergence, Session, Side

    session = Session(Side(path=str(tmp_path), module="toy"), Side(path=str(tmp_path), module="toy"))
    session.stats["f"] = {"calls": 1, "returned": 1, "raised": {}, "timeout": 0, "crashed": 0}
    right = {"kind": "crashed", "returncode": -6, "stderr": "memory allocation of 4096 bytes failed\n"}
    with pytest.raises(Divergence) as raised:
        session._record_divergence("f", ("x",), {}, {"kind": "returned"}, right, ("outcome.kind", "returned", "crashed"))
    assert "exit status -6" in str(raised.value)
    assert "memory allocation of 4096 bytes failed" in str(raised.value)
