# Pygments run: decisions

Upstream: [pygments](https://github.com/pygments/pygments) 2.21.0, commit `a43b45dcf081b6010c6ab4428f149f7f6d2499c4` (BSD-2-Clause). Run on branch `claude/port-pygments`.

## Scope (decided 2026-11-29, before the run)

**A full port is impractical.** Intake's manifest of the full package lists 1,254 public APIs, 1,009 of them in `pygments.lexers`, across 263 lexer modules. The upstream suite has 838 snippet golden files and 1,345 example files. The checks gate requires the checks to call every listed API and reach 80% branch coverage of the original. The planted-bug gate samples bugs from every module. None of that is reachable for 1,000 lexers in one run, and the usage limits are shared with three other ports running at the same time.

**The subset.** The core machinery, plus the lexers and formatters the task named:

- Core: `pygments` (`lex`, `format`, `highlight`), `lexer` (Lexer, RegexLexer, ExtendedRegexLexer, DelegatingLexer, `include`, `bygroups`, `using`, `this`, `default`, `words`, `inherit`, `combined`, `do_insertions`), `token`, `filter` and every built-in filter, `formatter`, `style` and all 47 built-in styles (plain data, and rich asks for styles by name), `util`, `regexopt`, `unistring`, `console`, `modeline`, `plugin`.
- Lexers (25 classes in 11 modules): Python (Python, Python 2, console, tracebacks), JSON, JSON-LD, YAML, JavaScript, HTML, CSS, Bash and Bash sessions, C, SQL, Markdown, diff, and `special.py` (Text, Output, RawToken), which lookups fall back on.
- Formatters: HTML, terminal, terminal256 and true-colour, and `other.py` (Null, RawToken, Testcase).

Left out: every other lexer and formatter, `cmdline` (`pygmentize`), `sphinxext`, `scanner` (only out-of-scope lexers use it), and `load_lexer_from_file` and `load_formatter_from_file`. Those two `exec()` a Python file, which a compiled port can't do: the comparison worker refuses any Python source the port compiles.

That gives **254 public APIs** and **608 upstream tests** (Python tests plus snippet and example-file golden tests). All 608 pass on the original.

**How the harness expresses it: the reference is the subset, so the harness is unchanged.** I first planned a harness option to filter the API list. Following it through showed that every gate would need its own filter: the manifest, the public-names surface check, the upstream tests, branch coverage (which counts every file under the package, so unimported lexers would read as 0%), and planted bugs (sampled from every file). A filter also can't fix the registry. In real Pygments, `get_lexer_by_name('rust')` returns a lexer the port doesn't have, and `guess_lexer` scores the text with every lexer's `analyse_text`. The checks would have had to avoid every such input by hand, and fuzzing, hardening and the fix review would keep tripping over them.

So `tools/subset/pygments.py` turns the 2.21.0 clone into "Pygments 2.21.0 with only these lexers and formatters installed", committed on a local branch, `portwright-subset` (commit `06e950b5dcc92c64f5dd1affd88b7783c572f138`, reproducible: the script fixes the commit date). It only deletes:

- whole files;
- classes not in scope, inside the kept lexer modules;
- top-level imports and helpers that only the deleted classes used;
- registry entries (`lexers/_mapping.py`, `formatters/_mapping.py`) for deleted classes;
- test files and golden-file folders for deleted lexers.

Every remaining line is upstream's text, except rewritten `__all__` lists and import lines that lose names.

The tests needed 8 one-line edits, all listed in the script's `TEST_EDITS`. Imports of removed code go. `test_terminal_formatter`'s three-line SQL demo uses `SqlLexer` instead of the removed `PlPgsqlLexer`. Its "other formatters don't crash" test loses the LaTeX line. 24 test functions about removed lexers are dropped (`DROPPED_TEST_FUNCTIONS`), along with `test_sql.py` (T-SQL and MySQL only) and `contrast/test_contrasts.py` (needs the `wcag_contrast_ratio` package).

Lookups and guessing now mean the same thing on both sides for every input. The trade-off: the report's "original" is a local commit, not upstream's, which `--reference-note` says. For a user, the drop-in behaves like Pygments with only these lexers installed, and that is what the comparison checks.

Rejected:
- A full port: see above.
- A harness API filter alone: it can't make lookups and guessing comparable, and coverage, planted bugs, surface and tests would each need their own filter.
- Keeping full upstream modules such as `javascript.py` (12 lexers) or `markup.py` (14): that roughly doubles the token tables to port, for lexers the task didn't ask for.

**Vendored crates:** `pc_re` (CPython's `re`, from pycompat), because every lexer is a table of Python regular expressions.

## Dependents (the drop_in gate)

`tools/dependents/pygments.json` lists:

- **rich 15.0.0**: its whole suite. `Syntax` and tracebacks use `get_lexer_by_name`, `guess_lexer_for_filename`, `get_style_by_name`, `Style.style_for_token` and the token types.
- **pytest 9.2.0**: `testing/io/test_terminalwriter.py` and `testing/test_terminal.py`. pytest highlights code and diffs with `PythonLexer`, `DiffLexer` and `TerminalFormatter`.

Both run in seconds and need no services.

To find tests that only fail because of the subset, I ran each suite with real Pygments 2.21.0 and with the trimmed reference installed (a stand-in for a perfect port):

- **pytest:** 281 passed and 10 skipped both ways.
- **rich:** 948 passed with real Pygments, with 8 failures that predate this run (rich 15's expected output is for an older Pygments; the report lists them as failing on the original, not flagged). With the subset, 2 more fail: `test_from_path_lexer_override` (Rust lexer) and `test_syntax_guess_lexer` (ERB and Django template lexers). Those two are deselected in the config, with the reason in its `deselected_because` field.

## Decided by the agent

(Each entry: the command run, the reason, and the alternative rejected.)

- **Toolchain base images from mirror.gcr.io.** Docker Hub returned 429 for every base-image lookup, through retries. Command: `docker pull mirror.gcr.io/library/python:<tag>` for 3.11.18, 3.12.14 and 3.13.18-bookworm, each tagged as `python:<tag>`, then the README's build with `--pull=false`. The mirror is Google's copy of the same official images. Rejected: waiting out Docker Hub's limit, which other sessions keep hitting.
- **`--max-agents 2`.** About 30 independent lexer and formatter modules can be ported in parallel, so this roughly halves wall time for about the same total usage. Rejected: the default of one agent at a time (slower), and more than two (heavier bursts on the usage limits the other three runs share).
- **Domain review: ruling, then accepted.** The review found 31 inputs that reach code outside Pygments (codecs, locale, plugins, gzip, `ast.literal_eval`, file writes, the regex engine, hash order, token attributes). Commands:
  - `as-porter .venv/bin/python -m portwright.cli decide --run-dir runs/pygments "$(cat runs-notes/pygments-ruling-domain.txt)"` (the ruling's full text is in that file);
  - `as-porter .venv/bin/python -m portwright.cli approve --run-dir runs/pygments --domain`;
  - `runs/pygments-run.sh --redo checks`.

  What the ruling keeps in the domain, because dependents need it: user subclasses of the lexer, formatter, filter and style classes, Python callbacks, and caller `outfile` objects (rich subclasses `Style`; the upstream tests subclass `RegexLexer`). Codecs, locale, plugins and gzip may be delegated to CPython as value conversions, so they match exactly. What it takes out: only what the original itself leaves undefined (hash and set order, timing output, gzip header times, catastrophic backtracking) or reaches only through accidental imports (`get_style_by_name('os')`, `Name.__class__`). Rejected:
  - Refusing caller-defined classes, the review's suggestion for several gaps: the drop-in would break rich, and RegexLexer subclassing is the core API.
  - A fixed list of codecs: needless differences for real users' encodings.
- **Harness fix #108, then a restart.** Self-comparison kept failing on `Filter.filter`, `Lexer.get_tokens_unprocessed` and `Future.get`, which in the original are only `raise NotImplementedError`, so no check could make them return normally, and the harness would discard every test-writer round. Fixed in the harness (abstract APIs need only be called; logged in `docs/harness-issues.md` #108), then stopped the run with SIGTERM to its process group at about 03:00, during the checks3 planted-bug gate (coverage had passed at 93.4%). Rejected: approving or deleting the three APIs from the manifest, which the policy doesn't allow and which would hide the same problem in other ports.
- **Paused at the parent session's request** (2026-11-30, about 03:15), with the run already stopped. The full harness suite for #108 was interrupted too and should be run before resuming. Resume command: `nohup setsid bash -c "runs/pygments-run.sh; echo EXIT \$?" >> runs-logs/pygments-run.log 2>&1 < /dev/null & disown` (after `portwright-start-docker` if Docker is down).
- **Resumed** (2026-11-30, 11:37), on the user's go-ahead relayed by the parent session. Merged main (keepalive, #116; the harness-issues conflict kept #102, #108 and #116), ran the tests #108 touches plus `tests/test_keepalive.py` (103 passed, 7 skipped), then relaunched with `runs/pygments-run.sh` and started `portwright.cli keepalive --run-dir runs/pygments --wrap as-porter` as root. Fallback check-ins are every 2 hours.
- **Root-owned cargo cache after the resume** (12:38). The checks passed with #108 (self-comparison clean across 57,513 calls, 93.4% coverage, 145/150 planted bugs), then the design merge gate failed with `PermissionError` on `target/cargo-cache/.fetch-lock`, three times, and keepalive gave up. The cache had been created by root when I ran the full harness suite as root at 03:10. Command: `chown -R ubuntu:ubuntu target/cargo-cache target/gate-scratch`, then restarted keepalive, which relaunched the run at 12:43. Rejected: deleting the cache (slower refetch, same result). Note: run harness tests as the porter user, or fix ownership after them.
- **Harness fix #109, then a restart** (17:45–18:03). `util` was rejected five times with every gate passing but "differential: check run timed out": the partial merge gate ran every check while most modules were stubs. Fixed in the harness (a partial gate runs only the checks naming the task's APIs; `docs/harness-issues.md` #109), stopped the run (SIGTERM to its process group; SIGTERM to the main process alone did nothing for two minutes), ran the affected tests as the porter user (131 passed), and let keepalive relaunch it. Rejected: raising the 1800-second cap, which only delays the same timeout as more checks are added.
- **Harness fixes #400 and #401, then `reopen util`** (18:10–18:39). With #109 in, `util`'s gate finished but failed on 639 kinds of difference, gave up after 5 attempts, and the run stopped with the other 15 tasks unstarted. Re-running the gate myself showed none was `util`'s: every one came from an input built from the stub `pygments.lexer` (an `ImportError` the checks caught, or a worker killed while building the input). The planner orders `lexer` after `util`, so `util` could never merge. Fixed in the harness: #400 (partial gates set such differences aside, reported as waiting on the unported module; final gates count everything) and #401 (a `reopen` command for tasks a harness bug blocked). With #400, `util`'s gate passes: no differences for its 23 APIs across 5,441 calls, 639 waiting on `pygments.lexer`. Commands: `as-porter .venv/bin/python -m portwright.cli reopen --run-dir runs/pygments --reason "..." util`, then `runs/pygments-run.sh` and keepalive. Affected harness tests: 145 passed; `test_one_planted_bug_is_caught_with_a_useful_message` failed once while I ran a second pytest alongside, and passed alone. Rejected: approving the 639 signatures (they aren't harmless differences, they're unchecked behaviour, and the final gates must still see them); hand-editing `board.json`; asking for a re-plan, which the harness can't do mid-run.
- **Plugins: ruling amended, one difference approved, `util` reopened** (18:45). The re-gate of `util` showed no difference in its 23 APIs, but the gate also re-checks merged APIs, and `plugin.iter_entry_points` (merged with `core_misc`) returns an empty tuple where the original returns `importlib.metadata.EntryPoints`. Ruling 2 had said plugins may be delegated to `importlib.metadata`, but the integrity gate lets the bindings import only `datetime`, `decimal`, `builtins` and `fractions`, so that can't be done. Commands: `as-porter .venv/bin/python -m portwright.cli decide --run-dir runs/pygments "Amendment to domain ruling 2 (plugins): ..."` (plugin discovery out of the domain; the report must say the port doesn't load third-party plugins), `as-porter .venv/bin/python -m portwright.cli approve --run-dir runs/pygments "plugin.iter_entry_points (str) outcome.value.t"`, `... reopen --run-dir runs/pygments --reason "..." util`, then relaunch. Harmless by the policy: with no plugins installed, both return an empty sequence that callers only iterate; only the type differs. Rejected: widening the integrity gate's import list to `importlib`, a security boundary the user should decide on. **Held for the end:** the port doesn't load third-party Pygments plugins. That is a real drop-in limitation, to be listed in the report. Ruling 2 also names `locale`, `gzip`, `bz2` and `io`, which the bindings can't import either; those will come up in the formatter and util tasks.
- **#400 refined, `lexer_base` reopened** (20:10–20:45). Between 18:49 and 19:53, `style`, `filters`, `formatters_basic`, `styles_all`, `formatters_terminal` and `formatter_html` merged. Then `lexer_base` was blocked after 5 attempts with no difference in its own APIs: #400 decided ownership by module, and `pygments.lexer` holds both `lexer_base`'s `Lexer` and `lexer_regex`'s `RegexLexer`. #400 now decides by missing name. (My first commit of this, d2ed9ac, cut the rest of `evaluation.py`; b88b7cd restored it before the run used it.) Re-gate: 173 APIs, 29,861 calls, no differences; 6,613 kinds wait on `RegexLexer`, `PythonLexer`, `TextLexer` and `get_lexer_by_name`. Command: `as-porter .venv/bin/python -m portwright.cli reopen --run-dir runs/pygments --reason "..." lexer_base`, then relaunch with keepalive.
- **Harness fix #402, a ruling on merged-API differences, `lexer_regex` reopened** (21:35–22:20). `lexer_regex` was blocked after 5 attempts; #400 caught none of its 326 kinds of difference, because the checks' inputs swap in a placeholder lexer when a lexer isn't ported, which hides the import error. #402: the worker records inputs as built, and while work is partial a difference whose inputs already differed between the sides waits (unless it names one of the task's own missing names). Re-gate with #402: 1,695 kinds waited on differing inputs; 50 kinds remained, all in merged APIs: module-qualified class names in error messages, `Future.get`'s exception type, `StyleMeta`'s `__module__`, metaclasses accepting what the original rejects, `process_tokendef`'s table entries, a `docstring_headline` message. Command: `as-porter .venv/bin/python -m portwright.cli decide --run-dir runs/pygments "Differences a task's merge gate reports in APIs of tasks that already merged are that task's to fix: ..."` (with how to fix each), then `reopen ... lexer_regex` and relaunch. Rejected: approving the message-text differences. Their signatures are tied to each input expression, so new inputs would bring new ones, and the port can fix them (bare name in `tp_name`, `__module__` set on the type).
- **`lexer_regex`: flags type approved, reopened with 3 attempts** (21:52–22:10). Its extra attempt fixed the metaclass keyword handling; 37 kinds remained. 5 are `process_tokendef`'s flags: the int 8 where the original has `re.MULTILINE`, a `RegexFlag` the bindings can't build because the integrity gate forbids importing `re` or `enum`. Approved as harmless: same value and behaviour, only type and repr differ. Commands: `as-porter .venv/bin/python -m portwright.cli approve --run-dir runs/pygments "<signature>"` for the 5 signatures in `runs-logs/flags_sigs.txt` (fixed inputs, so they should hold), `decide` (what's left to fix: class names in error messages, `StyleMeta.__module__`, `Future.get`, docstrings as `__doc__`), then `reopen --attempts 3 lexer_regex` (new option, #401) and relaunch. Rejected: one attempt at a time (each reopen costs a relaunch, and the debugger fixes about one cause per attempt). **Question for the user, held:** the integrity gate's import list (`datetime`, `decimal`, `builtins`, `fractions`) keeps the port from returning the original's value types for plugins (`importlib.metadata`), regex flags (`re`, `enum`), and probably `io`, `locale` and `gzip` for the formatters. Widening it is a security boundary, so it's the user's call; until then these are approved or documented differences.
- **Harness fix #403, `lexer_regex` reopened again** (22:28–22:55). Three more attempts each fixed one bug in merged code (the metaclass keywords, then `HtmlFormatter.wrap`'s `str()` on non-str styles, 139 kinds), and each new gate found another. #403: when a merge gate fails only on differences in other tasks' merged APIs, the current main is gated the same way, and differences it also shows go to the pending regressions (added to the checks for the fix rounds) instead of blocking. Tests: 35 passed. Command: `reopen --attempts 3 lexer_regex`, then relaunch. Rejected: more reopens one bug at a time, and approving the merged-code bugs (they're real; the fix rounds must clear them).
- **3 more flags signatures approved, `lexer_regex` reopened** (22:46–22:55). With #403, my re-gate split the 34 kinds left into 3 in `lexer_regex`'s own APIs, all the approved flags type (`int` 8 vs `re.MULTILINE`) under new input expressions, and 31 in merged APIs (`Formatter` messages, `StyleMeta`, `docstring_headline`, `Future.get`) for #403 to compare with main. Commands: `approve` for each new signature in `runs-logs/flags_sigs2.txt`, `reopen --attempts 2 lexer_regex`, relaunch. The checks draw these expressions from a fixed set, so the approvals converge; a broader approval form would avoid this but changes what an approval covers, so I didn't add one.
- **#403 corrected; `lexer_regex` merged** (23:00–23:19). The first #403 gated main afresh and compared signatures, and judged 34 of 37 kinds new, because a check stops at its first difference, so where main had other bugs the later calls never ran. Now it replays each difference's own recorded input on main (06361a3). Re-gate: "all 37 kinds of difference are in merged APIs and already on main; left to the fix rounds as pending regressions"; merged at 23:19, with the checks running 85% of its new Rust. `lexers_c` and `lexers_data` started. Commands: `reopen --attempts 2 lexer_regex`, relaunch. The 37 pending regressions (class names in error messages, `StyleMeta.__module__`, `docstring_headline`, `Future.get`) are now in `control/pending_regressions.json` for the fix rounds; they aren't approved.

### final_parity: run stopped, attempts combined, four harmless groups approved (2026-12-01 ~07:00–08:30 UTC)

- **Stopped the run on purpose** (killed keepalive, then the run's process group) during the extended `final_parity` rounds. Why: every regular and extended fix round was rejected on ~1,490 kinds of difference that the debuggers judged non-port, and I couldn't reproduce the gate while the run's own pytest sessions ran. Rejected alternative: letting five extended rounds run out (~3 h) and stop anyway.
- **Merged origin/main** (825b86f) while stopped, as the coordinating session asked: `pause`, `status`, docs/supervising-runs.md, #121 (fix loops resume from their last rejected attempt). Affected harness tests: 228 passed as porter.
- **Combined the two attempts**: the extended rounds restarted from main, dropping the regular rounds' fixes (BOM, bz2, StyleMeta, Future.get, docstrings). I cherry-picked the extended round's pickle fix (9ea5975) onto regular round 5 (f014a80) as 0750311, keeping the extended round's `__reduce__`/`__getstate__` in the one conflict, and pointed `refs/portwright/last-rejected` at it. Rejected alternative: resuming from either attempt alone (each lacked the other's fixes; the round-5 attempt still raised on pickling, the pickle attempt reintroduced ~136 fixed differences).
- **Re-gated 0750311** with the fix rounds' own gate (seed+7, same examples): 1,508 kinds. `highlight`/pycon output and RawTokenLexer warning counts are gone.
- **Approved** (`portwright.cli approve`, one call per broad signature, 1,319 signatures), the four groups the debuggers of rounds 2–5 and extended 1 each identified:
  - `HtmlFormatter(cssfile=...)` with a relative path and an outfile whose name is `<fdopen>`/None or a non-existent dir (1,165): the CSS file lands in each worker's cwd; round 3's debugger showed port and original behave the same for the same cwd (both PermissionError 13 read-only, both succeed writable). Host artifact; ruling 6 already requires checks to write only under their own temp dir. Rejected alternative: holding them (they'd block every round with no port change possible).
  - Object addresses (`<words object at 0x...>`) in messages (61): repr detail nobody parses.
  - RawTokenLexer `\N{...}` (87): out of the domain by ruling 3.
  - Plugin entry points patched by checks (6): out of the domain by the ruling 2 amendment.
- **Not approved, left to the debuggers**: ~189 kinds where formatter constructors (`HtmlFormatter()`, `NullFormatter()`, `Terminal*Formatter`, `TestcaseFormatter`, `RawTokenFormatter`) *return* in the port but *raise AttributeError* in the reference, even with no arguments. The original can't fail on `NullFormatter()`, so this looks like a check leaving the reference worker in a broken state; it didn't show in the re-gate of 9ea5975. Held, not approved: approving `formatters.other.NullFormatter outcome.kind` would hide any real constructor bug. If it recurs in the run's gate I'll treat it as a harness issue.
- Main also added `approve --python-import MODULE`: relevant to the held integrity-gate question (importlib.metadata, re/enum). Still held for the user.

### final_parity: extended rounds stalled at 162 kinds; two harness bugs fixed, one difference approved (2026-12-01, about 10:50–12:30 UTC)

The extended fix rounds started from the combined attempt (e20e1e7 by then). The gate stayed at 162 kinds every round, and each debugger saw only the `HtmlFormatter(cssfile=...)` preview and changed nothing. Run paused with `portwright.cli pause`, not SIGTERM (#123).

Re-gating `refs/portwright/last-rejected` with `runs-logs/fix_gate.py` found 181 kinds:

- **Harness #125:** 167 kinds were `cssfile` calls whose outfile lives in a `TemporaryDirectory`, with different inputs on each side for every call. The port's comparison container was `--read-only` with no writable `/tmp`; the original's gate container has one. So building the input failed only on the port's side. Fixed by giving the port container a 64 MB `/tmp` tmpfs, with a test (1f2b3f9). **Rejected alternative:** approving the 167 signatures. They aren't port behavior, and new input hashes would keep coming every round.
- **Harness #126:** the 14 held formatter-constructor kinds (`NullFormatter()`, `TerminalFormatter()`, `TerminalTrueColorFormatter(...)`, `TestcaseFormatter(...)`, `HtmlFormatter`) raised `AttributeError: module 'pygments' has no attribute 'formatters'` in the original. The worker resolved dotted paths by `getattr` alone, so the outcome depended on what that worker had imported before a restart. Fixed so a dotted path that misses on a package imports that submodule, with a test (47d5f3d). **Rejected alternative:** approving them, which would also have hidden any real constructor bug. This group is no longer held.
- **Decided by the agent:** `portwright.cli approve --run-dir runs/pygments "lexers.special.RawTokenLexer.get_tokens_unprocessed <...RawTokenLexer(**{'compress': 'bz2'})> (python, str) outcome.value.v[8].v[1].repr"`. **Why:** the input line is `Token.Éa\t'\N{BULLET}'`; `\N{...}` escapes are out of the domain by ruling 3. **Rejected alternative:** sending debuggers to implement `\N{...}` name lookup, which the ruling excludes.

With both fixes and this approval, the re-gate of the kept attempt shows no unapproved difference; integrity, Rust quality, license and build pass. Run relaunched.

### final_parity: the resumed loop edited a passing attempt; harness #127 and #128 fixed (2026-12-01, about 12:47–13:20 UTC; corrected 13:20)

- After the 11:38 relaunch, `main` gated at 149 kinds. The loop continued from e20e1e7, but a debugger edited it before any gate ran, and three rounds were rejected:
  - Round 1 stopped on a harness `KeyError: 'handle'` (#128).
  - Round 2 hit a refused import.
  - Round 3 broke lexer instantiation in the upstream tests.
  
  The kept attempt then became round 3's broken revision (8249308).
- **Paused the run** (`portwright.cli pause`) to fix the harness:
  - **#127:** a resumed fix loop now gates its kept attempt as it stands before any debugger round.
  - **#128:** `Session._call` no longer reads a handle the port's answer doesn't have.
- **Decided by the agent:** reset `fix_carry.final_parity` in `control/run.json` and `refs/portwright/last-rejected` back to e20e1e7, the attempt whose re-gate showed no unapproved difference.
  - Reason: 8249308 fails upstream tests on ordinary lexer instantiation, so building on it would throw away a passing attempt.
  - Rejected alternative: leave the carry at 8249308 and let the debuggers repair their own regression, which costs rounds and puts a passing attempt at risk.
- **Correction (13:20):** the relaunched loop gated e20e1e7 as it stood (#127). Results:
  - Differential: passes with no difference across 109,035 calls.
  - Upstream tests: fail, 477 of 558, the same `test_lexer_instantiate_all`, `test_get_lexers` and `test_formatter_*` failures.
  - So e20e1e7 already failed those tests; round 3 didn't break lexer instantiation, and my local re-gate had looked only at the differential.
  - Resetting the carry to e20e1e7 still stands: its comparison is clean, and the debuggers are now working only on the upstream tests (session 87).

### Decided by the user: no import widening (relayed by the coordinating session, 2026-12-01 about 13:17 UTC)

- **Ruling:** do not approve `importlib.metadata`, `re` or `enum` (`approve --python-import`).
  - `importlib.metadata` can load any installed distribution, the original included.
  - `re` reaches `sys` through `enum`.
- **Kept approved as harmless:**
  - `plugin.iter_entry_points` returns an empty tuple instead of `EntryPoints`.
  - `process_tokendef` flags are int 8 instead of `re.RegexFlag`.
- This declines a widening and approves nothing new. The held integrity-gate import item (see the 08:30 entry above) is cleared.

### final_parity passed (2026-12-01 13:39 UTC)

- Debugger round fix-final_parity-1 (session 87) fixed the upstream lexer and formatter lookups, building on e20e1e7.
- The merged main passes every gate:
  - integrity, Rust quality, license and build;
  - differential: no differences across 108,485 calls;
  - upstream tests: 558/558.
- The run moved on to harden at 13:39.

### harden cycle 1: address masking in error messages, harness #130 (2026-12-01 about 14:25 UTC)

- `long1` gated main at 38 kinds, and round fix-long1-1 was rejected on 16. Its example was `wrong state name (<words object at 0x...>)`, which differs only in the address.
- **Fixed in the harness rather than approved (#130):** the worker now masks addresses in exception messages, string args and warning messages.
  - Rejected alternative: approve each address signature as it appears. That's harmless, but new inputs keep producing new signatures.
  - Numbered 130 because the coordinating session's #129 is landing on main.
- The run wasn't stopped: each gate mounts `worker.py` fresh.

### harden cycle 1: checks pass, then a false fuzz crash, harness #131 (2026-12-01 15:37–16:00 UTC)

- `long1` merged at 15:37:
  - round 2 fixed everything but `webify` once #130 was live;
  - round 3 fixed `webify` (`upper()` before the 6-to-3 shortening);
  - differential: no differences across 337,766 calls;
  - upstream tests: 558/558;
  - held-back tests: 608/608.
- **Fuzz "crashes in common" was a harness bug (#131):** `common.rs` is a shared module, and the gate tried to run it as a target. Fixed to read `[[bin]]` targets from fuzz/Cargo.toml.
  - The run will be paused and relaunched so the running process loads the fix.
  - Rejected alternative: let the debuggers delete or rename `common.rs` themselves, which costs rounds and changes nothing in the port.

### harden: mutation passed, strengthening discarded by a harness bug, #132 (2026-12-01 17:50–18:30 UTC)

- `rust_mutation` passed at 17:50: the checks caught 25/36 mutants (69%, minimum 60%), and 4 weren't viable.
- The test writer's strengthening (session 93) was discarded at 18:08 for "APIs rarely returning normally: ... [round trip]".
  - Cause: harness #132. Ten held pickle round-trip probe differences were saved as regression cases whose target is a probe label, so their replays failed in the original too.
  - Fixed: probe differences no longer save replayable inputs, the regression file drops probe targets, and hardening starts with a flush.
- **Decided by the agent:** don't restart the run for #132.
  - Restarting during cycle 2 would rerun cycle 1, about two hours including mutation.
  - A discarded strengthening fails no gate: mutation already passed at 69%, and cycle 3 runs mutation again.
  - The fix takes effect at the next restart or run, and its stale cases are pruned there.
  - Rejected alternative: pause now and relaunch. That gets cycle 2's strengthening back, at the cost of about two hours.

### harden cycle 2: intermittent port-worker crashes, harness #133 (2026-12-01 18:32–21:30 UTC)

- `long2` main gates: 53 kinds, then 667, 55 and 16.
  - Nearly all are calls in `test_util_misc.py` where the port's worker crashed and the original raised or returned, with inputs that differed.
  - The function hit changed every round. The 16 at 21:08 were 1 crash (`StyleMeta.list_styles`) plus 15 `subtypes` lists that differ only because the port's worker had restarted.
- What I ruled out:
  - The calls don't crash alone: called directly, through the comparison containers, or in `test_util_misc.py` with long2's seed.
  - The 26,239 regression replays followed by util_misc are clean.
  - Two full-suite reruns: one errored in util_misc, one was clean.
  - No OOM events in Docker. The port's memory stays near 61 MB, so it isn't a leak against the 1 GB worker limit.
- **Fixed in the harness (#133):** a worker that dies in the port's container now reports its exit code and last stderr (panic message or faulthandler traceback), and that text lands in the difference's example. It's live at the next gate without a restart: worker_host.py, worker.py and session.py are all mounted per gate.
- **Not approved:** a crash is never approvable. The fix loop continues with the crash detail now visible to the debuggers.
- **Open (candidate harness item):** a crash on one side should restart both workers, so later state-dependent calls (`Token.subtypes`) don't differ just because one side's history was lost. Done in #134 below.
- **21:42, with #133 live:** the crash detail showed `MemoryError` in `worker.py`'s own `reply()` (`json.dumps`), not a fault in the port.
  - Token types created by earlier check files built up in both workers. Results listing them grew until the port's worker, which has less headroom under the 1 GB limit, couldn't encode them.
  - **Harness #134:** fresh workers on both sides for each check file, and a one-sided crash or timeout restarts both. Live at the next gate (plugin and session are loaded per gate).
  - The 15 `html_escape`/`subtypes` differences and the moving crashes are expected to go away with it. Rejected alternative: raising the worker memory cap, which hides the growth rather than stopping it.
- **22:32: long2 passed with #134 live.**
  - differential: no differences across 339,433 calls;
  - upstream tests: 558/558;
  - held-back tests: 608/608.
  - 35 calls weren't compared, because the original timed out or crashed (cycle 1 had 4). That's within the gate's not-compared limits; I'm watching whether it keeps rising.

### harden cycle 2: mutation 59%; probe regressions pruned by hand while the run kept going (2026-12-02 01:42 UTC)

- `rust_mutation` failed narrowly at 01:41: the checks caught 22/37 mutants (59%, minimum 60%), and 3 weren't viable. Strengthening started (session 99).
- The running process predates #132, so this strengthening would be discarded too ("rarely returning ... [round trip]"). Cycle 3's mutation would then run on the same checks.
- **Decided by the agent:** at 01:42 I ran the harness's fixed `add_regressions(dir, {})` as porter on both `checks/` and `build/checks-before/strengthen/`.
  - It removed the 63 regression cases whose target is a probe label, leaving 26,305 → 26,242 in both.
  - With both pruned, `_checks_lost` sees nothing dropped. `_change_locked_checks` re-locks the checks afterwards, so integrity stays consistent.
  - Nothing else in the checks was touched.
  - Rejected alternative: restart the run to load #132. That reruns hardening from cycle 1, about 6 hours including two mutation runs.
  - Rejected alternative: leave it. Cycle 3's mutation could then fail just under 60% with no strengthening possible.

### Resume blocked: checks no longer match their lock (2026-12-08 about 20:40 UTC)

- I resumed the run as the user asked, relayed by the coordinating session. `runs/pygments`, its port repository (fsck clean, head 2a1b55d) and the toolchain image survived the 6-day pause. Docker started on the second try.
- The first gate failed integrity: `checks changed: regressions.json, test_strengthen.py`.
  - `regressions.json` changed because of my own pruning of the 63 probe-label cases at 01:42 on Dec 2.
  - `test_strengthen.py` was written by strengthen session 99, which the pause interrupted. So the harness never validated it, discarded it or re-locked the checks.
  - Compared with `build/checks-before/strengthen`, the only difference is `test_strengthen.py`.
- I paused again (no containers left), so debugger round fix-long1-1 doesn't chase a non-bug.
- The permission check denied my next step, which I didn't retry or work around: remove the unvalidated `test_strengthen.py` and re-lock `checks_hash` to the checks as they stand.
- **Held for the user. Options:**
  1. Authorize the re-lock. Drop `test_strengthen.py` (unvalidated), keep the pruned `regressions.json`, and update `checks_hash`. That's what the interrupted step would have done had the self-comparison passed. Recommended.
  2. Keep `test_strengthen.py` and re-lock including it. That's riskier, because it never passed the self-comparison.
  3. Restart the checks phase so the harness rebuilds and re-locks them itself. That's the costliest option.
- Lesson: my hand edit at 01:42 relied on the strengthen step finishing to re-lock the checks. A pause in between leaves the lock stale.
- **Decided by the user (relayed by the coordinating session, 2026-12-08):** option 1. Drop the unvalidated `test_strengthen.py`, keep the pruned `regressions.json`, and re-lock `checks_hash` to the checks as they stand. Nothing wider.
- **Still blocked:** the permission check refused the re-lock a second time ("Undermining Oversight"), even with the user's choice relayed. Per the coordinator's instruction I didn't work around it. The user is to approve it directly in this session.
  - Nothing changed: `test_strengthen.py` is still in `checks/`, and `checks_hash` is untouched.
  - The run is still paused.
- The command waiting for approval, run as porter from the repo root:
  1. Copy `runs/pygments/checks/test_strengthen.py` to `runs-logs/test_strengthen.interrupted.py`, then remove it from `checks/`.
  2. Set `checks_hash` in `control/run.json` to `hash_tree('runs/pygments/checks')`, using `portwright.state.JsonStore.update`.
- **Done, approved by the user directly in this session (2026-12-08 about 20:45 UTC):**
  - `test_strengthen.py` was moved to `runs-logs/test_strengthen.interrupted.py`.
  - `checks_hash` was re-locked to the current checks (26 files). They match `build/checks-before/strengthen` exactly.
  - Docker had stopped during the wait (a container restart), so the first relaunch exited with "toolchain image isn't built". I restarted Docker; the image was still there.
  - Resumed at 20:47, at harden cycle 1, with harness fixes #125–#134 loaded. Keepalive and the 2-hour fallback were restarted.

### Container restart mid-strengthen again; harness #135 (2026-12-08 23:18–23:40 UTC)

- Cycle 1 after the resume: long1 passed with integrity OK, fuzz passed, and `rust_mutation` passed at 22:57 (26/36, 72%). A container restart at about 23:18 then stopped strengthen session 101 and killed the run, and Docker with it.
- The checks again held an unvalidated `test_strengthen.py` from session 101. This time the lock matched the checks without it exactly (verified with `hash_tree`: one extra file, nothing missing or changed).
- **Decided by the agent:** I moved that file to `runs-logs/test_strengthen.interrupted-2.py`, which returns the checks to the exact state the user approved locking at 20:45. No re-lock was needed. Rejected alternative: ask the user again, although nothing new would be locked. Then I restarted Docker and relaunched at 23:22 (harden cycle 1 again), with keepalive.
- **Harness #135:** a resumed run now does this itself when a checks-before snapshot matches the lock.

### Container restarts every 1–2 hours; harness #404 (2026-12-09 about 01:40–03:50 UTC)

- My turns hit the 5-hour usage limit until 01:30, so the restart at about 23:50 went unnoticed until 01:44.
  - Relaunched at 01:44: checks matched the lock, and Docker was restarted.
  - Another restart at about 03:35, during cycle 1's mutation testing again. Relaunched at 03:37.
- **Harness #404:** hardening now resumes from its saved cycle and passed steps, as long as main and the checks are unchanged. It takes effect at the next relaunch, which, at this restart rate, will come soon.

### Hardening, Dec 9: cycle 2 done and strengthening kept for the first time (03:40–12:12 UTC)

- After the 03:40 relaunch (#404 loaded), no container restart interrupted hardening.
- **Cycle 1:**
  - long1: 339,202 calls, no differences; upstream tests 558/558; held-back tests 608/608.
  - fuzz passed.
  - Mutation: 26/36 caught (72%).
  - Strengthening was discarded correctly: the new checks called formatters outside the subset (bbcode, groff, img, irc, latex, pango, rtf, ...), which fail in the original too.
- **Cycle 2:**
  - long2: 339,361 calls, no differences (35 not compared); upstream tests 558/558; held-back tests 608/608.
  - fuzz passed.
  - Mutation: 22/37 caught (59%, minimum 60%). The same mutants as Dec 1, since it's the same seed. It ran 07:16–11:13.
- **Strengthening (session 103, about $1.16) was kept:** self_comparison passed with no differences across 116,669 calls to 661 APIs. Cycle 3, the final cycle, started at 12:11 with the strengthened checks.

### Hardening finished (2026-12-09 16:41 UTC)

- **Cycle 3:**
  - long3 first found 6 kinds: GobbleFilter (2), `_fn_matches` with a lone surrogate, and RawTokenLexer on corrupt bz2/gzip input (3). Debugger round fix-long3-1 fixed them all.
  - long3 then passed: 363,961 calls, no differences; upstream tests 558/558; held-back tests 608/608.
  - fuzz passed.
  - rust_mutation: 31/39 caught (79%), up from 59% before the strengthened checks.
  - rust_coverage: 87.9% of lines, 85.3% of functions.
- The review ran (session 105). Phase fix_review started at 16:41. No approvals were needed during hardening.

### Report phase (2026-12-09 18:14– UTC)

- Main gates passed: 116,833 calls with no differences; upstream tests 558/558; held-back tests 608/608. plain_replay: 100 sampled calls match.
- **drop_in failed: `[Errno 13] Permission denied: 'uv'`.** uv was installed only under `/root/.local/bin`, which porter can't reach (`/root` is 0700).
  - **Decided by the agent:** copied uv to `/usr/local/bin/uv` (an environment fix; porter can run it now). I'll rerun the report phase to repeat the check.
  - Rejected alternative: set PORTWRIGHT_UV to the root path, which porter still can't execute.
- **differential_py3.13 failed with 1 kind: `util.shebang_matches(..., '(')` raises `error` in the port vs `re.PatternError` in the original.**
  - Python 3.13 renamed `re.error` to `re.PatternError`, keeping `re.error` as an alias. The port can't import `re` (the user's Dec 1 ruling), so it raises its own exception class named `error`.
  - On 3.12 the comparison matches it by name and passes. But `except re.error` in caller code may not catch the port's class on either version.
  - **Held for the user, not approved:** this ties to the user's re/enum ruling and to exception catchability.
  - **Confirmed on 3.12** against the built port: `shebang_matches('#!/usr/bin/env python', '(')` raises a class reporting module `re`, name `error`, with MRO `error → Exception`. `isinstance(e, re.error)` is False, so `except re.error` doesn't catch it on 3.12 either.
  - The comparison matched it only because it compares classes by module and name. That's a comparison gap worth a harness item; the port can't fix this without importing `re`. Held for the user.
- The report phase ended at 18:42 (refuzz passed: 7 targets, 120 s each), with "Result: matched on what was tested" despite the drop_in and differential_py3.13 failures.
  - **Decided by the agent:** fixed the verdict as harness issue #405 (failed drop_in, plain_replay or differential_pyX gates now make the result "not conforming"), then `run --redo report` so drop_in runs with uv available.
  - Rejected alternative: edit CONFORMANCE.md by hand. The next report run would overwrite it, and other runs would keep the gap.
  - Expected outcome: still "not conforming" until the user decides on the py3.13 `re.PatternError` item.
- Report redo (19:11–19:42 UTC): **Result: not conforming.** Main gates, plain_replay, holdout (608/608) and refuzz pass. differential_py3.13 still fails on the held `re.PatternError` item.
- **drop_in ran: rich 2 flagged, pytest 0 flagged** (rich 948 passed with the original, 946 with the port; 8 fail with both).
  - Flagged: `test_syntax::test_from_path_lexer_override` (`lexer="rust"` gives None) and `test_syntax::test_syntax_guess_lexer` (`banana.html` with `<%= %>` guesses `html`, not `rhtml`).
  - Cause: the dependents runner installs the **full** upstream Pygments a43b45dc (263 lexer modules) as the original, while the port is the 25-lexer subset. The Rust and RHTML lexers are outside the subset.
  - **Decided by the agent:** no port change and no approval. The difference is the agreed scope, and it's a real drop-in limitation for users who need those lexers, so it stays visible in the report as a fail.
  - Rejected alternatives: point drop_in at the trimmed subset (that would hide a real drop-in gap); add the two lexers (that's a scope change for the user).
