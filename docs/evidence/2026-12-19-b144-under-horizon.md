# Evidence: B-144 (R-E, crossing body) measured under `Horizon` (2026-12-19)

Evidence `2026-12-15-solver-rows-under-horizon` §3 classed `DESIGN.md` §4 row B-144 as **(c)**: the row could
not be measured as written, because the reversal-class probe of plan `2026-11-19-crowd-edge-steering` was a
scratch patch (`~/scratch/crowd-edge-2/probe-base.patch`, internal branch tags on the legacy pipeline) that was
never ported. This round ports the probe's classes into the committed blocking meter and measures the row on
`origin/main` `b0e24e6e`, where `Horizon` is the shipped pipeline. No simulation code changed.

## 1. The port

`sim_fixtures::trace::reversal_class` classes every reversal the blocking meter counts (D-1.4 of plan
`2026-11-09-friendly-blocking`), in the scratch probe's order, from world state alone, so that every pipeline
gets the same classes:

| Class | Probe's test (scratch, internal tags) | Port's test (world state) |
|---|---|---|
| contact (R-B, R-C, R-D) | committed steps do not reverse | proposed steps do not reverse (`SimWorld::proposed_step`, D-5) |
| R-F route adoption | route length changed | the funnel route got longer or ends elsewhere |
| R-A walk retreat | a `sw:walkstep` tag on either tick | `flank_active`, or `flank_walked` changed, on either tick |
| R-E (probe) | every other proposal reversal | the same remainder: `R-E-crossing` + `R-E-other` |
| R-E with a crossing friend | none (named from one trace, §2.6) | a moving (step > 0.005), not co-moving (cosine < 0.35) friend within 3.6 of the unit's edge, ahead of it, changed sides of its line (the way to its next waypoint) between the two tick-start snapshots the steps were decided from |

The R-B / R-C / R-D split of contact reversals needs the legacy pipeline's branch tags and is out of scope; B-144
does not need it. The route trace writes the class as the last column of `reversals.csv` and a class table in
`summary.md`; the matrix mode writes `reversal_classes.csv` (`matrix.csv` is unchanged).

**Control.** The same binary under the `Legacy` pipeline (the pipeline B-144 was recorded on) gives R-E (probe)
**7** on the showcase's nine seeds and **242** on the matrix's seeds of record. The plan's recorded figures are
7 and about 230. The port reproduces the probe.

## 2. Method

Release `route_trace` and `matchup_trace` of this branch, copied as `b144_route_trace` and `b144_matchup_trace`.
Outputs are in `~/scratch/b144-horizon/run-<pipeline>/`. The pipeline was switched only by a scratch copy of
`assets/catalog` with `movement_rules.ron`'s `pipeline` edited. Only the development seeds the row names were played.

```sh
route_trace --scenario scenarios/showcase.ron [--seed <s>] --ticks 3000 --clearance off --out showcase/s-<s>  # default, 1 to 8
matchup_trace --all-battles --jobs 6 [--catalog-dir <copy>/catalog] --out matrix   # seeds of record: 69 battles, 276 runs
```

## 3. Figures

| Figure | `Horizon` (shipped) | `Solver` | `Legacy` | Recorded (row) |
|---|---:|---:|---:|---:|
| Showcase nine seeds: all reversals | 34 | 1,035 | 155 | — |
| Showcase: R-E (probe) | **1** | 9 | 7 | 7 (26; 14 after parked-body-aim D-1) |
| Showcase: R-E with a crossing friend | **0** | 0 | 2 | — |
| Matrix of record: all reversals | 5,033 | 5,983 | 5,087 | — |
| Matrix: R-E (probe) | **292** | 73 | 242 | ≈ 230 (166 after D-1) |
| Matrix: R-E with a crossing friend | **27** | 6 | 20 | — |
| Matrix: R-A walk retreat / R-F route | 0 / 0 | 0 / 0 | 1,735 / 0 | — |

Under `Horizon` the showcase's one proposal reversal is seed 6, unit 8, tick 917. Its class is R-E-other, with no
crossing friend. On the matrix, battles 26 to 31 and 35 hold 281 of the 292 R-E (probe) and all 27 with a crossing
friend. Battles 29 (155) and 28 (86), the 100-zergling battles, hold most of them. The crossing-friend reversals
are spread thinly: at most 7 in one run (battle 28, seed 11).

## 4. The mechanism under `Horizon`

The row names the side rule: legacy steering's side for a moving, not co-moving body is the sign of its offset on
each tick. Under `Horizon` a ground unit's step comes from `horizon_step`, a free-arc choice with lateral
hysteresis (`MovementMemory::side_pref`). Intent's one-pair side rule (`intent_heading`) runs only where
`HorizonContext` is absent: hangar-linked units, and chases with `pursuit.max == 0`
(`locomotion::compute_step_velocity`, `uses_horizon_crowd`). The 2026-12-15 note "the side rule still runs under
`Horizon`" holds for those cases only.

## 5. Verdict

- **B-144: restated open** with the `Horizon` figures. The showcase class is gone (0 with a crossing friend,
  1 R-E (probe)). On the matrix of record, 27 reversals have a crossing friend, against 20 under `Legacy` today,
  and 292 fall in R-E (probe). The other 265 have no crossing friend by the decision-snapshot test. They are
  proposal reversals of the 100-zergling crowds, not this row's mechanism, and they count under B-103's
  proposal-caused figure.
- **Not fixed, no fix evident.** The crossing-friend reversals are a handful per run, and `Horizon`'s side
  hysteresis does not keep the side against a friend that crosses. A rule needs a trace of one event first (battle
  28, seed 11). `~/scratch/b144-horizon/STATE.md` records the proposed next step. No bug or question number was
  used.
