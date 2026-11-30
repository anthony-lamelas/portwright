"""Decisions a run used to stop for, made by an agent and checked by harness code (#102).

Runs stopped for a person at the domain review, when two debuggers asked for a
frozen file, when a task needed a crate, and when fix rounds ran out. Most answers
were routine, and dateutil's run sat for hours waiting on one. Now an arbiter session
decides, the way a person would, and harness code here checks each decision before
anything changes: only differences the comparison actually reported can be approved,
only crates an agent actually requested, never the crate being ported, and never a
vendored crate or the fuzz targets. Anything the arbiter calls crucial is held:
nothing is approved for it, the run goes on with everything else, and the report
lists it for a person. Every decision is logged, and the report shows which were the
arbiter's and which a person's.
"""

from __future__ import annotations

import json
import re
from dataclasses import dataclass, field
from pathlib import Path

ACTIONS = ("rule", "accept_domain", "approve_difference", "approve_crate", "grant", "hold")
# Frozen for integrity, not to keep parallel work apart: a vendored crate ships exactly
# as it was checked, and agents may not weaken the fuzz targets.
NEVER_GRANTED = ("vendor/", "fuzz/")
LOG = "agent_decisions.md"
HELD = "held.md"


@dataclass
class Options:
    """What one arbitration may decide."""
    allowed: set[str]
    signatures: set[str] = field(default_factory=set)  # differences the comparison reported
    crates: set[str] = field(default_factory=set)  # crates agents requested
    frozen: set[str] = field(default_factory=set)  # files frozen now
    library: str = ""  # the library being ported, whose existing Rust ports stay out


def _crate_key(name: str) -> str:
    return re.sub(r"[-_]", "", name.lower())


def check(decision: object, options: Options) -> str | None:
    """Why ``decision`` can't be applied, or None if it can."""
    if not isinstance(decision, dict):
        return "not an object"
    action, value = decision.get("action"), decision.get("value", "")
    if action not in ACTIONS:
        return f"unknown action {action!r}"
    if action not in options.allowed:
        return f"{action} can't be decided here"
    if not str(decision.get("reason", "")).strip():
        return "no reason given"
    if not isinstance(value, str) or (action not in ("accept_domain",) and not value.strip()):
        return "no value"
    if len(value) > 4000:
        return "value too long"
    if action == "approve_difference" and value not in options.signatures:
        return "not a difference the comparison reported"
    if action == "approve_crate":
        if value not in options.crates:
            return "not a crate an agent requested"
        if options.library and _crate_key(options.library) in _crate_key(value):
            return "a crate named after the library being ported"
    if action == "grant":
        if value not in options.frozen:
            return "not a frozen file"
        if value.startswith(NEVER_GRANTED):
            return "vendored crates and fuzz targets stay frozen"
    return None


def read(path: Path) -> list:
    """The arbiter's decisions, or none if it wrote nothing usable."""
    try:
        decisions = json.loads(path.read_text(encoding="utf-8")).get("decisions")
    except (OSError, ValueError, AttributeError):
        return []
    return decisions if isinstance(decisions, list) else []


def log_line(decision: dict, situation: str) -> str:
    value = str(decision.get("value", "")).strip().replace("\n", " ")
    line = f"- [{situation}] {decision['action']}"
    if value:
        line += f" `{value}`" if decision["action"] != "rule" else f": {value}"
    line += f". Why: {str(decision.get('reason', '')).strip()}"
    alternative = str(decision.get("alternative", "")).strip()
    if alternative:
        line += f" Rejected: {alternative}"
    return line.replace("\r", " ") + "\n"


def signatures_in(details: dict) -> set[str]:
    """The difference signatures a failed gate's details report."""
    divergences = details.get("divergences") if isinstance(details, dict) else None
    return set(divergences) if isinstance(divergences, dict) else set()


def requested_crates(texts: list[str]) -> set[str]:
    crates = set()
    for text in texts:
        try:
            request = json.loads(text)
        except ValueError:
            continue
        if isinstance(request, dict) and request.get("type") == "crate" and isinstance(request.get("name"), str):
            crates.add(request["name"].strip())
    return crates
