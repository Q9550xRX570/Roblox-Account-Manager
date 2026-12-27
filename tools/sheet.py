"""Puts several pictures into one, to look at them together.

python3 tools/sheet.py <output> <columns> <picture>...
"""

import sys

from PIL import Image

GAP = 10


def main():
    output, columns = sys.argv[1], int(sys.argv[2])
    pictures = [Image.open(path).convert("RGB") for path in sys.argv[3:]]
    width = max(picture.width for picture in pictures) + GAP
    height = max(picture.height for picture in pictures) + GAP
    rows = -(-len(pictures) // columns)
    sheet = Image.new("RGB", (columns * width, rows * height), (90, 0, 90))
    for index, picture in enumerate(pictures):
        sheet.paste(picture, (index % columns * width, index // columns * height))
    sheet.save(output)


main()
