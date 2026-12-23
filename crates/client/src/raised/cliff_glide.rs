//! Per-tick height glide of cliff walkers (plan `2026-12-10-cliff-walkers-and-jumpers` D-9).
//!
//! # Responsibility
//! - [`GlideWalkers`]: a dense [`UnitTypeId`]-indexed table of the archetypes whose capability
//!   `cliff_traversal` steps over cliffs without jumping (walkers), read once from the catalog.
//! - [`CliffGlides`]: the client-local drawn height of every walker present, which moves toward
//!   the snapshot's height by first-order lag with the time constant [`GLIDE_TIME_CONSTANT_TICKS`]
//!   (0.25 Normal seconds, 5.0.14's `Glide` on the walker's footprint). A walker stepping off a
//!   cliff is drawn lowering over the next quarter second instead of snapping down a level.
//! - [`glide_walker_records`]: the pass that advances the glide by one tick and writes the drawn
//!   height into `world_pos[2]`, leaving `ground_z` (and so the shadow) on the true terrain.
//!
//! # How it fits
//! Runs once per completed simulation snapshot, after the raised and status lifts, in the tick
//! driver and on the session's initial snapshot, so the previous, current and interpolated
//! records all carry the glided height and every height-aware consumer (picking, bars, effect
//! anchors) follows the drawn body. The simulation keeps no presentation state (charter §3.2),
//! so the glide lives here. A jumper needs no glide: the snapshot already draws its flight on
//! an arc that begins and ends on the ground (`CliffJumpView`).
//!
//! # Invariants
//! - Walkers are found from catalog data (`cliff_traversal` without `jump`), never from a unit
//!   name (charter §3.3, C5).
//! - A record that is no walker's is bit-identical after the pass; on a walker's record only
//!   `world_pos[2]` changes.
//! - A walker's first record shows its snapshot height (no glide from nowhere); a track whose
//!   walker left the snapshot is dropped.
//! - [`CliffGlides`] is sorted by entity and holds an entity once; its buffer is reserved at
//!   construction and retained, so steady state allocates nothing.

use sim_core::catalog::UnitCatalog;
use sim_types::{BubbleRenderInstance, EntityId, UnitTypeId, TICKS_PER_SECOND};

/// Walkers whose tracks fit without growing the record's buffer.
const RESERVED_TRACKS: usize = 64;

/// How many times faster than Normal the game clock runs: the 25 Hz tick is the Faster speed,
/// at which one Normal second lasts `1 / 1.4` game seconds (the catalog's other conversions,
/// e.g. `seconds × 25 ÷ 1.4`, use the same ratio).
const FASTER_OVER_NORMAL: f32 = 1.4;

/// The glide's time constant in Normal seconds (5.0.14 footprint `Glide` over 0.25 s; plan
/// C1, C2).
const GLIDE_NORMAL_SECONDS: f32 = 0.25;

/// The glide's time constant in simulation ticks: 0.25 Normal s is 4.46 ticks at 25 Hz.
pub const GLIDE_TIME_CONSTANT_TICKS: f32 =
    GLIDE_NORMAL_SECONDS * TICKS_PER_SECOND as f32 / FASTER_OVER_NORMAL;

/// The archetypes that glide over cliffs, indexed densely by [`UnitTypeId`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GlideWalkers {
    by_type: Vec<bool>,
}

impl GlideWalkers {
    /// The table of `catalog`'s walkers: every archetype whose `cliff_traversal` capability has no
    /// jump.
    #[must_use]
    pub fn from_catalog(catalog: &UnitCatalog) -> Self {
        let mut by_type = Vec::new();
        for arch in catalog.archetypes() {
            let walks = arch
                .capabilities
                .cliff_traversal
                .is_some_and(|traversal| !traversal.is_jumper());
            if !walks {
                continue;
            }
            let index = usize::from(arch.unit_type_id.0);
            if by_type.len() <= index {
                by_type.resize(index + 1, false);
            }
            by_type[index] = true;
        }
        Self { by_type }
    }

    /// The table that marks exactly `walkers` (for tests and tools that build no catalog).
    #[must_use]
    pub fn of(walkers: &[UnitTypeId]) -> Self {
        let mut by_type = Vec::new();
        for walker in walkers {
            let index = usize::from(walker.0);
            if by_type.len() <= index {
                by_type.resize(index + 1, false);
            }
            by_type[index] = true;
        }
        Self { by_type }
    }

    /// Whether units of `unit_type` glide over cliffs.
    #[must_use]
    pub fn contains(&self, unit_type: UnitTypeId) -> bool {
        self.by_type
            .get(usize::from(unit_type.0))
            .copied()
            .unwrap_or(false)
    }

    /// Whether the catalog has no walker.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        !self.by_type.contains(&true)
    }
}

/// One walker's drawn height.
#[derive(Copy, Clone, Debug, PartialEq)]
struct GlideTrack {
    /// The walker.
    entity: EntityId,
    /// The height it is drawn at on the current tick, world units (`world_pos[2]`).
    drawn: f32,
    /// Whether the current tick's snapshot holds it.
    seen: bool,
}

/// The client-local drawn height of every walker present (plan
/// `2026-12-10-cliff-walkers-and-jumpers` D-9). Reset for each session.
#[derive(Clone, Debug, PartialEq)]
pub struct CliffGlides {
    tracks: Vec<GlideTrack>,
}

impl Default for CliffGlides {
    fn default() -> Self {
        Self {
            tracks: Vec::with_capacity(RESERVED_TRACKS),
        }
    }
}

impl CliffGlides {
    /// Forgets every track, keeping the buffer, for a new session.
    pub fn clear(&mut self) {
        self.tracks.clear();
    }

    /// Advances every walker's drawn height by one tick toward its record's height in `records`
    /// (sorted by entity, as the snapshot publishes them) and writes it back into the record.
    ///
    /// Each tick closes the share `1 − e^(−1 / τ)` of the gap, `τ` being
    /// [`GLIDE_TIME_CONSTANT_TICKS`], so after `n` ticks a step of height `h` has `h e^(−n / τ)`
    /// left. A walker new to the snapshot starts at its record's height; a housed record (drawn
    /// nowhere) is skipped, and a track whose walker is gone is dropped.
    pub fn advance(&mut self, records: &mut [BubbleRenderInstance], walkers: &GlideWalkers) {
        let gain = 1.0 - (-GLIDE_TIME_CONSTANT_TICKS.recip()).exp();
        for track in &mut self.tracks {
            track.seen = false;
        }
        for record in records.iter_mut() {
            if record.housed || !walkers.contains(record.unit_type) {
                continue;
            }
            let target = record.world_pos[2];
            match self
                .tracks
                .binary_search_by_key(&record.entity_id, |track| track.entity)
            {
                Ok(index) => {
                    let track = &mut self.tracks[index];
                    track.drawn = (target - track.drawn).mul_add(gain, track.drawn);
                    track.seen = true;
                    record.world_pos[2] = track.drawn;
                }
                Err(index) => self.tracks.insert(
                    index,
                    GlideTrack {
                        entity: record.entity_id,
                        drawn: target,
                        seen: true,
                    },
                ),
            }
        }
        self.tracks.retain(|track| track.seen);
    }

    /// The height `entity` is drawn at on the current tick, world units; `None` for an entity
    /// that is no walker present.
    #[must_use]
    pub fn drawn_height(&self, entity: EntityId) -> Option<f32> {
        self.tracks
            .binary_search_by_key(&entity, |track| track.entity)
            .ok()
            .and_then(|index| self.tracks.get(index))
            .map(|track| track.drawn)
    }

    /// Number of walkers tracked.
    #[must_use]
    pub fn len(&self) -> usize {
        self.tracks.len()
    }

    /// Whether no walker is tracked.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
    }

    /// The record's buffer, as `(name, address, capacity in elements)`.
    ///
    /// Evidence for the steady-state tests; not part of the record's interface.
    #[doc(hidden)]
    pub fn retained_buffers(&self) -> impl Iterator<Item = (&'static str, usize, usize)> + '_ {
        std::iter::once((
            "cliff_glides.tracks",
            self.tracks.as_ptr().addr(),
            self.tracks.capacity(),
        ))
    }
}

/// Advances `glides` by one tick and writes each walker's drawn height into `records` (plan
/// `2026-12-10-cliff-walkers-and-jumpers` D-9).
// PERFORMANCE RATIONALE:
// Why: Every height-aware consumer (picking, bars, effect anchors) reads `world_pos[2]`; gliding
//      once per tick at one place spares a walker lookup in each of them every frame.
// What: A per-tick in-place rewrite of `world_pos[2]` for the walkers, tracked in an
//       entity-sorted buffer reserved once, skipped outright when the catalog has no walker.
// Trade-off: After this point a walker's altitude is a presentation value, not the
//       simulation's, as for the raised bodies of `lift_raised_records`.
pub fn glide_walker_records(
    records: &mut [BubbleRenderInstance],
    walkers: &GlideWalkers,
    glides: &mut CliffGlides,
) {
    if walkers.is_empty() {
        return;
    }
    glides.advance(records, walkers);
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use sim_types::enums::{AnimState, ShapeKind, SilhouetteClass, WeaponVisualKind};
    use sim_types::PlayerId;

    const WALKER: UnitTypeId = UnitTypeId(5);
    const OTHER: UnitTypeId = UnitTypeId(2);

    fn record(entity: u32, unit_type: UnitTypeId, z: f32) -> BubbleRenderInstance {
        BubbleRenderInstance {
            entity_id: EntityId(entity),
            shape: ShapeKind::UnitSphere,
            silhouette: SilhouetteClass::LightProngs,
            unit_type,
            owner: PlayerId(0),
            world_pos: [4.0, 5.0, z],
            ground_z: z,
            radius: 0.5,
            velocity: [0.0, 0.0],
            heading_angle_rad: 0.0,
            aim_angle_rad: 0.0,
            is_attacking: false,
            weapon_visual: WeaponVisualKind::None,
            attack_target_pos: None,
            anim_state: AnimState::Walk,
            attack_swing: None,
            hp_ratio: 1.0,
            construction_hp_ratio: None,
            raises_itself: false,
            shield_ratio: 0.0,
            shield_hit_flash: 0.0,
            hull_hit_angle_rad: 0.0,
            hull_hit_flash: 0.0,
            build_or_queue_progress: None,
            selected: false,
            concealment: sim_types::Concealment::None,
            stance: sim_types::StanceView::default(),
            status: sim_types::StatusFlags::default(),
            barrier_ratio: 0.0,
            speed_boosted: false,
            housed: false,
            mode_zone: None,
            cliff_jump: None,
            carried: None,
        }
    }

    /// Runs the pass once over a walker (entity 1) and a non-walker (entity 2), both at `z`,
    /// and returns their drawn heights.
    fn tick(glides: &mut CliffGlides, z: f32) -> [f32; 2] {
        let mut records = [record(1, WALKER, z), record(2, OTHER, z)];
        glide_walker_records(&mut records, &GlideWalkers::of(&[WALKER]), glides);
        [records[0].world_pos[2], records[1].world_pos[2]]
    }

    #[test]
    fn the_time_constant_is_a_quarter_normal_second_in_ticks() {
        assert!((GLIDE_TIME_CONSTANT_TICKS - 4.464_286).abs() < 1e-4);
    }

    #[test]
    fn a_new_walker_shows_its_snapshot_height() {
        let mut glides = CliffGlides::default();
        assert_eq!(tick(&mut glides, 6.0), [6.0, 6.0]);
        assert_eq!(glides.drawn_height(EntityId(1)), Some(6.0));
        assert_eq!(glides.drawn_height(EntityId(2)), None);
    }

    /// P-15: after one time constant the drawn height is within 1/e of a cliff step. The tick
    /// grid brackets τ = 4.46: four ticks leave more than 1/e of the step, five leave less, and
    /// every tick leaves exactly `e^(−n / τ)`.
    #[test]
    fn a_step_down_glides_within_one_over_e_after_one_time_constant() {
        let (high, low) = (6.0_f32, 3.0_f32);
        let step = high - low;
        let mut glides = CliffGlides::default();
        tick(&mut glides, high);
        let mut left = Vec::new();
        for _ in 0..8 {
            let [walker, other] = tick(&mut glides, low);
            assert!(
                (other - low).abs() < f32::EPSILON,
                "a non-walker never glides"
            );
            left.push((walker - low) / step);
        }
        for (n, share) in (1_u8..).zip(&left) {
            let expected = (-f32::from(n) / GLIDE_TIME_CONSTANT_TICKS).exp();
            assert!(
                (share - expected).abs() < 1e-5,
                "tick {n}: {share} vs {expected}"
            );
        }
        let one_over_e = (-1.0_f32).exp();
        assert!(left[3] > one_over_e && left[4] < one_over_e, "{left:?}");
        assert!(left.windows(2).all(|pair| pair[1] < pair[0]), "monotone");
    }

    #[test]
    fn a_walker_on_level_ground_is_unchanged() {
        let mut glides = CliffGlides::default();
        for _ in 0..5 {
            assert_eq!(tick(&mut glides, 2.0), [2.0, 2.0]);
        }
    }

    #[test]
    fn a_departed_walker_is_forgotten_and_returns_at_its_height() {
        let mut glides = CliffGlides::default();
        tick(&mut glides, 6.0);
        let walkers = GlideWalkers::of(&[WALKER]);
        glide_walker_records(&mut [record(2, OTHER, 0.0)], &walkers, &mut glides);
        assert!(glides.is_empty());
        assert_eq!(tick(&mut glides, 3.0), [3.0, 3.0]);
    }

    #[test]
    fn a_housed_walker_keeps_no_track() {
        let mut glides = CliffGlides::default();
        let mut housed = record(1, WALKER, 4.0);
        housed.housed = true;
        glide_walker_records(
            std::slice::from_mut(&mut housed),
            &GlideWalkers::of(&[WALKER]),
            &mut glides,
        );
        assert!(glides.is_empty());
        assert!((housed.world_pos[2] - 4.0).abs() < f32::EPSILON);
    }

    #[test]
    fn steady_state_keeps_the_buffer() {
        let mut glides = CliffGlides::default();
        let before: Vec<_> = glides.retained_buffers().collect();
        for z in [6.0, 3.0, 3.0, 4.0] {
            tick(&mut glides, z);
        }
        assert_eq!(before, glides.retained_buffers().collect::<Vec<_>>());
    }

    #[test]
    fn the_shipped_catalog_marks_its_walker_and_not_its_jumper() {
        let catalog = sim_fixtures::shipped_catalogs().units;
        let walkers = GlideWalkers::from_catalog(&catalog);
        let mut walking = 0;
        for arch in catalog.archetypes() {
            let spec = arch.capabilities.cliff_traversal;
            let walks = spec.is_some_and(|traversal| traversal.jump.is_none());
            assert_eq!(walkers.contains(arch.unit_type_id), walks, "{}", arch.slug);
            walking += usize::from(walks);
        }
        assert!(walking >= 1, "the shipped catalog has a cliff walker");
        assert!(!walkers.is_empty());
    }
}
