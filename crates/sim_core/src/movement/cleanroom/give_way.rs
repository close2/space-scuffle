//! Idle friends step aside for a moving friend: which way, how fast and for how long.
//!
//! # Responsibility
//! [`GiveWayPass`] turns the velocities steering chose for the moving units of a tick into steps
//! of the idle friends they are about to touch, the way an idle `StarCraft` II unit makes room
//! for a friend and then stands again:
//! 1. **Asking.** A mover asks every idle friend that its next step would touch ([`asked_step`]):
//!    to go ahead of it by as much as the step takes up of the gap, so that the mover loses no
//!    way, and at the same time sideways out of its run, on the side the friend already stands
//!    on (straight ahead, a side its id decides). A friend beside or behind the mover is asked
//!    nothing.
//! 2. **Handing on.** A friend that gives way asks the idle friends its own step would touch, at
//!    most [`GiveWayParams::chain`] deep, so a packed block opens at once instead of holding the
//!    mover up body by body, and nothing farther away moves.
//! 3. **An end.** A friend that gave way for [`GiveWayParams::patience`] ticks without coming
//!    clear refuses for [`GiveWayParams::rest`] ticks ([`GiveWay`], hashed): a row of movers that
//!    carries it along or a wall behind it cannot keep it walking, and movers go round it.
//!
//! Who may be asked is the caller's decision ([`SnapshotBody::gives_way`]): a unit with nothing
//! to do, never one that holds position, attacks, casts, builds, harvests or flies, nor an
//! enemy, nor a group member that has arrived when the asker is on its way to the same place, nor the
//! unit the asker is walking up to.
//!
//! # How it fits
//! The tick entry runs the pass once per tick between steering and integration, over tick-start
//! positions; steering has already ignored the friends that will give way
//! ([`super::steer`]), and contact then parts whatever still overlaps. The module is **pure**.
//!
//! # Units
//! World units and world units per tick; durations in ticks.
//!
//! # Invariants
//! - Integer only. Askers ask in the caller's order and a body's asked steps are summed, so the
//!   result is a function of the input order alone.
//! - No friend steps faster than its own greatest speed.
//! - The work is one grid query per mover and per friend that gives way.

use sim_types::{CollisionClass, PlayerId, SimScalar, SimVec2};

use super::fixed::{div_scalar_toward_zero, length, milli, mul_toward_zero, scale};
use super::fixed::{normalize_or_fallback, CleanroomMathError};
use super::memory::GiveWay;
use super::neighbours::NeighbourGrid;
use super::snapshot::SnapshotBody;

/// How far beyond touching a friend steps out of a mover's run, world units: enough that the
/// rounding of either position does not make them touch.
pub const CLEAR_MARGIN: SimScalar = milli(20);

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
    /// Its route group, 0 for none.
    pub group: u32,
    /// Where the body it is walking up to stands, if it is (a target, a followed unit): that one
    /// stays for it.
    pub walks_up_to: Option<SimVec2>,
}

/// The step `asker` asks of `body` (module documentation, 1.), world units per tick; `None` when
/// its own step does not reach the body.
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
    if ahead <= SimScalar::ZERO || aside.abs() >= reach || ahead > reach + speed {
        return Ok(None);
    }
    // The way the asker can go before it touches the body: the near end of its run's chord.
    let half_chord = (reach * reach - aside * aside)
        .max(SimScalar::ZERO)
        .sqrt()
        .unwrap_or(SimScalar::ZERO);
    let gap = ahead - half_chord;
    if gap >= speed {
        return Ok(None);
    }
    let forward = speed - gap.max(SimScalar::ZERO);
    let sideways = (reach - aside.abs()).min(mul_toward_zero(speed, side)?);
    let left = SimVec2::new(-direction.y, direction.x);
    let to_left = if aside == SimScalar::ZERO {
        body.id.0.is_multiple_of(2)
    } else {
        aside > SimScalar::ZERO
    };
    let sidestep = scale(left, if to_left { sideways } else { -sideways })?;
    Ok(Some(scale(direction, forward)? + sidestep))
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
            let reach = asker.radius + largest + CLEAR_MARGIN + length(asker.velocity);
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
                walks_up_to: None,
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

    /// The state after a tick in which the unit gave way or did not (module documentation, 3.).
    #[must_use]
    pub const fn after(self, gave: bool, params: GiveWayParams) -> Self {
        if self.refusing > 0 {
            return Self {
                given: 0,
                refusing: self.refusing - 1,
            };
        }
        if !gave {
            return Self {
                given: self.given.saturating_sub(1),
                refusing: 0,
            };
        }
        let given = self.given.saturating_add(1);
        if given >= params.patience {
            return Self {
                given: 0,
                refusing: params.rest,
            };
        }
        Self { given, refusing: 0 }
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
            arrived: false,
            gives_way: true,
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
            walks_up_to: None,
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
    fn a_touched_friend_goes_ahead_and_to_the_side_it_stands_on() -> TestResult {
        for (y, left) in [(200, true), (-200, false)] {
            let step = asked_step(&mover(), &idle(2, 0, at(980, y)), SIDE)?;
            let step = step.unwrap_or(SimVec2::ZERO);
            assert!(step.x > SimScalar::ZERO && step.x <= SPEED, "{step:?}");
            assert_eq!(step.y.abs(), milli(50), "{step:?}");
            assert_eq!(step.y > SimScalar::ZERO, left, "{step:?}");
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
        for position in [at(0, 1000), at(-1000, 0), at(1200, 0), at(500, -1030)] {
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
        let row: Vec<SnapshotBody> = (1..=6)
            .map(|k| idle(2 * k, 0, at(1000 * i32::try_from(k).unwrap_or(0), 0)))
            .collect();
        let taken = steps(&row)?;
        let who: Vec<u32> = taken.iter().map(|&(index, _)| index).collect();
        assert_eq!(who, vec![0, 1, 2]);
        for (index, step) in taken {
            assert!(step.x > SimScalar::ZERO, "{index}: {step:?}");
            assert!(length(step) <= SPEED + milli(1), "{index}: {step:?}");
        }
        Ok(())
    }

    #[test]
    fn a_unit_gives_way_for_its_patience_then_refuses_and_is_willing_again() {
        let mut state = GiveWay::default();
        for _ in 0..PARAMS.patience {
            assert!(state.willing());
            state = state.after(true, PARAMS);
        }
        for _ in 0..PARAMS.rest {
            assert!(!state.willing());
            state = state.after(false, PARAMS);
        }
        assert_eq!(state, GiveWay::default());
        // Ticks at rest count against the ticks given.
        let one = state.after(true, PARAMS);
        assert_eq!(one.after(false, PARAMS), state);
    }
}
