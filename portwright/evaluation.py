"""Runs the gates on a port, on the host or inside a sandbox, with the same rules."""

from __future__ import annotations

import hashlib
import json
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
    in_scope = {
        signature: entry for signature, entry in run.divergences.items()
        if not is_approved(signature, entry, approved) and (wanted is None or signature_api(signature) in wanted)
    }
    # While work is partial, a difference that only ever came from a name missing in a
    # module this task doesn't own waits for the task that does (#110).
    waiting = {} if wanted is None else {
        signature: entry for signature, entry in in_scope.items()
        if entry.get("missing_count", 0) == entry["count"]
        and not any(_owns(project.module, wanted, name) for name in entry.get("missing_from", []))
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
        "waiting_on_other_tasks": sorted({module for entry in waiting.values() for module in entry["missing_from"]}),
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
        summary += (f"; {len(waiting)} kinds of difference wait on unported modules "
                    f"({', '.join(details['waiting_on_other_tasks'][:8])}"
                    f"{', ...' if len(details['waiting_on_other_tasks']) > 8 else ''})")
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
