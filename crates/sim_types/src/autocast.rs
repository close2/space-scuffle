//! Autocast switches: abilities a unit uses by itself, behind a per-unit switch the player
//! toggles (plan `2026-12-07-autocast-toggle` D-1, D-2, D-3; B-94).
//!
//! # Responsibility
//! `StarCraft` II 5.0.14 marks an ability the unit may use by itself with `Flags AutoCast` (the
//! player may switch the automatic use on and off with a right click on its button) and
//! `Flags AutoCastOn` (the switch is on when the unit is created): the Zealot's `Charge`
//! (`liberty` AbilData:3825–3834) and the Gateway's `UpgradeToWarpGate` (`voidmulti`
//! AbilData:1133–1138). This module names, as catalog data on the archetype, which of its
//! capabilities is such an ability ([`AutocastSpec`], [`AutocastSource`]), the identity of an
//! autocast in commands, state and views ([`AutocastKey`]: a capability kind, never a unit), and
//! the one per-unit switch word that holds every switch of a unit ([`AutocastMask`]).
//!
//! # How it fits
//! `sim_core`'s catalog reads a list of [`AutocastSpec`] from `capabilities.autocasts` of a unit
//! row in `units.ron` and from `autocasts` of a row in `structures.ron`, checks it against the
//! complete catalog and resolves each source to an [`AutocastKey`] by the slug index. The
//! simulation stores an [`AutocastMask`] on every entity (hashed), sets it at creation from
//! [`AutocastMask::at_creation`], carries it across a morph with [`AutocastMask::rebind`], and
//! changes it by `UnitOrder::SetAutocast`. The attack dash and the automatic morph read their
//! bit. Nothing but the mask is hashed: the specs are catalog data. No code names a unit (charter
//! §3.3).
//!
//! # Invariants
//! - Bit `i` of an entity's mask is the `i`-th autocast of its archetype, in authored order; an
//!   archetype declares at most [`MAX_AUTOCASTS`], and every bit at or beyond its count is zero.
//! - Two autocasts of one archetype never share a source (catalog validation), so a key names at
//!   most one bit of a unit.

use crate::ids::UnitTypeId;
use serde::{Deserialize, Serialize};

/// The most autocasts one archetype may declare: the bits of an [`AutocastMask`].
pub const MAX_AUTOCASTS: usize = 8;

/// One ability of an archetype the unit may use by itself, behind a per-unit switch the player
/// toggles (5.0.14 `Flags AutoCast`; plan `2026-12-07-autocast-toggle` D-1). Catalog data, not
/// hashed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AutocastSpec {
    /// The capability whose automatic use the switch gates.
    pub source: AutocastSource,
    /// The command card's name for the ability (`StarCraft` II's button name), display data only.
    pub name: String,
    /// Whether the switch is on when the unit is created (5.0.14 `Flags AutoCastOn`).
    pub on_at_creation: bool,
    /// The look of a toggle: `Some` for an ability the player switches with a left click on a
    /// button that names the action (5.0.14 `CAbilBehavior` with `Flags Toggle` and `On`/`Off`
    /// command buttons), `None` for a right click on an `AutoCast` button (plan
    /// `2026-12-07-autocast-toggle` A1, D-A3). Presentation data only: the simulation reads the
    /// source and the bit, never this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub toggle: Option<ToggleNames>,
}

/// The two captions of a toggle's button (plan `2026-12-07-autocast-toggle` A1, D-A3): the
/// action shown while the switch is off and the one shown while it is on. Neither is empty
/// (catalog validation).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToggleNames {
    /// The caption that switches the ability on (5.0.14 the `On` command's button name).
    pub enable: String,
    /// The caption that switches the ability off (5.0.14 the `Off` command's button name).
    pub disable: String,
}

/// The capability an autocast gates, as authored (RON). Resolved by the catalog into an
/// [`AutocastKey`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AutocastSource {
    /// The archetype's `attack_dash` capability (5.0.14 `Charge`): the dash an attack order
    /// triggers by itself.
    AttackDash,
    /// The archetype's queued morph into the archetype with this slug (5.0.14
    /// `UpgradeToWarpGate`): the morph an idle structure starts by itself.
    Morph(String),
    /// The acquisition exclusions of the archetype's weapons (`WeaponSpec::acquire_excludes`;
    /// 5.0.14 `VolatileBurstBuilding`, a `CAbilBehavior` toggle): while the switch is on, the
    /// unit's weapons also acquire by themselves the targets their exclusions name (plan
    /// `2026-12-07-autocast-toggle` A1, D-A2).
    AcquireExcluded,
    /// The leave of the archetype's mode with this name, when an enemy comes near (5.0.14's
    /// burrow-ups with `Flags AutoCast`, `AutoCastRange` and `AutoCastFilters`, e.g.
    /// `BurrowZerglingUp`, `liberty` AbilData:2758–2779): a unit settled in that mode whose switch
    /// is on leaves it by itself by the mode's [`crate::UnitModeSpec::auto_leave`] rule (plan
    /// `2026-12-12-sc2-mechanic-gaps` D-4).
    LeaveMode(String),
    /// The archetype's healer ability with this name (5.0.14 `MedivacHeal`'s and `Repair`'s
    /// `Flags AutoCast`): while the switch is on, the unit starts the ability by itself on a
    /// target its [`crate::HealerAutocast`] finds (plan `2026-12-16-heal-and-repair` D-6).
    Ability(String),
}

impl AutocastSource {
    /// Whether `self` and `other` gate the same capability: both the attack dash, both the
    /// acquisition exclusions, leaves of the same mode name, abilities of the same name, or
    /// morphs into
    /// the same slug under the catalog's lookup semantics (ASCII case ignored). On a loaded
    /// catalog this is exactly "they resolve to the same [`AutocastKey`]", so an archetype switch
    /// can compare two archetypes' lists without the catalog.
    #[must_use]
    pub fn same_capability(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::AttackDash, Self::AttackDash)
            | (Self::AcquireExcluded, Self::AcquireExcluded) => true,
            (Self::Morph(left), Self::Morph(right)) => left.eq_ignore_ascii_case(right),
            (Self::LeaveMode(left), Self::LeaveMode(right))
            | (Self::Ability(left), Self::Ability(right)) => left == right,
            _ => false,
        }
    }

    /// Whether this is the morph into the archetype with slug `slug` (ASCII case ignored).
    #[must_use]
    pub fn is_morph_into(&self, slug: &str) -> bool {
        matches!(self, Self::Morph(into) if into.eq_ignore_ascii_case(slug))
    }
}

/// An autocast's identity in commands, state and views: a capability kind, never a unit
/// identity (plan `2026-12-07-autocast-toggle` D-1, D-2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum AutocastKey {
    /// The attack dash ([`AutocastSource::AttackDash`]).
    AttackDash,
    /// The queued morph into `into` ([`AutocastSource::Morph`], resolved).
    Morph {
        /// The morph's target archetype.
        into: UnitTypeId,
    },
    /// The lifted acquisition exclusions ([`AutocastSource::AcquireExcluded`]).
    AcquireExcluded,
    /// The leave of a mode ([`AutocastSource::LeaveMode`], resolved): the mode's index in its
    /// archetype's `modes` (plan `2026-12-12-sc2-mechanic-gaps` D-4).
    LeaveMode {
        /// Index of the left mode in the archetype's `modes`.
        mode: u8,
    },
    /// A healer ability started by itself ([`AutocastSource::Ability`], resolved): the ability
    /// at `index` of the archetype `holder` (plan `2026-12-16-heal-and-repair` D-6, as built: the
    /// holder makes the key unambiguous in a selection of several healers, whose abilities may
    /// share an index).
    Ability {
        /// The archetype that declares the ability.
        holder: UnitTypeId,
        /// Index of the ability in the holder's `abilities`.
        index: u8,
    },
}

/// One unit's autocast switches: bit `i` is its archetype's `i`-th autocast, on when set (plan
/// `2026-12-07-autocast-toggle` D-3). Hashed as its `u8`.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct AutocastMask(u8);

impl AutocastMask {
    /// Every switch off.
    pub const NONE: Self = Self(0);

    /// The mask with exactly the bits of `bits` set (bit `i` is the `i`-th autocast).
    #[must_use]
    pub const fn from_bits(bits: u8) -> Self {
        Self(bits)
    }

    /// The raw bits, bit `i` the `i`-th autocast.
    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Whether the `index`-th autocast is on; `false` for an index of [`MAX_AUTOCASTS`] or more.
    #[must_use]
    pub const fn is_on(self, index: usize) -> bool {
        index < MAX_AUTOCASTS && self.0 & (1 << index) != 0
    }

    /// The mask with the `index`-th autocast set to `on`; unchanged for an index of
    /// [`MAX_AUTOCASTS`] or more (no such switch exists).
    #[must_use]
    pub const fn with(self, index: usize, on: bool) -> Self {
        if index >= MAX_AUTOCASTS {
            return self;
        }
        let bit = 1 << index;
        if on {
            Self(self.0 | bit)
        } else {
            Self(self.0 & !bit)
        }
    }

    /// The mask a unit of an archetype with `autocasts` is created with: each autocast's
    /// [`AutocastSpec::on_at_creation`] (5.0.14 `AutoCastOn`). Entries beyond [`MAX_AUTOCASTS`]
    /// (which validation refuses) are ignored.
    #[must_use]
    pub fn at_creation(autocasts: &[AutocastSpec]) -> Self {
        autocasts
            .iter()
            .enumerate()
            .fold(Self::NONE, |mask, (index, spec)| {
                mask.with(index, spec.on_at_creation)
            })
    }

    /// The mask a unit takes when its archetype changes from one with `from` to one with `to` (a
    /// morph's finish; plan D-3): for each autocast of `to`, `self`'s bit of the autocast of
    /// `from` with the same source if there is one, else the `to` entry's
    /// [`AutocastSpec::on_at_creation`]. Bits at or beyond `to`'s count are zero.
    #[must_use]
    pub fn rebind(self, from: &[AutocastSpec], to: &[AutocastSpec]) -> Self {
        to.iter()
            .enumerate()
            .take(MAX_AUTOCASTS)
            .fold(Self::NONE, |mask, (index, spec)| {
                let kept = from
                    .iter()
                    .take(MAX_AUTOCASTS)
                    .position(|old| old.source.same_capability(&spec.source))
                    .map_or(spec.on_at_creation, |old| self.is_on(old));
                mask.with(index, kept)
            })
    }

    /// Whether every switch is off; by reference for serde's `skip_serializing_if`.
    #[allow(
        clippy::trivially_copy_pass_by_ref,
        reason = "serde's skip_serializing_if passes a reference"
    )]
    #[must_use]
    pub const fn is_none(&self) -> bool {
        self.0 == 0
    }

    /// Whether no bit at or beyond `count` is set: the invariant of a unit whose archetype
    /// declares `count` autocasts.
    #[must_use]
    pub const fn fits(self, count: usize) -> bool {
        count >= MAX_AUTOCASTS || self.0 >> count == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(source: AutocastSource, on_at_creation: bool) -> AutocastSpec {
        AutocastSpec {
            source,
            name: "Name".to_owned(),
            on_at_creation,
            toggle: None,
        }
    }

    fn morph(slug: &str) -> AutocastSource {
        AutocastSource::Morph(slug.to_owned())
    }

    /// Bits set and clear independently; an index beyond the mask is never on and changes
    /// nothing.
    #[test]
    fn bits_set_and_clear_independently() {
        let mask = AutocastMask::NONE.with(0, true).with(3, true);
        assert_eq!(mask.bits(), 0b1001);
        assert!(mask.is_on(0) && mask.is_on(3) && !mask.is_on(1));
        assert_eq!(mask.with(0, false).bits(), 0b1000);
        assert_eq!(mask.with(8, true), mask);
        assert!(!AutocastMask::from_bits(0xFF).is_on(8));
        assert!(AutocastMask::from_bits(0xFF).is_on(7));
    }

    /// The creation mask is each entry's `on_at_creation`, in authored order.
    #[test]
    fn the_creation_mask_follows_the_defaults() {
        let list = [
            spec(AutocastSource::AttackDash, true),
            spec(morph("a"), false),
            spec(morph("b"), true),
        ];
        assert_eq!(AutocastMask::at_creation(&list).bits(), 0b101);
        assert_eq!(AutocastMask::at_creation(&[]), AutocastMask::NONE);
    }

    /// Plan P-7: keys declared by both lists keep their bit (wherever it sits), others take the
    /// target's default, and bits beyond the target's count are zero.
    #[test]
    fn a_rebind_keeps_shared_keys_and_defaults_the_rest() {
        let from = [
            spec(morph("x"), true),
            spec(AutocastSource::AttackDash, true),
            spec(morph("y"), true),
        ];
        // AttackDash off, both morphs on, plus a stray bit 5 that the target must not keep.
        let mask = AutocastMask::from_bits(0b10_0101);
        let to = [
            spec(AutocastSource::AttackDash, true),
            spec(morph("Z"), true),
            spec(morph("X"), false),
        ];
        let rebound = mask.rebind(&from, &to);
        assert!(!rebound.is_on(0), "the shared dash keeps its off bit");
        assert!(
            rebound.is_on(1),
            "a new key takes the target's default (on)"
        );
        assert!(
            rebound.is_on(2),
            "a shared morph keeps its on bit, case aside"
        );
        assert!(rebound.fits(3));
        assert_eq!(rebound.bits(), 0b110);
        assert_eq!(mask.rebind(&from, &[]), AutocastMask::NONE);
        let defaults_off = [spec(morph("w"), false)];
        assert_eq!(
            AutocastMask::from_bits(0xFF).rebind(&from, &defaults_off),
            AutocastMask::NONE
        );
    }

    /// `fits` holds exactly when no bit at or beyond the count is set.
    #[test]
    fn fits_checks_the_bits_beyond_the_count() {
        assert!(AutocastMask::from_bits(0b11).fits(2));
        assert!(!AutocastMask::from_bits(0b100).fits(2));
        assert!(AutocastMask::NONE.fits(0));
        assert!(AutocastMask::from_bits(0xFF).fits(8));
    }

    /// Sources compare by capability, morph slugs without case.
    #[test]
    fn sources_compare_by_capability() {
        assert!(AutocastSource::AttackDash.same_capability(&AutocastSource::AttackDash));
        assert!(morph("Gate").same_capability(&morph("gate")));
        assert!(!morph("gate").same_capability(&morph("other")));
        assert!(!morph("gate").same_capability(&AutocastSource::AttackDash));
        assert!(AutocastSource::AcquireExcluded.same_capability(&AutocastSource::AcquireExcluded));
        assert!(!AutocastSource::AcquireExcluded.same_capability(&AutocastSource::AttackDash));
        assert!(!AutocastSource::AcquireExcluded.same_capability(&morph("gate")));
        assert!(!AutocastSource::AcquireExcluded.is_morph_into("gate"));
        assert!(morph("Gate").is_morph_into("GATE"));
        assert!(!AutocastSource::AttackDash.is_morph_into("gate"));
        let heal = AutocastSource::Ability("Heal".to_owned());
        assert!(heal.same_capability(&AutocastSource::Ability("Heal".to_owned())));
        assert!(!heal.same_capability(&AutocastSource::Ability("Repair".to_owned())));
        assert!(!heal.same_capability(&AutocastSource::LeaveMode("Heal".to_owned())));
    }

    /// The authored form reads as the plan writes it, refuses unknown fields, and a mask
    /// serializes as its bare byte.
    #[test]
    fn the_authored_form_and_the_mask_round_trip() -> Result<(), Box<dyn std::error::Error>> {
        let parsed: AutocastSpec =
            ron::from_str("(source: Morph(\"phase\"), name: \"Transform\", on_at_creation: true)")?;
        assert_eq!(
            parsed,
            AutocastSpec {
                source: morph("phase"),
                name: "Transform".to_owned(),
                on_at_creation: true,
                toggle: None,
            }
        );
        // Plan A1, D-A2, D-A3: the toggle's authored form, with its two captions.
        let toggle: AutocastSpec = ron::from_str(
            "(source: AcquireExcluded, name: \"B\", on_at_creation: false, \
             toggle: Some((enable: \"On\", disable: \"Off\")))",
        )?;
        assert_eq!(toggle.source, AutocastSource::AcquireExcluded);
        assert_eq!(
            toggle.toggle,
            Some(ToggleNames {
                enable: "On".to_owned(),
                disable: "Off".to_owned(),
            })
        );
        assert_eq!(
            ron::from_str::<AutocastSpec>(&ron::to_string(&toggle)?)?,
            toggle
        );
        assert!(ron::from_str::<AutocastSpec>(
            "(source: AttackDash, name: \"C\", on_at_creation: true, extra: 1)"
        )
        .is_err());
        let mask = AutocastMask::from_bits(5);
        let text = ron::to_string(&mask)?;
        assert_eq!(text, "5");
        assert_eq!(ron::from_str::<AutocastMask>(&text)?, mask);
        Ok(())
    }
}
