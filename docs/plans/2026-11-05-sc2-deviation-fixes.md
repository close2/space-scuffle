# Blueprint: Every Known Deviation From StarCraft II, Inventoried and Scheduled as Bugs

This plan carries out the owner's standing rule of 2026-11-05. It lists every place where the simulation, the
catalog or a project document is known to differ from StarCraft II, says for each one whether the owner has
sanctioned it, and schedules the rest as bug fixes. The packages are ordered by how much they change play.

> **Owner, chat, 2026-11-05:** "always use the SC2 mechanics unless I specifically tell to deviate and mention the
> deviation. When you see a deviation which has not been explicitly mentioned as deviation, consider it a mistake or
> bug."

**Status of this document.** Stage 1 blueprint under charter §6. Written on 2026-11-05 against `main` at
`a27ce2a`, with combat alignment WP0 to WP12 and WP15 to WP17 merged, the life-regeneration delay merged and the
turn-before-move plan proposed. Line numbers drift, so search for the quoted symbol. A claim that could not be
confirmed while planning is marked **verify**. A statement about StarCraft II without a citation is marked
**(unsourced)**. Each such statement is a research step of its package and is never a value to apply. No planning
probe was run, because a gate was running in the main checkout. Every effect named below is therefore expected,
not measured.

**What "StarCraft II" means here.** The reference is the one the audit uses: SC2Mapster SC2GameData at
`5444e12f13` ("SC2 5.0.14.94342"), layer chain `core → liberty → swarm → void → voidmulti`
(`docs/evidence/2026-11-04-catalog-time-audit.md` §2.2), cited as `layer` File:line. Liquipedia is the secondary
source, read as wikitext through `index.php?title=…&action=raw`, because the rendered pages return 403 to tools.
Where the two disagree, the data win, as in the audit.

**Questions.**

| Question | State | Where |
|---|---|---|
| The standing rule above | Given in chat, 2026-11-05. WP0 records it as closed question Q0051 and in charter §8 | WP0 |
| [Q0008](../questions/closed/) StarCraft II where the specification is silent | Superseded by the standing rule, which is stronger | WP0 |
| [Q0035](../questions/closed/0035-melee-contact-rules.md) melee contact rules | Answered "Option 1 (no change … for now), but documented/todo for future investigation" | Not a sanction; recorded bug B-50, WP16 |
| [Q0037](../questions/closed/0037-scan-ranges.md) scan ranges | Answered option 3, low priority | Combat alignment WP14; this plan moves it after WP4 here |
| [Q0050](../questions/open/0050-turn-before-move.md) turn before move | Answered (b) with the tolerance "one tick's turn" | Sanctioned rule S-3; turn-before-move plan |
| [Q0006](../questions/closed/) unreachable move | Owner's choice | S-4 (also matches StarCraft II) |
| [Q0007](../questions/closed/0007-combat-baselines.md) item 5, splash ignores cloak detection | "Keep all five as committed" | Matches StarCraft II, so it is not a deviation (S-2) |
| Q0052 (new, filed by WP0) | The sanctioned list S-1 to S-6, with default "treat as listed" | WP0 |
| Later questions | Each research step that cannot find the game's rule files one, with a default | §5, each WP |

---

## 1. Summary

1. **Inventory (§3).** 78 bug IDs (B-1 to B-78) in 13 areas. Six further items are sanctioned or are not
   deviations (S-1 to S-6, §4). Three bugs are being fixed elsewhere: B-31 `StationaryTurningRate` and B-40
   turn-before-move inside the turn-before-move package, and B-12 scan ranges as combat alignment WP14. 23 open
   questions about the game's behaviour (U-1 to U-23, §5) block a precise fix until they are researched, so every
   package that holds one begins with a research step.
2. **Work packages (§7).** WP0 to WP19, in order of gameplay impact:
   - rules that touch every battle and have a sourced fix come first (M-22, multi-strike timing, target selection);
   - then the damage model (attribute bonuses, spillover, splash geometry) and the units that today shoot
     targets they cannot shoot in StarCraft II;
   - then the non-time half of the catalog audit;
   - then capabilities, abilities and the economy, which are features with their own plans.
3. **Order against combat alignment.** This plan runs in lane B after the turn-before-move package. Combat
   alignment WP13's question closures (steps 1 to 4) are documentation and may run first. They close Q0035 and Q0045,
   and the closure texts must call what remains a recorded bug (WP0 gives the wording). WP13 step 5, the end-of-lane
   `DESIGN.md` Combat row, is folded into this plan's WP19, because WP1 to WP8 rewrite exactly what that row
   describes. Combat alignment WP14 (scan ranges) moves after this plan's WP4, because scan range decides what the
   new acquisition rule sees, and WP14 says itself that it should be measured on the final engagement rules (§6 D-1).
4. **Nothing is accepted by deferral.** A deviation that no package fixes stays in the bug register (WP0) under its
   ID until it is fixed or the owner sanctions it in words.

| WP | Title | Kind | Changes results? | Size |
|---|---|---|---|---|
| WP0 | Rule recorded, bug register, sanctioned-list question, wrong doc statements | docs | no | S |
| WP1 | M-22: a ready weapon that its turn aligns swings on the same tick | rule | yes: every battle with a hull weapon | S |
| WP2 | Air-only weapons no longer fire at the ground (Viking, Corruptor, Liberator AG) | data (+ test) | yes: battles 12c, 35 (verify); skirmish | S |
| WP3 | Stimpack only from the catalog; the life rule; start energy | rule + data | 25b only (verify) | S |
| WP4 | Target selection: threats, per-archetype attack target priority, keep the target, closest only after a loss | research + rule + data | yes: most multi-unit battles | L |
| (combat WP14) | Scan ranges (Q0037), now after WP4 | as planned there | yes | M |
| WP5 | Multi-strike timing: strikes spaced as the game spaces them, conditional second strikes | research + rule + data | yes: zealot, colossus, thor, phoenix, brood lord, carrier battles | M |
| WP6 | Bonus damage against any attribute | rule + data | yes: 18 (corruptor), 14 (thor air, none in matrix), baneling vs structure | M |
| WP7 | Shield-to-life spillover and the life-part minimum | research + rule | yes: battles with shielded targets | S–M |
| WP8 | Splash geometry: edge distance, per-weapon fractions, line, arc and bounce | research + rule + data | yes: 9a–10, 12a/b, 16a/b, 21, 26, 27, 34 | L (5 sub-packages) |
| WP9 | Catalog audit, non-time fields (D-10's field list for every identity), then data groups | research + data | yes | L |
| WP10 | Turning follow-ups: acquisition arc, the six mounts, turret idle return | research + rule + data | yes: 9a/b, 10, 2a–3, 12a/b, 21, 26 | M |
| WP11 | Random delays: weapon `RandomDelayMin/Max`, Siege Mode's random delay and the separate unsiege time | research + rule + data | yes: every battle (expected small) | M |
| WP12 | Acceleration and deceleration (air momentum) | rule + data | yes: air battles 12c, 16–19, 34, 35 | M |
| WP13 | Matrix capabilities: Immortal Barrier, Lurker attacks only burrowed, Charge, Concussive Shells, Phoenix fires while moving | separate rule + data per capability | yes: 2a–3, 21, 23b, 25b, 28, 30, (4) | L |
| WP14 | Projectile and vision rules: lifetime, what dodges a missile, revealing a hidden shooter | research + rule | expected none in the matrix | M |
| WP15 | Regeneration follow-ups: life of unfinished structures, energy regeneration delay, Stimpack and the delays, burrowed Roach | research + rule + data | none in the matrix (verify) | S–M |
| WP16 | Movement research plan: contact (Q0035), separation radius, push priority, M-19, M-21, backswing hold, leash, help and flee radii | research → own plan | — | plan only |
| WP17 | Economy and production plan: queue of 5, supply in production, rally, patch occupancy, faction construction, larva, warp-in, creep, power, cargo sizes, unload interval | → own plan | — | plan only |
| WP18 | Abilities plan: the 14 upgrades with no effect, the spell roster, modes, storm rules, Graviton Beam, Prismatic Alignment, broodlings, interceptors | → own plans | — | plan only |
| WP19 | Bookkeeping: `DESIGN.md` Combat row (combat WP13 step 5), doc 03/07/08, register, questions | docs | no | S |

---

## 2. Method

**Sources read for the inventory.**
- The combat alignment plan, Amendments 1 to 4 and §8 F-1 to F-8.
- Its evidence §12 to §14.
- The catalog time audit, every class E, **verify** and "not found" row, and §6, §7, §8, §10.
- The battle 33 investigation, §1.6, §1.8, §1.11 to §1.13, §2.3 to §2.6 and §7.1.
- Remediation plan §4.1 and §4.2. M-19 to M-22 are open; every S and M finding before them is fixed.
- The life-regeneration plan §8, F-1 to F-6.
- The turn-before-move plan (D-6, §8, R-4).
- Docs 03, 07 and 08; `DESIGN.md` §4.
- Open questions Q0007, Q0018, Q0034, Q0035, Q0037, Q0039, Q0041, Q0045 and Q0050. Q0018 and Q0034 concern
  measurement and CI layout, not game rules, so they sanction nothing here.
- The code: a read of `crates/sim_core/src` (target acquisition, combat, combat resolution, abilities, entity,
  economy, production, transport, vision, upkeep, upgrades, match state) and a grep of `sim_core`, `sim_map` and
  `sim_types` for "not modelled", "unlike", "deviat", "simplif", "approximat", "instead of" and "we do not". The
  grep found no gameplay hits: the code does not mark its own deviations. Two doc comments claim exact parity where
  the code differs: `combat.rs` ("exact shield spillover damage formulas") and `SplashSpec` ("StarCraft II
  standard").
- Liquipedia, read during planning (wikitext, 2026-11-05): [Automatic Targeting](https://liquipedia.net/starcraft2/Automatic_Targeting)
  and [Stimpack](https://liquipedia.net/starcraft2/Stimpack).

**Classes used in §3.**

| Class | Meaning | What happens |
|---|---|---|
| **S** | The owner sanctioned it in words, naming the deviation, or it is not a deviation | listed in §4; nothing changes |
| **P** | Being fixed by another package now | listed with a pointer |
| **B-rule** | Our code's rule differs from the game's, and the game's rule is sourced | fixed: rule commit (latent if possible), then data |
| **B-data** | A catalog value differs, and the reference is sourced | fixed: data commit, measured |
| **B-miss** | The game has a mechanic we do not model at all | fixed in a package or in its own plan; recorded bug until then |
| **B-?** | Ours differs from what StarCraft II probably does, but the game's rule is not sourced (§5) | research step first; then B-rule or B-data, or an owner question with a default |

**Gameplay impact.** Impact is judged by which matrix battles (`crates/sim_core/tests/fixtures/matchup_matrix.ron`,
50 battles) and which golden replays a fix can reach, and by whether skirmish play (`client`) sees it.
**Matrix-wide** means every battle with that kind of unit.

---

## 3. Inventory

IDs are stable. WP19 copies them into the bug register. "Where" names files under `crates/sim_core/src/` unless
another path is given.

### 3.1 Weapon timing

| ID | Deviation | StarCraft II (source) | Ours (where) | Class | Impact | Effort | WP |
|---|---|---|---|---|---|---|---|
| B-1 | A ready weapon that is not aligned swings one tick late, even when this tick's turn aligns it (M-22) | Turn and attack in one motion: the swing starts once the target is inside the arc, with no extra loop (remediation §4.2 M-22; `CWeapon` `Arc`/`ArcSlop`, audit §10.3) | `combat.rs` `step_ready_weapon` slews and enters `RotatingToTarget` without checking alignment again | B-rule | matrix-wide, 1 to 4 ticks per new target (evidence §14.4: 18 battles moved) | S | WP1 |
| B-2 | Every strike of a multi-strike weapon lands on the same tick | Zealot's second strike 0.2 Normal s later (5 ticks), and only if the target is within 2.1 (investigation §1.5, `liberty` EffectData:1919 chain). Phoenix: 2 missiles, one per side (`liberty` EffectData:1961, `PeriodCount 2`). Others are a per-weapon `PeriodicPeriod` in the effect chain (**verify** per weapon) | `combat_resolution.rs` `apply_weapon_hit` loops `attacks_count` in one tick | B-rule (zealot, Phoenix sourced); B-? (others) | 7, 8, 23a/b, 25a/b, 33 (zealot); 12a/b, 26, 35 (colossus); 14 (thor); 19, 20 (brood lord); combat F-4 | M | WP5 |
| B-3 | No random delay before firing | `RandomDelayMin −0.0625`, `RandomDelayMax 0.125` Normal s (`core` WeaponData:35–36), seeded per shot. Whether it lengthens the mean period is **verify** (investigation §1.4) | none; periods are whole ticks (combat F-3) | B-? | matrix-wide, expected under a tick a shot | M | WP11 |
| B-4 | Siege Mode: one fixed `cast_ticks` 71 | Siege 0.5 + 3.5417 Normal s plus `RandomDelayMax 0.5` (72 to 81 ticks); unsiege 3.5417 s with no 0.5 (63 ticks) (`liberty` AbilData:1308, :1323–1324, :1328; evidence §13.7) | `units.ron` `railgun_crawler` mode `cast_ticks: 71`; one field for both directions | B-rule + B-data | goldens and skirmish only; no matrix battle sieges | S–M | WP11 |
| B-5 | Damage point and backswing do not hold an automatically attacking unit in place | Not found (combat F-2). Damage point is "the time … when it can receive new commands" (investigation §1.8) | `locomotion.rs` holds the unit during wind-up only | B-? | matrix-wide if it differs | — | WP16 research |
| B-6 | Release slop 0.5 | `RangeSlop` 1 (investigation §2.3, `CWeapon` default; **verify** the line) | `combat.rs` `RELEASE_RANGE_SLOP = 0.5`, hard-coded for every weapon | B-data (and it should be per weapon) | matrix-wide, small | S | WP9 (field) |

### 3.2 Target acquisition

| ID | Deviation | StarCraft II (source) | Ours (where) | Class | Impact | Effort | WP |
|---|---|---|---|---|---|---|---|
| B-7 | The first criterion is "armed and holding an attack order" (20) over "armed" (19) | First criterion: a threat is a target with "a weapon that can return fire" at me, or the "Always a Threat to Attackers" flag (High Templar, Oracle, Disruptor, Widow Mine, Raven, unburrowed Lurker, Infestor, Swarm Host, Viper) (Liquipedia Automatic Targeting) | `combat.rs` `compute_threat_priority` | B-rule | matrix-wide wherever unarmed or cannot-hit units mix in (workers 22a, mixed air/ground 12c, 16a/b, 34) | M | WP4 |
| B-8 | Attack target priority is a hard-coded category: workers and unarmed units 10, detector structures 15, other structures 11 | A per-unit value (`AttackTargetPriority`): all units 20, workers included; Widow Mine and Interceptor 19; Larva and Cocoons 10; cannons, Planetary Fortress, filled Bunker and rooted Spine Crawler 20; Spore Crawler, Missile Turret and empty Bunker 19; other buildings 11 (Liquipedia Automatic Targeting; `UnitData` `AttackTargetPriority`, **verify** lines) | `combat.rs` `compute_threat_priority` | B-rule + B-data (new catalog field) | 22a (workers), skirmish: units ignore workers for armed units | M | WP4 |
| B-9 | The closest target is used for switching, with an invented margin of 1.0 | "Closest target" applies "only if the unit lost its previous target". A target is kept until it is no longer valid (dies, becomes invisible, goes up a ramp), leaves weapon range, or a higher-priority target enters (Liquipedia Automatic Targeting) | `target_acquisition.rs` `RETARGET_DISTANCE_MARGIN`, `decide_acquisition` | B-rule | matrix-wide focus pattern (investigation §5.3: the strongest single effect in battle 33 was through targeting) | M | WP4 |
| B-10 | No primary-weapon criterion | Third criterion: a unit with two weapons prefers targets for its primary weapon (Liquipedia) | none | B-rule | thor, viking, liberator, queen | S | WP4 |
| B-11 | No per-unit tie-break for step 4 | Hellbat, Thor, Battlecruiser and Ultralisk take the target that needs the least turning. Colossus, Immortal and an unsieged Siege Tank take the target closest to their previous target (Liquipedia) | none | B-rule + B-data (flag per archetype) | 2a–3, 12a/b, 14, 15, 26–28, 30, 35 | M | WP4 |
| B-12 | Scan range 8 to 12 on units, the sight radius (11) on armed structures, centre to centre | Per weapon the greater of `MinScanRange` and `Range` (Liquipedia; `WeaponData`; table in audit §11): 5 to 10.5 on units, 6 or 7 on structures, 13 in Siege Mode. Whether it is measured from the centres or the edges was not found; the owner chose edge to edge ([Q0057](../questions/closed/0057-scan-range-measuring-rule.md)) | `units.ron` `scan_range`; `catalog.rs` (structures); `target_acquisition.rs` | P | matrix-wide (26 or 15 battles move, combat evidence §15.3, §15.4) | — | Fixed by combat alignment WP14 Amendment 7 (`950b2bd`, `74d5491`, `8f77ddc`, `0a75c26`; Q0057, this plan's Amendment 7) |
| B-13 | Call-for-help radius 5, flee distance 5, pursuit leash 2 × scan range, abandoned target ignored for 2 s | Not found (§5). StarCraft II has unit alert and flee behaviour, but no radius or distance is sourced **(unsourced)** | `target_acquisition.rs` `CALL_FOR_HELP_RADIUS_SQ`, `HELPLESS_FLEE_DISTANCE`; `movement/tuning.rs` `PURSUIT_LEASH_SCAN_RANGES`, `ABANDONED_TARGET_TICKS` | B-? | skirmish; matrix where units are idle (13, held units) | — | WP16 research |

### 3.3 Damage model

| ID | Deviation | StarCraft II (source) | Ours (where) | Class | Impact | Effort | WP |
|---|---|---|---|---|---|---|---|
| B-14 | Bonus damage only against Armored and Light | Bonuses against any attribute, for example the Corruptor's +6 against Massive, the Baneling's +80 against Structure, the Archon's against Biological and the Thor's High Impact Payload against Massive (`EffectData` `AttributeBonus[...]`; **verify** each line in WP6) | `sim_types/src/weapon.rs` `bonus_armored`, `bonus_light`; `sky_leviathan` has `bonus_armored: 6` where the game has +6 Massive | B-rule + B-data | 18 (corruptor vs void ray, wrong bonus target), skirmish (baneling busts) | M | WP6 |
| B-15 | Shield break: the life part is `raw × (1 − shields ÷ mitigated)`, then life armour, then at least 0.5 | Shield armour first, then shields absorb, then the remainder minus life armour is "common knowledge but **not found** stated in a source" (investigation §1.8). Which remainder (raw-proportional or mitigated minus shields), and whether the 0.5 floor applies to the life part, is not sourced | `combat.rs` `mitigate_strike` | B-? | battles with shielded targets and shield upgrades (only once shield armour > 0: 23b, skirmish) | S–M | WP7 |
| B-16 | Splash fractions fixed at 100/50/25 % | Per-weapon fractions and radii (`EffectData` `CEffectEnumArea` `AreaArray`, **verify** per weapon) | `sim_types/src/weapon.rs` `SplashSpec` (three radii, fixed fractions) | B-rule + B-data | every splash battle | M | WP8a |
| B-17 | Splash distance is centre to centre | Area searches reach the unit's edge (`CEffectEnumArea` with the target radius **(unsourced)**, **verify**) | `combat_resolution.rs` `apply_splash` | B-? | every splash battle | S | WP8a |
| B-18 | Hellion, Lurker and Colossus splash is a circle around the target | A line along the attack (Hellion `InfernalFlameThrower`, Lurker spines, Colossus `ThermalLances` sweep) (`EffectData`, **verify** lines) | circular `SplashSpec` on `napalm_wheeler`, `burrow_scorpion`, `tripod_annihilator` | B-miss | 9a, 9b, 10, 12a, 12b, 21, 26, 35 | M | WP8b |
| B-19 | The Ultralisk's cleave is a circle | Cleave in an arc in front of the Ultralisk, at a fraction of the damage (`KaiserBlades` effect, **verify**) | `stag_behemoth` circular splash 0.5/1.5 | B-miss | 15, 27 | S–M | WP8c |
| B-20 | The Mutalisk's glaive does not bounce | 9, then 3, then 1 against up to two more targets (doc 07 row 8 states it; `GlaiveWurm` effect chain, **verify**) | `sonic_bat` single target | B-miss | 16a, 16b, 17, 34 | M | WP8d |
| B-21 | The Brood Lord's attack spawns no Broodlings | `BroodlingStrike` spawns Broodlings (`liberty` WeaponData:419; audit §8) | a 20 × 2 projectile | B-miss | 19, 20 | M | WP18 (own plan); WP8e records; fixed by plan [`2026-11-28-broodlings`](2026-11-28-broodlings.md) |
| B-22 | The Carrier's eight interceptors are one 8-strike weapon | Interceptors are units launched up to 8, `InterceptorBeam` period 3 Normal s (`liberty` WeaponData:632) | `mothership_carrier` weapon `attacks_count: 8` | B-miss | skirmish | L | WP18 |
| B-23 | Storm: hits structures; idle units flee it automatically (radius + 2) | Psionic Storm does not damage structures and units do not dodge it by themselves **(unsourced)** | `world/upkeep.rs` `step_hazards`; storm evacuation | B-? | 13 | S | WP18 (research), fixture 13 recorded |
| B-24 | Matrix battle 13's storm is radius 3, 20 every 10 ticks for 60 | Psionic Storm 80 over 2.85 Faster s, radius 1.5 **(unsourced, verify in `EffectData`/`AbilData`)** | `matchup_matrix.ron` battle 13 `hazard` | B-data (fixture) | 13 | S | WP18 |

### 3.4 Weapons a unit should not have, and mounts

| ID | Deviation | StarCraft II (source) | Ours (where) | Class | Impact | Effort | WP |
|---|---|---|---|---|---|---|---|
| B-25 | The Viking analogue shoots ground units in fighter mode | `LanzerTorpedoes` targets air only; ground attack needs Assault Mode (`liberty` WeaponData, `TargetFilters`, **verify** line) | `vector_interceptor` has `weapon` = its AA weapon; `catalog.rs` `weapon_against` falls back to `weapon` for ground targets | B-data | 12c and 35 (colossus counts as ground too), skirmish | S | WP2 |
| B-26 | The Corruptor analogue shoots ground units | `ParasiteSpore` air only (**verify** `TargetFilters`) | `sky_leviathan` `weapon` = AA weapon | B-data | skirmish | S | WP2 |
| B-27 | The Liberator analogue shoots ground units outside Defender Mode | `LiberatorAGWeapon` only in Defender Mode; `LiberatorMissileLaunchers` air only (`void` WeaponData:337 and the mode's morph, **verify**) | `sky_bastion` `ground_weapon` always active, `weapon` = AA weapon | B-data + B-miss (mode) | skirmish | S (+M for the mode) | WP2, WP18 |
| B-28 | Six mounts differ: Hellion, Immortal, Colossus, Lurker and Phoenix turrets are modelled as hull weapons; the Thor's air weapon as a turret | audit §10.5 (`liberty` UnitData:11603, :10791, :4099, :797; `swarm` UnitData:1805; `void` WeaponData:82) | `units.ron` `has_turret` and rates | B-data | 9a/b, 10, 2a–3, 28, 30, 12a/b, 26, 35, 21, 14 | S each, measured | WP10 |
| B-29 | One firing tolerance; no acquisition arc `Arc` ÷ 2 | `Arc` limits acquisition, `ArcSlop` widens it once engaged (audit §10.3, SC2Mapster editor reference) | `catalog.rs` `firing_half_angle` (one value) | B-rule | matrix-wide (small) | M | WP10 |
| B-30 | A turret keeps its last angle when idle | `CTurret` `Idle` behaviour, for example `ResetIfMoving` (`swarm` TurretData:32; audit §10.4) | `combat.rs` turret slew | B-rule + B-data | first shot after idling; tank in goldens | S | WP10 |
| B-31 | `StationaryTurningRate` not modelled | A second hull rate for a unit standing still; it differs for Siege Tank, Thor, Ultralisk and Hellion (audit §10.2) | one `turn_rate` | Fixed (Amendment 2) | 14, 15, 27; 9a/b, 10 | — | turn-before-move WP5 `2522e3f`, WP6 `408d3b7` |

### 3.5 Vitals, energy and Stimpack

| ID | Deviation | StarCraft II (source) | Ours (where) | Class | Impact | Effort | WP |
|---|---|---|---|---|---|---|---|
| B-32 | `Entity::apply_stimpack` hard-codes 10 life and 250 ticks; `issue_order` routes an immediate `UseStim` there, around the catalog and its unlock | Stimpack comes from the unit's ability data: Marine 10 life, 15 Normal s = 268 ticks (`liberty` AbilData:1229, BehaviorData:680); Marauder 20 life (`StimpackMarauder`, BehaviorData:604) | `entity.rs` `issue_order`, `apply_stimpack` (callers: the public `Entity::issue_order` path; the world path `world/commands.rs` `apply_stim` reads the catalog) | B-rule | 25b if it ever goes through `Entity::issue_order` (**verify**); scripts and tests | S | WP3 |
| B-33 | Stim is admitted at any life above 1 and leaves at least 1 | The cast needs more life than its cost (owner's answer to [Q0053](../questions/closed/0053-stimpack-at-low-life.md); the sources do not say) | `entity.rs` `prepare_overclock` (`hp <= 1`, `.max(ONE)`) | Fixed (Amendment 2) | 25b, skirmish | — | `ad0dcde` |
| B-34 | Units with energy start at maximum | `EnergyStart`, 50 for most casters, the Phoenix 50 (`liberty` UnitData:3727); others per unit (**verify** each, for example Queen and Ghost) | `entity.rs` spawn: `energy: archetype.max_energy` | B-data (new field) | no matrix battle spends energy; skirmish casters | S | WP3 |
| B-35 | No energy regeneration delay | `EnergyRegenDelay` exists; per-unit values not checked (life-regeneration plan F-3) | none | B-? | none expected | S | WP15 |
| B-36 | Life of unfinished structures regenerates | Not researched (life-regeneration F-4) | `world/upkeep.rs` | B-? | skirmish (Zerg) | S | WP15 |
| B-37 | Whether Stimpack's life cost restarts the regeneration delays | Not researched (life-regeneration F-2) | `entity.rs` `commit_overclock` does not touch `ticks_since_last_damage` | B-? | 22a/b do not stim; none | S | WP15 |
| B-38 | No burrowed Roach regeneration and no Tunneling Claws | Burrowed Roach regenerates faster (audit R2 note); Tunneling Claws allows moving while burrowed (doc 08) | no burrow ability on `rhino_beetle`; `tunneling_claws` has `effects: []` | B-miss | skirmish | M | WP15 (regeneration), WP18 (burrow) |

### 3.6 Motion

| ID | Deviation | StarCraft II (source) | Ours (where) | Class | Impact | Effort | WP |
|---|---|---|---|---|---|---|---|
| B-39 | Acceleration and deceleration are parsed but unused: speed changes are instant; the catalog copies `max_speed` into both | Ground units mostly 1000 (instant); air units, Hellion and workers have finite values, for example Mutalisk 3.5, Phoenix 3.25, Medivac 2.25 Normal (audit §4 class E rows, each with its line) | `catalog.rs` loads them; no system reads them (audit §2.3) | B-miss + B-data | air battles 12c, 16a/b, 17, 18, 19, 34, 35; 9a/b, 10 | M | WP12 |
| B-40 | Turn before move | `TurnBeforeMove` flag (audit §10.2) | — | Fixed (Amendment 2) | 14, 15, 27 | — | turn-before-move WP1 `6d7a9d5`, WP3 `b7d9f50` |

### 3.7 Unit capabilities that matrix battles use

| ID | Deviation | StarCraft II (source) | Ours (where) | Class | Impact | Effort | WP |
|---|---|---|---|---|---|---|---|
| B-41 | Immortal Barrier not modelled (M-20) | On damage, autocast absorb of up to 100 for 3 Normal s, cooldown 45 (`void` BehaviorData:97–101, `voidmulti` BehaviorData:278, AbilData:585–591) | `void_goliath` has no capability; battle 3 re-recorded to 176 with the gap named | B-miss | 2a, 2b, 3, 28, 30 | M | WP13a |
| B-42 | The Lurker attacks without burrowing, and moves while it attacks | The Lurker attacks only burrowed; burrowing takes time (`LurkerMP` weapon's requirement, **verify**) | `burrow_scorpion` armed while unburrowed; no burrow ability | B-miss | 21 | M | WP13b |
| B-43 | Charge is a speed bonus only | Charge also dashes: ×2.2 speed for up to 3.5 Normal s when an attack target is between 0.6 and 4 away, cooldown 10 Normal s, autocast (investigation §1.6, `liberty` AbilData:3825, BehaviorData:967, ValidatorData:183, :1697) | `upgrades.ron` `charge`: `move_speed_delta: 0.063` | B-miss | 23b, skirmish | M | WP13c |
| B-44 | Concussive Shells research does nothing; the slow is hard-coded and never applied | 50 % slow on hit, duration **verify** in `BehaviorData` (the code's 75 ticks is unsourced) | `upgrades.ron` `concussive_shells` `effects: []`; `entity.rs` `apply_concussive_slow` (75 ticks, called only by a test) | B-miss | 4 and 31 only with the research (none researched today); skirmish | M | WP13d |
| B-45 | The Phoenix cannot fire while moving | `AllowedMovement Moving` (`swarm` WeaponData:181); the Void Ray too (audit §10.6) | weapon state machine needs a stationary hull weapon | B-miss | 17, 18 (Void Ray); skirmish | M | WP13e |
| B-46 | The Viking cannot land (Assault Mode) | mode switch (**verify** `AbilData` `AssaultMode`) | no mode | B-miss | skirmish | M | WP18 |

### 3.8 Catalog values outside the time audit

| ID | Deviation | StarCraft II (source) | Ours (where) | Class | Impact | Effort | WP |
|---|---|---|---|---|---|---|---|
| B-47 | Non-time values were never audited except for the marine, zealot and Phoenix: damage, bonuses, strikes, ranges, life, shields, armour, attributes, costs, supply, sight, radii, cargo size, upgrade amounts | `UnitData`, `WeaponData`, `EffectData`, `UpgradeData` at `5444e12f13` | `units.ron`, `structures.ron`, `upgrades.ron` | B-data (unknown count) | potentially matrix-wide | L | WP9 |
| B-48 | Push priority 10 to 30, against the game's | `core` UnitData:59 default 10; per-unit overrides (investigation §1.13; 5.0.14 Ultralisk "push priority 0 → 1", doc 07 §1.1) | `units.ron` `push_priority` (doc 07's choice, not the owner's) | B-data | friendly crowding in every battle | S data, measured | WP16 (with contact) |
| B-49 | `separation_radius` is read by nothing; values differ from `InnerRadius` | `InnerRadius` 0.375 for marine and zealot (investigation §1.13) | `units.ron` `separation_radius` | B-? (which radius governs spacing is not found) | contact battles | — | WP16 |
| B-50 | Melee attackers pack around a solid enemy as `d4109e2` decided (K ≈ 4.25 in battle 33) | Not found (Q0035, combat F-1) | `steering.rs`, `movement/collision.rs` | B-? (deferred by the owner "for now"; not a sanction) | every melee battle; 33 | — | WP16 |
| B-51 | Neosteel Armor gives +2 armour to the Bunker only | Neosteel Armor's targets per `UpgradeData` at 5.0.14 **(unsourced; verify)** | `upgrades.ron` `neosteel_armor` | B-? | skirmish | S | WP9 |
| B-52 | Projectile speeds with several motion phases, and the High Templar and Spine Crawler speeds | Multi-phase movers (audit §8; class E); the HT and Spine Crawler movers are not in the data | `projectile_speed` fixed | B-? | 12c, 19, 35 (Viking), skirmish | M | WP14 |

### 3.9 Projectiles and vision

| ID | Deviation | StarCraft II (source) | Ours (where) | Class | Impact | Effort | WP |
|---|---|---|---|---|---|---|---|
| B-53 | Attack projectiles fuel out after 125 ticks | No generic timeout for attack missiles **(unsourced)** | `sim_types/src/weapon.rs` `max_projectile_lifetime_ticks` default 125 | B-? | none expected | S | WP14 |
| B-54 | A projectile fizzles when its target cloaks without detection | A target that dies or is loaded is not hit; whether cloaking or burrowing dodges a missile in flight is **(unsourced)** | `combat_resolution.rs` `ProjectileTargetLossBehavior::Fizzle` | B-? | skirmish | S | WP14 |
| B-55 | A shooter hidden by high ground or fog is never revealed to its victim | **(unsourced)**: doc 03 §2 says "attacking a high-ground unit reveals only a small splash around the attacker (or requires vision)", which is ambiguous | `world/vision.rs` | B-? | high-ground tests, skirmish | M | WP14 |
| B-56 | Detection uses the sight radius | `Detect` radius per unit, usually 11 **(unsourced; verify `UnitData`/`BehaviorData`)** | `world/vision.rs` (`is_detector` with sight) | B-? | skirmish | S | WP14 |
| B-57 | The edge cell of a line-of-sight blocker is seen from outside | Sight blockers hide their area from outside **(unsourced)** | `sim_map` vision | B-? | skirmish maps | S | WP14 |

### 3.10 Economy, production, construction and transport

All are B-miss or B-?, and no matrix battle uses them. Skirmish play sees them all. Each is planned in WP17's own
plan.

| ID | Deviation | Ours (where) | StarCraft II |
|---|---|---|---|
| B-58 | No production queue limit | `production/mod.rs` `queue_production_prevalidated` | 5 slots **(unsourced; verify)** |
| B-59 | Every queued job holds supply | production admission | supply is taken when production starts **(unsourced)** |
| B-60 | No rally points | none | rally points |
| B-61 | No mineral-patch occupancy: income grows linearly with workers | `economy/harvest.rs` ("a node has no worker limit") | one worker mines a patch at a time; one in an extractor |
| B-62 | One Terran-style construction model for every faction | `production/construction.rs` | Probe warps in and leaves; Drone is consumed; Protoss needs power, Zerg needs creep |
| B-63 | No larva, warp-in, creep or power | none | faction mechanics |
| B-64 | Cargo size equals supply | `transport/orders.rs` | a separate `Cargo` size (Zergling 1, Baneling 2, Thor 8) **(verify)** |
| B-65 | Unload sets every passenger down at once and stops the carrier | `transport/orders.rs` `set_passengers_down` | one at a time, also while moving **(unsourced)**; planned and fixed by plan [`2026-12-07-transport-unload-cadence`](2026-12-07-transport-unload-cadence.md) (`UnloadPeriod 1`) |
| B-66 | A blocked exit stalls production | `production/lifecycle.rs` | **(unsourced)** |
| B-67 | Next-patch radius 12, task reach 0.75, site patience 50 ticks, boarding reach 1.0 | `economy/`, `production/`, `transport/` | **(unsourced)** |

### 3.11 Abilities and upgrades with no effect

| ID | Deviation | Where | Class | WP |
|---|---|---|---|---|
| B-68 | 13 researchable upgrades change nothing (Psionic Storm left the list with plan `2026-11-10-spellcaster-mechanics` WP2b): Concussive Shells, Drilling Claws, Smart Servos, Personal Cloaking, Cloaking Field, Warp Gate Technology, Phase Blink, Shadow Stride, Tunneling Claws, Nanomuscular Swell, Adaptive Talons, Microbial Shroud, Neural Parasite | `upgrades.ron` `effects: []` | B-miss | WP13d (Concussive); WP18 (the rest) |
| B-69 | Only Siege Mode is a shipped ability. Cloak, burrow and blink mechanisms exist but no unit carries them. Missing: Medivac heal, repair, Queen inject and transfuse, the casters' spells (Feedback, Snipe, EMP, Guardian Shield, Force Field; Psionic Storm, Abduct, Fungal Growth and Blinding Cloud shipped by plan `2026-11-10-spellcaster-mechanics`), Viking and Liberator modes, Warp Prism phasing, permanent cloak (Dark Templar, Observer), Graviton Beam, Prismatic Alignment, KD8 Charge | `units.ron` `abilities` (only `railgun_crawler`) | B-miss | WP18 |
| B-70 | The Phoenix's Graviton Beam (combat F-5) | `flying_saucer` | B-miss | WP18 |

### 3.12 Documents that state a wrong StarCraft II fact or a deviation as fact

| ID | Statement | Where | Fix | WP |
|---|---|---|---|---|
| B-71 | "Random Delay (`-0.06s` to `+0.06s`)" | doc 03 §1.3 item 4 | −0.0625 to +0.125 Normal s (`core` WeaponData:35–36) | WP0 |
| B-72 | Energy "starts at `50` or `75`" while the engine starts at maximum | doc 03 §1.1 | correct the engine column after WP3 | WP3 |
| B-73 | Doc 07 claims mechanics we do not have: Mutalisk "Bounce: 3, 1", Ultralisk "Cleave AoE", Brood Lord "Spawns Broodlings", Carrier "Interceptor Swarm", Colossus "Sweep", Lurker "Wave", Corruptor "Caustic Spray vs Domes" | doc 07 roster | each cell names the bug ID until its WP lands | WP0 |
| B-74 | `combat.rs` module doc "exact shield spillover damage formulas"; `SplashSpec` "(StarCraft II standard)" | code comments | restated in WP7 and WP8a | WP7, WP8a |
| B-75 | doc 03 §1.4 "Turn Rate & Stationary Turn Rate" implies both are modelled | doc 03 | none: true since B-31 was fixed (Amendment 2) | — |

### 3.13 Hard-coded gameplay values with no source

These are bugs twice over: a charter §3.3 problem (identity-free, but not data) and a deviation until sourced.

| ID | Value | Where | WP |
|---|---|---|---|
| B-76 | Threat categories 20/19/15/11/10 | `combat.rs` `compute_threat_priority` | WP4 (B-8) |
| B-77 | Concussive slow 75 ticks at 50 % | `entity.rs` `apply_concussive_slow` | WP13d |
| B-78 | Storm evacuation margin +2 | `world/upkeep.rs` | WP18 |

---

## 4. Sanctioned, or not a deviation

These are **not** bugs. WP0 lists them in Q0052 so the owner can confirm the list in one answer. The default is
"treat as listed".

| ID | Item | Why it is not a bug |
|---|---|---|
| S-1 | doc 03 §3: configurable supply cap (default 200), unlimited selection, spectator zoom, RON data instead of SC2's editor data | The owner's words are quoted there ("unless some limitations are unnecessary"), and the table names each change. These are UI or data-format choices, not simulation rules. **Q0052 asks** whether this counts as "specifically telling to deviate". |
| S-2 | Splash hits cloaked units without detection (Q0007 item 5) | Matches StarCraft II: area damage hits undetected units (doc 03 §1.6; `target_acquisition.rs` `is_damageable`). It was a deviation from finding S-17's wording, not from the game. |
| S-3 | Turn before move, with a tolerance of one tick's turn (Q0050 (b)) | The owner chose the tolerance because the data has none. |
| S-4 | A move to an unreachable point walks to the nearest reachable one (Q0006) | The owner's choice, and the game does the same. |
| S-5 | 25 ticks per Faster second, whole-tick periods with round-half-up conversion | Doc 07 §2.1. Tick quantisation is inherent to a fixed-step engine. The game's 22.4 loops per Faster second also quantise. Sub-tick cadence (combat F-3) is B-3's research. |
| S-6 | Original names, lore and looks for every identity (Q0045: "we will create our own units later") | Presentation only. Every identity with a counterpart follows its mechanics (combat F-7). |

Explicitly **not** sanctioned, although an owner answer touches them:
- Q0035's "no change … for now": a deferral, not a deviation (B-50).
- Q0036 option 2: it chose the zealot's values but did not say "deviate" on the second-strike timing (option 3). So
  B-2 stands.
- Doc 07's push priorities: a document's choice, not the owner's (B-48).

---

## 5. StarCraft II behaviour this plan could not determine from a source

Each item starts a research step in its WP. The step reads the 5.0.14 chain, then Liquipedia, then SC2Mapster. If
the rule is still not stated precisely enough to specify and test, the WP files an owner question. The question
proposes a measurement in the StarCraft II editor or a unit tester, and its default is "no change; bug stays
recorded". Nothing is guessed.

| # | Question | Bug | WP |
|---|---|---|---|
| U-1 | Does the random firing delay lengthen the mean period, and how is it drawn (per shot, uniform)? | B-3 | WP11 |
| U-2 | Strike spacing for every multi-strike weapon other than the zealot and the Phoenix (Thor, Colossus, Brood Lord, Viking, Carrier) | B-2 | WP5 |
| U-3 | Shield break: which remainder reaches life, and does the 0.5 floor apply to it? | B-15 | WP7 |
| U-4 | Does an area search measure to the target's edge? | B-17 | WP8a |
| U-5 | Does a backswing or damage point hold an automatically attacking unit in place? (combat F-2) | B-5 | WP16 |
| U-6 | Can enemies push each other, and which radius governs unit spacing? (Q0035, combat F-1) | B-49, B-50 | WP16 |
| U-7 | Ally alert radius, flee distance and leash, if any | B-13 | WP16 |
| U-8 | Can a unit stim at life equal to or below the cost? (answered: no, [Q0053](../questions/closed/0053-stimpack-at-low-life.md)) | B-33 | WP3 |
| U-9 | Does a life-cost ability restart regeneration delays? (life-regeneration F-2) | B-37 | WP15 |
| U-10 | Do unfinished structures regenerate life? (life-regeneration F-4) | B-36 | WP15 |
| U-11 | Projectile lifetime; does cloaking or burrowing dodge a missile in flight? | B-53, B-54 | WP14; taken up by plan [`2026-11-23-vision-and-detection`](2026-11-23-vision-and-detection.md) (cloak half) |
| U-12 | Is a shooter on high ground or in fog revealed to its victim, and for how long? | B-55 | WP14; taken up by plan [`2026-11-23-vision-and-detection`](2026-11-23-vision-and-detection.md) |
| U-13 | Detection radius per detector | B-56 | WP14; taken up by plan [`2026-11-23-vision-and-detection`](2026-11-23-vision-and-detection.md) |
| U-14 | Does a sight blocker hide its edge cell? | B-57 | WP14; taken up by plan [`2026-11-23-vision-and-detection`](2026-11-23-vision-and-detection.md) |
| U-15 | Movers with several phases (Viking, Liberator, Banshee, Missile Turret, Phoenix); the High Templar and Spine Crawler movers | B-52 | WP14 |
| U-16 | Does the target's radius count toward weapon range? (investigation §1.11) | — (ours counts it) | WP9 research |
| U-17 | Are shots fired in one game loop at a target killed earlier in that loop wasted? | — (ours wastes them) | WP14 |
| U-18 | Does Psionic Storm hit structures, and do units dodge it? | B-23 | WP18 |
| U-19 | Queue size, supply timing, blocked exits and unload interval | B-58, B-59, B-65, B-66 | WP17; the unload interval: plan [`2026-12-07-transport-unload-cadence`](2026-12-07-transport-unload-cadence.md) |
| U-20 | Neosteel Armor's targets at 5.0.14 | B-51 | WP9 |
| U-21 | `EnergyRegenDelay` per unit | B-35 | WP15 |
| U-22 | The Siege Mode transformation: are the section delay and duration additive? (audit §8) | B-4 | WP11 |
| U-23 | The steering engine's own tuning (`movement/tuning.rs`: lookahead, flock weights, stall times, push relaxation): the game's mover is not documented | — (recorded only; replace a constant when U-6 finds the game's rule) | WP16 |

---

## 6. Design decisions

### D-1. Order by gameplay impact, cheapest certain fix first

1. Rules that act in every battle and whose fix is sourced come first: WP1 (M-22), then WP4 (targeting).
2. WP2 and WP3 slot early. They are small and sourced, and they remove wrong behaviour that skirmish players see at
   once (Vikings shooting marines; stim around its catalog).
3. Combat alignment WP14 (scan ranges) runs **after WP4**. Scan range only chooses candidates, and WP4 changes how
   a candidate is chosen. Measuring scan ranges on the old rule would explain the wrong mechanism, the risk WP14
   names itself (combat WP14 step 1).
4. Then the damage model, WP5 to WP8. Each changes how much an attack does, not whether it happens, and is
   measured.
5. **WP9 (non-time audit) comes after WP6 and WP8.** Those packages add the fields (attribute bonuses, splash
   fractions and shapes) that some audited values need. Otherwise the audit would defer many values on the
   "mechanism we do not model" ground.
6. WP10 to WP15 follow, in order of matrix reach.
7. WP16 to WP18 are research and planning packages for whole subsystems. They produce plans, not code, because each
   would need its own blueprint under charter §6.
8. **Against the requested order.** The orchestrator asked for this plan after turn-before-move and before combat
   WP13. Combat WP13's steps 1 to 4 are documentation (closing Q0035, Q0007, Q0037, Q0045) and need nothing from
   this plan, so they may run first. Holding them back would leave answered questions open. Its step 5 (the
   end-of-lane `DESIGN.md` Combat row) is absorbed into WP19 (§1 item 3).

### D-2. Mechanism before data; one cause per commit

As in combat alignment D-1:
- a rule commit is latent on shipped data where possible and proved bit-identical (matrix, battle 33, both goldens);
- data follows in its own commit, measured;
- a rule that cannot be latent (as M-22 cannot) is its own commit, measured, with the cause named;
- tests that would break for a reason other than the commit's cause are restated first, test-only, green before
  and after;
- mechanism tests use scratch archetypes in RON strings (C5).

### D-3. Measurement

Combat alignment D-5, unchanged, after every rule or data commit that can reach a unit a matrix battle spawns:

```bash
export CARGO_TARGET_DIR=/home/spacescuffle/scratch/cargo-target/<worktree-name>
cargo run --release --locked -p sim_core --example matchup_trace -- \
    --all-battles --seeds 16 --out ~/scratch/sc2_dev/<step>/matrix --compare ~/scratch/sc2_dev/<prev>/matrix/matrix.csv
cargo run --release --locked -p sim_core --example matchup_trace -- \
    --battle 33_24_marines_vs_12_zealots --seeds 64 --no-unit-csv --out ~/scratch/sc2_dev/<step>/b33
```

**Record** in a new evidence file `docs/evidence/<date WP1 starts>-sc2-deviation-fixes.md`, one section per
commit:
- the matrix delta (battles moved, survivors, end tick, lead hull, expectation failures on the seeds of record and
  on all 20);
- battle 33 on 68 seeds;
- the first golden checkpoint that differs;
- for multi-field data commits, each field alone (D-5 item 5).

Run long measurements in the background and read their logs.

### D-4. Expectations and goldens

- **Battle 33:** combat alignment D-6 (Q0044 option 1). Re-record to the smallest ranges that hold on the seeds
  of record, and rewrite the comment's distribution in every commit that moves it.
- **Any other battle:** a battle whose winner over its seeds changes is a **stop**: report it before
  re-recording (combat WP17 step 8 as amended). A single-seed flip is listed in the evidence.
- **No widening without a measured reason.** No expectation is widened without the measured reason (combat D-1
  item 6).
- **Goldens:** `golden_replay.ron` and `golden_replay_orders.ron` are re-recorded only in the commit whose cause
  moves them. The fixture header names the cause and the first differing checkpoint. Debug, release and
  `wasm32-wasip1` must reproduce. A change to the checksum schema bumps `CHECKSUM_SCHEMA_VERSION` in its own
  latent commit (new hashed fields: attack target priority, start energy, per-strike timers).
- **A hashed field with no behaviour change** (as in combat WP17 b and e) is proved by excluding it from the
  encoding in a throwaway run.

### D-5. Research gate

Every **B-?** and **B-miss** item starts with a research step. A documentation commit adds a section to
`docs/evidence/2026-11-04-catalog-time-audit.md`, or to the new evidence file for rules. Each value is cited as
`layer` File:line at `5444e12f13`, with Liquipedia wikitext as cross-check. The research decides one of:
1. **specifiable:** the rule commit follows;
2. **not found within half a day:** file an owner question (next free number). The default is "no change; the bug
   stays recorded under its ID". Go on with the next package.

Values are never invented, and a deferral never turns a bug into an accepted difference.

### D-6. Data-driven, per archetype

Every new rule reads catalog fields: an attribute-bonus map, splash fractions and shape, attack target priority,
threat flag, strike spacing, start energy, random delays, acceleration and turret idle behaviour. No identity may
appear in production Rust (C5), and `#[serde(default)]` is allowed only where the default is the game's engine
default and its doc comment says so. Otherwise the field is required, so a stale catalog fails to load, as in combat
D-8 item 1.

### D-7. Gate

Charter §4.3:
- `cargo gate quick` is optional while working;
- **`cargo gate package` once per package**, after merging `main`, before its final commit, with the stamp in
  the hand-back (for simulation changes it runs the golden replays in release and on `wasm32-wasip1`);
- the orchestrator runs `cargo gate merge <branch>`;
- documentation-only packages run the docs tier.

Work in a worktree with `CARGO_TARGET_DIR=/home/spacescuffle/scratch/cargo-target/<worktree-name>`, keep outputs
under `~/scratch/sc2_dev/`, and remove the target after merge (charter §7). Every commit names its WP and bug IDs.
Failing test first, with the red run in the hand-back. No `unwrap`; `expect` only with `invariant:`. Functions stay
under 100 lines (C8). Every new file begins with `//!` (C4).

---

## 7. Work packages

### WP0: The rule, the register, the sanctioned list (documentation)

1. **Q0051, closed at once.** File `docs/questions/closed/0051-sc2-mechanics-standing-rule.md`: the owner's
   sentence verbatim, dated, with "Effect: supersedes Q0008; every unsanctioned difference from StarCraft II
   5.0.14 is a bug".
2. **Charter §8.** Replace the Q0008 bullet with the standing rule (Q0051): "Use StarCraft II's mechanics. A
   deviation exists only where the owner has said so and named it; any other difference is a bug, recorded in the
   bug register until fixed." §8 is an owner-governed procedure section, and this edit carries the owner's own
   words. The orchestrator confirms the edit before merge.
3. **Bug register.** A new section in `DESIGN.md` (§4, after the table), "Known deviations from StarCraft II
   (bugs)". It has one line per open ID of §3 and links here. It does not repeat the table, and it is kept current
   by every WP. Set the Combat and Movement rows' "Known gaps" cells to point at it.
4. **Q0052** (open): the sanctioned list S-1 to S-6 of §4, with "confirm or name what to change", default "treat as
   listed".
5. **Doc fixes.** B-71 (doc 03 random delay); B-73 (doc 07 cells name their bug IDs); B-75 (doc 03 pointer).
6. **Combat WP13 hand-off wording.** For when it closes Q0035 and Q0045: the remaining items are "recorded bugs
   B-50 / B-28, B-29, B-31 in plan `2026-11-05-sc2-deviation-fixes`", not "accepted".

**Gate.** Docs tier. **Size.** S.

### WP1: M-22, a swing that its turn aligns starts on the same tick (B-1)

- **Test first** in `crates/sim_core/tests/hull_turning_tests.rs`, scratch archetypes:
  - `a_turn_that_aligns_the_weapon_starts_the_swing_on_that_tick`: rate 55.99, arc 11.25, target 40° off → the
    swing starts on tick 1, not 2;
  - `a_turn_that_does_not_align_waits` (guard);
  - the same for a turreted weapon.
- **Rule.** `combat.rs` `step_ready_weapon` checks alignment after its slew, exactly as `step_rotating_weapon`
  does. Share one helper (C8).
- **Not latent.** Measure (D-3); re-record per D-4. Expected: the melee and zergling battles of evidence §14.4 get
  back most of the 1 to 4 ticks.
- **Remediation plan.** M-22 row: "Fixed in `<sha>`".

**Size.** S (half a day).

### WP2: Air-only weapons do not fire at the ground (B-25, B-26, B-27 part)

1. **Research (in the commit message and evidence).** `TargetFilters` of `LanzerTorpedoes`, `ParasiteSpore`,
   `LiberatorMissileLaunchers` and `LiberatorAGWeapon`, and the Liberator's `AGWeapon` mode requirement. Cite the
   lines.
2. **Test first.** A shipped-data test finds every archetype whose `weapon` slot duplicates its `air_weapon`
   (same name) and asserts `weapon_against(Ground)` is `None` for those the data mark air-only. A
   `runtime_catalog_tests` test can do this by property, without naming identities.
3. **Data.** `weapon: None` for `vector_interceptor` and `sky_leviathan`. For `sky_bastion`, `weapon: None` and
   the `ground_weapon` stays only as Defender Mode's. Until WP18 adds the mode, the ground weapon is removed: the
   game's Liberator in fighter mode has no ground attack. B-27's mode part stays recorded.
4. **Measure** (12c, 35: the colossus is a cliff walker that `weapon_against` may resolve to the ground slot,
   **verify**), and re-record. Check `golden_replay*.ron` for these identities first.

**Size.** S.

### WP3: Stimpack from the catalog, its life rule, and start energy (B-32, B-33, B-34, B-72)

1. **Commit a (rule, latent).**
   - Delete `Entity::apply_stimpack`.
   - `Entity::issue_order` no longer special-cases `UseStim`. An immediate `UseStim` reaching an entity outside
     `SimWorld` is rejected with a typed error, because only the world knows the catalog and the unlock.
   - Restate tests that call it (`checked_movement_tests.rs` and others: grep) on `apply_overclock` with a scratch
     spec, first.
   - Prove bit-identical.
2. **Research U-8.** If sourced, **commit b (rule):** `prepare_overclock` refuses when `hp <= hp_cost` and never
   floors at 1. Latent if no fixture stims a unit at that life (**verify** in 25b's trace). If not sourced, file the
   question and keep today's rule.
3. **Commit c (latent).** `start_energy: f32` in `UnitArchetypeDef`, required, validated `0 ≤ start ≤ max`. Data =
   `max_energy` everywhere (bit-identical).
4. **Commit d (data).** Each caster's `EnergyStart` from `UnitData` (Phoenix 50, `liberty` UnitData:3727; the
   other ten cited). Measure: `golden_replay_orders.ron` hashes the spotter's energy, so it is re-recorded.
5. **Docs.** Doc 03 §1.1 engine column (B-72).

**Size.** S–M.

### WP4: Target selection as StarCraft II's (B-7 to B-11, B-76)

1. **Research.** For every identity:
   - `AttackTargetPriority` (`UnitData`);
   - the "Always a Threat to Attackers" flag (its `UnitData` name, **verify**);
   - which weapon is primary;
   - the step-4 tie-break class (least turning: Thor, Ultralisk, and the Hellbat if modelled; closest to the
     previous target: Colossus, Immortal, unsieged Siege Tank).

   Cite each, and cross-check with Liquipedia Automatic Targeting (quoted in §3.2). The "keep the target" rule
   comes from the same page. Write a table into the evidence file.
2. **Commit a (latent fields).** New archetype fields:
   - `attack_target_priority: u8`, required;
   - `always_a_threat: bool`;
   - `acquire_tie_break: AcquireTieBreak { Closest, LeastTurning, ClosestToPrevious }`, required;
   - which weapon slot is primary.

   Data set to reproduce today's categories exactly, so the commit is bit-identical. Checksum schema bump only if
   hashed (**verify**; the fields are archetype data, not entity state, so expected not).
3. **Commit b (rule).** The ranking becomes:
   - (1) threat: the candidate has a weapon that can hit me, or is flagged always-a-threat;
   - (2) attack target priority;
   - (3) primary weapon;
   - (4) the archetype's tie-break, applied only when the unit has no valid current target.

   Keep the current target while it is valid and in range unless a higher (1)–(2) candidate is in range. Delete
   `RETARGET_DISTANCE_MARGIN`. The id tie-break stays as the last deterministic key; it is not a game rule, but it
   only decides exact ties. Mechanism tests on scratch archetypes, one per criterion. Measure; this is the big
   one, so stop and report any battle whose winner changes.
4. **Commit c (data).** The reference priorities, workers 20 among them. Measure.

**Size.** L (3 to 4 days). **Then combat WP14** (scan ranges) runs as planned there.

### WP5: Multi-strike timing (B-2)

1. **Research U-2.** For each weapon with `attacks_count > 1`: the effect chain's per-strike delay and any
   condition (the zealot's 2.1). Cite the lines.
2. **Commit a (latent).** `strike_interval_ticks: u16` and an optional `followup_max_distance` per weapon. The data
   are 0 and none, so every strike lands on the swing's release tick as today: bit-identical. Strikes after the first
   are pending entity state. That state is hashed, so the checksum schema is bumped in this commit and the goldens
   are re-recorded with outcomes proved unchanged.
3. **Commit b, per weapon family (data).** Zealot 5 ticks within 2.1; Phoenix as cited; others as found. Measure.

**Size.** M.

### WP6: Bonus damage against any attribute (B-14)

1. **Commit a (latent).** `WeaponSpec` `bonus_armored`/`bonus_light` become `attribute_bonuses: Vec<(Attribute,
   SimScalar)>`, at most one entry per attribute, validated. `bonus_upgrade_per_level` applies per entry, as the game
   does (**verify** in `UpgradeData`). Rewrite the data to the same values, bit-identical. This is a schema change in
   `sim_types`, `catalog.rs` and the checksum encoding: bump and prove.
2. **Commit b (data).** Each weapon's bonuses from `EffectData` `AttributeBonus`: Corruptor Massive, Baneling
   Structure, Thor air Massive, and the others found. Measure (battle 18).

**Size.** M.

### WP7: Shield spillover (B-15, B-74)

- **Research U-3.**
- If sourced: a tests-first rule commit in `combat.rs` `mitigate_strike`, measured, and the module doc corrected.
- If not: file a question proposing an editor measurement (a unit with shield armour 1 and 1 shield hit by a known
  attack). The default is no change. The doc comment's "exact" claim is removed now either way (B-74).

**Size.** S–M.

### WP8: Splash geometry (B-16 to B-20), five sub-packages, each a rule then data

- **WP8a:** per-weapon fractions and edge distance (U-4).
- **WP8b:** line splash (Hellion, Lurker, Colossus), its length and width from `EffectData`.
- **WP8c:** frontal arc cleave (Ultralisk).
- **WP8d:** bounce (Mutalisk): count, decay, search radius and its re-targeting rule.
- **WP8e:** records B-21 for WP18.

Each shape is a variant of a `SplashShape` enum in the weapon's data, never an identity. Each is a latent rule
(shape unused), then one data commit per weapon, measured.

**Size.** L.

### WP9: Non-time catalog audit (B-47, B-6, B-51, U-16, U-20)

1. **Research.** Extend the audit with every non-time field of combat D-10's list, for every identity with an
   analogue: units, structures, upgrades. That covers cost, supply, life, shields, armour, attributes, sight,
   weapon damage, bonuses, strikes, ranges, target filters, splash values (after WP8), push priority (listed for
   WP16), cargo size (listed for WP17), `RangeSlop` and upgrade amounts and targets. Classes A to E as in combat D-7.
   Change groups, one field kind and one cause each.
2. **Data**, one commit per group, measured, in an order that puts groups touching no matrix identity first (as
   combat WP12). A value is deferred only on combat D-7's grounds, and each deferral becomes a bug ID in the register.

**Size.** L (research 2 days; groups 2 to 4 days).

### WP10: Turning follow-ups (B-28, B-29, B-30)

1. **Acquisition arc (rule, latent with `acquire_arc = engaged arc`).** New field `acquire_half_angle`; data from
   `Arc` ÷ 2 (audit §10.3). Measure.
2. **Six mounts (data).** One commit per identity: `has_turret`, turret rate (audit §10.5) and arc on the right
   part. Measure each.
3. **Turret idle return (rule + data).** The `Idle` behaviour and `YawIdleRate` from `TurretData`. Latent first.

**Size.** M.

### WP11: Random delays (B-3, B-4, U-1, U-22)

1. **Research.**
2. **Weapon random delay (rule).** Draws from `SimWorld`'s seeded `ChaCha8Rng` in a fixed order (entity id), so
   determinism holds. Data per weapon from `RandomDelayMin/Max`. Measure on 20 seeds. The jitter seeds already vary
   the matrix; this adds variance per shot.
3. **Siege Mode.** Separate `cast_ticks` for entering and leaving, plus the random extra delay (the M2 deferral of
   evidence §13.7). Rule latent, then data.

**Size.** M.

### WP12: Acceleration and deceleration (B-39)

- **Rule.** Locomotion changes speed by at most `acceleration` per tick toward the desired speed, and by
  `deceleration` when braking. Data: copies of `max_speed` (today's catalog), and "instant" for values ≥ the
  speed, so it is bit-identical first.
- **Data.** The audit's class E reference column (each row already cited), converted: per-tick² = Normal × 1.4² ÷
  25², **verify** the conversion in the research step.
- **Measure** the air battles. Turn-before-move's gate interacts with it, so this runs after that package.

**Size.** M.

### WP13: Capabilities used by matrix battles (B-41 to B-45, B-77)

One sub-package each, ordered by battles reached. Each has a latent capability field and rule, then data:
- **13a** Barrier (2a, 2b, 3, 28, 30);
- **13b** Lurker burrow-to-attack (21);
- **13c** Charge (23b);
- **13d** Concussive Shells: an on-hit behaviour in weapon data, unlocked by the research; the hard-coded
  `apply_concussive_slow` goes (done, Amendment 26);
- **13e** firing while moving (`AllowedMovement`).

Each is cited from the data. Each sub-package may be split into its own plan if its research shows a larger rule
problem (charter §6).

**Size.** L.

### WP14: Projectiles and vision (B-52 to B-57, U-11 to U-15, U-17)

Research first, then one rule commit each for what is sourced. Expected not to touch the matrix (verify by
measurement).

The vision half (B-54 to B-57, U-11's cloak half, U-12 to U-14) is taken up by plan [`2026-11-23-vision-and-detection`](2026-11-23-vision-and-detection.md): B-54 to
B-57 fixed there, B-182 to B-185 registered.

**Size.** M.

### WP15: Regeneration follow-ups (B-35 to B-38, U-9, U-10, U-21)

Research, then rule and data where sourced. The burrowed Roach's regeneration needs burrow (WP18), so it is only
researched and recorded here.

**Size.** S–M.

### WP16, WP17, WP18: Research and planning packages

Each writes a blueprint under `docs/plans/` with its own owner questions, and no code.
- **WP16, movement:** B-5, B-13, B-48 to B-50, M-19, M-21, U-5 to U-7, U-23. Start with an editor or unit-tester
  measurement proposal, because the sources run out (Q0035).
- **WP17, economy and production:** B-58 to B-67.
- **WP18, abilities:**
  - B-21 to B-24, B-27 (mode), B-38 (burrow), B-46, B-68 to B-70 and B-78;
  - ordered by skirmish impact: storm and its research, Medivac heal, burrow, cloak (Dark Templar, Banshee,
    Observer), blink, the modes, then the rest.

**Size.** One planning session each.

### WP19: Bookkeeping

- `DESIGN.md` Combat and Movement rows (absorbing combat WP13 step 5) and the register.
- Doc 03, doc 07 and doc 08 cells for every fixed ID.
- Remediation M-20 and M-22.
- Combat alignment §8 F-items pointing to these IDs.
- Close Q0052 when answered.
- This plan's README row.

**Gate.** Docs tier.

---

## 8. Risks

| Risk | Effect | Mitigation |
|---|---|---|
| WP4 moves most battles at once | a hard-to-review re-recording | latent fields first; one criterion per mechanism test; the stop rule for winner changes; each criterion measured alone on scratch data before the rule commit |
| Research cannot find a rule (§5 has 23) | packages stall | D-5: half-day bound, then an owner question with a "no change, still a bug" default; move to the next package |
| Schema changes (WP3, WP5, WP6, WP10, WP12) break the client or old catalogs | load errors | required fields fail loudly by design (D-6); client tests in `cargo gate package` |
| Checksum churn across many packages | goldens re-recorded often | one cause per re-recording, latent proofs with hashed fields excluded (D-4) |
| Random delays (WP11) make matrix outcomes noisier | expectation churn | they are seeded and deterministic; the expectations already use 20 jittered seeds |
| The plan is too large to finish soon | bugs stay open | the register makes each open bug visible; the order puts matrix-wide fixes first |
| An agent "fixes" an item from memory (**unsourced** rows) | a new deviation | §5 and D-5 forbid applying any unsourced value |
| `with-gpu-lock` or disk pressure during measurement | stalls | charter §7; measurements under `~/scratch` |

---

## 9. Out of scope

Nothing here is an accepted difference. These are not scheduled by WP0 to WP15, are recorded in the register,
and are planned by WP16 to WP18: the movement engine (B-5, B-13, B-48 to B-50, M-19, M-21), economy and production
(B-58 to B-67), and the ability roster (B-21 to B-24, B-46, B-68 to B-70, B-78). Presentation items (S-1, S-6) are
not simulation mechanics.

## Amendment 1 (orchestrator, 2026-11-05): the owner's refinement; WP0 items 1, 2 and 4 done

- The owner refined the rule the same morning (quoted in
  [Q0051](../questions/closed/0051-sc2-mechanics-standing-rule.md)): not a StarCraft II clone; identical unit
  mechanics and very close behaviour first; deviations that allow more (preferably configurable) and minor detail
  differences are fine; StarCraft II's engine bugs (units pushed through walls, as one example) need not be
  reproduced.
- **Effect on §3:** WP0 re-triages every B-ID into (i) *unit mechanics and values* (stays a bug, fixed by its WP),
  (ii) *detail or "allows more"* (recorded as an accepted detail difference with its reason, not fixed unless it
  changes how a unit plays), or (iii) *a StarCraft II engine quirk* (not reproduced). Doubtful cases stay in (i).
  Every package keeps the order of §7; a package whose items all fall into (ii) or (iii) shrinks to a records commit.
- **Done by the orchestrator** (docs branch `veo-budget-only`): WP0 item 1 (Q0051, closed), item 2 (charter §8, with
  the refined wording), item 4 (Q0052, confirmed by the owner in chat and closed). WP0 keeps items 3, 5 and 6 and the
  re-triage above.

## Amendment 2 (WP0, 2026-11-05): re-triage under the refined rule

Amendment 1 asked WP0 to sort every B-ID of §3 into three classes under the owner's refined rule
([Q0051](../questions/closed/0051-sc2-mechanics-standing-rule.md)): "identical unit mechanics and very close
behavior" first, so that experienced players feel at home and missing functionality shows.

| Class | Meaning | What happens |
|---|---|---|
| (i) | Unit mechanics, values or behaviour, including mechanics the game has and we lack | Stays a bug, fixed by its WP, listed in the `DESIGN.md` bug register while open |
| (ii) | A detail, or a difference that allows more than StarCraft II | Accepted detail difference, recorded here with its reason; not fixed. If it is found to change how a unit plays, it returns to (i) |
| (iii) | A StarCraft II engine quirk | Not reproduced |
| Fixed | No longer a deviation | Commit named |

**Rule applied.** A difference a player can see in how a unit fights, moves, is produced or is countered is (i). An
item is (ii) only if it allows more than the game, or no shipped unit can reach it, or it is a trajectory or a
tolerance a player cannot act on. Where neither reading was clearly right, the item stayed in (i), as Amendment 1
requires.

### Result

| ID | Short title | Class | Reason or WP |
|---|---|---|---|
| B-1 | A swing its turn aligns starts a tick late (M-22) | Fixed | WP1 ([evidence](../evidence/2026-11-05-sc2-deviation-fixes.md) §1) |
| B-2 | Every strike of a multi-strike weapon on one tick | Fixed | WP5 ([evidence](../evidence/2026-11-05-sc2-deviation-fixes.md) §5); an order between the strikes ends a `Channeled` burst, Amendment 22 package A ([evidence](../evidence/2026-11-05-sc2-deviation-fixes.md) §17.1, [Q0058](../questions/closed/0058-channeled-burst-interruption.md)) |
| B-3 | No random firing delay | Fixed | WP11 ([evidence](../evidence/2026-11-05-sc2-deviation-fixes.md) §12.3; Amendment 17); open only B-91 |
| B-4 | Siege Mode: one transformation time, no random part | Fixed | WP11 ([evidence](../evidence/2026-11-05-sc2-deviation-fixes.md) §12.4; Amendment 17) |
| B-5 | Whether damage point and backswing hold an automatically attacking unit | (i) | WP16 research |
| B-6 | Release range slop 0.5 for every weapon | (i) | WP9 |
| B-7 | Threat criterion | Fixed | WP4 ([evidence](../evidence/2026-11-05-sc2-deviation-fixes.md) §4.3, §4.4) |
| B-8 | Attack target priority as hard-coded categories | Fixed | WP4 ([evidence](../evidence/2026-11-05-sc2-deviation-fixes.md) §4.5) |
| B-9 | Closest-target switching with an invented margin | Fixed | WP4 ([evidence](../evidence/2026-11-05-sc2-deviation-fixes.md) §4.6; Amendment 5) |
| B-10 | No primary-weapon criterion | Fixed | WP4 ([evidence](../evidence/2026-11-05-sc2-deviation-fixes.md) §4.7) |
| B-11 | No per-unit tie-break | Fixed | WP4 ([evidence](../evidence/2026-11-05-sc2-deviation-fixes.md) §4.9, §4.10) |
| B-12 | Scan ranges | Fixed | combat alignment WP14 Amendment 7 ([evidence](../evidence/2026-11-04-combat-sc2-alignment.md) §16; Q0057; this plan's Amendment 7) |
| B-13 | Call-for-help radius, flee distance, leash, abandoned-target time | (i) | WP16 research; how idle units answer an attack is unit behaviour |
| B-14 | Bonus damage only against Armored and Light | Fixed | WP6 ([evidence](../evidence/2026-11-05-sc2-deviation-fixes.md) §6; the Reaper's value by Amendment 10) |
| B-15 | Shield break remainder | Fixed | WP7 ([evidence](../evidence/2026-11-05-sc2-deviation-fixes.md) §7); the life part's 0.5 minimum confirmed by the owner ([Q0062](../questions/closed/0062-shield-break-life-minimum.md), Amendment 22) |
| B-16 | Fixed splash fractions | Fixed | WP8a ([evidence](../evidence/2026-11-05-sc2-deviation-fixes.md) §8.2, §8.3); the four line and arc weapons take their zones with their shapes (B-18, B-19) |
| B-17 | Splash measured centre to centre | Fixed | Amendment 22 package B ([evidence](../evidence/2026-11-05-sc2-deviation-fixes.md) §17.2; [Q0063](../questions/closed/0063-splash-distance-rule.md)): reach to a unit's edge, `OffsetByUnitRadius` |
| B-18 | Line splash modelled as a circle | (i), narrowed | The Colossus', Hellion's and Lurker's lines are fixed by Amendment 22 package B ([evidence](../evidence/2026-11-05-sc2-deviation-fixes.md) §17.2, §17.8); battles 9a, 10 and 21 re-recorded by the orchestrator's decision. Open only one search per strike (§9.3), which flips battle 12b |
| B-19 | Ultralisk cleave modelled as a circle | (i) | WP8c |
| B-20 | No glaive bounce | (i) | WP8d |
| B-21 | No Broodlings | (i) | WP18 |
| B-22 | Interceptors as one 8-strike weapon | (i) | WP18 |
| B-23 | Storm hits structures; idle units dodge it on their own | Fixed | Plan `2026-11-10-spellcaster-mechanics` WP2b: the 5.0.14 storm skips structures (`liberty` EffectData:2079), and only a victim that cannot answer and stands idle flees, by the initial damage's `Flee` response (:2094) ([evidence](../evidence/2026-11-10-spellcaster-mechanics.md)) |
| B-24 | Battle 13's storm values | Fixed | Plan `2026-11-10-spellcaster-mechanics` WP2b: battle 13 casts the shipped 5.0.14 storm, radius 1.5 and 80 over 71 ticks ([evidence](../evidence/2026-11-10-spellcaster-mechanics.md)) |
| B-25 | Viking analogue shoots the ground in fighter mode | Fixed | WP2 ([evidence](../evidence/2026-11-05-sc2-deviation-fixes.md) §2) |
| B-26 | Corruptor analogue shoots the ground | Fixed | WP2 ([evidence](../evidence/2026-11-05-sc2-deviation-fixes.md) §2) |
| B-27 | Liberator analogue shoots the ground outside Defender Mode | (i), narrowed | The ground attack outside Defender Mode is fixed by WP2 ([evidence](../evidence/2026-11-05-sc2-deviation-fixes.md) §2); Defender Mode itself, and with it the ground attack, stays open for WP18; **fixed** by plan [`2026-12-08-liberator-defender-viking-landing`](2026-12-08-liberator-defender-viking-landing.md) WP2 |
| B-28 | Six weapon mounts | Fixed | WP10 ([evidence](../evidence/2026-11-05-sc2-deviation-fixes.md) §11.3; Amendment 16) |
| B-29 | No acquisition arc | Fixed | WP10 ([evidence](../evidence/2026-11-05-sc2-deviation-fixes.md) §11.2) |
| B-30 | A turret keeps its angle when idle | Fixed | WP10 ([evidence](../evidence/2026-11-05-sc2-deviation-fixes.md) §11.4); the three `ResetIfMoving` turrets return at their `YawRate`, Amendment 22 package C ([evidence](../evidence/2026-11-05-sc2-deviation-fixes.md) §17.3, [Q0065](../questions/closed/0065-turret-idle-rate.md)) |
| B-31 | `StationaryTurningRate` | Fixed | turn-before-move WP5 `2522e3f`, WP6 `408d3b7` |
| B-32 | Hard-coded Stimpack path | Fixed | WP3 ([evidence](../evidence/2026-11-05-sc2-deviation-fixes.md) §3) |
| B-33 | Stim admitted at any life above 1 | Fixed | `ad0dcde`: the owner answered [Q0053](../questions/closed/0053-stimpack-at-low-life.md) with rule (a), so the stim is refused, changing nothing, unless life is strictly greater than its cost; matrix and both golden replays bit-identical |
| B-34 | Energy starts at maximum | Fixed | WP3 ([evidence](../evidence/2026-11-05-sc2-deviation-fixes.md) §3) |
| B-35 | No energy regeneration delay | (i) | WP15 |
| B-36 | Unfinished structures regenerate life | (i) | WP15 |
| B-37 | Whether Stimpack's life cost restarts the regeneration delays | (ii) | No shipped unit can reach it: the two archetypes with an Overclock (Stimpack) spec have `hp_regen_per_tick: 0.00`, and no other ability costs life. It returns to (i) if a catalog change gives one unit both. WP15 drops it and U-9 |
| B-38 | No burrowed Roach regeneration, no Tunneling Claws | (i) | WP15, WP18 |
| B-39 | No acceleration or deceleration | Fixed | WP12 ([evidence](../evidence/2026-11-05-sc2-deviation-fixes.md) §13); unset `Deceleration` reads as `Acceleration`, Amendment 22 package D ([evidence](../evidence/2026-11-05-sc2-deviation-fixes.md) §17.4, [Q0067](../questions/closed/0067-unset-deceleration.md)); braking for orders that end without arriving and for pursuit, Amendment 24 ([evidence](../evidence/2026-11-05-sc2-deviation-fixes.md) §18.2) |
| B-40 | Turn before move | Fixed | turn-before-move WP1 `6d7a9d5`, WP3 `b7d9f50` |
| B-41 | No Immortal Barrier | Fixed | WP13a ([evidence](../evidence/2026-11-05-sc2-deviation-fixes.md) §14); the order within a hit kept as landed by the owner ([Q0068](../questions/closed/0068-barrier-damage-order.md), Amendment 22) |
| B-42 | The Lurker attacks unburrowed | Fixed | WP13b ([evidence](../evidence/2026-11-05-sc2-deviation-fixes.md) §15); weapon and cloak at the `Stats` section end, Amendment 22 package E ([evidence](../evidence/2026-11-05-sc2-deviation-fixes.md) §17.5, [Q0069](../questions/closed/0069-lurker-burrow-sections.md)) |
| B-43 | Charge without the dash | Fixed | WP13c ([evidence](../evidence/2026-11-05-sc2-deviation-fixes.md) §16; Amendment 21); the end on non-attack orders and the ground path distance, Amendment 24 ([evidence](../evidence/2026-11-05-sc2-deviation-fixes.md) §18.1, [Q0071](../questions/closed/0071-charge-trigger-details.md)) |
| B-44 | Concussive Shells do nothing | Fixed | WP13d (Amendment 26) |
| B-45 | No firing while moving | (i) | WP13e; carried out by plan [`2026-11-23-turret-wind-up`](2026-11-23-turret-wind-up.md): the Phoenix fires while moving (WP2); its wind-up hold and the Void Ray's are WP3 |
| B-46 | The Viking cannot land | (i) | WP18; **fixed** by plan [`2026-12-08-liberator-defender-viking-landing`](2026-12-08-liberator-defender-viking-landing.md) WP4 |
| B-47 | Non-time catalog values unaudited | Fixed | WP9 ([evidence](../evidence/2026-11-05-sc2-deviation-fixes.md) §10; the Thor's armour by Amendment 15) |
| B-48 | Push priorities | Fixed | Plan [`2026-11-09-friendly-blocking`](2026-11-09-friendly-blocking.md) WP5 (`c942cea`, [evidence](../evidence/2026-11-09-friendly-blocking.md)): `PushPriority` 10 for every unit, 11 for the Ultralisk analogue (`AlliedPushPriority` 1, [Q0073](../questions/closed/0073-allied-push-priority.md) default) |
| B-49 | Which radius spaces units | (i) | WP16; how tightly armies clump is visible behaviour |
| B-50 | Melee packing around a solid enemy | (i) | WP16 |
| B-51 | Neosteel Armor's targets | Fixed | WP9 g5 ([evidence](../evidence/2026-11-05-sc2-deviation-fixes.md) §10.1) |
| B-52 | Projectile speeds with several phases; High Templar and Spine Crawler speeds | (i), narrowed | WP14, for each attack's flight time from release to impact, which delays its damage. The shape of the phases inside that time (a missile that drifts, then accelerates) is (ii): attack missiles home, so a player cannot act on the path |
| B-53 | Attack projectiles fuel out after 125 ticks | (ii) | A safety bound no shipped attack reaches: the slowest projectile moves 0.56 per tick and the fastest unit 0.238 per tick, so a missile released within the longest weapon range (13) arrives in under 50 ticks. It returns to (i) if a catalog change makes it reachable. WP14 drops it and U-11's lifetime half |
| B-54 | A projectile fizzles when its target cloaks | (i) | WP14; taken up by plan [`2026-11-23-vision-and-detection`](2026-11-23-vision-and-detection.md) |
| B-55 | A hidden shooter is never revealed to its victim | (i) | WP14; taken up by plan [`2026-11-23-vision-and-detection`](2026-11-23-vision-and-detection.md) |
| B-56 | Detection uses the sight radius | (i) | WP14; taken up by plan [`2026-11-23-vision-and-detection`](2026-11-23-vision-and-detection.md) |
| B-57 | The edge cell of a sight blocker is seen from outside | (i) | WP14. Kept: a unit at the edge of a blocker can be seen, which changes where units can hide; taken up by plan [`2026-11-23-vision-and-detection`](2026-11-23-vision-and-detection.md) |
| B-58 | No production queue limit | (ii) | Allows more than the game's 5 slots, which the owner allows. WP17's plan may offer the limit as a configurable option; it is not a bug |
| B-59 | Every queued job holds supply | (i) | WP17; it may allow less than the game |
| B-60 | No rally points | (i) | WP17 |
| B-61 | No mineral-patch occupancy | (i) | WP17 |
| B-62 | One construction model for every faction | (i) | WP17 |
| B-63 | No larva, warp-in, creep or power | (i) | WP17 |
| B-64 | Cargo size equals supply | (i) | WP17 |
| B-65 | Unload sets everyone down at once and stops the carrier | (i) | WP17 |
| B-66 | A blocked exit stalls production | (i) | WP17 |
| B-67 | Next-patch radius 12, task reach 0.75, site patience 50 ticks, boarding reach 1.0 | (i), narrowed | WP17 for the next-patch radius, which decides where workers go when a patch mines out. Task reach, site patience and boarding reach are (ii): tolerances of our own movers that decide when an order counts as arrived, with no observable game counterpart (as U-23) |
| B-68 | 14 upgrades with no effect | (i), narrowed | WP18; Psionic Storm unlocks the storm since plan `2026-11-10-spellcaster-mechanics` WP2b; Concussive Shells unlocks the slow since WP13d (Amendment 26) |
| B-69 | Missing abilities | (i) | WP18; Psionic Storm, Abduct, Fungal Growth and Blinding Cloud shipped by plan `2026-11-10-spellcaster-mechanics` WP2b, WP3b, WP4b and WP5b; the rest of the list stays |
| B-70 | No Graviton Beam | (i) | WP18 |
| B-71 | Doc 03 random delay range | Fixed | WP0, in this amendment's commit |
| B-72 | Doc 03 start energy | Fixed | WP3 ([evidence](../evidence/2026-11-05-sc2-deviation-fixes.md) §3) |
| B-73 | Doc 07 claims mechanics we lack | Fixed | WP0: each cell names its bug ID; the mechanics stay open as B-14, B-18 to B-22, B-26, B-42 and B-69 |
| B-74 | Code comments claim exact parity | Fixed | `combat.rs` part in WP7 (evidence §7.2), `SplashSpec` part in WP8a (evidence §8.2) |
| B-75 | Doc 03 "Turn Rate & Stationary Turn Rate" | Fixed | True since B-31 was fixed; no edit needed |
| B-76 | Hard-coded threat categories | Fixed | WP4 ([evidence](../evidence/2026-11-05-sc2-deviation-fixes.md) §4.3, §4.5) |
| B-77 | Hard-coded Concussive slow | Fixed | WP13d (Amendment 26): the slow is the status `concussive_shells_slow`, 26.785714 ticks (1.5 Normal s), sourced |
| B-78 | Storm evacuation margin | Fixed | Plan `2026-11-10-spellcaster-mechanics` WP2b: the "radius + 2" evacuation is gone with the hazard zones; a fleeing victim uses the helpless-flee rule from the storm's centre ([evidence](../evidence/2026-11-10-spellcaster-mechanics.md)) |
| B-82 | The Baneling's damage to structures is not its own effect (80, +5 a level, ignoring armour) | Fixed | WP9 ([evidence](../evidence/2026-11-05-sc2-deviation-fixes.md) §10.4). Found in WP6 (Amendment 9) |
| B-81 | A first strike the effect chain delays (Liberator 1 tick) lands on the release tick | (i), narrowed | WP5 follow-up. The Colossus part is closed: its strikes land on the release tick by the owner's answer to [Q0064](../questions/closed/0064-colossus-damage-timing.md) (Amendment 22). The Liberator part is **fixed** by plan [`2026-11-23-strike-delays`](2026-11-23-strike-delays.md) |
| B-85 | A line area lands whole on the shot's tick; the game spaces the Lurker's spines 0.125 Normal s apart | Fixed | Amendment 24 ([evidence](../evidence/2026-11-05-sc2-deviation-fixes.md) §18.3): the Lurker's spines 2 ticks apart; the Colossus' sweep stays instant by the owner's answer to [Q0064](../questions/closed/0064-colossus-damage-timing.md) |
| B-83 | The Baneling's burst is centred on its target and strikes it directly; the game centres it on the Baneling and reaches the target through the area | (i) | WP8 follow-up. Found in WP8a (Amendment 12); fixed by plan [`2026-11-23-splash-centres`](2026-11-23-splash-centres.md) |
| B-84 | The Siege Tank splashes around a target of radius 1.25 or more; the game's shot at such a target has no area | (i) | WP8 follow-up. Found in WP8a (Amendment 12); fixed by plan [`2026-11-23-splash-centres`](2026-11-23-splash-centres.md) |
| B-86 | Morph costs and supply (Baneling, Ravager, Lurker, Brood Lord, Orbital Command, Planetary Fortress, Lair, Hive, Greater Spire) and the Zergling pair, while ours trains each whole | (i) | WP17, with the morph model. Found in WP9 (Amendment 14) |
| B-87 | Advanced Ballistics lengthened the Liberator analogue's anti-air weapon; the game's adds range to Defender Mode only | Fixed | WP9 g5. Found in WP9 (Amendment 14) |
| B-88 | Structure attributes derived in code (Psionic if shielded, else Mechanical); the game's Protoss structures are Armored and Structure, Zerg structures Armored, Biological and Structure | (i) | WP9 follow-up (a rule). Found in WP9 (Amendment 14); fixed by plan `2026-11-23-structure-attributes` (WP1 `5e3ac1ea`) |
| B-89 | Whether the Liberator analogue's anti-air weapon turns on the `Liberator` turret (`void` UnitData:3317-3318 lists a second weapon entry with that turret and no weapon); ours is a hull weapon | (i) | WP10 follow-up (research). Found in WP10 (Amendment 16) |
| B-90 | A turreted weapon's wind-up does not hold its unit, and a turret works against `current_target` under any order, where the game ties firing while moving to `AllowedMovement` | (i) | WP13e, with B-45. Found in WP10 (Amendment 16): turreting five more analogues extends it Carried out by plan [`2026-11-23-turret-wind-up`](2026-11-23-turret-wind-up.md): the order rule in WP2, the wind-up hold in WP3 (pending). |
| B-91 | Whether an attack-rate buff scales the random firing delay, and whether the first attack draws one | Fixed | Closed by the owner's answer to [Q0066](../questions/closed/0066-random-delay-scaling.md): the unscaled delay is kept (Amendment 22) |
| B-92 | `LateralAcceleration` (how sharply a moving unit can curve) is not modelled; our units turn their velocity freely within the hull rate | (i) | WP16. Found in WP12 (Amendment 18) |
| B-93 | A burrowed unit still blocks ground units; the game's burrowed Lurker collides only with `Burrow` (`void` UnitData:775) | Fixed | Plan [`2026-11-09-friendly-blocking`](2026-11-09-friendly-blocking.md) WP6 (`5009df9`, [evidence](../evidence/2026-11-09-friendly-blocking.md)): a burrowed body touches only burrowed bodies; battle 21 moved, no winner flipped |
| B-94 | Charge's autocast cannot be switched off; the game's is a player toggle, on by default | (i) | WP18. Found in WP13c (Amendment 21) |
| B-95 | A queued mode switch toggles whatever stance the unit has when it runs; the game's morphs are one ability per direction (`liberty` AbilData:1301, :1328), so a second queued switch would be refused | (i) | WP18 (a directional effect). Found by plan `2026-11-09-client-mode-commands` (D-5); **fixed** by plan [`2026-12-08-liberator-defender-viking-landing`](2026-12-08-liberator-defender-viking-landing.md) WP1 |
| B-96 | An order queued behind a switch into an anchoring mode stays at the front of the anchored unit's queue, and a `Move` there makes it `Busy` (never acquires); what the game does with an order its morphed unit cannot carry out is not yet sourced | (i) | WP18 (research). Found by plan `2026-11-09-client-mode-commands` (§8) |
| B-97 | The Lurker analogue's burrow cannot be cancelled while it runs; the game's is `Interruptible` with a Cancel button (`swarm` AbilData:1658-1659) | (i) | WP18. Found by plan `2026-11-09-client-mode-commands` (§8) |
| B-98 | Anchored units are refused Stop and Hold Position although the card shows them (the client's mobility policy); in 5.0.14 the sieged tank has Stop (`liberty` UnitData:5172) and the burrowed Lurker has Stop and Hold Position (`liberty` UnitData:796, `void` UnitData:767) | (i) | Plan [`2026-11-23-anchored-commands`](2026-11-23-anchored-commands.md) WP2. Found by plan `2026-11-09-client-mode-commands` (§8) |
| B-99 | A body parked on a route corner made the unit rewrite its route to a point stepped outward, and a corner was passed only once the next leg held no body; columns walked V-shaped detours at shared corners. StarCraft II leaves bodies to steering (sc2-pathfinding plan §2, S3) | Fixed | Plan [`2026-11-09-sc2-pathfinding`](2026-11-09-sc2-pathfinding.md) WP2+WP3 |
| B-100 | A unit facing a body parked on its corner had no way past it but the rewrite of B-99; it now steers past the body on the outside of the turn | Fixed | Plan `2026-11-09-sc2-pathfinding` WP2+WP3 (Amendment 1 there) |
| B-101 | Corner waypoints are offset by the unit's radius tier (0.375 for every radius up to 0.5), not by its own radius; the game paths each unit by its own size | Fixed | Plan `2026-11-09-sc2-pathfinding` WP4 |
| B-102 | Routes come from a grid A* corridor with three radius tiers, not StarCraft II's triangulated navigation mesh with a per-unit radius | Fixed | Plan `2026-11-09-sc2-pathfinding` Part B (WP5 to WP10): a constrained Delaunay mesh, triangle A* with radius widths and the radius funnel at each unit's own radius (Amendment 6 there) |

**Counts.** 83 IDs: (i) 71, two of them narrowed (B-52, B-67) and one carried by another plan (B-12); (ii) 3
(B-37, B-53, B-58); (iii) none; fixed 9 (B-31 and B-40 by the turn-before-move plan; B-71, B-73 and B-75 by WP0;
B-99 to B-102 by the sc2-pathfinding plan).

**No (iii) item.** No B-ID asks us to reproduce a StarCraft II engine quirk: each is either a game rule we lack or a
rule of our own. The class stays for later findings. For example, units pushed through walls are not ours to
reproduce, and WP16's movement plan must not copy such behaviour from the game.

### Effect on the work packages

No package lost all its items, so none shrinks to a records commit and none is dropped. The order of §7 stands, and
WP12's wait for the turn-before-move package is satisfied.

| WP | Change |
|---|---|
| WP0 | Item 5 drops B-75 (already true). Done with this amendment |
| WP14 | Shrinks: B-53 and U-11's lifetime question leave; B-52 and U-15 ask only for flight times, not the phase shape. Left: B-52 (narrowed), B-54 to B-57, U-11 (dodging), U-12 to U-15, U-17 |
| WP15 | Shrinks: B-37 and U-9 leave. Left: B-35, B-36, B-38, U-10, U-21. Then B-35 (not a deviation), B-36 done by plan `2026-11-23-regeneration`; B-38 to WP18; U-10 and U-21 answered |
| WP17 | Shrinks: B-58 leaves the bug list (the plan may offer a configurable limit); U-19 keeps supply timing, blocked exits and the unload interval; B-67 keeps the next-patch radius only |
| WP19 | The register lists open (i) items only; (ii) items stay recorded here |
| Others | Unchanged |

**Order:** WP0 (done), WP1, WP2, WP3, WP4, combat alignment WP14, WP5, WP6, WP7, WP8a to WP8e, WP9, WP10, WP11, WP12,
WP13a to WP13e, WP14, WP15, WP16, WP17, WP18, WP19.

**§9 amended.** "Nothing here is an accepted difference" now holds for (i) items. The (ii) items above, and S-1 to
S-6 of §4 (confirmed in [Q0052](../questions/closed/0052-sanctioned-sc2-deviations.md)), are accepted differences.

**WP0 items 3, 5 and 6** are done on the same branch: the bug register in `DESIGN.md` §4, the doc fixes B-71 and B-73
in docs 03 and 07, and the hand-off line in plan `2026-11-04-combat-sc2-alignment` WP13.

## Amendment 3 (WP1 to WP3, 2026-11-05): what the implementation changed

Evidence: [`2026-11-05-sc2-deviation-fixes.md`](../evidence/2026-11-05-sc2-deviation-fixes.md) §1 to §3.

- **Fixed:** B-1 (WP1), B-25 and B-26 (WP2), B-32 and B-34 (WP3), B-72 (WP3, doc 03). B-27 is narrowed to its mode
  part: the Liberator analogue no longer attacks the ground at all until WP18 adds Defender Mode.
- **New, found and fixed: B-79.** A unit armed only against air froze its weapon cooldown and backswing while it had
  no target: the weapon step resolved its weapon against the ground plane, found none and skipped the unit. In
  StarCraft II the cooldown runs whatever the unit does. WP2's data change exposed it (battle 35, one seed), so a rule
  commit came first and the data commit then moved nothing the matrix measures (evidence §2.2).
- **B-33 not sourced (U-8):** [Q0053](../questions/closed/0053-stimpack-at-low-life.md), default no change; B-33 stays
  in the register. *Later the same day:* the owner answered Q0053 (rule (a), the stim needs more life than it
  costs); fixed in `ad0dcde`, matrix and goldens bit-identical, B-33 removed from the register.
- **WP2's test** finds the three archetypes through their `sc2_analogue` and checks them against the cited
  `TargetFilters`. The catalog has no field that marks a weapon air-only, so a test "by property" (§7 WP2 item 2)
  could only restate the data it checks.
- **WP3 c and d** cover structures as well as units: commit c's required `start_energy` is on both definitions, and
  commit d sets the reference value for the three structures with energy (Orbital Command, Nexus, Shield Battery).
- **Matrix effect:** only WP1 moved results (19 battles, no battle's winner over its seeds); battle 33's expectation
  held and only its comment's distribution changed.

## Amendment 4 (WP4, 2026-11-05): target selection, partly landed

Evidence: [`2026-11-05-sc2-deviation-fixes.md`](../evidence/2026-11-05-sc2-deviation-fixes.md) §4.

- **Fixed:** B-7 (threat: a weapon that can hit me, `AlwaysThreatens`, and the workers' `Defensive` acquire level),
  B-8 and B-76 (per-archetype `attack_target_priority` from `AttackTargetPriority`), B-10 (the primary weapon).
- **Stopped: B-9.** The retention rule moved battle 33's winner over its seeds (68 seeds: 37 / 20 / 11 → 20 / 35 /
  13). Per the stop rule it is not committed; the patch and the numbers are in evidence §4.6. B-11 waits for it,
  because its tie-break acts only after the previous target is lost. Its research is done (§4.1): the data put
  `ByAngle` on the Thor and Ultralisk weapons and `ByDistanceFromTarget` only on the Colossus; Liquipedia's Immortal
  and unsieged Siege Tank are not in the 5.0.14 data, so they keep the closest target.
- **Rank of a challenger.** WP4 step 3 said a kept target gives way to a higher (1)–(2) candidate. The source says
  "according to the first 3 criteria", so `TargetPriorityKey::rank` includes the primary weapon (B-10).
- **New field beyond step 2:** `acquire_level` (`DefaultAcquireLevel`), because the source's threat criterion
  excludes defensive units unless they attack-move.
- **New, found: B-80** (class (i)): a defensive unit (a worker) acquires targets automatically while idle; in
  `StarCraft` II it acquires only while attack-moving (Liquipedia "Automatic Targeting", Notes). Open; it belongs
  with B-9 and B-11 in the rest of WP4.
- **Matrix effect:** only B-7's rule moved results (battle 35, no winner change).

## Amendment 5 (orchestrator, 2026-11-05): B-9 is applied, battle 33 re-recorded

> **Orchestrator decision on the B-9 stop:** "apply B-9. Reason: it is StarCraft II's keep-target rule with a cited
> source, the owner's standing rule (Q0051) asks for identical unit mechanics, and the owner's Q0007 answer asked why
> the internet says zealots should beat the marines in battle 33 — B-9 moves battle 33 toward that. Plan D-4 already
> says battle 33 is re-recorded, not stopped; my brief's 'any battle's winner flipping stops' was stricter than the
> plan, and this reported stop is exactly what it was for."

- B-9 is committed with its tests first. Battle 33's expectation is re-recorded to the smallest ranges that hold on
  all 20 matrix seeds, its comment states the 68-seed distribution, and `golden_replay.ron` is re-recorded with the
  cause traced ([evidence](../evidence/2026-11-05-sc2-deviation-fixes.md) §4.6).
- B-11 (with its checksum schema bump in a latent commit of its own) and B-80 follow, each measured. Battle 33 may
  move again; any other battle whose winner over its seeds changes stops the step.
- **Done after Amendment 5:** B-9 ([evidence](../evidence/2026-11-05-sc2-deviation-fixes.md) §4.6), B-11 with
  checksum schema 11 (§4.9, §4.10) and B-80 (§4.11) are fixed. B-80 is limited to automatic acquisition; how an idle
  worker answers an attack (retaliation, the alert of idle allies) stays with B-13 (WP16).

## Amendment 6 (combat alignment WP14, 2026-11-05): scan ranges researched and measured, B-12 stays open

Evidence: [combat alignment evidence](../evidence/2026-11-04-combat-sc2-alignment.md) §15; reference table in the
[audit](../evidence/2026-11-04-catalog-time-audit.md) §11.

- **Done:** WP14 steps 1 to 3 and the report (step 4): the battle 33 mechanism, the reference table for every armed
  identity, and the whole matrix on a scratch catalog with every reference value. The trace tool gained targeting
  measures (`sim_fixtures::trace::focus`, commit `b1d28e6`).
- **Not applied: B-12 stays open.** The game's value per weapon is sourced (the greater of `MinScanRange` and
  `Range`), but how the game measures it, from the centres or from the edges, is not found, and it decides what the
  values do: copied under our centre rule, a ranged unit scans less than its weapon reaches and acquires only what
  it can already shoot. Filed as [Q0057](../questions/closed/0057-scan-range-measuring-rule.md), default no change
  (the brief's rule for an unsourced measuring rule).
- **B-12 widened:** armed structures scan to their sight radius (`catalog.rs`), not a catalog field; the reference
  is their weapon range (audit §11.3). The Siege Mode scan (13) is not expressible as one value per unit.
- **Matrix effect if applied (scratch, 20 seeds):** 26 battles move under our centre rule, 15 under an edge rule; no
  battle's winner over its seeds changes under either; battle 33 is §15.2's table.

## Amendment 7 (combat alignment WP14 Amendment 7, 2026-11-06): B-12 fixed

The owner answered [Q0057](../questions/closed/0057-scan-range-measuring-rule.md) with option 2: scan range measured
edge to edge, the audited StarCraft II values across the catalog, the moved battles re-recorded. Carried out by plan
[`2026-11-04-combat-sc2-alignment`](2026-11-04-combat-sc2-alignment.md) WP14 Amendment 7
([evidence](../evidence/2026-11-04-combat-sc2-alignment.md) §16):

- `950b2bd`: the edge rule (centre distance minus both collision radii), values unchanged.
- `74d5491`: a weapon scans at least to its own effective range, which covers Siege Mode (13) and upgraded ranges
  without a per-mode value.
- `8f77ddc`: the 35 armed units' `scan_range` to the audit's §11.2 reference; battle 33 re-recorded to `blue: (0,
  10), red: (0, 5)`; both goldens re-recorded.
- `0a75c26`: armed structures read `scan_range` from `structures.ron` (the widened part of Amendment 6).

No battle's winner over its seeds changed in any step. B-12 is fixed and leaves the `DESIGN.md` register; the
pursuit leash, which is a multiple of the scan range, stays with B-13.

## Amendment 8 (WP5, 2026-11-06): multi-strike timing landed

Evidence: [`2026-11-05-sc2-deviation-fixes.md`](../evidence/2026-11-05-sc2-deviation-fixes.md) §5.

- **Fixed: B-2**, narrowed. `strike_interval_ticks` (required) and `followup_max_distance` per weapon; the strikes
  after the first wait in `Entity::pending_strikes` (checksum schema 12, in the latent commit a). The data follow
  each weapon's `CEffectCreatePersistent` and validators (§5.1): Zealot 5 ticks within 2.1, Thor ground 7, Viking 4
  within 15, Reaper 2 within 7, Banshee 3 within 15, Liberator 1, Missile Turret 2 within 15, Queen 5 within 5; the
  Phoenix's and the Colossus' strikes land together. Open: whether an order between the strikes ends a `Channeled`
  burst, filed as [Q0058](../questions/closed/0058-channeled-burst-interruption.md) (default no change).
- **Plan WP5 item 2 as built:** a later strike is also dropped when its target has left the weapon's plane (the
  data's `MultipleHitGroundOnlyAttackTargetFilter`), a projectile weapon launches one missile per strike, and a
  strike with splash splashes. The plan's "0.2 Normal s" for the Zealot is 0.28 Normal s (0.2 Faster s), 5 ticks
  as the plan says.
- **New, found: B-81** (class (i)). The effect chain delays the first strike of two weapons, which land on the
  release tick here: the Liberator's first missile 0.05 Normal s (1 tick), and both of the Colossus' strikes on its
  target 0.375 Normal s (7 ticks, the sweep's `ExpireDelay`). The Colossus part belongs with B-18 (WP8b).
- **Battle 33 re-recorded** (D-4): on top of the scan ranges (Amendment 7), the Zealot's spaced blade moves it from
  21 / 37 / 10 to 54 / 7 / 7 on 68 seeds (marines / zealots / unresolved); expectation `blue: (0, 13), red: (0, 3)`. The mechanism is the delay alone (the
  2.1 condition decides no blade): every second blade lands 5 ticks later, so each marine kill takes 5 ticks
  longer. No other battle's winner over its seeds changed (battles 7, 8, 14, 19, 23b, 25a, 25b, 35 moved; 35's
  blue wins went 16 → 12 of 20 with the Viking's spaced torpedoes, the rest unresolved).
- **Register:** B-2 narrowed to Q0058's part; B-81 added.

## Amendment 9 (WP6, 2026-11-06): attribute bonuses landed, the Reaper's value stopped

Evidence: [`2026-11-05-sc2-deviation-fixes.md`](../evidence/2026-11-05-sc2-deviation-fixes.md) §6.

- **Fixed: B-14**, narrowed. `attribute_bonuses` (one value per attribute, required) replaces `bonus_armored` and
  `bonus_light`; each applying bonus gains `bonus_upgrade_per_level` (checksum schema 13, in the latent commit a).
  Data from each damage effect's `AttributeBonus` (§6.1): the Corruptor's 6 and the Thor high-impact payload's 10
  are against Massive; the Spore Crawler gains Biological 10. Every other armed analogue's bonuses already matched.
- **Stopped: the Reaper.** 5.0.14 sets its Light bonus to 0 (`void` EffectData:1499). Applied, battle
  `22a_reaper_vs_2_workers` (claim "The bonus vs light kills workers") goes from a Reaper win on all 20 seeds to 20
  unresolved at its 200-tick limit (§6.3). Per the stop rule it is not committed; the catalog keeps Light 5 and
  B-14 keeps it as its open part until the orchestrator decides (apply and re-record 22a, or not).
- **The plan's Baneling example is not an attribute bonus.** Its +80 against structures is a separate effect,
  `VolatileBurstU2` (80, +5 a level, ignoring armour): recorded as **B-82** (class (i), WP9).
- **Rebased.** WP5 and WP6 were first built on `d1876fa` and rebased onto `9df767e` (the scan ranges, Amendment 7);
  every number in evidence §5 and §6 is measured on the rebased commits.

## Amendment 10 (orchestrator, 2026-11-06): the Reaper's Light bonus is applied

> **Orchestrator decision on the WP6 b3 stop:** "first resolve the Reaper's Light bonus through the whole 5.0.14
> chain the audit uses (core → liberty → swarm → void → voidmulti, and the balancemulti/libertymulti/swarmmulti
> layers if the resolver includes them) — not just `void` EffectData:1499 — and cite the final layer and line. If
> the resolved 5.0.14 value is 0: apply it (owner's standing rule Q0051: identical unit mechanics), re-record battle
> 22a with a rewritten claim that states what the battle now shows (and why its winner changed), and trace the
> change to named units; this is a sanctioned expectation change, not a stop. If a later layer restores +5: keep
> Light 5, cite that layer, and B-14 is fully fixed. Either way add the Reaper row to the test table."

- **Resolved: 0.** `liberty` EffectData:1817 sets Light 5, `void` EffectData:1499 sets it to 0, and `voidmulti`
  EffectData:346 does not touch it; `swarmmulti` EffectData:389 also says 0 ([evidence](../evidence/2026-11-05-sc2-deviation-fixes.md) §6.4).
- **Applied** with the Reaper row in the test table, which now covers every armed analogue. Battle 22a is
  re-recorded (the Reaper kills one of two workers in its 200 ticks instead of both) with a rewritten claim. **B-14
  is fixed** and leaves the `DESIGN.md` register.

## Amendment 11 (WP7, 2026-11-06): the shield-break remainder

Evidence: [`2026-11-05-sc2-deviation-fixes.md`](../evidence/2026-11-05-sc2-deviation-fixes.md) §7.

- **U-3, first half, sourced:** life takes the shield-mitigated damage less the shields, then less life armour
  (Liquipedia [Damage Calculation](https://liquipedia.net/starcraft2/Damage_Calculation), "Total Damage", with its
  worked example). The rule is engine code; no 5.0.14 data file states it (§7.1).
- **Fixed: B-15**, narrowed. `mitigate_strike` applies it; the module doc's "exact" claim is replaced (B-74's
  `combat.rs` part). Matrix: no winner, end tick or survivor changed (no shipped unit has shield armour); four
  battles moved by about 1e-9 of life, the old quotient's rounding; battle 33 bit-identical (54 / 7 / 7). Both
  goldens re-recorded for that rounding, proved by a throwaway substitution (§7.2).
- **U-3, second half, not sourced:** whether the 0.5 minimum applies to the life part of a shield-breaking strike.
  Filed as [Q0062](../questions/closed/0062-shield-break-life-minimum.md) with an editor measurement; default no
  change (at least 0.5). B-15 stays in the register for that part only.

## Amendment 12 (WP8a, 2026-11-06): splash zones landed, the splash distance not sourced

Evidence: [`2026-11-05-sc2-deviation-fixes.md`](../evidence/2026-11-05-sc2-deviation-fixes.md) §8.

- **Fixed: B-16.** `SplashSpec` is a list of zones, each a radius and a fraction (`CEffectDamage` `AreaArray`),
  required in the catalog (checksum schema 14, in the latent commit a). Data (§8.1): the Siege Tank's and the
  Baneling's zones already matched; the Liberator's anti-air splash is one zone of 1.5 at 100 % (`void`
  EffectData:2938). The Hellion, Lurker, Colossus and Ultralisk keep their circles at 100 / 50 / 25 % until WP8b
  and WP8c give them their shapes and zones; the Thor's Explosive Payload splash waits for that mode.
- **Fixed: B-74**, its `SplashSpec` part: the doc states what is modelled and names B-17 to B-19.
- **B-17 not sourced (U-4).** The data name `OffsetByUnitRadius` (1 by default, `core` EffectData:128; 0 on the
  Siege Tank, Thor anti-air, Archon and Planetary Fortress, the four weapons patch 1.1 moved to "the center of the
  target"), but no source states its direction, its meaning for an area centred on the attacker, or whether a zone
  reaches a unit's edge. Filed as [Q0063](../questions/closed/0063-splash-distance-rule.md) with two editor
  measurements; default no change. B-17 stays in the register.
- **New, found: B-83** (the Baneling's burst is centred on the Baneling, `ImpactLocation` `CasterUnit`) and **B-84**
  (the Siege Tank does not splash a target of radius 1.25 or more, `CrucioShockCannonSwitch`), both class (i), for
  a WP8 follow-up.
- **Matrix effect:** none. No matrix battle spawns the Liberator analogue; matrix and battle 33 (54 / 7 / 7) are
  bit-identical at every commit, and the goldens moved only for the schema byte.
- **WP8b not started** in this branch: the line shape is its own rule and data package.

## Amendment 13 (WP8b, 2026-11-06): the line rule landed, the data held on winner flips

Evidence: [`2026-11-05-sc2-deviation-fixes.md`](../evidence/2026-11-05-sc2-deviation-fixes.md) §9.

- **Sourced (§9.1):** each line is a persistent's offsets, one search each, struck once per marker: the Hellion 25
  searches of 0.15 along the attack from itself (0.25 to 6.0, then 6.5); the Lurker 9 spines of 0.5 along the
  attack (1 to 9); the Colossus two sweeps of 11 searches of 0.15 across the attack at the target (−1.25 to 1.25),
  each sweep striking a unit once. Every search deals the whole strike.
- **Landed:** the rule, latent (`SplashShape::Line`, checksum schema 15), and the C7 ratchet. Matrix and battle 33
  (54 / 7 / 7) bit-identical; goldens moved for the schema byte only, reproduced in debug, release and
  `wasm32-wasip1`.
- **Held, stop rule (plan D-4):** each data commit and the per-strike search flip a matrix winner (§9.3, §9.4):
  the Hellion line 9a and 10 (Hellions 20 → 0 of 20); the Lurker line 21 (Lurker 20 → 0); the Colossus line 26
  (Zerglings 0 → 20); one search per strike 12b (Colossus 0 → 16 on its circle, 0 → 14 on its line). Under
  [Q0063](../questions/closed/0063-splash-distance-rule.md)'s default (centre to centre) a 0.15 search reaches almost
  no unit beside the line; with the edge rule substituted for a probe, 21 and 26 keep their winners, while 9a, 10
  and 12b still flip on unit mechanics (a lone Hellion dies to four Zerglings in two shots; three Marauders in a
  column stand exactly on the Colossus' sweep). The orchestrator decides: answer Q0063 first, or apply and
  re-record the battles whose claims the game's mechanics contradict.
- **Not sourced:** the Colossus part of B-81 (when the sweeps' damage lands; WP5 read `liberty`'s `ExpireDelay`
  0.375, `swarm` sets 0.73). Filed as [Q0064](../questions/closed/0064-colossus-damage-timing.md), default no change.
- **New, found: B-85** (class (i)): a line lands whole on the shot's tick; the game spaces the Lurker's spines and
  delays each Colossus search.

## Amendment 14 (WP9, 2026-11-08): the non-time audit, applied in data groups

Evidence: [evidence](../evidence/2026-11-05-sc2-deviation-fixes.md) §10.

- **Audit (B-47):** every non-time field of every identity with an analogue, through `core` → … → `voidmulti`;
  1499 values classified, 146 class C (33 of them B-88's derived structure attributes) in thirteen
  field-kind groups (§10.1). The High Templar has a weapon at 5.0.14 (`voidmulti` UnitData:683): the
  analogue's weapon is right, and §6.1's note was wrong.
- **Applied**, one group per commit, tests first: structure vitals, structure sight, costs (with 15 upgrades'
  research costs), Spore Crawler damage 20, upgrade targets (B-51 fixed; B-87 found and fixed), unit attributes,
  Ravager damage, bonus per upgrade level, unit vitals, unit sight, weapon ranges and 26 collision radii. No
  battle's winner over its seeds changed in any committed group; battle 33 stayed 54 / 7 / 7, its expectation
  unchanged; 12c and 19 re-recorded for the Viking's 135 life; goldens re-recorded for the Roach's sight, the
  Roach's and Siege Tank's radii, and schema 16.
- **Held:** the Thor's armour 2 → 1 flips battle 14 to the Ultralisk on all 20 seeds (§10.2); B-47 stays open for
  it until the orchestrator decides.
- **Fixed: B-82** (§10.4): `structure_strike` per weapon (checksum schema 16, latent commit), then the Baneling's.
- **Recorded:** B-86 (morph and pair costs, WP17) and B-88 (structure attributes, a rule). **B-6** (per-weapon
  `RangeSlop`) is read (§10.1) and stays open: it is a rule with a matrix-wide measurement, not part of the data
  groups.

## Amendment 15 (orchestrator, 2026-11-08): the Thor's armour is applied

> **Orchestrator decision on the held Thor armour:** "apply it. It is the cited 5.0.14 value, the owner's standing
> rule (Q0051) asks for identical unit values, and a lone Ultralisk beating a lone Thor is consistent with the game."

- **Applied:** `colossus_mech` armour 1 (`liberty` UnitData:5208), its vitals-table row restored (red before).
- **Battle 14 re-recorded:** the Ultralisk's 35-damage strikes deal 34 to the Thor instead of 33. The Thor used to
  win on all 20 seeds with 4 life left; it now dies first on all 20, the Ultralisk keeping 26.8 of 500 life.
  Expectation `blue (0, 0), red (1, 1)` with a rewritten claim. No other battle moved; battle 33 54 / 7 / 7;
  goldens unchanged. **B-47 is fixed** and leaves the `DESIGN.md` register.

## Amendment 16 (WP10, 2026-11-09): turning follow-ups landed

- **B-29 fixed:** a second arc, `acquire_arc` (`Arc` ÷ 2), and the engaged target that selects between it and the
  engaged arc (`Arc` ÷ 2 + `ArcSlop`); latent rule `91ecbef` (checksum schema 17), data `26e3bf6`. Eight battles
  moved, none changed its winner; battle 33 55 / 6 / 7 (was 54 / 7 / 7), its expectation unchanged.
- **B-28 fixed:** the six mounts, one commit each (`95a3ce4`, `12dc0ac`, `ca6e1e4`, `1abc38b`, `379bf4f`, `b81f8c4`);
  only battles 10, 28 and 30 moved, no winner changed. The Lurker's turret is the `Lurker` turret of
  `LurkerMPBurrowed` (`void` UnitData:775), correcting audit §10.5's `FreeRotate`.
- **B-30 narrowed:** the idle rule (`9b9cc48`, schema 18) and the sourced data (`0b91676`: Immortal and Colossus
  `FollowMovement`, Missile Turret `Spin`). The return rate of the three `ResetIfMoving` turrets without a
  `YawIdleRate` is not sourced: [Q0065](../questions/closed/0065-turret-idle-rate.md), default no change.
- **Found:** B-89 (the Liberator's turret entry, research) and B-90 (turreted weapons fire while their unit moves,
  for WP13e with B-45).
- Evidence: [`2026-11-05-sc2-deviation-fixes.md`](../evidence/2026-11-05-sc2-deviation-fixes.md) §11. No commit was
  held.

## Amendment 17 (WP11, 2026-11-09): random delays landed

- **U-1 answered:** the weapon delay is drawn per attack and lengthens the mean cycle (the `SC2Mapster` reference, "a
  delay before firing the weapon"; Blizzard's 2018 notes on the Battlecruiser); uniform is the reading of "a random
  value between". **U-22 answered:** a morph's section delay and duration add, and its time is its longest section.
- **B-3 fixed:** latent rule `006d804` (checksum schema 19; a per-unit carry keeps the shot times the exact sums
  quantised to ticks), the presentation fix `46465f9`, data `ad5f6eb` (every weapon (−1.1161, 2.2321) ticks, the
  `CWeaponLegacy` default; no shipped analogue's weapon overrides it). 47 battles moved, none changed its overall
  winner; battle 14 re-recorded to `blue (0, 1), red (0, 1)` (the Thor now wins 5 of 20 seeds of a near-tie);
  battle 33 41 / 10 / 17 (was 55 / 6 / 7), its expectation unchanged, its comment rewritten; goldens re-recorded.
- **B-4 fixed:** latent rule `1e3dddd` (separate leaving time, a seeded random extra per direction), data `a8b961a`
  (72 ticks in, 63 out, each plus up to 8.9286). No battle or golden sieges; nothing moved.
- **Found:** B-91, whether Stimpack scales the delay and whether the first attack draws one
  ([Q0066](../questions/closed/0066-random-delay-scaling.md), default neither).
- Evidence: [`2026-11-05-sc2-deviation-fixes.md`](../evidence/2026-11-05-sc2-deviation-fixes.md) §12. No commit was
  held.

## Amendment 18 (WP12, 2026-11-09): acceleration landed, deceleration narrowed

- **Research:** `Acceleration` and `Deceleration` are game-time rates (units per Normal second squared) and convert
  as Normal × 1.4² ÷ 25² per tick², the formula of WP12, verified dimensionally and against the Mutalisk's time to
  full speed. The mover rule itself is engine code with no published source; the rule is the plain reading of the
  field names, recorded as such. The B-39 row's Hellion is 1000 (instant), not finite.
- **B-39 fixed, narrowed:** latent rule `f71fa94` (a per-tick step budget from the achieved velocity plus
  `acceleration`, braking into a move order's destination at `deceleration`; a rate at or above `max_speed` is
  instant; no new hashed field, schema stays 19), acceleration data `e11a118` (every analogue, sourced), deceleration
  data `e9cd87b` (High Templar 1000, Overlord 1.625; the only analogues whose data set it). Battles 22a, 34 and 35
  moved, none changed its overall winner; battle 33 bit-identical (41 / 10 / 17), its expectation unchanged;
  `golden_replay_orders` re-recorded. Open: how an unset `Deceleration` brakes
  ([Q0067](../questions/closed/0067-unset-deceleration.md), default instant), and with it braking for orders that end
  without arriving and for pursuit.
- **Found:** B-92, `LateralAcceleration` not modelled (WP16).
- Evidence: [`2026-11-05-sc2-deviation-fixes.md`](../evidence/2026-11-05-sc2-deviation-fixes.md) §13. No commit was
  held.

## Amendment 19 (WP13a, 2026-11-09): the Immortal's Barrier landed

- **Research:** the Barrier is two behaviours on the Immortal (`voidmulti` UnitData:775-776). `BarrierDamageResponse`
  answers any damage with a 45 s cooldown (`voidmulti` BehaviorData:577-590) by applying `TakenDamage` (3 Normal s,
  :599-609) and `ImmortalBarrierSupressed` (45 s, :592-598); `ImmortalOverload` absorbs everything (`ModifyFraction`
  0, `void` BehaviorData:104) up to 100 (`voidmulti` :278) while that cooldown runs. The plan's B-41 row cited the
  `ImmortalOverload` ability (AbilData:585-591), whose 45 is the same cooldown; the live mechanism is the behaviour
  chain. Where in a hit it acts is engine order: the rule reads it before armour, as Liquipedia's "Damage
  Calculation" caps Hardened Shield's damage response before defence.
- **B-41 fixed, narrowed:** latent rule `e79972a` (capability `ArchetypeCapabilities::barrier`, per-unit
  `Entity::barrier`; direct hits, every strike, splash and storm; checksum schema 20), data `34d578c`
  (`void_goliath`: 100, 54 ticks, 804 ticks). Battles 2b, 3, 28 and 30 moved, none changed its overall winner;
  battle 3's expectation re-recorded (lead hull 176 -> 200), which closes remediation finding M-20; battle 33
  bit-identical (41 / 10 / 17); goldens re-recorded only for the schema. Open: whether the raising hit is absorbed,
  before or after armour, and whether a wholly absorbed hit still deals 0.5
  ([Q0068](../questions/closed/0068-barrier-damage-order.md), default the rule as landed).
- Evidence: [`2026-11-05-sc2-deviation-fixes.md`](../evidence/2026-11-05-sc2-deviation-fixes.md) §14. No commit was
  held.

## Amendment 20 (WP13b, 2026-11-09): the Lurker attacks only burrowed

- **Research:** the unburrowed `LurkerMP` has no weapon (`liberty` UnitData:690-758; `voidmulti` :982's
  `Spinesdisabled` is display only); `LurkerMPBurrowed` carries `LurkerMP` (`void` UnitData:775), is cloaked and
  immobile. Burrowing takes the morph's longest section, `Actor` 2.5 Normal s (`void` AbilData:152) = 45 ticks plus
  up to 0.25 s (`swarm` :1663); unburrowing 0.625 s (`voidmulti` AbilData:187) = 11 ticks plus up to 0.25 s.
  Liquipedia's 5.0.9 Adaptive Talons note confirms the `Actor` section as the burrow time. The B-42 row's "verify"
  is answered: the requirement is the weapon's absence on the unburrowed unit, not a weapon requirement.
- **No rule commit.** The mode capability (WP11) already arms a weaponless archetype in a mode; the mechanism tests
  passed on the engine as it was (`e7f002a`, with the test-only restatement of the reference tables and the matrix
  harness's `Side::mode`). This departs from §7 WP13's "latent capability field and rule" only because the field
  and rule exist.
- **B-42 fixed, narrowed:** data `7e5e524` (`burrow_scorpion`: no own weapon; mode `burrowed`, 45 / 11 ticks, each plus
  up to 4.4643, immobile, unpushable, cloaked, with the spines; a Burrow toggle). Matrix battle 21 burrows its Lurker
  on the first tick; only it moved, its winner unchanged (Lurker lead hull 72.92 -> 119.72); without the burrow the
  marines win every seed. Battle 33 bit-identical (41 / 10 / 17); goldens unchanged. Open: whether the weapon and
  the cloak arrive at the `Stats` section's end, 12 ticks early
  ([Q0069](../questions/closed/0069-lurker-burrow-sections.md), default at the morph's end).
- **Found:** B-93 (a burrowed unit still blocks ground units). The skirmish client has no ability UI, so a skirmish
  Lurker cannot burrow and so cannot attack ([Q0070](../questions/closed/0070-lurker-without-burrow-button.md),
  default keep the fix; a client command follows).
- Evidence: [`2026-11-05-sc2-deviation-fixes.md`](../evidence/2026-11-05-sc2-deviation-fixes.md) §15. No commit was
## Amendment 21 (WP13c, 2026-11-09): Charge dashes

- **Research:** Charge is an autocast augment of the `attack` command, on by default, not while holding position,
  cooldown 10 Normal s (`liberty` AbilData:3825-3834); its effect applies `Charging` when the attack target is farther
  than 0.6 and nearer than 4 (EffectData:2062-2068, ValidatorData:183-190, :1697-1704); `Charging` multiplies speed
  by 2.2 for 3.5 Normal s and ends when the weapon fires (BehaviorData:967-975, ValidatorData:3007-3011). No later
  layer changes these; `voidmulti`'s impact damage needs Sundering Impact, which nobody researches at 5.0.14. In
  ticks: 63 (62.5, halves up) and 179.
- **B-43 fixed, narrowed:** latent rule `b36ec13` (capability `ArchetypeCapabilities::attack_dash`, a phase after
  target acquisition, the dash as speed buff 3, ended by a swing; per-unit `Entity::attack_dash_cooldown`, checksum
  schema 21; research gates it through `UnlockAbility` slug `attack_dash`), data `1ac40ac` (`psi_grey`: 2.2, 63, 179,
  0.6, 4; the `charge` research unlocks it). Matrix and battle 33 (41 / 10 / 17) bit-identical at both commits;
  goldens re-recorded only for the schema. Open: how the engine measures 0.6 and 4, when the autocast looks, and
  whether a new order ends a dash ([Q0071](../questions/closed/0071-charge-trigger-details.md), default the rule as
  landed).
- **The §3 row and WP13 name battle 23b, which does not research Charge;** no matrix battle does, so the data moved
  nothing the matrix measures. A scratch probe with the Zealots researching Charge (evidence §16.3) shows the dash:
  battle 33 goes from 67 to 68 Zealot wins of 68, with 5.78 Zealots left instead of 3.62.
- **Found:** B-94, Charge's autocast cannot be switched off (WP18).
- Evidence: [`2026-11-05-sc2-deviation-fixes.md`](../evidence/2026-11-05-sc2-deviation-fixes.md) §16. No commit was
  held.

## Amendment 22 (orchestrator, 2026-11-09): owner answers of 2026-11-09

The owner answered Q0058 and Q0062 to Q0070 (commit `bc3af54`). The answers, with the orchestrator's brief of the
same day, are this round's plan amendment (charter §6, short note). Each package is its own commit or commits,
tests first with a recorded red run, measured after each rule or data commit as plan D-3 states (matrix 16 seeds
against the previous step, battle 33 on 64 seeds, both goldens and the sandbox checksum in debug, release and
`wasm32-wasip1`). The stop rule of D-4 stands: a battle whose overall winner flips, except where the package explains
it with a cited StarCraft II reason, is held on a side branch.

| Package | Question, answer | Rule | B-ID |
|---|---|---|---|
| A | [Q0058](../questions/closed/0058-channeled-burst-interruption.md), option 3 | Each weapon carries the `Channeled` flag of its burst effect (5.0.14 data); a pending burst of a channeled weapon ends on any explicit order that replaces the attacker's orders (Move, Stop, Hold Position, Attack Move, an attack on another target, any other order not queued) | B-2 closed |
| B | [Q0063](../questions/closed/0063-splash-distance-rule.md), options 3 and 4 | A splash zone reaches a unit when the unit's edge is within it (`centre distance − victim radius ≤ R`); a weapon whose damage effect keeps `OffsetByUnitRadius` (the default) centres its area on the target's edge facing the attacker, the four weapons patch 1.1.0 changed clear it. Then WP8b's held line data (Hellion, Lurker, Colossus) and the per-strike search land | B-17 fixed; B-18 fixed |
| C | [Q0065](../questions/closed/0065-turret-idle-rate.md), option 2 | A turret whose data sets no `YawIdleRate` returns at its `YawRate` | B-30 fixed |
| D | [Q0067](../questions/closed/0067-unset-deceleration.md), option 2 | An unset `Deceleration` reads as the analogue's converted `Acceleration`; braking extends to orders that end without arriving and to pursuit | B-39 fixed |
| E | [Q0069](../questions/closed/0069-lurker-burrow-sections.md), option 2 | A mode may arm its weapon and cloak at an earlier section's end: the burrowing Lurker analogue at the `Stats` end (33 ticks), the visual transition to 45 | B-42 fixed |
| F | [Q0064](../questions/closed/0064-colossus-damage-timing.md), option 1 with the B-85 note | The Colossus' strikes and sweep stay on the release tick (B-81's Colossus part closed as the owner's choice); the Lurker's spine searches are spaced 2 ticks apart along the line | B-85 narrowed to the Colossus' search delay, closed by the answer |
| G | [Q0062](../questions/closed/0062-shield-break-life-minimum.md), [Q0066](../questions/closed/0066-random-delay-scaling.md), [Q0068](../questions/closed/0068-barrier-damage-order.md), option 1 each; [Q0070](../questions/closed/0070-lurker-without-burrow-button.md) option 1 | No rule change. B-15, B-41 lose their open parts; B-91 closes with the unscaled delay kept. Q0070 closed when plan `2026-11-09-client-mode-commands` landed the buttons | B-15, B-41, B-91 closed |

**Schema.** A package that changes the hashed encoding bumps the checksum schema from main's value at the time; the
pathfinding round (schema 22) landed first: this round's bumps are 23 (Q0058) and 24 (Q0063) after the merge.

### Result (2026-11-09)

Evidence: [`2026-11-05-sc2-deviation-fixes.md`](../evidence/2026-11-05-sc2-deviation-fixes.md) §17.

| Package | Commits | Outcome |
|---|---|---|
| A | rule `a9a24bf` (schema 23 after the merge with pathfinding Part A), data `0c0cb1e` | B-2 fixed. The data flag seven analogues' bursts (Zealot, Thor, Reaper, Queen, Liberator, Missile Turret, Colossus), not only the two the answer named |
| B | rule `2f65bc9` (schema 24 after the merge), offset data `089d6f5`, Colossus line `1b16eac`, Hellion line `585c2ab`, Lurker line `678a0db` | B-17 fixed; B-18 narrowed to one search per strike (§9.3). Battle 26's expectation re-recorded; battles 9a, 10 and 21 re-recorded by the decision below |
| C | data `9c2e8e4` | B-30 fixed |
| D | data `4c1e83a` | B-39 narrowed: the rule half (braking for orders that end without arriving and for pursuit) is not done |
| E | data `e59a23f` | B-42 fixed: the burrow's functional time is the `Stats` section end, 33 ticks; the `Actor` section's 45 ticks are the animation only, which the client does not present yet |
| F | none | B-81's and B-85's Colossus parts closed by the answer; the Lurker's spine spacing (B-85) waits for the Lurker's line |
| G | resolutions only | B-15, B-41, B-91 closed; Q0070 stays open for plan `2026-11-09-client-mode-commands` |

No landed commit flipped a battle's overall winner; battle 32's tie between red wins and unresolved became red wins under the edge rule (§17.2), as its claim says. Battle 33 stayed 41 / 10 / 17 throughout.

**Orchestrator decision (2026-11-09, short note under charter §6): the held lines land.** The Hellion's and the
Lurker's lines flipped battles 9a, 10 and 21, and the traces of evidence §17.8 show the flips are the game's
consequence of the data's line geometry, with cited sources, not defects. The Hellion's line landed as `585c2ab`
with 9a and 10 re-recorded on their unchanged setups (a stationary Hellion loses to the zerglings: 9a red (2, 4),
10 red (4, 7)). The Lurker's line landed as `678a0db` with battle 21 at 500 ticks, `blue (1, 1), red (0, 2)`: the
orchestrator proposed red (0, 1), but one seed of 20 leaves two marines out of range. Measured against the merged
tree, only 9a, 10 and 21 moved; battle 33 stayed 41 / 10 / 17 on 68 seeds; goldens unchanged. Still open from this
round: the rule half of Q0067 (B-39) and the Lurker's spine spacing (B-85).

## Amendment 23 (plan `2026-11-09-friendly-blocking` WP7, 2026-11-09): WP16's crowding items carried elsewhere

Plan [`2026-11-09-friendly-blocking`](2026-11-09-friendly-blocking.md) carried four of WP16's items
([evidence](../evidence/2026-11-09-friendly-blocking.md)):
- **B-48** is fixed by its WP5 (`c942cea`) and **B-93** by its WP6 (`5009df9`); Amendment 2's table says so.
- **M-19** (the marching crowd) no longer reproduces since plan `2026-11-09-sc2-pathfinding` Part A (B-99 to
  B-101): closed by that plan's commits.
- **M-21** (melee units at a contact ring stepping back once per weapon cycle) happens while an enemy touches the
  unit, outside that plan's rules; it stays here with B-50 (Q0035).

B-5, B-13, B-49, B-50, B-92, M-21, U-5 to U-7 and U-23 remain with WP16.

## Amendment 24 (orchestrator, 2026-11-10): owner answers Q0071 to Q0074, and the open rule halves

Short note under charter §6, on the owner's answers of 2026-11-10 (commit `55ae699`) and the items Amendment 22 left
open. Each item is its own commit or commits, tests first with a recorded red run, measured after each rule commit as
D-3 states (matrix 16 seeds against the previous step, built from main `3ae6409` for the first; battle 33 on 64
seeds; both goldens and the sandbox checksum in debug, release and `wasm32-wasip1`, re-recorded only with a traced
cause; the showcase's route metrics from `route_trace`: winner, units in range, give-ups, reversals no worse than
main). The stop rule of D-4 stands: an overall-winner flip without a cited StarCraft II reason is held and reported.

| Item | Source | Rule | B-ID |
|---|---|---|---|
| 1 | [Q0071](../questions/closed/0071-charge-trigger-details.md), option 1 with the optional details the owner endorsed | Keep WP13c's trigger (0.6 edge to edge, tried every tick). A running dash ends on an explicit non-attack order (Move, Stop, Hold Position) and survives an attack retarget. The 4 is the ground path distance on the navigation mesh (`Pathing 1`, the owner's engine note) where a route query is possible; the straight line stands only where none is (no mesh, the target's centre where the dasher's disc does not fit, a dasher that does not walk), which the module documents | B-43 closed |
| 2 | [Q0067](../questions/closed/0067-unset-deceleration.md), option 2, rule half | A unit with a finite deceleration brakes at it also when its order ends without arriving (Stop, Hold Position, an order given up or a target lost: it glides to rest along its last velocity, held to terrain) and in pursuit (it brakes into its weapon's range band instead of stopping within a tick) | B-39 closed |
| 3 | [Q0064](../questions/closed/0064-colossus-damage-timing.md)'s note on B-85 | The Lurker analogue's line searches land 2 ticks apart along the line, nearest first; the Colossus' line stays on the release tick. The pending searches are per-unit hashed state: checksum schema bump | B-85 closed |
| 4 | `DESIGN.md` B-113, plan `2026-11-09-sc2-pathfinding` Amendment 6 | A unit the crowd wedges inside its radius of a route corner re-plans from where it stands when its first leg is not passable for its whole disc, bounded per unit, if a measured fix exists; the earlier variants A to C (that plan's evidence, Amendment 5) did not help. Otherwise the attempts are recorded and B-113 stays open | B-113 |
| 5 | [Q0072](../questions/closed/0072-per-ability-hotkeys.md), [Q0073](../questions/closed/0073-allied-push-priority.md), [Q0074](../questions/closed/0074-surround-walk.md), option 1 each | No change: the code is already as answered. The four questions are closed | none |

### Result (2026-11-10)

Evidence: [`2026-11-05-sc2-deviation-fixes.md`](../evidence/2026-11-05-sc2-deviation-fixes.md) §18.

| Item | Commits | Outcome |
|---|---|---|
| 1 | rule `93dffe7`, test expectations `0a9af39` | B-43 closed. Matrix, battle 33 and showcase identical to main |
| 2 | rule `cd02e88`, fix `af70813` | B-39 closed. Battles 22a, 34, 35 moved, no winner changed; the first rule carried pushes on and changed the showcase, the fix restores it exactly |
| 3 | rule `adc4b08` (schema 26), data `1d58e67`, goldens `c207048` | B-85 closed. Only battle 21 moved, its winner and expectation unchanged |
| 4 | none | B-113 open: variant D flipped the showcase's winner and was rejected (§18.5) |
| 5 | `7273da7` | Q0071 to Q0074 closed |

Battle 33 stayed 47 / 16 / 5 on 68 seeds throughout; no overall winner flipped in any landed commit.

## Amendment 25 (plan `2026-11-10-group-routing` WP6, 2026-11-10): sanctioned item S-7

Short note under charter §6, recording the owner's answer to
[Q0079](../questions/closed/0079-group-consistent-routing.md) (option 2) in this plan's sanctioned list of §4. It
adds one row; no rule of this plan changes.

| ID | Item | Why it is not a bug |
|---|---|---|
| S-7 | Group-consistent routing: ground units that receive one `Move` or `AttackMove` command together (or one scenario initial order) take the lane of the group's leader round terrain obstacles when that route is at most `lane_tolerance_permille` longer than their own shortest route (`assets/catalog/movement_rules.ron`, 75 ‰) | Q0079, option 2: an "allows more" deviation under Q0051, configurable. StarCraft II routes each unit on its own; a tolerance of 0 restores that bit for bit (plan `2026-11-10-group-routing` D-6, test G-3). The game's magic box, which spreads goals by formation, is not modelled (that plan, §9) |

Implemented by plan [`2026-11-10-group-routing`](2026-11-10-group-routing.md) WP1 to WP5; evidence
[`2026-11-10-group-routing.md`](../evidence/2026-11-10-group-routing.md). `DESIGN.md` now names S-1 to S-7.

## Amendment 26 (WP13d, 2026-11-13): Concussive Shells slow on hit

Short note under charter §6 (single-cause bug fix with obvious tests; the effect engine of plan
[`2026-11-10-spellcaster-mechanics`](2026-11-10-spellcaster-mechanics.md) is reused, no new mechanic).

- **Research (SC2GameData 5.0.14, chain `core → liberty → swarm → void → voidmulti`):** the Marauder's missile
  impact runs `PunisherGrenadesSet` (`liberty` EffectData:1641-1645), whose first child `PunisherGrenadesSlow`
  (:1653-1660) applies the buff `Slow` behind the validators `PunisherGrenadesResearched` (a player requirement on the
  upgrade, ValidatorData:654-658), `PunisherGrenadesSlowTargetFilters` (`-;Massive`, :1424-1426), `NotStructure`
  (:1084-1086) and `NotFrenzied` (the Ultralisk's `Frenzy`, liberty UnitData:8079, a massive unit anyway). `Slow`
  (`liberty` BehaviorData:1256-1262): `MoveSpeedMultiplier` 0.5, `Duration` 1.5 Normal s (1.07 Faster s), one per
  unit (`MaxStackCount` 1, core BehaviorData:43), so a later hit refreshes it. `void` BehaviorData:547-549 only adds
  the removal validator `NoPurificationNova`; no later layer changes the rest. In ticks: 1.5 × 25 ÷ 1.4 =
  26.785714, so a unit slowed on tick `t` is free on `t + 27`. The code's 75 ticks (3 s) had no source.
- **Rule:** a new upgrade effect `WeaponHitEffect { target_slug, effect }` names an effect of
  `ability_effects.ron` that runs on each unit the target archetype's weapons strike directly once the owner has
  completed the upgrade (the counterpart of the player-requirement validator). It adds no per-player state (the
  completed slug is the unlock), so the checksum schema is unchanged. Target filters gain `without_attributes`
  (the editor's `-;Massive`). Splash strikes do not run it, as the game's impact set runs on the missile's target.
  `Entity::apply_concussive_slow` and buff id 2 are gone; the slow is the status `concussive_shells_slow`
  (`statuses.ron`, presentation `Slowed`), applied by the effect `concussive_shells_slow`, which the client shows
  with the existing `concussive_daze` look (`defaults.status.Slowed`).
- **Data:** `upgrades.ron` `concussive_shells`: `WeaponHitEffect(target_slug: "shock_golem", effect:
  "concussive_shells_slow")`; the status and effect cite the lines above.
- **Decisions:** (D-13d-1) the unlock lives in the upgrade's effects rather than a field of the weapon, so
  `WeaponSpec` (hashed with every projectile) is unchanged; it applies to every weapon of the archetype, which for
  the Marauder analogue is its one weapon. (D-13d-2) The weapon hit's effect context records the attacker's type
  with ability index 0: a weapon hit opens no area or tether, the only readers of that index. (D-13d-3) Out of
  scope, recorded: `NoPurificationNova` (no Purification Nova status exists; it returns with the Disruptor's
  nova).
- **Tests:** `crates/sim_core/tests/concussive_shells_tests.rs` (catalog data and sourced values; no slow without
  the research or with another player's; × 0.5 on the first researched hit; massive unit and structure immune;
  27 ticks; a refresh does not stack), `upgrades.rs` unit tests (index order, RON form), the client's
  `effect_catalog_tests.rs` (a researched hit publishes `Slowed` and the client shows it with `concussive_daze`;
  none without the research), and the snapshot and GPU status tests now land the shipped status instead of the
  removed buff.
- **Determinism:** no golden replay, matrix battle or showcase researches Concussive Shells, so no hashed state
  changes (golden replays pass unchanged in debug).
- **B-44 and B-77 fixed; B-68 narrowed** (Concussive Shells now has its effect; 12 remain for WP18).

## Amendment 27 (plan `2026-11-28-carrier-interceptors` WP6, 2026-11-26): B-22 fixed by its own plan

WP18's "→ own plans" item B-22 (Carrier interceptors as one 8-strike weapon) is fixed by plan
[`2026-11-28-carrier-interceptors`](2026-11-28-carrier-interceptors.md): the Carrier analogue carries a hangar and a
launch weapon, and its interceptors are unit entities (`saucer_interceptor`) launched, recalled, docked and killed with
it. Its deferred halves are B-229 (the strafe) and B-230 (hangar card commands).

## Amendment 28 (WP8c, 2026-11-29): the Ultralisk's frontal arc, as built

Evidence: [`2026-11-05-sc2-deviation-fixes.md`](../evidence/2026-11-05-sc2-deviation-fixes.md) §19.

- **Sourced (§19.1):** 5.0.14's cleave is `KaiserBladesDamage`'s own `AreaArray` (`swarm` EffectData:2272–2281):
  `Arc 45` and `Arc 180`, both `Radius 2`, `Fraction 0.33`, the struck target excluded, centred on the target's near
  edge (`OffsetByUnitRadius`) and turned to the attack (`OffsetAreaByAngle`, both from `DU_WEAP`, `core`
  EffectData:128–129). The 45° entry lies inside the 180° one at the same fraction, so the data are one zone of 2 at
  0.33 in a 180° arc. The plan's **verify** on the arc, width and range is resolved.
- **Rule, latent** (`104933f3`): `SplashShape::Arc(SplashArc { half_angle })`, authored `Arc(arc_deg)` with
  `0 < arc_deg <= 180`, target-centred only; one search at the impact point, reaching a unit whose disc meets the
  zone's sector (`SplashSpec::reach_distance`, the arc's form of the Q0063 edge rule; D-8c-1 below). A circle and a
  line reach exactly as before. Checksum schema 67 → 68 (provisional, the next free at merge) for the new tag. With the
  schema left at 67 both golden replays and the sandbox reproduce `main` on native debug and release and
  `wasm32-wasip1` release and debug (8 of 8); re-recorded at 68 and proved on the same four builds.
- **Data** (`72cd95cc`): `stag_behemoth`'s splash is that zone and arc. Matrix battles 15 and 27 moved from their
  first cleave on; no winner changed and every expectation holds, so stop rule D-4 does not apply and no claim needs
  restating (§19.3). Goldens and sandbox unchanged (no Ultralisk in them).
- **Decisions.** (D-8c-1) How an arc meets a unit's radius is not sourced; the arc extends the owner's edge rule
  (a zone reaches a unit whose edge lies within it) to "a unit whose disc meets the sector", a minor detail under
  charter §8. (D-8c-2) The two `AreaArray` entries are authored as one zone, which the shape cannot tell apart from
  the game's pair since radius and fraction are equal. (D-8c-3) An arc is per splash, not per zone: no 5.0.14 weapon
  this catalog models gives its zones different arcs.
- **New, found: B-257** (presentation): the `SplashVisual` event carries no arc, so `cleave_impact` draws the cleave
  as a full disc of radius 2.
- **Not done here:** WP8d (the Mutalisk's glaive, B-20).

## Amendment 29 (WP8d, 2026-11-29): the Mutalisk's glaive bounces, as built

Evidence: [`2026-11-05-sc2-deviation-fixes.md`](../evidence/2026-11-05-sc2-deviation-fixes.md) §20.

- **Sourced (§20.1):** the glaive is a chain of three missiles (`liberty` EffectData:2185–2241): 9 to the target,
  then a search of radius 3 around the landing for one enemy that is seen, damageable and neither the unit just struck
  nor the one before it (`MaxCount 1`, `ExcludeArray Target` and `Outer`, `noMarkers`), struck by a second missile for
  3, and once more for 1; +1, +0.333 and +0.111 per Flyer Attacks level (`liberty` UpgradeData:669–672); the bounce
  missile flies the glaive's 18.75 (MoverData:126–148); no cliff or plane filter, no delay besides the flight. The
  plan's **verify** on the damages, count, radius, filters and delay is resolved.
- **Rule, latent** (`e92c32d4`): `WeaponSpec::bounce` (`BounceSpec`, validated in `catalog/bounce_validation.rs`) and
  `combat_resolution/bounce.rs`; each missile carries the units its chain was aimed at (`ActiveProjectile::chain`).
  A bounce is an ordinary weapon strike with its step's damage, launched where the missile lands, and is drawn as an
  ordinary projectile from the struck unit's bubble with the weapon's own looks. Checksum schema 68 → 69
  (provisional, the next free at merge). With the schema at 68 and both fields unhashed both golden replays and the
  sandbox reproduce `main` on native debug and release and `wasm32-wasip1` release and debug (8 of 8), and the matrix
  is bit-identical; re-recorded at 69 and proved on the same four builds.
- **Data** (`ae2d99c0`): `sonic_bat`'s two weapon blocks carry the chain. Only matrix battles 16b and 34 move (16a and
  17 have no second enemy). 34 keeps its claim on every seed. 16b keeps the marines' win on the seeds of record and on
  18 of 20 seeds; on `main`'s two closest runs (seeds 5 and 8) the Mutalisk now wins. Its winner over the seeds does
  not change, so stop rule D-4 does not apply; the flips are listed and the claim is restated under charter §8
  ("Two marines usually beat a mutalisk; on a close run its glaive's bounce to the second marine wins it"), the
  expectation unchanged. Goldens, sandbox and battle 33 unchanged by the data.
- **Decisions.** (D-8d-1) The order of the unsorted one-unit search is not sourced: the nearest by edge distance, ties
  to the lowest id. (D-8d-2) The search reaches a unit's edge (Q0063). (D-8d-3) A chain excludes the units it was aimed
  at; whether one glaive's marker also turns away another Mutalisk's bounce is not modelled. Each a minor detail
  under charter §8.
- **Bounds.** A chain makes at most 8 bounces (`MAX_BOUNCE_STEPS`), and a bouncing weapon has no area, impact spawn,
  launch channel or movers (validation), since no 5.0.14 weapon this catalog models combines them.
- **WP8** is complete apart from WP8e's record (B-21, fixed by its own plan).

## Pointer (2026-12-03): B-39's pursuit brake moved into the band

Plan [`2026-12-03-slowing-and-no-deceleration`](2026-12-03-slowing-and-no-deceleration.md) WP2 (D-2) moves the start of
a chase's deceleration from before the weapon's band to inside it (the 5.0.11 patch note on workers), keeping Q0067's
rate; the glide reads the unit's own motion (`Entity::own_velocity`) instead of its achieved velocity.

## Amendment 30 (planning, 2026-12-07): B-18, each strike searches its area

Owner's answer to [Q0190](../questions/closed/0190-colossus-double-sweep-flips-battle-12b.md) (a): fix B-18 and restate
matrix battle 12b, with the standing rule that a genuine bug fix toward 5.0.14 always allows restating the matrix
battles it moves, each with a trace showing the corrected behaviour. This amendment is the full plan (charter §6: it
moves battle outcomes) for the last open part of B-18, re-diagnosed on `main` `4ecffbe9` (checksum schema 79). It
supersedes D-4's "a winner flip is a stop" for this change only, under that answer; S-3 below keeps the stop for a
battle that moves because behaviour is broken.

### A30.1 What 5.0.14 does (sourced)

SC2GameData `5444e12f13`, chain `core → liberty → swarm → void → voidmulti`; read again for this amendment.

- **The Colossus' shot is two sweeps, each with its own marker.** `ThermalLances` is a `CEffectSet` of
  `ThermalLancesForward` and `ThermalLancesReverse` (`liberty` EffectData:2357–2360). Each is a
  `CEffectCreatePersistent` at the target with its own `Marker` (`MatchFlags Id`, :2366–2368, :2391–2393), 11 periods
  whose offsets run −1.25 to 1.25 across the attack (:2373–2383) and back (:2398–2408), each period a
  `ThermalLancesE` / `ThermalLancesEReverse` search of radius 0.15 that excludes the target (:2412–2418, :786–790), and
  an `ExpireEffect` `ThermalLancesMU` on the target (:2385, :2410). The damage carries `noMarkers` (`voidmulti`
  EffectData:964–970). So within a sweep a unit found by several searches is struck once, and the two sweeps strike
  it twice: once per sweep, twice per shot. The target takes one `ThermalLancesMU` per sweep, twice per shot.
  `DisplayAttackCount 2` (`liberty` WeaponData:503); Liquipedia shows "10 (+1) (x2)". Evidence §9.1 holds unchanged.
- **The general structure.** In 5.0.14 a strike is one run of its damage chain, and the area belongs to that chain:
  either the damage effect's own `AreaArray` (the Liberator's `LiberatorMissileDamage`, one per missile, `void`
  EffectData:2932–2940) or the searches of the strike's persistent (the Colossus' sweeps). No 5.0.14 weapon in this
  catalog lands several strikes that share one search. The rule is therefore **an area is searched once per strike**,
  with the `noMarkers` marker scoped to that strike. It names no weapon and reads only `attacks_count` and the hit's
  strike count.
- **The other line weapons are not affected.** The Hellion's `InfernalFlameThrower` (`liberty` WeaponData:582–594) and
  the Lurker's `LurkerMP` (`swarm` WeaponData:215–224) carry one marker on the weapon and make one attack (no
  `DisplayAttackCount`); their damage effects carry `noMarkers` (`liberty` EffectData:2605, `swarm` :3035). A unit on
  either line is struck once per attack, as today (`attacks_count: 1` for `napalm_wheeler` and the burrowed
  `burrow_scorpion`). The Ultralisk's arc (one strike) and the Baneling's burst (one strike) are not affected either.
  The Liberator's anti-air rockets space their two strikes (`strike_interval_ticks` 1), so each is already its own
  shot with its own search, as 5.0.14's per-missile `AreaArray` has it; this rule leaves them unchanged.
- **Timing is not changed.** The sweeps' 0.0227 s periods and the 0.25 s `ThermalLancesDamageDelay` stay on the
  release tick by the owner's answer to [Q0064](../questions/closed/0064-colossus-damage-timing.md) (B-81's and
  B-85's Colossus parts closed, Amendment 22 package F).

### A30.2 Diagnosis on `main` `4ecffbe9`

- **Who has more than one strike in one hit.** `begin_strikes` (`crates/sim_core/src/combat_resolution.rs`) returns
  `attacks_count` for a weapon whose strikes land together (`strike_interval_ticks` 0) and no first-strike delay;
  `advance_pending_strikes` lands every remaining strike of a delayed volley together. That count travels as
  `PreparedShot::strikes`, `ActiveProjectile::strikes` and `HitSource::strikes`. In the shipped catalog the only
  weapon with an area whose strikes land together is `tripod_annihilator`'s `Thermal Lance Sweep` (`attacks_count: 2`,
  `strike_interval_ticks: 0`, line across at the target, `assets/catalog/units.ron`). The Liberator analogue
  (`sky_bastion`, two strikes, `strike_interval_ticks: 1`) lands one strike per shot.
- **The direct strike counts strikes, the area does not.** `apply_weapon_hit` strikes the target `source.strikes`
  times. `apply_splash` lays out the search points once and calls `strike_area` once, for a circle, an arc or an
  unspaced line. `strike_area` strikes each unit in reach once, at the fraction of its nearest search point, and
  `land_area_hits` applies one `strike_through_barrier` per unit, ignoring `source.strikes`. So a unit beside the
  Colossus' target on the sweep's line takes one strike per shot instead of two. This is the whole of B-18 today.
- **The same one-search gap at every call site.** `apply_splash` is reached from `resolve_instant_shot` (target-centred
  areas and `SplashImpact::Attacker` areas) and `resolve_projectile_impact` (an impact on a unit and on a lost
  target's point). `strike_target_on_other_level` (the attacker-centred area's other-level strike) also strikes
  once. A rule written in `apply_splash` and in `strike_target_on_other_level` covers every path. The pending-line
  path (`advance_pending_lines`, `HitSource::strikes: 1`) already searches once per spaced search.
- **A spaced line cannot carry two strikes today.** A line with `period_ticks > 0` keeps one `Entity::pending_line`
  (one marker set, `PendingLine::struck`) and a new line replaces a pending one. A two-strike spaced line would need
  two pending lines. No 5.0.14 weapon has one (the Lurker's spines are the only spaced line, one attack), so load
  validation will reject the combination (D-30-3) instead of modelling it.
- **Presentation.** `emit_search_visuals` publishes one `SplashVisual` per search point per shot. The client effect
  `lance_sweep` (`assets/catalog/effects.ron`) is authored for that: "Two strikes of one attack land on one tick
  along the same line and draw one sweep." No presentation change is needed.
- **Hashed state.** The rule changes damage, which is hashed through life and shields. It adds no field, and the
  encoding (`crates/sim_core/src/checksum/encoding.rs`, schema 79) is untouched.

### A30.3 Decisions

- **D-30-1. One search per strike.** `apply_splash` lays out its search points once (positions do not change within
  the call) and then, for each strike the hit carries, runs one `strike_area` with no marker carried between strikes.
  Within a strike a unit is still struck once (the per-strike marker). The primary target is still spared by the area
  and struck directly `strikes` times. `strike_target_on_other_level` likewise strikes once per strike. A unit killed
  by an earlier strike is skipped by the later ones because `area_may_strike` reads `is_damageable` (life above
  zero). Each strike's landing records presentation and runs retaliation per struck unit, as one landing does today
  (5.0.14 runs each damage effect's responses).
- **D-30-2. No shortcut.** The loop re-scans the entities for each strike instead of landing one hit list twice. The
  second scan is what the game does (a sweep searches again) and handles a unit killed by the first strike without a
  special case. It costs one more pass over the entities per Colossus shot. No throughput scenario has a Colossus
  analogue (`crates/sim_core/benches/throughput_scenarios.ron`), and the plain loop needs no `PERFORMANCE RATIONALE`.
  `apply_splash` is about 86 lines today; if the loop pushes it past clippy's limit, the unspaced landing moves into
  its own helper. No suppression is allowed.
- **D-30-3. Bound.** Catalog validation rejects a line with `period_ticks > 0` on a weapon with `attacks_count >= 2`,
  with a typed error naming `splash.shape.period_ticks` ("a spaced line belongs to a single-strike weapon"), because
  no 5.0.14 weapon this catalog models combines them (A30.2). This is scope recorded under Q0002. A future weapon
  that needs it gets its own plan for several pending lines.
- **D-30-4. Visuals unchanged.** There is one `SplashVisual` set per shot, not one per strike (A30.2).
- **D-30-5. No new data.** No catalog field is added. `attacks_count` already says how many strikes a hit carries,
  and the rule asks for no identity (charter §3.3). An analogue whose game data scoped one marker across several
  strikes would need a field, and none exists in this catalog (A30.1). That case is recorded here, not modelled.
- **D-30-6. Checksum.** No schema bump is predicted. If the implementation finds it needs a hashed field, it stops
  (S-4) and this plan is amended first. Such a field would take the next free schema number at merge: 80 is taken by
  the transport build in flight.

### A30.4 Acceptance: principled properties (fixed before implementation)

P-1 to P-11 are tests written red first (recorded red run). They use scratch archetypes and `WeaponSpec`s in
`crates/sim_core/tests/splash_strike_count_tests.rs`, and in `#[cfg(test)]` units where they need the workspace. No
shipped slug is named.

| # | Property |
|---|---|
| P-1 | A two-strike instant shot with a target-centred line across the attack: a bystander whose edge is within a search's zone takes exactly two strikes, each mitigated on its own (armour per strike); the target takes two direct strikes; a bystander outside every zone takes none. Red today: one strike. |
| P-2 | The rule does not ask the shape: P-1 holds for a circle and for an arc of the same weapon. |
| P-3 | For `attacks_count` k in {1, 2, 3}, a bystander in reach takes exactly k strikes. With k = 1 every unit's life and shields equal today's for the same world (single-strike weapons unchanged). |
| P-4 | The marker is per strike: a bystander reached by several search points of one line (points 0.25 apart, unit radius 0.375) takes exactly k strikes, not k × points. |
| P-5 | A bystander whose life is below one strike dies to the first strike and is not struck, revealed to or retaliated for by the second: the second search's hit list leaves it out (unit test on `CombatWorkspace::splash_hits`). |
| P-6 | Two strikes in one hit equal two one-strike hits landed in sequence on an identical world: every bystander's life, shields and barrier state match, including a shielded bystander whose shields break on the first strike. |
| P-7 | Retaliation does not compound: after a two-strike shot, every surviving unit's order queue and weapon target equal those after a one-strike shot on an identical world. |
| P-8 | An attacker-centred two-strike area strikes its target and bystanders twice each; its other-level strike strikes a target on another level twice. |
| P-9 | A two-strike projectile with an area searches twice on an impact on its target and on a lost target's point. |
| P-10 | Load rejects a spaced line (`period_ticks > 0`) on a weapon of two or more strikes with the typed error of D-30-3; the shipped catalog loads (`runtime_catalog_tests.rs` unchanged and green). |
| P-11 | One `SplashVisual` per search point per shot, whatever the strike count. |
| P-12 (measured) | Every world without a ground fight of the Colossus analogue is byte-identical to WP0's base: every matrix battle other than 12a, 12b and 26 at the four seeds of record and development seeds 1 to 16 (12c and 35 included: their colossi have no ground target); battles 31 and 33; the showcase and showcase-effects worlds; the skirmish scenario for 6,000 ticks; both goldens and `DEFAULT_SANDBOX_CHECKSUM` on native debug and release and `wasm32-wasip1` debug and release; the movement harness families on seeds 1 to 1,000. |
| P-13 (measured) | The 12b trace: on the first seed of record, at the Colossus' first shot that has two marauders beside its target on the line, each of those two loses exactly 18 life (2 × (10 − 1)) on that tick, where WP0's base trace shows 9, and the target loses 18 in both. |
| P-14 (measured) | WP0's probe: across every measured world, the only hits that reach an area with `strikes >= 2` are the Colossus analogue's, with exactly 2; no hit reaches `apply_splash` with 0 strikes. |

### A30.5 Worlds predicted to move

- **12b `12b_colossus_vs_3_marauders`** ("Three armor-killers fell a colossus", today `blue (0, 0), red (1, 999)`).
  **Predicted to flip to the Colossus** on most seeds. The three marauders stand in a column 1 apart across the
  attack, exactly on the sweep's line (search points at 0 and ±1.0; marauder radius 0.5625), so all three take
  2 × 9 per shot instead of the target 18 and the others 9. Evidence §9.3 measured 16 / 4 / 0 on the circle and §9.4
  14 / 6 / 0 on the line, both before many later changes. **Restated** under the owner's answer: the expectation
  becomes the measured outcome over the four seeds of record and seeds 1 to 16, with the smallest ranges that hold.
  If the winner splits across seeds, the claim says so, as 16b's did under Amendment 29. The new claim names the
  mechanism (for example, "A colossus's two sweeps strike all three marauders of a column each shot; the colossus
  usually wins"). The fixture comment carries the P-13 trace, the per-seed table and this amendment's number.
- **12a `12a_colossus_vs_6_marines`**: predicted to keep its winner and end sooner. A marine on the line takes 30
  per shot instead of 15 (Light, 45 life: 2 shots instead of 3). Restated only if a range breaks, with its own trace.
- **26 `26_100_lings_vs_6_colossi`** (zerglings win all 24 runs with 25 to 45 left): a zergling on a sweep's line
  takes 30 per shot instead of 15 (35 life: 2 shots instead of 3). **Predicted: fewer zergling survivors; the winner
  may flip on some seeds.** If the expectation `blue (1, 45)` breaks, the battle is restated under the owner's rule
  with its own first-difference trace showing a zergling on the line struck by both sweeps. That holds only if the
  trace shows no broken behaviour (S-3).
- **Everything else: no movement** (P-12). No golden, scenario, sandbox, throughput scenario or harness mirror army
  contains the Colossus analogue (mirror armies draw supply 1 to 4; the sandbox's turreted role finds the Siege Tank
  analogue first), and 12c and 35 have no ground target for their colossi.

### A30.6 Stop rules (fixed in advance)

| # | Condition | Action |
|---|---|---|
| S-1 | Any world of P-12 differs | Stop. Report the first differing tick and entity with a trace. |
| S-2 | P-13 fails: a marauder on the line is struck once, three times, or with damage other than 9 per strike | Stop. The rule is wrong, not the battle. |
| S-3 | A moved battle's first-difference trace shows broken behaviour: a unit off every search struck, a dead unit struck, a struck count other than the hit's strikes, units stalling or not engaging reachable targets | Stop. The battle is not restated. |
| S-4 | The change needs a hashed field or a schema bump | Stop. Amend the plan first (D-30-6). |
| S-5 | P-7 fails (a second landing changes an order or a target) | Stop. Report the retaliation path; do not special-case it. |
| S-6 | P-14 finds a hit with 0 strikes reaching an area, or a weapon other than the Colossus analogue with 2 or more | Stop. Report the hit. |
| S-7 | Anyone runs a held-out set (HZ-A, HZ-H, HZ-B2, HZ-C2, HC, HF, HE, seeds 500,001 to 500,016) | Forbidden. Measurement uses only the seeds of record, development seeds 1 to 16 and harness seeds 1 to 1,000. |

### A30.7 Work packages (one implementation agent, one `package` gate)

- **WP0 (XS; scratch only).** On `main`, build `matchup_trace` and `movement_harness` in release, and record the base
  in `~/scratch/b18/base/`: the whole matrix at the seeds of record and development seeds 1 to 16; battles 31 and 33;
  the showcase worlds; skirmish; both goldens and the sandbox on the four builds; harness family digests for seeds
  1 to 1,000; and the 12b battle trace (`--battle 12b_colossus_vs_3_marauders`, units CSV) for P-13's "before". Add a
  scratch-only probe (never committed; it may name slugs) that counts, per weapon, the hits reaching `apply_splash`
  by `strikes` (P-14). Run heavy jobs one at a time, never beside a `cargo gate` or a workspace `cargo test`
  (charter §7), under `CARGO_TARGET_DIR=/home/spacescuffle/cargo-target/<worktree-name>`.
- **WP1 (S; the rule).** Red tests P-1 to P-11 first, with the red run recorded. Then D-30-1 to D-30-4 in
  `combat_resolution.rs` and `catalog/validation.rs`. Update the module invariant 1 and the doc comments of
  `apply_splash`, `strike_area` and `strike_target_on_other_level` ("once per strike"). One commit, or the tests then
  the rule.
- **WP2 (S; measure and restate).** Measure every world of WP0 against the base (P-12, P-14), write the P-13 trace,
  and restate 12b, and 12a or 26 only if their expectations break. Each restatement goes in
  `crates/sim_core/tests/fixtures/matchup_matrix.ron` with its comment (cause, this amendment, Q0190 (a), the traced
  seed and tick, the per-seed table). Evidence goes in a new §21 of
  [`docs/evidence/2026-11-05-sc2-deviation-fixes.md`](../evidence/2026-11-05-sc2-deviation-fixes.md).
- **WP3 (XS; bookkeeping).** DESIGN.md: the B-18 row becomes **fixed** (commit, tests, restated battles, evidence
  §21). Plan: an "As built" note under this amendment. Q0190: its `## Resolution` names the fix commit (the orchestrator is closing Q0190 to `closed/` on `main`; this amendment's link to it follows the move at merge).

### A30.8 File ownership

| WP | Files |
|---|---|
| WP1 | `crates/sim_core/src/combat_resolution.rs`, `crates/sim_core/src/catalog/validation.rs` (and its unit tests), `crates/sim_core/tests/splash_strike_count_tests.rs` (new) |
| WP2 | `crates/sim_core/tests/fixtures/matchup_matrix.ron` (12b; 12a and 26 only if they break), `docs/evidence/2026-11-05-sc2-deviation-fixes.md` (§21) |
| WP3 | `DESIGN.md` (B-18 row), this plan (As built), Q0190's file (Resolution) |
| Not touched | `sim_types`, the checksum encoding and both golden fixtures, `assets/catalog/*.ron`, `client`, `asset_baker` |

### A30.9 Out of scope (Q0002)

- A marker scoped across several strikes (D-30-5) and a spaced line with several strikes (D-30-3): rejected or not
  modelled, because no 5.0.14 weapon this catalog models needs them.
- The sweeps' timing (Q0064, closed) and drawing the two sweeps separately (D-30-4).
- `ColossusAttackDamageMaxRange` (≤ 2 from the attack's target point, `voidmulti` EffectData:969) is already
  recorded in evidence §5; it is not reopened here.

### A30.10 As built (2026-12-08)

Evidence: [`2026-11-05-sc2-deviation-fixes.md`](../evidence/2026-11-05-sc2-deviation-fixes.md) §21. Branch `b18-build`
on `main` `5acd3df4` (schema 79, unchanged).

- **WP1** (`12f8408e`): D-30-1 to D-30-4 as written, in `combat_resolution.rs` and `catalog/validation.rs`. P-1 to
  P-11 pass; the red run failed P-1 to P-6, P-8, P-9 and P-10's refusal, while P-7, P-11 and P-10's shipped-catalog
  check are guards that hold before and after. No hashed field (S-4 did not fire).
- **WP2.** Only 12a, 12b and 26 moved (P-12 holds for every other world; S-1 did not fire). P-13 holds: on seed
  3203386110 tick 2 the two marauders beside the target lose 18 each (9 on `main`), the target 18 on both. P-14
  holds: only the Colossus analogue reaches an area with 2 strikes, none with 0. Every moved battle's first
  difference is the Colossus' first shot, with the same units struck, and every non-lethal loss is exactly two
  strikes (S-2, S-3, S-6 did not fire).
  - 12a keeps its expectation and ends sooner; not restated.
  - 12b is restated (Q0190 (a)): the colossus wins 6 of 20 seeds, both sides die on 3, the marauders win 11. The plan
    predicted the colossus would win most seeds; the claim now says the trade is even. Expectation
    `blue (0, 1), red (0, 3)`.
  - 26 is restated under the owner's standing rule (Q0190 (a)): the colossi win 16 of 20 (3 of the 4 seeds of
    record), more than the plan's "may flip on some seeds". Expectation `blue (0, 17), red (0, 5)`.
- **WP3.** DESIGN.md's B-18 row is fixed; Q0190 has its resolution.

## Amendment 31 (planning, 2026-12-08): B-68, the researches that change nothing

B-68 (`DESIGN.md` §4) lists eleven researches of `assets/catalog/upgrades.ron` that complete and change nothing:
Drilling Claws, Smart Servos, Personal Cloaking, Cloaking Field, Phase Blink, Shadow Stride, Tunneling Claws,
Nanomuscular Swell, Adaptive Talons, Microbial Shroud and Neural Parasite (`effects: []`). This amendment is the full
plan (charter §6: a new mechanic and several packages) for the part of WP18 that B-68 names. It decides the scope of the
neighbouring WP18 rows (B-38, B-69, B-70, B-97), gives each research its 5.0.14 value and behaviour, says what is data
and what needs a capability mechanic, and defers the rest with reasons. Planned on `main` `0fc96ef8` (checksum schema
80).

### A31.1 Sources

`SC2GameData` `5444e12f13`, chain `core → liberty → swarm → void → voidmulti` (catalog time audit §2.2: `libertymulti`,
`swarmmulti` and `balancemulti` are not 5.0.14), local copies in `~/scratch/combat_wp3_data/<layer>/`. Normal seconds
become ticks by × 25 ÷ 1.4 (17.857 per Normal s); a regeneration rate per Normal s becomes per tick by × 1.4 ÷ 25;
cooldowns round half up to whole ticks (Q0052 S-5), status durations stay exact. Secondary, for confirmation only and
never copied into shipped files: `~/scratch/sc2-wiki/` (`starcraft-fandom/pages/Infestor__Development.wikitext`,
`Hydralisk__StarCraft_II_.wikitext`, `sc2mapster/pages/Data__Effects__Teleport.wikitext`).

### A31.2 What each research does in 5.0.14, and what it needs here

"Gate" is the research's unlock of an ability: the ability's command carries `Requirements="Use…"` on the research
(the requirement table itself is not in the local copy; the upgrade's `AffectedUnitArray` and the button name it).
"Data" means the catalog can express it with the mechanics on `main` plus this amendment's rules; "rule" names the
capability mechanic it needs.

| # | Research (5.0.14 id) | Analogue | 5.0.14 behaviour and values (cited) | Needs | Here |
|---|---|---|---|---|---|
| R1 | Adaptive Talons (`DiggingClaws`) | `burrow_scorpion` (Lurker) | Shortens `BurrowLurkerMPDown` (`voidmulti` UpgradeData:773–787): `RandomDelayMax` −0.125, `Actor` duration −1, `Collide` delay −0.66 and `Stats` delay −0.66 Normal s. Base (`swarm` AbilData:1654–1674, `void` :149–155): `Stats` 1.8332, random 0.25, `Actor` 2.5. So the burrow's stats arrive at 1.1732 Normal s = **21 ticks** (today 33) and its random extra is at most 0.125 Normal s = **2.232143 ticks** (today 4.4643); unburrowing (`BurrowLurkerMPUp`) is unchanged | Rule M1 (a research changes a mode's channel) + data | **Built** (WP1) |
| R2 | Personal Cloaking (`PersonalCloaking`) | `specter_android` (Ghost) | Gates `GhostCloak` (`liberty` AbilData:1241–1256: `CAbilBehavior`, `Toggle`, `Transient`, On costs 25 energy, Off free), which applies `GhostCloak` (`liberty` BehaviorData:687–697): `Cloak`, energy regeneration −1.4765 per Normal s (= **−0.082684 per tick** on top of the unit's own +0.0315), removed when the unit has no energy (`RemoveValidatorArray hasEnergy`). Unit: `liberty` UnitData:5023, :5039–5040 | Rule M2 (transient cloak mode) + data | **Built** (WP2) |
| R3 | Cloaking Field (`BansheeCloak`) | `cloak_gunship` (Banshee) | Gates `BansheeCloak` (`liberty` AbilData:1343–1358), identical to R2's: 25 energy, `BansheeCloak` behaviour −1.4765 per Normal s, removed at no energy (`liberty` BehaviorData:698–708). Unit: `liberty` UnitData:5405, :5412–5413 | Rule M2 + data | **Built** (WP2) |
| R4 | Phase Blink (`BlinkTech`) | `warp_strider` (Stalker) | Gates `Blink` (`liberty` AbilData:3050–3063: order range 500, cooldown 10 Normal s = **179 ticks**, `ToSelection`, no vision needed), whose `CEffectTeleport` `Blink` (`liberty` EffectData:2347–2356) moves the caster to the target point within `Range 8`, placing it within `PlacementRange 8` around the caster (`PlacementAround CasterUnit`) when the point is not valid, keeps its queued orders (`ClearQueuedOrders 0`), tests `TestCliff`, and is refused under Fungal Growth (`swarm` EffectData:2180–2182, already `suppress_blink`) | Rule M3 (teleport placement and follow-up effect) + data | **Built** (WP3) |
| R5 | Shadow Stride (`DarkTemplarBlinkUpgrade`) | `shadow_visitor` (Dark Templar) | Gates `DarkTemplarBlink` (`voidmulti` AbilData:1301–1315: order range 500, cooldown 20 Normal s = **357 ticks**), whose teleport (`voidmulti` EffectData:1474–1485) has R4's range 8, placement 8, `TestCliff` and Fungal validator, and then runs `DarkTemplarBlinkAB` (:231–235): the behaviour `DarkTemplarBlinkAttackDelay` (`voidmulti` BehaviorData:40–48), `SuppressAttack` for 1 Normal s = **17.857143 ticks**. Unit: `voidmulti` UnitData:315, :317 | Rule M3 + rule M4 (a status suppresses attacks) + data | **Built** (WP3) |
| R6 | Nanomuscular Swell (`Frenzy`; the ability is Lunge) | `thorn_viper` (Hydralisk) | Research at the Hydralisk Den, 90 Normal s (`voidmulti` AbilData:542–546; catalog audit §2.2), upgrade `voidmulti` UpgradeData:969–977. Gates `HydraliskFrenzy` (`voidmulti` AbilData:560–568: `CAbilEffectInstant`, `Transient`, no energy, cooldown 14 Normal s = **250 ticks**), which applies `HydraliskFrenzy` to the caster (`voidmulti` EffectData:2484–2488; BehaviorData:1070–1076): move speed × **2** for 1 Normal s = **17.857143 ticks**. Unit: `voidmulti` UnitData:704, :730. (The unused `HydraliskFrenzySet`, EffectData:242–254, also orders a move; the ability does not run it) | Rule M5 (an instant self effect; a status may speed up) + data | **Built** (WP4) |
| R7 | Microbial Shroud (`MicrobialShroud`) | `mycelium_shaman` (Infestor) | **No research in 5.0.14.** The ability `AmorphousArmorcloud` (`voidmulti` AbilData:833–846) has its requirement commented out (:844) and its button carries none (:845); the Infestation Pit's card has no button for `Research6` (`voidmulti` UnitData:1821–1822 keep only Neural Parasite), so the research entry at `voidmulti` AbilData:598–604 is unreachable. The wiki's history agrees (research dropped in patch 4.12). The ability itself (75 energy, range 9, a persistent cloud) is not modelled (B-69) | Data: delete the research | **Built** (WP5): the row leaves `upgrades.ron`; the ability stays B-69 |
| R8 | Neural Parasite (`NeuralParasite`) | `mycelium_shaman` (Infestor) | Researched at the pit (`swarm` AbilData:1071–1078, 110 Normal s; `voidmulti` UnitData:1821); gates `NeuralParasite` (`liberty` AbilData:946–963, `swarm` :1098–1104, `voidmulti` :789–797): 100 energy, range 8, a channelled control of one ground, non-heroic enemy, interruptible and cancellable | A whole ability (channel, control transfer, B-69) | **Deferred** (A31.10); built by plan `2026-12-08-control-spells` WP3 (2026-12-10) |
| R9 | Tunneling Claws (`TunnelingClaws`) | `rhino_beetle` (Roach) | Lets a burrowed Roach move: `RoachBurrowed` speed 1.4062 Normal (= 0.078747 per tick), acceleration 1000, collision `Land1` off and `Land7` on; its burrowed regeneration bonus is set to 0 (`liberty` UpgradeData:778–787, `swarm` :318–323, `voidmulti` :552–559) | The Roach's burrow (B-38) and the Burrow research, neither shipped | **Deferred** (A31.10); built by plan [`2026-12-08-zerg-burrow`](2026-12-08-zerg-burrow.md) |
| R10 | Smart Servos (`SmartServos`) | Viking (`vector_interceptor`), Hellion (`napalm_wheeler`), Thor (`colossus_mech`) | Shortens the Viking's `AssaultMode` and `FighterMode` (`Stats` 2.34 and 2.333 Normal s, `liberty` AbilData:1410–1453, each −1.34 / −1.333, so **18 ticks** each instead of 42; `Mover` delays to 0, durations 1.0; `Collide` delay to 0; random delays unchanged), the Hellion↔Hellbat morphs and the Thor's mode switches (`voidmulti` UpgradeData:788–833) | M1 on the Assault Mode of plan `2026-12-08-liberator-defender-viking-landing` (not yet built); no Hellbat analogue; no Thor modes | **Deferred**, dependent WP-S (A31.7) |
| R11 | Drilling Claws (`DrillClaws`) | none (Widow Mine) | Shortens `WidowMineBurrow` and `WidowMineUnburrow` (`void` UpgradeData:452–465, `voidmulti` :86–93) | A Widow Mine analogue, which the roster lacks | **Deferred**; owner question drafted (A31.10) |

After WP1 to WP5, B-68 keeps four researches: Smart Servos (until WP-S), Drilling Claws (Q-draft), Tunneling Claws and
Neural Parasite (their abilities' own plans).

### A31.3 Diagnosis on `main` `0fc96ef8`

- **The unlock already exists.** `UpgradeEffect::UnlockAbility { target_slug, ability_slug }` and
  `SimWorld::is_ability_unlocked` (`world/upgrade_stats.rs`) refuse an ability that some upgrade unlocks until the owner
  has it; the card already publishes the lock (`AbilityLockView`, `player_view.rs`). Psionic Storm and Charge use it.
  R2 to R6 need only an ability on their archetype and an `UnlockAbility` row; the mechanics below are what those
  abilities need to behave as 5.0.14's do.
- **Mode channels** (`world/abilities.rs` `mode_channel_ticks`) read `UnitModeSpec::cast_ticks`,
  `leave_cast_ticks` and the two random maxima straight from the catalog; no upgrade can change them (R1, R10, R11).
- **Cloak.** `AbilityEffectSpec::CloakToggle { energy_cost_per_second, is_burrow }` flips `Entity::is_cloaked`, but
  its `energy_cost_per_second` is read nowhere, it charges its `energy_cost` in both directions, and no shipped unit
  carries it. A mode, by contrast, already drains `UnitModeSpec::energy_cost_per_second` (per 25 ticks) in
  `world/upkeep.rs` and leaves itself when the energy runs out, and `is_cloaked` on a mode already conceals the unit
  through the vision and detection rules of plan `2026-11-23-vision-and-detection`. What a mode switch does that 5.0.14's
  cloak does not: a non-queued switch replaces the unit's orders (`replace_orders_after_mode_switch`, correct for
  morphs, not for a `Transient` ability), stops the unit (`velocity = 0`), and pays the ability's cost on leaving too.
- **Blink.** `AbilityEffectSpec::BlinkTeleport { max_range, cooldown_ticks }` refuses a point farther than
  `max_range` and an invalid point (`validate_displacement_destination_prevalidated`), and runs nothing after the
  teleport. 5.0.14 accepts any point (order range 500) and places the caster within 8 of itself.
- **Statuses** (`StatusSpec`, `effects/modifiers.rs`) combine `move_speed_factor` by product but validation bounds it
  to `0..=1` (`catalog/spells/flatten.rs`), and no status flag suppresses attacks alone (`stun` suppresses everything).
- **An `Effect` ability** must target a point or a unit (`CatalogError::EffectAbilityNeedsTarget`,
  `catalog/spells.rs`); an `InstantSelf` ability cannot run an effect tree on its caster.
- **Hashed state.** The entity's mode, cloak flag, energy, statuses, cooldowns (`[u16; 4]`) and ability uses are all
  hashed already. None of the rules below adds a field (D-31-8).
- **No world researches any of the eleven.** The matrix researches only `psionic_storm`, `chitinous_plating`,
  `ground_weapons_1`, `missile_attacks_1`, `combat_shield` and `overclock_stim`; the goldens only `overclock_stim`; no
  scenario or AI researches anything. Every new ability is locked in every shipped world.

### A31.4 Decisions

- **D-31-1. M1, a research changes a mode's channel.** A new effect `UpgradeEffect::ModifyModeTiming { target_slug,
  mode_name, cast_ticks_delta: i32, leave_cast_ticks_delta: i32, cast_random_delay_max_delta: SimScalar,
  leave_random_delay_max_delta: SimScalar }` (the deltas default to 0). Like `WeaponHitEffect` it adds no per-player
  state: the upgrade catalog indexes these effects by (archetype slug, mode name) in catalog order at load, and
  `mode_channel_ticks` sums the deltas of the owner's completed upgrades when a channel starts. Load validation
  (typed errors naming the upgrade) requires the archetype and mode to exist and every adjusted value to stay
  non-negative with all of the target's upgrades applied. 5.0.14 subtracts Normal seconds from each section; the delta
  is authored in ticks as base rounded minus adjusted rounded (R1: 33 − 21 = −12; the random maximum is exact), and the
  comment carries both seconds values. The random draw happens whenever the adjusted maximum is above 0, as today, so
  the stream of draws does not change with the research.
- **D-31-2. M2, a transient cloak is a mode.** A cloak toggle is authored as a `ToggleMode` ability whose
  `SwitchMode` enters a mode with `is_cloaked: true`, `cast_ticks` and `leave_cast_ticks` 0, and the drain as
  `energy_cost_per_second` (R2, R3: 0.082684 × 25 = 2.0671). A new `AbilitySpec::transient: bool` (5.0.14 `Flags
  Transient`, default false) makes the switch leave the unit's orders, velocity and funnel waypoints alone, and pays
  the ability's `energy_cost` on entering only (the game's `Off` command is free). Validation allows `transient` only
  on a `ToggleMode` ability whose mode keeps the default stance: no weapon override, not immobile, not unpushable, not
  burrowed, no collision class, channels 0, orders equal to the default stance's. Why a mode rather than
  `CloakToggle`: the drain, the leave on exhaustion, concealment, the snapshot's stance and the card's two commands
  already exist for modes; a unit cannot be in two modes at once, and no 5.0.14 unit with a cloak toggle (Ghost,
  Banshee) has a morph. `CloakToggle { is_burrow: false }` keeps its current meaning and gets a register row for its
  unread drain (B-316 below); it is not removed here. The queued-toggle defect B-95 applies to these modes as it does
  to every toggle; plan `2026-12-08-liberator-defender-viking-landing` WP1's directional switch closes it for all.
  The mode's exhaustion rule is today's (energy below one tick's drain: energy 0 and the mode left), which matches
  `hasEnergy` to within one tick (minor detail, charter §8).
- **D-31-3. M3, a teleport places within its range and may run an effect.** `BlinkTeleport` gains `placement_range:
  SimScalar` (`PlacementRange`) and `after_effect: Option<String>` (`TeleportEffect`, an `ability_effects.ron` key run
  with the caster as target after the move). The order is accepted at any distance. The destination is the target
  point if it is within `max_range` of the caster and valid for the caster's body; otherwise the valid point within
  `placement_range` of the caster nearest to the target point, found by the existing displacement placement search;
  no valid point refuses the cast before payment. The sourced fields (range 8, placement 8 around the caster) give
  this; that an out-of-range click blinks 8 toward it rather than failing is the reading of `PlacementAround
  CasterUnit`, and a deviation would only allow more (charter §8), so it is recorded, not asked. `TestCliff` is not
  modelled: what it tests is not sourced (the sc2mapster page marks it unknown); B-315 records it. `ClearQueuedOrders
  0`: Blink keeps its immediate path (spellcaster plan D-7), which already leaves the orders.
- **D-31-4. M4, a status may suppress attacks only.** `StatusSpec::suppress_attack: bool`, combined by OR in
  `StatusModifiers`; while set the unit starts no weapon strike (the gate in `combat_resolution.rs` that
  `is_action_locked` already guards), and still moves, acquires and casts (5.0.14 `SuppressAttack`). A strike already
  released lands. Movement and locomotion code is not touched.
- **D-31-5. M5, an instant ability may run an effect on its caster; a status may speed up.** An `InstantSelf`
  ability with `AbilityEffectSpec::Effect(key)` runs its tree at once with the caster as target unit and origin, and
  is not a targeted cast (no approach walk, no single caster). `move_speed_factor` may be any non-negative value; the
  product stays saturating as today. If any movement code is found to assume a factor at most 1, the WP stops (S-5):
  Horizon trials are running and movement code is not changed by this amendment.
- **D-31-6. Data only for the rest.** R1 to R6 add abilities at the end of each archetype's list (no index moves) and
  `UnlockAbility` rows; R7 deletes a row. No identity enters Rust (charter §3.3, C5): every rule reads specs. Ability
  names are 5.0.14's button names ("Cloak", "Decloak" for `leave_name`, "Blink", "Shadow Stride", "Lunge"). The four
  ability slots of `Entity::ability_cooldowns` suffice for every archetype touched (most is one); the Ghost's later
  spells will need more (risk, A31.9).
- **D-31-7. Presentation.** No new media. A cloak mode without its own atlas falls back to the unit's own clips with
  the stance looks, which is how 5.0.14 draws a cloaked unit (its own model, shimmering); the snapshot presents it as
  cloaked because the mode is not `burrowed`. Blink draws no flash (the client has no teleport effect); Lunge shows no
  status mark. Both are recorded as B-317 (presentation, below), not built. WP1 checks whether the Lurker analogue's
  burrow clip follows the shortened channel (the published channel) or the catalog's `cast_ticks`; if the latter, it
  files a presentation bug instead of fixing it.
- **D-31-8. Checksum.** No hashed field is added and the encoding (schema 80) is untouched: catalog fields are not
  hashed, and the state these rules write (mode, cloak, energy, statuses, cooldowns, position) already is. If a WP
  needs a hashed field it stops (S-4) and this amendment is amended first; the field would take schema **81**
  (provisional, the next free at merge).

### A31.5 Acceptance: principled properties (fixed before implementation)

P-1 to P-14 are tests written red first (recorded red run), in a new `crates/sim_core/tests/research_unlocks_tests.rs`
with scratch archetypes, `UpgradeDef`s and statuses, and in `#[cfg(test)]` units; no shipped slug is named. P-15 to
P-17 load the shipped catalog through its runtime path.

| # | Property |
|---|---|
| P-1 | M1: with a `ModifyModeTiming` research completed, a unit's entering channel is `cast_ticks + delta` (+ its random extra drawn from the adjusted maximum); without it, today's; the leaving channel follows its own delta; another player's unit and another archetype are unaffected. |
| P-2 | M1: two such researches on one mode add up; load rejects a delta that takes a channel or a maximum below 0, a mode or archetype that does not exist, each with a typed error naming the upgrade. |
| P-3 | M1: with an adjusted maximum above 0 the world draws exactly as many random numbers as without the research (RNG state equal after the cast). |
| P-4 | M2: a transient cloak mode, entered with energy ≥ cost, costs the cost once; leaving costs nothing; neither changes the unit's order queue, velocity, current target or Hold Position, including a non-queued command given while it walks and while it attacks. |
| P-5 | M2: while cloaked the unit's energy changes by `regen − drain` per tick (scratch values; for R2's: +0.0315 − 0.082684); on the tick the energy can no longer pay one tick's drain the mode ends with energy 0, and the unit is visible to enemies without detection from that tick. |
| P-6 | M2: an enemy without detection neither sees nor targets the cloaked unit; a detector in range does (existing vision rules, end to end). |
| P-7 | M2: load rejects `transient` on a non-toggle ability and on a toggle whose mode changes the stance (each listed field), with typed errors. |
| P-8 | M3: a point within `max_range` and valid: the caster lands on it. A point beyond: the caster lands on the valid point within `placement_range` nearest to it (on the line toward it on open ground). No valid point: refused, no cooldown or energy spent. The caster's queued orders survive. |
| P-9 | M3: `after_effect` runs once on the caster after the move, and not when the cast is refused; Fungal's `suppress_blink` still refuses. |
| P-10 | M4: a unit with a `suppress_attack` status starts no strike for exactly the status's duration, then fires on the next ready tick; it moves and acquires meanwhile; a strike released before the status lands. |
| P-11 | M5: an `InstantSelf` `Effect` ability applies its status to the caster on the command's tick without changing its orders; with a factor 2 status its achieved top speed is twice its base on open ground for the status's ticks, then base again. |
| P-12 | M5: load accepts `move_speed_factor` 2, rejects a negative one; Fungal Growth's 0.25 slow and a factor 2 status on one unit give 0.5 (product). |
| P-13 | Locks: every new ability is refused, and the card shows it locked, until its research completes; it is then usable by every unit of the type, including units created before the research. |
| P-14 | R7: the shipped catalog has no upgrade without an effect except those a morph requires (`requires_upgrades`, Warp Gate) and those this amendment defers (read from a list in the test's fixture, each with its register row), so a new inert research fails the test. |
| P-15 | Runtime catalog: each of R1 to R6 loads with the values of A31.2 (21 ticks and 2.232143; cost 25, drain 2.0671, regeneration 0.0315; 179 and 357 ticks, range and placement 8, 17.857143-tick suppression; 250 ticks, factor 2, 17.857143 ticks), each gated by its research (`runtime_catalog_tests.rs` or `catalog_reference_values_tests.rs`). |
| P-16 (measured) | Every world is byte-identical to WP0's base: the whole matrix at the four seeds of record and development seeds 1 to 16; battles 31 and 33; the showcase and showcase-effects worlds; the skirmish scenario for 6,000 ticks; both goldens and `DEFAULT_SANDBOX_CHECKSUM` on native debug and release and `wasm32-wasip1` debug and release; the movement harness families on seeds 1 to 1,000. |
| P-17 (measured) | The throughput benchmark's scenarios stay within noise of WP0's base (no scenario researches anything). |

### A31.6 Worlds predicted to move

**None.** No world researches any of R1 to R7 (A31.3), every new ability is locked without its research, R7 deletes a
research nobody completes, and no rule acts on a unit that has none of the new specs. No matrix battle, golden,
scenario, sandbox or harness world is predicted to move, so there is nothing to restate under the owner's answer to
Q0190 (a). If one moves, that is a stop (S-1), not a restatement: the first-difference trace goes in the evidence and
the cause is found before anything continues.

### A31.7 Work packages

Two packages, built one after the other by one implementation agent each (they share `units.ron`, `upgrades.ron`
and `world/abilities.rs`); each ends with `git merge origin/main` and `cargo gate package`.

**Package A.**

- **WP0 (XS; scratch only).** On `main`, record the base of P-16 and P-17 in `~/scratch/b68/base/` with release
  `matchup_trace` and `movement_harness`, one heavy job at a time and never beside a gate (charter §7). Confirm on
  Liquipedia's Infestor and Hydralisk pages (secondary) R6's and R7's 5.0.14 facts; record any disagreement with the
  data in the evidence and follow the data.
- **WP1 (S; M1, R1).** Red tests P-1 to P-3, then `ModifyModeTiming` in `sim_types/src/upgrades.rs`,
  `sim_core/src/upgrades.rs` (definition, resolution, index), `mode_channel_ticks` in `world/abilities.rs`,
  validation; then R1's row (`adaptive_talons`) with both seconds values in its comment. The burrow-clip check of
  D-31-7.
- **WP4 (S; M5, R6).** Red tests P-11, P-12, then `catalog/spells.rs` (an `InstantSelf` `Effect`),
  `catalog/spells/flatten.rs` (the factor's bound), `world/abilities.rs` and `world/casts.rs` (the caster as target,
  not a targeted cast); a `lunge` status and effect in `statuses.ron` and `ability_effects.ron`; `thorn_viper`'s
  "Lunge" and `nanomuscular_swell`'s `UnlockAbility`. The client card gets an entry for an `InstantSelf` effect
  ability only if it has none (`client/src/battle_hud/card.rs`), with its test.
- **WP5 (XS; R7).** Delete `microbial_shroud` from `upgrades.ron`, from the Infestation Pit analogue's
  `researches_upgrades` in `structures.ron` and from `catalog_reference_values_tests.rs`; P-14 with its deferred list.
  Its id (81) stays unused: the upgrade catalog rejects only duplicate ids (`UpgradeCatalog` load, `upgrades.rs`),
  and player state names completed researches by slug.

**Package B.**

- **WP2 (M; M2, R2, R3).** Red tests P-4 to P-7, then `AbilitySpec::transient` (`sim_types/src/commands.rs`), the
  transient path in `world/commands.rs` (`dispatch_cast`) and `world/abilities.rs` (no stop, cost on entering),
  validation; then the "Cloak" / "Decloak" toggle and its `cloaked` mode on `specter_android` and `cloak_gunship`, and
  the two `UnlockAbility` rows.
- **WP3 (M; M3, M4, R4, R5).** Red tests P-8 to P-10, then `BlinkTeleport`'s placement and `after_effect`
  (`sim_types/src/commands.rs`, `world/abilities.rs`), `StatusSpec::suppress_attack` (`sim_types/src/effects.rs`,
  `effects/modifiers.rs`, the strike gate in `combat_resolution.rs`), validation; then "Blink" on `warp_strider`,
  "Shadow Stride" on `shadow_visitor` with a `shadow_stride_attack_delay` status and its effect, and the two
  `UnlockAbility` rows.
- **WP6 (S; measure and records).** P-15 to P-17 against WP0's base; evidence in a new section of
  [`docs/evidence/2026-11-05-sc2-deviation-fixes.md`](../evidence/2026-11-05-sc2-deviation-fixes.md) (§22, or the next
  free: §21 belongs to Amendment 30). `DESIGN.md`: B-68 narrowed to the four deferred researches; B-69 narrowed (the
  Ghost's and Banshee's cloaks, Blink, Shadow Stride and Lunge shipped; Microbial Shroud and Neural Parasite added to
  its list of missing abilities); B-315 to B-317 filed (A31.9); the doc 08 tables for the seven researches. This
  plan: "As built" under this amendment.

**WP-S (XS; after plan `2026-12-08-liberator-defender-viking-landing` WP4 is on `main`).** Smart Servos' Viking part
is then data on M1: the Viking analogue's assault mode enters and leaves in 18 ticks instead of 42, random maxima
unchanged. If that plan's `LandingSpec` times its glide in fields of its own (`Mover` delay and duration), WP-S
extends `ModifyModeTiming` with them by a short note first. The Hellion and Thor parts stay deferred (A31.10).

### A31.8 File ownership

| WP | Files |
|---|---|
| WP1 | `crates/sim_types/src/upgrades.rs`, `crates/sim_core/src/upgrades.rs`, `crates/sim_core/src/world/abilities.rs` (`mode_channel_ticks`), `crates/sim_core/src/catalog/validation.rs`, `assets/catalog/upgrades.ron` (`adaptive_talons`), `crates/sim_core/tests/research_unlocks_tests.rs` (new) |
| WP4 | `crates/sim_core/src/catalog/spells.rs`, `crates/sim_core/src/catalog/spells/flatten.rs`, `crates/sim_core/src/world/abilities.rs`, `crates/sim_core/src/world/casts.rs`, `assets/catalog/statuses.ron`, `assets/catalog/ability_effects.ron`, `assets/catalog/units.ron` (`thorn_viper`), `assets/catalog/upgrades.ron` (`nanomuscular_swell`); `crates/client/src/battle_hud/card.rs` only if needed |
| WP5 | `assets/catalog/upgrades.ron`, `assets/catalog/structures.ron` (one list), `crates/sim_core/tests/catalog_reference_values_tests.rs` |
| WP2 | `crates/sim_types/src/commands.rs` (`AbilitySpec`), `crates/sim_core/src/world/commands.rs`, `crates/sim_core/src/world/abilities.rs`, `crates/sim_core/src/catalog/validation.rs`, `assets/catalog/units.ron` (`specter_android`, `cloak_gunship`), `assets/catalog/upgrades.ron` |
| WP3 | `crates/sim_types/src/commands.rs` (`BlinkTeleport`), `crates/sim_types/src/effects.rs`, `crates/sim_core/src/effects/modifiers.rs`, `crates/sim_core/src/combat_resolution.rs` (the strike gate only), `crates/sim_core/src/world/abilities.rs`, `crates/sim_core/src/catalog/validation.rs`, `assets/catalog/{units,upgrades,statuses,ability_effects}.ron` |
| WP6 | `docs/evidence/2026-11-05-sc2-deviation-fixes.md`, `DESIGN.md` (B-68, B-69, new rows), `docs/08-sc2-structures-tech-tree-and-upgrades.md`, this plan |
| Not touched | `crates/sim_core/src/movement/**` and `steering.rs` (Horizon trials), the checksum encoding and both golden fixtures, `asset_baker`, every media file |

Plan `2026-12-08-liberator-defender-viking-landing` (Proposed) also edits mode switching in `world/commands.rs` and
`world/abilities.rs`. Whichever lands second merges onto the other: if its WP1 is first, WP2's transient flag rides on
its `UnitOrder::SwitchMode`; if WP2 is first, its WP1 keeps the transient path.

### A31.9 Stop rules (fixed in advance)

| # | Condition | Action |
|---|---|---|
| S-1 | Any world of P-16 differs | Stop. Report the first differing tick and entity with a trace; nothing is restated. |
| S-2 | A new ability is usable before its research (P-13 red after the data) | Stop. The data or the lock is wrong. |
| S-3 | A transient switch changes an order, a target or a velocity (P-4) | Stop. Report the path; do not special-case a unit. |
| S-4 | A rule needs a hashed field or a schema bump | Stop. Amend this plan first (D-31-8; schema 81 provisional). |
| S-5 | A speed factor above 1 needs a change in movement or steering code | Stop. Report; WP4's status part waits for the Horizon trials. |
| S-6 | A 5.0.14 value of A31.2 disagrees with the data on a re-read | Stop. Correct this table first. |
| S-7 | Anyone runs a held-out set (HZ-A, HZ-H, HZ-B2, HZ-C2, HC, HF, HE, seeds 500,001 to 500,016) | Forbidden. Measurement uses the seeds of record, development seeds 1 to 16 and harness seeds 1 to 1,000. |

**New register rows** (numbers from B-315, or the next free at merge; filed by WP6):

- **B-315** (unsourced): Blink and Shadow Stride ignore their teleport's `TeleportFlags TestCliff` (`liberty`
  EffectData:2355, `voidmulti` :1482); what the flag tests is not sourced. Research item.
- **B-316**: `AbilityEffectSpec::CloakToggle::energy_cost_per_second` is read nowhere, and a `CloakToggle` charges its
  energy cost on both switches; no shipped unit carries a non-burrow `CloakToggle` (cloaks are modes, D-31-2).
- **B-317** (presentation): a Blink or Shadow Stride draws no teleport effect and Lunge no status mark.

**Risk.** `Entity::ability_cooldowns` and `ability_uses` hold four slots. The Ghost analogue's later Snipe, EMP and
Nuke plus its cloak toggle reach four; any more needs the arrays widened (hashed, a schema bump) in that plan.

### A31.10 Scope of the neighbouring WP18 rows, and what is deferred (Q0002)

- **B-38** (burrowed Roach regeneration, Tunneling Claws) and **R9**: deferred to a Zerg burrow plan. 5.0.14's Roach
  burrows behind the Burrow research (`BurrowRoachDown` `Requirements="UseBurrow"`, `liberty` AbilData:2688–2710), and
  the catalog has neither that research nor any Zerg burrow but the Lurker's; Tunneling Claws only extends it. It is a new subsystem (burrow for many units, burrowed movement and
  collision, the burrowed regeneration of plan `2026-11-23-regeneration` §14 F-1), not an upgrade effect.
  **Taken up and built by plan [`2026-12-08-zerg-burrow`](2026-12-08-zerg-burrow.md)** (B-38 and R9: the Burrow
  research, nine burrows, Tunneling Claws as `ModifyModeMotion`; branch `burrow-build`).
- **B-69** (missing abilities): narrowed by WP2 to WP4 (Ghost and Banshee cloaks, Blink, Shadow Stride, Lunge).
  **R8** Neural Parasite and the Microbial Shroud ability stay in it: each is a spell of its own (a channelled control
  transfer; a persistent cloud that halves air damage below it), for its own plan. Permanent cloak (Dark Templar,
  Observer) stays in it too: it is not behind a research.
  *Built (2026-12-10):* plan [`2026-12-08-control-spells`](2026-12-08-control-spells.md) ships Neural Parasite with
  R8's research as its `UnlockAbility` row (WP3) and Microbial Shroud with no research (WP4), their looks and card
  (WP5); B-69 is narrowed to the permanent cloak and the Thor's modes.
- **B-70** (Graviton Beam): out of scope; no research is involved. *Fixed (2026-12-10)* by plan
  [`2026-12-08-control-spells`](2026-12-08-control-spells.md) WP1, WP2 and WP5.
- **B-97** (the Lurker's burrow cannot be cancelled): out of scope. Cancelling a channel is a new command (an order
  tag and probably a hashed field) that WP1's timing does not need; it belongs with B-95 and B-96 to the mode-switch
  work of plan `2026-12-08-liberator-defender-viking-landing` or its successor.
- **R10** Smart Servos: the Viking part is WP-S, after that plan's Assault Mode. The Hellion↔Hellbat morph needs a
  Hellbat analogue the roster lacks, and the Thor's modes are a B-69 ability; both parts stay in B-68 and in the
  draft question below.
- **R11** Drilling Claws: no Widow Mine analogue. Draft question below.
  *Resolved (2026-12-09, Q0194 (a)):* the research row left `upgrades.ron` and the Machining Plant analogue's
  research list (branch `drilling-claws`); the way back is (b), a Widow Mine analogue under a roster plan.
- **Not reopened:** research costs and times (catalog time audit), Advanced Ballistics (B-311 of the Liberator plan,
  which renumbers at merge), Warp Gate Technology (a morph requirement since plan
  `2026-12-02-morphs-larva-warpin-power` WP6).

**Draft owner question (proposed Q0194, for the orchestrator to file).** *Researches whose units are not in the
roster.* Drilling Claws (Widow Mine) and two of Smart Servos' three parts (Hellbat, Thor modes) can never act,
because their units or abilities do not exist. Options: (a) delete Drilling Claws until a Widow Mine analogue exists,
and keep Smart Servos for its Viking part; (b) add a Widow Mine analogue (and later a Hellbat) under a roster plan,
with media; (c) no change: the researches stay listed in B-68. **Default until answered: (c)**; nothing in this
amendment depends on the answer. Recommendation: (a), since a research that can never act is a placeholder, with (b)
recorded as the route back.

### A31.11 As built (2026-12-08)

Evidence: [`2026-11-05-sc2-deviation-fixes.md`](../evidence/2026-11-05-sc2-deviation-fixes.md) §22. Branch `b68-build`
on `main` `b2cb9a40` (checksum schema 80, unchanged: no hashed field was added and S-4 did not fire). Both packages
were built by one agent in one branch, in the plan's order; WP2 to WP5 share one commit because their edits share
`units.ron`, `upgrades.ron` and `world/abilities.rs`.

- **WP0.** The base of P-16 was recorded with `main`'s release `matchup_trace`, `route_trace` and `movement_harness`
  (`~/scratch/b68-build/world-base/`). Liquipedia refused the fetch (HTTP 429); R6 and R7 were confirmed on the
  local wiki mirror instead (`Infestor__Development`: Microbial Shroud "no longer required an upgrade" from patch
  4.12; `Hydralisk__StarCraft_II_`: Lunge and Nanomuscular Swell). Nothing disagreed with the data, and a re-read of
  the data for R1, R5 and R6 matched A31.2 (S-6 did not fire).
- **WP1** (`780394d4`): D-31-1 as written, with one change of mechanism, recorded here: the random extra is drawn
  over the mode's *authored* range and scaled to the researched maximum (exact integer arithmetic), not drawn over
  the researched range. `rand`'s `gen_range` rejects a range-dependent number of words, so drawing over a shortened
  range changes how many words the generator consumes: P-3 failed that way (16 words against 4 on seed 2). With the
  scale the stream is identical with and without the research, and without research the scale is 1, so every
  unresearched channel is bit-identical to `main`'s. The validation lives in `catalog.rs`
  (`validate_mode_timings`), beside the other upgrade-effect checks, rather than in `catalog/validation.rs`. The
  burrow-clip check of D-31-7: the clip follows the catalog's `cast_ticks` (`ModeTransitionView::nominal_ticks`), not
  the researched channel; filed as **B-320** (presentation), not fixed.
- **WP4**: D-31-5 as written. `AbilitySpec::is_targeted_cast` (new, in `sim_types`) reads the target kind, so an
  `InstantSelf` effect tree is cast at once on its caster; every reader of the old effect-only test now reads it.
  A factor above 1 needed no movement change (S-5 did not fire). The client had no entry for an instant effect
  ability: `CastTarget::Instant` and `CardAction::CastNow` submit it at once (`card.rs`, `actions.rs`), and the
  view's cast readiness (`cast_states`) now covers every cast the card offers (`AbilitySpec::is_cast_command`).
- **WP5**: as written. P-14's list of inert researches also names Advanced Ballistics, which this amendment does
  not reopen (plan `2026-12-08-liberator-defender-viking-landing` F-1; no register row on `main` yet).
- **WP2**: D-31-2 as written. The transient check runs on the resolved archetype
  (`catalog/validation.rs` `transient_abilities`, called as each archetype registers), so "orders equal to the
  default stance's" compares with the derived default; it also refuses a `mover_type_override`, which changes the
  stance as the listed fields do.
- **WP3**: D-31-3 and D-31-4 as written. A `BlinkTeleport` with `placement_range` 0 keeps the old rule (refused out
  of `max_range` or where the body does not fit), so the scratch teleports of older tests are unchanged. The
  placement search is the ring search of `first_valid_placement` (eight directions, every half world unit) around
  the aim drawn back to the placement disc, keeping points within `placement_range` of the caster and testing the
  whole destination rule (terrain and bodies). A suppressed weapon steps without a target, so its cooldown runs; a
  swing already winding up goes on. The client offers a teleport as a point cast (`cast_of_ability`), since a
  shipped ability the card could not command would be a button that does nothing.
- **WP6**: P-15 in `runtime_catalog_tests.rs`. DESIGN.md: B-68 narrowed to Drilling Claws, Smart Servos, Tunneling
  Claws and Neural Parasite; B-69 narrowed; B-315 to B-317 and B-320 filed (B-318 and B-319 were taken on `main` meanwhile). Doc 08's rows of the seven researches.
- **Tests adjusted** (shipped data changed, not their rules): the shipped status count (8 → 10) and the effect
  ability test's stripped abilities (`catalog/spells/tests.rs`), the hangar test's choice of air units
  (`hangar_validation.rs`: a mode that keeps the default stance is allowed), `stance_orders_tests.rs` (units whose
  modes are transient switches are left to `research_unlocks_tests.rs`), `hangar_tests.rs` (a unit whose only modes are
  transient cloaks is still a plain unit), the matchup fixture's mode picker (`sim_fixtures`, transient switches left
  aside), `turret_tracking_tests.rs` (its two worlds move to the heap: the larger upgrade catalog pushed a stack array
  past clippy's `large_stack_arrays`), and two runtime-catalog tests (the count of speed factors; the edited
  stance-orders copy drops `transient` and researches a locked switch).
- **Observation, out of scope:** a scenario's `EnterModes` gives every unit its first `ToggleMode` ability, so a
  future scenario with a Ghost or Banshee analogue would queue a (locked) cloak. No shipped scenario has one.

## Amendment 32 (short note, charter §6, 2026-12-19): B-317, the teleport and Lunge looks

B-317 (`DESIGN.md` §4, filed by Amendment 31 WP6 under D-31-7) says a Blink or Shadow Stride draws no teleport effect
and Lunge shows no status mark. This short note (a presentation-only change: no battle outcome, golden replay or
checksum moves) states what changes, why and how it is tested. Built on `main` `732139d9`.

**What changes.**

- **N-32-1. A teleport event, presentation output only.** Every relocation by a teleport publishes one
  `CombatEventVisual::Teleport` in `RenderSnapshot::combat_events` on the tick it ran: a committed `BlinkTeleport`
  cast (Blink, Shadow Stride; `world/abilities.rs`) and a `Teleport` effect node (`effects/teleport.rs`, the
  Hyperjump), both through `Entity::teleport_to`. It carries `from` and `to` (`[x, y, terrain altitude]`, world
  units), the unit's drawn bubble `radius`, its `entity` id, its `owner`, its `concealment` when it moved, and the
  caster type and ability (`AbilitySource`). It is pushed into `SimWorld::pending_events` like a shatter or a splash
  and leaves with the next snapshot. Not hashed: no checksum field, no schema change (stays where `main` is), and
  no float enters simulation state (the `f32` values are written from `SimVec2` on the way out only, C7). A teleport
  that finds no place (refused cast, failed node) moves nothing and publishes nothing.
- **N-32-2. The looks, composed from the vocabulary.** `assets/catalog/effects.ron` gains a new event kind
  `Teleport` (binds `UnitRadius` and `UnitHeight`, as a death does), two effects composed only from existing
  textures, ramps, curves and emitters (no new media, charter §1.2): `teleport_depart`, a cold flash and sparks
  where the unit stood, and `teleport_arrive`, the same flash, a ground ring and sparks where it lands; and
  `defaults.teleport: (depart: ..., arrive: ...)`, which every teleport uses. The client lays `depart` at `from` and
  `arrive` at `to` on the frame the presentation reaches the tick. Fog: `BattleFog::reveals` delivers a teleport
  when either end may be shown; each half is laid only where the viewer is shown it (`BattleFog::shows`), and
  nothing is laid for an enemy unit that was concealed and that the viewer does not detect (`BattleFog::detects`), so
  an undetected Dark Templar analogue's Shadow Stride gives nothing away.
- **N-32-3. The `lunge` look.** `defaults.status_by_name` gains `"lunge": "lunge_surge"`, a `Status` effect
  composed from the vocabulary (a held shell rim on the bubble and the existing `charge_dust` laid while it moves),
  held while the simulation publishes the status (plan `2026-11-17-effect-snapshot-identity` D-5). `statuses.ron`
  is unchanged except its comment.
- **N-32-4. Data-driven.** No unit, ability or status name enters production Rust (charter §3.3, C5): the event is
  raised by the effect kind, the looks are chosen by `effects.ron`, the Lunge look by the status's catalog name in
  data. A unit's own block cannot name its own teleport look yet; that is deferred (out of scope) until a unit needs
  one.

**Why.** 5.0.14 draws both teleports (the Stalker's Blink and the Dark Templar's Shadow Stride have warp-out and
warp-in models) and marks a Lunging Hydralisk; B-317 recorded their absence as a presentation bug.

**How it is tested.**

- `sim_types`: a `Teleport` event round-trips through serde, and its `owner`, `source` and `anchor` (the arrival).
- `sim_core` tests: a committed Blink publishes exactly one `Teleport` with its `from`, `to`, radius, owner and
  source, publishing it changes no checksum, and it leaves with the snapshot that published it; a refused Blink
  publishes none (`spells_and_abilities_tests.rs`); a `Teleport` node's jump publishes one, and a jump that lands
  nowhere none (`hellbat_archon_battlecruiser_tests.rs`).
- `client` unit tests (`effects/teleport.rs`): the shipped vocabulary resolves `defaults.teleport` to `Teleport`
  effects; a teleport event lays depart at `from` and arrive at `to`, bound to the unit's radius; through a real
  `BattleFog`, an end the viewer is not shown is not laid, an undetected concealed enemy's teleport lays nothing, the
  viewer's own is laid whole; `effect_catalog_tests.rs`: the shipped `lunge` status resolves to its named look.
- `client` GPU test (lavapipe): `shipped_weapon_looks_can_be_seen` measures `teleport_depart` and
  `teleport_arrive` with the other shipped spawned looks.

**Out of scope.** Per-unit or per-ability teleport looks; a Lunge dash animation (the status is a speed buff and is
drawn as one). No question is raised: no new media is needed.
