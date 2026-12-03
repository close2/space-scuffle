//! Creep on the battle terrain (plan `2026-12-02-creep` D-11, §4, §5, WP8).
//!
//! # Responsibility
//! Draws creep as a real ground material: the terrain shader (`assets/shaders/creep.wgsl`,
//! imported by `terrain.wgsl`) composes a procedural organic film (domain-warped veins, a normal
//! from the pattern's relief, a lumpy rim, a slow emissive pulse and a subsurface tint) into the
//! ground's albedo, normal and roughness **before lighting**, wherever the per-cell coverage
//! texture says creep. The look is data, `assets/catalog/creep_look.ron` ([`look`]). The
//! minimap tints its creep cells from the same texture (`minimap.wgsl`).
//!
//! # How it fits
//! ```text
//! Startup              load_creep_look: the look, or the app ends with the error
//! PreparePresentation  refresh_creep_coverage, after refresh_battle_fog: the coverage's
//!                      targets from the creep bits, and one frame of its blend
//! ExtractSchedule      upload::extract_creep_coverage: the changed rows, when the generation moved
//! Render               upload::upload_creep_coverage (PrepareResources): written in place
//! ```
//! In a battle presented to a player the bits are the creep the viewer knows
//! ([`BattleFog::creep`]): remembered creep in fog stays drawn, and the fog of war, applied after
//! lighting, dims it like the ground under it (fog plan D-9). In the sandbox, which shows the
//! truth, they are the world's creep. The battle's terrain sets
//! [`OVERLAY_FLAG_CREEP`](crate::terrain::OVERLAY_FLAG_CREEP) when the look is loaded
//! (`runtime_battle::manage_battle_scene`); the editor's terrain never does.
//!
//! # Invariants
//! - A look that fails to load is never replaced by defaults: the app ends with the error
//!   (charter §1.2).
//! - Nothing here writes the simulation; the coverage reads the fog's copy of the view, or the
//!   sandbox's world, and nothing else.
//! - After the first refresh of a battle, refreshing, blending and uploading allocate nothing.

pub mod look;
pub mod upload;

use bevy::prelude::*;

use crate::battle_pipeline::creep_coverage::CreepCoverage;
use crate::battle_pipeline::fog::BattleFog;
use crate::battle_pipeline::session::BattleSession;
use crate::battle_pipeline::BattleSet;
use crate::ResolvedAssetsRoot;
use look::CreepLook;

/// Registers the creep look, coverage and upload. Added by
/// [`ClientAppPlugin`](crate::ClientAppPlugin) after the HUD, for every battle profile.
pub struct CreepPlugin;

impl Plugin for CreepPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CreepCoverage>()
            .add_systems(Startup, load_creep_look)
            .add_systems(
                Update,
                refresh_creep_coverage
                    .after(crate::battle_hud::fog::refresh_battle_fog)
                    .in_set(BattleSet::PreparePresentation),
            );
        upload::build_upload(app);
    }
}

/// Loads the look from the runtime assets root, or logs why it failed and ends the app with an
/// error: creep is never drawn from substitute values.
pub fn load_creep_look(
    mut commands: Commands<'_, '_>,
    root: Option<Res<'_, ResolvedAssetsRoot>>,
    mut exit: EventWriter<'_, AppExit>,
) {
    let Some(root) = root else {
        return;
    };
    match CreepLook::load(root.as_path()) {
        Ok(look) => commands.insert_resource(look),
        Err(error) => {
            error!("Creep presentation failed: {error}");
            exit.send(AppExit::error());
        }
    }
}

/// Brings the [`CreepCoverage`] up to date with the creep bits, then moves its shown bytes one
/// frame of `Time<Virtual>` along the look's blend.
///
/// The bits are the viewer's known creep when a [`BattleFog`] exists (a battle presented to a
/// player), re-read when the fog was refilled; otherwise (the sandbox) the world's true creep,
/// re-read on a new tick. One comparison on a frame with neither, and one flag test when nothing
/// blends; with the clock paused the shown bytes hold still.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn refresh_creep_coverage(
    session: Res<'_, BattleSession>,
    fog: Option<Res<'_, BattleFog>>,
    look: Option<Res<'_, CreepLook>>,
    time: Res<'_, Time<Virtual>>,
    mut coverage: ResMut<'_, CreepCoverage>,
) {
    let Some(look) = look else {
        return;
    };
    let generation = session.commands.generation();
    let world = session.world();
    let size = world.map(|world| UVec2::new(world.map.width(), world.map.height()));
    // Marked changed only when a shown byte may have changed, which the generation announces;
    // the upload reads the generation, not Bevy's change detection.
    let coverage = coverage.bypass_change_detection();
    match (fog.as_deref(), world) {
        (Some(fog), _) => coverage.refresh(generation, size, fog.refills(), fog.creep()),
        (None, Some(world)) => coverage.refresh(
            generation,
            size,
            u64::from(world.current_tick),
            world.creep().field().words(),
        ),
        (None, None) => coverage.refresh(generation, None, 0, &[]),
    };
    coverage.ease(time.delta_secs(), look.blend_seconds);
}
