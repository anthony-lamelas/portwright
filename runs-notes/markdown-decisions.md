# Markdown port: decisions

Run: `runs/markdown`, Python-Markdown 3.11.4 (`27c014198021f71442301319981a3ed366ae2ad1`).

## Setup choices

- Vendored `pc_re` (`pycompat/ports/pc_re/crates/pc-re-port-core`) and `pc_unicode` (`pycompat/ports/pc_unicode/crates/pc-unicode-port-core`): Markdown is built from Python `re` patterns (lookbehind, backreferences, callables in `sub`) and str methods. Rejected: letting the porter write its own regex engine or use the `regex`/`fancy-regex` crates, whose semantics differ from `re`.
- Dependents: pymdown-extensions 13.1.2 and markdown-callouts 0.4.0 (`tools/dependents/markdown.json`). Both are pure Markdown extensions with fast, service-free pytest suites. Rejected: mkdocs (large dependency tree, tests mostly about config/build, not Markdown).
- Toolchain image: Docker Hub returned 429 for the `python:*-bookworm` base images, so they were pulled from `mirror.gcr.io/library/python` (same official images) and tagged locally.

## Decided by the agent

### 1. Domain review: 13 rulings (2026-11-29)

Command: `portwright.cli decide --run-dir runs/markdown "<ruling>"`, once per line of the rulings below (full text in `runs/markdown/control/human_decisions.md`).

- **Extension API in scope (item 11).** Public classes must be importable from the same modules and subclassable from Python, with overrides called at the same points. Reason: both dependents subclass Markdown's processors (including built-in ones such as `BlockQuoteProcessor`) and use `util` helpers. Rejected: the reviewer's suggestion to refuse caller-supplied processors, which would make every dependent test fail.
- **Extensions by name (item 1).** Built-in short and dotted names resolve as in the original, with its error text. Third-party names and entry points go only as far as the allowed imports permit, and any gap is proposed as a difference. Rejected: refusing all non-built-in names silently.
- **Pygments (items 2, 3).** Match the original's no-Pygments path, which is what the comparison image has. Rejected: reimplementing Pygments.
- **Raw HTML (item 4).** Reproduce CPython 3.12.14's `html.parser` exactly. It is marked security-relevant, and 3.13-only differences are recorded, not fixed. Rejected: approximating the parser.
- **Unicode and entities (item 5).** Use CPython 3.12's Unicode data (vendored pc_unicode) and the full HTML5 entity table.
- **Config values (items 3, 6, 10).** Match the original for plain types and callables, since toc `slugify` callables are common in dependents. Rejected: refusing callables.
- **Footnote templates (item 7).** Use `str.format` semantics; attribute and index access on the argument is out of scope.
- **Non-str input (item 8).** Raise the original's exception type and message.
- **Options and files (item 9).** `tab_length` int >= 1; files and file-like objects in common encodings; other codecs out of scope.
- **Serializers (item 12).** str values, Comment and PI in scope.
- **Recursion (item 13).** Default ruling; nesting deeper than 100 levels is out of the comparison. Rejected: modelling CPython frame counts.
- **Logging and warnings (item 14).** Logging out of scope; `warnings.warn` output in scope.
- **CLI and test_tools.** The CLI only must not crash; `test_tools` is in scope as far as the allowed imports permit.

### 2. Domain review accepted

Command: `portwright.cli approve --run-dir runs/markdown --domain`. Reason: the library can't change, and the gaps are now covered by the rulings above. Rejected: stopping the run.

## Held for the user

- **Python imports for the bindings (harness #104).** Approving `xml.etree.ElementTree`, `importlib`, `unittest` (and optionally `pygments`) with `approve --python-import` is needed for a drop-in port, because the dependents hand the port real ElementTree elements and name extensions as modules. Running it myself was refused: it widens the integrity gate, which isn't among the decisions delegated to me. The parent session has been asked.

## Decided by the user

- **Python imports for the bindings:** the user approved `xml.etree.ElementTree`, `importlib`, `unittest` and `pygments` for this run (2026-11-29, relayed by the parent session), along with "no pause, keep running". Running `as-porter .venv/bin/python -m portwright.cli approve --run-dir runs/markdown --python-import xml.etree.ElementTree` from the repo root was still refused by this session's permission check, so the approvals aren't recorded in the run yet. The porting phase waits for them: starting without them would build the port around a Rust element type that would have to be redone.
