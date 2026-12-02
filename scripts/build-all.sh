#!/usr/bin/env bash
# Build every capability module. Tests need these: `echo`, `cat`, `ls` and
# `grep` are wasm modules, not builtins, so a checkout with no built modules
# can run shell builtins but not a single pipeline stage.
set -euo pipefail

modules="${1:-echo cat ls grep}"

for name in $modules; do
  echo "==> building $name"
  bash scripts/build-module.sh "$name"
done

echo "all modules built"
