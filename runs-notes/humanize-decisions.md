# humanize port: decisions

Run: `runs/humanize`, humanize 4.17.0 (`a95004512dde4e8f0269946bb4af754382347441`), branch `claude/port-humanize`.

## Setup notes

- The clone's translation catalogs were compiled (`pybabel compile --directory src/humanize/locale --domain humanize`, babel 2.17.0) before intake, as humanize's release build does (`tox -e compile-translations`). The `.mo` files are gitignored build artifacts; without them `humanize.i18n.activate()` raises `FileNotFoundError` for every locale and the comparison would never see a translation.
- The toolchain image was built from `mirror.gcr.io/library/python:*` (same tags) because Docker Hub returned 429 on every retry.
- Dependents: todoman (humanized `list` output: `naturaltime`, `naturaldate`) and shrinkray (`naturalsize`, `precisedelta` in its UI, TUI and snapshots).

## Decided by the agent

### 1. `time` blocked on an `enum` import: ruled that `Unit` is built natively, task reopened

- Command: `portwright.cli decide --run-dir runs/humanize --reopen time "humanize.time.Unit is not public ... build Unit natively ... Never reach enum indirectly"` (full text in `runs/humanize/control/human_decisions.md`).
- Reason: two attempts asked to import `enum` in the bindings so `humanize.time.Unit` could be a real `enum.Enum`, as the domain review had ruled. Python-import approvals are the user's, so the import is held. `Unit` isn't in `humanize.time.__all__`, so no documented input reaches what only a real Enum gives (`isinstance(..., Enum)`, `EnumMeta`, pickling). A native class with the same names, values, ordering, `Unit[NAME]` lookup and repr keeps every public function identical.
- Rejected: stopping the run until the user approves `enum` (the user wants runs not to stop for a person); approving the import myself (not mine to approve); reaching `enum` indirectly (evades the integrity gate).
- Needed a harness fix: `decide` couldn't reopen a blocked task (#220).

### 2. The report's failing gates were the harness's and the container's, not the port's: fixed and the report phase rerun

- The first report (03:03 UTC) failed three gates while every other gate passed:
  - `drop_in`: `[Errno 13] Permission denied: 'uv'`. `uv` was only in `/root/.local/bin`, which `ubuntu` (the run's user, via `as-porter`) can't reach. Fixed in the container: `install -m755 /root/.local/bin/uv /usr/local/bin/uv`.
  - `differential_py3.13`: the port's worker couldn't start under 3.13 because the port guard refused the `marshal.loads` audit event that 3.13 raises for frozen stdlib modules. Fixed by merging main, which has harness fix #137 for this (the parent's instruction); my own duplicate fix was dropped.
  - `plain_replay`: 15 of 100 sampled calls "differed", all of them translated strings sampled after an `i18n.activate()`, which a lone replay can't reproduce, not even for the original. Harness fix #221.
- Command: `portwright.cli run --run-dir runs/humanize --redo report ...` (same flags as the launch).
- Rejected: approving the plain-replay differences (they aren't port differences, and approving would hide a real cheat); publishing with failing gates; dropping `--also-python 3.13` or `--dependents`.

### 3. Plain replay failed in the first rerun on a harness bug (#223): fixed, main merged, report rerun again, port published

- What happened: the first `--redo report` (07:11 UTC) passed every gate except `plain_replay`, which said "the original's replay didn't finish (exit 127)". The #221 change handed the gate the original's interpreter as a host path, and the container has no such file. Fixed by mapping it with `isolation.python()` as the other gates do. Logged as #223, with a test that fails without the fix.
- Merged origin/main (tomli and #200–#202) before the full suite, at the parent's request, so one suite run covered both changes: 506 passed, 4 xfailed. Then reran the report the same way: `as-porter env -u ANTHROPIC_API_KEY .venv/bin/python -m portwright.cli run --run-dir runs/humanize --redo report` plus the launch flags. Every gate passed. Plain replay replayed 85 calls; 15 that depend on an earlier `i18n.activate()` were skipped.
- Published `ports/humanize` like `ports/tomli`: `runs/humanize/port` without `target/`, the nested `.git`, or the fuzz corpus and artifacts (which its fuzz `.gitignore` excludes), plus `runs/humanize/checks` without `__pycache__`.
- Rejected: approving the exit-127 difference; publishing with plain_replay failing; running the suite before the merge and again after it (two 2h50m runs for one result).

### Python-import approvals: declined by the user (2026-12-09)

The user declined `approve --python-import` for `enum`, `gettext`, `threading` and `importlib.resources` (relayed by the parent session). Nothing was approved. They are no longer held. The native workarounds stay:

- `humanize.time.Unit` is a native class (not an `enum.Enum`); it isn't public.
- i18n is native: its own `.mo` parser, plural-expression evaluator, look-alike `NullTranslations`/`GNUTranslations` classes and a Rust thread-local for the active locale. `activate()` returns the port's class, not a real `gettext.GNUTranslations`.

Recorded for the run's agents with `portwright.cli decide --run-dir runs/humanize "A person declined the Python-import approvals ..."`.
