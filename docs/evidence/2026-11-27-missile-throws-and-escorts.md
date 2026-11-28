# Evidence: Missile Throws and Escorts — Throw Phases Fly Their Authored Direction (B-231)

Measurements of plan [`2026-11-27-missile-throws-and-escorts`](../plans/2026-11-27-missile-throws-and-escorts.md)
(with its Amendment 1, the owner's answers to Q0144 and Q0145), packages WP0, WP1 and WP2a: the census, probe,
positive control, close-battle list, four-build baseline and throughput (§7.1), and the red runs, proofs, world checks
and throughput of the later packages. WP2b to WP6 are not built yet. Scratch material (trees, binaries, worlds, the
probe patch and its control, the census script, the proof copies' status files) is under
`~/scratch/missile-throw-plan/`, the red runs under `~/scratch/missiles/red/`, never committed.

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
at every edge measured (below). The Liberator analogue's preview is WP2b's.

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
