//! What the client does about a warp-in that is refused: the mode stays armed, as a refused
//! building placement's does, so the player's next click tries elsewhere and drops no selection.
//!
//! # Responsibility
//! Owns [`check_click`], which refuses on the click what the player already knows will be
//! refused, and [`rearm_refused_warp_in`] with its [`LastWarpIn`], which arms the mode again
//! when the simulation refuses the rest with its receipt.
//!
//! # How it fits
//! [`targeting_press`](super::targeting_press) asks [`check_click`] before it sends the order. A
//! refusal there goes the way of every refused click: the feed says it, no command is sent and
//! the mode is not touched. Power is asked of [`SimWorld::power_level_at`], the query the
//! simulation's admission makes, and sight is the viewer's own vision of the point's cell. Room
//! to stand there, the gates' charge and the bank are judged by the admission alone, whose
//! refusal arrives after the click has ended the mode; the system then arms it again.
//!
//! # Invariants
//! - [`check_click`] never refuses what the admission would accept of the same world.
//! - A refusal arms the mode at most once, and only while no mode is armed and the selection is
//!   the one the warp-in was armed for.
//! - Nothing here allocates unless the armed warp-in or its selection changed.

use bevy::math::Vec3;
use bevy::prelude::{Res, ResMut, Resource};
use sim_core::economy::GameCommandError;
use sim_core::production::WarpInAdmissionError;
use sim_core::SimWorld;
use sim_types::{EntityId, PlayerId, SimVec2, VisibilityState};

use super::command_mode::CommandMode;
use super::context_order::sim_point;
use super::BattleSelection;
use crate::battle_pipeline::commands::{SessionGeneration, SubmissionError, SubmissionSequence};
use crate::battle_pipeline::driver::{AdmissionOutcome, CommandNotice};
use crate::battle_pipeline::session::BattleSession;
use crate::battle_presentation::BattlePresentation;

/// Refuses a left click at `ground`, a Bevy world point, that `owner` knows cannot warp in what
/// `mode` aims with the gates in `selection`. Every other mode passes.
///
/// # Errors
/// [`SubmissionError::WarpInRefused`] with the admission's own reason: `NoPower` when no selected
/// gate that warps the unit in has its network's field there, `NotVisible` when the owner does
/// not see the point.
pub(super) fn check_click(
    mode: CommandMode,
    world: &SimWorld,
    owner: PlayerId,
    selection: &[EntityId],
    ground: Vec3,
) -> Result<(), SubmissionError> {
    let CommandMode::WarpIn(product) = mode else {
        return Ok(());
    };
    let point = sim_point(ground);
    let mut networks = selection
        .iter()
        .filter_map(|id| world.entities.get(id))
        .filter(|gate| gate.owner == owner && gate.is_completed)
        .filter_map(|gate| world.catalog.get(gate.unit_type_id).ok())
        .filter_map(|gate| gate.capabilities.warp_train.as_ref())
        .filter(|spec| spec.product(product).is_some())
        .map(|spec| spec.network)
        .peekable();
    let refused = |reason| Err(SubmissionError::WarpInRefused(reason));
    // With no gate at all the submission itself says why.
    if networks.peek().is_some()
        && !networks.any(|network| world.power_level_at(owner, network, point) > 0)
    {
        return refused(WarpInAdmissionError::NoPower);
    }
    if !sees(world, owner, point) {
        return refused(WarpInAdmissionError::NotVisible);
    }
    Ok(())
}

/// Whether `owner` sees the cell under `point` (world units); a player with no vision of its own
/// sees everything.
fn sees(world: &SimWorld, owner: PlayerId, point: SimVec2) -> bool {
    world.vision_maps.get(owner).is_none_or(|vision| {
        world
            .map
            .world_to_cell(point)
            .is_ok_and(|(x, y)| vision.visibility_at(x, y) == VisibilityState::Visible)
    })
}

/// The warp-in armed last and the selection it was armed for.
#[derive(Resource, Debug, Default)]
pub struct LastWarpIn {
    mode: CommandMode,
    selection: Vec<EntityId>,
    /// The latest refusal answered. A notice outlives the frame when no tick driver ran, and
    /// must not arm the mode again after the player has left it.
    answered: Option<(SessionGeneration, SubmissionSequence)>,
}

/// The latest of `notices` that refuses a warp-in of `owner`'s.
fn latest_refused_warp_in(
    notices: &[CommandNotice],
    owner: PlayerId,
) -> Option<(SessionGeneration, SubmissionSequence)> {
    notices
        .iter()
        .rev()
        .find(|notice| {
            matches!(
                &notice.outcome,
                AdmissionOutcome::Game(outcome)
                    if outcome.player == owner
                        && matches!(outcome.result, Err(GameCommandError::WarpIn(_)))
            )
        })
        .map(|notice| (notice.generation, notice.sequence))
}

/// Arms the warp-in again when the simulation has refused one, before this frame's clicks are
/// read. A mode armed meanwhile and a changed selection are left as they are.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn rearm_refused_warp_in(
    session: Res<'_, BattleSession>,
    presentation: Res<'_, BattlePresentation>,
    selection: Res<'_, BattleSelection>,
    mut mode: ResMut<'_, CommandMode>,
    mut last: ResMut<'_, LastWarpIn>,
) {
    let refused = presentation
        .controlled
        .and_then(|owner| latest_refused_warp_in(&session.notices, owner))
        .filter(|refusal| last.answered != Some(*refusal));
    if refused.is_some() {
        last.answered = refused;
    }
    match *mode {
        CommandMode::WarpIn(_) => {
            if last.mode != *mode || last.selection != selection.ids() {
                last.mode = *mode;
                last.selection.clear();
                last.selection.extend_from_slice(selection.ids());
            }
        }
        CommandMode::Normal if refused.is_some() && last.selection == selection.ids() => {
            *mode = last.mode;
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_map::{CliffLevel, GameMap, MapCell};
    use sim_types::{PlayerCommand, SimScalar, Tick, TickBundle, UnitOrder, UnitTypeId};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    const ME: PlayerId = PlayerId(0);
    const SIDE: u32 = 64;

    /// A flat world with a gate at a power source, both of catalog archetypes chosen by
    /// capability, after one tick that derives power and vision. `sight` overrides how far the
    /// two see, world units. Returns the world, the gate and a product it warps in at once.
    fn gate_world(
        sight: Option<i32>,
    ) -> Result<(SimWorld, EntityId, UnitTypeId), Box<dyn std::error::Error>> {
        let cells = vec![MapCell::default_ground(CliffLevel(0)); (SIDE * SIDE) as usize];
        let map = GameMap::from_cells(SIDE, SIDE, cells, Vec::new(), Vec::new())?;
        let mut world = sim_fixtures::world(map, 7);
        let (gate, network, product) = world
            .catalog
            .archetypes()
            .find_map(|gate| {
                let spec = gate.capabilities.warp_train.as_ref()?;
                let product = spec.products.iter().find(|product| {
                    world
                        .catalog
                        .get(product.unit)
                        .is_ok_and(|arch| arch.requires_structures.is_empty())
                })?;
                Some((gate.unit_type_id, spec.network, product.unit))
            })
            .ok_or("a gate with a product that needs no structure")?;
        let source = world
            .catalog
            .archetypes()
            .find(|arch| {
                arch.capabilities
                    .power_sources
                    .iter()
                    .any(|source| source.network == network && !source.only_while_morphing)
            })
            .ok_or("a power source")?
            .unit_type_id;
        if let Some(sight) = sight {
            for archetype in [gate, source] {
                world.catalog.get_mut(archetype)?.sight_radius = SimScalar::from_i32(sight);
            }
        }
        world.spawn_structure(source, ME, 20, 20)?;
        let gate = world.spawn_structure(gate, ME, 24, 20)?;
        world.step(&TickBundle {
            tick: Tick(0),
            commands: Vec::new(),
            state_checksum: None,
        });
        Ok((world, gate, product))
    }

    /// What the simulation's admission says of the same warp-in.
    fn admission(
        world: &mut SimWorld,
        gate: EntityId,
        product: UnitTypeId,
        ground: Vec3,
    ) -> Option<GameCommandError> {
        world.step(&TickBundle {
            tick: Tick(world.current_tick),
            commands: vec![PlayerCommand {
                player_id: ME,
                entities: vec![gate],
                order: UnitOrder::WarpIn {
                    product,
                    point: sim_point(ground),
                },
                queue: false,
            }],
            state_checksum: None,
        });
        let outcome = world.drain_game_command_outcomes().next()?;
        outcome.result.err()
    }

    /// The click refuses a point outside every field with the admission's own reason, passes one
    /// inside, and judges no other mode.
    #[test]
    fn a_click_outside_the_power_field_is_refused_as_the_admission_refuses_it() -> TestResult {
        let (mut world, gate, product) = gate_world(None)?;
        let mode = CommandMode::WarpIn(product);
        let powered = Vec3::new(22.0, 0.0, 26.0);
        let unpowered = Vec3::new(50.0, 0.0, 50.0);
        assert_eq!(check_click(mode, &world, ME, &[gate], powered), Ok(()));
        assert_eq!(
            check_click(mode, &world, ME, &[gate], unpowered),
            Err(SubmissionError::WarpInRefused(
                WarpInAdmissionError::NoPower
            ))
        );
        assert_eq!(
            check_click(CommandMode::AttackMove, &world, ME, &[gate], unpowered),
            Ok(())
        );
        assert_eq!(
            admission(&mut world, gate, product, unpowered),
            Some(WarpInAdmissionError::NoPower.into())
        );
        Ok(())
    }

    /// A powered point the player does not see is refused as the admission refuses it.
    #[test]
    fn a_click_on_unseen_ground_is_refused_as_the_admission_refuses_it() -> TestResult {
        let (mut world, gate, product) = gate_world(Some(1))?;
        let mode = CommandMode::WarpIn(product);
        let unseen = Vec3::new(21.5, 0.0, 26.5);
        assert_eq!(
            check_click(mode, &world, ME, &[gate], unseen),
            Err(SubmissionError::WarpInRefused(
                WarpInAdmissionError::NotVisible
            ))
        );
        assert_eq!(
            admission(&mut world, gate, product, unseen),
            Some(WarpInAdmissionError::NotVisible.into())
        );
        Ok(())
    }
}
