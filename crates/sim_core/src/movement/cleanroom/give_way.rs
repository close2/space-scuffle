//! Idle friends step aside for a moving friend and walk back: which way, how fast, how far.
//!
//! # Responsibility
//! [`GiveWayPass`] turns the velocities steering chose for the moving units of a tick into steps
//! of the idle friends in their way, the way an idle `StarCraft` II unit makes room for a friend;
//! [`way_back`] then takes each friend back to where it stood:
//! 1. **Asking.** A mover asks every idle friend it would run into before it stops ([`asked_step`]), early enough
//!    for the friend to be clear when it comes, to step sideways out of its run and by no more
//!    than that takes: to the side the friend already stands on (straight ahead, a side its id
//!    decides), or on to the side it stepped to last tick or has already left its post for, so that
//!    movers left and right of it do not send it to and fro. A friend that is touched all the same goes ahead of the
//!    mover as well, so that the mover loses no way (a line steps back out of a packed army at
//!    once), but only in its first [`GiveWayParams::ahead`] ticks: nobody is carried along. A
//!    friend beside or behind the mover is asked nothing.
//! 2. **Handing on.** A friend that gives way asks the idle friends its own step would touch to go
//!    ahead of it, at most [`GiveWayParams::chain`] deep, so a packed block opens at once instead
//!    of holding the mover up body by body. One that made way last tick is not sent back so.
//! 3. **An end.** A friend that gave way for [`GiveWayParams::patience`] ticks refuses for
//!    [`GiveWayParams::rest`] ticks and movers go round it: a row of movers or a wall behind it
//!    cannot keep it walking.
//! 4. **The way back.** The first step remembers where the friend stood, its post
//!    ([`GiveWay::post`], hashed). Once nobody has asked it for room for [`GiveWayParams::quiet`]
//!    ticks and no friend is on its way through, it walks back there. It goes round whoever
//!    stands in between and asks nobody for room; held up for [`SQUEEZE_FROM`] ticks it squeezes
//!    past idle friends that are off their own posts (contact parts them). A friend that stands
//!    where it belongs is never made to leave: when one has taken the post, or friends shut the
//!    way for [`STUCK_LIMIT`] ticks, the place where it stands now is good enough. So that few
//!    are shut out, those with the inner posts go back first (`goes_back_first`). A friend that
//!    one making way pushed off its place walks back too ([`GiveWay::nudged`]); one that a friend
//!    walking back pushed does not, or the block would never come to rest.
//!
//! A post is where the player left the unit, so any order ends it
//! ([`CleanroomMemory::begin_order`](super::memory::CleanroomMemory::begin_order)).
//!
//! Who may be asked is the caller's decision ([`SnapshotBody::gives_way`]): a unit with nothing
//! to do, never one that holds position, attacks, casts, builds, harvests or flies, nor an
//! enemy, nor a group member that has arrived when the asker is on its way to the same place, nor the
//! unit the asker is walking up to.
//!
//! # How it fits
//! The tick entry runs the pass once per tick between steering and integration, over tick-start
//! positions, and then [`way_back`] for every free friend off its post that nobody asked; steering has already ignored the friends that will give way
//! ([`super::steer`]), and contact then parts whatever still overlaps. The module is **pure**.
//!
//! # Units
//! World units and world units per tick; durations in ticks.
//!
//! # Invariants
//! - Integer only. Askers ask in the caller's order and a body's asked steps are summed, so the
//!   result is a function of the input order alone.
//! - No friend steps faster than its own greatest speed.
//! - The work is one grid query per mover, per friend that gives way and per friend off its post.
//! - A way back ends, and with it all pushing: every tick that brings a friend no nearer
//!   ([`brings_nearer`]), and every one it squeezes, counts ([`GiveWay::stuck`]), and the count
//!   starts anew only when a mover asks it for room again. An order, a target or a cast ends the
//!   way back at once.

use sim_types::{CollisionClass, PlayerId, SimScalar, SimVec2};

use super::fixed::{
    div_scalar_toward_zero, length, milli, mul_toward_zero, rotate, scale, shorter_than,
};
use super::fixed::{normalize_or_fallback, CleanroomMathError};
use super::memory::GiveWay;
use super::neighbours::NeighbourGrid;
use super::snapshot::SnapshotBody;

/// How far beyond touching a friend steps out of a mover's run, world units: enough that the
/// rounding of either position does not make them touch.
pub const CLEAR_MARGIN: SimScalar = milli(20);

/// How near its post a friend counts as back, world units.
const AT_POST: SimScalar = milli(30);

/// How near a friend that stands where it belongs may stand to a post, as a part of the distance
/// at which the two bodies touch; one that stands nearer has taken it.
const TAKEN: SimScalar = milli(800);

/// How far to a side of its post a friend goes on to that side, world units.
const COMMITTED: SimScalar = milli(50);

/// How far ahead of a mover a friend waits before it walks back, world units.
const WATCH: SimScalar = milli(4000);

/// How far a step along a body leads off it, world units: rounding must not lead into it.
const OFF_THE_BODY: SimScalar = milli(2);

/// A shorter step than this, world units, gets a friend nowhere.
const LEAST_STEP: SimScalar = milli(5);

/// Ticks a friend's way back is held up before it squeezes past idle friends off their posts, and
/// before those no longer let it go back first.
pub const SQUEEZE_FROM: u16 = 10;

/// The count of such ticks at which it stays where it is.
pub const STUCK_LIMIT: u16 = 50;

/// The farthest ahead a mover asks, world units.
const NOTICE: SimScalar = milli(2500);

/// The rules the pass reads (the `cleanroom` rules section).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GiveWayParams {
    /// The sideways part of a step, as a fraction of the asker's speed.
    pub side: SimScalar,
    /// How many friends deep a step is handed on; 1 asks only the friends the movers touch.
    pub chain: u16,
    /// Ticks a friend gives way before it refuses.
    pub patience: u16,
    /// Ticks it then refuses.
    pub rest: u16,
    /// Ticks nobody has asked it for room before it walks back.
    pub quiet: u16,
}

/// A body that asks for room: a moving unit, or a friend that is giving way itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Asker {
    /// Its owner: only friends are asked.
    pub owner: PlayerId,
    /// Its collision class: only bodies it can touch are asked.
    pub class: CollisionClass,
    /// Its position at the start of the tick, world units.
    pub position: SimVec2,
    /// Its body radius, world units.
    pub radius: SimScalar,
    /// The step it is about to take, world units per tick.
    pub velocity: SimVec2,
    /// Its route group, 0 for none: a member that has arrived stays for it.
    pub group: u32,
    /// The way it has left to where it stops, world units, if it walks to a point: a friend it
    /// cannot reach before that is not in its way.
    pub stops_in: Option<SimScalar>,
    /// Where the body it is walking up to stands, if it is (a target, a followed unit): that one
    /// stays for it.
    pub walks_up_to: Option<SimVec2>,
    /// Whether it is a friend giving way itself, which hands the step on.
    pub hands_on: bool,
}

/// Whether a unit that stops after `left` of its way stands still before it touches a body `ahead`
/// of it and `aside` of its run, the two `touch` apart when they touch: it will stand beside that
/// body or short of it, so the body is not in its way. World units.
fn stops_before(left: SimScalar, ahead: SimScalar, aside: SimScalar, touch: SimScalar) -> bool {
    let half_chord = (touch * touch - aside * aside)
        .max(SimScalar::ZERO)
        .sqrt()
        .unwrap_or(SimScalar::ZERO);
    ahead - half_chord >= left
}

/// The step `asker` asks of `body` (module documentation, 1. and 2.), world units per tick;
/// `None` when the body is not in its way yet.
///
/// # Errors
/// A [`CleanroomMathError`] for offsets beyond the map's range.
pub fn asked_step(
    asker: &Asker,
    body: &SnapshotBody,
    side: SimScalar,
) -> Result<Option<SimVec2>, CleanroomMathError> {
    let speed = length(asker.velocity);
    if speed <= SimScalar::ZERO {
        return Ok(None);
    }
    let direction = SimVec2::new(
        div_scalar_toward_zero(asker.velocity.x, speed)?,
        div_scalar_toward_zero(asker.velocity.y, speed)?,
    );
    let offset = body.position - asker.position;
    let ahead = offset.dot(direction);
    let reach = asker.radius + body.radius + CLEAR_MARGIN;
    let aside = direction.cross_2d(offset);
    let short = reach - aside.abs();
    if ahead <= SimScalar::ZERO || short <= SimScalar::ZERO {
        return Ok(None);
    }
    // The way the asker can go before it touches the body: the near end of its run's chord.
    let half_chord = (reach * reach - aside * aside)
        .max(SimScalar::ZERO)
        .sqrt()
        .unwrap_or(SimScalar::ZERO);
    let gap = (ahead - half_chord).max(SimScalar::ZERO);
    if asker
        .stops_in
        .is_some_and(|left| stops_before(left, ahead, aside, reach - CLEAR_MARGIN))
    {
        return Ok(None);
    }
    if asker.hands_on {
        // Not back against the step it took out of a mover's way.
        let back = body.makes_way && body.last_step.dot(direction) < SimScalar::ZERO;
        return if gap < speed && !back {
            Ok(Some(scale(direction, speed - gap)?))
        } else {
            Ok(None)
        };
    }
    let pace = mul_toward_zero(speed, side)?.min(body.max_speed);
    if pace <= SimScalar::ZERO {
        return Ok(None);
    }
    let stepping = direction.cross_2d(body.last_step);
    let begun = body.makes_way && stepping.abs() > LEAST_STEP;
    // The asker's way in the ticks the friend needs to get clear. One that has begun goes on for
    // longer: at the edge of the notice it would step and stand by turns.
    let notice = mul_toward_zero(short, div_scalar_toward_zero(speed, pace)?)? + speed;
    let notice = if begun { notice + notice } else { notice };
    if gap >= notice.min(NOTICE) {
        return Ok(None);
    }
    let gone = direction.cross_2d(body.off_post);
    let to_left = if begun {
        stepping > SimScalar::ZERO
    } else if gone.abs() > COMMITTED {
        gone > SimScalar::ZERO
    } else if aside == SimScalar::ZERO {
        body.id.0.is_multiple_of(2)
    } else {
        aside > SimScalar::ZERO
    };
    let room = if to_left == (aside > SimScalar::ZERO) {
        short
    } else {
        reach + aside.abs()
    };
    let left = SimVec2::new(-direction.y, direction.x);
    let sideways = room.min(pace);
    let sidestep = scale(left, if to_left { sideways } else { -sideways })?;
    // One that is not clear in time at first goes ahead as well, so that the mover loses no way.
    let ahead = if body.hurries {
        (speed - gap).max(SimScalar::ZERO)
    } else {
        SimScalar::ZERO
    };
    Ok(Some(sidestep + scale(direction, ahead)?))
}

/// A friend on its way back to its post.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WayBack {
    /// It stands on its post or as good as, or another has taken it.
    There,
    /// A mover is about to come through: it waits.
    Wait,
    /// Others stand in its way.
    Blocked,
    /// It takes this step, world units per tick.
    Step(SimVec2),
}

/// How `bodies[index]`, whose state is `state`, gets on to its post this tick (module
/// documentation, 4.). `scratch` is scratch.
///
/// # Errors
/// A [`CleanroomMathError`] for offsets beyond the map's range.
pub fn way_back(
    (index, state): (usize, GiveWay),
    bodies: &[SnapshotBody],
    grid: &NeighbourGrid,
    scratch: &mut Vec<u32>,
) -> Result<WayBack, CleanroomMathError> {
    let (Some(body), Some(post)) = (bodies.get(index), state.post) else {
        return Ok(WayBack::There);
    };
    let way = post - body.position;
    let left = length(way);
    if left <= AT_POST {
        return Ok(WayBack::There);
    }
    grid.query(body.position, WATCH + left, scratch);
    let near = || {
        scratch
            .iter()
            .filter_map(|&other| bodies.get(other as usize))
            .filter(|other| other.id != body.id && other.class.touches(body.class))
    };
    if near().any(|other| comes_through(other, body, post)) {
        return Ok(WayBack::Wait);
    }
    if near().any(|other| has_taken(other, body, post)) {
        return Ok(WayBack::There);
    }
    // Whom it may walk into: not those it squeezes past.
    let others = || {
        near()
            .filter(|other| !(state.squeezes() && may_be_squeezed(other, body)))
            .map(|other| (body.position - other.position, body.radius + other.radius))
    };
    if near().any(|other| goes_back_first(other, body, post)) {
        return Ok(WayBack::Wait);
    }
    let straight = if left <= body.max_speed {
        way
    } else {
        scale(normalize_or_fallback(way, body.id.0), body.max_speed)?
    };
    // Where a body stands that `step` leads into, from there to this one.
    let met = |step: SimVec2| {
        others()
            .find(|&(from, apart)| {
                shorter_than(from + step, apart) && (from + step).length_sq() < from.length_sq()
            })
            .map(|(from, _)| from)
    };
    let past = match first_in_the_way(others(), way, left)? {
        Some(obstacle) => Some(step_past(obstacle, way, body)?),
        None => None,
    };
    let step = match (past.filter(|&step| met(step).is_none()), met(straight)) {
        (Some(past), _) => past,
        (None, None) => straight,
        // Along the first body it meets, unless that leads into another.
        (None, Some(from)) => {
            let normal = normalize_or_fallback(from, body.id.0);
            let tangent = SimVec2::new(-normal.y, normal.x);
            let slide = scale(tangent, straight.dot(tangent))? + scale(normal, OFF_THE_BODY)?;
            if met(slide).is_some() {
                return Ok(WayBack::Blocked);
            }
            slide
        }
    };
    Ok(if brings_nearer(step, way) {
        WayBack::Step(step)
    } else {
        WayBack::Blocked
    })
}

/// Whether `step` takes a friend whose post lies `way` off (world units) enough nearer to it to
/// count: a step along a wall or a body that leads past the post does not.
#[must_use]
pub fn brings_nearer(step: SimVec2, way: SimVec2) -> bool {
    let left = length(way);
    left - length(way - step) >= LEAST_STEP.min(left)
}

/// Whether `body`, back on `post`, would shut the way back of `other`, a friend that is off its
/// post too and has farther to go: the inner places of a block fill before the outer ones. Of
/// two that would shut each other out the farther one goes, so never do all wait.
fn goes_back_first(other: &SnapshotBody, body: &SnapshotBody, post: SimVec2) -> bool {
    let way = SimVec2::ZERO - other.off_post;
    let left = way.length_sq();
    let own = (post - body.position).length_sq();
    if other.owner != body.owner
        || (left, other.id) <= (own, body.id)
        || !other.gives_way
        || other.held_up
    {
        return false;
    }
    let to_post = post - other.position;
    let along = to_post.dot(way);
    let reach = other.radius + body.radius;
    // The square of the distance of `post` from the line of the way, times the way's own.
    let aside = way.cross_2d(to_post);
    along > SimScalar::ZERO && along < left && aside.abs() < reach * length(way)
}

/// Whether `body` may squeeze past `other` on its way back: an idle friend that is off its own
/// post too. One that stands where it belongs is not made to leave.
fn may_be_squeezed(other: &SnapshotBody, body: &SnapshotBody) -> bool {
    other.gives_way && other.owner == body.owner && other.off_post != SimVec2::ZERO
}

/// The first of `others` (from its centre to the unit, and the sum of the radii) that the
/// straight way `way`, `left` long, leads into. One that covers the end of the way is none: there
/// is no way past it. World units.
fn first_in_the_way(
    others: impl Iterator<Item = (SimVec2, SimScalar)>,
    way: SimVec2,
    left: SimScalar,
) -> Result<Option<(SimVec2, SimScalar)>, CleanroomMathError> {
    let mut first = None;
    for (from, apart) in others {
        let ahead = -from.dot(way);
        if ahead <= SimScalar::ZERO || shorter_than(from + way, apart) {
            continue;
        }
        let ahead = div_scalar_toward_zero(ahead, left)?;
        let aside = div_scalar_toward_zero(way.cross_2d(from), left)?;
        let half_chord = apart * apart - aside * aside;
        if half_chord <= SimScalar::ZERO || ahead >= left {
            continue;
        }
        let gap = ahead - half_chord.sqrt().unwrap_or(SimScalar::ZERO);
        if first.is_none_or(|(least, _)| gap < least) {
            first = Some((gap, (from, apart)));
        }
    }
    Ok(first.map(|(_, obstacle)| obstacle))
}

/// The step of `body` that leads just past the obstacle (from its centre to the unit, and the sum
/// of the radii) on the side the way `way` passes it on: along the tangent, so that the direction
/// stays the same until the unit has passed. World units.
fn step_past(
    (from, apart): (SimVec2, SimScalar),
    way: SimVec2,
    body: &SnapshotBody,
) -> Result<SimVec2, CleanroomMathError> {
    let distance = length(from);
    let towards = -normalize_or_fallback(from, body.id.0);
    let apart = apart + OFF_THE_BODY;
    let sine = if distance <= apart {
        SimScalar::ONE
    } else {
        div_scalar_toward_zero(apart, distance)?
    };
    let cosine = (SimScalar::ONE - sine * sine)
        .max(SimScalar::ZERO)
        .sqrt()
        .unwrap_or(SimScalar::ZERO);
    let sine = if towards.cross_2d(way) >= SimScalar::ZERO {
        sine
    } else {
        -sine
    };
    let along = rotate(towards, cosine.raw(), sine.raw())?;
    let off = (apart - distance).max(SimScalar::ZERO).min(OFF_THE_BODY);
    Ok(scale(along, body.max_speed)? - scale(towards, off)?)
}

/// Whether `other`, a friend that stands where it belongs, has taken the place `post` of `body`,
/// as one sent there has: most of it, so not a neighbour that only leans into it.
fn has_taken(other: &SnapshotBody, body: &SnapshotBody, post: SimVec2) -> bool {
    other.owner == body.owner
        && other.want_speed == SimScalar::ZERO
        && other.off_post == SimVec2::ZERO
        && shorter_than(other.position - post, (other.radius + body.radius) * TAKEN)
}

/// Whether `mover`, a friend, is about to come through where `body` stands or through `post`; one
/// that waits in a queue is not.
fn comes_through(mover: &SnapshotBody, body: &SnapshotBody, post: SimVec2) -> bool {
    let reach = mover.radius + body.radius + CLEAR_MARGIN;
    mover.owner == body.owner
        && mover.want_speed > SimScalar::ZERO
        && !mover.queues
        && [body.position, post].iter().any(|&place| {
            let offset = place - mover.position;
            let ahead = offset.dot(mover.intent_direction);
            let aside = mover.intent_direction.cross_2d(offset).abs();
            ahead > -reach && ahead < WATCH && aside < reach
        })
}

/// The pass's retained buffers and its result (module documentation).
#[derive(Debug, Default)]
pub struct GiveWayPass {
    askers: Vec<Asker>,
    /// Per body, the sum of the steps asked of it.
    asked: Vec<SimVec2>,
    /// Per body, whether it was asked in an earlier round.
    answered: Vec<bool>,
    /// The bodies asked in the current round.
    round: Vec<u32>,
    scratch: Vec<u32>,
    steps: Vec<(u32, SimVec2)>,
}

impl GiveWayPass {
    /// Forgets the last tick's movers.
    pub fn clear(&mut self) {
        self.askers.clear();
        self.answered.clear();
        self.steps.clear();
    }

    /// Whether the body at `index` gives way in this tick, once the pass has run.
    #[must_use]
    pub fn gave(&self, index: usize) -> bool {
        self.answered.get(index).copied().unwrap_or(false)
    }

    /// Adds a moving unit of this tick, in the caller's fixed order.
    pub fn push_mover(&mut self, mover: Asker) {
        self.askers.push(mover);
    }

    /// Runs the pass over `bodies` (`grid` holds their positions, by index) and returns the step
    /// of every friend that gives way, as (index in `bodies`, world units per tick).
    ///
    /// # Errors
    /// A [`CleanroomMathError`] for offsets beyond the map's range.
    // PERFORMANCE RATIONALE:
    // Why: The pass runs every tick, with hundreds of movers in a large battle.
    // What: Movers look for idle friends, not idle friends for movers, and nothing is looked up
    // when no friend could give way; every buffer is retained.
    // Trade-off: The buffers keep their high-water capacity for the world's lifetime.
    pub fn run(
        &mut self,
        bodies: &[SnapshotBody],
        grid: &NeighbourGrid,
        params: GiveWayParams,
    ) -> Result<&[(u32, SimVec2)], CleanroomMathError> {
        let willing = bodies.iter().filter(|body| body.gives_way);
        let Some(largest) = willing.map(|body| body.radius).max() else {
            return Ok(&self.steps);
        };
        self.asked.clear();
        self.asked.resize(bodies.len(), SimVec2::ZERO);
        self.answered.clear();
        self.answered.resize(bodies.len(), false);
        let mut from = 0;
        for _ in 0..params.chain {
            let until = self.askers.len();
            if from == until {
                break;
            }
            self.ask(from..until, bodies, grid, (largest, params.side))?;
            from = until;
            self.answer(bodies)?;
        }
        Ok(&self.steps)
    }

    /// Lets the askers in `range` ask every friend within reach that no earlier round asked.
    fn ask(
        &mut self,
        range: std::ops::Range<usize>,
        bodies: &[SnapshotBody],
        grid: &NeighbourGrid,
        (largest, side): (SimScalar, SimScalar),
    ) -> Result<(), CleanroomMathError> {
        self.round.clear();
        for asker in &self.askers[range] {
            let touch = asker.radius + largest + CLEAR_MARGIN + length(asker.velocity);
            let reach = if asker.hands_on {
                touch
            } else {
                touch + NOTICE
            };
            grid.query(asker.position, reach, &mut self.scratch);
            for &index in &self.scratch {
                let Some(body) = bodies.get(index as usize) else {
                    continue;
                };
                if self.answered[index as usize] || !may_be_asked(asker, body) {
                    continue;
                }
                if let Some(step) = asked_step(asker, body, side)? {
                    self.asked[index as usize] += step;
                    self.round.push(index);
                }
            }
        }
        self.round.sort_unstable();
        self.round.dedup();
        Ok(())
    }

    /// Turns the steps asked in this round into steps taken, and their takers into askers.
    fn answer(&mut self, bodies: &[SnapshotBody]) -> Result<(), CleanroomMathError> {
        for &index in &self.round {
            let Some(body) = bodies.get(index as usize) else {
                continue;
            };
            self.answered[index as usize] = true;
            let asked = self.asked[index as usize];
            let velocity = if length(asked) > body.max_speed {
                scale(normalize_or_fallback(asked, body.id.0), body.max_speed)?
            } else {
                asked
            };
            self.steps.push((index, velocity));
            self.askers.push(Asker {
                owner: body.owner,
                class: body.class,
                position: body.position,
                radius: body.radius,
                velocity,
                group: 0,
                stops_in: None,
                walks_up_to: None,
                hands_on: true,
            });
        }
        Ok(())
    }
}

/// Whether `asker` may ask `body` for room: a friend it can touch that is free to give way, and
/// not a member of its own group that has arrived where both were sent.
fn may_be_asked(asker: &Asker, body: &SnapshotBody) -> bool {
    body.gives_way
        && body.owner == asker.owner
        && body.class.touches(asker.class)
        && asker.walks_up_to != Some(body.position)
        && !rests_at_the_goal_of(body, asker.group)
}

/// Whether `body` has arrived with the route group `group` (0 is none): a later member stops
/// behind it instead of driving it off its place.
#[must_use]
pub fn rests_at_the_goal_of(body: &SnapshotBody, group: u32) -> bool {
    group != 0 && body.group == group && body.arrived
}

impl GiveWay {
    /// Whether the unit gives way at all this tick.
    #[must_use]
    pub const fn willing(self) -> bool {
        self.refusing == 0
    }

    /// Whether the unit squeezes past idle friends on its way back.
    #[must_use]
    pub const fn squeezes(self) -> bool {
        self.stuck >= SQUEEZE_FROM && self.stuck < STUCK_LIMIT
    }

    /// Whether it is time to walk back: it is off its post and nobody has asked it for
    /// room for a while.
    #[must_use]
    pub const fn returns(self, params: GiveWayParams) -> bool {
        self.post.is_some() && self.quiet >= params.quiet
    }

    /// The state of a unit that a friend making way pushed off `post`: it walks back too, unless its count is
    /// used up.
    #[must_use]
    pub fn nudged(self, post: SimVec2) -> Self {
        if self.stuck >= STUCK_LIMIT {
            return self;
        }
        Self {
            post: Some(post),
            quiet: 0,
            ..self
        }
    }

    /// The state after a tick on the way back that went as `way` says.
    #[must_use]
    pub fn after_way_back(self, way: WayBack) -> Self {
        let ends = way == WayBack::There || self.stuck >= STUCK_LIMIT;
        let counts = way == WayBack::Blocked || (way != WayBack::Wait && self.squeezes());
        Self {
            post: self.post.filter(|_| !ends),
            stuck: self.stuck.saturating_add(u16::from(counts)),
            ..self
        }
    }

    /// The state after a tick in which the unit gave way or did not (module documentation, 3.);
    /// `at` is where it stood at the start of the tick, world units.
    #[must_use]
    pub fn after(self, gave: bool, at: SimVec2, params: GiveWayParams) -> Self {
        let quiet = self.quiet.saturating_add(1);
        if self.refusing > 0 {
            return Self {
                given: 0,
                refusing: self.refusing - 1,
                quiet,
                ..self
            };
        }
        if !gave {
            return Self {
                given: self.given.saturating_sub(1),
                quiet,
                ..self
            };
        }
        let given = self.given.saturating_add(1);
        let post = self.post.unwrap_or(at);
        let moved = Self {
            given,
            refusing: 0,
            post: Some(post),
            quiet: 0,
            stuck: 0,
        };
        if given >= params.patience {
            return Self {
                given: 0,
                refusing: params.rest,
                ..moved
            };
        }
        moved
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::movement::cleanroom::memory::CleanroomMode;
    use sim_types::EntityId;

    type TestResult = Result<(), CleanroomMathError>;

    const SPEED: SimScalar = milli(100);
    const SIDE: SimScalar = SimScalar::HALF;
    const PARAMS: GiveWayParams = GiveWayParams {
        side: SIDE,
        chain: 3,
        patience: 3,
        rest: 2,
        quiet: 2,
    };

    /// A point `x`, `y` thousandths of a world unit from the point (10, 10).
    fn at(x: i32, y: i32) -> SimVec2 {
        let part = |v: i32| {
            let size = milli(v.unsigned_abs());
            SimScalar::from_i32(10) + if v < 0 { -size } else { size }
        };
        SimVec2::new(part(x), part(y))
    }

    /// An idle body of radius 0.5 of player `owner`.
    fn idle(id: u32, owner: u8, position: SimVec2) -> SnapshotBody {
        SnapshotBody {
            id: EntityId(id),
            owner: PlayerId(owner),
            class: CollisionClass::GROUND,
            position,
            velocity: SimVec2::ZERO,
            radius: SimScalar::HALF,
            push_priority: 10,
            immovable: false,
            mode: CleanroomMode::Idle,
            intent_direction: SimVec2::ZERO,
            want_speed: SimScalar::ZERO,
            max_speed: SPEED,
            mobile: true,
            holding: false,
            blocked: 0,
            trapped: false,
            trap_ticks_left: 0,
            group: 0,
            sent_to: None,
            arrived: false,
            gives_way: true,
            off_post: SimVec2::ZERO,
            makes_way: false,
            held_up: false,
            hurries: true,
            last_step: SimVec2::ZERO,
            queues: false,
        }
    }

    /// A mover of player 0 and route group 7 at (10, 10) that walks east.
    fn mover() -> Asker {
        Asker {
            owner: PlayerId(0),
            class: CollisionClass::GROUND,
            position: at(0, 0),
            radius: SimScalar::HALF,
            velocity: SimVec2::new(SPEED, SimScalar::ZERO),
            group: 7,
            stops_in: None,
            walks_up_to: None,
            hands_on: false,
        }
    }

    fn steps(bodies: &[SnapshotBody]) -> Result<Vec<(u32, SimVec2)>, CleanroomMathError> {
        let mut grid = NeighbourGrid::default();
        grid.rebuild(bodies.iter().map(|b| b.position));
        let mut pass = GiveWayPass::default();
        pass.push_mover(mover());
        Ok(pass.run(bodies, &grid, PARAMS)?.to_vec())
    }

    #[test]
    fn a_friend_in_the_way_steps_sideways_to_the_side_it_stands_on() -> TestResult {
        for (y, left) in [(200, true), (-200, false)] {
            let at_first = idle(2, 0, at(980, y));
            let later = SnapshotBody {
                hurries: false,
                ..at_first
            };
            let ahead = asked_step(&mover(), &at_first, SIDE)?.unwrap_or(SimVec2::ZERO);
            assert!(ahead.x > SimScalar::ZERO && ahead.x <= SPEED, "{ahead:?}");
            let step = asked_step(&mover(), &later, SIDE)?.unwrap_or(SimVec2::ZERO);
            assert_eq!(step.x, SimScalar::ZERO, "not ahead: {step:?}");
            assert_eq!(step.y, ahead.y);
            assert_eq!(step.y.abs(), milli(50), "{step:?}");
            assert_eq!(step.y > SimScalar::ZERO, left, "{step:?}");
        }
        Ok(())
    }

    #[test]
    fn a_friend_is_asked_in_time_to_be_clear_and_goes_no_farther_than_that() -> TestResult {
        // 0.32 short of clear at half the mover's speed: asked when the gap is 0.64 and a step.
        let asked = |x| asked_step(&mover(), &idle(2, 0, at(x, 700)), SIDE);
        assert_eq!(asked(1600)?, None);
        assert!(asked(1400)?.is_some());
        let nearly = asked_step(&mover(), &idle(2, 0, at(200, 1010)), SIDE)?;
        let step = nearly.unwrap_or(SimVec2::ZERO).y;
        assert!(step > SimScalar::ZERO && step <= milli(11), "{step:?}");
        Ok(())
    }

    #[test]
    fn a_friend_the_mover_stops_short_of_is_not_asked() -> TestResult {
        // Two bodies of radius 0.5 touch 1.0 apart: the friend stands 1.3 ahead.
        let friend = idle(2, 0, at(1300, 0));
        let stops_in = |left: u32| Asker {
            stops_in: Some(milli(left)),
            ..mover()
        };
        assert!(asked_step(&mover(), &friend, SIDE)?.is_some());
        // The mover's place is beside the friend, or short of it: the friend stays.
        assert_eq!(asked_step(&stops_in(300), &friend, SIDE)?, None);
        assert_eq!(asked_step(&stops_in(100), &friend, SIDE)?, None);
        // Its place is where the friend stands: the friend makes way.
        assert!(asked_step(&stops_in(310), &friend, SIDE)?.is_some());
        Ok(())
    }

    #[test]
    fn a_friend_off_its_post_goes_on_to_the_same_side() -> TestResult {
        let body = SnapshotBody {
            off_post: at(0, 300) - at(0, 0),
            hurries: false,
            ..idle(2, 0, at(980, -100))
        };
        let step = asked_step(&mover(), &body, SIDE)?.unwrap_or(SimVec2::ZERO);
        assert_eq!(step, SimVec2::new(SimScalar::ZERO, milli(50)));
        Ok(())
    }

    #[test]
    fn a_friend_that_has_begun_to_make_way_goes_on_and_is_not_sent_back() -> TestResult {
        // South, though it stands north of the mover's run, and from beyond the first notice.
        let south = SimVec2::new(SimScalar::ZERO, -milli(50));
        let begun = SnapshotBody {
            last_step: south,
            makes_way: true,
            hurries: false,
            ..idle(2, 0, at(1700, 700))
        };
        let fresh = SnapshotBody {
            makes_way: false,
            ..begun
        };
        assert_eq!(asked_step(&mover(), &fresh, SIDE)?, None);
        assert_eq!(asked_step(&mover(), &begun, SIDE)?, Some(south));
        // A friend north of it that steps south hands the step on, one that steps north does not.
        for (y, handed) in [(1010, true), (-1010, false)] {
            let friend = Asker {
                position: at(1700, 700 + y),
                velocity: if handed { south } else { -south },
                hands_on: true,
                ..mover()
            };
            let step = asked_step(&friend, &begun, SIDE)?;
            assert_eq!(step.is_some(), handed, "{y}: {step:?}");
        }
        Ok(())
    }

    #[test]
    fn a_friend_straight_ahead_takes_the_side_its_id_decides() -> TestResult {
        for (id, left) in [(2, true), (3, false)] {
            let step = asked_step(&mover(), &idle(id, 0, at(1000, 0)), SIDE)?;
            let step = step.unwrap_or(SimVec2::ZERO);
            assert_eq!(step.y > SimScalar::ZERO, left, "{id}: {step:?}");
        }
        Ok(())
    }

    #[test]
    fn a_friend_beside_behind_or_out_of_reach_is_asked_nothing() -> TestResult {
        for position in [at(0, 1000), at(-1000, 0), at(3300, 0), at(500, -1030)] {
            let step = asked_step(&mover(), &idle(2, 0, position), SIDE)?;
            assert_eq!(step, None, "{position:?}");
        }
        let still = Asker {
            velocity: SimVec2::ZERO,
            ..mover()
        };
        assert_eq!(asked_step(&still, &idle(2, 0, at(1000, 0)), SIDE)?, None);
        Ok(())
    }

    #[test]
    fn only_a_willing_friend_that_has_not_arrived_with_the_group_gives_way() -> TestResult {
        let free = idle(2, 0, at(1000, 0));
        assert_eq!(steps(&[free])?.len(), 1);
        let enemy = idle(2, 1, at(1000, 0));
        let busy = SnapshotBody {
            gives_way: false,
            queues: false,
            ..free
        };
        let flying = SnapshotBody {
            class: CollisionClass::AIR,
            ..free
        };
        let comrade = SnapshotBody {
            group: 7,
            arrived: true,
            ..free
        };
        for body in [enemy, busy, flying, comrade] {
            assert_eq!(steps(&[body])?, vec![], "{body:?}");
        }
        Ok(())
    }

    #[test]
    fn a_packed_row_hands_the_step_on_as_deep_as_the_chain() -> TestResult {
        // Across the mover's way, the first one in it.
        let row: Vec<SnapshotBody> = (0..6)
            .map(|k| {
                idle(
                    2 * k + 2,
                    0,
                    at(980, 100 + 1000 * i32::try_from(k).unwrap_or(0)),
                )
            })
            .collect();
        let taken = steps(&row)?;
        let who: Vec<u32> = taken.iter().map(|&(index, _)| index).collect();
        assert_eq!(who, vec![0, 1, 2]);
        for (index, step) in taken {
            assert!(step != SimVec2::ZERO, "{index}: {step:?}");
            assert!(length(step) <= SPEED + milli(1), "{index}: {step:?}");
        }
        Ok(())
    }

    #[test]
    fn a_unit_gives_way_for_its_patience_then_refuses_and_is_willing_again() {
        let post = at(0, 0);
        let mut state = GiveWay::default();
        for _ in 0..PARAMS.patience {
            assert!(state.willing());
            state = state.after(true, post, PARAMS);
        }
        for _ in 0..PARAMS.rest {
            assert!(!state.willing());
            state = state.after(false, post, PARAMS);
        }
        assert!(state.willing() && state.returns(PARAMS));
        assert_eq!(state.post, Some(post));
        // Ticks at rest count against the ticks given, and the way back waits for some.
        let one = state.after(true, at(100, 0), PARAMS);
        assert!(!one.returns(PARAMS) && one.post == Some(post));
        let two = one.after(false, post, PARAMS);
        assert!(!two.returns(PARAMS) && two.given == 0);
        assert!(two.after(false, post, PARAMS).returns(PARAMS));
    }

    /// How a body at (10, 10) with its post 0.5 east of it gets on among `others`.
    fn back(others: &[SnapshotBody], stuck: u16) -> Result<WayBack, CleanroomMathError> {
        let mut bodies = vec![idle(1, 0, at(0, 0))];
        bodies.extend_from_slice(others);
        let mut grid = NeighbourGrid::default();
        grid.rebuild(bodies.iter().map(|b| b.position));
        let state = GiveWay {
            post: Some(at(500, 0)),
            stuck,
            ..GiveWay::default()
        };
        way_back((0, state), &bodies, &grid, &mut Vec::new())
    }

    #[test]
    fn the_way_back_leads_to_the_post_and_waits_for_a_friend_coming_through() -> TestResult {
        let WayBack::Step(step) = back(&[], 0)? else {
            return Err(CleanroomMathError::Overflow);
        };
        assert!(step.x > milli(99) && step.y == SimScalar::ZERO, "{step:?}");
        let coming = SnapshotBody {
            want_speed: SPEED,
            intent_direction: SimVec2::new(SimScalar::ZERO, SimScalar::ONE),
            gives_way: false,
            ..idle(2, 0, at(600, -3000))
        };
        assert_eq!(back(&[coming], 0)?, WayBack::Wait);
        let gone = SnapshotBody {
            position: at(600, 3000),
            ..coming
        };
        assert!(matches!(back(&[gone], 0)?, WayBack::Step(_)));
        Ok(())
    }

    /// Two friends at home that leave too narrow a gap before the post 0.5 east of (10, 10), and
    /// do not stand on it.
    fn gate() -> [SnapshotBody; 2] {
        [idle(2, 0, at(600, 810)), idle(3, 0, at(600, -810))]
    }

    #[test]
    fn the_way_back_past_a_body_keeps_its_direction() -> TestResult {
        // One body in the straight way, a little to its right, 3 world units to go.
        let obstacle = idle(2, 0, at(1500, -100));
        let post = at(3000, 0);
        let mut place = at(0, 0);
        let mut last: Option<SimVec2> = None;
        for _ in 0..60 {
            let bodies = [idle(1, 0, place), obstacle];
            let mut grid = NeighbourGrid::default();
            grid.rebuild(bodies.iter().map(|b| b.position));
            let state = GiveWay {
                post: Some(post),
                ..GiveWay::default()
            };
            match way_back((0, state), &bodies, &grid, &mut Vec::new())? {
                WayBack::Step(step) => {
                    if let Some(last) = last.filter(|_| length(post - place) > SPEED) {
                        let cosine = step.dot(last) / (length(step) * length(last));
                        assert!(cosine > milli(960), "{place:?}: {last:?} to {step:?}");
                    }
                    last = Some(step);
                    place += step;
                }
                end => {
                    assert_eq!(end, WayBack::There, "{place:?}");
                    break;
                }
            }
        }
        assert!(length(post - place) <= AT_POST, "it stands at {place:?}");
        Ok(())
    }

    #[test]
    fn a_friend_leaves_its_post_to_one_that_was_sent_there() -> TestResult {
        assert_eq!(back(&gate(), 0)?, WayBack::Blocked);
        assert_eq!(back(&[idle(2, 0, at(900, 0))], 0)?, WayBack::There);
        Ok(())
    }

    #[test]
    fn the_way_back_squeezes_past_friends_off_their_posts_only() -> TestResult {
        let displaced = gate().map(|friend| SnapshotBody {
            off_post: at(100, 0) - at(0, 0),
            ..friend
        });
        assert_eq!(back(&displaced, 0)?, WayBack::Blocked);
        let squeezed = back(&displaced, SQUEEZE_FROM)?;
        assert!(matches!(squeezed, WayBack::Step(_)), "{squeezed:?}");
        assert_eq!(back(&displaced, STUCK_LIMIT)?, WayBack::Blocked);
        assert_eq!(back(&gate(), SQUEEZE_FROM)?, WayBack::Blocked);
        let enemies = displaced.map(|friend| SnapshotBody {
            owner: PlayerId(1),
            ..friend
        });
        assert_eq!(back(&enemies, SQUEEZE_FROM)?, WayBack::Blocked);
        Ok(())
    }

    #[test]
    fn of_two_friends_the_one_with_the_inner_post_goes_back_first() -> TestResult {
        // Its way leads from the west over this one's post, 0.5 east, to its own 2 east.
        let farther = SnapshotBody {
            off_post: at(-1000, 0) - at(2000, 0),
            ..idle(2, 0, at(-1000, 0))
        };
        assert_eq!(back(&[farther], 0)?, WayBack::Wait);
        let nearer = SnapshotBody {
            off_post: at(-1000, 0) - at(-600, 0),
            ..farther
        };
        let held_up = SnapshotBody {
            held_up: true,
            ..farther
        };
        for other in [nearer, held_up] {
            let way = back(&[other], 0)?;
            assert!(matches!(way, WayBack::Step(_)), "{way:?}");
        }
        Ok(())
    }

    #[test]
    fn a_step_along_a_wall_that_leads_past_the_post_is_no_progress() {
        let way = at(1, 2000) - at(0, 0);
        assert!(brings_nearer(at(0, 100) - at(0, 0), way));
        assert!(!brings_nearer(at(100, 0) - at(0, 0), way));
        // The last step of all may be as short as what is left.
        let last = at(1, 0) - at(0, 0);
        assert!(brings_nearer(last, last));
    }

    #[test]
    fn a_way_back_that_is_blocked_ends_and_is_not_taken_up_again() {
        let post = at(0, 0);
        let mut state = GiveWay::default().nudged(post);
        for _ in 0..=STUCK_LIMIT {
            assert_eq!(state.post, Some(post));
            state = state.after_way_back(WayBack::Blocked);
        }
        assert_eq!(state.post, None);
        assert_eq!(state.nudged(post).post, None, "its count is used up");
        let asked = state.after(true, post, PARAMS);
        assert_eq!((asked.post, asked.stuck), (Some(post), 0), "a new start");
    }
}
