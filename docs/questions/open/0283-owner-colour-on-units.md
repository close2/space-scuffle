# Q0283: How should a unit show whose it is?

- **Asked:** 2026-12-23
- **Blocking:** no
- **Default until answered:** A, a thin line in the player's colour around every unit and structure

## Question

When both players chose the same faction, only the minimap told own from enemy units. Now each bubble's outline is
drawn in its owner's colour, the same blue and red as the minimap's dots. The units' own colours are unchanged.
Three ways were tried in the game on one staged scene (small, large, flying and burrowed units, structures; close
and at the farthest zoom; sand and teal grass):

- **A (in the game now, recommended):** a full ring, 2 to 4 pixels wide. Clearest on the smallest unit and in a
  crowd. It makes the glass bubbles more visible than they were.
- **B:** a coloured arc under the unit only. Quieter, but on structures and tiny units easy to miss.
- **C:** a thin ring with a heavier foot. Between the two; it looks uneven on structures.

Blue and red also stay apart for red-green colour-blind players: checked by simulating both kinds, they differ in
hue (blue against dark yellow), not in brightness.

Is A right, and if so, is the line too strong, too weak or good?

Pictures on the development server: `~/scratch/team-colours/sheet-near.png` and `sheet-far.png` (rows: before, A, B,
C; A was drawn heavier there on large units), and `~/scratch/team-colours/final.png` (A as it is in the game).

## Answer


A for now (owner, 2026-12-23): keep the full ring in the player's colour as it is in the game. The owner may change this later.
