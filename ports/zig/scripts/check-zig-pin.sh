#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
fail=0

if [[ ! -f "$root/tools/fetch-zig.sh" ]]; then
  echo "FAIL: tools/fetch-zig.sh is missing"
  exit 1
fi

# The CI workflow sits at the repository root: beside the port in the standalone
# repository, and at ../../.github/workflows/ci-zig.yml in the monorepo.
sources=("$root/README.md" "$root/tools/fetch-zig.sh")
for workflow in "$root/.github/workflows/ci.yml" "$root/../../.github/workflows/ci-zig.yml"; do
  if [[ -f "$workflow" ]]; then
    sources+=("$workflow")
  fi
done
if [[ ${#sources[@]} -lt 3 ]]; then
  echo "NOTE: no CI workflow found; compared README.md and tools/fetch-zig.sh"
fi

versions="$(grep -rhoE '0\.18\.0-dev\.[0-9]+\+[0-9a-f]+' "${sources[@]}" \
  | sort -u)"
count="$(printf '%s\n' "$versions" | grep -c . || true)"
if [[ "$count" != "1" ]]; then
  echo "FAIL: zig pin differs across files: $count versions"
  printf '%s\n' "$versions"
  fail=1
fi

sha="$(grep -oE '[0-9a-f]{64}' "$root/tools/fetch-zig.sh" | head -1 || true)"
if [[ -z "$sha" ]]; then
  echo "FAIL: no sha256 constant in tools/fetch-zig.sh"
  fail=1
fi

if [[ "$fail" != "0" ]]; then
  exit 1
fi
echo "PASS: zig pin $versions sha ${sha:0:12}"
