"""A merge gate doesn't block a task on merged APIs' differences main already has (#113).

Pygments' lexer_regex spent eight attempts fixing bugs in code other tasks had merged,
one per attempt, because every merge gate re-checks every merged API on fresh inputs.
Each blocking difference's recorded input is replayed on main: gating main afresh
missed most of them, since a check stops at its first difference.
"""

import json
from types import SimpleNamespace

import portwright.gates.differential as differential
import portwright.orchestrator as orchestrator
import portwright.toolchain as toolchain
from portwright.evaluation import Verification
from portwright.gates import GateResult


def entry(target):
    return {"count": 1, "input": {"target": target, "args": [{"t": "str", "v": "x"}], "kwargs": {}}}


def porter(tmp_path, monkeypatch, differs_on_main):
    monkeypatch.setattr(toolchain, "build_python_package", lambda *a, **k: SimpleNamespace(returncode=0))
    replayed = []

    def run_checks(checks, reference, candidate, **kwargs):
        cases = json.loads((checks / "regressions.json").read_text())
        replayed.extend(case["target"] for case in cases)
        return differential.CheckRun(exit_status=1, divergences={
            f"{case['target']} (str) outcome.kind": {"count": 1, "input": case}
            for case in cases if case["target"] in differs_on_main})
    monkeypatch.setattr(differential, "run_checks", run_checks)
    p = orchestrator.Porter.__new__(orchestrator.Porter)
    p.paths = SimpleNamespace(build=tmp_path, port=tmp_path / "port", upstream_src=tmp_path / "src")
    p.py_crate = "x-py"
    p.config = SimpleNamespace(examples=10, module="toy")
    p.workspaces = SimpleNamespace(head=lambda: "abcdef1234567890")
    p.run_state = SimpleNamespace(read=lambda: {"approved_differences": []})
    p._target = lambda name: tmp_path / name
    p._log = lambda text: None
    return p, replayed


def failing(divergences, other_gate_passes=True):
    return Verification(False, [GateResult("build", other_gate_passes, "", {}),
                                GateResult("differential", False, "", {"divergences": divergences})])


def test_merged_api_differences_main_also_shows_dont_block(tmp_path, monkeypatch):
    p, replayed = porter(tmp_path, monkeypatch, {"style.StyleMeta", "util.Future.get"})
    blocking = {"style.StyleMeta (str) outcome.value": entry("style.StyleMeta"),
                "util.Future.get (str) outcome.type": entry("util.Future.get")}
    assert p._only_preexisting("lexer_regex", failing(blocking), [], ["lexer.bygroups"], 1)
    assert sorted(replayed) == ["style.StyleMeta", "util.Future.get"]


def test_a_difference_main_doesnt_show_blocks(tmp_path, monkeypatch):
    p, _ = porter(tmp_path, monkeypatch, {"style.StyleMeta"})
    blocking = {"style.StyleMeta (str) outcome.value": entry("style.StyleMeta"),
                "style.Style (str) outcome.kind": entry("style.Style")}
    assert not p._only_preexisting("lexer_regex", failing(blocking), [], ["lexer.bygroups"], 1)


def test_own_differences_unreplayable_ones_and_other_failing_gates_block(tmp_path, monkeypatch):
    p, _ = porter(tmp_path, monkeypatch, {"style.StyleMeta", "lexer.bygroups"})
    own = {"lexer.bygroups (str) outcome.kind": entry("lexer.bygroups")}
    assert not p._only_preexisting("lexer_regex", failing(own), [], ["lexer.bygroups"], 1)
    stored = {"style.StyleMeta.x (str) outcome.kind": {"count": 1}}
    assert not p._only_preexisting("lexer_regex", failing(stored), [], ["lexer.bygroups"], 1)
    other = {"style.StyleMeta (str) outcome.value": entry("style.StyleMeta")}
    assert not p._only_preexisting("lexer_regex", failing(other, other_gate_passes=False), [], ["lexer.bygroups"], 1)
