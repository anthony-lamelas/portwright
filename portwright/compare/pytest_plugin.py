"""Connects check files to a comparison session and writes results for the gates."""

from __future__ import annotations

import json
import os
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


_last_file: list[str] = []


@pytest.hookimpl(tryfirst=True)
def pytest_runtest_setup(item) -> None:
    """Start each check file with fresh workers on both sides.

    State a library keeps, such as pygments' token types, otherwise built up over the
    whole run: late in a long gate, results that list it (``StyleMeta.list_styles``,
    ``Token.subtypes``) grew until the port's worker ran out of memory encoding them,
    on whichever API came next (#134).
    """
    where = str(item.path)
    if _last_file and _last_file[0] != where:
        session_module.current().restart()
    _last_file[:] = [where]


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
