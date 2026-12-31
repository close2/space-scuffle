//! One side of a match, from the handshake to the goodbye.
//!
//! # Responsibility
//! [`Lockstep`]: who the peer is, what is sent when, and when the session ends and why. The match
//! itself is `play`'s, and what follows the end is `farewell`'s.
//!
//! # The course of a session
//! ```text
//! guest  Joining --Hello--> host Waiting        the host compares build, rules and faction
//!        Asking  <--Asked--      Waiting        its player reads who asks, and answers (`door`)
//!        Loading <--Offer-- Loading             yes; or a Refusal, and the host stays Waiting
//!        begin(checksum)    begin(checksum)     each side builds the starting world
//!        Playing <-Update-> Playing             tick 0 runs when both sides' turn 0 is there
//!        Ended   <-Update-> Ended               with a goodbye that says why, until it is confirmed
//! ```
//! Everything is repeated until it is answered, so any datagram may be lost.
//!
//! # Invariants
//! - A session serves one match and one peer. Once it has ended it stays ended.
//! - A datagram that is damaged, a stranger's or out of place is counted and changes nothing. Only
//!   one that carries this session's tag can end it, apart from another version's answer to a
//!   guest that has no peer yet.
//! - Before the first tick a peer that is gone is told from one that takes its time: the silent one
//!   ends the session within seconds, the other has minutes.
//! - Once a match has begun, a silent peer does not end it before [`OUTAGE_LIMIT`]. Nothing is
//!   lost meanwhile: both sides keep their worlds and repeat what is unconfirmed, so the match
//!   goes on with the first datagrams that arrive again. After a longer interruption both sides
//!   count down first (`countdown`).
//! - What speaks for the silent peer's game having been closed is told ([`Lockstep::gone_hint`])
//!   and ends nothing, since anybody could send it.
//! - A host's player is asked before anybody gets a match, but for the guest of its last one, if
//!   it waits for that one ([`Lockstep::again_after`]).
//! - A side whose game was closed can come back with the other's help (`rejoin`), once it has shown
//!   that it played the match. Nobody else learns that there is one.
//! - The peer may move to another address. Only an update with this session's tag that is newer
//!   than every one before shows where it is ([`Lockstep::receive_from_elsewhere`]), or, of a
//!   player on the way back, the proof of the match (`session/returning.rs`).

use crate::again::{MatchKey, Whereabouts};
use crate::countdown::COUNTED_SILENCE;
use crate::door::{pass_of, Answer, Asking, Door, LastGuest, Question};
use crate::farewell::{Farewell, Reception};
use crate::gone::{GoneHint, Silence, Suspicion};
use crate::identity::{Identity, Label, MatchSetup, RulesDigest, Seat, Slug};
use crate::link::Link;
use crate::message::{
    version_notice, version_of, Goodbye, Message, Refusal, OPEN_KEY, PROTOCOL_VERSION,
};
use crate::outcome::{of_ending, Outcome};
use crate::play::{Desync, Fault, Play, Step, SubmitError, Violation, Wait};
use sim_types::{PlayerCommand, PlayerSlot, Tick};
use std::collections::VecDeque;
use std::net::IpAddr;
use std::time::Duration;

mod returning;

pub(crate) use returning::waiting_proof;
use returning::Returning;

/// How long a guest asks before it gives up.
pub const JOIN_LIMIT: Duration = Duration::from_secs(15);

/// How long the two sides have to build their starting worlds once the match is agreed. First
/// matches on Windows without a graphics card took 59 to 91 s (Windows runner, 2026-12-28), and a
/// weaker computer takes longer. It is generous because whoever waits may leave at any time, and a
/// peer that is gone is noticed after [`LOADING_SILENCE`].
pub const LOADING_LIMIT: Duration = Duration::from_secs(300);

/// How long a host that has answered a guest may be silent while the guest asks on, and a guest
/// when it is offered the match. Neither program is busy then, so the silent one is gone. It is
/// long enough for a host that puts a match away to wait for a player again.
pub const ASKING_SILENCE: Duration = Duration::from_secs(10);

/// How long a side that builds its starting world may be silent: longer than a slow computer may
/// stand still over it. The program steps its session once a frame, and one frame of a computer that
/// draws the first picture without a graphics card took 41 and 52 s (Windows runner, 2026-12-28).
/// A peer that is really gone is noticed as late, but whoever waits may leave at any time. It is
/// shorter than [`LOADING_LIMIT`], which ends the loading of a peer that answers.
pub const LOADING_SILENCE: Duration = Duration::from_secs(90);

/// How long a match that has begun waits for a peer that is silent, or that answers but sends no
/// turn. A router takes two to four minutes to start again and its line some more. Waiting long
/// costs nobody anything, since either player may leave at any time.
pub const OUTAGE_LIMIT: Duration = Duration::from_secs(600);

/// How long the peer must be silent, or its turn late, for the match to count as interrupted.
pub const OUTAGE_NOTICE: Duration = Duration::from_secs(3);

/// Time between two repeats when nothing new is to be said: one tick.
pub(crate) const REPEAT: Duration = Duration::from_millis(40);

/// Time between two repeats of a hello or an offer.
pub(crate) const HANDSHAKE_REPEAT: Duration = Duration::from_millis(200);

/// How long the peer must be silent for this side to say only that it is there, and no longer to
/// repeat what is not confirmed, which may be long. A poor line does not lose six updates in a row.
const QUIET_AFTER: Duration = Duration::from_millis(250);

/// The same while the peer gets the record: it speaks only every [`HANDSHAKE_REPEAT`].
const QUIET_AFTER_RECORD: Duration = Duration::from_secs(1);

/// The part of the peer's silence that may pass between two repeats: once the line is back, the match
/// waits for one of them, at most a tenth of the time it has stood.
const QUIET_SHARE: u32 = 10;

/// Longest time between two repeats to a silent peer.
const QUIET_REPEAT: Duration = Duration::from_millis(750);

/// Longest time one call may let pass, so that a machine waking from sleep does not find every
/// limit exceeded before it has read what arrived.
pub(crate) const LONGEST_STEP: Duration = Duration::from_secs(1);

/// Datagrams of the peer read each second. An honest one sends about 25, or up to 100 when it
/// orders whole armies about.
const DATAGRAMS_PER_SECOND: u32 = 250;

/// Time from one package for a returning side ([`Lockstep::admit_return`]) to the next. Writing one
/// copies the whole record, which a hostile player could otherwise ask for thousands of times a second.
const RECORD_PAUSE: Duration = Duration::from_secs(1);

/// Most answers to hellos waiting to be sent.
const MAX_REPLIES: usize = 8;

/// How often a guest says that it asks no more. Nobody confirms it; if all are lost, its silence
/// says the same a little later.
const WITHDRAWALS: usize = 3;

/// What a host decides before anyone joins.
#[derive(Clone, Debug)]
pub struct HostConfig {
    /// What this machine plays with.
    pub identity: Identity,
    /// The host's place.
    pub seat: Seat,
    /// The slot of whoever joins.
    pub guest_slot: PlayerSlot,
    /// The start loadouts a guest may choose from.
    pub guest_loadouts: Vec<Slug>,
    /// The map, by the name of its file.
    pub map: Slug,
    /// Digest of the map file.
    pub map_digest: RulesDigest,
    /// Seed of the simulation's random numbers.
    pub seed: u64,
}

/// What a guest brings.
#[derive(Clone, Debug)]
pub struct GuestConfig {
    /// What this machine plays with.
    pub identity: Identity,
    /// Name to show.
    pub name: Label,
    /// The start loadout the guest wants to play.
    pub loadout: Slug,
}

/// Why a session is over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EndReason {
    /// The local player left.
    Left,
    /// This side cannot build the offered match.
    Unplayable,
    /// The other player left.
    PeerLeft,
    /// The other player left while the match was interrupted, or does not come back into it after
    /// their game was closed, so nobody won it.
    PeerGaveUp,
    /// The other side cannot build the offered match.
    PeerUnplayable,
    /// Guest: the host fell silent before its player had answered.
    Unanswered,
    /// The match was agreed, but did not start within [`LOADING_LIMIT`].
    NotLoaded,
    /// The other side was silent or sent no turn for too long, or says so of this one.
    TimedOut,
    /// No host answered.
    NoAnswer,
    /// The host turned this guest away.
    Refused(Refusal),
    /// The host speaks this version of the protocol.
    Version(u16),
    /// The worlds differ.
    Desync(Desync),
    /// The peer broke the protocol.
    Violation(Violation),
    /// The peer says this side broke the protocol.
    Rejected,
    /// The match is over for the other side, which this one learned when it wanted to come back into it
    /// or when the other one left. With how it ended, if the other side knows. Without that the match
    /// may only be one that cannot be entered again.
    NoMatch(Option<Outcome>),
    /// The other player left and says that the match was decided so, from this side's point of view. This
    /// side has run every turn of theirs and its caller has not noted that ([`Lockstep::set_outcome`]), so
    /// nobody won.
    Disputed(Outcome),
}

/// Where a session stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase<'a> {
    /// Host: nobody has joined yet. [`Lockstep::question`] says who wants to.
    Waiting,
    /// Guest: the host has not answered yet.
    Joining,
    /// Guest: the host's player is asked whether to play this match. The caller may
    /// [`Lockstep::decline`] it.
    Asking(&'a MatchSetup),
    /// Guest: the host has a match, running or over, that it has not put away. This side asks on.
    Busy,
    /// The match is agreed. The caller builds the starting world and calls [`Lockstep::begin`].
    Loading(&'a MatchSetup),
    /// The match runs.
    Playing(&'a MatchSetup),
    /// The game was closed in the middle of a match, and the other side is asked for the record of
    /// it. See [`Lockstep::coming_back`].
    Returning,
    /// The record is here. The caller builds the starting world, runs what
    /// [`Lockstep::next_recorded`] gives, some ticks a frame, and calls [`Lockstep::rejoin`].
    Replaying(&'a MatchSetup),
    /// The session is over.
    Ended(&'a EndReason),
}

/// A call that does not fit the session's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CallError {
    /// Host and guest were given the same slot.
    #[error("both players would sit on slot {0}")]
    SharedSlot(PlayerSlot),
    /// `begin` without an offered match, or a second time.
    #[error("there is no match to begin")]
    NothingToBegin,
    /// `finish_tick` without a turn handed out.
    #[error("there is no tick to finish")]
    NothingToFinish,
    /// `set_paused` outside a match, or with no time left to pause.
    #[error("the match cannot be paused")]
    CannotPause,
}

/// The two ways into a session.
#[derive(Debug)]
enum Role {
    Host(HostConfig, Door),
    Guest(GuestConfig, Asking),
}

#[derive(Debug)]
enum Stage {
    /// No peer yet: a host waits, a guest asks.
    Open,
    Linked(Box<Link>),
    /// On the way back into a match.
    Returning(Box<Returning>),
    Ended {
        reason: EndReason,
        /// The goodbye to the peer, if there was one.
        farewell: Option<Farewell>,
    },
}

/// One side of a match over a network.
///
/// Every frame: pass each datagram that arrived to [`Self::receive`], the time since the last
/// frame to [`Self::advance`], run ticks while [`Self::next_tick`] gives them, and send what
/// [`Self::outgoing`] returns until it returns nothing.
#[derive(Debug)]
pub struct Lockstep {
    role: Role,
    /// The token that keys what the peer sends to this side.
    token: u64,
    /// The match before, if this session is to be the next one of the same two players.
    last_match: Option<MatchKey>,
    stage: Stage,
    outbox: VecDeque<Vec<u8>>,
    /// Whether something is to be sent without waiting for the next repeat.
    due: bool,
    since_sent: Duration,
    /// The peer's, or the host's since a guest began to ask.
    silence: Silence,
    /// Position in the running second, and the datagrams read in it.
    second: (Duration, u32),
    /// Time until another package may be written, by [`RECORD_PAUSE`].
    record_pause: Duration,
    dropped: u64,
}

impl Lockstep {
    /// A host that waits for a guest. `token` must be random and new for every session.
    ///
    /// # Errors
    /// [`CallError::SharedSlot`] if the guest would sit on the host's slot.
    pub fn host(config: HostConfig, token: u64) -> Result<Self, CallError> {
        if config.seat.slot == config.guest_slot {
            return Err(CallError::SharedSlot(config.guest_slot));
        }
        Ok(Self::new(Role::Host(config, Door::default()), token))
    }

    /// A guest that asks to join. `token` must be random and new for every session.
    #[must_use]
    pub fn join(config: GuestConfig, token: u64) -> Self {
        Self::new(Role::Guest(config, Asking::default()), token)
    }

    /// Makes this the next match of the two who played the one of `key`. A guest shows the host
    /// that it is that guest. A host waits for it: it gets the match without a question, which
    /// everybody else still has to ask.
    #[must_use]
    pub const fn again_after(mut self, key: MatchKey) -> Self {
        self.last_match = Some(key);
        self
    }

    fn new(role: Role, token: u64) -> Self {
        Self {
            role,
            token,
            last_match: None,
            stage: Stage::Open,
            outbox: VecDeque::new(),
            due: true,
            since_sent: Duration::ZERO,
            silence: Silence::default(),
            second: (Duration::ZERO, 0),
            record_pause: Duration::ZERO,
            dropped: 0,
        }
    }

    /// Where the session stands.
    #[must_use]
    pub fn phase(&self) -> Phase<'_> {
        match (&self.stage, &self.role) {
            (Stage::Open, Role::Host(..)) => Phase::Waiting,
            (Stage::Open, Role::Guest(_, asking)) => match &asking.setup {
                _ if asking.busy => Phase::Busy,
                Some(setup) => Phase::Asking(setup),
                None => Phase::Joining,
            },
            (Stage::Linked(link), _) if link.play.has_begun() => Phase::Playing(&link.setup),
            (Stage::Linked(link), _) => Phase::Loading(&link.setup),
            (Stage::Returning(back), _) => back.phase(),
            (Stage::Ended { reason, .. }, _) => Phase::Ended(reason),
        }
    }

    /// The connection to the peer, for as long as the session has one or something to tell it.
    fn link(&self) -> Option<&Link> {
        match &self.stage {
            Stage::Linked(link) => Some(link),
            Stage::Returning(back) => back.link.as_deref(),
            Stage::Ended { farewell, .. } => farewell.as_ref()?.link(),
            Stage::Open => None,
        }
    }

    /// The key of the agreed match, until its farewell is taken.
    #[must_use]
    pub fn match_key(&self) -> Option<MatchKey> {
        self.link().map(|link| link.key)
    }

    /// Tells the peer where this side's player is, from the end of a match on that was played to
    /// its end. Both sides then stay in touch until one parts ([`Whereabouts::is_final`]).
    pub fn set_whereabouts(&mut self, place: Whereabouts) {
        match &mut self.stage {
            Stage::Linked(link) => link.place = Some(place),
            Stage::Ended {
                farewell: Some(farewell),
                ..
            } => farewell.set_place(place),
            Stage::Open | Stage::Returning(_) | Stage::Ended { farewell: None, .. } => {}
        }
    }

    /// Notes how the match has ended, from this side's point of view, as soon as its world shows it. The
    /// other player is told if they come back after their game was closed ([`EndReason::NoMatch`]);
    /// they are not let into a decided match again. A match that ends without this has the outcome
    /// that its [`EndReason`] stands for.
    pub fn set_outcome(&mut self, outcome: Outcome) {
        match &mut self.stage {
            Stage::Linked(link) => link.outcome = Some(outcome),
            Stage::Ended {
                farewell: Some(farewell),
                ..
            } => farewell.set_outcome(outcome),
            Stage::Open | Stage::Returning(_) | Stage::Ended { farewell: None, .. } => {}
        }
    }

    /// Where the other player is after a match that was played to its end, or `None` while they
    /// have not said so or once they are not heard any more.
    #[must_use]
    pub fn peer_whereabouts(&self) -> Option<Whereabouts> {
        match &self.stage {
            Stage::Linked(link) => link.peer_place,
            Stage::Ended { farewell, .. } => farewell.as_ref()?.peer_place(),
            Stage::Open | Stage::Returning(_) => None,
        }
    }

    fn play(&self) -> Option<&Play> {
        match &self.stage {
            Stage::Linked(link) => Some(&link.play),
            _ => None,
        }
    }

    fn play_mut(&mut self) -> Option<&mut Play> {
        match &mut self.stage {
            Stage::Linked(link) => Some(&mut link.play),
            _ => None,
        }
    }

    /// Ticks between giving a command and its effect, for commands given now.
    #[must_use]
    pub fn input_delay(&self) -> Option<u32> {
        self.play().map(Play::delay)
    }

    /// Time a turn and its answer were under way lately, to a quarter of a tick, with what each side
    /// waits for its next picture. `None` until both sides have measured it.
    #[must_use]
    pub fn round_trip(&self) -> Option<Duration> {
        self.play().and_then(Play::round_trip)
    }

    /// The next tick to run.
    #[must_use]
    pub fn tick(&self) -> Option<Tick> {
        self.play().map(|play| Tick(play.tick()))
    }

    /// The slot of the local player, once a match is agreed or its record is asked for.
    #[must_use]
    pub fn local_slot(&self) -> Option<PlayerSlot> {
        match &self.stage {
            Stage::Ended { .. } => None,
            _ => self.link().map(|link| link.play.own()),
        }
    }

    /// Time that has passed since the last tick was due and that no tick has used yet: how far a
    /// picture between two ticks has come, out of [`TICK_PERIOD`](crate::TICK_PERIOD).
    #[must_use]
    pub fn unused_time(&self) -> Option<Duration> {
        self.play().map(Play::debt)
    }

    /// Time the local player may still pause the match.
    #[must_use]
    pub fn pause_left(&self) -> Option<Duration> {
        self.play().map(Play::pause_left)
    }

    /// Time the other player may still pause the match, by this side's clock.
    #[must_use]
    pub fn peer_pause_left(&self) -> Option<Duration> {
        self.play().map(Play::peer_pause_left)
    }

    /// How long an interrupted match still waits for the other player before it ends. `None`
    /// while it is not interrupted: before its first tick, and until the peer has been silent, or
    /// its turn late, for [`OUTAGE_NOTICE`]. A match whose other player is on the way back is
    /// interrupted too, but its time runs only while they are not heard.
    #[must_use]
    pub fn outage_left(&self) -> Option<Duration> {
        let play = self.play().filter(|play| play.tick() > 0)?;
        if self.awaits_return() {
            return Some(OUTAGE_LIMIT.saturating_sub(self.silence.length()));
        }
        let outage = self.silence.length().max(play.waited());
        (outage >= OUTAGE_NOTICE).then(|| OUTAGE_LIMIT.saturating_sub(outage))
    }

    /// Whether the other player of a match that has begun is not heard, so that they may be anywhere:
    /// for [`OUTAGE_NOTICE`] in a running match, and on the way back into one until they let this
    /// side in.
    #[must_use]
    pub fn is_peer_lost(&self) -> bool {
        match &self.stage {
            Stage::Returning(back) => !back.is_heard(),
            Stage::Linked(link) => link.play.tick() > 0 && self.silence.length() >= OUTAGE_NOTICE,
            Stage::Open | Stage::Ended { .. } => false,
        }
    }

    /// Time until a match goes on whose interruption is over, or `None` while none is counted. A
    /// pause goes before it.
    #[must_use]
    pub fn resumes_in(&self) -> Option<Duration> {
        self.play()?.resumes_in()
    }

    /// What is left of the countdown after an interruption, under a pause too. A pause counts only
    /// from its end on.
    #[must_use]
    pub fn countdown_left(&self) -> Option<Duration> {
        self.play()?.countdown.left()
    }

    /// What speaks for the other player's game having been closed, in which case the interrupted
    /// match goes on only if they come back into it. `None` while it is not interrupted or nothing is
    /// known, and while they come back.
    #[must_use]
    pub fn gone_hint(&self) -> Option<GoneHint> {
        self.outage_left()?;
        match &self.stage {
            Stage::Linked(link) if self.coming_back_stage().is_none() => link.suspicion.hint(),
            _ => None,
        }
    }

    /// Takes note that the peer's computer says that no program listens at its port.
    pub(crate) fn note_closed_port(&mut self) {
        if let Stage::Linked(link) = &mut self.stage {
            link.suspicion.note(GoneHint::PortClosed);
        }
    }

    /// Number of the newest update of the peer, which grows while the peer is heard. `None`
    /// unless a match runs and has come past its first tick.
    #[must_use]
    pub fn newest_heard(&self) -> Option<u64> {
        match &self.stage {
            Stage::Linked(link) if link.play.tick() > 0 => Some(link.newest),
            _ => None,
        }
    }

    /// Datagrams dropped as damaged, foreign or too many.
    #[must_use]
    pub const fn dropped(&self) -> u64 {
        self.dropped
    }

    /// Host: what became of the last guest that got no match.
    #[must_use]
    pub const fn last_guest(&self) -> Option<&LastGuest> {
        match &self.role {
            Role::Host(_, door) => door.last_guest.as_ref(),
            Role::Guest(..) => None,
        }
    }

    /// Host: notes whether this computer let out the answer to whoever asked last.
    pub(crate) fn note_answer(&mut self, is_sent: bool) {
        if let Role::Host(_, door) = &mut self.role {
            door.note_answer(is_sent);
        }
    }

    /// Host: who wants to play, while the phase is [`Phase::Waiting`].
    #[must_use]
    pub fn question(&self) -> Option<Question<'_>> {
        match (&self.stage, &self.role) {
            (Stage::Open, Role::Host(_, door)) => door.question(),
            _ => None,
        }
    }

    /// Host: answers the question of this `id`. After a yes the match is agreed as soon as the
    /// guest is heard again. Does nothing if the question does not stand any more.
    pub fn answer(&mut self, id: u64, yes: bool) {
        if let (Stage::Open, Role::Host(_, door)) = (&self.stage, &mut self.role) {
            door.answer(id, yes);
        }
    }

    /// Reports the starting world built and its checksum, which lets the match start.
    ///
    /// # Errors
    /// [`CallError::NothingToBegin`] unless the phase is [`Phase::Loading`].
    pub fn begin(&mut self, checksum: u64) -> Result<(), CallError> {
        let play = self.play_mut().filter(|play| !play.has_begun());
        let result = play.ok_or(CallError::NothingToBegin)?.begin(checksum);
        self.end_on_desync(result);
        Ok(())
    }

    /// Queues a command of the local player. It takes effect [`Self::input_delay`] ticks after
    /// the next tick, or later in a burst beyond the limits on a turn.
    ///
    /// # Errors
    /// Refuses a command that is not the local player's or cannot be sent. Legality is not
    /// checked: the simulation judges it on both sides when the tick runs.
    pub fn submit(&mut self, command: PlayerCommand) -> Result<(), SubmitError> {
        self.play_mut()
            .ok_or(SubmitError::NotPlaying)?
            .submit(command)
    }

    /// The next tick's commands, or why no tick runs now.
    ///
    /// When the other player has left, their last turns still run, so that a match the leaver saw
    /// to its end ends here as well. The session ends when no turn of theirs is left. If they say that the
    /// match was decided, it waits a little longer for [`Self::set_outcome`].
    pub fn next_tick(&mut self) -> Step {
        let Stage::Linked(link) = &mut self.stage else {
            return Step::Wait(Wait::NoMatch);
        };
        let step = link.play.next();
        match step {
            // A turn was sealed with it; the peer needs it as soon as possible.
            Step::Run(_) => {
                self.due = true;
                link.left_for = Duration::ZERO;
            }
            Step::Wait(Wait::NotDue | Wait::Unfinished) => {}
            Step::Wait(_) if link.peer_left => {
                let Some(reason) = link.ending_after_peer() else {
                    return Step::Wait(Wait::NotDue);
                };
                self.end(reason, Some(Goodbye::Heard));
                return Step::Wait(Wait::NoMatch);
            }
            Step::Wait(_) => {}
        }
        step
    }

    /// Reports the world's checksum after the turn handed out last.
    ///
    /// # Errors
    /// [`CallError::NothingToFinish`] if no turn is out.
    pub fn finish_tick(&mut self, checksum: u64) -> Result<(), CallError> {
        let play = self.play_mut().filter(|play| play.is_unfinished());
        let result = play.ok_or(CallError::NothingToFinish)?.finish(checksum);
        self.end_on_desync(result);
        Ok(())
    }

    pub(crate) const fn is_host(&self) -> bool {
        matches!(self.role, Role::Host(..))
    }

    /// Pauses the match or ends the local player's pause.
    ///
    /// # Errors
    /// [`CallError::CannotPause`] outside a match, or when the allowance is spent.
    pub fn set_paused(&mut self, paused: bool) -> Result<(), CallError> {
        let play = self.play_mut().ok_or(CallError::CannotPause)?;
        if paused && (!play.has_begun() || play.pause_left().is_zero()) {
            return Err(CallError::CannotPause);
        }
        play.set_paused(paused);
        self.due = true;
        Ok(())
    }

    /// Ends the session for the local player. Go on calling [`Self::advance`],
    /// [`Self::receive`] and [`Self::outgoing`], or hand the [`Self::take_farewell`] on, so that
    /// the peer hears of it.
    ///
    /// Leaving an interrupted match ([`Self::outage_left`]) gives nothing away, nor does leaving
    /// before it goes on ([`Self::resumes_in`]): the peer is told so when the line is back. Whoever leaves on the way back into a match ([`Self::coming_back`])
    /// gives it up, and the partner is told so with the proof of the match even if it was not heard yet.
    pub fn leave(&mut self) {
        if self.give_up() {
            return;
        }
        // Whoever turns back on the way into the match leaves it interrupted.
        let is_returning = matches!(self.stage, Stage::Returning(_));
        let is_interrupted = self.outage_left().is_some() || self.resumes_in().is_some();
        let goodbye = if is_returning || is_interrupted {
            Goodbye::GaveUp
        } else {
            Goodbye::Left
        };
        let withdrawal = self.withdrawal(false);
        self.end(EndReason::Left, Some(goodbye));
        self.outbox.extend(withdrawal);
    }

    /// As [`Self::leave`], for a program that closes. The other player of a match that was played to
    /// its end hears that as well. The partner of a player on the way back into a match that has not
    /// let them in yet hears nothing: they may start the program once more.
    pub fn close(&mut self) {
        if matches!(&self.stage, Stage::Returning(back) if !back.is_heard()) {
            return self.end(EndReason::Left, None);
        }
        if self.link().is_some_and(|link| link.place.is_some()) {
            self.set_whereabouts(Whereabouts::Closed);
        }
        self.leave();
    }

    /// What a guest without an offer tells the host when it goes.
    fn withdrawal(&self, unplayable: bool) -> Vec<Vec<u8>> {
        let token = self.token;
        match (&self.stage, &self.role) {
            (Stage::Open, Role::Guest(..)) => {
                vec![Message::Withdraw { token, unplayable }.encode(OPEN_KEY); WITHDRAWALS]
            }
            _ => Vec::new(),
        }
    }

    /// Takes what the ended session still has to say to its peer, for whoever keeps the socket.
    /// `None` when the peer knows and does not come back to ask, when there is no peer, and while the session is not over. The
    /// session itself says nothing more.
    pub fn take_farewell(&mut self) -> Option<Farewell> {
        match &mut self.stage {
            Stage::Ended { farewell, .. } => farewell.take().filter(|farewell| !farewell.is_over()),
            Stage::Open | Stage::Linked(_) | Stage::Returning(_) => None,
        }
    }

    /// Ends the session because its match cannot be built here.
    pub fn decline(&mut self) {
        let withdrawal = self.withdrawal(true);
        self.end(EndReason::Unplayable, Some(Goodbye::Unplayable));
        self.outbox.extend(withdrawal);
    }

    fn end_on_desync(&mut self, result: Result<(), Desync>) {
        if let Err(desync) = result {
            self.end(EndReason::Desync(desync), Some(Goodbye::Desync(desync)));
        }
    }

    /// Ends the session, once. `goodbye` is what the peer is told, if there is one.
    fn end(&mut self, reason: EndReason, goodbye: Option<Goodbye>) {
        if matches!(self.stage, Stage::Ended { .. }) {
            return;
        }
        let mut link = match std::mem::replace(&mut self.stage, Stage::Open) {
            Stage::Linked(link) => Some(link),
            Stage::Returning(back) => back.link,
            Stage::Open | Stage::Ended { .. } => None,
        };
        let decided = link.as_ref().and_then(|link| link.outcome);
        let goodbye = match (decided, goodbye) {
            // Nobody gives a decided match away, or up.
            (Some(outcome), Some(Goodbye::Left | Goodbye::GaveUp | Goodbye::TimedOut)) => {
                Some(Goodbye::Decided(outcome))
            }
            _ => goodbye,
        };
        if let Some(link) = &mut link {
            link.outcome = decided.or_else(|| of_ending(&reason, goodbye));
        }
        let farewell = link
            .zip(goodbye)
            .map(|(link, goodbye)| Farewell::parting(self.token, link, goodbye, &reason));
        self.stage = Stage::Ended { reason, farewell };
        self.outbox.clear();
    }

    /// Lets `elapsed` real time pass since the last call.
    pub fn advance(&mut self, elapsed: Duration) {
        let elapsed = elapsed.min(LONGEST_STEP);
        self.since_sent += elapsed;
        self.second.0 += elapsed;
        self.record_pause = self.record_pause.saturating_sub(elapsed);
        if self.second.0 >= Duration::from_secs(1) {
            self.second = (Duration::ZERO, 0);
        }
        let repeat = match &self.stage {
            Stage::Open | Stage::Returning(_) => HANDSHAKE_REPEAT,
            Stage::Linked(link) if !link.answered => HANDSHAKE_REPEAT,
            _ => REPEAT,
        };
        let silence = self.silence.pass(elapsed);
        self.due |= self.since_sent >= repeat_to_silent(repeat, silence);
        match &mut self.stage {
            Stage::Open => {
                let (limit, reason) = match &mut self.role {
                    Role::Host(_, door) => return door.advance(elapsed),
                    Role::Guest(_, asking) if asking.is_heard() => {
                        (ASKING_SILENCE, EndReason::Unanswered)
                    }
                    Role::Guest(..) => (JOIN_LIMIT, EndReason::NoAnswer),
                };
                if silence >= limit {
                    self.end(reason, None);
                }
            }
            Stage::Linked(link) => {
                // Whoever is on the way back is heard, but does not play yet. Before the first tick
                // there is nothing to interrupt (`outage_left`), and a pause counts.
                let is_interrupted =
                    link.play.tick() > 0 && (silence >= OUTAGE_NOTICE || link.shipment.is_some());
                link.play.advance(elapsed, is_interrupted);
                if let Some(shipment) = &mut link.shipment {
                    shipment.advance(elapsed);
                }
                link.left_for += elapsed;
                let ending = if link.play.tick() == 0 {
                    link.arranging += elapsed;
                    arrangement_ending(link, silence)
                } else {
                    // Whoever runs the match again sends no turns, for as long as that takes.
                    let late = match link.shipment {
                        Some(_) => Duration::ZERO,
                        None => link.play.waited(),
                    };
                    let outage = silence.max(late);
                    (outage >= OUTAGE_LIMIT).then_some((EndReason::TimedOut, Goodbye::TimedOut))
                };
                if let Some((reason, goodbye)) = ending {
                    self.end(reason, Some(goodbye));
                }
            }
            Stage::Returning(back) => {
                if let Some((reason, goodbye)) = back.ending(silence) {
                    self.end(reason, goodbye);
                }
            }
            Stage::Ended { farewell, .. } => {
                if let Some(farewell) = farewell {
                    farewell.advance(elapsed);
                }
            }
        }
    }

    /// Whether [`Self::outgoing`] has something for the peer now.
    pub(crate) fn is_about_to_speak(&self) -> bool {
        self.due || !self.outbox.is_empty()
    }

    /// The next datagram to send to the peer, or nothing until more time has passed. The caller
    /// sends it to whoever sent the last datagram given to [`Self::receive`] while the phase is
    /// [`Phase::Waiting`], and to the peer from then on.
    pub fn outgoing(&mut self) -> Option<Vec<u8>> {
        if let Stage::Ended { farewell, .. } = &mut self.stage {
            // Without a farewell only a withdrawal can be left.
            return match farewell {
                Some(farewell) => farewell.outgoing(),
                None => self.outbox.pop_front(),
            };
        }
        if self.outbox.is_empty() && self.due {
            self.due = false;
            self.since_sent = Duration::ZERO;
            self.fill_outbox();
        }
        self.outbox.pop_front()
    }

    fn fill_outbox(&mut self) {
        match &mut self.stage {
            Stage::Open => {
                if let Role::Guest(guest, asking) = &self.role {
                    let again = self.last_match.map(|key| key.proof(self.token));
                    self.outbox
                        .push_back(hello(self.token, asking.pass, again, guest));
                }
            }
            Stage::Linked(link) if !link.answered => {
                let offer = Message::Offer {
                    token: self.token,
                    setup: link.setup.clone(),
                };
                self.outbox.push_back(offer.encode(link.peer_token));
            }
            Stage::Returning(back) => {
                self.outbox.push_back(back.speak(self.token));
                self.outbox
                    .extend(back.show_place(self.token, self.silence.length()));
            }
            Stage::Linked(link) => {
                let quiet_after = match link.shipment {
                    Some(_) => QUIET_AFTER_RECORD,
                    None => QUIET_AFTER,
                };
                let is_quiet = self.silence.length() >= quiet_after;
                // A silent peer gets only a sign: once it answers, it gets the rest.
                // At a low frame rate some part of the record is always due, and the rest must not wait
                // for that: a partner who has crashed again finds this side by it.
                if is_quiet || link.write_pieces(&mut self.outbox) {
                    self.outbox.push_back(link.write_sign(None));
                } else {
                    link.write_updates(None, &mut self.outbox);
                }
                // A host that was started again answers a hello. Without a pass it is not yet a
                // question to that host's player, and the host of this match knows its token. One
                // that comes back finds this side by it, wherever it is now.
                if let Role::Guest(guest, _) = &self.role {
                    if link.play.tick() > 0 && link.suspicion.asks(self.silence.length()) {
                        let waits = Some(waiting_proof(link.key, self.token));
                        self.outbox.push_back(hello(self.token, 0, waits, guest));
                    }
                }
            }
            Stage::Ended { .. } => {}
        }
    }

    /// Takes one datagram that came from another address than the peer's, and returns whether the
    /// peer sent it, so that the caller writes to that address from now on.
    ///
    /// A router that starts again, or a computer that wakes in another network, gives the peer a
    /// new address in the middle of a match. The tag shows that the sender knows the token of
    /// this session's handshake. That the update is newer than every one before shows that it is
    /// no copy of an earlier datagram. A player who comes back sends no updates and shows the proof of
    /// the match instead. Anything else is a stranger's and changes nothing.
    pub fn receive_from_elsewhere(&mut self, datagram: &[u8]) -> bool {
        if self.admit_return(datagram) || self.follow_return(datagram) {
            return true;
        }
        let is_peer = match &mut self.stage {
            Stage::Returning(back) => {
                let is_news = back.is_news(datagram, self.token);
                is_news && self.receive_record(datagram)
            }
            Stage::Linked(link) => {
                let message = Message::decode(datagram, self.token);
                let newest = link.newest;
                let is_peer =
                    matches!(message, Ok(Message::Update(update)) if update.sequence > newest);
                if is_peer {
                    self.receive_update(datagram);
                }
                is_peer
            }
            Stage::Ended { farewell, .. } => farewell
                .as_mut()
                .is_some_and(|farewell| farewell.receive(datagram) == Reception::New),
            Stage::Open => false,
        };
        if !is_peer {
            self.dropped = self.dropped.saturating_add(1);
        }
        is_peer
    }

    /// The answer to a datagram that [`Self::receive_from_elsewhere`] knows nothing about: a guest
    /// who asks for a match while this host has one, running or over, hears that it is
    /// [`Phase::Busy`]. The answer is shorter than any question. If the guest has the name of the
    /// one in the match, that is a [`GoneHint`]; nothing else changes here. A player of this match
    /// who shows that they want back into it ([`Self::coming_back`]) is answered on either side, one
    /// who shows that they give it up ends it ([`EndReason::PeerGaveUp`]), and
    /// so is a guest who waits for this host to come back.
    ///
    /// The accepted guest gets the offer wherever it asks from, until it has answered one. `sender`
    /// is the machine that the datagram came from.
    #[must_use]
    pub fn answer_elsewhere(&mut self, sender: IpAddr, datagram: &[u8]) -> Option<Vec<u8>> {
        self.offer_elsewhere(sender, datagram)
            .or_else(|| self.answer_other(datagram))
    }

    /// Host whose offer nobody has answered yet: the answer to its guest's hello from another address
    /// than the one the offer goes to.
    ///
    /// The hello that the yes was given to may have come from a port that the guest's router has
    /// closed since, or have been a copy that somebody else sent. The offer then never reaches the
    /// guest, which so has no update to show where it is. As at the door, the offer is only for an
    /// address that has its pass.
    fn offer_elsewhere(&self, sender: IpAddr, datagram: &[u8]) -> Option<Vec<u8>> {
        let Stage::Linked(link) = &self.stage else {
            return None;
        };
        if link.answered {
            return None;
        }
        let Ok(Message::Hello { token, pass, .. }) = Message::decode(datagram, OPEN_KEY) else {
            return None;
        };
        if token != link.peer_token {
            return None;
        }
        let own_pass = pass_of(self.token, sender);
        let answer = if pass == own_pass {
            Message::Offer {
                token: self.token,
                setup: link.setup.clone(),
            }
        } else {
            Message::Pass(own_pass)
        };
        Some(answer.encode(token))
    }

    /// [`Self::answer_elsewhere`] for all but the guest that waits for the offer.
    fn answer_other(&mut self, datagram: &[u8]) -> Option<Vec<u8>> {
        if let Some(answer) = self.answer_return(datagram) {
            return Some(answer);
        }
        if let Stage::Returning(back) = &self.stage {
            if let Some(answer) = back.answer_waiting(datagram, self.token) {
                return Some(answer);
            }
        }
        if !matches!(self.role, Role::Host(..)) || matches!(self.stage, Stage::Open) {
            return None;
        }
        let Ok(Message::Hello { token, name, .. }) = Message::decode(datagram, OPEN_KEY) else {
            return None;
        };
        if let Stage::Linked(link) = &mut self.stage {
            if token == link.peer_token {
                // The guest of this match, at a new address. It has the offer, and its updates show
                // where it is.
                return None;
            }
            if name == link.setup.guest.name {
                link.suspicion.note(GoneHint::AsksAgain);
            }
        }
        Some(Message::Busy.encode(token))
    }

    /// Takes one datagram from the network that came from the peer, or from anyone while there is
    /// no peer. `sender` is the machine it came from. [`Self::receive_from_elsewhere`] takes the
    /// others. Returns whether it was understood: anything else is counted as [`Self::dropped`].
    pub fn receive(&mut self, sender: IpAddr, datagram: &[u8]) -> bool {
        let understood = match (&mut self.stage, &self.role) {
            (Stage::Ended { farewell, .. }, _) => farewell.as_mut().is_some_and(|farewell| {
                farewell.receive(datagram) != Reception::Foreign
                    || farewell.receive_foreign(datagram)
            }),
            (Stage::Returning(_), _) => {
                self.receive_record(datagram) || self.answer_other_return(datagram)
            }
            (Stage::Open, Role::Host(..)) => self.receive_hello(sender, datagram),
            (Stage::Open, Role::Guest(..)) => self.receive_answer(datagram),
            _ => self.receive_update(datagram),
        };
        if !understood {
            self.dropped = self.dropped.saturating_add(1);
        }
        understood
    }

    /// Host without a guest: a hello, which is answered with the way its question stands, or a
    /// withdrawal.
    fn receive_hello(&mut self, sender: IpAddr, datagram: &[u8]) -> bool {
        let Role::Host(host, door) = &mut self.role else {
            return false;
        };
        let Some(version) = version_of(datagram) else {
            return false;
        };
        let reply = if version == PROTOCOL_VERSION {
            let (token, pass, again, identity, name, loadout) =
                match Message::decode(datagram, OPEN_KEY) {
                    Ok(Message::Hello {
                        token,
                        pass,
                        again,
                        identity,
                        name,
                        loadout,
                    }) => (token, pass, again, identity, name, loadout),
                    Ok(Message::Withdraw { token, unplayable }) => {
                        return door.withdraw(sender, token, unplayable);
                    }
                    _ => return false,
                };
            let own_pass = pass_of(self.token, sender);
            let is_expected = again
                .is_some_and(|proof| self.last_match.is_some_and(|key| key.proof(token) == proof));
            // First of all, so that a forged address gets the shortest answer whatever is asked.
            let answer = if pass != own_pass {
                Message::Pass(own_pass)
            } else if let Some(refusal) = misfit(host, &identity, &loadout) {
                door.last_guest = Some(LastGuest::TurnedAway(refusal.clone()));
                Message::Refuse(refusal)
            } else {
                let answer = if is_expected {
                    Answer::Yes
                } else {
                    door.hear(sender, token, &name, &loadout)
                };
                match answer {
                    Answer::None => Message::Asked(setup_with(host, name, loadout)),
                    Answer::No => Message::Refuse(Refusal::Declined),
                    Answer::Yes => {
                        let setup = setup_with(host, name, loadout);
                        self.connect(Link::new(self.token, token, setup, true));
                        return true;
                    }
                }
            };
            answer.encode(token)
        } else if datagram.len() <= version_notice().len() {
            // The notice of another host, whose address somebody has forged. The two would answer each
            // other's for ever.
            return false;
        } else {
            // The bare notice tells the guest; the host's own player reads it here.
            let refusal = Refusal::Build(host.identity.build.clone());
            door.last_guest = Some(LastGuest::TurnedAway(refusal));
            version_notice()
        };
        if self.outbox.len() < MAX_REPLIES {
            self.outbox.push_back(reply);
        }
        true
    }

    /// Guest without an offer: the host's answer.
    fn receive_answer(&mut self, datagram: &[u8]) -> bool {
        let Role::Guest(guest, asking) = &mut self.role else {
            return false;
        };
        // Its notice has no tag, so it counts only until the host has shown that it speaks this one,
        // and only as it is: anything longer is a damaged answer.
        let is_notice = datagram.len() == version_notice().len();
        let other = version_of(datagram).filter(|&it| is_notice && it != PROTOCOL_VERSION);
        if let Some(version) = other.filter(|_| !asking.is_heard()) {
            self.end(EndReason::Version(version), None);
            return true;
        }
        let is_ours = |setup: &MatchSetup| {
            setup.guest.name == guest.name && setup.guest.loadout == guest.loadout
        };
        match Message::decode(datagram, self.token) {
            Ok(Message::Refuse(refusal)) => self.end(EndReason::Refused(refusal), None),
            Ok(Message::Pass(pass)) => {
                // The first is used at once. A host that gave others would not set the pace.
                self.due |= asking.pass == 0;
                asking.pass = pass;
            }
            Ok(Message::Asked(setup)) if is_ours(&setup) => {
                asking.busy = false;
                if asking.setup.as_deref() != Some(&setup) {
                    asking.setup = Some(Box::new(setup));
                }
                self.silence.end();
            }
            Ok(Message::Busy) => {
                asking.busy = true;
                self.silence.end();
            }
            Ok(Message::Offer { token, setup }) => {
                let ours = is_ours(&setup);
                self.connect(Link::new(self.token, token, setup, false));
                if !ours {
                    let reason = EndReason::Violation(Violation::Offer);
                    self.end(reason, Some(Goodbye::Violation));
                }
            }
            _ => return false,
        }
        true
    }

    fn connect(&mut self, link: Link) {
        self.stage = Stage::Linked(Box::new(link));
        self.outbox.clear();
        self.due = true;
        self.silence.end();
    }

    /// Either side with a peer: its updates, and repeats of the handshake.
    fn receive_update(&mut self, datagram: &[u8]) -> bool {
        let update = match Message::decode(datagram, self.token) {
            Ok(Message::Update(update)) => update,
            // The host repeats an offer until it is answered, and the offer may overtake what the
            // host answered to earlier hellos.
            Ok(Message::Offer { .. } | Message::Asked(_)) => return true,
            // Or the answer to a hello of an interrupted match, which its host would not give.
            Ok(Message::Pass(_) | Message::Busy) => {
                if let Stage::Linked(link) = &mut self.stage {
                    link.suspicion.note(GoneHint::Forgotten);
                }
                return true;
            }
            Ok(Message::Coming(coming)) => return self.receive_coming(coming),
            Ok(_) => return false,
            Err(_) => return self.receive_late_question(datagram),
        };
        self.second.1 += 1;
        if self.second.1 > DATAGRAMS_PER_SECOND {
            return false;
        }
        let Stage::Linked(link) = &mut self.stage else {
            return false;
        };
        let silence = self.silence.end();
        link.suspicion = Suspicion::default();
        link.answered = true;
        // Whoever was on the way back plays again.
        link.asked_at = None;
        let is_back =
            link.shipment.take().is_some() || (silence >= COUNTED_SILENCE && link.play.tick() > 0);
        // After a match that was played to its end nobody waits for the next tick.
        if is_back && link.place.is_none() {
            link.play.count_down();
        }
        match link.take(&update) {
            Ok(()) => {}
            Err(Fault::Desync(desync)) => self.end_on_desync(Err(desync)),
            Err(Fault::Violation(violation)) => {
                let reason = EndReason::Violation(violation);
                self.end(reason, Some(Goodbye::Violation));
            }
        }
        match (update.goodbye, &mut self.stage) {
            (Some(goodbye @ (Goodbye::Left | Goodbye::Decided(_))), Stage::Linked(link))
                if link.play.has_begun() =>
            {
                link.note_left(match goodbye {
                    Goodbye::Decided(outcome) => Some(outcome.from_peer()),
                    _ => None,
                });
            }
            // Nothing is decided before the first tick.
            (Some(Goodbye::Decided(_)), _) => {
                self.end(EndReason::PeerLeft, Some(Goodbye::Heard));
            }
            // Whoever has run ticks has the match, and it did start.
            (Some(Goodbye::Unplayable), Stage::Linked(link)) if link.play.tick() > 0 => {
                link.note_left(None);
            }
            (Some(Goodbye::NotLoaded), Stage::Linked(link)) if link.play.tick() > 0 => {
                self.end(EndReason::TimedOut, Some(Goodbye::Heard));
            }
            (Some(goodbye), _) => {
                if let Some(reason) = reason_of(goodbye) {
                    self.end(reason, Some(Goodbye::Heard));
                }
            }
            (None, _) => {}
        }
        true
    }

    /// What the guest said before the offer reached it: a repeat of its hello, or that it has gone.
    /// Another program at its address that asks for a match is answered as from elsewhere. A player
    /// of this match who comes back may do so from the address they had.
    fn receive_late_question(&mut self, datagram: &[u8]) -> bool {
        if self.admit_return(datagram) || self.hear_return_again(datagram) {
            return true;
        }
        let Stage::Linked(link) = &self.stage else {
            return false;
        };
        match Message::decode(datagram, OPEN_KEY) {
            Ok(Message::Hello { token, .. }) if token == link.peer_token => true,
            Ok(Message::Hello { .. } | Message::Return { .. }) => {
                let answer = self.answer_other(datagram);
                let is_answered = answer.is_some();
                self.outbox
                    .extend(answer.filter(|_| self.outbox.len() < MAX_REPLIES));
                is_answered
            }
            Ok(Message::GiveUp { .. }) => {
                let is_over = self.answer_return(datagram).is_some();
                if let Stage::Ended {
                    farewell: Some(farewell),
                    ..
                } = &mut self.stage
                {
                    farewell.receive_foreign(datagram);
                }
                is_over
            }
            Ok(Message::Withdraw { token, unplayable })
                if token == link.peer_token && !link.answered =>
            {
                let reason = if unplayable {
                    EndReason::PeerUnplayable
                } else {
                    EndReason::PeerLeft
                };
                self.end(reason, None);
                true
            }
            _ => false,
        }
    }
}

/// The hello of `guest`, whose session has `token` and was given `pass`, or 0. `again` shows that
/// it comes from the last match, or waits in this one.
fn hello(token: u64, pass: u64, again: Option<u64>, guest: &GuestConfig) -> Vec<u8> {
    let hello = Message::Hello {
        token,
        pass,
        again,
        identity: guest.identity.clone(),
        name: guest.name.clone(),
        loadout: guest.loadout.clone(),
    };
    hello.encode(OPEN_KEY)
}

/// Why `host` cannot play with a guest that brings `identity` and `loadout`, if it cannot.
fn misfit(host: &HostConfig, identity: &Identity, loadout: &Slug) -> Option<Refusal> {
    if identity.build != host.identity.build {
        Some(Refusal::Build(host.identity.build.clone()))
    } else if identity.rules != host.identity.rules {
        Some(Refusal::Rules)
    } else if !host.guest_loadouts.contains(loadout) {
        Some(Refusal::Loadout)
    } else {
        None
    }
}

/// The match of `host` with the guest `name`, who plays `loadout`.
fn setup_with(host: &HostConfig, name: Label, loadout: Slug) -> MatchSetup {
    MatchSetup {
        map: host.map.clone(),
        map_digest: host.map_digest,
        seed: host.seed,
        host: host.seat.clone(),
        guest: Seat {
            slot: host.guest_slot,
            name,
            loadout,
        },
    }
}

/// Time between two repeats to a peer that has been silent for `silence`, if it is `usual` to one that
/// answers.
///
/// The peer's computer may stand still, and then what this side says waits in a socket that nobody
/// reads. Linux keeps 222 short datagrams there, and one that is full drops the goodbye that may follow.
fn repeat_to_silent(usual: Duration, silence: Duration) -> Duration {
    usual.max((silence / QUIET_SHARE).min(QUIET_REPEAT))
}

/// Why a match that is not on its first tick yet is given up, and what the peer is told, once the
/// peer has been silent for `silence` or the arrangement of `link` has taken too long.
fn arrangement_ending(link: &Link, silence: Duration) -> Option<(EndReason, Goodbye)> {
    let silence_limit = if link.answered {
        LOADING_SILENCE
    } else {
        ASKING_SILENCE
    };
    if silence >= silence_limit {
        Some((EndReason::TimedOut, Goodbye::TimedOut))
    } else {
        (link.arranging >= LOADING_LIMIT).then_some((EndReason::NotLoaded, Goodbye::NotLoaded))
    }
}

/// What the peer's goodbye means on this side. [`Goodbye::Heard`] answers a goodbye, so it ends
/// nothing.
const fn reason_of(goodbye: Goodbye) -> Option<EndReason> {
    Some(match goodbye {
        Goodbye::Left => EndReason::PeerLeft,
        Goodbye::Decided(outcome) => EndReason::NoMatch(Some(outcome.from_peer())),
        Goodbye::GaveUp => EndReason::PeerGaveUp,
        Goodbye::Unplayable => EndReason::PeerUnplayable,
        Goodbye::NotLoaded => EndReason::NotLoaded,
        Goodbye::Desync(theirs) => EndReason::Desync(Desync {
            tick: theirs.tick,
            ours: theirs.theirs,
            theirs: theirs.ours,
        }),
        Goodbye::Violation => EndReason::Rejected,
        Goodbye::TimedOut => EndReason::TimedOut,
        Goodbye::Heard => return None,
    })
}
