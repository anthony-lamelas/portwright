"""A task blocked by a harness bug can be put back in the queue once the bug is fixed (#111)."""

import json

from portwright.cli import main


def test_reopen_requeues_a_blocked_task_for_a_regate_and_one_more_attempt(tmp_path):
    control = tmp_path / "control"
    control.mkdir()
    (control / "config.json").write_text(json.dumps({"max_attempts": 5}))
    (control / "run.json").write_text(json.dumps({"stopped": "tasks not finished", "phases_done": ["design", "report"]}))
    (control / "board.json").write_text(json.dumps({"tasks": {
        "util": {"status": "blocked", "attempts": 5, "claim": {"owner": "w"}, "gate_basis": "abc"},
        "core": {"status": "merged", "attempts": 1, "claim": None, "gate_basis": "abc"},
    }}))
    assert main(["reopen", "--run-dir", str(tmp_path), "--reason", "harness fix #110", "util", "core"]) == 0
    tasks = json.loads((control / "board.json").read_text())["tasks"]
    assert tasks["util"] == {"status": "pending", "attempts": 4, "claim": None, "gate_basis": "reopened"}
    assert tasks["core"]["status"] == "merged"
    state = json.loads((control / "run.json").read_text())
    assert state["stopped"] is None and "report" not in state["phases_done"]
    assert "Reopened util. harness fix #110" in (control / "human_decisions.md").read_text()


def test_reopen_can_grant_several_attempts(tmp_path):
    control = tmp_path / "control"
    control.mkdir()
    (control / "config.json").write_text(json.dumps({"max_attempts": 5}))
    (control / "run.json").write_text(json.dumps({"stopped": None, "phases_done": []}))
    (control / "board.json").write_text(json.dumps({"tasks": {
        "lexer_regex": {"status": "blocked", "attempts": 5, "claim": None, "gate_basis": "abc"}}}))
    assert main(["reopen", "--run-dir", str(tmp_path), "--reason", "x", "--attempts", "3", "lexer_regex"]) == 0
    assert json.loads((control / "board.json").read_text())["tasks"]["lexer_regex"]["attempts"] == 2
