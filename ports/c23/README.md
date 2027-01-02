# arrowlane-c23

A standalone ISO C23 implementation of the Arrowlane wire format, version 1,
for Linux. The library is the whole runtime: there is no C++ or Python in the
shipped path.

## Scope

- Four lanes: `json`, `ipc`, `ipc-zstd` and `shm` (POSIX shared memory).
- Eight column types: `int64`, `float64`, `bool`, `utf8`, `binary`, `date32`,
  `decimal128` and `timestamp[us, UTC]`.
- Linux only.
- Format version 1.

## Non-goals

- Windows and macOS.
- A C++ or Python runtime dependency.
- Arrow types outside the eight above.
- Chunked shared memory. `aln_chunks_pack` returns `ALN_ERR_UNSUPPORTED` for
  the `shm` lane.
- A cost model that travels with the data. The selector uses the compiled
  model; the measurements are host specific.

## Build and test

```bash
make
make test
make gate
make conformance-check
make coverage
```

`make test` runs the unit, property and deterministic fuzz tests. `make gate`
runs the full proof: clean build, unit tests, ASan and UBSan, deterministic
fuzz, the CLI test, the shared memory round trip, allocation failure injection,
the performance gate and the conformance report.

`make conformance-check` regenerates the conformance report into `build/` and compares it
with `docs/conformance.md`. It prints `RESULT: SKIP` with a reason when a required tool is
missing, or the recorded report came from another host. `make coverage` rebuilds with gcov, runs the suite, and prints one aggregate
line; it fails below 70 percent and it discards the current build.

### FTLC build (experimental)

FTLC 0.4.28 builds the CLI and passes the test suite. It is optional; GCC stays
the default.

```bash
make ftlc
```

The script builds into `build/ftlc/` and runs the tests. It needs `ftlc` in
`$HOME/.ftlc/bin` or set `FTLC`. See `docs/ftlc.md` for the measured results and
limits.

## Install

```bash
make lib
make install DESTDIR=/tmp/stage PREFIX=/usr
```

Installs `libaln.a`, `include/aln.h`, the `aln` binary and a pkg-config file
named `arrowlane-c23`. Link with `-laln -lzstd -pthread`.

## Environment

| Variable | Default | Effect |
|---|---|---|
| `ARROWLANE_SHM_DIR` | `/dev/shm` | Directory the `shm` lane creates its segments in. It must already exist. |

## Known limits

The `shm` lane writes under `ARROWLANE_SHM_DIR` and does not create that
directory. A default container mounts `/dev/shm` with 64 MiB, measured, so a
large run there fails once the segment exceeds it. The declared caps are 512 MiB
payload and 1 GiB uncompressed.

## Measured facts

| Fact | Value |
|---|---|
| Golden 3 row frame | 1,372 bytes |
| Golden JSON payload | 606 bytes |
| Golden payload CRC32 | `0xCA8AB4F0` |
| Selector parity cases | 388 |
| `make test` checks | 40,177 |
| Golden payload SHA-256 | `4d0de5db74e8693d12fa14a7ed38f78cc6440232f94adb847c55143d254cc1b8` |

The IPC schema message is schema-equal to pyarrow, not byte-identical. The C
builder emits 496 bytes; the pyarrow golden is 480 bytes. `check_schema.py`
compares the decoded schema, and pyarrow reads the C message. The difference is
the flatbuffer layout, not the schema fields.

Two version strings appear in this project and they mean different things.
`aln --version` prints `arrowlane-c23 0.1.0`, which is the version of this CLI.
The wire header carries `arrowlane/0.4.0` as its producer string, which names the
format version the writer targets, not this implementation. They are allowed to
differ and no check compares them.

## Layout

- `include/aln.h`: the public header.
- `src/`: the library.
- `tests/`: the test runner, property tests and fuzz regression.
- `tools/`: the CBMC harness.
- `docs/`: conformance, formal and FTLC notes, and ADR decisions. The frame
  format is [spec/format.md](../../spec/format.md).

## License

Apache License 2.0. See `LICENSE` and `NOTICE`.

`NOTICE` records reused/adapted files and keeps required third-party license text.

## Contributing

Build, test and code rules are in `CONTRIBUTING.md`. Report a vulnerability
through the private route in `SECURITY.md`, not in a public issue.
