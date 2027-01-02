#!/usr/bin/env bash
# Run every local check. One line per check. Exit 1 on any failure.
set -uo pipefail
cd "$(dirname "$0")/.."

PY=.venv/bin/python
RUFF=.venv/bin/ruff
MYPY=.venv/bin/mypy
PYTEST=.venv/bin/pytest
AUDIT=.venv/bin/pip-audit

fail=0
run() {
  name=$1
  shift
  log="$(mktemp)"
  if "$@" >"$log" 2>&1; then
    echo "CHECK ${name} PASS"
  else
    echo "CHECK ${name} FAIL"
    tail -n 15 "$log"
    fail=1
  fi
  rm -f "$log"
}

if command -v uv >/dev/null 2>&1; then
  run lock uv lock --check
  run package bash scripts/package_check.sh
else
  echo "CHECK lock SKIP (uv not on PATH)"
  echo "CHECK package SKIP (uv not on PATH)"
fi

run ruff-check "$RUFF" check .
run ruff-format "$RUFF" format --check .
run mypy "$MYPY" --strict src tests
run pytest "$PYTEST" -q
run bench "$PY" bench/verify.py

if [ "$(uname -s)" = "Linux" ]; then
  run coverage "$PY" -m coverage run -m pytest -q
  run coverage-report "$PY" -m coverage report
else
  echo "CHECK coverage SKIP (POSIX lanes)"
fi

run audit "$AUDIT" --progress-spinner off \
  --ignore-vuln PYSEC-2026-4403 \
  --ignore-vuln PYSEC-2026-4404 \
  --ignore-vuln PYSEC-2026-4405 \
  --ignore-vuln PYSEC-2026-4406

if [ "$fail" -eq 0 ]; then
  echo "RESULT: PASS"
else
  echo "RESULT: FAIL"
  exit 1
fi
