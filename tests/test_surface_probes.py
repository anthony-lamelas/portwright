"""Public names and class protocols the checks never call directly (#93).

parse's port passed every gate, yet real dependents failed: parse_type read
``parse.PARSE_RE``, which the port lacked, and subclassed ``parse.Parser``, which
the port built in ``__new__``. These are compared now, whatever the checks call.
"""

import textwrap

import pytest

from portwright.compare.session import Divergence, Session, Side

ORIGINAL = """
    import logging
    import re
    from functools import partial

    log = logging.getLogger(__name__)
    with open(__file__, encoding="utf-8") as infile:
        _source_lines = len(infile.read().splitlines()) > 0
    PATTERN = re.compile("a+")
    NAMES = {"x": 1}
    LIMIT = 10


    class Parser:
        def __init__(self, fmt, extra=None):
            self.fmt = fmt

        def __repr__(self):
            return f"<Parser {self.fmt!r}>"


    def make(fmt):
        return Parser(fmt)
"""

# What parse's port looked like: it builds in __new__, lacks the compiled pattern,
# has a different constant, and its objects can't be pickled.
PORT = """
    NAMES = {"x": 2}
    LIMIT = 10


    class Parser:
        def __new__(cls, fmt, extra=None):
            self = object.__new__(cls)
            self.fmt = fmt
            return self

        def __repr__(self):
            return f"<Parser {self.fmt!r}>"

        def __reduce__(self):
            raise TypeError("cannot pickle 'Parser' object")


    def make(fmt):
        return Parser(fmt)
"""


def _library(directory, body):
    package = directory / "lib"
    package.mkdir(parents=True)
    (package / "__init__.py").write_text(textwrap.dedent(body))
    return Side(path=str(directory), module="lib")


@pytest.fixture
def compare(tmp_path):
    sessions = []

    def build(reference_body, candidate_body, approved=()):
        session = Session(
            _library(tmp_path / f"ref{len(sessions)}", reference_body),
            _library(tmp_path / f"cand{len(sessions)}", candidate_body),
            timeout=5.0, approved=approved,
        )
        session.start()
        sessions.append(session)
        return session

    yield build
    for session in sessions:
        session.close()


def test_the_same_library_has_the_same_surface(compare):
    assert compare(ORIGINAL, ORIGINAL).check_surface() == []


def test_missing_names_changed_data_and_a_new_only_class_are_found(compare):
    session = compare(ORIGINAL, PORT)
    session.check_surface()
    found = set(session.divergences)
    assert "surface PATTERN missing" in found
    assert "surface NAMES value" in found
    assert "surface Parser init" in found
    assert not any(name.startswith(("surface log ", "surface partial ", "surface re ", "surface logging ", "surface infile ")) for name in found), \
        "imports and a module's logger aren't the library's own surface"
    assert not any(name.startswith("surface LIMIT ") for name in found)


def test_a_person_can_approve_a_surface_difference(compare):
    session = compare(ORIGINAL, PORT, approved=["surface PATTERN missing", "surface NAMES value", "surface Parser init"])
    assert session.check_surface() == []
    assert "surface PATTERN missing" in session.divergences, "approved differences are still recorded"


def test_constructing_a_class_also_checks_a_subclass_that_takes_another_argument(compare):
    session = compare(ORIGINAL, PORT, approved=["surface PATTERN missing", "surface NAMES value", "surface Parser init"])
    with pytest.raises(Divergence, match=r"Parser \[subclass\]"):
        session.same("Parser", "a")


def test_returned_objects_must_pickle_and_copy_like_the_original(compare):
    port = PORT.replace("def __new__(cls, fmt, extra=None):\n            self = object.__new__(cls)\n            self.fmt = fmt\n            return self",
                        "def __init__(self, fmt, extra=None):\n            self.fmt = fmt")
    session = compare(ORIGINAL, port)
    with pytest.raises(Divergence, match=r"Parser \[round trip\]"):
        session.same("make", "a")


def test_probes_pass_when_the_port_behaves_like_the_original(compare):
    session = compare(ORIGINAL, ORIGINAL)
    for fmt in ("a", "b", "c", "d", "e", "f", "g"):
        session.same("Parser", fmt)
        session.same("make", fmt)
    assert session.divergences == {}
    assert "Parser [subclass]" not in session.stats, "probes stay out of the reach statistics"


# A package with a submodule, as isodate and pytimeparse have.
WITH_SUBMODULE = {
    "__init__.py": "from . import sub\nfrom .other import Thing\n",
    "other.py": "class Thing:\n    pass\n",
    "sub.py": ("from decimal import ROUND_FLOOR\nfrom lib.other import Thing\n\n"
               "CONST = 3\n\n\ndef f():\n    return 1\n"),
}

# A compiled port's submodule carries a bare name, as pytimeparse's ``timeparse`` did,
# so its objects don't look like the package's own.
BARE_NAMED_PORT = """
    import types

    class Thing:
        pass

    other = types.ModuleType("other")
    other.Thing = Thing
    sub = types.ModuleType("sub")
    sub.CONST = 3
    def f():
        return 1
    f.__module__ = "sub"
    sub.f = f
"""


def _package(directory, files):
    package = directory / "lib"
    package.mkdir(parents=True)
    for name, text in files.items():
        (package / name).write_text(text)
    return Side(path=str(directory), module="lib")


def _session(tmp_path, reference, candidate):
    session = Session(reference, candidate, timeout=5.0)
    session.start()
    return session


def test_a_port_submodule_with_a_bare_name_still_provides_its_names(tmp_path):
    session = _session(tmp_path, _package(tmp_path / "ref", WITH_SUBMODULE), _library(tmp_path / "cand", BARE_NAMED_PORT))
    try:
        assert session.check_surface() == [], session.divergences
    finally:
        session.close()


def test_names_a_submodule_imports_from_elsewhere_arent_its_surface(tmp_path):
    port = BARE_NAMED_PORT.replace("    sub.CONST = 3\n", "")
    session = _session(tmp_path, _package(tmp_path / "ref", WITH_SUBMODULE), _library(tmp_path / "cand", port))
    try:
        session.check_surface()
    finally:
        session.close()
    found = set(session.divergences)
    assert "surface sub.CONST missing" in found, "a name the submodule defines is still required"
    assert not any(name.startswith(("surface sub.ROUND_FLOOR", "surface sub.Thing")) for name in found)
    assert "surface Thing missing" not in found, "the package's own re-export is still its surface"


def test_a_probe_difference_is_saved_as_the_call_that_led_to_it(compare):
    """dateutil saved "isoparser [round trip]" with no arguments; replayed alone it only
    raised, so self_comparison discarded every strengthened check as rarely returning."""
    port = PORT.replace("def __new__(cls, fmt, extra=None):\n            self = object.__new__(cls)\n            self.fmt = fmt\n            return self",
                        "def __init__(self, fmt, extra=None):\n            self.fmt = fmt")
    session = compare(ORIGINAL, port)
    with pytest.raises(Divergence, match=r"Parser \[round trip\]"):
        session.same("make", "a")
    saved = [entry["input"] for entry in session.divergences.values() if "round trip" in entry["example"]]
    assert saved and all(item["target"] == "make" and len(item["args"]) == 1 for item in saved)


def test_saved_probe_targets_are_dropped_from_the_regressions(tmp_path):
    import json

    from portwright.evaluation import add_regressions, prune_regressions

    path = tmp_path / "regressions.json"
    path.write_text(json.dumps([
        {"target": "isoparser [round trip]", "args": [], "kwargs": {}},
        {"target": "Parser [subclass]", "args": [], "kwargs": {}},
        {"target": "make", "args": [], "kwargs": {}},
    ]))
    assert prune_regressions(tmp_path) == 2
    assert [item["target"] for item in json.loads(path.read_text())] == ["make"]
    assert prune_regressions(tmp_path) == 0
    add_regressions(tmp_path, {})
    assert [item["target"] for item in json.loads(path.read_text())] == ["make"]
