//! What an ability is good for, read from the catalog.
//!
//! # Responsibility
//! [`spells_of`] sorts the abilities of an archetype into the few kinds the opponent knows how to
//! use ([`Spell`]) by what their effects do, and [`surge_of`] finds one that speeds
//! production up. An ability of no such kind is left alone.
//!
//! # How it fits
//! `casting` and `quicken` hold the rule for each kind and give the orders.
//!
//! # Invariants
//! - No unit or ability is named (charter §3.3): only target kinds, stances and effect trees count.

use sim_core::catalog::{EffectNode, ResolvedFilter, SpellCatalog};
use sim_core::UnitArchetype;
use sim_types::{
    AbilityEffectSpec, AbilitySpec, AbilityTargetKind, EffectAnchor, EffectId, FilterAlliance,
    MoverType, OverclockSpec, SimScalar, StructureRule,
};

/// The deepest an effect tree is followed: a status may run an effect that applies it again.
const DEPTH: u8 = 12;

/// An ability the opponent has a rule for. Indices are into the archetype's `abilities`.
#[derive(Debug, Clone)]
pub(crate) enum Spell {
    /// Trades the caster's own life for speed and rate of attack.
    Boost(OverclockSpec),
    /// A stance that stands still and strikes farther on the ground.
    DigIn {
        ability: u8,
        /// Index into the archetype's `modes`.
        mode: u8,
    },
    /// Helps friends around the caster, which it follows.
    Aura {
        ability: u8,
        effect: EffectId,
        /// World units around the caster.
        radius: SimScalar,
        /// How long it runs.
        ticks: u32,
        /// Whether it helps against ranged weapons only.
        against_ranged: bool,
    },
    /// Hurts whatever its filter admits around a point.
    Area(AreaSpell),
}

/// An ability that hurts everything around a point.
#[derive(Debug, Clone, Copy)]
pub(crate) struct AreaSpell {
    pub ability: u8,
    pub effect: EffectId,
    /// World units around the point.
    pub radius: SimScalar,
    /// How far the caster throws it, world units.
    pub reach: SimScalar,
    /// How long it runs.
    pub ticks: u32,
    pub filter: ResolvedFilter,
}

impl AreaSpell {
    /// Whether it hurts units of its caster's own side.
    pub fn hurts_friends(&self) -> bool {
        self.filter.alliance != FilterAlliance::Enemy
    }

    /// Whether it strikes units of `archetype`, whoever owns them.
    pub fn strikes(&self, archetype: &UnitArchetype) -> bool {
        let plane = match archetype.default_locomotion.mover_type {
            MoverType::Air => self.filter.air,
            _ => self.filter.ground,
        };
        let is_structure = archetype.shape.footprint().is_some();
        plane
            && match self.filter.structures {
                StructureRule::Include => true,
                StructureRule::Exclude => !is_structure,
                StructureRule::Only => is_structure,
            }
    }
}

/// An ability that makes a structure of the player train and research faster.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Surge {
    /// Index into the archetype's `abilities`.
    pub ability: u8,
    /// How long it lasts.
    pub ticks: u32,
}

/// The first ability of `archetype` that is a [`Surge`].
pub(crate) fn surge_of(archetype: &UnitArchetype, catalog: &SpellCatalog) -> Option<Surge> {
    let mut abilities = (0_u8..).zip(&archetype.abilities);
    abilities.find_map(|(ability, spec)| {
        let AbilityEffectSpec::Effect(name) = &spec.effect else {
            return None;
        };
        if spec.usage.automatic || spec.target_kind != AbilityTargetKind::TargetEntity {
            return None;
        }
        let EffectNode::ApplyStatus { status, .. } = catalog.node(catalog.effect_id(name)?)?.kind
        else {
            return None;
        };
        let status = &catalog.status(status)?.spec;
        (status.production_rate_factor > SimScalar::ONE).then(|| Surge {
            ability,
            ticks: status.duration_ticks.saturating_to_u32(),
        })
    })
}

/// The abilities of `archetype` that some rule uses.
pub(crate) fn spells_of(archetype: &UnitArchetype, catalog: &SpellCatalog) -> Vec<Spell> {
    let boost = archetype.capabilities.overclock.map(Spell::Boost);
    let abilities = (0_u8..).zip(&archetype.abilities);
    let others = abilities.filter_map(|(index, ability)| {
        if ability.usage.automatic {
            return None;
        }
        match (&ability.target_kind, &ability.effect) {
            (AbilityTargetKind::ToggleMode, AbilityEffectSpec::SwitchMode { mode_name }) => {
                dig_in(archetype, index, mode_name)
            }
            (AbilityTargetKind::InstantSelf, AbilityEffectSpec::Effect(name)) => {
                aura(catalog, index, name)
            }
            (AbilityTargetKind::TargetPosition, AbilityEffectSpec::Effect(name)) => {
                area(catalog, index, ability, name)
            }
            _ => None,
        }
    });
    boost.into_iter().chain(others).collect()
}

fn dig_in(archetype: &UnitArchetype, ability: u8, mode_name: &str) -> Option<Spell> {
    let mut modes = (0_u8..).zip(&archetype.modes);
    let (index, mode) = modes.find(|(_, mode)| mode.mode_name == mode_name)?;
    let reach = |stance| {
        archetype
            .stance_weapon_against(stance, MoverType::Ground)
            .map_or(SimScalar::ZERO, |weapon| weapon.max_range)
    };
    let is_firm = mode.is_immobile && mode.zone.is_none();
    (is_firm && reach(Some(mode)) > reach(None)).then_some(Spell::DigIn {
        ability,
        mode: index,
    })
}

fn aura(catalog: &SpellCatalog, ability: u8, name: &str) -> Option<Spell> {
    let effect = catalog.effect_id(name)?;
    let found = find_search(catalog, effect, EffectAnchor::TargetUnit, 0, DEPTH)?;
    let is_help = matches!(
        found.filter.alliance,
        FilterAlliance::Friendly | FilterAlliance::FriendlyButSelf
    );
    if !is_help || harms(catalog, found.child, DEPTH) {
        return None;
    }
    let EffectNode::ApplyStatus { status, .. } = catalog.node(found.child)?.kind else {
        return None;
    };
    let status = &catalog.status(status)?.spec;
    Some(Spell::Aura {
        ability,
        effect,
        radius: found.radius,
        ticks: found.ticks,
        against_ranged: status.ranged_weapon_damage_delta < SimScalar::ZERO,
    })
}

fn area(catalog: &SpellCatalog, index: u8, ability: &AbilitySpec, name: &str) -> Option<Spell> {
    let effect = catalog.effect_id(name)?;
    let found = find_search(catalog, effect, EffectAnchor::TargetPoint, 0, DEPTH)?;
    let strikes_enemies = matches!(
        found.filter.alliance,
        FilterAlliance::Any | FilterAlliance::AnyButSelf | FilterAlliance::Enemy
    );
    (strikes_enemies && harms(catalog, found.child, DEPTH)).then_some(Spell::Area(AreaSpell {
        ability: index,
        effect,
        radius: found.radius,
        reach: ability.cast_range,
        ticks: found.ticks,
        filter: found.filter,
    }))
}

/// The search an effect tree comes to, and how long it is repeated.
struct Found {
    radius: SimScalar,
    filter: ResolvedFilter,
    child: EffectId,
    ticks: u32,
}

/// The first search of the tree under `id` that runs around `anchor`; `ticks` is how long what
/// holds it lasts.
fn find_search(
    catalog: &SpellCatalog,
    id: EffectId,
    anchor: EffectAnchor,
    ticks: u32,
    depth: u8,
) -> Option<Found> {
    let depth = depth.checked_sub(1)?;
    let inside = |id, ticks| find_search(catalog, id, anchor, ticks, depth);
    match catalog.node(id)?.kind {
        EffectNode::Search {
            radius,
            filter,
            child,
            ..
        } => Some(Found {
            radius,
            filter,
            child,
            ticks,
        }),
        EffectNode::Persistent {
            anchor: held,
            initial,
            periodic,
            period_ticks,
            count,
            ..
        } if held == anchor => {
            let lasts = period_ticks.saturating_mul(SimScalar::from_num(count));
            inside(periodic.or(initial)?, lasts.saturating_to_u32())
        }
        EffectNode::LaunchMissile { to, impact, .. } if to == anchor => inside(impact, ticks),
        EffectNode::Set { first, len } => (0..len)
            .filter_map(|index| catalog.set_child(first, index))
            .find_map(|child| inside(child, ticks)),
        _ => None,
    }
}

/// Whether the tree under `id` takes life from the unit it runs on, at once or by a status.
fn harms(catalog: &SpellCatalog, id: EffectId, depth: u8) -> bool {
    let (Some(depth), Some(node)) = (depth.checked_sub(1), catalog.node(id)) else {
        return false;
    };
    let inside = |id: Option<EffectId>| id.is_some_and(|id| harms(catalog, id, depth));
    match node.kind {
        EffectNode::Damage { amount, .. } => amount > SimScalar::ZERO,
        EffectNode::ApplyStatus { status, .. } => catalog
            .status(status)
            .is_some_and(|status| inside(status.initial_effect) || inside(status.periodic_effect)),
        EffectNode::Set { first, len } => {
            (0..len).any(|index| inside(catalog.set_child(first, index)))
        }
        _ => false,
    }
}
