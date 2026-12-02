#!/bin/sh
# Runs the version of urepo that .urepo/urepo.toml pins, so no machine
# needs a global installation. It reads `urepo = "x.y.z"` from
# .urepo/urepo.toml and the checksum for this platform from
# .urepo/urepo.lock, downloads that release once into
# ~/.urepo/versions/<version>, verifies it, and runs it.
#
# UREPO_RELEASES replaces the address releases are downloaded from, for a
# mirror.
set -eu

fail() {
  printf 'urepo: %s\n' "$*" >&2
  exit 2
}

root=$(cd "$(dirname "$0")" && pwd -P) || fail "cannot find the folder of this script"
: "${HOME:?}"

version=$(sed -n 's/^urepo[[:space:]]*=[[:space:]]*"\([^"]*\)".*$/\1/p' "$root/.urepo/urepo.toml" | head -n 1)
[ -n "$version" ] || fail "$root/.urepo/urepo.toml has no urepo = \"x.y.z\" key"
case "$version" in
  *[!0-9A-Za-z.+-]*) fail ".urepo/urepo.toml pins \"$version\", which is not an exact version" ;;
esac

dest="$HOME/.urepo/versions/$version"
if [ -x "$dest/urepo" ]; then
  exec "$dest/urepo" "$@"
fi

case "$(uname -s)-$(uname -m)" in
  Linux-x86_64) platform=linux-x86_64 target=x86_64-unknown-linux-gnu ;;
  Linux-aarch64 | Linux-arm64) platform=linux-aarch64 target=aarch64-unknown-linux-gnu ;;
  Darwin-x86_64) platform=macos-x86_64 target=x86_64-apple-darwin ;;
  Darwin-arm64 | Darwin-aarch64) platform=macos-aarch64 target=aarch64-apple-darwin ;;
  *) fail "there is no urepo release for $(uname -s) $(uname -m)" ;;
esac

expected=$(sed -n '/^\[urepo\.checksums\]/,/^\[/s/^'"$platform"'[[:space:]]*=[[:space:]]*"sha256:\([0-9a-f]\{64\}\)".*$/\1/p' "$root/.urepo/urepo.lock" | head -n 1)
[ -n "$expected" ] || fail "$root/.urepo/urepo.lock has no sha256 checksum for $platform in [urepo.checksums]"

command -v curl >/dev/null 2>&1 || fail "curl is required to download urepo $version"
name="urepo-v$version-$target"
url="${UREPO_RELEASES:-https://github.com/2xf-org/urepo/releases/download}/v$version/$name.tar.gz"

mkdir -p "$HOME/.urepo/versions"
work=$(mktemp -d "$HOME/.urepo/versions/.download.XXXXXX")
trap 'rm -rf "$work"' EXIT
trap 'exit 1' HUP INT TERM

curl -fsSL --retry 2 -o "$work/archive.tar.gz" "$url" || fail "cannot download $url"

if command -v sha256sum >/dev/null 2>&1; then
  actual=$(sha256sum "$work/archive.tar.gz" | cut -d ' ' -f 1)
elif command -v shasum >/dev/null 2>&1; then
  actual=$(shasum -a 256 "$work/archive.tar.gz" | cut -d ' ' -f 1)
else
  fail "sha256sum or shasum is required to verify urepo $version"
fi
[ "$actual" = "$expected" ] || fail "$url does not match .urepo/urepo.lock: expected sha256:$expected, got sha256:$actual"

tar -xzf "$work/archive.tar.gz" -C "$work" || fail "cannot unpack $url"
[ -x "$work/$name/urepo" ] || fail "$url has no $name/urepo"
[ -d "$dest" ] || mv "$work/$name" "$dest" || fail "cannot install urepo $version into $dest"
[ -x "$dest/urepo" ] || fail "$dest has no urepo"
rm -rf "$work"
exec "$dest/urepo" "$@"
