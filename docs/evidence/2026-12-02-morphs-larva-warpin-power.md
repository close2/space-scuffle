# Evidence: Morphs, Larva, Warp-In and Power (B-86, B-63b to B-63d)

Records for plan [`2026-12-02-morphs-larva-warpin-power`](../plans/2026-12-02-morphs-larva-warpin-power.md), gathered
by its WP9. The plan's As-built sections hold the detail of each package; this file collects what was measured and
where the sources were read, so a reader can check the register entries of `DESIGN.md` §4 and §5 without reading
the whole plan.

Game data: SC2GameData `5444e12f13` ("SC2 5.0.14.94342"), copy at `~/scratch/combat_wp3_data/<layer>/`.
`liberty AbilData:N` is line N of that layer's file. The WP0 excerpts and web notes are in
`~/scratch/morphs-plan/game-data-excerpts.md` and `~/scratch/morphs-plan/web-sources.md` (scratch, not committed);
the verdicts drawn from them are in the plan's Amendment 1 (A1.2).

## Register entries closed

| Entry | Package | Evidence (tests) |
|---|---|---|
| B-86 structure and unit morphs | WP2 to WP4, WP7 (eggs); the Zergling pair and Baneling by plan `2026-12-05-half-unit-supply` | `morph_tests.rs`, `command_hall_morph_tests.rs`, `swarm_morph_tests.rs`, `zergling_pair_tests.rs`, `catalog_reference_values_tests.rs` |
| B-63b larva | WP7, card WP8 | `larva_tests.rs`, `determinism_lockstep_tests.rs`; client `battle_hud::card` unit tests |
| B-63c warp-in | WP6, targeting WP8 | `warp_in_tests.rs`; client `battle_input::command_mode` and `battle_hud::card` unit tests |
| B-63d power | WP5, rings WP8 | `power_tests.rs`; client `battle_hud::power_rings` unit tests |
| B-68, Warp Gate Technology | WP6 (the autocast morph requires the upgrade) | `warp_in_tests.rs` `research_morphs_idle_gateways_at_once_and_busy_ones_after_their_queue` |
| N-1 = B-280 (Planetary Fortress requires the Engineering Bay analogue) | WP2 | `command_hall_morph_tests.rs` |
| B-297 (Templar analogues at the Gateway and Warp Gate) | follow-up of WP6 | `warp_in_tests.rs` `templar_analogues_need_their_structure_at_the_gateway_and_the_warp_gate` |
| B-301 (Stalker, Sentry, Adept analogues need the Cybernetics Core analogue) | follow-up of WP6, with WP9 | `warp_in_tests.rs` `gateway_units_need_the_cybernetics_core_at_the_gateway_and_the_warp_gate` |

Still open and recorded as their own rows: B-281 (conjoined larva selection), B-282 (the larva mover is not confined
to creep), B-298 (a larva takes orders). No Swarm or Enclave start is playable in the client (owner answer Q0182:
(a) now, (b) once media exists), so these mechanics run in the simulation and on the headless card only.

## Measured worlds

No package moved a measured world for a reason other than a checksum schema step:

- **Schema 76 (WP1), 77 (WP6), 78 (WP7).** Each was re-recorded with the plan's latency proof: with the new fields
  unhashed and the old schema, `golden_replay` and `golden_replay_orders` reproduced `main`'s checkpoints on native
  debug and release and `wasm32-wasip1` debug and release, and the sandbox constant and the 14 pinned Horizon and
  contact checksums reproduced; then the fields were hashed and the values re-recorded for the schema bytes only.
- **Census.** Every shipped start loadout's town hall is `foundry_core_dome` (the Directorate); scenarios name only
  loadouts; the goldens hold no `Produce`, `Build` or `Research`; the matchup matrix spawns units directly. So no
  shipped world builds, trains, morphs or warps a Swarm or Enclave row, holds a power source or user, or places a
  Gateway, Warp Gate or Cybernetics Core analogue (As built WP2, WP4, WP5, WP6, WP7). B-297 and B-301 change only
  admission of rows no shipped world trains or warps; no golden or pinned number moved.

## Throughput

`cargo bench -p sim_core --bench throughput` (release, medians of three), WP7's tree in two runs alternated with two
of `main` `3c361f48`, each under the gate lock at load average 15 to 25 on 2026-12-05 (As built WP7, Throughput):

| Scenario | WP7 tree | `main` |
|---|---:|---:|
| 20 power fields, 30 users (`enclave_grid`, WP5) | 177, 184 | 165, 187 |
| `swarm_macro`: 4 spawners, 30 eggs (WP7) | 1202, 1241 | – |
| 64x64, 400 (for scale) | 67, 65 | 65, 36 |
| showcase_canyon, 400 (slowest) | 51, 48 | 49, 52 |

No older row moved beyond the noise. WP6 and WP8 add no benchmark work (no row places a Gateway or Warp Gate
analogue; WP8 is client only), so WP9 took no new figures.
