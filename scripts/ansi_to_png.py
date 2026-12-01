"""Turn a file written by `--ansi` back into a PNG, or compare it with one.

This is a check that the terminal output really describes the same picture
as `--snapshot`: it plays the escape codes onto a pretend screen and reads
the two colours of every cell back as two pixels.

Usage:
    python scripts/ansi_to_png.py frame.txt out.png
    python scripts/ansi_to_png.py frame.txt --compare snapshot.png

Needs Pillow (`pip install pillow`).
"""
import re
import sys

from PIL import Image

HALF_BLOCK = "▀"
ESCAPE = re.compile("\x1b\\[([?0-9;]*)([A-Za-z])")


def play(text):
    """Return {(row, col): (top_rgb, bottom_rgb)} after printing `text`."""
    cells = {}
    row = col = 0
    text_colour = background = None
    i = 0
    while i < len(text):
        if text[i] == HALF_BLOCK:
            cells[(row, col)] = (text_colour, background)
            col += 1
            i += 1
            continue
        m = ESCAPE.match(text, i)
        if not m:
            raise SystemExit(f"unexpected character {text[i]!r} at offset {i}")
        numbers = [int(n) for n in m.group(1).lstrip("?").split(";") if n]
        command = m.group(2)
        if command == "H":
            row, col = numbers[0] - 1, numbers[1] - 1
        elif command == "C":
            col += numbers[0]
        elif command == "m" and numbers[:2] == [38, 2]:
            text_colour = tuple(numbers[2:5])
        elif command == "m" and numbers[:2] == [48, 2]:
            background = tuple(numbers[2:5])
        elif command == "m" and numbers == [0]:
            text_colour = background = None
        elif command in "hl" and numbers == [2026]:
            pass
        else:
            raise SystemExit(f"unexpected escape code {m.group(0)!r}")
        i = m.end()
    return cells


def to_image(cells):
    rows = max(r for r, _ in cells) + 1
    cols = max(c for _, c in cells) + 1
    if len(cells) != rows * cols:
        raise SystemExit(f"only {len(cells)} of {rows * cols} cells were drawn")
    image = Image.new("RGB", (cols, rows * 2))
    for (r, c), (top, bottom) in cells.items():
        image.putpixel((c, r * 2), top)
        image.putpixel((c, r * 2 + 1), bottom)
    return image


def main():
    if len(sys.argv) not in (3, 4):
        raise SystemExit(__doc__)
    with open(sys.argv[1], encoding="utf-8", newline="") as f:
        image = to_image(play(f.read()))
    if sys.argv[2] == "--compare":
        other = Image.open(sys.argv[3]).convert("RGB")
        if other.size != image.size:
            raise SystemExit(f"DIFFERENT: sizes {image.size} and {other.size}")
        differing = sum(a != b for a, b in zip(image.getdata(), other.getdata()))
        if differing:
            raise SystemExit(f"DIFFERENT: {differing} pixels differ")
        print(f"identical: {image.size[0]}x{image.size[1]} pixels")
    else:
        image.save(sys.argv[2])
        print(f"{sys.argv[2]}: {image.size[0]}x{image.size[1]} pixels")


if __name__ == "__main__":
    main()
