"""Describes a screenshot in text, so a CI log shows whether a real frame was drawn.

Prints the size, the number of distinct colours and a coarse grid of brightness (0 dark to 9 bright), and
fails when the frame is a single colour. Reads the 8-bit RGB PNG files the client writes; standard library only.

Usage: python3 frame_summary.py FRAME.png
"""

import struct
import sys
import zlib

COLUMNS, ROWS = 64, 20


def unfilter(kind, line, above):
    """Undoes the PNG filter `kind` of one scanline of 3-byte pixels, in place."""
    for i in range(len(line)):
        left = line[i - 3] if i >= 3 else 0
        up = above[i]
        corner = above[i - 3] if i >= 3 else 0
        if kind == 1:
            guess = left
        elif kind == 2:
            guess = up
        elif kind == 3:
            guess = (left + up) // 2
        else:
            base = left + up - corner
            guess = min((left, up, corner), key=lambda value: abs(base - value))
        line[i] = (line[i] + guess) & 255


def read_png(path):
    """Width, height and the scanlines of the 8-bit RGB PNG at `path`."""
    with open(path, "rb") as file:
        data = file.read()
    at, packed, width, height = 8, b"", 0, 0
    while at < len(data):
        size, kind = struct.unpack(">I4s", data[at : at + 8])
        body = data[at + 8 : at + 8 + size]
        if kind == b"IHDR":
            width, height, depth, colour, _, _, interlace = struct.unpack(">IIBBBBB", body)
            if (depth, colour, interlace) != (8, 2, 0):
                sys.exit(f"{path}: not a plain 8-bit RGB PNG")
        elif kind == b"IDAT":
            packed += body
        at += size + 12
    raw, stride, lines = zlib.decompress(packed), width * 3, []
    above = bytearray(stride)
    for y in range(height):
        start = y * (stride + 1)
        line = bytearray(raw[start + 1 : start + 1 + stride])
        if raw[start]:
            unfilter(raw[start], line, above)
        lines.append(line)
        above = line
    return width, height, lines


def main():
    width, height, lines = read_png(sys.argv[1])
    colours = {bytes(line[i : i + 3]) for line in lines for i in range(0, len(line), 3)}
    print(f"{width}x{height}, {len(colours)} colours")
    for row in range(ROWS):
        band = lines[row * height // ROWS : (row + 1) * height // ROWS]
        cells = ""
        for column in range(COLUMNS):
            left, right = (edge * width // COLUMNS * 3 for edge in (column, column + 1))
            values = [value for line in band for value in line[left:right]]
            cells += str(sum(values) * 10 // (len(values) * 256))
        print(cells)
    if len(colours) < 2:
        sys.exit("the frame is a single colour")


if __name__ == "__main__":
    main()
