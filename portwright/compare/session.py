"""Calls the reference and the candidate with the same input and compares the results."""

from __future__ import annotations

import hashlib
import json
import os
import random
import re
import select
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path

from portwright.compare import worker as wire

WORKER_PATH = Path(wire.__file__).resolve()
DEFAULT_TIMEOUT = 10.0
STARTUP_TIMEOUT = 60.0
SUMMARY_LIMIT = 500
# Subclass and round-trip probes per API and session: enough to see the behavior, few
# enough not to slow the checks.
PROBE_LIMIT = 5
# Matched calls kept for replay outside the comparison (portwright.gates.plain_replay).
SAMPLE_LIMIT = 100


class WorkerStartError(RuntimeError):
    """A library couldn't be imported, so nothing can be compared."""


class Divergence(AssertionError):
    """The two versions behaved differently."""


@dataclass(frozen=True)
class Side:
    """One version of the library and the interpreter that runs it."""

    path: str
    module: str
    python: str = sys.executable
    coverage_file: str | None = None
    # A port's side: its worker runs with install_guard, and with an environment that
    # holds nothing about the run (the red-team read the original's path from it).
    guard: bool = False
    # A Unix socket where a worker host in another container starts this side's
    # workers (portwright.compare.worker_host), so the port never runs where the
    # original, the checks or the run's files are.
    connect: str | None = None


def worker_env() -> dict[str, str]:
    """The environment a port's worker gets: worker settings, a PATH, and nothing about
    the run. ``PORTER_CONFIG`` named the original's folder, and a port read it."""
    keep = {key: value for key, value in os.environ.items() if key.startswith("PORTWRIGHT_WORKER_")}
    return {**keep, "PATH": "/usr/local/bin:/usr/bin:/bin", "HOME": "/nonexistent", "LC_ALL": "C.UTF-8"}


class _Connection:
    """A worker reached through a worker host's socket, used like a Popen object."""

    def __init__(self, path: str, timeout: float):
        import socket
        import time

        deadline = time.monotonic() + timeout
        while True:
            try:
                self.socket = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
                self.socket.connect(path)
                break
            except OSError:
                self.socket.close()
                if time.monotonic() > deadline:
                    raise WorkerStartError(f"no worker host at {path}") from None
                time.sleep(0.2)
        self.stdin = self
        self.stdout = self
        self._done = False

    # stdin
    def write(self, data: bytes) -> None:
        self.socket.sendall(data)

    def flush(self) -> None:
        pass

    def close(self) -> None:
        if not self._done:
            self._done = True
            self.socket.close()

    # stdout
    def fileno(self) -> int:
        return self.socket.fileno()

    # process
    def poll(self):
        return 0 if self._done else None

    def wait(self, timeout=None):
        self.close()
        return None

    def kill(self) -> None:
        self.close()


class Worker:
    """A library in its own process, so a crash or hang can't take down the run."""

    def __init__(self, side: Side, timeout: float = DEFAULT_TIMEOUT):
        self.side = side
        self.timeout = timeout
        self.process: subprocess.Popen | None = None
        self.generation = 0
        self._buffer = b""
        self._closed = False

    def start(self) -> None:
        self.generation += 1
        self._buffer = b""
        self._closed = False
        if self.side.connect:
            self.process = _Connection(self.side.connect, STARTUP_TIMEOUT)
        else:
            command = [
                self.side.python, "-I", str(WORKER_PATH),
                "--module", self.side.module, "--path", self.side.path,
            ]
            if self.side.coverage_file:
                command += ["--coverage", self.side.coverage_file]
            if self.side.guard:
                command.append("--guard")
            self.process = subprocess.Popen(
                command,
                stdin=subprocess.PIPE,
                stdout=subprocess.PIPE,
                stderr=subprocess.DEVNULL,
                cwd=self.side.path,
                env=worker_env() if self.side.guard else None,
            )
        ready = self._read_line(STARTUP_TIMEOUT)
        if ready is None or not json.loads(ready).get("ready"):
            detail = json.loads(ready).get("error") if ready else "no response"
            self.close()
            raise WorkerStartError(f"can't import {self.side.module} from {self.side.path}: {detail}")

    def _read_line(self, timeout: float) -> bytes | None:
        """Return one line, or None on a timeout or when the process has exited."""
        stream = self.process.stdout
        fd = stream.fileno()
        remaining = timeout
        while b"\n" not in self._buffer:
            ready, _, _ = select.select([fd], [], [], remaining)
            if not ready:
                return None
            chunk = os.read(fd, 65536)
            if not chunk:
                self._closed = True
                return None
            self._buffer += chunk
        line, self._buffer = self._buffer.split(b"\n", 1)
        return line

    def ensure_started(self) -> None:
        if self.process is None or self.process.poll() is not None:
            self.start()

    def request(self, message: dict) -> dict:
        self.ensure_started()
        try:
            self.process.stdin.write(json.dumps(message).encode() + b"\n")
            self.process.stdin.flush()
        except (BrokenPipeError, OSError):
            return self._dead()
        line = self._read_line(self.timeout)
        if line is not None:
            answer = json.loads(line)
            if answer.get("kind") == "crashed":
                self._kill()  # a worker host's report: the worker is gone (#133)
            return answer
        # A closed pipe means the process died, even if the OS hasn't marked it as
        # exited yet. Checking the process state here would misreport crashes as hangs.
        if self._closed:
            return self._dead()
        self._kill()
        return {"kind": "timeout"}

    def _dead(self) -> dict:
        code = self.process.wait()  # None through a worker host, which can't say
        self.process = None
        return {"kind": "crashed", "returncode": code}

    def _kill(self) -> None:
        self.process.kill()
        self.process.wait()
        self.process = None

    def close(self) -> None:
        if self.process is None:
            return
        if self.process.poll() is None:
            try:
                self.process.stdin.write(b'{"op":"exit"}\n')
                self.process.stdin.close()
                self.process.wait(timeout=30)
            except (BrokenPipeError, OSError, subprocess.TimeoutExpired):
                self.process.kill()
                self.process.wait()
        self.process = None


def _without_inputs(outcome):
    """An outcome without the inputs as built, which are judged apart (#112)."""
    if isinstance(outcome, dict) and "inputs" in outcome:
        return {key: value for key, value in outcome.items() if key != "inputs"}
    return outcome


def strip_handles(value):
    """Remove handle numbers, which only say how many objects were made before this one."""
    if isinstance(value, dict):
        return {k: strip_handles(v) for k, v in value.items() if k != "handle"}
    if isinstance(value, list):
        return [strip_handles(item) for item in value]
    return value


def find_difference(reference, candidate, path="outcome"):
    """Return where two outcomes first differ, or None if they match exactly."""
    if type(reference) is not type(candidate):
        return path, reference, candidate
    if isinstance(reference, dict):
        for key in dict.fromkeys([*reference, *candidate]):
            if key not in reference or key not in candidate:
                return f"{path}.{key}", reference.get(key, "<missing>"), candidate.get(key, "<missing>")
            found = find_difference(reference[key], candidate[key], f"{path}.{key}")
            if found:
                return found
        return None
    if isinstance(reference, list):
        if len(reference) != len(candidate):
            return f"{path}.length", len(reference), len(candidate)
        for index, (left, right) in enumerate(zip(reference, candidate)):
            found = find_difference(left, right, f"{path}[{index}]")
            if found:
                return found
        return None
    if reference != candidate:
        return path, reference, candidate
    return None


PROBE_TEXT_LIMIT = 100


def _expressions(values) -> list[str]:
    """The source of every ``PythonExpression`` among call arguments, in order."""
    found = []

    def walk(value):
        if isinstance(value, wire.PythonExpression):
            found.append(value.source)
        elif type(value) in (list, tuple, set, frozenset):
            for item in value:
                walk(item)
        elif type(value) is dict:
            for key, item in value.items():
                walk(key)
                walk(item)
    for value in values:
        walk(value)
    return found


def argument_profile(args, kwargs) -> str:
    """The kinds of a call's arguments, as its difference signature shows them.

    An approval used to cover every difference at one place in an API's outcome
    (open item AC): pytimeparse's approval for non-str input text also hid a
    different message for bytes. Signatures now name the argument kinds, so an
    approval covers only calls like the one a person looked at.
    """
    def kind(value):
        if isinstance(value, Pair):
            return "object"
        try:
            return wire.encode(value)["t"]
        except (TypeError, ValueError, KeyError):
            return type(value).__name__
    parts = [kind(item) for item in args] + [f"{key}={kind(item)}" for key, item in kwargs.items()]
    return f" ({', '.join(parts)})" if parts else ""


def probe_label(sources: list[str]) -> str:
    """How a call's Python expressions appear in its difference signature.

    An expression can probe anything, whatever API the call goes through: isodate's
    checks sent ``inspect.isfunction(...)`` through ``ISO8601Error``, so its difference
    took ``ISO8601Error``'s signature, and approving it would have hidden real
    differences in that API's messages (open item U). Long expressions are cut and
    tagged with a hash, so different ones never share a signature.
    """
    if not sources:
        return ""
    parts = []
    for source in sources:
        text = " ".join(source.split())
        if len(text) > PROBE_TEXT_LIMIT:
            digest = hashlib.sha256(source.encode("utf-8", "surrogatepass")).hexdigest()[:8]
            text = f"{text[:PROBE_TEXT_LIMIT - 12]}...#{digest}"
        parts.append(ascii(text)[1:-1])
    return " <" + "; ".join(parts) + ">"


def _short(value) -> str:
    text = json.dumps(value, ensure_ascii=True)
    return text if len(text) <= SUMMARY_LIMIT else text[:SUMMARY_LIMIT] + "..."


def surface_difference(mine: dict, theirs: dict | None) -> str | None:
    """How one public name differs between the original and the port, if it does."""
    if theirs is None:
        return "missing"
    if mine["kind"] != theirs["kind"]:
        return "kind"
    if mine["kind"] == "class":
        if mine["own_init"] and not theirs["own_init"]:
            return "init"  # subclasses can't change the arguments before it builds
        if mine["subclassable"] and not theirs["subclassable"]:
            return "subclassable"
    if mine["kind"] == "data" and mine["value"] != theirs["value"]:
        return "value"
    return None


class Pair:
    """The same object on both sides, so tests can call methods on it together."""

    def __init__(self, session, api, reference, candidate):
        self._session = session
        self._api = api
        self._reference = reference
        self._candidate = candidate
        self.porter_handle = None  # set per side while encoding; see Session._encode

    def __repr__(self) -> str:
        # Shown in difference examples. The default "<Pair object at 0x...>" told the
        # agent nothing about what was passed.
        return f"<{self._api} object returned by an earlier call>"

    def call(self, name, /, *args, **kwargs):
        return self._session._call(f"{self._api}.{name}", {"op": "call", "path": name}, (self._reference, self._candidate), args, kwargs)

    def get(self, name):
        return self._session._call(f"{self._api}.{name}", {"op": "get", "path": name}, (self._reference, self._candidate), (), {})


_MISSING_PATTERNS = (
    # (pattern, whether it names an attribute after the module)
    (re.compile(r"cannot import name '([^']+)' from '([\w.]+)'"), True),
    (re.compile(r"module '([\w.]+)' has no attribute '([^']+)'"), True),
    (re.compile(r"No module named '([\w.]+)'"), False),
)


def missing_modules(outcome, package: str) -> set[str]:
    """Names in the library an outcome reports missing, as dotted paths (#110).

    ``pygments.lexer.RegexLexer`` for a missing name, ``pygments.lexers`` for a missing
    module. Names, not just modules: one module can hold several tasks' APIs, as
    pygments.lexer holds lexer_base's Lexer and lexer_regex's RegexLexer. Found in the
    exception text anywhere in the outcome: the call's own error, an error the checks
    caught and returned as a value, or an input that couldn't be built.

    A bare module name that isn't the standard library's, holding a missing name, counts as the package's own
    submodule: a port that builds its submodules with ``PyModule::new(py, "core")``
    reports ``module 'core' has no attribute 'Suppress'`` for pyparsing.core (#241).
    Only partial-work gates wait on these; the full comparison still counts them.
    """
    text = json.dumps(outcome, default=str)
    found = set()
    for pattern, with_name in _MISSING_PATTERNS:
        for match in pattern.findall(text):
            if with_name:
                first, second = match
                # "cannot import name N from M" vs "module M has no attribute N"
                module, name = (second, first) if pattern.pattern.startswith("cannot") else (first, second)
                path = f"{module}.{name}"
            else:
                module = path = match
            if module == package or module.startswith(package + "."):
                found.add(path)
            elif with_name and "." not in module and module not in sys.stdlib_module_names:
                found.add(f"{package}.{path}")
    return found


# Labels the comparison gives its own probes of a matched call's class and result.
PROBE_SUFFIXES = (" [subclass]", " [round trip]")


class Session:
    """Compares two versions call by call, and counts what each API really did."""

    def __init__(self, reference: Side, candidate: Side, timeout: float = DEFAULT_TIMEOUT, approved=()):
        self.reference = Worker(reference, timeout)
        self.candidate = Worker(candidate, timeout)
        self.module = candidate.module.split(".")[0]
        self.stats: dict[str, dict] = {}
        self.divergences: dict[str, dict] = {}
        # Differences a person approved are still recorded, but don't stop the check.
        # Raising on them ended each test at its first approved difference, so every
        # call after it went unchecked.
        self.approved = frozenset(approved)
        self.probes_left: dict[str, int] = {}
        # A uniform sample of matched top-level calls and the original's outcomes.
        self.samples: list[dict] = []
        self._seen_calls = 0
        self._sampler = random.Random(0)

    def start(self) -> None:
        self.reference.start()
        self.candidate.start()

    def close(self) -> None:
        self.reference.close()
        self.candidate.close()

    def restart(self) -> None:
        """Stop both workers; each starts again, fresh, at its next request."""
        self.close()

    def same(self, target: str, /, *args, **kwargs):
        """Call ``target`` on both sides and raise Divergence if they differ."""
        return self._call(target, {"op": "call", "path": target}, (None, None), args, kwargs)

    def get(self, target: str):
        """Read an attribute on both sides and raise Divergence if they differ."""
        return self._call(target, {"op": "get", "path": target}, (None, None), (), {})

    def _encode(self, values, side_index):
        """Encode inputs for one side, swapping any Pair for that side's handle."""
        def convert(value):
            if isinstance(value, Pair):
                handle = value._reference if side_index == 0 else value._candidate
                return {"t": "handle", "v": handle}
            if type(value) in (list, tuple, set, frozenset):
                return {"t": type(value).__name__, "v": [convert(item) for item in value]}
            if type(value) is dict:
                return {"t": "dict", "v": [[convert(k), convert(v)] for k, v in value.items()]}
            return wire.encode(value)
        return [convert(item) for item in values]

    def _build(self, base, handles, index, args, kwargs):
        message = dict(base)
        if handles[index] is not None:
            message["handle"] = handles[index]
        message["args"] = self._encode(args, index)
        message["kwargs"] = dict(zip(kwargs, self._encode(kwargs.values(), index)))
        return message

    def _call(self, api, base, handles, args, kwargs, *, probe=False, replay=None):
        # A worker stopped on purpose (#134) starts now, so its new generation counts as
        # this call's: otherwise the call's own answer was dropped as from a dead worker.
        self.reference.ensure_started()
        self.candidate.ensure_started()
        if not probe and base.get("op") == "call" and handles == (None, None):
            replay = (api, args, kwargs)  # only a top-level call can be replayed on its own
        reference_generation = self.reference.generation
        candidate_generation = self.candidate.generation
        left = self.reference.request(self._build(base, handles, 0, args, kwargs))
        right = self.candidate.request(self._build(base, handles, 1, args, kwargs))
        # A worker that crashed or timed out starts afresh, so stop the other one too:
        # with one side's history lost, later calls that read state the library keeps
        # (pygments' Token.subtypes) differed for no fault of the port (#134).
        dead = ("crashed", "timeout")
        if left.get("kind") in dead and right.get("kind") not in dead:
            self.candidate.close()
        elif right.get("kind") in dead and left.get("kind") not in dead:
            self.reference.close()
        if not probe:
            # Probes stay out of the stats: an original that can't be pickled would
            # otherwise count as an API that rarely returns.
            self._count(api, left)
        if left.get("kind") == "crashed" or (left.get("kind") == "timeout" and right.get("kind") != "crashed"):
            # The original gave no answer, so there is nothing to match. Requiring the
            # port to time out too would reject it for being faster (round(115,
            # -99999999) takes CPython minutes), and an original that died, say at the
            # worker's memory cap, has no outcome to copy. A port crash after an original
            # timeout still counts.
            if not probe:  # probes have no stats entry
                self.stats[api]["not_compared"] = self.stats[api].get("not_compared", 0) + 1  # reported in gate summaries
            difference = None
        else:
            difference = find_difference(strip_handles(_without_inputs(left)), strip_handles(_without_inputs(right)))
        if right.get("kind") == "refused":
            # The port ran code no port may run. Never approvable, whatever the original did.
            difference = (f"refused: {'; '.join(right.get('refused', []))[:300]}", "", "refused")
        if difference:
            self._record_divergence(api, args, kwargs, left, right, difference, probe=probe, replay=replay)
        elif base.get("op") == "call" and left.get("kind") == right.get("kind") == "returned":
            self._probe(api, base, handles, args, kwargs, left, right, replay)
        if not difference and not probe and base.get("op") == "call" and handles == (None, None) \
                and left.get("kind") in ("returned", "raised"):
            self._sample(api, args, kwargs, left)
        if left.get("kind") == "raised":
            return None
        if self.reference.generation != reference_generation or self.candidate.generation != candidate_generation:
            return None
        value = left.get("value")
        if isinstance(value, dict) and value.get("t") in ("object", "callable"):
            theirs = right.get("value")
            if right.get("kind") != "returned" or not isinstance(theirs, dict) or "handle" not in theirs:
                # The difference is already recorded. Reading a handle the port's answer
                # doesn't have (it raised, was refused, returned a plain value) raised
                # KeyError, which ended the check and hid its later calls (#128).
                return None
            name = value.get("class") or api
            return Pair(self, name, value["handle"], right["value"]["handle"])
        return value

    def _sample(self, api, args, kwargs, outcome) -> None:
        """Keep a reservoir sample of matched calls for replay outside the comparison."""
        try:
            entry = {"target": api, "args": [wire.encode(item) for item in args],
                     "kwargs": {key: wire.encode(item) for key, item in kwargs.items()},
                     "outcome": strip_handles(outcome)}
        except TypeError:
            return  # inputs such as stored objects can't be replayed alone
        self._seen_calls += 1
        if len(self.samples) < SAMPLE_LIMIT:
            self.samples.append(entry)
        else:
            slot = self._sampler.randrange(self._seen_calls)
            if slot < SAMPLE_LIMIT:
                self.samples[slot] = entry

    def _take_probe(self, label: str) -> bool:
        left = self.probes_left.setdefault(label, PROBE_LIMIT)
        if left <= 0:
            return False
        self.probes_left[label] = left - 1
        return True

    def _probe(self, api, base, handles, args, kwargs, left, right, replay) -> None:
        """After a call matches, check what callers do with its class and its result.

        A call that constructed a class is repeated through a subclass that takes one
        more keyword; a returned object is pickled, copied and deep-copied on both
        sides. The gates only called APIs directly, so parse's port passed while
        subclassing its Parser failed (#93).
        """
        if left.get("called_class") and right.get("called_class") and self._take_probe(f"{api} [subclass]"):
            self._call(f"{api} [subclass]", {"op": "subclass_call", "path": base["path"]}, handles, args, kwargs,
                       probe=True, replay=replay)
        mine, theirs = left.get("value"), right.get("value")
        if isinstance(mine, dict) and isinstance(theirs, dict) and mine.get("t") == theirs.get("t") == "object":
            label = f"{mine.get('class') or api} [round trip]"
            if self._take_probe(label):
                self._call(label, {"op": "roundtrip", "path": ""}, (mine["handle"], theirs["handle"]), (), {},
                           probe=True, replay=replay)

    def check_surface(self) -> list[str]:
        """Compare the public names both versions define; return the unapproved differences.

        Each difference is recorded like any other, as ``surface <name> <what>``, so a
        person can approve it and regressions keep it.
        """
        left = self.reference.request({"op": "surface"})
        if left.get("kind") != "surface":
            return []  # the original can't list its names here, so there's nothing to require
        right = self.candidate.request({"op": "surface", "names": sorted(left["names"])})
        theirs_all = right.get("names", {}) if right.get("kind") == "surface" else {}
        problems = []
        for name, mine in left["names"].items():
            theirs = theirs_all.get(name)
            where = surface_difference(mine, theirs)
            if not where:
                continue
            signature = f"surface {name} {where}"
            entry = self.divergences.setdefault(signature, {"count": 0})
            entry["count"] += 1
            entry["example"] = f"{name} differs: {where}\n  reference: {_short(mine)}\n  candidate: {_short(theirs)}"
            if signature not in self.approved:
                problems.append(entry["example"])
        return problems

    def _count(self, api, outcome) -> None:
        counts = self.stats.setdefault(api, {"calls": 0, "returned": 0, "raised": {}, "timeout": 0, "crashed": 0})
        counts["calls"] += 1
        kind = outcome.get("kind")
        if kind == "returned":
            counts["returned"] += 1
        elif kind == "raised":
            counts["raised"][outcome["type"]] = counts["raised"].get(outcome["type"], 0) + 1
        elif kind in ("timeout", "crashed"):
            counts[kind] += 1

    def _record_divergence(self, api, args, kwargs, left, right, difference, probe=False, replay=None) -> None:
        where, reference_value, candidate_value = difference
        shown_args = ", ".join([*map(ascii, args), *(f"{k}={v!a}" for k, v in kwargs.items())])
        # Calls with Python expressions get their own signature, so approving one
        # never approves the API's other differences, or the other way round.
        label = probe_label(_expressions([*args, *kwargs.values()]))
        broad = f"{api}{label} {where}"
        signature = f"{api}{label}{argument_profile(args, kwargs)} {where}"
        entry = self.divergences.setdefault(signature, {"count": 0})
        entry["broad"] = broad
        entry["count"] += 1
        missing = missing_modules(right, self.module)
        if missing:
            # The port lacked a name in one of its own modules. While work is partial
            # that is another task's (#110); evaluation.differential_for decides.
            entry["missing_count"] = entry.get("missing_count", 0) + 1
            entry["missing_from"] = sorted(set(entry.get("missing_from", [])) | missing)
        if "inputs" in left and strip_handles(left.get("inputs")) != strip_handles(right.get("inputs")):
            # The call got different inputs on each side, built by Python expressions
            # that use the library, so it says nothing about the API itself (#112).
            entry["inputs_differ_count"] = entry.get("inputs_differ_count", 0) + 1
        # Only the port couldn't build the arguments: the failure is in whatever API the
        # argument expression calls, not in this one (see differential_for).
        entry["argument_failed"] = right.get("kind") == "bad_argument" and left.get("kind") != "bad_argument"
        message = (
            f"{api}({shown_args}) differs at {where}\n"
            f"  reference: {_short(reference_value)}\n"
            f"  candidate: {_short(candidate_value)}"
        )
        for side, outcome in (("reference", left), ("candidate", right)):
            if outcome.get("kind") == "crashed" and outcome.get("detail"):
                message += f"\n  {side}'s last output before crashing:\n{outcome['detail'][-1500:]}"
        entry["example"] = message  # Hypothesis tries the simplest failing input last
        # The saved input is the top-level call that led here. A probe or a method call
        # on a stored object isn't an API the checks can call by name: replayed alone as
        # "Class [round trip]" it only raised, and self_comparison then discarded every
        # strengthened check for APIs "rarely returning normally".
        try:
            if replay is None:
                raise TypeError
            target, replay_args, replay_kwargs = replay
            entry["input"] = {
                "target": target,
                "args": [wire.encode(item) for item in replay_args],
                "kwargs": {key: wire.encode(item) for key, item in replay_kwargs.items()},
            }
        except TypeError:
            entry.pop("input", None)  # calls on stored objects can't be replayed alone
        if (signature in self.approved or broad in self.approved) and not where.startswith("refused"):
            return
        raise Divergence(message)


_current: Session | None = None


def is_probe_target(target: str) -> bool:
    """Whether ``target`` labels a probe ("Filter [round trip]") rather than naming an API."""
    return target.endswith(PROBE_SUFFIXES)


def set_current(session: Session | None) -> None:
    global _current
    _current = session


def current() -> Session:
    if _current is None:
        raise RuntimeError("no comparison session; run checks through the differential gate")
    return _current


def same(target: str, /, *args, **kwargs):
    """Used by check files: call ``target`` on both versions and require a match."""
    return current().same(target, *args, **kwargs)


def get(target: str):
    """Used by check files: read an attribute on both versions and require a match."""
    return current().get(target)
