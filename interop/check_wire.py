"""Cross-language wire check against one implementation binary.

Writes a frame with the Python package and reads it with the binary, then
writes a frame with the binary and reads it with Python. The fixture must
match the eight-column fixture the other implementations build for
``pack --rows``.

Usage:
    python interop/check_wire.py --exe <path to binary>
"""

from __future__ import annotations

import argparse
import datetime
import json
import subprocess
import sys
import tempfile
from decimal import Decimal
from pathlib import Path

import pyarrow as pa

import arrowlane


def fixture_table(rows: int) -> pa.Table:
    schema = pa.schema(
        [
            ("id", pa.int64()),
            ("name", pa.string()),
            ("score", pa.float64()),
            ("ok", pa.bool_()),
            ("day", pa.date32()),
            ("amount", pa.decimal128(9, 2)),
            ("ts", pa.timestamp("us", tz="UTC")),
            ("blob", pa.binary()),
        ]
    )
    stamp = datetime.datetime(2026, 10, 28, 12, 0, tzinfo=datetime.UTC)
    columns = [
        pa.array(range(rows), type=pa.int64()),
        pa.array([f"row-{index}" if index % 7 else None for index in range(rows)]),
        pa.array([index / 3.0 for index in range(rows)]),
        pa.array([index % 2 == 0 for index in range(rows)]),
        pa.array(
            [datetime.date(2026, 1, index % 28 + 1) for index in range(rows)],
            type=pa.date32(),
        ),
        pa.array([Decimal("12.34") for _ in range(rows)], type=pa.decimal128(9, 2)),
        pa.array([stamp for _ in range(rows)], type=pa.timestamp("us", tz="UTC")),
        pa.array([b"\x00\x01\x02" for _ in range(rows)]),
    ]
    return pa.Table.from_arrays(columns, schema=schema)


def run(exe: Path, args: list[str]) -> bytes:
    result = subprocess.run([str(exe), *args], capture_output=True, check=False)
    if result.returncode != 0:
        raise SystemExit(
            f"{exe.name} {args} failed rc={result.returncode}\n"
            f"stdout={result.stdout[:2000]!r}\nstderr={result.stderr[:2000]!r}"
        )
    return result.stdout


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--exe", required=True, type=Path)
    parser.add_argument("--rows", type=int, default=500)
    parser.add_argument("--lanes", default="json,ipc,ipc-zstd")
    args = parser.parse_args()
    if not args.exe.exists():
        raise SystemExit(f"binary not found: {args.exe}")

    table = fixture_table(args.rows)
    lanes = [lane for lane in args.lanes.split(",") if lane]
    failures: list[str] = []

    with tempfile.TemporaryDirectory() as raw_tmp:
        tmp = Path(raw_tmp)
        for lane in lanes:
            # Python writes, the binary reads.
            path = tmp / f"py-{lane}.aln"
            path.write_bytes(arrowlane.pack(table, lane=lane))
            payload = json.loads(run(args.exe, ["unpack", str(path), "--json"]))
            if payload["rows"] != table.num_rows:
                failures.append(f"py->exe {lane}: rows {payload['rows']} != {table.num_rows}")
            if payload["lane"] != lane:
                failures.append(f"py->exe {lane}: lane read as {payload['lane']}")
            if payload["columns"] != len(table.column_names):
                failures.append(f"py->exe {lane}: column count differs")

            # The binary writes, Python reads.
            path = tmp / f"exe-{lane}.aln"
            run(args.exe, ["pack", "--lane", lane, "--rows", str(args.rows), "--out", str(path)])
            out_table = arrowlane.unpack(path.read_bytes())
            if out_table.schema != table.schema:
                failures.append(f"exe->py {lane}: schema differs")
                continue
            for column in table.column_names:
                if not out_table[column].equals(table[column]):
                    failures.append(f"exe->py {lane}: column {column} differs")
                    break

    if failures:
        print("FAIL")
        for line in failures:
            print(f"  {line}")
        return 1
    print(f"OK: {args.rows} rows, {len(lanes)} lanes, both directions, values match")
    return 0


if __name__ == "__main__":
    sys.exit(main())
