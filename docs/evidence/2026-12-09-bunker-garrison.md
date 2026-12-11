# Evidence: the Bunker garrison (B-309 F-A1, B-64, B-334 to B-337)

Plan: [`docs/plans/2026-12-09-bunker-garrison.md`](../plans/2026-12-09-bunker-garrison.md). Built on branch
`bunker-build` from `main` `3d0121e5` (checksum schema 83 with liberator-build merged; this plan takes no schema
number), 2026-12-09, on the shared VM. Scratch material lives under `~/scratch/bunker-plan/` (`probe.sh` and
`probe.out` the static probe, `census.py` the cargo-size census) and `~/scratch/bunker-build/` (`RUN.sh` and
`STATE.md` the heavy records, test logs); never committed.

## 1. WP0: the static probe (plan §8)

`~/scratch/bunker-plan/probe.sh` on `3d0121e5`:

```text
== carriers in the catalog
assets/catalog/structures.ron:81:            transport: Some((      (foundry_core_dome)
assets/catalog/structures.ron:260:            transport: Some((     (planetary_bulwark_dome)
assets/catalog/units.ron:1584:                transport: Some((    (repair_shuttle)
assets/catalog/units.ron:2996:                transport: Some((    (phase_prism_saucer)
assets/catalog/units.ron:5603:                transport: Some((    (amber_ferry_dome)
== bunker, carrier slugs and transport orders per golden, matrix, scenario, bench, sandbox and harness file
bunker_or_neosteel=0 carrier=2 transport_order=3 crates/sim_core/tests/fixtures/golden_replay.ron
bunker_or_neosteel=0 carrier=0 transport_order=3 crates/sim_core/tests/fixtures/golden_replay_orders.ron
bunker_or_neosteel=0 carrier=0 transport_order=2 crates/sim_core/benches/throughput.rs
bunker_or_neosteel=0 carrier=0 transport_order=1 crates/client_diagnostics/src/frame_budget/series.rs
```

Every hit is inert: the golden scripts' transport hits are re-record comments about the `LoadUnit`, `UnloadAt`
and `LoadAll` tags; their carrier hits are the two players' starting Command Center analogues, which nothing
loads; the bench's are the struct names `SquadLoad` and `SpellLoad`; the diagnostics hit is a table header.
No scenario, golden script, matrix battle, harness world or benchmark spawns `fortress_bunker_dome`, researches
Neosteel Armor or issues a load or unload. Outside the transport plumbing only the client's card, right click
and command pipeline issue transport orders; the skirmish AI issues none. So no shipped world can reach a
garrison, a load or a cargo size, and plan §8's prediction stands: **no world moves** (S-B1).

## 2. WP0: the cargo-size census (D-2, S-B2)

`~/scratch/bunker-plan/census.py` reads `CUnit` `CargoSize` through every layer (`core`, `liberty`,
`libertymulti`, `swarm`, `swarmmulti`, `void`, `voidmulti`, `balancemulti`), later layers overriding, following
`parent` links; the `core` `CUnit` default sets none. "—" is none set in any layer.

| Analogue (5.0.14 id) | `CargoSize` | Source | Supply rule before | Walks? |
|---|---|---|---|---|
| SCV | 1 | `liberty` UnitData:4746 | 1 | yes |
| Marine | 1 | :4840 | 1 | yes |
| Roach | 2 | :7198 | 2 | yes |
| Zealot | 2 | :3188 | 2 | yes |
| Siege Tank (`SiegeTank`; `SiegeTankSieged` —, immobile) | **4** | :5097 | 3 | yes |
| Phoenix | — | | 2 | no (air) |
| Marauder | 2 | :10983 | 2 | yes |
| Reaper | 1 | :4913 | 1 | yes |
| Ghost | **2** | :5008 (`Food -3`, `voidmulti` :603) | 3 | yes |
| Hellion | 2 | :11571 | 2 | yes |
| Thor (`Thor`, `ThorAP` :5353 alike) | **8** | :5269 | 6 | yes |
| Viking (`VikingAssault`; `VikingFighter` —, air) | 2 | :6789 | 2 | landed only |
| Medivac, Liberator, Banshee, Raven | — | | 2, 3, 3, 2 | no (air) |
| Probe | 1 | :3086 | 1 | yes |
| Stalker, Sentry, High Templar, Dark Templar | 2 | :3976, :11312, :3269, :3363 | 2 | yes |
| Adept | 2 | `void` UnitData:3234 | 2 | yes |
| Immortal | 4 | :10747 | 4 | yes |
| Colossus | **8** | :4050 | 6 | yes |
| Observer, Warp Prism, Void Ray, Carrier, Interceptor | — | | | no (air) |
| Drone | 1 | :7051 | 1 | yes |
| Zergling | 1 | :7565 | 1 (0.5 rounded up) | yes |
| Baneling | **2** | :9323 | 1 (0.5 rounded up) | yes |
| Ravager | **4** | :1020 | 3 | yes |
| Hydralisk | 2 | :7686 | 2 | yes |
| Lurker (`LurkerMP`) | **4** | :742 | 3 | unburrowed |
| Mutalisk, Corruptor, Brood Lord, Viper, Overlord, Overlord Transport | — | | | no (air) |
| Ultralisk | **8** | :8025 | 6 | yes |
| Queen, Infestor | 2 | :11430, :10072 | 2 | yes |
| Broodling (parent `BroodlingDefault` —) | **—** | | 1 (0 supply, at least 1) | **yes** |
| Larva | **—** | | 1 | wanders (B-298) |
| Ravager Cocoon, Baneling Cocoon, Lurker Egg, Brood Lord Cocoon, Transport Overlord Cocoon, Egg | — | | | no (immobile or air) |

Bold marks a value that differs from the supply rule. The largest is 8 (Thor, Colossus, Ultralisk), so D-2's
bound `cargo_size ≤ 8` holds; every carrier's `max_cargo_size` (8, 8, 8 and the Command Center's 1) is unchanged.

**S-B2 fires, literally.** Two units that the supply rule let board have no 5.0.14 `CargoSize`: the Broodling
analogue (`brood_mite`, a mobile ground walker any player can select, so an air carrier would take it) and the
Larva analogue (`grove_larva`, if any admission path reaches it). In 5.0.14 a unit with no cargo size cannot be
loaded, so the data say "no carrier takes them". D-2's own rule ("a unit whose counterpart sets none authors 0")
already gives that answer, so the build proceeds on it (0, `NotCargo`) and proposes the question in the hand-back
rather than stopping (the binding agent rules: propose a question with a default and keep working on it). The
Broodling's timed life makes loading it of no practical use either way.

## 3. WP0: the plan's **verify** items

- **D-5 (facing helper).** No movement-phase "standing-attacker facing step" exists on this tree. Every entity,
  cargo included, gets its stationary hull budget each tick (`SimWorld::reset_hull_turn_budgets`), and the weapon
  step turns the hull: `combat.rs` `step_ready_weapon` slews toward the target at swing start (`slew_towards`,
  under `Mandate::may_slew`), and `face_target_between_shots` turns a hull between shots only under an attack order
  when `Entity::hull_aimed_by_weapon()` (`is_on_hold() || is_immobile`). So WP3's facing work is: admit
  `fires_from_cargo` in `steps_weapon` (D-5 already says so) and in `hull_aimed_by_weapon`; the movement phase needs
  no change. The orchestrator should amend D-5's facing bullet before WP3 (S-B7's spirit).
- **D-6 (overclock on a loaded unit).** `SimWorld::apply_world_overclock` (`world/abilities.rs`) returns
  `Ok(false)` for an actor that `is_hidden()`, and a loaded unit is hidden: today Stim does **not** apply to a
  loaded unit. WP4's Stim redirect must admit `fires_from_cargo` there (`!is_hidden() || fires_from_cargo()`).
- **D-7 (contact gap).** Analytic check: the Bunker analogue's contour is a 3×3 box with chamfer 0.5, whose
  farthest points (the chamfer ends, (1.5, 1.0)) lie 1.803 from the centre, below the engine radius 1.8125 that
  `within_boarding_reach` uses. A passenger touching the contour anywhere has a centre distance of at most
  1.803 + its radius, inside 1.8125 + its radius + `load_range 0`. Boarding at `Range 0` therefore holds if the
  depot-style approach reaches contact to within 0.0095 at a chamfer end (0.3125 on a face). The walk itself is
  WP2's measurement (S-B3).
- **G11 (Neosteel Frame).** `liberty` UnitData's Engineering Bay card (from :5954) lists 13 buttons; index 6 is
  `ResearchNeosteelFrame` (Research6). `voidmulti` UnitData:530–543 rewrites indices 6 to 11 (6 becomes
  `UpgradeBuildingArmorLevel1`, 7 Hi-Sec, 8–10 infantry armour, 11 `SelectBuilder`) and removes index 12. So the
  Neosteel Frame button is overwritten at index 6 (not the removed index 12, which was the old list's last
  button); either way it is not on the multiplayer card, and G11's conclusion stands: only Neosteel Armor's +2/+2
  applies.

## 4. WP1: cargo size is data (D-2, B-64)

- `UnitArchetype::cargo_size` (`u32`, required in every unit row, authored per §2 with its source), `0` on every
  structure (a structure row authoring one is refused at load, naming `cargo_size`), at most
  `catalog::MAX_CARGO_SIZE` (8) or refused at load.
- `transport/orders.rs`: a passenger's slots are its archetype's `cargo_size`; `passenger_slots_of` (the supply
  rule) is removed. `GameCommandError::NotCargo { carrier, passenger }` refuses a unit of size 0, after the passenger
  list and before the size rule, at admission, Load All's call-in, the carrier's pickup and the door; the client's
  feed reads "that unit cannot be carried".
- Tests: `transport::orders` unit tests (every shipped walker's slots equal its `cargo_size`; `NotCargo` and the
  order of the three refusals), `runtime_catalog_tests` `cargo_size_is_read_at_run_time` (the first unit row
  authored 0 is refused `NotCargo` by every carrier of the catalog, mobile or structure, with no recompilation; 9
  and a structure's `cargo_size` refused at load), `catalog_reference_values_tests`
  `b64_unit_cargo_sizes_follow_starcraft` (all 52 unit rows against §2) and `no_structure_is_cargo`.
- No hashed state changes (the catalog is not hashed). Prediction: every golden checkpoint and pinned checksum
  byte-identical; matrix and harness byte-identical (no shipped world loads anything, §1). The heavy records are
  `~/scratch/bunker-build/RUN.sh`.

## 5. WP2 and WP3: the spec, the Bunker row and garrison fire (D-1, D-3 to D-5, D-7, D-9, D-10; Amendments 1, 2)

Built on `bunker-build` after merging `origin/main` (`351f8af7`, trial K′ included; merge `435b8a00`).

- **WP2, the spec.** `sim_types::GarrisonSpec`; `TransportSpec` gains `passenger_factions`, `passenger_attributes`
  and `garrison`; `accepts` is replaced by `admits(kind, faction, attributes)`, which the simulation reads through
  `SimWorld::spec_admits` (admission, the door, Load All, the morph check). Loader: faction slugs resolve against
  `factions.ron` (an unknown one is `TransportRefusal::UnknownPassengerFaction`), attributes are authored by name.
  Validation: `GarrisonOnUnit` (a garrison only on a structure) and `NegativeRangeBonus`. Every transport row
  authors the three fields; the Bunker row is §2.1 G1–G9's; Neosteel Armor gains the Bunker's +2/+2 (G11).
- **WP2, the card's Load (D-7, B-335).** `admit_load_unit` admits a structure carrier: when only structure carriers
  take the order, the passenger gets a non-queued `Load` to the first of them in id order and walks in (receipt 1);
  a mobile carrier in the same selection takes precedence and pursues as before. S-B3 did not fire: a Marine
  analogue sent from 6√2 away boards at `Range 0` under rotations 0, 1 and 7 (`garrison_tests`).
- **WP3, the cache (D-3).** `Entity::garrison: Option<transport::GarrisonPost>` (the garrison and the carrier's
  collision radius), set at the boarding commit with the position at the carrier's centre, cleared at the unload
  commit; both refresh the status fold. Unhashed (`fields!` `unhashed` list). `validate_transport_links` reports a
  cache that differs from `SimWorld::garrison_post(carrier)` as `TransportInvariant::Link` and a cache on an
  unlinked unit as `TransportInvariant::Entity` (P-13).
- **WP3, the fold (D-4).** `StatusModifiers::with_garrison` adds the bonus to `weapon_range_delta` (sum, then the
  existing floor) and sets `suppress_melee_weapons`; `Entity::weapon_usable` drops a suppressed melee weapon in
  `resolve_weapon`, `reaches_from_here` and `scan_candidates`. `Entity::followup_limit` grows a burst's
  follow-up bound by the bonus while firing from cargo, centre to centre from the Bunker's centre (the bound has no
  radius term, so A1.1's "measured the same way" changes only the bound: 7 → 8).
- **WP3, who fires (D-5, A1.1, A2.2).** `Entity::fires_from_cargo`, `Entity::stands_fast`, `Entity::firing_radius`
  (A1.1's one helper: the carrier's radius while firing from cargo). The weapon step (`steps_weapon`,
  `advance_pending_strikes`, `combat::step_resolved_weapon`'s hidden guard) and acquisition (`acquires_for`) admit a
  unit that fires from cargo; `decide_acquisition` (twice), `without_candidate` and `decide_weapon_target` read
  `stands_fast`; every attacker-radius reader of reach (`reaches_from_here`, `scan_candidates` twice, the weapon
  target's `combined_radius`, `can_work`) reads `firing_radius`. Facing: `hull_aimed_by_weapon` admits a unit that
  fires from cargo, so the weapon step turns it at its own stationary rate (A2.2, U-11); the movement phase is
  untouched (a loaded unit does not take part in movement).
- **WP3, boarding and unload (D-3, D-9).** Boarding a garrison ends a wind-up (no cooldown charged) and a burst,
  as boarding always did (the weapon of a hidden unit used to freeze and the burst ended at its next step; it now
  steps, so the commit ends them explicitly). The unload commit ends a wind-up (as before) and, for a garrisoned
  passenger, its burst, current target and weapon target; the cooldown is kept.
- **WP3, retaliation (D-9, U-12).** `answered_attacker` replaces an attacker that fires from cargo by its carrier in
  `apply_combat_retaliation_prevalidated` and `apply_spell_responses`.
- **S-B7 (trial K′'s merge).** K′ adds `keeps_non_melee_chase`, called from `decide_acquisition`; it does not change
  the functions D-5 names beyond that call. For a unit that stands fast the call is inert: its scan is stationary,
  so `best` is always in reach, and the rule's exception 1 keeps nothing. No amendment of D-5 is needed.
- **Deferred to WP4:** A1.2 (a loaded Bunker threatens) with its A1.3 rows: ranking reads the cargo per candidate, so
  it needs a derived per-tick set of carriers with firing cargo to stay O(1) per candidate; redirects (D-6),
  `EnumPassengers` (D-8). **WP5:** shots of a garrisoned passenger still leave from the Bunker's centre and name the
  passenger, and `record_attack_presentation` still skips a hidden attacker (D-11).
- **Tests.** `garrison_tests` (new, 10 tests: the row, P-1 with Neosteel Armor, D-7/S-B3, P-3 at exactly the edge
  reach and one fixed-point step beyond, P-4 damage equal to the same unit holding at the centre with the Bunker
  absent, P-6, P-7, P-9 death and unload, P-10, P-11; P-12 rotations 0, 1, 7 on every stepping world);
  `transport::tests` P-13; `transport_validation` unit tests (faction slug, garrison rules);
  `sim_types::transport` `admits`; `runtime_catalog_tests::an_edited_garrison_applies` (P-14);
  `catalog_reference_values_tests` (`transports_follow_starcraft` gains the Bunker row and the three fields,
  Neosteel Armor's Bunker delta; P-15). Charter C7: `catalog.rs` allowance 117 → 118 (`GarrisonSpecDef`). Merge fix: trial K′'s
  `horizon_pursuit_detour_tests` authors an inline unit row, which now needs WP1's `cargo_size` (1).
- **Prediction (S-B1): nothing moves.** No hashed field; every changed predicate reduces to today's for a unit
  without a garrison cache (`fires_from_cargo` false, `firing_radius` = own radius, `weapon_usable` true without
  `suppress_melee_weapons`, `admits` with empty lists and no attributes = `accepts`), and no scenario, golden,
  matrix battle, harness world or throughput row spawns the Bunker or issues `LoadUnit` (§1). Every golden checkpoint
  and pinned checksum byte-identical; matrix and harness byte-identical; callgrind ~0 % on every row. The heavy
  records are `~/scratch/bunker-build/RUN3.sh`.

## 6. WP4 and WP5: redirects, cargo effects, the threat rule, presentation and the card (D-6, D-8, D-11, D-12; Amendments 1, 2)

Built on `bunker-build` (`cde0e0c4` simulation, `19c6193f` client) on top of WP3 (`d80eef54`).

- **WP4, redirects (D-6, A2.3).** `world/garrison_orders.rs`: an `AttackTarget`, `Stop` or `UseStim` naming
  its owner's live carrier whose archetype's garrison has the matching redirect flag reaches that carrier's
  passengers that fire from cargo, in boarding order; the command's other recipients are dispatched as before
  (`dispatch_admitted`). An attack reaches a passenger whose usable weapon can attack the target
  (`Entity::can_attack` now also reads `weapon_usable`, inert for a unit without a garrison) and never one
  naming the carrier itself; a stop reaches every passenger; a stim one whose overclock is unlocked
  (`apply_world_overclock` admits a unit that fires from cargo, A2.3). Orders commit through
  `Entity::issue_cargo_order`; recipients gather into retained buffers of the transport workspace. A
  redirect records `Accepted { recipients }`; none taking it, with no other recipient named, records the new
  `GameCommandError::NoCapablePassenger(carrier)` (feed: "no unit inside can do that"). **Decision:** the plan's
  "`NotCapable`" is a task event, not a command error; a typed error naming the carrier is the nearest
  faithful form. A point attack or attack-move is no redirect (admitted as for any unarmed structure).
- **WP4, the threat rule (A1.2, A1.3).** `transport/garrison.rs`: while acquisition fills the spatial grid it
  lists, for each hidden unit that fires from cargo, its carrier and the attributes its usable weapons
  target on each plane (`CargoThreat`); the list is sorted and merged per carrier, and `SimWorld::threatens`
  ORs a binary-search lookup into the existing test, one length test when the list is empty. Readers are
  acquisition (phase 4) and movement's frontier rank (phase 5), both after the rebuild in every tick.
  **Decision:** "ranks as a threat, as an armed unit does" is taken per chooser: the cargo threatens a
  chooser its weapons can target (a ground-only cargo does not threaten an air chooser). The A1.3 rows use a
  second, empty Bunker as the unarmed structure: the shipped unarmed structures' priority (11) is below the
  Bunker's (19), so only a structure of equal priority isolates the threat term.
- **WP4, cargo effects (D-8, B-334).** `EffectNodeDef::EnumPassengers` / `EffectNode::EnumPassengers` and the
  filter field `garrison: Include|Exclude|Only` (`sim_types::GarrisonRule`). The child of an enumeration alone
  may act on a hidden passenger (`cargo_target`, `passes_filter_on_cargo`); catalog validation refuses an
  enumeration reached under another's child in one walk (`CatalogError::NestedEnumPassengers`), so one
  passenger buffer suffices. `ability_effects.ron`: Blinding Cloud's structure branch is
  `BlindingCloudStructureSet` (the structure status and the enumeration validated `garrison: Only`).
- **Arena ids.** Adding three inline nodes under `blinding_cloud_search` shifts the ids of the inline nodes of
  the later parents (`fungal_growth_search/1..4`, `psionic_storm_search/1`: a set, two `ApplyStatus`, a
  `Damage`). Hashed state stores node ids only for persistents, missiles and displacements, none of which
  moved (dump of the arena before and after), so no checksum moves.
- **Allocation test.** `effect_tree_allocation_tests` refuses any recorded stack at valgrind's depth limit; the
  RON parse of the deeper Blinding Cloud tree (catalog load, outside the window) records 162 frames, so
  `STACK_DEPTH` is 256, as the client's allocation test already has. The test passes (5 of 5).
- **WP5, presentation (D-11).** `SimWorld::presented_attacker`: an instant hit of a passenger that fires from
  cargo starts on its carrier's drawn rim towards the hit (`rim_start`), a projectile's launcher is the
  carrier (so `drawn_radii` puts its start on the rim), and both name the carrier in `StrikeEnds`; the
  `EffectSource` stays the passenger's weapon. `record_attack_presentation` records the carrier for the
  reveal and the snapshot. `launch_projectile`'s mover choice reads `firing_radius` (A1.1, inert outside a
  garrison).
- **WP5, card (D-12).** HUD catalog `garrison`, `smart_load`; `garrison_entries` emits Attack (A mode), Stop,
  Stim (while `CarrierView::cargo_stim`, a new published flag skipped when false) and Load (the new
  `CommandMode::LoadUnit`) before Unload All, each left out when another selected unit already shows the
  command. Client admission ORs `SimWorld::cargo_takes_order` into its member rule and `cargo_is_armed` into
  the A mode's; `LoadUnit` reaches a structure carrier (B-335); the right click's `Load` row needs the
  carrier's `admits`.
- **Capture (WP5).** `garrison_review_gpu_tests` (ignored; review variable `SPACE_SCUFFLE_GARRISON_REVIEW_OUT`)
  on radv (RX 580): `~/scratch/bunker-build/capture/radv/fire-0.png` to `fire-7.png`. Looked at: in `fire-0` a
  Marine analogue's tracer leaves the right rim of the Bunker analogue's dome towards the enemy, in `fire-1`
  its impact flashes on the enemy's bubble; no passenger bubble is drawn and the Bunker shows its Idle image
  (no attack clip, S-B5 did not fire).
- **Tests.** `garrison_tests` (18): WP4 adds the redirects (attack, attack-move, self-attack, stop, empty),
  the out-of-reach redirect, Stim with and without research, the threat rows (fails with the lookup
  disabled, checked), protection from fire and a Baneling's splash, Blinding Cloud through the enumeration
  and its expiry; WP5 adds the rim shot and the struck player's snapshot of the Bunker (cliff map).
  `catalog::spells::tests` (enumeration flattening, nesting, target kind), `transport::garrison::tests`,
  `catalog_reference_values_tests::blinding_cloud_values_follow_starcraft` (the new branch), client `card`
  (P-16 order) and `context_order` (admitted vs refused right click), status feed table.
- **Prediction (S-B1): nothing moves.** No hashed field (schema stays 84, S-B6 did not fire); every changed
  predicate is inert without a garrison cache or a loaded garrison (empty threat list, `weapon_usable` true,
  `presented_attacker` the attacker, `firing_radius` the own radius, no redirecting carrier in any shipped
  world); the ability arena's shifted ids are none that state stores. Matrix, harness families, goldens and
  pinned checksums byte-identical; callgrind within noise on every throughput row (one extra branch per
  hidden unit and one length test per ranked candidate). `RUN3.sh` measures base `351f8af7` (the `origin/main`
  the branch merged) against any final commit, so one run on the WP6 head covers WP2–WP5.
- **Measured (S-B1 does not fire).** `~/scratch/bunker-build/RUN3.sh 7c63a5df` (WP6 head) against base `351f8af7`,
  2026-12-10 12:07–12:59 UTC, both trees exported with `git archive` and built in release:
  - **Matrix** (`matchup_trace --all-battles`, seeds of record, 244 rows): `matrix.csv` and `matrix.md`
    byte-identical (`run3/compare.txt`).
  - **Harness** (`movement_harness`, 14 families gap, arc, cross, corridor, corner, mirror, hold-line,
    enemy-press, deep-queue, wedge, hallway, stutter, surround-moving, lanes; seeds 1 to 1,000 each): all 14 CSVs
    byte-identical.
  - **Goldens and pinned checksums:** byte-identical on the head (`golden_replay_tests`, both
    golden scripts, in release on the WP6 head, `~/scratch/bunker-build/wp6-golden-release.log`, 4 of 4 pass); schema 84.
  - **Callgrind** (instructions per measured tick, ticks 100 minus ticks 0, every row of
    `throughput_scenarios.ron`, `cg3/report.txt`):

    | Row | Scenario | Base (M/tick) | Head (M/tick) | Change |
    |---|---|---:|---:|---:|
    | 00 | 64 cells, 0 units | 2.116 | 2.116 | +0.007 % |
    | 01 | 64 cells, 100 units | 7.819 | 7.821 | +0.024 % |
    | 02 | 64 cells, 400 units | 36.648 | 36.659 | +0.030 % |
    | 03 | 128 cells, 400 units | 37.877 | 37.884 | +0.019 % |
    | 04 | 256 cells, 0 units | 33.576 | 33.576 | +0.000 % |
    | 05 | 64 cells, 400 units, `showcase_canyon` | 71.516 | 71.523 | +0.009 % |
    | 06 | 64 cells, 400 units, spells | 83.642 | 83.753 | +0.133 % |
    | 07 | 64 cells, 200 units, 12 hangars | 32.436 | 32.482 | +0.141 % |
    | 08 | 64 cells, 200 units, 12 spawners | 30.570 | 30.617 | +0.153 % |
    | 09 | 64 cells, 100 units, 12 razed structures | 28.827 | 28.838 | +0.039 % |
    | 10 | 64 cells, 80 units, squads | 28.141 | 28.173 | +0.115 % |
    | 11 | 64 cells, 400 units, 6 creep sources | 113.241 | 113.329 | +0.078 % |
    | 12 | 64 cells, 100 units, power | 37.119 | 37.128 | +0.023 % |
    | 13 | 64 cells, 0 units, larva | 4.756 | 4.757 | +0.029 % |

    Largest rise **+0.153 %** (row 08). Every row rises a little and none falls, as the prediction's fixed
    per-unit cost (the hidden-unit branch and the per-candidate length test) implies; the rows with warm-up
    fights and more acquisition (06, 07, 08, 10) rise most. The plan sets no throughput bar; the rise is under
    the 1 % bar the liberator plan used for the same measurement (its WP3 +0.189 %), and real-time throughput
    (charter §3.1) is the gate's throughput job.
  - The report's header line names base `3d0121e5`, a label left over from the script's first version; the run's
    log (`run3/run.log`, first line) and `RUN3.sh` used `351f8af7`.
