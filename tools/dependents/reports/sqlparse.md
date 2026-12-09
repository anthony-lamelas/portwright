# Dependents report: sqlparse

Real projects' own test suites, run against the original library and against the port. This is a report, not a gate. A test is flagged only if it passed in every run with the original and failed with the port.

- **Date:** 2026-12-09
- **Original:** https://github.com/andialbrecht/sqlparse at `09dbe1eec31ed1b3cd05366748865f11ba427d32`
- **Port:** `ports/sqlparse` at Portwright commit `7e708a5`, wheel `sqlparse_rust_port-0.1.0-cp312-cp312-manylinux_2_34_x86_64.whl` (sha256 `2d0fe3bfb5cf2f73`)
- **Python:** 3.12.14

| Dependent | Version | Tests | Pass with original | Fail with original | Flaky with original | Flagged |
| --- | --- | --- | --- | --- | --- | --- |
| litecli | 1.17.1 (`5a774d6167`) | 231 | 227 | 1 | 0 | 0 |
| mycli | 2.32.2 (`d46533af12`) | 3515 | 3408 | 13 | 0 | 0 |

## litecli 1.17.1

- `original-1`: 227 passed, 3 skipped, 1 failed; pytest exit 1
- `original-2`: 227 passed, 3 skipped, 1 failed; pytest exit 1
- `port-1`: 227 passed, 3 skipped, 1 failed; pytest exit 1

Failing with the original too (not flagged): `tests.test_sqlexecute::test_system_command_not_found`

Nothing flagged.

## mycli 2.32.2

- `original-1`: 3408 passed, 94 skipped, 13 failed; pytest exit 1
- `original-2`: 3408 passed, 94 skipped, 13 failed; pytest exit 1
- `port-1`: 3408 passed, 94 skipped, 13 failed; pytest exit 1

Failing with the original too (not flagged): `mycli_test.pytests.test_main_modes_repl::test_redirect_output_uses_redirecting_state[True-$>>]`, `mycli_test.pytests.test_main_modes_repl::test_redirect_output_uses_redirecting_state[True-$>]`, `mycli_test.pytests.test_main_modes_repl::test_redirect_output_uses_redirecting_state[True-$|]`, `mycli_test.pytests.test_main_modes_repl::test_redirect_output_uses_redirecting_state[True-/once]`, `mycli_test.pytests.test_main_modes_repl::test_redirect_output_uses_redirecting_state[True-/pipe_once]`, `mycli_test.pytests.test_main_modes_repl::test_transform_redirect_output_failure_does_not_leak_to_next_query[error0]`, `mycli_test.pytests.test_main_modes_repl::test_transform_redirect_output_failure_does_not_leak_to_next_query[error1]`, `mycli_test.pytests.test_main_modes_repl::test_transform_redirect_survives_database_reconnect[error0]`, `mycli_test.pytests.test_main_modes_repl::test_transform_redirect_survives_database_reconnect[error1]`, `mycli_test.pytests.test_main_modes_repl::test_transform_shell_redirect_writes_formatted_transformed_rows[$>>]`, `mycli_test.pytests.test_main_modes_repl::test_transform_shell_redirect_writes_formatted_transformed_rows[$>]`, `mycli_test.pytests.test_main_modes_repl::test_transform_shell_redirect_writes_formatted_transformed_rows[$| cat $>>]`, `mycli_test.pytests.test_main_modes_repl::test_transform_shell_redirect_writes_formatted_transformed_rows[$| cat $>]`

Nothing flagged.
