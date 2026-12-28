//! The walk evaluator: one synchronous evaluation of an effect node and everything under it
//! that runs at once (plan `2026-11-10-spellcaster-mechanics` D-15, D-16, D-18).
//!
//! A walk is depth-first and pre-order: a node acts when it is entered, then its children run
//! in authored order, each child's synchronous subtree finishing before the next sibling
//! starts. The evaluator is iterative over a fixed stack of [`MAX_EFFECT_DEPTH`] frames on the
//! native stack; catalog validation guarantees no walk is deeper. A `Search` gathers its
//! candidates into the world's one reused search buffer, which suffices because no search
//! runs inside another search's walk (D-17).
//!
//! A `LaunchMissile` aimed at a unit shows its caster to that unit's owner as its `visibility`
//! says, when it is launched; one aimed at a point is aimed at no unit and shows nothing (plan
//! `2026-11-27-launch-and-spell-visibility` D-2, Q0128 2(a)). A `Damage` node's own visibility
//! is applied by [`SimWorld::apply_spell_damage`].
//!
//! An `EnumPassengers` node gathers the live passengers of its target carrier, in boarding
//! order, into the world's one reused passenger buffer (no enumeration runs inside another's
//! walk, catalog rule) and runs its child on each; that child alone may act on a hidden unit
//! (plan `2026-12-09-bunker-garrison` D-8, 5.0.14 `CEffectEnumTransport`).

use super::filter::{cargo_target, passes_filter, passes_filter_on_cargo, unit_target};
use super::state::{ActiveMissile, ActivePersistent, ActiveStatus, Displacement, PersistentAnchor};
use crate::catalog::{EffectNode, MissileFlight, SpellCatalog, MAX_EFFECT_DEPTH};
use crate::combat_resolution::AttackCause;
use crate::weapon_timing::SimulationDiagnostic;
use crate::SimWorld;
use sim_types::{
    AttackVisibility, EffectAnchor, EffectContext, EffectId, EffectTarget, EffectUnit, EntityId,
    SimScalar, SimVec2, Tick,
};

/// What an entered node acts on.
#[derive(Copy, Clone)]
enum NodeTarget {
    /// A point context.
    Point,
    /// A unit, admitted by the node's validator.
    Unit(EntityId),
}

/// One level of the walk stack.
#[derive(Copy, Clone)]
struct Frame {
    /// The node whose children are being run.
    node: EffectId,
    /// The context the children inherit or derive from.
    context: EffectContext,
    /// The next child (set index, search cursor, or 0/1 for a single child).
    next: u16,
    /// A search's centre, a persistent's anchor point: the source point of child contexts.
    point: SimVec2,
}

impl Frame {
    const fn new(node: EffectId, context: EffectContext, point: SimVec2) -> Self {
        Self {
            node,
            context,
            next: 0,
            point,
        }
    }
}

impl SimWorld {
    /// Runs one walk from `root` with `context`.
    ///
    /// Allocation-free once the world's buffers are warm: the stack is a fixed array and the
    /// search buffer is reused.
    pub(crate) fn run_effect_walk(&mut self, root: EffectId, context: EffectContext) {
        let spells = self.catalog.spells_handle();
        let mut stack = [Frame::new(root, context, SimVec2::ZERO); MAX_EFFECT_DEPTH];
        let mut len = 0_usize;
        if let Some(frame) = self.enter_node(&spells, root, context, false) {
            stack[0] = frame;
            len = 1;
        }
        while len > 0 {
            let parent = stack[len - 1].node;
            let Some((child, child_context)) = self.next_child(&spells, &mut stack[len - 1]) else {
                len -= 1;
                continue;
            };
            let on_cargo = spells
                .node(parent)
                .is_some_and(|node| matches!(node.kind, EffectNode::EnumPassengers { .. }));
            let Some(frame) = self.enter_node(&spells, child, child_context, on_cargo) else {
                continue;
            };
            if len == MAX_EFFECT_DEPTH {
                self.tick_diagnostics
                    .push(SimulationDiagnostic::EffectWalkTooDeep {
                        tick: Tick(self.current_tick),
                        node: child,
                    });
                continue;
            }
            stack[len] = frame;
            len += 1;
        }
    }

    /// The next child of `frame` to run, with its context, advancing the frame's cursor.
    fn next_child(
        &self,
        spells: &SpellCatalog,
        frame: &mut Frame,
    ) -> Option<(EffectId, EffectContext)> {
        let node = spells.node(frame.node)?;
        let index = frame.next;
        frame.next = frame.next.saturating_add(1);
        match node.kind {
            EffectNode::Set { first, len } => {
                let index = u8::try_from(index).ok().filter(|i| *i < len)?;
                Some((spells.set_child(first, index)?, frame.context))
            }
            EffectNode::Search { child, .. } => {
                let (_, found) = *self.effect_scratch.search.get(usize::from(index))?;
                let context = frame
                    .context
                    .retarget(EffectTarget::Unit(found), frame.point);
                Some((child, context))
            }
            EffectNode::EnumPassengers { child } => {
                let found = *self.effect_scratch.passengers.get(usize::from(index))?;
                let context = frame
                    .context
                    .retarget(EffectTarget::Unit(found), frame.point);
                Some((child, context))
            }
            EffectNode::Persistent { initial, .. } => {
                (index == 0).then_some(())?;
                Some((initial?, frame.context))
            }
            EffectNode::ApplyStatus { status, .. } => {
                (index == 0).then_some(())?;
                Some((spells.status(status)?.initial_effect?, frame.context))
            }
            EffectNode::LaunchMissile { .. }
            | EffectNode::Damage { .. }
            | EffectNode::RemoveStatus { .. }
            | EffectNode::ModifyVitals { .. }
            | EffectNode::CancelOrders { .. }
            | EffectNode::QueueLarvaInject { .. }
            | EffectNode::Teleport { .. }
            | EffectNode::Displace { .. } => None,
        }
    }

    /// The point a node acting on `context` is at: the point target, or the unit's position.
    pub(crate) fn effect_point(&self, context: &EffectContext) -> Option<SimVec2> {
        match context.target {
            EffectTarget::Point(point) => Some(point),
            EffectTarget::Unit(id) => unit_target(&self.entities, id).map(|unit| unit.position),
        }
    }

    /// Enters `id`: checks its target and validator, performs its action, and returns the
    /// frame that runs its children, if it has any to run. `on_cargo` is true for the child of
    /// an `EnumPassengers` node, whose target is a passenger: it is then exempt from the hidden
    /// test (plan `2026-12-09-bunker-garrison` D-8).
    fn enter_node(
        &mut self,
        spells: &SpellCatalog,
        id: EffectId,
        context: EffectContext,
        on_cargo: bool,
    ) -> Option<Frame> {
        self.effect_scratch.visits = self.effect_scratch.visits.wrapping_add(1);
        let node = spells.node(id)?;
        let unit = match self.admitted_target(&node, &context, on_cargo)? {
            NodeTarget::Point => None,
            NodeTarget::Unit(unit) => Some(unit),
        };
        match node.kind {
            EffectNode::Set { .. } => Some(Frame::new(id, context, context.source_point)),
            EffectNode::Search { .. } => self.enter_search(spells, id, node.kind, context),
            EffectNode::EnumPassengers { .. } => self.enter_enumeration(id, unit?, context),
            EffectNode::Persistent { anchor, .. } => self.create_persistent(id, anchor, context),
            EffectNode::LaunchMissile { to, visibility, .. } => {
                self.launch_missile(id, to, visibility, context);
                None
            }
            EffectNode::Damage {
                amount,
                attribute_bonus,
                responses,
                visibility,
            } => {
                self.apply_spell_damage(
                    unit?,
                    amount,
                    &attribute_bonus,
                    responses,
                    visibility,
                    &context,
                );
                None
            }
            EffectNode::ApplyStatus {
                status,
                unit: which,
            } => {
                let (bearer, context) = self.status_bearer(which, unit, context)?;
                let first = self.apply_status(spells, bearer, status, context)?;
                first.then(|| Frame::new(id, context, context.source_point))
            }
            EffectNode::RemoveStatus {
                status,
                unit: which,
            } => {
                let (unit, _) = self.status_bearer(which, unit, context)?;
                if let Ok(index) = self.effects.find_status(unit, status) {
                    self.effects.statuses.remove(index);
                    self.refresh_status_modifiers(unit);
                }
                None
            }
            EffectNode::ModifyVitals {
                life,
                shields,
                energy,
            } => {
                self.modify_vitals(unit?, [life, shields, energy]);
                None
            }
            EffectNode::CancelOrders {
                force_unburrow,
                stop_channel,
                restore_plane,
            } => {
                self.cancel_orders_by_effect(unit?, force_unburrow, stop_channel, restore_plane);
                None
            }
            EffectNode::QueueLarvaInject {
                count,
                delay_ticks,
                stack_gap_ticks,
            } => {
                self.queue_larva_inject(unit?, count, delay_ticks, stack_gap_ticks);
                None
            }
            EffectNode::Displace { .. } => {
                self.start_displacement(id, unit?, context);
                None
            }
            EffectNode::Teleport {
                unit: which,
                placement_range,
                spawn_range,
            } => {
                let (moved, _) = self.status_bearer(which, unit, context)?;
                self.teleport_by_effect(moved, &context, (placement_range, spawn_range));
                None
            }
        }
    }

    /// What `node` acts on, checked: the point of a point context, or a unit target that may be
    /// acted on now and passes the node's validator; `None` when the node does not run.
    /// `on_cargo` admits a passenger (the child of an `EnumPassengers`).
    fn admitted_target(
        &self,
        node: &crate::catalog::FlatNode,
        context: &EffectContext,
        on_cargo: bool,
    ) -> Option<NodeTarget> {
        let target = |unit| {
            if on_cargo {
                cargo_target(&self.entities, unit)
            } else {
                unit_target(&self.entities, unit)
            }
        };
        let unit = match context.target {
            EffectTarget::Unit(unit) => {
                target(unit)?;
                Some(unit)
            }
            EffectTarget::Point(_) => None,
        };
        if let Some(filter) = node.require {
            let entity = target(unit?)?;
            let passes = if on_cargo {
                passes_filter_on_cargo
            } else {
                passes_filter
            };
            if !passes(
                filter,
                context,
                entity,
                (&self.catalog, &self.effects, &self.entities),
            ) {
                return None;
            }
        }
        Some(unit.map_or(NodeTarget::Point, NodeTarget::Unit))
    }

    /// Enters the `Search` node `id` of `kind`: ends the barriers it breaks, gathers the units it
    /// finds and returns the frame that runs the child on each.
    fn enter_search(
        &mut self,
        spells: &SpellCatalog,
        id: EffectId,
        kind: EffectNode,
        context: EffectContext,
    ) -> Option<Frame> {
        let EffectNode::Search {
            radius,
            extend_by_unit_radius,
            filter,
            max_count,
            breaks_barriers,
            ..
        } = kind
        else {
            return None;
        };
        let centre = self.effect_point(&context)?;
        if breaks_barriers {
            self.break_barriers(spells, centre, radius);
        }
        let reach = (radius, extend_by_unit_radius);
        self.gather_search(centre, reach, filter, max_count, &context);
        Some(Frame::new(id, context, centre))
    }

    /// Enters an `EnumPassengers` node `id` on `carrier`: gathers its live passengers in
    /// boarding order into the passenger buffer and returns the frame that runs the child on
    /// each, with the carrier's position as the children's source point.
    fn enter_enumeration(
        &mut self,
        id: EffectId,
        carrier: EntityId,
        context: EffectContext,
    ) -> Option<Frame> {
        let at = unit_target(&self.entities, carrier)?.position;
        let mut passengers = std::mem::take(&mut self.effect_scratch.passengers);
        self.collect_passengers_in_load_order(carrier, &mut passengers);
        self.effect_scratch.passengers = passengers;
        Some(Frame::new(id, context, at))
    }

    /// Starts the flight of `unit` by the `Displace` node `id` to the context's origin, unless
    /// it is already flying (D-8).
    fn start_displacement(&mut self, id: EffectId, unit: EntityId, context: EffectContext) {
        let Some(entity) = self.entities.get_mut(&unit) else {
            return;
        };
        if entity.displacement.is_none() {
            // A displacement ends a cliff jump where the unit stands, then flies it as any unit
            // (plan `2026-12-10-cliff-walkers-and-jumpers` Amendment 1 C-4).
            entity.end_cliff_jump();
            entity.displacement = Some(Displacement {
                node: id,
                context,
                from: entity.position,
                to: context.origin,
                start_tick: Tick(self.current_tick),
            });
            entity.velocity = SimVec2::ZERO;
        }
    }

    // PERFORMANCE RATIONALE:
    // Why: a storm searches every ~10 ticks and a walk must not allocate (D-18).
    // What: candidates are written into one reused world buffer and sorted in place; the scan
    // walks the entity map in id order with an integer distance test before any square root.
    // Trade-off: a linear scan of all entities instead of the spatial grid, whose buckets are
    // rebuilt only in target acquisition (phase 4) and are stale in phases 1 and 2; at 400
    // entities a scan costs a few microseconds and is exact.
    /// Fills the search buffer with the units within `radius` of `centre` that pass `filter`,
    /// sorted by `(distance², EntityId)` and cut to `max_count`. The distance is to a unit's
    /// centre, or to its edge when `to_edge` is set.
    fn gather_search(
        &mut self,
        centre: SimVec2,
        (radius, to_edge): (SimScalar, bool),
        filter: crate::catalog::ResolvedFilter,
        max_count: Option<u16>,
        context: &EffectContext,
    ) {
        let buffer = &mut self.effect_scratch.search;
        buffer.clear();
        for (id, entity) in &self.entities {
            let reach = if to_edge {
                let body = self
                    .catalog
                    .get(entity.unit_type_id)
                    .map_or(SimScalar::ZERO, |arch| arch.collision_radius);
                radius.saturating_add(body)
            } else {
                radius
            };
            let reach = i128::from(reach.raw());
            if !crate::movement::math::within_distance(centre, entity.position, reach) {
                continue;
            }
            if !passes_filter(
                filter,
                context,
                entity,
                (&self.catalog, &self.effects, &self.entities),
            ) {
                continue;
            }
            buffer.push((centre.distance_sq(entity.position), *id));
        }
        buffer.sort_unstable();
        if let Some(max) = max_count {
            buffer.truncate(usize::from(max));
        }
    }

    /// Ends every barrier whose disc touches the disc of `radius` round `centre`: it counts as run
    /// out, so the persistents' own step removes it, on this tick or the next. Removing it here would
    /// move the list under that step, which may be what runs this walk.
    fn break_barriers(&mut self, spells: &SpellCatalog, centre: SimVec2, radius: SimScalar) {
        for persistent in &mut self.effects.persistents {
            let PersistentAnchor::Point(point) = persistent.anchor else {
                continue;
            };
            let Some(EffectNode::Persistent {
                barrier: Some(barrier),
                count,
                ..
            }) = spells.node(persistent.node).map(|node| node.kind)
            else {
                continue;
            };
            let reach = i128::from(radius.saturating_add(barrier.radius).raw());
            if crate::movement::math::within_distance(centre, point, reach) {
                persistent.pulses_done = count;
            }
        }
    }

    /// Creates a persistent instance; returns the frame that runs its `initial` node.
    fn create_persistent(
        &mut self,
        id: EffectId,
        anchor: EffectAnchor,
        context: EffectContext,
    ) -> Option<Frame> {
        let (anchor, child_context) = match anchor {
            EffectAnchor::TargetPoint => {
                let point = self.effect_point(&context)?;
                (
                    PersistentAnchor::Point(point),
                    context.retarget(EffectTarget::Point(point), point),
                )
            }
            EffectAnchor::TargetUnit => {
                let EffectTarget::Unit(unit) = context.target else {
                    return None;
                };
                let position = unit_target(&self.entities, unit)?.position;
                (
                    PersistentAnchor::Unit(unit),
                    context.retarget(EffectTarget::Unit(unit), position),
                )
            }
        };
        let instance = self.effects.next_persistent_id;
        self.effects.next_persistent_id = instance.wrapping_add(1);
        self.effects.persistents.push(ActivePersistent {
            id: instance,
            node: id,
            context,
            anchor,
            created_tick: Tick(self.current_tick),
            pulses_done: 0,
        });
        Some(Frame::new(id, child_context, child_context.source_point))
    }

    /// Launches a missile from the caster (or the source point, if the caster is gone). A missile
    /// aimed at a unit then shows the caster to that unit's owner as `visibility` says (plan
    /// `2026-11-27-launch-and-spell-visibility` D-2).
    fn launch_missile(
        &mut self,
        id: EffectId,
        to: EffectAnchor,
        visibility: AttackVisibility,
        context: EffectContext,
    ) {
        let target = match (to, context.target) {
            (EffectAnchor::TargetUnit, EffectTarget::Unit(unit)) => EffectTarget::Unit(unit),
            (EffectAnchor::TargetPoint, _) => match self.effect_point(&context) {
                Some(point) => EffectTarget::Point(point),
                None => return,
            },
            (EffectAnchor::TargetUnit, EffectTarget::Point(_)) => return,
        };
        let position = context
            .caster
            .and_then(|caster| unit_target(&self.entities, caster))
            .map_or(context.source_point, |caster| caster.position);
        // A phased missile starts at its first phase's speed, at rest when it sets none (plan
        // `2026-12-13-sc2-ability-mode-and-slop-gaps` D-8, B-52's rule); a constant one reads
        // its node's speed and carries zero.
        let spells = self.catalog.spells();
        let speed = match spells.node(id).map(|node| node.kind) {
            Some(EffectNode::LaunchMissile {
                flight: MissileFlight::Phased(mover),
                ..
            }) => spells.mover(mover).map_or(
                SimScalar::ZERO,
                crate::combat_resolution::missile_flight::launch_speed,
            ),
            _ => SimScalar::ZERO,
        };
        let instance = self.effects.next_missile_id;
        self.effects.next_missile_id = instance.wrapping_add(1);
        self.effects.missiles.push(ActiveMissile {
            id: instance,
            node: id,
            context,
            position,
            target,
            speed,
            flown: SimScalar::ZERO,
            phase: 0,
        });
        if let EffectTarget::Unit(unit) = target {
            self.record_attack_presentation(AttackCause::spell(visibility, &context), unit);
        }
    }

    /// The unit a status node acts on and the context its status keeps (plan
    /// `2026-12-08-control-spells` D-2): the context's target unit, or its caster with the
    /// context retargeted to the caster at the caster's position. `None` when that unit may not
    /// be acted on (gone, dead or hidden) or the node is reached with a point.
    fn status_bearer(
        &self,
        which: EffectUnit,
        target: Option<EntityId>,
        context: EffectContext,
    ) -> Option<(EntityId, EffectContext)> {
        match which {
            EffectUnit::Target => Some((target?, context)),
            EffectUnit::Caster => {
                let caster = context.caster?;
                let position = unit_target(&self.entities, caster)?.position;
                Some((
                    caster,
                    context.retarget(EffectTarget::Unit(caster), position),
                ))
            }
        }
    }

    /// Applies `status` to `unit` (D-5): inserts it, or refreshes its duration keeping its
    /// phase and first context. Returns whether it was inserted (its initial effect then
    /// runs), or `None` if the status is unknown.
    fn apply_status(
        &mut self,
        spells: &SpellCatalog,
        unit: EntityId,
        status: sim_types::StatusId,
        context: EffectContext,
    ) -> Option<bool> {
        let duration = spells.status(status)?.spec.duration_ticks;
        let now = self.current_tick;
        match self.effects.find_status(unit, status) {
            Ok(index) => {
                let entry = &mut self.effects.statuses[index];
                let elapsed = SimScalar::from_num(now.wrapping_sub(entry.applied_tick.0));
                entry.expires_at = elapsed.saturating_add(duration);
                Some(false)
            }
            Err(index) => {
                self.effects.statuses.insert(
                    index,
                    ActiveStatus {
                        entity: unit,
                        status,
                        applied_tick: Tick(now),
                        expires_at: duration,
                        pulses_done: 0,
                        context: context.retarget(EffectTarget::Unit(unit), context.source_point),
                    },
                );
                self.refresh_status_modifiers(unit);
                Some(true)
            }
        }
    }
}
