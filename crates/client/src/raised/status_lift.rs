//! Per-tick altitude lift of units a status raises off the ground (plan
//! `2026-12-08-control-spells` D-11: Graviton Beam's lift).
//!
//! # Responsibility
//! - [`StatusLifts`]: a dense [`StatusId`]-indexed table of the catalog statuses that carry a
//!   [`LiftSpec`](sim_types::LiftSpec), converted once to `f32` presentation parameters
//!   ([`LiftLook`]).
//! - [`LiftTracks`]: the client-local record, per lifted entity, of how far its rise or fall has
//!   come. A status's lift eases up over `rise_ticks` from the tick the status first appears and
//!   down over `fall_ticks` after it goes, so the record outlives the status by its fall.
//! - [`lift_status_records`]: the pass that advances the record by one tick and raises
//!   `world_pos[2]` of each lifted record by `height × ease(level)`, leaving `ground_z` (and so
//!   the shadow, which lies on `ground_z`) on the ground.
//!
//! # How it fits
//! Runs once per completed simulation snapshot, right after
//! [`lift_raised_records`](super::lift::lift_raised_records) in the tick driver and on the
//! session's initial snapshot, so the previous, current and interpolated records all carry the
//! raised altitude and every height-aware consumer (picking, bars, effect anchors, tethers)
//! follows the lifted body with no branch of its own. The simulation publishes which statuses a
//! bubble bears ([`StatusView`]); it keeps no presentation state, so the ease and the fall after
//! the status has gone live here (charter §3.2).
//!
//! # Invariants
//! - The lift is read from catalog data (`StatusSpec::lift`), never from a status or unit name
//!   (charter §3.3, C5).
//! - A record with no lift in progress is bit-identical after the pass; `ground_z` and every field
//!   but `world_pos[2]` stay unchanged on a lifted one.
//! - [`LiftTracks`] is sorted by entity and holds an entity once; its buffer is reserved at
//!   construction and retained, so steady state allocates nothing.

use sim_core::catalog::UnitCatalog;
use sim_types::{BubbleRenderInstance, EntityId, StatusId, StatusView};

/// Lifted entities whose tracks fit without growing the record's buffer.
const RESERVED_TRACKS: usize = 32;

/// A status's lift in presentation units (`f32`), converted once from its
/// [`LiftSpec`](sim_types::LiftSpec).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct LiftLook {
    /// The height the bearer is drawn at once risen, world units, positive.
    pub height: f32,
    /// Ticks (25 Hz) the rise takes, at least 1.
    pub rise_ticks: f32,
    /// Ticks (25 Hz) the fall takes after the status goes, at least 1.
    pub fall_ticks: f32,
}

/// The lift of every catalog status that has one, indexed densely by [`StatusId`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StatusLifts {
    by_status: Vec<Option<LiftLook>>,
}

impl StatusLifts {
    /// The table of `catalog`'s spell statuses. A tick count below one reads as one, so a step
    /// never divides by zero (the catalog refuses a non-positive one at load).
    #[must_use]
    pub fn from_catalog(catalog: &UnitCatalog) -> Self {
        let spells = catalog.spells();
        let by_status = (0..spells.status_count())
            .map(|index| {
                let id = StatusId(u16::try_from(index).ok()?);
                let lift = spells.status(id)?.spec.lift?;
                Some(LiftLook {
                    height: lift.height.to_f32(),
                    rise_ticks: lift.rise_ticks.to_f32().max(1.0),
                    fall_ticks: lift.fall_ticks.to_f32().max(1.0),
                })
            })
            .collect();
        Self { by_status }
    }

    /// The lift of `status`, or `None` when it lifts nothing.
    #[must_use]
    pub fn get(&self, status: StatusId) -> Option<LiftLook> {
        self.by_status.get(usize::from(status.0)).copied().flatten()
    }

    /// Whether no status of the catalog lifts.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_status.iter().all(Option::is_none)
    }
}

/// How far one entity's lift has come.
#[derive(Copy, Clone, Debug, PartialEq)]
struct LiftTrack {
    /// The lifted entity.
    entity: EntityId,
    /// The lift it rises or falls by: the highest of its lifting statuses while it bears one,
    /// the last such afterwards.
    look: LiftLook,
    /// Share of the rise reached, `0..=1`.
    level: f32,
    /// Whether the entity bears a lifting status on the current tick.
    held: bool,
}

/// The client-local record of every entity rising, held up or falling (plan
/// `2026-12-08-control-spells` D-11). Reset for each session.
#[derive(Clone, Debug, PartialEq)]
pub struct LiftTracks {
    tracks: Vec<LiftTrack>,
}

impl Default for LiftTracks {
    fn default() -> Self {
        Self {
            tracks: Vec::with_capacity(RESERVED_TRACKS),
        }
    }
}

impl LiftTracks {
    /// Forgets every track, keeping the buffer, for a new session.
    pub fn clear(&mut self) {
        self.tracks.clear();
    }

    /// Advances every track by one simulation tick from the statuses the tick publishes
    /// (`statuses`, sorted by `(entity, status)`): a track whose entity bears a lifting status
    /// rises by `1 / rise_ticks`, one whose entity no longer does falls by `1 / fall_ticks`, and a
    /// track that has fallen to the ground is dropped. A status that appears again during a fall
    /// rises from where the fall has come to.
    pub fn advance(&mut self, statuses: &[StatusView], lifts: &StatusLifts) {
        for track in &mut self.tracks {
            track.held = false;
        }
        for view in statuses {
            let Some(look) = lifts.get(view.status) else {
                continue;
            };
            match self
                .tracks
                .binary_search_by_key(&view.entity, |track| track.entity)
            {
                Ok(index) => {
                    let track = &mut self.tracks[index];
                    if !track.held || look.height > track.look.height {
                        track.look = look;
                    }
                    track.held = true;
                }
                Err(index) => self.tracks.insert(
                    index,
                    LiftTrack {
                        entity: view.entity,
                        look,
                        level: 0.0,
                        held: true,
                    },
                ),
            }
        }
        for track in &mut self.tracks {
            track.level = if track.held {
                (track.level + track.look.rise_ticks.recip()).min(1.0)
            } else {
                (track.level - track.look.fall_ticks.recip()).max(0.0)
            };
        }
        self.tracks.retain(|track| track.held || track.level > 0.0);
    }

    /// The height `entity` is drawn above its unlifted altitude on the current tick, world units:
    /// its lift's height times the eased share of the rise reached; 0 when it is not lifted.
    #[must_use]
    pub fn height_of(&self, entity: EntityId) -> f32 {
        self.tracks
            .binary_search_by_key(&entity, |track| track.entity)
            .ok()
            .and_then(|index| self.tracks.get(index))
            .map_or(0.0, |track| track.look.height * ease(track.level))
    }

    /// Raises `world_pos[2]` of each record in `records` (sorted by entity, as the snapshot
    /// publishes them) whose entity is lifted, by [`Self::height_of`].
    pub fn raise(&self, records: &mut [BubbleRenderInstance]) {
        for track in &self.tracks {
            let Ok(index) = records.binary_search_by_key(&track.entity, |record| record.entity_id)
            else {
                continue;
            };
            if let Some(record) = records.get_mut(index) {
                record.world_pos[2] += track.look.height * ease(track.level);
            }
        }
    }

    /// Number of entities lifted, rising or falling.
    #[must_use]
    pub fn len(&self) -> usize {
        self.tracks.len()
    }

    /// Whether no entity is lifted, rising or falling.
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
            "lift_tracks.tracks",
            self.tracks.as_ptr().addr(),
            self.tracks.capacity(),
        ))
    }
}

/// A smooth start and end of the rise and the fall: `3l² − 2l³` of the share `l` reached.
fn ease(level: f32) -> f32 {
    let level = level.clamp(0.0, 1.0);
    level * level * 2.0f32.mul_add(-level, 3.0)
}

/// Advances `tracks` by one tick from `statuses` and raises the lifted records of `records` (plan
/// `2026-12-08-control-spells` D-11).
// PERFORMANCE RATIONALE:
// Why: Every height-aware consumer (picking, bars, effect anchors, tethers) reads `world_pos[2]`;
//      lifting once per tick at one place spares a status lookup in each of them every frame.
// What: A per-tick in-place raise of `world_pos[2]` for the few lifted entities, found by binary
//       search in the entity-ordered records.
// Trade-off: After this point a lifted record's altitude is a presentation value, not the
//       simulation's, as for the raised bodies of `lift_raised_records`.
pub fn lift_status_records(
    records: &mut [BubbleRenderInstance],
    statuses: &[StatusView],
    lifts: &StatusLifts,
    tracks: &mut LiftTracks,
) {
    if lifts.is_empty() {
        return;
    }
    tracks.advance(statuses, lifts);
    tracks.raise(records);
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use sim_types::enums::{AnimState, ShapeKind, SilhouetteClass, WeaponVisualKind};
    use sim_types::{PlayerId, UnitTypeId};

    const LIFT: LiftLook = LiftLook {
        height: 3.75,
        rise_ticks: 4.0,
        fall_ticks: 2.0,
    };

    fn lifts() -> StatusLifts {
        StatusLifts {
            by_status: vec![None, Some(LIFT), None],
        }
    }

    fn view(entity: u32, status: u16) -> StatusView {
        StatusView {
            entity: EntityId(entity),
            status: StatusId(status),
        }
    }

    fn record(entity: u32, z: f32) -> BubbleRenderInstance {
        BubbleRenderInstance {
            entity_id: EntityId(entity),
            shape: ShapeKind::UnitSphere,
            silhouette: SilhouetteClass::LightProngs,
            unit_type: UnitTypeId(3),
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
            anim_state: AnimState::Idle,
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

    /// One tick of the pass over records of entities 1 and 2, standing at altitude 1.
    fn tick(tracks: &mut LiftTracks, statuses: &[StatusView]) -> [f32; 2] {
        let mut records = [record(1, 1.0), record(2, 1.0)];
        lift_status_records(&mut records, statuses, &lifts(), tracks);
        for record in &records {
            assert_eq!(
                record.ground_z.to_bits(),
                1.0f32.to_bits(),
                "the shadow stays"
            );
        }
        [records[0].world_pos[2], records[1].world_pos[2]]
    }

    #[test]
    fn the_rise_eases_up_over_its_ticks_and_holds() {
        let mut tracks = LiftTracks::default();
        let lifted = [view(1, 1)];
        let mut heights = Vec::new();
        for _ in 0..6 {
            heights.push(tick(&mut tracks, &lifted)[0] - 1.0);
        }
        assert!(
            heights[0] > 0.0,
            "the first tick it appears it starts to rise"
        );
        assert!(
            heights.windows(2).all(|pair| pair[1] >= pair[0]),
            "{heights:?}"
        );
        assert!((heights[3] - 3.75).abs() < 1e-5, "risen after 4 ticks");
        assert!(
            (heights[5] - 3.75).abs() < 1e-5,
            "held while it bears the status"
        );
        assert!(
            heights[0] < 3.75 / 4.0,
            "eased: slower at the start than a straight line"
        );
    }

    #[test]
    fn the_fall_runs_after_the_status_goes_and_then_the_track_is_dropped() {
        let mut tracks = LiftTracks::default();
        for _ in 0..4 {
            tick(&mut tracks, &[view(1, 1)]);
        }
        let falling = tick(&mut tracks, &[])[0] - 1.0;
        assert!(falling > 0.0 && falling < 3.75, "{falling}");
        assert_eq!(tracks.len(), 1);
        let landed = tick(&mut tracks, &[])[0];
        assert_eq!(landed.to_bits(), 1.0f32.to_bits(), "down after 2 ticks");
        assert!(tracks.is_empty());
    }

    #[test]
    fn a_status_that_returns_during_the_fall_rises_from_where_it_was() {
        let mut tracks = LiftTracks::default();
        for _ in 0..4 {
            tick(&mut tracks, &[view(1, 1)]);
        }
        let falling = tick(&mut tracks, &[])[0];
        let again = tick(&mut tracks, &[view(1, 1)])[0];
        assert!(again > falling, "rising again from the fall's height");
    }

    #[test]
    fn a_status_without_a_lift_and_an_unlifted_record_are_left_exactly() {
        let mut tracks = LiftTracks::default();
        let mut records = [record(1, 1.0), record(2, 2.5)];
        let before = records.clone();
        lift_status_records(
            &mut records,
            &[view(1, 0), view(2, 2)],
            &lifts(),
            &mut tracks,
        );
        assert_eq!(records, before);
        assert!(tracks.is_empty());
        let heights = tick(&mut tracks, &[view(2, 1)]);
        assert_eq!(heights[0].to_bits(), 1.0f32.to_bits(), "entity 1 untouched");
        assert!(heights[1] > 1.0);
    }

    #[test]
    fn a_track_whose_record_is_gone_still_falls_and_raises_nothing() {
        let mut tracks = LiftTracks::default();
        tick(&mut tracks, &[view(9, 1)]);
        assert_eq!(tracks.len(), 1);
        let heights = tick(&mut tracks, &[]);
        assert_eq!(heights, [1.0, 1.0]);
        tick(&mut tracks, &[]);
        assert!(tracks.is_empty());
    }

    #[test]
    fn the_tracks_keep_their_buffer() {
        let mut tracks = LiftTracks::default();
        let before: Vec<_> = tracks.retained_buffers().collect();
        for entity in 0..8 {
            tick(&mut tracks, &[view(entity, 1)]);
        }
        for _ in 0..3 {
            tick(&mut tracks, &[]);
        }
        tracks.clear();
        assert_eq!(tracks.retained_buffers().collect::<Vec<_>>(), before);
    }

    #[test]
    fn the_shipped_catalog_lifts_by_its_status_data_alone() {
        let catalog = sim_fixtures::shipped_catalogs().units;
        let lifts = StatusLifts::from_catalog(&catalog);
        let spells = catalog.spells();
        let lifted: Vec<_> = (0..spells.status_count())
            .filter_map(|index| {
                let id = StatusId(u16::try_from(index).ok()?);
                lifts.get(id).map(|look| (id, look))
            })
            .collect();
        assert!(!lifted.is_empty(), "a shipped status lifts");
        for (id, look) in lifted {
            let spec = spells.status(id).expect("the status").spec.lift;
            let spec = spec.expect("only a status with a lift is in the table");
            assert_eq!(look.height.to_bits(), spec.height.to_f32().to_bits());
            assert!(look.rise_ticks >= 1.0 && look.fall_ticks >= 1.0);
        }
    }
}
