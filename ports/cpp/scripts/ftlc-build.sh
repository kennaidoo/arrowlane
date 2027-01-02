#!/usr/bin/env bash
# Build arrowlane-cpp and its tests with FTLC, then run them and the CLI checks.
# FTLC cannot link the C ABI shared library or run sanitizers.
set -euo pipefail

ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
FTLC=${FTLC:-$HOME/.ftlc/bin/ftlc}
OUT=${OUT:-$ROOT/build-ftlc}
ZSTD=$ROOT/vendor/zstd/lib

if [ ! -x "$FTLC" ]; then
    echo "missing $FTLC: install FTLC from https://rysana.com/ftlc" >&2
    exit 1
fi
if [ ! -f "$ZSTD/zstd.h" ]; then
    echo "missing $ZSTD: run tools/fetch-zstd.sh" >&2
    exit 1
fi
"$FTLC" --version

mkdir -p "$OUT"
python3 - "$ROOT" "$OUT" <<'PY'
import sys
from pathlib import Path

root, out = Path(sys.argv[1]), Path(sys.argv[2])
template = (root / "cmake" / "costmodel_data.cpp.in").read_text()
model = (root / "src" / "costmodel.json").read_text()
(out / "costmodel_data.cpp").write_text(template.replace("@AL_COST_MODEL_JSON@", model))
PY

CORE=()
for src in "$ROOT"/src/*.cpp; do
    case "$(basename "$src")" in
        main.cpp|cabi.cpp) continue ;;
    esac
    CORE+=("$src")
done

FLAGS=(-std=c++23 -DAL_HAVE_ZSTD=1 -DAL_BUILD_TYPE='"Release"'
       -DAL_FIXTURE_DIR="\"$ROOT/../../spec/fixtures\""
       -DAL_DICT_OUT="\"$OUT/dict_cpp.arrows\""
       -DZSTD_LEGACY_SUPPORT=0 -DZSTD_MULTITHREAD_SUPPORT=0 -DZSTD_DISABLE_ASM=1
       -I"$ROOT/include" -I"$ROOT/src" -I"$ROOT/test" -I"$ZSTD" -pthread)
ZSTD_SRC=("$ZSTD"/common/*.c "$ZSTD"/compress/*.c "$ZSTD"/decompress/*.c)

"$FTLC" "${FLAGS[@]}" -o "$OUT/arrowlane-cpp" \
    "$ROOT"/src/main.cpp "${CORE[@]}" "$OUT/costmodel_data.cpp" "${ZSTD_SRC[@]}"

TESTS=()
for test in "$ROOT"/test/*_test.cpp; do
    name=$(basename "$test" _test.cpp)
    sources=("$test")
    if [ "$name" = cabi ]; then
        sources+=("$ROOT/src/cabi.cpp")
    fi
    "$FTLC" "${FLAGS[@]}" -o "$OUT/$name" "${sources[@]}" "$ROOT/test/harness.cpp" \
        "${CORE[@]}" "$OUT/costmodel_data.cpp" "${ZSTD_SRC[@]}"
    TESTS+=("$name")
done

cd "$OUT"
failed=()
for name in "${TESTS[@]}"; do
    if log=$("./$name" 2>&1); then
        printf '%s: %s\n' "$name" "$(printf '%s\n' "$log" | tail -n 1)"
    else
        printf '%s: FAILED\n' "$name"
        printf '%s\n' "$log" | tail -n 20
        failed+=("$name")
    fi
done
if [ "${#failed[@]}" -ne 0 ]; then
    echo "FTLC: ${#failed[@]} test binaries failed" >&2
    exit 1
fi

describe=$("$OUT/arrowlane-cpp" describe)
case "$describe" in
    *'"package":"arrowlane-cpp"'*) echo "describe: ok" ;;
    *)
        echo "describe: missing the package field" >&2
        exit 1
        ;;
esac

python3 - "$OUT/arrowlane-cpp" "$ROOT/docs/ai/manifest.json" <<'PY'
import subprocess
import sys
from pathlib import Path

actual = subprocess.run(
    [sys.argv[1], "describe", "--manifest"], capture_output=True, text=True, check=True
).stdout
expected = Path(sys.argv[2]).read_text(encoding="utf-8")
if actual.replace("\r", "").strip() != expected.replace("\r", "").strip():
    sys.exit("manifest: docs/ai/manifest.json is stale")
print("manifest: ok")
PY

bench=$("$OUT/arrowlane-cpp" bench --rows 100 --repeats 1)
case "$bench" in
    *wire_bytes*) echo "bench: ok" ;;
    *)
        echo "bench: no lane table" >&2
        exit 1
        ;;
esac

echo "FTLC: ${#TESTS[@]} test binaries passed"
echo "FTLC build: $OUT/arrowlane-cpp"
