"""The built wheel must carry every file an installed reader needs."""

from __future__ import annotations

import sys
import zipfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))

from arrowlane.version import __version__
from check_wheel import REQUIRED, check

DIST = f"arrowlane-{__version__}.dist-info"


def _wheel(path: Path, members: list[str]) -> Path:
    with zipfile.ZipFile(path, "w") as archive:
        for name in members:
            archive.writestr(name, "x")
    return path


def _members(*extra: str) -> list[str]:
    return [f"{DIST}/METADATA", *REQUIRED, *extra]


def test_complete_wheel_passes(tmp_path: Path) -> None:
    wheel = _wheel(
        tmp_path / "ok.whl",
        _members(f"{DIST}/licenses/LICENSE", f"{DIST}/licenses/NOTICE"),
    )
    assert check(wheel) == []


def test_wheel_without_a_notice_fails(tmp_path: Path) -> None:
    wheel = _wheel(tmp_path / "no-notice.whl", _members(f"{DIST}/licenses/LICENSE"))
    assert check(wheel) == [f"{DIST}/licenses/NOTICE"]
