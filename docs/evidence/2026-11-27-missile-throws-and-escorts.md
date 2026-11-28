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
