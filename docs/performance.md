# Performance baseline

Measured 2027-01-02 from commit `92a6192` with `python bench/ports.py`.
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
| memcpy ceiling | 40.3 GB/s read and write (512 MiB, median of 5) |

The ceiling counts the read and the write, so it is about 20.2 GB/s of bytes
copied one way. The GB/s columns below are one-way wire bytes per second:
`wire_bytes / ms / 1e6`. Runs of the same command measured 37.3, 38.0, 39.0
and 40.3 GB/s, so treat the host ceiling as roughly 37 to 40 GB/s.

## 500 000 rows

| Lane | Port | Wire bytes | Encode ms | Decode ms | Encode GB/s | Decode GB/s |
|---|---|---:|---:|---:|---:|---:|
| json | c23 | 106 612 924 | 990.7 | 531.1 | 0.108 | 0.201 |
| json | cpp | 106 612 928 | 617.8 | 430.8 | 0.173 | 0.247 |
| json | rust | 106 612 956 | 238.5 | 282.0 | 0.447 | 0.378 |
| json | zig | 106 612 904 | 222.7 | 546.7 | 0.479 | 0.195 |
| ipc | c23 | 31 817 317 | 36.7 | 16.5 | 0.867 | 1.928 |
| ipc | cpp | 31 817 321 | 2.6 | 2.4 | 12.166 | 13.274 |
| ipc | rust | 31 817 613 | 5.3 | 5.3 | 6.015 | 5.961 |
| ipc | zig | 31 817 289 | 43.7 | 13.8 | 0.729 | 2.300 |
| ipc-zstd | c23 | 3 801 337 | 79.0 | 43.4 | 0.048 | 0.088 |
| ipc-zstd | cpp | 3 801 341 | 48.3 | 16.0 | 0.079 | 0.237 |
| ipc-zstd | rust | 3 821 226 | 52.5 | 34.2 | 0.073 | 0.112 |
| ipc-zstd | zig | 3 801 403 | 102.7 | 35.9 | 0.037 | 0.106 |

## ipc-zstd per uncompressed byte

The compressed wire is about 8.4 times smaller than the IPC stream of the
same fixture. The table below divides the IPC stream bytes by the ipc-zstd
time, which is the work the codec actually does.

| Port | Encode GB/s | Decode GB/s |
|---|---:|---:|
| c23 | 0.403 | 0.732 |
| cpp | 0.659 | 1.986 |
| rust | 0.606 | 0.930 |
| zig | 0.310 | 0.886 |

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

- Fastest per lane at 500 000 rows: zig JSON encode, rust JSON decode, cpp IPC
  encode and decode, cpp ipc-zstd encode and decode, cpp ipc-zstd decode per
  uncompressed byte. Zig encode includes fixture generation and zig decode is
  validation, so see the audit above.
- rust JSON moved from 0.213 encode and 0.053 decode GB/s at `09e03d2` to
  0.453 and 0.375 at `26bfc84`, and reads 0.447 and 0.378 here.
- cpp IPC moved from 2.402 and 1.417 GB/s at `26bfc84` to 12.166 and 13.274
  after the payload move (`bb02849`). cpp JSON decode moved from 0.108 to 0.247
  after the cursor decoder (`9239c9e`). cpp ipc-zstd decode moved from 0.141 to
  0.237 (27.0 to 16.0 ms) because the zstd lane now moves its decompressed
  buffer into the owner.
- At 1 000 rows the fixed per-call cost dominates: cpp IPC encode is 0.017 ms
  and rust IPC encode 0.013 ms. Use 500 000 rows for throughput claims.
- Biggest measured gaps to close: c23 JSON encode (0.108 GB/s), cpp JSON
  encode (0.173), zig JSON decode (0.195, validation only), c23 IPC encode
  (0.867), zig IPC encode (0.729, includes fixture generation), and zig
  ipc-zstd encode (0.310 GB/s per uncompressed byte against cpp 0.659).
- The rust bench runs json, ipc and ipc-zstd in one process. Heap state from
  an earlier lane moves the later lanes: after the streaming JSON decoder the
  ipc-zstd decode reads 33.2 ms in the sequence against 23.2 ms before it,
  while a standalone `unpack` of the same frame is equal (49.9 against 49.6
  ms). Treat single-process cross-lane numbers as approximate.

## Resolved

- cpp IPC scaling cliff (recorded at `19fb15e`): the lane ran 12.5 encode and
  12.3 decode GB/s at 100 000 rows and 2.4 and 1.4 at 500 000 rows, with the
  cliff exactly at 262 144 rows. The cpp decode path copied the payload twice
  per call. `bb02849` adds `decode_ipc_owned` and a `decode_lane(Frame&&)`
  overload that move the payload into the shared owner; the zstd lane moves
  its decompressed buffer the same way. The 500 000-row ipc lane now reads
  2.6 ms encode and 2.4 ms decode.
- cpp JSON decode at 0.108 GB/s (`26bfc84`): `9239c9e` replaces the
  `JsonValue` tree per row with a byte scanner that decodes each span straight
  into the column builders, and drops the payload copy. 0.247 GB/s at
  500 000 rows.

## Open items

- c23 JSON encode (0.108 GB/s), cpp JSON encode (0.173) and c23 IPC encode
  (0.867) are the slowest lanes outside zig's fixture-inclusive encode and
  validation-only decode. zig IPC encode needs the fixture generation
  separated from the codec before optimising blind.

The raw records, including all four row counts, are written to
`bench/results/ports-<UTC timestamp>.json` (git ignored).
