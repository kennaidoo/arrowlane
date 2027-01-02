#!/usr/bin/env python3
"""Baseline the four compiled ports against the host's memcpy ceiling.

Each port has its own ``bench`` subcommand on the canonical eight-column
fixture. This script runs all four on the same rows and repeats, normalises the
four output formats into one record list, and measures the single-core memcpy
ceiling of the host with libc.memcpy so a lane throughput has a scale.
"""

from __future__ import annotations

import argparse
import ctypes
import datetime as dt
import json
import platform
import shutil
import statistics
import subprocess
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
BINARIES = {
    "c23": ROOT / "ports/c23/build/aln",
    "cpp": ROOT / "ports/cpp/build/arrowlane-cpp",
    "rust": ROOT / "ports/rust/target/release/arrowlane",
    "zig": ROOT / "ports/zig/zig-out/bin/arrowlane-zig",
}
LANES = ("json", "ipc", "ipc-zstd")
DEFAULT_ROWS = "1000,10000,100000,500000"
REPEATS = 5
GIT = shutil.which("git") or "git"


def parse_cpp(text: str) -> dict[str, tuple[int, float, float]]:
    """Read the NDJSON lines cpp prints for --json: one record per lane."""
    lanes: dict[str, tuple[int, float, float]] = {}
    for line in text.splitlines():
        line = line.strip()
        if not line.startswith("{"):
            continue
        record = json.loads(line)
        lanes[record["lane"]] = (
            int(record["wire_bytes"]),
            float(record["enc_ms"]),
            float(record["dec_ms"]),
        )
    return lanes


def parse_c23(text: str) -> dict[str, tuple[int, float, float]]:
    """Read the single JSON document c23 prints for --json: sample arrays."""
    document = json.loads(text)
    lanes: dict[str, tuple[int, float, float]] = {}
    for lane, record in document["lanes"].items():
        lanes[lane] = (
            int(record["wire_bytes"]),
            float(statistics.median(record["encode_ms"])),
            float(statistics.median(record["decode_ms"])),
        )
    return lanes


def parse_table(text: str) -> dict[str, tuple[int, float, float]]:
    """Read the text table rust and zig print: lane wire_bytes enc_ms dec_ms."""
    lanes: dict[str, tuple[int, float, float]] = {}
    for line in text.splitlines():
        parts = line.split()
        if len(parts) == 4 and parts[0] in LANES:
            lanes[parts[0]] = (int(parts[1]), float(parts[2]), float(parts[3]))
    return lanes


def bench_port(
    name: str, exe: Path, rows: int, repeats: int
) -> dict[str, tuple[int, float, float]]:
    """Run one port's bench subcommand at one row count."""
    command = [str(exe), "bench", "--rows", str(rows), "--repeats", str(repeats)]
    if name in ("c23", "cpp"):
        command.append("--json")
    result = subprocess.run(command, capture_output=True, text=True, check=False)
    if result.returncode != 0:
        raise SystemExit(f"{name} bench --rows {rows} failed: {result.stderr.strip()}")
    if name == "cpp":
        return parse_cpp(result.stdout)
    if name == "c23":
        return parse_c23(result.stdout)
    return parse_table(result.stdout)


def memcpy_ceiling(mib: int, repeats: int) -> float:
    """Single-core libc memcpy in GB/s, counting the read and the write."""
    size = mib * 1024 * 1024
    source = ctypes.create_string_buffer(size)
    target = ctypes.create_string_buffer(size)
    memcpy = ctypes.CDLL(None).memcpy
    memcpy.restype = ctypes.c_void_p
    memcpy.argtypes = [ctypes.c_void_p, ctypes.c_void_p, ctypes.c_size_t]
    source_pointer = ctypes.cast(source, ctypes.c_void_p)
    target_pointer = ctypes.cast(target, ctypes.c_void_p)
    samples = []
    for _ in range(repeats):
        start = time.perf_counter()
        memcpy(target_pointer, source_pointer, size)
        seconds = time.perf_counter() - start
        samples.append(2.0 * size / seconds / 1e9)
    return statistics.median(samples)


def git_commit() -> str:
    """The commit the baseline was measured from, when the tree has one."""
    result = subprocess.run([GIT, "rev-parse", "HEAD"], capture_output=True, text=True, check=False)
    return result.stdout.strip() if result.returncode == 0 else "unknown"


def cpu_model() -> str:
    """The CPU model name, when the host exposes one."""
    try:
        for line in Path("/proc/cpuinfo").read_text(encoding="utf-8").splitlines():
            if line.startswith("model name"):
                return line.split(":", 1)[1].strip()
    except OSError:
        pass
    return platform.processor()


def main(argv: list[str] | None = None) -> int:
    """Run the baseline and print the normalised table."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--rows", default=DEFAULT_ROWS)
    parser.add_argument("--repeats", type=int, default=REPEATS)
    parser.add_argument("--mib", type=int, default=512)
    parser.add_argument("--out", type=Path, default=None)
    args = parser.parse_args(argv)

    rows_list = [int(part) for part in args.rows.split(",") if part]
    ceiling = memcpy_ceiling(args.mib, args.repeats)
    print(
        f"memcpy ceiling {ceiling:.1f} GB/s (read+write, {args.mib} MiB, median of {args.repeats})"
    )
    print(
        f"{'rows':>7} {'lane':9} {'port':5} {'wire_bytes':>12} "
        f"{'enc_ms':>10} {'dec_ms':>10} {'enc_GB/s':>9} {'dec_GB/s':>9}"
    )
    records = []
    for rows in rows_list:
        for name, exe in BINARIES.items():
            if not exe.exists():
                parser.error(f"binary not found: {exe}")
            lanes = bench_port(name, exe, rows, args.repeats)
            for lane in LANES:
                wire, enc_ms, dec_ms = lanes[lane]
                enc_gbs = wire / enc_ms / 1e6
                dec_gbs = wire / dec_ms / 1e6
                print(
                    f"{rows:>7} {lane:9} {name:5} {wire:>12} "
                    f"{enc_ms:>10.3f} {dec_ms:>10.3f} {enc_gbs:>9.3f} {dec_gbs:>9.3f}"
                )
                records.append(
                    {
                        "rows": rows,
                        "lane": lane,
                        "port": name,
                        "wire_bytes": wire,
                        "enc_ms": enc_ms,
                        "dec_ms": dec_ms,
                    }
                )
    now = dt.datetime.now(dt.UTC)
    out = args.out or ROOT / "bench/results" / f"ports-{now:%Y%m%dT%H%M%SZ}.json"
    out.parent.mkdir(parents=True, exist_ok=True)
    payload = {
        "schema_version": 1,
        "provenance": {
            "platform": platform.platform(),
            "kernel": platform.release(),
            "cpu": cpu_model(),
            "commit": git_commit(),
            "measured_at": now.isoformat(timespec="seconds"),
            "command": "python bench/ports.py",
            "rows": rows_list,
            "repeats": args.repeats,
            "memcpy_mib": args.mib,
            "memcpy_ceiling_gbs": ceiling,
        },
        "records": records,
    }
    out.write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")
    print(out)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
