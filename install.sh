#!/bin/sh
# Installs the latest release of urepo into ~/.urepo/bin on Linux and macOS:
#
#   curl -fsSL https://github.com/2xf-org/urepo/releases/latest/download/install.sh | sh
#
# UREPO_VERSION=<version> installs that release instead. It reads the
# release's SHA256SUMS, downloads the archive for this platform, checks it,
# and puts ~/.urepo/bin on PATH: through $GITHUB_PATH in GitHub Actions, and
# through your shell's profile elsewhere. A workspace that pins another
# version gets it from the installed urepo, which downloads it on first use.
set -eu

if [ -n "${UREPO_VERSION:-}" ]; then
  release="release $UREPO_VERSION"
  releases="https://github.com/2xf-org/urepo/releases/download/v$UREPO_VERSION"
else
  release="the latest release"
  releases="https://github.com/2xf-org/urepo/releases/latest/download"
fi

fail() {
  printf 'urepo install: %s\n' "$*" >&2
  exit 1
}

: "${HOME:?}"
case "$(uname -s)-$(uname -m)" in
  Linux-x86_64 | Linux-amd64) target=x86_64-unknown-linux-gnu ;;
  Linux-aarch64 | Linux-arm64) target=aarch64-unknown-linux-gnu ;;
  Darwin-x86_64) target=x86_64-apple-darwin ;;
  Darwin-arm64 | Darwin-aarch64) target=aarch64-apple-darwin ;;
  *) fail "there is no urepo release for $(uname -s) $(uname -m); on Windows, run install.ps1" ;;
esac

command -v curl >/dev/null 2>&1 || fail "curl is required"
command -v tar >/dev/null 2>&1 || fail "tar is required"
if command -v sha256sum >/dev/null 2>&1; then
  digest() { sha256sum "$1" | cut -d ' ' -f 1; }
elif command -v shasum >/dev/null 2>&1; then
  digest() { shasum -a 256 "$1" | cut -d ' ' -f 1; }
else
  fail "sha256sum or shasum is required"
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
trap 'exit 1' HUP INT TERM

curl -fsSL --retry 2 -o "$work/SHA256SUMS" "$releases/SHA256SUMS" ||
  fail "cannot download $releases/SHA256SUMS"
line=$(grep -E "^[0-9a-f]{64} [ *]?urepo-v[^ ]+-$target\.tar\.gz\$" "$work/SHA256SUMS" | head -n 1)
[ -n "$line" ] || fail "$release has no archive for $target"
expected=${line%% *}
file=${line##* }
file=${file#\*}
name=${file%.tar.gz}
version=${name#urepo-v}
version=${version%-"$target"}

curl -fsSL --retry 2 -o "$work/$file" "$releases/$file" || fail "cannot download $releases/$file"
actual=$(digest "$work/$file")
[ "$actual" = "$expected" ] ||
  fail "$file does not match SHA256SUMS: expected sha256:$expected, got sha256:$actual"
tar -xzf "$work/$file" -C "$work" || fail "cannot unpack $file"
[ -f "$work/$name/urepo" ] || fail "$file has no $name/urepo"

bin="$HOME/.urepo/bin"
mkdir -p "$bin"
cp "$work/$name/urepo" "$bin/urepo.new"
chmod 755 "$bin/urepo.new"
mv -f "$bin/urepo.new" "$bin/urepo"

if [ -n "${GITHUB_PATH:-}" ]; then
  printf '%s\n' "$bin" >>"$GITHUB_PATH"
  printf 'urepo: installed %s in %s\n' "$version" "$bin"
  exit 0
fi

case ":${PATH:-}:" in
  *":$bin:"*) on_path=yes ;;
  *) on_path=no ;;
esac
case "${SHELL:-}" in
  */zsh) profile="$HOME/.zshrc" line="export PATH=\"$bin:\$PATH\"" ;;
  */bash)
    if [ "$(uname -s)" = Darwin ]; then profile="$HOME/.bash_profile"; else profile="$HOME/.bashrc"; fi
    line="export PATH=\"$bin:\$PATH\""
    ;;
  */fish) profile="$HOME/.config/fish/conf.d/urepo.fish" line="fish_add_path \"$bin\"" ;;
  *) profile="$HOME/.profile" line="export PATH=\"$bin:\$PATH\"" ;;
esac
if ! grep -qsF "$line" "$profile"; then
  mkdir -p "$(dirname "$profile")"
  printf '\n%s\n' "$line" >>"$profile"
fi

printf 'urepo: installed %s in %s\n' "$version" "$bin"
if [ "$on_path" = no ] && [ -z "${GITHUB_PATH:-}" ]; then
  printf 'urepo: open a new shell, or run: %s\n' "$line"
fi
