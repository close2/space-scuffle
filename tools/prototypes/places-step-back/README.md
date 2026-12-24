# Places step back (2026-12-24): who gets the spot when a unit is ordered onto its own resting friends

A step back as in `docs/guides/prototyping.md`, on the branch `free-places` (c912f1596). **Not for landing as it is:** the
switches are environment variables read inside `sim_core` (`orders.rs`, `give_way.rs`), which the charter forbids.

## The conflict and the assumption behind it

`free-places` treats the spot a friend rests on as its own, without exception: a unit whose spot is held takes a free
place at the crowd's edge on its own side. That is right for a group that arrives from afar ("stop", "rally") and wrong
for a shooter ordered a step back through its friends ("kite"): its edge is where it already stands. The two wishes are
not opposite. Both say: the unit does most of what it was told, and the crowd is disturbed no more than that takes. What
differs is not the geometry at the crowd's edge but the order: how far the unit was told to go.

Rules that hang on "a resting friend owns its spot": step aside and remember the post, walk back, block-rest's rules for
the way back, calm-hulls' tangent way back, free-places' holders and shadow. `has_taken` was the one place where the
ownership ended (a friend came to stand on the post), and free-places deleted it.

## What was compared (all in the Rust simulation, `PS_MODE`, 20 runs a scene, median/worst)

- **edge** (unset): free-places as it is.
- **claim**: the opposite assumption, the StarCraft II way made a plan: every ordered unit keeps its spot, the resting
  friends on it get new places for good, pushed off by the little it takes (`make_room_for`, a relaxation of discs).
- **half** (the choice, with `FP_TAKEN=1 PS_NOROOM=1`): on the tick of the order the free place is weighed. If it lies
  farther from the unit's spot than half the way the unit was ordered, the unit keeps its spot; else it takes the edge
  place when it comes near, as before. A kept or new spot that touches another unit's final spot slides off it by the
  little it takes. Friends on a kept spot step aside as on main and stay where they are once the unit stands on their
  post (`has_taken` back). No relaxation, no new state, no new tunable.

| Scene: measure | main 4c9c300d4 | edge | claim | half (choice) |
|---|---|---|---|---|
| stop: ticks to rest after the last arrival | 61/68 | 0/40 | 78.5/105 | 0/40 |
| stop: resting friends moved (of 36) / farthest | 24/31, 2.93/3.27 | 0/0, 0.00/0.03 | 32/34, 2.43/3.51 | 0/0, 0.00/0.03 |
| stop: farthest unit of the group from the point | 1.90/2.69 | 4.19/4.20 | 1.68/2.89 | 4.19/4.20 |
| rally: ticks to rest / length to width | 32/42, 1.39/1.62 | 28.5/80, 1.09/1.35 | 96.5/153, 1.22/1.44 | 8/64, 1.20/1.45 |
| kite (20 stutter scenes): short step-backs of 308 / worst lag | 0 / 1 | 39 / 9 | 1 / 1 | 0 / 1 |
| rowback: ticks until the row moves at full speed | 0/0 | 6.5/never | 0/0 | 0/0 |
| rowback: a unit's distance from its spot at the end | 0.08/0.11 | 2.31/2.61 | 0.73/1.00 | 0.08/0.10 |
| rowback: everybody still, ticks after the order | 34.5/43 | 61/121 | 71/83 | 35.5/39 |
| small25: every measure | same | same | not run | same |
| twoturn: rest / idle unit off its place at the end | 0/63, 0.24/2.81 | 0/63, 0.23/1.51 | not run | 0/63, 0.23/2.81 |

`rowback` is new: a front row of 6 ordered back onto its own idle second row, a third row behind (`tool/src/scene.rs`).
Ablations of the choice: without `has_taken` kite 2 short and rowback rests at 82/102; with the relaxation instead of
plain giving way rowback ends 0.25 from the spots and rests at 53.5/75; without the slide kite 1 short with lag 6 and
rally 28.5/80; "nearer to the spot than to the unit" in place of "half the way" (`PS_CRIT=bisect`): the same numbers.

Not prototyped, with the reason: a joint assignment in which the mover takes the nearest friend's place and the chain
shifts (the unit the player chose does not go where it was sent); a place chosen on arrival by contact (a shooter starts
in contact, so it is the edge rule again); the nearest free place wherever it lies, through the crowd if need be (in the
kite column the place behind and the place in front score 3.3 against 3.3: a threshold either way).

## The port (2026-12-24, same branch)

`orders.rs` `place_group` is the choice in the "nearer to the spot than to the unit" form, without a switch and without
`make_room_for`; `give_way.rs` has `has_taken` again. The slide moves a spot off firm places by `CLEAR_MARGIN`. Measured
on the port, same scenes: stop 0/40, 0 moved, 4.19/4.20; rally 8/57, 1.19/1.47; rowback 0/0, 0.08/0.10, 35.5/39; twoturn
0/63, 0.23/2.81; the stutter family 0 short, lag 1 (`stutter_step_tests`, as written).

Scenes added for what the step back left untested (`tool/src/scene.rs`; main 4c9c300d4 against the port, median/worst):

| Scene: measure | main | port |
|---|---|---|
| hall_full (6 units to the full far end of a corridor 3 wide): rest / farthest from the point | 41/72, 1.95/2.51 | 0/0, 5.48/5.49 |
| crowd100 (8 onto 100): rest / friends moved / farthest from the point | 53/70, 42/66, 1.71/2.69 | 0/33, 0/1, 5.85/6.02 |
| mixed (one order, 4 units at the crowd and 4 from afar): rest / friends moved, farthest | 45.5/82, 25.5/28, 2.68/2.96 | 17/31, 18/24, 2.04/3.05 |
| mixed: the 4 at the crowd / the 4 from afar, farthest from the point | 2.05/3.05, 1.64/2.96 | 1.28/1.50, 3.05/3.05 |
| amove_stop, amove_row (stop and rowback by attack-move): every measure | as stop, rowback | as stop, rowback |

No two bodies overlap at the end of any of them and every order ends. Not looked at: air units, a ramp, a crowd on
Hold Position in a corridor.

## Running

`tool/` is the scene runner (`Cargo.toml` names the crates of this tree; the scenario files of the scenes are data and
not in the repository); `run.sh`, `go.sh` run 20 variants a scene, `rest.py`, `mv.py` and `kite.py` measure, `rows.sh`
runs the stutter family through `zz_trace_tests.rs` (copy it to `crates/sim_fixtures/tests/` first), `film.py` draws the
side-by-side trace plots. The switches exist on the branch `places-step-back` (57af02d77) only: `PS_MODE=claim|half`,
`FP_TAKEN`, `PS_NOROOM`, `PS_NOSLIDE`, `PS_NOAXIS`, `PS_CRIT=bisect`, `FP_NOSETTLE`, `PS_LOG`. Data:
`~/scratch/places-step-back/`, and for the port `~/scratch/free-places/port/`.
