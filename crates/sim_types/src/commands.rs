//! Player intent, unit orders, and lockstep tick input bundles.

use crate::ids::{EntityId, PlayerId, ResourceNodeId, Tick, UnitTypeId};
use crate::math::{SimScalar, SimVec2};
use crate::rally::RallyTarget;
use crate::resource_kind_set::ResourceKindSet;
use crate::weapon::{TimedLifeSpec, WeaponSpec};
use serde::{Deserialize, Serialize};

const fn default_true() -> bool {
    true
}

/// Who chose the target of an attack order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AttackOrigin {
    /// A player's focus-fire order: only impossibility ends it.
    #[default]
    Explicit,
    /// Chosen by automatic targeting or retaliation: a better target may replace it.
    Acquired,
}

/// Which command of the move ability a follow is (`StarCraft` II 5.0.14 `CAbilMove`'s `Move` and
/// `AcquireMove`, `core` AbilData:555–557; plan `2026-11-26-follow-order` D-1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FollowKind {
    /// A plain move on a unit: the follower acquires nothing on the way, as under a `Move`.
    #[default]
    Move,
    /// Scan Move on a unit: the follower acquires like an attack-move, fights, and then follows
    /// again.
    AcquireMove,
}

/// Which way a mode switch goes (plan `2026-12-08-liberator-defender-viking-landing` D-1):
/// `StarCraft` II 5.0.14 gives each direction its own ability (`SiegeMode` and `Unsiege`,
/// `AssaultMode` and `FighterMode`, `liberty` AbilData:1308–1453), so a switch names the stance
/// it leads to and is refused when the unit's settled stance already is that stance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ModeDirection {
    /// Into the mode the ability names (its `name`: Siege Mode, Burrow, Assault Mode, Defender
    /// Mode), from the archetype's default stance.
    Enter,
    /// Out of it, back to the default stance (its `leave_name`: Tank Mode, Unburrow, Fighter
    /// Mode).
    Leave,
}

/// Concrete order issued to an individual unit or selection group.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum UnitOrder {
    /// Clear orders and enter idle scanning state.
    Idle,
    /// Move to target position, ignoring hostile encounters.
    Move {
        /// Ground target coordinates.
        target: SimVec2,
    },
    /// Move toward destination, engaging any hostile target entering scan range.
    AttackMove {
        /// Ground target coordinates.
        target: SimVec2,
    },
    /// Focus attack on a specific hostile entity, pursuing if necessary.
    AttackTarget {
        /// Target entity handle.
        target: EntityId,
        /// Who chose this target, which decides whether automatic targeting may replace it.
        #[serde(default)]
        origin: AttackOrigin,
    },
    /// Stay fixed in place; engage targets within range without displacing.
    HoldPosition,
    /// Immediately halt current movement and cancel active backswing.
    Stop,
    /// Activate speed and attack rate buff at the cost of health (e.g., Marine Stimpack).
    UseStim,
    /// Order a production building dome to queue a unit archetype.
    Produce {
        /// Archetype ID to build.
        unit_type: UnitTypeId,
    },
    /// Gather from a resource node and carry the yield to a depot, repeatedly.
    Harvest {
        /// Map resource node to gather from.
        target: ResourceNodeId,
    },
    /// Carry held cargo to the nearest completed friendly depot, then resume gathering.
    ReturnCargo,
    /// Walk to a site, pay and lay a foundation there, then raise it.
    Build {
        /// Archetype ID of structure to construct.
        structure_type: UnitTypeId,
        /// Minimum-corner cell X coordinate.
        cell_x: u32,
        /// Minimum-corner cell Y coordinate.
        cell_y: u32,
    },
    /// Walk to an unfinished friendly foundation and work on it until it completes.
    Construct {
        /// Foundation to work on.
        foundation: EntityId,
    },
    /// Cast an active tactical ability or spell.
    CastAbility {
        /// Index of the ability in the unit's archetype capabilities.
        ability_index: u8,
        /// Target ground coordinates (for ground-targeted spells like Blink or Storm).
        target_pos: Option<SimVec2>,
        /// Target entity handle (for single-target spells like EMP or Snipe).
        target_entity: Option<EntityId>,
    },
    /// Switch into or out of the mode of the `ToggleMode` ability at `ability_index` (plan
    /// `2026-12-08-liberator-defender-viking-landing` D-1). The switch is admitted only when the
    /// unit's settled stance (the stance a running channel settles in) is the default stance for
    /// [`ModeDirection::Enter`] and the named mode for [`ModeDirection::Leave`]; a queued switch
    /// is judged again when it reaches the front of the queue, and dropped if refused. A
    /// [`Self::CastAbility`] naming a `ToggleMode` ability is refused.
    SwitchMode {
        /// Index of the ability in the unit's archetype.
        ability_index: u8,
        /// Enter or leave.
        direction: ModeDirection,
        /// The point a zoned mode is entered on, world units; `None` for every other switch.
        target: Option<SimVec2>,
    },
    /// Abandon the selected foundations for a partial refund.
    CancelConstruction,
    /// Queue a catalog upgrade at a selected completed research structure.
    Research {
        /// Catalog upgrade identifier (`upgrade_id` in `upgrades.ron`).
        upgrade: u32,
    },
    /// Remove one job from the selected structure's queue for a full refund.
    CancelProduction {
        /// Position in the queue, where zero is the job in progress.
        job_index: u32,
    },
    /// Walk to a friendly carrier and board it.
    Load {
        /// Carrier to board.
        carrier: EntityId,
    },
    /// Set every passenger down where this carrier is, one per its transport's
    /// `unload_period_ticks`, gliding to rest meanwhile (5.0.14 `CAbilTransport`'s `UnloadAll`;
    /// plan `2026-12-07-transport-unload-cadence` D-4).
    UnloadAll,
    /// Unload All At (5.0.14 `CAbilTransport`'s targeted `UnloadAt`, the Medivac's and Warp
    /// Prism's card button; plan `2026-12-07-transport-unload-cadence` D-4): the carrier goes to
    /// `target` and sets its passengers down one per period from the first tick the point is
    /// within its `max_unload_range` of its edge, holding at the point until it is empty.
    UnloadAt {
        /// The point to unload at, world units.
        target: SimVec2,
    },
    /// Load All (5.0.14 `CAbilTransport`'s `LoadAll`, the Command Center's Load SCVs button;
    /// plan `2026-12-07-transport-unload-cadence` Amendment 1, D-A6): when it reaches the front
    /// of a carrier's queue, the carrier calls in the owner's nearest eligible units within its
    /// `TransportSpec::load_all_radius`, each given a `Load` toward it, up to its free room, and
    /// the order ends at once. Admitted only for carriers with a Load All radius.
    LoadAll,
    /// Set the rally of the selected production structures (plans `2026-11-23-production-queue`
    /// D-3 and `2026-11-25-rallies` D-3); a rally on the structure itself clears the slot's
    /// route. The command's `queue` (Shift) appends a waypoint to the slot's route.
    SetRally {
        /// Where the structures send the units they make.
        target: RallyTarget,
        /// The rally slot to set: `None` for the smart command (a right click), which sets the
        /// first slot that takes the target; `Some(i)` for the card's entry of slot `i`.
        #[serde(default)]
        slot: Option<u8>,
    },
    /// Walk to a unit and stay with it (`StarCraft` II 5.0.14 `move` with a unit target; plan
    /// `2026-11-26-follow-order`): the unit walks until it touches its target, or a follower
    /// already resting on it, and walks again once the target has moved more than the movement
    /// rules' `follow_range_slop` from where it stood. The order lasts until the target dies, is
    /// carried or housed, or, with an order queued behind it, until the target is reached.
    Follow {
        /// The unit followed, of any owner.
        target: EntityId,
        /// `Move` acquires nothing; `AcquireMove` (Scan Move) acquires like an attack-move.
        #[serde(default)]
        kind: FollowKind,
    },
    /// Queue one member build in each selected hangar unit (5.0.14 `CarrierHangar,Ammo1`, a
    /// `ToSelection` button; plan `2026-12-01-death-spawns-and-hangar-commands` D-6), paid when
    /// queued. An instant command: it never enters an order queue, and Shift is ignored.
    HangarBuild,
    /// Cancel the newest queued member build of each selected hangar unit for a full refund
    /// (`HangarQueue5,CancelLast`; plan `2026-12-01-death-spawns-and-hangar-commands` D-6). An
    /// instant command.
    HangarCancelLast,
    /// Switch automatic member builds of each selected hangar unit on or off (the `AutoBuild`
    /// autocast; plan `2026-12-01-death-spawns-and-hangar-commands` D-6, D-7). An instant
    /// command.
    SetHangarAutoBuild {
        /// On or off.
        enabled: bool,
    },
    /// Fly or walk to one of the player's own ground units and load it (`StarCraft` II 5.0.14
    /// `CAbilTransport`'s `Load` with a unit target, which its `AllowSmartCmd 1` makes the
    /// transport's right click on that unit, `core` AbilData:1192–1204; plan
    /// `2026-12-03-movement-work-on-solver` WP-T1, B-247). The carrier's side of [`Self::Load`]:
    /// the carrier pursues the passenger, which keeps its own orders, and boards it once within
    /// reach. The order ends when the passenger boards, dies, is carried by another carrier, or
    /// no longer fits.
    LoadUnit {
        /// The unit to pick up.
        passenger: EntityId,
    },
    /// Switch each selected unit's creep generation on or off (`StarCraft` II 5.0.14
    /// `GenerateCreep`, a `CAbilBehavior` with `Flags Toggle` and `Transient`, `liberty`
    /// AbilData:3639–3646; plan `2026-12-02-creep` WP6). An instant command: it never enters an
    /// order queue, cancels no order, and Shift is ignored. Turning it on needs one of the
    /// archetype's `CreepGenerationSpec::requires_any_structure`; turning it off needs nothing.
    SetCreepGeneration {
        /// On or off.
        on: bool,
    },
    /// Morph one selected unit or structure into `into` (`StarCraft` II 5.0.14 `CAbilMorph`,
    /// `Flags BestUnit`; plan `2026-12-02-morphs-larva-warpin-power` D-5, D-6 and Amendment 1):
    /// the first selected recipient, in selection order, whose archetype has a
    /// [`crate::MorphSpec`] into `into` and that is free to morph. A unit morphs in place; a
    /// structure queues the morph as its last production job. An instant command: it never
    /// enters an order queue, and Shift is ignored.
    Morph {
        /// The target archetype.
        into: UnitTypeId,
    },
    /// Cancel the morph of every selected unit that is morphing and the queued morph of every
    /// selected structure (plan `2026-12-02-morphs-larva-warpin-power` D-5, D-6), returning the
    /// spec's `refund_percent` of a running morph's payment and all of a queued one's. An instant
    /// command.
    CancelMorph,
    /// Switch the autocast `ability` of each selected unit that declares it on or off (5.0.14's
    /// right click on an autocast button; plan `2026-12-07-autocast-toggle` D-2, D-6). An instant
    /// command: it never enters an order queue, cancels no order, and Shift is ignored. It
    /// carries the target state, not "toggle", so it is idempotent.
    SetAutocast {
        /// Which autocast.
        ability: crate::autocast::AutocastKey,
        /// On or off.
        on: bool,
    },
    /// Warp `product` in at `point` from one selected gate (`StarCraft` II 5.0.14
    /// `CAbilWarpTrain`; plan `2026-12-02-morphs-larva-warpin-power` D-13): the lowest-id
    /// selected gate whose warp ability lists the product and whose charge is ready. The unit
    /// appears at once at `point` (world units), which must lie in the owner's power field on the
    /// gate's network, be seen by the owner and be free for the unit's body, and warps in there.
    /// Paid at once, refused (never waiting) without the supply. An instant command: it never
    /// enters an order queue, and Shift is ignored.
    WarpIn {
        /// The unit to warp in.
        product: UnitTypeId,
        /// Where the unit's centre appears, world units.
        point: SimVec2,
    },
    /// End the spell channel of each selected unit that channels a cancelable ability (5.0.14's
    /// `Cancel` button in a `CancelableArray Channel` stage; plan `2026-12-08-control-spells`
    /// D-3). A unit that is not channelling, or channels an ability that is not cancelable, is
    /// left exactly as it was. An instant command: it never enters an order queue, cancels no
    /// queued order, and Shift is ignored.
    CancelChannel,
    /// Merge selected units into one (5.0.14 `CAbilMerge`, the templars' Archon Warp; plan
    /// `2026-12-15-hellbat-archon-battlecruiser` D-5). With `Some(partner)` (the `WithTarget`
    /// button) the one selected unit that can merges with `partner`; with `None` (`SelectedUnits`)
    /// the selected units that can are paired, repeatedly the pair at the least centre distance,
    /// the lower ids first on a tie, and a unit left over keeps its order. Each unit of a pair
    /// follows the other; when they touch, both leave the world without a death and the merged
    /// unit forms between them. An instant command that gives each half a follow: with Shift the
    /// follow is queued behind the unit's orders.
    Merge {
        /// The unit to merge with; `None` pairs the selection.
        partner: Option<EntityId>,
    },
    /// The commanding player gives the match up and is defeated on that tick, whatever still
    /// stands. An order of the player and not of units: the command names no entities, and any it
    /// names are ignored.
    Surrender,
}

impl UnitOrder {
    /// A player's focus-fire order on `target`.
    #[must_use]
    pub const fn attack(target: EntityId) -> Self {
        Self::AttackTarget {
            target,
            origin: AttackOrigin::Explicit,
        }
    }
}

/// Command issued by a player targeting one or more entities during a tick.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PlayerCommand {
    /// Authoring player slot.
    pub player_id: PlayerId,
    /// Entities to which this order applies.
    pub entities: Vec<EntityId>,
    /// Order to execute.
    pub order: UnitOrder,
    /// If true, append to existing unit order queue (Shift-command); otherwise replace.
    pub queue: bool,
}

/// Specifications for temporary overclock / stim combat buffs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct OverclockSpec {
    /// Health hit point sacrifice deducted upon activation.
    pub hp_cost: SimScalar,
    /// Duration of the buff in simulation ticks.
    pub duration_ticks: u16,
    /// Movement speed multiplier applied during active overclock.
    pub speed_multiplier: SimScalar,
    /// Attack rate multiplier applied during active overclock (decreases period ticks).
    pub attack_rate_multiplier: SimScalar,
}

/// The capability to harvest resources: a unit whose archetype has one gathers from resource
/// nodes and delivers to depots.
///
/// How long a gather takes, how much it yields and how long the worker waits at the node before
/// it returns are the resource's (`StarCraft` II 5.0.14's `CBehaviorResource` `HarvestTime`,
/// `HarvestAmount` and `ReturnDelay`), authored per resource kind in `placement_rules.ron` (plan
/// `2026-11-22-harvest-timing` D-2, D-3). The worker's own numbers are its harvest ability's
/// acquire fields (`CAbilHarvest`, core `AbilData` 353–380; plan `2026-11-23-harvest-occupancy`
/// D-4): how far and for which kinds it looks for another node by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct HarvesterSpec {
    /// How far from the worker's position it looks for another node, in world units (one game
    /// unit is one cell): when its node is occupied and when it is exhausted (`AcquireRadius`).
    pub acquire_radius: SimScalar,
    /// The kinds for which the worker looks for another node at all (`ResourceAcquire`). A
    /// worker whose node is of a kind outside the set waits at it while it is occupied and ends
    /// its order when it is exhausted.
    pub acquires: ResourceKindSet,
}

/// The capability of a town hall to rally itself to a resource when it is created (`StarCraft` II
/// 5.0.14's `CommandStructureAutoRally`, voidmulti `EffectData` 2507–2537, run by the town halls'
/// `CreateSet` effects; plan `2026-11-23-production-queue` D-7).
///
/// When an entity of an archetype with this capability is created, its rally is set to the
/// farthest standing node of a kind in [`Self::kinds`] whose footprint comes within
/// [`Self::radius`] of the structure's centre (`TSFarthestDistance`, `MaxCount 1`), the lower
/// node id breaking a tie. No such node leaves the structure without a rally.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AutoRallySpec {
    /// How far from the structure's centre the search reaches a node's footprint, in world units
    /// (one game unit is one cell; the effect's `Radius`).
    pub radius: SimScalar,
    /// The kinds of resource the search accepts (the effect's validator, `Minerals`).
    pub kinds: ResourceKindSet,
    /// The rally slot the auto-rally fills (`RallyHatchery` command 1 for the Hatchery, plan
    /// `2026-11-25-rallies` D-4); below the structure's slot count.
    pub slot: u8,
}

/// A damage-absorbing barrier that raises itself when its unit takes damage (`StarCraft` II's
/// Immortal Barrier: the `BarrierDamageResponse` and `ImmortalOverload` behaviours).
///
/// The first damage while the barrier is ready raises it for `duration_ticks` and starts
/// `cooldown_ticks`; while raised it absorbs incoming damage, before armour, until
/// `absorb_limit` hit points have been absorbed. Times are simulation ticks (25 per Faster
/// second); the limit is in hit points.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BarrierSpec {
    /// Total damage, in hit points, one raised barrier absorbs before it is spent.
    pub absorb_limit: SimScalar,
    /// Ticks the barrier stays raised, counting the tick that raised it.
    pub duration_ticks: u16,
    /// Ticks from raising the barrier until it can be raised again.
    pub cooldown_ticks: u16,
    /// Statuses of `statuses.ron` under any of which the barrier neither raises nor absorbs;
    /// its cooldown and a raised barrier's window run on (5.0.14's `DisableValidatorArray` on
    /// the barrier's behaviour, e.g. Graviton Beam's; plan `2026-12-08-control-spells` D-6,
    /// G11). Empty: nothing disables it.
    #[serde(default)]
    pub disabled_by_statuses: Vec<String>,
}

/// A dash an attack order triggers by itself (`StarCraft` II's Charge: the `Charge` autocast
/// augment of the `attack` command and its `Charging` buff).
///
/// While its unit has an attack order on a visible enemy, is not holding position and the dash
/// is off cooldown, the dash starts as soon as the target's gap (centre distance less both
/// collision radii) exceeds `min_gap` and its centre lies closer than `max_distance` along the
/// ground path the unit walks: the unit's speed is multiplied by `speed_multiplier` for
/// `duration_ticks` ticks, counting the tick it starts, until the unit's weapon starts a swing,
/// or until an explicit move, stop or hold-position order, and `cooldown_ticks` starts.
/// Distances are world units; times are simulation ticks (25 per Faster second).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AttackDashSpec {
    /// Factor applied to the unit's movement speed while the dash lasts.
    pub speed_multiplier: SimScalar,
    /// Ticks the dash lasts at most, counting the tick it starts.
    pub duration_ticks: u16,
    /// Ticks from the start of a dash until another may start.
    pub cooldown_ticks: u16,
    /// Edge-to-edge gap to the target, world units, that a dash needs to exceed.
    pub min_gap: SimScalar,
    /// Distance to the target's centre, world units, below which a dash may start: the length of
    /// the unit's ground path to it, or the straight line where no path can be measured.
    pub max_distance: SimScalar,
}

/// Execution mode and targeting envelope for an active ability.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AbilityTargetKind {
    /// Instant cast on the executing unit itself.
    InstantSelf,
    /// Targeted at a ground position in world space.
    TargetPosition,
    /// Targeted at a specific entity handle.
    TargetEntity,
    /// Stance/mode toggle (e.g., Siege Mode or Cloak).
    ToggleMode,
}

/// Mechanical payload executed when an ability triggers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AbilityEffectSpec {
    /// Instant temporary combat buff (Stimpack / Overclock).
    Overclock(OverclockSpec),
    /// Siege Mode channel and stance transformation.
    SiegeModeToggle {
        /// Channel ticks required to transform.
        cast_ticks: u16,
        /// Active weapon configuration while sieged, boxed so this variant stays close in size to
        /// the others.
        sieged_weapon: Box<WeaponSpec>,
    },
    /// Instant teleport of the caster towards a target point (5.0.14 `CEffectTeleport`: the
    /// Stalker's Blink, the Dark Templar's Shadow Stride).
    ///
    /// The caster lands on the target point when it lies within `max_range` of the caster and
    /// its body fits there. Otherwise, when `placement_range` is above 0, it lands on the point
    /// nearest the target, within `placement_range` of the caster, where its body fits
    /// (`PlacementAround CasterUnit`, `PlacementRange`); with no such point, or with a
    /// `placement_range` of 0, the cast is refused before payment. Distances are world units
    /// (plan `2026-11-05-sc2-deviation-fixes` Amendment 31, D-31-3).
    BlinkTeleport {
        /// Greatest distance, world units, from the caster to a target point it lands on exactly
        /// (`Range`).
        max_range: SimScalar,
        /// Cooldown ticks incurred on cast.
        cooldown_ticks: u16,
        /// Greatest distance, world units, from the caster to the point it lands on when the
        /// target point is out of `max_range` or does not fit it (`PlacementRange`); 0 refuses
        /// such a cast.
        #[serde(default)]
        placement_range: SimScalar,
        /// Effect key of `ability_effects.ron` run on the caster, as target unit, after it lands
        /// (`TeleportEffect`, such as Shadow Stride's attack delay); `None` runs nothing.
        #[serde(default)]
        after_effect: Option<String>,
    },
    /// Activates or toggles a generalized unit stance/mode.
    SwitchMode {
        /// Canonical mode identifier to enter/toggle (matches `UnitModeSpec.mode_name`).
        mode_name: String,
    },
    /// Runs the effect tree whose root is the named entry of `assets/catalog/ability_effects.ron`
    /// (plan `2026-11-10-spellcaster-mechanics` D-1). On a `TargetPosition` or `TargetEntity`
    /// ability it is a targeted cast; on an `InstantSelf` ability it runs at once with the caster
    /// as its target unit (5.0.14 `CAbilEffectInstant`, such as Lunge; plan
    /// `2026-11-05-sc2-deviation-fixes` Amendment 31, D-31-5). Not on a `ToggleMode` ability.
    Effect(String),
    /// Lays a foundation of a structure at the target point, which then raises itself (5.0.14
    /// `CAbilBuild` with `PeonMaintained 0`: the Queen's and the Creep Tumor's Spawn Creep Tumor;
    /// plan `2026-12-02-creep` D-10). Only for `TargetPosition` abilities.
    PlaceStructure(PlaceStructureSpec),
    /// Releases the caster's detonation at once and kills it (5.0.14 `CAbilEffectInstant` whose
    /// effect is the unit's weapon effect: the Baneling's `Explode`, `liberty` AbilData:460–464;
    /// plan `2026-12-12-sc2-mechanic-gaps` D-3). Only on an `InstantSelf` ability of an
    /// archetype with [`ArchetypeCapabilities::detonation`], as catalog validation checks; usable
    /// while moving, burrowed or in a mode channel.
    Detonate,
    /// Starts the caster's salvage (5.0.14 `SalvageEffect`, a `CAbilEffectInstant` that applies
    /// the behaviour `SalvageShared`, whose expiry removes the structure with a refund;
    /// `voidmulti` AbilData:1851–1862, plan `2026-12-12-sc2-mechanic-gaps` D-1, G1–G9). Only on an `InstantSelf` ability of a
    /// structure row, as catalog validation checks; refused while the structure carries cargo.
    Salvage(SalvageSpec),
    /// Restores a vital of the target unit over time while the caster's order is this cast
    /// (5.0.14 `CEffectCreateHealer`: the Medivac's Heal, the SCV's Repair; plan
    /// `2026-12-16-heal-and-repair` D-1). Only on a `TargetEntity` ability without a channel,
    /// prep or finish, as catalog validation checks. A targeted cast: admission, approach and
    /// facing are the cast pipeline's; the commit records the healing on the caster and keeps
    /// its order, and `sim_core`'s healing pass restores and pays each tick.
    Healer(crate::healer::HealerSpec),
}

/// How a structure salvages itself (plan `2026-12-12-sc2-mechanic-gaps` D-1): for
/// `duration_ticks` its abilities, transport, production, rally, attacks and detection are
/// suppressed; then it is removed with no death effects and its owner gains
/// `refund_fraction` of its cost, rounded half up (Q0216 U-37 (b), Amendment 1). Damage that
/// lands meanwhile ends it with no refund (5.0.14 `SalvageShared`'s `DamageResponse`
/// `SalvageCombatRB`, G6; Q0216 U-38), on every salvage. Catalog data, not hashed; validation
/// requires a positive duration and a fraction in (0, 1].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SalvageSpec {
    /// Ticks from the command to the removal (5.0.14 `Salvage` behaviour `Duration 5`, G5:
    /// 89 ticks).
    pub duration_ticks: u16,
    /// The share of the structure's mineral and gas cost refunded at the removal (5.0.14
    /// `SalvageShared` effect's `SalvageFactor` −0.75, G8: 0.75).
    pub refund_fraction: SimScalar,
}

/// The structure an [`AbilityEffectSpec::PlaceStructure`] ability lays and the extra placement
/// flags its site refuses (plan `2026-12-02-creep` D-10).
///
/// The site is the structure's footprint centred on the cell under the target point (for an
/// even side, on the cell corner nearest the point); it is judged by the structure's own
/// `placement_excludes` and `placement_requires` plus [`Self::site_excludes`], against what the
/// caster's owner knows when the order is given and against the truth when the cast runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlaceStructureSpec {
    /// Slug of the structure laid; catalog validation requires a structure row of the caster's
    /// faction whose `placed_by_ability` is set.
    pub structure: String,
    /// Placement flags this ability's site refuses beyond the structure's own: 5.0.14 gives the
    /// Creep Tumor's own spawn the footprint `CreepTumor`, whose `Check` refuses `Fogged`, and the
    /// Queen's the footprint `CreepTumorQueen`, which does not (`liberty` Footprint:1111–1155).
    #[serde(default)]
    pub site_excludes: Vec<crate::placement::PlacementFlag>,
}

/// When and how often an ability may be used, beyond its energy and cooldown (plan
/// `2026-12-02-creep` D-10). The default is a player's ability usable in every stance without
/// limit, ready at creation.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AbilityUsage {
    /// Whether the unit casts it by itself, never a player (5.0.14 `CAbilMorph` `Flags
    /// Automatic`: the Creep Tumor burrows itself, `liberty` AbilData:3505–3525). Catalog
    /// validation allows it only on a `ToggleMode` ability that enters a mode: the unit casts it
    /// on the first tick it is completed, free to act and in its default stance, so the mode is
    /// entered once and never left. Such an ability needs no `leave_name` and has no command.
    #[serde(default)]
    pub automatic: bool,
    /// Uses each unit has, ever (5.0.14 `Charge` with `CountMax`, `CountStart` and `CountUse` 1
    /// and no recharge: the Creep Tumor spawns once, `liberty` AbilData:3755–3760); `None` for no
    /// limit. A unit's uses are counted in the hashed `Entity::ability_uses`.
    #[serde(default)]
    pub charges: Option<u8>,
    /// The cooldown, ticks, the ability starts with when it becomes available: when the unit is
    /// created or, for an ability with [`Self::in_mode`], when the unit enters that mode (5.0.14
    /// `Cooldown TimeStart`: 19 Normal s for the burrowed Creep Tumor's spawn, `voidmulti`
    /// AbilData:289–292).
    #[serde(default)]
    pub start_cooldown_ticks: u16,
    /// The mode the unit must be in to use it (5.0.14: an ability on a morphed unit type only, as
    /// `CreepTumorBuild` on `CreepTumorBurrowed`); `None` for every stance.
    #[serde(default)]
    pub in_mode: Option<String>,
}

/// What the A key does for a unit in one stance: `StarCraft` II's Attack slot, row 0 column 4
/// of the command card (plan `2026-11-24-attack-orders` D-1).
///
/// In 5.0.14 every unit with a weapon carries an attack ability, every unarmed mobile unit puts
/// the `move` ability's `AcquireMove` (Scan Move) in that slot (`liberty` UnitData:5485-5486
/// for the Medivac), and the unburrowed Lurker carries `attack` without a weapon (`voidmulti`
/// UnitData:974). Catalog data, not hashed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AttackCommand {
    /// No A command: an unarmed structure, or an anchored stance with neither `attack` nor
    /// `move`.
    #[default]
    None,
    /// The `move` ability's `AcquireMove` (Scan Move, `core` AbilData:555-557): an attack-move on
    /// a point, never an attack on a unit.
    ScanMove,
    /// The `attack` ability: an attack-move on a point, or an attack on a unit the stance's
    /// weapons can target.
    Attack,
}

/// The plain orders a unit accepts in one stance (`StarCraft` II: whether the stance's unit type
/// carries the `stop` ability, and the `move` ability whose `HoldPos` command is Hold Position;
/// `core` AbilData:552-554, :1362, :1371), and its A command. Plans
/// `2026-11-23-anchored-commands` D-1 and `2026-11-24-attack-orders` D-1.
///
/// The facts are independent of each other and of mobility: 5.0.14's burrowed Lurker has
/// Stop and Hold Position (`liberty` UnitData:793-796), the sieged Siege Tank Stop only
/// (`liberty` UnitData:5172-5174), and the burrowed Widow Mine neither (`swarm`
/// UnitData:3312-3313). All three fields are required in RON.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StanceOrders {
    /// Whether a `Stop` order reaches the unit.
    pub stop: bool,
    /// Whether a `HoldPosition` order reaches the unit.
    pub hold_position: bool,
    /// The stance's A command (plan `2026-11-24-attack-orders` D-1).
    pub attack: AttackCommand,
}

impl StanceOrders {
    /// Both plain orders and Attack: the default stance of every mobile armed archetype.
    pub const ALL: Self = Self {
        stop: true,
        hold_position: true,
        attack: AttackCommand::Attack,
    };
    /// No plain order and no A command: the default stance of an unarmed immobile archetype.
    pub const NONE: Self = Self {
        stop: false,
        hold_position: false,
        attack: AttackCommand::None,
    };
}

/// A circle on the ground a mode is entered on and confined to (5.0.14 Defender Mode: the
/// Liberator's `LiberatorTargetMorphPersistent`, `void` EffectData:3020–3053; plan
/// `2026-12-08-liberator-defender-viking-landing` D-3). The point is the switch's target,
/// remembered in the hashed `Entity::mode_zone`. Catalog data, not hashed. Distances are world
/// units between centres.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModeZoneSpec {
    /// Radius of the circle around the point (`LiberatorTargetMorphSearchArea`, 5): a target's
    /// centre must lie within it.
    pub radius: SimScalar,
    /// Which units inside the circle the mode's weapons may target (`SearchFilters`): the
    /// effect engine's filter (owners, planes, structures, statuses), judged against the
    /// target's stance plane.
    pub filter: crate::effects::TargetFilter,
    /// Greatest distance from the unit's centre to the point at which the zone holds
    /// (`LiberatorAGNotOutOfRange`, 9); beyond it the zone ends and the unit leaves the mode.
    pub leash: SimScalar,
    /// Radius revealed to the unit's owner around the point from the entering channel's start
    /// to the zone's break (`RevealRadius 5.5`, `Unfog`); `None` reveals nothing.
    pub reveal_radius: Option<SimScalar>,
    /// How the zone finds its targets: when it first searches, how often, and how long a
    /// search's mark admits a target (plan `2026-12-14-morph-sections` D-3).
    pub sampling: ZoneSampling,
    /// Ticks from the zone's break to the start of the leaving channel (5.0.14
    /// `LiberatorInterruptedMorphDelayPersistent`, 0.125 s → 2; plan `2026-12-14-morph-sections`
    /// D-4). Marks still running in them admit targets; the zone neither searches nor reveals.
    pub break_delay_ticks: u16,
}

/// How a zone finds its targets (plan `2026-12-14-morph-sections` D-3; 5.0.14
/// `LiberatorTargetMorphDelayPersistent`, `LiberatorTargetMorphPersistent` and the hidden buff
/// `LiberatorTargetMorphAGAttackable`). Catalog data, not hashed. Whole ticks, rounded half up
/// from Normal seconds × 25 / 1.4.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ZoneSampling {
    /// Ticks from the entering channel's start to the zone's creation (4 s → 71).
    pub delay_ticks: u16,
    /// Ticks between searches; the first search is one period after the creation (0.25 s → 4;
    /// Q0219 U-55). Positive.
    pub period_ticks: u16,
    /// Ticks a search's mark admits its unit as a target (0.3125 s → 6). Positive.
    pub mark_ticks: u16,
}

/// How a flyer lands into a ground stance (plan `2026-12-08-liberator-defender-viking-landing`
/// D-6, 5.0.14 `AssaultMode`: `IgnorePlacement 0`, `CollideRange 3.75`, the `Mover` section).
/// Catalog data, not hashed. Distances are world units; times are ticks of the entering channel,
/// counted from the end of its random extra (5.0.14 draws the extra before the sections).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LandingSpec {
    /// Greatest distance from the unit's position to its landing site (`CollideRange`): the site
    /// is the first free point of the placement search's rings within it.
    pub search_range: SimScalar,
    /// Channel tick at which the glide to the site begins (the `Mover` section's delay).
    pub glide_from_ticks: SimScalar,
    /// Channel tick at which the glide reaches the site (the `Mover` section's end).
    pub glide_until_ticks: SimScalar,
}

/// Which of its archetype's abilities a unit may use in one stance (plan `2026-12-08-zerg-burrow`
/// D-2): 5.0.14 gives each morphed unit type its own `AbilArray` (`QueenBurrowed` carries `stop`
/// and `BurrowQueenUp` only, `liberty` UnitData:11523–11524), so a burrowed unit casts none of the
/// abilities it has above ground. Catalog data, not hashed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum StanceAbilities {
    /// Every ability the archetype has (the behaviour of every mode that authors no list).
    #[default]
    All,
    /// Only the named abilities (by `AbilitySpec::name`), plus the `ToggleMode` ability that
    /// leaves this mode and any ability whose `AbilityUsage::in_mode` names this mode.
    Only(Vec<String>),
}

/// Declarative specification of a toggleable unit stance or transformation mode
/// (e.g., Siege Mode, Burrowed Mode, Fighter/Assault Mode, High-Impact Payload, Surveillance Mode, Cloak).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts of one stance (anchored, unpushable, hidden, burrowed), authored in data"
)]
pub struct UnitModeSpec {
    /// Canonical identifier for this mode (e.g., `"siege"`, `"burrowed"`, `"assault"`, `"cloaked"`).
    pub mode_name: String,
    /// Channel duration in ticks required to enter this mode: the time until the mode's stats
    /// (weapon, cloak, stance) apply. In `StarCraft` II that is the end of the morph's `Stats`
    /// section, delay plus duration, which may come before its longest (`Actor`) section ends:
    /// each `InfoArray` section drives its own subsystem (owner answer to Q0069). Siege Mode's
    /// `Stats` and `Actor` sections end together; the Lurker's `Stats` ends at 1.8332 Normal s,
    /// its `Actor` at 2.5.
    #[serde(default)]
    pub cast_ticks: u16,
    /// Channel duration in ticks required to leave this mode back to the default stance.
    #[serde(default)]
    pub leave_cast_ticks: u16,
    /// Greatest random extra added to the entering channel, in ticks (`StarCraft` II
    /// `RandomDelayMax` of the morph; drawn uniformly from `0..=max` with the world's seeded
    /// generator and rounded half up to whole ticks). 0 adds nothing and draws nothing.
    #[serde(default)]
    pub cast_random_delay_max_ticks: SimScalar,
    /// Greatest random extra added to the leaving channel, in ticks, drawn as
    /// `cast_random_delay_max_ticks` is.
    #[serde(default)]
    pub leave_random_delay_max_ticks: SimScalar,
    /// Whether the unit becomes immobile while this mode is active.
    #[serde(default)]
    pub is_immobile: bool,
    /// Whether the unit cannot be pushed by friendly units while this mode is active.
    #[serde(default)]
    pub unpushable: bool,
    /// Whether the unit is cloaked/burrowed (invisible without detection) in this mode.
    #[serde(default)]
    pub is_cloaked: bool,
    /// Whether the unit is burrowed in this mode: its body then touches only other burrowed
    /// bodies, so unburrowed units walk over it and it neither pushes nor is pushed by them
    /// (`StarCraft` II's burrowed Lurker collides only with `Burrow`, `void` UnitData:775; plan
    /// `2026-11-09-friendly-blocking` R6, B-93). Visibility is `is_cloaked`'s, not this field's;
    /// the snapshot presents a concealed unit in such a mode as burrowed rather than cloaked
    /// (plan `2026-11-09-effect-visualization` D-3).
    #[serde(default)]
    pub burrowed: bool,
    /// The collision class a unit has while this mode is active, when the mode authors one
    /// (`collision_class: Some("…")` in `units.ron`, resolved by `sim_core`'s catalog to its
    /// index; plan `2026-11-25-collision-classes` D-2). It wins over [`Self::burrowed`] for which
    /// bodies touch; `burrowed` still drives concealment and presentation. `None` leaves the class
    /// to `burrowed` and the archetype. Catalog data, not hashed.
    #[serde(default)]
    pub collision_class: Option<crate::ids::CollisionClass>,
    /// Optional sight radius override while in this mode (e.g., Surveillance Mode).
    #[serde(default)]
    pub sight_radius_override: Option<SimScalar>,
    /// The detection radius while this mode is active, in place of the archetype's
    /// `detection_radius`, world units (plan `2026-12-09-permanent-cloak-and-thor-modes` D-6:
    /// 5.0.14's `ObserverSiegeMode` detects 13.75 where the `Observer` detects 11); `None` keeps
    /// the archetype's. Allowed only on a detector archetype, positive and at most the stance's
    /// sight; detection keeps its completion, suppression and power filters. Read through
    /// `sim_core`'s `Entity::stance_detection_radius`. Catalog data, not hashed.
    #[serde(default)]
    pub detection_radius_override: Option<SimScalar>,
    /// Optional replacement ground weapon while in this mode (`Some(Some(w))` replaces weapon, `Some(None)` disables ground weapon e.g. when burrowed without spines, `None` keeps default weapon).
    #[serde(default)]
    pub ground_weapon_override: Option<Option<WeaponSpec>>,
    /// Optional replacement air weapon while in this mode: `Some(None)` removes the air weapon,
    /// `Some(Some(w))` replaces it, `None` keeps the archetype's (plan
    /// `2026-12-08-liberator-defender-viking-landing` D-2).
    #[serde(default)]
    pub air_weapon_override: Option<Option<WeaponSpec>>,
    /// The circle on the ground this mode is entered on and confined to (plan
    /// `2026-12-08-liberator-defender-viking-landing` D-3); `None` for every unzoned mode. A
    /// zoned mode is entered only with a target point, which its switch approaches first.
    #[serde(default)]
    pub zone: Option<ModeZoneSpec>,
    /// The plane and motion of this stance when it differs from the archetype's (plan
    /// `2026-12-08-liberator-defender-viking-landing` D-5: 5.0.14's landed Viking walks on the
    /// ground); `None` keeps the archetype's default locomotion.
    #[serde(default)]
    pub locomotion: Option<crate::locomotion::StanceLocomotion>,
    /// How a mode with a ground locomotion on an air archetype lands (plan
    /// `2026-12-08-liberator-defender-viking-landing` D-6: 5.0.14's `AssaultMode`); `None` for
    /// every other mode.
    #[serde(default)]
    pub landing: Option<LandingSpec>,
    /// The acquisition scan range in this stance, world units (5.0.14 `MinScanRange` of the
    /// stance's weapon: the landed Viking's 6.5); `None` keeps the archetype's.
    #[serde(default)]
    pub scan_range_override: Option<SimScalar>,
    /// Continuous energy drain per second (25 ticks) while this mode is active; mode deactivates if energy hits 0.
    #[serde(default)]
    pub energy_cost_per_second: SimScalar,
    /// The plain orders a unit in this mode accepts (plan `2026-11-23-anchored-commands` D-1):
    /// `StarCraft` II's morphed unit type's `stop` and `move` abilities, for example the sieged
    /// Siege Tank's Stop without Hold Position (`liberty` UnitData:5172-5174, no `move`) and
    /// the burrowed Lurker's both (`liberty` UnitData:793-796, `void` UnitData:767-769). The
    /// `units.ron` loader requires it; the client's command card and admission read it through
    /// `sim_core`'s `UnitArchetype::stance_orders`. Catalog data, not hashed.
    #[serde(default)]
    pub orders: StanceOrders,
    /// The abilities a unit in this stance may use (plan `2026-12-08-zerg-burrow` D-2):
    /// [`StanceAbilities::All`] by default; read through `sim_core`'s
    /// `UnitArchetype::stance_admits_ability`. Catalog data, not hashed.
    #[serde(default)]
    pub abilities: StanceAbilities,
    /// Life regained per tick while this mode is active, in place of the archetype's
    /// `hp_regen_per_tick` (plan `2026-12-08-zerg-burrow` D-3; plan `2026-11-23-regeneration`
    /// §14 F-1: 5.0.14's `RoachBurrowed` has its own `LifeRegenRate`); `None` keeps the archetype's. The
    /// archetype's regeneration delay still applies. Life per tick, not negative.
    #[serde(default)]
    pub hp_regen_per_tick: Option<SimScalar>,
    /// Whether the channel that enters this mode may be ended early (`StarCraft` II 5.0.14
    /// `Flags Interruptible` with a Cancel button on the entering morph, e.g. the burrow-downs,
    /// `liberty` AbilData:2554–3072): `UnitOrder::CancelChannel` or a non-queued order ends it
    /// at once and the unit stays in the stance it was leaving (plan
    /// `2026-12-12-sc2-mechanic-gaps` D-5). `false` (the engine default) runs it to its end.
    /// Catalog data, not hashed.
    #[serde(default)]
    pub interruptible_enter: bool,
    /// Whether the channel that leaves this mode may be ended early, as
    /// [`Self::interruptible_enter`] for the entering one (5.0.14's Thor switches are
    /// interruptible both ways, `swarmmulti` AbilData:138–204; no unburrow is). Catalog data,
    /// not hashed.
    #[serde(default)]
    pub interruptible_leave: bool,
    /// Whether the channel that enters this mode begins while the unit still moves, its speed
    /// falling by the deceleration of the stance it leaves until it is at rest (5.0.14
    /// `WaitUntilStopped 0` on the entering morph: the Observer's Surveillance Mode, the Viking's
    /// Assault Mode, the Liberator's Defender Mode; plan `2026-12-12-sc2-mechanic-gaps` D-6, M6–M8,
    /// Q0216 U-44). `false` (the `CAbilMorph` default `WaitUntilStopped 1`) stops the unit when
    /// the channel begins. Catalog data, not hashed.
    #[serde(default)]
    pub glides_to_rest: bool,
    /// Tick of the entering channel at which the unit's body takes the collision class of this
    /// mode (5.0.14 `CAbilMorph` `Collide` section end, Q0069: each section drives its own
    /// subsystem), counted after the channel's random extra; whole ticks, rounded half up from
    /// Normal s. Less than [`Self::cast_ticks`]. `None` (the default) switches the class with the
    /// stance at the channel's end, as a morph with no `Collide` section or one ending with `Stats`
    /// does (plan `2026-12-14-morph-sections` D-1, Q0219 U-52). Only the collision class changes
    /// at that tick; plane, weapons, sight, cloak and orders wait for the channel's end (U-54).
    /// Catalog data, not hashed.
    #[serde(default)]
    pub collide_ticks: Option<u16>,
    /// The same for the leaving channel and the default stance's class: less than
    /// [`Self::leave_cast_ticks`]. Catalog data, not hashed.
    #[serde(default)]
    pub leave_collide_ticks: Option<u16>,
    /// When a unit settled in this mode leaves it by itself, if its archetype declares the
    /// matching `AutocastSource::LeaveMode` and the unit's switch is on (5.0.14's burrow-ups
    /// with `Flags AutoCast`; plan `2026-12-12-sc2-mechanic-gaps` D-4). `None` for every mode
    /// left only by order. Catalog data, not hashed.
    #[serde(default)]
    pub auto_leave: Option<AutoLeaveSpec>,
    /// What this mode does to its structure's footprint (plan `2026-12-15-swarm-playable` D-8;
    /// 5.0.14's burrowed Creep Tumor takes `Footprint1x1Underground`, Q0175 (a)): `None` (the
    /// default) leaves the footprint as placed. Allowed only on a structure's mode with no
    /// leave path, as catalog validation checks. Catalog data, not hashed; the opened footprint
    /// itself is hashed with the map (`PlacedStructure::ground_open`).
    #[serde(default)]
    pub footprint: Option<ModeFootprint>,
    /// Tick of the entering channel at which [`Self::footprint`] applies, counted after the
    /// channel's random extra (5.0.14 has no `Footprint` section on any shipped morph, so no row
    /// authors one: plan `2026-12-15-swarm-playable` V-1, Q0227 U-63); whole ticks, below
    /// [`Self::cast_ticks`]. `None` (the default) applies it with the stance at the channel's
    /// end, the `Stats` end. Catalog data, not hashed.
    #[serde(default)]
    pub footprint_ticks: Option<u16>,
}

/// What a mode does to its structure's footprint cells (plan `2026-12-15-swarm-playable` D-8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ModeFootprint {
    /// The cells allow ground walking again and keep refusing building (5.0.14
    /// `Footprint1x1Underground`): the structure stays on its cells, a target and an occupant
    /// for placement, but no longer blocks ground movement.
    Underground,
}

/// Which enemies make a unit leave its mode by itself (plan `2026-12-12-sc2-mechanic-gaps` D-4;
/// 5.0.14 `AutoCastRange` and `AutoCastFilters` of a burrow-up): at least one enemy of its owner
/// within `range` of it, edge to edge (Q0216 U-39), visible to the owner, on an admitted plane,
/// and a structure only when `structures`. Catalog data, not hashed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AutoLeaveSpec {
    /// Greatest edge-to-edge distance to the enemy, world units; positive.
    pub range: SimScalar,
    /// Whether a ground enemy counts.
    pub ground: bool,
    /// Whether an air enemy counts.
    pub air: bool,
    /// Whether an enemy structure counts.
    pub structures: bool,
}

impl UnitModeSpec {
    /// The authored collide tick of this mode's switch in the given direction:
    /// [`Self::leave_collide_ticks`] when `leaving`, else [`Self::collide_ticks`]. Ticks of that
    /// channel after its random extra; `None` when the class changes at the channel's end.
    #[must_use]
    pub const fn collide_ticks_for(&self, leaving: bool) -> Option<u16> {
        if leaving {
            self.leave_collide_ticks
        } else {
            self.collide_ticks
        }
    }

    /// Whether the channel of this mode's switch in the given direction may be ended early:
    /// [`Self::interruptible_leave`] when `leaving`, else [`Self::interruptible_enter`].
    #[must_use]
    pub const fn interruptible(&self, leaving: bool) -> bool {
        if leaving {
            self.interruptible_leave
        } else {
            self.interruptible_enter
        }
    }
}

/// Static ability specification in the unit archetype.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent authored facts of one ability (single caster, deceleration, moving \
              cast, transient), each read by a different rule"
)]
pub struct AbilitySpec {
    /// Canonical display/debug name of the ability.
    pub name: String,
    /// Targeting mode and envelope.
    pub target_kind: AbilityTargetKind,
    /// Energy deducted from caster pool upon activation.
    pub energy_cost: SimScalar,
    /// Cooldown ticks before ability can be re-cast.
    pub cooldown_ticks: u16,
    /// Maximum casting range in world units (0 if self/instant).
    pub cast_range: SimScalar,
    /// Mechanical effect payload.
    pub effect: AbilityEffectSpec,
    /// Name of the command that leaves the mode of a [`AbilityTargetKind::ToggleMode`] ability
    /// (`StarCraft` II's button name, e.g. "Tank Mode" or "Unburrow"); `name` is the command that
    /// enters it. Required for a mode toggle and absent for every other target kind, as catalog
    /// validation checks. Display data only: the simulation never reads it.
    #[serde(default)]
    pub leave_name: Option<String>,
    /// Ticks the caster stays locked after the cast (`StarCraft` II `CastOutroTime`; plan
    /// `2026-11-10-spellcaster-mechanics` D-6, D-7).
    #[serde(default)]
    pub cast_backswing_ticks: u16,
    /// Whether a non-queued group command is sent to one caster only (`BestUnit`). Read for a
    /// targeted cast ([`Self::is_targeted_cast`]) and an effect tree run on the caster
    /// ([`Self::is_self_effect`]) only.
    #[serde(default = "default_true")]
    pub single_caster: bool,
    /// The units a `TargetEntity` ability may target.
    #[serde(default)]
    pub target_filter: Option<crate::effects::TargetFilter>,
    /// Placement of the effect tree's origin near the caster; the caster's position when
    /// absent.
    #[serde(default)]
    pub origin: Option<crate::effects::OriginPlacement>,
    /// When and how often the ability may be used (plan `2026-12-02-creep` D-10); the default
    /// when omitted.
    #[serde(default)]
    pub usage: AbilityUsage,
    /// Whether a caster stops without decelerating for this ability (`StarCraft` II 5.0.14
    /// `Flags NoDeceleration` of a `CAbilEffect` ability): it keeps its accelerated speed until
    /// its cast reach and halts on the tick the range check passes. `false` (the engine default,
    /// `core` AbilData:34–88): a caster with a finite deceleration brakes into its reach and
    /// stops at its deceleration. Read only for a targeted cast
    /// ([`AbilityEffectSpec::is_targeted_cast`]), as catalog validation checks (plan
    /// `2026-12-07-ability-no-deceleration` D-1). Catalog data, not hashed.
    #[serde(default)]
    pub stops_without_deceleration: bool,
    /// Whether the cast may begin while its caster still decelerates (`StarCraft` II 5.0.14
    /// `Flags AllowMovement`): `true` casts on the tick the range check passes and lets the
    /// caster glide on; `false` (the engine default) waits until the caster is at rest. Read only
    /// for a targeted cast (plan `2026-12-07-ability-no-deceleration` D-1, D-3). Catalog data,
    /// not hashed.
    #[serde(default)]
    pub casts_while_moving: bool,
    /// The 5.0.14 `Arc` of this ability: the whole width, in degrees, of the arc centred on the
    /// caster's heading within which the target must bear for the cast to start (plan
    /// `2026-12-14-cast-facing` D-1, D-2). A caster whose target bears outside half of it turns
    /// its hull towards the target first, at its own hull rate, and casts on the tick the turn
    /// brings the target inside. `0` (the default; Q0220 U-58, the engine default of a
    /// `CAbilEffect` that sets no `Arc`) means the caster faces the target exactly; `360` or more
    /// admits every bearing and never turns. Read only for a targeted effect cast
    /// ([`Self::is_targeted_cast`] with an [`AbilityEffectSpec::Effect`]), for a teleport aimed
    /// at a point ([`Self::is_point_teleport`], Amendment 1) and for a switch into a zoned mode,
    /// as catalog validation checks; converted by `SimAngle::half_arc`. Catalog data,
    /// not hashed.
    #[serde(default)]
    pub facing_arc_deg: SimScalar,
    /// Whether the ability is transient (`StarCraft` II 5.0.14 `Flags Transient`): casting it
    /// leaves the unit's orders, velocity, target and Hold Position as they were. Catalog
    /// validation allows it only on a `ToggleMode` ability whose mode keeps the default stance
    /// (a cloak: the Ghost's and the Banshee's, `liberty` AbilData:1241-1256, :1343-1358), whose
    /// switch then takes no channel, and whose `energy_cost` is paid on entering the mode only
    /// (the game's `Off` command is free). Plan `2026-11-05-sc2-deviation-fixes` Amendment 31,
    /// D-31-2. Catalog data, not hashed.
    #[serde(default)]
    pub transient: bool,
    /// The spell channel this ability holds while its effect lasts (5.0.14 `CAbilEffect` with a
    /// `Channeled` effect; plan `2026-12-08-control-spells` D-0); `None` (the default) for every
    /// ability that holds none. Catalog validation allows it only on a `TargetEntity` ability
    /// whose effect is an effect tree with exactly one channelled persistent. Catalog data, not
    /// hashed.
    #[serde(default)]
    pub channel: Option<ChannelSpec>,
    /// The prep of this ability's cast, ticks (5.0.14 `CAbilEffect` `PrepTime`, the Yamato's 3
    /// Normal s; plan `2026-12-15-hellbat-archon-battlecruiser` D-7): once the cast commits (in
    /// range, target admitted, cost paid and cooldown started) the caster holds it this long
    /// before the effect runs. `0` (the default) runs the effect at the commit. Read only for a
    /// targeted effect cast. Catalog data, not hashed.
    #[serde(default)]
    pub prep_ticks: u16,
    /// How far, in world units beyond [`Self::cast_range`] (both edge to edge), the target may go
    /// during the prep before the cast ends with its cooldown spent (5.0.14 `RangeSlop`, the
    /// Yamato's 10; plan D-7); at least zero. Read only with a prep. Catalog data, not hashed.
    #[serde(default)]
    pub range_slop: SimScalar,
    /// Whether no order of the caster's ends the cast's prep or finish hold (5.0.14 phases in
    /// `UninterruptibleArray`; the Yamato and the Hyperjump; plan D-7, D-8). Read only with a prep
    /// or a finish hold. Catalog data, not hashed.
    #[serde(default)]
    pub uninterruptible: bool,
    /// Whether none of the caster's weapons launches while this ability's order is the unit's
    /// current order or its prep runs (5.0.14 `BattlecruiserIsNotYamatoing` on the laser
    /// batteries' launches; plan D-6). Catalog data, not hashed.
    #[serde(default)]
    pub silences_weapons: bool,
    /// The hold after the cast's effect has started, ticks (5.0.14 `CAbilEffect` `FinishTime`,
    /// the Hyperjump's out, transit and arrival; plan D-8): the caster's order stays this
    /// ability's this long, so it neither moves nor takes another order when
    /// [`Self::uninterruptible`]. `0` (the default) holds nothing. Catalog data, not hashed.
    #[serde(default)]
    pub finish_ticks: u16,
}

/// A channelled ability (5.0.14 `CAbilEffect` with a `Channeled` effect; plan
/// `2026-12-08-control-spells` D-0): the caster holds the channel from the tick the cast commits
/// until its channelled persistent has made its last pulse, or until one of the breaks of D-1
/// ends it earlier. Catalog data, not hashed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent authored flags of one 5.0.14 channel (CancelableArray, UninterruptibleArray, a TargetIsVisible validator, Flags ReExecutable)"
)]
pub struct ChannelSpec {
    /// `RangeSlop`: how far, in world units beyond the ability's `cast_range` (both measured
    /// edge to edge), the target may go before the channel ends; at least zero.
    pub range_slop: SimScalar,
    /// `CancelableArray Channel`: the `UnitOrder::CancelChannel` command ends it.
    #[serde(default)]
    pub cancelable: bool,
    /// `UninterruptibleArray Channel`: a stun on the caster does not end it.
    #[serde(default)]
    pub uninterruptible: bool,
    /// The channel also ends when the target is not visible to the caster's player (a
    /// `TargetIsVisible` periodic validator).
    #[serde(default)]
    pub requires_target_visible: bool,
    /// `Flags ReExecutable`: when the channel finishes by itself (its persistent's last pulse)
    /// and no order waits behind it, the caster casts the ability once more on the same target,
    /// through ordinary admission; a refused re-cast is dropped (plan
    /// `2026-12-13-sc2-ability-mode-and-slop-gaps` D-5 and Amendment 1).
    #[serde(default)]
    pub re_executable: bool,
}

impl AbilityEffectSpec {
    /// Whether this effect is one the targeted cast pipeline runs when its ability aims at a
    /// point or a unit: an effect tree, a placed structure or a healer. Whether a given ability is a
    /// targeted cast is [`AbilitySpec::is_targeted_cast`], which also reads its target kind.
    #[must_use]
    pub const fn is_targeted_cast(&self) -> bool {
        matches!(
            self,
            Self::Effect(_) | Self::PlaceStructure(_) | Self::Healer(_)
        )
    }

    /// The healer payload of this effect, if it is one (plan `2026-12-16-heal-and-repair` D-1).
    #[must_use]
    pub const fn healer(&self) -> Option<&crate::healer::HealerSpec> {
        match self {
            Self::Healer(spec) => Some(spec),
            _ => None,
        }
    }
}

impl AbilitySpec {
    /// Whether a cast of this ability goes through the targeted cast pipeline (edge range, the
    /// approach walk, target admission and the single caster of a group command; plan
    /// `2026-11-10-spellcaster-mechanics` D-7): an effect tree or a placed structure aimed at a
    /// point or a unit. An `InstantSelf` effect tree is cast at once on the caster and is not one
    /// (plan `2026-11-05-sc2-deviation-fixes` Amendment 31, D-31-5).
    #[must_use]
    pub const fn is_targeted_cast(&self) -> bool {
        self.effect.is_targeted_cast()
            && !matches!(self.target_kind, AbilityTargetKind::InstantSelf)
    }

    /// Whether the command card offers this ability as a cast (plan
    /// `2026-11-05-sc2-deviation-fixes` Amendment 31): a targeted cast
    /// ([`Self::is_targeted_cast`]), an effect tree run on the caster ([`Self::is_self_effect`]),
    /// or a teleport aimed at a point. Mode toggles and the overclock have entries of their own.
    #[must_use]
    pub const fn is_cast_command(&self) -> bool {
        self.is_targeted_cast() || self.is_self_effect() || self.is_point_teleport()
    }

    /// Whether this ability is a teleport aimed at a point: a
    /// [`AbilityEffectSpec::BlinkTeleport`] with [`AbilityTargetKind::TargetPosition`] (5.0.14
    /// `CEffectTeleport` under a `CAbilEffectTarget`, such as Blink). Its caster faces the point
    /// before it teleports, by the ability's `facing_arc_deg` (plan `2026-12-14-cast-facing`
    /// Amendment 1).
    #[must_use]
    pub const fn is_point_teleport(&self) -> bool {
        matches!(self.target_kind, AbilityTargetKind::TargetPosition)
            && matches!(self.effect, AbilityEffectSpec::BlinkTeleport { .. })
    }

    /// Whether this ability runs its effect tree at once on its caster: an `InstantSelf` ability
    /// with an [`AbilityEffectSpec::Effect`] (D-31-5).
    #[must_use]
    pub const fn is_self_effect(&self) -> bool {
        matches!(self.target_kind, AbilityTargetKind::InstantSelf)
            && matches!(self.effect, AbilityEffectSpec::Effect(_))
    }
}

/// Bundle of optional mechanical capabilities possessed by an archetype.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent authored capabilities (dropoff, extractor, hidden harvesters, \
              ignored for defeat, morph orders only), each read by a different rule"
)]
pub struct ArchetypeCapabilities {
    /// Overclock / stim combat buff parameters (if capable).
    pub overclock: Option<OverclockSpec>,
    /// Resource harvesting parameters (if capable).
    pub harvester: Option<HarvesterSpec>,
    /// Damage-absorbing barrier raised on taking damage (if capable).
    #[serde(default)]
    pub barrier: Option<BarrierSpec>,
    /// Speed dash an attack order triggers by itself (if capable).
    #[serde(default)]
    pub attack_dash: Option<AttackDashSpec>,
    /// Rally set by itself when the structure is created (if capable; town halls).
    #[serde(default)]
    pub auto_rally: Option<AutoRallySpec>,
    /// Whether this structure serves as a resource dropoff node.
    pub is_resource_dropoff: bool,
    /// Whether this structure extracts vespene gas for harvesters.
    #[serde(default)]
    pub is_gas_extractor: bool,
    /// Whether a harvester gathering from this structure is inside it, hidden, for its gather
    /// (5.0.14 `Flags HideHarvesters` of the structure's resource behaviour; plan
    /// `2026-11-24-hidden-harvesters` D-1). Only a gas extractor may carry it.
    #[serde(default)]
    pub hides_harvesters: bool,
    /// Whether this structure counts for nothing in the end of a match: it keeps no player in it,
    /// and raising or losing it is no progress (a structure without 5.0.14's unit flag
    /// `PreventDefeat`).
    #[serde(default)]
    pub ignored_for_defeat: bool,
    /// How this unit raises structures of its own faction (5.0.14 `CAbilBuild` on the worker;
    /// plan `2026-12-10-faction-construction` D-1). `None` for every archetype that builds
    /// nothing; [`Self::can_construct`] reads it.
    #[serde(default)]
    pub builder: Option<BuilderSpec>,
    /// This unit's transport ability (5.0.14 `CAbilTransport`; plan
    /// `2026-12-07-transport-unload-cadence` D-1): its slots, counts, load range, unload reach
    /// and unload period. `None` for every archetype that carries nobody.
    #[serde(default)]
    pub transport: Option<crate::transport::TransportSpec>,
    /// Active abilities and spells available to this archetype.
    #[serde(default)]
    pub abilities: Vec<AbilitySpec>,
    /// Declarative transformation stances and operational modes.
    #[serde(default)]
    pub modes: Vec<UnitModeSpec>,
    /// A magazine of other units this unit builds, launches with its launch weapon and recalls
    /// (`StarCraft` II `CAbilArmMagazine`; plan `2026-11-28-carrier-interceptors` D-2). `None`
    /// for every unit without one.
    #[serde(default)]
    pub hangar: Option<HangarSpec>,
    /// Armed charges that each strike of this unit's weapons spends, rebuilt one at a time
    /// (`StarCraft` II's `CAbilArmMagazine` with `External` members: the Brood Lord's escorts;
    /// plan `2026-11-28-broodlings` D-3). `None` for every unit whose strikes need nothing.
    #[serde(default)]
    pub strike_magazine: Option<StrikeMagazineSpec>,
    /// Units created where this unit dies, after a delay (`StarCraft` II's `DeathResponse` that
    /// runs a delayed `CEffectCreateUnit`: the Zerg structures' Broodlings; plan
    /// `2026-12-01-death-spawns-and-hangar-commands` D-1). `None` for every unit that leaves
    /// nothing.
    #[serde(default)]
    pub death_spawn: Option<DeathSpawnSpec>,
    /// The weapon whose attacker-centred area this unit releases at its own position with no
    /// target, by an [`AbilityEffectSpec::Detonate`] command and, when [`DetonationSpec::on_death`]
    /// says so, when it dies (5.0.14 `VolatileBurst` and `BanelingExplode`; plan
    /// `2026-12-12-sc2-mechanic-gaps` D-3). `None` for every unit that does not detonate.
    #[serde(default)]
    pub detonation: Option<DetonationSpec>,
    /// The name of the creep source rule (`assets/catalog/creep_rules.ron`) this structure
    /// spreads creep by (5.0.14 `CBehaviorCreepSource` on the unit, e.g. `makeCreep8x6`; plan
    /// `2026-12-02-creep` D-2). `None` for every archetype that spreads no creep.
    #[serde(default)]
    pub creep_source: Option<String>,
    /// A creep source this unit switches on and off itself (5.0.14 `GenerateCreep`; plan
    /// `2026-12-02-creep` D-3). `None` for every unit without the switch.
    #[serde(default)]
    pub creep_generation: Option<crate::creep::CreepGenerationSpec>,
    /// Damage this structure takes while its cell has no creep (5.0.14
    /// `ZergBuildingNotOnCreep`; plan `2026-12-02-creep` D-9). `None` for every archetype
    /// creep does not concern.
    #[serde(default)]
    pub off_creep_damage: Option<crate::creep::OffCreepDamageSpec>,
    /// The morphs this archetype can make into other archetypes (5.0.14 `CAbilMorph`; plan
    /// `2026-12-02-morphs-larva-warpin-power` D-1), at most one per target. Empty for every
    /// archetype that morphs into nothing.
    #[serde(default)]
    pub morphs: Vec<crate::morph::MorphSpec>,
    /// The merge this unit makes with a partner into a new unit (5.0.14 `CAbilMerge`, the
    /// templars' Archon Warp; plan `2026-12-15-hellbat-archon-battlecruiser` D-4); `None` for
    /// every archetype that merges with nothing.
    #[serde(default)]
    pub merge: Option<crate::merge::MergeSpec>,
    /// The power fields this structure provides (5.0.14 `CBehaviorPowerSource`; plan
    /// `2026-12-02-morphs-larva-warpin-power` D-12). Empty for every archetype that powers
    /// nothing.
    #[serde(default)]
    pub power_sources: Vec<crate::power::PowerSourceSpec>,
    /// This structure's need for power (5.0.14 `CBehaviorPowerUser`; plan D-12). `None` for
    /// every archetype that works without power.
    #[serde(default)]
    pub power_user: Option<crate::power::PowerUserSpec>,
    /// The production lines this structure adds to the one it touches and serves (5.0.14's
    /// Reactor). `None` for every archetype that adds none.
    #[serde(default)]
    pub extra_lines: Option<crate::extra_lines::ExtraLinesSpec>,
    /// This gate's warp ability (5.0.14 `CAbilWarpTrain`; plan
    /// `2026-12-02-morphs-larva-warpin-power` D-13): what it warps in, into which power network,
    /// how fast and at what charge. `None` for every archetype that warps nothing in.
    #[serde(default)]
    pub warp_train: Option<crate::warp::WarpTrainSpec>,
    /// This structure's larva spawning (5.0.14 `SpawnLarva`; plan
    /// `2026-12-02-morphs-larva-warpin-power` D-8): which larva it spawns, how often, how many and
    /// where. `None` for every archetype that spawns no larva.
    #[serde(default)]
    pub larva: Option<crate::larva::LarvaSpec>,
    /// This unit's own larva rules (5.0.14 `LarvaWander`, `DeathOffCreep`; plan D-14, §11): its
    /// wander and its need for creep. `None` for every unit that is no larva.
    #[serde(default)]
    pub larva_body: Option<crate::larva::LarvaBodySpec>,
    /// Whether a player's orders reach this unit only to morph it (B-298; 5.0.14's larva, whose
    /// one command is `LarvaTrain`: Liquipedia *Larva (`LotV`)*, "Larvae cannot be directly
    /// controlled"). Command admission drops such a unit from every order other than
    /// `UnitOrder::Morph` and `UnitOrder::CancelMorph`, refusing a command it leaves with no
    /// recipient; its default stance has no Stop, Hold Position or A command. Movement the
    /// simulation gives the unit itself (the larva's wander) is no player order and is not
    /// affected. `false` for every unit a player commands freely.
    #[serde(default)]
    pub morph_orders_only: bool,
    /// The abilities this archetype uses by itself behind a per-unit switch the player toggles
    /// (5.0.14 `Flags AutoCast`; plan `2026-12-07-autocast-toggle` D-1), in the order of the
    /// unit's switch bits; at most [`crate::autocast::MAX_AUTOCASTS`]. Empty for every archetype
    /// without one.
    #[serde(default)]
    pub autocasts: Vec<crate::autocast::AutocastSpec>,
    /// Statuses (`statuses.ron` keys of `innate_only` statuses) this archetype always carries
    /// (5.0.14 `BehaviorArray` buffs such as the Ultralisk's `Frenzy`; plan
    /// `2026-12-08-control-spells` D-9). They are never instances and carry no state; only
    /// target filters' `without_statuses` read them. Empty for every other archetype.
    #[serde(default)]
    pub innate_statuses: Vec<String>,
    /// How this unit crosses cliffs (5.0.14 mover `PathMode Scaler` or `Jumper`; plan
    /// `2026-12-10-cliff-walkers-and-jumpers` D-1): its largest cliff step and, for a jumper, its
    /// jump. Present exactly on a cliff walker or cliff jumper; `None` for every other archetype.
    #[serde(default)]
    pub cliff_traversal: Option<crate::cliff::CliffTraversalSpec>,
}

impl ArchetypeCapabilities {
    /// Whether this unit can raise structures of its own faction: it carries a
    /// [`BuilderSpec`] (plan `2026-12-10-faction-construction` D-1).
    #[must_use]
    pub const fn can_construct(&self) -> bool {
        self.builder.is_some()
    }
}

/// How a unit raises structures (5.0.14 `CAbilBuild` on the worker; plan
/// `2026-12-10-faction-construction` D-1). The catalog refuses it on a structure row, refuses
/// [`PeonRule::Consumed`] on a unit with no supply cost and refuses [`PeonRule::Maintained`] with
/// [`BuildApproach::Centre`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuilderSpec {
    /// What happens to the builder once the foundation is laid.
    pub peon: PeonRule,
    /// Where the builder stands to lay the foundation.
    pub approach: BuildApproach,
}

/// The builder's part in a construction (5.0.14 `PeonMaintained`, `PeonHide`,
/// `PeonKillFinish`; plan `2026-12-10-faction-construction` D-1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PeonRule {
    /// The foundation advances only while a builder works at its edge (`PeonMaintained 1`, the
    /// `CAbilBuild` default; the SCV's `TerranBuild`).
    Maintained,
    /// The builder is free once the foundation is laid, which raises itself (`PeonMaintained 0`;
    /// the Probe's `ProtossBuild`).
    Released,
    /// The builder is hidden inside the foundation, removed at completion and returned by a
    /// cancel (`PeonHide 1`, `PeonKillFinish 1`; the Drone's `ZergBuild`).
    Consumed,
}

/// Where a builder lays its foundation from (5.0.14 `RangeIncludesBuilding`; plan
/// `2026-12-10-faction-construction` D-1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BuildApproach {
    /// From the site's edge: the build range is measured to the footprint
    /// (`RangeIncludesBuilding 1`, the `CAbilBuild` default).
    Edge,
    /// From the site's centre: the build range is measured to the footprint's centre point
    /// (`RangeIncludesBuilding 0`; the Drone's `ZergBuild`).
    Centre,
}

/// How a unit detonates (plan `2026-12-12-sc2-mechanic-gaps` D-3): the weapon of its default
/// stance whose area it releases at its own position with no target, and whether a death by any
/// other cause releases it once (5.0.14 `BanelingExplode`'s `DeathResponse`, `liberty`
/// BehaviorData:1141–1149). Catalog validation requires the weapon to exist, to be a
/// `suicide_on_attack` weapon and to have an attacker-centred splash. Catalog data, not hashed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DetonationSpec {
    /// The archetype's weapon slot whose area is released (`weapon`, `ground_weapon` or
    /// `air_weapon` of the default stance).
    pub weapon: crate::presentation::WeaponSlot,
    /// Whether the unit detonates when it dies of anything but its own detonation, unless it is
    /// hidden (5.0.14 `CasterIsNotHidden`, `liberty` EffectData:1740).
    pub on_death: bool,
}

/// What a dying unit leaves behind (plan `2026-12-01-death-spawns-and-hangar-commands` D-1):
/// `StarCraft` II's death response whose persistent waits `ExpireDelay` and then runs a
/// `CEffectCreateUnit` at the death point for the dead unit's owner. The catalog resolves the
/// authored unit slug to its id once at load; validation keeps `count` in 1 to 16 and the created
/// unit a mobile, supply-free unit that creates nothing in turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeathSpawnSpec {
    /// The archetype created (RON: its slug).
    pub unit: UnitTypeId,
    /// Units created (`SpawnCount`), 1 to 16.
    pub count: u8,
    /// Ticks from the death to the creation (`ExpireDelay` of the persistent). The reap is the
    /// tick's last phase and creation runs in the next ticks' upkeep, so a unit dying on tick D
    /// with a delay of `n ≥ 1` leaves its units on tick D + n, and a delay of 0 on tick D + 1.
    pub delay_ticks: u16,
    /// World units around the death point searched for a place valid for the created unit's
    /// movement layer; 0 tries the death point alone (`CreateFlags Placement 0`).
    pub search_range: SimScalar,
    /// The timed life each created unit gets; `None` for a unit that lives until killed.
    pub timed_life: Option<TimedLifeSpec>,
    /// Whether a unit that dies under construction leaves nothing (`BuffFlags
    /// DisableWhileUnderConstruction`).
    pub disabled_while_constructing: bool,
}

/// A strike magazine's authored rules (plan `2026-11-28-broodlings` D-3): `StarCraft` II's
/// `CAbilArmMagazine` whose members never become units of their own, so only their count, their
/// build and their arming decide anything. A release of the unit's weapon spends one armed
/// charge per strike, up to the weapon's `attacks_count`; with none armed the weapon starts no
/// swing. Catalog validation keeps `arming_ticks` below `build_ticks`, so at most one charge
/// arms at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StrikeMagazineSpec {
    /// Charges held at most, armed, arming and building together (`StarCraft` II's two escorts).
    pub capacity: u8,
    /// Charges armed when the unit is created (`CountStart`).
    pub start: u8,
    /// Ticks to build one charge; one builds at a time (`InfoArray Ammo1 Time`).
    pub build_ticks: u16,
    /// Ticks from a charge's build to its arming (`BroodlingAttackDelay`); 0 arms it at once.
    pub arming_ticks: u16,
}

/// A hangar: a magazine of up to `max_count` members of one other archetype, built one at a time
/// from the owner's resources, launched by the unit's launch weapon and recalled (`StarCraft` II
/// `CAbilArmMagazine`, `liberty` AbilData:2083; plan `2026-11-28-carrier-interceptors` D-2). The
/// catalog resolves the authored member slug to its id once at load.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HangarSpec {
    /// The archetype of every member.
    pub member: UnitTypeId,
    /// Members docked, launched and building together, at most (`MaxCount`).
    pub max_count: u8,
    /// Members docked, free, when the hangar unit is created (`CountStart`).
    pub start_count: u8,
    /// Ticks to build one member (`Time`, the ability's, not the member archetype's).
    pub build_ticks: u16,
    /// Builds queued at most (`QueueSize` of the hangar's queue), the one in progress included.
    pub queue_size: u8,
    /// Whether a new hangar unit queues builds by itself while the owner can pay
    /// (`AutoBuildOn`): the state of its switch at creation, `HangarState::auto_build` in
    /// `sim_core` afterwards (plan `2026-12-01-death-spawns-and-hangar-commands` D-7).
    pub auto_build: bool,
    /// Whether the player may switch automatic builds on and off (`AutoBuild`, an autocast;
    /// plan `2026-12-01-death-spawns-and-hangar-commands` D-7). Omitted in RON: `false`.
    #[serde(default)]
    pub auto_build_toggle: bool,
    /// Centre-to-centre distance, world units, beyond which a launched member returns
    /// (`Leash`).
    pub leash: SimScalar,
    /// What happens to launched members when the hangar unit dies.
    pub on_death: HangarDeath,
}

/// What happens to a hangar's launched members when the hangar unit dies (plan
/// `2026-11-28-carrier-interceptors` D-9), authored so that the rule is data, not assumed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HangarDeath {
    /// Every launched member dies on the same tick (5.0.14's interceptors explode with their
    /// Carrier; plan §2.1 S18).
    KillMembers,
}

/// Network/relay bundle containing all validated player commands scheduled for a tick.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TickInputBundle {
    /// Target simulation tick.
    pub tick: Tick,
    /// Player commands executed at this tick.
    pub commands: Vec<PlayerCommand>,
    /// Expected simulation state checksum of the preceding tick (for desync detection).
    pub state_checksum: Option<u64>,
}

/// Alias for `TickInputBundle` consumed by `sim_core`.
pub type TickBundle = TickInputBundle;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::math::SimScalar;

    #[test]
    fn stance_orders_constants_and_round_trip() {
        assert_eq!(StanceOrders::default(), StanceOrders::NONE);
        assert_eq!(
            StanceOrders::ALL,
            StanceOrders {
                stop: true,
                hold_position: true,
                attack: AttackCommand::Attack,
            }
        );
        let stop_only = StanceOrders {
            stop: true,
            hold_position: false,
            attack: AttackCommand::Attack,
        };
        let text = ron::to_string(&stop_only).expect("invariant: plain data serializes");
        assert_eq!(
            ron::from_str::<StanceOrders>(&text).expect("invariant: its own output parses"),
            stop_only
        );
        assert!(ron::from_str::<StanceOrders>("(stop: true, hold: true)").is_err());
        // The A command is required, as the plain orders are (plan `2026-11-24-attack-orders`
        // D-1), and each of its three values reads back.
        assert!(ron::from_str::<StanceOrders>("(stop: true, hold_position: true)").is_err());
        for attack in [
            AttackCommand::None,
            AttackCommand::ScanMove,
            AttackCommand::Attack,
        ] {
            let orders = StanceOrders {
                stop: true,
                hold_position: true,
                attack,
            };
            let text = ron::to_string(&orders).expect("invariant: plain data serializes");
            assert_eq!(
                ron::from_str::<StanceOrders>(&text).expect("invariant: its own output parses"),
                orders
            );
        }
        assert_eq!(AttackCommand::default(), AttackCommand::None);
    }

    #[test]
    fn test_commands_serde() {
        let order = UnitOrder::Move {
            target: SimVec2::new(SimScalar::from_i32(10), SimScalar::from_i32(20)),
        };
        let cmd = PlayerCommand {
            player_id: PlayerId(0),
            entities: vec![EntityId(1), EntityId(2)],
            order,
            queue: false,
        };
        let bundle = TickInputBundle {
            tick: Tick(100),
            commands: vec![cmd],
            state_checksum: Some(0xDEAD_BEEF),
        };

        let ron_str = ron::to_string(&bundle).expect("invariant: valid ron serialization");
        let decoded: TickInputBundle =
            ron::from_str(&ron_str).expect("invariant: valid ron deserialization");
        assert_eq!(bundle, decoded);
    }

    /// Plan `2026-11-28-broodlings` D-3: capabilities that leave the strike magazine out have
    /// none; an authored magazine reads its capacity, start, build and arming ticks.
    #[test]
    fn strike_magazine_defaults_to_none_and_reads_its_fields(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let text = ron::to_string(&ArchetypeCapabilities::default())?;
        let field = "strike_magazine:None";
        assert!(text.contains(field), "premise: the field is written");
        let omitted: ArchetypeCapabilities =
            ron::from_str(&text.replace(&format!(",{field}"), ""))?;
        assert_eq!(omitted.strike_magazine, None);
        let read: ArchetypeCapabilities = ron::from_str(&text.replace(
            field,
            "strike_magazine:Some((capacity:2,start:2,build_ticks:45,arming_ticks:9))",
        ))?;
        assert_eq!(
            read.strike_magazine,
            Some(StrikeMagazineSpec {
                capacity: 2,
                start: 2,
                build_ticks: 45,
                arming_ticks: 9,
            })
        );
        Ok(())
    }

    /// Plan `2026-12-01-death-spawns-and-hangar-commands` D-1: capabilities that leave the death
    /// spawn out have none; an authored one reads its unit, count, delay, range, timed life and
    /// construction rule.
    #[test]
    fn death_spawn_defaults_to_none_and_reads_its_fields() -> Result<(), Box<dyn std::error::Error>>
    {
        let text = ron::to_string(&ArchetypeCapabilities::default())?;
        let field = "death_spawn:None";
        assert!(text.contains(field), "premise: the field is written");
        let omitted: ArchetypeCapabilities =
            ron::from_str(&text.replace(&format!(",{field}"), ""))?;
        assert_eq!(omitted.death_spawn, None);
        let spawn = DeathSpawnSpec {
            unit: UnitTypeId(48),
            count: 9,
            delay_ticks: 9,
            search_range: SimScalar::ZERO,
            timed_life: Some(TimedLifeSpec {
                ticks: 143,
                random_extra_ticks: 5,
            }),
            disabled_while_constructing: true,
        };
        let authored = format!("death_spawn:Some({})", ron::to_string(&spawn)?);
        let read: ArchetypeCapabilities = ron::from_str(&text.replace(field, &authored))?;
        assert_eq!(read.death_spawn, Some(spawn));
        Ok(())
    }

    /// Plan `2026-12-02-creep` WP6: the creep generation switch reads and writes as RON in a
    /// tick bundle, in its authored form.
    #[test]
    fn the_creep_generation_switch_round_trips() -> Result<(), Box<dyn std::error::Error>> {
        for on in [false, true] {
            let order = UnitOrder::SetCreepGeneration { on };
            let text = ron::to_string(&order)?;
            assert_eq!(ron::from_str::<UnitOrder>(&text)?, order, "{text}");
        }
        assert_eq!(
            ron::from_str::<UnitOrder>("SetCreepGeneration(on: true)")?,
            UnitOrder::SetCreepGeneration { on: true }
        );
        Ok(())
    }

    /// Plan `2026-12-02-morphs-larva-warpin-power` WP1: the morph commands read and write as RON
    /// in a tick bundle, in their authored form.
    #[test]
    fn the_morph_commands_round_trip() -> Result<(), Box<dyn std::error::Error>> {
        for order in [
            UnitOrder::Morph {
                into: UnitTypeId(7),
            },
            UnitOrder::CancelMorph,
        ] {
            let text = ron::to_string(&order)?;
            assert_eq!(ron::from_str::<UnitOrder>(&text)?, order, "{text}");
        }
        assert_eq!(
            ron::from_str::<UnitOrder>("Morph(into: (7))")?,
            UnitOrder::Morph {
                into: UnitTypeId(7)
            }
        );
        Ok(())
    }

    /// Plan `2026-12-02-morphs-larva-warpin-power` WP6: the warp-in command reads and writes as
    /// RON in a tick bundle, its point exact.
    #[test]
    fn the_warp_in_command_round_trips() -> Result<(), Box<dyn std::error::Error>> {
        let order = UnitOrder::WarpIn {
            product: UnitTypeId(4),
            point: SimVec2::new(SimScalar::from_num(20.5), SimScalar::from_num(17.25)),
        };
        let text = ron::to_string(&order)?;
        assert_eq!(ron::from_str::<UnitOrder>(&text)?, order, "{text}");
        Ok(())
    }

    /// Plan `2026-12-01-death-spawns-and-hangar-commands` D-6: the hangar commands read and write
    /// as RON in a tick bundle, and an order written before them still reads unchanged.
    #[test]
    fn hangar_commands_round_trip_and_older_orders_read_unchanged(
    ) -> Result<(), Box<dyn std::error::Error>> {
        for order in [
            UnitOrder::HangarBuild,
            UnitOrder::HangarCancelLast,
            UnitOrder::SetHangarAutoBuild { enabled: false },
            UnitOrder::SetHangarAutoBuild { enabled: true },
        ] {
            let text = ron::to_string(&order)?;
            assert_eq!(ron::from_str::<UnitOrder>(&text)?, order, "{text}");
        }
        assert_eq!(
            ron::from_str::<UnitOrder>("SetHangarAutoBuild(enabled: false)")?,
            UnitOrder::SetHangarAutoBuild { enabled: false }
        );
        assert_eq!(
            ron::from_str::<UnitOrder>("Follow(target: (7))")?,
            UnitOrder::Follow {
                target: EntityId(7),
                kind: FollowKind::Move,
            }
        );
        Ok(())
    }

    /// A surrender, which names no unit, reads and writes as RON as other commands do.
    #[test]
    fn a_surrender_round_trips() -> Result<(), Box<dyn std::error::Error>> {
        let command = PlayerCommand {
            player_id: PlayerId(1),
            entities: Vec::new(),
            order: UnitOrder::Surrender,
            queue: false,
        };
        let text = ron::to_string(&command)?;
        assert_eq!(ron::from_str::<PlayerCommand>(&text)?, command, "{text}");
        Ok(())
    }

    /// Plan `2026-12-01-death-spawns-and-hangar-commands` D-7: a hangar that leaves
    /// `auto_build_toggle` out may not be switched; an authored `true` reads.
    #[test]
    fn auto_build_toggle_defaults_to_false() -> Result<(), Box<dyn std::error::Error>> {
        let spec = HangarSpec {
            member: UnitTypeId(3),
            max_count: 8,
            start_count: 4,
            build_ticks: 214,
            queue_size: 5,
            auto_build: true,
            auto_build_toggle: true,
            leash: SimScalar::from_i32(12),
            on_death: HangarDeath::KillMembers,
        };
        let text = ron::to_string(&spec)?;
        let field = ",auto_build_toggle:true";
        assert!(
            text.contains(field),
            "premise: the field is written: {text}"
        );
        let omitted: HangarSpec = ron::from_str(&text.replace(field, ""))?;
        assert!(!omitted.auto_build_toggle);
        assert_eq!(ron::from_str::<HangarSpec>(&text)?, spec);
        Ok(())
    }
}
