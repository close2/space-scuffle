//! The attack dash: a speed burst an attack order triggers by itself (`StarCraft` II's Charge).
//!
//! # Responsibility
//! Starts the dash of every unit whose archetype carries
//! [`sim_types::ArchetypeCapabilities::attack_dash`] once its trigger window holds (plan
//! `2026-11-05-sc2-deviation-fixes` work package 13c, bug B-43). The dash itself is an
//! [`crate::entity::ActiveBuff`] ([`crate::entity::ATTACK_DASH_BUFF_ID`]), so movement reads it
//! like any other speed buff; upkeep runs its duration and cooldown out, and the weapon phase
//! ends it when the unit's weapon starts a swing ([`crate::entity::Entity::end_attack_dash`]).
//!
//! # How it fits
//! The tick runs this between target acquisition (which sets the attack order an acquired
//! target produces) and movement, so a dash speeds up the very tick it starts.
//!
//! # The rule, from the game data
//! `SC2GameData` `5444e12f13`, chain `core → liberty → swarm → void → voidmulti`:
//! - `Charge` is an autocast augment of the `attack` command, on by default (`AutoCastOn`) and
//!   switched by the player (`AutoCast`; the unit's `AttackDash` autocast, plan
//!   `2026-12-07-autocast-toggle` D-4), with a 10 Normal s cooldown and the autocast validator
//!   `CasterNotHoldingPosition` (`liberty` AbilData:3825-3834); its autocast filters admit only
//!   visible enemies (`core` AbilData:146, `Visible;Player,Ally`).
//! - Its effect applies `Charging` to the caster when the attack order's target is farther than
//!   0.6 (`ChargeMinTriggerDistance`, `liberty` ValidatorData:183-190) and nearer than 4
//!   (`ChargeMaxDistance`, :1697-1704) (`liberty` EffectData:2062-2068).
//! - `Charging` lasts 3.5 Normal s, multiplies speed by 2.2, and is removed once the weapon
//!   fires (`liberty` BehaviorData:967-975, ValidatorData:3007-3011).
//!
//! What the data name but do not define, the owner's engine notes on Q0071 settle:
//! - the 0.6 is measured edge to edge ([`AttackDashSpec::min_gap`]), as weapon ranges are;
//! - the autocast looks on every tick of the attack order, until the window holds;
//! - the 4 (`Pathing 1`) is the ground path distance. Here the straight line between the
//!   centres is that path wherever a disc of half the dasher's radius sweeps it freely
//!   ([`LINE_WIDTH`]), to the target's centre or, where no disc fits there (a structure, a unit
//!   against a wall), as far as the target's body. Where terrain or a structure bars the line
//!   there is no dash, whatever the length of the way round: the dasher dashes once it has
//!   walked to where the line is open. (The units' own routes are cost fields, which count the
//!   nearness of walls and give no length; the mesh route search that gave one had no other
//!   reader.) A dasher that does not walk on the ground, or a map without a mesh, has the
//!   straight line only;
//! - an explicit `Move`, `Stop` or `HoldPosition` order ends a running dash
//!   ([`crate::entity::Entity::end_attack_dash`]), and a retarget to another attack keeps it.
//!
//! # Invariants
//! - A dash starts only for a living, completed unit in the world whose dash is unlocked for
//!   its owner, switched on (its archetype's `AttackDash` autocast) and off cooldown, whose front order attacks a visible, attackable enemy, and
//!   which is not holding position or channeling.
//! - The decision reads every unit before any dash starts, so the result does not depend on the
//!   order units are visited in.

use crate::entity::Entity;
use crate::movement::{MovementInvariant, MovementLayer};
use crate::upgrades::ATTACK_DASH_ABILITY_SLUG;
use crate::weapon_timing::SimulationDiagnostic;
use crate::SimWorld;
use sim_map::PathRequestWithVision;
use sim_types::{AttackDashSpec, AutocastSource, EntityId, SimScalar, SimVec2, Tick, UnitOrder};

/// The share of the dasher's terrain radius the disc has that sweeps the straight line. With
/// the whole radius, a corner the line only grazes bars it, though the way round such a corner
/// is longer than the line by a few hundredths: measured on 40 mirror matches (seeds 900 to
/// 939), a whole disc lost 14 % of the dashes the route search gave, half a disc 6 %. A gap the
/// half disc passes and the unit does not is dashed at wrongly; the gap must be narrower than the
/// unit and wider than half of it.
const LINE_WIDTH: SimScalar = SimScalar::HALF;

impl SimWorld {
    /// Starts the attack dash of every unit whose trigger window holds this tick.
    ///
    /// A dash that cannot be represented (a malformed speed buff already on the unit) is not
    /// started and is reported as a [`SimulationDiagnostic::MovementInvariant`].
    // PERFORMANCE RATIONALE:
    // Why: The decision must see every unit unchanged, so it cannot mutate while it reads, and
    // collecting the dashing units into a fresh vector each tick would allocate.
    // What: The ids go into a retained buffer, which is taken out of the world while it is used.
    // Trade-off: The buffer keeps its high-water capacity; in exchange the phase allocates
    // nothing in steady state.
    pub fn trigger_attack_dashes(&mut self) {
        let mut starting = std::mem::take(&mut self.scratch_dashes);
        starting.clear();
        starting.extend(
            self.entities
                .iter()
                .filter_map(|(&id, entity)| self.attack_dash_ready(entity).map(|spec| (id, spec))),
        );
        // The straight line is never longer than the walk, so only the units it admits are
        // judged on the ground.
        starting.retain(|&(id, _)| self.is_walk_shorter_than_maximum(id));
        for &(id, spec) in &starting {
            let Some(entity) = self.entities.get_mut(&id) else {
                continue;
            };
            if let Err(source) = entity.begin_attack_dash(&spec) {
                self.tick_diagnostics
                    .push(SimulationDiagnostic::MovementInvariant {
                        tick: Tick(self.current_tick),
                        source: MovementInvariant::Admission { entity: id, source },
                    });
            }
        }
        self.scratch_dashes = starting;
    }

    /// The dash `entity` starts this tick, if its trigger window holds (see the module docs).
    fn attack_dash_ready(&self, entity: &Entity) -> Option<AttackDashSpec> {
        if !entity.is_alive()
            || !entity.is_completed
            || entity.is_hidden()
            || entity.channeling_remaining_ticks > 0
            || entity.is_action_locked()
            || entity.is_morphing()
            || entity.attack_dash_cooldown > 0
            || entity.is_on_hold()
        {
            return None;
        }
        let Some(UnitOrder::AttackTarget { target, .. }) = entity.order_queue.front() else {
            return None;
        };
        let arch = self.catalog.get(entity.unit_type_id).ok()?;
        let spec = arch.capabilities.attack_dash?;
        // The autocast switch (plan `2026-12-07-autocast-toggle` D-4, B-94): off, or not
        // declared, the unit never dashes by itself.
        let switch = arch
            .capabilities
            .autocasts
            .iter()
            .position(|autocast| autocast.source == AutocastSource::AttackDash)?;
        if !entity.autocast().is_on(switch) {
            return None;
        }
        let target_entity = self.entities.get(target)?;
        let target_arch = self.catalog.get(target_entity.unit_type_id).ok()?;
        let distance = entity.position.distance(target_entity.position);
        let gap = distance - arch.collision_radius - target_arch.collision_radius;
        let in_window = gap > spec.min_gap && distance < spec.max_distance;
        (in_window
            && target_entity.owner != entity.owner
            && self.is_visible_enemy_target(entity, *target)
            && self.is_ability_unlocked(arch, entity.owner, ATTACK_DASH_ABILITY_SLUG))
        .then_some(spec)
    }

    /// Whether the ground path from unit `id` to the target of its attack order is shorter than
    /// the dash's maximum distance (`ChargeMaxDistance`'s `Pathing 1`, the owner's engine note on
    /// Q0071), for a unit the caller found nearer than that in a straight line: whether that
    /// line is the walk. It is one for a dasher that does not walk on the ground, on a map
    /// without a mesh, and where a disc of [`LINE_WIDTH`] of the dasher's radius sweeps the line
    /// freely, on its owner's knowledge of the map as the unit's routes are, to the target's
    /// centre or as far as the target's body ([`Self::body_extent`]). Behind terrain or a
    /// structure there is no dash, however short the way round (see the module docs).
    fn is_walk_shorter_than_maximum(&mut self, id: EntityId) -> bool {
        let Some(entity) = self.entities.get(&id) else {
            return false;
        };
        let Some(&UnitOrder::AttackTarget { target, .. }) = entity.order_queue.front() else {
            return false;
        };
        let Some(goal) = self.entities.get(&target).map(|t| t.position) else {
            return false;
        };
        let Ok(arch) = self.catalog.get(entity.unit_type_id) else {
            return false;
        };
        if MovementLayer::from_mover(entity.locomotion(arch).mover_type) != MovementLayer::Ground
            || self.pathfinder.navmesh().is_none()
        {
            return true;
        }
        let knowledge = entity
            .owner
            .slot()
            .filter(|_| self.vision_aware_pathfinding)
            .map(|owner| (&self.vision_maps[owner], &self.known_blocked_cells[owner]));
        let request = PathRequestWithVision {
            start: entity.position,
            goal,
            radius: entity.locomotion(arch).terrain_radius * LINE_WIDTH,
            vision: knowledge.map(|(vision, _)| vision),
            block_unexplored_ramps: false,
            known_structures: knowledge.map(|(_, known)| known.as_slice()),
            // The unit's route class (plan `2026-12-10-cliff-walkers-and-jumpers` D-4).
            class: crate::movement::cliff_traversal_of(entity, arch, MovementLayer::Ground)
                .map_or(sim_map::TerrainClass::GROUND, |spec| {
                    sim_map::TerrainClass::with_step(spec.max_level_step)
                }),
        };
        let start = request.start;
        if self
            .pathfinder
            .segment_is_passable(&self.map, &request, start, goal)
        {
            return true;
        }
        // A disc fits nowhere on a structure, and may not at the centre of a unit that stands
        // against a wall: the line then ends where the dasher's body meets the target's.
        let offset = goal - start;
        let short = offset.length() - arch.collision_radius - self.body_extent(target);
        short <= SimScalar::ZERO
            || self.pathfinder.segment_is_passable(
                &self.map,
                &request,
                start,
                start + offset.normalize_or_zero() * short,
            )
    }

    /// How far the body of `target` reaches from its centre in any direction, world units: half
    /// the diagonal of a structure's footprint, else the unit's collision radius. A disc that
    /// stops this far short of the centre, and its own radius, touches the body at most.
    fn body_extent(&self, target: EntityId) -> SimScalar {
        if let Some(placed) = self.map.structures().get(&target) {
            let half = SimVec2::new(
                SimScalar::from_num(placed.width),
                SimScalar::from_num(placed.height),
            ) * SimScalar::HALF;
            return half.length();
        }
        self.entities
            .get(&target)
            .and_then(|entity| self.catalog.get(entity.unit_type_id).ok())
            .map_or(SimScalar::ZERO, |arch| arch.collision_radius)
    }

    /// Whether `entity`'s owner sees `target` and may attack it: the autocast's `Visible`
    /// filter, read as target acquisition reads it (a visible cell, and detection for a cloaked
    /// unit).
    fn is_visible_enemy_target(&self, entity: &Entity, target: EntityId) -> bool {
        let Some(target_entity) = self.entities.get(&target) else {
            return false;
        };
        Self::passes_weapon_filters(target_entity, &self.map, &self.vision_maps, entity.owner)
    }
}
