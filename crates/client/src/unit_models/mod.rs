//! The 3D look: units drawn as rigged models on the ground instead of pictures in bubbles.
//!
//! # Responsibility
//! - [`UnitModels`] is what the look draws: per unit type its [`UnitModel`] (mesh, material and the
//!   timing of its clips), read from `assets/catalog/unit_models.ron` ([`data`]) and the reduced
//!   models it names ([`file`]). It is loaded on a thread when [`BubbleLook::Models`] is first worn,
//!   so the other looks pay nothing and no frame waits for it.
//! - [`drawable`] says when the renderer can draw them; until then every unit wears the solid look.
//! - [`pose`] says which poses of its clips a unit shows at an instant; [`present`] keeps the
//!   entities and the per-unit data of every worn model; [`material`] draws them.
//!
//! # How it fits
//! A unit with a model keeps its bubble entity, which carries its record, its indicators and its
//! visibility in the fog. Of the bubble only its shots and its struck shield are drawn ([`FLAG_MODEL`]); its model and the ring at
//! its feet are its children. A unit or structure without a model wears the solid still look, whose
//! signals ([`crate::bubble_look`]) a model's lanes are read from too.
//!
//! All models of a kind are one instanced draw: they share a mesh and a material, and what tells
//! them apart is a row of one storage buffer ([`material::ModelInstanceGpu`]). Their poses are baked
//! ([`file`]), so there are no joint entities.
//!
//! # Invariants
//! - Nothing here changes a client that does not wear the look: no entity, no asset, no uniform.
//! - A steady frame allocates nothing: it rewrites rows of a buffer that grows only with the
//!   largest number of models worn at once.
//! - A model that fails to load ends the app with its typed error; nothing stands in for it.
//!
//! [`FLAG_MODEL`]: crate::bubble_shader::FLAG_MODEL

pub mod data;
pub mod drawable;
pub mod file;
pub mod material;
pub mod pose;
pub mod present;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, TryRecvError};

use bevy::app::AppExit;
use bevy::prelude::*;
use bevy::render::primitives::Aabb;
use bevy::render::storage::ShaderStorageBuffer;
use sim_core::UnitCatalog;
use sim_types::UnitTypeId;

use crate::bubble_look::{BubbleLook, STILL_LOOKS_BUFFER};
use crate::flipbook_clock::FLIPBOOK_CLOCK_BUFFER;
use crate::{CatalogResource, ResolvedAssetsRoot};
use data::{ModelRow, ModelStyle, UnitModelsData};
use file::{ModelFile, ModelFileError};
use material::{UnitModelMaterial, UnitRingMaterial};

/// A failure to load the models of the 3D look.
#[derive(Debug, thiserror::Error)]
pub enum UnitModelsError {
    /// A file could not be read.
    #[error("cannot read the unit models' {path}: {source}")]
    Read {
        /// Exact attempted runtime path.
        path: PathBuf,
        /// Operating-system failure.
        source: std::io::Error,
    },
    /// The data does not match its schema.
    #[error("invalid unit models syntax: {0}")]
    Parse(#[from] ron::error::SpannedError),
    /// The data states a format version this client does not read.
    #[error("unit models format version {0} is not {version}", version = data::FORMAT_VERSION)]
    Version(u32),
    /// A value is not finite or outside its range.
    #[error("unit models: {name} = {value} is outside {min}..={max}")]
    Range {
        /// The value's schema name, behind its unit's.
        name: String,
        /// The authored value.
        value: f32,
        /// Least value allowed.
        min: f32,
        /// Greatest value allowed.
        max: f32,
    },
    /// The data names a unit the catalog does not have.
    #[error("unit models: the catalog has no unit '{0}'")]
    UnknownUnit(String),
    /// A model file is malformed.
    #[error("unit model {path}: {source}")]
    Model {
        /// The model's runtime path.
        path: PathBuf,
        /// What is wrong with it.
        source: ModelFileError,
    },
    /// A model's colour atlas does not decode.
    #[error("unit model atlas {path}: {source}")]
    Atlas {
        /// The atlas's runtime path.
        path: PathBuf,
        /// The decoder's failure.
        source: image::ImageError,
    },
    /// The thread that loads the models could not be started.
    #[error("cannot start loading the unit models: {0}")]
    Thread(std::io::Error),
    /// The thread that loads the models ended without a result.
    #[error("loading the unit models was broken off")]
    Lost,
}

/// One loaded model: what every unit that wears it shares.
#[derive(Debug, Clone)]
pub struct UnitModel {
    /// Its mesh, in metres with the feet at the origin, `+X` ahead and `+Y` up.
    pub mesh: Handle<Mesh>,
    /// Its material: atlas, poses and grading.
    pub material: Handle<UnitModelMaterial>,
    /// The same, drawn faintly where the terrain covers the unit.
    pub covered: Handle<UnitModelMaterial>,
    /// A box every pose stays in, in metres.
    pub bounds: Aabb,
    /// Its size and the timing of its clips.
    pub row: ModelRow,
    /// How its clips lie in its poses.
    pub clips: pose::ModelClips,
}

/// What the loading thread made of one model, before it is in the asset stores.
struct ReadModel {
    mesh: Mesh,
    poses: ShaderStorageBuffer,
    atlas: Image,
    joints: f32,
    bounds: Aabb,
    row: ModelRow,
    clips: pose::ModelClips,
}

impl ReadModel {
    /// Reads the model of `row` under `root`.
    fn read(root: &Path, row: &ModelRow) -> Result<Self, UnitModelsError> {
        let read = |extension: &str| {
            let path = root.join(format!("{}.{extension}", row.media));
            match std::fs::read(&path) {
                Ok(bytes) => Ok((path, bytes)),
                Err(source) => Err(UnitModelsError::Read { path, source }),
            }
        };
        let (path, bytes) = read("unitmodel")?;
        let model =
            ModelFile::parse(&bytes).map_err(|source| UnitModelsError::Model { path, source })?;
        let (path, bytes) = read("png")?;
        let atlas = image::load_from_memory(&bytes)
            .map_err(|source| UnitModelsError::Atlas { path, source })?;
        Ok(Self {
            mesh: model.mesh(),
            poses: model.pose_buffer(),
            atlas: material::atlas_image(atlas.to_rgba8()),
            joints: model.joints(),
            bounds: model.bounds(),
            row: row.clone(),
            clips: model.clips,
        })
    }
}

/// What the loading thread read: the look's parameters and the models by the slug of their unit.
struct ReadModels {
    style: ModelStyle,
    models: BTreeMap<String, ReadModel>,
}

impl ReadModels {
    /// Reads the data under `root` and every model it names.
    ///
    /// # Errors
    /// The first [`UnitModelsError`] met.
    fn read(root: &Path) -> Result<Self, UnitModelsError> {
        let data = UnitModelsData::load(root)?;
        let mut models = BTreeMap::new();
        for (slug, row) in &data.models {
            models.insert(slug.clone(), ReadModel::read(root, row)?);
        }
        Ok(Self {
            style: data.style,
            models,
        })
    }
}

/// The models of the 3D look, once loaded.
#[derive(Resource, Debug, Clone)]
pub struct UnitModels {
    /// The look's own parameters.
    pub style: ModelStyle,
    /// The models by unit type.
    pub models: BTreeMap<UnitTypeId, UnitModel>,
    /// The quad every ring is drawn on.
    pub ring_mesh: Handle<Mesh>,
    /// The material every ring shares.
    pub ring: Handle<UnitRingMaterial>,
}

/// The asset stores the models are loaded into.
#[derive(bevy::ecs::system::SystemParam)]
struct ModelStores<'w> {
    meshes: ResMut<'w, Assets<Mesh>>,
    images: ResMut<'w, Assets<Image>>,
    buffers: ResMut<'w, Assets<ShaderStorageBuffer>>,
    materials: ResMut<'w, Assets<UnitModelMaterial>>,
    rings: ResMut<'w, Assets<UnitRingMaterial>>,
}

impl ModelStores<'_> {
    /// Stores what was `read`, for the units of `catalog`.
    ///
    /// # Errors
    /// [`UnitModelsError::UnknownUnit`]; what was stored before it is dropped.
    fn store(
        &mut self,
        read: ReadModels,
        catalog: &UnitCatalog,
    ) -> Result<UnitModels, UnitModelsError> {
        let mut models = BTreeMap::new();
        for (slug, model) in read.models {
            let Some(kind) = catalog.id_by_slug(&slug) else {
                return Err(UnitModelsError::UnknownUnit(slug));
            };
            models.insert(kind, self.model(model, &read.style));
        }
        Ok(UnitModels {
            models,
            ring_mesh: self.meshes.add(Plane3d::default().mesh().size(2.0, 2.0)),
            ring: self.rings.add(UnitRingMaterial {
                instances: material::MODEL_INSTANCES_BUFFER,
                look: read.style.ring.gpu(),
                cues: STILL_LOOKS_BUFFER,
                clock: FLIPBOOK_CLOCK_BUFFER,
            }),
            style: read.style,
        })
    }

    /// Stores one model.
    fn model(&mut self, model: ReadModel, style: &ModelStyle) -> UnitModel {
        let material = UnitModelMaterial {
            look: style.gpu(&model.row, model.joints),
            instances: material::MODEL_INSTANCES_BUFFER,
            poses: self.buffers.add(model.poses),
            atlas: self.images.add(model.atlas),
            covered: false,
            cues: STILL_LOOKS_BUFFER,
        };
        let covered = UnitModelMaterial {
            covered: true,
            ..material.clone()
        };
        UnitModel {
            mesh: self.meshes.add(model.mesh),
            material: self.materials.add(material),
            covered: self.materials.add(covered),
            bounds: model.bounds,
            row: model.row,
            clips: model.clips,
        }
    }
}

/// What the loading thread sends.
type ReadResult = Result<ReadModels, UnitModelsError>;

/// How far the loading of the models is.
#[derive(Default)]
enum ModelLoad {
    /// Nobody has worn the look yet.
    #[default]
    Unasked,
    /// A thread reads them.
    Reading(Receiver<ReadResult>),
    /// They are stored, or the app ends with the reason they are not.
    Over,
}

/// Starts the thread that reads the models under `root`.
fn start_reading(root: &Path) -> Result<Receiver<ReadResult>, UnitModelsError> {
    let (done, read): (Sender<ReadResult>, _) = std::sync::mpsc::channel();
    let root = root.to_owned();
    std::thread::Builder::new()
        .name("unit models".into())
        .spawn(move || {
            // Without a receiver the client is closing.
            let _ = done.send(ReadModels::read(&root));
        })
        .map_err(UnitModelsError::Thread)?;
    Ok(read)
}

/// Loads the models the first time the look is worn and the catalog is there: a thread reads them, and
/// the frame it is done in stores them. A failure is logged and ends the app with an error.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn load_unit_models(
    mut commands: Commands<'_, '_>,
    root: Res<'_, ResolvedAssetsRoot>,
    catalog: Option<Res<'_, CatalogResource>>,
    mut stores: ModelStores<'_>,
    mut exit: EventWriter<'_, AppExit>,
    mut load: Local<'_, ModelLoad>,
) {
    let Some(catalog) = catalog else {
        return;
    };
    let step = match &*load {
        ModelLoad::Unasked => start_reading(root.as_path()).map(ModelLoad::Reading),
        ModelLoad::Reading(read) => match read.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(UnitModelsError::Lost),
            Ok(read) => read
                .and_then(|read| stores.store(read, &catalog.0))
                .map(|models| {
                    commands.insert_resource(models);
                    ModelLoad::Over
                }),
        },
        ModelLoad::Over => return,
    };
    *load = step.unwrap_or_else(|error| {
        error!("{error}");
        exit.send(AppExit::error());
        ModelLoad::Over
    });
}

/// Registers the 3D look: its materials and its scene.
pub struct UnitModelsPlugin;

impl Plugin for UnitModelsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((material::UnitModelMaterialPlugin, UnitModelsScenePlugin));
    }
}

/// Registers the loading of the models and the systems that present them, without what draws them:
/// an app without a renderer adds it alone.
pub struct UnitModelsScenePlugin;

impl Plugin for UnitModelsScenePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<present::ModelInstances>()
            .add_systems(
                First,
                load_unit_models.run_if(
                    resource_exists_and_equals(BubbleLook::Models)
                        .and(not(resource_exists::<UnitModels>)),
                ),
            )
            .add_systems(
                Update,
                (present::dress_units, present::pose_models)
                    .chain()
                    .run_if(resource_exists::<UnitModels>)
                    .after(crate::effects::stance::present_stances)
                    .in_set(crate::battle_pipeline::BattleSet::Present),
            );
    }
}
