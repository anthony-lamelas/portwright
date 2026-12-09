"""Scheduling must stay correct when agents die, conflict, or hit usage limits."""

import subprocess
import threading
from types import SimpleNamespace

import pytest

from portwright.agents import LimitReached
from portwright.orchestrator import Porter
from portwright.scheduler import BLOCKED, CLAIMED, MERGED, PENDING, RETRY, TaskBoard, Workspaces, run_board


class Clock:
    def __init__(self):
        self.now = 1000.0

    def __call__(self):
        return self.now


def make_board(tmp_path, clock=None):
    return TaskBoard(tmp_path / "board.json", lease_seconds=100, clock=clock or Clock())


def test_tasks_start_only_after_dependencies_merge(tmp_path):
    board = make_board(tmp_path)
    board.add("a", ["x"])
    board.add("b", ["y"], ["a"])
    assert board.ready() == ["a"]
    assert board.claim("a", "w1")
    assert board.ready() == []
    board.finish("a", MERGED)
    assert board.ready() == ["b"]


def test_only_one_claimant_wins(tmp_path):
    board = make_board(tmp_path)
    board.add("a", [])
    wins = []
    threads = [threading.Thread(target=lambda n=n: wins.append(board.claim("a", f"w{n}"))) for n in range(20)]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join()
    assert sum(wins) == 1


def test_a_dead_agents_claim_expires_and_the_task_is_reassigned(tmp_path):
    clock = Clock()
    board = make_board(tmp_path, clock)
    board.add("a", [])
    assert board.claim("a", "dead-agent")
    assert board.tasks()["a"]["status"] == CLAIMED
    clock.now += 99
    assert board.ready() == []
    clock.now += 2
    assert board.ready() == ["a"]
    assert board.claim("a", "new-agent")


def test_state_survives_a_restart(tmp_path):
    board = make_board(tmp_path)
    board.add("a", [])
    board.finish("a", MERGED)
    assert make_board(tmp_path).tasks()["a"]["status"] == MERGED


def test_a_retry_counts_an_attempt_and_keeps_the_failure(tmp_path):
    board = make_board(tmp_path)
    board.add("a", [])
    board.claim("a", "w")
    board.finish("a", RETRY, "differs at x")
    task = board.tasks()["a"]
    assert (task["status"], task["attempts"], task["failure"]) == (PENDING, 1, "differs at x")


def test_parallel_board_runs_independent_tasks_at_once(tmp_path):
    board = make_board(tmp_path)
    for name in "abc":
        board.add(name, [])
    board.add("d", [], ["a", "b", "c"])
    barrier = threading.Barrier(3, timeout=10)
    order = []

    def worker(task_id):
        if task_id != "d":
            barrier.wait()  # fails unless all three really run together
        order.append(task_id)
        return MERGED

    run_board(board, worker, max_agents=3)
    assert order[-1] == "d"
    assert set(order) == set("abcd")


def test_sequential_board_runs_one_at_a_time(tmp_path):
    board = make_board(tmp_path)
    for name in "abc":
        board.add(name, [])
    active = []
    most = []

    def worker(task_id):
        active.append(task_id)
        most.append(len(active))
        active.remove(task_id)
        return MERGED

    run_board(board, worker, max_agents=1)
    assert max(most) == 1


def test_blocked_task_holds_only_its_dependents(tmp_path):
    board = make_board(tmp_path)
    board.add("bad", [])
    board.add("after-bad", [], ["bad"])
    board.add("other", [])
    run_board(board, lambda t: BLOCKED if t == "bad" else MERGED, max_agents=2)
    tasks = board.tasks()
    assert tasks["bad"]["status"] == BLOCKED
    assert tasks["after-bad"]["status"] == PENDING
    assert tasks["other"]["status"] == MERGED


def test_usage_limit_releases_the_task_without_using_an_attempt(tmp_path):
    board = make_board(tmp_path)
    board.add("a", [])

    def worker(_):
        raise LimitReached("limit")

    with pytest.raises(LimitReached):
        run_board(board, worker)
    task = board.tasks()["a"]
    assert (task["status"], task["attempts"]) == (PENDING, 0)


def test_a_crashing_worker_blocks_its_task_and_the_rest_continue(tmp_path):
    board = make_board(tmp_path)
    board.add("crash", [])
    board.add("fine", [])

    def worker(task_id):
        if task_id == "crash":
            raise ValueError("bug")
        return MERGED

    errors = []
    run_board(board, worker, max_agents=2, on_error=lambda t, e: errors.append(t))
    assert errors == ["crash"]
    assert board.tasks()["fine"]["status"] == MERGED


def git(repo, *args):
    return subprocess.run(
        ["git", "-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false", *args],
        cwd=repo, check=True, capture_output=True, text=True,
    ).stdout


@pytest.fixture
def workspaces(tmp_path):
    repo = tmp_path / "repo"
    repo.mkdir()
    git(repo, "init", "-q", "-b", "main")
    (repo / "a.txt").write_text("one\n")
    (repo / "b.txt").write_text("one\n")
    git(repo, "add", "-A")
    git(repo, "commit", "-qm", "start")
    return Workspaces(repo, tmp_path / "worktrees")


def always(path):
    return True, ""


def test_merge_requires_the_gate_to_pass(workspaces):
    path = workspaces.create("t1")
    (path / "a.txt").write_text("changed\n")
    assert workspaces.commit(path, "change")
    result = workspaces.merge("t1", path, lambda _: (False, "gate says no"))
    assert (result.merged, result.reason, result.detail) == (False, "gate", "gate says no")
    assert (workspaces.repo / "a.txt").read_text() == "one\n"
    assert workspaces.merge("t1", path, always).merged
    assert (workspaces.repo / "a.txt").read_text() == "changed\n"


def test_build_leftovers_in_main_dont_block_a_merge(workspaces):
    """Fuzzing builds in the main checkout and leaves an untracked Cargo.lock behind."""
    path = workspaces.create("t1")
    (path / "Cargo.lock").write_text("from the task\n")
    assert workspaces.commit(path, "add lock")
    (workspaces.repo / "Cargo.lock").write_text("left by a gate\n")
    assert workspaces.merge("t1", path, always).merged
    assert (workspaces.repo / "Cargo.lock").read_text() == "from the task\n"


def test_a_rejected_fix_reaches_the_next_debugger(workspaces, tmp_path):
    """The next round must see the earlier work and why it was rejected."""
    prompts, seen = [], []

    def agent(_role, task, prompt, _mounts):
        prompts.append(prompt)
        path = workspaces.worktrees / task
        seen.append((path / "a.txt").read_text())
        (path / "a.txt").write_text((path / "a.txt").read_text() + "fix\n")

    gate_results = iter([(False, "needs a second fix"), (True, "")])
    verdicts = iter([
        SimpleNamespace(passed=False, for_agent=lambda: "main fails"),
        SimpleNamespace(passed=False, for_agent=lambda: "main fails"),
        SimpleNamespace(passed=True),
    ])
    stub = SimpleNamespace(
        config=SimpleNamespace(fix_rounds=3), workspaces=workspaces, _agent=agent,
        _flush_regressions=lambda: None, _port_mounts=lambda *_: {}, _log=lambda _: None,
        _gate_full=lambda *_: next(gate_results), _target=lambda name: tmp_path / "targets" / name,
        paths=SimpleNamespace(control=tmp_path / "control"),
        _save_carry=lambda *_: None, _load_carry=lambda _: (None, ""),
    )
    stub._rounds_asking_a_person = lambda name, ignore=frozenset(): Porter._rounds_asking_a_person(stub, name, ignore)
    Porter._fix_until(stub, "x", lambda: next(verdicts), "Fix it.")

    assert seen == ["one\n", "one\nfix\n"]
    assert "needs a second fix" not in prompts[0]
    assert "needs a second fix" in prompts[1]
    assert (workspaces.repo / "a.txt").read_text() == "one\nfix\nfix\n"



def fix_loop_stub(workspaces, tmp_path, agent, rounds=5):
    stub = SimpleNamespace(
        config=SimpleNamespace(fix_rounds=rounds), workspaces=workspaces, _agent=agent,
        _flush_regressions=lambda: None, _port_mounts=lambda *_: {}, _log=lambda _: None,
        _gate_full=lambda *_: (False, "still failing"), _target=lambda name: tmp_path / "targets" / name,
        paths=SimpleNamespace(control=tmp_path / "control"),
    )
    stub._rounds_asking_a_person = lambda name, ignore=frozenset(): Porter._rounds_asking_a_person(stub, name, ignore)
    stub._grant_routine = lambda requests, failure: Porter._grant_routine(stub, requests, failure)
    stub._signatures = Porter._signatures
    stub._arbitrate_requests = lambda *args: False  # the arbiter holds everything
    stub._arbitrate = lambda *args: []
    from portwright.state import JsonStore
    stub.run_state = JsonStore(tmp_path / "control" / "run.json", {"fix_carry": {}})
    stub._save_carry = lambda name, revision, rejection: Porter._save_carry(stub, name, revision, rejection)
    stub._load_carry = lambda name: Porter._load_carry(stub, name)
    return stub


def test_a_fix_loop_stops_once_two_rounds_ask_a_person(workspaces, tmp_path):
    """#65: isodate's debuggers filed the same request for a person five rounds running."""
    from portwright.orchestrator import RunStopped

    sessions = []

    def agent(_role, task, _prompt, _mounts):
        sessions.append(task)
        (workspaces.worktrees / task / "a.txt").write_text(f"try {len(sessions)}\n")
        requests = tmp_path / "control" / "requests"
        requests.mkdir(parents=True, exist_ok=True)
        (requests / f"{task}-allow-sys.json").write_text('{"type": "shared_change", "reason": "needs sys"}')

    stub = fix_loop_stub(workspaces, tmp_path, agent)
    with pytest.raises(RunStopped, match="needs a person's decision, requested in 2 rounds"):
        Porter._fix_until(stub, "final_parity", lambda: SimpleNamespace(passed=False, for_agent=lambda: "fails"), "Fix it.")
    assert sessions == ["fix-final_parity-1", "fix-final_parity-2"]


def test_the_arbiter_answers_requests_so_the_fix_loop_goes_on(workspaces, tmp_path):
    """#102: what two debuggers asked a person for goes to the arbiter instead."""
    sessions, answered = [], []

    def agent(_role, task, _prompt, _mounts):
        sessions.append(task)
        (workspaces.worktrees / task / "a.txt").write_text(f"try {len(sessions)}\n")
        requests = tmp_path / "control" / "requests"
        requests.mkdir(parents=True, exist_ok=True)
        (requests / f"{task}-crate.json").write_text('{"type": "crate", "name": "aho-corasick", "reason": "fast"}')

    stub = fix_loop_stub(workspaces, tmp_path, agent, rounds=3)
    stub._arbitrate_requests = lambda situation, requests, failure, signatures=(): answered.append(requests) or True
    stub._fix_until = lambda *args, **kwargs: Porter._fix_until(stub, *args, **kwargs)
    with pytest.raises(Exception, match="still failing after 3 rounds"):
        Porter._fix_until(stub, "final_parity", lambda: SimpleNamespace(passed=False, for_agent=lambda: "fails"), "Fix it.")
    assert len(sessions) == 3, "answered requests don't stop the loop"
    assert len(answered) == 1 and "aho-corasick" in answered[0][0]


def test_a_resumed_fix_loop_continues_from_its_last_rejected_attempt(workspaces, tmp_path):
    """#121: dateutil's best final_parity attempt was rejected in the last round, and a resumed
    run would have started its debuggers from main again."""
    from portwright.orchestrator import RunStopped

    starts = []

    def agent(_role, task, prompt, _mounts):
        path = workspaces.worktrees / task
        starts.append((path / "a.txt").read_text() if (path / "a.txt").exists() else "")
        (path / "a.txt").write_text(f"{starts[-1]}round {task}\n")
        prompts.append(prompt)

    prompts = []
    stub = fix_loop_stub(workspaces, tmp_path, agent, rounds=2)
    never = lambda: SimpleNamespace(passed=False, for_agent=lambda: "fails")  # noqa: E731
    with pytest.raises(RunStopped):
        Porter._fix_until(stub, "final_parity", never, "Fix it.")
    saved = stub.run_state.read()["fix_carry"]["final_parity"]
    assert saved["revision"] and "still failing" in saved["rejection"]
    starts.clear()
    with pytest.raises(RunStopped):
        Porter._fix_until(stub, "final_parity", never, "Fix it.")  # the run resumed
    assert "round fix-final_parity-2" in starts[0], "the first new round starts from the last rejected attempt"
    assert "rejected that attempt" in prompts[-2]


def test_a_resumed_fix_loop_gates_its_kept_attempt_before_any_debugger(workspaces, tmp_path):
    """#127: pygments' kept final_parity attempt passed once a harness fix and an approval
    landed, but the resumed loop handed it to debuggers, whose edits broke it three times."""
    from portwright.orchestrator import RunStopped

    sessions = []

    def agent(_role, task, _prompt, _mounts):
        sessions.append(task)
        path = workspaces.worktrees / task
        (path / "a.txt").write_text(f"attempt {len(sessions)}\n")

    stub = fix_loop_stub(workspaces, tmp_path, agent, rounds=1)
    stub._arbitrate = lambda *args: []
    with pytest.raises(RunStopped):
        Porter._fix_until(stub, "final_parity", lambda: SimpleNamespace(passed=False, for_agent=lambda: "fails"), "Fix it.")
    assert sessions == ["fix-final_parity-1"]
    sessions.clear()
    stub._gate_full = lambda *_: (True, "")  # a person approved what was left
    landed = []
    verdicts = iter([SimpleNamespace(passed=False, for_agent=lambda: "fails"), SimpleNamespace(passed=True)])
    Porter._fix_until(stub, "final_parity", lambda: landed.append(1) or next(verdicts), "Fix it.")
    assert sessions == [], "no debugger touched the kept attempt"
    assert (workspaces.repo / "a.txt").read_text() == "attempt 1\n"
    assert "final_parity" not in stub.run_state.read()["fix_carry"]


def test_requests_from_before_a_resume_dont_stop_the_loop_again(workspaces, tmp_path):
    from portwright.orchestrator import RunStopped

    requests = tmp_path / "control" / "requests"
    requests.mkdir(parents=True)
    for n in (1, 2, 3):  # filed before a person granted something and resumed the run
        (requests / f"fix-final_parity-{n}-allow-sys.json").write_text("{}")
    sessions = []

    def agent(_role, task, _prompt, _mounts):
        sessions.append(task)
        (workspaces.worktrees / task / "a.txt").write_text(f"try {len(sessions)}\n")

    stub = fix_loop_stub(workspaces, tmp_path, agent, rounds=3)
    with pytest.raises(RunStopped, match="still failing after 3 rounds"):
        Porter._fix_until(stub, "final_parity", lambda: SimpleNamespace(passed=False, for_agent=lambda: "fails"), "Fix it.")
    assert len(sessions) == 3

def test_non_conflicting_parallel_work_both_merge_after_rebasing(workspaces):
    first = workspaces.create("t1")
    second = workspaces.create("t2")
    (first / "a.txt").write_text("from t1\n")
    (second / "b.txt").write_text("from t2\n")
    workspaces.commit(first, "t1")
    workspaces.commit(second, "t2")
    seen = []

    def gate(path):
        seen.append((path / "a.txt").read_text())
        return True, ""

    assert workspaces.merge("t1", first, gate).merged
    assert workspaces.merge("t2", second, gate).merged
    assert seen[1] == "from t1\n", "the gate must run on top of work merged earlier"
    assert (workspaces.repo / "b.txt").read_text() == "from t2\n"


def test_forced_merge_conflict_is_reported_and_leaves_main_clean(workspaces):
    first = workspaces.create("t1")
    second = workspaces.create("t2")
    (first / "a.txt").write_text("from t1\n")
    (second / "a.txt").write_text("from t2\n")
    workspaces.commit(first, "t1")
    workspaces.commit(second, "t2")
    assert workspaces.merge("t1", first, always).merged
    result = workspaces.merge("t2", second, always)
    assert (result.merged, result.reason) == (False, "conflict")
    assert (workspaces.repo / "a.txt").read_text() == "from t1\n"
    assert git(second, "status", "--short") == ""
    # The task now sits on main with the clash marked, so the agent can fix it by editing.
    assert "a.txt" in result.detail
    marked = (second / "a.txt").read_text()
    assert "<<<<<<<" in marked and "from t1" in marked and "from t2" in marked
    (second / "a.txt").write_text("from t1\nfrom t2\n")
    workspaces.commit(second, "resolve")
    assert workspaces.merge("t2", second, always).merged
    assert (workspaces.repo / "a.txt").read_text() == "from t1\nfrom t2\n"


def test_nothing_to_commit_is_reported(workspaces):
    path = workspaces.create("t1")
    assert not workspaces.commit(path, "nothing")
    assert not workspaces.changed_since_branch(path)


def test_resume_keeps_existing_worktree_contents(workspaces):
    path = workspaces.create("t1")
    (path / "work.txt").write_text("partial")
    again = workspaces.create("t1")
    assert (again / "work.txt").read_text() == "partial"


def test_a_resumed_run_frees_claims_left_by_a_dead_run(tmp_path):
    board = TaskBoard(tmp_path / "board.json")
    board.add("a", ["f"])
    assert board.claim("a", "dead-worker")
    assert board.ready() == []  # still held for the whole lease
    board.release_all()
    assert board.ready() == ["a"]


def test_a_merge_conflict_doesnt_use_up_an_attempt(tmp_path):
    from portwright.scheduler import BLOCKED, CONFLICT, MAX_CONFLICTS, PENDING

    board = make_board(tmp_path)
    board.add("a", ["x"])
    for _ in range(MAX_CONFLICTS):
        assert board.claim("a", "w")
        board.finish("a", CONFLICT, "conflict in lib.rs")
        assert board.tasks()["a"]["status"] == PENDING
    assert board.tasks()["a"]["attempts"] == 0
    assert board.claim("a", "w")
    board.finish("a", CONFLICT, "conflict in lib.rs")
    assert board.tasks()["a"]["status"] == BLOCKED, "endless races still stop"


def test_commit_before_scaffold_never_reaches_an_enclosing_repository(tmp_path):
    """A run that stops at intake has no port repository yet. Its report commit must not
    land in a repository above it, such as the checkout the run directory lives in (#105)."""
    outer = tmp_path / "outer"
    port = outer / "runs" / "lib" / "port"
    port.mkdir(parents=True)
    subprocess.run(["git", "init", "-q", str(outer)], check=True)
    (outer / "mine.txt").write_text("someone else's work\n")
    (port / "CONFORMANCE.md").write_text("report\n")
    workspaces = Workspaces(port, tmp_path / "worktrees")
    assert workspaces.commit(port, "Add conformance report") is False
    staged = subprocess.run(["git", "-C", str(outer), "status", "--porcelain"], capture_output=True, text=True).stdout
    assert "A " not in staged
    assert subprocess.run(["git", "-C", str(outer), "rev-parse", "HEAD"], capture_output=True).returncode != 0


def test_a_resumed_run_puts_back_checks_a_stop_left_half_changed(tmp_path):
    """#135: a stop cut pygments' strengthen stage short twice, leaving the test writer's
    unvalidated test_strengthen.py in the locked checks, so the resumed run failed integrity."""
    from portwright.gates.integrity import hash_tree
    from portwright.state import JsonStore

    checks = tmp_path / "checks"
    checks.mkdir()
    (checks / "test_a.py").write_text("def test_a(): pass\n")
    before = tmp_path / "build" / "checks-before" / "strengthen"
    before.parent.mkdir(parents=True)
    import shutil
    shutil.copytree(checks, before)
    logs = []
    stub = SimpleNamespace(paths=SimpleNamespace(checks=checks, build=tmp_path / "build"), _log=logs.append,
                           run_state=JsonStore(tmp_path / "run.json", {"checks_hash": hash_tree(checks)}))
    (checks / "test_strengthen.py").write_text("def test_new(): pass\n")  # the stop came here
    Porter._undo_interrupted_check_change(stub)
    assert not (checks / "test_strengthen.py").exists()
    assert hash_tree(checks) == stub.run_state.read()["checks_hash"]
    assert logs and "strengthen" in logs[0]

    # A snapshot that isn't the locked state is never put back.
    (checks / "test_a.py").write_text("def test_a(): assert 1\n")
    (before / "test_a.py").write_text("def test_a(): assert 2\n")
    Porter._undo_interrupted_check_change(stub)
    assert (checks / "test_a.py").read_text() == "def test_a(): assert 1\n"


def test_hardening_resumes_where_a_stop_left_it(tmp_path, monkeypatch):
    """#139: each container restart sent pygments' hardening back to cycle 1, and a
    restart came every hour or two while a cycle takes about two and a half."""
    import portwright.orchestrator as orchestrator
    from portwright.state import JsonStore

    checks = tmp_path / "checks"
    checks.mkdir()
    (checks / "test_a.py").write_text("def test_a(): pass\n")
    calls = []
    passed = SimpleNamespace(passed=True, details={})

    class Stop(Exception):
        pass

    stop_at = {"mutation": 2}
    runs = {"mutation": 0}

    def mutation(*args, **kwargs):
        runs["mutation"] += 1
        cycle = runs["mutation"]
        calls.append(f"mutation{cycle}")
        if stop_at.get("mutation") == cycle:
            raise Stop()
        return SimpleNamespace(passed=True, details={"missed": [{"mutant": cycle}]})

    monkeypatch.setattr(orchestrator, "mutation_gate", mutation)
    monkeypatch.setattr(orchestrator.resources, "remove_tree", lambda *_: None)
    main = {"rev": "abc"}
    stub = SimpleNamespace(
        config=SimpleNamespace(harden_cycles=3, seed=0, hard_examples=10, mutation_sample=5, mutation_minimum=0.6),
        paths=SimpleNamespace(checks=checks, build=tmp_path / "build", port=tmp_path / "port"),
        run_state=JsonStore(tmp_path / "run.json", {"approved_differences": []}),
        workspaces=SimpleNamespace(branch="main", _git=lambda *a, **k: SimpleNamespace(stdout=main["rev"])),
        reference={}, py_crate="py", _log=lambda _: None,
        _flush_regressions=lambda: None, _add_fuzz_targets=lambda: None,
        _fix_until=lambda name, *_: calls.append(name), _verify_main=lambda **_: passed,
        _record=lambda result, *_: result, _holdout_gate=lambda: calls.append("holdout") or passed,
        _fuzz=lambda: calls.append("fuzz") or passed, _target=lambda name: tmp_path / name,
        _drop_target=lambda *_: None, _strengthen=lambda missed: calls.append("strengthen"),
        _rust_coverage=lambda: passed, _review=lambda *_: calls.append("review"),
    )
    for name in ("_harden_key", "_harden_at", "_harden_step", "_harden_step_done"):
        setattr(stub, name, getattr(Porter, name).__get__(stub))
    with pytest.raises(Stop):
        Porter._phase_harden(stub)
    assert calls == ["long1", "holdout", "fuzz", "mutation1", "strengthen", "long2", "holdout", "fuzz", "mutation2"]

    calls.clear()
    stop_at.clear()
    Porter._phase_harden(stub)  # resumed: cycle 1 and cycle 2's passed steps are not run again
    assert calls[:2] == ["mutation3", "strengthen"], calls
    assert calls[2:6] == ["long3", "holdout", "fuzz", "mutation4"], calls

    # A step that passed on another main revision runs again.
    stub.run_state.update(lambda d: d.update(harden_progress={"cycle": 2, "steps": {"long": {"key": "old:x"}}}))
    calls.clear()
    Porter._phase_harden(stub)
    assert calls[0] == "long2"
