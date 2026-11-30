# The unmerged final attempt

`CONFORMANCE.md` describes the port as merged on the run's main branch. That code still has the 17
differences the main differential gate reports.

`unmerged-final-attempt.patch` is the last debugger attempt (fix-final_parity-5, the run's
`refs/portwright/last-rejected`, 8299ea3), as a diff against this port. It changes 12 files. With it, the
full differential comparison found no differences (about 86,000–120,000 calls per round). It was
rejected only because 24 upstream tests still fail (4314/4352 pass):

- 7 import tests (`test_imports`, `test_import_star`): `__version__`, `__all__` without `zoneinfo`,
  and `dateutil._version`/`_tzdata_impl`. A port can't match these while its package `__init__.py` must
  be maturin's default (open item AD, #117, in docs/harness-issues.md).
- 7 tzlocal tests that set TZ inside the process, and 10 tzfile/zoneinfo tests that change TZPATH or
  hide the tzdata package. These are port work: follow TZ/TZPATH from Rust (decision D6).

Apply it with `git apply unmerged-final-attempt.patch` from this folder. The upstream, holdout, fuzz and
Python 3.13 gates never ran on either version.
