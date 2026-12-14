# Blueprint: StarCraft II 5.0.14 cast facing — a caster turns to bring its target within the ability's `Arc` before the cast starts

This plan closes one open row of the bug register (`DESIGN.md` §4, as it stands on branch `morph-build`):

| Row | Gap | Found by |
|---|---|---|
| B-367 | No cast turns to face its target or point before it starts. 5.0.14's `CAbilEffect` carries an `Arc`: an engine default on most targeted abilities (`ArcSlop 11.25`, `core` AbilData:34–42), `LiberatorAGTarget` `Arc 0`, `SeekerMissile` 29.99, `MedivacHeal` 15. A caster outside the arc turns first (≤ 3 ticks for the Liberator analogue at 84° per tick) | [`2026-12-14-morph-sections`](2026-12-14-morph-sections.md) §14 (moved from B-332's `Arc 0` clause) |

The survey of every open row in the same subsystem (hull turning, facing, the start of a cast) is in §14. It found no
other open row there with a data source. Weapons already model their arcs and the hull turn (plan
`2026-11-05-sc2-deviation-fixes` WP10, B-29; plans `2026-11-24-fire-rules` and `2026-11-25-wind-up-and-hold-facing`,
B-197 and B-199). This plan reuses that model and does not duplicate it.

The subsystem is **the tick on which a targeted cast that is in range starts**. Today the cast starts on the first
tick its range check passes, once the caster halts, glides or rests as its ability's flags say
(plan `2026-12-07-ability-no-deceleration` D-3). The caster's heading is never read. The fix adds one more condition
to that tick, read from data: after this tick's hull turn, the target must bear within half the ability's arc of the
caster's heading. Until it does, the caster turns towards the target with the hull budget the movement phase already
gives it, and the order stays at the front.

The change needs **no new state**. The heading is hashed (`Entity::heading`), the order at the front of the queue is
hashed, and the arc is catalog data. The turn spends the hull budget the movement phase resets every tick
(`hull_turn_budget`, derived). So the plan takes **no schema step**. The brief allows at most one, and 93 stays free.
It lands as **one batch**, with **one golden re-record** and **one package gate** (owner rule of 2026-12-12). The
work packages are ordered latent first. WP1 adds the field and authors `360` (unrestricted) on every shipped row, so
nothing reads it yet. WP2 wires the gate with every shipped arc still `360`; this is an identity probe of the wiring.
WP3 authors the 5.0.14 arcs, which is the only battle-moving step.

A full plan is required (charter §6). It adds a new mechanic (a turn phase at the start of every targeted cast). It
moves battle outcomes and golden replays. It changes `sim_types`, `sim_core` and the catalog.

**Status of this document:** a stage 1 blueprint under charter §6. It was written on 2026-12-14 against `main` at
`8da6ac85` (checksum schema 90). Code is read from `morph-build` `2c998e63` (schema 92), which builds on
`batch2-build` `8850f48a` (schema 91).
- Line numbers drift, so search for the quoted symbol.
- Claims not confirmed while planning are marked **verify** and listed in §2.3; WP0 settles them before any code.
- Later decisions are appended as `## Amendment N (orchestrator, YYYY-MM-DD): <decision>`, numbered from 1.
- An `## As built` section follows the merge.
- **Base:** the build starts only after `morph-build` is on `main`. That branch registers B-367 and carries
  `batch2-build`'s ability flags, which this plan reads. If it has not landed, the builder branches from
  `morph-build` and says so in the hand-back.

**Questions and standing rules.**

| Question or rule | State | Where in this plan |
|---|---|---|
| Charter §8: mechanics follow StarCraft II 5.0.14; an unnamed difference is a bug | Standing rule | §2, every D |
| Charter §3.3 / C5: no hardcoded identities; capabilities read from data | Standing rule | The gate reads `AbilitySpec::facing_arc_deg` only (D-1); no ability, unit or mode is named in code |
| Charter §1.2: no fake media | Standing rule | D-6: no clip, prompt or look is added or requested |
| Q0002: scoping is the agent's call if written down | Standing rule | §14 |
| Q0061: implementation agents hand back after `cargo gate quick`; a verifier runs `cargo gate package` | Standing rule | §11 |
| Owner 2026-12-12: batch landings, one golden re-record, one package gate | Followed | §11 (rounds), §6 |
| Q0162 and owner 2026-11-20: no fitting to test sets; judge on principled properties | Followed: every value is 5.0.14 data or a Q0220 default; no held-out set is read | §7, §8 |
| Q0190 (a): a genuine 5.0.14 fix may move a matrix battle; restate it with a trace | Followed: WP5 restates each moved world | §8, WP5 |
| Owner 2026-11-29: allies nudge attackers only in their band; Hold Position never moves; enemies never push | Followed: the gate only turns a hull. A caster on Hold Position turns in place, as a holder already turns to fire (B-199); no body is moved | D-2 |
| Q0216 answer (2026-12-12): "use the closest-to-SC2 behaviour for every item" | Followed as the guide for every Q0220 default | §13 |
| B-29 (plan `2026-11-05-sc2-deviation-fixes` WP10): a weapon acquires within `Arc` ÷ 2 and keeps an engaged target within `Arc` ÷ 2 + `ArcSlop` | Followed: the cast's start test is the acquisition test, `Arc` ÷ 2 (U-59) | D-1, D-2 |
| Nocturne Coven (plan [`2026-12-09-nocturne-coven-faction`](2026-12-09-nocturne-coven-faction.md)): derived rows copy every mechanic of their Swarm twin | Followed: the arc is a field of the ability, which the derivation copies unchanged; `catalog/derivation.rs` names it in its exhaustive destructuring. The Queen, Infestor and Viper analogues' twins carry their arcs | D-1, P-10 |
| Q0052 (sanctioned deviations) | Read; none touches cast facing | — |
| Open questions in `docs/questions/open/` (read 2026-12-14: Q0144 to Q0219) | None bears on cast facing. Q0219 U-53 (sections count after the random extra) is not touched: the Defender Mode switch turns before its channel starts | — |
| New owner question | [Q0220](../questions/open/0220-cast-facing-engine-details.md) (engine details U-58 to U-62); the plan proceeds on its defaults | §13 |

---

## 1. Summary

- **The field.** `AbilitySpec` gains `facing_arc_deg: SimScalar`, the 5.0.14 `Arc` of the ability: the whole width
  in degrees, centred on the caster's heading, within which the target must bear for the cast to start.
  `0 ≤ facing_arc_deg ≤ 360`. Omitted, it is `0`, the engine default for a `CAbilEffect` that sets no `Arc` (U-58).
  `360` or more is unrestricted, as for weapons (`firing_half_angle`). The field is read only for a targeted cast
  (`AbilitySpec::is_targeted_cast` with an effect tree, not a placed structure) and for a mode switch into a zoned
  mode (Defender Mode). Validation refuses it elsewhere.
- **The gate.** On the tick a targeted cast would start (its range check passes and its `CastStart` allows it), the
  caster first turns its hull towards the target. It turns by this tick's hull budget, the same `turn_rate` or
  `stationary_turn_rate` that walking and firing spend. The cast starts on that tick if, after the turn, the target
  bears within `facing_arc_deg ÷ 2` of the heading (U-59). Otherwise the order stays at the front, the caster keeps
  turning, halting or gliding as its `CastStart` says, and the test runs again next tick. The command phase's
  "cast at once" path starts the cast only when the target already bears within the arc; otherwise it leaves the
  order to the movement phase of the same tick, as it does today for a caster that glides.
- **Data.** Every targeted ability of the catalog, with its 5.0.14 source:
  - `0`, the engine default, so nothing is authored: Graviton Beam (`GravitonBeam`), Psionic Storm (`PsiStorm`),
    Shadow Stride (`DarkTemplarBlink`, whose `Arc 360` is commented out in both layers), Inject Larva
    (`SpawnLarva`), Fungal Growth, Neural Parasite, Microbial Shroud (`AmorphousArmorcloud`), Abduct (`Yoink`) and
    Blinding Cloud.
  - `0`, authored: Defender Mode (`LiberatorAGTarget`, `voidmulti` and `balancemulti` override `void`'s 360).
  - `360`, authored: the Stalker analogue's Blink (`Blink`).
  - The Coven twins of the Queen, Infestor and Viper analogues inherit their arcs.
  - The placed-structure casts (Spawn Creep Tumor, Summon Nydus Worm) are `CAbilBuild` abilities, which have no
    `Arc` field. They are not gated (§14).
- **Turn times.** A caster with hull rate 55.99° per tick (the Queen, Infestor, Viper, High Templar and Dark Templar
  analogues) needs at most 4 ticks to turn 180°. The Phoenix and Liberator analogues (84° per tick) need at most 3.
  A cast therefore starts 0 to 4 ticks later than today, and only when its caster faced away.
- **Not modelled, recorded.** `ArcSlop`: no modelled ability has a `Prep` or `Cast` phase in which it could cancel
  the cast, and no channel ends by it (U-59). `TrackingArc` is set only on `CausticSpray`, which is not in the
  catalog. Autocasts face as ordered casts do (U-60).
- **Determinism.** No new state, no schema step. Goldens and pins are re-recorded once, at WP5, after the identity
  probe of WP2.
- **No new media.** No clip, prompt, look or shader. The client already draws the published heading.

---

## 2. What StarCraft II does

### 2.1 Sources

The data are StarCraft II 5.0.14.94342, from the SC2Mapster SC2GameData copy (commit `5444e12f13`) in
`~/scratch/combat_wp3_data/`. The layers run `core` → `liberty` → `libertymulti` → `swarm` → `swarmmulti` → `void` →
`voidmulti` → `balancemulti`; the latest layer that sets a value wins, and an element redefined without `parent` in a
later layer merges into the earlier one. `liberty AbilData:N` is line N of that layer's file. Time: 1 Normal s =
25 / 1.4 = 17.857 ticks. A hull rate in degrees per Normal second becomes degrees per tick by dividing by 17.857, as
the catalog's `turn_rate_deg_per_tick` already is. The census script and its output are in
`~/scratch/plan-facing/arcs.py` and `arcs.tsv` (152 `CAbilEffectTarget` abilities with their resolved `Arc` and
`ArcSlop`). The wiki mirror `~/scratch/sc2-wiki/` is secondary and is never copied into a shipped file.

| # | Source | What it says |
|---|---|---|
| A1 | `core` AbilData:34–88 (`CAbilEffect default`) | `ArcSlop 11.25`, `RangeSlop 1`; **no `Arc`**. `core` :346–352 (`CAbilEffectTarget default`) adds no `Arc` either. The engine default `Arc` is therefore not in the data (U-58) |
| A2 | `liberty` AbilData:3050–3063 (`Blink`) | `Arc 360`, `Range 500`: the Stalker's Blink never turns |
| A3 | `voidmulti` AbilData:1301–1315, `balancemulti` :1138–1152 (`DarkTemplarBlink`) | `<!--Arc value="360"/-->` in both layers: the 360 was written and then disabled, so the Dark Templar's Blink takes the default `Arc` |
| A4 | `void` AbilData:1695–1701; `voidmulti` :630–633; `balancemulti` :556–559 (`LiberatorAGTarget`) | `void` sets `Arc 360`; the multiplayer layers set **`Arc 0`** with `Range 5`. Defender Mode faces its point exactly |
| A5 | `liberty` AbilData:715–732 (`SeekerMissile`), :1272–1300 (`MedivacHeal`); `balancemulti` (`RavenShredderMissile`) | `Arc 29.9926` with `ArcSlop 0`; `Arc 14.9963`. Not in the catalog; they show that narrow arcs are authored where the designers wanted them |
| A6 | `arcs.tsv` | 53 of 152 `CAbilEffectTarget` abilities set `Arc 360` explicitly (Blink, `CalldownMULE`, `ScannerSweep`, `MassRecall`, `TimeWarp`, `TemporalField`, `Vortex` …), 94 set nothing, and 5 set a narrow arc (0 to 30). An explicit `360` on a third of them reads as an override of a narrower default (U-58) |
| A7 | `liberty` AbilData:743–763 (`GravitonBeam`); :2059–2071, `libertymulti` :192–197, `swarm` :1108–1114 (`PsiStorm`); :964–982, `voidmulti` :922–924, `balancemulti` :779–781 (`SpawnLarva`); :482–492 … `balancemulti` :353–357 (`FungalGrowth`); :946–963 … `balancemulti` :649–657 (`NeuralParasite`); `voidmulti` :833–846, `balancemulti` :690–703 (`AmorphousArmorcloud`); `swarm` :1222–1239, `swarmmulti` :396–398, `voidmulti` :1753–1756 (`Yoink`); `swarm` :1197–1209, `swarmmulti` :78–80 (`BlindingCloud`) | No layer sets `Arc` or `ArcSlop` on any of them: each takes the engine default `Arc` and `ArcSlop 11.25`. None sets `PrepTime` or `CastIntroTime`; `PsiStorm`, `SpawnLarva` and `Yoink` set only `CastOutroTime` (our `cast_backswing_ticks`) |
| A8 | `liberty` AbilData:3650–3663 (`QueenBuild`, a `CAbilBuild`) | No `Arc` field: the class has none. The creep tumor and Nydus placements are `CAbilBuild` |
| A9 | `void` AbilData:171–183 (`CausticSpray`) | The only `TrackingArc` in the data (0.9997). Not in the catalog |
| A10 | `liberty` UnitData (`TurningRate`, `StationaryTurningRate`, e.g. :128–129, :407) | The hull rates our catalog already carries as `turn_rate_deg_per_tick` and `stationary_turn_rate_deg_per_tick` (plan `2026-11-04-combat-sc2-alignment` D-8) |
| A11 | SC2Mapster wiki `Data/Abilities/Effect - Target`, `Effect Instant` (secondary) | "Arc: controls the arc around the caster that the target of the ability must be in … if the target is outside this arc when the ability is cast, the caster will turn until the target is inside the arc." "Arc Slop: if the target is moving, how far the target is allowed to move from the initial arc before the ability is cancelled." "Tracking Arc: while channeling, the caster will attempt to turn toward the target if the target is outside of this arc." "Known to occasionally be ignored by auto cast abilities" (unsourced; U-60) |
| A12 | `combat.rs` `swing_arc`, `is_within_firing_arc`; `catalog.rs` `firing_half_angle` (code, B-29) | Our weapons acquire within `Arc` ÷ 2 and keep an engaged target within `Arc` ÷ 2 + `ArcSlop`; an arc of 360 or more is unrestricted and never wraps to zero |

No source read states the following, so each goes to Q0220 (U-58 to U-62). The engine default `Arc` of a `CAbilEffect`
that sets none. Whether the start test reads `ArcSlop`, and whether `ArcSlop` ends a channel. Whether autocasts face.
Which way a caster faces while it glides into a cast. Where the bearing is measured from, and what a target at the
caster's own centre bears.

### 2.2 The rules that follow

1. **The arc.** A targeted cast (an effect tree aimed at a unit or a point) or a switch into a zoned mode starts only
   when its target bears within `Arc` ÷ 2 of the caster's heading (A11, A12, U-59). The bearing is the direction from
   the caster's centre to the target unit's centre or to the target point. A target at zero offset bears within every
   arc (U-62). An arc of 360° or more admits every bearing.
2. **The default.** An ability whose 5.0.14 data set no `Arc` has `Arc 0`: its caster faces the target exactly (A1,
   A3, A6, U-58).
3. **The turn.** A caster whose cast is in range and allowed to start by its `CastStart`, but whose target bears
   outside the arc, turns its hull towards the bearing at this tick's hull rate (the moving `turn_rate` on a tick its
   own motion translates it, `stationary_turn_rate` otherwise; A10). The test runs after the turn, so a cast starts
   on the tick the turn brings the target inside the arc (as `slew_and_try_swing` does for a weapon, B-1).
4. **Nothing else waits.** Energy, cooldown and every other admission check are read on the tick the cast starts,
   as today. A target that leaves the range while the caster turns makes the caster approach again, as today.
5. **Halting, gliding, resting.** The turn adds to the existing `CastStart` rules and does not replace them. A
   halting caster turns in place. A caster that casts while gliding (`AllowMovement`) glides and turns, and casts on
   the tick both hold. A caster that waits for rest glides to rest and turns, and casts once it rests and faces
   (U-61). While turning for a cast, the hull turns towards the target, not along the glide.
6. **Hold Position and anchored units.** A caster on Hold Position, or one anchored by its stance, turns in place:
   turning is not movement (B-199's holders already turn to fire).
7. **Autocasts** face as ordered casts do (U-60).
8. **`ArcSlop` and channels.** `ArcSlop` is not read: no modelled ability has a `Prep` or `Cast` phase (A7), and a
   channel ends only by its own rules (range slop, visibility, stun, cancel; plan `2026-12-08-control-spells` D-1)
   (U-59). A channelling caster does not track its target (no `TrackingArc` in the catalog, A9).
9. **Placed structures** (`CAbilBuild`) have no arc and are never gated (A8).

### 2.3 Verify items (settled by WP0 before any code)

| # | Item | How settled |
|---|---|---|
| V-1 | Every path that starts a targeted cast or a zoned switch goes through one of four places: `casts_at_once` (the command phase, `world/commands.rs`, and `world/mode_switch.rs`), `start_cast` and the `CastAbility` arm of the walking goal (`movement/locomotion.rs`), `switch_motion`, and `anchored_front_cast`. Autocast admission (`world/autocast.rs`) and the `re_executable` re-cast (batch 2 D-5) issue orders that reach the same places | Read; list every caller of `try_cast_as` and `execute_ability_prevalidated` in the evidence |
| V-2 | A committed `MotionProposal` turns the hull towards `proposal.heading` through `turn_hull_towards` (`locomotion.rs`, the commit), also for a proposal with zero velocity and for an anchored unit's stand; and the budget it spends is the one `reset_hull_turn_budgets` gave, raised to `turn_rate` only when the glide step translates the unit | Read; one unit test of the helper D-2 adds |
| V-3 | The hull turn the gate predicts (`heading.rotate_towards(bearing, budget)`) equals the turn the commit then makes on the same tick, for halting, gliding and anchored casters | The helper is shared by both (D-2); P-7 |
| V-4 | No caster of a gated ability has a zero hull rate in a stance in which it may cast it (a unit that cannot turn would never cast). Census over `units.ron`, `structures.ron` and the Coven derivation: each targeted ability, its caster's `turn_rate` and `stationary_turn_rate` in each stance that offers it | Script in `~/scratch/cast-facing-build/` |
| V-5 | No `turn_before_move` archetype is a caster of a gated ability, or, if one is, its glide into a cast does not wait on the turn-before-move gate in a way that holds it forever | Read; the census of V-4 adds the flag |
| V-6 | The census of §1's data list against every ability with `is_targeted_cast` and every zoned mode in the shipped catalog, with each row's 5.0.14 ability name and resolved `Arc` | Same script; the table goes into the evidence |
| V-7 | `PlaceStructure` casts are exactly the `CAbilBuild` abilities of 5.0.14 (the tumor and Nydus placements) | Read the rows' citations |
| V-8 | WP0's counters over the pinned worlds (§8) | A release build, scratch only |

---

## 3. Diagnosis (on `morph-build` `2c998e63`, read from the code)

- **Casts.** `cast_start` (`movement/locomotion.rs`) decides `Halt`, `CastGliding` or `WaitForRest` from the
  ability's flags and the caster's glide. `start_cast` turns that into `MotionAction::Cast` or a commit. The command
  phase casts at once when `casts_at_once` says `Halt` (`world/commands.rs`, `world/mode_switch.rs`). None of them
  reads `Entity::heading`. `admit_cast` (`world/abilities.rs`) checks range, energy, cooldown, target and placement,
  and never the bearing.
- **Weapons.** `step_ready_weapon` and `slew_and_try_swing` (`combat.rs`) turn the hull or turret towards the target
  and start the swing on the tick the target enters `swing_arc`. The weapon side is complete and is not touched.
- **Turning.** `Entity::turn_hull_towards` spends `hull_turn_budget`, which `reset_hull_turn_budgets` sets each tick
  to `stationary_turn_rate`, and the movement phase raises to `turn_rate` for a unit its own motion translates.
- **Data.** `AbilitySpec` has no arc. The catalog's `firing_half_angle` converts a weapon's authored half angle, with
  `>= 180` unrestricted.

---

## 4. Design decisions

### D-1. The field (B-367)

```rust
/// The 5.0.14 `Arc` of this ability, whole width in degrees, centred on the caster's heading: a
/// targeted cast starts only when its target bears within half of it (plan
/// `2026-12-14-cast-facing` D-2). `0` (the default; Q0220 U-58, the engine default of a
/// `CAbilEffect` that sets no `Arc`) means the caster faces the target exactly; `360` or more
/// admits every bearing. Read only for a targeted effect cast and for a switch into a zoned mode,
/// as catalog validation checks. Catalog data, not hashed.
#[serde(default)]
pub facing_arc_deg: SimScalar,
```

- `SimScalar`, not `f32`. `AbilitySpec` is deserialised straight into the simulation type, and C7 allows floats in
  the simulation crates only for presentation or authored data read through a definition type.
- One conversion, `SimAngle::half_arc(facing_arc_deg) -> SimAngle`, in `sim_types` (`math.rs`), deterministic in
  fixed point. It halves the width and converts degrees to binary angle units (65 536 per turn), and returns
  `SimAngle::DEG_180` for any width of 360° or more, so 360 never wraps to zero (the rule of `firing_half_angle`,
  A12). The weapon conversion is not rewritten here. A unit test pins `0 → 0`, `15 → 2 731 ± 1`, `360 → DEG_180`,
  `720 → DEG_180`.
- **Validation** (`catalog/validation.rs`): `0 ≤ facing_arc_deg ≤ 360`. A non-zero value on an ability that is not a
  targeted effect cast and not a switch into a zoned mode is refused, naming the ability. The default `0` is accepted
  everywhere, because it is never read there.
- **Coven:** `catalog/derivation.rs` names the field (`facing_arc_deg: _`, a number, never a reference) in the
  exhaustive destructuring of `impl References for AbilitySpec`, so the twin copies it unchanged (P-10).
- **Rust literals** of `AbilitySpec` in tests and fixtures get `facing_arc_deg: SimScalar::from_i32(360)` at WP1, so
  every existing test keeps its meaning when the gate is wired (WP2). New tests state their arc.

### D-2. The gate (B-367)

One helper in `movement/locomotion.rs` (or a new `movement/cast_facing.rs` if `locomotion.rs` would exceed its
function-length budget):

```rust
/// Whether `actor`, turning its hull by `budget` towards `bearing` this tick, faces its cast:
/// returns the heading after the turn and whether the target then bears within `half_arc`
/// (plan `2026-12-14-cast-facing` D-2, rule 3).
fn cast_facing(actor_heading: SimAngle, bearing: Option<SimAngle>, half_arc: SimAngle, budget: u16)
    -> (SimAngle, bool)
```

- `bearing` is `None` for a zero offset, which faces (U-62). An unrestricted arc returns the heading unchanged and
  `true`, with no turn, so a `360` ability behaves exactly as today. This is what makes WP2's identity probe exact.
- `budget` is this tick's hull budget as the commit will see it: `turn_rate` when the glide step of this tick is
  non-zero, else the remaining `hull_turn_budget` (V-2, V-3).
- **Command phase.** `casts_at_once` returns `true` only when `cast_start` gives `Halt` **and** the target already
  bears within the arc with no turn (`budget 0`). Otherwise the movement phase of the same tick handles the order, as
  it does today for a gliding caster. No cast starts earlier than today.
- **Movement phase.** In `start_cast`, and in the `CastAbility` and zoned `SwitchMode` arms that reach it, before
  returning `MotionAction::Cast` the caster's proposal takes `heading = bearing`, so the commit turns the hull
  towards the target. Then:
  - if `cast_facing` says the target bears within the arc after the turn, the result is the `MotionAction::Cast` of
    today, carrying the proposal (also for `Halt`, whose proposal is a stand), so the turn and the cast happen on
    one tick;
  - otherwise the result is `MotionAction::Commit(proposal)`: the caster stands (`Halt`) or glides (`CastGliding`,
    `WaitForRest`) and turns, and the order stays at the front.
- **Anchored units.** `anchored_front_cast` applies the same test to a cast (not to a toggle switch without a point,
  which has no arc). A caster outside the arc commits a stand whose heading is the bearing.
- **Weapons later in the tick** spend what budget remains, as today. A cast that starts this tick takes the caster's
  orders, so no weapon competes with the turn on the tick it ends.
- **No hashed field.** Progress is the hashed heading. The order is the hashed front order.

### D-3. Data (B-367)

`assets/catalog/units.ron`:

| Row (analogue) | Ability | 5.0.14 ability | `Arc` | Authored at WP3 |
|---|---|---|---|---|
| `flying_saucer` (Phoenix) | Graviton Beam | `GravitonBeam` | default | nothing (WP1's `360` removed) |
| `warp_strider` (Stalker) | Blink | `Blink` | 360 | `facing_arc_deg: 360.0` (kept from WP1) |
| `cerebral_elder` (High Templar) | Psionic Storm | `PsiStorm` | default | nothing |
| `shadow_visitor` (Dark Templar) | Shadow Stride | `DarkTemplarBlink` | default (A3) | nothing |
| `hive_matron` (Queen) | Inject Larva | `SpawnLarva` | default | nothing |
| `mycelium_shaman` (Infestor) | Fungal Growth, Neural Parasite, Microbial Shroud | `FungalGrowth`, `NeuralParasite`, `AmorphousArmorcloud` | default | nothing |
| `tongue_chameleon` (Viper) | Abduct, Blinding Cloud | `Yoink`, `BlindingCloud` | default | nothing |
| `sky_bastion` (Liberator) | Defender Mode | `LiberatorAGTarget` | 0 (A4) | `facing_arc_deg: 0.0` with its citation (explicit, because the source sets it) |

Each row's comment cites its source line from §2.1. WP0's census (V-6) checks this table against the shipped catalog
and adds any targeted ability this table missed, with its 5.0.14 `Arc`.

### D-4. What does not change

Admission (range, energy, cooldown, target filter, placement), cast backswing, channels, the cast's effect tree, the
approach walk, the weapon arcs and turret rules, mode switches without a point, structure placement, and the order
encoding. No `UnitOrder` tag is added.

### D-5. Records

At WP0, point B-367 at this plan. At WP5, close it with the fix and the evidence link.

### D-6. Presentation

Nothing to build. The snapshot publishes the heading, and a turning caster is drawn turning. A caster standing to
turn shows its idle animation, as a holder turning to fire does. No clip, prompt or look changes.

### D-7. Alternatives considered

- **A new order state ("turning to cast"), hashed.** Rejected: the heading already holds the progress, and a state
  field would need a schema step for no observable difference.
- **Turning inside `admit_cast`.** Rejected: admission is shared with `would_admit_cast`, which must not mutate, and
  the hull budget belongs to the movement phase.
- **Reading `Arc` ÷ 2 + `ArcSlop` at the start.** Rejected as the default: that is the weapon's *engaged* test, for a
  target the weapon already has. A cast has no engaged state before it starts (U-59 records the option).
- **An engine-default arc in a rules file.** Rejected: the default is a property of the 5.0.14 class, and a serde
  default of `0` reads as "absent", which is how every other `CAbilEffect` engine default is modelled
  (`stops_without_deceleration`, `casts_while_moving`).

---

## 5. What is published

Nothing new. The heading is published as today.

## 6. Determinism and checksum

- **No hashed addition and no schema step.** The gate reads the hashed heading, the hashed front order, the hashed
  position of caster and target, and catalog data. The turn spends the derived `hull_turn_budget`, which is reset
  every tick.
- **Schema 93 stays free** for the next plan that needs one.
- **One re-record.** WP2 wires the gate with every shipped arc at `360` and runs the trace-identity probe: every golden
  checkpoint, pin and matrix battle must be identical (S-F1). WP3 authors the 5.0.14 arcs, which moves worlds. WP5
  re-records once, after the restatement. Between WP3 and WP5 the golden tests are red by design, so the round that
  builds WP3 to WP6 hands back only after WP6 (§11).

---

## 7. Acceptance: principled properties (fixed before implementation)

| # | Property | Test (file `crates/sim_core/tests/cast_facing_tests.rs` unless named) |
|---|---|---|
| P-1 | A High Templar analogue facing east is ordered to storm a point due west, in range: the storm starts on the 4th tick (180° at 55.99° per tick: 3 turning ticks and the cast on the 4th, after its turn), and its heading then points at the point | `storm_turns_then_casts` |
| P-2 | The same caster facing the point casts on the order's tick, in the command phase, as today | `facing_caster_casts_at_once` |
| P-3 | A Stalker analogue facing away blinks on the order's tick (`Arc 360`) | `blink_never_turns` |
| P-4 | A Liberator analogue facing away from its Defender Mode point turns (≤ 3 ticks at 84°) and its entering channel starts on the tick it faces the point exactly | `defender_mode_faces_its_point` |
| P-5 | An Infestor analogue on Hold Position casting Neural Parasite on a unit behind it turns in place, never moves, and casts once facing | `holding_caster_turns_in_place` |
| P-6 | A Phoenix analogue (`AllowMovement`, `NoDeceleration`) arriving in Graviton Beam range with the target behind it casts on the tick its turn brings the target exactly ahead; a target that walks tangentially is tracked each tick and the cast still starts within 4 ticks | `gliding_caster_turns_to_cast` |
| P-7 | The heading the gate predicts equals the heading after the commit, for halting, gliding and anchored casters (V-3) | unit test of `cast_facing` and `turn_target_matches_commit` |
| P-8 | A target that leaves the range while its caster turns makes the caster approach again; energy is paid once, on the tick the cast starts | `target_leaves_range_while_turning` |
| P-9 | Validation refuses `facing_arc_deg` below 0 or above 360, and a non-zero value on a toggle without a point, an instant self cast or a placed structure | `catalog` unit tests in `catalog/validation.rs` |
| P-10 | The Coven twins of the Queen, Infestor and Viper analogues carry their abilities' arcs | `faction_derivation_tests.rs` |
| P-11 | An autocast faces its target before it starts. The shipped catalog has no targeted autocast (its autocasts are `LeaveMode`, `AttackDash` and `AcquireExcluded`), so the test authors a fixture ability with an autocast and `facing_arc_deg: 0` | `autocast_faces_its_target` |
| P-12 | `SimAngle::half_arc` conversions (D-1) | unit test in `sim_types` |
| P-13 | Determinism: the four builds and the movement-order rotations give identical results for the P-1, P-4 and P-6 worlds | determinism jobs |

---

## 8. Worlds that move (predicted)

WP0 counts, on every pinned world (goldens, the matrix at its seeds of record, the movement harness's development
range, the showcase scenarios): (a) targeted casts started, by ability; (b) of those, casts whose target bore outside
the 5.0.14 half arc of the caster's heading on the start tick; (c) the turn ticks (b) would add.

- WP1, WP2: no pinned world moves (S-F1). Every shipped arc is `360`.
- WP3: every world with (b) > 0 moves. Each cast in (b) starts 1 to 4 ticks later. The matrix's spellcaster battles
  (storms, fungals, abducts, graviton beams, neural parasites) are expected to move; a winner may flip in a close one.
  Each moved world is restated with a trace (Q0190 (a)) at WP5. A caster that never starts its cast while its target
  stands in range is a bug (S-F4).

---

## 9. Stop rules (fixed in advance)

| # | Stop when | Then |
|---|---|---|
| S-F1 | Any golden checkpoint, pin or matrix battle differs after WP1 or WP2 | Stop; report the first differing tick and entity with a trace. With every arc at `360` the gate must be inert |
| S-F2 | V-4 finds a caster that cannot turn in a stance that offers a gated ability | Stop before WP3; the orchestrator decides (record a deviation for that stance, or amend) |
| S-F3 | V-2 or V-3 finds that the commit cannot turn a halting or anchored caster without a change to the contact or Horizon pipelines | Stop; amend D-2 |
| S-F4 | After WP3 a caster with a target standing in range does not start its cast within 5 ticks of the range check passing (4 turning ticks plus one) | Stop; that is broken behaviour |
| S-F5 | A media, prompt or showcase check requires a clip or look | Stop and escalate (charter §1.2); author no stand-in |
| S-F6 | Any production code names a unit, ability or mode to decide a rule (C5) | Stop; read the field |
| S-F7 | A determinism difference between the four builds or the rotations, a throughput row below 25 ticks/s, or callgrind `64x64, 400` above +2 % Ir per tick against the base | Stop; report the row |
| S-F8 | A verify item (§2.3) or a source read during the build contradicts §2.2 or a Q0220 default | Stop before the affected WP; the orchestrator amends |

---

## 10. Client consequences

None to build: the heading is published, and the command card's admission (`would_admit_cast`) does not read the arc,
since a caster that faces away still accepts the order. WP4 runs the client's cast, order-preview and command-card
tests on the new tree to confirm. The skirmish AI is not taught anything (F-F3). No asset, flipbook, shader or media
changes.

---

## 11. Work packages (commit order)

Base: `origin/main` once `morph-build` has landed (else `morph-build`, stated in the hand-back). Each implementation
round hands back after `git merge origin/main`, `cargo gate quick` and its targeted tests. A verifier runs
`cargo gate package` once, on the final tree (Q0061, owner 2026-12-12). Builds use
`CARGO_TARGET_DIR=/home/spacescuffle/cargo-target/<worktree>`, and any workspace `cargo test` runs under
`flock -o ~/scratch/gate.lock`. Suggested branch and worktree: `cast-facing-build`.

**Rounds.** Round A (one agent) builds WP0 to WP2: they move no pinned world (S-F1). Round B (one agent, the same
branch) builds WP3 to WP6 in order and hands back only after WP6, because the golden tests are red between WP3 and
WP5 by design (§6). Then one package gate.

### WP0: records, verify items and counters (XS; docs and scratch)
Settle V-1 to V-8 into `docs/evidence/2026-12-14-cast-facing.md` §1, with the V-4/V-6 census table. Point B-367 at
this plan in `DESIGN.md` §4. Run the §8 counters on the base and record them.

### WP1: the field (S; `sim_types`, `sim_core`, data)
D-1: `facing_arc_deg`, `SimAngle::half_arc`, validation, the derivation's destructuring, `facing_arc_deg: 360.0` on
every shipped targeted ability and zoned switch, and `360` in every Rust literal. P-9, P-12. Nothing reads the field.

### WP2: the gate (M; `sim_core`)
D-2: `cast_facing`, the command-phase test, the movement-phase gate in `start_cast`, the walking `CastAbility` arm,
`switch_motion` and `anchored_front_cast`. Then the identity probe over every golden checkpoint, pin and matrix battle
(S-F1). P-2, P-3, P-7, and P-1, P-4 to P-6, P-8 and P-11 with fixture abilities whose arc the test authors.

### WP3: the 5.0.14 arcs (S; data)
D-3: remove the WP1 `360` where 5.0.14 sets no `Arc`, author Defender Mode's `0`, keep Blink's `360`, each with its
citation. P-1, P-4 to P-6 and P-11 on the shipped rows; P-10. Run the §8 (b) counter and record every moved world.

### WP4: client check (XS; `client` tests only)
Run the cast, order and command-card tests. No production change expected; if one is needed, stop rule S-F8.

### WP5: the one re-record and the restatement (S; fixtures, evidence)
Re-record goldens and pins once. Restate each moved world with a trace (Q0190 (a)). Close B-367.

### WP6: bookkeeping (XS; docs)
`DESIGN.md` §4 row fixed, `## As built`, README row status and evidence link, Q0220's state.

---

## 12. File ownership

| WP | Files |
|---|---|
| WP0 | `docs/evidence/2026-12-14-cast-facing.md` (new), `DESIGN.md` §4 |
| WP1 | `crates/sim_types/src/{commands.rs,math.rs}`, `crates/sim_core/src/catalog/{validation.rs,derivation.rs}`, `assets/catalog/{units.ron,structures.ron}` (targeted abilities only), Rust literals of `AbilitySpec` in tests and fixtures |
| WP2 | `crates/sim_core/src/movement/locomotion.rs` (or a new `movement/cast_facing.rs`), `crates/sim_core/src/world/{commands.rs,mode_switch.rs}`, `crates/sim_core/tests/cast_facing_tests.rs` (new) |
| WP3 | `assets/catalog/units.ron`, `crates/sim_core/tests/{cast_facing_tests.rs,faction_derivation_tests.rs}` |
| WP4 | `crates/client/tests/**` (run only) |
| WP5 | golden and pin fixtures, the evidence file |
| WP6 | `DESIGN.md`, `docs/plans/README.md`, this plan, `docs/questions/open/0220-cast-facing-engine-details.md` |

---

## 13. Owner questions (filed)

[Q0220](../questions/open/0220-cast-facing-engine-details.md), engine details **U-58 to U-62**. Blocking: no.
Each default is one rule with its own test, chosen as the closest reading of 5.0.14 (the owner's Q0216 answer):

- U-58: an ability whose data set no `Arc` has `Arc 0`, so its caster faces the target exactly (A1, A3, A6).
  Option (b): the engine default is `360`, and only Defender Mode turns. Option (c): another width the owner measures.
- U-59: the cast starts when the target bears within `Arc` ÷ 2, the weapon's acquisition test. `ArcSlop` is not read
  at the start, and it does not end a channel. No modelled ability has a `Prep` or `Cast` phase in which it could
  cancel the cast. Option (b): the start test is `Arc` ÷ 2 + `ArcSlop` (11.25° on each side by default). Option (c):
  a channel ends when its target leaves `Arc` ÷ 2 + `ArcSlop`.
- U-60: autocasts face their target as ordered casts do. The wiki's "occasionally ignored" is unsourced. No shipped
  ability autocasts at a target today, so the rule binds only future rows. Option (b): autocasts ignore `Arc`.
- U-61: a caster that glides into its cast (`AllowMovement`, or waiting for rest) turns towards its target while it
  glides, at the moving rate on a tick its glide moves it, and casts on the first tick it both may and faces.
  Option (b): it keeps facing its glide and turns only once at rest.
- U-62: the bearing runs from the caster's centre to the target unit's centre or the target point, and a target at
  zero offset (a point under the caster) needs no turn.

---

## 14. Out of scope and decisions recorded (Q0002)

**Rows surveyed.** Every open row of `DESIGN.md` §4 on `morph-build` was read against this subsystem (hull turning,
facing, the start of a cast). The rows near it:

| Row(s) | Subject | Reason left out |
|---|---|---|
| B-368 (kept) | The `Facing` and `Abils` sections of a morph | No source states which way a `Facing` section turns. With this plan the Liberator analogue faces its point exactly before its entering channel starts (`Arc 0`), so its `Facing` section has nothing left to turn for a fixed point; the row stays for the Siege Tank analogue and is not narrowed by a guess |
| B-92 | `LateralAcceleration` (how sharply a moving unit can curve) | A movement rule, not a cast rule; WP16 of its plan |
| B-89 | Whether the Liberator's anti-air weapon turns on a turret | Unsourced research item (unchanged) |
| B-253 | The Banshee's rockets turn at most 40.28° per tick | A missile mover, not a caster |
| B-197, B-199 | Turret and hull facing between shots | Fixed (plans `2026-11-24-fire-rules`, `2026-11-25-wind-up-and-hold-facing`) |
| B-5, B-96 | Backswing hold; orders behind an anchoring switch | Unsourced research items (unchanged) |

**Decisions.**
- F-F1: `CAbilBuild` placements (Spawn Creep Tumor from the Queen and from a tumor, Summon Nydus Worm) are not gated:
  the class has no `Arc` field (A8). Whether a 5.0.14 builder turns to its site is not in the data; no row.
- F-F2: `TrackingArc` is not modelled. Only `CausticSpray` sets it (A9), and no catalog ability does. A channelling
  caster keeps the heading it had when the channel started.
- F-F3: the skirmish AI is not taught anything. It issues orders, and the gate turns the caster.
- F-F4: abilities with a narrow 5.0.14 arc that are not in the catalog (`SeekerMissile`, `MedivacHeal`,
  `RavenShredderMissile`): their rows get the field when they are added. The `repair_shuttle` (Medivac analogue)
  models no heal.
- F-F5: the command card does not grey a cast whose caster faces away: 5.0.14 accepts the order and turns.

---

## 15. Bug rows

B-367 is pointed at this plan at WP0 and closed at WP5. **B-371 and B-372 are reserved** for findings during the build
(V-4, V-6). No other row is registered.

## 16. Risks

| Risk | Mitigation |
|---|---|
| A caster's commit and the gate's prediction disagree on the turn, so a cast starts a tick early or late | One helper for both (D-2), P-7 |
| The command-phase cast at once is skipped for casters that already face, changing the start tick | `casts_at_once` keeps `true` when the target already bears within the arc with no turn; WP2's identity probe (S-F1) and P-2 |
| A caster that cannot turn never casts | V-4 census and S-F2; S-F4 |
| The gate costs time in the per-tick movement pass | Taken only on the tick a cast would start, for a caster whose ability has a restricted arc; S-F7's callgrind bar |
| A moving target and `Arc 0` keep the caster chasing the bearing | The turn rate (≥ 55.99° per tick) exceeds any target's angular speed at cast ranges; P-6 tracks a tangential walker |

## 17. Numbers (verified on `origin/main` `8da6ac85`, `batch2-build` `8850f48a`, `morph-build` `2c998e63` and every local branch, 2026-12-14)

- Checksum schema: **no step**. `main` is at 90, `batch2-build` 91, `morph-build` 92; **93 stays free**.
- Bugs: **B-367** (registered by `morph-build`) is fixed here; **B-371 and B-372 reserved**. B-369 and B-370 are
  `morph-build`'s reservations.
- Question: **Q0220**; engine details **U-58 to U-62** (Q0219 ends at U-57).
- No new `UnitOrder` tag.
- Scratch: `~/scratch/plan-facing/` (planning: `arcs.py`, `arcs.tsv`), `~/scratch/cast-facing-build/` (build records).

---

## As built

**Round A (WP0–WP2, latent), branch `facing-build`**, from `morph-build` `2c998e63` (not yet on `main`, as §11
allows) plus this plan (`c40cc33d`) and `origin/main` `8da6ac85` (already contained). Evidence:
[`docs/evidence/2026-12-14-cast-facing.md`](../evidence/2026-12-14-cast-facing.md) §1–§2.

- **WP0:** V-1 to V-8 settled in the evidence §1; B-367 points at this plan; the counters ran on the base (§1.4).
  The census found **B-371** (V-6, below). Records were committed after WP1 and WP2, with the identity probe's
  result.
- **WP1** (`3657c2e0`): `AbilitySpec::facing_arc_deg`, `SimAngle::half_arc`, validation (`catalog/validation.rs`
  `facing_arc`), the derivation's destructuring, `facing_arc_deg: 360.0` on the eight shipped targeted effect casts
  and Defender Mode. Rust literals: `360` on every targeted effect cast and on the zoned test switch
  (`defender_zone_tests.rs`); `0` on every other literal (toggles, teleports, instant abilities), since validation
  refuses a non-zero arc there and the gate never reads it (D-1 asked for `360` everywhere, which validation would
  refuse).
- **WP2** (`0f2696ce`): `movement/locomotion/cast_facing.rs` (a child of `locomotion.rs`, which is near its length
  budget). The gate as D-2, with these details:
  - a target that already bears within the arc gives no turn (as a weapon's `slew_and_try_swing`, which turns only
    when not aimed); a gliding caster's proposal takes the bearing as its heading only when it turns;
  - a halting caster that faces after its turn has that turn applied by `turn_hull_towards` just before the attempt
    (`PreparedCast::turn`), rather than carrying a stand proposal, so a cast that needs no turn runs exactly the
    path it ran before the gate;
  - an anchored caster that does not face sets its stand's heading to the bearing (`anchored_front_cast` takes the
    proposal); one that coasts while holding is predicted at the stationary budget, so it can start a cast a tick
    late, never early (evidence V-3);
  - the immobile caster's direct cast (`order_effect_cast`, `is_immobile_caster`) is not gated: no immobile caster
    has a gated ability (evidence V-1).
- **Tests:** `cast_facing_tests.rs` P-1 to P-8 and P-11 with arcs the tests author (P-4 edits the shipped
  Liberator analogue's Defender Mode to `0`); with the gate disabled P-1, P-4, P-5, P-6, P-8 and P-11 fail.
  `catalog/validation.rs` P-9; `sim_types` P-12; the helper's unit tests (P-7).
- **Erratum, P-12:** D-1's `15 → 2 731 ± 1` halves the width twice over; by D-1's own definition (the whole width,
  halved) `15 → 1 365` and `30 → 2 731`. The test pins both.
- **P-11:** no targeted autocast exists to author (the autocast kinds are `AttackDash`, `Morph`,
  `AcquireExcluded`, `LeaveMode`, none with a target). The one cast the simulation gives a unit on a target by itself,
  the re-cast of a re-executable channel (batch 2 D-5), is tested instead: it faces its target before it starts.
- **B-371 (found by V-6; S-F8 before WP3):** Blink and Shadow Stride are `BlinkTeleport` effects, not targeted
  casts: the gate does not read them and D-1's validation refuses an arc on them. WP3 must not author Blink's
  `360` (it is refused, and not needed), and Shadow Stride, whose 5.0.14 row takes the default `Arc`, is not turned.
  The orchestrator decides before WP3: extend the gate to teleports aimed at a point, or record Shadow Stride as a
  deviation. Default meanwhile: WP3 leaves both teleports unauthored and B-371 open.
- **S-F1:** evidence §2.

## Amendment 1 (orchestrator, 2026-12-14): teleports aimed at a point are gated too (B-371, S-F8)

Round A found that Blink and Shadow Stride are teleports, not targeted casts: the gate never reads them and validation refuses
an arc on them (B-371). In 5.0.14 Blink carries `Arc 360` (no turn), and Shadow Stride sets no `Arc`, so it takes the engine
default, which Q0220 U-58 reads as 0. Leaving Shadow Stride ungated would make the Dark Templar analogue the one caster of a
point ability that skips the turn the data asks for.

Decision:
- **The gate covers teleports aimed at a point.** Validation admits `facing_arc_deg` on a teleport; the teleport's start asks the
  same gate as a point cast (direction centre to target point, U-62), before the teleport is attempted. No new state.
- **WP3 authors both:** Blink 360 (no turn, no change), Shadow Stride 0 under U-58. A later answer to Q0220 U-58 changes only the
  data. B-371 closes with WP5's re-record.
- **Order of work.** This is built at the start of round B, before WP3's arcs, with every arc still 360: S-F1 applies to it.

**Round B (Amendment 1, WP3–WP6), branch `facing-build`**, on round A (`f8b74e21`). `origin/main` and `morph-build`
had not moved, so nothing was merged. Evidence:
[`docs/evidence/2026-12-14-cast-facing.md`](../evidence/2026-12-14-cast-facing.md) §3–§4.

- **Amendment 1** (`8ebbb035`): `AbilitySpec::is_point_teleport`; the gate and validation read `facing_arc_deg`
  on a teleport aimed at a point. The command phase still teleports at once a caster that faces its point. One
  that does not face it gets the cast order at the front of its queue (`defers_unfaced_teleport`,
  `Entity::issue_cast_at_front`), ahead of the orders it keeps. The movement phase then turns it, teleports it and
  pops the order, so it resumes its other orders as after an instant teleport. Waiting at the front, the order
  also waits behind a weapon's wind-up or a channel, which only a caster that has to turn can meet. Blink and
  Shadow Stride carried `360` and every teleport literal in the tests `360`: S-F1 held (evidence §3).
- **WP3** (`883eadb0`): the arcs of D-3 with their citations; Shadow Stride takes the default (Amendment 1).
  Shipped-row tests P-1, P-4, P-5, P-6 and the teleports; P-10 in the shipped-arc table and in
  `faction_derivation_tests`. **P-11 stays on its scratch ability:** the shipped Graviton Beam, the one
  re-executable catalog ability, never re-casts, because its target still bears the lingering disable when the
  channel ends (batch 2's `p7_graviton_beam_does_not_re_execute_on_its_lingering_target`).
- **Moved worlds:** no golden checkpoint, pin or recorded matrix outcome moved. Two matrix battles moved with their
  claims intact on every seed (`37a_abduct_sieged_tank`, `38a_fungal_turns_zerglings`): each cast lands a tick or
  so later, after its caster's turn. They are restated with a trace under Q0190 (a) in evidence §4.2. S-F4 did not
  fire.
- **WP4:** the client's command, card, cast and order tests passed; no production change (evidence §4.3).
- **WP5:** nothing to re-record (evidence §4.4). B-367 and B-371 fixed; B-372 unused.
- **S-F7:** callgrind +0.012 % per tick, throughput floor met, wasm32 goldens identical (evidence §4.5).
