//! Authored spell data: effect-tree nodes, statuses, target filters and effect contexts.
//!
//! # Responsibility
//! Declares the serde shapes of `assets/catalog/ability_effects.ron` and
//! `assets/catalog/statuses.ron` (plan `2026-11-10-spellcaster-mechanics`, Amendment 1, D-1,
//! D-3, D-20) and the plain values the effect engine stores in hashed state: the identities
//! [`EffectId`] and [`StatusId`], and the target context [`EffectContext`] (D-15).
//!
//! # How it fits
//! `sim_core::catalog` parses these shapes, resolves every string key, flattens the trees into
//! an arena and validates them; the engine in `sim_core::effects` evaluates the arena. Nothing
//! here names a spell, a unit or a status: they are catalog data (charter §3.3, C5).
//!
//! # Invariants
//! - Every node kind is the counterpart of a `StarCraft` II editor effect class (`CEffectSet`,
//!   `CEffectEnumArea`, `CEffectCreatePersistent`, `CEffectLaunchMissile`, `CEffectDamage`,
//!   `CEffectApplyBehavior`, `CEffectRemoveBehavior`, `CEffectModifyUnit`, `CEffectCancelOrder`,
//!   `CEffectEnumTransport`, and a target-launching missile for [`DisplaceDef`]).
//! - Times are 25 Hz ticks as fixed-point values, distances world units, speeds world units per
//!   tick. No float appears in an authored rule value.
//! - Omitted fields take the neutral default, so a filter written `()` admits every unit.
//! - Every `Damage` and `LaunchMissile` node carries its `Visibility`, what it shows of its
//!   caster to the player it strikes or is aimed at, with the engine default `Snapshot` (plan
//!   `2026-11-27-launch-and-spell-visibility` D-1).

use crate::ids::{EntityId, PlayerId};
use crate::math::{SimScalar, SimVec2};
use crate::presentation::{AbilitySource, StatusKind};
use crate::weapon::{AttackVisibility, Attribute};
use serde::{Deserialize, Serialize};

/// Dense identity of one node of the flattened effect arena, in catalog order (named nodes in
/// name order, then inline nodes depth-first under their named parent). Stable for a catalog.
#[derive(
    Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct EffectId(pub u16);

/// Dense identity of one status of `statuses.ron`, in name order. Stable for a catalog.
#[derive(
    Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct StatusId(pub u16);

/// Which owners a [`TargetFilter`] admits, relative to the context's owner (the caster's owner
/// at the cast).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FilterAlliance {
    /// Every owner, the caster itself included.
    #[default]
    Any,
    /// Every owner, but not the casting unit itself.
    AnyButSelf,
    /// Units of another owner only.
    Enemy,
    /// Units of the context's owner only, the caster included.
    Friendly,
    /// Units of the context's owner only, not the casting unit itself (5.0.14 `-;Self,Enemy`
    /// with no allied player in a match: Heal and Repair; plan `2026-12-16-heal-and-repair`
    /// D-7).
    FriendlyButSelf,
}

/// A locomotion plane a [`TargetFilter`] admits.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TargetPlane {
    /// Ground and cliff-walking units.
    Ground,
    /// Air units.
    Air,
}

/// How a [`TargetFilter`] treats structures.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum StructureRule {
    /// Structures and units alike.
    #[default]
    Include,
    /// Units only.
    Exclude,
    /// Structures only.
    Only,
}

/// How a [`TargetFilter`] treats garrison carriers: carriers whose transport spec has a
/// garrison (`sim_types::GarrisonSpec`; 5.0.14 validator `IsBunker`, plan
/// `2026-12-09-bunker-garrison` D-8). Read by capability, never by name.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GarrisonRule {
    /// Garrison carriers and every other unit alike.
    #[default]
    Include,
    /// Every unit but garrison carriers.
    Exclude,
    /// Garrison carriers only.
    Only,
}
/// The most status keys one [`TargetFilter::without_statuses`] may name. The resolved filter
/// keeps them inline so it stays `Copy` and is resolved without allocating; 5.0.14's most
/// demanding single validator chain (Neural Parasite's) names two.
pub const MAX_FILTER_STATUSES: usize = 4;

fn both_planes() -> Vec<TargetPlane> {
    vec![TargetPlane::Ground, TargetPlane::Air]
}

/// A unit predicate: the counterpart of the editor's search filters and unit validators.
///
/// Dead, hidden (loaded) and invulnerable units never pass any filter; the filter narrows
/// further. Omitted fields admit everything.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent clauses of the 5.0.14 filter (larva spawner, producer, `HasNoCargo`, \
              `NotWarpingIn`, excluded `Air`), each authored on its own in the RON data"
)]
pub struct TargetFilter {
    /// Owners admitted, relative to the context's owner.
    #[serde(default)]
    pub alliance: FilterAlliance,
    /// Planes admitted; both when omitted.
    #[serde(default = "both_planes")]
    pub planes: Vec<TargetPlane>,
    /// Whether structures are admitted, excluded or required.
    #[serde(default)]
    pub structures: StructureRule,
    /// Status keys (`statuses.ron`) none of which the unit may carry, active or innate (the
    /// game's `NoYoink`- and `NotFrenzied`-style validators; plan `2026-12-08-control-spells`
    /// D-2, D-9); empty admits every unit. At most [`MAX_FILTER_STATUSES`], checked at load.
    #[serde(default)]
    pub without_statuses: Vec<String>,
    /// Attributes none of which the unit may have (the game's `-;Massive`-style filter
    /// exclusions); empty admits every unit.
    #[serde(default)]
    pub without_attributes: Vec<Attribute>,
    /// Attributes every one of which the unit must have (5.0.14's required filter set, such as
    /// Heal's `Biological` and Repair's `Mechanical`; plan `2026-12-16-heal-and-repair` D-7);
    /// empty admits every unit.
    #[serde(default)]
    pub with_attributes: Vec<Attribute>,
    /// Whether a unit not yet completed (a structure under construction) is refused (5.0.14's
    /// `UnderConstruction` exclusion of Repair; plan `2026-12-16-heal-and-repair` D-7);
    /// omitted, `false`.
    #[serde(default)]
    pub completed_only: bool,
    /// Whether only a completed unit whose archetype spawns larva passes (5.0.14 validator
    /// `IsHatcheryLairOrHive` with the `UnderConstruction` exclusion of the Queen's
    /// `SpawnLarva` target filters; plan `2026-12-02-morphs-larva-warpin-power` D-10). Read by
    /// capability, never by name; omitted, `false`.
    #[serde(default)]
    pub spawns_larva: bool,
    /// Whether only a unit whose archetype trains units, researches upgrades or warps units in
    /// passes (5.0.14 validator `TimeWarpViableTargets`, a list of the producing structures).
    /// Read by capability, never by name; omitted, `false`.
    #[serde(default)]
    pub produces: bool,
    /// Whether only a unit that carries no passengers passes (5.0.14 validator `HasNoCargo`;
    /// plan `2026-12-08-control-spells` D-2); omitted, `false`.
    #[serde(default)]
    pub without_cargo: bool,
    /// Whether a unit still warping in is refused (5.0.14 validator `NotWarpingIn`; plan
    /// `2026-12-08-control-spells` D-2); omitted, `false`.
    #[serde(default)]
    pub not_warping: bool,
    /// Whether a unit in the air plane is refused even when it is in the ground plane too (a
    /// `CliffWalker`, the Colossus analogue): 5.0.14's excluded `Air` search filter, which a
    /// unit with both `PlaneArray` entries fails (Microbial Shroud's search, voidmulti
    /// EffectData:1583; plan `2026-12-08-control-spells` Amendment 5); omitted, `false`.
    #[serde(default)]
    pub without_air_plane: bool,
    /// Whether garrison carriers are admitted, excluded or required (5.0.14 validator
    /// `IsBunker`; plan `2026-12-09-bunker-garrison` D-8). Omitted, `Include`.
    #[serde(default)]
    pub garrison: GarrisonRule,
    /// Whether a launched member of a hangar is refused (5.0.14 validator `NotInterceptor`, read
    /// by capability, never by name); omitted, `false`.
    #[serde(default)]
    pub without_hangar_members: bool,
}

impl Default for TargetFilter {
    fn default() -> Self {
        Self {
            alliance: FilterAlliance::Any,
            planes: both_planes(),
            structures: StructureRule::Include,
            without_statuses: Vec::new(),
            without_attributes: Vec::new(),
            with_attributes: Vec::new(),
            completed_only: false,
            spawns_larva: false,
            produces: false,
            without_cargo: false,
            without_hangar_members: false,
            not_warping: false,
            without_air_plane: false,
            garrison: GarrisonRule::Include,
        }
    }
}

/// Where a persistent sits or a missile flies to.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EffectAnchor {
    /// The context's point (a unit target's position at the moment the node runs).
    TargetPoint,
    /// The context's unit, followed while it lives.
    TargetUnit,
}

/// Which unit of an effect's context a status node acts on (5.0.14 `CEffectApplyBehavior`
/// `WhichUnit`; plan `2026-12-08-control-spells` D-2).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EffectUnit {
    /// The context's target unit (the engine default).
    #[default]
    Target,
    /// The context's caster (`WhichUnit Caster`), such as the Phoenix's own weapon and energy
    /// statuses while it channels Graviton Beam.
    Caster,
}

/// How a missile is presented; the simulation treats both alike.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MissileView {
    /// A projectile drawn at the missile's position.
    #[default]
    Projectile,
    /// A tether drawn from the caster to the target.
    Tether,
}

/// Where a [`DisplaceDef`] moves its unit.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DisplaceDestination {
    /// The context's origin: the ability's placed point (`AbilitySpec::origin`).
    #[default]
    Origin,
}

/// The damage responses of a [`DamageDef`] (`CEffectDamage` `ResponseFlags`).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DamageResponses {
    /// The victim retaliates against the context's caster.
    #[serde(default)]
    pub acquire: bool,
    /// An idle victim that cannot retaliate flees from the context's source point.
    #[serde(default)]
    pub flee: bool,
}

/// `Set`: runs 1 to 8 children in authored order (`CEffectSet`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetDef {
    /// Children, run depth-first in this order.
    pub children: Vec<EffectNodeDef>,
    /// Unit validator checked before the node runs.
    #[serde(default)]
    pub require: Option<TargetFilter>,
}

/// `Search`: runs `child` once per unit within `radius` of its centre (`CEffectEnumArea`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SearchDef {
    /// Search radius in world units, measured to unit centres (to unit edges with
    /// [`Self::extend_by_unit_radius`]); `0 < radius ≤ 16`.
    pub radius: SimScalar,
    /// Whether a unit is found when its edge, not its centre, lies within `radius` (5.0.14
    /// `SearchFlags ExtendByUnitRadius`): its collision radius is added to `radius` for it.
    /// Omitted, `false`. Catalog data, not hashed.
    #[serde(default)]
    pub extend_by_unit_radius: bool,
    /// Units admitted.
    #[serde(default)]
    pub filter: TargetFilter,
    /// Greatest number of units the child runs on, nearest first; all when omitted.
    #[serde(default)]
    pub max_count: Option<u16>,
    /// Whether it also ends every barrier ([`BarrierDef`]) whose disc its own disc touches, whoever
    /// raised it (5.0.14 `RavagerCorrosiveBileForceFieldKill`). Omitted, `false`. Catalog data,
    /// not hashed.
    #[serde(default)]
    pub breaks_barriers: bool,
    /// The node run for each unit found.
    pub child: Box<EffectNodeDef>,
    /// Unit validator checked before the node runs.
    #[serde(default)]
    pub require: Option<TargetFilter>,
}

/// `Persistent`: an instance that runs `initial` at once and `periodic` at `count` pulses
/// (`CEffectCreatePersistent`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PersistentDef {
    /// Where the persistent sits.
    pub anchor: EffectAnchor,
    /// Node run when the persistent is created, in the same walk.
    #[serde(default)]
    pub initial: Option<Box<EffectNodeDef>>,
    /// Node run at each pulse.
    #[serde(default)]
    pub periodic: Option<Box<EffectNodeDef>>,
    /// Exact ticks between pulses (pulse k fires `round_half_up(k × period)` ticks after
    /// creation); at least 1 when `count ≥ 1`.
    #[serde(default)]
    pub period_ticks: SimScalar,
    /// Number of periodic pulses, `0..=1024`.
    #[serde(default)]
    pub count: u16,
    /// Whether the persistent is the channel of the ability that created it (5.0.14 `Flags
    /// Channeled`; plan `2026-12-08-control-spells` D-2): the caster's channel lasts until this
    /// persistent's last pulse, and ending the channel removes it. Allowed only in the tree of
    /// an ability with a `channel`, at most one per tree.
    #[serde(default)]
    pub channelled: bool,
    /// The barrier that stands at the persistent's point while it lasts. A barrier needs a
    /// `TargetPoint` anchor and a `count` of at least 1, and may stand without a periodic effect:
    /// `count` × `period_ticks` is then its lifetime. Omitted, none. Catalog data, not hashed.
    #[serde(default)]
    pub barrier: Option<BarrierDef>,
    /// The disc around the persistent's point that its owner sees while it lasts (5.0.14
    /// `RevealRadius` with `RevealFlags`). As a barrier, a reveal needs a `TargetPoint` anchor and
    /// a `count` of at least 1, and may stand without a periodic effect. Omitted, none. Catalog
    /// data, not hashed.
    #[serde(default)]
    pub reveal: Option<RevealDef>,
    /// Unit validator checked before the node runs.
    #[serde(default)]
    pub require: Option<TargetFilter>,
}

/// A disc its owner sees with no unit there, from above: neither cliffs nor sight blockers hide
/// anything in it. No other player sees anything by it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RevealDef {
    /// The disc's radius, world units, above 0 and at most the largest sight radius.
    pub radius: SimScalar,
    /// Whether the disc also detects, so that cloaked and burrowed units in it are seen (5.0.14
    /// `RevealFlags Detect`). Omitted, `false`.
    #[serde(default)]
    pub detects: bool,
}

/// A round barrier on the ground that no ground body walks into, of any player (5.0.14: a neutral
/// timed unit of its own collision flag and no footprint). Flyers, burrowed units and larvae are
/// not blocked, and structures stand in it freely.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BarrierDef {
    /// The disc's radius, world units, `0 < radius ≤ 16`: a body stays outside it by its own
    /// collision radius.
    pub radius: SimScalar,
    /// How far a body that stands inside when the barrier appears is pushed out per tick, world
    /// units, above 0 and at most 1.
    pub push_per_tick: SimScalar,
    /// A ground body with any of these attributes is not blocked: it ends the barrier by touching
    /// it, whoever owns either.
    #[serde(default)]
    pub broken_by: Vec<Attribute>,
}

/// `LaunchMissile`: a missile from the caster to the target that runs `impact` on arrival
/// (`CEffectLaunchMissile`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LaunchMissileDef {
    /// The point (fixed) or the unit (homing) the missile flies to.
    pub to: EffectAnchor,
    /// Constant speed in world units per tick, `0.01..=16`; `None` (the default) when
    /// [`Self::phases`] gives the flight instead. Exactly one of the two is set.
    #[serde(default)]
    pub speed: Option<SimScalar>,
    /// The missile's mover phases (5.0.14 `MotionPhases`), flown as a weapon missile's are (plan
    /// `2026-12-13-sc2-ability-mode-and-slop-gaps` D-8): speeds, accelerations and ends; `None`
    /// (the default) flies the constant [`Self::speed`]. Validated by the weapon missile's rules:
    /// non-empty, an end on every phase but the last, and no throw or turn rate (a spell missile
    /// homes).
    #[serde(default)]
    pub phases: Option<Vec<crate::MissilePhase>>,
    /// Presentation of the missile.
    #[serde(default)]
    pub view: MissileView,
    /// Node run at the target on arrival.
    pub impact: Box<EffectNodeDef>,
    /// What the launch shows of the caster to the owner of the unit the missile is aimed at
    /// (`CEffectLaunchMissile` `Visibility`); omitted, the engine default, a snapshot (`core`
    /// EffectData:102). A missile aimed at a point is aimed at no unit and shows nothing.
    #[serde(default)]
    pub visibility: AttackVisibility,
    /// Whether the missile belongs to the channel of the ability that launched it (5.0.14 `Flags
    /// Channeled`; plan `2026-12-08-control-spells` D-2): ending the channel removes it in
    /// flight. Allowed only in the tree of an ability with a `channel`.
    #[serde(default)]
    pub channelled: bool,
    /// Unit validator checked before the node runs.
    #[serde(default)]
    pub require: Option<TargetFilter>,
}

/// `Damage`: spell damage to the target unit, shields first, no armour (`CEffectDamage`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DamageDef {
    /// Damage points, non-negative. 0 deals nothing and only raises the responses.
    pub amount: SimScalar,
    /// Extra damage per attribute the target has.
    #[serde(default)]
    pub attribute_bonus: Vec<(Attribute, SimScalar)>,
    /// The victim's responses.
    #[serde(default)]
    pub responses: DamageResponses,
    /// What the damage shows of the caster to the struck unit's owner (`CEffectDamage`
    /// `Visibility`); omitted, the engine default, a snapshot (`core` EffectData:62). A damage of
    /// 0 applies it too.
    #[serde(default)]
    pub visibility: AttackVisibility,
    /// Unit validator checked before the node runs.
    #[serde(default)]
    pub require: Option<TargetFilter>,
}

/// `ApplyStatus` or `RemoveStatus`: a status key of `statuses.ron`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StatusRefDef {
    /// The status key.
    pub status: String,
    /// The unit it acts on: the context's target (default) or its caster (plan
    /// `2026-12-08-control-spells` D-2).
    #[serde(default)]
    pub unit: EffectUnit,
    /// Unit validator checked before the node runs.
    #[serde(default)]
    pub require: Option<TargetFilter>,
}

/// One vital's change of a [`ModifyVitalsDef`]: `change + change_fraction × current`, then the
/// vital is clamped to `0..=max`.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VitalChange {
    /// Points added (negative to remove).
    #[serde(default)]
    pub change: SimScalar,
    /// Fraction of the current value added, `-1..=1`.
    #[serde(default)]
    pub change_fraction: SimScalar,
}

/// `ModifyVitals`: changes life, shields or energy of the target unit (`CEffectModifyUnit`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModifyVitalsDef {
    /// Change to life.
    #[serde(default)]
    pub life: Option<VitalChange>,
    /// Change to shields.
    #[serde(default)]
    pub shields: Option<VitalChange>,
    /// Change to energy.
    #[serde(default)]
    pub energy: Option<VitalChange>,
    /// Unit validator checked before the node runs.
    #[serde(default)]
    pub require: Option<TargetFilter>,
}

/// `CancelOrders`: clears the target's orders, hold, target, route and weapon swing
/// (`CEffectCancelOrder`); a mode channel continues.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CancelOrdersDef {
    /// Whether a burrowed mode is left at once, with no channel (`InstantUnburrow`).
    #[serde(default)]
    pub force_unburrow: bool,
    /// Whether the target's own spell channel ends too (`ChannelEnd::Stopped`), as 5.0.14's
    /// `IssueOrder stop` does; `false` (the default) keeps it, as `CEffectCancelOrder` without
    /// its `Uninterruptible` flag does (plan `2026-12-08-control-spells` D-2, V-2).
    #[serde(default)]
    pub stop_channel: bool,
    /// Whether a unit whose modes change its plane is then ordered back to the stance of the
    /// plane it holds now, queued after a mode channel that runs (5.0.14's
    /// `YoinkIssueFighterModeOrder` and `YoinkIssueAssaultModeOrder` on an abducted Viking; plan
    /// `2026-12-12-sc2-mechanic-gaps` D-9, Y1–Y5). `false` (the default) issues nothing.
    #[serde(default)]
    pub restore_plane: bool,
    /// Unit validator checked before the node runs.
    #[serde(default)]
    pub require: Option<TargetFilter>,
}

/// `QueueLarvaInject`: queues an inject on the target, a completed larva spawner (5.0.14
/// `SpawnMutantLarvaApplyTimerBehavior` with the stacking `QueenSpawnLarvaHiddenStack`; plan
/// `2026-12-02-morphs-larva-warpin-power` D-10). The first inject of an empty queue runs at once;
/// each later one waits for the injects before it and then for `stack_gap_ticks` more. When an
/// inject's `delay_ticks` have passed, `count` larva are released by the target's spawn rule.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueueLarvaInjectDef {
    /// Larva released when the inject expires (`QueenSpawnLarva` `Count 3`, `voidmulti`
    /// EffectData:866–868); at least 1.
    pub count: u8,
    /// Exact ticks from the start of the inject to its release (`QueenSpawnLarvaTimer`
    /// `Duration 40`: 714.286); positive.
    pub delay_ticks: SimScalar,
    /// Exact ticks between the end of one queued inject and the start of the next
    /// (`SpawnLarvaDelay` `PeriodicPeriodArray 0.0625`: 1.116); at least zero.
    #[serde(default)]
    pub stack_gap_ticks: SimScalar,
    /// Unit validator checked before the node runs.
    #[serde(default)]
    pub require: Option<TargetFilter>,
}

/// `Displace`: flies the target unit in a straight line to `to` over `flight_ticks`, then runs
/// `on_land` on it (a missile that launches the target unit).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DisplaceDef {
    /// The destination.
    #[serde(default)]
    pub to: DisplaceDestination,
    /// Flight time in ticks, `1..=250`.
    pub flight_ticks: u16,
    /// Whether a tether is presented from the caster during the flight.
    #[serde(default)]
    pub tether: bool,
    /// Node run on the unit when it lands.
    #[serde(default)]
    pub on_land: Option<Box<EffectNodeDef>>,
    /// Unit validator checked before the node runs.
    #[serde(default)]
    pub require: Option<TargetFilter>,
}

/// `Teleport`: moves a unit of the context to the cast's target point at once (5.0.14
/// `CEffectTeleport` with `TargetLocation` the cast's point, the Hyperjump's `HyperjumpTeleport`;
/// plan `2026-12-15-hellbat-archon-battlecruiser` D-8, V-9). A point off the map is first drawn
/// to the nearest point of the map when that lies within `spawn_range` (else nothing moves);
/// the unit then lands at the first place its body fits for its plane within
/// `placement_range` of that point, as a teleport ability places its unit. Its orders stay
/// (`ClearQueuedOrders 0`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TeleportDef {
    /// The unit it moves: the context's target (default) or its caster.
    #[serde(default)]
    pub unit: EffectUnit,
    /// Greatest distance from the point, world units, at which the unit may land
    /// (`PlacementRange`); at least zero.
    pub placement_range: SimScalar,
    /// Greatest distance, world units, by which a point off the map is drawn onto it (the
    /// precursor's `SpawnRange`); at least zero.
    pub spawn_range: SimScalar,
    /// Unit validator checked before the node runs.
    #[serde(default)]
    pub require: Option<TargetFilter>,
}

/// `EnumPassengers`: runs `child` on each live passenger aboard the target carrier, in boarding
/// order (5.0.14 `CEffectEnumTransport`; plan `2026-12-09-bunker-garrison` D-8, B-334). The one
/// path by which an effect reaches cargo: the passenger is exempt from the hidden test for
/// `child` itself, and every other rule of `child`'s validator applies.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnumPassengersDef {
    /// The node run on each passenger.
    pub child: Box<EffectNodeDef>,
    /// Unit validator checked on the carrier before the node runs.
    #[serde(default)]
    pub require: Option<TargetFilter>,
}

/// One authored effect node, written inline or referenced by name with [`Self::Use`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EffectNodeDef {
    /// Runs children in order.
    Set(SetDef),
    /// Runs a child per unit found around a point.
    Search(SearchDef),
    /// Creates a pulsing instance.
    Persistent(PersistentDef),
    /// Launches a missile.
    LaunchMissile(LaunchMissileDef),
    /// Deals spell damage.
    Damage(DamageDef),
    /// Applies a status.
    ApplyStatus(StatusRefDef),
    /// Removes a status.
    RemoveStatus(StatusRefDef),
    /// Changes vitals.
    ModifyVitals(ModifyVitalsDef),
    /// Cancels the target's orders.
    CancelOrders(CancelOrdersDef),
    /// Moves the target unit.
    Displace(DisplaceDef),
    /// Queues a larva inject on the target.
    QueueLarvaInject(QueueLarvaInjectDef),
    /// Runs a child on each passenger of the target carrier.
    EnumPassengers(EnumPassengersDef),
    /// Moves a unit of the context to the cast's target point (plan
    /// `2026-12-15-hellbat-archon-battlecruiser` D-8).
    Teleport(TeleportDef),
    /// A reference to a named node, resolved and erased at load.
    Use(String),
}

/// One named entry of `ability_effects.ron`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectDef {
    /// Unique key other entries, statuses and abilities name it by.
    pub name: String,
    /// The node.
    pub node: EffectNodeDef,
}

fn one() -> SimScalar {
    SimScalar::ONE
}

/// The default floor of a reduced weapon range: 0.1 world units, the game's melee range
/// (plan SU-2). Computed by division so no float enters.
fn default_range_floor() -> SimScalar {
    SimScalar::ONE.saturating_div(SimScalar::from_i32(10))
}

/// A timed per-unit effect of `statuses.ron` (`CBehaviorBuff`; plan D-3, D-20).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent modification flags of one buff, each read by a different system"
)]
pub struct StatusSpec {
    /// Unique key effects name it by.
    pub name: String,
    /// Exact lifetime in ticks from the (re)application; positive.
    pub duration_ticks: SimScalar,
    /// Exact ticks between pulses; present exactly when `periodic_effect` is, at least 1.
    #[serde(default)]
    pub period_ticks: Option<SimScalar>,
    /// Effect key run on the bearer at the first application.
    #[serde(default)]
    pub initial_effect: Option<String>,
    /// Effect key run on the bearer at each pulse.
    #[serde(default)]
    pub periodic_effect: Option<String>,
    /// Movement speed multiplier, non-negative: below 1 slows, above 1 speeds up (plan
    /// `2026-11-05-sc2-deviation-fixes` Amendment 31, D-31-5).
    #[serde(default = "one")]
    pub move_speed_factor: SimScalar,
    /// Range change of ranged (non-melee) weapons, world units.
    #[serde(default)]
    pub ranged_weapon_range_delta: SimScalar,
    /// Range change of every weapon, world units.
    #[serde(default)]
    pub weapon_range_delta: SimScalar,
    /// The least range a reduction leaves, world units.
    #[serde(default = "default_range_floor")]
    pub range_floor: SimScalar,
    /// The bearer cannot move, attack or cast.
    #[serde(default)]
    pub stun: bool,
    /// The bearer is seen through cloak and burrow.
    #[serde(default)]
    pub reveal: bool,
    /// The bearer does not detect.
    #[serde(default)]
    pub suppress_detection: bool,
    /// The bearer neither pushes nor is pushed.
    #[serde(default)]
    pub suppress_collision: bool,
    /// The bearer cannot board a transport.
    #[serde(default)]
    pub suppress_boarding: bool,
    /// The bearer cannot blink.
    #[serde(default)]
    pub suppress_blink: bool,
    /// The bearer takes no damage (5.0.14 `StateFlags Invulnerable`; the Hyperjump's out, transit
    /// and arrival; plan `2026-12-15-hellbat-archon-battlecruiser` D-8): weapons and areas strike
    /// it for nothing and no effect node's validator admits it.
    #[serde(default)]
    pub invulnerable: bool,
    /// No weapon, acquisition or ability admits the bearer as a target (5.0.14 `StateFlags
    /// Untargetable`; plan D-8); an attack already aimed at it loses it as a vanished target.
    #[serde(default)]
    pub untargetable: bool,
    /// The bearer neither walks nor turns, nor acts of its own accord, while its orders wait (the
    /// Hyperjump's `SuppressMoving`, `SuppressTurning` and `SuppressAttack` holds; plan D-8). Unlike
    /// [`Self::stun`] it ends no channel.
    #[serde(default)]
    pub suppress_moving: bool,
    /// An effect key of `ability_effects.ron` run when the status runs out by itself, not when it
    /// is removed (5.0.14 `CBehaviorBuff` `ExpireEffect`; plan D-8), with the context the status
    /// was applied with. Validation keeps the chain of statuses it applies acyclic.
    #[serde(default)]
    pub expire_effect: Option<String>,
    /// The bearer starts no weapon swing; it still moves, acquires and casts, and a swing it
    /// had started goes on (5.0.14 `StateFlags SuppressAttack`; plan
    /// `2026-11-05-sc2-deviation-fixes` Amendment 31, D-31-4).
    #[serde(default)]
    pub suppress_attack: bool,
    /// Whether the status belongs to the channel of the ability whose walk applied it (5.0.14
    /// `BuffFlags Channeled` / `Channeling`; plan `2026-12-08-control-spells` D-1 rule 2):
    /// ending that caster's channel removes it from every unit. Applied outside a channel, it
    /// runs its duration as any status does.
    #[serde(default)]
    pub channelled: bool,
    /// The plane the bearer is in for targeting, hits, splash, searches and sight while the
    /// status lasts (5.0.14 `PlaneDelta`, e.g. Graviton Beam's lift to the air; plan
    /// `2026-12-08-control-spells` D-5). `None` leaves the bearer's own plane. Its body, motion,
    /// collision, pathing and transport keep the body's layer.
    #[serde(default)]
    pub plane: Option<TargetPlane>,
    /// The bearer's owner cannot command it: every order naming it is dropped from the command
    /// (5.0.14 `StateFlags Uncommandable`; plan `2026-12-08-control-spells` D-6).
    #[serde(default)]
    pub uncommandable: bool,
    /// Energy per tick added to the bearer's archetype regeneration; the sum is clamped at
    /// zero, so a negative delta equal to the rate stops regeneration (5.0.14
    /// `VitalRegenArray`; plan `2026-12-08-control-spells` D-6). Read as the unit catalog
    /// reads `energy_regen_per_tick`, so a delta of the same magnitude cancels a rate exactly.
    #[serde(default, deserialize_with = "SimScalar::deserialize_as_f32_rate")]
    pub energy_regen_delta_per_tick: SimScalar,
    /// Factor applied to each weapon strike on the bearer from an attacker in the air plane, at
    /// least zero; 1 (the default) leaves every strike untouched (5.0.14 `DamageResponse`
    /// `ModifyFraction` with `Kind Spell` off and validator `TargetIsNotGround`, Microbial
    /// Shroud; plan `2026-12-08-control-spells` D-8). Spell damage is never scaled.
    #[serde(default = "one")]
    pub air_weapon_damage_factor: SimScalar,
    /// Damage points added to each ranged weapon strike on the bearer before its shields and
    /// armour; negative protects it, 0 (the default) leaves every strike untouched. A reduced
    /// strike still deals at least 0.5 (5.0.14 `DamageResponse` `ModifyAmount` with `Kind` `Spell`,
    /// `Melee` and `Splash` off, Guardian Shield). A strike is ranged when its weapon is not
    /// [`crate::WeaponSpec::melee`] and it is the weapon's own strike, not its round splash; spell
    /// damage never is.
    #[serde(default)]
    pub ranged_weapon_damage_delta: SimScalar,
    /// How fast the bearer produces: each tick counts as this many ticks for the front job of its
    /// queue (a unit, a research, a structure's morph), for its warp charge and for its natural
    /// larva spawn; at least zero, 1 (the default) is the plain speed (5.0.14
    /// `RateMultiplierArray` `Queueable`, `Progress`, `Morph`, `Charge` and `Spawn`, Chrono Boost).
    #[serde(default = "one")]
    pub production_rate_factor: SimScalar,
    /// How the bearer is drawn raised (presentation only: no tick decision reads it, and it is
    /// neither folded nor hashed; plan `2026-12-08-control-spells` D-6, D-11).
    #[serde(default)]
    pub lift: Option<LiftSpec>,
    /// The bearer passes to the player of the context that applied the status while it lasts,
    /// and returns to its owner when it goes (5.0.14 `Player Caster`, Neural Parasite; plan
    /// `2026-12-08-control-spells` D-7). Validation requires such a status to be `channelled`.
    #[serde(default)]
    pub transfers_control: bool,
    /// The bearer neither loads nor unloads as a transport (5.0.14 disables `CAbilTransport`
    /// under Neural Parasite; plan `2026-12-08-control-spells` D-7).
    #[serde(default)]
    pub suppress_transport: bool,
    /// The bearer starts no morph, warp-in or construction (plan `2026-12-08-control-spells`
    /// D-7; 5.0.14 disables only `CAbilSpecialize`, so the rest is bug B-326).
    #[serde(default)]
    pub suppress_morph: bool,
    /// The status is never applied: an archetype carries it always through
    /// `ArchetypeCapabilities::innate_statuses` (5.0.14 `BehaviorArray` buffs such as the
    /// Ultralisk's `Frenzy`; plan `2026-12-08-control-spells` D-9). Validation refuses a
    /// modifier, pulse or presentation on it and any effect that applies it.
    #[serde(default)]
    pub innate_only: bool,
    /// Presentation flags the status raises.
    #[serde(default)]
    pub presentation: Vec<StatusKind>,
}

impl StatusSpec {
    /// A status named `name` lasting `duration_ticks` that changes nothing: every other field
    /// as `statuses.ron` reads it when omitted.
    #[must_use]
    pub fn neutral(name: String, duration_ticks: SimScalar) -> Self {
        Self {
            name,
            duration_ticks,
            period_ticks: None,
            initial_effect: None,
            periodic_effect: None,
            move_speed_factor: one(),
            ranged_weapon_range_delta: SimScalar::ZERO,
            weapon_range_delta: SimScalar::ZERO,
            range_floor: default_range_floor(),
            stun: false,
            reveal: false,
            suppress_detection: false,
            suppress_collision: false,
            suppress_boarding: false,
            suppress_blink: false,
            suppress_attack: false,
            invulnerable: false,
            untargetable: false,
            suppress_moving: false,
            expire_effect: None,
            channelled: false,
            plane: None,
            uncommandable: false,
            energy_regen_delta_per_tick: SimScalar::ZERO,
            air_weapon_damage_factor: one(),
            ranged_weapon_damage_delta: SimScalar::ZERO,
            production_rate_factor: one(),
            lift: None,
            transfers_control: false,
            suppress_transport: false,
            suppress_morph: false,
            innate_only: false,
            presentation: Vec::new(),
        }
    }
}

/// How a status draws its bearer raised off the ground (5.0.14 `CBehaviorBuff` `Height` and
/// `HeightTime`; plan `2026-12-08-control-spells` D-6, D-11). Presentation only.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LiftSpec {
    /// The height the bearer is drawn at once risen, world units, positive.
    pub height: SimScalar,
    /// Ticks the rise takes from the tick the status first appears, positive.
    pub rise_ticks: SimScalar,
    /// Ticks the fall takes after the status goes, positive.
    pub fall_ticks: SimScalar,
}

/// Placement of an ability's origin near the caster (plan D-6; `StarCraft` II's placeholder
/// `CEffectCreateUnit` with `SpawnOffset` and `SpawnRange`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OriginPlacement {
    /// Distance in world units ahead of the caster along its heading where the search starts.
    pub forward_offset: SimScalar,
    /// Greatest distance in world units from that start a placement may take.
    pub search_range: SimScalar,
}

/// What an effect node acts on (plan D-15).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EffectTarget {
    /// A point in world units.
    Point(SimVec2),
    /// A unit.
    Unit(EntityId),
}

/// The locations an effect node runs with: the counterpart of the editor's caster, source,
/// target and origin (plan D-15). Hashed wherever an instance stores it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct EffectContext {
    /// The caster's owner at the cast; alliance filters are relative to it.
    pub owner: PlayerId,
    /// The casting unit, if any.
    pub caster: Option<EntityId>,
    /// The ability that started the tree.
    pub ability: AbilitySource,
    /// The point captured at the cast: the ability's placed origin, else the caster's position.
    pub origin: SimVec2,
    /// Where the current target was produced from (a search's centre, a missile's contact
    /// point); the flee origin of damage responses.
    pub source_point: SimVec2,
    /// What the node acts on.
    pub target: EffectTarget,
    /// The root cast's target point, world units, carried unchanged through every node,
    /// status and persistent of the walk (plan `2026-12-15-hellbat-archon-battlecruiser` D-8):
    /// `Some` for a cast aimed at a point, `None` otherwise. A `Teleport` node lands there.
    pub cast_point: Option<SimVec2>,
}

impl EffectContext {
    /// The same context acting on `target`, produced from `source_point`.
    #[must_use]
    pub const fn retarget(self, target: EffectTarget, source_point: SimVec2) -> Self {
        Self {
            source_point,
            target,
            ..self
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn omitted_filter_fields_admit_everything() {
        let filter: TargetFilter = ron::from_str("()").expect("invariant: a valid empty filter");
        assert_eq!(filter, TargetFilter::default());
        assert_eq!(filter.planes, vec![TargetPlane::Ground, TargetPlane::Air]);
    }

    #[test]
    fn a_nested_tree_parses_with_inline_nodes_and_references() {
        let text = r#"(name: "root", node: LaunchMissile((
            to: TargetPoint, speed: Some(0.672), view: Projectile,
            impact: Search((radius: 2.25, filter: (alliance: Enemy, structures: Exclude),
                child: Set((children: [ApplyStatus((status: "s")), Use("other"),
                    Damage((amount: 0.0, responses: (acquire: true, flee: true)))])))))))"#;
        let def: EffectDef = ron::from_str(text).expect("invariant: a valid tree");
        let missile = match def.node {
            EffectNodeDef::LaunchMissile(missile) => Some(missile),
            _ => None,
        }
        .expect("invariant: the root is a missile");
        let search = match *missile.impact {
            EffectNodeDef::Search(search) => Some(search),
            _ => None,
        }
        .expect("invariant: the impact is a search");
        assert_eq!(search.filter.alliance, FilterAlliance::Enemy);
        assert_eq!(search.filter.structures, StructureRule::Exclude);
        let set = match *search.child {
            EffectNodeDef::Set(set) => Some(set),
            _ => None,
        }
        .expect("invariant: the child is a set");
        assert_eq!(set.children.len(), 3);
        assert_eq!(set.children[1], EffectNodeDef::Use("other".to_owned()));
    }

    /// Plan `2026-12-08-control-spells` D-9: `StatusSpec::neutral` is exactly a status whose
    /// omitted fields take their defaults, so a mark-only check compares against it.
    #[test]
    fn the_neutral_status_equals_omitted_fields() {
        let parsed: StatusSpec =
            ron::from_str(r#"(name: "s", duration_ticks: 2.0)"#).expect("invariant: valid");
        assert_eq!(
            parsed,
            StatusSpec::neutral("s".to_owned(), SimScalar::from_i32(2))
        );
        let filter: TargetFilter =
            ron::from_str(r#"(without_statuses: ["a", "b"])"#).expect("invariant: valid");
        assert_eq!(
            filter.without_statuses,
            vec!["a".to_owned(), "b".to_owned()]
        );
    }

    #[test]
    fn status_defaults_are_neutral() {
        let spec: StatusSpec =
            ron::from_str(r#"(name: "s", duration_ticks: 11.901786)"#).expect("invariant: valid");
        assert_eq!(spec.move_speed_factor, SimScalar::ONE);
        assert_eq!(spec.range_floor, default_range_floor());
        assert!(!spec.stun && !spec.reveal && spec.period_ticks.is_none());
    }

    /// Plan `2026-11-27-launch-and-spell-visibility` D-1: a spell damage or missile that leaves
    /// its visibility out reads the engine default of `CEffectDamage` and `CEffectLaunchMissile`,
    /// a snapshot (`core` EffectData:62, :102); an authored value reads as written.
    #[test]
    fn spell_visibility_defaults_to_a_snapshot_and_reads_its_cases(
    ) -> Result<(), ron::error::SpannedError> {
        use crate::weapon::AttackVisibility;
        let damage: DamageDef = ron::from_str("(amount: 1.0)")?;
        assert_eq!(damage.visibility, AttackVisibility::Snapshot);
        let damage: DamageDef = ron::from_str("(amount: 1.0, visibility: Hidden)")?;
        assert_eq!(damage.visibility, AttackVisibility::Hidden);
        let missile = |visibility: &str| {
            ron::from_str::<LaunchMissileDef>(&format!(
                r#"(to: TargetUnit, speed: Some(1.0), impact: Use("hit"){visibility})"#
            ))
        };
        assert_eq!(missile("")?.visibility, AttackVisibility::Snapshot);
        assert_eq!(
            missile(", visibility: Visible(reveal_ticks: 54)")?.visibility,
            AttackVisibility::Visible { reveal_ticks: 54 }
        );
        Ok(())
    }

    #[test]
    fn retarget_keeps_owner_caster_ability_and_origin() {
        let context = EffectContext {
            owner: PlayerId(1),
            caster: Some(EntityId(4)),
            ability: AbilitySource::default(),
            origin: SimVec2::from_i32(1, 2),
            source_point: SimVec2::from_i32(3, 4),
            target: EffectTarget::Point(SimVec2::from_i32(5, 6)),
            cast_point: None,
        };
        let moved = context.retarget(EffectTarget::Unit(EntityId(9)), SimVec2::from_i32(7, 8));
        assert_eq!(moved.owner, context.owner);
        assert_eq!(moved.caster, context.caster);
        assert_eq!(moved.origin, context.origin);
        assert_eq!(moved.target, EffectTarget::Unit(EntityId(9)));
        assert_eq!(moved.source_point, SimVec2::from_i32(7, 8));
    }
}
