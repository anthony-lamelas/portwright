"""A run asks a person only what a person has to decide.

Every run so far stopped for the same few questions (Unicode digits, the int digit
limit, wrong-type messages), and pytimeparse's stopped again for a person to unfreeze
its bindings so it could add constants the original defines.
"""

import json

from portwright.agents import AgentResult
from portwright.orchestrator import DEFAULT_RULINGS, Config, Porter


class Recorder:
    def __init__(self):
        self.prompts = []

    def run(self, session):
        self.prompts.append(session.prompt)
        return AgentResult("ok")


def _porter(tmp_path, backend=None, **overrides):
    config = Config(lib="x", module="x", source=tmp_path, package_path="x", tests_path="t", url="u",
                    run_dir=tmp_path / "run", **overrides)
    porter = Porter(config, backend)
    for folder in (porter.paths.upstream_src, porter.paths.tests_visible):
        folder.mkdir(parents=True, exist_ok=True)
    return porter


def test_default_rulings_reach_every_prompt_below_a_persons(tmp_path):
    backend = Recorder()
    porter = _porter(tmp_path, backend)
    (porter.paths.control / "human_decisions.md").write_text("- Match the exception type only.\n")
    porter._agent("porter", "t-a1", "Port it.", {})
    prompt = backend.prompts[-1]
    first_default = DEFAULT_RULINGS.read_text().splitlines()[0]
    assert first_default in prompt
    assert prompt.index(first_default) < prompt.index("Match the exception type only."), \
        "a person's ruling comes last, so it overrides a default"


def test_a_run_can_leave_the_default_rulings_out(tmp_path):
    backend = Recorder()
    _porter(tmp_path, backend, default_rulings=False)._agent("porter", "t-a1", "Port it.", {})
    assert DEFAULT_RULINGS.read_text().splitlines()[0] not in backend.prompts[-1]


def _request(name):
    return json.dumps({"type": "shared_change", "name": name, "reason": "add the constants"})


def test_unfreezing_frozen_files_is_granted_without_a_person(tmp_path):
    porter = _porter(tmp_path)
    bindings, core = f"crates/{porter.py_crate}/src/lib.rs", f"crates/{porter.core_crate}/src/lib.rs"
    porter.run_state.update(lambda d: d.update(shared={bindings: "h1", core: "h2", "vendor/pc/src/lib.rs": "h3"}))
    failure = "surface timeparse.HOURS missing\n  reference: {'kind': 'data'}"
    assert porter._grant_routine([_request(bindings)], failure) == [bindings]
    # Widened (#102): any file the plan froze, for any failure, since every change is gated.
    assert porter._grant_routine([_request(core)], "parse outcome.kind differs") == [core]
    assert porter.run_state.read()["shared"] == {"vendor/pc/src/lib.rs": "h3"}
    assert "[harness] grant" in (porter.paths.control / "agent_decisions.md").read_text()


def test_vendored_crates_fuzz_targets_and_odd_requests_stay_frozen(tmp_path):
    porter = _porter(tmp_path)
    vendored, fuzz = "vendor/pc/src/lib.rs", "fuzz/fuzz_targets/parse.rs"
    porter.run_state.update(lambda d: d.update(shared={vendored: "h1", fuzz: "h2"}))
    assert porter._grant_routine([_request(vendored)], "x") == []
    assert porter._grant_routine([_request(fuzz)], "x") == []
    assert porter._grant_routine([_request("crates/not/frozen.rs")], "x") == []
    assert porter._grant_routine([json.dumps({"type": "crate", "name": "regex"})], "x") == []
    assert porter._grant_routine(["not json"], "x") == []
    assert porter.run_state.read()["shared"] == {vendored: "h1", fuzz: "h2"}


def test_intake_records_the_names_a_port_must_provide(tmp_path):
    porter = _porter(tmp_path)
    package = porter.paths.upstream_src / "x"
    package.mkdir(parents=True)
    (package / "__init__.py").write_text("import re\nLIMIT = 3\nPATTERN = re.compile('a')\ndef f():\n    pass\n")
    surface = porter._original_surface()
    assert surface["LIMIT"]["kind"] == "data" and surface["PATTERN"] == {"kind": "object"}
    assert surface["f"] == {"kind": "callable"} and "re" not in surface
