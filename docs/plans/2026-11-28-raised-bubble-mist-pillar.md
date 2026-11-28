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
- An `## As built` section follows the merge.
- The sanctioned basis for an original look is Q0052 `S-6` (original looks); StarCraft II's Colossus has legs, and
  this look is not a mechanic, so no bug row and no deviation row is needed (§12, R-10).
- **Prerequisites.** WP4 and WP5 start only after `feat/bubble-optics-and-burrow` is on `main` (§9). The owner
  chose the natural soap-film glass (plan [`2026-11-28-natural-soap-film-glass`](2026-11-28-natural-soap-film-glass.md));
  it may land before or after WP4, and this plan does not depend on which glass model is current (D-12).
- **Owner answers.** Q0153 (media) was answered "Don't create new videos" and is closed: no clip is generated for
  the Tripod (WP6). Q0149 and Q0152 were answered (a): walk-under (B-209) will merge on today's movement (§9).

---

## Contents

1. [What exists today](#1-what-exists-today)
2. [Requirements and charter mapping](#2-requirements-and-charter-mapping)
3. [The prototype and what carries over](#3-the-prototype-and-what-carries-over)
4. [Design decisions](#4-design-decisions)
5. [Consumer audit: who reads a raised record](#5-consumer-audit-who-reads-a-raised-record)
6. [Tests](#6-tests)
7. [Acceptance](#7-acceptance)
8. [Work packages](#8-work-packages)
9. [Sequencing with other work](#9-sequencing-with-other-work)
10. [Stop rules](#10-stop-rules)
11. [Files](#11-files)
12. [Out of scope and recorded decisions](#12-out-of-scope-and-recorded-decisions)
13. [Risks](#13-risks)
14. [Owner questions](#14-owner-questions)

---

## 1. What exists today

**The record.** `BubbleRenderInstance` (`crates/sim_types/src/snapshot.rs`) carries `world_pos: [x, y,
altitude]`, `ground_z` (terrain under the centre, "for air unit tether/shadow projection"), `radius`, `velocity`
(world units **per tick**, from `entity.velocity`), `heading_angle_rad`, `aim_angle_rad`, `is_attacking`,
`concealment`, `selected` and the hit flashes. `Placed::new` (`crates/sim_core/src/world/snapshot.rs`) sets the
altitude to `ground_z + AIR_UNIT_ALTITUDE` (2.5, `sim_core/src/world.rs`) for `MoverType::Air` only; a
`CliffWalker` is published at `ground_z`, like a ground unit.

**The convention every consumer shares.** `world_pos[2]` is the altitude of a unit sphere's **bottom**; its drawn
centre is `world_pos[2] + radius` (`scene_controller.rs`: `altitude_offset`; `effects/struck.rs`:
`StruckBubble::of`; `indicators.rs`: `AirPose::of`). Air units already exercise every height-aware consumer:

| Consumer | File | Reads |
|---|---|---|
| Bubble transform | `scene_controller.rs` (`translation`) | `world_pos[2] + radius` |
| Health and shield bar | `indicators.rs` (`BAR_HEIGHT` 1.35, local) | child of the bubble |
| Air shadow and tether | `indicators.rs` (`AirPose::of`, shown above `AIRBORNE_HEIGHT` 0.5) | `world_pos[2] − ground_z` |
| Selection ring | `indicators.rs` (`ground_y_offset` −0.98, local) | bubble bottom |
| Unit picking | `battle_input/mod.rs` (`pick_unit`, ray–sphere on the transform) | transform |
| Box selection | `battle_input/mod.rs` (`units_in_box`, projected centre) | transform |
| Beam line | `effects/beams.rs` (`beam_line`, `StruckBubble::of(attacker)`) | drawn centre |
| Struck point, launch point | `effects/struck.rs` (`at_struck_surface`, `launch_from_shooter`) | drawn centre |
| Attack snapshot images | `battle_hud/attack_snapshots.rs` | `world_pos[2]` |
| Minimap marks and pick | `minimap/` | `x`, `y`, `ground_z` |

**Weapons and planes.** A strike event names its `EffectSource { unit_type, weapon: WeaponKey { slot, mode } }`
and its `StrikeEnds { attacker, target }` (`sim_types/src/presentation.rs`). `WeaponSlot` is `Primary`, `Ground`
or `Air`. The simulation selects the weapon against a cliff walker by DPS between the ground and the air weapon
(`UnitArchetype::weapon_against`, `sim_core/src/catalog.rs`); `WeaponSpec::target_flags` is an `AttributeFlags`
mask, not a plane, so **the plane is the slot**, and an archetype can strike air only if it has an `air_weapon`
(or a mode's `air_weapon_override`).

**The Thermal Tripod.** `units.ron` (`slug: "tripod_annihilator"`, `unit_type_id: 28`): `UnitSphere`,
`collision_radius 1.0`, `max_speed 0.126` per tick (3.15 u/s), one `weapon` `Thermal Lance Sweep`, `visual_kind:
LaserBeam`, `channeled: true`, a line splash across the target, effects `lance_beam` / `lance_burn` /
`lance_sweep`. **It has no Veo clip** (`assets/videos/` holds none), so today it cannot be presented by the
battle client (`ClientMediaError::Unavailable`, `crates/client/src/media.rs`; **verify** that a battle admitting it
refuses rather than skipping it).

**Effects that exist.** `assets/shaders/smog_volume.wgsl` ray-marches a fixed AABB through 3D textures (density,
velocity and a 32³ noise texture generated at startup by `smog_noise_texel`) with a depth prepass cut;
`assets/shaders/effects/common.wgsl` has `soft_depth_fade`, `view_z_from_ndc` and `noise_sample` (2D, over the
baked `assets/effects/fx_noise.*`, provenance `asset_baker effect-noise`); `combat_fx.wgsl` draws sprites and
beams. Plan 54 (round 11, mist field representation) concerns the retired runtime mist field (remediation D2);
nothing of it is reused.

**Render pool.** Every bubble render entity has the same children, hidden where unused, so a parked entity can take
any arrival (plan `2026-11-29-render-entity-pool` D-6); `IndicatorPose::of` is the single source of their poses.

**Transparency.** Bubbles are `AlphaMode::Blend` with no depth write; they cast shadows through the prepass vertex
stage `bubble_shadow.wgsl`, which reads `ShellUniformGpu` too. Plan 53's stage A (exact-depth shell ordering
observation) is done; stage B is out of scope (remediation §6).

**Shell uniform.** `ShellUniformGpu` (`@group(2) @binding(4)`, 64 bytes: `tint`, `rim`, `shape`, `driven`).
`driven.w` was padding; the bubble-optics branch takes it for the burrowed disc's `flat` share (its D-3).
`BubbleUniformGpu` (192 bytes) is hashed by `smog_golden_tests.rs` and must stay byte-identical.

---

## 2. Requirements and charter mapping

| Requirement | Charter | Where |
|---|---|---|
| Elevation and pillar triggered by catalog data, never by slug or id | §3.3, C5, C6 | D-1, D-2 |
| No simulation behaviour, golden, checksum or snapshot-schema change | §3.1, determinism jobs | D-3, A-1 |
| Floats only on the presentation side; the catalog stores `SimScalar` | §3.2, C7 | D-1 |
| Real rendering; no stand-in clip in production; no procedural asset under `assets/` | §1.2 | D-8, D-14, Q0153 (closed) |
| Zero steady-state allocations; no O(N²) | §3.3 | D-4, D-9, §6.3 |
| `PERFORMANCE RATIONALE` on every non-idiomatic optimization | §2.3, C11 | D-4, D-8, D-9 |
| Functions ≤ 100 lines; module and public docs | §2, C4, C8 | every WP |
| Typed `thiserror` errors in `sim_core` | §1.1, C14 | D-1 |
| Unit, integration and real-shader GPU tests; GPU lock rules | §4, §7 | §6 |

---

## 3. The prototype and what carries over

The prototype is a full-screen ray marcher (one fragment shader per screen). The game does not ray-march the
screen; it keeps the prototype's **functions and tuned values** and changes the **scaffolding**:

| Prototype (`proto.wgsl`) | Production |
|---|---|
| `mist(p, bc)`: column density (radius `mix(botR, topR, h^0.7)`, top at `bc.y − 0.55·R`, fade to `top + 0.45·R`), ground sheet (`exp(−hy/0.22)` inside `botR·spread`), downward scroll `p.y + t·flow`, radial sheet scroll `0.6·flow`, ripple band `exp(−((hy − age·ripSpd)/0.3)²)·exp(−age)` and ring `exp(−((r − 3·age)/0.3)²)·exp(−2·age)` | Ported verbatim into `assets/shaders/mist_pillar.wgsl` as `mist_density()`, with the shape constants as named `const`s citing the lab (D-8) |
| `hash3`, `noise3`, 3-octave `fbm` | Ported verbatim (analytic, no texture; D-8) |
| `ground(x, z)` analytic test terrain | A per-pillar terrain height grid in the uniform, bilinear (D-9) |
| `bodyGround(x)`: `smoothstep(−1.6, 1.6)` across the cliff | `body_ground()` on the CPU: a smooth-kernel average of the real terrain over the glide radius (D-5) |
| Lean `ax = colX − velX·lean·s²`, `s = 1 − h` | Same, in 2D, with the client's smoothed velocity in u/s and an authored cap (D-6) |
| March of 72 steps through a bounding cylinder per screen pixel | 24 column / 16 sheet steps per proxy fragment, jittered (D-8) |
| Composite: bubble front surface between mist samples | Separate blended draws: column, sheet, bubble, sorted (D-10) |
| `shadeBubble` (ported optics glass + ripple meniscus) | Not ported: the real `bubble_dome.wgsl` glass, whichever is current, plus one hook (D-12) |
| `lanceOrigin = bc + (0, −0.8R, 0.35R)` | The raised-shooter muzzle: drop 0.8 R, reach 0.35 R (D-13) |
| Mist colour `mix(mix(grey, white, h), tint·1.2, 0.3)`, emissive `band·2 + ring·1.5` in tint | Same, with `PlayerStyle::linear` as the tint |

The owner-tuned values (`owner_tuned_values.json`, world units and seconds) become the authored RON values:

| Lab key | Value | RON field (D-1) |
|---|---|---|
| `hover` | 3.0 (bubble centre above the body ground) | `hover_height` |
| `bubR` | 1.0 | not authored here: the drawn radius stays the archetype's (D-1) |
| `topR` | 1.0 | `pillar.top_radius` |
| `botR` | 0.85 | `pillar.foot_radius` |
| `spread` | 1.45 (× foot radius) | `pillar.spread` |
| `flow` | 1.8 u/s | `pillar.flow_speed` |
| `dens` | 1.2 | `pillar.density` |
| `nscale` | 3.7 | `pillar.noise_scale` |
| `lean` | 0.35 s | `pillar.lean_seconds` |
| `ripSpd` | 7.5 u/s | `pillar.ripple_speed` |
| body ramp | ±1.6 u (`bodyGround`) | `glide_radius` |
| `speed`, `cliffH`, `tint`, `stand_in_clip` | lab scene only | not authored |

The lab moved the body at 2.25 u/s; the game's Tripod moves at 3.15 u/s, so the uncapped trail would be 1.10 u
instead of the 0.79 u the owner saw. `pillar.lean_limit: 0.8` keeps the lab's largest trail (D-6, R-4).

---

## 4. Design decisions

### D-1. An explicit optional capability, `raised_body`, with authored values

**Decision.** `UnitArchetype` gains `raised_body: Option<RaisedBody>`, authored as a top-level optional key of a
unit definition in `units.ron` (structures refuse it). It is opaque presentation data, parsed and validated by
`sim_core::catalog` exactly as `effects` and `veo_prompts` are: kept on the archetype only, never copied onto an
`Entity`, never read by a system, never hashed (the invariant `catalog/effects.rs` states). Fields are `SimScalar`
(the catalog's type for authored numbers), so no float enters a simulation crate (C7 untouched); the client
converts once at session start.

```ron
// Presentation (plan 2026-11-28-raised-bubble-mist-pillar D-1): drawn raised on a mist pillar; owner-tuned
// values from the 2026-11-28 lab (docs/evidence/raised-bubble-glass-lab/).
raised_body: Some((
    hover_height: 3.0,      // bubble centre above the body ground, world units
    glide_radius: 1.6,      // half-width of the ramp the body glides over a cliff on, world units
    pillar: (
        top_radius: 1.0,    // under the bubble, world units
        foot_radius: 0.85,  // at the ground, world units
        spread: 1.45,       // ground sheet radius as a multiple of foot_radius
        flow_speed: 1.8,    // downward scroll, world units per second
        density: 1.2,       // extinction scale
        noise_scale: 3.7,   // noise cells per world unit
        lean_seconds: 0.35, // the foot trails velocity × this
        lean_limit: 0.8,    // the largest trail, world units
        ripple_speed: 7.5,  // a foot hit's ripple up the column, world units per second
    ),
    muzzle: (drop: 0.8, reach: 0.35), // a shot leaves the underside: × drawn radius down and towards the target
)),
```

Validation (typed `CatalogError` variants, one per rule; C14): every value finite and positive;
`hover_height > drawn_radius` (the bubble clears the ground); `top_radius ≤ drawn_radius`; `foot_radius > 0`;
`spread ≥ 1`; `lean_limit ≥ 0`; `muzzle.drop ≤ 1`, `muzzle.reach ≤ 1`; only on `ShapeKind::UnitSphere` archetypes.

**Why not `mover_type: CliffWalker`.** That field is locomotion and targeting (`weapon_against`, vision's
`is_air`). Keying a look on it would put the hover height, radii and flow in Rust as constants (magic numbers,
§1.1), would raise every future cliff walker identically, and could not be tuned without recompiling (C6). An
explicit capability keeps mechanics and looks apart (§3.3 "capability-driven"), and an archetype may later be a
cliff walker drawn on the ground, or a ground unit drawn raised, by data alone.

**Why not the `effects` block or a client-side file keyed by slug.** `effects` names effects from the vocabulary
for events; this is a body, not an event. A separate client file keyed by slug would duplicate identity outside the
archetype and need its own coverage check; the archetype is where every other per-unit presentation fact lives.

**Why the drawn radius is not authored here.** The bubble's radius is the archetype's `drawn_radius()` (1.0 for the
Tripod, matching the lab's `bubR`); a second radius would let the glass and its hit surface disagree.

### D-2. The client's table of raised looks

`RaisedLooks` (`crates/client/src/raised/looks.rs`, a `Resource`): a dense `Vec<Option<RaisedLook>>` indexed by
`UnitTypeId`, built once per session from the catalog, holding the converted `f32` values plus derived constants
(sheet radius, the proxy bounds of D-10). Lookup is an index; nothing names an identity.

### D-3. Presentation only: no simulation, golden or schema change

The only simulation-crate edit is the catalog field and its validation (D-1): no `sim_types` change, no snapshot
schema change, no change to `Placed::new`. **Rejected:** publishing a cliff walker's altitude from `Placed::new`.
It would change every snapshot record of a cliff walker (attack-snapshot images and replays included), make the
hover height simulation data, and serve no rule of the simulation (targeting already treats cliff walkers as both
planes). Acceptance A-1 requires every golden checkpoint, determinism job and the snapshot schema number to be
unchanged.

### D-4. One lift, at the point the client finishes a snapshot

**Decision.** `lift_raised_records(records: &mut [BubbleRenderInstance], looks: &RaisedLooks, terrain: &BodyGround)`
runs where the battle pipeline has filled the snapshot that `PresentationTimeline::begin_tick` handed out and
before `finish_tick` (`battle_pipeline/driver.rs`, **verify** the call site), over the snapshot's bubbles and over
the bubble of every attack-snapshot image (`PlayerView::attack_snapshots[i].bubble`). For a record whose
`unit_type` has a look:

```text
world_pos[2] = body_ground(x, y) + hover_height − radius     // bottom of the sphere, the shared convention
ground_z     = unchanged                                      // the real terrain under the centre
```

Because previous, current, interpolated and last-frame records all derive from lifted snapshots, every consumer of
§5 sees one consistent height, and interpolation between ticks stays continuous (the body ground is a continuous
function of position, D-5).

```text
// PERFORMANCE RATIONALE:
// Why: every height-aware consumer (picking, bars, shadows, beams, struck points) already reads world_pos[2];
//      lifting per tick at one place costs one pass over the records instead of a branch in each consumer
//      every frame.
// What: a per-tick in-place rewrite of world_pos[2] for raised archetypes, after the session fills the snapshot.
// Trade-off: after this point a raised record's altitude is a presentation value, not the simulation's;
//      the invariant is documented on the pass and audited in §5.
```

**Rejected:** a `presented_altitude(record, looks)` helper called by each consumer: ten call sites, each a chance
to forget one (the struck lookup's "previous snapshot" path would be the first to miss it).

### D-5. Body ground: a smooth average of the real terrain over the glide radius

`body_ground(x, y)` = the weighted mean of `SimMap::terrain_altitude_at` (converted to `f32`) over a fixed pattern
of 25 points (the centre and three rings of eight at `glide_radius · {1/3, 2/3, 1}`), with weights from the smooth
kernel `w(d) = (1 − (d/R)²)²`. Across a straight cliff edge this is a monotone S-ramp spanning `±glide_radius`,
equal to each level beyond it, which is the lab's `smoothstep(−1.6, 1.6)` look; on flat ground or a ramp it equals
the terrain to within the kernel's curvature (exact on planes). It is computed once per tick per raised record (in
D-4's pass), never per frame.

```text
// PERFORMANCE RATIONALE:
// Why: the body must glide over cliffs on a wide ramp; a per-frame filter over the height field would repeat
//      the same work 2–6 times per tick.
// What: a fixed 25-sample kernel, evaluated per tick per raised record with no allocation (a const pattern
//      array).
// Trade-off: the ramp is piecewise-smooth rather than analytic; 25 fixed-point lookups × at most 66 raised
//      units (two players at the 200 supply cap, 6 supply each) per tick is negligible.
```

### D-6. Lean, idle, walk and attack

The column's axis at normalised height `h` (0 at the foot, 1 at the mouth) is offset by
`lean(h) = −v_s · lean_seconds · (1 − h)²`, clamped to length `lean_limit`, where `v_s` is the record's
interpolated velocity converted to u/s (`× TICKS_PER_SECOND`) and smoothed client-side with a critically damped
filter of half-life `LEAN_SETTLE_HALF_LIFE` (0.12 s, a named constant: a stop at full speed otherwise snaps the foot
0.8 u within one 40 ms tick). The filter state lives in the pillar component (no allocation), advances on the
presented battle clock (a paused battle freezes it) and is reset when a render entity is restyled (render pool
D-5).

- **Idle:** the mist flows (downward scroll, radial sheet) with no lean.
- **Walk:** lean as above; the bubble's own motion is the record's.
- **Attack:** no pillar change; the lance leaves the underside (D-13). An attack glow in the mist is out of scope
  (§12).

### D-7. Strike planes: bubble or foot, from the attacker's weapons

**Rule.** A strike on a raised target lands **aloft** (on the bubble) when the attacker's fired weapon is in the
`Air` slot, or when the attacker's weapon set in effect (the archetype's, or the mode's named by
`WeaponKey::mode`) has an air weapon; otherwise it lands at the **foot**. The second clause follows the owner's
words "weapons that can hit air": a unit authored with twin ground and air weapons (the simulation prefers the
ground one on a DPS tie) is an anti-air shooter and aims at the bubble. Melee weapons and ground-only guns have no
air weapon and land at the foot.

**Built once.** `StrikePlanes` (`crates/client/src/raised/planes.rs`): per `UnitTypeId`, a small sorted table of
`(WeaponKey, Plane)` built at session start from the catalog (lookups are an index and a binary search over a
unit's few weapons, like `UnitEffectTables`). Events without `EffectSource` or `StrikeEnds` (synthetic) land
aloft, which is today's behaviour.

**Placement.** `at_struck_surface` (`effects/struck.rs`) gains the foot branch: for a raised target and a foot
strike, the hit point is on the pillar's foot circle towards the attacker, at radius
`foot_radius + SURFACE_MARGIN`, horizontally about the leaned foot axis, at height
`ground_z + FOOT_HIT_HEIGHT` (0.5, the event convention). The struck lookup is unchanged (by id, in the same three
places), so a killing hit on the reaped target still finds its record. Splash and area visuals are on the ground
already and are untouched.

### D-8. The mist material: the lab's density, marched inside small proxies

**Shader.** `assets/shaders/mist_pillar.wgsl`, a Bevy `Material` (`MistPillarMaterial`, `AlphaMode::Blend`,
premultiplied output like the effects shaders, no depth write, no shadow casting). The vertex stage places a shared
proxy mesh by the entity transform and applies the lean as a height-dependent shear (from the uniform), so the mesh
is never rebuilt. The fragment stage builds the view ray, intersects the analytic bounds of its part (D-10),
clips the far end at the scene depth from the depth prepass (`#ifdef DEPTH_PREPASS`, as `smog_volume.wgsl` does;
`soft_depth_fade` from `effects/common.wgsl` softens the terrain contact), marches front to back with a per-pixel
jitter, and composites with Beer–Lambert extinction exactly as the lab (`a = 1 − exp(−m·dt·3)`, emissive in the
team tint).

**Noise: analytic, ported verbatim.** The lab's `hash3`/`noise3`/3-octave `fbm` are shader arithmetic, not an
asset, so §1.2's provenance rule does not apply and the owner's tuning (noise scale 3.7) carries over exactly.
**Rejected:** the baked 2D `fx_noise` (a different look than the owner tuned, and 2D: the column needs a 3D field);
the smog's 32³ noise texture (a different spectrum; it would need its own tuning). Either remains the measured
fallback of R-2 if GPU time exceeds the budget.

```text
// PERFORMANCE RATIONALE:
// Why: a full-screen march costs every pixel; a raised unit covers a few percent of the screen.
// What: per-unit proxy meshes bound the march; 24 steps through the column and 16 through the sheet (the lab
//      used 72 through a screen-wide bound), jittered per pixel and per frame to hide banding.
// Trade-off: fewer steps resolve the noise less finely along the ray; the jitter turns banding into fine
//      temporal grain, accepted against the lab capture in WP5.
```

### D-9. Following the real terrain: a per-pillar height grid

The shader needs the terrain height under each march sample (the foot follows the actual terrain on both levels of
a cliff, the sheet spreads over it). Each pillar's uniform carries a `9 × 9` grid of `terrain_altitude_at` samples
(81 floats in 21 `vec4`) over a square of half-width `sheet_radius + lean_limit + GRID_MARGIN` centred on the
foot, sampled bilinearly in `mist_density()`. The grid is rewritten only when the foot has moved more than a
quarter cell since it was last written (compare first, so a standing unit writes nothing). The depth-prepass clip
of D-8 removes any mist the bilinear grid would put below a sharp cliff face.

```text
// PERFORMANCE RATIONALE:
// Why: the shader cannot call the simulation's height function, and a terrain height texture would add a
//      binding and an upload path for one effect.
// What: 81 heights per pillar in its own uniform, rewritten only when the foot moves a quarter cell.
// Trade-off: a cliff edge is smeared across one grid cell (about 0.5 u) in the density; the depth clip
//      keeps mist off the cliff face itself.
```

### D-10. Two proxies per pillar, and how they composite with bubbles

- **Column proxy:** a capped cylinder (shared unit mesh) from the lowest foot-grid height minus 0.05 to the mouth
  at `centre − 0.55·R + 0.45·R` (the lab's column fade top), radius `max(top_radius, foot_radius) + lean_limit +
  0.3`. It marches the column term only.
- **Sheet proxy:** a flat cylinder from the lowest grid height minus 0.05 to the highest plus `SHEET_DEPTH` (0.7:
  `exp(−0.7/0.22) ≈ 0.04`), radius `sheet_radius + lean_limit + 0.3`. It marches the sheet term only.

Each is a child entity of the bubble render entity with its own `MistPillarMaterial` handle sharing one uniform
(both parts read the same values; a `part` field selects the term). Bevy sorts blended draws by view depth of each
entity's origin (**verify** for the Bevy version in `Cargo.lock`): the column's origin (mid-height, below the bubble)
is farther from the camera, which looks down at about 58°, than the bubble's centre, so the column draws first and
the glass composites over the mist inside its lower half, the lab's order. The sheet's origin is the foot, so a
small unit standing in front of the foot draws over the sheet and one behind it is veiled by it, which a single
mesh could not do. A `depth_bias` on the column material pins "column before its own bubble" even at grazing
views. Plan 53's tie problem (equal depths of shells) does not arise: the raised centre is 2–3 u from any small
unit's in view depth. A unit standing inside the column itself sorts as one piece against it (R-5).

**Pool.** Every bubble render entity gets the two pillar children at spawn, hidden unless its archetype has a
look (render pool D-6: identical children, so any parked entity takes any arrival). `IndicatorPose::of` gains a
pillar pose so a fresh spawn and a reuse agree (render pool D-5).

### D-11. Indicators, picking, minimap, camera

- **Selection ring:** for a raised record it lies at the foot on the ground (`ground_z + SHADOW_LIFT`), not at the
  bubble's bottom, as a tall unit's selection reads in StarCraft II.
- **Health and shield bar:** unchanged code; it follows the raised bubble (`BAR_HEIGHT` above the centre).
- **Air shadow:** kept: the disc on the ground under the centre is the contact shadow the pillar foot sits in.
  **Tether:** hidden for raised records; the pillar is the visual link. The bubble's shadow-map shadow follows the
  lifted transform with no change (`bubble_shadow.wgsl`); the pillar casts none (a blended volume).
- **Picking:** `pick_unit` keeps the sphere test (the transform is raised). A second, **lower-priority** volume, a
  vertical capsule of radius `foot_radius` from `ground_z` to the bubble's bottom, picks the raised unit only when
  no bubble sphere is hit, so a small unit standing in the pillar is picked before the pillar behind it.
- **Box selection:** a raised unit is in the box if its projected centre **or** its projected foot is in the box.
- **Minimap:** unchanged (it reads `x`, `y`, `ground_z`).
- **Camera:** unchanged; WP5's capture checks that a focused raised unit and its bar stay in frame at the closest
  zoom (**verify**; a camera change is out of scope, §12).

### D-12. The ripple and the lower-glass hook, independent of the glass model

A foot strike (D-7) writes the presented battle time into the target's pillar component (`last_foot_hit`; the
newest replaces an older one: a single ripple at a time, as in the lab). Per frame, from the age `a`:

- the pillar uniform gets `a` (the shader draws the band up the column and the ring on the sheet, the lab's terms);
- the bubble gets a **lower-glass hit glow** `g = exp(−((a·ripple_speed − reach)/0.6)²)·exp(−0.6·a)`, with
  `reach` the column's height from the foot to the bubble's bottom, through a new shell lane.

**The hook.** `ShellUniformGpu` gains a fifth `vec4`, `body` (80 bytes): `x` = lower-glass hit glow `g` (0–1),
`y`–`w` zero. `bubble_dome.wgsl` reads it in one function, `lower_glass_hit_glow(g, team, screen_down, edge)`,
which adds the team colour on the screen-lower glass (`1.6·g·smoothstep(−0.3, 0.9, down)`, the lab's terms) and
is called once where the glass's emissive terms are summed. Whatever glass model is current (the optics branch's,
or the natural soap-film glass the owner chose, plan `2026-11-28-natural-soap-film-glass`) keeps the call; the function's body is the only glass-specific code this plan
adds. `bubble_shadow.wgsl` declares the same struct (same binding) and ignores the lane. `BubbleUniformGpu` stays
byte-identical, so the smog goldens hold. A record with `body = 0` draws exactly as today.

### D-13. The thermal lance and other shots leave the raised underside

`beam_line` and `launch_from_shooter` place a shot's start on the shooter's glass towards the target. For a raised
shooter the start is instead `centre − up·muzzle.drop·R + towards_target·muzzle.reach·R` (the lab's
`lanceOrigin`), read from `RaisedLooks`. The held beam's far end, its burns and the line splash are unchanged (on
the target and the ground). No weapon visual kind or effect name changes.

### D-14. Fog, cloak and presence

The pillar takes its bubble's presence (`presence_of`, `battle_pipeline/fog.rs`) every frame: hidden when the
bubble is hidden (fog, undetected cloak, housed), drawn at `CLOAK_PILLAR_SHARE` (0.35) of its density when the
bubble shows its cloak shimmer to its owner or a detector, and full otherwise. Nothing new is revealed: the pillar
lies within the unit's own footprint plus spread and shows only when the unit does. Death: the render entity is
parked with its bubble (render pool), so the pillar disappears on the shatter's frame; a dissolving pillar is out
of scope (§12).

### D-15. Lab archive

The owner-tuned lab (one lab for the pillar and the glass) is archived under
`docs/evidence/raised-bubble-glass-lab/` by WP0 of plan `2026-11-28-natural-soap-film-glass` (its D-16), in the
commit that adds both plans: `raised_bubble_glass_lab.html`, `proto.frag.glsl`, `proto.wgsl` and the final
`owner_tuned_values.json`. WP5 here adds only the evidence note `docs/evidence/2026-11-28-raised-bubble-mist-pillar.md`
(captures, frame times). The HTML loads clips by the relative path `../../../assets/videos/` (no `file:///` URL, no
symlink: C19); the stand-in clip it offers is a lab control, never production media. `docs/**` is classified in
`crates/gate/suites.ron` (C22) and C18 scans only `docs/plans/*.md`; C20 scans only `AGENTS.md` and `docs/guides/`.

---

## 5. Consumer audit: who reads a raised record

WP2 confirms each row with a test or a reading and records the result in the As built section.

| Consumer | Effect of the lift | Change |
|---|---|---|
| Bubble transform | raised | none |
| Health bar | above the raised bubble | none |
| Air shadow / tether | shadow on the ground; tether would show | tether hidden (D-11) |
| Selection ring | would float at the bubble's bottom | foot pose (D-11) |
| `pick_unit` / `units_in_box` | raised sphere | pillar capsule, foot point (D-11) |
| `beam_line`, `launch_from_shooter` | starts at the raised glass | underside muzzle (D-13) |
| `at_struck_surface` | lands on the raised glass | foot branch (D-7) |
| Attack snapshot images | raised (lifted in D-4) | none; no pillar on images (§12) |
| Minimap | unaffected | none |
| `smog/` (lab scene) | not a battle consumer | none |
| `effects/stance.rs`, `effects/systems.rs` anchors | read `ground_z` for ground looks | none (**verify** no look reads `world_pos[2]` as ground) |
| Fog admission (`fog.rs`) | reads the published point | none |
| `client_diagnostics` captures and showcase | draw the client's frames | none; the showcase has no Tripod (**verify**) |
| Tests comparing presented to simulated records | would differ for raised types | none exist for raised types (**verify**: `pipeline_presentation_tests.rs`, `simulation_diagnostics_tests.rs`) |

---

## 6. Tests

All GPU tests run through `crates/client/tests/support/gpu_run.rs` (one locked child at a time); nothing wraps
`cargo test` in `with-gpu-lock` (charter §7). The Tripod has no media, and none will be generated (Q0153, closed), so tests that draw a raised unit use
a **test catalog fixture** under `crates/client/tests/data/` that adds `raised_body` (the Tripod's authored block,
read from the real `units.ron`) to an archetype with installed media. That is a test fixture, not production media
(§1.2); production never substitutes a clip.

### 6.1 Unit tests (`#[cfg(test)]`)

- **U-1 catalog validation** (`sim_core`): each D-1 rule refuses with its own variant; the absent key is `None`;
  structures refuse the key; a valid block round-trips.
- **U-2 body ground:** flat → the terrain; plane ramp → exact; straight cliff → monotone, within `1e-4` of each
  level beyond `±glide_radius`, symmetric about the edge, continuous across it (finite differences bounded).
- **U-3 lift:** a raised record's `world_pos[2] = body_ground + hover − radius`; `ground_z` and every other field
  unchanged; a non-raised record bit-identical; attack-snapshot bubbles lifted the same.
- **U-4 lean:** `lean(0) = −v·lean_seconds` capped at `lean_limit`; `lean(1) = 0`; the filter's half-life; frozen
  while the battle clock is paused; reset on restyle.
- **U-5 strike planes:** air slot → aloft; ground-only archetype → foot; twin-weapon archetype firing its ground
  slot → aloft; a mode whose override adds or removes the air weapon; missing source → aloft.
- **U-6 foot placement:** the point is on the foot circle towards the attacker, at `ground_z + 0.5`, about the
  leaned axis; a missing record falls back as today.
- **U-7 ripple glow:** peaks at `a = reach / ripple_speed`; decays; 0 before any hit; the newest hit replaces.
- **U-8 indicator pose:** ring at the foot, tether hidden, shadow on the ground, bar above the bubble; non-raised
  poses bit-identical to today's (the existing `indicators.rs` cases still pass).
- **U-9 picking:** a ray through the bubble picks it; a ray through only the pillar picks it; a ray through a small
  unit standing in the pillar picks the small unit; box selection by foot.
- **U-10 muzzle:** a raised shooter's beam starts at the underside offset; others unchanged.
- **U-11 height grid:** samples equal `terrain_altitude_at`; rewritten only past a quarter-cell move.
- **U-12 layouts:** `MistPillarUniformGpu` and `ShellUniformGpu` (80) match their WGSL structs (naga reflection,
  as `round2_visual_tests.rs` does for `BubbleUniform`).

### 6.2 Integration tests (`crates/*/tests/`)

- **I-1 real catalog** (`client/tests/runtime_assets_tests.rs` or `runtime_catalog_tests.rs`): the shipped
  `units.ron` gives the Tripod's archetype the owner's values of §3 exactly; changing a value in a temporary copy
  changes `RaisedLooks` with no recompilation (C6 pattern).
- **I-2 shader validation** (`round2_visual_tests.rs`/`gpu_validation_tests.rs`): `mist_pillar.wgsl` compiles in
  every `SHADER_VARIANTS` entry; `bubble_dome.wgsl` and `bubble_shadow.wgsl` declare the 80-byte shell struct;
  `fragment` of `bubble_dome.wgsl` calls `lower_glass_hit_glow`.
- **I-3 smog goldens** (`smog_golden_tests.rs`): unchanged hashes (`BubbleUniformGpu` untouched).
- **I-4 determinism:** the golden replays, the throughput benchmark and every determinism job unchanged (the gate
  runs them; the catalog field is not hashed).
- **I-5 render pool** (`render_pool_tests.rs`): a parked raised entity taken by a ground arrival hides its pillar
  and resets its lean and ripple; the reverse shows them.

### 6.3 Steady state and allocation

- **S-1** (`sync_steady_state_tests.rs`): with two raised units walking, attacking and taking foot hits for 300
  frames, no asset, entity or retained buffer is added; a standing raised unit writes no pillar uniform after its
  first frame.
- **S-2** (`sync_allocation_count_tests.rs`, valgrind count of the live battle sync): zero allocations in the same
  window.

### 6.4 GPU pixel tests (`crates/client/tests/raised_body_gpu_tests.rs`, real shaders, real assets)

Each scene renders the fixture on the real terrain shader, with a reference marker for the ground point.

- **G-1 raised:** the bubble mask's centroid sits above the ground marker by the projected hover height (±10 %).
- **G-2 pillar present and tinted:** between the bubble's bottom and the ground, the column region's pixels differ
  from a no-pillar render by at least a threshold over most of its area, and their hue moves toward the owner's.
- **G-3 cliff:** with the unit over a cliff edge, mist covers the foot on both levels; the bubble's height lies
  between the levels' hover heights.
- **G-4 flow down:** two shots 0.4 s apart; the column's vertical cross-correlation peak shifts downward; mean
  coverage stays within 10 %.
- **G-5 lean:** a walking unit's foot centroid is behind the bubble's against the motion.
- **G-6 ripple:** after a foot hit, the bubble's lower-glass luminance in the team hue rises at `reach /
  ripple_speed` (±2 frames) and falls back.
- **G-7 presence:** hidden presence → the pillar changes no pixel (≤ 2, the concealment test's bound).
- **G-8 sort:** a small unit in front of the foot draws over the sheet; one behind is veiled by it.

### 6.5 Visual capture procedure (WP5)

On the physical GPU, one capture per command:
`WGPU_BACKEND=vulkan VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/radeon_icd.json with-gpu-lock <capture command>`,
writing to `~/scratch/raised-bubble/`: idle on flat ground, walking across a cliff, attacking with the lance, a
foot hit, zerglings (the Zergling analogue) round the foot, and the closest zoom. The orchestrator compares them
with the lab screenshot and shows them to the owner; the evidence note records paths and frame times with and
without 12 raised units (budget: ≤ 1.5 ms added per frame at 1920×1080 on the RX 580; R-2).

---

## 7. Acceptance

- **A-1** No golden checkpoint, determinism job result, throughput figure or snapshot schema changes; `sim_types`
  is untouched; `sim_core` changes only by the catalog field and its validation.
- **A-2** No Rust names a unit identity (C5); the look is driven only by `raised_body` in `units.ron` (C6, I-1).
- **A-3** U-1 to U-12, I-1 to I-5, S-1, S-2 and G-1 to G-8 pass; `cargo gate package` green on the final tree.
- **A-4** Strikes from weapons that can hit air land on the bubble; others at the foot, with a ripple and a
  lower-glass glow (U-5 to U-7, G-6).
- **A-5** The pillar follows the terrain on both levels of a cliff while the body glides on the authored ramp (U-2,
  G-3).
- **A-6** The capture of §6.5 is recorded with the frame-time budget met and shown to the owner.
- **A-7** No clip is generated for the Tripod and none stands in for it in production (Q0153, closed): its media
  stays unavailable, as today.

---

## 8. Work packages

Each package hands back after `cargo gate quick` and its own tests; a verifier runs `cargo gate package` (charter
§4). One building agent at a time.

| WP | Content | Depends on |
|---|---|---|
| WP0 | This plan, its README row, Q0153 filed and closed with the owner's answer (orchestrator) | — |
| WP1 | `sim_core`: `RaisedBody` type in `catalog/raised_body.rs`, parse, validation errors (U-1); the Tripod's block in `units.ron`; A-1 check | WP0 |
| WP2 | Client core: `raised/` module, `RaisedLooks`, `body_ground`, the lift pass at the driver (D-4), attack-snapshot bubbles, the §5 audit, ring/tether poses, pillar-capsule picking, box selection (U-2, U-3, U-8, U-9, I-1) | WP1 |
| WP3 | Strikes: `StrikePlanes`, foot placement in `at_struck_surface`, ripple state, muzzle in `beam_line`/`launch_from_shooter` (U-5 to U-7, U-10) | WP2 |
| WP4 | Pillar rendering: `mist_pillar.wgsl`, `MistPillarMaterial`, proxies, pool children, lean filter, height grid, presence; shell lane `body` and `lower_glass_hit_glow` (U-4, U-11, U-12, I-2, I-3, I-5, S-1, S-2, G-1 to G-8) | WP3; bubble-optics branch on `main` |
| WP5 | Evidence note (D-15; the lab is archived already), capture procedure §6.5, `DESIGN.md` client section paragraph, As built | WP4 |
| WP6 | No media generation (owner, Q0153: "Don't create new videos"). The Tripod's media stays unavailable, as today; no stand-in in production. WP6 only records this in the As built section | — |

---

## 9. Sequencing with other work

- **`feat/bubble-optics-and-burrow`** (`4041b2e8`): changes `bubble_dome.wgsl` glass constants, uses
  `ShellUniformGpu::driven.w`, and archives its lab under `docs/evidence/bubble-effects-lab/`. WP4 rebases on it
  once it is on `main`; WP4 appends the `body` lane after `driven` and adds one call and one function to
  `bubble_dome.wgsl`, away from its glass constants. WP1 to WP3 touch no file of that branch and may run first.
- **The natural soap-film glass** (owner's choice, plan `2026-11-28-natural-soap-film-glass`): D-12's hook is the
  only glass contact. Whichever glass is current when WP4 lands keeps `lower_glass_hit_glow`; the glass plan moves
  the call into its own emissive sum, not the function.
- **Q0149 / Q0152 (walk-under, B-209), both answered (a):** the walk-under line will merge on today's movement.
  This plan changes no movement. Today ground units collide with the
  Tripod's body (radius 1.0) and stand round the foot sheet (radius 1.23); under walk-under they stand inside the
  sheet and column, which D-10's two proxies and G-8 cover. The capture of §6.5 is taken on `main` with walk-under if
  it has merged by then, else on branch `colossus-c1-wip` as a preview (**verify** it builds); no merge depends on
  it.
- **Render pool** (`2026-11-29-render-entity-pool`): D-10 follows its D-5 and D-6; if it is not on `main` when
  WP4 starts, WP4 adds the children to the spawn path that exists and the pool plan inherits them.

---

## 10. Stop rules

- **SR-1** Any golden, determinism or snapshot-schema difference (A-1): stop, find the cause, never re-record.
- **SR-2** Frame time over budget after the fallbacks of R-2: stop and report figures; do not ship lower density.
- **SR-3** A shader that fails to compile or load in any variant: fail loudly (§1.2), no fallback material.
- **SR-4** If the lift breaks a consumer of §5 that cannot be fixed inside this plan, stop and amend the plan.

---

## 11. Files

| File | Change |
|---|---|
| `crates/sim_core/src/catalog/raised_body.rs` | new: `RaisedBody`, `PillarLook`, `MuzzleLook`, validation |
| `crates/sim_core/src/catalog.rs` | field on `UnitArchetype` and its definition; error variants |
| `assets/catalog/units.ron` | the Tripod's `raised_body` block |
| `crates/client/src/raised/{mod,looks,ground,lift,planes,pillar,ripple}.rs` | new module |
| `crates/client/src/battle_pipeline/driver.rs` | call the lift pass (**verify** site) |
| `crates/client/src/indicators.rs` | ring and tether poses, pillar pose |
| `crates/client/src/battle_input/mod.rs` | pillar capsule pick, foot in box selection |
| `crates/client/src/effects/struck.rs`, `effects/beams.rs` | foot branch, raised muzzle |
| `crates/client/src/scene_controller.rs`, `render_pool.rs` | pillar children, restyle |
| `crates/client/src/bubble_shader.rs` | `ShellUniformGpu::body` (80 bytes) |
| `assets/shaders/mist_pillar.wgsl` | new |
| `assets/shaders/bubble_dome.wgsl`, `bubble_shadow.wgsl` | shell struct; `lower_glass_hit_glow` |
| `crates/client/tests/raised_body_gpu_tests.rs`, `tests/data/<fixture>.ron` | new |
| existing tests named in §6 | extended |
| `docs/evidence/2026-11-28-raised-bubble-mist-pillar.md` | new (the lab archive is the glass plan's WP0) |
| `DESIGN.md` | client presentation paragraph |

---

## 12. Out of scope and recorded decisions

- **Legs** (owner, rejected).
- **A pillar on attack-snapshot images:** images show the raised bubble only; they are brief, separate from the
  render pool, and the pillar would double that pool's work.
- **A dissolving pillar on death:** the render pool parks the entity on the shatter frame; holding a pillar after
  death needs state the pool deliberately does not keep. Revisit with a death effect in `effects.ron`.
- **An attack glow or heat shimmer in the mist:** not asked; the lance is the attack's look.
- **Camera framing changes:** none planned; WP5 checks the closest zoom.
- **Walk-under (B-209):** a movement change (Q0149, Q0152 answered (a)), not made here.
- **A minimap symbol for tall units:** not asked.
- **Hull hit flash on foot hits:** the record's `hull_hit_flash` is the shell's generic hit response and stays as
  published for every hit; the ripple adds the foot's story. Separating them would need per-event hull flashes.
- **Other raised units:** any archetype may take `raised_body` by data; none other is assigned here.

---

## 13. Risks

- **R-1 Sorting at grazing views:** the column could draw after its bubble. Mitigation: `depth_bias` (D-10), G-8.
- **R-2 GPU time:** many raised units at close zoom. Mitigations in order: fewer steps at small screen size (steps
  scaled by projected proxy height), the smog's noise texture instead of analytic fbm, a half-resolution target.
- **R-3 Cliff smear:** the 9×9 grid smears a cliff across a cell. Mitigation: the depth clip; a 13×13 grid if G-3
  shows mist on a cliff face.
- **R-4 Lean at game speed:** 3.15 u/s gives 1.10 u uncapped; the cap 0.8 keeps the lab's look; the owner may
  retune `lean_seconds` or `lean_limit` in data.
- **R-5 A unit inside the column** sorts as one piece against it; at walk-under densities a unit may flicker in
  front of or behind the column. Mitigation if seen: split the column into two stacked proxies.
- **R-6 Glass rework collision:** D-12's hook isolates it; the risk is a merge conflict in one call site.
- **R-7 Media:** no clip will be generated (Q0153, closed), so the Tripod still cannot be presented in a real
  battle; the feature is verified on the fixture, and on the Tripod only if the owner later supplies media.
- **R-8 Consumer missed by the audit:** a look reading `world_pos[2]` as ground for a raised unit. Mitigation: §5
  audit, G-1 to G-3.
- **R-9 Pick confusion:** the pillar capsule could steal clicks meant for the ground behind it. It is lower
  priority than units, and `TERRAIN_OCCLUSION_MARGIN` still applies.
- **R-10 SC2 parity reading:** someone may file the raised look as a deviation. It is a look (S-6), not a mechanic;
  targeting already treats the Tripod as both planes.

---

## 14. Owner questions

- **Q0153** (filed with this plan, answered and closed 2026-11-28): Veo clips for the Thermal Tripod framed for a
  raised bubble. Answer: "Don't create new videos." WP6 generates nothing; the Tripod's media stays unavailable, as
  today, and no stand-in clip is used in production.

---

## As built

Built on branch `feat/raised-bubble-mist-pillar` (on top of `feat/bubble-optics-and-burrow` merge `a648f82c`):

- **WP1 (`3773c1da`):** Added `RaisedBody`, `PillarLook`, and `MuzzleLook` in `crates/sim_core/src/catalog/raised_body.rs` with typed `CatalogError` rules in `catalog/validation.rs`, wired `UnitArchetype::raised_body` as opaque presentation data (not copied to entities, not hashed), and authored `tripod_annihilator`'s owner-tuned block in `assets/catalog/units.ron`. Snapshot schema, golden replays, and determinism are unchanged.
- **WP2 (`7c55f0f4`):** Added `crates/client/src/raised/{mod,looks,ground,lift}.rs` (`RaisedLooks`, 25-sample `body_ground`, `lift_raised_records`, `lift_attack_snapshots`), hooked the single lift pass in `battle_pipeline/driver.rs`, updated `indicators.rs` (foot-level selection ring, hidden air tether), and added lower-priority pillar-capsule picking and foot-point box selection in `battle_input/mod.rs`.
- **WP3 (`8e133bc5`):** Added `crates/client/src/raised/{planes,ripple}.rs` (`StrikePlanes`, `FootRippleState`), routed ground-only/melee strikes on raised targets to the pillar foot in `effects/struck.rs` and `effects/systems.rs` while keeping air-capable attackers aloft, and placed raised-shooter beams and projectile launches at the underside muzzle in `effects/beams.rs` and `effects/struck.rs`.
- **WP4 (`7b4f6fc9`):** Added `assets/shaders/mist_pillar.wgsl` and `crates/client/src/raised/pillar.rs` (`MistPillarMaterial`, split column/sheet proxy children attached in `scene_controller.rs` with reset on render-pool reuse, critically damped lean filter, `9 × 9` terrain height grid, presence scaling), extended `ShellUniformGpu` to 80 bytes with `body` (`crates/client/src/bubble_shader.rs`, `bubble_dome.wgsl`, `bubble_shadow.wgsl`), added `lower_glass_hit_glow` in `bubble_dome.wgsl`, and landed unit/integration/steady-state/valgrind/GPU pixel tests (`crates/client/tests/raised_body_gpu_tests.rs`, `crates/gate/suites.ron`).
- **WP5/WP6 (`docs` commit):** Recorded `DESIGN.md`, `docs/plans/README.md`, and [`docs/evidence/2026-11-28-raised-bubble-mist-pillar.md`](../evidence/2026-11-28-raised-bubble-mist-pillar.md).
  - **§5 consumer audit confirmation:** Verified against the built code: `scene_controller.rs` and `indicators.rs` read lifted `world_pos[2]` and `ground_z` as planned (ring at foot, tether hidden); `battle_input/mod.rs` picks bubble sphere before pillar capsule and box-selects either centre or foot; `effects/struck.rs` and `effects/beams.rs` use the foot branch (incorporating live foot lean) and underside muzzle; `lift_attack_snapshots` lifts attack-snapshot bubbles with no pillar children; minimap, `smog/`, and `fog.rs` are unaffected; `effects/stance.rs` `anchors()` reads `bubble.ground_z` for ground looks and `altitude + lift` for body looks, and uses `sync_bubble_stance_shell` so `ShellUniformGpu::body` from `update_pillars_system` is preserved; `assets/scenarios/` has no `tripod_annihilator` (showcase unaffected); `pipeline_presentation_tests.rs` and `simulation_diagnostics_tests.rs` run `DEFAULT_BATTLE_SCENARIO` with no raised archetypes.
  - **WP6 (Q0153):** No Veo clips were generated; `tripod_annihilator` media remains unavailable in production (`ClientMediaError::Unavailable`) with no stand-in clip or procedural asset.
  - **Deferred §6.5 gate:** Unit, integration, steady-state, Valgrind DHAT, and `lavapipe` GPU pixel tests (`G-1..G-8`) passed on this dev machine; physical RX 580 (`radv`) visual captures and the `<= 1.5 ms` / 12-unit frame-time gate (§6.5) were deferred to the main machine prior to merging.
