//! The screen that tells the viewer how the match ended, and what to do next.
//!
//! # Responsibility
//! Owns what a [`MatchResult`] means to one viewer ([`viewer_result`]), the cached text of that
//! verdict ([`ResultScreen`]), and the window offering `Play again`, `Match setup` and `Exit`.
//!
//! # How it fits
//! ```text
//! CollectIntent        battle_result_system, after the panels and before the world is measured
//! PreparePresentation  refresh_result_screen, after refresh_hud_model
//! ```
//! `Play again` asks [`MatchLoad`] for another match of the same definition. It loads in the
//! background, under the loading screen, and is committed as a new generation, on which every
//! per-session buffer resets. This screen needs no reset of its own, because it is
//! derived on each frame from the presented snapshot, and a new session presents a match in
//! progress. After a network match `Play again` waits for the other player, who reads so in the same
//! window ([`NetScreens::play_again`]). `Match setup` asks [`SkirmishSetup`] for the setup screen, which ends the match.
//!
//! The window floats over the world and reserves nothing, so the world rectangle cannot protect
//! it. It is an interactable area, and
//! [`sample_input_ownership`](crate::input_policy::sample_input_ownership) refuses the world any
//! pointer over one.
//!
//! # Invariants
//! - The verdict follows the presented snapshot, so it appears with the displayed tick, not a tick
//!   early, and the world keeps ticking behind it (D-12).
//! - The screen says who won in the viewer's terms and how long the match took, and in a network
//!   match who won by name, all of which the viewer is told anyway. It reads no other player's slot, so it reveals nothing fog hides.
//! - A failure banner replaces the window: a battle that stopped cannot offer its verdict.
//! - A frame on which the verdict did not change rewrites nothing and allocates nothing.

use std::time::Duration;

use bevy::prelude::*;
use bevy_egui::{egui, EguiContexts};
use sim_types::snapshot::PlayerStatusView;
use sim_types::{MatchResult, PlayerId, Tick, MAX_PLAYERS};

use super::forms::{self, Forms, ScreenDress};
use super::look::{self, Weight};
use super::model::{clock_seconds, write_clock, HudModel};
use super::panels::visible;
use super::HudGeometry;
use crate::battle_pipeline::commands::SessionGeneration;
use crate::battle_pipeline::session::BattleSession;
use crate::player_presentation::PlayerPalette;
use crate::runtime_battle::MatchLoad;
use crate::skirmish::network::names::Players;
use crate::skirmish::network::NetScreens;
use crate::skirmish::SkirmishSetup;

/// Width of the result window, in egui points.
pub const RESULT_WINDOW_WIDTH: f32 = 300.0;

/// Width of the result window of a network match, in egui points: room for the longest name.
pub const NAMED_WINDOW_WIDTH: f32 = 400.0;

/// Text size of the verdict, in egui points.
const VERDICT_SIZE: f32 = 46.0;

/// Size of the window's buttons, in egui points.
const BUTTON_SIZE: egui::Vec2 = egui::Vec2::new(230.0, 38.0);

/// Real time the window shows its buttons disabled after it appears, or after its verdict
/// changes, so a press aimed at the battle chooses nothing.
pub const RESULT_INPUT_DELAY: Duration = Duration::from_secs(1);

/// Real time no mouse button may have been down before the buttons are enabled, so a button held
/// or clicked again and again through the end of the match chooses nothing.
pub const RESULT_PRESS_QUIET: Duration = Duration::from_millis(500);

/// Whether the buttons of the window on screen take input yet.
///
/// Once enabled they stay enabled until the verdict changes or the window goes. A button is only
/// enabled on a frame with no mouse button down, so every press they see began after that. The
/// signs of a network match, whose `V` is not a verdict, wait in the same way.
#[derive(Debug)]
pub struct ResultArming<V = ViewerResult> {
    verdict: Option<V>,
    shown: Duration,
    quiet: Duration,
    armed: bool,
}

impl<V> Default for ResultArming<V> {
    fn default() -> Self {
        Self {
            verdict: None,
            shown: Duration::ZERO,
            quiet: Duration::ZERO,
            armed: false,
        }
    }
}

impl<V: PartialEq> ResultArming<V> {
    /// Advances by one frame of `delta` real time, on which the window shows `verdict` and
    /// `mouse_down` says whether any mouse button was down, and returns whether the buttons are
    /// enabled.
    pub(crate) fn advance(&mut self, verdict: V, delta: Duration, mouse_down: bool) -> bool {
        if self.verdict.as_ref() == Some(&verdict) {
            self.shown = self.shown.saturating_add(delta);
            self.quiet = self.quiet.saturating_add(delta);
        } else {
            *self = Self {
                verdict: Some(verdict),
                ..Self::default()
            };
        }
        if mouse_down {
            self.quiet = Duration::ZERO;
        }
        self.armed |= self.shown >= RESULT_INPUT_DELAY && self.quiet >= RESULT_PRESS_QUIET;
        self.armed
    }
}

/// What a match's standing means to one viewer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewerResult {
    /// The viewer is the last player standing.
    Victory,
    /// The match ended with another player standing.
    Defeat,
    /// The last players all fell on one tick, or nobody made progress for too long, which
    /// [`match_notices`](super::match_notices) then says.
    Draw,
    /// The viewer is out of a match that others still play.
    Eliminated,
}

impl ViewerResult {
    /// The word the screen shows.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Victory => "Victory",
            Self::Defeat => "Defeat",
            Self::Draw => "Draw",
            Self::Eliminated => "Eliminated",
        }
    }

    /// The colour of the word.
    const fn color(self) -> egui::Color32 {
        match self {
            Self::Victory => egui::Color32::from_rgb(140, 230, 150),
            Self::Defeat | Self::Eliminated => egui::Color32::from_rgb(255, 120, 100),
            Self::Draw => egui::Color32::from_rgb(240, 210, 130),
        }
    }
}

/// A part of the line that says by name how a network match ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    /// The viewer's name.
    Own,
    /// The other player's name.
    Peer,
    /// Words between the names.
    Words(&'static str),
}

/// The line that says by name what `verdict` means for a match of two players. `surrendered` says
/// whether whoever lost gave the match up.
const fn named_outcome(verdict: ViewerResult, surrendered: bool) -> &'static [Part] {
    use Part::{Own, Peer, Words};
    match (verdict, surrendered) {
        (ViewerResult::Victory, true) => &[Peer, Words(" surrendered.\n"), Own, Words(" won.")],
        (ViewerResult::Victory, false) => &[Own, Words(" won against "), Peer, Words(".")],
        (ViewerResult::Defeat, true) => &[Own, Words(" surrendered.\n"), Peer, Words(" won.")],
        (ViewerResult::Defeat, false) => &[Peer, Words(" won against "), Own, Words(".")],
        (ViewerResult::Draw, _) => &[Words("Neither "), Own, Words(" nor "), Peer, Words(" won.")],
        (ViewerResult::Eliminated, _) => &[],
    }
}

/// [`named_outcome`] with the names of `players`, each in its colour of `palette`.
fn outcome_line(
    forms: &Forms<'_>,
    parts: &[Part],
    players: &Players,
    palette: Option<&PlayerPalette>,
) -> egui::text::LayoutJob {
    let mut line = egui::text::LayoutJob::default();
    for part in parts {
        let (text, color) = match part {
            Part::Own | Part::Peer => {
                let named = if *part == Part::Own {
                    &players.own
                } else {
                    &players.peer
                };
                (named.shown(), look::owner_color(palette, named.player))
            }
            Part::Words(words) => (*words, look::TEXT),
        };
        line.append(text, 0.0, forms.strong_format(forms::HEAD_SIZE, color));
    }
    line
}

/// What `result` means to `viewer`, or `None` while the viewer is still playing.
///
/// `players` is indexed by player slot, and only `viewer`'s own slot is read. A viewer outside the
/// slots has nothing to be defeated in, so an ongoing match shows them nothing.
///
/// A viewer who fell before a larger match ended in a draw reads `Draw`, because the simulation
/// records who has fallen and not when.
#[must_use]
pub fn viewer_result(
    result: MatchResult,
    players: &[PlayerStatusView; MAX_PLAYERS],
    viewer: PlayerId,
) -> Option<ViewerResult> {
    match result {
        MatchResult::InProgress => viewer
            .slot()
            .is_some_and(|slot| players[slot.index()].defeated)
            .then_some(ViewerResult::Eliminated),
        MatchResult::Victory { winner, .. } if winner == viewer => Some(ViewerResult::Victory),
        MatchResult::Victory { .. } => Some(ViewerResult::Defeat),
        MatchResult::Draw { .. } => Some(ViewerResult::Draw),
    }
}

/// The tick `result` ended on, or `None` while the match is in progress.
const fn final_tick(result: MatchResult) -> Option<Tick> {
    match result {
        MatchResult::InProgress => None,
        MatchResult::Victory { tick, .. } | MatchResult::Draw { tick } => Some(tick),
    }
}

/// The verdict on screen, as of the latest refresh.
#[derive(Resource, Debug, Default)]
pub struct ResultScreen {
    verdict: Option<ViewerResult>,
    /// Tick `length_line` was written for.
    written: Option<Tick>,
    length_line: String,
    /// The match `gave_up` is about.
    generation: Option<SessionGeneration>,
    /// Who has given the match up, one bit per player slot.
    gave_up: u64,
}

impl ResultScreen {
    /// What the screen is showing the viewer, if anything.
    #[must_use]
    pub const fn verdict(&self) -> Option<ViewerResult> {
        self.verdict
    }

    /// Remembers who gave up in the latest frame of the match `generation`: the verdict may be
    /// presented some frames after the surrender.
    fn note_surrenders(&mut self, generation: Option<SessionGeneration>, players: &[PlayerId]) {
        if self.generation != generation {
            self.generation = generation;
            self.gave_up = 0;
        }
        for slot in players.iter().filter_map(|player| player.slot()) {
            self.gave_up |= 1 << slot.index();
        }
    }

    /// Whether `player` has given the match up.
    pub(crate) fn has_surrendered(&self, player: PlayerId) -> bool {
        let slot = player.slot();
        slot.is_some_and(|slot| self.gave_up & (1 << slot.index()) != 0)
    }

    /// The parts of the line that says who of `players` won, or nothing while that is open.
    fn named_outcome(&self, players: &Players) -> &'static [Part] {
        let Some(verdict) = self.verdict else {
            return &[];
        };
        let loser = if verdict == ViewerResult::Victory {
            &players.peer
        } else {
            &players.own
        };
        named_outcome(verdict, self.has_surrendered(loser.player))
    }

    /// The cached match length. Empty while a match goes on, which an eliminated viewer sees.
    #[must_use]
    pub fn length_line(&self) -> &str {
        &self.length_line
    }

    /// The cached text buffer, as `(name, address, capacity)`.
    ///
    /// Evidence for the steady-state tests that a refresh reuses storage. Not part of the HUD's
    /// interface.
    #[doc(hidden)]
    pub fn retained_buffers(&self) -> impl Iterator<Item = (&'static str, usize, usize)> + '_ {
        std::iter::once((
            "result.length_line",
            self.length_line.as_ptr().addr(),
            self.length_line.capacity(),
        ))
    }

    /// Brings the screen up to date, rewriting the text only when the final tick changed.
    fn update(
        &mut self,
        result: MatchResult,
        players: &[PlayerStatusView; MAX_PLAYERS],
        viewer: PlayerId,
    ) {
        self.verdict = viewer_result(result, players, viewer);
        let tick = final_tick(result);
        if self.written == tick {
            return;
        }
        self.written = tick;
        self.length_line.clear();
        if let Some(tick) = tick {
            self.length_line.push_str("Match length ");
            write_clock(&mut self.length_line, clock_seconds(tick));
        }
    }

    /// Shows nothing, for when there is no viewer.
    fn clear(&mut self) {
        self.verdict = None;
        self.written = None;
        self.length_line.clear();
    }
}

/// Brings [`ResultScreen`] up to date with the presented snapshot.
///
/// Constant time, with no allocation unless the match has just ended.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn refresh_result_screen(
    session: Res<'_, BattleSession>,
    model: Res<'_, HudModel>,
    mut screen: ResMut<'_, ResultScreen>,
) {
    screen.note_surrenders(session.commands.generation(), &session.surrenders);
    let Some(viewer) = model.viewer else {
        screen.clear();
        return;
    };
    let presented = session.frames.presented();
    screen.update(presented.match_result, &presented.players, viewer);
}

/// What the player pressed on the result window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResultChoice {
    PlayAgain,
    Setup,
    Exit,
}

/// Draws the result window, if there is a verdict and no failure to show instead, and acts on it.
///
/// Runs after [`battle_hud_system`](super::panels::battle_hud_system), so [`HudGeometry::failure`]
/// says whether a banner was drawn on this frame. The buttons take input only once [`ResultArming`]
/// enables them.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
#[expect(
    clippy::too_many_arguments,
    reason = "each Bevy system parameter is a separate declared data dependency"
)]
pub fn battle_result_system(
    mut contexts: EguiContexts<'_, '_>,
    screen: Res<'_, ResultScreen>,
    mut load: ResMut<'_, MatchLoad>,
    mut setup: ResMut<'_, SkirmishSetup>,
    mut geometry: ResMut<'_, HudGeometry>,
    mut exit: EventWriter<'_, AppExit>,
    time: Res<'_, Time<Real>>,
    mouse: Res<'_, ButtonInput<MouseButton>>,
    (mut arming, mut net, dress, palette): (
        Local<'_, ResultArming>,
        ResMut<'_, NetScreens>,
        ScreenDress<'_>,
        Option<Res<'_, PlayerPalette>>,
    ),
) {
    let (Some(verdict), None) = (screen.verdict(), geometry.failure) else {
        *arming = ResultArming::default();
        return;
    };
    // `lab_ui_system` reports a live window without a context.
    let Some(ctx) = contexts.try_ctx_mut() else {
        return;
    };
    let mouse_down =
        mouse.get_pressed().next().is_some() || mouse.get_just_pressed().next().is_some();
    geometry.result_ready = arming.advance(verdict, time.delta(), mouse_down);
    let forms = dress.forms().shrunk_to(ctx.screen_rect().size());
    let names = net.players().map(|players| {
        let parts = screen.named_outcome(players);
        outcome_line(&forms, parts, players, palette.as_deref())
    });
    let lines = (names, screen.length_line());
    let again = if net.is_on() {
        Again {
            offered: net.has_decided_match(),
            possible: net.can_play_again(),
            note: Some(net.result_note().unwrap_or_default()),
        }
    } else {
        Again {
            offered: true,
            possible: true,
            note: None,
        }
    };
    match draw_result_window(ctx, &forms, verdict, lines, &again, &mut geometry) {
        Some(ResultChoice::PlayAgain) if net.is_on() => {
            net.play_again();
            setup.request_open();
        }
        Some(ResultChoice::PlayAgain) => load.request_rematch(),
        Some(ResultChoice::Setup) => setup.request_open(),
        Some(ResultChoice::Exit) => {
            exit.send(AppExit::Success);
        }
        None => {}
    }
}

/// How the window offers another match.
struct Again {
    offered: bool,
    /// Whether the button takes a press. The other player of a network match may have gone.
    possible: bool,
    /// Over a network, what there is to say of the other player. It has its line even while it is
    /// empty, so that news moves no button under the pointer.
    note: Option<String>,
}

/// Draws the window in the middle of the world rectangle, and returns what was pressed. `names`
/// says who won a network match.
fn draw_result_window(
    ctx: &egui::Context,
    forms: &Forms<'_>,
    verdict: ViewerResult,
    (names, length_line): (Option<egui::text::LayoutJob>, &str),
    again: &Again,
    geometry: &mut HudGeometry,
) -> Option<ResultChoice> {
    let mut choice = None;
    // The width stays where the words shrink, so that long names take fewer lines there.
    let width = if names.is_some() {
        NAMED_WINDOW_WIDTH
    } else {
        RESULT_WINDOW_WIDTH
    };
    let window = egui::Window::new("battle_result")
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .movable(false)
        .default_width(width)
        .constrain_to(ctx.available_rect())
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .frame(egui::Frame::NONE)
        .show(ctx, |ui| {
            forms.sheet(ui, verdict.color(), |ui| {
                ui.set_width(width);
                ui.vertical_centered(|ui| {
                    ui.label(forms.strong(verdict.title(), VERDICT_SIZE, verdict.color()));
                    if let Some(names) = names.filter(|names| !names.is_empty()) {
                        geometry.result_names = Some(ui.label(names).rect);
                    }
                    if !length_line.is_empty() {
                        ui.label(forms.words(length_line, forms::HEAD_SIZE, look::TEXT));
                    }
                    if let Some(note) = &again.note {
                        // An empty text has the height of a line too.
                        let note = forms.strong(note, forms::LINE_SIZE, look::BRIGHT);
                        geometry.result_note = Some(ui.label(note).rect);
                    }
                    ui.add_space(forms.points(8.0));
                    let ready = geometry.result_ready;
                    let button = |ui: &mut egui::Ui, words, weight, possible| {
                        let ready = ready && possible;
                        let button = forms.button(ui, words, BUTTON_SIZE, weight, ready);
                        let place = visible(&button, ui.clip_rect());
                        (button.clicked(), place)
                    };
                    let (mut clicked, mut setup) = (false, Weight::Main);
                    if again.offered {
                        (clicked, geometry.play_again) =
                            button(ui, "Play again", Weight::Main, again.possible);
                        setup = Weight::Plain;
                    }
                    if clicked {
                        choice = Some(ResultChoice::PlayAgain);
                    }
                    (clicked, geometry.setup) = button(ui, "Match setup", setup, true);
                    if clicked {
                        choice = Some(ResultChoice::Setup);
                    }
                    (clicked, geometry.exit) = button(ui, "Exit", Weight::Plain, true);
                    if clicked {
                        choice = Some(ResultChoice::Exit);
                    }
                });
            });
        });
    geometry.result = window.map(|shown| shown.response.rect);
    choice
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skirmish::network::view::Role;

    const VIEWER: PlayerId = PlayerId(2);
    const OTHER: PlayerId = PlayerId(5);
    const END: Tick = Tick(1_525);

    fn players(defeated: &[PlayerId]) -> [PlayerStatusView; 8] {
        let mut players = [PlayerStatusView::default(); 8];
        for player in defeated {
            players[usize::from(player.0)].defeated = true;
        }
        players
    }

    #[test]
    fn every_standing_has_one_meaning_for_the_viewer() {
        let won = MatchResult::Victory {
            winner: VIEWER,
            tick: END,
        };
        let lost = MatchResult::Victory {
            winner: OTHER,
            tick: END,
        };
        let draw = MatchResult::Draw { tick: END };
        let progress = MatchResult::InProgress;
        let table = [
            (progress, vec![], None),
            (progress, vec![OTHER], None),
            (progress, vec![VIEWER], Some(ViewerResult::Eliminated)),
            (won, vec![OTHER], Some(ViewerResult::Victory)),
            (lost, vec![VIEWER], Some(ViewerResult::Defeat)),
            // A viewer eliminated earlier learns the end as any other loser does.
            (lost, vec![], Some(ViewerResult::Defeat)),
            (draw, vec![VIEWER, OTHER], Some(ViewerResult::Draw)),
            (draw, vec![], Some(ViewerResult::Draw)),
        ];
        for (result, defeated, expected) in table {
            assert_eq!(
                viewer_result(result, &players(&defeated), VIEWER),
                expected,
                "{result:?} with {defeated:?} defeated"
            );
        }
    }

    #[test]
    fn a_viewer_outside_the_slots_is_never_eliminated() {
        let everyone = [PlayerStatusView {
            defeated: true,
            ..PlayerStatusView::default()
        }; 8];
        assert_eq!(
            viewer_result(MatchResult::InProgress, &everyone, PlayerId(8)),
            None
        );
    }

    #[test]
    fn the_verdict_reads_no_other_players_slot() {
        let mut others = [PlayerStatusView {
            minerals: 999,
            gas: 999,
            supply_used: sim_types::Supply::whole(9),
            supply_max: sim_types::Supply::whole(9),
            defeated: true,
            ..PlayerStatusView::default()
        }; 8];
        others[usize::from(VIEWER.0)] = PlayerStatusView::default();
        let plain = players(&[]);
        for result in [
            MatchResult::InProgress,
            MatchResult::Draw { tick: END },
            MatchResult::Victory {
                winner: OTHER,
                tick: END,
            },
        ] {
            assert_eq!(
                viewer_result(result, &others, VIEWER),
                viewer_result(result, &plain, VIEWER)
            );
        }
    }

    #[test]
    fn the_title_of_every_result_is_its_word() {
        for (result, title) in [
            (ViewerResult::Victory, "Victory"),
            (ViewerResult::Defeat, "Defeat"),
            (ViewerResult::Draw, "Draw"),
            (ViewerResult::Eliminated, "Eliminated"),
        ] {
            assert_eq!(result.title(), title);
        }
    }

    #[test]
    fn the_length_is_the_final_tick_at_the_simulation_rate() {
        let mut screen = ResultScreen::default();
        screen.update(MatchResult::Draw { tick: END }, &players(&[]), VIEWER);
        assert_eq!(screen.verdict(), Some(ViewerResult::Draw));
        // 1525 ticks of 40 ms are 61 seconds.
        assert_eq!(screen.length_line(), "Match length 1:01");
    }

    #[test]
    fn an_eliminated_viewer_sees_no_length_until_the_match_ends() {
        let mut screen = ResultScreen::default();
        let fallen = players(&[VIEWER]);
        screen.update(MatchResult::InProgress, &fallen, VIEWER);
        assert_eq!(screen.verdict(), Some(ViewerResult::Eliminated));
        assert_eq!(screen.length_line(), "");

        let end = MatchResult::Victory {
            winner: OTHER,
            tick: END,
        };
        screen.update(end, &fallen, VIEWER);
        assert_eq!(screen.verdict(), Some(ViewerResult::Defeat));
        assert_eq!(screen.length_line(), "Match length 1:01");
    }

    #[test]
    fn an_unchanged_verdict_keeps_its_storage() {
        let mut screen = ResultScreen::default();
        let end = MatchResult::Draw { tick: END };
        screen.update(end, &players(&[]), VIEWER);
        let storage = (screen.length_line.as_ptr(), screen.length_line.capacity());
        for _ in 0..100 {
            screen.update(end, &players(&[]), VIEWER);
        }
        assert_eq!(
            (screen.length_line.as_ptr(), screen.length_line.capacity()),
            storage
        );
    }

    /// Frames of `frame` each until the buttons are enabled, with the mouse down on the frames
    /// `down` names.
    fn frames_until_ready(arming: &mut ResultArming, down: impl Fn(u32) -> bool) -> u32 {
        let frame = Duration::from_millis(100);
        (0..100)
            .find(|at| arming.advance(ViewerResult::Victory, frame, down(*at)))
            .unwrap_or(100)
    }

    #[test]
    fn the_buttons_wait_for_the_delay_and_a_quiet_mouse() {
        // Left alone they are enabled after the delay.
        assert_eq!(
            frames_until_ready(&mut ResultArming::default(), |_| false),
            10
        );
        // A button held to frame 29 keeps them off until the quiet time after it.
        assert_eq!(
            frames_until_ready(&mut ResultArming::default(), |at| at < 30),
            34
        );
        // So does clicking faster than the quiet time, for as long as it goes on.
        let clicking = |at: u32| at < 40 && at.is_multiple_of(3);
        assert_eq!(
            frames_until_ready(&mut ResultArming::default(), clicking),
            44
        );
    }

    #[test]
    fn enabled_buttons_stay_enabled_until_the_verdict_changes() {
        let mut arming = ResultArming::default();
        let delta = RESULT_INPUT_DELAY;
        assert!(!arming.advance(ViewerResult::Eliminated, delta, false));
        assert!(arming.advance(ViewerResult::Eliminated, delta, false));
        assert!(arming.advance(ViewerResult::Eliminated, delta, true));
        assert!(!arming.advance(ViewerResult::Defeat, delta, false));
        assert!(arming.advance(ViewerResult::Defeat, delta, false));
    }

    #[test]
    fn a_new_match_in_progress_shows_nothing() {
        let mut screen = ResultScreen::default();
        screen.update(MatchResult::Draw { tick: END }, &players(&[]), VIEWER);
        screen.update(MatchResult::InProgress, &players(&[]), VIEWER);
        assert_eq!(screen.verdict(), None);
        assert_eq!(screen.length_line(), "");
    }

    /// Ada, the viewer, in slot 2 against `other` in slot 5.
    fn against(other: &str) -> Result<Players, Box<dyn std::error::Error>> {
        between("Ada", other)
    }

    /// `own`, the viewer, in slot 2 against `other` in slot 5.
    fn between(own: &str, other: &str) -> Result<Players, Box<dyn std::error::Error>> {
        use lockstep::{Label, MatchSetup, RulesDigest, Seat, Slug};
        let seat = |player: PlayerId, name| -> Result<Seat, Box<dyn std::error::Error>> {
            Ok(Seat {
                slot: player.slot().ok_or("a slot")?,
                name: Label::new(name)?,
                loadout: Slug::new("reds")?,
            })
        };
        let setup = MatchSetup {
            map: Slug::new("pit")?,
            map_digest: RulesDigest(1),
            seed: 9,
            host: seat(VIEWER, own)?,
            guest: seat(OTHER, other)?,
        };
        Ok(Players::of(&setup, Role::Host))
    }

    fn line_of(screen: &ResultScreen, players: &Players) -> egui::text::LayoutJob {
        let fonts = look::HudFonts::default();
        let forms = Forms::over_a_match(look::HudArt {
            fonts: &fonts,
            pictures: None,
        });
        outcome_line(&forms, screen.named_outcome(players), players, None)
    }

    #[test]
    fn a_network_match_says_by_name_who_won_and_who_gave_up(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let names = against("Ben")?;
        let victory = |winner| MatchResult::Victory { winner, tick: END };
        let draw = MatchResult::Draw { tick: END };
        for (result, gave_up, expected) in [
            (MatchResult::InProgress, None, ""),
            (victory(VIEWER), None, "Ada won against Ben."),
            (victory(VIEWER), Some(OTHER), "Ben surrendered.\nAda won."),
            (victory(OTHER), None, "Ben won against Ada."),
            (victory(OTHER), Some(VIEWER), "Ada surrendered.\nBen won."),
            (draw, None, "Neither Ada nor Ben won."),
        ] {
            let mut screen = ResultScreen::default();
            // The surrender is told on one frame only, before its result is presented.
            screen.note_surrenders(None, gave_up.as_slice());
            screen.note_surrenders(None, &[]);
            screen.update(result, &players(&[]), VIEWER);
            assert_eq!(line_of(&screen, &names).text, expected);
            // A surrender says nothing about the next match.
            let next = Some(SessionGeneration::FIRST);
            screen.note_surrenders(next, &[]);
            assert!(!line_of(&screen, &names).text.contains("surrendered"));
        }
        Ok(())
    }

    #[test]
    fn names_of_every_kind_stay_plain_text_inside_the_window(
    ) -> Result<(), Box<dyn std::error::Error>> {
        for name in [
            "WWWWWWWWWWWWWWWWWWWWWWWW",
            "<b>Ben</b>",
            "\u{9F8D}\u{9F8D}\u{9F8D}",
        ] {
            let names = against(name)?;
            let mut screen = ResultScreen::default();
            screen.note_surrenders(None, &[OTHER]);
            let won = MatchResult::Victory {
                winner: VIEWER,
                tick: END,
            };
            screen.update(won, &players(&[]), VIEWER);
            let line = line_of(&screen, &names);
            assert_eq!(line.text, format!("{name} surrendered.\nAda won."));
            let mut geometry = HudGeometry::default();
            let context = egui::Context::default();
            for _ in 0..3 {
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 720.0),
                    )),
                    ..egui::RawInput::default()
                };
                let _ = context.run(input, |context| {
                    let fonts = look::HudFonts::default();
                    let forms = Forms::over_a_match(look::HudArt {
                        fonts: &fonts,
                        pictures: None,
                    });
                    let lines = (Some(line.clone()), "Match length 1:01");
                    let verdict = ViewerResult::Victory;
                    let again = Again {
                        offered: true,
                        possible: true,
                        note: Some(format!("{name}'s game does not answer at the moment.")),
                    };
                    draw_result_window(context, &forms, verdict, lines, &again, &mut geometry);
                });
            }
            let window = geometry.result.ok_or("the window")?;
            let words = geometry.result_names.ok_or("the names")?;
            let note = geometry.result_note.ok_or("the note")?;
            assert!(window.contains_rect(words), "{words:?} in {window:?}");
            assert!(window.contains_rect(note), "{note:?} in {window:?}");
        }
        Ok(())
    }

    /// The HUD takes 208 points of the height of any window. That leaves 332 on a laptop's screen at
    /// twice the scale, and 272 below a title bar and above a task bar.
    #[test]
    fn the_longest_words_push_no_button_out_of_a_small_window(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let name = "WWWWWWWWWWWWWWWWWWWWWWWW";
        let names = between(name, name)?;
        let draw = MatchResult::Draw { tick: END };
        let won = MatchResult::Victory {
            winner: VIEWER,
            tick: END,
        };
        for (result, gave_up) in [(draw, None), (won, Some(OTHER))] {
            let mut screen = ResultScreen::default();
            screen.note_surrenders(None, gave_up.as_slice());
            screen.update(result, &players(&[]), VIEWER);
            for height in [540.0, 480.0] {
                let size = egui::vec2(960.0, height);
                let context = egui::Context::default();
                let mut geometry = HudGeometry::default();
                for _ in 0..3 {
                    let input = egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                        ..egui::RawInput::default()
                    };
                    let _ = context.run(input, |context| {
                        egui::TopBottomPanel::bottom("hud")
                            .exact_height(208.0)
                            .show(context, |_| {});
                        let fonts = look::HudFonts::default();
                        let forms = Forms::over_a_match(look::HudArt {
                            fonts: &fonts,
                            pictures: None,
                        })
                        .shrunk_to(size);
                        let parts = screen.named_outcome(&names);
                        let line = outcome_line(&forms, parts, &names, None);
                        let lines = (Some(line), "Match length 1:01:01");
                        let verdict = ViewerResult::Victory;
                        let again = Again {
                            offered: true,
                            possible: true,
                            note: Some(format!("{name}'s game does not answer at the moment.")),
                        };
                        draw_result_window(context, &forms, verdict, lines, &again, &mut geometry);
                    });
                }
                let room =
                    egui::Rect::from_min_size(egui::Pos2::ZERO, size - egui::vec2(0.0, 208.0));
                for button in [geometry.play_again, geometry.setup, geometry.exit] {
                    let button = button.ok_or("a button out of sight")?;
                    assert!(room.contains_rect(button), "{button:?} in {room:?}");
                    assert!(
                        button.width() >= 172.0 && button.height() >= 28.0,
                        "none cut off: {button:?}"
                    );
                }
            }
        }
        Ok(())
    }

    #[test]
    fn clearing_forgets_the_verdict_and_its_text() {
        let mut screen = ResultScreen::default();
        screen.update(MatchResult::Draw { tick: END }, &players(&[]), VIEWER);
        screen.clear();
        assert_eq!(screen.verdict(), None);
        assert_eq!(screen.length_line(), "");
        screen.update(MatchResult::Draw { tick: END }, &players(&[]), VIEWER);
        assert_eq!(screen.length_line(), "Match length 1:01");
    }
}
