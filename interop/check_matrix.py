#!/usr/bin/env python3
"""Cross-implementation conformance matrix for arrowlane.

Packs the canonical eight column fixture with every producer, reads each frame
with every reader, compares the select decision across implementations, and
checks that damaged frames are refused.

Usage:
    uv run --no-sync python interop/check_matrix.py \
        --exe cpp=siblings/arrowlane-cpp/build/arrowlane-cpp \
        --exe c23=siblings/arrowlane-c23/build/aln \
        --exe rust=siblings/arrowlane-rust/target/release/arrowlane \
        --exe zig=siblings/arrowlane-zig/zig-out/bin/arrowlane-zig
"""

from __future__ import annotations

import argparse
import contextlib
import hashlib
import io
import json
import subprocess
import sys
import tempfile
from pathlib import Path

import arrowlane
from arrowlane.cli import main as cli_main
from arrowlane.fixture import fixture_table

LANES = ("json", "ipc", "ipc-zstd")
TOPOLOGIES = ("same_host", "same_network", "wide_area")
POLICIES = ("latency", "throughput", "cpu")
WORKLOADS = ((10, 100), (500, 32_000), (200_000, 13_000_000), (1_000_000, 50_000_000))


def run(exe: Path, args: list[str]) -> subprocess.CompletedProcess[str]:
    return subprocess.run([str(exe), *args], capture_output=True, text=True, check=False)


def first_line(text: str) -> str:
    for line in text.splitlines():
        if line.strip():
            return line.strip()
    return ""


def pack_with(name: str, exe: Path | None, lane: str, rows: int, tmp: Path) -> bytes:
    if exe is None:
        return arrowlane.pack(fixture_table(rows), lane=lane)
    path = tmp / f"{name}-{lane}.aln"
    result = run(exe, ["pack", "--lane", lane, "--rows", str(rows), "--out", str(path)])
    if result.returncode != 0 or not path.exists():
        raise SystemExit(f"{name} pack {lane} failed: {first_line(result.stderr)}")
    return path.read_bytes()


def read_with(name: str, exe: Path | None, data: bytes, rows: int, tmp: Path) -> dict[str, object]:
    if exe is None:
        frame = arrowlane.decode_frame(data)
        table = arrowlane.unpack(data)
        return {
            "lane": frame.lane,
            "rows": table.num_rows,
            "columns": table.num_columns,
            "equals": table.equals(fixture_table(rows)),
        }
    path = tmp / f"{name}-read.aln"
    path.write_bytes(data)
    result = run(exe, ["unpack", str(path), "--json"])
    if result.returncode != 0:
        return {"error": first_line(result.stderr) or "exit"}
    try:
        payload = json.loads(result.stdout)
    except json.JSONDecodeError:
        return {"error": "no json"}
    return {
        "lane": payload.get("lane"),
        "rows": payload.get("rows"),
        "columns": payload.get("columns"),
    }


def select_with(
    name: str, exe: Path | None, rows: int, arrow_bytes: int, topology: str, policy: str
) -> dict[str, object]:
    if exe is None:
        buffer = io.StringIO()
        with contextlib.redirect_stdout(buffer):
            code = cli_main(
                [
                    "select",
                    "--rows",
                    str(rows),
                    "--bytes",
                    str(arrow_bytes),
                    "--topology",
                    topology,
                    "--policy",
                    policy,
                    "--json",
                ]
            )
        if code != 0:
            raise SystemExit(f"{name} select failed rc={code}")
        payload = json.loads(buffer.getvalue())
    else:
        result = run(
            exe,
            [
                "select",
                "--rows",
                str(rows),
                "--bytes",
                str(arrow_bytes),
                "--topology",
                topology,
                "--policy",
                policy,
                "--json",
            ],
        )
        if result.returncode != 0:
            raise SystemExit(f"{name} select failed: {first_line(result.stderr)}")
        payload = json.loads(result.stdout)
    return {
        "lane": payload["lane"],
        "reason": payload["reason"],
        "bytes": payload["predicted_bytes"],
    }


def damaged_frames(rows: int) -> dict[str, bytes]:
    raw = bytearray(arrowlane.pack(fixture_table(rows), lane="json"))
    header_len = raw[36] | (raw[37] << 8)
    payload_start = 38 + header_len
    frames: dict[str, bytes] = {}
    bad = bytearray(raw)
    bad[0] ^= 0x01
    frames["bad magic"] = bytes(bad)
    bad = bytearray(raw)
    bad[4] = 2
    frames["bad version"] = bytes(bad)
    frames["truncated"] = bytes(raw[:-10])
    bad = bytearray(raw)
    bad[payload_start] ^= 0x01
    frames["payload flip"] = bytes(bad)
    return frames


def refuses(name: str, exe: Path | None, frame: bytes, tmp: Path) -> tuple[bool, str]:
    if exe is None:
        try:
            arrowlane.unpack(frame)
        except Exception as exc:
            return True, type(exc).__name__
        return False, "accepted"
    path = tmp / f"{name}-bad.aln"
    path.write_bytes(frame)
    result = run(exe, ["unpack", str(path), "--json"])
    if result.returncode != 0:
        return True, first_line(result.stderr) or f"exit {result.returncode}"
    return False, "accepted"


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", action="append", default=[], metavar="NAME=PATH")
    parser.add_argument("--rows", type=int, default=500)
    parser.add_argument("--lanes", default=",".join(LANES))
    parser.add_argument(
        "--baseline", type=Path, default=Path(__file__).with_name("baseline_matrix.json")
    )
    parser.add_argument("--json", action="store_true", dest="as_json")
    parser.add_argument("--skip-select", action="store_true")
    parser.add_argument("--skip-negative", action="store_true")
    args = parser.parse_args()

    exes: dict[str, Path] = {}
    for item in args.exe:
        name, _, raw_path = item.partition("=")
        path = Path(raw_path)
        if not path.exists():
            raise SystemExit(f"binary not found: {path}")
        exes[name] = path
    names = ["python", *sorted(exes)]

    baseline: set[str] = set()
    if args.baseline.exists():
        baseline = set(json.loads(args.baseline.read_text()).get("cells", []))

    lanes = [lane for lane in args.lanes.split(",") if lane]
    cells: list[dict[str, object]] = []
    packed_frames: list[dict[str, object]] = []
    unexpected: list[str] = []
    resolved: list[str] = []
    known = 0

    with tempfile.TemporaryDirectory() as raw_tmp:
        tmp = Path(raw_tmp)
        for lane in lanes:
            for packer in names:
                frame = pack_with(packer, exes.get(packer), lane, args.rows, tmp)
                packed_frames.append(
                    {
                        "lane": lane,
                        "packer": packer,
                        "bytes": len(frame),
                        "sha256": hashlib.sha256(frame).hexdigest(),
                    }
                )
                for reader in names:
                    got = read_with(reader, exes.get(reader), frame, args.rows, tmp)
                    key = f"{reader}|{lane}|{packer}"
                    error = got.get("error")
                    ok = (
                        error is None
                        and got.get("lane") == lane
                        and got.get("rows") == args.rows
                        and got.get("columns") == 8
                        and got.get("equals", True) is True
                    )
                    if not ok and error is None:
                        error = (
                            f"lane {got.get('lane')} rows {got.get('rows')} "
                            f"columns {got.get('columns')} equals {got.get('equals', True)}"
                        )
                    is_baseline = key in baseline
                    if not ok and is_baseline:
                        known += 1
                    elif not ok:
                        unexpected.append(f"{key}: {error}")
                    elif is_baseline:
                        resolved.append(key)
                    cells.append(
                        {
                            "lane": lane,
                            "packer": packer,
                            "reader": reader,
                            "ok": ok,
                            "error": error,
                            "baseline": is_baseline,
                        }
                    )

        select_diffs: list[str] = []
        select_cases = 0
        if not args.skip_select:
            for rows, arrow_bytes in WORKLOADS:
                for topology in TOPOLOGIES:
                    for policy_choice in POLICIES:
                        select_cases += 1
                        seen: dict[str, dict[str, object]] = {}
                        for name in names:
                            seen[name] = select_with(
                                name, exes.get(name), rows, arrow_bytes, topology, policy_choice
                            )
                        first = seen["python"]
                        for name, value in seen.items():
                            if value != first:
                                select_diffs.append(
                                    f"{rows} {topology} {policy_choice} {name} "
                                    f"{value} != python {first}"
                                )

        accepted: list[str] = []
        negative_cases = 0
        if not args.skip_negative:
            frames = damaged_frames(args.rows)
            for label, frame in frames.items():
                for name in names:
                    negative_cases += 1
                    refused, detail = refuses(name, exes.get(name), frame, tmp)
                    if not refused:
                        accepted.append(f"{name} accepted {label}: {detail}")

    total = len(cells)
    ok_cells = sum(1 for cell in cells if cell["ok"])
    report = {
        "rows": args.rows,
        "lanes": lanes,
        "cells": cells,
        "frames": packed_frames,
        "summary": {
            "cells": total,
            "ok": ok_cells,
            "known": known,
            "unexpected": len(unexpected),
            "resolved": len(resolved),
            "select_cases": select_cases,
            "select_diffs": len(select_diffs),
            "negative_cases": negative_cases,
            "negative_accepted": len(accepted),
        },
        "unexpected": unexpected,
        "resolved": resolved,
        "select_diffs": select_diffs,
        "negative_accepted": accepted,
    }
    passed = not unexpected and not select_diffs and not accepted

    if args.as_json:
        print(json.dumps(report))
        return 0 if passed else 1

    for lane in lanes:
        lane_cells = [cell for cell in cells if cell["lane"] == lane]
        lane_ok = sum(1 for cell in lane_cells if cell["ok"])
        lane_known = sum(1 for cell in lane_cells if not cell["ok"] and cell["baseline"])
        print(f"matrix {lane} {lane_ok}/{len(lane_cells)} ok, known gaps {lane_known}")
    if select_cases:
        print(f"select {select_cases - len(select_diffs)}/{select_cases}")
    if negative_cases:
        print(f"negative {negative_cases - len(accepted)}/{negative_cases} refused")
    for line in unexpected:
        print(f"UNEXPECTED {line}")
    for line in resolved:
        print(f"RESOLVED {line}")
    for line in select_diffs:
        print(f"SELECT DIFF {line}")
    for line in accepted:
        print(f"ACCEPTED {line}")
    print(f"OK: matrix {ok_cells}/{total} ok, known gaps {known}" if passed else "FAIL")
    return 0 if passed else 1


if __name__ == "__main__":
    sys.exit(main())
