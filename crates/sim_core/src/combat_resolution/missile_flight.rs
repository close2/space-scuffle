//! # Missile Flight: Speed Phases by Launch Range, Throws and Turns
//!
//! Owns how a weapon missile flies: one constant speed, or the weapon's movers
//! (`WeaponSpec::missile_movers`, `StarCraft` II's `CEffectLaunchMissile` `Movers`), range bands
//! of speed phases chosen once at the release (plan `2026-11-27-weapon-delivery` D-2). A phase
//! ends after a path flown since the release or once a path is left to the impact (`PhaseEnd`,
//! `StarCraft` II's `Outro` read by its sign; plan `2026-11-28-missile-movers-b52` D-2). A phase
//! may also shape the path in the plane (plan `2026-11-27-missile-throws-and-escorts` D-1 to
//! D-4): a throw flies a straight line at a yaw from the release's frame (the bearing to the
//! target at the release), covering its horizontal share of the path; a turn-limited guidance
//! phase turns its heading towards the target by at most its turn rate per tick.
//!
//! ## How it fits
//! [`super`] launches and advances projectiles; it asks this module which mover a release
//! chooses ([`choose_mover`]), what speed the missile starts with ([`launch_speed`]), how far a
//! mover missile flies on one tick ([`MoverTick`]), where that tick takes it
//! ([`displacement`]), when its next phase starts ([`enter_due_phases`], or
//! [`Course::enter_due_phases`] for a missile that steers, after each step and once at the
//! release, so a missile released inside a target-relative end starts in the next phase), what
//! its banded throw draws ([`draw_throw`]), and how many ticks the renderer event lasts and
//! where its drawn path bends ([`flight_plan`]: the point where the still-target prediction
//! leaves its last throw, its height the throw's rise less its fall, plan
//! `2026-11-27-missile-throws-and-escorts` D-6). A constant missile never reaches this module's integration: [`super`]
//! keeps its old step, so every weapon without movers flies byte for byte as before.
//!
//! ## Invariants
//! 1. Integers only: fixed-point additions, products, a halving, a `min`, the exact integer
//!    square root behind `SimVec2::length` and `normalize`, and LUT trigonometry (`SimAngle`'s
//!    `sin`, `cos`, `atan2`); no division by a variable and no float, so every target computes
//!    the same flight.
//! 2. A tick's step is the mean of the speeds at its two ends, so a phase of constant
//!    acceleration `a` from `v₀` has flown exactly `v₀k + ak²/2` after `k` ticks until its cap.
//! 3. A phase index never passes the mover's last phase, and the speed never exceeds the
//!    current phase's `max_speed` after a step.
//! 4. A `Flown` end is positive (catalog validation), so it is never due at the release: every
//!    mover without a `Remaining` end starts and flies exactly as before that end existed.
//! 5. A guidance phase without a turn rate steps `delta.normalize_or_zero() × step` towards the
//!    aim point, exactly the step of every mover before throws existed, so a mover without
//!    throws or turn rates flies byte for byte as before; its frame, heading and draw stay zero.
//! 6. A throw's `travelled` grows by the whole step (the path along its line, plan rule 3)
//!    while the missile moves only the step's horizontal share in the plane.
//! 7. A bend ([`ThrowBend`]) is presentation: the flight never reads it, and it exists only for a
//!    mover with a throw whose prediction leaves its last throw before it lands.

use crate::entity::ThrowDraw;
use sim_types::{MissileMover, MissilePhase, PhaseEnd, SimAngle, SimScalar, SimVec2, ThrowSpec};

/// How a missile's speed develops over its flight, for [`flight_ticks`].
#[derive(Debug, Clone, Copy)]
pub(super) enum FlightProfile<'a> {
    /// One speed for the whole flight, world units per tick.
    Constant(SimScalar),
    /// The phases of the mover chosen at the release, and the direction its banded throw drew
    /// at the release, if any.
    Mover(&'a MissileMover, Option<ThrowDraw>),
}

/// Whether a missile flying `mover` steers: it has a throw or a turn-limited phase, so its flight
/// reads a frame and a heading (plan `2026-11-27-missile-throws-and-escorts` D-3). A mover that
/// does not flies today's homing step on every tick (invariant 5).
pub(super) fn steers(mover: &MissileMover) -> bool {
    mover
        .phases
        .iter()
        .any(|phase| phase.throw.is_some() || phase.turn_rate.is_some())
}

/// The throw of `mover` that draws its direction per missile, if it has one; catalog validation
/// allows at most one per mover, so a release draws at most once.
pub(super) fn banded_throw(mover: &MissileMover) -> Option<ThrowSpec> {
    mover
        .phases
        .iter()
        .find_map(|phase| phase.throw.filter(ThrowSpec::is_banded))
}

/// A magnitude in `band`, `inner + bits mod (outer − inner + 1)` binary angle units.
fn band_magnitude(band: sim_types::AngleBand, bits: u32) -> SimAngle {
    let (inner, outer) = (u32::from(band.inner.raw()), u32::from(band.outer.raw()));
    let span = outer.saturating_sub(inner) + 1;
    SimAngle::from_raw(u16::try_from(inner + bits % span).unwrap_or(u16::MAX))
}

/// The direction `throw` flies for one missile whose release drew the word `bits` from the
/// world's seeded generator (plan `2026-11-27-missile-throws-and-escorts` D-3): bits 0 to 14
/// give the yaw band's magnitude, bit 15 its side (set: clockwise), bits 16 to 31 the pitch
/// band's magnitude, whose LUT cosine is the horizontal share (the pitch's sign is vertical and
/// changes no share). Without a yaw band the throw's own yaw stands; without a pitch band, its
/// own share.
pub(super) fn draw_throw(throw: &ThrowSpec, bits: u32) -> ThrowDraw {
    let yaw = throw.yaw_band.map_or(throw.yaw, |band| {
        let magnitude = band_magnitude(band, bits & 0x7FFF);
        if bits & 0x8000 == 0 {
            magnitude
        } else {
            -magnitude
        }
    });
    let horizontal = throw.pitch_band.map_or(throw.horizontal, |band| {
        band_magnitude(band, bits >> 16).cos()
    });
    ThrowDraw { yaw, horizontal }
}

/// The line a phase throws along, its yaw from the frame and horizontal share: the draw's for a
/// banded throw that drew, the throw's own otherwise; `None` for a guidance phase.
fn throw_line(phase: &MissilePhase, draw: Option<ThrowDraw>) -> Option<(SimAngle, SimScalar)> {
    let throw = phase.throw?;
    Some(match draw.filter(|_| throw.is_banded()) {
        Some(drawn) => (drawn.yaw, drawn.horizontal),
        None => (throw.yaw, throw.horizontal),
    })
}

/// The unit vector of `angle` from the LUT.
fn direction(angle: SimAngle) -> SimVec2 {
    SimVec2::new(angle.cos(), angle.sin())
}

/// Where one tick of `phase` takes a missile whose aim point lies `delta` away, covering `step`
/// of path (plan `2026-11-27-missile-throws-and-escorts` D-4): a throw moves `step` times its
/// horizontal share along `heading`; a turn-limited guidance phase first turns `heading` towards
/// the aim point by at most its rate, then moves `step` along it; any other phase moves `step`
/// straight at the aim point, today's homing step (invariant 5), leaving `heading` as it is.
pub(super) fn displacement(
    phase: &MissilePhase,
    draw: Option<ThrowDraw>,
    heading: &mut SimAngle,
    delta: SimVec2,
    step: SimScalar,
) -> SimVec2 {
    if let Some((_, horizontal)) = throw_line(phase, draw) {
        return direction(*heading) * (step * horizontal);
    }
    if let Some(rate) = phase.turn_rate {
        *heading = heading.rotate_towards(SimAngle::atan2(delta.y, delta.x), rate.raw());
        return direction(*heading) * step;
    }
    delta.normalize_or_zero() * step
}

/// A steering missile's direction state (plan `2026-11-27-missile-throws-and-escorts` D-2): the
/// release's frame, the heading it flies, and its banded throw's draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Course {
    /// The release's forward, a binary angle.
    pub(super) frame: SimAngle,
    /// The direction flown now, a binary angle.
    pub(super) heading: SimAngle,
    /// The banded throw's draw, if the mover has one.
    pub(super) draw: Option<ThrowDraw>,
}

impl Course {
    /// The course of a release whose frame is `frame`: the heading starts on the frame.
    pub(super) const fn new(frame: SimAngle, draw: Option<ThrowDraw>) -> Self {
        Self {
            frame,
            heading: frame,
            draw,
        }
    }

    /// Points the heading along phase `phase` of `mover` if it throws: the frame plus its yaw.
    pub(super) fn aim_throw(&mut self, mover: &MissileMover, phase: u8) {
        if let Some((yaw, _)) =
            current_phase(mover, phase).and_then(|current| throw_line(current, self.draw))
        {
            self.heading = self.frame + yaw;
        }
    }

    /// [`enter_due_phases`], then, if a phase was entered, [`Self::aim_throw`] on it: entering
    /// a throw phase points the heading along its line.
    pub(super) fn enter_due_phases(
        &mut self,
        mover: &MissileMover,
        phase: &mut u8,
        travelled: SimScalar,
        remaining: SimScalar,
        speed: &mut SimScalar,
    ) {
        let before = *phase;
        enter_due_phases(mover, phase, travelled, remaining, speed);
        if *phase != before {
            self.aim_throw(mover, *phase);
        }
    }
}

/// The index of the first of `movers` whose bound admits the release's `edge_distance` (world
/// units, centre distance less both collision radii), `≤` inclusive (`IfRangeLTE`), or `None`
/// when the list is empty: a constant missile. A list that admits no distance also gives `None`;
/// catalog validation refuses such a list (its last mover admits any distance).
pub(super) fn choose_mover(movers: &[MissileMover], edge_distance: SimScalar) -> Option<u8> {
    movers
        .iter()
        .position(|mover| mover.up_to_range.is_none_or(|bound| edge_distance <= bound))
        .and_then(|index| u8::try_from(index).ok())
}

/// The speed a missile flying `mover` starts with: its first phase's `speed`, zero if it sets
/// none.
pub(super) fn launch_speed(mover: &MissileMover) -> SimScalar {
    mover
        .phases
        .first()
        .and_then(|phase| phase.speed)
        .unwrap_or(SimScalar::ZERO)
}

/// One tick of a mover missile's flight in `phase`, from the speed it has at the tick's start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct MoverTick {
    /// Path flown this tick, world units: the mean of the speeds at the tick's two ends.
    pub(super) step: SimScalar,
    /// Speed at the tick's end, world units per tick: raised by the phase's acceleration, at
    /// most its top speed (a speed carried in above it drops to it).
    pub(super) next: SimScalar,
}

impl MoverTick {
    /// The tick of `phase` that starts at `speed`.
    pub(super) fn of(phase: &MissilePhase, speed: SimScalar) -> Self {
        let next = (speed + phase.acceleration).min(phase.max_speed);
        Self {
            step: (speed + next) / 2,
            next,
        }
    }
}

/// Whether `end` is due for a missile that has flown `travelled` since its release and has
/// `remaining` left to its impact, world units: a `Flown` end once the path flown reaches it, a
/// `Remaining` end once the path left is at most it (plan `2026-11-28-missile-movers-b52` D-2).
const fn is_due(end: PhaseEnd, travelled: SimScalar, remaining: SimScalar) -> bool {
    match end {
        PhaseEnd::Flown(after) => travelled.raw() >= after.raw(),
        PhaseEnd::Remaining(within) => remaining.raw() <= within.raw(),
    }
}

/// Moves `phase` on past every phase of `mover` whose end is due ([`is_due`]) for a missile that
/// has flown `travelled` and has `remaining` left to its impact, world units, never past the
/// last; a phase entered with its own `speed` restarts `speed` at it, one without carries
/// `speed` in.
pub(super) fn enter_due_phases(
    mover: &MissileMover,
    phase: &mut u8,
    travelled: SimScalar,
    remaining: SimScalar,
    speed: &mut SimScalar,
) {
    while let Some(current) = mover.phases.get(usize::from(*phase)) {
        let ended = current
            .ends
            .is_some_and(|end| is_due(end, travelled, remaining));
        let Some(entered) = mover.phases.get(usize::from(*phase) + 1).filter(|_| ended) else {
            return;
        };
        *phase += 1;
        if let Some(start) = entered.speed {
            *speed = start;
        }
    }
}

/// The phase of `mover` with index `phase`, or its last when the index has passed it (which
/// [`enter_due_phases`] never does); `None` for a mover without phases, which catalog validation
/// refuses.
pub(super) fn current_phase(mover: &MissileMover, phase: u8) -> Option<&MissilePhase> {
    mover
        .phases
        .get(usize::from(phase))
        .or_else(|| mover.phases.last())
}

/// Where a steering missile's predicted path leaves its last throw phase (plan
/// `2026-11-27-missile-throws-and-escorts` D-6), for the renderer event's `bend`; presentation
/// only, never read by the flight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ThrowBend {
    /// The point, world units, in the release's frame: +x towards the aim point, +y a quarter
    /// turn counter-clockwise of it, from the missile's start.
    pub(super) at: SimVec2,
    /// Its height above the start, world units: each throw tick's step times its phase's rise
    /// (the vertical share of its line), less the fall its gravity has built up by then.
    pub(super) height: SimScalar,
}

/// What [`flight_plan`] predicts for a release against a still target: the flight in ticks
/// and, for a steering mover whose throw ends before it lands, where it bends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct FlightPlan {
    /// Ticks to the impact, the tick that covers the rest of the path included.
    pub(super) ticks: u32,
    /// Where the path leaves its last throw phase; `None` without a throw, or when the missile
    /// lands inside it.
    pub(super) bend: Option<ThrowBend>,
}

/// The vertical share of the line `phase` throws along: the throw's own rise, or, for a banded
/// throw that drew its share `h`, `√(1 − h²)` (the drawn pitch read upward: the draw keeps the
/// pitch's magnitude only, D-3; presentation); zero for a guidance phase.
fn throw_rise(phase: &MissilePhase, draw: Option<ThrowDraw>) -> SimScalar {
    let Some(throw) = phase.throw else {
        return SimScalar::ZERO;
    };
    match draw.filter(|_| throw.pitch_band.is_some()) {
        Some(drawn) => (SimScalar::ONE - drawn.horizontal * drawn.horizontal)
            .sqrt()
            .unwrap_or(SimScalar::ZERO),
        None => throw.rise,
    }
}

/// Ticks a missile of `profile` takes to land on an aim point `path` world units away whose
/// surface lies `radius` short of it ([`flight_plan`]'s ticks): the tests' reading of the plan.
#[cfg(test)]
pub(super) fn flight_ticks(
    profile: FlightProfile<'_>,
    path: SimScalar,
    radius: SimScalar,
    max_ticks: u16,
) -> u32 {
    flight_plan(profile, path, radius, max_ticks).ticks
}

/// The flight a missile of `profile` takes to land on an aim point `path` world units away whose
/// surface lies `radius` short of it, for the renderer event's flight time (presentation only;
/// the launch passes the edge distance and a zero radius). A constant missile takes
/// `ceil(path / speed)`, `main`'s value exactly; a mover missile steps the same integration as
/// its flight towards a target that stands still (the path left is `path` less the path flown
/// and `radius`), its phase ends checked once before the first tick and after each step, the
/// tick that covers the rest of the path included, at most `max_ticks` (its lifetime). A mover
/// that steers ([`steers`]) steps its course in the plane ([`steered_flight`]), and only such
/// a flight bends.
pub(super) fn flight_plan(
    profile: FlightProfile<'_>,
    path: SimScalar,
    radius: SimScalar,
    max_ticks: u16,
) -> FlightPlan {
    let straight = |ticks| FlightPlan { ticks, bend: None };
    match profile {
        FlightProfile::Constant(speed) => {
            straight((path / speed).saturating_ceil().saturating_to_u32())
        }
        FlightProfile::Mover(mover, draw) if steers(mover) => {
            steered_flight(mover, draw, path, radius, max_ticks)
        }
        FlightProfile::Mover(mover, _) => {
            straight(homing_flight_ticks(mover, path, radius, max_ticks))
        }
    }
}

/// [`flight_plan`]'s ticks of a mover that does not steer: the speed integration alone, today's
/// count exactly (invariant 5).
fn homing_flight_ticks(
    mover: &MissileMover,
    path: SimScalar,
    radius: SimScalar,
    max_ticks: u16,
) -> u32 {
    let mut speed = launch_speed(mover);
    let mut phase = 0;
    let mut travelled = SimScalar::ZERO;
    enter_due_phases(mover, &mut phase, travelled, path - radius, &mut speed);
    for tick in 1..=u32::from(max_ticks) {
        let Some(current) = current_phase(mover, phase) else {
            return tick;
        };
        let flown = MoverTick::of(current, speed);
        if path - travelled <= flown.step + radius {
            return tick;
        }
        travelled += flown.step;
        speed = flown.next;
        enter_due_phases(
            mover,
            &mut phase,
            travelled,
            path - travelled - radius,
            &mut speed,
        );
    }
    u32::from(max_ticks)
}

/// [`flight_plan`] of a steering mover: the missile starts at the origin and the aim point
/// stands at `(path, 0)`, so the frame is zero; each tick tests the impact as the flight does
/// (the centre distance at most the step plus `radius`), then moves by [`displacement`] and
/// enters due phases on its [`Course`] (plan `2026-11-27-missile-throws-and-escorts` D-3 step 5).
/// Each throw tick also raises the height by its step times the phase's rise ([`throw_rise`])
/// less the fall its gravity has built up, `g` per tick (D-6); the first tick that ends past
/// the mover's last throw phase records the [`ThrowBend`].
fn steered_flight(
    mover: &MissileMover,
    draw: Option<ThrowDraw>,
    path: SimScalar,
    radius: SimScalar,
    max_ticks: u16,
) -> FlightPlan {
    let last_throw = mover.phases.iter().rposition(|phase| phase.throw.is_some());
    let aim = SimVec2::new(path, SimScalar::ZERO);
    let mut at = SimVec2::ZERO;
    let mut course = Course::new(SimAngle::ZERO, draw);
    let mut speed = launch_speed(mover);
    let mut phase = 0;
    let mut travelled = SimScalar::ZERO;
    let (mut height, mut falling) = (SimScalar::ZERO, SimScalar::ZERO);
    let mut bend = None;
    course.aim_throw(mover, phase);
    course.enter_due_phases(mover, &mut phase, travelled, path - radius, &mut speed);
    for tick in 1..=u32::from(max_ticks) {
        let Some(current) = current_phase(mover, phase) else {
            return FlightPlan { ticks: tick, bend };
        };
        let flown = MoverTick::of(current, speed);
        let delta = aim - at;
        if delta.length() <= flown.step + radius {
            return FlightPlan { ticks: tick, bend };
        }
        at += displacement(current, course.draw, &mut course.heading, delta, flown.step);
        if let Some(throw) = current.throw {
            falling += throw.gravity;
            height += flown.step * throw_rise(current, course.draw) - falling;
        }
        travelled += flown.step;
        speed = flown.next;
        let remaining = (aim - at).length() - radius;
        course.enter_due_phases(mover, &mut phase, travelled, remaining, &mut speed);
        let past_throws = last_throw.is_some_and(|last| usize::from(phase) > last);
        if bend.is_none() && past_throws {
            bend = Some(ThrowBend { at, height });
        }
    }
    FlightPlan {
        ticks: u32::from(max_ticks),
        bend,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        banded_throw, choose_mover, displacement, draw_throw, enter_due_phases, flight_plan,
        flight_ticks, steers, Course, FlightProfile, MoverTick, ThrowBend,
    };
    use sim_types::{
        AngleBand, MissileMover, MissilePhase, PhaseEnd, SimAngle, SimScalar, SimVec2, ThrowSpec,
    };

    fn scalar(value: f64) -> SimScalar {
        SimScalar::from_num(value)
    }

    /// A phase whose end, if any, is a path flown.
    fn phase(speed: Option<f64>, acceleration: f64, max: f64, ends: Option<f64>) -> MissilePhase {
        MissilePhase {
            speed: speed.map(scalar),
            acceleration: scalar(acceleration),
            max_speed: scalar(max),
            ends: ends.map(|after| PhaseEnd::Flown(scalar(after))),
            throw: None,
            turn_rate: None,
        }
    }

    /// A phase ending once `within` is left to the impact.
    fn phase_within(speed: Option<f64>, acceleration: f64, max: f64, within: f64) -> MissilePhase {
        MissilePhase {
            ends: Some(PhaseEnd::Remaining(scalar(within))),
            ..phase(speed, acceleration, max, None)
        }
    }

    /// One phase for [`oracle`]: start speed, acceleration, top speed and end, the end's flag
    /// `true` for a path flown and `false` for a path left.
    type OraclePhase = (Option<f64>, f64, f64, Option<(bool, f64)>);

    /// The oracle of plan `2026-11-28-missile-movers-b52` D-2 in `f64` (exact for the dyadic
    /// values used here): the tick on which `phases` cover `path` towards a target standing
    /// still, every end checked once at the release and after each step.
    fn oracle(phases: &[OraclePhase], path: f64) -> u32 {
        let mut index = 0;
        let mut speed = phases[0].0.unwrap_or(0.0);
        let mut travelled = 0.0;
        let enter = |index: &mut usize, speed: &mut f64, travelled: f64| {
            while *index + 1 < phases.len()
                && phases[*index].3.is_some_and(|(flown, end)| {
                    if flown {
                        travelled >= end
                    } else {
                        path - travelled <= end
                    }
                })
            {
                *index += 1;
                if let Some(start) = phases[*index].0 {
                    *speed = start;
                }
            }
        };
        enter(&mut index, &mut speed, travelled);
        for tick in 1..=10_000 {
            let (_, acceleration, max, _) = phases[index];
            let next = (speed + acceleration).min(max);
            let step = f64::midpoint(speed, next);
            if path - travelled <= step {
                return tick;
            }
            travelled += step;
            speed = next;
            enter(&mut index, &mut speed, travelled);
        }
        u32::MAX
    }

    /// W-1: a constant profile's flight is `ceil(path / speed)` exactly, as `main` computes it,
    /// over a table of paths and speeds (every shipped missile speed among them).
    #[test]
    fn a_constant_flight_is_the_ceiling_of_path_over_speed() {
        let catalog = crate::test_support::shipped_catalogs().units;
        let mut speeds: Vec<SimScalar> = catalog
            .archetypes()
            .flat_map(|arch| [&arch.weapon, &arch.ground_weapon, &arch.air_weapon])
            .flatten()
            .filter_map(|weapon| weapon.projectile_speed)
            .collect();
        assert!(!speeds.is_empty(), "the shipped catalog has missiles");
        speeds.extend([
            scalar(0.05),
            scalar(1.0),
            scalar(3.3),
            SimScalar::from_raw(7),
        ]);
        for &speed in &speeds {
            for path in [0.05, 0.5, 1.0, 1.05, 2.24, 5.999, 6.0, 7.375, 12.0, 40.0] {
                let path = scalar(path);
                let expected = (path / speed).saturating_ceil().saturating_to_u32();
                assert_eq!(
                    flight_ticks(FlightProfile::Constant(speed), path, SimScalar::ZERO, 125),
                    expected,
                    "{path:?} at {speed:?}"
                );
            }
        }
    }

    /// W-2: one phase of constant acceleration covers `v₀k + ak²/2` after `k` ticks, so its
    /// flight is the first `k` that reaches the path; capped, the speed never exceeds the cap.
    #[test]
    fn one_phase_integrates_exactly() {
        let mover = MissileMover {
            up_to_range: None,
            phases: vec![phase(Some(0.25), 0.125, 64.0, None)],
        };
        for path in [0.25, 0.3, 1.0, 3.5, 9.75, 20.0] {
            let expected = (1_u32..=10_000)
                .find(|&k| {
                    let k = f64::from(k);
                    0.25 * k + 0.125 * k * k / 2.0 >= path
                })
                .unwrap_or(0);
            assert_eq!(
                flight_ticks(
                    FlightProfile::Mover(&mover, None),
                    scalar(path),
                    SimScalar::ZERO,
                    125
                ),
                expected,
                "path {path}"
            );
        }
        let capped = phase(None, 0.5, 0.75, None);
        let mut speed = SimScalar::ZERO;
        let mut steps = Vec::new();
        for _ in 0..4 {
            let tick = MoverTick::of(&capped, speed);
            assert!(tick.next <= capped.max_speed);
            steps.push(tick.step);
            speed = tick.next;
        }
        assert_eq!(
            steps,
            vec![scalar(0.25), scalar(0.625), scalar(0.75), scalar(0.75)]
        );
        let carried_in = MoverTick::of(&capped, scalar(2.0));
        assert_eq!(carried_in.next, scalar(0.75), "a speed above the cap drops");
    }

    /// W-3: a phase ends on the first path that reaches its end; the next restarts at its own
    /// speed or carries the speed in; the index never passes the last phase.
    #[test]
    fn a_phase_switches_once_its_end_is_reached() {
        let mover = MissileMover {
            up_to_range: None,
            phases: vec![
                phase(Some(0.25), 0.0, 0.25, Some(1.0)),
                phase(Some(2.0), 0.0, 4.0, Some(1.5)),
                phase(None, 1.0, 4.0, None),
            ],
        };
        let mut index = 0;
        let mut speed = scalar(0.25);
        // A `Flown` end ignores the path left, however short.
        let near = SimScalar::ZERO;
        enter_due_phases(&mover, &mut index, scalar(0.75), near, &mut speed);
        assert_eq!((index, speed), (0, scalar(0.25)), "not yet");
        enter_due_phases(&mover, &mut index, scalar(1.0), near, &mut speed);
        assert_eq!((index, speed), (1, scalar(2.0)), "restarts at its speed");
        enter_due_phases(&mover, &mut index, scalar(1.6), near, &mut speed);
        assert_eq!((index, speed), (2, scalar(2.0)), "carries the speed in");
        enter_due_phases(&mover, &mut index, scalar(100.0), near, &mut speed);
        assert_eq!(index, 2, "never past the last phase");
        let mut index = 0;
        let mut speed = scalar(0.25);
        enter_due_phases(&mover, &mut index, scalar(2.0), near, &mut speed);
        assert_eq!(index, 2, "a long tick passes every phase it ended");
    }

    /// M-2 (plan `2026-11-28-missile-movers-b52` D-2): a `Remaining` end is due once the path
    /// left is at most its distance, inclusive, whatever the path flown; consecutive ends pass
    /// together on one check; a positive `Flown` end is never due at the release (M-4).
    #[test]
    fn a_target_relative_end_is_due_once_the_path_left_is_within_it() {
        let mover = MissileMover {
            up_to_range: None,
            phases: vec![
                phase_within(Some(0.5), 0.0, 0.5, 4.0),
                phase_within(None, 0.25, 1.0, 1.0),
                phase(None, 0.5, 2.0, None),
            ],
        };
        let epsilon = SimScalar::from_raw(1);
        let mut index = 0;
        let mut speed = scalar(0.5);
        enter_due_phases(
            &mover,
            &mut index,
            scalar(100.0),
            scalar(4.0) + epsilon,
            &mut speed,
        );
        assert_eq!(
            (index, speed),
            (0, scalar(0.5)),
            "not yet, however far flown"
        );
        enter_due_phases(&mover, &mut index, SimScalar::ZERO, scalar(4.0), &mut speed);
        assert_eq!(
            (index, speed),
            (1, scalar(0.5)),
            "due at 4, the speed carried in"
        );
        enter_due_phases(&mover, &mut index, SimScalar::ZERO, scalar(1.5), &mut speed);
        assert_eq!(index, 1, "the next end is nearer");
        let mut index = 0;
        enter_due_phases(&mover, &mut index, SimScalar::ZERO, scalar(0.5), &mut speed);
        assert_eq!(index, 2, "a release inside both ends passes both");
        let flown = MissileMover {
            up_to_range: None,
            phases: vec![
                phase(Some(0.5), 0.0, 0.5, Some(0.25)),
                phase(None, 0.5, 2.0, None),
            ],
        };
        let mut index = 0;
        enter_due_phases(
            &flown,
            &mut index,
            SimScalar::ZERO,
            SimScalar::ZERO,
            &mut speed,
        );
        assert_eq!(
            index, 0,
            "a positive `Flown` end is never due at the release"
        );
    }

    /// M-2, M-4, M-7: the flight of a mover with a `Remaining` end over a table of paths around
    /// its distance equals the oracle's, a path inside the end starting in the next phase.
    #[test]
    fn a_target_relative_flight_matches_the_oracle() {
        let phases = [
            (Some(0.5), 0.0, 0.5, Some((false, 4.0))),
            (None, 0.75, 2.0, None),
        ];
        let mover = MissileMover {
            up_to_range: None,
            phases: vec![
                phase_within(Some(0.5), 0.0, 0.5, 4.0),
                phase(None, 0.75, 2.0, None),
            ],
        };
        for path in [
            0.25, 0.5, 1.0, 3.5, 3.75, 4.0, 4.25, 4.5, 4.75, 5.0, 6.0, 8.5, 12.25,
        ] {
            assert_eq!(
                flight_ticks(
                    FlightProfile::Mover(&mover, None),
                    scalar(path),
                    SimScalar::ZERO,
                    125
                ),
                oracle(&phases, path),
                "path {path}"
            );
        }
        // Inside the end from the release: the kill phase's integration from the start speed.
        assert_eq!(
            flight_ticks(
                FlightProfile::Mover(&mover, None),
                scalar(3.0),
                SimScalar::ZERO,
                125
            ),
            3
        );
        // Outside it: two ticks at 0.5 bring 5 down to 4; then 0.875, 1.625 and the last 1.5.
        assert_eq!(
            flight_ticks(
                FlightProfile::Mover(&mover, None),
                scalar(5.0),
                SimScalar::ZERO,
                125
            ),
            5
        );
    }

    /// W-4: the first mover whose bound admits the distance, inclusive; none for no movers.
    #[test]
    fn the_first_admitting_band_is_chosen() {
        let band = |bound: Option<f64>| MissileMover {
            up_to_range: bound.map(scalar),
            phases: vec![phase(Some(1.0), 0.0, 1.0, None)],
        };
        let movers = vec![band(Some(1.0)), band(Some(3.0)), band(None)];
        let epsilon = SimScalar::from_raw(1);
        for (distance, expected) in [
            (scalar(-0.5), Some(0)),
            (scalar(1.0), Some(0)),
            (scalar(1.0) + epsilon, Some(1)),
            (scalar(3.0), Some(1)),
            (scalar(3.0) + epsilon, Some(2)),
            (scalar(500.0), Some(2)),
        ] {
            assert_eq!(choose_mover(&movers, distance), expected, "{distance:?}");
        }
        assert_eq!(choose_mover(&[], scalar(1.0)), None);
        assert_eq!(choose_mover(&movers[..2], scalar(4.0)), None);
    }

    /// The flight of a mover never exceeds its lifetime.
    #[test]
    fn a_mover_flight_is_bounded_by_the_lifetime() {
        let mover = MissileMover {
            up_to_range: None,
            phases: vec![phase(Some(0.05), 0.0, 0.05, None)],
        };
        assert_eq!(
            flight_ticks(
                FlightProfile::Mover(&mover, None),
                scalar(40.0),
                SimScalar::ZERO,
                10
            ),
            10
        );
    }

    /// An unbanded throw at `yaw` with horizontal share `horizontal`.
    fn throw(yaw: SimAngle, horizontal: SimScalar) -> ThrowSpec {
        ThrowSpec {
            yaw,
            horizontal,
            yaw_band: None,
            pitch_band: None,
            rise: SimScalar::ZERO,
            gravity: SimScalar::ZERO,
        }
    }

    /// T-2, T-3 (plan `2026-11-27-missile-throws-and-escorts` D-4): a throw tick moves exactly
    /// `step × horizontal` along the heading, whatever the aim point, and leaves the heading;
    /// at 90° from a zero frame that is straight along +y, and at an elevation of 60° the share
    /// is the LUT cosine of 60°.
    #[test]
    fn a_throw_tick_moves_its_share_along_the_heading() {
        let step = scalar(0.5);
        let mut phase = phase(Some(0.5), 0.0, 0.5, Some(2.0));
        phase.throw = Some(throw(SimAngle::DEG_90, SimScalar::ONE));
        let mut heading = SimAngle::DEG_90;
        let moved = displacement(
            &phase,
            None,
            &mut heading,
            SimVec2::new(scalar(7.0), SimScalar::ZERO),
            step,
        );
        assert_eq!(
            moved,
            SimVec2::new(SimScalar::ZERO, step),
            "perpendicular to the bearing"
        );
        assert_eq!(heading, SimAngle::DEG_90, "a throw does not turn");
        let sixty = SimAngle::from_raw(10_923).cos();
        phase.throw = Some(throw(SimAngle::DEG_90, sixty));
        let moved = displacement(
            &phase,
            None,
            &mut heading,
            SimVec2::new(scalar(7.0), SimScalar::ZERO),
            step,
        );
        assert_eq!(moved, SimVec2::new(SimScalar::ZERO, step * sixty));
        assert!(
            (value_f64(step * sixty) - 0.25).abs() < 1e-4,
            "cos 60° is a half"
        );
    }

    fn value_f64(s: SimScalar) -> f64 {
        s.to_f32().into()
    }

    /// T-4 (D-4): a turn-limited guidance tick turns the heading by exactly the rate towards
    /// the aim point, then moves `step` along it; within the rate it snaps onto the bearing; a
    /// guidance phase without a rate homes straight and leaves the heading.
    #[test]
    fn a_turn_limited_tick_turns_by_its_rate() {
        let step = scalar(0.5);
        let rate = SimAngle::from_raw(1_000);
        let mut phase = phase(None, 0.0, 0.5, None);
        phase.turn_rate = Some(rate);
        let mut heading = SimAngle::DEG_90;
        let delta = SimVec2::new(scalar(4.0), SimScalar::ZERO);
        let moved = displacement(&phase, None, &mut heading, delta, step);
        assert_eq!(heading, SimAngle::from_raw(16_384 - 1_000));
        assert_eq!(moved, SimVec2::new(heading.cos(), heading.sin()) * step);
        let mut heading = SimAngle::from_raw(900);
        displacement(&phase, None, &mut heading, delta, step);
        assert_eq!(heading, SimAngle::ZERO, "within the rate it aligns");
        phase.turn_rate = None;
        let mut heading = SimAngle::DEG_90;
        let moved = displacement(&phase, None, &mut heading, delta, step);
        assert_eq!(
            moved,
            SimVec2::new(step, SimScalar::ZERO),
            "today's homing step"
        );
        assert_eq!(heading, SimAngle::DEG_90);
    }

    /// T-6 (D-3): a draw's yaw magnitude lies within the band and both sides occur over 256
    /// words; the pitch band's magnitude gives the horizontal share by its LUT cosine; a throw
    /// without bands keeps its own yaw and share whatever the word; only a banded throw is
    /// found by [`banded_throw`], and a mover steers only with a throw or a turn rate.
    #[test]
    fn a_draw_stays_in_its_bands_on_both_sides() {
        let yaw_band = AngleBand {
            inner: SimAngle::from_raw(11_832),
            outer: SimAngle::from_raw(13_652),
        };
        let pitch_band = AngleBand {
            inner: SimAngle::from_raw(910),
            outer: SimAngle::from_raw(8_192),
        };
        let banded = ThrowSpec {
            yaw_band: Some(yaw_band),
            pitch_band: Some(pitch_band),
            ..throw(SimAngle::ZERO, SimScalar::ONE)
        };
        let (mut left, mut right) = (0, 0);
        let mut word = 0x9E37_79B9_u32;
        for _ in 0..256 {
            word = word.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let drawn = draw_throw(&banded, word);
            let signed = SimAngle::ZERO.diff(drawn.yaw);
            let magnitude = signed.unsigned_abs();
            assert!((11_832..=13_652).contains(&magnitude), "{magnitude}");
            if signed > 0 {
                left += 1;
            } else {
                right += 1;
            }
            let lowest = pitch_band.outer.cos();
            assert!(drawn.horizontal >= lowest && drawn.horizontal <= pitch_band.inner.cos());
        }
        assert!(left > 0 && right > 0, "both sides: {left} / {right}");
        let plain = throw(SimAngle::from_raw(5_000), SimScalar::HALF);
        let drawn = draw_throw(&plain, 0xFFFF_FFFF);
        assert_eq!((drawn.yaw, drawn.horizontal), (plain.yaw, plain.horizontal));
        let mut thrown = phase(Some(0.5), 0.0, 0.5, Some(1.0));
        thrown.throw = Some(plain);
        let guided = phase(None, 0.0, 0.5, None);
        let unbanded = MissileMover {
            up_to_range: None,
            phases: vec![thrown, guided],
        };
        assert!(steers(&unbanded) && banded_throw(&unbanded).is_none());
        thrown.throw = Some(banded);
        let drawing = MissileMover {
            up_to_range: None,
            phases: vec![thrown, guided],
        };
        assert_eq!(banded_throw(&drawing), Some(banded));
        let mut turned = guided;
        turned.turn_rate = Some(SimAngle::from_raw(1));
        assert!(steers(&MissileMover {
            up_to_range: None,
            phases: vec![turned]
        }));
        assert!(!steers(&MissileMover {
            up_to_range: None,
            phases: vec![guided]
        }));
    }

    /// D-3, D-4: entering a throw phase points the heading at the frame plus its yaw (the
    /// draw's for a banded throw); entering a guidance phase leaves the heading.
    #[test]
    fn entering_a_throw_points_the_heading_along_it() {
        let mut first = phase(Some(0.5), 0.0, 0.5, Some(1.0));
        first.throw = Some(throw(SimAngle::from_raw(2_000), SimScalar::ONE));
        let mut second = phase(None, 0.0, 0.5, Some(2.0));
        second.throw = Some(throw(SimAngle::from_raw(60_000), SimScalar::ONE));
        let mover = MissileMover {
            up_to_range: None,
            phases: vec![first, second, phase(None, 0.0, 1.0, None)],
        };
        let mut course = Course::new(SimAngle::from_raw(10_000), None);
        course.aim_throw(&mover, 0);
        assert_eq!(course.heading, SimAngle::from_raw(12_000));
        let (mut index, mut speed) = (0, scalar(0.5));
        course.enter_due_phases(&mover, &mut index, scalar(1.0), scalar(9.0), &mut speed);
        assert_eq!(
            (index, course.heading),
            (1, SimAngle::from_raw(10_000_u16.wrapping_add(60_000)))
        );
        course.enter_due_phases(&mover, &mut index, scalar(2.0), scalar(9.0), &mut speed);
        assert_eq!(index, 2);
        assert_eq!(
            course.heading,
            SimAngle::from_raw(10_000_u16.wrapping_add(60_000)),
            "guidance leaves it"
        );
    }

    /// D-3 step 5: a steering flight towards a still aim point straight ahead whose throw points
    /// at it lands on the same tick as the same mover without the throw (a forward throw of
    /// share 1 flies the homing line), and a sideways throw takes longer.
    #[test]
    fn a_forward_throw_takes_the_homing_flight_and_a_sideways_one_longer() {
        let mut first = phase(Some(0.25), 0.0, 0.25, Some(1.0));
        let plain = MissileMover {
            up_to_range: None,
            phases: vec![first, phase(None, 0.25, 2.0, None)],
        };
        first.throw = Some(throw(SimAngle::ZERO, SimScalar::ONE));
        let forward = MissileMover {
            up_to_range: None,
            phases: vec![first, plain.phases[1]],
        };
        first.throw = Some(throw(SimAngle::DEG_90, SimScalar::ONE));
        let sideways = MissileMover {
            up_to_range: None,
            phases: vec![first, plain.phases[1]],
        };
        for path in [0.5, 1.5, 3.0, 6.0] {
            let path = scalar(path);
            let ticks = |mover: &MissileMover| {
                flight_ticks(FlightProfile::Mover(mover, None), path, scalar(0.25), 125)
            };
            assert_eq!(ticks(&forward), ticks(&plain), "{path:?}");
            // A path the first tick covers lands at once, whichever the line; far off, the
            // detour can fit in the last tick's step.
            assert!(ticks(&sideways) >= ticks(&plain), "{path:?}");
            if path > scalar(0.5) && path < scalar(4.0) {
                assert!(ticks(&sideways) > ticks(&plain), "{path:?}");
            }
        }
    }

    /// A mover of a throw from 0.25 (constant) to `Flown(1.0)` at `yaw` with share `horizontal`,
    /// vertical share `rise` and gravity `gravity` (per tick squared), then guidance at 0.25.
    fn bend_mover(
        yaw: SimAngle,
        horizontal: SimScalar,
        rise: SimScalar,
        gravity: SimScalar,
    ) -> MissileMover {
        let mut first = phase(Some(0.25), 0.0, 0.25, Some(1.0));
        first.throw = Some(ThrowSpec {
            rise,
            gravity,
            ..throw(yaw, horizontal)
        });
        MissileMover {
            up_to_range: None,
            phases: vec![first, phase(None, 0.0, 0.25, None)],
        }
    }

    /// T-14's simulation side (plan `2026-11-27-missile-throws-and-escorts` D-6): a steering
    /// flight's plan names where its path leaves its last throw phase, in the release's frame
    /// (forward +x), exactly: four ticks of 0.25 thrown at 90° end at `(0, 1)`; its height is
    /// the throw's rise per path flown less its fall, `n × step × rise − g × n(n + 1) / 2` over the
    /// `n` throw ticks; the plan's ticks are [`flight_ticks`]'.
    #[test]
    fn a_flight_plan_names_where_its_last_throw_ends() {
        let (rise, gravity) = (scalar(0.5), scalar(0.015_625));
        let mover = bend_mover(SimAngle::DEG_90, SimScalar::ONE, rise, gravity);
        let profile = FlightProfile::Mover(&mover, None);
        let plan = flight_plan(profile, scalar(4.0), scalar(0.25), 125);
        assert_eq!(
            plan.ticks,
            flight_ticks(profile, scalar(4.0), scalar(0.25), 125)
        );
        let n = 4;
        let expected = scalar(0.25) * rise * n - gravity * (n * (n + 1) / 2);
        assert_eq!(
            plan.bend,
            Some(ThrowBend {
                at: SimVec2::new(SimScalar::ZERO, SimScalar::ONE),
                height: expected,
            })
        );
    }

    /// D-6: a banded throw's bend follows its draw: the drawn yaw turns it and the drawn share
    /// shortens it, and its rise is the share's complement `√(1 − h²)` (the pitch drawn upward).
    #[test]
    fn a_drawn_throw_bends_where_its_draw_points() {
        let mut mover = bend_mover(
            SimAngle::ZERO,
            SimScalar::ONE,
            SimScalar::ZERO,
            SimScalar::ZERO,
        );
        if let Some(throw) = mover.phases[0].throw.as_mut() {
            throw.yaw_band = Some(AngleBand {
                inner: SimAngle::DEG_90,
                outer: SimAngle::DEG_90,
            });
            throw.pitch_band = Some(AngleBand {
                inner: SimAngle::from_raw(10_923),
                outer: SimAngle::from_raw(10_923),
            });
        }
        let half = scalar(0.5);
        let draw = crate::entity::ThrowDraw {
            yaw: -SimAngle::DEG_90,
            horizontal: half,
        };
        let plan = flight_plan(
            FlightProfile::Mover(&mover, Some(draw)),
            scalar(4.0),
            scalar(0.25),
            125,
        );
        let bend = plan
            .bend
            .expect("invariant: the throw ends before the landing");
        assert_eq!(
            bend.at,
            SimVec2::new(SimScalar::ZERO, -half),
            "clockwise, half way"
        );
        let rise = (SimScalar::ONE - half * half)
            .sqrt()
            .expect("invariant: 0.75 is positive");
        assert_eq!(bend.height, scalar(0.25) * rise * 4);
    }

    /// D-6: no bend without a throw (a constant missile, a mover that only guides, a mover that
    /// only limits its turn), and none for a missile predicted to land inside its throw.
    #[test]
    fn a_flight_without_a_finished_throw_has_no_bend() {
        let guided = MissileMover {
            up_to_range: None,
            phases: vec![phase(Some(0.25), 0.0, 0.25, None)],
        };
        let mut turning = guided.clone();
        turning.phases[0].turn_rate = Some(SimAngle::from_raw(1_000));
        let thrown = bend_mover(
            SimAngle::ZERO,
            SimScalar::ONE,
            SimScalar::ZERO,
            SimScalar::ZERO,
        );
        for profile in [
            FlightProfile::Constant(scalar(0.25)),
            FlightProfile::Mover(&guided, None),
            FlightProfile::Mover(&turning, None),
        ] {
            assert_eq!(
                flight_plan(profile, scalar(4.0), scalar(0.25), 125).bend,
                None
            );
        }
        let short = flight_plan(
            FlightProfile::Mover(&thrown, None),
            scalar(0.5),
            scalar(0.25),
            125,
        );
        assert_eq!(short.bend, None, "it lands inside its throw");
        let long = flight_plan(
            FlightProfile::Mover(&thrown, None),
            scalar(4.0),
            scalar(0.25),
            125,
        );
        assert_eq!(
            long.bend.map(|bend| bend.at),
            Some(SimVec2::new(SimScalar::ONE, SimScalar::ZERO))
        );
    }
}
