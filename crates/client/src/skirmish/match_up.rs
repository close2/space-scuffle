//! From the choices on the setup screen to a match definition.
//!
//! # Responsibility
//! Owns [`MatchUp`], the two sides, the opponent's strength and the map of one skirmish, the scenario it stands for
//! ([`MatchUp::scenario`]) and the seed of each match ([`fresh_seed`]).
//!
//! # Invariants
//! - The scenario is the one a file under `assets/scenarios/` would hold, so a match built here
//!   can be written out ([`replay_text`]) and started again with `--skirmish --scenario`.
//! - [`MatchUp::player`] is the session's local player. [`MatchUp::new`] gives it the map's lowest
//!   start slot and the opponent the next.
//! - The scenario lists its players by slot, whichever of them is local, so every machine of a
//!   match builds the same world; it names the local player only where that is not the lowest.
//! - The opponent's slot is computer-controlled by the script of its start loadout, found by the
//!   file name `assets/opponents/<loadout slug>.ron`, at the chosen level, which the scenario always
//!   names, so a logged match does not change with the levels file's default.
//! - The seed is drawn outside the simulation, which only ever reads it from the scenario.

use std::hash::{BuildHasher, Hasher, RandomState};
use std::path::{Path, PathBuf};

use opponent::OpponentSlot;
use sim_core::scenario::{PlayerSetup, SCENARIO_FORMAT_VERSION};

use super::content::MapChoice;
use crate::runtime_battle::BattleScenarioFile;

/// Directory of the opponents' scripts, relative to the assets root.
const SCRIPTS_DIRECTORY: &str = "opponents";

/// The two sides, the opponent's strength and the map of one skirmish.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchUp {
    /// Map path relative to the assets root.
    pub map: PathBuf,
    /// The local player's slot and start loadout.
    pub player: PlayerSetup,
    /// The opponent's slot and start loadout.
    pub opponent: PlayerSetup,
    /// Slug of the strength level the computer plays at.
    pub level: String,
}

impl MatchUp {
    /// Places `own_loadout` and `opponent_loadout`, the latter played at `level`, on the first two
    /// start positions of `map`, or `None` if it has fewer.
    #[must_use]
    pub fn new(
        map: &MapChoice,
        own_loadout: &str,
        opponent_loadout: &str,
        level: &str,
    ) -> Option<Self> {
        let [own_slot, opponent_slot, ..] = map.start_slots[..] else {
            return None;
        };
        let side = |player_slot, loadout_slug: &str| PlayerSetup {
            player_slot,
            loadout_slug: loadout_slug.to_owned(),
        };
        Some(Self {
            map: map.path.clone(),
            player: side(own_slot, own_loadout),
            opponent: side(opponent_slot, opponent_loadout),
            level: level.to_owned(),
        })
    }

    /// The scenario of one match of this match-up, played from `seed`.
    #[must_use]
    pub fn scenario(&self, seed: u64) -> BattleScenarioFile {
        let own = self.player.player_slot;
        let mut players = vec![self.player.clone(), self.opponent.clone()];
        players.sort_by_key(|side| side.player_slot);
        BattleScenarioFile {
            format_version: SCENARIO_FORMAT_VERSION,
            map: self.map.clone(),
            seed,
            players,
            initial_orders: Vec::new(),
            opponents: vec![self.computer_opponent()],
            local_player: (own > self.opponent.player_slot).then_some(own),
        }
    }

    /// Marks the opponent's slot as played by the computer, with its loadout's script.
    fn computer_opponent(&self) -> OpponentSlot {
        let PlayerSetup {
            player_slot,
            loadout_slug,
        } = &self.opponent;
        OpponentSlot {
            player_slot: *player_slot,
            script: Path::new(SCRIPTS_DIRECTORY).join(format!("{loadout_slug}.ron")),
            level: Some(self.level.clone()),
        }
    }
}

/// A seed no earlier match was asked to use, from the operating system's randomness.
///
/// [`RandomState`] is the standard library's only source of it; every instance is keyed anew.
#[must_use]
pub fn fresh_seed() -> u64 {
    RandomState::new().build_hasher().finish()
}

/// `scenario` as the one-line text of a scenario file, for the log.
///
/// # Errors
/// Propagates a serialization failure.
pub fn replay_text(scenario: &BattleScenarioFile) -> Result<String, ron::Error> {
    ron::to_string(scenario)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(start_slots: &[u8]) -> MapChoice {
        MapChoice {
            path: "maps/any.scmap.ron".into(),
            title: String::new(),
            description: String::new(),
            theme: "theme".into(),
            size: (64, 64),
            start_slots: start_slots.to_vec(),
        }
    }

    #[test]
    fn a_player_on_the_higher_slot_is_named_and_the_players_stay_in_slot_order(
    ) -> Result<(), &'static str> {
        let mut match_up =
            MatchUp::new(&map(&[0, 1]), "own", "other", "strong").ok_or("two starts")?;
        std::mem::swap(
            &mut match_up.player.player_slot,
            &mut match_up.opponent.player_slot,
        );
        let scenario = match_up.scenario(3);
        let slots: Vec<u8> = scenario
            .players
            .iter()
            .map(|side| side.player_slot)
            .collect();
        assert_eq!(slots, [0, 1]);
        assert_eq!(scenario.local_player, Some(1));
        assert_eq!(scenario.local_player_id(), Some(sim_types::PlayerId(1)));
        Ok(())
    }

    #[test]
    fn the_player_takes_the_first_start_and_the_opponent_the_second() {
        let match_up = MatchUp::new(&map(&[2, 5, 7]), "own", "other", "strong");
        let scenario = match_up.map(|match_up| match_up.scenario(9));
        assert_eq!(
            scenario,
            Some(BattleScenarioFile {
                format_version: 1,
                map: "maps/any.scmap.ron".into(),
                seed: 9,
                players: vec![
                    PlayerSetup {
                        player_slot: 2,
                        loadout_slug: "own".into(),
                    },
                    PlayerSetup {
                        player_slot: 5,
                        loadout_slug: "other".into(),
                    },
                ],
                initial_orders: Vec::new(),
                opponents: vec![OpponentSlot {
                    player_slot: 5,
                    script: "opponents/other.ron".into(),
                    level: Some("strong".into()),
                }],
                local_player: None,
            })
        );
    }

    #[test]
    fn a_map_with_one_start_makes_no_match() {
        assert_eq!(MatchUp::new(&map(&[0]), "own", "other", "strong"), None);
    }

    #[test]
    fn the_logged_text_reads_back_as_the_same_scenario() -> Result<(), Box<dyn std::error::Error>> {
        let match_up = MatchUp::new(&map(&[0, 1]), "own", "other", "strong").ok_or("two starts")?;
        // The largest seed must survive the text format.
        let scenario = match_up.scenario(u64::MAX);
        let read: BattleScenarioFile = ron::from_str(&replay_text(&scenario)?)?;
        assert_eq!(read, scenario);
        Ok(())
    }

    #[test]
    fn seeds_differ_from_match_to_match() {
        let seeds: std::collections::BTreeSet<u64> = (0..64).map(|_| fresh_seed()).collect();
        assert_eq!(seeds.len(), 64);
    }
}
