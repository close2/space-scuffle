# Blueprint: a Raised Bubble on a Mist Pillar for Tall Units (Thermal Tripod)

The owner's decision (chat, 2026-11-28, binding; design approved after a WebGL2 prototype the owner tuned):

1. The Thermal Tripod's bubble (`tripod_annihilator`, the Colossus analogue, `mover_type: CliffWalker`) is drawn
   **raised** well above the ground, so it reads as a tall unit that small units walk under and anti-air reaches.
2. **No legs.** Imitating legs is rejected as too complicated.
3. Beneath the raised bubble a **mist pillar** flows downward from the bubble's underside to the ground and spreads
   out where it meets the terrain. The pillar is the unit's body for ground contact: the hits of melee and
   ground-only weapons land at the **pillar foot** and send a **ripple** up the mist into the bubble's lower glass;
   the hits of weapons that can strike air land on the **bubble**.
4. Presentation only: no simulation behaviour, golden replay or checksum moves.

The design in one paragraph: a new optional, data-only presentation capability on the archetype, `raised_body`,
authored in `assets/catalog/units.ron` with the owner-tuned values, is parsed by `sim_core::catalog` as opaque
presentation data (like `effects` and `veo_prompts`), never copied onto an entity and never hashed. The client
builds a dense table of these looks per `UnitTypeId` at session start. When the session finishes filling a
snapshot, one client pass **lifts** every record of a raised archetype: its `world_pos[2]` becomes the smoothed
"body ground" (terrain averaged over the authored glide radius, so the body glides over a cliff on a ±1.6 u ramp)
plus the hover height minus the radius, while `ground_z` keeps the real terrain under the centre. Every consumer
that already places air units (picking, health bar, air shadow, beam ends, struck points, projectile launches)
then places the raised bubble correctly, without changes. Each bubble render entity gains two hidden pillar
children (a **column** proxy and a **ground sheet** proxy, so each sorts on its own against small units) with one
`MistPillarMaterial` that ray-marches the prototype's `mist()` density inside its proxy only, clipped by the scene
depth and following the real terrain through a small height grid. A strike-plane table, built from the attacker's
weapons in the catalog, decides per event whether a hit lands on the bubble or at the foot; a foot hit starts a
ripple whose arrival lights the lower glass through one named shell hook that is independent of the glass model.

**Status of this document:** a stage 1 blueprint under charter §6, written on 2026-11-28 against `main` at
`cd11ec75` and re-checked against `6c5bb163` (the base of branch `feat/raised-bubble-mist-pillar`; nothing in
between touches a file this plan changes), the prototype in the orchestrator's scratch directory (`colossus-mist/`: `proto.wgsl`, validated with
naga, and `index.html`/`proto.frag.glsl`, the WebGL2 lab the owner tuned), and branch
`feat/bubble-optics-and-burrow` (committed `4041b2e8`, not yet on `main`; plan
`2026-11-28-bubble-optics-and-burrowed-disc`).

- Line numbers drift, so search for the quoted symbol.
- Claims not confirmed while planning are marked **verify**.
- Later decisions are appended as `## Amendment N (orchestrator, YYYY-MM-DD): <decision>`, numbered from 1.
- An `## Amendment 1 (orchestrator, 2026-11-29): landing on `main` in steps, no raised archetype in production data yet

Decided by plan [`2026-11-30-unit-matte-v2-and-glass-landing`](2026-11-30-unit-matte-v2-and-glass-landing.md) §7
after the review `docs/reviews/2026-11-29-raised-bubble-mist-pillar-review.md` (findings F-3, F-5, F-6, F-11,
F-12). The branch is never merged; its commits land in steps:

- **Step (a), WP-R:** WP1 to WP3 (the catalog block, the lift, picking, strike planes, ripple state and the
  underside muzzle) are cherry-picked, formatted and fixed up (F-12: `validate_raised_body` now runs on the
  converted archetype and calls `UnitArchetype::drawn_radius`, so the duplicated rule and its unreachable dome arm
  are gone, and `validate_hull_turning` has its doc comment back).
- **D-1 changed for now: no shipped archetype carries `raised_body`.** A raised record is lifted by `hover_height`,
  and without WP4 nothing would draw the pillar under it. The Tripod's owner-tuned block therefore moves from
  `assets/catalog/units.ron` into the test fixture `crates/client/tests/data/raised_body_fixture.ron`, and I-1
  authors it on a temporary catalog copy. The tests pin the absence in the shipped catalog. The block returns to
  `units.ron` with step (d).
- **Step (d), WP-P:** WP4 (the pillar rendering) is rewritten for F-6 (pillar children only for archetypes in
  `RaisedLooks`, shared materials where the uniform allows, a column that reads at battle zoom). It lands only when
  a raised archetype has media framed for the raised bubble, after the Tripod's prompt is reconciled with
  `veo-media-requests` (F-8). U-4, U-11, U-12, I-2 to I-5, S-1, S-2 and G-1 to G-8 land with it.
- **Q0157:** the media question was filed on the branch as Q0153, a number `main` had already given out. It is
  renumbered to Q0157 (`docs/questions/closed/0157-thermal-tripod-raised-media.md`), and this plan cites the new
  number.

---

## As built

**On `main` (step (a), WP-R of plan `2026-11-30-unit-matte-v2-and-glass-landing`):**

- **WP1** (cherry-pick of the branch's `43ff71b9`): `RaisedBody`, `PillarLook` and `MuzzleLook` in
  `crates/sim_core/src/catalog/raised_body.rs`, nine typed `CatalogError` variants, `UnitArchetype::raised_body` as
  opaque presentation data (never copied to an entity, never hashed), and the structure refusal
  (`RefusedRaisedBody`). The Tripod's block is not in `units.ron` (Amendment 1).
- **WP2** (cherry-pick of `ffa5fd0e`): `crates/client/src/raised/{mod,looks,ground,lift}.rs` (`RaisedLooks`,
  25-sample `body_ground`, `lift_raised_records`, `lift_attack_snapshots`), the lift pass in
  `battle_pipeline/driver.rs` and `session.rs`, the foot ring and hidden tether in `indicators.rs`, and pillar-capsule
  picking and foot box selection in `battle_input/mod.rs`.
- **WP3** (cherry-pick of `8a2828dd`, with the branch's `2e50d595` `bend: None` test fix): `raised/{planes,ripple}.rs`
  (`StrikePlanes`, `FootRippleState`), foot placement in `effects/struck.rs` and `effects/systems.rs`, and the
  underside muzzle in `effects/beams.rs` and `effects/struck.rs`. Inert in production: no shipped archetype is raised.
- **Fix-up:** `cargo fmt`, F-12 (Amendment 1), U-1's shipped-catalog test rewritten to pin the absence and to load an
  authored block through the loader, I-1 rewritten on the fixture.
- **Tests on `main`:** U-1, U-2, U-3, U-5 to U-10 and I-1. The commit hashes and test runs are in
  [`docs/evidence/2026-11-28-raised-bubble-mist-pillar.md`](../evidence/2026-11-28-raised-bubble-mist-pillar.md).
- **Not landed:** WP4 (the pillar rendering, its shader, the shell `body` lane and `lower_glass_hit_glow`) and its
  tests, which wait for step (d). No snapshot schema, golden, checksum or simulation behaviour changed.

**On branch `feat/raised-bubble-mist-pillar-rebased` (for the record; superseded by the lines above):** WP1 to WP4
were built as `43ff71b9`, `ffa5fd0e`, `8a2828dd` and `e40ef757` (before the rebase: `3773c1da`, `7c55f0f4`,
`8e133bc5`, `7b4f6fc9`), with the evidence commit `bd8e5d0d`. Its unit, integration, steady-state, Valgrind and
`lavapipe` `G-1..G-8` tests passed on the author's machine; `raised_body_end_to_end_g1_to_g8` also passed on `radv`
in the review. The branch's §5 consumer audit (scene controller and indicators read the lifted `world_pos[2]` and
`ground_z`; picking tries the sphere before the capsule; struck points and beams use the foot branch and the
underside muzzle; attack snapshots are lifted without pillar children; minimap, smog and fog are unaffected; no
scenario places a `tripod_annihilator`) holds for the landed code, which is the same apart from formatting.
