# The unmerged final attempt

`CONFORMANCE.md` describes the port merged on the run's main branch, which now includes the harness's
package root (#120). That code still has the 17 differences the main differential gate reports.

`unmerged-final-attempt.patch` is the last debugger attempt (the run's `refs/portwright/last-rejected`,
f1737bc), as a diff against this port. It changes 15 files. With it, the full differential comparison
found no differences across 119,551 calls, and 4337/4352 upstream tests pass. It was rejected because
14 upstream tests still fail:

- 4 zoneinfo import tests: `test_imports::test_lazy_import_zoneinfo`, `test_import_zone_info_direct`,
  `test_import_zone_info_from`, `test_import_zone_info_star`.
- 9 tzfile tests that change TZPATH or run without time-zone data: `test_tzpath_setting`,
  `test_gettz_key_outside_tzpath_is_an_error` (3 cases), `test_gettz_utc_without_time_zone_data[UTC|GMT]`
  and `test_available_iana_timezones_{tzpath_only,missing_path,empty}`.
- 1 zoneinfo test without tzdata: `test_zoneinfo::test_zoneinfofile_no_tzdata`.

Apply it with `git apply unmerged-final-attempt.patch` from this folder. The upstream, holdout, fuzz and
Python 3.13 gates never ran on main.
