"""Looks into an installer for Windows without starting it.

    python desktop/tests/unpack.py Mytopus_0.1.1_x64-setup.exe [empty folder]
"""

import lzma
import struct
import sys
from pathlib import Path

# So begin the data of NSIS, which made the installer.
SIGN = struct.pack("<I", 0xDEADBEEF) + b"NullsoftInst"


def parts_of(installer):
    """Everything in the installer, one after the other: first its script, then the files."""
    data = Path(installer).read_bytes()
    begin = data.index(SIGN) - 4
    _, script_size, size = struct.unpack_from("<I16xII", data, begin)
    packed = data[begin + 28 : begin + size]
    # One byte about the kind of packing, four about the memory it needs.
    kind, memory = struct.unpack_from("<BI", packed)
    way = {"id": lzma.FILTER_LZMA1, "dict_size": memory, "lc": kind % 9, "lp": kind // 9 % 5, "pb": kind // 45}
    all_of_it = lzma.LZMADecompressor(format=lzma.FORMAT_RAW, filters=[way]).decompress(packed[5:])
    parts, at = [], 0
    while at < len(all_of_it):
        (length,) = struct.unpack_from("<I", all_of_it, at)
        parts.append(all_of_it[at + 4 : at + 4 + length])
        at += 4 + length
    assert at == len(all_of_it) and len(parts[0]) == script_size, "This is not an installer that this can read."
    return parts


def texts_in(script):
    """What the script says, for example names of files. NSIS keeps it as UTF-16."""
    return script.decode("utf-16-le", "replace").replace("\0", "\n")


if __name__ == "__main__":
    found = parts_of(sys.argv[1])
    for number, part in enumerate(found):
        print(f"{number:3} {len(part):10} bytes, begins with {part[:12]!r}")
        if len(sys.argv) > 2:
            Path(sys.argv[2], f"part{number}").write_bytes(part)
