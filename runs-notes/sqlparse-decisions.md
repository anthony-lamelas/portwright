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

### 1. Reopened the blocked lexer task with 3 more attempts (2026-11-30 03:30 UTC)

- **Command:** `as-porter .venv/bin/python -m portwright.cli retry --run-dir runs/sqlparse --task lexer --attempts 3 --reason "Four of its five attempts were spent on a harness bug (#111, fixed) ... Lexer.set_SQL_REGEX must accept keywords.PROCESS_AS_KEYWORD (and token types) as rule actions, as the original does."`
- **Why:** attempts 1-4 failed on harness bug #111 (the checks build arguments with `sqlparse.parse`, a later task's API, and the worker crashed on the partial port), not on the lexer. With #111 fixed, attempt 5 went from 431 kinds of difference to 2, both real: `Lexer.set_SQL_REGEX` raises where the original accepts `keywords.PROCESS_AS_KEYWORD` as a rule action. The `retry` command (#112) was added for this; it keeps the workspace, so the next debugger builds on attempt 5.
- **Alternative rejected:** approving the two differences. They are a different exception type on ordinary documented input (custom lexer rules, as sqlparse's docs show), so they are crucial and must be fixed, not approved. Also rejected: `--redo port`, which would throw away the lexer work.


## Held for a person

(none yet)
