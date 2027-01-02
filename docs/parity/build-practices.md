# Build practice comparison

Measured 2027-01-02. The standard column is what the monorepo adopts by default; named exceptions live in the plan.

| Practice | Best existing example | Gaps today | Monorepo standard |
|---|---|---|---|
| SHA-pinned actions | cpp: 4/4 in ci.yml and 4/4 in scorecard.yml | arrowlane 22/22 uses unpinned; rust, zig and c23 0 pinned | Pin every uses line by SHA with a version comment |
| Job timeouts | arrowlane ci 4, rust ci 2, zig ci 3, c23 ci 2 | cpp ci has none | Set timeout-minutes from measured runtime with modest headroom: 10 for the three cpp jobs (78 s, 79 s, 69 s) |
| Concurrency cancel | python, rust, zig and c23 ci.yml | cpp ci.yml has none | cancel-in-progress on pull_request only |
| Top-level permissions | every workflow file has permissions | job-level least privilege not audited | contents: read at top; job-level writes only where needed |
| Toolchain pin check | zig scripts/check-zig-pin.sh; rust rust-toolchain.toml; c23 asserts clang-format 23.1.5 | cpp has no compiler pin | Keep each port pin; record runner versions in the job log |
| Vendored zstd with sha256 | cpp and zig tools/fetch-zstd.sh, zstd 1.6.0, sha256 2ba599ae2a257976278e7e71e998433a387bfd18aa7b78678229fd5d84f5e9b8 | c23 uses system libzstd-dev | Native ports verify the pinned sha256; c23 records the distro version |
| Sanitizers | cpp GCC and Clang jobs with AL_SANITIZE=ON; c23 make asan-test | python, rust and zig have none | Keep the two existing sanitizer gates |
| Fuzz | c23 make fuzz and make fuzz-deterministic; zig 10k deterministic; cpp frame_fuzz_test; python tests/test_fuzz.py | rust none found | Keep the four existing fuzz gates |
| Binary size gate | zig 8 MiB gate, binary 1232688 bytes | others none | Keep the zig gate only |
| Lint and format | c23 make lint (clang-format 23.1.5, shellcheck, ruff, yamllint); python ruff and mypy strict; rust fmt and clippy -D warnings; zig zig fmt | cpp has no lint job | Keep each port lint; no clang-format for cpp in this plan |
| Security workflows | python and rust: OSV PR and scheduled; rust codeql.yml; scorecard in all five | c23 and cpp have no OSV workflow; c23 CodeQL state not measured | Root OSV covers all lockfiles; codeql-rust.yml added; scorecard stays root |
| Cross-port conformance | arrowlane interop.yml and interop/check_matrix.py | checks out 4 sibling repos (12 siblings references) | Local paths in the monorepo |
| CI job durations, main push 2027-01-02 | arrowlane: package 7 s, integrations 13 s, test-linux-py3.14 18 s, test-linux-py3.15 20 s, arm64 16 s; cpp: linux 78 s, linux-clang 79 s, linux-arm64 69 s; c23: lint 14 s, build and test 41 s; rust: test-linux 51 s, linux-arm64 19 s; zig: fuzz 16 s, linux-arm64 49 s, test-linux 211 s | n/a | Timeouts derive from these runtimes with headroom; no blanket caps |
| Cache steps | arrowlane uv enable-cache 4 steps; rust Swatinem/rust-cache 2 steps | zig, c23 and cpp have none | No cache step in new port workflows until a cold-cache baseline shows it pays |
