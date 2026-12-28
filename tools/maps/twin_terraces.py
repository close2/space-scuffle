#!/usr/bin/env python3
"""Writes assets/maps/twin_terraces.scmap.ron: the northern half of Default Arena, twice.

Default Arena's northern start stands on the high ground and wins most even matches. Here both
players have that half: a terrace with the field of minerals and gas, a chasm below it and one ramp
over the chasm. The second terrace is the first one turned by half a turn about the map's middle.

    python3 tools/maps/twin_terraces.py map       # the map
    rm assets/maps/twin_terraces.decor.ron        # its entries are locked: a scatter keeps them
    cargo run --release -p asset_baker -- scatter-decor \\
        --map assets/maps/twin_terraces.scmap.ron --seed 1 --rules default
    python3 tools/maps/twin_terraces.py decor     # turns the scatter's southern half onto the north

Everything below is drawn for player slot 1, in the north, and copied by the turn. Cells are (x, y)
with x to the east and y to the north; a file's row 0 is the northern edge.

Each ramp lies on the straight line between the two starts, which runs through the map's middle, and
nothing stands there: there is one shortest way between the starts and it is its own turned image.
An obstacle in the middle would have two ways round it, equally long. Route finding settles such a
tie by a direction of the map, both armies take the same side, and one player wins the even fights.
"""

import sys
from pathlib import Path

from sunken_quarry import decor_text, patches

SIZE = 64
MAPS = Path(__file__).resolve().parents[2] / "assets/maps"
MAP = MAPS / "twin_terraces.scmap.ron"
DECOR = MAPS / "twin_terraces.decor.ron"

# The south-western cell of the start's 5 x 5 cells.
START = (41, 52)
# A mineral node covers two cells and is named by the western one, a gas node 3 x 3 and is named by
# the middle one. Unlike in Default Arena both gas nodes are beside the town hall.
NODES = [("Mineral", (x, 60)) for x in (39, 42, 45, 48)]
NODES += [("Mineral", (x, 61)) for x in (40, 43, 46, 49)]
NODES += [("Gas", (50, 56)), ("Gas", (36, 56))]
WATCHTOWER = (41, 31)
# (west, south, width, height). The ramp's cells have the lower level.
RAMP = (33, 38, 6, 4)
# Tall grass that hides what stands in it.
GRASS = (46, 31, 4, 3)
# First row of the terrace; the chasm, as deep as the ramp is long, lies below it.
TERRACE = 42


def turned(x, y, width=1, height=1):
    """The south-western cell of the area that half a turn makes of this one."""
    return SIZE - x - width, SIZE - y - height


def within(x, y, area, margin=0):
    """Whether a cell is in the (west, south, width, height) area, or in the rows by its ends."""
    west, south, width, height = area
    return west <= x < west + width and south - margin <= y < south + height + margin


def cell(x, y):
    """[level, terrain, ramp, flags] of a cell in the northern half."""
    if within(x, y, RAMP):
        return [1, "M", "N", 2]
    # Nothing may be built by the ramp's ends, so that no base walls itself in.
    flags = 2 if within(x, y, RAMP, 3) else 3
    if y >= TERRACE:
        paved = patches(x, y) > 0.7 or within(x, y, RAMP, 3)
        return [2, "M" if paved else "G", ".", flags]
    if y >= RAMP[1]:
        return [0, "A", ".", 0]
    if within(x, y, GRASS):
        return [1, "G", ".", flags | 4]
    paved = patches(x, y) + patches(*turned(x, y)) > 1.0
    return [1, "M" if paved else "D", ".", flags]


def build():
    grid = {}
    for y in range(SIZE // 2, SIZE):
        for x in range(SIZE):
            grid[x, y] = cell(x, y)
            level, terrain, ramp, flags = grid[x, y]
            grid[turned(x, y)] = [level, terrain, "S" if ramp == "N" else ramp, flags]
    return grid


def nodes():
    """Slot 0's nodes, then those of slot 1 in the same order."""
    width = {"Mineral": 2, "Gas": 1}
    return [(kind, turned(x, y, width[kind])) for kind, (x, y) in NODES] + NODES


def entry(ident, *fields):
    """The lines of one entry of a list."""
    return ["        (", f"            id: ({ident}),"] + [f"            {f}," for f in fields] + ["        ),"]


def map_text():
    grid = build()
    out = [
        "(",
        "    format_version: 1,",
        "    metadata: (",
        '        title: "Twin Terraces",',
        '        author: "Space Scuffle Team",',
        '        description: "Two equal terraces, each with one ramp, above a narrow valley with two watchtowers.",',
        '        theme: "orbital_foundry",',
        "    ),",
        f"    width: {SIZE},",
        f"    height: {SIZE},",
    ]
    for index, layer in enumerate(("levels", "terrain", "ramps", "flags")):
        out.append(f"    {layer}: [")
        for y in reversed(range(SIZE)):
            row = "".join(str(grid[x, y][index]) for x in range(SIZE))
            out.append(f'        "{row}",')
        out.append("    ],")
    amount = {"Mineral": 1500, "Gas": 2500}
    ident = 0
    out.append("    resources: [")
    for kind, at in nodes():
        ident += 1
        out += entry(ident, f"kind: {kind}", f"cell: {at}", f"amount: {amount[kind]}")
    out += ["    ],", "    watchtowers: ["]
    for at in (turned(*WATCHTOWER), WATCHTOWER):
        ident += 1
        out += entry(ident, f"cell: {at}", "capture_radius_tenths: 30", "reveal_radius_tenths: 120")
    out += ["    ],", "    start_locations: ["]
    for slot, at in enumerate((turned(*START, 5, 5), START)):
        ident += 1
        out += entry(ident, f"player_slot: {slot}", f"cell: {at}", "footprint: (5, 5)")
    return "\n".join(out + ["    ],", ")"])


def main():
    what = sys.argv[1] if len(sys.argv) == 2 else ""
    if what == "map":
        MAP.write_text(map_text(), encoding="utf-8")
    elif what == "decor":
        text = decor_text(DECOR.read_text(encoding="utf-8"), SIZE, nodes())
        DECOR.write_text(text, encoding="utf-8")
    else:
        raise SystemExit(__doc__)


if __name__ == "__main__":
    main()
