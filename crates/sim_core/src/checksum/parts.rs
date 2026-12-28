//! The world's checksum taken apart: one digest for each part of the state it covers.
//!
//! # Responsibility
//! When two machines' worlds differ, their checksums only say that they do. [`part_checksums`]
//! says where: in the units, the economy, the random numbers and so on. It is called once, when a
//! network match has come apart, and never within a tick.
//!
//! # Invariants
//! - Together the parts cover what [`super::compute_simulation_checksum`] covers. Whatever that one
//!   comes to hash belongs here too.
//! - Digests of one part are comparable between equal builds only, as checksums are.

use super::encoding::{Canonical, Encoder};
use super::{encode_convex_bevels, encode_diagonal_cuts};
use crate::world::SimWorld;

/// A part's name and what it covers.
type Part = (&'static str, fn(&SimWorld, &mut Encoder));

const PARTS: [Part; 14] = [
    ("clock and ids", |world, encoder| {
        world.current_tick.encode(encoder);
        world.next_entity_id.encode(encoder);
        world.next_projectile_id.encode(encoder);
        world.next_boarding_seq.encode(encoder);
        world.vision_aware_pathfinding.encode(encoder);
    }),
    ("random numbers", |world, encoder| {
        world.rng_seed.encode(encoder);
        world.rng.get_seed().as_slice().encode(encoder);
        world.rng.get_stream().encode(encoder);
        world.rng.get_word_pos().encode(encoder);
    }),
    ("units and structures", |world, encoder| {
        world.entities.encode(encoder);
    }),
    ("projectiles", |world, encoder| {
        world.projectiles.encode(encoder);
    }),
    ("economy", |world, encoder| {
        world.player_resources.as_slice().encode(encoder);
        world.map.resources().encode(encoder);
        world.resource_lines.release_ticks().encode(encoder);
    }),
    ("upgrades and result", |world, encoder| {
        world.player_upgrades.as_slice().encode(encoder);
        world.match_state.encode(encoder);
    }),
    ("effects", |world, encoder| world.effects.encode(encoder)),
    ("group routes", |world, encoder| {
        world.next_route_group.encode(encoder);
        world.route_groups.encode(encoder);
    }),
    ("turret targets", |world, encoder| {
        let entries = world.tracked_targets.entries();
        encoder.length(entries.len());
        for (unit, enemy) in entries {
            unit.encode(encoder);
            enemy.encode(encoder);
        }
    }),
    ("death spawns", |world, encoder| {
        world.pending_death_spawns.encode(encoder);
    }),
    ("creep", |world, encoder| world.creep.encode(encoder)),
    ("map", |world, encoder| {
        world.map.width().encode(encoder);
        world.map.height().encode(encoder);
        world.map.cells().encode(encoder);
        world.map.structures().encode(encoder);
        world.map.watchtowers().encode(encoder);
    }),
    ("sight", |world, encoder| {
        for vision in &world.vision_maps {
            vision.width().encode(encoder);
            vision.height().encode(encoder);
            vision.states().encode(encoder);
            vision.visible_counter().encode(encoder);
            vision.detector_counter().encode(encoder);
        }
        world.known_blocked_cells.as_slice().encode(encoder);
        world.known_unbuildable_cells.as_slice().encode(encoder);
    }),
    ("navigation", |world, encoder| {
        encode_diagonal_cuts(world, encoder);
        encode_convex_bevels(world, encoder);
        world.pathfinder.nav_version().encode(encoder);
        let (clearance, static_clearance) = world.pathfinder.clearance_grids();
        encoder.paired_grids(clearance, static_clearance);
    }),
];

/// The name and the digest of every part of `world`, always in the same order.
///
/// It costs about as much as one checksum and changes nothing.
#[must_use]
pub fn part_checksums(world: &SimWorld) -> Vec<(&'static str, u64)> {
    let digest = |(name, encode): Part| {
        let mut encoder = Encoder::new(name);
        encode(world, &mut encoder);
        (name, encoder.finish())
    };
    PARTS.map(digest).to_vec()
}
