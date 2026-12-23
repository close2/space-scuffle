//! Layer 3, steer: the velocity a moving unit asks for, from blocked-direction arcs and the
//! side-commitment rule (plan `2026-12-20-cleanroom-movement` WP-C5; design CR-§3.3; prototype
//! `sim.js` `steer()`).
//!
//! # Responsibility
//! [`steer`] turns one unit's route answer (direction, remaining distance) and want-speed into a
//! velocity, reading only the previous tick's snapshot of its neighbours and its own memory:
//! 1. **Classify** each neighbour by *state* (CR-§3.3's table): an enemy, a friend on Hold
//!    Position or an anchored friend is **hard** (walk round, never push); a waiting
//!    friend is **soft and pushable**, and so is an idle one that does not step aside; one that
//!    does ([`super::give_way`]) is no obstacle; a friend moving the same way (intent directions within
//!    60°), not 15 % slower and not stalled, is **followed** (speed matching, never below
//!    [`FOLLOW_CREEP_PERMILLE`] of the unit's speed); a friend moving across or head-on is soft,
//!    head-on adding a keep-right bias. A moving friend of another group whose way crosses the
//!    unit's is no obstacle but passed behind or in front ([`super::crossing`]), unless the unit
//!    is stalled. A holder is skipped: the route grid already avoids it.
//! 2. **Truncated test**: a body the straight run to the goal does not reach is no obstacle.
//! 3. **Walk round if cheap**: the union of blocked arcs connected to the desired direction
//!    ([`merge_connected_to_zero`]), widened by [`ARC_WIDEN`], is passed on its nearer side if
//!    the side's two probe points are clear of walls; pushable bodies alone are walked round only
//!    within [`SHOULDER_DETOUR`], else shouldered through. **Hard bodies only** next; **boxed in**
//!    by hard bodies: go up to an enemy, or stop behind a friend.
//! 4. **Commitment**: a chosen side is kept ([`SOFT_COMMIT_TICKS`] after the block clears); round
//!    hard bodies the Bug rule holds it until the unit is nearer its goal than where the block
//!    began. A return to that point, two side changes or [`BOXED_TRAP_TICKS`] boxed in trap the
//!    unit: it waits a back-off that doubles each time, with a per-id offset.
//!
//! # How it fits
//! The tick entry calls [`steer`] once per moving unit in id order, after the intent and route
//! layers; contact (layer 4) and the clamp (layer 5) then act on the integrated positions. The
//! module is **pure**: it reads the [`SnapshotBody`] neighbours its caller found, the unit's
//! [`CleanroomMemory`] and the true walls' [`WallDistanceField`] (the side probes), never the
//! world.
//!
//! # Units
//! World units and world units per tick; angles as [`PseudoAngle`]s in the desired direction's
//! frame (no trigonometry); the prototype's radian constants are converted once, below.
//!
//! # Invariants
//! - Integer only; every rounding goes through `fixed`. The result does not depend on the order
//!   of `neighbours` except through the first trapped group member whose wait is adopted (the
//!   caller passes neighbours in its fixed scan order).
//! - A unit never moves faster than its want-speed.

use sim_map::fields::WallDistanceField;
use sim_types::{CollisionClass, EntityId, PlayerId, SimScalar, SimVec2};

use super::arcs::{
    merge_connected_to_zero, push_blocked_arc, truncated_hit, BlockedArc, Frame, MergedArc,
    PseudoAngle,
};
use super::crossing::{shifted, way_behind, CrossingParams};
use super::engagement::EngagementField;
use super::fixed::{length, milli, mul_toward_zero, rotate, scale, CleanroomMathError};
use super::give_way::rests_at_the_goal_of;
use super::memory::{CleanroomMemory, CleanroomMode, CommitSide, Episode, YieldWait};
use super::snapshot::SnapshotBody;

/// A queued unit walks up to the body in its way until this little is left, world units.
const QUEUE_TOUCH: SimScalar = milli(5);

/// A queued unit that stands goes on once this much room is before it, world units: small enough
/// that a queue moves up as soon as its head does.
const QUEUE_STEP: SimScalar = milli(100);

/// Extra clearance when walking round a unit (prototype `margin` 0.06).
pub const WALK_AROUND_MARGIN: SimScalar = milli(60);

/// Stall ticks (`CleanroomMemory::blocked`) after which two moving friends shouldering each
/// other are a standoff and the one without precedence yields (plan
/// `2026-12-20-cleanroom-movement` Amendment 17, B-414): one second, the stall count after
/// which the travel layer already treats a unit as stuck at its goal (`tick::travel`).
pub const YIELD_STALL_TICKS: u16 = 25;

/// The longest a yield lasts, ticks (plan Amendment 23 (b) 4, B-425): twice the stall that
/// begins one. A yield that reaches it ends and the unit's stall count restarts from zero, so
/// it must stall a full [`YIELD_STALL_TICKS`] again before it can yield again.
pub const YIELD_MAX_TICKS: u16 = 2 * YIELD_STALL_TICKS;

/// How far apart, beyond touching (radius sum), a friend still holds a yielding unit
/// back, world units: the margin a walk-round keeps ([`WALK_AROUND_MARGIN`]) and the clamp's
/// slack, so a friend sliding past at touching distance keeps the yield.
pub const YIELD_CONTACT_MARGIN: SimScalar = milli(100);

/// Arcs closer than 0.02 rad are one obstacle (prototype `mergeTol`, Amendment 6 (e)), as the
/// pseudo-angle `p(0.02)`.
pub const ARC_MERGE_TOLERANCE: PseudoAngle = PseudoAngle::from_raw(84_226_055);

/// The chosen edge lies 0.03 rad outside its arc (prototype `arcWiden`): cosine and sine of
/// 0.03 rad, Q32.32.
pub const ARC_WIDEN: (i64, i64) = (4_293_034_706, 128_829_692);

/// The largest detour accepted to walk round pushable friends before shouldering through
/// (prototype `softMax` 1.2 rad), as the pseudo-angle `p(1.2)`.
pub const SHOULDER_DETOUR: PseudoAngle = PseudoAngle::from_raw(3_092_619_873);

/// [`SHOULDER_DETOUR`] while a side is already committed (prototype `softMax + 0.3`, 1.5 rad).
pub const SHOULDER_DETOUR_COMMITTED: PseudoAngle = PseudoAngle::from_raw(4_010_559_120);

/// The widest detour any side may take (prototype 3.0 rad), as `p(3.0)`.
pub const WIDEST_DETOUR: PseudoAngle = PseudoAngle::from_raw(8_054_085_314);

/// `p(π − 0.03)`: an arc end beyond it widens past straight behind.
const WIDEN_WRAP: PseudoAngle = PseudoAngle::from_raw(8_464_802_009);

/// The keep-right bias of a head-on block (prototype: the right side's detour counts 1.0 rad
/// less): cosine and sine of 1.0 rad, Q32.32.
pub const KEEP_RIGHT_BIAS: (i64, i64) = (2_320_580_734, 3_614_090_360);

/// `p(π − 1.0)`: a left edge beyond it plus the bias passes straight behind.
const KEEP_RIGHT_WRAP: PseudoAngle = PseudoAngle::from_raw(5_974_389_492);

/// Ticks a chosen side stays committed after the block clears (prototype `commitTtl` 12).
pub const SOFT_COMMIT_TICKS: u16 = 12;

/// Ticks boxed in by hard bodies after which a unit is trapped (prototype `boxed > 35`, 1.4 s).
pub const BOXED_TRAP_TICKS: u16 = 35;

/// The trap back-off in ticks before its doublings (prototype 50): the level rises before the
/// wait is taken, so the first wait is twice this and the longest 2^6 times it.
pub const TRAP_BASE_TICKS: u16 = 50;

/// The largest doubling of the back-off.
const TRAP_MAX_DOUBLINGS: u8 = 6;

/// Start speed-matching a same-direction friend ahead within this gap (prototype `followGap`).
pub const FOLLOW_GAP: SimScalar = milli(600);

/// A follower never slows below this fraction of its speed, in thousandths (prototype `creep`).
pub const FOLLOW_CREEP_PERMILLE: u32 = 300;

/// Speed a follower may add per world unit of gap, per tick (prototype 6 per second).
const FOLLOW_CLOSE_RATE: SimScalar = milli(240);

/// A hard body is tested this much smaller than it is, world units: a unit that touches one is not
/// blocked by it.
const HARD_TEST_SLACK: SimScalar = milli(20);

/// Neighbours are looked for this far beyond the look-ahead and the unit's radius (prototype
/// `look + r + 1.3`).
pub const SCAN_PAD: SimScalar = milli(1300);

/// `sin(0.8 · asin(k))` for `k = i / 64`, Q32.32: the follow cone (prototype
/// `|θ| < 0.8 · asin((r + r′)/d)`), generated from the float formula and checked by a unit test.
const FOLLOW_CONE: [i64; 65] = [
    0,
    53_687_878,
    107_380_476,
    161_082_527,
    214_798_779,
    268_534_012,
    322_293_044,
    376_080_743,
    429_902_037,
    483_761_924,
    537_665_485,
    591_617_895,
    645_624_436,
    699_690_509,
    753_821_648,
    808_023_537,
    862_302_024,
    916_663_139,
    971_113_112,
    1_025_658_393,
    1_080_305_673,
    1_135_061_911,
    1_189_934_355,
    1_244_930_573,
    1_300_058_486,
    1_355_326_400,
    1_410_743_045,
    1_466_317_619,
    1_522_059_834,
    1_577_979_971,
    1_634_088_941,
    1_690_398_350,
    1_746_920_580,
    1_803_668_875,
    1_860_657_443,
    1_917_901_569,
    1_975_417_752,
    2_033_223_857,
    2_091_339_298,
    2_149_785_249,
    2_208_584_894,
    2_267_763_725,
    2_327_349_898,
    2_387_374_663,
    2_447_872_883,
    2_508_883_676,
    2_570_451_211,
    2_632_625_698,
    2_695_464_649,
    2_759_034_503,
    2_823_412_734,
    2_888_690_661,
    2_954_977_240,
    3_022_404_323,
    3_091_134_105,
    3_161_370_037,
    3_233_373_371,
    3_307_489_372,
    3_384_191_187,
    3_464_158_509,
    3_548_432_297,
    3_638_761_177,
    3_738_547_500,
    3_856_555_908,
    4_084_756_634,
];

/// Arc flag: a pushable (idle or waiting) friend.
const PUSHABLE: u8 = 1;
/// Arc flag: a body coming head-on.
const ONCOMING: u8 = 2;
/// Arc flag: a hard body.
const HARD: u8 = 4;

/// The rules the layer reads (the `cleanroom` rules section, plan §5.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SteerParams {
    /// Steering look-ahead, world units (`look_ahead_milli`).
    pub look_ahead: SimScalar,
    /// Overlap allowed between two moving friends, thousandths of the radius sum.
    pub moving_overlap_permille: u16,
    /// How friends of two groups pass where their ways cross.
    pub crossing: CrossingParams,
}

/// The order a moving unit carries out, as the arrival rules of CR-§3.3 read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TravelKind {
    /// A `Move` order.
    Move,
    /// An `AttackMove` order with no target.
    AttackMove,
    /// Pursuing an attack target.
    Pursuit,
    /// Following a unit (WP-C6): no arrival rule of a travel order; the followed unit is an
    /// ordinary body.
    Follow,
}

/// One moving unit's inputs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent inputs of one steering call, not a state machine"
)]
pub struct SteerUnit {
    /// The unit.
    pub id: EntityId,
    /// Its owner.
    pub owner: PlayerId,
    /// Its collision class: only neighbours whose class touches it are seen.
    pub class: CollisionClass,
    /// Its position at the start of the tick, world units.
    pub position: SimVec2,
    /// Its body radius against units, world units.
    pub radius: SimScalar,
    /// Its push priority (`UnitArchetype::push_priority`): the higher goes first in a standoff
    /// ([`YIELD_STALL_TICKS`]).
    pub push_priority: u8,
    /// Its terrain clearance in 1/64 world units (its radius class, D-5′).
    pub clearance: i32,
    /// Its greatest speed, world units per tick.
    pub max_speed: SimScalar,
    /// The route direction, a unit vector.
    pub direction: SimVec2,
    /// The speed it wants, world units per tick (> 0).
    pub want: SimScalar,
    /// The route's remaining distance, world units.
    pub remaining: SimScalar,
    /// A queued unit never wanders round bodies: it waits its turn.
    pub no_detour: bool,
    /// It walks to a place where it will stand and wait: it goes round friends in its way or stops
    /// behind them, and never shoulders through.
    pub to_stand: bool,
    /// Its attack target, if any (passed tightly, as a hard body, unless it is the goal).
    pub target: Option<EntityId>,
    /// What it carries out.
    pub kind: TravelKind,
    /// Its own stopping point, world units.
    pub goal: SimVec2,
    /// Whether the goal is an assigned spot (not the commanded point).
    pub spot: bool,
    /// Whether the route snapped the goal into the unit's component.
    pub snapped: bool,
    /// The group's arrival radius, world units.
    pub arrival: SimScalar,
    /// Its route group, 0 for none.
    pub group: u32,
    /// The point its travel order names, world units: its whole group's, not its own spot.
    pub sent_to: Option<SimVec2>,
    /// Whether friends that were sent there before it fill the ground around that point as far out
    /// as the unit has come ([`crowd_fills`]).
    pub goal_full: bool,
    /// The route ordinal of its order (an episode of another order is dropped).
    pub ordinal: u32,
    /// Whether it walks down a melee engagement field (CR-§3.2): it ignores hard bodies (the
    /// field already routes round them), keeps no Bug episode or trap, and treats the field's
    /// stamped cells like terrain when it picks a side (prototype `fg`, `mfHard`, `mfFeas`).
    pub field_guided: bool,
}

/// What steering's side probes test against: the true walls of the unit's step class and, for
/// a field-guided unit, its engagement field's stamped cells; or open terrain for an air body
/// (plan Amendment 18, A18-2 layer 3: every probe passes, nothing is stamped).
#[derive(Debug, Clone, Copy)]
pub struct Terrain<'a> {
    /// The true walls of the unit's step class; `None` is open terrain (an air body).
    pub walls: Option<&'a WallDistanceField>,
    /// The engagement field of a field-guided unit.
    pub field: Option<&'a EngagementField>,
}

impl<'a> Terrain<'a> {
    /// Walls only.
    #[must_use]
    pub const fn walls(walls: &'a WallDistanceField) -> Self {
        Self {
            walls: Some(walls),
            field: None,
        }
    }

    /// Open terrain: no wall and no field (an air body).
    #[must_use]
    pub const fn open() -> Self {
        Self {
            walls: None,
            field: None,
        }
    }
}

/// What the layer decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SteerOutcome {
    /// Move with this velocity, world units per tick.
    Move(SimVec2),
    /// The goal area is reached (a pushable body stands on the goal, or the group already
    /// fills it): the order ends.
    Arrive,
    /// Stand and wait (trapped, adopted a comrade's trap, or queued behind a body).
    Wait,
}

/// What the neighbour scan found.
#[derive(Debug, Default)]
struct Scan {
    speed: SimScalar,
    /// The velocity change that passes behind friends whose ways cross the unit's.
    behind: SimVec2,
    hit_any: bool,
    hit_hard: bool,
    /// How far the unit can go when it is boxed in, world units: until it touches the nearest
    /// enemy in its run, or not at all behind an attacking friend.
    hard_gap: SimScalar,
    /// How far the straight run is free, world units: until the unit is
    /// [`WALK_AROUND_MARGIN`] from the nearest body in it.
    queue_gap: SimScalar,
    arrive: bool,
    adopt_trap: Option<u16>,
    /// A friend with precedence holds the unit back ([`yields_to`]): a yield to remember, or a
    /// hold of a wait the unit began for its own reason.
    yield_to: Option<Held>,
}

/// Why a waiting unit waited last tick, as [`yields_to`] reads it (Amendment 23 (b)).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LastWait {
    /// It did not wait, or its yield reached [`YIELD_MAX_TICKS`]: only a new standoff holds it.
    Free,
    /// It waited for its own reason: any touching moving friend of precedence in its run holds
    /// it (Amendment 17 (b)'s continuation, kept as a hold).
    Own,
    /// It yielded to this friend: only that friend renews the yield, while they stand off.
    Yielded(YieldWait),
}

/// What holds a unit back this tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Held {
    /// A hold of the unit's own wait; nothing is remembered.
    Hold,
    /// A yield, begun or continued, to remember.
    Yield(YieldWait),
}

/// Layer 3 for one moving unit (module documentation). `neighbours` are the snapshot bodies
/// within [`scan_radius`] of the unit, in the caller's fixed scan order; `arcs` is scratch.
///
/// # Errors
/// A [`CleanroomMathError`] of the arc kernels (offsets beyond the map's range).
pub fn steer(
    unit: &SteerUnit,
    memory: &mut CleanroomMemory,
    neighbours: &[SnapshotBody],
    terrain: Terrain<'_>,
    params: SteerParams,
    arcs: &mut Vec<BlockedArc>,
) -> Result<SteerOutcome, CleanroomMathError> {
    let last = last_wait(memory);
    if unit.field_guided {
        memory.episode = None;
        memory.trap.ticks_left = 0;
    }
    if memory
        .episode
        .is_some_and(|e| e.ordinal != unit.ordinal || e.target != unit.target)
    {
        memory.episode = None;
        memory.trap = super::memory::TrapBackoff::default();
    }
    let frame = Frame::new(unit.direction, unit.id.0);
    arcs.clear();
    let stalled = memory.blocked > YIELD_STALL_TICKS;
    let scan = scan_neighbours(unit, (last, stalled), neighbours, &frame, params, arcs)?;
    // The caller counts every unit's back-off down once at the start of the tick. The wait is
    // for what stands in the way: once nothing does, it is over.
    if memory.trap.ticks_left > 0 {
        if scan.hit_any || scan.adopt_trap.is_some() {
            return Ok(SteerOutcome::Wait);
        }
        memory.trap.ticks_left = 0;
    }
    if let Some(ticks) = scan.adopt_trap {
        memory.trap.ticks_left = ticks;
        memory.episode = None;
        return Ok(SteerOutcome::Wait);
    }
    if scan.arrive {
        return Ok(SteerOutcome::Arrive);
    }
    if let Some(held) = scan.yield_to {
        memory.yielding = match held {
            Held::Hold => None,
            Held::Yield(wait) => Some(wait),
        };
        return Ok(SteerOutcome::Wait);
    }
    if scan.hit_any && unit.no_detour {
        return Ok(match queue_speed(scan.speed, scan.queue_gap, last) {
            Some(speed) => SteerOutcome::Move(scale(frame.forward(), speed)?),
            None => SteerOutcome::Wait,
        });
    }
    let mut speed = scan.speed;
    let mut heading = frame.forward();
    let mut blocked_now = false;
    if scan.hit_any {
        match choose_side(unit, memory, terrain, arcs, scan.hit_hard)? {
            Choice::Side(side, edge, hard_union) => {
                commit_side(unit, memory, side, hard_union);
                heading = edge;
                blocked_now = true;
            }
            Choice::Boxed => {
                // It walks up to an enemy in the way, and does not stand where it first saw it.
                speed = speed.min(scan.hard_gap.max(SimScalar::ZERO));
                if speed < mul_toward_zero(unit.want, milli(250))? {
                    speed = SimScalar::ZERO;
                    box_in(unit, memory);
                }
            }
            // A place to stand and wait in is not worth pushing a waiting friend about for.
            Choice::Shoulder if unit.to_stand => {
                match queue_speed(scan.speed, scan.queue_gap, last) {
                    Some(near) => speed = near,
                    None => return Ok(SteerOutcome::Wait),
                }
            }
            Choice::Shoulder => {}
        }
    }
    if let Some(outcome) = update_episode(unit, memory, scan.hit_any) {
        return Ok(outcome);
    }
    if !blocked_now && memory.episode.is_none() && memory.side.is_some() {
        memory.side_ticks_left = memory.side_ticks_left.saturating_sub(1);
        if memory.side_ticks_left == 0 {
            memory.side = None;
        }
    }
    let way = (heading, speed);
    Ok(SteerOutcome::Move(shifted(
        way,
        unit.want,
        scan.behind,
        params.crossing,
    )?))
}

/// How far a queued unit goes on towards the body in its way, `gap` world units ahead
/// ([`WALK_AROUND_MARGIN`] left out): up to it, then it stands. Once it stands it stands until the
/// gap is worth a step ([`QUEUE_STEP`]), so the small moves of the units before it do not travel
/// down the queue; a place that opens does, by a tick a rank.
fn queue_speed(speed: SimScalar, gap: SimScalar, last: LastWait) -> Option<SimScalar> {
    let least = if last == LastWait::Free {
        QUEUE_TOUCH
    } else {
        QUEUE_STEP
    };
    (gap > least).then(|| speed.min(gap))
}

/// The radius around a unit of body radius `radius` in which [`steer`] looks for neighbours.
#[must_use]
pub fn scan_radius(radius: SimScalar, params: SteerParams) -> SimScalar {
    params.look_ahead + radius + SCAN_PAD
}

/// How a neighbour is treated (CR-§3.3's table).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Hard,
    Soft { pushable: bool },
    Follow,
}

/// Classifies `o` for `unit`; `None` when it is no obstacle at all this tick. Returns the kind,
/// the blocking radius and whether it comes head-on.
fn classify(
    unit: &SteerUnit,
    o: &SnapshotBody,
    distance: SimScalar,
) -> Option<(Kind, SimScalar, bool)> {
    // A pursuit, a cast's approach or a follow whose goal is the other body itself ends in reach
    // of it (the weapon's band, the cast's reach, the touch): there is nothing to go round, and
    // no goal another body fills.
    if unit.goal == o.position && matches!(unit.kind, TravelKind::Pursuit | TravelKind::Follow) {
        return None;
    }
    let radius = unit.radius + o.radius + WALK_AROUND_MARGIN;
    let friend = o.owner == unit.owner;
    let hard = Some(o.id) == unit.target || !friend || o.holding || o.mode == CleanroomMode::Attack;
    if hard && unit.field_guided {
        // The engagement field routes round hard bodies already (prototype `mfHard`).
        return None;
    }
    if Some(o.id) == unit.target {
        return Some((Kind::Hard, unit.radius + o.radius - milli(10), false));
    }
    if !friend || o.holding || o.mode == CleanroomMode::Attack {
        // Holders are in the route grid; steering must not second-guess the route.
        if o.holding {
            return None;
        }
        let along = o.velocity.dot(unit.direction);
        let oncoming = !friend && along < -mul_toward_zero(milli(300), length(o.velocity)).ok()?;
        return Some((Kind::Hard, radius, oncoming));
    }
    if o.mode != CleanroomMode::Move {
        return Some((Kind::Soft { pushable: true }, radius, false));
    }
    if o.queues && unit.no_detour && !goes_first(unit, o) {
        return Some((Kind::Soft { pushable: true }, radius, false));
    }
    let dot = o.intent_direction.dot(unit.direction);
    if dot > SimScalar::HALF {
        let faster = i128::from(unit.max_speed.raw()) * 100 > i128::from(o.max_speed.raw()) * 115;
        let kind = if faster || o.blocked > 12 {
            Kind::Soft { pushable: false }
        } else {
            Kind::Follow
        };
        return Some((kind, radius, false));
    }
    let oncoming = dot < -milli(300);
    if !oncoming && distance > radius + milli(800) {
        return None;
    }
    Some((Kind::Soft { pushable: false }, radius, oncoming))
}

/// The neighbour pass: follow caps, truncated tests, arrival and trap adoption, the yield and
/// the arcs. `last` is how the unit waited last tick ([`last_wait`]) and `stalled` whether its
/// stall count exceeds [`YIELD_STALL_TICKS`].
fn scan_neighbours(
    unit: &SteerUnit,
    (last, stalled): (LastWait, bool),
    neighbours: &[SnapshotBody],
    frame: &Frame,
    params: SteerParams,
    arcs: &mut Vec<BlockedArc>,
) -> Result<Scan, CleanroomMathError> {
    let mut scan = Scan {
        speed: unit.want,
        hard_gap: params.look_ahead,
        queue_gap: params.look_ahead,
        ..Scan::default()
    };
    for o in neighbours {
        if o.id == unit.id || !unit.class.touches(o.class) {
            continue;
        }
        let friend = o.owner == unit.owner;
        let offset = o.position - unit.position;
        let distance = length(offset);
        if friend && !stalled && minds_crossing(unit, o) {
            if let Some(change) = way_behind(unit, o, offset, params.crossing)? {
                scan.behind += change;
                continue;
            }
        }
        let Some((kind, radius, oncoming)) = classify(unit, o, distance) else {
            continue;
        };
        if distance - radius > params.look_ahead {
            continue;
        }
        // It steps out of the way by itself, off the unit's goal too; a queued unit still waits
        // its turn behind it.
        if friend && o.gives_way && !unit.no_detour && !rests_at_the_goal_of(o, unit.sent_to) {
            continue;
        }
        if kind == Kind::Follow {
            follow_cap(unit, o, offset, distance, params, &mut scan.speed)?;
            continue;
        }
        let pushable = matches!(kind, Kind::Soft { pushable: true });
        let hard = kind == Kind::Hard;
        let test_radius = if hard {
            unit.radius + o.radius - HARD_TEST_SLACK
        } else {
            radius
        };
        let reach = (unit.remaining - milli(20)).min(params.look_ahead);
        let run = truncated_hit(offset, frame.forward(), test_radius)?;
        let hit = run.is_some_and(|h| h < reach);
        let comrade = friend && unit.group != 0 && o.group == unit.group;
        if hit && comrade && o.trapped && distance < radius + milli(300) {
            scan.adopt_trap = Some(o.trap_ticks_left);
            return Ok(scan);
        }
        if pushable && arrives_at_pushable(unit, o, distance, radius) {
            scan.arrive = true;
        }
        if pushable && friends_fill_goal(unit, o) {
            if hit && distance < radius + milli(200) {
                scan.arrive = true;
            }
            if hit {
                continue;
            }
        }
        if hit {
            scan.hit_any = true;
            scan.hit_hard |= hard;
            if let Some(way) = truncated_hit(offset, frame.forward(), radius)? {
                scan.queue_gap = scan.queue_gap.min(way);
            }
            if let (true, Some(way)) = (hard, run) {
                // Behind a friend that attacks it stops where it is: room to go round it later.
                let gap = if friend {
                    SimScalar::ZERO
                } else {
                    way - HARD_TEST_SLACK
                };
                scan.hard_gap = scan.hard_gap.min(gap);
            }
            if matches!(kind, Kind::Soft { pushable: false }) {
                scan.yield_to = first_hold(
                    scan.yield_to,
                    yields_to(unit, (last, stalled), o, distance)?,
                    last,
                );
            }
        }
        let flags = (u8::from(pushable) * PUSHABLE)
            | (u8::from(oncoming) * ONCOMING)
            | (u8::from(hard) * HARD);
        push_blocked_arc(arcs, frame, offset, radius, o.id.0, flags)?;
    }
    Ok(scan)
}

/// Whether `unit` may go in front of or behind the friend `o` by the rule of crossing ways: both
/// move, and the unit is on its way somewhere, not after a target or in a queue.
fn minds_crossing(unit: &SteerUnit, o: &SnapshotBody) -> bool {
    o.mode == CleanroomMode::Move
        && matches!(unit.kind, TravelKind::Move | TravelKind::AttackMove)
        && !unit.no_detour
}

/// Reads and clears the yield the unit waited in last tick (Amendment 23 (b)): a yield is kept
/// only across consecutive yielding ticks, so [`steer`] stores it again only if it continues. A
/// yield that reached [`YIELD_MAX_TICKS`] ends here, and the stall count restarts from zero.
fn last_wait(memory: &mut CleanroomMemory) -> LastWait {
    let yielding = memory.yielding.take();
    if memory.mode != CleanroomMode::Wait {
        return LastWait::Free;
    }
    match yielding {
        None => LastWait::Own,
        Some(wait) if wait.waited >= YIELD_MAX_TICKS => {
            memory.blocked = 0;
            LastWait::Free
        }
        Some(wait) => LastWait::Yielded(wait),
    }
}

/// The hold kept when several neighbours hold the unit: the first in scan order, except that
/// the continued yield to the remembered friend wins over a new one (Amendment 23 (b) 2).
fn first_hold(found: Option<Held>, next: Option<Held>, last: LastWait) -> Option<Held> {
    let continued = |held: Option<Held>| match (held, last) {
        (Some(Held::Yield(wait)), LastWait::Yielded(was)) => wait.friend == was.friend,
        _ => false,
    };
    if found.is_none() || (continued(next) && !continued(found)) {
        next
    } else {
        found
    }
}

/// Whether the moving friend `o` that blocks `unit`'s straight run holds it back (Amendment 17,
/// B-414; Amendments 22 and 23, B-425). Two moving friends that shoulder each other head-on or
/// across cancel in contact; in a gap a body fits exactly (D-5′: its corridor is a single line)
/// neither can side-step, and neither opens a Bug episode (no hard body), so neither is ever
/// trapped. The standoff is broken by precedence: the higher push priority goes first, on a
/// tie the lower entity id. Only a touching moving friend of precedence holds a unit, then:
/// - **a yield begins** when both have stalled for more than [`YIELD_STALL_TICKS`] and each
///   blocks the other's straight run ([`blocks_run_of`]; a follower behind a friend going the
///   same way does not block it, so a queue is no standoff); the unit remembers the friend;
/// - **it continues** only toward the remembered friend, while the standoff lasts (each still
///   in the other's run) and for at most [`YIELD_MAX_TICKS`]: a friend streaming past never
///   renews it, and it ends once the friend has passed;
/// - **a hold**: a unit that waited last tick for its own reason (queued, standing, latched,
///   trapped) stays waiting, remembering nothing.
///
/// A waiting unit is a pushable body, so the friend shoulders it aside and goes through first;
/// the yielder follows once the friend no longer holds it.
fn yields_to(
    unit: &SteerUnit,
    (last, stalled): (LastWait, bool),
    o: &SnapshotBody,
    distance: SimScalar,
) -> Result<Option<Held>, CleanroomMathError> {
    let moving_friend = o.owner == unit.owner && o.mode == CleanroomMode::Move;
    let touching = distance < unit.radius + o.radius + YIELD_CONTACT_MARGIN;
    let precedes = (o.push_priority, std::cmp::Reverse(o.id.0))
        > (unit.push_priority, std::cmp::Reverse(unit.id.0));
    if !(moving_friend && touching && precedes) {
        return Ok(None);
    }
    let waited = match last {
        LastWait::Own => return Ok(Some(Held::Hold)),
        LastWait::Yielded(wait) if wait.friend == o.id => wait.waited.saturating_add(1),
        LastWait::Yielded(_) | LastWait::Free => {
            if !(stalled && o.blocked > YIELD_STALL_TICKS) {
                return Ok(None);
            }
            1
        }
    };
    Ok(blocks_run_of(unit, o)?.then_some(Held::Yield(YieldWait {
        friend: o.id,
        waited,
    })))
}

/// Whether the queued `unit` goes before the queued friend `o`: of two abreast that each stand in
/// the other's way, the lower id, so they never wait for one another.
fn goes_first(unit: &SteerUnit, o: &SnapshotBody) -> bool {
    unit.id < o.id && blocks_run_of(unit, o).unwrap_or(false)
}

/// Whether `unit` lies in the straight run of the friend `o`: the truncated test of
/// [`scan_neighbours`] from `o` along its intent, at the blocking radius [`classify`] gives a
/// friend (both radii + [`WALK_AROUND_MARGIN`]). Touching friends only, so the run's reach does
/// not limit it (Amendment 22 (b)).
fn blocks_run_of(unit: &SteerUnit, o: &SnapshotBody) -> Result<bool, CleanroomMathError> {
    let back = unit.position - o.position;
    let radius = unit.radius + o.radius + WALK_AROUND_MARGIN;
    Ok(truncated_hit(back, o.intent_direction, radius)?.is_some())
}

/// Speed matching behind a same-direction friend (CR-§3.3 "Follow", D-ε4).
fn follow_cap(
    unit: &SteerUnit,
    o: &SnapshotBody,
    offset: SimVec2,
    distance: SimScalar,
    params: SteerParams,
    speed: &mut SimScalar,
) -> Result<(), CleanroomMathError> {
    let radii = unit.radius + o.radius;
    let gap = distance - radii;
    if gap >= FOLLOW_GAP || offset.dot(unit.direction) <= SimScalar::ZERO {
        return Ok(());
    }
    // |θ| < 0.8·asin(radii / d) ⟺ |c × f| < d · sin(0.8·asin(radii / d)) in front of the unit.
    let k = if distance <= radii {
        64
    } else {
        let ratio = super::fixed::div_scalar_toward_zero(radii, distance)?;
        usize::try_from(super::fixed::shr_toward_zero(
            i128::from(ratio.raw()) * 64,
            32,
        ))
        .unwrap_or(0)
    };
    let cone = SimScalar::from_raw(FOLLOW_CONE.get(k.min(64)).copied().unwrap_or(0));
    let perp = offset.cross_2d(unit.direction).abs();
    if perp >= mul_toward_zero(distance, cone)? {
        return Ok(());
    }
    // A queued unit walks up to the one before it and does not press it.
    let (press, overlap) = if unit.no_detour {
        (0, 0)
    } else {
        (
            FOLLOW_CREEP_PERMILLE,
            u32::from(params.moving_overlap_permille) / 2,
        )
    };
    let creep = mul_toward_zero(unit.max_speed, milli(press))?;
    let ahead = o.velocity.dot(unit.direction).max(SimScalar::ZERO);
    let allowance = mul_toward_zero(radii, milli(overlap))?;
    let close = mul_toward_zero((gap + allowance).max(SimScalar::ZERO), FOLLOW_CLOSE_RATE)?;
    let cap = creep.max(ahead + close);
    if cap < *speed {
        *speed = cap;
    }
    Ok(())
}

/// A pushable body stands on the unit's goal and the unit touches it: the goal is reached.
fn arrives_at_pushable(
    unit: &SteerUnit,
    o: &SnapshotBody,
    distance: SimScalar,
    radius: SimScalar,
) -> bool {
    let travelling = matches!(unit.kind, TravelKind::Move | TravelKind::AttackMove);
    travelling
        && distance < radius + milli(150)
        && length(unit.goal - o.position)
            < o.radius + mul_toward_zero(unit.radius, milli(800)).unwrap_or(SimScalar::ZERO)
}

/// The goal area is already taken by the friend `o` and others that were sent there with the unit
/// or before it: it stops behind them.
fn friends_fill_goal(unit: &SteerUnit, o: &SnapshotBody) -> bool {
    let own_group = unit.group != 0 && o.group == unit.group;
    let taken = if own_group {
        (!unit.spot || unit.snapped) && unit.remaining < unit.arrival
    } else {
        unit.goal_full
    };
    taken
        && o.owner == unit.owner
        && unit.kind == TravelKind::Move
        && rests_at_the_goal_of(o, unit.sent_to)
}

/// The part of the ground a crowd covers that counts as full, in thousandths of the disc it stands
/// in: units that came one by one and were pushed by nobody stand looser than a packed block.
const CROWD_FULL_PERMILLE: u32 = 400;

/// Whether the friends of `owner` among `bodies` that arrived at `point` cover the disc round it
/// out to `position` (both world units): a unit sent there that has come this near is as near as
/// the crowd lets it.
///
/// # Errors
/// A [`CleanroomMathError`] for positions beyond the map's range.
pub fn crowd_fills<'a>(
    bodies: impl Iterator<Item = &'a SnapshotBody>,
    owner: PlayerId,
    point: SimVec2,
    position: SimVec2,
) -> Result<bool, CleanroomMathError> {
    let out = position - point;
    let mut covered = SimScalar::ZERO;
    for body in bodies {
        let inside = (body.position - point).length_sq() <= out.length_sq();
        if inside && body.owner == owner && rests_at_the_goal_of(body, Some(point)) {
            covered += body.radius * body.radius;
        }
    }
    Ok(covered >= mul_toward_zero(out.length_sq(), milli(CROWD_FULL_PERMILLE))?)
}

/// The side decision.
enum Choice {
    /// Pass on this side along this edge; whether the union holds a hard body.
    Side(CommitSide, SimVec2, bool),
    /// Boxed in by hard bodies: stop.
    Boxed,
    /// Only pushable bodies and no cheap way round: go straight, contact pushes them.
    Shoulder,
}

/// A merged arc widened by [`ARC_WIDEN`]: bounds and edges.
#[derive(Debug, Clone, Copy)]
struct Union {
    lo: PseudoAngle,
    hi: PseudoAngle,
    lo_edge: SimVec2,
    hi_edge: SimVec2,
    flags: u8,
}

/// Widens `m` by [`ARC_WIDEN`] on both sides; an end widened past straight behind is behind.
fn widen(frame: &Frame, m: MergedArc) -> Result<Union, CleanroomMathError> {
    let (c, s) = ARC_WIDEN;
    let lo_edge = rotate(m.lo_edge, c, -s)?;
    let hi_edge = rotate(m.hi_edge, c, s)?;
    let lo = if m.lo <= -WIDEN_WRAP {
        PseudoAngle::BEHIND_FROM_RIGHT
    } else {
        frame.pseudo_angle(lo_edge)?
    };
    let hi = if m.hi >= WIDEN_WRAP {
        PseudoAngle::BEHIND
    } else {
        frame.pseudo_angle(hi_edge)?
    };
    Ok(Union {
        lo,
        hi,
        lo_edge,
        hi_edge,
        flags: m.flags,
    })
}

/// Chooses the side to pass the blocking union on (CR-§3.3 steps 2–4).
fn choose_side(
    unit: &SteerUnit,
    memory: &CleanroomMemory,
    walls: Terrain<'_>,
    arcs: &mut [BlockedArc],
    hit_hard: bool,
) -> Result<Choice, CleanroomMathError> {
    let frame = Frame::new(unit.direction, unit.id.0);
    let all = merge_connected_to_zero(arcs, ARC_MERGE_TOLERANCE, 0)
        .map(|m| widen(&frame, m))
        .transpose()?;
    let hard = if hit_hard {
        merge_connected_to_zero(arcs, ARC_MERGE_TOLERANCE, HARD)
            .map(|m| widen(&frame, m))
            .transpose()?
    } else {
        None
    };
    if let Some(union) = all {
        let limit = if union.flags & HARD != 0 && union.flags & PUSHABLE == 0 {
            WIDEST_DETOUR
        } else if memory.side.is_some() {
            SHOULDER_DETOUR_COMMITTED
        } else {
            SHOULDER_DETOUR
        };
        if let Some(side) = pick(unit, memory, walls, &frame, &union, limit)? {
            return Ok(Choice::Side(
                side,
                edge_of(&union, side),
                union.flags & HARD != 0,
            ));
        }
    }
    if let Some(union) = hard {
        if let Some(side) = pick(unit, memory, walls, &frame, &union, WIDEST_DETOUR)? {
            return Ok(Choice::Side(side, edge_of(&union, side), true));
        }
        return Ok(Choice::Boxed);
    }
    Ok(Choice::Shoulder)
}

/// The edge of `union` on `side`.
fn edge_of(union: &Union, side: CommitSide) -> SimVec2 {
    match side {
        CommitSide::Left => union.hi_edge,
        CommitSide::Right => union.lo_edge,
    }
}

/// Picks a side of `union`, honouring the committed side (prototype `pick`); `None` when no
/// side is usable.
fn pick(
    unit: &SteerUnit,
    memory: &CleanroomMemory,
    walls: Terrain<'_>,
    frame: &Frame,
    union: &Union,
    limit: PseudoAngle,
) -> Result<Option<CommitSide>, CleanroomMathError> {
    let wall_left = feasible(unit, walls, union.hi, union.hi_edge)?;
    let wall_right = feasible(unit, walls, -union.lo, union.lo_edge)?;
    let fits_left = wall_left && union.hi <= limit;
    let fits_right = wall_right && -union.lo <= limit;
    let side = match memory.side {
        Some(CommitSide::Left) if !fits_left => {
            (!wall_left && fits_right).then_some(CommitSide::Right)
        }
        Some(CommitSide::Right) if !fits_right => {
            (!wall_right && fits_left).then_some(CommitSide::Left)
        }
        other => other,
    };
    if memory.side.is_some() {
        return Ok(side);
    }
    if !(fits_left || fits_right) {
        return Ok(None);
    }
    if fits_left && fits_right {
        let left_nearer = if union.flags & ONCOMING != 0 {
            biased_left_nearer(frame, union)?
        } else {
            union.hi < -union.lo
        };
        return Ok(Some(if left_nearer {
            CommitSide::Left
        } else {
            CommitSide::Right
        }));
    }
    Ok(Some(if fits_left {
        CommitSide::Left
    } else {
        CommitSide::Right
    }))
}

/// Keep right: the left side wins only when it is nearer by more than the bias, `θ_left + 1 rad
/// < θ_right`.
fn biased_left_nearer(frame: &Frame, union: &Union) -> Result<bool, CleanroomMathError> {
    if union.hi >= KEEP_RIGHT_WRAP {
        return Ok(false);
    }
    let (c, s) = KEEP_RIGHT_BIAS;
    let biased = frame.pseudo_angle(rotate(union.hi_edge, c, s)?)?;
    Ok(biased < -union.lo)
}

/// Whether the side along `edge` (detour `detour` from the desired direction) is open: not
/// wider than [`WIDEST_DETOUR`] and both probe points, 0.5 and 1.1 world units out, clear of
/// walls by the unit's clearance less 2/64 (prototype `ur − 0.03`).
fn feasible(
    unit: &SteerUnit,
    terrain: Terrain<'_>,
    detour: PseudoAngle,
    edge: SimVec2,
) -> Result<bool, CleanroomMathError> {
    if detour > WIDEST_DETOUR {
        return Ok(false);
    }
    let need = unit.clearance - 2;
    let near = unit.position + scale(edge, milli(500))?;
    let far = unit.position + scale(edge, milli(1100))?;
    if let Some(field) = terrain.field.filter(|_| unit.field_guided) {
        if field.occupied(near) || field.occupied(far) {
            return Ok(false);
        }
    }
    let Some(walls) = terrain.walls else {
        return Ok(true);
    };
    Ok(walls.sample(near) >= need && walls.sample(far) >= need)
}

/// Records the chosen side: a change counts against the episode; a union with a hard body
/// opens a Bug episode.
fn commit_side(unit: &SteerUnit, memory: &mut CleanroomMemory, side: CommitSide, hard: bool) {
    if memory.side.is_some_and(|s| s != side) {
        if let Some(episode) = memory.episode.as_mut() {
            episode.flips = episode.flips.saturating_add(1);
        }
    }
    memory.side = Some(side);
    memory.side_ticks_left = SOFT_COMMIT_TICKS;
    if hard && memory.episode.is_none() {
        memory.episode = Some(new_episode(unit, 0));
    }
    if let Some(episode) = memory.episode.as_mut() {
        episode.boxed_ticks = 0;
    }
}

/// Boxed in by hard bodies: the episode's boxed clock runs.
fn box_in(unit: &SteerUnit, memory: &mut CleanroomMemory) {
    match memory.episode.as_mut() {
        Some(episode) => episode.boxed_ticks = episode.boxed_ticks.saturating_add(1),
        None => memory.episode = Some(new_episode(unit, 1)),
    }
}

fn new_episode(unit: &SteerUnit, boxed_ticks: u16) -> Episode {
    Episode {
        origin: unit.position,
        block_remaining: unit.remaining,
        far: false,
        flips: 0,
        boxed_ticks,
        ordinal: unit.ordinal,
        target: unit.target,
    }
}

/// The Bug rule's release and trap (CR-§3.3 "Commitment"); `Some(Wait)` when trapped.
fn update_episode(
    unit: &SteerUnit,
    memory: &mut CleanroomMemory,
    hit_any: bool,
) -> Option<SteerOutcome> {
    let episode = memory.episode.as_mut()?;
    let away = length(unit.position - episode.origin);
    if away > milli(2500) {
        episode.far = true;
    }
    if !hit_any && unit.remaining < episode.block_remaining - milli(300) {
        memory.episode = None;
        memory.trap.level = 0;
        return None;
    }
    let returned = episode.far && away < milli(600);
    if returned || episode.flips >= 2 || episode.boxed_ticks > BOXED_TRAP_TICKS {
        memory.trap.level = memory.trap.level.saturating_add(1);
        let doublings = memory.trap.level.min(TRAP_MAX_DOUBLINGS);
        let offset = u16::try_from(unit.id.0.wrapping_mul(7) % 23).unwrap_or(0);
        memory.trap.ticks_left = (TRAP_BASE_TICKS << doublings) + offset;
        memory.episode = None;
        memory.side = memory.side.map(|s| match s {
            CommitSide::Left => CommitSide::Right,
            CommitSide::Right => CommitSide::Left,
        });
        return Some(SteerOutcome::Wait);
    }
    memory.side_ticks_left = SOFT_COMMIT_TICKS;
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_map::fields::{FineLattice, WallMask};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn s(milli_units: u32) -> SimScalar {
        milli(milli_units)
    }

    fn at(x: u32, y: u32) -> SimVec2 {
        SimVec2::new(milli(x), milli(y))
    }

    fn open_walls() -> Result<WallDistanceField, Box<dyn std::error::Error>> {
        let mask = WallMask::open(FineLattice::with_points(4 * 40 + 1, 4 * 30 + 1)?);
        Ok(WallDistanceField::build(&mask))
    }

    fn params() -> SteerParams {
        SteerParams {
            look_ahead: SimScalar::from_i32(3),
            moving_overlap_permille: 120,
            crossing: CrossingParams {
                least_angle: sim_types::SimAngle::from_degrees(26),
                ahead: milli(750),
                least_ticks: SimScalar::from_i32(6),
                lean: SimScalar::ONE,
            },
        }
    }

    fn unit(position: SimVec2) -> SteerUnit {
        SteerUnit {
            id: EntityId(1),
            owner: PlayerId(0),
            class: CollisionClass::GROUND,
            position,
            radius: s(375),
            push_priority: 10,
            clearance: 24,
            max_speed: s(165),
            direction: SimVec2::X_AXIS,
            want: s(165),
            remaining: SimScalar::from_i32(20),
            no_detour: false,
            target: None,
            kind: TravelKind::Move,
            goal: position + SimVec2::from_i32(20, 0),
            spot: false,
            snapped: false,
            arrival: SimScalar::ONE,
            group: 0,
            sent_to: None,
            goal_full: false,
            ordinal: 1,
            field_guided: false,
            to_stand: false,
        }
    }

    fn body(id: u32, owner: u8, position: SimVec2, mode: CleanroomMode) -> SnapshotBody {
        SnapshotBody {
            id: EntityId(id),
            owner: PlayerId(owner),
            class: CollisionClass::GROUND,
            position,
            velocity: SimVec2::ZERO,
            radius: s(375),
            push_priority: 10,
            immovable: false,
            mode,
            intent_direction: SimVec2::ZERO,
            want_speed: SimScalar::ZERO,
            max_speed: s(165),
            mobile: true,
            holding: false,
            blocked: 0,
            trapped: false,
            trap_ticks_left: 0,
            group: 0,
            sent_to: None,
            arrived: None,
            gives_way: false,
            off_post: SimVec2::ZERO,
            makes_way: false,
            held_up: false,
            hurries: true,
            last_step: SimVec2::ZERO,
            queues: false,
        }
    }

    fn run(
        u: &SteerUnit,
        memory: &mut CleanroomMemory,
        neighbours: &[SnapshotBody],
    ) -> Result<SteerOutcome, Box<dyn std::error::Error>> {
        Ok(steer(
            u,
            memory,
            neighbours,
            Terrain::walls(&open_walls()?),
            params(),
            &mut Vec::new(),
        )?)
    }

    #[test]
    fn a_crowd_fills_the_ground_as_far_out_as_it_covers_it() -> Result<(), CleanroomMathError> {
        let point = SimVec2::from_i32(10, 10);
        let there = |id: u32, x: u32| SnapshotBody {
            arrived: Some(point),
            ..body(
                id,
                0,
                point + SimVec2::new(s(x), SimScalar::ZERO),
                CleanroomMode::Idle,
            )
        };
        let full = |bodies: &[SnapshotBody], x: u32| {
            let position = point - SimVec2::new(s(x), SimScalar::ZERO);
            crowd_fills(bodies.iter(), PlayerId(0), point, position)
        };
        let two = [there(1, 0), there(2, 750)];
        // One body of radius 0.375 fills a disc of 0.59, two one of 0.84.
        assert!(full(&two[..1], 580)? && !full(&two[..1], 600)?);
        assert!(full(&two, 830)? && !full(&two, 850)?);
        // Friends that were not sent there, and enemies that were, do not count.
        let passer = SnapshotBody {
            arrived: None,
            ..two[0]
        };
        let enemy = SnapshotBody {
            owner: PlayerId(1),
            ..two[0]
        };
        assert!(!full(&[passer, enemy], 580)?);
        Ok(())
    }

    #[test]
    fn the_follow_cone_table_matches_the_float_formula() {
        for (i, &raw) in FOLLOW_CONE.iter().enumerate() {
            #[expect(clippy::cast_precision_loss, reason = "test reference only")]
            let k = (i as f64 / 64.0).min(1.0);
            let want = (0.8 * k.asin()).sin() * 4_294_967_296.0;
            #[expect(clippy::cast_precision_loss, reason = "test reference only")]
            let got = raw as f64;
            assert!((got - want).abs() <= 1.0, "entry {i}: {got} vs {want}");
        }
    }

    #[test]
    fn a_free_path_goes_straight_at_want_speed() -> TestResult {
        let u = unit(at(9000, 15000));
        let mut memory = CleanroomMemory::default();
        assert_eq!(
            run(&u, &mut memory, &[])?,
            SteerOutcome::Move(scale(SimVec2::X_AXIS, u.want)?)
        );
        Ok(())
    }

    #[test]
    fn an_enemy_ahead_is_walked_round_and_opens_a_bug_episode() -> TestResult {
        let u = unit(at(9000, 15000));
        let enemy = body(2, 1, at(11000, 15000), CleanroomMode::Idle);
        let mut memory = CleanroomMemory::default();
        let SteerOutcome::Move(v) = run(&u, &mut memory, &[enemy])? else {
            return Err("expected a velocity".into());
        };
        assert!(v.y != SimScalar::ZERO, "the unit turns aside: {v:?}");
        assert!(memory.side.is_some());
        assert!(memory.episode.is_some(), "a hard body opens an episode");
        Ok(())
    }

    #[test]
    fn a_body_beside_the_path_is_not_an_obstacle() -> TestResult {
        let u = unit(at(9000, 15000));
        let idle = body(2, 0, at(11000, 16500), CleanroomMode::Idle);
        let mut memory = CleanroomMemory::default();
        assert_eq!(
            run(&u, &mut memory, &[idle])?,
            SteerOutcome::Move(scale(SimVec2::X_AXIS, u.want)?)
        );
        assert!(memory.side.is_none());
        Ok(())
    }

    #[test]
    fn a_holder_is_skipped_because_the_route_avoids_it() -> TestResult {
        let u = unit(at(9000, 15000));
        let mut holder = body(2, 0, at(10500, 15000), CleanroomMode::Idle);
        holder.holding = true;
        let mut memory = CleanroomMemory::default();
        assert_eq!(
            run(&u, &mut memory, &[holder])?,
            SteerOutcome::Move(scale(SimVec2::X_AXIS, u.want)?)
        );
        Ok(())
    }

    #[test]
    fn a_slower_same_direction_friend_ahead_caps_the_speed_but_not_below_creep() -> TestResult {
        let u = unit(at(9000, 15000));
        let mut ahead = body(2, 0, at(9900, 15000), CleanroomMode::Move);
        ahead.intent_direction = SimVec2::X_AXIS;
        let mut memory = CleanroomMemory::default();
        let SteerOutcome::Move(v) = run(&u, &mut memory, &[ahead])? else {
            return Err("expected a velocity".into());
        };
        let creep = mul_toward_zero(u.max_speed, milli(FOLLOW_CREEP_PERMILLE))?;
        assert!(v.x < u.want && v.x >= creep, "{v:?}");
        assert_eq!(v.y, SimScalar::ZERO);
        Ok(())
    }

    /// Amendment 17 (B-414): of two stalled moving friends shouldering each other at touching
    /// distance, the one without precedence (lower push priority, then higher id) waits; it
    /// keeps waiting while the friend still blocks it, and nobody yields to a friend that has
    /// not stalled.
    #[test]
    fn the_friend_without_precedence_yields_in_a_standoff() -> TestResult {
        let stalled = YIELD_STALL_TICKS + 1;
        let oncoming = |id: u32| {
            let mut friend = body(id, 0, at(9700, 15000), CleanroomMode::Move);
            friend.intent_direction = -SimVec2::X_AXIS;
            friend.blocked = stalled;
            friend
        };
        let stalled_memory = CleanroomMemory {
            mode: CleanroomMode::Move,
            blocked: stalled,
            ..CleanroomMemory::default()
        };
        // Unit 3 against friend 2: the lower id goes first, unit 3 yields.
        let mut u = unit(at(9000, 15000));
        u.id = EntityId(3);
        let mut memory = stalled_memory;
        assert_eq!(run(&u, &mut memory, &[oncoming(2)])?, SteerOutcome::Wait);
        // Unit 1 against friend 2: it has precedence and does not wait.
        u.id = EntityId(1);
        let mut memory = stalled_memory;
        assert_ne!(run(&u, &mut memory, &[oncoming(2)])?, SteerOutcome::Wait);
        // A higher push priority goes first whatever the ids.
        let mut strong = oncoming(5);
        strong.push_priority = u.push_priority + 1;
        let mut memory = stalled_memory;
        assert_eq!(run(&u, &mut memory, &[strong])?, SteerOutcome::Wait);
        // A yielder (waited last tick) keeps waiting while the friend blocks it, stalled or not.
        u.id = EntityId(3);
        let mut moving = oncoming(2);
        moving.blocked = 0;
        let mut memory = CleanroomMemory {
            mode: CleanroomMode::Wait,
            ..CleanroomMemory::default()
        };
        assert_eq!(run(&u, &mut memory, &[moving])?, SteerOutcome::Wait);
        // Without a standoff (the friend has not stalled) and without a yield to keep, no wait.
        let mut memory = stalled_memory;
        assert_ne!(run(&u, &mut memory, &[moving])?, SteerOutcome::Wait);
        Ok(())
    }

    /// Amendment 22 (B-425): a yield begins only when each friend blocks the other's run. A
    /// follower behind a stalled friend of precedence going the same way does not yield (the
    /// friend's run is free of it); a friend crossing its run, whose own run it blocks, is a
    /// standoff and it yields.
    #[test]
    fn a_queue_is_no_standoff_but_a_crossing_is() -> TestResult {
        let stalled = YIELD_STALL_TICKS + 1;
        let stalled_memory = CleanroomMemory {
            mode: CleanroomMode::Move,
            blocked: stalled,
            ..CleanroomMemory::default()
        };
        let mut u = unit(at(9000, 15000));
        u.id = EntityId(3);
        let mut ahead = body(2, 0, at(9700, 15000), CleanroomMode::Move);
        ahead.intent_direction = SimVec2::X_AXIS;
        ahead.blocked = stalled;
        let mut memory = stalled_memory;
        assert_ne!(run(&u, &mut memory, &[ahead])?, SteerOutcome::Wait);
        let mut across = body(2, 0, at(9400, 15450), CleanroomMode::Move);
        across.intent_direction = -SimVec2::Y_AXIS;
        across.blocked = stalled;
        let mut memory = stalled_memory;
        assert_eq!(run(&u, &mut memory, &[across])?, SteerOutcome::Wait);
        Ok(())
    }

    /// Amendment 23 (B-425): a yield remembers its friend. It begins in a standoff and stores the
    /// friend; only that friend renews it, while the standoff lasts and for at most
    /// [`YIELD_MAX_TICKS`]; a friend streaming past does not; a wait the unit began for its own
    /// reason is still held by any friend of precedence in its run, remembering nothing.
    #[test]
    fn a_yield_remembers_its_friend() -> TestResult {
        let stalled = YIELD_STALL_TICKS + 1;
        let mut u = unit(at(9000, 15000));
        u.id = EntityId(3);
        let oncoming = |id: u32, blocked: u16| {
            let mut friend = body(id, 0, at(9700, 15000), CleanroomMode::Move);
            friend.intent_direction = -SimVec2::X_AXIS;
            friend.blocked = blocked;
            friend
        };
        let mut ahead = body(2, 0, at(9700, 15000), CleanroomMode::Move);
        ahead.intent_direction = SimVec2::X_AXIS;
        ahead.blocked = stalled;
        let yielding = |friend: u32, waited: u16| CleanroomMemory {
            mode: CleanroomMode::Wait,
            yielding: Some(YieldWait {
                friend: EntityId(friend),
                waited,
            }),
            ..CleanroomMemory::default()
        };
        // It begins in a standoff and stores the friend.
        let mut memory = CleanroomMemory {
            mode: CleanroomMode::Move,
            blocked: stalled,
            ..CleanroomMemory::default()
        };
        assert_eq!(
            run(&u, &mut memory, &[oncoming(2, stalled)])?,
            SteerOutcome::Wait
        );
        assert_eq!(memory.yielding, yielding(2, 1).yielding);
        // The remembered friend renews it, stalled or not, and the count goes up.
        let mut memory = yielding(2, 1);
        assert_eq!(run(&u, &mut memory, &[oncoming(2, 0)])?, SteerOutcome::Wait);
        assert_eq!(memory.yielding, yielding(2, 2).yielding);
        // Another friend of precedence in a standoff with it, not stalled, does not.
        let mut other = oncoming(7, 0);
        other.push_priority = u.push_priority + 1;
        let mut memory = yielding(2, 3);
        assert_ne!(run(&u, &mut memory, &[other])?, SteerOutcome::Wait);
        assert_eq!(memory.yielding, None);
        // The remembered friend no longer stands off (the unit is out of its run): it ends.
        let mut memory = yielding(2, 3);
        assert_ne!(run(&u, &mut memory, &[ahead])?, SteerOutcome::Wait);
        assert_eq!(memory.yielding, None);
        // At the bound it ends, and the stall count restarts, so no new yield begins at once.
        let mut memory = CleanroomMemory {
            blocked: stalled,
            ..yielding(2, YIELD_MAX_TICKS)
        };
        assert_ne!(
            run(&u, &mut memory, &[oncoming(2, stalled)])?,
            SteerOutcome::Wait
        );
        assert_eq!((memory.yielding, memory.blocked), (None, 0));
        // A wait of the unit's own is held by a friend ahead in its run, remembering nothing.
        let mut memory = CleanroomMemory {
            mode: CleanroomMode::Wait,
            ..CleanroomMemory::default()
        };
        assert_eq!(run(&u, &mut memory, &[ahead])?, SteerOutcome::Wait);
        assert_eq!(memory.yielding, None);
        Ok(())
    }

    /// The unit, radius 0.375, stops 0.06 from the body before it: with the centres 0.81 apart.
    #[test]
    fn a_queued_unit_walks_up_to_the_body_in_its_way_and_waits() -> TestResult {
        let mut u = unit(at(9000, 15000));
        u.no_detour = true;
        let mut memory = CleanroomMemory::default();
        let mut enemy = |x| {
            run(
                &u,
                &mut memory,
                &[body(2, 1, at(x, 15000), CleanroomMode::Idle)],
            )
        };
        assert_eq!(
            enemy(10500)?,
            SteerOutcome::Move(SimVec2::new(s(165), SimScalar::ZERO)),
            "room ahead, straight on"
        );
        let SteerOutcome::Move(last) = enemy(9900)? else {
            return Err("a last short step".into());
        };
        assert!((last.x - s(90)).abs() < s(1), "only the gap: {last:?}");
        assert_eq!(enemy(9812)?, SteerOutcome::Wait);
        // Once it waits, a gap that is not worth a step does not move it.
        memory.mode = CleanroomMode::Wait;
        let mut enemy = |x| {
            run(
                &u,
                &mut memory,
                &[body(2, 1, at(x, 15000), CleanroomMode::Idle)],
            )
        };
        assert_eq!(enemy(9900)?, SteerOutcome::Wait);
        assert!(matches!(enemy(9950)?, SteerOutcome::Move(_)));
        Ok(())
    }

    /// Friends that queue publish the intent to go on; the one behind stands all the same, and of
    /// two abreast in each other's way the lower id goes on.
    #[test]
    fn a_friend_that_stands_in_the_queue_stops_the_next() -> TestResult {
        let mut u = unit(at(9000, 15000));
        u.no_detour = true;
        let queued = |id, x, y, direction| SnapshotBody {
            intent_direction: direction,
            want_speed: s(165),
            queues: true,
            ..body(id, 0, at(x, y), CleanroomMode::Move)
        };
        let ahead = queued(2, 9812, 15000, SimVec2::X_AXIS);
        let mut memory = CleanroomMemory::default();
        assert_eq!(run(&u, &mut memory, &[ahead])?, SteerOutcome::Wait);
        // Abreast, each heading a little towards the other.
        let inwards = |y: i32| SimVec2::from_i32(4, y).normalize_or_zero();
        u.direction = inwards(1);
        let beside = queued(2, 9100, 15780, inwards(-1));
        assert!(matches!(
            run(&u, &mut memory, &[beside])?,
            SteerOutcome::Move(_)
        ));
        u.id = EntityId(3);
        assert_eq!(run(&u, &mut memory, &[beside])?, SteerOutcome::Wait);
        Ok(())
    }

    /// A unit on its way to a standing place stops behind a waiting friend it cannot go round.
    #[test]
    fn a_unit_that_goes_to_stand_never_shoulders_a_waiting_friend() -> TestResult {
        let walls = open_walls()?;
        let mut u = unit(at(9000, 15000));
        u.field_guided = true;
        let row: Vec<SnapshotBody> = (0_u32..9)
            .map(|k| body(2 + k, 0, at(9812, 12000 + 750 * k), CleanroomMode::Wait))
            .collect();
        let outcome = |u: &SteerUnit| {
            let mut memory = CleanroomMemory::default();
            steer(
                u,
                &mut memory,
                &row,
                Terrain::walls(&walls),
                params(),
                &mut Vec::new(),
            )
        };
        assert!(matches!(outcome(&u)?, SteerOutcome::Move(_)), "it pushes");
        u.to_stand = true;
        assert_eq!(outcome(&u)?, SteerOutcome::Wait);
        Ok(())
    }

    #[test]
    fn a_pushable_friend_on_the_goal_ends_the_order() -> TestResult {
        let mut u = unit(at(9000, 15000));
        u.goal = at(9850, 15000);
        u.remaining = s(850);
        let idle = body(2, 0, at(9800, 15000), CleanroomMode::Idle);
        let mut memory = CleanroomMemory::default();
        assert_eq!(run(&u, &mut memory, &[idle])?, SteerOutcome::Arrive);
        Ok(())
    }

    #[test]
    fn a_trapped_comrade_of_the_group_hands_on_its_wait() -> TestResult {
        let mut u = unit(at(9000, 15000));
        u.group = 7;
        let mut comrade = body(2, 0, at(9900, 15000), CleanroomMode::Wait);
        comrade.trapped = true;
        comrade.trap_ticks_left = 40;
        comrade.group = 7;
        let mut memory = CleanroomMemory::default();
        assert_eq!(run(&u, &mut memory, &[comrade])?, SteerOutcome::Wait);
        assert_eq!(memory.trap.ticks_left, 40);
        Ok(())
    }

    #[test]
    fn the_commitment_state_machine_keeps_releases_and_traps() -> TestResult {
        // Keep: a committed side survives a tick on which the block is still there.
        let u = unit(at(9000, 15000));
        let enemy = body(2, 1, at(11000, 15000), CleanroomMode::Idle);
        let mut memory = CleanroomMemory::default();
        run(&u, &mut memory, &[enemy])?;
        let side = memory.side;
        run(&u, &mut memory, &[enemy])?;
        assert_eq!(memory.side, side);
        // Release: nearer the goal than where the block began, with nothing ahead.
        let mut nearer = u;
        nearer.remaining = SimScalar::from_i32(19);
        nearer.position = at(10000, 16500);
        run(&nearer, &mut memory, &[])?;
        assert!(memory.episode.is_none());
        // Trap: back at the origin after going far.
        let mut memory = CleanroomMemory::default();
        run(&u, &mut memory, &[enemy])?;
        if let Some(e) = memory.episode.as_mut() {
            e.far = true;
        }
        assert_eq!(run(&u, &mut memory, &[enemy])?, SteerOutcome::Wait);
        assert_eq!(memory.trap.level, 1);
        // The per-id offset of unit 1: 1 · 7 mod 23.
        let offset: u16 = 7;
        assert_eq!(memory.trap.ticks_left, (TRAP_BASE_TICKS << 1) + offset);
        // While the back-off runs the unit waits for what stands in its way, and no longer.
        assert_eq!(run(&u, &mut memory, &[enemy])?, SteerOutcome::Wait);
        let free = SteerOutcome::Move(scale(SimVec2::X_AXIS, u.want)?);
        assert_eq!(run(&u, &mut memory, &[])?, free);
        assert_eq!(memory.trap.ticks_left, 0);
        Ok(())
    }

    #[test]
    fn a_field_guided_unit_ignores_hard_bodies_and_keeps_no_episode() -> TestResult {
        let mut u = unit(at(9000, 15000));
        u.field_guided = true;
        let enemy = body(2, 1, at(10500, 15000), CleanroomMode::Idle);
        let mut memory = CleanroomMemory::default();
        memory.trap.ticks_left = 5;
        let outcome = run(&u, &mut memory, &[enemy])?;
        assert_eq!(outcome, SteerOutcome::Move(scale(SimVec2::X_AXIS, u.want)?));
        assert!(memory.episode.is_none());
        assert_eq!(memory.trap.ticks_left, 0, "the field clears the back-off");
        Ok(())
    }

    #[test]
    fn boxed_in_by_hard_bodies_stops_and_counts() -> TestResult {
        let u = unit(at(9000, 15000));
        let walls_of = [
            body(2, 1, at(9760, 15000), CleanroomMode::Idle),
            body(3, 1, at(9000, 15800), CleanroomMode::Idle),
            body(4, 1, at(9000, 14200), CleanroomMode::Idle),
            body(5, 1, at(8200, 15000), CleanroomMode::Idle),
            body(6, 1, at(9600, 15600), CleanroomMode::Idle),
            body(7, 1, at(9600, 14400), CleanroomMode::Idle),
            body(8, 1, at(8400, 15600), CleanroomMode::Idle),
            body(9, 1, at(8400, 14400), CleanroomMode::Idle),
        ];
        let mut memory = CleanroomMemory::default();
        assert_eq!(
            run(&u, &mut memory, &walls_of)?,
            SteerOutcome::Move(SimVec2::ZERO)
        );
        assert_eq!(memory.episode.map(|e| e.boxed_ticks), Some(1));
        // With the enemy ahead two units off, and no way past it, the unit walks up to it.
        let mut memory = CleanroomMemory::default();
        let mut far_off = walls_of;
        far_off[0].position = at(11_000, 15_000);
        far_off[4].position = at(11_000, 15_700);
        far_off[5].position = at(11_000, 14_300);
        assert_eq!(
            run(&u, &mut memory, &far_off)?,
            SteerOutcome::Move(SimVec2::new(u.want, SimScalar::ZERO))
        );
        assert_eq!(memory.episode, None);
        Ok(())
    }

    /// An air body steers on open terrain (Amendment 18, A18-2 layer 3): a side probe that a
    /// wall refuses passes, and the widest-detour limit still holds.
    #[test]
    fn open_terrain_passes_every_side_probe() -> TestResult {
        let lattice = FineLattice::with_points(4 * 40 + 1, 4 * 30 + 1)?;
        let mut mask = WallMask::open(lattice);
        // A wall row at y = 15.5 world units (lattice row 62), across the whole map.
        for x in 0..lattice.width() {
            if let Some(index) = lattice.index(i64::from(x), 62) {
                mask.set(index);
            }
        }
        let walls = WallDistanceField::build(&mask);
        let u = unit(at(9000, 15000));
        let up = SimVec2::Y_AXIS;
        assert!(!feasible(
            &u,
            Terrain::walls(&walls),
            PseudoAngle::LEFT,
            up
        )?);
        assert!(feasible(&u, Terrain::open(), PseudoAngle::LEFT, up)?);
        let past = PseudoAngle::from_raw(WIDEST_DETOUR.raw() + 1);
        assert!(!feasible(&u, Terrain::open(), past, up)?);
        Ok(())
    }
}
