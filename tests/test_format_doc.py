"""The format document must agree with the encoder.

A port reads docs/format.md, not this source. The tables below are the
contract, so the suite parses them and compares every value with the code.
"""

from __future__ import annotations

import re
from pathlib import Path

from arrowlane.frame import (
    HEADER_SIZE,
    LANE_IDS,
    MAGIC,
    MAX_CHUNKS,
    MAX_HEADER_BYTES,
    MAX_PAYLOAD_BYTES,
    MAX_UNCOMPRESSED_BYTES,
    VERSION,
)
from arrowlane.lanes import get_lane
from arrowlane.shm import MAX_SEGMENT_BYTES

ROOT = Path(__file__).resolve().parents[1]
DOC = ROOT / "docs" / "format.md"

FIELD_SIZES = (4, 1, 1, 2, 8, 8, 8, 4, 2)
HEADER_KEYS = {
    "chunk",
    "codec",
    "media_type",
    "ncols",
    "producer",
    "schema",
    "segment",
    "zstd_level",
}


def _section(text: str, heading: str) -> str:
    after = text.split(f"## {heading}", 1)[1]
    return after.split("\n## ", 1)[0]


def _rows(text: str, heading: str) -> list[list[str]]:
    lines = [
        line.strip()
        for line in _section(text, heading).splitlines()
        if line.strip().startswith("|")
    ]
    cells = [[cell.strip() for cell in line.strip("|").split("|")] for line in lines]
    return cells[2:]


def _offsets() -> list[tuple[int, int]]:
    offset = 0
    pairs = []
    for size in FIELD_SIZES:
        pairs.append((offset, size))
        offset += size
    return pairs


def test_prefix_table_matches_the_encoder() -> None:
    rows = _rows(DOC.read_text(encoding="utf-8"), "Prefix")
    assert [(int(row[0]), int(row[1])) for row in rows] == _offsets()
    assert sum(FIELD_SIZES) == HEADER_SIZE == 38
    assert rows[0][2] == f"magic `{MAGIC.decode()}`"
    assert rows[1][2] == f"format version, {VERSION}"


def test_lane_table_matches_the_registry() -> None:
    rows = _rows(DOC.read_text(encoding="utf-8"), "Lanes")
    documented = {row[0].strip("`"): (int(row[1]), row[2].strip("`")) for row in rows}
    expected = {
        name: (lane_id, get_lane(name).info.media_type) for name, lane_id in LANE_IDS.items()
    }
    assert documented == expected


def test_header_keys_are_documented() -> None:
    section = _section(DOC.read_text(encoding="utf-8"), "Header")
    assert set(re.findall(r"`([a-z_]+)`", section)) >= HEADER_KEYS


def test_limits_match_the_code() -> None:
    text = DOC.read_text(encoding="utf-8")
    documented = {row[0]: int(row[1]) for row in _rows(text, "Limits")}
    assert documented == {
        "header": MAX_HEADER_BYTES,
        "payload": MAX_PAYLOAD_BYTES,
        "uncompressed": MAX_UNCOMPRESSED_BYTES,
        "segment": MAX_SEGMENT_BYTES,
    }
    assert text.count(f"at most {MAX_CHUNKS} chunks") == 1


def test_reader_equality_rule_is_documented() -> None:
    section = _section(DOC.read_text(encoding="utf-8"), "Readers and equality")
    assert "compares the header schema by parsed fields" in section
    assert "not part of the contract" in section
    assert "It does not cover the whole frame." in section
