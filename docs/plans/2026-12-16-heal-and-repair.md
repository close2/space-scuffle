# Blueprint: heal and repair (B-382) — one healer capability for the Medivac's Heal and the SCV's Repair, with autocast

**Status:** Built on `heal-build` (2026-12-16; `## As built`); owner-free, Q0232 non-blocking, its defaults built. **Branch:** `plan-heal-repair` from
`origin/main` `a86c5f97`. **Bug:** closes [B-382](../../DESIGN.md) (registered by plan
[`2026-12-15-hellbat-archon-battlecruiser`](2026-12-15-hellbat-archon-battlecruiser.md) P-5, Q0224 (b)).
**Schema:** one step, 95 provisional. **Batch:** one build batch, one re-record, one package gate.

The roster has a Medivac analogue that only carries and a worker analogue that only harvests and builds. This plan
gives both their 5.0.14 support ability as data: one capability, `HealerSpec` (5.0.14 `CEffectCreateHealer`), that
restores a vital of an admitted target at a rate, drains a cost from the caster's energy or from its owner's bank,
and ends when the target is full, the payer cannot pay, or an order replaces it; plus the autocast that lets a unit
start it by itself, and the client's buttons and right click. No code names a unit (charter §3.3): the Repair
Shuttle heals and the Welder Drone repairs because their rows say so.

---

## 1. Summary

| | What changes |
|---|---|
| **Mechanic** | `AbilityEffectSpec::Healer(HealerSpec)`: a `TargetEntity` ability whose order, once in reach, restores the target's life each tick at a rate (per tick, or the target's own build rate) and pays per point restored (caster energy, or a fraction of the target's cost from the owner's bank) (D-1 to D-4) |
| **Reach** | The healer re-approaches a target that leaves `cast_range + range_slop` instead of ending (5.0.14 `ReApproachable`), and heals while moving (`AllowMovement`, `NoDeceleration`) (D-5) |
| **Autocast** | `AutocastSource::Ability(name)` and an acquisition block on the healer (range, minimum caster energy, target sorts): Heal is on at creation, Auto-Repair off (D-6) |
| **Filter** | `TargetFilter::with_attributes` (all named attributes required: Biological, Mechanical) and `FilterAlliance::FriendlyButSelf` (D-7) |
| **Data** | Repair Shuttle (`repair_shuttle`, 17) gains Heal; Welder Drone (`welder_drone`, 1) gains Repair (D-8) |
| **Client** | Heal and Repair buttons, right-click autocast toggles, smart rows (damaged own Biological → Heal; damaged own Mechanical → Repair), the Attack flipbook while restoring (D-10) |
| **State** | `Entity::healing` (hashed, schema 95) (§6) |
| **Tests** | Eleven behaviour properties (§7.1), matrix battles 51–52 (§7.2), one re-record for bytes only (§8) |
| **Not here** | MULE (no analogue), the Shield Battery analogue's Recharge (B-385, a plan of its own on this capability), Transfusion, Caduceus Reactor (V-6) (§14) |

---

## 2. What StarCraft II does

### 2.1 Sources

StarCraft II 5.0.14.94342 data, the SC2Mapster SC2GameData copy (commit `5444e12f13`) in `~/scratch/combat_wp3_data/`;
layers `core` → `liberty` → `libertymulti` → `swarm` → `swarmmulti` → `void` → `voidmulti` → `balancemulti`, the
latest layer that sets a value winning. `liberty AbilData:N` is line N of that layer's file. Time: 1 Normal s =
25 / 1.4 = 17.857 ticks; a rate per Normal second becomes a rate per tick by × 1.4 ÷ 25. The wiki mirror
`~/scratch/sc2-wiki/` is secondary and never copied into a shipped file.

### 2.2 The Medivac's Heal

- **Ability** `MedivacHeal`, a `CAbilEffectTarget` (`liberty` AbilData:1272–1300): `Range 4`; `Arc 14.9963`;
  `AutoCastRange 6`; `AcquireAttackers 1`; `Flags` `AllowMovement`, `AutoCast`, `AutoCastOn`, `NoDeceleration`,
  `ReExecutable`, `Smart`; `TargetSorts` `TSAlliancePassive`, `TSLifeFraction`, `TSDistance`; smart validators
  `healSmartTargetFilters` (`-;Enemy`, `liberty` ValidatorData:1318) and `NotWarpingIn`; autocast validator
  `healCasterMinEnergy` (caster energy ≥ 5, `liberty` ValidatorData:1273–1278); `AutoCastAcquireLevel Defensive`;
  `AutoCastFilters "Visible;Neutral,Enemy,Missile,Stasis,Dead,Invulnerable"`. No `Cost` (nothing paid up front).
  `TargetFilters` (`voidmulti` AbilData:692–694, repeated by `balancemulti` :587–589):
  `"Biological,Visible;Self,Enemy,Structure,Missile,Dead,Hidden,Invulnerable"`. Engine defaults it inherits
  (`core` AbilData:34–56): `RangeSlop 1`, `Effect ##id##` (the effect `MedivacHeal`), `RangeUseCasterRadius`,
  `ReApproachable`, `RequireTargetVision`.
- **Effect** `MedivacHeal`, a `CEffectCreateHealer` (`liberty` EffectData:2851–2865): `DrainVital Energy`,
  `DrainVitalCostFactor 0.33` (energy per point of life restored), `RechargeVitalRate 9` (life per Normal s);
  validators `NotWarpingIn`, `NotUncommandable` and others not modelled here; `swarmmulti` EffectData:113 adds
  `IsBiological`; `voidmulti` EffectData:824–827 adds `MedivacHealTargetFilter`
  (`"Biological,Visible;Enemy,Stasis,Dead,Hidden,Invulnerable"`, ValidatorData:813) and `NotDisintegrating`. Core
  default (`core` EffectData:30–33): `ImpactUnit Target`, `Flags Channeled`.
- **Numbers here.** Rate 9 × 1.4 ÷ 25 = **0.504 life per tick**; drain 0.33 energy per point, so a full-rate tick
  costs 0.16632 energy; 50 start energy restores 151.5 life. The Medivac analogue already carries `max_energy 200`,
  `start_energy 50`, `energy_regen_per_tick 0.0315` (`units.ron` row 17).

### 2.3 The SCV's Repair

- **Ability** `Repair`, a `CAbilEffectTarget` (`liberty` AbilData:1136–1164): `AutoCastRange 7`; `Flags`
  `AutoCast` (not `AutoCastOn`: off at creation), `AutoCastOffOwnerLeave`, `BestUnit 0` (every selected worker
  repairs, not one), `ReExecutable`, `Smart`; `InheritAttackPriorityArray` Prep, Cast, Channel; `AutoCastAcquireLevel
  Defensive`; `AutoCastFilters "Visible;Neutral,Enemy"`; no `Range` (the default 0: contact, edge to edge). `RangeSlop
  0.2` (`libertymulti` AbilData:198–200). `TargetFilters` (`voidmulti` AbilData:1764–1766):
  `"Mechanical,Visible;Self,Enemy,Missile,Stasis,UnderConstruction,Dead,Hidden,Hallucination"`: own and allied
  Mechanical units **and structures**, completed only.
- **Effect** `Repair`, a `CEffectCreateHealer` (`liberty` EffectData:2866–2878): `DrainResourceCostFactor` 0.25 for
  every resource (a full repair from 0 life costs a quarter of the target's cost), `RechargeVitalRate 1` with
  `TimeFactor 1`: the target is restored at the rate it was built (full life in one build time). `voidmulti`
  EffectData:862–865 adds `NotDisintegrating`.
- **Numbers here.** Per repairer, life per tick = `max_life ÷ build_time_ticks`; minerals per point =
  `0.25 × mineral_cost ÷ max_life` (gas alike). The rate times the price per point is
  `0.25 × cost ÷ build_time_ticks` per tick, independent of life. Example: the Thor analogue (`colossus_mech`, 400
  life, 300/200, 1,071 ticks) repairs at 0.3735 life per tick per worker and costs 0.1875 minerals and 0.125 gas per
  point: 75 minerals and 50 gas for a full repair, however many workers share it.

### 2.4 Protoss shield regeneration (context)

Shields regenerate by themselves after 10 Normal s without damage (`shield_regen_per_tick`,
`shield_regen_delay_ticks`, implemented). Heal and Repair restore life only; restoring is not damage, so it neither
resets nor starts a unit's shield delay. The Shield Battery's Recharge is another `CEffectCreateHealer`
(`ShieldBatteryRechargeEx5`, `voidmulti` UnitData:1556) that restores shields; its analogue
(`harmonic_recharge_dome`) carries no ability today, recorded as B-385 (§15) for a plan of its own that reuses
this capability.

### 2.5 Verify items (settled by WP0 before any code, recorded in the evidence file)

- **V-1.** The Medivac follows a healed target that moves away (re-approach), rather than ending the heal: the
  wiki mirror and a reading of `ReApproachable` (`core` AbilData:49). Default and design: it re-approaches (D-5).
- **V-2.** Several healers on one target stack (each `CEffectCreateHealer` is its own effect). Default: they stack.
- **V-3.** A heal or repair cast at a target already at full life is refused with the ability's error
  (`RequiresHealTarget`, `RequiresRepairTarget`), and the smart command falls back to the next row (Follow). Default:
  refused before the approach (Q0232 U-71).
- **V-4.** The rate and cost of a morphed structure (the Orbital analogue) are the catalog row's own
  `build_time_ticks` and totals. Default: the row's values, the same numbers production and salvage read.
- **V-5.** `TSAlliancePassive` ranks only alliance; with one player per side it is a no-op. `AcquireAttackers` is
  not modelled (recorded, §14).
- **V-6.** Whether `MedivacCaduceusReactor` (`voidmulti` AbilData:429, `FusionCoreResearch` Research4) is offered in
  5.0.14 multiplayer: `balancemulti` AbilData:358–370 repeats `FusionCoreResearch` without it. If it is, WP0 files a
  bug (B-386) for a later plan; it changes energy regeneration, not healing.

---

## 3. Diagnosis (on `main` `a86c5f97`, read from the code)

- **No restore of a vital over time exists.** `EffectNode::ModifyVitals` (`sim_types/src/effects.rs:379`) changes a
  vital once; a periodic `Persistent` of it could approximate a rate, but neither pays per point restored, stops on
  full, nor reads a build time.
- **Channels lock the caster.** `Entity::is_action_locked` (`sim_core/src/entity.rs:1276`) holds a unit with a
  `SpellChannel`; channels end `OutOfReach` (`world/channels.rs`). The Medivac must keep moving to follow its target
  (V-1), so the healer is not a `SpellChannel` (D-5).
- **Autocasts never acquire a target.** `AutocastSource` (`sim_types/src/autocast.rs`) has `AttackDash`, `Morph`,
  `AcquireExcluded`, `LeaveMode`; none searches for a unit.
- **Filters cannot require an attribute.** `TargetFilter` has `without_attributes` only; `FilterAlliance` has no
  "own units but not the caster".
- **Rows.** `repair_shuttle` (17): `abilities` empty, transport only. `welder_drone` (1): harvester and builder,
  `Light | Biological | Mechanical` (bits 13). Directorate structures are `[Armored, Mechanical, Structure]`. No MULE
  analogue: `orbital_relay_dome` has no ability. No other faction's row is a heal or repair analogue except the
  Shield Battery analogue (B-385). The Nocturne Coven is derived from the Swarm and gains nothing.
- **Goldens and matrix.** No golden replay, scenario or matrix battle contains `repair_shuttle`; the Welder Drone's
  switch is off at creation. Outcomes on `main` do not move; only bytes do (§8).

---

## 4. Design decisions

### D-1. The capability: `AbilityEffectSpec::Healer(HealerSpec)`

A new payload in `sim_types/src/commands.rs`, valid only on a `TargetEntity` ability (catalog validation):

```rust
pub struct HealerSpec {
    pub vital: HealedVital,          // Life (Shields reserved for B-385; validation refuses it until then)
    pub rate: HealRate,              // D-2
    pub drain: HealDrain,            // D-3
    pub range_slop: SimScalar,       // 5.0.14 RangeSlop: 1 for Heal (core default), 0.2 for Repair
    pub autocast: Option<HealerAutocast>, // D-6
}
pub enum HealRate { PerTick(SimScalar), TargetBuildTime { time_factor: SimScalar } }
pub enum HealDrain { CasterEnergy { per_point: SimScalar }, OwnerResources { cost_fraction: SimScalar } }
```

The ability's own fields carry the rest unchanged: `cast_range`, `target_filter`, `facing_arc_deg`,
`casts_while_moving`, `stops_without_deceleration`, `single_caster` (`BestUnit`), `energy_cost` (0 for both: nothing
is paid up front), `cooldown_ticks` (0). `channel`, `prep_ticks` and `finish_ticks` are refused with a healer
(validation). Catalog data, not hashed. Why a payload and not an effect-tree node: the healer is bound to its
caster's order (it moves the caster, D-5, and ends with the order), as `Salvage` and `Overclock` are, whereas tree
nodes outlive their cast.

### D-2. The rate

- `PerTick(r)`: `r` life per tick (Heal: 0.504, authored with its 5.0.14 derivation in a comment).
- `TargetBuildTime { time_factor }`: `max_life ÷ (build_time_ticks × time_factor)` per tick of the target's
  archetype (Repair: `time_factor` 1), computed in `SimScalar` each tick from catalog values. A target whose
  `build_time_ticks` is 0 is not admitted (the filter refuses it with a typed rejection); validation of a loaded
  catalog lists every Mechanical row of a faction with a repairer whose build time is 0 and fails if there is one
  that is not also excluded by the filter (none on `main`; the check keeps the rule honest).
- Restored this tick = `min(rate, max − current, affordable)` (D-3), never negative.

### D-3. The drain

- `CasterEnergy { per_point }`: affordable = `caster.energy ÷ per_point`; the caster pays
  `restored × per_point`. Heal: `per_point` 0.33.
- `OwnerResources { cost_fraction }`: price per point, per resource, = `cost_fraction × cost ÷ max_life` of the
  target's archetype. The cost accrues in `HealingState::owed` (minerals, gas; `SimScalar`); each tick the whole
  part of `owed` is taken from the owner's bank. A tick whose whole part the bank cannot cover restores nothing and
  ends the repair (`HealEnd::Unaffordable`). When a repair ends, the fraction left in `owed` is dropped
  (Q0232 U-69 (a)). Repair: `cost_fraction` 0.25. Several repairers each keep their own `owed`.
- Integer banks stay integers: `world.rs` `minerals: u32`, `gas: u32` are not changed.

### D-4. The healing state and its pass

`Entity::healing: Option<HealingState>` (hashed), set when the order's cast commits, never alongside a
`SpellChannel`:

```rust
pub struct HealingState { pub ability: u8, pub target: EntityId, pub owed: [SimScalar; 2] }
```

A new upkeep sub-step `run_healing` (`sim_core/src/world/healing.rs`, new) runs after the effect sub-steps and the
channel pass, before unit tasks and movement, over healers in ascending `EntityId`. Per healer, in order: (1) end if
the order is no longer this cast, the caster is dead, gone, loaded or stunned, or the target is dead, gone,
loaded, no longer passes the ability's filter (owner change, `Hidden`, structure now under construction) or not
visible to the caster's player (`RequireTargetVision`); (2) if the target's edge is beyond `cast_range +
range_slop` of the caster's edge, restore nothing this tick (D-5); (3) otherwise compute rate, affordability and
restore, paying as D-3; (4) end with `HealEnd::Full` when the target is full after restoring. Ends are recorded
in a published `HealEndRecord` (tests and feed), and the order completes so the queue advances. `ReExecutable`
needs no re-cast here: the healer ends only when the target is full or the cast cannot go on, and a re-cast at a
full target is refused (V-3), so it is recorded and not modelled. Healers never touch another healer's state, so
the pass is order-independent except for the owner's bank, which the ascending id order makes deterministic.

### D-5. Reach and movement (V-1)

Admission and approach are the targeted cast pipeline's (`world/casts.rs`): edge range, the approach walk, cast
facing (`facing_arc_deg`), `casts_while_moving`, `stops_without_deceleration`. Once committed, the order stays the
cast and the unit is **not** action-locked by healing. Each tick the cast pipeline keeps the target in reach: while
the target is within `cast_range`, the caster holds (Heal: glides on, `AllowMovement`); when it is beyond
`cast_range`, the caster approaches it as in the approach phase; restoring runs only within `cast_range +
range_slop`. The healer neither attacks nor acquires while restoring (the Repair Shuttle has no weapon; the Welder
Drone's order is the cast, so its weapon does not acquire, as during any cast).

### D-6. Autocast

- `AutocastSource::Ability(String)` names an ability of the archetype by name; resolved to `AutocastKey::Ability {
  index: u8 }`. Catalog validation: the ability exists and has a `HealerSpec` with `autocast: Some(_)`.
- `HealerAutocast { range: SimScalar, min_caster_energy: SimScalar, sorts: Vec<HealSort> }`, `HealSort` one of
  `LifeFraction` (lowest first) and `Distance` (nearest first); ties by `EntityId` ascending. Heal: range 6, minimum
  5, sorts `[LifeFraction, Distance]`. Repair: range 7, minimum 0, sorts `[Distance]` (no `TargetSorts` in the data:
  the engine's nearest-first, recorded as a minor detail).
- **When it acquires** (Q0232 U-70 (a)): a completed unit whose switch is on, which is idle, holding position, or
  attack-moving or scan-moving (`AttackMove`, `Follow { kind: AcquireMove }`), and which holds no healing state,
  searches the spatial grid within `range` of its edge for a target the ability's filter admits, that is damaged,
  visible to its owner and not loaded; it then issues the cast in front of its current order (an attack-move resumes
  after the target is full, as a weapon's acquisition does). It does not acquire while moving, harvesting, building,
  carried, or casting anything else. The search runs once every 8 ticks per unit (`AUTOCAST_SCAN_PERIOD_TICKS`,
  a `// PERFORMANCE RATIONALE:` constant with a test that proves the result is the one a per-tick search would give
  within that delay), staggered by `EntityId % 8`, and allocates nothing in steady state.
- `AutoCastOffOwnerLeave` and `CancelResetAutoCast` concern players leaving and cancelled casts; recorded, not
  modelled (§14).
- Switching uses the existing `UnitOrder::SetAutocast` and `AutocastMask` (bit order = authored order); no new order.

### D-7. Filter clauses

- `TargetFilter::with_attributes: Vec<Attribute>`: every named attribute required (5.0.14 required filter set, such
  as `Biological,Visible;…`). Empty admits every unit. A Biological-and-Mechanical unit (the Welder Drone, the Pyre
  Brawler) passes both Heal and Repair, as in 5.0.14.
- `FilterAlliance::FriendlyButSelf`: units of the context's owner, not the caster (5.0.14 `-;Self,Enemy` with no
  allied players in a match; `Neutral` units are never owned by a player). Repair's `UnderConstruction` exclusion is
  the existing structure-construction rule: a structure still being built is refused (`completed_only: true`, a new
  boolean clause, omitted `false`).

### D-8. Rows

- **Repair Shuttle** (`repair_shuttle`): ability `Heal`, `TargetEntity`, `cast_range 4.0`, `facing_arc_deg
  14.9963`, `casts_while_moving: true`, `stops_without_deceleration: true`, `single_caster: true` (core
  `BestUnit 1`), filter `alliance: FriendlyButSelf`, `structures: Exclude`, `with_attributes: [Biological]`,
  `not_warping: true`; healer `PerTick(0.504)`, `CasterEnergy { per_point: 0.33 }`, `range_slop 1.0`, autocast range
  6, min 5, sorts `[LifeFraction, Distance]`; `autocasts: [(source: Ability("Heal"), name: "Heal", on_at_creation:
  true)]`.
- **Welder Drone** (`welder_drone`): ability `Repair`, `TargetEntity`, `cast_range 0.0`, `single_caster: false`
  (`BestUnit 0`), filter `alliance: FriendlyButSelf`, `structures: Include`, `with_attributes: [Mechanical]`,
  `completed_only: true`; healer `TargetBuildTime { time_factor: 1.0 }`, `OwnerResources { cost_fraction: 0.25 }`,
  `range_slop 0.2`, autocast range 7, min 0, sorts `[Distance]`; `autocasts: [(source: Ability("Repair"), name:
  "Auto-Repair", on_at_creation: false)]`.
- Every value carries its 5.0.14 source in a comment, as the rows do. No other row changes.

### D-9. What does not change

Shields regeneration, life regeneration, the transport, harvesting and building, structures' salvage and
production, the Coven derivation (no Swarm row changes), every existing ability. `InheritAttackPriority` (a repairing
worker inherits its target's attack priority) is recorded as a deviation for a later plan (§14) rather than built
here, to keep this to one schema step.

### D-10. Client

- **Card.** Heal at row 2 column 0 of the Repair Shuttle's card (5.0.14 `liberty` UnitData:5487), Repair on the
  Welder Drone's card at the slot its 5.0.14 layout names (WP0 reads `liberty` UnitData for the SCV's
  `LayoutButtons Face="Repair"`). Both are target-unit buttons through the existing cast entry, and both carry the
  existing autocast toggle (right click; the autocast frame shows the switch).
- **Right click.** Two smart rows in `battle_input/context_order.rs`, read from capabilities: a member whose healer
  ability takes the clicked unit (filter, damaged) casts it; otherwise the row falls through to Follow as today. The
  table's row order puts the healer row before Follow and after Attack (an enemy is never taken, so no conflict).
- **Looks.** While `healing` is set and restoring, `RenderSnapshot` reports the unit's `Attack` animation state (both
  rows have real Veo Attack clips: a nanite healing beam and a welding arc). No beam or shape is drawn in code
  (charter §1.2). The player view lists the unit's heal target for the order line.
- **No new media.**

### D-11. The Nocturne Coven and other factions

The Coven is derived from Swarm rows, which gain nothing; its derivation is unaffected. The Enclave's Shield Battery
analogue stays without its Recharge (B-385).

### D-12. Alternatives considered

- **A periodic persistent of `ModifyVitals` in an effect tree.** Rejected: no per-point payment, no stop on full,
  no build-time rate, and the caster would be locked by a channel or not tied to it at all.
- **A `SpellChannel` with a re-approach exception.** Rejected: channels lock the caster by design
  (`is_action_locked`), and their teardown rules are for effect-world objects the healer does not have.
- **Charging a repair's cost up front.** Rejected: 5.0.14 drains per point, and a repair cut short must cost less.
- **Fractional banks.** Rejected: the integer bank is hashed and read everywhere; the per-healer `owed` keeps the
  fraction local (U-69).

---

## 5. What is published

`HealEndRecord { caster, target, ability, end: HealEnd }` with `HealEnd` = `Full`, `Unaffordable`, `OutOfEnergy`,
`TargetLost`, `TargetRefused`, `CasterLost`, `Ordered`; `PlayerView` gains each own unit's heal target; the card
reads the autocast as today.

---

## 6. Determinism and checksum

**Schema 95 (provisional; renumbers at WP0 to the next free number).** Adds each entity's `Entity::healing` (an
option tag, then the ability index `u8`, the target id and the two `owed` raws), after `holds`; and the autocast key
`AutocastKey::Ability` as a new tag (4, then its index) wherever an autocast key is encoded. All arithmetic is
`SimScalar`; the pass runs in ascending `EntityId`; the autocast search uses the spatial grid's deterministic order
and breaks ties by `EntityId`. No float enters (the 0.504 and 0.33 are read through `SimScalar`'s checked
conversion at load). A probe at schema 94 encoding (WP5) shows every golden checkpoint identical, as no golden has
a healer or a switch on.

---

## 7. Acceptance: principled properties (fixed before implementation)

### 7.1 Behaviour tests (`crates/sim_core/tests/heal_repair_tests.rs`)

1. **Heal rate and price.** A Repair Shuttle with 50 energy beside a Pulse Bot at 10 life restores 0.504 per tick
   and spends 0.33 per point; after 50 ticks the bot has 10 + 25.2 life and the shuttle 50 − 8.316 + 50 × 0.0315
   energy (exact in `SimScalar`).
2. **Heal stops on energy.** A shuttle with 5 energy restores 5 ÷ 0.33 = 15.15 life, ends `OutOfEnergy`, and the
   bot keeps it.
3. **Heal stops on full and does not over-fill**, ends `Full`; the order queue advances.
4. **Filter.** Heal refuses a structure, a Mechanical-only unit, an enemy, itself, and a unit at full life (V-3).
5. **Re-approach (V-1).** A healed bot walking away at full speed is followed; restoring pauses beyond 4 + 1 and
   resumes within 4.
6. **Autocast Heal.** An idle shuttle with the switch on and ≥ 5 energy heals the lowest-life-fraction Biological
   unit within 6 within 8 ticks; with the switch off, or with 4 energy, it does not; a moving shuttle does not
   (U-70).
7. **Repair rate and price.** Two Welder Drones repairing a Thor analogue at 100 life each restore 400 ÷ 1,071 per
   tick each; when the Thor is full (300 points restored) the owner has paid at most 300 × 0.1875 = 56.25 minerals
   and 300 × 0.125 = 37.5 gas, and less by under one unit per repairer (the dropped remainders, U-69).
8. **Repair stops when broke.** With 2 minerals a repair ends `Unaffordable` after restoring at most 2 ÷ 0.1875 +
   1 tick's life; the bank never goes negative.
9. **Repair targets.** A drone repairs a completed Directorate structure and a Welder Drone (Mechanical), not a
   Pulse Bot, not a structure under construction, not an enemy.
10. **Auto-Repair.** Off at creation; switched on, an idle drone repairs a damaged structure within 7; a harvesting
    drone does not.
11. **Charter.** No `rhino_beetle`-style identity in code (C5); the capability reads only `HealerSpec`; the
    autocast scan allocates nothing in steady state (`sync_steady_state_tests` style count in `sim_core`).

Unit tests beside the code: the rate and drain arithmetic (boundaries: zero missing life, zero energy, a fraction
exactly whole), the `owed` settlement, the filter clauses, autocast resolution and validation errors (healer on a
non-`TargetEntity` ability; `Shields` before B-385; autocast naming a missing ability).

### 7.2 Matrix battles (`crates/sim_core/tests/fixtures/matchup_matrix.ron`)

Claims fixed now; survivors recorded from the first run with a trace; a broken claim is investigated as behaviour,
never tuned (Q0162).

| Battle | Setup | Claim |
|---|---|---|
| `51_shuttle_heals_pulse_bots` | 6 Pulse Bots and 1 Repair Shuttle (50 energy, Heal on) vs 6 Pulse Bots, both attack-move | The healed side wins on every seed: the shuttle restores up to 151 life, more than three bots' worth, in a symmetric fight |
| `52_welders_repair_thor` | 1 Colossus Mech on Hold Position with 4 Welder Drones whose Auto-Repair is switched on at tick 0, vs 3 Pulse Bots attack-moving from 12 cells | The Thor wins, never drops below 85 % of its life (4 × 0.3735 = 1.49 restored vs at most 1.0 dealt per tick once the drones touch it), and the owner pays 0.1875 minerals and 0.125 gas per point restored, ± 1 per repairer |

The matchup script gains an `autocast` entry (by ability name, on a tick), so 52's switch is a command (WP6).

---

## 8. Worlds that move (predicted)

Bytes only: every golden replay re-records because the entity encoding grows (schema 95); outcomes do not move (no
healer in any golden; the probe of §6 proves it). The matrix battles 1–50 keep their claims and survivors (none
contains a Repair Shuttle; no Welder Drone switch is on). The throughput benchmark's scenarios contain neither row's
autocast on, except Heal on any Repair Shuttle they hold (none on `main`, WP0 confirms).

---

## 9. Stop rules (fixed in advance)

- **S-1.** If the probe at schema 94 shows any golden checkpoint changed, stop and report: something other than
  bytes moved.
- **S-2.** If a matrix battle 1–50 changes winner or survivors, stop and trace before any re-record.
- **S-3.** If battle 51 or 52 breaks its claim, report it with a trace; do not tune values (they are 5.0.14's).
- **S-4.** If the throughput benchmark loses more than 2 % on any scenario, stop and profile the autocast scan.
  *Restated 2026-12-20 (owner, Q0253; Amendment 2): the loss is measured in instructions per tick, callgrind `Ir` more than 2 % above base on any scenario; the wall-clock run only checks the charter floor (25 ticks/s).*

---

## 10. Client consequences

As D-10. The client tests: the card shows Heal and Repair with their autocast frames (`battle_card_tests`
pattern); the smart plan picks Heal for a shuttle on a damaged own Biological unit and Follow on a full one, Repair
for a drone on a damaged own structure (`context_order` unit tests); the snapshot's `Attack` state while restoring
(`sim_core` snapshot test).

---

## 11. Work packages (commit order)

### WP0: records, verify items and numbers (XS; docs and scratch)
Settle V-1 to V-6 in `docs/evidence/2026-12-16-heal-and-repair.md` §1; renumber the schema if 95 is taken; register
B-385 (and B-386 if V-6 says so) in `DESIGN.md` §4; read the SCV's Repair card slot.

### WP1: types and filter (S; `sim_types`)
`HealerSpec`, `HealRate`, `HealDrain`, `HealedVital`, `HealerAutocast`, `HealSort`, `AbilityEffectSpec::Healer`,
`AutocastSource::Ability`, `AutocastKey::Ability`, `TargetFilter::with_attributes`, `completed_only`,
`FilterAlliance::FriendlyButSelf`; docs and unit tests.

### WP2: catalog and validation (S; `sim_core` catalog)
Loading, resolution and the validation errors of D-1, D-2, D-6; the filter clauses in `effects/filter.rs`.

### WP3: the healing pass (M; `sim_core`)
`world/healing.rs`: commit, the pass of D-4, reach of D-5, payment of D-3, ends and records; `Entity::healing`.
Tests 1–5, 7–9.

### WP4: autocast acquisition (M; `sim_core`)
The scan of D-6 with its rationale and test; tests 6, 10, 11.

### WP5: schema (S; `sim_core` checksum)
Schema 95 encoding and its doc line; the probe at 94.

### WP6: rows, matrix and script (S; `assets/catalog/units.ron`, `sim_fixtures`, fixtures)
D-8's rows; battles 51–52; the script's `autocast` entry.

### WP7: client (S–M; `client`)
D-10: card entries, toggles, smart rows, view; their tests.

### WP8: the one re-record (S; fixtures, evidence)
Goldens re-recorded for bytes only on the batch's tree; matrix survivors for 51–52; evidence §2.

### WP9: bookkeeping (XS; docs)
B-382 fixed; `## As built`; README row; `DESIGN.md` mechanics list.

---

## 12. File ownership

`sim_types/src/commands.rs`, `autocast.rs`, `effects.rs`; `sim_core/src/catalog*.rs`, `effects/filter.rs`,
`entity.rs`, `world/healing.rs` (new), `world/upkeep.rs`, `world/casts.rs`, `world/autocast.rs`, `checksum.rs`;
`assets/catalog/units.ron` (rows 1 and 17 only); `sim_fixtures` matchup script; `sim_core/tests/heal_repair_tests.rs`
(new), fixtures; `client/src/battle_input/context_order.rs`, `battle_hud/card.rs`, `battle_hud/catalog.rs`,
`battle_pipeline/commands.rs`; `docs/evidence/2026-12-16-heal-and-repair.md` (new). Test gates
(`docs/guides/test-gates.md`, `crates/gate/suites.ron`): the new test file joins `sim_core`'s quick tier.

---

## 13. Owner questions (filed)

[Q0232](../questions/open/0232-heal-repair-engine-details.md), non-blocking, four details the 5.0.14 data do not
state, each one rule with its own test:

- **U-69.** A repair's fractional cost: (a) taken a whole mineral or gas at a time as it accrues, the remainder under
  one unit dropped when the repair ends (default); (b) rounded up and taken when it ends.
- **U-70.** When autocast Heal and Repair look for a target: (a) idle, holding position, attack- or scan-moving
  (default); (b) also while moving; (c) only attack- or scan-moving (the weapons' `Defensive`).
- **U-71.** A cast at a target already at full life: (a) refused, the right click falls back to Follow (default);
  (b) accepted, the healer follows it and restores when it is damaged.
- **U-72.** A healed target moving out of reach: (a) the healer follows and resumes (default); (b) the heal ends.

---

## 14. Out of scope and decisions recorded (Q0002)

- **MULE:** no Orbital calldown analogue exists; a MULE analogue would take `MULERepair` (a `CEffectCreateHealer`)
  as data on this capability.
- **Shield Battery's Recharge:** B-385, a plan of its own (shields vital, its autocast rules, Overcharge).
- **Transfusion** (Queen): a one-shot heal plus a buff, not a healer; not part of B-382.
- **Caduceus Reactor:** V-6.
- **Not modelled (minor, recorded):** `AcquireAttackers`, `AutoCastOffOwnerLeave`, `CancelResetAutoCast`,
  `ReExecutable` re-cast (D-4), `InheritAttackPriority` on repairers (D-9), `PassengerAcquirePassengers`,
  validators for statuses the roster lacks (`NotVortexd`, `NotDisintegrating`, `Stasis`).

---

## 15. Bug rows

- **B-382** closes at WP9 (fixed).
- **B-385** (registered at WP0): the Shield Battery analogue (`harmonic_recharge_dome`) has no Recharge (5.0.14
  `ShieldBatteryRechargeEx5`, a `CEffectCreateHealer` on shields); open, for a plan on this capability.
- **B-386–B-387 reserved** for findings during the build (B-386 first for V-6 if needed).

---

## 16. Risks

- **The cast pipeline's approach** was written for one-shot casts; keeping the target in reach after commit (D-5)
  touches it. Mitigation: the healer uses the approach walk's own function, and test 5 pins the behaviour.
- **Autocast scan cost** with many shuttles: bounded by the 8-tick stagger and the spatial grid (S-4).
- **Bank contention** between repairers of one owner: ascending id order decides who is refused first; test 8 pins it.

---

## 17. Numbers (verified on `origin/main` `a86c5f97`, 2026-12-16)

- Schema: `main` at 94 (`CHECKSUM_SCHEMA_VERSION`); this plan takes **95 provisionally** and renumbers at WP0.
- Bugs: B-381–B-383 are the roster plan's (B-383 reserved, unused), B-384 the neutral-shadow finding; this plan takes **B-385** (registered at WP0) and
  reserves **B-386–B-387**.
- Questions: **Q0232** (U-69 to U-72); Q0230 and Q0231 are other plans'.
- Order tags: none new (Heal and Repair are `CastAbility`; switching is `SetAutocast`).
- Matrix battles: **51–52**.
- Unit types and upgrades: none new.

---

## As built (WP0–WP9, branch `heal-build`, 2026-12-16)

Built in one round on `heal-build` from `origin/main` `27a14f66`; evidence
[`2026-12-16-heal-and-repair`](../evidence/2026-12-16-heal-and-repair.md) §1 (WP0) and §2 (WP5–WP8). Numbers: schema
**95** (no other branch claims it); **B-382** fixed, **B-385** and **B-386** registered (V-6: Caduceus Reactor is
offered in 5.0.14), B-387 unused; matrix battles **51–52**; Q0232's defaults are built; Q0238 (the Repair Shuttle's Attack clip) is
Amendment 1's. The
Nocturne Coven rows gain nothing (no Swarm row changes, D-11); `coven_*` tests unchanged.

Departures from the blueprint, each kept to one rule:

1. **Autocast key (D-6, §6).** `AutocastKey::Ability { holder, index }`, not `{ index }`: the Repair Shuttle's Heal and
   the Welder Drone's Repair are both ability 0 of their rows, so an index alone would let a mixed selection's switch
   of one also switch the other. The key encodes as tag 4, then the holder archetype, then the index.
2. **Files (§12).** The capability's types are their own module, `sim_types/src/healer.rs`, and the autocast scan is
   `sim_core/src/world/heal_autocast.rs` (beside `world/healing.rs`), not `world/autocast.rs`, which keeps the
   switch command. The scan runs right after acquisition, whose phase rebuilds the spatial grid from this tick's
   positions, rather than inside the upkeep.
3. **Ends (D-3, D-4, test 2).** A heal ends `OutOfEnergy` on the tick the caster's energy limits the restore below
   the rate (it restores what the energy pays, then ends); energy regenerated during the heal is spent too, so test 2
   bounds the restore between 5 ÷ 0.33 and that plus the regeneration of the ticks it lasted.
4. **Test 8's bound.** With 2 minerals a repair restores at most (2 + 1) ÷ 0.1875 points, not 2 ÷ 0.1875 + one tick:
   the running cost under one mineral that U-69 (a) drops at the end is restored but never paid.
5. **Hold Position (U-70 (a); owner rule: Hold Position never moves).** A unit holding position looks for a target
   within its ability's cast range, not the autocast range, restores where it stands, and never follows: its
   healing ends with a new end, `HealEnd::OutOfReach`, when the target leaves `cast_range + range_slop` (a unit not
   holding pauses and re-approaches, D-5). Test `a_holding_healer_heals_in_place_and_never_follows`.
6. **Facing (D-5).** The cast's `Arc` gates the commit only; a committed healer restores whatever its heading.
7. **Client (D-10).** The command card is positional (a slot's key is its position, D-6 of the card plan), so Heal
   and Repair take cast-entry positions, not 5.0.14's `Row 2 Column 0` and `Row 2 Column 2`; each carries its
   autocast switch on its right click (the "(auto)" look), and no separate autocast entry is shown. The smart heal
   rows come first among a friend's rows (5.0.14 lists `MedivacHeal` before `MedivacTransport`, and `Repair` before
   `SCVHarvest` and `TerranBuild`); a friend at full life refuses them (V-3) and the next row takes the click: for
   the Repair Shuttle on its own walker that is the transport's pickup (`LoadUnit`), not Follow.
8. **Tests 10 and 11.** Test 10's busy drone carries a Move, not a harvest (the same rule: a unit carrying out an
   order of its own does not acquire); test 11 checks that the scan's and the pass's retained scratch keep their
   capacity over 200 steady ticks with ten shuttles healing (no valgrind child).

**Battles.** 51: the healed side wins every one of 8 traced seeds with 3 to 7 of 7 left; the shuttle restores 58 to
90 life before the fight ends. 52: the Thor analogue wins every seed with all five units alive; the drones restore
0 to 19 life in a fight of about 100 ticks, and `battle_52_keeps_the_thor_above_85_percent_and_pays_per_point`
checks the floor and the price per point.

## Amendment 1 (2026-12-16, the build's quick gate): the restoring look waits for the shuttle's clip

**What changed.** D-10's *Looks* bullet rested on a premise the shipped media do not hold: the Repair Shuttle's
atlas (`assets/textures/repair_shuttle.flipbook.ron`, g3) authors only Idle and Walk. Its catalog row has carried an
Attack prompt ("a concentrated emerald nanite healing beam") since the media plans, but no clip was ever generated,
and the media repository holds none. Publishing `Attack` for every healer therefore made the shuttle unpresentable
(`client/runtime_media_tests`: "repair_shuttle ... has no authored Attack action"), asked a new prompt of the media
audit (`asset_baker/prompt_tests`) and failed the strict audit (`asset_baker/media_tests`). Charter §1.2 forbids a
stand-in, and an interim placeholder needs the owner's grant, so the scope narrows instead (charter §8):

- A committed healer in reach shows `Attack` exactly when its archetype already publishes `Attack`
  (`UnitArchetype::shows_attack_while_healing`: mobile and armed). The Welder Drone, armed and with a real Attack
  clip, shows its welding arc while it repairs; the Repair Shuttle keeps the state of its motion (Idle while it
  hovers in reach, Walk while it re-approaches).
- Healing never widens the published set (`UnitCatalog::publishable_actions` is as on `main`), so no new prompt,
  audit entry or atlas state is asked for.
- The player view still names each healer's target (the order line), so the heal is visible in the HUD.

**Owner question.** [Q0238](../questions/closed/0238-repair-shuttle-attack-clip.md), non-blocking: generate the
shuttle's Attack clip from its existing prompt; once its atlas authors Attack, a follow-up adds healers to the
`Attack` row of the published set. Default (a): wait for the media pipeline's next batch.

**Tests.** `heal_repair_tests::a_restoring_healer_shows_its_attack_state` now checks both rows: the repairing drone
reports `Attack`, the healing shuttle a published state that is not `Attack`, and the view names both targets.
`current_anim` is hashed, but no golden replay or matrix fixture records a restoring healer's checksum, and no
behaviour reads the state (`golden_replay_tests` and battles 51–52 unchanged).

**Two test fixtures restated (the shuttle is no longer inert).** `fungal_growth_tests::the_search_takes_enemies_...`
used the unarmed shuttle as an air target "that nothing but the spell touches"; its Heal (on at creation) now heals
the struck Infestor analogue beside it, so its owner switches Heal off by command before the cast.
`player_view_tests::cast_states_report_...` picks the first shipped unarmed unit, now the shuttle with Heal, a cast
command that the view rightly lists; the test keeps that unit's non-cast abilities and drops its casts and
autocasts before adding its scratch cast (on `main` the unit had none, so the test's meaning is unchanged).

**S-4 (throughput), recorded 2026-12-19 ([evidence](../evidence/2026-12-16-heal-and-repair.md) §3, §3.1, §3.2).** The pre-registered wall-clock
bar FAILED on every re-run on a loaded host (BENCH2: 4 of 14 scenarios; BENCH3: 9 of 14, including rows with nothing to scan), applied
unchanged and not tuned. The profile the bar calls for (callgrind) shows +0.07 % to +0.13 % instructions per tick, no O(N²) work and no
allocation, so no code changed. The charter floor (25 ticks/s) holds. S-4 was then restated as an instruction-count bar
by the owner (Q0253, answered 2026-12-20): see Amendment 2.

## Amendment 2 (2026-12-20, Q0253): S-4 is an instruction-count bar

**Owner decision (Q0253, option 2, 2026-12-20).** Restate S-4 as an instruction-count bar for this plan and later ones: per tick,
callgrind `Ir` of the branch no more than 2 % above base on the scenarios, with the wall-clock run kept as the charter-floor
(25 ticks/s) check. The reason is the one the three wall-clock runs showed: on the shared VM (load 18 to 189) the wall-clock bar
cannot tell a 0.1 % cost from noise of ±20 %, while `Ir` is exact and independent of load.

**The bar, stated.** S-4 stops the build only if, on any of the 14 scenarios of `throughput_scenarios.ron`, (Ir at 300 measured ticks
− Ir at 0) / 300 of the branch exceeds base's by more than 2 %; the wall-clock bench still runs and stops the build if any scenario's
median falls below 25 ticks/s. Everything else of S-4 is unchanged (the action on a hit: profile the autocast scan).

**Verdict (evidence §3.3): S-4 PASS.** All 14 scenarios have an `Ir` figure; the worst change is +0.21 % (larva row), the rest +0.00 %
to +0.13 %; the lowest branch median of BENCH3 is 43 ticks/s (canyon), above the floor. The earlier wall-clock FAILs (§3, §3.2) stay on
record as host noise and no longer stop the build. No code changed.

**For later plans.** A speed bar of the S-4 kind ("the throughput benchmark loses more than N %") is, from this decision on, an `Ir`-per-tick
bar measured by callgrind on the scenarios the plan names, plus the 25 ticks/s floor check on the wall-clock run; a plan states its bar that
way. The method (driver, per-tick differencing, scripts) is in evidence §3.3 and `~/scratch/heal-build/cg/`.

## Amendment 3 (2026-12-21, Q0238 (b)): the Repair Shuttle shows its heal

**Owner decision (Q0238 (b), 2026-12-21).** Generate and bake the shuttle's Attack clip now, before anything else, and
let every healer show Attack while it restores (the follow-up Amendment 1 deferred).

**The clip.** Nothing new was generated or paid for: the media pipeline had already delivered the clip and its plate set
in media commit `81b17f12` (`raw/videos_g3/repair_shuttle_attack.mp4`, Flow `/animate`, Omni 1.2 Flash, 720p, 4 s, the
grey `repair_shuttle_idle` keyframe as start and end; one subject, the upper emitter's emerald beam at range; the first
attempt was rejected there because a beam ran to the bottom edge). `import-handin` recorded it (one
`external_downloaded` line, cost 0), and `bake-unit-videos` baked the identity whole from media commit `239df1a4` with
plate sets `fc95fd4254d1c814` (Idle), `64ca3956e611260d` (Walk) and `379f8f71dfc0e1a3` (Attack).

**Frames.** The atlas keeps its recorded budget of 16 frames per state (flipbook-media-memory plan A2.1: agents re-bake
no atlas to 48 frames; the owner does). Idle and Walk are pixel-identical to the shipped atlas; Attack adds 16 frames
(48 layers, BC7 KTX2 10.0 MiB on the GPU). `verify-media --rebake --gpu-exact` re-bakes it byte for byte.

**The rule.** `UnitArchetype::can_ever_heal` (an ability whose effect is a healer) joins the gates of
`sim_core::archetype_gates`; `can_ever_show_attack` = can ever move and (can ever be armed or can ever heal). The
baker's `publishable_actions` publishes `Attack` by it, and `shows_attack_while_healing` is it, so both layers still
answer from one definition and every mobile healer (the Welder Drone, the Repair Shuttle) shows its Attack clip while it
restores in reach. `RenderSnapshot` is not part of the checksum: no battle outcome, golden or schema changes. No beam
is drawn in code (charter §1.2).

**Tests.** `heal_repair_tests::a_restoring_healer_shows_its_attack_state` now expects `Attack` for both healers;
`archetype_gates` unit tests cover an unarmed healer and stripping its healer ability; `published_actions` checks
that every mobile healer publishes `Attack`.
