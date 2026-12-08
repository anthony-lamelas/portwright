"""Trim a pyparsing 3.3.3 clone to the subset Portwright ports, as a local commit.

pyparsing 3.3.3 lists 369 public APIs by intake's count. Two parts are left out
(runs-notes/pyparsing-decisions.md):

- ``pyparsing/diagram``: railroad diagrams, which need the optional
  ``railroad-diagrams`` and ``jinja2`` packages (the ``[diagrams]`` extra).
  ``ParserElement.create_diagram`` stays: without the extra installed it raises
  "must ``pip install pyparsing[diagrams]`` ...", which is what the original does
  in the gate image, and what the port must do.
- ``pyparsing/tools``: ``cvt_pyparsing_pep8_names``, a stand-alone script that
  rewrites Python source from camelCase to PEP 8 names. It isn't library API.

The tests import modules from the repository's ``examples/`` folder (``from
examples.jsonParser import jsonObject``, and ``test_examples.py`` runs 19 of them).
The upstream-tests gate copies only the tests folder, so ``examples/`` moves, unchanged,
to ``tests/examples/``, where ``import examples`` finds it.

Only deletions and that move are made; every remaining line is upstream's text.

    python tools/subset/pyparsing.py target/src/pyparsing   # a clean clone at 3.3.3

It commits the result on a local branch ``portwright-subset``.
"""

from __future__ import annotations

import os
import shutil
import subprocess
import sys
from pathlib import Path

UPSTREAM_TAG = "3.3.3"
UPSTREAM_COMMIT = "d90d38b283efaece7ac7cace7050ba55cb82abe5"

DROPPED_PACKAGES = ["diagram", "tools"]
DROPPED_TESTS = [
    "test_diagram.py",  # pyparsing.diagram (needs railroad-diagrams and jinja2)
    "test_pep8_converter.py",  # pyparsing.tools
    "diag_embed.html", "diag_no_embed.html",  # test_diagram's expected output
]


def main(clone: str) -> None:
    clone = Path(clone).resolve()
    git = lambda *a: subprocess.run(["git", "-C", str(clone), *a], check=True, capture_output=True, text=True).stdout
    if git("rev-parse", "HEAD").strip() != UPSTREAM_COMMIT:
        raise SystemExit(f"{clone} isn't at pyparsing {UPSTREAM_TAG} ({UPSTREAM_COMMIT})")
    if git("status", "--porcelain").strip():
        raise SystemExit(f"{clone} has uncommitted changes")
    package = clone / "pyparsing"
    for name in DROPPED_PACKAGES:
        shutil.rmtree(package / name)
    tests = clone / "tests"
    for name in DROPPED_TESTS:
        (tests / name).unlink()
    git("mv", "examples", "tests/examples")

    git("checkout", "-q", "-B", "portwright-subset")
    git("add", "-A")
    # A fixed date (upstream's commit date) makes the commit, and so its hash, reproducible.
    date = git("show", "-s", "--format=%cI", UPSTREAM_COMMIT).strip()
    os.environ.update(GIT_AUTHOR_DATE=date, GIT_COMMITTER_DATE=date)
    git("-c", "user.name=Portwright", "-c", "user.email=portwright@localhost", "commit", "-q", "-m",
        f"Trim pyparsing {UPSTREAM_TAG} to Portwright's subset (tools/subset/pyparsing.py)")
    print(git("rev-parse", "HEAD").strip())


if __name__ == "__main__":
    main(sys.argv[1])
