"""Bring a run back after its container restarts, without a session watching (#116).

Cloud containers restart when the session that owns them goes quiet. Each restart
killed the harness and its Docker daemon, and the run stayed dead until the session's
next check-in: dateutil's container restarted five times in one night, and Markdown's
run sat dead for hours. Sessions that checked every 20 minutes paid for it in usage.

``portwright.cli run`` now records how it was started, which process and boot it runs
in, and an exit record whenever it ends on purpose: finished, stopped for a decision,
paused at a usage limit, or stopped by SIGTERM. ``portwright.cli keepalive`` watches
that. A run that vanished without an exit record (a restart, an OOM kill) is relaunched
with the same command after Docker is started again; a run that ended on purpose is
left alone, so a person's pause is never undone. Run as a session's background task,
keepalive also keeps the session busy, which is what kept containers from restarting.
"""

from __future__ import annotations

import fcntl
import json
import os
import shlex
import shutil
import signal
import subprocess
import sys
import time
from pathlib import Path

LAUNCH = "launch.json"
PID = "run.pid"
EXIT = "run_exit.json"
PAUSED = "paused.json"
# The exit code of a run stopped by SIGTERM (cli turns it into sys.exit(143)).
SIGTERM_EXIT = 143
# A relaunch that dies this fast, again and again, isn't a restart to recover from.
QUICK_DEATH_SECONDS = 120
MAX_QUICK_DEATHS = 3


def boot_id() -> str:
    try:
        return Path("/proc/sys/kernel/random/boot_id").read_text().strip()
    except OSError:
        return ""


def _control(run_dir: Path) -> Path:
    return Path(run_dir).resolve() / "control"


LOCK = "run.lock"
# Held open for the life of the process that holds the run's lock.
_held_locks: dict[Path, object] = {}


class AlreadyRunning(Exception):
    """Another ``run`` process holds this run directory."""


def claim(run_dir: Path) -> None:
    """Take the run directory's lock for the life of this process, or raise AlreadyRunning.

    A relaunch by hand and keepalive's own relaunch after a restart started two runs in
    one directory at once (#243). The second found the first's task claimed, stopped,
    and overwrote run.pid and run_exit.json on the way out, so status and keepalive
    read the live run as having ended on purpose. The lock is the operating system's,
    so it goes away with the process, even after a kill or a restart.
    """
    control = _control(run_dir)
    control.mkdir(parents=True, exist_ok=True)
    if control in _held_locks:
        return
    stream = open(control / LOCK, "a")
    try:
        fcntl.flock(stream, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        stream.close()
        raise AlreadyRunning(f"another run already holds {control / LOCK}") from None
    _held_locks[control] = stream


def record_launch(run_dir: Path, argv: list[str]) -> None:
    """Called by ``run``: how to start this run again, and that this process is it.

    Raises AlreadyRunning, touching nothing, if another run holds the directory.
    """
    claim(run_dir)
    control = _control(run_dir)
    # --redo is a one-time request: relaunching with it would redo the phase again.
    args, skip = [], False
    for arg in argv:
        if skip:
            skip = False
            continue
        if arg == "--redo":
            skip = True
            continue
        if arg.startswith("--redo="):
            continue
        args.append(arg)
    (control / LAUNCH).write_text(json.dumps({"python": sys.executable, "args": args, "cwd": os.getcwd()}, indent=1))
    (control / PID).write_text(json.dumps({"pid": os.getpid(), "boot": boot_id(), "started": time.time()}))
    (control / EXIT).unlink(missing_ok=True)
    (control / PAUSED).unlink(missing_ok=True)  # starting a run is the end of any pause


def record_exit(run_dir: Path, code: int) -> None:
    """Called by ``run`` whenever it ends on purpose, so keepalive leaves it alone."""
    control = _control(run_dir)
    control.mkdir(parents=True, exist_ok=True)
    (control / EXIT).write_text(json.dumps({"code": code, "pid": os.getpid(), "boot": boot_id(), "at": time.time()}))


def pause(run_dir: Path) -> str:
    """Pause a run so that keepalive never relaunches it, even after a restart (#123).

    A container shutting down sends the run SIGTERM too, so SIGTERM alone can't mean a
    person paused it. This records the pause first, then sends SIGTERM.
    """
    control = _control(run_dir)
    control.mkdir(parents=True, exist_ok=True)
    state, _ = status(run_dir)  # before the marker, which makes every run read as paused
    (control / PAUSED).write_text(json.dumps({"at": time.time()}))
    if state != "running":
        return f"marked paused; the run wasn't running ({state})"
    pid = int(json.loads((control / PID).read_text())["pid"])
    os.kill(pid, signal.SIGTERM)
    return f"marked paused and sent SIGTERM to pid {pid}"


def _alive(pid: int) -> bool:
    try:
        cmdline = Path(f"/proc/{pid}/cmdline").read_bytes().replace(b"\0", b" ").decode(errors="replace")
    except OSError:
        return False
    return "portwright.cli" in cmdline and " run" in cmdline


def status(run_dir: Path) -> tuple[str, int | None]:
    """("running", None), ("exited", code), ("paused", None), ("died", None) or ("never", None).

    A run SIGTERM stopped in an earlier boot died with its container, as a graceful
    shutdown stops everything with SIGTERM; one stopped in this boot was stopped by
    someone. A pause recorded by ``pause`` holds whatever the boot (#123).
    """
    control = _control(run_dir)
    if (control / PAUSED).exists():
        return "paused", None
    try:
        record = json.loads((control / PID).read_text())
    except (OSError, ValueError):
        return "never", None
    try:
        ended = json.loads((control / EXIT).read_text())
    except (OSError, ValueError):
        ended = None
    if ended and ended.get("pid") == record.get("pid"):
        shut_down = ended.get("code") == SIGTERM_EXIT and ended.get("boot") not in (None, boot_id())
        if not shut_down:
            return "exited", ended.get("code")
    if record.get("boot") == boot_id() and _alive(int(record.get("pid", -1))):
        return "running", None
    return "died", None


def ensure_docker() -> str:
    """Start the Docker daemon if it isn't running. Returns what happened."""
    if subprocess.run(["docker", "info"], capture_output=True).returncode == 0:
        return "docker was running"
    starter = os.environ.get("PORTWRIGHT_START_DOCKER") or shutil.which("portwright-start-docker")
    if not starter:
        return "docker isn't running and there's no portwright-start-docker to start it"
    done = subprocess.run(shlex.split(starter), capture_output=True, text=True)
    return "started docker" if done.returncode == 0 else f"couldn't start docker: {(done.stderr or done.stdout)[-300:]}"


def relaunch(run_dir: Path, wrap: list[str]) -> int:
    """Start the run again, detached, with the command it was started with."""
    launch = json.loads((_control(run_dir) / LAUNCH).read_text())
    log = Path(run_dir).resolve() / "build" / "keepalive-run.log"
    log.parent.mkdir(parents=True, exist_ok=True)
    with log.open("a") as out:
        out.write(f"--- relaunched by keepalive at {time.strftime('%Y-%m-%dT%H:%M:%SZ', time.gmtime())}\n")
        out.flush()
        process = subprocess.Popen(
            [*wrap, launch["python"], "-m", "portwright.cli", *launch["args"]], cwd=launch["cwd"],
            stdin=subprocess.DEVNULL, stdout=out, stderr=subprocess.STDOUT, start_new_session=True,
        )
    return process.pid


def keep_alive(run_dir: Path, *, minutes: float = 110, interval: float = 60, wrap: list[str] = (),
               docker=ensure_docker, say=print) -> int:
    """Watch the run for ``minutes``, relaunching it if it dies without ending on purpose.

    Returns 0 while the run is still going when time is up, the run's own exit code once
    it ends on purpose, 5 if relaunches keep dying at once, and 6 if there is no run.
    """
    deadline = time.time() + minutes * 60 if minutes > 0 else float("inf")  # 0: no time limit
    quick_deaths, relaunched_at = 0, None
    while True:
        state, code = status(run_dir)
        if state == "exited":
            say(f"the run ended on purpose (exit {code}); not relaunching")
            return code if isinstance(code, int) else 0
        if state == "paused":
            say("the run was paused with portwright.cli pause; not relaunching")
            return SIGTERM_EXIT
        if state == "never":
            say("this run dir has no recorded launch; start it with portwright.cli run first")
            return 6
        if state == "died":
            if relaunched_at is not None and time.time() - relaunched_at < QUICK_DEATH_SECONDS:
                quick_deaths += 1
                if quick_deaths >= MAX_QUICK_DEATHS:
                    say(f"the run died {quick_deaths} times within {QUICK_DEATH_SECONDS}s of a relaunch; "
                        f"giving up, see {Path(run_dir) / 'build' / 'keepalive-run.log'}")
                    return 5
            say(f"the run died without ending on purpose; {docker()}")
            pid = relaunch(run_dir, list(wrap))
            relaunched_at = time.time()
            say(f"relaunched as pid {pid}")
            # Give it time to record its own launch before judging it again.
            time.sleep(min(interval, 15))
        if time.time() >= deadline:
            say("the run is still going; run keepalive again to keep watching")
            return 0
        time.sleep(interval)


def summary(run_dir: Path, phases: list[str], *, lines: int = 6) -> str:
    """A short report on a run for a check-in, instead of reading its logs (#124).

    Supervising sessions read long logs at every check-in, and that reading was most of
    what supervising a run cost. This is what a check-in needs: whether the run is
    alive, where it is, what it last did and what waits for a person.
    """
    import re

    control = _control(run_dir)
    try:
        state = json.loads((control / "run.json").read_text())
    except (OSError, ValueError):
        return f"{run_dir}: no run state"
    alive, code = status(run_dir)
    done = state.get("phases_done", [])
    current = next((phase for phase in phases if phase not in done), "finished")
    cost = sum(role.get("estimated_api_cost_usd", 0) for role in state.get("usage", {}).values())
    report = [
        f"run: {alive}" + (f" (exit {code})" if code is not None else ""),
        f"phase: {current}" + (f"; stopped: {str(state['stopped'])[:300]}" if state.get("stopped") else ""),
        f"sessions: {state.get('sessions', 0)}, ~${cost:.2f} API-equivalent",
    ]
    held = control / "held.md"
    if held.exists() and held.read_text(encoding="utf-8").strip():
        report.append(f"held for a person: {len(held.read_text(encoding='utf-8').strip().splitlines())}")
    log = control / "progress.log"
    if log.exists():
        tail = log.read_text(encoding="utf-8", errors="replace").splitlines()[-lines:]
        report += ["last:"] + [re.sub(r"sk-ant-[A-Za-z0-9_-]+", "[redacted]", line)[:240] for line in tail]
    return "\n".join(report)
