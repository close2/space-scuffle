# Q0181: Wall bumping in the demo (B-300): is it the column hugging the cliff, or units being ground into it?

- **Asked:** 2026-12-05 (follows your wall-bumping note in Q0180; plan `2026-11-28-unified-crowd-horizon` §23,
  Amendment 19)
- **Blocking:** no
- **Default until answered:** (b). Run the corner-only probe (`WP52`) and its records (`WP51`); nothing ships unless
  the probe passes every bar.

## Background

We traced every wall contact in the demo (plan §23, evidence to follow in §10.23):

- All contacts happen on the march, before the lane fight, at the plateau corners the columns walk round. No enemy
  push, no attacking or holding unit is involved.
- 115 of the 188 contact ticks are units **pressed onto the cliff by friends** behind them. Another 20 contacts start
  with a unit's **own step** cutting the corner as it aims at the next waypoint.
- Even with no pushing at all, the column's route runs only a twentieth of a cell off the corner, so the column
  **hugs the cliff** visibly.
- The old Solver pipeline has more contacts (680), so Horizon did not make this worse.

We tried the rule you suggested in its general form: "a friend may not push a walking unit into a wall it is next to".
It removed every exact touch in the demo, kept every test battle's result class, and did not flip the lane fight. But it
broke crowds in narrow places: in the corridor test, two files meeting head-on deadlocked 1,251 times instead of 0,
because passing in a corridor two bodies wide **needs** one unit pushed against the wall. So it was taken out. The
frames barely changed either, because the hug comes from the route.

## Question

What do you see as the bumping?

- **(a) The hug itself.** The column walks too close to the cliff at corners. The fix is a wider route margin round
  open corners (a route change, with its own amendment and bars).
- **(b) The grinding contact (default).** Units visibly rubbing or being pressed onto the cliff. We probe your rule
  only while a unit is rounding a corner, on the inner side of the turn, where it cannot block a corridor pass.
- **(c) Both.** (b) first, then (a).

Recommendation: (c), because the hug is most of what the frames show and the press is most of the contacts.

## Answer

(c) Both — agreed: build (b) first (corner-only directional push resistance on the inner side of a turn, avoiding narrow-corridor deadlocks), then (a) (a wider route margin around open corners so columns do not visibly hug the cliff at 0.05 cells).
