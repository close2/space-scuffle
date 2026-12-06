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

## Update (2026-12-05, after the (b) probe; plan §23.12)

We tried (b) as you chose it: a friend may not push a walking unit into the wall on the inner side of the turn its
route is making. On the march it does exactly that: in the demo the presses onto the cliff at the corners drop from
110 ticks to 0 and the exact touches from 94 to 1, and the lane fight is unchanged (P0 wins with 4 left).

It still cannot ship. At a choke (a gap or a lane entrance) the wall beside the opening is also the inner side of
every unit's turn into it, and the crowd pushing the front units onto that wall is what slides them into the
opening. With the rule, those front units are pushed along the wall away from the opening instead, and some give
up: gap crossings deadlock 24 times instead of 6 in 1,000 test scenes, lane crossings 95 times instead of 4. In
battle 40, five seeds also get more contact, on the straight leg after the ramp corner, which the rule leaves alone.
Following the stop rule we registered, nothing was tuned and nothing was built.

So (b) as a contact rule is not available without hurting chokes. Unless you say otherwise, the next step is (a), the
wider route margin round open corners, as its own plan; it addresses the hug, which is most of what the frames show.

## Update (2026-12-05, plan §24, Amendment 20)

(a) is planned as its own amendment. Each corner a route rounds gets a wider margin, up to half the unit's radius,
but only as far as the room across the route allows: a passage always keeps space for a second unit beside the route,
and passages too narrow for two units abreast (one-file chokes, narrow corridors) are routed exactly as today. Your
base ramps (4 cells wide) and the central plateau corner count as open, so the columns in the demo should keep a
visible gap from the cliff there. It is measured as a probe first, against the same bars as (b) (chokes, corridors,
the lane fight, speed); if it fails at chokes, we will come back to you with a stricter version that leaves every
passage alone but also leaves the ramps as they are. Nothing for you to decide now.

## Update (2026-12-06, after the (a) probe; plan §24.13)

We tried (a): each corner a route rounds gets a wider margin where the passage has room. The routes now keep the wider
gap, and the rest held: chokes and lanes pass as well as before (slightly better), no test battle gets
worse (two battle-40 seeds now end the way they are expected to), and the lane fight is still won by P0 (3
left instead of 4).

It still cannot ship as registered. On your base ramp the units do not walk the wider route: the units behind push
them back onto the ramp's wall, and at the plateau corner a unit cuts inside the bend with its own step and then
walks the next stretch beside the wall. So the corner gap the probe was meant to open rose too little at the ramp
and at the plateau corner, a few units touch the cliff more than before, and in one test battle more units touch the
ramp's corner on seven of 24 seeds. The ramp of the other base, where units do follow the route, went from 44
contact ticks to 3. Following the stop rule, nothing was tuned or built. We will come back to you with the options;
nothing for you to decide yet.

- Closed 2026-12-06: both halves of (c) are done. (b), the corner-only push rule, was probed and not built (plan
  `2026-11-28-unified-crowd-horizon` §23.12); (a), the wider route margin `D-H8`, landed under Q0184 (b) and Q0186 (a)
  (§24.15; branch `hz-dh8-land`, `c24e30ff`, `305b48ab`, `4bd15cf8`). What remains of B-300 (friends pressing a unit
  along a straight wall, a unit's own step cutting inside a bend) is Amendment 25's two trials (§29).
