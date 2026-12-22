//! # Authoritative Simulation World & 10-Phase Tick Pipeline
//!
//! Encapsulates all authoritative simulation components in [`SimWorld`], driving
//! the deterministic lockstep loop through an invariant 10-phase execution pipeline at 25 Hz.
//! Phase 2 includes unit tasks ([`crate::economy`]); phase 8 settles the match
//! ([`crate::match_state`]). Before phase 1 the power phase ([`crate::power`]) derives every
//! power field and user level from the state the previous tick left; it writes nothing hashed.
//!
//! ## Invariants Maintained
//! 1. All calculations use deterministic fixed-point math (`SimScalar`, `SimVec2`, `SimAngle`).
//! 2. Entity iteration order is strictly sorted by `EntityId` to guarantee identical checksums.
//! 3. Simulation ticks run at an invariant rate of 25 Hz (40 ms per tick).
//! 4. Zero engine / GPU dependencies; compiles cleanly in headless CI.
//! 5. The pathfinder's corner rule is the catalog's (`ContactRules::corner_rule`, rule `D-H8`)
//!    from construction and from the start of every tick: `Solver` and `Legacy` worlds always
//!    route with the uniform corner margin.
//!
//! ## Module layout
//! This file owns the [`SimWorld`] state, its construction, spawning and the tick sequence.
//! Each phase that is more than a call lives in a private child module with its own
//! `impl SimWorld` block: `commands` (phase 1), `upkeep` (phase 2), `vision` (phase 3),
//! `snapshot` (phase 10), plus `abilities` (casting), `casts` (the cast
//! pipeline of effect abilities; its after-cast locks count down after the weapons), `attack_dash` (the dash
//! an attack order triggers, after acquisition), `upgrade_stats`
//! (research and effective stats) and `sandbox` (the Visual Lab scene). Children see the
//! struct's private fields, so splitting the file widened no field's visibility.

mod abilities;
mod attack_dash;
mod auto_leave;
pub mod autocast;
mod casts;
pub mod channels;
mod commands;
pub mod death_spawns;
pub(crate) mod footprint_switch;
mod garrison_orders;
mod heal_autocast;
pub mod healing;
pub(crate) mod landing;
pub mod merge;
pub mod mode_switch;
pub mod mode_zone;
pub mod prep;
pub(crate) mod presentation;
pub(crate) mod range_research;
pub mod salvage;
pub(crate) mod snapshot;
pub(crate) mod spawns;
pub mod stance_motion;
pub(crate) mod switch_clock;
pub mod tracked_targets;
mod upgrade_stats;
pub(crate) mod upkeep;
mod vision;

use vision::VisionWorkspace;

use crate::catalog::UnitCatalog;
use crate::checksum::compute_simulation_checksum;
use crate::combat::TargetPriorityKey;
use crate::entity::{ActiveProjectile, Entity};
use crate::error::{SimCoreError, SimResult};
use crate::steering::{SpatialHashGrid, SPATIAL_CELL_SIZE};
use crate::upgrades::UpgradeCatalog;
use crate::weapon_timing::SimulationDiagnostic;
use rand::SeedableRng;
use rand_chacha::ChaCha8Rng;
use sim_map::{Pathfinder, PlayerVisionMap, SimMap};
use sim_types::Supply;
use sim_types::{
    CombatEventVisual, EntityId, PerPlayer, PlayerId, PlayerUpgradeState, RenderSnapshot,
    ResourceKind, ResourceNodeId, ShapeKind, SimAngle, SimScalar, SimVec2, TickBundle, UnitTypeId,
};
use std::collections::BTreeMap;

/// Height in world units above the terrain at which presentation output draws air units and
/// what happens to them; presentation only, the simulation has no altitude.
pub(crate) const AIR_UNIT_ALTITUDE: f32 = 2.5;

// PERFORMANCE RATIONALE:
// Why: Allocating intermediate vectors during the 10-phase tick loop causes allocator fragmentation
// and degrades execution speed from >10,000 ticks/sec down to <2,000 ticks/sec.
// What: Persistent scratch buffers (spatial query results, candidate targets, dead entity lists)
// are stored directly inside `SimWorld` and cleared each tick without heap reallocation.
// Trade-off: Slightly larger persistent struct footprint in exchange for zero per-tick heap allocations.

/// Player economy and supply vitals.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayerResources {
    /// Mineral resource reserve.
    pub minerals: u32,
    /// Vespene gas resource reserve.
    pub gas: u32,
    /// Registered entity supply plus the supply of the jobs in production (plan
    /// `2026-11-23-production-queue` D-1); death releases on reap.
    pub supply_used: Supply,
    /// Effective supply capacity from completed providers, capped at 200.
    pub supply_max: Supply,
    /// Uncapped completed-provider total; effective capacity is capped at 200.
    pub supply_provided_total: Supply,
}

impl Default for PlayerResources {
    fn default() -> Self {
        Self {
            minerals: 1000,
            gas: 500,
            supply_used: Supply::ZERO,
            supply_max: Supply::ZERO,
            supply_provided_total: Supply::ZERO,
        }
    }
}

/// The authoritative simulation world for Space Scuffle.
pub struct SimWorld {
    /// Monotonically increasing tick counter (25 ticks per second).
    pub current_tick: u32,
    /// Authoritative deterministic PRNG.
    pub rng: ChaCha8Rng,
    /// Seed used for checksum hashing and determinism tracking.
    pub rng_seed: u64,
    /// Authoritative active entities strictly sorted by `EntityId`.
    pub entities: BTreeMap<EntityId, Entity>,
    /// In-flight physical projectiles.
    pub projectiles: Vec<ActiveProjectile>,
    /// Monotonically increasing entity ID generator.
    pub next_entity_id: u32,
    /// Monotonically increasing projectile ID generator.
    pub next_projectile_id: u32,
    /// The next boarding's place in the world's boarding order (plan
    /// `2026-12-07-transport-unload-cadence` Amendment 1, D-A1): every boarding stamps its
    /// passenger's `Entity::boarding_seq` with it and increments it. Starts at 1, so 0 means
    /// "not aboard".
    pub next_boarding_seq: u64,
    /// Static terrain grid, cliffs, and placed building footprint blocks.
    pub map: SimMap,
    /// Dynamic clearance A* pathfinder and Simple Stupid Funnel string-puller.
    pub pathfinder: Pathfinder,
    /// Per-player Fog of War visibility maps, one per [`sim_types::PlayerSlot`].
    pub vision_maps: PerPlayer<PlayerVisionMap>,
    /// Static archetype specifications.
    pub catalog: UnitCatalog,
    /// Static upgrade specifications and effects catalog.
    pub upgrade_catalog: UpgradeCatalog,
    /// Per-player active upgrade state, one per [`sim_types::PlayerSlot`].
    pub player_upgrades: PerPlayer<PlayerUpgradeState>,
    /// Flat 2D spatial hash accelerating neighborhood queries.
    pub spatial_hash: SpatialHashGrid,
    /// Per-player economic resources and supply caps, one per [`sim_types::PlayerSlot`].
    pub player_resources: PerPlayer<PlayerResources>,
    /// Checksum calculated at the conclusion of the previous tick.
    pub last_checksum: u64,
    /// Transient visual events generated during the current tick for renderer consumption.
    pub pending_events: Vec<CombatEventVisual>,
    /// Derived diagnostic output from the latest tick; excluded from state checksums.
    /// Consumers must surface these failures instead of treating the tick as healthy.
    pub(crate) tick_diagnostics: Vec<SimulationDiagnostic>,
    pub(crate) movement: crate::movement::MovementWorkspace,
    pub(crate) transport: crate::transport::TransportWorkspace,
    /// The hangar phase's reusable id lists (plan `2026-11-28-carrier-interceptors` D-5); not
    /// hashed, rebuilt before every read. Boxed with `power` (plan
    /// `2026-12-02-morphs-larva-warpin-power` WP5) so `SimWorld`, which tests hold in arrays on
    /// the stack, does not grow; the phases take its contents, never the box.
    pub(crate) hangar_scratch: Box<crate::hangar::HangarScratch>,
    #[cfg(test)]
    pub(crate) transport_validation_count: std::cell::Cell<usize>,
    pub(crate) production: crate::production::ProductionWorkspace,
    pub(crate) economy: crate::economy::EconomyWorkspace,
    /// Per resource node of `map`, the tick from which its line may start its next gather (plan
    /// `2026-11-23-harvest-handoff` D-3); hashed.
    pub resource_lines: crate::economy::ResourceLines,
    /// Authoritative standing of the match: participants, defeats and result.
    pub match_state: crate::match_state::MatchState,
    pub(crate) combat: crate::combat_resolution::CombatWorkspace,
    /// Whether pathfinding respects fog-of-war vision and known obstacles.
    pub vision_aware_pathfinding: bool,
    /// Per-player known blocked cells (structures seen in visible cells and remembered through fog):
    /// the cells of seen structures that block ground movement, read by movement and placement.
    pub known_blocked_cells: PerPlayer<Vec<bool>>,
    /// Per-player known unbuildable cells (plan `2026-12-15-swarm-playable` Amendment 1): the
    /// cells of every seen structure, an open footprint's included, remembered through fog as
    /// `known_blocked_cells` is. Placement reads the union of the two; movement never reads
    /// this one, so a remembered open footprint is walkable and unbuildable. Hashed.
    pub known_unbuildable_cells: PerPlayer<Vec<bool>>,

    // Reusable per-tick scratch buffers to eliminate allocations
    pub(crate) scratch_neighbors: Vec<EntityId>,
    pub(crate) scratch_targets: Vec<(TargetPriorityKey, EntityId)>,
    pub(crate) scratch_acquisitions: Vec<(EntityId, crate::target_acquisition::Acquisition)>,
    /// Units starting an attack dash this tick, with their dash (`attack_dash`).
    pub(crate) scratch_dashes: Vec<(EntityId, sim_types::AttackDashSpec)>,
    /// Phase 3 bookkeeping derived from `vision_maps`; excluded from the checksum.
    pub(crate) vision: VisionWorkspace,
    /// Statuses, persistents and missiles of the effect-tree engine (plan
    /// `2026-11-10-spellcaster-mechanics` D-13, D-18); hashed.
    pub(crate) effects: crate::effects::EffectWorld,
    /// Reused buffers of the effect engine; not state, excluded from the checksum.
    pub(crate) effect_scratch: crate::effects::EffectScratch,
    /// Live route groups sorted by id (plan `2026-11-10-group-routing`, D-1); hashed.
    pub(crate) route_groups: Vec<crate::movement::groups::RouteGroup>,
    /// The enemy each tracking turret follows this tick, by unit id (plan
    /// `2026-11-26-turret-tracking-weapon` D-2, Amendment 1); hashed.
    pub tracked_targets: tracked_targets::TrackedTargets,
    /// The id the next route group gets; hashed.
    pub(crate) next_route_group: u32,
    /// Death spawns waiting for their delay, in queue order (plan
    /// `2026-12-01-death-spawns-and-hangar-commands` D-2); hashed.
    pub(crate) pending_death_spawns: Vec<death_spawns::PendingDeathSpawn>,
    /// Unhashed provenance for the render snapshot: projectile sources and this
    /// tick's barrier hits (plan `2026-11-09-effect-visualization` D-1).
    pub(crate) presentation: presentation::PresentationWorkspace,
    /// The creep field, its live sources and receding patches (plan `2026-12-02-creep` §3.2);
    /// hashed except the support counts and growth orders, which are derived. Boxed: it is
    /// reached once per tick, and keeping it out of line keeps `SimWorld` (which tests hold in
    /// arrays on the stack) at its former size.
    pub(crate) creep: Box<crate::creep::CreepWorld>,
    /// The power phase's derived fields and user levels (plan
    /// `2026-12-02-morphs-larva-warpin-power` D-12); not hashed, rebuilt first in every tick.
    /// Boxed, as `creep` is, so `SimWorld` (which tests hold in arrays on the stack) keeps its
    /// former size.
    pub(crate) power: Box<crate::power::PowerWorkspace>,
    /// The larva phase's retained scratch lists and its statistics (plan
    /// `2026-12-02-morphs-larva-warpin-power` D-8); never hashed. Boxed, as `power` is.
    pub(crate) larva_scratch: Box<crate::larva::LarvaScratch>,
    /// The researched weapon sums of every player, derived from `player_upgrades` and the
    /// catalogs (plan `2026-12-10-weapon-and-ability-range-upgrades` D-3); never hashed, rebuilt
    /// at world creation and research completion. Boxed, as `power` is.
    pub(crate) range_cache: Box<range_research::ResearchedRangeCache>,
}

impl SimWorld {
    /// Constructs a world on `map` using the supplied rule catalogs and RNG seed.
    ///
    /// Takes ownership of already loaded catalogs without reading files or replacing
    /// them with embedded defaults. Coordinates remain fixed-point world units. Every resource
    /// node of `map` is placed by its kind's footprint in the catalog's placement rules before
    /// the pathfinder is built (plan `2026-11-20-resource-footprints` D-4).
    ///
    /// # Errors
    /// [`SimCoreError::ResourceFootprint`] when a node cannot be placed: its kind has no
    /// footprint in the catalog, or its footprint leaves the map, overlaps another node or a
    /// structure, or stands on ground that is not open and buildable.
    pub fn with_catalogs(
        mut map: SimMap,
        seed: u64,
        catalog: UnitCatalog,
        upgrade_catalog: UpgradeCatalog,
    ) -> SimResult<Self> {
        map.place_resource_footprints(catalog.placement_rules().resource_footprints())
            .map_err(|error| SimCoreError::ResourceFootprint(Box::new(error)))?;
        let width = map.width();
        let height = map.height();
        let resource_lines = crate::economy::ResourceLines::new(map.resources().len());
        // Plan `2026-12-10-cliff-walkers-and-jumpers` D-3: a mesh for ground and for every cliff
        // step of the catalog; the meshes are derived and unhashed.
        let mut pathfinder = Pathfinder::with_classes(&map, &catalog.terrain_classes());
        // Rule D-H8 (plan `2026-11-28-unified-crowd-horizon` §24.5): the catalog's corner rule,
        // here and again at the start of every tick ([`Self::sync_corner_rule`]).
        pathfinder.set_corner_rule(catalog.movement_rules().contact().corner_rule());
        let spatial_hash = SpatialHashGrid::new(width as usize, height as usize, SPATIAL_CELL_SIZE);

        let vision_maps = PerPlayer::from_fn(|_| {
            let mut vision = PlayerVisionMap::new(width, height);
            vision.set_all_fogged();
            vision
        });

        let total_cells = (width as usize) * (height as usize);
        let known_blocked_cells = PerPlayer::from_fn(|_| vec![false; total_cells]);
        let known_unbuildable_cells = PerPlayer::from_fn(|_| vec![false; total_cells]);

        let mut world = Self {
            current_tick: 0,
            rng: ChaCha8Rng::seed_from_u64(seed),
            rng_seed: seed,
            entities: BTreeMap::new(),
            projectiles: Vec::new(),
            next_entity_id: 1,
            next_projectile_id: 1,
            next_boarding_seq: 1,
            map,
            pathfinder,
            vision_maps,
            catalog,
            upgrade_catalog,
            player_upgrades: PerPlayer::default(),
            spatial_hash,
            player_resources: PerPlayer::default(),
            last_checksum: 0,
            pending_events: Vec::new(),
            tick_diagnostics: Vec::new(),
            movement: crate::movement::MovementWorkspace::default(),
            transport: crate::transport::TransportWorkspace::default(),
            hangar_scratch: Box::default(),
            #[cfg(test)]
            transport_validation_count: std::cell::Cell::new(0),
            production: crate::production::ProductionWorkspace::new(width, height),
            economy: crate::economy::EconomyWorkspace::default(),
            resource_lines,
            match_state: crate::match_state::MatchState::default(),
            combat: crate::combat_resolution::CombatWorkspace::default(),
            vision_aware_pathfinding: true,
            known_blocked_cells,
            known_unbuildable_cells,
            scratch_neighbors: Vec::with_capacity(32),
            scratch_targets: Vec::with_capacity(64),
            scratch_acquisitions: Vec::with_capacity(64),
            scratch_dashes: Vec::new(),
            vision: VisionWorkspace::default(),
            effects: crate::effects::EffectWorld::default(),
            effect_scratch: crate::effects::EffectScratch::default(),
            route_groups: Vec::new(),
            tracked_targets: tracked_targets::TrackedTargets::default(),
            next_route_group: 1,
            // PERFORMANCE RATIONALE:
            // Why: The upkeep phase drains this list in place every tick a spawn waits.
            // What: Reserve room for a few deaths at creation; the list keeps its high-water
            //       mark, so a steady stream of deaths allocates nothing.
            // Trade-off: A few hundred bytes per world that may never see a death spawn.
            pending_death_spawns: Vec::with_capacity(death_spawns::RESERVED_PENDING_DEATH_SPAWNS),
            presentation: presentation::PresentationWorkspace::default(),
            creep: Box::new(crate::creep::CreepWorld::new(width, height)),
            power: Box::default(),
            larva_scratch: Box::default(),
            range_cache: Box::default(),
        };

        // Load: the researched range cache is derived from the research the world starts with.
        world.range_cache.rebuild(
            &world.catalog,
            &world.upgrade_catalog,
            &world.player_upgrades,
        );
        world.last_checksum = world.compute_checksum();
        Ok(world)
    }
    /// Spawns a mobile unit entity at `pos`, facing +x (heading 0).
    ///
    /// # Errors
    /// Returns typed catalog, owner, vitals, allocation or captured-supply failures.
    /// Setup may begin over capacity; player training admission may not.
    pub fn spawn_unit(
        &mut self,
        unit_type: UnitTypeId,
        owner: PlayerId,
        pos: SimVec2,
    ) -> SimResult<EntityId> {
        self.spawn_unit_facing(unit_type, owner, pos, SimAngle::ZERO)
    }

    /// Spawns a mobile unit entity at `pos` with hull and turret facing `heading`.
    ///
    /// `heading` is a binary angle (65 536 units per turn), counter-clockwise from +x in the
    /// world frame. Setup only: the unit appears already turned, spending no turning.
    ///
    /// # Errors
    /// As [`Self::spawn_unit`].
    pub fn spawn_unit_facing(
        &mut self,
        unit_type: UnitTypeId,
        owner: PlayerId,
        pos: SimVec2,
        heading: SimAngle,
    ) -> SimResult<EntityId> {
        self.validate_supply_ledger()?;
        let mut prepared = self.prepare_spawn(unit_type, owner, pos, Supply::ZERO)?;
        prepared.entity.heading = heading;
        prepared.entity.turret_angle = heading;
        if matches!(prepared.entity_shape, ShapeKind::BuildingDome { .. }) {
            return Err(crate::production::ProductionInvariant::InvalidDefinition {
                unit_type,
                field: "mobile spawn requires a mobile shape",
            }
            .into());
        }
        Ok(self.commit_spawn(prepared))
    }

    /// Atomically spawns a completed setup structure at minimum grid cell `(cell_x, cell_y)`.
    /// Setup does not charge resources, but captures supply and never consumes an ID on failure.
    /// A town hall sets its auto-rally (plan `2026-11-23-production-queue` D-7).
    ///
    /// # Errors
    /// Returns typed identity, owner, vitals, allocator, supply or placement failures.
    pub fn spawn_structure(
        &mut self,
        structure_type: UnitTypeId,
        owner: PlayerId,
        cell_x: u32,
        cell_y: u32,
    ) -> SimResult<EntityId> {
        self.validate_supply_ledger()?;
        let archetype = self.catalog.get(structure_type)?;
        let ShapeKind::BuildingDome {
            footprint_w,
            footprint_h,
            shape,
        } = archetype.shape
        else {
            return Err(crate::production::ProductionInvariant::InvalidDefinition {
                unit_type: structure_type,
                field: "structure spawn requires a dome shape",
            }
            .into());
        };
        if footprint_w == 0
            || footprint_h == 0
            || u64::from(cell_x) + u64::from(footprint_w) > u64::from(self.map.width())
            || u64::from(cell_y) + u64::from(footprint_h) > u64::from(self.map.height())
        {
            return Err(SimCoreError::InvalidBuildingPlacement {
                x: cell_x,
                y: cell_y,
            });
        }
        let pos = SimVec2::new(
            SimScalar::from_num(cell_x) + SimScalar::from_num(footprint_w) * SimScalar::HALF,
            SimScalar::from_num(cell_y) + SimScalar::from_num(footprint_h) * SimScalar::HALF,
        );
        let prepared = self.prepare_spawn(structure_type, owner, pos, Supply::ZERO)?;
        let extractor = archetype.capabilities.is_gas_extractor;
        self.place_structure_cells(
            prepared.entity.id,
            extractor,
            (cell_x, cell_y),
            sim_map::StructureFootprint {
                width: footprint_w,
                height: footprint_h,
                shape,
            },
        )
        .map_err(|_| SimCoreError::InvalidBuildingPlacement {
            x: cell_x,
            y: cell_y,
        })?;
        let id = self.commit_spawn(prepared);
        self.apply_auto_rally(id);
        // A structure present when the match starts has its source's full start creep at once
        // (plan `2026-12-02-creep` D-3).
        self.start_creep_source(id);
        self.pathfinder.recompute_clearance(&self.map);
        Ok(id)
    }
    /// Places structure `id`'s cells and shape on the map (plan `2026-11-20-resource-footprints`
    /// D-6): a gas extractor goes exactly over the standing gas node whose footprint has its
    /// cells, every other structure through `place_structure`.
    ///
    /// # Errors
    /// `None` for an extractor whose cells are no standing gas node's; otherwise the map's
    /// refusal.
    pub(crate) fn place_structure_cells(
        &mut self,
        id: EntityId,
        extractor: bool,
        cell: (u32, u32),
        footprint: sim_map::StructureFootprint,
    ) -> Result<(), Option<sim_map::MapError>> {
        if !extractor {
            return self.map.place_structure(id, cell, footprint).map_err(Some);
        }
        let node = (0_u32..)
            .zip(self.map.resources())
            .find_map(|(index, node)| {
                let placed = node.placed?.footprint;
                let exact = node.kind == ResourceKind::Gas
                    && placed.top_left == cell
                    && (placed.width, placed.height) == (footprint.width, footprint.height);
                exact.then_some(ResourceNodeId(index))
            });
        let node = node.ok_or(None)?;
        self.map
            .place_structure_over_resource(id, node, footprint)
            .map_err(Some)
    }

    /// Advances the deterministic simulation by exactly one 25 Hz (40 ms) tick.
    /// Consumers must inspect [`Self::diagnostics`] afterward and report any failures
    /// before continuing the match. Invalid weapon rates suppress the affected attack
    /// and produce typed evidence; they are never silently replaced by a default rate.
    pub fn step(&mut self, input: &TickBundle) -> RenderSnapshot {
        let mut output = RenderSnapshot::default();
        self.step_into(input, &mut output);
        output
    }

    /// Advances one authoritative tick into reusable client-owned output storage.
    ///
    /// `input.tick` retains the existing pre-step boundary convention; the output
    /// identifies the incremented, fully executed tick. Inspect diagnostics and
    /// drain command outcomes after each call, before the next tick clears them.
    /// Previous output contents are replaced, and pending visual events drain once.
    pub fn step_into(&mut self, input: &TickBundle, output: &mut RenderSnapshot) {
        self.tick_diagnostics.clear();
        self.production.outcomes.clear();
        self.clear_economy_outcomes();
        self.movement.outcomes.clear();
        self.movement.route_outcomes.clear();
        self.effect_scratch.channel_ends.clear();
        self.production.self_driven.salvage_records.clear();
        self.presentation.clear_structure_alerts();
        self.current_tick = self.current_tick.wrapping_add(1);
        self.sync_corner_rule();

        if let Err(source) = self.validate_transport_links() {
            self.report_transport_invariant(source);
            self.last_checksum = self.compute_checksum();
            self.write_render_snapshot(output);
            return;
        }
        // Power first: commands, production, acquisition, vision and weapons all read the power
        // of the state the previous tick left (plan `2026-12-02-morphs-larva-warpin-power`
        // D-12).
        self.update_power();
        self.process_commands_prevalidated(input);
        self.update_production_and_buffs();
        // Creep after production, so a foundation laid or a structure completed this tick
        // spreads its creep before placement and movement read it (plan `2026-12-02-creep`
        // §3.2).
        self.update_creep();
        // Larva after creep, before the unit tasks and movement: a larva spawned or sent to
        // wander walks this tick, and the off-creep test reads this tick's creep (plan
        // `2026-12-02-morphs-larva-warpin-power` §5).
        self.update_larva();
        self.update_unit_tasks();
        // Carriers unloading here drop after their orders have run and before movement, so a
        // carrier flying a new order drops along its path (plan
        // `2026-12-07-transport-unload-cadence` Amendment 1, D-A2).
        self.step_unload_here();
        self.update_vision();
        // Launched members are directed, docked and launched before acquisition reads them
        // (plan `2026-11-28-carrier-interceptors` D-5).
        self.step_hangars();
        // A wind-up whose target was lost before this tick has ended before anything reads it
        // (plan `2026-11-25-wind-up-and-hold-facing` D-1).
        self.end_lost_swings();
        // A follower of an enemy it can attack becomes its attacker within the follow-acquire
        // range before acquisition reads its order (plan `2026-11-26-follow-order` Amendment 1).
        self.switch_follows_to_attacks();
        self.acquire_targets();
        // A healer whose autocast is on looks for a target in the grid acquisition has just
        // rebuilt, before movement walks it there (plan `2026-12-16-heal-and-repair` D-6).
        self.start_healer_autocasts();
        self.trigger_attack_dashes();
        self.step_movement_and_steering();
        self.resolve_collisions_and_push();
        // Merges after movement, so a pair that walked into contact merges this tick, and before
        // weapons, so the pair fire no more (plan `2026-12-15-hellbat-archon-battlecruiser` D-5).
        self.update_merges();
        self.step_weapons_and_projectiles();
        self.count_down_cast_locks();
        // A cast's prep holds after the weapon phase it silences, and its effect starts here on
        // the tick its prep ends (plan `2026-12-15-hellbat-archon-battlecruiser` D-7).
        self.update_ability_preps();
        self.reap_dead_and_emit_shatter();
        // Presentation only, after the last phase that changes an entity: each player's memory
        // of the structures it was shown (plan `2026-12-01-minimap` Amendment 1, D-16).
        self.update_remembered_structures();
        self.update_remembered_creep();
        self.last_checksum = self.compute_checksum();
        self.write_render_snapshot(output);
    }

    /// Gives the pathfinder the corner rule of the catalog's movement rules (rule `D-H8`, plan
    /// `2026-11-28-unified-crowd-horizon` §24.5): `CornerRule::Open` under the Horizon pipeline
    /// with a non-zero `open_corner_margin_permille`, `CornerRule::Uniform` otherwise. Called at
    /// construction and at the start of every tick, so rules replaced through the public
    /// `catalog` field between ticks route under their own rule from the next tick on.
    fn sync_corner_rule(&mut self) {
        let rule = self.catalog.movement_rules().contact().corner_rule();
        self.pathfinder.set_corner_rule(rule);
    }

    /// Returns explicit failures observed in the latest tick without consuming them.
    /// Direct phase calls append diagnostics until drained or the next full tick begins.
    #[must_use]
    pub fn diagnostics(&self) -> &[SimulationDiagnostic] {
        &self.tick_diagnostics
    }

    /// Consumes diagnostic evidence while retaining the output buffer allocation.
    /// Normal clients must report any returned error before continuing the match.
    pub fn drain_diagnostics(&mut self) -> std::vec::Drain<'_, SimulationDiagnostic> {
        self.tick_diagnostics.drain(..)
    }

    /// The live statuses, persistents and missiles of the effect-tree engine.
    #[must_use]
    pub fn effects(&self) -> &crate::effects::EffectWorld {
        &self.effects
    }

    /// Returns the most recently computed 64-bit state checksum.
    #[must_use]
    #[inline]
    pub fn last_checksum(&self) -> u64 {
        self.last_checksum
    }
    // =========================================================================
    // 10-Phase Deterministic Pipeline Implementation
    // =========================================================================
    /// Builds what the movement pipeline keeps about the map (walls, labels and portal graphs of
    /// every radius class), which the first tick otherwise builds: up to about half a second on a
    /// large map in a dev build. For a host that sets up a match away from its frame loop.
    ///
    /// Changes no result: a world ticks alike whether this was called or not. Call it once every
    /// starting unit is placed; what appears later is added on its tick.
    ///
    /// # Errors
    /// The failure the first tick would have reported as a diagnostic.
    pub fn prepare_movement(&mut self) -> Result<(), crate::movement::MovementInvariant> {
        let contact = self.catalog.movement_rules().contact();
        if contact.pipeline.runs_cleanroom() {
            crate::movement::cleanroom::prepare_ahead(self)?;
        }
        Ok(())
    }

    /// Phase5: Prepare and atomically commit each actor's checked movement operation.
    /// Malformed state emits diagnostics without partial pose, route or order edits.
    /// Direct phase callers must establish `validate_transport_links` beforehand;
    /// normal `step_into` establishes this precondition once for its phase sequence.
    pub fn step_movement_and_steering(&mut self) {
        self.reset_hull_turn_budgets();
        // Plan `2026-12-20-cleanroom-movement` §2.1: the clean-room pipeline replaces the whole
        // movement phase; a failure (every layer before WP-C5) is reported, never answered by
        // another pipeline.
        if self
            .catalog
            .movement_rules()
            .contact()
            .pipeline
            .runs_cleanroom()
        {
            if let Err(error) = crate::movement::cleanroom::step(self) {
                self.report_movement_invariant(error.into());
            }
            return;
        }
        self.advance_checked_movement();
    }

    /// Gives every entity this tick's hull rotation, its archetype's `stationary_turn_rate` (plan
    /// `2026-11-04-combat-sc2-alignment` D-8 item 4; plan `2026-11-05-turn-before-move` D-10).
    /// The movement phase sets it to the moving `turn_rate` for a unit its own motion translates
    /// this tick, then spends it first; the weapon phase gets the rest. So the hull turns at most
    /// `turn_rate` on a tick the unit moves and `stationary_turn_rate` on any other tick.
    // PERFORMANCE RATIONALE:
    // Why: The budget must be in place before the first hull turn of every tick.
    // What: One in-place pass over the entity map with one catalog lookup each; no allocation.
    // Trade-off: An O(N log K) pass per tick (K archetypes) instead of caching the rate on the
    // entity, which would go stale if an entity ever changed archetype.
    fn reset_hull_turn_budgets(&mut self) {
        for entity in self.entities.values_mut() {
            let rate = self
                .catalog
                .get(entity.unit_type_id)
                .map_or(0, |archetype| {
                    entity.locomotion(archetype).stationary_turn_rate.raw()
                });
            entity.hull_turn_budget = rate;
        }
    }

    /// Phase 8: Reap destroyed entities and emit death shatter visuals. A gatherer inside a
    /// structure that died comes out first (plan `2026-11-24-hidden-harvesters` D-5).
    pub fn reap_dead_and_emit_shatter(&mut self) {
        // The dead that burst on death release their areas first, and those the bursts kill
        // burst in turn, before anything below reads who died (plan
        // `2026-12-12-sc2-mechanic-gaps` D-3, evidence V-2).
        self.release_death_bursts();
        // A caster or target that died after the channel pass of the upkeep ends its channel
        // before the reap takes it (plan `2026-12-08-control-spells` D-1).
        self.end_broken_channels();
        // Launched members die with their hangar unit (plan `2026-11-28-carrier-interceptors`
        // D-9), before the reap takes either.
        self.reap_hangar_members();
        self.release_housed_harvesters();
        // A builder hidden inside a fallen foundation comes out or dies with it (plan
        // `2026-12-10-faction-construction` D-4), before the reap removes the dead.
        self.release_consumed_builders();
        self.reap_transport_groups();
        // A reaped unit's turret tracks nothing (plan `2026-11-26-turret-tracking-weapon`
        // Amendment 1).
        if !self.tracked_targets.is_empty() {
            let entities = &self.entities;
            self.tracked_targets
                .retain_units(|unit| entities.contains_key(&unit));
        }
        self.update_match_state();
    }

    /// The enemy `unit`'s turret tracks this tick ([`Self::tracked_targets`], plan
    /// `2026-11-26-turret-tracking-weapon` D-2): chosen by acquisition for a weapon whose turret
    /// tracks any enemy, read by the combat phase only to aim a free turret.
    #[must_use]
    pub fn tracked_target(&self, unit: EntityId) -> Option<EntityId> {
        self.tracked_targets.get(unit)
    }

    /// Phase 9: Compute the versioned 64-bit dynamic-state checksum.
    ///
    /// Includes persistent gameplay state and live RNG position. Catalog equality
    /// must be established separately; see [`compute_simulation_checksum`].
    #[must_use]
    pub fn compute_checksum(&self) -> u64 {
        compute_simulation_checksum(self)
    }
}
