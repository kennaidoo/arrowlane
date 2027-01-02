# Rust capability row

| Capability | Value | Evidence command |
|---|---|---|
| Build entry | Cargo workspace, crates/arrowlane | `ls Cargo.toml crates/arrowlane/Cargo.toml` |
| Lanes | json, ipc, ipc-zstd, shm | `ls crates/arrowlane/src/lanes` |
| CLI verbs | select, describe, pack, unpack, bench | `grep -n '=> cmd_' crates/arrowlane/src/main.rs` |
| Schema families | general schema codec | `ls crates/arrowlane/src/schema_codec.rs` |
| Decimal | Decimal128 in the JSON lane | `grep -n 'Decimal128Type' crates/arrowlane/src/lanes/json_lane.rs` |
| Dictionary policy | not present in crates/arrowlane/src | `grep -rn -i dictionary crates/arrowlane/src` |
| Digest | not present in frame.rs | `grep -n digest crates/arrowlane/src/frame.rs` |
| Cost model | crates/arrowlane/src/costmodel.json | `ls crates/arrowlane/src/costmodel.json` |
| Error codes | crates/arrowlane/src/error.rs | `ls crates/arrowlane/src/error.rs` |
| Fuzz | none found | `ls crates/arrowlane/src` |
| C ABI | none | `ls crates` |
| Docs manifest | docs/ai/manifest.json | `ls docs/ai/manifest.json` |
| Tests | tests in src modules | `ls crates/arrowlane/src` |
| Gate | cargo fmt, clippy, test, build --release | `ls rust-toolchain.toml` |
