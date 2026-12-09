"""Run real projects that use a library against its port, to find behavior the gates miss.

For each dependent in ``tools/dependents/<lib>.json`` this builds fresh venvs (the same
Python as the gates), installs the dependent and its locked dependencies, and runs the
dependent's own pytest suite:

- twice with the original library, at the commit the port was made from, so flaky tests
  can be told apart from real differences;
- once (or more) with the port, as a drop-in wheel that installs under the original's
  distribution name and version (portwright.dropin), so the dependent's own
  ``importlib.metadata`` checks and requirements see the original.

A test is flagged only if it passed in every original run and failed or errored with
the port. Tests that fail with the original, or flip between the two original runs, are
counted but not flagged. ``tools/dependents/run.py`` runs it as a report; a run started
with ``--dependents LIB`` also records it as the drop-in gate.

It runs on the host and needs git, uv, and network access to PyPI and GitHub; building
the wheel also needs Docker and the toolchain image. Dependents' tests run unsandboxed on
the host, so list only projects you'd run the tests of anyway.
"""

from __future__ import annotations

import argparse
import datetime
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import xml.etree.ElementTree as ElementTree
from dataclasses import dataclass, field
from pathlib import Path

from portwright.dropin import make_drop_in

REPO = Path(__file__).resolve().parents[1]
CONFIG_DIR = REPO / "tools" / "dependents"
IMAGE = "portwright-toolchain:dev"
TEST_TIMEOUT = 30 * 60
FAILING = ("failed", "error")
# Worst outcome wins when a test has more than one entry (a setup error, then a teardown one).
RANK = {"passed": 0, "skipped": 1, "failed": 2, "error": 3}


def normalize(name: str) -> str:
    return re.sub(r"[-_.]+", "-", name).lower()


def run(command: list[str], **kwargs) -> subprocess.CompletedProcess:
    return subprocess.run(command, check=True, text=True, **kwargs)


def checkout(url: str, commit: str, path: Path) -> Path:
    """A clone of ``url`` at exactly ``commit``, reused between runs."""
    if not (path / ".git").is_dir():
        shutil.rmtree(path, ignore_errors=True)
        run(["git", "clone", "-q", url, str(path)])
    head = subprocess.run(["git", "-C", str(path), "rev-parse", "HEAD"], capture_output=True, text=True).stdout.strip()
    if head != commit:
        run(["git", "-C", str(path), "fetch", "-q", "origin", commit], capture_output=True)
        run(["git", "-C", str(path), "checkout", "-q", "--detach", commit])
    run(["git", "-C", str(path), "clean", "-qfdx"])
    return path


def build_wheel(port_dir: Path, out: Path) -> Path:
    """Build the port's Python package in the toolchain image, as the build gate does."""
    source = out / "port-src"
    shutil.rmtree(source, ignore_errors=True)
    shutil.copytree(port_dir, source, ignore=shutil.ignore_patterns("target"))
    wheels = out / "wheel"
    shutil.rmtree(wheels, ignore_errors=True)
    wheels.mkdir(parents=True)
    bindings = sorted(source.glob("crates/*-port-py/Cargo.toml"))
    if len(bindings) != 1:
        sys.exit(f"expected one bindings crate in {port_dir}/crates, found {len(bindings)}")
    run([
        "docker", "run", "--rm", "--user", f"{os.getuid()}:{os.getgid()}", "-e", "HOME=/tmp",
        "-v", f"{source}:/src", "-v", f"{wheels}:/out", "-w", "/src", IMAGE,
        "maturin", "build", "--release", "-m", str(bindings[0].relative_to(source)), "-o", "/out",
    ])
    return next(wheels.glob("*.whl"))


@dataclass
class Variant:
    label: str  # original-1, original-2, port-1, ...
    is_port: bool


@dataclass
class Outcome:
    variant: str
    tests: dict[str, tuple[str, str]] = field(default_factory=dict)  # id -> (outcome, message)
    exit_code: int = 0
    problem: str = ""  # set when the run itself broke, e.g. nothing could be collected
    loaded_from: str = ""


def pytest_command(python: Path, dependent: dict, tree: Path, junit: Path) -> list[str]:
    """The dependent's own tests, named from its own folder.

    ``--rootdir`` because a dependent with no pytest config of its own (litecli) let
    pytest walk up to the work folder's parents. When those held a config, test names
    took in the run's folder (``...original-1.tree.tests...``), so no test matched
    between runs and every one counted as flaky.
    """
    return [str(python), "-m", "pytest", *dependent.get("tests", []), "-p", "no:cacheprovider", "-q",
            f"--rootdir={tree}", f"--junitxml={junit}", *dependent.get("pytest_args", [])]


def read_junit(path: Path) -> dict[str, tuple[str, str]]:
    tests: dict[str, tuple[str, str]] = {}
    for case in ElementTree.parse(path).getroot().iter("testcase"):
        test_id = f"{case.get('classname', '')}::{case.get('name', '')}"
        outcome, message = "passed", ""
        for tag in ("error", "failure", "skipped"):
            child = case.find(tag)
            if child is not None:
                outcome = {"failure": "failed"}.get(tag, tag)
                message = (child.get("message") or "") + "\n" + (child.text or "")
                break
        previous = tests.get(test_id)
        if previous is None or RANK[outcome] > RANK[previous[0]]:
            tests[test_id] = (outcome, message.strip())
    return tests


class Runner:
    def __init__(self, config: dict, work: Path, uv: str, wheel: Path | None, config_dir: Path = CONFIG_DIR):
        self.config = config
        self.work = work
        self.uv = uv
        self.wheel = wheel
        self.config_dir = Path(config_dir)
        self.original_version: str | None = None
        self.drop_in: Path | None = None
        self.original = checkout(config["original"]["git"], config["original"]["commit"], work / "src" / f"{config['lib']}-original")

    def venv(self, path: Path) -> Path:
        shutil.rmtree(path, ignore_errors=True)
        run([self.uv, "venv", "-q", "--python", self.config["python"], str(path)])
        return path / "bin" / "python"

    def install(self, python: Path, *args: str) -> None:
        run([self.uv, "pip", "install", "-q", "--python", str(python), "--no-deps", *args])

    def write_aliases(self, python: Path) -> None:
        """Make ``import <alias>`` load the library, per the config's ``module_aliases``.

        tomli is the standard library's ``tomllib``, so its dependents import ``tomllib`` on
        Python 3.11 and later and never reach the library on the gates' Python. A ``.pth``
        line binds each alias to the library in ``sys.modules`` when the venv starts, in the
        original's runs and the port's alike, so both are compared on the same imports.
        """
        aliases = self.config.get("module_aliases") or {}
        if not aliases:
            return
        for name in (*aliases, *aliases.values()):
            if not re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]*(\.[A-Za-z_][A-Za-z0-9_]*)*", name):
                raise ValueError(f"module_aliases: {name!r} isn't a module name")
        purelib = run([str(python), "-I", "-c", "import sysconfig; print(sysconfig.get_paths()['purelib'])"],
                      capture_output=True).stdout.strip()
        # A .pth line that starts with "import" is run by site at startup; it must stay one line.
        line = "import sys, importlib; " + "; ".join(
            f"sys.modules[{alias!r}] = importlib.import_module({target!r})" for alias, target in sorted(aliases.items()))
        Path(purelib, "_portwright_module_aliases.pth").write_text(line + "\n")

    def lock(self, dependent: dict) -> None:
        """Pin the dependent's dependencies and test tools, without the library or the dependent."""
        source = checkout(dependent["git"], dependent["commit"], self.work / "src" / dependent["name"])
        requirements = self.work / f"{dependent['name']}.in"
        requirements.write_text("\n".join([str(source), *dependent.get("test_requirements", [])]) + "\n")
        compiled = run([
            self.uv, "pip", "compile", "-q", "--python-version", self.config["python"][:4],
            "--no-header", "--no-annotate", str(requirements),
        ], capture_output=True).stdout
        excluded = {normalize(self.config["distribution"]), normalize(dependent["name"])}
        lines = []
        for line in compiled.splitlines():
            if line.strip().startswith((str(source), "file:", "-e ")):
                continue  # the dependent itself, compiled from its checkout
            name = re.split(r"[=<>@ \[;]", line.strip(), maxsplit=1)[0]
            if name and normalize(name) not in excluded:
                lines.append(line.strip())
        header = (f"# Exact versions for {dependent['name']} {dependent['version']}'s tests, without "
                  f"{self.config['distribution']} (the original or the port is installed separately).\n"
                  f"# Regenerate with: python tools/dependents/run.py --lib {self.config['lib']} --lock\n")
        (self.config_dir / dependent["lock"]).write_text(header + "\n".join(lines) + "\n")

    def run_variant(self, dependent: dict, source: Path, variant: Variant) -> Outcome:
        place = self.work / "runs" / dependent["name"] / variant.label
        python = self.venv(place / "venv")
        self.install(python, "-r", str(self.config_dir / dependent["lock"]))
        self.install(python, str(source))
        distribution = self.config["distribution"]
        if variant.is_port:
            if self.drop_in is None:
                self.drop_in = make_drop_in(self.wheel, distribution, self.original_version or "0", self.work / "drop-in")
            self.install(python, str(self.drop_in))
        else:
            self.install(python, str(self.original))
            if self.original_version is None:
                self.original_version = subprocess.run(
                    [str(python), "-I", "-c", f"import importlib.metadata as m; print(m.version({distribution!r}))"],
                    capture_output=True, text=True,
                ).stdout.strip() or None
        self.write_aliases(python)
        outcome = Outcome(variant.label)
        module = self.config["import_name"]
        # Both versions install as the original's distribution, so what tells them apart
        # is whether the import name loads compiled code.
        probe = (f"import importlib.metadata as m, pathlib, {module}; "
                 f"native = any(p.suffix in ('.so', '.pyd') for p in pathlib.Path({module}.__file__).parent.iterdir()); "
                 f"print(','.join(m.packages_distributions().get({module!r}, [])), native, {module}.__file__)")
        owners, _, rest = subprocess.run(
            [str(python), "-I", "-c", probe], capture_output=True, text=True,
        ).stdout.strip().partition(" ")
        native, _, outcome.loaded_from = rest.partition(" ")
        if {normalize(owner) for owner in owners.split(",") if owner} != {normalize(distribution)} \
                or (native == "True") != variant.is_port:
            outcome.problem = (f"`import {module}` came from {owners or 'nothing'} ({outcome.loaded_from}), "
                               f"not only the {'port' if variant.is_port else 'original'} installed as {distribution}")
            return outcome
        # A fresh copy each run, so nothing one run writes can reach the next.
        tree = place / "tree"
        shutil.rmtree(tree, ignore_errors=True)
        shutil.copytree(source, tree, ignore=shutil.ignore_patterns(".git"))
        junit = place / "junit.xml"
        junit.unlink(missing_ok=True)
        command = pytest_command(python, dependent, tree, junit)
        # The venv's bin first, so tests that run the dependent's own command-line tools find them.
        env = {**os.environ, "PYTHONDONTWRITEBYTECODE": "1", "PYTHONHASHSEED": "0",
               "VIRTUAL_ENV": str(python.parent.parent), "PATH": f"{python.parent}{os.pathsep}{os.environ.get('PATH', '')}"}
        try:
            result = subprocess.run(command, cwd=tree, env=env, capture_output=True, text=True, timeout=TEST_TIMEOUT)
        except subprocess.TimeoutExpired:
            outcome.problem = f"the tests took longer than {TEST_TIMEOUT // 60} minutes"
            return outcome
        (place / "pytest.log").write_text(result.stdout + result.stderr)
        outcome.exit_code = result.returncode
        if junit.exists():
            outcome.tests = read_junit(junit)
        if not outcome.tests:
            tail = "\n".join((result.stdout + result.stderr).strip().splitlines()[-15:])
            outcome.problem = f"no test results (pytest exit {result.returncode}):\n{tail}"
        return outcome

    def run_dependent(self, dependent: dict, original_runs: int, port_runs: int) -> dict:
        source = checkout(dependent["git"], dependent["commit"], self.work / "src" / dependent["name"])
        variants = ([Variant(f"original-{n}", False) for n in range(1, original_runs + 1)]
                    + [Variant(f"port-{n}", True) for n in range(1, port_runs + 1)])
        outcomes = []
        for variant in variants:
            print(f"  {dependent['name']}: {variant.label}", flush=True)
            outcomes.append(self.run_variant(dependent, source, variant))
        return {"dependent": dependent, "outcomes": outcomes}


def classify(result: dict) -> dict:
    originals = [o for o in result["outcomes"] if o.variant.startswith("original")]
    ports = [o for o in result["outcomes"] if o.variant.startswith("port")]
    every = set().union(*(o.tests for o in result["outcomes"]))
    summary = {"tests": len(every), "stable_pass": 0, "original_fails": [], "flaky": [], "flagged": [],
               "port_flaky": [], "missing_in_port": []}
    if any(o.problem for o in originals):
        return summary
    for test in sorted(every):
        seen = [o.tests.get(test, ("missing", ""))[0] for o in originals]
        if len(set(seen)) > 1:
            summary["flaky"].append(test)
            continue
        if seen[0] != "passed":
            if seen[0] in FAILING:
                summary["original_fails"].append(test)
            continue
        summary["stable_pass"] += 1
        port_seen = [o.tests.get(test, ("missing", "")) for o in ports if not o.problem]
        bad = [entry for entry in port_seen if entry[0] in FAILING]
        if port_seen and all(entry[0] == "missing" for entry in port_seen):
            summary["missing_in_port"].append(test)
        elif bad and len(bad) == len(port_seen):
            summary["flagged"].append((test, bad[0][0], bad[0][1]))
        elif bad:
            summary["port_flaky"].append(test)
    return summary


def excerpt(message: str, lines: int = 12) -> str:
    kept = [line for line in message.splitlines() if line.strip()]
    if len(kept) > lines:
        kept = kept[:4] + ["..."] + kept[-(lines - 5):]
    return "\n".join(kept)


def write_report(config: dict, wheel: Path, results: list[dict], path: Path) -> None:
    digest = hashlib.sha256(wheel.read_bytes()).hexdigest()
    repo_commit = subprocess.run(["git", "-C", str(REPO), "rev-parse", "--short", "HEAD"], capture_output=True, text=True).stdout.strip()
    lines = [
        f"# Dependents report: {config['lib']}", "",
        "Real projects' own test suites, run against the original library and against the port. "
        "This is a report, not a gate. A test is flagged only if it passed in every run with the "
        "original and failed with the port.", "",
        f"- **Date:** {datetime.date.today().isoformat()}",
        f"- **Original:** {config['original']['git']} at `{config['original']['commit']}`",
        f"- **Port:** `{config['port']}` at Portwright commit `{repo_commit}`, wheel `{wheel.name}` (sha256 `{digest[:16]}`)",
        f"- **Python:** {config['python']}", "",
        *([f"- **Module aliases:** " + ", ".join(f"`import {a}` loads `{t}`" for a, t in sorted(config["module_aliases"].items()))
           + " (in every run, original and port)", ""] if config.get("module_aliases") else []),
        "| Dependent | Version | Tests | Pass with original | Fail with original | Flaky with original | Flagged |",
        "| --- | --- | --- | --- | --- | --- | --- |",
    ]
    details = []
    for result in results:
        dependent, summary = result["dependent"], classify(result)
        lines.append(f"| {dependent['name']} | {dependent['version']} (`{dependent['commit'][:10]}`) | {summary['tests']} | "
                     f"{summary['stable_pass']} | {len(summary['original_fails'])} | {len(summary['flaky'])} | {len(summary['flagged'])} |")
        details += ["", f"## {dependent['name']} {dependent['version']}", ""]
        for outcome in result["outcomes"]:
            counts = {}
            for state, _ in outcome.tests.values():
                counts[state] = counts.get(state, 0) + 1
            shown = ", ".join(f"{counts[k]} {k}" for k in RANK if k in counts) or "no results"
            details.append(f"- `{outcome.variant}`: {shown}; pytest exit {outcome.exit_code}"
                           + (f". **Problem:** {outcome.problem}" if outcome.problem else ""))
        if summary["original_fails"]:
            details += ["", f"Failing with the original too (not flagged): " + ", ".join(f"`{t}`" for t in summary["original_fails"][:20])
                        + (" ..." if len(summary["original_fails"]) > 20 else "")]
        if summary["flaky"]:
            details += ["", "Flaky between the two original runs (not flagged): " + ", ".join(f"`{t}`" for t in summary["flaky"])]
        if summary["port_flaky"]:
            details += ["", "Failed in only some port runs: " + ", ".join(f"`{t}`" for t in summary["port_flaky"])]
        if summary["missing_in_port"]:
            details += ["", "Passed with the original but didn't run with the port: " + ", ".join(f"`{t}`" for t in summary["missing_in_port"])]
        if summary["flagged"]:
            details += ["", "### Flagged", ""]
            for test, state, message in summary["flagged"]:
                details += [f"- `{test}` ({state} with the port)", "", "  ```", *("  " + line for line in excerpt(message).splitlines()), "  ```"]
        elif not any(o.problem for o in result["outcomes"]):
            details += ["", "Nothing flagged."]
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text("\n".join(lines + details) + "\n")
    raw = [{"dependent": r["dependent"]["name"], "outcomes": [o.__dict__ for o in r["outcomes"]]} for r in results]
    path.with_suffix(".json").write_text(json.dumps(raw, indent=1))




def run_dependents(config: dict, work: Path, uv: str, wheel: Path, *, original_runs: int = 2, port_runs: int = 1,
                   only=None, config_dir: Path = CONFIG_DIR) -> list[dict]:
    """Run every dependent in ``config`` (or those named in ``only``); return their results."""
    runner = Runner(config, work, uv, wheel, config_dir)
    dependents = [d for d in config["dependents"] if not only or d["name"] in only]
    return [runner.run_dependent(dependent, original_runs, port_runs) for dependent in dependents]


def drop_in_summary(results: list[dict]) -> tuple[bool, str, dict]:
    """The drop-in gate's verdict: every dependent ran, and no stable test broke."""
    flagged, problems, tests = [], [], 0
    for result in results:
        summary = classify(result)
        tests += summary["tests"]
        name = result["dependent"]["name"]
        flagged += [f"{name}: {test}" for test, _, _ in summary["flagged"]]
        problems += [f"{name} {o.variant}: {o.problem.splitlines()[0]}" for o in result["outcomes"] if o.problem]
    passed = not flagged and not problems
    text = (f"{len(results)} dependents, {tests} tests: none fails with the port that passed with the original"
            if passed else f"{len(flagged)} dependent tests fail only with the port; {len(problems)} runs didn't complete")
    return passed, text, {"flagged": flagged, "problems": problems}
