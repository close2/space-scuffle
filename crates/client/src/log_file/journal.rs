//! How a match goes, in the log of a game a person plays.
//!
//! # Responsibility
//! [`JournalPlugin`] adds to the log what a player's report leaves open: the window, which match began,
//! who paused it and for how long, how it was interrupted and went on, who left or surrendered, how it
//! ended, whether the game was closed in the middle of it, and once a minute how smoothly it ran. It only reads, and only a client with a
//! [`LogFile`](super::LogFile) has it.
//!
//! # Invariants
//! - No line for every picture. A line comes with an event or with the end of a minute.
//! - A game that is closed on purpose says so, also where the system ends it without an [`AppExit`], as
//!   macOS does on Cmd+Q: the world is dropped then, and the journal with it.
//! - No player's name and no address is in a line.

use std::time::Duration;

use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use lockstep::{Desync, EndReason, Wait, TICK_PERIOD};
use sim_types::{MatchResult, PlayerId};

use crate::battle_pipeline::commands::SessionGeneration;
use crate::battle_pipeline::session::BattleSession;
use crate::log_file::LogFile;
use crate::net_match::{hang_up_at_exit, Interruption, NetMatch};
use crate::runtime_battle::BattleDefinition;

/// Time of a running match one line is about.
const PERIOD: Duration = Duration::from_secs(60);

/// Writes the journal. See the [module docs](self).
pub struct JournalPlugin;

impl Plugin for JournalPlugin {
    fn build(&self, app: &mut App) {
        let log = app.world().get_resource::<LogFile>().cloned();
        app.insert_resource(KeptJournal {
            journal: Journal::default(),
            log,
            told_size: None,
            is_closed: false,
        })
        .add_systems(Last, write_journal.before(hang_up_at_exit));
    }
}

/// The journal of this start, which has its last line when the game is closed.
#[derive(Resource, Debug)]
struct KeptJournal {
    journal: Journal,
    /// Where the last line must be before the program is gone.
    log: Option<LogFile>,
    /// The size of the window the log has, in physical pixels, until the next match tells it again.
    told_size: Option<UVec2>,
    is_closed: bool,
}

impl KeptJournal {
    /// Writes what the end of the program does to the match, once.
    fn close(&mut self) {
        if !std::mem::replace(&mut self.is_closed, true) {
            if let Some(text) = self.journal.closing() {
                info!("{text}");
            }
        }
    }
}

impl Drop for KeptJournal {
    fn drop(&mut self) {
        // A panic is in the log already, and nobody has closed the game.
        if self.is_closed || std::thread::panicking() {
            return;
        }
        info!("The game is being closed.");
        self.close();
        // `main` may not get to it any more.
        if let Some(log) = &self.log {
            log.flush();
        }
    }
}

/// A match on one picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MatchView {
    generation: SessionGeneration,
    tick: u32,
    result: MatchResult,
    /// The player on this computer.
    own: Option<PlayerId>,
    /// Who gave the match up on the last ticks.
    surrendered: Option<PlayerId>,
    /// Time the match is behind the clock on the wall.
    behind: Duration,
    /// Time left out since the match began, because the computer could not keep up.
    left_out: Duration,
}

/// The line to the other player on one picture.
#[derive(Debug, Clone, Copy, PartialEq)]
struct LineView<'a> {
    end: Option<&'a EndReason>,
    is_interrupted: bool,
    /// Whether this side's game was closed and is on its way back into the match.
    is_returning: bool,
    /// Whether this player and the other one have paused the match.
    paused: [bool; 2],
    /// The latest interruption that is over.
    interruption: Option<Interruption>,
    round_trip: Option<Duration>,
}

/// The mean and the largest of some durations.
#[derive(Debug, Clone, Copy, Default)]
struct Spread {
    sum: Duration,
    count: u32,
    longest: Duration,
}

impl Spread {
    fn add(&mut self, time: Duration) {
        self.sum += time;
        self.count += 1;
        self.longest = self.longest.max(time);
    }

    /// Both in milliseconds.
    fn text(&self) -> String {
        let average = self.sum.checked_div(self.count).unwrap_or_default();
        format!(
            "{:.1} ms on average, {:.0} ms at most",
            1e3 * average.as_secs_f64(),
            1e3 * self.longest.as_secs_f64()
        )
    }
}

/// What the running minute has seen so far.
#[derive(Debug, Clone, Copy, Default)]
struct Minute {
    pictures: Spread,
    round_trips: Spread,
    /// Longest time the match was behind.
    behind: Duration,
    /// [`MatchView::left_out`] when the minute began.
    left_out_before: Duration,
}

/// Whether an interruption has its line, and its end is still to come or to be told.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Cut {
    #[default]
    Untold,
    Told,
}

/// What has been written, so that everything is written once.
#[derive(Debug, Default)]
struct Journal {
    current: Option<MatchView>,
    minute: Minute,
    /// The interruption that ended on the last picture.
    news: Option<Interruption>,
    was_interrupted: bool,
    cut: Cut,
    was_returning: bool,
    was_paused: [bool; 2],
    has_ended: bool,
    /// The match that was here when the session with the other player ended, so that nobody has to
    /// be said to have left it.
    abandoned: Option<SessionGeneration>,
}

impl Journal {
    /// Takes in a picture that took `picture`, and gives the lines it is worth, without that of a
    /// match's beginning, which [`Self::is_new`] tells.
    fn follow(
        &mut self,
        battle: Option<MatchView>,
        line: Option<LineView<'_>>,
        picture: Duration,
    ) -> Vec<String> {
        // Most pictures are worth none, and an empty list allocates nothing.
        let mut lines = Vec::new();
        let before = self.current;
        self.current = battle;
        let same = before
            .zip(battle)
            .filter(|(a, b)| a.generation == b.generation);
        // A match that is gone while it ran, its session not ended, was left here.
        let left = before.filter(|it| same.is_none() && it.is_running());
        if let Some(left) = left.filter(|it| self.abandoned != Some(it.generation)) {
            lines.push(format!("This player left the match at tick {}.", left.tick));
        }
        self.follow_line(line, battle, &mut lines);
        let Some((before, now)) = same else {
            self.minute = Minute::default();
            return lines;
        };
        if before.result.is_over() {
            return lines;
        }
        if now.tick == 0 {
            // The loading screen may still be there.
            return lines;
        }
        self.minute.pictures.add(picture);
        self.minute.behind = self.minute.behind.max(now.behind);
        if let Some(time) = line.and_then(|line| line.round_trip) {
            self.minute.round_trips.add(time);
        }
        if self.minute.pictures.sum >= PERIOD || now.result.is_over() {
            lines.push(self.minute_text(now));
            self.minute = Minute {
                left_out_before: now.left_out,
                ..Minute::default()
            };
        }
        lines.extend(ending(now));
        lines
    }

    /// Whether `battle` is a match that no picture before had.
    fn is_new(&self, battle: Option<MatchView>) -> bool {
        let known = self.current.map(|it| it.generation);
        battle.is_some_and(|it| known != Some(it.generation))
    }

    /// The line about a match that runs while the program is closed.
    fn closing(&self) -> Option<String> {
        let running = self.current.filter(|it| it.is_running());
        let MatchView { tick, .. } = running.filter(|it| self.abandoned != Some(it.generation))?;
        Some(if self.was_interrupted || self.was_returning {
            format!("The game is closed at tick {tick} of a match that was interrupted.")
        } else {
            format!("The game is closed: this player left the running match at tick {tick}.")
        })
    }

    fn follow_line(
        &mut self,
        line: Option<LineView<'_>>,
        battle: Option<MatchView>,
        lines: &mut Vec<String>,
    ) {
        let Some(line) = line else {
            (self.was_interrupted, self.was_returning, self.has_ended) = (false, false, false);
            self.cut = Cut::Untold;
            self.was_paused = [false; 2];
            return;
        };
        let tick = battle.map_or(0, |battle| battle.tick);
        // Nothing is left to interrupt once the match is decided, though the line may still come and go.
        let is_decided = battle.is_some_and(|battle| battle.result.is_over());
        // A pause that the end of the session cuts short is not over.
        if line.end.is_none() {
            let who = ["This player", "The other player"];
            for ((who, is), was) in who.into_iter().zip(line.paused).zip(self.was_paused) {
                if is != was {
                    let what = if is { "begins" } else { "is over" };
                    lines.push(format!("{who}'s pause {what} at tick {tick}."));
                }
            }
            self.was_paused = line.paused;
        }
        if line.is_returning && !self.was_returning {
            lines
                .push("This game was closed in a match and looks for the way back into it.".into());
        }
        // It is news on the picture it ended with. Its age stays zero through the countdown, in which
        // a further stall makes it longer: the length is told again, as the notice shows it.
        let news = line.interruption.filter(|it| it.ago.is_zero());
        // An interruption is over for good once its end is no longer news.
        if self.news.is_some() && news.is_none() && !line.is_interrupted {
            self.cut = Cut::Untold;
        }
        if line.is_interrupted && !self.was_interrupted && !is_decided {
            lines.push(format!(
                "The match is interrupted at tick {tick}: the other player is not heard."
            ));
            self.cut = Cut::Told;
        }
        let told = self.news.map(|told| told.length);
        // A stall over the loading is measured too, but it never had a line: no end is told of it.
        let news_to_tell = news.filter(|_| self.cut == Cut::Told && !is_decided);
        if let Some(over) = news_to_tell.filter(|over| told != Some(over.length)) {
            let why = if over.returned {
                "the other player's game was closed and is back"
            } else {
                "the other player is heard again"
            };
            lines.push(format!(
                "The match goes on at tick {tick} after {:.1} s: {why}.",
                over.length.as_secs_f64()
            ));
        }
        if let Some(reason) = line.end.filter(|_| !self.has_ended) {
            self.abandoned = battle.map(|battle| battle.generation);
            lines.push(session_end(reason, battle));
        } else if self.was_returning && !line.is_returning {
            lines.push(format!("This game is back in its match at tick {tick}."));
        }
        self.news = news;
        self.was_interrupted = line.is_interrupted && line.end.is_none();
        self.was_returning = line.is_returning;
        self.has_ended = line.end.is_some();
    }

    fn minute_text(&self, now: MatchView) -> String {
        let ticks = |time: Duration| time.as_nanos() / TICK_PERIOD.as_nanos();
        let minute = &self.minute;
        let mut text = format!(
            "Tick {}: a picture took {}; ticks behind: {} at most, left out: {}",
            now.tick,
            minute.pictures.text(),
            ticks(minute.behind),
            ticks(now.left_out.saturating_sub(minute.left_out_before))
        );
        if minute.round_trips.count > 0 {
            // Not the time of the line alone: the latest slow turn each way, and each side's
            // wait for its next picture.
            text += "; a slow turn and its answer, waits for pictures included: ";
            text += &minute.round_trips.text();
        }
        text
    }
}

impl MatchView {
    /// Whether the match has begun and is not decided.
    fn is_running(self) -> bool {
        self.tick > 0 && !self.result.is_over()
    }
}

/// The line about the end of the session with the other player for `reason`, with `battle` here.
fn session_end(reason: &EndReason, battle: Option<MatchView>) -> String {
    let running = battle.filter(|it| it.is_running()).map(|it| it.tick);
    match (reason, running) {
        (EndReason::Desync(Desync { tick, ours, theirs }), _) => format!(
            "DESYNCHRONISED at tick {}: this computer has {ours:016x}, the other {theirs:016x}.",
            tick.0
        ),
        (EndReason::PeerLeft, Some(tick)) => {
            format!("The other player left the match at tick {tick}: this player wins.")
        }
        (EndReason::PeerLeft, None) => "The other player has left.".into(),
        (EndReason::PeerGaveUp, Some(tick)) => format!(
            "The other player left the interrupted match, or did not come back into it, \
             at tick {tick}: nobody has won."
        ),
        (reason, _) => format!("The session with the other player is over: {reason:?}."),
    }
}

/// What `battle` and `net` are on this picture, or `None` without a match.
fn view_match(
    battle: &BattleSession,
    net: Option<&NetMatch>,
    own: Option<PlayerId>,
) -> Option<MatchView> {
    // A match that was ended leaves its identity behind, and tick 0.
    let generation = battle
        .commands
        .generation()
        .filter(|_| battle.has_battle())?;
    let current = battle.frames.current();
    let net = net.filter(|net| net.drives(Some(generation)));
    Some(MatchView {
        generation,
        tick: current.tick.0,
        result: current.match_result,
        own,
        surrendered: battle.surrenders.first().copied(),
        behind: net.map_or_else(|| battle.clock.debt(), NetMatch::behind),
        left_out: battle.clock.diagnostics().discarded_total,
    })
}

/// The line about the beginning of the match of `definition`; `is_net` says whether a person on another
/// computer plays the other side.
fn beginning(definition: &BattleDefinition, is_net: bool) -> String {
    let scenario = &definition.scenario;
    let own = scenario.local_player_id();
    let sides: Vec<_> = scenario
        .players
        .iter()
        .map(|player| {
            let slot = player.player_slot;
            let who = if own.is_some_and(|own| own.0 == slot) {
                "this player"
            } else if is_net {
                "the other player"
            } else {
                "the computer"
            };
            format!("{} ({who}, side {slot})", player.loadout_slug)
        })
        .collect();
    format!(
        "A match begins on {}: {}.",
        definition.document.metadata.title,
        sides.join(" against ")
    )
}

/// The line about the end of `now`, once it is decided.
fn ending(now: MatchView) -> Option<String> {
    let side = |player: PlayerId| {
        let not = if now.own == Some(player) { "" } else { "not " };
        format!("side {} ({not}this player)", player.0)
    };
    match now.result {
        MatchResult::InProgress => None,
        MatchResult::Victory { winner, tick } => {
            let winner = side(winner);
            let how = match now.surrendered {
                Some(loser) => format!("{} surrendered, {winner} has won", side(loser)),
                None => format!("{winner} has won by destruction"),
            };
            Some(format!("The match is over at tick {}: {how}.", tick.0))
        }
        MatchResult::Draw { tick } => Some(format!(
            "The match is over at tick {}: a draw, nobody has won.",
            tick.0
        )),
    }
}

/// The size of `window`.
fn size(window: &Window) -> String {
    format!(
        "Window: {} x {} pixels, scale {}",
        window.physical_width(),
        window.physical_height(),
        window.scale_factor()
    )
}

/// Writes what this picture is worth.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn write_journal(
    time: Res<'_, Time<Real>>,
    battle: Res<'_, BattleSession>,
    net: Option<Res<'_, NetMatch>>,
    definition: Option<Res<'_, BattleDefinition>>,
    window: Query<'_, '_, &Window, With<PrimaryWindow>>,
    exits: EventReader<'_, '_, AppExit>,
    mut kept: ResMut<'_, KeptJournal>,
) {
    let net = net.as_deref();
    let kept = &mut *kept;
    let journal = &mut kept.journal;
    let own = definition
        .as_deref()
        .and_then(|it| it.scenario.local_player_id());
    let view = view_match(&battle, net, own);
    if journal.is_new(view) {
        if let Some(definition) = &definition {
            info!("{}", beginning(definition, net.is_some()));
        }
        // Told again with every match: it may have changed since the start.
        kept.told_size = None;
    }
    // A minimised window has no size to tell; the next picture that has one tells it.
    let window = window.get_single().ok();
    let window = window.filter(|window| window.physical_size().min_element() > 0);
    if let (None, Some(window)) = (kept.told_size, window) {
        info!("{}", size(window));
        kept.told_size = Some(window.physical_size());
    }
    let line = net.map(|net| LineView {
        end: net.end_reason(),
        is_interrupted: net.outage_left().is_some() && !net.is_returning(),
        is_returning: net.is_returning(),
        paused: match net.wait() {
            Some(Wait::Paused { by_us, by_peer }) => [by_us, by_peer],
            _ => [false; 2],
        },
        interruption: net.interruption(),
        round_trip: net.round_trip(),
    });
    for text in journal.follow(view, line, time.delta()) {
        info!("{text}");
    }
    if !exits.is_empty() {
        kept.close();
    }
}

#[cfg(test)]
mod tests {
    use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
    use std::time::SystemTime;

    use bevy::log::tracing_subscriber::{fmt, layer::SubscriberExt as _, registry};
    use bevy::utils::tracing::subscriber::with_default;
    use sim_types::Tick;

    use super::*;

    type AnyError = Box<dyn std::error::Error>;
    type TestResult = Result<(), AnyError>;

    /// What the pictures of one match show, and the lines they are worth.
    type Case<'a> = (
        Vec<(Option<MatchView>, Option<LineView<'a>>)>,
        Vec<&'static str>,
    );

    const PICTURE: Duration = Duration::from_millis(20);
    const LINE: LineView<'_> = LineView {
        end: None,
        is_interrupted: false,
        is_returning: false,
        paused: [false; 2],
        interruption: None,
        round_trip: Some(Duration::from_millis(50)),
    };

    fn at(tick: u32) -> MatchView {
        MatchView {
            generation: SessionGeneration::FIRST,
            tick,
            result: MatchResult::InProgress,
            own: Some(PlayerId(0)),
            surrendered: None,
            behind: PICTURE,
            left_out: Duration::ZERO,
        }
    }

    /// The lines a journal leaves in the file of the log when it goes as `end` says.
    fn left_by(journal: Journal, end: impl FnOnce(KeptJournal)) -> Result<Vec<String>, AnyError> {
        let folder = tempfile::tempdir()?;
        let log = LogFile::within(folder.path(), SystemTime::now())?;
        let kept = KeptJournal {
            journal,
            log: Some(log.clone()),
            told_size: None,
            is_closed: false,
        };
        let lines = fmt::layer().with_ansi(false).with_writer(log.clone());
        with_default(registry().with(lines), || end(kept));
        // Nothing is flushed here: the program may be gone already.
        let text = std::fs::read_to_string(log.path())?;
        let ours = text.lines().filter_map(|line| line.split_once("journal: "));
        Ok(ours.map(|(_, line)| line.to_owned()).collect())
    }

    #[test]
    fn a_game_closed_on_purpose_says_what_becomes_of_its_match() -> TestResult {
        const LEFT: &str = "The game is closed: this player left the running match at tick 8.";
        const CUT: &str = "The game is closed at tick 8 of a match that was interrupted.";
        const CLOSED: &str = "The game is being closed.";
        let interrupted = LineView {
            is_interrupted: true,
            ..LINE
        };
        let over = LineView {
            end: Some(&EndReason::PeerLeft),
            ..LINE
        };
        let decided = MatchView {
            result: MatchResult::Draw { tick: Tick(8) },
            ..at(8)
        };
        for (battle, line, last) in [
            (Some(at(8)), Some(LINE), Some(LEFT)),
            (Some(at(8)), None, Some(LEFT)),
            (Some(at(8)), Some(interrupted), Some(CUT)),
            (Some(at(8)), Some(over), None),
            (Some(decided), Some(LINE), None),
            (Some(at(0)), Some(LINE), None),
            (None, None, None),
        ] {
            let journal = || {
                let mut journal = Journal::default();
                journal.follow(battle, line, PICTURE);
                journal
            };
            let last: Vec<_> = last.into_iter().collect();
            // As with an `AppExit`, after which `main` has the last word and waits for the file.
            let exits = left_by(journal(), |mut kept| {
                kept.close();
                kept.log.iter().for_each(LogFile::flush);
            })?;
            assert_eq!(exits, last);
            let dropped = left_by(journal(), drop)?;
            assert_eq!(dropped, [&[CLOSED][..], &last].concat());
            let panicked = left_by(journal(), |kept| {
                let panic = catch_unwind(AssertUnwindSafe(move || {
                    let _gone = kept;
                    resume_unwind(Box::new("a panic"));
                }));
                assert!(panic.is_err());
            })?;
            assert_eq!(panicked, [""; 0]);
        }
        Ok(())
    }

    #[test]
    fn a_minute_of_pictures_is_worth_one_line() {
        let mut journal = Journal::default();
        assert!(journal.is_new(Some(at(0))));
        assert_eq!(journal.follow(Some(at(0)), None, PICTURE), [""; 0]);
        assert!(!journal.is_new(Some(at(0))));
        // The loading screen took long.
        let load = Duration::from_secs(90);
        assert_eq!(journal.follow(Some(at(0)), None, load), [""; 0]);
        let mut lines = Vec::new();
        for picture in 1..=7_000 {
            let (mut now, mut time) = (at(picture / 2), PICTURE);
            if picture == 1_000 {
                (now.behind, time) = (TICK_PERIOD * 3, Duration::from_millis(120));
            }
            if picture >= 1_000 {
                now.left_out = TICK_PERIOD * 2;
            }
            lines.extend(journal.follow(Some(now), Some(LINE), time));
        }
        let line = "a slow turn and its answer, waits for pictures included: \
                    50.0 ms on average, 50 ms at most";
        assert_eq!(
            lines,
            [
                format!(
                    "Tick 1498: a picture took 20.0 ms on average, 120 ms at most; \
                     ticks behind: 3 at most, left out: 2; {line}"
                ),
                format!(
                    "Tick 2998: a picture took 20.0 ms on average, 20 ms at most; \
                     ticks behind: 0 at most, left out: 0; {line}"
                ),
            ]
        );
    }

    /// A match seen at tick 5, then each picture of `pictures`, and the lines of them all without
    /// those of minutes.
    fn told(
        journal: &mut Journal,
        pictures: &[(Option<MatchView>, Option<LineView<'_>>)],
    ) -> Vec<String> {
        let mut lines = Vec::new();
        for &(battle, line) in pictures {
            lines.extend(journal.follow(battle, line, PICTURE));
        }
        lines.retain(|line| !line.starts_with("Tick "));
        lines
    }

    /// Every end a match has, each seen after a first picture at tick 5.
    fn every_end() -> Vec<Case<'static>> {
        let over = |result, surrendered| MatchView {
            result,
            surrendered,
            ..at(9)
        };
        let won = |winner| MatchResult::Victory {
            winner: PlayerId(winner),
            tick: Tick(9),
        };
        let draw = MatchResult::Draw { tick: Tick(9) };
        let end = |end| {
            Some(LineView {
                end: Some(end),
                ..LINE
            })
        };
        let on = Some(LINE);
        let run = Some(at(5));
        let results = vec![
            (
                vec![(Some(over(won(0), None)), on); 2],
                vec!["The match is over at tick 9: side 0 (this player) has won by destruction."],
            ),
            (
                vec![(Some(over(won(1), Some(PlayerId(0)))), on); 2],
                vec![
                    "The match is over at tick 9: side 0 (this player) surrendered, \
                     side 1 (not this player) has won.",
                ],
            ),
            (
                vec![(Some(over(won(0), Some(PlayerId(1)))), on)],
                vec![
                    "The match is over at tick 9: side 1 (not this player) surrendered, \
                     side 0 (this player) has won.",
                ],
            ),
            (
                vec![
                    (Some(over(draw, None)), on),
                    (run, end(&EndReason::PeerLeft)),
                ],
                vec![
                    "The match is over at tick 9: a draw, nobody has won.",
                    "The other player left the match at tick 5: this player wins.",
                ],
            ),
            (
                vec![
                    (Some(over(draw, None)), on),
                    (Some(over(draw, None)), end(&EndReason::PeerLeft)),
                ],
                vec![
                    "The match is over at tick 9: a draw, nobody has won.",
                    "The other player has left.",
                ],
            ),
        ];
        results.into_iter().chain(every_parting()).collect()
    }

    /// The ends that no result of the simulation tells of.
    fn every_parting() -> Vec<Case<'static>> {
        let paused = |paused| Some(LineView { paused, ..LINE });
        let end = |end| {
            Some(LineView {
                end: Some(end),
                ..LINE
            })
        };
        let run = Some(at(5));
        vec![
            // This player leaves: the session is gone before the match is.
            (
                vec![(run, None), (None, None)],
                vec!["This player left the match at tick 5."],
            ),
            (
                vec![(run, end(&EndReason::PeerLeft)); 2],
                vec!["The other player left the match at tick 5: this player wins."],
            ),
            (
                vec![(run, end(&EndReason::PeerGaveUp))],
                vec![
                    "The other player left the interrupted match, or did not come back into it, \
                     at tick 5: nobody has won.",
                ],
            ),
            // Both pause, the other's ends first, and this player leaves in the own one.
            (
                vec![
                    (run, paused([false, true])),
                    (run, paused([true, true])),
                    (run, paused([true, false])),
                    (run, paused([true, false])),
                    (run, None),
                    (None, None),
                ],
                vec![
                    "The other player's pause begins at tick 5.",
                    "This player's pause begins at tick 5.",
                    "The other player's pause is over at tick 5.",
                    "This player left the match at tick 5.",
                ],
            ),
            (
                vec![
                    (run, paused([true, false])),
                    (run, Some(LINE)),
                    (run, paused([false, true])),
                    (run, end(&EndReason::PeerLeft)),
                ],
                vec![
                    "This player's pause begins at tick 5.",
                    "This player's pause is over at tick 5.",
                    "The other player's pause begins at tick 5.",
                    "The other player left the match at tick 5: this player wins.",
                ],
            ),
        ]
    }

    #[test]
    fn every_end_of_a_match_is_told_once_and_the_next_match_adds_nothing() -> TestResult {
        let run = Some(at(5));
        // One program plays them one after another.
        let mut journal = Journal::default();
        let mut generation = SessionGeneration::FIRST;
        for (pictures, expected) in every_end() {
            let pictures: Vec<_> = [(run, Some(LINE))]
                .into_iter()
                .chain(pictures)
                .map(|(battle, line)| {
                    let battle = battle.map(|it| MatchView { generation, ..it });
                    (battle, line)
                })
                .collect();
            assert_eq!(told(&mut journal, &pictures), expected);
            // The match is put away, and nothing is left to say of it.
            assert_eq!(told(&mut journal, &[(None, None)]), [""; 0]);
            generation = generation.next()?;
        }
        Ok(())
    }

    #[test]
    fn a_match_that_replaces_a_running_one_tells_that_it_was_left() -> TestResult {
        let mut journal = Journal::default();
        let next = MatchView {
            generation: SessionGeneration::FIRST.next()?,
            ..at(0)
        };
        assert_eq!(
            told(&mut journal, &[(Some(at(7)), None), (Some(next), None)]),
            ["This player left the match at tick 7."]
        );
        // One that was not past its loading is nobody's to tell of.
        assert_eq!(told(&mut journal, &[(None, None)]), [""; 0]);
        Ok(())
    }

    #[test]
    fn a_match_that_was_ended_is_no_match() -> TestResult {
        let mut battle = BattleSession::default();
        battle.commands.activate(SessionGeneration::FIRST)?;
        assert_eq!(view_match(&battle, None, None), None);
        Ok(())
    }

    #[test]
    fn a_line_that_comes_and_goes_after_the_end_is_no_news() {
        let mut journal = Journal::default();
        let decided = MatchView {
            result: MatchResult::Draw { tick: Tick(9) },
            ..at(9)
        };
        let cut = LineView {
            is_interrupted: true,
            ..LINE
        };
        let back = LineView {
            interruption: Some(Interruption {
                length: Duration::from_secs(4),
                ago: Duration::ZERO,
                returned: false,
            }),
            ..LINE
        };
        let pictures = [
            (Some(at(8)), Some(LINE)),
            (Some(decided), Some(LINE)),
            (Some(decided), Some(cut)),
            (Some(decided), Some(back)),
            (Some(decided), Some(LINE)),
        ];
        assert_eq!(
            told(&mut journal, &pictures),
            ["The match is over at tick 9: a draw, nobody has won."]
        );
    }

    #[test]
    fn only_an_interruption_that_was_told_has_its_end_told() {
        let mut journal = Journal::default();
        let cut = LineView {
            is_interrupted: true,
            ..LINE
        };
        let back = |seconds| LineView {
            interruption: Some(Interruption {
                length: Duration::from_secs(seconds),
                ago: Duration::ZERO,
                returned: false,
            }),
            ..LINE
        };
        let pictures = |lines: &[LineView<'static>]| -> Vec<_> {
            lines
                .iter()
                .map(|&line| (Some(at(5)), Some(line)))
                .collect()
        };
        // A stall over the loading: measured, but never an interruption.
        assert_eq!(
            told(&mut journal, &pictures(&[LINE, back(4), LINE])),
            [""; 0]
        );
        // One that was told, and then another such stall.
        assert_eq!(
            told(&mut journal, &pictures(&[cut, back(5), LINE, back(6)])),
            [
                "The match is interrupted at tick 5: the other player is not heard.",
                "The match goes on at tick 5 after 5.0 s: the other player is heard again."
            ]
        );
    }

    #[test]
    fn an_interruption_a_return_and_a_desynchronisation_are_told_once() {
        let mut journal = Journal::default();
        // Two pictures with the same news.
        let mut told = |line: LineView<'_>| {
            let mut lines = journal.follow(Some(at(5)), Some(line), PICTURE);
            lines.extend(journal.follow(Some(at(6)), Some(line), PICTURE));
            lines
        };
        assert_eq!(told(LINE), [""; 0]);
        let cut = LineView {
            is_interrupted: true,
            ..LINE
        };
        assert_eq!(
            told(cut),
            ["The match is interrupted at tick 5: the other player is not heard."]
        );
        let back = LineView {
            interruption: Some(Interruption {
                length: Duration::from_millis(12_300),
                ago: Duration::ZERO,
                returned: true,
            }),
            ..LINE
        };
        assert_eq!(
            told(back),
            ["The match goes on at tick 5 after 12.3 s: the other player's game was closed and is back."]
        );
        // A stall in the countdown makes it longer, and the notice says so.
        let longer = LineView {
            interruption: back.interruption.map(|over| Interruption {
                length: Duration::from_millis(17_300),
                ..over
            }),
            ..LINE
        };
        assert_eq!(
            told(longer),
            ["The match goes on at tick 5 after 17.3 s: the other player's game was closed and is back."]
        );
        let returning = LineView {
            is_returning: true,
            ..LINE
        };
        assert_eq!(told(returning).len(), 1);
        assert_eq!(told(LINE), ["This game is back in its match at tick 5."]);
        let reason = EndReason::Desync(Desync {
            tick: Tick(4),
            ours: 1,
            theirs: 2,
        });
        let end = LineView {
            end: Some(&reason),
            ..LINE
        };
        assert_eq!(
            told(end),
            ["DESYNCHRONISED at tick 4: this computer has 0000000000000001, the other 0000000000000002."]
        );
    }
}
