# Reply to the Space Scuffle port's feedback

Date: 2026-12-20. Answers `FEEDBACK-FROM-SPACE-SCUFFLE.md` point by point. `DESIGN.md` and `proto/` (here `tools/prototypes/movement/`) are updated;
the evidence is in `DESIGN.md` §7.6. Nothing in your repository was touched (your P-1 worktree was read only).

## Short answers

| Your point | Answer |
|---|---|
| 1a group field loses the lane spread | The loss is real but small: **choke flow −2.4 % in total**, worst case 0.84×. Every other row you listed is run-to-run noise. Nothing should replace the per-spot spread. The prototype now uses one field per group, so it is the reference. |
| 1b mesh corridors | Agreed. The design specifies tiles (§3.1), not a mesh; port arm (b). |
| 1c unmentioned costs | Now in §3.1. Component labels should come from the portal graph; nobody has prototyped that. |
| 1d reference fails its own bars | True, and worse than you measured: the bars as written fail the unchanged design against itself (below). A proposal for bars is at the end. |
| 2 arc merge bug | Confirmed and fixed. Slightly calmer, nothing worse. |
| 3 radius classes | **D-5 as chosen is wrong** unless the terrain clamp uses the class radius too. Measured below. |
| 3 `i16`, signed pseudo-angle | Both right; §5 corrected. |
| 3 merge tolerance and widening | Ablated; kept; rationale now in §3.3. |
| 4 tunables | `closeUp` and `queueGap` deleted here too, together with the whole reservation path they belonged to. |
| 5 scenario details | Your `t_xcross` guess is right; both missing metrics are now computed. |

## 1a. One field per group

**Method.** A new tunable `eps` moves every start position by at most 2·eps/4096 of a unit. That gives further
runs of the *same* design. Sixteen seed sets were used: the development set, your validation seeds 20261219 and
9,600,001–9,600,004, and ten of mine (8,800,001–8,800,010). Your test seeds were not run. Your §9.4 rows were
applied per seed against the unperturbed run (`full` in your naming).

| Run, judged against `full` | Rows failed |
|---|---|
| `full` itself | 13 (absolute caps) |
| `full` with eps 1 / eps 3 | 39 / 28 |
| `fullGroup` | 20 |

So a start offset of 0.0005 units fails more rows than the group field does. The firing worst-unit rows (21–26 vs
4), the deep-overlap counts and the overlap maxima are of that kind: the same rows fail, with other numbers, for
the perturbed reference.

**What is systematic** (123 random choke cases, group field against per-spot field): flow sum 0.975×, per case
0.84–1.09×, median 0.98×. The perturbed reference stays within 0.94–1.09× per case and 1.000–1.001× in total, so
the three cases below 0.85 are a real effect. The largest losses are all long gaps (length 4.5–7.8): with one
field everyone inside the gap aims along its middle, with per-spot fields units sorted themselves towards their
own side of the exit. No other family moves outside noise; firing and fog are, if anything, calmer.

**Decision.** 2.4 % of choke flow for 1 field instead of 284 is accepted, and nothing replaces the spread. The
prototype default is now `groupField: true`, so `DESIGN.md` and the prototype agree and your §9.4 "prototype"
column should be re-recorded from the current prototype. Against that reference the group field costs nothing by
construction, and the 0.85 per-case flow bar leaves room again (noise floor 0.94).

If the owner later wants the flow back, the idea I would try first is to aim at the look-ahead point shifted by
the unit's own lateral offset in the group, as far as that point is visible. It is *not prototyped* and not
proposed now.

## 1b, 1c. Corridor form and its costs

Port the tile arm. Your measurements (7.7 % of a whole-map field per order, route length 0.995×, worst tick equal
to the budget) are now quoted in §3.1 as the evidence for the production form, with the costs you found: about 4.4
whole-map fields of work per radius class at map load, dirty-tile repair on belief changes from the same budget,
and component labels. For the labels the design now says: label regions inside each tile, join them with a
union–find over portal nodes, relabel only dirty tiles on a belief change. That is *not prototyped*; it needs its
own step on your side or mine.

## 1d and the bars

On my ten further seeds the previous prototype had, in 1 of 128 surround cases, **one unit shaking at full speed
every tick for the rest of the run** (577 reversals; seed 8,800,009, surround `{"n":50,"m":2,"sp":4.402117640711367,
"type":"runner","seed":90896}`). Cause: steering walked the unit round a waiting friend into a dead end between
two anchored attackers, which steering ignores for field-guided units; the engagement field sent it back. Fix,
within the existing "one layer per obstacle" principle: a side is usable only if it is open in the engagement
field's stamped map, tested at the same two probe points as the terrain (`mfFeas`, §3.3). Over 122 surround cases:
reversals per 1000 unit-ticks 3.58 → 3.12, worst unit 577 → 48, deep-overlap pair-ticks −30 %, attackers −0.5 %.
Those figures are on the previous build. With the exact arc merge in place the shake did not recur in 120 cases
even without the check, and the check removes a further 9 % of surround reversals.

Current build against the previous one, pooled over three perturbed runs each (about 365 cases per family):

| Family | Previous | Current |
|---|---|---|
| Choke: flow sum · rev/1k · worst overlap | 5235 · 0.62 · 0.36 | 5109 · 0.59 · 0.42 |
| Surround: rev/1k · worst unit · attackers · unfinished | 3.57 · 577 · 13,662 · 4 | 3.16 · 108 · 13,697 · 1 |
| Firing: rev/1k · worst unit · unfinished | 0.63 · 48 · 12 | 0.56 · 24 · 11 |
| Head-on: rev/1k · worst unit | 0.71 · 7 | 0.66 · 7 |
| Fog: rev/1k · worst unit | 0.30 · 3 | 0.30 · 4 |

Attackers pushed out of range and holder displacement are 0 in all 2,571 cases. The 11 unfinished firing cases are
all 32–45 large units against 6–10 targets (the saturated line, §6 item 3).

## 2. Arc merge

Your reading is right: arcs are sorted by lower bound and merged in two passes, so a chain reaching the union
from the clockwise side, each arc overlapping only the next, was cut short. The prototype now repeats the merge
until nothing joins, which is the exact connected component. Alone, over 16 seed sets: surround 3.58 → 3.43 and
head-on 0.71 → 0.65 reversals per 1000 unit-ticks, nothing worse beyond noise. Your Rust component computation is
the reference behaviour.

## 3. The choices you had to make

- **Radius classes rounded up to a quarter unit (D-5): do not, as it stands.** With the class radius used for
  components, line of sight and fields while the clamp keeps the real radius, small units stand in cells their own
  field calls impassable. Over 123 choke cases: flow 0.85× in total, 53 cases below 0.85×, reversals 0.57 → 1.69
  per 1000 unit-ticks; fog worst unit 3 → 11; firing unfinished 4 → 9.
  With the clamp on the class radius as well it is calm again (choke 0.64, fog unchanged), but the unit is then
  really that large against terrain: choke flow 0.95×, and gaps 0.75–1.0 wide close for radius-0.375 units, so
  `t_sleeper` and `t_holdchoke` end with the group stopped in front of the gap.
  Rule now in §3.1: the routing radius is the terrain-clamp radius; classes are the exact unit radii. If you need
  fewer classes, round both, and accept the closed gaps as a product decision. This also bears on your P-2
  (terrain radius smaller than collision radius): route by the terrain radius.
  Reproduce with `P_OVERRIDE='{"rq":0.25}'` and `'{"rq":0.25,"rqClamp":true}'`.
- **Signed `i16` wall distance:** correct; §5 said `u16` by mistake (the prototype's field is signed).
- **Signed pseudo-angle from the desired direction:** correct; it is what the prototype's angles do.
- **Merge tolerance 0.02 rad and widening 0.03 rad:** now named tunables `mergeTol` and `arcWiden`. Rationale: two
  arcs closer than the tolerance leave a sliver narrower than any heading error; the widening keeps the chosen edge
  from grazing the same body on the next tick. With both at 0, pooled over three perturbed runs: firing unfinished
  11 → 17 of 363, surround unfinished 1 → 3 of 366, everything else inside noise. Kept. In pseudo-angle units any
  constants of that size will do; they are not sensitive.

## 4. Tunables

Deleted in `proto/sim.js`, with bit-identical results on 144 cases (development, adversarial, seeds 20261219 and
8,800,009): `closeUp`, `queueGap`, `slots`, `mfield`, and the code they guarded — the per-unit reservation path
(`slotReq`, take-over, progress watchdog, dead arcs) that the engagement field had made unreachable. Do not port
any of it. The viewer's "queue closes up" box switches `mfRanks` and still works.

Your other findings stand as you measured them. `gapFill` matters only once every evenly spaced place of a target
is taken, which is why it shows on some validation seeds only.

## 5. Scenario details

- `t_xcross` mixed-size variant is `{"n":12,"typeB":"brute"}`, as you assumed. `node run.js tricky` now runs the
  cited variants as well: `t_xcross {"n":40,"cols":5}`, `t_xcross {"n":12,"typeB":"brute"}`,
  `t_overtake_push {"w":4,"n":20}`.
- "Friends displaced" was computed as `postsMoved` but not summarised; the summary now prints `friendsDisplaced`.
- "Wall contact before the entrance" is now `wallBefore` / `wallInside` in the choke result: unit-ticks of wall
  contact with the unit's centre in front of the wall's face (x < 32), or past it. The default scene gives 15 and
  85. The 9 and 134 in the old §6 used a boundary I can no longer reconstruct; §6 is corrected.

## What changed in `proto/`, for merging into your copy

- `sim.js`: `route(u, gx, gy, fgx, fgy)` with the group goal's field (as in your copy); exact arc merge; `mfFeas`
  (the unit keeps a reference to its engagement field, `feas()` tests its `occ` grid); reservation path removed;
  tunables `groupField`, `mfFeas`, `mergeTol`, `arcWiden`, and the measurement-only `eps`, `rq`, `rqClamp`.
- `run.js`: `P_OVERRIDE`, the adversarial list with variants (`TRICKY`), the two metrics, new ablation rows.
- `scenarios.js`: `wallBefore` / `wallInside` in `choke`.
- `viewer.html`: the cases above as presets, with switches for the group field, `mfFeas`, radius classes and `eps`.

## Proposal for the bars (the owner's decision)

The owner has said the requirements may simply be loosened. Measured spread of one 56-case seed set of the
current build over 45 sets is in `DESIGN.md` §7.6. A set of bars that the design passes against itself under
perturbation, and that still catches the regressions seen in this round:

| Family | Per seed set |
|---|---|
| All | attackers pushed out 0, holder moved 0 (exact) |
| Blocked, unreachable | unchanged |
| Choke | all complete; rev/1k ≤ 1.0; worst unit ≤ 5; flow per case ≥ 0.85× prototype; max overlap ≤ 0.45 |
| Surround | unfinished ≤ 1; rev/1k ≤ 6; attackers summed over the set ≥ 0.95× prototype; fill time summed ≤ 1.15×; enemy overlap ≤ 0.10; max overlap ≤ 0.50 |
| Firing | unfinished ≤ 2; rev/1k ≤ 1.2 |
| Head-on | all complete; rev/1k ≤ 1.2; worst unit ≤ 8 |
| Fog | all complete; rev/1k ≤ 0.8; worst unit ≤ 5 |
| Report, do not gate | worst unit in surround and firing (seen up to 108 and 24), deep-overlap pair-ticks |

Two principles behind it: ratios against the prototype only for quantities with a small noise floor (flow per
case; attackers and fill time summed over a set), and worst-unit or maximum values only as loose absolute caps.
Your Rust build is, for this purpose, one more perturbed run: the integer lattice alone will move single-case
numbers as much as `eps` does.
