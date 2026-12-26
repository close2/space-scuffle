//! One side of a match, from the handshake to the goodbye.
//!
//! # Responsibility
//! [`Lockstep`]: who the peer is, what is sent when, and when the session ends and why. The match
//! itself is `play`'s, and what follows the end is `farewell`'s.
//!
//! # The course of a session
//! ```text
//! guest  Joining --Hello--> host Waiting        the host compares build, rules and faction
//!        Loading <--Offer-- Loading             or answers with a Refusal and stays Waiting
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
//!   goes on with the first datagrams that arrive again.
//! - The peer may move to another address. Only an update with this session's tag that is newer
//!   than every one before shows where it is ([`Lockstep::receive_from_elsewhere`]).

use crate::farewell::{Farewell, Reception};
use crate::identity::{Identity, Label, MatchSetup, RulesDigest, Seat, Slug};
use crate::link::Link;
use crate::message::{
    version_notice, version_of, Goodbye, Message, Refusal, OPEN_KEY, PROTOCOL_VERSION,
};
use crate::play::{Desync, Fault, Play, Step, SubmitError, Violation, Wait};
use sim_types::{PlayerCommand, PlayerSlot, Tick};
use std::collections::VecDeque;
use std::time::Duration;

/// How long a guest asks before it gives up.
pub const JOIN_LIMIT: Duration = Duration::from_secs(15);

/// How long a guest has to accept the offered match.
pub const OFFER_LIMIT: Duration = Duration::from_secs(120);

/// How long the two sides have to build their starting worlds once both players want the match.
pub const LOADING_LIMIT: Duration = Duration::from_secs(120);

/// How long a guest that has not accepted yet may be silent. Its program only shows the offer and
/// answers 25 times a second, so it is gone.
pub const OFFER_SILENCE: Duration = Duration::from_secs(10);

/// How long a side that builds its starting world may be silent: longer than a slow computer may
/// stand still over it.
pub const LOADING_SILENCE: Duration = Duration::from_secs(30);

/// How long a match that has begun waits for a peer that is silent, or that answers but sends no
/// turn. A router takes two to four minutes to start again and its line some more. Waiting long
/// costs nobody anything, since either player may leave at any time.
pub const OUTAGE_LIMIT: Duration = Duration::from_secs(600);

/// How long the peer must be silent, or its turn late, for the match to count as interrupted.
pub const OUTAGE_NOTICE: Duration = Duration::from_secs(3);

/// Time between two repeats when nothing new is to be said: one tick.
pub(crate) const REPEAT: Duration = Duration::from_millis(40);

/// Time between two repeats of a hello or an offer.
const HANDSHAKE_REPEAT: Duration = Duration::from_millis(200);

/// Longest time one call may let pass, so that a machine waking from sleep does not find every
/// limit exceeded before it has read what arrived.
pub(crate) const LONGEST_STEP: Duration = Duration::from_secs(1);

/// Datagrams of the peer read each second. An honest one sends about 25, or up to 100 when it
/// orders whole armies about.
const DATAGRAMS_PER_SECOND: u32 = 250;

/// Most refusals waiting to be sent.
const MAX_REPLIES: usize = 8;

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
    /// The other player left while the match was interrupted, so nobody won it.
    PeerGaveUp,
    /// The other side cannot build the offered match.
    PeerUnplayable,
    /// The guest did not accept the offered match within [`OFFER_LIMIT`].
    Unanswered,
    /// Both players wanted the match, but it did not start within [`LOADING_LIMIT`].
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
}

/// Where a session stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase<'a> {
    /// Host: nobody has joined yet.
    Waiting,
    /// Guest: the host has not answered yet.
    Joining,
    /// The match is agreed. The caller builds the starting world and calls [`Lockstep::begin`].
    Loading(&'a MatchSetup),
    /// The match runs.
    Playing(&'a MatchSetup),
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
    Host(HostConfig),
    Guest(GuestConfig),
}

#[derive(Debug)]
enum Stage {
    /// No peer yet: a host waits, a guest asks.
    Open,
    Linked(Box<Link>),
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
    stage: Stage,
    outbox: VecDeque<Vec<u8>>,
    /// Whether something is to be sent without waiting for the next repeat.
    due: bool,
    since_sent: Duration,
    /// Time since the peer was heard, or since a guest began to ask.
    silence: Duration,
    /// Position in the running second, and the datagrams read in it.
    second: (Duration, u32),
    dropped: u64,
    last_refusal: Option<Refusal>,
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
        Ok(Self::new(Role::Host(config), token))
    }

    /// A guest that asks to join. `token` must be random and new for every session.
    #[must_use]
    pub fn join(config: GuestConfig, token: u64) -> Self {
        Self::new(Role::Guest(config), token)
    }

    fn new(role: Role, token: u64) -> Self {
        Self {
            role,
            token,
            stage: Stage::Open,
            outbox: VecDeque::new(),
            due: true,
            since_sent: Duration::ZERO,
            silence: Duration::ZERO,
            second: (Duration::ZERO, 0),
            dropped: 0,
            last_refusal: None,
        }
    }

    /// Where the session stands.
    #[must_use]
    pub fn phase(&self) -> Phase<'_> {
        match (&self.stage, &self.role) {
            (Stage::Open, Role::Host(_)) => Phase::Waiting,
            (Stage::Open, Role::Guest(_)) => Phase::Joining,
            (Stage::Linked(link), _) if link.play.has_begun() => Phase::Playing(&link.setup),
            (Stage::Linked(link), _) => Phase::Loading(&link.setup),
            (Stage::Ended { reason, .. }, _) => Phase::Ended(reason),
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

    /// The next tick to run.
    #[must_use]
    pub fn tick(&self) -> Option<Tick> {
        self.play().map(|play| Tick(play.tick()))
    }

    /// The slot of the local player, once a match is agreed.
    #[must_use]
    pub fn local_slot(&self) -> Option<PlayerSlot> {
        self.play().map(Play::own)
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
    /// its turn late, for [`OUTAGE_NOTICE`].
    #[must_use]
    pub fn outage_left(&self) -> Option<Duration> {
        let play = self.play().filter(|play| play.tick() > 0)?;
        let outage = self.silence.max(play.waited());
        (outage >= OUTAGE_NOTICE).then(|| OUTAGE_LIMIT.saturating_sub(outage))
    }

    /// Datagrams dropped as damaged, foreign or too many.
    #[must_use]
    pub const fn dropped(&self) -> u64 {
        self.dropped
    }

    /// Why the host last turned a guest away.
    #[must_use]
    pub const fn last_refusal(&self) -> Option<&Refusal> {
        self.last_refusal.as_ref()
    }

    /// Whether the other player plays the agreed match: a guest once it has accepted, and a host
    /// from its offer on.
    #[must_use]
    pub fn peer_accepted(&self) -> bool {
        matches!(&self.stage, Stage::Linked(link) if link.consent.theirs)
    }

    /// Guest: says that the local player wants the offered match, before its world is built.
    /// Does nothing without an offer.
    pub fn accept(&mut self) {
        if let Stage::Linked(link) = &mut self.stage {
            link.accept();
            self.due = true;
        }
    }

    /// Reports the starting world built and its checksum, which lets the match start. It accepts
    /// the match, too.
    ///
    /// # Errors
    /// [`CallError::NothingToBegin`] unless the phase is [`Phase::Loading`].
    pub fn begin(&mut self, checksum: u64) -> Result<(), CallError> {
        if let Stage::Linked(link) = &mut self.stage {
            link.accept();
        }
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
    /// to its end ends here as well. The session ends when no turn of theirs is left.
    pub fn next_tick(&mut self) -> Step {
        let Stage::Linked(link) = &mut self.stage else {
            return Step::Wait(Wait::NoMatch);
        };
        let step = link.play.next();
        match step {
            // A turn was sealed with it; the peer needs it as soon as possible.
            Step::Run(_) => self.due = true,
            Step::Wait(Wait::NotDue | Wait::Unfinished) => {}
            Step::Wait(_) if link.peer_left => {
                self.end(EndReason::PeerLeft, Some(Goodbye::Heard));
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
    /// Leaving an interrupted match ([`Self::outage_left`]) gives nothing away: the peer is told
    /// so when the line is back.
    pub fn leave(&mut self) {
        let goodbye = match self.outage_left() {
            Some(_) => Goodbye::GaveUp,
            None => Goodbye::Left,
        };
        self.end(EndReason::Left, Some(goodbye));
    }

    /// Takes what the ended session still has to say to its peer, for whoever keeps the socket.
    /// `None` when the peer knows, when there is no peer, and while the session is not over. The
    /// session itself says nothing more.
    pub fn take_farewell(&mut self) -> Option<Farewell> {
        match &mut self.stage {
            Stage::Ended { farewell, .. } => farewell.take().filter(|farewell| !farewell.is_over()),
            Stage::Open | Stage::Linked(_) => None,
        }
    }

    /// Ends the session because the offered match cannot be built here.
    pub fn decline(&mut self) {
        self.end(EndReason::Unplayable, Some(Goodbye::Unplayable));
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
        let link = match std::mem::replace(&mut self.stage, Stage::Open) {
            Stage::Linked(link) => Some(link),
            Stage::Open | Stage::Ended { .. } => None,
        };
        self.stage = Stage::Ended {
            reason,
            farewell: link
                .zip(goodbye)
                .map(|(link, goodbye)| Farewell::new(self.token, link, goodbye)),
        };
        self.outbox.clear();
    }

    /// Lets `elapsed` real time pass since the last call.
    pub fn advance(&mut self, elapsed: Duration) {
        let elapsed = elapsed.min(LONGEST_STEP);
        self.since_sent += elapsed;
        self.second.0 += elapsed;
        if self.second.0 >= Duration::from_secs(1) {
            self.second = (Duration::ZERO, 0);
        }
        let repeat = match &self.stage {
            Stage::Open => HANDSHAKE_REPEAT,
            Stage::Linked(link) if !link.answered => HANDSHAKE_REPEAT,
            _ => REPEAT,
        };
        self.due |= self.since_sent >= repeat;
        self.silence += elapsed;
        let silence = self.silence;
        match &mut self.stage {
            Stage::Open => {
                if matches!(self.role, Role::Guest(_)) && silence >= JOIN_LIMIT {
                    self.end(EndReason::NoAnswer, None);
                }
            }
            Stage::Linked(link) => {
                link.play.advance(elapsed);
                let ending = if link.play.tick() == 0 {
                    link.arranging += elapsed;
                    arrangement_ending(link, silence)
                } else {
                    let outage = silence.max(link.play.waited());
                    (outage >= OUTAGE_LIMIT).then_some((EndReason::TimedOut, Goodbye::TimedOut))
                };
                if let Some((reason, goodbye)) = ending {
                    self.end(reason, Some(goodbye));
                }
            }
            Stage::Ended { farewell, .. } => {
                if let Some(farewell) = farewell {
                    farewell.advance(elapsed);
                }
            }
        }
    }

    /// The next datagram to send to the peer, or nothing until more time has passed. The caller
    /// sends it to whoever sent the last datagram given to [`Self::receive`] while the phase is
    /// [`Phase::Waiting`], and to the peer from then on.
    pub fn outgoing(&mut self) -> Option<Vec<u8>> {
        if let Stage::Ended { farewell, .. } = &mut self.stage {
            return farewell.as_mut()?.outgoing();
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
                if let Role::Guest(guest) = &self.role {
                    let hello = Message::Hello {
                        token: self.token,
                        identity: guest.identity.clone(),
                        name: guest.name.clone(),
                        loadout: guest.loadout.clone(),
                    };
                    self.outbox.push_back(hello.encode(OPEN_KEY));
                }
            }
            Stage::Linked(link) if !link.answered => {
                let offer = Message::Offer {
                    token: self.token,
                    setup: link.setup.clone(),
                };
                self.outbox.push_back(offer.encode(link.peer_token));
            }
            Stage::Linked(link) => link.write_updates(None, &mut self.outbox),
            Stage::Ended { .. } => {}
        }
    }

    /// Takes one datagram that came from another address than the peer's, and returns whether the
    /// peer sent it, so that the caller writes to that address from now on.
    ///
    /// A router that starts again, or a computer that wakes in another network, gives the peer a
    /// new address in the middle of a match. The tag shows that the sender knows the token of
    /// this session's handshake. That the update is newer than every one before shows that it is
    /// no copy of an earlier datagram. Anything else is a stranger's and changes nothing.
    pub fn receive_from_elsewhere(&mut self, datagram: &[u8]) -> bool {
        let is_peer = match &mut self.stage {
            Stage::Linked(link) => {
                let message = Message::decode(datagram, self.token);
                let newest = link.newest;
                let is_peer =
                    matches!(message, Ok(Message::Update(update)) if update.sequence > newest);
                if is_peer {
                    self.receive(datagram);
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

    /// Takes one datagram from the network that came from the peer's address, or from anyone
    /// while there is no peer. [`Self::receive_from_elsewhere`] takes the others.
    pub fn receive(&mut self, datagram: &[u8]) {
        let understood = match (&mut self.stage, &self.role) {
            (Stage::Ended { farewell, .. }, _) => farewell
                .as_mut()
                .is_some_and(|farewell| farewell.receive(datagram) != Reception::Foreign),
            (Stage::Open, Role::Host(_)) => self.receive_hello(datagram),
            (Stage::Open, Role::Guest(_)) => self.receive_answer(datagram),
            _ => self.receive_update(datagram),
        };
        if !understood {
            self.dropped = self.dropped.saturating_add(1);
        }
    }

    /// Host without a guest: a hello, which is answered with an offer or a refusal.
    fn receive_hello(&mut self, datagram: &[u8]) -> bool {
        let Role::Host(host) = &self.role else {
            return false;
        };
        let Some(version) = version_of(datagram) else {
            return false;
        };
        let reply = if version == PROTOCOL_VERSION {
            let Ok(Message::Hello {
                token,
                identity,
                name,
                loadout,
            }) = Message::decode(datagram, OPEN_KEY)
            else {
                return false;
            };
            let refusal = if identity.build != host.identity.build {
                Refusal::Build(host.identity.build.clone())
            } else if identity.rules != host.identity.rules {
                Refusal::Rules
            } else if !host.guest_loadouts.contains(&loadout) {
                Refusal::Loadout
            } else {
                let setup = MatchSetup {
                    map: host.map.clone(),
                    map_digest: host.map_digest,
                    seed: host.seed,
                    host: host.seat.clone(),
                    guest: Seat {
                        slot: host.guest_slot,
                        name,
                        loadout,
                    },
                };
                self.connect(Link::new(token, setup, true));
                return true;
            };
            self.last_refusal = Some(refusal.clone());
            Message::Refuse(refusal).encode(token)
        } else {
            // The bare notice tells the guest; the host's own player reads it here.
            self.last_refusal = Some(Refusal::Build(host.identity.build.clone()));
            version_notice()
        };
        if self.outbox.len() < MAX_REPLIES {
            self.outbox.push_back(reply);
        }
        true
    }

    /// Guest without an offer: the host's answer.
    fn receive_answer(&mut self, datagram: &[u8]) -> bool {
        let Role::Guest(guest) = &self.role else {
            return false;
        };
        if let Some(version) = version_of(datagram).filter(|&theirs| theirs != PROTOCOL_VERSION) {
            self.end(EndReason::Version(version), None);
            return true;
        }
        match Message::decode(datagram, self.token) {
            Ok(Message::Refuse(refusal)) => self.end(EndReason::Refused(refusal), None),
            Ok(Message::Offer { token, setup }) => {
                let ours = setup.guest.name == guest.name && setup.guest.loadout == guest.loadout;
                self.connect(Link::new(token, setup, false));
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
        self.silence = Duration::ZERO;
    }

    /// Either side with a peer: its updates, and repeats of the handshake.
    fn receive_update(&mut self, datagram: &[u8]) -> bool {
        let update = match Message::decode(datagram, self.token) {
            Ok(Message::Update(update)) => update,
            // The host repeats an offer until it is answered.
            Ok(Message::Offer { .. }) => return true,
            Ok(Message::Hello { .. } | Message::Refuse(_)) => return false,
            // The guest repeats a hello until it is answered.
            Err(_) => return self.is_repeated_hello(datagram),
        };
        self.second.1 += 1;
        if self.second.1 > DATAGRAMS_PER_SECOND {
            return false;
        }
        let Stage::Linked(link) = &mut self.stage else {
            return false;
        };
        self.silence = Duration::ZERO;
        link.answered = true;
        match link.take(&update) {
            Ok(()) => {}
            Err(Fault::Desync(desync)) => self.end_on_desync(Err(desync)),
            Err(Fault::Violation(violation)) => {
                let reason = EndReason::Violation(violation);
                self.end(reason, Some(Goodbye::Violation));
            }
        }
        match (update.goodbye, &mut self.stage) {
            (Some(Goodbye::Left), Stage::Linked(link)) if link.play.has_begun() => {
                link.peer_left = true;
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

    fn is_repeated_hello(&self, datagram: &[u8]) -> bool {
        let Ok(Message::Hello { token, .. }) = Message::decode(datagram, OPEN_KEY) else {
            return false;
        };
        matches!(&self.stage, Stage::Linked(link) if link.peer_token == token)
    }
}

/// Why a match that is not on its first tick yet is given up, and what the peer is told, once the
/// peer has been silent for `silence` or the arrangement of `link` has taken too long.
fn arrangement_ending(link: &Link, silence: Duration) -> Option<(EndReason, Goodbye)> {
    let silence_limit = if link.consent.theirs {
        LOADING_SILENCE
    } else {
        OFFER_SILENCE
    };
    if silence >= silence_limit {
        Some((EndReason::TimedOut, Goodbye::TimedOut))
    } else if !(link.consent.ours && link.consent.theirs) {
        (link.arranging >= OFFER_LIMIT).then_some((EndReason::Unanswered, Goodbye::Unanswered))
    } else {
        (link.arranging >= LOADING_LIMIT).then_some((EndReason::NotLoaded, Goodbye::NotLoaded))
    }
}

/// What the peer's goodbye means on this side. [`Goodbye::Heard`] answers a goodbye, so it ends
/// nothing.
const fn reason_of(goodbye: Goodbye) -> Option<EndReason> {
    Some(match goodbye {
        Goodbye::Left => EndReason::PeerLeft,
        Goodbye::GaveUp => EndReason::PeerGaveUp,
        Goodbye::Unplayable => EndReason::PeerUnplayable,
        Goodbye::Unanswered => EndReason::Unanswered,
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
