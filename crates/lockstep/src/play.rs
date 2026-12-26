//! The turns of one match: sealing, running, pausing, waiting and comparing.
//!
//! # Responsibility
//! [`Play`] is the lockstep itself. A *turn* is one player's commands for one tick, and tick `n`
//! runs only when both players' turns `n` are here. At the start of tick `n` this side *seals* its
//! turns up to `n + delay`: everything the player ordered since goes into the first of them, and
//! nothing can be added to a sealed turn.
//!
//! # How it fits
//! `session` owns one `Play` from the offer to the end, feeds it the peer's updates and sends what
//! it leaves in its outgoing stream. The caller builds the starting world, runs each [`Turn`] and
//! reports the checksum after it.
//!
//! # Invariants
//! - Both sides run equal bundles for equal ticks. The commands of a turn stay in the order
//!   given; of the two turns the lower slot's goes first on even ticks and the other's on odd
//!   ones, so neither player always wins a race for the same spot.
//! - Checksums are compared in tick order, so the first difference reported is the first there is.
//! - What the peer sends is bounded by what an honest peer could have sent by now.

use crate::order::{check_command, CommandError};
use crate::pace::{Pace, MAX_DELAY, PARTS};
use crate::stream::{Incoming, Outgoing, Record, MAX_ENTITIES_PER_TURN};
use crate::wire::WireError;
use sim_types::{
    EntityId, PlayerCommand, PlayerId, PlayerSlot, Tick, TickBundle, TICKS_PER_SECOND,
};
use std::collections::VecDeque;
use std::ops::Range;
use std::time::Duration;

/// Time from one tick to the next: 40 ms.
pub const TICK_PERIOD: Duration = Duration::from_millis(1_000 / TICKS_PER_SECOND as u64);

/// Most commands in one turn.
pub const MAX_COMMANDS_PER_TURN: usize = 32;

/// Turns over which [`MAX_COMMANDS_PER_WINDOW`] counts: one second.
pub const COMMAND_WINDOW: usize = 25;

/// Most commands in any [`COMMAND_WINDOW`] turns running. A burst beyond it is delayed, not lost.
pub const MAX_COMMANDS_PER_WINDOW: usize = 100;

/// Most commands waiting to be sealed.
const MAX_PENDING: usize = 1_000;

/// How long each player may pause the match, all pauses together.
pub const PAUSE_ALLOWANCE: Duration = Duration::from_secs(180);

/// Real time a slow frame may leave to catch up. More is given up, and the match falls behind.
const MAX_DEBT: Duration = Duration::from_millis(250);

/// The first tick after which the two worlds differed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Desync {
    /// The differing world's tick; 0 is the starting world.
    pub tick: Tick,
    /// This side's checksum.
    pub ours: u64,
    /// The other side's checksum.
    pub theirs: u64,
}

/// What an honest peer never does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Violation {
    /// Its stream cannot be read.
    #[error("malformed turns: {0}")]
    Stream(WireError),
    /// It confirmed bytes that were never sent.
    #[error("it confirmed what was never sent")]
    Confirmation,
    /// It sent turns or checksums of ticks it cannot have reached.
    #[error("it ran ahead of the match")]
    Ahead,
    /// It gave more commands than a turn sequence may hold.
    #[error("it sent too many commands")]
    Flood,
    /// Its offer is not for this guest.
    #[error("its offer names another player")]
    Offer,
}

/// Why a local command was not taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SubmitError {
    /// No match is running.
    #[error("no match is running")]
    NotPlaying,
    /// The command is another player's.
    #[error("{0} is not the local player")]
    NotLocal(PlayerId),
    /// Too many commands are waiting.
    #[error("too many commands are waiting")]
    Full,
    /// The command cannot be sent.
    #[error(transparent)]
    Command(#[from] CommandError),
}

/// Why no tick runs now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wait {
    /// The next tick's time has not come.
    NotDue,
    /// One of the starting worlds is not built yet.
    Loading,
    /// The other player's commands are late, by this much so far.
    Peer(Duration),
    /// A player has paused the match.
    Paused {
        /// Whether this side did.
        by_us: bool,
        /// Whether the other side did.
        by_peer: bool,
    },
    /// The last turn handed out was not reported finished.
    Unfinished,
    /// The session has no match, yet or any more.
    NoMatch,
}

/// What to do about the next tick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Run it with these commands, then report the world's checksum.
    Run(Turn),
    /// Leave the world as it is.
    Wait(Wait),
}

/// The input of one tick, equal on both sides.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Turn {
    /// The commands of both players, for `SimWorld::step_into`.
    pub bundle: TickBundle,
    /// Which of them the local player gave, in the order given. Commands are never dropped on the
    /// way, so these answer the submissions one by one.
    pub local: Range<usize>,
}

impl Turn {
    /// Removes the recipients for which `keep` does not hold of the command's player and the unit.
    ///
    /// Between an order and its tick a unit of the selection may die, and the simulation refuses
    /// a whole command for one missing recipient. Both sides must therefore call this with the
    /// same test on their equal worlds before the tick. A command left without recipients stays,
    /// so that the others keep their places, and the simulation refuses it.
    pub fn retain_recipients(&mut self, keep: impl Fn(PlayerId, EntityId) -> bool) {
        for command in &mut self.bundle.commands {
            let player = command.player_id;
            command.entities.retain(|&id| keep(player, id));
        }
    }
}

/// What ends a match from within.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fault {
    Violation(Violation),
    Desync(Desync),
}

impl From<Violation> for Fault {
    fn from(violation: Violation) -> Self {
        Self::Violation(violation)
    }
}

/// The limit on commands over successive turns. Both sides count alike: a sender delays what does
/// not fit, and a receiver treats an excess as a violation.
#[derive(Debug, Default)]
struct Budget {
    /// Commands in each of the last turns, at most a window less one.
    recent: VecDeque<usize>,
}

impl Budget {
    /// Commands the next turn may hold.
    fn room(&self) -> usize {
        let spent: usize = self.recent.iter().sum();
        MAX_COMMANDS_PER_WINDOW
            .saturating_sub(spent)
            .min(MAX_COMMANDS_PER_TURN)
    }

    fn spend(&mut self, commands: usize) {
        self.recent.push_back(commands);
        if self.recent.len() == COMMAND_WINDOW {
            self.recent.pop_front();
        }
    }
}

/// One side's pause.
#[derive(Debug)]
struct Pause {
    on: bool,
    left: Duration,
}

impl Default for Pause {
    fn default() -> Self {
        Self {
            on: false,
            left: PAUSE_ALLOWANCE,
        }
    }
}

impl Pause {
    /// Whether the pause holds. One whose allowance is spent does not, whatever its side says.
    const fn holds(&self) -> bool {
        self.on && !self.left.is_zero()
    }

    const fn pass(&mut self, elapsed: Duration) {
        if self.on {
            self.left = self.left.saturating_sub(elapsed);
        }
    }
}

/// See the [module docs](self).
#[derive(Debug)]
pub(crate) struct Play {
    own: PlayerSlot,
    peer: PlayerSlot,
    pub(crate) outgoing: Outgoing,
    incoming: Incoming,
    /// Whether this side's starting world is built.
    begun: bool,
    /// The next tick to run, which is also the world's current tick.
    tick: u32,
    /// Whether the last turn handed out awaits its checksum.
    unfinished: bool,
    pending: VecDeque<PlayerCommand>,
    /// Sealed turns of this side from `tick` on.
    own_turns: VecDeque<Vec<PlayerCommand>>,
    /// Received turns of the peer from `tick` on.
    peer_turns: VecDeque<Vec<PlayerCommand>>,
    own_budget: Budget,
    peer_budget: Budget,
    /// Tick of the first checksum not yet compared, at the front of the two queues.
    compared: u32,
    own_checksums: VecDeque<u64>,
    peer_checksums: VecDeque<u64>,
    pace: Pace,
    /// The peer's longest recent way, as it reported it.
    peer_way: Option<i8>,
    /// The peer's tick when it sealed the first of the turns that arrived since time last passed.
    arrived: Option<u32>,
    /// Time that has passed and no tick has used.
    debt: Duration,
    /// Time since the last beat of `pace`.
    beat: Duration,
    /// How long the next tick has waited for the peer's turn.
    waited: Duration,
    own_pause: Pause,
    peer_pause: Pause,
}

impl Play {
    pub(crate) fn new(own: PlayerSlot, peer: PlayerSlot) -> Self {
        Self {
            own,
            peer,
            outgoing: Outgoing::default(),
            incoming: Incoming::new(peer.id()),
            begun: false,
            tick: 0,
            unfinished: false,
            pending: VecDeque::new(),
            own_turns: VecDeque::new(),
            peer_turns: VecDeque::new(),
            own_budget: Budget::default(),
            peer_budget: Budget::default(),
            compared: 0,
            own_checksums: VecDeque::new(),
            peer_checksums: VecDeque::new(),
            pace: Pace::default(),
            peer_way: None,
            arrived: None,
            debt: Duration::ZERO,
            beat: Duration::ZERO,
            waited: Duration::ZERO,
            own_pause: Pause::default(),
            peer_pause: Pause::default(),
        }
    }

    pub(crate) const fn has_begun(&self) -> bool {
        self.begun
    }

    pub(crate) const fn is_unfinished(&self) -> bool {
        self.unfinished
    }

    pub(crate) const fn tick(&self) -> u32 {
        self.tick
    }

    pub(crate) const fn own(&self) -> PlayerSlot {
        self.own
    }

    pub(crate) const fn debt(&self) -> Duration {
        self.debt
    }

    pub(crate) const fn delay(&self) -> u32 {
        self.pace.delay()
    }

    pub(crate) const fn waited(&self) -> Duration {
        self.waited
    }

    /// Position in the peer's stream to confirm.
    pub(crate) const fn received(&self) -> u64 {
        self.incoming.received()
    }

    /// Longest recent way of a turn to report.
    pub(crate) fn way(&self) -> Option<i8> {
        self.pace.way()
    }

    /// Whether this side's pause holds.
    pub(crate) const fn is_paused_here(&self) -> bool {
        self.own_pause.holds()
    }

    /// Time this side may still pause.
    pub(crate) const fn pause_left(&self) -> Duration {
        self.own_pause.left
    }

    /// Time the other side may still pause, by this side's clock.
    pub(crate) const fn peer_pause_left(&self) -> Duration {
        self.peer_pause.left
    }

    pub(crate) const fn set_paused(&mut self, paused: bool) {
        self.own_pause.on = paused;
    }

    /// Takes the state in the peer's newest update.
    pub(crate) const fn observe(&mut self, paused: bool, way: Option<i8>) {
        self.peer_pause.on = paused;
        self.peer_way = way;
    }

    /// Queues a command of the local player for the next turn to be sealed.
    pub(crate) fn submit(&mut self, command: PlayerCommand) -> Result<(), SubmitError> {
        if command.player_id != self.own.id() {
            return Err(SubmitError::NotLocal(command.player_id));
        }
        check_command(&command)?;
        if self.pending.len() >= MAX_PENDING {
            return Err(SubmitError::Full);
        }
        self.pending.push_back(command);
        Ok(())
    }

    /// Starts this side with the checksum of its starting world.
    pub(crate) fn begin(&mut self, checksum: u64) -> Result<(), Desync> {
        self.begun = true;
        self.report(checksum)
    }

    /// Reports the checksum after the turn handed out last.
    pub(crate) fn finish(&mut self, checksum: u64) -> Result<(), Desync> {
        self.unfinished = false;
        self.report(checksum)
    }

    fn report(&mut self, checksum: u64) -> Result<(), Desync> {
        self.outgoing.push_checksum(checksum);
        self.own_checksums.push_back(checksum);
        self.compare()
    }

    /// Compares every tick both sides have reported.
    fn compare(&mut self) -> Result<(), Desync> {
        while let (Some(&ours), Some(&theirs)) =
            (self.own_checksums.front(), self.peer_checksums.front())
        {
            if ours != theirs {
                return Err(Desync {
                    tick: Tick(self.compared),
                    ours,
                    theirs,
                });
            }
            self.own_checksums.pop_front();
            self.peer_checksums.pop_front();
            self.compared += 1;
        }
        Ok(())
    }

    /// Takes a piece of the peer's stream.
    pub(crate) fn accept(&mut self, offset: u64, chunk: &[u8]) -> Result<(), Fault> {
        self.incoming.accept(offset, chunk);
        while let Some(record) = self.incoming.next_record().map_err(Violation::Stream)? {
            // The peer runs tick `n` only with our turn `n`, so it has run no more than we sealed.
            let reach = self.own_turns.len();
            match record {
                Record::Turn(commands) => {
                    if self.peer_turns.len() > reach + MAX_DELAY as usize {
                        return Err(Violation::Ahead.into());
                    }
                    if commands.len() > self.peer_budget.room() {
                        return Err(Violation::Flood.into());
                    }
                    self.peer_budget.spend(commands.len());
                    self.peer_turns.push_back(commands);
                    // Before its tick `n` the peer has reported the checksums of ticks 0 to `n`.
                    let reported = self.compared as usize + self.peer_checksums.len();
                    let sealed_at = u32::try_from(reported.saturating_sub(1)).unwrap_or(u32::MAX);
                    self.arrived.get_or_insert(sealed_at);
                }
                Record::Checksum(checksum) => {
                    let known = self.compared as usize + self.peer_checksums.len();
                    if known > self.tick as usize + reach {
                        return Err(Violation::Ahead.into());
                    }
                    self.peer_checksums.push_back(checksum);
                    self.compare().map_err(Fault::Desync)?;
                }
            }
        }
        Ok(())
    }

    /// Lets time pass.
    pub(crate) fn advance(&mut self, elapsed: Duration) {
        let paused = self.own_pause.holds() || self.peer_pause.holds();
        self.own_pause.pass(elapsed);
        self.peer_pause.pass(elapsed);
        let arrived = self.arrived.take();
        if paused || !self.begun {
            self.debt = Duration::ZERO;
            self.waited = Duration::ZERO;
            self.pace.forget();
            return;
        }
        let elapsed = self.pace.stretch(elapsed);
        // Waiting for the other side to load says nothing about the network.
        if let (Some(sealed_at), 1..) = (arrived, self.tick) {
            // The tick before the next one was due when `debt` was last zero.
            let ticks = i64::from(self.tick) - 1 - i64::from(sealed_at);
            let since = self.waited + self.debt + elapsed;
            let part = (TICK_PERIOD / PARTS).as_nanos();
            let parts = i64::try_from(since.as_nanos().div_ceil(part)).unwrap_or(i64::MAX / 2);
            let way = ticks * i64::from(PARTS) + parts;
            self.pace.arrive(i32::try_from(way).unwrap_or(i32::MAX));
        }
        if self.peer_turns.is_empty() && self.debt >= TICK_PERIOD {
            self.waited += elapsed;
            self.debt = TICK_PERIOD;
        } else {
            self.waited = Duration::ZERO;
            self.debt = (self.debt + elapsed).min(MAX_DEBT);
        }
        if self.tick == 0 {
            return;
        }
        self.beat += elapsed;
        while self.beat >= TICK_PERIOD {
            self.beat -= TICK_PERIOD;
            self.pace.beat(self.peer_way, TICK_PERIOD);
        }
    }

    /// The next tick's input, or why it does not run now.
    pub(crate) fn next(&mut self) -> Step {
        if self.unfinished {
            return Step::Wait(Wait::Unfinished);
        }
        if !self.begun {
            return Step::Wait(Wait::Loading);
        }
        let (by_us, by_peer) = (self.own_pause.holds(), self.peer_pause.holds());
        if by_us || by_peer {
            return Step::Wait(Wait::Paused { by_us, by_peer });
        }
        if self.debt < TICK_PERIOD {
            return Step::Wait(Wait::NotDue);
        }
        self.seal();
        let Some(theirs) = self.peer_turns.pop_front() else {
            return Step::Wait(match self.tick {
                0 => Wait::Loading,
                _ => Wait::Peer(self.waited),
            });
        };
        let ours = self.own_turns.pop_front().unwrap_or_default();
        self.debt -= TICK_PERIOD;
        self.waited = Duration::ZERO;
        let turn = self.merge(ours, theirs);
        self.tick += 1;
        self.unfinished = true;
        Step::Run(turn)
    }

    /// Seals this side's turns up to the delay after the next tick.
    fn seal(&mut self) {
        while self.own_turns.len() <= self.pace.delay() as usize {
            let mut turn = Vec::new();
            let mut entities = 0;
            let room = self.own_budget.room();
            while let Some(command) = self.pending.front() {
                entities += command.entities.len();
                if turn.len() == room || entities > MAX_ENTITIES_PER_TURN {
                    break;
                }
                turn.extend(self.pending.pop_front());
            }
            self.own_budget.spend(turn.len());
            self.outgoing.push_turn(&turn);
            self.own_turns.push_back(turn);
        }
    }

    /// Both sides' commands for the next tick, in the order both sides use.
    fn merge(&self, ours: Vec<PlayerCommand>, theirs: Vec<PlayerCommand>) -> Turn {
        let lower_first = self.tick.is_multiple_of(2);
        let ours_first = (self.own < self.peer) == lower_first;
        let count = ours.len();
        let start = if ours_first { 0 } else { theirs.len() };
        let (mut commands, second) = if ours_first {
            (ours, theirs)
        } else {
            (theirs, ours)
        };
        commands.extend(second);
        Turn {
            bundle: TickBundle {
                tick: Tick(self.tick),
                commands,
                state_checksum: None,
            },
            local: start..start + count,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_types::UnitOrder;

    const PEER: PlayerSlot = PlayerSlot::ALL[4];

    fn play() -> Play {
        let mut play = Play::new(PlayerSlot::ALL[1], PEER);
        assert_eq!(play.begin(7), Ok(()));
        play
    }

    fn stop(player: PlayerSlot, unit: u32) -> PlayerCommand {
        PlayerCommand {
            player_id: player.id(),
            entities: vec![EntityId(unit)],
            order: UnitOrder::Stop,
            queue: false,
        }
    }

    /// Hands `play` everything a peer has written into `stream`.
    fn deliver(play: &mut Play, stream: &Outgoing) -> Result<(), Fault> {
        for (offset, chunk) in stream.chunks() {
            play.accept(offset, chunk)?;
        }
        Ok(())
    }

    /// Runs the next tick, whose time has come, as far as it can.
    fn step(play: &mut Play) -> Step {
        play.advance(TICK_PERIOD);
        play.next()
    }

    #[test]
    fn the_player_who_goes_first_alternates_and_local_commands_are_marked() -> Result<(), String> {
        let mut play = play();
        assert_eq!(play.submit(stop(PlayerSlot::ALL[1], 10)), Ok(()));
        let mut stream = Outgoing::default();
        stream.push_checksum(7);
        for _ in 0..2 {
            stream.push_turn(&[stop(PEER, 20), stop(PEER, 21)]);
        }
        assert_eq!(deliver(&mut play, &stream), Ok(()));
        let mut orders = Vec::new();
        for checksum in 0..2 {
            let turn = match step(&mut play) {
                Step::Run(turn) => turn,
                Step::Wait(wait) => return Err(format!("both turns are here, but {wait:?}")),
            };
            let units = turn.bundle.commands.iter().map(|c| c.entities[0].0);
            orders.push((units.collect::<Vec<_>>(), turn.local));
            assert_eq!(play.finish(checksum), Ok(()));
        }
        // The command was given before the first tick was sealed, so it is in turn 0.
        assert_eq!(orders, [(vec![10, 20, 21], 0..1), (vec![20, 21], 2..2)]);
        Ok(())
    }

    #[test]
    fn a_tick_waits_for_the_peer_and_for_the_last_one_to_finish() {
        let mut play = play();
        assert_eq!(play.next(), Step::Wait(Wait::NotDue));
        assert_eq!(step(&mut play), Step::Wait(Wait::Loading));
        let mut stream = Outgoing::default();
        stream.push_turn(&[]);
        assert_eq!(deliver(&mut play, &stream), Ok(()));
        assert!(matches!(play.next(), Step::Run(_)));
        assert_eq!(play.next(), Step::Wait(Wait::Unfinished));
        assert_eq!(play.finish(1), Ok(()));
        assert_eq!(step(&mut play), Step::Wait(Wait::Peer(Duration::ZERO)));
        assert_eq!(step(&mut play), Step::Wait(Wait::Peer(TICK_PERIOD)));
    }

    #[test]
    fn the_first_differing_tick_is_named_whoever_is_ahead() {
        let expected = Desync {
            tick: Tick(1),
            ours: 1,
            theirs: 2,
        };
        // The peer's checksums arrive after ours.
        let mut stream = Outgoing::default();
        stream.push_turn(&[]);
        stream.push_turn(&[]);
        let mut ahead = play();
        assert_eq!(deliver(&mut ahead, &stream), Ok(()));
        for checksum in [1, 1] {
            assert!(matches!(step(&mut ahead), Step::Run(_)));
            assert_eq!(ahead.finish(checksum), Ok(()));
        }
        stream.push_checksum(7);
        stream.push_checksum(2);
        stream.push_checksum(3);
        let late = deliver(&mut ahead, &stream);
        assert_eq!(late, Err(Fault::Desync(expected)));

        // And before them.
        let mut stream = Outgoing::default();
        stream.push_checksum(7);
        stream.push_turn(&[]);
        let mut behind = play();
        behind.advance(TICK_PERIOD);
        assert_eq!(behind.next(), Step::Wait(Wait::Loading));
        stream.push_checksum(2);
        assert_eq!(deliver(&mut behind, &stream), Ok(()));
        assert!(matches!(behind.next(), Step::Run(_)));
        assert_eq!(behind.finish(1), Err(expected));
    }

    #[test]
    fn a_peer_cannot_run_ahead_of_what_it_was_sent() {
        // Nothing is sealed here, so an honest peer is at tick 0 with at most its delay sealed.
        let mut stream = Outgoing::default();
        for _ in 0..=MAX_DELAY {
            stream.push_turn(&[]);
        }
        assert_eq!(deliver(&mut play(), &stream), Ok(()));
        stream.push_turn(&[]);
        let ahead = Err(Fault::Violation(Violation::Ahead));
        assert_eq!(deliver(&mut play(), &stream), ahead);

        let mut stream = Outgoing::default();
        stream.push_checksum(7);
        assert_eq!(deliver(&mut play(), &stream), Ok(()));
        stream.push_checksum(8);
        assert_eq!(deliver(&mut play(), &stream), ahead);
    }

    #[test]
    fn a_peer_cannot_flood_the_simulation() {
        let full = vec![stop(PEER, 1); MAX_COMMANDS_PER_TURN];
        let mut stream = Outgoing::default();
        for _ in 0..3 {
            stream.push_turn(&full);
        }
        assert_eq!(deliver(&mut play(), &stream), Ok(()));
        stream.push_turn(&full);
        let flood = Err(Fault::Violation(Violation::Flood));
        assert_eq!(deliver(&mut play(), &stream), flood);
    }

    #[test]
    fn nonsense_in_the_stream_is_a_violation() {
        let fault = play().accept(0, &[1, 9]);
        let what = WireError::Unknown {
            what: "flag",
            tag: 9,
        };
        assert_eq!(fault, Err(Violation::Stream(what).into()));
    }
}
