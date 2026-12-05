#!/bin/sh
# Tests install.sh against made-up releases in a temporary folder:
#
#   tools/install-test.sh
#
# A stand-in `curl` serves the release files from that folder, and a stand-in
# `uname` names the platform. HOME is a temporary folder, so no real profile
# or ~/.urepo changes. Nothing reaches the network.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
installer="$root/install.sh"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

failures=0
pass() { printf 'ok    %s\n' "$1"; }
fail() {
  printf 'FAIL  %s\n' "$1" >&2
  failures=$((failures + 1))
}

if command -v sha256sum >/dev/null 2>&1; then
  digest() { sha256sum "$1" | cut -d ' ' -f 1; }
else
  digest() { shasum -a 256 "$1" | cut -d ' ' -f 1; }
fi

# The stand-in programs.
fakes="$work/fakes"
mkdir -p "$fakes"
cat >"$fakes/curl" <<'EOF'
#!/bin/sh
out=
url=
while [ $# -gt 0 ]; do
  case "$1" in
    -o) out=$2; shift 2 ;;
    -*) shift ;;
    *) url=$1; shift ;;
  esac
done
printf '%s\n' "$url" >>"$FAKE_RELEASES/requests"
path=${url#https://github.com/2xf-org/urepo/releases/}
case "$path" in
  latest/download/*) source="$FAKE_RELEASES/latest/${path#latest/download/}" ;;
  download/*) source="$FAKE_RELEASES/${path#download/}" ;;
  *) exit 22 ;;
esac
[ -f "$source" ] || exit 22
cp "$source" "$out"
EOF
cat >"$fakes/uname" <<'EOF'
#!/bin/sh
case "$1" in
  -s) printf '%s\n' "$FAKE_SYSTEM" ;;
  -m) printf '%s\n' "$FAKE_MACHINE" ;;
esac
EOF
chmod 755 "$fakes/curl" "$fakes/uname"

# Writes a release of a made-up `urepo` into the folder $1 for the target $2.
# The made-up `urepo install` makes one entry, `node`, and logs its folder.
release() {
  folder=$1 version=$2 target=$3
  name="urepo-v$version-$target"
  mkdir -p "$work/build/$name" "$folder"
  cat >"$work/build/$name/urepo" <<EOF
#!/bin/sh
[ "\$1" = install ] || exit 2
printf '%s\n' "\$(pwd)" >"\$HOME/install-ran-in"
ln -sf urepo "\$HOME/.urepo/bin/node"
printf 'urepo $version\n' >"\$HOME/.urepo/version"
EOF
  chmod 755 "$work/build/$name/urepo"
  tar -czf "$folder/$name.tar.gz" -C "$work/build" "$name"
  printf '%s  %s\n' "$(digest "$folder/$name.tar.gz")" "$name.tar.gz" >>"$folder/SHA256SUMS"
}

releases="$work/releases"
release "$releases/latest" 202612.4.0 x86_64-unknown-linux-gnu
release "$releases/latest" 202612.4.0 aarch64-apple-darwin
cp -R "$releases/latest" "$releases/v202612.4.0"
release "$releases/v202612.5.0-rc.1" 202612.5.0-rc.1 x86_64-unknown-linux-gnu
release "$releases/vbroken" 202612.3.0 x86_64-unknown-linux-gnu
printf '%064d  urepo-v202612.3.0-x86_64-unknown-linux-gnu.tar.gz\n' 0 >"$releases/vbroken/SHA256SUMS"

# Runs install.sh with a new HOME. The arguments are variables to set.
case=0
install() {
  case=$((case + 1))
  home="$work/home$case"
  mkdir -p "$home"
  : >"$releases/requests"
  env -i HOME="$home" PATH="$fakes:/usr/bin:/bin" SHELL=/bin/zsh \
    FAKE_RELEASES="$releases" FAKE_SYSTEM=Linux FAKE_MACHINE=x86_64 "$@" \
    sh "$installer" >"$home/out" 2>&1
}

# Runs install.sh again in the HOME of the last case.
again() {
  env -i HOME="$home" PATH="$fakes:/usr/bin:/bin" SHELL=/bin/zsh \
    FAKE_RELEASES="$releases" FAKE_SYSTEM=Linux FAKE_MACHINE=x86_64 "$@" \
    sh "$installer" >"$home/out" 2>&1
}

check() {
  if eval "$2"; then pass "$1"; else fail "$1"; cat "$home/out" >&2; fi
}

if install; then
  check "the newest release installs by default" \
    '[ "$(cat "$home/.urepo/version")" = "urepo 202612.4.0" ] && grep -q "releases/latest/download/SHA256SUMS" "$releases/requests"'
  check "the binary is in ~/.urepo/bin" '[ -x "$home/.urepo/bin/urepo" ] && [ ! -e "$home/.urepo/bin/urepo.new" ]'
  check "urepo install makes the entries" '[ -L "$home/.urepo/bin/node" ]'
  check "urepo install runs outside the current folder" \
    '[ "$(cat "$home/install-ran-in")" != "$(pwd)" ] && [ ! -e "$(cat "$home/install-ran-in")" ]'
  check "the zsh profile puts the folder before the system folders" \
    '[ "$(grep -c urepo "$home/.zshrc")" = 1 ] && grep -qxF "export PATH=\"$home/.urepo/bin:\$PATH\"" "$home/.zshrc"'
  check "the output names the version and the next step" \
    'grep -q "installed 202612.4.0 in $home/.urepo/bin" "$home/out" && grep -q "open a new shell" "$home/out"'
  again
  check "a second install does not repeat the profile line" '[ "$(grep -c urepo "$home/.zshrc")" = 1 ]'
else
  fail "the newest release installs by default"
  cat "$home/out" >&2
fi

if install UREPO_VERSION=202612.5.0-rc.1; then
  check "a release candidate installs when its exact version is asked" \
    '[ "$(cat "$home/.urepo/version")" = "urepo 202612.5.0-rc.1" ] && grep -q "releases/download/v202612.5.0-rc.1/SHA256SUMS" "$releases/requests"'
else
  fail "a release candidate installs when its exact version is asked"
  cat "$home/out" >&2
fi

if install UREPO_VERSION=202612.4.0 FAKE_SYSTEM=Darwin FAKE_MACHINE=arm64; then
  check "an exact version installs the archive of the platform" \
    '[ "$(cat "$home/.urepo/version")" = "urepo 202612.4.0" ] && grep -q "aarch64-apple-darwin.tar.gz" "$releases/requests"'
else
  fail "an exact version installs the archive of the platform"
  cat "$home/out" >&2
fi

if install GITHUB_PATH="$work/github_path"; then
  check "a CI runner gets the folder through GITHUB_PATH" \
    '[ "$(cat "$work/github_path")" = "$home/.urepo/bin" ] && [ ! -e "$home/.zshrc" ] && [ -L "$home/.urepo/bin/node" ]'
else
  fail "a CI runner gets the folder through GITHUB_PATH"
  cat "$home/out" >&2
fi

if install SHELL=/bin/bash; then
  check "bash on Linux reads .bashrc" 'grep -q "urepo/bin" "$home/.bashrc"'
else
  fail "bash on Linux reads .bashrc"
fi

if install SHELL=/usr/bin/fish; then
  check "fish gets a file in conf.d" 'grep -qx "fish_add_path \"$home/.urepo/bin\"" "$home/.config/fish/conf.d/urepo.fish"'
else
  fail "fish gets a file in conf.d"
fi

if install PATH="$fakes:/usr/bin:/bin:$work/home$((case + 1))/.urepo/bin"; then
  check "a folder already on PATH needs no new shell" '! grep -q "open a new shell" "$home/out"'
else
  fail "a folder already on PATH needs no new shell"
fi

if install UREPO_VERSION=broken; then
  fail "a checksum that does not match fails"
else
  check "a checksum that does not match fails" \
    'grep -q "does not match SHA256SUMS" "$home/out" && [ ! -e "$home/.urepo/bin/urepo" ]'
fi

if install UREPO_VERSION=202612.5.0-rc.1 FAKE_SYSTEM=Darwin FAKE_MACHINE=arm64; then
  fail "a release without the platform's archive fails"
else
  check "a release without the platform's archive fails" 'grep -q "has no archive for aarch64-apple-darwin" "$home/out"'
fi

if install UREPO_VERSION=202601.1.0; then
  fail "a version that does not exist fails"
else
  check "a version that does not exist fails" 'grep -q "cannot download" "$home/out"'
fi

if install FAKE_SYSTEM=FreeBSD; then
  fail "a platform without a release fails"
else
  check "a platform without a release fails" 'grep -q "no urepo release for FreeBSD" "$home/out"'
fi

if [ "$failures" -ne 0 ]; then
  printf '%s test(s) of install.sh failed\n' "$failures" >&2
  exit 1
fi
printf 'install.sh: all tests passed\n'
