//! Win and loss: who is still in the match, and when it ends.
//!
//! # The rule
//! A player is defeated on the tick they have no structures left. A foundation is a structure,
//! so a player rebuilding is not out. A structure whose row says `ignored_for_defeat` (5.0.14's units
//! without `PreventDefeat`) counts neither here nor as progress below. The last undefeated player wins. The simulation has no
//! teams, so every player is their own side; if the last players fall on the same tick the
//! match is a draw.
//!
//! # Surrender
//! A player may also give the match up with [`UnitOrder::Surrender`](sim_types::UnitOrder), which
//! defeats them on that tick although structures stand. Those and their units stay, as a defeated
//! player's units do, and finish what they were ordered to do; in a larger match what they still
//! mine and make counts as progress, until the others raze it.
//!
//! # Stalemate
//! A match in which nothing can happen any more must still end. It is a draw once no player has
//! made progress for the `draw_ticks` of `match_rules.ron`
//! ([`StalemateRule`](crate::catalog::StalemateRule)), and [`SimWorld::stalemate_countdown`]
//! gives the ticks left during the last `warning_ticks`. Progress of any player starts the wait
//! anew for all. It is, as 5.0.14 words its countdown's way out (core `GameStrings`
//! `UI/WarningTimerPanel_Stalemate_Tooltip`):
//! - income: a worker banks a load;
//! - production: something paid for advances by a tick (a unit, research, morph, warp-in, hangar
//!   member or foundation), so a job that waits for supply or power is none;
//! - destruction: a player's structure falls to damage; one its owner cancels or salvages does not
//!   count.
//!
//! Killing units is no progress, and neither is damage to a structure that still stands: one worker
//! hitting a structure that regenerates, or a survivor chasing another, would never end.
//!
//! # Reveal
//! A player who hides a last structure must not hold up the end either. When a player's last town
//! hall (any structure workers return resources to, a foundation included; exactly 5.0.14's structures
//! with `PreventReveal`) is gone while other
//! structures stand, the wait of `match_rules.ron`'s `reveal_ticks` begins; after it every
//! opponent sees and detects the cells of those structures, whatever is built meanwhile, until
//! the player has a town hall again or begins one. As in `StarCraft` II the reveal shows the
//! structures and not their surroundings. The vision phase reads [`MatchState::revealed`], so
//! orders, weapons, the minimap and every player's view follow without a rule of their own.
//!
//! # Who counts
//! A player takes part once they have owned a structure, so a world of bare armies, a test
//! rig or the Visual Lab, never ends by this rule. A match needs two participants to end,
//! and neutral entities take no part. Only a player who has owned a town hall can be revealed for
//! the want of one.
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

use crate::economy::{GameCommandError, GameCommandReceipt};
use crate::SimWorld;
use std::num::NonZeroU32;

use sim_types::{MatchResult, PlayerId, Tick, MAX_PLAYERS};

/// Authoritative standing of the match.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MatchState {
    /// Current result.
    pub result: MatchResult,
    /// Bit per player slot: has owned a structure at some point.
    pub participants: u8,
    /// Bit per player slot: has lost every structure, or given the match up.
    pub defeated: u8,
    /// Latest tick any player made progress (see the module), or the latest with fewer than two
    /// participants.
    pub last_progress: Tick,
    /// Bit per player slot: has owned a town hall at some point of the match.
    pub hall_owners: u8,
    /// Per player slot: the first tick without a town hall, of a player who had one and has
    /// other structures; `None` for everyone else.
    pub hall_lost: [Option<Tick>; MAX_PLAYERS],
    /// Bit per player slot: structures are shown to every opponent.
    pub revealed: u8,
}

/// Which players own what on the map now, a bit per player slot.
#[derive(Debug, Clone, Copy, Default)]
struct Standing {
    /// Owns a structure that keeps its owner in the match.
    structures: u8,
    /// Owns a town hall, finished or not.
    halls: u8,
}

impl MatchState {
    /// Whether this player has been defeated.
    #[must_use]
    pub const fn is_defeated(&self, player: PlayerId) -> bool {
        player.0 < 8 && self.defeated & (1 << player.0) != 0
    }

    /// Whether this player's structures are shown to every opponent.
    #[must_use]
    pub const fn is_revealed(&self, player: PlayerId) -> bool {
        player.0 < 8 && self.revealed & (1 << player.0) != 0
    }

    /// Brings each player's wait for a new town hall up to date on tick `now` and reveals those
    /// whose wait has reached `reveal_ticks`.
    fn update_reveals(&mut self, standing: Standing, now: Tick, reveal_ticks: Option<NonZeroU32>) {
        self.hall_owners |= standing.halls;
        self.revealed = 0;
        let waiting = self.hall_owners & standing.structures & !standing.halls;
        for (slot, lost) in self.hall_lost.iter_mut().enumerate() {
            let bit = 1 << slot;
            if waiting & bit == 0 {
                *lost = None;
                continue;
            }
            let waited = now.0.saturating_sub(lost.get_or_insert(now).0);
            if reveal_ticks.is_some_and(|ticks| waited >= ticks.get()) {
                self.revealed |= bit;
            }
        }
    }

    /// Notes that some player had income, produced or destroyed a structure on tick `now`.
    pub(crate) const fn note_progress(&mut self, now: u32) {
        self.last_progress = Tick(now);
    }
}

impl SimWorld {
    /// Defeats `player` at their own wish; [`Self::update_match_state`] settles the match at the
    /// end of the tick.
    pub(crate) fn surrender(
        &mut self,
        player: PlayerId,
    ) -> Result<GameCommandReceipt, GameCommandError> {
        let taking_part = player.0 < 8 && self.match_state.participants & (1 << player.0) != 0;
        if !taking_part {
            return Err(GameCommandError::InvalidPlayer(player));
        }
        self.match_state.defeated |= 1 << player.0;
        Ok(GameCommandReceipt::Surrendered)
    }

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

    /// Ticks left until `player`'s structures are revealed for want of a town hall, at least 1;
    /// `None` when the player has one or no structure, once revealed, and after the match.
    #[must_use]
    pub fn reveal_countdown(&self, player: PlayerId) -> Option<u32> {
        let ticks = self.catalog.match_rules().reveal_ticks?.get();
        let state = &self.match_state;
        let lost = (*state.hall_lost.get(usize::from(player.0))?)?;
        if state.result.is_over() || state.is_revealed(player) {
            return None;
        }
        let waited = self.current_tick.saturating_sub(lost.0);
        Some(ticks.saturating_sub(waited).max(1))
    }

    /// Which players own a structure and which a town hall.
    fn standing(&self) -> Standing {
        // PERFORMANCE RATIONALE:
        // Why: This runs every tick, and every entity would otherwise need a catalog lookup.
        // What: Walk only the map's structure registry, which is sorted and small.
        // Trade-off: None for readers; entity lookups stay logarithmic.
        let mut standing = Standing::default();
        for id in self.map.structures().keys() {
            let Some(entity) = self.entities.get(id).filter(|entity| entity.owner.0 < 8) else {
                continue;
            };
            let Ok(archetype) = self.catalog.get(entity.unit_type_id) else {
                continue;
            };
            let bit = 1 << entity.owner.0;
            if !archetype.capabilities.ignored_for_defeat {
                standing.structures |= bit;
            }
            if archetype.capabilities.is_resource_dropoff {
                standing.halls |= bit;
            }
        }
        standing
    }

    /// Records which players still stand and settles the match if only one, or none, does, or if
    /// it has stood still for too long.
    ///
    /// Runs after reaping on every tick. Scenario construction also runs it once, so a match
    /// knows its players from tick zero.
    pub(crate) fn update_match_state(&mut self) {
        let standing = self.standing();
        let rules = self.catalog.match_rules();
        let state = &mut self.match_state;
        if state.result.is_over() {
            return;
        }
        let tick = Tick(self.current_tick);
        state.participants |= standing.structures;
        if state.participants.count_ones() < 2 {
            state.last_progress = tick;
            return;
        }
        state.defeated |= state.participants & !standing.structures;
        state.update_reveals(standing, tick, rules.reveal_ticks);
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
                if rules
                    .stalemate
                    .is_some_and(|rule| waited >= rule.draw_ticks)
                {
                    state.result = MatchResult::Draw { tick };
                }
            }
        }
    }
}
