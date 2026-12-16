# Evidence: creep drawn per faction (WP0–WP5)

Records for plan [`2026-12-16-per-faction-creep`](../plans/2026-12-16-per-faction-creep.md). Built on branch
`creep-build` from `plan-creep-look` `1c145ad2`, merged with `origin/main` `a86c5f97` (merge `f66a3102`),
2026-12-16. Scratch: `~/scratch/creep-build/` (callgrind driver `cgdriver/`, logs).

## 1. Verify items (WP0, plan §2.3)

| # | Finding | Consequence |
|---|---|---|
| V-1 | Every claim adds support through `CreepField::add_support`, called from exactly two places: `CreepWorld::advance` (the build, birth and start masks, `creep.rs`) and `grow_source` (a growth step). Every stop goes through `CreepWorld::stop` (from `stop_gone_creep_sources` in `creep/phase.rs`, and from `CreepWorld::activate` when a source is replaced, e.g. build → birth). Every removal of a cell's creep goes through `recede_patch`. `CreepWorld::wait` makes a source with no cells (no claim). All lie in `creep.rs` and `creep/` | D-3 hooks these four places; S-C4 does not fire |
| V-2 | No path copies or restores a `SimWorld` other than `Clone`: no snapshot, load or deserialisation of a world exists in `sim_core` (`order` is "recomputed on load" in the creep plan's table, but no load path was ever built) | The attribution is a plain field of `CreepWorld`, cloned with it; no rebuild on load is needed |
| V-3 | No test pins `PlayerView` bytes: no serialised view is hashed or compared with a recorded constant (`git grep` over every `tests/` for views hashed, serialised or written to fixtures; the determinism jobs replay `golden_replay_tests.rs`, which hashes worlds only). The serialisation tests in `sim_types/src/player_view.rs` round-trip and check skipped fields | Nothing to re-record in WP4. `a_view_without_creep_keeps_its_bytes` now also checks the two new fields are skipped when empty |
| V-4 | The terrain material (`ExtendedMaterial<StandardMaterial, TerrainExtension>`, Bevy 0.15) accepts `#[storage(113, read_only, visibility(fragment))] Handle<ShaderStorageBuffer>` (as `bubble_shader.rs` binds the fog look at binding 5) and `#[texture(114, dimension = "2d_array")]`. The prepass uses the base material's default prepass shader with the same bind group layout, which carries the fragment-only storage binding unread. The coverage image sets its view to `D2Array` explicitly, as a one-layer texture would otherwise get a `D2` view | No uniform-array fallback; S-C5 does not fire. Proven by the GPU tests (§4) |
| V-5 | Tests give the client changed catalog files through a temporary assets root whose other entries link to the shipped ones (`battle_harness::root_with_two_rally_slots`, `creep_gpu_tests::creep_root`); `sim_core` tests copy the catalog directory (`faction_derivation_tests::Bundle`) | P-9 uses a temporary root (`two_looks_root`); P-1 and P-7 use the same patterns (`root_with_catalog_files`, `Bundle`) |
| V-6 | `minimap.ron`'s `creep_color` and `creep_mix` are read by `minimap/style.rs` (validation), `minimap/render.rs` (the uniform's `creep` vec4) and `creep_gpu_tests.rs` (the expected tint) | All three now read the look's `minimap_color` and `minimap_mix` (D-1) |

Two further facts found while building:
- The client tests that give a faction without a creep look a creep source in memory
  (`creep_presentation_tests`, `sync_steady_state_tests`, `sync_allocation_count_tests`) and the GPU test that gives
  one on disk (`creep_gpu_tests::creep_root`) must also map that faction to a look, since start-up resolution (D-2)
  refuses a creep faction without one. In memory they use `CreepLooks::map_faction` (the harness's
  `draw_unlooked_creep_in_the_shipped_look`); on disk `creep_root` names the shipped look in the hall's faction row.
  The frames are unchanged: the faction is drawn in the one shipped look as before.
- `checksum/encoding.rs`'s `fields!` macro destructures every field, so the two new unhashed fields
  (`CreepSourceState::faction`, `RecessionPatch::faction`) are listed in its `unhashed { .. }` clauses. No byte is
  encoded differently (the plan's "not edited" means no hashing change; recorded in the plan's As built).

## 2. Base callgrind (WP0, for S-C2)

Driver: `~/scratch/creep-build/cgdriver/run_cg.sh <tree> <name>`, adapted from `~/scratch/range-build/cgdriver`
(each tree's own throughput bench, one row by `CG_ROW`, its warm ticks, then 0 or 300 measured ticks; Ir per tick =
(Ir at 300 − Ir at 0) / 300; release profile). Base tree: `f66a3102` (worktree `~/scratch/creep-build/base-tree`).

| Row | Ir at 0 | Ir at 300 | Ir per tick | Checksum at 300 |
|---|---:|---:|---:|---|
| `64x64, 400` | 209,189,899 | 26,222,458,227 | 86.711 M | `1737a24e5ec44ac0` |
| `creep` (64x64, 6 creep sources) | 31,246,625,177 | 61,627,359,068 | 101.269 M | `8929b7bd75fd754b` |
