#!/bin/bash
# Makes the pictures of the two interfaces that are shown at the first start, with invented accounts.
#
# tools/previews.sh
#
# Run it again when an interface looks different. The pictures are part of the program, so they have few colors.
set -e
cd "$(dirname "$0")/.."
folder=$(mktemp -d)
trap 'rm -rf "$folder"' EXIT
tools/pictures.sh "$folder" 1 previews
python3 - "$folder/previews" <<'END'
import os
import sys

from PIL import Image

for name in ["classic", "modern"]:
    path = os.path.join("assets/interface", f"{name}.png")
    picture = Image.open(os.path.join(sys.argv[1], f"{name}.png"))
    picture.quantize(256, dither=Image.Dither.NONE).save(path, optimize=True)
    print(path, picture.size, os.path.getsize(path), "bytes")
END
