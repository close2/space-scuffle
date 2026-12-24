//! The `cleanroom` section of `assets/catalog/movement_rules.ron`: the product rules of the
//! clean-room movement pipeline (plan `2026-12-20-cleanroom-movement` §5.2, D-1, D-8).
//!
//! # Responsibility
//! Parses and validates the tunables of the clean-room design that are product rules
//! rather than implementation constants: the overlap two moving friends may keep (deviation
//! D-ε1), the slide mobility and per-tick slide cap of an anchored attacker (D-ε3), the
//! steering look-ahead, the retarget period and margin, the rate at which idle flyers spread
//! out (owner answer Q0267), how an idle unit steps aside for a moving friend, and how friends of two
//! groups pass where their ways cross. Every other prototype tunable is a named constant of the pipeline's own
//! modules (plan §5.2, P-0's Amendment 1: `closeUp` and `queueGap` deleted; `follow_gap` and the
//! retarget period and margin are "live but marginal" and become constants, so none of them is a
//! rules field).
//!
//! # How it fits
//! [`MovementRules`](super::MovementRules) carries one [`CleanroomRules`]; the file must write the
//! section. Like every catalog it is not hashed; lockstep peers must load equal files.
//!
//! # Units
//! The file writes lengths in thousandths of a world unit (`_milli`) and fractions in permille,
//! so no float is read (charter §3.1). The accessors convert lengths to [`SimScalar`] world
//! units exactly up to the Q32.32 lattice (rounded toward zero).
//!
//! # Invariants
//! A [`CleanroomRules`] value always has `moving_overlap_permille < 1000` (the shrunk contact
//! radius stays positive), `anchored_slide_mobility_permille ≤ 1000`, a slide cap of at most
//! [`MAX_ANCHORED_SLIDE_MILLI_PER_TICK`], a look-ahead of at least one thousandth of a world
//! unit, an idle flyer spread rate from one thousandth to one fine-grid cell per tick, and positive
//! give-way values.

use crate::error::{SimCoreError, SimResult};
use serde::Deserialize;
use sim_types::{SimAngle, SimScalar};

/// The largest accepted anchored slide per tick, in thousandths of a world unit: one cell of the
/// clean-room fine grid (plan D-6, `1/4` world unit). A larger rotation step could carry an
/// anchored attacker across a fine-grid wall sample in one tick, which the terrain clamp
/// (CR-§3.5) samples on that grid.
pub const MAX_ANCHORED_SLIDE_MILLI_PER_TICK: u16 = 250;

/// The largest accepted moving-friend overlap, in permille of the radius sum (exclusive): at
/// 1000 the shrunk contact radius would be zero.
pub const MAX_MOVING_OVERLAP_PERMILLE: u16 = 1000;

/// The most a mobility may be, in permille: full mobility.
pub const MAX_MOBILITY_PERMILLE: u16 = 1000;

/// The longest accepted retarget period, ticks (10 s).
pub const MAX_RETARGET_PERIOD_TICKS: u16 = 250;

/// The deepest accepted chain of idle units that hand a step on: with the give-way time it bounds
/// how far from a moving unit anything stirs.
pub const MAX_GIVE_WAY_CHAIN: u16 = 8;

/// The longest accepted give-way and refusal times, ticks (10 s).
pub const MAX_GIVE_WAY_TICKS: u16 = 250;

/// The largest accepted least angle of two crossing ways, degrees: at 90 none would cross.
pub const MAX_CROSSING_DEGREES: u16 = 89;

/// The longest accepted way for a hull to come round, thousandths of the body radius: two bodies.
pub const MAX_HULL_TURN_WAY_PERMILLE: u16 = 4000;

/// The largest accepted slack of a walking hull, degrees.
pub const MAX_HULL_SLACK_DEGREES: u16 = 45;

/// Thousandths of a world unit per world unit, the scale of every `_milli` field.
const MILLI_PER_UNIT: i64 = 1000;

/// The product rules of the clean-room pipeline (plan §5.2), validated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CleanroomRules {
    moving_overlap_permille: u16,
    anchored_slide_mobility_permille: u16,
    anchored_slide_milli_per_tick: u16,
    look_ahead_milli: u16,
    retarget_period_ticks: u16,
    retarget_margin_milli: u16,
    air_idle_spread_milli_per_tick: u16,
    give_way_side_permille: u16,
    give_way_chain: u16,
    give_way_ticks: u16,
    give_way_rest_ticks: u16,
    give_way_ahead_ticks: u16,
    give_way_quiet_ticks: u16,
    crossing_least_degrees: u16,
    crossing_ahead_milli: u16,
    crossing_least_ticks: u16,
    crossing_lean_permille: u16,
    hull_turn_way_permille: u16,
    hull_slack_degrees: u16,
    waiting_turn_permille: u16,
}

/// The section as the file writes it; widths wider than the stored ones so that an out-of-range
/// value is a named validation error, not a RON parse error.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CleanroomRulesFile {
    /// D-ε1 (prototype `soft` 0.12): two moving friends may overlap by this many thousandths of
    /// their radius sum.
    pub moving_overlap_permille: u32,
    /// D-ε3 (prototype `nudge` 0.3): the share, in permille, of a friend's push an anchored
    /// attacker takes as rotation about its target.
    pub anchored_slide_mobility_permille: u32,
    /// D-ε3 (prototype cap 0.04 per tick): the most an anchored attacker slides per tick when its
    /// pusher is not anchored, thousandths of a world unit.
    pub anchored_slide_milli_per_tick: u32,
    /// CR-§3.3 (prototype `look` 3.0): the steering look-ahead, thousandths of a world unit.
    pub look_ahead_milli: u32,
    /// CR-§3.2 (prototype `retarget`, every 8 ticks): a ranged unit that has an acquired target
    /// but has not fired yet repeats the target choice every this many ticks. 1 to 250.
    pub retarget_period_ticks: u32,
    /// CR-§3.2 (prototype 0.5, shipped 2): it switches to an equal enemy that is out of reach too
    /// only when that one is at least this much nearer, thousandths of a world unit (edge
    /// distance). An equal enemy in reach that the tie-break puts first is taken at once. 0 to
    /// 65535.
    pub retarget_margin_milli: u32,
    /// Owner answer Q0267 (2026-12-21): the most an idle flyer moves per tick while it spreads
    /// out to its `SeparationRadius` from its idle friends, thousandths of a world unit. 1 to
    /// [`MAX_ANCHORED_SLIDE_MILLI_PER_TICK`] (one fine-grid cell). `StarCraft` II 5.0.14 states the
    /// distance (`SeparationRadius`) but no rate; the rate is a recorded, unsourced value.
    pub air_idle_spread_milli_per_tick: u32,
    /// An idle unit in a moving friend's way steps aside, at this many permille of the friend's
    /// speed. 1 to 1000.
    pub give_way_side_permille: u32,
    /// How many idle units deep the step is handed on through a packed block. 1 to
    /// [`MAX_GIVE_WAY_CHAIN`].
    pub give_way_chain: u32,
    /// Ticks an idle unit gives way before it refuses. 1 to [`MAX_GIVE_WAY_TICKS`].
    pub give_way_ticks: u32,
    /// Ticks it then refuses, and moving friends go round it. 1 to [`MAX_GIVE_WAY_TICKS`].
    pub give_way_rest_ticks: u32,
    /// Ticks of giving way in which it also goes ahead of a friend that touches it; later it only
    /// steps sideways. 1 to [`MAX_GIVE_WAY_TICKS`].
    pub give_way_ahead_ticks: u32,
    /// Ticks without anyone asking it for room before it walks back to its place. 1 to
    /// [`MAX_GIVE_WAY_TICKS`].
    pub give_way_quiet_ticks: u32,
    /// The ways of two friends of different groups cross when they are at least this many whole
    /// degrees from the same and from the opposite direction. 1 to [`MAX_CROSSING_DEGREES`].
    pub crossing_least_degrees: u32,
    /// One of the two makes room for the other once the gap between them is at most this,
    /// thousandths of a world unit. 1 to 65535.
    pub crossing_ahead_milli: u32,
    /// It plans the step for at least this many ticks. 1 to [`MAX_GIVE_WAY_TICKS`].
    pub crossing_least_ticks: u32,
    /// The most it changes its velocity, in permille of its speed, and leans aside, in permille of
    /// what it goes forward. 1 to 1000.
    pub crossing_lean_permille: u32,
    /// The way a walking unit covers while its hull comes round to it, thousandths of its body
    /// radius. 1 to [`MAX_HULL_TURN_WAY_PERMILLE`].
    pub hull_turn_way_permille: u32,
    /// How far a walking unit's hull may stay off its way, whole degrees. 0 to
    /// [`MAX_HULL_SLACK_DEGREES`].
    pub hull_slack_degrees: u32,
    /// The share of what is left to turn that a unit waiting for a place turns per tick towards its
    /// target, permille. 1 to 1000.
    pub waiting_turn_permille: u32,
}

impl CleanroomRules {
    /// The values of plan §5.2, the prototype's: overlap 120 ‰, slide mobility 300 ‰, slide cap
    /// 0.04 world units per tick, look-ahead 3 world units, retarget every 8 ticks; except
    /// that the enemy must be 2 world units nearer, not 0.5, so that no unit turns about between two
    /// enemies it cannot reach yet. The shipped file authors the same
    /// values; this constant exists for tests and tools that build rules in code.
    pub const PROTOTYPE: Self = Self {
        moving_overlap_permille: 120,
        anchored_slide_mobility_permille: 300,
        anchored_slide_milli_per_tick: 40,
        look_ahead_milli: 3000,
        retarget_period_ticks: 8,
        retarget_margin_milli: 2000,
        air_idle_spread_milli_per_tick: 100,
        give_way_side_permille: 1000,
        give_way_chain: 3,
        give_way_ticks: 25,
        give_way_rest_ticks: 50,
        give_way_ahead_ticks: 8,
        give_way_quiet_ticks: 25,
        crossing_least_degrees: 26,
        crossing_ahead_milli: 750,
        crossing_least_ticks: 6,
        crossing_lean_permille: 1000,
        hull_turn_way_permille: 1000,
        hull_slack_degrees: 8,
        waiting_turn_permille: 150,
    };

    /// Validates the section as written.
    ///
    /// # Errors
    /// [`SimCoreError::CatalogInvalidValue`] with definition `cleanroom` naming the first field
    /// out of range: an overlap of 1000 ‰ or more, a mobility above 1000 ‰, a slide cap above
    /// [`MAX_ANCHORED_SLIDE_MILLI_PER_TICK`], a look-ahead of 0 or above `u16::MAX`, a retarget
    /// period of 0 or above [`MAX_RETARGET_PERIOD_TICKS`], a margin above `u16::MAX`, or an idle
    /// flyer spread of 0 or above [`MAX_ANCHORED_SLIDE_MILLI_PER_TICK`].
    pub fn from_file(file: CleanroomRulesFile) -> SimResult<Self> {
        let moving_overlap_permille = bounded(
            file.moving_overlap_permille,
            0,
            MAX_MOVING_OVERLAP_PERMILLE - 1,
            "moving_overlap_permille",
            "must be from 0 to 999 permille",
        )?;
        let anchored_slide_mobility_permille = bounded(
            file.anchored_slide_mobility_permille,
            0,
            MAX_MOBILITY_PERMILLE,
            "anchored_slide_mobility_permille",
            "must be from 0 to 1000 permille",
        )?;
        let anchored_slide_milli_per_tick = bounded(
            file.anchored_slide_milli_per_tick,
            0,
            MAX_ANCHORED_SLIDE_MILLI_PER_TICK,
            "anchored_slide_milli_per_tick",
            "must be from 0 to 250 thousandths of a world unit (one fine-grid cell)",
        )?;
        let look_ahead_milli = bounded(
            file.look_ahead_milli,
            1,
            u16::MAX,
            "look_ahead_milli",
            "must be from 1 to 65535 thousandths of a world unit",
        )?;
        let retarget_period_ticks = bounded(
            file.retarget_period_ticks,
            1,
            MAX_RETARGET_PERIOD_TICKS,
            "retarget_period_ticks",
            "must be from 1 to 250 ticks",
        )?;
        let retarget_margin_milli = bounded(
            file.retarget_margin_milli,
            0,
            u16::MAX,
            "retarget_margin_milli",
            "must be from 0 to 65535 thousandths of a world unit",
        )?;
        let air_idle_spread_milli_per_tick = bounded(
            file.air_idle_spread_milli_per_tick,
            1,
            MAX_ANCHORED_SLIDE_MILLI_PER_TICK,
            "air_idle_spread_milli_per_tick",
            "must be from 1 to 250 thousandths of a world unit (one fine-grid cell)",
        )?;
        let give_way_side_permille = bounded(
            file.give_way_side_permille,
            1,
            MAX_MOBILITY_PERMILLE,
            "give_way_side_permille",
            "must be from 1 to 1000 permille",
        )?;
        let give_way_chain = bounded(
            file.give_way_chain,
            1,
            MAX_GIVE_WAY_CHAIN,
            "give_way_chain",
            "must be from 1 to 8 units",
        )?;
        let give_way_time = |ticks, field| {
            let reason = "must be from 1 to 250 ticks";
            bounded(ticks, 1, MAX_GIVE_WAY_TICKS, field, reason)
        };
        let give_way_ticks = give_way_time(file.give_way_ticks, "give_way_ticks")?;
        let give_way_rest_ticks = give_way_time(file.give_way_rest_ticks, "give_way_rest_ticks")?;
        let give_way_ahead_ticks =
            give_way_time(file.give_way_ahead_ticks, "give_way_ahead_ticks")?;
        let give_way_quiet_ticks =
            give_way_time(file.give_way_quiet_ticks, "give_way_quiet_ticks")?;
        let [crossing_least_degrees, crossing_ahead_milli, crossing_least_ticks, crossing_lean_permille] =
            crossing_values(&file)?;
        let (hull_turn_way_permille, hull_slack_degrees, waiting_turn_permille) =
            hull_values(&file)?;
        Ok(Self {
            moving_overlap_permille,
            anchored_slide_mobility_permille,
            anchored_slide_milli_per_tick,
            look_ahead_milli,
            retarget_period_ticks,
            retarget_margin_milli,
            air_idle_spread_milli_per_tick,
            give_way_side_permille,
            give_way_chain,
            give_way_ticks,
            give_way_rest_ticks,
            give_way_ahead_ticks,
            give_way_quiet_ticks,
            crossing_least_degrees,
            crossing_ahead_milli,
            crossing_least_ticks,
            crossing_lean_permille,
            hull_turn_way_permille,
            hull_slack_degrees,
            waiting_turn_permille,
        })
    }

    /// D-ε1: the overlap two moving friends may keep, permille of their radius sum.
    #[must_use]
    pub const fn moving_overlap_permille(self) -> u16 {
        self.moving_overlap_permille
    }

    /// D-ε3: the share of a friend's push an anchored attacker takes as rotation, permille.
    #[must_use]
    pub const fn anchored_slide_mobility_permille(self) -> u16 {
        self.anchored_slide_mobility_permille
    }

    /// D-ε3: the most an anchored attacker slides per tick, world units per tick.
    #[must_use]
    pub fn anchored_slide_per_tick(self) -> SimScalar {
        milli_to_units(self.anchored_slide_milli_per_tick)
    }

    /// CR-§3.3: the steering look-ahead, world units.
    #[must_use]
    pub fn look_ahead(self) -> SimScalar {
        milli_to_units(self.look_ahead_milli)
    }

    /// CR-§3.2: ticks between two retarget checks of a ranged unit that has not fired yet.
    #[must_use]
    pub const fn retarget_period_ticks(self) -> u16 {
        self.retarget_period_ticks
    }

    /// CR-§3.2: how much nearer (edge distance, world units) another enemy must be to be taken.
    #[must_use]
    pub fn retarget_margin(self) -> SimScalar {
        milli_to_units(self.retarget_margin_milli)
    }

    /// Q0267: the most an idle flyer moves per tick while it spreads out, world units per tick.
    #[must_use]
    pub fn air_idle_spread_per_tick(self) -> SimScalar {
        milli_to_units(self.air_idle_spread_milli_per_tick)
    }

    /// How fast an idle unit steps out of a moving friend's way, as a fraction of that friend's
    /// speed.
    #[must_use]
    pub fn give_way_side(self) -> SimScalar {
        milli_to_units(self.give_way_side_permille)
    }

    /// How many idle units deep such a step is handed on.
    #[must_use]
    pub const fn give_way_chain(self) -> u16 {
        self.give_way_chain
    }

    /// Ticks an idle unit gives way before it refuses.
    #[must_use]
    pub const fn give_way_ticks(self) -> u16 {
        self.give_way_ticks
    }

    /// Ticks it then refuses.
    #[must_use]
    pub const fn give_way_rest_ticks(self) -> u16 {
        self.give_way_rest_ticks
    }

    /// Ticks of giving way in which an idle unit also goes ahead of a friend that touches it.
    #[must_use]
    pub const fn give_way_ahead_ticks(self) -> u16 {
        self.give_way_ahead_ticks
    }

    /// Ticks without anyone asking it for room before it walks back.
    #[must_use]
    pub const fn give_way_quiet_ticks(self) -> u16 {
        self.give_way_quiet_ticks
    }

    /// The least angle between two ways, and between one and the other's reverse, that cross.
    #[must_use]
    pub fn crossing_least_angle(self) -> SimAngle {
        SimAngle::from_degrees(i32::from(self.crossing_least_degrees))
    }

    /// The gap from which a unit makes room for a friend that crosses its way, world units.
    #[must_use]
    pub fn crossing_ahead(self) -> SimScalar {
        milli_to_units(self.crossing_ahead_milli)
    }

    /// The least time it plans that for, ticks.
    #[must_use]
    pub const fn crossing_least_ticks(self) -> u16 {
        self.crossing_least_ticks
    }

    /// The most it changes its velocity, as a part of its speed, and leans aside, as a part of what
    /// it goes forward.
    #[must_use]
    pub fn crossing_lean(self) -> SimScalar {
        milli_to_units(self.crossing_lean_permille)
    }

    /// The way over which a walking unit's hull comes round to it, in radii of its body.
    #[must_use]
    pub fn hull_turn_way(self) -> SimScalar {
        milli_to_units(self.hull_turn_way_permille)
    }

    /// How far a walking unit's hull may stay off its way.
    #[must_use]
    pub fn hull_slack(self) -> SimAngle {
        SimAngle::from_degrees(i32::from(self.hull_slack_degrees))
    }

    /// The share of what is left to turn that a unit waiting for a place turns per tick.
    #[must_use]
    pub fn waiting_turn(self) -> SimScalar {
        milli_to_units(self.waiting_turn_permille)
    }
}

impl TryFrom<CleanroomRulesFile> for CleanroomRules {
    type Error = SimCoreError;

    fn try_from(file: CleanroomRulesFile) -> SimResult<Self> {
        Self::from_file(file)
    }
}

/// The crossing values of `file`, validated: degrees, gap, ticks, lean.
fn crossing_values(file: &CleanroomRulesFile) -> SimResult<[u16; 4]> {
    Ok([
        bounded(
            file.crossing_least_degrees,
            1,
            MAX_CROSSING_DEGREES,
            "crossing_least_degrees",
            "must be from 1 to 89 degrees",
        )?,
        bounded(
            file.crossing_ahead_milli,
            1,
            u16::MAX,
            "crossing_ahead_milli",
            "must be from 1 to 65535 thousandths of a world unit",
        )?,
        bounded(
            file.crossing_least_ticks,
            1,
            MAX_GIVE_WAY_TICKS,
            "crossing_least_ticks",
            "must be from 1 to 250 ticks",
        )?,
        bounded(
            file.crossing_lean_permille,
            1,
            MAX_MOBILITY_PERMILLE,
            "crossing_lean_permille",
            "must be from 1 to 1000 permille",
        )?,
    ])
}

/// The three hull values of `file`, validated: way, slack, waiting turn.
fn hull_values(file: &CleanroomRulesFile) -> SimResult<(u16, u16, u16)> {
    let hull_turn_way_permille = bounded(
        file.hull_turn_way_permille,
        1,
        MAX_HULL_TURN_WAY_PERMILLE,
        "hull_turn_way_permille",
        "must be from 1 to 4000 permille of the body radius",
    )?;
    let hull_slack_degrees = bounded(
        file.hull_slack_degrees,
        0,
        MAX_HULL_SLACK_DEGREES,
        "hull_slack_degrees",
        "must be from 0 to 45 degrees",
    )?;
    let waiting_turn_permille = bounded(
        file.waiting_turn_permille,
        1,
        MAX_MOBILITY_PERMILLE,
        "waiting_turn_permille",
        "must be from 1 to 1000 permille",
    )?;
    Ok((
        hull_turn_way_permille,
        hull_slack_degrees,
        waiting_turn_permille,
    ))
}

/// `value` as a `u16` if it lies in `min..=max`, else the named validation error.
fn bounded(value: u32, min: u16, max: u16, field: &str, reason: &'static str) -> SimResult<u16> {
    u16::try_from(value)
        .ok()
        .filter(|narrow| (min..=max).contains(narrow))
        .ok_or_else(|| SimCoreError::CatalogInvalidValue {
            definition: "cleanroom".to_owned(),
            field: field.to_owned(),
            reason,
        })
}

/// Thousandths of a world unit as world units, rounded toward zero on the Q32.32 lattice.
fn milli_to_units(milli: u16) -> SimScalar {
    // `milli << 32` fits an i64 (16 + 32 bits); the quotient of non-negative values rounds
    // toward zero, which is the only rounding a non-negative integer division has.
    SimScalar::from_raw((i64::from(milli) << 32) / MILLI_PER_UNIT)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file() -> CleanroomRulesFile {
        CleanroomRulesFile {
            moving_overlap_permille: 120,
            anchored_slide_mobility_permille: 300,
            anchored_slide_milli_per_tick: 40,
            look_ahead_milli: 3000,
            retarget_period_ticks: 8,
            retarget_margin_milli: 2000,
            air_idle_spread_milli_per_tick: 100,
            give_way_side_permille: 1000,
            give_way_chain: 3,
            give_way_ticks: 25,
            give_way_rest_ticks: 50,
            give_way_ahead_ticks: 8,
            give_way_quiet_ticks: 25,
            crossing_least_degrees: 26,
            crossing_ahead_milli: 750,
            crossing_least_ticks: 6,
            crossing_lean_permille: 1000,
            hull_turn_way_permille: 1000,
            hull_slack_degrees: 8,
            waiting_turn_permille: 150,
        }
    }

    #[test]
    fn the_prototype_values_validate_and_convert() -> SimResult<()> {
        let rules = CleanroomRules::from_file(file())?;
        assert_eq!(rules, CleanroomRules::PROTOTYPE);
        assert_eq!(rules.moving_overlap_permille(), 120);
        assert_eq!(rules.anchored_slide_mobility_permille(), 300);
        assert_eq!(rules.look_ahead(), SimScalar::from_i32(3));
        assert_eq!(rules.retarget_period_ticks(), 8);
        assert_eq!(rules.retarget_margin(), SimScalar::from_i32(2));
        // 0.1 rounded toward zero on the 2^-32 lattice: floor(0.1 * 2^32) = 429_496_729.
        assert_eq!(rules.air_idle_spread_per_tick().raw(), 429_496_729);
        // 0.04 rounded toward zero on the 2^-32 lattice: floor(0.04 * 2^32) = 171_798_691.
        assert_eq!(rules.anchored_slide_per_tick().raw(), 171_798_691);
        Ok(())
    }

    #[test]
    fn the_air_spread_rate_is_one_to_one_fine_cell_per_tick() {
        // Owner answer Q0267: zero would never spread an idle flock; above one fine-grid cell a
        // spreading flyer could cross a lattice sample in one tick.
        for refused in [0, 251] {
            let result = CleanroomRules::from_file(CleanroomRulesFile {
                air_idle_spread_milli_per_tick: refused,
                ..file()
            });
            assert!(
                matches!(
                    &result,
                    Err(SimCoreError::CatalogInvalidValue { definition, field, .. })
                        if definition == "cleanroom" && field == "air_idle_spread_milli_per_tick"
                ),
                "{refused}: {result:?}"
            );
        }
    }

    #[test]
    fn the_give_way_and_crossing_values_refuse_zero_and_one_past_their_bound() {
        type Set = fn(&mut CleanroomRulesFile, u32);
        let fields: [(&str, u32, Set); 10] = [
            ("give_way_side_permille", 1000, |f, v| {
                f.give_way_side_permille = v;
            }),
            ("give_way_chain", 8, |f, v| f.give_way_chain = v),
            ("give_way_ticks", 250, |f, v| f.give_way_ticks = v),
            ("give_way_rest_ticks", 250, |f, v| f.give_way_rest_ticks = v),
            ("give_way_ahead_ticks", 250, |f, v| {
                f.give_way_ahead_ticks = v;
            }),
            ("give_way_quiet_ticks", 250, |f, v| {
                f.give_way_quiet_ticks = v;
            }),
            ("crossing_least_degrees", 89, |f, v| {
                f.crossing_least_degrees = v;
            }),
            ("crossing_ahead_milli", 65_535, |f, v| {
                f.crossing_ahead_milli = v;
            }),
            ("crossing_least_ticks", 250, |f, v| {
                f.crossing_least_ticks = v;
            }),
            ("crossing_lean_permille", 1000, |f, v| {
                f.crossing_lean_permille = v;
            }),
        ];
        for (named, most, set) in fields {
            for refused in [0, most + 1] {
                let mut written = file();
                set(&mut written, refused);
                let result = CleanroomRules::from_file(written);
                assert!(
                    matches!(
                        &result,
                        Err(SimCoreError::CatalogInvalidValue { field, .. }) if field == named
                    ),
                    "{named} {refused}: {result:?}"
                );
            }
        }
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "test: one entry per field, listed flat"
    )]
    fn every_bound_is_inclusive_and_one_past_it_is_refused() -> SimResult<()> {
        let edges = CleanroomRulesFile {
            moving_overlap_permille: 999,
            anchored_slide_mobility_permille: 1000,
            anchored_slide_milli_per_tick: 250,
            look_ahead_milli: 65_535,
            retarget_period_ticks: 250,
            retarget_margin_milli: 65_535,
            air_idle_spread_milli_per_tick: 250,
            give_way_side_permille: 1000,
            give_way_chain: 8,
            give_way_ticks: 250,
            give_way_rest_ticks: 250,
            give_way_ahead_ticks: 250,
            give_way_quiet_ticks: 250,
            crossing_least_degrees: 89,
            crossing_ahead_milli: 65_535,
            crossing_least_ticks: 250,
            crossing_lean_permille: 1000,
            hull_turn_way_permille: 4000,
            hull_slack_degrees: 45,
            waiting_turn_permille: 1000,
        };
        CleanroomRules::from_file(edges)?;
        let zeros = CleanroomRulesFile {
            moving_overlap_permille: 0,
            anchored_slide_mobility_permille: 0,
            anchored_slide_milli_per_tick: 0,
            look_ahead_milli: 1,
            retarget_period_ticks: 1,
            retarget_margin_milli: 0,
            air_idle_spread_milli_per_tick: 1,
            give_way_side_permille: 1,
            give_way_chain: 1,
            give_way_ticks: 1,
            give_way_rest_ticks: 1,
            give_way_ahead_ticks: 1,
            give_way_quiet_ticks: 1,
            crossing_least_degrees: 1,
            crossing_ahead_milli: 1,
            crossing_least_ticks: 1,
            crossing_lean_permille: 1,
            hull_turn_way_permille: 1,
            hull_slack_degrees: 0,
            waiting_turn_permille: 1,
        };
        assert_eq!(
            CleanroomRules::from_file(zeros)?.anchored_slide_per_tick(),
            SimScalar::ZERO
        );
        let cases: [(&str, CleanroomRulesFile); 8] = [
            (
                "retarget_period_ticks",
                CleanroomRulesFile {
                    retarget_period_ticks: 0,
                    ..file()
                },
            ),
            (
                "retarget_period_ticks",
                CleanroomRulesFile {
                    retarget_period_ticks: 251,
                    ..file()
                },
            ),
            (
                "moving_overlap_permille",
                CleanroomRulesFile {
                    moving_overlap_permille: 1000,
                    ..file()
                },
            ),
            (
                "anchored_slide_mobility_permille",
                CleanroomRulesFile {
                    anchored_slide_mobility_permille: 1001,
                    ..file()
                },
            ),
            (
                "anchored_slide_milli_per_tick",
                CleanroomRulesFile {
                    anchored_slide_milli_per_tick: 251,
                    ..file()
                },
            ),
            (
                "look_ahead_milli",
                CleanroomRulesFile {
                    look_ahead_milli: 0,
                    ..file()
                },
            ),
            (
                "look_ahead_milli",
                CleanroomRulesFile {
                    look_ahead_milli: 65_536,
                    ..file()
                },
            ),
            (
                "moving_overlap_permille",
                CleanroomRulesFile {
                    moving_overlap_permille: u32::MAX,
                    ..file()
                },
            ),
        ];
        for (named, case) in cases {
            let result = CleanroomRules::from_file(case);
            assert!(
                matches!(
                    &result,
                    Err(SimCoreError::CatalogInvalidValue { definition, field, .. })
                        if definition == "cleanroom" && field == named
                ),
                "{named}: {result:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn conversion_rounds_toward_zero() {
        // 1 milli = 2^32 / 1000 = 4_294_967.296 → 4_294_967.
        assert_eq!(milli_to_units(1).raw(), 4_294_967);
        assert_eq!(milli_to_units(1000), SimScalar::ONE);
        assert_eq!(milli_to_units(u16::MAX).raw(), (65_535_i64 << 32) / 1000);
    }
}
