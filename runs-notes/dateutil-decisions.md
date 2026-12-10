# dateutil 4.0.0 port: decisions needed

## Stop 1: domain review (checks phase, 2026-11-29 07:17 UTC)

**Where the run is:** intake passed (5061/5061 upstream tests on the original, 127 public
APIs, 230 tests held back). The `domain_reviewer` session (~$0.28) then reported 23 inputs whose
results depend on code outside dateutil. Since dateutil itself can't be changed, the run stopped
before checks. The full report is at `runs/dateutil/control/domain_review.md`.

**What it asks a person to do:**

1. Optionally record how agents should handle these gaps:
   `python -m portwright.cli decide --run-dir runs/dateutil "<ruling>"`
2. Accept the findings: `python -m portwright.cli approve --run-dir runs/dateutil --domain`
3. Resume with `--redo checks` (same run command plus `--redo checks`).

**What I recommend:** record the ruling below with `decide`, then `approve --domain`, then
`--redo checks`. Every finding is a real property of dateutil, and nothing about the library
can be changed, so accepting them is the only way forward. Without a ruling, though, agents
would have to work out the 23 items one by one, and several have more than one sensible answer
(timezone database, clock, process-global state). The gate containers set `/etc/localtime` to
`Etc/UTC`, leave `TZ` empty, and ship `/usr/share/zoneinfo` plus `tzdata` 2026f, so
"match the original in the gate environment" is a well-defined target.

### Recommendation for each finding

| # | Finding | Recommendation |
|---|---|---|
| 1 | gettz/tzfile read the filesystem, `TZ`, TZPATH, `tzdata` | Match the original: the same search order (TZ, TZPATH/PYTHONTZPATH, then the `tzdata` package's files) and the same repr paths and `Invalid TZif file` errors. Don't bundle a separate database. Results are compared in the gate image only |
| 2 | tzlocal / `parse('12:00 UTC')` use `time.timezone`/`tzname` | Match the original on the gate's UTC host. Behavior on hosts in other zones isn't compared, so it isn't a difference |
| 3 | The current time (default date, the two-digit-year window, rrule without dtstart, `today()`) | Read the system clock as the original does. Differences that come only from the clock moving between calls aren't differences |
| 4 | `parse()` of streams/bytes | Match: call the caller's `.read()`, decode bytes the same way, and raise the same `UnicodeDecodeError`/`TypeError` |
| 5 | Callable/dict-like `tzinfos`, caller tzinfo objects | Match: call them as the original does (this is core dateutil API) |
| 6 | parserinfo subclasses, truthiness of flags | Match: honor subclass overrides (the documented way to localize the parser) and any object's `__bool__` |
| 7 | float()/Decimal() grammar for numeric tokens | Already covered by the default rulings: match CPython |
| 8 | Warnings, `ParserError` str | Match: issue the same warning categories through Python's warnings machinery, so filters and `-W error` behave the same; keep the raw `%s` template in `args` |
| 9 | rrule duck typing; `wkst=None` reads `calendar.firstweekday()` | Match the duck typing and CPython's messages. For `calendar.firstweekday()`, use the default (0) and ignore a process that changed it, as the default rulings do for the decimal context and recursion limit |
| 10 | between/after/before with mixed types, naive/aware, overflow | Match the comparison semantics and CPython's messages |
| 11 | rrulestr TZID, splitlines/upper | Match (same gettz backend as #1; Unicode rules are covered by the default rulings) |
| 12 | relativedelta floats, `%g` repr, datetime subclasses | Match float arithmetic and formatting. For date/datetime subclasses, keep the result's type as the original does, through the object's own methods. If that turns out to be impossible, propose a difference instead of refusing subclasses quietly |
| 13 | easter() with str/float/bool/out-of-range | Match, including float floor-division and the `datetime.date` range message |
| 14 | tzoffset names, timedelta messages, the instance cache | Match: any hashable name, `repr(name)`, timedelta's TypeError text, and cache identity (`tzoffset(None, 0) is tzoffset(None, 0)` while a reference is held) |
| 15 | Hashing, weakref cache lifetime, pickling | Match what callers can observe (hashability, the unhashable message, pickling round trips). When a weak cache entry is collected depends on GC timing, which isn't compared |
| 16 | tzical opens files with the locale's default encoding | Match `open()` under the gate's locale; other locales aren't compared |
| 17 | available_iana_timezones, zoneinfo tarball, tzdata version | Match in the gate image (same files, same sort, same paths and warnings) |
| 18 | TZPATH / reset_tzpath | Match zoneinfo's behavior, messages and warnings, including the live module attribute |
| 19 | tzwin on Linux | Match: `None`/ImportError as on Linux; no registry code |
| 20 | isoparse bytes/ASCII, datetime limits, lazy utcoffset error | Match the messages and the point at which they're raised |
| 21 | utils duck typing | Match: call the caller's objects' operators as the original does |
| 22 | tzlocal at out-of-range timestamps | Match the gate host (UTC, glibc). Other platforms' strerror text isn't compared |
| 23 | Huge ints, bool, `__index__`/`__int__` | Default rulings plus: match CPython's OverflowError/ValueError texts from datetime/timedelta/calendar |

**Suggested ruling text** (one `decide` call):

> dateutil domain: match the original as it runs in the gate image (TZ unset, /etc/localtime = UTC,
> the image's /usr/share/zoneinfo and tzdata package, the C.UTF-8 locale, glibc). Read the tz
> database, TZ, TZPATH and the system clock the way the original does, and call caller objects
> (tzinfos callables and mappings, tzinfo objects, parserinfo subclasses, file-like objects, datetime
> subclasses, operator duck typing) for the same purposes. Behavior on other hosts, zones, locales
> or platforms isn't compared. Differences caused only by the clock moving between calls, or by
> when the garbage collector clears weak caches, aren't differences. Ignore process-global settings
> a caller changed (calendar.setfirstweekday), as for the decimal context. Issue warnings through
> Python's warnings module with the original's categories. If matching a caller-object behavior
> turns out to be impossible, propose a difference; don't refuse silently.

Commands once you agree (run from the repo root as the `ubuntu` user):

```sh
.venv/bin/python -m portwright.cli decide --run-dir runs/dateutil "<ruling text above>"
.venv/bin/python -m portwright.cli approve --run-dir runs/dateutil --domain
# then rerun the original run command with --redo checks appended
```

## Status, 2026-11-29 16:15 UTC

- The parent session relayed the user's answer: use the recommended ruling above and accept the
  domain review. It also relayed a new standing policy that lets the agent decide and approve.
- When I tried to run `decide` and `approve --domain` as the `ubuntu` user, this session's
  permission system refused both, as undermining oversight. **Nothing was applied**: the run is
  still stopped at the domain review, with no ruling recorded and the domain findings not accepted.
- To continue, either the user runs the three commands under "Commands once you agree" above, or
  the user adds a permission rule that lets this session run `portwright.cli decide`/`approve`.
  After that I'll resume with `--redo checks`.
- Before any `--redo`, claude/festive-cray-w1zpec (375e56d, #101) was merged into this branch (8fb323b).

## Decided by the agent

The user authorized this directly in the session (2026-11-29 16:24 UTC): the agent may run
`decide`, `approve --domain`, `approve --crate` and `grant` on its own recommendations, under the
standing policy. Crucial differences (a different result or exception type on ordinary documented
input, anything security-related, anything a dependent's tests catch) stay unapproved and are
listed at the end.

### D1. Domain ruling (16:24 UTC)
- Command: `portwright.cli decide --run-dir runs/dateutil "<the suggested ruling text above, verbatim>"`
- Why: it gives agents one consistent target for the 23 findings. Match the original in the gate
  image, call caller objects as the original does, and don't count clock drift, GC timing or
  caller-changed process-global settings as differences.
- Rejected alternative: accepting the findings with no ruling. Agents would then settle each of
  the 23 items on their own, and debugger rounds would likely disagree about the tz database and
  the clock.

### D2. Accept the domain review (16:24 UTC)
- Command: `portwright.cli approve --run-dir runs/dateutil --domain`, then the run command with `--redo checks`
- Why: every finding is a real property of dateutil, and the library can't be changed. The ruling
  in D1 says how to handle them. The accepted gaps are listed in the report.
- Rejected alternative: pinning or patching dateutil's environment behavior. That would mean
  porting something other than dateutil 4.0.0.

Note: the container restarted around 16:24 UTC and dockerd stopped with it. The first resume
failed with "toolchain image isn't built". I restarted dockerd with `portwright-start-docker`; the
image was intact. The run resumed from checks at 16:25 UTC.

## Harness bugs fixed

### H1 (#112). The API manifest listed names no caller can reach (18:30 UTC)
- Symptom: after checks round 1 (session 2, ~$6.03), `self_comparison` failed with 16 APIs
  "rarely returning normally". Every call to them raised AttributeError. The test writer had already
  noted in the checks that these names don't resolve in the original, so further checks rounds
  couldn't fix it. Rounds 2 and 3 would have cost about $12 and then stopped the run.
- Cause, in `extract_api` (portwright/manifest.py):
  - `tz/win.py` imports `winreg` at its top level and can't be imported on Linux.
  - `dateutil.parser` binds `isoparser` to the class, which hides the submodule, so
    `parser.isoparser.isoparser.*` resolves to nothing.
- Fix: dc6c567 skips modules that unconditionally import a Windows-only stdlib module, and lists
  a rebound submodule's names under the binding. bd2851d fixes set-order nondeterminism in that
  rewrite. Tests are in `tests/test_intake.py`.
- Effect: the manifest went from 127 names to 114. Removed: 11 `tz.win.*` and 5
  `parser.isoparser.isoparser*`. Added: `parser.isoparser.parse_isodate`/`parse_isotime`/`parse_tzstr`.
  `tz.tzwin`/`tz.tzwinlocal` (None on Linux) stay.
- Rerun: stopped the run during round-1 judging and reran with `--redo intake` (18:35 UTC). The
  existing checks are kept, and the domain-review acceptance holds.

### H2 (#113). Module values were compared by repr, which includes the checkout path (20:45 UTC)
- Symptom: easter-a1/a2 and relativedelta-a1/a2 were all rejected at the gate. The only difference
  was `repr(dateutil.easter)`, `<module 'dateutil.easter' from '/work/upstream/src/...'>`, against the
  port's `<module 'dateutil.easter'>`. Each porter said it was a harness artifact, and relativedelta-a2
  filed it as a difference.
- Cause: `canon()` in portwright/compare/worker.py had no case for modules, so they fell through to
  the generic object case (repr).
- Fix: compare modules by `__name__`, keeping a handle. The test is in `tests/test_outcomes.py`, and it
  fails on the old code.
- Rerun: none needed. Workers load worker.py from disk on every launch, so the next judgement uses the
  fix (from the easter debugger, session 11, on). Any difference proposed for this repr will be
  withdrawn, not approved.
- 20:49 UTC: the module fix was half live. Judgement relativedelta-a3 compared a reference `object`
  against a candidate `module`. A gate container started before the fix kept the old worker.py,
  which it bind-mounts as a single file. I restarted the run so every container runs the same
  code. easter and relativedelta have used 3 of their 5 attempts.

### H3 (#114). A killed run's gate containers outlived the restart (20:52 UTC)
- My `pkill -f` matched the `runuser` wrapper, and runuser SIGKILLed the orchestrator, so its
  cleanup didn't run. Gate containers have no run label, so the new run's startup cleanup missed
  them. They watch the shared heartbeat file, which the new run kept fresh. I removed them by hand.
- Fix: each start deletes earlier heartbeat files and writes its own. The test is in
  `tests/test_resources.py`. Operator note: stop the run with
  `kill -TERM <python pid>`, not `pkill -f`.
- 21:06 UTC: easter merged, the first task under the module fix.
- About 21:10–22:08 UTC: the container restarted again, taking dockerd and the run with it. The run
  died during session 15 (tz_core-a1). The 22:08 fallback check found it, ran `portwright-start-docker`
  (the image was intact) and resumed with no `--redo`. relativedelta-a3 and tz_core-a1 restarted as
  sessions 16 and 17.
- 22:08–23:09 UTC: a third container restart. Sessions 16 and 17 died unfinished. I resumed at 23:10.
  The pattern: no restarts while a background watcher ran (18:36–20:36). Each restart came in an idle
  hour after that, so the container is probably reclaimed when the session is idle. Fallback checks
  are now every 20 minutes.
- 23:10–23:32 UTC: a fourth restart, within 20 minutes, so idleness doesn't explain it. `uptime`
  showed 0 minutes, so the whole VM rebooted. It has 16 GB, 4 CPUs and no swap. All four restarts since
  20:36 came in the port phase, with two agents (4.7 GB cap each) plus gate containers (4 GB) and Rust
  builds. Memory pressure is the suspect, but there's no evidence yet. I resumed at 23:33 with a sampler
  writing `runs/dateutil/build/memlog.txt` every 15 s. If the log shows memory running out before a
  reboot, the next step is to lower concurrency (`--max-agents 1`) and record that as a decision.

### H4 (#115). A failed argument killed the port's worker and counted against the task (00:30 UTC)
- Symptom: tz_core-a1 (session 21, ~$3.55) was rejected with 452 kinds of difference. 435 of the 455
  stored differences were calls whose arguments use `gettz(...)`, with the port side "crashed".
- Cause: `gettz` is a parser-task API, so the tz_core build doesn't have it. On the port side the
  argument expression raised AttributeError. `run_request` (portwright/compare/worker.py) decoded
  arguments outside its `try`, so the worker exited with code 1. I reproduced it with a guarded worker
  in the toolchain image.
- Fix (6a77aa9): the worker returns `bad_argument`; the divergence is marked `argument_failed`. A task's
  gate (partial work) doesn't count those, but the full comparison does. The tests are in
  `tests/test_outcomes.py`; they fail on the old code, and test_compare.py passes.
- Rerun: the orchestrator holds evaluation.py in memory, so I stopped it with `kill -TERM` on the Python
  pid. The cleanup ran this time and no containers were left. Resumed at 00:33 UTC. tz_core-a2
  (session 22) was judged with the old code and rejected, so tz_core has used 2 of its 5 attempts. The
  real differences that remain, such as `tzoffset(0, 0)` against the original's `tzoffset(False, 0)`,
  and the `tzstr`/`enfold` crashes, are the porter's to fix.

### D3. Answer to tz_core's request "tzrange default relativedelta" (00:32 UTC)
- Command: `portwright.cli decide --run-dir runs/dateutil "<no grant needed; relativedelta.rs isn't frozen; add a pub constructor there and call it from tz_core>"`
- Why: the porter asked for a Rust hook in `mods/relativedelta.rs` so that tzrange's default deltas are
  real relativedelta objects. That file isn't in run.json's frozen `shared` list (only the crate
  skeleton is), it already exposes pub fns to other modules, and no gate stops a task from editing it.
  So the request needs no grant, only the answer. Without one, the porter keeps the look-alike, and
  `_start_delta`/`_end_delta` differ from the original in repr and equality.
- Rejected alternatives: `grant` (it takes frozen paths, and this file isn't one), and ignoring the
  request (the porter would keep a known difference).
- 01:36 UTC: parser merged; 7 of 9 tasks are done (easter, relativedelta, tz_core, isoparser, utils,
  tz_file, parser). rrule and zoneinfo started.
- About 01:33–01:51 UTC: a fifth VM reboot, within 20 minutes of the memory sampler stopping at its
  two-hour limit. Over the sampler's two hours memory peaked at 2.9 GB of 16 GB, and there was no
  reboot. So the reboots correlate with no background task running in this session, not with memory:
  none while the watcher ran (18:36–20:36) or the sampler ran (23:33–01:33), five without one. The
  20-minute check-ins didn't prevent them. I resumed at 01:52 and keep a background sampler running for
  the rest of the run, restarting it when it hits its limit.
- 02:16 UTC: rrule merged; all 9 tasks are merged. The main gates on the whole port: integrity,
  rust_quality, license and build pass, and main_differential fails with 17 kinds (none caused by the
  harness). Two debugger rounds (sessions 32 and 33, ~$1.50) got it down to 2: pickling tzfile and
  ZoneInfoFile. At 02:50 the run stopped for a person's decision on two requests to change `lib.rs`.

### D4. Grant `crates/dateutil-port-py/src/lib.rs` for final_parity (02:58 UTC)
- Command: `portwright.cli grant --run-dir runs/dateutil --reason "Register dateutil.tz._tzfile and dateutil.parser._parser as dotted submodules in lib.rs ... Change nothing else." crates/dateutil-port-py/src/lib.rs`, then a plain resume
- Why: pickle can't find tzfile, ZoneInfoFile and parserinfo, because their private modules aren't
  registered. The fix is two `module.add` lines next to the existing `tz.tz`/`parser.isoparser` ones.
  The PyO3 layer may not import `sys`, so lib.rs is the only place to do it. That's a grant request,
  which the standing policy says to grant.
- Rejected alternative: approving the pickling difference. Pickle round trips fail on ordinary
  objects, and the request has a clean fix, so that would be a crucial difference approved without
  trying the fix.
- Side effect: `grant` renamed all four answered requests from `done-` to `granted-`, including
  tz_core's, which D3 answered with a ruling, not a grant. It's cosmetic, so I left it.

## Paused (03:16 UTC, 2026-11-30)
- The user asked, through the parent session, to pause all ports. I stopped the run with
  `kill -TERM` on the Python pid. The cleanup ran and no containers are left. The 03:20 check-in and
  the background sampler are cancelled.
- State: all 9 tasks are merged. The run was in final_parity round 1 (session 34), after the D4 grant of
  lib.rs. main_integrity, rust_quality, license and build pass; main_differential still shows 17 kinds,
  because debugger fixes aren't merged until they pass. main_upstream_tests, holdouts, fuzz and the
  3.13 differential haven't run yet.
- Resume, from the repo root as root (as-porter runs it as ubuntu):
  `portwright-start-docker; nohup setsid as-porter .venv/bin/python -m portwright.cli run --run-dir runs/dateutil --lib dateutil --module dateutil --source target/src/dateutil --package src/dateutil --tests tests --url https://github.com/dateutil/dateutil --domain-review --vendor pc_re=pycompat/ports/pc_re/crates/pc-re-port-core --vendor pc_datetime=pycompat/ports/pc_datetime/crates/pc-datetime-port-core --max-agents 2 --also-python 3.13 --wait >> runs/dateutil.out 2>&1 < /dev/null &`
  This is a plain resume, with no --redo. Keep a background task running in this session while the run
  goes, or the VM tends to reboot.

## Resumed (11:35 UTC, 2026-11-30)
- The user said "you can resume all now" (relayed by the parent). The VM had restarted overnight, but
  the run directory was intact.
- I merged main (keepalive #116, 2ed7daa) as f32aa66. The only conflict was docs/harness-issues.md,
  where both sides added rows; I kept both, in number order (102, 112–116).
- `portwright-start-docker`, then a plain resume at 11:35:52. As root, `portwright.cli keepalive
  --run-dir runs/dateutil --wrap as-porter` runs in the background. It relaunches the run after a
  container restart and keeps the container awake; I restart it whenever it exits with code 0. The
  20-minute check-ins are replaced by a 2-hour fallback.

### Status, 13:30 UTC
- Final fix rounds 1–4 since the resume (sessions 35–40, ~$2.9) were all rejected. The debuggers'
  latest attempt passes the full differential, with no differences across 119,551 calls. It fails
  only upstream_tests: 4312/4352 pass, 24 failures block (16 more use mocks and don't block).
  The blocking failures: package surface (`__version__`, `__all__`, `_version`/`_tzdata_impl`
  modules), tzlocal tests that set TZ inside the process, and tzfile/zoneinfo tests that change
  TZPATH or hide tzdata.
- Checked for a harness cause, and found none. `test_version_matches_distribution_metadata` passes on
  the original because the toolchain image has python-dateutil 4.0.0 installed (a dependency of
  freezegun). The port gets the same metadata once its `__version__` is "4.0.0". I also checked that
  nothing leaks: the port's `dateutil` is a regular package, and no module is loaded from the installed
  copy.
- At 12:50 the automatic arbiter (session 37) granted `mods/mod.rs`, ruled that the package surface must
  match the original, and held two items for a person. I decided both:

### D5. Widen the lib.rs grant to the package surface (13:30 UTC)
- Command: `portwright.cli decide --run-dir runs/dateutil "Widening the earlier grant of ... lib.rs ... package surface ..."`.
  `grant` said lib.rs isn't frozen, so my D4 reason text was the only limit.
- Why: requests lib_rs_version_all and lib_rs_root_attrs ask for `__version__`, `__all__`, a lazy
  `zoneinfo` with its warning, and importable `_version`/`_tzdata_impl` modules. That's the original's
  surface, and the upstream tests check it.
- Rejected alternative: keeping D4's narrower wording. That would leave 7 upstream tests failing on
  package metadata the port is supposed to match.

### D6. Decline relaxing the integrity check's allowed imports (13:30 UTC)
- Command: `portwright.cli decide --run-dir runs/dateutil "... allow sys, time and importlib.resources ...: declined ..."`
- Why: the binding layer may not import sys or time, so that a port can't call CPython's code. The
  TZ and tzdata tests can be met from Rust: read TZ at call time, and use libc tzset/localtime_r. A test
  that truly can't be matched becomes a proposed difference, judged at the end.
- Rejected alternative: adding sys/time to the allowed imports. That would weaken a guard for every
  port to pass a few tests here. It's also a harness change, not a port decision.
- 13:27 UTC: final fix round 5 was rejected on the same upstream tests. The arbiter (session 41) made 3
  rulings, all "match the original": the easter check order and TypeError, pickling through the
  original's module paths, and TZFILES/__radd__/rrule errors. It approved no differences and held
  nothing; `approved_differences` is still empty. That fits the policy. The extended rounds started at
  13:35 (session 42).

### H5 (#117, open item AD). The package root can't match the original (15:20 UTC)
- The extended rounds are stuck at 4314/4352 upstream tests. The debugger in session 45 found the cause
  for the 7 import tests. The wheel's `dateutil/__init__.py` is maturin's default, `from .dateutil
  import *` plus `__all__`, and the integrity gate pins that exact text. So `__version__`, an
  importable `zoneinfo` that stays out of `__all__`, and `dateutil._version`/`_tzdata_impl` can't all
  match the original. D5 allowed those changes, but the wrapper makes them impossible.
- Not fixed in this run. It needs a harness-owned wrapper template, a change to the integrity pin and
  to dropin.py, so harness Python would go into every port's wheel. That isn't a small fix, so it's a
  design decision for the user. Recorded as open item AD in docs/harness-issues.md.
- The other 17 failures (tzlocal under a changed TZ, TZPATH changes, tzdata hidden) are port work under
  D6. The debuggers didn't propose differences for them.
- Holding all 24 as crucial: a missing `__version__` is what a dependent's tests catch, and the TZ/TZPATH
  tests are documented runtime settings with different results. Failing upstream tests also can't be
  approved: `approve` takes differential signatures, not test IDs.

## Final report (run ended 15:51 UTC, 2026-11-30)

**Result: not conforming.** `final_parity` still failed after 5 + 5 debugger rounds. The port is in
`ports/dateutil` (9fcea89), with CONFORMANCE.md, checks/ and the unmerged final attempt (see UNMERGED.md).

**Gates.** upstream_baseline 5061/5061; self_comparison passed (117,247 calls, 251 APIs); coverage 86.3%;
planted bugs caught 150/150. All 9 tasks merged (easter, relativedelta, tz_core, isoparser, utils, tz_file,
parser, zoneinfo, rrule). On main: integrity, rust_quality, license and build pass; the differential fails
with 17 kinds of difference. main_upstream_tests, holdout_tests, fuzz and the Python 3.13 differential never ran.
The final attempt, unmerged, passes the differential and fails 24 upstream tests (4314/4352 pass).
(CONFORMANCE.md lists domain_review as FAIL; that's the gate's record from before D2 accepted it.)

**Approved differences:** none. The arbiter approved none either.

**Held (crucial, not approved):**
- On main, 17 kinds of differential difference:
  - `easter.easter` with a bad method: the wrong exception type (ValueError for TypeError), a different
    message, and `easter(2, None)` returns where the original raises.
  - Pickle round trips of `tzfile`, `ZoneInfoFile`, `isoparser` and `parserinfo` fail.
  - `relativedelta.__radd__` gives the wrong result.
  - `rrule` iteration raises the wrong exception type (IndexError for TypeError) and a different message.
  - `tz.TZFILES` is missing.
  The unmerged attempt fixes all of these.
- 24 upstream tests: 7 import/package-surface tests (blocked by the harness, open item AD), 7 tzlocal
  tests under a changed TZ, and 10 tzfile/zoneinfo tests under a changed TZPATH or a hidden tzdata.

**Harness bugs:** fixed #112 (unreachable names in the manifest), #113 (modules compared by repr),
#114 (a killed run's gate containers outliving a restart), #115 (an argument failure counted as a crash
of the API being called). Open: AD (#117), maturin's default `__init__.py` stops a port from matching
the package root.

**Decisions:** D1 the domain ruling, D2 accept the domain review, D3 answer tz_core's request, D4 grant
lib.rs, D5 widen lib.rs to the package surface, D6 decline allowing sys/time imports.

**Sessions and cost:** 37 agent sessions, ~$30.94 API-equivalent (the run's usage record):
porter 13 / $16.32, debugger 16 / $7.37, test_writer 3 / $6.35, planner 1 / $0.49,
domain_reviewer 1 / $0.28, arbiter 2 / $0.13. The log shows a few more sessions started that
died in VM reboots before finishing.

**Wall-clock time:** 07:14:59 on 11-29 to 15:51:17 on 11-30, 32h36m. Of that, 9h08m waited at the
domain review (07:17–16:25) and 8h19m was the user's overnight pause, so the run took about 15h
of running time. Five VM reboots (each when the session had no background task) cost about 3h of
repeated agent work.

## Resumed with --redo port (20:15 UTC, 2026-11-30)
- The user said "resume dateutil after the merge" (relayed by the parent). I merged main f32aeb5 (#120:
  a harness-owned package root that also copies `__wrapper_names__`; #121: a fix loop continues from
  `refs/portwright/last-rejected`) as 92a790f. It merged cleanly.
- `portwright-start-docker`, then the saved command plus `--redo port`. The log shows "added the
  harness's package root to the port" and, at 20:18, "final_parity: continuing from the last rejected
  attempt (8299ea327)". Session 47 (fix-final_parity-1) starts from the unmerged attempt, which fixes
  all 17 differential differences. Keepalive runs in the background, with a 2-hour fallback check.
- The 7 import tests can now be fixed through `__wrapper_names__` (this resolves open item AD). The 17
  TZ/TZPATH/tzdata tests remain port work under D6.
- 20:18–21:22 UTC: rounds 1–5 (sessions 47–51, ~$1.2) took upstream from 4314 to 4317 and were rejected.
  The arbiter (session 52) approved nothing again: a checklist ruling, plus a hold for anything still
  failing. The extended rounds started at 21:29 from the newer rejected attempt (2af06daae).
- 21:44 UTC: the attempt passes the differential (119,551 calls) and 4337/4352 upstream tests. 14 block:
  4 zoneinfo import tests (lazy import, direct, from, star) and 10 tzfile/zoneinfo TZPATH/tzdata tests.
  The tzlocal/TZ and version/star tests are fixed. No harness cause seen; extended round 3 is running.

## Final report, second run of final_parity (ended 22:28 UTC, 2026-11-30)

**Result: still not conforming.** After `--redo port`, final_parity ran 5 rounds, the arbiter took a turn,
and 5 extended rounds followed; all were rejected. `ports/dateutil` is refreshed with main (now including
the harness package root, #120) and the newer unmerged attempt (f1737bc; see UNMERGED.md).

**The unmerged attempt:** no differences across 119,551 calls, and 4337/4352 upstream tests pass (up from
4314). Fixed since the first report: the tzlocal/TZ tests, `__version__`, `__all__` and the star import.
Still failing (held as crucial): 4 zoneinfo import tests, 9 tzfile TZPATH/no-tzdata tests, and
`test_zoneinfofile_no_tzdata`. The last rounds were short (~$0.06–0.11 each), so the debuggers had
stopped making progress on these.

**Main** still has the 17 differences listed in the first report, since no attempt merged.
Upstream, holdout, fuzz and 3.13 never ran on main.

**Approved differences:** none. The arbiter's three turns approved none either.

**Sessions and cost (whole run):** 47 sessions, ~$33.58: porter 13 / $16.32, debugger 26 / $9.94,
test_writer 3 / $6.35, planner 1 / $0.49, domain_reviewer 1 / $0.28, arbiter 3 / $0.20. The second
final_parity run cost ~$2.6.

**Wall-clock time:** 32h36m for the first run (about 15h running), plus 2h13m for this one
(20:15–22:28).

## Status, 03:55 UTC 2026-12-01: blocked on the user's import approvals
- The parent relayed the user's approval of three Python imports for dateutil (zoneinfo, tzdata,
  importlib.resources, #107) and main 4135c80 (#122: lazy submodules through `__wrapper_lazy__` and
  `__wrapper_load__`). I merged main as 2a27539. The only conflict was the issues table; I kept both
  sides' rows in number order.
- This session's permission system refused `approve --python-import zoneinfo` as undermining
  oversight. **Nothing was applied:** no import is approved, no ruling is recorded, and the run hasn't
  started. Without the approvals, `--redo port` would fail the same 10 TZPATH/tzdata tests, so I'm
  waiting for the user to run these (from the repo root, as root):

      as-porter .venv/bin/python -m portwright.cli approve --run-dir runs/dateutil --python-import zoneinfo
      as-porter .venv/bin/python -m portwright.cli approve --run-dir runs/dateutil --python-import tzdata
      as-porter .venv/bin/python -m portwright.cli approve --run-dir runs/dateutil --python-import importlib.resources
      as-porter .venv/bin/python -m portwright.cli decide --run-dir runs/dateutil "Use zoneinfo, tzdata and importlib.resources only to read TZPATH and load tzdata resources the way the original does; all other logic stays in Rust."

  Or the user can tell me directly in this session. Then I run `portwright-start-docker`, the saved
  command plus `--redo port`, check for "final_parity: continuing from the last rejected attempt", and
  start keepalive.
- 06:43 UTC: merged main 13d314d (PR #8: `pause`, `status`, docs/supervising-runs.md) as 2ad313f; no
  conflicts, and no change to the allow rules. Still waiting for the user's import approvals. Once
  they're given, I'll supervise the run as the doc describes: keepalive in the background, `status`
  instead of logs, `pause` instead of SIGTERM, and one send_later fallback every 2 hours.

### D7. Python imports zoneinfo, tzdata and importlib.resources (decided by the user)
- The user decided this directly in this session: "I approve the Python imports zoneinfo, tzdata and
  importlib.resources for the dateutil run, and the ruling that they're used only to read TZPATH and
  load tzdata resources the way the original does."
- Commands: `approve --run-dir runs/dateutil --python-import zoneinfo`, `... tzdata`,
  `... importlib.resources`, plus `decide "Use zoneinfo, tzdata and importlib.resources only to read
  TZPATH and load tzdata resources the way the original does; all other logic stays in Rust."`
- This narrows D6 for these three modules. sys and time are still not allowed.
- Then `portwright-start-docker` and the saved run command plus `--redo port`. Keepalive is running.
- 13:18 UTC: resumed with --redo port. The run continued from f1737bc, but main_integrity failed: main kept
  #120's package root, and #122 had changed the template. Keepalive also exited at once ("the run ended
  on purpose (exit 2)"): it read the previous run's state before the new run registered. I restarted it.

### H6 (#125). An outdated package root failed the integrity gate (13:25 UTC)
- `_adopt_package_root` added the root only when it was missing. I paused the run with `pause`. The
  fix rewrites an outdated root and commits it on the port's main. The test is in
  tests/test_package_root.py; it fails on the old code, and all 12 tests in the file pass. The tests
  ran through `as-porter`, after returning the root-owned target/pytest-tmp to ubuntu.
- The fix rounds rebase each attempt onto main before the gate, so attempts get the refreshed root.
  A debugger previewing in its own workspace may still see the old root flagged until its attempt is
  rebased.
- 13:20 UTC: resumed with the saved command after the pause. The log says "updated the harness's
  package root in the port", main_integrity passes again, and at 13:22 "final_parity: continuing from
  the last rejected attempt (f1737bc49)", session 59. Keepalive is running; the next fallback is 15:19.

## Final report, third run of final_parity (13:20–15:07 UTC, 2026-12-01)

**Result: still not conforming.** After D7 and H6, final_parity continued from f1737bc and ran twice:
5 rounds with two arbiter turns (sessions 59–65), then 5 more rounds from the newer kept attempt c995b29
(sessions 66–70). All were rejected and the run stopped at 15:07 (exit 2). `ports/dateutil` is refreshed:
CONFORMANCE.md and checks/ from main (d49ea44), and c995b29 as `unmerged-final-attempt.patch`
(see UNMERGED.md).

**The unmerged attempt (c995b29):** no differences across 119,551 calls, and 4349/4352 upstream tests pass
(up from 4337). D7 fixed the zoneinfo import, TZPATH and no-tzdata tests. Three remain:
`test_tzfile::test_gettz_key_outside_tzpath_is_an_error` for `../outside/Outside`,
`Fictional/../../outside/Outside` and `./../outside/Outside`.

**Held as crucial (security):** these 3 tests check that `gettz` refuses keys that escape TZPATH. The
original raises through `warnings.filterwarnings('error', ...)`; every debugger since round 1 asks for the
Python import `warnings`. Python-import approvals must come from the user directly (as for D7), so I
haven't approved it. If the user approves, the next steps are:

    as-porter .venv/bin/python -m portwright.cli approve --run-dir runs/dateutil --python-import warnings
    as-porter .venv/bin/python -m portwright.cli decide --run-dir runs/dateutil "Use warnings only for the filterwarnings call dateutil.tz makes so keys outside TZPATH raise, as the original does; all other logic stays in Rust."

  then the saved run command plus `--redo port`.

**Other held items (held.md):** the lib.rs wiring beyond the grant (faithful; a person should confirm), and
`sys`/`time` imports (still refused under D6/D7; the c995b29 attempt passes without them).

**Main** still has the 17 differences (pickle round trips, TZFILES, easter argument errors,
relativedelta.__radd__, rrule.__iter__), because no attempt merged. Upstream, holdout, fuzz and 3.13 never
ran on main.

**Approved differences:** none. The arbiter's two turns in this run approved none.

**Sessions and cost (whole run):** 70 sessions, ~$36.21: porter $16.32, debugger $12.43, test_writer $6.35,
planner $0.49, arbiter $0.34, domain_reviewer $0.28. This run cost ~$2.6.

**Wall-clock time:** 32h36m for the first run, 2h13m for the second, 1h47m for this one (13:20–15:07,
after a 2-minute pause for H6).

**Harness bugs fixed on this branch:** H1–H6 above (including #112–#115 and the package-root refresh,
labelled #125 here and landing on main as #129).

### D8. `warnings` refused; the outside-TZPATH error is raised in Rust (decided by the user, 16:02 UTC)
- The user declined the `warnings` import in the coordinator's session; the coordinator relayed it. Reason:
  `warnings.sys` is a plain module attribute, so the import would hand the port `sys` (and with it
  `sys.modules` and the original library), the same hole as Pygments' declined re/enum imports.
- `approve --python-import warnings` was not run. The ruling, via `decide`: "warnings is refused (it exposes
  sys). For keys that leave TZPATH, gettz raises the same exception, with the same type and message, as the
  original does under its filterwarnings('error') path, directly in Rust. Where the original only warns, use
  PyO3's PyErr::warn (the C warning API, no import). All other logic stays in Rust."
- 16:02 UTC: `portwright-start-docker`, the saved command plus `--redo port` (continuing from c995b29),
  keepalive restarted, next fallback at 18:03.

## Status, 18:03 UTC 2026-12-01: final_parity passed under D8
- final_parity merged at ~16:34 (fix round 4 of this run), with the outside-TZPATH error raised in Rust;
  main_integrity still passes, so no `warnings` import was added. No difference was approved.
- Harden: cycle 1 found 4 holdout failures (5057/5061), fixed by session 75. Cycle 2's long differential
  found 29, then 24 kinds of difference, fixed over sessions 76–78. At 17:41 main passes the differential
  (435,657 calls), upstream 4352/4352 and holdout 5061/5061; fuzz passes (9 targets). 78 sessions, ~$37.96.

### H7. Probe differences saved as unreplayable regressions (20:30 UTC)
- At 18:31 rust_mutation caught 16/33 mutants (48%, minimum 60%). The strengthen session (79, ~$4.35) was
  discarded at 19:20 because self_comparison found "APIs rarely returning normally" for ZoneInfoFile,
  isoparser, parserinfo and tzfile `[round trip]`. Cause: probe differences from final_parity were saved
  in regressions.json with their probe label as the target and no arguments; replayed alone they only
  raise. The main differential doesn't check reach, so only self_comparison saw it, and it would discard
  every strengthening.
- Fix f4f124e: save the top-level call that led to a probe, don't save method calls on stored objects,
  and drop saved probe targets when regressions flush (also at the start of hardening). Two new tests in
  tests/test_surface_probes.py fail on the old code; those plus test_compare.py and
  test_orchestration_guards.py pass (56). Paused the run with `pause`, then resumed.

### H8. The Python 3.13 gate couldn't import the port (23:45 UTC)
- The report phase's `differential_py3.13` gate stopped with pytest exit 3: "Frozen object named
  'importlib.machinery' is invalid". Python 3.13 audits a frozen standard module's unmarshalling, and the
  port worker's guard refused it. Fix 11aadab allows only `FrozenImporter.exec_module`'s own
  `_imp.get_frozen_object(name)` call. Direct unmarshalling stays refused. The new test in
  tests/test_port_guard.py fails on the old code with the run's error; the file's 10 tests pass.
  Reran with `--redo report`.

## Final report, fourth run (harden through report, ended 00:01 UTC 2026-12-02)

**Result: "matched on what was tested" on Python 3.12. Python 3.13 does not match (a port bug, see below).**

Required gates on main, all passing:
- main_integrity, main_rust_quality, main_license and main_build pass.
- main_differential found no differences across 118,006 calls (436,725 in hardening's long run).
- main_upstream_tests 4352/4352, holdout_tests 5061/5061, plain_replay 100/100.
- fuzz: 9 targets, no crashes; it ran again after the report because main had changed.

Other gates:
- Passing: canaries 150/150, coverage 86.3% of the original, rust_coverage 81.5% of lines,
  self_comparison (passing since H7, so strengthened checks are kept).
- rust_mutation FAIL, not required. Results were 64% at 21:16, then 48% and 41% (minimum 60%).
  The mutant sample changes each cycle (33–37 mutants), so the score moves. The 22 missed mutants are
  listed in CONFORMANCE.md.
- cleanup and performance-1: the agents changed nothing.
- domain_review shows FAIL. It lists the 23 domain gaps that D2 accepted.
- **differential_py3.13 FAIL, 439 kinds of difference.** This is a real port bug, not the harness. The
  bindings build class methods as `classmethod(<port descriptor>)` and rely on `classmethod` passing
  `__get__` through to the descriptor. Python 3.13 removed that, so `_timelex.split`, and with it every
  `parser.parse`, raises `TypeError: 'builtins.function' object is not callable`. Affected:
  parser.parse (335 kinds), rrule.rrulestr (85) and tz.tzical (19). By design the `--also-python` gate
  only informs a person, and agents don't fix it (README). The fix is a `__call__` on `MethodDescr`
  in `mods/tz_core.rs`, or real classmethod descriptors. It is held for the user.

Approved differences: none. Held for a person: 5. All are from final_parity; D5–D8 settled them, and
none is an approved difference.

Python imports approved (by the user, D7): zoneinfo, tzdata, importlib.resources. `warnings` was refused (D8).

Harness bugs fixed during this run:
- H1 #112: manifest names no caller can reach.
- H2 #113: module values compared by repr.
- H3 #114: gate containers outliving a restart.
- H4 #115: an argument failure counted as a crash.
- H5 #117: package root.
- H6 #125: outdated package root.
- H7 (f4f124e): probe differences saved as unreplayable regressions.
- H8 (11aadab): the 3.13 frozen-import guard.

Sessions and cost: 85 sessions, ~$42.30 API-equivalent (the status figure).
Wall-clock time: 07:15 UTC 2026-11-29 to 00:01 UTC 2026-12-02, about 64.8 hours, including pauses and
waits for decisions.

`ports/dateutil` now holds the finished main port (b495927), CONFORMANCE.md and checks/. UNMERGED.md and
the patch are removed, because the last attempt merged.

### D9. Fix the Python 3.13 classmethod bug by hand (coordinator's request, 00:05 UTC 2026-12-02)
- The coordinator wouldn't move dateutil into main with parse, rrulestr and tzical broken on Python 3.13.
  They asked for the smallest faithful fix, made by the supervisor and not by an agent round, because
  agents never see the `--also-python` gate.
- Fix: port commit 8829249 gives `MethodDescr` in `crates/dateutil-port-py/src/mods/tz_core.rs` a
  `__call__` that calls the wrapped function unbound, as a plain Python function is called. That is
  the call Python 3.13's `classmethod` makes now that it no longer passes `__get__` through. 12 lines;
  nothing else changed.
- **The 3.13 gate's examples were used to find and fix this bug, so for this bug Python 3.13 no longer
  counts as an unseen check.**
- Reran with `--redo report` (no agent rounds), 00:08–00:22 UTC:
  - Passing: main_integrity, main_rust_quality, main_license, main_build, main_differential (no
    differences in 118,006 calls), main_upstream_tests 4352/4352, plain_replay, holdout_tests
    5061/5061, and **differential_py3.13: no differences in 118,588 calls**.
  - **fuzz FAIL: crashes in tzfile_load.** The report now reads "not conforming".
- The fuzz crash predates D9. The target uses only `dateutil-port-core`, which D9 didn't touch; the
  00:01 run missed it and a new random seed found it. Reproduced: `tz_file/data.rs:159`,
  `(ts - ti).abs()` overflows i64 for extreme transition times in a crafted TZif file (from
  porter: tz_file, attempt 1). The release build checks overflow, so `gettz`/`tzfile` on such a file
  raise PanicException where the original, with unbounded integers, works. It is input-handling for
  untrusted files and outside D9's scope, so it is held for the coordinator and not fixed. The crash
  input is in the port's `fuzz/artifacts/tzfile_load/`.

### D10. Overflow in tz file arithmetic (coordinator's request, 00:24 UTC 2026-12-02)
- The coordinator asked for this fix to be made the same way as D9. Match the original, whose
  integers are unbounded: widen the arithmetic, and don't use checked arithmetic that raises.
  Keep the change to overflow fixes only.
- Reviewed all of `tz_file/`. In `loader.rs`, header counts and offsets come from 32-bit fields. In
  `tzstr.rs`, footer offsets have at most 3 digits, and timestamps from datetimes stay within years
  1–9999. Neither can overflow. Four spots in `data.rs` could, all on 64-bit transition times read
  from the file:
  - the DST consensus window `(ts - ti).abs()` (the fuzz crash);
  - `ts_to_local` adding an offset to each transition. `trans_local` is now `i128`. It is internal
    to Rust, since Python only sees an opaque handle;
  - `fromutc`'s `ts - last` and `ts - at`;
  - `after_last`'s `ts - utcoff < last_trans`. This can't overflow; it was widened to keep the
    arithmetic consistent.
- Port commit e0dba7c (`crates/dateutil-port-core/src/tz_file/data.rs`): all four now use i128.
  `bisect_right` is generic. Nothing else changed.
- Regression: the crash input is now `src/tz_file/overflow-crash.tzif`, replayed by a Rust unit test.
  It runs in main_rust_quality's `cargo test`, along with two more tests: local times past
  `i64::MAX` are exact, and lookups against `i64::MIN` transitions don't overflow.
- Checked against the original, outside the gates:
  - On the crash file, both raise the same `ValueError: Invalid STD offset in MMMJ`.
  - Three crafted v2 files with transitions at `i64::MIN`/`i64::MAX` give identical utcoffset, dst,
    tzname, datetime_ambiguous and fromutc results on 5 dates from year 1 to year 9999. Only object
    addresses differ.
- Reran with `--redo report` (no agent rounds), 00:29–00:43 UTC. Everything passes and the report
  reads "matched on what was tested":
  - main_integrity, main_rust_quality, main_license, main_build;
  - main_differential: no differences in 118,006 calls;
  - main_upstream_tests 4352/4352, plain_replay 100/100, holdout_tests 5061/5061;
  - differential_py3.13: no differences in 118,588 calls;
  - fuzz: 9 targets × 120 s, no crashes.
- The harness has no option for the fuzz gate's budget (`fuzz_seconds` is fixed at 120 in config).
  libFuzzer picks a new random seed each run, so I also ran the fuzz gate's code by hand at 600 s per
  target (seeds independent of the gate's run): no crashes in all 9 targets, 600 s each.

## Dec 9: harness bug #280 during `--redo harden`

- At 03:26 UTC main_differential went from no differences to 440 kinds. 413 were `tz.tzoffset` calls whose hardened check argument builds a zone folder with `tempfile.mkdtemp()`.
- On the port's side every one ended `bad_argument`, because the port's container is read-only with no writable `/tmp`. Outside the harness, port and original both return `T_a,T_late`. Debugger session 92 timed out after 2 hours on it.
- Paused the run at 06:00, fixed as #280 (tmpfs `/tmp` in the port's container, with a test), pushed e9968eb, and resumed with the recorded command (no `--redo`, so harden continues where it was).
- Still open for the agents: 25 `zoneinfo.ZoneInfoFile` differences on hand-built tar files (CPython raises RecursionError after ~330 chained headers) and 2 `_tzdata_impl._load_tzdata`. If the RecursionError ones end up held, they are a host artifact (they depend on the recursion limit) and fit the harmless rule. `_load_tzdata('UTC')` failing would not, and would be held for the user.

## Dec 9: harness bug #281 (timed-out sessions shown as $0.00)

- Debugger sessions 92 and 95 (task long1, ZoneInfoFile tar chains) each hit the 2-hour limit and were logged at ~$0.00. Usage only arrives when `claude -p` finishes, so the run's ~$48 total leaves out about 4 hours of debugger time.
- Fix #281: timed-out sessions are counted as `uncosted_sessions` and the totals say so. The running orchestrator picks this up at its next launch; sessions 92 and 95 predate it and stay uncounted, which the final report will mention by hand.
- 09:31: main_differential is still 27 kinds. fix-long1-2 was rejected because it broke `rrule.count` (17 raised→returned, 1 count 3→7), so that change never reached main. long1 is bounded by max_attempts=5, after which the harness blocks it.

## Dec 9, 13:10: arbiter holds long1's remaining differences for a person

- fix-long1-4 and -5 were rejected because they broke `rrule.count` (18–19 raised→returned, plus one count 3→7). No regression reached main.
- Session 99 (arbiter) held "any of the 24 signatures still failing" for a person at the end, and the task restarted its attempts (session 100 = fix-long1-1 again). Held items: 6.
- I'm not deciding this group. It mixes the tar-chain RecursionError cases (arguably a host artifact) with `_tzdata_impl._load_tzdata('UTC')` returning on the original but raising on the port, and 'Europe/UTC' giving TZFileNotFound vs AttributeError. The 'UTC' result is different on ordinary input, which is crucial, so it waits for the user.

## Dec 9, 16:28: harden stopped on long1; harness bug #282; relaunched with `--redo harden`

- long1's second set of 5 debugger rounds failed and the run stopped at 16:28 (exit 2, report "not conforming"). Its gates at the stop:
  - **rust_mutation: 24/35 caught (69%, minimum 60%), so the target is met.**
  - rust_coverage: 81.5% of lines.
  - canaries: 150/150.
  - self_comparison, holdout (5061/5061), upstream (4352/4352), fuzz and differential_py3.13: all pass.
  - main_differential: still 27 kinds.
  - cleanup and performance: didn't run again (their "agent changed nothing" results are from the earlier pass).
- Bug #282: `for_agent` kept only the text's tail, and long1's examples are huge tar-building expressions. Every long1 debugger saw only part of one tar example, never the `_load_tzdata('UTC')` / 'Europe/UTC' differences, so those were never worked on. The stop reason was likewise unreadable. Fixed: examples are clipped, and stop reasons use a gate/signature summary.
- Relaunched with the recorded command plus `--redo harden`, the coordinator's instruction, so debuggers see the full failure list and cleanup and performance can rerun. The long1 hold (crucial 'UTC' case) stays for the user if it persists.

## 22:10 UTC Dec 9: #283 (stale handles after an original timeout)

- fix-long1-1 through fix-long1-5 cleared main's 27 differences but were rejected for the same `rrule.count` regression (18x raised→returned, 1x 3→7). Debuggers 107/108 and the "tried" notes traced it to the harness: the original times out on `__iter__` for never-matching rules (scans to year 9999), its worker restarts, and the next `count` on the same rule hits a stale handle.
- Sessions 109 and 110 ended at the account's 5-hour usage limit (reset 21:30 UTC); the harness waited and continued at 21:37 (session 111).
- Fixed as #283 in `compare/session.py`; gates pick it up on their next run, so no relaunch was needed. The long1 hold (tar chains + `_load_tzdata('UTC')`) is unchanged and still for the user.

## 00:07 UTC Dec 10: paused at the user's request (via @parent)

- After #283, long1's fix merged: main_differential passed (no differences across 440,660 calls; 8 not compared after original timeouts), upstream 4352/4352, holdout 5061/5061, fuzz clean, rust_mutation 27/39 = 69%.
- The container restarted at ~00:00 and killed the run (session 112, test_writer strengthen); docker was restarted and keepalive relaunched it (session 113).
- Paused with `portwright.cli pause` at 00:07. Keepalive stopped, the 00:12 fallback check deleted; no gate containers or agent sessions left.
- Still in harden; cleanup, performance, final_review and report have yet to run. 6 items held for the user.
- Resume (docs/supervising-runs.md "Pause and resume"): `portwright-start-docker`, then start the run with the recorded command in runs/dateutil/control/launch.json (no `--redo`, so the merged harden work is kept), launched as before via `as-porter nohup setsid ... &`, then restart keepalive.

## 00:45 UTC Dec 10: resumed at the user's request; #284

- The user asked directly to resume. Restarted at 00:42; main_integrity failed with "checks changed: test_strengthen3.py" (it had also failed at 00:02 after the container restart), so I paused at once per the rule for checks/lock disagreement.
- Cause (#284): session 112 (test_writer strengthen) was writing test_strengthen3.py when the container restarted, before the harness vetted and locked it. build/checks-before/strengthen matched the lock exactly.
- Fix: on start the run restores the checks-before copy that matches the lock (no re-lock, no hand edit; the checks end up byte-identical to the locked ones). The strengthen stage will run again on the next harden cycle.

## 02:45 UTC Dec 10: paused again at the user's request (via @parent)

- State at pause: harden cycle 1 after #284. Gates passed at 02:16–02:28: main_differential (no differences, 440,660 calls; 8 not compared), upstream 4352/4352, holdout 5061/5061, fuzz clean, license, build. rust_mutation was running and did not finish; it reruns on resume.
- The first pause signal didn't stop the run during rust_mutation (#285, open); a second SIGTERM did. Keepalive stopped, the 02:46 fallback check deleted, no containers or agent sessions left.
- 115 sessions, ~$58.45 API-equivalent; 6 items held for the user. Resume only when the user says so directly, with the steps in the 00:07 entry.
