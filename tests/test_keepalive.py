"""A run that dies in a container restart comes back by itself; one a person paused doesn't (#116)."""

import json
import os
import subprocess
import sys
import textwrap
import time

import pytest

from portwright import keepalive
from portwright.cli import main as cli


def _pid_record(run_dir, pid, boot=None):
    control = run_dir / "control"
    control.mkdir(parents=True, exist_ok=True)
    (control / keepalive.PID).write_text(json.dumps({"pid": pid, "boot": keepalive.boot_id() if boot is None else boot}))


def test_a_launch_is_recorded_without_its_one_time_redo(tmp_path):
    keepalive.record_launch(tmp_path, ["run", "--run-dir", str(tmp_path), "--redo", "checks", "--wait", "--redo=port"])
    launch = json.loads((tmp_path / "control" / keepalive.LAUNCH).read_text())
    assert launch["args"] == ["run", "--run-dir", str(tmp_path), "--wait"]
    assert launch["python"] == sys.executable


def test_status_tells_running_from_died_from_ended_on_purpose(tmp_path):
    assert keepalive.status(tmp_path) == ("never", None)
    fake = subprocess.Popen([sys.executable, "-c", "import time; time.sleep(60)", "portwright.cli", "run"])
    try:
        _pid_record(tmp_path, fake.pid)
        assert keepalive.status(tmp_path) == ("running", None)
        _pid_record(tmp_path, fake.pid, boot="another-boot")
        assert keepalive.status(tmp_path) == ("died", None), "a pid from before a restart isn't this run"
    finally:
        fake.kill()
        fake.wait()
    _pid_record(tmp_path, fake.pid)
    assert keepalive.status(tmp_path) == ("died", None)
    (tmp_path / "control" / keepalive.EXIT).write_text(json.dumps({"pid": fake.pid, "code": 143}))
    assert keepalive.status(tmp_path) == ("exited", 143)


def _fake_run(tmp_path, body):
    """A stand-in for `python -m portwright.cli run`, launched through --wrap."""
    script = tmp_path / "fake_run.py"
    script.write_text(textwrap.dedent(f"""
        import json, os, sys, time
        control = {str(tmp_path / 'run' / 'control')!r}
        record = {{"pid": os.getpid(), "boot": open("/proc/sys/kernel/random/boot_id").read().strip()}}
        open(control + "/run.pid", "w").write(json.dumps(record))
        open(control + "/argv.txt", "a").write(" ".join(sys.argv[1:]) + "\\n")
    """) + textwrap.dedent(body))
    return [sys.executable, str(script)]


def _died_run(tmp_path):
    run_dir = tmp_path / "run"
    keepalive.record_launch(run_dir, ["run", "--run-dir", str(run_dir), "--wait"])
    _pid_record(run_dir, 2 ** 22 + 7, boot="before-the-restart")  # the run the restart killed
    return run_dir


def test_a_run_that_died_is_relaunched_with_docker_started_first(tmp_path):
    run_dir = _died_run(tmp_path)
    wrap = _fake_run(tmp_path, 'open(control + "/run_exit.json", "w").write(json.dumps({"pid": os.getpid(), "code": 0}))\n')
    said, docker = [], []
    code = keepalive.keep_alive(run_dir, minutes=1, interval=0.2, wrap=wrap,
                                docker=lambda: docker.append(1) or "started docker", say=said.append)
    assert code == 0 and docker == [1]
    assert "run --run-dir" in (run_dir / "control" / "argv.txt").read_text(), "relaunched with the recorded command"
    assert any("relaunched" in line for line in said) and "ended on purpose" in said[-1]


def test_a_run_a_person_paused_is_left_alone(tmp_path):
    run_dir = _died_run(tmp_path)
    (run_dir / "control" / keepalive.EXIT).write_text(json.dumps({"pid": 2 ** 22 + 7, "code": 143}))
    called = []
    assert keepalive.keep_alive(run_dir, minutes=1, interval=0.1, docker=lambda: called.append(1) or "", say=lambda _: None) == 143
    assert called == []


def test_relaunches_that_keep_dying_at_once_give_up(tmp_path):
    run_dir = _died_run(tmp_path)
    wrap = _fake_run(tmp_path, "")  # records a pid, then dies without an exit record
    started = time.time()
    code = keepalive.keep_alive(run_dir, minutes=1, interval=0.1, wrap=wrap, docker=lambda: "", say=lambda _: None)
    assert code == 5 and time.time() - started < 30
    assert len((run_dir / "control" / "argv.txt").read_text().splitlines()) == keepalive.MAX_QUICK_DEATHS


@pytest.mark.skipif(os.getuid() == 0, reason="run refuses root before recording anything")
def test_run_records_its_launch_and_an_exit_when_it_refuses_to_start(tmp_path, monkeypatch):
    monkeypatch.delenv("ANTHROPIC_API_KEY", raising=False)
    run_dir = tmp_path / "run"
    with pytest.raises(SystemExit):
        cli(["run", "--run-dir", str(run_dir), "--auth", "api_key"])
    assert json.loads((run_dir / "control" / keepalive.LAUNCH).read_text())["args"][:3] == ["run", "--run-dir", str(run_dir)]
    assert keepalive.status(run_dir)[0] == "exited", "a refusal is on purpose: keepalive mustn't retry it"


def test_a_run_stopped_by_a_container_shutdown_is_relaunched(tmp_path):
    """#123: a graceful shutdown sends SIGTERM, which looked like a person's pause."""
    run_dir = _died_run(tmp_path)
    (run_dir / "control" / keepalive.EXIT).write_text(
        json.dumps({"pid": 2 ** 22 + 7, "code": 143, "boot": "before-the-restart"}))
    assert keepalive.status(run_dir) == ("died", None)
    wrap = _fake_run(tmp_path, 'open(control + "/run_exit.json", "w").write(json.dumps({"pid": os.getpid(), "code": 0}))\n')
    assert keepalive.keep_alive(run_dir, minutes=1, interval=0.2, wrap=wrap, docker=lambda: "", say=lambda _: None) == 0
    assert (run_dir / "control" / "argv.txt").exists(), "relaunched"


def test_sigterm_in_this_boot_still_counts_as_stopped_on_purpose(tmp_path):
    run_dir = _died_run(tmp_path)
    _pid_record(run_dir, 2 ** 22 + 7)
    (run_dir / "control" / keepalive.EXIT).write_text(
        json.dumps({"pid": 2 ** 22 + 7, "code": 143, "boot": keepalive.boot_id()}))
    assert keepalive.status(run_dir) == ("exited", 143)


def test_a_pause_holds_across_a_restart_until_the_run_is_started_again(tmp_path):
    run_dir = _died_run(tmp_path)
    keepalive.pause(run_dir)
    (run_dir / "control" / keepalive.EXIT).write_text(
        json.dumps({"pid": 2 ** 22 + 7, "code": 143, "boot": "before-the-restart"}))
    called = []
    assert keepalive.keep_alive(run_dir, minutes=1, interval=0.1, docker=lambda: called.append(1) or "",
                                say=lambda _: None) == 143
    assert called == [], "a paused run isn't touched"
    keepalive.record_launch(run_dir, ["run", "--run-dir", str(run_dir)])
    assert not (run_dir / "control" / keepalive.PAUSED).exists(), "starting the run ends the pause"


def test_pause_stops_a_running_run(tmp_path):
    fake = subprocess.Popen([sys.executable, "-c", "import time; time.sleep(60)", "portwright.cli", "run"])
    try:
        _pid_record(tmp_path, fake.pid)
        assert "sent SIGTERM" in keepalive.pause(tmp_path)
        assert fake.wait(timeout=10) != 0
    finally:
        fake.kill()
    assert keepalive.status(tmp_path) == ("paused", None)


def test_status_is_a_short_report_for_a_check_in(tmp_path):
    """#124: check-ins read long logs, which was most of what supervising a run cost."""
    run_dir = _died_run(tmp_path)
    control = run_dir / "control"
    control.joinpath("run.json").write_text(json.dumps({
        "phases_done": ["intake", "checks"], "stopped": None, "sessions": 12,
        "usage": {"porter": {"estimated_api_cost_usd": 3.5}, "debugger": {"estimated_api_cost_usd": 1.25}},
    }))
    control.joinpath("held.md").write_text("- [final_parity] f: a different result\n")
    control.joinpath("progress.log").write_text("".join(f"12:00:0{i} line {i}\n" for i in range(9)) + "12:01:00 token sk-ant-abc123\n")
    report = keepalive.summary(run_dir, ["intake", "checks", "design", "port"], lines=3)
    lines = report.splitlines()
    assert lines[0] == "run: died" and lines[1] == "phase: design"
    assert lines[2] == "sessions: 12, ~$4.75 API-equivalent"
    assert "held for a person: 1" in report
    assert "line 8" in report and "line 5" not in report and "sk-ant-" not in report


def test_a_second_run_in_the_same_directory_refuses_and_touches_nothing(tmp_path):
    """A hand relaunch and keepalive's relaunch raced; the loser overwrote run.pid (#243)."""
    import subprocess
    import sys
    import textwrap
    from portwright import keepalive

    run_dir = tmp_path / "run"
    holder = subprocess.Popen([sys.executable, "-c", textwrap.dedent(f"""
        import sys, time
        from pathlib import Path
        from portwright import keepalive
        keepalive.record_launch(Path({str(run_dir)!r}), ["run"])
        print("held", flush=True)
        time.sleep(30)
    """)], stdout=subprocess.PIPE, text=True)
    try:
        assert holder.stdout.readline().strip() == "held"
        before = (run_dir / "control" / keepalive.PID).read_text()
        with pytest.raises(keepalive.AlreadyRunning):
            keepalive.record_launch(run_dir, ["run"])
        assert (run_dir / "control" / keepalive.PID).read_text() == before
        assert not (run_dir / "control" / keepalive.EXIT).exists()
    finally:
        holder.kill()
        holder.wait()
    # The lock goes with the process, so a relaunch after a kill or restart works.
    keepalive.record_launch(run_dir, ["run"])
    assert f'"pid": {__import__("os").getpid()}' in (run_dir / "control" / keepalive.PID).read_text()
