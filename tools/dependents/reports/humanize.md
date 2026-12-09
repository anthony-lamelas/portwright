# Dependents report: humanize

Real projects' own test suites, run against the original library and against the port. This is a report, not a gate. A test is flagged only if it passed in every run with the original and failed with the port.

- **Date:** 2026-12-09
- **Original:** https://github.com/python-humanize/humanize at `a95004512dde4e8f0269946bb4af754382347441`
- **Port:** `ports/humanize` at Portwright commit `09eb8a3`, wheel `humanize_rust_port-0.1.0-cp312-cp312-manylinux_2_34_x86_64.whl` (sha256 `d9af3badcd4d102b`)
- **Python:** 3.12.14

| Dependent | Version | Tests | Pass with original | Fail with original | Flaky with original | Flagged |
| --- | --- | --- | --- | --- | --- | --- |
| todoman | 4.6.0 (`78e3578860`) | 197 | 188 | 0 | 0 | 0 |
| shrinkray | 26.9.13.0 (`5fe6ee135d`) | 2441 | 2292 | 136 | 1 | 0 |

## todoman 4.6.0

- `original-1`: 188 passed, 9 skipped; pytest exit 0
- `original-2`: 188 passed, 9 skipped; pytest exit 0
- `port-1`: 188 passed, 9 skipped; pytest exit 0

Nothing flagged.

## shrinkray 26.9.13.0

- `original-1`: 2292 passed, 12 skipped, 119 failed, 18 error; pytest exit 1
- `original-2`: 2293 passed, 12 skipped, 118 failed, 18 error; pytest exit 1
- `port-1`: 2293 passed, 12 skipped, 118 failed, 18 error; pytest exit 1

Failing with the original too (not flagged): `tests.test_downloads::test_disabled_grammar_never_adds_passes`, `tests.test_downloads::test_disabled_grammar_never_downloads`, `tests.test_downloads::test_failed_download_reports_unavailable`, `tests.test_downloads::test_grammar_download_lifecycle`, `tests.test_downloads::test_missing_grammars_finds_uncached_language`, `tests.test_downloads::test_reduction_waits_for_the_download_decision`, `tests.test_downloads::test_treesitter_passes_join_after_download`, `tests.test_downloads::test_unknown_grammar_is_never_pending`, `tests.test_downloads::test_unloadable_grammar_reports_unavailable`, `tests.test_downloads::test_wait_blocks_until_start_decision`, `tests.test_downloads::test_worker_dispatches_start_downloads_command`, `tests.test_downloads::test_worker_start_with_pending_downloads_does_not_auto_start`, `tests.test_llm_client::test_aborted_generations_are_not_cached`, `tests.test_llm_client::test_background_loading_loads_once_and_serves`, `tests.test_llm_client::test_cancellation_abandons_the_running_generation`, `tests.test_llm_client::test_cancelled_generation_stops_consuming_the_stream`, `tests.test_llm_client::test_completes_deterministically_with_a_real_model`, `tests.test_llm_client::test_concurrent_calls_are_serialized`, `tests.test_llm_client::test_exit_hook_gives_up_on_a_stuck_generation`, `tests.test_llm_client::test_exit_hook_is_registered_and_joins_generations` ...

Flaky between the two original runs (not flagged): `tests.test_main::test_kill_process`

Nothing flagged.
