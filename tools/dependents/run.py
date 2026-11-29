"""Run real projects that use a library against its port, as a report.

See portwright/dependents.py for what it does. It exits 0 whatever it finds.

    python tools/dependents/run.py --lib parse           # builds the wheel in the toolchain image
    python tools/dependents/run.py --lib parse --wheel target/dependents/wheel/parse_rust_port-....whl
    python tools/dependents/run.py --lib parse --lock    # regenerate the lock files
"""

from __future__ import annotations

import argparse
import json
import shutil
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[1]))

from portwright.dependents import REPO, Runner, build_wheel, classify, run_dependents, write_report  # noqa: E402


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--lib", required=True, help="reads tools/dependents/<lib>.json")
    parser.add_argument("--wheel", type=Path, help="the port's wheel; built from the config's port folder if left out")
    parser.add_argument("--work", type=Path, default=REPO / "target" / "dependents")
    parser.add_argument("--uv", default=shutil.which("uv") or "uv")
    parser.add_argument("--only", action="append", help="run only this dependent (repeatable)")
    parser.add_argument("--original-runs", type=int, default=2)
    parser.add_argument("--port-runs", type=int, default=1)
    parser.add_argument("--report", type=Path, help="where to write the report (default: <work>/report-<lib>.md)")
    parser.add_argument("--lock", action="store_true", help="regenerate the dependents' lock files and stop")
    options = parser.parse_args(argv)
    if options.original_runs < 2:
        parser.error("--original-runs must be at least 2, to tell flaky tests from differences")
    config = json.loads((HERE / f"{options.lib}.json").read_text())
    options.work.mkdir(parents=True, exist_ok=True)
    dependents = [d for d in config["dependents"] if not options.only or d["name"] in options.only]
    if options.lock:
        runner = Runner(config, options.work, options.uv, None, HERE)
        for dependent in dependents:
            runner.lock(dependent)
            print(f"wrote {HERE / dependent['lock']}")
        return 0
    wheel = options.wheel.resolve() if options.wheel else build_wheel(REPO / config["port"], options.work)
    results = run_dependents(config, options.work, options.uv, wheel, original_runs=options.original_runs,
                             port_runs=options.port_runs, only=options.only)
    report = options.report or options.work / f"report-{options.lib}.md"
    write_report(config, wheel, results, report)
    flagged = sum(len(classify(r)["flagged"]) for r in results)
    print(f"{flagged} flagged; report: {report}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
