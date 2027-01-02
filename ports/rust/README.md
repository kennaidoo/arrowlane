# arrowlane-rust

Rust implementation of the arrowlane frame, lane selector and chunk streams.

> Status: Alpha source preview. No release artifacts yet. The API may change.

The wire format is fixed and versioned: a 38 byte prefix, a UTF-8 JSON header
and a CRC32-checked payload. The selector is deterministic, so the same input
produces the same lane and reason.

## Why arrowlane-rust

- Encode directly from Arrow buffers, without building an object per row.
- Decode a frame as a view over the caller's buffer.
- Select a lane deterministically from a measured cost model.

## Quick start

```bash
cargo build --release
./target/release/arrowlane select --rows 200000 --bytes 13000000
./target/release/arrowlane bench --rows 200000 --repeats 5
```

## Library example

```rust
use arrow_array::{Int64Array, RecordBatch, StringArray};
use arrow_schema::{DataType, Field, Schema};
use std::sync::Arc;

let schema = Arc::new(Schema::new(vec![
    Field::new("id", DataType::Int64, false),
    Field::new("name", DataType::Utf8, true),
]));
let batch = RecordBatch::try_new(schema, vec![
    Arc::new(Int64Array::from(vec![1, 2, 3])),
    Arc::new(StringArray::from(vec!["a", "b", "c"])),
])?;

let (wire, decision) = arrowlane::transit(
    &batch,
    &arrowlane::TransitOptions::default(),
)?;
let out = arrowlane::unpack(
    &wire,
    None,
    None,
    arrowlane::MAX_PAYLOAD_BYTES,
    arrowlane::MAX_UNCOMPRESSED_BYTES,
)?;
assert_eq!(out, batch);
# Ok::<(), arrowlane::ArrowLaneError>(())
```

## Install

There is no crates.io release yet. Use the repository as a path dependency, or
build the binary from a checkout.

## Lanes

| Lane | Media type | Availability | Tradeoff |
|---|---|---|---|
| `json` | `application/x-ndjson` | Linux | Easiest to inspect, largest |
| `ipc` | `application/vnd.apache.arrow.stream` | Linux | Fast, no compression |
| `ipc-zstd` | `application/vnd.apache.arrow.stream` | Linux | Small wire, fixed decode cost |
| `shm` | `application/vnd.arrowlane.shm` | Linux only | Descriptor on the wire, payload in a segment |

## Limits

- The Arrow IPC decoder still copies the payload into the Arrow reader. `decode_frame_view` removes the frame copy, not the decoder copy.
- The `shm` lane is POSIX only and is supported on Linux only.
- CRC32 is not a MAC. Terminate TLS in front of off-host use.
- There is no prebuilt release artifact yet.

## Platforms

The portable lanes run on Linux x86_64 and Linux aarch64. The `shm` lane runs
on Linux with `/dev/shm` or `ARROWLAND_SHM_DIR`.

Prebuilt artifacts are planned for Linux x86_64 and Linux aarch64.

## Performance

Measure a host with the built-in benchmark:

```bash
./target/release/arrowlane bench --rows 200000 --repeats 5
```

Report median and spread. Do not treat one run as a baseline. See
[docs/performance.md](docs/performance.md).

## Documentation

- [docs/ai/quickstart.md](docs/ai/quickstart.md): build and first call.
- [docs/ai/api.md](docs/ai/api.md): public calls and return shapes.
- [docs/ai/manifest.json](docs/ai/manifest.json): static capability manifest.
- [llms.txt](llms.txt): short entry point for retrieval tools.
- `arrowlane describe --compact`: live manifest.

## Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md) for the process and [AGENTS.md](AGENTS.md)
for the coding-agent commands.

## Security

Report vulnerabilities privately through the repository Security tab. Do not
open a public issue. See [SECURITY.md](SECURITY.md).

## License

Apache License 2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE).
