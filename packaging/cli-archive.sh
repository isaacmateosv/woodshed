#!/usr/bin/env bash
# Packs the command-line tool with its licence: cli-archive.sh BINARY NAME (tar.gz|zip)
set -euo pipefail
bin=$1 name=$2 kind=$3
mkdir -p "dist/$name"
cp "$bin" LICENSE NOTICE THIRD-PARTY-LICENSES.txt README.md "dist/$name/"
cd dist
if [ "$kind" = zip ]; then 7z a -tzip "$name.zip" "$name" > /dev/null; else tar -czf "$name.tar.gz" "$name"; fi
rm -r "$name"
