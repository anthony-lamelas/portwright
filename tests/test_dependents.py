"""The dependents report flags a test only if it passed in every original run and failed with the port."""

import importlib.metadata
import zipfile
from pathlib import Path

from portwright import dependents
from portwright.dropin import make_drop_in

Outcome = dependents.Outcome


def _outcome(variant, **tests):
    return Outcome(variant, {name: (state, f"{state} message") for name, state in tests.items()})


def test_only_stable_passes_that_fail_with_the_port_are_flagged():
    result = {"outcomes": [
        _outcome("original-1", same="passed", broke="passed", flaky="passed", bad="failed", gone="passed", skip="skipped"),
        _outcome("original-2", same="passed", broke="passed", flaky="failed", bad="failed", gone="passed", skip="skipped"),
        _outcome("port-1", same="passed", broke="error", flaky="failed", bad="failed", skip="failed"),
    ]}
    summary = dependents.classify(result)
    assert [test for test, _, _ in summary["flagged"]] == ["broke"]
    assert summary["flaky"] == ["flaky"]
    assert summary["original_fails"] == ["bad"]
    assert summary["missing_in_port"] == ["gone"]
    assert summary["stable_pass"] == 3


def test_a_broken_original_run_flags_nothing():
    broken = _outcome("original-2")
    broken.problem = "no test results"
    result = {"outcomes": [_outcome("original-1", a="passed"), broken, _outcome("port-1", a="failed")]}
    assert dependents.classify(result)["flagged"] == []


def test_junit_keeps_the_worst_entry_for_a_test(tmp_path):
    junit = tmp_path / "junit.xml"
    junit.write_text(
        '<testsuites><testsuite><testcase classname="m" name="t"/>'
        '<testcase classname="m" name="t"><error message="teardown">boom</error></testcase>'
        '<testcase classname="m" name="u"><skipped message="no"/></testcase></testsuite></testsuites>'
    )
    tests = dependents.read_junit(junit)
    assert tests["m::t"][0] == "error" and tests["m::u"][0] == "skipped"


def test_a_drop_in_wheel_installs_as_the_original(tmp_path):
    """Dependents declare the original's name and read its version, so the port must look like it."""
    wheel = tmp_path / "parse_rust_port-0.1.0-cp312-cp312-manylinux_2_34_x86_64.whl"
    with zipfile.ZipFile(wheel, "w") as built:
        built.writestr("parse/__init__.py", "from .parse import *\n")
        built.writestr("parse/parse.cpython-312-x86_64-linux-gnu.so", b"\x7fELF compiled")
        built.writestr("parse_rust_port-0.1.0.dist-info/METADATA", "Metadata-Version: 2.4\nName: parse-rust-port\nVersion: 0.1.0\nSummary: Experimental port\n")
        built.writestr("parse_rust_port-0.1.0.dist-info/WHEEL", "Wheel-Version: 1.0\nRoot-Is-Purelib: false\n")
        built.writestr("parse_rust_port-0.1.0.dist-info/RECORD", "stale\n")
    drop_in = make_drop_in(wheel, "parse", "1.22.4", tmp_path / "out")
    assert drop_in.name == "parse-1.22.4-cp312-cp312-manylinux_2_34_x86_64.whl"
    site = tmp_path / "site"
    with zipfile.ZipFile(drop_in) as built:
        built.extractall(site)
        assert built.read("parse/parse.cpython-312-x86_64-linux-gnu.so") == b"\x7fELF compiled", "the code is unchanged"
        record = built.read("parse-1.22.4.dist-info/RECORD").decode()
    found = {d.metadata["Name"]: d.version for d in importlib.metadata.distributions(path=[str(site)])}
    assert found == {"parse": "1.22.4"}
    assert "parse/parse.cpython-312-x86_64-linux-gnu.so,sha256=" in record and "stale" not in record


def test_module_aliases_bind_an_import_name_to_the_library(tmp_path):
    """tomli's dependents import tomllib on 3.11+, so the report aliases it to the library (#200)."""
    import subprocess
    import sys

    import pytest

    subprocess.run([sys.executable, "-m", "venv", "--without-pip", str(tmp_path / "venv")], check=True)
    python = tmp_path / "venv" / "bin" / "python"
    runner = object.__new__(dependents.Runner)
    runner.config = {"module_aliases": {"portwright_alias_probe": "json"}}
    runner.write_aliases(python)
    probe = "import json, portwright_alias_probe; print(portwright_alias_probe is json)"
    shown = subprocess.run([str(python), "-I", "-c", probe], capture_output=True, text=True)
    assert shown.stdout.strip() == "True", shown.stderr
    runner.config = {"module_aliases": {"bad name; import os": "json"}}
    with pytest.raises(ValueError):
        runner.write_aliases(python)


def test_test_names_dont_depend_on_where_the_run_folder_is(tmp_path):
    import subprocess
    import sys

    from portwright.dependents import pytest_command, read_junit

    # A config above the work folder, and a dependent with none of its own (litecli).
    (tmp_path / "pytest.ini").write_text("[pytest]\n")
    names = []
    for label in ("original-1", "original-2"):
        tree = tmp_path / "runs" / "dep" / label / "tree"
        (tree / "tests").mkdir(parents=True)
        (tree / "tests" / "test_a.py").write_text("def test_one():\n    pass\n")
        junit = tree.parent / "junit.xml"
        command = pytest_command(Path(sys.executable), {"tests": ["tests"]}, tree, junit)
        subprocess.run(command, cwd=tree, capture_output=True, check=True)
        names.append(set(read_junit(junit)))
    assert names[0] == names[1] == {"tests.test_a::test_one"}
