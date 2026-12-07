# Blueprint: How a Caster Stops to Cast — ability `NoDeceleration` and `AllowMovement` (B-283)

This plan settles bug B-283 of the register against StarCraft II 5.0.14. It models two ability flags of
5.0.14's `CAbilEffect` family: `Flags NoDeceleration` (the caster does not slow down as it nears the range it needs
to cast) and `Flags AllowMovement` (the cast need not wait for the caster to come to rest). Both are added as
catalog data on `AbilitySpec`, and the cast pipeline reads them.

The model is plan [`2026-12-03-slowing-and-no-deceleration`](2026-12-03-slowing-and-no-deceleration.md) (Done),
which did the same for weapons: its D-3 (`NoDeceleration` halts at once) and D-4 (the data field) are the pattern
followed here. Its §13 F-2 deferred this row.

**Why a new plan and not an amendment to the 2026-12-03 plan.** That plan is `Done`, with an `## As built`
section and its own evidence file. Its work packages, stop rules and properties are about weapons in their band, and
its files (`combat.rs`, the pursuit) are not this plan's. An amendment would reopen a finished plan for a different
pipeline: the targeted cast of plan [`2026-11-10-spellcaster-mechanics`](2026-11-10-spellcaster-mechanics.md) D-7.
This plan reuses the earlier plan's tools: `Entity::own_velocity`, the B-39 glide law (`glide_step`) and
`combat::at_rest`'s reading of "still decelerating". It does not change them.

A full plan is required (charter §6). It adds a mechanic and a catalog field, and it must prove a negative: no
shipped world moves (§7). The caller expected the plan to add hashed state and bump the checksum schema. Reading the
code shows it needs neither (§5): `AbilitySpec` is catalog data and is not encoded in the checksum, and the rule
reads only state that is already hashed.

**Status of this document:** a stage 1 blueprint under charter §6, written on 2026-12-07 against `main` at
`824a7b49` (checksum schema 78). Code is read from that tree.
- Line numbers drift, so search for the quoted symbol.
- Claims not confirmed while planning are marked **verify**.
- Later decisions are appended as `## Amendment N (orchestrator, YYYY-MM-DD): <decision>`, numbered from 1.
- An `## As built` section follows the merge.

**Questions and standing rules.**

| Question or rule | State | Where in this plan |
|---|---|---|
| Charter §8: mechanics follow StarCraft II 5.0.14; an unnamed difference is a bug | Standing rule | §2, every D |
| Charter §3.3: no hardcoded identities; capabilities are read from data | Standing rule | D-1 (two data flags; no branch names an ability or unit) |
| Q0067 (closed, option 2): unset `Deceleration` reads as `Acceleration`; braking covers orders that end without arriving and pursuit | Answered; this plan applies the same rate to a cast's approach (D-2) | D-2 |
| Owner, 2026-11-20: no fitting to fixed seed sets; judge on principled properties | Followed: no tuned constant; every number is 5.0.14 data | §6, §7 |
| Owner, 2026-11-29: allies nudge attackers only within their band; Hold Position never moves; enemies never push | Standing rule; not touched (a caster's glide is its own motion, as in the 2026-12-03 plan's D-1) | §8 S-3 |
| Q0002: scoping is the agent's call if written down | Standing rule | §13 |
| Q0061: implementation agents hand back after `cargo gate quick`; a verifier runs `cargo gate package` | Standing rule | §10 |
| New owner question | None required. A draft is in §12, with the default this plan builds | §12 |

---

## 1. Summary

| Item | Today (`main` `824a7b49`) | After this plan |
|---|---|---|
| A cast's approach (`walk` → `brake(0)`) | Brakes towards the target's **centre** (`cast_approach_goal`), so it never brakes before the range check passes while the braking distance is shorter than the cast reach | Without `NoDeceleration`: brakes so that it stops at the **cast reach** (D-2). With it: no braking at all (D-2) |
| The tick the range check passes | The cast runs in the movement phase and the caster commits no step, so it **halts at once**, whatever its deceleration: every ability already behaves as `NoDeceleration` | Halts at once with `NoDeceleration`, with an instant deceleration, or when already at rest. Otherwise `AllowMovement` casts now and glides on; without either flag it glides to rest and then casts (D-3) |
| Data | No field | `AbilitySpec::stops_without_deceleration` and `AbilitySpec::casts_while_moving`, both `#[serde(default)]` (D-1); set on the Viper analogue's two abilities and on Psionic Storm (D-4) |
| Shipped worlds | — | **None moves** (§7): the only caster with a finite deceleration is the Viper analogue, and both its abilities carry both flags, which is today's behaviour |
| Checksum | Schema 78 | Schema 78: no new hashed state, no bump (§5) |

---

## 2. What StarCraft II does

### 2.1 Sources

Game data is SC2GameData `5444e12f13`. It is read from `~/scratch/combat_wp3_data/<layer>/AbilData.xml` with the
override chain `core → liberty → libertymulti → swarm → swarmmulti → void → voidmulti → balancemulti`. Triage's
copies in `~/scratch/triage1207/data/` (`core`, `balancemulti`) are byte-identical to that tree (checked with `cmp`
while planning). The census in this section was produced by `~/scratch/b283-plan/census.py`, with its output in
`~/scratch/b283-plan/census.txt`. That output gives each ability's last writer of each flag along the chain.

The evidence kinds are:
- [DATA]: the game data itself.
- [WIKI]: the owner's local SC2Mapster mirror `~/scratch/sc2-wiki/sc2mapster/`, a secondary source that is never
  quoted into shipped files.
- [COMM]: other community sources.
- [INF]: an inference, stated as such.

| # | Claim | Evidence | Kind |
|---|---|---|---|
| S1 | `NoDeceleration` and `AllowMovement` are flags of `CAbilEffect` abilities. The `CAbilEffect` default sets neither (its flags are `AbortOnAllianceChange`, `CancelResetAutoCast`, `ChannelingMinimum`, `RangeUseCasterRadius`, `ReApproachable`, `RequireTargetVision`, `WaitToSpend`, `UpdateChargesOnLevelChange`), and the `CAbilEffectTarget` default adds only `BestUnit` | `core` AbilData:34–88 (flags :45–52), :346–351 | [DATA] |
| S2 | "No Deceleration: prevents the caster from decelerating when it is near the range needed to cast" (paraphrased; the same text is on both pages) | `Data__Abilities__Effect_-_Target.wikitext`:299, `Data__Abilities__Effect_Instant.wikitext`:215 | [WIKI] |
| S3 | "Allow Movement: allows the casting unit to turn while preparing to cast" (paraphrased). Plan `2026-11-10-spellcaster-mechanics` D-7.5 read the flag as "no prior stop is needed" before a cast | `Data__Abilities__Effect_-_Target.wikitext`:283; plan D-7.5 | [WIKI], [INF] |
| S4 | So, without `NoDeceleration`, a caster with a finite deceleration slows down as it nears its cast reach, the way a walk brakes into its destination. With the flag it keeps its speed up to the reach and then stops without decelerating, as `NoDeceleration` does for a weapon (plan `2026-12-03` D-3) | S2; plan `2026-12-03` S3, S6 | [INF] |
| S5 | And `AllowMovement` decides whether the cast may begin while the caster still decelerates (a weapon's `Slowing`) or only once it is at rest (a weapon's default, `Stopped`). Community threads report casters with neither flag stopping before they cast, and editors setting both flags to cast without stopping (search on 2026-12-07: sc2mapster threads "graviton beam without stopping", "cast time with movement"; anecdotal and partly conflicting) | S3; [COMM] | [INF]; **verify** (S10) |
| S6 | **Census of the shipped analogues.** `Yoink` (Abduct, `tongue_chameleon`): `AllowMovement` `swarm` AbilData:1227, `NoDeceleration` :1228. It is overridden in `swarmmulti` :396–398 (`UseMarkerArray Approach 0` only) and `voidmulti` :1753–1756 (`CastOutroTime`, `TargetFilters` only); neither touches a flag. `BlindingCloud` (`tongue_chameleon`): `AllowMovement` `swarm` :1199, `NoDeceleration` :1200; `swarmmulti` :78–80 sets only `Range` | census; the lines named | [DATA] |
| S7 | `PsiStorm` (`cerebral_elder`): `AllowMovement` `liberty` AbilData:2065 only. Its later entries (`libertymulti` :192, `swarm` :1108) set no flag | census | [DATA] |
| S8 | Neither flag on the remaining shipped abilities: `FungalGrowth` (`mycelium_shaman`; `liberty` :482, `libertymulti` :38, `swarm` :530, `swarmmulti` :233, `void` :672, `voidmulti` :412, `balancemulti` :353); `SpawnLarva` (Inject Larva, `hive_matron`; `liberty` :964–982, `voidmulti` :922–924, `balancemulti` :779); `QueenBuild` (`CAbilBuild`, Spawn Creep Tumor, `hive_matron`; `liberty` :3650–3664) and `CreepTumorBuild` (`moss_seedpod_dome`; `liberty` :3752, `swarm` :643, `void` :184, `voidmulti` :289); the mode morphs `SiegeMode` and `BurrowLurkerMPDown` (`CAbilMorph`, not targeted casts) | census | [DATA] |
| S9 | The flags are also set on abilities with no analogue in the catalog: `NoDeceleration` (most with `AllowMovement`) on `EyeStalk`, `ViperConsume`, `ViperConsumeMinerals`, `ViperConsumeStructure`, `PulsarBeam`, `PulsarCannon`, `TemporalField`, `CorruptionBomb`, `CorsairMPDisruptionWeb`, `GravitonBeam`, `GuardianShield`, `MedivacHeal`, `Yamato`, `Transfusion`, `Corruption`, `Contaminate`, `FlyerShield`, `Hyperjump`, `InfestedTerransLayEgg`, `InvulnerabilityShield`, `LeechResources`, `MothershipCorePurifyNexus`, `NexusShieldRechargeOnPylon`, `RavenRepairDroneHeal`, `AmorphousArmorcloud`, `ResourceStun`, `RestoreShields`, `Scryer`, `SeekerDummyChannel`, `SpawnChangelingTarget`, `VoidSiphon`, `BuildingStasis`. `AllowMovement` alone on 21 more besides `PsiStorm`, among them `Feedback`, `SeekerMissile`, `OracleRevelation`, `RavenShredderMissile`, `TempestDisruptionBlast` | census (56 abilities with one flag or both) | [DATA]; out of scope until their analogues exist |
| S10 | The exact engine rule (whether "near the range" means a braking run that ends at the reach, and what counts as "at rest") is not in the data | — | **verify**; this plan reads it with the B-39 braking law and `combat::at_rest`'s threshold (D-2, D-3) |

### 2.2 The rules that follow

1. **Approach.** A caster out of range walks towards its target. It decelerates near its cast reach at its
   deceleration, so that it would come to rest at the reach, unless the ability is `NoDeceleration`. In that case
   it runs at its accelerated speed until the range check passes (S2, S4).
2. **In range, the stop.** With `NoDeceleration` the caster halts at once (S4). Without it, the caster stops at its
   deceleration. A caster whose deceleration is instant halts at once either way (Q0067).
3. **In range, the start.** With `AllowMovement` the cast may begin while the caster still decelerates. Without it,
   the cast waits until the caster is at rest (S5).
4. **The two flags together (the subtle case).** `NoDeceleration` halts the caster on the tick it reaches range, so
   the caster is at rest and `AllowMovement` has no stop left to act on. `Yoink` and `BlindingCloud` carry both
   flags, and they behave exactly as `NoDeceleration` alone would. `AllowMovement`'s other reading, turning or moving
   *while preparing* a cast (S3), needs a `CastIntroTime`. No shipped ability has one (plan `2026-11-10` §3 and the
   catalog comments), so that reading is out of scope (§13 F-1).

---

## 3. Diagnosis (on `main` `824a7b49`, read from the code)

- **The approach.** `SimWorld::walking_goal` (`movement/locomotion.rs`), on a `UnitOrder::CastAbility`, calls
  `cast_approach_goal` (`world/casts.rs`). That returns the target body's centre while `cast_in_range` fails, and
  the caster walks there like a move. `MotionDraft::walk` then calls `self.brake(SimScalar::ZERO)`, which brakes
  into that **centre**, not into the reach `cast_range + caster radius + target radius` that `cast_in_range`
  measures.
- **Why that brake never shows on a shipped caster.** `braking_speed` lowers the step only once the remaining
  distance is at most the braking run `v² ÷ (2d) + v ÷ 2`. That run is:
  - for the Viper analogue (`max_speed` 0.1652, `deceleration` 0.009408 in `units.ron`):
    0.1652² ÷ 0.018816 + 0.0826 ≈ **1.53** world units;
  - for every ground caster: zero (`deceleration` 3.136 ≥ `max_speed`, so `MotionEntry::deceleration` is `None`
    and `brake` returns early).

  The Viper analogue's smallest reach is 10 (Abduct: 9 + its radius 1 + the target's radius) and 11 (Blinding
  Cloud: 10 + 1). Its brake therefore never lowers a step before the range check passes. [INF from the code;
  **verify** in WP0 with a scratch trace.]
- **The in-range tick halts.** When `cast_approach_goal` returns `None`, `walking_goal` breaks with
  `MotionAction::Cast`:
  - `advance_checked_movement` runs the cast after every walker and commits no proposal for the caster;
  - its `own_velocity` stays at the zero that `prepare_movement_snapshot` wrote;
  - collision writes its achieved `velocity` from `pos_at_tick_start = origin`, which is zero.

  The caster stands on the cast tick, and a backswing (`is_action_locked`) holds it after that. Every ability
  therefore behaves today as rule 2's `NoDeceleration` halt.
- **So the register row overstates the shipped gap.** B-283 says "a cast's approach brakes into its goal at the
  caster's deceleration; the Viper analogue's Abduct is the shipped case". Reading the code, the Viper analogue's
  casts already match 5.0.14 (both flags, rule 4). The gap is real but latent: an ability **without**
  `NoDeceleration` on a caster with a finite deceleration would neither brake into its reach (rule 1) nor glide or
  wait (rules 2 and 3). No such pair ships (S6–S8: every other caster is ground with an instant deceleration). WP0
  corrects the row.
- **No field.** `AbilitySpec` (`sim_types/src/commands.rs`) has no flag. `AbilitySpec` has no
  `deny_unknown_fields`, so the RON loader would silently ignore an unknown key. D-1 therefore adds the fields to
  the struct, not as free keys.

---

## 4. Design decisions

### D-1. The data fields

```rust
/// Whether a caster stops without decelerating for this ability (5.0.14 `Flags NoDeceleration`
/// of a `CAbilEffect` ability): it keeps its accelerated speed until its cast reach and halts on
/// the tick the range check passes. `false` (the engine default, `core` AbilData:34–88): a caster
/// with a finite deceleration brakes into its reach and stops at its deceleration. Read only for a
/// targeted cast ([`AbilityEffectSpec::is_targeted_cast`]). Catalog data, not hashed.
#[serde(default)]
pub stops_without_deceleration: bool,
/// Whether the cast may begin while its caster still decelerates (5.0.14 `Flags AllowMovement`):
/// `true` casts on the tick the range check passes and lets the caster glide on; `false` (the
/// engine default) waits until the caster is at rest. Read only for a targeted cast. Catalog
/// data, not hashed.
#[serde(default)]
pub casts_while_moving: bool,
```

- The fields go on `sim_types::AbilitySpec`, after `usage`. The names follow `WeaponSpec::stops_without_deceleration`,
  so the same 5.0.14 flag has one name in both places. `casts_while_moving` is a `bool`, because the ability flag is
  a `bool`, unlike the weapon's three-valued `AllowedMovement`.
- **Capability, not identity (charter §3.3).** No code names an ability or a unit. The pipeline reads the two flags,
  exactly as `WeaponSpec`'s flag is read.
- **Validation** (`catalog/validation.rs`, next to `mode_ability`): a flag set on an ability whose
  `effect.is_targeted_cast()` is false is refused, with a typed `CatalogError::Invalid` naming the field and the
  reason "only a targeted cast approaches its target". In 5.0.14 a `CAbilEffectInstant` (for example
  `GuardianShield`) can carry the flags, but no instant ability approaches anything in this model. Refusing the flag
  there keeps the data from claiming an effect it does not have.
- **Alternatives considered.**
  - One `Option<CastMotion>` struct: rejected. Two independent engine flags read better as two defaulted `bool`s,
    as `UnitModeSpec` does, and `None` versus `Some(false, false)` would be one state with two spellings.
  - A per-archetype field: rejected. The flags are per ability in the data (S6, S7).

### D-2. The approach brakes into the reach, or not at all (rule 1)

- `walking_goal`'s `CastAbility` branch returns, besides the goal, how far short of it the walk brakes. The
  `Continue` payload becomes a small `WalkGoal { point, brake_short: Option<SimScalar> }`:
  - `Some(ZERO)` for every other order (today's `brake(0)`);
  - for a cast approach, `Some(reach)` when the ability is not `stops_without_deceleration`, and `None` (no brake)
    when it is.

  `MotionDraft::walk` calls `brake(short)` only for `Some(short)`.
- `reach` comes from a new `SimWorld::cast_reach(caster, ability, target_radius)` in `world/casts.rs`. It is
  extracted from `cast_in_range`, which then calls it, so the brake and the range check measure the same thing.
  `cast_approach_goal` returns `(point, reach)`.
- `brake(short)` measures along the stored route, then on to the goal (unchanged). For an air caster with no route
  that is the straight distance, and the braking run ends at the reach.
- **Ground casters do not change.** `brake` returns early without a deceleration.
- **Alternative considered: stop inside the range by a glide**, as weapons have done since the 2026-12-03 plan's
  D-2. Rejected for abilities. The weapon rule rests on 5.0.11's patch note about workers (S2 there), and nothing
  like it exists for abilities. S2 here says the deceleration happens *near* the range, that is, before it. This is
  the one reading an owner might want to weigh in on (§12).

### D-3. The tick in range: halt, cast gliding, or wait for rest (rules 2 to 4)

A new function decides the in-range tick, before `walking_goal` breaks with `MotionAction::Cast`. It is
`SimWorld::cast_start(entry, ability) -> CastStart` in `movement/locomotion.rs`, beside `wind_up_motion`.

| Condition, in order | Answer | This tick |
|---|---|---|
| `entry.deceleration` is `None` (instant), or `ability.stops_without_deceleration`, or `glide_step(entry)` is zero (at rest by the glide law) | `Halt` | as today: `MotionAction::Cast`, no committed step |
| `ability.casts_while_moving` | `CastGliding` | `MotionAction::Cast` carrying the caster's glide proposal (`glide_step` along `entry.own_velocity`, settled on terrain by `settle_glide`). After the cast is attempted, `advance_checked_movement` commits the proposal with `commit_motion`, so `own_velocity` records the glide |
| otherwise | `WaitForRest` | `MotionAction::Commit` of the glide proposal; the order stays at the front, and the cast runs on the first tick `cast_start` answers `Halt` |

- **"At rest" is the glide law's.** `glide_step` returns zero exactly when `|own_velocity| ≤ deceleration`, which is
  `combat::at_rest`'s threshold (2026-12-03 AB-5). No constant is introduced.
- **Rule 4 falls out of the order of the rows.** `stops_without_deceleration` is checked before
  `casts_while_moving`, so both flags behave as `NoDeceleration` alone.
- **The glide is not cut at the reach.** A gliding caster may drift past its reach before it casts (`WaitForRest`)
  or after it (`CastGliding`). A cast, unlike a weapon band, has no maximum range that the glide could leave and
  then need. The drift is at most the braking run (1.53 for the Viper's numbers) and stays inside the range, because
  D-2's brake starts it at the reach moving inwards.
- **After the cast.** A backswing (`cast_backswing_ticks`) still holds the caster from the next tick
  (`is_action_locked` sets velocity 0). In 5.0.14 a `CastOutroTime` might let an `AllowMovement` caster glide on.
  That is not modelled (§13 F-2).
- **The anchored branch** (`is_on_hold`, `is_immobile`, channelling) is unchanged: an anchored caster has no own
  motion.
- **Why a proposal and not a second phase.** `commit_motion` is the only writer of `own_velocity`, and committing
  the glide through it keeps D-1 of the 2026-12-03 plan intact: own motion is written once per tick, by movement.

### D-4. Data

In `assets/catalog/units.ron`, each with a comment citing its line:

| Unit row | Ability | `stops_without_deceleration` | `casts_while_moving` | Source |
|---|---|---|---|---|
| `tongue_chameleon` | Abduct | `true` | `true` | `swarm` AbilData:1228, :1227 |
| `tongue_chameleon` | Blinding Cloud | `true` | `true` | `swarm` AbilData:1200, :1199 |
| `cerebral_elder` | Psionic Storm | (omitted, `false`) | `true` | `liberty` AbilData:2065 |
| `mycelium_shaman` | Fungal Growth | (omitted) | (omitted) | S8 |
| `hive_matron` | Inject Larva, Spawn Creep Tumor | (omitted) | (omitted) | S8 |

- The existing comments that say "the cast may start while moving (Flags AllowMovement …, plan D-7.5)" become the
  field's citation.
- Psionic Storm's flag changes nothing in a shipped world: its caster's deceleration is instant (row 1 of D-3).
  It is set anyway so the data is the game's.
- Mode toggles (`SiegeMode`, `Burrow`) and `structures.ron` abilities get no field. Validation would refuse it.

### D-5. What is published

Nothing new. A caster that glides (`WaitForRest`, `CastGliding`) shows `Walk` while it slides, through the existing
animation path of `settle_glide`. No `RenderSnapshot` or `PlayerView` field changes.

---

## 5. Determinism and checksum

- **Integer state only.** The brake is the existing `braking_speed` in `SimScalar`, the glide is `glide_step`, and
  the reach is `SimScalar` sums. No float, so C7 is unchanged.
- **No new hashed state, no schema bump.**
  - The two fields live in `AbilitySpec`, which the checksum never encodes (`checksum/encoding.rs` encodes
    `AbilitySource { unit_type, ability }` indices and the order's `ability_index`, never the spec).
  - The rule reads only `Entity::own_velocity` (hashed since schema 72), the archetype's rates and the order.
  - Nothing persists between ticks that is not already hashed: `WaitForRest` keeps the order that is already queued,
    and the glide writes `own_velocity` through `commit_motion`.

  **Stop rule S-5:** if implementation finds it needs new cross-tick state, it stops and amends this plan. The
  schema would then become the next free number at merge (79 if 78 is still the latest).
- **Order independence.** Each caster reads and writes only its own entry and entity. The glide proposal of a
  `CastGliding` caster is committed after the cast attempt, in the same loop position as today's cast. The movement
  order rotation probe (`set_movement_order_rotation`) must give identical checksums for offsets 0, 1 and 7 on every
  test world of §6.
- **Goldens.** None is expected to move (§7). `golden_replay.ron`, `golden_replay_orders.ron`, the sandbox constant
  and the pinned Horizon checksums (`horizon_pocket_tests`, `horizon_wp21_tests`, `horizon_wp23_tests`) must
  reproduce byte for byte on native debug and release and on `wasm32-wasip1` debug and release (the determinism
  jobs). **No re-recording.** A golden that moves is stop rule S-1.
- **Throughput.** Per caster under a cast order: one reach sum and one `glide_step`. The bars of the release
  benchmark apply unchanged. WP1 reports the instruction delta on the `64x64, 400` row (expected nil: no shipped row
  casts).
- **wasm.** No new dependency.

---

## 6. Acceptance: principled properties (fixed before implementation)

Each property is a test on a constructed world unless it is marked "measured". Worlds use a scratch archetype with
an air mover, a finite deceleration and a granted targeted ability (the `grant` helper pattern of
`spellcaster_pipeline_tests.rs`), plus a ground twin with an instant deceleration. No property names a unit except
P-9 and P-10, which pin the shipped data.

| # | Property | Test |
|---|---|---|
| P-1 | `NoDeceleration`: from order to cast, every approach tick's own speed is `min(top, previous + acceleration)` (never braked); on the first tick the range check passes the cast runs and `own_velocity` is zero | `ability_deceleration_tests::no_deceleration_runs_to_its_reach_and_halts` |
| P-2 | Neither flag: the approach brakes into the reach. Own speed never rises after braking starts, the cast runs on the first tick the caster is at rest (`glide_step` zero), never earlier, and its centre is within the reach then | `…::without_either_flag_a_caster_brakes_into_its_reach_and_casts_at_rest` |
| P-3 | `AllowMovement` only: the approach brakes into the reach (as P-2), and the cast runs on the first tick the range check passes. If the caster still moves then, `own_velocity` on that tick equals the previous own speed minus the deceleration along its direction (a cast without backswing; with backswing the next tick holds) | `…::allow_movement_casts_while_the_caster_still_glides` |
| P-4 | Both flags: the trajectory and the cast tick are identical to `NoDeceleration` alone, tick by tick (rule 4) | `…::both_flags_behave_as_no_deceleration_alone` |
| P-5 | Instant deceleration: for all four flag combinations, the trajectory and the cast tick are identical to the base (`main` `824a7b49` behaviour) | `…::an_instant_caster_is_unchanged_by_either_flag` |
| P-6 | `WaitForRest` keeps the order: the `CastAbility` stays at the front while the caster glides, energy and cooldown are untouched until the cast tick (`WaitToSpend`, plan `2026-11-10` D-7.3), and a non-queued new order given during the glide replaces it with nothing paid | `…::waiting_for_rest_keeps_the_order_and_pays_nothing` |
| P-7 | Validation: either flag on a `ToggleMode` or `Instant` ability is refused with the typed error naming the field | `catalog::validation` unit test |
| P-8 | Runtime data (charter §3.3, C6): an edited `units.ron` that clears Abduct's `stops_without_deceleration` loads in the same binary, and in a world built from it the scratch scenario's approach brakes (the trace differs from the shipped catalog's) | `runtime_catalog_tests::an_edited_cast_flag_changes_the_approach` |
| P-9 | Shipped data: the five rows of D-4 | `catalog_reference_values_tests::cast_stopping_flags_follow_starcraft` |
| P-10 | Shipped behaviour: the Viper analogue's Abduct and Blinding Cloud, ordered at 12, 16 and 24 world units, cast on the same tick, from the same position, with the same `own_velocity` trace as the base (WP0's recorded trace) | `…::the_viper_analogue_casts_as_before` |
| P-11 | `cast_reach` equals the reach `cast_in_range` tests, for a point, a unit and a placed structure | `world::casts` unit test |
| P-12 | Determinism: identical checksums for movement order rotations 0, 1 and 7 on every world of P-1 to P-6 | each test |
| P-13 (measured) | Every shipped world is byte-identical to the base: the goldens, the sandbox constant, the pinned Horizon checksums, the matchup matrix at its seeds of record (including the Viper Abduct battle, `matchup_matrix.ron` near line 1304) and harness seeds 1 to 1,000 | WP1 evidence |

`spellcaster_pipeline_tests.rs` builds `AbilitySpec` literals in its `ability` helper; they gain the two fields as
`false`, with no change of meaning. `abduct_tests`, `blinding_cloud_tests` and `psionic_storm_tests` run unchanged.

---

## 7. Worlds that move (expected)

- **None.** Every shipped ground caster has an instant deceleration (P-5). The Viper analogue carries both flags on
  both abilities, and rule 4 makes that today's behaviour (P-10, §3). The goldens field no caster with a finite
  deceleration casting without `NoDeceleration`.
- **Battles:** no winner can change. **Goldens:** no re-record. **Schema:** stays 78.
- **No fitting.** The bars are the properties of §6 and the stop rules of §8. No constant exists to tune. The
  development seed sets are the matrix tool's seeds of record and harness seeds 1 to 1,000. No held-out set is
  needed, because the bar on every set is byte identity rather than a distribution.

---

## 8. Stop rules (fixed in advance)

| # | Condition | Action |
|---|---|---|
| S-1 | Any shipped world of P-13 differs from the base (a golden checkpoint, the sandbox constant, a pinned Horizon checksum, a matrix run's trace or result, a harness family) | Stop, and report the first difference with its trace. The plan predicts none, so any difference means something other than D-2 or D-3 acted, or §3's reading is wrong |
| S-2 | WP0's trace shows the Viper analogue braking before its reach, or moving on its cast tick | Stop before WP1. §3 is wrong; the plan is amended with the measured shipped effect, and the goldens and §7 are restated |
| S-3 | A Hold Position unit moved, or an enemy pushed, by a gliding caster | Stop |
| S-4 | A caster under `WaitForRest` never casts (a stall: more than `⌈v ÷ d⌉ + 1` ticks in range without its cast, with the order still valid) | Stop; trace it |
| S-5 | New cross-tick state is needed (§5) | Stop; amend the plan (schema next free) |
| S-6 | A determinism difference between the four builds, or between movement order rotations | Stop |
| S-7 | Throughput below the release benchmark's bar on any row | Stop; report the row |

---

## 9. Client consequences

None in code. The client's admission (`would_accept_cast_order`) and its command card do not read the new fields.
A gliding caster plays `Walk`, an existing animation.

---

## 10. Work packages (commit order)

Base: `main` at or after `824a7b49`. `movement/locomotion.rs` is shared with the Horizon work (`horizon-fix` branch
and its amendments), so WP1's second commit must not run while another package edits that file. The orchestrator
checks this before launching. Each implementation package hands back after `cargo gate quick` and the tests it
changed; a verifier runs `cargo gate package` on the final tree (Q0061).

### WP0: records and base trace (XS; docs and scratch)

- `DESIGN.md` §4: correct B-283's row per §3. It becomes "the gap is latent: an ability without `NoDeceleration` on
  a caster with a finite deceleration neither brakes into its reach nor glides; the Viper analogue's casts (both
  flags) already halt at once", pointing to this plan.
- Register one new row, number provisional (the next free at merge): **Blinding Cloud's range is 10, 5.0.14's is
  11.** This data miss was found while planning: `swarmmulti` AbilData:78–80 overrides `swarm` :1204's `Range 10`
  with `Range index="0" value="11"`, and no later layer touches it. The `units.ron` comment cites only `swarm`. It is
  out of this plan's scope (§13 F-4).
  *Done before this WP:* registered as **B-305** and planned by plan `2026-11-10-spellcaster-mechanics`
  Amendment 10. WP0 adds no row. If B-305's WP10a has landed, the base trace is recorded on reach 12 (11 + 1);
  otherwise Amendment 10 A10.7 re-records P-10's Blinding Cloud rows.
- Base trace in scratch (`~/scratch/b283/`, a test binary with a unique name under the worktree's
  `CARGO_TARGET_DIR`): for the Viper analogue's two abilities at 12, 16 and 24 world units, against a still target,
  record per tick: own speed, the distance to the target, the step limit from `brake`, and the cast tick. This
  checks §3 (S-2) and gives the values P-10 pins. Record the P-13 base on `main`: the matrix results and the harness
  family digests.

### WP1: the flags and the cast stop (S–M; `sim_types`, `sim_core`, data; B-283)

Two commits:

1. **The fields, latent.** D-1 (fields, docs, validation), D-4 (data). Tests: P-7, P-9, the `AbilitySpec` literals
   in tests, `runtime_catalog_tests` reading the fields from RON. Nothing reads the fields yet, so every world is
   byte-identical.
2. **The rule.** D-2 (`WalkGoal`, `cast_reach`, the brake into the reach or none), D-3 (`cast_start`,
   `MotionAction::Cast` carrying an optional glide proposal, `WaitForRest`). Tests: P-1 to P-6, P-8, P-10 to P-12.
   Measured: P-13 against WP0's base, and stop rules S-1 to S-7.

B-283 → fixed, with the commit and the evidence. Goldens are not re-recorded (S-1 if they move).

### WP2: bookkeeping (XS; docs)

- `DESIGN.md`: B-283's row fixed. The "Abilities and spells" subsystem row gains one clause (a caster stops for its
  cast by its ability's `NoDeceleration` and `AllowMovement`).
- This plan's `## As built`, and the `docs/plans/README.md` row set to `Done`.
- One-line pointers from plan `2026-12-03-slowing-and-no-deceleration` §13 F-2 and plan
  `2026-11-10-spellcaster-mechanics` D-7.5 to this plan.
- Evidence file `docs/evidence/2026-12-07-ability-no-deceleration.md` with WP0's trace and P-13's comparison.

---

## 11. File ownership

| File | WP | Change |
|---|---|---|
| `crates/sim_types/src/commands.rs` | 1 | two `AbilitySpec` fields, docs |
| `crates/sim_core/src/catalog/validation.rs` (and `catalog/spells.rs` if the error needs a variant) | 1 | flag only on a targeted cast |
| `assets/catalog/units.ron` | 1 | D-4 |
| `crates/sim_core/src/world/casts.rs` | 1 | `cast_reach`; `cast_approach_goal` returns the reach |
| `crates/sim_core/src/movement/locomotion.rs` | 1 | `WalkGoal`, the brake's short, `cast_start`, the cast's glide commit |
| `crates/sim_core/tests/ability_deceleration_tests.rs` (new), `runtime_catalog_tests.rs`, `catalog_reference_values_tests.rs`, `spellcaster_pipeline_tests.rs` (literals) | 1 | §6 |
| `DESIGN.md`, this plan, `docs/plans/README.md`, evidence | 0, 2 | records |

---

## 12. Owner question

None is required. The shipped effect is nil (§7), the data's flags are unambiguous (S6–S8), and the readings of
S2, S3 and S10 are the agent's to make under Q0002, recorded here. If the orchestrator judges D-2's choice
(anticipating brake, not the in-range glide weapons use) to be the owner's, this is the draft:

> **Q: How should a caster without `NoDeceleration` stop for a cast?**
> StarCraft II's ability flag `NoDeceleration` is described as stopping a caster "from decelerating when it is near
> the range needed to cast". Without it, the caster slows down. No shipped caster is affected today (the Viper
> analogue carries the flag; every other caster stops instantly), so this decides only future analogues.
> (a) **The caster brakes as it nears its cast range and arrives almost at rest** (the flag's description; like a
> move order braking into its destination). *Default.*
> (b) The caster runs to its range at full speed and then glides to rest inside it, as weapons do since B-178 and
> B-181 (5.0.11's worker note).
> The agent builds (a) meanwhile; switching to (b) later changes one call (`brake_short`) and the properties P-2 and
> P-3.

---

## 13. Out of scope and decisions recorded (Q0002)

- **F-1: `AllowMovement` during a cast's preparation** (turning or moving during `CastIntroTime`, S3). No shipped
  ability has a `CastIntroTime`, and the cast pipeline has no preparation stage. This comes back with the first
  analogue that has one.
- **F-2: motion during a backswing.** An `AllowMovement` caster is held by its `CastOutroTime` lock, as today
  (D-3). Whether 5.0.14 lets it glide through the outro is **verify**. It matters only with a finite deceleration,
  which only the Viper analogue has, and both its abilities halt first (rule 4).
- **F-3: the abilities of S9** without an analogue. Each takes its flags when its analogue is added; the census
  file lists them.
- **F-4: Blinding Cloud's range** (registered in WP0). This is a data correction that moves battles (the Viper
  analogue casts from 1 world unit further), so charter §6 requires a plan level for it. It is left to its own
  plan or short note, so this plan's "no world moves" bar stays clean. Registered as B-305; planned by plan
  `2026-11-10-spellcaster-mechanics` Amendment 10, which confirms §3's margin (braking run 1.53 against reach 12).
- **F-5: `CAbilBuild` and `CAbilHarvest` approaches** (worker builds and gathering, whose workers decelerate at a
  finite rate): these are not `CAbilEffect` abilities, and the census finds neither flag on them. They are not
  touched.
- **F-6: `RangeSlop` and re-approach** (`ReApproachable`, `core` AbilData:45–52): not modelled (plan `2026-11-10`
  D-7.1). This plan does not change it.

---

## 14. Risks

| # | Risk | Effect | Mitigation |
|---|---|---|---|
| R-1 | Horizon's walk stages (arrival decision, group arrival, the frontier) assume `brake(0)` for every walk | A cast approach that brakes early is "arrived" or stalls short of its reach | The brake short of the reach brings the caster to rest **at** the reach, inside which the range check passes; P-2 asserts the cast happens; S-4 |
| R-2 | §3's nil reading is wrong for a path the planner did not see (for example a route longer than the straight line around an obstacle) | A shipped world moves | WP0's trace (S-2) and P-13 (S-1) before and after |
| R-3 | `MotionAction::Cast` carrying a proposal grows the per-actor action | Throughput | One `Option<MotionProposal>` per cast actor, in the retained `casts` vector; WP1 reports the row |
| R-4 | Another branch edits `locomotion.rs` at the same time | Conflict | §10: the orchestrator serialises |

---

## 15. Material (scratch, not committed)

- Game data `~/scratch/combat_wp3_data/` (`5444e12f13`); triage copies `~/scratch/triage1207/data/` (identical).
- Census: `~/scratch/b283-plan/census.py` and `census.txt` (each ability's last writer of each flag).
- Wiki mirror pages of S2 and S3 (`~/scratch/sc2-wiki/sc2mapster/pages/`), read 2026-12-07, not quoted into
  shipped files.
- Community threads of S5 (sc2mapster forums, searched 2026-12-07), anecdotal.

---

## As built

Built on branch `b283-build` from `main` `74bbe140`, 2026-12-07. Evidence:
[`docs/evidence/2026-12-07-ability-no-deceleration.md`](../evidence/2026-12-07-ability-no-deceleration.md).

| WP | Commit | What |
|---|---|---|
| WP0 | `b140d0cf` | B-283's row restated as latent. The base trace confirms §3: every approach tick of the Viper analogue at its accelerated speed, the caster still on its cast tick (S-2 did not fire). No new row for Blinding Cloud's range: the orchestrator registered it as B-305 (plan `2026-11-10-spellcaster-mechanics` Amendment 10), and the row points there |
| WP1.1 | `3a70c0db` | D-1 fields, validation (`cast_stopping_flags`, called from `mode_ability` for both ability lists of a unit and for structures), D-4 data; P-7, P-9 |
| WP1.2 | `ec1568ca` | D-2 (`WalkGoal`, `SimWorld::cast_reach`, `cast_approach_goal` returning the reach), D-3 (`CastStart`, `cast_start`, `PreparedCast` carrying the glide, `start_cast`); P-1 to P-6, P-8, P-10 to P-12 |
| WP2 | this commit | records |

Decisions taken while building (Q0002):

- **AB-1: the command-phase cast obeys D-3.** A non-queued cast order given while the caster already stands in range
  ran at once in the command phase (`order_effect_cast`), before movement, so D-3's rule would never have seen it: a
  caster moving fast in range would have halted whatever its flags. That path now casts at once only when the caster
  would halt (`SimWorld::casts_at_once`, the same `cast_start`); otherwise it keeps the order for the movement phase of
  the same tick, which casts while gliding or waits for rest. No shipped world changes (every shipped caster halts:
  the Viper analogue by `NoDeceleration`, the rest by an instant deceleration). P-3 and P-6 test this path.
- **AB-2: "at rest" read on the own speed.** `cast_start`'s rest test is `glide_step(entry)` zero, as D-3 says; no
  constant was added.
- **AB-3: P-12's two casters never cast on one tick.** Casts of one tick run in the movement phase's visit order and
  number their effects in it, so a rotation probe of two simultaneous casts differs on the base already. The test's
  second caster casts from a quarter further. This predates the plan and is not changed by it.
- **AB-4: the braking floor.** No stall was found (S-4): the brake's floor `min(remaining, deceleration)` lands the
  caster on its reach, which the exact range check accepts, in every swept geometry of P-2. No floor was added.

Measured (S-1 to S-7): goldens native debug and release and `wasm32-wasip1` debug and release, the pinned Horizon
checksums, the matrix's 244 runs and harness seeds 1 to 1,000 (14 families) byte-identical to the base; the 64x64,
400 row −0.015 % instructions per tick. Schema stays 78. B-283 is fixed in `DESIGN.md` §4.
