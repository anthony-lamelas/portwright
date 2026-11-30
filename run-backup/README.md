# Pygments run backup

A snapshot of the paused Pygments run (2026-11-30, about 03:30 UTC), in case the container is reclaimed. It holds:

- `runs/pygments`: the run directory, with the port's git repository and the checks;
- `target/src/pygments`: the Pygments clone with the trimmed reference on branch `portwright-subset` (commit `06e950b5`);
- `runs/pygments-run.sh`: the launch script.

Left out: build output (`*/target/*`, `runs/pygments/build`), the agents' session homes, credentials, `.env*`, fuzz corpora and `__pycache__`. `checks/corpus` is kept, because the checks read it. The tarball contains no `sk-ant-` strings.

Restore from the repository root, then resume as `runs-notes/pygments-decisions.md` says:

    tar -xzf run-backup/pygments-run-backup.tgz
