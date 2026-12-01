# The unmerged final attempt

`CONFORMANCE.md` describes the port merged on the run's main branch (d49ea44), which includes the harness's
package root. That code still has the 17 differences the main differential gate reports.

`unmerged-final-attempt.patch` is the last kept debugger attempt (the run's `refs/portwright/last-rejected`,
c995b29), as a diff against this port. It changes 15 files. With it, the full differential comparison
found no differences across 119,551 calls, and 4349/4352 upstream tests pass. It was rejected because
3 upstream tests still fail:

- `tests.test_tzfile::test_gettz_key_outside_tzpath_is_an_error`, cases `../outside/Outside`,
  `Fictional/../../outside/Outside` and `./../outside/Outside`.

These are path-traversal checks: `gettz` must refuse a key that resolves outside TZPATH. The original makes
them raise with `warnings.filterwarnings('error', category=DeprecatedTzKeyWarning, append=True)`. The fix
the debuggers proposed needs the Python import `warnings`, which the integrity gate forbids until a person
approves it (`approve --python-import warnings`). That approval hasn't been given, so the difference is held.

Apply the patch with `git apply unmerged-final-attempt.patch` from this folder. The upstream, holdout, fuzz
and Python 3.13 gates never ran on main.
