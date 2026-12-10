# Evidence: Cliff Walkers and Cliff Jumpers (B-213)

Records of plan [`2026-12-10-cliff-walkers-and-jumpers`](../plans/2026-12-10-cliff-walkers-and-jumpers.md). WP0
(this section) resolves the plan's verify items V-1 to V-5 and the Abduct item of D-6, re-confirms the worlds of §8 and
takes the checksum schema number. Scratch material (the consumer inventory, the probe's searches) is under
`~/scratch/cliff-build/`, never committed. The mirror pages named below are secondary sources and are paraphrased,
never quoted.

## WP0: research, probe and base (2026-12-10)

**Base.** Branch `cliff-build` from `plan-cliff-movers` `273b0b9b`, whose base is `origin/main` `351f8af7`
(checksum schema 84). `origin/main` had not moved when WP0 ran.

**Data.** StarCraft II 5.0.14.94342, the copy in `~/scratch/combat_wp3_data/` (layers `core → liberty → swarm →
swarmmulti → void → voidmulti → balancemulti`; `liberty X:N` is line N of that layer's file).

### The full `ReaperJump` row

The plan cited `liberty` BehaviorData:853–866. The row runs to :871 and carries four more fields, which bear on V-3
and V-4:

| Field | Value | Line |
|---|---|---|
| `LandAdjustmentDown` | 1 | `liberty` BehaviorData:867 |
| `LandArrivalRange` | 0.05 | :868 |
| `LandCheckRadius` | 5 | :869 |
| `InfoFlags Hidden` | 1 (the behaviour's icon is not shown; not a unit state) | :870 |

`LandAdjustmentUp` is not set in any layer, and the class default (`core` BehaviorData:73, `CBehaviorJump
default="1"`) sets no field, so it is 0. No layer after `liberty` overrides any field of the row (grep of all eight
layers for `ReaperJump`, `CBehaviorJump`, `Jumper`, `Scaler`).

The jump's placeholder unit `ReaperPlaceholder` (`liberty` UnitData:4962–4979, parent `PLACEHOLDER`, `core`
UnitData:283) has radius 0.375 and collides with `Structure` only; its parent flags it uncommandable, unselectable,
untargetable, invulnerable and not drawn. The mirror page `Data/Behaviors/Jump` (sc2mapster) says the engine creates it
at the target location from the start of the pre-launch until the post-land ends.

### V-1: the height of one cliff level

**Resolved: 2.0 height units per playable cliff level.** S-C2 does not fire.

- No layer of the extracted data holds terrain or cliff heights (`TerrainData`, `CliffData` are not in the copy).
- Secondary sources agree on 2: an sc2mapster forum thread on cliff heights (raising or lowering a cliff level moves
  the terrain by 2; only the map's lowest "edge" cliff differs, by 8, and space-platform cliffs by 4)
  [sc2mapster 169238](https://sc2mapster.com/forums/development/miscellaneous-development/169238-cliffs-height),
  [sc2mapster 147492](https://www.sc2mapster.com/forums/development/terrain/147492-height-mapping-issues?comment=3).
  The edge and space-platform cases are tileset decoration below the playable levels; our maps have uniform levels.
- The mirror's `Data/Behaviors/Jump` page describes the shipped Reaper row as jumping cliffs up to 4.5 higher, which
  is `TriggerHeightDeltaMax`, so the row's range is read in the same height units.
- So `TriggerHeightDeltaMin 1.5 ≤ 2k ≤ TriggerHeightDeltaMax 4.5` gives k ∈ {1, 2}: the jumper's
  `max_level_step` is 2, as D-1 has it. A one-level cliff (2.0) clears the 1.5 minimum.
- Our `CLIFF_LEVEL_HEIGHT` (3 world units, `sim_map` grid) is the drawn height and does not enter the rule, which
  counts levels.

### V-2: whether a `Scaler` crosses two levels

**Resolved: no data field says; the only statement says one level. U-29's default (one level) stands.**

- `CMover`'s fields are `HeightMap`, `PathMode` and `PlacementArray` (mirror `Fields_Structure/CMover`); no field
  sets a step for `Scaler`, and the `Colossus` mover (`liberty` MoverData:226–229) sets none.
- The starcraft-fandom mirror's `Colossus` page cites a 2009 Blizzard forum post: the Colossus climbs one level at a
  time and a taller cliff blocks it. The same post says the same of the Reaper; for the Reaper the 5.0.14 data
  (`TriggerHeightDeltaMax 4.5`, V-1) supersede it, so the jumper keeps step 2.
- Shipped ladder maps rarely have two-level edges, so the rule is a detail either way. Q0208 U-29 stays open with its
  default.

### V-3: where a jump lands

**Resolved in part; D-5 step 4 is amended (Amendment 1).**

- The parabola's `Land` distance (3, C7) shapes the drawn arc and does not set the landing point.
- The landing point is set from the cliff edge by `LandAdjustmentDown` (1) after a jump down and `LandAdjustmentUp`
  (0, unset) after a jump up. The mirror page names both as the distance from the cliff edge at which the unit lands.
- `LandArrivalRange` (0.05) and `LandCheckRadius` (5) are marked unknown on the mirror page. Read as names, the first
  is the flight's arrival tolerance and the second a search radius for a clear landing spot. Our flight lands exactly
  (D-6), so the first has no effect. The second is not built (Amendment 1, decision C-2).
- The placeholder (above) occupies the landing spot against structures for the whole jump. Units are not kept off it
  (it collides with `Structure` only), which agrees with U-32's default.

### V-4: what `DurationMoveOut` does

**Resolved: it is the time after landing before the unit may jump again** (mirror `Data/Behaviors/Jump`, paraphrased).
D-6's MoveOut phase, in which ordinary locomotion runs and no new jump begins, is exactly this. No change.

The same page says that the unit is uncommandable during the pre-launch. That is an engine statement, not a state
flag of the row, and it agrees with U-30's default (orders take effect at landing).

### V-5: whether `PathMode` adds a path cost

**Resolved: no.** No mover or behaviour field holds a crossing cost (`CMover` fields above; `CBehaviorJump`'s fields in
mirror `Fields_Structure/CBehavior`: trigger heights, initiate ranges, `JumpRangeMax`, the three movers, the three
durations, the placeholder, the two land adjustments, `LandArrivalRange`, `LandCheckRadius`). The search stays
distance only (§14).

### Abduct and Graviton Beam against a jumping unit

**Resolved: the 5.0.14 data let both take a jumping Reaper. S-C9 fires; D-6 is amended (Amendment 1).**

- Abduct is ability `Yoink` (`swarm` AbilData:1222; `voidmulti` AbilData:1753 overrides its filters to exclude Self,
  Neutral, Structure, Heroic, Missile, Destructible, Stasis, Dead, Hidden, Invulnerable).
- Its effects' validators (`swarm` EffectData:1440–1540; `voidmulti` EffectData:1035–1040; `balancemulti`
  EffectData:910–916) refuse warp-ins, eggs, larvae, already-abducted units, charging burrowers, frenzied units and
  tactical-jumping Battlecruisers (`TargetNotTacticalJumping`). None reads `ReaperJump` or a jump state.
- The jump sets no state flag (C6), and the row's `InfoFlags Hidden` hides its icon, not the unit, so the `Hidden`
  target filter does not exclude it.
- Graviton Beam (`liberty` AbilData, `GravitonBeam`, filters `Ground,Visible; Self, Neutral, Massive, Structure,
  Destructible, Invulnerable`) likewise has nothing that excludes a jumping unit.
- Transport loading is not an effect on the target: it is an order to the unit. The data say nothing about it in a
  jump, and the mirror says the unit is uncommandable in the pre-launch; it stays refused until the jump ends.

### Catalog units for the spec (D-1)

The catalog authors durations in whole ticks and speeds in world units per tick (`damage_point_ticks`,
`max_speed`, …), with conversions recorded in comments; the convention for 5.0.14 seconds is the nearest whole tick
(`t × 25 / 1.4`, rounded half up; plans `2026-12-01-death-spawns-and-hangar-commands`, `2026-12-08-zerg-burrow`).
So the jump's three durations are authored as 1, 1 and 1 ticks (0.89, 1.34, 1.43) and the flight speed as 0.392 per
tick; the floor of 1 never binds. D-1's sentence that the loader converts seconds is amended (Amendment 1).

### The probe of §8: which worlds hold either unit

Searched on the base for `tripod_annihilator` and `jet_jumper` in every `.ron`, `.rs`, `.toml` and `.json` file:

- **Goldens and pinned checksums:** none name either unit.
- **Matrix battles:** `crates/sim_core/tests/fixtures/matchup_matrix.ron` holds them in battles on `map_cells: 64`
  flat maps only. No terrain, so no route crosses a cliff.
- **Movement harness and benchmark scenarios:** no mention.
- **Scenarios:** `default_battle`, `showcase`, `showcase_effects` and `skirmish` all use `showcase_canyon`. No
  loadout of `start_loadouts.ron` lists either unit, so no scripted world fields them.
- **Skirmish AI:** none exists on the base. A human player can train either unit in a skirmish
  (`structures.ron` `trains_units`), which is play, not a recorded world.
- **Tests naming the units** (`combat_correctness_tests`, `upgrades_and_tech_tree_tests`,
  `weapon_catalog_rules_tests`, client media and smog tests, `matte_v2_tests`) test weapons, media and upgrades on
  flat ground.

So §8's prediction holds: no world moves except by the schema byte. No release build was needed.

### Schema number

`origin/main` is at 84. Claimed on branches: 85 `spells-build` (on the branch), 86 `cloak-thor-build` (on the
branch), 87 the Nydus plan, 88 the faction-construction plan. **This plan takes 89**, provisional until WP3, which
re-takes the next free number if another plan lands first (§11).

### Consumer inventory

`~/scratch/cliff-build/consumers.md` (copied from the planning survey; its symbols re-checked on the base: `route_request`,
`search_route`, `known_leg_permits`, `route_is_usable`, `permits_segment`, `validate_origin`,
`validate_placement_terrain`, `bodies_touch`, `landing_site`, `disc_sweeps` are at the listed lines). WP3's hand-back
uses it as its checklist (§16).
