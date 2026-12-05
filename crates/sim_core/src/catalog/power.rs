//! Power fields as authored data: reading, network resolution and complete-catalog validation
//! (plan `2026-12-02-morphs-larva-warpin-power` D-12; WP5).
//!
//! # Responsibility
//! A structure row of `structures.ron` may author `power_sources` (the fields it provides,
//! 5.0.14 `CBehaviorPowerSource`) and a `power_user` (its need for power, `CBehaviorPowerUser`),
//! each naming its network by a string (5.0.14's `PowerLink`). This module reads those rows,
//! resolves every network name into a [`PowerNetworkId`] of the catalog's network table, and
//! refuses, with a typed [`SimCoreError::CatalogInvalidValue`] naming the row and the field,
//! every authored power fact the power phase cannot evaluate:
//! - a blank network name, or more networks than a `u8` indexes;
//! - a radius that is not finite and positive, or a level below 1;
//! - a user, or a requirement, on a network no archetype provides;
//! - a requirement on a network whose own sources carry requirements (one second pass must settle
//!   every requirement, D-12);
//! - a field switched on by a morph on a structure that authors no structure morph.
//!
//! # How it fits
//! [`UnitCatalog::load_structures_from_ron_str`] extends the network table with the names a batch
//! introduces before converting its rows; [`UnitCatalog::validate_production_references`] runs
//! [`UnitCatalog::validate_power`] once the catalog is complete. The simulation's power phase
//! (`crate::power`) reads the resolved specs on the archetypes. Nothing here is hashed.
//!
//! # Invariants
//! A loaded catalog's network ids index [`UnitCatalog::power_networks`], and every network a user
//! or requirement names has at least one source.

use super::UnitCatalog;
use crate::error::{SimCoreError, SimResult};
use serde::Deserialize;
use sim_types::{
    CliffReach, PowerNetworkId, PowerRequirement, PowerSourceSpec, PowerUserSpec, ShapeKind,
    SimScalar,
};

/// An authored power field, written
/// `(network: "power", radius: 6.5, level: 1, reach: NotHigher)`; see [`PowerSourceSpec`].
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PowerSourceDef {
    /// The network's name.
    network: String,
    /// The field's radius in world units; finite and positive.
    radius: f64,
    /// The level provided, at least 1.
    level: u8,
    /// The ground reached; omitted, every level.
    #[serde(default)]
    reach: CliffReach,
    /// Whether the field is on under construction; omitted, `false`.
    #[serde(default)]
    while_under_construction: bool,
    /// What the structure's own centre needs; omitted, nothing.
    #[serde(default)]
    requires: Option<PowerRequirementDef>,
    /// Whether the field is on only during a morph job; omitted, `false`.
    #[serde(default)]
    only_while_morphing: bool,
}

/// An authored source requirement, written `(network: "fast_enabler", level: 2)`; see
/// [`PowerRequirement`].
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PowerRequirementDef {
    /// The network's name.
    network: String,
    /// The least level, at least 1.
    level: u8,
}

/// An authored power user, written `(network: "power", place_level: 1, min_level: 1)`; see
/// [`PowerUserSpec`].
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PowerUserDef {
    /// The network's name.
    network: String,
    /// The least level a site's centre needs, at least 1.
    place_level: u8,
    /// The least level at which the completed user works, at least 1.
    min_level: u8,
}

/// A refusal of `row`'s power field `field`.
fn invalid(row: &str, field: String, reason: &'static str) -> SimCoreError {
    SimCoreError::CatalogInvalidValue {
        definition: row.to_owned(),
        field,
        reason,
    }
}

/// Appends to `networks` every name of `names` it does not hold yet, in order.
///
/// # Errors
/// [`SimCoreError::CatalogInvalidValue`] for a blank name, or when the table would pass 256
/// networks, naming `row`.
pub(crate) fn extend_networks<'a>(
    networks: &mut Vec<String>,
    row: &str,
    names: impl IntoIterator<Item = &'a str>,
) -> SimResult<()> {
    for name in names {
        if name.trim().is_empty() {
            return Err(invalid(row, "power.network".into(), "must not be blank"));
        }
        if networks.iter().any(|known| known == name) {
            continue;
        }
        if networks.len() > usize::from(u8::MAX) {
            return Err(invalid(
                row,
                "power.network".into(),
                "the catalog holds at most 256 power networks",
            ));
        }
        networks.push(name.to_owned());
    }
    Ok(())
}

/// The id of `name` in `networks`.
pub(super) fn resolve(
    networks: &[String],
    row: &str,
    field: &str,
    name: &str,
) -> SimResult<PowerNetworkId> {
    networks
        .iter()
        .position(|known| known == name)
        .and_then(|index| u8::try_from(index).ok())
        .map(PowerNetworkId)
        .ok_or_else(|| invalid(row, format!("{field}.network"), "unknown power network"))
}

/// Refuses a level below 1 at `field` of `row`.
fn positive_level(row: &str, field: String, level: u8) -> SimResult<()> {
    if level == 0 {
        return Err(invalid(row, field, "a power level must be at least 1"));
    }
    Ok(())
}

impl PowerSourceDef {
    /// Every network name this field mentions: its own, then its requirement's.
    pub(crate) fn network_names(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.network.as_str())
            .chain(self.requires.as_ref().map(|r| r.network.as_str()))
    }

    /// Converts the field of `row` at `index`, resolving its names against `networks`.
    ///
    /// # Errors
    /// [`SimCoreError::CatalogInvalidValue`] at `power_sources[index].<field>` for a radius that
    /// is not finite and positive, a level below 1 or an unknown network.
    pub(crate) fn resolve(
        &self,
        networks: &[String],
        row: &str,
        index: usize,
    ) -> SimResult<PowerSourceSpec> {
        let field = format!("power_sources[{index}]");
        if !self.radius.is_finite() || self.radius <= 0.0 {
            return Err(invalid(
                row,
                format!("{field}.radius"),
                "must be finite and positive",
            ));
        }
        positive_level(row, format!("{field}.level"), self.level)?;
        let requires = self
            .requires
            .as_ref()
            .map(|requirement| {
                let at = format!("{field}.requires");
                positive_level(row, format!("{at}.level"), requirement.level)?;
                Ok::<_, SimCoreError>(PowerRequirement {
                    network: resolve(networks, row, &at, &requirement.network)?,
                    level: requirement.level,
                })
            })
            .transpose()?;
        Ok(PowerSourceSpec {
            network: resolve(networks, row, &field, &self.network)?,
            radius: SimScalar::from_num(self.radius),
            level: self.level,
            reach: self.reach,
            while_under_construction: self.while_under_construction,
            requires,
            only_while_morphing: self.only_while_morphing,
        })
    }
}

impl PowerUserDef {
    /// The network name this user names.
    pub(crate) fn network_name(&self) -> &str {
        &self.network
    }

    /// Converts the user of `row`, resolving its network against `networks`.
    ///
    /// # Errors
    /// [`SimCoreError::CatalogInvalidValue`] at `power_user.<field>` for a level below 1 or an
    /// unknown network.
    pub(crate) fn resolve(&self, networks: &[String], row: &str) -> SimResult<PowerUserSpec> {
        positive_level(row, "power_user.place_level".into(), self.place_level)?;
        positive_level(row, "power_user.min_level".into(), self.min_level)?;
        Ok(PowerUserSpec {
            network: resolve(networks, row, "power_user", &self.network)?,
            place_level: self.place_level,
            min_level: self.min_level,
        })
    }
}

impl UnitCatalog {
    /// The names of the power networks the structures author, in the order they first appear:
    /// the name at position `i` is network `PowerNetworkId(i)`.
    #[must_use]
    pub fn power_networks(&self) -> &[String] {
        &self.power_networks
    }

    /// The id of the power network named `name`, if any structure authors it.
    #[must_use]
    pub fn power_network(&self, name: &str) -> Option<PowerNetworkId> {
        resolve(&self.power_networks, "", "", name).ok()
    }

    /// Whether some archetype provides a field on `network`.
    pub(super) fn provides(&self, network: PowerNetworkId) -> bool {
        self.archetypes().any(|archetype| {
            archetype
                .capabilities
                .power_sources
                .iter()
                .any(|source| source.network == network)
        })
    }

    /// Whether some field on `network` carries a requirement.
    fn has_conditional_source(&self, network: PowerNetworkId) -> bool {
        self.archetypes().any(|archetype| {
            archetype
                .capabilities
                .power_sources
                .iter()
                .any(|source| source.network == network && source.requires.is_some())
        })
    }

    /// Checks every power field and user against the complete catalog (plan D-12): only
    /// structures author power; every network a user or a requirement names has a source; a
    /// requirement's network has no conditional source; a field a morph switches on belongs to a
    /// structure with a structure morph.
    ///
    /// # Errors
    /// [`SimCoreError::CatalogInvalidValue`] naming the row and the field.
    pub(crate) fn validate_power(&self) -> SimResult<()> {
        for archetype in self.archetypes() {
            let capabilities = &archetype.capabilities;
            let authors =
                !capabilities.power_sources.is_empty() || capabilities.power_user.is_some();
            if authors && !matches!(archetype.shape, ShapeKind::BuildingDome { .. }) {
                return Err(invalid(
                    &archetype.slug,
                    "power_sources".into(),
                    "only a structure provides or uses power",
                ));
            }
            for (index, source) in capabilities.power_sources.iter().enumerate() {
                if let Some(requirement) = source.requires {
                    let field = format!("power_sources[{index}].requires.network");
                    if !self.provides(requirement.network) {
                        return Err(invalid(&archetype.slug, field, "no archetype provides it"));
                    }
                    if self.has_conditional_source(requirement.network) {
                        return Err(invalid(
                            &archetype.slug,
                            field,
                            "a required network's fields may not carry requirements themselves",
                        ));
                    }
                }
                if source.only_while_morphing
                    && !capabilities.morphs.iter().any(|morph| morph.queue)
                {
                    return Err(invalid(
                        &archetype.slug,
                        format!("power_sources[{index}].only_while_morphing"),
                        "the structure authors no structure morph",
                    ));
                }
            }
            if let Some(user) = capabilities.power_user {
                if !self.provides(user.network) {
                    return Err(invalid(
                        &archetype.slug,
                        "power_user.network".into(),
                        "no archetype provides it",
                    ));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::catalog::UnitCatalog;
    use crate::error::SimCoreError;
    use sim_types::{CliffReach, ShapeKind, SimScalar};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// The shipped bundle: units, structures and factions as the game loads them.
    fn shipped() -> Result<UnitCatalog, Box<dyn std::error::Error>> {
        Ok(UnitCatalog::from_ron_str_bundle(
            &crate::test_support::shipped_factions(),
            include_str!("../../../../assets/catalog/units.ron"),
            include_str!("../../../../assets/catalog/structures.ron"),
        )?)
    }

    /// The field name of a catalog refusal, or the error itself.
    fn refused_field(result: crate::error::SimResult<()>) -> Option<String> {
        match result {
            Err(SimCoreError::CatalogInvalidValue { field, .. }) => Some(field),
            _ => None,
        }
    }

    #[test]
    fn the_shipped_catalog_resolves_its_networks_and_validates() -> TestResult {
        let catalog = shipped()?;
        assert_eq!(catalog.power_networks().len(), 2);
        let power = catalog.power_network("power").ok_or("no power network")?;
        let fast = catalog
            .power_network("fast_enabler")
            .ok_or("no fast enabler network")?;
        assert_ne!(power, fast);
        catalog.validate_power()?;
        let users = catalog
            .archetypes()
            .filter(|a| a.capabilities.power_user.is_some())
            .count();
        assert_eq!(
            users, 13,
            "the 13 users of S9, the Warp Gate (WP6) included"
        );
        Ok(())
    }

    #[test]
    fn extend_networks_keeps_first_appearance_and_refuses_blanks() -> TestResult {
        let mut networks = vec!["a".to_owned()];
        super::extend_networks(&mut networks, "row", ["b", "a", "b", "c"])?;
        assert_eq!(networks, ["a", "b", "c"]);
        let blank = super::extend_networks(&mut networks, "row", [" "]);
        assert_eq!(refused_field(blank).as_deref(), Some("power.network"));
        let mut full: Vec<String> = (0..256).map(|i| i.to_string()).collect();
        assert!(super::extend_networks(&mut full, "row", ["255"]).is_ok());
        let over = super::extend_networks(&mut full, "row", ["new"]);
        assert_eq!(refused_field(over).as_deref(), Some("power.network"));
        Ok(())
    }

    #[test]
    fn a_source_refuses_a_bad_radius_level_or_network() -> TestResult {
        let networks = vec!["power".to_owned()];
        let parse = |text: &str| ron::from_str::<super::PowerSourceDef>(text);
        let ok = parse("(network: \"power\", radius: 6.5, level: 1, reach: NotHigher)")?;
        let spec = ok.resolve(&networks, "row", 0)?;
        assert_eq!(spec.radius, SimScalar::from_num(6.5));
        assert_eq!(spec.reach, CliffReach::NotHigher);
        assert!(!spec.while_under_construction && !spec.only_while_morphing);
        assert!(spec.requires.is_none());
        for (text, field) in [
            ("(network: \"power\", radius: 0.0, level: 1)", "power_sources[3].radius"),
            ("(network: \"power\", radius: -1.0, level: 1)", "power_sources[3].radius"),
            ("(network: \"power\", radius: 6.5, level: 0)", "power_sources[3].level"),
            ("(network: \"other\", radius: 6.5, level: 1)", "power_sources[3].network"),
            (
                "(network: \"power\", radius: 6.5, level: 2, requires: Some((network: \"power\", level: 0)))",
                "power_sources[3].requires.level",
            ),
            (
                "(network: \"power\", radius: 6.5, level: 2, requires: Some((network: \"x\", level: 1)))",
                "power_sources[3].requires.network",
            ),
        ] {
            let refused = parse(text)?.resolve(&networks, "row", 3).map(|_| ());
            assert_eq!(refused_field(refused).as_deref(), Some(field), "{text}");
        }
        assert!(parse("(network: \"power\", radius: 6.5, level: 1, extra: 1)").is_err());
        Ok(())
    }

    #[test]
    fn a_user_refuses_a_zero_level_or_unknown_network() -> TestResult {
        let networks = vec!["power".to_owned()];
        let parse = |text: &str| ron::from_str::<super::PowerUserDef>(text);
        let user = parse("(network: \"power\", place_level: 1, min_level: 1)")?;
        assert_eq!(user.resolve(&networks, "row")?.place_level, 1);
        for (text, field) in [
            (
                "(network: \"power\", place_level: 0, min_level: 1)",
                "power_user.place_level",
            ),
            (
                "(network: \"power\", place_level: 1, min_level: 0)",
                "power_user.min_level",
            ),
            (
                "(network: \"x\", place_level: 1, min_level: 1)",
                "power_user.network",
            ),
        ] {
            let refused = parse(text)?.resolve(&networks, "row").map(|_| ());
            assert_eq!(refused_field(refused).as_deref(), Some(field), "{text}");
        }
        Ok(())
    }

    /// The shipped catalog with `edit` applied to the archetype `slug`.
    fn edited(
        slug: &str,
        edit: impl FnOnce(&mut crate::UnitArchetype),
    ) -> Result<UnitCatalog, Box<dyn std::error::Error>> {
        let mut catalog = shipped()?;
        let mut archetype = catalog.get_by_slug(slug).ok_or("no such row")?.clone();
        edit(&mut archetype);
        catalog.register(archetype);
        Ok(catalog)
    }

    /// The first shipped archetype that provides a field, with its first field's network.
    fn first_source(catalog: &UnitCatalog) -> Option<(String, sim_types::PowerSourceSpec)> {
        catalog.archetypes().find_map(|a| {
            a.capabilities
                .power_sources
                .iter()
                .find(|s| s.requires.is_none())
                .map(|s| (a.slug.clone(), *s))
        })
    }

    #[test]
    fn complete_catalog_validation_refuses_what_the_phase_cannot_evaluate() -> TestResult {
        let catalog = shipped()?;
        let (source_row, source) = first_source(&catalog).ok_or("no shipped source")?;
        let unit = catalog
            .archetypes()
            .find(|a| matches!(a.shape, ShapeKind::UnitSphere))
            .ok_or("no unit")?
            .slug
            .clone();
        // A unit authoring power.
        let refused = edited(&unit, |a| a.capabilities.power_sources.push(source))?;
        assert_eq!(
            refused_field(refused.validate_power()).as_deref(),
            Some("power_sources")
        );
        // A user on a network nobody provides.
        let orphan = sim_types::PowerNetworkId(200);
        let refused = edited(&source_row, |a| {
            a.capabilities.power_user = Some(sim_types::PowerUserSpec {
                network: orphan,
                place_level: 1,
                min_level: 1,
            });
        })?;
        assert_eq!(
            refused_field(refused.validate_power()).as_deref(),
            Some("power_user.network")
        );
        // A requirement on a network nobody provides, then on a conditional network.
        let mut conditional = source;
        conditional.requires = Some(sim_types::PowerRequirement {
            network: orphan,
            level: 1,
        });
        let refused = edited(&source_row, |a| {
            a.capabilities.power_sources.push(conditional);
        })?;
        let field = refused_field(refused.validate_power()).ok_or("not refused")?;
        assert!(field.ends_with(".requires.network"), "{field}");
        conditional.requires = Some(sim_types::PowerRequirement {
            network: source.network,
            level: 1,
        });
        let refused = edited(&source_row, |a| {
            a.capabilities.power_sources.push(conditional);
        })?;
        let field = refused_field(refused.validate_power()).ok_or("not refused")?;
        assert!(field.ends_with(".requires.network"), "{field}");
        // A morph-switched field on a structure without a structure morph.
        let mut morphing = source;
        morphing.only_while_morphing = true;
        let refused = edited(&source_row, |a| {
            a.capabilities.morphs.clear();
            a.capabilities.power_sources.push(morphing);
        })?;
        let field = refused_field(refused.validate_power()).ok_or("not refused")?;
        assert!(field.ends_with(".only_while_morphing"), "{field}");
        Ok(())
    }
}
