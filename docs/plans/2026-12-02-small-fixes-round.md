# Notes: Small Fixes Round (B-148, B-132, B-248, B-249) and Triage of Other Open Rows

**Status:** short notes under charter §6 (single-cause fixes with obvious tests), written 2026-12-02 by a planning
agent and committed by the orchestrator against `main` `d99ebdcf`. Each note is the amendment its owning plan
receives; the implementing agent appends a one-line pointer to this file in that plan. None touches a file
`horizon-fix` changes (`git diff --name-only main...horizon-fix`: `target_acquisition.rs`, `movement_rules.ron`,
`entity.rs`, `world/commands.rs`, the checksum code, goldens, `movement/**`, `sim_map/navmesh`). Every 5.0.14
citation is from SC2GameData `5444e12f13` under `~/scratch/combat_wp3_data/<layer>/` and
`~/scratch/minimap/plan/sc2data/`.

## N-1. B-148: `Masked` not checked when placing (plan `2026-11-19-footprint-flags`, D-6) — close, not a difference

- 5.0.14 refuses `Masked` in every footprint Check (core Footprint:3–17); SC2Mapster *Data/Footprints* defines
  `Masked` as "is the terrain explored or not". But melee maps have no black mask: all terrain is revealed at game
  start (Liquipedia *Fog of War*; the black mask is a custom-map option, SC2Mapster *Map Properties*). So `Masked` is
  never set in a match, and our `check_flags` already treats Unexplored as not visible for `Fogged`.
- **Change:** no rule. One sentence in `check_flags`'s doc saying this. `DESIGN.md` B-148 → closed, not a
  difference, with the sources.
- **Test** (`crates/sim_core/tests/footprint_flag_tests.rs`): `an_unexplored_site_is_refused_only_by_fogged` — at
  tick 0 a 3×3 structure on an `Unexplored` cell is admitted; a crawler on the same kind of cell is refused with
  `FlaggedSite { flag: Fogged, .. }`.
- Goldens: none. Size XS.
- **Built** (branch `small-fixes-1`): the doc sentence, the test and the closed B-148 row. The simulation starts
  every cell `Fogged` and never returns one to `Unexplored`, so no match holds an unexplored cell; the test builds that
  state by hand through the public vision map, and the B-148 record says so.

## N-2. B-132: an area seen in part is cut along whole fog cells (plans `2026-11-09-effect-visualization` WP10, `2026-11-17-effect-snapshot-identity` WP6)

- **Cause.** `effects/areas.rs` `area_sight` cuts the area with one half-plane past the farthest corner of any unseen
  cell (correct, fail-closed), so along an axis-aligned fog edge the cut is axis-aligned; it is drawn with the look's
  own `clip_feather` (`decal_table.rs` `with_fog`), a hard ruled line.
- **Change:** a presentation value `fog_cut_feather` (world units, `assets/catalog/effects.ron` global section,
  start about 0.6, set in the look review). When a fog window applies, `with_fog` and the decal path use it for that
  end and move the drawn end inward by `CLIP_FEATHER_OUTSIDE × fog_cut_feather`, so the whole fade lies on the seen
  side and fail-closed E1-3 still holds. Same for the sprites and particles the area lays (the `LineClip` users in
  `areas.rs`). Fix `CUT_MARGIN`'s doc.
- **Tests:** a unit test that the moved window never passes the threshold; `area_link_gpu_tests.rs` partly-seen
  subject: no lit pixel in an unseen cell (existing), and no step above 24/255 between neighbouring pixels across the
  cut. A radv capture for the look review.
- Goldens: none. Size S. If the fog-of-war presentation plan's soft fog edge lands first, match its edge width.
- **Built** (branch `small-fixes-1`): `fog_cut_feather: 0.6` at the top level of `effects.ron`; `EffectRuntime::set_fog_cut`
  carries it per effect (`fog_feather`, 0 for shots and beams, which keep their cut); `runtime::with_fog`, `fog_window`
  and `decal_window` move the fog window's ends inward by `CLIP_FEATHER_OUTSIDE × fog_cut_feather` and give the decals
  that feather. The GPU subject averages the look's change over five paths across the cut, so the look's own texture
  evens out: 18.4 levels at most on radv, 28 with a near-zero feather (the ruled cut). Edge width set independently of
  `fog-wp1`'s 1.0-cell soft edge (not on `main` yet); the look review may match it. Capture:
  `~/scratch/small-fixes-1/fog_cut_hard_vs_soft_radv.png`.
- **Amendment (B-329, branch `al-flake`).** The measure above was ill-posed in two ways, and the subject failed
  under load with a step of 25 levels. (1) The paths ran 1.2 world units onto the seen side, past the fade's end
  (about 0.65), so the step limit also judged the look's own texture at full strength: the failing step lay 0.91 units
  in, not at the cut. (2) Each shot settled for 0.6 s of `Time<Virtual>` and then waited, with the clock still
  running, for the GPU to go idle, so under load the storm was pictured later, at another texture phase. Change:
  each path now ends 0.15 world units (the cut's 0.05 margin and anti-aliasing) past the end of the shipped
  `fog_cut_feather`'s fade, read from the effect vocabulary; and every measured shot stops `Time<Virtual>` once
  its 0.6 s are up, waits for the GPU with the clock stopped, and restarts it once the picture is written. The bar
  (24 levels) is unchanged. On radv: 9.6 levels with the shipped feather, 26.3 with a feather of 0.02 (the ruled
  cut still fails).

## N-3. B-248: attack alert raised by the visual event, not by damage (plan `2026-12-01-minimap`, D-11/D-13)

- `PlayerView` is the wrong carrier (written once per frame at the world's current tick, ahead of the presented
  tick); the per-tick snapshot queue is right.
- **Change:**
  - `sim_types/src/snapshot.rs`: `RenderSnapshot::struck: Vec<EntityId>` (`#[serde(default,
    skip_serializing_if = "Vec::is_empty")]`): entities whose shields or life took damage this tick, sorted, any owner;
    frames without damage keep their bytes.
  - `sim_core/src/world/snapshot.rs`: push ids with `ticks_since_last_damage == 0`. `world.rs`
    `reap_dead_and_emit_shatter`: entities reaped on their damage tick go into a retained per-tick buffer and are
    merged, so a one-hit kill still alerts.
  - `client/src/battle_pipeline/timeline.rs`: `stage_events` also queues `(generation, tick, id)` into a retained
    `pending_struck`; `pop_presented_struck()`; listed in `retained_buffers`.
  - `client/src/minimap/mod.rs` `collect_alerts`: alerts and the struck flash driven from `pop_presented_struck`
    (own bubbles only); drop the `strike_ends` path; update `alerts.rs`'s "Time" paragraph.
- **5.0.14:** core AlertData:22–35, :93–115; core GameUIData:654–656 (`UnitDamageFlashDuration`,
  `UnitDamageNotificationCooldown`, `UnitDamageNotificationDelay`).
- **Tests:** `snapshot_output_tests.rs` (projectile target listed on arrival, not launch; DoT target on each damaging
  tick; first-hit kill listed on its death tick; undamaged frame byte-identical); `minimap_tests.rs` (alert on the
  presented arrival tick; DoT alerts); `sync_steady_state_tests` M-S1 sees the new deque.
- Goldens: none (`struck` unhashed, derived); prove with `snapshot_serialization`'s recorded frames. Size S–M.
- **As built** (branch `small-fixes-2`): as written, with these details.
  - The reaped buffer is `PresentationWorkspace::struck_reaped`, filled in `reap_transport_groups` (the one place a
    dead entity leaves the map; `reap_dead_and_emit_shatter` calls it) and merged, sorted and deduplicated, by the
    snapshot writer.
  - The timeline queues a `PresentedStrike { generation, tick, entity, owner, at, structure }`, not a bare
    `(generation, tick, id)`: the owner, position and footprint flag are read when the tick is staged, from that
    tick's bubbles or, for an entity reaped on its damage tick, from the previous tick's. At presentation time the
    reaped entity is in no presented bubble, so a lookup then could not place a one-hit kill.
  - An alert and the flash take the strike's own damage tick (equal to the presented tick at normal speed; at high
    speed each tick keeps its own). `collect_alerts` drains the queue on every frame, also with no viewer or style.
  - `minimap_tests` M-8 strikes are now real damage (`Harness::damage`: a fresh opposing soldier attacks the target
    and is killed after its first hit), and its ping and window timers run from the newest alert. New:
    `m8_a_projectile_alerts_on_its_arrival_tick`, `m8_damage_over_time_alerts_and_refreshes_the_flash_on_each_damaging_tick`,
    the timeline unit test `struck_entities_wait_for_their_tick_and_a_reaped_one_keeps_its_last_bubble`, four
    `snapshot_output_tests` and the struck case in `snapshot_serialization`. M-S1's strike is real damage too and
    asserts `frames.pending_struck` is listed.
  - Package-gate follow-up: with no reader (the sandbox profile has no minimap) the struck queue grew without
    bound (`broodlings_cycling…`, `hangar_members_cycling…` saw `frames.pending_struck` grow), so staging now drops
    the entries of ticks already presented. And a ping's ring starts on the presented tick that first shows it
    (`record_strike` takes `(damage tick, shown tick)`): a frame presenting a tick past the damage's drew the ring
    one tick into its fade, which G-5's first-frame colour check missed (a real race, not a flake). The alert and
    the flash keep the damage tick.

## N-4. B-249: selected units' queued order paths not drawn (plan `2026-12-01-minimap`, D-12)

- **Change** (two commits):
  1. `sim_types/src/player_view.rs`: `OrderPathView { entity, index: u8, kind: OrderPathKind, point: [f32; 2] }`,
     `OrderPathKind = Move | Attack | Other`; `PlayerView::order_paths` sorted by `(entity, index)`.
     `sim_core/src/player_view.rs`, viewer's own entities, each queued order with a place, front first: `Move` /
     `AttackMove` → its point; `AttackTarget` / `Follow` / `LoadUnit` → the unit's position only if a generalised
     `waypoint_shown_to` passes (no enemy in fog leaks); `Harvest` → the node; `Build` → the site.
  2. Client: `battle_input/order_path_marker.rs` (pooled line and reticle, after `rally_marker.rs`; first segment
     from the presented bubble position; selected own units only); `minimap/marks.rs` `push_order_paths` after
     `push_rallies`; `order_path_px` and colours in `minimap.ron`.
- **5.0.14:** core AbilData `CAbilMove` OrderArray 0 green (:534–539); `CAbilAttack` red (:121–126); `CAbil` default
  green (:25–30); core GameUIData:533–544 `DefaultPath*` (world width 0.15, minimap 6 px). The multi-unit fade
  (`WayPointMultiUnitFadePoint`, `…FadeAlpha`) is recorded as a detail difference. Shown always while selected
  (**verify** against Shift-only).
- **Tests:** player-view test (queued Move, AttackMove, AttackTarget on a visible enemy published; a fogged enemy
  target omitted; other players' units never listed); `minimap_tests` (two queued moves → two segments; unselected →
  none); `sync_steady_state_tests` (pool and list); a `rally_gpu_tests`-style child shows green pixels along a path.
- Goldens: none (`PlayerView` unhashed); `world_api_surface_tests` field list may grow. Size M.
- **As built** (branch `small-fixes-2`, two commits): as written, with these details.
  - `OrderPathView::index` is the order's position in the unit's queue (0 the order being carried out); orders
    without a place, or on a unit the viewer is not shown, are skipped, so indices may skip, as rally indices do.
    `waypoint_shown_to` now delegates to `unit_shown_to(viewer, unit)`, which the order paths use. A unit-aimed
    order's point is the unit's position (`waypoint_point`); a build's is its site's centre (`site_of`). Orders the
    note does not name (`Construct`, `Load`, `CastAbility`, …) are not listed. `order_paths` is skipped from the
    RON when empty.
  - World marker: `battle_input/order_path_marker.rs`, a pool like the rally marker's; green (`CAbilMove`, `CAbil`
    default) and red (`CAbilAttack`) are constants there with their sources, the line 0.15 wide
    (`DefaultPathLineWidth World`), the reticle 1.6 as the rally's. `rally_marker::ground_line` takes the width.
  - Minimap: `order_path_colors: (move, attack, other)` and `order_path_px: 1.0` in `minimap.ron` (5.0.14's minimap
    width 6 is for a tiled texture; drawn 1 px as the rally lines). `hud.view.order_paths` is listed in the HUD
    model's retained buffers.
  - **Verify** (Shift-only): not verified, no source at hand; paths are shown whenever the unit is selected, recorded
    in B-249's row with the fade and texture differences.
  - Tests: `player_view_tests::the_viewers_queued_orders_are_published_and_a_fogged_target_is_not`, the
    `order_paths` RON test in `sim_types`, `minimap_tests` M-15 (two queued moves → two green segments; unselected →
    none) and M-10's worker case (its only lines are its order path) and M-3's bad `order_path_px`,
    `sync_steady_state_tests::a_selected_units_order_path_keeps_its_pool_and_list`, and the new
    `order_path_gpu_tests` (radv 2026-12-02: reticle 131 of 900 pixels changed, 130 green; chain 88 changed, all
    green; deselected 0 and 0), catalogued in `crates/gate/suites.ron` with an "order path display" rule.

## N-5. CI-1: the disk-budget step fails on a cold cache

`.github/workflows/ci.yml`'s "Disk budget before the test build" runs a bare `du -sh target` under `bash -e`; on a
cache miss it exits 1 (run 46834855101, `96b3f031`, shards 1 and 2). Guarded like the disk report step. Recorded
in B-262's row. Built at once (CI red on `main`).

## Triage of the other rows checked

| Row | Verdict |
|---|---|
| B-221 (follow → attack within `FollowAcquireRange` 6) | Small, but waits for Horizon's merge (`target_acquisition.rs`, `movement_rules.ron`) |
| B-178, B-181 (`Slowing`, `NoDeceleration`) | Move fights and goldens and live in `movement/locomotion*`: a full plan after Horizon |
| B-196 (worker sent to an extractor under construction) | Several mechanics incl. `SuppressCollision` (contact solver): a plan after Horizon |
| B-177 (Lurker spine search `CliffLevelGE1`) | Blocked on which of our positions is level 0; owner question filed when scheduled, default "not over abyss" |
| B-223 (Battlecruiser move flag) | No Battlecruiser analogue in the catalog; dormant |
| B-133 | Already fixed on `main` (`d5449de9`, `739ca6ea`) |
| B-262 | No new flake captured; on the next "red only by flaky target" run, download its `gate-logs-shard-N` artifact and read the failing child |

## Rounds (at most two building agents; none touches Horizon's files)

1. N-5 at once; N-1 with N-2 (records and test; client effects only).
2. N-3 alone (shares `minimap/mod.rs` with N-4).
3. N-4.
Every round edits `DESIGN.md` §4: rebase onto the newest `main` before each merge.

## Amendment 1 (orchestrator's triage, 2026-12-07): N-6, CI-2, and B-262's first captured flakes

Written against `main` `001dd12a`. Figures from `gh` on the 30 newest `ci.yml` runs on `main` (runs 47581081303 to
47707199560, 2026-12-05 to 2026-12-06), kept in `~/scratch/triage1207/ci/` (not committed).

### N-6. CI-2: the native determinism jobs run out of their 30 minutes

**What is wrong.** `determinism-native` (`.github/workflows/ci.yml`, `timeout-minutes: 30`) runs the debug test
suites of `sim_types`, `sim_map` and `sim_core`, then the release golden replay. On the 30 runs, 58 of the 90 native
jobs were cancelled at 30 minutes, every one inside "Test simulation crates (debug profile)", so the release replay
never ran: Windows x86_64 27 of 30, Linux x86_64 19, macOS ARM64 12. 29 of the 30 runs had at least one. The jobs
that passed took 21 to 27 min (Linux, mean 22.9), 26 to 29 (macOS, 27.4) and 29 (Windows, all three). Older runs
(2026-12-04) show the same on Windows. The charter's determinism claim (§3.1, "in debug and release") is unchecked
on the platforms where it matters most, and `main` is red on every push for a reason that is not a defect.

**What changes.** `determinism-native`'s `timeout-minutes` 30 → 60. One line of CI configuration; no code, data or
golden. The step list stays: the debug suites are the per-platform proof of every simulation test, not only of the
golden replay.

**Alternative considered.** Running only `golden_replay_tests` in debug would shorten the job to minutes, but drops
the per-platform run of every other simulation test, a scope cut the charter's tag (`[CI: determinism jobs]`) does
not ask for. Recorded here so it can be taken if runner minutes ever matter.

**How it is tested.** The next push to `main`: all three native determinism jobs finish (success, not cancelled)
and their "Replay golden fixture (release profile)" step runs. The implementation agent records CI-2 in B-262's row
beside CI-1, with the first green run's number.

### B-262: the gate's diagnostics captured eight flakes

The failure printout of `d96925eb` worked: eight shards in the 30 runs were "red only by flaky target", each with
its panic in the job log. Every one is a GPU child on lavapipe.

| Target, test | Runs | Failure |
|---|---|---|
| `attack_snapshot_gpu_tests`, `a_remembered_structure_is_drawn_dimmed_on_the_real_shader` (`:696`) | 47589585087, 47592469130, 47633431947, 47656771861 | "0.219 of the ground's change shows through the image: not opaque"; all 12,100 footprint pixels changed, chroma 5.00 against 29.87. **The same figures on four runs** |
| `concealment_gpu_tests`, `an_undetected_burrowed_enemy_changes_no_pixel` (`:163`) | 47638582647, 47667231459 | "the undetected burrowed enemy changed 5929 pixels of its patch": the empty shot differs from both later shots in every patch pixel (largest 225 and 219). **The same figures twice** |
| `order_path_gpu_tests`, `a_selected_units_order_path_is_drawn_green_and_hidden_when_deselected` (`:185`) | 47630330178 | "most of the reticle's changed pixels are green: 134 of 900": every reticle and chain pixel changed, also in the deselected shot |
| `skirmish_match_tests`, two windowed children | 47693747529 | Both "did not finish within 300 s", the slowest phase after the last log record |

**Reading.** The first three are not noise near a bound: each failing run differs from its reference shot in every
pixel of the patch, and the two that recur repeat their figures exactly. That points to a discrete race in which
frame a shot reads (a whole frame from a different state, for example one before the scene, the fog or the camera
settled), not to a threshold. The 300 s timeouts are a separate, load-shaped case.

**Next step (not built here).** A diagnosis package, test infrastructure only (`crates/client/tests/`): reproduce
on lavapipe with `SPACE_SCUFFLE_GPU_TEST_DRIVER=lavapipe` under load, save the three shots of a failing child, and
find which shot is the odd one and why. The fix is a short note once the cause is shown; no threshold is widened
before then (charter §1.2).

## Amendment 2 (B-262 diagnosis, 2026-12-07): the first shot was taken before its pipelines compiled

Written against `main` `6ada1b00`. A short note (charter §6): a single cause, test infrastructure only, with the
evidence below. Runs and shots are kept in `~/scratch/b262-flakes/` (not committed).

**Cause.** Bevy compiles render pipelines on worker threads, and a frame whose pipeline for some draw is still
compiling is drawn without that draw; a material's pipeline is asked for only once its textures are loaded and
prepared. The pixel children of `concealment_gpu_tests`, `order_path_gpu_tests` and `attack_snapshot_gpu_tests`
took their first shot a fixed handful of frames after boot (frame 10 of the concealment child), counting frames
but never asking whether the renderer had compiled what the scene needs. On a loaded lavapipe runner some of the
skirmish's pipelines are still compiling then, so the first shot shows the scene with whole layers missing and the
later shots the full scene: the reference shot differs from the others in every pixel of the patch, and since a
missing layer is drawn the same way every time, the figures repeat exactly. Effect lab GPU tests met the same race
for the lab's ground (B-287); the battle children `stance_gpu_tests`, `status_gpu_tests`, `weapon_battle_gpu_tests`
and `area_link_gpu_tests` already wait for the renderer to be idle, the failing ones did not.

**Shown.**
- 16 runs of `concealment_gpu_tests` on lavapipe as CI runs it (`--test-threads=1`,
  `SPACE_SCUFFLE_GPU_TEST_DRIVER=lavapipe`, Xvfb), one CPU each, four at once, with the child writing the render
  world's pipeline status at each shot: in 3 of them shot 0 was taken while pipelines were still compiling (21, 26
  and 27 of the 28 the scene settles at, against 28 in the other 13). In the run at 21, the resource nodes' crystal
  sprites are missing from the empty shot and present in the later ones (1,385 pixels of the frame differ from the
  burrowed shot, against 726 in a normal run); the patch itself happened to be ground already drawn, so it passed.
- CI's figures are those of a reference shot without the ground. The concealment patch's ground has channels of
  101 to 228 in every pixel (228 in the brightest); drawn instead as the near-black backdrop it changes all 5,929
  pixels, the largest by 225 against the burrowed shot and 219 against the unconcealed one (whose brightest
  channel is 221): CI's exact figures. The order path's unselected shot likewise changed "every reticle and chain
  pixel", also against the deselected shot, and the remembered structure's first shot all 12,100 footprint pixels.

**What changes (test only).** A new support module, `crates/client/tests/support/shot_ready.rs`, counts the
main-world frames in a row in which the scene can be drawn whole: the client's render-world idle counter
(`effects::lab::driver::track_render_idle`, in `RenderSet::Cleanup` as the lab registers it) has seen 8 render
frames in a row with no pipeline waiting, and every authored map sprite the battle loads from disk
(`MapPresentation::sprite_images`, the images the client's own frame-limit capture waits for) is loaded. A shot is
taken only after 8 such frames, besides each child's own settling frames; a frame that is not ready restarts the
settling count, as the fog's fade already did. Applied to every windowed pixel child that settles a fixed number of
frames before a shot: `attack_snapshot_gpu_tests` (both pixel children), `concealment_gpu_tests`,
`order_path_gpu_tests`, and, with the same race though not yet seen failing, `rally_gpu_tests`,
`mode_atlas_gpu_tests`, `creep_gpu_tests` and `fog_of_war_gpu_tests` (both children). No threshold, tolerance or
assertion changes; no retry.

**Not covered.** `minimap_gpu_tests` reads the minimap texture back before its one window shot and compares no
shots of the scene with each other; `skirmish_match_tests`' two 300 s timeouts (run 47693747529, both children
stuck after their last log record) are a separate, load-shaped case and stay open under B-262.

**How it is tested.** On lavapipe in CI's environment, four targets at once pinned to four CPUs of the loaded shared
VM: `attack_snapshot_gpu_tests` 4 runs (12 parents), `concealment_gpu_tests` 7, `order_path_gpu_tests` 7,
`rally_gpu_tests`, `mode_atlas_gpu_tests` and `fog_of_war_gpu_tests` (2 parents) passed. The concealment child's
first shot now falls on frames 23 to 33 instead of frame 10. `creep_gpu_tests`' two children hit the harness's 300 s
limit there at about 1.5 s a frame, with the scene ready from frame 25 on and the readiness never waited for again
(a temporary trace of `ShotReadiness`), so the limit is the host's load, not the wait; unpinned they pass. The gate's
package tier runs every changed target on the physical GPU. The proof against regression is the next 30 main CI
runs: none of the three shot flakes may recur.

## Amendment 3 (triage, 2026-12-07): B-262's `skirmish_match_tests` timeouts — make the stall speak first

Written against `main` `9e8ab426`. A short note (charter §6): test infrastructure only, `crates/client/tests/`, no
simulation, client, data or golden change. The CI data were read with `gh` (read-only) into
`~/scratch/triage1207/ci/` and `~/scratch/triage1207b/art/` (the run's `gate-logs-shard-2` artifact; not committed).

**What is known.** In run 47693747529 (`main`, shard 2/3, lavapipe under Xvfb) both windowed children of
`client/skirmish_match_tests` ran into the harness's 300 s limit while running at once (the target's
`test_threads: Some(2)`, `crates/gate/suites.ron:242`; the children started 80 s apart and overlapped for
about 220 s): `windowed skirmish` 301.21 s and `windowed construction look` 301.35 s, both `exit=124`. Each child's
last line was the pilot's `tick 5: Foundation`, and the harness's phases put 300.7 s and 301.0 s "after the last log
record". In the same artifact's ledgers the same children took 43.6 s to 44.3 s and 49.1 s to 56.8 s after that
record in passing runs, and the target passed alone at once on the gate's rerun (120 s for the whole target). The
creep children of the same shard ran 215 s and 220 s, not near their limit. So the children fall silent for their
whole working life, the staging and the two screenshots (`skirmish_match_tests.rs` `stage_construction`,
`capture_shots`, `capture_look_shots`), and nothing in the log can tell a slow child from a stuck one.

**Hypotheses (none shown).**
- **H1, a load-shaped slowdown.** Two whole lavapipe clients on CI's four CPUs, slowed by about 7× at once. The
  local runs of Amendment 2 saw creep children at about 1.5 s a frame under load. Against it: the creep children
  of the same shard were not slowed, and one executable runs at a time on CI.
- **H2, a lost screenshot request.** Both children wait for `ScreenshotCaptured` with `capture.pending` set
  (`skirmish_match_tests.rs:640`, `:659`, `:1008`, `:1033`) and, with `CHILD_FRAME_LIMIT` 100,000 (`:280`), only the
  harness's deadline ends a child that never receives it. Bevy 0.15.3 extracts a `Screenshot` entity on one frame
  only: `extract_screenshots` queries `Without<Capturing>` and inserts `Capturing` on it
  (`bevy_render-0.15.3/src/view/window/screenshot.rs:215`, `:251`), and `prepare_screenshots` skips an entity whose
  window has no surface in that frame (`:274`–`:277`) with only a `warn!` that the child's log level may hide.
  Such a request is never retried.
- **H3, a stalled frame.** The main or render thread blocks (surface acquire or present under Xvfb), so no system
  runs at all.

**What changes (test only).** A support module `crates/client/tests/support/child_heartbeat.rs`:
- a system in `First` stores the main-world frame count, and one in the render world's `RenderSet::Cleanup` the
  render frame count, each in an `AtomicU64`; the child stores its staging phase and, while a screenshot is pending,
  the frame on which it was requested, in atomics the module exposes;
- a plain `std::thread` started by `install` prints one line to stderr every 10 s of wall time:
  `heartbeat: <s> s, main frame <n>, render frame <m>, phase <name>, screenshot pending since frame <k> | none`,
  and the number of `Screenshot` entities with and without `Capturing` (sampled by the `First` system). The thread
  reads atomics only, so it prints while either Bevy thread is blocked;
- `windowed_skirmish_child` and `windowed_construction_look_child` install it. Their `Staging` writes the phase
  and their capture systems the pending frame.

The three hypotheses then read off the last lines of a timed-out child: frames advancing slowly (H1), frames
advancing with one screenshot pending since a fixed frame and its entity marked `Capturing` (H2), or frame counts
frozen while the wall clock runs (H3). The module formats the line in a pure function,
with a test in the target for its phase names and the `none` case. No threshold, limit, `test_threads` or
assertion changes, and no retry: the cure is a later note once a cause is shown (Amendment 1's rule).

**Reproduction attempt (same package).** On the shared VM, `SPACE_SCUFFLE_GPU_TEST_DRIVER=lavapipe` under Xvfb,
the target alone with `--test-threads=2`, pinned to four CPUs (`taskset -c 0-3`) as CI's runner, 20 runs in a
row, under `flock ~/scratch/gate.lock`; logs under `~/scratch/b262-skirmish/`. A stall seen locally is diagnosed
from its heartbeat in the same package; none seen is recorded with the 20 runs' heartbeat spans (frames per second
of each child after `Foundation`).

**If H2 is shown** (for the follow-up note, not built here): the capture systems re-request a screenshot that
has produced nothing within a bounded number of rendered frames, despawning the stale entity, and the same helper
is offered to the other children that call `Screenshot::primary_window` (15 targets). **If H1:** the target's
`test_threads` falls to 1 with the measured cost, the remedy `crates/gate/suites.ron` already names for lavapipe
children that run at once. **If H3:** a Bevy or Mesa defect, recorded with its stack (the harness can add a
`gdb -batch` thread dump at the deadline where `gdb` exists).

**How it is tested.** The new line test; `client/skirmish_match_tests` passes on the physical GPU (package tier)
and on lavapipe in CI's environment with the heartbeat lines in each child's log; `cargo gate quick`. B-262's row
in `DESIGN.md` §4 names this amendment for the `skirmish_match_tests` half. The proof is the next timeout on CI:
its child log carries the heartbeat, and the follow-up note is written from it.

**Outcome (built 2026-12-07, branch `b262-heartbeat`).** The heartbeat is built as written, with one field added
(below). The skirmish children do not use Amendment 2's `shot_ready.rs`; they shoot after their own staging, and
the stall is not in the shot.

- *Reproduced.* 20 runs of the target on lavapipe in CI's environment (`SPACE_SCUFFLE_GPU_TEST_DRIVER=lavapipe`,
  Xvfb, `--test-threads=2`, pinned to four CPUs with `taskset -c 32-35`, the four the user slice may use, under
  `flock ~/scratch/gate.lock`; logs and each child's whole log in `~/scratch/b262-skirmish/`). Run 2 is void: the
  test binary was replaced under it, so the parent could not re-execute itself. Of the other 19 runs (38 children),
  4 timed out (runs 5, 7, 13 and 19), 7 children in all; in runs 5, 7 and 19 both children of the run stalled, as on
  CI. Every stalled child had logged `pilot: tick 5: Foundation` and then nothing but heartbeats until the
  deadline.
- *Not H1, H2 or H3.* In every stalled child the frames kept coming (1.0 to 1.6 main frames a second, render frames
  one behind), no screenshot was pending and no `Screenshot` entity existed, and the staging phase stayed at
  `await foundation` from its first lines to the deadline: the child never reached a shot. The passing children
  reached `pilot: tick 90: Done` about 10 s after `Foundation`.
- *Shown: the pilot's Resume click is lost.* A field was added to the line, the battle's last published tick and
  whether its clock is paused (`battle tick <t> paused | running`), and the reproduction was rerun with it until a
  stall (`~/scratch/b262-skirmish/diag/`, run 2). Both stalled children read `battle tick 5 paused` from before the
  pilot's `Resume` to the deadline; in the passing run the clock read `running` at ticks 40 and 65 after `Resume`.
  The staging stops the clock once the funded bank is published (`FundPublishing` → `AwaitFoundation`), the pilot's
  `Resume` stage clicks the HUD's pause button to start it again, and the foundation, and so the pilot's `Done` and
  the staging's shots, need the clock running. Nothing restarts it, so the child waits until the harness's deadline.
- *Why the click is lost (mechanism, read from the code and the frame times).* The pause button is the only egui
  widget the pilot clicks; the rest of its input is world clicks and keys. The pilot sends the button's press and
  its release on consecutive frames, bevy_egui 0.33 stamps egui's input with `Time<Real>` (`input.rs:783`, `:808`),
  and egui 0.31 counts a release as a click only if it comes within `max_click_duration`, 0.8 s, of the press
  (`input_state/mod.rs:44`, `:1271`). A frame longer than 0.8 s therefore turns the click into a long press that
  toggles nothing. Around the `Resume` line the stalled children ran 0.77 to 2.0 s a frame (ten-second averages from
  the heartbeat); the passing children 0.43 to 0.71 s, except three at 0.83 to 1.0 s whose one release frame was
  evidently shorter than the average. Two lavapipe clients on four loaded CPUs are what pushes the frame past
  0.8 s, which is why both children of a run tend to stall together.

**Decision.** The cause is none of the three this note planned a cure for, so no cure is built here: no threshold,
limit, `test_threads`, assertion or retry changed. The heartbeat is landed with the added field, the diagnostic CI
needs. The cure is a follow-up note: the pilot's click on an egui widget must not depend on frame time, for example
by sending the press and the release within one frame, or by confirming that the clock is running (the HUD's
button caption or `LabState::battle_paused`) before leaving `Resume`. Lowering `test_threads` to 1 (the H1 cure)
would only make the long frame rarer.

**Tested.** `the_heartbeat_names_each_phase_and_the_pending_screenshot` (every `StagePhase` name; a paused clock with
a pending screenshot, and a running clock with none); the target passed on the physical GPU (radv) with the
heartbeat lines in each child's log; `cargo gate quick` and the package tier.

## Amendment 4 (orchestrator note, 2026-12-07): B-262's lost Resume click — a pilot's widget click must not depend on frame time

**What changes.** The skirmish test pilot's clicks on egui widgets (today only the HUD's pause button, at its
`Resume` stage) send the press and the release in the same frame, so egui's `max_click_duration` (0.8 s of
`Time<Real>`, Amendment 3) can never see a long press however slow the frame. After `Resume` the pilot does not
advance until the battle clock is observed running (`LabState::battle_paused` false, or the published tick moving);
if it is still paused after a bounded number of frames, the child fails at once with a message naming the lost
click, instead of waiting for the harness's 300 s deadline. No retry of the click, no threshold, limit or
`test_threads` change.

**Why.** Amendment 3's heartbeat showed the stall is the pilot's press and release landing more than 0.8 s apart on
a loaded lavapipe runner, so the click becomes a long press and the clock stays paused at tick 5. A click sent
within one frame is how a real click arrives; the running-clock check makes any future lost input fail loudly and
early (charter §1.1, no silent failures) instead of as an anonymous timeout.

**How it is tested.** A unit test of the pilot's input step: one frame carries both the press and the release for a
widget click. A test that a pilot whose clock stays paused after `Resume` fails with the named message within the
bound. The reproduction of Amendment 3 (lavapipe, Xvfb, `--test-threads=2`, `taskset -c 32-35`, 20 runs under
`flock ~/scratch/gate.lock`) must show no stall; then the package tier. B-262's row: the skirmish timeouts fixed by
this amendment if the reproduction is clean; the row then closes unless CI shows a new flake within the next 30 runs
of `main`.

**Outcome (built 2026-12-07, branch `b262-click`).** Built as written, in
`crates/client/tests/support/skirmish_pilot.rs`:

- *One-frame widget clicks.* `Pilot::click_widget` moves the cursor on one frame and sends the press and the release
  together on the next (`Step::WidgetClick`). It serves both of the pilot's egui widget clicks: the pause button at
  `Resume` and, in the whole-match test, the speed button at `Speed` (also an egui button, so the same limit applied
  to it; this note named only the pause button). The pilot's world clicks and keys are unchanged.
- *The clock must be seen running.* After its `Resume` click the pilot stays at `Resume` until the HUD's published
  tick moves past the tick the click was planned on (the pilot may not read `LabState`, so it reads the tick, as a
  player reads the clock). `ClockWatch` calls the click lost once the tick has stood still for both
  `RESUME_MIN_FRAMES` (8) frames and `RESUME_GRACE` (1 s, 25 ticks at the slowest speed) of Bevy's `Time`, the
  time the battle driver itself advances by; the pilot then panics with `the Resume click was lost: the battle clock
  stayed paused at tick <t> for <n> frames (<ms> ms of frame time) after the pilot clicked the HUD's pause button`
  and its stage log. *Decision:* the bound is frames and frame time together, because a frame count alone cannot
  serve both a millisecond `radv` frame (a running clock needs about 40 of them for one tick) and a two-second
  `lavapipe` frame (8 frames of at most 250 ms of `Time` each fail a stalled child within about 16 s, not 300 s).
- *Other pilots.* The only other test that drives egui by synthetic input inside a windowed child,
  `battle_result_window_tests` (its exit button), already sends the press and the release in one frame, for the same
  reason. The headless `Harness` clicks (`battle_harness.rs`, `battle_hud_tests`, `battle_result_tests`,
  `editor_app_tests`) press and release on consecutive updates, but run with no renderer and frames far below 0.8 s;
  they are left as they are.

**Tested.** `a_widget_click_presses_and_releases_in_one_frame` (the cursor frame, then one frame with both halves);
`a_resume_click_that_never_starts_the_clock_is_lost_within_the_bound` (5 ms frames are lost after exactly 200
frames, 2 s frames after 8, and a moving tick is seen running at once; the message's wording);
`a_lost_resume_click_fails_the_pilot_by_name` (the headless match with every mouse button event dropped panics with
the message within the bound instead of leaving `Resume`); `a_match_is_won_through_real_input_alone` and
`a_staged_share_is_published_however_short_the_frame` pass with the new clicks. Amendment 3's reproduction (lavapipe,
Xvfb, `--test-threads=2`, `taskset -c 32-35`, 20 runs under `flock ~/scratch/gate.lock`; logs in
`~/scratch/b262-click/repro/`): 20 of 20 runs passed, all 40 children reached `pilot: tick 90: Done`, no stall and
no lost click (base: 4 of 19 runs, 7 of 38 children). Around `Resume` the children ran 0.42 to 1.25 s a frame, 8 of
the 40 above the 0.8 s that lost the click before. Then `cargo gate quick` and the package tier.
