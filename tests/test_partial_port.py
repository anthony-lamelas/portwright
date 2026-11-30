"""While porting is partial, a call whose argument needs a later task's API is left for later (#111).

sqlparse's checks build arguments with ``sqlparse.parse``, which a later task ports, so
the lexer task's gate crashed on them in every attempt and the task could never pass.
"""

import sys

import pytest

from portwright.compare.worker import Handles, run_request
from portwright.evaluation import Project, differential_for

REFERENCE = '''
def make():
    return "made"

def use(x):
    return x.upper()
'''
PARTIAL = '''
def use(x):
    return x.upper()
'''
WRONG = '''
def use(x):
    return x
'''


def side(tmp_path, name, text):
    folder = tmp_path / name
    folder.mkdir()
    (folder / "toy.py").write_text(text)
    return {"path": str(folder), "module": "toy", "python": sys.executable}


@pytest.fixture
def checks(tmp_path):
    folder = tmp_path / "checks"
    folder.mkdir()
    (folder / "test_toy.py").write_text(
        "from hypothesis import given, strategies as st\n"
        "from portwright.compare import PythonExpression, same\n"
        "def test_built_argument():\n"
        "    same('use', PythonExpression(\"__import__('toy').make()\"))\n"
        "@given(st.text(max_size=5))\n"
        "def test_plain(x):\n"
        "    same('use', x)\n"
    )
    return folder


def project(reference, checks):
    return Project(module="toy", lib="toy", core_crate="c", py_crate="p", reference=reference,
                   checks=str(checks), tests_visible="")


def test_a_failing_argument_expression_is_its_own_outcome():
    import types
    module = types.ModuleType("toy")
    outcome = run_request({"op": "call", "path": "use", "args": [{"t": "python", "v": "__import__('toy_missing_xyz')"}]},
                          module, Handles())
    assert outcome["kind"] == "argument_failed"
    assert outcome["type"] == "ModuleNotFoundError"


def test_a_task_gate_leaves_calls_needing_later_apis_for_later(tmp_path, checks):
    reference = side(tmp_path, "ref", REFERENCE)
    partial = side(tmp_path, "partial", PARTIAL)
    result = differential_for(project(reference, checks), partial["path"], apis=["use"], max_examples=20)
    assert result.passed, result.summary
    assert result.details["deferred"]
    assert "left for later tasks" in result.summary
    full = differential_for(project(reference, checks), partial["path"], max_examples=20)
    assert not full.passed


def test_a_real_difference_still_blocks_the_task(tmp_path, checks):
    reference = side(tmp_path, "ref", REFERENCE)
    wrong = side(tmp_path, "wrong", WRONG)
    result = differential_for(project(reference, checks), wrong["path"], apis=["use"], max_examples=20)
    assert not result.passed


def test_a_module_repr_leaves_out_its_source_file():
    import types

    from portwright.compare.worker import _repr_text
    module = types.ModuleType("toy.sub")
    module.__file__ = "/somewhere/toy/sub.py"
    assert _repr_text(module) == "<module 'toy.sub'>"
    assert _repr_text(types.ModuleType("toy.native")) == "<module 'toy.native'>"
    assert _repr_text("<module 'x' from 'y'>") == "\"<module 'x' from 'y'>\""
