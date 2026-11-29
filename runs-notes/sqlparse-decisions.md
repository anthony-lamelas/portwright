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

(none yet)

## Held for a person

(none yet)
