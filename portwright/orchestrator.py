"""Runs a port from start to finish. Agents do the writing, and this code judges it."""

from __future__ import annotations

import hashlib
import json
import os
import re
import shutil
import subprocess
import time
from dataclasses import dataclass, field
from pathlib import Path

from portwright import arbiter, resources
from portwright.agents import AgentResult, AgentSession, Backend, LimitReached
from portwright.evaluation import Project, Verification, add_regressions, differential_for, verify
from portwright.gates import GateResult
from portwright.gates.bench import load_benchmarks, performance_gate, run_benchmarks, run_native_benchmarks, speedups
from portwright.gates.canaries import canary_gate, confirm_written_canaries, load_written_canaries
from portwright.gates.coverage import coverage_gate, new_code_coverage, rust_coverage
from portwright.gates.differential import self_comparison_gate
from portwright.gates.fuzz import fuzz_gate
from portwright.gates.integrity import hash_tree
from portwright.gates.license import is_permissive, license_files
from portwright.gates.mutation import mutation_gate
from portwright.gates.plain_replay import plain_replay_gate
from portwright.gates.rust_quality import count_rust_lines, count_rust_lines_file
from portwright.gates.upstream_tests import absolutize_package_imports, strip_holdouts, upstream_gate
from portwright.intake import write_build_time_files
from portwright.manifest import extract_api
from portwright.report import write_report
from portwright.scaffold import PACKAGE_ROOT_DIR, crate_names, init_repo, package_root, package_root_path, write_scaffold
from portwright.scheduler import (
    BLOCKED, CONFLICT, MERGED, RETRY, MergeResult, TaskBoard, Workspaces, recover_landed, run_board,
)
from portwright.state import JsonStore, RunPaths, append_capped, atomic_write

PHASES = ["intake", "checks", "design", "port", "harden", "fix_review", "cleanup", "performance", "final_review", "report"]


def report_section(text: str, title: str) -> list[str]:
    """The bullet lines of one section of a CONFORMANCE.md, without their dashes."""
    match = re.search(rf"^## {re.escape(title)}\n(.*?)(?=^## |\Z)", text, re.S | re.M)
    if not match:
        return []
    return [line[2:].strip() for line in match.group(1).splitlines() if line.startswith("- ")]


def _ranges(lines: list[int]) -> str:
    """``[1, 2, 3, 7]`` as ``1-3, 7``."""
    spans: list[list[int]] = []
    for line in lines:
        if spans and line == spans[-1][1] + 1:
            spans[-1][1] = line
        else:
            spans.append([line, line])
    text = ", ".join(f"{a}-{b}" if a != b else f"{a}" for a, b in spans[:20])
    return text + (", ..." if len(spans) > 20 else "")


def _tests_inside(package: Path, tests: Path) -> set[Path]:
    """The tests path, if it sits inside the package folder, so intake leaves it out."""
    tests = tests.resolve()
    return {tests} if tests != package.resolve() and tests.is_relative_to(package.resolve()) else set()


class RunStopped(RuntimeError):
    """The run can't honestly continue. The report says why."""


@dataclass
class Config:
    lib: str
    module: str
    source: Path
    package_path: str
    tests_path: str
    url: str
    run_dir: Path
    # Starting values. The planted-bug minimum gets reset from the first real library.
    # Set from the first real run: parse's checks caught 92% of planted bugs.
    canary_minimum: float = 0.85
    canary_sample: int | None = 150
    canary_examples: int = 100
    coverage_minimum: float = 80.0
    check_rounds: int = 3
    design_rounds: int = 2
    max_attempts: int = 5
    debugger_after: int = 2
    fix_rounds: int = 5
    harden_cycles: int = 3
    max_agents: int = 1
    examples: int = 150
    hard_examples: int = 1000
    holdout_fraction: float = 0.2
    fuzz_seconds: int = 120
    mutation_sample: int = 40
    mutation_minimum: float = 0.6
    performance_rounds: int = 3
    max_turns: int = 250
    session_timeout: float = 2 * 60 * 60
    model: str | None = None
    seed: int = 20261101
    # Hand-written planted bugs, relative to ``source``. Never shown to agents.
    canaries_path: str | None = None
    # One line for the report, such as what the original really is for a shim.
    reference_note: str = ""
    # Finished Rust crates this port may use: name -> crate directory. Copied into
    # vendor/<name> and frozen, so the port ships with exactly what it was checked against.
    vendor: dict = field(default_factory=dict)
    # Earlier code agents may start from: name -> directory, copied to seed/<name>.
    # Unlike vendored crates it isn't frozen or built; it has to earn its place through the gates.
    seed_crates: dict = field(default_factory=dict)
    # For ports of Python's built-ins: the PyO3 layer may only convert values and raise
    # exceptions, so it can't hand the work back to CPython.
    strict_bindings: bool = False
    # A task whose new Rust the checks barely run did work no gate checked (#11). It is
    # rejected when it adds at least this many instrumented lines and the checks run
    # less than this share of them. 0 turns the check off.
    task_coverage_minimum: float = 30.0
    task_coverage_lines: int = 50
    # Review the library for inputs that reach behavior outside its own code before the
    # checks phase. Always on for shims (strict_bindings); any run can ask for it.
    domain_review: bool = False
    # Standard answers to questions every run raised (portwright/default_rulings.md).
    # They go into every prompt, below a person's own rulings, which override them.
    default_rulings: bool = True
    # tools/dependents/<name>.json: real projects' tests, run against a drop-in wheel of
    # the finished port as the drop_in gate. Their tests run on the host, unsandboxed.
    dependents: str = ""
    # Other Python versions to compare on at the end, such as ["3.13"]: the port is built
    # for each, and the original runs on the same version. Agents work on one version,
    # so differences here go to the report for a person, not to a debugger.
    also_python: list = field(default_factory=list)
    # Strict bindings build against the image's patched PyO3 (open item AB). New strict
    # runs turn it on; runs and ports from before keep the stock PyO3.
    strict_pyo3: bool = False
    # How many times a run may have the arbiter decide what it used to stop for: the
    # domain review, frozen files, crates, differences (#102). 0 stops for a person instead.
    arbitrations: int = 12
    # A published port to start from (#260): its crates, locked checks, approved
    # differences and rulings, instead of writing checks, planning and porting again.
    adopt: str = ""


DEFAULT_RULINGS = Path(__file__).with_name("default_rulings.md")


class Porter:
    def __init__(self, config: Config, backend: Backend):
        self.config = config
        self.backend = backend
        self.paths = RunPaths(Path(config.run_dir).resolve())
        self.paths.create()
        self.run_state = JsonStore(
            self.paths.control / "run.json",
            {"phases_done": [], "gates": {}, "usage": {}, "sessions": 0, "stopped": None,
             "approved_differences": [], "approved_crates": [], "shared": {}, "rejected": []},
        )
        self.board = TaskBoard(self.paths.control / "board.json")
        self.workspaces = Workspaces(self.paths.port, self.paths.worktrees)
        self.core_crate, self.py_crate = crate_names(config.lib)

    # ---------------------------------------------------------------- run loop

    def run(self) -> dict:
        """Run every unfinished phase. Safe to call again after any interruption."""
        self._adopt_package_root()
        self._settle_interrupted_checks_change()
        for phase in PHASES:
            state = self.run_state.read()
            if phase in state["phases_done"]:
                continue
            if state["stopped"] and phase != "report":
                continue
            self._log(f"phase {phase}")
            try:
                getattr(self, f"_phase_{phase}")()
            except RunStopped as stop:
                self._log(f"stopped: {stop}")
                self.run_state.update(lambda d: d.update(stopped=str(stop)))
                continue
            self.run_state.update(lambda d: d["phases_done"].append(phase))
        return self.run_state.read()

    def _adopt_package_root(self) -> None:
        """Give a port scaffolded before #120 the harness's package root, so a resumed run
        can match the original's package root too, and bring an older copy of it up to date
        (#129: the streams hook). It changes nothing a port exposes until the port lists
        names in __wrapper_names__ or defines the hooks."""
        port = self.paths.port
        pyproject = port / "crates" / self.py_crate / "pyproject.toml"
        if not pyproject.is_file() or not (port / ".git").exists():
            return
        relative = package_root_path(self.py_crate, self.config.module)
        root = port / relative
        text = pyproject.read_text(encoding="utf-8")
        current = package_root(self.config.module)
        if (root.is_file() and root.read_text(encoding="utf-8") == current
                and re.search(r"(?m)^python-source\s*=", text)):
            return
        verb = "update" if root.is_file() else "add"
        root.parent.mkdir(parents=True, exist_ok=True)
        root.write_text(current, encoding="utf-8")
        if not re.search(r"(?m)^python-source\s*=", text):
            line = f'python-source = "{PACKAGE_ROOT_DIR}"'
            if re.search(r"(?m)^\[tool\.maturin\][ \t]*$", text):
                text = re.sub(r"(?m)^(\[tool\.maturin\][ \t]*)$", lambda m: m.group(1) + "\n" + line, text, count=1)
            else:
                text = text.rstrip("\n") + f"\n\n[tool.maturin]\n{line}\n"
            pyproject.write_text(text, encoding="utf-8")
        identity = ["-c", "user.name=portwright", "-c", "user.email=portwright@users.noreply.github.com", "-c", "commit.gpgsign=false"]
        changed = [relative, pyproject.relative_to(port).as_posix()]
        subprocess.run(["git", *identity, "add", "--", *changed], cwd=port, check=True, capture_output=True)
        subprocess.run(["git", *identity, "commit", "-qm", f"Portwright: {verb} the package root (#120, #129)"], cwd=port,
                       check=True, capture_output=True)
        # A frozen pyproject keeps its freeze, at its new contents.
        frozen = {name: hashlib.sha256((port / name).read_bytes()).hexdigest()
                  for name in changed if name in self.run_state.read().get("shared", {})}
        if frozen:
            self.run_state.update(lambda d: d["shared"].update(frozen))
        self._log(f"  added the harness's package root to the port ({relative})")

    def redo_from(self, phase: str) -> None:
        """Forget that ``phase`` and every later phase ran, so the next run does them again."""
        if phase not in PHASES:
            raise ValueError(f"unknown phase {phase!r}; phases are {', '.join(PHASES)}")
        later = set(PHASES[PHASES.index(phase):])
        # A run from before #121 that stopped because a fix loop ran out of rounds: its last
        # rejected attempt is still kept, so the redone loop starts from it, not from scratch.
        stopped = self.run_state.read().get("stopped") or ""
        ran_out = re.match(r"(\S+) still failing after \d+ rounds", stopped)
        if ran_out and ran_out.group(1) not in self.run_state.read().get("fix_carry", {}) and (self.paths.port / ".git").exists():
            kept = self.workspaces._git("rev-parse", "--verify", "-q", "refs/portwright/last-rejected", check=False)
            if kept.returncode == 0 and kept.stdout.strip():
                self._save_carry(ran_out.group(1), kept.stdout.strip(),
                                 "Before the run stopped, this attempt was rejected: " + stopped[len(ran_out.group(0)):][:3000])
        self.run_state.update(lambda d: d.update(phases_done=[p for p in d["phases_done"] if p not in later], stopped=None))
        if "harden" in later:  # a redone hardening starts again from its first cycle (#263)
            self.run_state.update(lambda d: d.pop("harden_progress", None))
        self._log(f"redo from {phase}, by request")

    def _coverage_hints(self) -> str:
        """Point cleanup at Rust the checks barely run: it is untested or dead.

        Coverage is measured now, on the code cleanup will change. Without per-file
        numbers there are no hints: listing every file as unrun made an agent rightly
        distrust the whole list.
        """
        measured = self._record(self._rust_coverage())
        files = measured.details.get("files", [])
        if not files:
            return ""
        low = [f for f in files if f["lines"] < 60]
        covered = {f["file"] for f in files}
        data_only = []
        for path in sorted((self.paths.port / "crates").rglob("*.rs")):
            relative = str(path.relative_to(self.paths.port))
            if "/src/" in relative and relative not in covered and count_rust_lines_file(path) > 200:
                data_only.append(relative)
        lines = [f"- {f['file']}: the checks run {f['lines']:.0f}% of its lines and {f['functions_covered']}/{f['functions']} functions" for f in low]
        lines += [f"- {name}: no code the checks can run (data only). Delete it if nothing the checks run reads it." for name in data_only]
        if not lines:
            return ""
        return (
            "\n\nRust coverage from the checks. Code the checks never run is either untested or dead. "
            "Delete dead code, including generated tables nothing reachable uses; a \"generated, do not edit\" "
            "header doesn't make dead code necessary:\n" + "\n".join(lines)
        )

    def _log(self, message: str) -> None:
        line = f"{time.strftime('%H:%M:%S')} {message}"
        print(line, flush=True)
        with open(self.paths.control / "progress.log", "a", encoding="utf-8") as stream:
            stream.write(line + "\n")

    def _record(self, gate: GateResult, label: str | None = None) -> GateResult:
        name = label or gate.name
        self.run_state.update(lambda d: d["gates"].__setitem__(name, gate.to_dict()))
        self._log(f"  {'PASS' if gate.passed else 'FAIL'} {name}: {gate.summary}")
        return gate

    # ---------------------------------------------------------------- shared helpers

    @property
    def reference(self) -> dict:
        import sys

        return {"path": str(self.paths.upstream_src), "module": self.config.module, "python": sys.executable}

    @property
    def api(self) -> list[str]:
        return json.loads((self.paths.public / "manifest.json").read_text())["api"]

    def project(self) -> Project:
        state = self.run_state.read()
        locked = {}
        if state.get("checks_hash"):
            locked["checks"] = {"path": str(self.paths.checks), "hashes": state["checks_hash"]}
        return Project(
            module=self.config.module, lib=self.config.lib,
            core_crate=self.core_crate, py_crate=self.py_crate,
            reference=self.reference, checks=str(self.paths.checks),
            tests_visible=str(self.paths.tests_visible),
            license_text=(self.paths.root / "upstream" / "LICENSE").read_text(encoding="utf-8"),
            locked=locked, shared=state["shared"],
            approved_differences=state["approved_differences"],
            approved_crates=state["approved_crates"],
            approved_imports=state.get("approved_imports", []),
            strict_bindings=self.config.strict_bindings,
            strict_pyo3=self.config.strict_pyo3,
        )

    def _target(self, name: str) -> Path:
        return self.paths.build / "targets" / name

    def _drop_target(self, name: str) -> None:
        """Delete a Rust target folder nothing will build in again. Each is gigabytes,
        and leaving them filled the disk on real runs (open item T)."""
        resources.remove_tree(self._target(name))

    def _rust_coverage(self) -> GateResult:
        """Measure Rust coverage; the instrumented build is deleted afterward."""
        try:
            return rust_coverage(
                self.paths.port, self.paths.checks, self.paths.upstream_src, self.config.module,
                f"crates/{self.py_crate}", target_dir=self._target("coverage"),
            )
        finally:
            self._drop_target("coverage")

    def _site(self, name: str) -> Path:
        return self.paths.build / "sites" / name

    def _agent_config(self, apis=None) -> dict:
        state = self.run_state.read()
        return {
            "module": self.config.module, "lib": self.config.lib,
            "core_crate": self.core_crate, "py_crate": self.py_crate,
            "reference": {"path": "/work/upstream/src", "module": self.config.module},
            "api": self.api if (self.paths.public / "manifest.json").exists() else [],
            "apis": apis, "coverage_minimum": self.config.coverage_minimum,
            "approved_differences": state["approved_differences"],
            "approved_crates": state["approved_crates"], "approved_imports": state.get("approved_imports", []),
            "shared": state["shared"],
            "strict_bindings": self.config.strict_bindings,
            "strict_pyo3": self.config.strict_pyo3,
        }

    def _agent(self, role: str, label: str, prompt: str, mounts: dict[str, str], apis=None) -> AgentResult:
        """Run a session, record its usage, and bring in the notes it left."""
        # Stop before paying for a session whose work couldn't be built or gated.
        resources.require_free_space(self.paths.root, f"a {role} session")
        number = self.run_state.update(lambda d: d.update(sessions=d["sessions"] + 1))["sessions"]
        scratch = self.paths.sessions / f"{number:03d}-{role}-{label}"
        out = scratch / "out"
        out.mkdir(parents=True, exist_ok=True)
        (scratch / "home").mkdir(exist_ok=True)
        atomic_write(scratch / "home" / "porter.json", json.dumps(self._agent_config(apis)))
        all_mounts = {
            str(self.paths.upstream_src): "/work/upstream/src:ro",
            str(self.paths.tests_visible): "/work/upstream/tests:ro",
            str(self.paths.public): "/work/state:ro",
            str(out): "/work/out",
            **mounts,
        }
        if self.config.default_rulings:
            # Questions every run asked a person (Unicode digits, the int digit limit,
            # the decimal context, wrong-type messages). Settling them up front keeps
            # the domain review and debuggers from stopping the run for them.
            prompt += (
                "\n\nDefault rulings, which apply unless a person's decision below says otherwise:\n"
                + DEFAULT_RULINGS.read_text(encoding="utf-8").strip()
            )
        decided = self.paths.control / arbiter.LOG
        if decided.exists() and decided.read_text(encoding="utf-8").strip():
            # The arbiter's and the harness's decisions, which a person's below override.
            prompt += (
                "\n\nDecisions made during this run (rulings, approvals, unfrozen files). Follow them "
                "unless a person's decision below says otherwise:\n" + decided.read_text(encoding="utf-8").strip()
            )
        human = self.paths.control / "human_decisions.md"
        if human.exists() and human.read_text(encoding="utf-8").strip():
            # A person's rulings go into every prompt. Agents treated a note in
            # decisions.md as optional reading and missed one.
            prompt += (
                "\n\nDecisions by a person, which override anything else in your notes. Follow them:\n"
                + human.read_text(encoding="utf-8").strip()
            )
        self._log(f"  session {number} {role} ({label})")
        result = self.backend.run(
            AgentSession(
                role=role, prompt=prompt, mounts=all_mounts, scratch=scratch,
                max_turns=self.config.max_turns, timeout=self.config.session_timeout, model=self.config.model,
            )
        )

        def add_usage(data):
            totals = data["usage"].setdefault(role, {"sessions": 0})
            totals["sessions"] += 1
            for key, value in result.usage.items():
                totals[key] = totals.get(key, 0) + value
        self.run_state.update(add_usage)
        self._log(f"  session {number} ended: {result.status}, ~${result.usage.get('estimated_api_cost_usd', 0):.2f} API-equivalent")
        self._collect_notes(out, label)
        if result.status == "limit":
            raise LimitReached(result.text)
        return result

    def _collect_notes(self, out: Path, label: str) -> None:
        """Bring agent notes in through harness code, capped, so they can't grow forever."""
        decisions = out / "decisions.md"
        if decisions.exists():
            append_capped(self.paths.public / "decisions.md", decisions.read_text(encoding="utf-8"), 200)
        tried = out / "tried.md"
        if tried.exists():
            append_capped(self.paths.public / "tried" / f"{label}.md", tried.read_text(encoding="utf-8"), 100)
        bugs = out / "upstream_bugs.md"
        if bugs.exists():
            append_capped(self.paths.public / "upstream_bugs.md", bugs.read_text(encoding="utf-8"), 300)
        for kind in ("differences", "requests"):
            folder = out / kind
            if folder.is_dir():
                for item in folder.glob("*.json"):
                    destination = self.paths.control / kind / f"{label}-{item.name}"
                    destination.parent.mkdir(exist_ok=True)
                    shutil.copyfile(item, destination)
        review = out / "review.md"
        if review.exists():
            atomic_write(self.paths.public / "review.md", review.read_text(encoding="utf-8"))

    def _port_mounts(self, workspace: Path, name: str, *, read_only: bool = False) -> dict[str, str]:
        target = self._target(name)
        target.mkdir(parents=True, exist_ok=True)
        (workspace / "target").mkdir(exist_ok=True)  # Docker would create it as root
        return {
            str(workspace): f"/work/port{':ro' if read_only else ''}",
            str(target): "/work/target",
            str(self.paths.checks): "/work/checks:ro",
        }

    def _lock_checks(self) -> None:
        hashes = hash_tree(self.paths.checks)
        self.run_state.update(lambda d: d.update(checks_hash=hashes))

    # ---------------------------------------------------------------- 1. intake

    def _phase_intake(self) -> None:
        config = self.config
        source = Path(config.source).resolve()
        commit = subprocess.run(["git", "rev-parse", "HEAD"], cwd=source, capture_output=True, text=True, check=False).stdout.strip() or "unknown"
        # Every license file must be permissive: a COPYING.LESSER beside a LICENSE means LGPL parts.
        licenses = {path.name: path.read_text(encoding="utf-8", errors="replace") for path in license_files(source)}
        if not licenses or not all(is_permissive(text) for text in licenses.values()):
            found = ", ".join(licenses) or "no LICENSE, LICENCE, COPYING or UNLICENSE file"
            raise RunStopped(f"the library has no permissive license we recognize ({found})")
        if len(licenses) == 1:
            license_text = next(iter(licenses.values()))
        else:  # dual licensed, such as LICENSE-MIT and LICENSE-APACHE: keep both
            license_text = "\n\n".join(f"===== {name} =====\n\n{text}" for name, text in licenses.items())
        tests = source / config.tests_path
        if tests.is_file() and not (tests.name.startswith("test_") and tests.suffix == ".py"):
            raise RunStopped(f"--tests {config.tests_path} must be a folder or a test_*.py file, which pytest collects")
        upstream = self.paths.root / "upstream"
        for path in (self.paths.upstream_src, self.paths.tests_full, self.paths.tests_visible):
            if path.exists():
                shutil.rmtree(path)
        package = source / config.package_path
        # A src/ layout ("src/humanize") lands at the top as "humanize", so it imports by name.
        destination = self.paths.upstream_src / Path(config.package_path).name
        destination.parent.mkdir(parents=True, exist_ok=True)
        if package.is_dir():
            # Tests kept inside the package (pytimeparse/tests) would otherwise reach agents
            # through the copy of the source, held-back tests included.
            inside = _tests_inside(package, tests)
            shutil.copytree(package, destination, ignore=lambda folder, names: [
                name for name in names if (Path(folder) / name).resolve() in inside])
            # Files the build writes, such as setuptools-scm's version.py, aren't in the clone (open item S).
            generated = write_build_time_files(source, config.package_path, destination)
            if generated:
                self._log(f"  wrote {', '.join(generated)}, which the library's build generates")
                self.run_state.update(lambda d: d.update(generated_files=generated))
        else:
            shutil.copyfile(package, destination)
        (upstream / "LICENSE").write_text(license_text, encoding="utf-8")
        if tests.is_file():  # a single test file, such as inflection's test_inflection.py at the root
            self.paths.tests_full.mkdir(parents=True)
            shutil.copyfile(tests, self.paths.tests_full / tests.name)
        else:
            shutil.copytree(tests, self.paths.tests_full)
            if package.is_dir() and _tests_inside(package, tests):
                location = [Path(config.package_path).name, *tests.resolve().relative_to(package.resolve()).parts]
                rewritten = absolutize_package_imports(self.paths.tests_full, location)
                if rewritten:
                    self._log(f"  tests live inside the package; made relative imports absolute in {', '.join(rewritten)}")
        holdouts = strip_holdouts(self.paths.tests_full, self.paths.tests_visible, seed=config.seed, fraction=config.holdout_fraction)
        atomic_write(self.paths.control / "holdout_tests.json", json.dumps(holdouts, indent=1))
        api = extract_api(destination if package.is_dir() else self.paths.upstream_src)
        surface = self._original_surface()
        # Every public name the port must provide, known before the planner freezes the
        # bindings: pytimeparse's run had to stop for a person to unfreeze them (#94).
        atomic_write(self.paths.public / "manifest.json", json.dumps(
            {"api": api, "surface": surface, "module": config.module, "commit": commit, "url": config.url}, indent=1))
        baseline = upstream_gate(self.paths.tests_full, self.reference, self.reference, name="upstream_baseline")
        self._record(baseline)
        if not baseline.passed:
            raise RunStopped(f"the original's own tests don't pass here: {baseline.summary}")
        written = self.paths.control / "canaries"
        if written.exists():
            shutil.rmtree(written)
        if config.canaries_path:
            shutil.copytree(source / config.canaries_path, written)
            self._confirm_canaries()
        if not self.paths.port.exists() or not (self.paths.port / ".git").exists():
            if config.adopt:
                self._adopt_published(Path(config.adopt))
            else:
                write_scaffold(self.paths.port, config.lib, config.module, license_text, config.url, commit,
                               strict=config.strict_pyo3)
                self._vendor_crates()
                init_repo(self.paths.port)
        self.run_state.update(lambda d: d.update(commit=commit, holdout_count=len(holdouts)))
        self._log(f"  {len(api)} public APIs, {len(holdouts)} tests held back, commit {commit[:9]}")

    def _adopt_published(self, folder: Path) -> None:
        """Start from a published port (#260): its crates and fuzz targets become the port,
        its checks are locked as they were published, and its approved differences, rulings
        and accepted domain gaps carry over. Checks, design and port are marked done, so the
        run goes on with the whole port's fix loop and every later phase, as a run that
        had just finished porting would. Vendored crates and fuzz targets stay frozen."""
        if not (folder / "checks").is_dir() or not (folder / "Cargo.toml").is_file():
            raise RunStopped(f"--adopt {folder} isn't a published port: it needs Cargo.toml and checks/")
        port = self.paths.port
        if port.exists():
            shutil.rmtree(port)
        shutil.copytree(folder, port, ignore=shutil.ignore_patterns(
            "checks", "target", ".git", "CONFORMANCE.md", "__pycache__", "corpus", "artifacts", "coverage"))
        if self.paths.checks.exists():
            shutil.rmtree(self.paths.checks)
        shutil.copytree(folder / "checks", self.paths.checks, ignore=shutil.ignore_patterns("__pycache__"))
        init_repo(port)
        report = (folder / "CONFORMANCE.md").read_text(encoding="utf-8") if (folder / "CONFORMANCE.md").is_file() else ""
        approved = [re.sub(r" \(approved by the arbiter\)$", "", line)
                    for line in report_section(report, "Approved differences") if line != "None."]
        rulings = report_section(report, "Rulings by a person")
        if rulings:
            with (self.paths.control / "human_decisions.md").open("a", encoding="utf-8") as handle:
                handle.write("".join(f"- {line}\n" for line in rulings))
        gaps = []
        for line in report_section(report, "Domain gaps a person accepted") + report_section(report, "Domain gaps accepted"):
            found = re.match(r"`(.*?)` with `(.*)`: (.*)$", line)
            if found:
                gaps.append({"api": found.group(1), "input": found.group(2), "reaches": found.group(3)})
        if gaps:
            atomic_write(self.paths.control / "domain_review.json", json.dumps(gaps, indent=1))
        frozen = {f"vendor/{key}": value for key, value in hash_tree(port / "vendor").items()} if (port / "vendor").is_dir() else {}
        if (port / "fuzz").is_dir():
            frozen.update({f"fuzz/{key}": value for key, value in hash_tree(port / "fuzz").items()
                           if key.split("/")[0] in ("fuzz_targets", "Cargo.toml")})

        def adopt(data):
            data["approved_differences"] = sorted(set(data["approved_differences"]) | set(approved))
            data["shared"].update(frozen)
            data["adopted_from"] = str(folder)
            if gaps:
                data["domain_review_accepted"] = True
            data["phases_done"] = [*data["phases_done"], *(p for p in ("checks", "design") if p not in data["phases_done"])]
        self.run_state.update(adopt)
        self._lock_checks()
        self._adopt_package_root()
        self._log(f"  adopted the published port in {folder}: {len(approved)} approved differences, "
                  f"{len(rulings)} rulings, {len(gaps)} accepted domain gaps, {len(frozen)} frozen files")

    def regate(self) -> list[GateResult]:
        """Run every gate on the port as it stands, without any agent session (#260).

        The checks' own gates, the whole port's gates, the plain replay, held-back tests,
        dependents, other Pythons, fuzzing and mutation, as a finished run would meet
        them. Results go to control/regate.json; the run's phases are left as they were,
        so running the same command without --regate goes on to fix what failed.

        Each step's results are kept with the port's commit and checks, so a re-gate
        killed by a container restart goes on from the first step it hadn't finished."""
        self._adopt_package_root()
        if "intake" not in self.run_state.read()["phases_done"]:
            self._phase_intake()
            self.run_state.update(lambda d: d["phases_done"].append("intake"))
        config = self.config
        basis = {"head": self.workspaces.head(), "checks": self.run_state.read().get("checks_hash"),
                 "approved": self.run_state.read().get("approved_differences")}
        if self.run_state.read().get("regate_progress", {}).get("basis") != basis:
            self.run_state.update(lambda d: d.update(regate_progress={"basis": basis, "steps": {}}))

        def step(name: str, run) -> list[GateResult]:
            steps = self.run_state.read()["regate_progress"]["steps"]
            kept = steps.get(name)
            if kept is None and "checks" in steps:  # kept before each checks gate was its own step
                kept = [gate for gate in steps["checks"] if gate["name"] == name] or None
            if kept is not None:
                self._log(f"  {name}: kept from the interrupted re-gate")
                return [GateResult(**gate) for gate in kept]
            gates = run()
            self.run_state.update(lambda d: d["regate_progress"]["steps"].__setitem__(name, [g.to_dict() for g in gates]))
            return gates

        def main() -> list[GateResult]:
            # The plain replay needs the differential's matched calls, so the two go together.
            verdict = self._verify_main()
            gates = [GateResult(f"main_{gate.name}", gate.passed, gate.summary, gate.details) for gate in verdict.gates]
            if verdict.site and any(Path(verdict.site).rglob("*.so")):
                gates.append(self._record(plain_replay_gate(verdict.site, config.module, verdict.samples)))
            return gates

        def mutation() -> list[GateResult]:
            try:
                return [self._record(mutation_gate(
                    self.paths.port, self.paths.checks, self.reference, f"crates/{self.py_crate}", self.paths.build / "mutation",
                    sample=config.mutation_sample, minimum=config.mutation_minimum, seed=config.seed + 1000,
                    target_dir=self._target("mutation"), approved=self.run_state.read()["approved_differences"]))]
            finally:
                resources.remove_tree(self.paths.build / "mutation")
                self._drop_target("mutation")

        results: list[GateResult] = []
        if any(self.paths.checks.iterdir()):
            # Each checks gate is its own step: the planted-bug gate alone can take half an hour.
            results += step("self_comparison", lambda: [self._self_comparison()])
            results += step("coverage", lambda: [self._coverage()])
            results += step("canaries", lambda: [self._canaries()])
        main_gates = step("main", main)
        results += main_gates
        built = any(gate.name == "plain_replay" for gate in main_gates)
        later = ["holdout_tests", *(["drop_in"] if config.dependents else []),
                 *(f"differential_py{version}" for version in config.also_python)]
        if not built:
            # The whole port's gates stopped before building it, so nothing can import it.
            failed = next((gate for gate in main_gates if not gate.passed), None)
            why = f"not run: the port wasn't built ({failed.name.removeprefix('main_') if failed else 'build'} failed first)"
            results += [self._record(GateResult(name, False, why, {})) for name in ["plain_replay", *later]]
            results += step("fuzz", lambda: [self._fuzz()])
            results.append(self._record(GateResult("rust_mutation", False, why, {})))
            return self._write_regate(results)
        results += step("holdout_tests", lambda: [self._record(self._holdout_gate(), "holdout_tests")])
        if config.dependents:
            results += step("drop_in", lambda: [self._record(self._drop_in_gate())])
        for version in config.also_python:
            results += step(f"differential_py{version}", lambda version=version: [self._record(self._other_python_gate(version))])
        results += step("fuzz", lambda: [self._fuzz()])
        results += step("rust_mutation", mutation)
        return self._write_regate(results)

    def _write_regate(self, results: list[GateResult]) -> list[GateResult]:
        atomic_write(self.paths.control / "regate.json", json.dumps([
            {"name": gate.name, "passed": gate.passed, "summary": gate.summary,
             "divergences": sorted(gate.details.get("divergences", {}))[:80] if isinstance(gate.details, dict) else []}
            for gate in results], indent=1))
        return results

    def _original_surface(self) -> dict:
        """The original's public names and kinds, as every comparison will require them."""
        from portwright.compare.session import Side, Worker

        worker = Worker(Side(**self.reference), timeout=60)
        try:
            worker.start()
            reply = worker.request({"op": "surface"})
        except Exception as error:  # the baseline gate reports an original that won't import
            self._log(f"  couldn't list the original's public names: {error}")
            return {}
        finally:
            worker.close()
        return reply.get("names", {}) if reply.get("kind") == "surface" else {}

    def _grant_routine(self, requests: list[str], failure: str) -> list[str]:
        """Grant requests to unfreeze files the plan froze, without asking anyone.

        The plan freezes shared files so parallel tasks don't trample each other, not to
        protect anything: every change to them still has to pass every gate. pytimeparse's
        run stopped for a person to unfreeze its bindings so it could add constants, and
        that grant only ever cost time. Vendored crates and fuzz targets are frozen for
        integrity, so they stay frozen. Returns the files unfrozen, or none.
        """
        names = set()
        for text in requests:
            try:
                request = json.loads(text)
            except ValueError:
                return []
            if not isinstance(request, dict) or request.get("type") != "shared_change":
                return []
            name = str(request.get("name", ""))
            if not name or name.startswith(arbiter.NEVER_GRANTED):
                return []
            names.add(name)
        if not names or not names <= set(self.run_state.read().get("shared", {})):
            return []
        self.run_state.update(lambda data: [data["shared"].pop(name, None) for name in names])
        reason = ("to add the public names the surface comparison reports missing"
                  if re.search(r"surface \S+ missing", failure) else "as two attempts asked; every change still passes every gate")
        with (self.paths.control / arbiter.LOG).open("a", encoding="utf-8") as handle:
            handle.write(f"- [harness] grant `{', '.join(sorted(names))}`. Why: routine, {reason}.\n")
        self._log(f"  granted {', '.join(sorted(names))}: routine")
        return sorted(names)

    def _arbitrate(self, situation: str, question: str, options: arbiter.Options) -> list[dict]:
        """Have the arbiter decide what the run used to stop for (#102). Returns the
        decisions applied, which is none when arbitration is off, used up, or held."""
        state = self.run_state.read()
        used = state.get("arbitrations", 0)
        if used >= self.config.arbitrations:
            return []
        self.run_state.update(lambda d: d.update(arbitrations=d.get("arbitrations", 0) + 1))
        options.frozen = options.frozen or set(state.get("shared", {}))
        options.library = options.library or self.config.lib
        frozen = sorted(path for path in options.frozen if not path.startswith(arbiter.NEVER_GRANTED))
        prompt = (
            f"Situation: {situation}.\n\n{question}\n\n"
            f"Allowed actions here: {', '.join(action for action in arbiter.ACTIONS if action in options.allowed)}.\n"
        )
        if "approve_difference" in options.allowed:
            prompt += "Differences the comparison reported, by signature:\n" + (
                "\n".join(f"- {sig}" for sig in sorted(options.signatures)[:60]) or "- none") + "\n"
        if "approve_crate" in options.allowed:
            prompt += f"Crates requested: {', '.join(sorted(options.crates)) or 'none'}\n"
        if "grant" in options.allowed:
            prompt += "Frozen files you may grant:\n" + ("\n".join(f"- {path}" for path in frozen[:80]) or "- none") + "\n"
        label = f"arbitrate-{used + 1}"
        self._agent("arbiter", label, prompt, {})
        produced = sorted(self.paths.sessions.glob(f"*-arbiter-{label}/out/arbitration.json"))
        applied = []
        with (self.paths.control / arbiter.LOG).open("a", encoding="utf-8") as log:
            for decision in arbiter.read(produced[-1]) if produced else []:
                refused = arbiter.check(decision, options)
                if refused:
                    self._log(f"  arbiter decision refused ({refused}): {str(decision)[:300]}")
                    continue
                self._apply(decision)
                log.write(arbiter.log_line(decision, situation))
                if decision["action"] == "hold":
                    with (self.paths.control / arbiter.HELD).open("a", encoding="utf-8") as held:
                        held.write(f"- [{situation}] {str(decision.get('value', '')).strip()}: {str(decision['reason']).strip()}\n")
                else:
                    applied.append(decision)
        self._log(f"  arbiter applied {len(applied)} decisions for {situation}")
        return applied

    def _apply(self, decision: dict) -> None:
        action, value = decision["action"], str(decision.get("value", "")).strip()
        if action == "accept_domain":
            self.run_state.update(lambda d: d.update(domain_review_accepted=True))
        elif action == "approve_difference":
            self.run_state.update(lambda d: (d["approved_differences"].append(value),
                                             d.setdefault("arbiter_approved", []).append(value)))
        elif action == "approve_crate":
            self.run_state.update(lambda d: (d["approved_crates"].append(value),
                                             d.setdefault("arbiter_approved", []).append(f"crate {value}")))
        elif action == "grant":
            self.run_state.update(lambda d: d["shared"].pop(value, None))

    def _other_python_gate(self, version: str) -> GateResult:
        """The finished port against the original, both on another Python version."""
        from portwright import isolation
        from portwright.toolchain import build_python_package

        name = f"differential_py{version}"
        if not isolation.enabled() and shutil.which(f"python{version}") is None:
            return GateResult(name, False, f"Python {version} isn't installed here", {})
        site = self.paths.build / f"site-py{version}"
        built = build_python_package(self.paths.port, f"crates/{self.py_crate}", site,
                                     target_dir=self._target("main"), python=f"python{version}")
        if built.returncode != 0:
            return GateResult(name, False, f"the package didn't build for Python {version}", {"output": built.stderr[-3000:]})
        gate = differential_for(self.project(), str(site), seed=self.config.seed + 11,
                                max_examples=self.config.examples, python_version=version)
        return GateResult(name, gate.passed, f"Python {version}: {gate.summary}", gate.details)

    def _drop_in_gate(self) -> GateResult:
        """Real dependents' own tests pass with the port installed as the original (#93)."""
        from portwright import dependents

        config_path = dependents.CONFIG_DIR / f"{self.config.dependents}.json"
        work = self.paths.build / "dependents"
        try:
            config = json.loads(config_path.read_text())
            wheel = dependents.build_wheel(self.paths.port, work)
            uv = os.environ.get("PORTWRIGHT_UV") or shutil.which("uv") or "uv"
            results = dependents.run_dependents(config, work, uv, wheel)
        except (OSError, ValueError, subprocess.CalledProcessError) as error:
            return GateResult("drop_in", False, f"the dependents couldn't run: {error}", {})
        passed, summary, details = dependents.drop_in_summary(results)
        dependents.write_report(config, wheel, results, self.paths.control / "dependents.md")
        return GateResult("drop_in", passed, summary, details)

    def _written_canaries(self):
        return load_written_canaries(self.paths.control / "canaries", f"{Path(self.config.package_path).name}/__init__.py")

    def _confirm_canaries(self) -> None:
        """Before any checks exist, find which hand-written planted bugs change an
        upstream test's result. A miss on one that changes none may be a no-op bug, not
        a blind spot, so the canary gate lists it apart (open item C)."""
        found = confirm_written_canaries(self.paths.tests_full, self.paths.upstream_src, self.config.module, self._written_canaries())
        atomic_write(self.paths.control / "canary_confirmation.json", json.dumps(found, indent=1))
        total = len(found["confirmed"]) + len(found["unconfirmed"])
        summary = f"{len(found['confirmed'])}/{total} hand-written planted bugs change an upstream test's result"
        if found["unconfirmed"]:
            summary += f"; no upstream test notices {', '.join(found['unconfirmed'][:10])}, so each may change nothing"
        self._record(GateResult("canary_confirmation", True, summary, found))

    def _unconfirmed_canaries(self) -> set[str]:
        path = self.paths.control / "canary_confirmation.json"
        return set(json.loads(path.read_text())["unconfirmed"]) if path.exists() else set()

    def _vendor_crates(self) -> None:
        """Copy finished crates into vendor/ and freeze them. Cargo makes a path
        dependency inside the workspace a member, so it is built and linted with the port."""
        frozen = {}
        for name, crate in self.config.vendor.items():
            destination = self.paths.port / "vendor" / name
            if destination.exists():
                shutil.rmtree(destination)
            shutil.copytree(Path(crate), destination, ignore=shutil.ignore_patterns("target", ".git"))
            # A pycompat core crate sits at <port>/crates/<core>; its report is at <port>/.
            for folder in (Path(crate), *Path(crate).resolve().parents[:2]):
                if (folder / "CONFORMANCE.md").is_file():
                    shutil.copy2(folder / "CONFORMANCE.md", destination / "CONFORMANCE.md")
                    break
            frozen.update({f"vendor/{name}/{key}": value for key, value in hash_tree(destination).items()})
            self._adopt_release_profile(name, Path(crate))
        if frozen:
            self.run_state.update(lambda d: d["shared"].update(frozen))
        for name, directory in self.config.seed_crates.items():
            destination = self.paths.port / "seed" / name
            if destination.exists():
                shutil.rmtree(destination)
            shutil.copytree(Path(directory), destination, ignore=shutil.ignore_patterns("target", ".git"))

    def _adopt_release_profile(self, name: str, crate: Path) -> None:
        """Carry a vendored crate's release settings into the port's workspace root.

        Cargo reads profiles only from the workspace root, so a crate copied in loses
        its own (pc_re's `lto = "fat"`, `codegen-units = 1`) and runs slower than its
        report says. Settings the port already has win; conflicts are logged.
        """
        import tomllib

        source = next(
            (folder / "Cargo.toml" for folder in (crate, *crate.resolve().parents[:3])
             if (folder / "Cargo.toml").is_file() and "[workspace]" in (folder / "Cargo.toml").read_text()),
            None,
        )
        if source is None:
            return
        wanted = tomllib.loads(source.read_text()).get("profile", {}).get("release", {})
        root = self.paths.port / "Cargo.toml"
        have = tomllib.loads(root.read_text()).get("profile", {}).get("release", {})
        added = []
        for key, value in wanted.items():
            if key not in have:
                added.append(f"{key} = {json.dumps(value)}")
                have[key] = value
            elif have[key] != value:
                self._log(f"  vendor/{name} wants profile.release.{key} = {value!r}; keeping {have[key]!r}")
        if added:
            text = root.read_text()
            marker = "[profile.release]\n"
            line = f"# From vendor/{name}, whose speed was measured with these settings.\n" + "\n".join(added) + "\n"
            text = text.replace(marker, marker + line, 1) if marker in text else text + "\n" + marker + line
            root.write_text(text)

    def _vendor_note(self) -> str:
        note = ""
        if self.config.strict_bindings:
            note += (
                "\n\nThis library is a shim over Python's built-ins, so the PyO3 crate must stay thin: it may only "
                "convert arguments and results and raise exceptions. It can't import any Python module, or call "
                "repr(), str(), methods or attributes of Python objects, because that would run CPython's code "
                "instead of the port's. Build every behavior, including reprs and error messages, in the core."
            )
        if self.config.seed_crates:
            names = ", ".join(f"`seed/{name}`" for name in self.config.seed_crates)
            note += (
                f"\n\nEarlier code you may start from is in {names}. It isn't built and it's unverified here: it "
                "passed the gates of another port only through that port's API. Move what's useful into the core "
                "crate, fix what the checks show is wrong, and delete the seed folder when you're done with it."
            )
        if not self.config.vendor:
            return note
        names = ", ".join(f"`vendor/{name}`" for name in self.config.vendor)
        return note + (
            f"\n\nAlready-ported building blocks are in {names}: finished crates that match Python 3.12 "
            "exactly and passed their own gates. Use them through a path dependency instead of rebuilding "
            "what they do. Read each one's CONFORMANCE.md first, for what it matched and where it differs. "
            "They're frozen; if one is missing "
            "something, file a request."
        )

    # ---------------------------------------------------------------- 2. checks

    def _self_comparison(self) -> GateResult:
        config = self.config
        return self._record(
            self_comparison_gate(self.paths.checks, self.reference, api=self.api, seed=config.seed, max_examples=config.examples)
        )

    def _coverage(self) -> GateResult:
        config = self.config
        return self._record(
            coverage_gate(self.paths.checks, self.reference, minimum=config.coverage_minimum, seed=config.seed, max_examples=config.examples)
        )

    def _canaries(self) -> GateResult:
        config = self.config
        return self._record(
            canary_gate(
                self.paths.checks, self.paths.upstream_src, config.module,
                minimum=config.canary_minimum, sample=config.canary_sample, seed=config.seed,
                max_examples=config.canary_examples, workers=8,
                written=self._written_canaries() if config.canaries_path else None,
                unconfirmed=self._unconfirmed_canaries(),
            )
        )

    def _judge_checks(self) -> tuple[bool, str]:
        self_check, coverage, canaries = self._self_comparison(), self._coverage(), self._canaries()
        feedback = []
        if not self_check.passed:
            details = {k: self_check.details.get(k) for k in ("reach", "divergences", "output")}
            feedback.append(f"Self-comparison: {self_check.summary}\n{json.dumps(details, indent=1)[:4000]}")
        if not coverage.passed:
            feedback.append(f"Coverage: {coverage.summary}\n{json.dumps(coverage.details.get('uncovered'), indent=1)[:3000]}")
        missed = canaries.details.get("missed", [])
        if missed:
            feedback.append(f"Planted bugs: {canaries.summary}\nNot caught:\n{json.dumps(missed[:60], indent=1)}")
        broken = self._broken_benchmarks()
        if broken:
            feedback.append(
                "These benchmarks raise on the original, so they measure nothing. Fix their arguments "
                "(JSON has no tuples: a list is passed as a list; write a tuple as {\"__tuple__\": [...]}):\n" + json.dumps(broken, indent=1)[:2000]
            )
        return all(g.passed for g in (self_check, coverage, canaries)), "\n\n".join(feedback)

    def _broken_benchmarks(self) -> dict:
        try:
            benchmarks = load_benchmarks(self.paths.checks)
        except ValueError as error:
            return {"benchmarks.json": f"isn't valid JSON: {error}"}
        if not benchmarks:
            return {}
        results = run_benchmarks(self.reference, benchmarks, samples=1)
        return {name: result.get("message") or result.get("kind") for name, result in results.items() if result.get("kind") != "benchmark"}

    def _repair_benchmarks(self, broken: dict) -> None:
        """Give the test writer a short round for benchmarks that raise on the original.

        The warning about them (#30) reached the test writer only in a later checks
        round, and checks that pass the first time get none, so a broken benchmark
        reached the performance phase (open item L). Only benchmarks.json may change in
        this round. Any benchmark still broken afterward is dropped, since it measures
        nothing.
        """
        before = self.paths.build / "checks-before" / "benchmarks"
        if before.exists():
            shutil.rmtree(before)
        shutil.copytree(self.paths.checks, before)
        self._agent(
            "test_writer", "benchmarks",
            "Stage: benchmarks. Your checks passed. These benchmarks in /work/checks/benchmarks.json raise on the "
            "original, so they measure nothing. Fix their arguments, or replace them with benchmarks of the same "
            "APIs that run (JSON has no tuples: a list is passed as a list; write a tuple as {\"__tuple__\": [...]}). Change only benchmarks.json; other "
            "changes are discarded.\n" + json.dumps(broken, indent=1)[:3000],
            self._test_writer_mounts(),
        )
        written = self.paths.checks / "benchmarks.json"
        new = written.read_bytes() if written.exists() else None
        shutil.rmtree(self.paths.checks)
        shutil.copytree(before, self.paths.checks)
        if new is not None:
            written.write_bytes(new)
        still = self._broken_benchmarks()
        if "benchmarks.json" in still:  # the round broke the file itself: keep the old one
            shutil.copyfile(before / "benchmarks.json", written)
            still = self._broken_benchmarks()
        if still:
            kept = [bench for bench in load_benchmarks(self.paths.checks) if bench.get("name") not in still]
            atomic_write(written, json.dumps(kept, indent=1))
        summary = f"{len(broken)} benchmarks raised on the original; {len(broken) - len(still)} fixed"
        if still:
            summary += f", {len(still)} dropped ({', '.join(sorted(still))})"
        self._record(GateResult("benchmarks", True, summary, {"broken": broken, "dropped": still}))

    def _test_writer_mounts(self, *extra: tuple[str, str]) -> dict[str, str]:
        return {str(self.paths.checks): "/work/checks", **dict(extra)}

    def _review_domain(self) -> None:
        """Have a reviewer list inputs that reach behavior a Rust port can't reproduce
        from the library's own code, before anything is written.

        For a shim over Python's built-ins (``--strict-bindings``) that is anything
        outside the built-in each function names. Each such gap used to surface late:
        Decimal arguments in the port phase, format fields reaching attributes after
        review, each costing a debugger round or a restart (open item I). Any library
        can ask for the same review with ``--domain-review``: isodate leans on
        ``strftime`` and the time zone without naming them (open item X). Gaps stop the
        run here, before checks or Rust exist, so a person can close or accept them.
        """
        state = self.run_state.read()
        shim = self.config.strict_bindings
        if not (shim or self.config.domain_review) or state.get("domain_review_accepted"):
            return
        kind = "shim" if shim else "library"
        outside = "the built-ins" if shim else "the library's own code"
        result = self._agent(
            "domain_reviewer", "domain",
            f"Review the domain of the {kind} `{self.config.module}` in /work/upstream/src. "
            + ("It is a shim over Python's built-ins." if shim else
               "It is an ordinary library: report inputs that reach behavior outside its own code.")
            + " Public API:\n" + "\n".join(self.api),
            {},
        )
        produced = sorted(self.paths.sessions.glob("*-domain_reviewer-domain/out/domain.json"))
        try:
            leaks = json.loads(produced[-1].read_text())["leaks"] if produced else None
        except (ValueError, KeyError, TypeError):
            leaks = None
        notes = sorted(self.paths.sessions.glob("*-domain_reviewer-domain/out/domain.md"))
        if notes:
            atomic_write(self.paths.control / "domain_review.md", notes[-1].read_text(encoding="utf-8"))
        if not isinstance(leaks, list):
            self._record(GateResult("domain_review", False, f"the review didn't write a usable domain.json ({result.status}); not judged", {}))
            return
        atomic_write(self.paths.control / "domain_review.json", json.dumps(leaks, indent=1))
        if not leaks:
            self._record(GateResult("domain_review", True, f"the reviewer found no input that reaches behavior outside {outside}", {}))
            return
        names = sorted({str(leak.get("api", "?")) for leak in leaks if isinstance(leak, dict)})
        self._record(GateResult("domain_review", False, f"{len(leaks)} inputs reach behavior outside {outside}, in {', '.join(names[:12])}", {"leaks": leaks}))
        review = (self.paths.control / "domain_review.md").read_text(encoding="utf-8") if notes else json.dumps(leaks, indent=1)
        question = (
            f"Before any checks are written, a domain reviewer found {len(leaks)} inputs that reach behavior outside "
            f"{outside}. " + ("The shim could be changed to refuse them, but not by you: accept them only if a port can "
                              "match the original on them, or rule how it should. " if shim else
                              "The library can't be changed, so the gaps can only be accepted, with rulings that tell "
                              "agents how to treat them. ")
            + "Rule on each group of gaps that needs one, then accept the review, unless a gap is crucial enough "
            "that a person must see it before any porting (then hold it, and don't accept).\n\nThe review:\n" + review[:20000]
        )
        decided = self._arbitrate("domain review", question, arbiter.Options(allowed={"rule", "accept_domain", "hold"}))
        if any(decision["action"] == "accept_domain" for decision in decided):
            self._record(GateResult("domain_review", True, f"{len(leaks)} gaps accepted by the arbiter, with "
                                    f"{sum(d['action'] == 'rule' for d in decided)} rulings; see the report", {"leaks": leaks}))
            return
        accept = (
            f"accept them with `python -m portwright.cli approve --run-dir {self.config.run_dir} --domain` "
            "and run again with --redo checks"
        )
        if shim:
            remedy = f"Fix the shim and run again with --redo intake, or {accept}."
        else:
            remedy = (f"The library can't be changed, so {accept}; record how agents should treat them first with "
                      "`portwright.cli decide`, if they need a ruling.")
        raise RunStopped(
            f"the {kind}'s domain has {len(leaks)} gaps a person should look at before porting; see "
            f"{self.paths.control / 'domain_review.md'}. {remedy}"
        )

    def _phase_checks(self) -> None:
        self._review_domain()
        config = self.config
        api_list = "\n".join(self.api)
        feedback = ""
        passed = False
        for round_number in range(1, config.check_rounds + 1):
            prompt = (
                f"Write the checks for `{config.module}`.\nPublic API from the manifest:\n{api_list}\n"
                f"Python source: /work/upstream/src. Visible upstream tests: /work/upstream/tests.\n"
                f"Write into /work/checks. Round {round_number} of {config.check_rounds}."
            )
            if feedback:
                prompt += f"\n\nThe harness found these gaps in your current checks:\n{feedback}"
            self._agent("test_writer", f"checks{round_number}", prompt, self._test_writer_mounts())
            passed, feedback = self._judge_checks()
            if passed:
                broken = self._broken_benchmarks()
                if broken:
                    self._repair_benchmarks(broken)
                break
        add_regressions(self.paths.checks, {})
        self._lock_checks()
        if not passed:
            raise RunStopped(f"the checks are too weak to trust after {config.check_rounds} rounds")

    # ---------------------------------------------------------------- 3. design

    def _validate_plan(self, plan: dict) -> list[str]:
        problems = []
        covered = {api for task in plan.get("tasks", []) for api in task.get("apis", [])}
        missing = sorted(set(self.api) - covered)
        if missing:
            problems.append(f"these APIs aren't in any task: {', '.join(missing)}")
        ids = {task.get("id") for task in plan.get("tasks", [])}
        for task in plan.get("tasks", []):
            for dependency in task.get("depends_on", []):
                if dependency not in ids:
                    problems.append(f"task {task.get('id')} depends on unknown task {dependency}")
        seen: set = set()
        remaining = list(plan.get("tasks", []))
        while remaining:
            ready = [t for t in remaining if set(t.get("depends_on", [])) <= seen]
            if not ready:
                problems.append("the tasks have a dependency cycle")
                break
            seen |= {t.get("id") for t in ready}
            remaining = [t for t in remaining if t not in ready]
        if not plan.get("tasks"):
            problems.append("the plan has no tasks")
        return problems

    def _phase_design(self) -> None:
        name = "design"
        workspace = self.workspaces.create(name)
        feedback = ""
        plan_path = self.paths.public / "plan.json"
        for round_number in range(1, self.config.design_rounds + 2):
            prompt = (
                f"Plan the port of `{self.config.module}`. Every one of these APIs must be in a task:\n"
                + "\n".join(self.api)
                + "\n\nWrite /work/out/plan.json and shared types in /work/port as your role says."
                + self._vendor_note()
            )
            if feedback:
                prompt += f"\n\nProblems with your last attempt:\n{feedback}"
            label = f"design{round_number}"
            self._agent("planner", label, prompt, self._port_mounts(workspace, name))
            produced = self.paths.sessions.glob(f"*-planner-{label}/out/plan.json")
            produced = sorted(produced)
            if not produced:
                feedback = "You didn't write /work/out/plan.json."
                continue
            plan = json.loads(produced[-1].read_text())
            problems = self._validate_plan(plan)
            self.workspaces.commit(workspace, "Add design and shared types")
            if problems:
                feedback = "\n".join(problems)
                continue
            target = self._target(name)

            def gate(path: Path) -> tuple[bool, str]:
                result = verify(self.project(), path, self._site(name), apis=[], upstream=False, check_license=False, target_dir=target, max_examples=1)
                ok = all(g.passed for g in result.gates if g.name != "differential")
                return ok, result.for_agent()
            merged = self.workspaces.merge(name, workspace, gate)
            if not merged.merged:
                feedback = merged.detail
                continue
            atomic_write(plan_path, json.dumps(plan, indent=1))
            for task in plan["tasks"]:
                self.board.add(task["id"], task["apis"], task.get("depends_on", []), task.get("notes", ""))
            shared = {}
            for relative in plan.get("shared_paths", []):
                path = self.paths.port / relative
                if path.is_file():
                    import hashlib

                    shared[relative] = hashlib.sha256(path.read_bytes()).hexdigest()
            # Vendored crates stay frozen whatever the plan says.
            self.run_state.update(lambda d: d.update(shared={
                **{k: v for k, v in d["shared"].items() if k.startswith("vendor/")}, **shared}))
            self.workspaces.discard(name)
            self._drop_target(name)
            return
        self._drop_target(name)
        raise RunStopped(f"no valid plan after {self.config.design_rounds + 1} attempts: {feedback[:500]}")

    # ---------------------------------------------------------------- 4. port

    def _task_prompt(self, task_id: str, task: dict, role: str) -> str:
        parts = [
            f"Task `{task_id}` in the port of `{self.config.module}`.",
            f"APIs to implement:\n" + "\n".join(task["apis"]),
        ]
        if task.get("notes"):
            parts.append(f"Planner's notes: {task['notes']}")
        if self._vendor_note():
            parts.append(self._vendor_note().strip())
        if task.get("failure"):
            parts.append(f"The harness rejected the last attempt:\n{task['failure']}")
        tried = self.paths.public / "tried" / f"{task_id}.md"
        if tried.exists():
            parts.append(f"Approaches already tried:\n{tried.read_text(encoding='utf-8')}")
        parts.append(f"Check your work with: python -m portwright.agent_check port {' '.join(task['apis'])}")
        return "\n\n".join(parts)

    def _handle_requests(self) -> str:
        """Tell agents what happened to their requests. Frozen files change only through the planner."""
        folder = self.paths.control / "requests"
        if not folder.is_dir():
            return ""
        lines = []
        for path in sorted(folder.glob("*.json")):
            if path.name.startswith("done-"):
                continue
            try:
                request = json.loads(path.read_text())
            except ValueError:
                path.unlink()
                continue
            lines.append(f"Request {request}: recorded. Crate requests, and changes to frozen files that two attempts "
                         "ask for, are decided after a rejection; find another way if you can.")
            path.rename(folder / f"done-{path.name}")
        return "\n".join(lines)

    def _gate_basis(self) -> str:
        """A fingerprint of what a person can change that decides a task's gate: approved
        differences and crates, and which files are frozen."""
        state = self.run_state.read()
        basis = {key: state.get(key) for key in ("approved_differences", "approved_crates", "shared")}
        if state.get("approved_imports"):  # only when set, so older runs keep their fingerprint
            basis["approved_imports"] = state["approved_imports"]
        return hashlib.sha256(json.dumps(basis, sort_keys=True).encode()).hexdigest()[:16]

    def _merge_task(self, task_id: str, workspace: Path, seed: int) -> MergeResult:
        """Gate a task's work on fresh inputs and merge it if it passes."""
        done_apis = [api for t in self.board.tasks().values() if t["status"] == MERGED for api in t["apis"]]
        apis = self.board.tasks()[task_id]["apis"]
        self.board.note(task_id, gate_basis=self._gate_basis())

        def gate(path: Path) -> tuple[bool, str]:
            verdict = verify(
                self.project(), path, self._site(task_id), apis=[*done_apis, *apis],
                upstream=False, seed=seed, max_examples=self.config.examples, target_dir=self._target(task_id),
            )
            for item in verdict.gates:
                if item.name == "differential" and not item.passed:
                    add_regressions_later = item.details.get("divergences", {})
                    self._pending_regressions(add_regressions_later)
            if not verdict.passed:
                return False, verdict.for_agent()
            return self._task_coverage(task_id, path)
        merged = self.workspaces.merge(task_id, workspace, gate)
        if merged.merged:
            self._log(f"  merged {task_id}")
            self.workspaces.discard(task_id)
            self._drop_target(task_id)
        return merged

    def _task_coverage(self, task_id: str, path: Path) -> tuple[bool, str]:
        """Measure how much of the task's new Rust the checks run, before it merges.

        The planner rule against infrastructure-only tasks (#11) was only a prompt: code
        couldn't tell whether a task's work was checked. A porter that builds machinery its
        own APIs never use (a comparison tool, a "foundation" layer) adds Rust no check
        runs. That shows here as new lines with zero hits (open item A).
        """
        config = self.config
        if config.task_coverage_minimum <= 0:
            return True, ""
        added = self.workspaces.added_lines(path)
        if sum(len(lines) for lines in added.values()) < config.task_coverage_lines:
            return True, ""
        label = f"{task_id}-coverage"
        try:
            measured = rust_coverage(
                path, self.paths.checks, self.paths.upstream_src, config.module, f"crates/{self.py_crate}",
                target_dir=self._target(label), per_line=True,
            )
        finally:
            self._drop_target(label)
        if "line_hits" not in measured.details:
            self._log(f"  {task_id}: couldn't measure the coverage of its new code; not judged ({measured.summary})")
            return True, ""
        found = new_code_coverage(added, measured.details["line_hits"])
        summary = f"the checks run {found['run']}/{found['lines']} ({found['percent']:.0f}%) of the new Rust lines"
        self.board.note(task_id, new_code_coverage={k: found[k] for k in ("lines", "run", "percent")})
        self._log(f"  {task_id}: {summary}")
        if found["lines"] < config.task_coverage_lines or found["percent"] >= config.task_coverage_minimum:
            return True, ""
        unrun = "\n".join(
            f"- {name}: lines {_ranges(lines)}" for name, lines in sorted(found["unrun"].items(), key=lambda kv: -len(kv[1]))[:15]
        )
        return False, (
            f"[FAIL] task_coverage: {summary}, below the {config.task_coverage_minimum:.0f}% minimum. Code the checks "
            "never run is unchecked: no gate can tell whether it is right. Implement your APIs through code they "
            "call, and delete code nothing calls, such as helpers or tools of your own. If an API really needs "
            "this code and the checks can't reach it, explain why in /work/out/tried.md.\nNew lines never run:\n" + unrun
        )

    def _regate_after_ruling(self, task_id: str, task: dict) -> MergeResult | None:
        """After a person approves a difference, a crate or a frozen-file change, the
        last rejected work may already pass. Check it before paying for a session."""
        previous = task.get("gate_basis")
        workspace = self.workspaces.worktrees / task_id
        if previous is None or previous == self._gate_basis() or not workspace.exists():
            return None
        if not self.workspaces.changed_since_branch(workspace):
            return None
        self._log(f"  {task_id}: a person's ruling changed its gate since the last rejection; checking that work again first")
        # Not a seed any agent session will see: the next attempt is gated on seed + attempts + 1.
        return self._merge_task(task_id, workspace, self.config.seed + 100_000 + task["attempts"])

    def _work_task(self, task_id: str) -> str | tuple[str, str]:
        task = self.board.tasks()[task_id]
        regated = self._regate_after_ruling(task_id, task)
        if regated is not None:
            if regated.merged:
                return MERGED
            # The next session should see the current failure, or the conflict markers it left.
            task = {**task, "failure": regated.detail}
        if task["attempts"] >= self.config.max_attempts:
            self._drop_target(task_id)  # its worktree stays, in case a person reopens it
            return BLOCKED, f"gave up after {task['attempts']} attempts: {task['failure'][-1500:]}"
        role = "debugger" if task["attempts"] >= self.config.debugger_after else "porter"
        workspace = self.workspaces.create(task_id)
        label = f"{task_id}-a{task['attempts'] + 1}"
        result = self._agent(role, label, self._task_prompt(task_id, task, role), self._port_mounts(workspace, task_id), apis=task["apis"])
        self.workspaces.commit(workspace, f"{role}: {task_id}, attempt {task['attempts'] + 1}")
        notes = self._handle_requests()
        if result.status != "ok" and not self.workspaces.changed_since_branch(workspace):
            return RETRY, f"the session ended with {result.status}: {result.text[-800:]}\n{notes}"
        seed = self.config.seed + task["attempts"] + 1  # inputs the agent's own preview didn't use
        merged = self._merge_task(task_id, workspace, seed)
        if merged.merged:
            return MERGED
        self._log(f"  rejected {task_id}: {merged.reason}")
        text = merged.detail if merged.reason == "gate" else f"Your work conflicts with work merged since you started:\n{merged.detail}"
        folder = self.paths.control / "requests"
        crates = [path for path in sorted(folder.glob(f"done-{task_id}-a*.json")) if folder.is_dir()
                  and arbiter.requested_crates([path.read_text(encoding="utf-8", errors="replace")])]
        if merged.reason == "gate" and crates:
            answered = self._arbitrate_requests(f"task {task_id}", [path.read_text(encoding="utf-8", errors="replace") for path in crates], text)
            for path in crates:  # asked once, so the same request isn't arbitrated every attempt
                path.rename(folder / ("answered-" + path.name[len("done-"):]))
            if answered:
                return RETRY, f"{text}\nYour crate requests were answered: see the decisions made during this run.\n{notes}"
        if merged.reason == "gate" and self._shared_change_attempts(task_id) >= 2:
            folder = self.paths.control / "requests"
            filed = sorted(folder.glob(f"done-{task_id}-a*.json"))
            texts = [path.read_text(encoding="utf-8", errors="replace") for path in filed]
            if self._grant_routine(texts, text) or self._arbitrate_requests(f"task {task_id}", texts, text):
                for path in filed:  # answered, so they no longer count toward blocking
                    path.rename(folder / ("granted-" + path.name[len("done-"):]))
                return RETRY, f"{text}\nYour requests were answered: see the decisions made during this run.\n{notes}"
            # Two attempts agree the fix needs a frozen file changed. More porting
            # can't get past that, and only a person can grant it.
            self._drop_target(task_id)
            return BLOCKED, f"needs a change to frozen shared code, requested in two attempts:\n{text}\n{notes}"
        if merged.reason == "conflict":
            return CONFLICT, f"{merged.detail}\nYour work itself wasn't rejected.\n{notes}"
        return RETRY, f"{text}\n{notes}"

    def _rounds_asking_a_person(self, name: str, ignore: set[str] = frozenset()) -> list[str]:
        """Requests filed by this fix loop's rounds, one per round that filed any. Requests
        in ``ignore`` came before a person's ruling and resume, so they don't count."""
        folder = self.paths.control / "requests"
        pattern = re.compile(rf"fix-{re.escape(name)}-(\d+)-")
        rounds: dict[str, str] = {}
        for path in sorted(folder.glob("fix-*.json")) if folder.is_dir() else ():
            match = pattern.match(path.name)
            if match and path.name not in ignore:
                rounds.setdefault(match.group(1), path.read_text(encoding="utf-8", errors="replace"))
        return [rounds[key] for key in sorted(rounds, key=int)]

    def _shared_change_attempts(self, task_id: str) -> int:
        """How many attempts on this task filed a request to change frozen code."""
        folder = self.paths.control / "requests"
        pattern = re.compile(rf"done-{re.escape(task_id)}-a(\d+)-")
        attempts = set()
        for path in sorted(folder.glob("done-*.json")) if folder.is_dir() else ():
            match = pattern.match(path.name)
            if not match:
                continue
            try:
                request = json.loads(path.read_text())
            except ValueError:
                continue
            if request.get("type") == "shared_change":
                attempts.add(match.group(1))
        return len(attempts)

    def _pending_regressions(self, divergences: dict) -> None:
        pending = self.paths.control / "pending_regressions.json"
        existing = json.loads(pending.read_text()) if pending.exists() else {}
        existing.update(divergences)
        atomic_write(pending, json.dumps(existing))

    def _flush_regressions(self) -> None:
        """Add saved failures to the locked checks. Only harness code may do this."""
        pending = self.paths.control / "pending_regressions.json"
        if not pending.exists():
            return
        add_regressions(self.paths.checks, json.loads(pending.read_text()))
        pending.unlink()
        self._lock_checks()

    def _phase_port(self) -> None:
        self.board.release_all()  # claims left by a run that crashed or was killed
        for task_id in recover_landed(self.board, self.workspaces):
            self._log(f"  {task_id} had merged before the last stop; marked merged without running it again")
            self.workspaces.discard(task_id)
            self._drop_target(task_id)
        run_board(self.board, self._work_task, max_agents=self.config.max_agents, on_error=lambda t, e: self._log(f"  harness error in {t}: {e}"))
        self._flush_regressions()
        unfinished = self.board.unfinished()
        if unfinished:
            summary = {task_id: task["status"] for task_id, task in unfinished.items()}
            raise RunStopped(f"tasks not finished: {summary}")
        self._fix_until("final_parity", lambda: self._verify_main(), "The whole port must match the original now.")

    def _verify_main(self, *, seed: int | None = None, examples: int | None = None) -> Verification:
        verdict = verify(
            self.project(), self.paths.port, self._site("main"), seed=self.config.seed if seed is None else seed,
            max_examples=examples or self.config.examples, target_dir=self._target("main"),
        )
        for gate in verdict.gates:
            self._record(gate, f"main_{gate.name}")
            if gate.name == "differential" and not gate.passed:
                self._pending_regressions(gate.details.get("divergences", {}))
        return verdict

    def _fix_until(self, name: str, check, intro: str, *, extended: bool = False) -> Verification:
        """Send failures to a debugger until the check passes or the rounds run out."""
        verdict = check()
        # The last rejected attempt, so its work isn't redone, even after the run resumes.
        carried, rejection = self._load_carry(name)
        earlier_requests = {path.name for path in (self.paths.control / "requests").glob("*.json")} if (self.paths.control / "requests").is_dir() else set()
        for round_number in range(1, self.config.fix_rounds + 1):
            if verdict.passed:
                return verdict
            self._flush_regressions()
            task = f"fix-{name}-{round_number}"
            workspace = self.workspaces.create(task, start=carried)
            prompt = f"{intro}\n\nThe main branch fails with:\n{verdict.for_agent()}\n\n"
            if rejection:
                prompt += (
                    "Your workspace already holds the previous attempt. Its fixes are there, so build on them. "
                    f"The harness rejected that attempt, using new random inputs, because:\n{rejection}\n\n"
                )
            prompt += "Check your work with: python -m portwright.agent_check port"
            self._agent("debugger", task, prompt, self._port_mounts(workspace, task))
            self.workspaces.commit(workspace, f"debugger: {task}")
            merged = self.workspaces.merge(task, workspace, lambda path: self._gate_full(path, task))
            if merged.merged:
                carried, rejection = None, ""
                self._save_carry(name, None, "")
            else:
                rejection = merged.detail[-4000:]
                self._log(f"  rejected {task}: {merged.reason}\n{rejection[-1500:]}")
                asked = self._rounds_asking_a_person(name, ignore=earlier_requests)
                if len(asked) >= 2 and (self._grant_routine(asked, rejection)
                                        or self._arbitrate_requests(name, asked, rejection, self._signatures(verdict))):
                    # Answered, so these rounds' requests no longer count toward stopping.
                    earlier_requests |= {path.name for path in (self.paths.control / "requests").glob("*.json")}
                    rejection += "\nYour requests were answered: see the decisions made during this run."
                elif len(asked) >= 2:
                    # Two debuggers agree only a person can unblock this. isodate's run spent
                    # five rounds filing the same sys.modules request (#65).
                    raise RunStopped(
                        f"{name} needs a person's decision, requested in {len(asked)} rounds: "
                        f"{asked[-1][:1500]}\nSee control/requests, then grant, approve or decide, and resume."
                    )
                if merged.reason == "gate":
                    carried = self.workspaces.revision(workspace)
                    self.workspaces.keep(carried)
                else:  # a conflict can't be built on, so start again from main
                    carried = None
                self._save_carry(name, carried, rejection)
            self.workspaces.discard(task)
            resources.remove_tree(self._target(task))
            verdict = check()
        if not verdict.passed and not extended:
            # Before stopping, let the arbiter approve harmless differences or rule on the
            # rest, and give the debuggers one more set of rounds if it changed anything.
            question = (f"`{name}` still fails after {self.config.fix_rounds} debugger rounds. Approve the differences "
                        "that are harmless, hold the crucial ones, and rule on anything the debuggers keep getting wrong.\n\n"
                        f"The failure:\n{verdict.for_agent()[:12000]}")
            decided = self._arbitrate(name, question, arbiter.Options(
                allowed={"rule", "approve_difference", "grant", "hold"}, signatures=self._signatures(verdict)))
            if decided:
                verdict = check()
                if verdict.passed:
                    return verdict
                return self._fix_until(name, check, intro, extended=True)
        if not verdict.passed:
            raise RunStopped(f"{name} still failing after {self.config.fix_rounds} rounds: {verdict.for_agent()[:1500]}")
        return verdict

    def _save_carry(self, name: str, revision: str | None, rejection: str) -> None:
        """Remember a fix loop's last rejected attempt, so a resumed run builds on it (#121)."""
        def save(data):
            carry = data.setdefault("fix_carry", {})
            if revision:
                carry[name] = {"revision": revision, "rejection": rejection[-4000:]}
            else:
                carry.pop(name, None)
        self.run_state.update(save)

    def _load_carry(self, name: str) -> tuple[str | None, str]:
        saved = self.run_state.read().get("fix_carry", {}).get(name)
        if not saved:
            return None, ""
        exists = self.workspaces._git("cat-file", "-e", f"{saved['revision']}^{{commit}}", check=False).returncode == 0
        if not exists:
            return None, ""
        self._log(f"  {name}: continuing from the last rejected attempt ({saved['revision'][:9]})")
        return saved["revision"], saved.get("rejection", "")

    @staticmethod
    def _signatures(verdict) -> set[str]:
        return {sig for gate in getattr(verdict, "gates", []) if not gate.passed for sig in arbiter.signatures_in(gate.details)}

    def _arbitrate_requests(self, situation: str, requests: list[str], failure: str, signatures: set[str] = frozenset()) -> bool:
        """Two attempts or rounds asked for something only a person could give: let the
        arbiter answer instead of stopping the run. Differences are approved only where the
        whole port is compared (``signatures``), not for a single task."""
        allowed = {"rule", "grant", "approve_crate", "hold"} | ({"approve_difference"} if signatures else set())
        question = ("Agents asked for something only a person could give, in two attempts or rounds. Their requests:\n"
                    + "\n".join(requests[-6:])[:8000] + f"\n\nThe last failure:\n{failure[-6000:]}")
        options = arbiter.Options(allowed=allowed, signatures=set(signatures), crates=arbiter.requested_crates(requests))
        return bool(self._arbitrate(situation, question, options))

    def _gate_full(self, path: Path, name: str) -> tuple[bool, str]:
        verdict = verify(
            self.project(), path, self._site(name), seed=self.config.seed + 7,
            max_examples=self.config.examples, target_dir=self._target(name),
        )
        return verdict.passed, verdict.for_agent()

    # ---------------------------------------------------------------- 5. harden

    def _add_fuzz_targets(self) -> None:
        if (self.paths.port / "fuzz" / "fuzz_targets").is_dir():
            return
        fuzz_out = self.paths.build / "fuzz_out"
        fuzz_out.mkdir(parents=True, exist_ok=True)
        self._agent(
            "test_writer", "fuzz",
            f"Stage: fuzz targets. Write cargo-fuzz targets for `{self.core_crate}` in /work/fuzz (Cargo.toml and "
            f"fuzz_targets/*.rs), one per public entry point that takes untrusted input. Read the Rust in /work/port. "
            f"The path dependency must be ../crates/{self.core_crate}.",
            {str(self.paths.port): "/work/port:ro", str(self.paths.checks): "/work/checks:ro", str(fuzz_out): "/work/fuzz"},
        )
        task = "add-fuzz"
        workspace = self.workspaces.create(task)
        if not (fuzz_out / "Cargo.toml").exists():
            self.workspaces.discard(task)
            return
        shutil.copytree(fuzz_out, workspace / "fuzz", ignore=shutil.ignore_patterns("target", "corpus", "artifacts"), dirs_exist_ok=True)
        (workspace / "fuzz" / ".gitignore").write_text("target/\ncorpus/\nartifacts/\ncoverage/\n")
        self.workspaces.commit(workspace, "test_writer: add fuzz targets")
        self.workspaces.merge(task, workspace, lambda path: (True, ""))
        self.workspaces.discard(task)
        shared = {f"fuzz/{key}": value for key, value in hash_tree(self.paths.port / "fuzz").items() if key.split("/")[0] in ("fuzz_targets", "Cargo.toml")}
        self.run_state.update(lambda d: d["shared"].update(shared))

    def _harden_basis(self) -> dict:
        state = self.run_state.read()
        return {"head": self.workspaces.head(), "checks": state.get("checks_hash"), "approved": state.get("approved_differences")}

    def _harden_step(self, cycle, name: str, run, label: str | None = None):
        """Run one step of hardening, or reuse its result from before a restart (#263).

        A result is kept with its cycle and the port's commit, checks and approvals, and
        reused only while all of them are unchanged. Hardening re-ran from cycle 1 after
        every container restart, so a long cycle (fuzzing alone can take over an hour)
        could never finish when restarts came every few hours."""
        progress = self.run_state.read().get("harden_progress") or {}
        kept = progress.get("steps", {}).get(name)
        if kept is not None and progress.get("cycle") == cycle and progress.get("basis") == self._harden_basis():
            self._log(f"  {name}: kept from before the restart")
            return self._record(GateResult(**kept), label) if isinstance(kept, dict) else kept
        result = run()
        basis = self._harden_basis()  # a fix merged during the step moves main

        def save(data: dict) -> None:
            saved = data.get("harden_progress") or {}
            if saved.get("cycle") != cycle or saved.get("basis") != basis:
                saved = {"cycle": cycle, "basis": basis, "steps": {}}
            saved["steps"][name] = result.to_dict() if isinstance(result, GateResult) else True
            data["harden_progress"] = saved

        self.run_state.update(save)
        return result

    def _start_harden_cycle(self, cycle) -> None:
        """Note the cycle hardening is in; steps kept for another cycle no longer count."""
        def start(data: dict) -> None:
            if (data.get("harden_progress") or {}).get("cycle") != cycle:
                data["harden_progress"] = {"cycle": cycle, "basis": None, "steps": {}}
        self.run_state.update(start)

    def _phase_harden(self) -> None:
        config = self.config
        self._add_fuzz_targets()
        first = (self.run_state.read().get("harden_progress") or {}).get("cycle", 1)
        cycles = range(first, config.harden_cycles + 1) if isinstance(first, int) else range(0)
        for cycle in cycles:
            self._log(f"  harden cycle {cycle}")
            self._start_harden_cycle(cycle)
            seed = config.seed + 1000 * cycle
            self._harden_step(cycle, "long", lambda: self._fix_until(
                f"long{cycle}",
                lambda: self._verify_main(seed=seed, examples=config.hard_examples),
                "A long run with new random inputs found differences. Fix the Rust.",
            ))
            holdout = self._harden_step(cycle, "holdout", lambda: self._record(self._holdout_gate(), "holdout_tests"), "holdout_tests")
            fuzz = self._harden_step(cycle, "fuzz", self._fuzz)
            problems = []
            if not holdout.passed:
                # Names only: the tests themselves stay hidden.
                problems.append("Held-back upstream tests fail, which suggests fitting to visible tests:\n" + "\n".join(holdout.details.get("failed", [])))
            if not fuzz.passed:
                problems.append(f"Fuzzing found crashes:\n{json.dumps(fuzz.details.get('crashes', {}), indent=1)[:5000]}")
            if problems:
                text = "\n\n".join(problems)
                task = f"fix-harden-{cycle}"
                workspace = self.workspaces.create(task)
                self._agent("debugger", task, f"{text}\n\nCheck your work with: python -m portwright.agent_check port", self._port_mounts(workspace, task))
                self.workspaces.commit(workspace, f"debugger: {task}")
                self.workspaces.merge(task, workspace, lambda path: self._gate_full(path, task))
                self.workspaces.discard(task)
                self._drop_target(task)
                continue

            def mutate(seed=seed) -> GateResult:
                try:
                    return self._record(
                        mutation_gate(
                            self.paths.port, self.paths.checks, self.reference, f"crates/{self.py_crate}", self.paths.build / "mutation",
                            sample=config.mutation_sample, minimum=config.mutation_minimum, seed=seed, target_dir=self._target("mutation"),
                            approved=self.run_state.read()["approved_differences"],
                        )
                    )
                finally:
                    # Three source copies and three Rust targets, one per worker.
                    resources.remove_tree(self.paths.build / "mutation")
                    self._drop_target("mutation")

            mutation = self._harden_step(cycle, "mutation", mutate)
            missed = mutation.details.get("missed", [])
            if missed and cycle < config.harden_cycles:
                self._strengthen(missed)
                continue
            break
        self._start_harden_cycle("after")
        self._harden_step("after", "holdout", lambda: self._record(self._holdout_gate(), "holdout_tests"), "holdout_tests")
        self._harden_step("after", "coverage", lambda: self._record(self._rust_coverage()))
        self._review("harden")
        self.run_state.update(lambda d: d.pop("harden_progress", None))

    def _holdout_gate(self) -> GateResult:
        site = self._site("main")
        if not list(site.rglob("*.so")):
            self._verify_main()
        return upstream_gate(self.paths.tests_full, self.reference, {**self.reference, "path": str(site)}, name="holdout_tests")

    def _strengthen(self, missed: list[dict]) -> None:
        """Undetected Rust bugs mean a blind spot, so the test writer fixes them, not the porter."""
        self._change_locked_checks(
            "strengthen", "self_comparison",
            "Stage: strengthen. These bugs planted in the Rust weren't caught. Add input rules to /work/checks so "
            "they would be, or explain in /work/out/tried.md why a change can't alter behavior. Don't weaken anything.\n"
            + json.dumps(missed, indent=1),
            {str(self.paths.checks): "/work/checks", str(self.paths.port): "/work/port:ro"},
        )

    def _change_locked_checks(self, label: str, gate_label: str, prompt: str, mounts: dict[str, str]) -> GateResult:
        """Let the test writer change the locked checks, and keep the change only if the
        checks still agree with the original and nothing earlier was dropped.

        A broken or nondeterministic check used to be locked as left, and then sent
        debuggers chasing it until the run stopped.
        """
        before = self.paths.build / "checks-before" / label
        if before.exists():
            shutil.rmtree(before)
        shutil.copytree(self.paths.checks, before)
        self.run_state.update(lambda d: d.update(checks_change_pending={
            "label": label, "gate_label": gate_label, "backup": str(before.relative_to(self.paths.build))}))
        self._agent("test_writer", label, prompt, mounts)
        # The checks exactly as the session left them, so a resumed run can tell its change
        # from anything done to the checks afterwards (#264).
        after = hash_tree(self.paths.checks)
        self.run_state.update(lambda d: d["checks_change_pending"].update(after=after))
        return self._settle_checks_change(label, gate_label)

    def _settle_checks_change(self, label: str, gate_label: str) -> GateResult:
        """Keep a test writer's change to the locked checks, and lock it, only if nothing
        earlier was dropped and the checks still agree with the original; otherwise put
        the checks back as they were before the stage."""
        before = self.paths.build / "checks-before" / label
        lost = self._checks_lost(before)
        self_check = self_comparison_gate(
            self.paths.checks, self.reference, api=self.api, seed=self.config.seed, max_examples=self.config.examples,
        )
        if lost or not self_check.passed:
            reason = f"it removed {', '.join(lost[:10])}" if lost else f"the checks disagree with the original itself: {self_check.summary}"
            shutil.rmtree(self.paths.checks)
            shutil.copytree(before, self.paths.checks)
            self._log(f"  {label}: discarded the test writer's changes, because {reason}")
            self_check = GateResult(gate_label, False, f"changes discarded, because {reason}", self_check.details)
        add_regressions(self.paths.checks, {})  # restores the harness-owned regression runner
        self._record(self_check, gate_label)
        self._lock_checks()
        self.run_state.update(lambda d: d.pop("checks_change_pending", None))
        return self_check

    def _settle_interrupted_checks_change(self) -> None:
        """Settle a change to the locked checks that a restart cut off between the test
        writer's session and the lock (#264).

        Left alone, the resumed run met checks that differed from their lock, and every
        debugger round failed integrity until the run stopped. The stage is finished, by
        the same validation it would have run, only when the backup from before the
        session still matches the lock and the checks are exactly as the session left
        them (the hash recorded when it ended). Otherwise, including a restart during the
        session itself, the checks from before the stage are put back. Nothing is ever
        locked as found."""
        pending = self.run_state.read().get("checks_change_pending")
        if pending is None:
            return
        label, gate_label = pending["label"], pending["gate_label"]
        before = self.paths.build / "checks-before" / label
        locked = self.run_state.read().get("checks_hash")
        if not before.is_dir():
            self._log(f"  {label}: a restart cut off a checks change whose backup is gone; leaving the checks as they are")
            self.run_state.update(lambda d: d.pop("checks_change_pending", None))
            return
        if hash_tree(before) == locked and pending.get("after") is not None and hash_tree(self.paths.checks) == pending["after"]:
            self._log(f"  {label}: a restart cut off the checks change before it was locked; validating it now")
            self._settle_checks_change(label, gate_label)
            return
        reason = ("the session itself was cut off" if pending.get("after") is None
                  else "the checks changed after the session" if hash_tree(before) == locked
                  else "the backup no longer matches the lock")
        shutil.rmtree(self.paths.checks)
        shutil.copytree(before, self.paths.checks)
        self._log(f"  {label}: a restart cut off the checks change and {reason}; put back the checks from before the stage")
        self.run_state.update(lambda d: d.pop("checks_change_pending", None))

    def _checks_lost(self, before: Path) -> list[str]:
        """Check files, and saved regression inputs, that a test-writer stage removed."""
        now = hash_tree(self.paths.checks)
        lost = [name for name in hash_tree(before) if name not in now and "__pycache__" not in name]
        old = before / "regressions.json"
        if old.exists():
            current = self.paths.checks / "regressions.json"
            kept = {json.dumps(item, sort_keys=True) for item in json.loads(current.read_text())} if current.exists() else set()
            dropped = [item for item in json.loads(old.read_text()) if json.dumps(item, sort_keys=True) not in kept]
            if dropped:
                lost.append(f"{len(dropped)} saved regression inputs")
        return lost

    def _review(self, label: str) -> None:
        self._agent(
            "reviewer", f"review-{label}",
            "Review the Rust in /work/port. Write /work/out/review.md. You can't change code.",
            {str(self.paths.port): "/work/port:ro", str(self.paths.checks): "/work/checks:ro"},
        )

    # ---------------------------------------------------------------- 6. optimize

    def _try_change(self, task: str, role: str, prompt: str, extra_gate) -> GateResult:
        """Let an agent change the code. It merges only if every gate still passes."""
        self.workspaces.discard(task)
        workspace = self.workspaces.create(task)
        self._agent(role, task, prompt, self._port_mounts(workspace, task))
        if not self.workspaces.commit(workspace, f"{role}: {task}") and not self.workspaces.changed_since_branch(workspace):
            self.workspaces.discard(task)
            self._drop_target(task)
            return GateResult(role, False, "the agent changed nothing", {})
        outcome: dict = {}

        def gate(path: Path) -> tuple[bool, str]:
            verdict = verify(
                self.project(), path, self._site(task), seed=self.config.seed + 11,
                max_examples=self.config.examples, target_dir=self._target(task),
            )
            if not verdict.passed:
                outcome["gate"] = GateResult(role, False, f"parity broke: {verdict.for_agent()[:600]}", {})
                return False, verdict.for_agent()
            extra = extra_gate(path, verdict)
            outcome["gate"] = extra
            return extra.passed, extra.summary
        merged = self.workspaces.merge(task, workspace, gate)
        result = outcome.get("gate") or GateResult(role, False, merged.detail[:500] or "the merge failed", {})
        if not merged.merged:
            self.run_state.update(lambda d: d["rejected"].append({"task": task, "reason": result.summary}))
        self.workspaces.discard(task)
        self._drop_target(task)
        return result

    def _unfreeze_shared_code(self) -> None:
        """Shared Rust files were frozen so parallel porters couldn't collide. Once porting
        is over, fixes may need them, and workarounds for the freeze make worse code.
        Fuzz targets stay frozen, so nobody can weaken them."""
        self.run_state.update(lambda d: d.update(shared={k: v for k, v in d["shared"].items() if not k.startswith("crates/")}))

    def _phase_fix_review(self) -> None:
        self._fix_review_findings("review")

    def _fix_review_findings(self, stage: str) -> None:
        """Turn the reviewer's behavior findings into checks, then fix the Rust against them.

        The Python still decides every expected answer, so a wrong finding can't make
        the port worse: if the original agrees with the port, the new checks just pass.
        """
        review = self.paths.public / "review.md"
        if not review.exists():
            return
        self._unfreeze_shared_code()
        self_check = self._change_locked_checks(
            f"{stage}-checks", f"self_comparison_after_{stage}",
            "Stage: review findings. A reviewer read the Rust port and reported the problems below. For each "
            "finding that claims the port *behaves* differently from the original (crashes, wrong results, "
            "different errors, unsupported inputs), add inputs to /work/checks that reach it, so the comparison "
            "catches it. Use explicit `@example`s for the reviewer's repros as well as generated inputs. Skip "
            "findings about style or speed. Don't weaken or remove anything.\n\n" + review.read_text(encoding="utf-8"),
            self._test_writer_mounts((str(self.paths.port), "/work/port:ro")),
        )
        if not self_check.passed:
            return  # the old checks are back; nothing new for debuggers to fix
        # Record what the new checks actually reproduced, so the report can say which
        # findings were fixed. A check that passes says nothing about a finding it
        # couldn't reach, so passing checks alone don't mean the review is settled (#60).
        first = self._verify_main()
        reproduced = sorted(
            {signature for gate in first.gates if not gate.passed for signature in gate.details.get("divergences", {})}
            | {f"{gate.name}: {test}" for gate in first.gates if not gate.passed for test in gate.details.get("failed", [])}
        )

        def note(fixed: bool) -> None:
            self.run_state.update(lambda d: d.setdefault("review_followups", {}).__setitem__(
                stage, {"reproduced": reproduced, "fixed": fixed}))
        note(False)
        pending = [first]
        self._fix_until(stage, lambda: pending.pop() if pending else self._verify_main(),
                        "New checks reproduce problems a reviewer found. Fix the Rust so the port matches the original.")
        note(True)

    def _phase_cleanup(self) -> None:
        self._unfreeze_shared_code()
        before = count_rust_lines(self.paths.port)
        review = self.paths.public / "review.md"
        findings = review.read_text(encoding="utf-8") if review.exists() else "No review available."

        def simpler(path: Path, _verdict: Verification) -> GateResult:
            after = count_rust_lines(path)
            passed = after <= before * 1.05
            return GateResult("cleanup", passed, f"Rust lines went from {before} to {after} (5% growth allowed)", {"before": before, "after": after})
        prompt = (
            f"Make the Rust simpler and more idiomatic without changing behavior.\n\nReviewer's findings:\n{findings}"
            f"{self._coverage_hints()}\n\nCheck your work with: python -m portwright.agent_check port"
        )
        self._record(self._try_change("cleanup", "cleanup", prompt, simpler))

    def _phase_performance(self) -> None:
        benchmarks = load_benchmarks(self.paths.checks)
        if not benchmarks:
            self._record(GateResult("performance", False, "no benchmarks were written", {}))
            return
        verdict = self._verify_main()
        if not verdict.passed:
            raise RunStopped("parity broke before performance work")
        for round_number in range(1, self.config.performance_rounds + 1):
            baseline = run_benchmarks({**self.reference, "path": verdict.site}, benchmarks)
            prompt = (
                "Make the port faster without changing behavior. Profile first, then change the slowest code. "
                f"Benchmarks through Python are in /work/checks/benchmarks.json. Current nanoseconds per call:\n"
                f"{json.dumps({k: v.get('median_ns') for k, v in baseline.items()}, indent=1)}\n"
                f"Also keep Criterion benchmarks in crates/{self.core_crate}/benches.\n"
                "Check your work with: python -m portwright.agent_check port"
            )

            def faster(_path: Path, candidate: Verification) -> GateResult:
                return performance_gate(baseline, run_benchmarks({**self.reference, "path": candidate.site}, benchmarks))
            task = f"performance-{round_number}"
            result = self._record(self._try_change(task, "performance", prompt, faster), task)
            if not result.passed:
                break  # keep going only while it's still finding real gains
            verdict = self._verify_main()

    # ---------------------------------------------------------------- 7. final review and report

    def _phase_final_review(self) -> None:
        # Both pycompat final reviews confirmed a behavior difference after the last fix
        # round, so it could only be reported. Their findings now get one more round.
        self._review("final")
        self._fix_review_findings("final_review")

    def _fuzz(self) -> GateResult:
        """Fuzz main, and remember which commit that covered."""
        head = self.workspaces.head()
        try:
            result = self._record(fuzz_gate(self.paths.port, seconds_per_target=self.config.fuzz_seconds, target_dir=self._target("fuzz")))
        finally:
            self._drop_target("fuzz")
        self.run_state.update(lambda d: d.update(fuzzed_commit=head))
        return result

    def _phase_report(self) -> None:
        state = self.run_state.read()
        benchmarks = load_benchmarks(self.paths.checks) if self.paths.checks.exists() else []
        speed = {}
        native = {}
        finished = not state["stopped"]
        if finished:
            verdict = self._verify_main()
            if verdict.site:
                # A sample of matched calls again, where nothing shows the port it's compared (open item AD).
                self._record(plain_replay_gate(verdict.site, self.config.module, verdict.samples))
            self._record(self._holdout_gate(), "holdout_tests")
            if self.config.dependents:
                self._record(self._drop_in_gate())
            for version in self.config.also_python:
                self._record(self._other_python_gate(version))
            if state.get("fuzzed_commit") and state["fuzzed_commit"] != self.workspaces.head():
                # Rust merged after hardening (review fixes, cleanup, performance) was never
                # fuzzed, and could even stop the frozen targets building. The verdict
                # counts this gate, so it has to describe the code being reported.
                self._log("  main changed since it was fuzzed; fuzzing again")
                self._fuzz()
            if benchmarks and verdict.site:
                reference = run_benchmarks(self.reference, benchmarks)
                port = run_benchmarks({**self.reference, "path": verdict.site}, benchmarks)
                speed = {"reference": reference, "port": port, "speedups": speedups(reference, port)}
            native = run_native_benchmarks(self.paths.port, self.core_crate, target_dir=self._target("main"))
        write_report(self.paths, self.config, self.run_state.read(), self.board.tasks(), speed, native)
        self.workspaces.commit(self.paths.port, "Add conformance report")
