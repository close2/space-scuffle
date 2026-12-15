# Evidence: the Hellbat, Archon and Battlecruiser analogues (2026-12-15)

Records of plan [`2026-12-15-hellbat-archon-battlecruiser`](../plans/2026-12-15-hellbat-archon-battlecruiser.md):
§1 settles the twelve verify items of the plan's §2.5 and the census of §8 (WP0), and lists what the build of round A
(WP1–WP4, branch `roster-build`) found that the plan did not foresee. Later rounds append their sections (the WP5
probe, the matrix battles of WP7, the re-record of WP8).

The data are StarCraft II 5.0.14.94342 from the SC2Mapster SC2GameData copy (commit `5444e12f13`), layers `core` →
`liberty` → `libertymulti` → `swarm` → `swarmmulti` → `void` → `voidmulti` → `balancemulti`; `liberty
WeaponData:N` is line N of that layer's file. One Normal second is 25 / 1.4 = 17.857 ticks. Code is read on
`origin/main` `f409bdea` with plan branch `plan-roster` (`4f3a9fb5`) merged.

## 1. Verify items (WP0)

| # | Item | Finding | Effect on the build |
|---|---|---|---|
| V-1 | The Hellbat's weapon timing and its area | `HellionTank` sets no `DamagePoint`, `Backswing` or random delay (`swarm` WeaponData:132–140, `swarmmulti` :147–149, `void` :210–212), so the `CWeapon` and `CWeaponLegacy` defaults hold: `DamagePoint 0.167` s → 3 ticks, `Backswing 0.5` s → 9 ticks, `RandomDelayMin/Max −0.0625/0.125` s → −1.1161/2.2321 ticks (`core` WeaponData:16–18, :35–36); `Period 2` → 36 ticks. `HellionTankSearch` is a `CEffectEnumArea` at the **source unit**: `Arc 45`, `Radius 2` with `ExtendByUnitRadius`. The existing `SplashShape::Arc` searches around the impact point and catalog validation refused an arc at the attacker ("an arc faces away from the attacker from its target"). | Validation now accepts an attacker-centred arc (a line at the attacker stays refused); `apply_splash` already gives an attacker-centred area the attacker's heading as its direction (`attack_direction`'s `OffsetFacingFallback`), so the wedge faces forward from the attacker. The zone radius is authored **2.625**, the search's `Radius 2` extended by the attacker's own `Radius 0.625`, so the cone reaches 2 beyond the Brawler's edge, exactly its weapon range (a radius of 2 from its centre would not reach the unit it fires at). `OffsetByUnitRadius` is not applied to an area at the attacker (validation keeps that rule): the apex stays on the attacker's centre |
| V-2 | Hellbat training | `FactoryTrain` `Train7` `Time 30` (→ 536 ticks), `Requirements HaveArmory`, `Unit HellionTank` (`swarmmulti` AbilData:223–226; `void` :659–661) | As planned (F-R4) |
| V-3 | Weapon upgrade lines | The vehicle template's per-level lines on the Hellbat are index 33 `HellionTankDamage Amount 2` (`swarmmulti` UpgradeData:159, :179, :199; `void` :229, :258, :287) **and** the inherited index 35 `AttributeBonus[Light] +1` (template `TerranVehicleAndShipWeapons`, `void` UpgradeData:52; no later layer removes it). The Archon: `ProtossGroundWeapons` `Amount +3` and `AttributeBonus[Biological] +1` per level (`liberty` UpgradeData:257–262; no later layer names `PsionicShockwave`) | The Brawler carries `upgrade_bonus_per_level 2`, `bonus_upgrade_per_level 1` and an authored `(Light, 0)` bonus (the per-level growth applies only to an authored attribute); the Archon `3` and `1` |
| V-4 | Unit-morph validation and admission | Validation already accepts a declared reverse on a unit morph by the structure rule. Cost 0 (equal totals), `requires_structures` and the life fraction (`heal_on_finish: false`) hold as planned. **Contradiction:** the plan's D-1 rule 4 says a morph command given to a selection is admitted per unit "as the existing morph command does"; the existing command morphs **one** unit (Amendment 1, V4 of plan `2026-12-02-morphs-larva-warpin-power`, 5.0.14 `BestUnit`) | Built to the plan's intent (5.0.14 `ToSelection`, H3) as data: `MorphSpec::to_selection` (default `false`, so every existing morph keeps `BestUnit`); both Hellion morphs set it. Recorded for the orchestrator's As built |
| V-5 | Infernal Pre-Igniter on the Brawler | `ModifyUnitStat` is keyed by the archetype slug and read at each strike by the attacker's current archetype (`combat::raw_strike_damage`), so a second effect line names the Brawler and a morphed unit reads its new archetype's line at once. Note: `bonus_damage_delta` is added to every strike, not only against `Light` (pre-existing for the Hellion's +5; the shipped tests use Light targets) | As planned |
| V-6 | What the morph finish keeps | `Entity::rebind_archetype` keeps the entity and its id (so the client's selection and control groups, which hold ids), its owner, position, heading and upgrades, and resets the weapon phase and cooldown | As planned |
| V-7 | The switch weapon and tracker | `BattlecruiserWeaponSwitch` (`voidmulti` WeaponData:42–70) is the ship's one weapon: range 6, `Arc 360`, period 0.225, fires while moving, `IgnoreThreat`/`IgnoreAttackPriority` with the sorts `TSTrackedByBattlecruiser`, `TSThreatenBattlecruiser`, `TSPriorityDesc`, `TSTransientBattlecruiser`, `GroundTarget`; `BattlecruiserDamageSwitch` sends a ground target to the ground battery and anything else to the air one. In this engine: an entity has **one** weapon state and one cooldown for all its weapons (`Entity::weapon_cooldown_remaining`), and acquisition ranks one target across both slots by threat, then attack priority, then the archetype's tie-break, keeping a valid target in reach (`target_acquisition` rule 3). So the tracked (the attack order's target), threatening, priority and transient sorts are already expressed; the shared cooldown is the entity's own. The remainder is the last sort, `GroundTarget` (a ground target before an air one among equals), where the engine uses the archetype's tie-break | **S-R5 does not fire.** **B-381** registered (kept, minor). `WeaponSpec::cooldown_link` (D-6) is **not built**: it would duplicate the entity's single cooldown; P-11 proves one battery every 4 ticks in all, and P-17 has nothing to refuse |
| V-8 | `YamatoTargetFilters` and missile speeds | `"-;Self,Stasis,Dead,Hidden,Invulnerable"` (`liberty` ValidatorData:1305): any unit but the caster. `ATSLaserBatteryLMWeapon` and `ATALaserBatteryLMWeapon` `MaxSpeed 18.75` (`liberty` MoverData:511–526) → 1.05 per tick; `YamatoWeapon` `MaxSpeed 20` (:568–573) → 1.12 | The Cannon's filter is `AnyButSelf`, ground and air; batteries 1.05, Cannon 1.12 |
| V-9 | The jump's placement | `HyperjumpCreatePrecursor` at the target point, `SpawnRange 10` (`voidmulti` EffectData:418–419), `PlacementIgnoreBlockers`; `HyperjumpTeleport` `PlacementRange 15` around the precursor, `TestZone 1`, `ClearQueuedOrders 0` (`void` :1063–1071, `voidmulti` :2425–2427). The map has no playable area apart from its bounds | `EffectNode::Teleport` draws a point off the map onto it within `spawn_range` and lands at the first fitting place within `placement_range`. **Deviation from P-15's "or is refused":** a jump to a point more than 10 off the map is not refused at the order (the order admission knows nothing of the tree's teleport); its stages run and the ship stays where it was. Recorded for the As built |
| V-10 | Census of pinned worlds | `~/scratch/roster-build/census.sh` over the matrix fixtures, the golden replays, the scenarios, the start loadouts and `client_diagnostics`: no world names `napalm_brawler`, `twin_soul_avatar` or `star_dreadnought`, issues a `Morph` or `Merge` order, or researches Smart Servos or Infernal Pre-Igniter. Hellion and templar analogues appear in matrix battles and the Directorate loadout, which issue no morph or merge (no script entry exists before WP7; the skirmish AI is not taught either, F-R1) | No pinned world can move (S-R1 prediction); confirmed by the run of §3 |
| V-11 | Entity state and status expiry | `Entity` holds every field a forming Archon needs (`is_completed`, `is_immobile`, `unpushable`, as a warping unit uses them); the countdown and the partner are new. Statuses expire in `effects::step::step_statuses`, where a natural expiry is told apart from a removal (`RemoveStatus` removes in `eval`). A status keeps "the context of the first application, with the bearer as target", so the root cast's point is gone by the time a chain reaches its teleport | `expire_effect` runs at the natural-expiry branch only. **`EffectContext::cast_point`** is added (the plan says the point is "carried by the effect context"): the root cast's point, copied by every retarget; unhashed until WP5 |
| V-12 | The client's card | The command card builds morph buttons from `morphs`, and the channel progress bar exists. Client work is WP6's | Nothing in round A beyond the status wording of the two new refusals (needed to compile) |

## 2. Findings of the build (round A)

- **Numbers.** Unit types 57–80 and upgrade 113 are the Nocturne Coven's derived rows (`faction_derivations.ron`);
  the catalog refuses the duplicates. The three rows take unit types **81** (Brawler), **82** (Archon) and **83**
  (Dreadnought), the first free; the refit takes upgrade **114**. The plan's §1 and §17 and the shared ledger name
  57–59 and 113.
- **P-5 narrowed (B-382).** The roster has no heal (5.0.14 `MedivacHeal`) and no repair (`SCV` `Repair`): the
  Repair Shuttle analogue only carries, and no worker repairs. P-5 checks that the Brawler is Biological and
  Mechanical, so both would reach it once they exist. B-382 registers the missing mechanics.
- **Vision on the first tick.** A cast admitted on a world's first tick finds no target seen (vision is computed
  after commands), so the tests idle a tick before casting; not a change.
- **The Fold Jump's hold.** The cast commits at the start of the charge, so its finish counts from the commit:
  `finish_ticks: 133` (25 + `FinishTime`'s 108) where the plan's D-8 names 108 counted from the charge's end. The
  statuses carry no `suppress_attack`: the hold action-locks the ship for the whole jump, which silences both
  batteries, and catalog validation refuses a caster attack suppression on a two-slot caster (per-weapon disabling is
  not modelled; plan `2026-12-08-control-spells` D-6). Timeline measured by P-14: charge ticks 1–25, out 26–36, the
  teleport on 37, transit 37–122, arrival 123–133.
- **A status or teleport node on the caster** needs no target unit (`checks::needs_unit`), so a point-targeted
  ability may apply a status to its caster; only validation reads the fact.
- **The Cannon's silence** also drops a swing already winding up when the silence starts (5.0.14's validator refuses
  the launch itself).

## 3. Round A: worlds that move (S-R1)

`cargo test -p sim_core --no-fail-fast` on the WP4 tree (`9f880408`, log `~/scratch/roster-build/simcore-tests2.log`):
`golden_replay_tests` 7 passed (every checkpoint identical at schema 93), `sc2_who_wins_matchup_matrix_tests` 4
passed (every existing battle keeps its recorded outcome on every seed), the checksum, determinism, Horizon and
faction-derivation suites passed (P-20: the Coven derivation's output unchanged). The only failures were catalog
tables that list every row and lacked the three analogues (`catalog_reference_values_tests`,
`weapon_catalog_rules_tests`, `splash_arc_tests`, `missile_mover_tests`); their rows were added in `e50ea63a`
and the four files pass. **S-R1 did not fire: no pinned world moved.**

`cargo gate quick` on `e50ea63a`: 241 of 243 targets passed; `asset_baker/prompt_tests` (the unit prompt golden
lacked the three analogues' nine lines) and `client/effect_catalog_tests` (the Brawler's cone took over the
Outrider's reviewed `flame_line` GPU subject; the Dreadnought named its ground battery's looks on the wrong slot)
were fixed in `604ae4ad` and pass alone. The quick tier on the final tree is queued (`~/scratch/roster-build/RUN.sh`).

## 4. Round B, WP5: the trace-identity probe (S-R2) and schema 94

The probe ran on `27ee3cbc` (round A with `placeholders-ce` `1953f06f` and `origin/main` merged), before any
encoding change, at schema 93 and in release (log `~/scratch/roster-build/probe93.log`): `golden_replay_tests` 6
passed (every checkpoint of the four goldens identical), the pinned checksums of `horizon_wp21_tests` (5),
`horizon_wp23_tests` (2), `horizon_pocket_tests` (2) and `sim_fixtures` `fixture_tests` (3) identical,
`checksum_state_tests` 26 passed and `sc2_who_wins_matchup_matrix_tests` 4 passed. **S-R2 did not fire:** no new
field is read before it is hashed in a pinned world.

Schema **94** then encodes, after `autocast_block_ticks`, each entity's `merge` (partner, forming countdown) and
`holds` (the cast prep: ability, target point, target unit, ticks left; the finish hold: ability, ticks left); each
effect context's `cast_point` after its `target`; and `UnitOrder::Merge` as tag 33 with its partner (P-19: the
encoding unit tests `the_schema_is_94`, `an_entity_hashes_its_merge`, `an_entity_hashes_its_cast_holds`,
`an_effect_context_hashes_its_cast_point`, `the_merge_command_encodes_its_tag_and_partner`). The goldens and pins
are red by design from here until WP8.

## 5. Round B, WP7: matrix battles 44–50 (S-R3)

The matchup script gained, all optional per side: `structures` (completed structures placed before the squads, no
combatants), `order_tick` (the standing order on a later tick, to the units alive then), `morphs` (a morph into a
slug, one command to every living unit that has it) and `merges` (ticks on which every living unit that merges is
ordered to merge as one selection, paired by U-65). The run's unit lists follow merges (the merged unit takes its
first source's place), and the trace tool's team map adds a merged unit to its sources' side.

Claims and ranges were written before the first run (§7.2); `expect` states only the claim. First run, release, on
the four seeds of record (`sc2_who_wins_matchup_matrix_tests`, 4 passed) and traced with `matchup_trace --seeds 4`
(the record seeds plus 4; `~/scratch/roster-build/wp7-trace/<battle>/seeds.csv`). Every battle holds its claim on
every traced seed: **S-R3 did not fire.**

| Battle | End tick (record, 11, 22, 33) | Blue survivors | Blue health left | Notes |
|---|---|---|---|---|
| `44_brawlers_vs_zerglings` | 174, 175, 169, 169 | 4, 3, 4, 4 | 315–375 of 540 | First contact tick 51–52 |
| `45_hellions_morph_then_hold_zerglings` | 338, 326, 360, 302 | 4, 4, 3, 4 | 315–380 | The morph ends by update 76; first contact 213–215 |
| `46_archon_vs_3_marines` | 122, 121, 121, 122 | 1 | 258–270 of 360 (life 10, shields only lost) | |
| `47_templars_merge_then_fight` | 436, 434, 438, 435 | 1 (the merged unit) | 258–270 (life 10) | Formed before tick 240; first contact 339–340 |
| `48_dreadnought_vs_6_marines` | 200, 201, 201, 200 | 1 | 439–442 of 550 | |
| `49_cannon_kills_a_sieged_tank_in_time` | 63 on every seed | 1 | 550 | Cast on tick 1 (a first-tick cast sees no target, §2); limit 73 |
| `50_dreadnought_jumps_onto_workers` | 288 on every seed | 1 | 550 | No worker struck before tick 133 (`battle_50_strikes_no_worker_before_the_arrival`) |

Departures from §7.2's setups, none of the claims: battle 49 casts on tick 1, not 0 (above); battle 47's merge pair
stands 2 apart, so the pair meets at once.

## 6. Round B, WP8: the one re-record at schema 94

The four goldens (`golden_replay`, `_orders`, `_coven`, `_swarm`) were re-recorded at schema 94 and reproduce in
debug and release; the checksum pins of `horizon_wp21_tests` (4 scenes and 4 extension scenes), `horizon_wp23_tests`
(5 scenes), `horizon_pocket_tests`, `sim_fixtures` `fixture_tests` (the default sandbox) and
`target_acquisition::melee_scope_tests` (battle 27 in small) were re-pinned. Every change is the schema's bytes only:
§4's probe reproduced every one of them at schema 93 with the new state unhashed, and no pinned world holds a unit of
the three analogues, a Hellion morph or a merge (§1 V-10). **No world moved; nothing is restated** (S-R1 never fired).
Logs: `~/scratch/roster-build/golden94.log`, `pins94.log`, `pins94b.log`, `pins94c.log`.

## 7. Round B: S-R8 (callgrind and throughput)

Callgrind, `64x64, 400` (the driver of `~/scratch/b348-build/cgdriver/make.sh`, `~/scratch/roster-build/cg/`, log
`~/scratch/roster-build/perf.log`): base = `origin/main` `220cb88e` merged with `placeholders-ce` `1953f06f` (tree
`a7cb1b25`), 206,294,403 Ir at 0 ticks and 26,411,560,677 at 300, **87,350,889 Ir per tick**; head `50aa41e8`
(WP1–WP8) 209,410,965 and 26,222,647,020, **86,710,787 Ir per tick: −0.73 %**, inside the +2 % bar. The checksums at
300 differ by schema 94 only (the probe of §4). Throughput (`cargo bench -p sim_core --bench throughput -- --floor 25`,
release, on the shared machine while another branch's package gate ran): every scenario meets the floor; the slowest
rows are `showcase_canyon` 37 and `64x64, 400` 41 ticks/s. **S-R8 did not fire** for callgrind and throughput; the
four-build determinism of P-21 is the package gate's (the goldens reproduce in debug and release here).
