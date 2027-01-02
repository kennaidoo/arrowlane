# Python capability row

| Capability | Value | Evidence command |
|---|---|---|
| Build entry | pyproject.toml, hatchling backend | `grep -n '^build-backend' pyproject.toml` |
| Lanes | json, ipc, ipc-zstd, shm | `grep -n 'def available_names' src/arrowlane/lanes/base.py` |
| CLI verbs | select, describe, pack, unpack | `grep -n 'add_parser' src/arrowlane/cli.py` |
| Schema families | Arrow schema via pyarrow tables | `grep -n 'import pyarrow' src/arrowlane/table.py` |
| Decimal | decimal128 in the JSON lane and fixture values | `grep -n 'from decimal import Decimal' src/arrowlane/fixture.py` |
| Dictionary policy | check_dictionary_policy in the IPC lane | `grep -n 'def check_dictionary_policy' src/arrowlane/lanes/ipc_lane.py` |
| Digest | schema_digest in src/arrowlane/table.py | `grep -n 'def schema_digest' src/arrowlane/table.py` |
| Cost model | src/arrowlane/costmodel.json | `ls src/arrowlane/costmodel.json` |
| Error codes | errors.py | `ls src/arrowlane/errors.py` |
| Fuzz | tests/test_fuzz.py | `ls tests/test_fuzz.py` |
| C ABI | none | `ls src/arrowlane` |
| Docs manifest | docs/ai/manifest.json | `ls docs/ai/manifest.json` |
| Tests | 26 test files | `ls tests/test_*.py` |
| Gate | bash scripts/gate.sh | `ls scripts/gate.sh` |
