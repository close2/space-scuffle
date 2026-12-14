# Evidence: StarCraft II 5.0.14 ability, mode and weapon-slop gaps (plan `2026-12-13-sc2-ability-mode-and-slop-gaps`)

This file records what was read and measured for plan
[`2026-12-13-sc2-ability-mode-and-slop-gaps`](../plans/2026-12-13-sc2-ability-mode-and-slop-gaps.md). Scratch
material, never committed, is in `~/scratch/batch2-build/` (the census scripts and their tables in `census/`).

**Trees.** The plan's base, `gaps-build`, had not landed on `main` when the build started, so branch `batch2-build`
starts from `gaps-build` `01d123c3` (schema 90) with the plan (`plan-batch2` `a91116b5`) and `origin/main`
`b9aa96bc` merged in, as the plan's base rule says.

## 1. WP0: verify items

Each item was settled by reading the code or data named. None contradicts §2.2 or a Q0218 default, so S-A9 did not
fire.

| # | Finding |
|---|---|
| V-1 | **Holds.** `git grep CloakToggle -- assets crates/*/tests crates/sim_fixtures` finds no catalog row, scenario or fixture; the only uses are two integration tests (`burrow_attack_tests.rs`, `spells_and_abilities_tests.rs`) and the code and unit tests the plan lists, plus one more unit test in `transport/tests.rs` that used the variant as "some instant ability" |
| V-2 | **Holds.** `StanceAbilities::Only` holds ability names (`catalog/modes.rs`, validated against the archetype's abilities, never a mode switch); admission, the card and the cast path read the stance through the same list. Confirmed by P-6 (WP3) |
| V-3 | **Graviton Beam only.** The `ReExecutable` abilities of 5.0.14 (`liberty` AbilData:507 `MULERepair`, :743 `GravitonBeam`, :1136 `Repair`, :1272 `MedivacHeal`, :3846 `HerdInteract`, :3889 `Shatter`; `swarm` :1356–1441 the five pickups and `MassiveKnockover`, :1504 `WidowMineAttack`; `void` :1542 `OracleStasisTrapActivate`; `balancemulti`/`voidmulti` `ShieldBatteryRechargeEx5`, `RavenRepairDroneHeal`, `NexusShieldRecharge`, `ShieldBatteryRechargeChanneled`) against every cast ability of `units.ron` and `structures.ron` (Abduct, Assault Mode, Blinding Cloud, Blink, Burrow, Cloak, Defender Mode, Explode, Fungal Growth, Graviton Beam, High Impact Payload, Inject Larva, Lunge, Microbial Shroud, Neural Parasite, Psionic Storm, Salvage, Shadow Stride, Siege Mode, Spawn Creep Tumor, Summon Nydus Worm, Surveillance Mode): only Graviton Beam is modelled as a cast ability. Repair and the heals are not cast abilities here (out of D-5's reach); no row registered |
| V-4 | **Holds.** The weapon missile's phase law is three small functions in `combat_resolution/missile_flight.rs`: `MoverTick::of(phase, speed)` (one tick's path and next speed), `enter_due_phases(mover, phase, travelled, remaining, speed)` and `current_phase(mover, phase)`. They read only a `MissileMover`'s `phases`, so a spell missile can call them once their visibility is widened to the crate and the phase list is passed (WP6); no combat code is copied, S-A5 does not fire |
| V-5 | **No new mismatch.** The three `LaunchMissile` nodes of `ability_effects.ron` against their movers: `fungal_growth` flies `FungalGrowthWeapon` (`void` MoverData:13–25: `Speed 100`, `MaxSpeed 12`, `Acceleration 1000`), constant 0.672 from the first tick, as shipped; `abduct_tongue` flies `YoinkMissile` (`swarm` MoverData:143–152, parent `MissileDefault`, `core` :13–25): from rest at `Acceleration 3200` (10.04 per tick², above its `MaxSpeed 18.75` = 1.05) it is at 1.05 after its first tick, and its second phase sets no value, so it carries 1.05 on: the shipped constant 1.05; `neural_parasite` flies `InfestorNeuralParasite` (`liberty` :111–125), the two phases of §2.2 rule 6: the B-325 row, restated in `DESIGN.md` §4. Script and table: `~/scratch/batch2-build/census/` |
| V-6 | **Found.** `MorphBackToGateway` applies the disabler at its finish: `balancemulti` AbilData:594–600 and `voidmulti` :700–706, `InfoArray[0]` `SectionArray[Abils]` `EffectArray[Finish]` `UpgradeToWarpGateAutoCastDisabler`, a `CEffectApplyBehavior` on the caster (`balancemulti` EffectData:792–795), the buff of G1 (`balancemulti` BehaviorData:490–496) |
| V-7 | **Census below (§1.1).** 59 weapon specs (53 on units, 6 on structures); 46 take the default 1, 13 another value |
| V-8 | **Holds in outcome; no new field.** A non-queued switch of a unit with no channel is committed at command admission (`mode_switch.rs` `order_switch` → `execute_switch_now` → `try_cast_as` → `commit_switch`). A switch at the queue's front, however, is cast by the movement phase (`locomotion.rs` `switch_motion`), which already waits for rest: `cast_start` gives `WaitForRest` when the stance's deceleration is finite and the glide step is non-zero (`glide_step`, the existing goal-less braking), and `Halt` on the tick the unit is at rest. So D-6 needs no held state: admission puts the switch at the front of the queue, in place of the unit's orders, when the switch would not cast at once (`casts_at_once` false), as a targeted cast out of a halt already does (`world/commands.rs`); the existing queue entry is the held switch. S-A3 does not fire: no movement code changes |
| V-9 | **Holds.** `mode_channel_timing(spec, leaving, timings, completed)` (`world/abilities.rs`) needs only the mode, the archetype's `UpgradeCatalog::mode_timings` and the owner's completed slugs, all of which `presentation.rs` and `landing.rs` can reach (the latter through `StanceResearch`) |

### 1.1 V-7: `RangeSlop` of every weapon row

5.0.14 sets `RangeSlop 1` on `CWeapon default` (`core` WeaponData:13). The script resolves every weapon's value over
the eight layers with its parent chain (`census/rangeslop.py`, 116 weapons); only these set another value:
`GlaiveWurm` 2 (`liberty` WeaponData:402), `PrismaticBeam` 2 (`liberty` :130), `VoidRaySwarm` 2 (`void` :167; its
`Dummy`, `Enhanced` and `DisplayDummy` 2), `KaiserBlades` 1.25 (`voidmulti` :126), `ThermalLances` 0 (`liberty` :505),
`ThermalLanceAir` 0 (`void` :130), `LongboltMissile` 0 (`liberty` :308), `ImpalerTentacle` 0 (`liberty` :372),
`AcidSpew` 0 (`liberty` :383), `PhotonCannon` 0 (`liberty` :537), `LiberatorAGWeapon` 0 (`balancemulti` :125),
`Oracle` 0 (`void` :98), `RepulsorCannon` 0 (`swarm` :266), `MothershipBeam` 4 (`voidmulti` :398),
`MothershipCoreWeapon` 0, `MothershipPurifyWeapon` 0, `RenegadeLongboltMissile` 0, `OracleDisplayDummy` 0 and
`PurifierBeamDummyTargetFire` 4. Every weapon spec of the catalog (`census/weapons.py`) maps to its 5.0.14 weapon
(from the row's own citations and the `WeaponArray` of its unit) as follows.

| Row (slot) | 5.0.14 weapon | `RangeSlop` |
|---|---|---|
| `sonic_bat` (weapon, air) | `GlaiveWurm` (Mutalisk) | 2 |
| `prismatic_saucer` (weapon, air) | `VoidRaySwarm` (Void Ray, `void` UnitData:1423, `swarmmulti` :768) | 2 |
| `stag_behemoth` (weapon) | `KaiserBlades` (Ultralisk) | 1.25 |
| `tripod_annihilator` (weapon) | `ThermalLances` (Colossus) | 0 |
| `sky_bastion` (Defender Mode ground override) | `LiberatorAGWeapon` | 0 |
| `flak_array_dome` (air) | `LongboltMissile` (Missile Turret) | 0 |
| `tesla_sentinel_dome` (ground, air) | `PhotonCannon` | 0 |
| `thorn_lasher_dome` (ground) | `ImpalerTentacle` (Spine Crawler) | 0 |
| `spore_spire_dome` (air) | `AcidSpew` (Spore Crawler, `liberty` UnitData:8805) | 0 |
| Every other spec: `welder_drone`, `pulse_bot` (2), `rhino_beetle`, `psi_grey`, `railgun_crawler` (and its Siege override), `flying_saucer`, `shock_golem`, `jet_jumper`, `specter_android`, `napalm_wheeler`, `colossus_mech` (3, and its High Impact override), `vector_interceptor` (and its Assault override), `sky_bastion` (air), `cloak_gunship`, `grav_harvester`, `warp_strider` (2), `prism_weaver`, `astral_vagrant`, `cerebral_elder`, `shadow_visitor`, `void_goliath`, `mothership_carrier` (2), `saucer_interceptor` (2), `nectar_worker`, `razor_mantis`, `volatile_tick`, `mortar_stag`, `thorn_viper` (2), `sky_leviathan`, `spore_matriarch` (2), `hive_matron` (3), `brood_mite`, `burrow_scorpion` (burrowed override, `LurkerMP`), `planetary_bulwark_dome` | each its unit's weapon (`FusionCutter`, `GuassRifle`, `AcidSaliva`, `PsiBlades`, `90mmCannons`/`CrucioShockCannon`, `IonCannons`, `PunisherGrenades`, `P38ScytheGuassPistol`, `C10CanisterRifle`, `InfernalFlameThrower`, `ThorsHammer`/`JavelinMissileLaunchers`/`LanceMissileLaunchers`, `LanzerTorpedoes`/`TwinGatlingCannon`, `LiberatorMissileLaunchers`, `BacklashRockets`, `ParticleBeam`, `ParticleDisruptors`, `DisruptionBeam`, `Adept`, `HighTemplarWeapon`, `WarpBlades`, `PhaseDisruptors`, `InterceptorLaunch`, `InterceptorBeam`, `Spines`, `Claws`, `VolatileBurst`/`VolatileBurstBuilding`, `RavagerWeapon`, `NeedleSpines`, `ParasiteSpore`, `BroodlingStrike`, `Talons`/`AcidSpines`, `NeedleClaws`, `LurkerMP`, `TwinIbiksCannon`), none of which sets `RangeSlop` | 1 |

The derived Nocturne Coven rows copy their Swarm twins' weapons, so they take the same values.

### 1.2 §8 counters (events (a)–(d), the latent work packages)

The pinned worlds are the three golden replays (`golden_replay.ron`, `golden_replay_orders.ron`,
`golden_replay_coven.ron`), the matrix (`matchup_matrix.ron`), the movement harness and the showcase scenarios. Their
commands were read instead of instrumenting a build, since each event needs a command no pinned world gives:

| Event | Pinned worlds that can raise it | Count |
|---|---|---|
| (a) a completed Smart Servos | No pinned world researches anything named `smart_servos` (`git grep` over `crates/sim_core/tests/fixtures`, `crates/sim_fixtures`, `assets/scenarios`) | 0 |
| (b) a Neural Parasite or Graviton Beam cast | The goldens give moves and attacks only; the matrix's scripted casts are Psionic Storm (2), Abduct, Fungal Growth and Blinding Cloud; the skirmish AI casts neither (F-A2) | 0 |
| (c) a `SwitchMode` admitted at a speed above the stance's deceleration | The matrix's and scenarios' switches are ordered at tick 0, at rest (`EnterModes`, the matrix's `mode:`), and no pinned world has a Drone analogue switch | 0 |
| (d) a completed back morph | No pinned world orders a morph of a Warp Gate analogue | 0 |

So no pinned world is predicted to move at WP1–WP5 (S-A1); the golden, pin and matrix tests check it after WP5.
Event (e) belongs to WP7 and is counted there.

### 1.3 Build findings (round A)

| # | Finding |
|---|---|
| V-2 addendum (WP3) | **One line of admission was needed.** Casting from burrow needed no code (V-2 holds), but a non-queued switch given to a unit holding a spell channel was silently not taken: `switch_order_admission` ends in `would_admit_switch`, whose `admit_cast` refuses an action-locked caster (`casts_nothing`), although `order_switch` already has the branch for a spell channel (replace the orders, issue the switch, end the channel with `Ordered`, cast it once the channel is gone). Admission now takes the switch from a unit with `Entity::channel`, as it does from one in a mode channel, so U-50's default holds (P-6). It reaches only a unit with both modes and a channelled ability: the Infestor analogue and its Coven twin, whose burrow ordered during an unburrowed Neural Parasite was ignored the same way before. No pinned world casts Neural Parasite (§1.2), so none moves |
| V-3 addendum (WP3): **S-A9 fired for B-324** | The re-cast cannot follow §2.2 rule 5 as P-7 states it. Graviton Beam's persistent carries `NoGravitonBeamInProgress` (`liberty` EffectData:1297; `ability_effects.ron` `require: without_statuses ["graviton_beam"]`), and the disable it refreshes lingers 8.93 ticks after the last pulse (`graviton_beam_tests.rs` `DISABLE_END`). The channel finishes at the last pulse, so a re-cast "as soon as possible" meets a target the effect refuses. Built as planned, the re-cast was admitted (cast admission does not read the persistent's validator), paid 50 energy, created nothing, finished at once and re-cast again: three payments in three ticks, nothing lifted. A player's own re-cast in that window loses its 50 energy the same way (scratch test: energy 150 → 100.06, no channel); registered as **B-364**. No source states whether 5.0.14's re-execution waits for the validator to pass (re-lifting about 9 ticks later) or gives the order up (so Graviton Beam never re-executes). The re-execution code and data were taken out of the WP3 commit; B-69's part shipped. Proposed amendment: first mirror the validator in Graviton Beam's `target_filter` (`without_statuses: ["graviton_beam"]`, as Neural Parasite mirrors its missile's, fixing B-364), then choose (a) the re-cast is tried once at the channel's end and the refusal ends the order (default, the reading of "unless" the data give) or (b) the kept order waits while the only refusal is the target's lingering status |
| V-8 in practice (WP4) | Held as V-8 says; see §2 |

## 2. WP4: the wait to stop

As V-8 found, the held switch needs no field: `order_switch` (`world/mode_switch.rs`) asks `casts_at_once` (the
movement phase's own `cast_start` on the unit's motion entry) whether a non-transient, non-gliding switch would halt
now. When it would not, the switch is issued as the unit's only order and cast by the movement phase's
`switch_motion`, which already brakes a unit at the front of a switch by `CastStart::WaitForRest` (the goal-less
glide at the stance's deceleration) and casts on `Halt`. Every unit whose stance brakes within a tick (its
deceleration at least its stance speed: `MotionEntry::deceleration` is `None`) or that stands still still takes the
`Halt` branch and switches on the command's tick, so only the Drone analogue and its Coven twin change (P-10: a
moving Drone analogue channels after exactly the ticks the braking law gives, a Siege Tank analogue on the move
sieges on the order's tick). No movement code changed (S-A3).

## 3. S-A1 after WP1–WP5

On the round A head (WP5 `d66134d2`), native release: `golden_replay_tests` (5 passed: the three goldens at every
checkpoint, stability within one process, orders at tolerance zero), `sc2_who_wins_matchup_matrix_tests` (4
passed: every battle's outcome at its seeds of record), `scenario_tests` (29 passed) and
`determinism_lockstep_tests` (3 passed). Schema 90 throughout; no pinned world moved, as §1.2 predicted. The
package gate's full selection (debug, `wasm32-wasip1`, the movement harness pins) is the verifier's.

## 4. Round B: Amendment 1 and WP6's trace-identity probe (S-A2)

- **Amendment 1** (`0c940727`): B-364's filter and the re-cast. Native release on that commit, schema 90:
  `golden_replay_tests` 5/5, `sc2_who_wins_matchup_matrix_tests` 4/4, `scenario_tests` 29/29: unchanged, as the
  amendment requires (no pinned world casts Graviton Beam, §1.2).
- **WP6 probe** (`7dd84749`: the spell missile movers built, the flight state and the disabler countdown both listed
  `unhashed`, schema 90). Native release: `golden_replay_tests` 5/5, `determinism_lockstep_tests` 3/3,
  `sc2_who_wins_matchup_matrix_tests` 4/4, `scenario_tests` 29/29 (`~/scratch/batch2-build/wp6-probe.log`).
  **S-A2 did not fire.** `176c6614` then encodes both at schema 91.

## 5. Round B: WP7's (e) counter and the matrix restatement (Q0190 (a))

The counter: a scratch probe in `combat::release_swing` (not committed) printed every release whose outcome under
the weapon's `range_slop` differs from its outcome under the old constant 0.5. Before the first such release a
world steps exactly as before, so the first one is the world's first difference.

| Pinned world | (e) events | Outcome |
|---|---|---|
| The three goldens (`golden_replay`, `_coven`, `_orders`) | 0 | Checkpoints move by the schema only |
| The Horizon pins (`horizon_wp21`, `_wp23`, `_pocket`), `scenario_tests` | 0 | Move by the schema only |
| The matrix at its seeds of record, every battle but 27 | 0 | Unchanged (outcome logs `matrix-outcomes-base.log`, `-head.log`, 248 rows each) |
| Battle 27 (100 Zergling analogues against 8 Ultralisk analogues), seed 22 | 3 | Red keeps all 8; red lead hull 233.57 → 195.70 |
| Battle 27, seed 3203386110 | 1 | Red keeps all 8; red lead hull 339.27 → 338.77 |
| Battle 27, seeds 11 and 33 | 0 | Unchanged |

First differences (`slop-events-matrix.log`): seed 22, tick 132: Ultralisk analogue 105's Kaiser Blades cleave at
Zergling analogue 89, 0.692 beyond its band at the release, now discharges (slop 1.25; 0.5 cancelled it); seed
3203386110, tick 310: Ultralisk analogue 103 at Zergling analogue 46, 0.864 beyond, now discharges. Every event
is a discharge at a target beyond its band that the old constant cancelled: no swing cancels at a target inside its
range and no unit stands while able to fight (the matrix claims hold), so **S-A4 did not fire**. The winner and the
claim of battle 27 are unchanged on every seed: a genuine 5.0.14 fix (B-6) that moves only the survivors' hulls,
allowed by Q0190 (a).

The (e) counter names no 0-slop weapon: no pinned world releases a Colossus, Liberator Defender or static defence
swing at a target that moved out during its wind-up.

## 6. Round B: the re-record (WP9)

On the WP8 tree `e757536c` (`~/scratch/batch2-build/pins.log`, `pins2.log`), native release, `sim_core` and
`sim_fixtures` in full: the three goldens (12, 60 and 20 checkpoints) and the 16 checksum pins re-recorded at schema
91 (`horizon_wp21_tests` 8, `horizon_wp23_tests` 5, `horizon_pocket_tests` 1, `target_acquisition`'s small battle
27, `fixture_tests`' default sandbox). The scratch (e) counter ran over every one of them: no release in any pinned
world is decided differently by the per-weapon slop, so each moves by the schema alone, as WP6's probe showed for
the other two additions. The only (e) events of the whole suite are battle 27's (§5, in the matrix and in
`horizon_battle_checks_tests`' battles 26 to 29, whose claims hold).

The same run found three test catalogs written before `range_slop` was required (the harness corpus,
`crowd_edge_tests`, `second_line_tests`; each now states 1, the default) and `neural_parasite_tests` P-21, which
pinned the tentacle's old constant 0.672 per tick: it now checks each tick's path against the mean of the tick's two
speeds (B-325). After the re-record both crates' release suites are green.
