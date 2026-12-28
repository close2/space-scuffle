//! The authored script of an opponent, and its validated form.
//!
//! # Responsibility
//! [`OpponentScript`] is the RON schema of `assets/opponents/*.ron`: what to build, what to train
//! and when to attack, all by catalog slug. [`Strategy`] is the same script with every slug
//! resolved and every number checked, which is what the brain reads.
//!
//! # How it fits
//! `library` reads the files; `brain` runs a [`Strategy`]. No unit, structure or faction is named in
//! Rust (charter §3.3): a script names them, and the catalog says how each is made
//! ([`Recipe`]).
//!
//! # Invariants
//! - A [`Strategy`] names only identities of the catalogs it was resolved against, each fit for its
//!   role, and holds no zero where a zero would stall the brain.

use crate::error::OpponentError;
use serde::{Deserialize, Serialize};
use sim_core::catalog::RuntimeCatalogs;
use sim_core::{UnitArchetype, UnitCatalog, UpgradeCatalog};
use sim_types::{ShapeKind, SimScalar, Supply, UnitTypeId};
use std::collections::BTreeSet;

/// The script schema version this build reads.
pub const SCRIPT_FORMAT_VERSION: u32 = 1;

/// One authored opponent: a file of `assets/opponents/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpponentScript {
    /// Schema version.
    pub format_version: u32,
    /// Slug of the start loadout this script plays.
    pub loadout: String,
    /// Name shown to a player choosing an opponent.
    pub display_name: String,
    /// Simulation ticks (25 per second) between two decisions; at least 1.
    pub decision_ticks: u32,
    /// The unit that gathers and builds.
    pub worker: String,
    /// Workers to keep, those in training included.
    pub workers: u32,
    /// Workers under which nothing else is paid for before the next worker.
    pub rebuild_workers: u32,
    /// Where the workers pause for the army; they never do when left out.
    #[serde(default)]
    pub army_first: Option<ArmyFirst>,
    /// The unit or structure made when supply runs short.
    pub supply_provider: String,
    /// Free supply, in whole units, under which another provider is made.
    pub supply_margin: u32,
    /// How much that margin grows with the used supply, in per cent of it, because a larger force
    /// uses it up faster.
    #[serde(default)]
    pub supply_ahead_percent: u32,
    /// The structure that makes a gas node usable.
    pub extractor: String,
    /// Workers to keep at each finished extractor.
    pub gas_workers: u32,
    /// Banked gas at which the extractor crews mine minerals instead, until half of it is spent.
    pub gas_reserve: u32,
    /// What to have, most important first.
    pub goals: Vec<ScriptGoal>,
    /// The army's mix.
    pub army: Vec<ScriptShare>,
    /// What to do about bases that are lost.
    pub expansion: ExpansionPlan,
    /// When workers fight.
    pub militia: MilitiaPlan,
    /// When and how to fight.
    pub attack: AttackPlan,
    /// When the army uses its abilities; never when left out.
    #[serde(default)]
    pub casting: Option<CastingPlan>,
    /// When to give the match up; never when left out.
    #[serde(default)]
    pub surrender: Option<SurrenderPlan>,
}

/// A pause in the growth of the economy, for a player whose workers and fighters come from the same
/// producers: workers are trained before all else, so without it they would take every one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArmyFirst {
    /// Workers, those in training included, from which on no more are trained.
    pub workers: u32,
    /// Army supply, whole units, those in training included, that ends the pause. Under it the
    /// pause begins again.
    pub army: u32,
}

/// One goal: from `from_supply` used supply on, have `count` of `have`. A goal is met while they
/// stand or are on the way, so what is lost is made again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScriptGoal {
    /// Used supply, whole units, from which the goal is saved for. 0 is from the start. Goals are
    /// listed in the order of their supply; one is taken earlier when the bank covers it twice.
    #[serde(default)]
    pub from_supply: u32,
    /// Slug of a structure, unit or upgrade.
    pub have: String,
    /// How many; 1 when left out, and always 1 for an upgrade.
    #[serde(default = "one")]
    pub count: u32,
    /// Only for a hall: each of the `count` stands at a resource field of its own, and one whose
    /// minerals are spent no longer counts. Without a free field the goal is passed over.
    #[serde(default)]
    pub new_base: bool,
}

/// A unit of the army's mix and its share of it, by head.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScriptShare {
    /// Slug of the unit.
    pub unit: String,
    /// Its weight against the other entries.
    pub share: u32,
    /// Used supply, whole units, from which it is trained; under it the others fill the army. 0
    /// is from the start.
    #[serde(default)]
    pub from_supply: u32,
}

/// How the opponent holds on to bases beyond its first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExpansionPlan {
    /// Ticks a resource field is left alone after the base or its builder there was lost.
    pub retake_ticks: u32,
    /// Losses after which a field is given up for the rest of the match; at least 1.
    pub attempts: u32,
}

/// When workers leave the minerals to fight, for want of an army.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MilitiaPlan {
    /// How strong the workers called up are together, in per cent of the intruders.
    pub strength_percent: u32,
    /// The most workers risked against fighters, in per cent of those within `reach`.
    pub most_percent: u32,
    /// Distance from the intruders, in cells, from which workers are called.
    pub reach: u32,
    /// Ticks for which a lone gatherer that hurt something is fought.
    pub grudge_ticks: u32,
}

/// When waves leave, when they turn back, and how far the base is defended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AttackPlan {
    /// Army supply, whole units, gathered at home that sends the first wave.
    pub first_wave: u32,
    /// Army supply each later wave needs beyond the one before.
    pub wave_growth: u32,
    /// The most army supply any wave waits for.
    pub largest_wave: u32,
    /// Each wave's size is drawn up to this much above its nominal size, from the match seed.
    #[serde(default)]
    pub jitter: u32,
    /// Ticks since the last wave after which whatever stands at home leaves.
    pub patience_ticks: u32,
    /// A wave that has shrunk under this percentage of the supply it left with, and faces a
    /// stronger enemy, goes home.
    pub retreat_percent: u32,
    /// A wave goes home when the armed enemies it sees near it weigh more than this percentage of
    /// it; at least 100.
    pub outmatched_percent: u32,
    /// Distance from its target, in cells, at which a wave waits until most of it has come up.
    pub stage_distance: u32,
    /// The longest such wait, in ticks.
    pub stage_ticks: u32,
    /// Distance from an own structure, in cells, within which an enemy unit is a threat.
    pub defend_radius: u32,
    /// Fighters sent at each worker or unarmed unit there.
    pub stray_hunters: u32,
}

/// When the army uses its abilities. What an ability is good for is read from the catalog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CastingPlan {
    /// Ticks an enemy must have been in sight before anything is cast at it; a slower level's own
    /// reaction time counts instead.
    pub reaction_ticks: u32,
    /// Supply of armed enemies near a unit, whole units, from which it is a fight worth a cast; at
    /// least 1.
    pub least_enemy: u32,
    /// Ticks without an enemy in reach after which a unit gives up a stance it cannot move in.
    pub linger_ticks: u32,
    /// Own fighters that must stand in an aura.
    pub helped: u32,
    /// Supply of enemies, whole units, that an area spell must strike; at least 1.
    pub area_worth: u32,
}

impl CastingPlan {
    /// [`Self::least_enemy`] as supply.
    pub(crate) fn least_enemy(&self) -> Supply {
        Supply::checked_whole(self.least_enemy).unwrap_or(Supply::MAX)
    }

    /// [`Self::area_worth`] as supply.
    pub(crate) fn area_worth(&self) -> Supply {
        Supply::checked_whole(self.area_worth).unwrap_or(Supply::MAX)
    }
}

/// When a match is lost: the start base has no hall, and the rest has held for a while. Prefer too
/// late over too early; nobody minds an opponent that fights on a little.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SurrenderPlan {
    /// The most army supply standing, whole units. A player who lost its base in a trade of bases
    /// can still win with its army.
    pub army: u32,
    /// The most supply left, whole units: units of every kind, those in the making and what the
    /// minerals would buy.
    pub left: u32,
    /// How much stronger the armed enemies seen together must have been than that, in per cent of
    /// it; at least 100.
    pub outmatched_percent: u32,
    /// Ticks for which enemies that went out of sight are reckoned with.
    pub memory_ticks: u32,
    /// Ticks for which all this must have held without a break.
    pub lasting_ticks: u32,
}

impl SurrenderPlan {
    /// [`Self::army`] as supply.
    pub(crate) fn army(&self) -> Supply {
        Supply::checked_whole(self.army).unwrap_or(Supply::MAX)
    }

    /// [`Self::left`] as supply.
    pub(crate) fn left(&self) -> Supply {
        Supply::checked_whole(self.left).unwrap_or(Supply::MAX)
    }
}

const fn one() -> u32 {
    1
}

/// How the game makes something.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recipe {
    /// A worker raises it at a site.
    Raise,
    /// A structure trains it, or a spawner's larva hatches into it.
    Produce,
    /// A standing unit or structure turns into it.
    Morph,
    /// A structure researches it.
    Research,
}

/// What a goal asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Subject {
    /// A unit or structure.
    Type(UnitTypeId),
    /// An upgrade, by catalog ID.
    Upgrade(u32),
}

/// A resolved [`ScriptGoal`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Goal {
    /// Used supply from which the goal counts.
    pub from_supply: Supply,
    /// What to have.
    pub subject: Subject,
    /// How it is made.
    pub recipe: Recipe,
    /// How many.
    pub count: u32,
    /// The types that count: the subject and, for a structure, everything it can turn into, so an
    /// upgraded hall is still a hall. Empty for an upgrade.
    pub counts: BTreeSet<UnitTypeId>,
    /// Whether each must hold a resource field of its own ([`ScriptGoal::new_base`]).
    pub new_base: bool,
}

/// A resolved [`ScriptShare`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Share {
    /// The unit.
    pub unit: UnitTypeId,
    /// How it is made.
    pub recipe: Recipe,
    /// Its weight; at least 1.
    pub weight: u32,
    /// Used supply from which it is trained.
    pub from_supply: Supply,
}

/// A script resolved against the catalogs of a match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Strategy {
    /// Ticks between two decisions; at least 1.
    pub decision_ticks: u32,
    /// Ticks an enemy must have been in sight before the army answers it.
    pub reaction_ticks: u32,
    /// The unit that gathers and builds.
    pub worker: UnitTypeId,
    /// Workers to keep.
    pub workers: u32,
    /// Workers under which nothing else is paid for before the next worker.
    pub rebuild_workers: u32,
    /// Where the workers pause for the army.
    pub army_first: Option<ArmyFirst>,
    /// Share of the workers its bases could employ that it keeps at most, in per cent.
    pub saturation_percent: u32,
    /// What is made when supply runs short.
    pub provider: Goal,
    /// Free supply under which another provider is made.
    pub supply_margin: Supply,
    /// Growth of that margin with the used supply, in per cent.
    pub supply_ahead_percent: u32,
    /// The structure that makes a gas node usable.
    pub extractor: UnitTypeId,
    /// Workers to keep at each finished extractor.
    pub gas_workers: u32,
    /// Banked gas at which the extractor crews mine minerals instead, until half of it is spent.
    pub gas_reserve: u32,
    /// What to have, most important first.
    pub goals: Vec<Goal>,
    /// The army's mix.
    pub army: Vec<Share>,
    /// What to do about bases that are lost.
    pub expansion: ExpansionPlan,
    /// When workers fight.
    pub militia: MilitiaPlan,
    /// [`MilitiaPlan::reach`] in world units.
    pub militia_reach: SimScalar,
    /// The most army supply to train.
    pub army_supply: Supply,
    /// The tick before which no wave leaves.
    pub first_wave_tick: u32,
    /// When and how to fight.
    pub attack: AttackPlan,
    /// [`AttackPlan::defend_radius`] in world units.
    pub defend_radius: SimScalar,
    /// [`AttackPlan::stage_distance`] in world units.
    pub stage_distance: SimScalar,
    /// When the army uses its abilities.
    pub casting: Option<CastingPlan>,
    /// Whether energy is spent on faster production.
    pub quickens: bool,
    /// Whether no structure is raised where it would shut in the widest units of a producer.
    pub keeps_exits: bool,
    /// When to give the match up.
    pub surrender: Option<SurrenderPlan>,
}

impl OpponentScript {
    /// Resolves and checks the script against `catalogs`, at full strength: `level` slows it
    /// down.
    ///
    /// # Errors
    /// [`OpponentError::Version`], [`OpponentError::UnknownIdentity`],
    /// [`OpponentError::Unsuitable`] or [`OpponentError::OutOfRange`], naming the field at fault.
    pub fn resolve(&self, catalogs: &RuntimeCatalogs) -> Result<Strategy, OpponentError> {
        self.resolve_against(&catalogs.units, &catalogs.upgrades)
    }

    /// [`Self::resolve`] for the two catalogs a running world holds.
    ///
    /// # Errors
    /// As [`Self::resolve`].
    pub fn resolve_against(
        &self,
        units: &UnitCatalog,
        upgrades: &UpgradeCatalog,
    ) -> Result<Strategy, OpponentError> {
        self.check_numbers()?;
        let worker = archetype(units, "worker", &self.worker)?;
        if worker.capabilities.harvester.is_none() || !worker.capabilities.can_construct() {
            return Err(unsuitable("worker", &self.worker));
        }
        let extractor = archetype(units, "extractor", &self.extractor)?;
        if !extractor.capabilities.is_gas_extractor || !worker.can_raise(extractor) {
            return Err(unsuitable("extractor", &self.extractor));
        }
        let provider = archetype(units, "supply_provider", &self.supply_provider)?;
        if provider.supply_provided.is_zero() {
            return Err(unsuitable("supply_provider", &self.supply_provider));
        }
        let goals = self
            .goals
            .iter()
            .map(|goal| resolve_goal(units, upgrades, worker, goal))
            .collect::<Result<Vec<_>, _>>()?;
        let army = self
            .army
            .iter()
            .map(|entry| resolve_share(units, worker, entry))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Strategy {
            decision_ticks: self.decision_ticks,
            reaction_ticks: 0,
            worker: worker.unit_type_id,
            workers: self.workers,
            rebuild_workers: self.rebuild_workers,
            army_first: self.army_first,
            saturation_percent: 100,
            provider: type_goal(units, worker, "supply_provider", provider, 0, 1)?,
            supply_margin: whole_supply("supply_margin", self.supply_margin)?,
            supply_ahead_percent: self.supply_ahead_percent,
            extractor: extractor.unit_type_id,
            gas_workers: self.gas_workers,
            gas_reserve: self.gas_reserve,
            goals,
            army,
            expansion: self.expansion,
            militia: self.militia,
            militia_reach: cells("militia.reach", self.militia.reach)?,
            army_supply: Supply::MAX,
            first_wave_tick: 0,
            attack: self.attack,
            defend_radius: cells("attack.defend_radius", self.attack.defend_radius)?,
            stage_distance: cells("attack.stage_distance", self.attack.stage_distance)?,
            casting: self.casting,
            quickens: true,
            keeps_exits: true,
            surrender: self.surrender,
        })
    }

    /// Refuses the numbers that would stall the brain or mean nothing.
    fn check_numbers(&self) -> Result<(), OpponentError> {
        if self.format_version != SCRIPT_FORMAT_VERSION {
            return Err(OpponentError::Version(self.format_version));
        }
        let fields = [
            ("decision_ticks", self.decision_ticks > 0),
            ("workers", self.workers > 0),
            (
                "army_first.workers",
                self.army_first.is_none_or(|pause| pause.workers > 0),
            ),
            ("goals.count", self.goals.iter().all(|goal| goal.count > 0)),
            ("army", !self.army.is_empty()),
            ("army.share", self.army.iter().all(|entry| entry.share > 0)),
            ("expansion.attempts", self.expansion.attempts > 0),
            (
                "militia.strength_percent",
                self.militia.strength_percent >= 100,
            ),
            ("militia.most_percent", self.militia.most_percent <= 100),
            ("attack.first_wave", self.attack.first_wave > 0),
            (
                "attack.largest_wave",
                self.attack.largest_wave >= self.attack.first_wave,
            ),
            ("attack.patience_ticks", self.attack.patience_ticks > 0),
            ("attack.retreat_percent", self.attack.retreat_percent <= 100),
            (
                "attack.outmatched_percent",
                self.attack.outmatched_percent >= 100,
            ),
            (
                "casting.least_enemy",
                self.casting.is_none_or(|plan| plan.least_enemy > 0),
            ),
            (
                "casting.area_worth",
                self.casting.is_none_or(|plan| plan.area_worth > 0),
            ),
            (
                "surrender.outmatched_percent",
                self.surrender
                    .is_none_or(|plan| plan.outmatched_percent >= 100),
            ),
        ];
        fields
            .iter()
            .find(|(_, valid)| !valid)
            .map_or(Ok(()), |(field, _)| Err(OpponentError::OutOfRange(field)))
    }
}

/// The largest authored radius, in cells: the longest side a map may have is far below it, and
/// its square fits the fixed-point range.
const MAX_RADIUS: i32 = 1_000;

fn unsuitable(role: &'static str, slug: &str) -> OpponentError {
    OpponentError::Unsuitable {
        role,
        slug: slug.to_owned(),
    }
}

/// An authored distance in cells as world units.
fn cells(field: &'static str, cells: u32) -> Result<SimScalar, OpponentError> {
    i32::try_from(cells)
        .ok()
        .filter(|&cells| cells <= MAX_RADIUS)
        .map(SimScalar::from_i32)
        .ok_or(OpponentError::OutOfRange(field))
}

fn whole_supply(field: &'static str, units: u32) -> Result<Supply, OpponentError> {
    Supply::checked_whole(units).ok_or(OpponentError::OutOfRange(field))
}

fn archetype<'a>(
    units: &'a UnitCatalog,
    role: &'static str,
    slug: &str,
) -> Result<&'a UnitArchetype, OpponentError> {
    units
        .get_by_slug(slug)
        .ok_or_else(|| OpponentError::UnknownIdentity {
            role,
            slug: slug.to_owned(),
        })
}

fn is_structure(archetype: &UnitArchetype) -> bool {
    matches!(archetype.shape, ShapeKind::BuildingDome { .. })
}

/// How a player whose worker is `worker` makes `target`, or `None` when they cannot.
fn recipe_of(
    units: &UnitCatalog,
    worker: &UnitArchetype,
    target: &UnitArchetype,
) -> Option<Recipe> {
    if !target.morph_only && worker.can_raise(target) {
        return Some(Recipe::Raise);
    }
    if target.faction != worker.faction {
        return None;
    }
    let trained = units.archetypes().any(|producer| {
        producer.faction == worker.faction
            && (producer.trains_units.contains(&target.slug) || hatches(units, producer, target))
    });
    if trained && !is_structure(target) {
        return Some(Recipe::Produce);
    }
    units
        .archetypes()
        .any(|source| {
            source.faction == worker.faction
                && units.morph_spec(source, target.unit_type_id).is_some()
        })
        .then_some(Recipe::Morph)
}

/// Whether `spawner`'s larva hatch into `target`.
pub(crate) fn hatches(
    units: &UnitCatalog,
    spawner: &UnitArchetype,
    target: &UnitArchetype,
) -> bool {
    spawner
        .capabilities
        .larva
        .as_ref()
        .and_then(|spec| units.get(spec.larva).ok())
        .and_then(|larva| units.morph_spec(larva, target.unit_type_id))
        .is_some_and(|morph| morph.hatch_range.is_some())
}

/// `target` and, for a structure, every type it can turn into, step by step.
fn descendants(units: &UnitCatalog, target: &UnitArchetype) -> BTreeSet<UnitTypeId> {
    let mut found = BTreeSet::from([target.unit_type_id]);
    if !is_structure(target) {
        return found;
    }
    let mut open = vec![target];
    while let Some(source) = open.pop() {
        for morph in &source.capabilities.morphs {
            if let Some(next) = units.get_by_slug(&morph.into) {
                if found.insert(next.unit_type_id) {
                    open.push(next);
                }
            }
        }
    }
    found
}

fn type_goal(
    units: &UnitCatalog,
    worker: &UnitArchetype,
    role: &'static str,
    target: &UnitArchetype,
    from_supply: u32,
    count: u32,
) -> Result<Goal, OpponentError> {
    Ok(Goal {
        from_supply: whole_supply("goals.from_supply", from_supply)?,
        subject: Subject::Type(target.unit_type_id),
        recipe: recipe_of(units, worker, target).ok_or_else(|| unsuitable(role, &target.slug))?,
        count,
        counts: descendants(units, target),
        new_base: false,
    })
}

fn resolve_goal(
    units: &UnitCatalog,
    upgrades: &UpgradeCatalog,
    worker: &UnitArchetype,
    goal: &ScriptGoal,
) -> Result<Goal, OpponentError> {
    if let Some(target) = units.get_by_slug(&goal.have) {
        let is_base = target.capabilities.is_resource_dropoff && worker.can_raise(target);
        if goal.new_base && !is_base {
            return Err(unsuitable("new_base", &goal.have));
        }
        return Ok(Goal {
            new_base: goal.new_base,
            ..type_goal(units, worker, "goal", target, goal.from_supply, goal.count)?
        });
    }
    let upgrade =
        upgrades
            .get_by_slug(&goal.have)
            .ok_or_else(|| OpponentError::UnknownIdentity {
                role: "goal",
                slug: goal.have.clone(),
            })?;
    let researched = units.archetypes().any(|structure| {
        structure.faction == worker.faction && structure.researches_upgrades.contains(&goal.have)
    });
    if !researched || goal.new_base {
        return Err(unsuitable("goal", &goal.have));
    }
    Ok(Goal {
        from_supply: whole_supply("goals.from_supply", goal.from_supply)?,
        subject: Subject::Upgrade(upgrade.upgrade_id),
        recipe: Recipe::Research,
        count: 1,
        counts: BTreeSet::new(),
        new_base: false,
    })
}

fn resolve_share(
    units: &UnitCatalog,
    worker: &UnitArchetype,
    entry: &ScriptShare,
) -> Result<Share, OpponentError> {
    let unit = archetype(units, "army", &entry.unit)?;
    let recipe = recipe_of(units, worker, unit)
        .filter(|_| !is_structure(unit) && is_fighter(unit))
        .ok_or_else(|| unsuitable("army", &entry.unit))?;
    Ok(Share {
        unit: unit.unit_type_id,
        recipe,
        weight: entry.share,
        from_supply: whole_supply("army.from_supply", entry.from_supply)?,
    })
}

/// Whether units of `archetype` belong to an army: mobile, armed and no gatherer.
pub(crate) fn is_fighter(archetype: &UnitArchetype) -> bool {
    !is_structure(archetype)
        && archetype.capabilities.harvester.is_none()
        && archetype.stance_armed(None)
}
