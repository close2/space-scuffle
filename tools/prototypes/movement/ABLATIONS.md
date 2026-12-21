# Ablation table (prototype step P-0, 2026-12-20)

What each tunable of `P` in `sim.js` does when removed or moved. Produced by `node run.js ablate [variant,…]` (Node.js
v20.19.2) on the development set (17 cases) plus `held(777, 3)` (21 cases, 38 in all). Charter §6 and
[`docs/guides/prototyping.md`](../../../docs/guides/prototyping.md) step 4: a tunable whose removal changes nothing is
deleted. The prototype is deterministic, so **any** change counts as "changes something". Each variant prints a
`FINGERPRINT` (a hash of every metric of every case except wall-clock), and the verdict "identical" below means the
fingerprint equals the baseline's (`d26b385c`), not only that the printed columns agree.

Baseline (this set, not the README's dev-only one): choke rev/1k 0.70 wall/1k 13.3 maxOv 0.237; surround rev/1k 3.03
stuck/1k 8.7 maxOv 0.31 fillSecs 5.5,4,14.9,6.3,4.6; firing rev/1k 0.59 stuck/1k 6.0; headon rev/1k 0.46 stuck/1k 5.9;
fog wall/1k 14.6; blocked and unreach all zero except worstDetour 1.051. Every "→" below is baseline → variant.

## Rows added by P-0 (19 tunables, 32 variants)

| Tunable (default) | Variant | Verdict | Notable effect |
|---|---|---|---|
| `steering` | `noSteering` (master switch off) | changes | blocked 1 incomplete, stuck/1k 0→32; firing 4 incomplete, stuck/1k 6→313; surround stuck/1k 8.7→30.4; choke stuck/1k 0.3→13.4 |
| `look` 3.0 | 1.5 / 6 | changes | firing flips/1k 0.10→0.30 / 0.24, stuck/1k 6.0→11.5 / 7.9; surround fillSecs 5.5→7 at 1.5; surround rev/1k 3.03→2.61 at 6 |
| `margin` 0.06 | 0 / 0.2 | changes | choke rev/1k 0.70→0.40 / 0.86; surround maxOv 0.31→0.224 at 0, ovBig 12→27 at 0.2; fog rev/1k 0.27→0.18 / 0.55 |
| `followGap` 0.6 | 0.3 / 1.2 | changes | 0.3: choke flow and maxOv 0.237→0.284, surround enemyOv 0.024→0; 1.2: only surround (rev/1k 3.03→3.19, ovBig 12→14, att 31→29 on one case) — the weakest row after `noLead` |
| `creep` 0.3 | 0 / 0.6 | changes | 0: stuck/1k surround 8.7→23.3, firing 6.0→19.5, headon 5.9→15.6; 0.6: surround ovBig 12→172, maxOv 0.31→0.398, stuck/1k 2.9 |
| `wallD` 1.0 | 0.5 / 2 | changes | choke flow and wall/1k 13.3→14.1 / 12.5; firing rev/1k 0.59→0.73 / 0.36; fog stuck/1k 0.5→0.3 / 0.8 |
| `chain` 28 | 14 / 56 | changes | 14: choke wall/1k 13.3→8.5 and ovBig 20→0 but flow 11.31→11.88 / 21.12→18.28; 56: choke stuck/1k 0.3→1.6, fog rev/1k 0.27→0.64 |
| `slotPad` 0.03 | 0 / 0.1 | changes | surround only: 0 → att 45/51→51/51 and 78/118→84/118, ovBig 12→36; 0.1 → att 78/118→67/118, revMax 20→37 |
| `retarget` | `noRetarget` | changes | firing only: rev/1k 0.59→0.92, revMax 6→10, stuck/1k 6.0→8.2 |
| `mfield` | `noMfield` | changes | surround rev/1k 3.03→1.27, stuck/1k 8.7→4.5, **but** last case fillSecs 4.6→21.7 and att 45/51→34/51, 78/118→67/118 (fewer reversals, worse fill) |
| `mfEvery` 8 | 1 / 32 | changes | surround only: revMax 20→33 at 1; enemyOv 0.024→0.061, fillSecs 4→4.6 at 32 |
| `mfRounds` 3 | 1 / 6 | changes | 1: surround rev/1k 3.03→4.18, stuck/1k 8.7→12.0, att 78/118→73/118; 6: revMax 20→583 (one case), rev/1k 4.29 |
| `mfRanks` 3 | 1 / 6 | changes | 1: surround rev/1k 3.03→1.33, stuck/1k 8.7→3.6, att 31/105→28/105; 6: only maxOv 0.31→0.297 (nothing at rank 4+ is used) |
| `mfSpill` | `noMfSpill` | changes | surround enemyOv 0.024→0.085, fillSecs 5.5→6.7, rev/1k 3.03→3.48 |
| `mfHard` | `noMfHard` | changes | surround 1 incomplete, rev/1k 3.03→7.11, revMax 20→72, stuck/1k 8.7→20.9, maxOv 0.31→0.456 |
| `gapFill` | `noGapFill` | **identical on this set**; changes on validation seeds 9,600,001 and 9,600,003 (not on 20261219, 9,600,002, 9,600,004) | validation surround: seed 9,600,003 ovBig 81→104 and one fillSecs 6.2→7.4, att 26/110→27/110; seed 9,600,001 one case att 23/57→22/57. **Kept**: it changes outcomes, but is the weakest of the kept rows |
| `routeOwnsHold` | `noRouteOwnsHold` | changes | firing only: rev/1k 0.59→0.44, revMax 6→4, stuck/1k 6.0→6.3 |
| `queueGap` 0.15 | 0 / 0.5 with `closeUp` off | **identical** | read only inside the `closeUp` branch, which is off: **deleted with `closeUp`** |
| `closeUp` (off) | `closeUp` on, queueGap 0.15 / 0 / 0.5 | changes surround only | rev/1k 3.03→3.23 / 2.89 / 3.10, ovBig 12→14 / 8 / 11, enemyOv 0.024→0.016 / 0.002 / 0.037, att 78/118→76 / 78 / 77, one case fillSecs 14.9→16 / 12.9 / 13.1. No consistent gain over the 3 gaps (reversals and enemyOv worse or better depending on the gap): **no use shown, deleted** |

## Rows that existed before P-0 (10 tunables), re-run on the same set with fingerprints

| Tunable | Variant | Verdict | Notable effect |
|---|---|---|---|
| `bug` | `noBugCommit` | changes | firing only: rev/1k 0.59→0.53, stuck/1k 6.0→5.7 |
| `commitTtl` 12 | `commitTtl0` (bug off too) | changes | surround ovBig 12→31, fillSecs 14.9→11.9; headon flips/1k 0.46→0.12 |
| `follow` | `noFollow` | changes | choke ovBig 20→497, maxOv 0.463; surround ovBig 12→450; stuck/1k 8.7→1.9 (units pass through each other) |
| `slots` | `noSlots` | changes | surround only: revMax 20→28, maxOv 0.31→0.378, ovBig 12→26 |
| `wallK` 1.5 | `noWallCost` | changes | choke wall/1k 13.3→25.5; fog rev/1k 0.27→0.73, wall/1k 14.6→18.0 |
| `rightBias` | `noRightBias` | changes | headon rev/1k 0.46→0.82, stuck/1k 5.9→8.2 |
| `soft` 0.12 | `soft0` / `soft25` | changes | 0: choke ovBig 20→0, headon stuck/1k 5.9→13.2; 0.25: ovBig 20→43,346 (choke), 25,569 (surround), headon 7,706 |
| `nudge` 0.3 | `rigidAnchored` | changes | surround ovBig 12→64, stuck/1k 8.7→9.8; firing flips/1k 0.10→0.15 |
| `softMax` 1.2 | `alwaysPush` / `neverPush` | changes | always: blocked 1 incomplete, stuck/1k 39, ovBig 295; never: choke 6 incomplete (all), stuck/1k 18.9; headon 3 incomplete |
| `lead` 1.0 | `noLead` | changes, **only in unreported columns** | every printed column of every family equals the baseline; the fingerprint differs (tick counts and similar). Kept; a Rust port should confirm it with a trace |

## Deleted tunables

`closeUp` (with the close-up branches of `sim.js` that only ran with it on) and `queueGap` (read only
by the `closeUp` branch). After the deletion the baseline fingerprint is unchanged (`d26b385c`) and `node run.js sum dev`
matches the README's baseline line for line. No other tunable is inert on the set. The 27 remaining tunables are the
rows above.

## Reading the table

- A "changes" verdict is only a statement that the tunable is live. A tunable's size of effect varies from `look`,
  `creep`, `mfHard` (large) to `followGap` high, `mfRanks` 6, `noLead` and `gapFill` (marginal). WP-C2+ port the 27,
  but give the marginal ones a constant and a test rather than a rules field.
- `run.js` reads `P_OVERRIDE='{"gapFill":false}'` from the environment for one-off runs of `sum` and `one`.
- Full logs: `~/scratch/cleanroom-p0/a1-*.out` (not in the repository).

## P-1 (2026-12-20): coarse route level

Run on the frozen build `a892069b`. Full tables and the criteria are in `docs/evidence/2026-12-20-cleanroom-movement.md` §P-1.
`big_choke` = 400 units on the 256×256 canyon map; "ratio" = cells expanded per order ÷ one whole-map field.

| Variant | Effect |
|---|---|
| `coarse` mesh vs tile | `big_choke` ratio 0.512 vs 0.077; not-ready unit-ticks 21,609 vs 2,473; route length 0.993 vs 0.995 of the whole-map field's; dev set identical in verdict |
| `fullGroup` (no corridor) | ratio 1.0; with budget 8192, 42,000 not-ready unit-ticks (one full field takes 105 ticks); same criterion-3 rows as both arms |
| `budget` 2048 / 8192 / 32768 / 0 | tile ratio 0.082 / 0.077 / 0.079 / 0.078; mesh 0.526 / 0.512 / 0.508 / 0.508; worst tick = budget (0: 42,231 tile, 435,513 mesh); 2048 raises mesh revMax 12 → 22 |
| `extAttach` 0 (was 4) | tile ratio 0.077 → 0.128 (extensions laid parallel lanes); mesh unchanged. Kept at 4 |
| `dil` 0 / 8 (mesh, was 4) | ratio 0.487 / 0.529; kept at 4 |
| `stale` (keep the old version's field until the new one is ready) | `big_fog` not-ready unit-ticks 2,090 → 526 (tile), 15,840 → 6,480 (mesh); reversals and completion barely change. Not adopted (design says steer straight); a WP-C4 option |
| `sync` (build on request, no budget; diagnostic) | same criterion-3 regressions as the budgeted runs: the cause is the group-goal field |
| `spotNear` (own spot's field within the arrival radius) | identical numbers on three validation seeds: **deleted** |
| `compGraph` off (P-1c; component labels from the whole-map flood instead of the tile graph) | identical fingerprints on dev and five validation seeds, identical tricky output, 0 partition mismatches in 3,432 checks: a cost switch, not a behaviour switch. On by default since P-1c (evidence §P-1c); the flood stays as `Belief.comp` and the checker's reference |

## Design author's round (2026-12-20, `REPLY-TO-SPACE-SCUFFLE.md`)

The author's tree, imported on branch `cleanroom-reply` (plan Amendment 6), deletes `slots`, `mfield` and the per-unit
reservation path they guarded (bit-identical on 144 cases), makes `groupField` the default (so the P-0 baseline
fingerprint `d26b385c` no longer applies: the dev-only fingerprint is now `af45a318`), and adds the rows below. The
numbers are the author's (pooled over three perturbed runs of 16 seed sets, about 365 cases per family), not re-run here.

| Variant | Effect |
|---|---|
| `fieldPerSpot` (`groupField: false`) | choke flow sum +2.4 % (per case 0.84–1.09× the other way); no other family outside noise. Group field kept (owner) |
| `noFieldFeas` (`mfFeas: false`) | surround reversals +9 % on the current build; on the previous build one unit shook 577 times (seed 8,800,009). Kept |
| `noMergeTol` (`mergeTol` and `arcWiden` 0) | firing unfinished 11 → 17 of 363, surround 1 → 3 of 366; rest in noise. Kept |
| `quarterRadiusClasses` (`rq: 0.25`) | choke flow 0.85×, 53 of 123 cases below 0.85×, choke rev/1k 0.57 → 1.69; fog worst unit 3 → 11. Rejected (plan D-5′) |
| `quarterRadiusClassesClamp` (`rq: 0.25, rqClamp: true`) | calm (choke rev/1k 0.64) but flow 0.95× and gaps 0.75–1.0 close for radius-0.375 units (`t_sleeper`, `t_holdchoke` stop). Rejected unless the owner wants fewer classes |

`eps`, `rq` and `rqClamp` are measurement switches and are not ported.

## Amendment 9 departures ported back (P-2/P-3 round, 2026-12-20)

WP-C4's two route departures (plan Amendment 9 A9-2, A9-11) are now in `coarse.js` as `P.routeRegion` and `P.attachEdge`
(both on). They act only under `coarse: 'tile'`, so the `full` reference is unchanged (`sum dev` FINGERPRINT `af45a318`,
the README baseline). Logs `~/scratch/cleanroom-p23/a0*`.

| Variant (both off = the P-1 tile arm) | Effect |
|---|---|
| `routeRegion` + `attachEdge` off vs on, `coarse: 'tile'` | dev, `tricky` and `held 20261219`: byte-identical output. `big_choke`: revMax 21 → 8, extensions 71 (68 attached) → 66 (62), ticks 3,812 → 3,789, cells per order 0.0784 → 0.0792 of a field. `big_fog`: extensions 46 (38) → 42 (35), not-ready unit-ticks 2,090 → 2,085 |
