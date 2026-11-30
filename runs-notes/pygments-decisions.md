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
- **Harness fixes #110 and #111, then `reopen util`** (18:10–18:39). With #109 in, `util`'s gate finished but failed on 639 kinds of difference, gave up after 5 attempts, and the run stopped with the other 15 tasks unstarted. Re-running the gate myself showed none was `util`'s: every one came from an input built from the stub `pygments.lexer` (an `ImportError` the checks caught, or a worker killed while building the input). The planner orders `lexer` after `util`, so `util` could never merge. Fixed in the harness: #110 (partial gates set such differences aside, reported as waiting on the unported module; final gates count everything) and #111 (a `reopen` command for tasks a harness bug blocked). With #110, `util`'s gate passes: no differences for its 23 APIs across 5,441 calls, 639 waiting on `pygments.lexer`. Commands: `as-porter .venv/bin/python -m portwright.cli reopen --run-dir runs/pygments --reason "..." util`, then `runs/pygments-run.sh` and keepalive. Affected harness tests: 145 passed; `test_one_planted_bug_is_caught_with_a_useful_message` failed once while I ran a second pytest alongside, and passed alone. Rejected: approving the 639 signatures (they aren't harmless differences, they're unchecked behaviour, and the final gates must still see them); hand-editing `board.json`; asking for a re-plan, which the harness can't do mid-run.
- **Plugins: ruling amended, one difference approved, `util` reopened** (18:45). The re-gate of `util` showed no difference in its 23 APIs, but the gate also re-checks merged APIs, and `plugin.iter_entry_points` (merged with `core_misc`) returns an empty tuple where the original returns `importlib.metadata.EntryPoints`. Ruling 2 had said plugins may be delegated to `importlib.metadata`, but the integrity gate lets the bindings import only `datetime`, `decimal`, `builtins` and `fractions`, so that can't be done. Commands: `as-porter .venv/bin/python -m portwright.cli decide --run-dir runs/pygments "Amendment to domain ruling 2 (plugins): ..."` (plugin discovery out of the domain; the report must say the port doesn't load third-party plugins), `as-porter .venv/bin/python -m portwright.cli approve --run-dir runs/pygments "plugin.iter_entry_points (str) outcome.value.t"`, `... reopen --run-dir runs/pygments --reason "..." util`, then relaunch. Harmless by the policy: with no plugins installed, both return an empty sequence that callers only iterate; only the type differs. Rejected: widening the integrity gate's import list to `importlib`, a security boundary the user should decide on. **Held for the end:** the port doesn't load third-party Pygments plugins. That is a real drop-in limitation, to be listed in the report. Ruling 2 also names `locale`, `gzip`, `bz2` and `io`, which the bindings can't import either; those will come up in the formatter and util tasks.
- **#110 refined, `lexer_base` reopened** (20:10–20:45). Between 18:49 and 19:53, `style`, `filters`, `formatters_basic`, `styles_all`, `formatters_terminal` and `formatter_html` merged. Then `lexer_base` was blocked after 5 attempts with no difference in its own APIs: #110 decided ownership by module, and `pygments.lexer` holds both `lexer_base`'s `Lexer` and `lexer_regex`'s `RegexLexer`. #110 now decides by missing name. (My first commit of this, d2ed9ac, cut the rest of `evaluation.py`; b88b7cd restored it before the run used it.) Re-gate: 173 APIs, 29,861 calls, no differences; 6,613 kinds wait on `RegexLexer`, `PythonLexer`, `TextLexer` and `get_lexer_by_name`. Command: `as-porter .venv/bin/python -m portwright.cli reopen --run-dir runs/pygments --reason "..." lexer_base`, then relaunch with keepalive.
