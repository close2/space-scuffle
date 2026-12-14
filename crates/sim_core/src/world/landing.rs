//! Placing a body that a mode switch puts on the ground: landing into a ground stance (plan
//! `2026-12-08-liberator-defender-viking-landing` D-6, B-46: 5.0.14's `AssaultMode`), and both
//! directions of a burrow (plan `2026-12-08-zerg-burrow` Amendment 3: 5.0.14's burrow morphs check
//! placement, `IgnorePlacement 0`).
//!
//! # Responsibility
//! Owns the site a switching unit is placed on ([`SimWorld::landing_site`]: the first free point
//! of the placement search's rings within the mode's `search_range`, for the ground body of the
//! stance the switch leads to), the glide to it during the window of the switch's channel, and the
//! check on the tick the stance applies: a ground body that took the site meanwhile moves the
//! placement to the nearest free point, and with none the switch fails and the unit stays in the
//! stance it was leaving ([`SimWorld::step_landings`]). Only the switching unit is placed; no
//! other body is moved, so an enemy is never pushed by a switch.
//!
//! # How it fits
//! `abilities.rs` asks for the site ([`SimWorld::switch_landing`]) when it admits a switch of a
//! mode with a [`LandingSpec`] whose destination stance is a ground one (no site refuses the
//! switch) and keeps it in the hashed `pending_ability` point; upkeep runs
//! [`SimWorld::step_landings`] before the per-entity channel countdown, so the glide's last step
//! and the check fall on the tick the channel ends and the stance (plane, body, weapons, orders)
//! applies (Q0069: the `Stats` section). The unit keeps its old body until then (5.0.14 lets
//! anti-air fire on a landing Viking). A switch that applies at once is placed at once by
//! `abilities.rs`.
//!
//! # Invariants
//! - The site search reads the world only: terrain, structures and the ground bodies the
//!   destination stance's collision class touches; nothing is cached across ticks (the site rides
//!   in `pending_ability`).
//! - The glide is exact: on the window's last tick the unit stands on the site.
//! - No rule names a unit: everything reads the mode's [`LandingSpec`], locomotion and class.

use crate::catalog::{UnitArchetype, UnitCatalog};
use crate::entity::Entity;
use crate::movement::geometry::ground_footprint_connected;
use crate::movement::{collision_class_of, MotionPolicy, MovementLayer};
use crate::world::abilities::researched_landing;
use crate::world::switch_clock::switch_clock;
use crate::world::spawns::{discs_overlap, RING_DIRECTIONS, RING_STEP};
use crate::world::stance_motion::StanceResearch;
use crate::SimWorld;
use sim_types::{EntityId, LandingSpec, SimAngle, SimScalar, SimVec2, UnitModeSpec};

/// A switch whose channel `entity` (of archetype `arch`) is in and which places the unit (its mode
/// has a landing and a site rides in `pending_ability`), seen by [`SimWorld::step_landings`].
struct Placing<'a> {
    /// The stance the switch leads to: the mode when entering, `None` (the default stance) when
    /// leaving.
    stance: Option<&'a UnitModeSpec>,
    /// The switched mode's landing, its glide window re-timed by the owner's research (plan
    /// `2026-12-13-sc2-ability-mode-and-slop-gaps` D-2).
    landing: LandingSpec,
    /// The site found when the switch was admitted, world units.
    site: SimVec2,
    /// The channel's fixed length in ticks, random extra aside: the mode's `cast_ticks` when
    /// entering, `leave_cast_ticks` when leaving, re-timed by the owner's research.
    channel_ticks: u16,
}

/// The placing switch `entity` (of archetype `arch`) is channelling, if any, timed by its owner's
/// `research`, and the tick of its channel being processed (read before this tick's countdown:
/// the clock's `completed + 1`, plan `2026-12-14-morph-sections` V-3).
fn placing<'a>(
    entity: &Entity,
    arch: &'a UnitArchetype,
    research: StanceResearch<'_>,
) -> Option<(Placing<'a>, i64)> {
    let clock = switch_clock(entity, arch, research)?;
    let (_, Some(site), _) = entity.pending_ability? else {
        return None;
    };
    let (timings, completed) = research.mode_timing(arch, entity.owner);
    let landing = researched_landing(clock.mode, timings, completed)?;
    Some((
        Placing {
            stance: clock.destination(),
            landing,
            site,
            channel_ticks: clock.channel_ticks,
        },
        i64::from(clock.completed) + 1,
    ))
}

/// `unit` as it will be once settled in `stance` (`None`: the default stance) at `at`.
fn settled_body(unit: &Entity, stance: Option<&UnitModeSpec>, at: SimVec2) -> Entity {
    let mut settled = unit.clone();
    settled.active_mode = stance.map(|mode| mode.mode_name.clone());
    settled.channeling_remaining_ticks = 0;
    settled.pending_ability = None;
    settled.position = at;
    settled
}

/// A whole tick of the channel from a landing's authored tick, rounded half up.
fn whole_tick(ticks: SimScalar) -> i64 {
    ticks.saturating_add(SimScalar::HALF).raw() >> 32
}

impl SimWorld {
    /// Where `unit` (of archetype `arch`) is placed by a switch into `stance` (`None`: the
    /// default stance) of a mode with `landing`, searching from `from` (world units): the first
    /// point, `from` itself and then the eight directions of each ring 0.5 apart out to
    /// `landing.search_range`, where the stance's ground body fits (inside the ground layer's
    /// walkable area with a connected footprint, clear of structures, and overlapping no unit its
    /// collision class touches). `None` when no point within the range fits (plan
    /// `2026-12-08-liberator-defender-viking-landing` D-6, plan `2026-12-08-zerg-burrow` A3.2:
    /// the switch is refused) or the stance is not a ground one. Read-only.
    #[must_use]
    pub(crate) fn landing_site(
        &self,
        unit: &Entity,
        arch: &UnitArchetype,
        (stance, landing): (Option<&UnitModeSpec>, &LandingSpec),
        from: SimVec2,
    ) -> Option<SimVec2> {
        // The stance's body: the unit as it will be once settled.
        let landed = settled_body(unit, stance, from);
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
                    policy.step_class,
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

    /// The site of `entity`'s switch of `mode` (entering it, or `leaving` it for the default
    /// stance) at its position: `Ok(None)` when the switch places nothing (the mode authors no
    /// landing, or the stance it leads to is not a ground one, as a Viking taking off);
    /// `Ok(Some(site))` when it places the unit; `Err(())` when it would place the unit and no
    /// site fits, which refuses the switch.
    pub(crate) fn switch_landing(
        &self,
        entity: &Entity,
        arch: &UnitArchetype,
        mode: &UnitModeSpec,
        leaving: bool,
    ) -> Result<Option<SimVec2>, ()> {
        let Some(landing) = &mode.landing else {
            return Ok(None);
        };
        let stance = (!leaving).then_some(mode);
        let destination = settled_body(entity, stance, entity.position);
        if MovementLayer::from_mover(destination.locomotion(arch).mover_type)
            != MovementLayer::Ground
        {
            return Ok(None);
        }
        self.landing_site(entity, arch, (stance, landing), entity.position)
            .map(Some)
            .ok_or(())
    }

    /// Glides every unit a switch places towards its site during the glide window of its channel
    /// and, on the tick its stance applies, makes sure the site still takes its ground body (plan
    /// `2026-12-08-liberator-defender-viking-landing` D-6; plan `2026-12-08-zerg-burrow` A3.3 for
    /// both directions of a burrow). Runs in upkeep before the channels count down; visits units
    /// in id order.
    ///
    /// The channel's ticks are counted from the end of its random extra, which 5.0.14 draws
    /// before the sections: after this tick's countdown the unit is `channel − (remaining − 1)`
    /// ticks in (the switch clock's `completed + 1`, `world::switch_clock`, read here before
    /// the countdown), where `channel` is the direction's fixed length (`cast_ticks` entering,
    /// `leave_cast_ticks` leaving), and the window its landing's, both re-timed by the owner's
    /// research (plan `2026-12-13-sc2-ability-mode-and-slop-gaps` D-2). Inside the window,
    /// rounded to whole ticks, each tick moves it the remaining distance over the window's
    /// remaining ticks, so its last tick lands it on the site exactly.
    pub(crate) fn step_landings(&mut self) {
        // Empty in every tick no unit lands, so it allocates only while one does.
        let mut moves: Vec<(EntityId, Option<SimVec2>)> = Vec::new();
        let research = self.stance_research();
        for entity in self.entities.values() {
            let Ok(arch) = self.catalog.get(entity.unit_type_id) else {
                continue;
            };
            let Some((
                Placing {
                    stance,
                    landing,
                    site,
                    channel_ticks,
                },
                elapsed,
            )) = placing(entity, arch, research)
            else {
                continue;
            };
            let remaining = i64::from(channel_ticks) - elapsed;
            let (from, until) = (
                whole_tick(landing.glide_from_ticks),
                whole_tick(landing.glide_until_ticks),
            );
            if remaining == 0 {
                // The stance applies this tick: the site must still take the ground body.
                let landed = self.landing_site(entity, arch, (stance, &landing), site);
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
                // The landing glide takes the unit from wherever a glide into the mode has
                // coasted it; the coast ends here (plan `2026-12-12-sc2-mechanic-gaps` D-6).
                Some(point) => {
                    entity.position = point;
                    entity.own_velocity = SimVec2::ZERO;
                }
                None => {
                    if let Ok(arch) = self.catalog.get(entity.unit_type_id) {
                        let research =
                            StanceResearch::new(&self.player_upgrades, &self.upgrade_catalog);
                        stay_in_leaving_stance(entity, arch, (research, &self.catalog));
                    }
                }
            }
        }
    }
}

/// Ends `entity`'s mode channel where it stands: the channel stops and the unit stays in the
/// stance it was leaving, anchored as that stance is (an entering switch returns to the default
/// stance, a flyer to the air; a leaving one stays in its mode, rule M re-applied). Used for a
/// placing switch that finds no ground and for an interrupted channel (plan
/// `2026-12-12-sc2-mechanic-gaps` D-5, `mode_switch::SimWorld::interrupt_mode_channel`).
pub(crate) fn stay_in_leaving_stance(
    entity: &mut Entity,
    arch: &UnitArchetype,
    (research, catalog): (StanceResearch<'_>, &UnitCatalog),
) {
    entity.channeling_remaining_ticks = 0;
    entity.pending_ability = None;
    match entity
        .active_mode
        .as_deref()
        .and_then(|name| arch.get_mode(name))
    {
        Some(mode) => {
            entity.is_immobile = mode.is_immobile;
            entity.unpushable = mode.unpushable;
            SimWorld::settle_stance_anchor(research, catalog, entity, arch);
        }
        None => entity.leave_mode(arch),
    }
}
