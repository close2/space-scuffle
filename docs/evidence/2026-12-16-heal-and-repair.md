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

## 3. Throughput re-run (S-4)

The first A/B (single runs on a noisy host) lost 6.1 % / 4.4 %, so S-4 was re-run by `~/scratch/heal-build/BENCH2.sh`: five alternating
rounds per side (base first, then branch), each `cargo bench -p sim_core --bench throughput` under `gate.lock`. Base is the merge-base
`3c65d190`; branch is `d38c7378`. Logs `~/scratch/heal-build/bench2/{base,branch}_{1..5}.log`. The pre-set stop line is: any scenario where
the branch's median is more than 2 % below base's. Each cell is ticks/s (the bench's own median of 3 inside one run); the delta is branch
median over base median.

Load average (1 min, read after each run): base 188.78, 41.60, 35.61, 22.00, 188.03; branch 32.15, 23.32, 24.67, 189.21, 144.71.

| Scenario (map, units) | Base runs 1–5 | Base median | Branch runs 1–5 | Branch median | Delta | Branch min ≥ 25 | Stop line |
|---|---|---:|---|---:|---:|:--:|:--:|
| 64x64, 0 units | 2525 / 2030 / 2447 / 2330 / 2037 | 2330 | 2292 / 2551 / 1337 / 2555 / 1692 | 2292 | -1.6 % | yes | ok |
| 64x64, 100 units | 557 / 368 / 487 / 405 / 355 | 405 | 447 / 528 / 518 / 434 / 286 | 447 | +10.4 % | yes | ok |
| 64x64, 400 units | 65 / 61 / 39 / 59 / 37 | 59 | 49 / 61 / 54 / 31 / 55 | 54 | -8.5 % | yes | **FAIL** |
| 128x128, 400 units | 105 / 137 / 115 / 137 / 75 | 115 | 102 / 142 / 135 / 139 / 146 | 139 | +20.9 % | yes | ok |
| 256x256, 0 units | 125 / 154 / 135 / 126 / 101 | 126 | 143 / 158 / 158 / 147 / 159 | 158 | +25.4 % | yes | ok |
| showcase_canyon.scmap.ron, 400 units | 37 / 48 / 45 / 50 / 33 | 45 | 47 / 51 / 51 / 31 / 50 | 50 | +11.1 % | yes | ok |
| 64x64, 67 casters, 400 units | 68 / 95 / 66 / 71 / 58 | 68 | 67 / 64 / 97 / 59 / 86 | 67 | -1.5 % | yes | ok |
| 64x64, 12 hangar units, 200 units | 188 / 265 / 237 / 270 / 152 | 237 | 265 / 269 / 279 / 159 / 167 | 265 | +11.8 % | yes | ok |
| 64x64, 12 spawner units, 200 units | 290 / 236 / 271 / 244 / 161 | 244 | 274 / 282 / 283 / 150 / 161 | 274 | +12.3 % | yes | ok |
| 64x64, 12 razed structures, 100 units | 97 / 185 / 143 / 191 / 127 | 143 | 66 / 194 / 191 / 104 / 105 | 105 | -26.6 % | yes | **FAIL** |
| 64x64, 160 squad units, 80 units | 218 / 219 / 72 / 234 / 215 | 218 | 232 / 204 / 187 / 212 / 154 | 204 | -6.4 % | yes | **FAIL** |
| 64x64, 6 creep sources, 400 units | 49 / 56 / 54 / 53 / 40 | 53 | 55 / 54 / 53 / 31 / 33 | 53 | +0.0 % | yes | ok |
| 64x64, 20 power fields and 30 users, 100 units | 178 / 218 / 207 / 156 / 166 | 178 | 141 / 204 / 226 / 123 / 123 | 141 | -20.8 % | yes | **FAIL** |
| 64x64, 4 larva spawners and 30 eggs, 0 units | 667 / 1069 / 970 / 973 / 601 | 970 | 1078 / 1078 / 1051 / 1029 / 1079 | 1078 | +11.1 % | yes | ok |

**Verdict: S-4 FAILS.** 4 of 14 scenarios have a branch median more than 2 % below base's: 64x64 / 400 units (-8.5 %); 64x64, 12 razed structures / 100 units (-26.6 %); 64x64, 160 squad units / 80 units (-6.4 %); 64x64, 20 power fields and 30 users / 100 units (-20.8 %). Per the pre-set rule the build stops here and the autocast scan is to be profiled (the plan's S-4 action); nothing was tuned and nothing was re-run.

**Charter floor.** Every branch scenario meets 25 ticks/s: the lowest single branch run is 31 ticks/s and every branch median is at least 50.

**Reading, not a re-judgement.** The host was far from quiet: four of the ten runs ended at load above 140 (base 1, 5; branch 4, 5), which
the spread inside a side shows (e.g. 64x64 0 units branch 1337–2555, base 2030–2525). Seven scenarios have the branch median above base's and one is equal, so the
noise is larger than the 2 % line, and the four failures are not shown to be real losses or to come from the autocast scan; but the bar was set
before the run and is missed, so the verdict stays FAIL until a quieter measurement or a profile (the S-4 action) says otherwise.

### 3.1 Diagnosis by instruction count (the S-4 action)

The S-4 action ("profile the autocast scan") was carried out with a deterministic instrument: callgrind instruction counts,
which do not depend on host load (the method of the range-upgrades S-R5 run). Base is the merge-base `3c65d190`, branch is
`619fdf1c`, both by `git archive`. The driver (`~/scratch/heal-build/cg/make.sh`) is each tree's own throughput bench, copied
verbatim, whose `main` is replaced by one run of a scenario: its setup and warm ticks, then 0 or 300 measured ticks, with no
per-tick counting. Per-tick cost = (Ir at 300 − Ir at 0) / 300, one run each (callgrind is exact, so one run is enough).
Outputs: `~/scratch/heal-build/cg/r1/` (`summary.txt`, `pertick.txt`, `*.out`).

| Scenario (map, units) | Base Ir per tick | Branch Ir per tick | Change |
|---|---:|---:|---:|
| 64x64, 100 units (control) | 10.808 M | 10.822 M | +0.13 % |
| 64x64, 400 units | 86.711 M | 86.768 M | +0.07 % |
| 64x64, 12 hangar units, 200 units (control) | 20.249 M | 20.273 M | +0.12 % |
| 64x64, 12 razed structures, 100 units | 29.757 M | 29.793 M | +0.12 % |
| 64x64, 160 squad units, 80 units | 22.958 M | 22.983 M | +0.11 % |
| 64x64, 20 power fields and 30 users, 100 units | 25.297 M | 25.322 M | +0.10 % |

**Where the extra instructions go.** No bench scenario has a healer, so the autocast scan never searches: per tick it walks
the entities once to find none due in its stagger slot (`start_healer_autocasts` and `free_to_autocast`, about 3.5 k Ir per
tick at 400 units), and the healing pass walks them once to find no healing (`run_healing`). The largest new cost is hashing
each entity's `healing` field into the per-tick checksum (schema 95; `Option<HealingState>::encode`, about 5.8 k Ir per tick at
400 units). Together that is about 9 k of the 57 k extra Ir per tick at 400 units (0.01 %); the rest is spread thinly over
movement and checksum functions (e.g. `RingTerrain::fits` +96 k, `RingTerrain::append_blocked_arcs` −80 k), which is the
compiler inlining differently in a larger `sim_core`, not new work. There is no O(N²) search, no per-tick allocation and no
repair work over structures in these scenarios. The four scenarios that failed cost no more than the two controls that passed
(+0.07 % to +0.12 % against +0.12 % and +0.13 %).

**Conclusion.** The heal branch adds at most 0.13 % instructions per tick; nothing in it costs what the wall-clock deltas of
§3 (−6.4 % to −26.6 %) would need, so those deltas are host noise (load 23–189 during the runs). No code was changed: the
brief's fix applies only if the cost is real, and it is not. This is a diagnosis, not a re-judgement: S-4 is a wall-clock
ticks/s bar, so it is re-read unchanged by `~/scratch/heal-build/BENCH3.sh` (unit `ss-run-heal-bench3`: five alternating
rounds of the real bench under `gate.lock`, logs `~/scratch/heal-build/bench3/`, marker `bench3/DONE`). The S-4 verdict above
stays FAIL until that run is read.

### 3.2 Third wall-clock run (BENCH3), S-4 applied unchanged

`~/scratch/heal-build/BENCH3.sh` (unit `ss-run-heal-bench3`, exit 0, marker `bench3/DONE`) ran five alternating rounds (base first) of
`cargo bench -p sim_core --bench throughput` under `gate.lock`. Base is `3c65d190`, branch is `8e6adb20` (the code of `619fdf1c`; only
evidence differs). Logs `~/scratch/heal-build/bench3/{base,branch}_{1..5}.log`. The stop line is S-4 exactly as pre-registered and
unchanged (Q0162, no tuning): a branch median more than 2 % below base's on any of the 14 scenarios is a FAIL. Each cell is ticks/s
(the bench's own median of 3 inside a run); delta is branch median over base median.

Load average (1 min) read before each run: base 23.25, 24.65, 90.34, 18.49, 60.73; branch 43.49, 153.84, 41.57, 26.86, 32.39.

| Scenario (map, units) | Base runs 1–5 | Base median | Branch runs 1–5 | Branch median | Delta | Stop line |
|---|---|---:|---|---:|---:|:--:|
| 64x64, 0 units | 2593 / 2582 / 1713 / 2536 / 531 | 2536 | 2536 / 2551 / 2592 / 1660 / 2089 | 2536 | +0.0 % | ok |
| **64x64, 100 units** (control) | 563 / 569 / 298 / 556 / 498 | 556 | 500 / 556 / 571 / 439 / 554 | 554 | -0.4 % | ok |
| **64x64, 400 units** | 64 / 50 / 66 / 66 / 63 | 64 | 57 / 39 / 42 / 54 / 58 | 54 | -15.6 % | **FAIL** |
| 128x128, 400 units | 146 / 94 / 91 / 141 / 138 | 138 | 110 / 141 / 82 / 131 / 95 | 110 | -20.3 % | **FAIL** |
| 256x256, 0 units | 152 / 158 / 146 / 150 / 148 | 150 | 129 / 112 / 74 / 149 / 119 | 119 | -20.7 % | **FAIL** |
| showcase_canyon.scmap.ron, 400 units | 51 / 51 / 29 / 50 / 42 | 50 | 51 / 30 / 37 / 51 / 43 | 43 | -14.0 % | **FAIL** |
| 64x64, 67 casters, 400 units | 97 / 97 / 71 / 92 / 62 | 92 | 97 / 89 / 83 / 87 / 89 | 89 | -3.3 % | **FAIL** |
| **64x64, 12 hangar units, 200 units** (control) | 183 / 269 / 158 / 274 / 269 | 269 | 193 / 231 / 194 / 269 / 232 | 231 | -14.1 % | **FAIL** |
| 64x64, 12 spawner units, 200 units | 173 / 270 / 287 / 290 / 220 | 270 | 279 / 212 / 224 / 286 / 197 | 224 | -17.0 % | **FAIL** |
| **64x64, 12 razed structures, 100 units** | 189 / 191 / 162 / 137 / 180 | 180 | 181 / 188 / 176 / 171 / 160 | 176 | -2.2 % | **FAIL** |
| **64x64, 160 squad units, 80 units** | 215 / 209 / 188 / 236 / 185 | 209 | 175 / 211 / 223 / 229 / 208 | 211 | +1.0 % | ok |
| 64x64, 6 creep sources, 400 units | 53 / 53 / 47 / 53 / 33 | 53 | 47 / 51 / 56 / 50 / 55 | 51 | -3.8 % | **FAIL** |
| **64x64, 20 power fields and 30 users, 100 units** | 212 / 222 / 202 / 224 / 186 | 212 | 228 / 196 / 222 / 216 / 225 | 222 | +4.7 % | ok |
| 64x64, 4 larva spawners and 30 eggs, 0 units | 786 / 1098 / 848 / 1055 / 710 | 848 | 1068 / 1034 / 1061 / 1082 / 1077 | 1068 | +25.9 % | ok |

**Verdict: S-4 FAILS** (9 of 14 scenarios below the -2 % line; of the six named rows: 64x64/400 -15.6 %, hangar/200 control -14.1 %,
razed -2.2 % fail; squad +1.0 %, power +4.7 %, 64x64/100 control -0.4 % pass). Applied unchanged; nothing tuned, nothing re-judged.

**Reading, not a re-judgement.** The failing set moved between runs (BENCH2: 4 of 14, now 9 of 14, and only 64x64/400 and razed
fail in both), and its members include rows the branch cannot touch: 256x256 with 0 units (-20.7 %, no entity to scan), 128x128/400
(-20.3 %) and the hangar control (-14.1 %), while the branch was faster on the larva row (+25.9 %) whose base median sits on a low
run (710–1098). Branch runs 2 (load 153.84) and 3 account for several of the low cells. §3.1 measured the deterministic cost: +0.07 %
to +0.13 % instructions per tick on six rows including the four that failed in BENCH2, with no O(N²) work and no allocation. A
0.1 % instruction change cannot give -15 % to -21 %. The wall-clock deltas are host noise (loads 18 to 154 on a shared VM with another
agent), but the pre-registered bar is a wall-clock bar and is missed, so the verdict stays FAIL. **Charter floor** (25 ticks/s):
holds, the lowest single branch run is 30 ticks/s (canyon) and every branch median is at least 43. Filed as Q0253: whether S-4 is
restated as an instruction-count bar; default: keep the wall-clock bar and re-run at a quiet hour. **Answered 2026-12-20 (option 2): §3.3 applies the restated bar, verdict PASS.**

### 3.3 S-4 restated as an instruction-count bar (Q0253): verdict PASS

The owner answered Q0253 on 2026-12-20 with option (2): S-4 is, for this plan and later ones, an **instruction-count bar**: per tick,
callgrind `Ir` of the branch no more than 2 % above base on the scenarios, with the wall-clock run kept as the charter-floor
(25 ticks/s) check. It is applied as stated, to all 14 scenarios of `throughput_scenarios.ron`, nothing tuned (Q0162).

**Method.** As §3.1: base `3c65d190` and branch `619fdf1c` (the code of `8e6adb20`, which only adds evidence) by `git archive`; each tree's
own `crates/sim_core/benches/throughput.rs` is the driver (`cg/make2.sh`), its `main` replaced by one run of the chosen row that mirrors
`measure` (plain, larva and spell rows alike: setup, the row's warm ticks with its own commands, then 0 or 300 measured ticks, no timing),
default release profile. Per-tick `Ir` = (`Ir` at 300 − `Ir` at 0) / 300, one run each (callgrind is exact). Rows 1, 2, 7, 9, 10 and 12
come from §3.1 (`cg/r1/`, driver `make.sh`); rows 0, 3, 4, 5, 6, 8, 11 and 13 are new (`cg/r2/`, driver `make2.sh`; §3.1's driver
refused spell and larva rows). Row 1 was run again with the new driver as a check: base 10.807 M, branch 10.822 M, the same checksums
(`aa64a54947aedd24`, `2762bfa34a4f3413`) as §3.1. Outputs and scripts: `~/scratch/heal-build/cg/{r1,r2}/` (`run.sh`, `run2.sh`, `run3.sh`).

| # | Scenario (map, units) | Base Ir per tick | Branch Ir per tick | Change | Bar (+2 %) |
|--:|---|---:|---:|---:|:--:|
| 0 | 64x64, 0 units | 2.449 M | 2.450 M | +0.02 % | ok |
| 1 | 64x64, 100 units (control) | 10.808 M | 10.822 M | +0.13 % | ok |
| 2 | 64x64, 400 units | 86.711 M | 86.768 M | +0.07 % | ok |
| 3 | 128x128, 400 units | 41.659 M | 41.711 M | +0.13 % | ok |
| 4 | 256x256, 0 units | 38.894 M | 38.895 M | +0.00 % | ok |
| 5 | showcase_canyon.scmap.ron, 400 units | 119.663 M | 119.716 M | +0.04 % | ok |
| 6 | 64x64, 67 casters, 400 units | 57.514 M | 57.576 M | +0.11 % | ok |
| 7 | 64x64, 12 hangar units, 200 units (control) | 20.249 M | 20.273 M | +0.12 % | ok |
| 8 | 64x64, 12 spawner units, 200 units | 19.516 M | 19.538 M | +0.11 % | ok |
| 9 | 64x64, 12 razed structures, 100 units | 29.757 M | 29.793 M | +0.12 % | ok |
| 10 | 64x64, 160 squad units, 80 units | 22.958 M | 22.983 M | +0.11 % | ok |
| 11 | 64x64, 6 creep sources, 400 units | 101.269 M | 101.332 M | +0.06 % | ok |
| 12 | 64x64, 20 power fields and 30 users, 100 units | 25.297 M | 25.322 M | +0.10 % | ok |
| 13 | 64x64, 4 larva spawners and 30 eggs, 0 units | 5.507 M | 5.518 M | +0.21 % | ok |

Every one of the 14 scenarios has an `Ir` figure. The worst change is **+0.21 %** (row 13, larva; 11 k of 5.5 M per tick; the §3.1 profile of
the passes the branch adds, about 9 k per tick at 400 units, is the same order), against a bar of +2 %; the rows with nothing to scan (0, 4) change by
+0.02 % and +0.00 %.

**Charter floor (25 ticks/s), from BENCH3's wall-clock medians (§3.2) on the branch:** every scenario is at or above 43 ticks/s
(lowest median: showcase_canyon, 400 units, 43; next 64x64 / 400 units, 54; 6 creep sources, 51); the lowest single branch run is
30 ticks/s (canyon, load 154), above the floor too. The floor holds on every scenario.

**Verdict: S-4 PASS** under the restated bar (worst +0.21 % Ir per tick against +2 %; charter floor holds, lowest branch median 43
ticks/s). The wall-clock FAILs of §3 and §3.2 are not re-judged: they were measured on a host at load 18 to 189 and are explained by
§3.1 and this table (a 0.2 % instruction change cannot cost 15 %); under the restated bar they no longer stop the build. No code
changed for S-4.
