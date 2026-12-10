//! The shared-hold table of the catalog (plan `2026-12-09-nydus-network` D-1).
//!
//! # Responsibility
//! A structure's transport may name a shared hold by slug (`hold: Some("nydus_hold")`, 5.0.14
//! `Flags PlayerHold` keyed by the ability set `ULdS`). This module collects the distinct slugs,
//! checks each, and resolves a slug to its [`HoldId`]: the slugs, **sorted**, take 0, 1, … in
//! that order, so an id never depends on the order of the rows or of the files.
//!
//! # How it fits
//! [`UnitCatalog::load_structures_from_ron_str`](super::UnitCatalog::load_structures_from_ron_str)
//! merges each batch's slugs into the catalog's table before it converts a row, re-numbers the
//! holds of rows it already holds when a new slug sorts before theirs, and passes the table to
//! each conversion. A unit row may not name a hold (5.0.14 has no mobile hold); the unit
//! loader refuses one before any table exists. The transport validation
//! (`transport_validation.rs`) checks that the specs naming one hold agree.
//!
//! # Invariants
//! - A slug is non-empty ASCII `[a-z0-9_]`, like a collision class name.
//! - The table is sorted and holds each slug once; at most `u16::MAX + 1` slugs, so every
//!   position fits a [`HoldId`].

use super::spells::CatalogError;
use super::transport_validation::TransportRefusal;
use crate::error::SimResult;
use sim_types::HoldId;

/// The sorted slugs of the shared holds the catalog's structures name; the slug at position `i`
/// is `HoldId(i)`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct HoldTable {
    names: Vec<String>,
}

impl HoldTable {
    /// The slugs, in id order.
    pub(super) fn names(&self) -> &[String] {
        &self.names
    }

    /// Adds every slug of `names` (named by row `definition` of each pair) and returns, for each
    /// slug held before, its new id: `remap[old.0]` is the id the hold `old` now has.
    ///
    /// # Errors
    /// [`CatalogError::InvalidTransport`] with [`TransportRefusal::InvalidHoldName`] naming the
    /// first row whose slug is empty or has a character outside `[a-z0-9_]`, and with
    /// [`TransportRefusal::TooManyHolds`] when the table would hold more slugs than a
    /// [`HoldId`] can number.
    pub(super) fn extend<'a>(
        &mut self,
        names: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> SimResult<Vec<HoldId>> {
        let before = self.names.clone();
        for (definition, name) in names {
            let valid = !name.is_empty()
                && name
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
            if !valid {
                return Err(refusal(definition, TransportRefusal::InvalidHoldName));
            }
            if let Err(position) = self.names.binary_search_by(|held| held.as_str().cmp(name)) {
                self.names.insert(position, name.to_owned());
            }
        }
        if self.names.len() > usize::from(u16::MAX) + 1 {
            let last = self.names.last().map_or("", String::as_str).to_owned();
            return Err(refusal(&last, TransportRefusal::TooManyHolds));
        }
        Ok(before
            .iter()
            .filter_map(|name| self.resolve(name))
            .collect())
    }

    /// The id of the hold `name`, `None` when the table does not hold it.
    pub(super) fn resolve(&self, name: &str) -> Option<HoldId> {
        let position = self
            .names
            .binary_search_by(|held| held.as_str().cmp(name))
            .ok()?;
        u16::try_from(position).ok().map(HoldId)
    }
}

/// The typed refusal of row `definition`'s transport.
fn refusal(definition: &str, refusal: TransportRefusal) -> crate::error::SimCoreError {
    CatalogError::InvalidTransport {
        definition: definition.to_owned(),
        refusal,
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::SimCoreError;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// Plan D-1: ids follow the sorted slugs, whatever order the rows name them in; a slug
    /// named twice is held once.
    #[test]
    fn ids_follow_sorted_slugs_not_row_order() -> TestResult {
        let mut table = HoldTable::default();
        let remap = table.extend([("b", "zeta"), ("a", "alpha"), ("c", "zeta")])?;
        assert!(remap.is_empty(), "nothing was held before");
        assert_eq!(table.names(), ["alpha", "zeta"]);
        assert_eq!(table.resolve("alpha"), Some(HoldId(0)));
        assert_eq!(table.resolve("zeta"), Some(HoldId(1)));
        assert_eq!(table.resolve("missing"), None);
        Ok(())
    }

    /// A later batch whose slug sorts first re-numbers the held slugs, and the remap says how.
    #[test]
    fn a_later_batch_remaps_the_held_ids() -> TestResult {
        let mut table = HoldTable::default();
        table.extend([("a", "mid"), ("b", "zed")])?;
        let remap = table.extend([("c", "aaa")])?;
        assert_eq!(remap, [HoldId(1), HoldId(2)], "mid 0 -> 1, zed 1 -> 2");
        assert_eq!(table.resolve("aaa"), Some(HoldId(0)));
        Ok(())
    }

    /// More slugs than a `HoldId` numbers are refused.
    #[test]
    fn more_holds_than_ids_are_refused() {
        let names: Vec<String> = (0..=u32::from(u16::MAX) + 1)
            .map(|i| format!("h{i:06}"))
            .collect();
        let mut table = HoldTable::default();
        let outcome = table.extend(names.iter().map(|name| ("row", name.as_str())));
        assert!(
            matches!(
                outcome,
                Err(SimCoreError::SpellCatalog(CatalogError::InvalidTransport {
                    refusal: TransportRefusal::TooManyHolds,
                    ..
                }))
            ),
            "{outcome:?}"
        );
    }

    /// A blank slug or one outside `[a-z0-9_]` is refused, naming the row.
    #[test]
    fn a_malformed_slug_is_refused() {
        for name in ["", "Nydus", "nydus hold", "nydus-hold"] {
            let mut table = HoldTable::default();
            let outcome = table.extend([("row", name)]);
            assert!(
                matches!(
                    outcome,
                    Err(SimCoreError::SpellCatalog(CatalogError::InvalidTransport {
                        ref definition,
                        refusal: TransportRefusal::InvalidHoldName,
                    })) if definition == "row"
                ),
                "{name:?}: {outcome:?}"
            );
        }
    }
}
