# Performance baseline

Measured 2027-01-02 from commit `09e03d2` with `python bench/ports.py`.
The script runs each port's own `bench` subcommand on the canonical
eight-column fixture at four row counts, five repeats per point, and measures
the single-core `libc.memcpy` ceiling on the same host.

| Item | Value |
|---|---|
| CPU | AMD Ryzen 7 5800X3D 8-Core Processor |
| Kernel | 7.3.11-2-omarchy |
| Memory | 15 GiB |
| Rows | 1 000, 10 000, 100 000, 500 000 |
| Repeats | 5 |
| memcpy ceiling | 37.3 GB/s read and write (512 MiB, median of 5) |

The ceiling counts the read and the write, so it is about 18.6 GB/s of bytes
copied one way. The GB/s columns below are one-way wire bytes per second:
`wire_bytes / ms / 1e6`. An earlier run of the same command measured a 39.0
GB/s ceiling, so treat the host ceiling as roughly 37 to 39 GB/s.

## 500 000 rows

| Lane | Port | Wire bytes | Encode ms | Decode ms | Encode GB/s | Decode GB/s |
|---|---|---:|---:|---:|---:|---:|
| json | c23 | 106 612 924 | 1012.6 | 549.6 | 0.105 | 0.194 |
| json | cpp | 106 612 928 | 613.5 | 994.5 | 0.174 | 0.107 |
| json | rust | 106 612 956 | 500.7 | 1996.8 | 0.213 | 0.053 |
| json | zig | 106 612 904 | 221.0 | 553.8 | 0.482 | 0.193 |
| ipc | c23 | 31 817 317 | 37.7 | 16.9 | 0.844 | 1.880 |
| ipc | cpp | 31 817 321 | 12.8 | 22.3 | 2.486 | 1.430 |
| ipc | rust | 31 817 613 | 5.0 | 5.6 | 6.309 | 5.682 |
| ipc | zig | 31 817 289 | 43.6 | 14.1 | 0.729 | 2.257 |
| ipc-zstd | c23 | 3 801 337 | 80.4 | 43.6 | 0.047 | 0.087 |
| ipc-zstd | cpp | 3 801 341 | 68.2 | 27.0 | 0.056 | 0.141 |
| ipc-zstd | rust | 3 821 226 | 52.8 | 23.2 | 0.072 | 0.164 |
| ipc-zstd | zig | 3 801 403 | 103.3 | 35.8 | 0.037 | 0.106 |

## ipc-zstd per uncompressed byte

The compressed wire is about 8.4 times smaller than the IPC stream of the
same fixture. The table below divides the IPC stream bytes by the ipc-zstd
time, which is the work the codec actually does.

| Port | Encode GB/s | Decode GB/s |
|---|---:|---:|
| c23 | 0.396 | 0.729 |
| cpp | 0.467 | 1.178 |
| rust | 0.602 | 1.370 |
| zig | 0.308 | 0.889 |

## Bench comparability audit

Each port's `bench` subcommand was read before trusting the table. The four
harnesses do not all time the same work.

| Port | Fixture | Warm-up | Encode covers | Decode covers | zstd level |
|---|---|---|---|---|---:|
| c23 | `aln_fixture_build`, once, untimed | one pack and one decode per lane | `aln_pack`, frame included | `decode_frame`: header, schema, lane decode into an owned table | 3 |
| cpp | `make_fixture`, once, untimed | one encode per lane | `encode_lane` plus `encode_frame` | `decode_frame` plus `decode_lane` into a `RecordBatch` | 3 |
| rust | `sample_batch`, once, untimed | none | `pack`: lane encode plus `encode_frame` | `unpack`: `decode_frame` plus lane decode into a `RecordBatch` | 3 |
| zig | none: payload generated from the row count per call | none | `encodeSample` / `encodeFrame`: fixture generation and frame build | `validate` / `validateRange`: JSON lines parsed into a `FixtureRow` and tag-checked; IPC metadata compared, values not copied | 3 |

Differences that affect the reading of the table:

- Zig encode includes fixture generation, which the other three do outside the
  timer. Its encode rate is a lower bound for the codec path.
- Zig decode is validation. It checks the payload and counts rows, and does not
  build Arrow columns. Its decode rate is not the same work as the c23, cpp
  and rust decodes, which materialise a table.
- c23 warms both encode and decode once per lane, cpp warms encode only, rust
  and zig start cold. With five repeats and a median the effect is small at
  500 000 rows.
- All four use zstd level 3 and include the ALN frame in both timings. Wire
  sizes differ by a few dozen bytes because the header JSON differs: the
  producer string per port and the per-port schema flatbuffer encoding have
  different lengths. The payload bytes are equal (the 1-row JSON payload is
  189 bytes in all four).

## Reading the numbers

- Fastest per lane at 500 000 rows: zig JSON encode, c23 and zig JSON decode
  (tie), rust IPC encode and decode, rust ipc-zstd encode and decode.
- cpp IPC is fast at 100 000 rows (12.1 encode, 11.8 decode GB/s) and drops to
  2.5 and 1.4 GB/s at 500 000 rows. Do not quote the small-row rate for large
  tables without checking this scaling first.
- At 1 000 rows the fixed per-call cost dominates: cpp IPC encode is 0.014 ms.
  Use 500 000 rows for throughput claims.
- Biggest measured gaps to close: rust JSON decode (0.053 GB/s), zig IPC encode
  (0.729 GB/s against rust 6.3), c23 IPC encode (0.844), and zig ipc-zstd
  encode (0.308 GB/s per uncompressed byte against rust 0.602).

The raw records, including all four row counts, are written to
`bench/results/ports-<UTC timestamp>.json` (git ignored).
