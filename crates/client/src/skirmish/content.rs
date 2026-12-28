//! What the setup screen can offer: the factions, opponent strengths and maps of the assets root.
//!
//! # Responsibility
//! [`SkirmishContent::discover`] reads `catalog/start_loadouts.ron`, `opponents/levels.ron`, every
//! `*.scmap.ron` under `maps/` and, if present, `maps/skirmish.ron`, keeps what a skirmish can be
//! played with, and says in [`SkirmishContent::problems`] why anything else is not offered.
//!
//! # What is offered
//! - A **faction** is a start loadout that declares `starting_resources`: a loadout with an
//!   opening bank starts a whole match, one without is an army for a staged battle. It is listed
//!   under its faction's name, or under its own when two loadouts start the same faction.
//! - A **map** is one that decodes, passes [`validate_map`] and the catalog's resource
//!   footprints, as building the world demands, and has a start position for each of the
//!   [`SKIRMISH_PLAYERS`] sides.
//! - A **strength** is a level of the computer opponent, with the levels file's default.
//!   `maps/skirmish.ron` can leave a map out: it stays loadable by its path (tests, scenarios,
//!   the editor), but nobody is offered it.
//! - `maps/skirmish.ron` also names the offered map to preselect. A root without the file
//!   preselects none, and the screen takes the first map.
//!
//! # Invariants
//! - Nothing here names a faction, a level or a map (charter §3.3); the lists follow the files.
//! - Factions keep the catalog's order, levels their file's and maps the order of their file
//!   names, so the screen shows the same lists on every machine.
//! - Content that cannot be offered is reported, never dropped in silence. A loadout without an
//!   opening bank is not a fault and is not reported.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use opponent::{LevelSet, LEVELS_FILE};
use serde::Deserialize;
use sim_core::scenario::{StartLoadout, StartLoadoutCatalog};
use sim_core::UnitCatalog;
use sim_map::validation::validate_map;
use sim_map::{validate_resource_footprints, MapFile};
use sim_types::{FactionId, UnitTypeId};

use crate::media_working_set::loadout_factions;

/// Sides of a skirmish: the player and one opponent.
pub const SKIRMISH_PLAYERS: usize = 2;

/// Directory of the maps, relative to the assets root.
pub(crate) const MAPS_DIRECTORY: &str = "maps";

/// Ending of a map's file name. Its decoration sidecar ends differently.
pub(crate) const MAP_SUFFIX: &str = ".scmap.ron";

/// The start loadouts, relative to the assets root.
pub(crate) const LOADOUTS_FILE: &str = "catalog/start_loadouts.ron";

/// Which map the screen preselects and which it leaves out, relative to the assets root.
const PREFERENCE_FILE: &str = "maps/skirmish.ron";

/// One faction a side can play.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FactionChoice {
    /// Slug of the start loadout the side begins with.
    pub loadout_slug: String,
    /// The name the screen shows.
    pub label: String,
    /// The town hall it starts with, whose picture stands for it.
    pub hall: Option<UnitTypeId>,
}

/// One strength the computer opponent can play at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LevelChoice {
    /// The name a scenario file uses.
    pub slug: String,
    /// The name the screen shows.
    pub label: String,
    /// One line that says whom the strength suits.
    pub description: String,
}

/// One map a skirmish can be played on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapChoice {
    /// Path relative to the assets root, as a scenario file names its map.
    pub path: PathBuf,
    /// Title from the map's metadata.
    pub title: String,
    /// Description from the map's metadata.
    pub description: String,
    /// Slug of the terrain theme it is drawn with.
    pub theme: String,
    /// Width and height in cells.
    pub size: (u32, u32),
    /// Player slots with a start position, ascending; at least [`SKIRMISH_PLAYERS`].
    pub start_slots: Vec<u8>,
}

/// Everything the setup screen offers, and what is wrong with the rest.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SkirmishContent {
    /// Playable factions, in catalog order.
    pub factions: Vec<FactionChoice>,
    /// Playable maps, by file name.
    pub maps: Vec<MapChoice>,
    /// One line per file or entry that is not offered, saying which and why.
    pub problems: Vec<String>,
    /// Loadout the catalog preselects for a side, if it is offered.
    pub default_loadout: Option<String>,
    /// The computer opponent's strengths, weakest first.
    pub levels: Vec<LevelChoice>,
    /// The strength the levels file offers a player who has not picked one.
    pub first_level: Option<String>,
    /// The offered map that `maps/skirmish.ron` preselects, relative to the assets root.
    pub default_map: Option<PathBuf>,
}

/// Why a map file is not offered.
#[derive(Debug, thiserror::Error)]
enum MapProblem {
    #[error(transparent)]
    Format(#[from] sim_map::MapFormatError),
    #[error("{first} ({count} validation errors in all)")]
    Invalid { first: String, count: usize },
    #[error("a skirmish needs {SKIRMISH_PLAYERS} start positions and this map has {0}")]
    StartPositions(usize),
}

/// The schema of [`PREFERENCE_FILE`].
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MapPreference {
    /// The map to preselect: its path relative to the assets root.
    default_map: PathBuf,
    /// Maps no skirmish is offered on, each a path relative to the assets root.
    #[serde(default)]
    not_offered: BTreeSet<PathBuf>,
}

/// What is wrong with [`PREFERENCE_FILE`].
#[derive(Debug, thiserror::Error)]
enum PreferenceProblem {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Ron(#[from] ron::error::SpannedError),
    #[error("the preselected map {} is not offered", .0.display())]
    NotOffered(PathBuf),
    #[error("the map {} to leave out does not exist", .0.display())]
    NothingToLeaveOut(PathBuf),
}

impl SkirmishContent {
    /// Reads what `assets_root` offers under the unit rules `catalog`.
    ///
    /// Never fails: what cannot be read is a line of [`Self::problems`], and the lists hold the
    /// rest.
    #[must_use]
    pub fn discover(assets_root: &Path, catalog: &UnitCatalog) -> Self {
        let mut content = Self::default();
        content.discover_factions(assets_root, catalog);
        content.discover_levels(assets_root);
        let (preference, unreadable) = match read_preference(assets_root) {
            Ok(preference) => (preference, None),
            Err(problem) => (None, Some(problem)),
        };
        let left_out = preference
            .as_ref()
            .map(|preference| &preference.not_offered);
        content.discover_maps(assets_root, catalog, left_out.unwrap_or(&BTreeSet::new()));
        let wrong = unreadable
            .into_iter()
            .chain(preference.and_then(|preference| content.preselect(preference.default_map)));
        let lines: Vec<String> = wrong.map(|problem| preference_line(&problem)).collect();
        content.problems.extend(lines);
        content
    }

    fn discover_factions(&mut self, assets_root: &Path, catalog: &UnitCatalog) {
        let loadouts = match StartLoadoutCatalog::load(assets_root.join(LOADOUTS_FILE)) {
            Ok(loadouts) => loadouts,
            Err(error) => {
                self.problems.push(format!("{LOADOUTS_FILE}: {error}"));
                return;
            }
        };
        let mut slugs = BTreeSet::new();
        let mut offered: Vec<(&StartLoadout, BTreeSet<FactionId>)> = Vec::new();
        for loadout in &loadouts.loadouts {
            if loadout.starting_resources.is_none() {
                continue;
            }
            if !slugs.insert(loadout.slug.as_str()) {
                self.problems.push(format!(
                    "{LOADOUTS_FILE}: start loadout {} is listed twice",
                    loadout.slug
                ));
                continue;
            }
            match loadout_factions(catalog, [loadout]) {
                Ok(factions) => offered.push((loadout, factions)),
                Err(error) => self.problems.push(format!("{LOADOUTS_FILE}: {error}")),
            }
        }
        for (loadout, factions) in &offered {
            let shared = offered
                .iter()
                .filter(|(_, other)| other == factions)
                .count()
                > 1;
            let faction = factions
                .first()
                .filter(|_| factions.len() == 1 && !shared)
                .and_then(|id| catalog.factions().faction(*id));
            self.factions.push(FactionChoice {
                loadout_slug: loadout.slug.clone(),
                label: faction
                    .map_or(&loadout.display_name, |def| &def.display_name)
                    .clone(),
                hall: catalog
                    .get_by_slug(&loadout.town_hall)
                    .map(|hall| hall.unit_type_id),
            });
            if loadout.editor_default {
                self.default_loadout = Some(loadout.slug.clone());
            }
        }
    }

    fn discover_levels(&mut self, assets_root: &Path) {
        let read = LevelSet::load(assets_root).and_then(|set| {
            let first = set.first_game()?.slug.clone();
            Ok((set, first))
        });
        match read {
            Ok((set, first)) => {
                self.levels = set
                    .levels()
                    .iter()
                    .map(|level| LevelChoice {
                        slug: level.slug.clone(),
                        label: level.display_name.clone(),
                        description: level.description.clone(),
                    })
                    .collect();
                self.first_level = Some(first);
            }
            Err(error) => self.problems.push(format!("{LEVELS_FILE}: {error}")),
        }
    }

    /// Preselects `map` if it is among [`Self::maps`], and otherwise says that it is not.
    fn preselect(&mut self, map: PathBuf) -> Option<PreferenceProblem> {
        if !self.maps.iter().any(|offered| offered.path == map) {
            return Some(PreferenceProblem::NotOffered(map));
        }
        self.default_map = Some(map);
        None
    }

    /// Lists the usable maps but those in `left_out`, whose paths are relative to the root.
    fn discover_maps(
        &mut self,
        assets_root: &Path,
        catalog: &UnitCatalog,
        left_out: &BTreeSet<PathBuf>,
    ) {
        let names = match map_file_names(&assets_root.join(MAPS_DIRECTORY)) {
            Ok(names) => names,
            Err(error) => {
                self.problems.push(format!("{MAPS_DIRECTORY}: {error}"));
                return;
            }
        };
        let paths: Vec<PathBuf> = names
            .into_iter()
            .map(|name| Path::new(MAPS_DIRECTORY).join(name))
            .collect();
        for path in left_out.iter().filter(|path| !paths.contains(path)) {
            let problem = PreferenceProblem::NothingToLeaveOut(path.clone());
            self.problems.push(preference_line(&problem));
        }
        for path in paths.into_iter().filter(|path| !left_out.contains(path)) {
            match read_map(assets_root, &path, catalog) {
                Ok(map) => self.maps.push(map),
                Err(problem) => self.problems.push(format!("{}: {problem}", path.display())),
            }
        }
    }
}

/// The line of [`SkirmishContent::problems`] for `problem`.
fn preference_line(problem: &PreferenceProblem) -> String {
    format!("{PREFERENCE_FILE}: {problem}")
}

/// Reads [`PREFERENCE_FILE`]; `None` without the file.
fn read_preference(assets_root: &Path) -> Result<Option<MapPreference>, PreferenceProblem> {
    let text = match std::fs::read_to_string(assets_root.join(PREFERENCE_FILE)) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    Ok(Some(ron::from_str(&text)?))
}

/// The map files directly in `directory`, sorted by name.
fn map_file_names(directory: &Path) -> std::io::Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(directory)? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if name.ends_with(MAP_SUFFIX) {
            names.push(name);
        }
    }
    names.sort_unstable();
    Ok(names)
}

/// Reads the map at `path`, relative to `assets_root`, if a skirmish can be played on it.
fn read_map(
    assets_root: &Path,
    path: &Path,
    catalog: &UnitCatalog,
) -> Result<MapChoice, MapProblem> {
    let document = MapFile::load(&assets_root.join(path))?.decode()?;
    let mut start_slots: Vec<u8> = document
        .start_locations
        .iter()
        .map(|start| start.player_slot)
        .collect();
    start_slots.sort_unstable();
    start_slots.dedup();
    if start_slots.len() < SKIRMISH_PLAYERS {
        return Err(MapProblem::StartPositions(start_slots.len()));
    }
    // The two checks `build_world_with_catalogs` refuses a map by, in its order.
    let mut errors = validate_map(&document).errors;
    if errors.is_empty() {
        let rules = catalog.placement_rules();
        errors =
            validate_resource_footprints(&document, rules.resource_footprints(), |kind, dx, dy| {
                rules.reach(kind).is_some_and(|reach| reach.covers(dx, dy))
            });
    }
    if let Some(first) = errors.first() {
        return Err(MapProblem::Invalid {
            first: first.to_string(),
            count: errors.len(),
        });
    }
    Ok(MapChoice {
        path: path.to_owned(),
        title: document.metadata.title,
        description: document.metadata.description,
        theme: document.metadata.theme,
        size: (document.width, document.height),
        start_slots,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

    fn shipped_root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")
    }

    fn shipped_catalog() -> TestResult<UnitCatalog> {
        let catalogs = sim_core::catalog::RuntimeCatalogs::load_from_directory(
            shipped_root().join("catalog"),
        )?;
        Ok(catalogs.units)
    }

    /// A root with the shipped loadouts and levels and an empty map directory.
    fn root_without_maps() -> TestResult<tempfile::TempDir> {
        let root = tempfile::tempdir()?;
        std::fs::create_dir(root.path().join("catalog"))?;
        std::fs::create_dir(root.path().join("opponents"))?;
        std::fs::create_dir(root.path().join(MAPS_DIRECTORY))?;
        for file in [LOADOUTS_FILE, LEVELS_FILE] {
            std::fs::copy(shipped_root().join(file), root.path().join(file))?;
        }
        Ok(root)
    }

    /// The first shipped map, for a test to write an edited copy of.
    fn shipped_map() -> TestResult<MapFile> {
        let maps = shipped_root().join(MAPS_DIRECTORY);
        let name = map_file_names(&maps)?
            .into_iter()
            .next()
            .ok_or("the shipped root has a map")?;
        Ok(MapFile::load(&maps.join(name))?)
    }

    #[test]
    fn the_shipped_content_is_offered_without_a_problem() -> TestResult {
        let catalog = shipped_catalog()?;
        let content = SkirmishContent::discover(&shipped_root(), &catalog);
        assert_eq!(content.problems, Vec::<String>::new());
        let loadouts = StartLoadoutCatalog::load(shipped_root().join(LOADOUTS_FILE))?;
        let banked = loadouts
            .loadouts
            .iter()
            .filter(|loadout| loadout.starting_resources.is_some());
        assert_eq!(content.factions.len(), banked.count());
        let labels: BTreeSet<_> = content.factions.iter().map(|f| &f.label).collect();
        assert_eq!(labels.len(), content.factions.len(), "{labels:?}");
        for label in labels {
            assert!(
                catalog
                    .factions()
                    .factions()
                    .any(|def| &def.display_name == label),
                "{label} is a faction's name"
            );
        }
        let left_out = read_preference(&shipped_root())?
            .ok_or("a shipped preference file")?
            .not_offered;
        assert_eq!(
            content.maps.len() + left_out.len(),
            map_file_names(&shipped_root().join(MAPS_DIRECTORY))?.len()
        );
        assert!(content.maps.iter().all(|map| map.start_slots == [0, 1]));
        assert!(content.default_loadout.is_some());
        assert_eq!(
            content.levels.len(),
            LevelSet::load(&shipped_root())?.levels().len()
        );
        assert!(content
            .levels
            .iter()
            .any(|level| Some(&level.slug) == content.first_level.as_ref()));
        let preselected = content.default_map.ok_or("a preselected map")?;
        assert!(content.maps.iter().any(|map| map.path == preselected));
        Ok(())
    }

    #[test]
    fn the_preselected_map_follows_the_file_and_a_wrong_one_is_explained() -> TestResult {
        let root = root_without_maps()?;
        let map = shipped_map()?.to_ron_string()?;
        for name in ["a_first.scmap.ron", "b_named.scmap.ron"] {
            std::fs::write(root.path().join(MAPS_DIRECTORY).join(name), &map)?;
        }
        let catalog = shipped_catalog()?;
        let discover = |preference: Option<&str>| -> TestResult<SkirmishContent> {
            if let Some(text) = preference {
                std::fs::write(root.path().join(PREFERENCE_FILE), text)?;
            }
            Ok(SkirmishContent::discover(root.path(), &catalog))
        };

        let without = discover(None)?;
        assert_eq!((without.default_map, without.problems.len()), (None, 0));
        let named = discover(Some(r#"(default_map: "maps/b_named.scmap.ron")"#))?;
        assert_eq!(named.default_map, Some("maps/b_named.scmap.ron".into()));
        assert_eq!(named.problems, Vec::<String>::new());
        let gone = discover(Some(r#"(default_map: "maps/gone.scmap.ron")"#))?;
        assert_eq!(gone.default_map, None);
        assert_eq!(
            gone.problems,
            ["maps/skirmish.ron: the preselected map maps/gone.scmap.ron is not offered"]
        );
        let broken = discover(Some("("))?;
        assert_eq!((broken.default_map, broken.problems.len()), (None, 1));
        assert_eq!(broken.maps.len(), 2, "it is no map");

        let left_out = discover(Some(
            r#"(default_map: "maps/b_named.scmap.ron", not_offered: ["maps/a_first.scmap.ron"])"#,
        ))?;
        assert_eq!(left_out.problems, Vec::<String>::new());
        assert_eq!(left_out.maps.len(), 1);
        assert_eq!(left_out.maps[0].path, Path::new("maps/b_named.scmap.ron"));
        let both = discover(Some(
            r#"(default_map: "maps/a_first.scmap.ron",
                not_offered: ["maps/a_first.scmap.ron", "maps/gone.scmap.ron"])"#,
        ))?;
        assert_eq!(both.default_map, None);
        assert_eq!(
            both.problems,
            [
                "maps/skirmish.ron: the map maps/gone.scmap.ron to leave out does not exist",
                "maps/skirmish.ron: the preselected map maps/a_first.scmap.ron is not offered"
            ]
        );
        Ok(())
    }

    #[test]
    fn a_new_map_file_is_offered_and_an_unusable_one_is_explained() -> TestResult {
        let root = root_without_maps()?;
        let maps = root.path().join(MAPS_DIRECTORY);
        let mut map = shipped_map()?;
        map.metadata.title = "Added by hand".into();
        std::fs::write(maps.join("b_added.scmap.ron"), map.to_ron_string()?)?;
        map.start_locations.truncate(1);
        std::fs::write(maps.join("c_one_start.scmap.ron"), map.to_ron_string()?)?;
        std::fs::write(maps.join("a_broken.scmap.ron"), "(format_version: 1")?;
        std::fs::write(maps.join("b_added.decor.ron"), "not a map")?;

        let content = SkirmishContent::discover(root.path(), &shipped_catalog()?);

        let titles: Vec<_> = content.maps.iter().map(|map| map.title.as_str()).collect();
        assert_eq!(titles, ["Added by hand"]);
        assert_eq!(content.maps[0].path, Path::new("maps/b_added.scmap.ron"));
        assert_eq!(content.problems.len(), 2, "{:?}", content.problems);
        assert!(content.problems[0].starts_with("maps/a_broken.scmap.ron: "));
        assert_eq!(
            content.problems[1],
            "maps/c_one_start.scmap.ron: a skirmish needs 2 start positions and this map has 1"
        );
        Ok(())
    }

    #[test]
    fn a_map_that_fails_validation_is_explained() -> TestResult {
        let root = root_without_maps()?;
        let mut map = shipped_map()?;
        // Two starts on the same ground.
        map.start_locations[1].cell = map.start_locations[0].cell;
        std::fs::write(
            root.path().join("maps/overlap.scmap.ron"),
            map.to_ron_string()?,
        )?;
        let content = SkirmishContent::discover(root.path(), &shipped_catalog()?);
        assert_eq!(content.maps, []);
        assert_eq!(content.problems.len(), 1, "{:?}", content.problems);
        assert!(content.problems[0].contains("validation error"));
        Ok(())
    }

    /// A geyser in the map's corner decodes and passes the map's own validation, but the
    /// catalog's footprint for it does not fit.
    #[test]
    fn a_map_whose_resources_do_not_fit_the_catalog_is_explained() -> TestResult {
        let root = root_without_maps()?;
        let mut map = shipped_map()?;
        let corner = (map.width - 1, map.height - 1);
        let gas = map
            .resources
            .iter_mut()
            .find(|node| node.kind == sim_map::ResourceKind::Gas)
            .ok_or("the shipped map has a geyser")?;
        gas.cell = corner;
        assert!(validate_map(&map.decode()?).is_playable());
        std::fs::write(
            root.path().join("maps/corner.scmap.ron"),
            map.to_ron_string()?,
        )?;
        let content = SkirmishContent::discover(root.path(), &shipped_catalog()?);
        assert_eq!(content.maps, []);
        assert_eq!(content.problems.len(), 1, "{:?}", content.problems);
        Ok(())
    }

    #[test]
    fn a_loadout_with_an_unknown_identity_is_explained_and_the_rest_offered() -> TestResult {
        let root = root_without_maps()?;
        let path = root.path().join(LOADOUTS_FILE);
        let mut loadouts = StartLoadoutCatalog::load(&path)?;
        let offered = loadouts
            .loadouts
            .iter()
            .filter(|loadout| loadout.starting_resources.is_some())
            .count();
        let broken = loadouts
            .loadouts
            .iter_mut()
            .rfind(|loadout| loadout.starting_resources.is_some())
            .ok_or("a banked loadout")?;
        broken.town_hall = "no_such_hall".into();
        std::fs::write(&path, ron::to_string(&loadouts)?)?;

        let content = SkirmishContent::discover(root.path(), &shipped_catalog()?);
        assert_eq!(content.factions.len(), offered - 1);
        assert_eq!(content.problems.len(), 1, "{:?}", content.problems);
        assert!(content.problems[0].contains("no_such_hall"));
        Ok(())
    }

    #[test]
    fn two_starts_of_one_faction_are_told_apart_by_their_own_names() -> TestResult {
        let root = root_without_maps()?;
        let path = root.path().join(LOADOUTS_FILE);
        let mut loadouts = StartLoadoutCatalog::load(&path)?;
        let mut second = loadouts.editor_default()?.clone();
        let first_name = second.display_name.clone();
        second.editor_default = false;
        second.slug = "second_start".into();
        second.display_name = "Second start".into();
        loadouts.loadouts.push(second);
        std::fs::write(&path, ron::to_string(&loadouts)?)?;

        let content = SkirmishContent::discover(root.path(), &shipped_catalog()?);
        let labels: Vec<_> = content.factions.iter().map(|f| f.label.as_str()).collect();
        assert!(labels.contains(&"Second start"), "{labels:?}");
        assert!(labels.contains(&first_name.as_str()), "{labels:?}");
        Ok(())
    }

    #[test]
    fn a_root_without_content_offers_nothing_and_says_so() -> TestResult {
        let root = tempfile::tempdir()?;
        let content = SkirmishContent::discover(root.path(), &shipped_catalog()?);
        assert!(content.factions.is_empty() && content.maps.is_empty());
        assert!(content.levels.is_empty() && content.first_level.is_none());
        assert_eq!(content.problems.len(), 3, "{:?}", content.problems);
        Ok(())
    }
}
