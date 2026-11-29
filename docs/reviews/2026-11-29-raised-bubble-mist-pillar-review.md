# Review: `feat/raised-bubble-mist-pillar-rebased` (2026-11-29)

Review only. The branch was not changed, rebased or merged. Reviewed tree: `2e50d595` (15 commits, 167 files,
+19,000 / −811 lines). Its merge base is `main` at `27ac4f14`, so the branch is a fast-forward of today's `main`.

It carries three plans:

- `2026-11-28-bubble-optics-and-burrowed-disc` (commit `4041b2e8`): optics polish, a flat burrowed disc, and a
  WebGL2 lab.
- `2026-11-28-natural-soap-film-glass` (WP1 to WP5): a baked studio-backdrop matte, provenance v2, the soap-film
  shader, a re-bake of 36 atlases, the glass-shadow decal, and `NotShadowCaster` on unit spheres.
- `2026-11-28-raised-bubble-mist-pillar` (WP1 to WP6): the `RaisedBody` catalog block, the client lift, the mist
  pillar shader, strike planes and the GPU tests.

## Verdict: NOT READY

The simulation boundary holds, clippy is green, and the raised-body code is careful and well tested. Three things
block the merge:

1. **The 36 re-baked atlases are a visual regression.** The new matte cuts holes in the dark parts of most units:
   armour plates, hulls and wheels. In a real battle on the RX 580 the matted units look hollow and ghost-like,
   while the three atlases left unmatted stay dark and opaque. The flagship change of the glass plan is therefore
   worse than `main` today (§4).
2. **`cargo gate quick` is red.** `cargo fmt --check` fails with about 95 hunks in 25 files. No gate ever ran on
   this tree. Because of that, `cargo gate package` was not run and no stamp exists (§1).
3. **The mist pillar has no production user.** Q0153 is closed "no new videos", and the Thermal Tripod has no
   media. The pillar code (about 5,000 lines with its tests) is therefore seen only through a test fixture that
   puts the Tripod's `raised_body` on `shock_golem`. Meanwhile the in-flight branch `veo-media-requests` asks an
   outside generator for a Tripod clip framed "whole from body to feet" with its legs. That framing contradicts the
   upper-body framing the raised bubble needs (§7).

Smaller items must be fixed in any case: the question number collides (Q0153), stale commit hashes are cited,
and one doc comment is misplaced. See the findings table.

## 1. Gates and tests

| Check | Result |
|---|---|
| `cargo gate quick` (review worktree, tree `031bcb5d…`) | **RED at step `fmt`**: about 95 diff hunks in 25 files (`asset_baker` `matte.rs`, `main.rs`, `provenance.rs`, `ffmpeg_importer.rs`; `client` `raised/*`, `effects/{struck,systems,beams}.rs`, `battle_input/mod.rs`, `indicators.rs`, `scene_controller.rs`; `sim_core` `catalog/raised_body.rs`; ten test files). Log: `~/scratch/logs/gate/031bcb5de5dc1c20efd7490d08ea10c3a03e67c8/quick/fmt.log` |
| `cargo gate package` | Not run, because quick is red (the brief made package conditional on a green quick). No stamp. |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | **Green.** The only warnings are the vendored `third_party/naga` ones that `main` also has. |
| `raised_body_end_to_end_g1_to_g8` on **radv (RX 580)** | **Passed** (`radv: raised_body G-1..G-8 all passed`, 43.8 s). The branch had run it only on `lavapipe`. |
| Other targeted test runs (`workspace_checks`, `sim_core`, `asset_baker`, `sim_fixtures`, the branch's `client` targets, `soap_film_gpu_tests` on radv) | **Not run.** They queued behind the orchestrator's `cargo gate merge ultralisk-cleave` and two other gates, and were cancelled so as not to delay them (see §1a). |
| `asset_baker audit-media --strict --ledger docs/evidence/veo/ledger.jsonl` | **Passes**: 34 of 34 of the required set verified, and both mode atlases verified. |

### 1a. What was not run

Fmt is red, so package would fail at its first step anyway. The test targets above were cancelled while they waited
for the gate lock behind the orchestrator's merge gate. The branch's own evidence (lavapipe, author's machine)
reports them green. They must run, through `cargo gate package`, on the formatted final tree. The radv
`stance_gpu_tests` run, which would capture a burrowed unit, was left queued behind the gate lock and had not run
when this document was committed. Its output goes to `~/scratch/bubble-review/gpu/stance/`.

## 2. Simulation boundary (§3.1, §3.3)

- **No authoritative change.** `RaisedBody`, `PillarLook` and `MuzzleLook` sit on `UnitArchetype` like `effects`
  and `veo_prompts`. No `Entity` copies them, no system reads them, and they are not hashed. The branch changes
  nothing under `checksum*`, golden fixtures or movement, and `CHECKSUM_SCHEMA_VERSION` stays 67. Because the
  merge base is `main`, no golden can move.
- **No floats in simulation state.** Every field is a `SimScalar`. The only float use is
  `SimScalar::from_f32_lossy(self.collision_radius)` in validation, which reads authored data and is allowed.
- **No hardcoded identities.** No unit slug appears in Rust. The fixture slugs (`tripod_annihilator`,
  `shock_golem`, `brood_mite`, `rhino_beetle`) live in `crates/client/tests/data/raised_body_fixture.ron`, which
  is test data.
- **Validation is typed.** Nine new `CatalogError` variants are added. Structures refuse the key through
  `RefusedRaisedBody`. One note: `validate_raised_body` re-derives `drawn_radius` instead of calling
  `UnitArchetype::drawn_radius` (two copies of one rule). Its `BuildingDome` arm cannot be reached, because
  `RaisedBody::validate` refuses a non-sphere first.
- **The client lift follows §3.2.** `lift_raised_records` rewrites only `world_pos[2]` of presentation records
  after `step_into`. `ground_z` stays the terrain height, and nothing flows back into simulation state.

## 3. Assets, provenance and money

- **Real pipeline, recorded provenance.** All 36 provenance files are now `format_version: 2`. Each slice records
  `params_sha256` of the `media_style.ron` `matte` block and its outcome: 85 matted, 4 skipped by override
  (`burrow_scorpion-burrowed`) and 3 skipped by the quality gate (`mothership_carrier`). The origins (Veo
  operations, ledger lines and `LegacyVeo` commits) are unchanged. No procedural media appears under `assets/`.
- **No paid media.** `docs/evidence/veo/ledger.jsonl` and `assets/media/` are unchanged, so the spend is $0.
- **Re-baked with a different ffmpeg.** The provenance records `ffmpeg version n9.1`, from the author's machine.
  This server has Debian's `7.1.5-0+deb13u1`. A local `rebake-provenance` of `pulse_bot`, `flak_array_dome` and
  `specter_android` gave the same matte outcomes and RMS, but not the same bytes:
  - RGB mean absolute error is 0.01 % to 0.09 %.
  - Alpha mean absolute error is below 0.1 %, but isolated boundary pixels flip fully between 0 and 255.

  The module doc's claim "byte-identical RGBA output on every host" holds only for identical decoded frames, and it
  uses `powf` sRGB conversion. Re-baking on this server would churn all 36 PNGs again. The evidence notes this
  ("SR-2 RGB determinism"), but it should be said plainly in the plan.
- **Repository size.** 36 new PNG blobs add 216.9 MB to history, against about 199 MB for the versions they
  replace, which stay in history. That is roughly 17 % of today's `.git` (1.3 GB) for one re-bake. A second,
  corrected re-bake would add about as much again. This is a reason to fix the matte before the PNGs land on
  `main`, not after.
- **Unrelated data change.** `pulse_bot.flipbook.ron` gains `duration_ms: Some(4000)` on all three slices. The
  re-bake records the clip length, which changes `pulse_bot`'s playback period. It is probably correct, but the plan
  does not mention it.

## 4. Visual assessment (RX 580, radv)

**Contact sheet: `~/scratch/bubble-review/contact-sheet.png`.** The source captures are in
`~/scratch/bubble-review/fb/`, `~/scratch/bubble-review/atlas/` and `~/scratch/bubble-review/gpu/raised/radv/`.

**How the captures were made.**

- *Battle:* `frame_budget` (release builds of each tree, each reading its own tree's assets and shaders), scenario
  `200`, headless KWin at 1920×1080, `--capture-tick 330`, camera distance 22 and then 9. Each run was one
  `with-gpu-lock` command. The scene and tick are the same in both arms.
- *Raised:* `raised_body_end_to_end_g1_to_g8` on radv, with `SPACE_SCUFFLE_RAISED_BODY_KEEP` set.

**Findings, honestly stated.**

- **Mixed battle: worse.**
  - On `main` every bubble reads as a solid, dark, glossy marble with a grounded drop shadow.
  - On the branch, the matted units, `pulse_bot` above all (the bulk of the `battle_automaton` army), turn into pale,
    lacy figures. The sand shows through their armour, the glass is nearly invisible, and the dark drop shadow is
    gone (`NotShadowCaster`). In its place is a faint light ring that does not ground the unit.
  - The three unmatted atlases (`rhino_beetle`, `psi_grey`, `concept_video`) keep a dark opaque disc, so the same
    army now has two unrelated looks side by side.
  - Team tint is visible (red and blue rims) but weak against light terrain at the default zoom.
- **The atlases themselves are defective.** Frame 0 of each atlas, composited on a sand colour, shows this
  directly. Examples:
  - `pulse_bot`: the grey armour plates are cut away.
  - `shock_golem`: the body is hollowed. A pixel inside the torso at (230, 260) is RGBA (31, 36, 45, **0**).
  - `cloak_gunship`: mean alpha 0.034, almost entirely transparent.
  - `napalm_wheeler`, `jet_jumper`, `brood_mite`, `sky_bastion` and `fusion_reactor_dome`: skeletal.

  `specter_android`, `welder_drone` and `burrow_scorpion` are acceptable. The cause matches the design: the flood
  fill grows background from the frame edges through any pixel within `grow_threshold` of the dark navy backdrop.
  Dark-grey armour that touches the silhouette edge is connected to the backdrop, so it is classed as background.
  B-9 only measures "enclosed" dark pixels, which this failure is not, and G-2 checked only `specter_android`, one
  of the few clean atlases. The quality gate (`quality_max_rms`) measures the border fit, not the unit, so it
  cannot see this.
- **Some atlases keep floor glows.** Several matted atlases keep the studio floor's teal glow or shadow under the
  unit as an opaque patch (`pulse_bot` and `napalm_wheeler` in the atlas sheet).
- **Raised bubble on the pillar (fixture): works, but reads weakly.** The lift, cliff glide, lean, ripple and
  sort are correct on radv, with no z-fighting and no sorting errors in the G-8 shots. From the battle camera's
  steep angle, though, the pillar reads mostly as a grey, shadow-like disc under the bubble, with a faint mist
  streak only at the cliff edge. "Standing on a column of mist" is hard to see at game zoom. The host bubble also
  shows the hollow-matte problem (`shock_golem`).
- **Picking.** Sphere-first, then a capsule over the pillar, then box selection by the projected foot. The code is
  sound and has unit tests (U-9). It was not exercised by hand.
- **Burrowed unit.** No radv capture yet; the `stance_gpu_tests` evidence run is still queued (§1a). By data review: the clip units'
  burrow now hides every dirt, clod and mound layer (`when_clip: Some(false)`) and shows a flat disc. This is what
  the owner asked for in the bubble-optics plan.
- **Frame time.** One interleaved pair, scenario 200, 1920×1080, RX 580. It is *indicative only*: a single pair,
  run alongside another agent's package gate and outside the gate lock.

  | Arm | All frames, interval p50 / p95 / p99 (ms) | Combat window, interval p50 / p95 (ms) |
  |---|---|---|
  | `main` | 9.71 / 15.49 / 21.03 | 11.09 / 16.06 |
  | Branch | 9.88 / 15.23 / 17.24 | 11.54 / 16.15 |

  The p50 grows by 0.17 ms over all frames and by 0.45 ms in the combat window, well inside G-8's +2.0 ms. The
  interval is mostly CPU-bound at this camera, though, so the GPU cost of the film shader is not isolated. A
  `--render-diagnostics` A/B under the gate lock would settle it. The 12-unit raised-body budget (≤ 1.5 ms) was not
  measured, because the Tripod cannot appear in a battle.

## 5. Charter review of the diff

| Item | Finding |
|---|---|
| Module docs `//!` | Present on every new Rust file. The new WGSL files have header comments. |
| `///` and `missing_docs` | Clippy is green, so public items are documented. |
| `unwrap`, `TODO`, `let _ =` | None in production code. Every `expect` in production carries `invariant:`. Test code uses `#[allow(clippy::expect_used)]` as elsewhere. |
| Functions ≤ 100 lines | Clippy is green, and no `too_many_lines` suppression was added. Two production `#[allow(clippy::too_many_arguments)]` were added in `asset_baker` (`ffmpeg_importer.rs`, `provenance.rs`). They are allowed, but a parameter struct would read better. |
| `PERFORMANCE RATIONALE` | Present and well formed on the lift, the looks table, pillar uniform packing, picking, strike planes and matte buffers. |
| Magic numbers vs data | The owner-tuned values are in data: pillar values in `units.ron` `raised_body`, glass values in `bubble_optics.ron` `film`, matte values in `media_style.ron` `matte`. `docs/evidence/raised-bubble-glass-lab/owner_tuned_values.json` is only the lab's record and matches the data. `mist_pillar.wgsl` holds about 35 shaping constants, each annotated with the `proto.wgsl` line it came from. That is acceptable as shader shaping, but not tunable without a recompile of the shader asset. |
| Tests per subsystem (§4) | Strong. U-1 to U-12, I-1 to I-5, S-1 (steady state), S-2 (valgrind DHAT), G-1 to G-8 (raised); B-1 to B-11, C-1 to C-6, G-1 to G-7 (glass). The weak point is the matte's acceptance tests, which missed the regression of §4. B-10's flicker bound (`< 72/255` against a measured worst of 67.69) looks fitted to the data. |
| Per-frame allocations | Covered by S-1, S-2 and C-6. All material writes compare first (`sync_bubble_body_glow`, `sync_pillar_child`). |
| Entity and material budget | Every live bubble, structures included, now spawns three extra child entities: two pillar proxies and one glass-shadow decal. Each has its **own** material. The pillar uniform is 448 bytes with a 9×9 height grid. A 400-unit battle therefore prepares about 800 hidden pillar materials and 400 decal materials for a feature with no production user. The pillar children should be spawned only for archetypes in `RaisedLooks`. |
| Doc comment misplaced | In `crates/sim_core/src/catalog/validation.rs`, `validate_raised_body` was inserted between `validate_hull_turning`'s doc comment and its `fn`. The hull-turning doc now heads `validate_raised_body`, and `validate_hull_turning` lost its doc. |

## 6. WebGL2 labs in `docs/evidence`

- `docs/evidence/raised-bubble-glass-lab/` is 488 KB: the HTML lab, `proto.frag.glsl`, `proto.wgsl`, four PNGs and
  the JSON. It is reasonable as an archived record of what the owner tuned, and its README says nothing in the game
  loads it. It is a fair use of `docs/evidence`.
- `docs/evidence/bubble-effects-lab/bubble_effects_lab.html` (52 KB) has two problems:
  - It loads an **unpinned remote script**: `https://www.gstatic.com/antigravity/web/dev/tailwindcss.min.js`.
    That is an internal dev-tool URL with no version, and the lab breaks or changes when the URL does. Inline or
    drop Tailwind.
  - It documents the first glass (`TEAM_HUE_LOCK` and the like), which the soap-film commit then **removed** from
    the shader. The plans README row for `2026-11-28-bubble-optics-and-burrowed-disc` still lists those constants
    under status "Done".

  Keep this lab only as a historical record, labelled superseded, or drop it.

## 7. Merge assessment against current `main` and in-flight work

- **`main`:** at review start the merge base equalled `main` (`27ac4f14`), a fast-forward. `main` has since moved to `e6757e5e` (b250-wp4a and the answers to Q0154 and Q0155). A trial `git merge --no-commit origin/main` in the review worktree, aborted afterwards, merges cleanly: `crates/gate/suites.ron` auto-merges.
  is clean).
- **`ultralisk-cleave` (B-257, gate merge running now):** `git merge-tree` is clean. Both branches touch
  `effects.ron`, `units.ron`, `catalog.rs` and `catalog/validation.rs`, so whichever lands second must re-gate.
  There is no overlap in `client/src/effects/*`.
- **`missiles-wp6`, `b250-wp4a`:** both are clean (`units.ron` and `suites.ron` respectively).
- **`veo-media-requests`:** clean as text, but it conflicts in intent. It rewrites the Tripod's `veo_prompts` to a
  full three-legged walker "whole from body to feet". Q0153's background says a raised bubble needs the upper
  body only, framed in the bubble's centre. If both land, the first real Tripod clip will show legs inside a bubble
  that already floats on a pillar. One of them has to change before an outside clip is requested.
- **`unified-crowd-horizon` / `horizon-review`:** they conflict with `main` on their own account. This branch adds
  only an append-at-end conflict in `docs/plans/README.md`.
- **Minimap and render pool:** both are on `main` already. This branch extends `render_pool_tests` and the pool's
  child set (I-5, C-5), and those tests pass in the branch's own evidence.

### Number collisions and stale references

| Item | Branch | `main` | Fix |
|---|---|---|---|
| Question | `docs/questions/closed/0153-thermal-tripod-raised-media.md` | Q0153 is `0153-unified-crowd-horizon-branch.md` | Renumber to Q0156 (the next free) and update the 8 files citing Q0153: `DESIGN.md`, both plans, both evidence files, the lab README, `docs/plans/README.md` and `raised_body_fixture.ron` |
| Bugs | none added | next free B-258 | None. But per §8, the matte regression should be recorded as a bug if any part of this lands. |
| Checksum schema | unchanged (67) | 67 (68 reserved by a pending branch) | None |
| Plan commit hashes | the plans README, evidence and `As built` cite `3773c1da`, `7c55f0f4`, `8e133bc5`, `7b4f6fc9`, `49915b65`, `66830d34`, `253d7541`, `a6923a0f` | These exist only on the pre-rebase `origin/feat/raised-bubble-mist-pillar`, not in this branch's history | Replace them with the rebased hashes (pillar WP1 to WP4: `43ff71b9`, `ffa5fd0e`, `8a2828dd`, `e40ef757`; glass WP1 to WP4: `6d5a8fca`, `e0beb95f`, `8cec6eca`, `9bbf6775`) |
| Plans README rows | appended after the 2026-12-0x rows; bubble-optics row "Done" with superseded constants | — | Reword the rows; mark the optics glass as superseded by the soap-film plan |

## 8. Findings

| # | Severity | File | Issue |
|---|---|---|---|
| F-1 | **Blocker** | `assets/textures/*.png` (36), `crates/asset_baker/src/matte.rs` | The matte grows background through dark unit pixels connected to the frame edge, hollowing most units. In-game, matted units look ghost-like and the army mixes two looks. |
| F-2 | **Blocker** | 25 files (see §1) | `cargo fmt --check` fails, so `cargo gate quick` is red. No gate ever ran on the tree. |
| F-3 | High | `crates/client/src/raised/*`, `assets/shaders/mist_pillar.wgsl` | Feature has no production user (Q0153 "no new videos"). About 5,000 lines are exercised only by a fixture. |
| F-4 | High | `crates/asset_baker/tests/bake_integrity_tests.rs`, `crates/client/tests/soap_film_gpu_tests.rs` | Matte acceptance (B-9, G-2, quality gate) cannot detect edge-connected holes, and G-2 samples only one good atlas. A coverage-against-silhouette check over every atlas is needed. |
| F-5 | High | `docs/questions/closed/0153-thermal-tripod-raised-media.md` + 8 citing files | Question number collides with `main`'s Q0153. Renumber to Q0156. |
| F-6 | Medium | `crates/client/src/scene_controller.rs`, `raised/pillar.rs` | Two pillar children with their own 448-byte materials, plus a glass-shadow child, for **every** bubble (structures too). Spawn pillars only for raised archetypes, and share materials where the uniform allows. |
| F-7 | Medium | `crates/client/src/bubble_shader.rs` / scene setup (`NotShadowCaster`) | Unit spheres lose their cast shadow. The replacement decal is a faint light ring that does not ground units on light terrain (contact sheet, row 2). |
| F-8 | Medium | `assets/catalog/units.ron` vs branch `veo-media-requests` | The Tripod prompt framing conflicts with the raised-bubble design. Settle it before any outside clip is requested. |
| F-9 | Medium | `docs/evidence/bubble-effects-lab/bubble_effects_lab.html` | Unpinned remote script from `gstatic.com/antigravity`. The lab documents a superseded glass. |
| F-10 | Medium | provenance `ffmpeg_version: n9.1` | Atlases baked with an ffmpeg this server does not have. A local re-bake differs (isolated alpha flips), so any re-bake here churns 36 PNGs (about 217 MB per re-bake). |
| F-11 | Low | `docs/plans/README.md`, evidence, `As built` | Pre-rebase commit hashes. The README rows are out of order, and the optics row shows "Done" with removed constants. |
| F-12 | Low | `crates/sim_core/src/catalog/validation.rs` | The doc comment of `validate_hull_turning` is now attached to `validate_raised_body`. `drawn_radius` logic is duplicated, with an unreachable dome arm. |
| F-13 | Low | `crates/asset_baker/src/matte.rs` | "Byte-identical on every host" is over-claimed (`powf` sRGB, decoder-dependent input). |
| F-14 | Low | `assets/textures/pulse_bot.flipbook.ron` | `duration_ms` is added by the re-bake, which changes the playback period. It is not mentioned in the plan. |
| F-15 | Low | `crates/asset_baker/tests/bake_integrity_tests.rs` | The B-10 flicker bound (72/255) sits just above the measured worst (67.69). It looks fitted, not specified. |
| F-16 | Info | — | The simulation boundary is clean: no hashed state, no schema change, no floats, no slugs in Rust. `audit-media --strict` passes, the Veo spend is $0, clippy is green, and the raised G-1 to G-8 pass on radv. |

## 9. Salvage list

**Keep as a base (solid):**

- **`43ff71b9` (pillar WP1):** `RaisedBody` in `sim_core::catalog`, with its typed
  validation and the structure refusal. It is a clean, data-driven capability block. Fix F-12, and keep it even if
  the pillar waits.
- **`ffa5fd0e` (pillar WP2):** the lift pass (`raised/{looks,ground,lift}.rs`), capsule picking and foot box
  selection. These are well isolated and tested, and they serve any future "drawn above its footprint" unit, not
  only the Tripod.
- **`8a2828dd` (pillar WP3):** `StrikePlanes`, `FootRippleState` and the underside muzzle. They are sound and data
  driven, but should wait for a production user.
- **`6d5a8fca` (glass WP1), the infrastructure part:** provenance v2, `rebake-provenance` and the `MatteParams`
  plumbing in `media_style.ron`. The pipeline is good. Only the matte algorithm is wrong.
- **`e0beb95f` (glass WP2), the shader part:** `GlassStyleGpu`, the `film` block and premultiplied alpha. Judge it
  again on correct atlases. The glass itself (iridescent rim, clear centre) looks pleasant where a unit is
  properly opaque (`welder_drone`, `specter_android`).
- **`4041b2e8`, the burrowed flat disc** (`clip_flat` / `when_clip`), which the owner asked for.
- **The raised-bubble glass lab archive** (`docs/evidence/raised-bubble-glass-lab/`).

**Redo:**

- **`8cec6eca` (glass WP3, the re-bake): do not merge these 36 PNGs.**
  - Fix the matte first. Grow background from the edges only where pixels are *both* close to the fitted backdrop
    *and* outside a silhouette (for example, a conservative luminance-and-chroma silhouette or a distance-to-fit
    hysteresis). Cut the floor glow and shadow separately.
  - Add an every-atlas acceptance check: opaque coverage inside the unit's silhouette ≥ 99 %, measured against a
    hand-checked reference mask for a few hard atlases (`cloak_gunship`, `shock_golem`, `pulse_bot`,
    `napalm_wheeler`).
  - Re-bake **on this server's ffmpeg** (or pin one), so later re-bakes are reproducible here.
  - Show the owner an atlas contact sheet before committing the PNGs, since each re-bake adds about 217 MB to
    history.
- **`9bbf6775` (glass WP4: glass-shadow decal and `NotShadowCaster`):** re-evaluate it with the owner. On `main`
  the dark drop shadow grounds every unit, and the decal does not.
- **`e40ef757` (pillar WP4, the pillar's rendering):**
  - Spawn children only for raised archetypes (F-6).
  - Make the column read from the battle camera. At game zoom it looks like a shadow disc.
  - Land it only with a production user. That means either the owner reverses "no new videos" for the Tripod with
    upper-body framing, or another unit with media is designated raised.
- **Formatting:** run `cargo fmt` on the whole branch, then run gate quick and package on the final tree after
  the fixes.
- **Housekeeping:**
  - Renumber the question to Q0156.
  - Replace the pre-rebase hashes.
  - Mark the optics lab superseded and drop its remote script.
  - Reconcile the Tripod `veo_prompts` with `veo-media-requests`.

**Suggested split:**

1. PR 1: `RaisedBody` catalog block, lift, picking and strike planes (WP1 to WP3), formatted and gated. No
   rendering change and no PNGs.
2. PR 2: the matte pipeline with the fixed algorithm and the new acceptance check, plus a re-bake, after owner
   review of an atlas sheet.
3. PR 3: the soap-film glass and decal, judged on PR 2's atlases.
4. PR 4: the mist pillar rendering, once a raised unit has media.
