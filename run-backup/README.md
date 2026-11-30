# Markdown run backup

A snapshot of `runs/markdown` (the Portwright run state) taken 2026-11-30 03:28 UTC, while the run was paused in the checks phase. It's here so the run survives the container being reclaimed.

It leaves out `build/`, `sessions/*/home`, `*/target/*`, credentials, `.env*` and corpus folders. The `.git` folders are included, so the port repo and worktree commits survive. It was checked for secrets before committing: `tar -xOzf runs-markdown.tgz | grep -c sk-ant-` printed 0.

`run-markdown.sh` is the launcher script, which normally lives at `/home/user/run-markdown.sh`.

## Restore

From the repo root (`/home/user/portwright`), on this branch:

```
tar -xzf run-backup/runs-markdown.tgz
cp run-backup/run-markdown.sh /home/user/run-markdown.sh && chmod +x /home/user/run-markdown.sh
chown -R ubuntu:ubuntu runs/markdown
```

## Resume

Run it without `--redo`, so it picks up from the saved state:

```
portwright-start-docker && cd /home/user/portwright && nohup setsid bash -c "as-porter /home/user/run-markdown.sh; echo EXIT \$?" > /home/user/markdown-run.log 2>&1 < /dev/null & disown
```

The toolchain image `portwright-toolchain:dev` has to be rebuilt first if the container is new (see README "Using it").
