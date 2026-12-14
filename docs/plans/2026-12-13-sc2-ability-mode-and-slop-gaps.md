# Blueprint: StarCraft II 5.0.14 ability, mode and weapon-slop gaps — a second batch closing nine bug rows

This plan closes nine open rows of the bug register (`DESIGN.md` §4, as it stands on branch `gaps-build`), each left
open by the plan that found it:

| Row | Gap | Found by |
|---|---|---|
| B-316 | `CloakToggle::energy_cost_per_second` is read nowhere; no shipped row authors a `CloakToggle` | sc2-deviation-fixes Amendment 31 |
| B-68 | Smart Servos' Viking part: the Viking analogue's Assault and Fighter Mode switches keep their full length after the research | sc2-deviation-fixes Amendment 31 WP-S (R10) |
| B-320 | (Presentation.) A switch's published nominal length ignores a research that re-timed it | sc2-deviation-fixes Amendment 31 (D-31-7) |
| B-69 | The burrowed Infestor analogue cannot cast Neural Parasite (the row's remaining Archon clause stays open) | [`2026-12-08-zerg-burrow`](2026-12-08-zerg-burrow.md) F-4, R8 |
| B-324 | Graviton Beam's `ReExecutable` re-cast is not modelled | [`2026-12-08-control-spells`](2026-12-08-control-spells.md) V-8 |
| B-325 | Neural Parasite's tentacle flies one constant speed, not its mover's two phases (**restated**, §2.2 rule 6) | the same plan, §16 |
| B-362 | Burrowing stops the Drone analogue at once; 5.0.14 brakes it to rest first (`WaitUntilStopped 1`) | [`2026-12-12-sc2-mechanic-gaps`](2026-12-12-sc2-mechanic-gaps.md) V-7 |
| B-307 | The Warp Gate analogue's back morph does not block the Gateway's automatic morph for 2 Normal s | [`2026-12-07-autocast-toggle`](2026-12-07-autocast-toggle.md) D-5, F-6 |
| B-6 | One release slop (0.5) for every weapon; 5.0.14 gives each weapon its own `RangeSlop`, 1 by default | sc2-deviation-fixes WP9, Amendment 14 |

Every other open row was surveyed and left out, with its reason, in §14. The next batch can start from that table.

The rows share one subsystem: **what a unit's orders, abilities and weapons do between admission and effect**. That
covers a mode switch's start, length and presentation (B-362, B-68, B-320), a spell's caster stance, re-cast and
missile (B-69, B-324, B-325), the morph autocast after a back morph (B-307), a dead ability variant (B-316) and a
weapon's release tolerance (B-6). They follow the owner's rule of 2026-12-12 for batches: they land as **one batch**,
with **at most one schema step** (91), **one golden re-record** and **one package gate**. The work packages are
ordered for that. The latent mechanics come first (research nobody completes in a pinned world, spells nobody casts
there, a dead variant, a morph no battle runs). Then comes the one schema step, and the one row that moves battles
(B-6) comes last.

A full plan is required (charter §6): new mechanics (re-execution, a disabler timer, spell missile movers, a wait to
stop), new hashed state and a checksum schema bump, a change that moves battle outcomes matrix-wide, and changes across
`sim_types`, `sim_core`, `sim_fixtures`, `client` and the catalog.

**Status of this document:** a stage 1 blueprint under charter §6. It was written on 2026-12-13 against `main` at
`b9aa96bc` (checksum schema 89), and it builds on branch `gaps-build` (plan `2026-12-12-sc2-mechanic-gaps`, schema 90,
awaiting its package gate and batch landing). Code is read from `gaps-build` `ff865380`.
- Line numbers drift, so search for the quoted symbol.
- Claims not confirmed while planning are marked **verify** and listed in §2.3; WP0 settles them before any code.
- Later decisions are appended as `## Amendment N (orchestrator, YYYY-MM-DD): <decision>`, numbered from 1.
- An `## As built` section follows the merge.
- **Base:** the build starts only after `gaps-build` is on `main` (its schema 90, B-362 row, `glides_to_rest`,
  `interruptible_*` and `Detonate` are read here). If it is not, the builder branches from `gaps-build` and says so.

**Questions and standing rules.**

| Question or rule | State | Where in this plan |
|---|---|---|
| Charter §8: mechanics follow StarCraft II 5.0.14; an unnamed difference is a bug | Standing rule | §2, every D |
| Charter §3.3 / C5: no hardcoded identities; capabilities read from data | Standing rule | Every D names a data field; D-10 lists them. No rule names a unit, mode, ability or weapon |
| Charter §1.2: no fake media | Standing rule | D-11: no clip, prompt or look is added or requested |
| Q0002: scoping is the agent's call if written down | Standing rule | §14 |
| Q0061: implementation agents hand back after `cargo gate quick`; a verifier runs `cargo gate package` | Standing rule | §11 |
| Owner 2026-12-12: batch landings, one golden re-record, one package gate | Followed | §11 (rounds), §6 |
| Q0162 and owner 2026-11-20: no fitting to test sets; judge on principled properties | Followed: every value is 5.0.14 data or an existing rule; no held-out set is read | §7, §8 |
| Q0190 (a): a genuine 5.0.14 fix may move a matrix battle; restate it with a trace | Followed (B-6) | §8, WP9 |
| Owner 2026-11-29: allies nudge attackers only in their band; Hold Position never moves; enemies never push | Read; nothing here pushes a unit. The Drone's braking (D-6) uses the existing goal-less step | D-6 |
| Q0216 answer (2026-12-12): "use the closest-to-SC2 behaviour for every item" | Followed as the guide for every Q0218 default | §13 |
| Nocturne Coven (plan [`2026-12-09-nocturne-coven-faction`](2026-12-09-nocturne-coven-faction.md)): derived rows copy every mechanic of their Swarm twin | Followed: every changed Swarm row reaches its twin through `faction_derivations.ron`, and every new field is carried by `catalog/derivation.rs` (its exhaustive destructuring makes the compiler list each one) | D-10, P-17 |
| Q0052 (sanctioned deviations) | Read; none touches these mechanics | — |
| Q0217 (open, gaps): who is refunded a controlled morph's cancel | Not touched | — |
| Open questions in `docs/questions/open/` (read 2026-12-13) | None bears on these rows | — |
| New owner question | [Q0218](../questions/open/0218-ability-mode-slop-engine-details.md) (engine details U-45 to U-51); the plan proceeds on its defaults | §13 |

---

## 1. Summary

- **A dead variant removed (B-316).** `AbilityEffectSpec::CloakToggle` is authored by no row. Burrow is a mode, and
  the Ghost's and Banshee's cloaks are transient modes that drain energy through their own mode fields
  (D-31-2). The variant, its unread field and its readers are removed. The row is closed by removal, not by giving
  an unused field a meaning.
- **Smart Servos' Viking part (B-68).** `ModifyModeTiming` gains `glide_from_ticks_delta` and
  `glide_until_ticks_delta` for a mode's `landing` glide. `smart_servos` gains one effect on `vector_interceptor`'s
  `assault_mode`: both channels go from 42 to 18 ticks (−24), and the landing glide runs from 0 to 17.857 ticks
  instead of 9.518 to 30.946. B-68 keeps only its Hellbat clause (no Hellbat analogue).
- **The research-timed nominal length (B-320).** `ModeTransitionView::nominal_ticks` is the channel's fixed part
  after the owner's researches (`mode_channel_timing`), the same value the channel was drawn from. It is not the
  authored value.
- **Neural Parasite while burrowed (B-69).** The Infestor analogue's `burrowed` mode lists `Neural Parasite` in its
  `abilities: Only([...])` (5.0.14 `InfestorBurrowed`: `AbilArray NeuralParasite` and its card button). Existing
  channel rules decide the rest. The row is narrowed to the Archon merge.
- **Re-execution (B-324).** `AbilitySpec::re_executable: bool` (5.0.14 `Flags ReExecutable`). When a channel of
  such an ability finishes by itself (`ChannelEnd::Finished`), the caster casts it again on the same target through
  ordinary admission, provided no order is queued behind it. A refusal ends the order quietly. Data: Graviton Beam.
- **Spell missile movers (B-325).** `LaunchMissileDef` may name `phases` (the weapon missile's `MissilePhase` list)
  in place of a constant `speed`. An `ActiveMissile` then carries its speed, its path flown and its phase (hashed).
  Neural Parasite's tentacle flies `InfestorNeuralParasite`. It starts at rest, accelerates at 0.06272 per tick² to
  0.672 until 4.5 has been flown, then accelerates to 2.24. B-325 is restated: the mover's `Outro 4,5` is
  source-relative, not "the last 4.5 from the target".
- **Waiting to stop (B-362).** A non-gliding, non-transient switch admitted while the unit moves faster than its
  stance can brake in one tick is held at the front of the queue. The unit brakes with no goal until its velocity is
  zero, and only then is the switch committed (its random delay drawn, its channel begun). Only the Drone analogue
  and its Coven twin are affected (gaps V-7).
- **The Warp Gate disabler (B-307).** `MorphSpec::disables_autocast_ticks: Option<u16>` on the back morph (36 ticks,
  5.0.14 `UpgradeToWarpGateAutoCastDisabler` `Duration 2`). The morphed Gateway's hashed
  `Entity::autocast_block_ticks` counts down. While it runs, that morph autocast is held off: the automatic morph is
  not noted, and an `on` switch is accepted but cleared again in upkeep (the buff's `PeriodicEffect`).
- **Per-weapon release slop (B-6).** `WeaponSpec::range_slop: SimScalar` (required, 5.0.14 `RangeSlop`, core
  default 1) replaces the constant `RELEASE_RANGE_SLOP` (0.5) at the release check and in the fixtures' trace
  bands. A WP0 census fills every weapon row from the data. This is the batch's one battle-moving change.
- **Determinism.** Two hashed additions (`Entity::autocast_block_ticks`, and the spell missile's flight state).
  Schema **91** is provisional. Goldens and pins are re-recorded once, at WP9, after a trace-identity probe at WP6
  and the matrix restatement.
- **No new media.** No clip, prompt, look or shader. The burrowed Infestor's card button and Cancel already exist
  for the unburrowed stance and are read from data.

---

## 2. What StarCraft II does

### 2.1 Sources

The data are StarCraft II 5.0.14.94342, from the SC2Mapster SC2GameData copy (commit `5444e12f13`) in
`~/scratch/combat_wp3_data/`. The layers run `core` → `liberty` → `libertymulti` → `swarm` → `swarmmulti` → `void` →
`voidmulti` → `balancemulti`; the latest layer that sets a value wins, and an element redefined without `parent` in a
later layer merges into the earlier one. `liberty AbilData:N` is line N of that layer's file. Time: 1 Normal s =
25 / 1.4 = 17.857 ticks, with whole-tick periods rounded half up (S-5 of the deviation-fixes plan). Speed: ×0.056 per
tick. Acceleration: ×0.003136 per tick² (plan `2026-11-28-missile-movers-b52` §3). The wiki mirror
`~/scratch/sc2-wiki/` is secondary and is never copied into a shipped file.

**The dead cloak variant (B-316)**

| # | Source | What it says |
|---|---|---|
| K1 | `assets/catalog/*.ron` on `gaps-build` | No row authors `CloakToggle`. Burrow is `SwitchMode` on nine rows (plan `2026-12-08-zerg-burrow`). The Ghost's and Banshee's cloaks are transient modes (sc2-deviation-fixes D-31-2) |
| K2 | `crates/sim_types/src/commands.rs` `AbilityEffectSpec::CloakToggle` | `energy_cost_per_second` is documented as "drain per second while active" and read by no system (`catalog.rs` converts it; `derivation.rs` ignores it) |

**Smart Servos' Viking part (B-68) and the nominal length (B-320)**

| # | Source | What it says |
|---|---|---|
| V1 | `balancemulti` UpgradeData:738–783 (`SmartServos`; merges into `voidmulti` :788–833) | `Subtract` `Abil,AssaultMode,…SectionArray[Stats].DurationArray[Duration]` **1.34**; `…AssaultMode…[Mover]…[Delay]` **0.533**; `…AssaultMode…[Mover]…[Duration]` **0.2**; `…AssaultMode…[Actor]…[Duration]` 1.01; `…FighterMode…[Stats]…[Duration]` **1.333**; `…FighterMode…[Mover]…[Delay]` 0.6; `…FighterMode…[Collide]…[Delay]` 1.5; `…FighterMode…[Actor]…[Duration]` 1.0; one line with no `Operation` (an `Add`), `…FighterMode…[Mover]…[Duration]` **0.15**. The `RandomDelayMax` lines are commented out. `AffectedUnitArray` `VikingAssault`, `VikingFighter` |
| V2 | `liberty` AbilData:1410–1453 (`AssaultMode`, `FighterMode`) | `Stats` 2.34 and 2.333 Normal s (our 42 and 42 ticks). `AssaultMode` `Mover` `Delay 0.533`, `Duration 1.2` (our `landing` glide 9.518 → 30.946 ticks) |
| V3 | `assets/catalog/units.ron` `vector_interceptor` `assault_mode` | `cast_ticks: 42`, `leave_cast_ticks: 42`, random maxima 8.9286, `landing: Some((search_range: 3.75, glide_from_ticks: 9.518, glide_until_ticks: 30.946))`. Take-off has no glide (B-331, kept) |
| V4 | `crates/sim_core/src/world/presentation.rs` (`ModeTransitionView`) | `nominal_ticks` is `mode.cast_ticks` or `mode.leave_cast_ticks`, read from the archetype |

**Neural Parasite while burrowed (B-69)**

| # | Source | What it says |
|---|---|---|
| I1 | `balancemulti` UnitData:782–817; `voidmulti` :838–875 (`InfestorBurrowed`) | `AbilArray index="3" Link="NeuralParasite"`, plus `InfestorEnsnare` and `AmorphousArmorcloud`. Card buttons: **`NeuralParasite,Execute`** (2, 2) and **`NeuralParasite,Cancel`** (2, 3) only; no Fungal Growth or Microbial Shroud button |
| I2 | `balancemulti` AbilData:1444, `voidmulti` :1607 (`InfestorEnsnare`) | An air-only ensnare on no card of 5.0.14 melee: not a Fungal Growth, and out of scope |
| I3 | `liberty` BehaviorData:557–576 (`NeuralParasite`); control-spells N5 | The control ends when the target is hidden (`NotHidden`). Nothing names the caster's burrow |
| I4 | `units.ron` `mycelium_shaman` `burrowed` mode | `abilities: Only([])` |

**Re-execution (B-324)**

| # | Source | What it says |
|---|---|---|
| R1 | `liberty` AbilData:743–763 (`GravitonBeam`) | `Flags ReExecutable 1`, energy 50, range 4, `RangeSlop 4`, `CancelableArray Channel`, `UninterruptibleArray Channel` |
| R2 | `liberty` AbilData:514 (`MULERepair`), :1145 (`Repair`), `MedivacHeal`; `swarm` pickups and `WidowMineAttack` | The other abilities carrying the flag. Which of them our rows model as a cast ability is **verify** V-3 |
| R3 | `sc2mapster` *Data/Abilities/Effect - Target*:305 (control-spells C6) [WIKI] | `Re-executable` "allows the ability to be automatically cast again on the same target as soon as possible unless ordered otherwise. Used by healers" |

**The tentacle's mover (B-325)**

| # | Source | What it says |
|---|---|---|
| T1 | `liberty` MoverData:111–125 (`InfestorNeuralParasite`) | Phase 0: `Guidance`, `Acceleration 20`, `MaxSpeed 12`, **`Outro 4,5`**, no `Speed`. Phase 1: `Guidance`, `Acceleration 20`, `MaxSpeed 40` |
| T2 | Plan `2026-11-28-missile-movers-b52` S11, D-2, D-3 | "Source-relative outros are positive and target-relative outros are negative". A pair is a blend, and its midpoint is the end (`PhaseEnd::Flown`). A first phase with no `Speed` starts at rest. A phase that sets no value carries the previous one's on |
| T3 | `ability_effects.ron` `neural_parasite` | `LaunchMissile((to: TargetUnit, channelled: true, speed: 0.672, …))`: one constant speed |
| T4 | `void` MoverData:13–25 (`FungalGrowthWeapon`) | `Speed 100`, `MaxSpeed 12`, `Acceleration 1000`: constant 0.672 from the first tick, which our `fungal_growth` already flies. It is the census's control case (V-5) |

**Waiting to stop (B-362)**

| # | Source | What it says |
|---|---|---|
| W1 | `core` AbilData:505–515 (`CAbilMorph` default) | **`WaitUntilStopped 1`** |
| W2 | `liberty` AbilData:2598–2606 (`BurrowDroneDown`) | No override: the Drone waits to stop |
| W3 | Evidence `2026-12-12-sc2-mechanic-gaps` §1 V-7 (on `gaps-build`) | Every other waiting mode's stance brakes in one tick (deceleration 3.136 per tick ≥ its speed). The Drone analogue (speed 0.1575, deceleration 0.0078) brakes over about 20 ticks |

**The Warp Gate disabler (B-307)**

| # | Source | What it says |
|---|---|---|
| G1 | `balancemulti` BehaviorData:490–496; `voidmulti` :549–555 (`UpgradeToWarpGateAutoCastDisabler`) | A hidden buff, **`Duration 2`** (36 ticks), `PeriodicEffect UpgradeToWarpGateAutoCastOff`, `DisableWhileUnderConstruction`. No `Period`: the engine default (**not stated**, U-48) |
| G2 | `balancemulti` ValidatorData:155–158; `voidmulti` :160–163 | The autocast's validator refuses while the buff is on the Gateway |
| G3 | `balancemulti` EffectData:796–802; `voidmulti` :914–921 (`UpgradeToWarpGateAutoCastOff`) | `CEffectIssueOrder` `UpgradeToWarpGate` with `CmdFlags SetAutoCast 1` and no `SetAutoCastOn`: switches the autocast **off** |
| G4 | Plan `2026-12-07-autocast-toggle` S7, S8, D-5 | Which morph applies the buff: the back morph `MorphBackToGateway` (**verify** V-6 for the line) |

**Per-weapon release slop (B-6)**

| # | Source | What it says |
|---|---|---|
| S1 | `core` WeaponData:13 (`CWeapon default="1"`) | **`RangeSlop 1`** for every weapon that does not set its own |
| S2 | Census of the eight `WeaponData.xml` layers (planning) | Set values: `GlaiveWurm` 2, `PrismaticBeam` 2, `VoidRaySwarm` / `…Enhanced` / `…Dummy` 2 (`void`), **`KaiserBlades` 1.25** (`voidmulti`), `ThermalLances` 0, `ThermalLanceAir` 0, `LongboltMissile` 0, `ImpalerTentacle` 0, `AcidSpew` 0, `PhotonCannon` 0, **`LiberatorAGWeapon` 0** (`voidmulti`, `balancemulti`), `Oracle` 0, `RepulsorCannon` 0, `MothershipBeam` 4, `MothershipCoreWeapon` 0, `RenegadeLongboltMissile` 0 and display dummies. Parents (`parent=`) pass a value on; the census resolves chains (V-7) |
| S3 | `crates/sim_core/src/combat.rs` `RELEASE_RANGE_SLOP` | `SimScalar::HALF`, read by `release_swing` (`in_engagement_band(…, RELEASE_RANGE_SLOP)`) and by `sim_fixtures::trace` (`in_band`, `within_band`). Its comment ("StarCraft II gives its weapons the same half-cell `RangeSlop`") is wrong against S1 |
| S4 | Plan `2026-11-05-sc2-deviation-fixes` row B-6 and Amendment 14 | The constant was left open as "a rule with a matrix-wide measurement, not part of the data groups" |

No source read states the following, so each goes to Q0218 (U-45 to U-51): which weapon checks read `RangeSlop`; when a
re-executable channel re-casts, and through which checks; the disabler's period; whether an order given to a braking
unit replaces its held switch; whether a burrowed caster's unburrow ends its channel; what happens to the Fighter Mode
`Mover` and `Collide` deltas, which have no modelled section; and how a re-cast that is out of range behaves.

### 2.2 The rules that follow

1. **B-316.** A catalog surface that no row authors and whose field no system reads is removed, not completed. The
   cloaks the game has are already modelled by transient modes (K1).
2. **B-68.** Smart Servos subtracts 1.34 / 1.333 Normal s from the two `Stats` sections (2.34 → 1.0 and 2.333 →
   1.0, so 41.79 → 17.857 and 41.66 → 17.857, which round to **18** and **18**: −24 ticks each). It also subtracts
   0.533 from the `AssaultMode` `Mover` delay (→ 0) and 0.2 from its duration (→ 1.0 s). The landing glide then runs
   from **0** to **17.857** ticks (deltas −9.518 and −13.089). Random maxima are unchanged (V1's commented lines).
3. **B-320.** The presented nominal length is the fixed part of the channel actually drawn: the authored value plus
   the deltas of the owner's completed researches.
4. **B-69.** The burrowed Infestor casts Neural Parasite and only Neural Parasite (I1's card). Its channel follows
   the existing rules: a non-queued unburrow is an order and ends the channel (control-spells V-1; U-50).
5. **B-324.** A re-executable ability whose channel finishes by itself is cast again on the same target as soon as
   possible, unless the unit has been ordered otherwise (R3). Our "ordered otherwise" is an order queued behind it,
   or any non-queued order (which already ended the channel with `Ordered`).
6. **B-325.** `InfestorNeuralParasite` reads by B-52's sign rule (T2). Phase 0 starts at rest, accelerates at
   20 × 0.003136 = **0.06272** per tick² to **0.672** (12 × 0.056) and ends once **4.5** (the midpoint of `4,5`) has
   been flown from the launch. Phase 1 accelerates at 0.06272 to **2.24** (40 × 0.056) until impact. The current row
   text ("its last 4.5 from the target") reads the sign the wrong way; WP0 restates it.
7. **B-362.** A morph without `WaitUntilStopped 0` waits for its unit to stop before its channel starts (W1). Braking
   uses the deceleration of the stance being left, with no goal, under the existing movement step.
8. **B-307.** For 36 ticks after a back morph completes, the Gateway's morph autocast is held off. A switch to `on`
   in that window is turned off again (G2, G3); after it, the switch is the player's.
9. **B-6.** Each weapon has its own `RangeSlop`, 1 unless the data set another value (S1, S2). Our release check
   reads it where it reads the constant today (U-45).

### 2.3 Verify items (settled by WP0 before any code)

| # | Item | How settled |
|---|---|---|
| V-1 | No catalog row, fixture or scenario authors `CloakToggle`. The only readers are code and tests (K1, K2) | `git grep` over `assets/`, `crates/*/tests/`, `crates/sim_fixtures/` |
| V-2 | The burrowed Infestor's `Only` list takes ability names, and adding `"Neural Parasite"` lets admission, the card and the AI's cast path see it with no code change | Read `catalog/modes.rs` and `battle_hud/card.rs`; one behaviour test |
| V-3 | Which of our abilities stand for a `ReExecutable` 5.0.14 ability (R2): Graviton Beam certainly; the Repair or heal of the SCV, MULE and Medivac analogues only if they are cast abilities with a channel (if they are weapons or autocasts, they are out of D-5's reach and are recorded) | Census of `units.ron` abilities against R2 |
| V-4 | The weapon missile's phase stepping (`MissilePhase`, `PhaseEnd`) is one function that `effects/step.rs` can call for a spell missile without copying combat code | Read `combat/missiles*.rs`; else stop S-A5 |
| V-5 | Census of every `LaunchMissile` in `ability_effects.ron` against its 5.0.14 mover: Fungal Growth matches (T4); any other mismatch is registered as a new row (B-364 onward), not fixed here | Script in `~/scratch/plan-batch2-build/` |
| V-6 | The 5.0.14 line where the back morph applies `UpgradeToWarpGateAutoCastDisabler` (G4) | Read `balancemulti`/`voidmulti` AbilData `MorphBackToGateway` and its effects |
| V-7 | The full `RangeSlop` census of every weapon row, with parent chains resolved, mapping each of our 59 weapon specs (53 unit, 6 structure) to its 5.0.14 weapon | Script; the table goes to the evidence file and to the catalog comments |
| V-8 | Where a switch is committed (`try_cast_as` → `commit_cast` → `commit_switch`) is the order phase, so a held switch can wait at the queue's front with no new state. If the commit happens at command admission, the held state needs a field and the schema step carries it | Read `world/abilities.rs`, `world/orders*.rs` |
| V-9 | `mode_channel_timing` is callable from `presentation.rs` with the owner's completed upgrades (B-320) | Read |

---

## 3. Diagnosis (on `gaps-build` `ff865380`, read from the code)

- **B-316.** `AbilityEffectSpec::CloakToggle { energy_cost_per_second, is_burrow }` (`sim_types/src/commands.rs`)
  has readers in `world/abilities.rs` (`toggle_cloak`), `entity.rs` (burrowed concealment), `world/presentation.rs`,
  `published_actions.rs`, `world/commands.rs` and validation (`PermanentCloakWithCloakToggle`). It also appears in
  about eight test helpers. No data uses it.
- **B-68.** `ModifyModeTiming` (`sim_types/src/upgrades.rs`) re-times `cast_ticks`, `leave_cast_ticks` and the two
  random maxima. It cannot reach the `landing` glide's `glide_from_ticks` and `glide_until_ticks`. `smart_servos`
  carries only the Thor effect.
- **B-320.** `presentation.rs` publishes the authored `cast_ticks` / `leave_cast_ticks` as `nominal_ticks`, while
  `commit_switch` draws the channel from `mode_channel_timing(spec, leaving, timings, completed)`.
- **B-69.** The `burrowed` mode of `mycelium_shaman` has `abilities: Only([])`.
- **B-324.** `world/channels.rs` ends a channel with `ChannelEnd::Finished` and the order completes. No
  `re_executable` field exists.
- **B-325.** `LaunchMissileDef { speed, … }`; `step_effect_missiles` calls `missile_step(position, aim, radius,
  speed)` with the constant. `ActiveMissile` has no speed, path or phase.
- **B-362.** `start_mode_switch` zeroes `velocity` for every non-gliding channel on the commit tick.
- **B-307.** `note_auto_morph` reads the `AutocastSource::Morph` bit of `Entity::autocast`. A finished back morph
  clears the bit, and `admit_autocast_command` sets it again at once.
- **B-6.** `RELEASE_RANGE_SLOP` is `SimScalar::HALF` for every weapon (S3).

---

## 4. Design decisions

### D-1. Remove `CloakToggle` (B-316)

- Delete the variant, `toggle_cloak`, its arms in `entity.rs`, `presentation.rs`, `published_actions.rs`,
  `world/commands.rs` and `derivation.rs`, the catalog DTO field, and the error `PermanentCloakWithCloakToggle`
  together with its test. A permanently cloaked row still may not author a cloaked mode (the remaining half of that
  validation stays).
- Test helpers that built a `CloakToggle` to stand for "some toggle" use a `SwitchMode` or a transient mode.
- **Alternative rejected:** implement the drain. No row needs it, the transient cloak modes already drain, and a
  second cloak mechanism would be a dead path that tests alone exercise.

### D-2. `ModifyModeTiming` reaches the landing glide (B-68)

```rust
/// Change of the landing glide's start (`Mover` section `Delay`), in ticks; the mode must
/// author a `landing`. Fixed point, read exactly.
#[serde(default)]
glide_from_ticks_delta: SimScalar,
/// Change of the landing glide's end (`Mover` `Delay` + `Duration`), in ticks.
#[serde(default)]
glide_until_ticks_delta: SimScalar,
```

- They are read where `landing.rs` reads the glide bounds, through the same `mode_timings` lookup as the channel
  deltas (one helper, `researched_landing(spec, timings, completed)`).
- Validation: a non-zero glide delta needs the mode to have a `landing`, the adjusted start must stay ≥ 0, and the
  adjusted end must stay > start and ≤ the adjusted entering channel.
- Data (rule 2): `smart_servos` gains `ModifyModeTiming(target_slug: "vector_interceptor", mode_name:
  "assault_mode", cast_ticks_delta: -24, leave_cast_ticks_delta: -24, glide_from_ticks_delta: -9.518,
  glide_until_ticks_delta: -13.089)`, with V1's lines cited in a comment.
- The Fighter Mode `Mover` (−0.6 delay, +0.15 duration), `Collide` (−1.5) and both `Actor` lines have no modelled
  section (take-off has no glide; collision switches at the `Stats` end, B-331). They change nothing here and are
  recorded in the comment (U-49).

### D-3. Nominal length from the researched timing (B-320)

`ModeTransitionView::nominal_ticks` = `mode_channel_timing(spec, leaving, timings, completed).fixed` for the unit's
owner. No new state: it is a function of the catalog and the owner's completed upgrades. The client's
`flipbook_clock::morph_lanes` and `effects::stance::channel_progress` already scale by it.

### D-4. Neural Parasite while burrowed (B-69)

- Data: `mycelium_shaman` `burrowed` `abilities: Only(["Neural Parasite"])`, cited to I1.
- Rules that follow, each tested (P-6): a burrowed Infestor casts at range as unburrowed; a non-queued Unburrow ends
  the channel (`Ordered`; U-50 default); a queued Unburrow waits for the channel's end; Fungal Growth and Microbial
  Shroud stay refused while burrowed.
- The burrowed caster is concealed. Casting shows nothing extra: `NeuralParasiteLaunchMissile` keeps its
  `visibility` default (snapshot). No change.

### D-5. Re-execution (B-324)

- `AbilitySpec::re_executable: bool` (`#[serde(default)]` false), catalog data.
- In the channel-end pass, when the end is `Finished`, the ability is `re_executable`, the caster's queue holds no
  order behind the cast, and the target still exists, the cast order is **kept at the front** and re-admitted on the
  next tick through `try_cast_as` with the same target. That admission applies every check: energy, cooldown, the
  target filter, visibility, range (with the ordinary approach, U-51), and the caster's state.
- A refused re-cast ends the order as an ordinary refusal does for an order already in progress (no receipt,
  nothing paid). Any other `ChannelEnd` (cancel, order, caster or target death, out of reach or sight, stun) ends it
  as today.
- No new state: the kept order is the existing hashed queue entry.
- Data: `re_executable: true` on Graviton Beam (R1), and on any ability V-3 confirms.

### D-6. Wait to stop before a mode channel (B-362)

- In the order phase, a `SwitchMode` order that admission passes, that is not transient and does not glide
  (`glides_to_rest`), whose unit's speed exceeds its current stance's deceleration, is **held**. The unit gets no
  goal, and the existing movement step brakes it by that deceleration (the same goal-less braking as the gliding
  channel of gaps D-6).
- On the first tick its velocity is zero, `commit_switch` runs as today: random delay drawn, channel begun, all at
  that tick. The rng draw moves to the commit tick, so the draw order stays the queue order.
- A non-queued order given while held replaces the held switch, since nothing has started (U-47 default). A queued
  order waits. A Stop ends it.
- No new state if V-8 holds. Otherwise the held state is one field, and it joins the schema step of WP6.
- Every other waiting row brakes in one tick (W3), so for them the commit tick is unchanged: S-A1 checks this.

### D-7. The Warp Gate disabler (B-307)

```rust
/// Ticks for which the morphed unit's automatic morph is held off once this morph completes
/// (5.0.14 `UpgradeToWarpGateAutoCastDisabler` `Duration`); `None` holds nothing.
#[serde(default)]
disables_autocast_ticks: Option<u16>,
```

- On `MorphSpec` (the back morph of `phase_gate_dome`; V-6). When the morph completes, the new unit's hashed
  `Entity::autocast_block_ticks: u16` is set to it.
- Upkeep decrements it. While it is > 0: (a) `note_auto_morph` does not act on the archetype's `AutocastSource::Morph`
  bits (G2), and (b) those bits are cleared at the end of each tick's command phase (G3, U-48 default: every tick).
  A player's `SetAutocast on` is therefore accepted, as 5.0.14 accepts the button, and it is off again by the time
  upkeep reads it.
- Data: `disables_autocast_ticks: Some(36)` (2 × 17.857 = 35.71 → 36) on the Warp Gate analogue's back morph to the
  Gateway analogue.

### D-8. Spell missile movers (B-325)

- `LaunchMissileDef` gains `phases: Option<Vec<MissilePhase>>`. Validation: exactly one of `speed` and `phases` is
  meaningful. When `phases` is set, `speed` is omitted (the field becomes `Option<SimScalar>`). The phases are
  validated by the weapon missile's rules (non-empty, last phase without an end, no `throw` on a unit-target spell
  missile in this batch).
- `ActiveMissile` gains `speed: SimScalar`, `flown: SimScalar` and `phase: u8` (all zero for a constant-speed
  missile, which keeps its current step exactly, so Fungal Growth does not move).
- `step_effect_missiles` steps a phased missile by the weapon missile's phase function (V-4): speed, phase change at
  `Flown`/`Remaining`, and the impact test unchanged.
- Data (rule 6): `neural_parasite` `phases: Some([(speed: None, acceleration: 0.06272, max_speed: 0.672, ends:
  Some(Flown(4.5))), (speed: None, acceleration: 0.06272, max_speed: 2.24, ends: None)])`.
- Presentation: the tether reads the missile's position as today. Nothing is added.

### D-9. Per-weapon release slop (B-6)

- `WeaponSpec::range_slop: SimScalar` (**required** in the DTO, so every row states it; ≥ 0, validated).
  `RELEASE_RANGE_SLOP` is removed. `release_swing` and `sim_fixtures::trace` read the weapon's value.
- Data: every weapon row from the V-7 census, each cited (most are 1; the Mutalisk analogue 2, the Ultralisk analogue
  1.25, the Colossus analogue 0, the Missile Turret analogue 0, the Spine Crawler analogue 0, the Photon Cannon
  analogue 0, the Liberator analogue's Defender weapon 0, the Void Ray analogue 2, as the census confirms).
- U-45 default: only the release check reads it. Acquisition, chase and the engagement band of approach keep their
  own rules, as today. A broader reading would be a later plan.

### D-10. What does not change, and identity

- No movement, steering, pathing or contact code changes. D-6 uses the existing goal-less step (stop rule S-A3).
- No rule names a unit, mode, ability or weapon. Every behaviour reads a field: `re_executable`, `phases`,
  `disables_autocast_ticks`, `range_slop`, `ModifyModeTiming`'s glide deltas, `Only([...])`, `glides_to_rest`.
- Derived rows: the Coven twins of `mycelium_shaman` (its `Only` list), `nectar_worker` (D-6 follows from data)
  and every Swarm weapon (`range_slop`) carry the change through `faction_derivations.ron`. `derivation.rs` gains the
  new fields in its exhaustive destructuring.

### D-11. Presentation (client and player view)

- B-320 is the only presentation fix. The burrowed Infestor's card shows Neural Parasite and Cancel from data. The
  autocast button reads the switch, and the disabler shows as "off". No new button, look, clip, prompt or shader.

### D-12. Alternatives considered

| Alternative | Why not |
|---|---|
| Keep B-324, B-325 and B-307 as kept minor deviations | Each now has a data field and a rule that fits an existing mechanism (the queue, the weapon missile phases, the autocast mask). The owner's Q0216 answer prefers the closest-to-SC2 behaviour |
| Model `RangeSlop` at acquisition and approach too | No source states those readings (U-45). It would widen the battle-moving change beyond the one constant the row names |
| A per-unit "braking" flag for D-6 | Not needed if the order waits at the queue's front (V-8); fewer hashed fields |
| Put the disabler on the Gateway's archetype | 5.0.14 applies it from the back morph (G4); a field on the morph keeps it where the data have it |

---

## 5. What is published

- `ModeTransitionView::nominal_ticks` gives the researched fixed length (D-3). No other new published field:
  the card and autocast states are already published.

## 6. Determinism and checksum

- **Hashed additions:** `Entity::autocast_block_ticks` (`u16`, after `salvage_remaining_ticks`), and on each
  effect-world missile `speed`, `flown` (fixed point) and `phase` (`u8`), after `target`.
- **Schema 91 provisional** (90 is `gaps-build`'s). It renumbers at WP6 if another plan lands first.
- Every other change adds no state. Re-execution and the held switch use the existing queue entry (V-8), and the
  glide and channel deltas are catalog data read with the completed upgrades.
- **One re-record.** WP6 commits the fields unencoded first and runs the trace-identity probe over WP1–WP6 (every
  golden checkpoint and pin identical at schema 90). It then encodes them at 91. Goldens and pins are **not**
  re-recorded there. WP7 moves battles, and WP9 re-records once, after the matrix restatement. Between WP6 and WP9
  the golden tests are red by design, so the round that builds WP6–WP10 hands back only after WP10 (§11).

---

## 7. Acceptance: principled properties (fixed before implementation)

| # | Property | Test (file `crates/sim_core/tests/ability_mode_slop_gaps_tests.rs` unless named) |
|---|---|---|
| P-1 | Catalog loading refuses a row that authors `CloakToggle` (unknown variant). A permanently cloaked row with a cloaked mode is still refused | `catalog_validation_tests.rs` |
| P-2 | With Smart Servos completed, a Viking analogue's landing channel lasts 18 ticks plus its random extra; it glides from tick 0 to tick 17.857 and stands on the site at the end. Without the research: 42 and 9.518–30.946, unchanged. Take-off lasts 18 / 42 | `smart_servos_viking` |
| P-3 | Validation refuses a glide delta on a mode without `landing`, a start below 0, and an end beyond the adjusted channel | `catalog_validation_tests.rs` |
| P-4 | `nominal_ticks` of a Lurker analogue burrowing with Adaptive Talons is the re-timed fixed length (21), not 33; of a Viking with Smart Servos, 18 | `player_view_tests.rs` |
| P-5 | (Client) The stance clip's progress at a re-timed channel's half-way tick is 0.5 ± one frame | `client/tests/stance_clock_tests.rs` |
| P-6 | A burrowed Infestor analogue casts Neural Parasite on a Zergling analogue in range and holds it. A non-queued Unburrow ends the channel at once; a queued one waits; Fungal Growth and Microbial Shroud are refused while burrowed | `burrowed_neural_parasite` |
| P-7 | Graviton Beam on a Marine analogue: when the channel finishes, the Phoenix analogue re-casts on the same target the next tick and pays 50 energy. With less than 50 energy, or a queued Move, or after `CancelChannel`, it does not. With the target out of range, it approaches and casts (U-51) | `graviton_re_executes` |
| P-8 | Neural Parasite's tentacle: launched at rest, speed after n ticks is `min(0.06272 n, 0.672)` until 4.5 is flown, then rises by 0.06272 per tick to 2.24; it hits a still target 9 away on the tick the phase law predicts (an exact tick count fixed in the test from the law, not measured) | `tentacle_two_phases` |
| P-9 | Fungal Growth's missile flies exactly as before (identical positions every tick) | `fungal_missile_unchanged` |
| P-10 | A Drone analogue at full speed ordered to burrow brakes for `ceil(0.1575 / 0.0078)` ticks with no goal, then channels; its burrow ends that many ticks later than a still Drone's. A Siege Tank analogue's siege starts on the order's tick as before | `drone_waits_to_stop` |
| P-11 | A non-queued Move to a braking Drone replaces the held burrow (no channel starts); a queued Move waits for the burrow | `drone_held_switch_replaced` |
| P-12 | After a Warp Gate analogue morphs back, the Gateway analogue does not morph by itself for 36 ticks even with research done; a `SetAutocast on` in the window is accepted and is off at the window's end; one after it holds and the Gateway morphs | `warp_gate_disabler` |
| P-13 | Every weapon row states `range_slop`, and its value equals the V-7 census | `runtime_catalog_tests.rs` |
| P-14 | A Mutalisk analogue's swing at a target 1.9 beyond range at the release discharges (slop 2), a Colossus analogue's at 0.01 beyond does not (slop 0), and a Marine analogue's at 0.9 does (slop 1, where 0.5 refused it) | `release_slop_per_weapon` |
| P-15 | The trace's band (`sim_fixtures::trace`) agrees with `release_swing` for every weapon | `sim_fixtures` unit test |
| P-16 | The checksum encodes `autocast_block_ticks` and the missile flight state; schema 91; the probe at WP6 shows every golden checkpoint and pin identical at 90 | `checksum_state_tests.rs`; evidence |
| P-17 | The Coven twins carry the Infestor's `Only` list and every Swarm weapon's `range_slop`, and their Drone waits to stop | `faction_derivation_tests.rs` |
| P-18 | Determinism: the four builds and the movement-order rotations give identical results for the P-2, P-6–P-12 and P-14 worlds | determinism jobs |

---

## 8. Worlds that move (predicted)

WP0 counts the events each battle-moving change touches on every pinned world (goldens, the matrix at its seeds of
record, the movement harness's development range, the showcase scenarios): (a) a completed Smart Servos; (b) a
Neural Parasite or Graviton Beam cast; (c) a `SwitchMode` admitted with speed above the stance's deceleration; (d)
a back morph completed; (e) a swing whose release distance lies in `(band + 0.5, band + range_slop]` or
`(band + range_slop, band + 0.5]` (it would change outcome).

- WP1–WP5: events (a)–(d) are expected to be zero (no scenario researches, casts these spells, burrows a Drone or
  morphs back), so **no pinned world moves** (S-A1). B-316 and B-320 change no simulation state.
- WP6: checksums change by the schema only (trace-identity probe).
- WP7: worlds with (e) events move. The Ultralisk analogue (1.25), the Mutalisk analogue (2) and every default
  weapon (1 against 0.5) cancel fewer swings at fleeing targets, while the Colossus, Liberator Defender and static
  defence analogues (0) cancel more. Matrix-wide movement is expected. Each moved matrix battle is restated with a
  trace (Q0190 (a)); a winner change is allowed; a unit that stalls instead of engaging is a bug (S-A4).

---

## 9. Stop rules (fixed in advance)

| # | Stop when | Then |
|---|---|---|
| S-A1 | Any golden checkpoint, pin or matrix battle differs after WP1–WP5 | Stop; report the first differing tick and entity with a trace. The plan predicts none |
| S-A2 | The trace-identity probe at WP6 differs at schema 90 | Stop; a field is read before it is hashed |
| S-A3 | D-6 needs a change in `movement/**` or steering beyond the existing goal-less step | Stop; amend D-6 |
| S-A4 | After WP7 a unit stands while able to fight, or a swing cancels at a target inside its range | Stop; that is broken behaviour, not a matchup shift |
| S-A5 | The spell missile cannot reuse the weapon missile's phase function without copying combat code (V-4) | Stop; amend D-8 |
| S-A6 | A media, prompt or showcase check requires a clip or look | Stop and escalate (charter §1.2); author no stand-in |
| S-A7 | Any production code names a unit, mode, ability or weapon to decide a rule (C5) | Stop; read the spec |
| S-A8 | A determinism difference between the four builds or the rotations, a throughput row below 25 ticks/s, or callgrind `64x64, 400` above +2 % Ir per tick against the base | Stop; report the row |
| S-A9 | A verify item (§2.3) or a source read during the build contradicts §2.2 or a Q0218 default | Stop before the affected WP; the orchestrator amends |

---

## 10. Client consequences

B-320's clock (D-3) and P-5. The burrowed card and the autocast button read data. The skirmish AI is not taught to
re-cast, research Smart Servos or cast from burrow (F-A2). No asset, flipbook, shader or media changes.

---

## 11. Work packages (commit order)

Base: `origin/main` once `gaps-build` has landed (else `gaps-build`, stated in the hand-back). Each implementation
round hands back after `git merge origin/main`, `cargo gate quick` and its targeted tests. A verifier runs
`cargo gate package` once, on the final tree (Q0061, owner 2026-12-12). Builds use
`CARGO_TARGET_DIR=/home/spacescuffle/cargo-target/<worktree>`, and any workspace `cargo test` runs under
`flock -o ~/scratch/gate.lock`.

**Rounds.** Round A (one agent, branch `batch2-build`) builds WP0–WP5. They are latent, and goldens and pins must stay
identical (S-A1). Round B (one agent, the same branch) builds WP6–WP10 in order and hands back only after WP10,
because the golden tests are red between WP6 and WP9 by design (§6). Then one package gate.

### WP0: records, verify items and counters (XS; docs and scratch)
Settle V-1 to V-9 into `docs/evidence/2026-12-13-sc2-ability-mode-and-slop-gaps.md` §1, with the V-5 and V-7 census
tables. Restate B-325 (rule 6). Point every row of this plan at it in `DESIGN.md` §4. Register any V-3 or V-5 finding
as B-364 onward. Run the §8 counters on the base (a release build, scratch only) and record them.

### WP1: remove `CloakToggle` (S; `sim_types`, `sim_core`, tests)
D-1. Close B-316. P-1.

### WP2: Smart Servos' Viking part and the nominal length (S; `sim_types`, `sim_core`, data, `client` if P-5 needs it)
D-2, D-3. Close B-320 and B-68's Viking part (B-68 keeps its Hellbat clause only). P-2–P-5.

### WP3: Neural Parasite while burrowed and re-execution (S; data, `sim_types`, `sim_core`)
D-4, D-5. Narrow B-69 to the Archon merge and close B-324. P-6, P-7.

### WP4: the Drone waits to stop (S; `sim_core`)
D-6. Close B-362. P-10, P-11. If V-8 needs a field, it is added unencoded here and encoded in WP6.

### WP5: the Warp Gate disabler, unencoded (S; `sim_types`, `sim_core`, data)
D-7, with the field added but not yet encoded. P-12.

### WP6: spell missile movers and the schema (M; `sim_types`, `sim_core`, data)
D-8, then the trace-identity probe at 90 (S-A2), then encode WP5's and WP6's fields at **91**. Close B-307 and B-325.
P-8, P-9, P-16.

### WP7: per-weapon release slop (M; `sim_types`, `sim_core`, `sim_fixtures`, data)
D-9 with the V-7 values. P-13–P-15. Run the matrix at its seeds of record and the §8 (e) counter; record every moved
battle.

### WP8: client (XS; `client`)
P-5 if WP2 did not cover it. Card checks for the burrowed Infestor.

### WP9: the one re-record and the restatement (S; fixtures, evidence)
Re-record goldens and pins once. Restate each moved matrix battle with a trace (Q0190 (a)). Close B-6.

### WP10: bookkeeping (XS; docs)
`DESIGN.md` §4 rows fixed or narrowed, `## As built`, README row status and evidence link.

---

## 12. File ownership

| WP | Files |
|---|---|
| WP0 | `docs/evidence/2026-12-13-sc2-ability-mode-and-slop-gaps.md` (new), `DESIGN.md` §4 |
| WP1 | `crates/sim_types/src/commands.rs`, `crates/sim_core/src/{catalog.rs,catalog/derivation.rs,catalog/validation.rs,catalog/spells.rs,entity.rs,published_actions.rs,world/abilities.rs,world/commands.rs,world/presentation.rs}`, test helpers that built a `CloakToggle` |
| WP2 | `crates/sim_types/src/upgrades.rs`, `crates/sim_core/src/{upgrades.rs,world/landing.rs,world/abilities.rs,world/presentation.rs,catalog/validation.rs}`, `assets/catalog/upgrades.ron`, `crates/client/src/**/flipbook_clock*` only if needed |
| WP3 | `assets/catalog/units.ron` (`mycelium_shaman`, `flying_saucer`'s Graviton Beam), `crates/sim_types/src/commands.rs` (`AbilitySpec`), `crates/sim_core/src/world/channels.rs` |
| WP4 | `crates/sim_core/src/world/{abilities.rs,mode_switch.rs,orders*.rs}` |
| WP5 | `crates/sim_types/src/` (`MorphSpec`), `crates/sim_core/src/{entity.rs,world/autocast.rs,production/morph*.rs}`, `assets/catalog/structures.ron` (the back morph) |
| WP6 | `crates/sim_types/src/effects.rs`, `crates/sim_core/src/effects/{state.rs,step.rs}`, `crates/sim_core/src/checksum*`, `assets/catalog/ability_effects.ron` |
| WP7 | `crates/sim_types/src/weapon.rs`, `crates/sim_core/src/{combat.rs,catalog.rs,catalog/validation.rs,catalog/derivation.rs}`, `crates/sim_fixtures/src/trace/mod.rs`, `assets/catalog/units.ron`, `assets/catalog/structures.ron` (weapons) |
| WP8 | `crates/client/**` (tests) |
| WP9 | golden and pin fixtures, the evidence file |
| WP10 | `DESIGN.md`, `docs/plans/README.md`, this plan |

---

## 13. Owner questions (filed)

[Q0218](../questions/open/0218-ability-mode-slop-engine-details.md), engine details **U-45 to U-51**. Blocking: no.
Each default is one rule with its own test, chosen as the closest reading of 5.0.14 (the owner's Q0216 answer):

- U-45: `RangeSlop` is read only at the release check (D-9).
- U-46: a re-executable channel re-casts only after it finishes by itself and with no order queued behind it (D-5).
- U-47: an order given to a unit braking before a mode switch replaces the held switch if not queued (D-6).
- U-48: the disabler's `PeriodicEffect` acts every tick (the switch is held off for all 36 ticks) (D-7).
- U-49: Smart Servos' Fighter Mode `Mover`, `Collide` and `Actor` deltas change nothing while those sections are not
  modelled (D-2; B-331).
- U-50: a non-queued Unburrow ends a burrowed Infestor's Neural Parasite channel; a queued one waits (D-4).
- U-51: a re-cast whose target is out of range approaches it as a new cast does (D-5).

---

## 14. Out of scope and decisions recorded (Q0002)

**Rows surveyed and left out** (every open row of `DESIGN.md` §4 on `gaps-build` `ff865380` not closed by this plan):

| Row(s) | Subject | Reason left out |
|---|---|---|
| B-310, B-318, B-359 | Horizon crowd stages | Deferred behind the Horizon work by their plans (brief) |
| B-13, B-265, B-272, B-273, B-275, B-294, B-300, B-311, B-312, B-313, B-328 | Horizon crowd behaviour (call for help, doorway shadows, enemy press, corner bumps, rocking, battle-26/27 shares, rollback re-closure) | Each row says it waits on the Horizon plan's stages or amendments |
| B-241, B-242, B-264 | Waypoint legs and wall riding (Horizon / `Solver`) | Owned by plans `2026-11-29-wall-clearance` and `2026-12-03-movement-work-on-solver`; Horizon-dependent |
| B-103, B-144, B-152, B-188, B-189, B-190, B-191 | Crowd oscillation, give-ups, overlap (contact solver) | Movement pipeline targets (T1, T4, T7) without 5.0.14 data; owned by the crowd and contact-solver plans |
| B-154, B-258, B-267, B-286 | TA* visit cap, partial-knowledge funnel clamp, route check under partial knowledge | Navigation algorithms with no 5.0.14 data; each needs its own derivation (B-286 has its own Proposed plan, `2026-12-03-tastar-legal-retry-cap`) |
| B-49, B-50, B-92 | Separation radius, melee packing, `LateralAcceleration` | Movement engine (deviation-fixes WP16); need a movement plan and Horizon's settled pipeline |
| B-5, B-89, B-96, B-315, B-339, B-351 | Backswing hold, Liberator turret, orders behind an anchoring switch, `TestCliff`, cloaked warp-in, `PeonDisableCollision` | Unsourced research items: the data do not state the behaviour |
| B-223 | Battlecruiser `FollowRangeSlop` | Verified (`core` AbilData:1371–1377 sets 1 on `move` only; `BattlecruiserMove` sets none), but the roster has no Battlecruiser analogue, so nothing can differ |
| B-352 | Ramp sides for cliff walkers | Deferred under Q0208 U-33's default |
| B-153, B-274 | Fogged removed node routes; surround give-ups | Kept by the owner (Q0188 (b); the 2026-11-29 rule) |
| B-331, B-332, B-342 | Staged morph sections (Viking, burrow), the Liberator zone's sampling | Recorded minor deviations whose fixes need per-unit section timers (few ticks each); a later "morph sections" plan can take them together |
| B-281 | Larva conjoined selection | Client selection model, out of the simulation's scope (morphs plan D-15) |
| B-69 (Archon clause) | The Archon merge | Needs an Archon analogue (cloak/Thor plan F-3) |
| B-68 (Hellbat clause) | Smart Servos on the Hellbat | No Hellbat analogue |
| B-235, B-261, B-317, B-327, B-345 | Escort drawing, matte branch, teleport and Lunge looks, channel clips, burrowed clips | Wait on media or looks (Q0144, the matte plan, Q0182/Q0198); charter §1.2 |
| B-117, B-118, B-127, B-130 | Gate lane flakes | Test infrastructure; open until a second occurrence (tiered-gates blueprint §3.5) |
| B-63a | Creep | Fixed in the simulation; open only for the Swarm media (Q0173) |
| B-293 | Corner rocking | Not reproduced on `main` (Horizon Amendment 22) |

**Decisions.**
- F-A1: `InfestorEnsnare` and `AmorphousArmorcloud` on the burrowed Infestor's `AbilArray` have no card button and
  are not added (I1, I2).
- F-A2: the skirmish AI is not taught any new behaviour.
- F-A3: `RangeSlop` at acquisition and approach (U-45 (b)) is left for a later plan if the owner chooses it.
- F-A4: spell missiles other than the tentacle keep their constant speed unless V-5 finds a mismatch, which is
  registered, not fixed.

---

## 15. Bug rows

No new row is registered by this plan. B-325 is restated at WP0 (rule 6). **B-364 to B-366 are reserved** for
findings during the build (V-3, V-5); B-363 is the gaps plan's reservation.

## 16. Risks

| Risk | Mitigation |
|---|---|
| B-6 moves many matrix battles at once | It is the last WP, with one restatement and one re-record; S-A4 separates broken behaviour from matchup shifts |
| The V-7 census mis-maps a weapon | Each row cites its weapon id and line; P-13 pins the table |
| Re-execution loops a cast forever | Energy is paid on every re-cast; P-7 checks the stop with too little energy |
| The held switch changes the rng draw order | The draw moves to the commit tick in queue order; P-18 rotations |
| Removing `CloakToggle` breaks a test fixture that stood for a toggle | WP1 replaces each with a `SwitchMode`; P-1 |

## 17. Numbers (verified on `origin/main` `b9aa96bc`, `gaps-build` `ff865380` and every local branch, 2026-12-13)

- Checksum schema **91** provisional (`main` at 89; `gaps-build` 90).
- Bugs: none registered; **B-364 to B-366 reserved** (B-362 is `gaps-build`'s, B-363 its reservation).
- Question: **Q0218**; engine details **U-45 to U-51** (Q0217 is `gaps-build`'s and uses no U-number; U-44 is the
  last taken).
- No new `UnitOrder` tag.
- Scratch: `~/scratch/plan-batch2/` (planning), `~/scratch/batch2-build/` (build records).

---

## As built (implementation agent, round A, 2026-12-13; before merge)

Branch `batch2-build`, from `gaps-build` `01d123c3` (schema 90; `gaps-build` had not landed, so the base rule's
fallback applies) with this plan (`plan-batch2` `a91116b5`) and `origin/main` `b9aa96bc` merged. WP0–WP5, latent:
every golden checkpoint, the matrix at its seeds of record, the scenarios and the lockstep runs are unchanged at schema 90 (release; S-A1 did not fire, evidence §3). **Stop rule S-A9 fired for B-324 (WP3's re-execution)**; everything else of WP0–WP5 is built as planned,
with the decisions below. Evidence: [`2026-12-13-sc2-ability-mode-and-slop-gaps`](../evidence/2026-12-13-sc2-ability-mode-and-slop-gaps.md).

| WP | Commit | As built |
|---|---|---|
| WP0 | `b940dfad` | V-1 to V-9 settled (evidence §1); V-5 finds no missile mismatch beyond B-325 (restated in `DESIGN.md` §4), V-7's census maps the 59 weapon specs (13 not 1, §1.1), V-8 needs no held-switch field. The §8 counters (a)–(d) were read from the pinned worlds' commands rather than an instrumented build (§1.2): zero each. Every row points at this plan |
| WP1 | `3adc1c9d` | D-1 as planned. P-1 is in `ability_mode_slop_gaps_tests.rs` (there is no `catalog_validation_tests.rs`); the transport unit test that used the variant as "some instant ability" casts a harmless `Overclock` instead. B-316 fixed |
| WP2 | `0e3ec2f9` | D-2, D-3. `researched_landing` and `researched_channel_ticks` (`world/abilities.rs`) read through `StanceResearch::mode_timing`; `landing.rs` times the glide and the channel by them; `presentation::stance` takes the research. The validation is its own module, `catalog/landing_retiming.rs`, exact over every completed set (each bound is linear in the set) and against **both** channels, since the landing reads its window in either direction. The deltas name the mode's f32-read bounds exactly (start exactly 0, end exactly 17.857). P-2, P-3 in `ability_mode_slop_gaps_tests.rs`; P-4 there too, reading the render snapshot's `nominal_ticks` (the player view carries the same record). P-5 (client) is WP8's. B-320 fixed; B-68 keeps its Hellbat clause |
| WP3 | `00fa4f33`, `9df77d88` | D-4 as planned, plus one line of switch admission (evidence §1.3, V-2 addendum): `switch_order_admission` now takes a switch from a unit holding a spell channel, as `order_switch` already expected, so a non-queued Unburrow ends Neural Parasite (U-50). `burrow_research_tests` P-17 now reads the burrowed stance's list from data. P-6, P-17 (twin). **D-5 not built: S-A9** (below). B-69 narrowed to the Archon merge; B-364 registered |
| WP4 | `6ea2642f` | D-6 with no new state (V-8, evidence §2): `order_switch` keeps a non-transient, non-gliding switch at the queue's front when `casts_at_once` says the unit would not halt, and the movement phase's existing `WaitForRest` brakes it and casts on rest. No movement code changed. P-10, P-11, P-17 (twin). B-362 fixed |
| WP5 | `d66134d2` | D-7. `MorphSpec::disables_autocast_ticks`, validated (positive, structure morph, a target with a morph autocast); `Entity::autocast_block_ticks` set on completion and listed `unhashed` in the checksum's field list until WP6 encodes it; `autocast::hold_morph_autocasts` in the upkeep walk switches the morph autocasts off and counts down before the automatic morph is noted. P-12 is in `warp_in_tests.rs`, beside the shipped Gateway field it reuses. B-307 built, closed at WP6 |

**S-A9 (WP3, B-324).** Graviton Beam's persistent refuses a target under the lingering disable
(`NoGravitonBeamInProgress`, `require: without_statuses ["graviton_beam"]`), which outlasts the channel by 8.93
ticks, and cast admission does not read the persistent's validator. Built as D-5 says, the re-cast was admitted,
paid 50 energy, created nothing, finished at once and re-cast again (three payments in three ticks). The sources do
not say whether 5.0.14's re-execution waits for the validator or gives up. The re-execution code and data are not
in the branch. Proposed amendment (evidence §1.3): mirror the validator in Graviton Beam's `target_filter` (fixes
B-364), then (a) the re-cast is tried once and a refusal ends the order (so Graviton Beam never re-executes while
its linger lasts; default), or (b) the kept order waits while the only refusal is the lingering status. Proposed
owner question if the orchestrator prefers to ask: Q0219 with default (a).

**Decisions recorded (Q0002).**

| # | Decision | Why | Brought back by |
|---|---|---|---|
| R-A1 | `re_executable` would live on `ChannelSpec`, not `AbilitySpec` (when D-5 is amended and built) | Only a channelled ability has an end of its own (`ChannelEnd::Finished`) to re-cast after, so the flag cannot be set where it does nothing; `AbilitySpec` has about 70 struct literals in tests | The amendment of D-5 |
| R-A2 | The landing re-timing check bounds the glide by both channels | `landing.rs` reads the window against the channel of the direction it places, entering or leaving | — |
| R-A3 | P-1, P-3, P-4 are in the batch's test file; P-12 in `warp_in_tests.rs` | No `catalog_validation_tests.rs` exists; the snapshot carries `nominal_ticks` for both views; P-12 reuses the shipped Gateway field | — |
| R-A4 | The §8 counters (a)–(d) were taken from the pinned worlds' commands, not an instrumented build | Each event needs a command no pinned world gives (§1.2); S-A1's check is the golden, pin and matrix tests themselves | Round B, if a counter is wanted |

## Amendment 1 (orchestrator, 2026-12-14): Graviton Beam's re-cast (S-A9) and B-364

S-A9 fired in round A on B-324 (D-5, `re_executable`). Graviton Beam's effect refuses a target still under its lingering
disable (about 9 ticks after the channel ends), but cast admission does not check that status. Built as planned, the
re-cast was admitted every tick, paid 50 energy each time and lifted nothing; the builder took the re-cast out of round A
(As built, evidence §1.3). The same gap costs a player's own cast on such a target its 50 energy for nothing (B-364, found
by the round, present on `main`).

Decision:
- **B-364 joins the batch.** Graviton Beam's target filter gains the lingering-disable status, as Neural Parasite's filter
  already names its own status. Admission then refuses the cast before energy is paid; a test proves a cast on a lingering
  target is refused with its energy kept.
- **D-5, restated.** With that filter in place, `re_executable` re-casts once when the channel ends by itself (Q0218 U-46).
  If admission refuses the re-cast (the target is still lingering, out of reach beyond U-51's walk, or energy is short),
  the order is dropped, as any refused cast is. It does not wait for the linger to end. No 5.0.14 field states either
  way; this is the reading with no new state, and an owner who prefers the order to wait can ask for it (it would need a
  stored pending re-cast).
- **Order of work.** Both are built at the start of round B, before WP6's schema step; they add no hashed state. The round A
  rule (goldens and pins unchanged at schema 90) applies to them.

## As built (implementation agent, round B, 2026-12-14; before merge)

Branch `batch2-build`, on round A's head `59e44554` (`gaps-build` and `origin/main` merged; neither moved during the
round). Amendment 1, then WP6–WP10, in order. No stop rule fired: S-A2 (WP6's probe) and S-A4 (WP7) did not, and
nothing needed a clip, a movement change or a named identity. Evidence §4–§6.

| WP | Commit | As built |
|---|---|---|
| Amendment 1 | `0c940727` | B-364: Graviton Beam's `target_filter` gains `without_statuses: ["graviton_beam"]`. B-324: `ChannelSpec::re_executable` (R-A1), set on Graviton Beam. `SimWorld::re_execute` (`world/channels.rs`), called when `end_channel` records `Finished`, gives the same cast as the caster's one order when nothing waits behind the channel and admission's target, energy and readiness checks pass now; the movement phase then casts it as any cast (range by the approach, U-51) and drops it if refused. Goldens, matrix and scenarios unchanged at 90 (evidence §4). Also restates `catalog_reference_values_tests`' burrowed kept list for WP3's Infestor card (round A had not updated it) |
| WP6 | `7dd84749`, `176c6614` | D-8: `LaunchMissileDef { speed: Option, phases: Option }` (exactly one, `CatalogError::InvalidMissilePhases`); the spell catalog keeps the phased movers and the node a `MissileFlight` (`Constant` or `Phased(index)`); `ActiveMissile { speed, flown, phase }`; `effects/step.rs` `phased_tick` steps a phased missile by `missile_flight::{enter_due_phases, current_phase, MoverTick}` (made `pub(crate)`, no combat code copied, S-A5 did not fire). The probe at 90 was identical (S-A2 did not fire); `176c6614` encodes the disabler countdown and the flight state at **91**. P-8, P-9, P-16 |
| WP7 | `14658ff1` | D-9: `WeaponSpec::range_slop` (required in the DTO, validated at least 0), the 60 weapon rows from the V-7 census, `RELEASE_RANGE_SLOP` removed; `combat::release_swing` reads the weapon's value, `sim_fixtures::trace` reads it through `trace::Reach::Release`. P-13 (`runtime_catalog_tests.rs`), P-14, P-15 (`sim_fixtures` `trace` unit test). Battle 27 alone moves (evidence §5) |
| WP8 | `e757536c` | P-5 (`flipbook_clock.rs`: a re-timed channel's clip over the re-timed length). The card check found the burrowed Infestor analogue's card still offering Fungal Growth and Microbial Shroud: the player view's `CastStateView::unavailable` now also marks a cast the settled stance's `StanceAbilities::Only` list does not keep (`UnitArchetype::stance_admits_ability`), so the card shows Neural Parasite alone (`card.rs` test). Presentation only |
| WP9 | (this round's re-record commit) | The three goldens and every checksum pin re-recorded at schema 91 on the WP8 tree (evidence §6); battle 27's restatement in evidence §5 |
| WP10 | (this commit) | Bug rows B-6, B-307, B-324, B-325 and B-364 fixed in `DESIGN.md` §4; README row; this section |

**Decisions recorded (Q0002).**

| # | Decision | Why | Brought back by |
|---|---|---|---|
| R-B1 | P-7 and B-364's test are in `graviton_beam_tests.rs`, not the batch's file | They reuse that file's Phoenix analogue, lingering-disable constants and scratch channel | — |
| R-B2 | The re-cast is given only when admission's target, energy and readiness checks pass at the channel's end; range is left to the approach | A re-cast the target filter refuses is dropped at once rather than walked toward and then refused; U-51 keeps the walk for a target that is merely out of range | Amendment 1, if the owner wants a refused re-cast to wait |
| R-B3 | The re-cast lands in the tick the channel ends, not the next | The channel-end pass runs before the movement phase casts the front order, so the order is cast in the same tick; nothing waits a tick in 5.0.14's "as soon as possible" either | — |
| R-B4 | The phases live in the spell catalog (`SpellCatalog::mover`), the node holds a `MissileFlight` | `EffectNode` is `Copy` and read by value; a `Vec` cannot sit in it | — |
| R-B5 | A phased spell missile enters its due phases at the start of each tick (path left measured then), a weapon missile after each step | Same law; the start-of-tick check also covers the launch without a separate launch-time pass. The two differ only when a target moves between ticks across a `Remaining` end, which no spell missile authors | — |
| R-B6 | `range_slop` is hashed (schema 91, after `max_range`) | `WeaponSpec` is hashed whole wherever a weapon is (projectiles, pending shots), with no `unhashed` list; schema 86 did the same for `uneven_strike_intervals`. A third hashed addition beside §6's two, on the same step | — |
| R-B7 | P-16's encodings are unit tests in `checksum/encoding.rs` (`the_schema_is_91`, `an_entity_hashes_its_autocast_block`, `a_spell_missile_hashes_its_flight_state`); P-17's weapons are covered by `coven_catalog_tests.rs` (`each_derived_row_is_mechanically_its_twin` compares every derived weapon with its source's) | Where the existing per-field encoding pins and twin checks already live | — |
| R-B8 | The card fix of WP8 is in the player view, not the card | The card already reads `unavailable` for a spent or out-of-mode cast; the stance list is the same kind of fact and admission already reads it (`stance_admits_ability`) | — |

Round A's proposed Q0219 is withdrawn (Amendment 1 decided it; Q0219 is now the morph plan's).
