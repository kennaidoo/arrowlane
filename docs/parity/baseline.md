# Five-repo baseline

Measured 2027-01-02 before consolidation. arrowlane main advanced to a71994e with PR 12 (pyarrow 26.0.1 and the local audit gate alignment) before this branch.

| Repo | Branch | HEAD | Version | Tags | Gate |
|---|---|---|---|---|---|
| arrowlane | main | 841f6c2 | 0.4.1 | v0.2.0 to v0.4.1 | bash scripts/gate.sh |
| arrowlane-cpp | main | 0c6fe92 | 0.1.0 | v0.1.0 | cmake, ctest, FTLC |
| arrowlane-c23 | security-baseline, tree equals origin/main 2bef65e | 6e21e61 | 0.4.0 | none | bash scripts/gate.sh |
| arrowlane-rust | main | 36f4257 | 0.3.0 | none | cargo fmt, clippy, test, build --release |
| arrowlane-zig | main | 73eaec8 | 0.3.1 | v0.3.1 | bash scripts/gate.sh |
