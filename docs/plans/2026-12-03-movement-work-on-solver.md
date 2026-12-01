# Blueprint: The Waiting Movement Work on `Solver`: Wall Clearance WP2 and WP3, Colossus Walk-Under (B-209), Interceptor Strafing (B-229) and Transport Pickup (B-247), with No Redesign Round

The movement redesign is over. The contact layer alone failed its zig-zag check (Q0147), and the contact layer with
the gated intent (`gated-wp2-eval`) still had three red tests (evidence `2026-12-02-contact-layer-acceptance` §5).
Under the stop rule of the owner's Q0147 answer, today's movement (`MovementPipeline::Solver`) stays shipped. The
owner's order, verbatim: "immediately re-plan the waiting movement work (wall clearance WP2/WP3, Colossus walk-under
`B-209`, Interceptor strafing `B-229`, `B-247`) against today's movement with no further solver redesign rounds."

This plan does that. It re-bases five pieces of work on `Solver`, removes every dependency on `Gated` and the contact
layer, and pre-registers acceptance, stop rules, work packages, file ownership and the build order beside the work
already in flight.

**Status of this document.** A Stage 1 blueprint under charter §6, written on branch `movement-on-solver-plan`, cut
from `origin/main` at `46876ba8` (checksum schema 62). The file carries the date the orchestrator named; the session
date was 2026-11-28. Q0143 and Q0147 are closed by commit `c0d17532` on the local branch `docs-train-3`, which is not
yet on `main`; this plan cites those files by their `closed/` paths, where they will be once that branch lands. Line
numbers drift, so search for the quoted symbol. Claims not confirmed while planning are marked **verify**. Later
decisions are appended as `## Amendment N (orchestrator, YYYY-MM-DD): …`.

**Why a full plan (charter §6).** Four of the six packages move battle outcomes or golden replays, three change the
checksum format, and the work spans several packages and plans.

**Result in one line.** Of the five pieces, only wall-clearance WP2 and WP3 ever depended on how crowds move. B-209
depended on a crowd fix that will not come now, so it goes to the owner with fresh figures. B-229 and B-247 only
waited for the `Gated` file freeze. B-247 turns out to need no movement file at all.

**Questions.**

| Question | State | Where |
|---|---|---|
| Q0143 (`docs/questions/closed/0143-movement-redesign-ended.md`, on `docs-train-3`) | Closed (a): `Solver` stays; the waiting work is re-planned on it | All |
| Q0147 (`docs/questions/closed/0147-contact-layer-failed-zigzag.md`, on `docs-train-3`) | Closed (a) by its stop rule: no further solver redesign round | §4.1, stop rule G-1 |
| [Q0134](../questions/closed/0134-wall-clearance.md) (a): fix the defects only, judged on the crowd scenes too | Standing | WP-W2, WP-W3, §5.3 |
| [Q0137](../questions/closed/0137-wall-clearance-wp1-mixed.md) (a): WP1 merged with mixed "not worse" figures | Standing, a precedent for Q0148 | WP-W2 |
| [Q0117](../questions/closed/0117-zerglings-under-colossus.md) (b): B-209 parked until friend crowding is fixed | Its condition cannot be met now (§2.2) | WP-C1, Q0149 |
| [Q0130](../questions/closed/0130-interceptors-hover-or-strafe.md) (a): interceptors hover until the movement work ends | Standing until WP-I1 merges | WP-I0, WP-I1 |
| [Q0052](../questions/closed/0052-sanctioned-sc2-deviations.md): sanctioned deviations, D-α to D-δ under `Solver` | Standing; none added or retired here | §4.2 |
| [Q0051](../questions/closed/0051-sc2-mechanics-standing-rule.md): StarCraft II 5.0.14; an unnamed difference is a bug | Standing | §3 |
| [Q0103](../questions/closed/0103-solver-matrix-claims.md), charter §8: natural movement outweighs a close battle's winner | Standing | §4.8 |
| [Q0124](../questions/closed/0124-new-movement-cost-budget.md) (a): at least 50 ticks/s on every benchmark | Standing | §4.7 |
| Owner, 2026-11-20: no fitting to the test set; simpler deviations allowed; survey first | Standing | §3, §4.1 |
| Owner, 2026-11-29: allies nudge attackers only within their band; Hold Position never moves; enemies never push | Standing; `Solver` breaks the first and third today (B-225, B-193) | §4.2 |
| [Q0148](../questions/closed/0148-wall-clearance-wp2-on-solver.md): may WP-W2 merge with mixed figures and the zig-zag guards split? | **Filed here**; default (b) | WP-W2, WP-W3 |
| [Q0149](../questions/closed/0149-colossus-walk-under-without-crowd-fix.md): B-209 without the crowd fix | **Filed here**; default (b) | WP-C1 |
| [Q0150](../questions/open/0150-remove-latent-gated-pipeline.md): delete the latent `Gated` pipeline? | **Filed here**; default (b) | §4.3 |
| [Q0154](../questions/closed/0154-corner-fix-and-an-uninvolved-dodge.md): may an own-step dodge of a unit neither WP-W2 rule touched be judged over the 1,000 scenes? | **Filed in Amendment 3**; default (b) | WP-W2 |
| [Q0155](../questions/closed/0155-enemies-push-under-solver.md): enemies push under `Solver` (B-193); keep working at "not worse" or plan a solver fix? | **Filed in Amendment 5**; default (a) | §4.2, H-S3 |
| [Q0160](../questions/closed/0160-held-leg-rule-after-its-second-stop.md): may the held-leg work continue past G-4 as WP-W2b, with re-routed units' zig-zags judged by their term? | **Filed in Amendment 9**; default (b) | WP-W2, WP-W2b |

---

## 1. Summary

1. **What waited, and on what** (§2.2).
   - **Wall clearance WP2 (B-241)** stopped on two existing zig-zag guards. The re-planned route was right, but it
     passed a friend whom contact turned 13° and back. A fix in contact was forbidden then, and it is a redesign
     now. WP-W2 re-runs the two-line change on today's `main`. The owner decides, in Q0148, whether a contact bump
     on a neighbour counts against it.
   - **Wall clearance WP3 (B-242)** waited only for the `Gated` freeze to end. WP-W3 builds it on `Solver`
     unchanged.
   - **Wall clearance WP4** is not built under Q0134 (a). WP5's bookkeeping folds into WP-R9.
   - **B-209** was parked until friend crowding was fixed (Q0117 (b)). That fix ended with the redesign. WP-C1
     re-measures the parked one-line data change on today's `main`. It merges if every original check holds;
     otherwise the owner decides (Q0149).
   - **B-229** waited for the freeze. WP-I0 checks the sources and WP-I1 builds the strafe as a pursuit stage of
     weapons that carry `CWeaponStrafe`'s loiter radii.
   - **B-247** waited for the freeze too, but needs no movement file. A carrier-initiated load is a task order, which
     `walking_goal`'s existing task arm already walks (WP-T1).
2. **No redesign round** (§4.1). No package may change the contact solver, the intent side rule, `steering.rs`, the
   contact section of `movement_rules.ron` or the push table. A failure whose cause lies there is recorded as a bug
   row and stops the package; it is never tuned away.
3. **Judged under `Solver` only** (§4.3). Arms R (crowd cap 151) and G (`Gated`) are gone. `Legacy` and the latent
   `Gated` keep their tests green and are reported, not judged.
4. **The owner's contact rules as hard checks** (§4.2). `Solver` already breaks two of them (B-225, B-193), so every
   package must not make them worse, and Hold Position stays at zero.
5. **Schema.** `main` is at 62; hangar commands has 63, missiles 64 and diagonal walkability 65 provisionally.
   WP-W3 (`leg_from`), WP-I1 (the strafe's pass state) and WP-T1 (the `LoadUnit` tag) each take the **next free
   number at merge**. WP-W2 and WP-C1 add no hashed state.
6. **Order** (§8). WP-I0 and WP-C1's measurement can start now: neither edits a movement file. WP-W2 starts once
   `docs-train-3` is on `main` and diagonal walkability WP2 has merged, and WP-W3 follows it. WP-T1 starts after hangar commands merges,
   and WP-I1 after hangar commands and missiles WP1. At most two building agents run at once.

---

## 2. Starting point

### 2.1 What ended and what stays on `main`

| Item | State on `main` `46876ba8` | After this plan |
|---|---|---|
| `Solver` (plan `2026-11-20-contact-solver`, `contact.pipeline: Solver`) | Shipped | Shipped, unchanged |
| `Legacy` | Selectable in `movement_rules.ron`, used by tests as a reference | Unchanged; reported only |
| `Gated` (contact layer C′, merged latent at `a5a3df79`) | Latent; `gated` section present; its tests green | Latent unless Q0150 says delete; never judged |
| C-3′ (`contact.crowd_iterations`) | Latent at 21 (equal to `iterations`) | Unchanged |
| Branches `gated-wp2`, `gated-wp2-eval`, `contact-layer-a`, `friend-crowd-plan` | Parked, kept | Untouched |
| The `Gated` file freeze (`2026-11-27-gated-movement` §7) | Ended with Q0143 and Q0147, effective when `docs-train-3` lands on `main` | No package of this plan edits a movement file before that |
| Wall clearance WP0, WP1 (B-240 fixed, B-243 fixed elsewhere) | Merged (`edbac56b`); meter `sim_fixtures::trace::route_clearance`, crowd scenes `trace::crowd` | Reused as the instruments |
| Wall clearance WP2 code | `wall-clearance-plan` `496bd00d` (two predicate swaps), red tests `#[ignore]`d on `main` | Re-applied by WP-W2 |
| Colossus class | Mechanism merged (`6bcb6f8b`); data line parked on `collision-classes-wp3-wip` `d0c67ceb` (head `42761cf2`) | Re-applied by WP-C1 |

Open bugs that stay open under `Solver`, and that no package here may make worse: **B-193** (enemy contact moves
engaged units), **B-219** (dense friend crowds overlap far beyond D-α), **B-220** (a friend pair whose share-1 body
terrain holds is never resolved), **B-225** (allies move attackers beyond D-δ's nudge).

### 2.2 The waiting work and what it really depended on

| Work | Bug | Old dependency | Real dependency on `Solver` | Package |
|---|---|---|---|---|
| Wall clearance WP2: the held leg re-checked | B-241 | Window W between `Gated` packages; parked after two zig-zag guards failed (wall-clearance Amendment 2, item 4: "re-planned after `Gated` WP4 … because Gated's contact layer is what turns the friend") | The bump is `Solver`'s contact correction on a neighbour. It will not be redesigned, so the question is whether it counts (Q0148) | WP-W2 |
| Wall clearance WP3: route-line following, the whole-arc hand-off | B-242 | Window X, after `Gated` WP4 | None beyond the freeze. The aim feeds `Solver`'s intent unchanged | WP-W3 |
| Wall clearance WP4: a wider margin | B-242 | Only under Q0134 (b) | Q0134 was answered (a): not built | — |
| Wall clearance WP5: bookkeeping | — | — | Folded into each package and WP-R9 | WP-R9 |
| Colossus walk-under: the data line | B-209 | Q0117 (b): after the friend-crowd fix (Q0118, C-3′) and the redesign (Q0120) | Both are now off the table. Battle 26's B4, B6 and B7′ failed because the zerglings pack tighter, which is B-219 under `Solver`. That can only be re-measured, then accepted or not by the owner (Q0149) | WP-C1 |
| Interceptor strafe | B-229 | After `Gated` WP4, which owned the movement files (carrier plan D-10) | None beyond the freeze. A pursuit stage for one weapon kind, air only, in a collision class of its own | WP-I0, WP-I1 |
| Transport picks up a unit | B-247 | "Deferred until the Gated movement packages close" (rallies plan WP-D1: "a new `walking_goal` arm") | **None.** `walking_goal` already walks any task order to `actor.task.goal` (`Some(_) if actor.has_task_order() && actor.task.goal.is_some()`), as it walks a passenger's `Load` (`transport/orders.rs` `step_load`, `pursue_carrier`). A carrier-side `LoadUnit` task order needs `has_task_order`, the economy dispatch and a `step_load_unit`, and no movement file | WP-T1 |

### 2.3 What `Solver` is (plan `2026-11-20-contact-solver`, WP6 and Amendments 1 to 21)

- **Intent.** Each unit's preferred velocity is the direction to its next route point at its braked speed, bent by at
  most one time-to-collision side rule against the earliest oncoming or crossing body, with the side kept per pair.
- **Contact.** One position-based solver after every unit moved: Jacobi iterations over contact pairs (`iterations`
  21), shares from the push table, and `settle_on_terrain` as its terrain step, then a hard pass for enemies and
  fixed bodies.
- **The concave.** An attacker blocked by its own line takes a free slot on its weapon-range ring (D-γ). Allies may
  nudge an engaged melee unit along its ring (D-δ).
- **Routes.** Navigation mesh, triangle A*, radius funnel and group lanes. The route-following layer
  (`movement/locomotion.rs`: `drop_passed_waypoints`, `route_is_usable`, `propose_step`, `next_waypoint`,
  `step_toward`) sits between the route and the intent. Wall clearance WP2 and WP3 work only in that layer.

### 2.4 Work in flight, and the files it holds

| Work | Branch or plan | Files that matter here | Schema |
|---|---|---|---|
| Hangar commands (B-230) | `hangar-commands` (plan `2026-12-01-death-spawns-and-hangar-commands` part B) | `hangar/{mod,phase,commands}.rs`, `entity.rs`, `economy/mod.rs`, `world/commands.rs`, `player_view.rs`, `checksum*`, `sim_types/src/{commands,player_view,lib}.rs`, `units.ron`, client HUD and `battle_pipeline/{commands,status}.rs`, goldens | 63 (provisional) |
| Minimap WP3, WP4, WP6 | `minimap-wp3` | Client minimap and HUD, `sim_core/src/world/{presentation,snapshot,vision}.rs`, `player_view.rs`, `sim_types/src/player_view.rs` | None |
| Missile throws and escorts | plan `2026-11-27-missile-throws-and-escorts` (branch `missiles`) | `sim_types/src/weapon.rs`, `combat_resolution/missile_flight.rs`, `world/spawns.rs`, `checksum*`, `units.ron`, `structures.ron`, goldens | 64 (provisional) |
| Diagonal cliff walkability (B-251) | plan `2026-12-02-diagonal-cliff-walkability` | `sim_map` (`diagonal.rs`, `navmesh/mod.rs`, `pathfinding.rs`, `traversal.rs`, `grid.rs`, `validation.rs`), `movement/geometry.rs`, `scenario.rs`, `checksum*`, goldens. Its WP2 moves the showcase worlds (24 cut cells on `showcase_canyon`) | 65 (provisional) |

---

## 3. Sources and the survey

### 3.1 Wall clearance (WP-W2, WP-W3)

The survey of wall-clearance §3 stands: the radius funnel (Demyen and Buro 2006), Recast/Detour's corridor
visibility re-check (`dtPathCorridor::optimizePathVisibility`), Reynolds' path following and pure pursuit (Coulter
1992, CMU-RI-TR-92-01, **verify** the report number). No StarCraft II value changes. B-241 and B-242 are defects of our
own rules (Q0051).

### 3.2 B-209

5.0.14 `Colossus` carries the `Collide` flags `Colossus`, `Structure` and `Flying` only (`liberty` UnitData:4066–4068).
Small ground units therefore walk beneath it and it steps over them, as plan `2026-11-25-collision-classes` §2 sets
out. The data line authors `collision_class: Some("tall_walker")` on the colossus analogue. Structures still meet it
through their footprints (plan `2026-11-18-structure-contact`: structures are no bodies, only the footprint cut). Air
units do not touch it (B-211, Q0114). Wall contact keeps `probe_permits` and the settle (plan
`2026-11-11-contact-and-missiles` D-2, D-3). None of that changes.

### 3.3 B-229: what `CWeaponStrafe` says

Game data of SC2GameData `5444e12f13` ("SC2 5.0.14.94342"), the copy the carrier plan used (S1 there):

| # | Source | What it gives |
|---|---|---|
| T-1 | `core` WeaponData:40–44: `<CWeaponStrafe default="1">` with `LoiterInnerRadius 2`, `LoiterRadius 4` | The strafe's two parameters and their defaults [DATA] |
| T-2 | `liberty` WeaponData:626–637: `CWeaponStrafe id="InterceptorBeam"`, `Range 2`, `Arc 19.6875`, `Period 3`, no loiter field (so the defaults of T-1), `TeleportResetRange 0` | The interceptor's strafe uses loiter radii 4 and 2 [DATA, INF from the defaults] |
| T-3 | `liberty` UnitData:3544–3604: `Interceptor` `Speed 7.5`, `Acceleration 1000`, `TurningRate` and `StationaryTurningRate 999.8437`, `Radius 0.25`, `Mover Fly`, `Collide FlyingEscorts` | It turns almost at once (55.99° a tick in the catalog row) and keeps top speed [DATA] |
| T-4 | `voidmulti` WeaponData:306–337, `balancemulti` WeaponData:279–310: the unused `InterceptorBeamAA` and `AG` variants, also `CWeaponStrafe` | No loiter override in any layer [DATA] |
| T-5 | Carrier plan S11, S19 and D-6: launch at 8, leash 12, members follow the Carrier's target | Unchanged here [DATA, EXT] |

**What the data does not settle (verify in WP-I0).**
- Whether the loiter radii are measured centre to centre or edge to edge. Weapon ranges are edge to edge
  everywhere in this codebase (`within_band`). D-S2 takes edge to edge, so the inner radius 2 coincides with
  `Range 2`, and a pass begins as the member comes into range.
- The exact path. The editor's field names say the strafer flies out to the loiter radius and turns back no nearer
  than the inner radius.
- Whether `CWeaponStrafe` fires on the move. A strafe cannot work otherwise, so D-S4 sets
  `AllowedMovement::Moving` on the interceptor's beam [INF].

WP-I0 reads the editor documentation and community descriptions (Q0008 allows outside sources) before WP-I1 starts.
A source that contradicts D-S2's pass shape is a stop for an amendment (stop rule I-1), not an implementer's choice.

**Survey (owner, 2026-11-20: survey first; simpler deviations allowed).**
- (a) **Loiter-point passes:** fly at the target, and on coming into range fix an exit point on the loiter circle
  straight beyond it; fly there, then turn back. This is a point-goal per pass that reuses the air walk, and it needs
  one hashed point.
- (b) **Orbit strafing** on the loiter circle, a tangent pursuit as in flight-sim AI. It does not fly through the
  target, which T-1's inner radius and the game's look both say it does.
- (c) **Reynolds' "fly-by" seek with overshoot**, steering through the target at speed and letting the turn rate
  decide the loop. Our interceptor turns 56° a tick, so the loop would collapse to a reversal on the spot and the
  loiter radius would play no part.
- **Adopted: (a).** It is the simplest of the three that uses both data radii. It needs no new steering, since the
  member aims at a point as any air walk does. Simplification recorded: the turn back is the hull's turn at its
  authored rate, with no banked arc.

### 3.4 B-247

5.0.14 `CAbilTransport` sets `AllowSmartCmd 1` (`core` AbilData:1192–1204; rallies plan S3): a transport's own smart
command on a unit loads it, and the transport flies to it. Whether the passenger keeps its orders is not in the
data; the rallies plan WP-D1 took "keeps its orders" [INF, **verify**], and so does this plan. WP-T1 checks whether
`CAbilTransport` names a load range (`core` AbilData:1192–1204 and `liberty` AbilData:1478–1498). If it names one
that differs from `BOARDING_REACH` (1.0, edge to edge, `transport/orders.rs`), that is filed as a bug row and not
changed here.

---

## 4. Rules for every package (binding)

### 4.1 No redesign round (owner, Q0147's stop rule)

- **Not edited by any package:** `movement/solver.rs`, `movement/contact.rs`' pair rules and shares,
  `movement/intent.rs`' side rule, `movement/collision.rs`, `steering.rs`, `movement/ring.rs`, the `contact` and
  `gated` sections of `movement_rules.ron`, and the push table.
- `contact.rs`' `probe_permits` may be **called** (WP-W2, WP-W3 do), never changed.
- A package whose failure traces to a cause in those files records a **bug row** with the trace and stops (stop rule
  G-1). It never changes them, and it never adds a constant, tolerance or threshold chosen after a trace (charter
  §1.1; wall-clearance §7 rule 6).
- A single-cause bug fix in those files is still possible under charter §6, as its own short note, if the owner asks
  for it. It is not part of this plan.

### 4.2 The owner's contact rules (hard checks, under `Solver`)

`Solver` does not keep two of them today (B-225, B-193). So they are checked as "no worse than base", except Hold
Position, which `Solver` keeps exactly. They are measured with `sim_fixtures::trace::contact_checks`, the meter
`Gated` WP0b used to measure B-225 under `Solver`. The exclusions are its Amendment 3b ones: spell displacement such
as Abduct in battle 37a, and spawn placement in battle 20.

| ID | Check | Where | Rule |
|---|---|---|---|
| **H-S1** | Hold Position units moved by any body (H-1 holding) | matrix (24 seeds), harness `hold-line`, crowd scenes, showcases | **0**, as on base outside the exclusions |
| **H-S2** | Attackers moved by allies outside their weapon band (B-225's count, H-1b out of band) | matrix, harness `surround-moving` and `enemy-press`, clashes | Not above base beyond noise |
| **H-S3** | Engaged units moved by enemy contact (B-193's figure, D-SHOVE-E `*_shove_e`; harness `enemy_moved_ticks`, and per-scene `shove_e` once WP-H3 merges; read as Amendment 5 A5.3) | matrix, harness `enemy-press`, clashes | Not above base beyond noise |

"Beyond noise" means the candidate's per-seed mean lies outside the base's 95 % bootstrap interval of the mean (2,000
resamples, seed 7), on the worse side, as `Gated` §6.1 defines it.

### 4.3 Arms

- **S**, the shipped catalog (`contact.pipeline: Solver`), is the only arm judged.
- **L** (`--pipeline legacy`) is run where the instruments already run it, and reported. Its existing tests must stay
  green.
- **`Gated`** is not played. Its existing tests (`*_under_gated` in `contact_solver_tests.rs` and the rest) must stay
  green.
  - A package that turns one of them red without touching a `Gated` code path reports it. The orchestrator decides
    by amendment whether the test asserted latent behaviour that no longer matters (Q0150).
  - Until Q0150 is answered, the package does not delete or `#[ignore]` the test.
- R and G of `Gated` §6.1, and the `Gated` scripts' arm catalogs `{R,G}-*`, are not used.

### 4.4 Base and re-base

- A measured package's **base** is `main` at the commit its branch is cut from, built from a clean export into a
  fresh target directory.
- If `main` moves simulation code while the package is open, the package merges `main` and re-runs the base's
  instruments once on the merged base. Byte identity of what it measures means no re-measure, as wall clearance did
  for `e5ebc043`. The result is recorded in the evidence.
- A world-moving merge from in-flight work (diagonal WP2, hangar commands, missiles WP2a and WP2b) therefore costs one
  base re-measure, never a re-design.

### 4.5 Seeds

Development seeds are those of wall-clearance §6.4 and Amendment 1, and of collision-classes §7.2. Held-out sets are
registered now and each is run once, only to confirm a direction. Nothing is tuned or widened from them.

| Set | Package | Showcases (both scenarios) | Harness | Matrix (the tool's non-record seeds) | Crowd scenes |
|---|---|---|---|---|---|
| **HB** (wall-clearance §6.4, unused) | WP-W3 | 1,025–1,048 | 9,201,001–9,202,000 | 93rd–116th | HB-crowd 1,009–1,016 |
| **HC** (new) | WP-W2 | 1,049–1,072 | 9,202,001–9,203,000 | 117th–140th | 1,017–1,024 |
| **HD** (new) | WP-C1 | — | — | 141st–164th, every battle | — |

- **Never run here:** `Gated`'s acceptance seeds (300,001–301,000) and held-out sets (9,100,001–9,101,000; the 45th–68th
  matrix seeds), and HA (spent on wall-clearance WP1).
- The collision-classes plan's held-out set (21st–44th) is not reused. Whether another plan read it since is not
  recorded, so HD replaces it.

### 4.6 Goldens and schema

- **One golden re-record per behaviour package.** It covers `golden_replay` and `golden_replay_orders` in native
  debug and release, and is checked on `wasm32-wasip1` release and debug with `wasmtime --dir=<real tree path>`.
  `DEFAULT_SANDBOX_CHECKSUM` is re-recorded only if it moves.
- **The header** names this plan, the WP, the first changed checkpoint, and the entity and tick with what the rule
  did. It ends with the rule-off proof (H-W4).
- **A schema step** (WP-W3, WP-I1, WP-T1) first proves the new state present but unencoded at the old number. Both
  goldens and the sandbox must reproduce on the four builds, 8 of 8 plus the sandbox, as the death-spawns and missile
  plans do. Then the schema takes the **next free number at merge**, re-records, and moves the schema doc line in
  `checksum.rs` and the schema-byte tests.
- Today's provisional order is 63 hangar, 64 missiles, 65 diagonal walkability. The packages here follow in merge
  order. The number is fixed at the merge, never at the branch cut.

### 4.7 Throughput and cost (Q0124 (a))

- **Floor.** Every scenario of `cargo bench -p sim_core --bench throughput` must run at **at least 50 ticks/s under
  S**. The tightest is the canyon, at 80 ticks/s at the solver's WP6 (`DESIGN.md` §5).
- **Measurement.** By `perf stat -e instructions:u`, three runs, under the gate lock. A wall-clock figure is of record
  only at a load below 8, as `Gated` §7 required; otherwise it is projected from instructions against the last
  figure of record.
- Each package states its predicted change before measuring (§7). A measured cost above the prediction is explained
  in the evidence; **the floor binds**.

### 4.8 Battles and claims (charter §8, Q0103)

- **The close-battle list** is `Gated` WP0b's frozen list (evidence `2026-11-27-gated-movement` §3.3): 8, 9b, 10, 11a,
  14, 21, 22a, 26, 27, 28, 31, 32, 33, 35, 36a, 36b, 37a, 37b, 38a, 38b, 39a, 39b, 42. This is Class R, and every other
  battle is Class D. The list is not recomputed.
- **A moved battle** gets a first-difference trace of one moved seed: the tick, the entity and the rule that acted.
- **A flipped winner** follows wall-clearance §6.6:
  - a broken trace (standing with room, oscillation, a wedge entered, a corner cut, a hard check) is a bug and a
    stop;
  - a clean trace in Class R is restated, with a fixture comment citing AGENTS.md §8, Q0103, this plan and the
    mechanism;
  - a clean trace in Class D whose claim is a StarCraft II fact goes to the owner, and the battle carries the
    package's bug as `known_bug` meanwhile;
  - a clean trace in Class D otherwise is restated.
- **Battle 28** keeps `known_bug: Some("B-192")`. A change of its verdict is traced and reported.

### 4.9 Process (charter §4, §7)

- **Tests and gates.**
  - Red tests come first on the package's base, with the red run recorded in the evidence.
  - The implementation agent hands back after `cargo gate quick` and the tests its change needs. A verifier agent
    runs `cargo gate package` on the final tree, and the orchestrator runs `cargo gate merge`.
- **Builds and disk.**
  - Each worktree builds into `CARGO_TARGET_DIR=/home/spacescuffle/cargo-target/<worktree-name>`.
  - Scratch material lives under `~/scratch/movement-on-solver/<wp>/`.
- **Locks and memory.**
  - Every workspace `cargo test` and every measurement runs under `flock ~/scratch/gate.lock`, one at a time across
    worktrees.
  - Heavy runs start only within the memory headroom of `docs/guides/gpu-and-disk.md`: the slice's anonymous memory
    below about 56 GiB.
  - At most two building agents run at once, counting the in-flight work's.
- **GPU.** WP-T1's client steady-state tests and any capture take the physical GPU per command through `with-gpu-lock`
  and `gpu_run.rs`, never for a session.

---

## 5. Work packages

Sizes: XS under half a day, S at most one day, M two to three days.

### WP-R0: this plan and its records (XS; docs; this commit)

- This plan, its row in `docs/plans/README.md`, and Q0148 to Q0150.
- `DESIGN.md` §4: B-209, B-229, B-241, B-242 and B-247 point to this plan.
- Amendments that point here: wall-clearance Amendment 3, collision-classes Amendment 1, carrier-interceptors
  Amendment 1 and rallies Amendment 2.

### WP-W2: the held leg is the step's too, on `Solver` (S to M; B-241)

**Base.** `main` with `docs-train-3` merged (the freeze lifted) and, preferably, diagonal walkability WP2 merged
(§8). The order follows the diagonal plan's own rule §8.3: if diagonal WP2 has not merged within five working days of
the freeze lifting, WP-W2 goes first, and its evidence hands the diagonal package the list of measured worlds it
moved.

**Code.** Re-apply `496bd00d` (wall-clearance D-2, items 1 and 2):
- `route_is_usable`'s first-leg test `permits_segment(position, first)` becomes `probe_permits(…, position, first)`;
- `propose_step`'s refusal test `!permits_segment(actor.position, next)` becomes `!probe_permits(…, next)`;
- the doc comments of `496bd00d` and `78148bd8` come with them.

Nothing else changes: no constant, cadence or state. The cadence is `ROUTE_CHECK_PERIOD` (8), the re-plan rate
`REPATH_COOLDOWN_TICKS` (12), and the held-leg bound 19 ticks (wall-clearance §4.6).

**Red first.** On the base, the four `route_following_tests.rs` tests now `#[ignore]`d for WP2 lose their `#[ignore]`.
- `a_body_pushed_off_its_leg_replans_before_it_reaches_the_corner` and
  `a_refused_step_whose_leg_the_disc_cannot_walk_drops_the_route` must be red on the base. Their scenes end the
  re-search cooldown first, as on `wall-clearance-plan` (evidence `2026-11-29-wall-clearance` §WP2).
- The narrow-gap and fresh-route guards are green on base and package.

**Acceptance (pre-registered; wall-clearance §6 with the arms of §4.3).**

| Kind | Item | Rule |
|---|---|---|
| Target | M-5b per held leg on the nine showcase seeds of both scenarios and the crowd scenes (seeds 1 to 8, all 18 geometry and size cells) | No held cutting walk leg longer than 19 ticks. The meter's episode across a re-search is reported (D-2 item 5; earlier run: up to 28) |
| Target | The case-A scenes | The two red tests pass |
| Target | Rhino beetle 13 on the default seed, ramp W, ticks 100 to 160 | No M-3 reversal, if the base still shows case A there. A base without case A at that place is recorded, and the target falls back to the per-leg bound |
| Hard | H-W1 | No unit-tick deeper than 2.4 × 10⁻⁵ (wall-clearance §4.6) |
| Hard | H-W2 | The overlap meter's deeper unit-ticks on the nine showcase seeds at most the base's. The plan text said 0, but its base was not 0, and WP1 was read this way; the clarification is recorded here before any new run |
| Hard | H-W3, H-W4, H-W6 | As wall-clearance §6.2: determinism on four builds; the rule off reproduces the base byte for byte; give-ups at most base + 1 per showcase seed, matrix totals at most the base's |
| Hard | H-S1 to H-S3 | §4.2 |
| Hard | The zig-zag guards `solver_pipeline_tests::the_canyon_march_has_no_zig_zag_under_the_solver` and `collision_and_immobility_tests::battlefield_bubble_trajectories_are_smooth_without_micro_jitter` | Green as they stand, **unless Q0148 is answered (a)**; then D-W2a below |
| Not worse | M-1 to M-4 per region on the 33 paired showcase seeds and per crowd cell; route boxes; harness step rule (S, seeds 1 to 1,000, all 13 families and the mirror) | Wall-clearance §6.3 and Amendment 1, item 2: read on the crowd scenes together with the showcases, never on the showcase alone |
| Battles | Matrix (24 seeds), battles 31 and 33, the clashes | §4.8 |
| Held-out | HC, once | No contradiction of a development direction |
| Cost | Prediction | The earlier run measured canyon S +2.71 % instructions (search +0.70 G Ir, about 700 re-searches; `probe_permits` +0.23 G) and the flat rows +0.13 % to +0.45 %. Predicted the same within ±1 percentage point. The floor binds |

**D-W2a: the guards split, only under Q0148 (a).**
- Each of the two guards asserts zero zig-zags of the unit's **own step**: consecutive `SimWorld::proposed_step`
  directions turning more than 8° each way on consecutive ticks, with the guards' existing window, seed, thresholds
  and sign rule unchanged. Achieved-velocity zig-zags whose proposals do not zig-zag are contact bumps. They are
  counted in the test, printed with `eprintln!`, and judged elsewhere: the harness T1 zig-zag figures (M1, M1-hi),
  not worse beyond noise.
- **Why this is no tolerance.** The guards were written for steering zig-zags. The canyon guard's own doc says its
  zig-zag "was traced to the parked-corner aim (L24) reading a body beyond the legacy reach", which is a proposal
  defect. Contact-caused and proposal-caused reversals are already split this way by plan
  `2026-11-19-crowd-edge-steering` D-5.
- **The split must still catch what it was written for.** A scratch build (never committed) reintroduces the L24
  reach (the parked-corner aim reading the side rule's wider neighbour list, **verify** the exact mutation against
  `parked_on_corner`'s reach). The own-step assertion must fail on it. If it does not, D-W2a is void and WP-W2 waits
  as under (b).
- **A residual own-step zig-zag** on a unit WP-W2's rule did not act on is traced. If it comes from steering or the
  side rule, it is a `Solver` bug row and a stop (G-1), not a waiver.

**Expected outcome from the earlier run** (wall-clearance evidence §WP2, on an older base):
- the targets hold, and every showcase battle ends earlier;
- the block is better beyond noise, and the ramp W channel worse (M-2 144 → 161, M-4 26.0 → 29.3);
- deeper unit-ticks 2 → 4 on the nine seeds, which fails H-W2 as clarified;
- the two guards red;
- only battle 40 moves in the matrix, with no flip.

So under the default (b), WP-W2 is likely to stop again. Its figures then go to Q0148 as an addendum, and the owner
may answer (a) without a re-run.

**Under Q0148 (a)** the mixed figures (H-W2 above base, ramp W worse) are recorded with traces and do not stop the
package, as Q0137 (a) did for WP1. H-W1 (the depth bound), H-W3, H-W4, H-W6, H-S1 to H-S3, the targets, the harness
step rule and the battle rules still bind.

**Records.** Golden re-record (§4.6; no schema). Evidence `docs/evidence/2026-11-29-wall-clearance.md` §WP2 on
`Solver`. B-241 fixed, or open with the figures.

### WP-W3: route-line following near walls, the whole-arc hand-off (M; B-242)

**Base.** `main` after WP-W2 merges, or after WP-W2 stops (WP3 needs neither WP1 nor WP2, wall-clearance §7
rule 6). Base figures: the meter on 33 seeds, the crowd scenes, the harness, the matrix and the cost attribution, run
once.

**Design.** Wall-clearance D-3 unchanged:
- `MovementMemory::leg_from: Option<SimVec2>` (world units, hashed), set in `adopt_route` and `pass_waypoint`, and
  cleared in `drop_route` and `finish`;
- a new module `movement/route_line.rs` holds the projection and the look-ahead;
- the look-ahead `L` is this tick's step budget, which never overshoots the line (wall-clearance §4.6), triggered only
  while the body's clearance is below `CORNER_SAFETY_MARGIN`;
- `drop_passed_waypoints` hands an arc run off only as a whole, at `min(r + ARC_CHORD_DIP, c(p) − WALL_PROBE_SLACK)`.

The aim feeds `step_toward` and `Solver`'s intent exactly as a waypoint does today. No intent, contact or steering
code changes (§4.1).

**Red first.** Wall-clearance §8 WP3's list:
- the `route_line.rs` unit tests, including no-overshoot over a grid of `d` and `s`;
- `a_body_pushed_onto_a_wall_returns_to_its_route_line`;
- `an_arc_is_handed_off_only_as_a_whole_and_never_at_less_than_the_funnels_clearance`;
- `a_body_in_open_ground_aims_at_its_waypoint_as_before`;
- `a_rounding_held_by_a_parked_body_keeps_its_arc`;
- `leg_from`'s encode and decode test in `checksum_state_tests.rs`.

**Acceptance.** Wall-clearance §6.3 WP3, under S:
- **Directional claims.** In the central block and both ramp channels, M-2 and the longest episode fall beyond noise
  on the 33 paired showcase seeds **and** per geometry on the crowd scenes' development seeds. M-1 does not rise.
  M-5a stays at its decision-time count of 0, and M-5b within 19 ticks.
- **Hard checks.** H-W1 to H-W4, H-W6 and H-S1 to H-S3.
- **The zig-zag guards** as WP-W2 states them, under Q0148's answer.
- **The rest.** Not worse beyond noise as WP-W2; the battle rules of §4.8; HB run once.
- **Schema.** Next free at merge, with §4.6's proof.
- **Cost.** One `wall_contact` at `r + m` per walking unit-tick: about +0.4 % on the canyon (wall-clearance evidence,
  cost attribution), unless shared with the settle's query under a `// PERFORMANCE RATIONALE:` block. The floor
  binds.

**Stop.** Wall-clearance §7 rules 1 to 8 and 10, with §4.1 here in place of rule 9 (sequencing). WP3 failing twice
under Q0134 (a) sends the figures to the owner as a Q0134 addendum (rule 8). A wider margin (WP4) or wall-aware
steering is then the owner's call, judged first on the crowd scenes (wall-clearance Amendment 1, item 3).

**Records.** Golden re-record. Evidence §WP3. B-242 closed under Q0134 (a)'s wording ("units still touch walls
briefly in a crowd"), or open with the figures. The addendum to plan `2026-11-09-sc2-pathfinding` (Amendment 3,
item 2a's lead closed).

### WP-C1: the colossus walks over small ground units, on `Solver` (S; data; B-209)

**Base.** Today's `main`, which ships `Solver`. No movement file is touched, so the package does not wait for
`docs-train-3`. A later merge to `main` that moves battle 26 or a colossus world triggers §4.4's re-measure.

**Change.** Re-apply `d0c67ceb`:
- the colossus analogue's `collision_class: Some("tall_walker")` and its comment in `assets/catalog/units.ron`;
- the tests A-11 and A-12 in `crates/sim_core/tests/collision_class_tests.rs`.

The data line was reverted from `main` after WP3 parked. If the merge with in-flight `units.ron` rows conflicts, it
is resolved by hand.

**Measure first, merge second.** The checks are the collision-classes plan's, unchanged:
- **B1 to B9** (§7.2), against the fresh base on 24 seeds, with the same probes (`~/scratch/collision-classes/` (a)
  and (b); the scripts are reused by path);
- **one cause** (stop rule 4): only worlds with a colossus analogue move, and each first difference is a pair, a
  steering neighbour or a ring blocker removed between it and a ground body;
- **battle 26** is Class R. It is restated if it moves with the checks holding, citing AGENTS.md §8, Q0103, this
  plan and B-209;
- **every other world** stays byte-identical. That covers the harness (no colossus), battles 31 and 33, the
  showcases, the goldens and the sandbox (§7.5 there);
- **H-S1 to H-S3**;
- **HD** run once at the end;
- **throughput** as collision-classes §11: within its budget, and the floor binds.

**Merge rule.**
- **Every check holds:** WP-C1 merges. That is Q0117 (b)'s own condition, switching on cleanly without a crowding
  regression.
- **B4, B6 or B7′ fail again as on 2026-11-25** (prediction: they do, since B-219 is unchanged): WP-C1 stays parked
  on its branch with the figures, and Q0149 decides.
  - **Under Q0149 (a)**, B4, B6 and B7′ are reported. Each needs a trace showing its cause is friend packing among
    the zerglings beneath the colossi, which is B-219. B-219's row gains the battle 26 figure.
  - B1 to B3, B5, B8 (standing while able to fight) and B9 (no cross-class correction) still bind.
  - B8 or B9 failing is broken behaviour and a stop under every answer.

**Records.** B-209 fixed (WP-C1's commit), or open with the figures. The collision-classes plan's `## As built` WP3
row. The evidence section `docs/evidence/2026-11-25-collision-classes.md` §5, "On `Solver` after the redesign".

### WP-I0: strafe sources and census (XS; docs and scratch; can start now)

1. **Sources.** The verify items of §3.3: the editor documentation's descriptions of `LoiterRadius` and
   `LoiterInnerRadius`, how they are measured, the pass shape, and firing on the move. The outcome is recorded in
   the evidence `docs/evidence/2026-12-03-interceptor-strafe.md` (new). A contradiction of D-S2 stops for an
   amendment before WP-I1 (stop rule I-1).
2. **Census.** Every measured world and test that launches a hangar member: `hangar_tests.rs`, the throughput hangar
   row, the client skirmish stage log, and the showcases (**verify**: no Carrier analogue). Only these may move in
   WP-I1.
3. **Baseline.** The hangar row's instructions, and per-member strike intervals in `hangar_tests.rs`' scenes,
   hovering.

### WP-I1: interceptors strafe (M; `sim_types`, `sim_core`, data; B-229)

**Base.** `main` after hangar commands (`hangar/`, `entity.rs`, `units.ron`, `checksum*`) and missiles WP1
(`sim_types/src/weapon.rs`, `checksum*`) have merged, and after WP-I0.

**Design.**
- **D-S1. Data.** `WeaponSpec::strafe: Option<StrafeSpec>`, serde default `None`, where
  `StrafeSpec { loiter_radius: SimScalar, loiter_inner_radius: SimScalar }` is in world units, measured edge to edge
  as weapon ranges are.
  - Validation, with a typed catalog error: `0 < loiter_inner_radius ≤ loiter_radius`, and `strafe` only on a weapon
    whose unit is `MoverType::Air` (a ground strafe would need routes, which nothing in 5.0.14's shipped data asks
    for).
  - The `saucer_interceptor` beam gains `strafe: Some((loiter_radius: 4.0, loiter_inner_radius: 2.0))`, citing T-1
    and T-2, and `allowed_movement: Moving` (D-S4).
- **D-S2. The pass.** While the front order is `AttackTarget { target }` and the weapon against the target carries a
  strafe, the pursuit stage hands the motion to `movement/strafe.rs` (new) instead of `Pursuit::aim_if_in_range`.
  That module keeps one hashed field, `MovementMemory::strafe_exit: Option<SimVec2>`:
  - **No exit:** the goal is the target's tick-start position (`pursued_motion`). When the edge separation falls to
    at most `loiter_inner_radius`, the exit is fixed at `t + u · (loiter_radius + r_m + r_t)`, where `u` is the unit
    direction from member to target at that tick (`movement/math.rs` `direction`; the member's heading if the two
    centres coincide).
  - **With an exit:** the goal is the exit. The pass ends when the member reaches it within this tick's step, and the
    exit is cleared. The next tick aims at the target again.
  - **Speed:** top speed throughout, with no braking onto a strafe goal. The turn is the hull's authored rate through
    the existing facing gate.
  - **Ending:** the field is cleared whenever the front order changes, as on a leash return, a dock or the target's
    death (D-6 of the carrier plan unchanged), and whenever the target is no longer valid.
- **D-S3. What does not change.** The leash, return, dock, launch and death rules (carrier plan D-6 to D-9), the
  `flying_escorts` class (members touch only members), acquisition, and every unit whose weapon has no strafe. The
  air walk is the one every air unit uses, so no route, steering, intent or contact code changes.
- **D-S4. Firing.** A strafe can only fire on the move, so the beam's `allowed_movement` is `Moving` [INF, **verify**
  in WP-I0]. The weapon phase's band and engaged-arc tests are unchanged. A member fires while it closes on the
  target within its band and arc, and holds fire while it flies away.

**Red first** (`crates/sim_core/tests/strafe_tests.rs`, new; unit tests in `movement/strafe.rs`):
- **I-A1.** A launched member attacking a still target never has zero velocity for more than
  ⌈180° ÷ turn rate⌉ = 4 consecutive ticks while its target is valid.
- **I-A2.** Over 1,000 ticks against a still target, its edge separation alternates between at most
  `loiter_inner_radius` and at least `loiter_radius − one step`. At least ⌊1,000 ÷ T_pass⌋ − 1 passes are counted,
  where `T_pass = ⌈2 · (loiter_radius + r_m + r_t) ÷ speed⌉ + 4` is derived and stated in the test.
- **I-A3.** Every strike happens with the target within the weapon's band and engaged arc.
- **I-A4.** No two consecutive strikes are more than `period + T_pass` ticks apart against a still target: a ready
  weapon fires on the next pass.
- **I-A5.** A weapon without a strafe behaves byte for byte as before (the existing hangar tests run with the field
  `None`).
- **I-A6.** `strafe_exit` is encoded and decoded, and it is cleared on an order change and on leash.
- **Catalog.** `StrafeSpec` validation errors (typed), RON round trip, and `runtime_catalog_tests.rs` (the strafe is
  authored data).

**Acceptance.**
- I-A1 to I-A6 and the existing `hangar_tests.rs` green.
- Every world of WP-I0's census outside the hangar tests and rows is byte-identical. That covers the matrix,
  harness, showcases and goldens, apart from the schema step's encoding.
- The schema step with §4.6's proof.
- The hangar throughput row's instructions change by at most the measured share of member motion. It is predicted
  under +1 %: about 6.6 launched members a tick, each one more goal computation. The floor binds.
- **The strike rate is reported, not judged.** It is predicted to fall by 0 to 25 % against hovering, because a ready
  weapon may wait for the next pass. That is the game's behaviour, if D-S2 is its pass.

**Records.** B-229 fixed. Q0130's resolution gains a line that the strafe was built. Carrier plan `## As built` row.
Evidence.

### WP-T1: a transport picks up its own ground unit (M; `sim_types`, `sim_core`, `client`; B-247)

The rallies plan's WP-D1, re-planned against today's code. It needs **no movement file**.

**Base.** `main` after hangar commands merges, since both edit `sim_types/src/commands.rs`, `entity.rs`,
`economy/mod.rs`, `world/commands.rs`, `checksum*` and the client's `battle_pipeline/commands.rs`.

**Design.**
- **The order.** `UnitOrder::LoadUnit { passenger: EntityId }`, appended after the last variant so every existing tag
  keeps its number. It is the carrier's `Load` with a unit target (S3 of the rallies plan).
- **Admission** (`world/commands.rs`, typed `TransportAdmissionError` rows):
  - a completed, mobile carrier of the player with free capacity for the passenger's slots;
  - a live, unloaded, uncarried, own ground passenger that `admit_load` would accept for this carrier.
- **The walk is a task.**
  - `Entity::has_task_order` gains `LoadUnit`, and the economy's task dispatch calls
    `step_load_unit(carrier, passenger)` (`transport/orders.rs`). That step mirrors `step_load`: it ends the task if
    the passenger is gone, loaded or another's; it loads through `load_transport_prevalidated(passenger, carrier)`
    within `radii + BOARDING_REACH`; it ends on a full carrier ("remove the move command", rallies S6).
  - Otherwise it keeps the carrier's task goal on the passenger, as `pursue_carrier` does the other way round: it
    re-aims when the passenger moves more than `BOARDING_REACH` from the goal. An air carrier aims at the passenger's
    position, clamped into its domain. A ground carrier, which nothing ships, aims at `approach_cell`, as
    `pursue_carrier` does. Both are tested with a test-catalog edit.
  - `walking_goal`'s existing arm (`Some(_) if actor.has_task_order() && actor.task.goal.is_some()`) walks it. **No
    file under `movement/` is edited.** The commit message lists `git diff --stat` to show it, and a needed movement
    edit is stop rule T-1.
- **The passenger keeps its orders** [INF, **verify**, §3.4].
- **The right click** (`client` `battle_pipeline/commands.rs`, `smart_plan`'s friendly rows): a carrier member
  right-clicking an own ground unit takes `LoadUnit` before `Follow { Move }`. That follows rallies S3 and S5: after
  `MedivacHeal`, which does not exist here.
- **Schema.** The new tag is hashed: next free at merge, with §4.6's proof. Unreachable in the goldens, so every
  checkpoint reproduces with the tag unencoded.

**Red first** (`crates/sim_core/tests/transport_pickup_tests.rs`, new):
- each admission refusal;
- pickup of a standing passenger and of a walking one;
- a full carrier ending the order;
- a passenger that dies or boards another carrier meanwhile;
- the ground-carrier path under a test catalog;
- a queued `LoadUnit` after a `Move`.

On the client side: the right-click row (`battle_context_order_tests.rs`), and a P-6-style steady-state variant
(`sync_steady_state_tests.rs`) and valgrind pair (`sync_allocation_count_tests.rs`, run exclusive) with a pickup in
flight.

**Acceptance.**
- The tests above green.
- Every measured world byte-identical apart from the encoding, since no scenario issues `LoadUnit`; the client
  skirmish stage log identical.
- Throughput unaffected, run once within 3 % of instructions (rallies plan P-8's method).

**Records.** B-247 fixed. Rallies plan `## As built`: WP-D1 done here. Its README row, `Partly done` → `Done` if
nothing else remains.

### WP-R9: bookkeeping (XS)

- This plan's `## As built`, its README row, and `DESIGN.md` §5's throughput figures if any row moved.
- The showcase storyboard (`assets/captures/showcase.ron`) is re-checked only if a scene's frame moved. A render
  takes the GPU lock per capture (`docs/guides/gpu-and-disk.md`).
- Q0148 to Q0150 resolutions carried out and moved to `closed/` as they are answered.

---

## 6. File ownership

Files outside a package's row are not edited by it. "After" names the in-flight work that must merge first because
it holds the same file.

| Package | Files | After |
|---|---|---|
| WP-R0 | this plan, `docs/plans/README.md`, `DESIGN.md` §4 (five rows), Q0148 to Q0150, the four plans' amendments | — |
| WP-W2 | `crates/sim_core/src/movement/locomotion.rs` (`route_is_usable`, `propose_step`, their docs), `crates/sim_core/tests/route_following_tests.rs`, under Q0148 (a) also `solver_pipeline_tests.rs` and `collision_and_immobility_tests.rs` (the two guards only), goldens, `DEFAULT_SANDBOX_CHECKSUM` if moved, wall-clearance evidence, `DESIGN.md` §4 | `docs-train-3`; diagonal WP2 (goldens, showcase worlds) by §8 |
| WP-W3 | `locomotion.rs` (`next_waypoint`, `drop_passed_waypoints`, `MotionProposal::{adopt_route, pass_waypoint, drop_route, finish}`), `movement/route_line.rs` (new), `movement/mod.rs` (module line), `entity.rs` (`MovementMemory::leg_from`), `checksum.rs`, `checksum/encoding.rs`, `crates/sim_core/tests/{route_following_tests,checksum_state_tests,golden_replay_tests}.rs`, goldens, sandbox, evidence, `DESIGN.md` §4 and §5, plan `2026-11-09-sc2-pathfinding` (addendum) | WP-W2 (same functions' neighbours, goldens); hangar commands and missiles WP1 if they hold `entity.rs` or `checksum*` open at the same time (merge one at a time) |
| WP-C1 | `assets/catalog/units.ron` (the colossus row only), `crates/sim_core/tests/collision_class_tests.rs`, `crates/sim_core/tests/fixtures/matchup_matrix.ron` (battle 26's restatement only), collision-classes evidence and plan, `DESIGN.md` §4 | Nothing to start. `units.ron` rows of hangar commands and missiles WP2a/2b merge by hand; battle 26 has none of their units |
| WP-I0 | evidence `2026-12-03-interceptor-strafe.md` (new), scratch | — |
| WP-I1 | `crates/sim_types/src/weapon.rs` (`StrafeSpec`, the field), `crates/sim_core/src/catalog/strike_validation.rs` (validation; **verify** the right validation module), `movement/strafe.rs` (new), `movement/mod.rs` (module line), `locomotion.rs` (the pursuit hand-off at `aim_if_in_range`'s call site only), `entity.rs` (`MovementMemory::strafe_exit`), `checksum*`, `assets/catalog/units.ron` (the interceptor beam), `crates/sim_core/tests/{strafe_tests (new),hangar_tests,runtime_catalog_tests,catalog_reference_values_tests,checksum_state_tests}.rs`, goldens, evidence, `DESIGN.md` §4 and §5 | Hangar commands (`entity.rs`, `units.ron`, `checksum*`, `hangar_tests.rs`); missiles WP1 (`weapon.rs`, `checksum*`); WP-W3 if both touch `locomotion.rs` at once (different functions; merge one at a time) |
| WP-T1 | `crates/sim_types/src/commands.rs`, `crates/sim_core/src/entity.rs` (`has_task_order`), `economy/mod.rs` (dispatch), `transport/orders.rs` (`step_load_unit`), `world/commands.rs` (admission), `checksum*`, `crates/client/src/battle_pipeline/commands.rs` (the row), `crates/sim_core/tests/transport_pickup_tests.rs` (new), client tests named above, goldens, evidence of the rallies plan, `DESIGN.md` §4 | Hangar commands (same `sim_types`, `entity.rs`, `economy/mod.rs`, `world/commands.rs`, client `commands.rs`, `checksum*`) |
| WP-R9 | records only | Last |

**Not touched by any package:** the files of §4.1, `sim_map` (diagonal walkability's), the client minimap and HUD
(minimap's), `hangar/` (hangar commands'), `combat_resolution/missile_flight.rs` and `world/spawns.rs` (missiles').

---

## 7. Determinism, checksum schema and throughput

| Package | New computation | Hashed state | Schema | Worlds that move | Cost predicted |
|---|---|---|---|---|---|
| WP-W2 | `probe_permits` in two more places (fixed point, existing predicate) | None | Unchanged | Showcases, crowd scenes, matrix battles with corners (earlier: battle 40 only), goldens | Canyon about +2.7 % instructions; flat rows under +0.5 % |
| WP-W3 | Projection and look-ahead (`movement/math.rs` checked operations); one `wall_contact` | `MovementMemory::leg_from: Option<SimVec2>` | Next free at merge | As WP-W2, plus walking near walls | About +0.4 % on the canyon |
| WP-C1 | None (data) | None | Unchanged | Battle 26 (and 12a/12b by steering only, collision-classes §7.5) | Within collision-classes §11's budget |
| WP-I1 | One goal per launched member per tick | `MovementMemory::strafe_exit: Option<SimVec2>`; `WeaponSpec::strafe` where the weapon spec is encoded (**verify** whether `ActiveProjectile`'s or any hashed copy carries it) | Next free at merge | Hangar tests and row only | Under +1 % on the hangar row |
| WP-T1 | One task step per `LoadUnit` carrier | The `UnitOrder::LoadUnit` tag | Next free at merge | None | None measurable |

- Integer fixed point throughout. Floats appear only in reporting (the meters in `sim_fixtures`), in the guards'
  measurement under D-W2a, and in the client.
- No `HashMap`, no clock, no new randomness. Iteration orders are unchanged.
- The determinism jobs (Linux, Windows, macOS ARM64, `wasm32-wasip1`, debug and release) cover each re-recorded
  golden. The simulation crates still build for `wasm32-unknown-unknown`, and no package adds a dependency.
- The throughput job's floor (`--floor 25`) and Q0124's 50 ticks/s are met with room: the canyon runs at 80 ticks/s.

---

## 8. Build order and parallel work

**Gate events.**
- **E1.** `docs-train-3` lands on `main`: Q0143 and Q0147 are closed, and the freeze is lifted.
- **E2.** Diagonal walkability WP2 merges, moving the showcase worlds.
- **E3.** Hangar commands merges.
- **E4.** Missiles WP1 merges.

| Step | Package | Starts when | Builds alongside | Merges |
|---|---|---|---|---|
| 0 | WP-R0 | Now | Anything | With this branch |
| 1 | WP-I0 | Now (docs and scratch, no build) | Anything | Its evidence file with WP-I1, or alone |
| 2 | WP-C1 measurement | Now | Hangar commands and minimap (no shared file). It is a building agent, so it counts towards the two | Only under its merge rule (§5) or Q0149's answer |
| 3 | WP-W2 | After E1 and E2 (or E1 plus five working days, §5) | Minimap; hangar commands; missiles. The goldens merge one at a time | After its acceptance (default (b)), or Q0148 (a) |
| 4 | WP-T1 | After E3 | WP-W2 or WP-W3 (no shared file but `checksum*`; schema merges one at a time) | After its tests; schema next free |
| 5 | WP-W3 | After WP-W2 merges or stops | WP-T1 or WP-I1, within the two-agent cap | After its acceptance |
| 6 | WP-I1 | After E3, E4 and WP-I0 | WP-W3 or WP-T1 | After its tests; schema next free |
| 7 | WP-R9 | After the last merge | — | Last |

- **Merges.** Merge one branch at a time, `cargo gate merge <branch>` per merge, and test a tree once (charter §4).
  A merge to `main` that moves a world another open package measures triggers §4.4's single re-measure there.
- **Questions.** Nothing blocks on Q0148 to Q0150. Each package is built and measured on its default, so an answer
  needs no re-run.

---

## 9. Stop rules (fixed in advance)

**Every package.**
- **G-1.** A failure whose cause lies in a file of §4.1 means a bug row with the trace, then stop. No change to those
  files.
- **G-2.** A hard check (§4.2, H-W1 to H-W6 as they apply) fails. H-W4 failing is a wiring defect to find and fix; it
  does not count as an amendment.
- **G-3.** Throughput below 50 ticks/s in any scenario under S: stop and report the attribution.
- **G-4.** One amendment per package. It must name a literature source or an earlier measured rule of this project.
  No constant, tolerance, hysteresis or tie-break may be chosen after a trace. A second failure ends the package; its
  bug stays open with the figures.
- **G-5.** A held-out run contradicts a development direction, or a restated claim fails two thirds of the held-out
  matrix seeds: stop.
- **G-6.** A flipped winner with a broken trace (§4.8): a bug and a stop.
- **G-7.** Not allowed in any package: a per-unit, per-family, per-battle or per-map switch; a rule fitted to the
  showcase (regions are reporting boxes); code that names a unit (charter §3.3).

**Per package.**
- **W-1.** The rules of wall-clearance §7, as §5 maps them.
- **C-1.** Collision-classes §8 rules 4 to 10. Battle 28 (B-192) moving at all is a stop.
- **I-1.** WP-I0 finds a source that contradicts D-S2's pass or D-S1's measure: stop for an amendment before WP-I1.
- **I-2.** Any world outside WP-I0's census moves in WP-I1.
- **I-3.** WP-I1 needs an edit outside its row of §6 in `movement/`.
- **T-1.** WP-T1 needs any file under `movement/`: stop and re-plan.
- **T-2.** A golden checkpoint differs with `LoadUnit`'s tag unencoded at the old schema.

---

## 10. Records

### 10.1 Bug rows (`DESIGN.md` §4, edited in WP-R0)

| Row | Edit |
|---|---|
| B-209 | Status: open; the precondition of Q0117 (b) is gone with the redesign; re-planned here (WP-C1), merges only if B1 to B9 hold on `Solver`, otherwise Q0149 |
| B-229 | Status: deferred until WP-I1 of this plan (no longer waits for the Gated plan, which ended); builds after hangar commands and missiles WP1; Q0130 (a) meanwhile |
| B-241 | Fix: this plan's WP-W2 on `Solver`; Q0148 |
| B-242 | Fix: this plan's WP-W3 on `Solver` |
| B-247 | Status: open; needs no movement change (a task order `walking_goal` already walks); planned by this plan's WP-T1, after hangar commands |

No new row is filed now. New rows take the next free number at their merge. The highest on `main` and every open
branch is B-252.

### 10.2 Questions filed

- [Q0148](../questions/closed/0148-wall-clearance-wp2-on-solver.md): may WP-W2 merge with mixed figures and the
  zig-zag guards split by cause? Default (b): the original rules.
- [Q0149](../questions/closed/0149-colossus-walk-under-without-crowd-fix.md): B-209 without the crowd fix. Default (b):
  re-measure, merge only if clean.
- [Q0150](../questions/open/0150-remove-latent-gated-pipeline.md): delete the latent `Gated` pipeline. Default (b):
  keep it latent, with its tests green.

### 10.3 Amendments to other plans (WP-R0)

- `2026-11-29-wall-clearance` Amendment 3: §5 and window X are superseded. WP2, WP3 and WP5 are re-planned here, and
  WP4 is not built under Q0134 (a).
- `2026-11-25-collision-classes` Amendment 1: WP3 and WP4 are re-planned here (WP-C1, HD).
- `2026-11-28-carrier-interceptors` Amendment 1: D-10's "after Gated WP4" becomes this plan's WP-I1.
- `2026-12-01-rallies-and-smart-command` Amendment 2: WP-D1 is re-planned here (WP-T1) with no movement file.

---

## 11. Risks

| ID | Risk | Mitigation |
|---|---|---|
| R-1 | WP-W2 stops again on the guards and H-W2, and B-241 stays open indefinitely | Q0148 is filed with the earlier figures; WP-W3 does not wait for WP-W2 |
| R-2 | WP-W3 draws walking crowds near a wall onto converging route lines (wall-clearance R-2), and contact bumps rise under `Solver` | The trigger confines it to bodies within the margin; T1 and the crowd scenes are judged; G-4, then the Q0134 addendum |
| R-3 | B-209 stays parked forever, since B-219 will not be fixed under `Solver` | Q0149 puts the trade to the owner with today's figures |
| R-4 | D-S2's pass is not the game's | WP-I0 checks the sources first (I-1); the strike rate is reported |
| R-5 | A latent `Gated` test turns red under a route-following change | §4.3: report, do not delete; Q0150 |
| R-6 | In-flight merges move the bases repeatedly | §4.4's single re-measure per merge; the merge order of §8 |
| R-7 | Schema numbers collide across five schema packages | Next free at merge, the four-build proof before each number is taken |

## 12. Out of scope (charter §8: scoping recorded)

- **B-193, B-219, B-220 and B-225.** They are `Solver`'s own contact defects, and their fix is a solver change (§4.1).
  They stay open. Their figures are guarded by H-S2 and H-S3, never worsened.
- **Q0134 (b) and (c)** (WP4, wall-aware steering). Only via WP-W3's stop rule 8 and the owner.
- **B-211** (a colossus that touches air units, Q0114) and **B-213** (cliff movers): unchanged.
- **The Carrier upgrades** (Graviton Catapult, leash range; carrier plan §14): no catalog rows.
- **The convex cliff corners** (B-250, Q0146): diagonal walkability's.
- **Deleting `Legacy`.** It is the reference arm of many tests; Q0150 asks only about `Gated`.

## 13. Material (scratch, not committed)

`~/scratch/movement-on-solver/`:
- `w2/`, `w3/`, `c1/`, `i0/`, `i1/`, `t1/`, `heldout/`;
- `scripts/`, which reuses by path the scripts of `~/scratch/wall-clearance/scripts/`, `~/scratch/gated-movement/
  scripts/` and `~/scratch/collision-classes/`, and does not copy them.

Branches kept: `wall-clearance-plan` (WP2 code `496bd00d`), `collision-classes-wp3-wip` (`d0c67ceb`, `42761cf2`),
`gated-wp2`, `gated-wp2-eval`.

## Amendment 1 (orchestrator, 2026-11-28): WP-I0's findings, before WP-I1

From `docs/evidence/2026-12-03-interceptor-strafe.md` (WP-I0, branch `wp-i0` 45188c61). Binding on WP-I1.

1. **Stop rule I-1, pass shape.** The SC2Mapster *Data/Weapons/Strafe* page gives `LoiterInnerRadius` the job "distance
   from the target before the attacking unit starts to turn around"; D-S2 uses it as the approach trigger that fixes
   the exit point. The path (through the target, out to the loiter radius, back) agrees. D-S2 stands unchanged and its
   use of the inner radius is recorded as a **minor deviation** in DESIGN.md §4 with B-229's fix; a banked turn
   between 2 and 4 beyond the target is out of scope (charter §8: minor details). I-1 is satisfied by this amendment.
2. **D-S3, the leash (Q0151).** As planned, the 12-unit leash would cut most passes (the first pass after every launch
   included) and fail I-A2 and I-A4. Until the owner answers Q0151, WP-I1 builds Q0151's **default (b)**: a member
   whose `strafe_exit` is set is not leashed until it reaches the exit; between passes the leash acts as today. The
   choice lives in one function so that (a) is a small change. WP-I1's §6 row gains
   `crates/sim_core/src/hangar/phase.rs` (the leash check only). D-S3's "leash unchanged" reads "leash unchanged
   between passes".
3. **B-254, strafe random delay.** `InterceptorBeam`'s `random_delay_ticks: (-1.1161, 2.2321)` is the `CWeaponLegacy`
   default, which `CWeaponStrafe` does not inherit; 5.0.14's value is (0, 0). Fixed inside WP-I1 (a data line in
   `units.ron`); it moves only WP-I0's census worlds.
4. **Census gap.** D-S2 applies to any unit whose weapon has a strafe. During its package run WP-I1 adds a scratch
   counter (not committed) in the strafe branch and lists every test that enters it; any test outside the census is
   stop rule I-2.
5. **Radii measure.** No source says; edge to edge stays (Q0057).

## Amendment 2 (orchestrator, 2026-11-28): the owner's answers to Q0148 to Q0152

Binding on the packages named. Each package closes its questions (Resolution section, `git mv` to `closed/`) in its
records commit.

1. **WP-W2 and WP-W3: Q0148 (a).** The two marching-column guard tests judge each unit's own steering turns only. A
   pre-registered check shows the changed guards still catch the original canyon steering defect: they are red on the
   defect's reproduction. Neighbour contact bumps are judged through the 1,000-scene zig-zag suite instead, "not worse
   than base". WP-W3 applies the same reading if it meets the same two tests. H-W2 reads "at most the base's" (§5,
   WP-W2's clarification). WP-W2 closes Q0148.
2. **WP-C1: Q0149 (a) with Q0152 (a).** The colossus data line merges once it is re-measured on the current `main`, with
   these three checks holding:
   - B8: no unit stands while able to fight;
   - B9: no cross-class contact correction;
   - every non-Colossus world byte-identical.
   Battle 26 is restated (the zerglings win every run) in its matrix fixture and `DESIGN.md` with a reason line. The
   denser-crowd overlap figures (B4, B6, B7′) are recorded in B-219's row. The H-S2 band-nudge figure (0.10 % → 0.23 %
   of zergling-ticks) is recorded in B-225's row. B-219 and B-225 stay open, and B-209 is fixed. H-S1 (Hold Position)
   and H-S3 (enemy pushes) stay hard checks at 0. WP-C1 closes Q0149 and Q0152.
3. **New package WP-G0: delete the latent `Gated` pipeline (Q0150 (a)).** It deletes, in one package:
   - the `Gated` variant;
   - its solver and intent paths;
   - the `gated` section of `movement_rules.ron`;
   - its tests;
   - every `Gated`-only checksum field.

   `Legacy` stays as the test reference. The branches `gated-wp2` and `gated-wp2-eval` stay as the record.

   Acceptance:
   - every `Solver` world byte-identical, so goldens change only if a `Gated`-only field was hashed;
   - in that case the latent proof first, then a schema step at the next free number;
   - throughput not worse.

   It edits movement files, so it builds one at a time with WP-W2 and WP-W3: after WP-W2 merges, or before it if
   WP-W2 has not started. §4's rule "no package edits the solver" is lifted for WP-G0's deletions only. WP-G0 closes
   Q0150.
4. **WP-I1: Q0151 (a).** It replaces Amendment 1 item 2. While a member attacks, the leash is measured from the Carrier
   to the hangar's target: members disengage when the Carrier is more than 12 from the target. Returning members are
   still judged Carrier-to-member, as today. So a strafe pass that runs beyond 12 from the Carrier is never cut, and
   no `strafe_exit` exemption is needed. The leash check in `crates/sim_core/src/hangar/phase.rs` stays in WP-I1's
   file row. Tests I-A2 and I-A4 are re-read against this rule. WP-I1 closes Q0151.

## Amendment 3 (orchestrator, 2026-11-28): WP-W2's stop, and a start inside a corner's rounding circle

WP-W2 stopped on a failed hard check (stop rule G-2): both split guards of D-W2a were red on rhino beetle 13. The
record is in evidence `2026-11-29-wall-clearance` §"WP-W2 on `Solver`" (branch `wall-clearance-w2`, `46531278`).
This amendment is WP-W2's one amendment under G-4. It names the cause, surveys the options, and adds one rule to the
pathfinder's emission of the route's first leg. It is binding on WP-W2's re-run. Scratch material:
`~/scratch/w2-plan/`.

### A3.1 The cause, located

The evidence traced the zig-zag to the re-search's first leg: from (25.5497, 11.7826) it went 0.050 to
(25.5047, 11.7609), "back and to the left", then on to (25.7076, 11.5342). Planning measured where that point comes
from:
- The route's next points (25.5047, 11.7609), (25.7076, 11.5342) and (26.0000, 11.4500) lie on one circle: centre
  (26.000, 11.999), radius 0.5489. That centre is the ramp-top corner vertex, and the radius is `r +
  CORNER_SAFETY_MARGIN` (`r` = 0.5 for the rhino, the margin about 0.05). This is the funnel's rounding circle `rho`.
- The start is 0.50003 from the vertex. It lies inside that circle, by 0.049, and just outside the disc's own
  radius.
- The first waypoint is the start's **radial projection** onto the circle: (start − c) / |start − c| · rho + c
  gives (25.5049, 11.7610).

The mechanism is in `sim_map`, `navmesh/funnel.rs`:
- `tangent_between` computes the tangent from the start to the vertex's circle. For a point inside the circle,
  `|d|² − k² < 0` is clamped to zero, so the "tangent" runs perpendicular to the radius. Its touch point `to` is
  then the radial projection.
- `emit_waypoints` (every pull but the zero-room retry) pushes that touch point as the arc's entry and emits the arc
  from there.

So a start inside the circle of the first vertex it rounds always gets a first leg straight out along the radius, as
long as its depth inside the circle (here 0.049), and then turns about 90° onto the arc. The rhino's own step
followed that route exactly (−154°, then −73°). The direction of the first leg is **discontinuous** in the start
position. Just outside the circle the first leg is (nearly) the circle's tangent. Just inside, it is the radius, 90°
away.

Nothing in the step rule, steering, the side rule or contact is involved, so G-1 does not apply and no `Solver` row is
filed. WP-W2's rule makes the case common, though not new. It drops a route at a body that contact pushed into a
corner's margin, and the re-search then starts inside the circle. The same first leg follows any order given to a
unit standing in a corner's margin.

### A3.2 Options surveyed

| Option | What it does | Verdict |
|---|---|---|
| (a) Snap (today) | The start is projected to the nearest point of the free space at `rho`, as navigation-mesh libraries do with a start off the mesh (Recast/Detour's nearest-point query), and the route begins there | It is the defect: a sub-step leg sideways or back, and a 90° jump in the first leg's direction |
| (b) Merge a sub-step first leg into the next leg, in route following (`locomotion.rs`), when the step rule permits the merged leg | Line-of-sight waypoint skipping, restricted to a first waypoint within one step | **Fails on the measured geometry.** The merged leg from the start to (25.7076, 11.5342) passes 0.4966 from the vertex, deeper than the start's own 0.50003. `probe_permits` sweeps at the start's clearance less `WALL_PROBE_SLACK` and refuses it, so the merge falls back to the radial leg. In general a chord from inside the circle to a later arc point dips inward, so the rule can never apply where it is needed. It also adds a condition (one step) to route following that the route does not need |
| (c) Exempt the vertex from rounding when the start is inside its circle (extending D-2.2, `approached_at_an_end`, from refinement candidates to channel vertices) | The route goes straight on to the next anchor | Wrong: the start is not where the leg comes nearest the vertex, so the straight leg cuts the corner. It is refused by the segment predicate and by `probe_permits` |
| (d) Round the first vertex at the start's own clearance `d_s < rho` (like the fitted-margin pull, contour-footprints Amendment 1) | The whole arc at `d_s` | Hugs the corner at less than the margin for the whole arc, against the funnel's invariant that legs keep `r + margin/2`. It needs tangents between circles of two radii (a `tangent_between` change), so more code and more worlds move than the defect calls for |
| **(e) Depart along the start's own tangent (chosen)** | See A3.3 | Local to the start of the first arc, uses no constant, and continuous in the start position |

### A3.3 The rule (D-A3)

A pull's route starts at a point anchor `S`. The first anchor it rounds is a vertex `c` with a circle (not free),
rounded on side `σ` (`arc_sign`). Let `d = |S − c|`.

If `0 < d < rho` and the arc's leave point `L` lies ahead of `S` in the arc's sense by less than a half turn
(`cross(n_s, n_out) · σ > 0`, where `n_s = (S − c)/d` and `n_out = (L − c)/rho`), then:
1. **Straight to the leave point** when it lies in the band the start's own tangent keeps: `(L − c) · n_s ≥ d`. The
   route goes `S → L`, and on from `L` as now.
2. **Otherwise along the tangent first.** The route leaves `S` along the tangent of its own circle about `c`,
   `T = perp(n_s) · σ`. It follows that line until it meets the circle of `rho`, at `P₁ = S + T · sqrt(rho² − d²)`.
   It then follows the arc from `P₁` to `L` with today's `arc_points` and floor, and leaves at `L`.

Every other case is emitted exactly as today:
- the start outside the circle;
- a start ahead of nothing;
- the goal end;
- any vertex but the first;
- the zero-room emission.

**Properties** (each is a test, A3.5):
- **P1, continuity.** As `d → rho⁻`, `P₁ → S` and the first leg's direction tends to `T`. That is the limit of the
  ordinary tangent from outside as `d → rho⁺`. The first leg's direction becomes continuous in the start position,
  so a body pushed a hair across the circle no longer turns its route 90°.
- **P2, the clearance never drops.** Along the first leg the distance to `c` is `sqrt(d² + t²) ≥ d` (case 2), or at
  least `d` (case 1, since every point of the leg is at least `d` along `n_s`). So the first leg passes
  `probe_permits` at the start's clearance, which WP-W2's rule asks. It passes the search's `is_legal` whenever
  today's radial leg does.
- **P3, never longer.** The tangent-and-arc length from `S` to `L` is `rho · sin α + rho · (θ_L − θ_s − α)`, with
  `α = acos(d / rho)`. Today's is `rho · (1 − cos α) + rho · (θ_L − θ_s)`. The first is never larger, since
  `sin α ≤ α`. The emitted polylines differ from these lengths only by the arc floor's chords.
- **P4, nothing else moves.** A route whose start lies outside every circle it rounds is byte-identical.

**Sources.**
- Demyen and Buro (2006) give the tangent-and-arc route for endpoints outside every circle. D-A3 is the continuous
  extension of that construction to a start inside the first circle.
- The project's own rules already treat a start inside a circle as a case of its own:
  - the zero-room emission (`emit_zero_room`, plan `2026-11-19-funnel-fallbacks` D-2): "the tangent from a point
    inside the circle is degenerate";
  - D-2.2 and its WP2 deviation 1: the disc "stands at that point already, fitting or wedged, so the approach is not
    the leg's to fix".
  
  D-A3 applies that reading to the clearance the start lacks. The first leg does not restore it radially; the route
  regains it on the way.
- **Unverified observation, not a claim:** in StarCraft II a unit pressed against a corner walks round it at once.
  No source here states the engine's rule.

**No fitting.** D-A3 has no constant, tolerance or threshold: `rho`, `d` and the arc floor already exist. It was
derived from the geometry of one traced case, and it is judged on constructed geometry (A3.5) and on the
pre-registered and held-out seeds (A3.6), never on the canyon scene alone.

**Out of scope (charter §8, recorded).**
- The symmetric goal case (the goal inside the last circle, so the last leg runs radially inward). It has no measured
  defect, and arrival rules own the last leg.
- The zero-room emission, which runs in no measured battle.
- A start behind the leave point. Today's long arc is kept there; it is a separate defect if a trace ever shows it.

### A3.4 Code scope and file row

WP-W2's §6 row gains:
- `crates/sim_map/src/navmesh/funnel.rs`: `emit_waypoints`, one new private helper (the departure of D-A3), and the
  module's invariants list (one bullet);
- `crates/sim_map/tests/funnel_tests.rs` (the new tests).

§6's "not touched by any package: `sim_map` (diagonal walkability's)" was a hold for diagonal WP2, which merged at
`e20a8b30`. It is lifted for these two files only. §4.1's files stay untouched, and `locomotion.rs` keeps exactly
WP-W2's two changes.

No hashed field or encoding changes, so the schema stays at the number WP-W2 merges on. The routes are hashed
(`current_funnel_waypoints`), so worlds whose re-searches start inside a circle move. WP-W2 re-records goldens
anyway.

Cost: one `sqrt` and two dot products per route whose start is inside its first circle. The prediction is within WP-W2's
cost line, ±0.1 percentage points.

### A3.5 Red-first tests

All are written first, on WP-W2's base with D-A3 absent.

- **`funnel_tests::a_start_inside_the_rounding_circle_leaves_along_its_own_tangent`** (constructed geometry, not the
  canyon). The scene is a flat 24 × 24 map with a 4 × 4 structure at cell (10, 10) and `r` = 0.5. The starts are at
  `d = r + f · CORNER_SAFETY_MARGIN` with `f` ∈ {0.25, 0.5, 0.75, 0.9}, at 190° to 210° from the corner (10, 10), and
  the goal is at (16, 8). For each start:
  - the first leg does not approach the vertex: its radial component is ≥ 0, to the raw grid's rounding;
  - it is parallel to `T` (case 2): `along_t` ≥ `along_n` and the cross product with `T` is zero to rounding.
  
  **Measured in scratch:** on the base the first leg is radial (`along_t` = 0.0000, `along_n` = 1.0000, length
  0.025 at `f` = 0.5). It is red there and green with the scratch D-A3, which gives `along_t` = 1.0000 for all four
  starts.
- **`funnel_tests::a_start_inside_the_rounding_circle_keeps_its_clearance_and_is_no_longer`** (property). Starts are
  on a deterministic grid in the same scene: angles 185° to 265° in 5° steps, and `f` in eighths from 1/8 to 7/8.
  - P2: every point of the first leg is at least `d` minus one raw step from the vertex.
  - P3: the first leg plus the arc from `P₁` to `L` is no longer than `(rho − d)` plus the arc from the radial
    point to `L`, both computed analytically in the test from the emitted `P₁` and `L`.
  - The route passes the segment predicate.
  - The first leg heads forward: `along_t > along_n`, the same companion assertion as the first test.
  
  It is red on the base through that last assertion, since the base's first leg has `along_n` = 1.
- **`funnel_tests::a_start_outside_every_circle_routes_as_before`** (P4, guard). For starts at `d ≥ rho` in the same
  scene, the waypoints equal those of a reference route stored as literals, recorded on the base before D-A3. It is
  green on base and candidate.
- **`route_following_tests::a_unit_in_a_corners_margin_walks_round_it_without_stepping_out`** (movement level). A
  ground unit stands at `d = r + margin / 2` from a structure corner, as in the funnel scene, and is ordered to the
  far side. Its first `SimWorld::proposed_step` has a tangent component larger than its radial one. It is red on the
  base (the step is radial).

The existing suites must stay green: `funnel_tests` (the oracle-length tests), `pathfinding_properties`,
`navmesh_tests` and `determinism_tests` of `sim_map`, and the 15 tests of `route_following_tests.rs`.

### A3.6 Acceptance additions and what stays

- **The guards stay exactly as D-W2a defines them:** own-step zig-zags, zero, with their window, seed, thresholds
  and sign rule. The L24 check is re-run on the new base and must still be red.
- **D-W2a gains one sentence.** "A residual own-step zig-zag on a unit WP-W2's rule acted on is traced too. If it
  comes from the route the re-search returned, it is a failure of this amendment (G-4: a second failure ends the
  package)."
- **H-W4, split in two.**
  - Arm A3 is the base plus D-A3 alone, a scratch build, as the rule's own `probe_permits` changes have no switch.
    Its moved worlds and matrix winners are reported, so D-A3's effect is read apart from the rule's.
  - H-W4 reads: "the rule off over arm A3 reproduces arm A3 byte for byte".
- **`sim_map` route counters.** On the matrix and showcase corpora, `MeshSearch::fallbacks` and the zero-room retry
  count are at most the base's.
- **New target T-A3.** The four tests of A3.5 pass. The trace of rhino beetle 13 on the canyon guard's seed, ticks 110
  to 125, is reported. It is a report, not a criterion.
- Every other row of WP-W2's acceptance stands: targets, H-W1 to H-W6, H-S1 to H-S3, not worse, battles, held-out HC
  and cost. The comparison is against `main`.

### A3.7 What planning measured on the canyon (a report, not the decision)

Planning built a scratch copy of `wall-clearance-w2` (`46531278`) with D-A3 behind an environment flag. The flag is
in `sim_map`, never committed, at `~/scratch/w2-plan/cand`. It then ran the two guards and a trace of units 7 and 13
on the canyon march.

**The funnel test of A3.5.** With the flag off, the first leg is radial: `along_t` 0.0000, `along_n` 1.0000. With it
on, `along_t` is 1.0000 for all four starts, with first legs 0.074 to 0.200 long (`funnel-test.log`).

**Rhino beetle 13.** D-A3 acts twice, both times at tick 115 at (25.5497, 11.7826), `d` = 0.5000, `rho` = 0.5500.
- The re-search's route now starts along the tangent.
- The own step turns once, from −31.8° (tick 113) to −74.5° (tick 114). It then stays within 6° a tick (−68.8°,
  −74.0°, −74.1°, −74.2°, −72.5°, −69.0°) while contact holds the body. It walks on round the corner from tick 121.
- The −154° / −73° own-step zig-zag is gone. The rhino now appears only among the contact bumps: ticks 119 and 120
  in the canyon guard, 120 and 121 in the bubble guard.

**Both guards are still red, on unit 7** (canyon tick 123, bubble tick 124; `guards2.log`, `trace-0.txt`,
`trace-1.txt`). Neither the rule nor D-A3 acts on unit 7: its route keeps the same 13 waypoints throughout, and
D-A3's trace names only the rhino. Its own step dodges a neighbour and returns:

| Run | Own-step headings | Turns |
|---|---|---|
| Flag off, ticks 120–124 | 15.1°, 7.2°, −2.9°, −6.5°, 17.9° | −7.9°, −10.1°, −3.6°, +24.4° |
| Flag on, ticks 120–123 | 17.2°, 8.1°, −0.7°, 17.3° | −9.1°, −8.8°, +18.0° |

The dodge is the same in both runs. With the flag on, the rhino walks on instead of standing, so the timing shifts.
The dodge's middle turn then crosses the guard's 8° line by 0.8°, where with the flag off it stayed 4.4° under it.
Which neighbour unit 7 dodges was not identified in planning. The re-run's trace names it in the bug row.

**What this means for the re-run, fixed now.** If WP-W2 with D-A3 is red on the guards only through own-step
zig-zags of units that neither the rule nor D-A3 acted on, D-W2a's existing sentence applies: "If it comes from
steering or the side rule, it is a `Solver` bug row and a stop (G-1)". The package then records the row and stops
before merge with its full figures. It is not a G-4 second failure of this amendment, since D-A3 did what it is for.
That outcome is likely, so planning files **Q0154** now: may such dodges be judged across the 1,000 scenes, as Q0148
(a) did for contact bumps? Its default is (b), stop. As with Q0148, the re-run is built and measured on the default
so that an answer needs no re-run. The decision to adopt D-A3 does not rest on this scene. It rests on A3.1's
geometry and A3.5's constructed tests.

### A3.8 Records

WP-W2's evidence section records D-A3 and the arm A3 figures. B-241's row names D-A3. If WP-W2 merges, a short
addendum to plan `2026-11-09-sc2-pathfinding` (funnel) cites D-A3 as an amendment to that plan's D-6 emission.

## Amendment 4 (orchestrator, 2026-11-28): WP-I1's census reading

Stop rule I-2 names worlds outside WP-I0's census. Three test files outside it reach the strafe code: `sim_core/tests/effect_snapshot_tests.rs` (3 tests), `sim_core/tests/published_actions_tests.rs` (`every_archetype_fighting_and_casting_…`) and `client/tests/battle_hud_tests.rs` (HC-14, added by hangar commands after the census). Each fights every shipped unit type with its shipped weapons, so the interceptors strafe there by design. They assert behaviour properties, not recorded worlds, and all pass unchanged. No measured world outside the census moves (555 of 555 files byte-identical on each comparison). I-2 is read as applying to measured worlds and recorded checksums; tests that exercise every archetype are covered by their own assertions. Accepted.

## Amendment 5 (orchestrator, 2026-11-29): H-S3 read from a meter that sees `Solver`

Binding on every package that still runs (WP-W2, WP-W3, WP-T1, WP-G0) and on any re-check. It replaces how §4.2 reads
H-S3. The check and its rule stay as they are: not above base beyond noise.

### A5.1 The finding

WP-G0 found it (branch `gated-delete-g0`, evidence `2026-12-03-gated-deletion` §4). H-S3 was read from the matrix
columns `*_shove_e_pair`. Those count D-SHOVE-E only on ticks on which `SimWorld::enemy_pair_push` is positive, and
only the `Gated` solver filled that probe. Under `Solver` the columns are therefore 0 by construction. The harness
column `enemy_pair_moved_*` reads the same probe. So every H-S3 figure measured so far under `Solver` carries no
information:
- WP-C1's "H-S3 0" (collision-classes evidence §6; the B-209 and B-225 rows; Q0149, Q0152; Amendment 2 item 2);
- the same reading anywhere else.

### A5.2 What the meters measure

- **`*_shove_e` (D-SHOVE-E, B-193's figure; `sim_fixtures::trace::contact_checks::shove_e_of`):** per unit and tick,
  for a unit that proposed no motion and was not holding (attack target in its band, or no order, `Idle` or
  `Stop`), it takes the largest outward part of its displacement, measured along the line from each enemy body of
  its class that touched it at the tick's start. Summed per side, in world units. Such a unit has no own step, so
  what it measures is contact. Only a correction away from a touching enemy counts in full. A nudge along the ring
  counts only to second order, and a friend's press from behind points toward the enemy, so it does not count. The
  meter reads nothing inside the solver, so it does not depend on the pipeline, and it survives WP-G0.
- **`enemy_moved_ticks` / `_max` (harness, `enemy-press` known answer):** unit-ticks on which a unit of the standing
  line (owner 1) that proposed no motion was moved by others, by more than 2⁻²⁰. It does not depend on the pipeline,
  but it counts owner 1 only. It includes moves by the unit's own line friends.
- **`*_shove_e_pair`, `enemy_pair_moved_*`:** `Gated` only, empty after WP-G0. **Not read.**

**Attribution check (planning, scratch only).** A scratch copy of `main` `b623c653` gave `Solver` the same probe:
the enemy pairs' part of each body's applied correction, in the averaged and summed applications
(`~/scratch/hs3-measure/probe.patch`, never committed). Its worlds are identical to `main`'s in every column
outside the probe columns: matrix, three harness families, both clashes. On the matrix, 351.16 of D-SHOVE-E's
359.67 world units (**97.6 %**) fall on ticks on which an enemy pair moved the unit. In battles 27 to 29 the share is
97 to 98 %. So D-SHOVE-E measures what the rule names. The probe is not kept: it would edit `movement/solver.rs`,
which §4.1 closes.

### A5.3 The reading (binding)

| Where | H-S3 reads | Judged |
|---|---|---|
| Matrix (24 development seeds, §4.5) | per run `blue_shove_e + red_shove_e` | per battle: the candidate's per-seed mean against the base's 95 % bootstrap interval (2,000 resamples, seed 7), §4.2; battles 20 and 37a keep §4.2's exclusions (both read 0 today) |
| Clashes `pulse_bot`, `razor_mantis` (seed of record and 4) | the same columns of `clash_<unit>.csv` | the same rule over the 5 seeds |
| Harness `enemy-press` (seeds 1 to 1,000) | `enemy_moved_ticks` per scene | the same rule over the 1,000 scenes; `enemy_moved_max` reported |
| Showcases | reported only, from a scratch meter; no tool writes D-SHOVE-E per scenario | not judged (§4.2 does not list them) |

The bootstrap script is `~/scratch/hs3-measure/scripts/hs3.py <base matrix.csv> <candidate matrix.csv>`. Read it by
path; do not copy it.

**Known gap: a plan item, not a blocker.** The harness has no per-scene D-SHOVE-E, and `enemy_moved_ticks` sees
only owner 1. So in `surround-moving` it reads 0, though the scratch probe shows the walking target's enemy
corrections moving its engaged attackers on 476,892 unit-ticks in 985 of 1,000 scenes (largest 0.33).

**WP-H3** (XS; `sim_fixtures` only, no simulation file) closes the gap. It adds `shove_e` to the harness's known-answer
row for every family: D-SHOVE-E of both sides, summed per scene, computed by `shove_e_of` with the matrix meter's
touching rule. Then it reads H-S3 also on `surround-moving`.
- It is a new column at the end, so older tables still parse.
- It is red-first on a constructed two-body scene: an enemy pair corrected apart counts; a friend behind pressing
  toward the enemy does not.
- No world moves.
- It can run beside any package, since it touches no simulation file.
- Until it merges, the harness reading is `enemy-press` only, as §4.2 lists.
- **As built (WP-H3, branch `harness-h3`).** Once it merges, the harness reads H-S3 as per-scene `shove_e` in
  every family that has a known answer, by A5.3's rule over the 1,000 scenes against the base in A5.4.
  `enemy_moved_ticks` stays reported for `enemy-press`.

### A5.4 The base on `main` `b623c653` (`Solver`; `~/scratch/hs3-measure/summary.md`)

| Where | D-SHOVE-E (or harness count) | Notes |
|---|---|---|
| Matrix, all 61 battles × 24 seeds | **359.67** world units; 164 of 1,464 runs > 0 | battle 27 5.9701 per seed (95 % 4.9890 to 6.9955; largest 11.08), 28 3.7343 (2.1954 to 5.4676; 15.68), 29 5.1857 (4.2946 to 6.1002; 9.75); all others under 0.05 per seed (10, 9a, 24a, 38a, 38b, 23a, 33, 36a, 24b, 23b); battle 26 0 (WP-C1) |
| Clash `razor_mantis` | 16.11, 13.01, 8.23, 12.27, 11.12 (mean **12.15**) | melee 400-unit clash |
| Clash `pulse_bot` | 0 on every seed | ranged |
| `enemy-press` | **116,921** unit-ticks (116.92 per scene, 95 % 101.67 to 133.51), 345 scenes, largest 3.9363 | the same as `Gated` WP1's S arm (evidence `2026-11-27-gated-movement` §9.3); probe: 355,874 enemy-pair unit-ticks over both sides |
| `hold-line`, `surround-moving` | 0, 0 (probe: 0; 476,892, the gap above) | — |
| Harness `shove_e` (WP-H3, `main` `16230b68`, seeds 1 to 1,000) | per scene: `enemy-press` **14.6474** (95 % 13.0640 to 16.1744; 344 scenes, largest 122.95); `surround-moving` **15.2809** (14.7884 to 15.7447; 983 scenes, largest 46.44); `wedge` **0.1541** (0.1424 to 0.1670; 514 scenes, largest 0.87); `hold-line`, `deep-queue`, `hallway`, `stutter`, `lanes` 0 | world units; evidence `2026-11-27-gated-movement` §13. Every other column and the matrix are identical to `main`'s |
| Showcases (both scenarios, default and seeds 1 to 8, 1,500 ticks) | 0 in all 18 | H-S1 0 too |

WP-I1 (`528d5a19`) merged after this base. Its own matrix tables (`~/scratch/strafe-wp-i1/world-pbase`, `-phead`) are
byte-identical in every battle, so it does not move this base.

**The owner's rule is broken on `main`.** Enemies push engaged units in every dense melee fight. This is B-193:
under C-8 an enemy pair is corrected evenly, so the bodies are separated by moving both. No new bug row is opened.
B-193's row gets today's figures, the owner rule and this amendment. **B-256 is not taken.** Whether to keep working
at "not worse" or plan a solver fix is the owner's call: **Q0155**, default (a), keep working at "not worse". Until
it is answered:
- Amendment 2 item 2's "H-S1 … and H-S3 (enemy pushes) stay hard checks at 0" reads, for H-S3, as §4.2's "not above
  base beyond noise". H-S1 stays 0.
- §0's row ("`Solver` breaks the first and third today") stands.

### A5.5 Packages already judged under the empty reading

- **WP-C1 (merged `4644b3b7`).** Re-checked here without a re-run, from its own tables
  (`~/scratch/collision-classes/worlds/c1bmbase` and `c1bmcand`, `matrix-solver` and `matrix-solver-hd`, which
  carry `*_shove_e`):
  - battle 26 falls from 6.4054 per seed (5.7563 to 6.9957) to 0.0000, and on HD from 6.0758 (5.1209 to 7.0212) to
    0.0000;
  - no battle is above its base on either set.

  **H-S3 holds.** Q0149 (a) and Q0152 (a) stand, on correct figures. Corrections are added to the B-209 and B-225
  rows, to collision-classes evidence §6 and to both closed questions.
- **WP-I1 (merged `528d5a19`).** It made no H-S3 claim. By its own tables, every matrix row is byte-identical to its
  base, and Amendment 4 records every measured world outside the census identical. So H-S3 holds by identity. No
  re-run.
- **WP-T1 (not started), WP-W2, WP-W3.** They read H-S3 as A5.3 at their package run, against their own fresh base
  (§4.4).
- **WP-G0 (branch `gated-delete-g0`).** Its acceptance is "every `Solver` world byte-identical", so H-S3 holds by
  identity. Before it merges, its evidence §4 cites this amendment as the answer to its finding.

### A5.6 Records

- `DESIGN.md`: B-193 (figures, owner rule, guard, Q0155); B-209 and B-225 (corrected H-S3 sentences).
- Evidence `2026-11-25-collision-classes` §6, and Q0149 and Q0152: correction notes.
- Q0155 is filed in `docs/questions/open/`.
- WP-H3 is added to the build order as an XS package that may run at any time.

## Amendment 6 (orchestrator, 2026-11-30): HB's matrix seeds were played elsewhere; WP-W3 gets HE

The third review of `unified-crowd-horizon` (`docs/reviews/2026-11-30-unified-crowd-horizon-third-review.md`) found
that the Horizon branch ran its Stage B matrix on `--seed 96..119`, which is HB's matrix column (the tool's 93rd to
116th non-record seeds), under both `Solver` and Horizon. Its Stage C ran `--seed 120..143`, which is HC's matrix column
(117th to 140th).

- **HB's matrix column is withdrawn.** WP-W3 has not started and has never seen it, but its results now sit in another
  branch's evidence that any agent may read. WP-W3 uses a new set **HE** for its matrix: the tool's **165th to 188th**
  non-record seeds, every battle (after HD; no plan or branch on record uses them, checked with `git grep` over
  `docs/` on `main` and on `origin/unified-crowd-horizon`). HB's showcase, harness and crowd-scene columns are
  untouched and stay WP-W3's.
- **HC stays WP-W2's.** WP-W2 registered it before Horizon ran it and is using it now; its agent has not read the
  Horizon evidence. WP-W2's evidence states that, and no agent working on `Solver` reads the Horizon branch's Stage C
  tables before WP-W2 merges.
- **Rule from here:** a plan that registers a held-out set also checks the open branches named in
  `docs/reviews/`, not only `main`, and a review that finds a branch using a registered set says so (as this one did).

## Amendment 9 (orchestrator, 2026-11-30): WP-W2's G-5 stop diagnosed; the route check asks what the search knows

**Numbering.** Branch `wall-clearance-w2` carries WP-W2's Amendments 6 (the acted-on set and the L24 check under
Q0154 (a)) and 7 (L24 gets its own regression test), and renumbers the amendment above, headed "Amendment 6" on
`main`, to **Amendment 8** (`85f816fd`). This amendment is written on `main` and numbered after them. When the branch's
records land, the order is 6, 7, 8 (HB/HE), 9.

**Status.** Binding on everything that follows from WP-W2. Diagnosis and prototypes ran in a scratch copy of
`wall-clearance-w2` at `8e4a6e5e` with env-gated tracing and switches (never committed): worktree
`.claude/worktrees/w2-diag`, material `~/scratch/wall-clearance-w2/a9/`. Every figure below is a report, not a
decision. Each switch was checked first: with the rule switched off the build reproduces arm A3's harness rows and
with it on the candidate's, 1,000 of 1,000 seeds in both families (gap and corner).

### A9.1 The stop

WP-W2 (branch `wall-clearance-w2`, head `8e4a6e5e`, base `main` `5ef53764`) passed every development check and stopped
on **G-5**: on the held-out set HC the harness figure `rev_amp_hi` (achieved-step reversals beyond half the step) rose
above `main`'s 95 % interval in two families.

| Family | Seeds | `main` | Arm A3 | Candidate | Candidate − `main`, paired (95 %) |
|---|---|---|---|---|---|
| corner | development 1–1,000 | 0.369 [0.313, 0.426] | 0.366 | 0.370 | +0.001 [−0.069, +0.070] |
| corner | HC 9,202,001–9,203,000 | 0.312 [0.265, 0.361] | 0.352 | 0.405 | +0.093 [+0.030, +0.158] |
| gap | development | 1.093 [0.978, 1.213] | 1.113 | 1.152 | +0.059 [−0.056, +0.177] |
| gap | HC | 0.922 [0.827, 1.026] | 0.924 | 1.045 | +0.123 [+0.028, +0.223] |

On the development seeds the rule moves 29 % (corner) and 42 % (gap) of the scenes. In gap both sets point the same
way. HC is now spent for WP-W2: its two traced scenes below are development material from here on, and no other HC
scene is read again.

### A9.2 The two traced scenes

**Corner, seed 9,202,842, unit 8** (`a9/corner-u8.log`, `a9/raw-corner-v0.txt`).

| Ticks | What happened | Term |
|---|---|---|
| 128 | Route check: the held leg from (21.11, 27.45) to the arc point (23.5157, 25.4851) cuts the corner at the terrain radius. The re-search rounds it from a tangent entry (23.2315, 25.6408). The rule works as designed | WP-W2 rule |
| 138–143 | The side rule commits to unit 1 and bends the step 3° to 8° off the leg | side rule |
| 144 | From (22.30, 27.12) the held leg cuts a nearer vertex. The re-search rounds that vertex as well: the first leg turns from −55.5° to −72.6°, across the lane where units 2, 3 and 7 walk east | WP-W2 rule (correct refusal) |
| 144–163 | The side rule's partner is unit 2, 3 or 7 over ticks 144–153, then unit 3 (side right) from tick 154. Unit 3 lies almost dead ahead (offset −82° to −121°), crosses at 0.1 a tick, reach 1.55. From tick 154, `sin α = reach/|p|` alternates between 0.974–0.9998, with the step at 144° to 170° (backward), and 0.935–0.962, with the step at −115° to −140°. The route aim stays at −80° to −92° on (22.4867, 26.5106) throughout, and no parked-corner aim is set | **side rule** (`intent.rs` `tangent_heading`) |

The zig-zag is a two-tick limit cycle of the side rule's tangent heading near contact. As `|p| → reach⁺` the tangent
turns perpendicular to the offset, and `dα/d|p|` diverges. A step away from the partner lowers `sin α`, and the next
step heads back. The held-leg rule re-routed the unit correctly and put it in front of a crossing partner.
**B-264** is filed for the cycle (A9.8). `intent.rs` is closed by §4.1.

**Gap, seed 9,202,504, unit 10** (`a9/gap-u10.log`).
- Tick 14: the straight leg to the goal grazes the corner at (25.20, 21.03) at the terrain radius. The re-search
  rounds it correctly. That is unit 10's only WP-W2 event.
- From tick 189 it stands in the queue before the gap at (19.45, 24.62). Its route is replaced by stall repaths
  (`STALL_REPATH_TICKS`) at ticks 189, 239, 264, 289, 314 and 339, never by the rule.
- From tick 205 the side rule's earliest threat changes almost every tick among units 8, 9, 12, 13, 14 and 15, and
  the committed side changes with it: 8 → 14 → 8 → 13 → 14 → 14 → 9 → 13 → 14 → 8 → 14 → 14 over ticks 205–216.
  The proposal swings between −118° and +61° while the aim stays at −31° to −33°.
- Term: the side rule's threat selection in a jam, B-260's class.
- Amendment 6 labels unit 10 "acted on" from tick 14, 200 ticks before the swing. The label is stale.

**Gap, units 12 and 13** (`a9/gap-u1213.log`). They sit at the gap's two jaws, at (23.12, 20.47) and
(23.14, 22.48), from about tick 160 to the end, inside their corners' rounding circles.
- Their held legs are refused every 16 to 25 ticks (unit 13: ticks 163, 179, 203, 227 and 307), because contact
  moves each body back by 0.06 to 0.1 between refusals, and the stored leg to the departure point then dips below
  its new clearance.
- Every re-search returns the same corner sequence with a new D-A3 departure that differs in the second or third
  decimal. The own step changes by at most 6°.
- This is the "drop → re-search → same corners → drop" cycle. Its period is two route-check periods: the cooldown is
  12 and the next check falls at 16. It is harmless to the unit's own step and costs one search per cycle.
- The scene has 53 refusals, 37 of them on units with a non-zero stall count, and 35 returned the same corners.

**What else was ruled out.**
- **The parked-corner aim (L24) plays no part.** `aim_past_parked_body` returns only an aim that `probe_permits`
  accepts, so `propose_step`'s drop cannot fire on it, and the route check reads the route's first point, never the
  aim. No traced unit had a parked aim.
- **Not every own-step zig-zag of an acted-on unit is the side rule.** In the corner scene, 8 of the 30 own-step
  zig-zags inside an act's window (from the act's re-search to the unit's next search) have no side-rule bend on any
  of their three ticks. Unit 11 (ticks 126–143) is the example. Its aim at successive points of the freshly searched
  arc swings as it closes on each point (−59.4° → −68.3°), then jumps when the point is handed off (−42.9°), and
  again later (−22.3° → −33.1° → −0.5°). That is **B-242**'s point-by-point hand-off on an arc, which WP-W3 replaces.
  Re-searching mid-arc multiplies these hand-offs.

**Development census** (1,000 scenes per family; `a9/dev/`):

| | gap: A3 → candidate | corner: A3 → candidate |
|---|---|---|
| Held-leg refusals (route check; `propose_step`) | 0 → 9,626 (448) | 0 → 9,434 (977) |
| Re-searches that kept the same corner sequence (all but at most three leading points shared) | 5,065 | 6,402 |
| A unit refused again on the same route | 4,115 | 3,925 |
| Route searches | 20,691 → 29,479 (+42.5 %) | 17,466 → 26,871 (+53.8 %) |
| Own-step zig-zags, all units (the guards' 8° rule) | 57,660 → 63,368 (+9.9 %) | 39,102 → 43,533 (+11.3 %) |
| of which with no side-rule bend on their three ticks (route and aim) | 5,693 → 6,617 (+16.2 %) | 7,884 → 10,294 (+30.6 %) |
| of which with a side-rule bend | 51,967 → 56,751 (+9.2 %) | 31,218 → 33,239 (+6.5 %) |
| Inside an act's window: route and aim / side rule | 317 / 882 → 4,887 / 18,888 | 362 / 1,906 → 8,181 / 12,779 |

The route-and-aim term rises most, by 16 % in gap and 31 % in corner. Its traced cases are B-242's hand-offs on
re-searched arcs (unit 11). The side-rule term rises less and belongs to B-260 and B-264. Arm A3's window counts come
from D-A3's departures, which are acts too.

**Variants surveyed on the development seeds and rejected** (each derived from a mechanism above, and none adopted):

| Variant | Gap `rev_amp_hi` (paired vs `main`) | Corner | Why rejected |
|---|---|---|---|
| V1: no route check while the stall count is non-zero | 1.232 (+0.139, beyond noise) | 0.388 | Worse. A stalled body keeps a cutting leg, and the slide's reversal is B-241 itself. It also drops correct refusals: unit 8's stall count was 1 at ticks 128 and 144 |
| V8: none once the stall rule's repath period is reached (`STALL_REPATH_TICKS`) | 1.185 (+0.092) | 0.366 | Gap worse; refusals −4 % only |
| V2: no re-drop after a same-corner re-search until a waypoint is passed | 1.097 (+0.004) | 0.388 (+0.019) | Mixed; own-step zig-zags −1 % to −2 % only |

### A9.3 Razed: +31 % attributed

Callgrind, razed row (64 × 64, 100 units, 12 structures), whole run, arm A3 (`bench9-pa`) against the candidate
(`bench9-pc`), under the gate lock (`a9/cg/`):

| Function (inclusive) | Arm A3 | Candidate | Δ |
|---|---|---|---|
| Program | 37.01 G | 48.50 G | **+11.49 G (+31.0 %)** |
| `MeshSearch::ta_star` (route search with the funnel) | 28.10 G | 39.63 G | +11.53 G |
| of which `radius_funnel` | 11.27 G | 17.22 G | +5.95 G |
| `probe_permits` | 0.29 G | 0.38 G | +0.09 G |

Arm A3 equals `main` (36.99 G), so D-A3 costs nothing here, and the rule's re-searches are the whole cost. Over the run
the candidate searches **1,287** times against A3's **1,027** (+260; about 27 to 31 M instructions a search on this
map), and 855 searches follow a held-leg refusal. The scratch counters classify those 855 refusals:
- 617 also fail `main`'s own centre rule, which drops the same legs as `Unusable`;
- **124 are refused only by the disc sweep, and the search's own knowledge passes them**, which is the new case;
- 114 are cuts that the knowledge sees, which is the rule's real work;
- 708 of the 855 fall on map-news ticks, which bypass the cooldown, and 353 come one tick after the unit's previous
  refusal.

**Mechanism.**
- `route_is_usable` asks about the first leg against the true terrain: `MotionPolicy::permits_segment` on `main`, and
  WP-W2's `probe_permits` through `contact_request`, "true terrain and every structure, no vision". The search asks
  the owner's knowledge (`route_request`: vision and known structures).
- A first leg through, or grazing, a structure the owner has not seen is therefore refused. The re-search returns
  the same leg, and the next check refuses it again: every tick while `recheck_routes` (map news) is set.
- **`main` has the same loop for the centre line.** Arm A3 drops 650 routes on this row. 538 of them are legs the
  centre rule refuses and the knowledge passes, and 251 of those are dropped again one tick later. WP-W2's sweep
  widens the loop from the centre line to the disc. **B-263** is filed (A9.8).
- The battle moves too. The candidate's structures do not fall within the measured window: 0.0 spawned units alive
  per tick, against 0.9 on `main`.

**Prototypes** (`a9/perf-*.txt`, `perf stat` instructions on the diagnostic build, which reproduces A3 at 37.02 G and
the candidate at 48.51 G):

| Build | First leg asked | Razed | vs `main` |
|---|---|---|---|
| V3 | sweep under the knowledge, centre rule as `main` | 41.73 G | +12.7 % |
| **K** (rule off) | centre line under the knowledge | **28.96 G** | **−21.8 %** (searches 1,027 → 459) |
| **K + rule** | centre line and sweep under the knowledge | **34.76 G** | **−6.1 %** (+20.0 % over K; 149 refusals, median depth 0.026, searches 459 → 608) |

On the harness, K is identical to A3 in every column of 2,000 scenes (gap and corner). K + rule matches the candidate
in every harness figure; four gap scenes record one refusal fewer. Nearly every refusal there is a cut that the
knowledge sees too (`a9/raw-*.txt`, `a9/dev/`).

### A9.4 What the plan's rules say now

- **G-4 ends WP-W2.** Amendment 3 was its one amendment, and this G-5 stop is its second failure. B-241 stays open
  with the figures. The branch `wall-clearance-w2` is kept as the record: its D-A3, the guards' split, the L24 test
  and the evidence.
- **Under Q0154 (a), read literally, no held-leg rule can pass on `Solver`.** The rule acts on 5,600 units in each
  1,000-scene family. Every re-route of a unit in a crowd hands it to the side rule, whose two defects, the jam
  switching (B-260) and the near-contact cycle (B-264), produce own-step zig-zags on acted-on units, and the side
  rule is closed (§4.1, Q0147).
- Re-opening the work past G-4, and how acted-on units' zig-zags are judged by term, belong to the owner: **Q0160**
  (A9.8).
- **Not the owner's: B-263's fix.** It is a single-cause defect of `main` with an obvious test, so it becomes
  package WP-K now (A9.5), independent of Q0160.

### A9.5 WP-K: the route check asks what the search knows (XS to S; B-263; can start now)

**D-K.** `route_is_usable`'s first-leg test reads the route request's knowledge, as its later-leg test already does:
- the centre line is asked with `segment_is_passable` under `self.request` at radius zero, after
  `MotionPolicy::contains(end)`;
- `propose_step`'s refused-step drop asks the leg the same way.

**Verify** first that, with complete knowledge, this centre-line test gives the same verdict as `permits_segment` on
every leg of the routing corpora, as a property test. The prototype was identical on 2,000 harness scenes. If it is not
the same, D-K keeps `permits_segment` and reads the cells of structures the owner has not seen as open.

The step itself stays physical (true terrain, `probe_permits`), so an unseen structure still stops the body. Seeing it
makes the vision change, the route check then refuses the leg under the new knowledge, and the re-search routes round
it.

- **Sources.** Recast/Detour validates a path corridor with the query filter it was planned with
  (`dtPathCorridor::isValid`, `movePosition` and `optimizePathVisibility` take the planner's `dtQueryFilter`;
  **verify** the signatures). The rule: **a corridor is re-checked only against what its planner could have
  avoided.** The project's own `route_is_usable` already asks the later legs with the request. D-K makes the first
  leg agree.
- **Property** (a test). A route the search has just returned passes the check under the same knowledge, so no check
  drops a route the next search would return unchanged.
- **Red first** (`route_following_tests.rs`, constructed). A unit whose straight leg runs through a structure its
  owner has not seen keeps its route over 8 ticks with map news. It is red on `main` (dropped and re-searched every
  tick) and green with D-K. A second test checks that once the structure is seen, the route is refused and re-planned
  round it.
- **Acceptance.**
  - Every world without a knowledge mismatch is byte-identical: harness families, crowd scenes, and the matrix and
    showcases unless a moved world is traced to this case.
  - A moved world gets a first-difference trace naming the unseen structure.
  - Throughput is not worse on any row. Razed is predicted at about −22 % (prototype 28.96 G).
  - H-S1 to H-S3 and the battle rules of §4.8 apply.
  - Goldens are re-recorded only if they move.
- **Files.** `locomotion.rs` (`route_is_usable` and `propose_step`'s drop condition, with their docs),
  `route_following_tests.rs`, goldens if moved, and `DESIGN.md` §4 (B-263).
- **Order.** Merge one at a time with WP-W3, which edits other functions of the same file. §4.1's files are not
  touched.

### A9.6 WP-W2b: the held leg, rebuilt on WP-K and WP-W3 (only under Q0160 (a))

**Order.** After WP-K and WP-W3 have merged. A9.2 shows the re-searched arcs feed B-242's hand-off sawtooth, so the
held-leg rule is judged on the route following that WP-W3 builds, not on today's. Its base is `main` with both
merged.

**Code.** WP-W2's two predicate swaps and D-A3, unchanged (branch `wall-clearance-w2`), read through D-K: the sweep is
asked under the request's knowledge as well. **No constant, cooldown, hysteresis or stall gate is added.** V1, V2 and
V8 were measured and rejected (A9.2).

**Arms.** `main` (base, with WP-K and WP-W3); A3 (base plus D-A3); candidate. H-W4 as Amendment 3 split it.

**Guards** (new, red-first where stated):
- **W9-1, knowledge agreement.** WP-K's two tests, extended to the disc sweep: a leg that grazes an unseen structure is
  kept. It is red on `wall-clearance-w2`.
- **W9-2, the two traced scenes** (`sim_fixtures` tests on harness scenes corner 9,202,842 and gap 9,202,504, under
  `Solver`):
  - **Acted-on set:** Amendment 6's events.
  - **Window:** an act's window runs from the act's re-search to that unit's next search of any cause. This replaces
    Amendment 6's "from the order on", which counts a 200-tick-old act (A9.2, unit 10).
  - **The proposal's term** is read from a new unhashed diagnostic: whether the side rule bent the unit's proposal
    this tick (`Intent::threat`), exposed beside the route outcomes. It reads the side rule and does not change it.
  - **Zero tolerance (Q0154 (a))** for own-step zig-zags (the guards' 8° rule) inside a window whose three ticks carry
    no side-rule bend: the route and aim term. On the candidate this is red: 8 such zig-zags in corner (unit 11's are
    B-242's sawtooth) and 14 in gap, against 22 and 176 with a side-rule bend.
  - Zig-zags with a side-rule bend are printed with their bug row, B-260 or B-264. Under Q0160 (a) they are judged as
    uninvolved dodges are (the next bullet). Without Q0160 (a) they are asserted zero too, and WP-W2b is not built.
- **W9-3, the 1,000-scene figures**, development and HF, per family, every known-answer family:
  - `rev_amp` and `rev_amp_hi` are not above `main`'s 95 % interval (the pre-registered unpaired rule, unchanged). The
    paired interval is reported beside them.
  - New, from W9-2's diagnostic: own-step zig-zags of all units, split by term. The route-and-aim term must not be
    above `main`'s interval. The side-rule term is reported with B-260 and B-264.
- **W9-4, re-search economy.** In every family, searches per scene are reported against `main` and arm A3, with the
  re-searches that kept the same corner sequence and the repeat refusals. No bound: a refusal is the rule's work. A
  scratch counter checks every refusal: it records whether the refused leg passes the search's own predicate under
  the same knowledge. Such a leg would be re-planned into itself, which D-K forbids, so one occurrence is a stop
  (W2b-3).
- Everything else of WP-W2's acceptance and Amendments 3, 6 and 7 stands: the targets, H-W1 to H-W6, H-S1 to H-S3,
  the canyon and bubble guards with their acted-on split, the L24 test, the A3.6 counters, not worse, and the battles.

**Cost bound** (§4.7; instructions, three runs, under the gate lock):
- **razed:** not above base, which already includes WP-K. The rule's increment over the base is reported with its
  refusal count and the row's mean search cost (prototype +20.0 % over K: 149 refusals at about 30 M a search).
- **canyon:** +2.7 % ±1 pp, as WP-W2 predicted.
- **flat rows:** below +0.5 %.
- **every row:** 50 ticks/s or more (G-3).

### A9.7 Held-out set HF (registered now; WP-W2b only, run once after every development verdict is written)

| Set | Showcases (both scenarios) | Harness | Matrix (the tool's non-record seeds) | Crowd scenes |
|---|---|---|---|---|
| **HF** | 2,001–2,024 | 9,203,001–9,204,000 | 237th–260th (`--seed 240..263`), every battle | 2,025–2,032 |

- **Unused.** Checked with `git grep` over `docs/` (and the harness and test sources) on `main`, on
  `origin/unified-crowd-horizon` (the open movement branch that `docs/reviews/` names) and on `wall-clearance-w2`. The
  Horizon branch's sets are `--seed 96..143` and `9,300,001..=9,301,000`. HF's crowd seeds share no number with any
  other set. (Orchestrator, at filing: HF was first drafted on showcases 1,073–1,096, matrix 189th–212th and crowd
  1,097–1,104, which the Horizon fix plan (`horizon-fix`, Amendment 7 §11.7, HZ-A and HZ-H) had registered the same
  day; HF moved to the ranges above, unused on `main` and on `horizon-fix`.)
- **WP-K needs no held-out set.** Its acceptance is identity outside the traced case.
- **HC is closed for every package.** Its two traced scenes are W9-2's development scenes.

### A9.8 Stop rules (WP-K and WP-W2b) and records

**Stop rules.**
- **K-1.** A moved world whose first difference is not a leg the knowledge passes and the truth refuses: stop.
- **K-2.** A throughput row above `main` by more than the flat-row line (+0.5 % instructions), or below the floor:
  stop and attribute.
- **W2b-1.** Q0160 is not answered (a): WP-W2b is not built.
- **W2b-2.** A W9 guard red, or any guard of A9.6 red: stop. Nothing is tuned.
- **W2b-3.** A refused leg that the search's own predicate passes under the same knowledge (W9-4's counter): a
  wiring defect of D-K, found and fixed as G-2 says for H-W4. It does not count as an amendment.
- **W2b-4.** HF contradicts a development direction (G-5): stop.
- **W2b-5.** The razed bound or the floor fails: stop and attribute.
- **W2b-6.** A failure whose cause lies in a §4.1 file: a bug row and a stop (G-1).
- **W2b-7.** WP-W2b has no amendment of its own: its first failure ends it, B-241 stays open, and the owner hears it
  through Q0160's addendum.
- G-1 to G-7 apply to both packages.

**Records** (this commit):
- **B-263** (new, open): the route check refuses on facts the search cannot see (A9.3). It is fixed by WP-K.
- **B-264** (new, open): the side rule's near-contact two-tick cycle (A9.2). It is under the side rule, which §4.1
  closes.
- **Q0160** (new, open): may the held-leg work continue past G-4 as WP-W2b, and how are acted-on units' zig-zags
  judged by term? Default (b): WP-W2 ends; WP-K and WP-W3 go on; WP-W2b is not built.
- `DESIGN.md` §4 gains B-263 and B-264. This commit does not touch B-241's or B-260's rows. The records step that
  lands the branch's records adds WP-W2's second stop, this amendment and Q0160 to B-241, and gap unit 10's trace to
  B-260.

**Build order** (§8 gains):

| Step | Package | Starts when |
|---|---|---|
| — | WP-K | now (XS to S; one building agent) |
| 5 | WP-W3 | unchanged; WP-K and WP-W3 merge one at a time |
| 5b | WP-W2b | after WP-K and WP-W3 merge, and only under Q0160 (a) |

## As built

| WP | State | Branch, evidence |
|---|---|---|
| WP-H3 | **Built**, not merged. The known-answer row gains `shove_e`, the last column: D-SHOVE-E of both sides per scene, with the matrix's touching rule (`ContactBody::enemy_offset`, which both meters now call). It is red-first, and no world moves: every harness CSV outside the column is identical to `main`'s, and the matrix is byte-identical. The base is in A5.4. B-193 stays open | branch `harness-h3`; evidence `2026-11-27-gated-movement` §13 |
| WP-C1 | **Done** under Q0149 (a) and Q0152 (a) (Amendment 2 item 2). The data line (`c43acf19`: `tripod_annihilator`'s `tall_walker` class, A-11, A-12) was re-measured on `main` `b28dc64c`, and re-based on `f212ec63` (missiles) under §4.4. Only battle 26 moves, byte-identical to the measurement on `c0d17532`. B8, B9, H-S1 and H-S3 hold, every world without a colossus is byte-identical, and throughput is +0.023 % (64 × 64) and +0.013 % (canyon) in callgrind instructions. Battle 26 is restated (zerglings win 24 of 24). B4, B6 and B7′ go to B-219 and H-S2 to B-225. B-209 is fixed. No golden or sandbox changed, so the schema stays at 65. Q0149 and Q0152 are closed | branch `colossus-c1b`; evidence `2026-11-25-collision-classes` §6 |
| WP-K | **Built**, not merged (B-263 fixed). D-K as A9.5: `known_leg_permits` asks the first leg and the refused-step drop under the route request's knowledge (`1781cbe6`, `45be3a05`). The verification test finds the centre line equal to the terrain rule on every corpus leg, so the mesh form stands. Red first: the map-news test (9 searches for 1) and the property (25 of 540 fresh routes refused; 32 of 541 first legs after its draws got fixed widths); four later-leg refusals the property found are B-267, pinned. Every harness family, crowd scene, matrix battle (S, L), showcase, golden and the sandbox are byte-identical; only the `razed` throughput row moves, first at tick 13, unit 19, every one of its 756 differing verdicts a leg through unseen structure cells (K-1 holds). Razed −20.20 % instructions; other rows −5.07 % to +0.18 % (K-2 holds). W9-1 is WP-W2b's (no sweep on `main`) | branch `wp-k`; evidence `2026-11-29-wall-clearance` §WP-K |
