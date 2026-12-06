#!/usr/bin/env bash
# Build a wheel and prove it carries the licence, NOTICE and agent docs.
set -euo pipefail
cd "$(dirname "$0")/.."

python_bin=.venv/bin/python
if [ -x .venv/Scripts/python.exe ]; then
  python_bin=.venv/Scripts/python.exe
elif [ ! -x "$python_bin" ]; then
  python_bin="$(command -v python3)"
fi

out="$(mktemp -d)"
trap 'rm -rf "$out"' EXIT
uv build --wheel --out-dir "$out" >/dev/null
"$python_bin" scripts/check_wheel.py "$out"/*.whl
