# Changelog

All notable changes to this project are recorded here. The format follows
Keep a Changelog, and the project uses semantic versioning.

## Unreleased

## 0.4.1 - 2026-12-06

### Added

- `docs/format.md` states the frame layout, lane ids, header keys and limits.
  `tests/test_format_doc.py` compares every value with the encoder, so the
  document cannot drift.
- `scripts/check_wheel.py` and `scripts/package_check.sh` prove a built wheel
  carries the licence, the NOTICE and the agent documents.
- The CI `package` job builds a wheel and runs that check.
- `tests/test_golden_payload.py` pins the SHA-256 of the 606 byte payload, so a
  dependency change fails with one stable number.

### Changed

- The agent manifest and the quickstart install the package from the repository.
  No PyPI release exists.
- `scripts/gate.sh` runs `uv lock --check` and the wheel check, so the local gate
  matches CI.
- The wheel ships `NOTICE` under `dist-info/licenses`, as Apache-2.0 requires.
- `docs/platforms.md` no longer claims a test check that does not exist.

## 0.4.0 - 2026-10-31

### Added

- Containerized three-way benchmark for Python, Rust and Zig on the canonical
  eight-column fixture at 200,000 rows.
- Docker images, Compose services and a result driver under
  `bench/containers/`.
- `tests/test_dictionary_interop.py` reads a stream written by the C++ port when
  `ARROWLANE_CPP_DICT` names it, and skips otherwise.
- `tests/test_golden_payload.py` pins the 606 byte json payload that the C++ suite
  also pins, so a dependency upgrade fails here first.
- `docs/platforms.md` records why the checksum needs no arm64 work: `zlib.crc32`
  already uses the ARM CRC32 instructions through the C library.

### Changed

- The JSON lane serialises the whole row list in one encoder call and splits the
  outer array into NDJSON. Nested columns and strings containing the split marker
  use the row fallback.
- The `ipc` lane rejects a dictionary column outside the format subset: indices
  must be int32, the dictionary must be unordered, and values must be utf8 or
  binary. A frame that used to encode with an ordered dictionary or a wider index
  now raises `FrameError`, which matches the C++ reader.
- Document Linux arm64 and Apple silicon support.
- Document Windows arm64 and FreeBSD arm64 as unsupported for Python because
  the PyArrow wheel and port versions do not match.
- The security policy uses best-effort review without fixed-day targets.

## 0.3.1 - 2026-10-29

### Changed

- Relaxed `SECURITY.md` response targets to 30-day acknowledgement and 120-day
  fix or documented decision, marked as best-effort targets rather than an SLA.

## 0.3.0 - 2026-10-28

### Added

- Chunked frames with `id`, `index` and `last` metadata.
- `pack_chunks`, `unpack_chunks`, `assemble_chunks` and `transit_chunks`.
- `write_chunks` and `read_chunks` for binary streams.
- `write_frame` and `read_frame` for frame streams without a join copy.
- `ChunkInfo`, `ChunkError` and adaptive chunk splitting.
- `bench/memory_probe.py` and `docs/platforms.md`.

### Changed

- Large tables stream in bounded chunks. The producer encodes one chunk at a
  time, so peak allocation follows the chunk size, not the table size.

## 0.2.0 - 2026-10-28

### Added

- Public facade: `plan`, `pack`, `unpack` and `transit`.
- Container demo: ASGI service, load client, results console and compose stack.
- Benchmark harness: codec probe, calibration and a gate with a negative control.
- Architecture decision records.
- Fuzz tests for the frame and descriptor parsers.

### Changed

- The shipped cost model is measured, with every residual recorded in provenance.
- Starlette moved to the patched line with `httpx2`.
- The package is Alpha and declares Linux, macOS and Windows.

### Fixed

- Windows segment writes use binary mode.
- The frame CRC is checked before the payload is copied.
- The header cap matches the 16-bit wire field.
- Every lane honours `max_uncompressed`.
- The JSON lane rejects schema drift instead of null filling.
- The CLI returns a typed error contract.

## 0.1.0 - 2026-10-28

### Added

- Frame format with a 38 byte prefix, a JSON header and a CRC32 payload check.
- Lanes: typed NDJSON, Arrow IPC, Arrow IPC with zstd, and POSIX shared memory.
- Lane selector with a measured cost model and a JSON fallback for small gains.
- Command line interface: `arrowlane select`.
