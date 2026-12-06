"""The agent documentation must not drift from the code."""

from __future__ import annotations

import json
import re
from pathlib import Path

from arrowlane.describe import describe
from arrowlane.version import __version__

ROOT = Path(__file__).resolve().parents[1]
FENCE = "`" * 3


def test_manifest_matches_the_code() -> None:
    manifest = json.loads((ROOT / "docs/ai/manifest.json").read_text(encoding="utf-8"))
    assert manifest == describe()
    assert manifest["package_version"] == __version__


def test_manifest_paths_exist() -> None:
    manifest = json.loads((ROOT / "docs/ai/manifest.json").read_text(encoding="utf-8"))
    for path in manifest["docs"].values():
        assert (ROOT / path).exists(), path


def test_manifest_declares_chunk_streaming() -> None:
    manifest = json.loads((ROOT / "docs/ai/manifest.json").read_text(encoding="utf-8"))
    assert manifest["streaming"]["chunked"] is True
    assert manifest["streaming"]["default_chunk_rows"] == 50_000


def test_agent_docs_have_no_em_dash() -> None:
    paths = [ROOT / "llms.txt", *sorted((ROOT / "docs/ai").glob("*.md"))]
    for path in paths:
        assert "\u2014" not in path.read_text(encoding="utf-8"), path


def test_ai_python_blocks_compile() -> None:
    pattern = re.escape(FENCE + "python") + r"\n(.*?)" + re.escape(FENCE)
    for path in sorted((ROOT / "docs/ai").glob("*.md")):
        text = path.read_text(encoding="utf-8")
        for index, block in enumerate(re.findall(pattern, text, flags=re.DOTALL)):
            compile(block, f"{path.name}:{index}", "exec")


INSTALL = "arrowlane @ git+https://github.com/kennaidoo/arrowlane.git"
INSTALL_SERVER = "arrowlane[server] @ git+https://github.com/kennaidoo/arrowlane.git"


def test_install_instructions_match_the_release_state() -> None:
    manifest = json.loads((ROOT / "docs/ai/manifest.json").read_text(encoding="utf-8"))
    assert manifest["install"]["pip"] == f'pip install "{INSTALL}"'
    quickstart = (ROOT / "docs/ai/quickstart.md").read_text(encoding="utf-8")
    assert f'pip install "{INSTALL}"' in quickstart
    assert f'pip install "{INSTALL_SERVER}"' in quickstart
    readme = (ROOT / "README.md").read_text(encoding="utf-8")
    assert f'pip install "{INSTALL}"' in readme
    assert "There is no PyPI release yet" in readme
