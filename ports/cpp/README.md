# arrowlane-cpp

A C++23 implementation of the arrowlane wire frame, the Arrow schema
flatbuffer codec, and four transport lanes. It reads and writes frame format
version 1.

There is no Arrow C++ dependency and no Python at runtime. The only third
party code is zstd, fetched by script for the `ipc-zstd` lane.

## Status

Version 0.1.0. First public release. The wire format is frozen at format version
1 and is checked against pyarrow on every run. The package version stays below
1.0.0 until a 1.0 release is cut.

What works today:

| Area | State |
|---|---|
| frame encode and decode, CRC32 | complete |
| Arrow schema flatbuffer, read and write | complete |
| `json` lane (NDJSON) | complete |
| `ipc` lane (Arrow IPC stream) | complete, zero copy read path |
| `ipc-zstd` lane (zstd level 3) | complete |
| `shm` lane (POSIX shared memory) | complete |
| lane selector from a measured cost model | complete, 388 parity cases |
| chunk streams with backpressure | complete |
| C ABI for foreign bindings | complete |

Every claim above is covered by a test. The suite runs on GCC and Clang in CI,
and on FTLC 0.4.28 on Linux.

## Build

Linux, with FTLC 0.4.28 (the build we use):

```bash
bash scripts/ftlc-build.sh
```

It needs `ftlc` in `$HOME/.ftlc/bin` or set `FTLC`. The script writes to
`build-ftlc/` and runs the tests and the CLI checks. See `docs/ftlc.md` for the
results and limits.

Linux, with GCC 12 or newer, for the C ABI shared library, the sanitizers and
CI:

```bash
bash tools/fetch-zstd.sh
cmake -S . -B build -DCMAKE_BUILD_TYPE=Release
cmake --build build
ctest --test-dir build --output-on-failure
```

A debug build is about thirty times slower, so never quote a benchmark from it.
`describe` reports the build type it was compiled with.

## Test

`bash scripts/ftlc-build.sh` runs the 23 test binaries and the CLI checks on
Linux. `ctest --test-dir build --output-on-failure` runs the same suite on the
CMake build. The POSIX lanes run on Linux only.

## Lanes

| Id | Name | Media type | Notes |
|---|---|---|---|
| 1 | `json` | `application/x-ndjson` | readable, largest, allocates per row |
| 2 | `ipc` | `application/vnd.apache.arrow.stream` | zero copy read path |
| 3 | `ipc-zstd` | `application/vnd.apache.arrow.stream` | zstd, bounded decode |
| 4 | `shm` | `application/vnd.arrowlane.shm` | POSIX only, payload stays in a segment |

## Supported types

Null, Bool, Int8 to Int64, UInt8 to UInt64, Float16, Float32, Float64, Utf8,
LargeUtf8, Binary, LargeBinary, FixedSizeBinary, Decimal128, Decimal256,
Date32, Date64, Time32, Time64, Timestamp with second, millisecond, microsecond
or nanosecond units, and Duration.

## Not supported

Nested types (List, LargeList, FixedSizeList, Struct, Map, Union), run end
encoding, the Arrow view types, Float8, and interval types. A frame that carries
one of these is rejected with a clear error rather than read incorrectly.

Dictionary encoding is supported for `utf8` and `binary` values with an `int32`
index type, unordered, one dictionary per field. Ordered dictionaries, wider
indices and replacement batches are rejected. The json lane renders the values,
not the indices.

Decimal256 is carried by the frame and the IPC lane but not by the json lane.

## Benchmarks

```bash
arrowlane-cpp bench --rows 200000 --repeats 7 --json
```

Every row reports a median with a range. Debug builds are never benchmark
numbers.

## Layout

```text
include/arrowlane/   public headers, including cabi.h
src/                 implementation, detail/ holds the internals
test/                one binary per area, plus the harness
tools/               zstd fetch
docs/                FTLC notes and AI docs
```

## License

Apache License 2.0. See `LICENSE` and `NOTICE`.
Third-party attributions are in `THIRD_PARTY_NOTICES.md`.
