# Blueprint: Stopping to Attack — `AllowedMovement Slowing` and `NoDeceleration` (B-178, B-181)

This plan settles two rows of the bug register against StarCraft II 5.0.14, on the movement pipeline `Horizon`
(plan [`2026-11-28-unified-crowd-horizon`](2026-11-28-unified-crowd-horizon.md)):

- **B-178.** `AllowedMovement Slowing` is read as `Stopped`. In 5.0.14 a `Slowing` weapon may start while its unit
  still decelerates; a weapon with no `AllowedMovement` (`Stopped`) starts only when its unit is at rest.
- **B-181.** `LegacyOptions NoDeceleration` is not modelled. In 5.0.14 the SCV's, Probe's, Drone's, Baneling's and
  Mutalisk's weapons stop their unit without deceleration when it attacks.

Both rows are about one moment: **a unit that has decided to attack stops**. How it stops (glides at its
deceleration, or halts at once) is the unit's and the weapon's data; when its weapon may start during that stop is
the weapon's `AllowedMovement`. Today neither question can arise, because pursuit brakes *before* the weapon's band
(B-39, `MotionDraft::chase` → `brake(reach)`) so that a unit with a finite deceleration arrives on the band's edge
already crawling, and the band stops it dead (`Pursuit::aim_if_in_range`). The plan moves the stop to where 5.0.14
puts it, inside the band, and then the two flags have something to act on.

A full plan is required (charter §6): it changes battle outcomes and golden replays, adds hashed state (checksum
schema), and touches `movement/locomotion.rs`, the combat phase and the catalog.

**Status of this document:** a stage 1 blueprint under charter §6, written on 2026-12-03 against `main` at
`c6118ea0` and the tree being merged as Horizon, branch `horizon-wp24` at `7984f224` (checksum schema 70 there).
Code is read from that tree; nothing here starts before Horizon is on `main` (§10).
- Line numbers drift, so search for the quoted symbol.
- Claims not confirmed while planning are marked **verify**.
- Later decisions are appended as `## Amendment N (orchestrator, YYYY-MM-DD): <decision>`, numbered from 1.
- An `## As built` section follows the merge.

**Questions and standing rules.**

| Question or rule | State | Where in this plan |
|---|---|---|
| Charter §8: mechanics follow StarCraft II 5.0.14; an unnamed difference is a bug | Standing rule | §2, every D |
| Q0067 (closed, option 2): unset `Deceleration` reads as `Acceleration`; braking extends to orders that end without arriving and to pursuit | Answered; this plan refines *where* pursuit brakes (D-2) | §2.3, D-2, §13 |
| Owner, 2026-11-29: allies may nudge attackers only within their weapon band; Hold Position never moves; enemies never push | Standing rule; hard checks | D-2 (the glide stays in the band), §8 S-1 to S-3 |
| Owner, 2026-11-20: no fitting to fixed seed sets; judge on principled properties | Followed: no tuned constant; every number is 5.0.14 data | §6, §7 |
| Owner, 2026-11-24 (charter §8): a close battle flipped by better movement is restated, not blocked | Followed | §8 S-7 |
| Q0002: scoping is the agent's call if written down | Standing rule | §13 |
| Q0061: implementation agents hand back after `cargo gate quick`; a verifier runs `cargo gate package` | Standing rule | §10 |
| New owner question | None (§12) | — |

---

## 1. Summary

| Item | Today (`horizon-wp24`) | After this plan |
|---|---|---|
| Pursuit of a target by a unit with a finite deceleration | Brakes from outside the band so that it reaches the band's edge at about its deceleration; the band then stops it dead | Chases at its speed up to the band, as 5.0.14's units do; inside the band it stops by its weapon's rule (D-2, D-3) |
| Stopping inside the band | Instant for every unit (`aim_if_in_range` sets velocity 0) | A unit with a finite deceleration glides at its deceleration, bounded by the band; a `NoDeceleration` weapon halts it at once (D-2, D-3) |
| A wind-up's hold | `Stopped` and `Slowing` hold the unit dead; `Moving` does not hold | `Stopped` holds; `Slowing` lets the unit glide on at its deceleration, unless the weapon is `NoDeceleration`; `Moving` as today (D-5) |
| When a weapon may start, by `AllowedMovement` | `Moving` anywhere; `Slowing` = `Stopped` = "not walked by its order" | `Moving` as today; `Slowing` as today; `Stopped` additionally needs the unit at rest under its own motion (D-6) |
| What the unit's own motion was | Not recorded apart from pushes (`Entity::velocity` is the achieved displacement) | `Entity::own_velocity`, hashed: the step the movement phase took for the unit, after terrain, before contact (D-1) |
| `WeaponSpec` | `allowed_movement` | + `stops_without_deceleration: bool` (`NoDeceleration`), read from the catalog (D-4) |
| Data | Carrier analogue's launch weapon `Stopped` | `Slowing` (5.0.14 `InterceptorLaunch`, a data miss found here, D-7); `stops_without_deceleration` on the five analogues of S6 |

---

## 2. What StarCraft II does

### 2.1 Sources

Game data is SC2GameData `5444e12f13`, read from `~/scratch/combat_wp3_data/<layer>/`, override chain
`core → liberty → libertymulti → swarm → swarmmulti → void → voidmulti → balancemulti`. [DATA] is the data itself,
[NOTE] Blizzard's patch notes, [COMM] community sources, [INF] an inference stated as such.

| # | Claim | Evidence | Kind |
|---|---|---|---|
| S1 | `AllowedMovement` has three editor values: stationary (no value set, the engine default), deceleration (`Slowing`), moving (`Moving`) | Plan `2026-11-23-turret-wind-up` §2.1 S2, S10; SC2Mapster forum threads (searched 2026-12-02) name the choices "stationary", "deceleration" and "moving", and advise switching "slowing" to "moving" for fire on the move ([attack move: the impossible task](https://sc2mapster.com/forums/development/data/157722-attack-move-the-impossible-task)); WP0 records the exact thread of the three names (**verify**) | [DATA], [COMM] |
| S2 | A weapon with no `AllowedMovement` waits for its unit's **full** deceleration before it begins to attack | 5.0.11 patch notes, Versus, Workers: "No longer need to wait for full deceleration before beginning to attack", with the developer comment that workers' slow deceleration "as a result of their mining behavior" made them "very unresponsive when ordered to attack nearby units" ([5.0.11 patch notes](https://news.blizzard.com/en-gb/article/23893118/starcraft-ii-5-0-11-patch-notes)) | [NOTE] |
| S3 | The 5.0.11 worker change is two weapon options, added in `voidmulti`: `AllowedMovement Slowing` and `LegacyOptions NoDeceleration 1` on `FusionCutter` (SCV), `ParticleBeam` (Probe) and `Spines` (Drone) | `voidmulti` WeaponData:102–104, :194–196, :217–219 | [DATA] |
| S4 | So a stop to attack is a deceleration that begins once the unit has decided to attack, not a braking run that anticipates the range: a worker that arrived at its range already at rest would have had nothing to wait for (S2) | S2, S3 | [INF] |
| S5 | Air units in StarCraft II begin decelerating as soon as they start their firing animation | Team Liquid community thread contrasting StarCraft II with Brood War ([oh micro where art thou](https://tl.net/forum/starcraft-2/121769-oh-micro-where-art-thou)) | [COMM] |
| S6 | Weapons with `LegacyOptions NoDeceleration 1` among the modelled analogues: `FusionCutter` (`welder_drone`, `voidmulti`:103), `ParticleBeam` (`grav_harvester`, `voidmulti`:195), `Spines` (`nectar_worker`, `voidmulti`:218), `GlaiveWurm` (`sonic_bat`, `liberty`:400), `VolatileBurst` (`volatile_tick`, `liberty`:473; not overridden in `swarm`:197 or `voidmulti`:365). Others in the data, not modelled: `Oracle` (`void`:101, `swarmmulti`:66), `OracleDisplayDummy`, `ScourgeMPWeapon`, `RepulsorCannon`, `VolatileBurstBuilding`, `VolatileBurstDummy` | Census in this planning session (`grep NoDeceleration` over every layer's WeaponData, each line mapped to its `CWeapon` id) | [DATA] |
| S7 | Weapons with `AllowedMovement Slowing` among the modelled analogues: the ten of plan `2026-11-23-turret-wind-up` §2.3 (SCV, Probe, Drone, Viking, Liberator, Banshee, Mutalisk, Corruptor, Brood Lord, Immortal) **and** the Carrier's `InterceptorLaunch` (`liberty` WeaponData:608, overridden nowhere), which the catalog lacks | `liberty` WeaponData:601–610; `assets/catalog/units.ron` `mothership_carrier` (no `allowed_movement` on either weapon entry) | [DATA] |
| S8 | Unset `Deceleration` reads as `Acceleration` (Q0067's answer); the catalog carries each analogue's converted value. Ground analogues accelerate and decelerate at 1000 (instant, within one tick); workers and air units at finite rates | `docs/questions/closed/0067-unset-deceleration.md`; `units.ron` (`deceleration` < `max_speed` for 18 analogues, among them `welder_drone`, `grav_harvester`, `nectar_worker`, `sonic_bat`, `vector_interceptor`, `sky_bastion`, `cloak_gunship`, `sky_leviathan`, `spore_matriarch`, `mothership_carrier`, `flying_saucer`, `prismatic_saucer`) | [DATA], owner |
| S9 | Abilities also carry `Flags NoDeceleration` (for example `Yoink`, `BlindingCloud`, `ViperConsume`, `PulsarBeam`, `TemporalField`), a cast that stops its caster at once | `swarm` AbilData:1200–1273, `void` AbilData:480–1284, `swarmmulti`, `balancemulti` | [DATA]; out of scope (§13 F-2) |
| S10 | The exact engine test for "still decelerating" (a speed threshold, a mover state) is not in data | — | **verify**; this plan's reading is D-6 |

### 2.2 The rules that follow

1. **A unit that decides to attack stops.** Under an attack order that means: once it stands within its weapon's
   band of the target, it stops moving under its own power (S4, S5).
2. **How it stops is the unit's deceleration** (S8), unless its weapon is `NoDeceleration`, which halts it at once
   (S3, S6). A unit whose deceleration is instant stops at once either way.
3. **When its weapon may start is `AllowedMovement`** (S1, S2): `Moving` at any time; `Slowing` while it still
   decelerates; `Stopped` only once the deceleration is complete.
4. **A wind-up does not undo the stop.** A `Stopped` weapon's unit is at rest when its swing starts, and the swing
   holds it (plan `2026-11-23-turret-wind-up` D-6). A `Slowing` weapon's swing may start during the glide, and the
   glide goes on through the wind-up (rule 3); with `NoDeceleration` it halts.

### 2.3 What B-39 did, and why its pursuit half moves

B-39 (plan `2026-11-05-sc2-deviation-fixes` WP12; Q0067 option 2) gave locomotion acceleration and deceleration and
extended braking to pursuit. The pursuit half was built as an anticipating brake: `MotionDraft::chase` calls
`brake(reach)` so that the unit "stops on the edge of the weapon's band rather than within a tick". Under that
reading a unit arrives at its band with its stop already done, so `Slowing`, `Stopped` and `NoDeceleration` cannot
differ, and S2's worker complaint could not have arisen. Rule 1 keeps Q0067's answer (pursuit decelerates at the
data's rate) and moves the start of the deceleration to the decision to attack (D-2). Braking into a move order's
destination, and the glide of an order that ends without arriving, are unchanged.

---

## 3. Diagnosis (on `horizon-wp24` `7984f224`, read from the code)

- **Own motion is not recorded.** `Entity::velocity` is "the displacement this unit actually achieved"
  (`crates/sim_core/src/entity.rs`), pushes included. `SimWorld::proposed_step` keeps the proposal's velocity, but it
  is "derived output, excluded from checksums and never consulted by the simulation" (`movement/mod.rs`).
- **The glide proxy.** `SimWorld::coast` (`movement/locomotion.rs`) lets a unit glide only if
  `current_anim == Walk && velocity != 0`, "only a unit that walked last tick has momentum of its own", and glides
  along `velocity`, the achieved displacement. The animation is the proxy for "own motion"; inside a weapon's band
  the animation is `Attack` or `Idle` (`aim_if_in_range`), so no glide could continue there.
- **Pursuit's anticipating brake.** `MotionDraft::chase`: `let reach = if pursuit.gap.is_some() { 0 } else {
  max_reach }; self.brake(reach)?;`. `brake` lowers `entry.step` to `braking_speed(remaining − short, d)`.
  Test `acceleration_tests::q0067_pursuit_brakes_into_the_weapon_range` asserts it.
- **The band stops dead.** `Pursuit::aim_if_in_range` sets `proposal.velocity = SimVec2::ZERO` whenever the
  separation lies in `[min, max]`, whatever the deceleration.
- **The wind-up hold.** `SimWorld::wind_up_holds` returns true for a `Windup` whose weapon is not `Moving`; its doc
  says "`Slowing` holds like `Stopped` (B-178)". `walking_goal` then sets velocity 0 before any pursuit runs.
- **The fire gate.** Under an attack order the combat phase (phase 9, after movement 7 and collision 8) starts a
  swing whenever the target is in the engagement band, aligned and off cooldown (`step_ready_weapon`,
  `crates/sim_core/src/combat.rs`); no motion is read. Outside an attack order, `fires_without_attack_order(weapon,
  walking)` reads `order_walks()`; "`Slowing` is read as `Stopped` (bug B-178)".
- **`NoDeceleration`.** No field; the catalog's weapon definition has none.
- **Pipelines.** `wind_up_holds`, `coast` and `aim_if_in_range` are shared by every pipeline; the `Horizon` frontier
  (`apply_horizon_frontier`) and the `Solver` ring (`ring_aim`) run only for a unit out of its band, before
  `chase_target`. The gap point (`pursuit.gap`) is a destination and is braked onto with `short = 0`
  (**verify** in WP2 whether `apply_horizon_frontier` sets `pursuit.gap`, and keep that brake wherever it does).

---

## 4. Design decisions

### D-1. `Entity::own_velocity`: the unit's own motion, hashed

```rust
/// The step this unit's own motion took in the latest movement phase, world units per tick:
/// its committed proposal's displacement after the terrain settled it, before contact moved it.
/// Zero for a unit that stood, was held, or took no part in the phase. Pushes are never in it.
pub own_velocity: SimVec2,
```

- **Written** in `SimWorld::commit_motion`, after `settle_proposal`: `settled position − position at commit`. Every
  alive entity that is not a movement entry this tick gets `ZERO` (one pass in `prepare_movement_snapshot`, which
  already visits every id).
- **Read** by the glide (D-2, D-3), the wind-up (D-5) and the fire gate (D-6). `Entity::velocity` keeps its meaning.
- **Why a field and not the workspace's `proposed_steps`.** The glide reads the *previous* tick's own motion, so the
  value is state that crosses ticks and must be hashed. A transient would make a world restored between ticks behave
  differently.
- **Alternative considered: keep the animation proxy.** Rejected: it fails inside the band (diagnosis), and it
  carries an ally's nudge into the glide, which the owner's contact rules treat as not the unit's own motion.

### D-2. A unit stops to attack inside its band, not before it (B-39's pursuit half, rule 1)

- `MotionDraft::chase` no longer brakes towards the band's edge: `brake` is called only with a gap point
  (`pursuit.gap`, a destination, `short = 0`). Without one the chase runs at the accelerated step.
- `Pursuit::aim_if_in_range` (in the band) no longer sets velocity 0 unconditionally. It calls one new function,
  `stop_to_attack`, which proposes the unit's stopping step:
  - **Halt** (velocity 0) when the unit's deceleration is instant (`MotionEntry::deceleration` is `None`), when the
    pursuit weapon `stops_without_deceleration` (D-3), or when `own_velocity` is zero.
  - **Glide** otherwise: along `own_velocity`'s direction at `|own_velocity| − deceleration` (the B-39 glide law),
    cut so that the unit's centre stays within the band `[min, max]` of the target's tick-start position and the
    terrain permits the segment (`policy.permits_segment`, as `coast` does). A cut to zero halts.
- The hull still turns to the target as today; the animation is `Attack` during a swing, otherwise `Walk` while the
  unit glides and `Idle` once it stands.
- **Bounded by the band, on purpose.** The owner's rule lets allies nudge an attacker only within its weapon band;
  Horizon's `attacking_at_start` records the band of each anchored attacker. The glide is own motion, not a push,
  but keeping it in the same band keeps the invariant "an engaged attacker is inside its band" true, so no contact
  rule needs to learn about gliding. A glide that would leave the band is a detail difference from 5.0.14, where a
  tangential glide may carry the unit past its range while `RangeSlop` keeps the weapon working (recorded, §13 F-4).
- **Every unit whose deceleration is instant behaves exactly as today** (all ground analogues, S8): the chase never
  braked for them (`brake` returns early without a deceleration) and the band halts them.
- **Alternative considered: keep braking before the band and add a short glide.** Rejected: it keeps the stop
  before the decision to attack, so `NoDeceleration` would still change nothing (S4).

### D-3. `NoDeceleration` halts at once (B-181)

The pursuit resolves its weapon in `pursuit_band` (`arch.weapon_against(plane, siege)`); `Pursuit` gains
`stops_without_deceleration: bool` and `allowed_movement: AllowedMovement` copied from it, so the band's decision
reads the same weapon the band was measured for. With the flag set, `stop_to_attack` halts (D-2), and the wind-up
halts (D-5).

### D-4. The data field

- `sim_types::WeaponSpec::stops_without_deceleration: bool`, documented as 5.0.14's `LegacyOptions NoDeceleration`:
  "when the unit attacks with this weapon it stops without decelerating". Placed after `allowed_movement`, in the
  struct and in `fields!(WeaponSpec { … })`; hashed with `WeaponSpec` in its position.
- The catalog's `WeaponSpecDef` gains it with `#[serde(default)]` ("omitted reads `false`, the engine default"); a
  mode override carries its own.
- **Validation:** none refused. `stops_without_deceleration` with `Moving` is in the data (Baneling) and harmless.

### D-5. The wind-up follows `AllowedMovement` and `NoDeceleration`

`wind_up_holds` becomes `wind_up_motion(&self, actor) -> WindUp` with three answers, for the weapon of the swing
(resolved exactly as today, plan `2026-11-23-turret-wind-up` Amendment 2):

| Weapon of the swing | Answer | Movement |
|---|---|---|
| `Moving` | `Free` | as today: the order walks the unit |
| `Slowing`, not `stops_without_deceleration` | `Glide` | the unit glides at its deceleration from `own_velocity` (the B-39 law, D-2's terrain cut; no band cut is needed because a swing's target is in its band by construction, but the cut is applied when the target is alive, for the same invariant) and its order does not walk it |
| `Stopped`, or `stops_without_deceleration`, or no weapon resolves | `Hold` | velocity 0, as today |

A unit with an instant deceleration glides zero, so `Glide` equals `Hold` for it (the Immortal analogue).

### D-6. The fire gate (B-178)

One function, shared by both mandates of `advance_weapon_cycles`:

```text
at_rest(entity, arch, weapon) =
    entity.own_velocity == 0
    || arch decelerates instantly
    || weapon.stops_without_deceleration
    || |entity.own_velocity| <= arch.deceleration          // the next glide step is zero
may_start(weapon, mandate) = match weapon.allowed_movement {
    Moving  => true,
    Slowing => mandate-specific condition of today,
    Stopped => mandate-specific condition of today && at_rest(..),
}
```

- **Under an attack order** (the target in the band) today's condition is "always". The unit is in its band, so it
  is stopping (D-2): `Slowing` starts at once, whether it entered this tick or glides; `Stopped` starts once
  `at_rest`. A unit that decelerates instantly, or a `NoDeceleration` weapon, is at rest as soon as it is in the band,
  so every ground analogue starts on the tick it enters its band, as today.
- **Outside an attack order** (`fires_without_attack_order`) today's condition is "`Moving`, or not walked by its
  order". `Stopped` adds `at_rest`: a unit whose move just ended glides first. No shipped weapon is both
  `fires_outside_attack_order` and on a unit with a finite deceleration (Immortal and Colossus analogues are
  instant), so this branch is latent and tested on a scratch weapon.
- `at_rest` reads `own_velocity` of *this* tick (written in phase 7, read in phase 9), so pushes and nudges never
  delay a swing (plan `2026-11-23-turret-wind-up` D-3's reason for reading the order).
- **Which shipped units this moves.** After D-7 no shipped weapon is `Stopped` on a unit with a finite deceleration
  (§2.1 S7, S8: every such weapon is `Slowing` or `Moving`). D-6's `Stopped` branch is therefore latent in the
  catalog and earns its keep in the constructed tests (§6) and for any future analogue. Its `Slowing` branch is
  today's rule. B-178's shipped effect is D-5's glide.
- **Threshold.** "Still decelerating" is read as "its next glide step is not zero" (S10 **verify**): the same law
  that ends a glide ends the wait, so no constant is introduced.

### D-7. Data

In `assets/catalog/units.ron`, each with a comment citing its source line:

- `stops_without_deceleration: true` on `welder_drone`, `grav_harvester`, `nectar_worker`, `sonic_bat` (both weapon
  entries), `volatile_tick` (latent: an instant deceleration).
- `allowed_movement: Slowing` on both weapon entries of `mothership_carrier` (`InterceptorLaunch`, `liberty`
  WeaponData:608). A data miss of plan `2026-11-24-fire-rules`' and the carrier-interceptor plan's surveys, registered
  in WP0 under this plan's B-178 work, not as a new row.
- No other row changes. `catalog_reference_values_tests` pins every value.

### D-8. What is published

Nothing new. `RenderSnapshot` already carries positions and animation; a gliding attacker shows `Walk` (or `Attack`
during its swing) while it slides. `own_velocity` is not published.

---

## 5. Determinism and checksum

- **Integer state only.** `own_velocity` is a `SimVec2`; the glide is the existing B-39 law in `SimScalar`; the
  band cut compares `i128` squared distances as `aim_if_in_range` does. No float (C7 unchanged).
- **Order independence.** `own_velocity` is written per actor at its own commit and read by the actor itself in the
  next phase 7 and in phase 9; no actor reads another's. The movement order rotation probe
  (`set_movement_order_rotation`) must give identical checksums for offsets 0, 1 and 7 on every test world of §6.
- **Hashed state.** `Entity::own_velocity` (16 bytes per entity) and `WeaponSpec::stops_without_deceleration` (one
  byte per weapon encoding). Checksum schema: next free number at merge (71 if Horizon's 70 is still the latest).
  `checksum_state_tests` gains a mutation of each.
- **Goldens.** WP1 is latent: the latent proof of plan `2026-11-24-hidden-harvesters` §5 (both fields left out of the
  encoding at the old schema reproduce every checkpoint of `golden_replay.ron`, `golden_replay_orders.ron` and the
  sandbox constant on native debug and release and `wasm32-wasip1` debug and release; then the fields go in, the
  schema moves and both goldens are re-recorded with a header saying so). WP2 and WP3 move behaviour: the goldens are
  re-recorded once more in each, with a header naming the rule and the four-build reproduction. `golden_replay_orders`
  fields the Phoenix analogue (`flying_saucer`, finite deceleration, `Moving`), so WP2 is expected to move it.
- **Throughput.** One `SimVec2` write per mover and a few comparisons per attacker in band. The callgrind bars of
  Horizon's plan (each row projected at 55 ticks/s or more against its anchor) apply; WP2 and WP3 each report the
  instruction delta on the 64x64/400-unit row.
- **wasm.** No new dependency.

---

## 6. Acceptance: principled properties (fixed before implementation)

Each is a test on a constructed world unless marked "measured". No property names a unit; worlds use scratch
archetypes with the needed values, plus one shipped-catalog check per row of D-7.

| # | Property | Test |
|---|---|---|
| P-1 | A unit with a finite deceleration chases at its accelerated step until it is in its band: no tick of the chase is braked below `min(top, previous + acceleration)` | `deceleration_attack_tests::a_chase_runs_at_speed_to_the_band` |
| P-2 | In the band, without `NoDeceleration`, its own speed falls by exactly its deceleration per tick until zero, and its centre never leaves `[min, max]` of the target | `…::in_the_band_a_unit_glides_to_rest_inside_its_band` |
| P-3 | With `NoDeceleration`, its own speed is zero from the first tick it starts in its band | `…::no_deceleration_halts_on_the_first_tick_in_the_band` |
| P-4 | An instant-deceleration unit's chase, entry tick and first swing tick are those of the base (`horizon-wp24` behaviour): the swing starts on the tick it enters its band | `…::instant_deceleration_attacks_as_before` |
| P-5 | `Slowing`: the swing may start on the entry tick and during the glide; the glide continues through the wind-up; `NoDeceleration` halts it | `…::a_slowing_weapon_starts_while_its_unit_glides` |
| P-6 | `Stopped` on a finite-deceleration unit: no swing starts on any tick whose `at_rest` is false; the first swing starts on the first tick it is true | `…::a_stopped_weapon_waits_for_rest` |
| P-7 | `Moving`: unchanged from base on every tick (free wind-up, starts in band) | `…::a_moving_weapon_is_unchanged` |
| P-8 | An ally nudging a gliding attacker never delays its `Stopped` swing (pushes are not own motion) and never moves it out of its band | `…::a_nudge_is_not_own_motion` (Horizon) |
| P-9 | A Hold Position unit is never moved by a gliding attacker; an enemy is never pushed by one | `…::glides_respect_the_contact_rules` (Horizon) |
| P-10 | `own_velocity` excludes pushes: a unit at rest pushed by a friend has `own_velocity == 0` and does not glide (restates `q0067_a_pushed_unit_at_rest_does_not_glide` on the field) | `acceleration_tests` |
| P-11 | An order that ends without arriving glides along `own_velocity`, as B-39 (`q0067_an_order_that_ends_without_arriving_glides_to_rest_at_the_deceleration` unchanged in meaning) | `acceleration_tests` |
| P-12 | Outside an attack order, a scratch `Stopped` weapon with `fires_outside_attack_order` on a finite-deceleration unit fires only after its move's glide ends; `Slowing` during it | `fire_rules_tests::a_stopped_weapon_outside_an_attack_order_waits_for_rest` |
| P-13 | Determinism: identical checksums for movement order rotations 0, 1, 7 on every world above | each test |
| P-14 | The shipped data: the five flags and the Carrier's `Slowing` | `catalog_reference_values_tests::stopping_options_follow_starcraft` |
| P-15 (measured) | On the matrix, showcases and the harness `stutter` layout: no stall (a unit in its band of a reachable live target that never starts a swing for longer than its glide time `⌈v ÷ d⌉ + 1` ticks plus its cooldown) | WP2/WP3 evidence |

`acceleration_tests::q0067_pursuit_brakes_into_the_weapon_range` is restated by WP2 as P-1 plus P-2 (its "in range,
not past its reach" assertions become "in the band"), with a comment citing D-2 and S2.

---

## 7. Worlds that move (expected, measured in WP0, compared in WP2 and WP3)

- **Every world with a finite-deceleration attacker.** Matrix battles with Viking, Liberator, Banshee, Mutalisk,
  Corruptor, Brood Lord, Carrier, Phoenix and Void Ray analogues, and every world where workers attack. Expected
  direction: arrival at the band about `v ÷ (2d)` ticks sooner (the braking run no longer anticipates; about 10 ticks
  for workers and the Mutalisk analogue), then a glide of up to `v² ÷ (2d)` world units inside the band (about 1.4 for
  the Viking analogue, 1.6 for the Carrier analogue; zero for workers and the Mutalisk analogue).
- **Ground-only worlds do not move** (P-4). A ground-only world that moves is a stop (§8 S-6).
- **Goldens:** `golden_replay_orders` (the Phoenix analogue) is expected to move in WP2; `golden_replay` moves only if
  it fields a finite-deceleration attacker (WP0 checks).
- **No fitting.** The bars are the properties of §6 and the hard checks of §8, fixed here. No constant is tuned to a
  seed set; WP0 records the seed sets before any run.
- **Seeds.** Development: the matrix tool's seeds of record and harness seeds 1 to 1,000. Held-out: a set no plan has
  read, chosen and recorded in WP0 before any run (the next unread matrix range after Horizon's HZ-C2, 309th to
  332nd, and harness 9,600,001 to 9,601,000, unless the orchestrator records otherwise), played once in WP4.

---

## 8. Stop rules (fixed in advance)

| # | Condition | Action |
|---|---|---|
| S-1 | A Hold Position unit moved by any body other than its own order (H-1 holding meter) | Stop; report the trace |
| S-2 | An enemy displaced by contact with a gliding unit | Stop |
| S-3 | An attacker's centre outside its band on a tick its own glide moved it | Stop (D-2's cut is broken) |
| S-4 | A stall per P-15 | Stop; trace the unit |
| S-5 | A determinism difference between the four builds, or between movement order rotations | Stop |
| S-6 | A ground-only world (no finite-deceleration attacker) moves | Stop: something other than D-2 to D-6 acted |
| S-7 | A battle's winner changes | Close battle (as the matrix tool defines it) and the first-difference trace shows earlier arrival or the glide: restate with the trace and a fixture comment (charter §8). Otherwise stop and report |
| S-8 | Throughput below Horizon's bar on any callgrind row | Stop; report the row |

---

## 9. Client consequences

None in code. A gliding attacker plays `Walk` while it slides and `Attack` during its swing, both existing
animations. The battle presentation tests that read animation states are run by the package gate.

---

## 10. Work packages (commit order)

Base: `main` after Horizon's merge. `movement/locomotion.rs` is Horizon's file; no other package may edit it while WP2
or WP3 runs. Each package hands back after `cargo gate quick` and the tests it changed; a verifier runs
`cargo gate package` on the final tree (Q0061).

### WP0: records and baseline (XS, docs and scratch)

- `DESIGN.md` §4: B-178 and B-181 point to this plan ("open; plan `2026-12-03-slowing-and-no-deceleration`"); B-178's
  row gains S2 and the Carrier finding (S7). Register one new row (provisional number, next free at merge): ability
  `Flags NoDeceleration` is not modelled (S9, §13 F-2).
- Record in this plan's evidence file the seed sets of §7, and the base measurements on `main`: per finite-
  deceleration analogue, ticks from order to first swing against a still target at 12 world units, and the matrix
  battles' outcomes.
- Check whether `golden_replay` fields a finite-deceleration attacker.

### WP1: the field and the data, latent (M; `sim_types`, `sim_core`, data)

D-1 written but not read; D-4; D-7. Latent proof and golden re-record (§5). Tests: P-14, `checksum_state_tests`
mutations, `runtime_catalog_tests` reads the new field from RON, `WeaponSpecDef` default. No world moves (all
`horizon-wp24` worlds byte-identical apart from the schema).

### WP2: stopping to attack inside the band, and `NoDeceleration` (M; `movement/`; B-181, B-39's pursuit half)

D-2, D-3; `coast` reads `own_velocity` (D-1) instead of the animation proxy. Tests P-1 to P-4, P-8 to P-11, P-13;
restates `q0067_pursuit_brakes_into_the_weapon_range`. Measured: §7, §8. Goldens re-recorded. B-181 → fixed.

### WP3: `Slowing` glides through the wind-up, `Stopped` waits for rest (S; `movement/`, `combat.rs`; B-178)

D-5, D-6. Tests P-5 to P-7, P-12, P-13; `turret_tracking_tests` and `stutter_step_tests` run under Horizon unchanged
in meaning (any restatement cites D-5). Measured: §7, §8. Goldens re-recorded if moved. B-178 → fixed.

### WP4: held-out set and bookkeeping (XS)

Play the held-out set of §7 once (arms: base and candidate, Horizon only); record in the evidence. `DESIGN.md` rows
fixed with commits and evidence; the Combat and Movement subsystem rows mention the stop to attack; this plan's
`## As built`; `docs/plans/README.md` row to `Done`. Plan `2026-11-23-turret-wind-up` §14 F-1 and plan
`2026-11-05-sc2-deviation-fixes` (B-39) get one-line pointers here.

---

## 11. File ownership

| File | WP | Change |
|---|---|---|
| `crates/sim_types/src/weapon.rs` | 1 | `stops_without_deceleration`, docs |
| `crates/sim_core/src/entity.rs` | 1 | `own_velocity`, docs, spawn default |
| `crates/sim_core/src/catalog.rs` | 1 | `WeaponSpecDef` field and conversion |
| `crates/sim_core/src/checksum.rs`, `checksum/encoding.rs` | 1 | schema, encoding of both fields |
| `assets/catalog/units.ron` | 1 | D-7 |
| `crates/sim_core/src/movement/locomotion.rs` | 1 (write), 2, 3 | `commit_motion` write; `chase`, `aim_if_in_range` → `stop_to_attack`, `coast`; `wind_up_motion` |
| `crates/sim_core/src/combat.rs`, `combat_resolution.rs` | 3 | `at_rest`, the gate |
| Tests listed in §6; goldens | 1–3 | |
| `DESIGN.md`, this plan, `docs/plans/README.md`, evidence | 0, 4 | records |

---

## 12. Owner question

None. The rows' values are data (S3, S6, S7); the meaning of `Slowing` and `NoDeceleration` is fixed by the 5.0.11
patch note (S2) and the data that implements it (S3); the remaining detail (S10) is read with the data's own law
(D-6). D-2 refines how Q0067's answer is applied, and does not reverse it: pursuit still decelerates at the data's
rate. If the orchestrator judges D-2 a change to that answer, the question to file is "should a unit begin its stop
when it reaches its range (5.0.14, S2 to S5) or before it (today)?", default "when it reaches its range".

---

## 13. Out of scope and decisions recorded (Q0002)

- **F-1: `DecelerationMultiplier` and other mover modifiers** (`WorkerVespeneWalking` 0.4, `voidmulti`
  BehaviorData:1133; Temporal Field's `DecelerationBonus`): no modelled status carries them.
- **F-2: ability `Flags NoDeceleration`** (S9). A cast's approach is a walk that brakes into its goal; the flag would
  halt it at once. Registered as a new row in WP0; the Viper analogue's Abduct (`Yoink`, `swarm` AbilData:1228) is the
  shipped case. Settled by plan [`2026-12-07-ability-no-deceleration`](2026-12-07-ability-no-deceleration.md) (B-283).
- **F-3: acceleration from the achieved velocity.** `accelerated_speed` reads `actor.velocity` (pushes included). With
  `own_velocity` available it could read own motion; whether that is a difference from 5.0.14 is **verify**, and it
  is not changed here.
- **F-4: a glide cut at the band.** 5.0.14 may let a tangential glide carry a unit past its range, its weapon kept by
  `RangeSlop`. Ours stops the glide at the band (D-2). Minor difference, recorded in B-178's fixed row.
- **F-5: Hold Position's glide.** A unit told to hold while moving glides to rest (B-39, `walking_goal`'s hold
  branch). Unchanged; it is the holder's own motion, and the owner's rule forbids moving a holder by others.
- **Patrol, `AcquireMove`:** not modelled orders.

---

## 14. Risks

| # | Risk | Effect | Mitigation |
|---|---|---|---|
| R-1 | `apply_horizon_frontier` or `ring_aim` relies on the anticipating brake (a unit arriving slow at its gap) | Overshoot past a gap point | D-2 keeps the brake onto any gap point; WP2 verifies where `gap` is set |
| R-2 | A gliding attacker's `Walk` animation reads as "not engaged" to some contact rule | A nudge outside the band | Horizon's engaged test reads the band of a live target, not the animation (`in_range_of_live_target`); P-8 |
| R-3 | Close air battles flip by earlier arrival | Claims restated | S-7 |
| R-4 | Another branch takes schema 71 | Conflict | Next free at merge |

---

## 15. Material (scratch, not committed)

- Game data `~/scratch/combat_wp3_data/` (`5444e12f13`). The `NoDeceleration` census (S6) and the `AllowedMovement`
  survey are repeated by WP0 with the weapon resolver of plan `2026-11-23-turret-wind-up` §16
  (`~/scratch/turret-wind-up/`), outputs under `~/scratch/slowing-plan/`.
- Patch notes and community sources of S1, S2, S5, read 2026-12-02.

---

## As built

Branch `slowing` from `main` `b773eaaf`, 2026-12-03. Evidence:
[`docs/evidence/2026-12-03-slowing-and-no-deceleration.md`](../evidence/2026-12-03-slowing-and-no-deceleration.md).

| WP | Commit | What was built |
|---|---|---|
| WP0 | `5a6ad596` | B-178 and B-181 rows point here (B-178 gains the 5.0.11 note and the Carrier finding); B-283 (provisional) registered for ability `Flags NoDeceleration` (F-2); seed sets registered; census repeated (matches S6, S7); base measurements |
| WP1 | `2e665077` | `Entity::own_velocity` (zeroed for every entity when the phase's snapshot is built, written by `commit_motion`), `WeaponSpec::stops_without_deceleration`, D-7's data; schema 71 → 72 with the latent proof on four builds |
| WP2 | `b632ace0` | D-2, D-3: the chase brakes only onto a gap point; `Pursuit::stop_to_attack` and `band_cut`; `coast` reads own motion; B-181 fixed |
| WP3 | `bf931502` | D-5 (`wind_up_motion` → `WindUp::{Free, Glide, Hold}`, `glide_through_wind_up`), D-6 (`combat::at_rest`, `motion_allows_swing`, read through `ResolvedWeapon::motion_allows_swing` in `may_start_swing`, so both mandates gate); B-178 fixed |
| WP4 | this commit | held-out SL-M and SL-H played once; records |

**Decisions and differences from the blueprint (Q0002).**

- **AB-1, `coast` keeps the walk animation as its momentum condition (WP2).** D-2 said `coast` reads `own_velocity`
  "instead of the animation proxy". Reading only `own_velocity` glided units that a phase outside movement had stopped:
  a worker entering the extractor it gathers in (`hidden_harvester_tests` P-7) and workers trained at a hall that
  glided onto a resource node (`resource_footprint_tests::nothing_spawns_on_a_node`). Those phases (economy, task
  arrival and end) stop a unit through its animation and live outside §11's files. `coast` therefore glides only a unit
  whose animation is still `Walk`, along its own motion (so a push still never carries on, P-10); the stop inside the
  band and the `Slowing` wind-up do not read the animation. The cost: an attacker whose target dies during a swing
  halts instead of gliding on (its animation is `Attack`), a minor detail.
- **AB-2, the latent proof also covered the Horizon tests' pinned checksums** (`horizon_pocket_tests`,
  `horizon_wp21_tests`, `horizon_wp23_tests`, 14 values, tick counts identical) and `movement_contact_tests`.
- **AB-3, P-12 reads the gate under an acquired order.** A unit told to Stop beside an enemy takes it as an acquired
  attack order on its first idle tick, so no shipped-order scene reaches the own-initiative branch while gliding. The
  scene pins the timing; the shared gate's own-initiative branch is pinned by `combat` unit tests
  (`outside_an_attack_order_a_gliding_unit_fires_only_by_both_rules`).
- **AB-4, the hangar test restated.** `hangar_tests::the_hangar_is_data_changed_without_recompiling` pinned exactly 4
  launches in 600 ticks with `max_count: 4`; the Carrier now chases back into its band at speed after its fleeing
  target and its members relaunch (14 launches, 0 builds). Restated as "nothing built, at least 4 launches", citing D-2.
- **AB-5, at rest compares fixed-point speeds.** `at_rest` reads `|own_velocity| <= deceleration` in `SimScalar`; a
  glide from 0.1 at 0.01 a tick leaves 0.0100000035 after nine steps, so one more step of 3.7e-9 runs before the
  `Stopped` swing starts. This is the glide law itself (S10), not a tolerance.
- **AB-6, goldens.** Neither golden fixture nor the sandbox moved in WP2 or WP3 (the orders fixture's `flying_saucer`
  never stops to attack in it); they were re-recorded once, in WP1, for the schema bytes.
- **AB-7, C-0.** Measured with a scratch copy of the throughput benchmark on the `64x64, 400` and `hangar` rows
  (projected 70.8 and 334.1 ticks/s, base 70.3 and 347.7).

**Results against the bars.** P-1 to P-14 are tests (`deceleration_attack_tests`, `acceleration_tests`,
`fire_rules_tests`, `catalog_reference_values_tests`, `checksum_state_tests`, `runtime_catalog_tests`, `combat` and
`movement::locomotion` unit tests); P-13 runs rotations 0, 1 and 7 on every `deceleration_attack_tests` world. P-15
and S-1 to S-8: no stop rule fired (evidence §2 to §4).

**Held-out (WP4, played once).** SL-M (matrix seeds 312 to 335): 1,464 runs per arm, the same 11 expectation
failures in both arms, 71 runs moved (only the worker, Mutalisk and Viking battles), no winner changed, holding and
band-leaving meters equal to the base's. SL-H (harness 9,600,001 to 9,601,000): all 14 families byte-identical.

**Unresolved.** None blocking. B-283 (ability `NoDeceleration`) stays open, deferred (F-2); F-1, F-3 and F-5 stand as
written; F-4 is recorded in B-178's fixed row. The checksum schema number 72 is provisional, the next free at merge.
