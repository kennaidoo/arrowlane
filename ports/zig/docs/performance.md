# Performance

The `bench` command measures the Zig side on the canonical eight-column fixture,
200,000 rows and five repeats:

```bash
zig build -Doptimize=ReleaseSafe
./zig-out/bin/arrowlane-zig bench --rows 200000 --repeats 5
```

It prints `lane wire_bytes enc_ms dec_ms` for `json`, `ipc` and `ipc-zstd`.
Report median and spread per lane. JSON is the strongest lane. IPC and
`ipc-zstd` are correct but not performance tuned. Do not describe the IPC lanes
as parity or as a speed win.
