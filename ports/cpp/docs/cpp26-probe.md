# C++26 probe record

Date: 2027-01-02. Host: Omarchy Linux. Toolchains: GCC 16.2.1, Clang 23.1.5, FTLC 0.4.28.

### Scope

Probe only. No C++26 code ships. The C++23 baseline stays in force.

### Matrix

| Probe | GCC 16.2.1 | Clang 23.1.5 |
|---|---|---|
| `<inplace_vector>` push_back | PASS | PASS, libstdc++ deprecation warning |
| `#include <meta>` alone | PASS | PASS |
| Reflection: `std::meta::info` and `^Code::Config` | FAIL: `std::meta::info` not declared | FAIL: no member `meta` in namespace `std` |
| `#embed` of an 11-byte file | PASS | PASS, warning: Clang extension |
| Contracts: `pre` and `contract_assert` | FAIL: link error, `handle_contract_violation` undefined | FAIL: parse error |

GCC 16.2.1 with `-std=c++26` defines `__cplusplus` as `202400L`. Gate on feature-test macros, not on this value.
FTLC 0.4.28 is a C++23 compiler per `docs/ftlc.md`.

### Decision

VERDICT: DEFER

Ship no C++26 code until the standard is published and GCC and Clang support the feature.

Candidate sites when the gate opens:
- `#embed` replaces the generated cost model string in `cmake/costmodel_data.cpp.in` and the Python block in `scripts/ftlc-build.sh`. Dual paths are a cost.
- Reflection replaces the `Code` switch in `src/error.cpp`.
- Contracts replace the 8 assert sites listed in the audit.

### Deferral list

`std::simd`, `std::execution`, `std::inplace_vector`, hazard pointers, RCU, contracts, `std::flat_map` and `std::mdspan` are deferred.
Revisit each item when a concrete use site exists, the standard is published, and all three toolchains support it.
