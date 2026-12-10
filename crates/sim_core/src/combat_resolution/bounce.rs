//! Bounce chains: the missiles a weapon's landed missile launches on to further enemies (plan
//! `2026-11-05-sc2-deviation-fixes` `WP8d`, B-20; `StarCraft` II's `GlaiveWurm`, `liberty`
//! EffectData:2185–2241).
//!
//! # Responsibility
//! When a missile of a weapon with a [`sim_types::BounceSpec`] lands, chooses the chain's next
//! target around the landing point and launches the next missile there, with its step's damage,
//! until the chain's steps are spent or a search finds nothing. The game's chain is a missile
//! (`GlaiveWurm`) whose impact set (`GlaiveWurmS1`) runs its damage (`GlaiveWurmU1`) and a search
//! of one unit (`GlaiveWurmE1`, `MaxCount 1`, `AreaArray Radius 3`) that launches the next
//! missile (`GlaiveWurmM2`), whose impact set does the same with the next damage, down to the
//! last missile (`GlaiveWurmM3`), whose impact is its damage alone.
//!
//! # How it fits
//! [`SimWorld::resolve_projectile_impact`] calls [`SimWorld::launch_bounce`] after a chain
//! missile's strike (and, for a target lost in flight, after its landing on the point it flew
//! to). The next missile joins the projectile list at once and flies from the next tick, like any
//! missile launched this tick: the game's bounce has no delay besides its flight
//! (`GlaiveWurmBounceMissile` flies its parent's 18.75, `liberty` MoverData:126–148). Its damage
//! is an ordinary weapon strike of a copy of the weapon whose damage is the step's, so armour,
//! shields, barriers, the reveal and retaliation against the attacker apply as to any strike.
//!
//! # Invariants
//! 1. A chain never aims at a unit it aimed at before, nor at its own attacker: the search skips
//!    every unit in the landed missile's [`ActiveProjectile::chain`] (the game's `ExcludeArray
//!    Target` and `Outer`, with the `noMarkers` validator on each bounce launch).
//! 2. A chain makes at most `steps.len()` bounces: the missile flying step `k` (from 0 for the
//!    weapon's own) carries a chain of `k + 1` units and launches step `k` only while it exists.
//! 3. The search admits only enemies (neither the attacker's owner nor the neutral player: the
//!    data's `Player,Ally,Neutral` exclusions) that the attacker's weapon filters admit (seen,
//!    damageable, a concealed one detected: `Visible;…,Stasis,Dead,Hidden,Invulnerable`) and whose
//!    attributes meet the weapon's target flags, on any plane and any cliff level (the search sets
//!    no plane filter and no `SameCliff`).
//! 4. A unit is reached when its edge lies within the search radius of the landing point (owner
//!    answer Q0063); the nearest by that edge distance is chosen, ties to the lowest `EntityId`
//!    (plan Amendment 29 D-8d-1). The walk visits entities in `EntityId` order and replaces the
//!    best only on a strictly nearer unit, so the choice is deterministic.
//! 5. A bounce strikes once, with its step's damage and upgrade per level and nothing else of the
//!    weapon's strike: no attribute bonus, no structure strike, no unit stat bonus (its missile
//!    carries no source slug) and no weapon-hit effect (the bounce's damage is its own effect).

use super::{missile_flight, AttackCause, MissileView, MIN_FLIGHT_DISTANCE};
use crate::entity::ActiveProjectile;
use crate::world::SimWorld;
use missile_flight::FlightProfile;
use sim_types::{
    AttributeBonuses, EffectSource, EntityId, MoverType, PlayerId, SimScalar, SimVec2, WeaponSpec,
};

/// The unit a bounce aims at: its id, centre, collision radius (world units) and mover type.
#[derive(Clone, Copy)]
struct BounceTarget {
    id: EntityId,
    position: SimVec2,
    radius: SimScalar,
    mover: MoverType,
}

impl SimWorld {
    /// Launches the next missile of `proj`'s bounce chain from `landing`, where `proj` landed (its
    /// struck target's centre, or the point it flew to after losing its target), with the visual
    /// source `effect`. Does nothing when the weapon does not bounce, the chain's steps are spent
    /// or the search finds no unit (see the module's invariants).
    pub(super) fn launch_bounce(
        &mut self,
        proj: &ActiveProjectile,
        landing: SimVec2,
        effect: EffectSource,
    ) {
        let (Some(bounce), Some(speed)) =
            (&proj.weapon_spec.bounce, proj.weapon_spec.projectile_speed)
        else {
            return;
        };
        let Some(step) = proj
            .chain
            .len()
            .checked_sub(1)
            .and_then(|index| bounce.steps.get(index))
            .copied()
        else {
            return;
        };
        let Some(target) = self.bounce_target(proj, bounce.search_radius, landing) else {
            return;
        };
        let weapon = WeaponSpec {
            base_damage: step.damage,
            upgrade_bonus_per_level: step.upgrade_per_level,
            attribute_bonuses: AttributeBonuses::NONE,
            bonus_upgrade_per_level: SimScalar::ZERO,
            structure_strike: None,
            ..proj.weapon_spec.clone()
        };
        let mut chain = Vec::with_capacity(proj.chain.len() + 1);
        chain.extend_from_slice(&proj.chain);
        chain.push(target.id);
        let id = self.next_projectile_id;
        self.next_projectile_id = self.next_projectile_id.wrapping_add(1);
        let delta = target.position - landing;
        // The renderer event's flight time over the path to the target's edge; presentation only.
        let plan = missile_flight::flight_plan(
            FlightProfile::Constant(speed),
            (delta.length() - target.radius).max(SimScalar::from_num(MIN_FLIGHT_DISTANCE)),
            SimScalar::ZERO,
            weapon.max_projectile_lifetime_ticks,
        );
        // The struck unit is the event's launching end, so its flight starts on that unit's
        // bubble; a landing on a point starts from the point.
        self.emit_projectile_visual(
            MissileView {
                origin: landing,
                launcher: proj.target_id,
                target: target.id,
                owner: proj.owner,
                source: effect,
            },
            target.position,
            delta.normalize_or_zero(),
            plan.ticks.max(1),
            None,
        );
        self.presentation.record_projectile(id, effect);
        let cause = AttackCause {
            visibility: weapon.launch_visibility,
            attacker: proj.attacker_id,
            owner: proj.owner,
        };
        let target_teleport_count = self
            .entities
            .get(&target.id)
            .map_or(0, |unit| unit.teleport_count);
        self.projectiles.push(ActiveProjectile {
            id,
            owner: proj.owner,
            attacker_id: proj.attacker_id,
            source_pos: landing,
            current_pos: landing,
            target_id: Some(target.id),
            target_pos: target.position,
            target_mover: target.mover,
            speed,
            remaining_lifetime_ticks: weapon.max_projectile_lifetime_ticks,
            weapon_spec: weapon,
            source_slug: None,
            strikes: 1,
            target_teleport_count,
            mover: None,
            phase: 0,
            travelled: SimScalar::ZERO,
            frame: sim_types::SimAngle::ZERO,
            heading: sim_types::SimAngle::ZERO,
            throw_draw: None,
            chain,
            // The chain's attacker is the first missile's (plan `2026-12-08-control-spells` D-8).
            attacker_plane: proj.attacker_plane,
        });
        self.record_attack_presentation(cause, target.id);
    }

    /// The unit `proj`'s chain bounces to from `landing`: the nearest admitted enemy whose edge
    /// lies within `radius` world units of it, ties to the lowest id (invariants 1, 3 and 4);
    /// `None` when there is none.
    fn bounce_target(
        &self,
        proj: &ActiveProjectile,
        radius: SimScalar,
        landing: SimVec2,
    ) -> Option<BounceTarget> {
        let mut best: Option<(SimScalar, BounceTarget)> = None;
        for (&id, unit) in &self.entities {
            if unit.owner == proj.owner
                || unit.owner == PlayerId::NEUTRAL
                || Some(id) == proj.attacker_id
                || proj.chain.contains(&id)
                || !Self::passes_weapon_filters(unit, &self.map, &self.vision_maps, proj.owner)
            {
                continue;
            }
            let Ok(arch) = self.catalog.get(unit.unit_type_id) else {
                continue;
            };
            if !proj.weapon_spec.target_flags.intersects(arch.attributes) {
                continue;
            }
            let edge =
                ((unit.position - landing).length() - arch.collision_radius).max(SimScalar::ZERO);
            if edge > radius || best.as_ref().is_some_and(|(nearest, _)| edge >= *nearest) {
                continue;
            }
            best = Some((
                edge,
                BounceTarget {
                    id,
                    position: unit.position,
                    radius: arch.collision_radius,
                    mover: unit.combat_plane(arch),
                },
            ));
        }
        best.map(|(_, target)| target)
    }
}
