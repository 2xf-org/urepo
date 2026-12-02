#!/bin/sh
# Fails when a script of this folder does not stop at its first error.
set -eu
for script in scripts/*.sh; do
  if ! grep -q '^set -eu' "$script"; then
    echo "$script does not start with set -eu" >&2
    exit 1
  fi
done
echo "every script stops at its first error"
