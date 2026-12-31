//! Sole live-client tick execution and immediate command-outcome handoff. Every
//! executed tick publishes its snapshot and drains outcomes before another tick
//! may clear them; presentation failure never erases already completed evidence.
//!
//! The ticks and commands come from the client's own clock and queue, or in a network match from
//! its session ([`NetMatch`]); how a tick runs is the same. That holds for the ticks of a match that
//! a player whose game was closed runs again too, on a thread of their own ([`PastRun`]): only what
//! they would show and tell is dropped.

use std::fmt::Write;
use std::time::Duration;

use bevy::prelude::*;
use lockstep::Turn;
use sim_core::{
    economy::{GameCommandOutcome, GameCommandReceipt},
    movement::{MovementOutcome, RouteOutcomeKind},
    production::ProductionOutcome,
    SimWorld,
};
use sim_types::Tick;

use super::clock::{BattleClockError, BattleClockPolicy};
use super::commands::{
    retain_present_recipients, SessionGeneration, SubmissionError, SubmissionSequence,
};
use super::fog::BattleFog;
use super::past::PastRun;
use super::session::BattleSession;
use super::timeline::TimelineError;
use crate::net_match::NetMatch;

/// Original authoritative admission result with local request correlation.
#[derive(Debug, Clone)]
pub enum AdmissionOutcome {
    /// One actual Produce transaction result.
    Production(ProductionOutcome),
    /// One actual Move/AttackMove transaction result.
    Movement(MovementOutcome),
    /// Economy, construction, cancellation, transport and refused commands.
    Game(GameCommandOutcome),
}

impl AdmissionOutcome {
    fn identity(&self) -> (Tick, usize, sim_types::PlayerId) {
        match self {
            Self::Production(value) => (value.tick, value.command_index, value.player),
            Self::Movement(value) => (value.tick, value.command_index, value.player),
            Self::Game(value) => (value.tick, value.command_index, value.player),
        }
    }

    /// The player who issued the command this outcome answers.
    #[must_use]
    pub fn player(&self) -> sim_types::PlayerId {
        self.identity().2
    }
}

/// Authoritative outcome tied to the exact local submission and committed world.
#[derive(Debug, Clone)]
pub struct CommandNotice {
    /// Successful scene generation, never inferred from current selection.
    pub generation: SessionGeneration,
    /// Local command identity aligned with the actual input-vector index.
    pub sequence: SubmissionSequence,
    /// Unmodified simulation receipt/rejection evidence.
    pub outcome: AdmissionOutcome,
}

/// Fatal pipeline failures; ordinary command rejections remain separate evidence.
#[derive(Debug, thiserror::Error)]
pub enum PipelineError {
    /// Render ownership does not resolve to the loaded authored palette.
    #[error(transparent)]
    Presentation(#[from] crate::player_presentation::PresentationError),
    /// Invalid scheduling input or exhausted diagnostic duration.
    #[error(transparent)]
    Clock(#[from] BattleClockError),
    /// Invalid publication lifecycle or exhausted tick identity.
    #[error(transparent)]
    Timeline(#[from] TimelineError),
    /// Fatal intent/session preparation failure.
    #[error(transparent)]
    Submission(#[from] SubmissionError),
    /// Loaded candidate metadata failed validation before commit.
    #[error("battle metadata invariant: {0}")]
    Metadata(&'static str),
    /// World and retained output must identify the same pre-step boundary.
    #[error("battle world tick {world} differs from published tick {snapshot}")]
    Boundary {
        /// Current authoritative world tick.
        world: u32,
        /// Latest published authoritative snapshot tick.
        snapshot: u32,
    },
    /// A network match handed out the turn of another tick than the world's next.
    #[error("the match is at tick {turn}, but the battle world at tick {world}")]
    Turn {
        /// Current authoritative world tick.
        world: u32,
        /// Tick of the turn.
        turn: u32,
    },
    /// A turn holds more local commands than were sent.
    #[error("the turn of tick {tick} answers more orders than the {sent} under way")]
    Unsent {
        /// Tick of the turn.
        tick: u32,
        /// Commands that were under way.
        sent: usize,
    },
    /// The network session refused a report that belongs to its own turn.
    #[error("network session: {0}")]
    Network(#[from] lockstep::CallError),
    /// The operating system refused the thread that runs the past of a match again.
    #[error("no thread could be started to run the match again: {0}")]
    PastThread(#[source] std::io::Error),
    /// That thread ended without a result.
    #[error("running the match again stopped before its end")]
    PastStopped,
    /// Outcome identity did not refer to the actual executed command.
    #[error("battle outcome does not match its executed command at tick {tick}, index {index}")]
    Outcome {
        /// Actual outcome tick.
        tick: u32,
        /// Actual command index.
        index: usize,
    },
    /// Persistent evidence counters may not wrap.
    #[error("battle command outcome counter exhausted")]
    OutcomeCount,
    /// An actual simulation phase reported a fatal invariant.
    #[error("simulation failed: {0}")]
    Simulation(String),
    /// The completed snapshot cannot be represented by its exact media.
    #[error(transparent)]
    Media(#[from] crate::media::ClientMediaError),
}

impl BattleSession {
    /// Executes bounded eligible ticks and publishes a pose even on no-tick frames.
    /// `validate_media` inspects actual initial and per-tick output before rendering.
    /// # Errors
    /// Stops on typed failure while retaining every already executed tick's evidence.
    pub fn advance(
        &mut self,
        world: &mut SimWorld,
        elapsed: Duration,
        active: bool,
        paused: bool,
        speed: u32,
        mut validate_media: impl FnMut(
            &sim_types::RenderSnapshot,
        ) -> Result<(), crate::media::ClientMediaError>,
    ) -> Result<(), PipelineError> {
        self.begin_frame(&mut validate_media)?;
        if !active || paused || speed == 0 {
            self.suspend();
            self.frames.present(1.0)?;
            return Ok(());
        }
        let scheduled = self.clock.observe(elapsed, speed)?;
        for _ in 0..scheduled.ticks {
            self.check_boundary(world)?;
            // Identity preflight precedes dequeue so exhaustion preserves pending intent.
            self.frames.preflight_next_tick()?;
            self.commands.prepare_tick(
                world,
                &mut self.input,
                &mut self.sequences,
                &mut self.rejected,
            )?;
            self.first_local = 0;
            self.clock.consume_tick()?;
            self.run_tick(world, &mut validate_media)?;
        }
        self.frames.present(self.clock.fraction())?;
        Ok(())
    }

    /// Runs the ticks of the network match `net` that are due, at most as many as in any battle's
    /// frame, and publishes a pose even when there is none. `net` keeps the rest of the time, up
    /// to its own limit, so a client that fell behind catches up over several frames.
    ///
    /// Commands given since the last frame are handed to `net`; those of the tick come from it,
    /// both players' together, and are treated alike on both machines.
    /// # Errors
    /// As [`Self::advance`]. The caller must then leave the match.
    pub(super) fn advance_net(
        &mut self,
        world: &mut SimWorld,
        net: &mut NetMatch,
        mut validate_media: impl FnMut(
            &sim_types::RenderSnapshot,
        ) -> Result<(), crate::media::ClientMediaError>,
    ) -> Result<(), PipelineError> {
        self.begin_frame(&mut validate_media)?;
        self.commands
            .send_pending(&mut self.rejected, |command| net.submit(command))?;
        for _ in 0..BattleClockPolicy::default().ticks_per_frame {
            self.check_boundary(world)?;
            self.frames.preflight_next_tick()?;
            let Some(turn) = net.next_turn() else {
                break;
            };
            self.run_turn(world, turn, &mut validate_media)?;
            net.finish_tick(&self.input, world.last_checksum())?;
        }
        if let Some(fraction) = net.tick_fraction() {
            self.frames.present(fraction)?;
        } else {
            self.frames.hold_exact();
            self.frames.present(1.0)?;
        }
        Ok(())
    }

    /// Runs the tick of `turn`, one that both sides of a network match run alike.
    fn run_turn(
        &mut self,
        world: &mut SimWorld,
        mut turn: Turn,
        validate_media: &mut impl FnMut(
            &sim_types::RenderSnapshot,
        ) -> Result<(), crate::media::ClientMediaError>,
    ) -> Result<(), PipelineError> {
        let tick = turn.bundle.tick.0;
        if tick != world.current_tick {
            return Err(PipelineError::Turn {
                world: world.current_tick,
                turn: tick,
            });
        }
        retain_present_recipients(world, &mut turn);
        self.commands
            .take_sent(turn.local.len(), &mut self.sequences)
            .map_err(|sent| PipelineError::Unsent { tick, sent })?;
        self.first_local = turn.local.start;
        self.input = turn.bundle;
        self.run_tick(world, validate_media)
    }

    /// Has the recorded ticks of `net` run again by a [`PastRun`], which has the world meanwhile, and
    /// takes this side's place in the match after the last.
    /// # Errors
    /// As [`Self::advance`]. The caller must then leave the match.
    pub(super) fn replay_net(
        &mut self,
        net: &mut NetMatch,
        mut validate_media: impl FnMut(
            &sim_types::RenderSnapshot,
        ) -> Result<(), crate::media::ClientMediaError>,
    ) -> Result<(), PipelineError> {
        self.begin_frame(&mut validate_media)?;
        if let Some(world) = self.take_world() {
            self.past = Some(PastRun::start(self, world)?);
        }
        if let Some(past) = &mut self.past {
            past.follow(net);
        }
        if let Some(past) = self.past.take_if(|past| past.is_finished()) {
            let (past, result) = past.finish(net)?;
            self.adopt(*past);
            result?;
            self.validate_output(&mut validate_media)?;
            let current = self.frames.current();
            net.rejoin(current.tick, current.checksum);
        }
        self.frames.hold_exact();
        self.frames.present(1.0)?;
        Ok(())
    }

    /// Runs the tick of `turn`, one of the past, and forgets what happened in it.
    pub(super) fn run_past_turn(
        &mut self,
        world: &mut SimWorld,
        turn: Turn,
    ) -> Result<(), PipelineError> {
        self.check_boundary(world)?;
        self.frames.preflight_next_tick()?;
        self.run_turn(world, turn, &mut |_| Ok(()))?;
        self.clear_evidence();
        self.frames.forget_events();
        Ok(())
    }

    /// Clears the evidence of the frame before and checks the starting world's media once.
    fn begin_frame(
        &mut self,
        validate_media: &mut impl FnMut(
            &sim_types::RenderSnapshot,
        ) -> Result<(), crate::media::ClientMediaError>,
    ) -> Result<(), PipelineError> {
        self.clear_evidence();
        if !self.ready {
            self.validate_output(validate_media)?;
            self.ready = true;
        }
        Ok(())
    }

    /// Clears what the ticks of a frame have told.
    fn clear_evidence(&mut self) {
        self.notices.clear();
        self.rejected.clear();
        self.task_events.clear();
        self.channel_ends.clear();
        self.surrenders.clear();
        self.structure_alerts.clear();
        self.merges.clear();
        self.diagnostics.clear();
        self.unmatched_outcomes.clear();
    }

    fn check_boundary(&self, world: &SimWorld) -> Result<(), PipelineError> {
        let snapshot = self.frames.current().tick.0;
        if world.current_tick == snapshot {
            Ok(())
        } else {
            Err(PipelineError::Boundary {
                world: world.current_tick,
                snapshot,
            })
        }
    }

    /// Runs one tick with the players' commands in `input` and publishes what it did.
    fn run_tick(
        &mut self,
        world: &mut SimWorld,
        validate_media: &mut impl FnMut(
            &sim_types::RenderSnapshot,
        ) -> Result<(), crate::media::ClientMediaError>,
    ) -> Result<(), PipelineError> {
        // Behind the players' commands, so `sequences` still names the local ones by index.
        for opponent in &mut self.opponents {
            opponent.decide(world, &mut self.input.commands);
        }
        let snapshot = self.frames.begin_tick()?;
        world.step_into(&self.input, snapshot);
        crate::raised::lift_raised_records(&mut snapshot.bubbles, &self.raised_looks, &world.map);
        crate::raised::lift_status_records(
            &mut snapshot.bubbles,
            &snapshot.statuses,
            &self.status_lifts,
            &mut self.lift_tracks,
        );
        crate::raised::glide_walker_records(
            &mut snapshot.bubbles,
            &self.glide_walkers,
            &mut self.cliff_glides,
        );
        let publication = self.frames.finish_tick();
        self.task_events.extend(world.drain_task_events());
        self.channel_ends
            .extend(world.channel_ends().iter().filter_map(|end| {
                let owner = world.entities.get(&end.caster)?.owner;
                Some((owner, end.reason))
            }));
        self.structure_alerts
            .extend(world.raised_structure_alerts());
        self.merges.extend_from_slice(world.completed_merges());
        let outcomes = self.capture_outcomes(world);
        publication?;
        outcomes?;
        log_misplaced_units(world);
        self.diagnostics.extend(world.drain_diagnostics());
        let diagnostic = self.diagnostics.first().map(ToString::to_string);
        for diagnostic in &self.diagnostics {
            error!("Simulation failed: {diagnostic}");
        }
        self.validate_output(validate_media)?;
        diagnostic.map_or(Ok(()), |text| Err(PipelineError::Simulation(text)))
    }

    fn validate_output(
        &mut self,
        check: &mut impl FnMut(&sim_types::RenderSnapshot) -> Result<(), crate::media::ClientMediaError>,
    ) -> Result<(), PipelineError> {
        if let Err(error) = check(self.frames.current()) {
            self.presentation_blocked = true;
            return Err(error.into());
        }
        Ok(())
    }

    fn record_outcome(
        &mut self,
        generation: SessionGeneration,
        outcome: AdmissionOutcome,
    ) -> Result<(), PipelineError> {
        let (tick, index, player) = outcome.identity();
        let executed = tick == self.frames.current().tick
            && self
                .input
                .commands
                .get(index)
                .is_some_and(|command| command.player_id == player);
        let local = index
            .checked_sub(self.first_local)
            .filter(|&place| place < self.sequences.len());
        // The command of a computer opponent or of the other player in a network match has no
        // local submission to answer; it is only checked against the bundle, like any other.
        if executed && local.is_none() {
            return Ok(());
        }
        let matched = local
            .filter(|_| executed)
            .and_then(|place| self.sequences.get(place).copied());
        let Some(sequence) = matched else {
            self.unmatched_outcomes.push(outcome);
            return Err(PipelineError::Outcome {
                tick: tick.0,
                index,
            });
        };
        self.notices.push(CommandNotice {
            generation,
            sequence,
            outcome,
        });
        Ok(())
    }

    fn capture_outcomes(&mut self, world: &mut SimWorld) -> Result<(), PipelineError> {
        let generation = self
            .commands
            .generation()
            .ok_or(SubmissionError::NotReady)?;
        let start = self.notices.len();
        let mut failure = None;
        for outcome in world.drain_production_outcomes() {
            if let Err(error) =
                self.record_outcome(generation, AdmissionOutcome::Production(outcome))
            {
                failure = Some(error);
            }
        }
        for outcome in world.drain_movement_outcomes() {
            if let Err(error) = self.record_outcome(generation, AdmissionOutcome::Movement(outcome))
            {
                failure = Some(error);
            }
        }
        for outcome in world.drain_game_command_outcomes() {
            // Every player is told of it, unlike of any other command of another's.
            if outcome.result == Ok(GameCommandReceipt::Surrendered) {
                self.surrenders.push(outcome.player);
            }
            if let Err(error) = self.record_outcome(generation, AdmissionOutcome::Game(outcome)) {
                failure = Some(error);
            }
        }
        self.notices[start..].sort_unstable_by_key(|notice| notice.outcome.identity().1);
        let added =
            u64::try_from(self.notices.len() - start).map_err(|_| PipelineError::OutcomeCount)?;
        self.outcome_count = self
            .outcome_count
            .checked_add(added)
            .ok_or(PipelineError::OutcomeCount)?;
        if let Some(last) = self.notices.last().filter(|_| added > 0) {
            self.outcome_status.clear();
            super::status::write_outcome(&mut self.outcome_status, &last.outcome);
        }
        failure.map_or(Ok(()), Err)
    }
}

/// Present in an application with work of its own that must outlive a failed battle.
///
/// The interactive map editor is one: exiting there would skip its unsaved-changes prompt. Without
/// this resource a fatal pipeline failure also exits the application with an error, which is what
/// the game client and automated runs want.
#[derive(Resource, Debug, Default)]
pub struct RetainBattleFailure;

/// Executes the only production client simulation tick path.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
#[expect(
    clippy::too_many_arguments,
    reason = "each Bevy system parameter is a separate declared data dependency"
)]
pub fn advance_battle_ticks(
    time: Res<'_, Time>,
    mut lab: ResMut<'_, crate::LabState>,
    mut session: ResMut<'_, BattleSession>,
    registry: Res<'_, crate::FlipbookRegistry>,
    mut media: ResMut<'_, crate::media::ClientMediaStatus>,
    retain_failure: Option<Res<'_, RetainBattleFailure>>,
    (load, setup): (
        Option<Res<'_, crate::runtime_battle::MatchLoad>>,
        Option<Res<'_, crate::skirmish::SkirmishSetup>>,
    ),
    mut net: Option<ResMut<'_, NetMatch>>,
    mut exit: EventWriter<'_, AppExit>,
) {
    let failed = media.retain_failure(&mut lab) || lab.battle_failure.is_some();
    // From the agreement until the match starts, its battle must stay the starting world.
    let awaited = net.as_deref().is_some_and(NetMatch::awaits_start);
    let mut net = net.as_deref_mut().filter(|net| net.is_started());
    if let Some(net) = &mut net {
        if failed || !session.has_battle() || !net.drives(session.commands.generation()) {
            net.leave();
        }
    }
    if failed {
        session.suspend();
        return;
    }
    let mut net = net.filter(|net| net.drives(session.commands.generation()));
    // Under the loading screen the clock stands: that of the match before as well as that of the
    // new one, whose first tick is run on the frame that shows it.
    let covered = load.is_some_and(|load| load.covers_window());
    let active = lab.current_tab == crate::LabTab::LiveBattle && !covered && !awaited;
    // The open match menu holds a match against the computer. The player's own pause is kept apart,
    // so closing the menu ends only the menu's.
    let paused = lab.battle_paused || setup.is_some_and(|setup| setup.menu_open);
    let speed = lab.simulation_speed;
    if !session.has_battle() {
        return;
    }
    let before = session.frames.current().tick;
    let validate = |snapshot: &sim_types::RenderSnapshot| {
        // A unit of a faction new to the session is admission latency, not a failure (plan
        // `2026-12-16-flipbook-media-memory.md` Amendment 3): the residency requests its atlas
        // on the next frame, and it is drawn with no flipbook frame until then.
        for instance in &snapshot.bubbles {
            media.require_live(&registry, instance.unit_type, instance.anim_state)?;
        }
        Ok(())
    };
    // A network match goes on under a hidden tab and a loading screen: the other player waits.
    let result = match &mut net {
        Some(net) if net.is_replaying() => session.replay_net(net, validate),
        Some(net) => session.advance_committed_net(net, validate),
        None => session.advance_committed(time.delta(), active, paused, speed, validate),
    };
    if session.frames.current().tick != before || lab.last_checksum_hex.is_empty() {
        lab.last_checksum_hex.clear();
        let _ = write!(
            lab.last_checksum_hex,
            "0x{:016X}",
            session.frames.current().checksum
        );
    }
    if let Err(error) = result {
        session.suspend();
        if let Some(net) = net {
            net.leave();
        }
        if !session.presentation_blocked {
            if let Err(publication) = session.frames.present(1.0) {
                error!("Failure pose publication rejected: {publication}");
            }
        }
        match error {
            PipelineError::Media(error) => {
                crate::media::reject(error, &mut media, &mut lab, &mut exit);
            }
            other => {
                error!("Battle pipeline failed: {other}");
                lab.battle_failure = Some(other.to_string());
                lab.battle_paused = true;
                if retain_failure.is_none() {
                    exit.send(AppExit::error());
                }
            }
        }
    }
}

/// Logs the units the last tick found where no unit may stand: a match goes on past them, but each
/// is worth a look at how it got there.
fn log_misplaced_units(world: &SimWorld) {
    for outcome in world.route_outcomes() {
        if let RouteOutcomeKind::Relocated { .. } | RouteOutcomeKind::Stranded = outcome.kind {
            warn!("Misplaced unit: {outcome:?}");
        }
    }
}

/// Delivers only events whose corresponding pose has already been published.
///
/// Under `fog`, an event the viewer may not see is dropped here, after it leaves the queue, so the
/// queue drains whatever the viewer sees. Without `fog` every event is delivered, as the editor
/// and the sandbox need. While a network match runs under a hidden tab nobody sees its events, so
/// they are dropped rather than kept for the tab's return.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn publish_combat_events(
    lab: Res<'_, crate::LabState>,
    mut session: ResMut<'_, BattleSession>,
    fog: Option<Res<'_, BattleFog>>,
    net: Option<Res<'_, NetMatch>>,
    mut events: EventWriter<'_, crate::CombatVisualEvent>,
) {
    if lab.current_tab != crate::LabTab::LiveBattle || session.presentation_blocked {
        if net.is_some_and(|net| net.drives(session.commands.generation())) {
            while session.frames.pop_presented_event().is_some() {}
        }
        return;
    }
    while let Some(event) = session.frames.pop_presented_event() {
        if fog.as_ref().is_none_or(|fog| fog.reveals(&event.event)) {
            events.send(crate::CombatVisualEvent(event.event));
        }
    }
}

#[cfg(test)]
mod tests;
