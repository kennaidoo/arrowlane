# FTLC build

[FTLC](https://rysana.com/ftlc) is a C23 and C++23 compiler with its own
runtime. This is the Linux build we use. CMake stays for the C ABI shared
library, the sanitizers and CI.

## Run

```bash
bash scripts/ftlc-build.sh
```

The script uses `$HOME/.ftlc/bin/ftlc` or `$FTLC`. It writes to `build-ftlc/`.
It generates `costmodel_data.cpp`, builds the CLI, builds the 23 test binaries
including `cabi_test` (from `test/cabi_test.cpp` and `src/cabi.cpp`), runs
them, then runs the CLI checks: `describe`, the `docs/ai/manifest.json`
compare, and a short `bench`. It does not build the C ABI shared library:
FTLC writes static executables only.

## Measured results

Host: x86-64 Linux, GCC 16.2.1, FTLC 0.4.28. Date: 2026-12-31. One cold run,
wall clock, no cache. The GCC column uses the default CMake generator and
`-j 8`; the FTLC column is the whole script: build, tests and CLI checks.

| Item | GCC 16.2.1 | FTLC 0.4.28 |
|---|---|---|
| Configure and build the CLI | 17.6 s | 0.28 s |
| CLI and the 23 test binaries | 23.0 s, 3521 checks | 5.5 s, 3518 checks |
| CLI binary | 1,725,928 bytes | 1,072,192 bytes |

`ctest` on the GCC build reports 26 tests passed, 0 failed: the 23 binaries and
the three CLI checks. The three-check difference between the columns is
`column_typed_views`: libstdc++ defines `__cpp_lib_start_lifetime_as` (202207)
and FTLC's library does not, so GCC runs 4 checks there and FTLC runs 1.

The GCC test build failed on 2026-12-28 with `-Werror=array-bounds` at
`test/frame_test.cpp:82`. It was fixed on 2026-12-31; the test now checks that
the payload is not empty and indexes its last byte instead of calling `back()`.

## Limits

- No shared library: the C ABI shared library (`libarrowlane_capi.so`) stays on
  CMake. `cabi_test` builds here because it compiles `src/cabi.cpp` directly.
- No AddressSanitizer: `AL_SANITIZE` stays on CMake.
- No prebuilt libraries: the vendored zstd is compiled on every command line.
- `std::unordered_map` iteration and seeded distributions differ from libstdc++.
- `-fstack-protector` and `-D_FORTIFY_SOURCE` have no effect.
