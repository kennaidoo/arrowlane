# Performance

Measure a host with the built-in benchmark. It uses the canonical eight-column
fixture, 200,000 rows and five repeats:

```bash
cargo build --release
./target/release/arrowlane bench --rows 200000 --repeats 5
```

Report median and spread per lane. Do not treat one run as a baseline. The
`json` lane encodes bytes straight from the Arrow buffers. The `ipc` and
`ipc-zstd` decode paths copy the payload into the Arrow reader. The `shm` lane
needs a POSIX platform.
