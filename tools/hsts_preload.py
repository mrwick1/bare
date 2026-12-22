#!/usr/bin/env python3
"""Make crates/net/src/hsts_preload.bin from Chromium's HSTS preload list (design-safety.md, part 1).

Usage: tools/hsts_preload.py transport_security_state_static.json crates/net/src/hsts_preload.bin

The JSON file is net/http/transport_security_state_static.json of Chromium (BSD licence). Only `force-https` entries are kept.

Format (little endian):
  b"barehp01", u32 entries, u32 blocks, u32 offset of each block (from the start of the data), then the data.
  The key of a name is its labels in reverse order: "www.example.com" is "com.example.www". Keys are sorted.
  Each block holds up to 32 entries. The first entry: u8 length, the key, u8 flags. The next ones: u8 bytes shared with the
  key before, u8 length of the rest, the rest, u8 flags. Flags: 1 = include subdomains.
"""
import json
import re
import struct
import sys

BLOCK = 32


def main(src, dst):
    text = re.sub(r"^\s*//.*$", "", open(src, encoding="utf-8").read(), flags=re.M)
    entries = json.loads(text)["entries"]
    keys = {}
    for e in entries:
        if e.get("mode") != "force-https":
            continue
        name = e["name"].lower().rstrip(".")
        key = ".".join(reversed(name.split("."))).encode()
        assert len(key) < 256, name
        keys[key] = 1 if e.get("include_subdomains") else 0
    order = sorted(keys)
    offsets, data = [], bytearray()
    for i, key in enumerate(order):
        if i % BLOCK == 0:
            offsets.append(len(data))
            data += bytes([len(key)]) + key
        else:
            prev = order[i - 1]
            shared = 0
            while shared < min(len(prev), len(key), 255) and prev[shared] == key[shared]:
                shared += 1
            data += bytes([shared, len(key) - shared]) + key[shared:]
        data.append(keys[key])
    out = b"barehp01" + struct.pack("<II", len(order), len(offsets)) + b"".join(struct.pack("<I", o) for o in offsets) + bytes(data)
    open(dst, "wb").write(out)
    print(f"{len(order)} entries, {len(offsets)} blocks, {len(out)} bytes")


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2])
