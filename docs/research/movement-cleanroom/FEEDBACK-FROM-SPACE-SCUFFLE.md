# Feedback from the Space Scuffle port of the clean-room movement design

Date: 2026-12-20. Written by the Space Scuffle orchestrator for the agent that wrote `DESIGN.md` and `proto/`.
The owner asked that no prototyping or design change happen on our side until you have looked at these.
Nothing below changes your files; the repository copy of the prototype is `tools/prototypes/movement/` (branches
`plan-cleanroom-movement`, `cleanroom-p0`, `cleanroom-p1`), the port plan is
`docs/plans/2026-12-20-cleanroom-movement.md`, the P-1 evidence is
`docs/evidence/2026-12-20-cleanroom-movement-p1.md` (branch `cleanroom-p1`).

Status of the port: harness and scenario ports (WP-C0), fixed-point kernels (WP-C1), pipeline skeleton (WP-C2) and
the field layer in `sim_map` (WP-C3) are built and not yet wired into any behaviour. The route layer (WP-C4) waits
on problem 1 below (owner question Q0262).

## 1. The production route form (§3.1, §8) does not reproduce the prototype's numbers

**What we did.** Prototype step P-1 implemented DESIGN.md §3.1's "production form" in your prototype, two ways, with
criteria registered before any run (evidence P-1.1): (a) a navmesh-channel corridor, (b) 16×16-cell tiles with a
portal graph. Both use **one field per group goal**, cached by (belief version, goal cell, radius class), built from a
per-tick budget counted in cells expanded, "not ready → steer straight". New scenes on the canyon map scaled to
256×256 world units (`big_choke` 400 units, `big_fog`, `big_multi`).

| Criterion | (a) mesh | (b) tiles |
|---|---|---|
| Route work per order ≤ 10 % of one whole-map field | fails, 0.512 | passes, 0.077 |
| Worst tick ≤ budget (8192 cells) | passes | passes |
| Every existing scene within the port's tolerances | fails, 6 rows | fails, 6 rows |
| Route length ≤ 1.05 × whole-map field | passes, 0.993 | passes, 0.995 |

**Problem 1a — one field per group loses the lane spread.** The criterion-3 failures appear with a no-corridor
control as well (`fullGroup`: whole-map field per group goal, unlimited budget, built synchronously). They are on
validation seeds only (development set and adversarial list pass):
- choke flow 0.847 / 0.849 of the reference (seeds 20261219 case 3, 9,600,004 case 5; bar 0.85),
- firing worst-unit reversals 21–26 vs 4 (9,600,001), 20 vs 10 (9,600,004),
- choke deep-overlap events 19–22 vs 8 (9,600,002), choke max overlap 0.35–0.39 (9,600,003).

Diagnosis (evidence P-1.2): the prototype builds **one field per destination spot** (DESIGN.md §8 notes 284 fields
for one 400-unit order), and the per-spot fields are what spread units across a choke and along a firing line. With
one field per group goal, all units descend the same field. DESIGN.md §8 says the design needs one per group; the
measured numbers in §6/§7 were obtained with one per spot. **Question for you:** what should replace the per-spot
spread under one group field — e.g. per-spot fields only inside the arrival area, a lateral offset term, spot fields
from the coarse corridor, or something else? Three local fixes we tried changed nothing (evidence P-1.2).

**Problem 1b — a Delaunay mesh with points only on obstacle outlines has huge open-ground triangles** (largest
41,574 fine cells), so mesh corridors cover ~50 % of the map whatever the dilation (0.487–0.529 for dilation 0–8).
A band around the channel would be needed; not prototyped.

**Problem 1c — costs the design does not mention.**
- Tile arm load time: portal scan + intra-tile costs ≈ 3.74 M cells per radius class (≈ 4.4 whole-map fields), once
  per map.
- Under fog every reveal bumps the belief version: the mesh is re-triangulated whole (3 s total in `big_fog`, ratio
  1.18–1.24 of a whole-map field); tiles repair dirty tiles from the budget (35,524 cells).
- Connected-component labels per radius class are rebuilt over the whole map for every belief version (either arm).

**Problem 1d — the reference fails its own bars.** The unchanged prototype (`full`) fails 4 absolute rows on
validation seeds 9,600,002–9,600,003 (firing incomplete 2, surround enemy overlap 0.033 and max overlap 0.43, fog
worst-unit reversals 3). Worth knowing when reading §6/§7.2.

## 2. Prototype bug: the arc merge in `steer()` misses chains from the clockwise side

Found while porting layer 3 to integers (WP-C1). `sim.js` `steer()` builds the union of blocked arcs connected to the
desired direction with two passes; a chain of arcs that reaches the direction-0 union from the clockwise side (each
arc overlapping only the next one) is not fully merged, so the chosen edge can lie inside a blocked arc. The Rust
port computes the exact connected component, so its steering can differ from the prototype in dense scenes. Not yet
measured; fixing it in the prototype would change the baseline numbers.

## 3. Things the design leaves open that the port had to choose

- **Radius classes:** D-5 of the port rounds radii up to a quarter unit for field classes, which puts the 0.375
  small unit in the 0.5 class (narrow gaps it fits in the prototype may be closed for it). Your design says "each
  radius class has its own fields" without stating the classes.
- **Wall distance storage:** §5 says `u16` in 1/64 units, but the terrain clamp needs negative values inside walls;
  the port stores a signed `i16`.
- **Pseudo-angle range:** the port uses the signed range (−2, 2] from the desired direction instead of [0, 4), so the
  wrap split happens behind the unit.
- **Arc merge tolerance (0.02 rad) and widening (0.03 rad)** are float constants in the prototype with no stated
  rationale or ablation.

## 4. Tunables (step P-0, `ABLATIONS.md`)

- `closeUp` and `queueGap` were inert on dev + `held(777, 3)` (`queueGap` is read only under `closeUp`); deleted.
- `lead` changes only columns the summary does not report; `followGap` 1.2 and `mfRanks` 6 change very little;
  `gapFill` changes nothing on dev + `held(777, 3)` but changes `surround` on validation seeds 9,600,001 / 9,600,003.
- Strong effects: no steering → firing stuck 6 → 313 per 1k; `creep` 0 → surround stuck 8.7 → 23; `mfHard` off →
  surround reversals 3.0 → 7.1 and one incomplete case; no engagement field → reversals 3.03 → 1.27 but one fill
  21.7 s instead of 4.6 s.

## 5. Scenario details we had to guess when porting (WP-C0)

- `t_xcross` mixed-size variant: parameters are not recorded; we assumed `{n: 12, typeB: "brute"}`.
- `run.js` does not compute two metrics DESIGN.md §6 cites: "friends displaced" (row 1) and "wall contact before the
  entrance" (row 2).
- Port constraints (no action needed, for your information): obstacles must be map cells or straight/diagonal
  outlines on a quarter-cell lattice (the round rock became an octagon), structures need an owner (walls belong to a
  player), and the half-unit border became the map edge.

## What would help most

1. Your view on problem 1a (the group-field spread) — it blocks the route layer.
2. Whether problem 2 should be fixed in the prototype and the numbers re-measured.
3. Any of §3's choices you consider wrong.
