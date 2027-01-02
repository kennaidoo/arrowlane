# Zig capability row

| Capability | Value | Evidence command |
|---|---|---|
| Build entry | build.zig and build.zig.zon | `ls build.zig build.zig.zon` |
| Lanes | json, ipc, ipc-zstd, shm | `ls src/ipc_zstd.zig src/shm_lane.zig` |
| CLI verbs | describe, version, schema-*, pack-*, unpack-*, select, bench | `grep -n 'std.mem.eql(u8, command' src/main.zig` |
| Schema families | general schema | `ls src/schema_general.zig` |
| Decimal | decimal in schema_general.zig | `grep -c decimal src/schema_general.zig` |
| Dictionary policy | not present in schema_general.zig | `grep -c dictionary src/schema_general.zig` |
| Digest | digest in the frame module | `grep -n 'digest' src/frame.zig` |
| Cost model | src/costmodel.zig | `ls src/costmodel.zig` |
| Error codes | error set in src/root.zig | `ls src/root.zig` |
| Fuzz | zig build fuzz, src/fuzz.zig | `ls src/fuzz.zig` |
| C ABI | include/arrowlane_zig.h and src/cabi.zig | `ls include/arrowlane_zig.h src/cabi.zig` |
| Docs manifest | docs/ai/manifest.json | `ls docs/ai/manifest.json` |
| Tests | tests in src/tests.zig | `ls src/tests.zig` |
| Gate | bash scripts/gate.sh | `ls scripts/gate.sh` |

## Reader

The lane readers accept the canonical fixture schema in any flatbuffer encoding. Schema equality is semantic
(`schema_general.matchesFixtureText`) and the record batch metadata is parsed from its flatbuffer, not from the
pinned zig template. On 2027-01-02 the interop matrix reported `OK: matrix 75/75 ok, known gaps 0` with
`uv run --no-sync python interop/check_matrix.py --exe cpp=... --exe c23=... --exe rust=... --exe zig=...`.
