//! Which catalog identities a session needs on the GPU: its **working set**.
//!
//! Plan `docs/plans/2026-12-16-flipbook-media-memory.md`, D-4 and Amendment 2 §A2.2. A battle
//! session needs the identities of the factions of its players, never the whole catalog: every
//! archetype of those factions and every unit such an archetype brings into a battle by itself
//! ([`UnitArchetype::created_units`]: a hangar's member, a missile's or a death's spawn), with
//! their mode atlases (the residency keeps each identity's mode atlases with it) and the
//! concept control. A player's factions are read from data alone: the factions of the town hall
//! and units of the player's start loadout, resolved through the catalog, never by name
//! (charter §3.3). The Lab's working set is the factions of the identities it shows.
//!
//! Tests that cycle the whole catalog walk it **faction by faction**
//! ([`WorkingSet::catalog_by_faction`]), one working set at a time, so a test process never
//! holds the whole catalog at once (§A2.2's rule for catalog-cycling tests).
//!
//! Invariants: a working set is closed under `created_units`; it is a pure function of the
//! catalog and the factions, so every machine computes the same set; it is computed when a
//! session starts, never per frame.

use sim_core::{scenario::StartLoadout, UnitCatalog};
use sim_types::{FactionId, UnitTypeId};
use std::collections::BTreeSet;

/// A start loadout names an identity the catalog does not hold.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("start loadout {loadout} names {slug}, which is not in the unit catalog")]
pub struct UnknownLoadoutIdentity {
    /// The loadout's slug.
    pub loadout: String,
    /// The identity's slug.
    pub slug: String,
}

/// The identities one session uploads, closed under [`UnitArchetype::created_units`].
///
/// [`UnitArchetype::created_units`]: sim_core::UnitArchetype::created_units
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkingSet {
    identities: BTreeSet<UnitTypeId>,
}

impl WorkingSet {
    /// Every archetype of `catalog` whose faction is in `factions`, with the units they create.
    #[must_use]
    pub fn of_factions(catalog: &UnitCatalog, factions: &BTreeSet<FactionId>) -> Self {
        let mut set = Self::default();
        let members = catalog
            .archetypes()
            .filter(|archetype| factions.contains(&archetype.faction))
            .map(|archetype| archetype.unit_type_id);
        set.extend(catalog, members);
        set
    }

    /// Adds `identities` and, transitively, every unit they create.
    pub fn extend(
        &mut self,
        catalog: &UnitCatalog,
        identities: impl IntoIterator<Item = UnitTypeId>,
    ) {
        let mut pending: Vec<UnitTypeId> = identities.into_iter().collect();
        while let Some(id) = pending.pop() {
            if !self.identities.insert(id) {
                continue;
            }
            if let Ok(archetype) = catalog.get(id) {
                pending.extend(archetype.created_units());
            }
        }
    }

    /// One working set per faction of `catalog`, in faction order: the walk of a test that
    /// cycles every identity (module docs).
    #[must_use]
    pub fn catalog_by_faction(catalog: &UnitCatalog) -> Vec<(FactionId, Self)> {
        let factions: BTreeSet<FactionId> = catalog
            .archetypes()
            .map(|archetype| archetype.faction)
            .collect();
        factions
            .into_iter()
            .map(|faction| {
                (
                    faction,
                    Self::of_factions(catalog, &BTreeSet::from([faction])),
                )
            })
            .collect()
    }

    /// Whether `id` is in the set.
    #[must_use]
    pub fn contains(&self, id: UnitTypeId) -> bool {
        self.identities.contains(&id)
    }

    /// The identities, in id order.
    pub fn identities(&self) -> impl Iterator<Item = UnitTypeId> + '_ {
        self.identities.iter().copied()
    }

    /// The number of identities.
    #[must_use]
    pub fn len(&self) -> usize {
        self.identities.len()
    }

    /// Whether the set is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.identities.is_empty()
    }
}

/// The factions of `loadouts`: of each one's town hall and units, resolved through `catalog`.
///
/// # Errors
/// [`UnknownLoadoutIdentity`] for a slug outside the catalog.
pub fn loadout_factions<'a>(
    catalog: &UnitCatalog,
    loadouts: impl IntoIterator<Item = &'a StartLoadout>,
) -> Result<BTreeSet<FactionId>, UnknownLoadoutIdentity> {
    let mut factions = BTreeSet::new();
    for loadout in loadouts {
        let slugs =
            std::iter::once(&loadout.town_hall).chain(loadout.units.iter().map(|unit| &unit.slug));
        for slug in slugs {
            let archetype = catalog
                .get_by_slug(slug)
                .ok_or_else(|| UnknownLoadoutIdentity {
                    loadout: loadout.slug.clone(),
                    slug: slug.clone(),
                })?;
            factions.insert(archetype.faction);
        }
    }
    Ok(factions)
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn shipped(
    ) -> Result<(UnitCatalog, sim_core::scenario::StartLoadoutCatalog), Box<dyn std::error::Error>>
    {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let catalogs =
            sim_core::catalog::RuntimeCatalogs::load_from_directory(root.join("catalog"))?;
        let loadouts = sim_core::scenario::StartLoadoutCatalog::from_ron_str(
            &std::fs::read_to_string(root.join("catalog/start_loadouts.ron"))?,
        )?;
        Ok((catalogs.units, loadouts))
    }

    #[test]
    fn a_faction_set_holds_its_members_and_the_units_they_create() -> TestResult {
        let (catalog, _) = shipped()?;
        for (faction, set) in WorkingSet::catalog_by_faction(&catalog) {
            for archetype in catalog.archetypes() {
                if archetype.faction == faction {
                    assert!(set.contains(archetype.unit_type_id), "{}", archetype.slug);
                }
                if set.contains(archetype.unit_type_id) {
                    for created in archetype.created_units() {
                        assert!(set.contains(created), "{} creates", archetype.slug);
                    }
                }
            }
        }
        Ok(())
    }

    #[test]
    fn the_faction_walk_covers_the_catalog_one_faction_at_a_time() -> TestResult {
        let (catalog, _) = shipped()?;
        let walk = WorkingSet::catalog_by_faction(&catalog);
        assert!(walk.len() > 1, "the shipped catalog has several factions");
        let covered: BTreeSet<UnitTypeId> =
            walk.iter().flat_map(|(_, set)| set.identities()).collect();
        let all: BTreeSet<UnitTypeId> = catalog.archetypes().map(|a| a.unit_type_id).collect();
        assert_eq!(covered, all);
        for (_, set) in &walk {
            assert!(set.len() < all.len(), "no step holds the whole catalog");
        }
        Ok(())
    }

    #[test]
    fn a_loadout_names_its_factions_and_an_unknown_slug_is_refused() -> TestResult {
        let (catalog, loadouts) = shipped()?;
        let first = loadouts.loadouts.first().ok_or("a loadout")?;
        let factions = loadout_factions(&catalog, [first])?;
        let hall = catalog.get_by_slug(&first.town_hall).ok_or("its hall")?;
        assert!(factions.contains(&hall.faction));
        let set = WorkingSet::of_factions(&catalog, &factions);
        for unit in &first.units {
            let archetype = catalog.get_by_slug(&unit.slug).ok_or("its unit")?;
            assert!(set.contains(archetype.unit_type_id));
        }
        let mut broken = first.clone();
        broken.town_hall = "not_in_the_catalog".into();
        assert_eq!(
            loadout_factions(&catalog, [&broken]),
            Err(UnknownLoadoutIdentity {
                loadout: first.slug.clone(),
                slug: "not_in_the_catalog".into(),
            })
        );
        Ok(())
    }

    #[test]
    fn no_factions_give_an_empty_set_and_the_rule_is_repeatable() -> TestResult {
        let (catalog, _) = shipped()?;
        assert!(WorkingSet::of_factions(&catalog, &BTreeSet::new()).is_empty());
        let faction = catalog.archetypes().next().ok_or("an archetype")?.faction;
        let factions = BTreeSet::from([faction]);
        assert_eq!(
            WorkingSet::of_factions(&catalog, &factions),
            WorkingSet::of_factions(&catalog, &factions)
        );
        Ok(())
    }
}
