"""Prove a built wheel carries the licence, the NOTICE and the agent docs."""

from __future__ import annotations

import sys
import zipfile
from pathlib import Path

REQUIRED = (
    "arrowlane/__init__.py",
    "arrowlane/py.typed",
    "arrowlane/ai/llms.txt",
    "arrowlane/ai/manifest.json",
    "arrowlane/ai/api.md",
    "arrowlane/ai/operating-guide.md",
    "arrowlane/ai/quickstart.md",
    "arrowlane/ai/recipes.md",
    "arrowlane/ai/platforms.md",
    "arrowlane/ai/format.md",
)

LICENCE_FILES = ("licenses/LICENSE", "licenses/NOTICE")


def check(wheel: Path) -> list[str]:
    """Return the missing members. An empty list means the wheel is complete."""
    with zipfile.ZipFile(wheel) as archive:
        names = set(archive.namelist())
    metadata = next((name for name in names if name.endswith(".dist-info/METADATA")), None)
    if metadata is None:
        return ["no .dist-info/METADATA"]
    prefix = metadata.rsplit("/", 1)[0]
    missing = [name for name in REQUIRED if name not in names]
    missing.extend(f"{prefix}/{name}" for name in LICENCE_FILES if f"{prefix}/{name}" not in names)
    return missing


def main(argv: list[str]) -> int:
    """Check one wheel named on the command line."""
    if len(argv) != 2:
        print("usage: check_wheel.py <wheel>", file=sys.stderr)
        return 2
    wheel = Path(argv[1])
    missing = check(wheel)
    if missing:
        print(f"FAIL: {wheel.name} is missing {len(missing)} member(s)")
        for name in missing:
            print(f"  {name}")
        return 1
    print(f"OK: {wheel.name} carries {len(REQUIRED) + len(LICENCE_FILES)} required members")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
