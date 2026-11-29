# Evidence: Missile Throws and Escorts — Throw Phases Fly Their Authored Direction (B-231)

Measurements of plan [`2026-11-27-missile-throws-and-escorts`](../plans/2026-11-27-missile-throws-and-escorts.md)
(with its Amendment 1, the owner's answers to Q0144 and Q0145), packages WP0, WP1, WP2a, WP2b, WP3, WP5 and WP6: the
census, probe, positive control, close-battle list, four-build baseline and throughput (§7.1), and the red runs, proofs,
world checks and throughput of the later packages. WP4 is not built yet (it waits for the escort's Veo clip,
Q0144 (b)). Scratch material (trees, binaries, worlds, the probe patch and its control, the census script, the proof
copies' status files) is under `~/scratch/missile-throw-plan/` (WP0 to WP2a), `~/scratch/missiles-2/` (WP2b, WP3) and
`~/scratch/missiles-wp5/` (WP5), `~/scratch/missiles-wp6/` (WP6 and B-253), the red runs under `~/scratch/missiles/red/`, `~/scratch/missiles-2/red/` and
`~/scratch/missiles-wp5/red/`, never committed.

## WP0: census, probe, baseline and close battles

WP0's measured tree is `46876ba8` (`main`, checksum schema 62); WP0 itself changes documents only.

### Census (§7.1 (c))

`python3 -I ~/scratch/missile-throw-plan/census/mtcensus.py` (output `census/census.txt`) prints, per layer with file
and line, every block of S1–S5's movers, `MissileDefault`, S12–S13's and S17–S19's blocks across the eight layers of
SC2GameData `5444e12f13`, and every shipped launch (the weapon-delivery census `movers.txt`) whose mover throws or
limits its turn.

| Plan source | Census | Agrees |
|---|---|---|
| S1 | `IonCannonsWeapon` `liberty` MoverData:446–462 (phase 0 `Throw`, `Speed 6`, `MaxSpeed 6`, `Outro 0.4,0.85`, `ThrowRotationType ThrowForward`, `ThrowVector 0,-1,0`; phase 1 `Outro 1,1.5`; phase 2 `Guidance`, `Acceleration 60`, `MaxSpeed 40`, `YawPitchRoll MAX`); `IonCannonsWeaponLeft` :463–473 (`ThrowVector 1.75,-1.25,-0.7`, then `-0.75,-1.25,0.2`), `Right` :474–484 (the mirror); no other layer defines them | yes |
| S2 | `VikingFighterMissile` :531–567: phases 0 and 1 `Throw`, `Speed 2`, `MaxSpeed 2`, `ThrowVector 0,-1,0`, phase 1 `Gravity 30`, `Outro 0.125,0.25` and `0.625,0.75`; phase 2 `Guidance`, `Acceleration 56`, `Speed 2`, `MaxSpeed 28`, `Outro 2,2.5`, `YawPitchRoll MAX`; phase 3 `YawPitchRoll 5568.75` | yes (two fields §2.1 does not list, below) |
| S3 | `LiberatorMissile` `void` MoverData:384–422: phase 0 `Throw`, `Acceleration 3200`, `Speed 1`, `MaxSpeed 8`, `Outro 2.5,3.5`, `ThrowRotationType ThrowForward`, `ThrowVector 0,-1,0`, `ThrowBandYaw 74.9926,-74.9926,64.995,-64.995`, `ThrowBandPitch 45,-45,4.9987,-4.9987`; phase 1 `Guidance`, `Acceleration 3200`, `MaxSpeed 16`, `Outro -2.5,-1.5`, `YawPitchRoll 359.2968`; phase 2 `Guidance`, bands `-360`, `YawPitchRoll 5759.6484`; a `Revolver` overlay | yes |
| S4 | `SpineCrawlerTentacleExtendShort` `liberty` :243–265: `Throw`, `Acceleration 10`, `Speed 1`, `MaxSpeed 20`, `Outro 0.2,0.4`, `ThrowRotationType LookAtTarget`, `ThrowVector 0,-1,0.6`; `Guidance`, `Acceleration 140`, `MaxSpeed 200`, `YawPitchRoll 180`, `YawPitchRollAccel 1440`; `…ExtendLong` :266–278 `Guidance` only, `YawPitchRoll MAX` | yes |
| S5 | `BroodLordWeaponRight` :44–69 and `Left` :620–644: `Throw`, `Acceleration 3`, `Speed 5`, `MaxSpeed 8`, `Gravity 5`, `Outro 1.5,4.5`, `ThrowRotationType LookAtTarget2D`, `ThrowVector 0.8,-1,0.75` (Left `-0.8`); `Guidance`, `Acceleration 20`, `MaxSpeed 40`, `YawPitchRoll MAX`; `Wave` overlay | yes |
| S6, S7 | `MissileDefault` `core` MoverData:13–25 (`YawPitchRoll 719.2968`, then `MAX`); `CMover` defaults :3–7 set no throw field | yes |
| S8 | Shipped launches whose movers throw: `IonCannonsLMLeft`/`Right`, `LanzerTorpedoesLM`, `LiberatorDamageMissileLM`, `ImpalerTentacleLM`, `BroodlingEscortLaunchA`, and no other | yes |
| S9 | `voidmulti`, `balancemulti` MoverData: 16 `Throw` entries each, none in S1–S5's movers | yes |
| S12 | `BroodLordHangar` `liberty` AbilData:3808–3824 (`Ammo1 … Unit BroodlingEscort`, `Flags External 1`, `ExternalAngle -149.9853`, `149.9853`); `voidmulti` and `balancemulti` AbilData:84–86 set `Leash 9` only | yes |
| S13 | `BroodlingEscort` `liberty` UnitData:11194–11211 (parent `BroodlingDefault` :79, `Radius 0.375`; `PlaneArray Air`, `Height 4.25`, `Untargetable`, `Invulnerable`); `BroodLord` :11102–11165 `Height 3.75`, `Radius 1` | yes |
| S17–S19 | `CEffectCreateUnit` defaults `core` EffectData:41–55 (`Placement 1`, `OffsetByRadius 1`, `SpawnRange 500`); `BroodlingEscortImpactA` :2684–2692 (no `Placement` override, `SpawnRange 5`); `ZergBuildingSpawnBroodling6`/`9` :2791–2808 (`Placement 0`); `CMoverAvoid Ground` `core` MoverData:8–12 (`GroundNoSpawn`) | yes |

**Stop rule 9 holds**: no vector, band, turn rate or gravity of S1–S5 differs from §2.1, and no later layer overrides a
mover. Two findings the plan did not list, neither of which changes a flight:

1. **The Viking's throw phases carry `YawPitchRoll 506.25`** (and every phase a `Timeout 10`). On a `Throw` driver the
   turn limit governs the missile's facing, not its path (a throw "travels along an arbitrary linear path", S10), and
   catalog validation refuses a turn rate on a throw phase (D-1), so the row keeps none. `Timeout` (10 s, 250 ticks)
   is above every flight.
2. **The Banshee analogue's rockets** (`BacklashRocketsLMWeapon`, `liberty` MoverData:485–510) guide with
   `YawPitchRoll 719.2968`, 40.28° per tick. §2.1 S6 named the 719.3°/s default for constant missiles only; this is a
   mover row, and the plan leaves it instant (§1: "Missiles without throws or turn rates … byte-identical"). Registered
   as **B-253** in `DESIGN.md` §4 (minor: a rocket released aimed at its target turns more than 40° per tick only
   beside a fast crossing target), a data-only follow-up once WP1 is on `main`. The census lists other launches with
   719.3°/s movers (`AcidSalivaWeapon`, `AdeptWeapon`, `HighTemplarWeaponMover`, `PhotonCannonWeapon`,
   `StalkerWeapon`, `TalonsMissileWeapon`); their analogues fly constant missiles here, which plan b52 D-1 keeps
   (§14).

### Probe and positive control (§7.1 (p))

The scratch probe (`~/scratch/missile-throw-plan/probe/`, `apply_probe.py`, naming slugs, never committed) prints one
line per release of a weapon of D-5's five rows (tick, slug, weapon, edge distance, band, whether the target moves) and
one per unit of those rows entering a world, changing no state. Its worlds equal WP0's byte for byte but for the
probe's own lines on the matrix's stderr (`probe-wp0/compare.txt`: 566 files, 1 differing, `matrix.err`). **Positive
control** (`probe_control.rs`: each of the five rows fights in a constructed world): all five appear, and each
releases (Phoenix 30, Liberator 14, Brood Lord 1, Spine Crawler 2, Viking 24 releases in 200 ticks).

| World | Units of the five rows | Releases |
|---|---|---|
| Matrix (20 runs per battle): `12c_viking_vs_colossus`, `19_viking_vs_brood_lord`, `20_brood_lord_vs_roach`, `35_12_vikings_vs_6_colossi` (the only fixture squads holding them) | Viking and Brood Lord analogues | 4,309 Viking torpedoes (2,992 at a moving target), 80 Brood Lord escorts |
| Battles 31 (100 seeds) and 33 (64 seeds); showcase and showcase effects (default and 1 to 8); skirmish (6,000 ticks); the sandbox | none | 0 |
| `golden_replay.ron`, `golden_replay_orders.ron` | one Phoenix analogue each | 0 |

So class T may appear only in battles 12c, 19, 20 and 35, as §6.6 predicted; no measured world launches a Liberator
analogue missile (class L: none), and no golden or the sandbox launches a throw.

### Baseline on four builds (§7.1)

`proofcopy.sh wp0 46876ba8` (a `git archive` copy, every file touched, a fresh target directory,
`CARGO_TARGET_WASM32_WASIP1_RUNNER="wasmtime --dir=<copy>"`; the death-spawns plan's scripts, which live under
`~/scratch/death-spawns/scripts/`, copied to `~/scratch/missile-throw-plan/scripts/`): `golden_replay_tests` and
`fixture_tests` pass on native debug and release and `wasm32-wasip1` release and debug: **8 of 8**, schema 62.

### The close-battle list (§6.6), frozen at this commit

`python3 -I ~/scratch/missile-throw-plan/scripts/close.py world-wp0` (minority side at least 2 of 20 runs; battles 31
and 33 the same share of their seeds):

| Battle | Runs | Blue | Red | Draws | Minority share | Item |
|---|---:|---:|---:|---:|---:|---|
| 14_thor_vs_ultralisk | 20 | 5 | 15 | 0 | 0.25 | close |
| 26_100_lings_vs_6_colossi | 20 | 16 | 4 | 0 | 0.20 | close; named by Q0103, Q0044 |
| 28_100_lings_vs_10_immortals | 20 | 6 | 14 | 0 | 0.30 | `known_bug` B-192: not close |
| 31_15_marauders_vs_15_stalkers | 20 | 17 | 3 | 0 | 0.15 | close |
| 31, traced | 104 | 71 | 33 | 0 | 0.32 | close |
| 33_24_marines_vs_12_zealots, traced | 68 | 67 | 1 | 0 | 0.01 | named by its comment and claim |
| 35_12_vikings_vs_6_colossi | 20 | 0 | 0 | 20 | 0.00 | named by its claim |
| 38a, 38b | 20 each | 20 / 0 | 0 / 7 | 0 / 13 | 0.00 | named by their claims |

**The list: 14, 26, 31, 33, 35, 38a, 38b.** It is not edited after WP0.

### Throughput (§5)

The release bench of `46876ba8` (`bench-bin-wp0`), one run under `perf stat -e instructions:u` (load 63 to 66):
64x64 0 units 3089 ticks/s, 100 units 800, 400 units 102; 128x128 400 units 171; 256x256 0 units 165;
`showcase_canyon` 400 units 58; 67 casters 145; 12 hangar units 249; 12 spawner units 293; 12 razed structures 143.
User-space instructions: 434,135,268,565. The load-independent bar is callgrind's instruction count on the 64x64,
400-unit row (a scratch bench copy reads its one-row table from `$BENCH_TABLE`, `scripts/benchpatch.py`; 0 and 300
measured ticks, the difference is the measured ticks alone): **54.445 M per measured tick** (128,580,667 and
16,462,152,973 Ir), reproducing the death-spawns plan's 54.44 M.

### Fixed-point preview (§7.1)

Not run as a Python port (`flightfx.py`). WP1's code is the fixed-point flight itself, and WP2a's T-12 steps each of the
four unbanded rows through `SimWorld` and compares it with `flight.py` ported to the test in `f64`: they agree exactly
at every edge measured (below). The Liberator analogue's preview is WP2b's (its section below).

## WP1: throws and turn rates, latent (`5140105d`; test fix `baeb2610`)

**Red first** (`~/scratch/missiles/red/`): WP1's test files on WP0's tree do not compile (`wp1-red-on-wp0.log`: no
`ThrowSpec`, `AngleBand`, `ThrowDraw`, `MissilePhase::{throw, turn_rate}`, `ActiveProjectile::{frame, heading,
throw_draw}`). On WP1's tree with the mechanism neutered (every phase homes, no draw is kept;
`wp1-red-neutered.log`): T-2, T-3, T-4 and T-6 fail in `missile_mover_tests.rs`, and the unit tests of the throw
tick, the turn tick and the forward-against-sideways flight fail in `missile_flight.rs`; T-1, T-5, T-7 and T-9 pass
there too, as tests of no change, of symmetry and of agreement between two neutered paths must. On WP1's tree all
pass: T-1 (24 shipped missile weapon slots, four flights each, digests equal to the table recorded on `46876ba8`),
T-2 to T-6, T-7 (`combat_resolution` unit test, every shipped steering mover and three scratch shapes over seven
distances and three seeds), T-8 (14 refusals, each naming its field), T-9 (505 flights of the scratch Liberator row,
the longest well inside its lifetime), T-10 (checksum mutations of each new field and the byte encoding).

**Worlds:** WP1's worlds equal WP0's byte for byte (`compare-wp1.txt`: 566 files, 0 differing). **Stop rules 1, 6
and 8 hold**: no file under `movement/`, `steering.rs`, `movement_rules.ron` or `target_acquisition.rs` is edited.

**Latent proof (stop rule 1):** `proofcopy.sh wp1-latent 5140105d unhash.py` (schema 62, the five new fields moved to
the `unhashed` lists, `main`'s goldens and sandbox value restored): **8 of 8** on native debug and release and
`wasm32-wasip1` release and debug. **Schema 64** (provisional; 63 was held for the hangar commands), goldens and
`DEFAULT_SANDBOX_CHECKSUM` re-recorded and proved: `proofcopy.sh wp1 5140105d`, **8 of 8**.

`baeb2610` fixes T-7 once WP2a's data gave it a shipped steering mover with a range bound (the Spine Crawler
analogue's short band): as the scratch weapon's only mover it now admits every distance. Test only.

## WP2a: the four unbanded throws (`faa1f722`)

**Red first:** WP2a's tests on WP1's data fail (`wp2a-red-on-wp1.log`): T-11 (`missile_movers_follow_starcraft`), T-12
(`each_unbanded_throw_row_lands_on_the_oracles_tick`), T-13 (`the_viking_torpedo_drops_along_the_release_bearing_then_homes`),
the re-pinned Brood Lord table, and the runtime catalog test that edits the Spine Crawler row's text. With the data
they pass.

**Flight ticks against a still target** (the duel benches' radii), stepped through `SimWorld`, equal to the `f64`
oracle at every edge measured:

| Row | Edge distances | Ticks |
|---|---|---|
| Phoenix analogue (thrown band, edge above 1) | 2, 3, 4, 5 | 7, 8, 9, 10 (unchanged) |
| Viking analogue | 0.5, 2, 4, 6, 8, 9 | 9, 12, 14, 15, 16, 17 (unchanged: the drop points at the target) |
| Spine Crawler analogue (short band) | 0.5, 1, 2, 3 | 6, 6, 7, 7 (unchanged) |
| Brood Lord analogue | 0.5, 1, 2, …, 10 | 13, 13, 14, 15, 16, 17, 19, 20, 21, 22, 22 (was 5, 7, 10, 12, 14, 16, 17, 18, 19, 20, 21) |

§2.4's planning estimate gave 14 for the Brood Lord at edge 0.5 (13 here) and agrees elsewhere.

**World check** (`compare-wp2a.txt`, `matrixdiff-wp2a.txt`, `firstdiff-wp2a.txt` from per-unit traces of both trees):
only the matrix moved (566 files, 2 differing: `matrix.csv` and `matrix.md`), in two battles, both on the probe's list:

| Battle | Seeds whose row differs | First difference (20 runs traced) | Class | Outcome |
|---|---|---|---|---|
| 20_brood_lord_vs_roach | 20 of 20 | tick 16 in every run: the roach's life, the escort released on tick 4 landing later | T | Brood Lord wins 20 of 20 as before; mean end 164.4 → 167.3 |
| 35_12_vikings_vs_6_colossi | 3 of 20 (19 of 20 traces differ in a tick) | ticks 47 to 119: a Colossus's life, a torpedo released 0 to 8 ticks earlier at a walking Colossus landing a tick apart | T | 20 draws of 20 as before; survivors unchanged |

12c and 19 are byte-identical (their torpedoes fly at still or slow targets along the bearing). Every other world, the
goldens and the sandbox are unchanged. No close battle's outcome moved, so no claim is restated (§6.6).

**Throughput** (callgrind, the 64x64, 400-unit row, WP0's and WP2a's benches in one session under the gate lock):
54.445 M → **54.682 M instructions per measured tick (+0.44 %)**, within §5's +0.5 % and far under the bar (at WP0's
102 ticks/s the row would run about 101). The row carries no throw; the cost is the steering checks on every mover
missile and `ActiveProjectile`'s three new fields.

## Merges of `main`: schema 65

`main` took schema 63 (hangar commands, merged as `56109903`) and then 64 (the transport load, `ed47e1ea`), so this
branch's number is **65**, still provisional, the next free at merge. On the final merge the goldens were re-recorded
at 65 from `main`'s schema-64 lists and `DEFAULT_SANDBOX_CHECKSUM` became 2_003_385_666_676_532_727 (`main`'s 64 value
is 5_660_790_611_332_926_540; the sandbox holds no hangar and no transport order, so only the schema number moves it).
On the merged tree `abd32b74`: with the schema at 64, the five new fields unhashed and `main`'s goldens and sandbox
value restored, every checkpoint reproduces `main`'s (**8 of 8**, `proof-merged-latent/status`); the re-recorded
schema-65 goldens and sandbox value reproduce on the four builds (**8 of 8**, `proof-merged/status`). `cargo gate
quick` is green on that tree. The worlds were measured on WP2a's tree before the merges; `main`'s merged packages
report their own worlds unchanged (hangar commands, the diagonal walk's WP0 and WP1, the transport load).

## WP2b: the Liberator analogue (`2f2598a0`)

Built on `main` at `6c5bb163` (schema 65), in the worktree `missiles-2`.

**Red first** (`~/scratch/missiles-2/red/wp2b-red-on-main.log`): WP2b's tests on `main`'s data fail.
- T-11 (`missile_movers_follow_starcraft`, whose table gains the band columns and the Liberator row).
- T-12 (`the_liberator_row_lands_on_the_oracles_tick_for_its_draw`: no banded mover yet).
- T-9 on the shipped row (`the_liberator_row_never_circles_its_target`).
- M-12's Liberator volley (`the_liberator_and_banshee_rockets_land_after_their_flight`, which now flies the band's
  centre).

With the data, all pass.

**The row** (D-5, S3). The throw flies `0,-1,0` at 0.448 to `Flown(3.0)`, with a yaw band of 64.995° to 74.9926° and a
pitch band of 4.9987° to 45°, the data's own values. Guidance follows at 0.896, turning at most 20.12° per tick, to
`Remaining(2.0)`; then guidance carrying 0.896, instant.

**Fixed-point preview** (§7.1, the part WP0 left to WP2b). The shipped row is stepped through `SimWorld` against a still
air target, with the band forced to each corner and the centre. Every tick below equals the `f64` oracle of §2.4's
script for the same yaw and pitch, exactly:

| Yaw / pitch | 0.5 | 1 | 2 | 3 | 4 | 5 |
|---|---|---|---|---|---|---|
| 65° / 5° | 20 | 19 | 17 | 16 | 15 | 15 |
| 65° / 45° | 9 | 10 | 15 | 14 | 14 | 15 |
| 75° / 5° | 20 | 19 | 18 | 17 | 17 | 17 |
| 75° / 45° | 10 | 19 | 16 | 16 | 16 | 16 |
| 70° / 25° | 20 | 19 | 17 | 16 | 16 | 16 |

§2.4's planning estimate assumed a target radius of 0.5, but the Viking analogue's is 0.75. With the duel's radii the
oracle agrees exactly, and the estimate runs up to two ticks longer: one tick at most edges, two at 75°/45° edge 2
(18 against 16). The steep 45° corners land early at edge 0.5 (9 and 10 ticks): at close range their short horizontal
leg passes within the target's radius.

Over 24 seeds the world's own draws all lie inside the bands. Each missile lands on the oracle's tick for the yaw and
share it drew, flown alone, because a volley's second missile draws its own direction and may land first.

**T-9 on the shipped row.** 505 flights land: the corners and the centre at every edge from 0 to 5 in steps of 0.05. The
longest is **21 ticks**, the bound §2.4 states, far under the lifetime. No missile circles its target (stop rule 8
holds).

**T-1** skips six steering slots now, the Liberator analogue's included. Its pre-plan digests stay in the table as the
record.

**World check** (`~/scratch/missiles-2/compare-wp2b.txt`). `main`'s binaries at `6c5bb163` and WP2b's measure every
world of §7.2. All 566 files are byte-identical (0 differing): the probe's class L allowance is unused (no measured world
launches a Liberator analogue missile), and the goldens and the sandbox do not move.

## WP3: the throw drawn (`c4c8c3e9`; ratchet `48497e9a`, test fix `98f580ed`)

**Red first** (`~/scratch/missiles-2/red/`). Each layer's tests were run before its code:
- `wp3-red-sim_types.log`: no `ProjectileVisual::bend`.
- `wp3-red-sim_core.log`: no `flight_plan` or `ThrowBend`.
- `wp3-red-sim_core-event.log`: the flight plan is built, but the event still carries `bend: None`, and the Brood Lord
  analogue's event test fails.
- `wp3-red-client.log`: no `WorldLine::control`, `point_at` or `path_length`.

All pass on WP3's tree.

**What is drawn** (D-6).
- **The bend.** The release's still-target prediction, which already timed the event, records where the path leaves
  its last throw phase. Its height is each throw tick's step times the phase's rise, less the fall its gravity has built
  up, all in fixed point.
- **The event.** It carries that point as `bend`, turned onto the line of fire from the drawn start. A missile without
  a throw, or one predicted to land inside it, carries none and writes no key.
- **The travel.** The client's travel runs along a quadratic curve through the bend, at the first leg's share of both
  legs.
- **The layers.** Riding cards ride the curve and stretch along its tangent. A trailing ribbon is one card on the chord
  between the curve's points at its tail and head. `shot_clip` samples the curve.
- **Not changed.** No shader or renderer change outside `effects/` (stop rule 7 not taken).

Three presentation choices (Q0020) are recorded here:
1. **No bend below the launch.** Launchers here release 0.5 above the ground, with no flight height. A bend therefore
   never lies below its launch height: the Viking analogue's falling drop (gravity 30) draws straight, and the Phoenix
   analogue's first, downward throw ends level.
2. **A drawn pitch is read upward.** The draw keeps only the pitch's magnitude (D-3), so a banded throw rises.
3. **The fog clip fails closed along the chord.** At the first unseen sample, the window starts past the farthest point
   along the chord of everything flown so far. A seen stretch that doubles back along the chord is then cut with it.

**Tests.**
- **T-14.** Two `WorldLine` curve tests and two bent `shot_clip` tests: fog over the bend cuts the bent shot but not its
  chord, and every point flown up to the last unseen sample is cut while the landing stays drawn.
- **Travel on the shipped vocabulary.** `a_thrown_projectile_flies_through_its_bend`: the start, bend and end lie on the
  path; the riding body passes over the bend at its share of the flight; and an unbent event's line equals today's
  `WorldLine::whole` field for field.
- **The event.** The RON round trip of `bend`, three `flight_plan` unit tests in fixed point, and the Brood Lord
  analogue's event bend, within 0.002 of an `f64` oracle.
- **Steady state.** `bent_missile_travels_keep_every_effect_buffer`: R-1's Brood Lord battle draws bent travels in a
  window of three Broodling lives and keeps every effect buffer, the decal table, the spawn-path indices and the entity
  census.
- **The ratchet.** C7's ratchet counts the two new presentation float sites.

**World check** (`~/scratch/missiles-2/compare-wp3.txt`): WP3's worlds equal WP2b's byte for byte (566 files, 0
differing). `bend` is presentation, hashed nowhere, and no measured output carries it.

**Capture** (reviewed). `showcase take` rendered on the RX 580 (radv, under `with-gpu-lock`), at revision `c4c8c3e9`.
It used a scratch assets root (`~/scratch/missiles-2/capture-root/`, never committed) with a scratch scenario: three
Brood Lord and three Liberator analogues against eight pulse bots and four Viking analogues on `showcase_canyon`. The
take is `~/scratch/missiles-2/capture/throws.mkv`, with contact sheets `sheet1.png` and `sheet2.png`.

[`2026-11-27-missile-throws-wp3-liberator-trails.jpg`](2026-11-27-missile-throws-wp3-liberator-trails.jpg) stacks 22
frames of the volley (frames 96 to 117, `ffmpeg lagfun`). Several rocket heads leave the launchers on wide sideways arcs
and curve back onto their targets, the Liberator analogue's thrown band. Nearly straight streaks converge on the same
targets; the composite does not tell which launcher each came from, so they are not attributed here. The take's
manifest lists the Brood Lord analogue's escorts (`acid_spit`, `acid_hit`) in the volley scene.

**Deviation: no Phoenix analogue in the capture.** The plan asked for a Phoenix and a Brood Lord analogue volley, but
the Phoenix analogue (`flying_saucer`) has no installed media, so the client cannot present it. Drawing it with
anything else is forbidden (charter §1.2). The Liberator analogue, whose bend is the widest, took its place. A Phoenix
capture can follow once its clips are installed (the outside Veo batch).

## Throughput of WP2b and WP3

Callgrind measured the 64x64, 400-unit row (`~/scratch/missiles-2/cg-result-main_wp3.txt`). `main`'s bench at
`6c5bb163` and WP3's at `c4c8c3e9`, which includes WP2b, ran in one hold of the gate lock, at 0 and 300 measured ticks.

| Tree | Ir at 0 ticks | Ir at 300 ticks | Per measured tick |
|---|---:|---:|---:|
| `main` | 129,050,365 | 16,535,985,416 | 54.690 M |
| WP3 | 129,130,643 | 16,536,094,157 | 54.690 M |

WP3 costs 28,463 more instructions over the 300 measured ticks (+0.0002 %), within §5's +0.5 %. The row launches no
throw, so it pays only the unthrown path's single `Option` check on the throw's end.

## WP5: placement among units (`4ccf29cd`; Amendment 1, Q0145 (c), B-236)

Built on `main` at `4644b3b7` (schema 65 unchanged), in the worktree `missiles-wp5`.

**Red first** (`~/scratch/missiles-wp5/red/`). Three new tests fail on `main`'s code:
- `red-run.log`: B-16 (`b16_an_impact_onto_a_packed_group_lands_beside_it_with_no_overlap`), whose Broodling is
  created on the target's point inside it, and B-17 (`b17_a_spawn_with_no_free_point_in_range_is_reported_blocked`),
  where both units are created on the target.
- `red-ds16.log`: DS-16 (`ds16_a_death_spawn_among_units_places_every_unit_without_overlap`), where all nine units,
  with a search range of 5, overlap each other and the held group.

All pass on WP5's tree. B-4 and B-5 asserted the old rule (the units on the target's own point); they now assert a
place within the range overlapping no unit. Four unit tests in `world/spawns.rs` cover the rest:
- With no unit on the map, the search equals the terrain-only search exactly, for 256 centres around a structure and at
  the edge, at ranges 0, 1 and 5. This is the "byte-identical with no units nearby" acceptance.
- A unit on the centre moves the spawn to the first ring point clear of its disc: the first such ring, its +x
  direction.
- With a range of 0 the unit never blocks, and an air body never blocks a ground spawn.
- A batch sees the units it created: eight in a row land pairwise clear.

**The rule** (Amendment 1).
- A spawn with placement enabled, meaning a search range above 0, refuses a ring point where its collision disc
  overlaps a live, shown unit whose collision class its own touches (`collision_class_of`, as movement uses it).
- The test is the production exit's, moved unchanged into `occupancy_overlaps` and shared by both.
- The occupancy is rebuilt from the live units once per batch, on the batch's first search with placement enabled. Each
  committed unit is then added to it, and each point reads only the buckets near it.
- Candidate order and tie-breaks are unchanged, and a point is tested against terrain before units.
- No file under `movement/` is edited, and hashed state and the checksum format are unchanged.

**Decision (recorded in the plan's §14).** Amendment 1 expected death-spawn worlds to move. But the shipped structure
deaths author `Placement 0` (search range 0; death-spawns plan S5), and the owner's answer covers spawns "with placement
enabled". So they still appear together at the death point, and DS-16 authors a positive range to test a death spawn
among units. DS-16's second half pins the shipped rule: with range 0, all nine units are created at the death point
among the same units. Making them avoid units as well would also turn a structure death among units into a blocked
spawn, since a range of 0 has only one point to try.

**World check** (`~/scratch/missiles-wp5/compare-wp5.txt`, `matrixdiff-wp5.txt`; `main` `4644b3b7` against
`4ccf29cd`, every world of §7.2, built from touched `git archive` copies). Of 566 files, 2 differ: `matrix.csv` and
`matrix.md`. Only one battle moved:

| Battle | Seeds whose row differs | First difference (20 runs traced, `firstdiff-wp5.txt`) | Class | Outcome |
|---|---|---|---|---|
| 20_brood_lord_vs_roach | 20 of 20 | tick 25 in every run: the roach's life | placement | Brood Lord wins 20 of 20 as before; end tick 166 to 170 in both, mean 167.35 → 167.45 |

**The cause.** A scratch per-entity probe (`spawn_probe.rs`, battle 20's two units on a flat 64×64 map, seed 1,
`probe-base.txt` and `probe-wp5.txt`) shows it. On `main`, the first escorts land on tick 19 as two Broodlings at the
roach's own point (15, 32). On WP5, they land at (16, 32) and (15.707, 32.707): the first ring clear of the roach's
disc, at +x and then 45°, the second clear of the first. The roach's life first differs when their claws arrive, on
tick 25.

The matrix meter agrees.

| Battle 20 meter | `main` | WP5 |
|---|---|---|
| Enemy overlap, largest | 1.0 of the radius sum | 0.000002 |
| Enemy overlap ticks, 20 runs | 80 | 0 |
| Friend overlap, largest | 1.0 | 0.0044 |

The Broodlings no longer start inside the roach or each other.

No battle on the frozen close list (14, 26, 31, 33, 35, 38a, 38b) moved. Battle 19 is byte-identical: its Viking
analogue kills the Brood Lord analogue without its escorts landing among units. Battles 31 and 33, the showcase,
showcase effects and skirmish worlds, the goldens and the sandbox are byte-identical, so nothing is re-recorded and no
claim is restated. Battle 20's fixture comment said the roach dies on tick 163 to 167, a figure from before WP2a. WP2a's
world moved it to 166 to 170, `main`'s baseline here, and WP5 keeps that range. The comment now gives 166 to 170.

**Throughput** (callgrind, `~/scratch/missiles-wp5/cg-result-base_wp5.txt` and `cg2-result-base_wp5.txt`). Both
benches ran in one hold of the gate lock, at 0 and 300 measured ticks:

| Row | Tree | Ir at 0 ticks | Ir at 300 ticks | Per measured tick |
|---|---|---:|---:|---:|
| 64x64, 400 units (§5's bar) | `main` | 129,188,299 | 16,539,838,168 | 54.702 M |
| 64x64, 400 units (§5's bar) | WP5 | 129,188,235 | 16,539,838,348 | 54.702 M |
| Brood (200 units, 12 spawner units, 250 warm) | `main` | 4,782,677,911 | 9,144,127,565 | 14.538 M |
| Brood (200 units, 12 spawner units, 250 warm) | WP5 | 4,782,678,108 | 9,157,461,891 | 14.583 M |

The 400-unit row creates no unit: +180 instructions over 300 ticks (+0.000 %). The brood row lands escorts on most
measured ticks and pays for one occupancy rebuild on each such tick plus the bucket reads. Its cost rises by **+0.31 %**,
within §5's +0.5 %. That figure also includes the moved fight: Broodlings placed beside their targets walk and push
differently. At 14.6 M per tick the row stays far above the bar of 50 ticks per second (the 400-unit row's 54.7 M runs
at about 100). Stop rule 5 holds.


**Merge of `main` (`e20a8b30`, diagonal-walk WP2, schema 66).** Merged without conflict as `14aff883`. WP5 holds no
hashed state and touches no golden, so the merged tree's `golden_replay_tests` and `fixture_tests` pass against
`main`'s schema-66 goldens and sandbox value as they stand. The worlds were measured on WP5's tree before the merge;
`main`'s merged package reports its own worlds unchanged.

## WP6: held-out seeds, the `salvo` row and B-253 (`b9c55327`, `6d46c2c9`)

Built on `main` at `6830f910` (schema 66), in the worktree `missiles-wp6`. Three trees, each built from a `git archive`
copy (`~/scratch/missiles-wp6/scripts/build.sh`):
- **C**, the control: `main` with every `throw` and `turn_rate` removed from `units.ron` and `structures.ron`
  (`unthrow.py`, 9 fields: the plan's five rows without B-231's data, the mechanism latent);
- **M**: `main`;
- **F**: the final tree, `main` with B-253 and the `salvo` row.

**Why a control rather than WP0's tree** (recorded in the plan's As built): §7.3 runs once on `main` and once on the
final tree. Since WP0 (`46876ba8`) `main` took many other packages, so C against M isolates the plan's own data on the
held-out seeds, and M against F checks B-253.

### Held-out seeds (§7.3)

`heldout.sh` (the death-spawns plan's script): matrix seeds 7001 to 7016, battles 31 and 33 on 7001 to 7064, the
showcase and showcase effects on seeds 9 to 16, the skirmish scenario on seeds 9 to 12; 489 files a tree.

| Comparison | Files differing | Worlds that moved |
|---|---:|---|
| C → M (the plan's data) | 2 (`matrix.csv`, `matrix.md`) | `20_brood_lord_vs_roach` 16 of 16 seeds, `35_12_vikings_vs_6_colossi` 4 of 16 seeds; no winner or expectation changed (`matrixdiff-held-CM.txt`) |
| M → F (B-253) | 0 | none |

Both moved battles are on WP0's probe list. Per-unit traces of both on the 16 seeds (`firstdiff-held-CM.txt`) class
every first difference as **T**:
- Battle 20: tick 16 in every seed, the roach's life. The escort released on tick 4 lands later along its throw. Mean end
  164.9 → 167.3; the Brood Lord analogue wins every seed in both.
- Battle 35: 14 of 16 seeds differ in a tick (7001 and 7005 are identical), first at ticks 52 to 241. Each is a red
  Colossus's life or shields 0 to 13 ticks after a blue torpedo release. In 7004 a Colossus dies a tick apart, and the
  Vikings retarget. All 16 seeds stay draws, with blue survivors unchanged (12).

Battles 31 and 33, the showcase, showcase effects and skirmish worlds are byte-identical. **Stop rule 3 holds.**
Nothing is restated or tuned from these seeds.

### B-253 (`6d46c2c9`)

**Red first** (the failing run's message is recorded in the commit message): with the reference table's
Banshee row changed to the data's three phases, `missile_movers_follow_starcraft` fails on `main`'s catalog
(`Banshee mover 0`: 1 phase against 3). With the row, it passes. `missile_mover_tests`, `combat_correctness_tests`
(S-4 picks the Banshee analogue's weapon by property), `weapon_catalog_rules_tests`, `flee_and_evasion_tests` and
`runtime_catalog_tests` pass unchanged. The Banshee rocket flights M-12 pins against a still target keep their ticks.

**Worlds.** The development worlds of §7.2 (`measure.sh`: the matrix on its seeds of record and 16 seeds, battles 31 and
33, the showcase and showcase effects at the default seed and 1 to 8, the skirmish scenario) are byte-identical between
M and F (`compare-MF.txt`: 566 files, 0 differing), and so are the held-out worlds above. A Banshee analogue rocket
now hashes a frame and heading on its release, so any world that fired one would differ from its first release.
None does, as plan `2026-11-28-missile-movers-b52`'s probe found (no measured world fires the Banshee analogue). The
goldens and the sandbox are unchanged (`golden_replay_tests` and `fixture_tests` pass in `cargo gate quick`).
No close battle moved, so no claim is restated under charter §8.

### Throughput (§5) and the `salvo` row

Release benches of M and F, interleaved, two rounds each, each run under the gate lock and `perf stat -e
instructions:u`. A third build, Fn, is F with the `salvo` row taken out of its table (`nosalvo.py`), so its total compares
with M's on the same rows.

| Tree | Round 1 | Round 2 |
|---|---:|---:|
| M (`main`) | 436,284,195,656 | 436,284,170,587 |
| Fn (final code, older rows) | 436,284,212,169 | not run (one round sufficed: M's two rounds agree within 26,000) |
| F (final, with `salvo`) | 462,448,755,709 | 462,448,775,440 |

The older rows move by +16,513 instructions (+0.000004 %), within §5's +0.5 %. They run no Banshee analogue, and the only code change is the bench's
empty squad loop. The `salvo` row costs about 26.16 G instructions over its three repeats of 300 measured ticks plus 250
warm ticks, which is F less M. With 41.9 missiles in flight on an average measured tick, it ran at **337 and 400
ticks/s** (load 41 and 4), far above the bar of 50. The rows of F's quieter round: 3066, 797, 108, 177, 192, 81, 199,
391, 403 and 153 ticks/s (M's quiet round: 3052, 794, 107, 177, 192, 81, 199, 392, 402, 154). **Stop rule 5 holds.**
