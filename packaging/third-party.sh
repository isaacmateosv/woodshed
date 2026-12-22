#!/usr/bin/env bash
# Writes THIRD-PARTY-LICENSES.txt: the licence of every library compiled into Woodshed.
# Their licences ask that these notices travel with the program. Run it after changing
# dependencies; with --check it only says whether the file is up to date. Linux x86-64.
set -euo pipefail
cd "$(dirname "$0")/.."
version=0.9.3
sha256=3ad1e94ea1e63d69d1961f4fb15ccbbe9575d906111f96d2cb4dce6df48f71b4
name=cargo-about-$version-x86_64-unknown-linux-musl
tmp=$(mktemp -d)
trap 'rm -r "$tmp"' EXIT
curl -fsSL --proto '=https' --retry 3 -o "$tmp/a.tgz" "https://github.com/EmbarkStudios/cargo-about/releases/download/$version/$name.tar.gz"
echo "$sha256  $tmp/a.tgz" | sha256sum -c --quiet
tar -xzf "$tmp/a.tgz" -C "$tmp"
"$tmp/$name/cargo-about" generate --workspace --locked --fail -o "$tmp/out.txt" packaging/third-party.hbs
sed -i 's/\r$//' "$tmp/out.txt" # as git stores it
if [ "${1:-}" = --check ]; then
  diff -q "$tmp/out.txt" THIRD-PARTY-LICENSES.txt > /dev/null || {
    echo "THIRD-PARTY-LICENSES.txt is out of date: run packaging/third-party.sh and commit the result" >&2
    exit 1
  }
else
  cp "$tmp/out.txt" THIRD-PARTY-LICENSES.txt
fi
