//! Layer 1, route: direction and remaining distance to a goal on a player's belief (plan
//! `2026-12-20-cleanroom-movement` WP-C4, D-5′ of Amendment 6 (c), Amendments 2, 6 (b) and 7;
//! design CR-§3.1; prototype `sim.js` `route()` with `coarse.js` arm `tile`).
//!
//! # Responsibility
//! [`RouteLayer`] owns, per player, the belief ([`BeliefPassability`]), its composed walls and
//! wall-distance field, and per radius class the component labels from the tile graph
//! ([`TileComponents`]) and the portal graph ([`PortalGraph`]); plus one cache of corridor
//! fields keyed by [`FieldKey`] (player, belief version, radius class, goal point). It answers
//! [`RouteLayer::route`]:
//! 1. **Snap.** The unit starts at the passable point nearest to it (±2 lattice steps); a goal
//!    outside the unit's component is replaced by the component's point nearest to it.
//! 2. **Straight.** When a disc of the class's radius fits along the segment to the goal
//!    (sphere trace), go straight.
//! 3. **Field.** Otherwise follow the group goal's corridor field ([`CorridorFieldBuilder`]):
//!    walk it downhill and aim at the farthest chain point in sight ([`downhill_aim`]). One field
//!    serves every unit of a group (the group goal, snapped into the unit's component, is the
//!    field's goal). A unit outside its field's reach asks for an **extension**: its tile is
//!    joined to the corridor by at most [`EXTENSION_ATTACH_STEPS`] tile steps, else a channel is
//!    searched from the goal to it, else the tiles around it are added.
//! 4. **Not ready.** A field that is not built yet makes the unit steer straight at its goal.
//!
//! All coarse work (graph repair jobs, channel searches, extensions, field slices) runs in
//! [`RouteLayer::tick`], before any unit asks, from one budget per tick counted in **lattice
//! points expanded**, never time ([`RouteBudget`]); a query only reads what earlier ticks built
//! and queues requests. A belief change ([`RouteLayer::update_belief`]) relabels the dirty tiles
//! at once (Amendment 7), queues the graph's dirty tiles as repair jobs and drops the player's
//! fields (their key holds the old version).
//!
//! # How it fits
//! The pure field layer is `sim_map::fields`; this module is the per-player state and the query.
//! It reads no `SimWorld`: until layer 2 (WP-C7) and the tick integration (WP-C5) exist, the
//! pipeline's route arm in [`super::layers`] stays a stub and tests drive this module directly.
//!
//! # Invariants
//! - Integer only; every collection is a `Vec` or a `BTreeMap`/`BTreeSet`. Work runs in a fixed
//!   order: graph jobs (player, class, queue order), then fields in request order; requests
//!   are appended in the order units ask (id order in the tick).
//! - [`RouteLayer::tick`] never expands more points than the budget (it returns
//!   [`RouteError::BudgetExceeded`] if it ever would; tested).
//! - A cached field is only used for the belief version in its key.

use std::collections::{BTreeMap, BTreeSet};

use sim_map::fields::{
    downhill_aim, sphere_trace, BeliefPassability, CorridorFieldBuilder, CostField, FieldError,
    FineLattice, HolderStamp, PortalGraph, RadiusClass, RadiusClasses, TileComponents, Trace,
    WallDistanceField, WallMask, CHAIN_CELLS, FIELD_WALL_FADE, TILE_SIDE,
};
use sim_types::{SimScalar, SimVec2};
use thiserror::Error;

use super::fixed::{length, milli};

/// Points expanded per tick by all route work together (prototype `budget` 8192).
// PERFORMANCE RATIONALE:
// Why: Field builds, channel searches and graph repairs must not make one tick slow when many
// orders arrive at once; the budget is in work, not time, so it is deterministic.
// What: 8192 points per tick, about 0.3 ms at the design's 30–40 ns per point (CR-§8); P-1's
// worst tick equals the budget and every order of the 400-unit canyon scene completed.
// Trade-off: A large field takes several ticks, during which its units steer straight.
pub const ROUTE_BUDGET_POINTS: u64 = 8192;

/// Tile steps an extension may walk to join a stray unit's tile to its corridor (prototype
/// `extAttach` 4; P-1 Change 1: 12.8 % → 7.7 % of a whole-map field per order).
pub const EXTENSION_ATTACH_STEPS: u32 = 4;

/// Lattice steps around a unit searched for a passable start point (the prototype's ±2 cells).
pub const START_SEARCH_REACH: u32 = 2;

/// The most points one graph job, goal-tile search or extension expands: one tile.
const TILE_POINTS: u64 = (TILE_SIDE * TILE_SIDE) as u64;

/// Slack added to a class's clearance when padding dirty tiles: half a world unit in 1/64,
/// as the prototype's `(r + 0.5) / 0.25`.
const DIRTY_SLACK: i32 = 32;

/// Wall-distance units per lattice step.
const UNITS_PER_STEP: i32 = 16;

/// How much route work a tick may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RouteBudget {
    /// At most this many lattice points expanded per tick.
    PointsPerTick(u64),
    /// No limit (tests and measurements only).
    Unlimited,
}

/// The key of a cached field (plan D-5′).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FieldKey {
    /// The player's slot.
    pub player: u8,
    /// The belief version the field was built on.
    pub version: u64,
    /// The radius class.
    pub class: RadiusClass,
    /// The goal lattice point.
    pub goal: u32,
}

/// A group goal: the point the whole group's field leads to and the positions of the group's
/// units of the querying unit's radius class (the channel search's targets).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GroupGoal<'a> {
    /// The group's goal, world units.
    pub goal: SimVec2,
    /// The group members' positions, world units.
    pub members: &'a [SimVec2],
}

/// One route question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RouteQuery<'a> {
    /// The unit's position, world units.
    pub position: SimVec2,
    /// The unit's radius class (its terrain radius, D-5′).
    pub class: RadiusClass,
    /// The unit's own goal, world units.
    pub goal: SimVec2,
    /// The group goal whose field the unit follows, if it moves with a group.
    pub group: Option<GroupGoal<'a>>,
}

/// How an answer was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RouteMode {
    /// At the goal: no direction.
    Stopped,
    /// No passable point lies near the unit (it stands in true rock, or in a structure its
    /// player still believes in): straight at the goal, unsnapped, so contact's terrain step can
    /// project it out (plan Amendment 19, A19-9, B-419). Never an arrival.
    Embedded,
    /// The segment to the goal is clear.
    Straight,
    /// Following the field.
    Field,
    /// The field is not ready: straight at the goal (CR-§3.1).
    NotReady,
}

/// The route layer's answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RouteAnswer {
    /// Unit direction to move in, or zero when [`RouteMode::Stopped`].
    pub direction: SimVec2,
    /// Remaining distance, world units: the field's cost to go or the straight distance,
    /// whichever is larger.
    pub remaining: SimScalar,
    /// The goal after the snap, world units.
    pub goal: SimVec2,
    /// Whether the goal was snapped into the unit's component.
    pub snapped: bool,
    /// How the answer was found.
    pub mode: RouteMode,
    /// The look-ahead point the direction aims at, world units: the farthest chain point in
    /// sight when following the field, else the goal (the unit's own position when stopped). A
    /// cliff jumper's jump starts toward it (plan Amendment 18, A18-5).
    pub toward: SimVec2,
}

/// The answer to a query whose unit has no passable start (B-419): an embedded unit is no
/// arrived unit. It heads straight for its goal, unsnapped (the "not ready" rule of CR-§3.1),
/// and the tick counts how long it stays embedded.
fn embedded(query: &RouteQuery<'_>) -> RouteAnswer {
    let delta = query.goal - query.position;
    RouteAnswer {
        direction: delta.normalize_or_zero(),
        remaining: delta.length(),
        goal: query.goal,
        snapped: false,
        mode: RouteMode::Embedded,
        toward: query.goal,
    }
}

/// How far from its snapped point a goal its disc fits on still counts as reached exactly, world
/// units: one diagonal of the route lattice's quarter cell, rounded up.
pub const GOAL_BESIDE_SNAP: SimScalar = milli(375);

/// Why the route layer failed.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum RouteError {
    /// A field-layer error.
    #[error("route field error: {0}")]
    Field(#[from] FieldError),
    /// A player slot the layer was not built for.
    #[error("route layer has no player slot {0}")]
    UnknownPlayer(u8),
    /// A radius class the layer was not built for.
    #[error("route layer has no radius class of clearance {0}/64")]
    UnknownClass(i32),
    /// A tick would have expanded more points than its budget (an internal invariant).
    #[error("route tick used {used} points, budget {budget}")]
    BudgetExceeded {
        /// Points used.
        used: u64,
        /// The budget.
        budget: u64,
    },
}

/// Work counters (reported by tests and measurements; not simulation state).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct RouteStats {
    /// Points expanded building the graphs at load.
    pub load_points: u64,
    /// Points visited by component labelling (load and belief changes).
    pub label_visits: u64,
    /// Points expanded by graph repair jobs.
    pub maintenance_points: u64,
    /// Points expanded by goal-tile searches (orders and extensions).
    pub search_points: u64,
    /// Points expanded by corridor fields.
    pub field_points: u64,
    /// Most points expanded in one tick.
    pub worst_tick: u64,
    /// Queries answered [`RouteMode::NotReady`].
    pub not_ready: u64,
    /// Extensions applied.
    pub extensions: u64,
    /// Extensions joined by the tile walk.
    pub attached: u64,
    /// Extensions that found no tile to add.
    pub extension_failures: u64,
    /// Fields started.
    pub fields_started: u64,
    /// Belief changes applied.
    pub belief_changes: u64,
}

/// Labels and graph of one radius class for one player.
#[derive(Debug, Clone)]
struct ClassRoutes {
    components: TileComponents,
    graph: PortalGraph,
}

/// One player's belief state.
#[derive(Debug, Clone)]
struct PlayerRoutes {
    belief: BeliefPassability,
    mask: WallMask,
    walls: WallDistanceField,
    built_version: u64,
    classes: Vec<ClassRoutes>,
    /// Cached snaps: (class, component, goal point) → snapped point; cleared on a change.
    snaps: BTreeMap<(RadiusClass, u32, u32), u32>,
}

impl PlayerRoutes {
    /// Brings walls, labels and graph up to the belief, which has changed since they were built
    /// with `old_holders`: walls rebuilt, dirty tiles relabelled at once, the graph's dirty tiles
    /// queued for repair, the snaps dropped. Returns the label visits.
    fn follow_belief(
        &mut self,
        old_holders: &[HolderStamp],
        radius_classes: &RadiusClasses,
    ) -> Result<u64, RouteError> {
        let mask = self.belief.wall_mask();
        let walls = WallDistanceField::build_with_holders(
            &mask,
            self.belief.holders(),
            holder_reach(radius_classes),
        );
        let moved = changed_holders(old_holders, self.belief.holders());
        let mut label_visits = 0;
        for routes in &mut self.classes {
            let grid = routes.components.grid();
            let clearance = routes.components.class().clearance();
            let dirty_near = |pad: u32| -> Result<Vec<u32>, RouteError> {
                let mut dirty = grid.dirty_tiles(&self.mask, &mask, pad)?;
                for holder in &moved {
                    grid.add_disc_tiles(&mut dirty, holder.centre, holder.radius, pad);
                }
                Ok(dirty)
            };
            let dirty = dirty_near(pad_steps(clearance + DIRTY_SLACK))?;
            label_visits += routes.components.relabel(&walls, &dirty).point_visits;
            let dirty = dirty_near(pad_steps(clearance + FIELD_WALL_FADE + DIRTY_SLACK))?;
            routes.graph.repair(&walls, &dirty);
        }
        self.mask = mask;
        self.walls = walls;
        self.built_version = self.belief.version();
        self.snaps.clear();
        Ok(label_visits)
    }
}

/// A cached field and its pending work.
#[derive(Debug, Clone)]
enum FieldState {
    /// Waiting for its channel search.
    Search,
    /// Building or built.
    Build(Box<CorridorFieldBuilder>),
}

#[derive(Debug, Clone)]
struct FieldEntry {
    state: FieldState,
    targets: Vec<u32>,
    pending: Vec<u32>,
    tried: BTreeSet<u32>,
}

impl FieldEntry {
    /// A field waiting for its channel search; the targets are the requesting unit's start
    /// point and the group members' points, in the order `members` visits them.
    fn new(
        start: u32,
        members: impl FnOnce(&mut dyn FnMut(SimVec2)),
        lattice: FineLattice,
    ) -> Self {
        let mut targets = vec![start];
        members(&mut |m| targets.push(lattice.nearest_point(m)));
        Self {
            state: FieldState::Search,
            targets,
            pending: Vec::new(),
            tried: BTreeSet::new(),
        }
    }

    fn ready(&self) -> Option<&CorridorFieldBuilder> {
        match &self.state {
            FieldState::Build(b) if b.is_ready() => Some(b),
            _ => None,
        }
    }

    fn has_work(&self) -> bool {
        match &self.state {
            FieldState::Search => true,
            FieldState::Build(b) => !b.is_ready() || !self.pending.is_empty(),
        }
    }
}

/// The route layer of every player (module documentation).
#[derive(Debug, Clone)]
pub struct RouteLayer {
    classes: RadiusClasses,
    /// The terrain of map load and its routes: what a player without any belief starts from
    /// ([`Self::ensure_players`]).
    pristine: PlayerRoutes,
    /// The terrain walls now ([`Self::set_terrain`]).
    terrain: WallMask,
    players: Vec<PlayerRoutes>,
    // PERFORMANCE RATIONALE:
    // Why: On the first tick every player learns of its own base, and the routes that follow from
    // it took 0.07 s a player on a 96x96 map in a dev build, all in one frame.
    // What: The routes of each player's expected first belief, worked out before the match
    // (`foresee_belief`) with their label visits, and taken over if the first change gives exactly
    // that belief.
    // Trade-off: One more copy of a player's routes until its first belief change; a wrong guess
    // costs only the work spent on it.
    foreseen: BTreeMap<u8, (PlayerRoutes, u64)>,
    budget: RouteBudget,
    fields: BTreeMap<FieldKey, FieldEntry>,
    queue: Vec<FieldKey>,
    work_per_goal: BTreeMap<(u8, RadiusClass, u32), u64>,
    stats: RouteStats,
    last_tick: u64,
}

impl RouteLayer {
    /// Builds the layer for `players` player slots on `terrain` (each player's belief starts
    /// as the terrain alone) and the radius classes `classes`: walls, labels and the portal
    /// graph of every class, all at once (map load).
    ///
    /// # Errors
    /// [`RouteError::Field`] if a field cannot be built.
    pub fn new(
        terrain: &WallMask,
        classes: RadiusClasses,
        players: u8,
        budget: RouteBudget,
    ) -> Result<Self, RouteError> {
        let walls = WallDistanceField::build(terrain);
        let mut stats = RouteStats::default();
        let mut class_routes = Vec::new();
        for &class in classes.as_slice() {
            let (components, label_work) = TileComponents::build(&walls, class);
            let (graph, graph_work) = PortalGraph::build(&walls, class);
            stats.label_visits += label_work.point_visits;
            stats.load_points += graph_work.expanded;
            class_routes.push(ClassRoutes { components, graph });
        }
        let pristine = PlayerRoutes {
            belief: BeliefPassability::new(terrain.clone()),
            mask: terrain.clone(),
            walls,
            built_version: 0,
            classes: class_routes,
            snaps: BTreeMap::new(),
        };
        Ok(Self {
            classes,
            players: vec![pristine.clone(); usize::from(players)],
            pristine,
            foreseen: BTreeMap::new(),
            terrain: terrain.clone(),
            budget,
            fields: BTreeMap::new(),
            queue: Vec::new(),
            work_per_goal: BTreeMap::new(),
            stats,
            last_tick: 0,
        })
    }

    /// Adds a slot on the terrain alone for every player up to `players` the layer has none for:
    /// a player's first unit may appear, or change owner, after the layer was built. The slots
    /// are copies, so nothing is searched on that tick.
    ///
    /// # Errors
    /// A field error of a slot whose terrain has changed since the layer was built.
    pub fn ensure_players(&mut self, players: u8) -> Result<(), RouteError> {
        let present = u8::try_from(self.players.len()).unwrap_or(u8::MAX);
        for player in present..players {
            self.players.push(self.pristine.clone());
            let terrain = self.terrain.clone();
            self.update_belief(player, |belief| belief.set_terrain(&terrain))?;
        }
        Ok(())
    }

    /// Replaces the terrain walls every player knows (a mined-out resource node is gone), as a
    /// change of each belief ([`Self::update_belief`]).
    ///
    /// # Errors
    /// A field error.
    pub fn set_terrain(&mut self, terrain: WallMask) -> Result<(), RouteError> {
        self.terrain = terrain;
        for player in 0..u8::try_from(self.players.len()).unwrap_or(u8::MAX) {
            let terrain = self.terrain.clone();
            self.update_belief(player, |belief| belief.set_terrain(&terrain))?;
        }
        Ok(())
    }

    /// The work counters.
    #[must_use]
    pub const fn stats(&self) -> RouteStats {
        self.stats
    }

    /// Points expanded by the last [`Self::tick`].
    #[must_use]
    pub const fn last_tick_points(&self) -> u64 {
        self.last_tick
    }

    /// The radius classes.
    #[must_use]
    pub const fn classes(&self) -> &RadiusClasses {
        &self.classes
    }

    fn player(&self, player: u8) -> Result<&PlayerRoutes, RouteError> {
        self.players
            .get(usize::from(player))
            .ok_or(RouteError::UnknownPlayer(player))
    }

    fn class_index(&self, class: RadiusClass) -> Result<usize, RouteError> {
        self.classes
            .as_slice()
            .binary_search(&class)
            .map_err(|_| RouteError::UnknownClass(class.clearance()))
    }

    /// The player's belief.
    ///
    /// # Errors
    /// [`RouteError::UnknownPlayer`].
    pub fn belief(&self, player: u8) -> Result<&BeliefPassability, RouteError> {
        Ok(&self.player(player)?.belief)
    }

    /// The player's belief walls as a distance field (the route's view of the terrain).
    ///
    /// # Errors
    /// [`RouteError::UnknownPlayer`].
    pub fn walls(&self, player: u8) -> Result<&WallDistanceField, RouteError> {
        Ok(&self.player(player)?.walls)
    }

    /// The player's component labels for `class`.
    ///
    /// # Errors
    /// [`RouteError::UnknownPlayer`] or [`RouteError::UnknownClass`].
    pub fn components(
        &self,
        player: u8,
        class: RadiusClass,
    ) -> Result<&TileComponents, RouteError> {
        let ci = self.class_index(class)?;
        Ok(&self.player(player)?.classes[ci].components)
    }

    /// The player's portal graph for `class`.
    ///
    /// # Errors
    /// [`RouteError::UnknownPlayer`] or [`RouteError::UnknownClass`].
    pub fn graph(&self, player: u8, class: RadiusClass) -> Result<&PortalGraph, RouteError> {
        let ci = self.class_index(class)?;
        Ok(&self.player(player)?.classes[ci].graph)
    }

    /// The ready field of `(player, class, goal point)` for the current belief version, if any.
    #[must_use]
    pub fn ready_field(&self, player: u8, class: RadiusClass, goal: u32) -> Option<&CostField> {
        let version = self.player(player).ok()?.belief.version();
        let key = FieldKey {
            player,
            version,
            class,
            goal,
        };
        self.fields
            .get(&key)?
            .ready()
            .map(CorridorFieldBuilder::field)
    }

    /// The tiles of the corridor of `(player, class, goal point)` for the current version.
    #[must_use]
    pub fn corridor_tiles(&self, player: u8, class: RadiusClass, goal: u32) -> Option<usize> {
        let version = self.player(player).ok()?.belief.version();
        let key = FieldKey {
            player,
            version,
            class,
            goal,
        };
        match &self.fields.get(&key)?.state {
            FieldState::Build(b) => Some(b.tile_count()),
            FieldState::Search => None,
        }
    }

    /// Points expanded for the order `(player, class, goal point)` over its whole life: every
    /// belief version, search and extension (P-1 criterion 1's numerator).
    #[must_use]
    pub fn order_work(&self, player: u8, class: RadiusClass, goal: u32) -> u64 {
        self.work_per_goal
            .get(&(player, class, goal))
            .copied()
            .unwrap_or(0)
    }

    /// Works out ahead what [`Self::update_belief`] will do if `change` turns out to be the first
    /// change of the player's belief. Changes no answer; does nothing for a player whose belief has
    /// changed before.
    ///
    /// # Errors
    /// As [`Self::update_belief`].
    pub fn foresee_belief(
        &mut self,
        player: u8,
        change: impl FnOnce(&mut BeliefPassability),
    ) -> Result<(), RouteError> {
        let state = self.player(player)?;
        if state.belief.version() != 0 {
            return Ok(());
        }
        let mut routes = state.clone();
        change(&mut routes.belief);
        if routes.belief.version() != routes.built_version {
            let visits = routes.follow_belief(&[], &self.classes)?;
            self.foreseen.insert(player, (routes, visits));
        }
        Ok(())
    }

    /// Changes the player's belief through `change` (reveal or forget structures, set holders)
    /// and, if its version moved, applies the change: walls rebuilt, dirty tiles relabelled at
    /// once, the graph's dirty tiles queued for repair, the player's fields and snaps dropped.
    ///
    /// # Errors
    /// [`RouteError::UnknownPlayer`] or a field error.
    pub fn update_belief<R>(
        &mut self,
        player: u8,
        change: impl FnOnce(&mut BeliefPassability) -> R,
    ) -> Result<R, RouteError> {
        let slot = usize::from(player);
        let state = self
            .players
            .get_mut(slot)
            .ok_or(RouteError::UnknownPlayer(player))?;
        let old_holders = state.belief.holders().to_vec();
        let result = change(&mut state.belief);
        if state.belief.version() == state.built_version {
            return Ok(result);
        }
        // Any change discards the foresight, so one taken over started from this very state.
        let foreseen = self.foreseen.remove(&player);
        self.stats.label_visits += match foreseen {
            Some((routes, visits)) if routes.belief == state.belief => {
                *state = routes;
                visits
            }
            _ => state.follow_belief(&old_holders, &self.classes)?,
        };
        self.fields.retain(|key, _| key.player != player);
        self.queue.retain(|key| key.player != player);
        self.stats.belief_changes += 1;
        Ok(result)
    }

    /// Answers one route query (module documentation) and queues the field or extension it
    /// needs for a later [`Self::tick`].
    ///
    /// # Errors
    /// [`RouteError::UnknownPlayer`], [`RouteError::UnknownClass`].
    pub fn route(&mut self, player: u8, query: &RouteQuery<'_>) -> Result<RouteAnswer, RouteError> {
        let members = query.group.map_or(&[][..], |group| group.members);
        self.route_with_members(player, query, |push| {
            for &member in members {
                push(member);
            }
        })
    }

    /// [`Self::route`] with the group members supplied by a visitor instead of
    /// `query.group.members` (which is not read): `members` is called, at most once, only when
    /// this query starts a new field, and passes each member's position (world units) to the
    /// function it is given, in order. The answer is the one [`Self::route`] gives for a query
    /// whose members are the positions visited.
    ///
    /// # Errors
    /// As [`Self::route`].
    // PERFORMANCE RATIONALE:
    // Why: the members are the channel search's targets, read only when a field is started
    //      (a few times per order), but collecting them costs a lookup per group member, so
    //      every traveller collecting them on every tick was O(units x group size) per tick:
    //      about 9 M of the 128x128 row's 64 M instructions per tick (WP-C7c, Amendment 19 (f)).
    // What: the caller passes a visitor, which runs only inside the new field's entry.
    // Trade-off: a second entry point beside `route`, which stays the slice form for tests.
    pub fn route_with_members(
        &mut self,
        player: u8,
        query: &RouteQuery<'_>,
        members: impl FnOnce(&mut dyn FnMut(SimVec2)),
    ) -> Result<RouteAnswer, RouteError> {
        let ci = self.class_index(query.class)?;
        let slot = usize::from(player);
        let state = self
            .players
            .get_mut(slot)
            .ok_or(RouteError::UnknownPlayer(player))?;
        let labels = &state.classes[ci].components;
        let lattice = state.walls.lattice();
        let stopped = |goal: SimVec2, snapped: bool| RouteAnswer {
            direction: SimVec2::ZERO,
            remaining: SimScalar::ZERO,
            goal,
            snapped,
            mode: RouteMode::Stopped,
            toward: query.position,
        };
        let Some(start) = labels.nearest_passable_near(query.position, START_SEARCH_REACH) else {
            return Ok(embedded(query));
        };
        let component = labels.component(start);
        let snaps = &mut state.snaps;
        let goal_point = snap_into(labels, snaps, component, query.goal);
        let snap = state
            .walls
            .passage_position(goal_point, query.class.clearance());
        // The passable set is a lattice of quarter cells: a goal where the disc fits (exactly a
        // terrain radius from a wall) may have no passable point nearest to it. It is reached
        // from the snapped point beside it, so it is no snapped goal.
        let snapped = labels.component(lattice.nearest_point(query.goal)) != component
            && !(length(query.goal - snap) <= GOAL_BESIDE_SNAP
                && sphere_trace(&state.walls, snap, query.goal, query.class.clearance())
                    == Trace::Clear);
        let goal = if snapped { snap } else { query.goal };
        let delta = goal - query.position;
        let distance = delta.length();
        if distance == SimScalar::ZERO {
            return Ok(stopped(goal, snapped));
        }
        let clearance = query.class.clearance();
        let straight = RouteAnswer {
            direction: delta.normalize_or_zero(),
            remaining: distance,
            goal,
            snapped,
            mode: RouteMode::Straight,
            toward: goal,
        };
        if sphere_trace(&state.walls, query.position, goal, clearance) == Trace::Clear {
            return Ok(straight);
        }
        let field_goal = match query.group {
            Some(group) => snap_into(labels, snaps, component, group.goal),
            None => goal_point,
        };
        let version = state.belief.version();
        let key = FieldKey {
            player,
            version,
            class: query.class,
            goal: field_goal,
        };
        let entry = self.fields.entry(key).or_insert_with(|| {
            self.stats.fields_started += 1;
            self.queue.push(key);
            FieldEntry::new(start, members, lattice)
        });
        if let Some(builder) = entry.ready() {
            if let Some(remaining) = builder.field().remaining(start) {
                let aim = downhill_aim(
                    builder.field(),
                    &state.walls,
                    start,
                    query.position,
                    clearance,
                    CHAIN_CELLS,
                );
                let target = if aim.visible {
                    aim.aim
                } else {
                    state.walls.passage_position(start, clearance)
                };
                return Ok(RouteAnswer {
                    direction: (target - query.position).normalize_or_zero(),
                    remaining: remaining.max(distance),
                    goal,
                    snapped,
                    mode: RouteMode::Field,
                    toward: target,
                });
            }
            if !entry.tried.contains(&start) && !entry.pending.contains(&start) {
                entry.pending.push(start);
                if !self.queue.contains(&key) {
                    self.queue.push(key);
                }
            }
        }
        self.stats.not_ready += 1;
        Ok(RouteAnswer {
            mode: RouteMode::NotReady,
            ..straight
        })
    }

    /// Runs this tick's route work from the budget: graph repair jobs, then every queued field
    /// in request order (its channel search, its extensions, a slice of its build). Returns the
    /// points expanded.
    ///
    /// # Errors
    /// A field error, or [`RouteError::BudgetExceeded`] if the budget were ever overrun.
    pub fn tick(&mut self) -> Result<u64, RouteError> {
        let budget = match self.budget {
            RouteBudget::PointsPerTick(points) => points,
            RouteBudget::Unlimited => u64::MAX,
        };
        let mut left = budget;
        for state in &mut self.players {
            for routes in &mut state.classes {
                while !routes.graph.is_clean() && left >= TILE_POINTS {
                    let Some(points) = routes.graph.run_job(&state.walls) else {
                        break;
                    };
                    left -= u64::from(points);
                    self.stats.maintenance_points += u64::from(points);
                }
            }
        }
        let queue = self.queue.clone();
        for key in queue {
            if !self.tick_field(key, &mut left)? {
                break;
            }
        }
        let fields = &self.fields;
        self.queue
            .retain(|key| fields.get(key).is_some_and(FieldEntry::has_work));
        let used = budget - left;
        if used > budget {
            return Err(RouteError::BudgetExceeded { used, budget });
        }
        self.stats.worst_tick = self.stats.worst_tick.max(used);
        self.last_tick = used;
        Ok(used)
    }

    /// One queued field's share of the tick; returns `false` when the budget is spent.
    fn tick_field(&mut self, key: FieldKey, left: &mut u64) -> Result<bool, RouteError> {
        let ci = self.class_index(key.class)?;
        let Some(entry) = self.fields.get_mut(&key) else {
            return Ok(true);
        };
        let state = &self.players[usize::from(key.player)];
        let graph = &state.classes[ci].graph;
        let work = self
            .work_per_goal
            .entry((key.player, key.class, key.goal))
            .or_insert(0);
        if matches!(entry.state, FieldState::Search) {
            if !graph.is_clean() || *left < TILE_POINTS {
                return Ok(true);
            }
            let labels = &state.classes[ci].components;
            let channel = graph.search(&state.walls, labels, key.goal, &entry.targets)?;
            let points = u64::from(channel.expanded);
            *left -= points;
            *work += points;
            self.stats.search_points += points;
            let builder =
                CorridorFieldBuilder::new(&state.walls, key.class, key.goal, &channel.tiles)?;
            entry.state = FieldState::Build(Box::new(builder));
        }
        let FieldState::Build(builder) = &mut entry.state else {
            return Ok(true);
        };
        if !entry.pending.is_empty() && builder.is_ready() && graph.is_clean() {
            let pending = std::mem::take(&mut entry.pending);
            for (i, &point) in pending.iter().enumerate() {
                if *left < TILE_POINTS {
                    entry.pending.extend_from_slice(&pending[i..]);
                    break;
                }
                entry.tried.insert(point);
                let labels = &state.classes[ci].components;
                let ext = extension_tiles(graph, labels, &state.walls, builder, key.goal, point)?;
                *left -= ext.points;
                *work += ext.points;
                self.stats.search_points += ext.points;
                self.stats.attached += u64::from(ext.attached);
                if ext.tiles.is_empty() {
                    self.stats.extension_failures += 1;
                    continue;
                }
                builder.extend(&ext.tiles);
                self.stats.extensions += 1;
            }
        }
        if *left == 0 {
            return Ok(false);
        }
        if !builder.is_ready() {
            let points = builder.run(&state.walls, *left)?;
            *left -= points;
            *work += points;
            self.stats.field_points += points;
        }
        Ok(true)
    }
}

/// Tiles an extension adds for the unit at `point`, and the search points it spent.
struct Extension {
    tiles: Vec<u32>,
    points: u64,
    attached: bool,
}

/// The prototype's extension rule (module documentation, step 3).
fn extension_tiles(
    graph: &PortalGraph,
    labels: &TileComponents,
    walls: &WallDistanceField,
    builder: &CorridorFieldBuilder,
    goal: u32,
    point: u32,
) -> Result<Extension, RouteError> {
    let grid = graph.grid();
    let tile = grid.tile_of(point);
    if builder.contains_tile(tile) {
        let tiles = grid
            .neighbours(tile)
            .filter(|&t| !builder.contains_tile(t))
            .collect();
        return Ok(Extension {
            tiles,
            points: 0,
            attached: false,
        });
    }
    if let Some(tiles) = graph.attach(tile, |t| builder.contains_tile(t), EXTENSION_ATTACH_STEPS) {
        return Ok(Extension {
            tiles,
            points: 0,
            attached: true,
        });
    }
    let channel = graph.search(walls, labels, goal, &[point])?;
    let tiles = channel
        .tiles
        .into_iter()
        .filter(|&t| !builder.contains_tile(t))
        .collect();
    Ok(Extension {
        tiles,
        points: u64::from(channel.expanded),
        attached: false,
    })
}

/// The lattice point of `target` if it lies in `component`, else the component's point nearest
/// to it (cached per belief version in `snaps`).
fn snap_into(
    labels: &TileComponents,
    snaps: &mut BTreeMap<(RadiusClass, u32, u32), u32>,
    component: u32,
    target: SimVec2,
) -> u32 {
    let lattice = labels.grid().lattice();
    let point = lattice.nearest_point(target);
    if labels.component(point) == component {
        return point;
    }
    *snaps
        .entry((labels.class(), component, point))
        .or_insert_with(|| {
            labels
                .nearest_in_component(component, target)
                .unwrap_or(point)
        })
}

/// How far from a holder disc the belief field measures the disc exactly (B-441,
/// [`WallDistanceField::build_with_holders`]), 1/64 world units: the farthest any reader of the
/// field compares a value, which is the largest class clearance plus the cost field's wall fade,
/// with the dirty slack on top, the same reach as the graph's dirty pad.
fn holder_reach(classes: &RadiusClasses) -> i32 {
    let largest = classes
        .as_slice()
        .iter()
        .map(|c| c.clearance())
        .max()
        .unwrap_or(0);
    largest + FIELD_WALL_FADE + DIRTY_SLACK
}

/// The holders in exactly one of `old` and `new`, both sorted as
/// [`BeliefPassability::holders`] keeps them: a merge walk over the two lists.
fn changed_holders(old: &[HolderStamp], new: &[HolderStamp]) -> Vec<HolderStamp> {
    let key = |h: &HolderStamp| (h.id, h.centre.x.raw(), h.centre.y.raw(), h.radius.raw());
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::new();
    while i < old.len() || j < new.len() {
        match (old.get(i), new.get(j)) {
            (Some(a), Some(b)) if a == b => {
                i += 1;
                j += 1;
            }
            (Some(a), Some(b)) if key(a) < key(b) => {
                out.push(*a);
                i += 1;
            }
            (Some(_) | None, Some(b)) => {
                out.push(*b);
                j += 1;
            }
            (Some(a), None) => {
                out.push(*a);
                i += 1;
            }
            (None, None) => break,
        }
    }
    out
}

/// Lattice steps covering `units` (1/64 world units), rounded up.
fn pad_steps(units: i32) -> u32 {
    (units.max(0) + UNITS_PER_STEP - 1).unsigned_abs() / UNITS_PER_STEP.unsigned_abs()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn class(sixty_fourths: i64) -> Result<RadiusClass, FieldError> {
        RadiusClass::from_terrain_radius(SimScalar::from_raw(sixty_fourths << 26))
    }

    /// A 12×12-unit room (49×49 points) split by a wall at x = 6 units with a 1.5-unit gap at
    /// the north end (y 10.5 .. 12).
    fn split_room() -> Result<WallMask, FieldError> {
        let lattice = FineLattice::with_points(49, 49)?;
        let mut mask = WallMask::open(lattice);
        for y in 0..42 {
            mask.set(y * 49 + 24);
        }
        Ok(mask)
    }

    fn layer(budget: RouteBudget) -> Result<RouteLayer, RouteError> {
        let classes = RadiusClasses::from_radii([SimScalar::from_raw(24 << 26)])?;
        RouteLayer::new(&split_room()?, classes, 2, budget)
    }

    fn query(class: RadiusClass, from: (i32, i32), to: (i32, i32)) -> RouteQuery<'static> {
        RouteQuery {
            position: SimVec2::from_i32(from.0, from.1),
            class,
            goal: SimVec2::from_i32(to.0, to.1),
            group: None,
        }
    }

    #[test]
    fn changed_holders_are_the_symmetric_difference() {
        let holder = |id: u32, x: i32| HolderStamp {
            id: sim_types::EntityId(id),
            centre: SimVec2::from_i32(x, 1),
            radius: SimScalar::HALF,
        };
        let old = [holder(1, 1), holder(2, 2), holder(4, 4)];
        let new = [holder(2, 2), holder(3, 3), holder(4, 5)];
        assert_eq!(
            changed_holders(&old, &new),
            vec![holder(1, 1), holder(3, 3), holder(4, 4), holder(4, 5)]
        );
        assert_eq!(changed_holders(&old, &old), Vec::new());
        assert_eq!(changed_holders(&[], &old), old.to_vec());
        assert_eq!(changed_holders(&old, &[]), old.to_vec());
    }

    #[test]
    fn pad_steps_round_up() {
        assert_eq!(pad_steps(0), 0);
        assert_eq!(pad_steps(1), 1);
        assert_eq!(pad_steps(16), 1);
        assert_eq!(pad_steps(17), 2);
        assert_eq!(pad_steps(-5), 0);
    }

    #[test]
    fn straight_when_clear_then_not_ready_then_field() -> Result<(), RouteError> {
        let mut routes = layer(RouteBudget::Unlimited)?;
        let c = class(24)?;
        let open = routes.route(0, &query(c, (2, 2), (4, 4)))?;
        assert_eq!(open.mode, RouteMode::Straight);
        let around = query(c, (2, 2), (10, 2));
        assert_eq!(routes.route(0, &around)?.mode, RouteMode::NotReady);
        assert!(routes.tick()? > 0);
        let answer = routes.route(0, &around)?;
        assert_eq!(answer.mode, RouteMode::Field);
        // The way round leads north first, and is longer than the straight 8 units.
        assert!(answer.direction.y > SimScalar::ZERO);
        assert!(answer.remaining > SimScalar::from_i32(8));
        Ok(())
    }

    #[test]
    fn members_visitor_runs_only_when_a_field_starts_and_matches_the_slice_form(
    ) -> Result<(), RouteError> {
        let c = class(24)?;
        let members = [SimVec2::from_i32(2, 4), SimVec2::from_i32(3, 9)];
        let group = |q: RouteQuery<'static>| RouteQuery {
            group: Some(GroupGoal {
                goal: q.goal,
                members: &[],
            }),
            ..q
        };
        let mut lazy = layer(RouteBudget::Unlimited)?;
        let mut calls = 0;
        // A clear segment starts no field: the visitor is never called.
        let open = group(query(c, (2, 2), (4, 4)));
        let answer = lazy.route_with_members(0, &open, |_| calls += 1)?;
        assert_eq!(answer.mode, RouteMode::Straight);
        assert_eq!(calls, 0);
        // The first query round the wall starts the field and visits the members once; the
        // second finds the field queued and does not visit them again.
        let around = group(query(c, (2, 2), (10, 2)));
        for _ in 0..2 {
            lazy.route_with_members(0, &around, |push| {
                calls += 1;
                for &m in &members {
                    push(m);
                }
            })?;
        }
        assert_eq!(calls, 1);
        // The slice form with the same members builds the same field: same answers.
        let mut eager = layer(RouteBudget::Unlimited)?;
        let around_slice = RouteQuery {
            group: Some(GroupGoal {
                goal: around.goal,
                members: &members,
            }),
            ..around
        };
        eager.route(0, &around_slice)?;
        assert_eq!(lazy.tick()?, eager.tick()?);
        let from = query(c, (3, 9), (10, 2)).position;
        let probe = RouteQuery {
            position: from,
            ..around_slice
        };
        let lazy_probe = RouteQuery {
            position: from,
            ..around
        };
        assert_eq!(
            lazy.route_with_members(0, &lazy_probe, |_| {})?,
            eager.route(0, &probe)?
        );
        Ok(())
    }

    /// A foresight that comes true gives the routes the change itself gives, and one that does not
    /// is dropped.
    #[test]
    fn a_foreseen_belief_changes_no_routes() -> Result<(), RouteError> {
        let holder = |x: i32| HolderStamp {
            id: sim_types::EntityId(1),
            centre: SimVec2::new(SimScalar::from_i32(x), SimScalar::from_i32(6)),
            radius: SimScalar::ONE,
        };
        for happens in [5, 8] {
            let mut plain = layer(RouteBudget::Unlimited)?;
            let mut ahead = layer(RouteBudget::Unlimited)?;
            ahead.foresee_belief(0, |belief| {
                belief.set_holders([holder(5)]);
            })?;
            assert_eq!(ahead.belief(0)?.version(), 0, "nothing is known yet");
            for routes in [&mut plain, &mut ahead] {
                routes.update_belief(0, |belief| {
                    belief.set_holders([holder(happens)]);
                })?;
                routes.tick()?;
            }
            assert!(ahead.foreseen.is_empty());
            assert_eq!(format!("{plain:?}"), format!("{ahead:?}"));
        }
        Ok(())
    }

    #[test]
    fn unknown_slots_and_classes_are_errors() -> Result<(), RouteError> {
        let mut routes = layer(RouteBudget::Unlimited)?;
        let q = query(class(24)?, (2, 2), (4, 4));
        assert_eq!(routes.route(2, &q), Err(RouteError::UnknownPlayer(2)));
        let q = query(class(32)?, (2, 2), (4, 4));
        assert_eq!(routes.route(0, &q), Err(RouteError::UnknownClass(32)));
        Ok(())
    }
}
