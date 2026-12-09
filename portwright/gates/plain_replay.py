"""Replay matched calls through the port outside the comparison (open item AD).

A port can tell when it is being compared: the comparison worker's arguments, its
guard, its socket and its container are all visible to it, and a port could behave
correctly only then. This gate replays a sample of the calls the comparison matched
in a fresh interpreter that has none of those: a plain script that imports the port's
package and calls it, with no comparison worker, no guard and an empty environment.
Every replayed outcome must equal the original's, as recorded during the comparison.
"""

from __future__ import annotations

import json
import sys
from pathlib import Path

from portwright import isolation
from portwright.compare import worker as wire
from portwright.compare.session import find_difference, strip_handles
from portwright.gates import GateResult

# The replay script. It reuses the worker's call recording, loaded under a plain name,
# so outcomes are described exactly as the comparison described them.
PROGRAM = """
import json, sys, types
sys.path.insert(0, {site!r})
recorder = types.ModuleType("recorder")
exec(compile({worker!r}, "recorder.py", "exec"), recorder.__dict__)
import importlib
library = importlib.import_module({module!r})
handles = recorder.Handles()
outcomes = []
for sample in json.load(open({samples!r})):
    request = {{"op": "call", "path": sample["target"], "args": sample["args"], "kwargs": sample["kwargs"]}}
    outcomes.append(recorder.run_request(request, library, handles))
json.dump(outcomes, open({results!r}, "w"))
"""
SHOWN = 5


def _replay(site: str, module: str, samples: list[dict], python: str | None, timeout: float):
    """Run ``samples`` through ``module`` at ``site`` in a plain interpreter: (outcomes, None) or (None, output)."""
    with isolation.scratch("portwright-replay-") as scratch:
        scratch = Path(scratch)
        (scratch / "samples.json").write_text(json.dumps(samples))
        results = scratch / "outcomes.json"
        program = scratch / "main.py"
        program.write_text(PROGRAM.format(
            site=site, worker=Path(wire.__file__).read_text(encoding="utf-8"), module=module,
            samples=str(scratch / "samples.json"), results=str(results),
        ))
        done = isolation.run(
            [python or isolation.python(sys.executable), "-I", str(program)],
            cwd=scratch, read=[site], env={}, timeout=timeout, harness=False,
        )
        if done.returncode != 0 or not results.exists():
            return None, (done.returncode, (done.stdout + done.stderr)[-3000:])
        return json.loads(results.read_text()), None


def _differs(expected: dict, got: dict):
    return find_difference(strip_handles(expected), strip_handles(got))


def plain_replay_gate(site: str | Path, module: str, samples: list[dict], *, python: str | None = None,
                      reference: str | Path | None = None, reference_python: str | None = None,
                      timeout: float = 600.0) -> GateResult:
    """Pass if every sampled call gives the original's outcome when nothing compares it.

    A sampled call can depend on state earlier calls set (humanize's i18n.activate()
    changes what every later call returns), and a lone replay can't reproduce that
    (#221). Given the original's ``reference`` site, every sample is first replayed
    through the original the same way, and only the calls the original itself
    reproduces alone are held against the port.
    """
    if not samples:
        return GateResult("plain_replay", True, "no calls to replay", {"calls": 0})
    site = str(Path(site).resolve())
    stateful = 0
    if reference is not None:
        # The original's interpreter is a host path; the container runs its own (#223).
        originals, failure = _replay(str(Path(reference).resolve()), module, samples,
                                     isolation.python(reference_python or sys.executable), timeout)
        if failure:
            return GateResult("plain_replay", False, f"the original's replay didn't finish (exit {failure[0]})",
                              {"output": failure[1]})
        kept = [sample for sample, outcome in zip(samples, originals) if not _differs(sample["outcome"], outcome)]
        stateful = len(samples) - len(kept)
        samples = kept
        if not samples:
            return GateResult("plain_replay", True, f"no calls to replay: all {stateful} depend on earlier calls",
                              {"calls": 0, "stateful": stateful})
    outcomes, failure = _replay(site, module, samples, python, timeout)
    if failure:
        return GateResult("plain_replay", False, f"the replay didn't finish (exit {failure[0]})", {"output": failure[1]})
    differences = []
    for sample, outcome in zip(samples, outcomes):
        found = _differs(sample["outcome"], outcome)
        if found:
            where, expected, got = found
            differences.append(f"{sample['target']} differs at {where} outside the comparison: "
                               f"original {str(expected)[:200]}, port {str(got)[:200]}")
    skipped = f"; {stateful} that depend on earlier calls skipped" if stateful else ""
    if differences:
        return GateResult("plain_replay", False,
                          f"{len(differences)} of {len(samples)} calls behave differently outside the comparison{skipped}",
                          {"differences": differences[:SHOWN], "calls": len(samples), "stateful": stateful})
    return GateResult("plain_replay", True, f"{len(samples)} sampled calls match outside the comparison{skipped}",
                      {"calls": len(samples), "stateful": stateful})
