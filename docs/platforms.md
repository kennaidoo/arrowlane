# Platforms

arrowlane requires Python 3.14 or newer. Linux x86_64 and Linux aarch64 are
supported. The `shm` lane uses POSIX shared memory on Linux.

### Support matrix

| Host | Architecture | Python | Notes |
|---|---|---|---|
| Linux | x86_64 | Supported | Full `shm` lane |
| Linux | aarch64 | Supported | PyArrow `manylinux_2_28_aarch64` or `musllinux_1_2_aarch64` |

Python support follows the PyArrow wheel matrix. Linux runs the full suite with
coverage and the benchmark gate.

### Lanes by platform

| Lane | Linux | Notes |
|---|---|---|
| `json` | yes | Portable |
| `ipc` | yes | Portable |
| `ipc-zstd` | yes | `compression.zstd`, Python 3.14 or newer |
| `shm` | yes | POSIX shared memory in `/dev/shm` |

### Linux

`/dev/shm` is used by default. The lane is ready when the directory exists and
is writable.

Python 3.15 on glibc Linux needs glibc 2.39 or newer. The CPython 3.15
`orjson` wheels are manylinux 2.39. Debian bookworm has glibc 2.36 and must
use Debian trixie or newer, or build `orjson` from source. Python 3.14 has
older manylinux wheels and does not have this floor.

### Architectures

The package depends on pyarrow wheels. Pyarrow publishes wheels for x86_64
Linux and aarch64 Linux. Other architectures work only when pyarrow publishes
a compatible wheel for them.

### How to check the live platform

Run `arrowlane describe --indent 0` and `python -c "from arrowlane.lanes import available_names; print(available_names())"`.

`describe()` lists every registered lane and its requirement. `available_names()`
lists the lanes that this host can serve now.
