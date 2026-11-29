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
    assert not any(name.startswith(("surface log ", "surface partial ", "surface re ", "surface logging ")) for name in found), \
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
