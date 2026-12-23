//! The patience of a plain `Move`: how long a unit keeps an order that brings it no nearer.
//!
//! # Responsibility
//! Owns the count of [`Progress`]: a unit whose way to its goal has not become shorter for
//! [`MOVE_PATIENCE_TICKS`] gives the order up (`RouteOutcomeKind::NoProgress`).
//!
//! # How it fits
//! The tick's travel decision counts one tick with [`Progress::after`] whenever it asks a `Move`
//! its route. A tick on which the unit does not decide (stunned, casting) does not count, and
//! neither does one without a route: its distance is as the crow flies. Nor does a tick on which
//! a barrier that stops the unit can lie on its way (`barrier::may_cross`): that way opens by
//! itself when the barrier ends. An attack-move, a chase, a
//! follow and a task never ask: the owner's answer to Q0089 keeps an attacker queued behind its
//! friends for ever, and the others have rules of their own.
//!
//! # Units
//! Distances are world units along the route, times are ticks (25 per second).
//!
//! # Invariants
//! - What counts is the way left, not whether the unit walks: a queue that moves up now and then
//!   goes on, a unit that paces to and fro before a closed gap does not.
//! - Only the unit's own motion counts. When the way itself changes, the mark moves with it.

use sim_types::{SimScalar, TICKS_PER_SECOND};

use super::fixed::milli;
use super::memory::Progress;

/// Ticks without progress after which a `Move` is given up: ten seconds.
pub const MOVE_PATIENCE_TICKS: u16 = 10 * TICKS_PER_SECOND;

/// How much shorter than its mark the way must be to count as progress, world units: more than a
/// pressed unit trembles, less than a queue moves up by.
pub const PROGRESS_STEP: SimScalar = milli(100);

/// A way that is longer or shorter by more than this from one tick to the next has changed itself
/// (a friend took up or left Hold Position, a structure was seen), world units: no unit walks this
/// far in a tick.
pub const WAY_CHANGED: SimScalar = SimScalar::ONE;

impl Progress {
    /// The count at the first tick of a way `remaining` world units long.
    const fn begin(remaining: SimScalar) -> Self {
        Self {
            mark: remaining,
            last: remaining,
            ticks: 0,
        }
    }

    /// The count one tick after `before` (`None` at the start of an order), with `remaining` world
    /// units of the way left.
    #[must_use]
    pub fn after(before: Option<Self>, remaining: SimScalar) -> Self {
        let Some(before) = before else {
            return Self::begin(remaining);
        };
        let change = remaining - before.last;
        let mark = if change.abs() > WAY_CHANGED {
            before.mark + change
        } else {
            before.mark
        };
        if remaining + PROGRESS_STEP <= mark {
            return Self::begin(remaining);
        }
        Self {
            mark,
            last: remaining,
            ticks: before.ticks.saturating_add(1),
        }
    }

    /// Whether the unit has made no progress for longer than its patience.
    #[must_use]
    pub const fn is_exhausted(self) -> bool {
        self.ticks > MOVE_PATIENCE_TICKS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How many ticks `way` (the distance left on each tick) lasts until the unit gives up.
    fn gives_up_after(way: impl Iterator<Item = SimScalar>) -> Option<usize> {
        let mut progress = None;
        for (tick, remaining) in way.enumerate() {
            let next = Progress::after(progress, remaining);
            if next.is_exhausted() {
                return Some(tick);
            }
            progress = Some(next);
        }
        None
    }

    #[test]
    fn a_unit_that_stands_or_paces_gives_up_and_one_that_creeps_does_not() {
        let patience = usize::from(MOVE_PATIENCE_TICKS);
        let stands = std::iter::repeat_n(milli(5_000), 1_000);
        assert_eq!(gives_up_after(stands), Some(patience + 1));
        let paces = (0..1_000).map(|tick| milli(5_000 + 40 * (tick % 20)));
        assert_eq!(gives_up_after(paces), Some(patience + 1));
        // A thousandth of a world unit a tick: a tenth of a unit in a hundred ticks.
        let creeps = (0..4_000).map(|tick| milli(5_000 - tick));
        assert_eq!(gives_up_after(creeps), None);
    }

    #[test]
    fn a_way_that_changes_is_neither_progress_nor_the_want_of_it() {
        let patience = usize::from(MOVE_PATIENCE_TICKS);
        // A gap that opens and closes for ever before a unit that stands.
        let flickers = (0..1_000).map(|tick| milli(if tick % 50 < 25 { 5_000 } else { 30_000 }));
        assert_eq!(gives_up_after(flickers), Some(patience + 1));
        // The way becomes 25 units longer, and the unit walks it at 0.06 units a tick.
        let detour = (0..400).map(|tick| {
            milli(if tick < 100 {
                5_000
            } else {
                30_000 - 60 * (tick - 100)
            })
        });
        assert_eq!(gives_up_after(detour), None);
    }
}
