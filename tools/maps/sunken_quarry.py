#!/usr/bin/env python3
"""Writes assets/maps/sunken_quarry.scmap.ron and its decoration sidecar.

The map is point-symmetric: turning it by half a turn about its middle gives the same map with the
two players swapped. Everything below is therefore drawn for player slot 0, in the south-west, and
copied by the turn, so the two sides cannot drift apart when the map is edited.

    python3 tools/maps/sunken_quarry.py map       # the map
    rm assets/maps/sunken_quarry.decor.ron        # its entries are locked: a scatter keeps them
    cargo run --release -p asset_baker -- scatter-decor \\
        --map assets/maps/sunken_quarry.scmap.ron --seed 7 --rules default
    python3 tools/maps/sunken_quarry.py decor     # turns the scatter's southern half onto the north
    python3 tools/maps/sunken_quarry.py show      # prints the map as text, north up

Cells are (x, y) with x to the east and y to the north; a file's row 0 is the northern edge.

Two terraces step down into a pit: the main (level 2), the natural expansion below its only ramp
(level 1), and the pit floor (level 0). The natural is entered by a ramp from the pit and by a pass
from the corner field to its north; the corner field has a ramp of its own. A fourth field lies on
the pit floor below the main's cliff, on the other side from the natural. Two mesas, each the other's
turned image, and two chasms split the pit into lanes. The widest runs through the middle.

Nothing may stand on the middle itself. The ways round an obstacle there are each other's turned
images and equally long; route finding settles such a tie by a direction of the map, both armies
take the same side of the obstacle, and one player wins nearly every even fight.
"""

import re
import sys
from pathlib import Path

SIZE = 96
ROOT = Path(__file__).resolve().parents[2]
MAP = ROOT / "assets/maps/sunken_quarry.scmap.ron"
DECOR = ROOT / "assets/maps/sunken_quarry.decor.ron"

# Nodes round a town hall's middle cell with the minerals to the west. A mineral node covers two
# cells and is named by the western one, a gas node 3 x 3 and is named by the middle one. Every node
# keeps the three cells to a 5 x 5 hall that the placement rules demand, and no more.
MINERALS_WEST = [(-4, 6), (-6, 5), (-7, 3), (-8, 2), (-7, 0), (-8, -1), (-7, -3), (-6, -5)]
GAS_WEST = [(1, -7), (2, 7)]
# The same with the minerals to the south.
MINERALS_SOUTH = [(-8, -3), (-7, -5), (-5, -6), (-3, -7), (-1, -6), (1, -7), (3, -6), (5, -6)]
GAS_SOUTH = [(-7, 2), (7, -1)]

START = (14, 13)
NATURAL = (11, 46)
CORNER = (13, 80)
PIT = (46, 9)

# Ramps as (west, south, width, height, direction of ascent); a ramp's cells have the lower level.
RAMPS = [
    (16, 30, 6, 4, "S"),  # natural up to the main
    (30, 43, 4, 8, "W"),  # pit up to the natural
    (35, 74, 4, 8, "W"),  # pit up to the corner field
    (42, 38, 4, 4, "E"),  # pit up to the mesa on the natural's side of the middle
]
# Cells round a ramp's two ends where nothing may be built, so that no base walls itself in.
RAMP_APRON = 3

WATCHTOWER = (43, 23)
# Tall grass that hides what stands in it, where trees grow: (west, south, width, height).
GRASS = [
    (36, 34, 3, 3),  # beside the natural's ramp
    (23, 66, 4, 2),  # in the pass to the corner field
    (0, 0, 3, 3),  # behind the mineral lines, at the edge of the map
    (0, 24, 2, 4),
    (0, 55, 3, 4),
    (0, 92, 5, 4),
    (31, 90, 3, 3),
    (54, 0, 4, 2),
]
# Side of the squares over which the ground's look changes, in cells.
PATCH = 7


def turned(x, y, width=1, height=1):
    """The south-western cell of the area that half a turn makes of this one."""
    return SIZE - x - width, SIZE - y - height


def in_main(x, y):
    return (x < 34 or x + abs(y - 17) < 38) and y < 30 and x + y < 56


def in_natural(x, y):
    edge = 30 if 41 <= y < 53 else max(30, 34 - abs(y - 37), 33 - abs(y - 57))
    return x < edge and 30 <= y < 64 and x - y < -4


def in_corner(x, y):
    edge = 35 if 72 <= y < 84 else max(35, 38 - abs(y - 68), 38 - abs(y - 87))
    return x < edge and y >= 60 and x + y < 122 and x - y < -31


def in_mesa(x, y):
    corners = min(x - 46, 56 - x) + min(y - 37, 42 - y)
    return 46 <= x < 57 and 37 <= y < 43 and corners >= 1


def in_chasm(x, y):
    south = abs(2 * x - 91) + 2 * abs(2 * y - 57) < 20
    wall = x < 19 and 60 <= y < 64 and x + y < 81
    return south or wall


def patches(x, y):
    """A smooth pattern between 0 and 1, by which the ground changes from one look to another."""

    def corner(i, j):
        mixed = (i * 374761393 + j * 668265263 + 1274126177) & 0xFFFFFFFF
        mixed = ((mixed ^ (mixed >> 13)) * 1103515245) & 0xFFFFFFFF
        return ((mixed ^ (mixed >> 16)) & 1023) / 1023

    (i, u), (j, v) = divmod(x, PATCH), divmod(y, PATCH)
    u, v = ((t / PATCH) ** 2 * (3 - 2 * t / PATCH) for t in (u, v))
    south = corner(i, j) * (1 - u) + corner(i + 1, j) * u
    north = corner(i, j + 1) * (1 - u) + corner(i + 1, j + 1) * u
    return south * (1 - v) + north * v


def meadow(x, y, middle, radius):
    """Whether the ragged meadow about `middle`, some `radius` cells wide, covers a cell."""
    far = ((x - middle[0]) ** 2 + (y - middle[1]) ** 2) ** 0.5
    return far < radius * (0.45 + patches(x, y))


def cell(x, y):
    """(level, terrain, flags) of a cell on slot 0's side, or None on the pit floor."""
    if in_chasm(x, y):
        return 0, "A", 0
    if in_main(x, y):
        edge = min(34 - x, 30 - y, 56 - x - y)
        look = "D" if patches(x, y) * 9 > edge + 3 or meadow(x, y, (3, 26), 9) else "M"
        return 2, "G" if meadow(x, y, (4, 14), 9) else look, 3
    if in_natural(x, y):
        return 1, "G" if meadow(x, y, NATURAL, 15) else "D", 3
    if in_corner(x, y):
        return 1, "G" if meadow(x, y, CORNER, 16) else "D", 3
    if in_mesa(x, y):
        return 1, "M", 3
    if meadow(x, y, PIT, 11) or meadow(x, y, (42, 37), 7):
        return 0, "G", 3
    return None


def floor(x, y):
    """A cell of the open pit floor; its two terms make the pattern the same after the turn."""
    paved = patches(x, y) + patches(*turned(x, y)) > 1.25
    return 0, "M" if paved else "D", 3


def build():
    grid = {}
    for y in range(SIZE):
        for x in range(SIZE):
            here = cell(x, y)
            there = cell(*turned(x, y))
            if here and there and here != there:
                raise SystemExit(f"({x}, {y}) is {here} and, turned, {there}")
            level, terrain, flags = here or there or floor(x, y)
            grid[x, y] = [level, terrain, ".", flags]
    opposite = {"N": "S", "S": "N", "E": "W", "W": "E"}
    for x, y, width, height, up in RAMPS:
        for (left, low), rise in (((x, y), up), (turned(x, y, width, height), opposite[up])):
            for row in range(low, low + height):
                for column in range(left, left + width):
                    grid[column, row][1:] = ["M", rise, 2]
            wide, high = (0, RAMP_APRON) if rise in "NS" else (RAMP_APRON, 0)
            for row in range(low - high, low + height + high):
                for column in range(left - wide, left + width + wide):
                    grid[column, row][3] &= 2
    for x, y, width, height in GRASS:
        for left, low in ((x, y), turned(x, y, width, height)):
            for row in range(low, low + height):
                for column in range(left, left + width):
                    grid[column, row][1] = "G"
                    grid[column, row][3] |= 4
    for (x, y), here in grid.items():
        there = grid[turned(x, y)]
        same = here[0] == there[0] and here[1] == there[1] and here[3] == there[3]
        if not same or here[2] != opposite.get(there[2], "."):
            raise SystemExit(f"({x}, {y}) differs from its turned cell")
    return grid


def nodes():
    """The nodes of slot 0's side, then those of slot 1's in the same order."""
    own = []
    for (x, y), minerals, gas in (
        (START, MINERALS_WEST, GAS_WEST),
        (NATURAL, MINERALS_WEST, GAS_WEST),
        (CORNER, MINERALS_WEST, GAS_WEST),
        (PIT, MINERALS_SOUTH, GAS_SOUTH),
    ):
        own += [("Mineral", (x + dx, y + dy)) for dx, dy in minerals]
        own += [("Gas", (x + dx, y + dy)) for dx, dy in gas]
    width = {"Mineral": 2, "Gas": 1}
    return own + [(kind, turned(x, y, width[kind])) for kind, (x, y) in own]


def map_text():
    grid = build()
    out = [
        "(",
        "    format_version: 1,",
        "    metadata: (",
        '        title: "Sunken Quarry",',
        '        author: "Space Scuffle Team",',
        '        description: "Two terraces above a quarry pit: a natural expansion behind two'
        ' entrances, and two open fields to fight over.",',
        '        theme: "orbital_foundry",',
        "    ),",
        f"    width: {SIZE},",
        f"    height: {SIZE},",
    ]
    for index, layer in enumerate(("levels", "terrain", "ramps", "flags")):
        out.append(f"    {layer}: [")
        for y in reversed(range(SIZE)):
            row = "".join(
                f"{value:X}" if isinstance(value, int) else value
                for value in (grid[x, y][index] for x in range(SIZE))
            )
            out.append(f'        "{row}",')
        out.append("    ],")
    out.append("    resources: [")
    ident = 0
    for kind, (x, y) in nodes():
        ident += 1
        amount = {"Mineral": 1500, "Gas": 2500}[kind]
        out += [
            "        (",
            f"            id: ({ident}),",
            f"            kind: {kind},",
            f"            cell: ({x}, {y}),",
            f"            amount: {amount},",
            "        ),",
        ]
    out += ["    ],", "    watchtowers: ["]
    for x, y in (WATCHTOWER, turned(*WATCHTOWER)):
        ident += 1
        out += [
            "        (",
            f"            id: ({ident}),",
            f"            cell: ({x}, {y}),",
            "            capture_radius_tenths: 30,",
            "            reveal_radius_tenths: 120,",
            "        ),",
        ]
    out += ["    ],", "    start_locations: ["]
    corner = (START[0] - 2, START[1] - 2)
    for slot, (x, y) in enumerate((corner, turned(*corner, 5, 5))):
        ident += 1
        out += [
            "        (",
            f"            id: ({ident}),",
            f"            player_slot: {slot},",
            f"            cell: ({x}, {y}),",
            "            footprint: (5, 5),",
            "        ),",
        ]
    out += ["    ],", ")"]
    return "\n".join(out)


def decor_text(text, size, nodes):
    """The sidecar `text` with its southern half's placements turned onto the northern half.

    `size` is the side of the map in cells, `nodes` its resource nodes as (kind, cell).
    """
    field = re.compile(
        r'look: "(\w+)",\s*x_64ths: (\d+),\s*z_64ths: (\d+),\s*yaw_deg: (-?\d+),\s*scale_pct: (\d+)'
    )
    edge = size * 64
    clear = [
        (x * 64, y * 64, (x + (2 if kind == "Mineral" else 1)) * 64, (y + 1) * 64)
        for kind, (x, y) in nodes
    ]

    def is_clear(x, z):
        # The rules measure from a mineral node's western cell alone; measured from both of its
        # cells, a place and its turned one are judged alike.
        return all(
            max(low - x, x - high, 0) ** 2 + max(south - z, z - north, 0) ** 2 > 165**2
            for low, south, high, north in clear
        )

    out = [
        "(",
        "    format_version: 1,",
        '    theme: "orbital_foundry",',
        "    scatter: None,",
        "    placements: [",
    ]
    for look, *numbers in field.findall(text):
        x, z, yaw, scale = map(int, numbers)
        # On a cell border the place and its turned one would lie in cells that are no twins. Two
        # units off the middle line, nothing overlaps its turned twin.
        on_border = x % 64 == 0 or z % 64 == 0
        if on_border or z >= edge // 2 - 128 or not is_clear(x, z):
            continue
        for x, z, yaw in ((x, z, yaw), (edge - x, edge - z, (yaw + 180) % 360)):
            out += [
                "        (",
                f'            look: "{look}",',
                f"            x_64ths: {x},",
                f"            z_64ths: {z},",
                f"            yaw_deg: {yaw},",
                f"            scale_pct: {scale},",
                "            locked: true,",
                "        ),",
            ]
    return "\n".join(out + ["    ],", ")"])


def show():
    grid = build()
    marks = {}
    for kind, (x, y) in nodes():
        cells = [(0, 0), (1, 0)] if kind == "Mineral" else [(i, j) for i in (-1, 0, 1) for j in (-1, 0, 1)]
        marks.update({(x + i, y + j): kind[0].lower() for i, j in cells})
    for x, y in (WATCHTOWER, turned(*WATCHTOWER)):
        marks[x, y] = "T"
    for y in reversed(range(SIZE)):
        row = "".join(
            marks.get((x, y))
            or (" " if grid[x, y][1] == "A" else grid[x, y][2] if grid[x, y][2] != "." else str(grid[x, y][0]))
            for x in range(SIZE)
        )
        print(f"{y:3} {row}")


def main():
    what = sys.argv[1] if len(sys.argv) == 2 else ""
    if what == "map":
        MAP.write_text(map_text(), encoding="utf-8")
    elif what == "decor":
        DECOR.write_text(decor_text(DECOR.read_text(encoding="utf-8"), SIZE, nodes()), encoding="utf-8")
    elif what == "show":
        show()
    else:
        raise SystemExit(__doc__)


if __name__ == "__main__":
    main()
