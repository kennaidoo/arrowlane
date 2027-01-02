# Arrowlane specification

This directory is the single source for the Arrowlane wire format and the
canonical fixtures.

- `format.md` is the normative wire format document for format version 1.
- `fixtures/` holds the canonical fixture bytes. See `fixtures/README.md`.

A pull request that changes `spec/format.md` or `spec/fixtures/` must run every
port gate and the conformance matrix (`interop/check_matrix.py`).
