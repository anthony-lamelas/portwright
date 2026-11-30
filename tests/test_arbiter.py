"""The arbiter decides what runs used to stop for, and harness code checks it (#102)."""

import json

from portwright import arbiter
from portwright.agents import AgentResult
from portwright.orchestrator import Config, Porter


def test_only_decisions_backed_by_evidence_are_applied():
    options = arbiter.Options(
        allowed=set(arbiter.ACTIONS), signatures={"parse (str) outcome.v"}, crates={"aho-corasick", "sqlparser"},
        frozen={"crates/x_py/src/lib.rs", "vendor/pc/lib.rs", "fuzz/fuzz_targets/a.rs"}, library="sqlparse",
    )
    ok = lambda action, value: {"action": action, "value": value, "reason": "because"}  # noqa: E731
    assert arbiter.check(ok("approve_difference", "parse (str) outcome.v"), options) is None
    assert "reported" in arbiter.check(ok("approve_difference", "parse (int) outcome.v"), options)
    assert arbiter.check(ok("approve_crate", "aho-corasick"), options) is None
    assert "requested" in arbiter.check(ok("approve_crate", "regex-lite"), options)
    assert "named after" in arbiter.check(ok("approve_crate", "sqlparser"), options), "no existing Rust port"
    assert arbiter.check(ok("grant", "crates/x_py/src/lib.rs"), options) is None
    assert "stay frozen" in arbiter.check(ok("grant", "vendor/pc/lib.rs"), options)
    assert "stay frozen" in arbiter.check(ok("grant", "fuzz/fuzz_targets/a.rs"), options)
    assert "not a frozen" in arbiter.check(ok("grant", "crates/x/src/other.rs"), options)
    assert arbiter.check(ok("accept_domain", ""), options) is None
    assert "reason" in arbiter.check({"action": "rule", "value": "Match it."}, options)
    assert "unknown" in arbiter.check(ok("approve_everything", "x"), options)
    narrow = arbiter.Options(allowed={"rule", "hold"})
    assert "can't be decided here" in arbiter.check(ok("accept_domain", ""), narrow)


class Arbiter:
    def __init__(self, decisions):
        self.decisions, self.prompts = decisions, []

    def run(self, session):
        self.prompts.append(session.prompt)
        out = next(host for host, inside in session.mounts.items() if inside == "/work/out")
        (__import__("pathlib").Path(out) / "arbitration.json").write_text(json.dumps({"decisions": self.decisions}))
        return AgentResult("ok")


def _porter(tmp_path, backend, **overrides):
    config = Config(lib="x", module="x", source=tmp_path, package_path="x", tests_path="t", url="u",
                    run_dir=tmp_path / "run", **overrides)
    porter = Porter(config, backend)
    for folder in (porter.paths.upstream_src, porter.paths.tests_visible):
        folder.mkdir(parents=True, exist_ok=True)
    return porter


def test_applied_decisions_are_logged_reach_prompts_and_held_ones_approve_nothing(tmp_path):
    backend = Arbiter([
        {"action": "approve_difference", "value": "f (str) outcome.v", "reason": "repr detail", "alternative": "hold"},
        {"action": "approve_difference", "value": "f (int) outcome.kind", "reason": "invented"},
        {"action": "hold", "value": "g (str) outcome.v", "reason": "a different result on ordinary input"},
        {"action": "rule", "value": "Match CPython's float repr.", "reason": "debuggers disagreed"},
    ])
    porter = _porter(tmp_path, backend)
    applied = porter._arbitrate("final_parity", "It fails.", arbiter.Options(
        allowed={"rule", "approve_difference", "hold"}, signatures={"f (str) outcome.v", "g (str) outcome.v"}))
    assert [d["action"] for d in applied] == ["approve_difference", "rule"]
    state = porter.run_state.read()
    assert state["approved_differences"] == ["f (str) outcome.v"], "the invented signature is refused"
    assert state["arbiter_approved"] == ["f (str) outcome.v"]
    log = (porter.paths.control / "agent_decisions.md").read_text()
    assert "Why: repr detail" in log and "Rejected: hold" in log and "invented" not in log
    assert "ordinary input" in (porter.paths.control / "held.md").read_text()
    assert "f (str) outcome.v" in backend.prompts[0] and "approve_difference" in backend.prompts[0]
    porter._agent("porter", "t-a1", "Port it.", {})
    assert "Match CPython's float repr." in backend.prompts[-1], "later agents follow the arbiter's rulings"


def test_asking_a_person_turns_the_arbiter_off_and_arbitrations_are_capped(tmp_path):
    backend = Arbiter([{"action": "rule", "value": "Match it.", "reason": "r"}])
    off = _porter(tmp_path / "off", backend, arbitrations=0)
    assert off._arbitrate("s", "q", arbiter.Options(allowed={"rule"})) == []
    assert backend.prompts == []
    capped = _porter(tmp_path / "capped", backend, arbitrations=2)
    for _ in range(3):
        capped._arbitrate("s", "q", arbiter.Options(allowed={"rule"}))
    assert len(backend.prompts) == 2


def test_the_report_shows_the_arbiters_decisions_and_what_it_held(tmp_path):
    from portwright.report import write_report

    porter = _porter(tmp_path, Arbiter([
        {"action": "approve_difference", "value": "f (str) outcome.v", "reason": "repr detail"},
        {"action": "hold", "value": "g", "reason": "crucial"},
    ]))
    porter._arbitrate("final_parity", "q", arbiter.Options(allowed={"approve_difference", "hold"}, signatures={"f (str) outcome.v"}))
    write_report(porter.paths, porter.config, porter.run_state.read(), {}, {}, {})
    report = (porter.paths.port / "CONFORMANCE.md").read_text()
    assert "f (str) outcome.v (approved by the arbiter)" in report
    assert "## Held for a person" in report and "crucial" in report
    assert "## Decisions made during the run" in report


def test_the_crate_list_in_agents_rules_matches_the_integrity_gate():
    import re
    from pathlib import Path

    from portwright.gates.integrity import APPROVED_CRATES

    shared = (Path(__file__).resolve().parents[1] / "prompts" / "_shared.md").read_text()
    listed = re.search(r"Approved crates: ([^\n]*)\.", shared).group(1).split(", ")
    assert set(listed) == APPROVED_CRATES
