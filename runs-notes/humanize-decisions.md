# humanize port: decisions

Run: `runs/humanize`, humanize 4.17.0 (`a95004512dde4e8f0269946bb4af754382347441`), branch `claude/port-humanize`.

## Setup notes

- The clone's translation catalogs were compiled (`pybabel compile --directory src/humanize/locale --domain humanize`, babel 2.17.0) before intake, as humanize's release build does (`tox -e compile-translations`). The `.mo` files are gitignored build artifacts; without them `humanize.i18n.activate()` raises `FileNotFoundError` for every locale and the comparison would never see a translation.
- The toolchain image was built from `mirror.gcr.io/library/python:*` (same tags) because Docker Hub returned 429 on every retry.
- Dependents: todoman (humanized `list` output: `naturaltime`, `naturaldate`) and shrinkray (`naturalsize`, `precisedelta` in its UI, TUI and snapshots).

## Decided by the agent

