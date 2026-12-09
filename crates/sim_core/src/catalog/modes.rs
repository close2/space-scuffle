//! Validation of what a mode may author beyond its stance flags (plan
//! `2026-12-08-liberator-defender-viking-landing` D-2): a zone (D-3) and the abilities that
//! enter it.
//!
//! # Responsibility
//! Checks, when `units.ron` loads, the rules that tie a mode's zone to the archetype's other
//! data: the zoned mode anchors the unit and carries a ground weapon, exactly one player's
//! `ToggleMode` ability with a positive `cast_range` enters it, the zone's distances are
//! positive, and no other mode toggle has a cast range.
//!
//! # How it fits
//! `validation.rs` checks each mode on its own (`UnitModeSpecDef::validate`) and then calls
//! [`validate_mode_zones`] for every unit archetype with its modes and abilities; a structure's
//! modes refuse a zone there. The simulation reads the zone through `world::mode_zone`.
//!
//! # Invariants
//! - A loaded zoned mode is immobile, replaces the ground weapon and is entered by exactly one
//!   player-cast switch whose `cast_range` is positive, so its point is approached as a
//!   targeted cast's is.
//! - Every refusal is a typed [`SimCoreError::CatalogInvalidValue`] naming the field.

use super::{LandingDef, ModeZoneDef, StanceLocomotionDef, UnitModeSpecDef};
use crate::error::{SimCoreError, SimResult};
use sim_types::MoverType;
use sim_types::{AbilityEffectSpec, AbilitySpec, AbilityTargetKind};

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
/// ([`zone_values`]); a zoned mode is immobile and replaces its ground weapon; exactly one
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
            if ability.cast_range > sim_types::SimScalar::ZERO && mode.zone.is_none() {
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
        if only.cast_range <= sim_types::SimScalar::ZERO || only.usage.automatic {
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
/// locomotion puts the unit on another plane; a ground locomotion on an air archetype needs a
/// landing, and a landing needs a ground locomotion; speeds are finite and non-negative, turn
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
            if !mode
                .locomotion
                .as_ref()
                .is_some_and(|motion| motion.mover_type == MoverType::Ground)
            {
                return Err(invalid(
                    definition,
                    &format!("{prefix}.landing"),
                    "a landing leads into a ground locomotion",
                ));
            }
        }
        let Some(motion) = &mode.locomotion else {
            continue;
        };
        let field = format!("{prefix}.locomotion");
        locomotion_values(definition, &field, motion, collision_radius)?;
        if motion.mover_type == plane {
            return Err(invalid(
                definition,
                &field,
                "a stance's locomotion puts the unit on another plane",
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
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::validate_mode_zones;
    use crate::catalog::UnitModeSpecDef;
    use crate::error::SimCoreError;
    use sim_types::AbilitySpec;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// A zoned mode row in RON, with `edit` applied to its text.
    fn mode(edit: (&str, &str)) -> Result<UnitModeSpecDef, ron::error::SpannedError> {
        let text = "(mode_name: \"zoned\", cast_ticks: 73, leave_cast_ticks: 28, \
                    cast_random_delay_max_ticks: 0.0, leave_random_delay_max_ticks: 0.0, \
                    is_immobile: true, unpushable: true, \
                    orders: (stop: true, hold_position: false, attack: Attack), \
                    ground_weapon_override: Some(Some(WEAPON)), \
                    zone: Some((radius: 5.0, filter: (planes: [Ground], structures: Exclude), \
                    leash: 9.0, reveal_radius: Some(5.5))))";
        let weapon = "(name: \"Zone Cannon\", visual_kind: Hitscan, \
                      target_flags: (bits: 255), min_range: 0.0, max_range: 10.0, \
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
            (
                ("is_immobile: true", "is_immobile: false"),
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
}
