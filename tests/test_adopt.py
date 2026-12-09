"""Starting a run from a published port, and re-gating a port without agents (#260)."""

import json
import re
import shutil
import subprocess
from pathlib import Path

import pytest

from fake_agents import FakeAgents
from portwright import cli
from portwright.orchestrator import Config, Porter, report_section
from portwright.report import verdict
from portwright.toolchain import image_available

RUNS = Path(__file__).parent.parent / "target" / "adopt-tests"
FIXTURES = Path(__file__).parent / "fixtures"

REPORT = """# Conformance report: textkit

## Gates
| Gate | Result |

## Approved differences
- slug (str) outcome.args.v[0].v
- truncate outcome.stdout (approved by the arbiter)

## Rulings by a person
Agents had to follow these.

- Unicode digits: match the original.
- Granted: you may now change crates/x/src/lib.rs.

## Domain gaps a person accepted
A reviewer found these:

- `slug` with `'١'`: Unicode digits

## Differences agents proposed (not approved unless listed above)
- something proposed
"""


def published(tmp: Path) -> Path:
    folder = tmp / "published"
    py = folder / "crates" / "textkit-port-py"
    (py / "src").mkdir(parents=True)
    (py / "pyproject.toml").write_text('[project]\nname = "textkit-port"\n\n[tool.maturin]\nmodule-name = "textkit"\n')
    (py / "src" / "lib.rs").write_text("// bindings\n")
    (folder / "Cargo.toml").write_text("[workspace]\n")
    (folder / "checks").mkdir()
    (folder / "checks" / "test_textkit.py").write_text("def test_x():\n    pass\n")
    (folder / "vendor" / "pc_re" / "src").mkdir(parents=True)
    (folder / "vendor" / "pc_re" / "src" / "lib.rs").write_text("// vendored\n")
    (folder / "fuzz" / "fuzz_targets").mkdir(parents=True)
    (folder / "fuzz" / "Cargo.toml").write_text("[package]\n")
    (folder / "fuzz" / "fuzz_targets" / "slug.rs").write_text("// target\n")
    (folder / "target" / "debug").mkdir(parents=True)
    (folder / "target" / "debug" / "junk").write_text("x")
    (folder / "CONFORMANCE.md").write_text(REPORT)
    return folder


def test_report_section_reads_bullets_of_one_section():
    assert report_section(REPORT, "Approved differences") == [
        "slug (str) outcome.args.v[0].v", "truncate outcome.stdout (approved by the arbiter)"]
    assert report_section(REPORT, "Held for a person") == []


def test_adopting_a_published_port_carries_its_checks_approvals_and_freezes(tmp_path):
    folder = published(tmp_path)
    config = Config(lib="textkit", module="textkit", source=tmp_path, package_path="textkit", tests_path="tests",
                    url="https://example.invalid/textkit", run_dir=tmp_path / "run", adopt=str(folder))
    porter = Porter(config, FakeAgents())
    porter._adopt_published(folder)
    port = porter.paths.port
    state = porter.run_state.read()
    # The port is the published one, without its checks, report or build folders, in its own repository.
    assert (port / "crates" / "textkit-port-py" / "src" / "lib.rs").read_text() == "// bindings\n"
    assert not (port / "checks").exists() and not (port / "CONFORMANCE.md").exists() and not (port / "target").exists()
    assert subprocess.run(["git", "status", "--porcelain"], cwd=port, capture_output=True, text=True).stdout == ""
    # Checks are locked exactly as published.
    assert (porter.paths.checks / "test_textkit.py").exists()
    assert set(state["checks_hash"]) == {"test_textkit.py"}
    # Approvals, rulings and accepted domain gaps carry over; the arbiter's mark is dropped.
    assert state["approved_differences"] == ["slug (str) outcome.args.v[0].v", "truncate outcome.stdout"]
    rulings = (porter.paths.control / "human_decisions.md").read_text()
    assert "- Unicode digits: match the original.\n" in rulings and "Granted:" in rulings
    assert json.loads((porter.paths.control / "domain_review.json").read_text()) == [
        {"api": "slug", "input": "'١'", "reaches": "Unicode digits"}]
    assert state["domain_review_accepted"] is True
    # Vendored crates and fuzz targets stay frozen.
    assert set(state["shared"]) == {"vendor/pc_re/src/lib.rs", "fuzz/Cargo.toml", "fuzz/fuzz_targets/slug.rs"}
    # Checks and design are done; the run goes on from the port's fix loop.
    assert {"checks", "design"} <= set(state["phases_done"])
    assert state["adopted_from"] == str(folder)
    # The harness's package root is added, as for any port from before #120.
    assert (port / "crates" / "textkit-port-py" / "python" / "textkit" / "__init__.py").is_file()
    assert 'python-source = "python"' in (port / "crates" / "textkit-port-py" / "pyproject.toml").read_text()


def test_adopting_a_folder_that_isnt_a_port_stops(tmp_path):
    from portwright.orchestrator import RunStopped

    config = Config(lib="textkit", module="textkit", source=tmp_path, package_path="textkit", tests_path="tests",
                    url="https://example.invalid/textkit", run_dir=tmp_path / "run")
    with pytest.raises(RunStopped, match="isn't a published port"):
        Porter(config, FakeAgents())._adopt_published(tmp_path / "nothing")


def test_a_run_can_only_adopt_when_it_starts(tmp_path, monkeypatch):
    folder = published(tmp_path)
    parser_args = ["run", "--run-dir", str(tmp_path / "run"), "--lib", "textkit", "--module", "textkit",
                   "--source", str(tmp_path), "--package", "textkit", "--tests", "tests", "--url", "u"]

    def options(*extra):
        captured = []
        monkeypatch.setattr(cli, "command_run", captured.append)
        cli.main([*parser_args, *extra])
        return captured[0]
    config = cli._load_or_create_config(options("--adopt", str(folder)))
    assert config.adopt == str(folder.resolve())
    # The same folder again is fine; another one, or adopting into a run started without it, isn't.
    cli._load_or_create_config(options("--adopt", str(folder)))
    other = tmp_path / "other"
    other.mkdir()
    with pytest.raises(SystemExit, match="only be adopted when a run starts"):
        cli._load_or_create_config(options("--adopt", str(other)))


@pytest.mark.skipif(not image_available(), reason="toolchain image not built")
def test_a_published_port_is_regated_then_finished_without_porting_again():
    from test_orchestrator import make_config

    # A finished run's port and checks, published as ports/<lib> holds them.
    source = RUNS / "source"
    if source.exists():
        shutil.rmtree(source)
    (source / "tests").mkdir(parents=True)
    shutil.copytree(FIXTURES / "textkit" / "textkit", source / "textkit")
    (source / "LICENSE").write_text("Permission is hereby granted, free of charge, to any person\n")
    (source / "tests" / "test_lib.py").write_text(
        "import textkit\n" + "".join(f"def test_{n}():\n    assert textkit.truncate('abcdefgh', {n}) == 'abcdefgh'[:{n}]\n" for n in range(1, 12)))
    identity = ["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false"]
    subprocess.run(["git", "init", "-q"], cwd=source, check=True)
    subprocess.run(["git", *identity, "add", "-A"], cwd=source, check=True)
    subprocess.run(["git", *identity, "commit", "-qm", "start"], cwd=source, check=True)
    first = make_config(source, "adopt-first", fuzz_seconds=1)
    assert Porter(first, FakeAgents()).run()["stopped"] is None
    folder = RUNS / "published"
    if folder.exists():
        shutil.rmtree(folder)
    files = subprocess.run(["git", "ls-files"], cwd=first.run_dir / "port", capture_output=True, text=True, check=True).stdout.split()
    for name in files:
        (folder / name).parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(first.run_dir / "port" / name, folder / name)
    shutil.copytree(first.run_dir / "checks", folder / "checks", ignore=shutil.ignore_patterns("__pycache__", ".hypothesis"))

    agents = FakeAgents()
    config = make_config(source, "adopt-second", fuzz_seconds=1, adopt=str(folder))
    porter = Porter(config, agents)
    results = porter.regate()
    names = {gate.name for gate in results}
    assert {"self_comparison", "coverage", "canaries", "main_integrity", "main_differential", "plain_replay",
            "holdout_tests", "fuzz", "rust_mutation"} <= names, names
    assert all(gate.passed for gate in results), [(g.name, g.summary) for g in results if not g.passed]
    assert agents.calls == []
    assert json.loads((config.run_dir / "control" / "regate.json").read_text())[0]["name"] == "self_comparison"
    phases = porter.run_state.read()["phases_done"]
    assert set(phases) == {"intake", "checks", "design"}

    state = Porter(config, agents).run()
    assert state["stopped"] is None, state["stopped"]
    assert verdict(state)[0] == "matched on what was tested"
    roles = {call.split(":")[0] for call in agents.calls}
    assert not roles & {"planner", "porter"}, agents.calls
    assert not [call for call in agents.calls if re.search(r"test_writer-(checks\d|fuzz)$", call)], agents.calls
    assert state["checks_hash"] == porter.run_state.read()["checks_hash"]


def test_regate_reports_gates_it_cant_run_when_the_port_doesnt_build(tmp_path, monkeypatch):
    from portwright.evaluation import Verification
    from portwright.gates import GateResult

    folder = published(tmp_path)
    config = Config(lib="textkit", module="textkit", source=tmp_path, package_path="textkit", tests_path="tests",
                    url="https://example.invalid/textkit", run_dir=tmp_path / "run", adopt=str(folder),
                    also_python=["3.13"])
    porter = Porter(config, FakeAgents())
    porter._adopt_published(folder)
    porter.run_state.update(lambda d: d["phases_done"].append("intake"))
    for gate in ("self_comparison", "coverage", "canaries"):
        monkeypatch.setattr(Porter, f"_{gate}", lambda self, gate=gate: GateResult(gate, True, "fine", {}))
    integrity = GateResult("integrity", False, "1 integrity problems", {})
    monkeypatch.setattr(Porter, "_verify_main", lambda self, **_: Verification(False, [integrity], site=""))
    monkeypatch.setattr(Porter, "_fuzz", lambda self: GateResult("fuzz", True, "no crashes", {}))
    results = {gate.name: gate for gate in porter.regate()}
    assert results["main_integrity"].passed is False
    for name in ("plain_replay", "holdout_tests", "differential_py3.13", "rust_mutation"):
        assert not results[name].passed and "integrity failed first" in results[name].summary
    assert results["fuzz"].passed
    assert {g["name"] for g in json.loads((porter.paths.control / "regate.json").read_text())} == set(results)


def test_an_interrupted_regate_keeps_the_steps_it_finished(tmp_path, monkeypatch):
    from portwright.evaluation import Verification
    from portwright.gates import GateResult

    folder = published(tmp_path)
    config = Config(lib="textkit", module="textkit", source=tmp_path, package_path="textkit", tests_path="tests",
                    url="https://example.invalid/textkit", run_dir=tmp_path / "run", adopt=str(folder))
    porter = Porter(config, FakeAgents())
    porter._adopt_published(folder)
    porter.run_state.update(lambda d: d["phases_done"].append("intake"))
    calls = []

    def gate(name):
        return lambda self: calls.append(name) or GateResult(name, True, "fine", {})

    def killed(self, **_):
        raise KeyboardInterrupt  # the container restarts during the whole port's gates
    monkeypatch.setattr(Porter, "_self_comparison", gate("self_comparison"))
    monkeypatch.setattr(Porter, "_coverage", gate("coverage"))
    monkeypatch.setattr(Porter, "_canaries", lambda self: (_ for _ in ()).throw(KeyboardInterrupt))
    monkeypatch.setattr(Porter, "_verify_main", killed)
    with pytest.raises(KeyboardInterrupt):
        porter.regate()  # the container restarts during the planted-bug gate
    monkeypatch.setattr(Porter, "_canaries", gate("canaries"))
    with pytest.raises(KeyboardInterrupt):
        porter.regate()
    integrity = GateResult("integrity", False, "1 integrity problems", {})
    monkeypatch.setattr(Porter, "_verify_main", lambda self, **_: calls.append("main") or Verification(False, [integrity], site=""))
    monkeypatch.setattr(Porter, "_fuzz", lambda self: calls.append("fuzz") or GateResult("fuzz", True, "no crashes", {}))
    names = [gate.name for gate in Porter(config, FakeAgents()).regate()]
    assert calls == ["self_comparison", "coverage", "canaries", "main", "fuzz"]
    assert names[:4] == ["self_comparison", "coverage", "canaries", "main_integrity"]
    # A changed port starts the re-gate over.
    (porter.paths.port / "NOTICE").write_text("changed\n")
    identity = ["-c", "user.name=t", "-c", "user.email=t@example.invalid"]
    subprocess.run(["git", *identity, "add", "-A"], cwd=porter.paths.port, check=True)
    subprocess.run(["git", *identity, "commit", "-qm", "change"], cwd=porter.paths.port, check=True)
    Porter(config, FakeAgents()).regate()
    assert calls == ["self_comparison", "coverage", "canaries", "main", "fuzz"] * 2
