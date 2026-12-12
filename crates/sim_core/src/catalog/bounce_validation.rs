//! Catalog validation of bounce chains (plan `2026-11-05-sc2-deviation-fixes` `WP8d`, B-20).
//!
//! # Responsibility
//! Refuses, with a typed [`crate::error::SimCoreError::CatalogInvalidValue`] naming the slug and the field
//! `<weapon>.bounce.<field>`, every bounce chain the combat phase could not run as its rule
//! states: a search radius outside `(0, 16]`, no step or more than [`MAX_BOUNCE_STEPS`], a
//! negative damage or upgrade, and a chain on a weapon whose landing does something the chain's
//! rule does not cover.
//!
//! # How it fits
//! `UnitCatalog::validate` calls [`UnitCatalog::validate_bounces`] on the loaded catalog, after
//! every weapon (modes included) is converted to fixed point, so a stale or malformed row fails
//! to load. The combat phase ([`crate::combat_resolution`]) relies on these rules: a bouncing
//! weapon launches a missile at a constant speed, so every missile of its chain flies that
//! speed; it has no area, so a landing strikes only its target; and it creates no unit and
//! starts no launch channel, so a landing has no other outcome to order the bounce against.
//!
//! # Invariants
//! A validated chain has `0 < search_radius <= 16`, 1 to [`MAX_BOUNCE_STEPS`] steps, every
//! damage and upgrade per level at least 0, and sits on a weapon with a `projectile_speed`, no
//! missile movers, no splash, no impact spawn and no magazine launch.

use super::strike_validation::weapons_of;
use super::validation::invalid;
use super::UnitCatalog;
use crate::error::SimResult;
use sim_types::{BounceSpec, SimScalar, WeaponSpec, MAX_BOUNCE_STEPS};

/// Greatest search radius of a bounce, world units: the bound every effect search keeps.
const MAX_BOUNCE_SEARCH_RADIUS: i32 = 16;

impl UnitCatalog {
    /// Every bounce chain, on any weapon of any archetype (its modes' weapons included), keeps
    /// the rules of this module's invariants.
    ///
    /// # Errors
    /// [`crate::error::SimCoreError::CatalogInvalidValue`] on the archetype's `<weapon>.bounce.<field>` with
    /// the first broken rule.
    pub(super) fn validate_bounces(&self) -> SimResult<()> {
        for archetype in self.archetypes() {
            for weapon in weapons_of(archetype) {
                let Some(bounce) = &weapon.bounce else {
                    continue;
                };
                if let Some((name, reason)) = broken_rule(weapon, bounce) {
                    return Err(invalid(
                        &archetype.slug,
                        &format!("{}.bounce.{name}", weapon.name),
                        reason,
                    ));
                }
            }
        }
        Ok(())
    }
}

/// The field and reason of the first rule `bounce`, on `weapon`, breaks; `None` when it keeps
/// them all.
fn broken_rule(weapon: &WeaponSpec, bounce: &BounceSpec) -> Option<(&'static str, &'static str)> {
    let steps_hold = bounce
        .steps
        .iter()
        .all(|step| step.damage >= SimScalar::ZERO && step.upgrade_per_level >= SimScalar::ZERO);
    let rules: [(bool, &'static str, &'static str); 8] = [
        (
            bounce.search_radius > SimScalar::ZERO
                && bounce.search_radius <= SimScalar::from_i32(MAX_BOUNCE_SEARCH_RADIUS),
            "search_radius",
            "a bounce's search radius lies in (0, 16] world units",
        ),
        (
            (1..=MAX_BOUNCE_STEPS).contains(&bounce.steps.len()),
            "steps",
            "a bounce chain has 1 to MAX_BOUNCE_STEPS steps",
        ),
        (
            steps_hold,
            "steps",
            "a bounce's damage and upgrade per level are at least 0",
        ),
        (
            weapon.projectile_speed.is_some(),
            "projectile_speed",
            "only a missile weapon bounces: each bounce is a missile at the weapon's speed",
        ),
        (
            weapon.missile_movers.is_empty(),
            "missile_movers",
            "a bouncing weapon's missiles fly one constant speed",
        ),
        (
            weapon.splash.is_none(),
            "splash",
            "a bouncing weapon has no area: a landing strikes only its target",
        ),
        (
            weapon.impact_spawn.is_none(),
            "impact_spawn",
            "a bouncing weapon's missile creates no unit",
        ),
        (
            weapon.magazine_launch.is_none(),
            "magazine_launch",
            "a launch weapon fires no missile to bounce",
        ),
    ];
    rules
        .into_iter()
        .find(|(holds, _, _)| !holds)
        .map(|(_, name, reason)| (name, reason))
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    //! Plan `2026-11-05-sc2-deviation-fixes` `WP8d`: the shipped catalog validates, and every rule
    //! is refused at the field it names.

    use super::super::strike_validation::weapons_of;
    use crate::error::{SimCoreError, SimResult};
    use sim_types::{
        BounceSpec, BounceStep, SimScalar, SplashCliff, SplashImpact, SplashShape, SplashSpec,
        WeaponSpec, MAX_BOUNCE_STEPS,
    };

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// An edit of a weapon.
    type Edit = fn(&mut WeaponSpec);

    fn field<T>(result: SimResult<T>) -> String {
        match result {
            Err(SimCoreError::CatalogInvalidValue { field, .. }) => field,
            Err(other) => format!("other error: {other}"),
            Ok(_) => "accepted".to_owned(),
        }
    }

    /// A well-formed chain: radius 3, two steps of 3 and 1.
    fn chain() -> BounceSpec {
        let step = |damage| BounceStep {
            damage: SimScalar::from_i32(damage),
            upgrade_per_level: SimScalar::ZERO,
        };
        BounceSpec {
            search_radius: SimScalar::from_i32(3),
            steps: vec![step(3), step(1)],
        }
    }

    /// Each edit of a well-formed chain on a shipped constant-speed missile weapon (made its
    /// archetype's only weapon) is refused at the field it names; the unedited chain is accepted.
    #[test]
    #[allow(clippy::too_many_lines, reason = "one table of cases, each a rule")]
    fn every_bounce_rule_is_refused_naming_its_field() -> TestResult {
        let mut catalogs = crate::test_support::shipped_catalogs();
        let units = &mut catalogs.units;
        assert_eq!(field(units.validate_bounces()), "accepted");
        let shooter = units
            .archetypes()
            .find(|a| {
                a.weapon.as_ref().is_some_and(|w| {
                    w.projectile_speed.is_some()
                        && w.missile_movers.is_empty()
                        && w.splash.is_none()
                        && w.impact_spawn.is_none()
                        && w.magazine_launch.is_none()
                })
            })
            .map(|a| a.unit_type_id)
            .ok_or("the shipped catalog has a plain missile weapon")?;
        let name = units
            .get(shooter)?
            .weapon
            .as_ref()
            .ok_or("armed")?
            .name
            .clone();
        let edits: [(Edit, &str); 9] = [
            (|_| {}, "accepted"),
            (
                |w| {
                    if let Some(b) = w.bounce.as_mut() {
                        b.search_radius = SimScalar::ZERO;
                    }
                },
                "search_radius",
            ),
            (
                |w| {
                    if let Some(b) = w.bounce.as_mut() {
                        b.search_radius = SimScalar::from_i32(16) + SimScalar::from_raw(1);
                    }
                },
                "search_radius",
            ),
            (
                |w| {
                    if let Some(b) = w.bounce.as_mut() {
                        b.steps.clear();
                    }
                },
                "steps",
            ),
            (
                |w| {
                    if let Some(b) = w.bounce.as_mut() {
                        let step = b.steps[0];
                        b.steps = vec![step; MAX_BOUNCE_STEPS + 1];
                    }
                },
                "steps",
            ),
            (
                |w| {
                    if let Some(b) = w.bounce.as_mut() {
                        b.steps[1].damage = -SimScalar::ONE;
                    }
                },
                "steps",
            ),
            (|w| w.projectile_speed = None, "projectile_speed"),
            (
                |w| {
                    w.splash = Some(SplashSpec {
                        requires_weapon_range: false,
                        zones: Vec::new(),
                        shape: SplashShape::Circle,
                        friendly_fire: false,
                        offset_by_unit_radius: false,
                        impact: SplashImpact::Target,
                        target_radius_below: None,
                        cliff: SplashCliff::default(),
                        strike_target_on_other_level: false,
                    });
                },
                "splash",
            ),
            (
                |w| {
                    if let Some(b) = w.bounce.as_mut() {
                        b.steps[0].upgrade_per_level = -SimScalar::ONE;
                    }
                },
                "steps",
            ),
        ];
        for (edit, expected) in edits {
            let saved = units.get(shooter)?.clone();
            // The edited weapon is the archetype's only one, so no other weapon decides.
            let arch = units.get_mut(shooter)?;
            arch.ground_weapon = None;
            arch.air_weapon = None;
            arch.modes.clear();
            let weapon = arch.weapon.as_mut().ok_or("armed")?;
            weapon.bounce = Some(chain());
            edit(weapon);
            let want = if expected == "accepted" {
                expected.to_owned()
            } else {
                format!("{name}.bounce.{expected}")
            };
            assert_eq!(field(units.validate_bounces()), want);
            *units.get_mut(shooter)? = saved;
        }
        Ok(())
    }

    /// The rules see a mode's weapon too: a chain on an instant mode weapon is refused.
    #[test]
    fn a_chain_on_a_modes_weapon_is_validated() -> TestResult {
        let mut catalogs = crate::test_support::shipped_catalogs();
        let units = &mut catalogs.units;
        let moded = units
            .archetypes()
            .find(|a| {
                a.modes.iter().any(|m| {
                    m.ground_weapon_override
                        .as_ref()
                        .and_then(Option::as_ref)
                        .is_some_and(|w| w.projectile_speed.is_none())
                })
            })
            .map(|a| a.unit_type_id)
            .ok_or("a shipped mode with an instant ground weapon")?;
        let arch = units.get_mut(moded)?;
        let weapon = arch
            .modes
            .iter_mut()
            .filter_map(|m| m.ground_weapon_override.as_mut().and_then(Option::as_mut))
            .find(|w| w.projectile_speed.is_none())
            .ok_or("instant mode weapon")?;
        weapon.bounce = Some(chain());
        let expected = format!("{}.bounce.projectile_speed", weapon.name);
        let arch = units.get(moded)?;
        assert!(weapons_of(arch).any(|w| w.bounce.is_some()));
        assert_eq!(field(units.validate_bounces()), expected);
        Ok(())
    }
}
