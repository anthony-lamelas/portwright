# Dependents report: tomli

Real projects' own test suites, run against the original library and against the port. This is a report, not a gate. A test is flagged only if it passed in every run with the original and failed with the port.

- **Date:** 2026-12-09
- **Original:** https://github.com/hukkin/tomli at `a2a578949199336ebc3884eeba4aede87da41ef2`
- **Port:** `ports/tomli` at Portwright commit `a387fdf`, wheel `tomli_rust_port-0.1.0-cp312-cp312-manylinux_2_34_x86_64.whl` (sha256 `431bcd96941a922e`)
- **Python:** 3.12.14

- **Module aliases:** `import tomllib` loads `tomli` (in every run, original and port)

| Dependent | Version | Tests | Pass with original | Fail with original | Flaky with original | Flagged |
| --- | --- | --- | --- | --- | --- | --- |
| tomli_w | 1.2.0 (`a8f80172ba`) | 271 | 269 | 0 | 0 | 0 |
| validate-pyproject | 0.27 (`82d21874c3`) | 625 | 615 | 10 | 0 | 0 |

## tomli_w 1.2.0

- `original-1`: 269 passed, 2 skipped; pytest exit 0
- `original-2`: 269 passed, 2 skipped; pytest exit 0
- `port-1`: 269 passed, 2 skipped; pytest exit 0

Nothing flagged.

## validate-pyproject 0.27

- `original-1`: 615 passed, 1 failed, 9 error; pytest exit 1
- `original-2`: 615 passed, 1 failed, 9 error; pytest exit 1
- `port-1`: 615 passed, 1 failed, 9 error; pytest exit 1

Failing with the original too (not flagged): `tests.test_cli::test_parser_is_tomllib`, `tests.test_repo_review::test_has_distutils`, `tests.test_repo_review::test_invalid_example[pdm/invalid-version]`, `tests.test_repo_review::test_invalid_example[pdm/redefining-as-dynamic]`, `tests.test_repo_review::test_no_distutils`, `tests.test_repo_review::test_valid_example[atoml]`, `tests.test_repo_review::test_valid_example[flit]`, `tests.test_repo_review::test_valid_example[pdm]`, `tests.test_repo_review::test_valid_example[pep_text]`, `tests.test_repo_review::test_valid_example[trampolim]`

Nothing flagged.
