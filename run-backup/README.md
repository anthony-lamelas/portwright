# dateutil run backup

A snapshot of `runs/dateutil`, made 2026-11-30 while the run was paused, in case the container is
reclaimed overnight.

Left out: build output (`*/target/*`, `build/`), each agent session's `home` folder (token copies
and transcripts), `*.credentials*`, `.env*`, fuzz corpora and `.hypothesis` caches. The `.git`
folders of the port and its worktrees are included. A check that the archive holds no `sk-ant-`
string printed 0.

Restore, from the repo root:

```sh
tar -xzf run-backup/dateutil-run.tgz -C /home/user/portwright
```

Then resume as described under "Paused" in `runs-notes/dateutil-decisions.md`. The first build is
slower, because `build/` (the cargo cache and built sites) is recreated.
