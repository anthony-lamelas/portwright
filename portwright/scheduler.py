"""Decides what runs when. Plain code does this, not a manager agent.

Runs one task at a time by default. With ``max_agents`` above 1, tasks that don't
depend on each other run at once, each in its own git worktree. Finished work goes
through a one-at-a-time merge queue, because two changes that pass separately can
still break when combined.
"""

from __future__ import annotations

import subprocess
import threading
import time
import uuid
from concurrent.futures import FIRST_COMPLETED, ThreadPoolExecutor, wait
from dataclasses import dataclass
from pathlib import Path

from portwright.agents import LimitReached
from portwright.state import JsonStore

PENDING = "pending"
CLAIMED = "claimed"
MERGED = "merged"
BLOCKED = "blocked"
RETRY = "retry"
CONFLICT = "conflict"  # retry after a merge conflict, which isn't the agent's failure
MAX_CONFLICTS = 6


class TaskBoard:
    """Tracks every task, and survives crashes because it lives on disk."""

    def __init__(self, path: str | Path, lease_seconds: float = 3 * 60 * 60, clock=time.time):
        self.store = JsonStore(path, {"tasks": {}})
        self.lease_seconds = lease_seconds
        self.clock = clock

    def add(self, task_id: str, apis: list[str], depends_on: list[str] | None = None, notes: str = "",
            judge_later: dict[str, list[str]] | None = None) -> None:
        def change(data):
            task = {"apis": apis, "depends_on": depends_on or [], "notes": notes,
                    "status": PENDING, "attempts": 0, "failure": "", "claim": None}
            if judge_later:
                task["judge_later"] = judge_later
            data["tasks"].setdefault(task_id, task)
        self.store.update(change)

    def tasks(self) -> dict:
        return self.store.read()["tasks"]

    def _expire(self, data) -> None:
        for task in data["tasks"].values():
            if task["status"] == CLAIMED and task["claim"]["expires"] <= self.clock():
                task["status"] = PENDING
                task["claim"] = None

    def ready(self) -> list[str]:
        """List tasks whose dependencies have merged and that nobody holds."""
        found = []

        def change(data):
            self._expire(data)
            for task_id, task in sorted(data["tasks"].items()):
                dependencies = (data["tasks"].get(dep, {}).get("status") for dep in task["depends_on"])
                if task["status"] == PENDING and all(status == MERGED for status in dependencies):
                    found.append(task_id)
        self.store.update(change)
        return found

    def claim(self, task_id: str, owner: str) -> bool:
        """Take a task. Exactly one caller wins, and the claim expires if its owner dies."""
        won = []

        def change(data):
            self._expire(data)
            task = data["tasks"][task_id]
            if task["status"] == PENDING:
                task["status"] = CLAIMED
                task["claim"] = {"owner": owner, "expires": self.clock() + self.lease_seconds}
                won.append(True)
        self.store.update(change)
        return bool(won)

    def finish(self, task_id: str, status: str, failure: str = "") -> None:
        def change(data):
            task = data["tasks"][task_id]
            task["claim"] = None
            if status == RETRY:
                task["status"] = PENDING
                task["attempts"] += 1
                task["failure"] = failure
            elif status == CONFLICT:
                # Parallel tasks often append to the same module list. Losing that race
                # isn't a failed attempt, but endless races still have to stop.
                task["conflicts"] = task.get("conflicts", 0) + 1
                task["status"] = BLOCKED if task["conflicts"] > MAX_CONFLICTS else PENDING
                task["failure"] = failure
            else:
                task["status"] = status
                if failure:
                    task["failure"] = failure
        self.store.update(change)

    def release(self, task_id: str) -> None:
        """Give a task back without using up an attempt, as when a usage limit hits."""
        def change(data):
            task = data["tasks"][task_id]
            if task["status"] == CLAIMED:
                task["status"] = PENDING
                task["claim"] = None
        self.store.update(change)

    def release_all(self) -> None:
        """Free every claim. Only one orchestrator runs per run, so at startup any claim
        belongs to a run that died, and waiting out its lease would stall the resume."""
        def change(data):
            for task in data["tasks"].values():
                if task["status"] == CLAIMED:
                    task["status"] = PENDING
                    task["claim"] = None
        self.store.update(change)

    def unfinished(self) -> dict:
        return {k: v for k, v in self.tasks().items() if v["status"] != MERGED}

    def note(self, task_id: str, **fields) -> None:
        """Keep harness bookkeeping on a task, beside its status."""
        self.store.update(lambda data: data["tasks"][task_id].update(fields))


def recover_landed(board: TaskBoard, workspaces: "Workspaces") -> list[str]:
    """Mark tasks merged whose work reached main before a stop kept the board from
    saying so. Returns those tasks, so their leftovers can be cleaned up."""
    recovered = []
    for task_id, task in board.tasks().items():
        if task["status"] != MERGED and workspaces.landed(task_id):
            board.finish(task_id, MERGED)
            recovered.append(task_id)
        if task_id in recovered or task["status"] == MERGED:
            workspaces.forget_landing(task_id)
    return recovered


def run_board(board: TaskBoard, worker, *, max_agents: int = 1, on_error=None) -> None:
    """Run tasks until none can start. ``worker(task_id)`` returns merged, retry, or blocked.

    If a usage limit hits, running tasks finish, nothing new starts, and the limit is
    raised so the run can pause and resume later.
    """
    pool = ThreadPoolExecutor(max_workers=max_agents)
    limit: LimitReached | None = None
    running = {}
    try:
        while True:
            if limit is None:
                for task_id in board.ready():
                    if len(running) >= max_agents:
                        break
                    if board.claim(task_id, f"worker-{uuid.uuid4().hex[:6]}"):
                        running[pool.submit(worker, task_id)] = task_id
            if not running:
                break
            finished, _ = wait(running, return_when=FIRST_COMPLETED)
            for future in finished:
                task_id = running.pop(future)
                try:
                    result = future.result()
                    if isinstance(result, tuple):
                        board.finish(task_id, result[0], result[1])
                    else:
                        board.finish(task_id, result)
                except LimitReached as error:
                    board.release(task_id)
                    limit = error
                except Exception as error:  # a harness error shouldn't kill other tasks
                    if on_error:
                        on_error(task_id, error)
                    board.finish(task_id, BLOCKED, f"harness error: {error}")
    except BaseException:
        # A pause or shutdown: SIGTERM becomes SystemExit here. Leaving a ``with`` block
        # would first wait for every running task's session and gate (#132), so return at
        # once. The caller's cleanup stops the containers, the running tasks' claims
        # expire, and nothing the abandoned workers return reaches the board.
        pool.shutdown(wait=False, cancel_futures=True)
        raise
    pool.shutdown(wait=True)
    if limit is not None:
        raise limit


@dataclass
class MergeResult:
    merged: bool
    reason: str = ""  # conflict or gate
    detail: str = ""


class Workspaces:
    """Gives each task its own git worktree, and merges finished work in a queue."""

    def __init__(self, repo: str | Path, worktrees: str | Path, branch: str = "main"):
        self.repo = Path(repo).resolve()
        self.worktrees = Path(worktrees).resolve()
        self.branch = branch
        self._merge_lock = threading.Lock()

    def _git(self, *args, cwd=None, check=True) -> subprocess.CompletedProcess:
        """Run git as the harness, on the host.

        Agents can write anything in their worktree, including its ``.git`` file. If
        git discovered the repository from there, an agent could swap in a ``.git``
        folder whose hooks, fsmonitor or config the harness would then run on the host.
        So in a worktree, git is pointed at the worktree's own record inside the main
        repository, which agents can't reach, and hooks and fsmonitor are off everywhere.
        """
        if cwd is not None and Path(cwd).resolve() != self.repo:
            location = [f"--git-dir={self._admin_dir(cwd)}", f"--work-tree={Path(cwd).resolve()}"]
        else:
            # Name the main repository's own .git, so git never goes looking upward: before
            # the port is scaffolded there is no .git here, and a discovered parent
            # repository (the checkout the run lives in) would get the commit (#105).
            location = [f"--git-dir={self.repo / '.git'}", f"--work-tree={self.repo}"]
        return subprocess.run(
            ["git", *location, "-c", "core.hooksPath=/dev/null", "-c", "core.fsmonitor=false",
             "-c", "user.name=portwright", "-c", "user.email=portwright@users.noreply.github.com",
             "-c", "commit.gpgsign=false", *args],
            cwd=cwd or self.repo, capture_output=True, text=True, check=check,
        )

    def _admin_dir(self, worktree) -> Path:
        """Find git's record of ``worktree`` in the main repository, without reading
        anything inside the worktree itself."""
        expected = Path(worktree).resolve() / ".git"
        for record in sorted((self.repo / ".git" / "worktrees").glob("*/gitdir")):
            if Path(record.read_text().strip()).resolve() == expected:
                return record.parent
        raise RuntimeError(f"{worktree} isn't a worktree of {self.repo}")

    def create(self, name: str, start: str | None = None) -> Path:
        """Make a worktree from the main branch, or from ``start`` to continue earlier work."""
        path = self.worktrees / name
        if path.exists():  # resuming after a crash: keep any work already there
            return path
        self._git("worktree", "prune")
        self._git("worktree", "add", "--force", "-B", f"task/{name}", str(path), start or self.branch)
        return path

    def revision(self, path: str | Path) -> str:
        return self._git("rev-parse", "HEAD", cwd=path).stdout.strip()

    def keep(self, revision: str) -> None:
        """Stop git from garbage-collecting a rejected commit that later work builds on."""
        self._git("update-ref", "refs/portwright/last-rejected", revision)

    def commit(self, path: str | Path, message: str) -> bool:
        """Commit everything in a worktree. Returns False if nothing changed, or if the
        port isn't a repository yet (a run that stopped at intake)."""
        if Path(path).resolve() == self.repo and not (self.repo / ".git").exists():
            return False
        self._git("add", "-A", cwd=path)
        if self._git("diff", "--cached", "--quiet", cwd=path, check=False).returncode == 0:
            return False
        self._git("commit", "-qm", message, cwd=path)
        return True

    def added_lines(self, path: str | Path, *, under: str = "crates", suffix: str = ".rs") -> dict[str, set[int]]:
        """Lines the worktree's commits add since main, by file: ``{file: {line numbers}}``."""
        diff = self._git(
            "diff", "--unified=0", "--no-color", "--no-ext-diff", f"{self.branch}...HEAD", "--", under, cwd=path,
        ).stdout
        added: dict[str, set[int]] = {}
        current = None
        for line in diff.splitlines():
            if line.startswith("+++ "):
                name = line[4:].removeprefix("b/")
                current = added.setdefault(name, set()) if name.endswith(suffix) else None
            elif line.startswith("@@") and current is not None:
                # @@ -a,b +c,d @@: d lines starting at c (d omitted means 1)
                new = line.split(" ")[2].lstrip("+")
                start, _, count = new.partition(",")
                current.update(range(int(start), int(start) + (int(count) if count else 1)))
        return {name: lines for name, lines in added.items() if lines}

    def changed_since_branch(self, path: str | Path) -> bool:
        ahead = self._git("rev-list", "--count", f"{self.branch}..HEAD", cwd=path).stdout.strip()
        return ahead != "0"

    def merge(self, name: str, path: str | Path, gate) -> MergeResult:
        """Rebase on the latest work, rerun the gate there, and only then merge."""
        with self._merge_lock:
            rebased = self._git("rebase", self.branch, cwd=path, check=False)
            if rebased.returncode != 0:
                self._git("rebase", "--abort", cwd=path, check=False)
                return MergeResult(False, "conflict", self._leave_conflicts(name, path))
            ok, detail = gate(Path(path))
            if not ok:
                return MergeResult(False, "gate", detail)
            # Only the harness writes in the main checkout, and gates that build there
            # (fuzzing writes fuzz/Cargo.lock) can leave untracked files that block the
            # merge. Ignored caches such as target/ stay.
            self._git("clean", "-fdq")
            # Mark what is about to land. The board records "merged" later, in another
            # file, so a stop in between used to leave a merged task pending (open item K).
            self._git("update-ref", self._landing_ref(name), self.revision(path))
            self._git("merge", "--ff-only", "-q", f"task/{name}")
            return MergeResult(True)

    @staticmethod
    def _landing_ref(name: str) -> str:
        return f"refs/portwright/landing/{name}"

    def landed(self, name: str) -> bool:
        """Whether work for ``name`` passed its gate and reached main, even if the
        process stopped before anything else recorded it."""
        marker = self._git("rev-parse", "-q", "--verify", self._landing_ref(name), check=False).stdout.strip()
        if not marker:
            return False
        return self._git("merge-base", "--is-ancestor", marker, self.branch, check=False).returncode == 0

    def forget_landing(self, name: str) -> None:
        self._git("update-ref", "-d", self._landing_ref(name), check=False)

    def _leave_conflicts(self, name: str, path) -> str:
        """Move the task onto the latest main, with any conflicts left as markers.

        Agents can't run git on the shared repository from their sandbox, so a task
        that was only told "rebase" conflicted again every attempt. Now its branch
        starts from main, its work is merged back in, and conflicting hunks are
        committed with ``<<<<<<<`` markers for the next session to resolve.
        """
        before = self._git("rev-parse", "HEAD", cwd=path).stdout.strip()
        self._git("update-ref", f"refs/portwright/before-conflict/{name}", before)
        self._git("reset", "-q", "--hard", self.branch, cwd=path)
        merged = self._git("merge", "--squash", before, cwd=path, check=False)
        conflicted = self._git("diff", "--name-only", "--diff-filter=U", cwd=path).stdout.split()
        self._git("add", "-A", cwd=path)
        self._git("commit", "-qm", f"{name}: merged onto main; resolve conflict markers", "--allow-empty", cwd=path)
        if not conflicted:
            return "Your work was moved onto the latest main without conflicts."
        return (
            "Your work was moved onto the latest main. These files have git conflict markers "
            "(<<<<<<< ======= >>>>>>>) where your changes and work merged since overlap. Edit each one "
            "to keep both sides, and remove every marker:\n" + "\n".join(f"- {f}" for f in conflicted)
            + "\n\n" + (merged.stdout + merged.stderr)[-1000:]
        )

    def discard(self, name: str) -> None:
        path = self.worktrees / name
        self._git("worktree", "remove", "--force", str(path), check=False)
        self._git("worktree", "prune", check=False)
        self._git("branch", "-D", f"task/{name}", check=False)

    def head(self) -> str:
        return self._git("rev-parse", self.branch).stdout.strip()
