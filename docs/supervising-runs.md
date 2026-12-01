# Supervising a run from a cloud session

A port run takes hours to days. The session that starts it has three jobs: keep the run alive through container restarts, handle a stop when the run makes one, and spend as little usage as possible doing both. Last round's supervising sessions cost $14 to $58 each, mostly from reading long logs every 20 minutes (#124). This is the cheaper way.

## Start

```sh
portwright-start-docker
nohup setsid as-porter .venv/bin/python -m portwright.cli run --run-dir runs/x ... --wait >> runs/x.out 2>&1 < /dev/null &
```

Use these command forms exactly: `.claude/settings.json` allows them without a prompt. A wrapper script or a `cd ... &&` prefix doesn't match the rule.

## Watch

Run keepalive as a background task, as root:

```sh
.venv/bin/python -m portwright.cli keepalive --run-dir runs/x --wrap as-porter
```

It relaunches the run if a container restart or crash killed it, after starting Docker. It leaves alone a run that finished, stopped for a decision, or was paused. While it runs, the session counts as busy, which is what keeps the container from being restarted. It exits after 110 minutes, under the 2-hour limit on background tasks.

- Exit 0: the run is still going. Start keepalive again. Don't read logs.
- Any other exit: the run ended or stopped. Read the short report and act on it.

## Check in

```sh
.venv/bin/python -m portwright.cli status --run-dir runs/x
```

It prints whether the run is alive, its phase, the sessions and cost so far, items held for a person, and the last few log lines, with tokens redacted. Read this, not the logs. Open a log only to diagnose a specific failure.

Keep one fallback check-in every 2 hours, scheduled with `send_later`, in case a container restart killed keepalive too. At the fallback: run `status`. If the run died, run `portwright-start-docker` and start keepalive again. Then schedule the next fallback. Don't schedule check-ins more often than that.

## Pause and resume

```sh
.venv/bin/python -m portwright.cli pause --run-dir runs/x
```

This records the pause and stops the run. keepalive never relaunches a paused run, even after a restart, until `run` starts it again. Don't pause by sending SIGTERM yourself: a container shutting down sends the same signal, so SIGTERM alone can't tell a pause from a shutdown (#123).

To resume, start the run with the same command. Its state is on disk.

## Don'ts

- Don't run the harness's tests as root. They leave root-owned files in `target/` that the run, which runs as `ubuntu`, can't write. Run them through `as-porter`.
- Don't print the token, and filter `sk-ant-` from anything you show.
