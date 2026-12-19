//! Creep on the battle terrain (plan `2026-12-02-creep` D-11, §4, §5, WP8; plan
//! `2026-12-16-per-faction-creep` D-5).
//!
//! # Responsibility
//! Draws creep as a real ground material: the terrain shader (`assets/shaders/creep.wgsl`,
//! imported by `terrain.wgsl`) composes a procedural organic film (domain-warped veins, a normal
//! from the pattern's relief, a lumpy rim, a slow emissive pulse and a subsurface tint) into the
//! ground's albedo, normal and roughness **before lighting**, wherever the per-cell coverage
//! texture says creep. The looks are data, `assets/catalog/creep_look.ron` ([`look`]), and each
//! faction's creep is drawn with its own look: one coverage layer per look, each layer's look an
//! entry of the terrain's look buffer ([`CREEP_LOOKS_BUFFER`]). The minimap tints its creep cells
//! from the same texture with each look's tint (`minimap.wgsl`).
//!
//! # How it fits
//! ```text
//! Startup              load_creep_looks: the looks resolved against the catalog's factions
//!                      and written into the look buffer, or the app ends with the error
//! PreparePresentation  refresh_creep_coverage, after refresh_battle_fog: the coverage's
//!                      targets from the creep bits of each layer, and one frame of its blend
//! ExtractSchedule      upload::extract_creep_coverage: the changed rows, when the generation moved
//! Render               upload::upload_creep_coverage (PrepareResources): written in place
//! ```
//! In a battle presented to a player the bits are the creep the viewer knows, split by faction
//! ([`BattleFog::creep_by_faction`]): remembered creep in fog stays drawn in the look it had when
//! last seen, and the fog of war, applied after lighting, dims it like the ground under it (fog
//! plan D-9). In the sandbox, which shows the truth, they are the world's creep split by its
//! attribution. The battle's terrain sets
//! [`OVERLAY_FLAG_CREEP`](crate::terrain::OVERLAY_FLAG_CREEP) when the looks are loaded
//! (`runtime_battle::manage_battle_scene`); the editor's terrain never does.
//!
//! # Invariants
//! - A look that fails to load, a faction that spreads creep with no look, and a look name the
//!   file lacks are never replaced by defaults: the app ends with the error (charter §1.2).
//! - Creep of a faction without a layer (a catalog edited in memory after start-up) is drawn in
//!   no layer and reported once per faction; it is never drawn in another faction's look.
//! - Nothing here writes the simulation; the coverage reads the fog's copy of the view, or the
//!   sandbox's world, and nothing else.
//! - After the first refresh of a battle, refreshing, blending and uploading allocate nothing.

pub mod look;
pub mod upload;

use bevy::prelude::*;
use bevy::render::storage::ShaderStorageBuffer;
use sim_types::FactionId;

use crate::battle_pipeline::creep_coverage::{CreepCoverage, FactionBits};
use crate::battle_pipeline::fog::BattleFog;
use crate::battle_pipeline::session::BattleSession;
use crate::battle_pipeline::BattleSet;
pub use crate::terrain::CREEP_LOOKS_BUFFER;
use crate::{CatalogResource, ResolvedAssetsRoot};
use look::CreepLooks;

/// Registers the creep looks, coverage and upload. Added by
/// [`ClientAppPlugin`](crate::ClientAppPlugin) after the HUD, for every battle profile.
pub struct CreepPlugin;

impl Plugin for CreepPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CreepCoverage>()
            .add_systems(Startup, load_creep_looks)
            .add_systems(
                Update,
                refresh_creep_coverage
                    .after(crate::battle_hud::fog::refresh_battle_fog)
                    .in_set(BattleSet::PreparePresentation),
            );
        upload::build_upload(app);
    }
}

/// Loads the looks from the runtime assets root, resolves them against the catalog's factions
/// and writes them into the terrain's look buffer ([`CREEP_LOOKS_BUFFER`]), or logs why that
/// failed and ends the app with an error: creep is never drawn from substitute values. Logs the
/// file's looks no faction names, once.
pub fn load_creep_looks(
    mut commands: Commands<'_, '_>,
    (root, catalog): (
        Option<Res<'_, ResolvedAssetsRoot>>,
        Option<Res<'_, CatalogResource>>,
    ),
    buffers: Option<ResMut<'_, Assets<ShaderStorageBuffer>>>,
    mut exit: EventWriter<'_, AppExit>,
) {
    let (Some(root), Some(catalog)) = (root, catalog) else {
        return;
    };
    match CreepLooks::load(root.as_path(), &catalog) {
        Ok(looks) => {
            if !looks.unused().is_empty() {
                info!(
                    "Creep looks no faction names (staged art): {}",
                    looks.unused().join(", ")
                );
            }
            if let Some(buffer) =
                buffers.and_then(|buffers| buffers.into_inner().get_mut(CREEP_LOOKS_BUFFER.id()))
            {
                buffer.set_data(looks.params());
            }
            commands.insert_resource(looks);
        }
        Err(error) => {
            error!("Creep presentation failed: {error}");
            exit.send(AppExit::error());
        }
    }
}

/// Brings the [`CreepCoverage`] up to date with the creep bits of each look layer, then moves
/// its shown bytes one frame of `Time<Virtual>` along the looks' blend.
///
/// The bits are the viewer's known creep split by faction when a [`BattleFog`] exists (a battle
/// presented to a player), re-read when the fog was refilled; otherwise (the sandbox) the
/// world's true creep split by its attribution, re-read on a new tick. One comparison on a frame
/// with neither, and one flag test when nothing blends; with the clock paused the shown bytes
/// hold still. Creep of a faction with no layer is reported once per faction.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn refresh_creep_coverage(
    session: Res<'_, BattleSession>,
    fog: Option<Res<'_, BattleFog>>,
    looks: Option<Res<'_, CreepLooks>>,
    time: Res<'_, Time<Virtual>>,
    mut coverage: ResMut<'_, CreepCoverage>,
    mut reported: Local<'_, Vec<FactionId>>,
) {
    let Some(looks) = looks else {
        return;
    };
    let generation = session.commands.generation();
    let world = session.world();
    let size = world.map(|world| UVec2::new(world.map.width(), world.map.height()));
    let layers = looks.layers().len();
    let layer_of = |faction| looks.layer_of(faction);
    // Marked changed only when a shown byte may have changed, which the generation announces;
    // the upload reads the generation, not Bevy's change detection.
    let coverage = coverage.bypass_change_detection();
    let unmapped = match (fog.as_deref(), world) {
        (Some(fog), _) => {
            let bits = FactionBits::concatenated(
                fog.creep_faction_ids(),
                fog.creep_by_faction(),
                layer_of,
            );
            if coverage.refresh(generation, size, fog.refills(), (layers, &bits)) {
                bits.unmapped()
            } else {
                None
            }
        }
        (None, Some(world)) => {
            let bits = FactionBits::paired(world.creep().attribution().factions(), layer_of);
            let stamp = u64::from(world.current_tick);
            if coverage.refresh(generation, size, stamp, (layers, &bits)) {
                bits.unmapped()
            } else {
                None
            }
        }
        (None, None) => {
            coverage.refresh(generation, None, 0, (layers, &[][..]));
            None
        }
    };
    if let Some(faction) = unmapped.filter(|faction| !reported.contains(faction)) {
        error!(
            "Creep of faction {} is drawn in no look: no creep look resolves for it",
            faction.0
        );
        reported.push(faction);
    }
    coverage.ease(time.delta_secs(), looks.blend_seconds());
}
