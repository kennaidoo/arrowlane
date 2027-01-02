# Arrowlane frame format, version 1

A frame is a fixed 38 byte prefix, a canonical JSON header, and an opaque
payload. A reader must validate the prefix before it trusts or allocates for the
payload. The payload means nothing without its lane.

## Prefix

| Offset | Bytes | Field |
|---:|---:|---|
| 0 | 4 | magic `ALN1` |
| 4 | 1 | format version, 1 |
| 5 | 1 | lane id |
| 6 | 2 | flags |
| 8 | 8 | payload length |
| 16 | 8 | uncompressed length |
| 24 | 8 | row count |
| 32 | 4 | CRC32 of the payload |
| 36 | 2 | header length |

The prefix is little endian. The CRC covers the payload only. It detects
truncation and bit flips. It is not a MAC.

## Lanes

| Lane | Id | Media type |
|---|---:|---|
| `json` | 1 | `application/x-ndjson` |
| `ipc` | 2 | `application/vnd.apache.arrow.stream` |
| `ipc-zstd` | 3 | `application/vnd.apache.arrow.stream` |
| `shm` | 4 | `application/vnd.arrowlane.shm` |

`transit` never chooses `shm` without a token.

## Header

The header is UTF-8 JSON with sorted keys and no spaces between tokens. Every
header carries `schema` (base64 Arrow schema), `ncols` and `producer`. A lane
may add `codec`, `media_type`, `segment` and `zstd_level`. A chunked frame adds
`chunk` with `id`, `index` and `last`.

## JSON lane

The payload is NDJSON: one JSON object per row, with no trailing newline.

- A null value is `null`.
- A date is `{"$":"date","v":"2026-01-01"}`.
- A decimal is `{"$":"dec","v":"12.34"}`.
- A timestamp is `{"$":"ts","v":"2026-10-28T12:00:00+00:00"}`.
- A binary value is `{"$":"bin","v":"AAEC"}`.
- A float uses the shortest representation that round trips to the same
  binary64 value.

The schema in the header tells the reader how to revive the tagged values.

## Chunked frames

A chunk stream is a concatenation of complete frames.

- The `chunk` object is the first header key.
- The chunk id is 32 lowercase hex characters and the same for every chunk in
  the stream.
- Chunk indexes start at 0 and have no gaps.
- Exactly one chunk has `"last":true`; no chunk follows it.
- One lane serves the whole stream.
- A chunk payload over the payload limit is split in half. A single row that
  does not fit is an error.

## Limits

| Limit | Bytes |
|---|---:|
| header | 65535 |
| payload | 536870912 |
| uncompressed | 1073741824 |
| segment | 536870912 |

A stream may carry at most 1000000 chunks.

## Readers and equality

A reader must accept a frame from any producer when the reader supports its
lane. A reader compares the header schema by parsed fields: names, types,
nullability and metadata. The base64 text and the FlatBuffer layout of the
schema differ between producers and are not part of the contract.

Byte identity covers the 38 byte prefix fields and the CRC32 algorithm.
It does not cover the whole frame. Payload bytes, payload length and the header
producer string are lane and producer specific.
