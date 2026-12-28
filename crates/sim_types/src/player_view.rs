//! What one player may know of the match, as a plain record for that player's interface.
//!
//! # Responsibility
//! Defines [`PlayerView`], the viewer-scoped counterpart of the global
//! [`RenderSnapshot`](crate::RenderSnapshot), and the facts a command card and placement ghost
//! need: queues, cargo, carriers, what can be made and why not, and which nodes are in sight.
//!
//! # How it fits
//! `sim_core` fills the record through `SimWorld::write_player_view`, and the client reads it.
//! It lives here because the client and the simulation both name it, and `sim_types` is the only
//! crate between them. It is derived output: it is not checksummed, and it is not an input to
//! the simulation.
//!
//! # Invariants
//! - Everything hidden from the viewer is absent by construction, so a reader cannot leak it. A
//!   remembered structure is created only from the viewer's own sight and holds the pose that
//!   sight showed, so it leaks nothing the viewer was not shown.
//! - Integers and enums, except presentation output converted from fixed point on its way out
//!   (charter §3.2): a rally's point, an order path's point and the render records of attack
//!   snapshots and remembered structures. Nothing here flows back into the simulation.
//! - Every list has a documented sort order, so equal worlds give equal views.
//! - `visibility.len() == map_width * map_height`, in row-major order.

use crate::autocast::AutocastMask;
use crate::commands::UnitOrder;
use crate::effects::StatusId;
use crate::enums::VisibilityState;
use crate::ids::{EntityId, FactionId, PlayerId, ResourceNodeId, Tick, UnitTypeId};
use crate::power::PowerNetworkId;
use crate::snapshot::{BubbleRenderInstance, PlayerStatusView};
use crate::supply::Supply;
use serde::{Deserialize, Serialize};

/// One player's knowledge of the match at one executed tick.
///
/// A record is meant to be reused: the writer clears and refills it in place. A viewer outside
/// the supported player slots gets an empty record.
// PERFORMANCE RATIONALE:
// Why: The HUD reads queues every frame and they are rewritten every tick.
// What: One flat job slab addressed by range, refilled in place.
// Trade-off: Readers slice by range rather than holding a nested Vec.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PlayerView {
    /// Executed tick this view describes.
    pub tick: Tick,
    /// The player this view was written for.
    pub viewer: PlayerId,
    /// The viewer's economy and standing.
    pub status: PlayerStatusView,
    /// Map width in grid cells.
    pub map_width: u32,
    /// Map height in grid cells.
    pub map_height: u32,
    /// Row-major: `y * map_width + x`.
    pub visibility: Vec<VisibilityState>,
    /// The viewer's structures with a non-empty queue, by entity ID.
    pub queues: Vec<StructureQueueView>,
    /// Jobs of all `queues`, flat. Each queue addresses a range of this.
    pub jobs: Vec<QueuedJobView>,
    /// The viewer's carriers, by entity ID.
    pub carriers: Vec<CarrierView>,
    /// The viewer's units holding cargo, sorted. Another player's load is no secret of the view:
    /// it is on the unit's bubble ([`crate::BubbleRenderInstance::carried`]), for whoever may see
    /// that bubble.
    pub laden: Vec<EntityId>,
    /// Types of which the viewer has a completed, living entity outside any carrier, sorted.
    ///
    /// This is the set prerequisites are judged against.
    pub completed_types: Vec<UnitTypeId>,
    /// Everything the viewer's entities could make or raise, sorted by subject.
    pub options: Vec<CommandOptionView>,
    /// Types the viewer owns whose overclock is researched, sorted.
    pub overclock_ready: Vec<UnitTypeId>,
    /// Nodes in `Visible` cells, by node ID.
    pub visible_nodes: Vec<VisibleNodeView>,
    /// The viewer's living, uncarried units whose archetype declares modes, by entity ID.
    pub mode_states: Vec<ModeStateView>,
    /// Abilities of the viewer's completed types that still need research, sorted by type and
    /// then ability index.
    pub ability_locks: Vec<AbilityLockView>,
    /// Concealed entities of other players that the viewer sees and detects now, sorted: each
    /// stands in a cell covered by one of the viewer's detectors, and that cell is `Visible` to
    /// the viewer or the entity is attack-revealed to it (plan
    /// `2026-11-24-owner-answers-cliff-and-vision` D-4). A concealed entity not listed is hidden
    /// from the viewer (plan `2026-11-09-effect-visualization` D-5). Never holds the viewer's
    /// own entities.
    #[serde(default)]
    pub revealed: Vec<EntityId>,
    /// Readiness of every cast the command card offers (`AbilitySpec::is_cast_command`: a
    /// targeted effect tree or placed structure, an effect tree on the caster, a teleport) of the
    /// viewer's living, uncarried, completed units, sorted by entity ID and then ability index
    /// (plan `2026-11-10-spellcaster-mechanics` D-10). The command card reads its cooldown and
    /// energy locks here.
    #[serde(default)]
    pub cast_states: Vec<CastStateView>,
    /// The energy of the viewer's living, uncarried, completed units whose archetype has
    /// energy, sorted by entity ID. No other player's energy is ever here. Omitted when empty,
    /// so a view without such a unit keeps its bytes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub energies: Vec<EnergyView>,
    /// The viewer's production structures' rally waypoints that resolve to a point, one entry
    /// per waypoint, sorted by entity ID, slot and index (plans `2026-11-23-production-queue`
    /// D-10 and `2026-11-25-rallies` D-7).
    #[serde(default)]
    pub rallies: Vec<RallyView>,
    /// Living, uncarried entities of other players that their own attacks reveal to the viewer
    /// now (plan `2026-11-23-vision-and-detection` D-5, D-6), sorted by ID: visible to the
    /// viewer although their cell may not be; concealed ones still need `revealed`. Never holds
    /// the viewer's own entities.
    #[serde(default)]
    pub attack_revealed: Vec<EntityId>,
    /// Attackers of other players that struck the viewer's units from where the viewer did not
    /// see them, each as it stood at its last such strike, sorted by entity ID (plan
    /// `2026-11-24-attacker-snapshot` D-4): `StarCraft` II's `Visibility Snapshot`. The strike may
    /// be a weapon's damage, a weapon missile's release at one of the viewer's units, or a spell's
    /// damage or unit-aimed missile, whose attacker is the caster (plan
    /// `2026-11-27-launch-and-spell-visibility` D-3); the entry does not say which. An entry
    /// stays until the viewer sees its spot or the attacker itself, and at most the catalog's
    /// `attack_snapshot_cap_ticks` after `struck` (plan Amendment 1). It is an image, never a
    /// target: an attacker listed here is in neither `revealed` nor `attack_revealed` for being
    /// listed. Skipped when empty, so a record without snapshots keeps its serialized bytes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attack_snapshots: Vec<AttackSnapshotView>,
    /// The viewer's living hangar units outside any carrier, by entity ID (plan
    /// `2026-12-01-death-spawns-and-hangar-commands` D-10): the card's hangar entries and the
    /// focused unit's member line read them. Never holds another player's. Skipped when empty,
    /// so a record without hangar units keeps its serialized bytes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hangars: Vec<HangarView>,
    /// Structures of other players the viewer was shown and does not see now, each as it last
    /// saw it, sorted by entity (`StarCraft` II's `FogVisibility Snapshot`; plan
    /// `2026-12-01-minimap` Amendment 1, D-16). An entry stays until the viewer sees its spot or
    /// the structure itself elsewhere; never while the structure is shown, and never for an entity
    /// listed in `attack_snapshots`. An image, never a target. Skipped when empty, so a record
    /// without remembered structures keeps its serialized bytes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remembered_structures: Vec<RememberedStructureView>,
    /// The places of the viewer's own units' queued orders, front of each queue first, sorted by
    /// `(entity, index)` (plan `2026-12-02-small-fixes-round` N-4, B-249): the client draws a
    /// selected unit's order path through them, as 5.0.14 draws its `DefaultPath`. An order on a
    /// unit of another player is listed only while the viewer is shown that unit, so no enemy in
    /// fog leaks. A target the unit found by itself (`AttackOrigin::Acquired`) is left out: only
    /// what the player ordered is listed. Never holds another player's units. Skipped when empty,
    /// so a record without order paths keeps its serialized bytes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub order_paths: Vec<OrderPathView>,
    /// The structures the viewer's own units are ordered to build or to lay by an ability, and
    /// have not begun, front of each queue first, sorted by entity ID: the client marks each
    /// site until its foundation is laid or its order ends. Never holds another player's units.
    /// Skipped when empty, so a record without such orders keeps its serialized bytes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub planned_sites: Vec<PlannedSiteView>,
    /// The viewer's living, completed units outside any carrier whose archetype has a creep
    /// generation switch, by entity ID (plan `2026-12-02-creep` WP6): the card's Generate Creep
    /// entry reads them. Never holds another player's. Skipped when empty, so a record without
    /// such units keeps its serialized bytes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub creep_generation: Vec<CreepGenerationView>,
    /// The creep the viewer knows of (plan `2026-12-02-creep` D-12, §4, WP7): one bit per map
    /// cell, row-major, bit `i % 64` of word `i / 64` for cell `y * map_width + x`. A cell the
    /// viewer sees now holds the true creep, an explored cell in fog the creep last seen there,
    /// an unexplored cell none. Empty when the viewer knows of no creep at all; skipped then, so
    /// a record without creep keeps its serialized bytes. Creep is neutral: whose source made
    /// it is not recorded.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub creep: Vec<u64>,
    /// Changes exactly when the viewer's known creep does, so a reader can skip an unchanged
    /// [`Self::creep`]; 0 before the viewer first knew of creep, and skipped then.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub creep_revision: u64,
    /// The factions whose creep the viewer knows of, ascending (plan
    /// `2026-12-16-per-faction-creep` D-4): each names the bitset at its place in
    /// [`Self::creep_by_faction`]. Presentation only: the faction is whose look a cell of creep is
    /// drawn with, never a rule (creep stays neutral). Empty exactly when [`Self::creep`] is;
    /// skipped then, so a record without creep keeps its serialized bytes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub creep_faction_ids: Vec<FactionId>,
    /// The viewer's known creep split by faction: one bitset per entry of
    /// [`Self::creep_faction_ids`], in that order, each `creep.len()` words in [`Self::creep`]'s
    /// layout. A known cell is in exactly one bitset, the faction it had when the viewer last saw
    /// it (a cell whose faction changes in fog keeps the old one); their union is
    /// [`Self::creep`]. Skipped when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub creep_by_faction: Vec<u64>,
    /// The viewer's active power fields (plan `2026-12-02-morphs-larva-warpin-power` D-12, WP8),
    /// sorted by source, network and level: the client draws them as rings while the player
    /// places a power user or warps a unit in. Never holds another player's. Skipped when empty,
    /// so a record without power fields keeps its serialized bytes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub power_fields: Vec<PowerFieldView>,
    /// The viewer's living, uncarried larva spawners, by entity ID (plan D-8, D-10, WP8): the
    /// focused spawner's larva and inject line read them. Skipped when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub larva_spawners: Vec<LarvaSpawnerView>,
    /// The viewer's living, uncarried units in a unit morph (a cocoon or an egg), by entity ID
    /// (plan D-5, D-9, WP8; WP3 AB3-1): their card's cancel entry and progress read them. A
    /// structure's morph is a queue job, listed in `queues`. Skipped when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unit_morphs: Vec<UnitMorphView>,
    /// The viewer's living, completed, uncarried gates with a warp ability, by entity ID (plan
    /// D-13, WP8): the card's warp-in entries read whether one is free. Skipped when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warp_gates: Vec<WarpGateView>,
    /// The viewer's living, completed, uncarried units whose archetype declares at least one
    /// autocast, with their switches, by entity ID (plan `2026-12-07-autocast-toggle` D-7): the
    /// card's autocast entries read them. Never holds another player's. Skipped when empty, so a
    /// record without such units keeps its serialized bytes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub autocasts: Vec<AutocastView>,
    /// The spell channels the viewer's living, uncarried units hold now, by entity ID (plan
    /// `2026-12-08-control-spells` D-10): the card offers Cancel while a selected unit channels
    /// a cancelable ability. An interruptible mode channel is listed too, cancelable, with the
    /// unit as its own target (plan `2026-12-12-sc2-mechanic-gaps` D-11, evidence V-8). Never
    /// holds another player's. Skipped when empty, so a record without a channel keeps its
    /// serialized bytes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub channel_states: Vec<ChannelStateView>,
    /// The other players' units and structures the viewer is shown now that channel a spell, restore
    /// a unit or prepare an ability, by entity ID. Whoever sees the unit sees that it casts, as in
    /// `StarCraft II`; what it casts, at whom and for how much longer is its owner's alone to know, so
    /// only the ID is told. Presentation output, not hashed; skipped when empty, so a record without
    /// one keeps its serialized bytes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub casting_others: Vec<EntityId>,
    /// The completions of the viewer's enemies' structures that raised an alert on the presented
    /// tick, in completion order (plan `2026-12-09-nydus-network` D-11, Amendment 1; 5.0.14
    /// `NydusDetect`, `Display Enemy 1`, `Self 0`). The owner and its allies get none, and the
    /// record grants no vision. Skipped when empty, so a record without an alert keeps its
    /// serialized bytes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub structure_alerts: Vec<StructureAlertView>,
    /// The viewer's salvaging structures, by entity ID (plan `2026-12-12-sc2-mechanic-gaps`
    /// D-11): the command panel shows each one's countdown. Never holds another player's.
    /// Skipped when empty, so a record without a salvage keeps its serialized bytes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub salvages: Vec<SalvageView>,
    /// The viewer's finished modules that add production lines, by entity ID, each with the
    /// structure it serves: the panels of both say so. Never holds another player's.
    /// Presentation output, not hashed; skipped when empty, so a record without a module keeps
    /// its serialized bytes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub module_links: Vec<ModuleLinkView>,
    /// The viewer's living, uncarried, standing larva (a larva body that is not morphing), each
    /// with the spawner it belongs to, by entity ID (plan `2026-12-15-swarm-playable` D-10,
    /// B-281): selecting one larva selects its spawner's standing larva, and a train press from
    /// them goes to that spawner. The spawner may since have died (its larva stay). Never holds
    /// another player's. Presentation output, not hashed; skipped when empty, so a record without
    /// larva keeps its serialized bytes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub larva: Vec<LarvaView>,
    /// The viewer's living units forming after a merge, by entity ID (plan
    /// `2026-12-15-hellbat-archon-battlecruiser` §5, D-5): the focus card shows each one's
    /// progress as a morph's. Never holds another player's. Presentation output, not hashed;
    /// skipped when empty, so a record without one keeps its serialized bytes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forming: Vec<FormingView>,
    /// The cast preps the viewer's living, uncarried units hold now, by entity ID (plan
    /// `2026-12-15-hellbat-archon-battlecruiser` §5, D-7): the focus card shows each one's
    /// progress beside a channel's. Never holds another player's. Presentation output, not
    /// hashed; skipped when empty, so a record without one keeps its serialized bytes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ability_preps: Vec<AbilityPrepView>,
    /// The healings the viewer's living, uncarried units perform now, by entity ID (plan
    /// `2026-12-16-heal-and-repair` §5, D-10): the order line names each one's target. Never
    /// holds another player's. Presentation output, not hashed; skipped when empty, so a record
    /// without one keeps its serialized bytes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub healings: Vec<HealingView>,
    /// The timed statuses the viewer's living, uncarried units bear, by entity and status: the
    /// command panel counts one down. The snapshot says of every shown unit which statuses it
    /// bears ([`crate::StatusView`]); how long one lasts is told of the viewer's own units only.
    /// Presentation output, not hashed; skipped when empty, so a record without one keeps its
    /// serialized bytes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub status_times: Vec<StatusTimeView>,
}

/// How long one of the viewer's units still bears a status. Ticks are simulation ticks (25 per
/// second).
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct StatusTimeView {
    /// The bearer.
    pub entity: EntityId,
    /// Which catalog status it bears.
    pub status: StatusId,
    /// Ticks left until it runs out, rounded up; never 0.
    pub remaining_ticks: u32,
}

/// A healing one of the viewer's units performs (plan `2026-12-16-heal-and-repair` §5; 5.0.14
/// `CEffectCreateHealer`, Heal and Repair).
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct HealingView {
    /// The healer.
    pub entity: EntityId,
    /// Index into its archetype's `abilities` of the healer ability.
    pub ability_index: u8,
    /// The unit it restores.
    pub target: EntityId,
}

/// Where an order raises its structure, and what it raises.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildSite {
    /// The structure ordered.
    pub structure: UnitTypeId,
    /// Minimum corner of its footprint, x, in grid cells.
    pub cell_x: u32,
    /// Minimum corner of its footprint, y, in grid cells.
    pub cell_y: u32,
}

impl BuildSite {
    /// The building `order` raises, if it is a building order.
    #[must_use]
    pub const fn of_order(order: &UnitOrder) -> Option<Self> {
        match *order {
            UnitOrder::Build {
                structure_type,
                cell_x,
                cell_y,
            } => Some(Self {
                structure: structure_type,
                cell_x,
                cell_y,
            }),
            _ => None,
        }
    }
}

/// One order of the viewer's unit that is to raise a structure, a building order or a cast whose
/// ability lays one, and whose foundation is not laid yet.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannedSiteView {
    /// The builder or caster holding the order.
    pub entity: EntityId,
    /// What it is to build, and where.
    pub site: BuildSite,
}

/// One of the viewer's units forming after a merge (plan `2026-12-15-hellbat-archon-battlecruiser`
/// D-5; 5.0.14 `CAbilMerge` `Info` `Time`). Ticks are simulation ticks (25 per second), rounded
/// up from the exact counters; the client derives the share done.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct FormingView {
    /// The forming unit.
    pub entity: EntityId,
    /// Whole ticks left until it acts, rounded up.
    pub remaining_ticks: u32,
    /// The merge's whole duration, rounded up.
    pub total_ticks: u32,
}

/// A cast prep one of the viewer's units holds (plan `2026-12-15-hellbat-archon-battlecruiser`
/// D-7; 5.0.14 `PrepTime`). Ticks are simulation ticks (25 per second).
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct AbilityPrepView {
    /// The preparing unit.
    pub entity: EntityId,
    /// Index into its archetype's `abilities` of the ability it prepares.
    pub ability_index: u8,
    /// Ticks left until the ability's effect starts.
    pub remaining_ticks: u32,
    /// The ability's whole prep (`AbilitySpec::prep_ticks`).
    pub total_ticks: u32,
}

/// A merge that completed on the latest tick (plan `2026-12-15-hellbat-archon-battlecruiser`
/// D-5, §10): its two sources left the world without a death and `into` took their place. The
/// client puts `into` where either source stood in the selection and control groups (5.0.14's
/// `BestUnit`). Presentation output, not hashed.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergedView {
    /// The merging player.
    pub owner: PlayerId,
    /// The two units that merged, in the order their pair was formed.
    pub sources: [EntityId; 2],
    /// The merged unit.
    pub into: EntityId,
}

/// One of the viewer's standing larva and the spawner it belongs to (plan
/// `2026-12-15-swarm-playable` D-10; 5.0.14's conjoined larva selection).
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct LarvaView {
    /// The larva.
    pub entity: EntityId,
    /// The spawner it was spawned by (`larva_of`), which may since have died.
    pub larva_of: EntityId,
}

/// One of the viewer's structures that is salvaging (plan `2026-12-12-sc2-mechanic-gaps` D-1,
/// D-11).
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SalvageView {
    /// The structure.
    pub entity: EntityId,
    /// Ticks left until it is removed.
    pub remaining_ticks: u16,
    /// Ticks the whole salvage lasts (its ability's `SalvageSpec::duration_ticks`).
    pub total_ticks: u16,
}

/// Whether a revision is the initial 0, for `skip_serializing_if`.
#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes a reference"
)]
const fn is_zero(value: &u64) -> bool {
    *value == 0
}

impl PlayerView {
    /// Empties the record, keeping the capacity of every buffer.
    pub fn clear(&mut self) {
        self.tick = Tick::default();
        self.viewer = PlayerId::default();
        self.status = PlayerStatusView::default();
        self.map_width = 0;
        self.map_height = 0;
        self.visibility.clear();
        self.queues.clear();
        self.jobs.clear();
        self.carriers.clear();
        self.laden.clear();
        self.completed_types.clear();
        self.options.clear();
        self.overclock_ready.clear();
        self.visible_nodes.clear();
        self.mode_states.clear();
        self.ability_locks.clear();
        self.revealed.clear();
        self.cast_states.clear();
        self.energies.clear();
        self.rallies.clear();
        self.attack_revealed.clear();
        self.attack_snapshots.clear();
        self.hangars.clear();
        self.remembered_structures.clear();
        self.order_paths.clear();
        self.planned_sites.clear();
        self.creep_generation.clear();
        self.creep.clear();
        self.creep_revision = 0;
        self.creep_faction_ids.clear();
        self.creep_by_faction.clear();
        self.power_fields.clear();
        self.larva_spawners.clear();
        self.unit_morphs.clear();
        self.warp_gates.clear();
        self.autocasts.clear();
        self.channel_states.clear();
        self.casting_others.clear();
        self.forming.clear();
        self.ability_preps.clear();
        self.healings.clear();
        self.status_times.clear();
        self.structure_alerts.clear();
        self.salvages.clear();
        self.module_links.clear();
        self.larva.clear();
    }

    /// The spawner the viewer's standing larva `entity` belongs to, if the view lists it (plan
    /// `2026-12-15-swarm-playable` D-10).
    #[must_use]
    pub fn larva_of(&self, entity: EntityId) -> Option<EntityId> {
        self.larva
            .binary_search_by_key(&entity, |view| view.entity)
            .ok()
            .and_then(|index| self.larva.get(index))
            .map(|view| view.larva_of)
    }

    /// The viewer's standing larva conjoined with `entity` (plan `2026-12-15-swarm-playable`
    /// D-10, B-281): every listed larva of the same spawner, `entity` included, in ID order;
    /// empty when `entity` is no listed larva.
    pub fn conjoined_larva(&self, entity: EntityId) -> impl Iterator<Item = EntityId> + '_ {
        let spawner = self.larva_of(entity);
        self.larva
            .iter()
            .filter(move |view| Some(view.larva_of) == spawner)
            .map(|view| view.entity)
    }

    /// The salvage of the viewer's structure `entity`, if the view lists one (plan
    /// `2026-12-12-sc2-mechanic-gaps` D-11).
    #[must_use]
    pub fn salvage(&self, entity: EntityId) -> Option<&SalvageView> {
        self.salvages
            .binary_search_by_key(&entity, |view| view.entity)
            .ok()
            .and_then(|index| self.salvages.get(index))
    }

    /// The link of the viewer's module `entity`, if the view lists it.
    #[must_use]
    pub fn module_link(&self, entity: EntityId) -> Option<&ModuleLinkView> {
        self.module_links
            .binary_search_by_key(&entity, |view| view.module)
            .ok()
            .and_then(|index| self.module_links.get(index))
    }

    /// The link of the module that serves the viewer's `structure`, if one does.
    #[must_use]
    pub fn module_serving(&self, structure: EntityId) -> Option<&ModuleLinkView> {
        self.module_links
            .iter()
            .find(|link| link.serves == Some(structure))
    }

    /// The merge the viewer's unit `entity` is forming from, if the view lists one (plan
    /// `2026-12-15-hellbat-archon-battlecruiser` D-5).
    #[must_use]
    pub fn forming_of(&self, entity: EntityId) -> Option<&FormingView> {
        self.forming
            .binary_search_by_key(&entity, |view| view.entity)
            .ok()
            .and_then(|index| self.forming.get(index))
    }

    /// The cast prep the viewer's unit `entity` holds, if the view lists one (plan
    /// `2026-12-15-hellbat-archon-battlecruiser` D-7).
    #[must_use]
    pub fn ability_prep(&self, entity: EntityId) -> Option<&AbilityPrepView> {
        self.ability_preps
            .binary_search_by_key(&entity, |view| view.entity)
            .ok()
            .and_then(|index| self.ability_preps.get(index))
    }

    /// The healing the viewer's unit `entity` performs, if the view lists one (plan
    /// `2026-12-16-heal-and-repair` §5).
    #[must_use]
    pub fn healing(&self, entity: EntityId) -> Option<&HealingView> {
        self.healings
            .binary_search_by_key(&entity, |view| view.entity)
            .ok()
            .and_then(|index| self.healings.get(index))
    }

    /// The timed statuses the viewer's unit `entity` bears, by status; empty for a unit that
    /// bears none and for one of another player.
    #[must_use]
    pub fn status_times_of(&self, entity: EntityId) -> &[StatusTimeView] {
        let times = &self.status_times;
        let start = times.partition_point(|view| view.entity < entity);
        let end = times.partition_point(|view| view.entity <= entity);
        &times[start..end]
    }

    /// The spell channel the viewer's unit `entity` holds, if the view lists one (plan
    /// `2026-12-08-control-spells` D-10).
    #[must_use]
    pub fn channel_state(&self, entity: EntityId) -> Option<&ChannelStateView> {
        self.channel_states
            .binary_search_by_key(&entity, |view| view.entity)
            .ok()
            .and_then(|index| self.channel_states.get(index))
    }

    /// The viewer's larva spawner `entity`, if the view lists it.
    #[must_use]
    pub fn larva_spawner(&self, entity: EntityId) -> Option<&LarvaSpawnerView> {
        self.larva_spawners
            .binary_search_by_key(&entity, |spawner| spawner.entity)
            .ok()
            .and_then(|index| self.larva_spawners.get(index))
    }

    /// The unit morph of the viewer's unit `entity`, if it is morphing.
    #[must_use]
    pub fn unit_morph(&self, entity: EntityId) -> Option<&UnitMorphView> {
        self.unit_morphs
            .binary_search_by_key(&entity, |morph| morph.entity)
            .ok()
            .and_then(|index| self.unit_morphs.get(index))
    }

    /// The viewer's warp gate `entity`, if the view lists it.
    #[must_use]
    pub fn warp_gate(&self, entity: EntityId) -> Option<&WarpGateView> {
        self.warp_gates
            .binary_search_by_key(&entity, |gate| gate.entity)
            .ok()
            .and_then(|index| self.warp_gates.get(index))
    }

    /// The autocast switches of the viewer's unit `entity`, if the view lists it (plan
    /// `2026-12-07-autocast-toggle` D-7).
    #[must_use]
    pub fn autocast(&self, entity: EntityId) -> Option<AutocastMask> {
        self.autocasts
            .binary_search_by_key(&entity, |view| view.entity)
            .ok()
            .and_then(|index| self.autocasts.get(index))
            .map(|view| view.on)
    }

    /// The jobs of `queue`, front of the queue first.
    ///
    /// Returns an empty slice for a queue that does not belong to this record.
    #[must_use]
    pub fn jobs_of(&self, queue: &StructureQueueView) -> &[QueuedJobView] {
        let first = queue.first_job as usize;
        first
            .checked_add(queue.job_count as usize)
            .and_then(|end| self.jobs.get(first..end))
            .unwrap_or_default()
    }

    /// The queue of `entity`, if the viewer owns it and it holds a job.
    #[must_use]
    pub fn queue_of(&self, entity: EntityId) -> Option<&StructureQueueView> {
        self.queues
            .binary_search_by_key(&entity, |queue| queue.entity)
            .ok()
            .and_then(|index| self.queues.get(index))
    }
}

/// An enemy structure's completion that raised an alert (plan `2026-12-09-nydus-network` D-11):
/// what completed and where, and nothing else.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructureAlertView {
    /// The structure's catalog type.
    pub unit_type: UnitTypeId,
    /// Its centre on the map plane, world units `[x, y]`: presentation output, converted from
    /// fixed point (charter §3.2).
    pub position: [f32; 2],
}

/// An attacker that struck the viewer's units from where the viewer did not see it, shown as it
/// stood at its last such strike: a still image, never a target (`StarCraft` II's `Visibility
/// Snapshot` of a damage or a missile launch; plans `2026-11-24-attacker-snapshot` D-4 and
/// `2026-11-27-launch-and-spell-visibility` D-3). A spell's caster is its attacker.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AttackSnapshotView {
    /// The attacker. It may since have moved or died; the record says only what the viewer saw.
    pub entity: EntityId,
    /// The tick of the strike, launch or spell damage the image is from.
    pub struck: Tick,
    /// The image: the attacker's render record at that strike, still (zero velocity, idle,
    /// unselected, unconcealed, not housed, no hit flashes). Positions are world units, angles
    /// radians, as in every render record.
    pub bubble: BubbleRenderInstance,
}

/// A structure of another player that the viewer was shown and does not see now, as it last saw
/// it: a still image, never a target (`StarCraft` II's `FogVisibility Snapshot`; plan
/// `2026-12-01-minimap` Amendment 1, D-16).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RememberedStructureView {
    /// The structure. It may since have died or changed; the record says only what the viewer saw.
    pub entity: EntityId,
    /// The last tick on which the viewer was shown it.
    pub seen: Tick,
    /// The image: the structure's render record at that tick, still (as
    /// [`AttackSnapshotView::bubble`]), with a foundation's progress and construction health
    /// share as seen, and no queue progress. Positions are world units, angles radians.
    pub bubble: BubbleRenderInstance,
}

/// One structure's production queue, as a range of [`PlayerView::jobs`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StructureQueueView {
    /// The producing structure.
    pub entity: EntityId,
    /// Index of the front job in [`PlayerView::jobs`].
    pub first_job: u32,
    /// Number of jobs in the range; never zero.
    pub job_count: u32,
    /// Whether a finished job is waiting for a free exit.
    pub exit_blocked: bool,
    /// Whether the first job that is not running could start now but for its supply, which does
    /// not fit (plan `2026-11-23-production-queue` D-2).
    #[serde(default)]
    pub supply_blocked: bool,
}

/// One of the viewer's finished modules that add production lines
/// ([`crate::ExtraLinesSpec`]), and the structure it serves.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModuleLinkView {
    /// The module.
    pub module: EntityId,
    /// The structure it serves, finished or a foundation; `None` when it touches none that is
    /// free, so that it does nothing.
    pub serves: Option<EntityId>,
    /// Units that structure trains at the same time beyond the first.
    pub extra_lines: u8,
}

/// Where one of the viewer's production structures sends its units (plan
/// `2026-11-23-production-queue` D-5, D-10).
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RallyView {
    /// The structure.
    pub entity: EntityId,
    /// The rally slot of the route this point belongs to (plan `2026-11-25-rallies` D-7).
    #[serde(default)]
    pub slot: u8,
    /// The waypoint's position in its route, 0 first (plan `2026-11-25-rallies` D-7). Waypoints
    /// that do not resolve are left out, so indices may skip.
    #[serde(default)]
    pub index: u8,
    /// Its rally resolved to a point on the map plane, world units `[x, y]`: presentation
    /// output, converted from fixed point (charter §3.2). A rally to a unit follows it, since
    /// the view resolves it every tick.
    pub point: [f32; 2],
}

/// How an order path's leg is drawn: 5.0.14 colours a waypoint by its ability's `OrderArray`
/// (`core` `AbilData`: `CAbilMove` green :534–539, `CAbilAttack` red :121–126, the `CAbil` default
/// green :25–30).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OrderPathKind {
    /// A move (`CAbilMove`).
    Move,
    /// An attack-move or an attack on a unit (`CAbilAttack`).
    Attack,
    /// Any other order with a place: follow, load, harvest, build (the `CAbil` default).
    Other,
}

/// The place of one of a unit's queued orders (plan `2026-12-02-small-fixes-round` N-4).
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OrderPathView {
    /// The ordered unit, the viewer's own.
    pub entity: EntityId,
    /// The order's position in the unit's queue, 0 for the order it is carrying out. Orders
    /// without a place, orders on a unit the viewer is not shown, and attacks on a target the
    /// unit found by itself are left out, so indices may skip.
    pub index: u8,
    /// How the leg into this place is drawn.
    pub kind: OrderPathKind,
    /// The place on the map plane, world units `[x, y]`: presentation output, converted from
    /// fixed point (charter §3.2). An order on a unit follows it, since the view is written
    /// every tick.
    pub point: [f32; 2],
}

/// One job in a production queue.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueuedJobView {
    /// What the job delivers.
    pub item: QueuedItem,
    /// Production ticks left, at 25 Hz; zero means ready.
    pub remaining_ticks: u32,
    /// Ticks the job took at admission, at 25 Hz.
    pub total_ticks: u32,
    /// Whether the job is being worked on, or done and waiting for an exit. Every running job
    /// comes before every waiting one, and more than one runs only beside a module
    /// ([`ModuleLinkView`]).
    #[serde(default)]
    pub running: bool,
}

/// What a queued job delivers.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum QueuedItem {
    /// A mobile unit of this type.
    Unit(UnitTypeId),
    /// The upgrade with this catalog ID.
    Research(u32),
    /// The structure's morph into this type (plan `2026-12-02-morphs-larva-warpin-power` D-6).
    Morph(UnitTypeId),
}

/// One of the viewer's carriers.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CarrierView {
    /// The carrier.
    pub entity: EntityId,
    /// Passenger slots in use.
    pub slots_used: u32,
    /// Passenger slots in all.
    pub capacity: u32,
    /// Whether the carrier is setting passengers down: an unload here, which outlives a later
    /// order, or an `UnloadAt` at the front of its queue (plan
    /// `2026-12-07-transport-unload-cadence` Amendment 1, D-A2). Presentation only.
    pub unloading: bool,
    /// Whether a Stim given to this garrison carrier reaches a passenger: one aboard has an
    /// overclock its owner has unlocked (plan `2026-12-09-bunker-garrison` D-12). The card shows
    /// the carrier's Stim while it holds. Skipped when false, so the record keeps its bytes.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cargo_stim: bool,
    /// Whether the carrier is an exit of a shared hold (plan `2026-12-09-nydus-network` D-11):
    /// then `slots_used`, `capacity` and `passengers` are the hold's, the same on every exit,
    /// and the card shows the passenger count rather than slots (5.0.14 `ShowCargoSize 0`).
    /// Skipped when false, so the record keeps its bytes.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hold: bool,
    /// Passengers aboard (the hold's, for a hold exit), dead ones awaiting reap included.
    /// Skipped when zero.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub passengers: u32,
}

/// Whether a count is 0, for `skip_serializing_if`.
#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes a reference"
)]
const fn is_zero_u32(value: &u32) -> bool {
    *value == 0
}

/// One of the viewer's units with autocast switches (plan `2026-12-07-autocast-toggle` D-7;
/// 5.0.14 `Flags AutoCast`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutocastView {
    /// The unit.
    pub entity: EntityId,
    /// Its switches: bit `i` is its archetype's `i`-th autocast, on when set.
    pub on: AutocastMask,
    /// The autocasts whose ability still needs research the viewer lacks (5.0.14 hides the
    /// button behind its requirement: Charge's `UseCharge`, `UpgradeToWarpGate`'s
    /// `UseWarpGate`): bit `i` set when the `i`-th does. The switch is not locked; the card
    /// locks its entry by this. Skipped when none is, so the record keeps its bytes.
    #[serde(default, skip_serializing_if = "AutocastMask::is_none")]
    pub locked: AutocastMask,
}

/// One of the viewer's units with a creep generation switch (plan `2026-12-02-creep` WP6;
/// 5.0.14 `GenerateCreep`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreepGenerationView {
    /// The unit.
    pub entity: EntityId,
    /// Whether its switch is on. A unit whose switch is on makes creep only while it stays
    /// still over ground-pathable cells; this is the switch, not whether creep is made now.
    pub on: bool,
    /// Why the switch cannot be turned on now: [`OptionLock::MissingStructure`] naming the
    /// first structure of the archetype's requirement when the viewer has none of them
    /// completed. `None` when it may be turned on. Turning it off is never locked.
    pub lock: Option<OptionLock>,
}

/// One of the viewer's hangar units (plan `2026-12-01-death-spawns-and-hangar-commands` D-10):
/// its members by where they are, its build queue and its switch. Counts are members; ticks are
/// simulation ticks (25 per second).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HangarView {
    /// The hangar unit.
    pub entity: EntityId,
    /// Members docked inside.
    pub docked: u8,
    /// Members launched and alive in the world.
    pub launched: u8,
    /// Member builds queued and paid for, the one building included.
    pub queued: u8,
    /// Members the hangar holds at most, docked, launched and queued together.
    pub max_count: u8,
    /// Builds queued at most, the one building included.
    pub queue_size: u8,
    /// Ticks the build in progress has run; 0 when nothing is queued.
    pub build_progress: u16,
    /// Ticks one build takes.
    pub build_ticks: u16,
    /// Whether the hangar queues builds by itself now.
    pub auto_build: bool,
    /// Whether the player may switch `auto_build`.
    pub auto_build_toggle: bool,
}

impl HangarView {
    /// Members docked, launched and queued together, the count `max_count` bounds.
    #[must_use]
    pub fn total(&self) -> u32 {
        u32::from(self.docked) + u32::from(self.launched) + u32::from(self.queued)
    }

    /// Whether one more build may be queued: room under both `max_count` and `queue_size`.
    #[must_use]
    pub fn has_room(&self) -> bool {
        self.total() < u32::from(self.max_count) && self.queued < self.queue_size
    }
}

/// One of the viewer's active power fields (plan `2026-12-02-morphs-larva-warpin-power` D-12;
/// 5.0.14 `CBehaviorPowerSource`), as the power phase of this tick derived it. Presentation
/// output: the centre and radius are converted from fixed point on their way out (charter
/// §3.2), and nothing here flows back into the simulation.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PowerFieldView {
    /// The structure that provides the field.
    pub source: EntityId,
    /// The network the field powers.
    pub network: PowerNetworkId,
    /// The level it provides: 1 powers, 2 and above is a fast field.
    pub level: u8,
    /// The source's centre, world units `[x, y]`.
    pub centre: [f32; 2],
    /// The field's radius, world units. A point at most this far from the centre is covered
    /// when its cliff level is one the field reaches (the client does not judge cliffs).
    pub radius: f32,
}

/// One of the viewer's larva spawners (plan `2026-12-02-morphs-larva-warpin-power` D-8, D-10;
/// 5.0.14 `SpawnLarva`, `QueenSpawnLarvaTimer`). Ticks are simulation ticks (25 per second).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LarvaSpawnerView {
    /// The spawner.
    pub entity: EntityId,
    /// Larva standing now, saturating at 255.
    pub larva: u8,
    /// The count below which larva spawn by themselves (the spec's natural cap).
    pub natural_cap: u8,
    /// Injects queued, the running one included, saturating at 255.
    pub injects: u8,
    /// Larva the running inject releases when it expires; 0 when no inject is queued.
    pub inject_larva: u8,
    /// Whole ticks until the running inject expires, rounded up; 0 when none is queued.
    pub inject_remaining_ticks: u32,
    /// Larva waiting to be released after an expired inject, saturating at 255.
    pub releasing: u8,
    /// Whole ticks until it spawns the next larva by itself, rounded up; 0 while none is on the
    /// way: `natural_cap` stand, or the spawner is not completed.
    pub spawn_remaining_ticks: u32,
    /// Whole ticks from one such larva to the next at the spawner's present rate, rounded up.
    pub spawn_total_ticks: u32,
}

/// One of the viewer's units in a unit morph (plan `2026-12-02-morphs-larva-warpin-power` D-5,
/// D-9): a cocoon or an egg, with what it becomes. Ticks are simulation ticks (25 per second),
/// rounded up from the exact counters.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnitMorphView {
    /// The morphing unit.
    pub entity: EntityId,
    /// The archetype it becomes.
    pub target: UnitTypeId,
    /// Whole ticks left, rounded up.
    pub remaining_ticks: u32,
    /// The morph's whole duration, rounded up.
    pub total_ticks: u32,
    /// The units it becomes: 1, or the hatch count of an egg that makes several (plan
    /// `2026-12-05-half-unit-supply` D-4).
    pub count: u8,
    /// Whether it hatches new units at the end (an egg: a morph with a hatch range, plan D-9)
    /// rather than becoming the target itself (a cocoon).
    pub hatches: bool,
}

/// One of the viewer's gates with a warp ability (plan `2026-12-02-morphs-larva-warpin-power`
/// D-13; 5.0.14 `WarpGateTrain` `Charge`). Ticks are simulation ticks (25 per second).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WarpGateView {
    /// The gate.
    pub entity: EntityId,
    /// Whole ticks until its charge is ready, rounded up; 0 when it may warp now.
    pub charge_ticks: u32,
    /// Whether it is a power user standing unpowered, which refuses every warp-in.
    pub unpowered: bool,
}

impl WarpGateView {
    /// Whether the gate's charge is ready and it is powered. A gate running a morph job is
    /// refused too; that is read from its queue.
    #[must_use]
    pub const fn is_ready(&self) -> bool {
        self.charge_ticks == 0 && !self.unpowered
    }
}

/// The stance of one of the viewer's units whose archetype declares modes.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModeStateView {
    /// The unit.
    pub entity: EntityId,
    /// Index into the archetype's `modes` of the mode the unit is in or, while it channels a
    /// switch, the mode it will be in when the channel ends (`Entity::settled_mode`); `None`
    /// for the default stance.
    pub settled_mode: Option<u8>,
    /// Whether it is channelling a switch now.
    pub channeling: bool,
}

/// One of the viewer's types whose ability at `ability_index` still needs research.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct AbilityLockView {
    /// The type.
    pub unit_type: UnitTypeId,
    /// Index into the type's `abilities`.
    pub ability_index: u8,
}

/// Whether one of the viewer's units could pay for and repeat one of the casts its command card
/// offers (a targeted effect tree or placed structure, an effect tree on the caster, a
/// teleport).
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CastStateView {
    /// The unit.
    pub entity: EntityId,
    /// Index into its archetype's `abilities`.
    pub ability_index: u8,
    /// Ticks, at 25 Hz, until the ability is off cooldown; zero when it is ready.
    pub cooldown_ticks: u16,
    /// Whether the unit has less energy than the ability costs.
    pub short_of_energy: bool,
    /// Whether the ability is not the unit's to use now whatever it waits for: its charges are
    /// spent, the unit is neither in nor switching to the ability's mode (plan
    /// `2026-12-02-creep` D-10: a spent Creep Tumor), or the stance it is in or switching to does
    /// not keep the ability (plan `2026-12-13-sc2-ability-mode-and-slop-gaps` D-11: a burrowed
    /// stance's `StanceAbilities::Only` list). Omitted when false, so a view without
    /// such an ability keeps its bytes.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub unavailable: bool,
}

/// The energy of one of the viewer's units, in whole points: fractions are dropped, so a unit
/// with less than a cost never reads as holding it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct EnergyView {
    /// The unit.
    pub entity: EntityId,
    /// Energy it holds now.
    pub energy: u32,
    /// Energy it holds at most.
    pub max_energy: u32,
}

/// A spell channel one of the viewer's units holds (plan `2026-12-08-control-spells` D-10).
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ChannelStateView {
    /// The channelling unit.
    pub entity: EntityId,
    /// Index into its archetype's `abilities` of the ability it channels.
    pub ability_index: u8,
    /// The unit the channel holds.
    pub target: EntityId,
    /// Whether `UnitOrder::CancelChannel` ends it (the ability's `ChannelSpec::cancelable`).
    pub cancelable: bool,
}

/// One resource node in sight of the viewer.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VisibleNodeView {
    /// The node.
    pub id: ResourceNodeId,
    /// Units left to gather.
    pub remaining: u32,
}

/// Something a player could order made.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum CommandSubject {
    /// Train this mobile unit at a structure.
    Train(UnitTypeId),
    /// Raise this structure with a builder.
    Raise(UnitTypeId),
    /// Research the upgrade with this catalog ID.
    Research(u32),
    /// Morph a completed unit or structure into this type (plan
    /// `2026-12-02-morphs-larva-warpin-power` WP3): priced at the morph's increment, the target's
    /// totals less the source's, and locked by the morph's own required structures. Declared
    /// after every train, raise and research.
    Morph(UnitTypeId),
    /// Warp this unit in at a gate with a warp ability (plan
    /// `2026-12-02-morphs-larva-warpin-power` D-13, WP8): priced at the unit's cost and locked by
    /// its required structures. Declared last, so every other subject sorts before it.
    Warp(UnitTypeId),
}

/// Why a [`CommandSubject`] cannot be ordered at all right now.
///
/// Shortage of money or supply is not a lock: income can change between frames, and the
/// simulation's typed rejection explains it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OptionLock {
    /// The viewer has no completed structure of this type.
    MissingStructure(UnitTypeId),
    /// The preceding tier of this upgrade has not finished.
    TierLocked,
    /// The viewer already owns this upgrade.
    Researched,
    /// This upgrade is already in one of the viewer's queues.
    Researching,
}

/// One entry of what the viewer's entities can do, with its price.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandOptionView {
    /// What would be made.
    pub subject: CommandSubject,
    /// Why it cannot be ordered, or `None` if only money or supply could refuse it.
    pub lock: Option<OptionLock>,
    /// Mineral cost.
    pub minerals: u32,
    /// Gas cost.
    pub gas: u32,
    /// Supply the job reserves, exact in half units; zero for structures and research, and a
    /// morph's supply increment for a morph.
    pub supply: Supply,
    /// The units one order makes: 1, or the hatch count of a morph that makes several (plan
    /// `2026-12-05-half-unit-supply` D-4).
    pub count: u8,
}

/// Why a site cannot be ordered, by what the viewer knows. Carries no entity identity.
///
/// The terrain variants flatten the map crate's placement reasons, because `sim_types` cannot
/// name `sim_map`.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SiteRefusal {
    /// The viewer slot or the structure type is not valid. A caller's mistake, not a property of
    /// the site.
    InvalidRequest,
    /// The footprint leaves the map.
    OutOfBounds,
    /// A cell of the footprint is not buildable ground, or not walkable ground.
    UnbuildableTerrain,
    /// The footprint spans more than one cliff level.
    CliffLevelMismatch,
    /// The footprint overlaps a ramp.
    OverlapsRamp,
    /// The viewer owns, or remembers, a structure on the footprint.
    KnownStructure,
    /// The footprint would bury a resource node.
    CoversResource,
    /// An extractor must stand on a gas node and on no mineral node.
    ExtractorNeedsGas,
    /// A cell of the footprint lies within reach of a resource node, which the structure refuses
    /// (5.0.14 `NearResources`; plan `2026-11-19-footprint-flags` D-4).
    NearResources,
    /// A cell of the footprint is not in the viewer's sight now, which the structure refuses
    /// (5.0.14 `Fogged`).
    NotVisible,
    /// A cell of the footprint has creep, which the structure refuses (5.0.14 `Creep` in the
    /// default footprint's `Check` layer; plan `2026-12-02-creep` D-6).
    OnCreep,
    /// A cell of the footprint has no creep, which the structure requires (5.0.14 `Creep` in the
    /// Zerg `3x3Creep`, `2x2Creep` and `2x2Creep2` footprints' `Check` layer; plan
    /// `2026-12-02-creep` D-6).
    NeedsCreep,
    /// The structure needs power and none of the viewer's power fields reaches the footprint's
    /// centre at its place level (5.0.14 `PlacementMinPowerLevel`; plan
    /// `2026-12-02-morphs-larva-warpin-power` D-12).
    Unpowered,
    /// The structure is a module that adds production lines ([`crate::ExtraLinesSpec`]), and the
    /// footprint touches no structure of the viewer that it could serve and that has no module.
    NothingToServe,
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[expect(
        clippy::too_many_lines,
        reason = "one literal of every list of the record; test code is exempt (charter §2.4)"
    )]
    fn populated() -> PlayerView {
        PlayerView {
            tick: Tick(90),
            viewer: PlayerId(1),
            status: PlayerStatusView {
                minerals: 150,
                gas: 25,
                supply_used: Supply::whole(7),
                supply_max: Supply::whole(15),
                defeated: false,
                revealed: true,
                reveal_ticks_left: Some(7),
            },
            map_width: 2,
            map_height: 1,
            visibility: vec![VisibilityState::Visible, VisibilityState::Unexplored],
            queues: vec![
                StructureQueueView {
                    entity: EntityId(3),
                    first_job: 0,
                    job_count: 1,
                    exit_blocked: true,
                    supply_blocked: false,
                },
                StructureQueueView {
                    entity: EntityId(5),
                    first_job: 1,
                    job_count: 2,
                    exit_blocked: false,
                    supply_blocked: true,
                },
            ],
            jobs: vec![
                QueuedJobView {
                    item: QueuedItem::Unit(UnitTypeId(4)),
                    remaining_ticks: 0,
                    total_ticks: 100,
                    running: true,
                },
                QueuedJobView {
                    item: QueuedItem::Research(2),
                    remaining_ticks: 80,
                    total_ticks: 200,
                    running: true,
                },
                QueuedJobView {
                    item: QueuedItem::Unit(UnitTypeId(4)),
                    remaining_ticks: 100,
                    total_ticks: 100,
                    running: false,
                },
            ],
            carriers: vec![CarrierView {
                entity: EntityId(9),
                slots_used: 2,
                capacity: 8,
                unloading: false,
                cargo_stim: false,
                hold: false,
                passengers: 1,
            }],
            laden: vec![EntityId(11)],
            completed_types: vec![UnitTypeId(4), UnitTypeId(6)],
            options: vec![
                CommandOptionView {
                    subject: CommandSubject::Train(UnitTypeId(4)),
                    lock: None,
                    minerals: 50,
                    gas: 0,
                    supply: Supply::whole(1),
                    count: 1,
                },
                CommandOptionView {
                    subject: CommandSubject::Raise(UnitTypeId(6)),
                    lock: Some(OptionLock::MissingStructure(UnitTypeId(2))),
                    minerals: 150,
                    gas: 0,
                    supply: Supply::ZERO,
                    count: 1,
                },
                CommandOptionView {
                    subject: CommandSubject::Research(2),
                    lock: Some(OptionLock::TierLocked),
                    minerals: 100,
                    gas: 100,
                    supply: Supply::ZERO,
                    count: 1,
                },
            ],
            overclock_ready: vec![UnitTypeId(4)],
            visible_nodes: vec![VisibleNodeView {
                id: ResourceNodeId(1),
                remaining: 900,
            }],
            mode_states: vec![ModeStateView {
                entity: EntityId(12),
                settled_mode: Some(0),
                channeling: true,
            }],
            ability_locks: vec![AbilityLockView {
                unit_type: UnitTypeId(4),
                ability_index: 1,
            }],
            revealed: vec![EntityId(14), EntityId(20)],
            cast_states: vec![CastStateView {
                entity: EntityId(12),
                ability_index: 2,
                cooldown_ticks: 40,
                short_of_energy: true,
                unavailable: false,
            }],
            energies: vec![EnergyView {
                entity: EntityId(3),
                energy: 40,
                max_energy: 200,
            }],
            rallies: vec![RallyView {
                entity: EntityId(3),
                slot: 1,
                index: 2,
                point: [12.5, 7.25],
            }],
            attack_revealed: vec![EntityId(21)],
            attack_snapshots: vec![AttackSnapshotView {
                entity: EntityId(30),
                struck: Tick(88),
                bubble: still_image(EntityId(30)),
            }],
            hangars: vec![HangarView {
                entity: EntityId(31),
                docked: 6,
                launched: 1,
                queued: 1,
                max_count: 8,
                queue_size: 5,
                build_progress: 40,
                build_ticks: 214,
                auto_build: true,
                auto_build_toggle: true,
            }],
            remembered_structures: vec![RememberedStructureView {
                entity: EntityId(40),
                seen: Tick(70),
                bubble: still_image(EntityId(40)),
            }],
            planned_sites: vec![PlannedSiteView {
                entity: EntityId(7),
                site: BuildSite {
                    structure: UnitTypeId(2),
                    cell_x: 10,
                    cell_y: 4,
                },
            }],
            order_paths: vec![
                OrderPathView {
                    entity: EntityId(7),
                    index: 0,
                    kind: OrderPathKind::Move,
                    point: [10.5, 4.0],
                },
                OrderPathView {
                    entity: EntityId(7),
                    index: 2,
                    kind: OrderPathKind::Attack,
                    point: [12.0, 6.5],
                },
            ],
            creep_generation: vec![CreepGenerationView {
                entity: EntityId(46),
                on: true,
                lock: Some(OptionLock::MissingStructure(UnitTypeId(41))),
            }],
            creep: vec![0b10],
            creep_revision: 3,
            creep_faction_ids: vec![FactionId(2)],
            creep_by_faction: vec![0b10],
            power_fields: vec![PowerFieldView {
                source: EntityId(50),
                network: PowerNetworkId(0),
                level: 2,
                centre: [12.5, 8.0],
                radius: 6.5,
            }],
            larva_spawners: vec![LarvaSpawnerView {
                entity: EntityId(51),
                larva: 2,
                natural_cap: 3,
                injects: 1,
                inject_larva: 3,
                inject_remaining_ticks: 400,
                releasing: 0,
                spawn_remaining_ticks: 90,
                spawn_total_ticks: 268,
            }],
            unit_morphs: vec![UnitMorphView {
                entity: EntityId(52),
                target: UnitTypeId(9),
                remaining_ticks: 100,
                total_ticks: 400,
                count: 2,
                hatches: true,
            }],
            warp_gates: vec![WarpGateView {
                entity: EntityId(53),
                charge_ticks: 0,
                unpowered: false,
            }],
            autocasts: vec![AutocastView {
                entity: EntityId(54),
                on: AutocastMask::from_bits(0b1),
                locked: AutocastMask::from_bits(0b10),
            }],
            channel_states: vec![ChannelStateView {
                entity: EntityId(55),
                ability_index: 1,
                target: EntityId(56),
                cancelable: true,
            }],
            casting_others: vec![EntityId(57)],
            structure_alerts: vec![StructureAlertView {
                unit_type: UnitTypeId(166),
                position: [41.5, 41.5],
            }],
            module_links: vec![ModuleLinkView {
                module: EntityId(14),
                serves: Some(EntityId(5)),
                extra_lines: 1,
            }],
            salvages: vec![SalvageView {
                entity: EntityId(12),
                remaining_ticks: 40,
                total_ticks: 89,
            }],
            larva: vec![LarvaView {
                entity: EntityId(40),
                larva_of: EntityId(3),
            }],
            forming: vec![FormingView {
                entity: EntityId(41),
                remaining_ticks: 100,
                total_ticks: 215,
            }],
            ability_preps: vec![AbilityPrepView {
                entity: EntityId(42),
                ability_index: 1,
                remaining_ticks: 27,
                total_ticks: 54,
            }],
            healings: vec![HealingView {
                entity: EntityId(43),
                ability_index: 0,
                target: EntityId(44),
            }],
            status_times: [(12, 3, 7), (45, 1, 500), (45, 4, 20), (46, 1, 9)]
                .map(|(entity, status, remaining_ticks)| StatusTimeView {
                    entity: EntityId(entity),
                    status: StatusId(status),
                    remaining_ticks,
                })
                .to_vec(),
        }
    }

    #[test]
    fn the_times_of_a_unit_are_its_own_and_all_of_them() {
        let view = populated();
        let ticks = |entity| {
            let times = view.status_times_of(EntityId(entity)).iter();
            times.map(|time| time.remaining_ticks).collect::<Vec<_>>()
        };
        assert_eq!(ticks(45), [500, 20]);
        assert_eq!(ticks(46), [9]);
        assert_eq!(ticks(13), [0; 0]);
    }

    /// Plan `2026-12-15-hellbat-archon-battlecruiser` §5: the lookups find a forming unit and a
    /// prep by entity, and nothing for another entity.
    #[test]
    fn forming_and_prep_lookups() {
        let view = populated();
        assert_eq!(
            view.forming_of(EntityId(41))
                .map(|forming| forming.total_ticks),
            Some(215)
        );
        assert_eq!(
            view.ability_prep(EntityId(42))
                .map(|prep| prep.remaining_ticks),
            Some(27)
        );
        assert!(view.forming_of(EntityId(42)).is_none());
        assert!(view.ability_prep(EntityId(41)).is_none());
        // Plan `2026-12-16-heal-and-repair` §5: a healing by its healer, nothing by its target.
        assert_eq!(
            view.healing(EntityId(43)).map(|healing| healing.target),
            Some(EntityId(44))
        );
        assert!(view.healing(EntityId(44)).is_none());
    }

    /// A still render record of entity `id`, as an attack snapshot publishes it.
    fn still_image(id: EntityId) -> BubbleRenderInstance {
        use crate::enums::{AnimState, ShapeKind, SilhouetteClass, WeaponVisualKind};
        use crate::presentation::{Concealment, StanceView, StatusFlags};
        BubbleRenderInstance {
            entity_id: id,
            shape: ShapeKind::UnitSphere,
            silhouette: SilhouetteClass::LightProngs,
            unit_type: UnitTypeId(5),
            owner: PlayerId(2),
            world_pos: [3.5, 4.25, 1.0],
            ground_z: 1.0,
            radius: 0.5,
            velocity: [0.0, 0.0],
            heading_angle_rad: 0.5,
            aim_angle_rad: 0.25,
            is_attacking: false,
            weapon_visual: WeaponVisualKind::Hitscan,
            attack_target_pos: None,
            anim_state: AnimState::Idle,
            attack_swing: None,
            hp_ratio: 0.75,
            shield_ratio: 0.0,
            shield_hit_flash: 0.0,
            hull_hit_angle_rad: 0.0,
            hull_hit_flash: 0.0,
            build_or_queue_progress: None,
            selected: false,
            concealment: Concealment::None,
            speed_boosted: false,
            stance: StanceView::default(),
            status: StatusFlags::default(),
            construction_hp_ratio: None,
            raises_itself: false,
            barrier_ratio: 0.0,
            housed: false,
            mode_zone: None,
            cliff_jump: None,
            carried: None,
        }
    }

    /// Plan `2026-11-24-attacker-snapshot` D-4: a view without snapshots serializes without the
    /// field, so its bytes are those of a view written before the field existed, and such a
    /// view reads the list as empty.
    #[test]
    fn a_view_without_attack_snapshots_keeps_its_bytes() {
        let mut view = populated();
        let with = ron::to_string(&view).expect("the view has no unserializable field");
        assert!(
            with.contains("attack_snapshots"),
            "a non-empty list is written"
        );
        view.attack_snapshots.clear();
        let text = ron::to_string(&view).expect("the view has no unserializable field");
        assert!(
            !text.contains("attack_snapshots"),
            "an empty list is skipped: {text}"
        );
        let back: PlayerView = ron::from_str(&text).expect("a missing list reads as empty");
        assert_eq!(back, view);
    }

    /// Plan `2026-12-15-swarm-playable` D-10: a view without standing larva serializes without
    /// the field, so its bytes are those of a view written before it, and reads the list as
    /// empty; a larva's spawner and its conjoined larva are read from the list.
    #[test]
    fn a_view_without_larva_keeps_its_bytes() {
        let mut view = populated();
        assert_eq!(view.larva_of(EntityId(40)), Some(EntityId(3)));
        assert_eq!(
            view.conjoined_larva(EntityId(40)).collect::<Vec<_>>(),
            [EntityId(40)]
        );
        assert_eq!(view.larva_of(EntityId(3)), None, "a spawner is no larva");
        let with = ron::to_string(&view).expect("the view has no unserializable field");
        assert!(with.contains("larva:["), "a non-empty list is written");
        view.larva.clear();
        let text = ron::to_string(&view).expect("the view has no unserializable field");
        assert!(
            !text.contains("larva:["),
            "an empty list is skipped: {text}"
        );
        let back: PlayerView = ron::from_str(&text).expect("a missing list reads as empty");
        assert_eq!(back, view);
    }

    /// Plan `2026-12-01-death-spawns-and-hangar-commands` D-10: a view without hangar units
    /// serializes without the field, so its bytes are those of a view written before it, and
    /// such a view reads the list as empty; a non-empty list round-trips.
    #[test]
    fn a_view_without_hangars_keeps_its_bytes() {
        let mut view = populated();
        let with = ron::to_string(&view).expect("the view has no unserializable field");
        assert!(with.contains("hangars"), "a non-empty list is written");
        let back: PlayerView = ron::from_str(&with).expect("its own output parses");
        assert_eq!(back, view);
        view.hangars.clear();
        let text = ron::to_string(&view).expect("the view has no unserializable field");
        assert!(
            !text.contains("hangars"),
            "an empty list is skipped: {text}"
        );
        let back: PlayerView = ron::from_str(&text).expect("a missing list reads as empty");
        assert_eq!(back, view);
    }

    /// Plan `2026-12-01-minimap` D-16: a view without remembered structures serializes without
    /// the field, so its bytes are those of a view written before the field existed.
    #[test]
    fn a_view_without_remembered_structures_keeps_its_bytes() {
        let mut view = populated();
        let with = ron::to_string(&view).expect("the view has no unserializable field");
        assert!(
            with.contains("remembered_structures"),
            "a non-empty list is written"
        );
        view.remembered_structures.clear();
        let text = ron::to_string(&view).expect("the view has no unserializable field");
        assert!(
            !text.contains("remembered_structures"),
            "an empty list is skipped: {text}"
        );
        let back: PlayerView = ron::from_str(&text).expect("a missing list reads as empty");
        assert_eq!(back, view);
    }

    /// Plan `2026-12-02-morphs-larva-warpin-power` WP8: a view without power fields, larva
    /// spawners, unit morphs or warp gates serializes without those fields, so its bytes are
    /// those of a view written before them; non-empty lists round-trip.
    #[test]
    fn a_view_without_power_larva_morphs_or_gates_keeps_its_bytes() {
        let mut view = populated();
        let with = ron::to_string(&view).expect("the view has no unserializable field");
        for field in [
            "power_fields",
            "larva_spawners",
            "unit_morphs",
            "warp_gates",
        ] {
            assert!(with.contains(field), "a non-empty {field} is written");
        }
        let back: PlayerView = ron::from_str(&with).expect("its own output parses");
        assert_eq!(back, view);
        view.power_fields.clear();
        view.larva_spawners.clear();
        view.unit_morphs.clear();
        view.warp_gates.clear();
        let text = ron::to_string(&view).expect("the view has no unserializable field");
        for field in [
            "power_fields",
            "larva_spawners",
            "unit_morphs",
            "warp_gates",
        ] {
            assert!(!text.contains(field), "an empty {field} is skipped: {text}");
        }
        let back: PlayerView = ron::from_str(&text).expect("a missing list reads as empty");
        assert_eq!(back, view);
    }

    /// Plan `2026-12-07-autocast-toggle` P-15: a view without autocast units serializes without
    /// the field, so its bytes are those of a view written before it; a non-empty list
    /// round-trips, and the lookup finds a listed unit's switches.
    #[test]
    fn a_view_without_autocasts_keeps_its_bytes() {
        let mut view = populated();
        assert_eq!(
            view.autocast(EntityId(54)),
            Some(AutocastMask::from_bits(1))
        );
        assert_eq!(view.autocast(EntityId(55)), None);
        let with = ron::to_string(&view).expect("the view has no unserializable field");
        assert!(with.contains("autocasts"), "a non-empty list is written");
        let back: PlayerView = ron::from_str(&with).expect("its own output parses");
        assert_eq!(back, view);
        view.autocasts.clear();
        let text = ron::to_string(&view).expect("the view has no unserializable field");
        assert!(
            !text.contains("autocasts"),
            "an empty list is skipped: {text}"
        );
        let back: PlayerView = ron::from_str(&text).expect("a missing list reads as empty");
        assert_eq!(back, view);
    }

    /// Plan `2026-12-08-control-spells` D-10: a view without channels serializes without the
    /// field, so its bytes are those of a view written before it; a non-empty list round-trips,
    /// and the lookup finds a listed unit's channel.
    #[test]
    fn a_view_without_channels_keeps_its_bytes() {
        let mut view = populated();
        assert_eq!(
            view.channel_state(EntityId(55)).map(|c| c.target),
            Some(EntityId(56))
        );
        assert_eq!(view.channel_state(EntityId(54)), None);
        let with = ron::to_string(&view).expect("the view has no unserializable field");
        assert!(
            with.contains("channel_states"),
            "a non-empty list is written"
        );
        assert!(with.contains("casting_others"), "{with}");
        let back: PlayerView = ron::from_str(&with).expect("its own output parses");
        assert_eq!(back, view);
        view.channel_states.clear();
        view.casting_others.clear();
        let text = ron::to_string(&view).expect("the view has no unserializable field");
        assert!(
            !text.contains("channel_states") && !text.contains("casting_others"),
            "an empty list is skipped: {text}"
        );
        let back: PlayerView = ron::from_str(&text).expect("a missing list reads as empty");
        assert_eq!(back, view);
    }

    /// A view without a module keeps its bytes, and both ends of a link find it.
    #[test]
    fn a_view_without_modules_keeps_its_bytes() {
        let mut view = populated();
        let link = view.module_link(EntityId(14)).copied();
        assert_eq!(link.and_then(|link| link.serves), Some(EntityId(5)));
        assert_eq!(view.module_serving(EntityId(5)).copied(), link);
        assert_eq!(view.module_serving(EntityId(3)), None);
        view.module_links.clear();
        let text = ron::to_string(&view).expect("the view has no unserializable field");
        assert!(!text.contains("module_links"), "an empty list is skipped");
        let back: PlayerView = ron::from_str(&text).expect("a missing list reads as empty");
        assert_eq!(back, view);
    }

    /// Plan `2026-12-12-sc2-mechanic-gaps` D-11: a view without a salvage keeps its bytes, a
    /// non-empty list round-trips, and the lookup finds a listed structure's countdown.
    #[test]
    fn a_view_without_salvages_keeps_its_bytes() {
        let mut view = populated();
        assert_eq!(
            view.salvage(EntityId(12)).map(|s| s.remaining_ticks),
            Some(40)
        );
        assert_eq!(view.salvage(EntityId(13)), None);
        let with = ron::to_string(&view).expect("the view has no unserializable field");
        assert!(with.contains("salvages"), "a non-empty list is written");
        let back: PlayerView = ron::from_str(&with).expect("its own output parses");
        assert_eq!(back, view);
        view.salvages.clear();
        let text = ron::to_string(&view).expect("the view has no unserializable field");
        assert!(
            !text.contains("salvages"),
            "an empty list is skipped: {text}"
        );
        let back: PlayerView = ron::from_str(&text).expect("a missing list reads as empty");
        assert_eq!(back, view);
    }

    /// Plan `2026-12-09-nydus-network` D-11: a view without a structure alert keeps the bytes a
    /// record had before the list existed, and one with an alert round-trips.
    #[test]
    fn a_view_without_structure_alerts_keeps_its_bytes() {
        let mut view = populated();
        let with = ron::to_string(&view).expect("the view has no unserializable field");
        assert!(
            with.contains("structure_alerts"),
            "a non-empty list is written"
        );
        let back: PlayerView = ron::from_str(&with).expect("its own output parses");
        assert_eq!(back, view);
        view.structure_alerts.clear();
        let text = ron::to_string(&view).expect("the view has no unserializable field");
        assert!(
            !text.contains("structure_alerts"),
            "an empty list is skipped: {text}"
        );
        let back: PlayerView = ron::from_str(&text).expect("a missing list reads as empty");
        assert_eq!(back, view);
    }

    /// Plan WP8: a gate may warp when its charge is ready and it is powered.
    #[test]
    fn a_warp_gate_is_ready_only_charged_and_powered() {
        let gate = |charge_ticks, unpowered| WarpGateView {
            entity: EntityId(1),
            charge_ticks,
            unpowered,
        };
        assert!(gate(0, false).is_ready());
        assert!(!gate(1, false).is_ready());
        assert!(!gate(0, true).is_ready());
    }

    /// Plan `2026-12-02-creep` WP6: a view without creep generation units serializes without
    /// the field, so its bytes are those of a view written before it; a non-empty list
    /// round-trips.
    #[test]
    fn a_view_without_creep_generation_keeps_its_bytes() {
        let mut view = populated();
        let with = ron::to_string(&view).expect("the view has no unserializable field");
        assert!(
            with.contains("creep_generation"),
            "a non-empty list is written"
        );
        let back: PlayerView = ron::from_str(&with).expect("its own output parses");
        assert_eq!(back, view);
        view.creep_generation.clear();
        let text = ron::to_string(&view).expect("the view has no unserializable field");
        assert!(
            !text.contains("creep_generation"),
            "an empty list is skipped: {text}"
        );
        let back: PlayerView = ron::from_str(&text).expect("a missing list reads as empty");
        assert_eq!(back, view);
    }

    /// Plan `2026-12-02-creep` WP7 (CR-11): a view without known creep serializes without
    /// either creep field, so its bytes are those of a view written before them, and reads back
    /// empty; a non-empty one round-trips.
    #[test]
    fn a_view_without_creep_keeps_its_bytes() {
        let mut view = populated();
        let with = ron::to_string(&view).expect("the view has no unserializable field");
        assert!(with.contains("creep:") && with.contains("creep_revision"));
        let back: PlayerView = ron::from_str(&with).expect("its own output parses");
        assert_eq!(back, view);
        assert!(with.contains("creep_faction_ids") && with.contains("creep_by_faction"));
        view.creep.clear();
        view.creep_revision = 0;
        view.creep_faction_ids.clear();
        view.creep_by_faction.clear();
        let text = ron::to_string(&view).expect("the view has no unserializable field");
        assert!(
            !text.contains("creep_faction_ids") && !text.contains("creep_by_faction"),
            "the per-faction fields are skipped when empty (plan 2026-12-16-per-faction-creep D-4)"
        );
        assert!(
            !text.contains("creep:") && !text.contains("creep_revision"),
            "{text}"
        );
        let back: PlayerView = ron::from_str(&text).expect("missing fields read as empty");
        assert_eq!(back, view);
    }

    /// Plan `2026-12-01-death-spawns-and-hangar-commands` D-9: a hangar has room while its
    /// total is under `max_count` and its queue under `queue_size`.
    #[test]
    fn a_hangar_has_room_under_both_bounds() {
        let base = populated().hangars[0];
        assert_eq!(base.total(), 8);
        assert!(!base.has_room(), "8 of 8");
        let room = HangarView { docked: 5, ..base };
        assert!(room.has_room());
        let queue_full = HangarView {
            docked: 0,
            launched: 0,
            queued: 5,
            ..base
        };
        assert!(!queue_full.has_room(), "5 of 5 queued");
    }

    #[test]
    fn a_view_written_before_revealed_existed_still_reads() {
        let mut view = populated();
        view.revealed.clear();
        view.cast_states.clear();
        let text = ron::to_string(&view).expect("the view has no unserializable field");
        let legacy = text.replace(",revealed:[],cast_states:[]", "");
        assert_ne!(legacy, text, "the field was removed from the text");
        let back: PlayerView = ron::from_str(&legacy).expect("a missing list reads as empty");
        assert_eq!(back, view);
    }

    /// Plan `2026-11-23-vision-and-detection` D-6: a view written before the attack-revealed
    /// list existed reads it as empty.
    #[test]
    fn a_view_written_before_attack_revealed_existed_still_reads() {
        let mut view = populated();
        view.attack_revealed.clear();
        let text = ron::to_string(&view).expect("the view has no unserializable field");
        let legacy = text.replace(",attack_revealed:[]", "");
        assert_ne!(legacy, text, "the field was removed from the text");
        let back: PlayerView = ron::from_str(&legacy).expect("a missing list reads as empty");
        assert_eq!(back, view);
    }

    /// Plan `2026-12-02-small-fixes-round` N-4: a view without order paths serializes without the
    /// field, and a view written before the field existed reads the list as empty.
    #[test]
    fn a_view_without_order_paths_keeps_its_bytes() {
        let mut view = populated();
        let with = ron::to_string(&view).expect("the view has no unserializable field");
        assert!(with.contains("order_paths"), "a non-empty list is written");
        view.order_paths.clear();
        let without = ron::to_string(&view).expect("the view has no unserializable field");
        assert!(!without.contains("order_paths"), "an empty list is skipped");
        let back: PlayerView = ron::from_str(&without).expect("a missing list reads as empty");
        assert_eq!(back, view);
    }

    #[test]
    fn a_view_survives_a_ron_round_trip() {
        let view = populated();
        let text = ron::to_string(&view).expect("the view has no unserializable field");
        let back: PlayerView = ron::from_str(&text).expect("text was just written by ron");
        assert_eq!(back, view);
    }

    #[test]
    fn jobs_are_addressed_by_range() {
        let view = populated();
        let first = view.queue_of(EntityId(3)).expect("queue listed above");
        let second = view.queue_of(EntityId(5)).expect("queue listed above");
        assert_eq!(view.jobs_of(first), &view.jobs[..1]);
        assert_eq!(view.jobs_of(second), &view.jobs[1..]);
        assert!(view.queue_of(EntityId(4)).is_none());
    }

    #[test]
    fn a_range_outside_the_record_is_empty() {
        let view = populated();
        let foreign = StructureQueueView {
            entity: EntityId(5),
            first_job: u32::MAX,
            job_count: u32::MAX,
            exit_blocked: false,
            supply_blocked: false,
        };
        assert_eq!(view.jobs_of(&foreign).len(), 0);
    }

    #[test]
    fn clearing_keeps_capacity_and_leaves_a_default_record() {
        let mut view = populated();
        let capacity = view.jobs.capacity();
        view.clear();
        assert_eq!(view, PlayerView::default());
        assert_eq!(view.jobs.capacity(), capacity);
    }

    #[test]
    fn subjects_sort_by_kind_then_identity() {
        let mut subjects = [
            CommandSubject::Research(1),
            CommandSubject::Raise(UnitTypeId(2)),
            CommandSubject::Train(UnitTypeId(9)),
            CommandSubject::Train(UnitTypeId(3)),
        ];
        subjects.sort_unstable();
        assert_eq!(
            subjects,
            [
                CommandSubject::Train(UnitTypeId(3)),
                CommandSubject::Train(UnitTypeId(9)),
                CommandSubject::Raise(UnitTypeId(2)),
                CommandSubject::Research(1),
            ]
        );
    }
}
