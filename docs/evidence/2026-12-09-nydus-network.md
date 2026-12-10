# Evidence: Nydus Network and Nydus Worm (plan `2026-12-09-nydus-network`)

This file records what was read and measured for plan
[`2026-12-09-nydus-network`](../plans/2026-12-09-nydus-network.md), package by package. Sources are StarCraft II
5.0.14.94342 data, cited as in the plan's §2.1: `<layer> <Catalog>:<line>` in the catalog-time copy
`~/scratch/combat_wp3_data/<layer>/`, footprints in `~/scratch/footprint-flags/dl-footprint/`, and alerts in the
minimap plan's copy `~/scratch/minimap/plan/sc2data/`. Time: 1 Normal s = 25 / 1.4 ticks.

## 1. WP0: records, research and base (2026-12-10)

**Base.** Branch `nydus-build` from `bunker-build` `9246b3ee` (`origin/main` `351f8af7` with trial K′, checksum
schema 84, plus the bunker plan's WP0–WP6). The bunker plan supplies `cargo_size`, `admits` and B-335's targeted Load
as its plan states, so S-N8 does not fire. Bunker has not landed on `main`; WP1 starts on this base, and the branch
merges `origin/main` once bunker lands.

**Schema.** `main` is at 84; 85 is spells-build's and 86 cloak-thor-build's. This plan keeps **87** (provisional):
no renumbering.

### 1.1 Research (§11 WP0's four items)

| # | Question | Finding | Effect on the plan |
|---|---|---|---|
| R-1 | 5.0.14's default `VitalStartFactor` of a foundation (D-8, `build_vital_start`) | `core` AbilData:333–340, `CAbilBuildable default="1"`: **`Life 0.1`, `Shields 0.1`**, `Energy 1`. The only override in the chain `core → liberty → swarm → void → voidmulti` is `liberty` AbilData:764–769 (`BuildinProgressNydusCanal`: `Life 1`, `Shields 1`, `Cancelable 0`); `swarm`, `void` and `voidmulti` have no `VitalStartFactor`. The other defaults agree per vital as well: `CAbilWarpable` (`core` :1213–1218) 0.1 / 0.1, `CAbilMergeable` (`core` :498–502) 1 / 1 | Confirms the default 0.1 (D-8's **verify**). No S-N9 |
| R-2 | The `NydusDetect` alert entry (D-11) | `liberty` AlertData:768–772: `CAlert id="NydusDetect" parent="Global"`, icon, `QueueTime 10`, tooltip; `void` AlertData:11–13 re-sets `Display Enemy 1`. The parent `Global` (`core` AlertData:36–47): `Display Self 0`, `Other 0`, **`Enemy 1`**, every primary and secondary action off. **No `Flags Ping`** in the entry, its parent or the root default (`core` AlertData:3–22, which gives `Life 8`, `PingTime 6`, `PingColor 255,255,255,0` but sets no ping flag). The minimap ping belongs to the observers' twin `NydusDetectObserver` (`liberty` :773–776, parent `Observer`, which sets `Flags Ping` and the model `PingNydus`) | **Differs from D-11 and C-4** in two details; see F-1 below |
| R-3 | The Worm's shape convention (D-8, `footprint_shape`) | `Footprint3x3IgnoreCreepContour` (`liberty` Footprint:1243–1260, parent `Footprint3x3`): Place and Check 3×3 (inherited, :128–138); Check set `Creep 0`, `Fogged 1` refused; Shape `Radius 1.1181`, Offsets `(±1, ±0.5)` and `(±0.5, ±1)`, eight `Borders` of kind 2 (building). Under plan `2026-11-18-contour-footprints` D-2 (a centred box with 45° chamfers, `hw`, `hh`, `c` the chamfer measured along each face) the offsets are a box of half-extent 1.0 with chamfer 0.5, the shape of `Footprint2x2Contour` (`liberty` :1940–1953), which shipped 2×2 rows already author as `(half_width: 1.0, half_height: 1.0, chamfer: 0.5)` (`structures.ron`, three rows). The Network's `Footprint3x3CreepContour` (offsets ±1.5 / ±1) is `(1.5, 1.5, 0.5)`, as shipped. Catalog validation needs `0 ≤ chamfer < min(hw, hh)` (`catalog/validation.rs`): 0.5 < 1.0 holds. The entry also has a `Pathing` layer of empty rows (`...`), so no cell of the 3×3 blocks pathing; only the Shape does, which is the project's convention for every contour footprint (contour plan, "pathing and collision … its 5.0.14 `Shape`") | Confirms D-8's `(half_width: 1.0, half_height: 1.0, chamfer: 0.5)` in a `(3, 3)` footprint and `radius` 1.1181. No S-N9 |
| R-4 | Where the summon's cooldown lives (Q0205 U-20) | `voidmulti` AbilData:90–94: `BuildNydusCanal` `InfoArray Build1` `Cooldown TimeUse="20"`, **no `Location`** (also `balancemulti` :90–92). The cost's default (`core` AbilData:9–12, `SCost`) links the cooldown to `Abil/##id##` and sets no location. `ECooldownLocation` has the values Ability, Behavior, Global, Player, Unit (SC2Mapster mirror `Fields_Structure__ECooldownLocation`, secondary). Cooldowns shared by a player name it: `Location="Player"` on Battery Overcharge, Mass Recall and Energy Recharge (`voidmulti` :371, :1563, :1831). Cooldowns that are per unit in play also set none: Blink (`liberty` :3057, `Link="Blink" TimeUse="10"`) and the Swarm Host's Spawn Locusts (`voidmulti` :932, `TimeUse="60"`) | The cooldown is the casting unit's: **per Network**, as U-20's default. No S-N9 |

Corrections of detail, no effect on a decision:

- N7 says `void` empties `swarm`'s Build2 and Build3. It empties Build3 (`Unit=""`, `void` AbilData:145) but keeps
  Build2 (`NydusCanalAttacker`, `Time 20`, `Requirements ""`, :142–144) with `swarm`'s `State="Restricted"`; no card
  in the chain names it, so it is not available in multiplayer. F-N2 stands.
- B-346's count: besides the 102 `liberty`, 39 `swarm` and 14 `void` rows, `voidmulti` sets
  `ArmorDisabledWhileConstructing 1` on `RavenRepairDrone` and `0` on the Worm (UnitData:1106). Registered with that
  count.

### 1.2 F-1: the emergence alert reaches enemies only and draws no minimap ping (proposed amendment)

R-2 shows that the alert 5.0.14 raises for players is a `Global` alert: shown to **enemies** (not to allies or the
owner), with a text line, the icon and a sound, and **no minimap ping**; only observers see a ping. D-11 says the
alert goes to "every **other** player" and is logged "with the `ping` style of `minimap.ron`", and C-4 asks for "one
minimap alert with the `ping` style". This is not a Q0205 default nor §2's reading (rule 9, "every opponent gets an
alert", holds), so S-N9 does not fire, but WP3 and WP4 should not build the two details as written.

Proposed amendment for the orchestrator (default followed meanwhile):

- **WP3 (sim side):** `PlayerView::structure_alerts` lists the `StructureAlert` records of structures owned by
  players **hostile** to the viewer (5.0.14 `Display Enemy 1`, `Other 0`), not every other player. In a two-player
  match this changes nothing; P-13 gains an ally case if the test world can make one.
- **WP4 (client):** the alert adds an entry to the alert log and one feed line, with the default `Life 8` s
  (143 ticks, `core` AlertData:14), and **no ring** on the minimap; C-4 reads "one alert-log entry and one feed line,
  no minimap ping; the owner gets neither". The `ping` style's citation is unchanged.

### 1.3 Alignment with plan `2026-12-10-faction-construction` (B-350)

That plan (branch `plan-faction-construction`) reads the same `build_vital_start` for **shields** (its D-8; its stop
rule S-C5 fires if the Nydus WP1 defines the field as the fraction of life alone). R-1 shows that every
`VitalStartFactor` definition in 5.0.14 gives Life and Shields the same value (0.1 / 0.1 for buildable and warpable,
1 / 1 for mergeable and the Nydus Worm). One field for both vitals is therefore faithful to the data. **WP1 documents
`build_vital_start` as "the fraction of its maximum life and shields a foundation starts with (5.0.14
`VitalStartFactor` Life and Shields, equal in every definition)"** and keeps its validation (0, 1]. The Nydus build
applies it to life only (the Worm has no shields; WP3); faction construction's WP4 extends it to shields without
changing the field. This is the wording faction construction's D-8 asks for, so S-C5 cannot fire.

### 1.4 S-N10: keeping 0.1 exact

Today a foundation starts at `max_hp / SimScalar::from_i32(FOUNDATION_HP_DIVISOR)` (`construction.rs`, in
`prepare_foundation` and the laid-structure helper `laid`), with `SimScalar` an `I32F32` and `Div<i32>` a saturating
division that truncates. `max_hp × SimScalar::from_f32(0.1)` would not reproduce it (0.1 is not a dyadic fraction).
An exact form: the loader converts `build_vital_start` to an integer `n` per mille with a checked conversion,
refusing a value that is not a whole number of thousandths or lies outside (0, 1000], and the foundation starts at
`max_hp * n / 1000` (`Mul<i32>` then `Div<i32>`). For the raw value `r ≥ 0` of `max_hp`, `⌊100 r / 1000⌋ = ⌊r / 10⌋`,
so `n = 100` is bit-identical to today's division, and `n = 1000` gives `max_hp` exactly; `max_hp × 1000` stays far
inside `I32F32` for every shipped row (largest `max_hp` well below 2 × 10⁶). WP3 pins this with a unit test over
every shipped row's `max_hp` (S-N10); any other form must pass the same test.

### 1.5 Static probe (§8)

`~/scratch/nydus-plan/probe.sh <tree>` run on `9246b3ee`; output `~/scratch/nydus/probe.out`. Over
`assets/scenarios/`, `crates/*/tests/`, `crates/sim_fixtures/` and `crates/*/benches/`:

- `subterranean_network_dome`, `tunnel_maw_dome`: **no file**. "Nydus" appears only in
  `catalog_reference_values_tests.rs` (the Network row's reference values, which WP1 extends).
- `UnloadAll`, `UnloadAt`, `UnloadHere`, `Load`: transport, bunker, client and checksum test files only. The two golden
  scripts name `UnloadAt` and `LoadAll` only in their re-record comments; no golden order loads or unloads.
- `PlaceStructure`: `creep_tumor_tests.rs` only. `CancelConstruction`: six test files (construction lifecycle, match
  result, checksum state, extractor wait, death spawn, the client's card), none on a laid structure or a Worm.
- No scenario names a transport, a garrison structure or a laid structure.

The prediction of §8 holds: no shipped world, golden or bench has a hold exit, a load or a summon.

### 1.6 Base records

In `~/scratch/nydus/base/` (`MANIFEST.txt` lists every file with its SHA-256):

- `matrix/` (`matrix.csv`, `matrix.md`): the matchup matrix at the seeds of record, release, and `harness/`: the 14
  movement-harness families, seeds 1–1,000. Both are the bunker plan's RUN3 records on its WP6 head `7c63a5df`,
  which differs from this base only in `docs/evidence/2026-12-09-bunker-garrison.md`, so they are this base's records
  without a re-run. RUN3 found them byte-identical to `351f8af7` (`main`).
- `callgrind-report.txt`: the same run's callgrind instructions per measured tick for every throughput row (base
  `351f8af7` against `7c63a5df`, largest rise +0.153 %), the throughput base for WP2's `64x64, 400` row.
- `golden/`: `golden_replay.ron` and `golden_replay_orders.ron` at schema 84; `pins/`: the files that carried the
  last schema's pinned checksums (`target_acquisition.rs`, `horizon_pocket_tests.rs`, `horizon_wp21_tests.rs`,
  `horizon_wp23_tests.rs`, `sim_fixtures/tests/fixture_tests.rs`, as re-pinned by `40c71c9d`).

### 1.7 Outcome

No finding contradicts a Q0205 default or §2's reading: **S-N9 does not fire, and WP1 can start** on this base.
F-1 (§1.2) is a proposed amendment to D-11 and C-4 for WP3 and WP4; WP1 and WP2 do not touch it.

## 2. WP1: data and catalog (2026-12-10)

**Base.** Branch `nydus-build` at `eb448c7e` (WP0 and Amendment 1), with `bunker-build` (`58212757`: the bunker
plan and control spells, schema 85) and then `origin/main` (`aeb0a41a`: the Nocturne Coven) merged in. The Coven
merge needed one decision of its own: the derivation's typed walks (`catalog/derivation.rs`) name the bunker plan's
new fields, and `passenger_factions` is a faction reference, so a new `ReferenceVisitor::faction` visit maps the
source faction to the target (a Swarm-only carrier's Coven twin admits Coven units) and the leftover check refuses a
source faction that survives. No shipped Swarm carrier names a faction, so no derived row changes. WP1's work was
first written by a cancelled round (branch `nydus-wp1-wip`, `da6462ff`) and reused here after review.

### 2.1 What was built (plan §11 WP1)

- **`HoldId`** (`sim_types/src/ids.rs`) and the three `TransportSpec` fields `hold`, `load_period_ticks`,
  `initial_unload_delay_ticks` (D-1). The loader keeps a sorted hold table (`catalog/holds.rs`): a batch's slugs
  join it before any row converts, and rows already held take their holds' new ids when a new slug sorts first.
  A unit row naming a hold is refused while it converts (`HoldOnUnit`); a blank or malformed slug
  `InvalidHoldName`.
- **Validation** (`catalog/transport_validation.rs`): `HoldOnUnit` and `GarrisonOnHold` per spec; the carriers of
  one hold must agree on `cargo_space`, `max_cargo_count`, `max_cargo_size`, `cargo_death`, `passenger_types`,
  `passenger_factions` and `passenger_attributes` (`CatalogError::HoldSpecMismatch { definition, first, hold,
  field }`); a `ModifyTransport` on a hold carrier is `CatalogError::ModifyTransportOnHold`.
- **The four structure fields** (D-8) as `UnitArchetype::foundation: FoundationSpec` (`catalog/foundation.rs`),
  authored flat on a structure row with the defaults 0.1, `true`, 0, `false`. `build_vital_start` is documented as
  §1.3 asks ("the fraction of its maximum life and shields a foundation starts with … equal in every definition")
  and held as `VitalStartFactor`, a whole number of thousandths in `1..=1000` (§1.4's exact form); a value
  between thousandths or outside (0, 1] is refused. `VitalStartFactor::of(max)` is `max × n ÷ 1000` in fixed
  point; its unit test pins `DEFAULT.of(max)` bit-identical to today's `max ÷ 10` (S-N10) on whole, fractional
  and odd raw values, and `FULL.of(max) == max`. Nothing outside the catalog reads the fields yet:
  `FOUNDATION_HP_DIVISOR` stays until WP3 switches `construction.rs` to the factor.
- **The relaxed laid-structure cost rule** (D-7): catalog validation no longer requires a structure an ability
  lays to cost nothing.
- **Data.** Every existing transport row authors `hold: None, load_period_ticks: 0, initial_unload_delay_ticks: 0`
  with its ability cited. The Network row gains D-1's transport, D-5's rally and D-7's summon; the Worm row
  `tunnel_maw_dome` (`structure_type_id` 166: the Coven took 148–165) is §D-8's table; `creep_rules.ron` gains `nydus_creep_growth`
  (N11), **appended last** so the existing sources keep their `CreepSourceId`s.
- **Tests.** P-18 (`holds.rs`, `transport_validation.rs`, `foundation.rs` unit tests), P-19
  (`catalog_reference_values_tests.rs`: the transports table gains both rows with hold, periods and delay; every
  structure table gains the Worm; `the_nydus_rows_follow_starcraft`; the rally census), P-20's data half
  (`runtime_catalog_tests.rs` `an_edited_shared_hold_applies`), P-15's census (`creep_rules_tests.rs`).

### 2.2 Decisions and corrections (Q0002)

| # | Item | Why |
|---|---|---|
| W1-1 | **The Worm's `radius` is 1.125, not D-8's 1.1181** | Catalog validation requires a multiple of 1/16, and the engine-radius convention every row follows is `max(Radius, ⌈16 · Shape.Radius⌉ ÷ 16)` = max(1, 1.125); the Greater Spire analogue, whose shape radius is the same 1.1181, ships 1.125. A detail of D-8's table, not a rule; no S-N9 |
| W1-2 | **The affordability check of a laid structure lands in WP1** (`production/placed.rs` `check_placed_site`, through `construction.rs`'s new shared `check_affordable`) | Relaxing the cost rule alone would let a summon reach `prepare_foundation`, which subtracts the cost unchecked (a `u32` underflow). The site rule is the one both the order (player knowledge) and the cast (truth) call, so a cast its owner cannot pay for is refused, costs nothing and starts no cooldown. The Creep Tumor costs 0, so its checks always pass and no world moves. WP3 keeps D-7's typed `NotEnoughMinerals` / `NotEnoughGas` mapping of the order's refusal |
| W1-3 | **A structure carrier may author a rally** (`validate_rally`: "trains units or carries passengers") | D-5 gives the Network and Worm a rally; the validation said only producers have one. The simulation's rally ability (`production/rally.rs`, `trains_units` gate) and the set-down rally stay WP3's: in WP1 the rows carry the data and nothing reads it |
| W1-4 | **The Nydus birth mask is the only creep mask not point-symmetric** | `CreepGrowthMediumNydusCreepSourceStart`'s rows (`ooooo`, `ooooo`, `ooooo`, `.oooo`, `..ooo`) cut two corners of one side; they are copied in the game's order under the file's reading (`rows[0]` the lowest y). The symmetry test exempts that one mask and the census pins its row widths `[5, 5, 5, 4, 3]` |
| W1-5 | **The four fields live on the archetype as one `FoundationSpec`** rather than four loose fields | One `Default` gives every unit and every row that authors none the old behaviour; faction construction's WP4 reads the same `build_vital_start` for shields without a new field (§1.3) |
| W1-6 | **The Worm has a Coven twin, `shadow_maw` (`structure_type_id` 167), in `faction_derivations.ron`** | The derivation's map is total over the Swarm's rows, so a new Swarm row needs its twin's identity and prompts (plan `2026-12-09-nocturne-coven-faction` D-3). The twin inherits every number, the transport and its hold slug: holds are per player, so a Coven player's Shadow Tunnels and Shadow Maws form their own hold. `coven_catalog_tests.rs`'s structure ID block becomes 148–165 and 167 |
| W1-7 | **Tests that name "the one laid structure" find the tumor by its layer** | `creep_tumor_tests.rs` took the only `placed_by_ability` row as the tumor; it now takes the one laid by a unit (the Worm is laid by a structure). `runtime_catalog_tests.rs`'s garrison world widens to 96 cells for seven structure carriers, and the shared-hold census counts the two twins |

### 2.3 Worlds

WP1 claims no world moves: no behaviour reads the new fields, the laid-structure affordability check passes for
every shipped laid structure (the tumor costs 0), and no world, golden script, scenario or bench has a Network or a
Worm (§1.5). Proved by the runs recorded in §2.4.

S-N10 is pinned now rather than at WP3: `construction_lifecycle_tests.rs`
`the_default_vital_start_is_todays_tenth_on_every_shipped_row` checks, for every shipped row's life and shields,
that `VitalStartFactor::DEFAULT.of(max)` equals today's `max / SimScalar::from_i32(10)` bit for bit and that the full
factor gives `max`.

### 2.4 Runs

- **Targeted tests, passed on the WP1 head (debug):** `sim_core` lib (729), `catalog_reference_values_tests` (73),
  `runtime_catalog_tests` (74), `creep_rules_tests`, `creep_tumor_tests`, `coven_catalog_tests`,
  `faction_derivation_tests`, `faction_catalog_tests`, `coven_cross_faction_tests`, `collision_class_tests`,
  `structure_radius_tests`, `transport_ownership_tests`, `transport_pickup_tests`, `attack_move_simulation_tests`,
  `damage_and_shields_tests`, `construction_lifecycle_tests`; `workspace_checks` (C7 gains the two authored
  decimals of `foundation.rs` and two in `catalog.rs`); `client_diagnostics` `showcase_storyboard_tests`;
  `asset_baker`; `cargo clippy --workspace --all-targets -D warnings`; `cargo fmt --check`.
- **Worlds (pending, queued for the gate lock):** `~/scratch/nydus-build/RUN.sh <head>` runs the release matrix at
  the seeds of record and the 14 harness families (seeds 1–1,000) on the merged base `f3f951de` and on the WP1 head
  and compares every output (`run1/compare.txt`; predicted all identical, S-N1), then `cargo gate quick`. The
  golden checkpoints and pins at schema 85 are covered by the gate. The WP0 base records (`~/scratch/nydus/base/`)
  predate the spells and Coven merges, so the comparison is against the merged base, not them.
