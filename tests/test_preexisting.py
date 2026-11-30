"""A merge gate doesn't block a task on merged APIs' differences main already has (#113).

Pygments' lexer_regex spent eight attempts fixing bugs in code other tasks had merged,
one per attempt, because every merge gate re-checks every merged API on fresh inputs.
"""

from types import SimpleNamespace

import portwright.orchestrator as orchestrator
from portwright.evaluation import Verification
from portwright.gates import GateResult


def porter(tmp_path, on_main):
    p = orchestrator.Porter.__new__(orchestrator.Porter)
    p.paths = SimpleNamespace(build=tmp_path, port=tmp_path / "port")
    p.py_crate = "x-py"
    p.config = SimpleNamespace(examples=10)
    p.workspaces = SimpleNamespace(head=lambda: "abcdef1234567890")
    p.project = lambda: None
    p._target = lambda name: tmp_path / name
    p.logged = []
    p._log = p.logged.append
    orchestrator.differential_for = lambda *a, **k: GateResult("differential", False, "", {"divergences": on_main})
    return p


def failing(divergences, other_gate_passes=True):
    return Verification(False, [GateResult("build", other_gate_passes, "", {}),
                                GateResult("differential", False, "", {"divergences": divergences})])


def test_merged_api_differences_already_on_main_dont_block(tmp_path, monkeypatch):
    import portwright.toolchain as toolchain
    monkeypatch.setattr(toolchain, "build_python_package", lambda *a, **k: SimpleNamespace(returncode=0))
    real = orchestrator.differential_for
    try:
        main = {"style.StyleMeta (str) outcome.value.module": {"count": 1}}
        p = porter(tmp_path, main)
        assert p._only_preexisting("lexer_regex", failing(dict(main)), ["style.StyleMeta", "lexer.bygroups"],
                                   ["lexer.bygroups"], 1)
        # One that main doesn't show was introduced by this task.
        assert not p._only_preexisting("lexer_regex", failing({**main, "style.Style (str) outcome.kind": {"count": 1}}),
                                       ["style.StyleMeta", "style.Style"], ["lexer.bygroups"], 1)
        # The task's own differences always block, and so does any other failing gate.
        assert not p._only_preexisting("lexer_regex", failing({"lexer.bygroups (str) outcome.kind": {"count": 1}}),
                                       ["lexer.bygroups"], ["lexer.bygroups"], 1)
        assert not p._only_preexisting("lexer_regex", failing(dict(main), other_gate_passes=False),
                                       ["style.StyleMeta"], ["lexer.bygroups"], 1)
    finally:
        orchestrator.differential_for = real
