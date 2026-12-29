//! The client flow around a skirmish: setup screen, start, rematch and the way back.
//!
//! # Responsibility
//! Owns [`SkirmishSetup`], which says whether the setup screen or a match is on, and the systems
//! that move between the two. [`content`] finds what can be chosen, [`match_up`] turns the
//! choices into a match definition, [`faces`] holds the factions' pictures and [`map_pictures`] the maps', [`network`] arranges and accompanies one against a player on
//! another machine, [`screen`] draws and [`loading_screen`] covers the window until
//! the match can be seen. The match itself is the ordinary battle: [`MatchLoad`] prepares it in the
//! background and commits it as [`manage_battle_scene`] commits a scenario file's.
//!
//! # How it fits
//! ```text
//! CollectIntent  skirmish_setup_screen and match_menu_system draw and record requests
//!                hold_world_back, after lab_ui_system: no camera and no world input behind
//!                the screen
//! CommitSession  open_setup, follow_session, follow_addresses, serve_requests, look_for_ticket,
//!                start_match, begin_rematch, reseed_rematch, before finish_match_load and
//!                manage_battle_scene; settle_load after them
//! ```
//! Every phase change happens in `CommitSession`, so a frame is wholly one or the other for the
//! systems after it.
//!
//! # Invariants
//! - While the screen is open there is no [`BattleDefinition`] and no world, so nothing can start,
//!   tick or take an order. The session keeps its generation ([`BattleSession::end`]), so
//!   whatever is cached per match is rebuilt for the next one.
//! - A match started here gets a new seed, and so does every rematch of it. A match loaded from a
//!   scenario file keeps the file's seed.
//! - A start that fails leaves the screen open with the reason on it; a rematch that fails leaves
//!   the finished match there under the failure banner, which leads back to the screen.
//! - The systems run only under [`BattleProfile::Player`].
//! - Nothing here reads or writes the player's settings: [`settings`] does, for the client program.

pub mod content;
pub mod faces;
pub mod loading_screen;
pub mod map_pictures;
pub mod match_up;
pub mod network;
mod notice;
pub mod screen;
pub mod settings;

use std::path::PathBuf;

use bevy::prelude::*;
use sim_core::catalog::RuntimeCatalogs;

use crate::battle_pipeline::session::BattleSession;
use crate::battle_pipeline::BattleSet;
use crate::battle_presentation::BattleProfile;
use crate::input_policy::{self, UiGeometry};
use crate::media::ClientMediaStatus;
use crate::minimap::picture::MinimapPicture;
use crate::net_match::farewells::Farewells;
use crate::net_match::hang_up_at_exit;
use crate::net_match::hidden_window::rest_hidden_window;
use crate::net_match::look_up::NameServer;
use crate::net_match::trial::NetTrial;
use crate::runtime_battle::loading::{finish_match_load, LoadConditions, MatchLoad, MatchSource};
use crate::runtime_battle::preload::{preload_textures, TexturePreload};
use crate::runtime_battle::{
    self, manage_battle_scene, BattleDefinition, BattleLoadError, BattleScenarioFile,
    RetiringBattle,
};
use crate::{CatalogResource, LabState, ResolvedAssetsRoot};
use content::{MapChoice, SkirmishContent};
use match_up::{fresh_seed, replay_text, MatchUp};
use network::view::{AgreedMatch, Leaving};
use network::NetScreens;
pub use notice::{Notice, Tone};

/// The unit and upgrade rules every match of this client run is played under.
///
/// Read once, because the media and the looks loaded at startup belong to them.
#[derive(Resource, Debug, Clone)]
pub struct SkirmishRules(pub RuntimeCatalogs);

/// Whether the setup screen or a match is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SetupPhase {
    /// A match is on, or the client shows no skirmish at all.
    #[default]
    Closed,
    /// The screen was asked for; this frame's `CommitSession` ends the match and opens it.
    Opening,
    /// The screen is open.
    Open,
    /// `Start` was pressed; the match is loading ([`MatchLoad`]).
    Starting,
}

/// What is picked on the screen. Kept between matches, by name, because the lists are read anew
/// each time the screen opens.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choices {
    /// Start loadout of the player.
    pub own: Option<String>,
    /// Start loadout of the opponent.
    pub opponent: Option<String>,
    /// Strength level of the computer opponent.
    pub level: Option<String>,
    /// Map path relative to the assets root.
    pub map: Option<PathBuf>,
}

impl Choices {
    /// Replaces every choice `content` does not offer: the player's by the catalog's default
    /// loadout, the opponent's by the first other faction, the strength by the levels file's
    /// first-game level, the map by the preselected one or else the first.
    fn settle(&mut self, content: &SkirmishContent) {
        let offers = |slug: &String| content.factions.iter().any(|f| &f.loadout_slug == slug);
        if !self.own.as_ref().is_some_and(offers) {
            let first = content.factions.first().map(|f| f.loadout_slug.clone());
            self.own = content.default_loadout.clone().or(first);
        }
        if !self.opponent.as_ref().is_some_and(offers) {
            let mut slugs = content.factions.iter().map(|f| &f.loadout_slug);
            let other = slugs.find(|slug| Some(*slug) != self.own.as_ref()).cloned();
            self.opponent = other.or_else(|| self.own.clone());
        }
        let graded = |slug: &String| content.levels.iter().any(|level| &level.slug == slug);
        if !self.level.as_ref().is_some_and(graded) {
            self.level.clone_from(&content.first_level);
        }
        let listed = |path: &PathBuf| content.maps.iter().any(|map| &map.path == path);
        if !self.map.as_ref().is_some_and(listed) {
            let first = content.maps.first().map(|map| map.path.clone());
            self.map = content.default_map.clone().or(first);
        }
    }

    /// The chosen map, if `content` offers it.
    fn chosen_map<'a>(&self, content: &'a SkirmishContent) -> Option<&'a MapChoice> {
        let path = self.map.as_ref()?;
        content.maps.iter().find(|map| &map.path == path)
    }

    /// The match these choices make, or `None` while one is missing.
    #[must_use]
    pub fn match_up(&self, content: &SkirmishContent) -> Option<MatchUp> {
        MatchUp::new(
            self.chosen_map(content)?,
            self.own.as_ref()?,
            self.opponent.as_ref()?,
            self.level.as_ref()?,
        )
    }
}

/// What the match menu asks about once more before it is done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MenuQuestion {
    /// Giving the match up.
    Surrender,
    /// Leaving a network match, with what becomes of it.
    Leave(Leaving),
}

/// State of the flow around a skirmish.
#[derive(Resource, Debug, Default)]
pub struct SkirmishSetup {
    phase: SetupPhase,
    /// What the screen offers, read when it opened.
    pub content: SkirmishContent,
    /// What is picked.
    pub choices: Choices,
    /// Why the last start failed, or how a match ended while the player was away; shown until the
    /// next start.
    pub notice: Option<Notice>,
    /// Whether the menu of a running match is open. A match against the computer then stands.
    pub menu_open: bool,
    /// The question that menu is asking, if it is asking one.
    asked: Option<MenuQuestion>,
    /// Map and seed of the running match, as the menu shows them.
    pub match_line: String,
    /// Whether the running match was started from the screen, so a rematch gets a new seed.
    from_screen: bool,
    /// The match agreed with another machine, to be started in place of the one picked.
    agreed: Option<AgreedMatch>,
}

impl SkirmishSetup {
    /// The state of a client that boots into the setup screen.
    #[must_use]
    pub fn opening() -> Self {
        Self {
            phase: SetupPhase::Opening,
            ..Self::default()
        }
    }

    /// Whether the screen or a match is on.
    #[must_use]
    pub const fn phase(&self) -> SetupPhase {
        self.phase
    }

    /// Whether the setup screen covers the window.
    #[must_use]
    pub fn covers_window(&self) -> bool {
        self.phase != SetupPhase::Closed
    }

    /// The terrain theme of the chosen map, while the screen is open.
    #[must_use]
    pub fn chosen_theme(&self) -> Option<&str> {
        let map = self.choices.chosen_map(&self.content)?;
        (self.phase == SetupPhase::Open).then_some(map.theme.as_str())
    }

    /// Asks for the setup screen, which ends the running match.
    pub fn request_open(&mut self) {
        if self.phase == SetupPhase::Closed {
            self.phase = SetupPhase::Opening;
            self.close_menu();
        }
    }

    /// Goes back to the screen from a match on its way: a load is given up, and what it has
    /// committed is ended.
    fn put_match_away(&mut self, load: &mut MatchLoad) {
        load.abandon();
        if self.phase == SetupPhase::Starting {
            self.phase = SetupPhase::Open;
            self.agreed = None;
        } else {
            self.request_open();
        }
    }

    /// How far the menu of the running match is open: 0 closed, 1 open, 2 with a question.
    #[must_use]
    pub(crate) fn menu_depth(&self) -> u8 {
        u8::from(self.menu_open) + u8::from(self.asked.is_some())
    }

    /// Closes the menu of the running match, and forgets the question it was asking.
    fn close_menu(&mut self) {
        self.menu_open = false;
        self.asked = None;
    }

    /// Opens the menu of the running network match with the question whether to leave it.
    fn ask_to_leave(&mut self, leaving: Leaving) {
        self.menu_open = true;
        self.asked = Some(MenuQuestion::Leave(leaving));
    }

    /// Keeps the question whether to leave true to `leaving`, what becomes of the match now. If the
    /// line is back while the player reads that nobody would win, the menu closes: the match goes
    /// on, and a yes on its way must not give it away.
    fn follow_leaving(&mut self, leaving: Option<Leaving>) {
        let Some(MenuQuestion::Leave(asked)) = self.asked else {
            return;
        };
        if (asked, leaving) == (Leaving::NoWinner, Some(Leaving::Loses)) {
            self.close_menu();
        } else {
            self.asked = leaving.map(MenuQuestion::Leave);
        }
    }

    /// Asks for a match of the current choices.
    pub fn request_start(&mut self) {
        if self.phase == SetupPhase::Open {
            self.phase = SetupPhase::Starting;
        }
    }

    /// Names the committed match in [`Self::match_line`] and logs how to play it again.
    fn announce(&mut self, title: &str, scenario: &BattleScenarioFile) {
        self.match_line = format!("{title} · seed {}", scenario.seed);
        match replay_text(scenario) {
            Ok(text) => info!(
                "Skirmish on {title}, seed {}. To start it again, save this line as a file and pass \
                 its path to --skirmish --scenario: {text}",
                scenario.seed
            ),
            Err(error) => error!("The skirmish's scenario cannot be written out: {error}"),
        }
    }
}

/// Adds what the matches over a network keep.
fn init_network(app: &mut App) {
    app.init_resource::<NetScreens>()
        .init_resource::<network::draw::NetGeometry>()
        .init_resource::<network::link::SessionLink>()
        .init_resource::<network::back::WayBack>()
        .init_resource::<NetTrial>()
        .init_resource::<NameServer>()
        .init_resource::<Farewells>();
}

/// Registers the flow. Added by [`ClientAppPlugin`](crate::ClientAppPlugin).
pub struct SkirmishPlugin;

impl Plugin for SkirmishPlugin {
    fn build(&self, app: &mut App) {
        init_network(app);
        app.init_resource::<SkirmishSetup>()
            .init_resource::<screen::SetupGeometry>()
            .init_resource::<faces::FactionFaces>()
            .init_resource::<map_pictures::MapPictures>()
            .init_resource::<loading_screen::LoadingGeometry>()
            .init_resource::<TexturePreload>()
            .add_systems(
                Update,
                (
                    (screen::skirmish_setup_screen, screen::match_menu_system)
                        .chain()
                        .after(crate::battle_hud::result::battle_result_system)
                        .before(crate::lab_ui_system)
                        .in_set(BattleSet::CollectIntent),
                    faces::load_faces
                        .run_if(|setup: Res<'_, SkirmishSetup>| setup.covers_window())
                        .before(screen::skirmish_setup_screen)
                        .in_set(BattleSet::CollectIntent),
                    map_pictures::load_map_pictures
                        .run_if(resource_exists::<MinimapPicture>)
                        .before(screen::skirmish_setup_screen)
                        .in_set(BattleSet::CollectIntent),
                    // Before anything that draws a name.
                    network::names::fit_names
                        .before(crate::battle_hud::panels::battle_hud_system)
                        .in_set(BattleSet::CollectIntent),
                    network::names::follow_text_field
                        .after(screen::skirmish_setup_screen)
                        .in_set(BattleSet::CollectIntent),
                    network::draw::match_sign_system
                        .after(crate::battle_hud::result::battle_result_system)
                        // They keep clear of the sign.
                        .before(crate::battle_hud::match_notices::draw_match_notices)
                        .after(screen::skirmish_setup_screen)
                        .before(screen::match_menu_system)
                        .before(crate::lab_ui_system)
                        .in_set(BattleSet::CollectIntent),
                    screen::close_match_menu
                        .after(crate::battle_input::turns::take_turns)
                        .in_set(BattleSet::CollectIntent),
                    (
                        loading_screen::match_loading_screen,
                        screen::cover_the_ending_match,
                        hold_world_back,
                    )
                        .chain()
                        .after(crate::lab_ui_system)
                        .before(input_policy::sample_input_ownership)
                        .before(input_policy::apply_world_viewport)
                        .in_set(BattleSet::CollectIntent),
                    (
                        // First, so that a match is ended only by a frame that was drawn
                        // knowing it: what the session asks for waits for the next.
                        open_setup,
                        network::follow_session,
                        network::shown_addresses::follow_addresses,
                        network::link::serve_requests,
                        network::back::look_for_ticket,
                        start_match,
                        begin_rematch,
                        reseed_rematch,
                    )
                        .chain()
                        .before(finish_match_load)
                        .in_set(BattleSet::CommitSession),
                    (
                        network::link::report_session,
                        network::again::follow_last_match
                            .after(crate::battle_hud::result::refresh_result_screen),
                    )
                        .chain()
                        .in_set(BattleSet::PreparePresentation),
                    network::kept_view::keep_view
                        .after(network::link::report_session)
                        .after(crate::sync_live_battle_system)
                        .in_set(BattleSet::PreparePresentation),
                    preload_textures
                        .run_if(|setup: Res<'_, SkirmishSetup>, load: Res<'_, MatchLoad>| {
                            setup.covers_window() || load.covers_window()
                        })
                        .before(start_match)
                        .in_set(BattleSet::CommitSession),
                    settle_load
                        .run_if(|load: Res<'_, MatchLoad>| load.has_outcome())
                        .after(manage_battle_scene)
                        .in_set(BattleSet::CommitSession),
                )
                    .run_if(resource_equals(BattleProfile::Player)),
            )
            // After the systems of `PostUpdate` that answer a closed window with an exit.
            .add_systems(
                Last,
                (
                    hang_up_at_exit,
                    network::link::close_at_exit,
                    rest_hidden_window,
                )
                    .run_if(resource_equals(BattleProfile::Player)),
            );
    }
}

/// Gives `app` what the setup screen needs instead of a loaded battle: the rules, the unit
/// catalog and the ownership palette, all read beneath `root`.
///
/// # Errors
/// Returns the typed failure of the first file that cannot be used.
pub fn insert_rules(app: &mut App, root: &ResolvedAssetsRoot) -> Result<(), BattleLoadError> {
    let catalogs = RuntimeCatalogs::load_from_directory(root.as_path().join("catalog"))?;
    let palette = runtime_battle::load_palette(root.as_path(), &catalogs)?;
    app.insert_resource(CatalogResource(catalogs.units.clone()))
        .insert_resource(palette)
        .insert_resource(SkirmishRules(catalogs));
    Ok(())
}

/// Takes the world away from the camera and the pointer while a screen covers it. A match that is
/// committed keeps its camera under the loading screen: the picture it waits for is drawn there.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn hold_world_back(
    setup: Res<'_, SkirmishSetup>,
    load: Res<'_, MatchLoad>,
    mut geometry: ResMut<'_, UiGeometry>,
) {
    if setup.covers_window() || load.is_preparing() {
        geometry.world = None;
    }
}

/// Ends the running match, if any, and opens the screen on freshly read content.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
#[expect(
    clippy::too_many_arguments,
    reason = "each Bevy system parameter is a separate declared data dependency"
)]
fn open_setup(
    mut commands: Commands<'_, '_>,
    (mut setup, mut net): (ResMut<'_, SkirmishSetup>, ResMut<'_, NetScreens>),
    definition: Option<Res<'_, BattleDefinition>>,
    catalog: Res<'_, CatalogResource>,
    assets_root: Res<'_, ResolvedAssetsRoot>,
    mut session: ResMut<'_, BattleSession>,
    mut lab: ResMut<'_, LabState>,
    mut media: Option<ResMut<'_, ClientMediaStatus>>,
    mut battle: RetiringBattle<'_, '_>,
) {
    if setup.phase != SetupPhase::Opening {
        return;
    }
    net.leave();
    if let Some(definition) = definition {
        // A client booted on a scenario file has no rules of its own yet.
        commands.insert_resource(SkirmishRules(definition.catalogs.clone()));
        commands.remove_resource::<BattleDefinition>();
        battle.retire(&mut commands);
        if let Err(error) = session.end() {
            error!("The finished match could not be ended: {error}");
            setup.notice = Some(Notice::fault(error.to_string()));
        }
    }
    if let Some(media) = media.as_deref_mut() {
        media.forget_match_failure();
    }
    lab.battle_reset_requested = false;
    lab.battle_failure = None;
    lab.battle_start_positions.clear();
    let setup = &mut *setup;
    setup.from_screen = false;
    setup.content = SkirmishContent::discover(assets_root.as_path(), &catalog.0);
    for problem in &setup.content.problems {
        warn!("Not offered for a skirmish: {problem}");
    }
    setup.choices.settle(&setup.content);
    setup.phase = SetupPhase::Open;
}

/// Begins loading the chosen match, or reopens the screen with the reason it cannot be played.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn start_match(
    mut setup: ResMut<'_, SkirmishSetup>,
    mut load: ResMut<'_, MatchLoad>,
    rules: Option<Res<'_, SkirmishRules>>,
    assets_root: Res<'_, ResolvedAssetsRoot>,
    mut conditions: LoadConditions<'_>,
) {
    if setup.phase != SetupPhase::Starting || load.covers_window() || load.has_outcome() {
        return;
    }
    let agreed = setup.agreed.take().or_else(|| {
        let map = setup.choices.chosen_map(&setup.content)?;
        Some(AgreedMatch {
            scenario: setup
                .choices
                .match_up(&setup.content)?
                .scenario(fresh_seed()),
            theme: map.theme.clone(),
        })
    });
    let (Some(rules), Some(AgreedMatch { scenario, theme })) = (rules, agreed) else {
        setup.phase = SetupPhase::Open;
        setup.notice = Some(Notice::fault(
            "Pick a faction for each side, a strength and a map first.",
        ));
        return;
    };
    let source = MatchSource::Scenario {
        source: assets_root.as_path().join(&scenario.map),
        scenario,
        catalogs: Box::new(rules.0.clone()),
        theme,
    };
    conditions.begin(&mut load, source);
}

/// Begins loading another match of the running definition when `Play again` was pressed: under a
/// new seed if the match was started from the screen.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn begin_rematch(
    setup: Res<'_, SkirmishSetup>,
    mut load: ResMut<'_, MatchLoad>,
    definition: Option<Res<'_, BattleDefinition>>,
    mut conditions: LoadConditions<'_>,
) {
    if !load.rematch_requested() {
        return;
    }
    let asked = load.take_rematch_request();
    let Some(definition) = definition.filter(|_| asked) else {
        return;
    };
    let mut definition = definition.clone();
    if setup.from_screen {
        definition.scenario.seed = fresh_seed();
    }
    conditions.begin(&mut load, MatchSource::Again(Box::new(definition)));
}

/// Tells the flow how a load ended: the committed match is announced and the setup screen closed,
/// or the reason goes where the match was asked for.
fn settle_load(
    mut setup: ResMut<'_, SkirmishSetup>,
    mut net: ResMut<'_, NetScreens>,
    mut load: ResMut<'_, MatchLoad>,
    mut lab: ResMut<'_, LabState>,
    definition: Option<Res<'_, BattleDefinition>>,
) {
    let Some(outcome) = load.take_outcome() else {
        return;
    };
    let started = setup.phase == SetupPhase::Starting;
    match outcome {
        Ok(()) => {
            if started {
                setup.notice = None;
                setup.from_screen = true;
                setup.phase = SetupPhase::Closed;
            }
            if let Some(definition) = definition.filter(|_| setup.from_screen) {
                if net.is_on() {
                    setup
                        .match_line
                        .clone_from(&definition.document.metadata.title);
                } else {
                    setup.announce(&definition.document.metadata.title, &definition.scenario);
                }
            }
        }
        Err(error) if started => {
            net.decline();
            setup.notice = Some(Notice::fault(format!("The match could not start: {error}")));
            setup.phase = SetupPhase::Open;
        }
        Err(error) => lab.battle_failure = Some(error.to_string()),
    }
}

/// Gives a match started from the screen its own seed when it is reset on the spot, as the failure
/// banner does, before [`manage_battle_scene`] builds it. The sides and the map stay.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn reseed_rematch(
    mut setup: ResMut<'_, SkirmishSetup>,
    lab: Res<'_, LabState>,
    definition: Option<ResMut<'_, BattleDefinition>>,
) {
    if !lab.battle_reset_requested || !setup.from_screen {
        return;
    }
    if let Some(mut definition) = definition {
        definition.scenario.seed = fresh_seed();
        setup.announce(&definition.document.metadata.title, &definition.scenario);
    }
}

#[cfg(test)]
mod tests {
    use super::content::{FactionChoice, LevelChoice};
    use super::*;

    fn content(loadouts: &[&str], maps: &[&str], default: Option<&str>) -> SkirmishContent {
        SkirmishContent {
            factions: loadouts
                .iter()
                .map(|slug| FactionChoice {
                    loadout_slug: (*slug).into(),
                    label: (*slug).into(),
                    hall: None,
                })
                .collect(),
            maps: maps
                .iter()
                .map(|path| MapChoice {
                    path: path.into(),
                    title: (*path).into(),
                    description: String::new(),
                    theme: "theme".into(),
                    size: (64, 64),
                    start_slots: vec![0, 1],
                })
                .collect(),
            problems: Vec::new(),
            default_loadout: default.map(Into::into),
            levels: ["weak", "middle", "strong"]
                .map(|slug| LevelChoice {
                    slug: slug.into(),
                    label: slug.into(),
                    description: String::new(),
                })
                .into(),
            first_level: Some("middle".into()),
            default_map: None,
        }
    }

    #[test]
    fn the_first_choices_are_the_default_loadout_another_faction_and_the_first_map() {
        let offered = content(&["a", "b", "c"], &["m", "n"], Some("b"));
        let mut choices = Choices::default();
        choices.settle(&offered);
        assert_eq!(choices.own.as_deref(), Some("b"));
        assert_eq!(choices.opponent.as_deref(), Some("a"));
        assert_eq!(choices.level.as_deref(), Some("middle"));
        assert_eq!(choices.map, Some("m".into()));
        assert!(choices.match_up(&offered).is_some());
    }

    #[test]
    fn the_preselected_map_comes_before_the_first_one() {
        let mut offered = content(&["a"], &["m", "n"], None);
        offered.default_map = Some("n".into());
        let mut choices = Choices::default();
        choices.settle(&offered);
        assert_eq!(choices.map, Some("n".into()));
        choices.map = Some("m".into());
        choices.settle(&offered);
        assert_eq!(choices.map, Some("m".into()), "a picked map is kept");
    }

    #[test]
    fn choices_still_offered_are_kept_and_vanished_ones_replaced() {
        let mut choices = Choices {
            own: Some("c".into()),
            opponent: Some("gone".into()),
            level: Some("strong".into()),
            map: Some("n".into()),
        };
        choices.settle(&content(&["a", "c"], &["m", "n"], Some("a")));
        assert_eq!(choices.own.as_deref(), Some("c"));
        assert_eq!(choices.opponent.as_deref(), Some("a"));
        assert_eq!(choices.level.as_deref(), Some("strong"));
        assert_eq!(choices.map, Some("n".into()));
    }

    #[test]
    fn one_faction_plays_itself_and_no_content_makes_no_match() {
        let mut choices = Choices::default();
        choices.settle(&content(&["a"], &["m"], None));
        assert_eq!(choices.own, choices.opponent);
        let nothing = SkirmishContent::default();
        choices.settle(&nothing);
        assert_eq!(choices, Choices::default());
        assert_eq!(choices.match_up(&nothing), None);
    }

    #[test]
    fn requests_only_leave_the_phase_they_belong_to() {
        let mut setup = SkirmishSetup::default();
        setup.request_start();
        assert_eq!(setup.phase(), SetupPhase::Closed);
        setup.request_open();
        assert_eq!(setup.phase(), SetupPhase::Opening);
        setup.request_start();
        assert_eq!(setup.phase(), SetupPhase::Opening);
        setup.phase = SetupPhase::Open;
        setup.request_open();
        assert_eq!(setup.phase(), SetupPhase::Open);
        setup.request_start();
        assert_eq!(setup.phase(), SetupPhase::Starting);
    }
}
