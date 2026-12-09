# Recheck of the older ports (task #11)

Branch `claude/recheck-ports`, from `main` at `cd36fe3`. Ports: `ports/parse`, `ports/isodate`, `ports/pytimeparse`,
and `pycompat/ports/pc_re`, `pc_format`, `pc_unicode`, `pc_datetime`.

## How

- Toolchain image built with the session's CA bundle as `extra_ca` and `--build-arg HTTPS_PROXY`. Docker Hub
  answered 429 for the three `python:*-bookworm` bases, so the build took them from `mirror.gcr.io` with
  `--build-context python:<tag>=docker-image://mirror.gcr.io/library/python:<tag>` (the Dockerfile is unchanged).
- The harness couldn't start a run from a published port, so I added the smallest support for it (harness issue
  #260): `run --adopt PORT_DIR` and `run --regate`. Every port is run as `runs/recheck-<name>` through
  `runs-notes/launch.sh <name>`: originals at the commit each CONFORMANCE.md names (`target/src/<lib>`), the
  shims from `pycompat/shims`, `--also-python 3.13`, `--dependents parse` for parse (the only one with a
  dependents list), `--strict-bindings --canaries canaries` for the shims, `--auth subscription --wait`.
- Step 2 is `launch.sh <name> --regate`: every gate, no agent session. Step 3 is the same command without
  `--regate`, which goes on from the whole port's fix loop.

## Re-gate before any fix (Python 3.12 and 3.13, every current gate)

Each port's full results are in `runs/recheck-NAME/control/regate.json` (not committed; the run dirs stay local).

### pc_format: 4 of 9 pass

| Gate | Result |
|---|---|
| self_comparison | PASS: no differences across 28858 calls to 13 APIs (14 calls not compared: the original timed out or crashed) |
| coverage | PASS: 99.2% |
| canaries | PASS: 42/42 hand-written planted bugs |
| integrity | FAIL: `Cargo.toml: strict bindings must build against the harness's PyO3: [patch.crates-io] pyo3 = { path = "/opt/pyo3-strict" }` |
| plain_replay, holdout_tests, differential_py3.13, rust_mutation | not run: the port can't be built until integrity passes |
| fuzz | PASS: no crashes in 13 targets, 120 s each |

The one real failure is the strict-PyO3 rule added after this port was made (#120-era strict bindings). Everything that needs a built port waits on it.

### pc_re: 4 of 9 pass

| Gate | Result |
|---|---|
| self_comparison | PASS: no differences across 71867 calls to 43 APIs |
| coverage | PASS: 100% |
| canaries | PASS: 39/39 hand-written planted bugs |
| integrity | FAIL: the same strict-PyO3 rule as pc_format (`[patch.crates-io] pyo3 = { path = "/opt/pyo3-strict" }` missing) |
| plain_replay, holdout_tests, differential_py3.13, rust_mutation | not run: the port can't be built until integrity passes |
| fuzz | PASS: no crashes in 7 targets, 120 s each |

The earlier audit's protocol-probe failures (copying a Match, pickling a Pattern, subclassing `error` with float or str arguments) sit in the differential, which can't run until the port builds; `runs/recheck-pc_re-stock` (stock PyO3) shows them in the meantime.

### pytimeparse: 11 of 13 pass

| Gate | Result |
|---|---|
| self_comparison | PASS: no differences across 33716 calls to 2 APIs; 6 not compared (original timed out or crashed) |
| coverage | PASS: 94.2% |
| canaries | PASS: 115/126 planted bugs (91%) |
| integrity, rust_quality, license, build | PASS |
| differential | FAIL: public surface: `timeparse.COMPILED_SIGN`, `COMPILED_TIMEFORMATS`, `MULTIPLIERS`, `OPT`, `OPTSEP` missing from the port (the module-level regex pieces and table the original exposes) |
| plain_replay | PASS: no calls to replay |
| holdout_tests | PASS: 60/60 |
| differential_py3.13 | FAIL: harness bug, not the port: the worker's guard refused 3.13's frozen `importlib.machinery`, so no port could start (#261, fixed in b76d8a0) |
| fuzz | PASS: 2 targets |
| rust_mutation | PASS: 38/38 Rust mutants caught |

### pc_datetime: 4 of 9 pass

| Gate | Result |
|---|---|
| self_comparison | PASS: no differences across 17911 calls to 34 APIs |
| coverage | PASS: 100% |
| canaries | PASS: 38/40 hand-written planted bugs (95%); 1 missed that no upstream test notices either |
| integrity | FAIL: the same strict-PyO3 rule as pc_format |
| plain_replay, holdout_tests, differential_py3.13, rust_mutation | not run: the port can't be built until integrity passes |
| fuzz | PASS: no crashes in 34 targets |

### pc_unicode: 4 of 9 pass

| Gate | Result |
|---|---|
| self_comparison | PASS: no differences across 62093 calls to 43 APIs |
| coverage | PASS: 100% |
| canaries | PASS: 37/38 hand-written planted bugs (97%) |
| integrity | FAIL: the same strict-PyO3 rule as pc_format |
| plain_replay, holdout_tests, differential_py3.13, rust_mutation | not run: the port can't be built until integrity passes |
| fuzz | PASS: no crashes in 43 targets |

### isodate: 10 of 13 pass

| Gate | Result |
|---|---|
| self_comparison | FAIL: APIs never called: `version.__version_tuple__`, `version.version`, `version.version_tuple` (the build-generated `version.py`, which the checks don't touch) |
| coverage | PASS: 97.8% |
| canaries | PASS: 139/144 planted bugs (97%) |
| integrity, rust_quality, license, build | PASS |
| differential | FAIL: 4 kinds of difference; the public-surface check finds `ISO8601_PERIOD_REGEX`, `STRF_DT_MAP` and `STRF_D_MAP` missing from the port and `TIME_REGEX_CACHE` a different kind of object |
| plain_replay | PASS: no calls to replay |
| holdout_tests | PASS: 278/280 (the 2 failures use private internals or mocks) |
| differential_py3.13 | FAIL: 165 kinds of difference: the vendored pc_re's keyword-argument error wording differs from 3.13's ("got an unexpected keyword argument"), docstrings differ by 3.13's dedent, and the same surface gaps |
| fuzz | PASS: no crashes in 10 targets |
| rust_mutation | PASS: 33/33 Rust mutants caught; 7 not viable |

(The 4 main kinds are confirmed from the signatures in `regate.json`'s `divergences`.)

The 3.13 wording belongs to pc_re, which isodate vendors: pc_re's fix comes first, then isodate's copy is refreshed. dateutil vendors pc_re too, on another session's branch; noted here, not changed.

### parse: 11 of 14 pass

| Gate | Result |
|---|---|
| self_comparison | PASS: no differences across 70884 calls to 52 APIs |
| coverage | PASS: 98.1% |
| canaries | PASS: 145/149 planted bugs (97%) |
| integrity, rust_quality, license, build | PASS |
| differential | FAIL: 19 kinds of difference. Protocol probes: subclassing `FixedTzOffset`, `Match`, `Result`, `ResultIterator`, `convert_first` and `int_convert` fails where the original allows it, and `copy.deepcopy` of a `Match` differs. Public surface: those six classes' `__init__` signatures differ, and `REGEX_SAFETY` and `dt_format_symbols_re` are missing |
| plain_replay | PASS: no calls to replay |
| holdout_tests | PASS: 113/115 (the 2 failures use private internals or mocks) |
| drop_in | PASS: 2 dependents, 480 tests; none fails with the port that passed with the original (it first failed on `uv` being out of `ubuntu`'s reach; see Environment notes) |
| differential_py3.13 | FAIL: 24 kinds: the same probes and surface, plus `parse`, `search` and `strf_date_convert` returning a different type on 3.13 for some inputs |
| fuzz | PASS: no crashes in 11 targets |
| rust_mutation | PASS: 38/38 Rust mutants caught; 2 not viable |

## Decided by the agent

- **Re-gates run with 3 GB per gate container** (`KEEP=PORTWRIGHT_GATE_MEMORY PORTWRIGHT_GATE_MEMORY=3g runs-notes/launch.sh NAME --regate`, keepalive started with the same). The gate pool is 40% of RAM (6.2 GB here) and the default gate is 6 GB, so only one gate container ran on the machine at a time: eight re-gates queued behind it with the load near 1 on 4 cores, and no agents run during a re-gate to use the other 60%. With 3 GB two gates run at once. Rejected: keeping 6 GB (re-gates were taking about 3 hours of queueing per gate round, and container restarts kept discarding them); 2 GB (three at once, but the PyO3 builds and the canary workers are more likely to hit the limit). A gate that fails with exit 137 or "Killed" is re-run at 6 GB before it counts.

## Environment notes

- `uv` was only in `/root/.local/bin`, which `ubuntu` can't reach, so the dependents gate failed with `Permission denied: 'uv'`; copied to `/usr/local/bin/uv`.
- The container restarted four times (about 01:30, 03:55, 12:34 and 13:09 UTC) and killed every run. The last two came the second a scheduled check-in woke an idle session: the container is reclaimed while no tool task is running, so detached runs only progress while a tracked watcher task keeps the session busy. #260's resumable re-gate keeps each finished gate, and `keepalive` relaunches the fix runs from their saved state. Keepalives run in one detached `nohup setsid` supervisor (one loop per run), since tool background tasks stop after two hours.
- `runs/recheck-pc_re-stock` is a diagnostic copy of pc_re's run with `strict_pyo3` off, to see the gates past the strict-PyO3 integrity failure. It is not republished. Its re-gate stopped once at `differential_py3.13` on a harness crash (#262) and was resumed. Result: 11 of 13 pass. With stock PyO3 the port builds, and the differential shows 4 kinds of difference (the protocol probes: copying a Match, pickling a Pattern, `error` subclass arguments) plus 60 kinds on 3.13; holdout tests 242/242, Rust mutants 39/39. pc_re's own fix run (strict PyO3) has since cleared the main differential: no differences across 71867 calls.

## What changed and why

(filled in per port)
