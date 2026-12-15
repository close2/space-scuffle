//! A mode that changes its structure's footprint (plan `2026-12-15-swarm-playable` D-8, Q0175
//! (a)): 5.0.14's burrowed Creep Tumor takes `Footprint1x1Underground`, so its cell lets ground
//! units walk and keeps refusing building.
//!
//! # Responsibility
//! Owns the one switch of a footprint: [`note_mode_footprint`] finds, during the per-entity
//! upkeep, each living structure whose stance's footprint is due and still closed on the map,
//! and [`SimWorld::apply_mode_footprints`] opens those footprints (`GameMap::
//! open_structure_footprint`) and rebuilds the pathfinder's mesh and clearance once, as a
//! placement does.
//!
//! # How it fits
//! The upkeep phase (`upkeep.rs`) counts every channel down; the footprint is due at its time on
//! the channel's clock (`switch_clock.rs`): `footprint_ticks` of the entering channel when the
//! mode authors one, else the channel's end (the `Stats` end, Q0227 U-63), when the unit is
//! settled in the mode. Upkeep runs before the unit tasks and movement, so every ground reader
//! sees the open footprint on the tick it opens. The map's obstacle readers pass over an open
//! footprint (`PlacedStructure::blocks_ground`); its structure readers (targeting, reach,
//! placement, creep, knowledge) keep it.
//!
//! # Invariants
//! - A footprint opens at most once: validation allows a footprint only on a structure's mode
//!   with no leave path (`catalog/modes.rs`), so nothing closes it again but the structure's
//!   removal, which restores its cells' prior flags.
//! - The switch reads only hashed state (the stance, the channel's remaining ticks, the owner's
//!   research, the map) and the catalog; it keeps no state of its own, and the scratch list is
//!   refilled every tick in entity order.
//! - No rule names a structure: the footprint and its time are the mode's data.

use crate::catalog::UnitArchetype;
use crate::entity::Entity;
use crate::world::stance_motion::StanceResearch;
use crate::world::switch_clock::switch_clock;
use crate::SimWorld;
use sim_map::SimMap;
use sim_types::{EntityId, UnitModeSpec};

/// Whether `mode` changes its structure's footprint.
const fn opens_footprint(mode: &UnitModeSpec) -> bool {
    mode.footprint.is_some()
}

/// Notes `entity` (of archetype `arch`, timed by its owner's `research`) in `opening` when its
/// footprint is due now and still closed on `map`: it lives, it is a placed structure whose
/// footprint is not open, and either it is settled in a mode that changes its footprint, or a
/// channel entering such a mode has completed the mode's `footprint_ticks` (read after this
/// tick's countdown, so a channel completing `t` ticks of its fixed length opens on that tick).
// PERFORMANCE RATIONALE:
// Why: Upkeep visits every living entity every tick; almost no archetype has a mode that changes
// its footprint, and a settled open structure stays in its mode for its whole life.
// What: The archetype's modes are scanned first (most have none); the map lookup, which ends the
//   test for an already open footprint, comes after the stance tests.
// Trade-off: The order follows cost rather than the reading order of the rule.
pub(crate) fn note_mode_footprint(
    entity: &Entity,
    arch: &UnitArchetype,
    research: StanceResearch<'_>,
    map: &SimMap,
    opening: &mut Vec<EntityId>,
) {
    if !entity.is_alive() || !arch.modes.iter().any(opens_footprint) {
        return;
    }
    let settled = entity
        .active_mode
        .as_deref()
        .and_then(|name| arch.get_mode(name))
        .is_some_and(opens_footprint);
    let due = settled
        || switch_clock(entity, arch, research).is_some_and(|clock| {
            clock.destination().is_some_and(opens_footprint)
                && clock
                    .mode
                    .footprint_ticks
                    .is_some_and(|ticks| clock.completed >= i32::from(ticks))
        });
    if due
        && map
            .structures()
            .get(&entity.id)
            .is_some_and(sim_map::PlacedStructure::blocks_ground)
    {
        opening.push(entity.id);
    }
}

impl SimWorld {
    /// Opens the footprint of every structure in `opening` (noted by [`note_mode_footprint`] this
    /// tick, in entity order) and, when any opened, rebuilds the pathfinder's mesh and clearance
    /// once, stepping `nav_version` as a placement does (plan `2026-12-15-swarm-playable` D-8).
    /// Each listed structure is placed (the note checked it), so a refusal is a broken invariant
    /// and is reported, not skipped.
    pub(crate) fn apply_mode_footprints(&mut self, opening: &[EntityId]) {
        let mut opened = false;
        for &id in opening {
            match self.map.open_structure_footprint(id) {
                Ok(changed) => opened |= changed,
                Err(_) => self.report_movement_invariant(
                    crate::movement::MovementInvariant::InvalidState {
                        entity: id,
                        reason: "a structure due to open its footprint is not on the map",
                    },
                ),
            }
        }
        if opened {
            self.pathfinder.recompute_clearance(&self.map);
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::note_mode_footprint;
    use crate::world::stance_motion::StanceResearch;
    use sim_map::{CliffLevel, GameMap, MapCell};
    use sim_types::{AbilityEffectSpec, ModeFootprint, PlayerId};

    /// The shipped structure whose stance opens its footprint, found by capability, with the
    /// index of the ability that enters that stance.
    fn opener(world: &crate::SimWorld) -> (sim_types::UnitTypeId, u8) {
        world
            .catalog
            .archetypes()
            .find_map(|arch| {
                arch.abilities
                    .iter()
                    .enumerate()
                    .find_map(|(index, ability)| {
                        let AbilityEffectSpec::SwitchMode { mode_name } = &ability.effect else {
                            return None;
                        };
                        let mode = arch.get_mode(mode_name)?;
                        (mode.footprint == Some(ModeFootprint::Underground))
                            .then_some((arch.unit_type_id, u8::try_from(index).ok()?))
                    })
            })
            .expect("invariant: the shipped catalog has a stance that opens its footprint")
    }

    /// D-8: a structure channelling into a footprint-changing stance is noted on the tick its
    /// `footprint_ticks` completes and not one tick before; with no `footprint_ticks` it is noted
    /// only once settled; an open footprint is never noted again.
    #[test]
    fn a_footprint_is_due_at_its_time_on_the_channel_clock() {
        let map = GameMap::new(16, 16, MapCell::default_ground(CliffLevel(0)))
            .expect("invariant: a flat map");
        let mut world = crate::test_support::world(map, 1);
        let (kind, index) = opener(&world);
        let id = world
            .spawn_structure(kind, PlayerId(0), 8, 8)
            .expect("placed on open ground");
        let mut arch = world.catalog.get(kind).expect("registered").clone();
        let mode_at = arch
            .modes
            .iter()
            .position(|mode| mode.footprint.is_some())
            .expect("the stance");
        let channel = arch.modes[mode_at].cast_ticks;
        let research = StanceResearch::new(&world.player_upgrades, &world.upgrade_catalog);
        let noted = |entity: &crate::Entity,
                     arch: &crate::catalog::UnitArchetype,
                     map: &sim_map::SimMap| {
            let mut opening = Vec::new();
            note_mode_footprint(entity, arch, research, map, &mut opening);
            opening == [id]
        };
        let mut entity = world.entities[&id].clone();
        entity.channeling_remaining_ticks = channel - 3;
        entity.pending_ability = Some((index, None, None));
        assert!(
            !noted(&entity, &arch, &world.map),
            "no footprint_ticks: due at the end"
        );
        arch.modes[mode_at].footprint_ticks = Some(3);
        assert!(noted(&entity, &arch, &world.map), "three ticks completed");
        entity.channeling_remaining_ticks = channel - 2;
        assert!(!noted(&entity, &arch, &world.map), "one tick before");
        arch.modes[mode_at].footprint_ticks = None;
        entity.channeling_remaining_ticks = 0;
        entity.pending_ability = None;
        entity.active_mode = Some(arch.modes[mode_at].mode_name.clone());
        assert!(noted(&entity, &arch, &world.map), "settled");
        world
            .map
            .open_structure_footprint(id)
            .expect("placed above");
        assert!(!noted(&entity, &arch, &world.map), "already open");
    }
}
