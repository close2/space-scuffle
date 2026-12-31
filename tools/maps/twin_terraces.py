#!/usr/bin/env python3
"""Writes assets/maps/twin_terraces.scmap.ron: the small map, for a short match of two.

Each player has a terrace with a field of minerals and gas and one ramp down to the valley. Beside
the ramp's foot, in a bay under the terrace, lies a second field. In the valley a mesa with a
watchtower stands before either bay. The second player's half is the first one's turned by half a
turn about the map's middle.

    python3 tools/maps/twin_terraces.py map       # the map
    rm assets/maps/twin_terraces.decor.ron        # its entries are locked: a scatter keeps them
    cargo run --release -p asset_baker -- scatter-decor \\
        --map assets/maps/twin_terraces.scmap.ron --seed 1 --rules default
    python3 tools/maps/twin_terraces.py decor     # turns the scatter's southern half onto the north
    python3 tools/maps/twin_terraces.py show      # prints the map as text, north up

Everything below is drawn for player slot 1, in the north, and copied by the turn. Cells are (x, y)
with x to the east and y to the north; a file's row 0 is the northern edge.

Nothing stands on the middle, and the shortest ways between the starts and between the second
fields run through it: there is one of each and it is its own turned image. Both ramps lie on the
middle column, because a way straight along the grid has no equally long neighbours. An obstacle in
the middle would have two ways round it, equally long. Route finding settles such a tie by a
direction of the map, both armies take the same side, and one player wins the even fights.
"""

import sys
from pathlib import Path

from sunken_quarry import GAS_SOUTH, GAS_WEST, MINERALS_SOUTH, MINERALS_WEST, decor_text, patches

SIZE = 76
MAPS = Path(__file__).resolve().parents[2] / "assets/maps"
MAP = MAPS / "twin_terraces.scmap.ron"
DECOR = MAPS / "twin_terraces.decor.ron"

# The middle cells of the start's 5 x 5 cells and of the second field's town hall. The start's
# minerals lie to the north, the second field's to the east.
START = (27, 66)
SECOND = (65, 59)
# A mineral node covers two cells and is named by the western one, a gas node 3 x 3 and is named by
# the middle one.
NODES = [("Mineral", (START[0] - dx - 1, START[1] - dy)) for dx, dy in MINERALS_SOUTH]
NODES += [("Gas", (START[0] - dx, START[1] - dy)) for dx, dy in GAS_SOUTH]
NODES += [("Mineral", (SECOND[0] - dx - 1, SECOND[1] + dy)) for dx, dy in MINERALS_WEST]
NODES += [("Gas", (SECOND[0] - dx, SECOND[1] + dy)) for dx, dy in GAS_WEST]
# What a node holds: (at the start, at the second field). The second field holds half, which ends
# matches between even players some minutes earlier than a full one.
AMOUNTS = {"Mineral": (1500, 750), "Gas": (2500, 1250)}
# Ramps as (west, south, width, height) and the direction of ascent; a ramp's cells have the lower
# level. The first leads up to the terrace, the second to the mesa, from the side away from the
# middle: who wants the mesa has to go round it.
RAMPS = [((34, 48, 8, 4), "N"), ((54, 36, 4, 4), "W")]
MESA = (44, 35, 10, 6)
WATCHTOWER = (48, 37)
# Tall grass that hides what stands in it, on the way round the mesa.
GRASS = (68, 36, 4, 5)
# The terrace is (0, south) to (east, the map's edge); the chasm below it is as deep as its ramp.
TERRACE_EAST, TERRACE_SOUTH = 48, 52
# The bay of the second field: its western and northern edge, and the chasm that closes its south
# but for the mouth by the ramp's foot.
BAY_WEST, BAY_NORTH = 52, 69
BAY_CHASM = (68, 46, SIZE - 68, 4)
# Cells round a ramp's two ends where nothing may be built, so that no base walls itself in.
RAMP_APRON = 3


def turned(x, y, width=1, height=1):
    """The south-western cell of the area that half a turn makes of this one."""
    return SIZE - x - width, SIZE - y - height


def within(x, y, area, wide=0, high=0):
    """Whether a cell is in the (west, south, width, height) area, widened on both sides."""
    west, south, width, height = area
    return west - wide <= x < west + width + wide and south - high <= y < south + height + high


def in_mesa(x, y):
    west, south, width, height = MESA
    corner = min(x - west, west + width - 1 - x) + min(y - south, south + height - 1 - y)
    return within(x, y, MESA) and corner >= 1


def in_chasm(x, y):
    below_terrace = x < TERRACE_EAST and RAMPS[0][0][1] <= y < TERRACE_SOUTH
    beside_terrace = TERRACE_EAST <= x < BAY_WEST and y >= TERRACE_SOUTH
    behind_bay = x >= BAY_WEST and y >= BAY_NORTH - max(0, 4 - (x - BAY_WEST))
    return below_terrace or beside_terrace or behind_bay or within(x, y, BAY_CHASM)


def cell(x, y):
    """[level, terrain, ramp, flags] of a cell drawn for the northern player, None elsewhere."""
    flags = 3
    for area, rise in RAMPS:
        if within(x, y, area):
            return [1, "M", rise, 2]
        wide, high = (0, RAMP_APRON) if rise == "N" else (RAMP_APRON, 0)
        if within(x, y, area, wide, high):
            flags = 2
    if in_chasm(x, y):
        return [0, "A", ".", 0]
    if x < TERRACE_EAST and y >= TERRACE_SOUTH:
        return [2, "M" if patches(x, y) > 0.7 or flags == 2 else "G", ".", flags]
    if in_mesa(x, y):
        return [2, "M", ".", flags]
    if within(x, y, GRASS):
        return [1, "G", ".", flags | 4]
    if x >= BAY_WEST and y >= BAY_CHASM[1]:
        return [1, "G" if patches(x, y) > 0.35 else "D", ".", flags]
    return [1, None, ".", flags] if flags == 2 else None


def build():
    grid = {}
    opposite = {"N": "S", "W": "E", ".": "."}
    for y in range(SIZE):
        for x in range(SIZE):
            here = cell(x, y)
            if here is None:
                continue
            if here[1] is None:
                here[1] = floor(x, y)
            level, terrain, ramp, flags = here
            for at, value in (((x, y), ramp), (turned(x, y), opposite[ramp])):
                if at in grid:
                    raise SystemExit(f"{at} is drawn for both players")
                grid[at] = [level, terrain, value, flags]
    for y in range(SIZE):
        for x in range(SIZE):
            grid.setdefault((x, y), [1, floor(x, y), ".", 3])
    return grid


def floor(x, y):
    """The look of the valley's open floor; its two terms make it the same after the turn."""
    return "M" if patches(x, y) + patches(*turned(x, y)) > 1.0 else "D"


def nodes():
    """Slot 0's nodes, then those of slot 1 in the same order: the start's ten, the second field's."""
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
        '        description: "Two equal terraces, each with a small second field beside the foot of its'
        ' ramp. A mesa with a watchtower guards the way to either field.",',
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
    ident = 0
    out.append("    resources: [")
    for index, (kind, at) in enumerate(nodes()):
        ident += 1
        amount = AMOUNTS[kind][index // 10 % 2]
        out += entry(ident, f"kind: {kind}", f"cell: {at}", f"amount: {amount}")
    out += ["    ],", "    watchtowers: ["]
    for at in (turned(*WATCHTOWER), WATCHTOWER):
        ident += 1
        out += entry(ident, f"cell: {at}", "capture_radius_tenths: 30", "reveal_radius_tenths: 120")
    out += ["    ],", "    start_locations: ["]
    corner = (START[0] - 2, START[1] - 2)
    for slot, at in enumerate((turned(*corner, 5, 5), corner)):
        ident += 1
        out += entry(ident, f"player_slot: {slot}", f"cell: {at}", "footprint: (5, 5)")
    return "\n".join(out + ["    ],", ")"])


def show():
    grid = build()
    marks = {turned(*WATCHTOWER): "T", WATCHTOWER: "T"}
    for kind, (x, y) in nodes():
        wide = range(2) if kind == "Mineral" else range(-1, 2)
        high = range(1) if kind == "Mineral" else range(-1, 2)
        marks.update({(x + i, y + j): kind[0].lower() for i in wide for j in high})
    for x, y in (START, turned(*START)):
        marks.update({(x + i, y + j): "H" for i in range(-2, 3) for j in range(-2, 3)})
    for y in reversed(range(SIZE)):
        looks = ((level, terrain, ramp) for level, terrain, ramp, _ in (grid[x, y] for x in range(SIZE)))
        row = [" " if terrain == "A" else ramp if ramp != "." else str(level) for level, terrain, ramp in looks]
        print(f"{y:3}", "".join(marks.get((x, y), mark) for x, mark in enumerate(row)))


def main():
    what = sys.argv[1] if len(sys.argv) == 2 else ""
    if what == "map":
        MAP.write_text(map_text(), encoding="utf-8")
    elif what == "decor":
        text = decor_text(DECOR.read_text(encoding="utf-8"), SIZE, nodes())
        DECOR.write_text(text, encoding="utf-8")
    elif what == "show":
        show()
    else:
        raise SystemExit(__doc__)


if __name__ == "__main__":
    main()
