# sqlparse 0.6.1 port: decisions

Run: `runs/sqlparse`, started 2026-11-29 16:01 UTC from sqlparse 0.6.1 (commit 09dbe1eec).
Intake: 538/538 upstream tests pass on the original, 169 public APIs, 64 tests held back.

Run command (as `ubuntu`, from the repo root):

```sh
.venv/bin/python -m portwright.cli run --run-dir runs/sqlparse \
  --lib sqlparse --module sqlparse --source target/src/sqlparse --package sqlparse --tests tests \
  --url https://github.com/andialbrecht/sqlparse --auth subscription --wait \
  --also-python 3.13 --dependents sqlparse
```

Policy (relayed by the parent session at 16:14 UTC, then authorized directly by the user in this session): the run doesn't stop for a person. The agent
makes rulings, domain and crate approvals, and grants itself. It approves a difference only when it is
harmless, and only after trying to fix the port. Crucial differences stay unapproved and are listed
under "Held for a person".

## Decided by the agent

### 1. Reopened the blocked lexer task with 3 more attempts (2026-11-30 03:30 UTC)

- **Command:** `as-porter .venv/bin/python -m portwright.cli retry --run-dir runs/sqlparse --task lexer --attempts 3 --reason "Four of its five attempts were spent on a harness bug (#111, fixed) ... Lexer.set_SQL_REGEX must accept keywords.PROCESS_AS_KEYWORD (and token types) as rule actions, as the original does."`
- **Why:** attempts 1-4 failed on harness bug #111 (the checks build arguments with `sqlparse.parse`, a later task's API, and the worker crashed on the partial port), not on the lexer. With #111 fixed, attempt 5 went from 431 kinds of difference to 2, both real: `Lexer.set_SQL_REGEX` raises where the original accepts `keywords.PROCESS_AS_KEYWORD` as a rule action. The `retry` command (#300) was added for this; it keeps the workspace, so the next debugger builds on attempt 5.
- **Alternative rejected:** approving the two differences. They are a different exception type on ordinary documented input (custom lexer rules, as sqlparse's docs show), so they are crucial and must be fixed, not approved. Also rejected: `--redo port`, which would throw away the lexer work.


### 2. Reopened the blocked engine task with 5 more attempts (2026-11-30 13:45 UTC)

- **Command:** `as-porter .venv/bin/python -m portwright.cli retry --run-dir runs/sqlparse --task engine --attempts 5 --reason "Most remaining differences are in the merged sql code ... deferred ... (#111) ... Fix them in the sql code; match the original's results, exception types and messages."`
- **Why:** engine blocked after 5 attempts, with about 108 kinds of difference left (down from 132). Most are in the already merged sql APIs (`TokenList.token_index` returns where the original raises, `token_next_by`/`token_prev` results and TypeError text, `NameAliasMixin.get_alias` raising). The sql gate set aside every call built with `sqlparse.parse` (#111), so those bugs first surface in engine, the task that ports `parse`, and engine's attempt budget had to absorb them.
- **Alternative rejected:** approving them. They are different results and exception types on ordinary input, so they are crucial. A few are only CPython's TypeError wording (`+=` vs `+`), which would be harmless, but the port should fix those first.

### 3. Approved the native grouping module's repr (2026-11-30 15:50 UTC)

- **Command:** `as-porter .venv/bin/python -m portwright.cli approve --run-dir runs/sqlparse "engine.grouping outcome.value.repr"`
- **Why:** the original's repr is `<module 'sqlparse.engine.grouping' from '<path>/grouping.py'>`; the port's compiled submodule has no source file, so its repr has no `from` part. It's a host artifact nobody parses. Three debugger attempts proposed it and none could fix it without inventing a fake path.
- **Alternative rejected:** giving the module a made-up `__file__`, which would mislead anything that reads it.

### 4. Reopened engine again with 4 more attempts, with a diagnosis (2026-11-30 15:50 UTC)

- **Command:** `as-porter .venv/bin/python -m portwright.cli retry --run-dir runs/sqlparse --task engine --attempts 4 --reason "A full gate of attempt 10 found 518 kinds: 515 are one cause ..."`
- **Why:** engine blocked again after 10 attempts. I ran its gate by hand on attempt 10's code (seed + 12345): 518 kinds, of which 515 are one cause. A missing attribute's AttributeError text says `'builtins.Token' object has no attribute ...` where the original says `'Token' object ...`; type and everything else match. Two debuggers tried to change PyO3's dotted type name and couldn't. A `__getattr__` that raises the original's exact message looks like a small, real fix, so the reason now says so. The other two are real: `Identifier.get_array_indices` and `Statement.get_type` called unbound on another sql class raise where the original returns.
- **Alternatives rejected:** approving the 515. It's only CPython message text, so it would be harmless, but there's no pattern approval: each difference has its own signature through its input expression, and new inputs would bring new ones. Fixing the port is also within reach. If the fix fails, this stays held as a harmless difference, with a note that approval needs a pattern-level rule.

### 5. Approved the native engine package's repr, and reopened engine with 3 more attempts (2026-11-30 17:20 UTC)

- **Commands:** `as-porter .venv/bin/python -m portwright.cli approve --run-dir runs/sqlparse "engine outcome.value.repr"`; `as-porter .venv/bin/python -m portwright.cli retry --run-dir runs/sqlparse --task engine --attempts 3 --reason "... TokenList.token_next ... does 'idx += 1' before it touches self ..."`
- **Why:** engine blocked again after 14 attempts. The `__getattr__` hint worked: a hand-run gate of attempt 14's code with the same seed as before (seed + 12345) went from 518 kinds to 254, with the class-name messages and both real bugs fixed. 253 of the 254 are one cause: `TokenList.token_next` called on a leaf Token with a non-int idx raises AttributeError where the original raises TypeError. The original runs `idx += 1` before touching `self`. Under the default ruling for wrong-type input, the exception type must match, so it gets fixed, not approved. The last kind is the `engine` package's repr without a `from` path, the same host artifact as decision 3.
- **Alternative rejected:** approving the 253 as misuse of an unbound method. The default rulings require the same exception type even for wrong-type input, and the fix is a reordering.
- **Open:** a hand-run gate with another seed (seed + 23456) had a check process killed at its 4 GB memory limit, so one generated input blows up memory on one side. The run's own gates haven't hit it. If the full gate does, I'll find the input.

### 6. Reopened engine with 3 more attempts for the last ordering bug (2026-11-30 17:42 UTC)

- **Command:** `as-porter .venv/bin/python -m portwright.cli retry --run-dir runs/sqlparse --task engine --attempts 3 --reason "Attempt 17 left only TokenList.token_next_by ... run the original's argument operations in its exact order ... before touching self ..."`
- **Why:** the token_next fix worked. Attempt 17's gate left only a few kinds, all in `TokenList.token_next_by`, with the same cause: the original's first line is `idx += 1`, so a string idx raises TypeError before `self` is touched, and the port raises AttributeError. The reason now states the rule for every sql method that takes an index, not one method at a time.
- **Alternative rejected:** approving them as misuse. The default rulings require the same exception type for wrong-type input, and the fix is mechanical.

### 7. Reopened engine with 3 more attempts, correcting my own hint (2026-11-30 18:27 UTC)

- **Command:** `as-porter .venv/bin/python -m portwright.cli retry --run-dir runs/sqlparse --task engine --attempts 3 --reason "Correction to my earlier hint ... follow Python's evaluation order exactly ..."`
- **Why:** attempt 20 fixed the string-idx cases but reversed another: with `end='x'` on a leaf Token, the original raises AttributeError and the port now raises TypeError. My hint in decision 6 caused that. It put `range(start, end)` before touching `self`, but the original looks up `self._token_matching` (AttributeError on a leaf) right after `idx += 1`, before `end` is used. The new reason gives the exact order.
- **Alternative rejected:** approving them. The default rulings require the same exception type, and the order is now spelled out.

### 8. Approved the native cli module's repr, and reopened formatter_cli (2026-11-30 22:40 UTC)

- **Commands:** `as-porter .venv/bin/python -m portwright.cli approve --run-dir runs/sqlparse "cli outcome.value.repr"`; `as-porter .venv/bin/python -m portwright.cli retry --run-dir runs/sqlparse --task formatter_cli --attempts 2 --reason "The only remaining difference ... is now approved ..."`
- **Why:** formatter_cli blocked after 5 attempts with one kind of difference left: `sqlparse.cli`'s repr has no `from '<path>/cli.py'`, because the port's module is compiled. It's the same host artifact as decisions 3 and 5, and three debuggers proposed it without changing code.
- **Alternative rejected:** a fake `__file__`. A harness rule that treats a module's source path in its repr as a host artifact would stop this recurring module by module. That's worth a harness issue after the run, not mid-run.

### 9. Fixed module reprs in the harness (#301) instead of approving them one by one, and reopened formatter_cli (2026-11-30 23:10 UTC)

- **Command:** `as-porter .venv/bin/python -m portwright.cli retry --run-dir runs/sqlparse --task formatter_cli --attempts 2 --reason "Module reprs no longer include the source file path (harness fix #113) ..."`
- **Why:** formatter_cli blocked again on `sqlparse.filters`'s repr, the same host artifact as the approved `cli`, `engine` and `engine.grouping` reprs, now in another module. Every new seed reaches a different module. The comparison now records a module's repr without ` from '<path>'`, which fixes them all at once. The three earlier approvals stay; they're harmless.
- **Alternative rejected:** approving `filters outcome.value.repr`, and then each further module the gates happen to reach.

## Held for a person

- **`sys` in the integrity gate's Python import allowlist** (held by the run's arbiter at 05:20 UTC on 2026-12-01; I agree it must be held). Two debugger rounds asked to add `sys` to `ALLOWED_PYTHON_IMPORTS` (portwright/gates/integrity.py:32) so `sqlparse.cli.main` can read and write the current `sys.stdin.buffer`, `sys.stdout` and `sys.stderr`, as the original does. Without it, 9 upstream `tests/test_cli.py` tests fail (they swap the streams with capsys/capfd, or monkeypatch them). The fix branch otherwise matches the original on every API (292,673 calls), and 436/447 upstream tests pass. It is held because it loosens an anti-cheating check: `sys` also reaches `sys.modules`, and so the original library. My recommendation: don't allow `sys` wholesale. Change the harness so the bindings may read only the attributes `sys.stdin`, `sys.stdout`, `sys.stderr` and `sys.argv`, with a check that rejects any other `sys` attribute, plus a red-team test. I have not made this change, because it is security-related and the policy holds those for a person.
- **Ruling (the user, via the coordinating session, 2026-12-01 13:16 UTC):** take the harness route, with no `approve --python-import sys`. Harness issue #129 (commit 26e67bc, waiting on main for the full suite): the package root calls the compiled module's `__wrapper_use_streams__(getter)` once, with a function returning (stdin, stdout, stderr, argv) at call time. The bindings keep it and call it each time. Next step, once it is on main: merge origin/main, then resume with `--redo final_parity` from d124e37. The run stays stopped until then.
- **Resumed 2026-12-01 16:11 UTC** after #129 reached main (cd36fe3, merged here as be80e7e), with no `sys` approval. Command: `run ... --redo port`. `final_parity` isn't a phase name; it is the fix loop inside `port`. The redo recorded d124e37 as the carried attempt for final_parity (#121), and the merged tasks don't rerun. The resume also added the harness's package root to the port.
- The run's arbiter approved 4 differences on its own authority: `engine.FilterStack.enable_grouping (object, none|str|list|int) outcome.args.v[0].v`. These are the same TypeError type, and only the arity-error wording differs (PyO3's versus CPython's). I agree they are harmless CPython-internal message text.

## Paused (2026-11-30 03:19 UTC, at the user's request via the parent session)

- Run stopped cleanly (SIGTERM) during the port phase; no porter or gate containers left; no fallback check-ins or watchers remain.
- Gates so far: upstream_baseline, self_comparison (after #110), coverage 86.1%, canaries 150/150; design done (6 tasks: lexer, sql, engine, filters_basic, filters_indent, formatter_cli).
- Lexer task: attempts 5 of 8 (3 extra from `retry`, #300). Its 6th attempt (debugger, session 14) was interrupted just after starting; the board shows it claimed, and a resume frees the claim and reruns attempt 6. Open problem: two real differences, `Lexer.set_SQL_REGEX` raising where the original accepts `keywords.PROCESS_AS_KEYWORD` as a rule action. Other tasks wait on the lexer.
- Harness fixes pushed on this branch: #110 (stubs raising NotImplementedError exempt from the reach rule), #111 (argument expressions needing a later task's API are deferred while porting is partial), #300 (`portwright.cli retry`).
- Resume (as root, from /home/user/portwright, Docker running — `portwright-start-docker` if not):
  `nohup setsid bash -c "bash /tmp/claude-0/run.sh; echo EXIT \$?" > /tmp/claude-0/run.log 2>&1 < /dev/null & disown`
  where /tmp/claude-0/run.sh is: `unset ANTHROPIC_API_KEY; exec as-porter env -u ANTHROPIC_API_KEY .venv/bin/python -m portwright.cli run --run-dir runs/sqlparse --lib sqlparse --module sqlparse --source target/src/sqlparse --package sqlparse --tests tests --url https://github.com/andialbrecht/sqlparse --auth subscription --wait --also-python 3.13 --dependents sqlparse`

## Harden: timeouts and crashes in the long1 fix loop (20:15–22:15 UTC)

- The differential gate timed out in harden (pytest exit -1), and the debuggers couldn't see why. I fixed the harness to name the check that was running (#302).
- Rounds 3–5 then showed 3 "crashed" differences on unrelated inputs, which no debugger reproduced. Both workers were near their 1 GiB cap, because they keep every returned object for the whole run. I fixed the harness to give each check fresh workers (#303).
- #303 restarted the workers for each of the regression replay's 3318 parametrized cases, which caused the 21:27 and 21:57 timeouts. The arbiter's rule calling those timeouts a port slowdown rests on that harness bug, not on the port. I fixed it by restarting only between check functions (#304).
- No differences were approved or held by me in this stretch.
- 00:45: the first gate with #305 showed the crash's cause: "memory allocation of 47502 bytes failed" (exit -6). The round-4 debugger traced it to a port bug: each `Lexer.get_tokens` generator cloned every compiled regex (about 1.3 MB each), and fixed it in `lexer.rs`.
- About 01:00 the container restarted and the run died before that fix was gated. I started Docker, and keepalive relaunched the run at 01:08, back into harden.
- 01:4x: paused at the user's request, relayed by the coordinating session, in harden (long1 fix loop), after 79 sessions, about $36.71 API-equivalent. At 01:35 the gate still showed 1 kind of difference. To continue: `portwright.cli run ... --redo harden` with keepalive, per docs/supervising-runs.md.
- 2026-12-08 20:37: resumed at the user's request, relayed by the coordinating session. The run directory and port were intact after the 6-day pause. I relaunched with the recorded command and no `--redo`, since it was paused rather than stopped, and it went back into harden cycle 1.

## 2026-12-08 22:05 UTC — main parity reached after the resume

- 21:08 main_differential still showed 1 kind of difference; the debugger's next round fixed it.
- 21:47 PASS main_differential (no differences across 2,023,522 calls), 447/447 upstream tests, fuzz clean (6 targets x 120s).
- One holdout test fails (537/538); harden cycle 2 started at 22:04 to work on it.
- 81 sessions, ~$37.14 API-equivalent. No decisions needed so far.

## 2026-12-09 02:10 UTC — the container restart, the usage limit, and harness fix #306

- The surrogate fix (session 82) cleared all 230 long2 differences. Main parity held at 23:10 (2,000,042 calls) and 23:52 (2,064,754 calls). Upstream 447/447 and fuzz were clean.
- The holdout `test_cli.py::test_script` (`python -m sqlparse.cli --help`) failed through 3 harden cycles. Debugger session 83 found it can't be fixed in the port: compiled submodules have no `__spec__`, and the package root's loader has no `get_code()`, which runpy needs. It asked for a person and did not use a code-object hack.
- Session 84 hit the 5-hour usage limit at 23:59. The container then restarted and the run died. At 01:44 I started Docker and keepalive relaunched it.
- Decision: treat this as a harness gap, not a difference to approve. Fixed it as #306 (c8d017d). Compiled submodules get a spec whose loader runs the port's `__wrapper_main__` entry, and the root's finder serves `<package>.__main__`. Documented in prompts/_shared.md, with tests in tests/test_package_root.py (102 affected tests pass as ubuntu).
- 02:08: paused and relaunched with the recorded command. The run adopted the new package root and is back in harden cycle 1. The next debugger can add `__wrapper_main__` (`"__main__"` → `cli.main`, exiting with its result).

## 2026-12-09 10:20 UTC: run finished; py3.13 gate fixed by merging main

- The run finished at 10:00 with "matched on what was tested": main differential, 447/447 upstream, holdout 538/538 (#306 worked), drop_in (2 dependents, 4208 tests, none regressed), canaries 150/150, coverage 86.1%, Rust mutation 76%, fuzz clean, performance 9 faster / 0 slower.
- differential_py3.13 failed with "Frozen object named 'importlib.machinery' is invalid". As the parent instructed, I merged origin/main (25b4da7), taking main's portwright/compare/worker.py.
- Main's dateutil #115 (`bad_argument`) is the same fix as my #111, and main's dateutil #113 (modules compared by `__name__`) covers my #301 (first logged as #113). I took main's code for both and noted the overlap in harness-issues. Issue numbers 112 and 113 were then used twice (sqlparse and dateutil). At the merge into main, sqlparse's 112, 113, 133–136, 138 and 139 were renumbered 300–307.
- I then reran the report phase (`--redo report`) to rerun the py3.13 gate. Affected tests pass as ubuntu (71 passed).

## 2026-12-09 10:45 UTC: py3.13 rerun and publication

- After the merge, `--redo report` reran the Python 3.13 gate, and the checks now run on 3.13 (420,945 calls). They found 41 kinds of difference. All main gates still pass and the result is "matched on what was tested". The 3.13 gate is informational by design (README: agents don't fix what `--also-python` finds).
- **Held for a person, not approved** (an exception type differs, so policy says hold):
  - 38 kinds (31 `sql.Token.match` with regex=True, 7 `lexer.Lexer.set_SQL_REGEX`): an invalid pattern raises an exception whose type is named `error` on the port, while on 3.13 the original raises `re.PatternError` (3.13 renamed `re.error`). The port builds its own stand-in class named "error" (`crates/sqlparse-port-py/src/sql.rs:1327`, `lexer.rs:636`) instead of raising the interpreter's `re.error`.
  - 3 kinds (`ArgumentParser.format_help`, `ArgumentParser.parse_args`, `cli.main` with `-h`): the help text differs because 3.13's argparse formats it differently, and the port hand-writes the 3.12 layout in `crates/sqlparse-port-core/src/cli.rs`.
- Published `ports/sqlparse` from the port's HEAD (5be0e62, `git archive`) plus the checks (no caches), like ports/dateutil and ports/parse.

## 2026-12-09 14:40 UTC: the user's rulings on the 41 Python 3.13 differences (relayed by the parent)

- **Accepted (a person's ruling):** the 3 argparse help-text kinds (`ArgumentParser.format_help`, `ArgumentParser.parse_args`, and `cli.main` with `-h`). They are layout only, reached through `-h`, and the port matches 3.12 exactly. Following argparse's layout for each Python version in Rust would break again with every release. No code change. They aren't entered as harness approvals, because an approval applies on every Python and on 3.12 would hide a real `cli.main` output difference. So `differential_py3.13` is expected to keep showing these 3 kinds.
- **Fixed:** the 38 regex kinds (31 `sql.Token.match` with regex=True, 7 `lexer.Lexer.set_SQL_REGEX`). The port now raises the interpreter's own `re.error` (`re.PatternError` on 3.13), built with `re.error(msg, pattern, pos)`, in place of the stand-in class in `sql.rs` and `lexer.rs` (port commit 13cc013). This also fixes a 3.12 drop-in bug that the comparison couldn't see: `except re.error` in user code didn't catch the stand-in.
- The fix needs `approve --python-import re`, which only the user can decide. I'm waiting for them before running the gates.
- 14:55 UTC: the user approved `--python-import re` for sqlparse in this session. I ran `approve --run-dir runs/sqlparse --python-import re` and started `--redo report` to rerun the main gates and differential_py3.13 on port commit 13cc013.
- 23:13 UTC: the rerun finished, still "matched on what was tested". Every required gate passes again (main differential: no differences across 324,205 calls; upstream 447/447; holdout 538/538; integrity passes with `re` approved; fuzz clean). drop_in passes on 3,746 tests: the old 4,208 counted litecli's 693 run-folder test names from before #307. differential_py3.13 is down to exactly the 3 accepted help-text kinds. CONFORMANCE.md has a Python 3.13 section with both rulings.
- Published into ports/sqlparse: the `re.error` change (`lexer.rs`, `sql.rs`), the report, and the package root. Main's copy of the package root still said #138, which no longer equals main's `package_root()` text (now #306), so main's integrity gate would have refused it.
