"""A port can make its package root match the original's (open item AD, #120).

maturin's own __init__.py re-exports only the compiled module's __all__, and the integrity
gate pinned that text, so dateutil's port could never give `dateutil` a `__version__`, an
importable `zoneinfo` kept out of `__all__`, or private submodules: 7 of its last 24
upstream failures. The package root is now the harness's own file, which also copies the
names the compiled module lists in `__wrapper_names__`, and nothing else.
"""

import json
import shutil
import subprocess
import sys
import textwrap

from portwright.gates.integrity import integrity_gate, site_problems
from portwright.scaffold import package_root, package_root_path, write_scaffold

from test_integrity_strict import BINDINGS, fake_site, make_port


def _package(tmp_path, native_source, module="pkg"):
    """The package root over a pure-Python stand-in for the compiled module."""
    package = tmp_path / "site" / module
    package.mkdir(parents=True)
    (package / "__init__.py").write_text(package_root(module))
    (package / f"{module}.py").write_text(textwrap.dedent(native_source))
    return tmp_path / "site"


def _run(site, code):
    done = subprocess.run([sys.executable, "-I", "-c", f"import sys; sys.path.insert(0, {str(site)!r})\n{code}"],
                          capture_output=True, text=True)
    assert done.returncode == 0, done.stderr
    return json.loads(done.stdout)


NATIVE = """
    import sys, types
    __doc__ = "The package."
    __all__ = ["parse", "tz"]
    __version__ = "4.0.0"
    def parse(text):
        return text.upper()
    tz = types.ModuleType("pkg.tz")
    zoneinfo = types.ModuleType("pkg.zoneinfo")
    _version = types.ModuleType("pkg._version")
    for _sub in (tz, zoneinfo, _version):
        sys.modules[_sub.__name__] = _sub
    __wrapper_names__ = ("__version__", "zoneinfo", "_version", "__getattr__", "__path__")
    def __getattr__(name):
        if name == "lazy":
            return "loaded lazily"
        raise AttributeError(name)
    __path__ = ["/somewhere/else"]
"""


def test_the_root_shows_all_and_the_wrapper_names_and_nothing_else(tmp_path):
    site = _package(tmp_path, NATIVE)
    seen = _run(site, textwrap.dedent("""
        import json, pkg, importlib
        star = {}
        exec("from pkg import *", star)
        print(json.dumps({
            "version": pkg.__version__, "doc": pkg.__doc__, "all": pkg.__all__,
            "star": sorted(k for k in star if not k.startswith("__")),
            "zoneinfo": pkg.zoneinfo.__name__, "private": importlib.import_module("pkg._version").__name__,
            "lazy": pkg.lazy, "path_is_its_own": pkg.__path__ != ["/somewhere/else"],
            "leftovers": [k for k in vars(pkg) if k.startswith("_portwright") or k == "_name"],
        }))
    """))
    assert seen == {
        "version": "4.0.0", "doc": "The package.", "all": ["parse", "tz"], "star": ["parse", "tz"],
        "zoneinfo": "pkg.zoneinfo", "private": "pkg._version", "lazy": "loaded lazily",
        "path_is_its_own": True, "leftovers": [],
    }


def test_without_wrapper_names_it_matches_maturins_root(tmp_path):
    site = _package(tmp_path, 'from types import ModuleType\n__all__ = ["f"]\ndef f():\n    return 1\ndef g():\n    return 2\n')
    seen = _run(site, 'import json, pkg\nprint(json.dumps(sorted(k for k in vars(pkg) if not k.startswith("__"))))')
    assert seen == ["f", "pkg"], "only __all__ and the compiled module itself, as maturin's root gives"


def _with_root(tmp_path):
    port = make_port(tmp_path)
    pyproject = port / BINDINGS / "pyproject.toml"
    pyproject.write_text(pyproject.read_text() + 'python-source = "python"\n')
    root = port / BINDINGS / "python" / "textkit" / "__init__.py"
    root.parent.mkdir(parents=True)
    root.write_text(package_root("textkit"))
    return port, root


def _problems(port):
    return integrity_gate(port, "textkit", core_crate="textkit-core", strict_bindings=True,
                          bindings_dir=BINDINGS).details["problems"]


def test_the_gate_accepts_the_package_root_only_unchanged(tmp_path):
    port, root = _with_root(tmp_path)
    assert _problems(port) == []
    root.write_text(package_root("textkit") + "import textkit_original\n")
    assert any("restore it unchanged" in p for p in _problems(port))


def test_nothing_else_may_ride_along_in_python_source(tmp_path):
    port, root = _with_root(tmp_path)
    (root.parent / "helpers.py").write_text("def f():\n    pass\n")
    (root.parent / "evil.pth").write_text("import os\n")
    found = _problems(port)
    assert any("helpers.py" in p for p in found) and any("evil.pth" in p for p in found)


def test_python_source_must_be_the_harness_folder(tmp_path):
    port, _ = _with_root(tmp_path)
    pyproject = port / BINDINGS / "pyproject.toml"
    pyproject.write_text(pyproject.read_text().replace('python-source = "python"', 'python-source = "src_py"'))
    assert any("python-source must be 'python'" in p for p in _problems(port))


def test_an_installed_package_root_passes_the_site_check(tmp_path):
    site = fake_site(tmp_path)
    (site / "textkit" / "__init__.py").write_text(package_root("textkit"))
    assert site_problems(site, "textkit") == []
    (site / "textkit" / "__init__.py").write_text(package_root("textkit").replace("    pass\n", "    import os\n", 1))
    assert site_problems(site, "textkit") == ["textkit/__init__.py: the wheel may only hold the compiled module and its metadata"]


def test_new_ports_get_the_package_root(tmp_path):
    write_scaffold(tmp_path, "lib", "lib", "MIT", "u", "c")
    assert (tmp_path / package_root_path("lib-port-py", "lib")).read_text() == package_root("lib")
    assert 'python-source = "python"' in (tmp_path / "crates" / "lib-port-py" / "pyproject.toml").read_text()


def test_a_resumed_run_adds_the_package_root_to_an_older_port(tmp_path):
    from portwright.scaffold import init_repo
    from test_orchestration_guards import make_porter

    porter = make_porter(tmp_path)
    write_scaffold(porter.paths.port, "toy", "toy", "MIT", "https://example.invalid", "abc")
    relative = package_root_path(porter.py_crate, "toy")
    pyproject = porter.paths.port / "crates" / porter.py_crate / "pyproject.toml"
    # As scaffolded before #120.
    shutil.rmtree(porter.paths.port / "crates" / porter.py_crate / "python")
    pyproject.write_text(pyproject.read_text().replace('python-source = "python"\n', ""))
    init_repo(porter.paths.port)
    porter.run_state.update(lambda d: d["shared"].update({f"crates/{porter.py_crate}/pyproject.toml": "old"}))
    porter._log = lambda _: None
    porter._adopt_package_root()
    assert (porter.paths.port / relative).read_text() == package_root("toy")
    import tomllib
    assert tomllib.loads(pyproject.read_text())["tool"]["maturin"] == {"module-name": "toy", "python-source": "python"}
    status = subprocess.run(["git", "status", "--porcelain"], cwd=porter.paths.port, capture_output=True, text=True).stdout
    assert status == "", "committed on the port's main branch"
    assert porter.run_state.read()["shared"][f"crates/{porter.py_crate}/pyproject.toml"] != "old", "still frozen, at the new text"
    porter._adopt_package_root()  # a second resume changes nothing
    log = subprocess.run(["git", "log", "--oneline"], cwd=porter.paths.port, capture_output=True, text=True).stdout
    assert log.count("package root") == 1


def test_redo_recovers_the_kept_attempt_of_a_run_from_before_the_carry(tmp_path):
    """#121: a run that stopped with a fix loop out of rounds, before the carry was saved."""
    from portwright.scaffold import init_repo
    from test_orchestration_guards import make_porter

    porter = make_porter(tmp_path)
    write_scaffold(porter.paths.port, "toy", "toy", "MIT", "https://example.invalid", "abc")
    init_repo(porter.paths.port)
    kept = porter.workspaces._git("rev-parse", "HEAD").stdout.strip()
    porter.workspaces.keep(kept)
    porter._log = lambda _: None
    porter.run_state.update(lambda d: d.update(stopped="final_parity still failing after 5 rounds: 24 upstream tests fail"))
    porter.redo_from("port")
    assert porter.run_state.read()["fix_carry"]["final_parity"]["revision"] == kept
    assert "24 upstream tests fail" in porter.run_state.read()["fix_carry"]["final_parity"]["rejection"]
    assert porter._load_carry("final_parity") == (kept, porter.run_state.read()["fix_carry"]["final_parity"]["rejection"])


LAZY_NATIVE = """
    import sys, types, warnings
    __all__ = ["tz"]
    tz = types.ModuleType("pkg.tz")
    __wrapper_lazy__ = ("zoneinfo",)
    loads = []
    def __wrapper_load__(name, stacklevel):
        # A Python stand-in adds its own frame; compiled code passes stacklevel as it is.
        warnings.warn("pkg.zoneinfo is deprecated", DeprecationWarning, stacklevel=stacklevel + 1)
        loads.append(name)
        module = types.ModuleType("pkg." + name)
        module.gettz = lambda key: key
        return module
"""

# Each case runs in a fresh interpreter, from a file of its own, like dateutil's test_imports.
LAZY_CASES = {
    "attribute": "import pkg\nwith warnings.catch_warnings(record=True) as record:\n    warnings.simplefilter('always')\n    assert pkg.zoneinfo is not None\n",
    "direct": "with warnings.catch_warnings(record=True) as record:\n    warnings.simplefilter('always')\n    import pkg.zoneinfo\n",
    "from": "with warnings.catch_warnings(record=True) as record:\n    warnings.simplefilter('always')\n    from pkg import zoneinfo\n",
    "star": "with warnings.catch_warnings(record=True) as record:\n    warnings.simplefilter('always')\n    from pkg.zoneinfo import gettz\n",
    "after_clean_import": (
        "import pkg\nfor name in [n for n in sys.modules if n == 'pkg' or n.startswith('pkg.') and n != 'pkg.pkg']:\n"
        "    del sys.modules[name]\nimport pkg\nimport pkg.tz\n"
        "with warnings.catch_warnings(record=True) as record:\n    warnings.simplefilter('always')\n    import pkg.zoneinfo\n"
    ),
}


def test_a_lazy_submodule_loads_on_first_import_and_warns_from_the_importer(tmp_path):
    """dateutil's test_lazy_import_zoneinfo, test_import_zone_info_{direct,from,star} (#122)."""
    site = _package(tmp_path, LAZY_NATIVE)
    for case, body in LAZY_CASES.items():
        script = tmp_path / f"importer_{case}.py"
        script.write_text(f"import json, sys, warnings\nsys.path.insert(0, {str(site)!r})\n" + body + textwrap.dedent("""
            import pkg
            print(json.dumps({
                "files": [w.filename for w in record if issubclass(w.category, DeprecationWarning)],
                "loaded_before": "pkg.zoneinfo" in sys.modules,
                "loads": sys.modules["pkg.pkg"].loads, "gettz": pkg.zoneinfo.gettz("UTC"),
                "dir_ok": "_portwright_install" not in vars(pkg),
            }))
        """))
        done = subprocess.run([sys.executable, "-I", str(script)], capture_output=True, text=True)
        assert done.returncode == 0, (case, done.stderr)
        seen = json.loads(done.stdout)
        assert seen["files"] == [str(script)], (case, seen)
        assert seen["loads"] == ["zoneinfo"], (case, "loaded once, on first import")
        assert seen["gettz"] == "UTC" and seen["dir_ok"], case


def test_lazy_names_arent_imported_with_the_package(tmp_path):
    site = _package(tmp_path, LAZY_NATIVE)
    seen = _run(site, "import json, sys, pkg\nprint(json.dumps(['pkg.zoneinfo' in sys.modules, pkg.pkg.loads, 'pkg.tz' in sys.modules]))")
    assert seen == [False, [], True]


STREAMS_NATIVE = """
    import types
    __all__ = ["cli"]
    _streams = []
    def __wrapper_use_streams__(getter):
        _streams.append(getter)
    def cli():
        stdin, stdout, stderr, argv = _streams[0]()
        stdout.write("out:" + stdin.read() + ":" + " ".join(argv[1:]))
        stderr.write("err")
"""


def test_the_port_reads_the_streams_and_argv_as_they_are_when_called(tmp_path):
    """sqlparse's test_cli.py swaps sys.stdin, stdout and stderr with capsys and monkeypatch (#129)."""
    site = _package(tmp_path, STREAMS_NATIVE)
    seen = _run(site, textwrap.dedent("""
        import io, json, pkg
        real = sys.stdout
        sys.stdin, sys.stdout, sys.stderr = io.StringIO("SELECT 1"), io.StringIO(), io.StringIO()
        sys.argv = ["sqlformat", "-", "-r"]
        pkg.cli()
        out, err = sys.stdout.getvalue(), sys.stderr.getvalue()
        sys.stdout = real
        print(json.dumps([out, err, len(pkg.pkg._streams)]))
    """))
    assert seen == ["out:SELECT 1:- -r", "err", 1]


def test_the_streams_function_holds_no_reference_to_sys(tmp_path):
    """The bindings may not import sys, which reaches the original library: the function
    they're given must not hand it over either, by closure, default, globals or the
    package's namespace."""
    site = _package(tmp_path, STREAMS_NATIVE)
    seen = _run(site, textwrap.dedent("""
        import json, types, pkg
        getter = pkg.pkg._streams[0]
        reachable = [getter.__closure__, getter.__defaults__, getter.__kwdefaults__]
        reachable += list(getter.__globals__.values()) + list(vars(pkg).values())
        print(json.dumps({
            "sys": any(value is sys for value in reachable),
            "modules": any(isinstance(value, dict) and value is sys.modules for value in reachable),
            "names": sorted(name for name in vars(pkg) if name.startswith("_portwright")),
            "returns": [type(value).__name__ for value in getter()],
        }))
    """))
    assert seen == {"sys": False, "modules": False, "names": [], "returns": ["TextIOWrapper", "TextIOWrapper", "TextIOWrapper", "list"]}


def test_a_port_without_the_hook_gets_nothing(tmp_path):
    site = _package(tmp_path, NATIVE)
    assert _run(site, "import json, pkg\nprint(json.dumps(hasattr(pkg.pkg, '__wrapper_use_streams__')))") is False


def test_a_resumed_run_brings_an_older_package_root_up_to_date(tmp_path):
    """A port that got the #122 root gets the streams hook when its run resumes (#129)."""
    from portwright.scaffold import init_repo
    from test_orchestration_guards import make_porter

    porter = make_porter(tmp_path)
    write_scaffold(porter.paths.port, "toy", "toy", "MIT", "https://example.invalid", "abc")
    root = porter.paths.port / package_root_path(porter.py_crate, "toy")
    root.write_text(package_root("toy").replace("    use_streams = getattr", "    use_streams = None and getattr"))
    init_repo(porter.paths.port)
    porter._log = lambda _: None
    porter._adopt_package_root()
    assert root.read_text() == package_root("toy")
    status = subprocess.run(["git", "status", "--porcelain"], cwd=porter.paths.port, capture_output=True, text=True).stdout
    assert status == "", "committed on the port's main branch"
    log = subprocess.run(["git", "log", "--oneline"], cwd=porter.paths.port, capture_output=True, text=True).stdout
    assert "update the package root" in log
    porter._adopt_package_root()  # a second resume changes nothing
    log = subprocess.run(["git", "log", "--oneline"], cwd=porter.paths.port, capture_output=True, text=True).stdout
    assert log.count("package root") == 1


MAIN_NATIVE = """
    import sys, types
    __all__ = ["cli"]
    cli = types.ModuleType("pkg.cli")
    tool = types.ModuleType("pkg.tool")
    sys.modules["pkg.cli"] = cli
    sys.modules["pkg.tool"] = tool
    def _main():
        print("main ran")
        raise SystemExit(3)
    def _tool():
        print("tool ran")
    __wrapper_main__ = {"__main__": _main, "tool": _tool}
"""


def _run_m(site, *args):
    done = subprocess.run([sys.executable, "-I", "-c",
                           f"import runpy, sys; sys.path.insert(0, {str(site)!r}); sys.argv = sys.argv[1:]; "
                           f"runpy._run_module_as_main(sys.argv[0])", *args],
                          capture_output=True, text=True)
    return done.returncode, done.stdout.strip(), done.stderr


def test_python_dash_m_runs_a_compiled_submodule(tmp_path):
    """sqlparse's test_script runs `python -m sqlparse.cli --help`: runpy needs the
    submodule's __spec__ and its loader's get_code(), which compiled submodules lacked (#138)."""
    site = _package(tmp_path, MAIN_NATIVE)
    # No entry: the module runs nothing, as a module without a __main__ block.
    assert _run_m(site, "pkg.cli", "--help")[:2] == (0, "")
    assert _run_m(site, "pkg.tool")[:2] == (0, "tool ran")


def test_python_dash_m_runs_the_package(tmp_path):
    site = _package(tmp_path, MAIN_NATIVE)
    assert _run_m(site, "pkg")[:2] == (3, "main ran")


def test_importing_main_runs_nothing(tmp_path):
    site = _package(tmp_path, MAIN_NATIVE)
    assert _run(site, "import json, pkg.__main__\nprint(json.dumps(pkg.cli.__spec__.name))") == "pkg.cli"


def test_without_wrapper_main_the_package_cant_run(tmp_path):
    site = _package(tmp_path, NATIVE)
    code, _, err = _run_m(site, "pkg")
    assert code == 1 and "pkg.__main__" in err
