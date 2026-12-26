//! The viewer's own entities the simulation holds back: structures standing without power and
//! units still warping in.
//!
//! # Responsibility
//! - [`write_held_back`]: fills the HUD model's two lists, on each executed tick.
//! - [`report_power_losses`]: one feed line and one minimap ring when own structures lose power.
//!
//! # How it fits
//! `PlayerView` says neither for every entity (its `unpowered` is a warp gate's only, and a
//! warping unit has no cast or energy record), so both are read from the world, of the viewer's
//! own entities alone. The card, the queue column and the selection column read the lists.
//!
//! # Invariants
//! - Another player's entities are in neither list.
//! - A structure is reported once per loss: again only after it had power in between.
//! - Both lists are sorted by ID, and a refresh that changes nothing allocates nothing.

use std::fmt::Write;

use bevy::prelude::*;
use sim_core::SimWorld;
use sim_types::{EnergyView, EntityId, PlayerId, PlayerView, SimScalar};

use super::feed::{BattleFeed, FeedTone};
use super::model::HudModel;
use crate::battle_pipeline::commands::SessionGeneration;
use crate::battle_pipeline::session::BattleSession;
use crate::minimap::alerts::AlertLog;
use crate::minimap::style::MinimapStyle;

/// Rewrites `unpowered` with `viewer`'s structures standing without power and `arriving` with
/// its units still warping in, both by ID. A warping unit's energy, which `view` leaves out until
/// it has arrived, is added to `view.energies` in its place.
pub(super) fn write_held_back(
    world: &SimWorld,
    viewer: PlayerId,
    view: &mut PlayerView,
    unpowered: &mut Vec<EntityId>,
    arriving: &mut Vec<EntityId>,
) {
    unpowered.clear();
    arriving.clear();
    let own = world
        .entities
        .values()
        .filter(|entity| entity.owner == viewer && entity.is_alive());
    for entity in own {
        if world.is_unpowered(entity.id) {
            unpowered.push(entity.id);
        }
        if !entity.is_warping() {
            continue;
        }
        arriving.push(entity.id);
        let Ok(archetype) = world.catalog.get(entity.unit_type_id) else {
            continue;
        };
        if archetype.max_energy <= SimScalar::ZERO {
            continue;
        }
        if let Err(at) = view
            .energies
            .binary_search_by_key(&entity.id, |energy| energy.entity)
        {
            view.energies.insert(
                at,
                EnergyView {
                    entity: entity.id,
                    energy: entity.energy.0.to_num::<u32>(),
                    max_energy: archetype.max_energy.0.to_num::<u32>(),
                },
            );
        }
    }
}

/// The losses of power already said.
#[derive(Resource, Debug, Default)]
pub struct PowerLosses {
    generation: Option<SessionGeneration>,
    /// The structures without power at the latest report, by ID.
    told: Vec<EntityId>,
}

/// Says which of the viewer's structures lost power since the last report: one feed line, naming
/// the structure or counting them, and one ring on the minimap at the first. Says nothing once the
/// match is decided.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn report_power_losses(
    session: Res<'_, BattleSession>,
    model: Res<'_, HudModel>,
    style: Option<Res<'_, MinimapStyle>>,
    time: Res<'_, Time>,
    mut losses: ResMut<'_, PowerLosses>,
    mut feed: ResMut<'_, BattleFeed>,
    mut log: Option<ResMut<'_, AlertLog>>,
) {
    let generation = session.commands.generation();
    if losses.generation != generation {
        losses.generation = generation;
        losses.told.clear();
    }
    let (Some(world), Some(_)) = (session.world(), model.viewer) else {
        return;
    };
    if model.settled || losses.told == model.unpowered {
        return;
    }
    let mut lost = model
        .unpowered
        .iter()
        .filter(|id| losses.told.binary_search(id).is_err());
    let first = lost.next().and_then(|id| world.entities.get(id));
    let more = lost.count();
    losses.told.clear();
    losses.told.extend_from_slice(&model.unpowered);
    let Some(first) = first else {
        return;
    };
    let line = feed.begin_line(FeedTone::Notice, time.elapsed_secs());
    let _ = if more == 0 {
        let name = model.catalog.label(first.unit_type_id);
        write!(line, "{name} has no power")
    } else {
        write!(line, "{} structures have no power", more + 1)
    };
    if let (Some(style), Some(log)) = (style, log.as_deref_mut()) {
        let at = Vec2::new(first.position.x.to_f32(), first.position.y.to_f32());
        log.record_power_loss(&style.alerts, at, session.frames.presented().tick.0);
    }
}
