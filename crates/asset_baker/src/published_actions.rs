//! Which animation states the simulation can publish for each archetype.
//!
//! The baker owns the media contract, so it owns this rule (plan
//! `2026-12-19-gate-boundary-and-sim-split` §6.3, WP-P1): a change to which clips an archetype
//! publishes is a media change, not a simulation change.
//!
//! # Responsibility
//! Owns the one rule that answers "can an entity of this archetype ever appear in a
//! [`RenderSnapshot`](sim_types::snapshot::RenderSnapshot) with this
//! [`AnimState`]?". A presentation layer that must hold media for every state it may be asked
//! to draw asks this module, instead of demanding every state of every identity.
//!
//! # How it fits
//! In `sim_core`, `Entity::current_anim` is the only source of
//! `BubbleRenderInstance::anim_state`. It is written in exactly these places, and each rule below
//! names the capability that gates it:
//!
//! | State | Writer | Gate |
//! |---|---|---|
//! | `Idle` | `Entity::from_archetype`, every task end, arrival | none: every entity starts idle |
//! | `Constructing` | `production::construction`, when a foundation is placed | a `Build` order, admitted only for a builder that [`UnitArchetype::can_raise`] the structure, or a `PlaceStructure` cast for a structure `placed_by_ability` (plan `2026-12-02-creep` D-10) |
//! | `Walk` | `movement::locomotion::step_toward` | the actor is not `is_immobile` on that tick |
//! | `Attack` | `movement::locomotion`, in range during a weapon windup or backswing, or a committed healer in reach of its target (plan `2026-12-16-heal-and-repair` D-10, Amendment 1) | the actor is not immobile and has a weapon or a healer ability ([`UnitArchetype::can_ever_show_attack`]; Q0238 (b): a healer's Attack clip shows its heal) |
//! | `Cast` | `economy::harvest` at a node, `production::construction` at a foundation | `capabilities.harvester` or `capabilities.can_construct()` |
//! | `Die` | none | a dying entity leaves the snapshot; its shatter is a combat event |
//!
//! Locomotion returns early for an immobile actor, so neither `Walk` nor `Attack` can be written
//! for it. An entity is mobile when its archetype is not immobile by default, when a declared
//! mode clears `is_immobile`, or when a burrow toggle can lift it out of the ground.
//!
//! # Invariants
//! - The rule reads catalog data only: shapes, speeds, weapons, modes, abilities and
//!   capabilities. It never names an identity.
//! - It may over-approximate, never under-approximate: a state it leaves out can never be
//!   published. `published_actions_tests.rs` in this crate checks that against what real
//!   worlds emit.

use sim_core::{UnitArchetype, UnitCatalog};
use sim_types::AnimState;

/// A set of [`AnimState`]s, stored as one bit per state in declaration order.
///
/// `Copy` and allocation-free, so a presentation layer can keep one per identity and test it
/// every frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ActionSet(u8);

impl ActionSet {
    /// The empty set.
    pub const EMPTY: Self = Self(0);

    /// Bit of `action` in the set.
    const fn bit(action: AnimState) -> u8 {
        1 << action as u8
    }

    /// Returns this set with `action` added.
    #[must_use]
    pub const fn with(self, action: AnimState) -> Self {
        Self(self.0 | Self::bit(action))
    }

    /// Returns this set with `action` added when `present` is true.
    #[must_use]
    pub const fn with_if(self, action: AnimState, present: bool) -> Self {
        if present {
            self.with(action)
        } else {
            self
        }
    }

    /// Whether `action` is in the set.
    #[must_use]
    pub const fn contains(self, action: AnimState) -> bool {
        self.0 & Self::bit(action) != 0
    }

    /// The members, in [`AnimState::ALL`] order.
    pub fn iter(self) -> impl Iterator<Item = AnimState> {
        AnimState::ALL
            .into_iter()
            .filter(move |&action| self.contains(action))
    }
}

/// Whether an entity of `archetype` can ever be mobile, so that locomotion runs for it.
///
/// True when it is mobile by default or when one of its modes clears `is_immobile` (a
/// burrow is such a mode: leaving it restores the default stance). The predicate lives in
/// `sim_core` ([`UnitArchetype::can_ever_move`]) because locomotion publishes `Attack` for a
/// healer by the same gate; this function is the baker's name for it.
#[must_use]
pub fn can_ever_move(archetype: &UnitArchetype) -> bool {
    archetype.can_ever_move()
}

/// Whether an entity of `archetype` can ever hold a weapon: its own, or one a mode or a siege
/// toggle installs (see [`UnitArchetype::can_ever_be_armed`]).
#[must_use]
pub fn can_ever_be_armed(archetype: &UnitArchetype) -> bool {
    archetype.can_ever_be_armed()
}

/// Every animation state the simulation can publish for an entity of `archetype`.
///
/// `archetype` should belong to `catalog`: `Constructing` depends on whether any archetype
/// there can raise it. See the module table for each rule.
#[must_use]
pub fn publishable_actions(catalog: &UnitCatalog, archetype: &UnitArchetype) -> ActionSet {
    // A structure that is offered to nobody for now keeps its media.
    let raised = archetype.placed_by_ability
        || archetype.not_offered
        || catalog
            .archetypes()
            .any(|builder| builder.can_raise(archetype));
    let mobile = can_ever_move(archetype);
    let casts =
        archetype.capabilities.harvester.is_some() || archetype.capabilities.can_construct();
    ActionSet::EMPTY
        .with(AnimState::Idle)
        .with_if(AnimState::Constructing, raised)
        .with_if(AnimState::Walk, mobile)
        .with_if(AnimState::Attack, archetype.can_ever_show_attack())
        .with_if(AnimState::Cast, casts)
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use sim_types::ShapeKind;

    fn shipped() -> UnitCatalog {
        UnitCatalog::from_ron_str_bundle(
            &sim_fixtures::shipped_factions(),
            include_str!("../../../assets/catalog/units.ron"),
            include_str!("../../../assets/catalog/structures.ron"),
        )
        .expect("the shipped catalog loads")
    }

    #[test]
    fn a_set_holds_exactly_what_was_added() {
        let set = ActionSet::EMPTY
            .with(AnimState::Walk)
            .with_if(AnimState::Die, false)
            .with_if(AnimState::Cast, true);
        assert_eq!(
            set.iter().collect::<Vec<_>>(),
            [AnimState::Walk, AnimState::Cast]
        );
        for action in AnimState::ALL {
            assert_eq!(
                set.contains(action),
                matches!(action, AnimState::Walk | AnimState::Cast)
            );
        }
        assert_eq!(ActionSet::EMPTY.iter().count(), 0);
    }

    #[test]
    fn no_identity_is_ever_asked_to_die_and_every_one_idles() {
        let catalog = shipped();
        for archetype in catalog.archetypes() {
            let set = publishable_actions(&catalog, archetype);
            assert!(set.contains(AnimState::Idle), "{}", archetype.slug);
            assert!(!set.contains(AnimState::Die), "{}", archetype.slug);
        }
    }

    #[test]
    fn every_mobile_healer_publishes_attack_even_without_a_weapon() {
        let catalog = shipped();
        let mut unarmed = 0;
        for healer in catalog.archetypes().filter(|a| a.can_ever_heal()) {
            let set = publishable_actions(&catalog, healer);
            assert_eq!(
                set.contains(AnimState::Attack),
                can_ever_move(healer),
                "{}",
                healer.slug
            );
            if !can_ever_be_armed(healer) {
                unarmed += 1;
            }
        }
        assert!(
            unarmed > 0,
            "the shipped catalog has an unarmed healer (Q0238 (b))"
        );
    }

    #[test]
    fn a_shipped_dome_never_walks_or_attacks_and_is_always_raised() {
        let catalog = shipped();
        let domes = catalog
            .archetypes()
            .filter(|a| matches!(a.shape, ShapeKind::BuildingDome { .. }));
        let mut seen = 0;
        for dome in domes {
            seen += 1;
            let set = publishable_actions(&catalog, dome);
            assert!(!set.contains(AnimState::Walk), "{}", dome.slug);
            assert!(!set.contains(AnimState::Attack), "{}", dome.slug);
            assert!(set.contains(AnimState::Constructing), "{}", dome.slug);
        }
        assert!(seen > 0, "the shipped catalog has structures");
    }

    #[test]
    fn a_mobile_mode_frees_an_immobile_archetype() {
        let catalog = shipped();
        let anchored = catalog
            .archetypes()
            .find(|a| a.is_immobile_by_default() && a.modes.is_empty() && a.abilities.is_empty())
            .expect("the shipped catalog has an immobile archetype")
            .clone();
        assert!(!can_ever_move(&anchored));

        let mut moded = anchored.clone();
        moded.modes.push(sim_types::UnitModeSpec {
            mode_name: "uprooted".to_owned(),
            cast_ticks: 0,
            leave_cast_ticks: 0,
            cast_random_delay_max_ticks: sim_types::SimScalar::ZERO,
            leave_random_delay_max_ticks: sim_types::SimScalar::ZERO,
            is_immobile: false,
            unpushable: false,
            is_cloaked: false,
            burrowed: false,
            collision_class: None,
            sight_radius_override: None,
            detection_radius_override: None,
            ground_weapon_override: None,
            air_weapon_override: None,
            zone: None,
            locomotion: None,
            landing: None,
            scan_range_override: None,
            energy_cost_per_second: sim_types::SimScalar::ZERO,
            orders: sim_types::StanceOrders::ALL,
            abilities: sim_types::StanceAbilities::All,
            hp_regen_per_tick: None,
            interruptible_enter: false,
            interruptible_leave: false,
            glides_to_rest: false,
            collide_ticks: None,
            leave_collide_ticks: None,
            auto_leave: None,
            footprint: None,
            footprint_ticks: None,
        });
        assert!(can_ever_move(&moded));
        assert!(!can_ever_move(&anchored));
    }
}
