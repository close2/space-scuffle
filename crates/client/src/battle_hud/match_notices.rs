//! The notices at the top of the world: the rules that end a match, an interruption and the first
//! hint.
//!
//! # Responsibility
//! Owns the lines at the top of the world that say a stalemate's countdown and why the match was
//! then a draw, and that a player without a town hall is, or is about to be, revealed
//! (`sim_core::match_state`), and draws them. A network match whose connection was interrupted has
//! a line above them that says for how long. Below them stands the line that tells a newcomer how
//! to mine or what brings more larvae, while [`first_hint`](super::first_hint) finds it due.
//!
//! # How it fits
//! ```text
//! CollectIntent        draw_match_notices, after the panels and the network match's sign, and before the
//!                      world is measured
//! PreparePresentation  refresh_match_notices, after refresh_hud_model
//! ```
//! Unlike the lines of the [`feed`](super::feed), which report an event and fade, a notice stands
//! for as long as its rule applies, with three exceptions: that an opponent is revealed can last to
//! the end of the match, so it is said for [`OPPONENT_REVEALED_SECONDS`] when it begins and no
//! more, and an interruption is told for [`INTERRUPTION_TOLD`] once it is over. The first
//! hint goes when it has done its work. A notice takes no input, so a click on it lands in the world.
//!
//! The sign of a match that is paused or interrupted has the same place. Where the two would meet, the
//! notices stand right above it, or below it if there is no room above.
//!
//! # Invariants
//! - The notices follow the presented snapshot, so they agree with the clock and the result window.
//! - Of another player they say only that a structure owner is revealed, which every opponent is
//!   told by the rule itself.
//! - In a match over a network they call the other player by name.
//! - The advice to start a town hall stands only where the viewer has a unit that can
//!   ([`HudModel::can_found_hall`]).
//! - A frame on which no line changes rewrites nothing and allocates nothing. A running countdown
//!   rewrites its line in place once a second.

use std::time::Duration;

use bevy::prelude::*;
use bevy_egui::{egui, EguiContexts};
use lockstep::Wait;
use sim_types::{MatchResult, PlayerId, RenderSnapshot};

use super::catalog::CommandCatalog;
use super::first_hint::{FirstHint, Hint};
use super::look::{HudArt, HudFonts};
use super::model::{write_clock, HudModel};
use super::panels::message;
use super::HudGeometry;
use crate::battle_pipeline::clock::SIM_TICK_PERIOD;
use crate::battle_pipeline::session::BattleSession;
use crate::net_match::{Interruption, NetMatch};
use crate::skirmish::network::draw::NetGeometry;
use crate::skirmish::network::NetScreens;

/// Gap between the top of the world and the notices, in egui points. It leaves room above for the
/// note on a refused site.
const NOTICE_MARGIN: f32 = 52.0;

/// Gap between the notices and the sign they would otherwise cover, in egui points.
const SIGN_GAP: f32 = 8.0;

/// Backdrop of the notices, so they read on any ground.
const NOTICE_BACKDROP: egui::Color32 = egui::Color32::from_black_alpha(190);

/// Colour of a notice.
const NOTICE_COLOR: egui::Color32 = egui::Color32::from_rgb(240, 210, 130);

/// Most notices at once: one of an interruption, one of the stalemate rule, one of the reveal rule
/// and the first hint.
const NOTICES: usize = 4;

/// How long the line about a revealed opponent stays after the reveal begins, in seconds of
/// real time, as the feed's lines age.
pub const OPPONENT_REVEALED_SECONDS: f32 = 10.0;

/// How long the line about an interruption stays once the match goes on. Whoever wakes a computer
/// may have to unlock it first.
pub const INTERRUPTION_TOLD: Duration = Duration::from_secs(20);

/// What one notice says to the viewer. Times are whole seconds, rounded up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Notice {
    /// The connection to the other player was interrupted for this many seconds.
    Interrupted(u64),
    /// The other player's game was closed and is back, after this many seconds.
    OpponentBack(u64),
    /// The match is a draw in this many seconds unless somebody makes progress.
    StalemateIn(u64),
    /// The match was a draw because nobody made progress.
    Stalemate,
    /// The viewer's structures are revealed in `seconds`; `can_found` while they can prevent it.
    RevealIn { seconds: u64, can_found: bool },
    /// The viewer's structures are revealed; `can_found` while they can end it.
    Revealed { can_found: bool },
    /// Another player's structures are revealed, and Space looks at them
    /// ([`crate::minimap::revealed`]).
    OpponentRevealed,
    /// What a newcomer needs next.
    Hint(Hint),
}

impl Notice {
    /// Appends the notice's words to `line`, with names of things from `catalog`. `peer` is the
    /// other player of a match over a network.
    fn write(self, line: &mut String, catalog: &CommandCatalog, peer: Option<&str>) {
        match self {
            Self::Interrupted(seconds) => {
                line.push_str("The connection was interrupted for ");
                line.push_str(&length_words(seconds));
            }
            Self::OpponentBack(seconds) => {
                line.push_str(peer.unwrap_or("Your opponent"));
                line.push_str(" is back. The match stood still for ");
                line.push_str(&length_words(seconds));
            }
            Self::StalemateIn(seconds) => {
                line.push_str("Stalemate: draw in ");
                write_clock(line, seconds);
                line.push_str(" unless a player mines, builds or destroys a structure");
            }
            Self::Stalemate => {
                line.push_str("Stalemate: nobody mined, built or destroyed a structure");
            }
            Self::RevealIn { seconds, can_found } => {
                line.push_str("No town hall: your buildings are revealed in ");
                write_clock(line, seconds);
                if can_found {
                    line.push_str(" unless you start one");
                }
            }
            Self::Revealed { can_found } => {
                line.push_str("Your buildings are revealed");
                if can_found {
                    line.push_str(" until you start a town hall");
                }
            }
            Self::OpponentRevealed => {
                line.push_str(peer.unwrap_or("An opponent"));
                line.push_str(" has no town hall: their buildings are revealed. Space looks there");
            }
            Self::Hint(hint) => hint.write(line, catalog),
        }
    }
}

/// `seconds` in words: `58 s`, `2 min`, `1 min 30 s`.
fn length_words(seconds: u64) -> String {
    match (seconds / 60, seconds % 60) {
        (0, rest) => format!("{rest} s"),
        (minutes, 0) => format!("{minutes} min"),
        (minutes, rest) => format!("{minutes} min {rest} s"),
    }
}

/// What the running match has to tell of an interruption, for a while after it. While the match
/// counts down, its sign stands in this place.
fn interruption(latest: Option<Interruption>, wait: Option<Wait>) -> Option<Notice> {
    if matches!(wait, Some(Wait::Resuming(_))) {
        return None;
    }
    let latest = latest?;
    let seconds = (latest.length + Duration::from_millis(500)).as_secs();
    let notice = if latest.returned {
        Notice::OpponentBack(seconds)
    } else {
        Notice::Interrupted(seconds)
    };
    (latest.ago < INTERRUPTION_TOLD).then_some(notice)
}

/// `ticks` of match time in seconds, rounded up, so a countdown never shows zero.
fn seconds_left(ticks: u32) -> u64 {
    let period = u64::from(SIM_TICK_PERIOD.subsec_millis());
    (u64::from(ticks) * period).div_ceil(1_000)
}

/// What `frame` has to tell `viewer`, who can raise a town hall if `can_found`: behind the place
/// of an interruption's notice the stalemate rule's, the reveal rule's, then `hint`.
///
/// A viewer who is out of the match is told of none of them.
fn notices(
    frame: &RenderSnapshot,
    viewer: PlayerId,
    can_found: bool,
    hint: Option<Hint>,
) -> [Option<Notice>; NOTICES] {
    let own = viewer.slot().map(|slot| frame.players[slot.index()]);
    let Some(own) = own.filter(|own| !own.defeated) else {
        return [None; NOTICES];
    };
    match frame.match_result {
        MatchResult::Victory { .. } => return [None; NOTICES],
        // A stalemate defeats nobody; a draw by falling together defeats the viewer too.
        MatchResult::Draw { .. } => return [None, Some(Notice::Stalemate), None, None],
        MatchResult::InProgress => {}
    }
    let stalemate = frame
        .stalemate_ticks_left
        .map(|ticks| Notice::StalemateIn(seconds_left(ticks)));
    let reveal = if own.revealed {
        Some(Notice::Revealed { can_found })
    } else if let Some(ticks) = own.reveal_ticks_left {
        let seconds = seconds_left(ticks);
        Some(Notice::RevealIn { seconds, can_found })
    } else {
        // The viewer is not revealed, so whoever is, is another player.
        let revealed = frame.players.iter().any(|player| player.revealed);
        revealed.then_some(Notice::OpponentRevealed)
    };
    [None, stalemate, reveal, hint.map(Notice::Hint)]
}

/// The players other than `viewer` whom `frame` shows revealed, one bit per player slot.
pub(crate) fn revealed_opponents(frame: &RenderSnapshot, viewer: PlayerId) -> u64 {
    let own = viewer.slot().map(sim_types::PlayerSlot::index);
    frame
        .players
        .iter()
        .enumerate()
        .filter(|(index, player)| player.revealed && Some(*index) != own)
        .fold(0, |bits, (index, _)| bits | (1 << index))
}

/// The notices on screen, as of the latest refresh.
#[derive(Resource, Debug, Default)]
pub struct MatchNotices {
    shown: [Option<Notice>; NOTICES],
    /// The words of `shown`, index by index; empty where nothing is shown.
    lines: [String; NOTICES],
    /// The other player's name in the lines; empty against the computer.
    peer: String,
    /// The other players revealed at the latest refresh, one bit per player slot.
    revealed: u64,
    /// When the line about a revealed opponent goes, in seconds since the app started.
    revealed_until: f32,
    first_hint: FirstHint,
}

impl MatchNotices {
    /// The lines on screen, from the top.
    pub fn lines(&self) -> impl Iterator<Item = &str> {
        self.lines
            .iter()
            .map(String::as_str)
            .filter(|line| !line.is_empty())
    }

    /// Takes `name` as what the lines call the other player, and writes them anew if it is
    /// another than before.
    fn call(&mut self, name: Option<&str>) {
        let name = name.unwrap_or_default();
        if self.peer == name {
            return;
        }
        self.peer.clear();
        self.peer.push_str(name);
        self.shown = [None; NOTICES];
        self.lines.iter_mut().for_each(String::clear);
    }

    /// Shows what `frame` has to tell `viewer`, who can raise a town hall if `can_found`, at
    /// `now`, seconds since the app started, below `interruption` while the match is not decided,
    /// and `hint`; no viewer is told nothing.
    fn follow(
        &mut self,
        frame: &RenderSnapshot,
        (viewer, can_found): (Option<PlayerId>, bool),
        interruption: Option<Notice>,
        hint: Option<Hint>,
        now: f32,
        catalog: &CommandCatalog,
    ) {
        let revealed = viewer.map_or(0, |viewer| revealed_opponents(frame, viewer));
        if revealed & !self.revealed != 0 {
            self.revealed_until = now + OPPONENT_REVEALED_SECONDS;
        }
        self.revealed = revealed;
        let mut wanted = viewer.map_or([None; NOTICES], |viewer| {
            notices(frame, viewer, can_found, hint)
        });
        if viewer.is_some() && frame.match_result == MatchResult::InProgress {
            wanted[0] = interruption;
        }
        if now >= self.revealed_until {
            for notice in &mut wanted {
                notice.take_if(|notice| *notice == Notice::OpponentRevealed);
            }
        }
        self.show(wanted, catalog);
    }

    /// Shows `wanted`, with names from `catalog`, rewriting only the lines that changed.
    fn show(&mut self, wanted: [Option<Notice>; NOTICES], catalog: &CommandCatalog) {
        let peer = Some(self.peer.as_str()).filter(|name| !name.is_empty());
        for ((shown, line), wanted) in self.shown.iter_mut().zip(&mut self.lines).zip(wanted) {
            if *shown == wanted {
                continue;
            }
            *shown = wanted;
            line.clear();
            if let Some(notice) = wanted {
                notice.write(line, catalog, peer);
            }
        }
    }
}

/// Brings [`MatchNotices`] up to date with the presented snapshot.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn refresh_match_notices(
    session: Res<'_, BattleSession>,
    model: Res<'_, HudModel>,
    time: Res<'_, Time>,
    net: Option<Res<'_, NetMatch>>,
    screens: Option<Res<'_, NetScreens>>,
    mut shown: ResMut<'_, MatchNotices>,
) {
    let frame = session.frames.presented();
    let generation = session.commands.generation();
    let net = net.as_deref();
    let hint = if net.is_some_and(|net| net.drives(generation)) {
        None
    } else {
        shown
            .first_hint
            .follow(generation, &model, frame, time.elapsed_secs())
    };
    let interruption = net.and_then(|net| interruption(net.interruption(), net.wait()));
    let now = time.elapsed_secs();
    let players = screens.as_deref().and_then(NetScreens::players);
    shown.call(players.map(|players| players.peer.shown()));
    let viewer = (model.viewer, model.can_found_hall);
    shown.follow(frame, viewer, interruption, hint, now, &model.catalog);
}

/// Draws the notices at the top of the world, on an area that takes no input.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn draw_match_notices(
    mut contexts: EguiContexts<'_, '_>,
    notices: Res<'_, MatchNotices>,
    fonts: Res<'_, HudFonts>,
    net: Option<Res<'_, NetGeometry>>,
    mut geometry: ResMut<'_, HudGeometry>,
) {
    if notices.lines().next().is_none() {
        return;
    }
    // `lab_ui_system` reports a live window without a context.
    let Some(ctx) = contexts.try_ctx_mut() else {
        return;
    };
    let art = HudArt {
        fonts: &fonts,
        pictures: None,
    };
    let sign = net.and_then(|net| net.sign).or(geometry.paused);
    geometry.match_notices = draw_lines(ctx, &notices, sign, &art);
}

/// Draws the lines of `notices` clear of `sign`, and returns the place of their backdrop, or `None` if
/// there is no room for them.
///
/// They are measured unseen first: an area knows only the size it had on the frame before.
fn draw_lines(
    ctx: &egui::Context,
    notices: &MatchNotices,
    sign: Option<egui::Rect>,
    art: &HudArt<'_>,
) -> Option<egui::Rect> {
    let world = ctx.available_rect();
    let draw = |ui: &mut egui::Ui| {
        let frame = egui::Frame::new()
            .fill(NOTICE_BACKDROP)
            .corner_radius(4)
            .inner_margin(egui::Margin::symmetric(10, 6));
        let framed = frame.show(ui, |ui| {
            for line in notices.lines() {
                ui.add(message(line, NOTICE_COLOR, art).extend());
            }
        });
        framed.response.rect
    };
    let area = egui::Area::new(egui::Id::new("battle_match_notices"))
        .fixed_pos(world.left_top())
        .interactable(false)
        .show(ctx, |ui| {
            let unseen = egui::UiBuilder::new()
                .id_salt("match_notices_measure")
                .max_rect(world)
                .sizing_pass()
                .invisible();
            let size = draw(&mut ui.new_child(unseen)).size();
            let place = notice_place(world, size, sign)?;
            let placed = egui::UiBuilder::new()
                .id_salt("match_notices_lines")
                .max_rect(place);
            Some(draw(&mut ui.new_child(placed)))
        });
    area.inner
}

/// Where in `world` notices of `size` stand: near its top, or beside `sign` if that is in the way:
/// above it if they fit there, because below it they would cover the middle of the view, else below it.
/// `None` if the sign leaves no room; it is what the player must read then.
fn notice_place(
    world: egui::Rect,
    size: egui::Vec2,
    sign: Option<egui::Rect>,
) -> Option<egui::Rect> {
    let at = |top: f32| {
        let corner = egui::pos2(world.center().x - size.x / 2.0, top);
        egui::Rect::from_min_size(corner, size)
    };
    let usual = at(world.top() + NOTICE_MARGIN);
    let Some(sign) = sign.filter(|sign| sign.expand(SIGN_GAP).intersects(usual)) else {
        return Some(usual);
    };
    let above = at(sign.top() - SIGN_GAP - size.y);
    if above.top() >= world.top() {
        return Some(above);
    }
    let below = at(sign.bottom() + SIGN_GAP);
    (below.bottom() <= world.bottom()).then_some(below)
}

#[cfg(test)]
mod tests {
    use super::super::panels::{COMMAND_PANEL_HEIGHT, RESOURCE_BAR_HEIGHT};
    use super::*;
    use sim_types::Tick;

    const VIEWER: PlayerId = PlayerId(2);
    const OTHER: usize = 5;

    fn shown(frame: &RenderSnapshot) -> Vec<String> {
        let mut screen = MatchNotices::default();
        screen.show(
            notices(frame, VIEWER, true, None),
            &CommandCatalog::default(),
        );
        screen.lines().map(str::to_owned).collect()
    }

    #[test]
    fn each_rule_has_its_line_and_a_quiet_match_none() {
        let mut frame = RenderSnapshot::default();
        assert_eq!(shown(&frame), [""; 0]);

        // 26 ticks of 40 ms are a little more than a second, and one tick is not yet zero.
        for (ticks, clock) in [(1_500, "1:00"), (26, "0:02"), (25, "0:01"), (1, "0:01")] {
            frame.stalemate_ticks_left = Some(ticks);
            assert_eq!(
                shown(&frame),
                [format!(
                    "Stalemate: draw in {clock} unless a player mines, builds or destroys a \
                     structure"
                )]
            );
        }

        frame.players[OTHER].revealed = true;
        let both = shown(&frame);
        assert_eq!(both.len(), 2);
        assert_eq!(
            both[1],
            "An opponent has no town hall: their buildings are revealed. Space looks there"
        );

        // The viewer's own trouble comes before an opponent's.
        frame.players[usize::from(VIEWER.0)].reveal_ticks_left = Some(250);
        assert_eq!(
            shown(&frame)[1],
            "No town hall: your buildings are revealed in 0:10 unless you start one"
        );
        frame.players[usize::from(VIEWER.0)].reveal_ticks_left = None;
        frame.players[usize::from(VIEWER.0)].revealed = true;
        assert_eq!(
            shown(&frame)[1],
            "Your buildings are revealed until you start a town hall"
        );
    }

    #[test]
    fn a_revealed_opponent_is_told_when_it_begins_and_then_no_more() {
        let line = "An opponent has no town hall: their buildings are revealed. Space looks there";
        let mut screen = MatchNotices::default();
        let mut frame = RenderSnapshot::default();
        let mut at = |frame: &RenderSnapshot, now: f32| {
            screen.follow(
                frame,
                (Some(VIEWER), true),
                None,
                None,
                now,
                &CommandCatalog::default(),
            );
            screen.lines().map(str::to_owned).collect::<Vec<_>>()
        };
        assert_eq!(at(&frame, 100.0), [""; 0]);
        frame.players[OTHER].revealed = true;
        assert_eq!(at(&frame, 101.0), [line]);
        assert_eq!(at(&frame, 110.9), [line]);
        assert_eq!(at(&frame, 111.0), [""; 0], "ten seconds are over");
        assert_eq!(at(&frame, 800.0), [""; 0]);

        // A second opponent's reveal is news, and so is the first one's after a new hall.
        frame.players[OTHER + 1].revealed = true;
        assert_eq!(at(&frame, 801.0), [line]);
        frame.players[OTHER].revealed = false;
        frame.players[OTHER + 1].revealed = false;
        assert_eq!(at(&frame, 802.0), [""; 0]);
        frame.players[OTHER].revealed = true;
        assert_eq!(at(&frame, 900.0), [line]);
    }

    #[test]
    fn an_interruption_is_told_for_a_while_from_the_end_of_the_countdown() {
        let after = |ago, returned| {
            Some(Interruption {
                length: Duration::from_millis(23_400),
                ago: Duration::from_secs(ago),
                returned,
            })
        };
        let counts = Some(Wait::Resuming(Duration::from_secs(1)));
        assert_eq!(interruption(after(4, true), counts), None);
        let runs = Some(Wait::NotDue);
        assert_eq!(interruption(None, runs), None);
        assert_eq!(interruption(after(20, true), runs), None);
        for (returned, words) in [
            (
                true,
                "Your opponent is back. The match stood still for 23 s",
            ),
            (false, "The connection was interrupted for 23 s"),
        ] {
            let mut line = String::new();
            if let Some(told) = interruption(after(5, returned), runs) {
                told.write(&mut line, &CommandCatalog::default(), None);
            }
            assert_eq!(line, words);
        }
    }

    #[test]
    fn an_interruption_stands_above_the_rules_until_the_match_is_decided() {
        let mut screen = MatchNotices::default();
        let mut frame = RenderSnapshot {
            stalemate_ticks_left: Some(1_500),
            ..RenderSnapshot::default()
        };
        for (seconds, words) in [(4, "4 s"), (58, "58 s"), (120, "2 min"), (90, "1 min 30 s")] {
            screen.follow(
                &frame,
                (Some(VIEWER), true),
                Some(Notice::Interrupted(seconds)),
                None,
                0.0,
                &CommandCatalog::default(),
            );
            let lines: Vec<&str> = screen.lines().collect();
            assert_eq!(lines.len(), 2);
            assert_eq!(
                lines[0],
                format!("The connection was interrupted for {words}")
            );
        }
        frame.match_result = MatchResult::Victory {
            winner: VIEWER,
            tick: Tick(9),
        };
        screen.follow(
            &frame,
            (Some(VIEWER), true),
            Some(Notice::Interrupted(4)),
            None,
            0.0,
            &CommandCatalog::default(),
        );
        assert_eq!(screen.lines().next(), None);
    }

    #[test]
    fn a_viewer_who_can_start_no_town_hall_is_not_told_to() {
        let mut frame = RenderSnapshot::default();
        let mut screen = MatchNotices::default();
        let own = usize::from(VIEWER.0);
        let mut told = |frame: &RenderSnapshot, can_found| {
            let wanted = notices(frame, VIEWER, can_found, None);
            screen.show(wanted, &CommandCatalog::default());
            screen.lines().map(str::to_owned).collect::<Vec<_>>()
        };
        frame.players[own].reveal_ticks_left = Some(250);
        assert_eq!(
            told(&frame, false),
            ["No town hall: your buildings are revealed in 0:10"]
        );
        frame.players[own].reveal_ticks_left = None;
        frame.players[own].revealed = true;
        assert_eq!(told(&frame, false), ["Your buildings are revealed"]);
        assert_eq!(
            told(&frame, true),
            ["Your buildings are revealed until you start a town hall"]
        );
    }

    #[test]
    fn a_match_over_a_network_names_the_other_player() {
        let mut screen = MatchNotices::default();
        let mut frame = RenderSnapshot::default();
        frame.players[OTHER].revealed = true;
        let mut at = |name, now| {
            screen.call(name);
            screen.follow(
                &frame,
                (Some(VIEWER), true),
                Some(Notice::OpponentBack(79)),
                None,
                now,
                &CommandCatalog::default(),
            );
            screen.lines().map(str::to_owned).collect::<Vec<_>>()
        };
        assert_eq!(
            at(Some("Ben"), 0.0),
            [
                "Ben is back. The match stood still for 1 min 19 s",
                "Ben has no town hall: their buildings are revealed. Space looks there"
            ]
        );
        // A name that changes, as when a letter can be drawn only later, is written anew.
        assert!(at(Some("Bén"), 1.0)[0].starts_with("Bén is back."));
        assert!(at(None, 2.0)[0].starts_with("Your opponent is back."));
    }

    #[test]
    fn the_end_of_the_match_leaves_only_why_it_was_a_draw() {
        let mut frame = RenderSnapshot::default();
        frame.players[OTHER].revealed = true;
        frame.match_result = MatchResult::Draw { tick: Tick(9) };
        assert_eq!(
            shown(&frame),
            ["Stalemate: nobody mined, built or destroyed a structure"]
        );
        frame.players[usize::from(VIEWER.0)].defeated = true;
        assert_eq!(shown(&frame), [""; 0], "fell with the others, or before");
        frame.players[usize::from(VIEWER.0)].defeated = false;
        frame.match_result = MatchResult::Victory {
            winner: VIEWER,
            tick: Tick(9),
        };
        assert_eq!(shown(&frame), [""; 0]);
    }

    /// The signs are as high as that of a pause, of a countdown and of an interruption that asks for a new
    /// address, and stand where they do in a window of that size.
    #[test]
    fn the_notices_and_the_sign_of_a_standing_match_do_not_overlap() {
        let art = HudArt {
            fonts: &HudFonts::default(),
            pictures: None,
        };
        let catalog = CommandCatalog::default();
        let back = Some(Notice::OpponentBack(84));
        let stalemate = Some(Notice::StalemateIn(30));
        let reveal = Some(Notice::RevealIn {
            seconds: 9,
            can_found: true,
        });
        let mut hidden = Vec::new();
        for window in [
            [1920.0, 1080.0],
            [1280.0, 720.0],
            [800.0, 600.0],
            [640.0, 360.0],
        ] {
            for sign_height in [60.0, 130.0, 330.0] {
                for wanted in [[back, None, None, None], [back, stalemate, reveal, None]] {
                    let mut notices = MatchNotices::default();
                    notices.show(wanted, &catalog);
                    let context = egui::Context::default();
                    let input = egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            window.into(),
                        )),
                        ..egui::RawInput::default()
                    };
                    let mut place = None;
                    let mut world = egui::Rect::NOTHING;
                    let mut sign = egui::Rect::NOTHING;
                    let _ = context.run(input, |context| {
                        egui::TopBottomPanel::top("top")
                            .exact_height(RESOURCE_BAR_HEIGHT)
                            .show(context, |_| {});
                        egui::TopBottomPanel::bottom("bottom")
                            .exact_height(COMMAND_PANEL_HEIGHT)
                            .show(context, |_| {});
                        world = context.available_rect();
                        let middle = world.top() + 0.22 * world.height();
                        let top = (middle - sign_height / 2.0).max(0.0);
                        sign = egui::Rect::from_min_size(
                            egui::pos2(world.center().x - 220.0, top),
                            egui::vec2(440.0, sign_height),
                        );
                        place = draw_lines(context, &notices, Some(sign), &art);
                    });
                    let Some(place) = place else {
                        hidden.push((window, sign_height));
                        continue;
                    };
                    assert!(!place.intersects(sign), "{place:?} covers {sign:?}");
                    assert!(world.y_range().contains(place.top()), "{place:?}");
                    assert!(world.y_range().contains(place.bottom()), "{place:?}");
                }
            }
        }
        // Only a window that is itself hardly higher than the sign has no room for both.
        assert_ne!(hidden.len(), 0);
        for (window, sign_height) in hidden {
            assert!(
                window[1] < 400.0 && sign_height > 100.0,
                "{window:?}, {sign_height}"
            );
        }
    }
}
