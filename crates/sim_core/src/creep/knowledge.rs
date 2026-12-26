//! What each player knows of creep (plan `2026-12-02-creep` D-12, §4, WP7): the creep it saw,
//! kept as last seen where it no longer sees.
//!
//! # Responsibility
//! [`RememberedCreep`] holds, per player, one bit per map cell: whether that player knows of
//! creep there. Once per tick, after the last phase that changes the world
//! ([`SimWorld::update_remembered_creep`], beside `update_remembered_structures`), each player's
//! bits take the true creep wherever its vision map shows the cell `Visible` and keep their
//! value everywhere else (a world built from a scenario starts with the same fold on the sight of
//! its starting units, `SimWorld::remember_opening`, so the view of tick 0 has the start creep):
//! `known = (known & !visible) | (creep & visible)`, a word at a time. A cell never seen is
//! never set, since only visible cells are written. [`SimWorld::write_player_view`] publishes
//! the viewer's bits as `PlayerView::creep`, with `PlayerView::creep_revision`, which changes
//! exactly when those bits or their split by faction do.
//!
//! # Per faction (plan `2026-12-16-per-faction-creep` D-4)
//! The known creep is also kept split by the faction whose look each cell is drawn with (the
//! world's [`super::attribution::CreepAttribution`]), folded by the same formula per faction:
//! `known_f = (known_f & !visible) | (truth_f & visible)`. A fogged cell keeps the faction it
//! had when last seen, and a cell that changes faction in fog does not change for the viewer, so
//! nothing leaks. While the battle has had creep of one faction only, that faction's bitset is
//! the union itself: the split is not stored, and the view publishes the union under that
//! faction. When a second faction's creep first exists, the union is copied into the first
//! faction's bitset and the fold runs per faction from then on. The view lists only factions
//! with a known cell, so no player learns of a faction's creep it has not seen.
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
use sim_types::{FactionId, PerPlayer, PlayerId, PlayerView, VisibilityState};

/// One player's knowledge of creep.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct KnownCreep {
    /// Bit `i % 64` of word `i / 64` is set when the player knows of creep on row-major cell
    /// `i`; the field's layout. Empty until the player first sees creep.
    words: Vec<u64>,
    /// Changes exactly when `words` or `factions` does: one more for every tick that changed a
    /// bit.
    revision: u64,
    /// Whether any bit is set.
    any: bool,
    /// The one faction the truth has had creep of, while it has had one; `words` is its bitset.
    sole: Option<FactionId>,
    /// Once the truth has had creep of two or more factions, the known creep split by faction,
    /// in the truth's order (by faction), each in `words`' layout; empty before.
    factions: Vec<(FactionId, Vec<u64>)>,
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

/// The visibility of the 64 cells `cells` as a mask: bit `i` set when cell `i` is `Visible`.
fn visible_mask(cells: &[VisibilityState]) -> u64 {
    let mut visible = 0_u64;
    for (bit, state) in cells.iter().enumerate() {
        if *state == VisibilityState::Visible {
            visible |= 1 << bit;
        }
    }
    visible
}

/// Folds one player's sight into its knowledge: on each visible cell the true creep, elsewhere
/// the knowledge as it was, for the union and, once the truth has two creep factions, for each
/// faction's bitset. `states` is the player's row-major vision map, `creep` the true creep words
/// and `truth` the true creep split by faction (the attribution's bitsets), all over the same
/// cells. Returns whether a bit changed.
// PERFORMANCE RATIONALE:
// Why: Every player's knowledge is refreshed every tick over the whole map.
// What: The visibility of 64 cells is packed into a mask and merged into one word with two bit
//       operations, for the union and for each faction's bitset; nothing is allocated once the
//       words exist, and a battle with one creep faction folds only the union.
// Trade-off: A byte read per cell to pack the mask, instead of a visibility bitset kept by the
//            vision phase, which would change the vision map's layout for this one reader.
fn fold_sight(
    known: &mut KnownCreep,
    states: &[VisibilityState],
    creep: &[u64],
    truth: &[(FactionId, Vec<u64>)],
) -> bool {
    if known.words.len() != creep.len() {
        known.words.clear();
        known.words.resize(creep.len(), 0);
    }
    let mut changed = split_by_faction(known, truth, creep.len());
    let mut any = false;
    for (index, ((word, &fact), cells)) in known
        .words
        .iter_mut()
        .zip(creep)
        .zip(states.chunks(64))
        .enumerate()
    {
        let visible = visible_mask(cells);
        let next = (*word & !visible) | (fact & visible);
        changed |= next != *word;
        any |= next != 0;
        *word = next;
        for ((_, bits), (_, facts)) in known.factions.iter_mut().zip(truth) {
            if let (Some(bit), Some(&fact)) = (bits.get_mut(index), facts.get(index)) {
                let next = (*bit & !visible) | (fact & visible);
                changed |= next != *bit;
                *bit = next;
            }
        }
    }
    known.any = any;
    changed
}

/// Brings `known`'s split by faction in step with the truth's factions: while the truth has had
/// one faction, that faction is `sole` and nothing is split; from the second on, `factions`
/// lists every truth faction in its order, the union copied into the former sole faction's
/// bitset when the split starts. Returns whether a bitset was added (a published change only
/// when it holds known cells, which only the copied union does).
fn split_by_faction(known: &mut KnownCreep, truth: &[(FactionId, Vec<u64>)], words: usize) -> bool {
    match truth {
        [] => false,
        [(only, _)] => {
            known.sole = Some(*only);
            false
        }
        _ if known.factions.len() == truth.len()
            && known
                .factions
                .iter()
                .zip(truth)
                .all(|((a, _), (b, _))| a == b) =>
        {
            false
        }
        _ => {
            let mut changed = false;
            for (faction, _) in truth {
                if let Err(index) = known.factions.binary_search_by_key(faction, |(f, _)| *f) {
                    let bits = if known.sole == Some(*faction) {
                        changed = true;
                        known.words.clone()
                    } else {
                        vec![0; words]
                    };
                    known.factions.insert(index, (*faction, bits));
                }
            }
            known.sole = None;
            changed
        }
    }
}

impl SimWorld {
    /// Refreshes every player's knowledge of creep from its vision map and the true creep (see
    /// the module docs). Skipped while no creep exists and no player knows of any.
    pub(crate) fn update_remembered_creep(&mut self) {
        let creep = &mut *self.creep;
        let truth = creep.field.words();
        let factions = creep.attribution.factions();
        let remembered = &mut creep.remembered;
        let none_known = remembered.players.iter().all(|known| !known.any);
        if none_known && truth.iter().all(|&word| word == 0) {
            return;
        }
        for (slot, known) in remembered.players.enumerate_mut() {
            if fold_sight(known, self.vision_maps[slot].states(), truth, factions) {
                known.revision = known.revision.wrapping_add(1);
            }
        }
    }

    /// Fills `out.creep` and `out.creep_revision` with what `viewer` knows of creep (D-12), and
    /// `out.creep_faction_ids` and `out.creep_by_faction` with its split by faction (plan
    /// `2026-12-16-per-faction-creep` D-4), listing only factions with a known cell: all empty
    /// and zero when it knows of none.
    pub(crate) fn record_known_creep(&self, viewer: PlayerId, out: &mut PlayerView) {
        let Some(known) = self.creep.remembered.known(viewer) else {
            return;
        };
        out.creep.extend_from_slice(&known.words);
        out.creep_revision = known.revision;
        if let Some(sole) = known.sole {
            out.creep_faction_ids.push(sole);
            out.creep_by_faction.extend_from_slice(&known.words);
        }
        for (faction, bits) in &known.factions {
            if bits.iter().any(|&word| word != 0) {
                out.creep_faction_ids.push(*faction);
                out.creep_by_faction.extend_from_slice(bits);
            }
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
        assert!(fold_sight(&mut known, &states, &creep, &[]));
        assert_eq!(known.words, [0b0011]);
        assert!(known.any);
        // The creep recedes everywhere; the fogged and unexplored cells were never known.
        assert!(!fold_sight(&mut known, &[Fogged; 4], &[0], &[]));
        assert_eq!(known.words, [0b0011], "fogged creep stays as last seen");
        assert!(fold_sight(
            &mut known,
            &[Visible, Fogged, Fogged, Fogged],
            &[0],
            &[]
        ));
        assert_eq!(known.words, [0b0010], "a cell seen again shows the truth");
        assert!(fold_sight(
            &mut known,
            &[Fogged, Visible, Fogged, Fogged],
            &[0],
            &[]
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
                let changed = fold_sight(&mut known, &states, &words, &[]);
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
        assert!(fold_sight(&mut known, &states, &creep, &[]));
        assert_eq!(known.words, [0, 0b1, 0b10]);
    }

    #[test]
    fn the_split_starts_from_the_union_and_a_fogged_cell_keeps_its_faction() {
        use sim_types::FactionId;
        let (a, b) = (FactionId(2), FactionId(3));
        let mut known = KnownCreep::default();
        // One faction: the union is its bitset, nothing is split.
        assert!(fold_sight(
            &mut known,
            &[Visible, Visible, Fogged],
            &[0b011],
            &[(a, vec![0b011])]
        ));
        assert_eq!(known.sole, Some(a));
        assert_eq!(known.factions.len(), 0);
        // B's creep appears in fog and takes cell 1 in fog: nothing seen changes but the split.
        let truth = [(a, vec![0b001]), (b, vec![0b110])];
        assert!(fold_sight(
            &mut known,
            &[Visible, Fogged, Fogged],
            &[0b111],
            &truth
        ));
        assert_eq!(known.words, [0b011], "only the seen creep is known");
        assert_eq!(
            known.factions,
            vec![(a, vec![0b011]), (b, vec![0])],
            "cell 1 stays A's"
        );
        assert_eq!(known.sole, None);
        // Seen again, cell 1 takes the truth.
        assert!(fold_sight(
            &mut known,
            &[Fogged, Visible, Fogged],
            &[0b111],
            &truth
        ));
        assert_eq!(known.factions, vec![(a, vec![0b001]), (b, vec![0b010])]);
        assert!(!fold_sight(
            &mut known,
            &[Fogged, Visible, Fogged],
            &[0b111],
            &truth
        ));
    }
}
