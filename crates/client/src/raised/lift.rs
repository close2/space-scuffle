//! Per-tick snapshot altitude lift pass for raised unit archetypes (plan
//! `2026-11-28-raised-bubble-mist-pillar` D-4).
//!
//! # Responsibility
//! Rewrites `world_pos[2]` of every [`BubbleRenderInstance`] whose `unit_type` has an entry in
//! [`RaisedLooks`] to `body_ground(x, y) + hover_height - radius`, while leaving `ground_z`
//! untouched as the real terrain beneath the centre.
//!
//! # How it fits
//! Runs once per completed simulation snapshot (after `SimWorld::step_into` and before
//! `BattleFrameState::finish_tick` in [`crate::battle_pipeline::driver`], on the initial snapshot
//! in [`crate::battle_pipeline::session::BattleSession::prepare`], and on
//! [`AttackSnapshotView::bubble`] entries when [`sim_core::SimWorld::write_player_view`] fills
//! [`PlayerView`](sim_types::PlayerView) in [`crate::battle_hud::model`]). Because previous,
//! current, interpolated and attack-snapshot records all derive from lifted snapshots, every
//! height-aware consumer sees one consistent presentation altitude with continuous interpolation.
//!
//! # Invariants
//! - Non-raised records are bit-identical after the pass.
//! - `ground_z` and every field other than `world_pos[2]` remain unchanged on raised records.
//! - Zero heap allocations.

use sim_map::SimMap;
use sim_types::{AttackSnapshotView, BubbleRenderInstance};

use super::ground::body_ground;
use super::looks::{RaisedLook, RaisedLooks};

/// Lifts a single render record in place according to `look` and `map`.
///
/// Sets `record.world_pos[2]` (the bottom of the drawn bubble sphere) to
/// `body_ground(x, y) + look.hover_height - record.radius`, leaving `record.ground_z` unchanged.
#[inline]
pub fn lift_record(record: &mut BubbleRenderInstance, look: RaisedLook, map: &SimMap) {
    let ground = body_ground(
        map,
        record.world_pos[0],
        record.world_pos[1],
        look.glide_radius,
    );
    record.world_pos[2] = ground + look.hover_height - record.radius;
}

/// Lifts every raised record in `records` in place once per snapshot (plan
/// `2026-11-28-raised-bubble-mist-pillar` D-4).
// PERFORMANCE RATIONALE:
// Why: Every height-aware consumer (picking, bars, shadows, beams, struck points) already reads
//      `world_pos[2]`; lifting per tick at one place costs one pass over the records instead of a
//      branch in each consumer every frame.
// What: A per-tick in-place rewrite of `world_pos[2]` for raised archetypes, after the session
//       fills the snapshot.
// Trade-off: After this point a raised record's altitude is a presentation value, not the
//       simulation's; the invariant is documented on the pass and audited in plan §5.
pub fn lift_raised_records(
    records: &mut [BubbleRenderInstance],
    looks: &RaisedLooks,
    map: &SimMap,
) {
    for record in records {
        if let Some(look) = looks.get(record.unit_type) {
            lift_record(record, look, map);
        }
    }
}

/// Lifts the bubble of every attack-snapshot image in `snapshots` in place (plan
/// `2026-11-28-raised-bubble-mist-pillar` D-4).
pub fn lift_attack_snapshots(
    snapshots: &mut [AttackSnapshotView],
    looks: &RaisedLooks,
    map: &SimMap,
) {
    for entry in snapshots {
        if let Some(look) = looks.get(entry.bubble.unit_type) {
            lift_record(&mut entry.bubble, look, map);
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::raised::looks::{MuzzleLookF32, PillarLookF32};
    use sim_core::catalog::{MuzzleLook, PillarLook, RaisedBody};
    use sim_map::{CliffLevel, GameMap, MapCell};
    use sim_types::enums::{AnimState, ShapeKind, SilhouetteClass, WeaponVisualKind};
    use sim_types::{EntityId, PlayerId, SimScalar, Tick, UnitTypeId};

    fn raised_looks_for(raised_id: UnitTypeId) -> RaisedLooks {
        let body = RaisedBody {
            hover_height: SimScalar::from_num(3.0),
            glide_radius: SimScalar::from_num(1.6),
            pillar: PillarLook {
                top_radius: SimScalar::from_num(1.0),
                foot_radius: SimScalar::from_num(0.85),
                spread: SimScalar::from_num(1.45),
                flow_speed: SimScalar::from_num(1.8),
                density: SimScalar::from_num(1.2),
                noise_scale: SimScalar::from_num(3.7),
                lean_seconds: SimScalar::from_num(0.35),
                lean_limit: SimScalar::from_num(0.8),
                ripple_speed: SimScalar::from_num(7.5),
            },
            muzzle: MuzzleLook {
                drop: SimScalar::from_num(0.8),
                reach: SimScalar::from_num(0.35),
            },
        };
        let look = RaisedLook::from_body(body, 1.0);
        let looks = RaisedLooks::from_entries([(raised_id, look)]);
        let entry = looks.get(raised_id).expect("raised look present");
        assert_eq!(entry.pillar, PillarLookF32::from(body.pillar));
        assert_eq!(entry.muzzle, MuzzleLookF32::from(body.muzzle));
        looks
    }

    fn sample_instance(
        entity_id: u32,
        unit_type: UnitTypeId,
        x: f32,
        y: f32,
        ground_z: f32,
    ) -> BubbleRenderInstance {
        BubbleRenderInstance {
            entity_id: EntityId(entity_id),
            shape: ShapeKind::UnitSphere,
            silhouette: SilhouetteClass::LightProngs,
            unit_type,
            owner: PlayerId(0),
            world_pos: [x, y, ground_z],
            ground_z,
            radius: 1.0,
            velocity: [0.1, -0.05],
            heading_angle_rad: 0.4,
            aim_angle_rad: 0.7,
            is_attacking: true,
            weapon_visual: WeaponVisualKind::LaserBeam,
            attack_target_pos: Some([12.0, 12.0, 0.0]),
            anim_state: AnimState::Walk,
            attack_swing: None,
            hp_ratio: 0.8,
            shield_ratio: 0.5,
            shield_hit_flash: 0.1,
            hull_hit_angle_rad: 0.2,
            hull_hit_flash: 0.3,
            build_or_queue_progress: None,
            selected: true,
            concealment: sim_types::Concealment::None,
            speed_boosted: false,
            stance: sim_types::StanceView::default(),
            status: sim_types::StatusFlags::default(),
            construction_hp_ratio: None,
            raises_itself: false,
            barrier_ratio: 0.0,
            housed: false,
            mode_zone: None,
            cliff_jump: None,
            carried: None,
        }
    }

    #[test]
    fn u3_lift_raises_only_raised_records_and_attack_snapshots_preserving_ground_z() {
        let raised_id = UnitTypeId(28);
        let normal_id = UnitTypeId(1);
        let looks = raised_looks_for(raised_id);

        let mut cells = vec![MapCell::default_ground(CliffLevel(0)); 24 * 24];
        for y in 0..24 {
            for x in 12..24 {
                cells[y * 24 + x] = MapCell::default_ground(CliffLevel(1));
            }
        }
        let map = GameMap::from_cells(24, 24, cells, Vec::new(), Vec::new()).expect("cliff map");

        // Place raised unit near the cliff edge on the high side (x=12.4, y=10.5, ground_z=3.0).
        let raised_before = sample_instance(10, raised_id, 12.4, 10.5, 3.0);
        let normal_before = sample_instance(11, normal_id, 6.0, 10.5, 0.0);

        let mut records = [raised_before.clone(), normal_before.clone()];
        lift_raised_records(&mut records, &looks, &map);

        let expected_ground = body_ground(&map, 12.4, 10.5, 1.6);
        let expected_z = expected_ground + 3.0 - raised_before.radius;
        assert!((records[0].world_pos[2] - expected_z).abs() < 1e-6);
        assert_eq!(
            records[0].ground_z.to_bits(),
            raised_before.ground_z.to_bits()
        );
        assert_eq!(
            records[0].world_pos[0].to_bits(),
            raised_before.world_pos[0].to_bits()
        );
        assert_eq!(
            records[0].world_pos[1].to_bits(),
            raised_before.world_pos[1].to_bits()
        );
        // Rest of record identical when world_pos[2] is restored.
        let mut restored = records[0].clone();
        restored.world_pos[2] = raised_before.world_pos[2];
        assert_eq!(restored, raised_before);

        // Non-raised record is bit-identical.
        assert_eq!(records[1], normal_before);
        assert_eq!(
            records[1].world_pos.map(f32::to_bits),
            normal_before.world_pos.map(f32::to_bits)
        );

        // Attack snapshots are lifted identically.
        let mut snapshots = [
            AttackSnapshotView {
                entity: EntityId(10),
                struck: Tick(42),
                bubble: raised_before.clone(),
            },
            AttackSnapshotView {
                entity: EntityId(11),
                struck: Tick(43),
                bubble: normal_before.clone(),
            },
        ];
        lift_attack_snapshots(&mut snapshots, &looks, &map);
        assert_eq!(
            snapshots[0].bubble.world_pos[2].to_bits(),
            records[0].world_pos[2].to_bits()
        );
        assert_eq!(
            snapshots[0].bubble.ground_z.to_bits(),
            raised_before.ground_z.to_bits()
        );
        assert_eq!(snapshots[1].bubble, normal_before);
    }
}
