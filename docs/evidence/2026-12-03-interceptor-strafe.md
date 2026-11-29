# Evidence: Interceptor Strafing (B-229)

Measurements and source checks for the interceptor-strafe packages of plan
[`2026-12-03-movement-work-on-solver`](../plans/2026-12-03-movement-work-on-solver.md) (WP-I0, WP-I1). Scratch material
(web pages read, the tree copy and its probe, the probe log) is under `~/scratch/wp-i0/` and is never committed.

## WP-I0: sources, census and baseline

WP-I0's tree is `14417030` (branch `movement-on-solver-plan`, checksum schema 62). Tags follow the carrier plan's
convention: [DATA] is read from the game data, [EXT] from an outside description, and [INF] is inferred.

### 1. Sources (plan §3.3, the verify items)

**Game data.** SC2GameData `5444e12f13` ("SC2 5.0.14.94342"), the carrier plan's copy S1 at
`~/scratch/combat_wp3_data/`. The plan's T-1 to T-4 were re-read line by line, and every one holds as cited.

| # | Source | What it gives |
|---|---|---|
| D-1 | `core` WeaponData:40–44 | `<CWeaponStrafe default="1">`: `LoiterInnerRadius 2`, `LoiterRadius 4`, `Effect ##id##`, and nothing else [DATA] |
| D-2 | `core` WeaponData:3–32 | The `CWeapon` default holds `DamagePoint 0.167`, `Backswing 0.5`, `RangeSlop 1`, `ArcSlop 11.25`, `MinScanRange 5` and the options. It names no `AllowedMovement` and no `RandomDelay` [DATA] |
| D-3 | `core` WeaponData:33–39 | The `CWeaponLegacy` default holds `RandomDelayMin -0.0625`, `RandomDelayMax 0.125`, `FaceTargetWhileInCooldown` and `UninterruptibleDuration`. These are legacy-class fields, and `CWeaponStrafe` is a sibling class, not a child [DATA; that the strafe class does not inherit them is INF from the class layout] |
| D-4 | `liberty` WeaponData:626–637 | `InterceptorBeam`: `Range 2`, `Arc 19.6875`, `Period 3`, `DisplayAttackCount 2`, `Effect InterceptorBeamPersistent`, `TeleportResetRange 0`. It has no loiter, `AllowedMovement` or `RandomDelay` field [DATA] |
| D-5 | `voidmulti` WeaponData:306–337, `balancemulti` WeaponData:279–310 | `InterceptorBeamAA` and `InterceptorBeamAG`: no loiter or movement field either [DATA] |
| D-6 | Every `WeaponData.xml` layer, searched for `AllowedMovement` | 60 occurrences, all on `CWeaponLegacy` entries (for example `IonCannons Moving` in `libertymulti`). No `CWeaponStrafe` entry sets it [DATA] |
| D-7 | `liberty` EffectData:1943–1958 | `InterceptorBeamPersistent`: `PeriodCount 1`, periods 0 and 0, `InterceptorBeamDamage` 5 twice on one tick, at `WhichLocation TargetUnit` [DATA] |
| D-8 | `liberty` UnitData:3544–3597 | `Interceptor`: `Speed 7.5`, `Acceleration 1000`, `TurningRate` and `StationaryTurningRate 999.8437`, `Radius 0.25`, `Mover Fly` [DATA] |
| D-9 | `liberty` AbilData:2083–2098 | `CarrierHangar`: `Leash 12`, `Flags Retarget`, `LeashRetarget`. Nothing says what the leash is measured between [DATA] |

**Editor documentation.** SC2Mapster Wiki, *Data/Weapons/Strafe*, read in full as wikitext through the wiki's API
(`https://sc2mapster.fandom.com/api.php?action=parse&page=Data/Weapons/Strafe&prop=wikitext`, saved at
`~/scratch/wp-i0/web/strafe.json`; the HTML page refused the fetch). Verbatim:

- Description: "Weapon that forces the unit to constantly move forwards when attacking and turn around after having
  moved some distance away before attacking again" [EXT].
- **Loiter Inner Radius:** "Distance from the target before the attacking unit starts to turn around" [EXT].
- **Loiter Radius:** "Distance from the target before going in for another round of attack" [EXT].
- Hint: "Works best for ranged flying units with a low collision" [EXT].
- Neither radius says whether it is measured centre to centre or edge to edge. The page has no entry for
  `AllowedMovement`.

**Community sources that could not be read.** The SC2Mapster forum threads on interceptor movement and strafing units
(156120, 163950, 229773) now redirect to CurseForge's front page. web.archive.org cannot be fetched from this machine.
Team Liquid's *Design Club: The Carrier* returned 403, and Liquipedia returned 429 (rate limit) on every page. A web
search's summaries of those pages (not read directly, so they are only pointers) say that modders widen interceptor
strafes by raising both loiter radii, and that Liquipedia describes the leash as how far an interceptor may be "from its
Host Unit". Nothing here rests on those summaries alone except the leash reading in §3, which is marked as such.

**Results against the plan's verify items.**

1. **How the radii are measured: not settled by any source.** The wiki says "distance from the target". The owner's
   Q0057 measures every range edge to edge, and D-S1 follows that. Edge to edge stands [INF, Q0057].
2. **The pass shape: no contradiction of D-S2's path, but a different role for the inner radius.** The wiki and D-S2
   agree on the path: the unit flies forward through the target, goes out, turns, and comes back once it is at the loiter
   radius. They differ on what the inner radius does:
   - **Wiki:** the inner radius is where the outbound unit *starts to turn*, so the turn runs between 2 and 4 beyond the
     target.
   - **D-S2:** the inner radius is the approach trigger that fixes the exit, and the turn happens at 4.

   With our hull's 55.99° a tick at 0.42 a tick (D-8; the catalog row), a reversal sweeps an arc only about 0.5 wide.
   So a turn that started at 2 would end near 2.5 and never reach 4. The wiki's reading would need a banked arc of
   width about `LoiterRadius − LoiterInnerRadius`, which D-S2 deliberately left out. The game's own `TurningRate
   999.8` is effectively instant, so the visible loop in the game is the strafe's, not the hull's.

   This is a **partial contradiction for stop rule I-1**: the observable path agrees, the inner radius's role does not.
   The orchestrator decides whether an amendment records D-S2's use of the inner radius as a minor deviation, or
   replaces it with the wiki's turn-start reading. Recommendation: record it as a deviation. D-S2 uses both data radii
   and needs no arc steering, and with `Range 2` equal to `LoiterInnerRadius 2` its trigger coincides with coming into
   range.
3. **Firing on the move: supported.**
   - The class description says the unit "constantly move[s] forwards when attacking" [EXT].
   - No strafe weapon in any layer sets `AllowedMovement` (D-6). In the data that field is a `CWeaponLegacy` matter.
   - Our `AllowedMovement::Moving` is the field that lets a wind-up keep its unit moving (`sim_types/src/weapon.rs`), so
     D-S4's `allowed_movement: Moving` is the faithful encoding [INF, high].
4. **Damage point and backswing** (carrier plan S11, verify): they are `CWeapon` fields (D-2), so the strafe keeps 3 and
   9 ticks. **Confirmed** [DATA].
5. **New: the random delay is a legacy-class field.** The shipped `saucer_interceptor` beam (both `weapon` and
   `air_weapon`) authors `random_delay_ticks: (-1.1161, 2.2321)`, the `CWeaponLegacy` default (D-3). The carrier plan
   called it "the `CWeapon` default", which is wrong: `CWeapon` has no random delay (D-2), and `InterceptorBeam` is a
   `CWeaponStrafe` (D-4). The 5.0.14 value is therefore (0, 0) [INF from D-2 to D-4]. **Proposed bug row** for the
   orchestrator, number to be assigned: "The interceptor beam draws the legacy weapons' random delay; 5.0.14's
   `CWeaponStrafe` has none." It moves only the census worlds of §2. It fits WP-I1, which already edits the same row
   and re-records the same worlds.

### 2. Census: worlds and tests where a hangar member flies

There is one hangar unit, `mothership_carrier` (`unit_type_id` 32), with member `saucer_interceptor` (47, the highest
air id). A member enters a world only through a Carrier, or through a direct spawn of the member type.

**No measured world carries a Carrier** (re-read on `14417030` with `~/scratch/carrier/census/census.py`, plus
reading scenario loading):

- Its slug appears in none of: `matchup_matrix.ron`, both goldens, `start_loadouts.ron`, `throughput_scenarios.ron`,
  `assets/scenarios/{default_battle,showcase,showcase_effects,skirmish}.ron`, or `crates/sim_fixtures/src/**`.
- Its one trainer is `stellar_portal_dome` (`requires_structures: ["cybernetics_conduit_dome"]`).
- Scenarios spawn loadouts and give initial orders only (`scenario.rs`). No simulation-side AI trains anything, and the
  showcase, showcase-effects and skirmish worlds have no Carrier. That agrees with the carrier plan's WP0 probe, which
  measured zero Carriers in them at schema 56 (evidence `2026-11-28-carrier-interceptors` WP0).
- The skirmish pilot (`client/tests/support/skirmish_pilot.rs`) raises the first card structure that trains an army,
  and panics if that structure is locked. The portal is locked at the start, so the pilot never trains a Carrier. The
  client skirmish stage log is outside the census.
- The sandbox's roles (`sim_fixtures/src/sandbox.rs`) take the first archetype by id that fits each role. The member is
  the last air id, and the goldens re-recorded at schema 57 said "no hangar unit appears".

**Worlds that launch members.** Only these may move in WP-I1 (stop rule I-2):

| World or test | How the Carrier is found | Member weapon |
|---|---|---|
| `crates/sim_core/tests/hangar_tests.rs` H-14 `the_shipped_carrier_launches_four_and_builds_four`, H-15 `the_hangar_is_data_changed_without_recompiling` (`shipped_fight`) | First archetype with a hangar | **Shipped beam** (gains the strafe) |
| `hangar_tests.rs` H-2 to H-11 (`Bay`, authored hangar) | An authored hangar on the first plain air units by id | An **authored** `instant(...)` beam with no strafe. These stay byte-identical under I-A5 |
| `crates/sim_core/benches/throughput.rs`, the `hangar_units: 12` row | First archetype with a hangar | Shipped |
| `crates/client/tests/support/unit_cycling.rs` `stage_hangars`, used by `render_pool_tests.rs` (R-5), `sync_allocation_count_tests.rs` (`hangar_cycle_*`), `sync_steady_state_tests.rs` (the hangar window) | By hangar | Shipped |
| `crates/client/tests/battle_presentation_tests.rs` H-19 | By hangar | Shipped |
| `crates/client/tests/runtime_media_tests.rs` H-16 | Stand-ins with an authored hangar | Authored |

**Tests that use the Carrier's catalog row but fly no member:**

- `weapon_look_tests.rs`, `effects/beams.rs` (the member's cap per player);
- `effect_catalog_tests.rs` (the launch delivery kind);
- `weapon_catalog_rules_tests.rs`, `catalog_reference_values_tests.rs` (the row's values: these see the new
  `strafe` and `allowed_movement` fields and the D-1 values, and are WP-I1's catalog tests);
- `minimap_tests.rs`, `player_view_tests.rs`, `stance_orders_tests.rs` (an unselectable member);
- `broodling_tests.rs`, `death_spawn_tests.rs`, `reuse_stage.rs`, `weapon_battle_gpu_tests.rs` (these exclude hangar
  units or members).

**What a static census cannot close.** D-S2 applies to any unit whose weapon carries a strafe, not only a launched
member. About 116 test files pick archetypes by property, so a test that picks "an armed air unit" by some rule could
take the member or the Carrier. Reading them all was out of WP-I0's no-build scope. Recommendation for WP-I1: put a
scratch counter in the strafe branch for its package run, and list every test that enters it. Any test outside the
table above is either a census amendment (when the strafe is the right behaviour there) or stop rule I-2.

### 3. Finding that changes WP-I1's design: the leash cuts the passes

D-6 of the carrier plan (`hangar/phase.rs` `direct_member`) gives a launched member `Follow` home whenever
`centre_distance(Carrier, member) > leash` (12). It checks this every tick, and nothing makes it sticky. D-S2 clears
`strafe_exit` whenever the front order changes.

The geometry of `shipped_fight` (Carrier radius 1.25, target radius 0.625, member radius 0.25):

- The Carrier stands at its launch range 8, edge to edge, so the target's centre is about 9.9 from the Carrier's centre.
  The probe measured 8.99 to 12.52 over the launched ticks, most of them near 9 to 10.
- A pass's exit lies `4 + 0.25 + 0.625 = 4.875` beyond the target's centre.
- On a pass straight away from the Carrier, the member crosses the leash about 2.1 beyond the target's centre, which is
  an edge separation of about 1.25, inside range 2. That is long before the exit.
- A pass stays inside the leash only if it leaves at more than about 76° to the Carrier-to-target line
  (`9.875² + 4.875² + 2 · 9.875 · 4.875 · cos θ ≤ 144`).
- The first pass after every launch is at θ ≈ 0, because members fly from the Carrier at the target.

As planned, WP-I1 would give a member that flips between `Follow` and `AttackTarget` near the leash circle every few
ticks and that seldom completes a pass. That breaks I-A2 and I-A4, and it breaks D-S3's "the leash unchanged". Hovering
today, a member never comes further than 10.03 from its Carrier (probe), so the conflict is new with the strafe.

In the game, interceptors loop beyond a target while the Carrier holds at range 8. So the 5.0.14 engine either
measures `Leash` from the Carrier to the target, or does not apply it in the middle of a pass. The data does not say
which (D-9). Liquipedia's sentence "the Carrier can move back to a leash range of 12 before the Interceptors disengage"
(carrier plan S19; seen here only in search summaries) reads like Carrier to target.

**Filed as [Q0151](../questions/open/0151-strafe-passes-and-the-carrier-leash.md).** Its default is (b): a member with
an exit set is not leashed until it reaches the exit, and between passes the leash is checked as today. This needs an
amendment to D-S3 before WP-I1, and WP-I1 then also edits `hangar/phase.rs`.

### 4. Baseline, hovering

**Per-member strike intervals** come from a scratch probe, `~/scratch/wp-i0/tree/crates/sim_core/tests/wp_i0_probe.rs`,
on a `git archive` copy of `14417030` (`~/scratch/wp-i0/tree`). It runs the `shipped_fight` scene of H-14/H-15 for
1,000 ticks and records every `BeamVisual` whose `ends.attacker` is a member. The log is at `~/scratch/wp-i0/probe.log`.

| Members (in launch order) | First strike tick | Strike events | Intervals (ticks) | Ticks at zero velocity |
|---|---:|---:|---|---:|
| 4 start members | 56, 66, 71, 87 | 18, 17, 17, 17 | 53 to 77 | 546 to 570 |
| 3 built members | 674, 681, 687 | 6, 6, 6 | 53 to 67 | 214 to 238 |
| 1 built member | 895 | 2 | 57 | 68 |

- All 81 intervals: minimum 53, median 55, mean 56.12, maximum 77. That is the period of 54 plus the random delay of
  -1.1 to +2.2 ticks, with a few re-aims.
- Edge separation at strikes, read after the tick's motion: 1.03 to 2.50.
- The members are still for about 55 % of their launched ticks. This is the hover that B-229 describes.
- WP-I1's predicted 0 to 25 % fall in strike rate is to be read against the 56.12 mean, on WP-I1's own base.

**The hangar throughput row's instructions are not measured here.** The scoping decision:

- WP-I1's base comes after hangar commands, which rewrites the hangar code (plan §8).
- A figure from `14417030` would therefore not be the base WP-I1 is compared with.
- The caller's no-heavy-runs rule also ruled out a release callgrind run today.
- WP-I1 measures the row on its base and its tree in one session, as plan WP-I1's acceptance requires.

For scale, the latest recorded figure is 315 ticks/s at `a7c03026` (evidence
`2026-12-01-death-spawns-and-hangar-commands`, Throughput), with 6.6 launched members a measured tick (`DESIGN.md` §5).

## WP-I1: the strafe (branch `strafe-wp-i1`, code `fe803d1c`, base `main` `305eb611`, schema 65 → 67)

Built under plan Amendment 1 and Amendment 2 item 4 (Q0151 (a), which replaces Amendment 1 item 2). Scratch material
is under `~/scratch/strafe-wp-i1/` (scripts in `scripts/`, logs in `logs/`, red runs in `red/`).

### 1. What was built

- **D-S1.** `WeaponSpec::strafe: Option<StrafeSpec>` (`loiter_radius`, `loiter_inner_radius`, world units edge to
  edge), authored as `strafe: Some((loiter_radius: 4.0, loiter_inner_radius: 2.0))` on both interceptor beam rows.
  `UnitCatalog::validate_strafes` (in `catalog/strike_validation.rs`, run with the other whole-catalog checks) refuses
  `loiter_inner_radius <= 0`, `loiter_radius < loiter_inner_radius` and a strafe on a weapon of a unit that is not
  `MoverType::Air`, each as `CatalogInvalidValue` at `<weapon>.strafe.<field>`.
- **D-S2.** `movement/strafe.rs`. At the pursuit's range-check call site (`start_pursuit`, `locomotion.rs`), a
  weapon against the target that carries a strafe hands the goal to `strafe_goal` instead of `aim_if_in_range`: the
  target's tick-start position while the edge separation exceeds the inner radius; at or below it an exit
  `target + u · (loiter_radius + r_m + r_t)` (`u` the approach direction, the heading if the centres coincide;
  clamped into the domain), stored in `MovementMemory::strafe_exit`; the exit until it lies within the tick's step,
  which clears it. The chase then runs as any other with the goal as its point and no band to stand on (the
  pursuit's band is zero, so the ring rule leaves it straight; the interceptor's deceleration is instant, so nothing
  brakes). Each goal change restarts the progress measure. A new order clears the exit (`MovementMemory::restart`),
  as does the end of an attack on a lost or invalid target.
- **D-S4 and B-254.** Both beam rows: `allowed_movement: Moving`, `random_delay_ticks: (0.0, 0.0)`.
- **Leash (Q0151 (a)).** `hangar/phase.rs` `leash_holds`: an attacking member (link not returning) keeps attacking
  while the Carrier's centre is within 12 of the hangar target's centre, wherever the member is; a returning member
  resumes only within 12 of its Carrier (as before) with the target within 12 of the Carrier too, or it would turn
  back at once. No `strafe_exit` exemption.
- **Schema 67** (provisional; 66 is diagonal walkability WP2's): `strafe_exit` after `follow_rest`, `strafe` after
  `impact_spawn` (`ActiveProjectile::weapon_spec` and `Entity::siege_weapon` carry a hashed `WeaponSpec`).

**Files outside the §6 row, all mechanical:** `sim_types/src/lib.rs` (the re-export), `sim_core/src/catalog.rs` (the
authored `StrafeDef`, its conversion and the validation call), `strafe: None` in the `WeaponSpec` literals of seven
other test files, and `weapon_catalog_rules_tests.rs` (B-90's table gains the interceptor's `Moving`; WP-I0's census
names it as one of WP-I1's catalog tests). In `movement/` only the row's files changed (`strafe.rs`, the module
line, the call site): stop rule I-3 holds.

### 2. Tests

`crates/sim_core/tests/strafe_tests.rs` (new) plays `hangar_tests.rs`' shipped fight with the target **held**
(`HoldPosition`): unheld, the disarmed target flees its attackers from tick 57 (also on `main`), and is no still
target. Bounds are derived from the data the test reads: speed 0.42, radii 0.25 and 0.625, loiter 4 and 2, so
`T_pass = ⌈2 · 4.875 ÷ 0.42⌉ + 4 = 28` and ⌈180° ÷ 55.99°⌉ = 4.

| Test | On `main` (red variant, `red/strafe-tests-on-base.log`) | On WP-I1 |
|---|---|---|
| I-A1 never stands more than 4 ticks | **red**: a member stood 1,097 consecutive ticks | green |
| I-A2 ≥ ⌊1000 ÷ 28⌋ − 1 = 34 passes, out to ≥ 4 − 0.42; passes run beyond 12 from the Carrier | **red**: 0 passes | green |
| I-A3 swing start in band and arc, strike in band + release slop | green (hovering keeps it) | green |
| I-A4 strikes ≤ 54 + 28 ticks apart | green (hovering fires every 54) | green |
| I-A5 the strafe removed from the data: the member hovers, no exit | not expressible (no field) | green |
| I-A6 exit cleared by a new order and by the leash | not expressible (no field) | green |

The red variant (`scripts/redvariant.py`) reads the loiter radii as the plan's 4 and 2 and leaves out I-A5 and I-A6,
which name the new state. Also: `strafe.rs` unit tests (approach, exit, end of pass, coincident centres, clamp),
`phase.rs` `leash_holds` tests, `strike_validation.rs` `every_strafe_rule_is_refused_naming_its_field`,
`runtime_catalog_tests.rs` `an_edited_strafe_changes_the_passes_without_recompiling` (loiter 6 sends the passes to
about 6; an inner radius above the loiter radius is refused with the file's path), `weapon.rs` RON round trip,
`checksum_state_tests.rs` (the strafe and each radius alone; the exit unset and moved), `encoding.rs`
(`the_strafe_exit_and_the_weapon_strafe_are_hashed`, `the_schema_is_67`), `catalog_reference_values_tests.rs` B-3
(a strafing weapon has no random delay). `hangar_tests.rs` H-7 and H-15 are re-read under Q0151 (a): H-7 asserts that
every member returns once the host is beyond 12 of its target; H-15 compares leash 11 with 12 (a leash of 6, below
the Carrier's launch distance to its target of about 9.9, now docks every member the tick after it launches, so it
recalls nothing observable). The Bay tests (authored beam, no strafe) pass unchanged (I-A5).

### 3. Strike rate (reported, not judged)

`scripts/strafe_probe.rs`, copied into both trees (`logs/probe-base.log`, `logs/probe-head.log`):

| Scene | Tree | Strikes | Interval min / median / max / mean | Launched ticks at zero velocity | Farthest member from Carrier |
|---|---|---:|---|---:|---:|
| Held target, 1,150 ticks | `main` | 125 | 53 / 54 / 57 / 54.51 | 97.9 % | 8.18 |
| Held target, 1,150 ticks | WP-I1 | 111 | 54 / 66 / 73 / 62.45 | 0.0 % | 14.75 |
| WP-I0's scene (unheld), 1,000 ticks | `main` | 89 | 53 / 55 / 77 / 56.12 | 60.0 % | 10.03 |
| WP-I0's scene (unheld), 1,000 ticks | WP-I1 | 60 | 54 / 56 / 84 / 59.88 | 0.1 % | 14.50 |

Against the still target the mean interval rises 14.6 % (54.51 → 62.45; the rate falls 12.7 %), inside the
predicted 0 to 25 %: a ready weapon waits for its next pass. `main`'s 54.51 mean includes the random delay that
B-254 removes. In the unheld scene the target flees and the Carrier follows, so members dock and relaunch under the
leash; its counts are reported only to tie to WP-I0's baseline (56.12 reproduced on `main`).

On WP-I1 the first start member flies 41 passes in its first 1,000 ticks (I-A2 wants 34), stands at most 1 tick at a
time, and passes take members up to 14.75 from their Carrier (centre to centre) without a leash recall.

### 4. Latent proof and schema step (§4.6)

- **Latent** (`scripts/goldens.sh latent65 fe803d1c scripts/unhash.py`: schema 65, `strafe` and `strafe_exit` listed
  `unhashed`, `main`'s goldens and sandbox value restored): **8 of 8** plus the sandbox on native debug and release
  and `wasm32-wasip1` release and debug (`golden-latent65/summary.txt`). Every checkpoint of `main` reproduces with the
  new state present: the encoding alone moves them.
- **Schema 67** (provisional): both goldens re-recorded (header names this plan and WP-I1; no behaviour in these
  worlds, which have no hangar unit) and `DEFAULT_SANDBOX_CHECKSUM` `12_099_800_992_292_486_385`;
  `scripts/goldens.sh head67 fe803d1c`: **8 of 8** plus the sandbox on the four builds (`golden-head67/summary.txt`).

### 5. Worlds (stop rule I-2) and the census counter

- **Measured worlds** (`scripts/world.sh`, the rallies plan's `measure.sh` and `compare.sh`): `main` `305eb611`
  (`world-base/`) and `fe803d1c` (`world-head/`), 555 files each (the matrix with every battle on its seeds of record and
  16 seeds, battles 31 and 33 on 100 and 64 seeds, both showcases on their default seed and seeds 1 to 8 for 6,000
  ticks, the skirmish scenario): **0 differing**. The matrix log reads "1220 runs: expectation failures 2 on the seeds
  of record, 26 over all seeds" on both. The goldens and the sandbox reproduce apart from the encoding (§4).
- **Census counter** (Amendment 1 item 4; a scratch append to `~/scratch/strafe-wp-i1/census/hits.log` in
  `strafe_against` when a strafe is found, never committed, the whole `cargo test --workspace` under the gate lock;
  `census/census-tests.txt`). Test binaries that entered the strafe branch:
  - in WP-I0's census: `hangar_tests.rs` (H-14, H-15, HC-7, HC-8, HC-10), `battle_presentation_tests.rs` (H-19,
    `a_docking_member_draws_no_death_and_a_killed_one_does`), `render_pool_tests.rs`, `sync_allocation_count_tests.rs`
    (`hangar_cycle_*`), `sync_steady_state_tests.rs`;
  - this package's own: `strafe_tests.rs`, `runtime_catalog_tests.rs` (`an_edited_strafe_…`);
  - **outside WP-I0's census** (all green): `sim_core/tests/effect_snapshot_tests.rs`
    (`every_shipped_weapon_publishes_its_delivery_or_splash`, `every_projectile_names_its_attacker_and_target`,
    `every_instant_hit_and_blow_names_its_attacker_and_target`), `sim_core/tests/published_actions_tests.rs`
    (`every_archetype_fighting_and_casting_publishes_only_what_the_rule_allows`), which fight every shipped archetype,
    the member included; and `client/tests/battle_hud_tests.rs` (HC-14, `a_focused_hangar_unit_shows_its_members_line`,
    written by hangar commands after WP-I0's census). By Amendment 1 item 4 this is **stop rule I-2**; reported to the
    orchestrator, with the recommendation of a census amendment (in each the member flies its shipped beam, so the
    strafe is the right behaviour there, and no measured world moves).
- Two other failures of that run are not WP-I1's behaviour: `workspace_checks` C12 (the counter's own `let _`, gone
  with it) and C7 (`StrafeDef`'s two authored floats; the allowance is raised from 94 to 96 in `a4a76987`).
  `client/tests/effect_gpu_tests.rs` `effect_blocks_render_on_the_gpu` failed on radv with "required import
  `space_scuffle::effects::common` not found" in `decal_age.wgsl`, a client shader the package does not touch.

### 6. Throughput (Q0124 (a); §4.7)

Callgrind on release bench binaries, `main` `305eb611` and the branch, both trees in one session under one hold of the
gate lock (`throughput/run.sh`, `throughput/result.txt`; load 9 to 15, which does not move instruction counts);
instructions at 300 measured ticks less those at 0, over 300:

| Row | `main` | WP-I1 | Change |
|---|---:|---:|---:|
| Hangar (64×64, 200 units, 250 warm ticks, 12 hangar units) | 15.049 M per tick | 15.153 M per tick | **+0.69 %** |
| 64×64, 400 units (no hangar unit) | 54.690 M per tick | 56.444 M per tick | **+3.21 %** |

- The hangar row is under the predicted +1 %.
- The 400-unit row has no strafing unit and its world is byte-identical, yet it costs 3.21 % more. The whole of it is
  outside the strafe: `SimWorld::scan_candidates` (target acquisition, unchanged code) rises from 3,331 M to 3,855 M
  instructions in self cost, `step_toward` by 42 M; `strafe_against` itself does not appear among the top costs. As
  with the broodlings plan's +2.31 % (`DESIGN.md` §5), the likely cause is the larger `WeaponSpec` (24 more bytes)
  changing code generation in acquisition's weapon reads; not pursued further in this package. The floor binds and
  holds: at 56.4 M instructions a tick the row stays far above 50 ticks/s, and the canyon (80 ticks/s at the solver's
  WP6) would fall at most by a similar share. Reported to the orchestrator for a decision on a follow-up.

### 7. After merging `main` `4644b3b7` (`ec0326c6`; §4.4 re-base)

`main` moved simulation code (colossus walk-under, missile flight) while the package was open, so the base's
instruments were re-run once on the merged base:

- **Latent proof** on `ec0326c6` (`scripts/goldens.sh mlatent65`, `UNHASH_BASE=4644b3b7`): **8 of 8** plus the
  sandbox against `main`'s goldens and sandbox value (`golden-mlatent65/summary.txt`). `main` changed no golden, so
  the schema-67 lists of §4 stand; the tree's own goldens pass in `cargo gate quick`.
- **Worlds**: `main` `4644b3b7` (`world-mbase/`) against `ec0326c6` (`world-mhead/`), 555 files each: **0
  differing**; both matrix logs read "1220 runs: expectation failures 2 on the seeds of record, 25 over all seeds".
- **`cargo gate quick`** on `ec0326c6`: GREEN (`logs/gate-quick-1.log`).
- Throughput was not re-measured: the merge brought no change to the strafe or the hangar phase, and §6's pair was
  measured in one session as §4.7 asks.

### 8. After merging `main` `e20a8b30` (`235f4ec6`; diagonal walkability WP2 at schema 66)

The merge took `main`'s schema 66 (the map's diagonal cuts) under WP-I1's 67; the goldens were re-recorded on
`main`'s lists and `DEFAULT_SANDBOX_CHECKSUM` is `17_655_688_719_100_597_720`.

- **Latent proof** (`scripts/goldens.sh nlatent66 235f4ec6 scripts/unhash66.py`, `UNHASH_BASE=e20a8b30`: schema 66,
  both fields unhashed, `main`'s goldens and sandbox `6_997_287_039_720_618_011`): **8 of 8** plus the sandbox.
- **Schema 67**: `scripts/goldens.sh nhead67 235f4ec6`: **8 of 8** plus the sandbox.
- **`cargo gate quick`** on `235f4ec6`: GREEN (`logs/gate-quick-2.log`).
- **Worlds**: `main` `e20a8b30` (`world-nbase/`) against `235f4ec6` (`world-nhead/`), 555 files each: **0 differing**;
  both matrix logs read "1220 runs: expectation failures 2 on the seeds of record, 25 over all seeds".

### 9. The 400-unit row's +3.21 %: cause and fix (orchestrator's decision 2; `403afa06`)

**Attribution** (`tp2/`): both trees rebuilt with line tables (`CARGO_PROFILE_BENCH_DEBUG=line-tables-only`) and run
under `callgrind --dump-instr=yes` on the 400-unit row (main `75006783` 16,557.5 M, branch `8852c87c` 17,086.0 M
instructions). `scan_candidates` calls the same functions the same number of times on both; its whole rise is self
cost inlined from `alloc/collections/btree/search.rs` and `core/ptr/non_null.rs`: the linear key search of
`BTreeMap<EntityId, Entity>::get`, inlined for every neighbour it looks up (`self.entities.get(&neighbor_id)`).
Per-instruction costs (`scripts/instrcost.py`, joined with `objdump -l`) show the loop over a node's keys: on `main`
10 instructions a key (`cmp; seta; sbb; cmp; jne; add 4; inc; add 0x460; add −4; jne`), on the branch 13 (the value
pointer kept in three induction variables, `add 0x478` among them). 166.9 M keys compared × 3 instructions is the
500 M rise. Nothing is copied by value; `strafe_against` costs nothing measurable.

**Cause, proved** (`tp2/padexp.sh`, `scripts/keyloop.py`): `main` with an unhashed `[u64; N]` added to
`MovementMemory` (asm only):

| `Entity` size | Key-search loop |
|---|---|
| 1,120 (`main`) | 10 instructions |
| 1,128 (+8) | 13 |
| 1,136 (+16) | 10 |
| 1,144 (+24, the branch's `strafe_exit`) | 13, the branch's loop exactly |
| 1,152 (+32) | 10 |

An entity size of 8 modulo 16 makes LLVM strength-reduce the inlined search's value pointer into the long form.
`main` was a multiple of 16 by chance; the strafe exit's 24 bytes made it 8 modulo 16.

**Fix**: `#[repr(align(16))]` on `Entity`, with a `PERFORMANCE RATIONALE`. The size is then a multiple of 16
whatever is added (1,152 bytes now; the loop is 10 instructions again, checked on the release bench binary). Layout
only: no state, order or checksum changes, so the goldens, the sandbox and the worlds are untouched (the golden,
strafe and hangar tests pass on the fixed tree).

**Throughput after the fix** (`tp3/run.sh`, `tp3/result.txt`): callgrind on release bench binaries of `main`
`75006783` and `403afa06`, both in one session under one hold of the gate lock; instructions at 300 measured ticks
less those at 0, over 300 (the load rose to about 110 during the runs, which does not move instruction counts):

| Row | `main` | WP-I1 with the fix | Change |
|---|---:|---:|---:|
| Hangar (64×64, 200 units, 250 warm ticks, 12 hangar units) | 15.075 M per tick | 14.967 M per tick | **−0.72 %** |
| 64×64, 400 units | 54.756 M per tick | 54.739 M per tick | **−0.03 %** |
| Canyon (64×64, 400 units, `showcase_canyon`) | 80.846 M per tick | 80.822 M per tick | **−0.03 %** |

All three are inside the orchestrator's targets (400-unit and canyon within +0.5 %, hangar under +1 %); §6's +3.21 %
is gone, and the hangar row's strafing members cost less than the alignment saves there. Worlds: the fix is layout
only, so §8's and the merge's comparisons stand: `main` `75006783` against `5cb0c1c9` (`world-pbase/`,
`world-phead/`), 555 files, **0 differing**.
