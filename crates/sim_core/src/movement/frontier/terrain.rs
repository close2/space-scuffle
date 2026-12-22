//! Located terrain arcs of an engagement ring (`MovementPipeline::Horizon`, plan
//! `docs/plans/2026-11-28-unified-crowd-horizon.md` Amendment 8, `D-H7f`, bug B-266).
//!
//! # Responsibility
//! Says which angles of a target's engagement ring the terrain closes to a pursuer:
//! - [`RingTerrain::append_blocked_arcs`] (rule 1): the ring is classified at the 24 lattice
//!   samples `(s + ½) · 15°`; between every fitting sample and its failing neighbour the boundary
//!   is located by bisection on the angle with the same predicate, down to one binary angle unit,
//!   and each run of failing samples blocks exactly the angles from its first located failing
//!   angle to its last;
//! - [`RingTerrain::locate_bearing_arc`] and [`carve_free_arc`] (rule 2): when the pursuer's own
//!   bearing point fits but a blocked run covers it (a free arc narrower than the sample pitch,
//!   as in a corridor narrower than its ring), its free arc is located by stepping a pitch at a
//!   time outward until a failing angle brackets each side, bisected, and removed from the blocked
//!   intervals;
//! - [`terrain_alone_closes`] (rule 3): whether the terrain intervals alone leave no free angle,
//!   in which case the frontier chases straight in instead of standing.
//!
//! # How it fits
//! `frontier.rs` calls these while it builds a ring's blocked intervals, on both its cached path
//! (`populate_frontier_ring_cache`, one classification per target and tick, and a per-tick cache
//! of carved arcs) and its direct path. The located boundaries replace the fixed ±10.4° blot
//! each failing sample used to carry (`FRONTIER_TERRAIN_SAMPLE_HALF`, deleted), which over-covered
//! every wall edge by up to 10.4° and erased every free arc that held no sample (B-266, plan §12.1).
//!
//! # Invariants
//! - The fit predicate is the frontier's own candidate test: the pursuer's terrain disc fits at
//!   the ring point (`disc_fits_at`) and, for a melee pursuer of a ground target, the point lies
//!   on ground connected to the reference point (`on_connected_ground`). So a located arc and the
//!   candidate test (`prefilter_candidate_angle`) agree to one binary unit.
//! - Every located boundary is a failing angle one binary unit from a fitting one.
//! - Integer arithmetic only: angles are `SimAngle` binary units (65,536 per turn) and ring points
//!   come from `slot_point` in `SimScalar`.

use super::super::concave::{
    slot_point, wrap_binary_angle, ArcInterval, FreeArcList, FULL_TURN, HALF_TURN,
};
use super::super::locomotion::on_connected_ground;
use super::super::tuning::FRONTIER_TERRAIN_SAMPLES;
use super::super::{MotionPolicy, MovementLayer, MovementMathError};
use super::{disc_fits_at, TargetSpec};
use sim_map::{Pathfinder, SimMap};
use sim_types::{SimAngle, SimVec2};

/// The number of lattice samples, as an array length.
const SAMPLES: usize = FRONTIER_TERRAIN_SAMPLES as usize;

/// The lattice pitch in binary angle units (`65,536 / 24`, rounded down: 2,730, about 15°), the
/// step by which [`RingTerrain::locate_bearing_arc`] walks outward from a bearing.
const PITCH: i32 = (FULL_TURN / FRONTIER_TERRAIN_SAMPLES).cast_signed();

/// The angle `by` binary units counter-clockwise of `angle` (clockwise when `by` is negative),
/// wrapped onto the circle.
fn offset(angle: SimAngle, by: i32) -> SimAngle {
    wrap_binary_angle(u32::from(angle.raw()).wrapping_add_signed(by))
}

/// The counter-clockwise distance from `from` to `to`, binary units in `0..65_536`.
fn ccw_span(from: SimAngle, to: SimAngle) -> u16 {
    to.raw().wrapping_sub(from.raw())
}

/// The angle of lattice sample `sample` (`(sample + ½) · 15°`).
fn sample_angle(sample: u32) -> SimAngle {
    wrap_binary_angle((sample * FULL_TURN + FULL_TURN / 2) / FRONTIER_TERRAIN_SAMPLES)
}

/// A terrain-free arc round a pursuer's bearing: the inclusive counter-clockwise range of binary
/// angles from `first` to `last`, every one of them free of terrain at its located ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CarvedArc {
    /// The first free angle (counter-clockwise order), one binary unit past a failing angle.
    pub first: SimAngle,
    /// The last free angle, one binary unit before a failing angle.
    pub last: SimAngle,
}

impl CarvedArc {
    /// Whether `angle` lies in the arc, its ends included.
    #[must_use]
    pub(crate) fn contains(self, angle: SimAngle) -> bool {
        ccw_span(self.first, angle) <= ccw_span(self.first, self.last)
    }
}

/// Pushes the inclusive counter-clockwise range of binary angles from `lo` to `hi` onto
/// `intervals` exactly: one interval when the range holds an odd number of angles, else that
/// interval less its last angle and a one-angle interval at `hi` ([`ArcInterval`] is symmetric
/// round its centre).
pub(crate) fn push_blocked_range(intervals: &mut Vec<ArcInterval>, lo: SimAngle, hi: SimAngle) {
    let span = ccw_span(lo, hi);
    let even = span - span % 2;
    intervals.push(ArcInterval {
        centre: offset(lo, i32::from(even / 2)),
        half: even / 2,
    });
    if span % 2 == 1 {
        intervals.push(ArcInterval {
            centre: hi,
            half: 0,
        });
    }
}

/// Whether `angle` lies in any of `intervals`.
#[must_use]
pub(crate) fn covers(intervals: &[ArcInterval], angle: SimAngle) -> bool {
    intervals.iter().any(|interval| interval.blocks(angle))
}

/// Whether the terrain intervals `terrain` alone leave no free angle on the ring (`D-H7f`
/// rule 3): terrain closes the ring whatever the bodies do, so the pursuer chases straight in as
/// `Solver`'s ring rule does when its bearing point is not admissible, instead of standing.
#[must_use]
pub(crate) fn terrain_alone_closes(terrain: &[ArcInterval], scratch: &mut Vec<(u32, u32)>) -> bool {
    !terrain.is_empty() && FreeArcList::subtract_intervals(terrain, scratch).is_empty()
}

/// Removes the free arc `arc` from the blocked intervals `intervals[from..]`, keeping every
/// blocked angle outside it: each interval is replaced by its part outside `arc`, pushed with
/// [`push_blocked_range`]. Intervals before `from` (the bodies') are untouched.
pub(crate) fn carve_free_arc(intervals: &mut Vec<ArcInterval>, from: usize, arc: CarvedArc) {
    let end = intervals.len();
    // Offsets are counter-clockwise from `arc.first`; the free arc is `0..=free_last`.
    let free_last = u32::from(ccw_span(arc.first, arc.last));
    let keep = |intervals: &mut Vec<ArcInterval>, start: u32, stop: u32| {
        let start = start.max(free_last + 1);
        if start <= stop {
            let base = u32::from(arc.first.raw());
            push_blocked_range(
                intervals,
                wrap_binary_angle(base + start),
                wrap_binary_angle(base + stop),
            );
        }
    };
    for index in from..end {
        let interval = intervals[index];
        if interval.half >= HALF_TURN {
            keep(intervals, 0, FULL_TURN - 1);
            continue;
        }
        let start = u32::from(ccw_span(
            arc.first,
            offset(interval.centre, -i32::from(interval.half)),
        ));
        let stop = start + 2 * u32::from(interval.half);
        if stop < FULL_TURN {
            keep(intervals, start, stop);
        } else {
            keep(intervals, start, FULL_TURN - 1);
            keep(intervals, 0, stop - FULL_TURN);
        }
    }
    intervals.drain(from..end);
}

/// One target's engagement ring as the terrain sees it for one pursuer: the map, the pursuer's
/// terrain policy, the ring (`spec.pred`, `spec.r_eng`) and the point that ground connectivity is
/// measured from (`ref_pt`: the target's predicted centre, or the pursuer for a structure's
/// foundation).
#[derive(Clone, Copy)]
pub(crate) struct RingTerrain<'a> {
    /// The map whose terrain is tested.
    pub map: &'a SimMap,
    /// The pursuer's terrain policy (layer and terrain radius).
    pub policy: MotionPolicy,
    /// The target's ring.
    pub spec: &'a TargetSpec,
    /// Where ground connectivity of a melee pursuer's ring point is measured from.
    pub ref_pt: SimVec2,
}

impl RingTerrain<'_> {
    /// Whether the ring point at `angle` admits the pursuer (the module's fit predicate).
    ///
    /// # Errors
    /// An unrepresentable ring point.
    pub(crate) fn fits(
        &self,
        pathfinder: &mut Pathfinder,
        angle: SimAngle,
    ) -> Result<bool, MovementMathError> {
        let point = slot_point(self.spec.pred, self.spec.r_eng, angle)?;
        let disconnected = self.spec.is_melee
            && self.spec.ground
            && !on_connected_ground(self.map, self.policy.step_class, self.ref_pt, point);
        Ok(!disconnected && disc_fits_at(self.map, pathfinder, self.policy, point))
    }

    /// The boundary between the fitting angle `fit` and the failing angle `span` binary units
    /// from it (counter-clockwise when positive), located by bisection with [`Self::fits`]: a
    /// failing angle one binary unit from a fitting one, on that segment.
    fn locate_boundary(
        &self,
        pathfinder: &mut Pathfinder,
        fit: SimAngle,
        span: i32,
    ) -> Result<SimAngle, MovementMathError> {
        let (mut inside, mut outside) = (0_i32, span);
        while (outside - inside).abs() > 1 {
            let mid = inside + (outside - inside) / 2;
            if self.fits(pathfinder, offset(fit, mid))? {
                inside = mid;
            } else {
                outside = mid;
            }
        }
        Ok(offset(fit, outside))
    }

    /// Appends the ring's blocked terrain arcs to `intervals` (`D-H7f` rule 1); nothing for a
    /// pursuer off the ground layer. Every sample failing blocks the whole ring.
    ///
    /// # Errors
    /// An unrepresentable ring point.
    pub(crate) fn append_blocked_arcs(
        &self,
        pathfinder: &mut Pathfinder,
        intervals: &mut Vec<ArcInterval>,
    ) -> Result<(), MovementMathError> {
        if self.policy.layer != MovementLayer::Ground {
            return Ok(());
        }
        let mut angles = [SimAngle::ZERO; SAMPLES];
        let mut fits = [false; SAMPLES];
        for (sample, (angle, fit)) in
            (0..FRONTIER_TERRAIN_SAMPLES).zip(angles.iter_mut().zip(&mut fits))
        {
            *angle = sample_angle(sample);
            *fit = self.fits(pathfinder, *angle)?;
        }
        if fits.iter().all(|&fit| fit) {
            return Ok(());
        }
        if !fits.iter().any(|&fit| fit) {
            intervals.push(ArcInterval {
                centre: SimAngle::ZERO,
                half: HALF_TURN,
            });
            return Ok(());
        }
        let next = |sample: usize| (sample + 1) % SAMPLES;
        for before in 0..SAMPLES {
            let first = next(before);
            if !fits[before] || fits[first] {
                continue;
            }
            let mut last = first;
            while !fits[next(last)] {
                last = next(last);
            }
            let after = next(last);
            let lo = self.locate_boundary(
                pathfinder,
                angles[before],
                i32::from(ccw_span(angles[before], angles[first])),
            )?;
            let hi = self.locate_boundary(
                pathfinder,
                angles[after],
                -i32::from(ccw_span(angles[last], angles[after])),
            )?;
            push_blocked_range(intervals, lo, hi);
        }
        Ok(())
    }

    /// The terrain-free arc round `bearing` (`D-H7f` rule 2), or `None` when the pursuer is off
    /// the ground layer, its bearing point does not fit, or no failing angle lies within a turn
    /// on a side.
    ///
    /// # Errors
    /// An unrepresentable ring point.
    pub(crate) fn locate_bearing_arc(
        &self,
        pathfinder: &mut Pathfinder,
        bearing: SimAngle,
    ) -> Result<Option<CarvedArc>, MovementMathError> {
        if self.policy.layer != MovementLayer::Ground || !self.fits(pathfinder, bearing)? {
            return Ok(None);
        }
        let Some(below) = self.nearest_failing(pathfinder, bearing, -PITCH)? else {
            return Ok(None);
        };
        let Some(above) = self.nearest_failing(pathfinder, bearing, PITCH)? else {
            return Ok(None);
        };
        // The two walks may pass each other round the back of the ring; the arc is then not
        // bracketed on both sides by distinct failing angles.
        if u32::from(ccw_span(below, bearing)) + u32::from(ccw_span(bearing, above)) >= FULL_TURN {
            return Ok(None);
        }
        Ok(Some(CarvedArc {
            first: offset(below, 1),
            last: offset(above, -1),
        }))
    }

    /// The failing angle nearest `bearing` that walking from it by `step` (one pitch, signed)
    /// brackets and bisection locates; `None` when every step for a whole turn fits.
    fn nearest_failing(
        &self,
        pathfinder: &mut Pathfinder,
        bearing: SimAngle,
        step: i32,
    ) -> Result<Option<SimAngle>, MovementMathError> {
        let mut inside = bearing;
        for _ in 0..SAMPLES {
            let probe = offset(inside, step);
            if !self.fits(pathfinder, probe)? {
                return Ok(Some(self.locate_boundary(pathfinder, inside, step)?));
            }
            inside = probe;
        }
        Ok(None)
    }
}

#[cfg(test)]
#[allow(clippy::too_many_lines)]
mod tests {
    use super::super::*;
    use super::{sample_angle, RingTerrain};
    use crate::movement::tuning::FRONTIER_TERRAIN_SAMPLES;
    use sim_map::{CellFlags, CliffLevel, GameMap, MapCell};
    use sim_types::{MoverType, PlayerCommand, Tick, TickBundle, UnitOrder, UnitTypeId};
    use std::error::Error;

    type TestResult = Result<(), Box<dyn Error>>;

    /// Every radius of the re-sized ring-test archetype, world units.
    const RING_TEST_RADIUS: (i32, i32) = (3, 8);
    /// The re-sized ring-test archetype's weapon reach, world units.
    const RING_TEST_RANGE: i32 = 5;

    fn s(num: i32, den: i32) -> SimScalar {
        SimScalar::from_i32(num) / SimScalar::from_i32(den)
    }

    fn at(x_num: i32, x_den: i32, y_num: i32, y_den: i32) -> SimVec2 {
        SimVec2::new(s(x_num, x_den), s(y_num, y_den))
    }

    /// A `w × h` world whose ground is the cells for which `open(x, y)` holds, and the lowest-id
    /// shipped mobile ground ranged archetype, re-sized so that every radius is 0.375 and its
    /// weapon reaches 5 (no slug is named, charter §3.3).
    fn ring_world(
        w: u32,
        h: u32,
        open: impl Fn(u32, u32) -> bool,
    ) -> Result<(SimWorld, UnitTypeId), Box<dyn Error>> {
        let mut map = GameMap::new(w, h, MapCell::default_ground(CliffLevel(1)))?;
        for y in 0..h {
            for x in 0..w {
                if !open(x, y) {
                    map.cell_mut(x, y)?.flags = CellFlags::UNPASSABLE_CLIFF;
                }
            }
        }
        let mut world = crate::test_support::horizon_world(map, 0xB266_2026);
        let kind = world
            .catalog
            .archetypes()
            .filter(|a| {
                !matches!(a.shape, sim_types::ShapeKind::BuildingDome { .. })
                    && a.default_locomotion.mover_type == MoverType::Ground
                    && a.default_locomotion.max_speed > SimScalar::ZERO
                    && a.weapon_against(MoverType::Ground, None)
                        .is_some_and(|w| !w.melee && w.max_range >= SimScalar::from_i32(4))
            })
            .map(|a| a.unit_type_id)
            .min()
            .ok_or("a mobile ground ranged archetype")?;
        let arch = world.catalog.get_mut(kind)?;
        let radius = s(RING_TEST_RADIUS.0, RING_TEST_RADIUS.1);
        arch.collision_radius = radius;
        arch.separation_radius = radius;
        arch.default_locomotion.terrain_radius = radius;
        for weapon in [arch.weapon.as_mut(), arch.ground_weapon.as_mut()]
            .into_iter()
            .flatten()
        {
            weapon.min_range = SimScalar::ZERO;
            weapon.max_range = SimScalar::from_i32(RING_TEST_RANGE);
        }
        Ok((world, kind))
    }

    /// The frontier query of `chaser` against `target` at the tick start, ordered explicitly.
    fn query_of(
        world: &mut SimWorld,
        chaser: EntityId,
        target: EntityId,
    ) -> Result<FrontierQuery, Box<dyn Error>> {
        world.prepare_movement_snapshot_for_tests();
        Ok(FrontierQuery {
            entry: world.motion_entry(chaser)?,
            owner: PlayerId(0),
            position: world.tick_start_position(chaser),
            current_target: target,
            origin: AttackOrigin::Explicit,
            leash: None,
            kept_slot: None,
            prev_velocity: SimVec2::ZERO,
            side_pref: 0,
        })
    }

    /// Whether `policy`'s disc fits at the point of `spec`'s ring at `angle`.
    fn fits_at(
        world: &mut SimWorld,
        policy: MotionPolicy,
        spec: &TargetSpec,
        angle: SimAngle,
    ) -> Result<bool, MovementMathError> {
        let point = slot_point(spec.pred, spec.r_eng, angle)?;
        Ok(disc_fits_at(
            &world.map,
            &mut world.pathfinder,
            policy,
            point,
        ))
    }

    /// The free arcs that the terrain alone leaves on `spec`'s ring.
    fn terrain_free_arcs(
        world: &mut SimWorld,
        policy: MotionPolicy,
        spec: &TargetSpec,
    ) -> Result<FreeArcList, MovementMathError> {
        let mut intervals = Vec::new();
        let ring = RingTerrain {
            map: &world.map,
            policy,
            spec,
            ref_pt: spec.pred,
        };
        ring.append_blocked_arcs(&mut world.pathfinder, &mut intervals)?;
        Ok(FreeArcList::subtract_intervals(&intervals, &mut Vec::new()))
    }

    /// The 48 × 32 world of a corridor `rows` cells wide whose lowest row is `y0`, open from
    /// x = 4 to x = 44, and the ring-test archetype.
    fn corridor_world(y0: u32, rows: u32) -> Result<(SimWorld, UnitTypeId), Box<dyn Error>> {
        ring_world(48, 32, |x, y| {
            (4..44).contains(&x) && (y0..y0 + rows).contains(&y)
        })
    }

    /// The hand-built ring of a target at `pred` whose ring radius is `r_eng`, for a ranged
    /// pursuer on the ground.
    fn ranged_ring(pred: SimVec2, r_eng: SimScalar) -> TargetSpec {
        TargetSpec {
            id: EntityId(999),
            pos: pred,
            pred,
            r_eng,
            inner_ring: None,
            is_melee: false,
            ground: true,
            foundation: false,
        }
    }

    /// The policy of a ring-test unit spawned at `at`.
    fn ring_policy(
        world: &mut SimWorld,
        kind: UnitTypeId,
        at: SimVec2,
    ) -> Result<MotionPolicy, Box<dyn Error>> {
        let probe = world.spawn_unit(kind, PlayerId(0), at)?;
        Ok(world.motion_entry(probe)?.policy)
    }

    /// Acceptance (i) of plan Amendment 8 §12.4 (B-266 `corridor`, `D-H7f` rule 2): a pursuer in a
    /// corridor two cells wide, whose ring (radius about 5.73, terrain radius 0.375) is free only
    /// within ±6.3° of the axis, so that every lattice sample (±7.5° nearest) fails, is aimed
    /// `Straight` at its target, not told to stand. On `c94561b2` the whole ring read blocked and it
    /// stood at spawn.
    #[test]
    fn a_pursuer_in_a_corridor_narrower_than_its_ring_is_aimed_straight() -> TestResult {
        let (mut world, kind) = corridor_world(15, 2)?;
        let target = world.spawn_unit(kind, PlayerId(1), at(20, 1, 16, 1))?;
        let chaser = world.spawn_unit(kind, PlayerId(0), at(32, 1, 16, 1))?;
        let query = query_of(&mut world, chaser, target)?;
        let (spec, _) = world
            .build_target_spec(&query, target)?
            .ok_or("a target spec")?;
        let policy = query.entry.policy;
        for sample in 0..FRONTIER_TERRAIN_SAMPLES {
            assert!(
                !fits_at(&mut world, policy, &spec, sample_angle(sample))?,
                "premise: lattice sample {sample} fails (ring {})",
                spec.r_eng
            );
        }
        let bearing = angle_from(spec.pred, query.position);
        assert!(
            fits_at(&mut world, policy, &spec, bearing)?,
            "premise: the bearing point fits"
        );
        let aim = world.frontier_aim(query)?;
        assert!(
            matches!(aim, FrontierAim::Straight { target: t, .. } if t == target),
            "{aim:?}"
        );
        Ok(())
    }

    /// Acceptance (ii) (B-266 `deep-queue` seed 412, `D-H7f` rule 1): on a ring of radius 3.625
    /// round (24, 16) in a corridor six cells wide, a terrain disc of radius 0.375 fits up to
    /// about 46.4° off the axis; the lattice sample at 52.5° fails. The slot at 44° is free of
    /// terrain. On `c94561b2` the failing sample blotted out everything beyond 42.1°.
    #[test]
    fn a_ring_slot_44_degrees_off_a_walled_axis_is_offered() -> TestResult {
        let (mut world, kind) = corridor_world(13, 6)?;
        let policy = ring_policy(&mut world, kind, at(8, 1, 16, 1))?;
        let spec = ranged_ring(at(24, 1, 16, 1), s(29, 8));
        let corner = wrap_binary_angle(44 * FULL_TURN / 360);
        assert!(
            fits_at(&mut world, policy, &spec, corner)?,
            "premise: the corner slot fits"
        );
        let free = terrain_free_arcs(&mut world, policy, &spec)?;
        assert!(free.contains_angle(corner), "{:?}", free.as_slice());
        Ok(())
    }

    /// Acceptance (iii) (`D-H7f` rule 1): every end of a terrain-free arc that the frontier
    /// locates agrees with the fit predicate to one binary angle unit: the first and last angles
    /// of each free arc fit, and the angles just outside fail. Checked on the corridor ring of
    /// acceptance (ii), whose four boundaries lie between lattice samples, and on a ring round a
    /// target beside a 3 × 3 block.
    #[test]
    fn located_terrain_boundaries_agree_with_the_fit_predicate_to_one_unit() -> TestResult {
        let (mut corridor, kind) = corridor_world(13, 6)?;
        let policy = ring_policy(&mut corridor, kind, at(8, 1, 16, 1))?;
        let spec = ranged_ring(at(24, 1, 16, 1), s(29, 8));
        let block = |x: u32, y: u32| !((20..23).contains(&x) && (14..17).contains(&y));
        let (mut blocked, kind_b) = ring_world(40, 32, block)?;
        let policy_b = ring_policy(&mut blocked, kind_b, at(8, 1, 8, 1))?;
        let spec_b = ranged_ring(at(18, 1, 15, 1), s(29, 8));
        for (world, policy, spec, ends) in [
            (&mut corridor, policy, spec, 4_usize),
            (&mut blocked, policy_b, spec_b, 2),
        ] {
            let free = terrain_free_arcs(world, policy, &spec)?;
            assert_eq!(free.as_slice().len() * 2, ends, "{:?}", free.as_slice());
            for arc in free.as_slice() {
                let first = wrap_binary_angle(arc.start);
                let last = wrap_binary_angle(arc.end - 1);
                let before = wrap_binary_angle(arc.start + FULL_TURN - 1);
                let after = wrap_binary_angle(arc.end);
                assert!(fits_at(world, policy, &spec, first)?, "{arc:?} first");
                assert!(fits_at(world, policy, &spec, last)?, "{arc:?} last");
                assert!(!fits_at(world, policy, &spec, before)?, "{arc:?} before");
                assert!(!fits_at(world, policy, &spec, after)?, "{arc:?} after");
            }
        }
        Ok(())
    }

    /// Acceptance (iv) (`D-H7f` rule 2's cache): a column of six ranged pursuers queued in the
    /// corridor of acceptance (i), whose bearing arcs the frontier carves (the cached run records
    /// at least one carved arc), ends 80 ticks with the same checksum with the per-tick ring cache
    /// on and off.
    #[test]
    fn a_carved_bearing_arc_is_bit_identical_cached_and_uncached() -> TestResult {
        let run = |cache_on: bool| -> Result<(u64, usize), Box<dyn Error>> {
            let (mut world, kind) = corridor_world(15, 2)?;
            world.set_ring_interval_cache(cache_on);
            let target = world.spawn_unit(kind, PlayerId(1), at(12, 1, 16, 1))?;
            let mut column = Vec::new();
            for i in 0..6_i32 {
                let x = at(24 + i * 2, 1, 16, 1);
                column.push(world.spawn_unit(kind, PlayerId(0), x)?);
            }
            world.step(&TickBundle {
                tick: Tick(0),
                commands: vec![
                    PlayerCommand {
                        player_id: PlayerId(0),
                        entities: column,
                        order: UnitOrder::attack(target),
                        queue: false,
                    },
                    PlayerCommand {
                        player_id: PlayerId(1),
                        entities: vec![target],
                        order: UnitOrder::HoldPosition,
                        queue: false,
                    },
                ],
                state_checksum: None,
            });
            let mut carved = 0;
            for t in 1..80_u32 {
                world.step(&TickBundle {
                    tick: Tick(t),
                    commands: Vec::new(),
                    state_checksum: None,
                });
                assert_eq!(world.diagnostics(), [], "tick {t}");
                carved = carved.max(world.movement.frontier_ring_carves.len());
            }
            Ok((world.compute_checksum(), carved))
        };
        let (cached, carved) = run(true)?;
        assert!(carved > 0, "premise: the cached run carves a bearing arc");
        assert_eq!(cached, run(false)?.0);
        Ok(())
    }

    fn deg(degrees: u32) -> SimAngle {
        wrap_binary_angle(degrees * FULL_TURN / 360)
    }

    /// The blocked angles of `intervals` among the 65,536 binary angles.
    fn blocked_set(intervals: &[ArcInterval]) -> Vec<bool> {
        (0..FULL_TURN)
            .map(|raw| super::covers(intervals, wrap_binary_angle(raw)))
            .collect()
    }

    /// `push_blocked_range` blocks exactly the inclusive counter-clockwise range, for an odd and
    /// an even count of angles, across zero, and for a single angle.
    #[test]
    fn a_pushed_range_blocks_exactly_its_angles() {
        for (lo, hi) in [(100_u16, 200_u16), (100, 201), (65_500, 40), (7, 7)] {
            let mut intervals = Vec::new();
            super::push_blocked_range(
                &mut intervals,
                SimAngle::from_raw(lo),
                SimAngle::from_raw(hi),
            );
            let blocked = blocked_set(&intervals);
            for raw in 0..FULL_TURN {
                let angle = wrap_binary_angle(raw);
                let inside = super::ccw_span(SimAngle::from_raw(lo), angle)
                    <= super::ccw_span(SimAngle::from_raw(lo), SimAngle::from_raw(hi));
                assert_eq!(blocked[raw as usize], inside, "({lo}, {hi}) at {raw}");
            }
        }
    }

    /// `carve_free_arc` frees exactly the carved arc and keeps every other blocked angle, for a
    /// whole-ring block, an interval straddling the arc, one across zero, and leaves the bodies'
    /// intervals before `from` untouched.
    #[test]
    fn a_carved_arc_frees_exactly_its_angles() {
        let body = ArcInterval {
            centre: deg(90),
            half: 500,
        };
        let cases = [
            vec![ArcInterval {
                centre: SimAngle::ZERO,
                half: HALF_TURN,
            }],
            vec![ArcInterval {
                centre: deg(10),
                half: 3_000,
            }],
            vec![
                ArcInterval {
                    centre: deg(355),
                    half: 1_000,
                },
                ArcInterval {
                    centre: deg(200),
                    half: 200,
                },
            ],
        ];
        let arc = CarvedArc {
            first: deg(355),
            last: deg(12),
        };
        for terrain in cases {
            let mut intervals = vec![body];
            intervals.extend_from_slice(&terrain);
            let before = blocked_set(&terrain);
            super::carve_free_arc(&mut intervals, 1, arc);
            assert_eq!(intervals[0], body);
            let after = blocked_set(&intervals[1..]);
            for raw in 0..FULL_TURN {
                let angle = wrap_binary_angle(raw);
                let expected = before[raw as usize] && !arc.contains(angle);
                assert_eq!(after[raw as usize], expected, "{terrain:?} at {raw}");
            }
        }
    }

    /// Acceptance (vi) (`D-H7f` rule 3): an L-shaped corridor two cells wide runs east from a dead
    /// end at x = 8 past the target at (12, 16) and turns north at x = 28. A lone pursuer in the
    /// northern leg at (29, 26) has a bearing point in the wall, and the ring's only terrain-free
    /// arc (±6.3° round the eastward axis) holds neither a lattice sample nor the bearing, so
    /// terrain alone closes the ring. It is aimed `Straight` and walks: after 100 ticks it is at
    /// least 3 world units nearer the target. Before rule 3 it stood at spawn.
    #[test]
    fn a_ring_closed_by_terrain_alone_is_chased_not_stood_at() -> TestResult {
        let leg = |x: u32, y: u32| {
            ((8..30).contains(&x) && (15..17).contains(&y))
                || ((28..30).contains(&x) && (15..30).contains(&y))
        };
        let (mut world, kind) = ring_world(40, 32, leg)?;
        let target = world.spawn_unit(kind, PlayerId(1), at(12, 1, 16, 1))?;
        let spawn = at(29, 1, 26, 1);
        let chaser = world.spawn_unit(kind, PlayerId(0), spawn)?;
        let query = query_of(&mut world, chaser, target)?;
        let (spec, _) = world
            .build_target_spec(&query, target)?
            .ok_or("a target spec")?;
        let policy = query.entry.policy;
        let bearing = angle_from(spec.pred, query.position);
        assert!(
            !fits_at(&mut world, policy, &spec, bearing)?,
            "premise: the bearing point lies in the wall"
        );
        for sample in 0..FRONTIER_TERRAIN_SAMPLES {
            assert!(
                !fits_at(&mut world, policy, &spec, sample_angle(sample))?,
                "premise: lattice sample {sample} fails"
            );
        }
        assert!(
            fits_at(&mut world, policy, &spec, SimAngle::ZERO)?,
            "premise: the eastward axis fits"
        );
        let aim = world.frontier_aim(query)?;
        assert!(
            matches!(aim, FrontierAim::Straight { target: t, .. } if t == target),
            "{aim:?}"
        );
        world.step(&TickBundle {
            tick: Tick(world.current_tick),
            commands: vec![
                PlayerCommand {
                    player_id: PlayerId(0),
                    entities: vec![chaser],
                    order: UnitOrder::attack(target),
                    queue: false,
                },
                PlayerCommand {
                    player_id: PlayerId(1),
                    entities: vec![target],
                    order: UnitOrder::HoldPosition,
                    queue: false,
                },
            ],
            state_checksum: None,
        });
        for _ in 0..100 {
            world.step(&TickBundle {
                tick: Tick(world.current_tick),
                commands: Vec::new(),
                state_checksum: None,
            });
        }
        let start = distance(spawn, spec.pos)?;
        let now = distance(world.entities[&chaser].position, spec.pos)?;
        assert!(
            now + SimScalar::from_i32(3) <= start,
            "the pursuer stood: {start} → {now}"
        );
        Ok(())
    }
}
