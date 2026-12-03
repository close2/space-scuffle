# Plan: Fog of war presentation (three visibility states in the world, frozen remembered structures)

- **Date:** 2026-12-02
- **Owner's request (2026-12-02):** "actual fog of war (visualization, currently we just don't see them; also
  already discovered buildings need to stay 'visible' but locked to the state where it really was seen)".
- **Kind:** full plan (charter §6): a new presentation subsystem across several packages.
- **Simulation, checksum, schema, goldens, battle matrix:** unchanged. No file under `crates/sim_*`. Every fact the
  presentation needs is already published per viewer in `PlayerView` (`visibility`, `remembered_structures`,
  `attack_snapshots`, `revealed`, `attack_revealed`).
- **Bug numbers (next free at merge; B-265–B-276 are taken on `horizon-fix`):** B-277 remembered foundation drawn finished (F6), B-278 snapshot reads as a see-through ghost (F5), B-279 the world view shows no fog (F1). **Question:** Q0167 (filed).

---

## 1. What happens today (measured 2026-12-02 on `main` `96b3f031`, radv)

Evidence is in `~/scratch/fog-plan/`. It was rendered by the production client in Skirmish (the `Player` profile)
through the repo's own GPU tests with their keep variables: `attack_snapshot_gpu_tests` (G-8, P-17) and
`minimap_gpu_tests` (G-6). Both passed. G-8 reported a footprint of 12,100 px, 11,797 changed, and mean chroma
5.60 remembered against 29.81 live. `remembered_structure_tests` passed 7 of 7.

| # | Question | Finding | Evidence |
|---|---|---|---|
| F1 | (a) Is unexplored ground different from fogged ground and from visible ground in the world view? | **No. All three are drawn identically.** The enemy's start base was scouted, then fogged (the scout dead): a 400×120 px ground patch has mean grey 191.509 there, and 191.509 again when the base is visible, with 0 pixels differing. At tick 0 the unexplored map beyond the start base is drawn at full brightness. Only enemy units vanish. | `01_enemy_base_fogged_remembered.png`, `02_enemy_base_visible_live.png`, `06_fogged_vs_visible_side_by_side.png`, `04_skirmish_start_world_and_minimap.png` |
| F2 | Minimap | **The minimap does darken.** Visible is shown clear, fogged at 0.45 and unexplored at 0.85 toward black (`assets/catalog/minimap.ron` `fog_darkening`, plan `2026-12-01-minimap` D-4). The two views of the same moment disagree. | `05_minimap_fog_zoom.png` (same frame as 04) |
| F3 | (b) Are remembered enemy structures drawn at their last-seen state, frozen until seen again? | **Mostly yes.** `PlayerView::remembered_structures` (B-252) keeps type, owner, position, facing, stance, health and shield shares, and a foundation's progress as seen. A record is refreshed only from the viewer's own sight and dropped only when the viewer sees the spot or sees the structure itself (R-1 to R-5, R-9, R-10 green). The pool draws the image in the world and the minimap draws it as a square. | `01_…png` (the dome image at the base), `remembered_sim_tests.log` |
| F4 | Does a structure destroyed while unseen persist until the spot is re-scouted? | **Yes**, in the simulation and the view (R-3: damage and death in the fog change nothing, and seeing the spot drops the image on that tick). | `remembered_structure_tests.rs` R-3 |
| F5 | Is the look of the remembered image right? | **It reads as a ghost, not as a remembered building.** It is a translucent cool-grey bubble (`effects.ron` `attack_snapshot`: tint α 0.68, veil 0.4, matte 0.85, no shadow) standing on full-bright ground. In SC2 a snapshot is the "dimmed version of the unit left behind" (s2client-proto `DisplayType Snapshot`), an opaque model darkened like the fog around it. Without fogged ground the image is the only fog cue in the world. | `01_…png` |
| F6 | Is a remembered foundation drawn at its seen progress? | **Not fully (code reading; WP2 confirms it with a red test).** The view publishes `Constructing` and the seen progress (R-4). The pool's `still_lanes` (`battle_hud/attack_snapshots.rs`) always holds the first layer of the Idle clip, so the picture is the finished building's. The live path picks the Constructing layer of the progress (`flipbook_clock.rs` `construction_lanes`). Only the dome shell's build fill, which reads `anim_state`, keeps the progress. | code |
| F7 | Selection and targeting of a snapshot | Never picked, inspected, given bars or targeted. A right click on it is a ground order (`AttackSnapshotBubble` without `LiveBattleBubble`). This matches A1.2's verify-defaults; SC2 is not yet sourced (§2, Q0167). | `battle_hud/attack_snapshots.rs` doc, `battle_fog_tests.rs` |

**Mismatches between the docs and reality**

1. `DESIGN.md` §3, "Smog fog presentation: Working … Smog field driven by the player's vision". The smog is a
   unit-sourced fluid in a 28×22-unit window round the camera (`smog/mod.rs`). Vision affects it only in that hidden
   enemy bubbles inject no smog. There is no fog-of-war field, and the terrain is not shaded. The showcase row ("the
   battle shows fog only by hiding enemies, it does not shade terrain") is the accurate one.
2. The effect lab's fog take (`effects/lab/scene.rs` `FOG_VEIL_OPACITY`, `--fog-seen-from` help in
   `client_diagnostics`) says it darkens fogged ground to a quarter "as the battle terrain draws it
   (`terrain.wgsl`, `mix(0.25, 1.0, visible)`)". That branch runs only under `OVERLAY_FLAG_LOS`, which only the
   editor's LOS preview sets (`editor/los_preview.rs`). The battle never sets it.
3. `battle_hud/fog.rs` module doc: "an enemy structure disappears with sight (decision D-10)". This has been stale
   since B-252 (WP6).
4. The world and the minimap disagree on fog (F1 against F2).

## 2. What StarCraft II does (sources)

| ID | Source | What it gives |
|---|---|---|
| S1 | Blizzard, *Game Guide: Map Elements*, "Fog of War" (news.blizzard.com/en-us/article/4546768) [EXT] | "Dark areas have not yet been explored"; "the grayed-out areas … simply are not within sight range"; "terrain and structures can be seen through grayed-out areas"; "enemy troop movements and newly built structures remain concealed". **This gives three states: black, grey and clear**, and structures stay seen in grey. |
| S2 | s2client-proto `raw.proto` `DisplayType` [EXT, Blizzard] | `Snapshot = 2; // Dimmed version of unit left behind after entering fog of war`. For snapshots, health, shield and energy are "Not populated", so **no health is shown on a snapshot**. |
| S3 | 5.0.14 data, `liberty UnitData` (112 structures), `swarm` (58), `void` (14): `FogVisibility Snapshot`; `core UnitData:88` (destructibles) [DATA] | Every structure is remembered. Other units default to hidden. `Dimmed` (live but dimmed in fog) is used only for map zones (`InhibitorZoneBase` and others). |
| S4 | `core Shaders/MinimapTerrain.fx:83–89` (`~/scratch/minimap/plan/sc2data/`) [DATA] | Fog is a filtered texture and the colour is lerped toward black by `dot(fow, p_vFOWLevels)`. The levels are engine uniforms, not data. The world is assumed to use the same per-cell lerp [INF]. |
| S5 | Plan `2026-12-01-minimap` A1.2 S13 to S15; plan `2026-11-24-attacker-snapshot` S5, S7 [EXT, informal] | A snapshot "persists until the unit is revealed in sight again, or is discovered to be dead"; "they only appear in fog and on minimap". |
| S6 | Liquipedia *Fog of War* (search abstract only; the page returned HTTP 429) [EXT, **verify**] | "The player is unable to select such buildings while they remain under the Fog of War." |

## 3. Decisions

**D-1. One fog level per cell, from the view only.** A new client resource, `FogField`
(`crates/client/src/battle_pipeline/fog_field.rs`), holds one byte per map cell: the cell's target level from
`BattleFog::cell_states()`. It is rebuilt into a retained `Vec<u8>` only when `BattleFog`'s refill count moves.
`BattleFog` stays the single reader of `PlayerView` (its invariant: nothing beyond the view). The minimap's fog bytes
come from the same field (WP3), so the two views cannot disagree. Sandbox, editor and headless check have no
`BattleFog`, so no field exists and the shading is off (the truth is shown, as today).

**D-2. Three states, mapped onto the smog identity.** The fog is drawn as **smog lying on the land**, not as plain
black paint, so the art direction holds:
- **Visible:** clear. Nothing is added; the unit-driven fluid smog is unchanged.
- **Fogged (explored):** the ground is darkened and desaturated toward the smog's colour, with a thin, slowly
  drifting smog haze. Defaults: brightness 0.45, saturation 0.35, haze amplitude 0.06.
- **Unexplored:** dense smog, near black (S1 "dark areas"). Default: brightness ≤ 0.08, with a faint smog-tinted
  drift so it does not read as a hole in the world.

The haze is a time-animated, low-frequency 2D noise in the shader. It is presentation only, has no CPU cost, and
sits on no golden path. All numbers live in a new data file, `assets/catalog/fog_of_war.ron` (levels, tint,
saturation, haze amplitude, scale and speed, edge width, fade time). It is validated at load into a typed
`thiserror` error and read at run time (charter §3.3, C6). The values are an art choice (Q0020), reviewed in WP4.
Ordering is a hard rule checked by the loader: unexplored < fogged < visible in brightness.

**D-3. Soft edges.** The field is an `R8Unorm` texture sampled bilinearly with a `smoothstep` over `edge_width`
(default 0.75 cell), as S4's filtered texture. The fog reads as fog, not as the cell grid B-132 complains of.
The rule "nothing unseen is drawn" is not loosened. Enemy units, events and decals keep their per-cell `Visible`
test (`BattleFog::sees`). Only the ground's darkness is soft.

**D-4. Where the fog is applied.**
- The battle terrain: `terrain.wgsl` gains a `fog_of_war` term after lighting, imported from a new
  `shaders/fog_of_war.wgsl`. It sits behind a new flag, `OVERLAY_FLAG_FOG_OF_WAR`, kept apart from the editor's
  `OVERLAY_FLAG_LOS` and its hard-edged overlay channel, which stay for the LOS preview.
- Map billboards (resource nodes, watchtowers, `runtime_battle/scene.rs`): each billboard's material colour is
  multiplied by its cell's level. The material is written once per fog refill and only when the level changed. Each
  billboard owns one material, created at spawn.
- Snapshot images, attack and remembered (D-5).
- Units need nothing: another player's unit is drawn only in `Visible` cells, and one's own units carry their sight.
- Lasting effect decals in cells that later fog are out of scope (§7).

**D-5. A remembered structure is an opaque dimmed image, frozen.** This follows S2 ("dimmed version") and S1
("structures can be seen through grayed-out areas"):
- **Frozen (as last seen):** type and model, owner colour, position, facing, stance or mode (the atlas of its mode),
  and for a foundation the **Constructing layer of the seen progress** plus the dome's build fill (fixes F6, B-277).
  Health and shield shares stay in the record but **no bar is drawn** (S2: not populated for snapshots). There are
  no add-ons in the simulation (hook: when they come, the record's pose carries them).
- **Updates:** nothing while unseen. It is removed when its spot is seen (destroyed, cancelled, lifted, concealed) or
  when the structure is seen elsewhere; it is refreshed when seen again. All of this is the simulation's existing rule
  (Amendment 1 A1.4), unchanged.
- **Look:** the catalog's `defaults.snapshot` look is retuned. It becomes opaque (veil 0), keeps its matte, casts no
  shadow, and is darkened by the **fog level of its cell** through the same `fog_of_war` term, so the image sits
  in the fog at the fog's brightness. A light cool tint marks it as memory. One look serves attack and remembered
  images (S2 makes them the same thing). The look is data (`effects.ron`), and G-8 and P-17's bound "chroma ≤ share
  of live" still holds. B-278 records F5.

**D-6. A snapshot is not selected and not targeted (default, Q0167).** Today's behaviour is kept: it is never
picked, inspected or ordered at, and a right click is a ground order (S6, S2 [verify]). If the owner answers that
5.0.14 selects a snapshot (read-only card, last-seen state, no bars) or accepts an attack order on it, that becomes
its own package. It needs a picking path for `AttackSnapshotBubble` that never yields an `EntityId` to the command
path, and for orders a simulation rule.

**D-7. Fade.** A cell changing state eases to its new level over `fade_seconds` (default 0.25 s, an art choice;
SC2's visual fade is not in the data [**verify**]). The easing runs on the CPU over the retained bytes, only while
any cell is in transition. Each step is a pure function of (target, shown, dt), so with the battle paused the
picture is still. A revealing edge never shows more than the view: units are gated by `sees`, not by the eased
level.

**D-8. Upload without allocation.** The field's image asset is created once per session (`RENDER_WORLD` usage) and
never modified in the main world. A render-world system writes the extracted bytes (`clone_from` into a retained
buffer, as `minimap/render.rs` extracts its fog) into that `GpuImage`'s texture with `queue.write_texture`, only when
the field's generation moved. It carries a `// PERFORMANCE RATIONALE:` block (Why: the texture changes up to 25 times
a second, and re-adding an `Image` clones it; What: in-place texture writes from retained bytes; Trade-off: a
render-world system tied to the `GpuImage` layout).

**D-9. Creep hook.** The creep package (being planned) gets a documented seam. `fog_of_war.wgsl` is applied after
any ground layer, so fogged creep is darkened like ground. The creep a viewer sees in fogged cells must be the creep
it last saw, published per viewer in `PlayerView`, never the truth (the same rule as D-1; SC2's creep in fog is not
sourced here). `FogField` exposes the level per cell for a creep texture to be masked by. No creep code is written
here.

**D-10. Determinism boundary.** All knowledge is the simulation's (`PlayerView`). The client only maps states to
pixels, so no float flows back and no checksum moves. The fog field, fade and haze are client state, reset on a
session-generation change with `BattleFog`.

## 4. Work packages

Each package is red first: its new tests fail on its base for the stated reason, with logs under
`~/scratch/fog-of-war/<wp>/red/`. Each runs `cargo gate quick` plus its tests, then the verifier's `package` gate.

### WP1: Fog field and terrain shading (D-1 to D-3, D-8; B-279 provisional, "the world view shows no fog")
- New `battle_pipeline/fog_field.rs` (`FogField`, level per state from data, `retained_buffers`).
- New `assets/catalog/fog_of_war.ron` with its loader and `FogLookError`.
- New `shaders/fog_of_war.wgsl`; `terrain.wgsl` imports it.
- `terrain/material.rs` gains a binding for the field texture and `OVERLAY_FLAG_FOG_OF_WAR`, set only under
  `BattleProfile::Player`.
- Render-world upload (D-8).
- Tests:
  - **F-1** (GPU, new `crates/client/tests/fog_of_war_gpu_tests.rs`, real `terrain.wgsl` on the shipped skirmish):
    three ground patches of the same terrain kind and cliff level, one per state. Visible luminance is at least
    1.8× fogged, fogged is at least 3× unexplored, and unexplored is at most 0.10 of the visible patch's linear
    luminance. Under the sandbox, the same patch's pixels are within 1/255 of the Visible patch's.
  - **F-2** (GPU): along a line across a visible to fogged border, luminance rises over at least half a cell (no
    single-pixel step).
  - **F-3** (unit, `fog_field.rs`): the bytes equal the data's level per state; they are rebuilt only when the
    refill count moved; a cell's byte is the Visible level only where the view says `Visible`.
  - **F-4** (`sync_steady_state_tests.rs`, and `sync_allocation_count_tests.rs` under valgrind): the field's buffers
    are retained, the live child's running window equals its baseline, and the renderer creates no texture after the
    first upload (counter, as minimap M-S3).
  - Loader tests for every error variant of `fog_of_war.ron`.

### WP2: Map objects and frozen snapshots in the fog (D-4, D-5; B-277, B-278)
- Billboard levels.
- Snapshot pool: a foundation image holds `construction_lanes` at the seen progress; the look is retuned and its
  shell takes the cell's fog level.
- Tests:
  - **F-5** (unit, `attack_snapshots.rs`): `SnapshotFrame` for a remembered foundation at progress 0.3 holds the
    Constructing layer of 0.3; a finished one holds Idle layer 0. Red today.
  - **F-6** (GPU, extends `attack_snapshot_gpu_tests.rs` G-8): the remembered image's mean luminance is within
    ±25 % of the fogged ground's own darkening ratio applied to the live structure. It is opaque: the `without` and
    `remembered` frames differ in at least 95 % of the footprint, as G-8 today. A second staged foundation, seen at
    30 %, differs from the finished image in its footprint.
  - **F-7** (GPU): a resource node in an unexplored cell is darker than the same node in a visible cell by the
    unexplored level ±0.05.
  - The existing G-8, P-17 and `battle_fog_tests.rs` "never picked" claims stay green.

### WP3: One fog for both views, and the fade (D-1, D-7)
- The minimap's fog bytes are built from `FogField`'s shown levels through `minimap.ron` `fog_darkening`, instead
  of its own pass over `cell_states`.
- Fade easing.
- Tests:
  - **F-8** (CPU, `minimap_tests.rs`): for every cell of a staged view, the minimap's fog byte and the world field's
    byte are the same function of the same state.
  - **F-9** (unit): a cell turning `Visible` reaches its level within `fade_seconds` + one frame, monotonically; with
    the clock paused, the bytes do not change; a fade allocates nothing (F-4 window held during a fade).
  - The minimap G-3 stays green.

### WP4: Review, docs and evidence
- An independent visual review on radv captures of three states, edges, a remembered base and the foundation case
  (Q0020 art values may move here, data only).
- `frame_budget` with fog on and off on the 400-unit skirmish: the added GPU time is at most 0.3 ms per frame on the
  RX 580, recorded in `DESIGN.md` §5.
- Fix the four stale docs of §1. `DESIGN.md` rows "Smog fog presentation", "Showcase video" (the battle now shades
  fog) and `PlayerView`, plus the bug register (B-277, B-278, B-279 fixed).
- Showcase: the `battle` take shows fog; check its storyboard tests.
- Evidence file `docs/evidence/2026-12-xx-fog-of-war.md`.

Order: WP1, then WP2 and WP3 (independent of each other, both on WP1), then WP4. At most two building agents at a
time.

## 5. Acceptance (plan done)
- In a Skirmish frame, unexplored, fogged and visible ground differ as F-1 bounds, with soft borders. The minimap
  agrees cell by cell (F-8).
- A scouted enemy base stays drawn in the fog as an opaque, dimmed, frozen image. A foundation shows its seen stage,
  and nothing changes until the spot is seen again; then the image is removed or refreshed. A base destroyed in the
  fog stays until re-scouted (R-3, unchanged).
- No allocation in steady state (F-4), the budget holds (WP4), and no checksum, golden or matrix battle moves (the
  gate's determinism jobs are unchanged).
- All new GPU tests run on the real shaders and the shipped assets through `support/gpu_run.rs`, on radv locally
  and on lavapipe in CI. No test skips or fakes media (charter §1.2). New targets are added to
  `crates/gate/suites.ron` with triggers on `crates/client/assets/shaders/**`, `assets/catalog/fog_of_war.ron` and
  the fog modules.

## 6. Files

| File | WP |
|---|---|
| `crates/client/src/battle_pipeline/fog_field.rs` (new), `battle_pipeline/mod.rs`, `battle_hud/fog.rs` | 1, 3 |
| `crates/client/assets/shaders/fog_of_war.wgsl` (new), `terrain.wgsl`, `bubble_dome.wgsl` (snapshot shell fog term) | 1, 2 |
| `crates/client/src/terrain/material.rs`, `terrain/mod.rs`, a render-world upload module | 1 |
| `assets/catalog/fog_of_war.ron` (new) and its loader; `assets/catalog/effects.ron` `attack_snapshot` | 1, 2 |
| `crates/client/src/battle_hud/attack_snapshots.rs`, `runtime_battle/scene.rs` | 2 |
| `crates/client/src/minimap/*` | 3 |
| `crates/client/tests/fog_of_war_gpu_tests.rs` (new), `attack_snapshot_gpu_tests.rs`, `minimap_tests.rs`, `sync_*_tests.rs`, `crates/gate/suites.ron` | 1 to 3 |
| `DESIGN.md`, `effects/lab/scene.rs` and `client_diagnostics` help text (doc fixes), `docs/evidence/` | 4 |

## 7. Out of scope (recorded so it can be brought back)
- **Creep** in fog (D-9 seam only; its own package).
- Selecting or ordering at a snapshot (D-6, Q0167).
- Death reveal (`core UnitData:26–29`: `DeathRevealRadius 2`, `DeathRevealDuration 4`, `Snapshot`). This is a
  simulation vision mechanic. Whether it is modelled is unverified here, so the orchestrator checks it and registers
  it if missing.
- Sounds in fog (`core GameUIData:11–14` `FogFadeIn`/`FogFadeOut` 250 ms, −96 dB).
- `FogVisibility Dimmed` map zones (none in the catalog). Sensor-tower blips (S1). A mineral field's remembered
  amount stage.
- Lasting effect decals laid while visible that later sit in fog (they keep their look; follow-up with B-132).
- Observer, replay and "reveal map" views (none exist).

## 8. Open question (file as Q0167, `Blocking: no`)

**Q0167: may a remembered structure (or an attack snapshot) be selected or ordered at?**
- (a) **Default:** neither. It is an image; a click passes to the ground (today's behaviour; S6 and S2 suggest it,
  **verify**).
- (b) Selectable, read-only: card and portrait of its last-seen state, no bars, no orders.
- (c) Selectable and a valid target for attack and right-click: units walk to it and attack what is there. This
  needs a simulation order rule and its own plan.

The look values of D-2 and D-5 are not a question (Q0020 lets the agent choose visuals); WP4's review settles them.

## 9. Risks
- **The smog haze's cost on lavapipe CI renders** (showcase about 35 min). The haze is a few ALU per fragment; WP4
  measures it. The fallback is `haze_amplitude: 0` (data).
- **Bevy 0.15 `GpuImage` write path** (D-8). If extraction re-uploads the image anyway, WP1 uses the minimap's
  pattern instead: its own render-world texture, bound through a custom bind group extension of the terrain
  material. Either way the F-4 counters decide.
- **G-8's chroma bound with the new look.** It still holds: darker and less saturated than live.

## As built: WP1 (2026-12-02, branch `fog-wp1`)

**What landed.** `battle_pipeline/fog_field.rs` (`FogField`, `FogLevels`), `fog_of_war/` (`FogOfWarPlugin`,
`look.rs` with `FogOfWarLook` and `FogLookError`, `upload.rs` with the render-world upload and
`FogUploadEvidence`), `assets/catalog/fog_of_war.ron`, `shaders/fog_of_war.wgsl` imported by `terrain.wgsl` by
asset path, `OVERLAY_FLAG_FOG_OF_WAR` (bit 6) with bindings 110 (look), 111/112 (field) on `TerrainExtension`,
and `spawn_terrain_owned`'s new `fog_of_war` argument, given by `manage_battle_scene` only when the look is
loaded (the `Player` profile). B-279 is fixed in `DESIGN.md` §4.

**Decisions taken while building (recorded so they can be brought back).**
1. **No cell of the shipped skirmish is ever unexplored.** `SimWorld::new` starts every cell `Fogged`
   (`set_all_fogged`, "competitive SC2 melee map terrain knowledge"), so §1 F1's "unexplored map beyond the start
   base" at tick 0 is in fact fogged ground, and the whole map outside sight is drawn fogged from the first tick.
   The presentation still draws `Unexplored` (D-2); F-1 stages it by marking the patch unexplored in the view the
   HUD holds, before the fog copies it, and never touches the simulation.
2. **The fog is applied after tone mapping.** The camera is not HDR, so Bevy tone-maps inside
   `main_pass_post_lighting_processing`; applied before it, a level of 0.45 left bright ground (the stone plates of
   the start bases) at 0.72 of its sRGB level and fogged ground hard to tell from visible ground. Applied after it,
   the level is the brightness on screen whatever the exposure (F-2's fogged plateau measures 0.301 for a level of
   0.30). The look was retuned to match (Q0020, art): fogged brightness 0.30 (D-2 said 0.45), unexplored 0.02
   (D-2: ≤ 0.08), haze 0.06 and 0.04, and `edge_width` 1.0 (D-3 said 0.75; 1.0 is the softest a one-texel
   bilinear blend allows, and the stair of the sight raster reads less).
3. **Visible ground is not authored.** D-2 says it is drawn as it is, so the file holds only `fogged` and
   `unexplored`; the visible level is 255 and the shader returns the colour unchanged at it. The loader enforces
   `unexplored < fogged < 255` on the rounded bytes (`FogLookError::Ordering`). `fade_seconds` (D-7) is WP3's and
   is not in the file yet.
4. **F-1's sandbox claim is proved in two halves.** A sandbox child has another HUD and so another viewport, so
   its pixels cannot be compared with the player's. The GPU child instead shoots the visible frame again with the
   flag cleared (`nofog`, how the sandbox draws every cell): the largest channel difference over the patch is 0
   levels on radv. `battle_fog_tests.rs` `only_the_player_profile_shades_the_fog_of_war` proves the sandbox has no
   look, no field and no flag, and the player's material holds the shipped look.
5. **F-2 is measured on the ratio of `visible` to `nofog`** along the patch's row across the border the scout's
   sight draws, which cancels the ground's texture: the ratio climbs from 5 % to 95 % of the way from the fogged
   plateau to the visible one over at least 0.5 cell (measured 0.75 cell).
6. **D-8 needed no fallback.** The field's image is created with `RenderAssetUsages::RENDER_WORLD`: Bevy uploads it
   once and moves it out of the main world, so it never re-uploads it; `upload_fog_field` writes the bytes in place
   (`RenderSet::PrepareResources`). F-4's render half is in the GPU child: over 25 running ticks the field was
   written 20 times into the one texture Bevy created (`FogUploadEvidence::textures() == 1`).
7. **The field's change key** is the fog's refill count, its number of states (closing the fog empties them
   without a refill), the map's size and the levels.
8. **Not touched:** `battle_hud/fog.rs` (its stale D-10 sentence stays for WP4), the effect lab's fog text, the
   minimap (WP3), billboards and snapshots (WP2). The showcase's `battle` take is a `Player` battle and now shades
   the fog; it is not re-reviewed (WP4). `frame_budget` runs only the sandbox (`ClientMode::LiveBattle`), so it
   cannot measure the fog's GPU cost yet; WP4 needs a `Player` run or a flag toggle for its 0.3 ms bound.

**Tests.** `fog_of_war_gpu_tests` (F-1, F-2, F-4 render half; radv: visible/fogged 3.31, fogged/unexplored 13.4,
unexplored 0.023 of visible, border 0.75 cell, 0 levels from the `nofog` frame), `fog_field` unit tests (F-3),
`fog_of_war::look` loader tests (every `FogLookError` variant and the shipped file),
`sync_steady_state_tests` `running_frames_rebuild_the_fog_field_in_place` and the field in every retained-buffer
window (F-4), the valgrind running live child rebuilding the field (F-4), and the `battle_fog_tests` profile test.
Red on the base `b63bfdb0`: `~/scratch/fog-of-war/wp1/red/` (the GPU test measured 0.3968 for all three states;
the CPU tests do not compile without the new types). Evidence shots: `~/scratch/fog-of-war/wp1/`.

## Amendment 1 (orchestrator, 2026-12-02) — the effect fog cut is judged on the ground behind the fragment

WP1's darker fogged ground exposed a pre-existing leak: a camera-facing effect card (sprite, ribbon, particle) cut at the viewer's sight is judged at the card fragment's own world position (`sprite.wgsl` `clip_fade(dot(in.world_xz, clip_axis), …)`), but the card stands above the ground, so its picture can cover a few pixels of an unseen cell beside it (`area_link_gpu_tests` `fungal_growth_flies_lands_and_afflicts`: 1 of 357 unseen samples changes by 9 levels during the impact flash). The sector cut already projects onto the ground (B-257); the fog cut does not. Change: a new instance flag `FLAG_FOG_CLIP` (`instances.rs`, `common.wgsl`), set only where `with_fog` selects the fog cut (the card, ribbon and particle sites in `effects/runtime.rs` and particles); under it the shader also evaluates the cut at the scene point behind the fragment, rebuilt from the depth prepass `sprite.wgsl` already reads, and keeps the smaller fade of the two. Line-clip windows without the flag (beams cut to their ends) are unchanged. Why: the fail-closed fog rule is about what appears over unseen ground on screen, not where a card's quad sits. Test: the existing `area_link_gpu_tests` claim (no unseen ground sample changes) is the red-first test; plus one unit or GPU check that a line-clip beam window without the flag renders as before. All effect GPU tests and the showcase must stay green.

### As built: Amendment 1 (2026-12-02, branch `fog-wp1`)

- **Cause, as measured.** `area_link_gpu_tests` `fungal_growth_flies_lands_and_afflicts` failed on WP1's tree
  (1 of 357 unseen samples changed). It is not the fog: with the haze held still (`haze_speed: 0`) and with hard
  borders (`edge_width: 0.01`) it failed the same way, and the sample's pixel is constant (86, 89, 90) on every
  frame but 8 to 11, the impact, when it reaches (90, 98, 89). The `fungal_impact` flash card (camera-facing,
  lift 0.15, 0.18 s) is cut at its fragment's own position; its picture falls a few pixels into the unseen
  cell, and the same alpha-blended glow changes the darker fogged ground by more levels than the brighter
  ground before WP1 (about 4 to 5 then, 9 now).
- **Change.** `FLAG_FOG_CLIP` (32, `effects/instances.rs`, `effects/common.wgsl`) is set by
  `effects::runtime::fog_clip_flag`, the same choice `with_fog` makes (no own window and a fog cut that cuts),
  at the card site, at the ribbon site (when the ribbon takes the instance's fog cut) and on particles (a
  `fog_clip` bit carried by `Burst` and the particle pool). `with_fog` and `areas.rs`'s window math are
  unchanged. Under the flag `sprite.wgsl` rebuilds the scene point behind the pixel from the depth prepass
  (`scene_point`, through `view.world_from_clip`) and keeps the smaller of the two `clip_fade`s; with nothing
  behind the pixel (depth 0) the card's own cut stands. Decals lie on the ground already and are unchanged.
- **Tests.** The `area_link_gpu_tests` claim is the red-first test (red on `e7a72537`, green after); the unit
  test `only_a_selected_fog_cut_is_flagged_to_be_judged_on_the_ground` proves a line window (a beam cut to its
  ends) carries no flag, with or without a fog cut, so it renders as before.

## As built: WP2 (2026-12-02, branch `fog-wp2`)

**What landed.**
- **Frozen foundation (B-277).** `battle_hud/attack_snapshots.rs` `still_lanes` holds a foundation's image on the
  Constructing layer of its seen progress through `flipbook_clock::scene_lanes` (the live path's
  `construction_lanes`), and every other image on Idle layer 0 as before; the uniform keeps `anim_state` and the
  progress, so the dome's build fill matches.
- **Look (B-278).** `effects.ron` `attack_snapshot`: `Shell(tint: (0.36, 0.40, 0.46, 0.10), veil: 0.0, matte: 0.85,
  shadow: 1.0)`, one look for attack and remembered images (D-5).
- **The image's fog term.** The shell's free lane `driven.w` carries the image's fog darkening, `1 - level`, of the
  `FogField` cell under its centre (`FogField::level_at`, new); 0 for every live bubble, which `effects::stance`
  writes, so nothing else changes. `bubble_dome.wgsl` imports `fog_of_war.wgsl` and applies `fog_of_war_shade`
  after its tone mapping, as `terrain.wgsl` does, so the image sits in the fog at the ground's brightness, with
  its saturation and haze. The look reaches every bubble material through one shared storage buffer at binding 5,
  `bubble_shader::FOG_OF_WAR_LOOK_BUFFER` (inserted neutral by `BubbleDomeMaterialPlugin`, written once with the
  loaded look by `fog_of_war::load_fog_of_war_look` at `Startup`), so no live bubble pays a per-material uniform.
  The pool's restyle key gains the level, and the pool runs after `refresh_fog_field` and also when the field
  changed.
- **Billboards (D-4).** `runtime_battle/scene.rs`: every resource node's billboard owns its material (towers
  already did); `update_map_presentation` multiplies the tint by the cell's level (`fogged_tint`, linear light),
  written only when it differs. No field (sandbox, editor) leaves the tint.
- **Q0167:** default (a) kept: images are never picked, inspected or ordered at (the `battle_fog_tests` M-13 and
  P-14 claims are green).

**Decisions taken while building (recorded so they can be brought back).**
1. **F-6's opacity is measured as see-through, not as changed pixels.** The plan's proxy, "the `without` and
   `remembered` frames differ in at least 95 % of the footprint", cannot hold once both the image and the ground
   are dimmed: an opaque dark image over darkened ground matches the ground within 12 levels in about 11 % of the
   footprint (measured 10,802 of 12,100 changed). The child shoots the image again over the ground drawn without
   the fog flag (`remembered_nofog_image`), and the parent asserts that at most 0.10 of the ground's change shows
   through it. radv: 0.060, exactly a live bubble's glass (`bubble_optics.ron` `shell_alpha` 0.94); the base's
   translucent look failed the old proxy (8,011 changed). G-8's 50 % changed bound stays.
2. **The tint was lowered to α 0.10** (D-5 says "light"; Q0020 art). The bubble's tint formula brightens a dark
   structure's media, so α 0.30 put the image 31 % above F-6's prediction and α 0.15 23.5 %. Without any tint the
   image is 15.6 % above it (the held Idle layer, the haze over a darker picture and the 6 % of ground behind
   the glass); α 0.10 measures +20.9 % on radv and +21.7 % on lavapipe (the CI driver), inside the ±25 % bound.
   The image is darker than the fogged ground round it because the structure's art is: live, the dome's
   footprint keeps 0.31 of the luminance of the same ground drawn visible (0.1317 against 0.4234); remembered,
   it keeps 0.38 of the fogged ground under it (0.0479 against 0.1275). The old translucent look let the
   ground through and was not dimmed, which made the dome read lighter.
3. **The foundation stays frozen while the truth changes.** F-6 also stages the start structure as a foundation
   at 30 % (as `remembered_structure_tests` R-4 does), lets a scout see it and die, shoots it, then writes the
   structure finished (the simulation advances a foundation only while a builder works it) and shoots again
   after five ticks: the image changes in 0 pixels, and differs from the finished image in 6,628 of 12,100
   (bound: a quarter).
4. **F-7 uses the node farthest from both start positions**, staged unexplored on the HUD's view like F-1, and seen
   by a scout three units away. radv: unexplored keeps 0.027 of the visible node's luminance (level 0.020), fogged
   0.331 (level 0.302); lavapipe 0.027 and 0.333. The billboard is multiplied before Bevy's tone mapping (a `StandardMaterial`), the ground
   after it; the measured shares agree within 0.03, so no custom billboard shader was written.
5. **An image with no level** (no field, or none built yet, or off the map) is drawn without fog, as every cell
   of a battle without a field is; under the `Player` profile the field is built on the frame before the pool
   reads it.

**Tests.** Unit: F-5 and two more in `attack_snapshots` (the shell's fog darkening per level; a foundation without
a Constructing slice holds layer 0), `fog_field` `a_point_reads_the_level_of_its_cell`, `scene`
`a_billboard_tint_is_darkened_by_its_cells_level`. Headless (`battle_fog_tests`):
`a_remembered_image_takes_its_cells_fog_level`, `a_map_billboard_owns_its_material_and_takes_its_cells_fog_level`.
GPU: `attack_snapshot_gpu_tests` G-8 + F-6 (seven shots), `fog_of_war_gpu_tests` F-7; P-17, P-18, F-1, F-2 and F-4
stay green. `crates/gate/suites.ron`: `attack_snapshot_gpu_tests` triggers on the fog field, the fog-of-war module,
`bubble_dome.wgsl`, `fog_of_war.wgsl` and `fog_of_war.ron`. Red on the base `f90f6c1a`:
`~/scratch/fog-of-war/wp2/red/` (F-5 held layer 0 for 33; F-6 changed 8,011 and +201 % luminance; F-7 kept 0.303;
both headless claims). Evidence: `~/scratch/fog-of-war/wp2/after/` and the before/after sheet
`~/scratch/fog-of-war/wp2/before_after/remembered_finished_and_foundation.png`. `DESIGN.md`: B-277 and B-278
fixed, the "Smog fog presentation" row.

**Not touched:** the minimap and the fade (WP3); the stale docs of §1 and the visual review (WP4);
`crates/client/src/effects/*`.


## As built: WP3 (2026-12-03, branch `fog-wp3`)

**What landed.**
- **Fade (D-7).** `FogField` holds two bytes per cell: the **target**, the level of the cell's state (what
  WP1 called the field's bytes), and the **shown** level, which `FogField::ease` moves toward the target by
  at most `fade_step(dt, fade_seconds)` = ⌈255 · dt / fade_seconds⌉ per frame, never past it
  (`ease_level`, a pure function of target, shown and step). `refresh_fog_field` rebuilds the targets as
  before and then eases one frame of `Time<Virtual>`; the pass over the bytes runs only while some cell
  is fading. `FogField::levels` is now the shown levels (the terrain upload and the minimap read it) and
  `FogField::targets` the targets; `generation` moves whenever the shown levels may have changed, and
  the new `rebuilds` counts target rebuilds. `fade_seconds` is data, `fog_of_war.ron` (0.25, validated
  finite and in `[0, 2]`, `FogLookError::Value`; 0 cuts at once).
- **One fog for both views (D-1).** `refresh_minimap_fog` builds the minimap's fog bytes from the field's
  shown levels, `minimap::fog_byte` = `minimap.ron` `fog_darkening` at the level
  (`FogDarkening::of_level`): a state's own darkening at its level, linear in the level between two
  states' levels, so the minimap fades with the world. Its key is the field's generation and the map's
  size; a field of another size reads as unexplored (fails closed, as before). It no longer reads
  `BattleFog::cell_states`.
- `crates/gate/suites.ron`: `minimap_gpu_tests` triggers on the fog field, the fog-of-war module and
  `fog_of_war.ron`; the "fog of war look" rule also selects `minimap_tests` and `minimap_gpu_tests`.

**Decisions taken while building (recorded so they can be brought back).**
1. **Billboards and snapshot images take the target, not the fading level.** `FogField::level_at` (WP2) is
   renamed `target_at` and reads the target. A node's billboard and a snapshot image appear and vanish
   with the cell's state itself, at once, so fading only their darkness would have them pop in at full
   sight and then dim; and reading the shown level would rewrite their materials on every frame of a
   fade (asset modifications), where today they change only when a state does. The field is marked
   changed (Bevy change detection, which the snapshot pool and billboards read) only when the targets
   are rebuilt; the shown levels' steps are announced by `generation`.
2. **A new session, map size or set of levels shows its levels at once** (D-10): the field remembers the
   session (`BattleFog::session`, new), size and levels its shown bytes belong to and copies the targets
   when any of them moves, so a battle never opens with a fade from black.
3. **The clock is `Time<Virtual>`**, as the effects use. With it paused, `dt` is 0 and no byte moves; with
   the battle paused but the clock running (the lab's pause), a fade in progress finishes and the
   picture then holds still, since the targets no longer change.
4. **The fade crosses the whole range in `fade_seconds`**: a step is a share of 0 to 255, so a smaller
   change (fogged to visible, 77 to 255 with the shipped look) takes its share of the time
   (0.17 s), and every change is done within `fade_seconds` plus one frame.
5. **The GPU children count their settle frames once the fade settled.** `fog_of_war_gpu_tests` (F-1,
   F-2, F-7), `attack_snapshot_gpu_tests` (G-8, F-6) and `minimap_gpu_tests` (the marks child, G-2,
   G-3) shot a few frames after a staged change of sight; with the fade those frames could fall inside
   it. Each now holds its settle (or drawn-frame) count at zero while `FogField::is_fading`, so it
   measures the settled fog it always claimed; the bounds are unchanged.
6. **F-8's red is a compile failure.** On the base the minimap and the world are built from the same states
   without a fade, so a consistency claim cannot fail there; the test does not compile on the base
   (`fog_byte`, `FogField::targets`, `is_fading` are new), as WP1's CPU tests did. F-9's unit tests
   (`fog_field`) are likewise new API. Log: `~/scratch/fog-of-war/wp3/red/minimap_tests_on_base.log`.
7. **F-4's render half kills the scout before its running ticks.** The field's generation now moves only
   when a shown level may have changed, so 25 ticks of an unchanged view write nothing (WP1 wrote the
   same bytes on every refill); measured on the first run: 0 uploads over 25 ticks. The child now kills
   the scout as the clock starts, so the patch's cells fade from visible to fogged while it runs, and
   the claim (written in place, into the one texture) is measured on that fade.
8. **F-9's window needs a walking unit.** In 200 ticks of the shipped skirmish's start the base's sight
   never changes, so `sync_steady_state_tests` `running_frames_rebuild_the_fog_field_in_place` now
   sends a worker out of the base before its window, asserts that the window holds fade steps, and lets
   the walking worker's own bubble material be modified (as every walking unit's is, bounded by
   `selected_structure_keeps_card_queue_and_feed_buffers_on_every_tick`); no other asset event, no spawn
   and no retained buffer moved. The valgrind running live child (its staged fight) asserts fade steps in
   its counted window too (`check_fog_field`).

**Tests.** Unit: F-9 in `fog_field` (`a_cell_turning_visible_reaches_its_level_within_the_fade_monotonically`
for frames of 1/144 to 0.3 s, `with_the_clock_paused_the_bytes_do_not_change`,
`a_fade_allocates_nothing_and_a_settled_field_does_not_move`,
`no_fade_time_or_a_new_session_shows_the_targets_at_once`, `a_step_never_passes_its_target`), the
loader's `fade_seconds` cases, `minimap::style` `the_darkening_of_a_level_interpolates_between_the_states`.
Headless: F-8 `minimap_tests` `f8_the_minimap_and_the_world_draw_one_fog` (every cell of a staged view in
three-cell bands of all three states, on each of 20 frames of 40 ms, fades included; settled, the field's
byte is the look's level of the state and the minimap's `minimap.ron`'s darkening of it);
`sync_steady_state_tests` (F-4 and F-9 window), `battle_fog_tests` (WP2's claims, unchanged).
GPU (radv): `fog_of_war_gpu_tests` F-1 (visible/fogged 3.31, fogged/unexplored 13.40, unexplored 0.023 of
visible), F-2 (0.75 cell), F-4 render half (2 writes into the one texture while the dead scout's sight
faded), F-7 (0.027, 0.331); `attack_snapshot_gpu_tests` G-8, F-6, P-17; `minimap_gpu_tests` G-1 to G-7
(G-3 green). Logs: `~/scratch/fog-of-war/wp3/`.

## As built: WP4 (2026-12-03, branch `fog-wp4`)

**What landed.**
- **Review** on radv captures of the three states, the edges, a remembered base, the foundation, billboards and the
  showcase's `battle` take ([evidence](../evidence/2026-12-03-fog-of-war.md) §1, §2;
  `~/scratch/fog-of-war/wp4/review/`). Accepted as they are: the three states' levels, the remembered image, the
  frozen foundation and the billboards.
- **Soft edges (defect found by the review, fixed within D-3).** A one-cell border showed the sight raster's
  one-cell stair as a jagged outline at the battle camera's zoom. `fog_of_war.wgsl` gains `fog_field_level`
  (`terrain.wgsl` calls it): above one cell of `edge_width`, four one-cell reads averaged over a square of side
  `edge_width - 1`, with a `// PERFORMANCE RATIONALE:` block. `fog_of_war.ron` `edge_width` 1.0 → 2.0 (Q0020, art);
  the loader accepts `(0, 3]` (`look::MAX_EDGE_WIDTH`). F-2 samples 2.5 cells each side with plateaus from 1.5 cells
  and three cells held each side (`BORDER_HELD_CELLS`): radv 2.425 cells.
- **Frame budget.** `frame_budget --fog-of-war on|off` (`FogOfWarRun`, `clear_fog_of_war_flag`, the report's
  `RunVariant::fog_of_war`, serde default for older reports): both arms run the `Player` profile, `off` clears only
  the terrain's flag. Three interleaved pairs at 400 units, `--render-diagnostics`: the main opaque pass's mean GPU
  time +0.094 ms (median; pairs +0.090, +0.099, +0.034), the three main passes +0.047 ms. The 0.3 ms bar holds.
  Recorded in `DESIGN.md` §5 ("Fog of war").
- **Docs.** The four stale items of §1: `battle_hud/fog.rs`'s module doc (remembered structures are drawn by the
  snapshot pool; the ground is shaded by `fog_of_war`); the effect lab's veil (`effects/lab/scene.rs`
  `FOG_VEIL_OPACITY` and `spawn_fog_veil`, `lab/program.rs` `fog_below_x`, `client_diagnostics` `--fog-seen-from` help
  and the fog take's description) now say it is the lab's own stand-in, not how the battle draws fog; items 1 and 4
  were fixed by WP1 to WP3 and the `DESIGN.md` rows updated: "Smog fog presentation", "Showcase video",
  `PlayerView`, B-279 (WP4's edge), and the new **B-285**.
- **Q0167 (a)** checked and tested: `battle_fog_tests`
  `an_order_aimed_at_a_remembered_image_reaches_the_ground_underneath` (attack-move and right click at a pixel the
  image covers are point orders at the ground the ray meets behind it; no order names the structure).

**Decisions taken while building (recorded so they can be brought back).**
1. **The fog's cost is measured by GPU time, not frame interval.** The bar is GPU time, and the slice was 54–83 %
   busy with other builds during every run, so the intervals are not figures of record. A quiet-host interval A/B
   can be added later with the same option.
2. **The `off` arm keeps the `Player` profile** rather than comparing with the sandbox, which differs by the HUD,
   the minimap and the hidden enemies. The snapshot images' fog term stays in both arms; the arena has none on
   screen.
3. **The border is a box of four tents, not a disc or a CPU blur:** three more texture reads per ground fragment
   (a few hundredths of a millisecond on the RX 580), no new texture and no CPU cost. A true round blur is left out.
4. **Billboards stay undesaturated** in fog (a minor note of the review); a desaturating billboard material would be
   its own change.
5. **The showcase's `battle` take failed at `march` on `main` (B-285)**: since Horizon (`8e541a4a`) the viewer wins
   the near-tie lane fight, and `march` followed the enemy's survivors. Fixed by a short note on this branch: the
   storyboard is re-timed (`clash` 420 frames, `march` and `assault` follow the viewer's survivors to the enemy base
   and hall, captions retold); the radv render completes, `clash` ticks 299 to 721, `march` 722 to 979, `assault`
   980 to 1,378 (evidence §4).

**Tests.** As in the evidence §5: `fog_of_war_gpu_tests` (F-1, F-2, F-4, F-7), `attack_snapshot_gpu_tests` (G-8,
F-6, P-17), `area_link_gpu_tests`, `battle_fog_tests` (new Q0167 test), `fog_of_war::look` (new wide-border test),
the `frame_budget` unit tests (three new) and `showcase_storyboard_tests`, all green on radv.
