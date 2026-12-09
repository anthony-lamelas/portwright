"""Command line for running ports and recording the decisions only a person can make."""

from __future__ import annotations

import argparse
import dataclasses
import json
import os
import shlex
import signal
import sys
import time
from pathlib import Path

from portwright import isolation, resources
from portwright.agents import DockerClaude, LimitReached
from portwright.auth import SUBSCRIPTION, Auth, AuthError
from portwright.orchestrator import Config, Porter
from portwright.sandbox import AllowlistProxy
from portwright.state import JsonStore
from portwright.toolchain import image_available, python_mismatch

LOGIN_RETRY_SECONDS = 30
LIMIT_WAIT_SECONDS = 15 * 60


def _config_path(run_dir: Path) -> Path:
    return run_dir / "control" / "config.json"


def _load_or_create_config(options) -> Config:
    run_dir = Path(options.run_dir).resolve()
    path = _config_path(run_dir)
    if path.exists():
        data = json.loads(path.read_text())
        data["source"], data["run_dir"] = Path(data["source"]), Path(data["run_dir"])
        config = Config(**data)
        # Crates are copied in and frozen when the port is scaffolded. Adding them later
        # would change frozen files under work that already merged, so say so rather
        # than silently running without them.
        wanted = {name: str(Path(path).resolve()) for name, path in (item.split("=", 1) for item in options.vendor or [])}
        if wanted and wanted != config.vendor:
            sys.exit(
                f"This run was started with --vendor {config.vendor or 'nothing'}; vendored crates can only be "
                f"chosen when a run starts. Use a new --run-dir to vendor {wanted}."
            )
    else:
        for name in ("lib", "module", "source", "package", "tests", "url"):
            if getattr(options, name, None) is None:
                sys.exit(f"--{name} is required for a new run")
        config = Config(
            lib=options.lib, module=options.module, source=Path(options.source).resolve(),
            package_path=options.package, tests_path=options.tests, url=options.url, run_dir=run_dir,
            canaries_path=options.canaries, reference_note=options.reference_note or "",
            vendor=dict(item.split("=", 1) for item in options.vendor or []),
            strict_bindings=options.strict_bindings,
            domain_review=getattr(options, "domain_review", False),
            default_rulings=not getattr(options, "no_default_rulings", False),
            dependents=getattr(options, "dependents", None) or "",
            also_python=list(getattr(options, "also_python", None) or []),
            strict_pyo3=bool(options.strict_bindings),
            seed_crates={name: str(Path(path).resolve()) for name, path in (item.split("=", 1) for item in options.seed or [])},
        )
        config.vendor = {name: str(Path(path).resolve()) for name, path in config.vendor.items()}
    if options.max_agents:
        config.max_agents = options.max_agents
    if options.strict_bindings:  # can be turned on for a run already started, never off
        config.strict_bindings = True
    if getattr(options, "domain_review", False):  # takes effect at the next checks phase, or --redo checks
        config.domain_review = True
    if options.model:
        config.model = options.model
    if getattr(options, "ask_a_person", False):  # can be turned on for a run already started
        config.arbitrations = 0
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(dataclasses.asdict(config), indent=1, default=str))
    return config


ROOT_REFUSAL = (
    "Portwright can't run as root: agent containers run as your user, and Claude Code refuses "
    "to skip permission prompts as root, so every agent session would fail at once. Run it as "
    "a non-root user in the docker group."
)


def command_run(options) -> int:
    """Run, recording how it started and how it ended, for ``keepalive`` (#116).

    Ending on purpose (finished, stopped, paused, SIGTERM, refusing to start) leaves an
    exit record, so keepalive won't relaunch it. A run that vanishes, as in a container
    restart, or crashes, as when Docker dies under it, leaves none and is relaunched.
    """
    if os.getuid() == 0:
        sys.exit(ROOT_REFUSAL)
    from portwright import keepalive

    keepalive.record_launch(Path(options.run_dir), getattr(options, "argv", None) or sys.argv[1:])
    try:
        code = _command_run(options)
    except SystemExit as stop:
        keepalive.record_exit(Path(options.run_dir), stop.code if isinstance(stop.code, int) else 1)
        raise
    except KeyboardInterrupt:
        keepalive.record_exit(Path(options.run_dir), 130)
        raise
    keepalive.record_exit(Path(options.run_dir), code)
    return code


def _command_run(options) -> int:
    auth = Auth(options.auth)
    try:
        auth.check_environment()
    except AuthError as error:
        sys.exit(str(error))
    if not image_available():
        sys.exit("The toolchain image isn't built. Run: docker build --network host -t portwright-toolchain:dev -f docker/toolchain.Dockerfile docker")
    # Contained gates run the original on the image's Python, the same one agents
    # preview with, so the host's version only matters when gates run on the host.
    mismatch = python_mismatch() if not isolation.enabled() else None
    if mismatch:
        sys.exit(mismatch)
    config = _load_or_create_config(options)
    socket_path = Path(config.run_dir) / "build" / "proxy" / "p.sock"
    proxy = AllowlistProxy(socket_path)
    proxy.start()
    backend = DockerClaude(
        socket_path, auth, cargo_cache=Path(config.run_dir) / "build" / "cargo-registry",
        run_label=str(Path(config.run_dir).resolve()), max_agents=config.max_agents,
    )
    sessions = Path(config.run_dir) / "sessions"
    leftover = backend.stop_leftovers(sessions)
    if leftover:
        print(f"Stopped {leftover} agent containers left by an earlier run.", flush=True)
    # Every agent and gate container watches this file and ends itself once it stops
    # changing, so even SIGKILL can't leave containers running for long.
    heartbeat = resources.fresh_heartbeat(Path(config.run_dir) / "build" / "heartbeat")
    heartbeat.start()
    # Turn SIGTERM into an exit so the cleanup below runs. SIGKILL can't be caught;
    # the heartbeat, the containers' own time limit and the startup cleanup cover that case.
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(143))
    deadline = time.time() + options.max_wait_hours * 3600
    if options.redo:
        Porter(config, backend).redo_from(options.redo)
    try:
        while True:
            try:
                state = Porter(config, backend).run()
                break
            except resources.LowDiskSpace as low:
                # Waiting won't free disk space; a person has to.
                print(f"Paused: {low}")
                return 4
            except LimitReached as limit:
                if not options.wait or time.time() > deadline:
                    print(f"Paused at a usage limit: {limit}\nRun the same command again to resume.")
                    return 3
                # A revoked login usually means the host's own Claude Code just rotated its
                # token, so a fresh one is already on disk. A real usage limit needs a long wait.
                wait = LOGIN_RETRY_SECONDS if "login needs renewing" in str(limit) else LIMIT_WAIT_SECONDS
                print(f"Paused ({str(limit)[:200]}). Retrying in {wait} seconds.", flush=True)
                time.sleep(wait)
    finally:
        backend.stop_leftovers(sessions)
        heartbeat.stop()
        proxy.stop()
    report = json.loads((Path(config.run_dir) / "control" / "report.json").read_text())
    print(f"Result: {report['result']}")
    for reason in report["reasons"]:
        print(f"  - {reason}")
    print(f"Report: {Path(config.run_dir) / 'port' / 'CONFORMANCE.md'}")
    return 0 if not state["stopped"] else 2


def _reopen_stopped(store: JsonStore) -> None:
    """A person's answer lifts the run's stop, so a plain resume retries the stopped phase.

    The phase that stopped was never marked done, so it runs again; the report that
    recorded the stop is marked undone so it's written again at the end.
    """
    def reopen(data):
        if data.get("stopped"):
            data["stopped"] = None
            data["phases_done"] = [phase for phase in data.get("phases_done", []) if phase != "report"]
    store.update(reopen)


def command_approve(options) -> int:
    """Only this command can accept a behavior difference or a new crate."""
    store = JsonStore(Path(options.run_dir).resolve() / "control" / "run.json")
    if options.domain:
        # The domain review's gaps are accepted as they are; later phases may meet them.
        store.update(lambda data: data.update(domain_review_accepted=True))
        print("Accepted the domain review's findings. Run again with --redo checks.")
        return 0
    if options.value is None:
        sys.exit("approve needs a difference signature, --crate NAME, --python-import MODULE, or --domain")
    if options.crate and options.python_import:
        sys.exit("approve takes --crate or --python-import, not both")
    key = "approved_crates" if options.crate else "approved_imports" if options.python_import else "approved_differences"
    if options.remove:
        # One signature covers every difference first seen at its path (open item AC), so
        # a person may find an approval broader than they meant and take it back.
        if options.value not in store.read().get(key, []):
            sys.exit(f"{options.value!r} isn't approved")
        tag = f"crate {options.value}" if options.crate else options.value  # as the arbiter recorded it (#102)
        store.update(lambda data: data.update({key: [v for v in data[key] if v != options.value],
                                               "arbiter_approved": [v for v in data.get("arbiter_approved", []) if v != tag]}))
        print(f"Withdrew {options.value}. Run again with --redo final_review, so a fix round meets "
              "any difference it was hiding and the report is written again.")
        return 0
    store.update(lambda data: data.setdefault(key, []).append(options.value))
    _reopen_stopped(store)
    print(f"Approved {options.value}")
    return 0


def command_decide(options) -> int:
    """Record a person's ruling. Every later agent session gets it in its prompt."""
    path = Path(options.run_dir).resolve() / "control" / "human_decisions.md"
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("a", encoding="utf-8") as handle:
        handle.write(f"- {options.text.strip()}\n")
    run_json = path.parent / "run.json"
    if run_json.exists():
        _reopen_stopped(JsonStore(run_json))
    for task_id in options.reopen or ():
        _reopen_task(path.parent, task_id)
    print(f"Recorded in {path}")
    return 0


def command_reopen(options) -> int:
    """Put a blocked task back in the queue, after a harness fix removed what blocked it (#401).

    A task blocked after its last attempt stayed blocked: approve and grant reopen only
    the tasks their answer covers, so a run stopped by a harness bug couldn't resume
    after the fix. The task's last work is gated again before any session is paid for
    (``Porter._regate_after_ruling``), and it gets ``--attempts`` more if that fails.
    """
    run_dir = Path(options.run_dir).resolve()
    board = JsonStore(run_dir / "control" / "board.json")
    config = json.loads((run_dir / "control" / "config.json").read_text())
    reopened = []

    def reopen(data):
        for name in options.tasks:
            task = data.get("tasks", {}).get(name)
            if task is None or task["status"] != "blocked":
                continue
            task["status"] = "pending"
            task["claim"] = None
            task["attempts"] = min(task["attempts"], max(0, config["max_attempts"] - options.attempts))
            task["gate_basis"] = "reopened"  # differs from any real basis, so the last work is gated again
            reopened.append(name)
    board.update(reopen)
    for name in sorted(set(options.tasks) - set(reopened)):
        print(f"Not blocked, nothing to do: {name}")
    if reopened:
        decisions = run_dir / "control" / "human_decisions.md"
        with decisions.open("a", encoding="utf-8") as handle:
            handle.write(f"- Reopened {', '.join(reopened)}. {options.reason.strip()}\n")
        _reopen_stopped(JsonStore(run_dir / "control" / "run.json"))
        print(f"Reopened {', '.join(reopened)}")
    return 0
def _reopen_task(control: Path, task_id: str) -> None:
    """Put a blocked task back in the queue after a ruling that answers why it stopped (#220).

    Its requests to change frozen code are answered by the ruling, so they no longer
    count toward blocking it again; its attempts start over.
    """
    board = JsonStore(control / "board.json")
    found = []

    def reopen(data):
        task = data.get("tasks", {}).get(task_id)
        if task is None:
            return
        found.append(task["status"])
        if task["status"] == "blocked":
            task["status"] = "pending"
            task["claim"] = None
            task["attempts"] = 0
    board.update(reopen)
    if not found:
        sys.exit(f"no task {task_id!r} on the board")
    requests = control / "requests"
    for request in requests.glob(f"done-{task_id}-a*.json") if requests.is_dir() else ():
        request.rename(requests / ("ruled-" + request.name[len("done-"):]))
    print(f"Reopened task {task_id}" if found[0] == "blocked" else f"Task {task_id} is {found[0]}, not blocked; left as it is")


def command_grant(options) -> int:
    """Let agents change frozen shared files, as a person's answer to a shared_change request.

    The files stop being frozen for the rest of the run. Every change to them still has
    to pass every gate, for every API.
    """
    run_dir = Path(options.run_dir).resolve()
    store = JsonStore(run_dir / "control" / "run.json")
    granted = []

    def unfreeze(data):
        for key in list(data.get("shared", {})):
            if key in options.paths:
                del data["shared"][key]
                granted.append(key)
    store.update(unfreeze)
    missing = sorted(set(options.paths) - set(granted))
    if missing:
        print(f"Not frozen, nothing to do: {', '.join(missing)}")
    if granted:
        # Requests now answered no longer count toward blocking a task (#19), and tasks
        # blocked while waiting for this answer go back in the queue.
        requests = run_dir / "control" / "requests"
        for path in requests.glob("done-*.json") if requests.is_dir() else ():
            path.rename(requests / ("granted-" + path.name[len("done-"):]))
        board = JsonStore(run_dir / "control" / "board.json")

        def reopen(data):
            for task in data.get("tasks", {}).values():
                if task["status"] == "blocked" and "frozen shared code" in task.get("failure", ""):
                    task["status"] = "pending"
                    task["claim"] = None
        board.update(reopen)
        decisions = run_dir / "control" / "human_decisions.md"
        with decisions.open("a", encoding="utf-8") as handle:
            handle.write(f"- Granted: you may now change {', '.join(granted)}. {options.reason.strip()}\n")
        _reopen_stopped(store)
        print(f"Unfroze {', '.join(granted)}")
    return 0


def command_retry(options) -> int:
    """Give a blocked task more attempts, as a person's answer after a harness fix (#300).

    A task blocks after its attempts run out. When a harness bug, not the port, used
    them up (sqlparse's lexer spent four on #111), there was no way back but editing
    the board. The task keeps its workspace and attempt count, so the next session
    builds on the last attempt in the same role, and the run's stop is lifted.
    """
    run_dir = Path(options.run_dir).resolve()
    board = JsonStore(run_dir / "control" / "board.json")
    found = {}

    def reopen(data):
        task = data.get("tasks", {}).get(options.task)
        if task is None or task["status"] != "blocked":
            found["status"] = None if task is None else task["status"]
            return
        task["status"] = "pending"
        task["claim"] = None
        task["extra_attempts"] = task.get("extra_attempts", 0) + options.attempts
        found["status"] = "reopened"
    board.update(reopen)
    if found["status"] != "reopened":
        print(f"Task {options.task} is {found['status'] or 'unknown'}, not blocked; nothing to do")
        return 1
    decisions = run_dir / "control" / "human_decisions.md"
    decisions.parent.mkdir(parents=True, exist_ok=True)
    with decisions.open("a", encoding="utf-8") as handle:
        handle.write(f"- Task {options.task} was given {options.attempts} more attempts. {options.reason.strip()}\n")
    _reopen_stopped(JsonStore(run_dir / "control" / "run.json"))
    print(f"Reopened {options.task} with {options.attempts} more attempts")
    return 0


def command_keepalive(options) -> int:
    """Watch a run and bring it back after a container restart (#116)."""
    from portwright import keepalive

    return keepalive.keep_alive(Path(options.run_dir), minutes=options.minutes, interval=options.interval,
                                wrap=shlex.split(options.wrap or ""), say=lambda text: print(text, flush=True))


def command_status(options) -> int:
    """A short report on a run, for a check-in (#124)."""
    from portwright import keepalive
    from portwright.orchestrator import PHASES

    print(keepalive.summary(Path(options.run_dir), PHASES, lines=options.lines))
    return 0


def command_pause(options) -> int:
    """Stop a run so that keepalive leaves it stopped, even across a restart (#123)."""
    from portwright import keepalive

    print(keepalive.pause(Path(options.run_dir)))
    return 0


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(prog="portwright", description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    run = commands.add_parser("run", help="start or resume a port")
    run.add_argument("--run-dir", required=True)
    run.add_argument("--lib")
    run.add_argument("--module")
    run.add_argument("--source", help="a local clone of the library")
    run.add_argument("--package", help="package path inside the clone")
    run.add_argument("--tests", help="tests path inside the clone")
    run.add_argument("--url")
    run.add_argument("--auth", default=SUBSCRIPTION, choices=["subscription", "api_key"])
    run.add_argument("--redo", metavar="PHASE", help="run PHASE and every later phase again, e.g. after a harness fix")
    run.add_argument("--canaries", help="hand-written planted bugs inside the clone, kept from agents")
    run.add_argument("--reference-note", help="what the original really is, for the report")
    run.add_argument("--vendor", action="append", metavar="NAME=CRATE_DIR",
                     help="a finished crate the port may use, copied in and frozen (repeatable)")
    run.add_argument("--seed", action="append", metavar="NAME=DIR",
                     help="earlier code agents may start from, copied to seed/NAME, not frozen (repeatable)")
    run.add_argument("--strict-bindings", action="store_true",
                     help="for ports of Python's built-ins: the PyO3 layer can't call into Python")
    run.add_argument("--domain-review", action="store_true",
                     help="before the checks, have a reviewer list inputs that reach behavior outside the library's own code (always on with --strict-bindings)")
    run.add_argument("--no-default-rulings", action="store_true",
                     help="start a run without portwright/default_rulings.md in agents' prompts")
    run.add_argument("--dependents", metavar="LIB",
                     help="at the end, run the real projects in tools/dependents/LIB.json against a drop-in wheel "
                          "of the port, as the drop_in gate (their tests run on the host, unsandboxed)")
    run.add_argument("--also-python", action="append", metavar="VERSION",
                     help="at the end, also compare on this Python version, such as 3.13 (repeatable; the image has 3.11 and 3.13)")
    run.add_argument("--ask-a-person", action="store_true",
                     help="stop for a person where the arbiter would otherwise decide (the domain review, "
                          "frozen files, crates, differences when fix rounds run out)")
    run.add_argument("--max-agents", type=int)
    run.add_argument("--model")
    run.add_argument("--wait", action="store_true", help="wait out usage limits instead of pausing")
    run.add_argument("--max-wait-hours", type=float, default=72)
    run.set_defaults(handler=command_run)
    approve = commands.add_parser("approve", help="approve a difference signature or a crate")
    approve.add_argument("--run-dir", required=True)
    approve.add_argument("--crate", action="store_true")
    approve.add_argument("--python-import", action="store_true",
                         help="let the bindings import this Python module, for a library whose public API is built on it")
    approve.add_argument("--domain", action="store_true", help="accept the shim domain review's findings")
    approve.add_argument("--remove", action="store_true", help="withdraw an approved difference (or, with --crate, crate)")
    approve.add_argument("value", nargs="?")
    approve.set_defaults(handler=command_approve)
    decide = commands.add_parser("decide", help="record a ruling every later agent session must follow")
    decide.add_argument("--run-dir", required=True)
    decide.add_argument("text")
    decide.add_argument("--reopen", action="append", metavar="TASK",
                        help="put this blocked task back in the queue, as the ruling answers why it stopped (repeatable)")
    decide.set_defaults(handler=command_decide)
    grant = commands.add_parser("grant", help="unfreeze shared files in answer to a shared_change request")
    grant.add_argument("--run-dir", required=True)
    grant.add_argument("--reason", required=True, help="what the change is for; agents see it")
    grant.add_argument("paths", nargs="+", help="frozen paths, as listed in control/run.json")
    grant.set_defaults(handler=command_grant)
    reopen = commands.add_parser("reopen", help="put blocked tasks back in the queue after a harness fix")
    reopen.add_argument("--run-dir", required=True)
    reopen.add_argument("--reason", required=True, help="what was fixed; agents see it")
    reopen.add_argument("--attempts", type=int, default=1, help="attempts it gets if its last work still fails (default 1)")
    reopen.add_argument("tasks", nargs="+")
    reopen.set_defaults(handler=command_reopen)
    retry = commands.add_parser("retry", help="give a blocked task more attempts, e.g. after a harness fix")
    retry.add_argument("--run-dir", required=True)
    retry.add_argument("--task", required=True)
    retry.add_argument("--attempts", type=int, default=3)
    retry.add_argument("--reason", required=True, help="why the task gets more attempts; agents see it")
    retry.set_defaults(handler=command_retry)
    keep = commands.add_parser("keepalive", help="relaunch a run that died in a container restart, for up to --minutes")
    keep.add_argument("--run-dir", required=True)
    keep.add_argument("--minutes", type=float, default=110,
                      help="how long to watch (default 110, under a cloud session's 2-hour background limit; 0 watches until the run ends)")
    keep.add_argument("--interval", type=float, default=60, help="seconds between checks")
    keep.add_argument("--wrap", help="command to run the relaunch through, such as as-porter (run keepalive as root then)")
    keep.set_defaults(handler=command_keepalive)
    report = commands.add_parser("status", help="a short report on a run: alive, phase, cost, held items, last log lines")
    report.add_argument("--run-dir", required=True)
    report.add_argument("--lines", type=int, default=6)
    report.set_defaults(handler=command_status)
    pause = commands.add_parser("pause", help="stop a run so keepalive won't relaunch it, even after a restart")
    pause.add_argument("--run-dir", required=True)
    pause.set_defaults(handler=command_pause)
    options = parser.parse_args(argv)
    options.argv = list(argv) if argv is not None else sys.argv[1:]
    return options.handler(options)


if __name__ == "__main__":
    raise SystemExit(main())
