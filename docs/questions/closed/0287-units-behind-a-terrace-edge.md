# Q0287: How should a unit behind the edge of higher ground look?

- **Asked:** 2026-12-24
- **Blocking:** no
- **Default until answered:** A, the covered part is drawn faintly through the ground

## Question

The camera looks down at an angle, so a terrace hides a strip of the lower ground behind it: about 2 cells in the
middle of the screen and 4 at the top, twice that where the terrace is two levels high. Whole groups vanished there;
only the minimap showed them. Now the covered part of a unit or structure shows through the terrace. Three ways:

- **A (in the game now, recommended):** the unit itself, faint, with its ring in the player's colour. One sees what
  stands there and whose it is, and the missing shadow and the pale colours say that it is behind and below.
- **B:** only the ring in the player's colour. Quieter, but it does not say what stands there.
- **C:** lower or flatter terrace edges, so that less is hidden. It changes how the maps look and hides less, not
  nothing.

Unchanged: units in full view look as before, and enemies in the fog or cloaked stay invisible. What shows can also be
clicked; before, only a box or the minimap reached such units. Health bars and selection marks behind a terrace stay
hidden, because at full strength they would look as if the unit stood on top.

Is A right, and is it too faint, too strong or good?

Pictures on the development server, before on the left, after on the right: `~/scratch/cliff-view/before-after.png` (14
units; one more stands on the terrace) and `before-after-structure.png` (a small structure).

## Answer

A for now — agreed; faintness can be adjusted later once seen in play (2026-12-24).


## Resolution

A stays as built in d10217941. The faintness may be adjusted later.
