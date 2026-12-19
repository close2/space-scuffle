# Blueprint: B-258, the clamp's far exit — a third attempt, withdrawn before any build

**Verdict: withdrawn, no rule proposed.** The brief asked for one clamp rule that meets four bars at once:

1. the three `B258_CASES` pass;
2. P-8 holds (a clamped end never lies beyond the foot of a disc centre it was clamped out of);
3. no new wedged fallback in `CONTOUR_PATH_GOLDEN` or `PATH_GOLDEN`;
4. throughput within +2 % instructions per tick.

The measurements of §3 show that bars 2 and 3 contradict each other for any rule that keeps the clamp's form. That
form is one point on the portal's line, or `None`, which leaves the free end a point. One golden request, contour 302,
has a legal route only through a far exit (§3.3). Separately, the constructed property's gate family (§3.4) fails in
some orientation under every measured rule, because its cause lies in the pull, not in the clamp. So the plan stops
at its diagnosis, as the brief allows. B-258 stays open and is re-scoped. Its gate-family half becomes B-397. The
fix that would remove both is a mesh of the believed world (§4). That is a large plan, so owner question Q0242 asks
whether to write it.

No code changes. No golden replay, pin, battle or checksum moves. No schema number is used, and B-398 is not used.

---

## 1. The defect and the two earlier attempts

**B-258** (`DESIGN.md` §4).
- **The clamp.** D-2 of plan [`2026-11-19-partial-knowledge-funnel`](2026-11-19-partial-knowledge-funnel.md)
  clamps a free portal end `F` (a corner of a structure the request does not know) out of the discs of radius `ρ`
  round nearby obstacle vertices. It takes the candidate exit of least `|t|` along the portal's line that clears
  every disc.
- **The fault.** When `F` lies in a pinch narrower than `2ρ`, every near exit lies inside another disc. The clamp
  then takes a far exit, beyond the foot of a disc centre, which can carry the point across the obstacle vertex into
  a blocked region.

**Attempt 1: Amendment 3, `D2_NEAR`, scratch only.** Near exits only, and `F` stays a point when none clears.
- The constructed property's failures fell from 3 to 0, and the sweep's from 3 / 293 to 2 / 290.
- It added one `CONTOUR_PATH_GOLDEN` wedged fallback (r 1.0, (63.75, 47.5) → (22.5, 28.5), legal 60.229 on its
  base) and lengthened one route by 5.78 %.
- It was rejected under that plan's D-8 rule 9 (no new fallback).

**Attempt 2: plan [`2026-12-14-partial-knowledge-navigation`](2026-12-14-partial-knowledge-navigation.md) D-5.**
The same rule, built as WP5 (`9fbe9c79`) and reverted (`d51fb1dc`); evidence §2.4.
- The three cases passed.
- P-8 failed: 355 of 8,503 seeded clamps lay beyond another disc centre's foot.
- P-7 failed: six cases that pass on `main` came out ×1.088 (symmetry 7, r 1.0, side 3, rows 0–5).
- Its tree carried dominance (later withdrawn), so the failing orientations differed from today's.

## 2. Survey: what the literature does with a disc and a channel

- **Demyen and Buro, TRA\* (2006).** They give a triangle a width for each entry and exit edge pair, and run a funnel
  whose vertices are circles of radius `r`. This is the method `radius_funnel` implements. Every portal end is an
  obstacle point; the method has no notion of a vertex that bounds nothing.
- **Kallmann, Local Clearance Triangulations (2010, 2014).** The method refines a constrained triangulation until
  each traversal holds its clearance locally. Paths of any clearance then follow from a clearance-aware funnel over
  the channel. Constraints can be inserted and removed dynamically. Again, every constraint is an obstacle.
- **Clearance-based string pulling** (Kallmann's funnel, Mononen's shrunk portals). Each pinch narrower than `2r` is
  closed, and a pinch of exactly `2r` is passed at its midpoint. This is the convention of our `shrink`, which takes
  a portal no longer than `2ρ` to its midpoint, and of the zero-room retry's gate lines.

None of these methods has a free vertex, a mesh vertex that is no obstacle. Free vertices exist here because one mesh
serves every knowledge state. An unknown structure's corners stay mesh vertices, and only the request's access makes
them passable. D-1 to D-3 of the funnel plan and the clamp are local repairs of that artefact. In the literature the
problem does not arise: the mesh is built over the obstacles believed to exist. §4 returns to this.

## 3. Diagnosis (scratch, on `origin/main` `3c65d190`)

### 3.1 Method

- **Variants.** A scratch patch makes the clamp choose by an environment flag. It is never committed, and is kept
  at `~/scratch/plan-b258/probe.patch`.
  - Mode 0: the base.
  - Mode 1: near exits only, `None` when none clears (attempts 1 and 2).
  - Mode 2: the first clearing candidate that lies on `F`'s side of every disc centre's foot, else `None` (P-8 by
    construction).
  - Mode 3: the first clearing candidate `P` with the segment `F → P` crossing no blocking edge at radius zero, else
    `None` (Amendment 3's `D2_REACH`).
  - Mode 5: mode 2, but when an obstacle vertex holding `F` lies exactly on the portal's line beyond `F`, the
    portal's end becomes that vertex, rounded (the structure-free mesh's portal).
  - Mode 7: mode 2, but when no candidate clears and the discs' feet straddle `F`, the midpoint of the two nearest
    feet (`shrink`'s rule for a portal no longer than `2ρ`).
  - Mode 8: mode 3, with `P` also clear at radius `ρ − CORNER_SAFETY_MARGIN` by the exact segment predicate.
- **Measurements.** Two of them:
  - the constructed property `free_vertices_beside_a_wall_stay_points` (504 cases);
  - every request of the two golden corpora (1,000 requests), with fallbacks and lengths compared request by request
    against mode 0.
- **Cost.** Release builds of `sim_map` only, a few seconds per run. The target lived under `~/scratch/plan-b258/`
  because the home disk was over its soft quota.
- **Scripts and logs.** `~/scratch/plan-b258/` holds `property_modes.txt`, `golden_m*.txt`, `cmp.py`, `c302_m*.txt`
  and `trace1.txt`.

### 3.2 Results

| Mode | `B258_CASES` | Other property failures | Golden fallbacks, fitting / wedged (path; contour) | Golden routes longer than 0.5 % |
|---|---|---|---|---|
| 0 base | fail (2 fallbacks, 1 at +1.56 %) | 0 | 0 / 2; 0 / 6 | — |
| 1 near only | pass | 2: (0, r 1, 3, 6), (2, r 1, 3, 6), each +1.56 % | 0 / 2; **0 / 7** (contour 302) | contour 221 +6.57 % |
| 2 same side (P-8) | pass | 2: the same | 0 / 2; **0 / 7** (contour 302) | contour 221 +6.57 % |
| 3 reachable | pass | 3: the same two, and (1, r 1, 4, 5) at +3.87 % | 0 / 2; 0 / 6 | none (1 request changed) |
| 5 collinear end | (5, r 1, 3, 6) fails | 3: (0), (2), (7) side 3 row 6, each +1.56 % | — | — |
| 7 pinch midpoint | (5, r 1, 3, 6) fails | 3: the same | 0 / 2; **0 / 7** (contour 302) | contour 221 +6.57 % |
| 8 reachable and clear | (5, r 1, 3, 6) fails | 4 | 0 / 2; **0 / 7** (contour 302) | — |

Case labels are (symmetry, radius, side, row). Mode 1 reproduces attempt 1's golden fallback exactly. It reproduces
attempt 2's P-7 kind, though in other orientations, since today's tree differs from that build's.

### 3.3 Contour 302: P-8 and "no new golden fallback" contradict each other

- **The request.** r 1.0, (63.75, 47.5) → (22.5, 28.5), from a wedged start. The base routes it legally (60.229).
- **The decisive clamp.**
  - The free end is `F` = (47.5, 50).
  - Two obstacle vertices hold it: `A` = (48, 49.5), 0.71 away, and `B` = (47, 50), 0.5 away.
  - They are contour corners only 1.118 apart, so no disc of radius 1 passes between them.
  - Along the portal's line, with `u` = (−0.707, 0.707), their feet lie at `t` = −0.707 and +0.354. The feet
    straddle `F`.
- **Why every same-side candidate fails.** A candidate on `F`'s side of both feet lies in (−0.707, 0.354). That
  interval is covered by the two discs, because the pinch is closed.
- **What the base does.** It takes the far exit beyond `B`, (46.55, 50.95), in open space. The route passes beyond
  the pair, which is right: the route must pass outside both vertices.
- **Every P-8 rule falls back.** Modes 1, 2 and 7 return `None`, or a point inside the pinch. The pull through `F`
  is then illegal, and the request falls back (96.84).
- **The general statement.** Take any clamp whose output is one point on the portal's line, or `None`. If it keeps
  P-8, it must make this request fall back whenever the pinch is closed and the feet straddle `F`. So bars 2 and 3
  cannot both hold.
- **What this says about P-8.** Attempt 2 derived P-8 to fit near exits. It is not a soundness property: a far
  exit is wrong only when the region beyond the vertex is blocked. Here it is open.

### 3.4 The gate family: the pull, not the clamp

- **The cases.** Symmetry 0, 2, 5 and 7, r 1.0, side 3, row 6.
- **The geometry.**
  - The passage between the known contour and the wall is an exact fit: the gate (10, 9)–(12, 9), 2 wide, in the
    canonical orientation.
  - The unknown structure's corner `F` = (11, 9) is the gate's midpoint.
  - The structure-free route passes the gate at its midpoint, 1.0 from both corners: 7.589, a full-margin pull,
    whose shrunk portal is the gate's midpoint.
- **With the structure.** The gate is split at `F`. Every portal through `F` has one free end. At `ρ` = 1.05 (full
  margin), and at 1.0002 (zero room), both corners' discs cover every point of every portal line near `F`. The
  fitted retry does not run, because an exact gate has no spare width (`fitted_margin` returns `None`).
- **What the base does.** Its clamp takes a far exit. In three orientations the exit lands where the pull can still
  round the gate, and the route equals the structure-free one. In orientation 5 it lands in the contour, and the
  zero-room retry returns the gate-line route, 7.707 (+1.56 %).
- **Under every rule without far exits** (modes 1, 2, 5, 7), the zero-room route appears in two or three
  orientations instead.
- **Two repairs, measured:**
  - Making the gate's far corner the portal's rounded end (mode 5) does not restore the route.
  - Passing at the pinch's midpoint (mode 7) does not either.
- **Conclusion.** The defect is the full-margin pull's handling of an exact gate split by a free vertex. Which
  orientation shows it follows the clamp's accident.
- **B-258's own cases.** `(5, r 1, 3, 6)` is this family. The two fallbacks `(2, r 1, 4, 5)` and `(6, r 1, 4, 5)`
  are the far exit proper: (5, 7) is clamped to (6.0002, 5.9998), inside the contour beyond the corner (6, 7). Mode 3
  removes them.

### 3.5 The best partial rule, and why it is not proposed

- **What mode 3 achieves** (`D2_REACH`: a far exit only when reachable from `F` without crossing a blocking edge):
  - B-258's fallbacks and its kind proper, a clamped point across a vertex into a blocked region, are removed;
  - the goldens hold (no fallback change, one request changed, none longer);
  - contour 302 keeps its legal far exit.
- **What it does not.**
  - It fails P-8, by design (§3.3).
  - It does not fix the gate family. Orientations 0 and 2 now show the +1.56 % route.
  - It adds (1, r 1, 4, 5) at +3.87 %. The base passes that case only because a far exit there crosses the
    contour's edge and still yields a good route: the same accident as the gate family.
- **Why it stops.** The constructed property would hold three named failures instead of three. Under this plan's
  stop rule (§5), that is a reshuffle, not a fix. It also moves golden routes, which needs its own re-record.
- **What it would take.** It becomes worth building only together with a fix for the gate family.

## 4. What would fix it: a mesh of the believed world

Every failure above comes from one source: a free vertex is a mesh vertex that bounds nothing. A believed-world mesh
removes it.
- **What it is.** The navigation mesh the request sees is built over the obstacles the request knows: terrain, plus
  the structures in its knowledge. It is not the full mesh with access masks.
- **What disappears.** Free vertices disappear, and with them:
  - D-1 to D-4 of the funnel plan;
  - the clamp and `Anchor::Pass`;
  - `implied_pass`;
  - the arc rule;
  - TA*'s `clampable`.
- **What it reduces to.** The gate family becomes the structure-free case, by construction. The literature's methods
  (§2) apply unchanged.
- **Cost.** This is a new subsystem, which needs a full plan:
  - one constrained triangulation per distinct knowledge state, or an incremental insertion and removal of structure
    constraints (Kallmann's dynamic CDT), cached by knowledge version;
  - its memory, its throughput (structure placement and death re-triangulate locally), and its determinism on four
    targets.
- **Not affordable here.** It moves every partial-knowledge golden route. Q0242 asks the owner whether to plan it.

## 5. Stop rule applied, and what is recorded

- **The pre-registered stop rule.** "If no measured rule meets the four bars on the scratch measurements, the plan
  is withdrawn before any build, with its reasons, and no tuning follows" (owner rule Q0162: no fitting).
- **Applied.** Six variants were measured once each. None meets bars 1–3 together, and §3.3 proves that none of
  this form can.
- **Bar 4 is moot.** Throughput was not measured, because no rule reached it.

**Records (this branch, docs only).**
- **`DESIGN.md` §4, B-258.** Re-scoped to the far exit proper: the two fallback cases and sweep case 83392. Mode 3
  is named as the measured partial fix, with its §3.5 limits, and P-8 is recorded as unsound (contour 302).
- **`DESIGN.md` §4, B-397 (new).** The gate family (§3.4): an exact-fit gate split by a free vertex makes the
  full-margin pull fail in some orientation, and the zero-room route is +1.56 %. It is open, carried today by
  `B258_CASES`' case (5, r 1, 3, 6).
- **The tests stay as they are.** `B258_CASES` and the ignored `b258_the_clamp_keeps_to_the_near_exit` stay. A fix
  of either bug splits them.
- **Q0242.** Plan the believed-world mesh, or keep B-258 and B-397 open as named residuals. Default: keep open, and
  make no fourth clamp attempt.
- **Unused numbers.** B-398 is released. This plan uses no schema number.

## 6. Work packages

None. If Q0242 is answered "plan it", a new planning round writes the believed-world mesh plan. That plan's
acceptance should include the three `B258_CASES`, the gate family in all eight orientations, contour 302 and the
sweep seed `0xb255`.

## 7. Golden-replay impact

None: no code changes. For reference, mode 3 would change one `CONTOUR_PATH_GOLDEN` request, so it would need a pin
re-record. Battles and golden replays have no structures under partial knowledge in their corridors, so they would
be expected bit-identical. That expectation was not measured.
