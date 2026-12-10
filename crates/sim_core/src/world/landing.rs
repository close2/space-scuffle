//! Landing into a ground stance (plan `2026-12-08-liberator-defender-viking-landing` D-6, B-46:
//! 5.0.14's `AssaultMode`).
//!
//! # Responsibility
//! Owns the site a flyer lands on ([`SimWorld::landing_site`]: the first free point of the
//! placement search's rings within the mode's `search_range`, for the stance's ground body), the
//! glide to it during the `Mover` window of the entering channel, and the check on the tick the
//! stance applies: a ground body that took the site meanwhile moves the landing to the nearest
//! free point, and with none the switch fails and the unit stays in the air
//! ([`SimWorld::step_landings`]).
//!
//! # How it fits
//! `abilities.rs` asks for the site when it admits an `Enter` of a mode with a [`LandingSpec`]
//! (no site refuses the switch) and keeps it in the hashed `pending_ability` point; upkeep runs
//! [`SimWorld::step_landings`] before the per-entity channel countdown, so the glide's last step
//! and the check fall on the tick the channel ends and the stance (plane, body, weapons, orders)
//! applies (Q0069: the `Stats` section). The unit is an air body until then (5.0.14 lets
//! anti-air fire on a landing Viking).
//!
//! # Invariants
//! - The site search reads the world only: terrain, structures and the ground bodies the stance's
//!   collision class touches; nothing is cached across ticks (the site rides in
//!   `pending_ability`).
//! - The glide is exact: on the window's last tick the unit stands on the site.
//! - No rule names a unit: everything reads the mode's [`LandingSpec`] and locomotion.

use crate::catalog::UnitArchetype;
use crate::entity::Entity;
use crate::movement::geometry::ground_footprint_connected;
use crate::movement::{collision_class_of, MotionPolicy, MovementLayer};
use crate::world::spawns::{discs_overlap, RING_DIRECTIONS, RING_STEP};
use crate::SimWorld;
use sim_types::{
    AbilityEffectSpec, EntityId, LandingSpec, SimAngle, SimScalar, SimVec2, UnitModeSpec,
};

/// The mode `entity` (of archetype `arch`) is entering through a channel with a landing, with
/// its landing and the site in `pending_ability`; `None` for every other unit.
fn entering_landing<'a>(
    entity: &Entity,
    arch: &'a UnitArchetype,
) -> Option<(&'a UnitModeSpec, &'a LandingSpec, SimVec2)> {
    if entity.channeling_remaining_ticks == 0 || entity.active_mode.is_some() {
        return None;
    }
    let (index, Some(site), _) = entity.pending_ability? else {
        return None;
    };
    let AbilityEffectSpec::SwitchMode { mode_name } =
        &arch.abilities.get(usize::from(index))?.effect
    else {
        return None;
    };
    let mode = arch.get_mode(mode_name)?;
    mode.landing.as_ref().map(|landing| (mode, landing, site))
}

/// A whole tick of the channel from a landing's authored tick, rounded half up.
fn whole_tick(ticks: SimScalar) -> i64 {
    ticks.saturating_add(SimScalar::HALF).raw() >> 32
}

impl SimWorld {
    /// Where `unit` (of archetype `arch`) lands into `mode`, searching from `from` (world units):
    /// the first point, `from` itself and then the eight directions of each ring 0.5 apart out to
    /// `landing.search_range`, where the stance's ground body fits (inside the ground layer's
    /// walkable area with a connected footprint, clear of structures, and overlapping no unit its
    /// collision class touches). `None` when no point within the range fits (plan
    /// `2026-12-08-liberator-defender-viking-landing` D-6: the switch is refused). Read-only.
    #[must_use]
    pub(crate) fn landing_site(
        &self,
        unit: &Entity,
        arch: &UnitArchetype,
        (mode, landing): (&UnitModeSpec, &LandingSpec),
        from: SimVec2,
    ) -> Option<SimVec2> {
        // The stance's body: the unit as it will be once landed.
        let mut landed = unit.clone();
        landed.active_mode = Some(mode.mode_name.clone());
        landed.position = from;
        let policy =
            MotionPolicy::resolve(&self.catalog, &self.map, self.stance_research(), &landed)
                .ok()?;
        if policy.layer != MovementLayer::Ground {
            return None;
        }
        let class = collision_class_of(
            (&self.catalog, self.stance_research()),
            &landed,
            arch,
            policy.layer,
        );
        let radius = arch.collision_radius;
        let fits = |point: SimVec2| {
            policy.contains(&self.map, point)
                && ground_footprint_connected(
                    &self.map,
                    point,
                    point,
                    policy.terrain_radius(),
                    None,
                )
                && !self.entities.values().any(|other| {
                    other.id != unit.id
                        && other.is_alive()
                        && !other.is_hidden()
                        && self
                            .catalog
                            .get(other.unit_type_id)
                            .is_ok_and(|other_arch| {
                                let layer = MovementLayer::from_mover(
                                    other.locomotion(other_arch).mover_type,
                                );
                                layer == MovementLayer::Ground
                                    && class.touches(collision_class_of(
                                        (&self.catalog, self.stance_research()),
                                        other,
                                        other_arch,
                                        layer,
                                    ))
                                    && discs_overlap(
                                        point,
                                        radius,
                                        other.position,
                                        other_arch.collision_radius,
                                    )
                            })
                })
        };
        if fits(from) {
            return Some(from);
        }
        let mut distance = RING_STEP;
        while distance <= landing.search_range {
            for step in 0..RING_DIRECTIONS {
                let angle = SimAngle::from_degrees(360 / RING_DIRECTIONS * step);
                let point = from + SimVec2::new(angle.cos(), angle.sin()) * distance;
                if fits(point) {
                    return Some(point);
                }
            }
            distance = distance.saturating_add(RING_STEP);
        }
        None
    }

    /// The site of `entity`'s switch into `mode` at its position, if the mode lands (`Ok(None)`
    /// for a mode without a landing); `Err(())` when the mode lands and no site fits.
    pub(crate) fn switch_landing(
        &self,
        entity: &Entity,
        arch: &UnitArchetype,
        mode: &UnitModeSpec,
    ) -> Result<Option<SimVec2>, ()> {
        let Some(landing) = &mode.landing else {
            return Ok(None);
        };
        self.landing_site(entity, arch, (mode, landing), entity.position)
            .map(Some)
            .ok_or(())
    }

    /// Glides every landing unit towards its site during the `Mover` window of its channel and,
    /// on the tick its stance applies, makes sure the site still takes its ground body (plan
    /// `2026-12-08-liberator-defender-viking-landing` D-6). Runs in upkeep before the channels
    /// count down; visits units in id order.
    ///
    /// The channel's ticks are counted from the end of its random extra, which 5.0.14 draws
    /// before the sections: after this tick's countdown the unit is `cast_ticks − (remaining −
    /// 1)` ticks in. Inside the window, rounded to whole ticks, each tick moves it the remaining
    /// distance over the window's remaining ticks, so its last tick lands it on the site exactly.
    pub(crate) fn step_landings(&mut self) {
        // Empty in every tick no unit lands, so it allocates only while one does.
        let mut moves: Vec<(EntityId, Option<SimVec2>)> = Vec::new();
        for entity in self.entities.values() {
            let Ok(arch) = self.catalog.get(entity.unit_type_id) else {
                continue;
            };
            let Some((mode, landing, site)) = entering_landing(entity, arch) else {
                continue;
            };
            let remaining = i64::from(entity.channeling_remaining_ticks) - 1;
            let elapsed = i64::from(mode.cast_ticks) - remaining;
            let (from, until) = (
                whole_tick(landing.glide_from_ticks),
                whole_tick(landing.glide_until_ticks),
            );
            if remaining == 0 {
                // The stance applies this tick: the site must still take the ground body.
                let landed = self.landing_site(entity, arch, (mode, landing), site);
                moves.push((entity.id, landed));
            } else if (from..=until).contains(&elapsed) && entity.position != site {
                let steps = until - elapsed + 1;
                let delta = site - entity.position;
                let step = SimVec2::new(
                    delta.x / SimScalar::from_num(steps),
                    delta.y / SimScalar::from_num(steps),
                );
                let to = if steps == 1 {
                    site
                } else {
                    entity.position + step
                };
                moves.push((entity.id, Some(to)));
            }
        }
        for (id, to) in moves {
            let Some(entity) = self.entities.get_mut(&id) else {
                continue;
            };
            match to {
                Some(point) => entity.position = point,
                None => {
                    // No ground fits any more: the switch fails and the unit stays in the air
                    // in its default stance.
                    if let Ok(arch) = self.catalog.get(entity.unit_type_id) {
                        entity.channeling_remaining_ticks = 0;
                        entity.pending_ability = None;
                        entity.leave_mode(arch);
                    }
                }
            }
        }
    }
}
