"""Writes the conformance report. It claims only what was tested, and shows the misses."""

from __future__ import annotations

import json
from pathlib import Path

from portwright.state import atomic_write

REQUIRED_GATES = ["main_integrity", "main_rust_quality", "main_license", "main_build", "main_differential", "main_upstream_tests", "holdout_tests", "fuzz"]


def verdict(state: dict) -> tuple[str, list[str]]:
    """Return the overall result and any reasons it isn't a full pass."""
    reasons = []
    if state.get("stopped"):
        reasons.append(f"The run stopped early: {state['stopped']}")
    gates = state.get("gates", {})
    for name in REQUIRED_GATES:
        gate = gates.get(name)
        if gate is None:
            reasons.append(f"`{name}` never ran.")
        elif not gate["passed"]:
            reasons.append(f"`{name}` failed: {gate['summary'][:300]}")
    return ("matched on what was tested" if not reasons else "not conforming"), reasons


def _table(rows: list[list[str]], header: list[str]) -> str:
    def clean(cell) -> str:
        return str(cell).replace("|", "\\|").replace("\n", " ")
    lines = ["| " + " | ".join(header) + " |", "|" + " --- |" * len(header)]
    lines += ["| " + " | ".join(clean(cell) for cell in row) + " |" for row in rows]
    return "\n".join(lines)


def _list_or_none(items: list[str]) -> str:
    return "\n".join(f"- {item}" for item in items) if items else "None."


def _comparison_clean(state: dict) -> bool:
    """True when the run finished and its final comparison found no unapproved differences."""
    gate = state.get("gates", {}).get("main_differential")
    return bool(gate and gate["passed"]) and not state.get("stopped")


def _review_status(state: dict) -> str:
    """Say which of the review's findings later rounds settled, since its text predates them.

    After the final review, the test writer turns its behavior findings into checks,
    and debuggers fix the Rust until the port passes them. Only the differences those
    checks reproduced are known to be fixed: a finding the checks couldn't reach still
    stands even though every check passes (#60).
    """
    checks = state.get("gates", {}).get("self_comparison_after_final_review")
    if not checks:
        return ""
    if not checks["passed"]:
        return ("*The test writer's checks for this review's findings were rejected, so the findings below "
                "were not checked or fixed.*\n\n")
    followup = state.get("review_followups", {}).get("final_review")
    if followup is None:
        return ("*This review was written before a fix round that turned its behavior findings into checks. "
                "This run didn't record which findings those checks reproduced, so a finding below may be "
                "fixed or may still stand.*\n\n")
    reproduced = followup["reproduced"]
    if not reproduced:
        return ("*This review's behavior findings were turned into checks, and the port already passed them. "
                "The checks reproduced none of the findings below, so any that are real still stand.*\n\n")
    listed = ", ".join(f"`{item}`" for item in reproduced[:12]) + (f" and {len(reproduced) - 12} more" if len(reproduced) > 12 else "")
    if followup["fixed"] and _comparison_clean(state):
        return (f"*This review was written before its fix round. New checks reproduced these differences, and the "
                f"fix round fixed all of them: {listed}. A finding below that none of these covers wasn't "
                "reproduced and may still stand.*\n\n")
    return f"*New checks reproduced these differences from this review, and they weren't all fixed: {listed}.*\n\n"


def build_markdown(paths, config, state: dict, tasks: dict, speed: dict, native: dict) -> str:
    result, reasons = verdict(state)
    gates = state.get("gates", {})
    parts = [
        f"# Conformance report: {config.lib}",
        "**Experimental, unofficial Rust port. Not affiliated with or endorsed by the original authors, and not actively maintained.**",
        f"- **Original:** {config.url} at commit `{state.get('commit', 'unknown')}`",
        f"- **Result:** {result}",
        *([f"- **What the original is:** {config.reference_note}"] if getattr(config, "reference_note", "") else []),
        "\nThis report shows the port matched the original on the inputs tested. It doesn't prove the two are equivalent.",
    ]
    if reasons:
        parts.append("## Why this isn't a full pass\n" + _list_or_none(reasons))

    parts.append("## Gates\n" + _table(
        [[name, "pass" if gate["passed"] else "FAIL", gate["summary"]] for name, gate in sorted(gates.items())],
        ["Gate", "Result", "Detail"],
    ))

    canaries = gates.get("canaries", {}).get("details", {})
    mutation = gates.get("rust_mutation", {}).get("details", {})
    parts.append("## Bugs the checks didn't catch\nPlanted bugs that went unnoticed are blind spots in this report.")
    if getattr(config, "canaries_path", None):
        parts.append("**Hand-written planted bugs** (the original's logic is C, so there was no Python to plant bugs in):\n"
                     + _list_or_none([item["bug"] for item in canaries.get("missed", [])]))
        if canaries.get("missed_unconfirmed"):
            parts.append("**Also missed, and no upstream test notices them either** (each is a bug that changes nothing, "
                         "or a blind spot the checks share with the upstream tests; not counted in the score):\n"
                         + _list_or_none([item["bug"] for item in canaries["missed_unconfirmed"]]))
    else:
        parts.append("**In copies of the Python:**\n" + _list_or_none(
            [f"`{item['file']}:{item['line']}`: {item['bug']}" for item in canaries.get("missed", [])]))
    parts.append("**In the Rust:**\n" + _list_or_none(
        [f"`{item['file']}:{item['line']}` in `{item['function']}`: {item['change']}" for item in mutation.get("missed", [])]))

    upstream = gates.get("main_upstream_tests", {}).get("details", {})
    holdout = gates.get("holdout_tests", {}).get("details", {})
    private = sorted(set(upstream.get("private_failed", [])) | set(holdout.get("private_failed", [])))
    parts.append(
        "## Upstream tests\n"
        f"{state.get('holdout_count', 0)} test functions were held back from agents and run only by the harness.\n\n"
        "**Failing tests that use private internals or mocks** (reported, not blocking):\n" + _list_or_none(private)
    )

    approved = state.get("approved_differences", [])
    by_arbiter = set(state.get("arbiter_approved", []))
    parts.append("## Approved differences\n" + _list_or_none(
        [f"{sig} (approved by the arbiter)" if sig in by_arbiter else sig for sig in approved]))
    held = paths.control / "held.md"
    if held.exists() and held.read_text(encoding="utf-8").strip():
        parts.append("## Held for a person\nThe arbiter judged these too important to decide itself. Nothing was "
                     "approved for them; the run went on with everything else.\n\n" + held.read_text(encoding="utf-8").strip())
    decided = paths.control / "agent_decisions.md"
    if decided.exists() and decided.read_text(encoding="utf-8").strip():
        parts.append("## Decisions made during the run\nThe arbiter (an agent) or the harness made these where runs "
                     "used to stop for a person (#102), each with its reason. Agents followed them; a person can "
                     "reverse any with `portwright.cli approve --remove`, `decide`, and `--redo`.\n\n"
                     + decided.read_text(encoding="utf-8").strip())
    if state.get("approved_imports"):
        # The integrity gate proves less with these: the bindings may call into them (#107).
        parts.append("## Python modules approved for the bindings\n"
                     "The integrity gate lets the PyO3 layer import these, because the original's public API is built on them. "
                     "Work done inside them is Python, not Rust.\n"
                     + _list_or_none([f"`{name}`" for name in state["approved_imports"]]))
    # Rulings can accept a difference or unfreeze code without approving a signature, so
    # a report that printed only approved signatures would hide them (#67).
    rulings = paths.control / "human_decisions.md"
    if rulings.exists() and rulings.read_text(encoding="utf-8").strip():
        parts.append("## Rulings by a person\nAgents had to follow these. Some accept differences that the list above doesn't show.\n\n"
                     + rulings.read_text(encoding="utf-8").strip())
    if getattr(config, "default_rulings", False):
        parts.append("## Default rulings\nEvery run applies these unless a person ruled otherwise, so some "
                     "differences they allow aren't listed above.\n\n" + Path(__file__).with_name("default_rulings.md").read_text(encoding="utf-8").strip())
    domain = paths.control / "domain_review.json"
    if domain.exists() and state.get("domain_review_accepted"):
        try:
            leaks = json.loads(domain.read_text())
        except ValueError:
            leaks = []
        if leaks:
            outside = "the built-ins" if getattr(config, "strict_bindings", False) else "the library's own code"
            parts.append("## Domain gaps accepted\nA reviewer found these inputs reach behavior outside "
                         f"{outside} before the checks were written, and a person or the arbiter let the run go on with them:\n\n"
                         + _list_or_none([f"`{leak.get('api')}` with `{leak.get('input')}`: {leak.get('reaches')}"
                                          for leak in leaks if isinstance(leak, dict)]))
    proposals = sorted((paths.control / "differences").glob("*.json")) if (paths.control / "differences").is_dir() else []
    entries = []
    for item in proposals:
        try:
            entries.append(json.dumps(json.loads(item.read_text())))
        except ValueError:
            entries.append(f"{item.name}: unreadable")
    proposal_note = ""
    if entries and _comparison_clean(state):
        proposal_note = ("The final comparison finds no differences outside the approved list. So each proposal below "
                         "was fixed later, is covered by an approved difference or a ruling, or concerns inputs the "
                         "comparison doesn't judge, such as calls where the original times out.\n\n")
    parts.append("## Differences agents proposed (not approved unless listed above)\n" + proposal_note + _list_or_none(entries))
    bugs = paths.public / "upstream_bugs.md"
    parts.append("## Likely bugs in the original\nThe port reproduces these on purpose.\n\n" + (bugs.read_text(encoding="utf-8") if bugs.exists() else "None reported."))

    if speed.get("speedups"):
        rows = []
        for name, ratio in sorted(speed["speedups"].items()):
            reference = speed["reference"].get(name, {}).get("median_ns")
            port = speed["port"].get(name, {}).get("median_ns")
            rows.append([name, f"{reference:,.0f}" if reference else "n/a", f"{port:,.0f}" if port else "n/a", f"{ratio:.2f}x" if ratio else "n/a"])
        parts.append("## Speed through Python\nMedian nanoseconds per call on one machine. Below 1.00x means the port is slower.\n\n" + _table(rows, ["Benchmark", "Original", "Port", "Speedup"]))
    if native.get("median_ns"):
        parts.append("## Native Rust speed\n" + _table(
            [[name, f"{value:,.0f}"] for name, value in sorted(native["median_ns"].items())], ["Benchmark", "Median ns"]))

    review = paths.public / "review.md"
    if review.exists():
        parts.append("## Final design review (advisory, by a reviewer agent)\n" + _review_status(state) + review.read_text(encoding="utf-8"))

    rejected = state.get("rejected", [])
    if rejected:
        parts.append("## Optimization changes rejected by the harness\n" + _list_or_none([f"{item['task']}: {item['reason'][:300]}" for item in rejected]))

    totals: dict = {}
    rows = []
    for role, usage in sorted(state.get("usage", {}).items()):
        rows.append([role, usage.get("sessions", 0), f"{usage.get('output_tokens', 0):,}", f"${usage.get('estimated_api_cost_usd', 0):.2f}"])
        totals["cost"] = totals.get("cost", 0) + usage.get("estimated_api_cost_usd", 0)
    parts.append(
        "## Usage\nCost is Claude Code's client-side estimate of the API-equivalent price, not a bill.\n\n"
        + _table(rows, ["Role", "Sessions", "Output tokens", "Estimated cost"])
        + f"\n\n**Total estimate:** ${totals.get('cost', 0):.2f}"
        + uncosted_note(state.get("usage", {}))
    )
    blocked = [f"{task_id}: {task['status']}" for task_id, task in sorted(tasks.items()) if task["status"] != "merged"]
    if blocked:
        parts.append("## Unfinished tasks\n" + _list_or_none(blocked))
    return "\n\n".join(parts) + "\n"


def uncosted_note(usage: dict) -> str:
    """Sessions that timed out report no usage, so the total leaves them out (#281)."""
    count = sum(role.get("uncosted_sessions", 0) for role in usage.values())
    if not count:
        return ""
    return f" (not counting {count} session{'s' if count != 1 else ''} that timed out, whose cost wasn't recorded)"


def write_report(paths, config, state: dict, tasks: dict, speed: dict, native: dict) -> Path:
    text = build_markdown(paths, config, state, tasks, speed, native)
    result, reasons = verdict(state)
    paths.port.mkdir(parents=True, exist_ok=True)  # a run stopped at intake has no port yet (#62)
    (paths.port / "CONFORMANCE.md").write_text(text, encoding="utf-8")
    atomic_write(
        paths.control / "report.json",
        json.dumps({"result": result, "reasons": reasons, "gates": state.get("gates", {}), "usage": state.get("usage", {}), "speed": speed, "native": native}, indent=1, default=str),
    )
    return paths.port / "CONFORMANCE.md"
