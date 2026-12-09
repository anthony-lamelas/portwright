# tomli port: decisions

Run: `runs/tomli`, tomli 2.5.0 (`a2a578949199336ebc3884eeba4aede87da41ef2`), Python 3.12.14 (plus a 3.13 comparison).

## Decided by the agent

1. **Benchmarks measure `loads()` on realistic documents.**
   Command: `portwright.cli decide --run-dir runs/tomli "Benchmarks (checks/benchmarks.json) must measure loads() on realistic whole TOML documents ..."` (before the run started).
   Reason: tomli's value is parsing speed on real files (pyproject.toml, lock files); a benchmark set of short snippets would mostly measure call overhead.
   Rejected: leaving the benchmark choice to the test writer unguided.

2. **Dependents: tomli-w 1.2.0 and validate-pyproject 0.27, with `tomllib` aliased to `tomli`.**
   Both import the standard library's `tomllib` on Python 3.11+, so on the gates' Python 3.12 they would never reach tomli. `tools/dependents/tomli.json` sets `"module_aliases": {"tomllib": "tomli"}`, a new option (harness issue #200) that binds `tomllib` to the installed tomli in every run, original and port alike.
   Rejected: running dependents on Python 3.10 (the port's wheel is built for the gates' Python), and dependents that import tomli unconditionally (none found that are well known and quick to test; nearly every project switched to `tomllib` on 3.11+).

3. **Copied `uv` to `/usr/local/bin` so the run's user can run it.**
   The drop_in gate failed with `Permission denied: 'uv'`: the only `uv` was `/root/.local/bin/uv`, which the `ubuntu` user (as-porter) can't reach. Command: `install -m 755 /root/.local/bin/uv /usr/local/bin/uv`, then `run ... --redo report`.
   Rejected: `PORTWRIGHT_UV` in the run's environment, which keepalive's relaunch wouldn't carry.

4. **Reran the final gates (`--redo report`) after fixing harness issue #202.**
   `differential_py3.13` couldn't import the port on Python 3.13 because the worker's guard refused unmarshalling of the interpreter's own frozen modules; the port itself wasn't at fault.
   Rejected: approving or ignoring the failed 3.13 gate.
