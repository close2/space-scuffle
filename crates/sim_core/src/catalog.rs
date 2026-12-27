//! # Unit & Structure Archetype Catalog
//!
//! Strongly-typed, data-driven catalog defining static vitals, movement attributes,
//! costs, geometry, weapon envelopes, and mechanical capabilities for all units and
//! building domes in Space Scuffle.
//!
//! ## Architectural Charter & Invariants Maintained
//! 1. **Zero Hardcoded Creature / Building Identifiers:** Archetypes are loaded dynamically
//!    from declarative data (`assets/catalog/units.ron`). Adding or rebalancing units
//!    requires zero Rust code changes and zero recompilation.
//! 2. **Deterministic Fixed-Point Parity:** All combat ranges, speeds, and timings are stored
//!    as [`SimScalar`] and [`SimAngle`].
//! 3. **O(1) Indexed Lookups:** Archetypes are registered by [`UnitTypeId`] in a contiguous slab.
//! 4. **Capability-Driven Simulation:** Capabilities (overclock/stim, harvesting, resource dropoff)
//!    are modeled as explicit optional specs, enabling data-driven behaviors.
//! 5. **Factions and Classes Are Data:** Definitions name their faction, weapon class and armor
//!    class by slug; loading resolves each against the catalog's [`FactionCatalog`]
//!    (`assets/catalog/factions.ron`) and fails with a typed error naming the definition when a
//!    slug is unknown. The catalog keeps that [`FactionCatalog`] for presentation lookups.

use crate::error::{SimCoreError, SimResult};
use crate::upgrades::{UpgradeCatalog, ATTACK_DASH_ABILITY_SLUG, OVERCLOCK_ABILITY_SLUG};
use collision_classes::CollisionClassTable;
use holds::HoldTable;
use serde::{Deserialize, Serialize};
use sim_map::MAX_SIGHT_RADIUS_CELLS;
use sim_types::{
    default_projectile_lifetime_ticks, AbilitySpec, AllowedMovement, AngleBand, AnimState,
    ArchetypeCapabilities, ArmorClassId, AttackCommand, AttackDashSpec, AttackVisibility,
    Attribute, AttributeBonuses, AttributeFlags, AuthoredSupply, AutoRallySpec, AutocastSpec,
    BarrierSpec, BounceSpec, BounceStep, CliffTraversalSpec, CollisionClass, CreepGenerationSpec,
    DeathSpawnSpec, FactionId, FootprintShape, HangarDeath, HangarSpec, HarvesterSpec, ImpactSpawn,
    LandingSpec, MagazineLaunch, MergeSpec, MissileMover, MissilePhase, MissileValidation,
    ModeZoneSpec, MorphSpec, MoverType, OffCreepDamageSpec, OverclockSpec, PhaseEnd, PlacementFlag,
    PlacementFlags, ProjectileTargetLossBehavior, ResourceKind, ResourceKindSet, ShapeKind,
    SilhouetteClass, SimAngle, SimScalar, SimVec2, SpawnOrder, SplashArc, SplashCliff,
    SplashImpact, SplashLine, SplashLineAxis, SplashLineOrigin, SplashShape, StanceAbilities,
    StanceLocomotion, StanceOrders, StrafeSpec, StrikeIntervals, StrikeMagazineSpec,
    StructureStrike, Supply, ThrowSpec, TimedLifeSpec, TransportSpec, TurretIdle, UnitModeSpec,
    UnitTypeId, UpgradeEffect, WeaponKey, WeaponVisualKind,
};
pub use sim_types::{SplashSpec, SplashZone, WeaponSpec};
mod autocasts;
mod bounce_validation;
mod builders;
mod cleanroom_rules;
mod cliff_validation;
mod collision_classes;
mod creep_rules;
mod derivation;
mod detonation_validation;
mod effects;
mod factions;
mod foundation;
mod hangar_validation;
mod healer_validation;
mod holds;
mod larva;
mod match_rules;
mod merges;
mod mode_motion;
mod modes;
mod morphs;
mod movement_rules;
mod placement_rules;
mod power;
mod raised_body;
pub(crate) mod range_upgrades;
mod runtime;
mod salvage_validation;
mod section_retiming;
mod spells;
mod strike_validation;
mod targeting;
mod terrain_radii;
mod transport_validation;
mod validation;
mod warp;

pub use autocasts::AutocastRefusal;
pub use cleanroom_rules::{
    CleanroomRules, CleanroomRulesFile, MAX_ANCHORED_SLIDE_MILLI_PER_TICK, MAX_MOBILITY_PERMILLE,
    MAX_MOVING_OVERLAP_PERMILLE,
};
pub use cliff_validation::CliffTraversalRefusal;
pub use creep_rules::{CreepDecay, CreepMask, CreepRules, CreepSourceRule, MAX_CREEP_MASK_SIDE};
pub use derivation::FactionDerivationError;
pub use effects::{ArchetypeEffects, ModeEffects, WeaponEffects};
pub use factions::{ArmorClassDef, FactionCatalog, FactionDef, WeaponClassDef};
pub use foundation::{FoundationSpec, VitalStartFactor};
pub use match_rules::{MatchRules, StalemateRule};
pub use morphs::MorphIncrement;
pub use movement_rules::{
    MovementRules, STARCRAFT_ACQUIRE_LEASH_RADIUS, STARCRAFT_FOLLOW_ACQUIRE_RANGE,
    STARCRAFT_FOLLOW_RANGE_SLOP,
};
pub use placement_rules::{PlacementRules, ResourceHarvest, ResourceReach, MAX_REACH_SIDE};
pub use raised_body::{MuzzleLook, PillarLook, RaisedBody};
pub use runtime::{CatalogLoadError, CatalogTexts, RuntimeCatalogs};
pub use spells::{
    min_missile_speed, CatalogError, EffectFacts, EffectNode, FlatNode, MissileFlight,
    ResolvedFilter, ResolvedStatus, SpellCatalog, MAX_EFFECT_DEPTH, MAX_EFFECT_NODES,
    MAX_FLIGHT_TICKS, MAX_MISSILE_SPEED, MAX_PERSISTENT_COUNT, MAX_SEARCH_COUNT, MAX_SEARCH_RADIUS,
    MAX_SET_CHILDREN, MAX_TREE_NODES,
};
pub use targeting::{AcquireLevel, AcquireTieBreak, PrimaryWeapon};
pub use transport_validation::{HoldField, HoldMismatch, TransportRefusal, MAX_CARGO_SIZE};

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU32;
use std::path::Path;
use std::sync::{Arc, OnceLock};

/// The default of `selectable` and `order_targetable` (plan `2026-11-28-carrier-interceptors`
/// D-8): a unit is selectable and may be the target of a player's order unless authored
/// otherwise (`StarCraft` II's `Unselectable` and `Untargetable` flags are off by default).
const fn player_facing_default() -> bool {
    true
}

/// The default of `creep_speed_multiplier` (plan `2026-12-02-creep` D-7): creep changes nothing
/// for a unit whose 5.0.14 unit type sets no `SpeedMultiplierCreep`.
const fn creep_speed_default() -> SimScalar {
    SimScalar::ONE
}

/// Static archetype specification defining baseline vitals, movement, capabilities, and abilities.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent authored facts about one archetype, each read by a different mechanism"
)]
pub struct UnitArchetype {
    /// Unique archetype identifier.
    pub unit_type_id: UnitTypeId,
    /// Canonical internal slug name (e.g. "`starter_infantry`").
    pub slug: String,
    /// Canonical name (matches slug for backwards compatibility).
    pub name: String,
    /// Faction this archetype belongs to, resolved from its slug in `factions.ron`.
    pub faction: FactionId,
    /// Human-readable official display name (e.g. "Aegis Pulse Bot").
    pub display_name: String,
    /// Lore background description.
    pub lore_description: String,
    /// `StarCraft` II mechanical inspiration / analogue.
    pub sc2_inspiration: Option<String>,
    /// Whether this unit is featured in the Visual Lab hero showcase.
    pub showcase_hero: bool,
    /// Sorting order in the hero showcase lineup (if featured).
    pub showcase_order: Option<u8>,
    /// Overclock / stim combat buff parameters (if capable).
    pub overclock: Option<OverclockSpec>,
    /// Resource harvesting parameters (if capable).
    pub harvester: Option<HarvesterSpec>,
    /// Whether this structure serves as a resource dropoff node.
    pub is_resource_dropoff: bool,
    /// Bundle of optional mechanical capabilities.
    pub capabilities: ArchetypeCapabilities,
    /// Generative Veo 3.1 video prompts indexed by animation state name.
    pub veo_prompts: BTreeMap<String, String>,
    /// 3D base geometry (Sphere vs Hemisphere Dome).
    pub shape: ShapeKind,
    /// Rim silhouette collar classification.
    pub silhouette: SilhouetteClass,
    /// The plane and motion of the archetype's default stance (plan
    /// `2026-12-08-liberator-defender-viking-landing` D-7): its mover type, speeds,
    /// accelerations, turn rates, turn-before-move flag and terrain radius. A live unit's are
    /// read through `Entity::locomotion`, which a mode with a locomotion of its own replaces;
    /// only what concerns the archetype in the abstract reads [`Self::default_locomotion`].
    /// Flattened, so the fields keep their places in a serialized archetype.
    #[serde(flatten)]
    pub default_locomotion: StanceLocomotion,
    /// Armor classification and category bitflags. For every catalog that loads, `STRUCTURE`
    /// is set exactly on the archetypes loaded from `structures.ron`, which are exactly those
    /// whose [`Self::shape`] is [`ShapeKind::BuildingDome`] (validation, plan
    /// `2026-11-23-structure-attributes` D-3), so combat's attribute test and the effect filters'
    /// shape test agree.
    pub attributes: AttributeFlags,
    /// Maximum hull hit points.
    pub max_hp: SimScalar,
    /// Maximum plasma shield points.
    pub max_shields: SimScalar,
    /// Maximum energy points for abilities.
    pub max_energy: SimScalar,
    /// Energy points a new entity starts with (`StarCraft` II `EnergyStart`), at most
    /// [`Self::max_energy`].
    pub start_energy: SimScalar,
    /// Hull life armor value reducing non-shield damage.
    pub life_armor: SimScalar,
    /// Shield armor value reducing shield damage.
    pub shield_armor: SimScalar,
    /// Passive health regeneration per tick, active once [`Self::hp_regen_delay_ticks`] ticks
    /// have passed without taking damage.
    pub hp_regen_per_tick: SimScalar,
    /// Ticks (25 per Faster second) without taking damage before life starts regenerating,
    /// counted from the tick of the last damage (`Entity::ticks_since_last_damage`). 0 means
    /// life regenerates on every tick, as for `StarCraft` II's Zerg. `StarCraft` II stores this
    /// per unit as `LifeRegenDelay`; only the Reaper sets it.
    ///
    /// Catalog validation requires 0 when [`Self::hp_regen_per_tick`] is zero.
    pub hp_regen_delay_ticks: u16,
    /// Passive shield regeneration per tick, active once [`Self::shield_regen_delay_ticks`]
    /// ticks have passed without taking damage.
    pub shield_regen_per_tick: SimScalar,
    /// Ticks (25 per Faster second) without taking damage before shields start regenerating,
    /// counted from the tick of the last damage (`Entity::ticks_since_last_damage`).
    ///
    /// `Some` exactly when the archetype has shields (`max_shields > 0`); catalog validation
    /// enforces this for authored data. `None` means the archetype never regenerates shields.
    /// `StarCraft` II stores this per unit as `ShieldRegenDelay`.
    pub shield_regen_delay_ticks: Option<u16>,
    /// Passive energy regeneration per tick (25 per Faster second), applied only on completed
    /// entities and with no delay: neither a cast nor damage pauses it (no 5.0.14 layer sets
    /// `EnergyRegenDelay`). Validation requires 0 when [`Self::max_energy`] is zero.
    pub energy_regen_per_tick: SimScalar,
    /// Hard circle-circle collision radius in world units: the body's size against other bodies
    /// (separation, pushes, steering, placement occupancy), in weapon, scan, cast and interaction
    /// reach, and as the drawn bubble ([`Self::drawn_radius`]). `StarCraft` II `Radius`.
    ///
    /// For a structure, which is no body (B-131), this is only the edge its ranges measure to:
    /// the 5.0.14 engine radius, authored as `radius` in `structures.ron` (plan
    /// `2026-11-18-structure-radius`). Its dome is drawn at its footprint instead.
    pub collision_radius: SimScalar,
    /// The radius a unit's bubble is drawn and clicked at, world units, where its collision
    /// radius would be too small to see; `None` draws it at [`Self::collision_radius`]. Read
    /// through [`Self::drawn_radius`] only: no rule of the simulation depends on it.
    pub look_radius: Option<SimScalar>,
    /// Soft Boid repulsion boundary radius in world units.
    pub separation_radius: SimScalar,
    /// Integer priority mass used to resolve collision pushes (higher pushes lower).
    pub push_priority: u8,
    /// Line-of-sight sight reveal radius in world units.
    pub sight_radius: SimScalar,
    /// Auto-acquisition threat scanning radius in world units.
    pub scan_range: SimScalar,
    /// How attractive this archetype is as an automatic target, higher first, after threat
    /// (`StarCraft` II `CUnit` `AttackTargetPriority`).
    pub attack_target_priority: u8,
    /// Whether enemies always count this archetype as a threat, armed or not (`StarCraft` II
    /// `CUnit` flag `AlwaysThreatens`).
    pub always_a_threat: bool,
    /// When this archetype threatens the enemies its weapons could hit (`StarCraft` II `CUnit`
    /// `DefaultAcquireLevel`).
    pub acquire_level: AcquireLevel,
    /// Which weapon slot is primary when the archetype has distinct ground and air weapons.
    pub primary_weapon: PrimaryWeapon,
    /// How the archetype picks among equally ranked targets after losing its previous one.
    pub acquire_tie_break: AcquireTieBreak,
    /// Mineral resource cost.
    pub mineral_cost: u32,
    /// Vespene gas resource cost.
    pub gas_cost: u32,
    /// Supply food consumed, exact in half units (plan `2026-12-05-half-unit-supply` D-1).
    pub supply_cost: Supply,
    /// Supply capacity provided, exact in half units.
    pub supply_provided: Supply,
    /// Transport slots this unit fills aboard a carrier (`StarCraft` II 5.0.14 `CargoSize`; plan
    /// `2026-12-09-bunker-garrison` D-2, B-64), at most [`MAX_CARGO_SIZE`]. 0 means it is no
    /// cargo: every carrier refuses it with [`crate::economy::GameCommandError::NotCargo`]. Always 0 on a
    /// structure. Read only while the unit walks, so one value serves every stance: a form that
    /// flies, burrows or sieges cannot board whatever it authors.
    pub cargo_size: u32,
    /// Construction / training duration in ticks (at 25 Hz).
    pub build_time_ticks: u32,
    /// Primary ground-engagement weapon configuration.
    #[serde(default)]
    pub ground_weapon: Option<WeaponSpec>,
    /// Specialized anti-air weapon configuration, if equipped.
    #[serde(default)]
    pub air_weapon: Option<WeaponSpec>,
    /// Primary weapon configuration, if equipped (mirrors `ground_weapon` for backwards compatibility).
    #[serde(default)]
    pub weapon: Option<WeaponSpec>,
    /// Detection radius in world units, `None` for an archetype that detects nothing: the
    /// `Detect` of 5.0.14's `Detector11`-style behaviour, separate from `sight_radius` (plan
    /// `2026-11-23-vision-and-detection` D-2). Cast along the unit's line of sight; sight
    /// upgrades do not change it.
    pub detection_radius: Option<SimScalar>,
    /// Whether every unit of this type is cloaked for its whole life, in every stance, at no cost
    /// (5.0.14's unit flag `Cloaked`: the Dark Templar, `liberty` UnitData:3370, and the Observer,
    /// :3435; plan `2026-12-09-permanent-cloak-and-thor-modes` D-1). A cloaked unit is concealed
    /// from enemies without detection ([`crate::Entity::is_concealed`]); the cloak a unit has in
    /// a stance is [`crate::entity::stance_cloak`]'s. Always `false` for a structure. Catalog
    /// data, not hashed.
    #[serde(default)]
    pub permanently_cloaked: bool,
    /// Active tactical abilities and spells.
    #[serde(default)]
    pub abilities: Vec<AbilitySpec>,
    /// Prerequisite structure slugs that must exist and be completed before construction can start.
    #[serde(default)]
    pub requires_structures: Vec<String>,
    /// Unit slugs that can be trained/constructed at this dome.
    #[serde(default)]
    pub trains_units: Vec<String>,
    /// The structure's rally ability: its slots and waypoint cap (plan `2026-11-25-rallies`
    /// D-1). `None` on an archetype that trains units is the default ability, one slot of one
    /// waypoint used by every unit and taking every target; read only for such archetypes.
    #[serde(default)]
    pub rally: Option<sim_types::RallySpec>,
    /// Upgrade slugs that can be researched at this dome.
    #[serde(default)]
    pub researches_upgrades: Vec<String>,
    /// Armor class whose `ArmorLevel` upgrades raise this hull's life armor, resolved from its
    /// slug in `factions.ron`; `None` for a hull no upgrade raises.
    #[serde(default)]
    pub armor_class: Option<ArmorClassId>,
    /// Declarative transformation stances and operational modes (e.g. Siege Mode, Burrowed Mode).
    #[serde(default)]
    pub modes: Vec<UnitModeSpec>,
    /// Effects this archetype chooses for its weapons, modes, statuses, abilities and death
    /// (plan `2026-11-09-effect-visualization` §5.3). Presentation data for the client: the
    /// simulation never reads it and no entity copies it, so it is not hashed.
    #[serde(default)]
    pub effects: ArchetypeEffects,
    /// Presentation (plan `2026-11-28-raised-bubble-mist-pillar` D-1): drawn raised above the
    /// ground on a mist pillar; `None` for normal archetypes. Opaque presentation data for the
    /// client: never copied onto an `Entity`, never read by any simulation system, and never
    /// hashed.
    #[serde(default)]
    pub raised_body: Option<RaisedBody>,
    /// The placement flags this structure's site refuses beyond the rules every structure shares
    /// (5.0.14's placement footprint `Check` layer, plan `2026-11-19-footprint-flags` D-2). Empty
    /// for a mobile unit and for most structures.
    #[serde(default)]
    pub placement_excludes: PlacementFlags,
    /// The placement flags every cell of this structure's site must carry (5.0.14's placement
    /// footprint `Check` layer with a positive requirement: the Zerg `3x3Creep`, `2x2Creep` and
    /// `2x2Creep2` footprints require `Creep`; plan `2026-12-02-creep` D-6). Empty for a mobile
    /// unit and for every structure that requires nothing; never meets
    /// [`Self::placement_excludes`] and holds no flag but `Creep`.
    #[serde(default)]
    pub placement_requires: PlacementFlags,
    /// Factor on this unit's speed while it walks on creep (5.0.14 `SpeedMultiplierCreep`; plan
    /// `2026-12-02-creep` D-7): 1 (no change) unless authored, never below 1. Read for ground
    /// bodies only; a structure has 1.
    #[serde(default = "creep_speed_default")]
    pub creep_speed_multiplier: SimScalar,
    /// Whether only an ability lays this structure (5.0.14 `CAbilBuild` with `PeonMaintained 0`
    /// on a unit that is no worker: the Creep Tumor; plan `2026-12-02-creep` D-10). No worker
    /// raises it ([`Self::can_raise`]), and its foundation raises itself, one worked tick every
    /// tick, with no builder. `false` for every other archetype. Catalog data, not hashed.
    #[serde(default)]
    pub placed_by_ability: bool,
    /// Whether no player and no computer opponent is offered this structure, because what it is
    /// for does not exist yet: no worker raises it ([`Self::can_raise`]), though its row, its
    /// media and a scenario that places it stay valid. Loading checks that no archetype requires
    /// it. `false` for every other archetype. Catalog data, not hashed.
    #[serde(default)]
    pub not_offered: bool,
    /// What the structure's foundation does while it is built (plan `2026-12-09-nydus-network`
    /// D-8): the fraction of its vitals it starts with (plan `2026-12-10-faction-construction`
    /// D-8 reads it for life and shields, B-350), whether it may be cancelled, its armour bonus
    /// while incomplete and its completion alert. The defaults (0.1, cancelable, 0, none) for
    /// every unit and for a structure that authors none. Catalog data, not hashed.
    #[serde(default)]
    pub foundation: FoundationSpec,
    /// The default stance's orders when authored (plan `2026-11-24-attack-orders` D-1): the
    /// archetype's `default_stance_orders` in `units.ron`, for a unit whose 5.0.14 unit type
    /// breaks the derived rule of [`Self::stance_orders`] (the unburrowed Lurker carries
    /// `attack` without a weapon, `voidmulti` UnitData:974). `None` derives them. A structure
    /// row authors it the same way (`structures.ron`; the unarmed Nydus Network and Worm carry
    /// `stop`, plan `2026-12-09-nydus-network` Amendment 3, B-349). Catalog data, not hashed.
    #[serde(default)]
    pub default_stance_orders: Option<StanceOrders>,
    /// The collision class of the archetype's default stance when authored (`collision_class:
    /// Some("…")` in `units.ron`, resolved to its index at load; plan
    /// `2026-11-25-collision-classes` D-2): `StarCraft` II's `Collide` set of a unit that touches
    /// only its own kind, such as the Colossus (`Colossus`, `Structure`, `Flying`; `liberty`
    /// UnitData:4066–4068). `None` leaves the class to the movement layer. A mode's own
    /// [`UnitModeSpec::collision_class`] and a burrowed mode come first; the resolution is
    /// `crate::movement`'s. Always `None` for a structure. Catalog data, not hashed.
    #[serde(default)]
    pub collision_class: Option<CollisionClass>,
    /// Whether a player can select this unit (`StarCraft` II's `Unselectable` flag off; plan
    /// `2026-11-28-carrier-interceptors` D-8). Command admission drops an unselectable unit from
    /// a command; the client never selects one. Catalog data, not hashed.
    #[serde(default = "player_facing_default")]
    pub selectable: bool,
    /// Whether this unit can be the target of a player's order or targeted spell (`StarCraft`
    /// II's `Untargetable` flag off; D-8). Automatic targeting, splash and effect searches do not
    /// read it. Catalog data, not hashed.
    #[serde(default = "player_facing_default")]
    pub order_targetable: bool,
    /// Whether this archetype comes into being only by a morph (plan
    /// `2026-12-02-morphs-larva-warpin-power` D-3): no structure trains it and no builder raises
    /// it (`BuildRejection::MorphOnly`), though a scenario may place it. Loading checks that some
    /// archetype's [`sim_types::MorphSpec`] names it. Catalog data, not hashed.
    #[serde(default)]
    pub morph_only: bool,
    /// Whether this archetype comes into being only by a merge (plan
    /// `2026-12-15-hellbat-archon-battlecruiser` D-3, 5.0.14's Archon): no structure trains it
    /// and no builder raises it, though a scenario may place it. Loading checks that some
    /// archetype's [`sim_types::MergeSpec`] names it. Catalog data, not hashed.
    #[serde(default)]
    pub merge_only: bool,
}

impl UnitArchetype {
    /// The launch of this unit's launch weapon (plan `2026-11-28-carrier-interceptors` D-4):
    /// the first of its weapon, ground weapon and air weapon that carries a
    /// `magazine_launch`; `None` for a unit whose weapons strike.
    #[must_use]
    pub fn launch_weapon(&self) -> Option<MagazineLaunch> {
        [&self.weapon, &self.ground_weapon, &self.air_weapon]
            .into_iter()
            .flatten()
            .find_map(|weapon| weapon.magazine_launch)
    }

    /// The archetypes this unit brings into a battle by itself (plan `2026-11-28-broodlings`
    /// D-12): its hangar's member, the units its weapons' missiles create and the units it leaves
    /// when it dies (plan `2026-12-01-death-spawns-and-hangar-commands` D-8), in that order, each
    /// once. Empty for a unit that creates none. The client reads it to require their media with
    /// the unit's own.
    #[must_use]
    pub fn created_units(&self) -> Vec<UnitTypeId> {
        let mut created: Vec<UnitTypeId> = self
            .capabilities
            .hangar
            .map(|hangar| hangar.member)
            .into_iter()
            .collect();
        let spawns = [&self.weapon, &self.ground_weapon, &self.air_weapon]
            .into_iter()
            .flatten()
            .filter_map(|weapon| weapon.impact_spawn.map(|spawn| spawn.unit))
            .chain(self.capabilities.death_spawn.map(|spawn| spawn.unit));
        for unit in spawns {
            if !created.contains(&unit) {
                created.push(unit);
            }
        }
        created
    }

    /// Whether this unit can raise `structure`. The one rule admission and the card share.
    #[must_use]
    pub fn can_raise(&self, structure: &Self) -> bool {
        self.capabilities.can_construct()
            && self.faction == structure.faction
            && matches!(structure.shape, ShapeKind::BuildingDome { .. })
            && !structure.placed_by_ability
            && !structure.not_offered
    }

    /// The radius this archetype's bubble is drawn at, in world units (plan
    /// `2026-11-18-structure-radius` D-6): for a structure's dome, its footprint shape's smaller
    /// half-extent (plan `2026-11-18-contour-footprints`; half the footprint's smaller side for
    /// a full box), so the dome stands on the shape units meet (B-134) and not on its engine
    /// radius, which is a range edge and no drawing size; for a unit, its [`Self::look_radius`],
    /// else its collision radius.
    ///
    /// Presentation only: the render snapshot's radius, a projectile visual's ends, the death
    /// shatter and the client's muzzle read it; no rule does.
    #[must_use]
    pub fn drawn_radius(&self) -> SimScalar {
        match self.shape {
            ShapeKind::BuildingDome { shape, .. } => shape.inscribed_half_extent(),
            ShapeKind::UnitSphere => self.look_radius.unwrap_or(self.collision_radius),
        }
    }

    /// Whether it makes something over time: it trains units, researches upgrades or warps units
    /// in. What a production rate speeds up (`StatusSpec::production_rate_factor`).
    #[must_use]
    pub fn produces(&self) -> bool {
        !self.trains_units.is_empty()
            || !self.researches_upgrades.is_empty()
            || self.capabilities.warp_train.is_some()
    }

    /// Returns whether this archetype is immobile by default (e.g. Building Dome or zero max speed).
    #[must_use]
    #[inline]
    pub fn is_immobile_by_default(&self) -> bool {
        matches!(self.shape, ShapeKind::BuildingDome { .. })
            || self.default_locomotion.max_speed <= SimScalar::ZERO
    }

    /// The plain orders and the A command a unit of this archetype accepts in `stance`: the
    /// mode's authored [`UnitModeSpec::orders`], or, for the default stance (`None`), the
    /// authored [`Self::default_stance_orders`] when there is one, else the derived set: Stop
    /// when the archetype is mobile ([`Self::is_immobile_by_default`] is false) or armed
    /// ([`Self::stance_armed`]), Hold Position when it is mobile, and the A command Attack when
    /// armed, Scan Move when mobile and unarmed, and none otherwise. Pure and allocation-free;
    /// the one rule the simulation's admission (`SimWorld::issue_plain_order`), the client's
    /// command card and its admission share (plans `2026-11-23-anchored-commands` D-2,
    /// `2026-11-23-stance-checked-orders` D-2 and `2026-11-24-attack-orders` D-1).
    ///
    /// In `StarCraft` II 5.0.14 every shipped mobile unit has `stop` and `move` (whose `HoldPos`
    /// command Hold Position is), the armed structures carry `stop` (Photon Cannon, Missile
    /// Turret, Planetary Fortress, Spine and Spore Crawler, `liberty` UnitData:11083, :6064,
    /// :10696, :8652, :8784), and the unarmed ones carry neither (Command Center, Nexus,
    /// :10411, :4218; the Shield Battery's `stop` is removed in `balancemulti` UnitData:1463).
    /// The rule is derived, not authored, and exact for every shipped archetype (B-171). A
    /// unit whose capabilities take only morph orders (`morph_orders_only`, B-298) has none of
    /// the three.
    ///
    /// For the A command, every 5.0.14 unit with a weapon carries an attack ability, and every
    /// unarmed mobile unit puts the `move` ability's Scan Move in its Attack slot (`liberty`
    /// UnitData:5485-5486 for the Medivac); the unburrowed Lurker, with `attack` and no weapon
    /// (`voidmulti` UnitData:974), authors its default stance instead (B-174, B-186).
    #[must_use]
    #[inline]
    pub fn stance_orders(&self, stance: Option<&UnitModeSpec>) -> StanceOrders {
        if let Some(mode) = stance {
            return mode.orders;
        }
        if let Some(authored) = self.default_stance_orders {
            return authored;
        }
        if self.capabilities.morph_orders_only {
            // 5.0.14's larva carries no `stop`, `move` or `attack` command (B-298).
            return StanceOrders::NONE;
        }
        let mobile = !self.is_immobile_by_default();
        let armed = self.stance_armed(None);
        StanceOrders {
            stop: mobile || armed,
            hold_position: mobile,
            attack: if armed {
                AttackCommand::Attack
            } else if mobile {
                AttackCommand::ScanMove
            } else {
                AttackCommand::None
            },
        }
    }

    /// The weapon a unit of this archetype uses in `stance` (`None` is the default stance)
    /// against a target of locomotion `target_mover`: the mode's replacement ground weapon when
    /// it sets one, none when it removes it (plan `2026-12-08-zerg-burrow` D-1), otherwise the
    /// archetype's, with the mode's air override likewise, chosen by [`Self::weapon_in_stance`], the rule
    /// `Entity::apply_mode_transition` and acquisition apply to a live unit (plan
    /// `2026-11-24-attack-orders` D-2). Pure and allocation-free.
    #[must_use]
    pub fn stance_weapon_against<'a>(
        &'a self,
        stance: Option<&'a UnitModeSpec>,
        target_mover: MoverType,
    ) -> Option<&'a WeaponSpec> {
        let ground = stance
            .and_then(|mode| mode.ground_weapon_override.as_ref())
            .map(Option::as_ref);
        let air = stance
            .and_then(|mode| mode.air_weapon_override.as_ref())
            .map(Option::as_ref);
        self.weapon_in_stance(target_mover, StanceWeapons { ground, air })
    }

    /// Whether a unit of this archetype carries a weapon in `stance` (`None` is the default
    /// stance): the stance's ground weapon (the mode's `ground_weapon_override` when it sets
    /// one, `Some(None)` removing it, else the archetype's ground or single weapon), or the
    /// stance's air weapon (the mode's `air_weapon_override` likewise, else the archetype's), by
    /// the rule [`Self::weapon_in_stance`] applies to a live unit (plan
    /// `2026-11-23-stance-checked-orders` D-3; plan `2026-12-08-liberator-defender-viking-landing`
    /// D-2). A stance that removes both is disarmed (plan `2026-12-08-zerg-burrow` D-1).
    ///
    /// Pure and allocation-free; the one rule for the default stance's Stop
    /// ([`Self::stance_orders`]), the client's Attack entry and its admission of attacks.
    #[must_use]
    #[inline]
    pub fn stance_armed(&self, stance: Option<&UnitModeSpec>) -> bool {
        let ground = match stance.and_then(|mode| mode.ground_weapon_override.as_ref()) {
            Some(overridden) => overridden.is_some(),
            None => self.ground_weapon.is_some() || self.weapon.is_some(),
        };
        let air = match stance.and_then(|mode| mode.air_weapon_override.as_ref()) {
            Some(overridden) => overridden.is_some(),
            None => self.air_weapon.is_some(),
        };
        ground || air
    }

    /// Whether a unit of this archetype in `stance` (`None` is the default stance) may use its
    /// ability at `index` (plan `2026-12-08-zerg-burrow` D-2): always in the default stance and
    /// in a mode whose `abilities` is [`StanceAbilities::All`]; in a mode with
    /// [`StanceAbilities::Only`], the named abilities, the `ToggleMode` switch of that mode
    /// (which leaves it) and any ability whose `usage.in_mode` names it. An index the archetype
    /// lacks is never admitted. Pure and allocation-free; read by `Entity::ability_ready`, so by
    /// every cast admission (player casts, queued casts at the front, automatic casts).
    #[must_use]
    pub fn stance_admits_ability(&self, stance: Option<&UnitModeSpec>, index: usize) -> bool {
        let Some(ability) = self.abilities.get(index) else {
            return false;
        };
        let Some(mode) = stance else {
            return true;
        };
        let StanceAbilities::Only(names) = &mode.abilities else {
            return true;
        };
        let leaves_this_mode = matches!(
            &ability.effect,
            sim_types::AbilityEffectSpec::SwitchMode { mode_name } if *mode_name == mode.mode_name
        );
        leaves_this_mode
            || ability.usage.in_mode.as_deref() == Some(mode.mode_name.as_str())
            || names.contains(&ability.name)
    }

    /// Whether the mode named `active_mode` removes the ground weapon (`ground_weapon_override:
    /// Some(None)`, plan `2026-12-08-zerg-burrow` D-1); `false` in the default stance.
    #[must_use]
    #[inline]
    pub fn removes_ground_weapon(&self, active_mode: Option<&str>) -> bool {
        active_mode
            .and_then(|mode| self.get_mode(mode))
            .is_some_and(|mode| matches!(mode.ground_weapon_override, Some(None)))
    }

    /// The plane and motion of this archetype's default stance (plan
    /// `2026-12-08-liberator-defender-viking-landing` D-7). Read only for what concerns the
    /// archetype in the abstract (catalog validation, a unit being created, which is always in its
    /// default stance, catalog cards, test finders); a live unit's is `Entity::locomotion`.
    #[must_use]
    #[inline]
    pub const fn default_locomotion(&self) -> &StanceLocomotion {
        &self.default_locomotion
    }

    /// The plane and motion of this archetype in `stance` (`None` is the default stance): the
    /// mode's own locomotion when it authors one, else the default (plan
    /// `2026-12-08-liberator-defender-viking-landing` D-7).
    #[must_use]
    #[inline]
    pub fn locomotion_in<'a>(&'a self, stance: Option<&'a UnitModeSpec>) -> &'a StanceLocomotion {
        stance
            .and_then(|mode| mode.locomotion.as_ref())
            .unwrap_or(&self.default_locomotion)
    }

    /// Looks up a declarative mode specification by canonical mode name.
    #[must_use]
    pub fn get_mode(&self, name: &str) -> Option<&UnitModeSpec> {
        self.modes.iter().find(|m| m.mode_name == name)
    }

    /// Whether this archetype's primary weapon ([`Self::primary_weapon`]) can be used against a
    /// target of locomotion `target_mover` (criterion 3 of `StarCraft` II's automatic
    /// targeting). Always `true` for [`PrimaryWeapon::Either`], which never separates
    /// candidates. An air weapon reaches air units and cliff walkers; a ground weapon every
    /// mover but air units.
    #[must_use]
    pub fn primary_weapon_reaches(&self, target_mover: MoverType) -> bool {
        match self.primary_weapon {
            PrimaryWeapon::Either => true,
            PrimaryWeapon::Air => matches!(target_mover, MoverType::Air | MoverType::CliffWalker),
            PrimaryWeapon::Ground => target_mover != MoverType::Air,
        }
    }

    /// Whether this archetype detects cloaked and burrowed units: it has a detection radius.
    #[must_use]
    pub fn is_detector(&self) -> bool {
        self.detection_radius.is_some()
    }

    /// The air weapon override of this archetype's mode `active_mode` (`None` for the default
    /// stance or a mode without one): `Some(None)` removes the air weapon, `Some(Some(w))`
    /// replaces it (plan `2026-12-08-liberator-defender-viking-landing` D-2).
    #[must_use]
    pub fn air_override(&self, active_mode: Option<&str>) -> Option<Option<&WeaponSpec>> {
        let mode = self.get_mode(active_mode?)?;
        mode.air_weapon_override.as_ref().map(Option::as_ref)
    }

    /// The weapon this archetype authors in `slot` of its default stance: `weapon` for
    /// [`sim_types::WeaponSlot::Primary`], `ground_weapon` for `Ground`, `air_weapon` for `Air`
    /// (read by a detonation, plan `2026-12-12-sc2-mechanic-gaps` D-3).
    #[must_use]
    pub const fn weapon_in_slot(&self, slot: sim_types::WeaponSlot) -> Option<&WeaponSpec> {
        match slot {
            sim_types::WeaponSlot::Primary => self.weapon.as_ref(),
            sim_types::WeaponSlot::Ground => self.ground_weapon.as_ref(),
            sim_types::WeaponSlot::Air => self.air_weapon.as_ref(),
        }
    }

    /// The weapon against a target of locomotion `target_mover` for a unit whose stance has the
    /// weapons `stance` (its replacement ground weapon and its air override, plan
    /// `2026-12-08-liberator-defender-viking-landing` D-2): as [`Self::weapon_against`], with
    /// the air weapon replaced or removed when the stance overrides it.
    #[must_use]
    pub fn weapon_in_stance<'a>(
        &'a self,
        target_mover: MoverType,
        stance: StanceWeapons<'a>,
    ) -> Option<&'a WeaponSpec> {
        let ground = match stance.ground {
            Some(overridden) => overridden,
            None => self.ground_weapon.as_ref().or(self.weapon.as_ref()),
        };
        let air = match stance.air {
            Some(overridden) => overridden,
            None => self.air_weapon.as_ref(),
        };
        pick_weapon(target_mover, ground, air)
    }

    /// Selects the optimal weapon against a target with specified locomotion and optional siege stance weapon.
    ///
    /// Against [`MoverType::CliffWalker`] (e.g., Colossus), the target can be hit by both ground and air
    /// weapons. The unit selects whichever weapon yields higher DPS:
    /// `DPS = (base_damage * attacks_count * 1000) / period_ticks`. Ties are broken in favor of ground weapon.
    #[must_use]
    pub fn weapon_against<'a>(
        &'a self,
        target_mover: MoverType,
        is_sieged: Option<&'a WeaponSpec>,
    ) -> Option<&'a WeaponSpec> {
        let ground = if let Some(siege) = is_sieged {
            Some(siege)
        } else {
            self.ground_weapon.as_ref().or(self.weapon.as_ref())
        };
        pick_weapon(target_mover, ground, self.air_weapon.as_ref())
    }

    /// Selects weapon for target locomotion and attribute flags.
    #[must_use]
    pub fn weapon_for_target(
        &self,
        target_mover: MoverType,
        _target_attributes: AttributeFlags,
    ) -> Option<&WeaponSpec> {
        self.weapon_against(target_mover, None)
    }
    /// Lore background description.
    #[must_use]
    pub fn lore(&self) -> &str {
        &self.lore_description
    }

    /// `StarCraft` II mechanical inspiration / analogue.
    #[must_use]
    pub fn sc2_analogue(&self) -> Option<&str> {
        self.sc2_inspiration.as_deref()
    }

    /// Resolves the Veo 3.1 action generation prompt for a specific animation state.
    #[must_use]
    pub fn veo_prompt(&self, state: AnimState) -> Option<&str> {
        let key = format!("{state:?}");
        self.veo_prompts.get(&key).map(String::as_str)
    }
}

// PERFORMANCE RATIONALE:
// Why: Static archetype definitions prevent repetitive heap allocation and parsing during ticks.
// What: Archetypes are stored in a contiguous, flat `Vec<Option<UnitArchetype>>` indexed by `UnitTypeId` in O(1) time.
// Trade-off: Deserialized once at engine startup into immutable lookup tables.

/// Registry containing all known unit and structure archetypes indexed by [`UnitTypeId`].
#[derive(Debug, Clone)]
pub struct UnitCatalog {
    archetypes: Vec<Option<UnitArchetype>>,
    slug_index: OnceLock<Vec<(String, usize)>>,
    factions: FactionCatalog,
    movement_rules: MovementRules,
    placement_rules: PlacementRules,
    creep_rules: CreepRules,
    match_rules: MatchRules,
    spells: Arc<SpellCatalog>,
    /// `units.ron`'s `attack_snapshot_cap_ticks`; see [`Self::attack_snapshot_cap`].
    attack_snapshot_cap: Option<NonZeroU32>,
    /// The authored collision class names, sorted; see [`Self::collision_classes`].
    collision_classes: Vec<String>,
    /// The power network names the structures author, in order of first appearance; see
    /// [`Self::power_networks`] (plan `2026-12-02-morphs-larva-warpin-power` D-12).
    power_networks: Vec<String>,
    /// The shared-hold slugs the structures name, sorted; see [`Self::holds`] (plan
    /// `2026-12-09-nydus-network` D-1).
    holds: HoldTable,
}

impl UnitCatalog {
    /// Deserializes a catalog from a raw RON string, resolving faction and class slugs against
    /// `factions`, which the catalog keeps (see [`Self::factions`]).
    ///
    /// # Errors
    /// Returns [`SimCoreError`] for malformed RON, duplicate identities, blank slugs,
    /// numeric values that cannot be safely converted to simulation types, or a faction or
    /// class slug `factions` does not define ([`SimCoreError::UnknownFaction`],
    /// [`SimCoreError::UnknownWeaponClass`], [`SimCoreError::UnknownArmorClass`]), or an
    /// `attack_snapshot_cap_ticks` of 0 ([`SimCoreError::CatalogInvalidValue`]).
    pub fn from_ron_str(factions: &FactionCatalog, ron_data: &str) -> SimResult<Self> {
        Self::from_units_file(factions, parse_units_file(ron_data)?)
    }

    /// Resolves the parsed rows of a `units.ron` against `factions`, as [`Self::from_ron_str`]
    /// does after parsing. The faction derivation (`catalog/derivation.rs`) appends its derived
    /// rows to `catalog_file` before this resolution, so they pass every check an authored row
    /// passes.
    ///
    /// # Errors
    /// Every error of [`Self::from_ron_str`] except the parse error.
    fn from_units_file(factions: &FactionCatalog, catalog_file: CatalogFile) -> SimResult<Self> {
        let attack_snapshot_cap = attack_snapshot_cap(catalog_file.attack_snapshot_cap_ticks)?;
        let classes = CollisionClassTable::from_units(&catalog_file.units)?;
        // A hangar names its member by slug (plan `2026-11-28-carrier-interceptors` D-2); every
        // unit of the file is known before any is converted.
        let unit_ids: BTreeMap<String, UnitTypeId> = catalog_file
            .units
            .iter()
            .map(|def| (def.slug.clone(), UnitTypeId(def.unit_type_id)))
            .collect();

        let mut catalog = Self {
            archetypes: vec![None; 128],
            slug_index: OnceLock::new(),
            factions: factions.clone(),
            movement_rules: MovementRules::STANDARD,
            placement_rules: PlacementRules::NONE,
            creep_rules: CreepRules::NONE,
            match_rules: MatchRules::NONE,
            spells: Arc::new(SpellCatalog::default()),
            attack_snapshot_cap,
            collision_classes: Vec::new(),
            power_networks: Vec::new(),
            holds: HoldTable::default(),
        };
        catalog.register_authored_batch(catalog_file.units.into_iter().map(|def| {
            def.validate()?;
            let archetype = def.into_archetype(factions, &classes, &unit_ids)?;
            archetype.validate_raised_body()?;
            Ok(archetype)
        }))?;
        catalog.collision_classes = classes.into_names();
        catalog.slug_index();
        Ok(catalog)
    }

    /// The names of the collision classes `units.ron` authors, sorted (plan
    /// `2026-11-25-collision-classes` D-1): the name at position `i` is class
    /// `CollisionClass(CollisionClass::BUILT_IN + i)`. Empty when no unit authors one.
    #[must_use]
    pub fn collision_classes(&self) -> &[String] {
        &self.collision_classes
    }

    /// The class of the authored collision class `name` (plan `2026-11-25-collision-classes`
    /// D-1), `None` when no unit of this catalog authors it. A binary search of the sorted names.
    #[must_use]
    pub fn collision_class_named(&self, name: &str) -> Option<CollisionClass> {
        let position = self
            .collision_classes
            .binary_search_by(|held| held.as_str().cmp(name))
            .ok()?;
        CollisionClass::BUILT_IN
            .checked_add(u8::try_from(position).ok()?)
            .map(CollisionClass)
    }

    /// The number of collision classes a body of this catalog can have: the three built-in
    /// classes (ground, air, burrowed) and one per authored name. Every class a loaded archetype
    /// or mode resolves to has an index below it.
    #[must_use]
    pub fn collision_class_count(&self) -> usize {
        usize::from(CollisionClass::BUILT_IN) + self.collision_classes.len()
    }

    /// Adds the authored class `name` to the table as loading would (sorted by name) and returns
    /// its class, for unit tests that author a class on an archetype they edit. Classes already
    /// resolved on archetypes keep their indices only while `name` sorts after every held name.
    #[cfg(test)]
    pub(crate) fn author_collision_class_for_test(&mut self, name: &str) -> CollisionClass {
        let position = match self
            .collision_classes
            .binary_search_by(|held| held.as_str().cmp(name))
        {
            Ok(position) | Err(position) => position,
        };
        if self.collision_classes.get(position).map(String::as_str) != Some(name) {
            self.collision_classes.insert(position, name.to_owned());
        }
        CollisionClass(CollisionClass::BUILT_IN + u8::try_from(position).unwrap_or(u8::MAX))
    }

    /// The slugs of the shared holds the structures name, sorted (plan `2026-12-09-nydus-network`
    /// D-1): the slug at position `i` is `HoldId(i)`. Empty when no structure names one.
    #[must_use]
    pub fn holds(&self) -> &[String] {
        self.holds.names()
    }

    /// Gives every held archetype's transport hold its id after a table merge: `remap[old]` is
    /// the new id of the hold that had id `old`.
    fn remap_holds(&mut self, remap: &[sim_types::HoldId]) {
        let specs = self
            .archetypes
            .iter_mut()
            .flatten()
            .filter_map(|archetype| archetype.capabilities.transport.as_mut());
        for spec in specs {
            if let Some(hold) = spec.hold.as_mut() {
                if let Some(&new) = remap.get(usize::from(hold.0)) {
                    *hold = new;
                }
            }
        }
    }

    /// The faction, weapon-class and armor-class identities this catalog was resolved against.
    #[must_use]
    pub fn factions(&self) -> &FactionCatalog {
        &self.factions
    }

    /// The longest an attack snapshot lasts, in ticks after the strike that made or last
    /// refreshed it: `units.ron`'s `attack_snapshot_cap_ticks` (plan `2026-11-24-attacker-snapshot`
    /// Amendment 1, owner answer Q0112 2(c)). `None` when the file authors none: an image then
    /// lasts until its player sees its spot or its attacker, as in `StarCraft` II 5.0.14.
    /// Presentation only: the vision phase's prune reads it, no tick decision does.
    #[must_use]
    pub const fn attack_snapshot_cap(&self) -> Option<NonZeroU32> {
        self.attack_snapshot_cap
    }

    /// Replaces the attack snapshot cap this catalog carries into the world; `None` lets an
    /// image last until it is seen. For tools and tests that hold an image longer than the
    /// authored cap; [`RuntimeCatalogs::load_from_directory`] always reads it from `units.ron`.
    pub fn set_attack_snapshot_cap(&mut self, cap: Option<NonZeroU32>) {
        self.attack_snapshot_cap = cap;
    }

    /// The movement rules of `movement_rules.ron`. [`MovementRules::STANDARD`] until [`Self::set_movement_rules`] replaces them;
    /// [`RuntimeCatalogs::load_from_directory`] always loads them from the file.
    #[must_use]
    pub const fn movement_rules(&self) -> MovementRules {
        self.movement_rules
    }

    /// Replaces the movement rules this catalog carries into the world.
    pub fn set_movement_rules(&mut self, rules: MovementRules) {
        self.movement_rules = rules;
    }

    /// The placement rules of `placement_rules.ron`: the reach of each resource kind (plan
    /// `2026-11-19-footprint-flags` D-2). [`PlacementRules::NONE`] until
    /// [`Self::set_placement_rules`] replaces them; [`RuntimeCatalogs::load_from_directory`]
    /// always loads them from the file.
    #[must_use]
    pub const fn placement_rules(&self) -> &PlacementRules {
        &self.placement_rules
    }

    /// Replaces the placement rules this catalog carries into the world.
    pub fn set_placement_rules(&mut self, rules: PlacementRules) {
        self.placement_rules = rules;
    }

    /// The match rules of `match_rules.ron`: when a match without progress is a draw.
    /// [`MatchRules::NONE`] until [`Self::set_match_rules`] replaces them;
    /// [`RuntimeCatalogs::load_from_directory`] always loads them from the file.
    #[must_use]
    pub const fn match_rules(&self) -> MatchRules {
        self.match_rules
    }

    /// Replaces the match rules this catalog carries into the world.
    pub fn set_match_rules(&mut self, rules: MatchRules) {
        self.match_rules = rules;
    }

    /// The creep rules of `creep_rules.ron`: every creep source's masks and timing and the
    /// decay rule (plan `2026-12-02-creep` D-2). [`CreepRules::NONE`] until
    /// [`Self::set_creep_rules`] replaces them; [`RuntimeCatalogs::load_from_directory`] always
    /// loads them from the file.
    #[must_use]
    pub const fn creep_rules(&self) -> &CreepRules {
        &self.creep_rules
    }

    /// Replaces the creep rules after checking every archetype that names them: each
    /// `creep_source` and each `creep_generation` source must name a rule of `rules`, and each
    /// structure a generation switch requires must be a structure of this catalog.
    ///
    /// # Errors
    /// [`SimCoreError::CatalogInvalidValue`] naming the first archetype and field at fault, in
    /// archetype order; the catalog is unchanged.
    pub fn set_creep_rules(&mut self, rules: CreepRules) -> SimResult<()> {
        for archetype in self.archetypes() {
            let capabilities = &archetype.capabilities;
            if let Some(name) = &capabilities.creep_source {
                if rules.source_id(name).is_none() {
                    return Err(SimCoreError::CatalogInvalidValue {
                        definition: archetype.slug.clone(),
                        field: "creep_source".to_owned(),
                        reason: "must name a source of creep_rules.ron",
                    });
                }
            }
            if let Some(generation) = &capabilities.creep_generation {
                self.check_creep_generation(&archetype.slug, generation, &rules)?;
            }
        }
        self.creep_rules = rules;
        Ok(())
    }

    /// Checks one unit's generation switch against `rules` and this catalog's structures.
    fn check_creep_generation(
        &self,
        slug: &str,
        generation: &CreepGenerationSpec,
        rules: &CreepRules,
    ) -> SimResult<()> {
        let invalid = |field: &str, reason| SimCoreError::CatalogInvalidValue {
            definition: slug.to_owned(),
            field: field.to_owned(),
            reason,
        };
        if rules.source_id(&generation.source).is_none() {
            return Err(invalid(
                "capabilities.creep_generation.source",
                "must name a source of creep_rules.ron",
            ));
        }
        for (index, required) in generation.requires_any_structure.iter().enumerate() {
            let structure = self
                .get_by_slug(required)
                .filter(|arch| matches!(arch.shape, ShapeKind::BuildingDome { .. }));
            if structure.is_none() {
                return Err(invalid(
                    "capabilities.creep_generation.requires_any_structure",
                    "must name structures of structures.ron",
                ));
            }
            if generation.requires_any_structure[..index].contains(required) {
                return Err(invalid(
                    "capabilities.creep_generation.requires_any_structure",
                    "must not name a structure twice",
                ));
            }
        }
        Ok(())
    }

    /// The statuses and effect trees of `statuses.ron` and `ability_effects.ron` (plan
    /// `2026-11-10-spellcaster-mechanics` D-3, D-18). Empty until [`Self::set_spell_catalog`]
    /// replaces it; [`RuntimeCatalogs::load_from_directory`] always loads it from the files.
    #[must_use]
    pub fn spells(&self) -> &SpellCatalog {
        &self.spells
    }

    /// A shared handle on [`Self::spells`], for readers that also mutate the world. Cloning it
    /// counts a reference and allocates nothing.
    #[must_use]
    pub fn spells_handle(&self) -> Arc<SpellCatalog> {
        Arc::clone(&self.spells)
    }

    /// Replaces the spell catalog after checking every ability that names it: an
    /// [`sim_types::AbilityEffectSpec::Effect`] ability must target a point or a unit and name
    /// a known root that reaches its nodes with the target kind they need, and places an
    /// origin if its tree displaces; every ability target filter names known statuses.
    ///
    /// # Errors
    /// [`SimCoreError::SpellCatalog`] with the first violated rule; the catalog is unchanged.
    pub fn set_spell_catalog(&mut self, spells: SpellCatalog) -> SimResult<()> {
        for archetype in self.archetypes() {
            for ability in &archetype.abilities {
                spells::check_ability(&spells, &archetype.slug, ability)?;
            }
            spells::check_archetype(&spells, archetype)?;
        }
        self.spells = Arc::new(spells);
        Ok(())
    }

    /// Loads additional structures from a raw RON string and registers them into the catalog.
    ///
    /// # Errors
    /// Returns [`SimCoreError`] for malformed or invalid definitions. The catalog
    /// remains unchanged if any addition fails validation or conflicts with an identity.
    pub fn load_structures_from_ron_str(&mut self, structures_ron: &str) -> SimResult<()> {
        self.load_structures_file(parse_structures_file(structures_ron)?)
    }

    /// Registers the parsed rows of a `structures.ron`, as
    /// [`Self::load_structures_from_ron_str`] does after parsing; derived rows are appended to
    /// `catalog_file` before it (see [`Self::from_units_file`]).
    ///
    /// # Errors
    /// Every error of [`Self::load_structures_from_ron_str`] except the parse error; the catalog
    /// is then unchanged.
    fn load_structures_file(&mut self, catalog_file: StructureCatalogFile) -> SimResult<()> {
        // Stage the complete addition so a later malformed definition cannot leave
        // callers with an unexpectedly partially modified catalog.
        let mut staged = self.clone();
        let factions = &self.factions;
        // A death spawn names its unit by slug (plan `2026-12-01-death-spawns-and-hangar-commands`
        // D-1); the units are loaded before the structures.
        let unit_ids: BTreeMap<String, UnitTypeId> = self
            .archetypes()
            .map(|archetype| (archetype.slug.clone(), archetype.unit_type_id))
            .collect();
        // A power field names its network by string (plan `2026-12-02-morphs-larva-warpin-power`
        // D-12); the batch's new names join the table before any row is converted.
        let mut networks = std::mem::take(&mut staged.power_networks);
        for def in &catalog_file.structures {
            power::extend_networks(&mut networks, &def.slug, def.power_network_names())?;
        }
        // A transport names its shared hold by slug (plan `2026-12-09-nydus-network` D-1); the
        // batch's slugs join the sorted table before any row is converted, and rows already held
        // take their holds' new ids.
        let mut holds = std::mem::take(&mut staged.holds);
        let remap = holds.extend(catalog_file.structures.iter().filter_map(|def| {
            let hold = def.transport.as_ref()?.hold.as_deref()?;
            Some((def.slug.as_str(), hold))
        }))?;
        staged.remap_holds(&remap);
        staged.register_authored_batch(catalog_file.structures.into_iter().map(|def| {
            def.validate()?;
            def.into_archetype(factions, &unit_ids, &networks, &holds)
        }))?;
        staged.power_networks = networks;
        staged.holds = holds;
        staged.slug_index();
        *self = staged;
        Ok(())
    }

    /// Deserializes and consolidates both units and structures RON strings into a unified catalog,
    /// resolving faction and class slugs against `factions`.
    ///
    /// # Errors
    /// Returns [`SimCoreError`] if either file is malformed, contains unsafe values, names an
    /// unknown faction or class, or reuses an ID or ASCII-insensitive slug within the combined
    /// catalog.
    pub fn from_ron_str_bundle(
        factions: &FactionCatalog,
        units_ron: &str,
        structures_ron: &str,
    ) -> SimResult<Self> {
        let mut catalog = Self::from_ron_str(factions, units_ron)?;
        catalog.load_structures_from_ron_str(structures_ron)?;
        catalog.validate_production_references()?;
        Ok(catalog)
    }

    /// Deserializes the units file at `path`, resolving slugs against `factions`.
    ///
    /// # Errors
    /// Returns [`SimCoreError::IoError`] if the file cannot be read, or any error of
    /// [`Self::from_ron_str`].
    pub fn load_from_file(factions: &FactionCatalog, path: impl AsRef<Path>) -> SimResult<Self> {
        let content = std::fs::read_to_string(path.as_ref())
            .map_err(|e| SimCoreError::IoError(e.to_string()))?;
        Self::from_ron_str(factions, &content)
    }

    /// Alias for [`Self::load_from_file`].
    ///
    /// # Errors
    /// Returns [`SimCoreError::IoError`] if the file cannot be read, or any error of
    /// [`Self::from_ron_str`].
    pub fn from_file(factions: &FactionCatalog, path: impl AsRef<Path>) -> SimResult<Self> {
        Self::load_from_file(factions, path)
    }

    /// Registers or replaces an archetype at its numeric ID for programmatic editing.
    ///
    /// Unlike authored file loading, this compatibility API permits duplicate slugs;
    /// slug lookup then chooses the lowest storage ID, matching historical behavior.
    /// Every weapon of the archetype is given the key it is authored under (plan
    /// `2026-12-10-weapon-and-ability-range-upgrades` D-2).
    pub fn register(&mut self, mut archetype: UnitArchetype) {
        range_upgrades::assign_weapon_keys(&mut archetype);
        self.slug_index.take();
        let idx = archetype.unit_type_id.0 as usize;
        if idx >= self.archetypes.len() {
            self.archetypes.resize(idx + 1, None);
        }
        self.archetypes[idx] = Some(archetype);
    }

    fn register_authored_batch(
        &mut self,
        definitions: impl IntoIterator<Item = SimResult<UnitArchetype>>,
    ) -> SimResult<()> {
        let mut ids: BTreeSet<_> = self
            .archetypes
            .iter()
            .enumerate()
            .filter_map(|(slot, entry)| entry.as_ref().map(|_| slot))
            .collect();
        let mut slugs: BTreeSet<_> = self
            .archetypes()
            .map(|entry| entry.slug.to_ascii_lowercase())
            .collect();
        for definition in definitions {
            let mut archetype = definition?;
            range_upgrades::assign_weapon_keys(&mut archetype);
            validation::transient_abilities(&archetype)?;
            modes::validate_stances(&archetype)?;
            range_upgrades::validate_weapon_keys(&archetype)?;
            if !ids.insert(usize::from(archetype.unit_type_id.0)) {
                return Err(SimCoreError::CatalogDuplicateId {
                    kind: "unit or structure",
                    id: u32::from(archetype.unit_type_id.0),
                });
            }
            if !slugs.insert(archetype.slug.to_ascii_lowercase()) {
                return Err(SimCoreError::CatalogDuplicateSlug {
                    kind: "unit or structure",
                    slug: archetype.slug,
                });
            }
            self.register(archetype);
        }
        Ok(())
    }

    /// Looks up an archetype by [`UnitTypeId`].
    ///
    /// # Errors
    /// Returns [`SimCoreError::ArchetypeNotFound`] if the archetype is not registered.
    pub fn get(&self, id: UnitTypeId) -> SimResult<&UnitArchetype> {
        let idx = id.0 as usize;
        self.archetypes
            .get(idx)
            .and_then(|opt| opt.as_ref())
            .ok_or(SimCoreError::ArchetypeNotFound(id.0))
    }

    /// Looks up a mutable reference to an archetype by [`UnitTypeId`].
    ///
    /// Invalidates the derived slug index before returning, so edits to identity
    /// fields cannot leave a stale lookup. The next slug query rebuilds the index.
    ///
    /// # Errors
    /// Returns [`SimCoreError::ArchetypeNotFound`] if the archetype is not registered.
    pub fn get_mut(&mut self, id: UnitTypeId) -> SimResult<&mut UnitArchetype> {
        self.slug_index.take();
        let idx = id.0 as usize;
        self.archetypes
            .get_mut(idx)
            .and_then(|opt| opt.as_mut())
            .ok_or(SimCoreError::ArchetypeNotFound(id.0))
    }

    /// Looks up an archetype by ASCII-insensitive slug with an allocation-free query.
    ///
    /// The first query following a programmatic edit rebuilds the derived index;
    /// loaded catalogs have the index prepared before being returned to the caller.
    #[must_use]
    pub fn get_by_slug(&self, slug: &str) -> Option<&UnitArchetype> {
        let index = self.slug_index();
        let offset = index.partition_point(|(candidate, _)| compare_slugs(candidate, slug).is_lt());
        let (candidate, slot) = index.get(offset)?;
        if !candidate.eq_ignore_ascii_case(slug) {
            return None;
        }
        self.archetypes.get(*slot).and_then(Option::as_ref)
    }

    fn slug_index(&self) -> &[(String, usize)] {
        // PERFORMANCE RATIONALE:
        // Why: Slug resolution occurs in combat upgrade and scenario queries.
        // What: Rebuild a sorted index once after edits, then binary-search folded
        // ASCII bytes without allocating a normalized query string.
        // Trade-off: O(N log N) rebuild and owned slug copies in exchange for O(log N)
        // steady-state lookup. OnceLock keeps this per-catalog cache Send + Sync.
        self.slug_index.get_or_init(|| {
            let mut index: Vec<_> = self
                .archetypes
                .iter()
                .enumerate()
                .filter_map(|(slot, archetype)| archetype.as_ref().map(|a| (a.slug.clone(), slot)))
                .collect();
            index.sort_by(|(left, left_slot), (right, right_slot)| {
                compare_slugs(left, right).then_with(|| left_slot.cmp(right_slot))
            });
            index
        })
    }

    /// Resolves a [`UnitTypeId`] by canonical slug.
    #[must_use]
    pub fn id_by_slug(&self, slug: &str) -> Option<UnitTypeId> {
        self.get_by_slug(slug).map(|arch| arch.unit_type_id)
    }

    /// Looks up an archetype by internal slug name or official display name.
    #[must_use]
    pub fn get_by_name(&self, name: &str) -> Option<&UnitArchetype> {
        self.archetypes.iter().flatten().find(|arch| {
            arch.slug.eq_ignore_ascii_case(name)
                || arch.name.eq_ignore_ascii_case(name)
                || arch.display_name.eq_ignore_ascii_case(name)
        })
    }

    /// Validates production/prerequisite references after all unit and structure files are loaded.
    /// Partial legacy parsers deliberately do not impose this complete-bundle boundary.
    ///
    /// # Errors
    /// Returns a typed authored field error for blank, duplicate, dangling or nonstructure prerequisites.
    pub fn validate_production_references(&self) -> SimResult<()> {
        for archetype in self.archetypes() {
            for (field, references) in [
                ("trains_units", &archetype.trains_units),
                ("requires_structures", &archetype.requires_structures),
            ] {
                let mut seen = BTreeSet::new();
                for reference in references {
                    let fail = |reason| SimCoreError::CatalogInvalidValue {
                        definition: archetype.slug.clone(),
                        field: field.to_owned(),
                        reason,
                    };
                    if reference.trim().is_empty() {
                        return Err(fail("reference must not be blank"));
                    }
                    let target = self.get_by_slug(reference).ok_or_else(|| {
                        fail("reference does not resolve in the complete catalog")
                    })?;
                    if !seen.insert(target.unit_type_id) {
                        return Err(fail("duplicate reference under catalog lookup semantics"));
                    }
                    if field == "requires_structures"
                        && !matches!(target.shape, ShapeKind::BuildingDome { .. })
                    {
                        return Err(fail("prerequisite must reference a structure"));
                    }
                }
            }
            self.validate_rally_exclusions(archetype)?;
        }
        self.validate_hangar_members()?;
        self.validate_impact_spawns()?;
        self.validate_strafes()?;
        self.validate_bounces()?;
        self.validate_death_spawns()?;
        self.validate_detonations()?;
        self.validate_salvages()?;
        self.validate_healers()?;
        self.validate_morphs()?;
        self.validate_merges()?;
        self.validate_autocasts()?;
        self.validate_transports()?;
        self.validate_cliff_traversal()?;
        self.validate_terrain_radii()?;
        self.validate_power()?;
        self.validate_warp_trains()?;
        self.validate_larva()?;
        self.validate_builders()?;
        self.validate_placed_structures()?;
        self.validate_offers()
    }

    /// Checks that nothing requires a structure that is offered to nobody
    /// ([`UnitArchetype::not_offered`]): what requires it could never be made.
    ///
    /// # Errors
    /// [`SimCoreError::CatalogInvalidValue`] at `requires_structures` of the archetype.
    fn validate_offers(&self) -> SimResult<()> {
        let barred = self.archetypes().find(|archetype| {
            archetype.requires_structures.iter().any(|slug| {
                self.get_by_slug(slug)
                    .is_some_and(|required| required.not_offered)
            })
        });
        barred.map_or(Ok(()), |archetype| {
            Err(SimCoreError::CatalogInvalidValue {
                definition: archetype.slug.clone(),
                field: "requires_structures".to_owned(),
                reason: "must not name a structure that is offered to nobody (not_offered)",
            })
        })
    }

    /// Checks every `PlaceStructure` ability against the complete catalog (plan
    /// `2026-12-02-creep` D-10): its slug names a structure row of the caster's faction that only
    /// an ability lays (`placed_by_ability`).
    ///
    /// # Errors
    /// [`SimCoreError::CatalogInvalidValue`] at `abilities[i].effect.structure` of the caster.
    fn validate_placed_structures(&self) -> SimResult<()> {
        for archetype in self.archetypes() {
            for (index, ability) in archetype.abilities.iter().enumerate() {
                let sim_types::AbilityEffectSpec::PlaceStructure(spec) = &ability.effect else {
                    continue;
                };
                let placed = self.get_by_slug(&spec.structure).filter(|target| {
                    target.placed_by_ability
                        && target.faction == archetype.faction
                        && matches!(target.shape, ShapeKind::BuildingDome { .. })
                });
                if placed.is_none() {
                    return Err(SimCoreError::CatalogInvalidValue {
                        definition: archetype.slug.clone(),
                        field: format!("abilities[{index}].effect.structure"),
                        reason: "must name a structure of the caster's faction that only an \
                                 ability lays (placed_by_ability)",
                    });
                }
            }
        }
        Ok(())
    }

    /// Checks that every unit a rally slot of `archetype` excludes (plan `2026-11-25-rallies`
    /// D-1) names a unit, not a structure, of the complete catalog.
    fn validate_rally_exclusions(&self, archetype: &UnitArchetype) -> SimResult<()> {
        let slots = archetype.rally.iter().flat_map(|rally| &rally.slots);
        for excluded in slots.flat_map(|slot| &slot.excludes) {
            let is_unit = self
                .get_by_slug(excluded)
                .is_some_and(|unit| !matches!(unit.shape, ShapeKind::BuildingDome { .. }));
            if !is_unit {
                return Err(SimCoreError::CatalogInvalidValue {
                    definition: archetype.slug.clone(),
                    field: "rally.slots.excludes".to_owned(),
                    reason: "must name a unit of the complete catalog",
                });
            }
        }
        Ok(())
    }

    /// Checks every reference between this catalog and `upgrades`.
    ///
    /// Each archetype's `researches_upgrades` must name a real upgrade, and each upgrade's
    /// `researched_at` and `requires_structures` must name structures in this catalog. Without
    /// this, a typo in any of the three files loads cleanly and only surfaces as a research
    /// option that can never be taken.
    ///
    /// # Errors
    /// Returns [`SimCoreError::CatalogInvalidValue`] naming the first unresolved reference.
    pub fn validate_upgrade_references(&self, upgrades: &UpgradeCatalog) -> SimResult<()> {
        let unresolved =
            |definition: &str, field: &str, reason| SimCoreError::CatalogInvalidValue {
                definition: definition.to_owned(),
                field: field.to_owned(),
                reason,
            };
        for archetype in self.archetypes() {
            for reference in &archetype.researches_upgrades {
                if upgrades.get_by_slug(reference).is_none() {
                    return Err(unresolved(
                        &archetype.slug,
                        "researches_upgrades",
                        "reference does not resolve in the upgrade catalog",
                    ));
                }
            }
            // A morph's researched requirements (plan `2026-12-02-morphs-larva-warpin-power` WP6).
            for morph in &archetype.capabilities.morphs {
                if morph
                    .requires_upgrades
                    .iter()
                    .any(|reference| upgrades.get_by_slug(reference).is_none())
                {
                    return Err(unresolved(
                        &archetype.slug,
                        "morphs.requires_upgrades",
                        "reference does not resolve in the upgrade catalog",
                    ));
                }
            }
        }
        let is_structure = |slug: &str| {
            self.get_by_slug(slug)
                .is_some_and(|target| matches!(target.shape, ShapeKind::BuildingDome { .. }))
        };
        for upgrade in upgrades.upgrades() {
            if !is_structure(&upgrade.researched_at) {
                return Err(unresolved(
                    &upgrade.slug,
                    "researched_at",
                    "must reference a structure in the unit catalog",
                ));
            }
            if !upgrade
                .requires_structures
                .iter()
                .all(|slug| is_structure(slug))
            {
                return Err(unresolved(
                    &upgrade.slug,
                    "requires_structures",
                    "must reference structures in the unit catalog",
                ));
            }
            for effect in &upgrade.effects {
                self.validate_upgrade_effect(&upgrade.slug, effect)?;
                self.validate_transport_delta(&upgrade.slug, effect)?;
                self.validate_bonus_damage_delta(&upgrade.slug, effect)?;
            }
        }
        self.validate_mode_timings(upgrades)?;
        self.validate_morph_timings(upgrades)?;
        self.validate_landing_retimings(upgrades)?;
        self.validate_collide_retimings(upgrades)?;
        self.validate_mode_motions(upgrades)?;
        self.validate_range_upgrades(upgrades)?;
        self.validate_upgraded_sight(upgrades)
    }

    /// Checks `effect` of `upgrade` if it is a [`UpgradeEffect::ModifyTransport`] (plan
    /// `2026-12-07-transport-unload-cadence` Amendment 1, D-A9): its target names an archetype
    /// with a transport, and the target's counts plus the deltas stay within `u32`. Any other
    /// effect passes.
    ///
    /// # Errors
    /// [`SimCoreError::CatalogInvalidValue`] naming `upgrade` and the broken field.
    fn validate_transport_delta(&self, upgrade: &str, effect: &UpgradeEffect) -> SimResult<()> {
        let UpgradeEffect::ModifyTransport {
            target_slug,
            cargo_space_delta,
            max_cargo_count_delta,
        } = effect
        else {
            return Ok(());
        };
        let invalid = |field: &str, reason| SimCoreError::CatalogInvalidValue {
            definition: upgrade.to_owned(),
            field: field.to_owned(),
            reason,
        };
        let target = self.get_by_slug(target_slug).ok_or_else(|| {
            invalid(
                "ModifyTransport.target_slug",
                "must reference an archetype in the unit catalog",
            )
        })?;
        let spec = target.capabilities.transport.as_ref().ok_or_else(|| {
            invalid(
                "ModifyTransport.target_slug",
                "must reference an archetype with a transport",
            )
        })?;
        if spec.hold.is_some() {
            return Err(CatalogError::ModifyTransportOnHold {
                upgrade: upgrade.to_owned(),
                target: target.slug.clone(),
            }
            .into());
        }
        let fits = spec.cargo_space.checked_add(*cargo_space_delta).is_some()
            && spec
                .max_cargo_count
                .checked_add(*max_cargo_count_delta)
                .is_some();
        if fits {
            Ok(())
        } else {
            Err(invalid(
                "ModifyTransport",
                "the deltas must keep the carrier's counts within u32",
            ))
        }
    }

    /// Checks `effect` of `upgrade` if it raises bonus damage: the delta belongs to an
    /// attribute bonus, so the target needs a weapon and each of its weapons, its modes'
    /// included, an authored bonus. Any other effect passes. Run after
    /// [`Self::validate_upgrade_effect`] has resolved the target.
    ///
    /// # Errors
    /// [`SimCoreError::CatalogInvalidValue`] naming `upgrade` and the field.
    fn validate_bonus_damage_delta(&self, upgrade: &str, effect: &UpgradeEffect) -> SimResult<()> {
        let UpgradeEffect::ModifyUnitStat {
            target_slug,
            bonus_damage_delta,
            ..
        } = effect
        else {
            return Ok(());
        };
        if *bonus_damage_delta == SimScalar::ZERO {
            return Ok(());
        }
        let carried = self.get_by_slug(target_slug).is_some_and(|target| {
            let mut weapons = range_upgrades::authored_weapons(target).peekable();
            weapons.peek().is_some() && weapons.all(|weapon| !weapon.attribute_bonuses.is_empty())
        });
        if carried {
            Ok(())
        } else {
            Err(SimCoreError::CatalogInvalidValue {
                definition: upgrade.to_owned(),
                field: "ModifyUnitStat.bonus_damage_delta".to_owned(),
                reason: "raises an attribute bonus, so the target needs weapons that each have one",
            })
        }
    }

    /// Rejects an effect the simulation would have nothing to apply to.
    fn validate_upgrade_effect(&self, upgrade: &str, effect: &UpgradeEffect) -> SimResult<()> {
        let unresolved = |field: &str, reason| SimCoreError::CatalogInvalidValue {
            definition: upgrade.to_owned(),
            field: field.to_owned(),
            reason,
        };
        match effect {
            UpgradeEffect::ModifyUnitStat { target_slug, .. }
                if self.get_by_slug(target_slug).is_none() =>
            {
                Err(unresolved(
                    "ModifyUnitStat.target_slug",
                    "must reference an archetype in the unit catalog",
                ))
            }
            UpgradeEffect::UnlockAbility {
                target_slug,
                ability_slug,
            } => {
                let target = self.get_by_slug(target_slug).ok_or_else(|| {
                    unresolved(
                        "UnlockAbility.target_slug",
                        "must reference an archetype in the unit catalog",
                    )
                })?;
                let exists = (ability_slug == OVERCLOCK_ABILITY_SLUG && target.overclock.is_some())
                    || (ability_slug == ATTACK_DASH_ABILITY_SLUG
                        && target.capabilities.attack_dash.is_some())
                    || target.abilities.iter().any(|a| a.name == *ability_slug);
                if exists {
                    Ok(())
                } else {
                    Err(unresolved(
                        "UnlockAbility.ability_slug",
                        "must name an ability the target archetype has",
                    ))
                }
            }
            UpgradeEffect::WeaponHitEffect { target_slug, .. } => {
                let target = self.get_by_slug(target_slug).ok_or_else(|| {
                    unresolved(
                        "WeaponHitEffect.target_slug",
                        "must reference an archetype in the unit catalog",
                    )
                })?;
                if target.weapon.is_none() && target.air_weapon.is_none() {
                    return Err(unresolved(
                        "WeaponHitEffect.target_slug",
                        "must reference an archetype with a weapon",
                    ));
                }
                // Plan `2026-11-23-splash-centres` D-1: a weapon whose area is centred on the
                // attacker makes no direct strike, and hit effects run on direct strikes only.
                let attacker_centred = |weapon: &WeaponSpec| {
                    weapon
                        .splash
                        .as_ref()
                        .is_some_and(|splash| splash.impact == SplashImpact::Attacker)
                };
                let mode_weapons = target.modes.iter().flat_map(|mode| {
                    [&mode.ground_weapon_override, &mode.air_weapon_override]
                        .into_iter()
                        .flatten()
                        .flatten()
                });
                let mut weapons = [&target.weapon, &target.ground_weapon, &target.air_weapon]
                    .into_iter()
                    .flatten()
                    .chain(mode_weapons);
                if weapons.all(attacker_centred) {
                    return Err(unresolved(
                        "WeaponHitEffect.target_slug",
                        "must reference an archetype with a weapon that strikes its target directly; \
                         an area centred on the attacker does not",
                    ));
                }
                Ok(())
            }
            UpgradeEffect::ModifyModeTiming {
                target_slug,
                mode_name,
                ..
            } => {
                let target = self.get_by_slug(target_slug).ok_or_else(|| {
                    unresolved(
                        "ModifyModeTiming.target_slug",
                        "must reference an archetype in the unit catalog",
                    )
                })?;
                if target.get_mode(mode_name).is_none() {
                    return Err(unresolved(
                        "ModifyModeTiming.mode_name",
                        "must name a mode the target archetype has",
                    ));
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Rejects mode re-timings ([`UpgradeEffect::ModifyModeTiming`]) that could take a channel's
    /// fixed time or random maximum below 0, or its fixed time above `u16::MAX` ticks, under
    /// any set of completed upgrades: for each target mode, every negative delta summed onto
    /// the authored value must stay at or above 0, and every positive delta summed must stay
    /// representable (plan `2026-11-05-sc2-deviation-fixes` Amendment 31, D-31-1). The error
    /// names the upgrade whose delta first crosses the bound, in upgrade-id order. Run after
    /// [`Self::validate_upgrade_effect`] has resolved every target and mode.
    fn validate_mode_timings(&self, upgrades: &UpgradeCatalog) -> SimResult<()> {
        // (least, greatest) fixed time and least random maximum per direction, per target mode.
        #[derive(Clone, Copy)]
        struct Reach {
            ticks: [(i64, i64); 2],
            max: [SimScalar; 2],
        }
        let mut reach: BTreeMap<(&str, &str), Reach> = BTreeMap::new();
        for upgrade in upgrades.upgrades() {
            for effect in &upgrade.effects {
                let UpgradeEffect::ModifyModeTiming {
                    target_slug,
                    mode_name,
                    cast_ticks_delta,
                    leave_cast_ticks_delta,
                    cast_random_delay_max_delta,
                    leave_random_delay_max_delta,
                    ..
                } = effect
                else {
                    continue;
                };
                let Some(mode) = self
                    .get_by_slug(target_slug)
                    .and_then(|target| target.get_mode(mode_name))
                else {
                    continue;
                };
                let entry = reach
                    .entry((target_slug.as_str(), mode_name.as_str()))
                    .or_insert_with(|| Reach {
                        ticks: [
                            (i64::from(mode.cast_ticks), i64::from(mode.cast_ticks)),
                            (
                                i64::from(mode.leave_cast_ticks),
                                i64::from(mode.leave_cast_ticks),
                            ),
                        ],
                        max: [
                            mode.cast_random_delay_max_ticks,
                            mode.leave_random_delay_max_ticks,
                        ],
                    });
                let deltas = [
                    (*cast_ticks_delta, *cast_random_delay_max_delta),
                    (*leave_cast_ticks_delta, *leave_random_delay_max_delta),
                ];
                for (direction, (ticks_delta, max_delta)) in deltas.into_iter().enumerate() {
                    let (least, greatest) = &mut entry.ticks[direction];
                    let delta = i64::from(ticks_delta);
                    if delta < 0 {
                        *least += delta;
                    } else {
                        *greatest += delta;
                    }
                    if max_delta < SimScalar::ZERO {
                        entry.max[direction] = entry.max[direction].saturating_add(max_delta);
                    }
                }
                let invalid = |field: &str, reason| SimCoreError::CatalogInvalidValue {
                    definition: upgrade.slug.clone(),
                    field: field.to_owned(),
                    reason,
                };
                let fields = [
                    (
                        "ModifyModeTiming.cast_ticks_delta",
                        "ModifyModeTiming.cast_random_delay_max_delta",
                    ),
                    (
                        "ModifyModeTiming.leave_cast_ticks_delta",
                        "ModifyModeTiming.leave_random_delay_max_delta",
                    ),
                ];
                for (direction, (ticks_field, max_field)) in fields.into_iter().enumerate() {
                    let (least, greatest) = entry.ticks[direction];
                    if least < 0 {
                        return Err(invalid(
                            ticks_field,
                            "must not take the mode's channel below 0 ticks",
                        ));
                    }
                    if greatest > i64::from(u16::MAX) {
                        return Err(invalid(
                            ticks_field,
                            "must keep the mode's channel within u16::MAX ticks",
                        ));
                    }
                    if entry.max[direction] < SimScalar::ZERO {
                        return Err(invalid(
                            max_field,
                            "must not take the mode's random maximum below 0 ticks",
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    /// Checks that every weapon hit effect of `upgrades` ([`UpgradeEffect::WeaponHitEffect`])
    /// names an effect of the installed spell catalog. Run after
    /// [`Self::set_spell_catalog`]; [`Self::validate_upgrade_references`] checks the targets.
    ///
    /// # Errors
    /// Returns [`SimCoreError::CatalogInvalidValue`] naming the first upgrade whose effect key
    /// the spell catalog lacks.
    pub fn validate_weapon_hit_effects(&self, upgrades: &UpgradeCatalog) -> SimResult<()> {
        for upgrade in upgrades.upgrades() {
            for effect in &upgrade.effects {
                if let UpgradeEffect::WeaponHitEffect { effect, .. } = effect {
                    if self.spells().effect_id(effect).is_none() {
                        return Err(SimCoreError::CatalogInvalidValue {
                            definition: upgrade.slug.clone(),
                            field: "WeaponHitEffect.effect".to_owned(),
                            reason: "must name an effect of ability_effects.ron",
                        });
                    }
                }
            }
        }
        Ok(())
    }

    /// Rejects research that would carry a unit past the sight radius vision supports.
    fn validate_upgraded_sight(&self, upgrades: &UpgradeCatalog) -> SimResult<()> {
        let mut sight_gains: BTreeMap<&str, SimScalar> = BTreeMap::new();
        for effect in upgrades.upgrades().flat_map(|upgrade| &upgrade.effects) {
            if let UpgradeEffect::ModifyUnitStat {
                target_slug,
                sight_delta,
                ..
            } = effect
            {
                if *sight_delta > SimScalar::ZERO {
                    *sight_gains.entry(target_slug).or_default() += *sight_delta;
                }
            }
        }
        for (slug, gain) in sight_gains {
            let upgraded = self
                .get_by_slug(slug)
                .map_or(gain, |archetype| archetype.sight_radius + gain);
            if upgraded > SimScalar::from_num(MAX_SIGHT_RADIUS_CELLS) {
                return Err(SimCoreError::CatalogInvalidValue {
                    definition: slug.to_owned(),
                    field: "sight_delta".to_owned(),
                    reason: "researched sight must not exceed the maximum vision supports",
                });
            }
        }
        Ok(())
    }

    /// Iterates over all registered archetypes in the catalog.
    pub fn archetypes(&self) -> impl Iterator<Item = &UnitArchetype> {
        self.archetypes.iter().flatten()
    }

    /// Whether any archetype has a hangar (plan `2026-11-28-carrier-interceptors` D-5): the
    /// hangar phase and its death hook are skipped when none has. Catalog data, not world state.
    // PERFORMANCE RATIONALE:
    // Why: The hangar phase asks this every tick, and tests edit archetypes after loading.
    // What: A scan of the fixed archetype table, no allocation, instead of a cached flag that
    //       an edited archetype could leave stale.
    // Trade-off: A few hundred instructions per tick, against one stale-cache bug class.
    #[must_use]
    pub fn has_hangars(&self) -> bool {
        self.archetypes()
            .any(|archetype| archetype.capabilities.hangar.is_some())
    }

    /// Whether any archetype spawns larva (plan `2026-12-02-morphs-larva-warpin-power` D-8): the
    /// larva phase is skipped when none does. Catalog data, not world state.
    // PERFORMANCE RATIONALE:
    // Why: The larva phase asks this every tick, and tests edit archetypes after loading.
    // What: A scan of the fixed archetype table, no allocation, instead of a cached flag that
    //       an edited archetype could leave stale.
    // Trade-off: A few hundred instructions per tick, against one stale-cache bug class.
    #[must_use]
    pub fn has_larva(&self) -> bool {
        self.archetypes()
            .any(|archetype| archetype.capabilities.larva.is_some())
    }
}

fn compare_slugs(left: &str, right: &str) -> std::cmp::Ordering {
    left.bytes()
        .map(|byte| byte.to_ascii_lowercase())
        .cmp(right.bytes().map(|byte| byte.to_ascii_lowercase()))
}

// -----------------------------------------------------------------------------
// Declarative Deserialization Intermediate Data Schema
// -----------------------------------------------------------------------------

/// Parses the text of a `units.ron` into its raw rows, unresolved.
///
/// # Errors
/// [`SimCoreError::RonDeserializationError`] for malformed RON or a row of the wrong shape.
fn parse_units_file(ron_data: &str) -> SimResult<CatalogFile> {
    ron::from_str(ron_data).map_err(|e| SimCoreError::RonDeserializationError(e.to_string()))
}

/// Parses the text of a `structures.ron` into its raw rows, unresolved.
///
/// # Errors
/// [`SimCoreError::RonDeserializationError`] for malformed RON or a row of the wrong shape.
fn parse_structures_file(ron_data: &str) -> SimResult<StructureCatalogFile> {
    ron::from_str(ron_data).map_err(|e| SimCoreError::RonDeserializationError(e.to_string()))
}

#[derive(Debug, Clone, Deserialize)]
struct CatalogFile {
    /// The attack snapshot's cap in ticks; absent or `None` for none (plan
    /// `2026-11-24-attacker-snapshot` Amendment 1).
    #[serde(default)]
    attack_snapshot_cap_ticks: Option<u32>,
    units: Vec<UnitArchetypeDef>,
}

/// Validates `units.ron`'s authored `attack_snapshot_cap_ticks`: `None` is no cap, and a cap
/// must be at least one tick.
///
/// # Errors
/// [`SimCoreError::CatalogInvalidValue`] for a cap of 0, which would drop every snapshot before
/// it is shown.
fn attack_snapshot_cap(authored: Option<u32>) -> SimResult<Option<NonZeroU32>> {
    authored
        .map(|ticks| {
            NonZeroU32::new(ticks).ok_or_else(|| SimCoreError::CatalogInvalidValue {
                definition: "units.ron".to_owned(),
                field: "attack_snapshot_cap_ticks".to_owned(),
                reason: "must be at least 1 tick: a cap of 0 drops every snapshot before it is \
                         shown",
            })
        })
        .transpose()
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(untagged)]
enum AttributeFlagsDef {
    Bits { bits: u16 },
    Num(u16),
    Named(AttributeFlags),
}

impl AttributeFlagsDef {
    /// No attribute: the default of an omitted mask (plan `2026-12-07-autocast-toggle`
    /// Amendment 1, D-A1, `acquire_excludes`).
    pub(super) const fn none() -> Self {
        Self::Bits { bits: 0 }
    }

    /// The authored bits as written, before any unknown bit is dropped, so validation can refuse
    /// a bit no attribute has.
    pub(super) const fn bits(&self) -> u16 {
        match self {
            Self::Bits { bits } => *bits,
            Self::Num(num) => *num,
            Self::Named(flags) => flags.bits(),
        }
    }

    fn into_flags(self) -> AttributeFlags {
        match self {
            Self::Bits { bits } => AttributeFlags::from_bits_truncate(bits),
            Self::Num(num) => AttributeFlags::from_bits_truncate(num),
            Self::Named(flags) => flags,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
struct OverclockSpecDef {
    hp_cost: f32,
    duration_ticks: u16,
    speed_multiplier: f32,
    attack_rate_multiplier: f32,
}

/// An authored harvester capability, written
/// `harvester: Some((acquire_radius: 10.0, acquires: [Mineral]))`: the harvest ability's
/// acquire fields (plan `2026-11-23-harvest-occupancy` D-4). Both are required. Harvest time,
/// amount and return delay are the resource's (`placement_rules.ron`, plan
/// `2026-11-22-harvest-timing` D-3), and a row still naming one is refused, not ignored.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct HarvesterSpecDef {
    /// How far the worker looks for another node, world units (`AcquireRadius`); finite and
    /// nonnegative.
    acquire_radius: f32,
    /// The kinds it looks for another node of (`ResourceAcquire`); no kind twice, may be empty.
    acquires: Vec<ResourceKind>,
}

/// An authored town hall auto-rally, written `auto_rally: Some((radius: 6.5, kinds: [Mineral]))`
/// (plan `2026-11-23-production-queue` D-7); see [`AutoRallySpec`]. Both fields are required.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct AutoRallySpecDef {
    /// How far from the structure's centre the search reaches a node's footprint, world units
    /// (`Radius`); finite and nonnegative.
    radius: f64,
    /// The kinds the search accepts (the effect's validator); no kind twice.
    kinds: Vec<ResourceKind>,
    /// The rally slot it fills (plan `2026-11-25-rallies` D-4); 0 when omitted, below the
    /// structure's slot count.
    #[serde(default)]
    slot: u8,
}

/// An authored barrier (`StarCraft` II's Immortal Barrier); see [`BarrierSpec`].
#[derive(Debug, Clone, Deserialize)]
struct BarrierSpecDef {
    /// Hit points one raised barrier absorbs.
    absorb_limit: f32,
    /// Ticks the barrier stays raised.
    duration_ticks: u16,
    /// Ticks from raising until it can be raised again.
    cooldown_ticks: u16,
    /// Statuses that disable it (plan `2026-12-08-control-spells` D-6).
    #[serde(default)]
    disabled_by_statuses: Vec<String>,
}

/// An authored attack dash (`StarCraft` II's Charge); see [`AttackDashSpec`].
#[derive(Debug, Clone, Deserialize)]
struct AttackDashSpecDef {
    /// Factor on movement speed while dashing.
    speed_multiplier: f32,
    /// Ticks a dash lasts at most.
    duration_ticks: u16,
    /// Ticks from a dash's start until the next may start.
    cooldown_ticks: u16,
    /// Edge-to-edge gap to the target a dash must exceed, world units.
    min_gap: f32,
    /// Centre distance to the target a dash must stay below, world units.
    max_distance: f32,
}

/// An authored transport ability (`StarCraft` II 5.0.14 `CAbilTransport`; plan
/// `2026-12-07-transport-unload-cadence` D-1); see [`TransportSpec`]. Distances in world units.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TransportSpecDef {
    /// Slots for passengers (`TotalCargoSpace`).
    cargo_space: u32,
    /// Most passengers aboard at once (`MaxCargoCount`).
    max_cargo_count: u32,
    /// Largest passenger, in slots (`MaxCargoSize`).
    max_cargo_size: u32,
    /// Edge gap at which a passenger boards (`Range`), world units.
    load_range: f32,
    /// Reach of an unload (`MaxUnloadRange`), world units.
    max_unload_range: f32,
    /// Ticks between two passengers set down (`UnloadPeriod`); 0 sets all down at once.
    unload_period_ticks: u16,
    /// Whether passengers die with the carrier (`CargoDeath`).
    cargo_death: bool,
    /// Whether a right click boards (`AllowSmartCmd`, `AllowPassengerSmartCmd`).
    smart_load: bool,
    /// Load All's search radius (`SearchRadius`), world units; `None` without Load All.
    load_all_radius: Option<f32>,
    /// Slugs of the only archetypes that may board; empty means any.
    passenger_types: Vec<String>,
    /// Slugs of the only factions whose units may board; empty means any (plan
    /// `2026-12-09-bunker-garrison` D-1).
    passenger_factions: Vec<String>,
    /// Attributes every passenger must have, by name; empty means none (D-1).
    passenger_attributes: Vec<Attribute>,
    /// Whether the card's unload is the targeted Unload All At.
    targeted_unload: bool,
    /// What passengers do aboard; `None` for a carrier that only carries (D-1).
    garrison: Option<GarrisonSpecDef>,
    /// The slug of the shared hold the carrier opens on (`PlayerHold`; plan
    /// `2026-12-09-nydus-network` D-1); `None` for a hold of its own.
    hold: Option<String>,
    /// Ticks between two boardings through this carrier (`LoadPeriod`; D-1).
    load_period_ticks: u16,
    /// Ticks from the start of an unload to its first drop (`InitialUnloadDelay`; D-1).
    initial_unload_delay_ticks: u16,
}

/// Authored form of a garrison (plan `2026-12-09-bunker-garrison` D-1); see
/// [`sim_types::GarrisonSpec`]. The range bonus is in world units.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "the authored form of `GarrisonSpec`'s independent flags"
)]
pub(crate) struct GarrisonSpecDef {
    /// Added to every weapon's range of a passenger aboard (`Modification WeaponRange`).
    weapon_range_bonus: f32,
    /// Whether a passenger's melee weapons fire from inside (`WeaponDisableArray`).
    melee_weapons_fire: bool,
    /// Whether an attack order on the carrier passes to its passengers (`AttackRedirect`).
    redirect_attack: bool,
    /// Whether a stop order on the carrier passes to its passengers (`StopRedirect`).
    redirect_stop: bool,
    /// Whether a stim order on the carrier passes to its passengers (`StimpackRedirect`).
    redirect_stim: bool,
}

impl GarrisonSpecDef {
    /// The garrison with its range bonus converted to fixed point, as the loader converts other
    /// authored distances.
    fn to_spec(self) -> sim_types::GarrisonSpec {
        sim_types::GarrisonSpec {
            weapon_range_bonus: SimScalar::from_f32_lossy(self.weapon_range_bonus),
            melee_weapons_fire: self.melee_weapons_fire,
            redirect_attack: self.redirect_attack,
            redirect_stop: self.redirect_stop,
            redirect_stim: self.redirect_stim,
        }
    }
}

impl TransportSpecDef {
    /// The spec with its distances converted to fixed point, as the loader converts other
    /// authored distances, its passenger slugs resolved against `unit_ids` (plan
    /// `2026-12-07-transport-unload-cadence` Amendment 1, D-A4) and its faction slugs against
    /// `factions` (plan `2026-12-09-bunker-garrison` D-1).
    ///
    /// # Errors
    /// [`CatalogError::InvalidTransport`] with [`TransportRefusal::UnknownPassengerType`] when a
    /// passenger slug names no archetype of `unit_ids`, and with
    /// [`TransportRefusal::UnknownPassengerFaction`] when a faction slug names no faction. A hold
    /// slug resolves against `holds` (plan `2026-12-09-nydus-network` D-1): `None` is given for a
    /// unit row, which may not name a hold ([`TransportRefusal::HoldOnUnit`]); a slug the table
    /// lacks is refused [`TransportRefusal::UnknownHold`] (the structure loader collects every
    /// slug of its batch first, so a loaded file never meets it).
    fn into_spec(
        self,
        definition: &str,
        unit_ids: &BTreeMap<String, UnitTypeId>,
        factions: &FactionCatalog,
        holds: Option<&HoldTable>,
    ) -> SimResult<TransportSpec> {
        let refused = |refusal| {
            SimCoreError::from(CatalogError::InvalidTransport {
                definition: definition.to_owned(),
                refusal,
            })
        };
        let hold = match (self.hold.as_deref(), holds) {
            (None, _) => None,
            (Some(_), None) => return Err(refused(TransportRefusal::HoldOnUnit)),
            (Some(slug), Some(table)) => Some(
                table
                    .resolve(slug)
                    .ok_or_else(|| refused(TransportRefusal::UnknownHold))?,
            ),
        };
        let passenger_factions = self
            .passenger_factions
            .iter()
            .map(|slug| {
                factions.resolve_faction(definition, slug).map_err(|_| {
                    SimCoreError::from(CatalogError::InvalidTransport {
                        definition: definition.to_owned(),
                        refusal: TransportRefusal::UnknownPassengerFaction,
                    })
                })
            })
            .collect::<SimResult<Arc<[_]>>>()?;
        let passenger_types = self
            .passenger_types
            .iter()
            .map(|slug| {
                unit_ids.get(slug).copied().ok_or_else(|| {
                    SimCoreError::from(CatalogError::InvalidTransport {
                        definition: definition.to_owned(),
                        refusal: TransportRefusal::UnknownPassengerType,
                    })
                })
            })
            .collect::<SimResult<Arc<[_]>>>()?;
        Ok(TransportSpec {
            cargo_space: self.cargo_space,
            max_cargo_count: self.max_cargo_count,
            max_cargo_size: self.max_cargo_size,
            load_range: SimScalar::from_f32_lossy(self.load_range),
            max_unload_range: SimScalar::from_f32_lossy(self.max_unload_range),
            unload_period_ticks: self.unload_period_ticks,
            cargo_death: self.cargo_death,
            smart_load: self.smart_load,
            load_all_radius: self.load_all_radius.map(SimScalar::from_f32_lossy),
            passenger_types,
            passenger_factions,
            passenger_attributes: spells::attribute_flags(&self.passenger_attributes),
            targeted_unload: self.targeted_unload,
            garrison: self.garrison.map(GarrisonSpecDef::to_spec),
            hold,
            load_period_ticks: self.load_period_ticks,
            initial_unload_delay_ticks: self.initial_unload_delay_ticks,
        })
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
struct CapabilitiesDef {
    #[serde(default)]
    overclock: Option<OverclockSpecDef>,
    #[serde(default)]
    harvester: Option<HarvesterSpecDef>,
    #[serde(default)]
    barrier: Option<BarrierSpecDef>,
    #[serde(default)]
    attack_dash: Option<AttackDashSpecDef>,
    #[serde(default)]
    is_resource_dropoff: bool,
    /// How the unit raises structures (plan `2026-12-10-faction-construction` D-1); omitted, it
    /// builds nothing.
    #[serde(default)]
    builder: Option<sim_types::BuilderSpec>,
    #[serde(default)]
    transport: Option<TransportSpecDef>,
    #[serde(default)]
    abilities: Vec<AbilitySpec>,
    #[serde(default)]
    modes: Vec<UnitModeSpecDef>,
    #[serde(default)]
    hangar: Option<HangarSpecDef>,
    #[serde(default)]
    strike_magazine: Option<StrikeMagazineSpec>,
    #[serde(default)]
    death_spawn: Option<DeathSpawnSpecDef>,
    #[serde(default)]
    creep_generation: Option<CreepGenerationSpec>,
    /// The unit's morphs (plan `2026-12-02-morphs-larva-warpin-power` D-1); omitted, none.
    #[serde(default)]
    morphs: Vec<MorphSpec>,
    /// The unit's own larva rules (plan `2026-12-02-morphs-larva-warpin-power` D-14); omitted,
    /// it is no larva.
    #[serde(default)]
    larva_body: Option<sim_types::LarvaBodySpec>,
    /// The unit's merge with a partner (plan `2026-12-15-hellbat-archon-battlecruiser` D-4);
    /// omitted, none.
    #[serde(default)]
    merge: Option<MergeSpec>,
    /// Whether a player's orders reach the unit only to morph it (B-298); omitted, `false`.
    #[serde(default)]
    morph_orders_only: bool,
    /// The unit's autocast switches (plan `2026-12-07-autocast-toggle` D-1); omitted, none.
    #[serde(default)]
    autocasts: Vec<AutocastSpec>,
    /// The statuses the unit always carries (plan `2026-12-08-control-spells` D-9); omitted,
    /// none.
    #[serde(default)]
    innate_statuses: Vec<String>,
    /// How the unit detonates (plan `2026-12-12-sc2-mechanic-gaps` D-3); omitted, it does not.
    #[serde(default)]
    detonation: Option<sim_types::DetonationSpec>,
    /// How the unit crosses cliffs (plan `2026-12-10-cliff-walkers-and-jumpers` D-1), authored in
    /// the simulation's units (Amendment 1 C-5); omitted, it crosses none. Validation requires it
    /// exactly on a `CliffWalker` or `CliffJumper`.
    #[serde(default)]
    cliff_traversal: Option<CliffTraversalSpec>,
}

/// An authored hangar (plan `2026-11-28-carrier-interceptors` D-2): the member as a slug and
/// the leash in world units, resolved to [`HangarSpec`] once every unit of the file is known.
#[derive(Debug, Clone, Deserialize)]
struct HangarSpecDef {
    /// The member archetype's slug.
    member: String,
    /// Members docked, launched and building together, at most.
    max_count: u8,
    /// Members docked, free, at creation.
    start_count: u8,
    /// Ticks to build one member.
    build_ticks: u16,
    /// Builds queued at most.
    queue_size: u8,
    /// Whether a new hangar unit's builds queue by themselves (`AutoBuildOn`).
    auto_build: bool,
    /// Whether the player may switch automatic builds (`AutoBuild`; plan
    /// `2026-12-01-death-spawns-and-hangar-commands` D-7). Omitted: `false`.
    #[serde(default)]
    auto_build_toggle: bool,
    /// Centre-to-centre leash, world units.
    leash: f32,
    /// What happens to launched members when the hangar unit dies.
    on_death: HangarDeath,
}

impl HangarSpecDef {
    /// The hangar with its member resolved against the file's units and the leash in fixed
    /// point (`SimScalar::from_f32_lossy`, as every authored distance).
    ///
    /// # Errors
    /// [`SimCoreError::CatalogInvalidValue`] at `capabilities.hangar.member` when the slug names
    /// no unit of the file.
    fn resolve(
        &self,
        definition: &str,
        unit_ids: &BTreeMap<String, UnitTypeId>,
    ) -> SimResult<HangarSpec> {
        let member =
            *unit_ids
                .get(&self.member)
                .ok_or_else(|| SimCoreError::CatalogInvalidValue {
                    definition: definition.to_owned(),
                    field: "capabilities.hangar.member".to_owned(),
                    reason: "the member names no unit of the catalog",
                })?;
        Ok(HangarSpec {
            member,
            max_count: self.max_count,
            start_count: self.start_count,
            build_ticks: self.build_ticks,
            queue_size: self.queue_size,
            auto_build: self.auto_build,
            auto_build_toggle: self.auto_build_toggle,
            leash: SimScalar::from_f32_lossy(self.leash),
            on_death: self.on_death,
        })
    }
}

#[derive(Debug, Clone, Deserialize)]
#[allow(clippy::option_option)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "mirrors `UnitModeSpec`'s independent stance facts as authored in RON"
)]
pub(crate) struct UnitModeSpecDef {
    mode_name: String,
    #[serde(default)]
    cast_ticks: u16,
    /// Ticks to leave the mode; required, so a catalog written before the field fails to load.
    leave_cast_ticks: u16,
    /// Greatest random extra of the entering channel, in ticks; required, `0.0` for none.
    cast_random_delay_max_ticks: f32,
    /// Greatest random extra of the leaving channel, in ticks; required, `0.0` for none.
    leave_random_delay_max_ticks: f32,
    #[serde(default)]
    is_immobile: bool,
    #[serde(default)]
    unpushable: bool,
    #[serde(default)]
    is_cloaked: bool,
    #[serde(default)]
    burrowed: bool,
    /// The mode's collision class name (plan `2026-11-25-collision-classes` D-2); omitted keeps
    /// the burrowed or archetype class.
    #[serde(default)]
    collision_class: Option<String>,
    #[serde(default)]
    mover_type_override: Option<MoverType>,
    #[serde(default)]
    sight_radius_override: Option<f32>,
    /// The stance's detection radius in world units (plan `2026-12-09-permanent-cloak-and-thor-modes`
    /// D-6); omitted keeps the archetype's.
    #[serde(default)]
    detection_radius_override: Option<f32>,
    #[serde(default)]
    ground_weapon_override: Option<Option<WeaponSpecDef>>,
    #[serde(default)]
    air_weapon_override: Option<Option<WeaponSpecDef>>,
    #[serde(default)]
    energy_cost_per_second: f32,
    /// The stance's plain orders; required, so a mode written without them fails to load
    /// (plan `2026-11-23-anchored-commands` D-1).
    orders: StanceOrders,
    /// The zone of a zoned mode (plan `2026-12-08-liberator-defender-viking-landing` D-3).
    #[serde(default)]
    zone: Option<ModeZoneDef>,
    /// The stance's own plane and motion (plan `2026-12-08-liberator-defender-viking-landing`
    /// D-5).
    #[serde(default)]
    locomotion: Option<StanceLocomotionDef>,
    /// How a flyer lands into this stance (D-6).
    #[serde(default)]
    landing: Option<LandingDef>,
    /// The stance's acquisition scan range, world units (D-2).
    #[serde(default)]
    scan_range_override: Option<f32>,
    /// The abilities usable in this stance (plan `2026-12-08-zerg-burrow` D-2); omitted, all.
    #[serde(default)]
    abilities: StanceAbilities,
    /// Life per tick regained in this stance (plan `2026-12-08-zerg-burrow` D-3); omitted, the
    /// archetype's.
    #[serde(default)]
    hp_regen_per_tick: Option<f32>,
    /// Whether the entering channel may be ended early (plan `2026-12-12-sc2-mechanic-gaps`
    /// D-5); omitted, `false`.
    #[serde(default)]
    interruptible_enter: bool,
    /// Whether the leaving channel may be ended early (D-5); omitted, `false`.
    #[serde(default)]
    interruptible_leave: bool,
    /// Whether the entering channel begins while the unit still moves (plan
    /// `2026-12-12-sc2-mechanic-gaps` D-6); omitted, `false`.
    #[serde(default)]
    glides_to_rest: bool,
    /// The entering channel's `Collide` tick (plan `2026-12-14-morph-sections` D-1); omitted, the
    /// class changes at the channel's end.
    #[serde(default)]
    collide_ticks: Option<u16>,
    /// The leaving channel's `Collide` tick (D-1); omitted, at the channel's end.
    #[serde(default)]
    leave_collide_ticks: Option<u16>,
    /// When the unit leaves the mode by itself (plan `2026-12-12-sc2-mechanic-gaps` D-4);
    /// omitted, never.
    #[serde(default)]
    auto_leave: Option<AutoLeaveDef>,
    /// What the mode does to its structure's footprint (plan `2026-12-15-swarm-playable` D-8);
    /// omitted, nothing.
    #[serde(default)]
    footprint: Option<sim_types::ModeFootprint>,
    /// The entering channel's tick at which the footprint applies (D-8); omitted, at the
    /// channel's end.
    #[serde(default)]
    footprint_ticks: Option<u16>,
}

/// A mode's leave by itself as authored in RON (plan `2026-12-12-sc2-mechanic-gaps` D-4): the
/// range in world units and the three target filters.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AutoLeaveDef {
    /// Greatest edge-to-edge distance to the enemy.
    range: f32,
    /// Whether a ground enemy counts.
    ground: bool,
    /// Whether an air enemy counts.
    air: bool,
    /// Whether an enemy structure counts.
    structures: bool,
}

/// A mode's plane and motion as authored in RON (plan
/// `2026-12-08-liberator-defender-viking-landing` D-5): speeds in world units per tick,
/// accelerations per tick squared, turn rates in degrees per tick.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StanceLocomotionDef {
    /// The plane and terrain rule.
    mover_type: MoverType,
    /// Greatest speed.
    max_speed: f32,
    /// Speed gained per tick.
    acceleration: f32,
    /// Speed lost per tick while braking.
    deceleration: f32,
    /// Hull turn per moving tick, degrees.
    turn_rate_deg_per_tick: f32,
    /// Hull turn per standing tick, degrees; omitted, the moving rate.
    #[serde(default)]
    stationary_turn_rate_deg_per_tick: Option<f32>,
    /// Whether the hull faces a step before taking it.
    #[serde(default)]
    turn_before_move: bool,
    /// Radius against terrain; omitted, the archetype's collision radius.
    #[serde(default)]
    terrain_radius: Option<f32>,
    /// Lateral rate per tick squared (5.0.14 `LateralAcceleration`); omitted, unbounded.
    #[serde(default)]
    lateral_acceleration: Option<f32>,
}

/// A mode's landing as authored in RON (D-6): world units and channel ticks.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LandingDef {
    /// Greatest distance to the landing site.
    search_range: f32,
    /// Channel tick the glide begins.
    glide_from_ticks: f32,
    /// Channel tick the glide reaches the site.
    glide_until_ticks: f32,
}

/// A mode's zone as authored in RON (plan `2026-12-08-liberator-defender-viking-landing` D-3);
/// distances in world units.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ModeZoneDef {
    /// Radius of the circle around the point.
    radius: f32,
    /// Which units inside the circle the mode's weapons may target.
    filter: sim_types::TargetFilter,
    /// Greatest distance from the unit to the point at which the zone holds.
    leash: f32,
    /// Radius revealed around the point while the zone holds; omitted reveals nothing.
    #[serde(default)]
    reveal_radius: Option<f32>,
    /// When and how often the zone searches and how long its marks last, whole ticks (plan
    /// `2026-12-14-morph-sections` D-3).
    sampling: sim_types::ZoneSampling,
    /// Ticks from the zone's break to the leaving channel's start (D-4).
    break_delay_ticks: u16,
}

impl UnitModeSpecDef {
    /// Resolves this mode of the archetype `definition`, whose collision radius (world units)
    /// is `collision_radius`: the default of a locomotion's terrain radius.
    fn into_mode_spec(
        self,
        factions: &FactionCatalog,
        classes: &CollisionClassTable,
        (definition, collision_radius): (&str, f32),
        unit_ids: &BTreeMap<String, UnitTypeId>,
    ) -> SimResult<UnitModeSpec> {
        let collision_class = classes.resolve_authored(
            definition,
            &format!("modes.{}.collision_class", self.mode_name),
            self.collision_class.as_deref(),
        )?;
        let resolve = |weapon: Option<Option<WeaponSpecDef>>| {
            weapon
                .map(|w_opt| {
                    w_opt
                        .map(|w| {
                            UnitArchetypeDef::convert_weapon(w, factions, definition, unit_ids)
                        })
                        .transpose()
                })
                .transpose()
        };
        Ok(UnitModeSpec {
            mode_name: self.mode_name,
            cast_ticks: self.cast_ticks,
            leave_cast_ticks: self.leave_cast_ticks,
            cast_random_delay_max_ticks: SimScalar::from_f32_lossy(
                self.cast_random_delay_max_ticks,
            ),
            leave_random_delay_max_ticks: SimScalar::from_f32_lossy(
                self.leave_random_delay_max_ticks,
            ),
            is_immobile: self.is_immobile,
            unpushable: self.unpushable,
            is_cloaked: self.is_cloaked,
            burrowed: self.burrowed,
            collision_class,
            sight_radius_override: self.sight_radius_override.map(SimScalar::from_f32_lossy),
            detection_radius_override: self
                .detection_radius_override
                .map(SimScalar::from_f32_lossy),
            ground_weapon_override: resolve(self.ground_weapon_override)?,
            air_weapon_override: resolve(self.air_weapon_override)?,
            energy_cost_per_second: SimScalar::from_f32_lossy(self.energy_cost_per_second),
            orders: self.orders,
            locomotion: self.locomotion.map(|motion| {
                let turn_rate = binary_angle(motion.turn_rate_deg_per_tick);
                StanceLocomotion {
                    mover_type: motion.mover_type,
                    max_speed: SimScalar::from_f32_lossy(motion.max_speed),
                    acceleration: SimScalar::from_f32_lossy(motion.acceleration),
                    deceleration: SimScalar::from_f32_lossy(motion.deceleration),
                    turn_rate,
                    stationary_turn_rate: motion
                        .stationary_turn_rate_deg_per_tick
                        .map_or(turn_rate, binary_angle),
                    turn_before_move: motion.turn_before_move,
                    terrain_radius: SimScalar::from_f32_lossy(
                        motion.terrain_radius.unwrap_or(collision_radius),
                    ),
                    lateral_acceleration: motion
                        .lateral_acceleration
                        .map(SimScalar::from_f32_lossy),
                }
            }),
            landing: self.landing.map(|landing| LandingSpec {
                search_range: SimScalar::from_f32_lossy(landing.search_range),
                glide_from_ticks: SimScalar::from_f32_lossy(landing.glide_from_ticks),
                glide_until_ticks: SimScalar::from_f32_lossy(landing.glide_until_ticks),
            }),
            scan_range_override: self.scan_range_override.map(SimScalar::from_f32_lossy),
            abilities: self.abilities,
            hp_regen_per_tick: self.hp_regen_per_tick.map(SimScalar::from_f32_lossy),
            interruptible_enter: self.interruptible_enter,
            interruptible_leave: self.interruptible_leave,
            glides_to_rest: self.glides_to_rest,
            collide_ticks: self.collide_ticks,
            leave_collide_ticks: self.leave_collide_ticks,
            footprint: self.footprint,
            footprint_ticks: self.footprint_ticks,
            auto_leave: self.auto_leave.map(|leave| sim_types::AutoLeaveSpec {
                range: SimScalar::from_f32_lossy(leave.range),
                ground: leave.ground,
                air: leave.air,
                structures: leave.structures,
            }),
            zone: self.zone.map(|zone| ModeZoneSpec {
                radius: SimScalar::from_f32_lossy(zone.radius),
                filter: zone.filter,
                leash: SimScalar::from_f32_lossy(zone.leash),
                reveal_radius: zone.reveal_radius.map(SimScalar::from_f32_lossy),
                sampling: zone.sampling,
                break_delay_ticks: zone.break_delay_ticks,
            }),
        })
    }
}

#[derive(Debug, Clone, Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "the authored form of `SplashSpec`'s independent facts, one field each"
)]
struct SplashSpecDef {
    /// The weapon's `AreaArray`: required, so a catalog written with the former three fixed
    /// radii fails to load.
    zones: Vec<SplashZoneDef>,
    /// The area's shape; a circle around the impact point when omitted, the engine default
    /// of a damage effect's `AreaArray` (see [`SplashShape::Circle`]).
    #[serde(default)]
    shape: SplashShapeDef,
    #[serde(default)]
    friendly_fire: bool,
    /// Whether the area is centred on the target's edge facing the attacker (see
    /// [`SplashSpec::offset_by_unit_radius`]); `false` when omitted.
    #[serde(default)]
    offset_by_unit_radius: bool,
    /// Where the area is centred (see [`SplashSpec::impact`]); on the target when omitted, the
    /// engine default.
    #[serde(default)]
    impact: SplashImpact,
    /// The target radius in world units below which the area opens (see
    /// [`SplashSpec::target_radius_below`]); always open when omitted.
    #[serde(default)]
    target_radius_below: Option<f32>,
    /// Which cliff levels the area reaches (see [`SplashSpec::cliff`]); the search point's
    /// level when omitted, the default of a `StarCraft` II damage effect.
    #[serde(default)]
    cliff: SplashCliff,
    /// Whether a target on another cliff level than the attacker is struck directly (see
    /// [`SplashSpec::strike_target_on_other_level`]); `false` when omitted.
    #[serde(default)]
    strike_target_on_other_level: bool,
    /// Whether a search strikes only units in the attacker's weapon range (see
    /// [`SplashSpec::requires_weapon_range`]); `false` when omitted.
    #[serde(default)]
    requires_weapon_range: bool,
}

/// An authored splash shape (see [`SplashShape`]).
#[derive(Debug, Clone, Default, Deserialize)]
enum SplashShapeDef {
    #[default]
    Circle,
    Line {
        origin: SplashLineOrigin,
        axis: SplashLineAxis,
        /// Signed distances in world units, one search point each.
        offsets: Vec<f32>,
        /// Ticks between successive searches; 0 (the default) lands them together.
        #[serde(default)]
        period_ticks: u16,
        /// How many of the offsets the line runs (see [`SplashLine::count`]); all when omitted.
        #[serde(default)]
        count: Option<u16>,
    },
    /// A frontal arc (see [`SplashArc`]).
    Arc {
        /// The arc's whole width in degrees, `0 < arc_deg <= 180` (`AreaArray` `Arc`).
        arc_deg: f32,
    },
}

impl SplashShapeDef {
    fn resolve(&self) -> SplashShape {
        match self {
            Self::Circle => SplashShape::Circle,
            Self::Line {
                origin,
                axis,
                offsets,
                period_ticks,
                count,
            } => SplashShape::Line(SplashLine {
                origin: *origin,
                axis: *axis,
                offsets: offsets
                    .iter()
                    .copied()
                    .map(SimScalar::from_f32_lossy)
                    .collect(),
                period_ticks: *period_ticks,
                count: *count,
            }),
            Self::Arc { arc_deg } => SplashShape::Arc(SplashArc {
                half_angle: binary_angle(arc_deg / 2.0),
            }),
        }
    }
}

/// One authored splash zone: a radius in world units and the fraction of the strike it deals.
#[derive(Debug, Clone, Deserialize)]
struct SplashZoneDef {
    radius: f32,
    fraction: f32,
}

/// A turret's idle behaviour as authored: `StarCraft` II's `Idle` value, with its `YawIdleRate`
/// in degrees per tick (Normal °/s × 1.4 ÷ 25). See [`TurretIdle`].
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub(crate) enum TurretIdleDef {
    /// `Hold`.
    Hold,
    /// `Reset`, at the given rate, `0 < rate <= 180`.
    Reset(f32),
    /// `ResetIfMoving`, at the given rate, `0 < rate <= 180`.
    ResetIfMoving(f32),
    /// `FollowMovement`, at the given rate, `0 < rate <= 180`.
    FollowMovement(f32),
    /// `Spin`, the given signed turn per tick, counter-clockwise when positive, `0 < |rate| <= 180`.
    Spin(f32),
}

impl TurretIdleDef {
    /// The rate the variant carries, in degrees per tick; `None` for `Hold`.
    pub(crate) const fn rate(self) -> Option<f32> {
        match self {
            Self::Hold => None,
            Self::Reset(rate)
            | Self::ResetIfMoving(rate)
            | Self::FollowMovement(rate)
            | Self::Spin(rate) => Some(rate),
        }
    }

    /// Converts a validated definition: rates to binary units per tick, a clockwise spin to its
    /// wrapped step.
    fn to_spec(self) -> TurretIdle {
        match self {
            Self::Hold => TurretIdle::Hold,
            Self::Reset(rate) => TurretIdle::Reset {
                rate: binary_angle(rate),
            },
            Self::ResetIfMoving(rate) => TurretIdle::ResetIfMoving {
                rate: binary_angle(rate),
            },
            Self::FollowMovement(rate) => TurretIdle::FollowMovement {
                rate: binary_angle(rate),
            },
            Self::Spin(rate) => {
                let magnitude = binary_angle(rate.abs()).raw();
                TurretIdle::Spin {
                    step: SimAngle::from_raw(if rate < 0.0 {
                        magnitude.wrapping_neg()
                    } else {
                        magnitude
                    }),
                }
            }
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent authored facts of one weapon (turret, turret lock, turret tracking, attack-order options, channel, suicide, melee)"
)]
struct WeaponSpecDef {
    name: String,
    visual_kind: WeaponVisualKind,
    target_flags: AttributeFlagsDef,
    /// Attributes the weapon strikes when ordered but never acquires by itself (5.0.14
    /// `AcquireFilters` exclusions beyond `TargetFilters`); omitted, none. A subset of
    /// `target_flags`, validated (plan `2026-12-07-autocast-toggle` A1, D-A1).
    #[serde(default = "AttributeFlagsDef::none")]
    pub(crate) acquire_excludes: AttributeFlagsDef,
    min_range: f32,
    max_range: f32,
    /// `RangeSlop`, world units beyond the engagement band at the release (see
    /// [`WeaponSpec::range_slop`]); required, so every row states it (plan
    /// `2026-12-13-sc2-ability-mode-and-slop-gaps` D-9), and at least zero.
    range_slop: f32,
    /// Engaged arc, a half angle in degrees: `Arc` ÷ 2 + `ArcSlop` of the `StarCraft` II weapon;
    /// 180 or more fires in every direction.
    firing_arc_deg: f32,
    /// Acquisition arc, a half angle in degrees: `Arc` ÷ 2 of the `StarCraft` II weapon, within
    /// which it starts on a target it is not engaged with; required, `0 <= acquire_arc_deg <=
    /// firing_arc_deg`.
    acquire_arc_deg: f32,
    has_turret: bool,
    /// Turret rate in degrees per tick: `0 < rate <= 180` on a turreted weapon, 0 otherwise.
    turret_turn_rate_deg_per_tick: f32,
    /// What the turret does with no target (`CTurret` `Idle` and `YawIdleRate`); required,
    /// `Hold` on a hull weapon.
    pub(crate) turret_idle: TurretIdleDef,
    /// Whether the unit may move while the weapon attacks (see
    /// [`WeaponSpec::allowed_movement`]). Omitted reads the engine default, `Stopped`.
    #[serde(default)]
    pub(crate) allowed_movement: AllowedMovement,
    /// Whether the weapon stops its unit without deceleration when it attacks, `StarCraft` II's
    /// `LegacyOptions NoDeceleration` (see [`WeaponSpec::stops_without_deceleration`]). Omitted
    /// reads the engine default, `false`.
    #[serde(default)]
    pub(crate) stops_without_deceleration: bool,
    /// Whether the weapon fires outside an attack order, the inverse of `StarCraft` II's
    /// `OnlyFireWhileInAttackOrder` (see [`WeaponSpec::fires_outside_attack_order`]). Omitted reads
    /// the engine default, `false`.
    #[serde(default)]
    pub(crate) fires_outside_attack_order: bool,
    /// Whether the weapon may work against a target other than its attack order's, the inverse
    /// of `StarCraft` II's `OnlyFireAtAttackOrderTarget` (see
    /// [`WeaponSpec::fires_at_other_targets`]). Omitted reads the engine default, `false`.
    #[serde(default)]
    pub(crate) fires_at_other_targets: bool,
    /// Whether the weapon's turret holds still while it fires, `StarCraft` II's
    /// `LockTurretWhileFiring` (see [`WeaponSpec::locks_turret_while_firing`]). Omitted reads the
    /// engine default, `false`; refused without `has_turret`.
    #[serde(default)]
    pub(crate) locks_turret_while_firing: bool,
    /// Whether the weapon's turret also aims at any enemy it reaches when the weapon leaves it
    /// free: 5.0.14's hidden `90mmCannonsFake`, or a weapon whose attack-order options are
    /// cleared while its movement gate blocks its fire (the Immortal's and the Colossus'; see
    /// [`WeaponSpec::turret_tracks_any_enemy`]). Omitted reads `false`; refused without
    /// `has_turret`.
    #[serde(default)]
    pub(crate) turret_tracks_any_enemy: bool,
    base_damage: f32,
    /// Bonus damage per strike against attributes: `(attribute, bonus)` pairs, at most one per
    /// attribute; required, `[]` for none, so a catalog written before the field fails to load.
    /// A pair of 0 is a bonus the weapon has, which only upgrades fill.
    attribute_bonuses: Vec<(Attribute, f32)>,
    attacks_count: u8,
    /// Ticks from the release to the first strike (see
    /// [`WeaponSpec::first_strike_delay_ticks`]). Omitted reads as 0, the engine default.
    #[serde(default)]
    first_strike_delay_ticks: u16,
    /// Ticks between consecutive strikes of one attack; required, 0 for a single strike or a
    /// volley that lands at once (see [`WeaponSpec::strike_interval_ticks`]).
    strike_interval_ticks: u16,
    /// The uneven gaps between strikes, in ticks (see [`WeaponSpec::uneven_strike_intervals`]).
    /// Omitted or empty reads as `None`: the strikes are spaced by `strike_interval_ticks`.
    #[serde(default)]
    pub(crate) uneven_strike_intervals_ticks: Vec<u16>,
    /// Greatest centre-to-centre distance at which a strike after the first lands. Omitted
    /// reads as `None`, the engine default: a strike effect carries no range validator unless
    /// its data adds one.
    #[serde(default)]
    followup_max_distance: Option<f32>,
    /// Whether the burst effect is channeled (see [`WeaponSpec::channeled`]). Omitted reads as
    /// `false`, the engine default: no `CEffectCreatePersistent` default sets the flag.
    #[serde(default)]
    channeled: bool,
    period_ticks: u16,
    damage_point_ticks: u16,
    backswing_ticks: u16,
    /// `(min, max)` random delay added to each attack's cycle, in ticks (`StarCraft` II
    /// `RandomDelayMin` and `RandomDelayMax`, Normal s × 25 ÷ 1.4); required, `(0.0, 0.0)` for
    /// none. `min <= max`, and `min` never takes the whole `period − damage point` cooldown.
    pub(crate) random_delay_ticks: (f32, f32),
    splash: Option<SplashSpecDef>,
    projectile_speed: Option<f32>,
    #[serde(default)]
    weapon_class: Option<String>,
    #[serde(default)]
    upgrade_bonus_per_level: f32,
    #[serde(default)]
    bonus_upgrade_per_level: f32,
    #[serde(default)]
    target_loss_behavior: ProjectileTargetLossBehavior,
    #[serde(default = "default_projectile_lifetime_ticks")]
    max_projectile_lifetime_ticks: u16,
    #[serde(default)]
    pub suicide_on_attack: bool,
    /// The strike dealt to a structure instead of this weapon's own (B-82). Absent is the
    /// engine default: structures take the weapon's usual strike.
    #[serde(default)]
    pub(crate) structure_strike: Option<StructureStrike>,
    /// Whether the weapon is melee (`StarCraft` II `Options Melee`, plan
    /// `2026-11-10-spellcaster-mechanics` D-14).
    #[serde(default)]
    pub(crate) melee: bool,
    /// What the weapon's damage shows of its attacker to the player it strikes (plan
    /// `2026-11-23-vision-and-detection` D-4); omitted, a snapshot.
    #[serde(default)]
    pub(crate) attack_visibility: AttackVisibility,
    /// What the weapon's missile re-checks in flight (plan `2026-11-24-weapon-validation` D-1);
    /// omitted, both checks, the engine default. Refused on an instant weapon unless default.
    #[serde(default)]
    pub(crate) missile_validation: MissileValidation,
    /// What the weapon's missile release shows of its attacker to the player whose unit it is
    /// aimed at (plan `2026-11-27-launch-and-spell-visibility` D-1); omitted, a snapshot, the
    /// engine default. Refused on an instant weapon unless default.
    #[serde(default)]
    pub(crate) launch_visibility: AttackVisibility,
    /// The movers the weapon's missile may fly, tried in order at the release (plan
    /// `2026-11-27-weapon-delivery` D-2); omitted, none: a constant `projectile_speed`. Refused
    /// on an instant weapon.
    #[serde(default)]
    pub(crate) missile_movers: Vec<MissileMoverDef>,
    /// The launch channel the weapon starts instead of striking (plan
    /// `2026-11-28-carrier-interceptors` D-4); omitted, none: the weapon strikes.
    #[serde(default)]
    pub(crate) magazine_launch: Option<MagazineLaunch>,
    /// The units the weapon's finishing missile creates (plan `2026-11-28-broodlings` D-4);
    /// omitted, none.
    #[serde(default)]
    pub(crate) impact_spawn: Option<ImpactSpawnDef>,
    /// The strafe the weapon's unit flies while it attacks (plan
    /// `2026-12-03-movement-work-on-solver` D-S1); omitted, none: the unit stands in range.
    #[serde(default)]
    pub(crate) strafe: Option<StrafeDef>,
    /// The bounce chain the weapon's missile starts where it lands (plan
    /// `2026-11-05-sc2-deviation-fixes` `WP8d`, B-20); omitted, none: the missile ends where it
    /// lands.
    #[serde(default)]
    pub(crate) bounce: Option<BounceDef>,
}

/// An authored bounce chain (plan `2026-11-05-sc2-deviation-fixes` `WP8d`): the search radius in
/// world units and each bounce's damage, converted to [`BounceSpec`] in fixed point
/// (`SimScalar::from_f32_lossy`, as every authored value). Unknown fields are refused; the
/// values and the weapon they sit on are validated on the loaded catalog.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BounceDef {
    /// Radius of each bounce's search around the landing point (`AreaArray Radius`).
    pub(crate) search_radius: f32,
    /// The bounces in order.
    pub(crate) steps: Vec<BounceStepDef>,
}

/// An authored bounce: its damage and its damage per upgrade level.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BounceStepDef {
    /// Damage of the bounce's strike (`Amount`).
    pub(crate) damage: f32,
    /// Damage gained per level of the weapon's class.
    pub(crate) upgrade_per_level: f32,
}

impl BounceDef {
    /// The chain in fixed point.
    fn to_spec(&self) -> BounceSpec {
        BounceSpec {
            search_radius: SimScalar::from_f32_lossy(self.search_radius),
            steps: self
                .steps
                .iter()
                .map(|step| BounceStep {
                    damage: SimScalar::from_f32_lossy(step.damage),
                    upgrade_per_level: SimScalar::from_f32_lossy(step.upgrade_per_level),
                })
                .collect(),
        }
    }
}

/// An authored strafe (plan `2026-12-03-movement-work-on-solver` D-S1): `StarCraft` II's
/// `CWeaponStrafe` loiter radii in world units, edge to edge, converted to [`StrafeSpec`] in
/// fixed point (`SimScalar::from_f32_lossy`, as every authored distance). Unknown fields are
/// refused; the radii's order and the unit's mover are validated on the loaded catalog.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StrafeDef {
    /// How far beyond the target a pass flies before it turns back (`LoiterRadius`).
    pub(crate) loiter_radius: f32,
    /// The edge separation at which an approaching pass fixes its exit (`LoiterInnerRadius`).
    pub(crate) loiter_inner_radius: f32,
}

impl StrafeDef {
    /// The strafe in fixed point.
    fn to_spec(self) -> StrafeSpec {
        StrafeSpec {
            loiter_radius: SimScalar::from_f32_lossy(self.loiter_radius),
            loiter_inner_radius: SimScalar::from_f32_lossy(self.loiter_inner_radius),
        }
    }
}

/// An authored impact spawn (plan `2026-11-28-broodlings` D-4): the created unit as a slug and
/// the search range in world units, resolved to [`ImpactSpawn`] once every unit of the file is
/// known. Unknown fields are refused.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ImpactSpawnDef {
    /// The created archetype's slug.
    pub(crate) unit: String,
    /// Units created per strike the missile carries.
    pub(crate) per_strike: u8,
    /// World units around the finish point searched for a valid place.
    pub(crate) search_range: f32,
    /// The timed life of each created unit, if any.
    #[serde(default)]
    pub(crate) timed_life: Option<TimedLifeSpec>,
    /// The first order of each created unit.
    pub(crate) order: SpawnOrder,
}

impl ImpactSpawnDef {
    /// The spawn with its unit resolved against the file's units and the search range in fixed
    /// point (`SimScalar::from_f32_lossy`, as every authored distance).
    ///
    /// # Errors
    /// [`SimCoreError::CatalogInvalidValue`] at `impact_spawn.unit` of the weapon `weapon` when
    /// the slug names no unit of the units file.
    fn resolve(
        &self,
        definition: &str,
        weapon: &str,
        unit_ids: &BTreeMap<String, UnitTypeId>,
    ) -> SimResult<ImpactSpawn> {
        let unit = *unit_ids
            .get(&self.unit)
            .ok_or_else(|| SimCoreError::CatalogInvalidValue {
                definition: definition.to_owned(),
                field: format!("{weapon}.impact_spawn.unit"),
                reason: "the spawned unit names no unit of the units file",
            })?;
        Ok(ImpactSpawn {
            unit,
            per_strike: self.per_strike,
            search_range: SimScalar::from_f32_lossy(self.search_range),
            timed_life: self.timed_life,
            order: self.order,
        })
    }
}

/// An authored death spawn (plan `2026-12-01-death-spawns-and-hangar-commands` D-1): the
/// created unit as a slug and the search range in world units, resolved to [`DeathSpawnSpec`]
/// once the units are known. A unit authors it under `capabilities`, a structure as a top-level
/// field; both read this form. Unknown fields are refused.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DeathSpawnSpecDef {
    /// The created archetype's slug.
    pub(crate) unit: String,
    /// Units created, 1 to 16.
    pub(crate) count: u8,
    /// Ticks from the death to the creation.
    pub(crate) delay_ticks: u16,
    /// World units around the death point searched for a valid place; 0 is no search.
    pub(crate) search_range: f32,
    /// The timed life of each created unit, if any.
    #[serde(default)]
    pub(crate) timed_life: Option<TimedLifeSpec>,
    /// Whether a unit that dies under construction leaves nothing.
    pub(crate) disabled_while_constructing: bool,
}

impl DeathSpawnSpecDef {
    /// The spawn with its unit resolved against `unit_ids` and the search range in fixed point
    /// (`SimScalar::from_f32_lossy`, as every authored distance).
    ///
    /// # Errors
    /// [`SimCoreError::CatalogInvalidValue`] at `capabilities.death_spawn.unit` of `definition`
    /// when the slug names no unit of `unit_ids`.
    fn resolve(
        &self,
        definition: &str,
        unit_ids: &BTreeMap<String, UnitTypeId>,
    ) -> SimResult<DeathSpawnSpec> {
        let unit = *unit_ids
            .get(&self.unit)
            .ok_or_else(|| SimCoreError::CatalogInvalidValue {
                definition: definition.to_owned(),
                field: "capabilities.death_spawn.unit".to_owned(),
                reason: "the spawned unit names no unit of the catalog",
            })?;
        Ok(DeathSpawnSpec {
            unit,
            count: self.count,
            delay_ticks: self.delay_ticks,
            search_range: SimScalar::from_f32_lossy(self.search_range),
            timed_life: self.timed_life,
            disabled_while_constructing: self.disabled_while_constructing,
        })
    }
}

/// An authored missile mover (`StarCraft` II `CEffectLaunchMissile` `Movers` entry, plan
/// `2026-11-27-weapon-delivery` D-2), in world units and ticks, converted to
/// [`sim_types::MissileMover`] once at load. Unknown fields are refused, so a misspelt or stale
/// field (`ends_after`) is an error, not a silent default (plan `2026-11-28-missile-movers-b52`
/// D-2).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MissileMoverDef {
    /// Greatest edge-to-edge distance at the release that chooses this mover (`IfRangeLTE`);
    /// `None` admits any distance, only on the last mover.
    pub(crate) up_to_range: Option<f32>,
    /// The mover's speed phases, in order.
    pub(crate) phases: Vec<MissilePhaseDef>,
}

/// An authored speed phase of a missile mover (`MotionPhases`): world units per tick and per
/// tick squared, its end in world units. Unknown fields are refused.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MissilePhaseDef {
    /// Start speed (`Speed`); `None` carries the speed in.
    pub(crate) speed: Option<f32>,
    /// Change of speed per tick (`Acceleration`).
    pub(crate) acceleration: f32,
    /// Greatest speed (`MaxSpeed`).
    pub(crate) max_speed: f32,
    /// Where the next phase starts (`Outro`); `None` on the last phase.
    pub(crate) ends: Option<PhaseEndDef>,
    /// The straight line the phase flies (`Throw`, plan `2026-11-27-missile-throws-and-escorts`
    /// D-1); omitted, none: the phase is guidance.
    #[serde(default)]
    pub(crate) throw: Option<ThrowDef>,
    /// Greatest turn of a guidance phase per tick, degrees (`YawPitchRoll × 0.056`); omitted,
    /// none: the phase re-aims at the target every tick.
    #[serde(default)]
    pub(crate) turn_rate: Option<f32>,
}

/// An authored throw (plan `2026-11-27-missile-throws-and-escorts` D-1): `StarCraft` II's
/// `ThrowVector` in the missile's local axes (−y forward, +z up; it need not be normalized), its
/// bands in degrees and its gravity in world units per tick squared (`Gravity × 0.003136`),
/// resolved to [`sim_types::ThrowSpec`] once at load in fixed point. Unknown fields are refused.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ThrowDef {
    /// `ThrowVector` as `(x, y, z)`.
    pub(crate) vector: (f32, f32, f32),
    /// `ThrowBandYaw`'s magnitudes; omitted, none.
    #[serde(default)]
    pub(crate) yaw_band: Option<AngleBandDef>,
    /// `ThrowBandPitch`'s magnitudes; omitted, none.
    #[serde(default)]
    pub(crate) pitch_band: Option<AngleBandDef>,
    /// `Gravity`, world units per tick squared; omitted, zero. Presentation only.
    #[serde(default)]
    pub(crate) gravity: f32,
}

/// An authored angle band, degrees: magnitudes from `inner` to `outer`, either side.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AngleBandDef {
    /// Smallest magnitude, degrees, above zero.
    pub(crate) inner: f32,
    /// Largest magnitude, degrees, at least `inner` and at most 90.
    pub(crate) outer: f32,
}

/// Degrees in fixed point as a binary angle, rounded to the nearest unit (`65536 / 360` per
/// degree): the authored decimal is converted once by `SimScalar::from_f32_lossy`, as every
/// catalog value, and the rest is fixed-point arithmetic. Validation keeps the value in
/// `[0, 360)`.
fn angle_from_degrees(degrees: f32) -> SimAngle {
    let units = SimScalar::from_f32_lossy(degrees) * SimScalar::from_i32(65_536)
        / SimScalar::from_i32(360)
        + SimScalar::HALF;
    SimAngle::from_raw(u16::try_from(units.saturating_to_u32()).unwrap_or(u16::MAX))
}

impl AngleBandDef {
    /// The band in binary angles.
    fn to_spec(self) -> AngleBand {
        AngleBand {
            inner: angle_from_degrees(self.inner),
            outer: angle_from_degrees(self.outer),
        }
    }
}

impl ThrowDef {
    /// The throw in fixed point (plan `2026-11-27-missile-throws-and-escorts` D-1): the yaw is
    /// `atan2(x, −y)`, the elevation `atan2(z, √(x² + y²))`, the horizontal share and rise its
    /// LUT cosine and sine; never `f64` trigonometry, whose results differ between platforms.
    fn to_spec(self) -> ThrowSpec {
        let (x, y, z) = (
            SimScalar::from_f32_lossy(self.vector.0),
            SimScalar::from_f32_lossy(self.vector.1),
            SimScalar::from_f32_lossy(self.vector.2),
        );
        let elevation = SimAngle::atan2(z, SimVec2::new(x, y).length());
        ThrowSpec {
            yaw: SimAngle::atan2(x, -y),
            horizontal: elevation.cos(),
            yaw_band: self.yaw_band.map(AngleBandDef::to_spec),
            pitch_band: self.pitch_band.map(AngleBandDef::to_spec),
            rise: elevation.sin(),
            gravity: SimScalar::from_f32_lossy(self.gravity),
        }
    }
}

/// An authored phase end (plan `2026-11-28-missile-movers-b52` D-2), world units, converted to
/// [`sim_types::PhaseEnd`] once at load: `Flown(x)` after a path flown since the release (a
/// positive `Outro`, its midpoint), `Remaining(x)` once at most `x` is left to the impact (a
/// negative `Outro`, its magnitude).
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub(crate) enum PhaseEndDef {
    /// Path flown since the release.
    Flown(f32),
    /// Path left to the impact.
    Remaining(f32),
}

impl PhaseEndDef {
    /// The end's distance, whichever its reference.
    pub(crate) const fn distance(self) -> f32 {
        match self {
            Self::Flown(distance) | Self::Remaining(distance) => distance,
        }
    }

    /// The end in fixed point (`SimScalar::from_f32_lossy`, as every authored distance).
    fn to_spec(self) -> PhaseEnd {
        match self {
            Self::Flown(distance) => PhaseEnd::Flown(SimScalar::from_f32_lossy(distance)),
            Self::Remaining(distance) => PhaseEnd::Remaining(SimScalar::from_f32_lossy(distance)),
        }
    }
}

impl MissileMoverDef {
    /// The mover in fixed point (`SimScalar::from_f32_lossy`, as every authored distance).
    fn to_spec(&self) -> MissileMover {
        MissileMover {
            up_to_range: self.up_to_range.map(SimScalar::from_f32_lossy),
            phases: self
                .phases
                .iter()
                .map(|phase| MissilePhase {
                    speed: phase.speed.map(SimScalar::from_f32_lossy),
                    acceleration: SimScalar::from_f32_lossy(phase.acceleration),
                    max_speed: SimScalar::from_f32_lossy(phase.max_speed),
                    ends: phase.ends.map(PhaseEndDef::to_spec),
                    throw: phase.throw.map(ThrowDef::to_spec),
                    turn_rate: phase.turn_rate.map(angle_from_degrees),
                })
                .collect(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent authored facts about one archetype, each read by a different mechanism"
)]
struct UnitArchetypeDef {
    slug: String,
    unit_type_id: u16,
    faction: String,
    display_name: String,
    lore: String,
    sc2_analogue: String,
    showcase_hero: bool,
    showcase_order: Option<u8>,
    shape: ShapeKind,
    silhouette: SilhouetteClass,
    mover_type: MoverType,
    attributes: AttributeFlagsDef,
    max_hp: f32,
    max_shields: f32,
    max_energy: f32,
    /// Energy a new entity starts with (`EnergyStart`), `0 ≤ start_energy ≤ max_energy`.
    /// Required, so a catalog written before the field fails to load.
    start_energy: f32,
    life_armor: f32,
    shield_armor: f32,
    hp_regen_per_tick: f32,
    /// Ticks without damage before life regenerates; omitted reads as 0 (no delay), and it must
    /// be 0 when `hp_regen_per_tick` is zero (checked by validation, which names the field).
    #[serde(default)]
    hp_regen_delay_ticks: u16,
    shield_regen_per_tick: f32,
    /// Ticks without damage before shields regenerate; required exactly when `max_shields > 0`
    /// (checked by validation, which names the field when it is missing).
    #[serde(default)]
    shield_regen_delay_ticks: Option<u16>,
    energy_regen_per_tick: f32,
    max_speed: f32,
    acceleration: f32,
    deceleration: f32,
    /// Hull rate in degrees per tick, `0 < rate <= 180`. It has no default, so a catalog that
    /// still uses the old name `turn_rate_deg` fails to load naming this field.
    turn_rate_deg_per_tick: f32,
    /// Whether the hull must face a step before the unit takes it (`CUnit` flag
    /// `TurnBeforeMove`); omitted reads as `false`. Validation requires a unit that moves and a
    /// hull rate that faces a reversal within the stall repath window.
    #[serde(default)]
    turn_before_move: bool,
    /// Hull rate in degrees per tick while the unit does not translate, `0 < rate <= 180`;
    /// omitted means equal to `turn_rate_deg_per_tick` (`StationaryTurningRate`).
    #[serde(default)]
    stationary_turn_rate_deg_per_tick: Option<f32>,
    collision_radius: f32,
    /// Radius the bubble is drawn and clicked at, world units, for a body too small to see at its
    /// `collision_radius`; omitted means equal to it. Presentation only. Validation requires it
    /// finite and above `collision_radius`.
    #[serde(default)]
    look_radius: Option<f32>,
    /// Radius against terrain and structures in world units (`StarCraft` II `InnerRadius`), for a
    /// ground body whose 5.0.14 value is below its `Radius`; omitted means equal to
    /// `collision_radius`. Validation requires it finite, strictly positive, strictly below
    /// `collision_radius` and on a ground mover (plan `2026-11-18-inner-radius` D-1, D-2).
    #[serde(default)]
    terrain_radius: Option<f32>,
    /// The friction-circle bound of the unit's own motion, world units per tick squared
    /// (5.0.14 `LateralAcceleration`; plan `2026-12-19-lateral-acceleration-and-separation`
    /// D-1, D-2); omitted means unbounded (5.0.14 leaves it unset). Validation requires it
    /// finite and strictly positive when present.
    #[serde(default)]
    lateral_acceleration: Option<f32>,
    separation_radius: f32,
    push_priority: u8,
    sight_radius: f32,
    scan_range: f32,
    /// `AttackTargetPriority`; required, so a catalog written before the field fails to load.
    attack_target_priority: u8,
    /// `AlwaysThreatens`; omitted reads as `false`, the engine default (the flag is off).
    #[serde(default)]
    always_a_threat: bool,
    /// `DefaultAcquireLevel`; omitted reads as `Offensive`, the engine default.
    #[serde(default)]
    acquire_level: AcquireLevel,
    /// The primary weapon slot; required. Validation checks that a named slot is armed and
    /// that the archetype has the other slot too.
    primary_weapon: PrimaryWeapon,
    /// `AcquirePrioritization`; required.
    acquire_tie_break: AcquireTieBreak,
    mineral_cost: u32,
    gas_cost: u32,
    /// Authored as whole or half units (`1`, `0.5`); refused at load naming this row and
    /// field (plan `2026-12-05-half-unit-supply` D-2).
    supply_cost: AuthoredSupply,
    supply_provided: AuthoredSupply,
    /// `CargoSize`; required, so a catalog written before the field fails to load.
    cargo_size: u32,
    build_time_ticks: u32,
    #[serde(default)]
    ground_weapon: Option<WeaponSpecDef>,
    #[serde(default)]
    air_weapon: Option<WeaponSpecDef>,
    #[serde(default)]
    weapon: Option<WeaponSpecDef>,
    /// Detection radius in world units; omitted for a unit that detects nothing.
    #[serde(default)]
    detection_radius: Option<f32>,
    /// Whether the unit type is cloaked for its whole life (plan
    /// `2026-12-09-permanent-cloak-and-thor-modes` D-1); omitted, `false`.
    #[serde(default)]
    permanently_cloaked: bool,
    #[serde(default)]
    capabilities: CapabilitiesDef,
    #[serde(default)]
    abilities: Vec<AbilitySpec>,
    #[serde(default)]
    veo_prompts: BTreeMap<AnimState, String>,
    #[serde(default)]
    requires_structures: Vec<String>,
    #[serde(default)]
    trains_units: Vec<String>,
    #[serde(default)]
    researches_upgrades: Vec<String>,
    #[serde(default)]
    armor_class: Option<String>,
    #[serde(default)]
    modes: Vec<UnitModeSpecDef>,
    #[serde(default)]
    effects: ArchetypeEffects,
    /// Presentation (plan `2026-11-28-raised-bubble-mist-pillar` D-1): raised bubble and mist
    /// pillar look; `None` when omitted.
    #[serde(default)]
    raised_body: Option<RaisedBody>,
    /// The default stance's orders, authored only where the 5.0.14 unit type breaks the derived
    /// rule (plan `2026-11-24-attack-orders` D-1); omitted derives them.
    #[serde(default)]
    default_stance_orders: Option<StanceOrders>,
    /// The default stance's collision class name (plan `2026-11-25-collision-classes` D-2);
    /// omitted leaves the class to the movement layer.
    #[serde(default)]
    collision_class: Option<String>,
    /// Whether a player can select the unit (plan `2026-11-28-carrier-interceptors` D-8);
    /// omitted, `true`.
    #[serde(default = "player_facing_default")]
    selectable: bool,
    /// Whether the unit can be the target of a player's order (D-8); omitted, `true`.
    #[serde(default = "player_facing_default")]
    order_targetable: bool,
    /// Factor on speed on creep (5.0.14 `SpeedMultiplierCreep`, plan `2026-12-02-creep` D-7);
    /// omitted, 1. Validation requires at least 1.
    #[serde(default = "creep_speed_default")]
    creep_speed_multiplier: SimScalar,
    /// Whether the unit comes into being only by a morph (plan
    /// `2026-12-02-morphs-larva-warpin-power` D-3); omitted, `false`.
    #[serde(default)]
    morph_only: bool,
    /// Whether the unit comes into being only by a merge (plan
    /// `2026-12-15-hellbat-archon-battlecruiser` D-3); omitted, `false`.
    #[serde(default)]
    merge_only: bool,
}

/// Converts authored degrees in `0..=180` to binary angle units (65 536 per turn).
///
/// Binary units = round(degrees × 65 536 ÷ 360), halves up, so a value authored with two
/// decimals keeps its precision (55.99° is 10 193 units, 20.16° is 3 670, 11.25° is 2 048).
/// Hull and turret rates (degrees per tick) and firing half angles share this conversion.
/// Callers pass values validation has bounded to `0..=180`, so the result lies in
/// `0..=32768` and 180 is exactly half a turn.
/// The authored supply amount of row `definition`'s field `field`, or its refusal naming both
/// (plan `2026-12-05-half-unit-supply` D-2).
fn resolve_supply(definition: &str, field: &str, authored: AuthoredSupply) -> SimResult<Supply> {
    authored
        .resolve()
        .map_err(|refusal| SimCoreError::CatalogInvalidValue {
            definition: definition.to_owned(),
            field: field.to_owned(),
            reason: refusal.reason(),
        })
}

fn binary_angle(degrees: f32) -> SimAngle {
    let units = (f64::from(degrees) * 65_536.0 / 360.0).round();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "validated to 0 <= degrees <= 180, so the rounded value lies in 0..=32768"
    )]
    SimAngle::from_raw(units as u16)
}

impl UnitArchetypeDef {
    /// Converts an authored firing arc, a half angle in degrees, to the maximum aim deviation in
    /// binary angle units.
    ///
    /// `is_within_firing_arc` compares the shortest angular difference, which never exceeds 180
    /// degrees, so any arc of 180 degrees or more is unrestricted. Binary angles wrap at 360
    /// degrees, so an authored 360 must not wrap to an arc of zero: the strictest possible value
    /// rather than the most permissive. Smaller arcs round to the nearest binary unit
    /// ([`binary_angle`]), so the reference's 11.25° stays exact.
    fn firing_half_angle(degrees: f32) -> SimAngle {
        if degrees >= 180.0 {
            SimAngle::DEG_180
        } else {
            binary_angle(degrees)
        }
    }

    /// The uneven strike gaps `w` authors (plan `2026-12-09-permanent-cloak-and-thor-modes` D-3):
    /// `None` for none, a field refusal for more than [`sim_types::MAX_UNEVEN_STRIKE_GAPS`]
    /// (validation refuses that too, and every other malformed list).
    fn uneven_gaps(w: &WeaponSpecDef, definition: &str) -> SimResult<Option<StrikeIntervals>> {
        if w.uneven_strike_intervals_ticks.is_empty() {
            return Ok(None);
        }
        StrikeIntervals::from_ticks(&w.uneven_strike_intervals_ticks)
            .map(Some)
            .ok_or_else(|| {
                validation::invalid(
                    definition,
                    &format!("{}.uneven_strike_intervals_ticks", w.name),
                    "at most MAX_UNEVEN_STRIKE_GAPS (7) gaps",
                )
            })
    }

    /// Converts an authored weapon of the definition `definition`, resolving its class slug and
    /// its impact spawn's unit slug against `unit_ids`, the units of the file (empty for a
    /// structure, whose weapons create nothing).
    fn convert_weapon(
        w: WeaponSpecDef,
        factions: &FactionCatalog,
        definition: &str,
        unit_ids: &BTreeMap<String, UnitTypeId>,
    ) -> SimResult<WeaponSpec> {
        let weapon_class = w
            .weapon_class
            .as_deref()
            .map(|slug| factions.resolve_weapon_class(definition, slug))
            .transpose()?;
        let impact_spawn = w
            .impact_spawn
            .as_ref()
            .map(|spawn| spawn.resolve(definition, &w.name, unit_ids))
            .transpose()?;
        let uneven_strike_intervals = Self::uneven_gaps(&w, definition)?;
        Ok(WeaponSpec {
            name: w.name,
            // Set when the archetype is registered (plan
            // `2026-12-10-weapon-and-ability-range-upgrades` D-2, `assign_weapon_keys`).
            key: WeaponKey::default(),
            visual_kind: w.visual_kind,
            target_flags: w.target_flags.into_flags(),
            acquire_excludes: w.acquire_excludes.into_flags(),
            min_range: SimScalar::from_f32_lossy(w.min_range),
            max_range: SimScalar::from_f32_lossy(w.max_range),
            range_slop: SimScalar::from_f32_lossy(w.range_slop),
            firing_arc: Self::firing_half_angle(w.firing_arc_deg),
            acquire_arc: Self::firing_half_angle(w.acquire_arc_deg),
            has_turret: w.has_turret,
            // A hull-mounted weapon turns with the hull; its rate is never read for turning.
            turret_turn_rate: if w.has_turret {
                binary_angle(w.turret_turn_rate_deg_per_tick)
            } else {
                SimAngle::PI
            },
            turret_idle: w.turret_idle.to_spec(),
            allowed_movement: w.allowed_movement,
            stops_without_deceleration: w.stops_without_deceleration,
            fires_outside_attack_order: w.fires_outside_attack_order,
            fires_at_other_targets: w.fires_at_other_targets,
            locks_turret_while_firing: w.locks_turret_while_firing,
            turret_tracks_any_enemy: w.turret_tracks_any_enemy,
            base_damage: SimScalar::from_f32_lossy(w.base_damage),
            attribute_bonuses: w.attribute_bonuses.iter().fold(
                AttributeBonuses::NONE,
                |bonuses, &(attribute, bonus)| {
                    bonuses.with(attribute, SimScalar::from_f32_lossy(bonus))
                },
            ),
            attacks_count: w.attacks_count,
            first_strike_delay_ticks: w.first_strike_delay_ticks,
            strike_interval_ticks: w.strike_interval_ticks,
            uneven_strike_intervals,
            followup_max_distance: w.followup_max_distance.map(SimScalar::from_f32_lossy),
            channeled: w.channeled,
            period_ticks: w.period_ticks,
            damage_point_ticks: w.damage_point_ticks,
            backswing_ticks: w.backswing_ticks,
            random_delay_min: SimScalar::from_f32_lossy(w.random_delay_ticks.0),
            random_delay_max: SimScalar::from_f32_lossy(w.random_delay_ticks.1),
            splash: w.splash.map(|s| SplashSpec {
                zones: s
                    .zones
                    .iter()
                    .map(|zone| SplashZone {
                        radius: SimScalar::from_f32_lossy(zone.radius),
                        fraction: SimScalar::from_f32_lossy(zone.fraction),
                    })
                    .collect(),
                shape: s.shape.resolve(),
                friendly_fire: s.friendly_fire,
                offset_by_unit_radius: s.offset_by_unit_radius,
                impact: s.impact,
                target_radius_below: s.target_radius_below.map(SimScalar::from_f32_lossy),
                cliff: s.cliff,
                strike_target_on_other_level: s.strike_target_on_other_level,
                requires_weapon_range: s.requires_weapon_range,
            }),
            projectile_speed: w.projectile_speed.map(SimScalar::from_f32_lossy),
            weapon_class,
            upgrade_bonus_per_level: SimScalar::from_f32_lossy(w.upgrade_bonus_per_level),
            bonus_upgrade_per_level: SimScalar::from_f32_lossy(w.bonus_upgrade_per_level),
            target_loss_behavior: w.target_loss_behavior,
            max_projectile_lifetime_ticks: w.max_projectile_lifetime_ticks,
            suicide_on_attack: w.suicide_on_attack,
            structure_strike: w.structure_strike,
            melee: w.melee,
            attack_visibility: w.attack_visibility,
            missile_validation: w.missile_validation,
            launch_visibility: w.launch_visibility,
            missile_movers: w
                .missile_movers
                .iter()
                .map(MissileMoverDef::to_spec)
                .collect(),
            magazine_launch: w.magazine_launch,
            impact_spawn,
            strafe: w.strafe.map(StrafeDef::to_spec),
            bounce: w.bounce.as_ref().map(BounceDef::to_spec),
        })
    }

    /// The authored hull turn rate (`turn_rate_deg_per_tick`) in binary angle units per tick.
    fn turn_rate(&self) -> SimAngle {
        binary_angle(self.turn_rate_deg_per_tick)
    }

    /// The authored stationary hull rate in degrees per tick: the hull rate when omitted.
    fn stationary_turn_rate_deg_per_tick(&self) -> f32 {
        self.stationary_turn_rate_deg_per_tick
            .unwrap_or(self.turn_rate_deg_per_tick)
    }

    /// The capability bundle, abilities and modes of this definition.
    ///
    /// Abilities and modes authored under `capabilities` take precedence over the legacy
    /// top-level lists. Mode weapon overrides resolve their class against `factions`.
    fn capabilities(
        &mut self,
        factions: &FactionCatalog,
        classes: &CollisionClassTable,
        unit_ids: &BTreeMap<String, UnitTypeId>,
    ) -> SimResult<(ArchetypeCapabilities, Vec<AbilitySpec>, Vec<UnitModeSpec>)> {
        let authored = std::mem::take(&mut self.capabilities);
        let hangar = authored
            .hangar
            .as_ref()
            .map(|hangar| hangar.resolve(&self.slug, unit_ids))
            .transpose()?;
        let death_spawn = authored
            .death_spawn
            .as_ref()
            .map(|spawn| spawn.resolve(&self.slug, unit_ids))
            .transpose()?;
        let overclock = authored.overclock.map(|o| OverclockSpec {
            hp_cost: SimScalar::from_f32_lossy(o.hp_cost),
            duration_ticks: o.duration_ticks,
            speed_multiplier: SimScalar::from_f32_lossy(o.speed_multiplier),
            attack_rate_multiplier: SimScalar::from_f32_lossy(o.attack_rate_multiplier),
        });
        let harvester = authored.harvester.map(|h| HarvesterSpec {
            acquire_radius: SimScalar::from_f32_lossy(h.acquire_radius),
            acquires: ResourceKindSet::of(&h.acquires),
        });
        let barrier = authored.barrier.map(|b| BarrierSpec {
            absorb_limit: SimScalar::from_f32_lossy(b.absorb_limit),
            duration_ticks: b.duration_ticks,
            cooldown_ticks: b.cooldown_ticks,
            disabled_by_statuses: b.disabled_by_statuses,
        });
        let attack_dash = authored.attack_dash.map(|d| AttackDashSpec {
            speed_multiplier: SimScalar::from_f32_lossy(d.speed_multiplier),
            duration_ticks: d.duration_ticks,
            cooldown_ticks: d.cooldown_ticks,
            min_gap: SimScalar::from_f32_lossy(d.min_gap),
            max_distance: SimScalar::from_f32_lossy(d.max_distance),
        });
        let abilities = if authored.abilities.is_empty() {
            std::mem::take(&mut self.abilities)
        } else {
            authored.abilities
        };
        let authored_modes = if authored.modes.is_empty() {
            std::mem::take(&mut self.modes)
        } else {
            authored.modes
        };
        let modes = authored_modes
            .into_iter()
            .map(|mode| {
                mode.into_mode_spec(
                    factions,
                    classes,
                    (&self.slug, self.collision_radius),
                    unit_ids,
                )
            })
            .collect::<SimResult<Vec<_>>>()?;
        let capabilities = ArchetypeCapabilities {
            overclock,
            harvester,
            barrier,
            attack_dash,
            auto_rally: None,
            is_resource_dropoff: authored.is_resource_dropoff,
            is_gas_extractor: false,
            hides_harvesters: false,
            ignored_for_defeat: false,
            builder: authored.builder,
            transport: authored
                .transport
                .map(|spec| spec.into_spec(&self.slug, unit_ids, factions, None))
                .transpose()?,
            abilities: abilities.clone(),
            modes: modes.clone(),
            hangar,
            strike_magazine: authored.strike_magazine,
            death_spawn,
            creep_source: None,
            creep_generation: authored.creep_generation,
            off_creep_damage: None,
            morphs: authored.morphs,
            merge: authored.merge,
            power_sources: Vec::new(),
            power_user: None,
            warp_train: None,
            larva: None,
            larva_body: authored.larva_body,
            morph_orders_only: authored.morph_orders_only,
            autocasts: authored.autocasts,
            innate_statuses: authored.innate_statuses,
            cliff_traversal: authored.cliff_traversal,
            detonation: authored.detonation,
        };
        Ok((capabilities, abilities, modes))
    }

    /// Takes and converts the authored weapon, ground weapon and air weapon, in that order; the
    /// ground weapon falls back to the weapon.
    fn take_weapons(
        &mut self,
        factions: &FactionCatalog,
        unit_ids: &BTreeMap<String, UnitTypeId>,
    ) -> SimResult<(Option<WeaponSpec>, Option<WeaponSpec>, Option<WeaponSpec>)> {
        let convert = |weapon: Option<WeaponSpecDef>| {
            weapon
                .map(|w| Self::convert_weapon(w, factions, &self.slug, unit_ids))
                .transpose()
        };
        let weapon = convert(self.weapon.take())?;
        let ground_weapon = convert(self.ground_weapon.take())?.or_else(|| weapon.clone());
        let air_weapon = convert(self.air_weapon.take())?;
        Ok((weapon, ground_weapon, air_weapon))
    }

    /// The plane and motion of this definition's default stance, resolved to fixed point and
    /// binary angles (plan `2026-12-08-liberator-defender-viking-landing` D-7); the terrain radius
    /// defaults to the collision radius.
    fn default_locomotion(&self) -> StanceLocomotion {
        StanceLocomotion {
            mover_type: self.mover_type,
            max_speed: SimScalar::from_f32_lossy(self.max_speed),
            acceleration: SimScalar::from_f32_lossy(self.acceleration),
            deceleration: SimScalar::from_f32_lossy(self.deceleration),
            turn_rate: self.turn_rate(),
            stationary_turn_rate: binary_angle(self.stationary_turn_rate_deg_per_tick()),
            turn_before_move: self.turn_before_move,
            terrain_radius: SimScalar::from_f32_lossy(
                self.terrain_radius.unwrap_or(self.collision_radius),
            ),
            lateral_acceleration: self.lateral_acceleration.map(SimScalar::from_f32_lossy),
        }
    }

    /// Converts this definition, resolving its faction, armor class and weapon classes against
    /// `factions`, and checks its builder spec (plan `2026-12-10-faction-construction` D-1).
    fn into_archetype(
        mut self,
        factions: &FactionCatalog,
        classes: &CollisionClassTable,
        unit_ids: &BTreeMap<String, UnitTypeId>,
    ) -> SimResult<UnitArchetype> {
        let faction = factions.resolve_faction(&self.slug, &self.faction)?;
        let armor_class = self
            .armor_class
            .as_deref()
            .map(|slug| factions.resolve_armor_class(&self.slug, slug))
            .transpose()?;
        let (capabilities, abilities, modes) = self.capabilities(factions, classes, unit_ids)?;
        let collision_class = classes.resolve_authored(
            &self.slug,
            "collision_class",
            self.collision_class.as_deref(),
        )?;
        let (weapon, ground_weapon, air_weapon) = self.take_weapons(factions, unit_ids)?;
        let veo_prompts = std::mem::take(&mut self.veo_prompts)
            .into_iter()
            .map(|(state, prompt)| (format!("{state:?}"), prompt))
            .collect();
        let default_locomotion = self.default_locomotion();
        let supply_cost = resolve_supply(&self.slug, "supply_cost", self.supply_cost)?;
        let supply_provided = resolve_supply(&self.slug, "supply_provided", self.supply_provided)?;

        let archetype = UnitArchetype {
            unit_type_id: UnitTypeId(self.unit_type_id),
            name: self.slug.clone(),
            slug: self.slug,
            faction,
            display_name: self.display_name,
            lore_description: self.lore,
            sc2_inspiration: Some(self.sc2_analogue),
            showcase_hero: self.showcase_hero,
            showcase_order: self.showcase_order,
            overclock: capabilities.overclock,
            harvester: capabilities.harvester,
            is_resource_dropoff: capabilities.is_resource_dropoff,
            capabilities,
            veo_prompts,
            shape: self.shape,
            silhouette: self.silhouette,
            default_locomotion,
            attributes: self.attributes.into_flags(),
            max_hp: SimScalar::from_f32_lossy(self.max_hp),
            max_shields: SimScalar::from_f32_lossy(self.max_shields),
            max_energy: SimScalar::from_f32_lossy(self.max_energy),
            start_energy: SimScalar::from_f32_lossy(self.start_energy),
            life_armor: SimScalar::from_f32_lossy(self.life_armor),
            shield_armor: SimScalar::from_f32_lossy(self.shield_armor),
            hp_regen_per_tick: SimScalar::from_f32_lossy(self.hp_regen_per_tick),
            hp_regen_delay_ticks: self.hp_regen_delay_ticks,
            shield_regen_per_tick: SimScalar::from_f32_lossy(self.shield_regen_per_tick),
            shield_regen_delay_ticks: self.shield_regen_delay_ticks,
            energy_regen_per_tick: SimScalar::from_f32_lossy(self.energy_regen_per_tick),
            collision_radius: SimScalar::from_f32_lossy(self.collision_radius),
            look_radius: self.look_radius.map(SimScalar::from_f32_lossy),
            separation_radius: SimScalar::from_f32_lossy(self.separation_radius),
            push_priority: self.push_priority,
            sight_radius: SimScalar::from_f32_lossy(self.sight_radius),
            scan_range: SimScalar::from_f32_lossy(self.scan_range),
            attack_target_priority: self.attack_target_priority,
            always_a_threat: self.always_a_threat,
            acquire_level: self.acquire_level,
            primary_weapon: self.primary_weapon,
            acquire_tie_break: self.acquire_tie_break,
            mineral_cost: self.mineral_cost,
            gas_cost: self.gas_cost,
            supply_cost,
            supply_provided,
            cargo_size: self.cargo_size,
            build_time_ticks: self.build_time_ticks,
            ground_weapon,
            air_weapon,
            weapon,
            detection_radius: self.detection_radius.map(SimScalar::from_f32_lossy),
            permanently_cloaked: self.permanently_cloaked,
            abilities,
            requires_structures: self.requires_structures,
            trains_units: self.trains_units,
            // Units carry no rally ability: only structures are authored with one.
            rally: None,
            researches_upgrades: self.researches_upgrades,
            armor_class,
            modes,
            effects: self.effects,
            raised_body: self.raised_body,
            placement_excludes: PlacementFlags::empty(),
            placement_requires: PlacementFlags::empty(),
            creep_speed_multiplier: self.creep_speed_multiplier,
            placed_by_ability: false,
            not_offered: false,
            foundation: FoundationSpec::default(),
            default_stance_orders: self.default_stance_orders,
            collision_class,
            selectable: self.selectable,
            morph_only: self.morph_only,
            merge_only: self.merge_only,
            order_targetable: self.order_targetable,
        };
        // Plan `2026-12-10-faction-construction` D-1: a units-only parse refuses a bad builder
        // spec too, not only the complete catalog's pass.
        archetype.validate_builder()?;
        Ok(archetype)
    }
}

/// A structure's authored footprint shape (plan `2026-11-18-contour-footprints` D-2), in world
/// units: half the box's width and height, and how far each corner is cut along each side.
#[derive(Debug, Clone, Copy, Deserialize)]
struct FootprintShapeDef {
    /// Half the shape's east-west extent, world units.
    half_width: f64,
    /// Half the shape's north-south extent, world units.
    half_height: f64,
    /// How far each corner is cut along each of its sides, world units.
    chamfer: f64,
}

impl FootprintShapeDef {
    /// The shape in quarter cells. The loader has checked that every value is a finite multiple
    /// of 1/4 in range, so the conversion is exact.
    fn resolve(self) -> FootprintShape {
        // A quarter cell is 2^30 raw units.
        let quarters =
            |value: f64| u16::try_from(SimScalar::from_num(value).raw() >> 30).unwrap_or(u16::MAX);
        FootprintShape::Box {
            half_width_q: quarters(self.half_width),
            half_height_q: quarters(self.half_height),
            chamfer_q: quarters(self.chamfer),
        }
    }
}

/// Tracks whether an authored structure illegally includes a `raised_body` key (`Some` or `None`).
#[derive(Debug, Clone, Default)]
pub(crate) enum RefusedRaisedBody {
    #[default]
    Absent,
    Present,
}

impl RefusedRaisedBody {
    fn is_present(&self) -> bool {
        matches!(self, Self::Present)
    }
}

fn deserialize_present_raised_body<'de, D>(deserializer: D) -> Result<RefusedRaisedBody, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Option::<RaisedBody>::deserialize(deserializer)?;
    Ok(RefusedRaisedBody::Present)
}

/// Reads a structure row's refused `cargo_size` written as a unit row writes it (a bare number),
/// so validation can name the field instead of the parser failing on an `Option`.
fn deserialize_present_cargo_size<'de, D>(deserializer: D) -> Result<Option<u32>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    u32::deserialize(deserializer).map(Some)
}

#[derive(Debug, Clone, Deserialize)]
struct StructureCatalogFile {
    structures: Vec<StructureArchetypeDef>,
}

#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code, clippy::struct_excessive_bools)]
struct StructureArchetypeDef {
    structure_type_id: u32,
    slug: String,
    /// Canonical name.
    pub name: String,
    /// Faction slug, resolved against `factions.ron`.
    pub faction: String,
    /// Human-readable display name.
    pub display_name: String,
    /// Lore background description.
    pub lore_description: String,
    /// `StarCraft` II mechanical inspiration / analogue.
    pub sc2_inspiration: Option<String>,
    /// Footprint width and height in grid cells.
    pub footprint: (u32, u32),
    /// The structure's radius in world units: the edge its ranges measure to, never a body
    /// size (a registered structure is no body, B-131). It is the analogue's `StarCraft` II
    /// 5.0.14 engine radius `max(Radius, ⌈16 · Shape.Radius⌉ ÷ 16)`, where `Radius` is the
    /// `UnitData` field and `Shape.Radius` the bounding radius of its footprint's contour in
    /// `FootprintData.xml`, floored at half the footprint's smaller side so a unit touching a
    /// face is always within melee reach (plan `2026-11-18-structure-radius` §2.2, D-4).
    ///
    /// Read as the structure's `collision_radius` by every range: weapon and scan ranges to and
    /// from it, the cast range, projectile flight time, spell missile contact, splash distance,
    /// the Charge window, boarding reach and the pursuit band. Harvest, return and build reach,
    /// contact and placement use the footprint instead, and the dome is drawn at the footprint
    /// ([`UnitArchetype::drawn_radius`]). Required, so a catalog written before the field fails
    /// to load; strictly positive, a multiple of 1/16 and at least half the footprint's smaller
    /// side.
    pub radius: f64,
    /// The structure's pathing shape (5.0.14's footprint `Shape`, plan
    /// `2026-11-18-contour-footprints` D-2): a box centred on the footprint cells with 45°
    /// chamfered corners, in world units. It is what the structure cuts from the navigation mesh
    /// and what ground units meet; the footprint cells stay its placement footprint. Required,
    /// so a catalog written before the field fails to load; every value a multiple of 1/4, the
    /// box inside the cells, and the chamfer shorter than the smaller half-extent.
    pub footprint_shape: FootprintShapeDef,
    /// The placement flags the structure's 5.0.14 placement footprint `Check` layer refuses beyond
    /// the defaults every structure shares (plan `2026-11-19-footprint-flags` D-1, D-2): a town
    /// hall refuses `NearResources`, the Spine and Spore Crawlers refuse `Fogged`. Required, so a
    /// catalog written before the field fails to load; no flag twice.
    pub placement_excludes: Vec<PlacementFlag>,
    /// The placement flags every cell of the structure's site must carry (plan
    /// `2026-12-02-creep` D-6): `[Creep]` for the Zerg structures whose 5.0.14 footprint is
    /// `3x3Creep`, `2x2Creep` or `2x2Creep2`. Required, so a catalog written before the field
    /// fails to load; no flag twice, none also excluded, none but `Creep`.
    pub placement_requires: Vec<PlacementFlag>,
    /// Mineral resource cost.
    pub mineral_cost: u32,
    /// Vespene gas resource cost.
    pub gas_cost: u32,
    /// Construction duration in ticks (at 25 Hz).
    pub build_time_ticks: u32,
    /// The structure's attributes (`CUnit` `Attributes`), by name; must name `Structure`.
    /// Required, so a catalog written before the field fails to load (plan
    /// `2026-11-23-structure-attributes` D-1, D-2).
    pub attributes: Vec<Attribute>,
    /// Maximum hull hit points.
    pub max_hp: f64,
    /// Maximum plasma shield points.
    pub max_shields: f64,
    /// Maximum energy points.
    pub max_energy: f64,
    /// Energy a new structure starts with (`EnergyStart`), `0 ≤ start_energy ≤ max_energy`.
    /// Required, so a catalog written before the field fails to load.
    pub start_energy: f64,
    /// Energy regenerated per tick (25 per Faster second) once the structure is complete
    /// (`EnergyRegenRate` × 1.4 ÷ 25); omitted reads as 0, the value of every structure without
    /// energy. Validation refuses a negative rate, and a positive one when `max_energy` is 0.
    #[serde(default)]
    pub energy_regen_per_tick: f64,
    /// Hull hit points regenerated per tick.
    #[serde(default)]
    pub hp_regen_per_tick: f64,
    /// Ticks without damage before life regenerates; omitted reads as 0 (no delay), and it must
    /// be 0 when `hp_regen_per_tick` is zero.
    #[serde(default)]
    pub hp_regen_delay_ticks: u16,
    /// Shield points regenerated per tick once the out-of-combat delay has elapsed.
    #[serde(default)]
    pub shield_regen_per_tick: f64,
    /// Ticks without damage before shields regenerate; required exactly when `max_shields > 0`.
    #[serde(default)]
    pub shield_regen_delay_ticks: Option<u16>,
    /// Hull life armor.
    pub life_armor: f64,
    /// Shield armor.
    pub shield_armor: f64,
    /// Line-of-sight sight reveal radius.
    pub sight_radius: f64,
    /// Auto-acquisition scan range in world units, measured edge to edge like a unit's
    /// (`StarCraft` II: the greater of the weapon's `MinScanRange` and `Range`). Required on a
    /// structure with a weapon and refused on one without, which acquires nothing.
    #[serde(default)]
    pub scan_range: Option<f64>,
    /// How attractive this structure is as an automatic target (`AttackTargetPriority`);
    /// required, so a catalog written before the field fails to load.
    pub attack_target_priority: u8,
    /// Supply capacity provided, authored like a unit row's (plan `2026-12-05-half-unit-supply`
    /// D-2).
    pub supply_provided: AuthoredSupply,
    /// Whether this structure counts for nothing in the end of a match
    /// ([`ArchetypeCapabilities::ignored_for_defeat`]); omitted, it keeps its owner in.
    #[serde(default)]
    pub ignored_for_defeat: bool,
    /// Whether this structure serves as a resource dropoff node.
    pub is_resource_dropoff: bool,
    /// The rally the structure sets itself when it is created (5.0.14
    /// `CommandStructureAutoRally`, plan `2026-11-23-production-queue` D-7); `None` when omitted.
    /// Only a structure that trains units may carry one.
    #[serde(default)]
    pub auto_rally: Option<AutoRallySpecDef>,
    /// Whether this structure extracts vespene gas.
    pub is_gas_extractor: bool,
    /// Whether a harvester gathering from this structure is inside it, hidden, for its gather
    /// (5.0.14 `Flags HideHarvesters`; plan `2026-11-24-hidden-harvesters` D-1); required, so a
    /// catalog written before the field fails to load. Only a gas extractor may set it.
    pub hides_harvesters: bool,
    /// Detection radius in world units; omitted for a structure that detects nothing (plan
    /// `2026-11-23-vision-and-detection` D-2).
    #[serde(default)]
    pub detection_radius: Option<f64>,
    /// Prerequisite structure slugs required before construction can begin.
    #[serde(default)]
    pub requires_structures: Vec<String>,
    /// Unit slugs that can be trained/constructed at this dome.
    #[serde(default)]
    pub trains_units: Vec<String>,
    /// The rally ability (plan `2026-11-25-rallies` D-1): slots and waypoint cap; omitted for
    /// the default ability (one slot of one waypoint). Only a structure that trains units may
    /// carry one.
    #[serde(default)]
    pub rally: Option<sim_types::RallySpec>,
    /// Upgrade slugs that can be researched at this dome.
    #[serde(default)]
    pub researches_upgrades: Vec<String>,
    /// Dedicated ground defense weapon (if armed).
    #[serde(default)]
    pub ground_weapon: Option<WeaponSpecDef>,
    /// Dedicated anti-air defense weapon (if armed).
    #[serde(default)]
    pub air_weapon: Option<WeaponSpecDef>,
    /// Active tactical abilities.
    #[serde(default)]
    pub abilities: Vec<AbilitySpec>,
    /// The structure's modes (plan `2026-12-02-creep` D-10: the Creep Tumor's burrow), authored
    /// as a unit's; empty when omitted. A structure's mode carries no weapon, mover, sight or
    /// collision class override.
    #[serde(default)]
    pub(crate) modes: Vec<UnitModeSpecDef>,
    /// Whether only an ability lays this structure and its foundation raises itself (see
    /// [`UnitArchetype::placed_by_ability`]); `false` when omitted.
    #[serde(default)]
    pub placed_by_ability: bool,
    /// Whether nobody is offered this structure (see [`UnitArchetype::not_offered`]); `false`
    /// when omitted.
    #[serde(default)]
    pub not_offered: bool,
    /// The fraction of its maximum life and shields a foundation starts with (5.0.14
    /// `VitalStartFactor` Life and Shields, equal in every definition; plan
    /// `2026-12-09-nydus-network` D-8); omitted, 0.1. A whole number of thousandths in (0, 1].
    #[serde(default = "foundation::default_vital_start")]
    pub build_vital_start: f64,
    /// Whether the owner may cancel the foundation (`Cancelable`; D-8); omitted, `true`.
    #[serde(default = "foundation::default_cancelable")]
    pub cancelable: bool,
    /// Life armour added while the structure is incomplete (a buff removed by `IsConstructing`;
    /// D-8); omitted, 0. Not negative.
    #[serde(default)]
    pub constructing_armor_bonus: f64,
    /// Whether the structure's completion alerts its owner's enemies (`NydusDetect`; D-8,
    /// Amendment 1); omitted, `false`.
    #[serde(default)]
    pub completion_alert: bool,
    /// Whether the structure's life armour is 0 while it is under construction (5.0.14
    /// `ArmorDisabledWhileConstructing`; plan `2026-12-12-sc2-mechanic-gaps` D-8). Required: a
    /// new row must state it.
    pub armor_disabled_while_constructing: bool,
    /// The units the structure leaves when it dies (plan
    /// `2026-12-01-death-spawns-and-hangar-commands` D-1); `None` when omitted.
    #[serde(default)]
    pub(crate) death_spawn: Option<DeathSpawnSpecDef>,
    /// The name of the creep source rule in `creep_rules.ron` the structure spreads creep by
    /// (plan `2026-12-02-creep` D-2); `None` when omitted.
    #[serde(default)]
    pub creep_source: Option<String>,
    /// Damage the structure takes while its cell has no creep (plan `2026-12-02-creep` D-9);
    /// `None` when omitted.
    #[serde(default)]
    pub off_creep_damage: Option<OffCreepDamageSpec>,
    /// The structure's morphs, each a job of its production queue (plan
    /// `2026-12-02-morphs-larva-warpin-power` D-1, D-6); omitted, none.
    #[serde(default)]
    pub morphs: Vec<MorphSpec>,
    /// The structure's autocast switches, beside its morphs (plan `2026-12-07-autocast-toggle`
    /// D-1: the automatic morph); omitted, none.
    #[serde(default)]
    pub autocasts: Vec<AutocastSpec>,
    /// Whether the structure comes into being only by a morph (D-3); omitted, `false`.
    #[serde(default)]
    pub morph_only: bool,
    /// The default stance's orders when authored (plan `2026-12-09-nydus-network` Amendment 3,
    /// B-349): for a structure whose 5.0.14 unit type breaks the derived rule of
    /// [`UnitArchetype::stance_orders`], as the unarmed Nydus Network and Worm carry `stop`
    /// (`liberty` UnitData:9929, :9943 and :9184, :9186). `None` when omitted, which derives
    /// them. A structure never moves, so validation refuses Hold Position and Scan Move here.
    #[serde(default)]
    pub default_stance_orders: Option<StanceOrders>,
    /// The power fields the structure provides (plan `2026-12-02-morphs-larva-warpin-power`
    /// D-12); omitted, none.
    #[serde(default)]
    pub(crate) power_sources: Vec<power::PowerSourceDef>,
    /// The structure's need for power (D-12); omitted, it works without.
    #[serde(default)]
    pub(crate) power_user: Option<power::PowerUserDef>,
    /// The structure's warp ability (plan `2026-12-02-morphs-larva-warpin-power` D-13); omitted,
    /// it warps nothing in.
    #[serde(default)]
    pub(crate) warp_train: Option<warp::WarpTrainDef>,
    /// The structure's larva spawning (plan `2026-12-02-morphs-larva-warpin-power` D-8);
    /// omitted, it spawns no larva.
    #[serde(default)]
    pub(crate) larva: Option<larva::LarvaSpecDef>,
    /// The structure's transport ability (plan `2026-12-07-transport-unload-cadence`
    /// Amendment 1, D-A4: the Command Center's `CommandCenterTransport`); omitted, it carries
    /// nobody.
    #[serde(default)]
    pub(crate) transport: Option<TransportSpecDef>,
    /// Whether this structure is featured in the Visual Lab hero showcase.
    #[serde(default)]
    pub showcase_hero: bool,
    /// Sorting order in the hero showcase lineup (if featured).
    #[serde(default)]
    pub showcase_order: Option<u8>,
    /// Generative Veo 3.1 video prompts.
    #[serde(default)]
    pub veo_prompts: BTreeMap<String, String>,
    /// Effects this structure chooses (plan `2026-11-09-effect-visualization` §5.3); presentation
    /// data, empty when omitted.
    #[serde(default)]
    pub effects: ArchetypeEffects,
    /// Refused: a structure is never cargo, so it authors no `cargo_size` (plan
    /// `2026-12-09-bunker-garrison` D-2). Authored as a unit row authors it (`cargo_size: 1`);
    /// `Some` marks it present.
    #[serde(default, deserialize_with = "deserialize_present_cargo_size")]
    pub(crate) cargo_size: Option<u32>,
    /// Refused: structures cannot carry `raised_body` (plan
    /// `2026-11-28-raised-bubble-mist-pillar` D-1). Any authored key (`Some` or `None`) becomes
    /// [`RefusedRaisedBody::Present`] here so `validate()` refuses it with [`CatalogError`];
    /// omitting the key yields [`RefusedRaisedBody::Absent`].
    #[serde(default, deserialize_with = "deserialize_present_raised_body")]
    pub(crate) raised_body: RefusedRaisedBody,
}

/// The locomotion of every structure: on the ground plane, with no speed, acceleration or turn
/// (a structure never moves), and `terrain_radius` (world units) as its terrain radius.
fn structure_locomotion(terrain_radius: SimScalar) -> StanceLocomotion {
    StanceLocomotion {
        mover_type: MoverType::Ground,
        max_speed: SimScalar::ZERO,
        acceleration: SimScalar::ZERO,
        deceleration: SimScalar::ZERO,
        turn_rate: SimAngle::ZERO,
        stationary_turn_rate: SimAngle::ZERO,
        turn_before_move: false,
        terrain_radius,
        lateral_acceleration: None,
    }
}
impl StructureArchetypeDef {
    /// The capability bundle of this structure: a dropoff, an extractor and whether it hides its
    /// harvesters (plan `2026-11-24-hidden-harvesters` D-1), its abilities, its auto-rally
    /// (plan `2026-11-23-production-queue` D-7), its death spawn, resolved against
    /// `unit_ids` (plan `2026-12-01-death-spawns-and-hangar-commands` D-1), and its transport,
    /// whose hold resolves against `holds` (plan `2026-12-09-nydus-network` D-1); no other unit
    /// capability.
    ///
    /// # Errors
    /// [`SimCoreError::CatalogInvalidValue`] when the death spawn names no unit of `unit_ids`.
    fn capabilities(
        &self,
        factions: &FactionCatalog,
        unit_ids: &BTreeMap<String, UnitTypeId>,
        modes: &[UnitModeSpec],
        networks: &[String],
        holds: &HoldTable,
    ) -> SimResult<ArchetypeCapabilities> {
        let death_spawn = self
            .death_spawn
            .as_ref()
            .map(|spawn| spawn.resolve(&self.slug, unit_ids))
            .transpose()?;
        let power_sources = self
            .power_sources
            .iter()
            .enumerate()
            .map(|(index, source)| source.resolve(networks, &self.slug, index))
            .collect::<SimResult<Vec<_>>>()?;
        let power_user = self
            .power_user
            .as_ref()
            .map(|user| user.resolve(networks, &self.slug))
            .transpose()?;
        let warp_train = self
            .warp_train
            .as_ref()
            .map(|warp| warp.resolve(networks, unit_ids, &self.slug))
            .transpose()?;
        let larva = self
            .larva
            .as_ref()
            .map(|larva| larva.resolve(unit_ids, &self.slug))
            .transpose()?;
        Ok(ArchetypeCapabilities {
            overclock: None,
            harvester: None,
            barrier: None,
            attack_dash: None,
            auto_rally: self.auto_rally.as_ref().map(|rally| AutoRallySpec {
                radius: SimScalar::from_num(rally.radius),
                kinds: ResourceKindSet::of(&rally.kinds),
                slot: rally.slot,
            }),
            is_resource_dropoff: self.is_resource_dropoff,
            is_gas_extractor: self.is_gas_extractor,
            hides_harvesters: self.hides_harvesters,
            ignored_for_defeat: self.ignored_for_defeat,
            builder: None,
            transport: self
                .transport
                .as_ref()
                .map(|spec| {
                    spec.clone()
                        .into_spec(&self.slug, unit_ids, factions, Some(holds))
                })
                .transpose()?,
            abilities: self.abilities.clone(),
            modes: modes.to_vec(),
            hangar: None,
            strike_magazine: None,
            death_spawn,
            creep_source: self.creep_source.clone(),
            creep_generation: None,
            off_creep_damage: self.off_creep_damage,
            morphs: self.morphs.clone(),
            merge: None,
            power_sources,
            power_user,
            warp_train,
            larva,
            larva_body: None,
            morph_orders_only: false,
            autocasts: self.autocasts.clone(),
            innate_statuses: Vec::new(),
            // A structure never moves, so it crosses no cliff.
            cliff_traversal: None,
            // A structure never detonates.
            detonation: None,
        })
    }

    /// Takes and resolves this structure's modes (plan `2026-12-02-creep` D-10: the tumor's
    /// burrow) as a unit's are resolved; no structure authors a collision class, so the class
    /// table is empty.
    ///
    /// # Errors
    /// [`SimCoreError`] when a mode's data cannot be converted, as for a unit's mode.
    fn take_modes(
        &mut self,
        factions: &FactionCatalog,
        unit_ids: &BTreeMap<String, UnitTypeId>,
    ) -> SimResult<Vec<UnitModeSpec>> {
        std::mem::take(&mut self.modes)
            .into_iter()
            .map(|mode| {
                mode.into_mode_spec(
                    factions,
                    &CollisionClassTable::default(),
                    (&self.slug, 0.0),
                    unit_ids,
                )
            })
            .collect()
    }

    /// The row's foundation fields (plan `2026-12-09-nydus-network` D-8), converted.
    ///
    /// # Errors
    /// [`SimCoreError::CatalogInvalidValue`] naming the field that is out of range.
    pub(crate) fn foundation(&self) -> SimResult<FoundationSpec> {
        foundation::FoundationDef {
            build_vital_start: self.build_vital_start,
            cancelable: self.cancelable,
            constructing_armor_bonus: self.constructing_armor_bonus,
            completion_alert: self.completion_alert,
            armor_disabled_while_constructing: self.armor_disabled_while_constructing,
        }
        .resolve(&self.slug)
    }

    /// Every power network name the row mentions, in authored order (plan
    /// `2026-12-02-morphs-larva-warpin-power` D-12).
    fn power_network_names(&self) -> impl Iterator<Item = &str> {
        self.power_sources
            .iter()
            .flat_map(power::PowerSourceDef::network_names)
            .chain(
                self.power_user
                    .iter()
                    .map(power::PowerUserDef::network_name),
            )
            .chain(self.warp_train.iter().map(warp::WarpTrainDef::network_name))
    }

    /// Converts a structure definition into a unified [`UnitArchetype`], resolving its faction
    /// and weapon classes against `factions`, its death spawn's unit against `unit_ids` and its
    /// power networks against `networks` (the catalog's network table, plan
    /// `2026-12-02-morphs-larva-warpin-power` D-12) and its transport's hold against `holds` (plan
    /// `2026-12-09-nydus-network` D-1).
    ///
    /// # Errors
    /// Any conversion failure of the row, and [`SimCoreError::CatalogInvalidValue`] for a power
    /// field or user naming a network outside `networks`.
    pub fn into_archetype(
        mut self,
        factions: &FactionCatalog,
        unit_ids: &BTreeMap<String, UnitTypeId>,
        networks: &[String],
        holds: &HoldTable,
    ) -> SimResult<UnitArchetype> {
        // Exact: validation admits only multiples of 1/16 (plan `2026-11-18-structure-radius` D-2).
        let radius = SimScalar::from_num(self.radius);
        let modes = self.take_modes(factions, unit_ids)?;
        let capabilities = self.capabilities(factions, unit_ids, &modes, networks, holds)?;
        let foundation = self.foundation()?;
        // No rule reads a structure's terrain radius (units meet its shape, B-131, B-134, and it
        // never moves). The shape's smaller half-extent keeps `motion_entry`'s map-edge domain
        // check true for a footprint flush with the border (it is at most half the footprint's
        // smaller side), and is at most `radius`, which covers the shape (plan
        // `2026-11-18-contour-footprints` D-10). For a full-box shape it is half the footprint's
        // smaller side, as plan `2026-11-18-structure-radius` D-5 set it; it is smaller only where
        // the shape is smaller than the cells (the Spore Crawler analogue).
        let terrain_radius = self.footprint_shape.resolve().inscribed_half_extent();
        let faction = factions.resolve_faction(&self.slug, &self.faction)?;
        let supply_provided = resolve_supply(&self.slug, "supply_provided", self.supply_provided)?;
        let convert = |weapon: Option<WeaponSpecDef>| {
            weapon
                .map(|w| {
                    UnitArchetypeDef::convert_weapon(w, factions, &self.slug, &BTreeMap::new())
                })
                .transpose()
        };
        let ground_weapon = convert(self.ground_weapon)?;
        let air_weapon = convert(self.air_weapon)?;
        // `weapon` is the ground fallback of `weapon_against`, so an air weapon must never fill it.
        let weapon = ground_weapon.clone();
        let attributes = spells::attribute_flags(&self.attributes);

        Ok(UnitArchetype {
            unit_type_id: UnitTypeId(u16::try_from(self.structure_type_id).unwrap_or(u16::MAX)),
            name: self.slug.clone(),
            slug: self.slug,
            faction,
            display_name: self.display_name,
            lore_description: self.lore_description,
            sc2_inspiration: self.sc2_inspiration,
            showcase_hero: self.showcase_hero,
            showcase_order: self.showcase_order,
            overclock: None,
            harvester: None,
            is_resource_dropoff: self.is_resource_dropoff,
            capabilities,
            veo_prompts: self.veo_prompts,
            shape: ShapeKind::BuildingDome {
                footprint_w: u8::try_from(self.footprint.0).unwrap_or(u8::MAX),
                footprint_h: u8::try_from(self.footprint.1).unwrap_or(u8::MAX),
                shape: self.footprint_shape.resolve(),
            },
            silhouette: SilhouetteClass::StructureBase,
            default_locomotion: structure_locomotion(terrain_radius),
            attributes,
            max_hp: SimScalar::from_num(self.max_hp),
            max_shields: SimScalar::from_num(self.max_shields),
            max_energy: SimScalar::from_num(self.max_energy),
            start_energy: SimScalar::from_num(self.start_energy),
            life_armor: SimScalar::from_num(self.life_armor),
            shield_armor: SimScalar::from_num(self.shield_armor),
            hp_regen_per_tick: SimScalar::from_num(self.hp_regen_per_tick),
            hp_regen_delay_ticks: self.hp_regen_delay_ticks,
            shield_regen_per_tick: SimScalar::from_num(self.shield_regen_per_tick),
            shield_regen_delay_ticks: self.shield_regen_delay_ticks,
            energy_regen_per_tick: SimScalar::from_num(self.energy_regen_per_tick),
            collision_radius: radius,
            look_radius: None,
            separation_radius: radius,
            push_priority: 255,
            sight_radius: SimScalar::from_num(self.sight_radius),
            // Validation requires the field exactly on an armed structure; an unarmed one
            // acquires nothing, so it scans 0.
            scan_range: self.scan_range.map_or(SimScalar::ZERO, SimScalar::from_num),
            attack_target_priority: self.attack_target_priority,
            // Engine defaults, not authored: `StarCraft` II 5.0.14 sets no `AlwaysThreatens`,
            // no `Defensive` acquire level, no second weapon and no `AcquirePrioritization` on
            // any structure this catalog models (`UnitData`, `WeaponData`).
            always_a_threat: false,
            acquire_level: AcquireLevel::Offensive,
            primary_weapon: PrimaryWeapon::Either,
            acquire_tie_break: AcquireTieBreak::Closest,
            mineral_cost: self.mineral_cost,
            gas_cost: self.gas_cost,
            supply_cost: Supply::ZERO,
            supply_provided,
            // A structure is never cargo (validation refuses an authored `cargo_size`).
            cargo_size: 0,
            build_time_ticks: self.build_time_ticks,
            ground_weapon,
            air_weapon,
            weapon,
            detection_radius: self.detection_radius.map(SimScalar::from_num),
            // No 5.0.14 structure the roster models carries the `Cloaked` unit flag (plan
            // `2026-12-09-permanent-cloak-and-thor-modes` D-1).
            permanently_cloaked: false,
            abilities: self.abilities,
            requires_structures: self.requires_structures,
            trains_units: self.trains_units,
            rally: self.rally,
            researches_upgrades: self.researches_upgrades,
            armor_class: None,
            modes,
            effects: self.effects,
            raised_body: None,
            placement_excludes: PlacementFlags::of(&self.placement_excludes),
            placement_requires: PlacementFlags::of(&self.placement_requires),
            creep_speed_multiplier: SimScalar::ONE,
            placed_by_ability: self.placed_by_ability,
            not_offered: self.not_offered,
            foundation,
            // Derived unless the row authors it (plan `2026-11-24-attack-orders` D-1; plan
            // `2026-12-09-nydus-network` Amendment 3, B-349).
            default_stance_orders: self.default_stance_orders,
            collision_class: None,
            selectable: true,
            order_targetable: true,
            morph_only: self.morph_only,
            // No structure comes into being by a merge.
            merge_only: false,
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    /// Plan `2026-11-24-attacker-snapshot` Amendment 1: the snapshot cap is optional, a positive
    /// cap is kept, and a cap of 0 is refused with a typed error naming the field.
    #[test]
    fn the_attack_snapshot_cap_is_optional_and_never_zero() {
        assert_eq!(attack_snapshot_cap(None).expect("no cap is valid"), None);
        assert_eq!(
            attack_snapshot_cap(Some(25)).expect("a positive cap is valid"),
            NonZeroU32::new(25)
        );
        assert!(matches!(
            attack_snapshot_cap(Some(0)),
            Err(SimCoreError::CatalogInvalidValue { field, .. })
                if field == "attack_snapshot_cap_ticks"
        ));
        let units = include_str!("../../../assets/catalog/units.ron");
        let file: CatalogFile = ron::from_str(units).expect("invariant: shipped units parse");
        assert_eq!(
            file.attack_snapshot_cap_ticks,
            Some(u32::from(sim_types::TICKS_PER_SECOND)),
            "the shipped cap is the owner's 1 second"
        );
        let absent: CatalogFile =
            ron::from_str("(units: [])").expect("a file without the field parses");
        assert_eq!(absent.attack_snapshot_cap_ticks, None);
    }

    #[test]
    fn firing_half_angles_round_to_the_nearest_binary_unit() {
        for (degrees, units) in [
            (0.0_f32, 0_u16),
            (11.25, 2_048),
            (15.0, 2_731),
            (39.99, 7_280),
            (45.0, 8_192),
            (56.25, 10_240),
            (180.0, 32_768),
            (360.0, 32_768),
        ] {
            assert_eq!(
                UnitArchetypeDef::firing_half_angle(degrees).raw(),
                units,
                "{degrees}"
            );
        }
    }

    #[test]
    fn rates_per_tick_round_to_the_nearest_binary_unit() {
        for (degrees, units) in [
            (84.0_f32, 15_292_u16),
            (55.99, 10_193),
            (40.32, 7_340),
            (20.16, 3_670),
            (5.04, 918),
            (180.0, 32_768),
        ] {
            assert_eq!(binary_angle(degrees).raw(), units, "{degrees}");
        }
    }

    #[test]
    fn the_loader_reads_hull_and_turret_rates_in_degrees_per_tick() {
        let units = include_str!("../../../assets/catalog/units.ron");
        let mut file: CatalogFile = ron::from_str(units).expect("invariant: shipped units parse");
        let unit = file
            .units
            .iter_mut()
            .find(|unit| unit.weapon.as_ref().is_some_and(|w| w.has_turret))
            .expect("invariant: the shipped catalog has a turreted weapon");
        unit.turn_rate_deg_per_tick = 55.99;
        let weapon = unit.weapon.as_mut().expect("invariant: found above");
        weapon.turret_turn_rate_deg_per_tick = 20.16;
        assert_eq!(unit.turn_rate().raw(), 10_193);
        let weapon = unit.weapon.take().expect("invariant: found above");
        let converted = UnitArchetypeDef::convert_weapon(
            weapon,
            &crate::test_support::shipped_factions(),
            "x",
            &BTreeMap::new(),
        )
        .expect("invariant: shipped weapon classes resolve");
        assert_eq!(converted.turret_turn_rate.raw(), 3_670);
    }

    #[test]
    fn a_catalog_with_the_old_rate_names_fails_naming_the_new_ones() {
        let units = include_str!("../../../assets/catalog/units.ron");
        let factions = crate::test_support::shipped_factions();
        for (new, old) in [
            (" turn_rate_deg_per_tick:", " turn_rate_deg:"),
            (" turret_turn_rate_deg_per_tick:", " turret_turn_rate_deg:"),
        ] {
            let legacy = units.replace(new, old);
            let error = UnitCatalog::from_ron_str(&factions, &legacy)
                .expect_err("invariant: a renamed field cannot load")
                .to_string();
            assert!(
                error.contains(new.trim().trim_end_matches(':')),
                "{old}: {error}"
            );
        }
    }

    #[test]
    fn test_starter_roster_completeness_and_factions() {
        let catalog = crate::test_support::shipped_catalogs().units;

        // 10 archetypes registered (IDs 1 through 10)
        for id in 1..=10 {
            let arch = catalog
                .get(UnitTypeId(id))
                .expect("all starter archetypes must be registered");
            assert_ne!(arch.slug, "");
            assert_ne!(arch.display_name, "");
        }

        // Verify all archetypes in catalog have valid non-empty metadata and can be resolved
        for arch in catalog.archetypes() {
            assert_ne!(arch.slug, "");
            assert_ne!(arch.display_name, "");
            let looked_up = catalog
                .get_by_slug(&arch.slug)
                .expect("lookup by slug must succeed");
            assert_eq!(looked_up.unit_type_id, arch.unit_type_id);

            let looked_up_name = catalog
                .get_by_name(&arch.display_name)
                .expect("lookup by display name must succeed");
            assert_eq!(looked_up_name.unit_type_id, arch.unit_type_id);
        }
    }

    /// Plan `2026-11-23-anchored-commands` D-1, D-2: the default stance accepts both plain
    /// orders when the archetype is mobile, and an unarmed immobile one neither (an armed one
    /// keeps Stop, plan `2026-11-23-stance-checked-orders` D-2); a mode accepts what it authors,
    /// whatever its mobility.
    #[test]
    fn stance_orders_follow_mobility_for_the_default_stance_and_data_for_a_mode() {
        let catalog = crate::test_support::shipped_catalogs().units;
        let mut walker = catalog
            .archetypes()
            .find(|arch| !arch.is_immobile_by_default())
            .expect("invariant: the shipped catalog has a mobile archetype")
            .clone();
        assert_eq!(walker.stance_orders(None), StanceOrders::ALL);

        walker.default_locomotion.max_speed = SimScalar::ZERO;
        let armed = walker.stance_armed(None);
        assert_eq!(
            walker.stance_orders(None),
            StanceOrders {
                stop: armed,
                hold_position: false,
                attack: if armed {
                    AttackCommand::Attack
                } else {
                    AttackCommand::None
                },
            },
            "speed 0: Stop and Attack only when armed (plans 2026-11-23-stance-checked-orders D-2, \
             2026-11-24-attack-orders D-1)"
        );

        let structure = catalog
            .archetypes()
            .find(|arch| {
                matches!(arch.shape, ShapeKind::BuildingDome { .. }) && !arch.stance_armed(None)
            })
            .expect("invariant: the shipped catalog has an unarmed structure");
        assert_eq!(
            structure.stance_orders(None),
            StanceOrders::NONE,
            "an unarmed dome"
        );

        let mut mode = catalog
            .archetypes()
            .flat_map(|arch| arch.modes.iter())
            .next()
            .expect("invariant: the shipped catalog has a mode")
            .clone();
        for stop in [false, true] {
            for hold_position in [false, true] {
                for attack in [
                    AttackCommand::None,
                    AttackCommand::ScanMove,
                    AttackCommand::Attack,
                ] {
                    for is_immobile in [false, true] {
                        mode.orders = StanceOrders {
                            stop,
                            hold_position,
                            attack,
                        };
                        mode.is_immobile = is_immobile;
                        assert_eq!(walker.stance_orders(Some(&mode)), mode.orders);
                        assert_eq!(structure.stance_orders(Some(&mode)), mode.orders);
                    }
                }
            }
        }
    }

    /// Plan `2026-11-24-attack-orders` D-1 (B-174, B-186): the default stance's A command is
    /// Attack when the archetype is armed, Scan Move when it is mobile and unarmed, and none
    /// otherwise, whatever the weapon block; an authored default stance replaces the whole
    /// derived set, and a mode's authored set is read as it is.
    #[test]
    fn the_default_a_command_follows_weapons_and_mobility_unless_authored() {
        let catalog = crate::test_support::shipped_catalogs().units;
        let weapon = catalog
            .archetypes()
            .find_map(|arch| arch.weapon.clone())
            .expect("invariant: the shipped catalog has a weapon");
        let mut arch = catalog
            .archetypes()
            .find(|arch| !arch.is_immobile_by_default() && arch.default_stance_orders.is_none())
            .expect("invariant: the shipped catalog has a mobile archetype that derives")
            .clone();
        let speed = arch.default_locomotion.max_speed;
        for mobile in [true, false] {
            arch.default_locomotion.max_speed = if mobile { speed } else { SimScalar::ZERO };
            for slot in 0..4 {
                arch.weapon = None;
                arch.ground_weapon = None;
                arch.air_weapon = None;
                let block = [
                    &mut arch.weapon,
                    &mut arch.ground_weapon,
                    &mut arch.air_weapon,
                ];
                if let Some(field) = block.into_iter().nth(slot) {
                    *field = Some(weapon.clone());
                }
                let armed = slot < 3;
                let expected = match (armed, mobile) {
                    (true, _) => AttackCommand::Attack,
                    (false, true) => AttackCommand::ScanMove,
                    (false, false) => AttackCommand::None,
                };
                assert_eq!(
                    arch.stance_orders(None).attack,
                    expected,
                    "mobile {mobile}, weapon slot {slot}"
                );
            }
        }
        let authored = StanceOrders {
            stop: false,
            hold_position: true,
            attack: AttackCommand::Attack,
        };
        arch.default_stance_orders = Some(authored);
        assert_eq!(arch.stance_orders(None), authored, "the authored set wins");
        let mut mode = catalog
            .archetypes()
            .flat_map(|arch| arch.modes.iter())
            .next()
            .expect("invariant: the shipped catalog has a mode")
            .clone();
        mode.orders.attack = AttackCommand::ScanMove;
        assert_eq!(
            arch.stance_orders(Some(&mode)),
            mode.orders,
            "a mode's set is its own, not the authored default's"
        );
    }

    /// Plan `2026-11-23-stance-checked-orders` D-2, D-3 (B-171): the default stance takes Stop
    /// when the archetype is mobile or armed and Hold Position when it is mobile; "armed" is any
    /// of the three weapon blocks, or a mode's replacement ground weapon in that mode.
    #[test]
    fn the_default_stance_takes_stop_when_mobile_or_armed() {
        let catalog = crate::test_support::shipped_catalogs().units;
        let weapon = catalog
            .archetypes()
            .find_map(|arch| arch.weapon.clone())
            .expect("invariant: the shipped catalog has a weapon");
        let stop_only = StanceOrders {
            stop: true,
            hold_position: false,
            attack: AttackCommand::Attack,
        };

        let mut walker = catalog
            .archetypes()
            .find(|arch| !arch.is_immobile_by_default())
            .expect("invariant: the shipped catalog has a mobile archetype")
            .clone();
        for armed in [false, true] {
            walker.weapon = armed.then(|| weapon.clone());
            walker.ground_weapon = None;
            walker.air_weapon = None;
            assert_eq!(walker.stance_armed(None), armed);
            // An unarmed walker's A command is Scan Move (plan `2026-11-24-attack-orders` D-1);
            // its plain orders are both, armed or not.
            let attack = if armed {
                AttackCommand::Attack
            } else {
                AttackCommand::ScanMove
            };
            assert_eq!(
                walker.stance_orders(None),
                StanceOrders {
                    attack,
                    ..StanceOrders::ALL
                },
                "armed {armed}"
            );
        }

        let mut structure = catalog
            .archetypes()
            .find(|arch| matches!(arch.shape, ShapeKind::BuildingDome { .. }))
            .expect("invariant: the shipped catalog has a structure")
            .clone();
        structure.weapon = None;
        structure.ground_weapon = None;
        structure.air_weapon = None;
        assert!(!structure.stance_armed(None));
        assert_eq!(structure.stance_orders(None), StanceOrders::NONE, "unarmed");
        for slot in 0..3 {
            let mut armed = structure.clone();
            let block = [
                &mut armed.weapon,
                &mut armed.ground_weapon,
                &mut armed.air_weapon,
            ];
            if let Some(field) = block.into_iter().nth(slot) {
                *field = Some(weapon.clone());
            }
            assert!(armed.stance_armed(None), "slot {slot}");
            assert_eq!(armed.stance_orders(None), stop_only, "slot {slot}");
        }

        let mut mode = catalog
            .archetypes()
            .flat_map(|arch| arch.modes.iter())
            .next()
            .expect("invariant: the shipped catalog has a mode")
            .clone();
        mode.ground_weapon_override = Some(Some(weapon.clone()));
        assert!(
            structure.stance_armed(Some(&mode)),
            "a replacing weapon arms"
        );
        for unarming in [None, Some(None)] {
            mode.ground_weapon_override = unarming;
            assert!(!structure.stance_armed(Some(&mode)));
        }
    }

    #[test]
    fn test_lookup_by_slug_and_display_name() {
        let catalog = crate::test_support::shipped_catalogs().units;
        let first = catalog
            .archetypes()
            .next()
            .expect("at least one archetype registered");

        let looked_up = catalog
            .get_by_slug(&first.slug)
            .expect("lookup by slug must succeed");
        assert_eq!(looked_up.unit_type_id, first.unit_type_id);

        let by_display = catalog
            .get_by_name(&first.display_name)
            .expect("lookup by display name must succeed");
        assert_eq!(by_display.unit_type_id, first.unit_type_id);

        let upper_slug = first.slug.to_uppercase();
        let case_insensitive = catalog
            .get_by_slug(&upper_slug)
            .expect("case insensitive slug must succeed");
        assert_eq!(case_insensitive.unit_type_id, first.unit_type_id);

        assert!(catalog.get_by_slug("non_existent_archetype_slug").is_none());
        assert_eq!(catalog.id_by_slug(&first.slug), Some(first.unit_type_id));
        assert_eq!(catalog.id_by_slug("unknown"), None);
    }

    #[test]
    fn test_veo_prompt_resolution() {
        let catalog = crate::test_support::shipped_catalogs().units;
        let first = catalog.archetypes().next().unwrap();
        let idle_prompt = first.veo_prompt(AnimState::Idle);
        assert!(idle_prompt.is_some());
        assert_ne!(idle_prompt.unwrap(), "");
    }

    /// R-16, revised by plan `2026-11-18-contour-footprints` D-11: a dome is drawn at its
    /// footprint shape's smaller half-extent whatever its radius (half the footprint's smaller
    /// side for a full-box shape); a unit at its look radius, else its collision radius.
    #[test]
    fn drawn_radius_is_the_shapes_smaller_half_extent() {
        let catalog = crate::test_support::shipped_catalogs().units;
        let mut domes = 0;
        for archetype in catalog.archetypes() {
            let mut edited = archetype.clone();
            edited.collision_radius = SimScalar::from_num(7.25);
            edited.look_radius = None;
            match archetype.shape {
                ShapeKind::BuildingDome { shape, .. } => {
                    let half = shape.inscribed_half_extent();
                    assert_eq!(archetype.drawn_radius(), half, "{}", archetype.slug);
                    assert_eq!(edited.drawn_radius(), half, "{}", archetype.slug);
                    domes += 1;
                }
                ShapeKind::UnitSphere => {
                    let look = archetype.look_radius.unwrap_or(archetype.collision_radius);
                    assert_eq!(archetype.drawn_radius(), look, "{}", archetype.slug);
                    assert_eq!(edited.drawn_radius(), SimScalar::from_num(7.25));
                }
            }
        }
        assert!(domes > 0);
        let mut dome = catalog
            .archetypes()
            .find(|archetype| matches!(archetype.shape, ShapeKind::BuildingDome { .. }))
            .cloned()
            .expect("the shipped catalog has a structure");
        dome.shape = ShapeKind::BuildingDome {
            footprint_w: 6,
            footprint_h: 5,
            shape: FootprintShape::full(6, 5),
        };
        assert_eq!(dome.drawn_radius(), SimScalar::from_num(2.5));
        // A 1×1 box cut by 0.25, centred in 2×2 cells, is drawn at 0.5, not at the cells' 1.0.
        dome.shape = ShapeKind::BuildingDome {
            footprint_w: 2,
            footprint_h: 2,
            shape: FootprintShape::Box {
                half_width_q: 2,
                half_height_q: 2,
                chamfer_q: 1,
            },
        };
        assert_eq!(dome.drawn_radius(), SimScalar::HALF);
    }

    /// Plan `2026-12-01-death-spawns-and-hangar-commands` D-8: a unit's created units list its
    /// hangar member, its impact spawns and its death spawn, in that order, each once.
    #[test]
    fn created_units_list_the_death_spawn_after_the_others_each_once() {
        let catalogs = crate::test_support::shipped_catalogs();
        let mut host = catalogs
            .units
            .archetypes()
            .find(|a| a.capabilities.strike_magazine.is_some())
            .expect("the shipped unit with a strike magazine")
            .clone();
        let before = host.created_units();
        assert_eq!(before.len(), 1, "premise: one impact-spawned unit");
        let death = |unit| DeathSpawnSpec {
            unit,
            count: 1,
            delay_ticks: 1,
            search_range: SimScalar::ZERO,
            timed_life: None,
            disabled_while_constructing: false,
        };
        host.capabilities.death_spawn = Some(death(before[0]));
        assert_eq!(host.created_units(), before, "the same unit once");
        host.capabilities.death_spawn = Some(death(UnitTypeId(999)));
        assert_eq!(host.created_units(), [before[0], UnitTypeId(999)]);
    }
}
/// The weapons a unit's stance puts in place of its archetype's (plan
/// `2026-12-08-liberator-defender-viking-landing` D-2): a replacement ground weapon, and an air
/// override (`Some(None)` removes the air weapon, `Some(Some(w))` replaces it, `None` keeps the
/// archetype's). Built by `Entity::stance_weapons`; read by [`UnitArchetype::weapon_in_stance`].
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct StanceWeapons<'a> {
    /// The ground weapon override, if the stance has one: `Some(Some(w))` replaces the
    /// archetype's ground weapon, `Some(None)` removes it (plan `2026-12-08-zerg-burrow` D-1).
    pub ground: Option<Option<&'a WeaponSpec>>,
    /// The air weapon override, if the stance has one.
    pub air: Option<Option<&'a WeaponSpec>>,
}

/// The weapon against a target of locomotion `target_mover` from the ground and air weapons at
/// hand: the ground one against ground units and cliff jumpers, the air one against air units,
/// and against a cliff walker whichever deals more damage per tick (ties to the ground weapon):
/// `DPS = base_damage * attacks_count * 1000 / period_ticks`.
fn pick_weapon<'a>(
    target_mover: MoverType,
    ground: Option<&'a WeaponSpec>,
    air: Option<&'a WeaponSpec>,
) -> Option<&'a WeaponSpec> {
    match target_mover {
        MoverType::Ground | MoverType::CliffJumper => ground,
        MoverType::Air => air,
        MoverType::CliffWalker => match (ground, air) {
            (Some(g), Some(a)) => {
                let dps_g = (g.base_damage.raw() * i64::from(g.attacks_count) * 1000)
                    / i64::from(g.period_ticks.max(1));
                let dps_a = (a.base_damage.raw() * i64::from(a.attacks_count) * 1000)
                    / i64::from(a.period_ticks.max(1));
                if dps_a > dps_g {
                    Some(a)
                } else {
                    Some(g)
                }
            }
            (Some(g), None) => Some(g),
            (None, Some(a)) => Some(a),
            (None, None) => None,
        },
    }
}
