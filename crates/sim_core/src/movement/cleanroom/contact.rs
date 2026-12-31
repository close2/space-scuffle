//! Layers 4 and 5, contact and terrain clamp (plan `2026-12-20-cleanroom-movement` WP-C5;
//! design CR-§3.4, CR-§3.5; prototype `sim.js` `contacts()`, `pairPass()`, `clamp()`,
//! `shove()`, `mob()`).
//!
//! # Responsibility
//! [`resolve`] separates overlapping bodies after every unit moved, then holds them out of
//! terrain:
//! 1. **Three Gauss–Seidel passes** over overlapping pairs in (id, id) order. Each pair is
//!    separated along its normal in proportion to *mobility* ([`mobility`], CR-§3.4's table:
//!    Hold Position 0; against an enemy 1 only while itself moving, so nobody is displaced by an
//!    enemy; an anchored attacker only rotates about its target, slowly; a mover shoulders an
//!    idle or waiting friend aside at a quarter of the friend's mobility; other friends
//!    `10 / push priority`). Two moving friends may overlap by `moving_overlap_permille` of their
//!    radius sum (D-ε1); every other pair is exact.
//! 2. **Clamp**: a body inside terrain (its sampled wall distance below its clearance) is
//!    projected out along the wall-distance gradient, at most twice, and marked wall-held.
//! 3. **One pinned pass**: a wall-held body is immovable for a body that is not, which gives way
//!    instead if it is a friend or itself moving (a standing unit never gives way to an enemy,
//!    B-416; the prototype's pass ignores the owner); two wall-held bodies separate only along the
//!    wall's tangent, and a standing friend that a mover presses against the wall is shouldered
//!    aside along it. A still unit overlapping an immovable enemy gives way to it alone here too
//!    and is held like a clamped body (A15-6 as terrain, Amendment 21), so a friend shouldering
//!    it afterwards gives way instead of pressing it back inside the enemy.
//! 4. **Clamp again**: terrain always wins.
//!
//! The clamp also holds a body out of the barriers that stop it ([`super::barrier`]), before its
//! terrain; the tick refuses what is left of a move into one.
//!
//! # Two standing enemies (owner answer Q0265, 2026-12-21)
//! Neither of two overlapping enemies that both stand is pushing the other. The one that arrived
//! last ([`ContactBody::arrived`]) backs out along the pair's normal by the whole overlap; the one
//! already standing there is never moved. Two that arrived on one tick are told apart by id: the
//! higher one, the unit created later, backs out. The pinned pass lets it back out again if it is
//! not attacking, and holds it there like a clamped body, so a friend that walks it up to the
//! enemy stops behind it; the final clamp still leaves one whose way out is a wall where the wall
//! holds it, and never is the other moved. An immovable enemy is terrain whenever it arrived (A15-6).
//!
//! # Flyers (owner answer Q0267, 2026-12-21)
//! A body clamped against the map rectangle flies, and the pair passes above never see it:
//! moving flyers have no contact rules and overlap freely, friend or enemy. Instead, before
//! those passes, [`spread_idle_flyers`] spreads **idle** friendly flyers (neither wants to move)
//! apart to the sum of their `SeparationRadius` values ([`ContactBody::separation`], `StarCraft` II
//! 5.0.14 unit data), the way `StarCraft` II players see a stopped flock fan out (the "magic box").
//! Each overlapping pair asks for its full overlap, shared evenly (a holder takes none); a
//! body's summed request is capped at the rules' spread rate per tick, so a clump fans out over
//! a few ticks rather than at once. An anchored attacker only rotates about its target, as
//! under every other rule. Enemies never spread each other (enemies never push).
//!
//! # Terrain per body (plan Amendment 18, A18-2)
//! Each body names the terrain it is clamped against ([`ContactBody::terrain`], an index into
//! the `terrains` slice [`resolve`] is given): a wall-distance field ([`ContactTerrain::Walls`]:
//! the true walls of a ground body's step class, ground or a cliff walker's) or, for an air body,
//! the map rectangle ([`ContactTerrain::Rectangle`]: the centre is held inside the map shrunk by
//! the body's radius, the rule of the shared `clamp_into_domain`). The tick entry runs
//! [`resolve`] once per movement layer (the ground partition, then the air partition); because no
//! collision class spans both layers (`catalog/collision_classes.rs`), that equals one joint
//! pass, which the property tests check bit for bit. Were a cross-layer touch ever modelled
//! (B-211), the partition would have to follow the touching classes instead.
//!
//! # How it fits
//! The tick entry builds one [`ContactBody`] per moving clean-room unit, in ascending id, after
//! integrating the steering velocities, and writes the positions back. The module is **pure**:
//! bodies, a [`NeighbourGrid`] over them and their terrains.
//!
//! # Units
//! World units; mobility weights in thousandths (1000 = the prototype's 1.0); clearances and
//! wall distances in 1/64 world units.
//!
//! # Invariants
//! - A body with `hold` set never moves (mobility 0 against everyone, skipped by the clamp).
//! - No pair with a flyer in it is corrected by the pair passes; an idle flyer moves at most the
//!   spread rate per tick, and only away from idle friendly flyers.
//! - A body is moved by an enemy only when it is itself moving, with two exceptions, since
//!   nothing else would ever part the pair: a standing unit backs out of a standing enemy that
//!   was there first (Q0265), and out of an immovable one (A15-6).
//! - Integer only; the pair order is fixed, so the result is a function of the input slice.

use sim_map::fields::WallDistanceField;
use sim_types::{AttributeFlags, CollisionClass, EntityId, PlayerId, SimScalar, SimVec2};

use super::barrier::{hold_out, BarredBody, Barrier};
use super::fixed::{
    div_toward_zero, length, milli, narrow, scale, scale_ratio, shorter_than, CleanroomMathError,
};
use super::memory::CleanroomMode;
use super::neighbours::{Cells, NeighbourGrid};

/// Pairs are looked for within a body's radius plus this (prototype `r + 1.3`), or plus the
/// largest radius present when that is more.
pub const PAIR_SCAN_PAD: SimScalar = milli(1300);

/// Gauss–Seidel passes before the clamp (CR-§3.4).
pub const CONTACT_PASSES: u32 = 3;

/// Clamp projections per body per clamp (prototype 2).
pub const CLAMP_STEPS: u32 = 4;

/// Mobility of a mover against an idle or waiting friend, per push priority, thousandths
/// (prototype `2.5 / prio`).
const SHOULDER_MOBILITY: i64 = 2500;

/// Mobility between other friends, per push priority, thousandths (prototype `10 / prio`).
const FRIEND_MOBILITY: i64 = 10_000;

/// Mobility 1.0 in thousandths.
const FULL: i64 = 1000;

/// Centres nearer than this (about 10⁻⁶ world units) are coincident: the pair separates along
/// a direction derived from the two ids (prototype `d < 1e-6`).
const COINCIDENT: SimScalar = SimScalar::from_raw(4295);

/// Raw Q32.32 units per 1/64 world unit.
const WALL_UNIT_RAW: i64 = 1 << 26;

/// One body in the contact layer.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent per-body flags of the mobility table (CR-§3.4), not a state machine"
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContactBody {
    /// The unit.
    pub id: EntityId,
    /// Its owner.
    pub owner: PlayerId,
    /// Its collision class: only touching classes meet.
    pub class: CollisionClass,
    /// Its position, world units; moved by [`resolve`].
    pub position: SimVec2,
    /// Its position at the start of the tick (the clamp's fallback direction).
    pub previous: SimVec2,
    /// Its body radius against units, world units.
    pub radius: SimScalar,
    /// Its separation radius (`UnitArchetype::separation_radius`, 5.0.14 `SeparationRadius`),
    /// world units: the spacing an idle flyer spreads out to (Q0267); unread for a ground body.
    pub separation: SimScalar,
    /// Its terrain clearance, 1/64 world units.
    pub clearance: i32,
    /// Its push priority (`UnitArchetype::push_priority`, ≥ 1).
    pub push_priority: u8,
    /// Hold Position or unpushable: never moved.
    pub hold: bool,
    /// Its mode this tick.
    pub mode: CleanroomMode,
    /// Whether it wants to move this tick (mode move with a positive want-speed).
    pub moving: bool,
    /// A queued unit does not shoulder friends aside.
    pub no_detour: bool,
    /// An anchored attacker's target position: it may only rotate about it. `None` for a
    /// unit not attacking, or whose target is gone (then a slide does not move it).
    pub anchor: Option<SimVec2>,
    /// Whether the clamp held it back this tick.
    pub wall_hit: bool,
    /// Whether an immovable enemy held it back this tick, as a wall would: it is not pushed back
    /// into that enemy, not even along a wall.
    pub enemy_hit: bool,
    /// The index of its terrain in the slice [`resolve`] is given (module documentation).
    pub terrain: u8,
    /// The world tick on which it arrived where it is (`CleanroomMemory::arrival`): of two
    /// overlapping standing enemies the later one backs out (Q0265).
    pub arrived: u32,
    /// Its attributes if barriers meet it ([`super::barrier`]); `None` for a body they never do.
    pub barred: Option<AttributeFlags>,
    /// Whether a barrier held it back or pushed it out this tick.
    pub barrier_hit: bool,
}

impl ContactBody {
    /// Moves the body out of the `barriers` that stop it ([`hold_out`]).
    ///
    /// # Errors
    /// A [`CleanroomMathError`] for positions beyond the map's range.
    pub fn leave_barriers(&mut self, barriers: &[Barrier]) -> Result<(), CleanroomMathError> {
        let Some(body) = self.barred_body().filter(|_| !barriers.is_empty()) else {
            return Ok(());
        };
        let held = hold_out(barriers, &body, self.previous, self.position)?;
        if held != self.position {
            self.position = held;
            self.barrier_hit = true;
        }
        Ok(())
    }

    /// The body as the barrier rules read it; `None` for one they never meet or nothing moves.
    #[must_use]
    pub fn barred_body(&self) -> Option<BarredBody> {
        self.barred
            .filter(|_| !self.hold)
            .map(|attributes| BarredBody {
                id: self.id.0,
                radius: self.radius,
                attributes,
            })
    }
}

/// What a body is clamped against (module documentation, "Terrain per body").
#[derive(Debug, Clone, Copy)]
pub enum ContactTerrain<'a> {
    /// A ground body's walls: the true walls of its step class.
    Walls(&'a WallDistanceField),
    /// An air body's domain: the map rectangle `[0, width] × [0, height]`, world units.
    Rectangle {
        /// The map's width, world units.
        width: SimScalar,
        /// The map's height, world units.
        height: SimScalar,
    },
}

impl ContactTerrain<'_> {
    /// The direction away from the nearest terrain at `position` (the wall-distance gradient, or
    /// the inward normal of the rectangle's nearest side), unnormalised; zero when none.
    fn gradient(self, position: SimVec2) -> SimVec2 {
        match self {
            Self::Walls(walls) => {
                let (gx, gy) = walls.gradient(position);
                SimVec2::from_i32(gx, gy)
            }
            Self::Rectangle { width, height } => {
                let sides = [
                    (position.x, SimVec2::X_AXIS),
                    (width - position.x, -SimVec2::X_AXIS),
                    (position.y, SimVec2::Y_AXIS),
                    (height - position.y, -SimVec2::Y_AXIS),
                ];
                sides
                    .into_iter()
                    .min_by_key(|&(gap, _)| gap)
                    .map_or(SimVec2::ZERO, |(_, normal)| normal)
            }
        }
    }
}

/// `point` held inside the rectangle `[0, width] × [0, height]` shrunk by `radius` on every
/// side, world units: each coordinate is clamped to `[radius, extent − radius]`, or set to the
/// extent's middle when the body is wider than the map (the rule of the shared
/// `clamp_into_domain`, which an air body's goal also passes through).
#[must_use]
pub fn clamp_into_rectangle(
    point: SimVec2,
    radius: SimScalar,
    width: SimScalar,
    height: SimScalar,
) -> SimVec2 {
    let clamp = |value: SimScalar, extent: SimScalar| {
        let high = extent.saturating_sub(radius);
        if high < radius {
            extent.saturating_mul(SimScalar::HALF)
        } else {
            value.clamp(radius, high)
        }
    };
    SimVec2::new(clamp(point.x, width), clamp(point.y, height))
}

/// The rules the layer reads (the `cleanroom` rules section, plan §5.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContactParams {
    /// Overlap allowed between two moving friends, thousandths of the radius sum (D-ε1).
    pub moving_overlap_permille: u16,
    /// Mobility of an anchored attacker for a friend's slide, thousandths (D-ε3).
    pub anchored_slide_mobility_permille: u16,
    /// Largest slide of an anchored attacker per tick by a friend that is not anchored.
    pub anchored_slide_per_tick: SimScalar,
    /// Largest move of an idle flyer per tick while it spreads out, world units (Q0267).
    pub air_spread_per_tick: SimScalar,
}

/// How movable `u` is against `o`, thousandths; −1 means "rotate about the target only"
/// (CR-§3.4).
#[must_use]
pub fn mobility(u: &ContactBody, o: &ContactBody) -> i64 {
    if u.hold {
        return 0;
    }
    if u.owner != o.owner {
        return if u.moving { FULL } else { 0 };
    }
    if u.mode == CleanroomMode::Attack {
        return -1;
    }
    let prio = i64::from(u.push_priority.max(1));
    let other_still = !matches!(o.mode, CleanroomMode::Move | CleanroomMode::Attack);
    if u.mode == CleanroomMode::Move && !u.no_detour && other_still {
        return SHOULDER_MOBILITY / prio;
    }
    FRIEND_MOBILITY / prio
}

/// Layers 4 and 5 over `bodies` (ascending id; module documentation), each body clamped against
/// `terrains[body.terrain]` and held out of `barriers`. `grid` and `scratch` are working memory.
///
/// # Errors
/// A [`CleanroomMathError`] for positions beyond the map's range, or
/// [`CleanroomMathError::UnknownTerrain`] for a body whose terrain index is not in `terrains`.
pub fn resolve(
    bodies: &mut [ContactBody],
    grid: &mut NeighbourGrid,
    (terrains, barriers): (&[ContactTerrain<'_>], &[Barrier]),
    params: ContactParams,
    scratch: &mut ContactScratch,
) -> Result<(), CleanroomMathError> {
    grid.rebuild(bodies.iter().map(|b| b.position));
    scratch.listed.clear();
    scratch.partners.clear();
    // Flyers first, while the grid holds every body where it stands; the ground passes below
    // never move a flyer.
    let ContactScratch { near, pushes, .. } = scratch;
    spread_idle_flyers(bodies, grid, terrains, params, near, pushes)?;
    for _ in 0..CONTACT_PASSES {
        pair_pass(bodies, grid, terrains, params, false, scratch)?;
    }
    clamp(bodies, terrains, barriers)?;
    pair_pass(bodies, grid, terrains, params, true, scratch)?;
    clamp(bodies, terrains, barriers)?;
    for body in bodies.iter_mut().filter(|b| b.hold) {
        body.position = body.previous;
    }
    Ok(())
}

/// The retained working memory of [`resolve`]; nothing in it outlives a call.
#[derive(Debug, Clone, Default)]
pub struct ContactScratch {
    /// The answer of the grid query in hand.
    near: Vec<u32>,
    /// The summed spread request of each flyer.
    pushes: Vec<SimVec2>,
    /// Per body, in slice order, the partners its first pair pass listed.
    listed: Vec<Listed>,
    /// The partners of every body, one after another (indices into the bodies).
    partners: Vec<u32>,
}

/// The partners one body met in the first pair pass.
#[derive(Debug, Clone, Copy)]
struct Listed {
    /// The cells its scan met.
    cells: Cells,
    /// Where its partners begin in [`ContactScratch::partners`].
    start: usize,
    /// Where they end.
    end: usize,
}

/// One pass over every overlapping pair `(a, b)`, `a` in index order, `b` in scan order with a
/// larger id.
// PERFORMANCE RATIONALE:
// Why: Four passes a tick scanned the grid anew round every body and sorted out the same
// candidates each time (own and lower ids, classes that never touch, flyers): 12 % of a late
// step of a 400-unit match, in which nearly every body stands.
// What: The first pass after the grid is rebuilt lists each body's partners; a later pass walks
// that list when the body's scan meets the same cells as before, and scans again when it does
// not. The grid stands for all passes and id, class and terrain do not change in them, so the
// list is what the scan would give, in the same order.
// Trade-off: Two retained vectors and a second way through the loop, for bodies that left
// their cells; a test pushes a body across a cell line into a new partner.
fn pair_pass(
    bodies: &mut [ContactBody],
    grid: &NeighbourGrid,
    terrains: &[ContactTerrain<'_>],
    params: ContactParams,
    pinned: bool,
    scratch: &mut ContactScratch,
) -> Result<(), CleanroomMathError> {
    let ContactScratch {
        near,
        listed,
        partners,
        ..
    } = scratch;
    let largest = bodies.iter().map(|b| b.radius).max();
    let pad = largest.map_or(PAIR_SCAN_PAD, |radius| radius.max(PAIR_SCAN_PAD));
    for ai in 0..bodies.len() {
        let a = bodies[ai];
        let cells = Cells::round(a.position, a.radius + pad);
        let known = listed.get(ai).copied();
        if let Some(list) = known.filter(|list| list.cells == cells) {
            for &bi in partners.get(list.start..list.end).unwrap_or_default() {
                separate(bodies, ai, bi as usize, terrains, params, pinned)?;
            }
            continue;
        }
        let start = partners.len();
        grid.query_cells(cells, near);
        for &bi in near.iter() {
            let Some(&b) = bodies.get(bi as usize) else {
                continue;
            };
            if b.id <= a.id || !a.class.touches(b.class) {
                continue;
            }
            if flies(terrains, &a)? || flies(terrains, &b)? {
                continue;
            }
            if known.is_none() {
                partners.push(bi);
            }
            separate(bodies, ai, bi as usize, terrains, params, pinned)?;
        }
        if known.is_none() {
            let end = partners.len();
            listed.push(Listed { cells, start, end });
        }
    }
    Ok(())
}

/// Separates the pair `(ai, bi)` if it overlaps.
fn separate(
    bodies: &mut [ContactBody],
    ai: usize,
    bi: usize,
    terrains: &[ContactTerrain<'_>],
    params: ContactParams,
    pinned: bool,
) -> Result<(), CleanroomMathError> {
    let (a, b) = (bodies[ai], bodies[bi]);
    let friends = a.owner == b.owner;
    let mut reach = a.radius + b.radius;
    if friends && a.mode == CleanroomMode::Move && b.mode == CleanroomMode::Move {
        let keep = 1000 - i64::from(params.moving_overlap_permille);
        reach = narrow(div_toward_zero(
            i128::from(reach.raw()) * i128::from(keep),
            1000,
        )?)?;
    }
    let delta = b.position - a.position;
    let Some((normal, distance, delta)) = overlap(&a, &b, delta, reach)? else {
        return Ok(());
    };
    let penetration = reach - distance;
    let (mut ma, mut mb) = (mobility(&a, &b), mobility(&b, &a));
    let (ta, tb) = (ma < 0, mb < 0);
    let both = ta && tb;
    let nudge = i64::from(params.anchored_slide_mobility_permille);
    if ta {
        ma = if both { FULL } else { nudge };
    }
    if tb {
        mb = if both { FULL } else { nudge };
    }
    let immovable_enemy = !friends && a.hold != b.hold && ma + mb <= 0;
    if pinned {
        if immovable_enemy {
            // An immovable enemy is terrain to a still unit in this pass too (Amendment 21):
            // the unit gives way alone again and is held like a clamped body, so a friend
            // that shoulders it afterwards gives way instead of pressing it back inside.
            let held = give_way_to_immovable_enemy(bodies, ai, bi, normal, penetration, params)?;
            bodies[held].wall_hit = true;
            bodies[held].enemy_hit = true;
            return Ok(());
        }
        if !friends && ma + mb <= 0 && !a.hold {
            // So is an enemy that stood there first, to a unit that merely stands: a friend that
            // walks it up to that enemy stops behind it.
            let (late, away) = if a_arrived_last(&a, &b) {
                (ai, scale_ratio(normal, -1, 1)?)
            } else {
                (bi, normal)
            };
            if bodies[late].mode != CleanroomMode::Attack {
                bodies[late].position += scale(away, penetration)?;
                bodies[late].wall_hit = true;
                bodies[late].enemy_hit = true;
            }
            return Ok(());
        }
        if friends {
            for (still, mover) in [(ai, bi), (bi, ai)] {
                if shouldered_at_wall(&bodies[still], &bodies[mover]) {
                    return shoulder_along_wall(bodies, still, mover, terrains, reach);
                }
            }
        }
        // A wall-held body is immovable for one that is not, which gives way instead (only a
        // friend or a unit that is itself moving: an enemy never shoves a standing unit, B-416);
        // two wall-held bodies separate along the wall's tangent only; other pairs wait.
        match (a.wall_hit, b.wall_hit) {
            (true, false) if !b.hold && (friends || b.moving) => (ma, mb) = (0, FULL),
            (false, true) if !a.hold && (friends || a.moving) => (ma, mb) = (FULL, 0),
            (true, true) if ma + mb > 0 => {
                if a.enemy_hit && !b.enemy_hit && !b.hold {
                    (ma, mb) = (0, FULL);
                } else if b.enemy_hit && !a.enemy_hit && !a.hold {
                    (ma, mb) = (FULL, 0);
                }
                let terrain = terrain_of(terrains, &bodies[ai])?;
                return slide_along_wall(bodies, ai, bi, terrain, (ma, mb), reach, delta);
            }
            _ => return Ok(()),
        }
    }
    if ma + mb <= 0 {
        if friends || (a.hold && b.hold) {
            return Ok(());
        }
        if immovable_enemy {
            give_way_to_immovable_enemy(bodies, ai, bi, normal, penetration, params)?;
            return Ok(());
        }
        // Two standing enemies: only the one that arrived last backs out, fully (Q0265).
        (ma, mb) = if a_arrived_last(&a, &b) {
            (FULL, 0)
        } else {
            (0, FULL)
        };
    }
    let push_a = scale_ratio(normal, -1, 1)?;
    let share_a = scale_ratio(scale(push_a, penetration)?, ma, ma + mb)?;
    let share_b = scale_ratio(scale(normal, penetration)?, mb, ma + mb)?;
    shove(&mut bodies[ai], share_a, ta, both, params)?;
    shove(&mut bodies[bi], share_b, tb, both, params)?;
    Ok(())
}

/// Whether of two standing enemies `a` arrived last and so backs out (Q0265); two that arrived on
/// one tick are told apart by id.
fn a_arrived_last(a: &ContactBody, b: &ContactBody) -> bool {
    (a.arrived, a.id) > (b.arrived, b.id)
}

/// The unit normal from `a` to `b`, their distance and the separating direction when they lie
/// nearer than `reach` (`delta` = `b − a`); `None` when they do not overlap. Coincident centres
/// separate along a direction derived from the two ids (prototype `d < 1e-6`).
fn overlap(
    a: &ContactBody,
    b: &ContactBody,
    mut delta: SimVec2,
    reach: SimScalar,
) -> Result<Option<(SimVec2, SimScalar, SimVec2)>, CleanroomMathError> {
    if !shorter_than(delta, reach) {
        return Ok(None);
    }
    let mut distance = length(delta);
    if distance < COINCIDENT {
        let x = if (a.id.0.wrapping_mul(7).wrapping_add(b.id.0)) % 2 == 1 {
            1
        } else {
            -1
        };
        delta = SimVec2::new(SimScalar::from_i32(x), milli(370));
        distance = length(delta);
    }
    let normal = SimVec2::new(
        super::fixed::div_scalar_toward_zero(delta.x, distance)?,
        super::fixed::div_scalar_toward_zero(delta.y, distance)?,
    );
    Ok(Some((normal, distance, delta)))
}

/// Whether `body` flies: its terrain is the map rectangle (the air layer, A18-2).
fn flies(terrains: &[ContactTerrain<'_>], body: &ContactBody) -> Result<bool, CleanroomMathError> {
    Ok(matches!(
        terrain_of(terrains, body)?,
        ContactTerrain::Rectangle { .. }
    ))
}

/// Whether `body` is an idle flyer: it flies and does not want to move this tick (Q0267).
fn idle_flyer(
    terrains: &[ContactTerrain<'_>],
    body: &ContactBody,
) -> Result<bool, CleanroomMathError> {
    Ok(!body.moving && flies(terrains, body)?)
}

/// Owner answer Q0267: idle friendly flyers spread out to the sum of their separation radii
/// (module documentation, "Flyers"). Every overlapping idle pair of one owner whose classes
/// touch asks for its full overlap, shared evenly between the bodies that are not holding; each
/// body's summed request is capped at [`ContactParams::air_spread_per_tick`] and applied after
/// all pairs were read (a Jacobi step, so the result does not depend on the pair order beyond
/// the fixed sum order). An anchored attacker takes its share as rotation about its target.
/// `grid` must hold `bodies` where they stand; `pushes` is scratch.
///
/// # Errors
/// A [`CleanroomMathError`] for positions beyond the map's range, or an unknown terrain index.
pub fn spread_idle_flyers(
    bodies: &mut [ContactBody],
    grid: &NeighbourGrid,
    terrains: &[ContactTerrain<'_>],
    params: ContactParams,
    scratch: &mut Vec<u32>,
    pushes: &mut Vec<SimVec2>,
) -> Result<(), CleanroomMathError> {
    let mut widest = SimScalar::ZERO;
    for body in bodies.iter() {
        if idle_flyer(terrains, body)? {
            widest = widest.max(body.separation);
        }
    }
    if widest == SimScalar::ZERO {
        return Ok(());
    }
    pushes.clear();
    pushes.resize(bodies.len(), SimVec2::ZERO);
    for ai in 0..bodies.len() {
        let a = bodies[ai];
        if !idle_flyer(terrains, &a)? {
            continue;
        }
        grid.query(a.position, a.separation + widest, scratch);
        for &bi in scratch.iter() {
            let bi = bi as usize;
            let Some(&b) = bodies.get(bi) else { continue };
            if b.id <= a.id || b.owner != a.owner || !a.class.touches(b.class) {
                continue;
            }
            if !idle_flyer(terrains, &b)? {
                continue;
            }
            let (wa, wb) = (i64::from(!a.hold), i64::from(!b.hold));
            if wa + wb == 0 {
                continue;
            }
            let reach = a.separation + b.separation;
            let Some((normal, distance, _)) = overlap(&a, &b, b.position - a.position, reach)?
            else {
                continue;
            };
            let apart = scale(normal, reach - distance)?;
            pushes[ai] -= scale_ratio(apart, wa, wa + wb)?;
            pushes[bi] += scale_ratio(apart, wb, wa + wb)?;
        }
    }
    for (body, &push) in bodies.iter_mut().zip(pushes.iter()) {
        if push == SimVec2::ZERO {
            continue;
        }
        let step = if length(push) > params.air_spread_per_tick {
            // `push` is longer than a positive cap, so it is not the zero vector.
            scale(push.normalize_or_zero(), params.air_spread_per_tick)?
        } else {
            push
        };
        shove(
            body,
            step,
            body.mode == CleanroomMode::Attack,
            false,
            params,
        )?;
    }
    Ok(())
}

/// A still unit overlapping an immovable enemy gives way alone, as it would to terrain; an
/// anchored one slides round its target, keeping its range (A15-6), unless that enemy is its
/// target: no slide round it would ever part the two, so it steps back. `normal` points from
/// `ai` to `bi`; returns the index of the body that gave way.
fn give_way_to_immovable_enemy(
    bodies: &mut [ContactBody],
    ai: usize,
    bi: usize,
    normal: SimVec2,
    penetration: SimScalar,
    params: ContactParams,
) -> Result<usize, CleanroomMathError> {
    let (mover, holder, sign) = if bodies[ai].hold {
        (bi, ai, 1)
    } else {
        (ai, bi, -1)
    };
    let push = scale(scale_ratio(normal, sign, 1)?, penetration)?;
    let target = bodies[mover].anchor;
    let anchored = target.is_some_and(|at| at != bodies[holder].position);
    shove(&mut bodies[mover], push, anchored, true, params)?;
    Ok(mover)
}

/// Whether the free friend `mover` presses `still`, a standing unit that the wall holds (and no
/// enemy, which it would be slid into).
fn shouldered_at_wall(still: &ContactBody, mover: &ContactBody) -> bool {
    still.wall_hit
        && !still.enemy_hit
        && !mover.wall_hit
        && !still.moving
        && mover.moving
        && !still.hold
        && !mover.hold
        && still.anchor.is_none()
}

/// A mover shoulders a standing friend that a wall holds aside along the wall, by as much as the
/// two overlap, and gives way for the rest. Without the slide a mover that comes at the friend
/// square to the wall would press it for good: the wall takes the whole push, and neither moves
/// (a unit on its way to cast on the building an idle worker stands at). A friend straight
/// ahead slides to a side its id decides.
fn shoulder_along_wall(
    bodies: &mut [ContactBody],
    still: usize,
    mover: usize,
    terrains: &[ContactTerrain<'_>],
    reach: SimScalar,
) -> Result<(), CleanroomMathError> {
    let away = bodies[still].position - bodies[mover].position;
    let Some((_, distance, _)) = overlap(&bodies[mover], &bodies[still], away, reach)? else {
        return Ok(());
    };
    let terrain = terrain_of(terrains, &bodies[still])?;
    if let Ok(gradient) = terrain.gradient(bodies[still].position).normalize() {
        let tangent = SimVec2::new(-gradient.y, gradient.x);
        let along = away.dot(tangent);
        let left = if along.abs() < COINCIDENT {
            bodies[still].id.0.is_multiple_of(2)
        } else {
            along > SimScalar::ZERO
        };
        let step = scale(tangent, reach - distance)?;
        bodies[still].position += if left { step } else { -step };
    }
    let back = bodies[mover].position - bodies[still].position;
    if let Some((normal, distance, _)) = overlap(&bodies[still], &bodies[mover], back, reach)? {
        bodies[mover].position += scale(normal, reach - distance)?;
    }
    Ok(())
}

/// Two wall-held bodies of the pinned pass separate along the wall's tangent at `a` only
/// (CR-§3.5), in proportion to their mobilities.
fn slide_along_wall(
    bodies: &mut [ContactBody],
    ai: usize,
    bi: usize,
    terrain: ContactTerrain<'_>,
    (ma, mb): (i64, i64),
    reach: SimScalar,
    delta: SimVec2,
) -> Result<(), CleanroomMathError> {
    let Ok(gradient) = terrain.gradient(bodies[ai].position).normalize() else {
        return Ok(());
    };
    let mut tangent = SimVec2::new(-gradient.y, gradient.x);
    let mut along = delta.dot(tangent);
    if along < SimScalar::ZERO {
        tangent = -tangent;
        along = -along;
    }
    let across = delta.cross_2d(tangent).abs();
    let room = (reach * reach - across * across).max(SimScalar::ZERO);
    let need = room.sqrt().unwrap_or(SimScalar::ZERO) - along;
    if need <= SimScalar::ZERO {
        return Ok(());
    }
    let step = scale(tangent, need)?;
    let back = scale_ratio(step, ma, ma + mb)?;
    bodies[ai].position -= back;
    bodies[bi].position += scale_ratio(step, mb, ma + mb)?;
    Ok(())
}

/// Moves `u` by `delta`; an anchored attacker instead rotates about its target, keeping its
/// range exactly, by at most the slide cap unless both bodies are anchored (`free`, then 1.5×).
fn shove(
    u: &mut ContactBody,
    delta: SimVec2,
    tangential: bool,
    free: bool,
    params: ContactParams,
) -> Result<(), CleanroomMathError> {
    if !tangential {
        u.position += delta;
        return Ok(());
    }
    let Some(target) = u.anchor else {
        return Ok(());
    };
    let arm = u.position - target;
    let range = length(arm);
    let Ok(radial) = arm.normalize() else {
        return Ok(());
    };
    let tangent = SimVec2::new(-radial.y, radial.x);
    let mut slide = delta.dot(tangent);
    if free {
        slide = super::fixed::mul_toward_zero(slide, milli(1500))?;
    } else {
        let cap = params.anchored_slide_per_tick;
        slide = slide.clamp(-cap, cap);
    }
    let moved = arm + scale(tangent, slide)?;
    let Ok(direction) = moved.normalize() else {
        return Ok(());
    };
    u.position = target + scale(direction, range)?;
    Ok(())
}

/// Layer 5: every body that is not holding and lies inside its terrain is projected out: along
/// the wall-distance gradient by its deficit, at most [`CLAMP_STEPS`] times (a zero gradient
/// ends the projection), or into the rectangle shrunk by its radius in one step. A body that a
/// barrier stops is held out of it first and counts as held like a clamped one, by something it
/// is not to be pushed back into.
///
/// # Errors
/// A [`CleanroomMathError`] for positions beyond the map's range, or
/// [`CleanroomMathError::UnknownTerrain`].
pub fn clamp(
    bodies: &mut [ContactBody],
    terrains: &[ContactTerrain<'_>],
    barriers: &[Barrier],
) -> Result<(), CleanroomMathError> {
    for body in bodies.iter_mut().filter(|b| !b.hold) {
        body.leave_barriers(barriers)?;
        if body.barrier_hit {
            body.wall_hit = true;
            body.enemy_hit = true;
        }
        match terrain_of(terrains, body)? {
            ContactTerrain::Walls(walls) => clamp_to_walls(body, walls)?,
            ContactTerrain::Rectangle { width, height } => {
                let inside = clamp_into_rectangle(body.position, body.radius, width, height);
                if inside != body.position {
                    body.position = inside;
                    body.wall_hit = true;
                }
            }
        }
    }
    Ok(())
}

/// One body's projection out of its walls (see [`clamp`]). The map's edge is exact: the sampled
/// distance is a floor in 1/64 world units and its gradient a difference of floors, so the
/// projection may end up to a unit short of the edge, where the shared domain test
/// (`MotionPolicy::contains`) refuses the body.
fn clamp_to_walls(
    body: &mut ContactBody,
    walls: &WallDistanceField,
) -> Result<(), CleanroomMathError> {
    for _ in 0..CLAMP_STEPS {
        let have = walls.sample(body.position);
        if have >= body.clearance {
            break;
        }
        let (gx, gy) = walls.gradient(body.position);
        let Ok(direction) = SimVec2::from_i32(gx, gy).normalize() else {
            break;
        };
        let deficit = SimScalar::from_raw(i64::from(body.clearance - have) * WALL_UNIT_RAW);
        body.position += scale(direction, deficit)?;
        body.wall_hit = true;
    }
    let lattice = walls.lattice();
    let corner = u32::try_from(lattice.len()).map_or(0, |points| points.saturating_sub(1));
    let extent = lattice.position(corner);
    let radius = SimScalar::from_raw(i64::from(body.clearance) * WALL_UNIT_RAW);
    let inside = clamp_into_rectangle(body.position, radius, extent.x, extent.y);
    if inside != body.position {
        body.position = inside;
        body.wall_hit = true;
    }
    Ok(())
}

/// The terrain `body` is clamped against.
fn terrain_of<'a>(
    terrains: &[ContactTerrain<'a>],
    body: &ContactBody,
) -> Result<ContactTerrain<'a>, CleanroomMathError> {
    terrains
        .get(usize::from(body.terrain))
        .copied()
        .ok_or(CleanroomMathError::UnknownTerrain(body.terrain))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_map::fields::{FineLattice, WallMask};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn at(x: u32, y: u32) -> SimVec2 {
        SimVec2::new(milli(x), milli(y))
    }

    fn body(id: u32, owner: u8, position: SimVec2, mode: CleanroomMode) -> ContactBody {
        ContactBody {
            id: EntityId(id),
            owner: PlayerId(owner),
            class: CollisionClass::GROUND,
            position,
            previous: position,
            radius: milli(375),
            separation: milli(450),
            clearance: 24,
            push_priority: 10,
            hold: false,
            mode,
            moving: mode == CleanroomMode::Move,
            no_detour: false,
            anchor: None,
            wall_hit: false,
            enemy_hit: false,
            terrain: 0,
            arrived: 0,
            barred: None,
            barrier_hit: false,
        }
    }

    fn params() -> ContactParams {
        ContactParams {
            moving_overlap_permille: 120,
            anchored_slide_mobility_permille: 300,
            anchored_slide_per_tick: milli(40),
            air_spread_per_tick: milli(100),
        }
    }

    fn open() -> Result<WallDistanceField, Box<dyn std::error::Error>> {
        Ok(WallDistanceField::build(&WallMask::open(
            FineLattice::with_points(81, 81)?,
        )))
    }

    /// A box whose west side is wall up to x = 1.75.
    fn west_wall() -> Result<WallDistanceField, Box<dyn std::error::Error>> {
        let lattice = FineLattice::with_points(81, 81)?;
        let mut mask = WallMask::open(lattice);
        for y in 0..81 {
            for x in 0..8 {
                mask.set(y * 81 + x);
            }
        }
        Ok(WallDistanceField::build(&mask))
    }

    fn run(bodies: &mut [ContactBody], walls: &WallDistanceField) -> TestResult {
        resolve(
            bodies,
            &mut NeighbourGrid::default(),
            (&[ContactTerrain::Walls(walls)], &[]),
            params(),
            &mut ContactScratch::default(),
        )?;
        Ok(())
    }

    /// A flyer of `body`'s state: class `AIR`, clamped to a 20 × 20 rectangle (terrain 0).
    fn flyer(id: u32, owner: u8, position: SimVec2, mode: CleanroomMode) -> ContactBody {
        ContactBody {
            class: CollisionClass::AIR,
            ..body(id, owner, position, mode)
        }
    }

    /// One contact tick over flyers only.
    fn fly(bodies: &mut [ContactBody]) -> TestResult {
        let side = SimScalar::from_i32(20);
        resolve(
            bodies,
            &mut NeighbourGrid::default(),
            (
                &[ContactTerrain::Rectangle {
                    width: side,
                    height: side,
                }],
                &[],
            ),
            params(),
            &mut ContactScratch::default(),
        )?;
        Ok(())
    }

    #[test]
    fn moving_flyers_overlap_freely_friend_or_enemy() -> TestResult {
        // Q0267: no contact rule acts on a moving flyer, nor on an idle one it overlaps.
        use CleanroomMode::{Idle, Move};
        let mut bodies = [
            flyer(1, 0, at(5000, 5000), Move),
            flyer(2, 0, at(5100, 5000), Move),
            flyer(3, 1, at(5000, 5100), Move),
            flyer(4, 0, at(5050, 5050), Idle),
        ];
        let before = bodies;
        fly(&mut bodies)?;
        for (a, b) in before.iter().zip(&bodies) {
            assert_eq!(a.position, b.position, "flyer {:?} moved", a.id);
        }
        Ok(())
    }

    #[test]
    fn idle_friendly_flyers_spread_to_their_separation_radii_at_the_capped_rate() -> TestResult {
        use CleanroomMode::Idle;
        let mut bodies = [
            flyer(1, 0, at(5000, 5000), Idle),
            flyer(2, 0, at(5100, 5000), Idle),
        ];
        let mut gap = length(bodies[1].position - bodies[0].position);
        let reach = milli(900);
        for _ in 0..40 {
            let before = bodies;
            fly(&mut bodies)?;
            for (a, b) in before.iter().zip(&bodies) {
                assert!(
                    length(b.position - a.position) <= milli(100),
                    "{:?} too fast",
                    a.id
                );
            }
            let now = length(bodies[1].position - bodies[0].position);
            assert!(now >= gap, "the pair closed in: {gap:?} -> {now:?}");
            gap = now;
        }
        // Spread apart to the separation sum (0.45 + 0.45), within rounding, and no further.
        assert!(reach - gap < milli(1) && gap <= reach, "gap {gap:?}");
        // The pair spreads symmetrically, along its axis.
        assert_eq!(bodies[0].position.y, milli(5000));
        let centre = bodies[0].position.x + bodies[1].position.x - milli(5000) - milli(5100);
        assert!(
            centre.abs() < milli(1),
            "the pair's centre moved by {centre:?}"
        );
        Ok(())
    }

    #[test]
    fn idle_enemy_flyers_never_spread_each_other() -> TestResult {
        use CleanroomMode::Idle;
        let mut bodies = [
            flyer(1, 0, at(5000, 5000), Idle),
            flyer(2, 1, at(5100, 5000), Idle),
        ];
        let before = bodies;
        fly(&mut bodies)?;
        assert_eq!(before, bodies);
        Ok(())
    }

    #[test]
    fn a_flyer_on_hold_stays_and_its_idle_friend_takes_the_whole_spread() -> TestResult {
        use CleanroomMode::Idle;
        let mut holder = flyer(1, 0, at(5000, 5000), Idle);
        holder.hold = true;
        let mut bodies = [holder, flyer(2, 0, at(5500, 5000), Idle)];
        fly(&mut bodies)?;
        assert_eq!(bodies[0].position, at(5000, 5000));
        assert_eq!(bodies[1].position.y, milli(5000));
        let step = bodies[1].position.x - milli(5600);
        assert!(
            step.abs() < milli(1),
            "the friend's step is off the cap by {step:?}"
        );
        Ok(())
    }

    #[test]
    fn an_anchored_flyer_only_rotates_about_its_target_while_it_spreads() -> TestResult {
        use CleanroomMode::{Attack, Idle};
        let target = at(5000, 8000);
        let mut anchored = flyer(1, 0, at(5000, 5000), Attack);
        anchored.anchor = Some(target);
        let mut bodies = [anchored, flyer(2, 0, at(5000, 5400), Idle)];
        let range = length(bodies[0].position - target);
        // Coincident x: the spread axis is radial; nudge the friend sideways so the request
        // has a tangential part.
        bodies[1].position = at(5200, 5300);
        fly(&mut bodies)?;
        let after = length(bodies[0].position - target);
        assert!(
            (after - range).abs() < milli(1),
            "range {range:?} -> {after:?}"
        );
        assert_ne!(bodies[0].position, at(5000, 5000));
        Ok(())
    }

    #[test]
    fn a_ground_body_never_spreads_by_its_separation_radius() -> TestResult {
        // Two idle ground friends 0.8 apart: their radii (0.375 each) do not touch, so the
        // separation radii (0.45 each) must not part them.
        let walls = open()?;
        let mut bodies = [
            body(1, 0, at(5000, 5000), CleanroomMode::Idle),
            body(2, 0, at(5800, 5000), CleanroomMode::Idle),
        ];
        let before = bodies;
        run(&mut bodies, &walls)?;
        assert_eq!(before, bodies);
        Ok(())
    }

    #[test]
    fn the_mobility_table_follows_state_first() {
        use CleanroomMode::{Attack, Idle, Move, Wait};
        let mut hold = body(1, 0, at(0, 0), Idle);
        hold.hold = true;
        let mover = body(2, 0, at(0, 0), Move);
        let idle = body(3, 0, at(0, 0), Idle);
        let waiting = body(4, 0, at(0, 0), Wait);
        let anchored = body(5, 0, at(0, 0), Attack);
        let enemy_idle = body(6, 1, at(0, 0), Idle);
        let enemy_mover = body(7, 1, at(0, 0), Move);
        assert_eq!(mobility(&hold, &mover), 0);
        assert_eq!(mobility(&hold, &enemy_mover), 0);
        assert_eq!(
            mobility(&enemy_idle, &mover),
            0,
            "nobody is moved by an enemy unless moving"
        );
        assert_eq!(mobility(&enemy_mover, &mover), 1000);
        assert_eq!(mobility(&anchored, &mover), -1, "anchored: rotate only");
        assert_eq!(mobility(&mover, &idle), 250, "movers shoulder idle friends");
        assert_eq!(mobility(&mover, &waiting), 250);
        assert_eq!(mobility(&mover, &mover), 1000);
        assert_eq!(mobility(&mover, &anchored), 1000);
        assert_eq!(mobility(&idle, &mover), 1000, "idle units lose");
        let mut queued = mover;
        queued.no_detour = true;
        assert_eq!(mobility(&queued, &idle), 1000);
    }

    /// The partners a body met in the first pass are not all it can meet: a push in that pass
    /// can carry it over a cell line, where a larger body waits.
    #[test]
    fn a_body_pushed_over_a_cell_line_meets_the_body_beyond_it() -> TestResult {
        let walls = open()?;
        // The scan of the small body reaches 0.375 + 3.0 from 6.6: short of the cell line at 10.
        let large = ContactBody {
            radius: SimScalar::from_i32(3),
            clearance: 192,
            ..body(3, 0, at(10_010, 10_500), CleanroomMode::Idle)
        };
        let mut bodies = [
            body(1, 0, at(6600, 10_500), CleanroomMode::Idle),
            body(2, 0, at(6100, 10_500), CleanroomMode::Idle),
            large,
        ];
        let reach = bodies[0].radius + large.radius;
        assert!(length(large.position - bodies[0].position) > reach);
        run(&mut bodies, &walls)?;
        assert!(bodies[0].position.x > at(6600, 0).x, "its friend pushed it");
        let gap = length(bodies[2].position - bodies[0].position);
        assert!(gap >= reach - milli(1), "{gap:?} of {reach:?}");
        Ok(())
    }

    #[test]
    fn two_moving_friends_keep_their_overlap_allowance_and_others_separate_exactly() -> TestResult {
        let walls = open()?;
        // Moving friends 0.70 apart: within 0.75 · 0.88 = 0.66? No — 0.70 > 0.66, untouched.
        let mut pair = [
            body(1, 0, at(5000, 5000), CleanroomMode::Move),
            body(2, 0, at(5700, 5000), CleanroomMode::Move),
        ];
        run(&mut pair, &walls)?;
        assert_eq!(pair[0].position, at(5000, 5000));
        assert_eq!(pair[1].position, at(5700, 5000));
        // Idle friends 0.70 apart are separated to (nearly) the full radius sum.
        let mut pair = [
            body(1, 0, at(5000, 5000), CleanroomMode::Idle),
            body(2, 0, at(5700, 5000), CleanroomMode::Idle),
        ];
        run(&mut pair, &walls)?;
        let gap = length(pair[1].position - pair[0].position);
        assert!(gap >= milli(749), "{gap:?}");
        Ok(())
    }

    #[test]
    fn a_holder_never_moves_and_an_idle_enemy_is_never_pushed() -> TestResult {
        let walls = open()?;
        let mut holder = body(1, 0, at(5000, 5000), CleanroomMode::Idle);
        holder.hold = true;
        let mut bodies = [holder, body(2, 0, at(5500, 5000), CleanroomMode::Move)];
        run(&mut bodies, &walls)?;
        assert_eq!(bodies[0].position, at(5000, 5000));
        let mut bodies = [
            body(1, 1, at(5000, 5000), CleanroomMode::Idle),
            body(2, 0, at(5500, 5000), CleanroomMode::Move),
        ];
        run(&mut bodies, &walls)?;
        assert_eq!(bodies[0].position, at(5000, 5000), "the enemy stays");
        assert!(bodies[1].position.x > milli(5500), "the mover gives way");
        Ok(())
    }

    /// A standing body of `owner` that arrived on tick `arrived`.
    fn standing(id: u32, owner: u8, x: u32, arrived: u32, mode: CleanroomMode) -> ContactBody {
        ContactBody {
            arrived,
            ..body(id, owner, at(x, 5000), mode)
        }
    }

    #[test]
    fn of_two_standing_enemies_the_last_arrival_backs_out_fully() -> TestResult {
        use CleanroomMode::{Attack, Idle, Wait};
        let walls = open()?;
        // Whatever the ids and the modes, the earlier arrival never moves.
        for (first, second) in [(10, 20), (20, 10)] {
            for mode in [Idle, Wait, Attack] {
                let mut bodies = [
                    standing(1, 0, 5000, first, mode),
                    standing(2, 1, 5400, second, Idle),
                ];
                let before = bodies;
                run(&mut bodies, &walls)?;
                let (stays, leaves) = if first < second { (0, 1) } else { (1, 0) };
                assert_eq!(bodies[stays].position, before[stays].position);
                assert_ne!(bodies[leaves].position, before[leaves].position);
                let gap = length(bodies[1].position - bodies[0].position);
                assert!(gap >= milli(749), "parted in one tick: {gap:?}");
                assert_eq!(bodies[leaves].position.y, milli(5000), "straight back");
            }
        }
        Ok(())
    }

    #[test]
    fn standing_enemies_that_arrived_together_are_told_apart_by_id() -> TestResult {
        let walls = open()?;
        // On one spot, too, where the ids also give the direction.
        for x in [5400, 5000] {
            let mut bodies = [
                standing(1, 0, 5000, 10, CleanroomMode::Idle),
                standing(2, 1, x, 10, CleanroomMode::Idle),
            ];
            run(&mut bodies, &walls)?;
            assert_eq!(bodies[0].position, at(5000, 5000), "the lower id stays");
            let gap = length(bodies[1].position - bodies[0].position);
            assert!(gap >= milli(749), "{gap:?}");
        }
        Ok(())
    }

    #[test]
    fn a_late_arrival_held_by_a_wall_never_moves_the_unit_that_was_there() -> TestResult {
        let walls = west_wall()?;
        // The wall face is at x = 1.75: the late unit's way out ends there.
        let mut bodies = [
            standing(1, 0, 2600, 10, CleanroomMode::Idle),
            standing(2, 1, 2200, 20, CleanroomMode::Idle),
        ];
        run(&mut bodies, &walls)?;
        assert_eq!(bodies[0].position, at(2600, 5000), "it was there first");
        assert!(walls.sample(bodies[1].position) >= 24 - 1, "terrain wins");
        Ok(())
    }

    #[test]
    fn an_immovable_enemy_stays_even_when_it_arrived_last() -> TestResult {
        let walls = open()?;
        let mut post = standing(1, 1, 5000, 20, CleanroomMode::Idle);
        post.hold = true;
        let mut bodies = [post, standing(2, 0, 5500, 10, CleanroomMode::Idle)];
        run(&mut bodies, &walls)?;
        assert_eq!(bodies[0].position, at(5000, 5000));
        assert!(length(bodies[1].position - bodies[0].position) >= milli(749));
        Ok(())
    }

    #[test]
    fn a_still_unit_gives_way_to_an_immovable_enemy_and_an_anchored_one_keeps_range() -> TestResult
    {
        let walls = open()?;
        let mut post = body(1, 1, at(5000, 5000), CleanroomMode::Idle);
        post.hold = true;
        let mut bodies = [post, body(2, 0, at(5500, 5000), CleanroomMode::Wait)];
        run(&mut bodies, &walls)?;
        assert_eq!(
            bodies[0].position,
            at(5000, 5000),
            "the immovable enemy stays"
        );
        assert!(
            length(bodies[1].position - at(5000, 5000)) >= milli(749),
            "the unit gives way"
        );
        // An anchored attacker of another target slides round that target instead.
        let target = at(7000, 5000);
        let mut attacker = body(2, 0, at(6000, 5100), CleanroomMode::Attack);
        attacker.anchor = Some(target);
        let mut post = body(1, 1, at(5500, 5300), CleanroomMode::Idle);
        post.hold = true;
        let before = length(attacker.position - target);
        let mut bodies = [post, attacker];
        run(&mut bodies, &walls)?;
        let after = length(bodies[1].position - target);
        assert!(
            (after - before).abs() <= SimScalar::from_raw(1 << 12),
            "{before:?} {after:?}"
        );
        assert!(bodies[1].position != at(6000, 5100), "it slid");
        // Inside its own target, which holds, it steps back: no slide would part the two.
        let mut post = body(1, 1, at(5000, 5000), CleanroomMode::Idle);
        post.hold = true;
        let mut attacker = body(2, 0, at(5500, 5000), CleanroomMode::Attack);
        attacker.anchor = Some(post.position);
        let mut bodies = [post, attacker];
        run(&mut bodies, &walls)?;
        assert!(
            length(bodies[1].position - at(5000, 5000)) >= milli(749),
            "it stands clear of its target"
        );
        Ok(())
    }

    #[test]
    fn a_friend_never_presses_a_still_unit_back_into_an_immovable_enemy() -> TestResult {
        // B-417: a waiting unit between an immovable enemy and a friend shouldering it. The
        // friend's pair comes after the enemy's in every pass, so without the pinned pass's
        // terrain rule the last word was the friend's and the unit stood inside the enemy.
        let walls = open()?;
        let mut post = body(1, 1, at(5000, 5000), CleanroomMode::Idle);
        post.hold = true;
        post.radius = SimScalar::ONE;
        let mover = body(2, 0, at(6900, 5000), CleanroomMode::Move);
        let waiter = body(3, 0, at(6300, 5000), CleanroomMode::Wait);
        let mut bodies = [post, mover, waiter];
        run(&mut bodies, &walls)?;
        assert_eq!(bodies[0].position, at(5000, 5000), "the enemy stays");
        let clear = length(bodies[2].position - at(5000, 5000));
        assert!(
            clear >= milli(1374),
            "the unit is clear of the enemy: {clear:?}"
        );
        Ok(())
    }

    #[test]
    fn an_anchored_attacker_rotates_about_its_target_keeping_its_range() -> TestResult {
        let walls = open()?;
        let target = at(5000, 5000);
        let mut anchored = body(1, 0, at(6000, 5000), CleanroomMode::Attack);
        anchored.anchor = Some(target);
        let mover = body(2, 0, at(6000, 5500), CleanroomMode::Move);
        let mut bodies = [anchored, mover];
        run(&mut bodies, &walls)?;
        let range = length(bodies[0].position - target);
        assert!(
            (range - SimScalar::ONE).abs() <= SimScalar::from_raw(64),
            "{range:?}"
        );
        assert!(bodies[0].position != at(6000, 5000), "slid along its ring");
        let slid = length(bodies[0].position - at(6000, 5000));
        assert!(slid <= milli(41) * 4, "slow: {slid:?}");
        Ok(())
    }

    #[test]
    fn a_friend_walked_up_to_a_standing_enemy_stops_there_and_holds_the_mover() -> TestResult {
        // The enemy stood first; the idle friend was walked up to it, with the mover behind it.
        let mut bodies = [
            standing(1, 1, 12_000, 1, CleanroomMode::Idle),
            standing(2, 0, 11_300, 9, CleanroomMode::Idle),
            standing(3, 0, 10_600, 9, CleanroomMode::Move),
        ];
        bodies[2].moving = true;
        let walls = open()?;
        run(&mut bodies, &walls)?;
        let gap = |a: &ContactBody, b: &ContactBody| {
            length(a.position - b.position) - (a.radius + b.radius)
        };
        assert_eq!(bodies[0].position, bodies[0].previous, "the enemy stays");
        assert!(bodies[1].enemy_hit);
        assert!(gap(&bodies[0], &bodies[1]) >= -milli(1), "{bodies:?}");
        assert!(gap(&bodies[1], &bodies[2]) >= -milli(1), "{bodies:?}");
        Ok(())
    }

    #[test]
    fn a_mover_shoulders_a_friend_at_a_wall_aside() -> TestResult {
        // The wall face is at x = 1.75. A body stands at it, and a friend comes at it square to
        // the wall, tick after tick; before, the two stood pressed together for good.
        let walls = west_wall()?;
        let mut bodies = [
            body(1, 0, at(2125, 5000), CleanroomMode::Idle),
            body(2, 0, at(2900, 5000), CleanroomMode::Move),
        ];
        for _ in 0..60 {
            for body in &mut bodies {
                body.previous = body.position;
                body.wall_hit = false;
            }
            bodies[1].position.x -= milli(120);
            run(&mut bodies, &walls)?;
        }
        assert!(bodies[1].position.x < milli(2200), "{:?}", bodies[1]);
        let aside = (bodies[0].position.y - milli(5000)).abs();
        assert!(aside >= milli(600), "{:?}", bodies[0]);
        Ok(())
    }

    #[test]
    fn the_clamp_projects_a_body_out_of_a_wall() -> TestResult {
        let walls = west_wall()?;
        // The wall face is at x = 7/4 = 1.75; a body of clearance 24/64 at x = 1.8 is inside.
        let mut bodies = [body(1, 0, at(1800, 10_000), CleanroomMode::Move)];
        clamp(&mut bodies, &[ContactTerrain::Walls(&walls)], &[])?;
        assert!(
            walls.sample(bodies[0].position) >= 24 - 1,
            "{:?}",
            bodies[0].position
        );
        assert!(bodies[0].wall_hit);
        Ok(())
    }

    /// The air partition's clamp (Amendment 18, A18-2 layer 5): the centre is held inside the
    /// map shrunk by the radius, corners included; a body wider than the map sits at its middle,
    /// as `clamp_into_domain` places it.
    #[test]
    fn the_rectangle_clamp_holds_centres_inside_the_shrunk_map() -> TestResult {
        let (width, height) = (SimScalar::from_i32(10), SimScalar::from_i32(6));
        let rectangle = [ContactTerrain::Rectangle { width, height }];
        let mut bodies = [
            body(1, 0, at(100, 200), CleanroomMode::Move),
            body(2, 0, at(9900, 5900), CleanroomMode::Move),
            body(3, 0, at(5000, 3000), CleanroomMode::Move),
        ];
        clamp(&mut bodies, &rectangle, &[])?;
        assert_eq!(bodies[0].position, at(375, 375), "bottom-left corner");
        assert_eq!(bodies[1].position, at(9625, 5625), "top-right corner");
        assert_eq!(bodies[2].position, at(5000, 3000), "inside: untouched");
        assert!(bodies[0].wall_hit && bodies[1].wall_hit && !bodies[2].wall_hit);
        let wide = clamp_into_rectangle(at(1000, 1000), SimScalar::from_i32(6), width, height);
        assert_eq!(
            wide,
            SimVec2::new(SimScalar::from_i32(5), SimScalar::from_i32(3))
        );
        let mut unknown = [body(4, 0, at(0, 0), CleanroomMode::Move)];
        unknown[0].terrain = 1;
        assert_eq!(
            clamp(&mut unknown, &rectangle, &[]),
            Err(CleanroomMathError::UnknownTerrain(1))
        );
        Ok(())
    }
}
