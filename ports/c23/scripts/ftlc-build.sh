#!/usr/bin/env bash
# Build arrowlane-c23 with FTLC and run the test suite.
# FTLC links no prebuilt libraries, so zstd 1.6.0 is compiled from source.
set -euo pipefail

ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
FTLC=${FTLC:-$HOME/.ftlc/bin/ftlc}
OUT=${OUT:-$ROOT/build/ftlc}
ZSTD_VERSION=1.6.0
ZSTD_SHA256=2ba599ae2a257976278e7e71e998433a387bfd18aa7b78678229fd5d84f5e9b8
ZSTD=$OUT/zstd-$ZSTD_VERSION

if [ ! -x "$FTLC" ]; then
    echo "missing $FTLC: install FTLC from https://rysana.com/ftlc" >&2
    exit 1
fi
"$FTLC" --version

if [ ! -f "$ZSTD/lib/zstd.h" ]; then
    mkdir -p "$OUT"
    curl -fsSL -o "$OUT/zstd-$ZSTD_VERSION.tar.gz" \
        "https://github.com/facebook/zstd/releases/download/v$ZSTD_VERSION/zstd-$ZSTD_VERSION.tar.gz"
    echo "$ZSTD_SHA256  $OUT/zstd-$ZSTD_VERSION.tar.gz" | sha256sum -c -
    tar -xzf "$OUT/zstd-$ZSTD_VERSION.tar.gz" -C "$OUT"
fi

FLAGS=(-D_GNU_SOURCE -D_POSIX_C_SOURCE=200809L -D_DEFAULT_SOURCE
       -DZSTD_LEGACY_SUPPORT=0 -DZSTD_DISABLE_ASM=1
       -I"$ROOT/include" -I"$ZSTD/lib" -pthread)
ZSTD_SRC=("$ZSTD"/lib/common/*.c "$ZSTD"/lib/compress/*.c "$ZSTD"/lib/decompress/*.c)
LIB=()
for src in "$ROOT"/src/*.c; do
    [ "$(basename "$src")" = aln_cli.c ] || LIB+=("$src")
done

"$FTLC" "${FLAGS[@]}" -o "$OUT/aln" "$ROOT"/src/*.c "${ZSTD_SRC[@]}"
"$FTLC" "${FLAGS[@]}" -o "$OUT/aln-tests" \
    "$ROOT"/tests/main.c "$ROOT"/tests/support.c "$ROOT"/tests/test_*.c \
    "${LIB[@]}" "${ZSTD_SRC[@]}"

cd "$ROOT"
"$OUT/aln-tests"
echo "FTLC build: $OUT/aln"
