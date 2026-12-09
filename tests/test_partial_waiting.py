"""A partial gate doesn't hold a task to modules other tasks haven't ported yet (#110).

Pygments' util checks built their inputs from ``pygments.lexer``. The planner ported
util first and made lexer depend on it, so util's gate failed on 639 differences, all
``cannot import name 'Lexer' from 'pygments.lexer'`` or a worker killed while building
an input, and the run stopped with every other task waiting on util.
"""

import sys

import pytest

from portwright.compare.session import missing_modules
from portwright.evaluation import Project, differential_for

UTIL = "def esc(x):\n    return str(x).replace('<', '&lt;')\n"
LEXER = "class Lexer:\n    name = 'base'\n"


def package(folder, util, lexer):
    root = folder / "toy"
    root.mkdir(parents=True)
    (root / "__init__.py").write_text("from . import lexer, util\n")
    (root / "util.py").write_text(util)
    (root / "lexer.py").write_text(lexer)
    return {"path": str(folder), "module": "toy", "python": sys.executable}


@pytest.fixture
def checks(tmp_path):
    folder = tmp_path / "checks"
    folder.mkdir()
    (folder / "test_util.py").write_text(
        "from hypothesis import given, strategies as st\n"
        "from portwright.compare import same, PythonExpression\n"
        "@given(st.text(max_size=5))\n"
        "def test_esc(x):\n"
        "    same('util.esc', x)\n"
        "    same('util.esc', PythonExpression('__import__(\"toy.lexer\", fromlist=[\"_\"]).Lexer.name'))\n"
        "    same('util.esc', PythonExpression('(lambda: __import__(\"toy.lexer\", fromlist=[\"_\"]).Lexer)()'))\n"
    )
    return folder


def project(reference, checks):
    return Project(module="toy", lib="toy", core_crate="c", py_crate="p", reference=reference,
                   checks=str(checks), tests_visible="")


def test_differences_from_an_unported_module_wait_while_work_is_partial(tmp_path, checks):
    reference = package(tmp_path / "ref", UTIL, LEXER)
    candidate = package(tmp_path / "cand", UTIL, "")  # lexer is still a stub
    partial = differential_for(project(reference, checks), candidate["path"], apis=["util.esc"], max_examples=10)
    assert partial.passed, partial.summary
    assert partial.details["waiting_on_other_tasks"] == ["toy.lexer.Lexer"]
    assert "wait on other tasks (missing: toy.lexer.Lexer)" in partial.summary
    final = differential_for(project(reference, checks), candidate["path"], max_examples=10)
    assert not final.passed


def test_a_tasks_own_difference_still_blocks(tmp_path, checks):
    reference = package(tmp_path / "ref", UTIL, LEXER)
    candidate = package(tmp_path / "cand", "def esc(x):\n    return str(x)\n", "")
    partial = differential_for(project(reference, checks), candidate["path"], apis=["util.esc"], max_examples=10)
    assert not partial.passed


def test_a_name_missing_from_the_tasks_own_module_blocks(tmp_path, checks):
    reference = package(tmp_path / "ref", UTIL, LEXER)
    candidate = package(tmp_path / "cand", UTIL, "")
    partial = differential_for(project(reference, checks), candidate["path"], apis=["util.esc", "lexer.Lexer"],
                               max_examples=10)
    assert not partial.passed


def test_missing_modules_reads_import_attribute_and_input_errors():
    outcome = {"kind": "crashed", "input_error": {"message": "module 'toy.lexer' has no attribute 'Lexer'"}}
    assert missing_modules(outcome, "toy") == {"toy.lexer.Lexer"}
    value = {"kind": "returned", "value": "('EXC', 'ImportError', \"cannot import name 'Lexer' from 'toy.lexer'\")"}
    assert missing_modules(value, "toy") == {"toy.lexer.Lexer"}
    assert missing_modules({"kind": "raised", "message": "No module named 'toy.lexers'"}, "toy") == {"toy.lexers"}
    assert missing_modules({"kind": "raised", "message": "No module named 'yaml'"}, "toy") == set()


def test_missing_modules_reads_a_native_submodule_named_without_its_package():
    """A pyo3 port's PyModule::new(py, "core") calls itself 'core', not 'pyparsing.core' (#241)."""
    outcome = {"kind": "raised", "message": "module 'core' has no attribute 'Suppress'"}
    assert missing_modules(outcome, "pyparsing") == {"pyparsing.core.Suppress"}
    from portwright.evaluation import _owns
    assert not _owns("pyparsing", ["Word", "Literal.parseImpl"], "pyparsing.core.Suppress")
    # The standard library's modules are never the package's.
    assert missing_modules({"kind": "raised", "message": "module 'os' has no attribute 'nope'"}, "pyparsing") == set()
    # A missing bare module is a missing dependency, not one of the package's own.
    assert missing_modules({"kind": "raised", "message": "No module named 'railroad'"}, "pyparsing") == set()


def test_a_name_another_task_owns_in_a_shared_module_waits():
    """pygments.lexer holds lexer_base's Lexer and lexer_regex's RegexLexer."""
    from portwright.evaluation import _owns
    apis = ["lexer.Lexer", "lexer.Lexer.get_tokens"]
    assert not _owns("pygments", apis, "pygments.lexer.RegexLexer")
    assert _owns("pygments", apis, "pygments.lexer.Lexer")
    assert _owns("pygments", apis, "pygments.lexer")
    assert not _owns("pygments", apis, "pygments.lexers")


def test_a_call_whose_inputs_differ_waits_while_work_is_partial(tmp_path):
    """An input built from the port's other code can differ before the call (#112)."""
    folder = tmp_path / "checks2"
    folder.mkdir()
    (folder / "test_util.py").write_text(
        "from portwright.compare import same, PythonExpression\n"
        "def test_esc():\n"
        "    same('util.esc', 'a<b')\n"
        "    same('util.esc', PythonExpression('__import__(\"toy.lexer\", fromlist=[\"_\"]).Lexer()'))\n"
    )
    reference = package(tmp_path / "ref", UTIL, LEXER + "    def __repr__(self): return 'L'\n")
    candidate = package(tmp_path / "cand", UTIL, LEXER + "    def __repr__(self): return 'M'\n")
    partial = differential_for(project(reference, folder), candidate["path"], apis=["util.esc"], max_examples=5)
    assert partial.passed, partial.summary
    assert partial.details["inputs_differ"] == 1
    final = differential_for(project(reference, folder), candidate["path"], max_examples=5)
    assert not final.passed
