"""Judging an API only once the tasks it runs have merged (#131), and the worker guard
letting an approved standard-library module load (#130)."""

import json
import subprocess
import sys
import types
from pathlib import Path

from portwright import cli
from portwright.orchestrator import Porter
from portwright.scheduler import MERGED, TaskBoard

REPO = Path(__file__).resolve().parents[1]


def _porter(board, api=()):
    fake = types.SimpleNamespace(board=board, api=list(api))
    for name in ("_validate_plan", "_waiting_apis", "_judged_apis"):
        setattr(fake, name, types.MethodType(getattr(Porter, name), fake))
    return fake


def _board(tmp_path):
    board = TaskBoard(tmp_path / "board.json")
    board.add("core", ["Markdown", "markdown"], [], "", {"markdown": ["blocks", "inline"]})
    board.add("blocks", ["BlockParser"], ["core"])
    board.add("inline", ["InlinePattern"], ["core"])
    return board


def _merge(board, task_id):
    board.store.update(lambda data: data["tasks"][task_id].update(status=MERGED))


def test_an_api_is_judged_only_once_the_tasks_it_runs_have_merged(tmp_path):
    board = _board(tmp_path)
    porter = _porter(board)
    assert porter._judged_apis("core") == ["Markdown"]
    _merge(board, "core")
    assert porter._judged_apis("blocks") == ["Markdown", "BlockParser"]
    _merge(board, "blocks")
    # The last task it waits for is the one being gated: it is compared there.
    assert set(porter._judged_apis("inline")) == {"Markdown", "markdown", "BlockParser", "InlinePattern"}


def test_a_plan_cant_defer_to_itself_or_to_unknown_tasks(tmp_path):
    porter = _porter(_board(tmp_path), api=["a", "b"])
    plan = {"tasks": [
        {"id": "x", "apis": ["a"], "judge_later": {"a": ["x"], "b": ["y"]}},
        {"id": "y", "apis": ["b"], "depends_on": ["x"]},
    ]}
    problems = "\n".join(porter._validate_plan(plan))
    assert "waits for 'x', which isn't another task" in problems
    assert "names b, which isn't one of its APIs" in problems
    good = {"tasks": [{"id": "x", "apis": ["a"], "judge_later": {"a": ["y"]}}, {"id": "y", "apis": ["b"], "depends_on": ["x"]}]}
    assert porter._validate_plan(good) == []


def test_defer_reopens_a_blocked_task_and_tells_agents(tmp_path):
    control = tmp_path / "control"
    control.mkdir()
    (control / "board.json").write_text(json.dumps({"tasks": {
        "core": {"apis": ["markdown"], "depends_on": [], "notes": "", "status": "blocked", "attempts": 5,
                 "failure": "gave up after 5 attempts", "claim": None},
        "blocks": {"apis": ["B"], "depends_on": ["core"], "notes": "", "status": "pending", "attempts": 0,
                   "failure": "", "claim": None}}}))
    (control / "run.json").write_text(json.dumps({"stopped": "tasks not finished", "phases_done": ["report"]}))
    assert cli.main(["defer", "--run-dir", str(tmp_path), "--task", "core", "--until", "blocks",
                     "--reason", "it runs the parsers", "markdown"]) == 0
    core = json.loads((control / "board.json").read_text())["tasks"]["core"]
    assert core["status"] == "pending" and core["attempts"] == 0
    assert core["judge_later"] == {"markdown": ["blocks"]}
    assert "compares markdown only once blocks has merged" in (control / "human_decisions.md").read_text()
    assert json.loads((control / "run.json").read_text())["stopped"] is None


def test_the_guard_lets_importlib_metadata_load_but_still_refuses_forward_refs():
    script = (
        "from portwright.compare.worker import install_guard\n"
        "allow, violations = install_guard('/nonexistent')\n"
        "import importlib.metadata\n"
        "importlib.metadata.entry_points(group='markdown.extensions')\n"
        "import typing\n"
        "try:\n"
        "    typing.ForwardRef('__import__(\"os\")')\n"
        "except PermissionError:\n"
        "    print('refused')\n"
    )
    done = subprocess.run([sys.executable, "-c", script], cwd=REPO, capture_output=True, text=True, timeout=60)
    assert done.returncode == 0, done.stderr[-2000:]
    assert done.stdout.strip() == "refused"


def test_retry_reopens_a_blocked_task_whose_work_is_then_gated_first(tmp_path):
    """After a harness fix (#133): fresh attempts, and the last work is gated before any session."""
    control = tmp_path / "control"
    control.mkdir()
    (control / "board.json").write_text(json.dumps({"tasks": {
        "inline": {"apis": ["dequote"], "depends_on": [], "notes": "", "status": "blocked", "attempts": 5,
                   "failure": "gave up after 5 attempts", "claim": None, "gate_basis": "same"},
        "toc": {"apis": ["T"], "depends_on": [], "notes": "", "status": "pending", "attempts": 0,
                "failure": "", "claim": None}}}))
    (control / "run.json").write_text(json.dumps({"stopped": "tasks not finished", "phases_done": ["report"]}))
    assert cli.main(["retry", "--run-dir", str(tmp_path), "--task", "inline", "--reason", "checks' temp files now reach the port"]) == 0
    board = TaskBoard(control / "board.json")
    inline = board.tasks()["inline"]
    assert inline["status"] == "pending" and inline["attempts"] == 0 and inline["regate"]
    assert "retried after a harness fix" in (control / "human_decisions.md").read_text()
    assert json.loads((control / "run.json").read_text())["stopped"] is None
    try:
        cli.main(["retry", "--run-dir", str(tmp_path), "--task", "toc", "--reason", "x"])
    except SystemExit as stop:
        assert "isn't blocked" in str(stop)
    else:
        raise AssertionError("retried a task that wasn't blocked")

    # The gate basis is unchanged, yet the retried work is gated again, once.
    worktree = tmp_path / "worktrees" / "inline"
    worktree.mkdir(parents=True)
    gated = []
    fake = types.SimpleNamespace(
        board=board, config=types.SimpleNamespace(seed=0), _log=lambda text: None,
        _gate_basis=lambda: "same",
        workspaces=types.SimpleNamespace(worktrees=tmp_path / "worktrees", changed_since_branch=lambda path: True),
        _merge_task=lambda task_id, workspace, seed: gated.append(task_id) or "result",
    )
    regate = types.MethodType(Porter._regate_after_ruling, fake)
    assert regate("inline", board.tasks()["inline"]) == "result"
    assert regate("inline", board.tasks()["inline"]) is None
    assert gated == ["inline"]


def test_an_agent_previews_the_same_apis_its_gate_judges(tmp_path):
    """markdown's ext_extra blocked (#140): it was the last task core_markdown's deferred
    APIs waited for, so its gate judged them, but its agents' preview compared only
    ext_extra's own APIs. Five sessions saw no difference and changed nothing."""
    board = _board(tmp_path)
    _merge(board, "core")
    _merge(board, "blocks")
    porter = _porter(board)
    seen = {}

    class Stop(Exception):
        pass

    def agent(role, label, prompt, mounts, apis=None):
        seen["apis"] = apis
        raise Stop

    porter.config = types.SimpleNamespace(max_attempts=5, debugger_after=2)
    porter._regate_after_ruling = lambda task_id, task: None
    porter.workspaces = types.SimpleNamespace(create=lambda task_id: tmp_path / task_id)
    porter._task_prompt = lambda task_id, task, role: ""
    porter._port_mounts = lambda workspace, task_id: {}
    porter._agent = agent
    try:
        Porter._work_task(porter, "inline")
    except Stop:
        pass
    assert set(seen["apis"]) == {"Markdown", "markdown", "BlockParser", "InlinePattern"}


def test_the_prompt_names_deferred_apis_that_come_due_and_previews_unscoped(tmp_path):
    board = _board(tmp_path)
    _merge(board, "core")
    _merge(board, "blocks")
    porter = _porter(board)
    porter._due_apis = types.MethodType(Porter._due_apis, porter)
    assert porter._due_apis("inline") == {"markdown": "core"}
    assert porter._due_apis("blocks") == {}
    porter.config = types.SimpleNamespace(module="markdown")
    porter.paths = types.SimpleNamespace(public=tmp_path / "public")
    porter._vendor_note = lambda: ""
    prompt = Porter._task_prompt(porter, "inline", board.tasks()["inline"], "porter")
    assert "- markdown (core)" in prompt
    assert prompt.rstrip().endswith("python -m portwright.agent_check port")
