"""The canonical fixture that every implementation packs with --rows."""

from __future__ import annotations

from decimal import Decimal

from arrowlane.fixture import fixture_table


def test_fixture_shape_and_values() -> None:
    table = fixture_table(7)
    assert table.column_names == ["id", "name", "score", "ok", "day", "amount", "ts", "blob"]
    assert table.num_rows == 7
    assert str(table.schema.field("ts").type) == "timestamp[us, tz=UTC]"
    assert table["name"][0].as_py() is None
    assert table["name"][1].as_py() == "row-1"
    assert table["amount"][0].as_py() == Decimal("12.34")


def test_fixture_is_deterministic() -> None:
    assert fixture_table(5).equals(fixture_table(5))
