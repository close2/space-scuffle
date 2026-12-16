# Evidence: heal and repair (B-382)

Plan [`2026-12-16-heal-and-repair`](../plans/2026-12-16-heal-and-repair.md). Data: StarCraft II 5.0.14.94342, the
SC2Mapster SC2GameData copy (commit `5444e12f13`) in `~/scratch/combat_wp3_data/`, layers `core` → `liberty` →
`libertymulti` → `swarm` → `swarmmulti` → `void` → `voidmulti` → `balancemulti`, the latest layer that sets a value
winning. `liberty AbilData:N` is line N of that layer's file.

## 1. Verify items (WP0, settled before code)

| Item | Reading | Result |
|---|---|---|
| **V-1** re-approach | `core` AbilData:49 sets `Flags ReApproachable 1` on the `CAbilEffect` default, which `MedivacHeal` (`liberty` AbilData:1272–1300) does not override; `RangeSlop 1` (`core` AbilData:41) bounds how far the target may be while the effect runs. | The healer follows and resumes (D-5, Q0232 U-72 (a)). Built; test 5. |
| **V-2** stacking | Each cast creates its own `CEffectCreateHealer` (`liberty` EffectData:2851, :2866); nothing in the effect or ability limits one per target. | Several healers stack, each with its own drain. Built: each healer has its own `HealingState`; test 7 runs two repairers on one target. |
| **V-3** full target | `MedivacHeal` and `Repair` carry the target filters and the effect's own validators; the engine refuses a healer on a target with nothing to restore (`RequiresHealTarget`, `RequiresRepairTarget` errors). | Refused before the approach; the right click falls back to the next smart row (Q0232 U-71 (a)). Built: `healer_admits_target`; test 4. |
| **V-4** morphed rows | Production, salvage and the morph cost read the catalog row's `build_time_ticks`, `mineral_cost` and `gas_cost`; the morphed row (the Orbital analogue) carries its own. | Repair's rate and price read the target row's own values, as production and salvage do. |
| **V-5** sorts | `TSAlliancePassive` ranks by alliance only; with one player a side every candidate of a healer is its own owner's, so it never decides. `AcquireAttackers 1` is not modelled. | `TSAlliancePassive` dropped as a no-op; `AcquireAttackers` recorded (plan §14). |
| **V-6** Caduceus Reactor | `voidmulti` AbilData:429–433 adds `Research4` `MedivacCaduceusReactor` (100/100, 70 s, `LearnCaduceusReactor`) to `FusionCoreResearch`; `balancemulti` AbilData:358–370 overrides only `Research1`–`Research3`, so the entry is inherited and offered in 5.0.14 multiplayer. `voidmulti` UpgradeData:960–962: `Medivac` `EnergyRegenRate` × 2. | Offered. Filed as **B-386** (open, for a later plan; it changes energy regeneration, not healing). |

**The SCV's card slot (D-10).** `liberty` UnitData:4772 (inside `CUnit id="SCV"`, :4722): `LayoutButtons Face="Repair"
AbilCmd="Repair,Execute" Row="2" Column="2"`. The Medivac's Heal: UnitData:5487, `Row="2" Column="0"`.

**Numbers (§17, re-verified on `origin/main` `27a14f66`, 2026-12-16).** `CHECKSUM_SCHEMA_VERSION` is 94 on `main`;
no local branch or worktree claims 95 (common.md assigns 95 to this build), so the plan's schema step is **95**.
B-385 and B-386 are registered in `DESIGN.md` §4 here; B-387 stays reserved. Matrix battles 51–52 are free.

## 2. Build: probe, re-record and battles (WP5–WP8)

**Probe at schema 94 (S-1, S-2).** With the whole capability built, the rows in `units.ron` and `Entity::healing`
left unhashed (commit `adcbbeb8`, schema 94), the four goldens (`golden_replay`, `_orders`, `_coven`, `_swarm`)
reproduced every recorded checkpoint, every pinned world checksum reproduced (`sim_core` lib's
`SMALL_BATTLE_27_CHECKSUM`; `horizon_pocket_tests`, `horizon_wp21_tests`, `horizon_wp23_tests`; `sim_fixtures`
`fixture_tests`' `DEFAULT_SANDBOX_CHECKSUM`), and matrix battles 1–50 held their claims and survivors on every seed
(release build; logs `~/scratch/heal-build/probe94.log`, `pins94.log`). No golden or pinned world casts a heal or a
repair or switches a healer's autocast on (the Welder Drones in them keep Auto-Repair off; no Repair Shuttle is in
any of them), so S-1 and S-2 did not fire.

**The one re-record (WP8, schema 94 → 95).** `Entity::healing` is hashed after `holds` and the autocast key gains tag
4 (holder, index). The four goldens were re-recorded (20, 60, 12 and 20 checkpoints, every one changed by the schema
only) and the pins above re-pinned, each with its note; log `~/scratch/heal-build/rerecord.log`.

**Matrix battles 51–52 (S-3).** First run, traced on the four matrix seeds and four more
(`~/scratch/heal-build/trace/`):

| Battle | Seeds won by blue | Blue survivors | Life restored | End tick |
|---|---|---|---|---|
| `51_shuttle_heals_pulse_bots` | 8 of 8 | 3–7 of 7 (matrix seeds 5, 4, 4, 3) | 58–90 | 211–296 |
| `52_welders_repair_thor` | 8 of 8 | 5 of 5 | 0–19 | 97–101 |

Both claims hold; nothing was tuned. In 52 the Thor analogue kills the three bots with its first three shots, so the
drones repair only what the bots dealt before (35 life at most); `battle_52_keeps_the_thor_above_85_percent_and_pays_per_point`
checks the 85 % floor and the price per point on every matrix seed.
