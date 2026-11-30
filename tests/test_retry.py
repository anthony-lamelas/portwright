"""A blocked task can get more attempts after a harness fix (#112)."""

import json

from portwright.cli import main


def make_run(tmp_path, status="blocked"):
    control = tmp_path / "control"
    control.mkdir()
    (control / "board.json").write_text(json.dumps({"tasks": {"lexer": {
        "apis": ["lexer.tokenize"], "depends_on": [], "notes": "", "status": status,
        "attempts": 5, "failure": "gave up after 5 attempts", "claim": None}}}))
    (control / "run.json").write_text(json.dumps({"stopped": "tasks not finished", "phases_done": ["checks", "report"]}))
    return control


def test_retry_reopens_a_blocked_task_with_more_attempts(tmp_path):
    control = make_run(tmp_path)
    assert main(["retry", "--run-dir", str(tmp_path), "--task", "lexer", "--attempts", "3",
                 "--reason", "four attempts were spent on harness bug #111"]) == 0
    task = json.loads((control / "board.json").read_text())["tasks"]["lexer"]
    assert task["status"] == "pending" and task["attempts"] == 5 and task["extra_attempts"] == 3
    run = json.loads((control / "run.json").read_text())
    assert run["stopped"] is None and "report" not in run["phases_done"]
    assert "#111" in (control / "human_decisions.md").read_text()


def test_retry_refuses_a_task_that_is_not_blocked(tmp_path):
    control = make_run(tmp_path, status="merged")
    assert main(["retry", "--run-dir", str(tmp_path), "--task", "lexer", "--reason", "x"]) == 1
    assert json.loads((control / "board.json").read_text())["tasks"]["lexer"]["status"] == "merged"
