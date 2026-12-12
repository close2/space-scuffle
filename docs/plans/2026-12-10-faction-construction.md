# Blueprint: Construction by Faction — the Probe warps in, the Drone becomes the building (B-62, B-350)

This plan gives each faction the construction model its 5.0.14 worker has. Today every worker builds as the SCV
does: it walks to the site, lays the foundation and must stay at its edge for every tick of the build, and any
worker of the faction may resume a paused foundation. That is right for the Terran analogue (`welder_drone`) only.
StarCraft II 5.0.14's **Probe** (`ProtossBuild`, `PeonMaintained 0`) lays the warp-in and is free at once, and the
structure raises itself. Its **Drone** (`ZergBuild`, `PeonHide 1`, `PeonKillFinish 1`) walks onto the site and
becomes the building: it is hidden inside while the structure grows, its supply is freed, it is removed when the
structure completes, and a cancel gives it back. The difference is visible in every Protoss and Zerg game. A Protoss
player who builds loses a worker's income for each whole build time. A Zerg player who builds loses nothing and
keeps every Drone. The extractor trick, Zerg's oldest supply mechanic, cannot happen.

On the way the plan fixes **B-350**, found while sourcing the foundation's vitals. 5.0.14 starts a foundation's
shields at a tenth (`CAbilBuildable` `VitalStartFactor Shields 0.1`), and they rise with construction as life does.
Ours start at 0 and jump to full at completion. Every Protoss foundation is affected.

A full plan is required (charter §6). This is a new mechanic. It changes the checksum format (the foundation's record
and the hidden builder's link are hashed) and it spans `sim_types`, `sim_core`, `client` and the catalog. No matrix
battle, golden script or benchmark builds a structure, so no battle outcome is expected to move (§8). The goldens
are re-recorded for the schema only.

**Status of this document:** a stage 1 blueprint under charter §6, written on 2026-12-10 against `origin/main` at
`351f8af7` (checksum schema 84, `UnitOrder` tag 31 the last taken on `main`). Code is read from that tree.
- Line numbers drift, so search for the quoted symbol.
- Claims not confirmed while planning are marked **verify**. WP0 settles them.
- Later decisions are appended as `## Amendment N (orchestrator, YYYY-MM-DD): <decision>`, numbered from 1.
- An `## As built` section follows the merge.

**Questions and standing rules.**

| Question or rule | State | Where in this plan |
|---|---|---|
| Charter §8: mechanics follow StarCraft II 5.0.14; an unnamed difference is a bug | Standing rule | §2, every D; B-62, B-350, B-351 |
| Charter §3.3 / C5: no hardcoded identities; capabilities read from data | Standing rule | D-1 (the worker's construction model is a capability field mirroring its 5.0.14 build ability; no rule names a faction or unit) |
| Charter §1.2: no fake media | Standing rule | D-11 (no new clip; the foundation draws its existing `Constructing` media); Q0207 U-28 |
| Q0002: scoping is the agent's call if written down | Standing rule | §14 |
| Q0061: implementation agents hand back after `cargo gate quick`; a verifier runs `cargo gate package` | Standing rule | §11 |
| Q0162 and owner 2026-11-20: no fitting to test sets; judge on principled properties | Followed: every value is 5.0.14 data or an existing rule | §7, §8 |
| Q0190 (a): a genuine 5.0.14 fix may move a matrix battle; restate it with a trace | Read; no matrix battle builds a structure | §8 |
| Q0052 (sanctioned deviations) | Read; nothing touches construction | — |
| Plan `2026-12-02-creep` D-10 (structures laid by an ability raise themselves) | Generalised: the self-raising foundation becomes a property of the foundation's record, not of its archetype; the Creep Tumor analogue keeps its behaviour exactly (P-10) | D-2 |
| Plan `2026-12-09-nydus-network` D-8 (`build_vital_start`, `cancelable`) | Shared field: B-350 reads the same `build_vital_start` for shields as Nydus reads for life (5.0.14 has one factor per vital, both 0.1 by default) | D-8, S-C5 |
| Open questions in `docs/questions/open/` (0144, 0173, 0175, 0187, 0204, 0205, 0206) | Read 2026-12-10; none touches this plan | — |
| Plans in flight with schema steps: spells-build (85), cloak-thor-build (86), the Nydus plan (87) | This plan takes **88 provisionally** and renumbers at WP2 on its tree | §6, §11 |
| New owner question | [Q0207](../questions/open/0207-faction-construction-engine-details.md) (engine details U-24 to U-28); the plan proceeds on its defaults | §13 |

---

## 1. Summary

- **Data.** `ArchetypeCapabilities::can_construct: bool` becomes `builder: Option<BuilderSpec>`. The spec holds a
  `PeonRule` (`Maintained`, `Released`, `Consumed`: 5.0.14's `PeonMaintained`, and `PeonHide` with
  `PeonKillFinish`) and a `BuildApproach` (`Edge`, `Centre`: `RangeIncludesBuilding`). The SCV, Probe and Drone
  analogues author `Maintained/Edge`, `Released/Edge` and `Consumed/Centre`.
- **The foundation knows who raises it.** `Construction` gains `raising: Raising` (`Builders` or `Itself`) and, for
  a consumed builder, the hidden unit's link. A foundation that raises itself is advanced once a tick by the
  production phase, by the path the Creep Tumor analogue uses today (plan `2026-12-02-creep` D-10). That path now
  reads the record instead of the archetype.
- **Protoss (`Released`).** On arrival the Probe analogue lays the foundation and its `Build` order ends, so its
  next queued order runs at once. Nobody may `Construct` the foundation.
- **Zerg (`Consumed`).** The Drone analogue walks onto the site and does not count as an obstruction of its own site.
  When it lays the foundation it becomes hidden inside it, at the site's centre, and its queue is dropped. Its supply
  is released from the ledger. At completion it is removed with no death and no credit. A cancel brings it back at
  the site's centre with its supply, even over the cap (the extractor trick). If the foundation is destroyed, the
  Drone dies with it.
- **Terran (`Maintained`)** is unchanged, byte for byte.
- **Shields (B-350).** A foundation starts with `build_vital_start` of its shields as well as its life, and the
  shields rise with each worked tick. Damage taken during construction stays taken, and completion no longer fills
  the shields.
- **Client.** The card and the right click offer `Construct` only on foundations raised by builders. A hidden Drone
  is not drawn or selectable. A refused `Construct` gets one feed line.
- **Determinism.** New hashed fields: schema 88 (provisional). The goldens are re-recorded for the schema only, with a
  trace-identity proof.

---

## 2. What StarCraft II does

### 2.1 Sources

Data: StarCraft II 5.0.14.94342. The `core` layer is the copy in `~/scratch/triage1207/data/core_AbilData.xml`; the
other layers are the catalog-time copy in `~/scratch/combat_wp3_data/<layer>/`. The chain is `core → liberty → swarm
→ void → voidmulti`, with `balancemulti` read for overrides. `liberty AbilData:N` means line N of that layer's file.
Time: 1 Normal s = 25 / 1.4 = 17.857 ticks.

| # | Source | What it says |
|---|---|---|
| C1 | `core` AbilData:166–181 (`CAbilBuild default="1"`) | `BestUnit 1`, `Cancelable 1`, **`PeonMaintained 1`**, **`RangeIncludesBuilding 1`**; `RefundFraction` −0.75 of every resource (a cancel returns 75 %); `HaltCmdButton` Cancel |
| C2 | `core` AbilData:333–340 (`CAbilBuildable default="1"`, the foundation's own ability) | **`VitalStartFactor Life 0.1`, `Shields 0.1`**, `Energy 1`; Cancel and Halt buttons |
| C3 | `liberty` AbilData:1165–1171 (`TerranBuild`, the SCV's) | `Interruptible 1`, `PeonDisableCollision 1`, `ConstructionMover Construction`, fidget delays. `PeonMaintained` is the default 1: the SCV works for the whole build. `voidmulti` AbilData:1870–1872 changes only the fidget delays |
| C4 | `liberty` AbilData:1920–1924 (`ProtossBuild`, the Probe's) | **`PeonMaintained 0`**, `PeonDisableCollision 1`, `ConstructionMover Construction`. The structure is not maintained by its builder. `swarm` :1105, `voidmulti` :847 and `balancemulti` :704 add or change build entries only, not flags |
| C5 | `liberty` AbilData:2191–2195 (`ZergBuild`, the Drone's) | **`PeonHide 1`**, **`PeonKillFinish 1`**, **`RangeIncludesBuilding 0`**. The builder is hidden while the structure builds and killed when it finishes, and its range is measured to the site's centre, not its edge. `swarm` :377, `voidmulti` :1340 and `balancemulti` :1177 change build entries only |
| C6 | `liberty` UnitData:3061 (`Probe`), :4722 (`SCV`), :7030 (`Drone`) | Each `Food −1`, `CostResource Minerals 50` |
| C7 | `liberty` UnitData:8268 (`Hatchery` 350), :8930 (`SpawningPool` 250); `voidmulti` UnitData:13580 (`Hatchery` 325) | The data price of a Zerg structure includes the Drone's 50: the player is charged 275 for a 5.0.14 Hatchery and 200 for a Spawning Pool beyond the Drone. Our catalog already authors the charged price (`ancient_tree_dome` 275, `spawning_hollow_dome` 200), so no price changes (**verify** V-1) |
| C8 | `core` AbilData `CAbilBuild` has no `PeonMaintained 0` anywhere except `ProtossBuild` and the ability-laid structures (the Creep Tumor's `CreepTumorBuild`, plan `2026-12-02-creep` D-10) | The Creep Tumor analogue's self-raising foundation is the same rule as the Probe's |
| C9 | Liquipedia, *Extractor Trick*; *Drone* (secondary) | A Drone that starts a structure frees its supply. Cancelling returns the Drone and 75 % of the cost, and its supply returns even above the cap: the "extractor trick" exceeds the cap by one per Drone (**verify** V-2) |
| C10 | starcraft-fandom mirror `Probe (StarCraft II)`, `Drone (StarCraft II)` (`~/scratch/sc2-wiki/starcraft-fandom/pages/`, secondary) | The Probe "warps in" structures and is free to keep working. The Drone "evolves to Zerg buildings" |

What no data field states is in Q0207 (U-24 to U-28): whether the freed supply returns over the cap on cancel (C9
says yes), what the hidden Drone's vitals do while inside, whether its death with the foundation credits the killer,
whether the Probe's order waits for anything after the warp-in starts, and the media.

### 2.2 The rules that follow

1. **Terran.** The builder lays the foundation and works at its edge on every tick of the build (C1, C3). A paused
   foundation is resumed by any builder of the faction. This is today's model, unchanged.
2. **Protoss.** The builder lays the foundation from the site's edge (`RangeIncludesBuilding 1`, C1). Its order then
   ends (`PeonMaintained 0`, C4), and the foundation raises itself one tick per tick until it completes (C4, C8).
   Nothing resumes or speeds it.
3. **Zerg.** The builder walks to the site's centre (`RangeIncludesBuilding 0`, C5) and lays the foundation there. It
   is hidden for the whole build (`PeonHide`): untargetable, unseen, no collision body, no supply (C9). The foundation
   raises itself. At completion the builder is removed (`PeonKillFinish`). A cancel returns it and 75 % of the price
   (C1, C9). If the foundation dies, the hidden builder dies with it (U-26).
4. **Every foundation** starts at a tenth of its life and its shields, and both rise with construction (C2).
5. **Cancel** returns 75 % of what was paid for every faction (C1). This is today's rule, unchanged.

---

## 3. Diagnosis (on `origin/main` `351f8af7`, read from the code)

- `ArchetypeCapabilities::can_construct` (`sim_types/src/commands.rs`) is a bare flag. Three unit rows set it
  (`units.ron`: `welder_drone`, `grav_harvester`, `nectar_worker`). `UnitArchetype::can_raise` (`catalog.rs`) reads
  it with the faction, the dome shape and `placed_by_ability`.
- `step_build` (`production/construction.rs`) walks every builder to the site's edge (`approach_edge`). It makes a
  builder that stands on its own site step off (`leave_footprint`), and it waits for every body that `stands_on` the
  site. It then replaces the builder's order with `Construct { foundation }`.
- `step_construct` advances the foundation through `work_on_foundation` only while a builder stands at its edge.
  `admit_construct` lets any capable builder of the foundation's faction resume any foundation.
- Foundations that raise themselves exist already. `note_self_driven` (`world/upkeep.rs`) lists every living
  foundation whose **archetype** is `placed_by_ability`, and `raise_placed_foundations` (`production/placed.rs`)
  works each one once a tick.
- `prepare_foundation` sets `entity.shields = SimScalar::ZERO`, and `finish_structure` sets them to `max_shields`
  (B-350). Life starts at `max_hp / FOUNDATION_HP_DIVISOR` (10) and grows by `hp_per_tick`.
- `Entity::is_hidden` covers carried units and housed harvesters. Everything a hidden unit must not do already keys
  on it: no acquisition, no weapon, no effect search, no vision, no collision, no snapshot body for the viewer.
  `release_housed_harvesters` (`economy/harvest.rs`) is the reap-phase hook that lets a hidden unit out when its
  structure dies.
- Each entity holds the supply it uses in `captured_supply_used`, and the reap releases it. `validate_supply_ledger`
  (`production/mod.rs`) checks the total. A unit morph's increment is a separate ledger term (plan
  `2026-12-02-morphs-larva-warpin-power` D-7), so the ledger already admits a term that is not a living unit's
  capture.
- `end_construct` makes a builder at a completed extractor gather from it. That is the Terran rule (5.0.14
  `WorkerConstructingThisRefinery`). It stays Terran-only by construction, because only a `Builders` foundation has a
  builder at completion.
- The client offers `Construct` on any friendly foundation (`context_order.rs`, `card.rs`), finding the builder by
  `harvester.is_some() && can_construct`.
- No golden script, matrix battle, scenario or benchmark issues `Build` (probe in WP0). The full-match test
  (`full_match_tests.rs`) plays `standard_automaton`, the Terran analogue, against itself.

---

## 4. Design decisions

### D-0. Why this bug next

I surveyed the open rows of `DESIGN.md` §4 on `351f8af7`, leaving out work in flight: control spells (B-70, B-69's
remainder), permanent cloak and the Thor's modes, Zerg burrow (B-38), the Bunker and Nydus (B-309, B-64), the
Horizon trials and the Swarm media. These open unit-mechanics differences from 5.0.14 had no plan:
- **B-62**, one construction model for every faction.
- **B-213**, cliff-walking Colossus and cliff-jumping Reaper movers.
- **B-92**, `LateralAcceleration`.
- **B-5, B-6, B-49, B-50**, unsourced or research items.
- **B-89, B-96**, research items.

B-62 has the most player-visible effect:
- **It is in every game.** It changes every Protoss and Zerg game from the first building on: worker income (a Probe
  held for each whole build time), supply (no Drone is spent) and the Zerg player's army size. B-213 changes two
  units, and only on maps with cliffs. B-92 is a fine movement detail.
- **It is well sourced.** The fix is fully stated by 5.0.14 flags (C1–C5), and the machinery it needs already exists:
  self-raising foundations (plan `2026-12-02-creep` D-10) and hidden units (plan `2026-11-24-hidden-harvesters`).
  B-213 would need a new mover and navigation layer.

B-350 was found while sourcing the foundation's vitals and is fixed here because it is the same record.

### D-1. The data: the builder's construction model

`can_construct: bool` is replaced by an optional spec on the capability set (`sim_types/src/commands.rs`):

```rust
/// How this unit raises structures (5.0.14 `CAbilBuild` on the worker; plan `2026-12-10-faction-construction`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuilderSpec {
    /// What happens to the builder once the foundation is laid.
    pub peon: PeonRule,
    /// Where the builder stands to lay the foundation.
    pub approach: BuildApproach,
}

/// The builder's part in a construction (5.0.14 `PeonMaintained`, `PeonHide`, `PeonKillFinish`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PeonRule {
    /// The foundation advances only while a builder works at its edge (`PeonMaintained 1`; the SCV's).
    Maintained,
    /// The builder is free once the foundation is laid, which raises itself (`PeonMaintained 0`; the Probe's).
    Released,
    /// The builder is hidden inside the foundation, removed at completion and returned by a cancel
    /// (`PeonHide 1`, `PeonKillFinish 1`; the Drone's).
    Consumed,
}

/// Where a builder lays its foundation from (5.0.14 `RangeIncludesBuilding`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BuildApproach {
    /// From the site's edge (`RangeIncludesBuilding 1`).
    Edge,
    /// From the site's centre (`RangeIncludesBuilding 0`).
    Centre,
}
```

- Rows: `welder_drone` `(peon: Maintained, approach: Edge)`, `grav_harvester` `(peon: Released, approach: Edge)`,
  `nectar_worker` `(peon: Consumed, approach: Centre)`.
- `ArchetypeCapabilities::can_construct()` becomes a method (`builder.is_some()`), so most call sites only gain
  parentheses. `UnitArchetype::can_raise` keeps its rule.
- **Validation** (typed `CatalogError` variants): a builder spec on a structure row is refused
  (`BuilderOnStructure`). So is `Consumed` on a unit with no supply cost (`ConsumedBuilderWithoutSupply`), since
  the ledger rule of D-4 needs one. `Maintained` with `Centre` is refused (`MaintainedFromCentre`), because a builder
  that works at the centre would stand inside its own footprint. The structure field `placed_by_ability` is
  unchanged.
- Catalog data are not hashed. WP1 changes no behaviour and no checksum.

### D-2. The foundation's record says who raises it

`Construction` (`production/construction.rs`) gains:

```rust
/// Who advances this foundation.
pub raising: Raising,
/// The builder hidden inside this foundation (a `Consumed` builder), if any.
pub consumed_builder: Option<ConsumedBuilder>,
/// Shields gained per worked tick, and the final tick's residue (D-8).
pub shields_per_tick: SimScalar,
pub final_shields_residue: SimScalar,

pub enum Raising { Builders, Itself }
pub struct ConsumedBuilder { pub unit: EntityId, pub release: bool }
```

- `place_foundation` takes the `Raising` (and the consumed unit) from its caller. A `Maintained` builder's `Build`
  lays `Builders`. A `Released` or `Consumed` builder's lays `Itself`. An ability-laid structure (`PlaceStructure`,
  plan `2026-12-02-creep` D-10) lays `Itself`.
- `note_self_driven` lists a living foundation when its **record** says `Itself`, instead of when its archetype is
  `placed_by_ability`. `raise_placed_foundations` is renamed `raise_unattended_foundations`, and its doc names both
  sources. The Creep Tumor analogue's behaviour is identical (P-10).
- `work_on_foundation` is unchanged: once a tick at most, whoever calls it.
- `Construction::is_worked_on` keeps its meaning. A self-raising foundation is "worked on" on every tick it advances,
  so presentation shows it progressing.

### D-3. Protoss: a released builder

In `step_build`, a `Released` builder that has arrived (`approach_edge`, as today) and passed `check_build` with
`Knowledge::Full` lays the foundation with `Raising::Itself`. Its `Build` ends with `end_task(id, None)` instead of
becoming `Construct`, so the next order in its queue (a Shift-queued second `Build`, a `Harvest`) starts on the next
task step. No event is raised at laying. The foundation raises itself from the next production phase on, as the
Creep Tumor analogue's does.

A Probe analogue at an assimilator it laid does not gather from it at completion. No builder is attached to the
foundation, so `end_construct` never runs for it. 5.0.14 behaves the same way: `WorkerConstructingThisRefinery`
finds no worker constructing a Protoss refinery.

### D-4. Zerg: a consumed builder

- **Approach.** A `Centre` builder walks to the site's centre. It has arrived when its centre lies inside the
  footprint (`Footprint::contains`; **verify** V-4 that the helper exists, else add it beside `gap`). The
  `stands_on` branch that sends a builder off its own site does not apply to it.
- **Obstruction.** The site waits, and gives up after `SITE_PATIENCE_TICKS`, for every body that `stands_on` it
  **except the builder itself**. That builder is about to be hidden, so it can never obstruct its own site.
- **Laying.** After `check_build` with `Knowledge::Full` passes, in one transaction:
  1. The foundation is laid with `Raising::Itself` and `consumed_builder: Some(ConsumedBuilder { unit: id,
     release: false })`.
  2. The builder gets `Entity::inside_foundation = Some(foundation)`, a new hashed field. `is_hidden` becomes
     `is_loaded_in_transport() || is_housed() || inside_foundation.is_some()`.
  3. The builder's position becomes the site's centre and its velocity zero. Its whole order queue is cleared,
     because 5.0.14's Drone stops existing as a commandable unit. Its targets, tracked turret target and task goal
     are cleared as `load_transport_prevalidated` clears a passenger's.
  4. Its supply leaves the ledger. The owner's `supply_used` falls by the builder's `captured_supply_used`, which
     becomes `Supply::ZERO` (U-24, C9). The ledger stays exact, with no new term: the hidden unit holds none.
- **Completion.** `finish_structure`, for a record with a consumed builder, removes that unit from the world in the
  same transaction (`PeonKillFinish`). There is no death event, no shatter, no kill credit and no score loss, and its
  captured supply is zero, so nothing is released. The removal uses the path a docking interceptor uses to leave the
  world (`hangar/launch.rs`; **verify** V-3 that it is a plain removal and not a kill). The completion is reported
  as `TaskEventKind::StructureCompleted { foundation }` on the foundation itself (D-9).
- **Cancel.** `cancel_foundations` refunds 75 % as today and sets the record's `release: true`.
- **The reap hook.** `release_consumed_builders`, beside `release_housed_harvesters` in `reap_dead_and_emit_shatter`,
  walks every unit with `inside_foundation` set whose foundation is dead or gone:
  - If the record said `release` (a cancel), the unit comes out. `inside_foundation` is cleared, its position is
    the site's centre (the footprint is free once the reap removes the foundation; **verify** V-3 on the order of
    the cell release), and its supply returns: `captured_supply_used` is the archetype's `supply_cost` again, and
    `supply_used` rises by it **even above the cap**, as in 5.0.14's extractor trick (U-24). The unit is idle with
    an empty queue.
  - Otherwise (the foundation was destroyed) the unit dies on this tick, credited to no one, with no death look of its
    own, because it is hidden (U-26). Its supply is already zero.
  - The hook keeps a retained list, as `release_housed_harvesters` does (PERFORMANCE RATIONALE in that function).
- **Vitals while inside.** The hidden unit keeps its upkeep like any living unit, so it regenerates as the Drone
  analogue does outside (U-25). Nothing can damage it, because it is hidden.

### D-5. Admission

- `admit_build` is unchanged. The nearest capable recipient takes the order, and the builder's rule is the builder's.
- `admit_construct` refuses a foundation whose record says `Itself` with the new
  `GameCommandError::RaisesItself(EntityId)`. The client never sends it (D-11), and the simulation refuses it when
  it comes.
- A `Build` queued behind a `Consumed` builder's `Build` is admitted, as any queued order is. It is dropped when the
  first one lays its foundation (D-4 step 3), which matches the game: a Shift-queued second building is lost with
  the Drone. P-8 pins it.
- `CancelConstruction` is unchanged for every faction, apart from the release flag (D-4).

### D-6. Interrupting a Zerg or Protoss construction

A self-raising foundation never pauses: no builder can be called away. Its only interruptions are a cancel and its
death, both handled above.

### D-7. What does not change

- The Terran model: approach, step-off, patience, `Construct`, resume by any SCV analogue, the extractor hand-off.
  P-1 pins it byte for byte. It is the only model the goldens and the full match exercise.
- Prices, build times, the 75 % refund and placement rules: creep, power, `NearResources`, `Fogged`.
- Larva, unit morphs, structure morphs and warp-in (plan `2026-12-02-morphs-larva-warpin-power`). A structure morph,
  such as the Hatchery analogue into the Lair analogue, is not a construction.

### D-8. Shields rise with construction (B-350)

- The record gains `shields_per_tick` and `final_shields_residue`, computed in `prepare_foundation` exactly as the
  life pair is. A foundation starts at `max_shields × build_vital_start`, rounded as life is (C2).
- `work_on_foundation` adds the shield gain beside the life gain, capped at `max_shields`. Damage to shields during
  construction stays taken, as it does for life, and nothing regenerates before completion (plan
  `2026-11-23-regeneration` WP1's rule is unchanged).
- `finish_structure` no longer sets `shields = max_shields`. Shields at completion are what the construction built
  less the damage taken, and shield regeneration starts from there as on any completed structure.
- `Construction::built_shields(max_shields)` mirrors `built_hp` for presentation.
- **The factor.** Plan `2026-12-09-nydus-network` D-8 adds `build_vital_start` (default 0.1) for life. 5.0.14 has one
  factor per vital, and the Life and Shields defaults are equal (C2). This plan reads the **same field** for shields,
  documented as "the fraction of life and shields". If the Nydus WP1 has merged when WP4 starts, WP4 extends its doc
  and reads it. If it has not, WP4 adds the field with the Nydus definition word for word, and Nydus WP1 reuses it.
  Either way there is one field (S-C5). No shipped row authors a value other than 0.1 except the Nydus Worm (1.0),
  which has no shields.

### D-9. Completion report for a foundation nobody works

`finish_structure` is reached from `work_on_foundation`. For a self-raising foundation no builder's `end_construct`
reports the completion, so `raise_unattended_foundations` reports
`TaskEventKind::StructureCompleted { foundation }` with the foundation as the event's unit and its owner as the
player. The feed and the alert path read events by player (**verify** V-6). The Creep Tumor analogue's completion
gains this event too. That is a new feed line but no behaviour change. 5.0.14's `CAbilBuild` default
`Alert BuildComplete` (C1) applies to every build ability, and the Creep Tumor's is `CreepTumorBuild`.

### D-10. Admission rules that change

- `Construct` on a self-raising foundation: `RaisesItself` (D-5).
- No other admission changes.

### D-11. Presentation (simulation's published records and client)

- **Snapshot and player view.** A unit inside a foundation is published as a housed unit is (`housed: true`, doc
  extended), so neither the renderer nor the fog draws it, and `PlayerView` omits it from the viewer's units as it
  omits a housed harvester (**verify** V-5). Each foundation's record gains `raises_itself: bool`, published beside
  `construction_hp_ratio`. Presentation data are not hashed.
- **Card** (`battle_hud/card.rs`): a foundation that raises itself offers Cancel only, never Construct.
- **Right click** (`battle_input/context_order.rs`): `Construct` on a friendly foundation is offered only when it
  does not raise itself. Otherwise the right click is the plain `Move` the table already gives an unusable target.
- **Selection.** A unit that becomes hidden inside a foundation leaves the selection, as a unit loaded into a
  transport does (**verify** V-5 for the selection filter's key). A Drone returned by a cancel is not re-selected.
- **Feed.** `RaisesItself` gets one sentence. The new completion events use the existing "construction complete"
  sentence.
- **Media.** None new (Q0207 U-28). A foundation draws its row's existing `Constructing` media, whoever raises it.
  The Probe analogue draws no warp beam and the Drone analogue no morph. A look for either would need real media
  (charter §1.2) and is out of scope (§14 F-C4).

### D-12. Alternatives considered

| Alternative | Why not |
|---|---|
| The Drone morphs into the foundation in place, keeping its `EntityId` (the `CAbilMorph` machinery) | 5.0.14 keeps two units (`PeonHide`, `PeonKillFinish`): the cancel returns the same Drone with its own vitals, and a foundation id that was once a unit would break every structure index (`map.structures()` keys). The morph machinery would also need a unit→structure shape change it does not support |
| The construction model on the structure row | 5.0.14 puts it on the builder's ability (C3–C5). A structure in two factions' build lists (none today) would be ambiguous. The worker is the capability holder (charter §3.3) |
| Keep `can_construct` and add a separate rule field | Two fields that can disagree (a rule without the flag); one `Option` cannot |
| Count the hidden Drone's supply as a ledger term (like a morph increment) | Nothing would read it: the hidden Drone uses no supply in 5.0.14 (C9). Zeroing its capture keeps the ledger identity with no new term |
| Return the cancelled Drone at the foundation's edge on the exit ring (`production/exits.rs`) | 5.0.14 returns it where it stood. The footprint is free once the foundation is reaped, so the centre is legal. S-C4 guards the case where it is not |

---

## 5. What is published

- `RenderSnapshot` / `PlayerView` foundation records: `raises_itself: bool` (new); `housed: true` on a unit inside a
  foundation. Shields under construction now read the record (D-8).
- `GameCommandError::RaisesItself` and its feed sentence.
- `TaskEventKind::StructureCompleted` on self-raising foundations (D-9).

---

## 6. Determinism and checksum

- **New hashed state** (schema **88**, provisional; renumbered at WP2 to the next free number on its tree):
  `Construction::raising` (one tag byte), `consumed_builder` (presence, `EntityId`, `release` byte),
  `shields_per_tick` and `final_shields_residue` (`SimScalar` raw), and `Entity::inside_foundation` (presence,
  `EntityId`). The encoding follows the record's and the entity's existing field order, with each addition
  commented with its plan and decision (the house style of `checksum/encoding.rs`).
- **Goldens.** No golden script builds, so behaviour is unchanged, but every checkpoint moves because the entity
  encoding grows. WP2 re-records both fixtures for the schema only, with the **trace-identity proof**: a scratch
  build of the WP2 tree with the new fields unhashed and the schema at the previous number reproduces every recorded
  checksum. This is recorded in the fixtures' comment block and in As built. WP3 and WP4 add no hashed field and keep
  the goldens byte-identical (S-C1).
- **Order independence.** Laying, completion and the reap hook run in the task phase, the production phase and the
  reap, each walking entities in id order as today. The reap hook walks its retained list in id order. Movement-order
  rotations 0, 1 and 7 give identical checksums on the worlds of P-2 to P-8.
- **Throughput.** `note_self_driven` reads one record field instead of an archetype field. The reap hook is one
  O(N) pass, the cost `release_housed_harvesters` already pays. No benchmark scenario builds. WP3 reports the
  `64x64, 400` row.
- **wasm / dependencies:** none new. No float enters state: `build_vital_start` is converted by the loader's checked
  conversion, as in the Nydus plan.

---

## 7. Acceptance: principled properties (fixed before implementation)

Every property is a test in `crates/sim_core/tests/faction_construction_tests.rs` (new) unless another file is named.
Worlds are built through the public API on a flat map with the shipped catalog, with power and creep supplied where
the structure needs them. No value is fitted.

| # | Property |
|---|---|
| P-1 | **Terran unchanged.** `construction_lifecycle_tests.rs`, `extractor_wait_tests.rs` and `full_match_tests.rs` pass with no edit to an expectation. A SCV analogue's build has the same per-tick state hash before and after the plan (a recorded trace of 400 ticks, compared field by field except the new record fields) |
| P-2 | **Protoss release.** A Probe analogue ordered to build the Pylon analogue lays it on arrival, and its order ends on that tick. A Shift-queued `Harvest` behind it starts on the next task step. The foundation completes exactly `build_time_ticks` production phases after it is laid, with the Probe analogue elsewhere. Two Probe analogues ordered to the same foundation with `Construct` are refused `RaisesItself` |
| P-3 | **Protoss queue.** Two Shift-queued `Build`s on one Probe analogue lay two foundations, the second after a walk from the first. Both complete with no builder |
| P-4 | **Zerg consumed.** A Drone analogue ordered to build the Spawning Pool analogue on creep walks onto the site and lays it. On that tick it is hidden at the site's centre (`is_hidden`, absent from the spatial hash, not targetable by an enemy beside it), and the owner's `supply_used` falls by 1. The foundation completes after `build_time_ticks`, and on that tick the Drone analogue is gone from the world with no death event, no shatter visual and no kill credit. `supply_used` is unchanged at completion |
| P-5 | **Zerg cancel.** Cancelling the foundation halfway returns 75 % of the price. On that tick's reap the Drone analogue reappears at the site's centre, idle, with an empty queue and its life as at entry (U-25: plus its regeneration), and `supply_used` rises by 1. With the player at the cap (`supply_used == supply_max`), the cancel still returns it, and `supply_used` exceeds `supply_max` by 1 (the extractor trick, U-24) |
| P-6 | **Zerg destroyed.** A foundation killed by damage kills its hidden Drone analogue in the same reap. No unit appears, and the supply is released once only |
| P-7 | **Zerg obstruction.** The builder never obstructs its own site. Another friendly unit standing on the site makes the builder wait, and after `SITE_PATIENCE_TICKS` the order ends `SiteObstructed`, with the builder visible and its supply intact |
| P-8 | **Zerg queue.** Orders queued behind a Drone analogue's `Build` are dropped when it lays the foundation |
| P-9 | **Extractors.** The SCV analogue at its refinery analogue gathers at completion (existing test, unchanged). The Probe analogue laying the assimilator analogue walks away free and does not gather at completion. The Drone analogue laying the extractor analogue is consumed, and the extractor completes with no gatherer |
| P-10 | **Creep Tumor unchanged.** `creep_tumor_tests.rs` passes with no edit to an expectation. The only new observable is the completion event (D-9), asserted in a new case |
| P-11 | **Shields (B-350).** A Protoss foundation starts at a tenth of its life and of its shields (rounded as life is). After k worked ticks its shields equal start + k × `shields_per_tick`. Undamaged, it completes at exactly `max_shields`. Shield damage taken during construction is still missing at completion and regenerates afterwards at the row's rate. A Terran or Zerg foundation (no shields) is unaffected (`regeneration_tests.rs` passes unchanged) |
| P-12 | **Ledger.** `validate_supply_ledger` holds on every tick of P-4 to P-7 |
| P-13 | **Validation.** `BuilderOnStructure`, `ConsumedBuilderWithoutSupply` and `MaintainedFromCentre` are refused with their typed errors (catalog unit tests) |
| P-14 | **No identities.** C5 passes, and no rule names a faction or unit. `runtime_catalog_tests.rs` loads a catalog where the Probe and Drone analogues' specs are swapped, with no code change: the Probe analogue is then consumed and the Drone analogue released |
| P-15 | **Catalog values.** `catalog_reference_values_tests.rs` pins the three builder specs to C3–C5 |
| P-16 | **Determinism.** The trace-identity proof of §6 (WP2). Rotations 0, 1 and 7 give identical checksums on P-2 to P-8's worlds. The four builds agree (gate) |
| P-17 | **Client.** The card of a selected self-raising foundation lists Cancel and no Construct (`card.rs` unit test). A right click by a Probe analogue on a friendly Protoss foundation orders `Move`, and by a SCV analogue on a paused Terran foundation `Construct` (`context_order.rs` unit test). A hidden Drone analogue leaves the selection and is not in the drawn bubbles (`battle_pipeline` unit test on a synthetic snapshot) |

---

## 8. Worlds that move (predicted)

- **Matrix battles, golden behaviour, Horizon harness worlds, benchmarks:** none. A static probe at WP0
  (`~/scratch/plan-faction-construction/probe.sh`) re-confirms on the merged base that no scenario, golden script,
  matrix battle or benchmark issues `Build` or `PlaceStructure`. Goldens move for the schema only (§6).
- **Tests that build with a Protoss or Zerg worker** change expectations by design. The WP0 census lists them
  (expected: some of `power_tests`, `creep_placement_tests`, `creep_field_tests`, `footprint_flag_tests`,
  `death_spawn_tests`, `regeneration_tests`, `player_view_tests`, and the client's `commands/tests.rs`). Each edit is
  restated in the commit message with the rule that moved it (D-3, D-4 or D-8). An edit to a test that builds with
  the SCV analogue stops the build (S-C2).
- **The full match** plays the Terran analogue: unchanged (P-1).

---

## 9. Stop rules (fixed in advance)

| # | Stop when | Then |
|---|---|---|
| S-C1 | Any golden checkpoint moves in WP3 or WP4, or the trace-identity proof of WP2 fails | Stop. It is a bug of the build |
| S-C2 | A test whose builder is the SCV analogue needs an expectation changed | Stop. The Terran model must be byte-identical (D-7) |
| S-C3 | `validate_supply_ledger` fails on any tick of any test | Stop. D-4's supply transfer is wrong |
| S-C4 | A Drone analogue returned by a cancel overlaps a structure or unwalkable terrain | Stop. Record the case and amend D-4 (exit-ring placement, D-12) through the orchestrator |
| S-C5 | The Nydus WP1 defines `build_vital_start` other than as the fraction of life a foundation starts with | Stop WP4. The orchestrator amends D-8 so that one field serves both vitals |
| S-C6 | The client draws anything for a warp-in or a Drone's morph that is not existing media | Stop WP5 (charter §1.2) |
| S-C7 | A source read during the build contradicts a Q0207 default or a C row | Stop. The orchestrator amends Q0207 or this plan |
| S-C8 | WP2's tree has schema 88 taken | Take the next free number and record it in As built (common rule) |

---

## 10. Client consequences

- Card, right click, selection and feed (D-11).
- Bubbles of hidden units are already skipped (`fog.rs` reads `housed`). WP5 confirms this with one capture of a
  Drone analogue building, with the GPU lock per command and the capture in `~/scratch/faction-construction-build/`.
- The skirmish AI does not exist. Players build only through commands.

---

## 11. Work packages (commit order)

**Ordering.** WP0 and WP1 can start at once on `origin/main`. Neither takes a schema number, and WP1 changes no
behaviour or checksum. WP2 adds hashed state. It starts when the in-flight schema steps (spells-build 85,
cloak-thor-build 86, the Nydus build 87) have merged, or it renumbers at its own start (S-C8). WP4 reads the Nydus
WP1's `build_vital_start` if merged (D-8). WP1 may merge alone. WP2 to WP5 merge as one package, so `main` never
refuses a `Construct` the client still offers.

### WP0: records, research and base (XS; docs and scratch) — can start at once
- Register B-350 and B-351 in `DESIGN.md` §4 (§15) and restate B-62 (planned here).
- Run the probe of §8 and the census of tests that build with a Protoss or Zerg worker
  (`~/scratch/plan-faction-construction/census.sh`). Record both in `docs/evidence/2026-12-10-faction-construction.md`.
- Settle the **verify** items:
  - V-1: the Zerg price convention of C7. The catalog's prices are 5.0.14's data less the Drone's 50 for every Zerg
    row a Drone builds. Cancel refunds 75 % of the charged price.
  - V-2: C9 against a second source.
  - V-3: the interceptor dock's removal path, and the order of the cell release in the reap.
  - V-4: the footprint containment helper.
  - V-5: the client's and `PlayerView`'s filters for hidden units.
  - V-6: how the feed and alerts read a completion event.

### WP1: the builder spec (S; `sim_types`, `sim_core` catalog, `client` compile, data) — can start at once
- `BuilderSpec`, `PeonRule`, `BuildApproach`, the method `can_construct()`, validation and the three rows (D-1).
  Every call site is migrated (sim_core, client, tests). P-13, P-15. No behaviour change. The goldens and every test
  must stay byte-identical.

### WP2: the record and the Protoss release (M; `sim_core`) — after the schema steps
- `Raising`, `ConsumedBuilder` (unused until WP3) and the shield pair (zero until WP4) in the record. The schema
  step, with the goldens re-recorded under the trace-identity proof (§6). `note_self_driven` reads the record, and
  `raise_unattended_foundations` plus the completion event (D-2, D-9). D-3. The `RaisesItself` refusal (D-5). P-1,
  P-2, P-3, P-9 (Probe half), P-10, P-16 (trace identity).

### WP3: the consumed builder (L; `sim_core`)
- D-4 in full: approach, obstruction, laying, `inside_foundation`, `is_hidden`, supply, completion, cancel, the reap
  hook. P-4 to P-8, P-9 (Drone half), P-12, P-14, rotations, the throughput row.

### WP4: shields rise with construction (S; `sim_core`, data if the field is new; B-350)
- D-8. P-11.

### WP5: presentation and client (M; `sim_core` presentation, `sim_types` views, `client`)
- D-11: `raises_itself`, `housed` for units inside, card, right click, selection, feed. P-17. One capture.

### WP6: bookkeeping (XS; docs)
- As built. `DESIGN.md`: B-62 and B-350 fixed, and the Construction row restated with its evidence. This plan's README
  row, the evidence file.

Each building agent finishes with `git merge origin/main`, `cargo gate quick` and the targeted tests its WP names,
commits, and hands back. A verifier runs `cargo gate package` once on the package's final tree (Q0061).

---

## 12. File ownership

| File | WP | Change |
|---|---|---|
| `crates/sim_types/src/commands.rs` (`BuilderSpec`, `PeonRule`, `BuildApproach`, `can_construct()`), `lib.rs` | 1 | D-1 |
| `crates/sim_core/src/catalog.rs`, `catalog/validation.rs`, the catalog error enum | 1 | D-1 |
| `crates/sim_core/src/production/construction.rs` (record, `place_foundation`, `step_build`, `admit_construct`, `cancel_foundations`, `work_on_foundation`, `finish_structure`) | 2, 3, 4 | D-2 to D-5, D-8 |
| `crates/sim_core/src/production/placed.rs` (`raise_unattended_foundations`), `world/upkeep.rs` (`note_self_driven`) | 2 | D-2, D-9 |
| `crates/sim_core/src/entity.rs` (`inside_foundation`, `is_hidden`) | 3 | D-4 |
| `crates/sim_core/src/world.rs` (the reap hook's call), `production/construction.rs` or a new `production/consumed.rs` (`release_consumed_builders`) | 3 | D-4 |
| `crates/sim_core/src/economy/mod.rs` (`RaisesItself`), feed sentence | 2, 5 | D-5, D-11 |
| `crates/sim_core/src/checksum/encoding.rs`, `checksum.rs` (schema) | 2, 3 | §6 |
| `crates/sim_core/src/presentation` / snapshot and `PlayerView` builders; `crates/sim_types/src/snapshot.rs`, `player_view.rs` | 5 | D-11 |
| `assets/catalog/units.ron` (three builder specs), `structures.ron` (only if WP4 adds `build_vital_start`) | 1, 4 | data |
| `crates/sim_core/tests/faction_construction_tests.rs` (new), `runtime_catalog_tests.rs`, `catalog_reference_values_tests.rs`, `golden_replay*.ron`, the census's tests | 1–4 | §7, §8 |
| `crates/gate/suites.ron` (the construction rule gains `faction_construction_tests`) | 2 | path rule |
| `crates/client/src/battle_hud/card.rs`, `battle_input/context_order.rs`, `battle_pipeline/commands.rs`, the selection filter, the feed | 1, 5 | D-1 call sites, D-11 |
| `DESIGN.md`, this plan, `docs/plans/README.md`, `docs/evidence/2026-12-10-faction-construction.md` | 0, 6 | records |

---

## 13. Owner questions (filed)

- **[Q0207](../questions/open/0207-faction-construction-engine-details.md): five engine details of the Probe and the
  Drone that no data field states** (U-24 to U-28). Blocking: no; each default is one rule with its own test.
  - U-24: a building Drone's supply is freed when it starts, and a cancel returns it even above the cap (default, the
    extractor trick), or the cancel is refused at the cap.
  - U-25: the hidden Drone keeps regenerating (default), or its vitals freeze.
  - U-26: a Drone that dies with its unfinished building credits no one and has no death look (default), or it
    counts as a kill for the attacker.
  - U-27: a Probe is free as soon as the warp-in starts (default, `PeonMaintained 0`), with nothing to wait for.
  - U-28: no new media for the Probe's warp-in or the Drone's morph (default); the building's own constructing clip
    shows.

---

## 14. Out of scope and decisions recorded (Q0002)

| # | Item | Why | Brought back by |
|---|---|---|---|
| F-C1 | `PeonDisableCollision` (C3, C4): the builder's collision while it lays or works | What the flag switches off is not sourced; B-351 | A research note, then an amendment |
| F-C2 | `ConstructionMover Construction` and the SCV's fidget delays (C3) | Presentation of the working SCV; no gameplay effect | The construction look, if ever |
| F-C3 | Terran Halt (`HaltCmdButton`) as a card button | Calling the SCV away already pauses; a Halt button is a card change for the Terran model | A card plan |
| F-C4 | A warp-in look for Protoss foundations and a morph look for the Drone | Needs real media (charter §1.2), Q0207 U-28 | A media plan after the owner's answer |
| F-C5 | Repair of foundations, and the SCV's auto-repair | Repair is not modelled | Its own plan |
| F-C6 | Lift-off and add-ons | Not construction by a worker | Their own plans |
| D-r1 | The model on the builder, not the structure | D-12 | — |
| D-r2 | Hidden Drone via a link field, not by reusing `housed_in` | `housed_in` belongs to the gather walk (harvest code reads and clears it); a second meaning would couple two subsystems | — |
| D-r3 | The cancelled Drone returns at the centre | D-12; S-C4 guards it | — |

---

## 15. Bug rows (registered by WP0)

| ID | Deviation | Fixed by |
|---|---|---|
| B-62 (restated) | One construction model for every faction: the Probe and Drone analogues build as the SCV analogue does. 5.0.14's `ProtossBuild` has `PeonMaintained 0` (`liberty` AbilData:1923), so the Probe is free once the warp-in starts. `ZergBuild` has `PeonHide 1`, `PeonKillFinish 1`, `RangeIncludesBuilding 0` (:2193–2195), so the Drone becomes the building | WP2 (Protoss), WP3 (Zerg) |
| B-350 | A foundation starts with no shields and fills them at completion. 5.0.14's `CAbilBuildable` default starts shields at 0.1 (`VitalStartFactor Shields 0.1`, `core` AbilData:336), and they rise with construction | WP4 (D-8) |
| B-351 | (Unsourced.) `PeonDisableCollision 1` on `TerranBuild` and `ProtossBuild` (`liberty` AbilData:1168, :1922) is not modelled; what collision it removes, and when, is not sourced. Research item | Open, F-C1 |

---

## 16. Risks

- **The hidden link is a third kind of hidden unit.** Every reader of `is_hidden` gains it at once, which is the
  point. A reader that keys on `is_housed` or `is_loaded_in_transport` directly (the harvest walk, the transport
  reap) must not. WP3 greps both and lists each reader in the evidence file.
- **Supply above the cap** (P-5) is a state the ledger has never held. `validate_supply_ledger` must accept it, and
  training must stay refused while `supply_used > supply_max` (**verify** in WP3; 5.0.14 refuses training while over).
- **The creep path's migration** (D-2) touches a feature that has its own tests. P-10 keeps them unedited.
- **In-flight plans** touch `construction.rs`: the Nydus build (`build_vital_start`, `cancelable`) and the burrow build
  (hidden burrowed units). WP2 re-reads both diffs after its merge of `origin/main`.
- **Test churn.** Census tests that built with a Probe or Drone analogue and assumed the SCV model change
  expectations. Each change is tied to a D in its commit, and S-C2 guards the Terran ones.

---

## 17. Material (scratch, not committed)

- `~/scratch/plan-faction-construction/`: planning notes. WP0 adds `probe.sh`, `census.sh` and their outputs.
- `~/scratch/faction-construction-build/`: build logs and the WP5 capture.

## Amendment 1 (orchestrator, 2026-12-11): a consumed builder whose site centre cannot be walked on lays from the edge (WP3)

D-4 has a consumed builder (the Drone analogue) walk until its centre is inside the footprint. An extractor's site is
a gas node the builder cannot walk onto, so that walk can never end. **Decision (as built in WP3, evidence §3.1):**
when the site's centre cell is not walkable for the builder, it stops at the footprint's edge, within its normal
build reach. When it lays the foundation, it is set at the site's centre and hidden, as D-4 describes for every
consumed builder. This matches 5.0.14, where a Drone morphs into an Extractor from the geyser's edge. P-9's Drone
test pins the extractor case. Nothing changes for builder-raised foundations, so the SCV analogue is untouched (S-C2).

## As built (WP6, 2026-12-11; package gate pending)

Built on branch `faction-wp4` (worktree `.claude/worktrees/faction-wp4`): WP0 `7ca01f4a`, WP1 `1eb807ea`, WP2
`9079065c`, WP3 `a7e171d5` with Amendment 1 (`20132c3e`), WP4 `2c07faf3`, and WP5 with these records. Evidence:
[`2026-12-10-faction-construction`](../evidence/2026-12-10-faction-construction.md) §2 to §5.

- **D-1 to D-5, D-9 (WP1 to WP3).** As planned, with Amendment 1: a consumed builder whose site centre cannot be walked
  on (an extractor) lays from the edge and is set at the centre.
- **D-8 (WP4, B-350).** `build_vital_start` was not on `main` when WP4 ran, so WP4 added it with the Nydus build's
  definition word for word (`catalog/foundation.rs`); the evidence §4 says which side wins when the two meet.
- **D-11 (WP5).**
  - The snapshot publishes `housed` for a unit inside a foundation, so every client reader of `housed` (the fog pass,
    picking, the selection) hides it at once. `BubbleRenderInstance::raises_itself` is published beside
    `construction_hp_ratio`; a remembered image publishes `false`. `PlayerView` needed no change (V-5: it lists the
    viewer's own units with their bubble's flag).
  - **Right click.** `Construct` is offered only on a foundation its builders raise. A self-raising extractor is not
    waited at either: the D-6 row of plan `2026-12-03-worker-to-unfinished-extractor` reads "a builder worked at it",
    and no builder works at one that raises itself, so its right click is the plain move.
  - **Card.** It never offered `Construct`; P-17 pins Cancel alone on a foundation a released builder laid through
    the simulation.
  - **Orders.** The client's recipient filter (`can_receive_order`) refuses every hidden unit (`is_hidden`), not only
    the carried and the housed, matching the simulation's dropped recipients.
  - **Feed.** The `RaisesItself` sentence was added by WP2; the completion events use the existing sentence (V-6).
  - **Capture (§10): taken.** The shipped Drone analogue has no flipbook, so the client cannot present it (charter
    §1.2). The review child (`faction_construction_review_gpu_tests.rs`) gives the consumed rule to a worker row with
    media, as `creep_gpu_tests.rs` stages a creep source, under the `Player` profile, on the RX 580. Its first
    staging chose a site on the battle map's mesa, which no ramp climbs: the build ended `Unreachable` for the
    consumed builder as it does for a maintained one (the simulation was right; not a bug). The site is now one
    the builder reaches without crossing a cliff (evidence §5.2).
- **Merge of the Nydus build (`nydus-wp4` `06402829`).** Both features kept whole; Nydus's `catalog/foundation.rs` is
  taken (it carries WP4's `build_vital_start`), schema 88 now follows Nydus's 87, and the goldens and pins are
  re-recorded at 88 with the trace-identity proof (evidence §6). The `64x64, 400` row is measured by callgrind
  instruction counts (evidence §6.3): per tick 84,099,054 base, 84,149,686 head, +0.06 %, under the bar
  head ≤ base × 1.05: pass. The cloak/Thor schema (86) arrives with the next merge round; the package gate runs on
  that tree.
- **Merge of Nydus on cloak/Thor (`nydus-wp4` `84bd3bd8`: cloak/Thor `0299dc34` at 86, `origin/main` `f133fb64`,
  Nydus at 87).** Both sides kept whole (evidence §7): the catalog error's doc names both new causes, the schema
  history keeps 86 and 87 below 88, and a client test fixture gains the new `raises_itself` field. Trace-identity
  probe: faction's hashed state unhashed at 87 reproduces every `nydus-wp4` golden and pin, native debug and release.
  Re-recorded at 88: `golden_replay` and `golden_replay_coven` take new lists (cloak/Thor's behaviour moves them, as at
  87); `golden_replay_orders` and the 15 pins keep the previous 88 values. The package gate runs on this tree.
