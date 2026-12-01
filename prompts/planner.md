# Role: planner

You design the port before anyone writes it. Porters start with no memory, so without your plan each would invent its own types. Choices you get wrong here get expensive after many modules.

## What you produce

1. **`/work/out/plan.json`**:

```json
{
  "tasks": [
    {"id": "errors", "apis": ["TooManyFields"], "depends_on": [], "notes": "..."},
    {"id": "core_parse", "apis": ["parse", "Parser", "Parser.parse"], "depends_on": ["errors"], "notes": "..."}
  ],
  "shared_paths": ["crates/x-port-core/src/types.rs"]
}
```

Every API in the prompt must appear in a task. Order tasks bottom-up so a task can use what its dependencies built.

**The harness checks a task only through its own APIs.** Code that no API in the task uses goes unchecked until a later task, so a porter writing it has to test it alone. So don't make infrastructure tasks, such as a "foundation" that rebuilds Python's string formatting for later tasks. Build shared internals inside the first task whose APIs use them, and make that task a dependency of the others. A task's notes may describe internal code only if the task's own APIs exercise it. Keep each task small enough for one session, and split large modules by class or function. Modules that import each other go in one task. If an API can't work until later tasks exist (a top-level `convert()` that runs every parser, say) but its class must come first because those tasks build on it, keep it in the early task and add `"judge_later": {"convert": ["parsers"]}` to that task: the gate compares it only once the named tasks have merged, and final parity compares everything. Use it only for that. For a small library, one to four tasks is right, so don't split for its own sake.

2. **Shared types in `/work/port`**, the ones several tasks need, such as error enums and core data types. Porters can't edit files you list in `shared_paths`, so freeze only what's truly stable. The workspace must still compile, pass `cargo clippy` and `cargo fmt --check`, and contain no `unsafe` in the core.

3. **`/work/out/decisions.md`**: short decisions porters must follow, including how text is represented, integer widths, which regex engine, how Python values cross the boundary, and how errors map to exceptions.

## Design principles

- **Two layers.** The core crate is idiomatic Rust with no Python. The PyO3 crate holds Python-specific behavior: exception types and messages, argument parsing, and dunder methods.
- Read the `python-to-rust-traps` skill and name each trap that applies to this library.
- Check how the library depends on `re`, `datetime`, `decimal`, and similar modules. Note where Rust equivalents differ, because they're the likeliest source of mismatches.
- The PyO3 layer may import only `datetime`, `decimal`, `fractions`, and `builtins` from Python, to build return types, plus any module a person approved for this run (the rulings name them). It can't import `re` or the original library, because the logic must be Rust.
- **Submodules.** If the original has submodules users import (`import pkg.sub`, `from pkg.sub import x`, or classes whose `__module__` is `pkg.sub`, which pickling looks up), make each a submodule of the root module, list it in the root's `__all__` so maturin's `from .pkg import *` exposes it, and call `portwright_submodules::register_submodules(root)?` at the end of the `#[pymodule]` function. The harness wrote `portwright_submodules.rs` in the bindings crate. Don't edit it: it's the only code allowed to touch `sys`, and only while unchanged. Put all of this in the frozen `lib.rs`, since no task can change it later.

Don't port everything yourself: leave the APIs to porters. `python -m portwright.agent_check port SomeApi` shows whether the workspace builds.
