//! The spell catalog: `statuses.ron` and `ability_effects.ron`, flattened and validated.
//!
//! # Responsibility
//! Parses the two shared spell tables (plan `2026-11-10-spellcaster-mechanics`, Amendment 1,
//! D-3, D-17, D-18, D-20), interns statuses to [`StatusId`] and effect nodes to [`EffectId`],
//! flattens every effect tree into one read-only arena with child ranges, computes the
//! per-node [`EffectFacts`] once, and rejects every unsupported shape with a typed
//! [`CatalogError`] before any world exists.
//!
//! # How it fits
//! [`super::RuntimeCatalogs`] loads both files and hands the result to the unit catalog
//! ([`super::UnitCatalog::set_spell_catalog`]), which checks the abilities that name an effect
//! root. The engine in `crate::effects` reads the arena by id and never allocates per walk.
//!
//! # Invariants
//! - Ids are dense and assigned in name order: statuses by name; named effect nodes by name,
//!   then inline nodes depth-first pre-order under their named parent, parents in name order.
//!   Reordering the files' entries changes no id.
//! - `Use` is resolved and erased: no arena node refers to a name.
//! - After a successful load the graph of child edges plus `ApplyStatus` → status effect edges
//!   is acyclic, every synchronous chain is at most [`MAX_EFFECT_DEPTH`] nodes, no `Search`
//!   reaches another `Search` synchronously, and every reached node gets the target kind it
//!   needs (D-15).

mod checks;
mod flatten;
#[cfg(test)]
mod tests;

use crate::error::{SimCoreError, SimResult};
use serde::Deserialize;
use sim_types::{
    AbilityEffectSpec, AbilitySpec, AbilityTargetKind, AttackVisibility, AttributeBonuses,
    AttributeFlags, DamageResponses, EffectAnchor, EffectDef, EffectId, EffectUnit, FilterAlliance,
    GarrisonRule, MissileView, RevealDef, SimScalar, StatusId, StatusSpec, StructureRule,
    VitalChange, MAX_FILTER_STATUSES,
};
use std::collections::BTreeMap;
use thiserror::Error;

/// The longest synchronous chain of one walk, in nodes. The deepest walk of the four planned
/// spells, Psionic Storm's cast walk `Persistent → Search → ApplyStatus → Damage`, is 4; 8
/// leaves room for one more level of nesting on each side and sizes the engine's fixed stack.
pub const MAX_EFFECT_DEPTH: usize = 8;
/// The most children of one `Set`: the widest set of the planned spells has 3 (Abduct's and
/// Fungal Growth's); the editor's sets in the four chains stay below 8.
pub const MAX_SET_CHILDREN: usize = 8;
/// The most distinct nodes reachable from one named node, status effects counted: Abduct, the
/// largest planned tree, reaches 7. It bounds the work of a walk per unit found.
pub const MAX_TREE_NODES: usize = 64;
/// The most nodes of the whole flattened arena; far below `u16::MAX` so ids fit with margin.
pub const MAX_EFFECT_NODES: usize = 4096;
/// The largest search radius in world units: larger than any `StarCraft` II spell area (the
/// largest planned is 2.25) and the spatial grid's query stays local.
pub const MAX_SEARCH_RADIUS: i32 = 16;
/// The greatest `max_count` of a search.
pub const MAX_SEARCH_COUNT: u16 = 256;
/// The most pulses of a persistent (Blinding Cloud has 15).
pub const MAX_PERSISTENT_COUNT: u16 = 1024;
/// The fastest missile in world units per tick (the fastest planned is 1.05).
pub const MAX_MISSILE_SPEED: i32 = 16;
/// The longest displacement flight in ticks (ten Faster seconds; Abduct flies 18).
pub const MAX_FLIGHT_TICKS: u16 = 250;

/// The slowest missile in world units per tick: 0.01, written as a quotient so no float enters.
#[must_use]
pub fn min_missile_speed() -> SimScalar {
    SimScalar::ONE.saturating_div(SimScalar::from_i32(100))
}

/// A typed failure of the spell catalog (plan D-15, D-17), of a stance's authored orders
/// (plan `2026-11-24-attack-orders` D-1), of a structure's hidden harvesters (plan
/// `2026-11-24-hidden-harvesters` D-1), or of a unit's raised-body look (plan
/// `2026-11-28-raised-bubble-mist-pillar` D-1), of an archetype's autocasts (plan
/// `2026-12-07-autocast-toggle` D-1), of a permanent cloak (plan
/// `2026-12-09-permanent-cloak-and-thor-modes` D-1), or of an archetype's builder spec (plan
/// `2026-12-10-faction-construction` D-1).
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CatalogError {
    /// `raised_body` is only allowed on `ShapeKind::UnitSphere` archetypes; structures and
    /// building domes refuse it (plan `2026-11-28-raised-bubble-mist-pillar` D-1).
    #[error("'{definition}' carries `raised_body`, which requires `ShapeKind::UnitSphere`")]
    RaisedBodyRequiresUnitSphere {
        /// The archetype's slug.
        definition: String,
    },
    /// A positive `raised_body` field was zero or negative (plan
    /// `2026-11-28-raised-bubble-mist-pillar` D-1).
    #[error("'{definition}' raised_body.{field} must be strictly positive")]
    RaisedBodyNotPositive {
        /// The archetype's slug.
        definition: String,
        /// The field path within `raised_body`.
        field: &'static str,
    },
    /// `raised_body.hover_height` did not exceed the archetype's `drawn_radius` (plan
    /// `2026-11-28-raised-bubble-mist-pillar` D-1).
    #[error("'{definition}' raised_body.hover_height must exceed drawn_radius")]
    RaisedBodyHoverTooLow {
        /// The archetype's slug.
        definition: String,
    },
    /// `raised_body.pillar.top_radius` exceeded the archetype's `drawn_radius` (plan
    /// `2026-11-28-raised-bubble-mist-pillar` D-1).
    #[error("'{definition}' raised_body.pillar.top_radius must not exceed drawn_radius")]
    RaisedBodyTopExceedsBubble {
        /// The archetype's slug.
        definition: String,
    },
    /// `raised_body.pillar.foot_radius` was not strictly positive (plan
    /// `2026-11-28-raised-bubble-mist-pillar` D-1).
    #[error("'{definition}' raised_body.pillar.foot_radius must be strictly positive")]
    RaisedBodyFootRadiusNotPositive {
        /// The archetype's slug.
        definition: String,
    },
    /// `raised_body.pillar.spread` was below `1` (plan
    /// `2026-11-28-raised-bubble-mist-pillar` D-1).
    #[error("'{definition}' raised_body.pillar.spread must be at least 1")]
    RaisedBodySpreadTooSmall {
        /// The archetype's slug.
        definition: String,
    },
    /// `raised_body.pillar.lean_limit` was negative (plan
    /// `2026-11-28-raised-bubble-mist-pillar` D-1).
    #[error("'{definition}' raised_body.pillar.lean_limit must be nonnegative")]
    RaisedBodyNegativeLeanLimit {
        /// The archetype's slug.
        definition: String,
    },
    /// `raised_body.muzzle.drop` exceeded `1` (plan
    /// `2026-11-28-raised-bubble-mist-pillar` D-1).
    #[error("'{definition}' raised_body.muzzle.drop must be at most 1")]
    RaisedBodyMuzzleDropOutOfRange {
        /// The archetype's slug.
        definition: String,
    },
    /// `raised_body.muzzle.reach` exceeded `1` (plan
    /// `2026-11-28-raised-bubble-mist-pillar` D-1).
    #[error("'{definition}' raised_body.muzzle.reach must be at most 1")]
    RaisedBodyMuzzleReachOutOfRange {
        /// The archetype's slug.
        definition: String,
    },
    /// A stance authors Scan Move as its A command without Hold Position. Both are commands of
    /// `StarCraft` II's `move` ability (`core` AbilData:555-557), so a stance with one has the
    /// other (plan `2026-11-24-attack-orders` D-1).
    #[error("'{definition}' stance '{stance}' has Scan Move without Hold Position; both are move commands")]
    ScanMoveWithoutHoldPosition {
        /// The archetype's slug.
        definition: String,
        /// The stance: `default_stance_orders`, or `modes.<mode name>.orders`.
        stance: String,
    },
    /// A structure hides its harvesters without being a gas extractor. In 5.0.14 the flag is a
    /// field of a resource behaviour (`CBehaviorResource` `Flags HideHarvesters`), so a structure
    /// that holds no resource cannot carry it (plan `2026-11-24-hidden-harvesters` D-1).
    #[error("'{definition}' hides its harvesters but is not a gas extractor")]
    HidesHarvestersWithoutExtractor {
        /// The structure's slug.
        definition: String,
    },
    /// A structure carries a builder spec (plan `2026-12-10-faction-construction` D-1): in 5.0.14
    /// `CAbilBuild` is a worker's ability, and a building lays nothing.
    #[error("'{definition}' is a structure but carries a builder spec")]
    BuilderOnStructure {
        /// The structure's slug.
        definition: String,
    },
    /// A consumed builder (`PeonRule::Consumed`) costs no supply (plan
    /// `2026-12-10-faction-construction` D-1): the builder's supply leaves the ledger when it
    /// enters its foundation and returns on a cancel (D-4), so it must have one.
    #[error("'{definition}' is a consumed builder but costs no supply")]
    ConsumedBuilderWithoutSupply {
        /// The unit's slug.
        definition: String,
    },
    /// A maintained builder (`PeonRule::Maintained`) lays from the site's centre
    /// (`BuildApproach::Centre`; plan `2026-12-10-faction-construction` D-1): it works for the
    /// whole build, and from the centre it would stand inside its own footprint.
    #[error("'{definition}' is a maintained builder that works from the site's centre")]
    MaintainedFromCentre {
        /// The unit's slug.
        definition: String,
    },
    /// An effect key names no entry of `ability_effects.ron`.
    #[error("'{referenced_by}' names unknown effect '{name}'")]
    UnknownEffect {
        /// The unknown key.
        name: String,
        /// The effect, status or ability that names it.
        referenced_by: String,
    },
    /// A status key names no entry of `statuses.ron`.
    #[error("'{referenced_by}' names unknown status '{name}'")]
    UnknownStatus {
        /// The unknown key.
        name: String,
        /// The effect or ability that names it.
        referenced_by: String,
    },
    /// Two effects share a name.
    #[error("duplicate effect '{name}'")]
    DuplicateEffect {
        /// The repeated name.
        name: String,
    },
    /// Two statuses share a name.
    #[error("duplicate status '{name}'")]
    DuplicateStatus {
        /// The repeated name.
        name: String,
    },
    /// Effects reach themselves through children, `Use` or status effects.
    #[error("effect cycle: {}", path.join(" -> "))]
    EffectCycle {
        /// The nodes of the cycle, its first node repeated at the end.
        path: Vec<String>,
    },
    /// A synchronous chain is longer than [`MAX_EFFECT_DEPTH`].
    #[error("effect '{root}' runs {depth} nodes deep in one walk (at most {MAX_EFFECT_DEPTH})")]
    EffectTreeTooDeep {
        /// The node that starts the chain.
        root: String,
        /// The chain's length in nodes.
        depth: usize,
    },
    /// A `Set` has no child.
    #[error("set '{effect}' has no child")]
    EmptySet {
        /// The set.
        effect: String,
    },
    /// A `Set` has more than [`MAX_SET_CHILDREN`] children.
    #[error("set '{effect}' has {len} children (at most {MAX_SET_CHILDREN})")]
    SetTooWide {
        /// The set.
        effect: String,
        /// Its child count.
        len: usize,
    },
    /// More than [`MAX_TREE_NODES`] nodes are reachable from one named node.
    #[error("effect '{root}' reaches {nodes} nodes (at most {MAX_TREE_NODES})")]
    EffectTreeTooLarge {
        /// The named node.
        root: String,
        /// The nodes it reaches, itself included.
        nodes: usize,
    },
    /// The flattened arena holds more than [`MAX_EFFECT_NODES`] nodes.
    #[error("the effect catalog has more than {MAX_EFFECT_NODES} nodes")]
    TooManyEffectNodes,
    /// A `Search` is reached synchronously under another `Search`'s child.
    #[error("search '{inner}' runs inside search '{outer}'")]
    NestedSearch {
        /// The enclosing search.
        outer: String,
        /// The search it reaches.
        inner: String,
    },
    /// An `EnumPassengers` is reached synchronously under another's child (plan
    /// `2026-12-09-bunker-garrison` D-8), so one passenger buffer suffices.
    #[error("passenger enumeration '{inner}' runs inside passenger enumeration '{outer}'")]
    NestedEnumPassengers {
        /// The enclosing enumeration.
        outer: String,
        /// The enumeration it reaches.
        inner: String,
    },
    /// A search radius or count is out of bounds.
    #[error("search '{effect}': {reason}")]
    InvalidSearch {
        /// The search.
        effect: String,
        /// The violated bound.
        reason: &'static str,
    },
    /// A persistent's or status's period or count is out of bounds.
    #[error("'{definition}': {reason}")]
    InvalidPeriod {
        /// The persistent or status.
        definition: String,
        /// The violated bound.
        reason: &'static str,
    },
    /// A persistent's barrier is out of bounds, or the persistent cannot hold one.
    #[error("barrier of '{effect}': {reason}")]
    InvalidBarrier {
        /// The persistent.
        effect: String,
        /// The violated rule.
        reason: &'static str,
    },
    /// A persistent's reveal is out of bounds, or the persistent cannot hold one.
    #[error("reveal of '{effect}': {reason}")]
    InvalidReveal {
        /// The persistent.
        effect: String,
        /// What is wrong.
        reason: &'static str,
    },
    /// A persistent has neither an initial nor a periodic effect, nor a barrier or a reveal.
    #[error("persistent '{effect}' runs nothing")]
    EmptyPersistent {
        /// The persistent.
        effect: String,
    },
    /// A missile speed is outside `0.01..=16` world units per tick.
    #[error("missile '{effect}' speed must be between 0.01 and {MAX_MISSILE_SPEED} per tick")]
    InvalidMissileSpeed {
        /// The missile.
        effect: String,
    },
    /// A missile's phases break a rule of the weapon missile's movers, or it sets both or
    /// neither of a constant speed and phases (plan `2026-12-13-sc2-ability-mode-and-slop-gaps`
    /// D-8).
    #[error("missile '{effect}' phases are invalid: {reason}")]
    InvalidMissilePhases {
        /// The missile.
        effect: String,
        /// The rule broken.
        reason: &'static str,
    },
    /// A displacement's flight is outside `1..=250` ticks.
    #[error("displacement '{effect}' must fly 1 to {MAX_FLIGHT_TICKS} ticks")]
    InvalidDisplacement {
        /// The displacement.
        effect: String,
    },
    /// A larva inject releases no larva, has no positive delay, or a negative stack gap (plan
    /// `2026-12-02-morphs-larva-warpin-power` D-10).
    #[error("larva inject '{effect}' must release at least one larva after a positive delay")]
    InvalidLarvaInject {
        /// The inject.
        effect: String,
    },
    /// A teleport's placement or spawn range is negative (plan
    /// `2026-12-15-hellbat-archon-battlecruiser` D-8).
    #[error("teleport '{effect}' must have ranges of at least 0")]
    InvalidTeleport {
        /// The teleport.
        effect: String,
    },
    /// A spell damage or missile is `Visible` for no tick: it would reveal its caster to no one
    /// (plan `2026-11-27-launch-and-spell-visibility` D-1).
    #[error("'{effect}' {field}: a visible effect reveals its caster for at least one tick")]
    ZeroReveal {
        /// The damage or missile node.
        effect: String,
        /// The refused field.
        field: &'static str,
    },
    /// A damage amount or attribute bonus is negative.
    #[error("damage '{effect}' is negative")]
    NegativeDamage {
        /// The damage node.
        effect: String,
    },
    /// A vital change names no vital or a fraction outside `-1..=1`.
    #[error("vital change '{effect}': {reason}")]
    InvalidVitalChange {
        /// The node.
        effect: String,
        /// The violated rule.
        reason: &'static str,
    },
    /// A status value is out of bounds.
    #[error("status '{status}': {reason}")]
    InvalidStatus {
        /// The status.
        status: String,
        /// The violated rule.
        reason: &'static str,
    },
    /// A node that acts on a unit is reached with a point (D-15).
    #[error("effect '{effect}' needs a unit but is reached with a point from '{reached_from}'")]
    EffectTargetMismatch {
        /// The node.
        effect: String,
        /// The ability or node the point comes from.
        reached_from: String,
    },
    /// A `Displace` to the origin is reached from an ability without origin placement.
    #[error("ability '{ability}' reaches a displacement in '{effect}' but places no origin")]
    DisplaceWithoutOrigin {
        /// The ability's root effect.
        effect: String,
        /// The ability, as `archetype/ability`.
        ability: String,
    },
    /// An `Effect` ability is a `ToggleMode` ability: it targets neither a point, a unit nor its
    /// caster.
    #[error(
        "ability '{ability}' runs an effect but targets neither a point, a unit nor its caster"
    )]
    EffectAbilityNeedsTarget {
        /// The ability, as `archetype/ability`.
        ability: String,
    },
    /// An ability's spell channel, or an ability without one, breaks a rule of plan
    /// `2026-12-08-control-spells` D-0 and D-2.
    #[error("ability '{ability}': {reason}")]
    InvalidChannel {
        /// The ability, as `archetype/ability`.
        ability: String,
        /// The violated rule.
        reason: &'static str,
    },
    /// An ability's tree uses statuses against a rule of plan `2026-12-08-control-spells` D-5 or
    /// D-6: two plane-setting statuses, or an attack suppression on a caster with two weapons.
    #[error("ability '{ability}': {reason}")]
    InvalidStatusUse {
        /// The ability, as `archetype/ability`.
        ability: String,
        /// The violated rule.
        reason: &'static str,
    },
    /// A target filter names more statuses in `without_statuses` than
    /// [`MAX_FILTER_STATUSES`] (plan `2026-12-08-control-spells` D-2).
    #[error("'{referenced_by}': a filter names more than {MAX_FILTER_STATUSES} statuses")]
    TooManyFilterStatuses {
        /// The ability, mode or effect node whose filter it is.
        referenced_by: String,
    },
    /// An archetype's innate status is not an `innate_only` status, or an effect applies or
    /// removes an `innate_only` status (plan `2026-12-08-control-spells` D-9).
    #[error("'{definition}': {reason}")]
    InvalidInnateStatus {
        /// The archetype's slug, or the effect node.
        definition: String,
        /// The violated rule.
        reason: &'static str,
    },
    /// An archetype's autocast list breaks a rule (plan `2026-12-07-autocast-toggle` D-1).
    #[error("'{definition}' autocasts[{entry}]: {refusal}")]
    InvalidAutocast {
        /// The archetype's slug.
        definition: String,
        /// The entry's index in the archetype's `autocasts`.
        entry: usize,
        /// The rule it breaks.
        refusal: super::autocasts::AutocastRefusal,
    },
    /// An archetype's transport spec breaks a rule (plan `2026-12-07-transport-unload-cadence`
    /// D-1).
    #[error("'{definition}' transport: {refusal}")]
    InvalidTransport {
        /// The archetype's slug.
        definition: String,
        /// The rule it breaks.
        refusal: super::transport_validation::TransportRefusal,
    },
    /// An archetype's cliff traversal breaks a rule (plan
    /// `2026-12-10-cliff-walkers-and-jumpers` D-1).
    #[error("'{definition}' cliff traversal: {refusal}")]
    InvalidCliffTraversal {
        /// The archetype's slug.
        definition: String,
        /// The rule it breaks.
        refusal: super::cliff_validation::CliffTraversalRefusal,
    },
    /// The ground bodies' terrain radii are more, or larger, than the route layer serves
    /// (`catalog::terrain_radii`).
    #[error(
        "{distinct} terrain radii of ground units, the largest {largest:?} world units: at most \
         {} different ones of at most 3 can be routed",
        sim_map::fields::MAX_RADIUS_CLASSES
    )]
    TerrainRadii {
        /// How many different radii the catalog has.
        distinct: usize,
        /// The largest, world units.
        largest: SimScalar,
    },
    /// Two carriers of one shared hold disagree on a field of the hold's admission (plan
    /// `2026-12-09-nydus-network` D-1).
    #[error("{0}")]
    HoldSpecMismatch(Box<super::transport_validation::HoldMismatch>),
    /// A `ModifyTransport` upgrade targets a carrier of a shared hold (D-1): no 5.0.14 upgrade
    /// does, and it would make the hold's carriers disagree.
    #[error("'{upgrade}' ModifyTransport targets '{target}', a shared hold's carrier")]
    ModifyTransportOnHold {
        /// The upgrade's slug.
        upgrade: String,
        /// The targeted archetype's slug.
        target: String,
    },
    /// A `permanently_cloaked` archetype authors a mode with `is_cloaked: true`: a stance whose
    /// cloak the type already has (plan `2026-12-09-permanent-cloak-and-thor-modes` D-1).
    #[error("'{definition}' is permanently_cloaked, so modes.{mode}.is_cloaked must be false")]
    PermanentCloakWithCloakedMode {
        /// The archetype's slug.
        definition: String,
        /// The cloaked mode's name.
        mode: String,
    },
}

// PERFORMANCE RATIONALE:
// Why: A resolved filter sits in every flattened effect node, which is `Copy` and read by value
// in the walk's hot loop, and a cast or a zone resolves its filter each time it is tested.
// What: The statuses a filter refuses are held inline, at most `MAX_FILTER_STATUSES` of them,
// with their count, instead of in a `Vec`.
// Trade-off: A fixed bound on one filter's status list, checked with a typed error at load,
// against no allocation per resolution and a `Copy` node arena.
/// The statuses one [`ResolvedFilter`] refuses: up to [`MAX_FILTER_STATUSES`] ids, inline.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct StatusList {
    ids: [StatusId; MAX_FILTER_STATUSES],
    len: u8,
}

impl StatusList {
    /// The list of `ids`, or `None` when there are more than [`MAX_FILTER_STATUSES`].
    #[must_use]
    pub fn of(ids: &[StatusId]) -> Option<Self> {
        let mut list = Self::default();
        for &id in ids {
            *list.ids.get_mut(usize::from(list.len))? = id;
            list.len += 1;
        }
        Some(list)
    }

    /// The ids, in authored order.
    #[must_use]
    pub fn as_slice(&self) -> &[StatusId] {
        &self.ids[..usize::from(self.len)]
    }

    /// Whether the list names no status.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }
}

/// A [`sim_types::TargetFilter`] with its status keys resolved and its planes as flags.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent validator flags of the 5.0.14 filter (planes, larva spawner, \
              `HasNoCargo`, `NotWarpingIn`, excluded `Air`), each tested by one clause of \
              `passes_filter`"
)]
pub struct ResolvedFilter {
    /// Owners admitted, relative to the context's owner.
    pub alliance: FilterAlliance,
    /// Whether ground units pass.
    pub ground: bool,
    /// Whether air units pass.
    pub air: bool,
    /// The structure rule.
    pub structures: StructureRule,
    /// Statuses none of which the unit may carry, active or innate.
    pub without_statuses: StatusList,
    /// Attributes none of which the unit's archetype may have.
    pub without_attributes: AttributeFlags,
    /// Attributes every one of which the unit's archetype must have (plan
    /// `2026-12-16-heal-and-repair` D-7).
    pub with_attributes: AttributeFlags,
    /// Whether a unit not yet completed is refused (plan `2026-12-16-heal-and-repair` D-7).
    pub completed_only: bool,
    /// Whether only a completed unit whose archetype spawns larva passes.
    pub spawns_larva: bool,
    /// Whether only a unit whose archetype produces passes ([`UnitArchetype::produces`]).
    pub produces: bool,
    /// Whether only a unit carrying no passengers passes (`HasNoCargo`).
    pub without_cargo: bool,
    /// Whether a unit warping in is refused (`NotWarpingIn`).
    pub not_warping: bool,
    /// Whether a unit in the air plane is refused, one in both planes included (an excluded
    /// `Air` filter).
    pub without_air_plane: bool,
    /// The garrison-carrier rule (plan `2026-12-09-bunker-garrison` D-8).
    pub garrison: GarrisonRule,
    /// Whether a launched hangar member is refused (`NotInterceptor`).
    pub without_hangar_members: bool,
}

/// A resolved [`sim_types::BarrierDef`].
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct BarrierSpec {
    /// The disc's radius, world units.
    pub radius: SimScalar,
    /// How far a body inside is pushed out per tick, world units.
    pub push_per_tick: SimScalar,
    /// The attributes of the ground bodies that end the barrier by touching it.
    pub broken_by: AttributeFlags,
}

/// One flattened node kind (D-1, D-18). Children are ids into the same arena.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum EffectNode {
    /// Runs `len` children from `first` of the shared child slab, in order.
    Set {
        /// First index into the child slab.
        first: u16,
        /// Number of children.
        len: u8,
    },
    /// Runs `child` per unit found.
    Search {
        /// Radius in world units.
        radius: SimScalar,
        /// Whether a unit is found by its edge: its collision radius is added to `radius`.
        extend_by_unit_radius: bool,
        /// Units admitted.
        filter: ResolvedFilter,
        /// Greatest number of units, nearest first.
        max_count: Option<u16>,
        /// Whether it also ends the barriers its disc touches.
        breaks_barriers: bool,
        /// Node run per unit.
        child: EffectId,
    },
    /// Creates a pulsing instance.
    Persistent {
        /// Where it sits.
        anchor: EffectAnchor,
        /// Run at creation.
        initial: Option<EffectId>,
        /// Run at each pulse.
        periodic: Option<EffectId>,
        /// Exact ticks between pulses.
        period_ticks: SimScalar,
        /// Number of pulses.
        count: u16,
        /// Whether it is its ability's channel (plan `2026-12-08-control-spells` D-2).
        channelled: bool,
        /// The barrier that stands at its point while it lasts.
        barrier: Option<BarrierSpec>,
        /// The disc its owner sees around its point while it lasts.
        reveal: Option<RevealDef>,
    },
    /// Launches a missile.
    LaunchMissile {
        /// Fixed point or homing on a unit.
        to: EffectAnchor,
        /// Its speed law: one constant speed or a mover's phases.
        flight: MissileFlight,
        /// Presentation.
        view: MissileView,
        /// Run on arrival.
        impact: EffectId,
        /// What the launch shows of the caster to the owner of the unit it is aimed at.
        visibility: AttackVisibility,
        /// Whether it belongs to its ability's channel (plan `2026-12-08-control-spells` D-2).
        channelled: bool,
    },
    /// Deals spell damage.
    Damage {
        /// Damage points.
        amount: SimScalar,
        /// Extra damage per attribute.
        attribute_bonus: AttributeBonuses,
        /// Victim responses.
        responses: DamageResponses,
        /// What the damage shows of the caster to the struck unit's owner.
        visibility: AttackVisibility,
    },
    /// Applies a status.
    ApplyStatus {
        /// The status.
        status: StatusId,
        /// The unit of the context it acts on (plan `2026-12-08-control-spells` D-2).
        unit: EffectUnit,
    },
    /// Removes a status.
    RemoveStatus {
        /// The status.
        status: StatusId,
        /// The unit of the context it acts on.
        unit: EffectUnit,
    },
    /// Changes vitals.
    ModifyVitals {
        /// Life change.
        life: Option<VitalChange>,
        /// Shield change.
        shields: Option<VitalChange>,
        /// Energy change.
        energy: Option<VitalChange>,
    },
    /// Cancels the target's orders.
    CancelOrders {
        /// Leave a burrowed mode at once.
        force_unburrow: bool,
        /// End the target's own spell channel too (plan `2026-12-08-control-spells` D-2).
        stop_channel: bool,
        /// Order a plane-changing unit back to the stance of the plane it holds (plan
        /// `2026-12-12-sc2-mechanic-gaps` D-9).
        restore_plane: bool,
    },
    /// Queues a larva inject on the target spawner (plan `2026-12-02-morphs-larva-warpin-power`
    /// D-10).
    QueueLarvaInject {
        /// Larva released at expiry.
        count: u8,
        /// Exact ticks from the inject's start to its release.
        delay_ticks: SimScalar,
        /// Exact ticks a queued inject waits after the one before it.
        stack_gap_ticks: SimScalar,
    },
    /// Moves a unit of the context to the cast's target point (plan
    /// `2026-12-15-hellbat-archon-battlecruiser` D-8; 5.0.14 `CEffectTeleport`).
    Teleport {
        /// The unit moved: the context's target or its caster.
        unit: EffectUnit,
        /// Greatest distance from the point at which the unit may land, world units.
        placement_range: SimScalar,
        /// Greatest distance by which a point off the map is drawn onto it, world units.
        spawn_range: SimScalar,
    },
    /// Runs `child` on each live passenger of the target carrier, in boarding order (plan
    /// `2026-12-09-bunker-garrison` D-8).
    EnumPassengers {
        /// Node run per passenger.
        child: EffectId,
    },
    /// Moves the target unit to the context's origin.
    Displace {
        /// Flight ticks.
        flight_ticks: u16,
        /// Present a tether.
        tether: bool,
        /// Run on landing.
        on_land: Option<EffectId>,
    },
}

/// One arena entry: the node and its validator.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct FlatNode {
    /// What the node does.
    pub kind: EffectNode,
    /// The unit predicate checked before it runs.
    pub require: Option<ResolvedFilter>,
}

/// Facts about a node computed once at load (D-18, D-19).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts of one node, each read by a different load rule or presentation"
)]
pub struct EffectFacts {
    /// Whether the node acts on a unit (a point target is a load error).
    pub needs_unit: bool,
    /// Nodes of the longest synchronous chain the node starts, itself included.
    pub sync_depth: u8,
    /// For a persistent: the largest radius of a search its initial or periodic walk reaches,
    /// about its point or its unit, or its barrier's or reveal's when that is larger. `None` for every other
    /// node.
    pub area_radius: Option<SimScalar>,
    /// The radius of the first search met in pre-order through sets, persistents and missile
    /// impacts, or of a barrier or reveal met before any search: the targeting ring of an ability rooted
    /// here.
    pub targeting_radius: Option<SimScalar>,
    /// Whether a displacement is reachable through any edge, status effects included.
    pub needs_origin: bool,
    /// Whether the node's synchronous walk reaches a tethered displacement (a unit-anchored
    /// persistent presents a link while it waits, D-19).
    pub reaches_tether: bool,
    /// Channelled persistents reachable through any edge, status effects included, counted
    /// once per path and saturating (plan `2026-12-08-control-spells` D-2): an ability with a
    /// `channel` needs exactly one.
    pub channelled_persistents: u8,
    /// Whether a channelled persistent, missile or status is reachable through any edge (plan
    /// `2026-12-08-control-spells` D-2): only an ability with a `channel` may reach one.
    pub reaches_channelled: bool,
    /// Applications of a status that sets a plane reachable through any edge, status effects
    /// included, counted once per path and saturating (plan `2026-12-08-control-spells` D-5):
    /// an ability's tree may hold at most one.
    pub plane_statuses: u8,
    /// Whether the tree applies a `suppress_attack` status to its caster (plan
    /// `2026-12-08-control-spells` D-6, 5.0.14's `DisablePhoenixWeapons`): only an archetype
    /// with one weapon slot may cast such an ability.
    pub suppresses_caster_attack: bool,
}

/// A status with its effect keys resolved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedStatus {
    /// The authored specification.
    pub spec: StatusSpec,
    /// The effect run at the first application.
    pub initial_effect: Option<EffectId>,
    /// The effect run at each pulse.
    pub periodic_effect: Option<EffectId>,
    /// The effect run when the status runs out by itself (plan
    /// `2026-12-15-hellbat-archon-battlecruiser` D-8).
    pub expire_effect: Option<EffectId>,
}

/// How a spell missile flies (plan `2026-12-13-sc2-ability-mode-and-slop-gaps` D-8).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum MissileFlight {
    /// One constant speed from the launch, world units per tick.
    Constant(SimScalar),
    /// The phases of the mover at this index of [`SpellCatalog::mover`], stepped by the weapon
    /// missile's phase law: the missile carries its speed, its path flown and its phase.
    Phased(u16),
}

/// The flattened, validated spell catalog. Not hashed: lockstep peers load equal files.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SpellCatalog {
    nodes: Vec<FlatNode>,
    children: Vec<EffectId>,
    facts: Vec<EffectFacts>,
    labels: Vec<String>,
    by_name: BTreeMap<String, EffectId>,
    statuses: Vec<ResolvedStatus>,
    status_by_name: BTreeMap<String, StatusId>,
    /// The movers of the phased spell missiles, indexed by [`MissileFlight::Phased`].
    movers: Vec<sim_types::MissileMover>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StatusFile {
    statuses: Vec<StatusSpec>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EffectFile {
    effects: Vec<EffectDef>,
}

impl CatalogError {
    /// Whether the failure lies in `statuses.ron` alone (a status's own values or names), as
    /// opposed to the effect trees or the abilities that name them.
    #[must_use]
    pub const fn is_status_only(&self) -> bool {
        matches!(
            self,
            Self::DuplicateStatus { .. } | Self::InvalidStatus { .. }
        )
    }
}

impl SpellCatalog {
    /// Parses, flattens and validates the text of `statuses.ron` and `ability_effects.ron`.
    ///
    /// # Errors
    /// [`SimCoreError::RonDeserializationError`] for malformed RON or unknown fields, and
    /// [`SimCoreError::SpellCatalog`] for every rule of plan D-15 and D-17.
    pub fn from_ron_strs(statuses_ron: &str, effects_ron: &str) -> SimResult<Self> {
        let statuses = Self::parse_statuses(statuses_ron)?;
        let effects = Self::parse_effects(effects_ron)?;
        Ok(Self::from_defs(statuses, effects)?)
    }

    /// Parses the text of `statuses.ron` without validating it.
    ///
    /// # Errors
    /// [`SimCoreError::RonDeserializationError`] for malformed RON or unknown fields.
    pub fn parse_statuses(statuses_ron: &str) -> SimResult<Vec<StatusSpec>> {
        ron::from_str::<StatusFile>(statuses_ron)
            .map(|file| file.statuses)
            .map_err(|e| SimCoreError::RonDeserializationError(e.to_string()))
    }

    /// Parses the text of `ability_effects.ron` without validating it.
    ///
    /// # Errors
    /// [`SimCoreError::RonDeserializationError`] for malformed RON or unknown fields.
    pub fn parse_effects(effects_ron: &str) -> SimResult<Vec<EffectDef>> {
        ron::from_str::<EffectFile>(effects_ron)
            .map(|file| file.effects)
            .map_err(|e| SimCoreError::RonDeserializationError(e.to_string()))
    }

    /// Flattens and validates already parsed definitions.
    ///
    /// # Errors
    /// The first violated rule, as a [`CatalogError`].
    pub fn from_defs(
        statuses: Vec<StatusSpec>,
        effects: Vec<EffectDef>,
    ) -> Result<Self, CatalogError> {
        let mut catalog = flatten::flatten(statuses, effects)?;
        checks::validate_and_compute_facts(&mut catalog)?;
        Ok(catalog)
    }

    /// The node `id`, or `None` past the arena.
    #[must_use]
    pub fn node(&self, id: EffectId) -> Option<FlatNode> {
        self.nodes.get(usize::from(id.0)).copied()
    }

    /// The mover of a phased spell missile ([`MissileFlight::Phased`]), if `index` names one.
    #[must_use]
    pub fn mover(&self, index: u16) -> Option<&sim_types::MissileMover> {
        self.movers.get(usize::from(index))
    }

    /// The precomputed facts of `id`.
    #[must_use]
    pub fn facts(&self, id: EffectId) -> Option<EffectFacts> {
        self.facts.get(usize::from(id.0)).copied()
    }

    /// The author-facing label of `id`: its name, or `parent/n` for an inline node.
    #[must_use]
    pub fn label(&self, id: EffectId) -> Option<&str> {
        self.labels.get(usize::from(id.0)).map(String::as_str)
    }

    /// The child `index` of a set whose children start at `first`.
    #[must_use]
    pub fn set_child(&self, first: u16, index: u8) -> Option<EffectId> {
        self.children
            .get(usize::from(first) + usize::from(index))
            .copied()
    }

    /// The id the effect `name` resolves to.
    #[must_use]
    pub fn effect_id(&self, name: &str) -> Option<EffectId> {
        self.by_name.get(name).copied()
    }

    /// The id of the status `name`.
    #[must_use]
    pub fn status_id(&self, name: &str) -> Option<StatusId> {
        self.status_by_name.get(name).copied()
    }

    /// The status `id`.
    #[must_use]
    pub fn status(&self, id: StatusId) -> Option<&ResolvedStatus> {
        self.statuses.get(usize::from(id.0))
    }

    /// `filter` with its status keys resolved against this catalog, or `None` when it names a
    /// status the catalog lacks or more than [`MAX_FILTER_STATUSES`] (catalog validation
    /// refuses such an ability or mode at load).
    #[must_use]
    pub fn resolve_filter(&self, filter: &sim_types::TargetFilter) -> Option<ResolvedFilter> {
        let mut ids = [StatusId::default(); MAX_FILTER_STATUSES];
        for (slot, name) in ids.iter_mut().zip(&filter.without_statuses) {
            *slot = self.status_id(name)?;
        }
        let without_statuses = ids
            .get(..filter.without_statuses.len())
            .and_then(StatusList::of)?;
        Some(ResolvedFilter {
            alliance: filter.alliance,
            ground: filter.planes.contains(&sim_types::TargetPlane::Ground),
            air: filter.planes.contains(&sim_types::TargetPlane::Air),
            structures: filter.structures,
            without_statuses,
            without_attributes: attribute_flags(&filter.without_attributes),
            with_attributes: attribute_flags(&filter.with_attributes),
            completed_only: filter.completed_only,
            spawns_larva: filter.spawns_larva,
            produces: filter.produces,
            without_cargo: filter.without_cargo,
            not_warping: filter.not_warping,
            without_air_plane: filter.without_air_plane,
            garrison: filter.garrison,
            without_hangar_members: filter.without_hangar_members,
        })
    }

    /// Number of nodes in the arena.
    #[must_use]
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// Number of statuses.
    #[must_use]
    pub fn status_count(&self) -> usize {
        self.statuses.len()
    }

    /// Checks that `root`, run by an ability whose target is a point (`unit_target` false) or
    /// a unit, reaches every node with the target kind it needs, and that a displacement is
    /// reached only when the ability places an origin. `ability` names the ability as
    /// `archetype/ability` in errors.
    ///
    /// # Errors
    /// [`CatalogError::EffectTargetMismatch`] or [`CatalogError::DisplaceWithoutOrigin`].
    pub fn check_ability_root(
        &self,
        root: EffectId,
        unit_target: bool,
        has_origin: bool,
        ability: &str,
    ) -> Result<(), CatalogError> {
        checks::check_target_kinds(self, root, unit_target, ability)?;
        let needs_origin = self.facts(root).is_some_and(|facts| facts.needs_origin);
        if needs_origin && !has_origin {
            return Err(CatalogError::DisplaceWithoutOrigin {
                effect: self.label(root).unwrap_or_default().to_owned(),
                ability: ability.to_owned(),
            });
        }
        Ok(())
    }
}

/// Checks one ability of `archetype` against `spells` (see `UnitCatalog::set_spell_catalog`).
pub(super) fn check_ability(
    spells: &SpellCatalog,
    archetype: &str,
    ability: &AbilitySpec,
) -> Result<(), CatalogError> {
    let label = || format!("{archetype}/{}", ability.name);
    if let Some(filter) = &ability.target_filter {
        check_filter_statuses(spells, filter, &label())?;
    }
    // A teleport's `TeleportEffect` runs on its caster where it lands (plan
    // `2026-11-05-sc2-deviation-fixes` Amendment 31, D-31-3).
    if let AbilityEffectSpec::BlinkTeleport {
        after_effect: Some(key),
        ..
    } = &ability.effect
    {
        let root = spells
            .effect_id(key)
            .ok_or_else(|| CatalogError::UnknownEffect {
                name: key.clone(),
                referenced_by: label(),
            })?;
        spells.check_ability_root(root, true, false, &label())?;
        return check_channel(spells, ability, Some(root), &label());
    }
    let AbilityEffectSpec::Effect(key) = &ability.effect else {
        return check_channel(spells, ability, None, &label());
    };
    // An instant ability's tree runs on its caster, a unit (plan
    // `2026-11-05-sc2-deviation-fixes` Amendment 31, D-31-5).
    let unit_target = match ability.target_kind {
        AbilityTargetKind::TargetPosition => false,
        AbilityTargetKind::TargetEntity | AbilityTargetKind::InstantSelf => true,
        AbilityTargetKind::ToggleMode => {
            return Err(CatalogError::EffectAbilityNeedsTarget { ability: label() })
        }
    };
    let root = spells
        .effect_id(key)
        .ok_or_else(|| CatalogError::UnknownEffect {
            name: key.clone(),
            referenced_by: label(),
        })?;
    spells.check_ability_root(root, unit_target, ability.origin.is_some(), &label())?;
    check_channel(spells, ability, Some(root), &label())
}

/// Checks that every status `filter` refuses exists and that it names at most
/// [`MAX_FILTER_STATUSES`] (plan `2026-12-08-control-spells` D-2). `label` names the filter's
/// owner in errors.
///
/// # Errors
/// [`CatalogError::UnknownStatus`] or [`CatalogError::TooManyFilterStatuses`].
pub(crate) fn check_filter_statuses(
    spells: &SpellCatalog,
    filter: &sim_types::TargetFilter,
    label: &str,
) -> Result<(), CatalogError> {
    if let Some(name) = filter
        .without_statuses
        .iter()
        .find(|name| spells.status_id(name).is_none())
    {
        return Err(CatalogError::UnknownStatus {
            name: name.clone(),
            referenced_by: label.to_owned(),
        });
    }
    if filter.without_statuses.len() > MAX_FILTER_STATUSES {
        return Err(CatalogError::TooManyFilterStatuses {
            referenced_by: label.to_owned(),
        });
    }
    Ok(())
}

/// Checks `ability`'s spell channel against the tree `root` it runs (plan
/// `2026-12-08-control-spells` D-0, D-2): a channel only on a `TargetEntity` effect-tree ability
/// whose tree holds exactly one channelled persistent, with a non-negative `range_slop`; an
/// ability without a channel reaches no channelled persistent, missile or status.
fn check_channel(
    spells: &SpellCatalog,
    ability: &AbilitySpec,
    root: Option<EffectId>,
    label: &str,
) -> Result<(), CatalogError> {
    let invalid = |reason| CatalogError::InvalidChannel {
        ability: label.to_owned(),
        reason,
    };
    let facts = root.and_then(|root| spells.facts(root)).unwrap_or_default();
    let Some(channel) = ability.channel else {
        if facts.reaches_channelled {
            return Err(invalid(
                "reaches a channelled persistent, missile or status but holds no channel",
            ));
        }
        return Ok(());
    };
    if !matches!(ability.effect, AbilityEffectSpec::Effect(_))
        || ability.target_kind != AbilityTargetKind::TargetEntity
    {
        return Err(invalid(
            "a channel needs a TargetEntity ability that runs an effect tree",
        ));
    }
    if channel.range_slop < SimScalar::ZERO {
        return Err(invalid("a channel's range_slop must be at least zero"));
    }
    if facts.channelled_persistents != 1 {
        return Err(invalid(
            "a channel's tree must hold exactly one channelled persistent",
        ));
    }
    Ok(())
}

/// Checks what of `archetype` beyond its abilities' trees names or depends on `spells` (plan
/// `2026-12-08-control-spells` D-5, D-6, D-9): its barrier's disabling statuses exist; its
/// innate statuses are `innate_only` ones; no ability's
/// tree applies two plane-setting statuses; an ability whose tree suppresses its caster's
/// attack is cast only by an archetype with one weapon slot (5.0.14 `DisablePhoenixWeapons`
/// names its one weapon; per-weapon disabling is not modelled).
pub(super) fn check_archetype(
    spells: &SpellCatalog,
    archetype: &super::UnitArchetype,
) -> Result<(), CatalogError> {
    if let Some(barrier) = &archetype.capabilities.barrier {
        if let Some(name) = barrier
            .disabled_by_statuses
            .iter()
            .find(|name| spells.status_id(name).is_none())
        {
            return Err(CatalogError::UnknownStatus {
                name: name.clone(),
                referenced_by: format!("{}/barrier", archetype.slug),
            });
        }
    }
    // A zone's filter is resolved as an ability's is (plan `2026-12-08-control-spells` D-2).
    for mode in &archetype.modes {
        if let Some(zone) = &mode.zone {
            check_filter_statuses(
                spells,
                &zone.filter,
                &format!("{}/{}", archetype.slug, mode.mode_name),
            )?;
        }
    }
    // Plan `2026-12-08-control-spells` D-9: an innate status is an `innate_only` one.
    let innate = |name: &String| {
        spells
            .status_id(name)
            .and_then(|id| spells.status(id))
            .is_some_and(|status| status.spec.innate_only)
    };
    if !archetype.capabilities.innate_statuses.iter().all(innate) {
        return Err(CatalogError::InvalidInnateStatus {
            definition: archetype.slug.clone(),
            reason: "every innate status names an innate_only status",
        });
    }
    let weapon_slots = [
        archetype.ground_weapon.is_some() || archetype.weapon.is_some(),
        archetype.air_weapon.is_some(),
    ]
    .into_iter()
    .filter(|&slot| slot)
    .count();
    for ability in &archetype.abilities {
        let AbilityEffectSpec::Effect(key) = &ability.effect else {
            continue;
        };
        let Some(facts) = spells.effect_id(key).and_then(|root| spells.facts(root)) else {
            continue;
        };
        let invalid = |reason| CatalogError::InvalidStatusUse {
            ability: format!("{}/{}", archetype.slug, ability.name),
            reason,
        };
        if facts.plane_statuses > 1 {
            return Err(invalid(
                "a tree may apply at most one status that sets a plane",
            ));
        }
        if facts.suppresses_caster_attack && weapon_slots > 1 {
            return Err(invalid(
                "a caster attack suppression needs a caster with one weapon slot",
            ));
        }
    }
    Ok(())
}

/// The union of `attributes`' flags.
pub(crate) fn attribute_flags(attributes: &[sim_types::Attribute]) -> AttributeFlags {
    attributes
        .iter()
        .fold(AttributeFlags::empty(), |flags, attribute| {
            flags | attribute.flag()
        })
}
