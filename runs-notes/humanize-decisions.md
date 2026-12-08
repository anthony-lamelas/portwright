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

### Held for the user

- `approve --python-import enum` (task `time`): only so `humanize.time.Unit` (non-public) can be a real `enum.Enum`. Not needed for parity of the public API.
- `approve --python-import gettext` (also requested with `threading` and `importlib.resources`, task `i18n`): the arbiter held these. The port implemented i18n natively instead: its own `.mo` parser, plural evaluator and look-alike `NullTranslations`/`GNUTranslations` classes. `activate()` therefore returns a port class, not a real `gettext.GNUTranslations`.
