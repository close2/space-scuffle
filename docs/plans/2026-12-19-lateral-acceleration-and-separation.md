# Blueprint: B-92 `LateralAcceleration` and B-49 `SeparationRadius` under the `Horizon` pipeline

**Status: proposed, nothing built, start-gated.** This plan carries two rows of `DESIGN.md` §4 that WP16 of plan
[`2026-11-05-sc2-deviation-fixes`](2026-11-05-sc2-deviation-fixes.md) left with the movement engine:

- **B-92:** StarCraft II 5.0.14's `LateralAcceleration` (how sharply a moving unit can curve) is not modelled; our
  units turn their velocity freely within the hull rate (found in that plan's WP12, Amendment 18; evidence
  [`2026-11-05-sc2-deviation-fixes`](../evidence/2026-11-05-sc2-deviation-fixes.md) §13.1).
- **B-49:** `separation_radius` is read by nothing, and its values are doc 07's choices, not 5.0.14's
  `SeparationRadius` (deviation-fixes plan, row B-49; U-6).

**Start gate (binding).** No code, data or golden-replay step of this plan runs until **both**:

1. the Horizon trials in flight have landed verdicts: L (`hz-wp106`), G″ (`hz-wp111`), M (`hz-wp113`) and O
   (WP115–WP116 of plan [`2026-11-28-unified-crowd-horizon`](2026-11-28-unified-crowd-horizon.md)), and no later
   Horizon trial is between a hashed `PREREG` and its verdict; and
2. the movement-crate move of plan `2026-12-19-gate-boundary-and-sim-split` (branch `plan-gate-boundary`, WP-M1 to
   WP-M3: the pure movement code moves from `sim_core` to the new crate `sim_motion`) has landed on `main`.

Every code step below is written against **functions and types, not file paths** (§7), so it replays unchanged on
the post-move tree. If the move is withdrawn, the same steps apply inside `sim_core` (the `sim_motion` paths read as
`crates/sim_core/src/movement/…`). If a trial's verdict changes a function this plan names, WP0 records the new name
as an amendment before WP1 starts (stop rule S-5).

**Numbers.** Owner question **Q0259** (§9, two items, defaults stated). Bug **B-406** is released: the census found
nothing new outside B-49 and B-92. Checksum schema **98 is released**: the design adds no hashed state (§6.3). If WP0
finds it needs one, it takes the next free schema number at that time.

---

## Contents

1. Sources and method
2. Census: `LateralAcceleration` and `SeparationRadius` per analogue
3. What 5.0.14 says, and what it does not
4. Survey: how other movers bound curvature and spacing
5. Decisions
6. Design
7. Work packages
8. Tests
9. Owner question Q0259
10. Bars, measurement and the restatement rule
11. Stop rules
12. Risks
13. Out of scope

---

## 1. Sources and method

- **Data copies.** These are the 5.0.14 XML copies the project already cites, at `~/scratch/combat_wp3_data/<layer>/UnitData.xml`.
  They are read in the layer order of the deviation-fixes evidence (§13, and the order at line 1544 of that file):
  `core → liberty → libertymulti → swarm → swarmmulti → void → voidmulti`. A later layer overrides an earlier one, and
  `balancemulti` is read only to confirm. A unit inherits from its `parent` or, without one, from the class default
  (`<CUnit default="1">` without `id`).
- **Script.** The census was produced by `~/scratch/plan-b92/census.py` (scratch, Python standard library, run with
  `python3 -I`). It resolves `Speed`, `Acceleration`, `Deceleration`, `LateralAcceleration`, `TurningRate`,
  `StationaryTurningRate`, `Radius`, `InnerRadius`, `SeparationRadius` and `Mover` with the layer and line that set
  each one. `catalog.py` reads the shipped values from `assets/catalog/units.ron`. Output: `census.tsv`,
  `catalog.tsv`, `table.md` in the same directory. WP0 re-runs both scripts on the start tree. Until then the table
  in §2 is a planning input, not a test oracle.
- **Units.** The 5.0.14 rates are in Normal-speed units: units per Normal second for speeds, and units per Normal
  second squared for accelerations. One tick is 0.056 Normal s, so an acceleration converts as Normal × 0.003136 world
  units per tick² and a speed as Normal × 0.056 world units per tick. These are the conversions of the deviation-fixes
  evidence §13.1 and the header of `units.ron`.
- **The SC2 wiki mirror** (`~/scratch/sc2-wiki/`) is secondary to the data copies. It was not needed, because no
  value here comes from it, and none of its text appears in this plan.

## 2. Census: `LateralAcceleration` and `SeparationRadius` per analogue

"Binds above" is the turn per tick (the angle between last tick's own velocity and this tick's desired one) above
which the bound of D-2 changes the step, for a unit at its catalog top speed `v` and a lateral rate `a` per tick²:
`asin(a / v)` when `a < v`, otherwise never for any turn up to 90°. A buff raises `v`, so the bound binds sooner. For
example, a stimmed Marine analogue at 1.5 × 0.126 = 0.189 binds above 49.8°, and a Zergling analogue with Metabolic
Boost at 1.6 × 0.1652 binds above 33.1°. Hellion and Hellbat appear in 5.0.14 as `Hellion` and `HellionTank`.

| Slug | 5.0.14 unit | `LateralAcceleration` (source) | Per tick² | Catalog `max_speed` | Binds above (at catalog top speed) | 5.0.14 `SeparationRadius` (source) | Catalog `separation_radius` | Catalog `collision_radius` |
|---|---|---|---:|---:|---|---|---:|---:|
| `welder_drone` | SCV | 46 (`liberty:4733`) | 0.14426 | 0.1575 | 66.3° | 0.375 (`liberty:4744`) | 0.45 | 0.375 |
| `pulse_bot` | Marine | 46.0625 (`liberty:4823`) | 0.14445 | 0.126 | never | 0.375 (`liberty:4838`) | 0.45 | 0.375 |
| `rhino_beetle` | Roach | 46.0625 (`liberty:7189`) | 0.14445 | 0.126 | never | 0.5 (`core:42`) | 0.65 | 0.5 |
| `psi_grey` | Zealot | 46.0625 (`liberty:3180`) | 0.14445 | 0.126 | never | 0.375 (`liberty:3187`) | 0.6 | 0.5 |
| `railgun_crawler` | SiegeTank | 64 (`liberty:5078`) | 0.20070 | 0.126 | never | 1 (`liberty:5095`) | 0.85 | 0.875 |
| `flying_saucer` | Phoenix | unset | — | 0.238 | unset (Q0259 1) | 0.75 (`liberty:3696`) | 0.7 | 0.625 |
| `shock_golem` | Marauder | 69.125 (`liberty:10970`) | 0.21678 | 0.126 | never | 0.5 (`core:42`) | 0.6 | 0.5625 |
| `jet_jumper` | Reaper | 46.0625 (`liberty:4893`) | 0.14445 | 0.21 | 43.5° | 0.375 (`liberty:4911`) | 0.45 | 0.375 |
| `specter_android` | Ghost | 46.0625 (`liberty:4992`) | 0.14445 | 0.1576 | 66.4° | 0.375 (`liberty:5006`) | 0.45 | 0.375 |
| `napalm_wheeler` | Hellion | 46 (`liberty:11553`) | 0.14426 | 0.238 | 37.3° | 0.75 (`swarm:1644`) | 0.6 | 0.625 |
| `colossus_mech` | Thor | 46.0625 (`liberty:5212`) | 0.14445 | 0.1048 | never | 1 (`void:1405`) | 1.0 | 1.0 |
| `vector_interceptor` | VikingFighter | unset | — | 0.154 | unset (Q0259 1) | 0.75 (`liberty:6858`) | 0.7 | 0.75 |
| `repair_shuttle` | Medivac | 1000 (`void:1489`) | 3.13600 | 0.14 | never | 0.75 (`liberty:5465`) | 0.7 | 0.75 |
| `sky_bastion` | Liberator | unset | — | 0.1888 | unset (Q0259 1) | 0.75 (`void:3328`) | 0.7 | 0.75 |
| `cloak_gunship` | Banshee | unset | — | 0.154 | unset (Q0259 1) | 0.75 (`liberty:5392`) | 0.7 | 0.75 |
| `omni_probe_drone` | Raven | unset | — | 0.1652 | unset (Q0259 1) | 0.625 (`liberty:5598`) | 0.7 | 0.625 |
| `grav_harvester` | Probe | 46 (`liberty:3076`) | 0.14426 | 0.1575 | 66.3° | 0.375 (`liberty:3084`) | 0.45 | 0.375 |
| `warp_strider` | Stalker | 46 (`liberty:3965`) | 0.14426 | 0.1652 | 60.8° | 0.625 (`liberty:3974`) | 0.6 | 0.625 |
| `prism_weaver` | Sentry | 46 (`liberty:11305`) | 0.14426 | 0.14 | never | 0.625 (`liberty:11311`) | 0.45 | 0.5 |
| `astral_vagrant` | Adept | 46.0625 (`void:3202`) | 0.14445 | 0.14 | never | 0.5 (`core:42`) | 0.45 | 0.5 |
| `cerebral_elder` | HighTemplar | 46 (`liberty:3260`) | 0.14426 | 0.1129 | never | 0.375 (`liberty:3330`) | 0.45 | 0.375 |
| `shadow_visitor` | DarkTemplar | 46.0625 (`liberty:3355`) | 0.14445 | 0.1576 | 66.4° | 0.375 (`liberty:3405`) | 0.45 | 0.375 |
| `void_goliath` | Immortal | unset | — | 0.126 | unset (Q0259 1) | 0.625 (`liberty:10745`) | 0.7 | 0.75 |
| `tripod_annihilator` | Colossus | 46.0625 (`liberty:4044`) | 0.14445 | 0.126 | never | 0.75 (`liberty:4052`) | 1.0 | 1.0 |
| `stealth_eye_orb` | Observer | unset | — | 0.1129 | unset (Q0259 1) | 0.5 (`core:42`) | 0.45 | 0.5 |
| `phase_prism_saucer` | WarpPrism | 57 (`liberty:3826`) | 0.17875 | 0.1652 | never | 0.875 (`liberty:3834`) | 0.7 | 0.875 |
| `prismatic_saucer` | VoidRay | unset | — | 0.154 | unset (Q0259 1) | 0.75 (`liberty:3768`) | 0.7 | 1.0 |
| `mothership_carrier` | Carrier | 46.0625 (`liberty:3484`) | 0.14445 | 0.1048 | never | 1.25 (`liberty:3492`) | 1.25 | 1.25 |
| `saucer_interceptor` | Interceptor | unset | — | 0.42 | unset (Q0259 1) | 0.25 (`liberty:3566`) | 0.25 | 0.25 |
| `nectar_worker` | Drone | 46.0625 (`liberty:7042`) | 0.14445 | 0.1575 | 66.5° | 0.375 (`liberty:7125`) | 0.45 | 0.375 |
| `razor_mantis` | Zergling | 46.0625 (`liberty:7555`) | 0.14445 | 0.1652 | 61.0° | 0.375 (`liberty:7564`) | 0.45 | 0.375 |
| `volatile_tick` | Baneling | 46.0625 (`liberty:9312`) | 0.14445 | 0.14 | never | 0.375 (`liberty:9321`) | 0.45 | 0.375 |
| `mortar_stag` | Ravager | 46.0625 (`liberty:996`) | 0.14445 | 0.154 | 69.7° | 0.5 (`core:42`) | 0.6 | 0.75 |
| `thorn_viper` | Hydralisk | 46 (`liberty:7677`) | 0.14426 | 0.126 | never | 0.5 (`core:42`) | 0.6 | 0.625 |
| `burrow_scorpion` | LurkerMP | 46.0625 (`liberty:715`) | 0.14445 | 0.1652 | 61.0° | 0.75 (`liberty:740`) | 0.7 | 0.9375 |
| `sonic_bat` | Mutalisk | unset | — | 0.224 | unset (Q0259 1) | 0.5 (`core:42`) | 0.6 | 0.5 |
| `sky_leviathan` | Corruptor | unset | — | 0.1888 | unset (Q0259 1) | 0.625 (`liberty:11232`) | 0.7 | 0.625 |
| `spore_matriarch` | BroodLord | unset | — | 0.105 | unset (Q0259 1) | 1 (`liberty:11121`) | 1.0 | 1.0 |
| `stag_behemoth` | Ultralisk | 46.0625 (`liberty:8016`) | 0.14445 | 0.1652 | 61.0° | 1 (`liberty:8023`) | 1.0 | 1.0 |
| `hive_matron` | Queen | 46 (`liberty:11421`) | 0.14426 | 0.0524 | never | 0.875 (`liberty:11429`) | 0.7 | 0.875 |
| `mycelium_shaman` | Infestor | 46 (`liberty:10063`) | 0.14426 | 0.126 | never | 0.5 (`core:42`) | 0.6 | 0.625 |
| `tongue_chameleon` | Viper | 46.0625 (`swarm:2340`) | 0.14445 | 0.1652 | 61.0° | 0.75 (`swarm:2371`) | 0.7 | 1.0 |
| `amber_pollen_dome` | Overlord | 46.0625 (`liberty:7367`) | 0.14445 | 0.036 | never | 0.75 (`liberty:7377`) | 0.7 | 1.0 |
| `brood_mite` | Broodling | 46.0625 (`liberty:11174`) | 0.14445 | 0.1654 | 60.9° | 0.375 (`liberty:99`) | 0.375 | 0.375 |
| `amber_ferry_dome` | OverlordTransport | 46.0625 (`liberty:927`) | 0.14445 | 0.05118 | never | 0.75 (`liberty:961`) | 0.75 | 1.0 |
| `napalm_brawler` | HellionTank | 46 (`swarm:939`) | 0.14426 | 0.126 | never | 0.75 (`swarm:954`) | 0.75 | 0.625 |
| `twin_soul_avatar` | Archon | 46 (`liberty:3619`) | 0.14426 | 0.1575 | 66.3° | 0.75 (`liberty:3667`) | 0.75 | 1.0 |
| `star_dreadnought` | Battlecruiser | unset | — | 0.105 | unset (Q0259 1) | 1.25 (`liberty:5527`) | 1.25 | 1.25 |

**Mode locomotion** (the `locomotion: Some(..)` entries of mode rows in `units.ron`):

| Mode row | 5.0.14 unit | `LateralAcceleration` | Catalog field after WP1 |
|---|---|---|---|
| Infestor analogue, burrowed (moves) | `InfestorBurrowed` | 46 (`liberty:10150`) | `Some(0.14426)` |
| Viking analogue, assault (ground) | `VikingAssault` | unset | `None` (Q0259 item 1) |
| Roach analogue, burrowed (`max_speed` 0) | `RoachBurrowed` | unset | `None` (no motion) |

**Not in the catalog**, recorded for completeness: Tempest 2.0625 (`voidmulti:1053`; its `swarm:1467` value of
46.0625 is overridden), Cyclone 64 (`void:869`), Overseer siege mode 0 (`voidmulti:1222`, a mode with `Speed` 0).
`SMCHARACTER` 46.0625 (`core:179`) is a story-mode template, not a class default: no `CUnit` default sets
`LateralAcceleration`. This is why "unset" in the table is a real absence, and it is what Q0259 item 1 asks about.

**Summary.**
- 35 of the 48 analogues set `LateralAcceleration`, 31 of them to 46 or 46.0625. The exceptions are the Siege Tank
  (64), the Marauder (69.125), the Warp Prism (57) and the Medivac (1000, `void:1489`, instant).
- The bound binds at base speed for 15 analogues. They are the fast ground units (the Hellion above 37.3°, the
  Reaper above 43.5°, the Zergling, Stalker, Lurker, Ultralisk and Broodling analogues near 61°), the workers and
  the Ghost and Dark Templar analogues (about 66°), the Ravager analogue (69.7°), and the air Viper (61°). For the
  other 20 it never binds at base speed.
- 13 analogues leave it unset: the ground Immortal, and every air unit (the Interceptor included) except the
  Medivac, Carrier, Warp Prism, Viper and the two Overlords.
- `SeparationRadius` is set (or inherited from `core:42`, 0.5) for every analogue. The shipped `separation_radius`
  differs from it for **38 of 48**. The shipped value is above 5.0.14's for the 0.375 infantry (0.45), and below it
  for, among others, the Hellion (0.6 against 0.75) and the Siege Tank (0.85 against 1).

## 3. What 5.0.14 says, and what it does not

- **Named.** For each unit the data give `LateralAcceleration` next to `Acceleration`, `Deceleration`, `Speed`,
  `TurningRate` and `StationaryTurningRate`, and `SeparationRadius` next to `Radius` and `InnerRadius`.
- **Not documented.** How the engine applies either field is undocumented. Neither the data copies nor the editor
  strings in them describe it. The deviation-fixes evidence §13.1 met the same gap for `Acceleration` and
  `Deceleration`, and stated its rule as "the plain reading of the field names". This plan does the same, and says so
  wherever it does:
  - **`LateralAcceleration`:** the largest rate at which a moving unit's velocity may change across its direction of
    motion. The component along it is governed by `Acceleration` and `Deceleration`, the vehicle "friction-circle"
    split. A value of 1000, like `Acceleration` 1000, is instant.
  - **`SeparationRadius`:** the radius by which a unit keeps its distance from other moving units. Body contact stays
    at `Radius`, which the catalog carries as `collision_radius`, and terrain contact stays at `InnerRadius`, which it
    carries as `terrain_radius` ([Q0035](../questions/closed/0035-melee-contact-rules.md) and U-6 leave the governing
    radius open). This reading is the weaker one, so it is built only as a measured arm (D-6) and asked about in Q0259
    item 2.
- **Unset is not zero motion.** An unset `LateralAcceleration` reads as 0. Taken literally, an Immortal could never
  curve while moving, and the game shows otherwise. The plan therefore treats unset as unbounded, as
  [Q0067](../questions/closed/0067-unset-deceleration.md) treated an unset `Deceleration`, and asks Q0259 item 1.

## 4. Survey: how other movers bound curvature and spacing

| Approach | What it bounds | Fit here |
|---|---|---|
| Reynolds' steering vehicles (1999), with `max_force` truncating the steering vector | the whole Δv per tick, one isotropic limit | Too coarse: 5.0.14 has separate along-track and lateral rates |
| Vehicle friction circle or ellipse (Kamm circle; the tangential/normal split of vehicle dynamics) | Δv split into a part along the current velocity and a part across it, each with its own limit | **Chosen (D-2)**: it maps one to one onto `Acceleration`/`Deceleration` and `LateralAcceleration` |
| Dubins / Reeds–Shepp paths (minimum turning radius `r = v²/a`) | the route's curvature, at planning time | Rejected: routes come from `sim_map`'s funnel and are not curvature-aware, and replanning them is out of scope. The bound acts at execution, so the radius emerges from it |
| Dynamic Window Approach (Fox, Burgard and Thrun 1997); acceleration-velocity obstacles (van den Berg et al. 2011) | the search: only velocities reachable within one tick are candidates | Recorded follow-up: it would change Horizon's free-arc search itself, and that search is what the trials tune. It is used only if stop rule S-2 fires (bounded steps entering shadows) |
| Boids separation (Reynolds 1987), with a separation radius and its own weight | spacing among flockmates beyond contact | The reading of D-6. Under `Horizon` the analogue is the radius sum behind a moving ally's body shadow, not a new force |

The bound replaces no part of Horizon's own turn shaping. `turned_step`'s linear turn drop and the heading continuity
rules (`apply_heading_continuity`, `HORIZON_CONTINUITY_KNEE`, `HORIZON_REVERSE_SETTLE_ANGLE`) are chosen and tuned by
the Horizon plan. The bound is a physical limit applied after them, so a Horizon trial never has to know about it.

## 5. Decisions

- **D-1. Data, not code.** Every value comes from `units.ron`, and no Rust names a unit. `UnitArchetype` gains the
  optional capability field `lateral_acceleration: Option<SimScalar>` (world units per tick²; `None` = unbounded,
  Q0259 item 1). Mode locomotion (`StanceLocomotionDef` and the archetype's mode locomotion) gains the same field. In
  RON the field is **required**, written as `Some(x)` or `None` with a comment that cites the layer and line or says
  "unset". A row that forgets it fails to load instead of silently taking a default. The derived Nocturne Coven rows
  take it from their Swarm source rows through `catalog/derivation.rs`, like every other locomotion field (plan
  [`2026-12-09-nocturne-coven-faction`](2026-12-09-nocturne-coven-faction.md)). Validation rejects negative values and
  zero; zero is spelled `None`.
- **D-2. The bound is the friction-circle split of own motion.** Let `p` be last tick's own velocity
  (`MotionEntry::own_velocity`), `d` this tick's proposed own step (after the pipeline's avoidance, before the hull
  gate and collisions), `u = p / |p|`, `n` its left normal and `a` the archetype's lateral rate. Write
  `Δ = d − p = t·u + s·n`. If `|s| ≤ a`, or `p = 0`, or `a` is `None`, the step is `d`, unchanged. Otherwise it is
  `p + t·u + sign(s)·a·n`.
  - The along-track part `t` is untouched. It stays governed by the existing step budget and braking rule (WP12 of
    the deviation-fixes plan; Q0067's scope).
  - Since `|p + t·u|² + a² ≤ |p + t·u|² + s² = |d|²`, the bounded step is **never longer than `d`**: never faster
    than the budget and never past the goal gap. No re-cap is needed, and a property test checks it (T-3).
  - Its direction lies between `p` and `d`, so the bound never turns a unit the wrong way.
- **D-3. One call site, every pipeline.** The bound applies where locomotion commits an actor's own step: on the
  `MotionProposal` velocity just before `gate_step_by_facing` (the `turn_before_move` hull gate), under both
  `MovementPipeline::Horizon` and `Solver`, ground and air. It is a unit-data rule, not a crowd rule, like D-A3, which
  applies under every pipeline (Horizon plan §15.1 item 3). Collision pushes, glides that carry `own_velocity`,
  teleports (Blink, Shadow Stride) and cliff-jump arcs are not own steps chosen this tick and are not bounded. A cliff
  jumper's walking steps are bounded.
- **D-4. The hull is unchanged.** `turn_rate` (`TurningRate`) and the stationary rate keep governing facing. The hull
  follows the bounded velocity. A `turn_before_move` unit is gated on the bounded step's direction.
- **D-5. Separation values become 5.0.14's (B-49, first half).** `separation_radius` takes 5.0.14's
  `SeparationRadius` for every analogue (§2 table). While nothing reads it, this change is inert: byte-identical
  matrix and goldens is its own test (bar B-0).
- **D-6. Separation as spacing is a measured arm (B-49, second half; Q0259 item 2).** Arm `D-B49` applies under
  `Horizon` only. In the body shadow a walker casts for a **moving ally** (`cast_moving_ally_shadow`, `emit_comoving_bumper`), the radius sum
  becomes `max(r_coll(w) + r_coll(o), r_sep(w) + r_sep(o))`. Enemies, standing or holding bodies, structures and
  every contact or collision test keep collision radii, so the arm can widen a column's spacing but never lets bodies
  overlap. It is kept only if it meets the bars of §10 and passes the pre-registered spacing check SP-1. Otherwise it
  is reverted, the data half stays, and B-49 narrows to "values corrected; which radius spaces moving units stays
  open".
- **D-7. No new hashed state.** The bound reads `own_velocity`, which has been hashed since schema 72, and the
  archetype, which the catalog fingerprint already covers. Schema 98 is released.
- **D-9. Unset `LateralAcceleration` is unbounded (Q0259 item 1 (a), owner 2026-12-21).** The 13 analogues of §2
  whose 5.0.14 value is unset carry `None`, which `lateral_bound` leaves unchanged (D-2), as Q0067 read an unset
  `Deceleration`. (b) (46.0625) and (c) (a measured value) are not taken; a value later measured in the editor or a
  unit tester replaces `None` by a data edit and an amendment (R-1). The catalog field already exists on the
  clean-room line as an optional RON field (`lateral_acceleration: Option<f32>` in `catalog.rs` of branch
  `cleanroom-int`; not yet on `main`). D-1 says the field is *required* in RON (`Some(x)` or `None`, so that a
  forgotten row fails to load); WP0 reconciles the two when the first of them lands on `main`, and records the choice
  as an amendment (S-5), keeping one field and one loader.
- **D-10. `SeparationRadius` is corrected, and one spacing rule is trialled (Q0259 item 2 (a), owner 2026-12-21).**
  D-5 (the values become 5.0.14's) and D-6 (arm `D-B49`) stand as written; the arm is kept only if it meets §10's
  bars and SP-1, otherwise it is reverted and the corrected values stay (S-4). (b) and (c) are not taken. The owner's
  answer names `Horizon` for the trial. The clean-room plan's §12.1 stops the Horizon trials and its §12.2 would
  measure this plan's bars under `Cleanroom` and supersede D-B49 by its D-ε4 unless prototype P-3 shows a use; WP0
  settles with the orchestrator which pipeline carries the trial, and until then WP3 step 2 stays as written
  (a `Horizon` arm).
- **D-8. Plain reading, stated.** The design of D-2 and D-6 is the plain reading of the field names (§3), recorded as
  such in the code's `///` docs and in `DESIGN.md`, like WP12's acceleration rule.

## 6. Design

### 6.1 The pure function (in `sim_motion` after the move)

```text
/// The own step `desired` (world units per tick) bounded by a lateral rate `lateral`
/// (world units per tick², `None` = unbounded) against last tick's own velocity `prev`.
fn lateral_bound(prev: SimVec2, desired: SimVec2, lateral: Option<SimScalar>)
    -> Result<SimVec2, MovementMathError>
```

- **Where.** It lives next to the other pure kinematics helpers (`checked_vec_scale`, `direction`; `math.rs` in the
  inventory of the gate-boundary plan §5.1, `sim_motion/src/math.rs` after the move). It has a `///` doc that states
  the D-8 plain reading, units, and the property `|result| ≤ |desired|`.
- **Arithmetic.** Fixed point only: `SimScalar` and `SimVec2`, the checked operations of plan
  [`50-round7-checked-movement-arithmetic`](50-round7-checked-movement-arithmetic.md), and `direction()` for `u`. The lateral part `s` is the
  cross product `u × Δ`, the along-track part `t` the dot product `u · Δ`, both checked. There is no float, no
  trigonometry and no lookup. An overflow returns `MovementMathError`, like every movement helper (no `.unwrap()`, no
  silent clamp).
- **Cost.** Per moving actor and tick: one normalisation, two dot or cross products, one comparison. O(1), with no
  allocation. Bar B-4 measures it.

### 6.2 The call site (stays in `sim_core`)

- **Data flow.** `MotionEntry` gains `lateral_acceleration: Option<SimScalar>`. It is filled where `MotionEntry` is
  built from the archetype, or from the active mode locomotion when the unit is in a mode that moves.
- **Where it is called.** Locomotion's per-actor step (the function that ends in `gate_step_by_facing` and the
  terrain settle) calls `lateral_bound(entry.own_velocity, proposal.velocity, entry.lateral_acceleration)` on the
  proposal before the hull gate, and moves the proposal's position by the difference between the bounded and the
  proposed step. The terrain settle (`settle_on_terrain`, `slide_along_wall`) runs after it, as today, so a bounded
  step that grazes a wall is settled like any other step.
- **Under `Solver`.** The same call site is used. The solver's ringed and band steps (`bound_friendly_horizon_step`)
  are proposals like Horizon's.
- **Invariant added to the locomotion module docs.** "A unit's own step never changes its velocity across its last
  own direction of motion by more than its archetype's `lateral_acceleration` per tick." Collision pushes are not its
  own motion.

### 6.3 Checksum and replay

- **No schema change.** No new entity field (D-7), so checksum schema 98 is released.
- **Golden replays.** WP2 and, if kept, WP3 move battle outcomes and golden replays. Per the batch-landing rule, the
  goldens are re-recorded **once** on the batch tip the orchestrator names, not on each branch.
- **Determinism.** The determinism jobs (Linux, Windows, macOS ARM64, `wasm32-wasip1`, debug and release) must stay
  green. The function has no platform-dependent operation.

## 7. Work packages

All WPs are **start-gated** (head of the plan). Each code step names functions, not files, so it replays on the
post-move tree. The orchestrator assigns each WP's branch from the `main` of its day.

- **WP0: preconditions and baseline** (docs plus scratch, Sonnet).
  - Confirm the start gate (trial verdicts landed; `sim_motion` on `main`).
  - Re-verify numbers (Q0259 state, the next free bug and schema).
  - Re-run `census.py` and `catalog.py` on the start tree. If any value differs from §2, write an amendment.
  - Confirm that every function named in §6 and D-6 still exists. If one was renamed, write an amendment (S-5).
  - Measure the **baseline** on the start tree with the instruments of §10 and store it in `~/scratch/<WP0 branch>/`.
- **WP1: catalog field, inert** (Opus).
  - `UnitArchetype::lateral_acceleration`, the mode-locomotion field, loader, validation, derivation for the Coven
    rows, and `units.ron` values with sourced comments.
  - No reader: bar B-0 (byte-identical matrix and goldens).
  - Tests: T-1, T-2.
- **WP2: the bound** (Opus).
  - `lateral_bound` (§6.1), the `MotionEntry` field and the call site (§6.2).
  - Tests: T-3 to T-7.
  - Measurement against the WP0 baseline (§10), and the restatement of every changed matrix winner with a trace.
  - `DESIGN.md` Movement row and the B-92 row (fixed or narrowed).
- **WP3: separation, data then arm** (Opus).
  - Step 1: correct the `separation_radius` values (D-5), with bar B-0 as for WP1.
  - Step 2: arm `D-B49` (D-6) behind Q0259 item 2's answer or its default, tests T-8 and T-9, and §10 plus SP-1.
  - Keep or revert per S-4, and set the B-49 row accordingly.
- **WP4: bookkeeping** (Sonnet).
  - Evidence file `docs/evidence/<date>-lateral-acceleration-and-separation.md`, the README row status, the
    deviation-fixes plan's B-49 and B-92 lines (an amendment, numbered at the time), and the `DESIGN.md` §4 rows.

**Next steps after Q0259's answers (2026-12-21; nothing is built by this note).** The WPs above carry them; this
table names what each answer turns on. All are still start-gated.

| Row | Step | Answer | Size and model | Depends on |
|---|---|---|---|---|
| WP0 (addition) | Reconcile `UnitArchetype::lateral_acceleration` with the optional field the clean-room line built (D-9); decide with the orchestrator which pipeline carries the D-B49 trial (D-10) | 1 (a), 2 (a) | S, Sonnet | start gate |
| WP1 | Catalog field and values; the 13 unset analogues are `None` (unbounded), no reader (B-0) | 1 (a) | M, Opus | WP0 |
| WP3 step 1 | `separation_radius` corrected to 5.0.14 for the 38 differing rows, inert (B-0); independent of the Horizon trials, may land at any time (clean-room plan §12.2) | 2 (a) | S, Opus | WP0 |
| WP3 step 2 | Arm `D-B49`, one spacing rule, kept or reverted by S-4 | 2 (a) | M, Opus | WP3 step 1, WP2 measured |

WP1 and WP3 step 1 may share one branch. WP2 and WP3 step 2 are separate branches, measured separately, each on the
tip that holds the previous WP, so that each change's effect is attributable.

## 8. Tests

Tests follow the charter (§4). Test code names no unit: tests pick archetypes from the loaded catalog by capability
and data (for example "the ground archetype with the smallest `lateral_acceleration / max_speed`"), or build them
with `sim_fixtures`.

| ID | Kind | File (post-move) | What it checks |
|---|---|---|---|
| T-1 | catalog unit | `sim_core` catalog validation tests | a negative or zero `lateral_acceleration` is rejected; a row without the field fails to load; `None` loads; a mode locomotion carries its own value |
| T-2 | integration | `crates/sim_core/tests/runtime_catalog_tests.rs` (extended) | the runtime catalog loads the field; every derived Coven row equals its Swarm source row's value; editing the RON value changes the archetype without recompiling |
| T-3 | property | `sim_motion` unit tests of `lateral_bound` | for random `prev`, `desired` and `lateral`: `|result| ≤ |desired|`; the lateral change is `≤ lateral` (plus one fixed-point ulp); the result is unchanged when `prev = 0`, when `lateral` is `None`, or when `|s| ≤ lateral`; the along-track part equals `desired`'s; the result lies between the two directions |
| T-4 | unit | same | exact axis cases: a 90° turn at 0.238 with lateral 0.14426 gives `(t = −0.238, s = 0.14426)`; a 180° reversal is unchanged (it is all along-track); a straight step is unchanged |
| T-5 | integration | `crates/sim_core/tests/lateral_acceleration_tests.rs` (new) | on an open map, the archetype that binds most (data-chosen) on an L-shaped move order: the curvature implied by successive own velocities never exceeds `lateral / |v|²` (plus ε); it arrives (no orbit) within the straight-line time × 1.5; an archetype with `lateral ≥ max_speed` walks a byte-identical path with and without the bound (the rule is inert where it should be) |
| T-6 | integration | same | an air archetype with `None` is unchanged; collision pushes are not bounded (a pushed idle unit moves as before); a `turn_before_move` archetype is gated on the bounded direction |
| T-7 | integration | same, `Solver` and `Horizon` | the bound acts identically under both pipelines for a lone walker (same positions tick by tick) |
| T-8 | unit | `sim_motion` Horizon tests | D-B49: the moving-ally shadow's radius sum is the max of collision and separation sums; enemy, standing and structure shadows are unchanged |
| T-9 | integration | `crates/sim_core/tests/` crowd test (extended) | under D-B49, no two bodies overlap beyond the contact solver's tolerance in crowd scenes 1–8, and a column of moving allies keeps a centre spacing ≥ the separation sum while unobstructed |

Subjects of `docs/guides/test-gates.md` for `sim_core` and `sim_motion` are kept; the gate catalog `suites.ron` gains
the new test file in the tier the guide names for movement integration tests.

## 9. Owner question Q0259

Filed as `docs/questions/open/0259-lateral-acceleration-and-separation.md` (now `closed/`). Blocking: no; the plan is start-gated
anyway. **Answered by the owner on 2026-12-21: item 1 (a) and item 2 (a), the defaults** (D-9, D-10; closed in
`docs/questions/closed/`). The options are kept below as asked.

1. **Unset `LateralAcceleration`** (13 analogues, §2): (a) **default:** unbounded, as Q0067's unset `Deceleration`;
   (b) treat unset as 46.0625, the most common value (it binds only for fast units, so it would change the Phoenix,
   Mutalisk, Liberator and Interceptor analogues most); (c) take a value from the editor or a unit test when one is
   measured.
2. **`SeparationRadius` as spacing:** (a) **default:** correct the values (D-5) and build arm D-B49 (D-6), kept only
   if it meets the bars; (b) correct the values and keep them unread (B-49 narrowed to the reading); (c) no change.

## 10. Bars, measurement and the restatement rule

These are pre-registered: WP2 and WP3 step 2 are each run once against the WP0 baseline, and nothing is tuned. No
held-out set (HZ-A, HZ-H, HZ-B2, HZ-C2, HC, HF, HE, seeds 500,001–500,016) and no XD seed is used. Owner rule Q0162
(no fitting to the test set) applies.

- **B-0 (inert steps):** WP1 and WP3 step 1 leave the matrix of record, the clashes and every golden replay
  byte-identical.
- **B-1 (correctness):** T-1 to T-7 (WP2) or T-8 and T-9 (WP3) are green, and `cargo gate quick` is green.
- **B-2 (no new stall):**
  - matrix seeds of record: no run gains a time-out, a zero-engagement side, or a unit whose B-377 stall count rises
    above the baseline's maximum;
  - crowd scenes 1–8: the stall count is not above the baseline;
  - showcase (9 seeds): no new stalled unit.
- **B-3 (movement quality, showcase 9 seeds, `route_trace`):** M-1 touching ≤ baseline × 1.05, M-3 wall reversals ≤
  baseline + 1, M-4 ticks lost ≤ baseline × 1.05. Reversal classes (`reversal_classes.csv`): R-B plus R-D not above
  the baseline.
- **B-4 (cost):** instructions per tick (callgrind) ≤ +1 % on each of the 14 throughput scenarios, and the charter's
  25 ticks/s floor holds (an instruction-count bar, as Q0253 option 2 argues; if Q0253 is answered "keep wall clock",
  B-4 follows that answer).
- **B-5:** the determinism jobs are green.
- **SP-1 (WP3 step 2 only):** in the showcase, the median spacing of marching allied columns moves toward the
  separation sums (it must not move away from them), with no unit overlapping.

**Restatement rule (owner Q0190 (a); charter §8).** A changed winner in the matrix or the showcase is not a bar.
Better movement and a genuine 5.0.14 rule may flip close battles. Each changed winner is recorded with a
first-difference trace (`sim_fixtures::trace`: first tick and unit that differ, and the cause chain to the outcome) in
the evidence file, and the battle's claim in `DESIGN.md` is restated. The change is never held for it. It is a bug
only if the trace shows broken behaviour (a unit stalls instead of engaging a reachable target, or orbits its goal).
That is stop rule S-1.

## 11. Stop rules

- **S-1 (broken behaviour):** a trace attributes a new stall, a time-out or an orbit to the bound. An orbit is a unit
  whose distance to its step goal does not fall for 25 ticks while unobstructed. Stop: revert WP2 on its branch,
  record the cases, and write an amendment proposing the reachable-window follow-up (§4, DWA). Constants are never
  tuned to pass.
- **S-2 (bounded steps into shadows):** the WP2 measurement shows bounded steps entering a Horizon body shadow (a
  contact within 2 ticks of a bound that bit) more than 1 % of bound ticks over the showcase. Stop as for S-1: the
  remedy is the reachable-window search, which needs its own Horizon amendment.
- **S-3 (cost):** B-4 fails and the profile charges the bound itself with over 1 %. Stop and profile, without
  restructuring under time pressure.
- **S-4 (WP3 arm):** D-B49 fails B-2, B-3 or SP-1. Revert the arm, keep the corrected values (B-0 proves them inert),
  and narrow B-49.
- **S-5 (moved ground):** after the crate move or a trial verdict, a function this plan names is gone or its
  semantics changed (for example `own_velocity` no longer being own motion only). Write an amendment before any code.
- **S-6 (answers):** Q0259 was answered with its defaults (2026-12-21), so this rule does not fire. Had it been
  answered otherwise, follow the answer. Item 1 (b) or (c) changes only
  WP1's data and re-runs WP2's measurement. Item 2 (b) removes WP3 step 2, and item 2 (c) removes WP3.

## 12. Risks

- **R-1:** the plain reading may not be the engine's rule. It is recorded as such (D-8), and a measured editor or
  unit-tester value replaces it through an amendment.
- **R-2:** the bound changes the fast-unit fights (the Hellion, Zergling and Reaper analogues, stimmed infantry)
  and can flip close matrix battles. The restatement rule of §10 applies; this is expected, not a failure.
- **R-3:** Horizon's avoidance and the bound disagree: a bounded step points nearer a shadow than chosen. S-2
  measures it, and the reachable-window search is the remedy.
- **R-4:** the crate move renames the code this plan names. The start gate and S-5 cover it.
- **R-5:** the WP1 field touches every row, including the Coven rows. T-2 checks derivation, and B-0 checks inertness.

## 13. Out of scope

Each item is recorded here so it can be brought back (charter §8 scoping):

- braking for orders that end without arriving, and for pursuit (Q0067's scope, unchanged);
- finite `Deceleration` for unset rows (Q0067);
- turning radius in route planning (Dubins);
- the reachable-window search (follow-up behind S-1 and S-2);
- missiles (their `turn_rate` is a mover field, plan `2026-11-27-missile-throws-and-escorts`, and B-253);
- flying structures (no catalog structure moves today);
- the other WP16 items of the deviation-fixes plan (B-5, B-13, B-50, M-21, U-5, U-7, U-23).
