//! The fog of war in the world view of a person playing one side (plan
//! `2026-12-02-fog-of-war-presentation` WP1, D-1 to D-3 and D-8; B-279).
//!
//! # Responsibility
//! Shades the ground by what the viewer knows of each cell: visible ground as it is, ground the
//! viewer saw and does not see now darkened, desaturated and veiled by a faint drifting smog
//! haze, and ground the viewer never saw near black (D-2). The look is data,
//! `assets/catalog/fog_of_war.ron` ([`look`]).
//!
//! # How it fits
//! ```text
//! Startup              load_fog_of_war_look: the look (also into the bubbles' look buffer),
//!                      or the app ends with the error
//! PreparePresentation  refresh_fog_field, after refresh_battle_fog: the field's targets, and
//!                      one frame of the fade of its shown levels (D-7)
//! ExtractSchedule      upload::extract_fog_field: the bytes, when their generation moved
//! Render               upload::upload_fog_field (PrepareResources): written in place
//! ```
//! [`BattleFog`] is the one reader of the viewer's `PlayerView`; the
//! [`FogField`] turns its cell states into one level per cell; the terrain samples the field
//! under [`OVERLAY_FLAG_FOG_OF_WAR`](crate::terrain::OVERLAY_FLAG_FOG_OF_WAR), which the battle's
//! terrain sets when the look is loaded (`runtime_battle::manage_battle_scene`).
//!
//! # Invariants
//! - Everything here exists only under
//!   [`BattleProfile::Player`](crate::battle_presentation::BattleProfile::Player): the sandbox, the
//!   editor and the headless check have no look, no field and no flag, and draw the ground as it
//!   is.
//! - Only the ground's darkness is soft (D-3): enemy units, events and decals keep the per-cell
//!   `Visible` test of [`BattleFog::sees`].
//! - A look that fails to load is never replaced by defaults: the app ends with the error
//!   (charter §1.2).

pub mod look;
pub mod upload;

use bevy::prelude::*;
use bevy::render::storage::ShaderStorageBuffer;

use crate::battle_pipeline::fog::BattleFog;
use crate::battle_pipeline::fog_field::FogField;
use crate::battle_pipeline::session::BattleSession;
use crate::battle_pipeline::BattleSet;
use crate::battle_presentation::BattleProfile;
use crate::bubble_shader::FOG_OF_WAR_LOOK_BUFFER;
use crate::ResolvedAssetsRoot;
use look::FogOfWarLook;

/// Registers the fog of war's look, field and upload. Added by
/// [`ClientAppPlugin`](crate::ClientAppPlugin) after the HUD; adds nothing at all unless the
/// battle is presented to a player.
pub struct FogOfWarPlugin;

impl Plugin for FogOfWarPlugin {
    fn build(&self, app: &mut App) {
        if app.world().get_resource::<BattleProfile>() != Some(&BattleProfile::Player) {
            return;
        }
        app.init_resource::<FogField>()
            .add_systems(Startup, load_fog_of_war_look)
            .add_systems(
                Update,
                refresh_fog_field
                    .after(crate::battle_hud::fog::refresh_battle_fog)
                    .in_set(BattleSet::PreparePresentation),
            );
        upload::build_upload(app);
    }
}

/// Loads the look from the runtime assets root, or logs why it failed and ends the app with an
/// error: the fog is never drawn from substitute values.
///
/// The loaded look is also written into the bubbles' shared look buffer
/// ([`FOG_OF_WAR_LOOK_BUFFER`]), which shades snapshot images in the fog (plan
/// `2026-12-02-fog-of-war-presentation` D-5). This runs at `Startup`, before any battle bubble
/// material is prepared, so every material binds the buffer with the look in it.
pub fn load_fog_of_war_look(
    mut commands: Commands<'_, '_>,
    root: Option<Res<'_, ResolvedAssetsRoot>>,
    buffers: Option<ResMut<'_, Assets<ShaderStorageBuffer>>>,
    mut exit: EventWriter<'_, AppExit>,
) {
    let Some(root) = root else {
        return;
    };
    match FogOfWarLook::load(root.as_path()) {
        Ok(look) => {
            if let Some(buffer) = buffers
                .and_then(|buffers| buffers.into_inner().get_mut(FOG_OF_WAR_LOOK_BUFFER.id()))
            {
                buffer.set_data(look.params());
            }
            commands.insert_resource(look);
        }
        Err(error) => {
            error!("Fog of war presentation failed: {error}");
            exit.send(AppExit::error());
        }
    }
}

/// Rebuilds the [`FogField`]'s targets from the [`BattleFog`] when the fog was refilled or
/// closed, the committed map changed size or the look changed, then moves its shown levels one
/// frame of `Time<Virtual>` along the look's fade (D-7). One comparison and one flag test on any
/// other frame; with the clock paused the shown levels hold still.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn refresh_fog_field(
    session: Res<'_, BattleSession>,
    fog: Res<'_, BattleFog>,
    look: Option<Res<'_, FogOfWarLook>>,
    time: Res<'_, Time<Virtual>>,
    mut field: ResMut<'_, FogField>,
) {
    let Some(look) = look else {
        return;
    };
    let size = session
        .world()
        .map(|world| UVec2::new(world.map.width(), world.map.height()));
    // Marked changed only when the targets change: the billboards and the snapshot images read
    // the targets, and the terrain and the minimap follow the shown levels by the generation.
    let rebuilt = field
        .bypass_change_detection()
        .refresh(&fog, size, look.levels());
    field
        .bypass_change_detection()
        .ease(time.delta_secs(), look.fade_seconds);
    if rebuilt {
        field.set_changed();
    }
}
