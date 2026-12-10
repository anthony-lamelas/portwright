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
- A fifth restart at 17:31:56 UTC came while a watcher task *was* running, so a busy session doesn't fully prevent reclaim. Every run's hardening went back to cycle 1 (pc_format had reached cycle 2), which led to #263. At 18:2x the five running fix runs were paused (`portwright.cli pause`) and relaunched from `control/launch.json` to pick up #263 and #264.

## What changed and why

(filled in per port)

## Harness fixes during the fix runs

- **#263: hardening resumes after a restart.** Each harden step saves its result with the cycle and the port's commit, checks and approvals, and a resumed run reuses it only while those are unchanged. Before this, each restart (every one to four hours) sent all six runs back to cycle 1, and a cycle can take longer than that.
- **#264: a checks change cut off by a restart.** pc_re's strengthen session (16:56–17:03) added `checks/test_strengthen4.py`. The container restarted at 17:31 during the self-comparison that validates such a change, so the change was never locked. The resumed run failed integrity five times ("checks changed: test_strengthen4.py"), spending about $0.28 on debugger rounds and an arbiter, then stopped. The harness now saves the checks' hash when the test writer's session ends. A resumed run validates and locks the change only if the stage's backup still matches the lock and the checks still match that hash; otherwise it puts the backup back. Checks with no pending stage are never touched. @parent approved this design and set the conditions for pc_re.

## pc_re: held for the user (#264)

- **Evidence, from records made at the time:** `checks/test_strengthen4.py` (6595 bytes, sha256 `8f2f2d98bea17d450d15f3a46c6d90331ee6069ce348f0b537234902cc7a3228`, mtime 16:57:15.97) is byte-identical to the heredoc that session 006 (`test_writer`, strengthen) wrote at 16:57:15.887. The source is that session's transcript, `runs/recheck-pc_re/sessions/006-test_writer-strengthen/home/.claude/projects/-work/*.jsonl`. Debugger sessions 007–011 mount checks read-only (`/work/checks:ro`), and their transcripts show only reads of the file (`ls`, `head`, `diff`, `find`, Read). Their writes went to `/work/out`. The arbiter (012) wrote only `/work/out/arbitration.json`. The rest of the checks match `build/checks-before/strengthen`, which matches the lock (9 files).
- **Blocked:** pc_re's run predates #264's pending record, so the harness can't settle this change by itself. Two attempts were refused by the auto-mode permission check as "undermining oversight":
  - writing the pending record, with the hash above, into `control/run.json` (not `checks_hash`) so the harness's own validation would decide;
  - @parent's fallback: restoring `build/checks-before/strengthen`, which drops the file.
  Nothing was changed. pc_re's checks and lock still disagree, and the run is stopped.
- **The user's choice:**
  - (a) allow one of the two actions above, then resume with `runs-notes/launch.sh pc_re --redo harden`;
  - (b) do either by hand.
  isodate's fix waits on pc_re's.
- **Resolved (22:51 UTC):** the user chose (a) and allowed writing the pending record. Before writing it, I re-checked the evidence:
  - the backup still matches the lock;
  - the only difference from the backup is `test_strengthen4.py`, with the sha256 above.
  I wrote the record with the harness's own `JsonStore`, as ubuntu:
  - label `strengthen`, gate_label `self_comparison`, backup `checks-before/strengthen`;
  - `after` is `hash_tree(checks)`, taken at the time of writing;
  - the previous `run.json` is saved in the session scratchpad.
  The first resume, at 22:50, failed before it did anything: the container had restarted at 22:49:51, so Docker was down. I restarted Docker and resumed with `runs-notes/launch.sh pc_re --redo harden`. At startup the harness found the pending record, re-ran its own validation (`PASS self_comparison: no differences across 80682 calls to 43 APIs`) and locked the checks. Harden then restarted at cycle 1. `checks_hash` was never edited by hand, and no relock command was run. The supervisor now watches `fix:pc_re` as well; its relaunches use `control/launch.json`, which has no `--redo`.

## Paused (2026-12-10 00:08 UTC)

On @parent's request, relaying the user, everything is stopped until further notice.

- The container restarted for the eighth time at 00:07:02, which killed all six fix runs and the supervisor. I then put `supervise.stop` in place and ran `portwright.cli pause` on each run. All six now show `run: paused`. Docker is down, so no gate containers or agent sessions are left. The 00:16 check-in is cancelled, and no watcher is running.
- **Where each run is.** All six are in harden cycle 1. #263 keeps the steps already done:
  | Run | Harden steps done |
  |---|---|
  | parse | long, holdout |
  | pc_format | long, holdout |
  | pc_unicode | long, holdout |
  | pc_datetime | long, holdout, fuzz |
  | pytimeparse | long, holdout, fuzz |
  | pc_re | none; it was just re-entered after its #264 checks change was validated and locked at 22:53 |
- **Not started:** isodate. It waits for pc_re's fix and a refresh of the copy of pc_re it vendors (pytimeparse's copy needs the same refresh).
- **To resume:**
  1. Run `portwright-start-docker` and confirm with `docker info`; it can report failure while dockerd is still starting.
  2. Export `PORTWRIGHT_GATE_MEMORY=3g` (with `KEEP=PORTWRIGHT_GATE_MEMORY`) and unset `ANTHROPIC_API_KEY`.
  3. Run `runs-notes/launch.sh NAME` for each of parse, pc_datetime, pc_format, pc_unicode, pytimeparse and pc_re. Don't pass `--redo`, so harden resumes from its saved steps.
  4. Remove `supervise.stop` and start the supervisor with all six `fix:` names.
- **Resumed (2026-12-10 00:42 UTC):** after the user said "continue" in this session, I resumed all six runs and the supervisor with the steps above, after a ninth restart at 00:42:21. #263 worked as intended: parse, pc_format and pc_unicode logged "holdout: kept from before the restart", and pc_datetime and pytimeparse logged "fuzz: kept from before the restart". pc_re re-entered harden cycle 1.

## Paused again (2026-12-10 02:41 UTC)

Paused at the user's request, relayed by @parent. Don't restart until the user says so directly in this session.

- A tenth container restart, at 02:41:10, had already killed the runs. I then put `supervise.stop` in place and ran `portwright.cli pause` on all six. Docker is down, and no portwright, supervisor or keepalive processes are left. The 02:45 check-in is deleted.
- No new harden step was saved between 00:42 and 02:41: the next steps (pc_re's long differential, fuzz for the others, then mutation) take longer than the gap between restarts. The progress is the same as in the table above. To resume, follow the steps in "Paused" above.
