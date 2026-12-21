//! Validation of what a mode may author beyond its stance flags (plan
//! `2026-12-08-liberator-defender-viking-landing` D-2): a zone (D-3) and the abilities that
//! enter it, a locomotion and a landing; and the stance's weapons and ability list (plan
//! `2026-12-08-zerg-burrow` D-1, D-2).
//!
//! # Responsibility
//! Checks, when `units.ron` loads, the rules that tie a mode's zone to the archetype's other
//! data: the zoned mode anchors the unit and carries a ground weapon, exactly one player's
//! `ToggleMode` ability with a positive `cast_range` enters it, the zone's distances are
//! positive, and no other mode toggle has a cast range. On the resolved archetype it checks
//! that a stance which removes its weapons offers no Attack command and that a stance's ability
//! list names abilities the archetype has.
//!
//! # How it fits
//! `validation.rs` checks each mode on its own (`UnitModeSpecDef::validate`) and then calls
//! [`validate_mode_zones`] for every unit archetype with its modes and abilities; a structure's
//! modes refuse a zone there. The catalog calls [`validate_stances`] on every resolved
//! archetype. The simulation reads the zone through `world::mode_zone`, the stance's weapons
//! through `Entity::stance_weapons` and its abilities through
//! `UnitArchetype::stance_admits_ability`.
//!
//! # Invariants
//! - A loaded zoned mode is immobile, replaces the ground weapon, is interruptible in neither
//!   direction and is entered by exactly one
//!   player-cast switch whose `cast_range` is positive, so its point is approached as a
//!   targeted cast's is.
//! - A loaded mode that removes a weapon and leaves the unit unarmed has no Attack command;
//!   every name in a loaded `StanceAbilities::Only` list is an ability of the archetype that is
//!   not a mode switch.
//! - A loaded `collide_ticks` or `leave_collide_ticks` lies below its channel's ticks, on a mode
//!   whose switch changes the authored collision class (plan `2026-12-14-morph-sections` D-1).
//! - A loaded `detection_radius_override` belongs to a detector archetype, lies above zero and
//!   does not exceed its stance's sight (plan `2026-12-09-permanent-cloak-and-thor-modes` D-6).
//! - A loaded `footprint` belongs to a structure's mode with no leave path, and its
//!   `footprint_ticks` lies below the entering channel (plan `2026-12-15-swarm-playable` D-8,
//!   [`validate_mode_footprints`]).
//! - Every refusal is a typed [`SimCoreError::CatalogInvalidValue`] naming the field.

use super::{LandingDef, ModeZoneDef, StanceLocomotionDef, UnitArchetype, UnitModeSpecDef};
use crate::error::{SimCoreError, SimResult};
use crate::movement::{authored_stance_class, MovementLayer};
use sim_types::{AbilityEffectSpec, AbilitySpec, AbilityTargetKind};
use sim_types::{AttackCommand, MoverType, SimScalar, StanceAbilities, UnitModeSpec};

/// A refusal of `field` of `definition` for `reason`.
fn invalid(definition: &str, field: &str, reason: &'static str) -> SimCoreError {
    SimCoreError::CatalogInvalidValue {
        definition: definition.to_owned(),
        field: field.to_owned(),
        reason,
    }
}

/// Checks the zone rules of D-2 for a unit archetype `definition` holding `modes`, whose
/// ability lists are `abilities` (each with its field prefix): every zone's own values
/// ([`zone_values`]); a zoned mode is immobile, replaces its ground weapon and is not
/// interruptible (plan `2026-12-12-sc2-mechanic-gaps` D-5); exactly one
/// `ToggleMode` ability enters it, with a positive `cast_range`, not automatic; and a
/// `ToggleMode` ability has a positive `cast_range` only when its mode has a zone.
///
/// # Errors
/// [`SimCoreError::CatalogInvalidValue`] naming the first field that breaks a rule.
pub(super) fn validate_mode_zones(
    definition: &str,
    modes: &[UnitModeSpecDef],
    abilities: &[(&str, &[AbilitySpec])],
) -> SimResult<()> {
    for (prefix, list) in abilities {
        for (index, ability) in list.iter().enumerate() {
            let Some(mode) = switched_mode(ability, modes) else {
                continue;
            };
            if ability.cast_range > SimScalar::ZERO && mode.zone.is_none() {
                return Err(invalid(
                    definition,
                    &format!("{prefix}[{index}].cast_range"),
                    "only the switch of a zoned mode has a cast range",
                ));
            }
        }
    }
    for mode in modes {
        let Some(zone) = &mode.zone else {
            continue;
        };
        let field = format!("modes.{}.zone", mode.mode_name);
        zone_values(definition, &field, zone)?;
        if !mode.is_immobile {
            return Err(invalid(
                definition,
                &field,
                "a zoned mode anchors the unit (is_immobile)",
            ));
        }
        // An interrupted channel returns the unit to the stance it was leaving (plan
        // `2026-12-12-sc2-mechanic-gaps` D-5); a zone's point, set or cleared when the channel
        // starts, could not be restored with it.
        if mode.interruptible_enter || mode.interruptible_leave {
            return Err(invalid(
                definition,
                &field,
                "a zoned mode's channel is not interruptible",
            ));
        }
        if !matches!(mode.ground_weapon_override, Some(Some(_))) {
            return Err(invalid(
                definition,
                &field,
                "a zoned mode replaces the ground weapon that shoots inside it",
            ));
        }
        let mut entering = abilities
            .iter()
            .flat_map(|(_, list)| list.iter())
            .filter(|ability| {
                switched_mode(ability, modes)
                    .is_some_and(|switched| switched.mode_name == mode.mode_name)
            });
        let (Some(only), None) = (entering.next(), entering.next()) else {
            return Err(invalid(
                definition,
                &field,
                "exactly one ToggleMode ability enters a zoned mode",
            ));
        };
        if only.cast_range <= SimScalar::ZERO || only.usage.automatic {
            return Err(invalid(
                definition,
                &field,
                "a zoned mode is entered by a player's switch with a positive cast_range",
            ));
        }
    }
    Ok(())
}

/// Checks the locomotion and landing rules of D-2 for the modes `modes` of a unit archetype
/// `definition` on the plane `plane` with collision radius `collision_radius` (world units): a
/// locomotion puts the unit on another plane, except a burrowed mode's, which is a ground one on
/// a ground archetype (plan `2026-12-08-zerg-burrow` D-4); a ground locomotion on an air archetype needs a
/// landing, and a landing needs a ground locomotion, or a burrowed mode on a ground archetype
/// (plan `2026-12-08-zerg-burrow` A3.1: both directions of a burrow are placed); speeds are finite and non-negative, turn
/// rates finite and positive, a terrain radius positive and at most the collision radius; a
/// mode with a locomotion is not immobile and has no zone (one stance changes the plane or
/// anchors, not both). A landing's search range is positive and its glide window ordered.
///
/// # Errors
/// [`SimCoreError::CatalogInvalidValue`] naming the first field that breaks a rule.
pub(super) fn validate_mode_locomotion(
    definition: &str,
    (plane, collision_radius): (MoverType, f32),
    modes: &[UnitModeSpecDef],
) -> SimResult<()> {
    for mode in modes {
        let prefix = format!("modes.{}", mode.mode_name);
        if let Some(landing) = &mode.landing {
            landing_values(definition, &format!("{prefix}.landing"), landing)?;
            // A burrow places the body in both directions on a ground archetype (plan
            // `2026-12-08-zerg-burrow` A3.1); any other landing leads into a ground locomotion.
            let ground_stance = mode
                .locomotion
                .as_ref()
                .map_or(plane, |motion| motion.mover_type)
                == MoverType::Ground;
            let places_burrow = mode.burrowed && plane == MoverType::Ground;
            if !ground_stance || !(places_burrow || mode.locomotion.is_some()) {
                return Err(invalid(
                    definition,
                    &format!("{prefix}.landing"),
                    "a landing leads into a ground locomotion, or places a burrow on a ground archetype",
                ));
            }
        }
        let Some(motion) = &mode.locomotion else {
            continue;
        };
        let field = format!("{prefix}.locomotion");
        locomotion_values(definition, &field, motion, collision_radius)?;
        // A burrowed stance moves under ground on its own plane (plan `2026-12-08-zerg-burrow`
        // D-4): 5.0.14's `RoachBurrowed` and `InfestorBurrowed` are ground movers.
        if mode.burrowed {
            if plane != MoverType::Ground || motion.mover_type != MoverType::Ground {
                return Err(invalid(
                    definition,
                    &field,
                    "a burrowed stance's locomotion is a ground one, on a ground archetype",
                ));
            }
        } else if motion.mover_type == plane {
            return Err(invalid(
                definition,
                &field,
                "a stance's locomotion puts the unit on another plane, unless it is burrowed",
            ));
        }
        if plane == MoverType::Air
            && motion.mover_type == MoverType::Ground
            && mode.landing.is_none()
        {
            return Err(invalid(
                definition,
                &field,
                "a flyer's ground stance lands: it needs a landing",
            ));
        }
        if mode.is_immobile || mode.zone.is_some() {
            return Err(invalid(
                definition,
                &field,
                "a stance with a locomotion moves: it is not immobile and has no zone",
            ));
        }
    }
    Ok(())
}

/// Checks the stance rules of plan `2026-12-08-zerg-burrow` D-1 and D-2 on every mode of the
/// resolved `archetype`: a mode that removes a weapon (`ground_weapon_override` or
/// `air_weapon_override` of `Some(None)`) and so leaves the unit unarmed
/// ([`UnitArchetype::stance_armed`]) offers no Attack command; each name of a
/// `StanceAbilities::Only` list is the name of one of the archetype's abilities, and not of a
/// `ToggleMode` switch (the mode's own leave switch is always admitted, and no other switch is
/// usable from inside a mode); and a stance's detection radius fits its archetype
/// ([`stance_detection`]).
///
/// # Errors
/// [`SimCoreError::CatalogInvalidValue`] naming the first field that breaks a rule.
pub(super) fn validate_stances(archetype: &UnitArchetype) -> SimResult<()> {
    let slug = &archetype.slug;
    for mode in &archetype.modes {
        let removes = matches!(mode.ground_weapon_override, Some(None))
            || matches!(mode.air_weapon_override, Some(None));
        if removes
            && !archetype.stance_armed(Some(mode))
            && mode.orders.attack == AttackCommand::Attack
        {
            return Err(invalid(
                slug,
                &format!("modes.{}.orders.attack", mode.mode_name),
                "a disarmed stance has no Attack command",
            ));
        }
        stance_detection(archetype, mode)?;
        collide_sections(archetype, mode)?;
        let StanceAbilities::Only(names) = &mode.abilities else {
            continue;
        };
        for (index, name) in names.iter().enumerate() {
            let field = || format!("modes.{}.abilities[{index}]", mode.mode_name);
            match archetype
                .abilities
                .iter()
                .find(|ability| ability.name == *name)
            {
                None => {
                    return Err(invalid(
                        slug,
                        &field(),
                        "must name an ability of the same archetype",
                    ))
                }
                Some(ability) if matches!(ability.target_kind, AbilityTargetKind::ToggleMode) => {
                    return Err(invalid(
                        slug,
                        &field(),
                        "names a mode switch: a mode's leave switch is always admitted and no \
                         other switch is used from inside it",
                    ))
                }
                Some(_) => {}
            }
        }
    }
    Ok(())
}

/// Checks a mode's `detection_radius_override` against its archetype (plan
/// `2026-12-09-permanent-cloak-and-thor-modes` D-6): only a detector archetype sets one (a
/// stance does not make a non-detector detect; no 5.0.14 unit does), and the radius is above
/// zero and at most the stance's sight (its `sight_radius_override`, else the archetype's).
///
/// # Errors
/// [`SimCoreError::CatalogInvalidValue`] naming the mode's `detection_radius_override`.
fn stance_detection(archetype: &UnitArchetype, mode: &UnitModeSpec) -> SimResult<()> {
    let Some(radius) = mode.detection_radius_override else {
        return Ok(());
    };
    let field = || format!("modes.{}.detection_radius_override", mode.mode_name);
    let sight = mode.sight_radius_override.unwrap_or(archetype.sight_radius);
    let reason = if archetype.detection_radius.is_none() {
        "a stance does not make a non-detector detect"
    } else if radius <= SimScalar::ZERO {
        "must be above zero"
    } else if radius > sight {
        "must not exceed the stance's sight radius"
    } else {
        return Ok(());
    };
    Err(invalid(&archetype.slug, &field(), reason))
}

/// Checks a mode's `Collide` ticks against its archetype (plan `2026-12-14-morph-sections`
/// D-1): each lies below its own channel's ticks (`cast_ticks` for `collide_ticks`,
/// `leave_cast_ticks` for `leave_collide_ticks`), so the class changes inside the channel and
/// before the stance; and only a mode whose switch changes the authored collision class
/// ([`authored_stance_class`] of the mode against the default stance) authors one, since a
/// `Collide` tick there would change nothing. The research-timed bounds are
/// `section_retiming.rs`'s.
///
/// # Errors
/// [`SimCoreError::CatalogInvalidValue`] naming the mode's `collide_ticks` or
/// `leave_collide_ticks`.
fn collide_sections(archetype: &UnitArchetype, mode: &UnitModeSpec) -> SimResult<()> {
    let class_in = |stance: Option<&UnitModeSpec>| {
        let layer = MovementLayer::from_mover(archetype.locomotion_in(stance).mover_type);
        authored_stance_class(archetype, stance, layer)
    };
    let changes_class = class_in(Some(mode)) != class_in(None);
    for (name, collide, channel) in [
        ("collide_ticks", mode.collide_ticks, mode.cast_ticks),
        (
            "leave_collide_ticks",
            mode.leave_collide_ticks,
            mode.leave_cast_ticks,
        ),
    ] {
        let Some(collide) = collide else {
            continue;
        };
        let reason = if collide >= channel {
            "must lie below its channel's ticks"
        } else if !changes_class {
            "a switch that changes no collision class has no Collide section"
        } else {
            continue;
        };
        return Err(invalid(
            &archetype.slug,
            &format!("modes.{}.{name}", mode.mode_name),
            reason,
        ));
    }
    Ok(())
}

/// Checks a locomotion's own values at `field`.
fn locomotion_values(
    definition: &str,
    field: &str,
    motion: &StanceLocomotionDef,
    collision_radius: f32,
) -> SimResult<()> {
    let check = |name: &str, value: f32, positive: bool| {
        let ok = value.is_finite() && if positive { value > 0.0 } else { value >= 0.0 };
        if ok {
            Ok(())
        } else {
            Err(invalid(
                definition,
                &format!("{field}.{name}"),
                if positive {
                    "must be finite and positive"
                } else {
                    "must be finite and not negative"
                },
            ))
        }
    };
    check("max_speed", motion.max_speed, false)?;
    check("acceleration", motion.acceleration, false)?;
    check("deceleration", motion.deceleration, false)?;
    check(
        "turn_rate_deg_per_tick",
        motion.turn_rate_deg_per_tick,
        true,
    )?;
    if let Some(rate) = motion.stationary_turn_rate_deg_per_tick {
        check("stationary_turn_rate_deg_per_tick", rate, true)?;
    }
    if let Some(lateral) = motion.lateral_acceleration {
        check("lateral_acceleration", lateral, true)?;
    }
    if let Some(radius) = motion.terrain_radius {
        check("terrain_radius", radius, true)?;
        if radius > collision_radius {
            return Err(invalid(
                definition,
                &format!("{field}.terrain_radius"),
                "a terrain radius is at most the collision radius",
            ));
        }
    }
    Ok(())
}

/// Checks a landing's own values at `field`: a positive search range and a glide window
/// `0 <= glide_from_ticks <= glide_until_ticks`.
fn landing_values(definition: &str, field: &str, landing: &LandingDef) -> SimResult<()> {
    let finite = landing.search_range.is_finite()
        && landing.glide_from_ticks.is_finite()
        && landing.glide_until_ticks.is_finite();
    if !finite || landing.search_range <= 0.0 {
        return Err(invalid(
            definition,
            &format!("{field}.search_range"),
            "must be finite and positive, world units",
        ));
    }
    if landing.glide_from_ticks < 0.0 || landing.glide_until_ticks < landing.glide_from_ticks {
        return Err(invalid(
            definition,
            &format!("{field}.glide_until_ticks"),
            "the glide window runs forward from tick 0",
        ));
    }
    Ok(())
}

/// Checks the footprint fields of `modes` of `definition` (plan `2026-12-15-swarm-playable`
/// D-8), whose abilities are `abilities` and which is a structure row when `structure`: a mode
/// with a [`sim_types::ModeFootprint`] belongs to a structure, has no leave path (every
/// `ToggleMode` switch into it is automatic, so no command casts it and the automatic cast only
/// enters it; it authors no `auto_leave` and drains no energy), since an open footprint left
/// again would have to clear the units standing on its cells, which no source describes; and its
/// `footprint_ticks` lies below its entering channel. `footprint_ticks` without a footprint is
/// refused, as it would time nothing.
///
/// # Errors
/// [`SimCoreError::CatalogInvalidValue`] naming the mode's `footprint` or `footprint_ticks`.
pub(super) fn validate_mode_footprints(
    definition: &str,
    structure: bool,
    modes: &[UnitModeSpecDef],
    abilities: &[AbilitySpec],
) -> SimResult<()> {
    for mode in modes {
        let field = |name: &str| format!("modes.{}.{name}", mode.mode_name);
        let Some(_) = mode.footprint else {
            if mode.footprint_ticks.is_some() {
                return Err(invalid(
                    definition,
                    &field("footprint_ticks"),
                    "times a footprint the mode does not author",
                ));
            }
            continue;
        };
        let commanded = abilities.iter().any(|ability| {
            !ability.usage.automatic
                && switched_mode(ability, modes).is_some_and(|m| m.mode_name == mode.mode_name)
        });
        let reason = if !structure {
            "only a structure's mode changes its footprint"
        } else if commanded || mode.auto_leave.is_some() || mode.energy_cost_per_second > 0.0 {
            "a mode that changes its footprint has no leave path (an automatic switch only, no \
             auto_leave, no energy drain)"
        } else if mode
            .footprint_ticks
            .is_some_and(|ticks| ticks >= mode.cast_ticks)
        {
            return Err(invalid(
                definition,
                &field("footprint_ticks"),
                "must lie below the entering channel's ticks",
            ));
        } else {
            continue;
        };
        return Err(invalid(definition, &field("footprint"), reason));
    }
    Ok(())
}

/// The mode of `modes` the `ToggleMode` ability `ability` switches, if it is one.
fn switched_mode<'a>(
    ability: &AbilitySpec,
    modes: &'a [UnitModeSpecDef],
) -> Option<&'a UnitModeSpecDef> {
    if !matches!(ability.target_kind, AbilityTargetKind::ToggleMode) {
        return None;
    }
    let AbilityEffectSpec::SwitchMode { mode_name } = &ability.effect else {
        return None;
    };
    modes.iter().find(|mode| mode.mode_name == *mode_name)
}

/// Checks a zone's own values at `field`: radius and leash finite and positive, a reveal radius
/// finite and positive when authored.
fn zone_values(definition: &str, field: &str, zone: &ModeZoneDef) -> SimResult<()> {
    let positive = |name: &str, value: f32| {
        if value.is_finite() && value > 0.0 {
            Ok(())
        } else {
            Err(invalid(
                definition,
                &format!("{field}.{name}"),
                "must be finite and positive, world units",
            ))
        }
    };
    positive("radius", zone.radius)?;
    positive("leash", zone.leash)?;
    if let Some(reveal) = zone.reveal_radius {
        positive("reveal_radius", reveal)?;
    }
    // Plan `2026-12-14-morph-sections` D-3: a search period and a mark of zero ticks would
    // search every tick forever or mark nothing; the creation delay and the break delay may be 0.
    let sampling = zone.sampling;
    for (name, ticks) in [
        ("period_ticks", sampling.period_ticks),
        ("mark_ticks", sampling.mark_ticks),
    ] {
        if ticks == 0 {
            return Err(invalid(
                definition,
                &format!("{field}.sampling.{name}"),
                "must be positive, ticks",
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{validate_mode_footprints, validate_mode_zones, validate_stances};
    use crate::catalog::{UnitArchetype, UnitModeSpecDef};
    use crate::error::SimCoreError;
    use crate::UnitCatalog;
    use sim_types::{
        AbilityEffectSpec, AbilitySpec, AbilityTargetKind, AttackCommand, MoverType, SimScalar,
        StanceAbilities, StanceOrders, UnitModeSpec,
    };

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// A zoned mode row in RON, with `edit` applied to its text.
    fn mode(edit: (&str, &str)) -> Result<UnitModeSpecDef, ron::error::SpannedError> {
        let text = "(mode_name: \"zoned\", cast_ticks: 73, leave_cast_ticks: 28, \
                    cast_random_delay_max_ticks: 0.0, leave_random_delay_max_ticks: 0.0, \
                    is_immobile: true, unpushable: true, \
                    orders: (stop: true, hold_position: false, attack: Attack), \
                    ground_weapon_override: Some(Some(WEAPON)), \
                    zone: Some((radius: 5.0, filter: (planes: [Ground], structures: Exclude), \
                    leash: 9.0, reveal_radius: Some(5.5), \
                    sampling: (delay_ticks: 71, period_ticks: 4, mark_ticks: 6), \
                    break_delay_ticks: 2)))";
        let weapon = "(name: \"Zone Cannon\", visual_kind: Hitscan, \
                      target_flags: (bits: 255), min_range: 0.0, max_range: 10.0, range_slop: 1.0, \
                      firing_arc_deg: 360.0, acquire_arc_deg: 360.0, has_turret: false, \
                      turret_turn_rate_deg_per_tick: 0.0, turret_idle: Hold, base_damage: 75.0, \
                      attribute_bonuses: [], attacks_count: 1, strike_interval_ticks: 0, \
                      period_ticks: 29, damage_point_ticks: 2, backswing_ticks: 9, \
                      random_delay_ticks: (-1.1161, 2.2321), splash: None, \
                      projectile_speed: None, weapon_class: Some(\"directorate_ship_weapons\"), \
                      upgrade_bonus_per_level: 5.0, bonus_upgrade_per_level: 0.0)";
        let text = text.replace("WEAPON", weapon).replacen(edit.0, edit.1, 1);
        ron::from_str(&text)
    }

    /// The switch into `mode_name` with `cast_range`.
    fn switch(mode_name: &str, cast_range: f32) -> Result<AbilitySpec, ron::error::SpannedError> {
        ron::from_str(&format!(
            "(name: \"Zone\", target_kind: ToggleMode, energy_cost: 0.0, cooldown_ticks: 0, \
             cast_range: {cast_range:?}, effect: SwitchMode(mode_name: \"{mode_name}\"), \
             leave_name: Some(\"Out\"))"
        ))
    }

    /// The field a refusal names, or `None` if the rows pass.
    fn refused(modes: &[UnitModeSpecDef], abilities: &[AbilitySpec]) -> Option<String> {
        match validate_mode_zones("row", modes, &[("abilities", abilities)]) {
            Err(SimCoreError::CatalogInvalidValue { field, .. }) => Some(field),
            _ => None,
        }
    }

    /// P-21: the well-formed zoned row loads; each rule of D-2 refuses its broken row with its
    /// typed error, naming the field.
    #[test]
    fn each_zone_rule_refuses_its_broken_row() -> TestResult {
        let good = [switch("zoned", 5.0)?];
        assert_eq!(refused(&[mode(("", ""))?], &good), None);
        for (edit, field) in [
            (("radius: 5.0", "radius: 0.0"), "modes.zoned.zone.radius"),
            (("leash: 9.0", "leash: -1.0"), "modes.zoned.zone.leash"),
            (
                ("reveal_radius: Some(5.5)", "reveal_radius: Some(0.0)"),
                "modes.zoned.zone.reveal_radius",
            ),
            // Plan `2026-12-14-morph-sections` P-5's zone half (D-3): a zero search period or
            // mark is refused.
            (
                ("period_ticks: 4", "period_ticks: 0"),
                "modes.zoned.zone.sampling.period_ticks",
            ),
            (
                ("mark_ticks: 6", "mark_ticks: 0"),
                "modes.zoned.zone.sampling.mark_ticks",
            ),
            (
                ("is_immobile: true", "is_immobile: false"),
                "modes.zoned.zone",
            ),
            // Plan `2026-12-12-sc2-mechanic-gaps` D-5: a zoned mode's channel is not
            // interruptible, in either direction.
            (
                (
                    "unpushable: true",
                    "unpushable: true, interruptible_enter: true",
                ),
                "modes.zoned.zone",
            ),
            (
                (
                    "unpushable: true",
                    "unpushable: true, interruptible_leave: true",
                ),
                "modes.zoned.zone",
            ),
            (
                (
                    "ground_weapon_override: Some(Some(",
                    "air_weapon_override: Some(Some(",
                ),
                "modes.zoned.zone",
            ),
        ] {
            assert_eq!(
                refused(&[mode(edit)?], &good).as_deref(),
                Some(field),
                "{edit:?}"
            );
        }
        // The switch needs a positive range; exactly one switch enters the zoned mode.
        assert_eq!(
            refused(&[mode(("", ""))?], &[switch("zoned", 0.0)?]).as_deref(),
            Some("modes.zoned.zone")
        );
        assert_eq!(
            refused(
                &[mode(("", ""))?],
                &[switch("zoned", 5.0)?, switch("zoned", 5.0)?]
            )
            .as_deref(),
            Some("modes.zoned.zone")
        );
        Ok(())
    }

    /// D-2: a cast range on the switch of a mode without a zone is refused.
    #[test]
    fn a_cast_range_needs_a_zone() -> TestResult {
        let unzoned: UnitModeSpecDef = ron::from_str(
            "(mode_name: \"plain\", leave_cast_ticks: 1, cast_random_delay_max_ticks: 0.0, \
             leave_random_delay_max_ticks: 0.0, \
             orders: (stop: true, hold_position: true, attack: Attack))",
        )?;
        assert_eq!(
            refused(&[unzoned], &[switch("plain", 2.0)?]).as_deref(),
            Some("abilities[0].cast_range")
        );
        Ok(())
    }

    /// Plan `2026-12-08-zerg-burrow` A3.1: a landing on a burrowed mode of a ground archetype
    /// loads (a burrow places its body in both directions); on any other mode without a ground
    /// locomotion, or on a burrowed mode of a flyer, it is refused naming the landing.
    #[test]
    fn a_burrow_may_author_a_landing() -> TestResult {
        let row = |burrowed: bool| -> Result<UnitModeSpecDef, ron::error::SpannedError> {
            ron::from_str(&format!(
                "(mode_name: \"dug\", cast_ticks: 5, leave_cast_ticks: 4, \
                 cast_random_delay_max_ticks: 0.0, leave_random_delay_max_ticks: 0.0, \
                 orders: (stop: true, hold_position: true, attack: Attack), \
                 is_immobile: true, unpushable: true, burrowed: {burrowed}, \
                 landing: Some((search_range: 1.4375, glide_from_ticks: 0.0, \
                 glide_until_ticks: 4.0)))"
            ))
        };
        let field =
            |plane, mode| match super::validate_mode_locomotion("row", (plane, 0.9375), &[mode]) {
                Ok(()) => None,
                Err(SimCoreError::CatalogInvalidValue { field, .. }) => Some(field),
                Err(other) => Some(other.to_string()),
            };
        assert_eq!(field(MoverType::Ground, row(true)?), None);
        assert_eq!(
            field(MoverType::Ground, row(false)?).as_deref(),
            Some("modes.dug.landing")
        );
        assert_eq!(
            field(MoverType::Air, row(true)?).as_deref(),
            Some("modes.dug.landing")
        );
        Ok(())
    }

    /// A burrowed stance named `dug` that removes both weapons, sees 4 and keeps no ability
    /// (plan `2026-12-08-zerg-burrow` D-1, D-2), with `orders`.
    fn dug(orders: StanceOrders) -> UnitModeSpec {
        UnitModeSpec {
            mode_name: "dug".to_owned(),
            cast_ticks: 5,
            leave_cast_ticks: 4,
            cast_random_delay_max_ticks: SimScalar::ZERO,
            leave_random_delay_max_ticks: SimScalar::ZERO,
            is_immobile: true,
            unpushable: true,
            is_cloaked: true,
            burrowed: true,
            collision_class: None,
            sight_radius_override: Some(SimScalar::from_num(4)),
            detection_radius_override: None,
            ground_weapon_override: Some(None),
            air_weapon_override: Some(None),
            zone: None,
            locomotion: None,
            landing: None,
            scan_range_override: None,
            energy_cost_per_second: SimScalar::ZERO,
            orders,
            abilities: StanceAbilities::Only(Vec::new()),
            hp_regen_per_tick: Some(SimScalar::from_num(0.28)),
            interruptible_enter: false,
            interruptible_leave: false,
            glides_to_rest: false,
            collide_ticks: None,
            leave_collide_ticks: None,
            auto_leave: None,
            footprint: None,
            footprint_ticks: None,
        }
    }

    /// A shipped mobile ground archetype armed on the ground and in the air or on the ground
    /// only, without modes, given the `dug` stance with `orders` and its `Burrow` switch after
    /// its own abilities.
    fn digger(orders: StanceOrders) -> Result<UnitArchetype, &'static str> {
        let catalogs = crate::test_support::shipped_catalogs();
        let mut arch = catalogs
            .units
            .archetypes()
            .find(|arch| {
                arch.default_locomotion().mover_type == MoverType::Ground
                    && arch.default_locomotion().max_speed > SimScalar::ZERO
                    && arch.stance_armed(None)
                    && arch.modes.is_empty()
            })
            .ok_or("the shipped catalog has an armed ground walker without modes")?
            .clone();
        arch.modes = vec![dug(orders)];
        arch.abilities.push(AbilitySpec {
            name: "Burrow".to_owned(),
            target_kind: AbilityTargetKind::ToggleMode,
            energy_cost: SimScalar::ZERO,
            cooldown_ticks: 0,
            cast_range: SimScalar::ZERO,
            effect: AbilityEffectSpec::SwitchMode {
                mode_name: "dug".to_owned(),
            },
            leave_name: Some("Unburrow".to_owned()),
            cast_backswing_ticks: 0,
            single_caster: false,
            target_filter: None,
            origin: None,
            usage: sim_types::AbilityUsage::default(),
            stops_without_deceleration: false,
            casts_while_moving: false,
            facing_arc_deg: SimScalar::ZERO,
            transient: false,
            channel: None,
            prep_ticks: 0,
            range_slop: SimScalar::ZERO,
            uninterruptible: false,
            silences_weapons: false,
            finish_ticks: 0,
        });
        Ok(arch)
    }

    /// The field `validate_stances` refuses for `arch`, or `None` if it passes.
    fn stance_refusal(arch: &UnitArchetype) -> Option<String> {
        match validate_stances(arch) {
            Err(SimCoreError::CatalogInvalidValue { field, .. }) => Some(field),
            _ => None,
        }
    }

    /// P-5 (plan `2026-12-08-zerg-burrow`, WP1 rows): a disarmed stance with an Attack command
    /// is refused; without one it loads; a stance that removes one weapon and keeps the other
    /// keeps its Attack command.
    #[test]
    fn a_disarmed_stance_has_no_attack_command() -> TestResult {
        let none = StanceOrders {
            stop: false,
            hold_position: false,
            attack: AttackCommand::None,
        };
        assert_eq!(stance_refusal(&digger(none)?), None);
        let armed_orders = StanceOrders {
            attack: AttackCommand::Attack,
            ..none
        };
        let mut arch = digger(armed_orders)?;
        assert!(!arch.stance_armed(arch.get_mode("dug")), "disarmed");
        assert_eq!(
            stance_refusal(&arch).as_deref(),
            Some("modes.dug.orders.attack")
        );
        // Removing the ground weapon alone leaves an armed archetype's air weapon, if any.
        arch.air_weapon = Some(
            arch.ground_weapon
                .clone()
                .or(arch.weapon.clone())
                .ok_or("the walker is armed on the ground")?,
        );
        arch.modes[0].air_weapon_override = None;
        assert!(
            arch.stance_armed(arch.get_mode("dug")),
            "still armed in the air"
        );
        assert_eq!(stance_refusal(&arch), None);
        Ok(())
    }

    /// P-5: every name of an `Only` list is an ability of the archetype and not a mode switch.
    #[test]
    fn a_stance_ability_list_names_abilities_the_archetype_has() -> TestResult {
        let none = StanceOrders {
            stop: false,
            hold_position: false,
            attack: AttackCommand::None,
        };
        for (names, field) in [
            (vec!["No Such Ability"], Some("modes.dug.abilities[0]")),
            (vec!["Burrow"], Some("modes.dug.abilities[0]")),
        ] {
            let mut arch = digger(none)?;
            arch.modes[0].abilities =
                StanceAbilities::Only(names.iter().map(|&name| name.to_owned()).collect());
            assert_eq!(stance_refusal(&arch).as_deref(), field, "{names:?}");
        }
        let mut arch = digger(none)?;
        let kept = arch
            .abilities
            .iter()
            .find(|ability| !matches!(ability.target_kind, AbilityTargetKind::ToggleMode))
            .map(|ability| ability.name.clone());
        if let Some(kept) = kept {
            arch.modes[0].abilities = StanceAbilities::Only(vec![kept]);
            assert_eq!(stance_refusal(&arch), None, "an own ability may be kept");
        }
        Ok(())
    }

    /// P-15 (plan `2026-12-09-permanent-cloak-and-thor-modes`): a stance's detection radius
    /// belongs to a detector, lies above zero and stays within the stance's sight (its own when
    /// it sets one, else the archetype's).
    #[test]
    fn a_stance_detection_radius_fits_its_archetype() -> TestResult {
        let none = StanceOrders {
            stop: false,
            hold_position: false,
            attack: AttackCommand::None,
        };
        let field = Some("modes.dug.detection_radius_override");
        let mut arch = digger(none)?;
        arch.modes[0].detection_radius_override = Some(SimScalar::from_num(3));
        arch.detection_radius = None;
        assert_eq!(stance_refusal(&arch).as_deref(), field, "not a detector");
        arch.detection_radius = Some(SimScalar::from_num(2));
        assert_eq!(stance_refusal(&arch), None, "within the stance's sight 4");
        for radius in [SimScalar::ZERO, SimScalar::from_num(5)] {
            arch.modes[0].detection_radius_override = Some(radius);
            assert_eq!(stance_refusal(&arch).as_deref(), field, "{radius:?}");
        }
        arch.modes[0].sight_radius_override = None;
        arch.sight_radius = SimScalar::from_num(6);
        assert_eq!(
            stance_refusal(&arch),
            None,
            "the archetype's sight 6 bounds it"
        );
        Ok(())
    }

    /// P-5 (plan `2026-12-14-morph-sections`, the authored half): a `Collide` tick at or beyond
    /// its channel is refused in either direction, one below it loads, and a mode whose switch
    /// changes no collision class may author none.
    #[test]
    fn a_collide_tick_lies_inside_a_class_changing_channel() -> TestResult {
        let none = StanceOrders {
            stop: false,
            hold_position: false,
            attack: AttackCommand::None,
        };
        let mut arch = digger(none)?;
        // `dug` enters in 5 ticks and leaves in 4, from the ground class to the burrowed one.
        for (collide, refused) in [(4, false), (5, true), (6, true)] {
            arch.modes[0].collide_ticks = Some(collide);
            let expected = refused.then_some("modes.dug.collide_ticks");
            assert_eq!(
                stance_refusal(&arch).as_deref(),
                expected,
                "enter {collide}"
            );
        }
        arch.modes[0].collide_ticks = Some(0);
        for (collide, refused) in [(3, false), (4, true)] {
            arch.modes[0].leave_collide_ticks = Some(collide);
            let expected = refused.then_some("modes.dug.leave_collide_ticks");
            assert_eq!(
                stance_refusal(&arch).as_deref(),
                expected,
                "leave {collide}"
            );
        }
        arch.modes[0].leave_collide_ticks = None;
        // An unburrowed stance on the default plane keeps the ground class: no section.
        arch.modes[0].burrowed = false;
        assert_eq!(
            stance_refusal(&arch).as_deref(),
            Some("modes.dug.collide_ticks"),
            "the class does not change"
        );
        arch.modes[0].collide_ticks = None;
        assert_eq!(stance_refusal(&arch), None);
        Ok(())
    }

    /// P-10 (plan `2026-12-15-swarm-playable` D-8): a footprint loads on a structure's mode
    /// entered by an automatic switch alone, with or without a `footprint_ticks` below its
    /// channel; it is refused on a unit's mode, on a mode a command or an `auto_leave` or an
    /// energy drain can leave, and with `footprint_ticks` at or past the channel; a
    /// `footprint_ticks` without a footprint is refused. Each refusal names its field.
    #[test]
    fn a_footprint_belongs_to_a_structure_mode_with_no_leave_path() -> TestResult {
        let row = |extra: &str| -> Result<UnitModeSpecDef, ron::error::SpannedError> {
            ron::from_str(&format!(
                "(mode_name: \"buried\", cast_ticks: 18, leave_cast_ticks: 0, \
                 cast_random_delay_max_ticks: 0.0, leave_random_delay_max_ticks: 0.0, \
                 is_immobile: true, unpushable: true, \
                 orders: (stop: false, hold_position: false, attack: None), {extra})"
            ))
        };
        let burrow = |automatic: bool| -> Result<AbilitySpec, ron::error::SpannedError> {
            ron::from_str(&format!(
                "(name: \"Burrow\", target_kind: ToggleMode, energy_cost: 0.0, \
                 cooldown_ticks: 0, cast_range: 0.0, \
                 effect: SwitchMode(mode_name: \"buried\"), usage: (automatic: {automatic}))"
            ))
        };
        let field = |structure: bool, mode: UnitModeSpecDef, automatic: bool| {
            let abilities = [burrow(automatic)?];
            Ok::<_, ron::error::SpannedError>(
                match validate_mode_footprints("row", structure, &[mode], &abilities) {
                    Err(SimCoreError::CatalogInvalidValue { field, .. }) => Some(field),
                    _ => None,
                },
            )
        };
        let open = "footprint: Some(Underground)";
        assert_eq!(
            field(true, row(open)?, true)?,
            None,
            "the tumor's shape loads"
        );
        assert_eq!(
            field(
                true,
                row(&format!("{open}, footprint_ticks: Some(17)"))?,
                true
            )?,
            None,
            "a tick inside the channel loads"
        );
        let footprint = Some("modes.buried.footprint".to_owned());
        let ticks = Some("modes.buried.footprint_ticks".to_owned());
        assert_eq!(field(false, row(open)?, true)?, footprint, "a unit row");
        assert_eq!(
            field(true, row(open)?, false)?,
            footprint,
            "a command leaves it"
        );
        let leave = "auto_leave: Some((range: 1.0, ground: true, air: false, structures: false))";
        assert_eq!(
            field(true, row(&format!("{open}, {leave}"))?, true)?,
            footprint,
            "an automatic leave"
        );
        assert_eq!(
            field(
                true,
                row(&format!("{open}, energy_cost_per_second: 1.0"))?,
                true
            )?,
            footprint,
            "an energy drain ends the mode"
        );
        for at in [18, 19] {
            assert_eq!(
                field(
                    true,
                    row(&format!("{open}, footprint_ticks: Some({at})"))?,
                    true
                )?,
                ticks,
                "footprint_ticks {at} of an 18-tick channel"
            );
        }
        assert_eq!(
            field(true, row("footprint_ticks: Some(3)")?, true)?,
            ticks,
            "a tick without a footprint"
        );
        // The shipped catalog loads its one open-footprint stance, on a structure (D-8).
        let catalogs = crate::test_support::shipped_catalogs();
        let opened: Vec<_> = catalogs
            .units
            .archetypes()
            .filter(|arch| {
                arch.modes
                    .iter()
                    .any(|mode| mode.footprint == Some(sim_types::ModeFootprint::Underground))
            })
            .collect();
        assert!(!opened.is_empty(), "a shipped stance opens its footprint");
        assert!(opened
            .iter()
            .all(|arch| matches!(arch.shape, sim_types::ShapeKind::BuildingDome { .. })));
        Ok(())
    }

    /// P-5: the RON loader reads a stance's ability list, regeneration and sight; a negative
    /// regeneration is refused naming its field, and a structure's mode authors none.
    #[test]
    fn the_loader_reads_and_checks_the_stance_fields() -> TestResult {
        let factions = crate::test_support::shipped_factions();
        let units = include_str!("../../../../assets/catalog/units.ron");
        let structures = include_str!("../../../../assets/catalog/structures.ron");
        let mode = "mode_name: \"burrowed\",";
        // The first burrowed mode that authors none of the stance fields (the shipped burrow rows
        // of plan WP3 author them); the switch that names it follows in the same entry.
        let at = units
            .match_indices(mode)
            .map(|(at, _)| at)
            .find(|&at| {
                let block = &units[at + mode.len()..];
                let block = &block[..block.find("mode_name:").unwrap_or(block.len())];
                [
                    "abilities: Only",
                    "hp_regen_per_tick",
                    "sight_radius_override",
                ]
                .iter()
                .all(|field| !block.contains(field))
            })
            .ok_or("a burrowed mode without stance fields")?;
        let load = |added: &str| {
            let edited = format!(
                "{}{}",
                &units[..at],
                units[at..].replacen(mode, &format!("{mode} {added}"), 1)
            );
            UnitCatalog::from_ron_str_bundle(&factions, &edited, structures)
        };
        let loaded = load(
            "abilities: Only([]), hp_regen_per_tick: Some(0.28), sight_radius_override: Some(4.0),",
        )?;
        // The edited stance is the one that sees 4 and regenerates 0.28 (no shipped one does both).
        let stance = loaded
            .archetypes()
            .filter_map(|arch| arch.get_mode("burrowed"))
            .find(|stance| {
                stance.sight_radius_override == Some(SimScalar::from_num(4))
                    && stance.hp_regen_per_tick == Some(SimScalar::from_f32_lossy(0.28))
            })
            .ok_or("the edited burrowed mode")?;
        assert_eq!(stance.abilities, StanceAbilities::Only(Vec::new()));
        assert_eq!(
            stance.hp_regen_per_tick,
            Some(SimScalar::from_f32_lossy(0.28))
        );
        assert_eq!(stance.sight_radius_override, Some(SimScalar::from_num(4)));
        for (added, field) in [
            (
                "hp_regen_per_tick: Some(-0.5),",
                "modes.burrowed.hp_regen_per_tick",
            ),
            (
                "abilities: Only([\"No Such Ability\"]),",
                "modes.burrowed.abilities[0]",
            ),
        ] {
            let refused = load(added).err();
            assert!(
                matches!(&refused, Some(SimCoreError::CatalogInvalidValue { field: named, .. }) if named == field),
                "{added}: {refused:?}"
            );
        }
        let structure =
            structures.replacen(mode, &format!("{mode} hp_regen_per_tick: Some(0.1),"), 1);
        let refused = UnitCatalog::from_ron_str_bundle(&factions, units, &structure).err();
        assert!(
            matches!(&refused, Some(SimCoreError::CatalogInvalidValue { field, .. }) if field == "modes.burrowed"),
            "a structure's mode regenerates as its archetype: {refused:?}"
        );
        Ok(())
    }
}
