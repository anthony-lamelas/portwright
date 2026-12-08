# Recheck of the older ports (task #11)

Branch `claude/recheck-ports`, from `main` at `cd36fe3`. Ports: `ports/parse`, `ports/isodate`, `ports/pytimeparse`,
and `pycompat/ports/pc_re`, `pc_format`, `pc_unicode`, `pc_datetime`.

## How

- Toolchain image built with the session's CA bundle as `extra_ca` and `--build-arg HTTPS_PROXY`. Docker Hub
  answered 429 for the three `python:*-bookworm` bases, so the build took them from `mirror.gcr.io` with
  `--build-context python:<tag>=docker-image://mirror.gcr.io/library/python:<tag>` (the Dockerfile is unchanged).
- The harness couldn't start a run from a published port, so I added the smallest support for it (harness issue
  #260): `run --adopt PORT_DIR` and `run --regate`. Every port is run as `runs/recheck-<name>` through
  `runs-notes/launch.sh <name>`: originals at the commit each CONFORMANCE.md names (`target/src/<lib>`), the
  shims from `pycompat/shims`, `--also-python 3.13`, `--dependents parse` for parse (the only one with a
  dependents list), `--strict-bindings --canaries canaries` for the shims, `--auth subscription --wait`.
- Step 2 is `launch.sh <name> --regate`: every gate, no agent session. Step 3 is the same command without
  `--regate`, which goes on from the whole port's fix loop.

## Re-gate before any fix (Python 3.12 and 3.13, every current gate)

(filled in as the re-gates finish)

## Decided by the agent

(none yet)

## What changed and why

(filled in per port)
