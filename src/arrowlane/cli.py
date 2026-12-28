"""Command line interface: select, pack, unpack, describe and version."""

from __future__ import annotations

import argparse
import json
import sys
from collections.abc import Sequence
from pathlib import Path

from . import __version__
from .costmodel import load, load_default
from .describe import describe
from .errors import ArrowLaneError
from .fixture import fixture_table
from .frame import decode_frame
from .select import Topology, Workload, select_plan
from .transit import pack, unpack


def _build() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(prog="arrowlane", description=__doc__)
    parser.add_argument("--version", action="version", version=f"arrowlane {__version__}")
    sub = parser.add_subparsers(dest="command", required=True)

    select = sub.add_parser("select", help="explain a lane choice")
    select.add_argument("--rows", type=int, required=True)
    select.add_argument("--bytes", type=int, required=True, dest="arrow_bytes")
    select.add_argument("--topology", choices=[t.value for t in Topology], default="same_network")
    select.add_argument("--policy", choices=["latency", "throughput", "cpu"], default="latency")
    select.add_argument("--allow", default=None, help="comma separated lane allowlist")
    select.add_argument("--shm-ready", action="store_true")
    select.add_argument("--model", default=None, help="path to a cost model JSON file")
    select.add_argument("--json", action="store_true", dest="as_json")

    describe_parser = sub.add_parser(
        "describe", help="print the machine-readable capability manifest"
    )
    describe_parser.add_argument("--indent", type=int, default=2)

    pack_parser = sub.add_parser("pack", help="pack the fixture table into a frame")
    pack_parser.add_argument("--lane", choices=["json", "ipc", "ipc-zstd"], default="json")
    pack_parser.add_argument("--rows", type=int, default=500)
    pack_parser.add_argument("--out", required=True)

    unpack_parser = sub.add_parser("unpack", help="read a frame and print its summary")
    unpack_parser.add_argument("path")
    unpack_parser.add_argument("--json", action="store_true", dest="as_json")
    return parser


def _pack(args: argparse.Namespace) -> int:
    try:
        wire = pack(fixture_table(args.rows), lane=args.lane)
        Path(args.out).write_bytes(wire)
    except (ArrowLaneError, OSError, ValueError) as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 2
    return 0


def _unpack(args: argparse.Namespace) -> int:
    try:
        raw = Path(args.path).read_bytes()
        frame = decode_frame(raw)
        table = unpack(raw)
    except (ArrowLaneError, OSError) as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 2
    if args.as_json:
        print(
            json.dumps({"lane": frame.lane, "rows": table.num_rows, "columns": table.num_columns})
        )
    else:
        print(f"lane={frame.lane} rows={table.num_rows} columns={table.num_columns}")
    return 0


def main(argv: Sequence[str] | None = None) -> int:
    """Run one CLI command and return the exit code."""
    args = _build().parse_args(argv)
    if args.command == "describe":
        print(json.dumps(describe(), indent=args.indent))
        return 0
    if args.command == "pack":
        return _pack(args)
    if args.command == "unpack":
        return _unpack(args)
    try:
        model = load(args.model) if args.model else load_default()
        allowed = (
            tuple(part.strip() for part in args.allow.split(",") if part.strip())
            if args.allow
            else None
        )
        decision = select_plan(
            Workload(rows=args.rows, arrow_bytes=args.arrow_bytes),
            topology=args.topology,
            policy=args.policy,
            model=model,
            allowed=allowed,
            shm_ready=args.shm_ready,
        )
    except (ArrowLaneError, OSError, ValueError) as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 2
    if args.as_json:
        print(json.dumps(decision.as_dict()))
    else:
        print(
            f"lane={decision.lane} reason={decision.reason} "
            f"predicted_ms={decision.predicted_ms:.3f} predicted_bytes={decision.predicted_bytes}"
        )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
