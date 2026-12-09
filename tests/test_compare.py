"""The comparison layer must spot real differences and ignore harmless ones."""

import textwrap

import pytest

from portwright.compare import PythonExpression
from portwright.compare.session import Divergence, Session, Side, WorkerStartError


def make_library(directory, body):
    package = directory / "lib"
    package.mkdir(parents=True)
    (package / "__init__.py").write_text(textwrap.dedent(body))
    return Side(path=str(directory), module="lib")


@pytest.fixture
def compare(tmp_path):
    sessions = []

    def build(reference_body, candidate_body, timeout=2.0):
        session = Session(
            make_library(tmp_path / f"ref{len(sessions)}", reference_body),
            make_library(tmp_path / f"cand{len(sessions)}", candidate_body),
            timeout=timeout,
        )
        session.start()
        sessions.append(session)
        return session

    yield build
    for session in sessions:
        session.close()


@pytest.mark.parametrize(
    ("left", "right"),
    [
        ("1", "1.0"),                                # int and float are equal in Python
        ("True", "1"),
        ("0.0", "-0.0"),
        ("'a'", "b'a'"),
        ("[1]", "(1,)"),
        ("{'a': 1, 'b': 2}", "{'b': 2, 'a': 1}"),    # order matters in dicts
        ("0.1 + 0.2", "0.3"),
        ("None", "0"),
    ],
)
def test_values_that_look_equal_are_different(compare, left, right):
    session = compare(f"def f(): return {left}", f"def f(): return {right}")
    with pytest.raises(Divergence):
        session.same("f")


def test_set_order_is_ignored_and_nan_matches_itself(compare):
    body = "def f(): return ({'b', 'a', 'c'}, float('nan'))"
    compare(body, body).same("f")


def test_different_object_addresses_are_ignored(compare):
    body = "class C: pass\ndef f(): return C()"
    compare(body, "x = [object() for _ in range(99)]\n" + body).same("f")


@pytest.mark.parametrize(
    ("left", "right", "where"),
    [
        ("raise ValueError('a')", "raise TypeError('a')", "type"),
        ("raise ValueError('a')", "raise ValueError('b')", "args"),
        ("raise ValueError('a', 1)", "raise ValueError('a')", "args"),
        ("raise ValueError('a')", "return 1", "kind"),
    ],
)
def test_error_differences(compare, left, right, where):
    session = compare(f"def f():\n    {left}", f"def f():\n    {right}")
    with pytest.raises(Divergence, match=where):
        session.same("f")


def test_exception_base_classes_are_compared(compare):
    session = compare(
        "class E(ValueError): pass\ndef f(): raise E('a')",
        "class E(KeyError): pass\ndef f(): raise E('a')",
    )
    with pytest.raises(Divergence, match="mro"):
        session.same("f")


def test_error_timing_in_iterators_is_compared(compare):
    session = compare(
        "def f():\n    yield 1\n    raise ValueError('late')",
        "def f():\n    raise ValueError('late')\n    yield 1",
    )
    with pytest.raises(Divergence):
        session.same("f")


def test_eager_error_differs_from_lazy_error(compare):
    session = compare(
        "def f():\n    raise ValueError('x')\n    yield",
        "def f():\n    raise ValueError('x')",
    )
    with pytest.raises(Divergence):
        session.same("f")


def test_changed_arguments_are_compared(compare):
    session = compare("def f(x): x.append(1)", "def f(x): pass")
    with pytest.raises(Divergence, match="args_after"):
        session.same("f", [])


def test_printed_output_is_compared(compare):
    session = compare("def f(): print('a')", "def f(): pass")
    with pytest.raises(Divergence, match="stdout"):
        session.same("f")


def test_an_original_that_crashes_has_nothing_to_compare(compare):
    session = compare("import os\ndef f(): os._exit(9)", "def f(): return 1")
    session.same("f")
    assert session.stats["f"]["not_compared"] == 1


def test_crash_is_a_difference_and_the_worker_recovers(compare):
    session = compare(
        "def f(): return 1\ndef g(): return 2",
        "import os\ndef f(): os._exit(7)\ndef g(): return 2",
    )
    with pytest.raises(Divergence, match="crashed"):
        session.same("f")
    session.same("g")


def test_hang_is_a_difference_and_the_worker_recovers(compare):
    session = compare(
        "def f(): return 1\ndef g(): return 2",
        "def f():\n    while True: pass\ndef g(): return 2",
        timeout=0.5,
    )
    with pytest.raises(Divergence, match="timeout"):
        session.same("f")
    session.same("g")


def test_a_faster_port_is_not_a_difference_when_the_original_times_out(compare):
    session = compare(
        "def f():\n    while True: pass\ndef g(): return 2",
        "def f(): return 1\ndef g(): return 2",
        timeout=0.5,
    )
    session.same("f")
    assert session.stats["f"]["not_compared"] == 1
    session.same("g")


def test_a_crash_still_counts_when_the_original_times_out(compare):
    session = compare(
        "def f():\n    while True: pass",
        "import os\ndef f(): os._exit(7)",
        timeout=0.5,
    )
    with pytest.raises(Divergence, match="crashed"):
        session.same("f")


def test_lone_surrogates_and_huge_ints_survive_the_trip(compare):
    session = compare("def f(x): return x", "def f(x): return x")
    session.same("f", "\ud800")
    session.same("f", 10**400)
    session.same("f", -(10**5000) + 7)  # past Python's 4,300-digit limit for decimal text
    assert not session.stats["f"].get("crashed") and not session.stats["f"].get("not_compared")


def test_the_digit_limit_is_still_the_librarys_behavior(compare):
    session = compare("def f(x): return str(x)", "def f(x): return str(x)")
    session.same("f", 10**5000)
    assert session.stats["f"]["raised"] == {"ValueError": 1}


def test_library_stdout_cannot_corrupt_the_protocol(compare):
    body = "import os\ndef f():\n    os.write(1, b'noise\\n')\n    return 1"
    compare(body, body).same("f")


def test_library_named_like_stdlib_cannot_break_the_worker(tmp_path):
    (tmp_path / "json.py").write_text("raise RuntimeError('planted')")
    library = make_library(tmp_path, "def f(): return 1")
    session = Session(library, library)
    session.start()
    session.same("f")
    session.close()


def test_unimportable_library_is_reported(tmp_path):
    library = make_library(tmp_path, "raise RuntimeError('broken')")
    session = Session(library, library)
    with pytest.raises(WorkerStartError):
        session.start()


def test_callbacks_and_returned_functions_work_on_both_sides(compare):
    body = "def make(n):\n    def inner(f):\n        return f(n)\n    return inner"
    session = compare(body, body.replace("return f(n)", "return f(n + 1)"))
    returned = session.same("make", 1)
    with pytest.raises(Divergence, match="outcome.value"):
        returned.call("__call__", PythonExpression("lambda value: value * 2"))


def test_methods_on_objects_are_compared_on_both_sides(compare):
    reference = "class C:\n    def m(self): return 1"
    candidate = "class C:\n    def m(self): return 2"
    session = compare(reference, candidate)
    pair = session.same("C")
    with pytest.raises(Divergence):
        pair.call("m")


def test_text_strategy_produces_lone_surrogates():
    from hypothesis import given, settings

    from portwright.compare.strategies import text

    found = []

    @settings(max_examples=200, database=None)
    @given(text())
    def collect(value):
        found.extend(c for c in value if 0xD800 <= ord(c) < 0xE000)

    collect()
    assert found, "st.text() hides lone surrogates, so this strategy must produce them"


def test_replayed_regressions_keep_callbacks_as_expressions(compare):
    """Saved inputs can name the library, which only a worker can import."""
    from portwright.compare.worker import Handles, decode, encode

    saved = encode({"f": PythonExpression("__import__('lib').g")})
    value = decode(saved, Handles(), evaluate=False)
    assert isinstance(value["f"], PythonExpression)
    session = compare("def g(): return 1\ndef f(x): return x['f']()", "def g(): return 1\ndef f(x): return x['f']()")
    session.same("f", value)


def test_expression_probes_get_their_own_signature(compare):
    """isodate sent inspect.isfunction(...) through ISO8601Error, so approving that
    difference would have hidden real ISO8601Error message differences (open item U)."""
    session = compare(
        "class Error(ValueError):\n    pass\ndef check(value):\n    return value",
        "class Error(ValueError):\n    def __str__(self):\n        return 'changed'\ndef check(value):\n    return not value",
    )
    probe = PythonExpression("callable(len)")
    with pytest.raises(Divergence):
        session.same("Error", "text")
    with pytest.raises(Divergence):
        session.same("Error", probe)
    with pytest.raises(Divergence):
        session.same("check", [probe])
    signatures = set(session.divergences)
    assert "Error (str) outcome.value.v.message" in signatures
    assert "Error <callable(len)> (python) outcome.value.v.message" in signatures
    assert "check <callable(len)> (list) outcome.value.t" in signatures  # a list, then a bool
    # Approving the plain difference leaves the probe's difference standing.
    session.approved = frozenset({"Error (str) outcome.value.v.message"})
    session.same("Error", "text")
    with pytest.raises(Divergence):
        session.same("Error", probe)


def test_an_approval_covers_only_calls_with_the_same_argument_kinds(compare):
    """pytimeparse's approval for non-str input text also hid a bytes difference (open item AC)."""
    session = compare(
        "def f(value):\n    raise TypeError(f'bad {type(value).__name__}')",
        "def f(value):\n    raise TypeError('bad input')",
    )
    session.approved = frozenset({"f (int) outcome.args.v[0].v"})
    session.same("f", 1)
    with pytest.raises(Divergence):
        session.same("f", b"x")
    entry = session.divergences["f (bytes) outcome.args.v[0].v"]
    assert entry["broad"] == "f outcome.args.v[0].v"
    # Approvals made before signatures named argument kinds still work, as broadly as before.
    session.approved = frozenset({"f outcome.args.v[0].v"})
    session.same("f", b"x")


def test_long_expressions_keep_distinct_signatures():
    from portwright.compare.session import probe_label

    first, second = "x" * 200 + "a", "x" * 200 + "b"
    assert probe_label([first]) != probe_label([second])
    assert len(probe_label([first])) < 120
    assert probe_label([]) == ""
    assert probe_label(["lambda s:\n  s"]) == " <lambda s: s>"


def test_a_submodule_path_doesnt_depend_on_what_the_worker_imported_before(tmp_path):
    """``sub.f`` names what callers reach after ``import lib.sub`` (#126).

    Pygments' package doesn't import ``pygments.formatters`` itself; the port's native
    module does. After a worker restart, the original raised "module 'pygments' has no
    attribute 'formatters'" for every formatter constructor, and the port returned.
    """
    sides = []
    for name, init in (("ref", ""), ("cand", "from . import sub\n")):
        side = make_library(tmp_path / name, init)
        (tmp_path / name / "lib" / "sub.py").write_text("def f(x):\n    return x + 1\n")
        (tmp_path / name / "lib" / "broken.py").write_text("raise ValueError('broken on import')\n")
        sides.append(side)
    session = Session(*sides, timeout=2.0)
    session.start()
    try:
        session.same("sub.f", 1)
        session.same("missing.f", 1)  # neither an attribute nor a submodule: AttributeError on both sides
        session.same("broken.f", 1)  # a submodule that fails to import raises its own error on both sides
    finally:
        session.close()


def test_an_approved_difference_where_only_the_original_returns_an_object_goes_on(compare):
    """#128: the port raised where the original returned an object, the difference was
    approved, and reading the port's missing handle raised KeyError, ending the check."""
    session = compare(
        "class C: pass\ndef f(): return C()\ndef g(): return 2",
        "def f(): raise ValueError('no')\ndef g(): return 2",
    )
    with pytest.raises(Divergence):
        session.same("f")
    session.approved = frozenset(entry["broad"] for entry in session.divergences.values())
    assert session.same("f") is None
    assert session.same("g") == {"t": "int", "v": "2"}


def test_object_addresses_in_error_messages_are_ignored(compare):
    """#130: pygments' "wrong state name (<words object at 0x...>)" differed on every run."""
    body = "class C: pass\ndef f(): raise ValueError(f'wrong state name ({C()!r})')"
    compare(body, "x = [object() for _ in range(99)]\n" + body).same("f")


def test_other_hex_in_error_messages_is_still_compared(compare):
    session = compare("def f(): raise ValueError('bad 0x1f')", "def f(): raise ValueError('bad 0xDEAD')")
    with pytest.raises(Divergence):
        session.same("f")


def test_a_probe_difference_is_saved_as_the_api_call_not_the_probe(compare):
    """#132: "Filter [round trip]" was saved as a regression, and its replay failed in the
    original too, so every later strengthening looked like checks that rarely return.
    Since #136 the saved input is the top-level call that led to the probe."""
    session = compare(
        "class C: pass\ndef f(): return C()",
        "class C:\n    def __reduce__(self): raise TypeError('no pickling')\ndef f(): return C()",
    )
    with pytest.raises(Divergence):
        session.same("f")
    probes = {name: entry for name, entry in session.divergences.items() if "[round trip]" in name}
    assert probes and all(entry["input"]["target"] == "f" for entry in probes.values())


def test_saved_regressions_drop_probe_labels(tmp_path):
    import json

    from portwright.evaluation import add_regressions

    plain = {"target": "f", "args": [], "kwargs": {}}
    (tmp_path / "regressions.json").write_text(json.dumps([plain, {"target": "Filter [round trip]", "args": [], "kwargs": {}}]))
    add_regressions(tmp_path, {"x": {"input": {"target": "Lexer [subclass]", "args": [], "kwargs": {}}}})
    assert json.loads((tmp_path / "regressions.json").read_text()) == [plain]


def test_a_crash_on_one_side_restarts_both_workers(compare):
    """#134: only the crashed side restarted, so state the library keeps differed after."""
    body = "calls = [0]\ndef bump():\n    calls[0] += 1\n    return calls[0]\n"
    session = compare(body + "def f(): return 1", body + "import os\ndef f(): os._exit(7)")
    assert session.same("bump") == {"t": "int", "v": "1"}
    with pytest.raises(Divergence, match="crashed"):
        session.same("f")
    assert session.same("bump") == {"t": "int", "v": "1"}, "both sides start again from scratch"


def test_a_class_is_a_class_whatever_its_metaclass():
    """pyparsing's classes are abc.ABCMeta instances, a pyo3 port's are plain type (#242)."""
    import abc
    from portwright.compare.worker import canon

    class Plain:
        pass

    class Abstract(abc.ABC):
        pass

    assert canon(Plain, None)["t"] == "class"
    assert canon(Abstract, None)["t"] == "class"
    assert canon(Abstract, None)["v"].endswith(".Abstract")
