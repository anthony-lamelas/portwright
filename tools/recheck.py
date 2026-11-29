"""Re-gate published ports with the current gates, without agents.

Each published port keeps its checks and its approved differences; the original is
fetched at the commit its CONFORMANCE.md names (pycompat shims are in the repository).
This builds the port, runs the integrity, Rust quality, license and build gates and the
differential with today's comparison (public names, subclass and round-trip probes,
narrow approvals), and writes what each port now fails. It changes no port.

    python tools/recheck.py                  # every published port
    python tools/recheck.py parse isodate    # some of them

Needs Docker with the toolchain image, git, and network access to GitHub.
"""

from __future__ import annotations

import json
import re
import shutil
import subprocess
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(REPO))

from portwright.evaluation import Project, verify  # noqa: E402
from portwright.intake import write_build_time_files  # noqa: E402
from portwright.scaffold import crate_names  # noqa: E402

PORTS = {
    "parse": {"dir": "ports/parse", "git": "https://github.com/r1chardj0n3s/parse", "package_parent": "."},
    "isodate": {"dir": "ports/isodate", "git": "https://github.com/gweis/isodate", "package_parent": "src"},
    "pytimeparse": {"dir": "ports/pytimeparse", "git": "https://github.com/wroberts/pytimeparse", "package_parent": "."},
    "pc_format": {"dir": "pycompat/ports/pc_format", "shim": "pycompat/shims/pc_format"},
    "pc_unicode": {"dir": "pycompat/ports/pc_unicode", "shim": "pycompat/shims/pc_unicode"},
    "pc_re": {"dir": "pycompat/ports/pc_re", "shim": "pycompat/shims/pc_re"},
    "pc_datetime": {"dir": "pycompat/ports/pc_datetime", "shim": "pycompat/shims/pc_datetime"},
}
SEED = 20261101


def _section(text: str, title: str) -> list[str]:
    match = re.search(rf"^## {re.escape(title)}\n(.*?)(?=^## |\Z)", text, re.S | re.M)
    if not match:
        return []
    return [line[2:].strip() for line in match.group(1).splitlines() if line.startswith("- ")]


def _original(name: str, spec: dict, work: Path, conformance: str) -> Path:
    """The folder holding the original's package, at the port's commit."""
    if "shim" in spec:
        return REPO / spec["shim"]
    commit = re.search(r"at commit `([0-9a-f]{40})`", conformance).group(1)
    clone = work / "originals" / name
    if not (clone / ".git").is_dir():
        shutil.rmtree(clone, ignore_errors=True)
        subprocess.run(["git", "clone", "-q", spec["git"], str(clone)], check=True)
    subprocess.run(["git", "-C", str(clone), "checkout", "-q", "--detach", commit], check=True)
    # Files the build generates, such as isodate's setuptools-scm version.py, as intake writes them.
    package = (Path(spec["package_parent"]) / name).as_posix()
    write_build_time_files(clone, package, clone / package)
    return clone / spec["package_parent"]


def recheck(name: str, work: Path) -> dict:
    spec = PORTS[name]
    port_dir = REPO / spec["dir"]
    conformance = (port_dir / "CONFORMANCE.md").read_text(encoding="utf-8")
    original = _original(name, spec, work, conformance)
    approved = [line for line in _section(conformance, "Approved differences") if line != "None."]
    # Gate a copy: the published folder holds its checks, which a port workspace may not.
    workspace = work / "ports" / name
    shutil.rmtree(workspace, ignore_errors=True)
    shutil.copytree(port_dir, workspace, ignore=shutil.ignore_patterns("checks", "target"))
    checks = work / "checks" / name
    shutil.rmtree(checks, ignore_errors=True)
    shutil.copytree(port_dir / "checks", checks)
    core, py = crate_names(name)
    license_file = port_dir / "LICENSE.upstream"
    project = Project(
        module=name, lib=name, core_crate=core, py_crate=py,
        reference={"path": str(original), "module": name, "python": sys.executable},
        checks=str(checks), tests_visible="",
        license_text=license_file.read_text(encoding="utf-8") if license_file.exists() else None,
        approved_differences=approved, strict_bindings="shim" in spec,
    )
    verdict = verify(project, workspace, work / "sites" / name, seed=SEED, max_examples=150,
                     target_dir=work / "targets" / name, upstream=False)
    gates = [{"name": g.name, "passed": g.passed, "summary": g.summary} for g in verdict.gates]
    failing = next((g for g in verdict.gates if not g.passed), None)
    divergences = sorted(failing.details.get("divergences", {})) if failing else []
    return {"port": name, "passed": verdict.passed, "gates": gates, "divergences": divergences,
            "examples": {sig: failing.details["divergences"][sig].get("example", "") for sig in divergences[:40]} if failing else {}}


def main(argv: list[str]) -> int:
    names = argv or list(PORTS)
    work = REPO / "target" / "recheck"
    work.mkdir(parents=True, exist_ok=True)
    saved = work / "results.json"
    # Rechecking some ports keeps the others' last results.
    results = [r for r in (json.loads(saved.read_text()) if saved.exists() else []) if r["port"] not in names]
    for name in names:
        print(f"== {name}", flush=True)
        result = recheck(name, work)
        results.append(result)
        for gate in result["gates"]:
            print(f"  {'PASS' if gate['passed'] else 'FAIL'} {gate['name']}: {gate['summary']}", flush=True)
        for signature in result["divergences"][:40]:
            print(f"    - {signature}", flush=True)
        saved.write_text(json.dumps(sorted(results, key=lambda r: list(PORTS).index(r["port"])), indent=1))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
