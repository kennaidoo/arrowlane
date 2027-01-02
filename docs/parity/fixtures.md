# Fixture map

Measured 2027-01-02 from the sibling repos at their pinned commits.

## arrowlane-cpp test/fixtures

```text
d488d9d72fa7d619800a90d26e66523dee402dc412200978d4d03ca4d3dad893  test/fixtures/dict_pyarrow.arrows
20a6920d9cf4be276e0b02849ac8608bf26072d5b22b3a16b70797a1090d8c85  test/fixtures/pyarrow_3row_2batch.aln
71ac4f8efc850adea379b7e370854e35c038275562a0f6a7a439233d8fe3e520  test/fixtures/pyarrow_3row.aln
```

## arrowlane-c23 tests/fixtures

```text
e56672e6df134de733acadcc48f913bbba34432f1afae65ae240376c101b4030  tests/fixtures/digests_3.txt
ad5737429db00f445415e43d24790e38fe3b330b5872b55fb7b4490978e43681  tests/fixtures/digests_500.txt
71ac4f8efc850adea379b7e370854e35c038275562a0f6a7a439233d8fe3e520  tests/fixtures/fixture3.ipc
20c69a7fed0dc069ec85f095723b8dfe6a3ac201fda137e95b0f8d5398af9de2  tests/fixtures/float_corpus.txt
978581e0043783e7433fd500f22d02a68ac434be77f8a30f7bed5d0fcf08f1a7  tests/fixtures/golden3.frame
4d0de5db74e8693d12fa14a7ed38f78cc6440232f94adb847c55143d254cc1b8  tests/fixtures/golden3.payload
0024b8cd13d321ddb22799756400195e37846fbfdeb04234cd4bdf805ed67759  tests/fixtures/golden3.schema
7173da8491f229b071998da47de05f5a1fa13657386c7f40e0825b3c221c06a2  tests/fixtures/mutations/484.aln
b446e49c82b776f789a9e6166760d5c1cf3b7c2a673dde6d48fbb21398670eb4  tests/fixtures/mutations/620.aln
56a4535e96f1c909fb6b8987e3034621e3d5f87cf2e1a73f18e8f5ce7c414016  tests/fixtures/mutations/636.aln
f18fd5c8b65f96dc28db345a03feb4763afa9d7505bf230bfa71da8c25e1225d  tests/fixtures/string_corpus.txt
```

## Notes

- 14 files: 3 in cpp and 11 in c23 (including `mutations/` and the `golden3.*` set).
- Shared hash: `71ac4f8efc850adea379b7e370854e35c038275562a0f6a7a439233d8fe3e520` appears on cpp `test/fixtures/pyarrow_3row.aln` and c23 `tests/fixtures/fixture3.ipc`.
- Python has no fixtures directory: `src/arrowlane/fixture.py` builds `fixture_table(rows)` and `interop/check_matrix.py` writes temporary frames.
- Rust and Zig embed fixture data in source (`crates/arrowlane/src/`, `src/fixture_*.zig`).
