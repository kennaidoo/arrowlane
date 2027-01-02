# Arrowlane parity matrix

Capability matrix across the five implementations at the pinned commits. Per-port evidence commands are in the port row files.

| Capability | python | cpp | c23 | rust | zig |
|---|---|---|---|---|---|
| Build entry | pyproject and uv | CMake | make | cargo | zig build |
| Lanes | json, ipc, ipc-zstd, shm | json, ipc, ipc-zstd, shm | json, ipc, ipc-zstd, shm | json, ipc, ipc-zstd, shm | json, ipc, ipc-zstd, shm |
| CLI verbs | select, describe, pack, unpack | select, describe, bench, pack, unpack | version, select, pack, unpack, bench, fuzz, shm-roundtrip | select, describe, pack, unpack, bench | describe, version, schema-*, pack-*, unpack-*, select, bench |
| Schema families | Arrow via pyarrow | general | general | general | general |
| Decimal | decimal128 in JSON lane and fixture | decimal128 in decimal.cpp | type 7 in schema reader and JSON parse_decimal | Decimal128 in JSON lane | decimal in schema_general |
| Dictionary policy | check_dictionary_policy | dictionary_test | none found | none found | none found |
| Digest | schema_digest in table.py | digest.hpp | digest in format layer | not found in frame.rs | digest in frame.zig |
| Cost model | costmodel.json | costmodel.json | none | costmodel.json | costmodel.zig |
| Error codes | errors.py | error.hpp | aln_error in aln.h | error.rs | error set in root.zig |
| Fuzz | tests/test_fuzz.py | frame_fuzz_test.cpp | make fuzz and fuzz-deterministic | none found | zig build fuzz |
| C ABI | none | cabi.h | static library and aln.h | none | arrowlane_zig.h |
| Docs manifest | yes | yes | none | yes | yes |
| Tests | 26 test files | 23 test cpp files | 33 test files | tests in src modules | tests in src/tests.zig |
| Gate | gate.sh | ctest GCC and Clang, FTLC | gate.sh | cargo fmt, clippy, test, release | gate.sh |

## Best asset per port

| Port | Asset to keep |
|---|---|
| python | reference spec, conformance matrix, wheel check, coverage and mypy strict |
| cpp | allocator budgets, SIMD CRC kernels, Clang and sanitizer jobs, SHA-pinned actions, C ABI |
| c23 | lean core, allocation failure injection, pinned clang-format lint, fuzz |
| rust | clippy gate, advanced CodeQL, OSV workflows |
| zig | 8 MiB size gate, deterministic fuzz, vendored zstd, pin check |

## Language-agnostic gaps

- cpp src/main.cpp:395 and docs/ai/manifest.json report the ipc-zstd media type as application/vnd.arrowlane.zstd, while cpp src/zstd_lane.cpp:39 writes application/vnd.apache.arrow.stream in the lane header and python, c23, rust and zig report application/vnd.apache.arrow.stream. The wire headers agree in the matrix; the describe metadata differs. Align cpp to application/vnd.apache.arrow.stream.
- Zig exposes fixture harness verbs (schema-*, pack-int64, unpack-int64, pack-ipc-int64, unpack-ipc-int64, pack-chunks, unpack-chunks) in the production CLI; the language-agnostic surface is select, describe, pack, unpack, bench.
- Dictionary support: python check_dictionary_policy and cpp dictionary_test only; c23, rust and zig have no dictionary hits in include or src.
- Decimal support: present in all five, at the JSON or schema reader layer.
- Cost model: python, cpp, rust and zig hold a gain table; c23 has none.
- Rust has no fuzz target found.
- c23 has no docs/ai/manifest.json.
- Fixture copies: each port carries its own fixtures today; spec/fixtures becomes the canonical set in Phase 1.

## Files

- [baseline.md](baseline.md)
- [python.md](python.md)
- [cpp.md](cpp.md)
- [c23.md](c23.md)
- [rust.md](rust.md)
- [zig.md](zig.md)
- [fixtures.md](fixtures.md)
- [branches.md](branches.md)
- [build-practices.md](build-practices.md)
