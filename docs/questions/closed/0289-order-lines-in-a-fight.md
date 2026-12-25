# Q0289: Which order lines should show while an army is selected?

- **Asked:** 2026-12-24
- **Blocking:** no
- **Default until answered:** B, one thin line for each group, and only for what you ordered

## Question

With the army selected, which is the normal case in a fight, a thick red line ran from every unit to the enemy it was
shooting at and on to the place it was sent to. With 20 to 30 units the lines hid targets, shots and spells. Three ways:

- **A (as before):** a line for every unit, also to enemies it picked by itself.
- **B (in the game now, recommended):** a line shows only what you ordered: a move, the goal of an attack-move, an
  attack on an enemy you clicked, and queued orders. Units that stand together and go to the same place share one line
  and one mark at its end. The line is about half as wide and lets the ground show through.
- **C:** as B, but only while Shift is held or for a moment after the order. The fight is then quite free of lines, but
  you no longer see at a glance where a selected group is going.

Unchanged: the colours (green for moves, red for attacks) and the rally lines of buildings. On the minimap the lines to
enemies that the units picked themselves are gone too, and units that stand together and go to the same place share
one line there as well, drawn under the units' dots.

Is B right, and are the lines too faint, too strong or good?

Pictures on the development server, before on the left, after on the right, 25 selected units:
`~/scratch/order-lines/before-after.png` (above an attack-move, below an attack on one clicked enemy) and
`~/scratch/order-lines/before-after-queue.png` (three queued orders).

## Answer

B — agreed (one thin, semi-transparent line per group for player-issued orders only, as built; line weight can be adjusted later if needed in play) (2026-12-25).


## Resolution

Nothing to change: B is in the game since the order-lines work of 2026-12-24. Closed 2026-12-25.
