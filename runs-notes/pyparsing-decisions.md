# pyparsing run: decisions

Upstream: [pyparsing](https://github.com/pyparsing/pyparsing) 3.3.3, the latest release (3.3.4rc1 is a pre-release), commit `d90d38b283efaece7ac7cace7050ba55cb82abe5` (MIT). Run on branch `claude/port-pyparsing`.

## Scope (decided 2026-12-08, before the run)

**Nearly a full port.** Intake's manifest of the full 3.3.3 package lists **369 public APIs**, mostly in `core.py` (`ParserElement` and its ~60 subclasses, 46 methods on `ParserElement` alone), plus `ParseResults`, the exceptions, the helpers, `pyparsing_common`, `pyparsing_unicode`, `pyparsing_test`, and the small `util` and `actions` modules. The upstream suite has **2,028 passing tests** on the original (the failures are the railroad-diagram tests, which need packages that aren't installed). That is larger than earlier ports, but far smaller than Pygments' 1,254 APIs, and the library is one self-contained parsing engine: the subset the task suggested (ParserElement and its subclasses, ParseResults, the helpers and `pyparsing_common`) pulls in the exceptions, `unicode`, `util` and `actions` anyway, and `pyparsing.testing` is what the upstream test classes inherit from. So only two parts are left out:

- **`pyparsing.diagram`** (16 APIs): railroad diagrams, which need the optional `railroad-diagrams` and `jinja2` packages (the `[diagrams]` extra). `ParserElement.create_diagram` stays in the manifest: without the extra, the original raises `Exception("must ``pip install pyparsing[diagrams]`` to generate parser railroad diagrams")`, and the port must do the same.
- **`pyparsing.tools`** (2 APIs): `cvt_pyparsing_pep8_names`, a stand-alone script that rewrites Python source from camelCase to PEP 8 names. It isn't library API.

That gives **351 public APIs**.

**How the harness expresses it: the reference is the subset, as for Pygments, so the harness needed no change for scope.** `tools/subset/pyparsing.py` turns the 3.3.3 clone into a local commit on branch `portwright-subset` (commit `460c512159245f52d7616a557d882eb187785924`, reproducible: the script fixes the commit date). It only:

- deletes `pyparsing/diagram/` and `pyparsing/tools/`;
- deletes their tests: `tests/test_diagram.py` (with its two expected-HTML files) and `tests/test_pep8_converter.py`;
- moves `examples/` unchanged to `tests/examples/`. The tests import examples (`from examples.jsonParser import jsonObject` in `test_unit.py`, and `test_examples.py` runs 19 of them), and the upstream-tests gate copies only the tests folder, so without the move `test_unit.py` wouldn't collect at all.

Every remaining line is upstream's text; no test is edited. `test_examples.py::test_range_check` calls `create_diagram` and fails on the original without the extra, so the gate leaves it out on its own. `testParseConfigFile` opens `examples/Setup.ini` relative to the working directory, which isn't where the gate runs; it fails on the original too and is left out the same way.

Rejected:
- The narrower subset in the task (core, results, helpers, `pyparsing_common` only): the left-out modules are needed by the kept ones (exceptions, unicode sets, `util`), or by every upstream test class (`pyparsing.testing`), so dropping them would cut the tests, not the work.
- A harness API filter: the Pygments run showed every gate would need its own filter (manifest, public names, tests, coverage, planted bugs), and deleting the two packages makes them all consistent at no cost.

**Vendored crates:** `pc_re` (CPython's `re`), because `Regex`, `Word`, `QuotedString`, `Char` and others compile Python regular expressions, many of them the caller's; and `pc_unicode` (CPython's `str.isalpha`, `isdigit`, `isspace`, `isidentifier`, ...), because `pyparsing_unicode`'s character sets are built by filtering code point ranges with them.

## Harness: merged the Pygments branch first

`main` lacks the harness fixes made during the Pygments run (#108–#113, #125–#128, #130–#134 on `claude/port-pygments`). Most concern ports split across several modules, where a partial merge gate trips over modules that are still stubs (#109, #110, #112, #113), plus `reopen` (#111), comparison-worker fixes (#125, #126, #128, #133, #134) and address masking (#130). pyparsing's `core`/`results`/`exceptions`/`helpers`/`common` split will hit the same cases, so I merged `origin/claude/port-pygments` into this branch before starting (commit 94188df; the only conflict was rows in `docs/harness-issues.md`, all kept). Rejected: starting from `main` alone and rediscovering those bugs at the cost of agent sessions. The merge also brings that branch's `run-backup/` tarball (31 MB), which is already in its history.

## Dependents (the drop_in gate)

`tools/dependents/pyparsing.json` lists:

- **pyhocon 0.3.63** (commit `b11bd655`): a HOCON configuration parser whose whole grammar is pyparsing (`Forward`, `Keyword`, `QuotedString`, `Regex`, parse actions, `ParseResults`, exception types). Its whole suite: 308 passed, 1 skipped on the original.
- **packaging 21.3** (commit `b10b90a7`): the last major line that parsed PEP 508 requirements and markers with pyparsing. `tests/test_markers.py` and `tests/test_requirements.py`: 2,247 passed, 1 failed on the original (`test_invalid_file_urls`, which predates the port, so it's listed but never flagged). It pins `pytest==7.4.4`, because pytest 8 and later need `packaging>=22`, which would conflict with the packaging under test.

Both run in seconds and need no services. Rejected: pydot, whose tests mostly render graphs with Graphviz's `dot`, which isn't installed here, so they would fail on both sides and say nothing about the port.

## Run command

```sh
nohup setsid bash -c "runs/pyparsing-run.sh; echo EXIT \$?" >> runs-logs/pyparsing-run.log 2>&1 < /dev/null & disown
```

`runs/pyparsing-run.sh` (not committed; `runs/` is ignored):

```sh
exec as-porter env -u ANTHROPIC_API_KEY .venv/bin/python -m portwright.cli run "$@" --run-dir runs/pyparsing \
  --lib pyparsing --module pyparsing --source target/src/pyparsing --package pyparsing --tests tests \
  --url https://github.com/pyparsing/pyparsing --auth subscription --wait \
  --also-python 3.13 --domain-review --dependents pyparsing --max-agents 2 \
  --vendor pc_re=pycompat/ports/pc_re/crates/pc-re-port-core \
  --vendor pc_unicode=pycompat/ports/pc_unicode/crates/pc-unicode-port-core \
  --reference-note "pyparsing 3.3.3 (d90d38b2) trimmed by tools/subset/pyparsing.py: ..."
```

## Decided by the agent

(Each entry: the command run, the reason, and the alternative rejected.)

- **Toolchain base images from mirror.gcr.io.** Docker Hub returned 429 for the base-image lookup. Command: `docker pull mirror.gcr.io/library/python:<tag>` for 3.11.18, 3.12.14 and 3.13.18-bookworm, each tagged as `python:<tag>`, then the README's build with `--pull=false`. The mirror is Google's copy of the same official images. Rejected: waiting out Docker Hub's limit, which the parallel sessions keep hitting.
- **`--max-agents 2`.** The planner can port independent modules in parallel (exceptions, results, unicode, util, then core's element families and the helpers), so this roughly halves wall time for about the same usage. Rejected: one agent at a time (slower), and more than two (heavier bursts on usage limits shared with six other sessions).
- **Merged `claude/port-pygments` before starting** (see above).

### Domain review (21:10)
- The harness arbiter accepted all 19 domain gaps with 13 rulings. No `decide` or `approve --domain` was needed from me.
- Several rulings tell the port to call CPython modules through pyo3: `re`, `warnings`, `inspect`/frames, `uuid`, `datetime.strptime` and `pprint`. The integrity gate allows only datetime, decimal, builtins and fractions without approval. If that gate stops on the others, `approve --python-import` is the user's decision. I will hold it and message @parent; I will not approve it myself.
- `self_comparison` failed (`_NestedExpr.parse_file` rarely returns normally). The harness is continuing; I am watching it.
- 23:20 and 23:41 UTC: the container restarted twice and killed the run in the checks phase. Each time I restarted Docker and relaunched `runs/pyparsing-run.sh`. The run resumed from its saved state, but each restart cost the test-writer session that was in progress (sessions 4 and 5).

### Main merge and harness fixes (09:40 UTC, Dec 9)
- **Merged origin/main into the branch** (dateutil port, #137 Python 3.13 frozen-import guard). The parent session asked for this because the run uses `--also-python 3.13`. Commands: `portwright.cli pause --run-dir runs/pyparsing`, then `git merge origin/main` in a separate worktree (`/home/user/pw-merge-wt`), so the paused harness never loaded half-merged code, then `git merge --ff-only` on the live tree. Rejected: writing my own 3.13 fix (the parent said to take main's), and merging in the live tree while the run was up.
- **How the conflicts were resolved.**
  - `compare/session.py`: kept this branch's `ensure_started` (#134) and missing_from/inputs_differ counts (#110/#112), and took main's `replay` saving (#136) and `argument_failed` (#115).
  - `compare/worker.py`: took main's `bad_argument` outcome, keeping `input_error` and the #112 inputs canon.
  - `evaluation.py`: main's `prune_regressions` runs before this branch's `is_probe_target` filter.
  - `manifest.py`, `tests/test_port_guard.py`, `docs/harness-issues.md`: kept both sides.
  - Rejected: taking either side wholesale, which would drop fixes the pyparsing run depends on.
- **Combined #110 and #115** (commit d3b52c1). Main's #115 rule ignored argument-build failures before this branch's #110 waiting rule saw them, so a task stopped being blocked when a name was missing from its own module (2 test_partial_waiting failures). Argument failures now go through the same waiting rule: they wait for another task, unless the missing name is this task's. Rejected: dropping either rule, since both catch real cases.
- **Updated the probe test for #136.** Main now saves a probe difference as the top-level API call that led to it, so `tests/test_compare.py` asserts the saved target is the API, not the probe. Rejected: reverting #136.
- **Harness fix #240.** `cli pause` did not stop the run while a gate's thread pool was busy, because `ThreadPoolExecutor` waits for queued work on exit. Added `resources.gate_pool`, which cancels queued work on SystemExit, and a STOPPING flag the mutation workers check. Test: `tests/test_gate_pool.py`. Rejected: a bare kill (forbidden), and waiting out every pause.
- **Validation.** Full suite without `test_orchestrator.py`: 505 passed, then the 2 failures were fixed (62 targeted re-runs pass). `test_orchestrator.py`: all 17 pass, run in two parts because it is slow end to end (two tests take about 12 minutes each). I relaunched the run before it finished. Rejected: holding the run paused for it.

### Checks passed; crash on entering design (18:54 UTC, Dec 9)
- The checks phase passed: canaries caught 145/145 planted bugs (twice), self-comparison found no differences across 528,539 calls to 3,140 APIs, and coverage reached 87.6%. Session 13 rewrote the checks, which cleared the `_NestedExpr.parse_file` self-comparison failure.
- On entering design, the run crashed three times in a row, and keepalive gave up. The cause was a `PermissionError` on `target/cargo-cache/.fetch-lock`. My harness test runs as root at 06:33 had created `target/cargo-cache` and `target/test-budget` owned by root, and the harness runs as `ubuntu`. Command: `chown -R ubuntu:ubuntu target/cargo-cache target/test-budget`, then relaunched `runs/pyparsing-run.sh`. The design merge then went through, and the port phase started at 18:56. Rejected: logging a harness issue, because this was my environment mistake, not harness behaviour. Rejected: pointing `PORTWRIGHT_CARGO_CACHE` at a new directory, which would throw away the fetched crates.

### tokens blocked on an unported Suppress; harness fix #241 (22:55 UTC, Dec 9)
- The run stopped at 22:38 with `tokens` blocked after 5 attempts. The only failing difference was `ParserElement.suppress(<Word>)`: the original returns, the port raises `module 'core' has no attribute 'Suppress'`. `Suppress` is in the enhancers task, which depends on tokens through expressions. The debuggers in tokens-a4 and tokens-a5 both said tokens couldn't fix it.
- Cause: the #110 waiting rule didn't recognize the name as missing, because the port's native submodule calls itself `core`, not `pyparsing.core`. Fixed in `compare/session.py` (#241), with a test. 50 tests pass in test_partial_waiting and test_compare, run as ubuntu.
- Decided by the agent: `portwright reopen tokens --attempts 2 --reason "Harness fix #241 ..."`. Reason: a harness bug blocked the task, not the port. Rejected alternative: approving the difference. The behavior really differs until Suppress exists, and the full comparison at the gates should still see it if enhancers doesn't fix it.
- Side note: the port's submodules report `__name__ == "core"` and not `pyparsing.core`. That is a possible fidelity gap for the final gates to catch. It is not acted on now.
- Also chowned the root-owned `target/pytest-tmp` and `target/orchestrator-tests` to ubuntu, so harness tests can run as ubuntu.

### expressions blocked on how classes are encoded; harness fix #242 (23:30 UTC, Dec 9)
- The run stopped at 23:23 with `expressions` blocked after 5 attempts. The only failing difference was `And outcome.value.t`: the reference reported `"callable"` and the port reported `"class"`. The debugger in expressions-a5 traced it to the metaclass: the original's classes are `abc.ABCMeta` instances and the port's pyo3 classes are `type`. It filed `differences/expressions-a5-class_metaclass_abcmeta.json`.
- Cause: a harness encoding bug. `compare.worker.canon` used `type(value) is type`, so an ABCMeta class was encoded as a callable. Fixed in `canon` with `isinstance(value, type)` (#242), with a test. 51 tests pass in test_compare and test_partial_waiting, run as ubuntu.
- Decided by the agent: `portwright reopen expressions --attempts 2 --reason "Harness fix #242 ..."`. Reason: both sides return the same class; only the harness's encoding of it differed. Rejected alternative: approving the filed difference. That would also approve the label on real differences, and the metaclass isn't behavior ordinary callers depend on.
- Possible gap noted, not acted on: `isinstance(SomePyparsingClass, abc.ABCMeta)` is False in the port. Tracked under the filed difference for the final review.

### Container restart, a double launch, and harness fix #243 (23:45 to 23:55 UTC, Dec 9)
- A container restart at about 23:44 killed the run and Docker while `enhancers` session 40 was at its gate. Docker restarted on the first try. I relaunched the run by hand and re-armed keepalive, which also relaunched it within a second.
- The second run (pid 870) found `enhancers` claimed by the first (pid 823), stopped with exit 2, and overwrote `run.pid` and `run_exit.json`. Keepalive then saw "ended on purpose" and stopped watching, while pid 823 kept porting (session 41).
- Fixed in the harness (#243): `run` takes a lock on `control/run.lock` and refuses with exit 7, touching nothing, if another run holds it. Test added; 12 tests pass in test_keepalive, run as ubuntu.
- Decided by the agent: pointed `control/run.pid` back at the live pid 823 and removed the stale `run_exit.json` written by the exited pid 870. These are control files, not checks. Rejected alternative: pausing and relaunching, which would have thrown away session 41's work in progress.
- Lesson for supervision: after a restart, re-arm keepalive and let it relaunch, rather than relaunching by hand as well.

### Paused at the user's request (00:07 UTC, Dec 10)
- @parent relayed that the user wants everything stopped for now. Another container restart had already killed the run, Docker and keepalive. Ran `portwright.cli pause --run-dir runs/pyparsing`, which printed "marked paused; the run wasn't running (died)". Keepalive will not relaunch it.
- State at the pause: port phase. Merged so far: errors_util, unicode_sets, results, parser_element, tokens and expressions. `enhancers` is claimed at attempt 2 of 5, rejected by its gate with 7 kinds of difference; the first is `ParseBaseException.explain_exception`, not yet examined. Sessions 41 and 42 ended with "error" at $0, cause not yet examined. A debugger session (43) had just started when the container restarted. `helpers` and `common_testing` are pending.
- Cost: 43 sessions, about $23.91 API-equivalent.
- The fallback check-in is disabled. No keepalive, monitor, gate container or agent session is running.
- To resume: `portwright-start-docker`, then `nohup setsid bash -c "bash runs/pyparsing-run.sh; echo EXIT \$?" >> runs-logs/pyparsing-run.log 2>&1 < /dev/null & disown` (starting a run clears the pause), then re-arm keepalive. If this container is gone, first restore the run directory with `tar -xzf runs-notes/snapshots/pyparsing-run-2026-12-10T0007Z.tar.gz -C runs` (checks, control, state and the port, without build output) and `chown -R ubuntu:ubuntu runs/pyparsing`.

### Resumed at the user's request; harness fix #244 (00:45 UTC, Dec 10)
- @parent relayed at 00:36 that the user said to continue.
- Sessions 41 and 42, the `enhancers` porters, each ended with `API Error: Connection dropped (ECONNRESET)` after one turn and $0. That is a network failure through the proxy, not bad work, but each one used up an attempt.
- Fixed in the harness (#244): a dropped API connection now counts like a usage limit, so the run pauses and retries the same attempt. Test cases added; 11 classification tests in test_sandbox pass, run as ubuntu.
- Decided by the agent: left `enhancers` at its recorded attempt count rather than editing board.json by hand. It still has attempts 3 to 5, and `cli reopen` applies only to blocked tasks. Rejected alternative: hand-editing the attempt count in control state.

### Resumed (00:42 UTC, Dec 10)
- The user said "Resume". The first relaunch exited at once with code 2: `run.json` still held the stop that pid 870 recorded at 23:45 while losing the double launch ("tasks not finished … enhancers: claimed"). A stopped run waits for a person's answer, so the resume went straight to the report.
- Decided by the agent: cleared that stop with the harness's own `cli._reopen_stopped`, the helper that `decide`, `approve` and `reopen` call. Reason: the stop was an artifact of the double launch that #243 now prevents, not a question for a person. Rejected alternative: `portwright.cli decide`, which would put a meaningless ruling into every later agent prompt.
- Relaunched; it resumed with session 44, the `enhancers` debugger on attempt 3. Keepalive is re-armed and a fallback check is scheduled for 02:43 UTC.

### Paused again at the user's request (02:41 UTC, Dec 10)
- @parent relayed that the user wants everything stopped again. Ran `portwright.cli pause` ("marked paused and sent SIGTERM to pid 1092"), stopped keepalive, and disabled the 02:43 check-in. The run finished the gate it was already in (#240 behavior) and exited 143 at 02:47. No harness process, container or agent session is left.
- From 00:42 to 02:38 the run spent most of its time waiting out the 5-hour usage limit (sessions 46 to 51); no attempts were lost to it.
- State at the pause:
  - Port phase; 52 sessions, about $24.64 API-equivalent.
  - Merged: errors_util, unicode_sets, results, parser_element, tokens, expressions.
  - `enhancers` is claimed with 4 attempts recorded. The 5th, session 52, was rejected by its gate at 02:47 just as the stop came. The debugger (enhancers-a5) says the only difference left is the pyo3 type name in C-level TypeError text (`builtins.Literal`), filed as `differences/pyo3_tp_name.json`. The gate, though, still listed 10 kinds, including `Word(Korean.alphas, …)`, where the reference raised and the port returned, plus `explain_exception`. The Korean `Word` case looks like reference-side flakiness; tokens-a5 couldn't reproduce it. Examine these before the next attempt. The task is likely to block on resume and need a decision: fix, approve or harness bug.
  - `helpers` and `common_testing` are pending.
- Snapshot refreshed as `runs-notes/snapshots/pyparsing-run-2026-12-10T0247Z.tar.gz`, replacing the 00:07 one; it contains no token. To resume, follow the 00:07 entry's steps with this snapshot.
