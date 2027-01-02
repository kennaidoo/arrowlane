# C++ capability row

| Capability | Value | Evidence command |
|---|---|---|
| Build entry | CMakeLists.txt, CMake build | `ls CMakeLists.txt` |
| Lanes | json, ipc, ipc-zstd, shm | `ls src/lanes.cpp` |
| CLI verbs | select, describe, bench, pack, unpack | `grep -n 'strcmp(argv[1]' src/main.cpp` |
| Schema families | general Arrow schema flatbuffer | `ls include/arrowlane/schema.hpp` |
| Decimal | decimal128 in src/decimal.cpp | `ls src/decimal.cpp` |
| Dictionary policy | dictionary test | `ls test/dictionary_test.cpp` |
| Digest | include/arrowlane/digest.hpp | `ls include/arrowlane/digest.hpp` |
| Cost model | src/costmodel.json | `ls src/costmodel.json` |
| Error codes | enum class Code in error.hpp | `grep -n 'enum class Code' include/arrowlane/error.hpp` |
| Fuzz | test/frame_fuzz_test.cpp | `ls test/frame_fuzz_test.cpp` |
| C ABI | include/arrowlane/cabi.h | `ls include/arrowlane/cabi.h` |
| Docs manifest | docs/ai/manifest.json | `ls docs/ai/manifest.json` |
| Tests | 23 test cpp files | `ls test/*_test.cpp` |
| Gate | ctest GCC, ctest Clang, FTLC | `ls scripts/ftlc-build.sh` |
