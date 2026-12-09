"""Runs one version of a library in its own process and records what each call did.

Started with ``python -I worker.py``. ``-I`` keeps the library's directory off the
front of ``sys.path``, so a file like ``json.py`` in the library can't replace the
standard library module this worker needs. For that reason this file must stay
self-contained and use only the standard library. ``coverage`` is imported only
when asked for.

Protocol: one JSON request per line on stdin, one JSON response per line on the
original stdout. The library's own prints are captured and recorded instead.
"""

from __future__ import annotations

import argparse
import contextlib
import datetime as dt
import decimal
import importlib
import io
import json
import os
import re
import struct
import sys
import time
import types
import warnings

ITER_LIMIT = 1000
DEPTH_LIMIT = 40
# Only memory addresses, as in "<Foo object at 0x7f...>". Masking every 0x token
# made re.compile('0x1f') equal re.compile('0xDEAD').
_ADDRESS = re.compile(r"(?<=\bat )0x[0-9a-fA-F]+")


def _unaddressed(value):
    return _ADDRESS.sub("0x_", value) if isinstance(value, str) else value


class PythonExpression:
    """A Python expression both sides evaluate, for inputs like callback functions."""

    def __init__(self, source: str):
        self.source = source

    def __repr__(self):
        return f"PythonExpression({self.source!r})"



def _int_text(value: int) -> str:
    """Decimal for readable reports, hex past ~3,900 digits.

    Python 3.12 refuses to turn ints over 4,300 digits into decimal text, so sending
    them as decimal crashed the worker, and both sides "crashing" passed as a match.
    Hex has no such limit. ``int(text, 0)`` reads both forms.
    """
    return str(value) if value.bit_length() < 13000 else hex(value)


def _float_text(value: float) -> str:
    """Exact text for a float: hex, or the raw bits for a NaN.

    ``float.hex()`` is exact for every other float, but gives "nan" for every NaN,
    so a NaN's sign and payload went uncompared.
    """
    if value == value:
        return value.hex()
    bits = struct.unpack("<Q", struct.pack("<d", value))[0]
    return f"{'-' if bits >> 63 else ''}nan:{bits:#018x}"


def _float_value(text: str) -> float:
    if "nan:" in text:
        return struct.unpack("<d", struct.pack("<Q", int(text.split(":")[1], 16)))[0]
    return float.fromhex(text)


def _class_name(cls) -> str:
    """Module and qualified name, so a homemade ``ValueError`` isn't the real one."""
    return f"{getattr(cls, '__module__', None)}.{cls.__qualname__}"


def encode(value):
    """Turn an input value into JSON the other side can rebuild exactly."""
    if isinstance(value, PythonExpression):
        return {"t": "python", "v": value.source}
    if value is None:
        return {"t": "none"}
    kind = type(value)
    if kind is bool:
        return {"t": "bool", "v": value}
    if kind is int:
        return {"t": "int", "v": _int_text(value)}
    if kind is float:
        return {"t": "float", "v": _float_text(value)}
    if kind is str:
        return {"t": "str", "v": value}
    if kind in (bytes, bytearray):
        return {"t": kind.__name__, "v": bytes(value).hex()}
    if kind in (list, tuple, set, frozenset):
        return {"t": kind.__name__, "v": [encode(item) for item in value]}
    if kind is dict:
        return {"t": "dict", "v": [[encode(k), encode(v)] for k, v in value.items()]}
    if kind is decimal.Decimal:
        return {"t": "decimal", "v": str(value)}
    handle = getattr(value, "porter_handle", None)
    if handle is not None:
        return {"t": "handle", "v": handle}
    raise TypeError(f"can't send {kind.__name__} to a worker")


def decode(data, handles, evaluate=True):
    """Rebuild an input value from ``encode``.

    With ``evaluate=False``, Python expressions come back as ``PythonExpression``
    so they can be sent on to the workers. Check files use that, because the
    library being tested can only be imported inside a worker.
    """
    tag, value = data["t"], data.get("v")
    if tag in ("list", "tuple", "set", "frozenset", "dict"):
        inner = lambda item: decode(item, handles, evaluate)  # noqa: E731
        if tag == "dict":
            return {inner(k): inner(v) for k, v in value}
        return {"list": list, "tuple": tuple, "set": set, "frozenset": frozenset}[tag](inner(item) for item in value)
    if tag == "python" and not evaluate:
        return PythonExpression(value)
    if tag == "none":
        return None
    if tag == "bool":
        return value
    if tag == "int":
        return int(value, 0)
    if tag == "float":
        return _float_value(value)
    if tag == "str":
        return value
    if tag == "bytes":
        return bytes.fromhex(value)
    if tag == "bytearray":
        return bytearray.fromhex(value)
    if tag in ("list", "tuple", "set", "frozenset"):
        return {"list": list, "tuple": tuple, "set": set, "frozenset": frozenset}[tag](
            decode(item, handles) for item in value
        )
    if tag == "dict":
        return {decode(k, handles): decode(v, handles) for k, v in value}
    if tag == "decimal":
        return decimal.Decimal(value)
    if tag == "handle":
        return handles.objects[value]
    if tag == "python":
        # Comes only from check files, which run outside the library being tested. The
        # marker filename lets the guard tell check code from a port's (install_guard).
        return eval(compile(value, CHECK_CODE, "eval"), {"__builtins__": __builtins__})  # noqa: S307
    raise ValueError(f"unknown input tag {tag}")


class Handles:
    """Objects kept alive between calls so tests can call their methods later."""

    def __init__(self):
        self.objects = {}
        self._ids = {}

    def add(self, obj) -> int:
        key = id(obj)
        if key not in self._ids:
            handle = len(self.objects) + 1
            self._ids[key] = handle
            self.objects[handle] = obj
        return self._ids[key]


def _describe_exception(exc, depth=0, seen=()):
    seen = (*seen, id(exc))
    return {
        "kind": "raised",
        "type": type(exc).__qualname__,
        "mro": [_class_name(cls) for cls in type(exc).__mro__],
        # Addresses are masked in messages too, as in reprs: the original's own differ
        # from run to run, and pygments' "wrong state name (<words object at 0x...>)"
        # needed an approval for every new input (#130).
        "args": canon(tuple(_unaddressed(item) for item in exc.args), Handles(), depth + 1, seen),
        "message": _unaddressed(_safe(str, exc)),
        "attributes": _exception_attributes(exc, depth, seen),
    }


_BASE_EXCEPTION_NAMES = frozenset(dir(BaseException))
# Set by the interpreter only when its own lookup fails, for "Did you mean" hints;
# AttributeError("...") raised explicitly, as a port does, leaves them None. The
# message already names the attribute.
_LOOKUP_HINTS = ((AttributeError, frozenset({"name", "obj"})), (NameError, frozenset({"name"})))


def _exception_attributes(exc, depth, seen):
    """Public attributes beyond args, like ``re.error.pos`` or ``UnicodeError.start``.

    Read with ``dir`` rather than ``vars``: built-in exceptions and Rust classes keep
    them in slots or getters, not in ``__dict__``. Methods, private names and the
    traceback and context dunders are left out. A value that can't be read or
    described is recorded as such instead of crashing the worker.
    """
    names = _safe(dir, exc)
    hints = frozenset().union(*(skip for cls, skip in _LOOKUP_HINTS if isinstance(exc, cls)))
    found = {}
    for name in sorted(names) if isinstance(names, list) else ():  # not a list: dir raised
        if name.startswith("_") or name in _BASE_EXCEPTION_NAMES or name in hints:
            continue
        try:
            value = getattr(exc, name)
            if callable(value) and not isinstance(value, (type, BaseException)):
                continue
            found[name] = canon(value, Handles(), depth + 1, seen)
        except BaseException as error:
            found[name] = {"t": "unreadable", "v": type(error).__qualname__}
    return found


def _safe(func, value):
    try:
        return func(value)
    except BaseException as exc:  # a broken __str__ or __repr__ is behavior too
        return f"<{func.__name__} raised {type(exc).__qualname__}>"


def _is_iterator(value) -> bool:
    return hasattr(type(value), "__next__") and hasattr(type(value), "__iter__")


def canon(value, handles, depth=0, seen=()):
    """Describe a result so that two versions can be compared exactly.

    Types are part of the description, so ``1`` and ``1.0`` differ. Floats use
    their exact hex form, or their bits for a NaN. Dicts keep their order and sets
    don't have one.
    """
    if depth > DEPTH_LIMIT:
        return {"t": "too_deep"}
    if id(value) in seen:
        return {"t": "cycle"}
    kind = type(value)
    if value is None:
        return {"t": "none"}
    if kind is bool:
        return {"t": "bool", "v": value}
    if kind is int:
        return {"t": "int", "v": _int_text(value)}
    if kind is float:
        return {"t": "float", "v": _float_text(value)}
    if kind is str:
        return {"t": "str", "v": value}
    if kind in (bytes, bytearray):
        return {"t": kind.__name__, "v": bytes(value).hex()}
    seen = (*seen, id(value))
    next_level = lambda item: canon(item, handles, depth + 1, seen)  # noqa: E731
    if kind in (list, tuple):
        return {"t": kind.__name__, "v": [next_level(item) for item in value]}
    if kind in (set, frozenset):
        items = [next_level(item) for item in value]
        return {"t": kind.__name__, "v": sorted(items, key=lambda i: json.dumps(i, sort_keys=True))}
    if kind is dict:
        return {"t": "dict", "v": [[next_level(k), next_level(v)] for k, v in value.items()]}
    if kind is decimal.Decimal:
        return {"t": "decimal", "v": str(value)}
    if kind in (dt.datetime, dt.time):
        return {"t": kind.__name__, "v": value.isoformat(), "tz": next_level(value.tzinfo)}
    if kind is dt.date:
        return {"t": "date", "v": value.isoformat()}
    if kind is dt.timedelta:
        return {"t": "timedelta", "v": [value.days, value.seconds, value.microseconds]}
    if isinstance(value, type):
        # Any metaclass: pyparsing's classes are abc.ABCMeta instances, a pyo3 port's
        # are plain type, and both are the same class to a caller (#242).
        return {"t": "class", "v": _class_name(value)}
    if isinstance(value, types.ModuleType):
        # A module's repr names the file it was loaded from, which is wherever the
        # original was checked out; a compiled port's submodule has none (dateutil, #113).
        return {"t": "module", "v": _safe(lambda m: m.__name__, value), "handle": handles.add(value)}
    if isinstance(value, BaseException):
        return {"t": "exception", "v": _describe_exception(value, depth, seen)}
    if _is_iterator(value):
        return _drain(value, next_level)
    if callable(value) and hasattr(value, "__qualname__"):
        return {"t": "callable", "v": value.__qualname__, "module": _safe_module(value), "handle": handles.add(value)}
    return {
        "t": "object",
        "class": kind.__qualname__,
        "module": getattr(kind, "__module__", None),
        "repr": _ADDRESS.sub("0x_", _safe(repr, value)),
        # The red-team's port returned an object that copied the original's class name,
        # module and repr; its bases are harder to fake and now part of the outcome.
        "mro": [_class_name(cls) for cls in kind.__mro__],
        "handle": handles.add(value),
    }


def _safe_module(value):
    module = getattr(value, "__module__", None)
    return module if isinstance(module, str) or module is None else f"<{type(module).__qualname__}>"


def _drain(iterator, next_level):
    """Read an iterator, recording where it fails, so lazy errors can be compared."""
    items = []
    result = {"t": "iterator", "v": items}
    try:
        for item in iterator:
            items.append(next_level(item))
            if len(items) >= ITER_LIMIT:
                result["truncated"] = True
                break
    except BaseException as exc:
        result["raised_after"] = len(items)
        result["error"] = _describe_exception(exc)
    return result


def _resolve(request, module, handles):
    if "handle" in request:
        target = handles.objects[request["handle"]]
        path = request["path"].split(".") if request.get("path") else []
    else:
        target = module
        path = request["path"].split(".")
    for name in path:
        target = _attribute(target, name)
    return target


def _attribute(target, name):
    """``target.name``, importing it first when ``target`` is a package and ``name`` its submodule.

    A path such as ``formatters.other.NullFormatter`` names what callers reach after
    ``import pygments.formatters.other``. A package only gets a submodule attribute once
    something imports it, so plain getattr worked or raised AttributeError depending on
    what the worker had happened to import before, as after a restart (#126).
    """
    try:
        return getattr(target, name)
    except AttributeError:
        if not isinstance(target, types.ModuleType) or not hasattr(target, "__path__"):
            raise
        try:
            return importlib.import_module(f"{target.__name__}.{name}")
        except ModuleNotFoundError as exc:
            if exc.name != f"{target.__name__}.{name}":
                raise  # the submodule exists but failed to import
        raise


# Categories Python's default filters hide outside __main__. They mostly come from the
# standard library's own internals (a library calling datetime.utcnow()), which a port
# has no reason to copy and its users don't see.
_HIDDEN_BY_DEFAULT = (DeprecationWarning, PendingDeprecationWarning, ImportWarning, ResourceWarning)


def _describe_warnings(caught) -> list:
    """The warnings a call raised, in order: class and message, not where they came from."""
    return [
        {"category": _class_name(item.category), "message": _unaddressed(_safe(str, item.message))}
        for item in caught
        if not issubclass(item.category, _HIDDEN_BY_DEFAULT)
    ]


# The keyword the subclass probe passes and its __init__ removes again.
PROBE_KEYWORD = "_portwright_probe"
# Types of module-level values that are plumbing, not part of a library's surface: a
# module's logger, typing aliases and TypeVars, and __future__ feature flags.
# "_io": a module-level `with open(...) as infile` leaves a closed file behind (pytimeparse).
_PLUMBING_MODULES = frozenset({"logging", "typing", "typing_extensions", "__future__", "_io"})
SURFACE_DEPTH = 3


def _probe_subclass(cls):
    """A subclass whose __init__ takes one more keyword, then passes the rest on.

    Upstream classes build themselves in ``__init__``, so subclasses that add an
    argument or change the arguments before ``super().__init__`` work. A port that
    builds in ``__new__`` rejects them (parse_type's cfparse.Parser, #93).
    """
    def __init__(self, *args, **kwargs):
        kwargs.pop(PROBE_KEYWORD, None)
        cls.__init__(self, *args, **kwargs)

    return type(cls)(f"{cls.__name__}Subclass", (cls,), {"__init__": __init__, "__module__": "portwright_probe"})


def _round_trips(value, handles) -> dict:
    """Whether pickle, copy and deepcopy work on a value, and what they give back.

    Only the outcome kind and exception type are kept: messages from pickle name
    internals that legitimately differ between a Python class and a Rust one.
    """
    import copy
    import pickle

    found = {}
    for name, action in (("pickle", lambda v: pickle.loads(pickle.dumps(v))), ("copy", copy.copy), ("deepcopy", copy.deepcopy)):
        try:
            found[name] = {"kind": "returned", "value": canon(action(value), handles)}
        except BaseException as exc:
            found[name] = {"kind": "raised", "type": _class_name(type(exc))}
    return found


def _within(name, root: str) -> bool:
    return isinstance(name, str) and (name == root or name.startswith(root + "."))


def _foreign(value, root: str) -> bool:
    """Imported from elsewhere (re, functools.partial, a logger), so not this library's surface."""
    if isinstance(value, types.ModuleType):
        return not _within(getattr(value, "__name__", None), root)
    if isinstance(value, type) or callable(value):
        module = getattr(value, "__module__", None)
        return isinstance(module, str) and not _within(module, root)
    return getattr(type(value), "__module__", None) in _PLUMBING_MODULES


def _plain(value, depth=0) -> bool:
    if depth > DEPTH_LIMIT:
        return False
    if value is None or type(value) in (bool, int, float, str, bytes):
        return True
    if type(value) in (list, tuple, set, frozenset):
        return all(_plain(item, depth + 1) for item in value)
    if type(value) is dict:
        return all(_plain(k, depth + 1) and _plain(v, depth + 1) for k, v in value.items())
    return False


def _subclassable(cls) -> bool:
    try:
        type(cls)("PortwrightProbe", (cls,), {})
    except BaseException:
        return False
    return True


def _describe_value(value) -> dict:
    """How a public name is used, coarsely: a Rust class stands in for a Python one."""
    if isinstance(value, types.ModuleType):
        return {"kind": "module"}
    if isinstance(value, type):
        return {"kind": "class", "own_init": value.__init__ is not object.__init__,
                "subclassable": _subclassable(value)}
    if callable(value):
        return {"kind": "callable"}
    if _plain(value):
        return {"kind": "data", "value": canon(value, Handles())}
    return {"kind": "object"}


def _imported_names(module, root: str) -> set:
    """Names ``module``'s own source binds by importing them from somewhere else.

    In a submodule, ``from decimal import ROUND_FLOOR`` or ``from .duration import Duration``
    doesn't make the name that submodule's API (isodate's audit), so these are left out
    unless ``__all__`` lists them. In the package itself, imports from its own modules are
    how it publishes names, so only imports from outside the package are left out.
    """
    import ast

    path = getattr(module, "__file__", None)
    if not path or not path.endswith(".py"):
        return set()
    try:
        with open(path, encoding="utf-8") as source:
            tree = ast.parse(source.read())
    except BaseException:
        return set()
    package = module.__name__ == root
    names = set()

    def visit(nodes):
        for node in nodes:
            if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
                continue
            if isinstance(node, (ast.Import, ast.ImportFrom)):
                own = isinstance(node, ast.ImportFrom) and (node.level > 0 or _within(node.module, root))
                if not (package and own):
                    names.update((alias.asname or alias.name).split(".")[0] for alias in node.names)
            for field in ("body", "orelse", "finalbody", "handlers"):
                visit(getattr(node, field, []) or [])

    visit(tree.body)
    listed = getattr(module, "__all__", None)
    return names - set(listed) if isinstance(listed, (list, tuple)) else names


def describe_surface(module, root: str) -> dict:
    """Every public name a library defines, how it is used, and plain data's value.

    Names are dotted from the module, into its own public submodules. A port has to
    provide each one: parse_type read ``parse.PARSE_RE``, which the gates never called
    (#93). Kinds are deliberately coarse, so a Rust class stands in for a Python one
    and a Rust object for a compiled pattern; plain data must match exactly. Run on the
    original only: the port is asked for these names by ``lookup_surface``.
    """
    found = {}

    def walk(obj, prefix, depth):
        imported = _imported_names(obj, root)
        for name in sorted(dir(obj)):
            if name.startswith("_") or name in imported:
                continue
            try:
                value = getattr(obj, name)
            except BaseException:
                continue
            if _foreign(value, root):
                continue
            full = prefix + name
            found[full] = _describe_value(value)
            if isinstance(value, types.ModuleType) and depth < SURFACE_DEPTH:
                walk(value, full + ".", depth + 1)

    walk(module, "", 0)
    return found


def lookup_surface(module, names) -> dict:
    """Describe exactly the names the original has, in the port.

    Not by walking the port: its compiled objects need not carry the original's module
    names, so the walk's test for names imported from other libraries dropped
    pytimeparse's ``timeparse`` submodule, made with the bare name ``"timeparse"``, and
    reported names the port has as missing.
    """
    found = {}
    for full in names:
        value = module
        try:
            for part in full.split("."):
                value = getattr(value, part)
        except BaseException:
            continue
        found[full] = _describe_value(value)
    return found


def run_request(request, module, handles):
    """Run one call, recording the result or exception, any warnings, and any changed arguments.

    Warnings are part of the outcome: ``re`` warns ``FutureWarning`` for patterns like
    ``[[:alpha:]]``, and a port that never warned used to match (open item G). Every
    occurrence is recorded (filter "always"), so a warning Python would show once per
    place in the code is compared on every call, on both sides alike.
    """
    try:
        args = [decode(item, handles) for item in request.get("args", [])]
        kwargs = {key: decode(item, handles) for key, item in request.get("kwargs", {}).items()}
    except BaseException as exc:
        # A check's argument expression failed here, before the target was reached:
        # dateutil's tz checks build tzinfo arguments with gettz, which a later task
        # ports. The worker used to die on it, and the call counted as a crash of
        # the API being called (#115). The reason is kept, so a name missing from a
        # module another task ports is seen (#110).
        return {**_describe_exception(exc), "kind": "bad_argument", "args_after": [], "kwargs_after": {},
                "stdout": "", "warnings": [], "input_error": _describe_exception(exc)}
    # The inputs as built, before the call can change them. Inputs from Python
    # expressions that use the library can already differ between the sides (#112).
    try:
        inputs = {"args": [canon(item, handles) for item in args],
                  "kwargs": {key: canon(item, handles) for key, item in kwargs.items()}}
    except Exception:
        inputs = None
    captured = io.StringIO()
    outcome = {}
    with contextlib.redirect_stdout(captured), warnings.catch_warnings(record=True) as caught:
        warnings.simplefilter("always")
        target = None
        try:
            target = _resolve(request, module, handles)
            if request["op"] == "get":
                value = target
            elif request["op"] == "roundtrip":
                value = None
                outcome = {"kind": "returned", "round_trips": _round_trips(target, handles)}
            elif request["op"] == "subclass_call":
                value = _probe_subclass(target)(*args, **kwargs, **{PROBE_KEYWORD: True})
            else:
                value = target(*args, **kwargs)
            if request["op"] != "roundtrip":
                outcome = {"kind": "returned", "value": canon(value, handles)}
        except BaseException as exc:
            outcome = _describe_exception(exc)
        if request["op"] == "call":
            # Calls that construct a class get a subclass probe too (Session._probe).
            outcome["called_class"] = isinstance(target, type)
    outcome["inputs"] = inputs
    outcome["args_after"] = [canon(item, handles) for item in args]
    outcome["kwargs_after"] = {key: canon(item, handles) for key, item in kwargs.items()}
    outcome["stdout"] = captured.getvalue()
    outcome["warnings"] = _describe_warnings(caught)
    return outcome


def run_benchmark(request, module, handles):
    """Time one call repeatedly and return the median nanoseconds per call."""
    args = [decode(item, handles) for item in request.get("args", [])]
    kwargs = {key: decode(item, handles) for key, item in request.get("kwargs", {}).items()}
    target = _resolve(request, module, handles)
    clock = time.perf_counter_ns
    loops = 1
    try:
        while True:
            start = clock()
            for _ in range(loops):
                target(*args, **kwargs)
            elapsed = clock() - start
            if elapsed >= 20_000_000 or loops >= 1 << 24:
                break
            loops *= 2
        samples = []
        for _ in range(request.get("samples", 15)):
            start = clock()
            for _ in range(loops):
                target(*args, **kwargs)
            samples.append((clock() - start) / loops)
    except BaseException as exc:
        return _describe_exception(exc)
    samples.sort()
    return {"kind": "benchmark", "median_ns": samples[len(samples) // 2], "fastest_ns": samples[0], "loops": loops}


# ---------------------------------------------------------------- the guard

# The filename check expressions are compiled under. Code running inside them may
# compile more (isodate's checks probe with exec): it is the checks' code, not the port's.
CHECK_CODE = "<portwright-check>"
# Only these standard-library files may compile source they made up themselves:
# namedtuple and dataclasses build methods from text.
_STRING_COMPILERS = ("collections/__init__.py", "dataclasses.py")
# Events that let code inside the process reach Python behavior a port must not use,
# or the worker's own state.
_ALWAYS_REFUSED = {
    "code.__new__": "builds a code object",
    "gc.get_referrers": "searches the garbage collector for other objects",
    "gc.get_objects": "searches the garbage collector for other objects",
    "gc.get_referents": "searches the garbage collector for other objects",
}
_REFUSED_MODULES = ("ctypes", "_ctypes", "cffi")


def _expression_sources(data, found):
    """The Python expressions a request carries, which the worker itself evaluates.

    A loop, not recursion: pc_format's checks pass containers nested 900 deep.
    """
    stack = [data]
    while stack:
        item = stack.pop()
        if isinstance(item, dict):
            if item.get("t") == "python" and isinstance(item.get("v"), str):
                found.add(item["v"])
            stack.extend(item.values())
        elif isinstance(item, list):
            stack.extend(item)
    return found


def install_guard(site):
    """Refuse, inside a port's worker, everything that runs Python code a port shouldn't.

    A port is compiled Rust. Any Python source it compiles and runs, whether through
    ``py.run``, ``eval``, ``exec``, ``PyRun_String`` or an imported helper, raises the
    ``compile`` audit event, and every way to unmarshal or build a code object raises
    one too. CPython can't remove an audit hook once added, and this one is added
    before the port is imported. It allows source that is a real file under the port's
    folder or the standard library (checked byte for byte), namedtuple and dataclasses
    building methods, and the check's own expressions for the current request.
    Everything else raises PermissionError where it happens, so the code never runs,
    and is recorded for the worker to report.

    The red-team found a port could load the original from a path in its environment
    and answer with the original's results, or embed the original's source and run it.
    This, with the port's worker running where the original isn't, closes both.

    Returns ``(allow, violations)``: ``allow(sources)`` sets the expressions the next
    request may compile, ``violations()`` returns what was refused so far.
    """
    import sysconfig

    roots = []
    for path in (site, sysconfig.get_paths()["stdlib"], sysconfig.get_paths()["platstdlib"], os.path.dirname(os.path.abspath(__file__))):
        real = os.path.realpath(path)
        if real not in roots:
            roots.append(real)
    stdlib = os.path.realpath(sysconfig.get_paths()["stdlib"])
    string_compilers = {os.path.join(stdlib, name) for name in _STRING_COMPILERS}
    state = {"busy": False, "allowed": frozenset()}
    found = []
    getframe = sys._getframe
    realpath, isfile = os.path.realpath, os.path.isfile

    def under_roots(name):
        if not isinstance(name, str) or not name.startswith("/") or not isfile(name):
            return False
        real = realpath(name)
        return any(real == root or real.startswith(root + os.sep) for root in roots)

    def is_the_file(source, filename):
        if not under_roots(filename):
            return False
        try:
            with open(filename, "rb") as handle:
                data = handle.read()
        except OSError:
            return False
        if isinstance(source, str):
            source = source.encode("utf-8", "surrogatepass")
        return isinstance(source, (bytes, bytearray, memoryview)) and bytes(source) == data

    def inside_check_code():
        frame = getframe(2)
        for _ in range(64):
            if frame is None:
                return False
            if frame.f_code.co_filename == CHECK_CODE:
                return True
            frame = frame.f_back
        return False

    def loading_from_roots():
        frame = getframe(2)
        for _ in range(12):
            if frame is None:
                return False
            code = frame.f_code
            if code.co_filename == "<frozen importlib._bootstrap_external>" and code.co_name == "get_code":
                local = frame.f_locals
                return any(under_roots(local.get(key)) for key in ("source_path", "bytecode_path", "path"))
            frame = frame.f_back
        return False

    def loading_frozen_module():
        # Python 3.13 audits the unmarshalling of a frozen standard-library module, such
        # as importlib.machinery: FrozenImporter.exec_module calls
        # _call_with_frames_removed(_imp.get_frozen_object, name). Without the data
        # argument that only loads code built into the interpreter.
        import _imp

        frame = getframe(2)
        for _ in range(4):
            if frame is None:
                return False
            code = frame.f_code
            if code.co_filename == "<frozen importlib._bootstrap>" and code.co_name == "_call_with_frames_removed":
                local = frame.f_locals
                caller = frame.f_back
                return (local.get("f") is _imp.get_frozen_object and len(local.get("args", ())) == 1
                        and not local.get("kwds") and caller is not None
                        and caller.f_code.co_filename == "<frozen importlib._bootstrap>"
                        and caller.f_code.co_name == "exec_module")
            frame = frame.f_back
        return False

    def problem(event, args):
        if event == "compile":
            source, filename = args[0], args[1]
            text = source.decode("utf-8", "surrogatepass") if isinstance(source, bytes) else source
            if isinstance(text, str) and text in state["allowed"]:
                return None  # eval reports a string's source as bytes
            if is_the_file(source, filename):
                return None
            if filename == "<string>" and getframe(2).f_code.co_filename in string_compilers:
                return None
            if inside_check_code():
                return None
            return f"compiles Python source ({filename!r}) that isn't a file of the port or the standard library"
        if event in ("marshal.loads", "marshal.load"):
            return None if loading_from_roots() or loading_frozen_module() else "unmarshals a code object outside the import system"
        if event == "import":
            name = args[0] if args else ""
            if isinstance(name, str) and name.split(".")[0] in _REFUSED_MODULES:
                return f"imports {name}, which can rewrite the interpreter's memory"
            return None
        if event.startswith("ctypes."):
            return f"uses ctypes ({event})"
        return _ALWAYS_REFUSED.get(event)

    watched = {"compile", "marshal.loads", "marshal.load", "import", *_ALWAYS_REFUSED}

    def hook(event, args):
        if state["busy"] or not (event in watched or event.startswith("ctypes.")):
            return
        state["busy"] = True
        try:
            refused = problem(event, args)
        finally:
            state["busy"] = False
        if refused:
            found.append(refused)
            raise PermissionError(f"portwright: a port's worker {refused}")

    sys.addaudithook(hook)

    def allow(sources):
        state["allowed"] = frozenset(sources)

    return allow, lambda: list(dict.fromkeys(found))


def _limit_memory():
    """Cap this worker's address space, so an input that asks for a huge allocation,
    such as format(1, "2000000000"), raises MemoryError here instead of starving the
    machine. Both versions run under the same cap, so the outcome is still compared."""
    import resource

    megabytes = int(os.environ.get("PORTWRIGHT_WORKER_MEMORY_MB", "1024"))
    if megabytes > 0:
        limit = megabytes * 1024 * 1024
        resource.setrlimit(resource.RLIMIT_AS, (limit, limit))


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--module", required=True)
    parser.add_argument("--path", required=True)
    parser.add_argument("--coverage")
    parser.add_argument("--guard", action="store_true", help="refuse running Python code a port shouldn't (see install_guard)")
    options = parser.parse_args()

    # Keep the real stdout for protocol messages. Anything writing to file
    # descriptor 1 afterward, such as native code, can't corrupt the protocol.
    protocol = os.fdopen(os.dup(1), "w", encoding="utf-8", buffering=1)
    # A segfault or abort in native code then leaves a traceback on stderr, which a
    # worker host passes on with the crash (#133).
    import faulthandler

    faulthandler.enable()
    os.dup2(2, 1)
    sys.path.insert(0, options.path)
    _limit_memory()

    collector = None
    if options.coverage:
        import coverage

        collector = coverage.Coverage(
            data_file=options.coverage, data_suffix=True, branch=True, source=[options.path]
        )
        collector.start()

    def reply(message):
        protocol.write(json.dumps(message) + "\n")
        protocol.flush()

    allow, violations = install_guard(options.path) if options.guard else (None, lambda: [])
    try:
        module = importlib.import_module(options.module)
    except BaseException as exc:
        reply({"ready": False, "error": _describe_exception(exc), "refused": violations()})
        return 1
    reply({"ready": True, "location": getattr(module, "__file__", None), "refused": violations()})

    handles = Handles()
    for line in sys.stdin:
        request = json.loads(line)
        if request["op"] == "exit":
            break
        if allow:
            allow(_expression_sources(request, set()))
        if request["op"] == "bench":
            outcome = run_benchmark(request, module, handles)
        elif request["op"] == "surface":
            try:
                names = request.get("names")
                described = (lookup_surface(module, names) if names is not None
                             else describe_surface(module, options.module.split(".")[0]))
                outcome = {"kind": "surface", "names": described}
            except BaseException as exc:
                outcome = _describe_exception(exc)
        else:
            outcome = run_request(request, module, handles)
        refused = violations()
        # Reported from this loop's own locals, which the port can't reach, and every
        # time from now on: a refused attempt taints the whole process.
        reply({"kind": "refused", "refused": refused} if refused else outcome)
    if collector:
        collector.stop()
        collector.save()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
