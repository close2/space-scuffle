//! The archetype gates the simulation itself publishes `Walk` and `Attack` by.
//!
//! # Responsibility
//! Owns the catalog-data predicates of [`UnitArchetype`]: whether an entity of it can ever
//! move ([`UnitArchetype::can_ever_move`]), whether it can ever hold a weapon
//! ([`UnitArchetype::can_ever_be_armed`]), whether it carries a healer ability
//! ([`UnitArchetype::can_ever_heal`]), whether it can ever show `Attack`
//! ([`UnitArchetype::can_ever_show_attack`]), and whether a healer of it shows `Attack` while it
//! restores a target in reach ([`UnitArchetype::shows_attack_while_healing`], plan
//! `2026-12-16-heal-and-repair` D-10, Amendment 1, and its Q0238 (b) follow-up).
//!
//! # How it fits
//! `movement::locomotion` asks [`UnitArchetype::shows_attack_while_healing`] when it chooses the
//! animation state of a committed healer, so these gates are simulation code and cannot live in
//! `asset_baker` (charter §5: `sim_core` depends on no later crate). The baker's rule of which
//! clips an archetype publishes (`asset_baker::publishable_actions`, plan
//! `2026-12-19-gate-boundary-and-sim-split` Amendment 1) calls `can_ever_move` and
//! `can_ever_show_attack`, so both layers answer the question from one definition.
//!
//! # Invariants
//! - The predicates read catalog data only and never name an identity.
//! - They over-approximate, never under-approximate: a state they allow may be unreachable in a
//!   match, a state they refuse is never published.

use crate::catalog::UnitArchetype;
use sim_types::AbilityEffectSpec;

impl UnitArchetype {
    /// Whether an entity of this archetype can ever be mobile, so that locomotion runs for it.
    ///
    /// True when it is mobile by default or when one of its modes clears `is_immobile` (a
    /// burrow is such a mode: leaving it restores the default stance).
    #[must_use]
    pub fn can_ever_move(&self) -> bool {
        !self.is_immobile_by_default() || self.modes.iter().any(|mode| !mode.is_immobile)
    }

    /// Whether an entity of this archetype can ever hold a weapon: its own, or one a mode or a
    /// siege toggle installs.
    #[must_use]
    pub fn can_ever_be_armed(&self) -> bool {
        self.weapon.is_some()
            || self.ground_weapon.is_some()
            || self.air_weapon.is_some()
            || self.modes.iter().any(|mode| {
                matches!(mode.ground_weapon_override, Some(Some(_)))
                    || matches!(mode.air_weapon_override, Some(Some(_)))
            })
            || self
                .abilities
                .iter()
                .any(|ability| matches!(ability.effect, AbilityEffectSpec::SiegeModeToggle { .. }))
    }

    /// Whether this archetype carries an ability whose effect is a healer (plan
    /// `2026-12-16-heal-and-repair` D-1): the Repair Shuttle's Heal, the Welder Drone's Repair.
    #[must_use]
    pub fn can_ever_heal(&self) -> bool {
        self.abilities
            .iter()
            .any(|ability| ability.effect.healer().is_some())
    }

    /// Whether an entity of this archetype can ever be shown in the `Attack` state: it can move
    /// (locomotion writes `Attack`), and it can hold a weapon or it heals (plan
    /// `2026-12-16-heal-and-repair` D-10, Amendment 1; Q0238 (b): a healer's Attack clip shows its
    /// heal, such as the Repair Shuttle's nanite beam).
    #[must_use]
    pub fn can_ever_show_attack(&self) -> bool {
        self.can_ever_move() && (self.can_ever_be_armed() || self.can_ever_heal())
    }

    /// Whether a unit of this archetype shows `Attack` while it restores a target in reach (plan
    /// `2026-12-16-heal-and-repair` D-10, Amendment 1): exactly when `Attack` is in its published
    /// set ([`Self::can_ever_show_attack`]). Since Q0238 (b) every mobile healer publishes it, so
    /// every healer that locomotion moves shows its Attack clip while it restores.
    #[must_use]
    pub fn shows_attack_while_healing(&self) -> bool {
        self.can_ever_show_attack()
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use crate::test_support::shipped_catalogs;

    #[test]
    fn a_shipped_structure_without_modes_or_weapons_never_moves_nor_attacks() {
        let catalogs = shipped_catalogs();
        let idle = catalogs
            .units
            .archetypes()
            .find(|a| {
                a.is_immobile_by_default()
                    && a.modes.is_empty()
                    && a.abilities.is_empty()
                    && a.weapon.is_none()
                    && a.ground_weapon.is_none()
                    && a.air_weapon.is_none()
            })
            .map(|a| {
                (
                    a.can_ever_move(),
                    a.can_ever_be_armed(),
                    a.shows_attack_while_healing(),
                )
            });
        assert_eq!(idle, Some((false, false, false)));
    }

    #[test]
    fn a_healer_shows_attack_only_when_it_can_move_and_be_armed_or_heal() {
        let catalogs = shipped_catalogs();
        let mut mobile_armed = 0;
        let mut unarmed_healers = 0;
        for archetype in catalogs.units.archetypes() {
            assert_eq!(
                archetype.shows_attack_while_healing(),
                archetype.can_ever_move()
                    && (archetype.can_ever_be_armed() || archetype.can_ever_heal()),
                "{}",
                archetype.slug
            );
            if archetype.shows_attack_while_healing() {
                mobile_armed += 1;
            }
            if archetype.can_ever_heal()
                && archetype.can_ever_move()
                && !archetype.can_ever_be_armed()
            {
                assert!(archetype.shows_attack_while_healing(), "{}", archetype.slug);
                unarmed_healers += 1;
            }
        }
        assert!(
            mobile_armed > 0,
            "the shipped catalog has armed mobile units"
        );
        assert!(
            unarmed_healers > 0,
            "the shipped catalog has a mobile healer with no weapon (Q0238 (b))"
        );
    }

    #[test]
    fn stripping_the_healer_ability_of_an_unarmed_healer_hides_its_attack() {
        let catalogs = shipped_catalogs();
        let healer = catalogs
            .units
            .archetypes()
            .find(|a| a.can_ever_heal() && !a.can_ever_be_armed() && a.can_ever_move())
            .expect("invariant: the shipped catalog has a mobile healer with no weapon")
            .clone();
        assert!(healer.can_ever_show_attack());
        let mut stripped = healer;
        stripped
            .abilities
            .retain(|ability| ability.effect.healer().is_none());
        assert!(!stripped.can_ever_heal());
        assert!(!stripped.can_ever_show_attack());
        assert!(!stripped.shows_attack_while_healing());
    }

    #[test]
    fn stripping_every_weapon_source_disarms_an_archetype_and_restoring_one_arms_it() {
        let catalogs = shipped_catalogs();
        let armed = catalogs
            .units
            .archetypes()
            .find(|a| a.can_ever_move() && a.weapon.is_some())
            .expect("invariant: the shipped catalog has a mobile unit with a weapon")
            .clone();
        let mut stripped = armed.clone();
        stripped.weapon = None;
        stripped.ground_weapon = None;
        stripped.air_weapon = None;
        stripped.modes.clear();
        stripped.abilities.clear();
        assert!(!stripped.can_ever_be_armed());
        assert!(!stripped.shows_attack_while_healing());
        assert!(stripped.can_ever_move() == armed.can_ever_move() || !stripped.modes.is_empty());
        stripped.weapon = armed.weapon.clone();
        assert!(stripped.can_ever_be_armed());
        assert!(stripped.shows_attack_while_healing());
    }
}
