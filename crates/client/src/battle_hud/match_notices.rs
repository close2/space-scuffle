//! The notices at the top of the world: the rules that end a match, and the first hint.
//!
//! # Responsibility
//! Owns the lines at the top of the world that say a stalemate's countdown and why the match was
//! then a draw, and that a player without a town hall is, or is about to be, revealed
//! (`sim_core::match_state`), and draws them. Below them stands the line that tells a newcomer how
//! to mine, while [`first_hint`](super::first_hint) finds it due.
//!
//! # How it fits
//! ```text
//! CollectIntent        draw_match_notices, after the panels and before the world is measured
//! PreparePresentation  refresh_match_notices, after refresh_hud_model
//! ```
//! Unlike the lines of the [`feed`](super::feed), which report an event and fade, a notice stands
//! for as long as its rule applies, with one exception: that an opponent is revealed can last to
//! the end of the match, so it is said for [`OPPONENT_REVEALED_SECONDS`] when it begins and no
//! more. It takes no input, so a click on it lands in the world.
//!
//! # Invariants
//! - The notices follow the presented snapshot, so they agree with the clock and the result window.
//! - Of another player they say only that a structure owner is revealed, which every opponent is
//!   told by the rule itself.
//! - A frame on which no line changes rewrites nothing and allocates nothing. A running countdown
//!   rewrites its line in place once a second.

use bevy::prelude::*;
use bevy_egui::{egui, EguiContexts};
use sim_types::{MatchResult, PlayerId, RenderSnapshot};

use super::first_hint::{FirstHint, Hint};
use super::look::{HudArt, HudFonts};
use super::model::{write_clock, HudModel};
use super::panels::message;
use super::HudGeometry;
use crate::battle_pipeline::clock::SIM_TICK_PERIOD;
use crate::battle_pipeline::session::BattleSession;
use crate::net_match::NetMatch;

/// Gap between the top of the world and the notices, in egui points. It leaves room above for the
/// note on a refused site.
const NOTICE_MARGIN: f32 = 52.0;

/// Backdrop of the notices, so they read on any ground.
const NOTICE_BACKDROP: egui::Color32 = egui::Color32::from_black_alpha(190);

/// Colour of a notice.
const NOTICE_COLOR: egui::Color32 = egui::Color32::from_rgb(240, 210, 130);

/// Most notices at once: one of the stalemate rule, one of the reveal rule and the first hint.
const NOTICES: usize = 3;

/// How long the line about a revealed opponent stays after the reveal begins, in seconds of
/// real time, as the feed's lines age.
pub const OPPONENT_REVEALED_SECONDS: f32 = 10.0;

/// What one notice says to the viewer. Times are whole seconds, rounded up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Notice {
    /// The match is a draw in this many seconds unless somebody makes progress.
    StalemateIn(u64),
    /// The match was a draw because nobody made progress.
    Stalemate,
    /// The viewer's structures are revealed in this many seconds.
    RevealIn(u64),
    /// The viewer's structures are revealed.
    Revealed,
    /// Another player's structures are revealed.
    OpponentRevealed,
    /// How to send the first workers to mine.
    Hint(Hint),
}

impl Notice {
    /// Appends the notice's words to `line`.
    fn write(self, line: &mut String) {
        match self {
            Self::StalemateIn(seconds) => {
                line.push_str("Stalemate: draw in ");
                write_clock(line, seconds);
                line.push_str(" unless a player mines, builds or destroys a structure");
            }
            Self::Stalemate => {
                line.push_str("Stalemate: nobody mined, built or destroyed a structure");
            }
            Self::RevealIn(seconds) => {
                line.push_str("No town hall: your buildings are revealed in ");
                write_clock(line, seconds);
                line.push_str(" unless you start one");
            }
            Self::Revealed => {
                line.push_str("Your buildings are revealed until you start a town hall");
            }
            Self::OpponentRevealed => {
                line.push_str("An opponent has no town hall: their buildings are revealed");
            }
            Self::Hint(hint) => hint.write(line),
        }
    }
}

/// `ticks` of match time in seconds, rounded up, so a countdown never shows zero.
fn seconds_left(ticks: u32) -> u64 {
    let period = u64::from(SIM_TICK_PERIOD.subsec_millis());
    (u64::from(ticks) * period).div_ceil(1_000)
}

/// What `frame` has to tell `viewer`: the stalemate rule's notice, the reveal rule's, then `hint`.
///
/// A viewer who is out of the match is told of none of them.
fn notices(
    frame: &RenderSnapshot,
    viewer: PlayerId,
    hint: Option<Hint>,
) -> [Option<Notice>; NOTICES] {
    let own = viewer.slot().map(|slot| frame.players[slot.index()]);
    let Some(own) = own.filter(|own| !own.defeated) else {
        return [None; NOTICES];
    };
    match frame.match_result {
        MatchResult::Victory { .. } => return [None; NOTICES],
        // A stalemate defeats nobody; a draw by falling together defeats the viewer too.
        MatchResult::Draw { .. } => return [Some(Notice::Stalemate), None, None],
        MatchResult::InProgress => {}
    }
    let stalemate = frame
        .stalemate_ticks_left
        .map(|ticks| Notice::StalemateIn(seconds_left(ticks)));
    let reveal = if own.revealed {
        Some(Notice::Revealed)
    } else if let Some(ticks) = own.reveal_ticks_left {
        Some(Notice::RevealIn(seconds_left(ticks)))
    } else {
        // The viewer is not revealed, so whoever is, is another player.
        let revealed = frame.players.iter().any(|player| player.revealed);
        revealed.then_some(Notice::OpponentRevealed)
    };
    [stalemate, reveal, hint.map(Notice::Hint)]
}

/// The players other than `viewer` whom `frame` shows revealed, one bit per player slot.
fn revealed_opponents(frame: &RenderSnapshot, viewer: PlayerId) -> u64 {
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

    /// Shows what `frame` has to tell `viewer` at `now`, seconds since the app started, and `hint`;
    /// no viewer is told nothing.
    fn follow(
        &mut self,
        frame: &RenderSnapshot,
        viewer: Option<PlayerId>,
        hint: Option<Hint>,
        now: f32,
    ) {
        let revealed = viewer.map_or(0, |viewer| revealed_opponents(frame, viewer));
        if revealed & !self.revealed != 0 {
            self.revealed_until = now + OPPONENT_REVEALED_SECONDS;
        }
        self.revealed = revealed;
        let mut wanted = viewer.map_or([None; NOTICES], |viewer| notices(frame, viewer, hint));
        if now >= self.revealed_until {
            for notice in &mut wanted {
                notice.take_if(|notice| *notice == Notice::OpponentRevealed);
            }
        }
        self.show(wanted);
    }

    /// Shows `wanted`, rewriting only the lines that changed.
    fn show(&mut self, wanted: [Option<Notice>; NOTICES]) {
        for ((shown, line), wanted) in self.shown.iter_mut().zip(&mut self.lines).zip(wanted) {
            if *shown == wanted {
                continue;
            }
            *shown = wanted;
            line.clear();
            if let Some(notice) = wanted {
                notice.write(line);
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
    mut shown: ResMut<'_, MatchNotices>,
) {
    let frame = session.frames.presented();
    let generation = session.commands.generation();
    let hint = if net.is_some_and(|net| net.drives(generation)) {
        None
    } else {
        shown
            .first_hint
            .follow(generation, &model, &frame.resource_nodes)
    };
    shown.follow(frame, model.viewer, hint, time.elapsed_secs());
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
    let world = ctx.available_rect();
    let area = egui::Area::new(egui::Id::new("battle_match_notices"))
        .pivot(egui::Align2::CENTER_TOP)
        .fixed_pos(world.center_top() + egui::vec2(0.0, NOTICE_MARGIN))
        .interactable(false)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(NOTICE_BACKDROP)
                .corner_radius(4)
                .inner_margin(egui::Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    for line in notices.lines() {
                        let line = message(line, NOTICE_COLOR, &art);
                        ui.add(line.extend());
                    }
                });
        });
    geometry.match_notices = Some(area.response.rect);
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_types::Tick;

    const VIEWER: PlayerId = PlayerId(2);
    const OTHER: usize = 5;

    fn shown(frame: &RenderSnapshot) -> Vec<String> {
        let mut screen = MatchNotices::default();
        screen.show(notices(frame, VIEWER, None));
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
            "An opponent has no town hall: their buildings are revealed"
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
        let line = "An opponent has no town hall: their buildings are revealed";
        let mut screen = MatchNotices::default();
        let mut frame = RenderSnapshot::default();
        let mut at = |frame: &RenderSnapshot, now: f32| {
            screen.follow(frame, Some(VIEWER), None, now);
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
}
