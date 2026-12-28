//! # `sim_types` — Foundational Contract of Space Scuffle
//!
//! This crate defines the foundational types, deterministic fixed-point math,
//! gameplay identifiers, unit/building states, and rendering snapshot boundaries
//! for the Space Scuffle real-time strategy engine.
//!
//! ## Architectural Charter & Guarantees
//! 1. **100% Determinism:** Authoritative simulation types use fixed-point arithmetic
//!    (`SimScalar`, `SimVec2`, `SimAngle`). Floats (`f32`) are completely forbidden
//!    in authoritative state.
//! 2. **Platform Independence:** Math operations yield identical bit-level results
//!    across `x86_64`, `aarch64`, and `wasm32`.
//! 3. **Decoupled Presentation Boundary:** Fixed-point values become floating-point only in
//!    presentation output (`RenderSnapshot`, `PlayerView`), and floats enter only as authored
//!    data converted at load, shielding the simulation from rendering details.
//! 4. **Zero Unchecked Failures:** All fallible operations return explicit `Result<T, MathError>`.

#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![deny(clippy::unreachable)]

pub mod autocast;
pub mod cliff;
pub mod commands;
pub mod creep;
pub mod effects;
pub mod enums;
pub mod errors;
pub mod extra_lines;
pub mod footprint;
pub mod force_view;
pub mod healer;
pub mod ids;
pub mod larva;
pub mod locomotion;
pub mod math;
pub mod merge;
pub mod morph;
pub mod placement;
pub mod player_view;
pub mod power;
pub mod presentation;
pub mod rally;
pub mod resource_kind_set;
mod sin_table;
pub mod snapshot;
pub mod supply;
pub mod transport;
pub mod upgrades;
pub mod warp;
pub mod weapon;

// Flat convenient re-exports
pub use autocast::{
    AutocastKey, AutocastMask, AutocastSource, AutocastSpec, ToggleNames, MAX_AUTOCASTS,
};
pub use cliff::{CliffJumpSpec, CliffTraversalSpec};
pub use commands::{
    AbilityEffectSpec, AbilitySpec, AbilityTargetKind, AbilityUsage, ArchetypeCapabilities,
    AttackCommand, AttackDashSpec, AttackOrigin, AutoLeaveSpec, AutoRallySpec, BarrierSpec,
    BuildApproach, BuilderSpec, ChannelSpec, DeathSpawnSpec, DetonationSpec, FollowKind,
    HangarDeath, HangarSpec, HarvesterSpec, LandingSpec, ModeDirection, ModeFootprint,
    ModeZoneSpec, OverclockSpec, PeonRule, PlaceStructureSpec, PlayerCommand, SalvageSpec,
    StanceAbilities, StanceOrders, StrikeMagazineSpec, TickBundle, TickInputBundle, UnitModeSpec,
    UnitOrder, ZoneSampling,
};
pub use creep::{CreepGenerationSpec, CreepSourceId, OffCreepDamageSpec};
pub use effects::{
    BarrierDef, CancelOrdersDef, DamageDef, DamageResponses, DisplaceDef, DisplaceDestination,
    EffectAnchor, EffectContext, EffectDef, EffectId, EffectNodeDef, EffectTarget, EffectUnit,
    EnumPassengersDef, FilterAlliance, GarrisonRule, LaunchMissileDef, LiftSpec, MissileView,
    ModifyVitalsDef, OriginPlacement, PersistentDef, QueueLarvaInjectDef, RevealDef, SearchDef,
    SetDef, StatusId, StatusRefDef, StatusSpec, StructureRule, TargetFilter, TargetPlane,
    TeleportDef, VitalChange, MAX_FILTER_STATUSES,
};
pub use enums::{
    AnimState, AttributeFlags, MoverType, ResourceKind, ShapeKind, SilhouetteClass,
    VisibilityState, WeaponVisualKind,
};
pub use errors::MathError;
pub use extra_lines::ExtraLinesSpec;
pub use footprint::{
    FootprintShape, QuarterOutline, FOOTPRINT_QUARTERS_PER_CELL, QUARTER_OUTLINE_CAPACITY,
};
pub use force_view::{ForceView, OwnUnitView, SeenUnitView};
pub use healer::{
    restored_this_tick, HealDrain, HealRate, HealSort, HealedVital, HealerAutocast, HealerSpec,
};
pub use ids::{
    ArmorClassId, CollisionClass, EntityId, FactionId, HoldId, PerPlayer, PlayerId, PlayerSlot,
    PlayerSlotError, ResourceNodeId, TeamId, Tick, UnitTypeId, WeaponClassId, MAX_PLAYERS,
};
pub use larva::{LarvaBodySpec, LarvaSpec};
pub use locomotion::StanceLocomotion;
pub use math::{integer_sqrt, SimAngle, SimScalar, SimVec2};
pub use merge::MergeSpec;
pub use morph::{MorphSpec, DEFAULT_MORPH_REFUND_PERCENT};
pub use placement::{PlacementFlag, PlacementFlags};
pub use player_view::{
    AbilityLockView, AbilityPrepView, AttackSnapshotView, AutocastView, BuildSite, CarrierView,
    CastStateView, ChannelStateView, CommandOptionView, CommandSubject, CreepGenerationView,
    EnergyView, FormingView, HangarView, HealingView, LarvaSpawnerView, LarvaView, MergedView,
    ModeStateView, ModuleLinkView, OptionLock, OrderPathKind, OrderPathView, PlannedSiteView,
    PlayerView, PowerFieldView, QueuedItem, QueuedJobView, RallyView, RememberedStructureView,
    SalvageView, SiteRefusal, StatusTimeView, StructureAlertView, StructureQueueView,
    UnitMorphView, VisibleNodeView, WarpGateView,
};
pub use power::{CliffReach, PowerNetworkId, PowerRequirement, PowerSourceSpec, PowerUserSpec};
pub use presentation::{
    AbilitySource, ArcView, AreaView, CliffJumpPhaseView, CliffJumpView, Concealment, EffectSource,
    LineView, LinkView, ModeTransitionView, SpellMissileView, StanceView, StatusFlags, StatusKind,
    StatusView, StrikeEnds, WeaponKey, WeaponSlot,
};
pub use rally::{RallyRoute, RallySlotSpec, RallySpec, RallyTarget, RallyUsers};
pub use resource_kind_set::ResourceKindSet;
pub use snapshot::{
    AttackSwing, BubbleRenderInstance, CombatEventVisual, MatchResult, PlayerStatusView,
    RenderSnapshot, ResourceNodeView,
};
pub use supply::{AuthoredSupply, Supply, SupplyRefusal};
pub use transport::{GarrisonSpec, TransportSpec};
pub use upgrades::{
    PlayerUpgradeState, UnitStatDeltas, UpgradeApplicationError, UpgradeEffect, UpgradeStat,
};
pub use warp::{WarpProduct, WarpTrainSpec};
pub use weapon::{
    default_projectile_lifetime_ticks, AllowedMovement, AngleBand, AttackVisibility, Attribute,
    AttributeBonuses, BounceSpec, BounceStep, ImpactSpawn, MagazineLaunch, MissileMover,
    MissilePhase, MissileValidation, PhaseEnd, ProjectileTargetLossBehavior, SpawnOrder, SplashArc,
    SplashCliff, SplashImpact, SplashLine, SplashLineAxis, SplashLineOrigin, SplashShape,
    SplashSpec, SplashZone, StrafeSpec, StrikeIntervals, StructureStrike, ThrowSpec, TimedLifeSpec,
    TurretIdle, WeaponSpec, DEFAULT_PROJECTILE_LIFETIME_TICKS, MAX_BOUNCE_STEPS,
    MAX_UNEVEN_STRIKE_GAPS,
};

/// Simulation ticks per second of game time: the one fixed tick rate of every match (25 Hz,
/// 40 ms of game time per tick).
///
/// Every duration the simulation stores is a whole number of ticks; this constant converts
/// rates and durations authored in seconds (catalog energy drain, turret turn rates given per
/// second, projectile flight times shown to the player) into ticks. It is a `u16` because every
/// stored duration (cooldowns, build times, timeouts) is a `u16` tick count, and a `u16`
/// converts losslessly to `u32`, `i32`, `f32` and `f64`.
///
/// `DESIGN.md` states this rate, and check C17 (`crates/workspace_checks/tests/charter.rs`)
/// fails if the two disagree.
pub const TICKS_PER_SECOND: u16 = 25;
