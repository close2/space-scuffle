//! Owns one committed battle: its authoritative world and its command, timing and
//! presentation lifetime. Candidate
//! sessions are prepared before scene replacement; failed candidates leave the
//! existing generation, metadata, commands and published evidence intact.

use bevy::prelude::Resource;
use bevy_egui::egui;
use sim_core::SimWorld;
use sim_types::{PlayerId, Tick, TickBundle};

use super::clock::BattleTickClock;
use super::commands::{
    BattleCommandQueue, RejectedSubmission, SessionGeneration, SubmissionSequence,
};
use super::driver::{CommandNotice, PipelineError};
use super::past::PastRun;
use super::timeline::BattleFrameState;
use crate::net_match::NetMatch;

/// One validated scenario participant's immutable presentation identity.
#[derive(Clone, Debug)]
pub struct ParticipantMetadata {
    /// Actual simulation owner, without assumptions about contiguous slots.
    pub owner: PlayerId,
    /// Cached authored player/loadout label.
    pub label: String,
    /// Authored sRGB color, converted once for the inspector.
    pub color: egui::Color32,
}

/// Small metadata snapshot belonging to a successfully committed world.
#[derive(Clone, Debug, Default)]
pub struct CommittedBattleMetadata {
    /// Actual loaded map title.
    pub map_title: String,
    /// Validated participant labels, sorted by owner.
    pub players: Vec<ParticipantMetadata>,
    /// The person at the screen ([`crate::runtime_battle::BattleScenarioFile::local_player_id`]),
    /// one of `players`; `None` means the first of them.
    pub local_player: Option<PlayerId>,
    /// The factions of the players' start loadouts: what the session's media working set is
    /// made of ([`crate::media_working_set`]; plan `2026-12-16-flipbook-media-memory` D-4).
    pub factions: std::collections::BTreeSet<sim_types::FactionId>,
}

impl CommittedBattleMetadata {
    /// Prepares labels from a candidate definition without changing the live world.
    /// # Errors
    /// Rejects missing loadouts or owner colors instead of relabeling a retained scene.
    pub fn from_definition(
        definition: &crate::runtime_battle::BattleDefinition,
    ) -> Result<Self, PipelineError> {
        let mut players = Vec::with_capacity(definition.scenario.players.len());
        let mut factions = std::collections::BTreeSet::new();
        for player in &definition.scenario.players {
            let loadout = definition
                .loadouts
                .get(&player.loadout_slug)
                .ok_or(PipelineError::Metadata("validated loadout is absent"))?;
            factions.extend(
                crate::media_working_set::loadout_factions(&definition.catalogs.units, [loadout])
                    .map_err(|_| {
                    PipelineError::Metadata("a loadout names an identity outside the catalog")
                })?,
            );
            let style = definition.palette.resolve(PlayerId(player.player_slot))?;
            players.push(ParticipantMetadata {
                owner: PlayerId(player.player_slot),
                label: format!("Player {} · {}", player.player_slot, loadout.display_name),
                color: style.ui,
            });
        }
        players.sort_by_key(|player| player.owner);
        let local_player = definition.scenario.local_player_id();
        if local_player.is_some_and(|local| players.iter().all(|player| player.owner != local)) {
            return Err(PipelineError::Metadata(
                "the local player is not one of the players",
            ));
        }
        Ok(Self {
            map_title: definition.document.metadata.title.clone(),
            players,
            local_player,
            factions,
        })
    }
}

/// Authoritative state copied for presentation at the end of each executed tick.
///
/// Presentation reads this record instead of the world, which keeps fixed-point simulation state
/// behind the session boundary.
///
// PERFORMANCE RATIONALE:
// Why: Map objects are read every frame but only change on a simulation tick.
// What: One record whose buffers are refilled in place when the tick advances.
// Trade-off: A small retained copy in exchange for no per-frame allocation or world access.
#[derive(Debug, Clone, Default)]
pub struct PublishedBattleState {
    /// Simulation tick these values describe.
    pub tick: u32,
    /// Number of entities in the authoritative world, alive or awaiting removal.
    pub entity_count: usize,
    /// Whether each map resource still has anything to harvest, in map resource order.
    pub resources_present: Vec<bool>,
    /// Controlling player of each watchtower, in map watchtower order.
    pub watchtower_owners: Vec<Option<PlayerId>>,
}

impl PublishedBattleState {
    fn refresh(&mut self, world: &SimWorld) {
        self.tick = world.current_tick;
        self.entity_count = world.entities.len();
        self.resources_present.clear();
        self.resources_present
            .extend(world.map.resources().iter().map(|node| node.remaining > 0));
        self.watchtower_owners.clear();
        self.watchtower_owners.extend(
            world
                .map
                .watchtowers()
                .iter()
                .map(|tower| tower.controlling_player),
        );
    }
}

/// Persistent storage for a single successful battle generation.
#[derive(Resource)]
pub struct BattleSession {
    /// Authoritative simulation of this generation; absent until a battle is committed, and while
    /// `past` has it.
    world: Option<SimWorld>,
    /// The thread that has the world of a match whose past is run again.
    pub(super) past: Option<PastRun>,
    /// Presentation copy of `world`, present when a battle is.
    published: Option<PublishedBattleState>,
    /// Captured intent; only the sole tick driver dequeues it.
    pub commands: BattleCommandQueue,
    /// Checked wall-time scheduling debt and slowdown diagnostics.
    pub clock: BattleTickClock,
    /// Adjacent authoritative snapshots and ordered visual evidence.
    pub frames: BattleFrameState,
    /// Labels captured from the same successful candidate as this world.
    pub metadata: CommittedBattleMetadata,
    /// Outcomes from actual ticks executed in the latest active frame.
    pub notices: Vec<CommandNotice>,
    /// Revalidation rejections from that frame, separate from authoritative outcomes.
    pub rejected: Vec<RejectedSubmission>,
    /// Task events of every tick executed in the latest active frame, in tick order.
    pub task_events: Vec<sim_core::economy::TaskEvent>,
    /// Each spell channel that ended in a tick of the latest active frame, in tick order, with
    /// its caster's owner (plan `2026-12-08-control-spells` §5); a caster already removed from
    /// the world is left out.
    pub channel_ends: Vec<(PlayerId, sim_core::world::channels::ChannelEnd)>,
    /// Each player who gave the match up in a tick of the latest active frame, in tick order.
    pub surrenders: Vec<PlayerId>,
    /// Each structure alert raised in a tick of the latest active frame, in tick order, with
    /// the owner of the structure that raised it (plan `2026-12-09-nydus-network` D-11): a
    /// reader keeps those `SimWorld::structure_alert_reaches` its viewer.
    pub structure_alerts: Vec<(PlayerId, sim_types::StructureAlertView)>,
    /// Each merge completed in a tick of the latest active frame, in tick order (plan
    /// `2026-12-15-hellbat-archon-battlecruiser` D-5, §10): the selection puts the merged unit
    /// where either source stood ([`crate::battle_selection::BattleSelection::take_merged`]).
    pub merges: Vec<sim_types::MergedView>,
    /// Fatal simulation diagnostics retained after draining the authoritative output.
    pub diagnostics: Vec<sim_core::SimulationDiagnostic>,
    /// Actual outcomes whose malformed correlation caused a fatal pipeline error.
    pub unmatched_outcomes: Vec<super::driver::AdmissionOutcome>,
    /// Total actual authoritative outcomes observed in this generation.
    pub outcome_count: u64,
    /// Cached last authoritative outcome summary, changed only by new evidence.
    pub outcome_status: String,
    /// Pre-converted raised-body looks built once from this session's unit catalog.
    pub(super) raised_looks: crate::raised::RaisedLooks,
    /// Per-weapon strike plane table built once from this session's unit catalog.
    pub(super) strike_planes: crate::raised::StrikePlanes,
    /// Lift of each catalog status that raises its bearer, built once from this session's
    /// catalog (plan `2026-12-08-control-spells` D-11).
    pub(super) status_lifts: crate::raised::StatusLifts,
    /// How far each lifted unit has risen or fallen, advanced once per tick.
    pub(super) lift_tracks: crate::raised::LiftTracks,
    /// The archetypes whose drawn height glides over cliffs, built once from this session's
    /// catalog (plan `2026-12-10-cliff-walkers-and-jumpers` D-9).
    pub(super) glide_walkers: crate::raised::GlideWalkers,
    /// Each cliff walker's drawn height, advanced once per tick.
    pub(super) cliff_glides: crate::raised::CliffGlides,
    /// The computer-controlled players of this battle, asked for commands before every tick (plan
    /// `2026-12-21-scripted-opponent` D-11).
    pub(super) opponents: Vec<opponent::Opponent>,
    pub(super) input: TickBundle,
    /// The local submissions among `input`'s commands, in order.
    pub(super) sequences: Vec<SubmissionSequence>,
    /// Index in `input` of the first of them; the rest follow it.
    pub(super) first_local: usize,
    pub(super) ready: bool,
    pub(super) presentation_blocked: bool,
}

impl Default for BattleSession {
    fn default() -> Self {
        Self {
            world: None,
            past: None,
            published: None,
            commands: BattleCommandQueue::default(),
            clock: BattleTickClock::default(),
            frames: BattleFrameState::default(),
            metadata: CommittedBattleMetadata::default(),
            notices: Vec::new(),
            rejected: Vec::new(),
            task_events: Vec::new(),
            channel_ends: Vec::new(),
            surrenders: Vec::new(),
            structure_alerts: Vec::new(),
            merges: Vec::new(),
            diagnostics: Vec::new(),
            unmatched_outcomes: Vec::new(),
            outcome_count: 0,
            outcome_status: String::new(),
            raised_looks: crate::raised::RaisedLooks::default(),
            strike_planes: crate::raised::StrikePlanes::default(),
            status_lifts: crate::raised::StatusLifts::default(),
            lift_tracks: crate::raised::LiftTracks::default(),
            glide_walkers: crate::raised::GlideWalkers::default(),
            cliff_glides: crate::raised::CliffGlides::default(),
            opponents: Vec::new(),
            input: TickBundle {
                tick: Tick(0),
                commands: Vec::new(),
                state_checksum: None,
            },
            sequences: Vec::new(),
            first_local: 0,
            ready: false,
            presentation_blocked: false,
        }
    }
}

impl BattleSession {
    /// Computes the next commit identity before any scene or world mutation.
    /// # Errors
    /// Rejects exhausted generations instead of reusing an old identity.
    pub fn next_generation(&self) -> Result<SessionGeneration, PipelineError> {
        self.commands
            .generation()
            .map_or(Ok(SessionGeneration::FIRST), |generation| {
                generation.next().map_err(Into::into)
            })
    }

    /// Builds a complete candidate pipeline using the real initial snapshot writer.
    /// Media readiness is validated by the ordinary tick driver before controls act.
    /// # Errors
    /// Propagates identity/publication errors before the caller replaces its scene.
    pub fn prepare(
        generation: SessionGeneration,
        world: &mut SimWorld,
        metadata: CommittedBattleMetadata,
    ) -> Result<Self, PipelineError> {
        let mut session = Self {
            metadata,
            ..Self::default()
        };
        session.commands.activate(generation)?;
        session.raised_looks = crate::raised::RaisedLooks::from_catalog(&world.catalog);
        session.strike_planes = crate::raised::StrikePlanes::from_catalog(&world.catalog);
        session.status_lifts = crate::raised::StatusLifts::from_catalog(&world.catalog);
        session.glide_walkers = crate::raised::GlideWalkers::from_catalog(&world.catalog);
        let initial = session.frames.initialize(generation)?;
        world.write_render_snapshot(initial);
        crate::raised::lift_raised_records(&mut initial.bubbles, &session.raised_looks, &world.map);
        crate::raised::lift_status_records(
            &mut initial.bubbles,
            &initial.statuses,
            &session.status_lifts,
            &mut session.lift_tracks,
        );
        crate::raised::glide_walker_records(
            &mut initial.bubbles,
            &session.glide_walkers,
            &mut session.cliff_glides,
        );
        session.frames.finish_initialization()?;
        Ok(session)
    }

    /// Gives this battle its computer-controlled players, at the start of their match.
    #[must_use]
    pub fn with_opponents(mut self, opponents: Vec<opponent::Opponent>) -> Self {
        self.opponents = opponents;
        self
    }

    /// Hands the candidate world to this session and publishes its first presentation state.
    #[must_use]
    pub fn with_world(mut self, world: SimWorld) -> Self {
        if self.commands.generation().is_none() {
            self.raised_looks = crate::raised::RaisedLooks::from_catalog(&world.catalog);
            self.strike_planes = crate::raised::StrikePlanes::from_catalog(&world.catalog);
            self.status_lifts = crate::raised::StatusLifts::from_catalog(&world.catalog);
            self.lift_tracks.clear();
            self.glide_walkers = crate::raised::GlideWalkers::from_catalog(&world.catalog);
            self.cliff_glides.clear();
        }
        let mut published = PublishedBattleState::default();
        published.refresh(&world);
        self.published = Some(published);
        self.world = Some(world);
        self
    }

    /// The pre-converted raised-body table built from this session's unit catalog.
    #[must_use]
    pub fn raised_looks(&self) -> &crate::raised::RaisedLooks {
        &self.raised_looks
    }

    /// How far each unit a status lifts has risen or fallen (plan `2026-12-08-control-spells`
    /// D-11).
    #[must_use]
    pub fn lift_tracks(&self) -> &crate::raised::LiftTracks {
        &self.lift_tracks
    }

    /// Rebuilds the table of archetypes whose drawn height glides over cliffs from the world's
    /// current catalog, for a catalog edited after the session was prepared (a staged test or a
    /// tool); a session without a world keeps its table. Existing glides are kept.
    pub fn refresh_glide_walkers(&mut self) {
        if let Some(world) = self.world.as_ref() {
            self.glide_walkers = crate::raised::GlideWalkers::from_catalog(&world.catalog);
        }
    }

    /// Each cliff walker's drawn height (plan `2026-12-10-cliff-walkers-and-jumpers` D-9).
    #[must_use]
    pub fn cliff_glides(&self) -> &crate::raised::CliffGlides {
        &self.cliff_glides
    }

    /// The per-weapon strike-plane table built from this session's unit catalog.
    #[must_use]
    pub fn strike_planes(&self) -> &crate::raised::StrikePlanes {
        &self.strike_planes
    }

    /// Drops the committed world, which leaves the session with nothing to present.
    pub fn release_world(&mut self) {
        self.world = None;
        self.past = None;
        self.published = None;
    }

    /// Ends this battle without starting another: drops the world, its commands and everything
    /// presented from it. Only the generation is kept, so the next battle still gets a newer
    /// identity and every cache keyed by it is rebuilt.
    ///
    /// # Errors
    /// Propagates a refused identity, which leaves the session as it was.
    pub fn end(&mut self) -> Result<(), PipelineError> {
        let mut ended = Self::default();
        if let Some(generation) = self.commands.generation() {
            ended.commands.activate(generation)?;
        }
        *self = ended;
        Ok(())
    }

    /// Whether a battle is committed, be its world here or on the way through its past.
    #[must_use]
    pub const fn has_battle(&self) -> bool {
        self.world.is_some() || self.past.is_some()
    }

    /// Gives the world away to a [`PastRun`].
    pub(super) const fn take_world(&mut self) -> Option<SimWorld> {
        self.world.take()
    }

    /// Goes on as `past`, this battle with its world at a later tick. What belongs to the player and not
    /// to the ticks stays.
    pub(super) fn adopt(&mut self, mut past: Self) {
        std::mem::swap(&mut past.commands, &mut self.commands);
        past.opponents = std::mem::take(&mut self.opponents);
        past.ready = self.ready;
        *self = past;
    }

    /// Authoritative world of this generation, if one is committed. There is none for as long as the
    /// past of a match is run again, although [`Self::has_battle`].
    #[must_use]
    pub fn world(&self) -> Option<&SimWorld> {
        self.world.as_ref()
    }

    /// Mutable authoritative world, for external control between ticks.
    ///
    /// Presentation keeps the previous values until the next tick or [`Self::publish`].
    pub fn world_mut(&mut self) -> Option<&mut SimWorld> {
        self.world.as_mut()
    }

    /// Splits the session into the world and the queue that admits commands against it.
    pub fn world_and_commands(&mut self) -> (Option<&SimWorld>, &mut BattleCommandQueue) {
        (self.world.as_ref(), &mut self.commands)
    }

    /// Copies the committed world for presentation now, without waiting for a tick.
    pub fn publish(&mut self) {
        if let (Some(world), Some(published)) = (&self.world, &mut self.published) {
            published.refresh(world);
        }
    }

    /// Latest presentation copy of the world, if one is committed.
    #[must_use]
    pub fn published(&self) -> Option<&PublishedBattleState> {
        self.published.as_ref()
    }

    /// Advances the committed world and republishes it when a tick executed.
    ///
    /// Does nothing without a committed world.
    ///
    /// # Errors
    /// Propagates [`Self::advance`] failures. The world stays in the session.
    pub fn advance_committed(
        &mut self,
        elapsed: std::time::Duration,
        active: bool,
        paused: bool,
        speed: u32,
        validate_media: impl FnMut(
            &sim_types::RenderSnapshot,
        ) -> Result<(), crate::media::ClientMediaError>,
    ) -> Result<(), PipelineError> {
        self.drive_committed(|session, world| {
            session.advance(world, elapsed, active, paused, speed, validate_media)
        })
    }

    /// Advances the committed world by the turns `net` has ready, and republishes it when a tick
    /// executed ([`Self::advance_net`]).
    ///
    /// # Errors
    /// As [`Self::advance_committed`].
    pub(super) fn advance_committed_net(
        &mut self,
        net: &mut NetMatch,
        validate_media: impl FnMut(
            &sim_types::RenderSnapshot,
        ) -> Result<(), crate::media::ClientMediaError>,
    ) -> Result<(), PipelineError> {
        self.drive_committed(|session, world| session.advance_net(world, net, validate_media))
    }

    fn drive_committed(
        &mut self,
        advance: impl FnOnce(&mut Self, &mut SimWorld) -> Result<(), PipelineError>,
    ) -> Result<(), PipelineError> {
        // The world leaves `self` only because `advance` borrows both, and it always returns.
        let Some(mut world) = self.world.take() else {
            return Ok(());
        };
        let result = advance(self, &mut world);
        if let Some(published) = &mut self.published {
            if published.tick != world.current_tick {
                published.refresh(&world);
            }
        }
        self.world = Some(world);
        result
    }

    /// Controls are actionable only after the committed world's media is validated.
    #[must_use]
    pub fn is_ready(&self) -> bool {
        self.ready && !self.presentation_blocked
    }

    /// Suspends scheduling and holds the exact current pose without stepping.
    pub fn suspend(&mut self) {
        self.clock.reset_phase();
        self.frames.hold_exact();
    }
}
