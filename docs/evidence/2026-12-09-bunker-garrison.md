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
