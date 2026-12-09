"""Runs the gates on a port, on the host or inside a sandbox, with the same rules."""

from __future__ import annotations

import hashlib
import json
import re
from dataclasses import dataclass, field
from pathlib import Path

from portwright.gates import GateResult
from portwright.gates.differential import PYTEST_EXIT_OK, PYTEST_EXIT_TESTS_FAILED, run_checks, select_checks
from portwright.gates.integrity import hash_tree, integrity_gate, site_problems
from portwright.gates.license import license_gate
from portwright.gates.rust_quality import rust_quality_gate
from portwright.gates.upstream_tests import upstream_gate
from portwright.toolchain import build_python_package

MAX_EXAMPLES_SHOWN = 8
AGENT_TEXT_LIMIT = 8000


@dataclass
class Project:
    """What the gates need to know about one port."""

    module: str
    lib: str
    core_crate: str
    py_crate: str
    reference: dict
    checks: str
    tests_visible: str
    license_text: str | None = None
    locked: dict = field(default_factory=dict)
    shared: dict = field(default_factory=dict)  # relative path to hash; porters can't change these
    approved_differences: list = field(default_factory=list)
    approved_crates: list = field(default_factory=list)
    approved_imports: list = field(default_factory=list)  # Python modules approved for the bindings (#107)
    strict_bindings: bool = False
    strict_pyo3: bool = False

    @property
    def py_path(self) -> str:
        return f"crates/{self.py_crate}"


@dataclass
class Verification:
    passed: bool
    gates: list[GateResult]
    site: str | None = None
    samples: list = field(default_factory=list)  # matched calls from the differential

    def for_agent(self) -> str:
        """Short failure text. Full logs stay on disk so agents' context stays small."""
        lines = []
        for gate in self.gates:
            lines.append(f"[{'PASS' if gate.passed else 'FAIL'}] {gate.name}: {gate.summary}")
            if gate.passed:
                continue
            for problem in gate.details.get("problems", [])[:20]:
                lines.append(f"  - {problem}")
            if "output" in gate.details:
                lines.append(gate.details["output"][-3000:])
            for test in gate.details.get("failed", [])[:30]:
                lines.append(f"  - {test}")
            for signature, entry in list(gate.details.get("divergences", {}).items())[:MAX_EXAMPLES_SHOWN]:
                lines.append(f"  - {entry['count']}x {signature}\n    {entry.get('example', '')}")
            hidden = len(gate.details.get("divergences", {})) - MAX_EXAMPLES_SHOWN
            if hidden > 0:
                lines.append(f"  ...and {hidden} more kinds of difference")
            for failure in gate.details.get("other_failures", [])[:3]:
                lines.append(f"  - {failure['test']}: {failure['text'][-800:]}")
        return "\n".join(lines)[-AGENT_TEXT_LIMIT:]


def signature_api(signature: str) -> str:
    return signature.split(" ", 1)[0]


def is_approved(signature: str, entry: dict, approved: set) -> bool:
    """Approved by its own signature, or by the broad one older approvals used (open item AC)."""
    return signature in approved or entry.get("broad") in approved


def _blocking(divergences: dict, approved: set, wanted: set | None) -> dict:
    """The differences that fail a gate: unapproved, and in ``wanted`` while work is partial.

    While work is partial, a call whose arguments only the port couldn't build doesn't
    count against the API called. Its argument expression uses an API another task
    ports (dateutil's tz_core checks build tzinfos with gettz, a parser task API), and
    those 435 differences rejected tz_core for work it couldn't do (#115). The full
    comparison (``wanted`` None) still counts them.
    """
    return {
        signature: entry for signature, entry in divergences.items()
        if not is_approved(signature, entry, approved)
        and (wanted is None or (signature_api(signature) in wanted and not entry.get("argument_failed")))
    }


def differential_for(project: Project, site: str, *, apis=None, seed=0, max_examples=150, timeout=10.0,
                     python_version: str | None = None) -> GateResult:
    """Compare with the original, counting only differences in ``apis`` while work is partial."""
    candidate = {**project.reference, "path": site}
    approved = set(project.approved_differences)
    wanted = None if apis is None else set(apis)
    # While work is partial, only the checks that name the task's APIs run (#109).
    targets = None if wanted is None else select_checks(project.checks, wanted)
    run = run_checks(
        project.checks, project.reference, candidate, seed=seed, max_examples=max_examples, timeout=timeout,
        approved=sorted(approved), python_version=python_version, targets=targets,
    )
    # Unapproved and, while work is partial, in this task's APIs. Arguments only the port
    # couldn't build (#115) are judged with the other waiting rules below, not dropped
    # here, so a task is still held to a name its own module is missing (#110).
    in_scope = _blocking(run.divergences, approved, None) if wanted is None else {
        signature: entry for signature, entry in run.divergences.items()
        if not is_approved(signature, entry, approved) and signature_api(signature) in wanted
    }
    # While work is partial, a difference that only ever came from a name missing in a
    # module this task doesn't own waits for the task that does (#110).
    # So does one whose every call got different inputs on each side, built by Python
    # expressions using code that isn't ported yet or isn't right yet (#112), and one
    # whose arguments only the port couldn't build (#115), unless the name it lacks is
    # this task's own.
    waiting = {} if wanted is None else {
        signature: entry for signature, entry in in_scope.items()
        if not any(_owns(project.module, wanted, name) for name in entry.get("missing_from", []))
        and (entry.get("argument_failed")
             or entry.get("missing_count", 0) == entry["count"]
             or entry.get("inputs_differ_count", 0) == entry["count"])
    }
    blocking = {signature: entry for signature, entry in in_scope.items() if signature not in waiting}
    details = {
        "divergences": blocking,
        "samples": run.samples,
        "all_divergences": len(run.divergences),
        "approved_seen": sorted(signature for signature, entry in run.divergences.items() if is_approved(signature, entry, approved)),
        # Older approvals name no argument kinds, so they cover more than one kind of call.
        "broad_approvals": sorted({entry["broad"] for signature, entry in run.divergences.items()
                                   if signature not in approved and entry.get("broad") in approved}),
        "calls": sum(counts["calls"] for counts in run.stats.values()),
        "waiting_on_other_tasks": sorted({module for entry in waiting.values() for module in entry.get("missing_from", [])}),
        "inputs_differ": len([entry for entry in waiting.values() if entry.get("inputs_differ_count", 0) == entry["count"]]),
        "waiting_differences": len(waiting),
        "stats": run.stats,
        "not_compared": sum(counts.get("not_compared", 0) for counts in run.stats.values()),
    }
    if run.exit_status not in (PYTEST_EXIT_OK, PYTEST_EXIT_TESTS_FAILED) or not run.stats:
        details["output"] = run.output[-3000:]
        return GateResult("differential", False, f"checks did not run (pytest exit {run.exit_status})", details)
    unexplained = []
    # Approved differences don't fail a check, so they can't explain a failure.
    unapproved = {signature for signature, entry in run.divergences.items() if not is_approved(signature, entry, approved)}
    if run.exit_status == PYTEST_EXIT_TESTS_FAILED and not unapproved:
        unexplained = run.failures
    elif wanted is None and run.failures and not blocking:
        unexplained = run.failures
    if unexplained:
        details["other_failures"] = unexplained
        return GateResult("differential", False, f"{len(unexplained)} check failures with no recorded difference", details)
    if blocking:
        return GateResult("differential", False, f"{len(blocking)} kinds of difference", details)
    scope = "all APIs" if wanted is None else f"{len(wanted)} APIs"
    summary = f"no differences for {scope} across {details['calls']} calls"
    if details["not_compared"]:
        summary += f"; {details['not_compared']} not compared because the original timed out or crashed"
    if waiting:
        names = details["waiting_on_other_tasks"]
        summary += f"; {len(waiting)} kinds of difference wait on other tasks"
        if names:
            summary += f" (missing: {', '.join(names[:8])}{', ...' if len(names) > 8 else ''})"
        if details["inputs_differ"]:
            summary += f"; {details['inputs_differ']} of them got different inputs on each side"
    return GateResult("differential", True, summary, details)


def _owns(package: str, apis, missing: str) -> bool:
    """Whether a missing name is the task's: one of its APIs, or a module holding them.

    ``pygments.lexer.RegexLexer`` isn't lexer_base's, although lexer_base's
    ``lexer.Lexer`` lives in the same module; a missing ``pygments.lexer`` module is.
    """
    for api in apis:
        full = f"{package}.{api}"
        if missing == full or full.startswith(missing + ".") or missing.startswith(full + "."):
            return True
    return False


def _shared_problems(workspace: Path, shared: dict) -> list[str]:
    problems = []
    current = {}
    for root in {name.split("/")[0] for name in shared}:
        path = workspace / root
        if path.is_dir():
            current.update({f"{root}/{key}": value for key, value in hash_tree(path).items() if not key.startswith("target/")})
        elif path.is_file():  # a frozen top-level file such as Cargo.toml
            current[root] = hashlib.sha256(path.read_bytes()).hexdigest()
    for name, expected in shared.items():
        if current.get(name) != expected:
            problems.append(f"{name} is frozen and can't be changed; file a request instead")
    # A vendored crate is frozen whole: a file added inside one, such as a build.rs
    # Cargo would run, changes it as much as an edit does.
    vendored = {"/".join(name.split("/")[:2]) + "/" for name in shared if name.startswith("vendor/")}
    for name in sorted(current):
        if name not in shared and any(name.startswith(prefix) for prefix in vendored) and "/target/" not in name:
            problems.append(f"{name} was added to a frozen vendored crate; file a request instead")
    return problems


def verify(
    project: Project,
    workspace: str | Path,
    site: str | Path,
    *,
    apis=None,
    upstream: bool = True,
    check_license: bool = True,
    seed: int = 0,
    max_examples: int = 150,
    target_dir=None,
) -> Verification:
    """Run gates from cheapest to most expensive, stopping at the first failure."""
    workspace = Path(workspace)
    gates: list[GateResult] = []

    def done(gate: GateResult) -> bool:
        gates.append(gate)
        return gate.passed

    integrity = integrity_gate(
        workspace, project.module, core_crate=project.core_crate,
        locked=project.locked, approved_crates=set(project.approved_crates),
        approved_imports=set(project.approved_imports),
        strict_bindings=project.strict_bindings, bindings_dir=project.py_path, strict_pyo3=project.strict_pyo3,
    )
    shared = _shared_problems(workspace, project.shared)
    if shared:
        integrity.passed = False
        integrity.details.setdefault("problems", []).extend(shared)
        integrity.summary = f"{len(integrity.details['problems'])} integrity problems"
    if not done(integrity):
        return Verification(False, gates)
    if not done(rust_quality_gate(workspace, py_crate_name=project.py_crate, target_dir=target_dir)):
        return Verification(False, gates)
    if check_license and project.license_text is not None:
        if not done(license_gate(workspace, project.license_text, project.lib, target_dir=target_dir)):
            return Verification(False, gates)
    built = build_python_package(workspace, project.py_path, site, target_dir=target_dir)
    if built.returncode != 0:
        gates.append(GateResult("build", False, "the Python package failed to build", {"output": built.stderr[-3000:]}))
        return Verification(False, gates)
    gates.append(GateResult("build", True, "the Python package builds", {}))
    site_text = str(Path(site).resolve())
    # Checked before anything imports the package: maturin can be told to pack Python.
    unpacked = site_problems(site_text, project.module)
    if unpacked:
        gates.append(GateResult("build", False, "the built package holds more than the compiled module", {"problems": unpacked}))
        return Verification(False, gates)
    differential = differential_for(project, site_text, apis=apis, seed=seed, max_examples=max_examples)
    samples = differential.details.pop("samples", [])  # too big to keep in the run's state
    if not done(differential):
        return Verification(False, gates, site_text)
    if upstream:
        candidate = {**project.reference, "path": site_text}
        if not done(upstream_gate(project.tests_visible, project.reference, candidate)):
            return Verification(False, gates, site_text)
    return Verification(True, gates, site_text, samples)


# Saved before probe differences were saved under the call that led to them: names like
# "Parser [round trip]" aren't APIs, so replaying them alone only raised.
_PROBE_TARGET = re.compile(r" \[(?:round trip|subclass)\]$")


def prune_regressions(checks: str | Path) -> int:
    """Drop saved inputs that name a comparison probe instead of an API; return how many."""
    path = Path(checks) / "regressions.json"
    if not path.exists():
        return 0
    existing = json.loads(path.read_text())
    kept = [item for item in existing if not _PROBE_TARGET.search(str(item.get("target", "")))]
    if len(kept) != len(existing):
        path.write_text(json.dumps(kept, indent=1))
    return len(existing) - len(kept)


def add_regressions(checks: str | Path, divergences: dict) -> int:
    """Save failing inputs as permanent tests. Only harness code writes this file."""
    from portwright.compare.session import is_probe_target

    path = Path(checks) / "regressions.json"
    prune_regressions(checks)
    saved = json.loads(path.read_text()) if path.exists() else []
    # Probe labels name no API, so their replays only fail, in the original too (#132).
    existing = [item for item in saved if not is_probe_target(item.get("target", ""))]
    known = {json.dumps(item, sort_keys=True) for item in existing}
    added = 0
    for entry in divergences.values():
        item = entry.get("input")
        if item and not is_probe_target(item.get("target", "")) and json.dumps(item, sort_keys=True) not in known:
            existing.append(item)
            known.add(json.dumps(item, sort_keys=True))
            added += 1
    if added or len(existing) != len(saved):
        path.write_text(json.dumps(existing, indent=1))
    runner = Path(checks) / "test_porter_regressions.py"
    if not runner.exists() or runner.read_text() != REGRESSION_RUNNER:  # harness-owned, so keep it current
        runner.write_text(REGRESSION_RUNNER)
    return added


REGRESSION_RUNNER = '''"""Generated by the harness: replays inputs that once found a difference."""

import json
from pathlib import Path

import pytest

from portwright.compare import same
from portwright.compare.worker import Handles, decode

CASES_PATH = Path(__file__).with_name("regressions.json")
CASES = json.loads(CASES_PATH.read_text()) if CASES_PATH.exists() else []


@pytest.mark.parametrize("case", CASES)
def test_regression(case):
    handles = Handles()
    # Callbacks stay as expressions: each worker evaluates them with its own library.
    args = [decode(item, handles, evaluate=False) for item in case["args"]]
    kwargs = {key: decode(item, handles, evaluate=False) for key, item in case["kwargs"].items()}
    same(case["target"], *args, **kwargs)
'''
