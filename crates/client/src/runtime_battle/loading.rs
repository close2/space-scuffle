//! Loading a match while the window keeps drawing.
//!
//! # Responsibility
//! [`MatchLoad`] follows one match from the request to the first frame that shows it. The map, the
//! simulation world and the terrain are prepared on a thread of their own
//! ([`PreparedBattle::prepare`]); the atlases of the match's factions are read by the media
//! residency's threads ([`crate::media::apply_media_residency_system`]); the images both make are
//! uploaded a few per frame. [`finish_match_load`] commits the match when all of it is there, and
//! [`watch_first_picture`] keeps it covered until the renderer has drawn it completely.
//!
//! # How it fits
//! ```text
//! begin --thread--> world built ---> residency reads its units' atlases, then the rest --+
//!                             \--> terrain ready --------------------------------------+--+--> commit
//!                                                                    (Preparing ends, Presenting)
//! Presenting: the match is there and its clock stands; ends when the terrain, every upload and
//! every pipeline have been ready for two frames
//! ```
//! A match that a player comes back into is covered longer: until its past has been run again
//! ([`MatchLoad::note_catch_up`]).
//! [`crate::skirmish`] begins a load and is told how it ended; its loading screen covers the window
//! as long as [`MatchLoad::covers_window`]. A battle a client is booted on, and a reset of the
//! sandbox, are prepared on the spot instead ([`super::manage_battle_scene`]), with the same code.
//!
//! # Invariants
//! - The battle before stays whole, with its clock stopped, until the new one is committed, so a
//!   load that fails leaves it as it was. Whatever a match needs before it is shown is checked
//!   before the commit: a damaged atlas or map picture ends the load with the reason.
//! - A match is committed only for the session generation it was prepared for.
//! - It is committed only after a frame on which the loading screen was up and nothing of it drawn
//!   yet, so what that screen says is read through the long first frame of the match.
//! - The clock of a committed match starts on the frame that uncovers it, so a player misses no
//!   tick, and the ticks are those of a match committed at once.
//! - Only the load begun last is ever committed: [`MatchLoad`] holds the receiving ends of its
//!   channels, and replacing it makes an earlier thread's work unreachable.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use bevy::asset::AssetLoadError;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use sim_core::catalog::RuntimeCatalogs;
use sim_types::{FactionId, Tick, UnitTypeId};

use super::preload::TexturePreload;
use super::scene::{BattleLooks, BattlePrepareError, BattleStage, PreparedBattle, PreparedStep};
use super::{BattleDefinition, BattleLoadError, BattleRenderStatus, BattleScenarioFile};
use crate::battle_pipeline::commands::SessionGeneration;
use crate::battle_pipeline::driver::PipelineError;
use crate::battle_pipeline::session::{BattleSession, CommittedBattleMetadata};
use crate::doodads::DoodadMaterial;
use crate::layered_upload::UploadPace;
use crate::media::ClientMediaError;
use crate::terrain::{ImageStore, ImageStream, KeptTextures, StreamState, TerrainMaterialHandle};
use crate::ResolvedAssetsRoot;

/// Steps of [`run`] counted by the loading bar: the definition (which counts twice) and those of
/// [`PreparedBattle::prepare`].
const PREPARE_STEPS: usize = 2 + PreparedBattle::STEPS;

/// Shares of the loading bar: the map, the atlases, and what is left for the first picture.
const MAP_SHARE: f32 = 0.45;
const MEDIA_SHARE: f32 = 0.45;

/// A match is committed no earlier than on this frame of following its load. The loading screen
/// stood alone on the frame before, so its words are in the window before the first frame of the
/// match, which can stand still for most of a minute.
const FIRST_COMMIT_FRAME: u8 = 3;

/// Why a match did not load.
#[derive(Debug, thiserror::Error)]
pub enum MatchLoadError {
    /// Its map, scenario or visuals are invalid.
    #[error(transparent)]
    Definition(#[from] BattleLoadError),
    /// Its session identity or its labels were refused.
    #[error(transparent)]
    Session(#[from] PipelineError),
    /// Its world, terrain or doodads could not be prepared.
    #[error(transparent)]
    Prepare(#[from] BattlePrepareError),
    /// The operating system refused the thread that prepares it.
    #[error("no thread could be started to load the match: {0}")]
    Thread(#[from] std::io::Error),
    /// The thread that prepared it ended without a result.
    #[error("loading the match stopped before it was ready")]
    Stopped,
    /// An atlas of its units could not be read.
    #[error(transparent)]
    Media(#[from] ClientMediaError),
    /// The picture of a map object could not be loaded; the error names it.
    #[error("a map picture could not be loaded: {0}")]
    Sprite(#[from] Arc<AssetLoadError>),
    /// Another battle was started meanwhile.
    #[error("another battle was started while the match was loading")]
    Superseded,
}

/// The match to load.
pub enum MatchSource {
    /// A match described in memory, under the rules `catalogs`.
    Scenario {
        /// What [`BattleDefinition::source`] reports.
        source: PathBuf,
        /// The sides, the map and the seed.
        scenario: BattleScenarioFile,
        /// Units, structures and upgrades.
        catalogs: Box<RuntimeCatalogs>,
        /// Slug of the map's terrain theme, by which a [`TexturePreload`] is known to fit.
        theme: String,
    },
    /// Another match of a definition already loaded.
    Again(Box<BattleDefinition>),
}

/// The media a loading match waits for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AwaitedMedia {
    /// The factions of its sides, whose identities are its working set.
    pub(crate) factions: BTreeSet<FactionId>,
    /// The identities its world starts with, which must be there before it is shown.
    pub(crate) present: BTreeSet<UnitTypeId>,
}

/// What the loading thread reports.
enum Report {
    /// The media the match needs.
    Media(AwaitedMedia),
    /// The match, ready to be committed.
    Ready(Box<(BattleDefinition, PreparedBattle)>),
    /// Why there will be none.
    Failed(MatchLoadError),
}

/// Whether the atlases of what the loading match starts with are resident.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Media {
    /// The residency has not looked at the match's factions yet.
    Unasked,
    /// So many uploads of so many are resident.
    Reading { received: usize, total: usize },
    /// All are.
    Resident,
}

/// A match that is not committed yet.
struct Preparing {
    generation: SessionGeneration,
    reports: Mutex<Receiver<Report>>,
    images: ImageStream,
    steps: Arc<AtomicUsize>,
    awaited: Option<AwaitedMedia>,
    media: Media,
    ready: Option<Box<(BattleDefinition, PreparedBattle)>>,
    /// The pictures of its map objects, asked for once the match is ready.
    sprites: Option<Vec<Handle<Image>>>,
    /// Frames that have followed this load, counted up to [`FIRST_COMMIT_FRAME`].
    frames: u8,
}

#[derive(Default)]
enum Phase {
    #[default]
    Idle,
    Preparing(Box<Preparing>),
    /// Committed and covered until its first complete picture.
    Presenting,
}

/// How far a load has come, for the loading screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LoadProgress {
    /// Done share, from 0 to 1.
    pub fraction: f32,
    /// What it is waiting for.
    pub step: LoadStep,
}

/// What a load is waiting for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadStep {
    /// The map, the world and the terrain.
    Map,
    /// The atlases of what the match starts with: so many of so many are there.
    Units {
        /// Uploads made resident.
        received: usize,
        /// Uploads the match was missing.
        total: usize,
    },
    /// The renderer's first complete picture.
    Picture,
    /// The ticks a match has had before its player came back into it.
    CatchUp {
        /// Those run again.
        done: Tick,
        /// All of them.
        of: Tick,
    },
}

/// The match being loaded, if any (module docs).
#[derive(Resource, Default)]
pub struct MatchLoad {
    phase: Phase,
    /// `Play again` was pressed; [`crate::skirmish`] begins the load.
    rematch_requested: bool,
    /// How the last load ended, until it is taken.
    outcome: Option<Result<(), MatchLoadError>>,
    /// Keeps a prepared match from being committed ([`Self::hold`]).
    held: bool,
    /// Keeps a committed match covered ([`Self::hold_picture`]).
    picture_held: bool,
    /// Ticks run again and all to run, of a match its player comes back into.
    catch_up: Option<(Tick, Tick)>,
}

impl MatchLoad {
    /// While `held`, the match being loaded is prepared and not committed. For a test that looks
    /// at the loading screen: how long the loading thread takes says nothing about how many
    /// frames go by first.
    #[doc(hidden)]
    pub fn hold(&mut self, held: bool) {
        self.held = held;
    }

    /// While `held`, a client without a renderer covers the match it commits until the load is
    /// given up, as one with a renderer does until the first picture. For tests.
    #[doc(hidden)]
    pub fn hold_picture(&mut self, held: bool) {
        self.picture_held = held;
    }

    /// Asks for another match of the running definition. Ignored while a match is loading.
    pub fn request_rematch(&mut self) {
        if !self.covers_window() {
            self.rematch_requested = true;
        }
    }

    /// Whether a rematch was asked for since the last call.
    pub(crate) fn take_rematch_request(&mut self) -> bool {
        std::mem::take(&mut self.rematch_requested)
    }

    /// Whether [`Self::request_rematch`] waits to be taken.
    #[must_use]
    pub const fn rematch_requested(&self) -> bool {
        self.rematch_requested
    }

    /// How a load that ended since the last call ended: the match is committed, or why not.
    pub(crate) fn take_outcome(&mut self) -> Option<Result<(), MatchLoadError>> {
        self.outcome.take()
    }

    /// Whether [`Self::take_outcome`] has something to give.
    #[must_use]
    pub const fn has_outcome(&self) -> bool {
        self.outcome.is_some()
    }

    /// Keeps a match that is loading covered until its past has been run again: `progress` holds
    /// the ticks run and all of them, and is `None` once the match goes on.
    pub(crate) fn note_catch_up(&mut self, progress: Option<(Tick, Tick)>) {
        if progress.is_none() || self.covers_window() {
            self.catch_up = progress;
        }
    }

    /// Whether the match's past has yet to be run again.
    #[must_use]
    pub const fn is_catching_up(&self) -> bool {
        self.catch_up.is_some()
    }

    /// Whether a match is loading, not completely drawn yet or still catching up, so the loading screen covers the
    /// window, the world takes no input and no tick runs.
    #[must_use]
    pub const fn covers_window(&self) -> bool {
        !matches!(self.phase, Phase::Idle) || self.catch_up.is_some()
    }

    /// Whether the match is still to be committed.
    #[must_use]
    pub const fn is_preparing(&self) -> bool {
        matches!(self.phase, Phase::Preparing(_))
    }

    /// Whether the match is committed and waits for its first complete picture.
    #[must_use]
    pub const fn is_presenting(&self) -> bool {
        matches!(self.phase, Phase::Presenting)
    }

    /// How far the load is; `None` when nothing is loading.
    #[must_use]
    #[expect(
        clippy::cast_precision_loss,
        reason = "step and atlas counts are small integers, and no match has millions of ticks"
    )]
    pub fn progress(&self) -> Option<LoadProgress> {
        let load = match (&self.phase, self.catch_up) {
            (Phase::Idle | Phase::Presenting, Some((done, of))) => {
                return Some(LoadProgress {
                    fraction: done.0 as f32 / of.0.max(1) as f32,
                    step: LoadStep::CatchUp { done, of },
                })
            }
            (Phase::Idle, None) => return None,
            (Phase::Presenting, None) => {
                return Some(LoadProgress {
                    fraction: MAP_SHARE + MEDIA_SHARE,
                    step: LoadStep::Picture,
                })
            }
            (Phase::Preparing(load), _) => load,
        };
        let steps = load.steps.load(Ordering::Relaxed).min(PREPARE_STEPS);
        let map = steps as f32 / PREPARE_STEPS as f32;
        let (media, units) = match load.media {
            Media::Unasked => (0.0, None),
            Media::Reading { received, total } => (
                received as f32 / total.max(1) as f32,
                Some(LoadStep::Units { received, total }),
            ),
            Media::Resident => (1.0, None),
        };
        Some(LoadProgress {
            fraction: map * MAP_SHARE + media * MEDIA_SHARE,
            step: units
                .filter(|_| load.ready.is_some())
                .unwrap_or(LoadStep::Map),
        })
    }

    /// The media of the match being prepared, once known.
    pub(crate) fn awaited(&self) -> Option<&AwaitedMedia> {
        match &self.phase {
            Phase::Preparing(load) => load.awaited.as_ref(),
            Phase::Idle | Phase::Presenting => None,
        }
    }

    /// Notes how many of the uploads the match waits for are resident: `pending` as
    /// [`ClientMediaStatus::first_reads_pending`](crate::media::ClientMediaStatus::first_reads_pending)
    /// gives it.
    pub(crate) fn note_media(&mut self, pending: Option<(usize, usize)>) {
        if let Phase::Preparing(load) = &mut self.phase {
            load.media = pending.map_or(Media::Resident, |(received, total)| Media::Reading {
                received,
                total,
            });
        }
    }

    /// Gives the load up, if one is on, without an outcome. A match it has committed stays, for
    /// the caller to end.
    pub(crate) fn abandon(&mut self) {
        self.phase = Phase::Idle;
        self.catch_up = None;
    }

    /// Ends the load without a match.
    pub(crate) fn fail(&mut self, error: MatchLoadError) {
        error!("The match did not load: {error}");
        self.abandon();
        self.outcome = Some(Err(error));
    }
}

/// What a load needs of the running client.
#[derive(SystemParam)]
pub(crate) struct LoadConditions<'w> {
    assets_root: Res<'w, ResolvedAssetsRoot>,
    session: Res<'w, BattleSession>,
    images: Res<'w, Assets<Image>>,
    kept: Option<Res<'w, KeptTextures>>,
    preload: ResMut<'w, TexturePreload>,
    looks: BattleLooks<'w>,
    doodads: Option<Res<'w, Assets<DoodadMaterial>>>,
}

impl LoadConditions<'_> {
    /// Starts loading the match `source` describes; how it ends is [`MatchLoad::take_outcome`]'s.
    pub(crate) fn begin(&mut self, load: &mut MatchLoad, source: MatchSource) {
        match self.start(source) {
            Ok(preparing) => load.phase = Phase::Preparing(Box::new(preparing)),
            Err(error) => load.fail(error),
        }
    }

    fn start(&mut self, source: MatchSource) -> Result<Preparing, MatchLoadError> {
        let generation = self.session.next_generation()?;
        let theme = match &source {
            MatchSource::Scenario { theme, .. } => theme,
            MatchSource::Again(definition) => &definition.theme.slug,
        };
        let preload = self.preload.take_result(theme);
        let (store, images) = ImageStore::new(&self.images);
        let (reports, received) = std::sync::mpsc::channel();
        let steps = Arc::new(AtomicUsize::new(0));
        let job = Job {
            source,
            assets_root: self.assets_root.as_path().to_owned(),
            generation,
            looks: self.looks.values(self.doodads.is_some()),
            kept: self.kept.as_deref().cloned().unwrap_or_default(),
            preload,
            images: store,
            steps: Arc::clone(&steps),
        };
        std::thread::Builder::new()
            .name("match load".into())
            .spawn(move || run(job, &reports))?;
        Ok(Preparing {
            generation,
            reports: Mutex::new(received),
            images,
            steps,
            awaited: None,
            media: Media::Unasked,
            ready: None,
            sprites: None,
            frames: 0,
        })
    }
}

/// Everything the loading thread works from.
struct Job {
    source: MatchSource,
    assets_root: PathBuf,
    generation: SessionGeneration,
    looks: super::scene::BattleLookValues,
    kept: KeptTextures,
    /// Textures of its theme still being prepared when the match was started.
    preload: Option<Receiver<KeptTextures>>,
    images: ImageStore,
    steps: Arc<AtomicUsize>,
}

/// The loading thread: prepares `job`'s match and reports its factions as soon as they are known.
fn run(job: Job, reports: &Sender<Report>) {
    let report = match prepare(job, reports) {
        Ok(ready) => Report::Ready(Box::new(ready)),
        Err(error) => Report::Failed(error),
    };
    // Without a receiver the load was abandoned.
    let _ = reports.send(report);
}

fn prepare(
    job: Job,
    reports: &Sender<Report>,
) -> Result<(BattleDefinition, PreparedBattle), MatchLoadError> {
    let begun = Instant::now();
    let definition = match job.source {
        MatchSource::Scenario {
            source,
            scenario,
            catalogs,
            theme: _,
        } => BattleDefinition::assemble(&job.assets_root, source, scenario, *catalogs)?,
        MatchSource::Again(definition) => *definition,
    };
    let factions = CommittedBattleMetadata::from_definition(&definition)?.factions;
    job.steps.fetch_add(2, Ordering::Relaxed);
    let step_done = |step: PreparedStep<'_>| {
        info!(
            "Match load: {step} ready after {} ms",
            begun.elapsed().as_millis()
        );
        if let PreparedStep::World(world) = step {
            let present = world.entities.values().map(|unit| unit.unit_type_id);
            let awaited = AwaitedMedia {
                factions: factions.clone(),
                present: present.collect(),
            };
            // Without a receiver the load was abandoned, which the last report finds out too.
            let _ = reports.send(Report::Media(awaited));
        }
        job.steps.fetch_add(1, Ordering::Relaxed);
    };
    // A preload that failed closes its channel, and the match loads the textures itself.
    let kept = || {
        let preloaded = job.preload.and_then(|result| result.recv().ok());
        preloaded.unwrap_or(job.kept)
    };
    let prepared = PreparedBattle::prepare(
        &definition,
        job.generation,
        &job.assets_root,
        job.looks,
        kept,
        &job.images,
        &step_done,
    )?;
    Ok((definition, prepared))
}

impl Preparing {
    /// Counts one frame of following the load, and says whether a ready match may be committed on
    /// it ([`FIRST_COMMIT_FRAME`]).
    fn count_frame(&mut self) -> bool {
        self.frames = self.frames.saturating_add(1).min(FIRST_COMMIT_FRAME);
        self.frames == FIRST_COMMIT_FRAME
    }

    /// Takes in what the thread reported and stores a frame's share of its images. `Ok(true)` once
    /// the match and everything it shows are there.
    fn advance(&mut self, images: &mut Assets<Image>) -> Result<bool, MatchLoadError> {
        while self.ready.is_none() {
            let reports = self
                .reports
                .get_mut()
                .unwrap_or_else(PoisonError::into_inner);
            match reports.try_recv() {
                Ok(Report::Media(awaited)) => self.awaited = Some(awaited),
                Ok(Report::Ready(ready)) => self.ready = Some(ready),
                Ok(Report::Failed(error)) => return Err(error),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return Err(MatchLoadError::Stopped),
            }
        }
        // Asked for only after the last report: the images are sent before it.
        let finished = self.ready.is_some();
        let stored = self.images.add_to(images, UploadPace::Full.bytes());
        Ok(finished && stored != StreamState::Limited && self.media == Media::Resident)
    }

    /// Asks for the pictures of the ready match's map objects. `Ok(true)` once they are loaded.
    fn has_sprites(&mut self, stage: &BattleStage<'_, '_>) -> Result<bool, MatchLoadError> {
        let Some(ready) = &self.ready else {
            return Ok(false);
        };
        let sprites = self
            .sprites
            .get_or_insert_with(|| stage.load_map_sprites(&ready.0.visuals));
        Ok(stage.has_sprites(sprites)?)
    }
}

/// Follows the match being prepared, and commits it once it and its media are there.
pub fn finish_match_load(
    mut load: ResMut<'_, MatchLoad>,
    mut stage: BattleStage<'_, '_>,
    preload: Option<Res<'_, TexturePreload>>,
    status: Option<Res<'_, BattleRenderStatus>>,
) {
    let held = load.held;
    let Phase::Preparing(preparing) = &mut load.phase else {
        return;
    };
    let shown = preparing.count_frame();
    // Both are asked every frame, so the pictures load while the atlases do.
    let advanced = preparing.advance(stage.images());
    let sprites = preparing.has_sprites(&stage);
    match advanced.and_then(|all| Ok(sprites? && all)) {
        Ok(false) => return,
        // Textures prepared ahead may still be on their way to the assets.
        Ok(true) if held || !shown || preload.is_some_and(|preload| preload.is_storing()) => return,
        Ok(true) => {}
        Err(error) => {
            load.fail(error);
            return;
        }
    }
    let Some(ready) = preparing.ready.take() else {
        return;
    };
    if stage.next_generation() != Some(preparing.generation) {
        load.fail(MatchLoadError::Superseded);
        return;
    }
    let (definition, prepared) = *ready;
    stage.commit(&definition, prepared);
    stage.commands.insert_resource(definition);
    let renders = status.is_some_and(|status| status.renders());
    load.phase = if renders || load.picture_held {
        Phase::Presenting
    } else {
        Phase::Idle
    };
    load.outcome = Some(Ok(()));
}

/// Uncovers a committed match once the renderer has drawn all of it (module docs).
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn watch_first_picture(
    mut load: ResMut<'_, MatchLoad>,
    status: Res<'_, BattleRenderStatus>,
    terrain: Option<Res<'_, TerrainMaterialHandle>>,
) {
    if terrain.is_some_and(|terrain| status.shows(terrain.id())) {
        load.phase = Phase::Idle;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preparing() -> (MatchLoad, Sender<Report>, ImageStore) {
        let (images, stream) = ImageStore::new(&Assets::default());
        let (reports, received) = std::sync::mpsc::channel();
        let load = MatchLoad {
            phase: Phase::Preparing(Box::new(Preparing {
                generation: SessionGeneration::FIRST,
                reports: Mutex::new(received),
                images: stream,
                steps: Arc::new(AtomicUsize::new(0)),
                awaited: None,
                media: Media::Unasked,
                ready: None,
                sprites: None,
                frames: 0,
            })),
            ..MatchLoad::default()
        };
        (load, reports, images)
    }

    fn advance(load: &mut MatchLoad) -> Option<Result<bool, MatchLoadError>> {
        let Phase::Preparing(preparing) = &mut load.phase else {
            return None;
        };
        Some(preparing.advance(&mut Assets::default()))
    }

    #[test]
    fn the_media_are_known_before_the_match_is_ready() {
        let (mut load, reports, _images) = preparing();
        assert!(load.awaited().is_none());
        let media = AwaitedMedia {
            factions: BTreeSet::from([FactionId(3)]),
            present: BTreeSet::from([UnitTypeId(7)]),
        };
        assert!(reports.send(Report::Media(media.clone())).is_ok());
        assert!(matches!(advance(&mut load), Some(Ok(false))));
        assert_eq!(load.awaited(), Some(&media));
    }

    #[test]
    fn a_match_is_committed_only_after_the_loading_screen_was_seen() {
        let (mut load, _reports, _images) = preparing();
        let mut count = || match &mut load.phase {
            Phase::Preparing(preparing) => Some(preparing.count_frame()),
            Phase::Idle | Phase::Presenting => None,
        };
        // The frame that asked for the match, the frame of the words, then the commit.
        let may_commit = [(); 4].map(|()| count());
        assert_eq!(may_commit, [false, false, true, true].map(Some));
    }

    #[test]
    fn a_thread_that_ends_without_a_match_is_a_failure() {
        let (mut load, reports, _images) = preparing();
        drop(reports);
        assert!(matches!(
            advance(&mut load),
            Some(Err(MatchLoadError::Stopped))
        ));
        load.fail(MatchLoadError::Stopped);
        assert!(!load.covers_window());
        assert!(matches!(load.take_outcome(), Some(Err(_))));
        assert!(load.take_outcome().is_none());
    }

    #[test]
    fn a_rematch_is_not_asked_for_while_a_match_loads() {
        let (mut load, _reports, _images) = preparing();
        load.request_rematch();
        assert!(!load.take_rematch_request());
        let mut idle = MatchLoad::default();
        idle.request_rematch();
        assert!(idle.take_rematch_request());
        assert!(!idle.take_rematch_request());
    }

    #[test]
    fn a_match_that_catches_up_stays_covered_until_it_has() {
        let mut load = MatchLoad::default();
        load.note_catch_up(Some((Tick(1), Tick(4))));
        assert!(!load.covers_window(), "nothing loads");
        load.phase = Phase::Presenting;
        load.note_catch_up(Some((Tick(1), Tick(4))));
        // The picture is there first.
        load.phase = Phase::Idle;
        load.note_catch_up(Some((Tick(3), Tick(4))));
        assert!(load.covers_window());
        let shown = load.progress().map(|now| (now.fraction, now.step));
        let step = LoadStep::CatchUp {
            done: Tick(3),
            of: Tick(4),
        };
        assert_eq!(shown, Some((0.75, step)));
        load.note_catch_up(None);
        assert!(!load.covers_window());
    }

    #[test]
    fn progress_grows_with_the_steps_and_the_atlases() {
        let (mut load, _reports, _images) = preparing();
        let fraction = |load: &MatchLoad| load.progress().map_or(-1.0, |now| now.fraction);
        assert!(fraction(&load).abs() < f32::EPSILON);
        load.note_media(Some((1, 4)));
        let quarter = fraction(&load);
        load.note_media(Some((3, 4)));
        assert!(quarter > 0.0 && fraction(&load) > quarter);
        load.note_media(None);
        assert!((fraction(&load) - MEDIA_SHARE).abs() < 1e-6);
        load.phase = Phase::Presenting;
        assert!(fraction(&load) < 1.0);
        load.phase = Phase::Idle;
        assert_eq!(load.progress(), None);
    }
}
