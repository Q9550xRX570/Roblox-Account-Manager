"""Compares two folders with pictures, for example from before and after a change.

python3 tools/compare.py <before> <after>
"""

import os
import sys

from PIL import Image, ImageChops


def pictures(folder):
    found = set()
    for place, _, names in os.walk(folder):
        found.update(os.path.relpath(os.path.join(place, name), folder) for name in names if name.endswith(".png"))
    # The avatars of the accounts in the data folders.
    return {name for name in found if "avatar_cache" not in name}


def main():
    before, after = sys.argv[1:3]
    old, new = pictures(before), pictures(after)
    for name in sorted(old ^ new):
        print("only", "before" if name in old else "after", name)
    for name in sorted(old & new):
        a, b = (Image.open(os.path.join(folder, name)).convert("RGB") for folder in (before, after))
        if a.size != b.size:
            print("size", name, a.size, b.size)
        elif area := ImageChops.difference(a, b).getbbox():
            print("differs", name, area)
    print(len(old & new), "compared")


main()
