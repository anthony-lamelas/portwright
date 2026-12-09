"""Connects check files to a comparison session and writes results for the gates."""

from __future__ import annotations

import json
import os
import time
from pathlib import Path

import pytest
from hypothesis import HealthCheck, settings

from portwright.compare import session as session_module

FAILURE_TEXT_LIMIT = 4000


def _config() -> dict:
    return json.loads(Path(os.environ["PORTER_CONFIG"]).read_text())


def pytest_configure(config) -> None:
    options = _config()
    settings.register_profile(
        "porter",
        max_examples=options.get("max_examples", 200),
        deadline=None,
        database=None,
        print_blob=False,
        suppress_health_check=[HealthCheck.too_slow, HealthCheck.data_too_large],
    )
    settings.load_profile("porter")
    active = session_module.Session(
        session_module.Side(**options["reference"]),
        session_module.Side(**options["candidate"]),
        timeout=options.get("timeout", session_module.DEFAULT_TIMEOUT),
        approved=options.get("approved", ()),
    )
    active.start()
    session_module.set_current(active)
    config.porter_failures = []
    # The public names are compared once per run, whatever the checks call (#93), and
    # first, so their differences lead the list agents see.
    _surface_problems[:] = active.check_surface()


# Which check is running, and how long the finished ones took, so a run that times out
# can say where the time went: the gates otherwise only had "check run timed out", and
# debuggers sped up code they guessed at (sqlparse harden, #302).
_progress: dict = {"running": None, "started": None, "finished": {}}


def _write_progress() -> None:
    path = _config().get("progress")
    if path:
        Path(path).write_text(json.dumps(_progress))


def pytest_runtest_logstart(nodeid, location) -> None:
    _progress["running"], _progress["started"] = nodeid, time.time()
    _write_progress()


def pytest_runtest_logfinish(nodeid, location) -> None:
    if _progress["started"] is not None:
        _progress["finished"][nodeid] = round(time.time() - _progress["started"], 1)
    _progress["running"], _progress["started"] = None, None
    _write_progress()


def pytest_runtest_teardown(item, nextitem) -> None:
    # Fresh workers for each check function, so the objects they keep don't pile up
    # toward the memory cap over the whole run (#303). Not between one function's
    # parametrized cases: sqlparse's regression replay has 3318, and restarting both
    # workers for each added about an hour, so the gate timed out (#304).
    if nextitem is not None and getattr(nextitem, "function", None) is not getattr(item, "function", None):
        session_module.current().fresh_workers()


def pytest_runtest_logreport(report) -> None:
    if report.failed:
        _failures.append({"test": report.nodeid, "text": str(report.longrepr)[-FAILURE_TEXT_LIMIT:]})


_failures: list[dict] = []
_surface_problems: list[str] = []


def pytest_sessionfinish(session, exitstatus) -> None:
    active = session_module.current()
    if _surface_problems and exitstatus in (0, 1):
        _failures.append({"test": "portwright: public names", "text": "\n".join(_surface_problems)[-FAILURE_TEXT_LIMIT:]})
        session.exitstatus = 1
    active.close()
    results = {"exit_status": int(session.exitstatus), "stats": active.stats, "divergences": active.divergences,
               "failures": _failures, "samples": active.samples}
    try:
        text = json.dumps(results)
    except RecursionError:
        # An input nested deeper than JSON can encode here (pc_format's 900-deep
        # containers): keep the difference and its example, drop the saved input.
        for entry in active.divergences.values():
            entry.pop("input", None)
        text = json.dumps(results)
    Path(_config()["results"]).write_text(text)
