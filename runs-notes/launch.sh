#!/bin/bash
# Start (or resume) one recheck run detached, as ubuntu: runs-notes/launch.sh NAME [extra run args, e.g. --regate]
# Run dirs are runs/recheck-NAME (plus $SUFFIX if set); output goes to runs/recheck-NAME$SUFFIX.out. See runs-notes/recheck.md (#260).
set -e
cd "$(dirname "$0")/.."
name=$1; shift
case $name in
  parse) args=(--lib parse --module parse --source target/src/parse --package parse --tests tests
               --url https://github.com/r1chardj0n3s/parse --adopt ports/parse --dependents parse) ;;
  isodate) args=(--lib isodate --module isodate --source target/src/isodate --package src/isodate --tests tests
                 --url https://github.com/gweis/isodate --adopt ports/isodate) ;;
  pytimeparse) args=(--lib pytimeparse --module pytimeparse --source target/src/pytimeparse --package pytimeparse
                     --tests pytimeparse/tests --url https://github.com/wroberts/pytimeparse --adopt ports/pytimeparse) ;;
  pc_re|pc_format|pc_unicode|pc_datetime)
    note=$(grep -m1 'What the original is' "pycompat/ports/$name/CONFORMANCE.md" | sed 's/.*:\*\* //')
    args=(--lib "$name" --module "$name" --source "pycompat/shims/$name" --package "$name" --tests tests --canaries canaries
          --strict-bindings --reference-note "$note"
          --url "https://github.com/anthony-lamelas/portwright/tree/main/pycompat/shims/$name" --adopt "pycompat/ports/$name") ;;
  *) echo "unknown port $name"; exit 1 ;;
esac
mkdir -p runs && chown ubuntu:ubuntu runs
nohup setsid as-porter .venv/bin/python -m portwright.cli run --run-dir "runs/recheck-$name${SUFFIX}" "${args[@]}" \
  --auth subscription --wait --also-python 3.13 "$@" >> "runs/recheck-$name${SUFFIX}.out" 2>&1 < /dev/null &
disown
echo "started $name (pid $!)"
