#!/bin/sh
# Fetch the zstd sources used by the ipc-zstd lane. Idempotent.
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
VERSION=1.6.0
SHA256=2ba599ae2a257976278e7e71e998433a387bfd18aa7b78678229fd5d84f5e9b8

if [ -f "$ROOT/vendor/zstd/lib/zstd.h" ]; then
    echo "vendor/zstd already present"
    exit 0
fi

TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
curl -fsSL -o "$TMP/zstd.tar.gz" \
    "https://github.com/meta/zstd/releases/download/v$VERSION/zstd-$VERSION.tar.gz"
echo "$SHA256  $TMP/zstd.tar.gz" | sha256sum -c -
tar -xzf "$TMP/zstd.tar.gz" -C "$TMP" "zstd-$VERSION/lib" "zstd-$VERSION/build"
mkdir -p "$ROOT/vendor/zstd"
mv "$TMP/zstd-$VERSION/lib" "$ROOT/vendor/zstd/lib"
mv "$TMP/zstd-$VERSION/build" "$ROOT/vendor/zstd/build"
