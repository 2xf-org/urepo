#!/bin/sh
# Lists each ignored test that passes, as "<test target>: <test>".
# It exits with 1 when it lists one, and with 0 when it lists none.
# Run it from the root of the repository. Arguments go to cargo test.
set -u
cargo test --workspace --locked --no-fail-fast "$@" -- --ignored 2>&1 |
  awk '
    /^ *Running / { target = $2 }
    /^test .* \.\.\. ok$/ { print target ": " $2; found = 1 }
    END { exit found }
  '
