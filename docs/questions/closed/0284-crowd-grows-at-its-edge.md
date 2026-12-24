# Q0284: Where does a group sent from afar stop when its goal is already full of friends?

- **Asked:** 2026-12-23, narrowed 2026-12-24
- **Blocking:** no
- **Default until answered:** (a), it stops at the free edge

## Question

You send a group across the map to a point, or a rally point fills up, and friends already stand there.

- **(a) Stop at the free edge (default).** Each unit gets a free place as close to the goal as there is one, on the side it
  comes from. The crowd grows at its edge and those who already stand there do not move.
- **(b) Walk in.** The group pushes on to the point and the others make room, as in the game on main today. The new units
  end up closer to the point, but the crowd stirs each time.

This is now only about groups that come from afar. A unit that you order a short way onto its own friends, such as a
shooter you pull back through the row behind it, or a front row you order back onto its second row, always goes where
you clicked, at once, and the friends make room and stay where they were pushed, as in StarCraft II. The line between the
two: a unit takes a place at the edge only when that place is nearer to the clicked spot than to where the unit stands.

Measured in the game's own code (2026-12-24, 20 runs each, typical / worst; a cell is one map square, 25 ticks are a second):

| A group of 8 sent from afar onto | at the edge (a) | walking in (b, main today) |
|---|---|---|
| 36 resting friends: farthest new unit from the click | 4.2 / 4.2 cells | 1.9 / 2.7 cells |
| the same: time until all is quiet after the last arrival | 0 / 1.6 s | 2.4 / 2.7 s |
| the same: resting friends that were moved, and how far | 0 of 36 | 24 of 36, up to 3.3 cells |
| 100 resting friends: farthest new unit from the click | 5.9 / 6.0 cells | 1.7 / 2.7 cells |
| the same: time until all is quiet | 0 / 1.3 s | 2.1 / 2.8 s |
| friends that fill the end of a corridor: farthest from the click | 5.5 / 5.5 cells | 2.0 / 2.5 cells |

The price of (a) grows with the crowd: the group stands at its edge, however deep the crowd is.

Films from the game, main today on the left and (a) on the right: `~/scratch/free-places/films/stop-side.mp4` (a group
from afar) and `rowback-side.mp4` (a front row ordered back: the same on both sides, as it should be).

Recommendation: (a). It also lets us delete two special rules that only exist because groups walk in.

## Answer

(a) Stop at the free edge — agreed (2026-12-24).


## Resolution

(a) is on main: `movement/cleanroom/free_places.rs` and `orders.rs` `place_group` (commits 473cc7271 and a113e09d0,
branch `free-places`). The numbers above are those of the prototype scenes at the time of the question.
