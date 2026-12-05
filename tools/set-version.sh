#!/bin/sh
# Sets the version of every urepo package:
#
#   tools/set-version.sh 202612.5.0-rc.1
#
# It writes the version under [workspace.package] of Cargo.toml, and each
# exact `version = "=..."` requirement of a urepo package under
# [workspace.dependencies]. Then it updates the urepo packages in Cargo.lock.
# The release workflow runs it on the tag's version and fails when Cargo.toml
# changes.
set -eu

fail() {
  printf 'set-version: %s\n' "$*" >&2
  exit 2
}

[ $# -eq 1 ] || fail "usage: tools/set-version.sh <version>, such as 202612.5.0 or 202612.5.0-rc.1"
version=$1
printf '%s\n' "$version" | grep -Eq '^[1-9][0-9]*\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-rc\.[1-9][0-9]*)?$' ||
  fail "$version is not a version such as 202612.5.0 or 202612.5.0-rc.1"

root=$(cd "$(dirname "$0")/.." && pwd)
manifest="$root/Cargo.toml"
[ -f "$manifest" ] || fail "$manifest does not exist"

awk -v version="$version" '
  /^\[/ { section = $0 }
  section == "[workspace.package]" && /^version = "/ {
    $0 = "version = \"" version "\""
  }
  section == "[workspace.dependencies]" && /^urepo-/ && /version = "=[^"]*"/ {
    sub(/version = "=[^"]*"/, "version = \"=" version "\"")
  }
  { print }
' "$manifest" >"$manifest.new"
mv "$manifest.new" "$manifest"

cargo update --manifest-path "$manifest" --workspace --quiet
printf 'set-version: the urepo packages are at %s\n' "$version"
