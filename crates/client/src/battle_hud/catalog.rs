//! Labels and capabilities of every identity a command card can show.
//!
//! # Responsibility
//! Turns the unit and upgrade catalogs into the plain facts a HUD needs: display names, what each
//! identity can do, and whether its media would let it appear at all.
//!
//! # How it fits
//! [`HudModel`](super::model::HudModel) builds one [`CommandCatalog`] per session generation, so
//! drawing never searches the catalogs or checks media. Whether an entry is usable *now* is not
//! here: that is a fact of the match, and it comes from
//! [`PlayerView::options`](sim_types::PlayerView::options).
//!
//! # Invariants
//! - Every name comes from a catalog row, or from the faction's own names in `card_words.ron`; every
//!   sentence on what a button does from the same file. No identity is named in code.
//! - Capabilities are read from optional archetype components, never from a type's identity.
//! - Mode entries come from `ToggleMode` abilities whose `SwitchMode` effect names one of their
//!   archetype's modes ([`mode_of_ability`]). A mode name is interned as a [`ModeId`] and compared
//!   only with other catalog strings, never with a literal.
//! - Cast entries come from targeted effect-tree abilities ([`cast_of_ability`]), interned as a
//!   [`CastId`] by name and target kind, in catalog order, the same way.
//! - An identity is unpresentable exactly when
//!   [`ClientMediaStatus::presentable`](crate::media::ClientMediaStatus::presentable) refuses it.
//! - An identity's placeholder line is
//!   [`ClientMediaStatus::placeholder_line`](crate::media::ClientMediaStatus::placeholder_line),
//!   copied once per session generation ([`CommandCatalog::label_placeholders`]), so drawing it
//!   allocates nothing.

use std::collections::{BTreeMap, BTreeSet};

use sim_core::catalog::EffectNode;
use sim_core::upgrades::{UpgradeCatalog, ATTACK_DASH_ABILITY_SLUG, OVERCLOCK_ABILITY_SLUG};
use sim_core::{UnitArchetype, UnitCatalog};
use sim_types::enums::ShapeKind;
use sim_types::{
    AbilityEffectSpec, AbilitySpec, AutocastKey, AutocastSource, HealDrain, SimScalar,
    StanceOrders, ToggleNames, UnitTypeId, UpgradeEffect,
};

use super::card_names::CardNames;
use super::card_words::{healed_units, listed, CardWords, CommandWords, MapObjectWords};
use crate::battle_pipeline::clock::SIM_TICK_PERIOD;
use crate::battle_pipeline::commands::{
    cast_of_ability, is_armed, mode_of_ability, CastKey, CastTarget, ZoneKey,
};

/// What one catalog identity is called and can do.
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is an independent capability a card entry depends on"
)]
pub struct ArchetypeCommands {
    /// Display name.
    pub label: String,
    /// The name for a card button too narrow for `label` ([`CardNames`]). Empty where the label
    /// is short enough.
    pub short: String,
    /// Whether it can walk or fly.
    pub mobile: bool,
    /// The plain orders (Stop, Hold Position) and the A command it accepts in its default
    /// stance, from `UnitArchetype::stance_orders` (plans `2026-11-23-anchored-commands` D-4 and
    /// `2026-11-24-attack-orders` D-4).
    pub default_orders: StanceOrders,
    /// The plain orders and A command it accepts in each of its modes, indexed like the
    /// archetype's `modes` (as `ModeStateView::settled_mode` reports a mode), from the same
    /// function.
    pub mode_orders: Vec<StanceOrders>,
    /// Whether it carries any weapon in its default stance ([`is_armed`]).
    pub armed: bool,
    /// Whether it can gather resources.
    pub harvester: bool,
    /// Whether it has an overclock ability, researched or not.
    pub overclock: bool,
    /// Catalog ID of the upgrade that unlocks its overclock, if one must be researched.
    pub overclock_unlock: Option<u32>,
    /// Its mode abilities, one per mode, in `ModeId` order.
    pub modes: Vec<ModeCommand>,
    /// Its targeted effect-tree abilities, one per cast, in `CastId` order.
    pub casts: Vec<CastCommand>,
    /// Whether it can transport other units.
    pub carrier: bool,
    /// Whether its card's unload is the targeted Unload All At (`TransportSpec::targeted_unload`)
    /// rather than an untargeted Unload All (plan `2026-12-07-transport-unload-cadence`
    /// Amendment 1, D-A11).
    pub targeted_unload: bool,
    /// Whether it has Load All (`TransportSpec::load_all_radius`; D-A6, D-A11).
    pub load_all: bool,
    /// Whether it may merge with a partner (`UnitCapabilities::merge`; plan
    /// `2026-12-15-hellbat-archon-battlecruiser` D-4, §10): its card shows Merge.
    pub merges: bool,
    /// Its garrison (`TransportSpec::garrison`), whose redirects give its card Attack, Stop and
    /// Stim, and whose smart load gives it Load (plan `2026-12-09-bunker-garrison` D-12).
    pub garrison: Option<sim_types::GarrisonSpec>,
    /// Whether it picks a chosen unit up by a targeted Load (`TransportSpec::smart_load`).
    pub smart_load: bool,
    /// Whether it is a structure.
    pub structure: bool,
    /// Whether its owner may cancel it while it is a foundation (`FoundationSpec::cancelable`;
    /// plan `2026-12-09-nydus-network` D-8): the card offers no Cancel for one that may not.
    pub cancelable: bool,
    /// Whether it has a shield to show.
    pub shielded: bool,
    /// Whether anything of it spends energy ([`spends_energy`]): only then is its energy shown.
    pub spends_energy: bool,
    /// Mobile units it can train, in catalog order.
    pub trains: Vec<UnitTypeId>,
    /// Catalog IDs of the upgrades it can research, in catalog order.
    pub researches: Vec<u32>,
    /// The card names of its rally slots, in slot order, from its authored rally ability (plan
    /// `2026-11-25-rallies` D-1, D-8). Empty for an archetype without an authored rally: one
    /// that trains nothing has no rally, and the default ability has no name in data, so a
    /// trainer without one still rallies by a right click but has no card entry. A row that
    /// authors a rally without training (a structure whose set-down passengers take it, plan
    /// `2026-12-09-nydus-network` D-5) has its entries, as the simulation admits its rally.
    pub rally_labels: Vec<String>,
    /// Structures this unit can raise, in catalog order. Empty for all but builders. A row that
    /// is reached only by morphing (`morph_only`) is never raised, so it is not listed (plan
    /// `2026-12-02-morphs-larva-warpin-power` D-3).
    pub raises: Vec<UnitTypeId>,
    /// Whether one of `raises` takes minerals and gas in, which makes it a town hall: without one
    /// a player's structures are revealed.
    pub founds_hall: bool,
    /// The archetypes it can morph into, one per authored `MorphSpec`, in authored order (plan
    /// `2026-12-02-morphs-larva-warpin-power` WP3). Empty for one that morphs into nothing.
    pub morphs: Vec<UnitTypeId>,
    /// The targets among `morphs` that hatch as new units (a morph with a hatch range: a larva's
    /// egg, plan `2026-12-02-morphs-larva-warpin-power` D-9), in authored order. Their entries
    /// name the product rather than "Morph into" (WP8).
    pub hatching: Vec<UnitTypeId>,
    /// What its larva hatch into, for a larva spawner: its larva archetype's `hatching` (plan
    /// D-8, WP8; the spawner's card stands in for larva's conjoined selection, B-281). Empty for
    /// one that spawns no larva.
    pub larva_products: Vec<UnitTypeId>,
    /// What to tell of its larva, for a larva spawner.
    pub larva: Option<LarvaWords>,
    /// The units its warp ability warps in, in authored order (plan D-13, WP8). Empty for one
    /// without a warp ability.
    pub warps: Vec<UnitTypeId>,
    /// What it costs, minerals and gas together: the panel leads with the kind worth most.
    pub worth: u32,
    /// What it is and what it is for, one sentence a line, for the tooltips of the entries that
    /// make it.
    pub summary: String,
    /// Why this identity cannot be shown, if it cannot.
    pub unpresentable: Option<String>,
    /// "Interim placeholder media: shows <donor>" when its media is an interim placeholder
    /// (plan `2026-12-15-swarm-playable.md` D-6), shown on its focus card and its product
    /// tooltips.
    pub placeholder: Option<String>,
    /// Its hangar's card facts, if it has a hangar (plan
    /// `2026-12-01-death-spawns-and-hangar-commands` D-9).
    pub hangar: Option<HangarCommands>,
    /// Its autocast switches, in the order of its switch bits (plan
    /// `2026-12-07-autocast-toggle` D-8). Empty for one without an autocast.
    pub autocasts: Vec<AutocastCommand>,
}

/// What a player must know of the larva of one spawner, in words from the catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LarvaWords {
    /// How larva come and what brings more, one sentence a line, for the tooltip of a product
    /// that waits for one.
    pub help: String,
    /// The same as one line, for a player whose minerals pile up without a larva.
    pub hint: String,
    /// Mineral price of the hall that brings more.
    pub hall_minerals: u32,
}

/// One autocast of an archetype, as the card needs it (plan `2026-12-07-autocast-toggle` D-8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AutocastCommand {
    /// The autocast's key, which the switch command carries.
    pub key: AutocastKey,
    /// Its bit in the unit's switch word (`AutocastView::on`).
    pub index: u8,
    /// Catalog ID of the upgrade its ability needs first, if one must be researched: the attack
    /// dash's unlock, or the morph's first required upgrade.
    pub unlock: Option<u32>,
}

/// What the card needs of a hangar (plan `2026-12-01-death-spawns-and-hangar-commands` D-9):
/// the member it builds, its price, and whether the player may switch automatic builds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HangarCommands {
    /// The member archetype, which names the build entry and the count line.
    pub member: UnitTypeId,
    /// One member's mineral cost.
    pub minerals: u32,
    /// One member's gas cost.
    pub gas: u32,
    /// Whether automatic builds may be switched (`HangarSpec::auto_build_toggle`).
    pub auto_build_toggle: bool,
}

/// A mode of the catalog, interned in catalog order (by archetype, then by ability).
///
/// Archetypes that declare the same mode name share one ID, and so one pair of card entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ModeId(pub u16);

/// One archetype's way into and out of one mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModeCommand {
    /// The mode.
    pub mode: ModeId,
    /// Index of the archetype's first ability that switches it.
    pub ability_index: u8,
    /// Index of the mode in the archetype's `modes`, as `ModeStateView::settled_mode` reports it.
    pub mode_index: u8,
    /// Catalog ID of the upgrade that unlocks the ability, if one must be researched.
    pub unlock: Option<u32>,
    /// The switch's key when the mode has a zone, entered on a point (plan
    /// `2026-12-08-liberator-defender-viking-landing` C-2); `None` for every other mode.
    pub zone: Option<ZoneKey>,
    /// What entering the mode takes.
    pub enter_spend: AbilitySpend,
    /// What leaving it takes: no energy for a transient mode, which is left for free.
    pub leave_spend: AbilitySpend,
}

/// What one use of an ability takes of its caster, from the catalog.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AbilitySpend {
    /// Energy, in whole points.
    pub energy: u32,
    /// Cooldown after the use, in ticks at 25 Hz.
    pub cooldown_ticks: u16,
}

impl AbilitySpend {
    fn of(ability: &AbilitySpec) -> Self {
        Self {
            energy: ability.energy_cost.0.to_num(),
            cooldown_ticks: ability.cooldown_ticks,
        }
    }
}

/// A targeted cast of the catalog, interned in catalog order (by archetype, then by ability).
///
/// Archetypes that declare an ability of the same shown name and target kind share one ID, and so
/// one card entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CastId(pub u16);

/// One archetype's way to one cast.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CastCommand {
    /// The cast.
    pub cast: CastId,
    /// Index of the archetype's first ability for it.
    pub ability_index: u8,
    /// Catalog ID of the upgrade that unlocks the ability, if one must be researched.
    pub unlock: Option<u32>,
    /// What a cast takes.
    pub spend: AbilitySpend,
    /// Minerals a cast takes of the player: the price of the structure it lays.
    pub minerals: u32,
    /// Gas a cast takes of the player, likewise.
    pub gas: u32,
}

/// The name of one cast and what arms it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CastLabels {
    /// The entry's label: the ability's catalog `name`, or its faction's own name for it
    /// ([`CardWords::shown_name`]).
    pub name: String,
    /// What it does, in one sentence.
    pub says: String,
    /// The ability on the first archetype that declares it, which a cast mode carries.
    pub key: CastKey,
    /// Whether it aims at a point or a unit.
    pub target: CastTarget,
    /// Whether a cast ends its caster ([`destroys_caster`]).
    pub destroys_caster: bool,
}

/// The names of one mode and of its two commands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModeLabels {
    /// The mode's catalog name, which the simulation's ability effect names.
    pub mode_name: String,
    /// The command that enters it: the ability's `name`.
    pub enter: String,
    /// The command that leaves it: the ability's `leave_name`.
    pub leave: String,
    /// What entering it does, in one sentence.
    pub enter_says: String,
    /// What leaving it does, in one sentence.
    pub leave_says: String,
}

/// What one upgrade is called.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpgradeCommand {
    /// Display name.
    pub label: String,
    /// The name for a card button too narrow for `label`. Empty where the label is short enough.
    pub short: String,
    /// What it gives and to whom, in one sentence.
    pub says: String,
    /// Display name of the structure that researches it.
    pub researched_at: String,
}

/// Labels and capabilities of every identity a card can show, from catalog data alone.
#[derive(Debug, Default)]
pub struct CommandCatalog {
    archetypes: BTreeMap<UnitTypeId, ArchetypeCommands>,
    upgrades: BTreeMap<u32, UpgradeCommand>,
    /// Every mode, indexed by [`ModeId`]; labels from the first archetype that declares it.
    modes: Vec<ModeLabels>,
    /// Every cast, indexed by [`CastId`]; labels from the first archetype that declares it.
    casts: Vec<CastLabels>,
    /// Every autocast's card name and toggle captions, by key; from the first archetype that
    /// declares it.
    autocasts: BTreeMap<AutocastKey, AutocastLabels>,
    /// The targets of the mobile units' morphs, each with its number within its faction
    /// ([`unit_morphs`]).
    unit_morphs: BTreeMap<UnitTypeId, usize>,
    /// See [`Self::is_ordered_unit`].
    ordered_units: BTreeSet<UnitTypeId>,
    /// What the commands that are no authored ability do.
    commands: CommandWords,
    /// What a click on a thing of the map says of it.
    map_objects: MapObjectWords,
}

/// The card's words for one autocast (plan `2026-12-07-autocast-toggle` D-8, Amendment 1 D-A3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutocastLabels {
    /// The ability's card name.
    pub name: String,
    /// What it does, in one sentence.
    pub says: String,
    /// For a toggle, its two captions: the action that switches it on and the one that switches
    /// it off. `None` for a right-click `AutoCast` switch.
    pub toggle: Option<ToggleNames>,
}

/// The mobile units of `archetypes` that one of them makes on an order.
fn ordered_units(archetypes: &BTreeMap<UnitTypeId, ArchetypeCommands>) -> BTreeSet<UnitTypeId> {
    let sources = archetypes.values();
    let products = sources.flat_map(|source| [&source.trains, &source.morphs, &source.warps]);
    let is_mobile = |unit: &UnitTypeId| archetypes.get(unit).is_some_and(|unit| unit.mobile);
    products.flatten().copied().filter(is_mobile).collect()
}

impl CommandCatalog {
    /// Derives the catalog of one session.
    ///
    /// `unpresentable` returns why an identity cannot be shown, or `None` if it can. It is a
    /// parameter so that this derivation needs no running application.
    #[must_use]
    pub fn build(
        units: &UnitCatalog,
        upgrades: &UpgradeCatalog,
        unpresentable: impl Fn(UnitTypeId) -> Option<String>,
    ) -> Self {
        let modes = intern_modes(units);
        let casts = intern_casts(units, &CardWords::default());
        let archetypes: BTreeMap<_, _> = units
            .archetypes()
            .map(|archetype| {
                let id = archetype.unit_type_id;
                let mut commands = commands_of(archetype, units, upgrades, unpresentable(id));
                commands.summary = summary_of(archetype, units, upgrades, &commands);
                let larva = archetype.capabilities.larva.as_ref();
                commands.larva_products = larva
                    .and_then(|spec| units.get(spec.larva).ok())
                    .map_or_else(Vec::new, |larva| hatching_of(larva, units));
                commands.larva = larva_words(archetype, units);
                commands.modes = mode_commands(archetype, upgrades, &modes);
                commands.casts =
                    cast_commands(archetype, units, upgrades, (&casts, &CardWords::default()));
                (id, commands)
            })
            .collect();
        Self {
            ordered_units: ordered_units(&archetypes),
            archetypes,
            upgrades: upgrades
                .upgrades()
                .map(|upgrade| {
                    let label = upgrade.display_name.clone();
                    let command = UpgradeCommand {
                        label,
                        short: String::new(),
                        says: String::new(),
                        researched_at: units
                            .get_by_slug(&upgrade.researched_at)
                            .map_or_else(String::new, |lab| lab.display_name.clone()),
                    };
                    (upgrade.upgrade_id, command)
                })
                .collect(),
            modes,
            casts,
            autocasts: intern_autocasts(units),
            unit_morphs: unit_morphs(units),
            commands: CommandWords::default(),
            map_objects: MapObjectWords::default(),
        }
    }

    /// The number of the morph into `target` among those of its faction's mobile units, from 0 in
    /// the catalog's order of the units that morph; `None` for a structure's morph and for what
    /// hatches.
    #[must_use]
    pub fn unit_morph_rank(&self, target: UnitTypeId) -> Option<usize> {
        self.unit_morphs.get(&target).copied()
    }

    /// The most morphs of mobile units any faction has.
    #[must_use]
    pub fn most_unit_morphs(&self) -> usize {
        self.unit_morphs.values().max().map_or(0, |last| last + 1)
    }

    /// The card name of the autocast `key`, or an empty string for one the catalog lacks.
    #[must_use]
    pub fn autocast_name(&self, key: AutocastKey) -> &str {
        self.autocasts
            .get(&key)
            .map_or("", |labels| labels.name.as_str())
    }

    /// The toggle captions of the autocast `key`, if it is a toggle (plan
    /// `2026-12-07-autocast-toggle` Amendment 1, D-A3, D-A7).
    #[must_use]
    pub fn autocast_toggle(&self, key: AutocastKey) -> Option<&ToggleNames> {
        self.autocasts.get(&key)?.toggle.as_ref()
    }

    /// Every autocast's key, in key order.
    pub fn autocast_keys(&self) -> impl Iterator<Item = AutocastKey> + '_ {
        self.autocasts.keys().copied()
    }

    /// The name and key of `cast`, if the catalog declares it.
    #[must_use]
    pub fn cast(&self, cast: CastId) -> Option<&CastLabels> {
        self.casts.get(usize::from(cast.0))
    }

    /// Every cast's ID, in catalog order.
    pub fn cast_ids(&self) -> impl Iterator<Item = CastId> {
        (0..self.casts.len()).filter_map(|index| u16::try_from(index).ok().map(CastId))
    }

    /// The names of `mode`, if the catalog declares it.
    #[must_use]
    pub fn mode(&self, mode: ModeId) -> Option<&ModeLabels> {
        self.modes.get(usize::from(mode.0))
    }

    /// Every mode's ID, in catalog order.
    pub fn mode_ids(&self) -> impl Iterator<Item = ModeId> {
        (0..self.modes.len()).filter_map(|index| u16::try_from(index).ok().map(ModeId))
    }

    /// The facts of `unit_type`, if the catalog holds it.
    #[must_use]
    pub fn archetype(&self, unit_type: UnitTypeId) -> Option<&ArchetypeCommands> {
        self.archetypes.get(&unit_type)
    }

    /// The display name of `unit_type`, or an empty string for an identity outside the catalog.
    ///
    /// The tick driver stops a battle that publishes such an identity, so a HUD never shows one.
    #[must_use]
    pub fn label(&self, unit_type: UnitTypeId) -> &str {
        self.archetype(unit_type)
            .map_or("", |archetype| archetype.label.as_str())
    }

    /// Sets each identity's placeholder line from `line` (plan `2026-12-15-swarm-playable.md`
    /// D-6), which returns it or `None`; a parameter, like `build`'s `unpresentable`, so that
    /// the catalog needs no running application.
    pub fn label_placeholders(&mut self, line: impl Fn(UnitTypeId) -> Option<String>) {
        for (&unit_type, archetype) in &mut self.archetypes {
            archetype.placeholder = line(unit_type);
        }
    }

    /// Gives each identity and upgrade its short name from `names`, whose keys are the slugs of
    /// `units` and `upgrades`.
    pub fn shorten(&mut self, names: &CardNames, units: &UnitCatalog, upgrades: &UpgradeCatalog) {
        for unit in units.archetypes() {
            if let (Some(commands), Some(short)) = (
                self.archetypes.get_mut(&unit.unit_type_id),
                names.units.get(&unit.slug),
            ) {
                commands.short.clone_from(short);
            }
        }
        for upgrade in upgrades.upgrades() {
            if let (Some(commands), Some(short)) = (
                self.upgrades.get_mut(&upgrade.upgrade_id),
                names.upgrades.get(&upgrade.slug),
            ) {
                commands.short.clone_from(short);
            }
        }
    }

    /// Whether `unit_type` is a mobile unit that something trains, hatches into, warps in or morphs
    /// into: one a player orders and waits for.
    #[must_use]
    pub fn is_ordered_unit(&self, unit_type: UnitTypeId) -> bool {
        self.ordered_units.contains(&unit_type)
    }

    /// What to tell a player who lacks the larva that hatches `product`; `None` for a product no
    /// larva hatches.
    #[must_use]
    pub fn larva_words(&self, product: UnitTypeId) -> Option<&LarvaWords> {
        self.archetypes
            .values()
            .find(|spawner| spawner.larva_products.contains(&product))
            .and_then(|spawner| spawner.larva.as_ref())
    }

    /// Gives each ability, mode, command and upgrade its sentence from `words`, and each cast the
    /// name its faction shows. Casts are interned anew: two factions that name one ability
    /// differently have an entry each.
    pub fn describe(&mut self, words: &CardWords, units: &UnitCatalog, upgrades: &UpgradeCatalog) {
        self.casts = intern_casts(units, words);
        for unit in units.archetypes() {
            if let Some(commands) = self.archetypes.get_mut(&unit.unit_type_id) {
                commands.casts = cast_commands(unit, units, upgrades, (&self.casts, words));
            }
        }
        for mode in &mut self.modes {
            if let Some(says) = words.modes.get(&mode.mode_name) {
                mode.enter_says.clone_from(&says.enter);
                mode.leave_says.clone_from(&says.leave);
            }
        }
        for labels in self.autocasts.values_mut() {
            if let Some(says) = words.abilities.get(&labels.name) {
                // The button of the same name has the filled sentence; this one is its right click.
                if !says.contains('{') {
                    labels.says.clone_from(says);
                }
            }
        }
        for upgrade in upgrades.upgrades() {
            if let Some(command) = self.upgrades.get_mut(&upgrade.upgrade_id) {
                command.says = words.of_upgrade(units, upgrade);
            }
        }
        self.commands.clone_from(&words.commands);
        self.map_objects.clone_from(&words.map_objects);
    }

    /// What a click on a thing of the map says of it.
    #[must_use]
    pub const fn map_object_words(&self) -> &MapObjectWords {
        &self.map_objects
    }

    /// What the commands that are no authored ability do, in one sentence each.
    #[must_use]
    pub const fn command_words(&self) -> &CommandWords {
        &self.commands
    }

    /// What the autocast `key` does, or an empty string for one the catalog lacks.
    #[must_use]
    pub fn autocast_says(&self, key: AutocastKey) -> &str {
        self.autocasts
            .get(&key)
            .map_or("", |labels| labels.says.as_str())
    }

    /// The placeholder line of `unit_type`, if its media is an interim placeholder.
    #[must_use]
    pub fn placeholder(&self, unit_type: UnitTypeId) -> Option<&str> {
        self.archetype(unit_type)
            .and_then(|archetype| archetype.placeholder.as_deref())
    }

    /// The facts of the upgrade with catalog ID `upgrade`, if the catalog holds it.
    #[must_use]
    pub fn upgrade(&self, upgrade: u32) -> Option<&UpgradeCommand> {
        self.upgrades.get(&upgrade)
    }
}

/// The sentences of [`ArchetypeCommands::summary`]: the authored description, then the uses a
/// player must know to choose, each read from the capability that gives it.
fn summary_of(
    archetype: &UnitArchetype,
    units: &UnitCatalog,
    upgrades: &UpgradeCatalog,
    commands: &ArchetypeCommands,
) -> String {
    let capabilities = &archetype.capabilities;
    let mut lines = vec![archetype.lore_description.clone()];
    if capabilities.harvester.is_some() {
        lines.push("Right-click a crystal or a gas building to gather.".into());
    }
    if !archetype.supply_provided.is_zero() {
        lines.push(format!(
            "Raises your supply limit by {}.",
            archetype.supply_provided
        ));
    }
    if capabilities.is_gas_extractor {
        lines.push("Build it on a gas node, then send workers in to gather gas.".into());
    }
    if capabilities.is_resource_dropoff {
        lines.push("Workers bring minerals and gas here.".into());
    }
    let products: Vec<&str> = commands
        .trains
        .iter()
        .filter_map(|product| units.get(*product).ok())
        .map(|product| product.display_name.as_str())
        .collect();
    if !products.is_empty() {
        lines.push(format!("Trains {}.", products.join(", ")));
    }
    if !commands.researches.is_empty() {
        lines.push("Researches upgrades.".into());
    }
    if let Some(spec) = &capabilities.extra_lines {
        let served: Vec<&str> = spec
            .serves
            .iter()
            .filter_map(|slug| units.get_by_slug(slug))
            .map(|structure| structure.display_name.as_str())
            .collect();
        lines.push(format!(
            "Build it against one of these, and that building trains {} units at once: {}. Each takes one.",
            1 + u16::from(spec.lines),
            served.join(", ")
        ));
    }
    if is_structure(archetype) && sees_farthest(archetype, units) {
        lines.push(format!(
            "Sees {} cells far, farther than any other unit or building of yours.",
            archetype.sight_radius.to_f32()
        ));
    }
    if lines.len() == 1 && !is_armed(archetype) {
        lines.extend(allowed_by(archetype, units, upgrades));
    }
    let healed = archetype
        .abilities
        .iter()
        .find_map(|ability| healed_units(units, archetype, ability));
    lines.extend(healed.map(|names| format!("Heals {names}.")));
    let attack = match (&archetype.ground_weapon, &archetype.air_weapon) {
        (Some(_), Some(_)) => Some("Attacks ground and air."),
        (Some(_), None) => Some("Attacks ground only."),
        (None, Some(_)) => Some("Attacks air only."),
        (None, None) => None,
    };
    lines.extend(attack.map(Into::into));
    lines.retain(|line| !line.is_empty());
    lines.join("\n")
}

/// Whether `archetype` sees farther than everything else of its faction, in any mode.
fn sees_farthest(archetype: &UnitArchetype, units: &UnitCatalog) -> bool {
    units
        .archetypes()
        .filter(|other| other.faction == archetype.faction)
        .filter(|other| other.unit_type_id != archetype.unit_type_id)
        .all(|other| {
            let modes = other
                .modes
                .iter()
                .filter_map(|mode| mode.sight_radius_override);
            modes
                .chain([other.sight_radius])
                .all(|sight| sight < archetype.sight_radius)
        })
}

/// What needs `structure` to stand, in one sentence: the use of a building that has no other.
fn allowed_by(
    structure: &UnitArchetype,
    units: &UnitCatalog,
    upgrades: &UpgradeCatalog,
) -> Option<String> {
    if !is_structure(structure) {
        return None;
    }
    let made = units
        .archetypes()
        .filter(|made| made.requires_structures.contains(&structure.slug))
        .map(|made| made.display_name.as_str());
    let researched = upgrades
        .upgrades()
        .filter(|upgrade| upgrade.requires_structures.contains(&structure.slug))
        .map(|upgrade| upgrade.display_name.as_str());
    let names: Vec<&str> = made.chain(researched).collect();
    listed(&names).map(|names| format!("Needed for {names}."))
}

/// Whether anything of `archetype` spends its energy: an ability that costs some, a healer that
/// drains the caster's energy per point restored, or a mode that drains it while it lasts. Every
/// archetype may hold energy by its data; one with no such use would show a number that means
/// nothing.
fn spends_energy(archetype: &UnitArchetype) -> bool {
    archetype.abilities.iter().any(|ability| {
        ability.energy_cost > SimScalar::ZERO
            || ability
                .effect
                .healer()
                .is_some_and(|spec| matches!(spec.drain, HealDrain::CasterEnergy { .. }))
    }) || archetype
        .modes
        .iter()
        .any(|mode| mode.energy_cost_per_second > SimScalar::ZERO)
}

fn commands_of(
    archetype: &UnitArchetype,
    units: &UnitCatalog,
    upgrades: &UpgradeCatalog,
    unpresentable: Option<String>,
) -> ArchetypeCommands {
    ArchetypeCommands {
        label: archetype.display_name.clone(),
        mobile: !archetype.is_immobile_by_default(),
        default_orders: archetype.stance_orders(None),
        mode_orders: archetype
            .modes
            .iter()
            .map(|mode| archetype.stance_orders(Some(mode)))
            .collect(),
        armed: is_armed(archetype),
        harvester: archetype.capabilities.harvester.is_some(),
        overclock: archetype.overclock.is_some(),
        overclock_unlock: unlock_of(archetype, OVERCLOCK_ABILITY_SLUG, upgrades),
        modes: Vec::new(),
        casts: Vec::new(),
        carrier: archetype.capabilities.transport.is_some(),
        targeted_unload: archetype
            .capabilities
            .transport
            .as_ref()
            .is_some_and(|spec| spec.targeted_unload),
        load_all: archetype
            .capabilities
            .transport
            .as_ref()
            .is_some_and(|spec| spec.load_all_radius.is_some()),
        merges: archetype.capabilities.merge.is_some(),
        garrison: archetype
            .capabilities
            .transport
            .as_ref()
            .and_then(|spec| spec.garrison),
        smart_load: archetype
            .capabilities
            .transport
            .as_ref()
            .is_some_and(|spec| spec.smart_load),
        structure: is_structure(archetype),
        cancelable: archetype.foundation.cancelable,
        shielded: archetype.max_shields > SimScalar::ZERO,
        spends_energy: spends_energy(archetype),
        // Structures in a production list are raised by builders, not trained.
        trains: archetype
            .trains_units
            .iter()
            .filter_map(|slug| units.get_by_slug(slug))
            .filter(|product| !is_structure(product))
            .map(|product| product.unit_type_id)
            .collect(),
        researches: archetype
            .researches_upgrades
            .iter()
            .filter_map(|slug| upgrades.get_by_slug(slug))
            .map(|upgrade| upgrade.upgrade_id)
            .collect(),
        rally_labels: archetype
            .rally
            .iter()
            .flat_map(|rally| rally.slots.iter().map(|slot| slot.label.clone()))
            .collect(),
        raises: units
            .archetypes()
            .filter(|structure| archetype.can_raise(structure) && !structure.morph_only)
            .map(|structure| structure.unit_type_id)
            .collect(),
        founds_hall: units.archetypes().any(|hall| {
            hall.capabilities.is_resource_dropoff && !hall.morph_only && archetype.can_raise(hall)
        }),
        morphs: archetype
            .capabilities
            .morphs
            .iter()
            .filter_map(|spec| units.get_by_slug(&spec.into))
            .map(|target| target.unit_type_id)
            .collect(),
        hatching: hatching_of(archetype, units),
        larva_products: Vec::new(),
        larva: None,
        warps: archetype
            .capabilities
            .warp_train
            .iter()
            .flat_map(|spec| spec.products.iter().map(|product| product.unit))
            .collect(),
        worth: archetype.mineral_cost + archetype.gas_cost,
        summary: String::new(),
        short: String::new(),
        unpresentable,
        placeholder: None,
        hangar: archetype.capabilities.hangar.and_then(|spec| {
            let member = units.get(spec.member).ok()?;
            Some(HangarCommands {
                member: spec.member,
                minerals: member.mineral_cost,
                gas: member.gas_cost,
                auto_build_toggle: spec.auto_build_toggle,
            })
        }),
        autocasts: autocast_commands(archetype, units, upgrades),
    }
}

/// `archetype`'s autocasts with their keys, bits and unlocks (plan `2026-12-07-autocast-toggle`
/// D-8). An entry whose source does not resolve (a catalog the loader would refuse) is left out.
fn autocast_commands(
    archetype: &UnitArchetype,
    units: &UnitCatalog,
    upgrades: &UpgradeCatalog,
) -> Vec<AutocastCommand> {
    archetype
        .capabilities
        .autocasts
        .iter()
        .zip(0_u8..)
        .filter_map(|(spec, index)| {
            let key = units.autocast_key(archetype, spec)?;
            let unlock = match &spec.source {
                AutocastSource::AttackDash => {
                    unlock_of(archetype, ATTACK_DASH_ABILITY_SLUG, upgrades)
                }
                // 5.0.14 `VolatileBurstBuilding` needs no research (plan Amendment 1, D-A5).
                AutocastSource::AcquireExcluded => None,
                // The leave of a mode unlocks with the mode's switch (plan
                // `2026-12-12-sc2-mechanic-gaps` D-4).
                AutocastSource::LeaveMode(name) => archetype
                    .abilities
                    .iter()
                    .find(|ability| {
                        matches!(&ability.effect, AbilityEffectSpec::SwitchMode { mode_name }
                            if mode_name == name)
                    })
                    .and_then(|ability| unlock_of(archetype, &ability.name, upgrades)),
                // A healer's autocast unlocks with its cast (plan `2026-12-16-heal-and-repair`
                // D-6).
                AutocastSource::Ability(name) => unlock_of(archetype, name, upgrades),
                AutocastSource::Morph(_) => archetype
                    .capabilities
                    .morphs
                    .iter()
                    .find(|morph| spec.source.is_morph_into(&morph.into))
                    .and_then(|morph| morph.requires_upgrades.first())
                    .and_then(|slug| upgrades.get_by_slug(slug))
                    .map(|upgrade| upgrade.upgrade_id),
            };
            Some(AutocastCommand { key, index, unlock })
        })
        .collect()
}

/// Every autocast's card name and toggle captions, by key, from the first archetype that
/// declares it.
fn intern_autocasts(units: &UnitCatalog) -> BTreeMap<AutocastKey, AutocastLabels> {
    let mut names = BTreeMap::new();
    for archetype in units.archetypes() {
        for spec in &archetype.capabilities.autocasts {
            if let Some(key) = units.autocast_key(archetype, spec) {
                names.entry(key).or_insert_with(|| AutocastLabels {
                    name: spec.name.clone(),
                    says: String::new(),
                    toggle: spec.toggle.clone(),
                });
            }
        }
    }
    names
}

/// The words on the larva of `archetype`, if it spawns any: its own timer, the hall of its faction
/// a builder can raise, and the ability of its faction that injects larva.
fn larva_words(archetype: &UnitArchetype, units: &UnitCatalog) -> Option<LarvaWords> {
    let spec = archetype.capabilities.larva.as_ref()?;
    let own = |other: &&UnitArchetype| other.faction == archetype.faction;
    let hall = units
        .archetypes()
        .filter(own)
        .find(|other| other.capabilities.larva.is_some() && !other.morph_only)
        .unwrap_or(archetype);
    let spells = units.spells();
    let injects = |ability: &&AbilitySpec| {
        matches!(&ability.effect, AbilityEffectSpec::Effect(name) if spells
            .effect_id(name)
            .and_then(|id| spells.node(id))
            .is_some_and(|node| matches!(node.kind, EffectNode::QueueLarvaInject { .. })))
    };
    let inject = units.archetypes().filter(own).find_map(|caster| {
        let ability = caster.abilities.iter().find(injects)?;
        Some(format!(", or {} ({})", ability.name, caster.display_name))
    });
    let more = format!(
        "For more: another {}{}.",
        hall.display_name,
        inject.unwrap_or_default()
    );
    let period = SIM_TICK_PERIOD.as_secs_f32() * spec.period_ticks.to_f32();
    Some(LarvaWords {
        help: format!(
            "This unit hatches from a larva. Your {} grows one every {period:.0} s while fewer than \
             {} are there.\n{more}",
            archetype.display_name, spec.natural_cap
        ),
        hint: format!("No larva is left to hatch a unit from. {more}"),
        hall_minerals: hall.mineral_cost,
    })
}

/// The targets of `archetype`'s morphs that hatch as new units (a hatch range), in authored
/// order.
fn hatching_of(archetype: &UnitArchetype, units: &UnitCatalog) -> Vec<UnitTypeId> {
    archetype
        .capabilities
        .morphs
        .iter()
        .filter(|spec| spec.hatch_range.is_some())
        .filter_map(|spec| units.get_by_slug(&spec.into))
        .map(|target| target.unit_type_id)
        .collect()
}

/// The targets of the morphs of mobile units, each with its number within the faction of the unit
/// that morphs, in catalog order. What hatches from a larva is a product, not a morph of the unit.
fn unit_morphs(units: &UnitCatalog) -> BTreeMap<UnitTypeId, usize> {
    let mut ranks = BTreeMap::new();
    let mut counts = BTreeMap::new();
    for source in units.archetypes().filter(|source| !is_structure(source)) {
        let count = counts.entry(source.faction).or_insert(0_usize);
        let morphs = source.capabilities.morphs.iter();
        for target in morphs
            .filter(|spec| spec.hatch_range.is_none())
            .filter_map(|spec| units.get_by_slug(&spec.into))
        {
            ranks.entry(target.unit_type_id).or_insert_with(|| {
                *count += 1;
                *count - 1
            });
        }
    }
    ranks
}

/// Whether a use of `ability` ends its caster, by the effect that does so.
const fn destroys_caster(ability: &AbilitySpec) -> bool {
    matches!(
        ability.effect,
        AbilityEffectSpec::Detonate | AbilityEffectSpec::Salvage(_)
    )
}

/// The upgrade whose effects unlock `archetype`'s ability named `ability`, if any.
fn unlock_of(archetype: &UnitArchetype, ability: &str, upgrades: &UpgradeCatalog) -> Option<u32> {
    upgrades
        .upgrades()
        .find(|upgrade| {
            upgrade.effects.iter().any(|effect| {
                matches!(
                    effect,
                    UpgradeEffect::UnlockAbility { target_slug, ability_slug }
                        if *target_slug == archetype.slug && ability_slug == ability
                )
            })
        })
        .map(|upgrade| upgrade.upgrade_id)
}

/// Every mode a mode ability switches, in catalog order, labelled by the first archetype that
/// declares it.
fn intern_modes(units: &UnitCatalog) -> Vec<ModeLabels> {
    let mut modes: Vec<ModeLabels> = Vec::new();
    for archetype in units.archetypes() {
        for ability in &archetype.abilities {
            let Some(mode_name) = mode_of_ability(archetype, ability) else {
                continue;
            };
            if modes.iter().all(|mode| mode.mode_name != mode_name) {
                modes.push(ModeLabels {
                    mode_name: mode_name.to_owned(),
                    enter: ability.name.clone(),
                    leave: ability.leave_name.clone().unwrap_or_default(),
                    enter_says: String::new(),
                    leave_says: String::new(),
                });
            }
        }
    }
    modes
}

/// `archetype`'s mode commands, one per mode (its first ability for that mode), in `ModeId`
/// order.
fn mode_commands(
    archetype: &UnitArchetype,
    upgrades: &UpgradeCatalog,
    modes: &[ModeLabels],
) -> Vec<ModeCommand> {
    let mut commands: Vec<ModeCommand> = Vec::new();
    for (ability, ability_index) in archetype.abilities.iter().zip(0_u8..) {
        let Some(mode_name) = mode_of_ability(archetype, ability) else {
            continue;
        };
        let interned = modes
            .iter()
            .position(|mode| mode.mode_name == mode_name)
            .and_then(|index| u16::try_from(index).ok());
        let mode_index = archetype
            .modes
            .iter()
            .position(|mode| mode.mode_name == mode_name)
            .and_then(|index| u8::try_from(index).ok());
        let (Some(id), Some(mode_index)) = (interned, mode_index) else {
            continue;
        };
        if commands.iter().any(|command| command.mode == ModeId(id)) {
            continue;
        }
        let zoned = archetype
            .get_mode(mode_name)
            .is_some_and(|mode| mode.zone.is_some());
        commands.push(ModeCommand {
            mode: ModeId(id),
            ability_index,
            mode_index,
            unlock: unlock_of(archetype, &ability.name, upgrades),
            zone: zoned.then_some(ZoneKey {
                holder: archetype.unit_type_id,
                ability_index,
            }),
            enter_spend: AbilitySpend::of(ability),
            leave_spend: AbilitySpend {
                energy: if ability.transient {
                    0
                } else {
                    AbilitySpend::of(ability).energy
                },
                ..AbilitySpend::of(ability)
            },
        });
    }
    commands.sort_unstable_by_key(|command| command.mode);
    commands
}

/// Every targeted cast of the catalog, by shown name and target kind, in catalog order, labelled and
/// keyed by the first archetype that declares it. A faction's own name for an ability stands beside
/// the ability's other names: the order gives the card its keys, and a name must not move a key.
fn intern_casts(units: &UnitCatalog, words: &CardWords) -> Vec<CastLabels> {
    let mut casts: Vec<(&str, CastLabels)> = Vec::new();
    for archetype in units.archetypes() {
        for (ability, ability_index) in archetype.abilities.iter().zip(0_u8..) {
            let Some(target) = cast_of_ability(ability) else {
                continue;
            };
            let name = words.shown_name(units, archetype.faction, &ability.name);
            if casts
                .iter()
                .any(|(_, cast)| cast.name == name && cast.target == target)
            {
                continue;
            }
            let place = casts
                .iter()
                .rposition(|(authored, cast)| *authored == ability.name && cast.target == target)
                .map_or(casts.len(), |index| index + 1);
            let labels = CastLabels {
                name: name.to_owned(),
                says: words.of_ability(units, archetype, ability),
                key: CastKey {
                    holder: archetype.unit_type_id,
                    ability_index,
                },
                target,
                destroys_caster: destroys_caster(ability),
            };
            casts.insert(place, (&ability.name, labels));
        }
    }
    casts.into_iter().map(|(_, cast)| cast).collect()
}

/// `archetype`'s cast commands, one per cast (its first ability for that cast), in `CastId`
/// order. `casts` are those interned with `words`.
fn cast_commands(
    archetype: &UnitArchetype,
    units: &UnitCatalog,
    upgrades: &UpgradeCatalog,
    (casts, words): (&[CastLabels], &CardWords),
) -> Vec<CastCommand> {
    let mut commands: Vec<CastCommand> = Vec::new();
    for (ability, ability_index) in archetype.abilities.iter().zip(0_u8..) {
        let Some(target) = cast_of_ability(ability) else {
            continue;
        };
        let name = words.shown_name(units, archetype.faction, &ability.name);
        let Some(id) = casts
            .iter()
            .position(|cast| cast.name == name && cast.target == target)
            .and_then(|index| u16::try_from(index).ok())
        else {
            continue;
        };
        if commands.iter().any(|command| command.cast == CastId(id)) {
            continue;
        }
        // The price the simulation takes (`SimWorld::check_placed_site`): the structure's own.
        let laid = match &ability.effect {
            AbilityEffectSpec::PlaceStructure(spec) => units.get_by_slug(&spec.structure),
            _ => None,
        };
        commands.push(CastCommand {
            cast: CastId(id),
            ability_index,
            unlock: unlock_of(archetype, &ability.name, upgrades),
            spend: AbilitySpend::of(ability),
            minerals: laid.map_or(0, |structure| structure.mineral_cost),
            gas: laid.map_or(0, |structure| structure.gas_cost),
        });
    }
    commands.sort_unstable_by_key(|command| command.cast);
    commands
}

const fn is_structure(archetype: &UnitArchetype) -> bool {
    matches!(archetype.shape, ShapeKind::BuildingDome { .. })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::battle_pipeline::commands::mode_of_ability;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn shipped() -> (UnitCatalog, UpgradeCatalog) {
        let catalogs = sim_fixtures::shipped_catalogs();
        (catalogs.units, catalogs.upgrades)
    }

    #[test]
    fn a_summary_says_what_supplies_what_gathers_gas_and_what_is_trained() -> TestResult {
        let (units, upgrades) = shipped();
        let catalog = CommandCatalog::build(&units, &upgrades, |_| None);
        for archetype in units.archetypes() {
            let commands = catalog.archetype(archetype.unit_type_id).ok_or("built")?;
            let says = |words: &str| commands.summary.contains(words);
            assert_eq!(says("supply limit"), !archetype.supply_provided.is_zero());
            assert_eq!(says("gas node"), archetype.capabilities.is_gas_extractor);
            assert_eq!(
                says("to gather."),
                archetype.capabilities.harvester.is_some()
            );
            assert_eq!(says("\nTrains "), !commands.trains.is_empty());
        }
        Ok(())
    }

    #[test]
    fn every_mode_ability_gets_one_mode_with_labels_from_data() -> TestResult {
        let (units, upgrades) = shipped();
        let catalog = CommandCatalog::build(&units, &upgrades, |_| None);
        let mut seen = 0;
        for archetype in units.archetypes() {
            for ability in &archetype.abilities {
                let Some(mode_name) = mode_of_ability(archetype, ability) else {
                    continue;
                };
                seen += 1;
                let commands = catalog
                    .archetype(archetype.unit_type_id)
                    .ok_or("archetype")?;
                let command = commands
                    .modes
                    .iter()
                    .find(|command| {
                        catalog
                            .mode(command.mode)
                            .is_some_and(|m| m.mode_name == mode_name)
                    })
                    .ok_or("a mode command")?;
                let labels = catalog.mode(command.mode).ok_or("labels")?;
                assert_eq!(labels.enter, ability.name);
                assert_eq!(Some(&labels.leave), ability.leave_name.as_ref());
                assert_eq!(
                    archetype.modes[usize::from(command.mode_index)].mode_name,
                    mode_name
                );
            }
        }
        assert!(seen >= 2, "the shipped catalog has mode abilities");
        Ok(())
    }

    /// A scratch point cast rooted at an effect name; the catalog reads no spell table.
    fn scratch_cast(name: &str, target_kind: sim_types::AbilityTargetKind) -> AbilitySpec {
        AbilitySpec {
            name: name.to_owned(),
            target_kind,
            energy_cost: SimScalar::ZERO,
            cooldown_ticks: 0,
            cast_range: SimScalar::ONE,
            effect: AbilityEffectSpec::Effect("scratch".to_owned()),
            leave_name: None,
            cast_backswing_ticks: 0,
            single_caster: true,
            target_filter: None,
            origin: None,
            usage: sim_types::AbilityUsage::default(),
            stops_without_deceleration: false,
            casts_while_moving: false,
            facing_arc_deg: SimScalar::from_i32(360),
            transient: false,
            channel: None,
            prep_ticks: 0,
            range_slop: SimScalar::ZERO,
            uninterruptible: false,
            silences_weapons: false,
            finish_ticks: 0,
        }
    }

    #[test]
    fn targeted_effect_abilities_become_casts_shared_by_name_and_target() -> TestResult {
        use sim_types::AbilityTargetKind::{TargetEntity, TargetPosition};
        let (mut units, upgrades) = shipped();
        // The shipped casts, so the count below holds whatever spells the catalog ships.
        let shipped_casts = CommandCatalog::build(&units, &upgrades, |_| None)
            .cast_ids()
            .count();
        let kinds: Vec<UnitTypeId> = units
            .archetypes()
            .filter(|archetype| archetype.abilities.is_empty())
            .map(|archetype| archetype.unit_type_id)
            .collect();
        let (first, second) = (*kinds.first().ok_or("one")?, *kinds.get(1).ok_or("two")?);
        units
            .get_mut(first)?
            .abilities
            .push(scratch_cast("Scratch zone", TargetPosition));
        {
            let second = units.get_mut(second)?;
            second
                .abilities
                .push(scratch_cast("Scratch bolt", TargetEntity));
            second
                .abilities
                .push(scratch_cast("Scratch zone", TargetPosition));
            second
                .abilities
                .push(scratch_cast("Scratch zone", TargetEntity));
        }
        let catalog = CommandCatalog::build(&units, &upgrades, |_| None);
        let zone = catalog.archetype(first).ok_or("first")?.casts[0];
        let shared = catalog
            .archetype(second)
            .ok_or("second")?
            .casts
            .iter()
            .find(|command| command.cast == zone.cast)
            .ok_or("the second archetype shares the zone")?;
        assert_eq!(shared.ability_index, 1, "its own index");
        let labels = catalog.cast(zone.cast).ok_or("labels")?;
        assert_eq!(labels.name, "Scratch zone");
        assert_eq!(labels.target, CastTarget::Point);
        assert_eq!(
            labels.key.holder, first,
            "keyed by the first declaring archetype"
        );
        assert_eq!(
            catalog.archetype(second).ok_or("second")?.casts.len(),
            3,
            "a unit cast of the same name is a cast of its own"
        );
        assert_eq!(
            catalog.cast_ids().count(),
            shipped_casts + 3,
            "three scratch casts: the shared point zone, the bolt and the unit zone"
        );
        Ok(())
    }

    /// Energy is shown for what spends it: a costly ability, a healer paid in energy or a mode
    /// that drains it, and not for a free ability or for nothing at all.
    #[test]
    fn only_an_archetype_with_a_use_for_energy_spends_it() -> TestResult {
        use sim_types::AbilityTargetKind::TargetPosition;
        let (mut units, upgrades) = shipped();
        let pays_healing = |ability: &AbilitySpec| {
            ability
                .effect
                .healer()
                .is_some_and(|spec| matches!(spec.drain, HealDrain::CasterEnergy { .. }))
        };
        let idle = units
            .archetypes()
            .find(|a| {
                a.abilities.is_empty() && a.modes.is_empty() && a.max_energy > SimScalar::ZERO
            })
            .ok_or("an archetype that holds energy and can do nothing with it")?
            .unit_type_id;
        let healer = units
            .archetypes()
            .find_map(|a| a.abilities.iter().find(|ability| pays_healing(ability)))
            .ok_or("a healer paid in energy")?
            .clone();
        let drains = units
            .archetypes()
            .find_map(|a| {
                a.modes
                    .iter()
                    .find(|mode| mode.energy_cost_per_second > SimScalar::ZERO)
            })
            .ok_or("a mode that drains energy")?
            .clone();
        let spends = |units: &UnitCatalog| {
            CommandCatalog::build(units, &upgrades, |_| None)
                .archetype(idle)
                .is_some_and(|commands| commands.spends_energy)
        };
        assert!(!spends(&units), "no ability and no mode");

        let free = scratch_cast("Scratch zone", TargetPosition);
        units.get_mut(idle)?.abilities = vec![free.clone()];
        assert!(!spends(&units), "an ability that costs nothing");

        let mut costly = free;
        costly.energy_cost = SimScalar::ONE;
        units.get_mut(idle)?.abilities = vec![costly];
        assert!(spends(&units), "a spell");

        assert_eq!(healer.energy_cost, SimScalar::ZERO, "the drain alone");
        units.get_mut(idle)?.abilities = vec![healer];
        assert!(spends(&units), "a healer");

        let archetype = units.get_mut(idle)?;
        archetype.abilities.clear();
        archetype.modes = vec![drains];
        assert!(spends(&units), "a mode that drains");
        Ok(())
    }

    #[test]
    fn archetypes_sharing_a_mode_share_one_id() -> TestResult {
        let (mut units, upgrades) = shipped();
        let holder = units
            .archetypes()
            .find(|archetype| {
                archetype
                    .abilities
                    .iter()
                    .any(|ability| mode_of_ability(archetype, ability).is_some())
            })
            .ok_or("a mode unit")?
            .clone();
        let other = units
            .archetypes()
            .find(|archetype| archetype.modes.is_empty() && archetype.abilities.is_empty())
            .ok_or("a unit without modes")?
            .unit_type_id;
        {
            let other = units.get_mut(other)?;
            other.modes.clone_from(&holder.modes);
            other.abilities.clone_from(&holder.abilities);
        }
        let catalog = CommandCatalog::build(&units, &upgrades, |_| None);
        let first = catalog
            .archetype(holder.unit_type_id)
            .ok_or("holder")?
            .modes[0];
        let second = catalog.archetype(other).ok_or("other")?.modes[0];
        assert_eq!(first.mode, second.mode, "one ModeId for one mode name");
        assert_eq!(catalog.mode_ids().count(), {
            let mut names: Vec<&str> = units
                .archetypes()
                .flat_map(|a| {
                    a.abilities
                        .iter()
                        .filter_map(move |b| mode_of_ability(a, b))
                })
                .collect();
            names.sort_unstable();
            names.dedup();
            names.len()
        });
        Ok(())
    }

    /// Plan `2026-12-02-morphs-larva-warpin-power` WP3 (D-3): an archetype lists its morph
    /// targets in authored order, and no builder lists a morph-only row among what it raises,
    /// while it still lists the morphs' source.
    #[test]
    fn morph_targets_are_listed_and_morph_only_rows_are_never_raised() -> TestResult {
        let (units, upgrades) = shipped();
        let catalog = CommandCatalog::build(&units, &upgrades, |_| None);
        let mut sources = 0;
        for archetype in units.archetypes() {
            let commands = catalog
                .archetype(archetype.unit_type_id)
                .ok_or("archetype")?;
            let authored: Vec<UnitTypeId> = archetype
                .capabilities
                .morphs
                .iter()
                .filter_map(|spec| units.get_by_slug(&spec.into))
                .map(|target| target.unit_type_id)
                .collect();
            assert_eq!(commands.morphs, authored, "{}", archetype.slug);
            sources += usize::from(!authored.is_empty());
            for &raised in &commands.raises {
                assert!(
                    !units.get(raised)?.morph_only,
                    "{} raises a morph-only row",
                    archetype.slug
                );
            }
        }
        assert!(sources > 0, "the shipped catalog authors a morph");
        // A structure morph's source that is itself built (a unit morph's source is trained,
        // and the Lair analogue is itself a morph target; plan WP4).
        let source = units
            .archetypes()
            .find(|a| a.capabilities.morphs.iter().any(|spec| spec.queue) && !a.morph_only)
            .ok_or("a built structure morph source")?;
        assert!(
            units.archetypes().any(|builder| catalog
                .archetype(builder.unit_type_id)
                .is_some_and(|commands| commands.raises.contains(&source.unit_type_id))),
            "the source itself is still raised"
        );
        Ok(())
    }

    /// Plan `2026-12-02-morphs-larva-warpin-power` WP8: a larva lists its hatching products, a
    /// spawner lists its larva's as `larva_products`, a cocoon morph is not hatching, and a gate
    /// lists its warp products in authored order. Found by capability, never by slug.
    #[test]
    fn larva_products_hatching_morphs_and_warps_are_listed() -> TestResult {
        let (units, upgrades) = shipped();
        let catalog = CommandCatalog::build(&units, &upgrades, |_| None);
        let spawner = units
            .archetypes()
            .find(|a| a.capabilities.larva.is_some())
            .ok_or("a larva spawner")?;
        let larva_type = spawner.capabilities.larva.as_ref().ok_or("its spec")?.larva;
        let larva = catalog.archetype(larva_type).ok_or("the larva")?;
        assert!(!larva.hatching.is_empty(), "the larva hatches products");
        assert_eq!(larva.hatching, larva.morphs, "every larva morph hatches");
        assert_eq!(
            catalog
                .archetype(spawner.unit_type_id)
                .ok_or("the spawner")?
                .larva_products,
            larva.hatching
        );
        let cocoon_source = units
            .archetypes()
            .find(|a| {
                a.capabilities
                    .morphs
                    .iter()
                    .any(|spec| spec.via.is_some() && spec.hatch_range.is_none())
            })
            .ok_or("a unit morph through a cocoon")?;
        let commands = catalog
            .archetype(cocoon_source.unit_type_id)
            .ok_or("the cocoon source")?;
        assert!(!commands.morphs.is_empty() && commands.hatching.is_empty());
        let gate = units
            .archetypes()
            .find(|a| a.capabilities.warp_train.is_some())
            .ok_or("a gate with a warp ability")?;
        let authored: Vec<UnitTypeId> = gate
            .capabilities
            .warp_train
            .iter()
            .flat_map(|spec| spec.products.iter().map(|product| product.unit))
            .collect();
        assert_ne!(authored, Vec::<UnitTypeId>::new());
        assert_eq!(
            catalog.archetype(gate.unit_type_id).ok_or("gate")?.warps,
            authored
        );
        for archetype in units
            .archetypes()
            .filter(|a| a.capabilities.larva.is_none() && a.capabilities.warp_train.is_none())
        {
            let commands = catalog.archetype(archetype.unit_type_id).ok_or("row")?;
            assert!(commands.larva_products.is_empty() && commands.warps.is_empty());
        }
        Ok(())
    }
}
