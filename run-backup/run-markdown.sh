#!/bin/bash
cd /home/user/portwright
unset ANTHROPIC_API_KEY
export PATH=/usr/local/bin:/usr/bin:/bin
exec .venv/bin/python -m portwright.cli run --run-dir runs/markdown \
  --lib markdown --module markdown --source target/src/markdown --package markdown --tests tests \
  --url https://github.com/Python-Markdown/markdown --auth subscription --wait \
  --also-python 3.13 --domain-review --dependents markdown --max-agents 2 \
  --vendor pc_re=pycompat/ports/pc_re/crates/pc-re-port-core \
  --vendor pc_unicode=pycompat/ports/pc_unicode/crates/pc-unicode-port-core "$@"
