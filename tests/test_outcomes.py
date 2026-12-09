"""Every detail of an outcome is compared, not just the parts that are easy to see.

A review found four gaps: exception classes matched by name alone, exception
attributes such as ``re.error.pos`` never compared, every NaN looking alike, and any
``0x`` token in a repr masked as if it were an address.
"""

import struct
import sys

import pytest

from portwright.compare import worker
from portwright.evaluation import Project, differential_for

REFERENCE = '''
import re

class Pat:
    def __init__(self, text):
        self.text = text
    def __repr__(self):
        return f"<Pat {self.text!r}>"

class Positioned(Exception):
    def __init__(self, message, pos):
        super().__init__(message)
        self.pos = pos

class Unreadable(Exception):
    @property
    def broken(self):
        raise RuntimeError("no")

def homemade_error():
    raise ValueError("bad")

def error_position():
    re.compile("(")

def stored_vs_getter():
    raise Positioned("bad", 3)

def unreadable_attribute():
    error = Unreadable("bad")
    error.me = error
    raise error

def attribute_lookup():
    return (1).nope

def nan_sign():
    return float("nan")

def nan_payload():
    return struct_nan(0x7FF8000000000000)

def struct_nan(bits):
    import struct
    return struct.unpack("<d", struct.pack("<Q", bits))[0]

def hex_in_repr():
    return Pat("0x1f")

def real_address():
    return object()

def future_warning():
    import warnings
    warnings.warn("Possible nested set at position 1", FutureWarning)
    return 1

def warning_text():
    import warnings
    warnings.warn("first", UserWarning)
    return 1

def hidden_deprecation():
    import warnings
    warnings.warn("datetime.utcnow() is deprecated", DeprecationWarning)
    return 1
'''

CANDIDATE = REFERENCE.replace(
    'def homemade_error():\n', 'class ValueError(Exception):\n    pass\n\ndef homemade_error():\n'
).replace(
    '    re.compile("(")\n',
    '    try:\n        re.compile("(")\n    except re.error as error:\n        error.pos = 1\n        raise\n',
).replace(
    'class Positioned(Exception):\n    def __init__(self, message, pos):\n        super().__init__(message)\n'
    '        self.pos = pos\n',
    # The same attribute, read through a getter, as a Rust class would provide it.
    'class Positioned(Exception):\n    def __init__(self, message, pos):\n        super().__init__(message)\n'
    '        self._pos = pos\n    @property\n    def pos(self):\n        return self._pos\n',
).replace(
    '    return float("nan")\n', '    return -float("nan")\n'
).replace(
    '    return (1).nope\n', '    raise AttributeError("\'int\' object has no attribute \'nope\'")\n'
).replace(
    'return struct_nan(0x7FF8000000000000)', 'return struct_nan(0x7FF8000000000001)'
).replace(
    'Pat("0x1f")', 'Pat("0xDEAD")'
).replace(
    '    warnings.warn("Possible nested set at position 1", FutureWarning)\n', ''
).replace(
    'warnings.warn("first", UserWarning)', 'warnings.warn("second", UserWarning)'
).replace(
    '    warnings.warn("datetime.utcnow() is deprecated", DeprecationWarning)\n', ''
)

CHECKS = '''
from portwright.compare import same

def test_outcomes():
    for name in ["homemade_error", "error_position", "stored_vs_getter", "unreadable_attribute",
                 "attribute_lookup", "nan_sign", "nan_payload", "hex_in_repr", "real_address",
                 "future_warning", "warning_text", "hidden_deprecation"]:
        same(name)
'''


@pytest.fixture(scope="module")
def divergences(tmp_path_factory):
    root = tmp_path_factory.mktemp("outcomes")
    sides = {}
    for name, text in (("ref", REFERENCE), ("port", CANDIDATE)):
        (root / name).mkdir()
        (root / name / "toy.py").write_text(text)
        sides[name] = {"path": str(root / name), "module": "toy", "python": sys.executable}
    (root / "checks").mkdir()
    (root / "checks" / "test_toy.py").write_text(CHECKS)
    # The expected differences are approved, so every call runs and is recorded,
    # and any other difference blocks.
    approved = [f"{api} {where}" for api, where in EXPECTED.items()]
    project = Project(
        module="toy", lib="toy", core_crate="c", py_crate="p", reference=sides["ref"],
        checks=str(root / "checks"), tests_visible="", approved_differences=approved,
    )
    result = differential_for(project, sides["port"]["path"], max_examples=1)
    assert not result.details["divergences"], result.details["divergences"]
    assert result.details["calls"] == 12, result.summary
    return set(result.details["approved_seen"])


EXPECTED = {
    "homemade_error": "outcome.mro[0]",
    "error_position": "outcome.attributes.pos.v",
    "nan_sign": "outcome.value.v",
    "nan_payload": "outcome.value.v",
    "hex_in_repr": "outcome.value.repr",
    # Open item G: a port that never warned used to match.
    "future_warning": "outcome.warnings.length",
    "warning_text": "outcome.warnings[0].message",
}


@pytest.mark.parametrize("api", sorted(EXPECTED))
def test_a_hidden_difference_is_found(divergences, api):
    assert f"{api} {EXPECTED[api]}" in divergences


def test_equal_outcomes_still_match(divergences):
    """A getter matches a stored attribute, unreadable and cyclic attributes don't
    crash the worker, an explicit AttributeError matches a failed lookup, real
    addresses are still masked, and warnings Python hides by default, such as the
    DeprecationWarning the standard library raises inside a library, aren't compared."""
    assert {signature.split()[0] for signature in divergences} == set(EXPECTED)


def test_floats_round_trip_bit_for_bit():
    for bits in (0x7FF8000000000000, 0xFFF8000000000000, 0x7FF0000000000001, 0x8000000000000000):
        value = struct.unpack("<d", struct.pack("<Q", bits))[0]
        back = worker.decode(worker.encode(value), worker.Handles())
        assert struct.pack("<d", back) == struct.pack("<d", value)
    assert worker.encode(float("-nan"))["v"] == "-nan:0xfff8000000000000"


def test_an_object_that_copies_the_originals_name_still_differs_by_its_bases():
    """A red-team port returned an object faking the class name, module and repr (#88)."""
    from portwright.compare.session import find_difference

    class Real:
        def __repr__(self):
            return "<Real>"

    class Fake(dict):
        def __repr__(self):
            return "<Real>"
    Fake.__qualname__ = Real.__qualname__
    Fake.__module__ = Real.__module__
    left = worker.canon(Real(), worker.Handles())
    right = worker.canon(Fake(), worker.Handles())
    from portwright.compare.session import strip_handles

    assert find_difference(strip_handles(left), strip_handles(right))


def test_a_module_compares_by_name_not_by_the_file_it_was_loaded_from():
    """dateutil's checks fetch submodules. The original's repr names its checkout path and a
    compiled port's submodule has no file, so every porter was rejected on the repr (#113)."""
    import types

    from portwright.compare.session import find_difference, strip_handles

    loaded = types.ModuleType("lib.easter")
    loaded.__file__ = "/work/upstream/src/lib/easter.py"
    built = types.ModuleType("lib.easter")
    other = types.ModuleType("lib.parser")
    canon = lambda value: strip_handles(worker.canon(value, worker.Handles()))  # noqa: E731
    assert not find_difference(canon(loaded), canon(built))
    assert find_difference(canon(loaded), canon(other))


def test_an_argument_that_fails_to_build_is_reported_not_fatal():
    """A check's argument expression that raises (an API a later task ports) used to end
    the worker, so the call counted as a crash of the API being called (#115)."""
    handles = worker.Handles()
    request = {"op": "call", "path": "dumps",
               "args": [worker.encode(worker.PythonExpression("__import__('json').no_such_function()"))], "kwargs": {}}
    import json as module
    outcome = worker.run_request(request, module, handles)
    assert outcome["kind"] == "bad_argument"
    assert outcome["type"] == "AttributeError"


def test_partial_work_is_not_blamed_for_arguments_only_the_port_could_not_build():
    from portwright.evaluation import _blocking

    divergences = {
        "tz.datetime_exists <x> outcome.kind": {"count": 3, "broad": "tz.datetime_exists outcome.kind", "argument_failed": True},
        "tz.tzoffset (int, int) outcome.value.repr": {"count": 1, "broad": "tz.tzoffset outcome.value.repr", "argument_failed": False},
    }
    partial = _blocking(divergences, set(), {"tz.datetime_exists", "tz.tzoffset"})
    assert list(partial) == ["tz.tzoffset (int, int) outcome.value.repr"]
    assert len(_blocking(divergences, set(), None)) == 2, "the full comparison still counts them"
