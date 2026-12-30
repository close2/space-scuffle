//! A match against a player on another machine (plan `2026-12-22-lockstep-multiplayer` §6).
//!
//! # Responsibility
//! [`NetMatch`] owns the [`Lockstep`] session and the [`Carrier`] of its datagrams, moves both on
//! once a frame, and answers what the rest of the client may ask of them. It holds no world: the
//! battle does, and [`advance_battle_ticks`] runs its ticks.
//!
//! # How it fits
//! ```text
//! insert NetMatch::new(session, carrier)          the match is not agreed yet
//! question() -> answer()                          a host's player says who may play
//! phase() == Loading(setup)  -> build and commit the battle of `setup`, then start(&battle),
//!                               or decline() when it cannot be built
//! phase() == Replaying(_)    -> the same start(&battle) for a player whose game was closed; the
//!                               battle then runs the recorded ticks again, and the match goes on
//! phase() == Playing(_)      -> the battle's ticks and commands come from the session
//! phase() == Ended(reason)   -> show it, remove the resource
//! ```
//! Every frame, in [`BattleSet::AdvanceTicks`]: [`receive_net_match`], [`advance_battle_ticks`],
//! [`send_net_match`]. Orders are given as in any battle, through the battle's
//! [`BattleCommandQueue`]; the driver passes them on.
//!
//! # Invariants
//! - The match goes on whatever the window shows: neither a hidden battle tab nor the loading
//!   screen, `LabState::battle_paused` or `LabState::simulation_speed` holds it up, since the
//!   other player would wait. It pauses through [`NetMatch::set_paused`] only.
//! - From [`Phase::Loading`] until [`NetMatch::start`] every battle stands still, so the one
//!   committed for the match is still at its first tick when it starts.
//! - It drives only the battle it was started with. When that battle is replaced, released or
//!   fails, this side leaves.
//! - A session that is dropped while it runs says goodbye first, except in a crash: the other player
//!   then waits for this one to come back. One the player leaves goes on
//!   saying it until it is heard, in [`farewells`].
//!
//! [`advance_battle_ticks`]: crate::battle_pipeline::driver::advance_battle_ticks
//! [`BattleCommandQueue`]: crate::battle_pipeline::commands::BattleCommandQueue
//! [`BattleSet::AdvanceTicks`]: crate::battle_pipeline::BattleSet::AdvanceTicks

mod carrier;
pub mod farewells;
pub mod hidden_window;
mod interruption;
pub mod look_up;
pub mod trial;

use std::io;
use std::net::SocketAddr;
use std::time::{Duration, SystemTime};

use bevy::prelude::*;
use lockstep::{
    CallError, EndReason, GoneHint, LastGuest, Lockstep, MatchKey, MatchSetup, Outcome, Phase,
    Question, RejoinError, ReturnStage, Seat, Step, SubmitError, Turn, UdpLink, Wait, Whereabouts,
    TICK_PERIOD,
};
use sim_types::{PlayerCommand, PlayerSlot, Tick, TickBundle};

use crate::battle_pipeline::commands::SessionGeneration;
use crate::battle_pipeline::session::BattleSession;

pub use carrier::Carrier;
use farewells::Farewells;
use interruption::Clocks;
use interruption::Interruptions;
use interruption::LineState;
pub use interruption::{Interruption, INTERRUPTION_TOLD};

/// Goodbyes sent at once by [`NetMatch::hang_up`], so that one lost datagram does not leave the
/// other player waiting.
const PARTING_GOODBYES: u32 = 5;

/// Why a battle was not started as this match.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NetMatchError {
    /// No battle is committed.
    #[error("there is no battle to play the match in")]
    NoBattle,
    /// The committed battle has run already, so it is not the agreed starting world.
    #[error("the battle has already run {0} ticks")]
    AlreadyRun(u32),
    /// The session offers no match to begin.
    #[error(transparent)]
    Session(#[from] CallError),
}

/// One tick as both sides ran it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RanTick {
    /// Everything given to the world: both players' commands without the recipients that were
    /// lost on the way, then those of computer opponents.
    pub bundle: TickBundle,
    /// The world's checksum after the tick.
    pub checksum: u64,
}

/// What the two sides agreed on, kept after the end.
#[derive(Debug, Clone)]
struct Agreed {
    setup: MatchSetup,
    local: PlayerSlot,
}

/// One side of a match over a network. See the [module docs](self).
#[derive(Resource)]
pub struct NetMatch {
    session: Lockstep,
    /// Gone once [`Self::into_farewell`] has taken it.
    carrier: Option<Box<dyn Carrier>>,
    carrier_error: Option<io::Error>,
    agreed: Option<Agreed>,
    /// The battle this match is played in, once started.
    battle: Option<SessionGeneration>,
    /// Why the last frame ran no further tick; `None` when it only reached its limit.
    wait: Option<Wait>,
    ran: Vec<RanTick>,
    interruptions: Interruptions,
    /// Why this side could not take its place in the match again.
    rejoin_error: Option<RejoinError>,
}

impl NetMatch {
    /// Takes over `session`, whose datagrams `carrier` moves.
    #[must_use]
    pub fn new(session: Lockstep, carrier: impl Carrier) -> Self {
        let mut net = Self {
            session,
            carrier: Some(Box::new(carrier)),
            carrier_error: None,
            agreed: None,
            battle: None,
            wait: None,
            ran: Vec::new(),
            interruptions: Interruptions::default(),
            rejoin_error: None,
        };
        net.note_agreement();
        net
    }

    /// Where the session stands. After [`Phase::Ended`] it stays there.
    #[must_use]
    pub fn phase(&self) -> Phase<'_> {
        self.session.phase()
    }

    /// Why the session is over, if it is. After a failure of the carrier this is
    /// [`EndReason::Left`], and [`Self::carrier_error`] says more.
    #[must_use]
    pub fn end_reason(&self) -> Option<&EndReason> {
        match self.session.phase() {
            Phase::Ended(reason) => Some(reason),
            _ => None,
        }
    }

    /// The failure of the socket that ended the match, if one did.
    #[must_use]
    pub const fn carrier_error(&self) -> Option<&io::Error> {
        self.carrier_error.as_ref()
    }

    /// Host: what became of the last guest that got no match.
    #[must_use]
    pub const fn last_guest(&self) -> Option<&LastGuest> {
        self.session.last_guest()
    }

    /// Host: who wants to play and waits for this player's answer.
    #[must_use]
    pub fn question(&self) -> Option<Question<'_>> {
        self.session.question()
    }

    /// Host: answers the question of this `id`. See [`Lockstep::answer`].
    pub fn answer(&mut self, id: u64, yes: bool) {
        self.session.answer(id, yes);
    }

    /// The agreed match, from [`Phase::Loading`] on and after the end too.
    #[must_use]
    pub fn setup(&self) -> Option<&MatchSetup> {
        self.agreed.as_ref().map(|agreed| &agreed.setup)
    }

    /// The slot this machine's player controls, as long as [`Self::setup`] is there.
    #[must_use]
    pub fn local_slot(&self) -> Option<PlayerSlot> {
        self.agreed.as_ref().map(|agreed| agreed.local)
    }

    /// The local player's seat, as long as [`Self::setup`] is there.
    #[must_use]
    pub fn local_seat(&self) -> Option<&Seat> {
        self.seat(true)
    }

    /// The other player's seat, as long as [`Self::setup`] is there.
    #[must_use]
    pub fn peer_seat(&self) -> Option<&Seat> {
        self.seat(false)
    }

    fn seat(&self, local: bool) -> Option<&Seat> {
        let Agreed { setup, local: slot } = self.agreed.as_ref()?;
        Some(if (setup.host.slot == *slot) == local {
            &setup.host
        } else {
            &setup.guest
        })
    }

    /// Why no further tick ran in the last frame: [`Wait::Paused`] says who paused,
    /// [`Wait::Loading`] that the other side still builds its world, [`Wait::Resuming`] how soon an
    /// interrupted match goes on. `None` before
    /// [`Self::start`].
    #[must_use]
    pub const fn wait(&self) -> Option<Wait> {
        self.wait
    }

    /// How long the match has stood because the other player's turn is late, if it does.
    #[must_use]
    pub const fn peer_late(&self) -> Option<Duration> {
        match self.wait {
            Some(Wait::Peer(late)) => Some(late),
            _ => None,
        }
    }

    /// How long an interrupted match still waits for the other player, or `None` while it is not
    /// interrupted. See [`Lockstep::outage_left`].
    #[must_use]
    pub fn outage_left(&self) -> Option<Duration> {
        self.session.outage_left()
    }

    /// Whether the other player is not heard, so that they may be anywhere. See
    /// [`Lockstep::is_peer_lost`].
    pub(crate) fn is_peer_lost(&self) -> bool {
        self.session.is_peer_lost()
    }

    /// Whether the match has begun here: its first tick has run, in this game or in the one that was closed.
    #[must_use]
    pub fn has_ticked(&self) -> bool {
        self.session.tick().is_some_and(|next| next.0 > 0)
    }

    /// What speaks for the other player's game having been closed, in which case an interrupted
    /// match goes on only if they come back into it. See [`Lockstep::gone_hint`].
    #[must_use]
    pub fn gone_hint(&self) -> Option<GoneHint> {
        self.session.gone_hint()
    }

    /// How far a player whose game was closed is on the way back into the match, this one or the
    /// other. See [`Lockstep::coming_back_stage`].
    #[must_use]
    pub fn coming_back_stage(&self) -> Option<ReturnStage> {
        self.session.coming_back_stage()
    }

    /// Whether this side looks for the other player of the match its game was closed in, who has not
    /// answered yet.
    #[must_use]
    pub fn is_looking(&self) -> bool {
        self.is_returning() && self.coming_back_stage() == Some(ReturnStage::Asks)
    }

    /// Ends that search and tells the other player nothing. See [`Lockstep::stop_looking`].
    pub(crate) fn stop_looking(&mut self) {
        self.session.stop_looking();
    }

    /// Whether this side is on the way back into the match its game was closed in.
    #[must_use]
    pub fn is_returning(&self) -> bool {
        matches!(self.session.phase(), Phase::Returning | Phase::Replaying(_))
    }

    /// Why this side could not take its place in the match again, though it had the record.
    #[must_use]
    pub const fn rejoin_error(&self) -> Option<RejoinError> {
        self.rejoin_error
    }

    /// The latest interruption that is over, as long as the match runs.
    #[must_use]
    pub const fn interruption(&self) -> Option<Interruption> {
        self.interruptions.latest()
    }

    /// Ticks between giving an order and its effect, for orders given now.
    #[must_use]
    pub fn input_delay(&self) -> Option<u32> {
        self.session.input_delay()
    }

    /// How long the way to the other player and back takes. See [`Lockstep::round_trip`].
    #[must_use]
    pub fn round_trip(&self) -> Option<Duration> {
        self.session.round_trip()
    }

    /// Time since a tick was due that has not run yet.
    pub(crate) fn behind(&self) -> Duration {
        self.session.unused_time().unwrap_or_default()
    }

    /// Time the local player may still pause the match.
    #[must_use]
    pub fn pause_left(&self) -> Option<Duration> {
        self.session.pause_left()
    }

    /// Time the other player may still pause the match, by this side's clock.
    #[must_use]
    pub fn peer_pause_left(&self) -> Option<Duration> {
        self.session.peer_pause_left()
    }

    /// What is left of the countdown after an interruption, under a pause too. A pause counts only
    /// from its end on.
    #[must_use]
    pub fn countdown_left(&self) -> Option<Duration> {
        self.session.countdown_left()
    }

    /// Pauses the match for both players, or ends the local player's pause.
    ///
    /// # Errors
    /// [`CallError::CannotPause`] outside a match, or when the allowance is spent.
    pub fn set_paused(&mut self, paused: bool) -> Result<(), CallError> {
        self.session.set_paused(paused)
    }

    /// The ticks run in the latest frame, in order.
    #[must_use]
    pub fn ran(&self) -> &[RanTick] {
        &self.ran
    }

    /// Begins the match in the battle just committed, which must be the starting world of
    /// [`Self::setup`]. The first tick runs when the other side has begun too. A loading screen
    /// does not hold the match up, so call this on the frame that uncovers the battle.
    ///
    /// In [`Phase::Replaying`] the recorded ticks run from the next frame on, and nothing need be
    /// uncovered before they are done.
    ///
    /// # Errors
    /// No battle, one that has already run, or a session that is in neither phase.
    /// Nothing has changed then.
    pub fn start(&mut self, battle: &BattleSession) -> Result<(), NetMatchError> {
        let world = battle.world().ok_or(NetMatchError::NoBattle)?;
        let generation = battle
            .commands
            .generation()
            .ok_or(NetMatchError::NoBattle)?;
        if world.current_tick != 0 {
            return Err(NetMatchError::AlreadyRun(world.current_tick));
        }
        if !self.is_replaying() {
            self.session.begin(world.last_checksum())?;
        }
        self.battle = Some(generation);
        Ok(())
    }

    /// Whether the ticks of the battle `generation` come from this match. This stays so after the
    /// end, when the battle stands still.
    #[must_use]
    pub fn drives(&self, generation: Option<SessionGeneration>) -> bool {
        self.battle.is_some() && self.battle == generation
    }

    /// Whether a battle was started as this match.
    pub(crate) const fn is_started(&self) -> bool {
        self.battle.is_some()
    }

    /// Whether the match is agreed and its battle not started, so that no battle may run.
    pub(crate) fn awaits_start(&self) -> bool {
        self.battle.is_none()
            && matches!(
                self.session.phase(),
                Phase::Loading(_) | Phase::Replaying(_)
            )
    }

    /// Ends the match for the local player, who gives it away unless it is interrupted. Does
    /// nothing once it has ended.
    pub fn leave(&mut self) {
        self.session.leave();
    }

    /// Ends the match, or a guest's question for it, because it cannot be built here.
    pub fn decline(&mut self) {
        self.session.decline();
    }

    /// The key of the agreed match ([`Lockstep::match_key`]).
    #[must_use]
    pub fn match_key(&self) -> Option<MatchKey> {
        self.session.match_key()
    }

    /// Tells the other player of the decided match of `key`, this one or an earlier one on the same
    /// socket, where this side's player is.
    pub(crate) fn tell_whereabouts(&mut self, key: MatchKey, place: Whereabouts) {
        if self.session.match_key() == Some(key) {
            self.session.set_whereabouts(place);
        }
        if let Some(socket) = self.socket() {
            socket.tell_whereabouts(key, place);
        }
    }

    /// Notes how the match has ended, for the other player if they come back after their game was closed
    /// ([`Lockstep::set_outcome`]).
    pub(crate) fn set_outcome(&mut self, outcome: Outcome) {
        self.session.set_outcome(outcome);
    }

    /// Where the other player of the decided match of `key` is, if this socket hears of them.
    pub(crate) fn peer_whereabouts(&mut self, key: MatchKey) -> Option<Whereabouts> {
        if self.session.match_key() == Some(key) {
            return self.session.peer_whereabouts();
        }
        self.socket()?.peer_whereabouts(key)
    }

    /// Where the other player was last heard, if the carrier has a socket and there is a peer.
    pub(crate) fn peer_address(&mut self) -> Option<SocketAddr> {
        self.socket()?.peer_address()
    }

    /// The local end of what goes to the other player ([`UdpLink::address_towards_peer`]).
    pub(crate) fn address_towards_peer(&mut self) -> Option<SocketAddr> {
        self.socket()?.address_towards_peer()
    }

    /// Whether the other player is in this home network.
    pub(crate) fn is_peer_near(&mut self) -> bool {
        self.socket().is_some_and(|socket| socket.is_peer_near())
    }

    /// Asks for the lost other player at `places` too ([`UdpLink::look_at`]).
    pub(crate) fn look_at(&mut self, places: &[SocketAddr]) {
        if let Some(socket) = self.socket() {
            socket.look_at(places);
        }
    }

    fn socket(&mut self) -> Option<&mut UdpLink> {
        self.carrier.as_mut()?.socket()
    }

    /// Leaves because the program closes, and says goodbye several times at once, since no frames
    /// are left to do it in. Dropping the match does this.
    pub fn hang_up(&mut self) {
        self.session.close();
        self.say_goodbye();
        let Some(socket) = self.socket() else {
            return;
        };
        socket.tell_closed();
        for _ in 0..PARTING_GOODBYES {
            // Nothing is left to be done about a socket that fails now.
            if socket.linger(TICK_PERIOD).is_err() {
                return;
            }
        }
    }

    fn say_goodbye(&mut self) {
        for _ in 0..PARTING_GOODBYES {
            if self.carrier_error.is_some() {
                return;
            }
            self.send();
            self.session.advance(TICK_PERIOD);
        }
    }

    /// Leaves, and gives the socket on if the peer may not have heard of it.
    fn into_farewell(mut self) -> Option<UdpLink> {
        self.session.leave();
        self.say_goodbye();
        let carrier = self.carrier.take()?;
        if self.carrier_error.is_some() {
            return None;
        }
        carrier.part(self.session.take_farewell())
    }

    /// Takes in what arrived and lets `elapsed` real time pass. `age` is how long ago the clock
    /// that measured it was read.
    pub(crate) fn receive(&mut self, elapsed: Duration, age: Duration) {
        self.ran.clear();
        if let (None, Some(carrier)) = (&self.carrier_error, &mut self.carrier) {
            let result = carrier.receive(&mut self.session, elapsed);
            self.check_carrier(result);
        }
        self.note_agreement();
        let state = if self.session.outage_left().is_none() {
            LineState::Up
        } else {
            match self.session.coming_back_stage() {
                Some(ReturnStage::Receives | ReturnStage::Replays { .. }) => LineState::Returning,
                Some(ReturnStage::Asks) | None => LineState::Interrupted,
            }
        };
        let clocks = Clocks {
            calendar: SystemTime::now(),
            age,
            elapsed,
        };
        self.interruptions.follow(
            self.session.newest_heard(),
            state,
            clocks,
            self.session.resumes_in().is_some(),
        );
    }

    /// Sends what is due.
    pub(crate) fn send(&mut self) {
        if let (None, Some(carrier)) = (&self.carrier_error, &mut self.carrier) {
            let result = carrier.send(&mut self.session);
            self.check_carrier(result);
        }
    }

    fn check_carrier(&mut self, result: io::Result<()>) {
        if let Err(error) = result {
            error!("The connection of the match failed: {error}");
            self.carrier_error = Some(error);
            self.session.leave();
        }
    }

    /// Keeps the setup as soon as there is one: the session forgets it when it ends.
    fn note_agreement(&mut self) {
        if self.agreed.is_some() {
            return;
        }
        let (Phase::Loading(setup) | Phase::Replaying(setup) | Phase::Playing(setup)) =
            self.session.phase()
        else {
            return;
        };
        self.agreed = self.session.local_slot().map(|local| Agreed {
            setup: setup.clone(),
            local,
        });
    }

    /// Passes on a command that was checked when it was given.
    pub(crate) fn submit(&mut self, command: PlayerCommand) -> Result<(), SubmitError> {
        self.session.submit(command)
    }

    /// The next tick's commands, or `None` when no tick runs now, for the reason in
    /// [`Self::wait`].
    pub(crate) fn next_turn(&mut self) -> Option<Turn> {
        match self.session.next_tick() {
            Step::Run(turn) => {
                self.wait = None;
                Some(turn)
            }
            Step::Wait(wait) => {
                self.wait = Some(wait);
                None
            }
        }
    }

    /// Reports the tick of the last [`Self::next_turn`] run. The session may end here, if the two
    /// worlds differ.
    pub(crate) fn finish_tick(
        &mut self,
        bundle: &TickBundle,
        checksum: u64,
    ) -> Result<(), CallError> {
        self.note_ran(bundle, checksum);
        self.session.finish_tick(checksum)
    }

    /// Notes a tick that was run.
    pub(crate) fn note_ran(&mut self, bundle: &TickBundle, checksum: u64) {
        self.ran.push(RanTick {
            bundle: bundle.clone(),
            checksum,
        });
    }

    /// Whether the battle has recorded ticks to run again.
    pub(crate) fn is_replaying(&self) -> bool {
        matches!(self.session.phase(), Phase::Replaying(_))
    }

    /// The next recorded tick to run again, or `None` after the last.
    pub(crate) fn next_recorded(&mut self) -> Option<Turn> {
        self.session.next_recorded()
    }

    /// Takes this side's place in the match with the world rebuilt to `tick`, which has `checksum`.
    /// The match ends if that is not the other side's world, and if the record was not run to its end,
    /// which [`Self::rejoin_error`] says.
    pub(crate) fn rejoin(&mut self, tick: Tick, checksum: u64) {
        if let Err(error) = self.session.rejoin(tick, checksum) {
            error!("The match cannot be entered again: {error}");
            self.rejoin_error = Some(error);
            self.session.leave();
        }
    }

    /// How far, from 0 to 1, the time between the last tick and the next has passed, or `None`
    /// while the match stands still by intent: paused, not begun on both sides, counting down
    /// after an interruption, or over.
    pub(crate) fn tick_fraction(&self) -> Option<f32> {
        match self.wait {
            Some(
                Wait::Loading
                | Wait::Paused { .. }
                | Wait::Resuming(_)
                | Wait::NoMatch
                | Wait::Unfinished,
            ) => None,
            None | Some(Wait::NotDue | Wait::Peer(_)) => {
                let passed = self.session.unused_time()?;
                Some((passed.as_secs_f32() / TICK_PERIOD.as_secs_f32()).min(1.0))
            }
        }
    }
}

impl Drop for NetMatch {
    fn drop(&mut self) {
        // The ticket back into the match is left, so the other player had better wait.
        if !std::thread::panicking() {
            self.hang_up();
        }
    }
}

/// Takes in what the network brought, before the frame's ticks. Uses real time, which a slow
/// frame does not shorten, so that limits on the peer's silence hold.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn receive_net_match(time: Res<'_, Time<Real>>, net: Option<ResMut<'_, NetMatch>>) {
    if let Some(mut net) = net {
        let age = time
            .last_update()
            .map_or(Duration::ZERO, |read| read.elapsed());
        net.receive(time.delta(), age);
    }
}

/// Ends the match when the program closes, by whatever way, so that the other player hears of it.
/// Dropping [`NetMatch`] would do so too, but no platform promises that an application that has
/// closed its window is ever dropped.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn hang_up_at_exit(
    exits: EventReader<'_, '_, AppExit>,
    net: Option<ResMut<'_, NetMatch>>,
    mut farewells: ResMut<'_, Farewells>,
) {
    if exits.is_empty() {
        return;
    }
    if let Some(mut net) = net {
        net.hang_up();
    }
    farewells.hang_up();
}

/// Sends what the frame's ticks and orders made due.
pub fn send_net_match(net: Option<ResMut<'_, NetMatch>>) {
    if let Some(mut net) = net {
        net.send();
    }
}
