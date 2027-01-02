# FTLC build

[FTLC](https://rysana.com/ftlc) is a C23 and C++23 compiler with its own
runtime. This repository carries an optional build path for it. GCC stays the
default compiler.

## Run

```bash
make ftlc
```

`make ftlc` runs `scripts/ftlc-build.sh`. The script uses
`$HOME/.ftlc/bin/ftlc` or `$FTLC`. It downloads the zstd 1.6.0 sources into
`build/ftlc/` and checks the pinned SHA-256. FTLC links no prebuilt library, so
every command line compiles those sources.

## Measured results

Host: x86-64 Linux, GCC 16.2.1, FTLC 0.4.28. Date: 2026-12-28. One cold run,
wall clock, no cache.

| Item | GCC 16.2.1 | FTLC 0.4.28 |
|---|---|---|
| CLI build | 0.53 s (`make -j8 OPT=-O3`) | 0.15 s |
| CLI binary | 125,616 bytes | 700,032 bytes |
| Test suite | build fails: `-Werror=maybe-uninitialized` at `tests/test_properties.c:55` | 69 tests, `RESULT: PASS checks=40177 failures=0` |
| `shm-roundtrip --rows 500` | not run | `RESULT: PASS shm rows=500` |

The GCC test build failure is pre-existing and unrelated to FTLC.

## Limits

- No shared libraries and no prebuilt libraries: `-lzstd` is compiled from source.
- No AddressSanitizer and no libFuzzer: `make asan-test` and `make fuzz` stay GCC
  and Clang only.
- No linker `--wrap`: `make alloc-test` stays GCC only.
- `-fstack-protector`, `-D_FORTIFY_SOURCE` and PIE have no effect. FTLC uses its
  own hardening.
- `rand()` differs from glibc.
- The CLI binary is larger than the GCC binary for this project.
