//! Autocast resolution and complete-catalog validation (plan `2026-12-07-autocast-toggle` D-1).
//!
//! # Responsibility
//! An archetype lists the abilities it uses by itself behind a per-unit switch
//! ([`sim_types::ArchetypeCapabilities::autocasts`], 5.0.14 `Flags AutoCast`). This module
//! resolves an authored [`AutocastSource`] into the [`AutocastKey`] commands, state and views use,
//! finds the switch bit an archetype gives a key, and refuses, with a typed
//! [`CatalogError::InvalidAutocast`] naming the row and the entry, every list the simulation
//! cannot run:
//! - more than [`MAX_AUTOCASTS`] entries (the switch word is a `u8`), two entries with the same
//!   source, an empty name, or a toggle with an empty caption;
//! - an `AttackDash` entry on an archetype without the `attack_dash` capability;
//! - an `AcquireExcluded` entry on an archetype none of whose weapons (its own or a mode's)
//!   excludes anything from acquisition (plan Amendment 1, D-A2);
//! - a `Morph` entry that names no morph of the archetype, or a morph that is not a structure's
//!   queue job, is a declared reverse (a reverse switches the autocast off; it never starts by
//!   itself), or belongs to an archetype that is not a structure;
//! - an `Ability` entry that names no healer ability of the archetype with an autocast rule (plan
//!   `2026-12-16-heal-and-repair` D-6);
//! - a `LeaveMode` entry that names no mode of the archetype with an `auto_leave` rule, a mode
//!   with an `auto_leave` rule that no `LeaveMode` entry names, or an `auto_leave` range that is
//!   not positive (plan `2026-12-12-sc2-mechanic-gaps` D-4).
//!
//! # How it fits
//! [`UnitCatalog::validate_production_references`] runs [`UnitCatalog::validate_autocasts`] after
//! the morphs are checked, since a morph's target may live in either file. The entity's switch
//! word is created and carried from the authored list alone (`sim_types::AutocastMask`); the
//! attack dash, the automatic morph, command admission, the player view and the client's card
//! resolve keys here.
//!
//! Resolution reads the catalog's slug index at use rather than a table stored at load: a
//! catalog edited after load (`UnitCatalog::get_mut`, as tests grant capabilities) would leave a
//! stored table stale, while the slug index rebuilds itself after every edit. A lookup is a
//! binary search and allocates nothing.
//!
//! # Invariants
//! On a loaded complete catalog every authored entry resolves to a key, no two entries of one
//! archetype resolve to the same key, and an archetype declares at most [`MAX_AUTOCASTS`].

use super::spells::CatalogError;
use super::{UnitArchetype, UnitCatalog};
use crate::error::SimResult;
use sim_types::{AutocastKey, AutocastSource, AutocastSpec, ShapeKind, MAX_AUTOCASTS};
use thiserror::Error;

/// The rule an archetype's autocast entry breaks (plan `2026-12-07-autocast-toggle` D-1), carried
/// by [`CatalogError::InvalidAutocast`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum AutocastRefusal {
    /// The archetype declares more autocasts than the switch word holds.
    #[error("at most {MAX_AUTOCASTS} autocasts per archetype")]
    TooMany,
    /// An earlier entry has the same source.
    #[error("two autocasts gate the same capability")]
    DuplicateSource,
    /// The entry's card name is empty.
    #[error("the name must not be empty")]
    EmptyName,
    /// An `AttackDash` entry on an archetype without `attack_dash`.
    #[error("an AttackDash autocast needs the attack_dash capability")]
    AttackDashWithoutCapability,
    /// A `Morph` entry names no morph of the archetype.
    #[error("a Morph autocast must name one of the archetype's morphs")]
    MorphUnknown,
    /// The named morph is not a queue job.
    #[error("only a queued morph starts by itself")]
    MorphNotQueued,
    /// The named morph is a declared reverse.
    #[error("a declared reverse never starts by itself: it switches the autocast off")]
    MorphIsReverse,
    /// The archetype is not a structure.
    #[error("only a structure's morph starts by itself")]
    MorphNotOnStructure,
    /// An `AcquireExcluded` entry on an archetype none of whose weapons excludes anything from
    /// acquisition (plan Amendment 1, D-A2).
    #[error("an AcquireExcluded autocast needs a weapon with acquire_excludes")]
    NoAcquireExclusion,
    /// A toggle caption is empty (plan Amendment 1, D-A3).
    #[error("a toggle's enable and disable captions must not be empty")]
    EmptyToggleName,
    /// A `LeaveMode` entry names no mode of the archetype with an `auto_leave` rule, or that
    /// rule's range is not positive (plan `2026-12-12-sc2-mechanic-gaps` D-4).
    #[error("a LeaveMode autocast must name a mode with an auto_leave rule of positive range")]
    LeaveModeWithoutRule,
    /// A mode has an `auto_leave` rule and no `LeaveMode` entry names it; the entry index is
    /// the mode's (plan `2026-12-12-sc2-mechanic-gaps` D-4).
    #[error("a mode with an auto_leave rule needs a LeaveMode autocast")]
    RuleWithoutLeaveMode,
    /// An `Ability` entry names no ability of the archetype whose effect is a healer with an
    /// autocast rule (plan `2026-12-16-heal-and-repair` D-6).
    #[error("an Ability autocast must name a healer ability with an autocast rule")]
    AbilityWithoutHealerAutocast,
}

impl UnitCatalog {
    /// The key `spec`, an autocast of `archetype`, resolves to: [`AutocastKey::AttackDash`],
    /// [`AutocastKey::AcquireExcluded`], the morph's target found by its slug, the left
    /// mode's index in `archetype`'s modes, or the named ability's index in its abilities.
    /// `None` only for a morph slug no archetype has, or a mode or ability the archetype lacks,
    /// which validation refuses.
    #[must_use]
    pub fn autocast_key(
        &self,
        archetype: &UnitArchetype,
        spec: &AutocastSpec,
    ) -> Option<AutocastKey> {
        match &spec.source {
            AutocastSource::AttackDash => Some(AutocastKey::AttackDash),
            AutocastSource::AcquireExcluded => Some(AutocastKey::AcquireExcluded),
            AutocastSource::Morph(slug) => self
                .id_by_slug(slug)
                .map(|into| AutocastKey::Morph { into }),
            AutocastSource::LeaveMode(name) => archetype
                .modes
                .iter()
                .position(|mode| mode.mode_name == *name)
                .and_then(|index| u8::try_from(index).ok())
                .map(|mode| AutocastKey::LeaveMode { mode }),
            AutocastSource::Ability(name) => archetype
                .abilities
                .iter()
                .position(|ability| ability.name == *name)
                .and_then(|index| u8::try_from(index).ok())
                .map(|index| AutocastKey::Ability {
                    holder: archetype.unit_type_id,
                    index,
                }),
        }
    }

    /// The switch bit `archetype` gives `key`: the index of its autocast that resolves to it.
    /// `None` when the archetype declares no such autocast.
    #[must_use]
    pub fn autocast_index(&self, archetype: &UnitArchetype, key: AutocastKey) -> Option<usize> {
        archetype
            .capabilities
            .autocasts
            .iter()
            .take(MAX_AUTOCASTS)
            .position(|spec| self.autocast_key(archetype, spec) == Some(key))
    }

    /// Checks every archetype's autocast list (see the module docs).
    ///
    /// # Errors
    /// [`CatalogError::InvalidAutocast`] naming the first row and entry that breaks a rule, in
    /// catalog order.
    pub(super) fn validate_autocasts(&self) -> SimResult<()> {
        for archetype in self.archetypes() {
            let autocasts = &archetype.capabilities.autocasts;
            let fail = |entry, refusal| CatalogError::InvalidAutocast {
                definition: archetype.slug.clone(),
                entry,
                refusal,
            };
            if autocasts.len() > MAX_AUTOCASTS {
                return Err(fail(MAX_AUTOCASTS, AutocastRefusal::TooMany).into());
            }
            for (entry, spec) in autocasts.iter().enumerate() {
                if autocasts[..entry]
                    .iter()
                    .any(|earlier| earlier.source.same_capability(&spec.source))
                {
                    return Err(fail(entry, AutocastRefusal::DuplicateSource).into());
                }
                if spec.name.trim().is_empty() {
                    return Err(fail(entry, AutocastRefusal::EmptyName).into());
                }
                if spec.toggle.as_ref().is_some_and(|toggle| {
                    toggle.enable.trim().is_empty() || toggle.disable.trim().is_empty()
                }) {
                    return Err(fail(entry, AutocastRefusal::EmptyToggleName).into());
                }
                Self::autocast_source_refusal(archetype, &spec.source)
                    .map_or(Ok(()), |refusal| Err(fail(entry, refusal)))?;
            }
            // Plan `2026-12-12-sc2-mechanic-gaps` D-4: every mode that leaves by itself has the
            // switch that gates it.
            for (index, mode) in archetype.modes.iter().enumerate() {
                let named = autocasts.iter().any(|spec| {
                    matches!(&spec.source, AutocastSource::LeaveMode(name) if *name == mode.mode_name)
                });
                if mode.auto_leave.is_some() && !named {
                    return Err(fail(index, AutocastRefusal::RuleWithoutLeaveMode).into());
                }
            }
        }
        Ok(())
    }

    /// Why `source` cannot be an autocast of `archetype`, if it cannot.
    fn autocast_source_refusal(
        archetype: &UnitArchetype,
        source: &AutocastSource,
    ) -> Option<AutocastRefusal> {
        match source {
            AutocastSource::AttackDash => archetype
                .capabilities
                .attack_dash
                .is_none()
                .then_some(AutocastRefusal::AttackDashWithoutCapability),
            AutocastSource::AcquireExcluded => {
                let mode_weapons = archetype.modes.iter().flat_map(|mode| {
                    [&mode.ground_weapon_override, &mode.air_weapon_override]
                        .into_iter()
                        .flatten()
                        .flatten()
                });
                let excludes = [
                    &archetype.weapon,
                    &archetype.ground_weapon,
                    &archetype.air_weapon,
                ]
                .into_iter()
                .flatten()
                .chain(mode_weapons)
                .any(|weapon| !weapon.acquire_excludes.is_empty());
                (!excludes).then_some(AutocastRefusal::NoAcquireExclusion)
            }
            AutocastSource::Ability(name) => {
                let healer = archetype
                    .abilities
                    .iter()
                    .find(|ability| ability.name == *name)
                    .and_then(|ability| ability.effect.healer())
                    .is_some_and(|spec| spec.autocast.is_some());
                (!healer).then_some(AutocastRefusal::AbilityWithoutHealerAutocast)
            }
            AutocastSource::LeaveMode(name) => {
                let ruled = archetype
                    .get_mode(name)
                    .and_then(|mode| mode.auto_leave)
                    .is_some_and(|rule| rule.range > sim_types::SimScalar::ZERO);
                (!ruled).then_some(AutocastRefusal::LeaveModeWithoutRule)
            }
            AutocastSource::Morph(_) => {
                let Some(morph) = archetype
                    .capabilities
                    .morphs
                    .iter()
                    .find(|morph| source.is_morph_into(&morph.into))
                else {
                    return Some(AutocastRefusal::MorphUnknown);
                };
                if !morph.queue {
                    Some(AutocastRefusal::MorphNotQueued)
                } else if morph.back_morph {
                    Some(AutocastRefusal::MorphIsReverse)
                } else if !matches!(archetype.shape, ShapeKind::BuildingDome { .. }) {
                    Some(AutocastRefusal::MorphNotOnStructure)
                } else {
                    None
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::SimCoreError;
    use sim_types::{AutoLeaveSpec, SimScalar, UnitTypeId};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// The shipped bundle: units, structures and factions as the game loads them.
    fn shipped() -> SimResult<UnitCatalog> {
        UnitCatalog::from_ron_str_bundle(
            &crate::test_support::shipped_factions(),
            include_str!("../../../../assets/catalog/units.ron"),
            include_str!("../../../../assets/catalog/structures.ron"),
        )
    }

    fn entry(source: AutocastSource) -> AutocastSpec {
        AutocastSpec {
            source,
            name: "Switch".to_owned(),
            on_at_creation: true,
            toggle: None,
        }
    }

    fn morph_source(catalog: &UnitCatalog, id: UnitTypeId, index: usize) -> AutocastSource {
        let slug = catalog
            .get(id)
            .ok()
            .and_then(|a| a.capabilities.morphs.get(index))
            .map_or_else(String::new, |morph| morph.into.clone());
        AutocastSource::Morph(slug)
    }

    /// The refusal and entry of a validation, or the outcome as text.
    fn refused(catalog: &UnitCatalog) -> String {
        match catalog.validate_autocasts() {
            Err(SimCoreError::SpellCatalog(CatalogError::InvalidAutocast {
                entry,
                refusal,
                ..
            })) => format!("{entry}: {refusal:?}"),
            Err(other) => format!("other error: {other}"),
            Ok(()) => "loaded".to_owned(),
        }
    }

    /// The first archetype, in catalog order, that `pick` accepts.
    fn first(
        catalog: &UnitCatalog,
        pick: impl Fn(&UnitArchetype) -> bool,
    ) -> Result<UnitTypeId, Box<dyn std::error::Error>> {
        Ok(catalog
            .archetypes()
            .find(|a| pick(a))
            .ok_or("an archetype the case needs")?
            .unit_type_id)
    }

    const fn is_structure(archetype: &UnitArchetype) -> bool {
        matches!(archetype.shape, ShapeKind::BuildingDome { .. })
    }

    /// Plan P-11: every rule of D-1 refuses its case with its typed refusal and entry, chosen by
    /// capability, never by identity; the shipped lists load.
    #[test]
    fn each_rule_refuses_its_case() -> TestResult {
        let base = shipped()?;
        assert_eq!(refused(&base), "loaded");
        let dasher = first(&base, |a| a.capabilities.attack_dash.is_some())?;
        let plain = first(&base, |a| {
            a.capabilities.attack_dash.is_none() && a.capabilities.autocasts.is_empty()
        })?;
        let queued = first(&base, |a| {
            a.capabilities
                .morphs
                .iter()
                .any(|m| m.queue && !m.back_morph)
        })?;
        let queued_index = base
            .get(queued)?
            .capabilities
            .morphs
            .iter()
            .position(|m| m.queue && !m.back_morph)
            .ok_or("a forward queued morph")?;
        // A structure's reverse (a unit's reverse, the Hellbat analogue's, is refused earlier as
        // not queued; plan `2026-12-15-hellbat-archon-battlecruiser` D-1).
        let reverse = first(&base, |a| {
            a.capabilities
                .morphs
                .iter()
                .any(|m| m.back_morph && m.queue)
        })?;
        let reverse_index = base
            .get(reverse)?
            .capabilities
            .morphs
            .iter()
            .position(|m| m.back_morph && m.queue)
            .ok_or("a reverse")?;
        let unit_morph = first(&base, |a| {
            !is_structure(a) && a.capabilities.morphs.iter().any(|m| !m.queue)
        })?;

        let set = |id: UnitTypeId, list: Vec<AutocastSpec>| -> SimResult<UnitCatalog> {
            let mut catalog = base.clone();
            catalog.get_mut(id)?.capabilities.autocasts = list;
            Ok(catalog)
        };
        let dash = entry(AutocastSource::AttackDash);
        let nine = vec![dash.clone(); MAX_AUTOCASTS + 1];
        assert_eq!(refused(&set(dasher, nine)?), "8: TooMany");
        assert_eq!(
            refused(&set(dasher, vec![dash.clone(), dash.clone()])?),
            "1: DuplicateSource"
        );
        let unnamed = AutocastSpec {
            name: " ".to_owned(),
            ..dash.clone()
        };
        assert_eq!(refused(&set(dasher, vec![unnamed])?), "0: EmptyName");
        assert_eq!(
            refused(&set(plain, vec![dash])?),
            "0: AttackDashWithoutCapability"
        );
        let nowhere = entry(AutocastSource::Morph("no_such_target".to_owned()));
        assert_eq!(refused(&set(queued, vec![nowhere])?), "0: MorphUnknown");
        let unit_index = base
            .get(unit_morph)?
            .capabilities
            .morphs
            .iter()
            .position(|m| !m.queue)
            .ok_or("a unit morph")?;
        let unit_source = morph_source(&base, unit_morph, unit_index);
        assert_eq!(
            refused(&set(unit_morph, vec![entry(unit_source.clone())])?),
            "0: MorphNotQueued"
        );
        let back = morph_source(&base, reverse, reverse_index);
        assert_eq!(
            refused(&set(reverse, vec![entry(back)])?),
            "0: MorphIsReverse"
        );
        let mut mobile = set(unit_morph, vec![entry(unit_source)])?;
        mobile.get_mut(unit_morph)?.capabilities.morphs[unit_index].queue = true;
        assert_eq!(refused(&mobile), "0: MorphNotOnStructure");
        let forward = morph_source(&base, queued, queued_index);
        assert_eq!(refused(&set(queued, vec![entry(forward)])?), "loaded");
        Ok(())
    }

    /// Plan Amendment 1, A-7 (D-A2, D-A3): an `AcquireExcluded` entry needs a weapon that
    /// excludes something from acquisition, and a toggle needs both captions; an archetype whose
    /// weapon excludes loads with the entry and a named toggle. Archetypes are chosen by
    /// capability, never by identity.
    #[test]
    fn the_acquisition_switch_and_the_toggle_are_validated() -> TestResult {
        let base = shipped()?;
        let armed_plain = first(&base, |a| {
            a.capabilities.autocasts.is_empty()
                && a.weapon.is_some()
                && [&a.weapon, &a.ground_weapon, &a.air_weapon]
                    .into_iter()
                    .flatten()
                    .all(|w| w.acquire_excludes.is_empty())
                && a.modes.is_empty()
        })?;
        let lifted = entry(AutocastSource::AcquireExcluded);
        let mut catalog = base.clone();
        catalog.get_mut(armed_plain)?.capabilities.autocasts = vec![lifted.clone()];
        assert_eq!(refused(&catalog), "0: NoAcquireExclusion");

        let weapon = catalog
            .get_mut(armed_plain)?
            .weapon
            .as_mut()
            .ok_or("the weapon")?;
        weapon.acquire_excludes = weapon.target_flags;
        assert_eq!(refused(&catalog), "loaded");
        assert_eq!(
            catalog.autocast_key(catalog.get(armed_plain)?, &lifted),
            Some(AutocastKey::AcquireExcluded)
        );

        for (enable, disable) in [("", "Off"), ("On", " ")] {
            catalog.get_mut(armed_plain)?.capabilities.autocasts = vec![AutocastSpec {
                toggle: Some(sim_types::ToggleNames {
                    enable: enable.to_owned(),
                    disable: disable.to_owned(),
                }),
                ..lifted.clone()
            }];
            assert_eq!(
                refused(&catalog),
                "0: EmptyToggleName",
                "{enable:?} {disable:?}"
            );
        }
        catalog.get_mut(armed_plain)?.capabilities.autocasts = vec![AutocastSpec {
            toggle: Some(sim_types::ToggleNames {
                enable: "On".to_owned(),
                disable: "Off".to_owned(),
            }),
            ..lifted
        }];
        assert_eq!(refused(&catalog), "loaded");
        Ok(())
    }

    /// P-19 (plan `2026-12-12-sc2-mechanic-gaps` D-4): a `LeaveMode` entry needs its mode's
    /// `auto_leave` rule with a positive range, and a rule needs its entry; the key is the mode's
    /// index.
    #[test]
    fn a_leave_mode_entry_and_its_rule_go_together() -> TestResult {
        let mut catalog = shipped()?;
        assert_eq!(refused(&catalog), "loaded");
        let (id, entry_index, mode_index) = catalog
            .archetypes()
            .find_map(|archetype| {
                let entry = archetype
                    .capabilities
                    .autocasts
                    .iter()
                    .position(|spec| matches!(spec.source, AutocastSource::LeaveMode(_)))?;
                let AutocastSource::LeaveMode(name) =
                    &archetype.capabilities.autocasts[entry].source
                else {
                    return None;
                };
                let mode = archetype
                    .modes
                    .iter()
                    .position(|mode| mode.mode_name == *name)?;
                Some((archetype.unit_type_id, entry, mode))
            })
            .ok_or("a shipped LeaveMode autocast")?;
        let archetype = catalog.get(id)?;
        let spec = archetype.capabilities.autocasts[entry_index].clone();
        assert_eq!(
            catalog.autocast_key(archetype, &spec),
            Some(AutocastKey::LeaveMode {
                mode: u8::try_from(mode_index)?
            })
        );
        let rule = archetype.modes[mode_index].auto_leave;

        catalog.get_mut(id)?.modes[mode_index].auto_leave = None;
        assert_eq!(
            refused(&catalog),
            format!("{entry_index}: LeaveModeWithoutRule")
        );
        catalog.get_mut(id)?.modes[mode_index].auto_leave = rule.map(|rule| AutoLeaveSpec {
            range: SimScalar::ZERO,
            ..rule
        });
        assert_eq!(
            refused(&catalog),
            format!("{entry_index}: LeaveModeWithoutRule")
        );
        catalog.get_mut(id)?.modes[mode_index].auto_leave = rule;
        catalog
            .get_mut(id)?
            .capabilities
            .autocasts
            .remove(entry_index);
        assert_eq!(
            refused(&catalog),
            format!("{mode_index}: RuleWithoutLeaveMode")
        );
        Ok(())
    }

    /// Keys resolve by capability and by the morph's target; the index is the authored position.
    #[test]
    fn keys_resolve_and_index_by_authored_order() -> TestResult {
        let catalog = shipped()?;
        for archetype in catalog.archetypes() {
            for (index, spec) in archetype.capabilities.autocasts.iter().enumerate() {
                let key = catalog
                    .autocast_key(archetype, spec)
                    .ok_or("a resolved key")?;
                assert_eq!(catalog.autocast_index(archetype, key), Some(index));
                if let AutocastSource::Morph(slug) = &spec.source {
                    assert_eq!(
                        key,
                        AutocastKey::Morph {
                            into: catalog.id_by_slug(slug).ok_or("the target")?
                        }
                    );
                }
            }
        }
        let missing = entry(AutocastSource::Morph("no_such_target".to_owned()));
        let any = catalog.archetypes().next().ok_or("an archetype")?;
        assert_eq!(catalog.autocast_key(any, &missing), None);
        Ok(())
    }
}
