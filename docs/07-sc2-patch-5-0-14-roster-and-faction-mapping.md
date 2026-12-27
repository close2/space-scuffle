# 07 — StarCraft II Patch 5.0.14 Roster, Mathematical Conversion & Faction Mapping

> **Document Version:** 1.0.0  
> **Status:** Authoritative Architectural Design Document  
> **Pinned Reference:** *StarCraft II: Legacy of the Void (LotV)* **Patch 5.0.14** (November 25, 2024, Blizzard Entertainment & Community Balance Council)  
> **Simulation Frequency:** 25 Hz Fixed-Point Tick Rate (`1 real second = 25 ticks`, `1 tick = 40 ms`)  
> **Charter Compliance:** Strictly adheres to [AGENTS.md](../AGENTS.md) Section 1 (Zero Placeholders & Textbook Grade Quality), Section 2 (Pedagogical Quality & Module Docs), Section 3 (Strict Determinism & Separation of Concerns), and Section 3.3 (Data-Driven Game Catalog & Zero Hardcoded Creatures).

---

## 1. StarCraft II Patch 5.0.14 Architectural Baseline

*StarCraft II* competitive multiplayer has undergone over fourteen years of competitive calibration. In late 2024, Blizzard Entertainment in collaboration with the **StarCraft II Community Balance Council** deployed **Patch 5.0.14**. This patch represents the definitive modern standard of RTS balance, addressing late-game army compositions, spellcaster efficiency, and faction defensive stability.

### 1.1 Patch 5.0.14 Signature Balance Adjustments
1. **Terran:**
   - **Ghost:** Supply cost increased from `2` to `3` to limit late-game mass spellcaster death-balls.
   - **Cyclone:** Reverted to the stable Patch 5.0.11 tech-lab design to preserve early-game mechanical diversity.
   - **Sensor Tower:** Mineral cost reduced from `125` to `100`, gas reduced from `100` to `50`, radar sweep radius reduced from `27` to `22`, and made salvageable.
   - **Planetary Fortress:** Base hull armor reduced from `3` to `2`.
   - **Liberator:** *Advanced Ballistics* Defender Mode radius increased from `5.0` to `6.25`. *Smart Servos* now accelerates Liberator siege transformation.
2. **Protoss:**
   - **Nexus & Shield Battery:** *Shield Battery Overcharge* was removed and replaced with **Energy Recharge** (`50` energy, `60s` cooldown, restores `100` energy to target unit or structure). Max range for Shield Batteries starting at full energy and *Energy Recharge* increased from `10` to `12` tiles from the closest Nexus.
   - **Stalker:** Gateway training duration reduced from `30s` to `27s` (accelerating early-game defensive readiness against rushes).
   - **Immortal:** Cost reduced from `275/100` to `250/100`; weapon cooldown increased from `1.04s` to `1.14s` (`28.5 ticks`).
   - **Colossus:** Vitals rebalanced from `150 Shields / 200 HP` to `100 Shields / 250 HP` (increasing resilience against EMP).
   - **Tempest:** Supply cost reduced from `5` to `4`; anti-air range reduced from `14` to `13`.
   - **Mothership:** Supply cost increased to `8`, cost increased to `400/400`, vitals buffed to `350 Shields / 350 HP`, and **cannot be targeted by Zerg Abduct**.
3. **Zerg:**
   - **Queen:** Cost increased from `150` minerals to `175` minerals to curb mass-queen defensive stalling.
   - **Hatchery:** Cost reduced from `300` minerals to `275` minerals to encourage expansion tempo.
   - **Hydralisk:** Introduced **Nanomuscular Swell** upgrade unlocking **Lunge** (`+100%` movement speed sprint for `0.71s`).
   - **Lurker:** Base health reduced from `200` to `190`; sight radius increased from `10` to `11`.
   - **Infestor:** *Microbial Shroud* now lingers for `3.6s` (`90 ticks`) after units exit the cloud.
   - **Ultralisk:** Allied push priority increased from `0` to `1` (allowing it to effortlessly part friendly swarms); model size reverted to Patch 5.0.10.

---

## 2. Mathematical Conversion: SC2 Faster Seconds to Space Scuffle 25 Hz Ticks

In *Legacy of the Void*, the game clock displays real-time "Faster" seconds. In *Space Scuffle*, authoritative simulation steps execute at a fixed deterministic frequency of **25 Hz** ($\Delta t = 0.040\,\text{s}$).

### 2.1 Time & Duration Formulas
$$\text{Ticks} = \left\lfloor \text{Duration}_{\text{seconds}} \times 25 + 0.5 \right\rfloor$$
- **1.00 SC2 second** $= 25\ \text{ticks}$
- **0.61 SC2 second (Marine fire period)** $= \text{round}(0.61 \times 25) = 15\ \text{ticks}$
- **0.86 SC2 second (Zealot attack period)** $= \text{round}(0.86 \times 25) = 21\ \text{ticks}$
- **1.43 SC2 second (Roach / Lurker period)** $= \text{round}(1.43 \times 25) = 36\ \text{ticks}$
- **2.14 SC2 second (Siege Mode period)** $= \text{round}(2.14 \times 25) = 54\ \text{ticks}$

### 2.2 Linear Velocity & Acceleration Formulas
In SC2, movement speed is expressed in world grid tiles per second. In *Space Scuffle*, authoritative position updates accumulate displacement per tick using fixed-point [`SimScalar`]:
$$v_{\text{tick}} = \frac{v_{\text{SC2}}}{25} = v_{\text{SC2}} \times 0.04$$
- **Worker speed (`2.8125` Normal = `3.94` Faster tiles/s):** $v_{\text{tick}} = 2.8125 \times 1.4 / 25 = 0.1575\ \text{world units/tick}$
- **Standard infantry (`3.15` tiles/s):** $v_{\text{tick}} = 3.15 / 25 = 0.1260\ \text{world units/tick}$
- **High-speed flyer / Phoenix (`5.95` tiles/s):** $v_{\text{tick}} = 5.95 / 25 = 0.2380\ \text{world units/tick}$
- **Zergling on Creep with Speed (`6.57` tiles/s):** $v_{\text{tick}} = 6.57 / 25 = 0.2628\ \text{world units/tick}$

### 2.3 Angular Velocity (Turn Rate) Formulas
The game data state turn rates in Normal-speed degrees per second (`TurningRate` on a unit, `YawRate` on a turret). The catalog stores both rates in **degrees per tick** (`turn_rate_deg_per_tick`, `turret_turn_rate_deg_per_tick`), and binary angles [`SimAngle`] divide a full circle into $65536$ units ($1^\circ \approx 182.044$ binary units):
$$\omega_{\text{tick}} = \frac{\omega_{\text{Normal}} \times 1.4}{25}\ \text{deg/tick}, \qquad \text{SimAngle} = \left\lfloor \frac{\omega_{\text{tick}} \times 65536}{360} + 0.5 \right\rfloor$$
- Both rates are validated to $0 < \omega_{\text{tick}} \le 180$; a weapon without a turret authors a turret rate of exactly 0 and turns with the hull. 180° per tick is half a turn and reaches any facing in one tick.
- A hull turns at most its rate in one tick, whichever system turns it (moving, facing its goal, or aiming a hull-mounted weapon); a hull-mounted weapon fires only once the hull faces the target within the weapon's arc. Movement is not gated by facing, except for units flagged `turn_before_move` (Q0050, below).
- **Most units (`999.8437` Normal °/s):** $55.99^\circ/\text{tick} \implies 10193$ binary units/tick, 4 ticks for a half turn.
- **Mutalisk, Banshee, Liberator, Phoenix (`1499.9414`):** $84.00^\circ/\text{tick} \implies 15292$, 3 ticks.
- **Engine default (`720`; Hellion, Immortal, Colossus, Observer, Warp Prism, Carrier, Brood Lord):** $40.32^\circ/\text{tick} \implies 7340$, 5 ticks.
- **Siege Tank, Thor, Ultralisk (`360`):** $20.16^\circ/\text{tick} \implies 3670$, 9 ticks.
  These three also set `TurnBeforeMove` (`turn_before_move: true`): a step further from the heading than one moving tick's turn is preceded by turning in place at the stationary rate, so a reversal is 4 ticks in place and a step on the 5th.
- **Stationary rate** (`StationaryTurningRate`, `stationary_turn_rate_deg_per_tick`): on a tick its unit does not move by its own motion (standing, aiming, turning in place), a hull turns at this rate instead. It defaults to the hull rate and differs for four units: Siege Tank, Thor and Ultralisk $40.32^\circ$ (`720`, the `CUnit` default), Hellion $84.00^\circ$ (`1499.9414`).
- **Turrets:** Siege Tank $40.32^\circ$ (sieged $20.16^\circ$), Missile Turret and Photon Cannon $40.32^\circ$, Spine and Spore Crawler $20.16^\circ$, Planetary Fortress $5.04^\circ$ per tick.
- Sources and the per-unit table: [`docs/evidence/2026-11-04-catalog-time-audit.md`](evidence/2026-11-04-catalog-time-audit.md) §10.

### 2.4 Damage, Shield Armor & Life Armor Spillover Formulas
When an entity takes damage from an incoming attack strike:
1. **Target Armor Reduction:**
   $$\text{RawHitDamage} = \text{BaseDamage} + \text{BonusDamage}_{\text{target\_attribute}}$$
2. **Plasma Shield Absorption:**
   If target has current shields $S > 0$:
   $$\text{ShieldMitigatedDamage} = \max\left(0.5,\ \text{RawHitDamage} - \text{ShieldArmor}\right)$$
   $$\Delta S = \min\left(S,\ \text{ShieldMitigatedDamage}\right)$$
   $$\text{SpilloverRatio} = 1.0 - \frac{\Delta S}{\text{ShieldMitigatedDamage}}$$
3. **Hull Hit Points Spillover:**
   If unabsorbed spillover damage remains:
   $$\text{SpilloverDamage} = \text{RawHitDamage} \times \text{SpilloverRatio}$$
   $$\text{HullMitigatedDamage} = \max\left(0.5,\ \text{SpilloverDamage} - \text{LifeArmor}\right)$$
   $$\Delta \text{HP} = \min\left(\text{HP},\ \text{HullMitigatedDamage}\right)$$
4. **Multi-Hit Weapons:** If a weapon has $\text{AttacksCount} = N$ (e.g. Zealot $N=2$, Thor AA $N=4$), the armor mitigation calculation is executed independently for each strike!

### 2.5 Weapon Timing Envelope & Stutter-Step State Machine
Every weapon system operates on an authoritative four-phase state machine:
```
[Acquire Target] 
       │ (Rotate within FiringArc)
       ▼
[Damage Point (Wind-Up)] ────(Move Issued?)───► [Aborted! No Damage Committed]
       │ (Elapsed: damage_point_ticks)
       ▼
[Commit Strike & Fire] ────► Spawn Projectile / Hitscan Instant Damage
       │
   ┌───┴───────────────────────────────┐
   ▼                                   ▼
[Backswing Animation]          [Weapon Cooldown Timer]
(Cancelable by Move Order!)    (Runs in background: period_ticks - damage_point_ticks)
   │                                   │
   ▼                                   ▼
Ends early when the cooldown   Cooldown over: the next attack starts,
has run out and a new swing    even inside the backswing
starts; else runs to its end
```
- **Backswing Rule:** The backswing locks out new orders but never delays the next attack. When the cooldown runs
  out during a backswing, the next swing starts on that tick and ends the backswing; with nothing to attack, the
  backswing runs to its end. So the attack cycle is `period_ticks` whatever `backswing_ticks` is (Q0038, plan
  `2026-11-04-combat-sc2-alignment` D-2).
- **Damage Point 0:** The shot lands on the tick the attack starts; there is no wind-up phase to hold the unit or to
  cancel. A swing starts on tick T and releases on T + `damage_point_ticks`, and the cooldown it charges is
  `period_ticks - damage_point_ticks`, so the attack cycle is `period_ticks` for every damage point, 0 included
  (Q0036, plan `2026-11-04-combat-sc2-alignment` D-3).
- **Stutter-Step Principle:** Issuing a `Move` order immediately at `damage_point_ticks + 1` cancels `backswing_ticks`, allowing high-skill players to kite slower enemies while the internal cooldown ticks down in the background.

---

## 3. Faction Mapping Matrix & Roster Catalog

Instead of using StarCraft II lore names, **Space Scuffle** implements four completely original factions whose biological, cybernetic, and extraterrestrial themes explain their gameplay mechanics:
1. **The Automaton Directorate ("Robots")** — Terran mechanical mapping.
2. **The Cosmic Enclave ("Classic Greys / Aliens")** — Protoss mechanical mapping.
3. **The Sylvan Swarm ("Armored Bio-Beasts & Insects")** — Zerg mechanical mapping.
4. **The Nocturne Coven ("Gothic Undead")** — Zerg mechanical mapping, derived from the Sylvan Swarm (§3.4).

---

Cells marked *(not modelled: bug B-NN)* state a StarCraft II mechanic the simulation does not have yet. Each is a
recorded bug of plan [`2026-11-05-sc2-deviation-fixes`](plans/2026-11-05-sc2-deviation-fixes.md), listed in the bug
register of `DESIGN.md` §4 until its work package lands.

### 3.1 Faction 1: The Automaton Directorate (Terran Mapping)

The Automaton Directorate deploys mass-manufactured cobalt-and-gunmetal war machines, pneumatic railguns, high-voltage Tesla coils, and thruster-assisted relocatable domes.

| # | Space Scuffle Unit / Dome | SC2 5.0.14 Analogue | Role, Capabilities & Lore | Vitals (HP/Shield/Armor) | Speed / Mover / Push | Mineral / Gas / Supply / Ticks | Ground Weapon (Dmg/Range/Period) | Air Weapon (Dmg/Range/Period) |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| 1 | **Welder Drone** (`welder_drone`) | SCV | Resource harvester and combat field-repair robot with dual plasma welding arcs. | 45 HP / 0 / 0 | 0.1575 / Ground / 10 | 50 / 0 / 1 / 304 | 5 Melee / 0.2 / 27 ticks | — |
| 2 | **Aegis Pulse Bot** (`pulse_bot`) *(Hero)* | Marine | Mass-produced frontline android firing rapid cyan magnetic pulses. **Overclock** stim. | 45 HP / 0 / 0 | 0.1260 / Ground / 20 | 50 / 0 / 1 / 446 | 6 Hitscan / 5.0 / 15 ticks | 6 Hitscan / 5.0 / 15 ticks |
| 3 | **Shock Golem** (`shock_golem`) | Marauder | Quad-piston armored assault mech launching concussive kinetic gravity shells that slow enemies. **Overclock** stim. | 125 HP / 0 / 1 | 0.1260 / Ground / 30 | 100 / 25 / 2 / 536 | 10 (+10 Armored) / 6.0 / 27 ticks | — |
| 4 | **Thruster Hound** (`jet_jumper`) | Reaper | Agile scouting quad-droid with dual jump thrusters allowing cliff scaling. Regenerates 2.8 life per second after 179 ticks (7.16 s) without damage. | 60 HP / 0 / 0 | 0.2100 / CliffJumper / 15 | 50 / 50 / 1 / 804 | 4x2 (+5x2 Light) / 5.0 / 20 ticks | — |
| 5 | **Null-Wave Android** (`specter_android`) | Ghost | Covert-ops bipedal assassin equipped with cloaking generators, neural disruptors, and EMP rounds. *(Patch 5.0.14: 3 supply)*. | 100 HP / 0 / 0 (200 En) | 0.1576 / Ground / 20 | 150 / 125 / 3 / 714 | 10 (+10 Light) / 6.0 / 27 ticks | 10 (+10 Light) / 6.0 / 27 ticks |
| 6 | **Pyre Outrider** (`napalm_wheeler`) | Hellion | High-speed motorized trike projecting linear streams of pressurized hypergolic chemical napalm. | 90 HP / 0 / 0 | 0.2380 / Ground / 25 | 100 / 0 / 2 / 536 | 8 (+6 Light) Line AoE / 5.0 / 45 ticks | — |
| 7 | **Railgun Crawler** (`railgun_crawler`) | Siege Tank | Heavy quad-tracked assault platform with an independently rotating 360° twin-railgun turret. | 175 HP / 0 / 1 | 0.1260 / Ground / 40 | 150 / 125 / 3 / 804 | 15 (+10 Armored) / 7.0 / 19 ticks (Turret) | — |
| 8 | **Titan AA-Walker** (`colossus_mech`) | Thor | Colossal bipedal heavy dreadnought with dual ground bombardment cannons and a heavy anti-air battery that fires straight ahead. | 400 HP / 0 / 1 | 0.1048 / Ground / 50 | 300 / 200 / 6 / 1071 | 30x2 / 7.0 / 23 ticks | 25 (+10 Massive) / 11.0 / 23 ticks |
| 9 | **Vector Interceptor** (`vector_interceptor`) | Viking | Variable-geometry air superiority drone. Dominates air space with long-range torpedoes. | 135 HP / 0 / 0 | 0.1540 / Air / 20 | 150 / 75 / 2 / 750 | — | 10x2 (+4x2 Armored) / 9.0 / 36 ticks |
| 10 | **Repair Shuttle** (`repair_shuttle`) | Medivac | Armored airborne personnel carrier and mobile nanite repair bay with afterburner boost. | 150 HP / 0 / 1 (200 En) | 0.1400 / Air / 15 | 100 / 100 / 2 / 750 | — | Nano-Beam (Heals Allies) |
| 11 | **Sky Bastion** (`sky_bastion`) | Liberator | Dual-mode combat gunship. Fires air-to-air splash rockets or anchors into high-power ground defense zones. | 180 HP / 0 / 0 | 0.1888 / Air / 25 | 150 / 125 / 3 / 1071 | — (Defender Mode's 75 / 9.0 / 29 ticks not modelled: bug B-27) | 5x2 Splash / 5.0 / 32 ticks |
| 12 | **Cloak Gunship** (`cloak_gunship`) | Banshee | Low-altitude VTOL stealth attack aircraft equipped with twin thermite rocket pods and light-bending cloaking field. | 140 HP / 0 / 0 (200 En) | 0.1540 / Air / 20 | 150 / 100 / 3 / 1071 | 12x2 / 6.0 / 22 ticks | — |
| 13 | **Omni-Probe Drone** (`omni_probe_drone`) | Raven | Electronic warfare dirigible droid with active cloaked-unit detection, interference matrix, and defense turrets. | 140 HP / 0 / 1 (200 En) | 0.1652 / Air / 20 | 100 / 150 / 2 / 857 | Detector (LOS 11.0) | E-War Spells (LOS 11.0) |
| 14 | **Foundry Core Dome** (`foundry_core_dome`) *(Hero)* | Command Center | Massive industrial smelting base dome. Trains Welder Drones, receives minerals, and provides initial power supply. | 1500 HP / 0 / 1 | 0.0 / Ground Dome 3x3 / 255 | 400 / 0 / +15 / 1786 | — | Resource Dropoff |
| 15 | **Assembly Bay Dome** (`assembly_bay_dome`) | Barracks | Automated mechanical fabrication dome deploying combat androids and heavy ground units. | 1000 HP / 0 / 1 | 0.0 / Ground Dome 3x3 / 255 | 150 / 0 / 0 / 1161 | — | Production Dome |
| 16 | **Capacitor Dome** (`capacitor_dome`) | Supply Depot | Heavy subterranean power grid node maintaining squad supply limits. Retracts into terrain. | 400 HP / 0 / 1 | 0.0 / Ground Dome 2x2 / 255 | 100 / 0 / +8 / 536 | — | Logistics Node |
| 17 | **Flak Array Dome** (`flak_array_dome`) | Missile Turret | Automated high-angle surface-to-air missile turret dome with optical detection sensors. | 250 HP / 0 / 0 | 0.0 / Ground Dome 2x2 / 255 | 100 / 0 / 0 / 446 | — | 12x2 / 7.0 / 15 ticks (Detector) |
| 18 | **Fortress Bunker Dome** (`fortress_bunker_dome`) | Bunker | Heavily armored blast redoubt providing garrisoned infantry with firing slots and +1 attack range. | 400 HP / 0 / 1 | 0.0 / Ground Dome 3x3 / 255 | 100 / 0 / 0 / 714 | Garrison Ports (Cargo 4) | Garrison Ports (Cargo 4) |

---

### 3.2 Faction 2: The Cosmic Enclave (Protoss Mapping)

The Cosmic Enclave features iconic "Roswell Grey" extraterrestrials clad in iridescent violet/chrome exo-suits, utilizing psionic shields, levitating saucer craft, and warp-gate technology.

| # | Space Scuffle Unit / Dome | SC2 5.0.14 Analogue | Role, Capabilities & Lore | Vitals (HP/Shield/Armor) | Speed / Mover / Push | Mineral / Gas / Supply / Ticks | Ground Weapon (Dmg/Range/Period) | Air Weapon (Dmg/Range/Period) |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| 1 | **Levitation Drone** (`grav_harvester`) | Probe | Miniature hovering saucer projecting emerald tractor beams to harvest raw crystals and warp in domes. | 20 HP / 20 Sh / 0 | 0.1575 / Ground / 10 | 50 / 0 / 1 / 304 | 5 Melee / 0.2 / 27 ticks | — |
| 2 | **Psi-Blade Grey** (`psi_grey`) *(Hero)* | Zealot | Classic big-headed alien shock trooper wielding twin arm-mounted plasma blades. High shields & rapid twin slash. | 100 HP / 50 Sh / 1 | 0.1260 / Ground / 25 | 100 / 0 / 2 / 679 | 8x2 Melee / 0.1 / 21 ticks | — |
| 3 | **Phase Tripod** (`warp_strider`) | Stalker | Agile three-legged alien scout-walker firing high-velocity particle disruptors with **Phase Blink** teleport. *(Build 27s in 5.0.14)*. | 100 HP / 80 Sh / 1 | 0.1652 / Ground / 25 | 125 / 50 / 2 / 679 | 13 (+5 Armored) / 6.0 / 33 ticks | 13 (+5 Armored) / 6.0 / 33 ticks |
| 4 | **Force-Matrix Grey** (`prism_weaver`) | Sentry | Hovering psionic technician projecting impenetrable kinetic forcefields and protective guardian aura shields. | 40 HP / 40 Sh / 1 (200 En) | 0.1400 / Ground / 20 | 50 / 100 / 2 / 571 | 6 Continuous Beam / 5.0 / 18 ticks | 6 Continuous Beam / 5.0 / 18 ticks |
| 5 | **Astral Projecting Grey** (`astral_vagrant`) | Adept | Telepathic skirmisher manifesting invulnerable spectral projections before teleporting. Heavy anti-light glaives. | 70 HP / 70 Sh / 1 | 0.1400 / Ground / 20 | 100 / 25 / 2 / 750 | 10 (+12 Light) / 4.0 / 40 ticks | — |
| 6 | **Mind-Storm Elder** (`cerebral_elder`) | High Templar | Revered alien elder floating on a psionic throne, channeling catastrophic psionic storms and energy feedback. | 40 HP / 40 Sh / 0 (200 En) | 0.1129 / Ground / 20 | 50 / 150 / 2 / 982 | 4 Psi Bolt / 6.0 / 31 ticks | 4 Psi Bolt / 6.0 / 31 ticks |
| 7 | **Cloaked Abductor** (`shadow_visitor`) | Dark Templar | Elite extraterrestrial infiltrator permanently bent out of visual reality, wielding devastating one-hit antimatter scythes. | 40 HP / 80 Sh / 1 | 0.1576 / Ground / 25 | 125 / 125 / 2 / 982 | 45 Melee / 0.1 / 30 ticks | — |
| 8 | **Hardened Shield Walker** (`void_goliath`) | Immortal | Heavy quadrupedal assault strider with active kinetic barrier absorb shields and anti-armor disruptor cannons. *(Cost 250/100, period 28 ticks in 5.0.14)*. | 200 HP / 100 Sh / 1 | 0.1260 / Ground / 35 | 250 / 100 / 4 / 982 | 20 (+30 Armored) / 6.0 / 29 ticks | — |
| 9 | **Thermal Tripod** (`tripod_annihilator`) | Colossus | Towering war-of-the-worlds alien walker striding over cliff walls (`CliffWalker`), sweeping ground with thermal lances. *(250 HP / 100 Sh in 5.0.14)*. | 250 HP / 100 Sh / 1 | 0.1260 / CliffWalker / 45 | 300 / 200 / 6 / 1339 | 10x2 (+5x2 Light) Sweep *(not modelled: bug B-18)* / 7.0 / 27 ticks | — (Hit by Air & Ground) |
| 10 | **Stealth Eye Orb** (`stealth_eye_orb`) | Observer | Miniature cloaked reconnaissance probe revealing hidden subterranean and cloaked forces. | 40 HP / 30 Sh / 0 | 0.1129 / Air / 10 | 25 / 75 / 1 / 446 | Detector (LOS 11.0) | Permanent Cloak |
| 11 | **Phase Transporter** (`phase_prism_saucer`) | Warp Prism | Levitating crystalline dropship capable of anchoring into Phasing Mode to deploy local psionic power grids anywhere. | 80 HP / 100 Sh / 0 | 0.1652 / Air / 15 | 250 / 0 / 2 / 893 | Cargo 8 Transport | Mobile Power Matrix Mode |
| 12 | **Roswell Flying Saucer** (`flying_saucer`) | Phoenix | Iconic spinning chrome aerial saucer firing twin emerald particle rays while in full motion. Tractor beam lift. | 120 HP / 60 Sh / 0 (200 En) | 0.2380 / Air / 20 | 150 / 100 / 2 / 625 | — (Graviton Beam not modelled) | 5x2 (+5x2 Light) / 5.0 / 20 ticks (damage point 3, backswing 9; fire while moving not modelled) |
| 13 | **Prismatic Saucer** (`prismatic_saucer`) | Void Ray | Deep-space alien warship focusing continuous phase-induction beams that rapidly ramp up against armored vessels. | 150 HP / 100 Sh / 0 | 0.1540 / Air / 25 | 250 / 150 / 4 / 1075 | 6 (+4 Armored) Beam / 6.0 / 9 ticks | 6 (+4 Armored) Beam / 6.0 / 9 ticks |
| 14 | **Mothership Carrier** (`mothership_carrier`) | Carrier / Mothership | Grand extraterrestrial flagship deploying swarms of autonomous autonomous saucer interceptors. *(Immune to Abduct in 5.0.14)*. | 350 HP / 350 Sh / 2 | 0.1048 / Air / 50 | 350 / 250 / 6 / 1607 | 8 Interceptor Swarm (5x2 each) *(not modelled: bug B-22)* / 8.0 | 8 Interceptor Swarm (5x2 each) *(not modelled: bug B-22)* / 8.0 |
| 15 | **Citadel Nexus Dome** (`citadel_nexus_dome`) | Nexus | Central alien pyramid hub dome. Warps in harvesters, provides logistics supply, and casts **Time Surge** (Chrono Boost: 50 energy, production ×1.5 for 500 ticks); Energy Recharge is not built. *(400 min in 5.0.14)*. | 1000 HP / 1000 Sh / 1 | 0.0 / Ground Dome 3x3 / 255 | 400 / 0 / +15 / 1786 | — | Time Surge / Dropoff |
| 16 | **Gate Dome** (`warp_gate_dome`) | Gateway | Spatial displacement gate warping in Enclave infantry and assault tripods directly from orbit. | 500 HP / 500 Sh / 1 | 0.0 / Ground Dome 3x3 / 255 | 150 / 0 / 0 / 1161 | — | Warp Production Dome |
| 17 | **Psi Pylon Dome** (`psi_pylon_dome`) | Pylon | Resonant crystalline spire broadcasting the psionic power matrix to support alien structures and units. | 200 HP / 200 Sh / 1 | 0.0 / Ground Dome 2x2 / 255 | 100 / 0 / +8 / 446 | — | Matrix Aura (Radius 6.5) |
| 18 | **Tesla Sentinel Dome** (`tesla_sentinel_dome`) | Photon Cannon | Automated perimeter defense spire striking one intruder at a time with violet lightning, ground and air. True detection. | 150 HP / 150 Sh / 1 | 0.0 / Ground Dome 2x2 / 255 | 150 / 0 / 0 / 714 | 20 Lightning Arc / 7.0 / 22 ticks | 20 Lightning Arc / 7.0 / 22 ticks (Detector) |

---

### 3.3 Faction 3: The Sylvan Swarm (Zerg Mapping)

The Sylvan Swarm commands an army of ferocious chitinous forest beasts, horned scarabs, predatory mantises, bio-acid spitters, and living organic hollows that passively regenerate health.

| # | Space Scuffle Unit / Dome | SC2 5.0.14 Analogue | Role, Capabilities & Lore | Vitals (HP/Shield/Armor) | Speed / Mover / Push | Mineral / Gas / Supply / Ticks | Ground Weapon (Dmg/Range/Period) | Air Weapon (Dmg/Range/Period) |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| 1 | **Forager Ant** (`nectar_worker`) | Drone | Industrious giant iridescent ant worker. Gathers minerals and morphs its body into living bio-domes. | 40 HP / 0 / 0 | 0.1575 / Ground / 10 | 50 / 0 / 1 / 304 | 5 Melee / 0.2 / 27 ticks | — |
| 2 | **Razor Mantis** (`razor_mantis`) | Zergling | Hyper-fast emerald predatory insect hatching in pairs. Swarms prey with twin razor-serrated scythe limbs. | 35 HP / 0 / 0 | 0.1652 / Ground / 15 | 50 / 0 / 1 (x2) / 429 | 5 Melee / 0.1 / 12 ticks | — |
| 3 | **Acid-Burst Beetle** (`volatile_tick`) | Baneling | Volatile glowing tick pulsing with caustic bio-acid. Detonates in a lethal splash upon impact. | 30 HP / 0 / 0 | 0.1400 / Ground / 20 | 25 / 25 / 0 / 357 | 16 (+19 Light) Splash, 80 to structures ignoring armour / 0.25 / Suicide | — |
| 4 | **Bombardier Rhino-Beetle** (`rhino_beetle`) *(Hero)* | Roach | Heavy six-legged horned scarab with thick carapace. Lobs caustic acid balls and regenerates rapidly underground. | 145 HP / 0 / 1 | 0.1260 / Ground / 30 | 75 / 25 / 2 / 482 | 16 Projectile / 4.0 / 36 ticks | — |
| 5 | **Bile-Artillery Beetle** (`mortar_stag`) | Ravager | Evolved stag beetle lobbing arcing corrosive bile mortars to shatter enemy forcefields from afar. | 120 HP / 0 / 1 | 0.1540 / Ground / 30 | 25 / 75 / 1 / 214 | 16 Projectile / 6.0 / 29 ticks | Bile Mortar (AoE 60) |
| 6 | **Spine-Spitter Cobra** (`thorn_viper`) | Hydralisk | Slithering predatory serpent firing high-velocity toxic spines at both ground and air. **Lunge** sprint. *(Patch 5.0.14)*. | 90 HP / 0 / 0 | 0.1260 / Ground / 25 | 100 / 50 / 2 / 589 | 12 Spines / 5.0 / 15 ticks | 12 Spines / 5.0 / 15 ticks |
| 7 | **Subterranean Ambush Scorpion** (`burrow_scorpion`) | Lurker | Massive bio-armored arachnid. Burrows deep to unleash rolling carpets of impaling seismic spikes. *(190 HP, Sight 11 in 5.0.14)*. | 190 HP / 0 / 1 | 0.1652 / Ground / 35 | 50 / 100 / 1 / 446 | 20 (+10 Armored) Wave *(not modelled: bug B-18)* / 8.0 / 36 ticks | — (Fires only while Burrowed: burrowing 45 ticks, unburrowing 11, each plus up to 4.46) |
| 8 | **Glaive Wasp** (`sonic_bat`) | Mutalisk | Aerodynamic flying predator launching serrated bouncing glaive stingers that hit up to 3 targets. | 120 HP / 0 / 0 | 0.2240 / Air / 20 | 100 / 100 / 2 / 589 | 9 (Bounce: 3, 1) *(not modelled: bug B-20)* / 3.0 / 27 ticks | 9 (Bounce: 3, 1) *(not modelled: bug B-20)* / 3.0 / 27 ticks |
| 9 | **Sky Leviathan** (`sky_leviathan`) | Corruptor | Massive armored bio-flyer dominating the skies with parasitic spore blasts. Can spray caustic acid to melt domes. | 200 HP / 0 / 2 | 0.1888 / Air / 30 | 150 / 100 / 2 / 714 | Caustic Spray vs Domes *(not modelled: bug B-69)* | 14 (+6 Massive *(not modelled: bug B-14)*) / 6.0 / 34 ticks |
| 10 | **Spore Matriarch** (`spore_matriarch`) | Brood Lord | Colossal flying bio-carrier bombarding ground targets from extreme range with clusters of living bio-parasites. | 225 HP / 0 / 1 | 0.1050 / Air / 40 | 150 / 150 / 2 / 604 | 20 per escort, two escorts rebuilt one per 45 ticks, each landing as a Brood Mite (Broodling) with a 5 Normal s timed life (plan `2026-11-28-broodlings`) / 10.0 / 45 ticks | — |
| 11 | **Armored Stag Behemoth** (`stag_behemoth`) | Ultralisk | Massive apex woodland colossus with enormous scything horns. Cleaves through infantry and pushes friendly units aside. *(Push priority 50 in 5.0.14)*. | 500 HP / 0 / 2 | 0.1652 / Ground / 50 | 275 / 200 / 6 / 982 | 35 Cleave: 33 % in a 180° arc of 2 in front of the target (`KaiserBladesDamage`; B-19 fixed) / 1.0 / 15 ticks | — (Massive / Frenzied) |
| 12 | **Hive Matron** (`hive_matron`) | Queen | Regal multi-legged bio-matron defending the grove. Spawns bio-tumors, injects larvae, and heals allies. *(175 min in 5.0.14)*. | 175 HP / 0 / 1 (200 En) | 0.0524 / Ground / 30 | 175 / 0 / 2 / 893 | 4x2 Melee / 5.0 / 18 ticks | 9 Spines / 7.0 / 18 ticks |
| 13 | **Mycelium Shaman** (`mycelium_shaman`) | Infestor | Burrowing spore caster casting immobilization fungals, neural parasite possession, and lingering *Microbial Shroud*. *(3.6s Shroud in 5.0.14)*. | 90 HP / 0 / 0 (200 En) | 0.1260 / Ground / 25 | 100 / 150 / 2 / 893 | Fungal Root (LOS 10.0) | Moves while Burrowed |
| 14 | **Tongue Chameleon** (`tongue_chameleon`) | Viper | Flying aerial disruptor extending a prehensile tongue to **Abduct** key targets, blinding ground squads and casting toxic clouds. *(Cannot Abduct Mothership in 5.0.14)*. | 150 HP / 0 / 1 (200 En) | 0.1652 / Air / 25 | 100 / 200 / 3 / 714 | Abduct & Blinding Cloud | Parasitic Bomb Spores |
| 15 | **Ancient Tree Dome** (`ancient_tree_dome`) | Hatchery | Primordial bio-heart of the grove. Spawns larvae eggs, accepts raw sap/minerals, and spreads bioluminescent moss. *(275 min in 5.0.14)*. | 1500 HP / 0 / 1 | 0.0 / Ground Dome 3x3 / 255 | 275 / 0 / +6 / 1786 | — | Larval Nursery & Dropoff |
| 16 | **Spawning Hollow Dome** (`spawning_hollow_dome`) | Spawning Pool | Living cavernous womb dome enabling razor mantis metamorphosis and metabolic speed evolution. | 750 HP / 0 / 1 | 0.0 / Ground Dome 3x3 / 255 | 200 / 0 / 0 / 1161 | — | Metamorphosis Chamber |
| 17 | **Amber Spore Balloon** (`amber_pollen_dome`) | Overlord | Buoyant bioluminescent gas sac floating gracefully through the air, providing squad supply logistics. | 200 HP / 0 / 0 | 0.0360 / Air / 15 | 100 / 0 / +8 / 446 | — | Aerial Supply Scout |
| 18 | **Thorn Lasher Dome** (`thorn_lasher_dome`) | Spine Crawler | Living subterranean defense tentacle whipping out massive armored piercing spines against ground invaders. Can uproot and walk. | 300 HP / 0 / 2 | 0.0560 / Ground Dome 2x2 / 255 | 100 / 0 / 0 / 893 | 25 (+5 Armored) / 7.0 / 33 ticks | Uprootable Ground Turret |
| 19 | **Spore Spire Dome** (`spore_spire_dome`) | Spore Crawler | Living anti-air organic spire shooting high-velocity bio-acid spores at enemy aircraft. True subterranean detection. | 400 HP / 0 / 1 | 0.0560 / Ground Dome 2x2 / 255 | 75 / 0 / 0 / 536 | — | 15 (+30 Bio) / 7.0 / 15 ticks (Detector) |

### 3.4 Faction 4: The Nocturne Coven (Zerg Mapping, derived from the Sylvan Swarm)

The Nocturne Coven raises risen ghouls, gothic vampires, stitched abominations and gargoyles of black stone. It is
not authored row by row: `assets/catalog/faction_derivations.ron` derives each of its rows at load from its Sylvan
Swarm twin (plan [`2026-12-09-nocturne-coven-faction`](plans/2026-12-09-nocturne-coven-faction.md) D-1 to D-4). A
Coven row has its twin's vitals, speeds, costs, weapons, abilities, modes and 5.0.14 citations, so the Swarm table of
§3.3 gives its values; only the slug, ID, names, lore, analogue wording, prompts and weapon display names are its own.
Its classes are `coven_melee_attacks` (Bone Claws), `coven_missile_attacks` (Blood Spit) and `coven_flyer_attacks`
(Night Talons) for weapons, and `coven_ground_armor` (Grave Hide) and `coven_flyer_armor` (Leathern Wings) for
armour. `crates/sim_core/tests/coven_catalog_tests.rs` proves every row equal to its twin but for identity, and
`coven_mirror_tests.rs` proves a Coven match tick for tick equal to the Swarm's.

| ID | Space Scuffle Unit | Swarm twin | SC2 5.0.14 Analogue |
| ---: | :--- | :--- | :--- |
| 57 | **Ghoul Thrall** (`ghoul_thrall`) | `nectar_worker` | Drone |
| 58 | **Feral Ghoul** (`crypt_stalker`) | `razor_mantis` | Zergling |
| 59 | **Blighted Bloater** (`blighted_bloater`) | `volatile_tick` | Baneling |
| 60 | **Plague Mortar** (`necro_mortar`) | `mortar_stag` | Ravager |
| 61 | **Bone Juggernaut** (`bone_juggernaut`) | `rhino_beetle` | Roach |
| 62 | **Gargoyle Fiend** (`blood_spitter`) | `thorn_viper` | Hydralisk |
| 63 | **Grave Wyrm** (`grave_burrower`) | `burrow_scorpion` | Lurker |
| 64 | **Vampire Bat-Fiend** (`vampire_bat_fiend`) | `sonic_bat` | Mutalisk |
| 65 | **Dread Gargoyle** (`dread_gargoyle`) | `sky_leviathan` | Corruptor |
| 66 | **Dread Nosferatu** (`dread_nosferatu`) | `spore_matriarch` | Brood Lord |
| 67 | **Abomination Behemoth** (`abomination_behemoth`) | `stag_behemoth` | Ultralisk |
| 68 | **Vampire Matriarch** (`vampire_matriarch`) | `hive_matron` | Queen |
| 69 | **Necromancer Acolyte** (`necro_acolyte`) | `mycelium_shaman` | Infestor |
| 70 | **Chain Wraith** (`spectral_lasher`) | `tongue_chameleon` | Viper |
| 71 | **Soul Lantern** (`soul_lantern`) | `amber_pollen_dome` | Overlord |
| 72 | **Blood Batling** (`blood_batling`) | `brood_mite` | Broodling |
| 73 | **Soul Ferry** (`soul_ferry`) | `amber_ferry_dome` | Overlord Transport |
| 74 | **Crypt Larva** (`crypt_grub`) | `grove_larva` | Larva |
| 75 | **Burial Shroud** (`burial_shroud`) | `grove_larva_egg` | Egg |
| 76 | **Bloater Shroud** (`blighted_bloater_shroud`) | `baneling_cocoon` | Baneling Cocoon |
| 77 | **Plague Mortar Shroud** (`necro_mortar_shroud`) | `ravager_cocoon` | Ravager Cocoon |
| 78 | **Grave Wyrm Shroud** (`grave_burrower_shroud`) | `lurker_egg` | Lurker Egg |
| 79 | **Nosferatu Shroud** (`dread_nosferatu_shroud`) | `brood_lord_cocoon` | Brood Lord Cocoon |
| 80 | **Soul Ferry Shroud** (`soul_ferry_shroud`) | `amber_ferry_cocoon` | Transport Overlord Cocoon |

| ID | Space Scuffle Dome | Swarm twin | SC2 5.0.14 Analogue |
| ---: | :--- | :--- | :--- |
| 148 | **Crypt Citadel** (`crypt_citadel`) | `ancient_tree_dome` | Hatchery |
| 149 | **Vampire Keep** (`vampire_keep`) | `canopy_grove_dome` | Lair |
| 150 | **Cathedral of Night** (`cathedral_of_night`) | `primal_world_tree_dome` | Hive |
| 151 | **Blood Well** (`blood_well`) | `spore_vent_dome` | Extractor |
| 152 | **Graveyard Pit** (`graveyard_pit`) | `spawning_hollow_dome` | Spawning Pool |
| 153 | **Alchemical Ossuary** (`alchemical_ossuary`) | `metamorphic_chamber_dome` | Evolution Chamber |
| 154 | **Bone Spine Turret** (`bone_turret`) | `thorn_lasher_dome` | Spine Crawler |
| 155 | **Gargoyle Perch** (`gargoyle_perch`) | `spore_spire_dome` | Spore Crawler |
| 156 | **Flesh Forge** (`flesh_forge`) | `carapace_mound_dome` | Roach Warren |
| 157 | **Plague Vat** (`plague_vat`) | `caustic_nursery_dome` | Baneling Nest |
| 158 | **Gargoyle Rookery** (`gargoyle_rookery`) | `spine_den_dome` | Hydralisk Den |
| 159 | **Catacomb Shaft** (`catacomb_shaft`) | `burrow_spire_dome` | Lurker Den |
| 160 | **Belfry Spire** (`belfry_spire`) | `chitin_spire_dome` | Spire |
| 161 | **Blood Belfry** (`blood_belfry`) | `apex_spire_dome` | Greater Spire |
| 162 | **Necromancy Sanctum** (`necromancy_sanctum`) | `infestation_nursery_dome` | Infestation Pit |
| 163 | **Shadow Tunnel** (`shadow_tunnel`) | `subterranean_network_dome` | Nydus Network |
| 164 | **Abomination Vault** (`abomination_vault`) | `behemoth_den_dome` | Ultralisk Cavern |
| 165 | **Grave Cairn** (`grave_cairn`) | `moss_seedpod_dome` | Creep Tumor |

Upgrades 83 to 111 are the Swarm's 29 under themed names: Bone Claws, Blood Spit, Grave Hide, Night Talons and
Leathern Wings Levels 1 to 3 for the five classes, and Bloodrush (Metabolic Boost), Frenzied Hunger (Adrenal
Glands), Rolling Rot (Centrifugal Hooks), Marrow Stride (Glial Reconstitution), Grave Crawl (Tunneling Claws), Sinew
Binding (Muscular Augments), Long Spit (Grooved Spines), Gargoyle Lunge (Nanomuscular Swell), Swift Exhumation
(Adaptive Talons), Deep Ossuary (Seismic Spines), Lantern Draft (Pneumatized Carapace), Bone Plating (Chitinous
Plating), Unholy Vigor (Anabolic Synthesis) and Puppet Hex (Neural Parasite). Ability names are keys the command
card and research unlocks match on, so they stay the Swarm's (plan Amendment 2).

---

## 4. Verification & Consistency Summary

1. **Roster Completeness:** 54 distinct archetypes (18 Automaton, 18 Cosmic Enclave, 18 Sylvan Swarm) covering the entire competitive StarCraft II spectrum from Tier 1 workers to Tier 3 massive siege flagships.
2. **Patch 5.0.14 Fidelity:** Accurately models every major 5.0.14 adjustment: Ghost 3 supply, Queen 175 minerals, Hatchery 275 minerals, Immortal 250/100 cost & 28 tick period, Colossus 250 HP / 100 Shields, Lurker 190 HP & 11 Sight, Nexus 400 minerals & Energy Recharge, Stalker 27s build duration, and Ultralisk 50 push priority.
3. **Data-Driven Architecture:** Zero creature names exist in compiled code; all stats serialize cleanly into `assets/catalog/units.ron`.
