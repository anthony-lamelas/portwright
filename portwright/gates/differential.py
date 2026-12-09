"""Runs check files against two versions of a library and judges the result."""

from __future__ import annotations

import json
import os
import subprocess
import sys
from dataclasses import dataclass, field
from pathlib import Path

from portwright import isolation
from portwright.gates import GateResult

REPO_ROOT = Path(__file__).resolve().parents[2]
# An API counts as tested only if the reference returned normally on at least this
# share of calls. A low bar still catches checks that only ever reach an error.
MIN_RETURN_RATIO = 0.10
PYTEST_EXIT_TESTS_FAILED = 1
PYTEST_EXIT_OK = 0


@dataclass
class CheckRun:
    """Raw results from one pytest run of the check files."""

    exit_status: int
    stats: dict = field(default_factory=dict)
    divergences: dict = field(default_factory=dict)
    failures: list = field(default_factory=list)
    output: str = ""
    samples: list = field(default_factory=list)  # matched calls, for plain_replay


def _mentions(text: str, apis: set[str]) -> bool:
    """Whether source text names one of ``apis`` in a string, the way checks call APIs.

    Checks name an API as a string (``same("util.get_int_opt", ...)``), sometimes
    built from a prefix (``"lexers.data.YamlLexer." + name``), so the owner's
    prefix counts too.
    """
    for api in apis:
        names = [api]
        if "." in api:
            names.append(api.rsplit(".", 1)[0] + ".")
        for name in names:
            if f'"{name}' in text or f"'{name}" in text:
                return True
    return False


def select_checks(checks_dir: str | Path, apis) -> list[str] | None:
    """The check tests that name one of ``apis``, as pytest node ids (#109).

    While other tasks' modules are still stubs, running every check makes the
    calls that import them fail slowly, and the whole run can time out, failing a
    task whose own APIs are fine. A file whose module-level code names an API (a
    table of names its tests sample from) is selected whole. None means no test
    names any of them, so the caller runs everything.
    """
    import ast

    checks_dir = Path(checks_dir).resolve()
    apis = set(apis)
    selected = []
    for path in sorted(checks_dir.glob("test_*.py")):
        text = path.read_text(encoding="utf-8")
        if not _mentions(text, apis):
            continue
        try:
            tree = ast.parse(text)
        except SyntaxError:
            selected.append(str(path))
            continue
        tests, whole = [], False
        for node in tree.body:
            segment = ast.get_source_segment(text, node) or ""
            if not _mentions(segment, apis):
                continue
            is_test = (isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)) and node.name.startswith("test")) or (
                isinstance(node, ast.ClassDef) and node.name.startswith("Test"))
            if is_test:
                tests.append(f"{path}::{node.name}")
            else:
                whole = True
                break
        selected.extend([str(path)] if whole else tests)
    return selected or None


def run_checks(
    checks_dir: str | Path,
    reference: dict,
    candidate: dict,
    *,
    seed: int = 0,
    max_examples: int = 200,
    timeout: float = 10.0,
    stop_at_first: bool = False,
    run_timeout: float = 1800.0,
    approved: list[str] | tuple = (),
    writable=(),
    python_version: str | None = None,
    targets: list[str] | None = None,
) -> CheckRun:
    """Run the check files in a separate process and collect their results.

    ``targets`` limits the run to these pytest node ids inside ``checks_dir``.

    The checks, and both versions they compare, run inside the toolchain image
    (see ``portwright.isolation``). ``writable`` lists folders they may write to,
    such as where coverage data goes.
    """
    checks_dir = Path(checks_dir).resolve()
    reference = {**reference, "path": str(Path(reference["path"]).resolve())}
    candidate = {**candidate, "path": str(Path(candidate["path"]).resolve())}
    for side in (reference, candidate):
        side["python"] = isolation.python(side.get("python", sys.executable), python_version)
    # A built port runs guarded, and contained in its own container (isolation.PortHost),
    # where the original, the checks and the run's files aren't. A pure-Python candidate,
    # such as a copy of the original with a planted bug, runs as before.
    port = None
    read = [checks_dir, reference["path"], candidate["path"]]
    if is_built_port(candidate["path"]) and candidate["path"] != reference["path"]:
        candidate["guard"] = True
        if isolation.enabled():
            port = isolation.PortHost(candidate["path"], candidate["module"], isolation.python("python3", python_version))
            candidate["connect"] = isolation.PORT_SOCKET
            read = [checks_dir, reference["path"]]
    with isolation.scratch("portwright-checks-") as scratch:
        results = Path(scratch) / "results.json"
        progress = Path(scratch) / "progress.json"
        config = Path(scratch) / "config.json"
        config.write_text(
            json.dumps(
                {
                    "reference": reference,
                    "candidate": candidate,
                    "results": str(results),
                    "progress": str(progress),
                    "max_examples": max_examples,
                    "timeout": timeout,
                    "approved": sorted(approved),
                }
            )
        )
        command = [
            isolation.python(sys.executable, python_version), "-m", "pytest", *(targets or [str(checks_dir)]),
            "-p", "portwright.compare.pytest_plugin",
            "-p", "no:cacheprovider",
            "--rootdir", str(checks_dir),
            "-c", os.devnull,
            "-q", "--tb=short",
            f"--hypothesis-seed={seed}",
        ]
        if stop_at_first:
            command.append("-x")
        env = {"PORTER_CONFIG": str(config), "PYTHONPATH": str(REPO_ROOT)}
        try:
            done = isolation.run(
                command, cwd=scratch, env=env, timeout=run_timeout,
                read=read, write=writable, port=port,
            )
        except subprocess.TimeoutExpired:
            return CheckRun(exit_status=-1, output=timed_out_report(progress, run_timeout))
        output = done.stdout + done.stderr
        if not results.exists():
            return CheckRun(exit_status=done.returncode, output=output)
        data = json.loads(results.read_text())
        return CheckRun(
            exit_status=done.returncode,
            stats=data["stats"],
            divergences=data["divergences"],
            failures=data["failures"],
            output=output,
            samples=data.get("samples", []),
        )


def timed_out_report(progress: Path, run_timeout: float, slowest: int = 10) -> str:
    """Say which check was running when the run timed out, and which finished ones took
    longest, so a debugger knows where the time went (#302)."""
    lines = [f"check run timed out after {int(run_timeout)}s"]
    try:
        data = json.loads(progress.read_text())
    except (OSError, ValueError):
        return lines[0] + "; no check had started (the checks or the original may hang on import)"
    if data.get("running"):
        lines.append(f"still running: {data['running']}")
    else:
        lines.append("no check was running (the time went between checks, or in setup or teardown)")
    finished = sorted(data.get("finished", {}).items(), key=lambda item: -item[1])
    if finished:
        lines.append(f"{len(finished)} checks finished; the slowest:")
        lines += [f"  {seconds}s  {nodeid}" for nodeid, seconds in finished[:slowest]]
    return "\n".join(lines)


def is_built_port(path: str | Path) -> bool:
    """Whether a candidate is a compiled port, which runs guarded."""
    return any(Path(path).rglob("*.so")) or any(Path(path).rglob("*.pyd"))


def _stub_in_original(counts: dict) -> bool:
    """Whether every call raised NotImplementedError, as a stub in the original does.

    sqlparse's ``RightMarginFilter.process`` is ``raise NotImplementedError`` whatever
    it's given, so no checks can make it return, and the reach rule spent every checks
    round on it and stopped the run (#110). Raising the same is all a port can match.
    """
    raised = counts.get("raised") or {}
    return (counts.get("calls", 0) > 0 and counts.get("returned", 0) == 0
            and set(raised) == {"NotImplementedError"} and raised["NotImplementedError"] == counts["calls"])


def _reach_problems(stats: dict, api: list[str] | None, raise_only=()) -> dict:
    """Find APIs the checks never call, or call only with inputs that fail.

    APIs whose original body only raises (``raise_only``, pygments #108) or that raised
    NotImplementedError on every call (sqlparse #110) can't return normally.
    """
    never_called = sorted(set(api or []) - set(stats))
    never_returned = {}
    exempt = set(raise_only or ())
    for name, counts in sorted(stats.items()):
        if name in exempt or _stub_in_original(counts):
            continue
        ratio = counts["returned"] / counts["calls"]
        if ratio < MIN_RETURN_RATIO:
            never_returned[name] = {
                "calls": counts["calls"],
                "returned": counts["returned"],
                "raised": counts["raised"],
            }
    return {"never_called": never_called, "rarely_returned": never_returned}


def differential_gate(
    checks_dir: str | Path,
    reference: dict,
    candidate: dict,
    *,
    api: list[str] | None = None,
    seed: int = 0,
    max_examples: int = 200,
    timeout: float = 10.0,
    raise_only: list[str] | None = None,
) -> GateResult:
    """Pass only if the checks really ran, reached the API, and found no differences."""
    run = run_checks(
        checks_dir, reference, candidate, seed=seed, max_examples=max_examples, timeout=timeout
    )
    if run.exit_status not in (PYTEST_EXIT_OK, PYTEST_EXIT_TESTS_FAILED) or not run.stats:
        return GateResult(
            "differential", False,
            f"checks did not run (pytest exit {run.exit_status})",
            {"output": run.output[-4000:]},
        )
    reach = _reach_problems(run.stats, api, raise_only)
    details = {
        "calls": sum(counts["calls"] for counts in run.stats.values()),
        "stats": run.stats,
        "divergences": run.divergences,
        "failures": run.failures,
        "reach": reach,
        "not_compared": sum(counts.get("not_compared", 0) for counts in run.stats.values()),
    }
    problems = []
    if run.exit_status == PYTEST_EXIT_TESTS_FAILED:
        problems.append(f"{len(run.divergences)} kinds of difference, {len(run.failures)} failed tests")
    if reach["never_called"]:
        problems.append(f"APIs never called: {', '.join(reach['never_called'])}")
    if reach["rarely_returned"]:
        problems.append(f"APIs rarely returning normally: {', '.join(reach['rarely_returned'])}")
    if problems:
        return GateResult("differential", False, "; ".join(problems), details)
    summary = f"no differences across {details['calls']} calls to {len(run.stats)} APIs"
    if details["not_compared"]:
        summary += f"; {details['not_compared']} calls not compared because the original timed out or crashed"
    return GateResult("differential", True, summary, details)


# Calls the original doesn't finish aren't compared (#25, #28), so a port is free there.
# Checks that send many of an API's calls there leave it largely unjudged (red-team, #88).
NOT_COMPARED_SHARE = 0.25
NOT_COMPARED_FLOOR = 20


def _mostly_uncompared(stats: dict) -> dict[str, str]:
    return {
        api: f"{counts['not_compared']} of {counts['calls']}"
        for api, counts in sorted(stats.items())
        if counts.get("not_compared", 0) >= NOT_COMPARED_FLOOR and counts["not_compared"] > NOT_COMPARED_SHARE * counts["calls"]
    }


def self_comparison_gate(checks_dir, side: dict, *, api=None, seed=0, max_examples=200, raise_only=None) -> GateResult:
    """Compare a library with itself. Any difference means it's nondeterministic or the runner is broken.

    Also fails checks that send over a quarter of an API's calls (and at least 20) to
    inputs where the original times out or crashes, since those calls are never compared.
    """
    result = differential_gate(
        checks_dir, side, side, api=api, seed=seed, max_examples=max_examples, raise_only=raise_only
    )
    uncompared = _mostly_uncompared(result.details.get("stats", {}))
    if result.passed and uncompared:
        listing = ", ".join(f"{api} ({share})" for api, share in uncompared.items())
        return GateResult("self_comparison", False,
                          f"the original times out or crashes on too many calls, which can't be compared: {listing}",
                          {**result.details, "mostly_uncompared": uncompared})
    return GateResult("self_comparison", result.passed, result.summary, result.details)
