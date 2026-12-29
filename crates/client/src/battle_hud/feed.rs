//! The bounded log of messages shown to the player.
//!
//! # Responsibility
//! Turns refusals and task reports from the battle pipeline into a few short-lived lines of text.
//! Ordinary rejections never stop anything: this is how a player learns of them.
//!
//! # How it fits
//! [`collect_battle_feed`] reads, for the viewer only:
//! - the queue's immediate refusals, which happen on paused frames too;
//! - [`BattleSession::rejected`], the orders that failed revalidation on their tick, including
//!   every order still pending when the match ended;
//! - [`BattleSession::notices`] carrying a simulation refusal or a refund;
//! - [`BattleSession::task_events`], how each of the viewer's unit tasks ended;
//! - [`BattleSession::channel_ends`], why each of the viewer's spell channels was broken (plan
//!   `2026-12-08-control-spells` §5);
//! - [`BattleSession::surrenders`], that another player gave the match up.
//!
//! The wording comes from [`status`], so the feed and the inspector say the same thing.
//!
//! A building order that ended without a building is not a line among the others: it has its own
//! slots ([`BattleFeed::dropped`]), which stay longer and which no ordinary line displaces.
//!
//! # Invariants
//! - At most [`FEED_LINES`] ordinary lines and [`DROPPED_LINES`] dropped-order lines exist, and a
//!   new line replaces the oldest of its kind.
//! - Each piece of evidence is reported once. The session lists hold the evidence of the latest
//!   ticks, so they are read only when the tick has changed.
//! - A run of equal refusals from one tick's revalidation is one line, so the end of a match does
//!   not flood the feed.
//! - A refusal that says what a live one says, its numbers aside, replaces it.
//! - A task report equal to the newest line renews that line.
//! - Nothing of another player reaches a line, but that they gave up, which everyone is told.
//! - Once the match is decided the feed stands: no line comes and none goes
//!   ([`HudModel::settled`]).
//! - Accepted orders are not reported: a working order needs no message.

use bevy::prelude::*;
use sim_core::economy::{GameCommandReceipt, TaskEvent, TaskEventKind, TaskPlace};
use sim_core::production::WarpInAdmissionError;
use sim_types::{BuildSite, EntityId, PlayerId};

use super::model::HudModel;
use crate::battle_pipeline::commands::SubmissionError;
use crate::battle_pipeline::driver::AdmissionOutcome;
use crate::battle_pipeline::session::BattleSession;
use crate::battle_pipeline::status;
use crate::skirmish::network::NetScreens;
use crate::sound::cues::{Cue, Cues};

/// Most lines shown at once.
pub const FEED_LINES: usize = 5;

/// How long a line stays, in seconds of application time.
pub const FEED_TTL_SECONDS: f32 = 8.0;

/// Most dropped building orders shown at once.
pub const DROPPED_LINES: usize = 3;

/// How long a dropped building order stays, in seconds of application time.
pub const DROPPED_TTL_SECONDS: f32 = 12.0;

/// What kind of news a line carries, which decides its colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FeedTone {
    /// Something the player asked for was refused.
    #[default]
    Refusal,
    /// Something happened that the player should know about.
    Notice,
    /// Something finished well.
    Milestone,
}

/// One line of the feed.
#[derive(Debug, Default)]
pub struct FeedLine {
    /// The message.
    pub text: String,
    /// Its kind.
    pub tone: FeedTone,
    /// Application time at which the line disappears, in seconds.
    expires_at: f32,
}

// PERFORMANCE RATIONALE:
// Why: A line is written from buffered evidence that can repeat throughout a battle.
// What: A fixed ring of strings, each cleared and rewritten in place; lines are reordered by
//       swapping, which moves a string's buffer and never copies or frees it.
// Trade-off: A hard limit of `N` lines, which a message list wants anyway.
/// A fixed ring of lines of one lifetime.
#[derive(Debug)]
struct LineRing<const N: usize> {
    lines: [FeedLine; N],
    oldest: usize,
    len: usize,
}

impl<const N: usize> Default for LineRing<N> {
    fn default() -> Self {
        Self {
            lines: std::array::from_fn(|_| FeedLine::default()),
            oldest: 0,
            len: 0,
        }
    }
}

impl<const N: usize> LineRing<N> {
    /// The ring index of the live line `offset` places after the oldest.
    const fn slot(&self, offset: usize) -> usize {
        (self.oldest + offset) % N
    }

    fn lines(&self) -> impl Iterator<Item = &FeedLine> {
        (0..self.len).map(|offset| &self.lines[self.slot(offset)])
    }

    /// Removes the lines whose time has passed. Every line of one ring lives equally long, so the
    /// oldest always goes first.
    fn expire(&mut self, now: f32) {
        while self.len > 0 && self.lines[self.oldest].expires_at <= now {
            self.oldest = self.slot(1);
            self.len -= 1;
        }
    }

    fn begin_line(&mut self, tone: FeedTone, expires_at: f32) -> &mut String {
        let index = self.slot(self.len);
        if self.len == N {
            self.oldest = self.slot(1);
        } else {
            self.len += 1;
        }
        let line = &mut self.lines[index];
        line.tone = tone;
        line.expires_at = expires_at;
        line.text.clear();
        &mut line.text
    }

    /// Folds the line just written into the one before it if they say the same.
    fn fold_repeat(&mut self) {
        let Some(previous) = self.len.checked_sub(2) else {
            return;
        };
        let last = self.slot(previous + 1);
        let previous = self.slot(previous);
        if self.lines[last].text == self.lines[previous].text {
            self.lines[previous].expires_at = self.lines[last].expires_at;
            self.len -= 1;
        }
    }

    /// Removes the older line of the newest one's tone that says the same, numbers aside: the
    /// newest has the current numbers.
    fn supersede(&mut self) {
        let Some(last) = self.len.checked_sub(1) else {
            return;
        };
        let newest = &self.lines[self.slot(last)];
        let older = (0..last).find(|&offset| {
            let line = &self.lines[self.slot(offset)];
            line.tone == newest.tone && same_but_for_numbers(&line.text, &newest.text)
        });
        if let Some(older) = older {
            for offset in older..last {
                let (here, next) = (self.slot(offset), self.slot(offset + 1));
                self.lines.swap(here, next);
            }
            self.len -= 1;
        }
    }

    fn clear(&mut self) {
        self.oldest = 0;
        self.len = 0;
    }
}

/// Whether two lines differ in their numbers at most.
fn same_but_for_numbers(a: &str, b: &str) -> bool {
    skeleton(a).eq(skeleton(b))
}

/// The bytes of `text`, with every run of digits read as one `0`.
fn skeleton(text: &str) -> impl Iterator<Item = u8> + '_ {
    let mut in_number = false;
    text.bytes().filter_map(move |byte| {
        let digit = byte.is_ascii_digit();
        let continued = digit && in_number;
        in_number = digit;
        (!continued).then_some(if digit { b'0' } else { byte })
    })
}

/// Bounded message log. Reset for each session.
#[derive(Resource, Debug, Default)]
pub struct BattleFeed {
    lines: LineRing<FEED_LINES>,
    dropped: LineRing<DROPPED_LINES>,
    /// Tick of the latest evidence read from the session.
    seen_tick: Option<u32>,
    /// Serial of the latest queue refusal read.
    seen_refusal: u64,
    /// What of the news has a sound.
    cues: Cues,
}

impl BattleFeed {
    /// The live ordinary lines, oldest first.
    pub fn lines(&self) -> impl Iterator<Item = &FeedLine> {
        self.lines.lines()
    }

    /// The live dropped building orders, oldest first.
    pub fn dropped(&self) -> impl Iterator<Item = &FeedLine> {
        self.dropped.lines()
    }

    /// The text buffer of every slot of both rings, live or not, as `(name, address, capacity)`.
    ///
    /// Evidence for the steady-state tests that a line is rewritten in place. Not part of the
    /// HUD's interface.
    #[doc(hidden)]
    pub fn retained_buffers(&self) -> impl Iterator<Item = (&'static str, usize, usize)> + '_ {
        let ordinary = self
            .lines
            .lines
            .iter()
            .map(|line| ("feed.lines.text", line));
        let dropped = self
            .dropped
            .lines
            .iter()
            .map(|line| ("feed.dropped.text", line));
        ordinary
            .chain(dropped)
            .map(|(name, line)| (name, line.text.as_ptr().addr(), line.text.capacity()))
    }

    /// What was told so far that has a sound.
    #[must_use]
    pub const fn cues(&self) -> &Cues {
        &self.cues
    }

    /// Removes every line and forgets what was read, for a new session.
    pub fn clear(&mut self) {
        self.lines.clear();
        self.dropped.clear();
        self.seen_tick = None;
        self.seen_refusal = 0;
    }

    /// Removes the lines whose time has passed, at application time `now`, in seconds.
    pub fn expire(&mut self, now: f32) {
        self.lines.expire(now);
        self.dropped.expire(now);
    }

    /// Starts a new line at application time `now`, replacing the oldest if the feed is full,
    /// and returns its emptied text for a writer to append to.
    pub fn begin_line(&mut self, tone: FeedTone, now: f32) -> &mut String {
        self.lines.begin_line(tone, now + FEED_TTL_SECONDS)
    }

    /// Folds the line just written into the one before it if they say the same, which then lives
    /// anew: a dozen workers losing their depot on one blow are one piece of news.
    pub fn fold_repeat(&mut self) {
        self.lines.fold_repeat();
    }

    /// Writes a line refusing `error` at application time `now`, which replaces a live line
    /// saying the same with other numbers. `cue` is what it sounds like.
    fn refuse(&mut self, now: f32, cue: Cue, write: impl FnOnce(&mut String)) {
        self.cues.give(cue);
        write(self.begin_line(FeedTone::Refusal, now));
        self.lines.supersede();
    }

    /// Reads whatever `session` has newly reported to `viewer`. `peer` is the name of the other
    /// player of a match over a network.
    fn ingest(&mut self, session: &BattleSession, viewer: PlayerId, peer: Option<&str>, now: f32) {
        if let Some((serial, refusal)) = session.commands.latest_refusal() {
            if serial != self.seen_refusal {
                self.seen_refusal = serial;
                self.refuse(now, submission_cue(refusal), |line| {
                    status::write_submission_rejection(line, refusal);
                });
            }
        }
        let tick = session.published().map(|published| published.tick);
        if tick == self.seen_tick {
            return;
        }
        self.seen_tick = tick;
        let mut previous = None;
        for rejected in session.rejected.iter().filter(|r| r.player == viewer) {
            if previous != Some(&rejected.reason) {
                self.refuse(now, submission_cue(&rejected.reason), |line| {
                    status::write_submission_rejection(line, &rejected.reason);
                });
            }
            previous = Some(&rejected.reason);
        }
        for notice in session
            .notices
            .iter()
            .filter(|notice| notice.outcome.player() == viewer)
        {
            match outcome_tone(&notice.outcome) {
                Some(FeedTone::Refusal) => {
                    let cue = refusal_cue(status::lacks_supply(&notice.outcome));
                    self.refuse(now, cue, |line| {
                        status::write_outcome(line, &notice.outcome);
                    });
                }
                Some(tone) => {
                    status::write_outcome(self.begin_line(tone, now), &notice.outcome);
                }
                None => {}
            }
        }
        for event in session.task_events.iter().filter(|e| e.owner == viewer) {
            if let Some(build) = event.build {
                self.drop_order(session, build, &event.kind, now);
                continue;
            }
            match event.kind {
                TaskEventKind::StructureCompleted { .. } => self.cues.give(Cue::Complete),
                TaskEventKind::ResourceExhausted => self.cues.give(Cue::Depleted),
                _ => {}
            }
            let line = self.begin_line(task_tone(&event.kind), now);
            status::write_task_event(line, &event.kind, task_names(session, event));
            capitalize(line);
            self.fold_repeat();
        }
        for &(_, reason) in session
            .channel_ends
            .iter()
            .filter(|(owner, _)| *owner == viewer)
        {
            if let Some(text) = status::channel_end_text(reason) {
                let line = self.begin_line(FeedTone::Notice, now);
                line.push_str(text);
                capitalize(line);
            }
        }
        for _ in session.surrenders.iter().filter(|&&who| who != viewer) {
            let line = self.begin_line(FeedTone::Milestone, now);
            line.push_str(peer.unwrap_or("The opponent"));
            line.push_str(" gives up");
        }
    }
}

impl BattleFeed {
    /// Reports that the building order for `build` ended without a building.
    fn drop_order(
        &mut self,
        session: &BattleSession,
        build: BuildSite,
        kind: &TaskEventKind,
        now: f32,
    ) {
        let name = session
            .world()
            .and_then(|world| world.catalog.get(build.structure).ok())
            .map_or("Structure", |archetype| archetype.display_name.as_str());
        let line = self
            .dropped
            .begin_line(FeedTone::Notice, now + DROPPED_TTL_SECONDS);
        status::write_dropped_build(line, name, kind);
        capitalize(line);
        // A count of lost buildings is one builder's news: another's does not replace it.
        if !matches!(
            kind,
            TaskEventKind::BuilderLost { further: 1.. }
                | TaskEventKind::BuilderConsumed { further: 1.. }
        ) {
            self.dropped.supersede();
        }
    }
}

/// The unit of `event` and the place it could not get to, by their catalog names.
fn task_names<'a>(session: &'a BattleSession, event: &TaskEvent) -> (&'a str, &'a str) {
    let name = |id: EntityId| {
        let world = session.world()?;
        let entity = world.entities.get(&id)?;
        let archetype = world.catalog.get(entity.unit_type_id).ok()?;
        Some(archetype.display_name.as_str())
    };
    let place = match event.kind {
        TaskEventKind::Unreachable(place @ TaskPlace::Entity(id)) => {
            status::task_place_name(place, name(id))
        }
        TaskEventKind::Unreachable(place) => status::task_place_name(place, None),
        TaskEventKind::ExtractorLost => gas_building_name(session, event.entity),
        _ => "",
    };
    (name(event.entity).unwrap_or("a unit"), place)
}

/// The catalog name of the building `gatherer`'s faction puts on gas: the one it gathered from, of
/// which nothing is left to ask.
fn gas_building_name(session: &BattleSession, gatherer: EntityId) -> &str {
    let lookup = || {
        let catalog = &session.world()?.catalog;
        let type_id = session.world()?.entities.get(&gatherer)?.unit_type_id;
        let faction = catalog.get(type_id).ok()?.faction;
        catalog
            .archetypes()
            .find(|a| a.faction == faction && a.capabilities.is_gas_extractor)
            .map(|a| a.display_name.as_str())
    };
    lookup().unwrap_or("building on the gas")
}

/// How an outcome is reported, or `None` if a player need not hear of it.
fn outcome_tone(outcome: &AdmissionOutcome) -> Option<FeedTone> {
    let refused = match outcome {
        AdmissionOutcome::Movement(outcome) => outcome.result.is_err(),
        AdmissionOutcome::Production(outcome) => outcome.result.is_err(),
        AdmissionOutcome::Game(outcome) => match outcome.result {
            Err(_) => true,
            Ok(GameCommandReceipt::Refunded { .. } | GameCommandReceipt::Surrendered) => {
                return Some(FeedTone::Notice);
            }
            Ok(GameCommandReceipt::Accepted { .. }) => false,
        },
    };
    refused.then_some(FeedTone::Refusal)
}

/// What a refusal sounds like, by whether supply is what the order lacked.
const fn refusal_cue(lacks_supply: bool) -> Cue {
    if lacks_supply {
        Cue::Supply
    } else {
        Cue::Refusal
    }
}

/// What the refusal `error` of an order that never reached the simulation sounds like.
const fn submission_cue(error: &SubmissionError) -> Cue {
    refusal_cue(matches!(
        error,
        SubmissionError::WarpInRefused(WarpInAdmissionError::Supply { .. })
    ))
}

const fn task_tone(kind: &TaskEventKind) -> FeedTone {
    match kind {
        TaskEventKind::StructureCompleted { .. } => FeedTone::Milestone,
        _ => FeedTone::Notice,
    }
}

/// Raises the first letter of a sentence. Every status sentence starts with an ASCII letter.
pub(super) fn capitalize(line: &mut str) {
    if let Some(first) = line.get_mut(..1) {
        first.make_ascii_uppercase();
    }
}

/// Removes expired lines and appends what the session newly reported to the viewer.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn collect_battle_feed(
    time: Res<'_, Time>,
    session: Res<'_, BattleSession>,
    model: Res<'_, HudModel>,
    screens: Option<Res<'_, NetScreens>>,
    mut feed: ResMut<'_, BattleFeed>,
) {
    if model.settled {
        return;
    }
    let now = time.elapsed_secs();
    feed.expire(now);
    if let Some(viewer) = model.viewer {
        let players = screens.as_deref().and_then(NetScreens::players);
        let peer = players.map(|players| players.peer.shown());
        feed.ingest(&session, viewer, peer, now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::battle_pipeline::commands::SessionGeneration;
    use crate::battle_pipeline::session::CommittedBattleMetadata;
    use sim_types::Tick;

    fn texts(feed: &BattleFeed) -> Vec<&str> {
        feed.lines().map(|line| line.text.as_str()).collect()
    }

    fn push(feed: &mut BattleFeed, text: &str, now: f32) {
        feed.begin_line(FeedTone::Notice, now).push_str(text);
    }

    #[test]
    fn a_full_feed_replaces_its_oldest_line() {
        let mut feed = BattleFeed::default();
        for index in 0..=FEED_LINES {
            push(&mut feed, &index.to_string(), 0.0);
        }
        assert_eq!(texts(&feed), ["1", "2", "3", "4", "5"]);
    }

    #[test]
    fn lines_expire_oldest_first_at_their_time() {
        let mut feed = BattleFeed::default();
        push(&mut feed, "first", 0.0);
        push(&mut feed, "second", 1.0);
        feed.expire(FEED_TTL_SECONDS - 0.5);
        assert_eq!(texts(&feed), ["first", "second"]);
        feed.expire(FEED_TTL_SECONDS);
        assert_eq!(texts(&feed), ["second"]);
        feed.expire(FEED_TTL_SECONDS + 1.0);
        assert_eq!(texts(&feed).len(), 0);
    }

    #[test]
    fn the_ring_survives_wrapping_after_expiry() {
        let mut feed = BattleFeed::default();
        for index in 0..4 {
            push(&mut feed, &format!("old {index}"), 0.0);
        }
        feed.expire(FEED_TTL_SECONDS);
        for index in 0..FEED_LINES {
            push(&mut feed, &format!("new {index}"), 10.0);
        }
        assert_eq!(texts(&feed), ["new 0", "new 1", "new 2", "new 3", "new 4"]);
    }

    #[test]
    fn a_repeated_report_renews_its_line_instead_of_filling_the_feed() {
        let mut feed = BattleFeed::default();
        for (text, now) in [("a", 0.0), ("b", 1.0), ("b", 5.0), ("a", 6.0)] {
            push(&mut feed, text, now);
            feed.fold_repeat();
        }
        assert_eq!(texts(&feed), ["a", "b", "a"]);
        feed.expire(1.0 + FEED_TTL_SECONDS);
        assert_eq!(texts(&feed), ["b", "a"], "the repeat renewed its line");
    }

    #[test]
    fn a_refusal_replaces_the_live_one_that_differs_only_in_a_number() {
        let mut feed = BattleFeed::default();
        let refuse = |feed: &mut BattleFeed, text: &str, now: f32| {
            feed.refuse(now, Cue::Refusal, |line| line.push_str(text));
        };
        refuse(&mut feed, "not enough minerals (need 75, have 62)", 0.0);
        refuse(&mut feed, "not enough gas (need 75, have 62)", 1.0);
        push(&mut feed, "a notice", 2.0);
        refuse(&mut feed, "not enough minerals (need 75, have 172)", 3.0);
        assert_eq!(
            texts(&feed),
            [
                "not enough gas (need 75, have 62)",
                "a notice",
                "not enough minerals (need 75, have 172)"
            ]
        );
        // The replacement lives from when it was written, and expiry still runs oldest first.
        feed.expire(2.0 + FEED_TTL_SECONDS);
        assert_eq!(texts(&feed), ["not enough minerals (need 75, have 172)"]);
    }

    #[test]
    fn a_replacement_works_across_the_ring_s_wrap() {
        let mut feed = BattleFeed::default();
        for index in 0..FEED_LINES + 2 {
            push(&mut feed, &format!("notice {index}"), 0.0);
        }
        feed.refuse(0.0, Cue::Refusal, |line| line.push_str("have 1"));
        push(&mut feed, "last", 0.0);
        feed.refuse(0.0, Cue::Refusal, |line| line.push_str("have 2"));
        assert_eq!(texts(&feed), ["notice 5", "notice 6", "last", "have 2"]);
    }

    #[test]
    fn words_that_differ_are_not_the_same_refusal() {
        assert!(same_but_for_numbers("have 9", "have 100"));
        assert!(!same_but_for_numbers("have 9", "have 9 gas"));
        assert!(!same_but_for_numbers("have 9", "need 9"));
        assert!(!same_but_for_numbers("have 9", "have nine"));
    }

    #[test]
    fn a_rewritten_line_keeps_its_storage() {
        let mut feed = BattleFeed::default();
        for _ in 0..FEED_LINES {
            feed.begin_line(FeedTone::Notice, 0.0)
                .push_str("long enough to have needed its own allocation");
        }
        let storage: Vec<_> = feed.lines().map(|line| line.text.as_ptr()).collect();
        for _ in 0..FEED_LINES {
            feed.begin_line(FeedTone::Refusal, 1.0).push_str("short");
        }
        let reused: Vec<_> = feed.lines().map(|line| line.text.as_ptr()).collect();
        assert_eq!(storage, reused);
    }

    #[test]
    fn clearing_forgets_lines_and_what_was_read() {
        let mut feed = BattleFeed::default();
        push(&mut feed, "stale", 0.0);
        feed.seen_tick = Some(9);
        feed.seen_refusal = 3;
        feed.clear();
        assert_eq!(texts(&feed).len(), 0);
        assert_eq!(feed.seen_tick, None);
        assert_eq!(feed.seen_refusal, 0);
    }

    #[test]
    fn a_sentence_is_capitalized_only_at_its_first_letter() {
        let mut line = String::from("a unit is lost");
        capitalize(&mut line);
        assert_eq!(line, "A unit is lost");
        let mut empty = String::new();
        capitalize(&mut empty);
        assert_eq!(empty, "");
    }

    #[test]
    fn a_lost_gas_building_is_called_as_the_gatherer_s_side_calls_it(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let mut world = sim_fixtures::default_battle_sandbox()?;
        let session = BattleSession::prepare(
            SessionGeneration::FIRST,
            &mut world,
            CommittedBattleMetadata::default(),
        )?;
        let (&gatherer, entity) = world.entities.iter().next().ok_or("an entity")?;
        let owner = entity.owner;
        let faction = world.catalog.get(entity.unit_type_id)?.faction;
        let building = world
            .catalog
            .archetypes()
            .find(|a| a.faction == faction && a.capabilities.is_gas_extractor)
            .ok_or("its side has a gas building")?;
        let expected = format!("The {} was lost", building.display_name);
        let mut session = session.with_world(world);
        session.task_events = vec![TaskEvent {
            tick: Tick(1),
            entity: gatherer,
            owner,
            kind: TaskEventKind::ExtractorLost,
            build: None,
        }];
        let mut feed = BattleFeed {
            seen_tick: Some(9),
            ..BattleFeed::default()
        };
        feed.ingest(&session, owner, None, 1.0);
        assert_eq!(texts(&feed), [expected.as_str()]);
        Ok(())
    }

    #[test]
    fn an_opponent_who_gives_up_is_told_once_and_the_viewer_is_not_told_of_themself(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let mut world = sim_fixtures::default_battle_sandbox()?;
        let mut session = BattleSession::prepare(
            SessionGeneration::FIRST,
            &mut world,
            CommittedBattleMetadata::default(),
        )?;
        let (viewer, other) = (PlayerId(0), PlayerId(1));
        session.surrenders = vec![other, viewer];
        // The feed last read another tick than the session's, which was never published here.
        let mut feed = BattleFeed {
            seen_tick: Some(9),
            ..BattleFeed::default()
        };
        feed.ingest(&session, viewer, None, 1.0);
        feed.ingest(&session, viewer, None, 1.1);
        assert_eq!(texts(&feed), ["The opponent gives up"]);

        // Over a network the other player has a name.
        let mut feed = BattleFeed {
            seen_tick: Some(9),
            ..BattleFeed::default()
        };
        feed.ingest(&session, viewer, Some("Ben"), 1.0);
        assert_eq!(texts(&feed), ["Ben gives up"]);
        Ok(())
    }

    #[test]
    fn only_a_completion_is_a_milestone() {
        assert_eq!(
            task_tone(&TaskEventKind::Unreachable(TaskPlace::Site)),
            FeedTone::Notice
        );
        assert_eq!(
            task_tone(&TaskEventKind::StructureCompleted {
                foundation: EntityId(1),
            }),
            FeedTone::Milestone
        );
    }
}
