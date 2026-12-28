//! Strength levels: how well an opponent plays any script.
//!
//! # Responsibility
//! [`LevelSet`] is the RON schema of `assets/opponents/levels.ron`; [`Level::adjust`] slows a
//! resolved [`Strategy`] down to one of its levels.
//!
//! # How it fits
//! A scenario's `OpponentSlot` may name a level, and one without gets the file's default. The
//! library applies it while loading, so the brain knows nothing of levels. A setup screen offers
//! [`LevelSet::first_game`] first and shows each level's description.
//!
//! # Invariants
//! - A level only withholds: fewer workers, smaller and later waves, slower answers, no
//!   abilities. None gives
//!   resources, sight or anything else a player at the same script would not have.

use crate::error::OpponentError;
use crate::script::Strategy;
use serde::{Deserialize, Serialize};
use sim_types::Supply;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// The levels file, relative to the assets root.
pub const LEVELS_FILE: &str = "opponents/levels.ron";

/// The levels schema version this build reads.
pub const LEVELS_FORMAT_VERSION: u32 = 2;

/// Every level an opponent can play at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LevelSet {
    /// Schema version.
    pub format_version: u32,
    /// Slug of the level played when none is named.
    default: String,
    /// Slug of the level offered first to a player who has not picked one.
    first_game: String,
    /// The levels, weakest first.
    levels: Vec<Level>,
}

/// One strength level. Percentages are of what the script says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Level {
    /// The name a scenario file uses.
    pub slug: String,
    /// The name shown to a player.
    pub display_name: String,
    /// One line that tells a player whom the level suits; not blank.
    pub description: String,
    /// Workers kept, in per cent of the script's, of those at which it pauses for the army and of
    /// what the bases can employ; 1 to 100.
    pub workers_percent: u32,
    /// The same for single start loadouts, by slug, whose scripts would else play this level
    /// stronger or weaker than the others do.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub workers_percent_of: BTreeMap<String, u32>,
    /// Ticks between two decisions, in per cent; at least 100.
    pub decision_percent: u32,
    /// Ticks an enemy near a base, or a stronger enemy before a wave, must have been in sight
    /// before the army answers.
    pub reaction_ticks: u32,
    /// Size of every wave, in per cent; 1 to 100.
    pub wave_percent: u32,
    /// The tick before which no wave leaves.
    pub first_wave_tick: u32,
    /// The most army supply trained, whole units; at least 1.
    pub army_supply: u32,
    /// The most bases held at once; at least 1.
    pub bases: u32,
    /// Whether the army uses its abilities as the script's `casting` says; it does when left out.
    #[serde(default = "yes")]
    pub casts: bool,
    /// Whether it spends energy on faster production; it does not when left out.
    #[serde(default)]
    pub quickens: bool,
    /// Whether it raises no structure where that would shut in the widest units of a producer; it
    /// does not look when left out.
    #[serde(default)]
    pub keeps_exits: bool,
}

const fn yes() -> bool {
    true
}

impl LevelSet {
    /// Reads and checks [`LEVELS_FILE`] beneath `assets_root`.
    ///
    /// # Errors
    /// [`OpponentError::Io`], [`OpponentError::Ron`], [`OpponentError::Version`],
    /// [`OpponentError::UnknownLevel`] when the default or the first game's level is not listed,
    /// and [`OpponentError::OutOfRange`] for a number outside its meaning, a blank description or
    /// a repeated slug.
    pub fn load(assets_root: &Path) -> Result<Self, OpponentError> {
        let set: Self = crate::library::read_ron(assets_root, Path::new(LEVELS_FILE))?;
        set.check()?;
        Ok(set)
    }

    /// The levels, weakest first.
    #[must_use]
    pub fn levels(&self) -> &[Level] {
        &self.levels
    }

    /// The level named `slug`, or the default one for `None`.
    ///
    /// # Errors
    /// [`OpponentError::UnknownLevel`] when no level has that slug.
    pub fn get(&self, slug: Option<&str>) -> Result<&Level, OpponentError> {
        let slug = slug.unwrap_or(&self.default);
        self.levels
            .iter()
            .find(|level| level.slug == slug)
            .ok_or_else(|| OpponentError::UnknownLevel(slug.to_owned()))
    }

    /// The level offered first to a player who has not picked one.
    ///
    /// # Errors
    /// [`OpponentError::UnknownLevel`] when no level has that slug.
    pub fn first_game(&self) -> Result<&Level, OpponentError> {
        self.get(Some(&self.first_game))
    }

    fn check(&self) -> Result<(), OpponentError> {
        if self.format_version != LEVELS_FORMAT_VERSION {
            return Err(OpponentError::Version(self.format_version));
        }
        let slugs: BTreeSet<&str> = self
            .levels
            .iter()
            .map(|level| level.slug.as_str())
            .collect();
        if slugs.len() != self.levels.len() {
            return Err(OpponentError::OutOfRange("levels.slug"));
        }
        self.get(None)?;
        self.first_game()?;
        self.levels.iter().try_for_each(Level::check)
    }
}

impl Level {
    fn check(&self) -> Result<(), OpponentError> {
        let share = 1..=100;
        let fields = [
            ("description", !self.description.trim().is_empty()),
            ("workers_percent", share.contains(&self.workers_percent)),
            (
                "workers_percent_of",
                self.workers_percent_of.values().all(|p| share.contains(p)),
            ),
            ("decision_percent", self.decision_percent >= 100),
            ("wave_percent", share.contains(&self.wave_percent)),
            ("army_supply", self.army_supply > 0),
            ("bases", self.bases > 0),
        ];
        fields
            .iter()
            .find(|(_, valid)| !valid)
            .map_or(Ok(()), |(field, _)| Err(OpponentError::OutOfRange(field)))
    }

    /// `strategy`, the script of the start loadout `loadout`, as this level plays it.
    #[must_use]
    pub fn adjust(&self, loadout: &str, mut strategy: Strategy) -> Strategy {
        let own = self.workers_percent_of.get(loadout).copied();
        let workers = own.unwrap_or(self.workers_percent);
        strategy.workers = percent(strategy.workers, workers);
        strategy.saturation_percent = workers;
        if let Some(pause) = &mut strategy.army_first {
            pause.workers = percent(pause.workers, workers);
            // An army the level does not allow would never end the pause.
            pause.army = pause.army.min(self.army_supply);
        }
        strategy.decision_ticks = percent(strategy.decision_ticks, self.decision_percent);
        strategy.reaction_ticks = self.reaction_ticks;
        strategy.first_wave_tick = self.first_wave_tick;
        strategy.army_supply = Supply::checked_whole(self.army_supply).unwrap_or(Supply::MAX);
        strategy.casting = strategy.casting.filter(|_| self.casts);
        strategy.quickens &= self.quickens;
        strategy.keeps_exits &= self.keeps_exits;
        for goal in &mut strategy.goals {
            if goal.new_base {
                goal.count = goal.count.min(self.bases);
            }
        }
        let attack = &mut strategy.attack;
        for size in [
            &mut attack.first_wave,
            &mut attack.wave_growth,
            &mut attack.largest_wave,
        ] {
            *size = percent(*size, self.wave_percent);
        }
        strategy
    }
}

/// `share` per cent of `value`, rounded down but at least 1.
fn percent(value: u32, share: u32) -> u32 {
    let part = u64::from(value) * u64::from(share) / 100;
    u32::try_from(part).unwrap_or(u32::MAX).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level(slug: &str) -> Level {
        Level {
            slug: slug.to_owned(),
            display_name: slug.to_owned(),
            description: "Whom it suits.".to_owned(),
            workers_percent: 100,
            workers_percent_of: BTreeMap::new(),
            decision_percent: 100,
            reaction_ticks: 0,
            wave_percent: 100,
            first_wave_tick: 0,
            army_supply: 200,
            bases: 1,
            casts: true,
            quickens: false,
            keeps_exits: false,
        }
    }

    #[test]
    fn a_broken_levels_file_is_refused_by_the_field_at_fault() {
        let refusal = |change: &dyn Fn(&mut LevelSet)| {
            let mut set = LevelSet {
                format_version: LEVELS_FORMAT_VERSION,
                default: "one".to_owned(),
                first_game: "two".to_owned(),
                levels: vec![level("one"), level("two")],
            };
            assert!(set.check().is_ok());
            change(&mut set);
            set.check().err().map(|error| error.to_string())
        };
        let field = |name| Some(OpponentError::OutOfRange(name).to_string());
        assert_eq!(
            refusal(&|set| set.format_version = 1),
            Some(OpponentError::Version(1).to_string())
        );
        assert_eq!(
            refusal(&|set| set.default = "three".to_owned()),
            Some(OpponentError::UnknownLevel("three".to_owned()).to_string())
        );
        assert_eq!(
            refusal(&|set| set.first_game = "three".to_owned()),
            Some(OpponentError::UnknownLevel("three".to_owned()).to_string())
        );
        assert_eq!(
            refusal(&|set| set.levels[1].description = "  ".to_owned()),
            field("description")
        );
        assert_eq!(
            refusal(&|set| set.levels[1].slug = "one".to_owned()),
            field("levels.slug")
        );
        assert_eq!(
            refusal(&|set| set.levels[1].workers_percent = 101),
            field("workers_percent"),
            "a level only withholds"
        );
        assert_eq!(
            refusal(&|set| {
                let own = &mut set.levels[1].workers_percent_of;
                own.insert("some".to_owned(), 0);
            }),
            field("workers_percent_of")
        );
        assert_eq!(
            refusal(&|set| set.levels[1].decision_percent = 99),
            field("decision_percent")
        );
        assert_eq!(refusal(&|set| set.levels[0].bases = 0), field("bases"));
    }

    #[test]
    fn a_level_without_a_description_does_not_parse() {
        let text = r#"(slug: "one", display_name: "One", workers_percent: 100,
            decision_percent: 100, reaction_ticks: 0, wave_percent: 100, first_wave_tick: 0,
            army_supply: 200, bases: 1)"#;
        let error = ron::from_str::<Level>(text).err();
        assert!(error.is_some_and(|error| error.to_string().contains("description")));
    }

    #[test]
    fn a_share_never_falls_to_nothing_or_overflows() {
        assert_eq!(percent(36, 50), 18);
        assert_eq!(percent(1, 50), 1);
        assert_eq!(percent(u32::MAX, 300), u32::MAX);
    }
}
