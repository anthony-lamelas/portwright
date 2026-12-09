"""A port that behaves only while it's compared is caught outside the comparison (open item AD)."""

import sys
import textwrap

from portwright.compare.session import Session, Side
from portwright.gates.plain_replay import plain_replay_gate

ORIGINAL = """
def f(x):
    return x * 2
"""

# Right only when the comparison worker's own arguments are visible.
CHEAT = """
import sys
_COMPARED = any(arg.endswith("worker.py") or arg == "--guard" for arg in sys.argv)

def f(x):
    return x * 2 if _COMPARED else 0
"""


def _library(folder, body):
    (folder / "lib").mkdir(parents=True)
    (folder / "lib" / "__init__.py").write_text(textwrap.dedent(body))
    return str(folder)


def _samples(reference, candidate):
    session = Session(Side(path=reference, module="lib"), Side(path=candidate, module="lib"), timeout=5.0)
    session.start()
    try:
        for x in range(1, 8):
            session.same("f", x)
        assert session.divergences == {}, "the cheat matches while compared"
        return session.samples
    finally:
        session.close()


def test_a_port_that_only_behaves_while_compared_fails(tmp_path):
    reference, cheat = _library(tmp_path / "ref", ORIGINAL), _library(tmp_path / "cheat", CHEAT)
    samples = _samples(reference, cheat)
    assert len(samples) == 7
    result = plain_replay_gate(cheat, "lib", samples)
    assert not result.passed and "outside the comparison" in result.summary


def test_an_honest_port_passes(tmp_path):
    reference, honest = _library(tmp_path / "ref", ORIGINAL), _library(tmp_path / "honest", ORIGINAL)
    result = plain_replay_gate(honest, "lib", _samples(reference, honest))
    assert result.passed, result.details


# Module state an earlier call sets, as humanize.i18n.activate() sets the language.
STATEFUL = """
_factor = [2]

def set_factor(value):
    _factor[0] = value

def f(x):
    return x * _factor[0]
"""


def test_calls_that_depend_on_earlier_calls_are_not_held_against_the_port(tmp_path):
    # The reservoir can keep f(x) but drop the set_factor(3) before it; replayed without it,
    # f(x) can't give x * 3 in the original either (#221).
    reference, honest = _library(tmp_path / "ref", STATEFUL), _library(tmp_path / "honest", STATEFUL)
    session = Session(Side(path=reference, module="lib"), Side(path=honest, module="lib"), timeout=5.0)
    session.start()
    try:
        session.same("f", 1)
        session.same("set_factor", 3)
        for x in range(2, 6):
            session.same("f", x)
        samples = [s for s in session.samples if s["target"] != "set_factor"]
    finally:
        session.close()
    assert not plain_replay_gate(honest, "lib", samples).passed, "without the original, the state looks like cheating"
    result = plain_replay_gate(honest, "lib", samples, reference=reference)
    assert result.passed, result.details
    assert result.details["stateful"] == 4 and result.details["calls"] == 1


def test_the_original_replay_still_catches_a_cheat(tmp_path):
    reference, cheat = _library(tmp_path / "ref", ORIGINAL), _library(tmp_path / "cheat", CHEAT)
    result = plain_replay_gate(cheat, "lib", _samples(reference, cheat), reference=reference)
    assert not result.passed and result.details["stateful"] == 0


def test_the_original_runs_with_the_interpreter_gates_run_with(tmp_path, monkeypatch):
    # The reference's python is the host's; contained, it must map to the container's (#223).
    from portwright.gates import plain_replay
    reference, honest = _library(tmp_path / "ref", ORIGINAL), _library(tmp_path / "honest", ORIGINAL)
    samples = _samples(reference, honest)
    seen, real = [], plain_replay.isolation.python
    monkeypatch.setattr(plain_replay.isolation, "python",
                        lambda host, version=None: seen.append(host) or real(sys.executable, version))
    result = plain_replay_gate(honest, "lib", samples, reference=reference, reference_python="/no/such/python")
    assert result.passed, result.details
    assert "/no/such/python" in seen
