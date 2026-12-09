"""The gates must fail when they should. A gate that can't fail proves nothing."""

import sys
from pathlib import Path

import pytest

from portwright.gates.canaries import build_mutant, canary_gate, list_mutants
from portwright.gates.differential import _reach_problems, differential_gate, select_checks, self_comparison_gate
from portwright.manifest import extract_api, raise_only_api

FIXTURES = Path(__file__).parent / "fixtures"
TEXTKIT = FIXTURES / "textkit"
GOOD = FIXTURES / "checks_good"
WEAK = FIXTURES / "checks_weak"
SIDE = {"path": str(TEXTKIT), "module": "textkit", "python": sys.executable}
API = extract_api(TEXTKIT / "textkit")


def test_manifest_lists_the_public_api():
    assert {"slug", "Stack", "Stack.push", "Stack.pop", "ParseError"} <= set(API)
    assert not any(name.startswith("_") for name in API)


def test_manifest_includes_public_names_outside_dunder_all(tmp_path):
    (tmp_path / "__init__.py").write_text(
        "__all__ = ['listed']\ndef listed(): pass\ndef also_public(): pass\ndef _private(): pass\n"
        "class Thing:\n    def method(self): pass\n"
    )
    assert extract_api(tmp_path) == ["Thing", "Thing.method", "also_public", "listed"]


def test_manifest_names_submodule_apis_by_where_callers_find_them(tmp_path):
    (tmp_path / "__init__.py").write_text("from pkg.time import shown\n__all__ = ['shown']\n")
    (tmp_path / "time.py").write_text("def shown(): pass\ndef hidden(): pass\nclass Unit:\n    def name(self): pass\n")
    (tmp_path / "_private.py").write_text("def secret(): pass\n")
    assert extract_api(tmp_path) == ["shown", "time.Unit", "time.Unit.name", "time.hidden"]


def test_apis_whose_original_only_raises_need_only_be_called(tmp_path):
    """Pygments' abstract Filter.filter can't return normally, whatever the checks send (#108)."""
    (tmp_path / "__init__.py").write_text("")
    (tmp_path / "filter.py").write_text(
        "class Filter:\n    def filter(self, lexer, stream):\n        raise NotImplementedError()\n"
        "    def other(self):\n        \"\"\"Docs.\"\"\"\n        raise ValueError('x')\n"
        "    def real(self):\n        if self:\n            raise ValueError\n        return 1\n"
        "def _hidden():\n    raise NotImplementedError\n"
    )
    raise_only = raise_only_api(tmp_path)
    assert raise_only == ["filter.Filter.filter", "filter.Filter.other"]
    stats = {name: {"calls": 50, "returned": 0, "raised": {"ValueError": 50}}
             for name in ["filter.Filter.filter", "filter.Filter.other", "filter.Filter.real"]}
    reach = _reach_problems(stats, ["filter.Filter", *stats], raise_only)
    assert list(reach["rarely_returned"]) == ["filter.Filter.real"]
    assert reach["never_called"] == ["filter.Filter"]
    assert set(_reach_problems(stats, list(stats))["rarely_returned"]) == set(stats)


def test_a_partial_gate_runs_only_the_checks_that_name_the_tasks_apis(tmp_path):
    """Pygments' util gate timed out running checks for modules that were still stubs (#109)."""
    (tmp_path / "test_util.py").write_text(
        "def test_int():\n    same('util.get_int_opt', {}, 'x')\n"
        "def test_lexer():\n    same('lexer.RegexLexer', 1)\n"
    )
    (tmp_path / "test_table.py").write_text(
        "NAMES = ['util.Future', 'lexer.Lexer']\n"
        "def test_any():\n    for name in NAMES:\n        same(name)\n"
    )
    (tmp_path / "test_yaml.py").write_text(
        "def test_methods():\n    same(\"lexers.data.YamlLexer.\" + 'get_tokens', 1)\n"
    )
    (tmp_path / "test_other.py").write_text("def test_style():\n    same('style.Style', 1)\n")
    found = select_checks(tmp_path, ["util.get_int_opt", "util.Future", "lexers.data.YamlLexer.get_tokens_unprocessed"])
    assert found == [str(tmp_path / "test_table.py"), f"{tmp_path / 'test_util.py'}::test_int",
                     f"{tmp_path / 'test_yaml.py'}::test_methods"]
    assert select_checks(tmp_path, ["formatter.Formatter"]) is None


def test_good_checks_pass_against_the_library_itself():
    result = self_comparison_gate(GOOD, SIDE, api=API, max_examples=100)
    assert result.passed, result.summary
    assert result.details["calls"] > 500


def test_broken_generator_fails_even_with_zero_differences():
    """The textdistance failure: everything raises the same error, so nothing is tested."""
    result = differential_gate(WEAK, SIDE, SIDE, api=API, max_examples=20)
    assert not result.passed
    assert result.details["divergences"] == {}
    assert {"slug", "truncate"} <= set(result.details["reach"]["rarely_returned"])
    assert "floor_bucket" in result.details["reach"]["never_called"]


def test_missing_checks_directory_fails(tmp_path):
    result = differential_gate(tmp_path, SIDE, SIDE)
    assert not result.passed
    assert "did not run" in result.summary


def test_one_planted_bug_is_caught_with_a_useful_message(tmp_path):
    mutant = next(
        m for m in list_mutants(TEXTKIT)
        if m.description == "swap operator FloorDiv" and m.file.endswith("__init__.py")
    )
    build_mutant(TEXTKIT, mutant, tmp_path)
    result = differential_gate(
        GOOD, SIDE, {**SIDE, "path": str(tmp_path)}, api=API, max_examples=100
    )
    assert not result.passed
    assert "floor_bucket" in str(result.details["divergences"])


def test_good_checks_catch_nearly_all_planted_bugs():
    result = canary_gate(GOOD, TEXTKIT, "textkit", minimum=0.9, max_examples=60, workers=8)
    assert result.passed, f"{result.summary}\n{result.details['missed']}"


def test_weak_checks_fail_the_canary_gate():
    result = canary_gate(WEAK, TEXTKIT, "textkit", minimum=0.5, sample=15, max_examples=10, workers=8)
    assert not result.passed, result.summary
    assert result.details["missed"]


def test_hand_written_canaries_replace_ast_mutants(tmp_path):
    from portwright.gates.canaries import load_written_canaries

    (tmp_path / "001-upper.py").write_text(
        "# canary: slug keeps capitals\n_slug = slug\ndef slug(text, max_len=None, sep='-'):\n"
        "    return _slug(text, max_len, sep).upper()\n"
    )
    (tmp_path / "002-noop.py").write_text("# canary: changes nothing\n_unused = 1\n")
    (tmp_path / "003-broken.py").write_text("# canary: can't even import\nraise RuntimeError('broken')\n")
    written = load_written_canaries(tmp_path, "textkit/__init__.py")
    assert [m.description for m in written][:2] == ["001-upper: slug keeps capitals", "002-noop: changes nothing"]
    result = canary_gate(GOOD, TEXTKIT, "textkit", minimum=0.5, max_examples=30, workers=2, written=written)
    assert result.details["caught"] == 1
    assert [m["bug"] for m in result.details["missed"]] == ["002-noop: changes nothing"]
    assert "hand-written" in result.summary
    # A hand-written bug that can't be judged still counts in the total.
    assert result.details["not_viable"] == 1, result.details
    assert "1/3" in result.summary and "couldn't be judged" in result.summary
    assert not result.passed


def test_hand_written_bugs_no_upstream_test_notices_are_told_apart(tmp_path):
    """A no-op hand-written bug used to count as a blind spot in the checks (open item C)."""
    from portwright.gates.canaries import confirm_written_canaries, load_written_canaries

    bugs = tmp_path / "canaries"
    bugs.mkdir()
    (bugs / "001-upper.py").write_text(
        "# canary: slug keeps capitals\n_orig_slug = slug\ndef slug(text, max_len=None, sep='-'):\n"
        "    return _orig_slug(text, max_len, sep).upper()\n"
    )
    (bugs / "002-noop.py").write_text("# canary: changes nothing\n_unused = 1\n")
    tests = tmp_path / "tests"
    tests.mkdir()
    (tests / "test_slug.py").write_text("import textkit\n\ndef test_slug():\n    assert textkit.slug('Hello World') == 'hello-world'\n")
    written = load_written_canaries(bugs, "textkit/__init__.py")
    found = confirm_written_canaries(tests, TEXTKIT, "textkit", written, workers=2)
    assert list(found["confirmed"]) == ["001-upper: slug keeps capitals"]
    assert found["confirmed"]["001-upper: slug keeps capitals"] == ["tests.test_slug::test_slug"]
    assert found["unconfirmed"] == ["002-noop: changes nothing"]
    result = canary_gate(GOOD, TEXTKIT, "textkit", minimum=0.5, max_examples=30, workers=2,
                         written=written, unconfirmed=set(found["unconfirmed"]))
    assert result.details["missed"] == []
    assert [m["bug"] for m in result.details["missed_unconfirmed"]] == ["002-noop: changes nothing"]
    assert "1/1" in result.summary and "no upstream test notices" in result.summary
    assert result.passed


def test_vendored_crates_are_copied_in_and_frozen(tmp_path):
    from portwright.evaluation import _shared_problems
    from portwright.orchestrator import Config, Porter

    crate = tmp_path / "pycompat-fmt"
    (crate / "src").mkdir(parents=True)
    (crate / "Cargo.toml").write_text('[package]\nname = "pycompat-fmt"\nversion = "0.1.0"\nedition = "2021"\n')
    (crate / "src" / "lib.rs").write_text("pub fn f() {}\n")
    (crate / "target").mkdir()
    (crate / "target" / "junk").write_text("x")
    config = Config(lib="x", module="x", source=tmp_path, package_path="x", tests_path="t", url="u",
                    run_dir=tmp_path / "run", vendor={"pycompat-fmt": str(crate)})
    porter = Porter(config, None)
    porter.paths.port.mkdir(parents=True)
    porter._vendor_crates()
    vendored = porter.paths.port / "vendor" / "pycompat-fmt"
    assert (vendored / "src" / "lib.rs").exists() and not (vendored / "target").exists()
    shared = porter.run_state.read()["shared"]
    assert set(shared) == {"vendor/pycompat-fmt/Cargo.toml", "vendor/pycompat-fmt/src/lib.rs"}
    assert _shared_problems(porter.paths.port, shared) == []
    (vendored / "src" / "lib.rs").write_text("pub fn g() {}\n")
    assert _shared_problems(porter.paths.port, shared) == ["vendor/pycompat-fmt/src/lib.rs is frozen and can't be changed; file a request instead"]
    assert "vendor/pycompat-fmt" in porter._vendor_note()


def test_seed_code_is_copied_in_but_not_frozen(tmp_path):
    from portwright.orchestrator import Config, Porter

    seed = tmp_path / "pyre"
    seed.mkdir()
    (seed / "engine.rs").write_text("pub fn engine() {}\n")
    config = Config(lib="x", module="x", source=tmp_path, package_path="x", tests_path="t", url="u",
                    run_dir=tmp_path / "run", seed_crates={"pyre": str(seed)})
    porter = Porter(config, None)
    porter.paths.port.mkdir(parents=True)
    porter._vendor_crates()
    assert (porter.paths.port / "seed" / "pyre" / "engine.rs").exists()
    assert porter.run_state.read()["shared"] == {}
    assert "seed/pyre" in porter._vendor_note()
    assert isinstance(config.seed, int), "the random seed must not be shadowed by another field"


def test_redo_forgets_a_phase_and_everything_after_it(tmp_path):
    from portwright.orchestrator import Config, Porter

    config = Config(lib="x", module="x", source=tmp_path, package_path="x", tests_path="t", url="u", run_dir=tmp_path / "run")
    porter = Porter(config, None)
    porter.run_state.update(lambda d: d.update(phases_done=["intake", "checks", "cleanup", "performance"], stopped="x"))
    porter.redo_from("cleanup")
    state = porter.run_state.read()
    assert state["phases_done"] == ["intake", "checks"] and state["stopped"] is None
    with pytest.raises(ValueError):
        porter.redo_from("nope")


def test_cleanup_hears_about_rust_the_checks_never_run(tmp_path):
    from portwright.orchestrator import Config, Porter

    config = Config(lib="x", module="x", source=tmp_path, package_path="x", tests_path="t", url="u", run_dir=tmp_path / "run")
    porter = Porter(config, None)
    src = porter.paths.port / "crates" / "x-core" / "src"
    src.mkdir(parents=True)
    (src / "lib.rs").write_text("pub fn f() {}\n")
    (src / "table.rs").write_text("".join(f"pub static T{i}: u8 = {i % 9};\n" for i in range(300)))
    files = [
        {"file": "crates/x-core/src/lib.rs", "lines": 100.0, "functions": 1, "functions_covered": 1},
        {"file": "crates/x-core/src/object.rs", "lines": 39.4, "functions": 33, "functions_covered": 17},
    ]
    from unittest import mock

    from portwright.gates import GateResult

    measured = GateResult("rust_coverage", True, "", {"files": files})
    with mock.patch("portwright.orchestrator.rust_coverage", return_value=measured):
        hints = porter._coverage_hints()
    with mock.patch("portwright.orchestrator.rust_coverage", return_value=GateResult("rust_coverage", False, "", {})):
        assert porter._coverage_hints() == "", "no per-file numbers means no hints"
    assert "object.rs: the checks run 39% of its lines and 17/33 functions" in hints
    assert "table.rs: no code the checks can run" in hints
    assert "lib.rs" not in hints


def test_notes_repeated_by_retries_are_kept_once(tmp_path):
    from portwright.state import append_capped

    path = tmp_path / "upstream_bugs.md"
    note = "# names\n- lookup is case-sensitive for HANGUL SYLLABLE\n"
    for _ in range(4):
        append_capped(path, note)
    append_capped(path, "# other\n- something new\n")
    text = path.read_text()
    assert text.count("case-sensitive") == 1 and "something new" in text


def test_a_person_can_grant_a_shared_change(tmp_path):
    from portwright.cli import main
    from portwright.orchestrator import Config, Porter

    config = Config(lib="x", module="x", source=tmp_path, package_path="x", tests_path="t", url="u", run_dir=tmp_path / "run")
    porter = Porter(config, None)
    porter.run_state.update(lambda d: d.update(shared={"crates/x/src/error.rs": "h1", "crates/x/src/value.rs": "h2"}))
    porter.board.add("t", ["f"])
    porter.board.finish("t", "blocked", "needs a change to frozen shared code, requested in two attempts")
    requests = config.run_dir / "control" / "requests"
    requests.mkdir(parents=True)
    (requests / "done-t-a1-error.json").write_text('{"type": "shared_change"}')
    assert main(["grant", "--run-dir", str(config.run_dir), "--reason", "Add an AttributeError variant.",
                 "crates/x/src/error.rs"]) == 0
    assert porter.run_state.read()["shared"] == {"crates/x/src/value.rs": "h2"}
    decisions = (config.run_dir / "control" / "human_decisions.md").read_text()
    assert "crates/x/src/error.rs" in decisions and "AttributeError" in decisions
    assert porter.board.tasks()["t"]["status"] == "pending", "a task waiting for this grant is reopened"
    assert porter._shared_change_attempts("t") == 0, "answered requests no longer count toward blocking"


def test_a_ruling_can_reopen_a_blocked_task(tmp_path):
    """humanize: a task blocked on frozen code (an import) needed a ruling, not a grant (#220)."""
    from portwright.cli import main
    from portwright.orchestrator import Config, Porter

    config = Config(lib="x", module="x", source=tmp_path, package_path="x", tests_path="t", url="u", run_dir=tmp_path / "run")
    porter = Porter(config, None)
    porter.board.add("t", ["f"])
    porter.board.add("u", ["g"])
    porter.board.finish("t", "blocked", "needs a change to frozen shared code, requested in two attempts")
    porter.board.finish("u", "blocked", "gave up after 4 attempts")
    requests = config.run_dir / "control" / "requests"
    requests.mkdir(parents=True)
    for n in (1, 2):
        (requests / f"done-t-a{n}-enum.json").write_text('{"type": "shared_change", "name": "approved_imports: enum"}')
    assert porter._shared_change_attempts("t") == 2
    assert main(["decide", "--run-dir", str(config.run_dir), "--reopen", "t", "Build Unit natively."]) == 0
    tasks = porter.board.tasks()
    assert tasks["t"]["status"] == "pending" and tasks["t"]["attempts"] == 0
    assert tasks["u"]["status"] == "blocked", "only the named task is reopened"
    assert porter._shared_change_attempts("t") == 0, "the ruling answers the requests"
    assert "Build Unit natively." in (config.run_dir / "control" / "human_decisions.md").read_text()
    with pytest.raises(SystemExit):
        main(["decide", "--run-dir", str(config.run_dir), "--reopen", "nope", "x"])


@pytest.mark.parametrize("answer", [
    ["grant", "--reason", "Expose the constants.", "crates/x/src/lib.rs"],
    ["approve", "f outcome.args.v[0].v"],
    ["decide", "Match the exception type only."],
])
def test_a_persons_answer_lets_a_stopped_run_resume(tmp_path, answer):
    """A run stopped for a person's decision must go on after a plain resume (pytimeparse)."""
    from portwright.cli import main
    from portwright.orchestrator import Config, Porter

    config = Config(lib="x", module="x", source=tmp_path, package_path="x", tests_path="t", url="u", run_dir=tmp_path / "run")
    porter = Porter(config, None)
    porter.run_state.update(lambda d: d.update(
        shared={"crates/x/src/lib.rs": "h1"}, phases_done=["intake", "checks", "design", "report"],
        stopped="final_parity needs a person's decision, requested in 2 rounds"))
    assert main([answer[0], "--run-dir", str(config.run_dir), *answer[1:]]) == 0
    state = porter.run_state.read()
    assert state["stopped"] is None
    assert state["phases_done"] == ["intake", "checks", "design"], "the port phase and the report run again"


def test_checks_whose_calls_the_original_mostly_cant_finish_are_refused(tmp_path):
    """Calls where the original times out aren't compared, so a port is free there (#88)."""
    lib = tmp_path / "lib"
    (lib / "slow").mkdir(parents=True)
    (lib / "slow" / "__init__.py").write_text("import os\ndef f(x):\n    if x % 2 == 0:\n        os._exit(3)  # the original crashes, so nothing is compared\n    return x\n")
    checks = tmp_path / "checks"
    checks.mkdir()
    (checks / "test_slow.py").write_text(
        "from hypothesis import given, strategies as st\nfrom portwright.compare import same\n\n"
        "@given(st.integers(-1, 1000))\ndef test_f(x):\n    same('f', x)\n"
    )
    side = {"path": str(lib), "module": "slow", "python": sys.executable}
    result = self_comparison_gate(checks, side, max_examples=80)
    assert not result.passed and "times out or crashes on too many calls" in result.summary, result.summary


def test_a_person_can_withdraw_an_approval(tmp_path):
    """pytimeparse's approval of a message path also hid a bytes-input difference (open item AC)."""
    from portwright.cli import main
    from portwright.orchestrator import Config, Porter

    config = Config(lib="x", module="x", source=tmp_path, package_path="x", tests_path="t", url="u", run_dir=tmp_path / "run")
    porter = Porter(config, None)
    porter.run_state.update(lambda d: d.update(approved_differences=["f outcome.args.v[0].v", "g outcome.kind"]))
    run_dir = str(config.run_dir)
    assert main(["approve", "--run-dir", run_dir, "--remove", "f outcome.args.v[0].v"]) == 0
    assert porter.run_state.read()["approved_differences"] == ["g outcome.kind"]
    with pytest.raises(SystemExit, match="isn't approved"):
        main(["approve", "--run-dir", run_dir, "--remove", "f outcome.args.v[0].v"])


def test_an_api_that_always_raises_not_implemented_is_not_rarely_returning():
    from portwright.gates.differential import _reach_problems
    stub = {"calls": 30, "returned": 0, "raised": {"NotImplementedError": 30}, "timeout": 0, "crashed": 0}
    mixed = {"calls": 30, "returned": 0, "raised": {"NotImplementedError": 20, "TypeError": 10}, "timeout": 0, "crashed": 0}
    reach = _reach_problems({"f.stub": stub, "f.mixed": mixed}, ["f.stub", "f.mixed"])
    assert "f.stub" not in reach["rarely_returned"]
    assert "f.mixed" in reach["rarely_returned"]
