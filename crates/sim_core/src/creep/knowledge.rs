//! What each player knows of creep (plan `2026-12-02-creep` D-12, §4, WP7): the creep it saw,
//! kept as last seen where it no longer sees.
//!
//! # Responsibility
//! [`RememberedCreep`] holds, per player, one bit per map cell: whether that player knows of
//! creep there. Once per tick, after the last phase that changes the world
//! ([`SimWorld::update_remembered_creep`], beside `update_remembered_structures`), each player's
//! bits take the true creep wherever its vision map shows the cell `Visible` and keep their
//! value everywhere else:
//! `known = (known & !visible) | (creep & visible)`, a word at a time. A cell never seen is
//! never set, since only visible cells are written. [`SimWorld::write_player_view`] publishes
//! the viewer's bits as `PlayerView::creep`, with `PlayerView::creep_revision`, which changes
//! exactly when those bits do.
//!
//! # How it fits
//! The fog presentation plan and the client's creep drawing (WP8) read `PlayerView::creep`,
//! never `RenderSnapshot`, so no player sees creep it has not seen (plan §4). The creep is
//! neutral: a player's own creep and an enemy's are remembered alike.
//!
//! # Invariants
//! - Presentation only: nothing here is hashed, consumes randomness or is read by a tick
//!   decision, so keeping it cannot move a checksum.
//! - A player's bits are a subset of its explored cells, and equal the true creep on its
//!   visible cells after every tick.
//! - A world whose creep never existed does no work here beyond one comparison per tick, and
//!   its views carry no creep and keep their serialized bytes.
//! - Held in [`super::CreepWorld`] beside the hashed state but never encoded by its checksum.
//! - The buffers are sized once per map; refreshing them and publishing a view allocate nothing
//!   in steady state (the view's vector keeps its capacity).

use crate::world::SimWorld;
use sim_types::{PerPlayer, PlayerId, PlayerView, VisibilityState};

/// One player's knowledge of creep.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct KnownCreep {
    /// Bit `i % 64` of word `i / 64` is set when the player knows of creep on row-major cell
    /// `i`; the field's layout. Empty until the player first sees creep.
    words: Vec<u64>,
    /// Changes exactly when `words` does: one more for every tick that changed a bit.
    revision: u64,
    /// Whether any bit is set.
    any: bool,
}

/// Every player's knowledge of creep (D-12): unhashed presentation state.
#[derive(Debug, Clone, Default)]
pub(crate) struct RememberedCreep {
    players: PerPlayer<KnownCreep>,
}

impl RememberedCreep {
    /// `viewer`'s known creep words and revision, if it knows of any creep.
    fn known(&self, viewer: PlayerId) -> Option<&KnownCreep> {
        self.players.get(viewer).filter(|known| known.any)
    }
}

/// Folds one player's sight into its knowledge: on each visible cell the true creep, elsewhere
/// the knowledge as it was. `states` is the player's row-major vision map and `creep` the true
/// creep words, both over the same cells. Returns whether a bit changed.
// PERFORMANCE RATIONALE:
// Why: Every player's knowledge is refreshed every tick over the whole map.
// What: The visibility of 64 cells is packed into a mask and merged into one word with two bit
//       operations; nothing is allocated once the words exist.
// Trade-off: A byte read per cell to pack the mask, instead of a visibility bitset kept by the
//            vision phase, which would change the vision map's layout for this one reader.
fn fold_sight(known: &mut KnownCreep, states: &[VisibilityState], creep: &[u64]) -> bool {
    if known.words.len() != creep.len() {
        known.words.clear();
        known.words.resize(creep.len(), 0);
    }
    let mut changed = false;
    let mut any = false;
    for ((word, &truth), cells) in known.words.iter_mut().zip(creep).zip(states.chunks(64)) {
        let mut visible = 0_u64;
        for (bit, state) in cells.iter().enumerate() {
            if *state == VisibilityState::Visible {
                visible |= 1 << bit;
            }
        }
        let next = (*word & !visible) | (truth & visible);
        changed |= next != *word;
        any |= next != 0;
        *word = next;
    }
    known.any = any;
    changed
}

impl SimWorld {
    /// Refreshes every player's knowledge of creep from its vision map and the true creep (see
    /// the module docs). Skipped while no creep exists and no player knows of any.
    pub(crate) fn update_remembered_creep(&mut self) {
        let creep = &mut *self.creep;
        let truth = creep.field.words();
        let remembered = &mut creep.remembered;
        let none_known = remembered.players.iter().all(|known| !known.any);
        if none_known && truth.iter().all(|&word| word == 0) {
            return;
        }
        for (slot, known) in remembered.players.enumerate_mut() {
            if fold_sight(known, self.vision_maps[slot].states(), truth) {
                known.revision = known.revision.wrapping_add(1);
            }
        }
    }

    /// Fills `out.creep` and `out.creep_revision` with what `viewer` knows of creep (D-12):
    /// both empty and zero when it knows of none.
    pub(crate) fn record_known_creep(&self, viewer: PlayerId, out: &mut PlayerView) {
        if let Some(known) = self.creep.remembered.known(viewer) {
            out.creep.extend_from_slice(&known.words);
            out.creep_revision = known.revision;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{fold_sight, KnownCreep};
    use sim_types::VisibilityState::{Fogged, Unexplored, Visible};

    #[test]
    fn sight_writes_the_truth_and_fog_keeps_the_last_seen() {
        let mut known = KnownCreep::default();
        let creep = [0b1111_u64];
        let states = [Visible, Visible, Fogged, Unexplored];
        assert!(fold_sight(&mut known, &states, &creep));
        assert_eq!(known.words, [0b0011]);
        assert!(known.any);
        // The creep recedes everywhere; the fogged and unexplored cells were never known.
        assert!(!fold_sight(&mut known, &[Fogged; 4], &[0]));
        assert_eq!(known.words, [0b0011], "fogged creep stays as last seen");
        assert!(fold_sight(
            &mut known,
            &[Visible, Fogged, Fogged, Fogged],
            &[0]
        ));
        assert_eq!(known.words, [0b0010], "a cell seen again shows the truth");
        assert!(fold_sight(
            &mut known,
            &[Fogged, Visible, Fogged, Fogged],
            &[0]
        ));
        assert!(!known.any);
    }

    proptest::proptest! {
        /// CR-11 (D-12): over any sequence of sight and truth, each known bit equals the truth
        /// at the last tick its cell was visible, and is clear for a cell never visible; the
        /// revision moves exactly on the ticks a bit changed.
        #[test]
        fn knowledge_is_the_truth_at_last_sight(
            ticks in proptest::collection::vec(
                (proptest::collection::vec(0_u8..3, 70), proptest::collection::vec(proptest::bool::ANY, 70)),
                1..12,
            ),
        ) {
            let mut known = KnownCreep::default();
            let mut model: Vec<Option<bool>> = vec![None; 70];
            for (sight, truth) in &ticks {
                let states: Vec<_> = sight
                    .iter()
                    .map(|&s| match s {
                        0 => Unexplored,
                        1 => Fogged,
                        _ => Visible,
                    })
                    .collect();
                let mut words = [0_u64; 2];
                for (cell, &creep) in truth.iter().enumerate() {
                    if creep {
                        words[cell / 64] |= 1 << (cell % 64);
                    }
                }
                // An empty record reads as all clear.
                let mut before = known.words.clone();
                before.resize(2, 0);
                let changed = fold_sight(&mut known, &states, &words);
                for (cell, state) in states.iter().enumerate() {
                    if *state == Visible {
                        model[cell] = Some(truth[cell]);
                    }
                }
                for (cell, expected) in model.iter().enumerate() {
                    let bit = known.words[cell / 64] & (1 << (cell % 64)) != 0;
                    proptest::prop_assert_eq!(bit, expected.unwrap_or(false), "cell {}", cell);
                }
                proptest::prop_assert_eq!(changed, before != known.words);
                proptest::prop_assert_eq!(known.any, known.words.iter().any(|&w| w != 0));
            }
        }
    }

    #[test]
    fn the_words_follow_the_field_across_word_boundaries() {
        let mut known = KnownCreep::default();
        let mut states = vec![Fogged; 130];
        states[64] = Visible;
        states[129] = Visible;
        let creep = [u64::MAX, 0b1, 0b11];
        assert!(fold_sight(&mut known, &states, &creep));
        assert_eq!(known.words, [0, 0b1, 0b10]);
    }
}
