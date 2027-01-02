# Performance baseline

Measured 2027-01-02 from commit `26bfc84` with `python bench/ports.py`.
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
| memcpy ceiling | 38.0 GB/s read and write (512 MiB, median of 5) |

The ceiling counts the read and the write, so it is about 19.0 GB/s of bytes
copied one way. The GB/s columns below are one-way wire bytes per second:
`wire_bytes / ms / 1e6`. Runs of the same command measured 37.3, 38.0 and
39.0 GB/s, so treat the host ceiling as roughly 37 to 39 GB/s.

## 500 000 rows

| Lane | Port | Wire bytes | Encode ms | Decode ms | Encode GB/s | Decode GB/s |
|---|---|---:|---:|---:|---:|---:|
| json | c23 | 106 612 924 | 992.4 | 545.6 | 0.107 | 0.195 |
| json | cpp | 106 612 928 | 615.8 | 987.9 | 0.173 | 0.108 |
| json | rust | 106 612 956 | 235.1 | 284.2 | 0.453 | 0.375 |
| json | zig | 106 612 904 | 219.5 | 553.7 | 0.486 | 0.193 |
| ipc | c23 | 31 817 317 | 36.7 | 16.6 | 0.867 | 1.914 |
| ipc | cpp | 31 817 321 | 13.2 | 22.5 | 2.402 | 1.417 |
| ipc | rust | 31 817 613 | 5.7 | 5.7 | 5.549 | 5.597 |
| ipc | zig | 31 817 289 | 43.9 | 14.1 | 0.725 | 2.260 |
| ipc-zstd | c23 | 3 801 337 | 79.2 | 43.0 | 0.048 | 0.088 |
| ipc-zstd | cpp | 3 801 341 | 68.0 | 27.0 | 0.056 | 0.141 |
| ipc-zstd | rust | 3 821 226 | 54.2 | 33.2 | 0.071 | 0.115 |
| ipc-zstd | zig | 3 801 403 | 102.6 | 35.6 | 0.037 | 0.107 |

## ipc-zstd per uncompressed byte

The compressed wire is about 8.4 times smaller than the IPC stream of the
same fixture. The table below divides the IPC stream bytes by the ipc-zstd
time, which is the work the codec actually does.

| Port | Encode GB/s | Decode GB/s |
|---|---:|---:|
| c23 | 0.402 | 0.740 |
| cpp | 0.468 | 1.177 |
| rust | 0.587 | 0.959 |
| zig | 0.310 | 0.893 |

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

- Fastest per lane at 500 000 rows: zig JSON encode, rust JSON decode, rust
  IPC encode and decode, rust ipc-zstd encode and decode. Zig encode includes
  fixture generation and zig decode is validation, so see the audit above.
- rust JSON moved from 0.213 encode and 0.053 decode GB/s at `09e03d2` to
  0.453 and 0.375 after the streaming decoder and the allocation-free encoder.
- cpp IPC is fast at 100 000 rows (12.5 encode, 12.3 decode GB/s) and drops to
  2.4 and 1.4 GB/s at 500 000 rows. Do not quote the small-row rate for large
  tables without checking this scaling first.
- At 1 000 rows the fixed per-call cost dominates: cpp IPC encode is 0.014 ms
  and rust IPC encode 0.013 ms. Use 500 000 rows for throughput claims.
- Biggest measured gaps to close: cpp JSON decode (0.108 GB/s), c23 JSON
  encode (0.107), zig IPC encode (0.725 against rust 5.5), c23 IPC encode
  (0.867), and zig ipc-zstd encode (0.310 GB/s per uncompressed byte against
  rust 0.587).
- The rust bench runs json, ipc and ipc-zstd in one process. Heap state from
  an earlier lane moves the later lanes: after the streaming JSON decoder the
  ipc-zstd decode reads 33.2 ms in the sequence against 23.2 ms before it,
  while a standalone `unpack` of the same frame is equal (49.9 against 49.6
  ms). Treat single-process cross-lane numbers as approximate.

## Open items

- cpp IPC collapses above 262 100 rows: 12.5 encode and 12.3 decode GB/s at
  100 000 rows, 9.9 and 10.2 at 260 000 rows, then 2.4 and 1.4 at 500 000
  rows. The cliff sits exactly at 262 144 rows and is allocator state, not the
  IPC code: with `MALLOC_TRIM_THRESHOLD_=-1` and
  `MALLOC_MMAP_THRESHOLD_=33554432` the 500 000-row ipc lane reads 3.9 ms
  encode and 4.6 ms decode instead of 13.0 and 22.6 ms. The cpp decode path
  copies the payload twice per call (`decode_frame` into `Frame::payload`,
  then `decode_ipc` into a shared owner). Next step: remove one copy and
  re-measure.

The raw records, including all four row counts, are written to
`bench/results/ports-<UTC timestamp>.json` (git ignored).
