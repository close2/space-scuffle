//! Win and loss: who is still in the match, and when it ends.
//!
//! # The rule
//! A player is defeated on the tick they have no structures left. A foundation is a structure,
//! so a player rebuilding is not out. The last undefeated player wins. The simulation has no
//! teams, so every player is their own side; if the last players fall on the same tick the
//! match is a draw.
//!
//! # Stalemate
//! A match in which nothing can happen any more must still end. It is a draw once no player has
//! made progress for the `draw_ticks` of `match_rules.ron`
//! ([`StalemateRule`](crate::catalog::StalemateRule)), and [`SimWorld::stalemate_countdown`]
//! gives the ticks left during the last `warning_ticks`. Progress of any player starts the wait
//! anew for all. It is, as in `StarCraft` II:
//! - income: a worker banks a load, or a salvage pays out;
//! - production: something paid for advances by a tick (a unit, research, morph, warp-in, hangar
//!   member or foundation), so a job that waits for supply or power is none;
//! - destruction: a player's structure leaves the map.
//!
//! Killing units is not progress: a lone survivor chasing another would never end.
//!
//! # Who counts
//! A player takes part once they have owned a structure, so a world of bare armies, a test
//! rig or the Visual Lab, never ends by this rule. A match needs two participants to end,
//! and neutral entities take no part.
//!
//! # After the end
//! The world keeps ticking, so projectiles land and the end can be shown, but it refuses every
//! command with [`GameCommandError::MatchOver`](crate::economy::GameCommandError::MatchOver).
//! A defeated player in a larger match likewise loses all command while the others play on.
//! Their remaining units stay and defend themselves.
//!
//! # Invariants
//! - The evaluation reads the map's registered structures after reaping, so every way of
//!   losing a structure, weapon, spell or cancellation, passes through this one check.
//! - The result is set once and never changes, nor do defeats after it.
//! - A stalemate defeats nobody, so a draw whose players are undefeated is a stalemate.
//! - All of this state is authoritative and part of the world checksum.

use crate::SimWorld;
use sim_types::{MatchResult, PlayerId, Tick};

/// Authoritative standing of the match.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MatchState {
    /// Current result.
    pub result: MatchResult,
    /// Bit per player slot: has owned a structure at some point.
    pub participants: u8,
    /// Bit per player slot: has lost every structure.
    pub defeated: u8,
    /// Latest tick any player made progress (see the module), or the latest with fewer than two
    /// participants.
    pub last_progress: Tick,
}

impl MatchState {
    /// Whether this player has been defeated.
    #[must_use]
    pub const fn is_defeated(&self, player: PlayerId) -> bool {
        player.0 < 8 && self.defeated & (1 << player.0) != 0
    }

    /// Notes that some player had income, produced or destroyed a structure on tick `now`.
    pub(crate) const fn note_progress(&mut self, now: u32) {
        self.last_progress = Tick(now);
    }
}

impl SimWorld {
    /// Ticks left until the match is a draw for want of progress, while the warning runs: at
    /// least 1, at most the rule's `warning_ticks`. `None` before the warning, once the match is
    /// over, and without two participants or a stalemate rule.
    #[must_use]
    pub fn stalemate_countdown(&self) -> Option<u32> {
        let rule = self.catalog.match_rules().stalemate?;
        let state = &self.match_state;
        if state.result.is_over() || state.participants.count_ones() < 2 {
            return None;
        }
        let waited = self.current_tick.saturating_sub(state.last_progress.0);
        let left = rule.draw_ticks.saturating_sub(waited).max(1);
        (left <= rule.warning_ticks).then_some(left)
    }

    /// Records which players still stand and settles the match if only one, or none, does, or if
    /// it has stood still for too long.
    ///
    /// Runs after reaping on every tick. Scenario construction also runs it once, so a match
    /// knows its players from tick zero.
    pub(crate) fn update_match_state(&mut self) {
        // PERFORMANCE RATIONALE:
        // Why: This runs every tick, and every entity would otherwise need a catalog lookup.
        // What: Walk only the map's structure registry, which is sorted and small.
        // Trade-off: None for readers; entity lookups stay logarithmic.
        let mut standing = 0_u8;
        for id in self.map.structures().keys() {
            let owner = self.entities.get(id).map(|entity| entity.owner.0);
            if let Some(slot) = owner.filter(|slot| *slot < 8) {
                standing |= 1 << slot;
            }
        }
        let state = &mut self.match_state;
        if state.result.is_over() {
            return;
        }
        let tick = Tick(self.current_tick);
        state.participants |= standing;
        if state.participants.count_ones() < 2 {
            state.last_progress = tick;
            return;
        }
        state.defeated |= state.participants & !standing;
        let undefeated = state.participants & !state.defeated;
        match undefeated.count_ones() {
            0 => state.result = MatchResult::Draw { tick },
            1 => {
                let slot = u8::try_from(undefeated.trailing_zeros()).unwrap_or(u8::MAX);
                state.result = MatchResult::Victory {
                    winner: PlayerId(slot),
                    tick,
                };
            }
            _ => {
                let waited = tick.0.saturating_sub(state.last_progress.0);
                let rule = self.catalog.match_rules().stalemate;
                if rule.is_some_and(|rule| waited >= rule.draw_ticks) {
                    state.result = MatchResult::Draw { tick };
                }
            }
        }
    }
}
