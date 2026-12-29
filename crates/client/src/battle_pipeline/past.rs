//! Runs the past of a network match again on a thread of its own, for a player who comes back into it.
//!
//! # Responsibility
//! [`PastRun`] takes the committed world away from its [`BattleSession`], steps it through the
//! recorded turns by the code that runs every tick, and gives it back at the last of them.
//!
//! # How it fits
//! ```text
//! NetMatch::next_recorded --turns--> thread: run_turn, run_turn, ... --ran ticks--> NetMatch::note_ran
//!                                       \--> the session at the last tick --> PastRun::follow
//! ```
//! The window goes on drawing the starting world under the loading screen, so its buttons answer, the
//! network is served, and no frame costs the simulation any time.
//!
//! # Invariants
//! - While the world is away [`BattleSession::world`] is `None` and [`BattleSession::has_battle`] true.
//! - The turns come from the session of the match in their order, and it is asked for few more than are
//!   run, because the progress both players read is that of the turns handed out.
//! - A dropped [`PastRun`] ends its thread after the tick it is at.

use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Mutex, PoisonError};
use std::thread::JoinHandle;

use lockstep::Turn;
use sim_core::SimWorld;

use super::driver::PipelineError;
use super::session::BattleSession;
use crate::net_match::{NetMatch, RanTick};

/// Fewest turns the thread is given ahead of the ticks it has run.
const LEAST_AHEAD: usize = 16;

/// The session at the last tick run, and why it is not the last of the record, if it is not.
type Outcome = (Box<BattleSession>, Result<(), PipelineError>);

/// A match whose past is being run again.
pub(super) struct PastRun {
    /// Gone once every turn was handed out.
    turns: Option<Sender<Turn>>,
    /// Behind a lock only because a resource must be [`Sync`].
    ran: Mutex<Receiver<RanTick>>,
    thread: JoinHandle<Outcome>,
    /// Turns handed out and not yet known to have run.
    under_way: usize,
}

impl PastRun {
    /// Starts running `session`, which holds the starting `world` of a match, on a thread.
    ///
    /// # Errors
    /// The operating system refused the thread. The world is lost then.
    pub(super) fn start(session: &BattleSession, world: SimWorld) -> Result<Self, PipelineError> {
        let (turns, to_run) = channel();
        let (has_run, ran) = channel();
        let generation = session.commands.generation();
        let generation = generation.ok_or(super::commands::SubmissionError::NotReady)?;
        let metadata = session.metadata.clone();
        let mut world = world;
        let past = BattleSession::prepare(generation, &mut world, metadata)?;
        let thread = std::thread::Builder::new()
            .name("match past".into())
            .spawn(move || run(past, world, &to_run, &has_run))
            .map_err(PipelineError::PastThread)?;
        Ok(Self {
            turns: Some(turns),
            ran: Mutex::new(ran),
            thread,
            under_way: 0,
        })
    }

    /// Tells `net` which ticks have run since the last call, and hands out as many turns as the thread
    /// may need until the next one.
    pub(super) fn follow(&mut self, net: &mut NetMatch) {
        let ran = self.note_ran(net);
        self.under_way = self.under_way.saturating_sub(ran);
        // As much again as it ran in a whole frame, so that it never waits for a frame of that length.
        let ahead = (2 * ran).max(LEAST_AHEAD);
        while let Some(turns) = self.turns.as_ref().filter(|_| self.under_way < ahead) {
            let handed_out = net
                .next_recorded()
                .is_some_and(|turn| turns.send(turn).is_ok());
            if handed_out {
                self.under_way += 1;
            } else {
                self.turns = None;
            }
        }
    }

    /// Whether the thread has ended, which it does after the last turn or a failure.
    pub(super) fn is_finished(&self) -> bool {
        self.thread.is_finished()
    }

    /// The session as the thread has left it, after [`Self::is_finished`]; `net` is told of the rest of
    /// its ticks.
    ///
    /// # Errors
    /// [`PipelineError::PastStopped`] if the thread panicked.
    pub(super) fn finish(self, net: &mut NetMatch) -> Result<Outcome, PipelineError> {
        self.note_ran(net);
        self.thread.join().map_err(|_| PipelineError::PastStopped)
    }

    fn note_ran(&self, net: &mut NetMatch) -> usize {
        let ran = self.ran.lock().unwrap_or_else(PoisonError::into_inner);
        ran.try_iter()
            .map(|tick| net.note_ran(&tick.bundle, tick.checksum))
            .count()
    }
}

/// Runs the turns `to_run` until there are no more, or nobody wants to know of them. What happened in
/// them is news to nobody, so nothing of it is kept.
fn run(
    mut past: BattleSession,
    mut world: SimWorld,
    to_run: &Receiver<Turn>,
    has_run: &Sender<RanTick>,
) -> Outcome {
    let mut result = Ok(());
    for turn in to_run {
        result = past.run_past_turn(&mut world, turn);
        let tick = RanTick {
            bundle: past.input.clone(),
            checksum: world.last_checksum(),
        };
        if result.is_err() || has_run.send(tick).is_err() {
            break;
        }
    }
    (Box::new(past.with_world(world)), result)
}
