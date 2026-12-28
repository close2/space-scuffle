//! Interning and flattening of the authored spell tables into the arena (plan D-18).
//!
//! Statuses take ids in name order. Named effect nodes take ids in name order, a named node
//! that is only a `Use` alias takes none and resolves to its target, and inline nodes follow,
//! depth-first pre-order under their named parent. Every per-node value bound of D-17 is
//! checked here, where the authored label is at hand; graph rules are in `checks`. A damage or
//! missile node keeps its authored visibility, a visible one revealing for at least a tick.

use super::{
    attribute_flags, min_missile_speed, BarrierSpec, CatalogError, EffectNode, FlatNode,
    MissileFlight, ResolvedFilter, ResolvedStatus, SpellCatalog, StatusList, MAX_EFFECT_NODES,
    MAX_FLIGHT_TICKS, MAX_MISSILE_SPEED, MAX_PERSISTENT_COUNT, MAX_SEARCH_COUNT, MAX_SEARCH_RADIUS,
    MAX_SET_CHILDREN,
};
use sim_types::{
    AttackVisibility, AttributeBonuses, BarrierDef, DamageDef, EffectAnchor, EffectDef, EffectId,
    EffectNodeDef, LaunchMissileDef, MissileMover, MissilePhase, ModifyVitalsDef, PersistentDef,
    PhaseEnd, RevealDef, SearchDef, SetDef, SimScalar, StatusId, StatusSpec, TargetFilter,
    TargetPlane, VitalChange, MAX_FILTER_STATUSES,
};
use std::collections::{BTreeMap, BTreeSet};

/// Builds the arena from parsed definitions, checking keys, duplicates and value bounds.
pub(super) fn flatten(
    statuses: Vec<StatusSpec>,
    effects: Vec<EffectDef>,
) -> Result<SpellCatalog, CatalogError> {
    let status_by_name = intern_statuses(&statuses)?;
    let mut named: BTreeMap<String, EffectNodeDef> = BTreeMap::new();
    for def in effects {
        if named.contains_key(&def.name) {
            return Err(CatalogError::DuplicateEffect { name: def.name });
        }
        named.insert(def.name, def.node);
    }
    let mut builder = Builder {
        status_by_name,
        innate_only: statuses
            .iter()
            .filter(|spec| spec.innate_only)
            .map(|spec| spec.name.clone())
            .collect(),
        nodes: Vec::new(),
        children: Vec::new(),
        labels: Vec::new(),
        by_name: BTreeMap::new(),
        movers: Vec::new(),
    };
    for (name, node) in &named {
        if !matches!(node, EffectNodeDef::Use(_)) {
            let id = builder.allocate(name.clone())?;
            builder.by_name.insert(name.clone(), id);
        }
    }
    for name in named.keys() {
        let id = resolve_alias(&named, &builder.by_name, name)?;
        builder.by_name.insert(name.clone(), id);
    }
    for (name, node) in &named {
        if matches!(node, EffectNodeDef::Use(_)) {
            continue;
        }
        let id = builder.by_name[name];
        let mut counter = 0_usize;
        builder.fill(node, id, name, &mut counter)?;
    }
    let mut sorted: Vec<StatusSpec> = statuses;
    sorted.sort_by(|a, b| a.name.cmp(&b.name));
    let statuses = sorted
        .into_iter()
        .map(|spec| resolve_status(spec, &builder.by_name))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(SpellCatalog {
        facts: vec![super::EffectFacts::default(); builder.nodes.len()],
        nodes: builder
            .nodes
            .into_iter()
            .map(|node| node.unwrap_or(PLACEHOLDER))
            .collect(),
        children: builder.children,
        labels: builder.labels,
        by_name: builder.by_name,
        statuses,
        status_by_name: builder.status_by_name,
        movers: builder.movers,
    })
}

/// Never left in a built catalog: every allocated slot is filled before `flatten` returns.
const PLACEHOLDER: FlatNode = FlatNode {
    kind: EffectNode::CancelOrders {
        force_unburrow: false,
        stop_channel: false,
        restore_plane: false,
    },
    require: None,
};

fn intern_statuses(statuses: &[StatusSpec]) -> Result<BTreeMap<String, StatusId>, CatalogError> {
    let mut names: Vec<&str> = statuses.iter().map(|s| s.name.as_str()).collect();
    names.sort_unstable();
    for pair in names.windows(2) {
        if pair[0] == pair[1] {
            return Err(CatalogError::DuplicateStatus {
                name: pair[0].to_owned(),
            });
        }
    }
    let mut map = BTreeMap::new();
    for (index, name) in names.into_iter().enumerate() {
        let id = u16::try_from(index).map_err(|_| CatalogError::TooManyEffectNodes)?;
        map.insert(name.to_owned(), StatusId(id));
    }
    Ok(map)
}

/// Follows a chain of `Use` aliases from `name` to a node with an id.
fn resolve_alias(
    named: &BTreeMap<String, EffectNodeDef>,
    ids: &BTreeMap<String, EffectId>,
    name: &str,
) -> Result<EffectId, CatalogError> {
    let mut path = vec![name.to_owned()];
    let mut current = name;
    loop {
        if let Some(id) = ids.get(current) {
            return Ok(*id);
        }
        let Some(EffectNodeDef::Use(next)) = named.get(current) else {
            return Err(CatalogError::UnknownEffect {
                name: current.to_owned(),
                referenced_by: path.last().cloned().unwrap_or_default(),
            });
        };
        if !named.contains_key(next.as_str()) {
            return Err(CatalogError::UnknownEffect {
                name: next.clone(),
                referenced_by: current.to_owned(),
            });
        }
        if path.iter().any(|seen| seen == next) {
            path.push(next.clone());
            return Err(CatalogError::EffectCycle { path });
        }
        path.push(next.clone());
        current = next;
    }
}

fn resolve_status(
    spec: StatusSpec,
    by_name: &BTreeMap<String, EffectId>,
) -> Result<ResolvedStatus, CatalogError> {
    let invalid = |reason| CatalogError::InvalidStatus {
        status: spec.name.clone(),
        reason,
    };
    if spec.duration_ticks <= SimScalar::ZERO {
        return Err(invalid("duration_ticks must be positive"));
    }
    // A factor above 1 speeds the unit up (5.0.14 `MoveSpeedMultiplier` 2 of Lunge; plan
    // `2026-11-05-sc2-deviation-fixes` Amendment 31, D-31-5).
    if spec.move_speed_factor < SimScalar::ZERO {
        return Err(invalid("move_speed_factor must not be negative"));
    }
    // Plan `2026-12-08-control-spells` D-8: a strike is scaled, never turned into healing.
    if spec.air_weapon_damage_factor < SimScalar::ZERO {
        return Err(invalid("air_weapon_damage_factor must not be negative"));
    }
    if spec.production_rate_factor < SimScalar::ZERO {
        return Err(invalid("production_rate_factor must not be negative"));
    }
    if spec.range_floor < SimScalar::ZERO {
        return Err(invalid("range_floor must not be negative"));
    }
    // Plan `2026-12-08-control-spells` D-6: a lift is drawn over positive times to a positive
    // height.
    if spec.lift.is_some_and(|lift| {
        lift.height <= SimScalar::ZERO
            || lift.rise_ticks <= SimScalar::ZERO
            || lift.fall_ticks <= SimScalar::ZERO
    }) {
        return Err(invalid(
            "a lift needs a positive height, rise_ticks and fall_ticks",
        ));
    }
    // Plan `2026-12-08-control-spells` D-7: a control transfer lasts only while its channel
    // does, so its return is never left to a duration alone.
    if spec.transfers_control && !spec.channelled {
        return Err(invalid(
            "a status that transfers control must be channelled",
        ));
    }
    // D-9: an innate status only marks its bearer for filters; it changes nothing itself.
    if spec.innate_only && !is_mark_only(&spec) {
        return Err(invalid(
            "an innate_only status has no modifier, effect, pulse, lift or presentation",
        ));
    }
    match (spec.period_ticks, &spec.periodic_effect) {
        (Some(period), Some(_)) if period < SimScalar::ONE => {
            return Err(CatalogError::InvalidPeriod {
                definition: spec.name.clone(),
                reason: "period_ticks must be at least 1",
            })
        }
        (Some(_), None) | (None, Some(_)) => {
            return Err(CatalogError::InvalidPeriod {
                definition: spec.name.clone(),
                reason: "period_ticks is set exactly when periodic_effect is",
            })
        }
        _ => {}
    }
    let lookup = |key: &Option<String>| {
        key.as_ref()
            .map(|name| {
                by_name
                    .get(name)
                    .copied()
                    .ok_or_else(|| CatalogError::UnknownEffect {
                        name: name.clone(),
                        referenced_by: spec.name.clone(),
                    })
            })
            .transpose()
    };
    let initial_effect = lookup(&spec.initial_effect)?;
    let periodic_effect = lookup(&spec.periodic_effect)?;
    let expire_effect = lookup(&spec.expire_effect)?;
    Ok(ResolvedStatus {
        spec,
        initial_effect,
        periodic_effect,
        expire_effect,
    })
}

/// Whether `spec` changes nothing about its bearer: every field as an omitted field reads,
/// apart from its name, its duration and `innate_only` (plan `2026-12-08-control-spells` D-9).
fn is_mark_only(spec: &StatusSpec) -> bool {
    *spec
        == StatusSpec {
            innate_only: true,
            ..StatusSpec::neutral(spec.name.clone(), spec.duration_ticks)
        }
}

/// The weapon missile's phase rules for a spell missile's `phases` (plan
/// `2026-12-13-sc2-ability-mode-and-slop-gaps` D-8): one to four phases; each top speed positive
/// and at most 16 per tick, each acceleration and start speed not negative, a start speed not
/// above its top speed; every phase but the last ends, after a positive path, and the last does
/// not; no throw and no turn rate, since a spell missile homes. The broken rule, if any.
fn check_missile_phases(phases: &[MissilePhase]) -> Result<(), &'static str> {
    if phases.is_empty() || phases.len() > MAX_SPELL_MISSILE_PHASES {
        return Err("one to four phases");
    }
    let top = SimScalar::from_i32(MAX_MISSILE_SPEED);
    for (index, phase) in phases.iter().enumerate() {
        if phase.max_speed <= SimScalar::ZERO || phase.max_speed > top {
            return Err("each max_speed is above 0 and at most 16 per tick");
        }
        if phase.acceleration < SimScalar::ZERO {
            return Err("each acceleration is not negative");
        }
        if phase
            .speed
            .is_some_and(|speed| speed < SimScalar::ZERO || speed > phase.max_speed)
        {
            return Err("each speed is between 0 and its max_speed");
        }
        if phase.throw.is_some() || phase.turn_rate.is_some() {
            return Err("a spell missile homes: no throw and no turn rate");
        }
        let last = index + 1 == phases.len();
        match (phase.ends, last) {
            (None, false) => return Err("every phase but the last ends"),
            (Some(_), true) => return Err("the last phase does not end"),
            (Some(PhaseEnd::Flown(at) | PhaseEnd::Remaining(at)), false)
                if at <= SimScalar::ZERO =>
            {
                return Err("a phase ends after a positive distance");
            }
            _ => {}
        }
    }
    Ok(())
}

/// The most phases of a spell missile's mover, as of a weapon missile's.
const MAX_SPELL_MISSILE_PHASES: usize = 4;

struct Builder {
    status_by_name: BTreeMap<String, StatusId>,
    /// The names of the `innate_only` statuses (plan `2026-12-08-control-spells` D-9).
    innate_only: BTreeSet<String>,
    nodes: Vec<Option<FlatNode>>,
    children: Vec<EffectId>,
    labels: Vec<String>,
    by_name: BTreeMap<String, EffectId>,
    /// The movers of the phased spell missiles, in fill order.
    movers: Vec<MissileMover>,
}

impl Builder {
    /// The flight of `missile`, labelled `label`: its constant speed, `0.01..=16` world units per
    /// tick, or its phases, checked by [`check_missile_phases`] and added to the movers (plan
    /// `2026-12-13-sc2-ability-mode-and-slop-gaps` D-8). Exactly one of the two is set.
    fn missile_flight(
        &mut self,
        missile: &LaunchMissileDef,
        label: &str,
    ) -> Result<MissileFlight, CatalogError> {
        match (missile.speed, &missile.phases) {
            (Some(speed), None) => {
                if speed < min_missile_speed() || speed > SimScalar::from_i32(MAX_MISSILE_SPEED) {
                    return Err(CatalogError::InvalidMissileSpeed {
                        effect: label.to_owned(),
                    });
                }
                Ok(MissileFlight::Constant(speed))
            }
            (None, Some(phases)) => {
                check_missile_phases(phases).map_err(|reason| {
                    CatalogError::InvalidMissilePhases {
                        effect: label.to_owned(),
                        reason,
                    }
                })?;
                let index = u16::try_from(self.movers.len())
                    .map_err(|_| CatalogError::TooManyEffectNodes)?;
                self.movers.push(MissileMover {
                    up_to_range: None,
                    phases: phases.clone(),
                });
                Ok(MissileFlight::Phased(index))
            }
            _ => Err(CatalogError::InvalidMissilePhases {
                effect: label.to_owned(),
                reason: "set exactly one of speed and phases",
            }),
        }
    }

    fn allocate(&mut self, label: String) -> Result<EffectId, CatalogError> {
        if self.nodes.len() >= MAX_EFFECT_NODES {
            return Err(CatalogError::TooManyEffectNodes);
        }
        let id = u16::try_from(self.nodes.len()).map_err(|_| CatalogError::TooManyEffectNodes)?;
        self.nodes.push(None);
        self.labels.push(label);
        Ok(EffectId(id))
    }

    /// The id of a child: a resolved name for `Use`, else a fresh inline node filled at once
    /// (pre-order).
    fn child(
        &mut self,
        def: &EffectNodeDef,
        root: &str,
        counter: &mut usize,
    ) -> Result<EffectId, CatalogError> {
        if let EffectNodeDef::Use(name) = def {
            return self
                .by_name
                .get(name)
                .copied()
                .ok_or_else(|| CatalogError::UnknownEffect {
                    name: name.clone(),
                    referenced_by: root.to_owned(),
                });
        }
        *counter += 1;
        let id = self.allocate(format!("{root}/{counter}"))?;
        self.fill(def, id, root, counter)?;
        Ok(id)
    }

    fn optional_child(
        &mut self,
        def: Option<&EffectNodeDef>,
        root: &str,
        counter: &mut usize,
    ) -> Result<Option<EffectId>, CatalogError> {
        def.map(|def| self.child(def, root, counter)).transpose()
    }

    fn status(&self, name: &str, referenced_by: &str) -> Result<StatusId, CatalogError> {
        self.status_by_name
            .get(name)
            .copied()
            .ok_or_else(|| CatalogError::UnknownStatus {
                name: name.to_owned(),
                referenced_by: referenced_by.to_owned(),
            })
    }

    /// `names` resolved to a [`StatusList`], refusing an unknown name or more than
    /// [`MAX_FILTER_STATUSES`] (plan `2026-12-08-control-spells` D-2).
    fn statuses(&self, names: &[String], label: &str) -> Result<StatusList, CatalogError> {
        let mut ids = [StatusId::default(); MAX_FILTER_STATUSES];
        if names.len() > MAX_FILTER_STATUSES {
            return Err(CatalogError::TooManyFilterStatuses {
                referenced_by: label.to_owned(),
            });
        }
        for (slot, name) in ids.iter_mut().zip(names) {
            *slot = self.status(name, label)?;
        }
        ids.get(..names.len())
            .and_then(StatusList::of)
            .ok_or_else(|| CatalogError::TooManyFilterStatuses {
                referenced_by: label.to_owned(),
            })
    }

    /// The id of `name` for an `ApplyStatus` or `RemoveStatus` node: never an `innate_only`
    /// status, which no effect applies or removes (plan `2026-12-08-control-spells` D-9).
    fn applied_status(&self, name: &str, label: &str) -> Result<StatusId, CatalogError> {
        if self.innate_only.contains(name) {
            return Err(CatalogError::InvalidInnateStatus {
                definition: label.to_owned(),
                reason: "an innate_only status is never applied or removed by an effect",
            });
        }
        self.status(name, label)
    }

    fn filter(&self, filter: &TargetFilter, label: &str) -> Result<ResolvedFilter, CatalogError> {
        Ok(ResolvedFilter {
            alliance: filter.alliance,
            ground: filter.planes.contains(&TargetPlane::Ground),
            air: filter.planes.contains(&TargetPlane::Air),
            structures: filter.structures,
            without_statuses: self.statuses(&filter.without_statuses, label)?,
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

    fn require(
        &self,
        require: Option<&TargetFilter>,
        label: &str,
    ) -> Result<Option<ResolvedFilter>, CatalogError> {
        require.map(|filter| self.filter(filter, label)).transpose()
    }

    /// The flat node of a `Teleport` labelled `label` (plan
    /// `2026-12-15-hellbat-archon-battlecruiser` D-8): both ranges at least 0.
    fn teleport_node(
        &self,
        teleport: &sim_types::TeleportDef,
        label: String,
    ) -> Result<FlatNode, CatalogError> {
        if teleport.placement_range < SimScalar::ZERO || teleport.spawn_range < SimScalar::ZERO {
            return Err(CatalogError::InvalidTeleport { effect: label });
        }
        Ok(FlatNode {
            kind: EffectNode::Teleport {
                unit: teleport.unit,
                placement_range: teleport.placement_range,
                spawn_range: teleport.spawn_range,
            },
            require: self.require(teleport.require.as_ref(), &label)?,
        })
    }

    /// Writes the node of `def` into slot `id`, allocating its inline children first.
    fn fill(
        &mut self,
        def: &EffectNodeDef,
        id: EffectId,
        root: &str,
        counter: &mut usize,
    ) -> Result<(), CatalogError> {
        let label = self.labels[usize::from(id.0)].clone();
        let node = match def {
            // A named alias never reaches here, and an inline `Use` resolves in `child`.
            EffectNodeDef::Use(name) => {
                return Err(CatalogError::UnknownEffect {
                    name: name.clone(),
                    referenced_by: root.to_owned(),
                })
            }
            EffectNodeDef::Set(set) => self.set_node(set, label, root, counter)?,
            EffectNodeDef::Search(search) => self.search_node(search, label, root, counter)?,
            EffectNodeDef::Persistent(persistent) => {
                self.persistent_node(persistent, label, root, counter)?
            }
            EffectNodeDef::LaunchMissile(missile) => {
                let flight = self.missile_flight(missile, &label)?;
                let visibility = visibility(missile.visibility, &label)?;
                let require = self.require(missile.require.as_ref(), &label)?;
                let impact = self.child(&missile.impact, root, counter)?;
                FlatNode {
                    kind: EffectNode::LaunchMissile {
                        to: missile.to,
                        flight,
                        view: missile.view,
                        impact,
                        visibility,
                        channelled: missile.channelled,
                    },
                    require,
                }
            }
            EffectNodeDef::Damage(damage) => self.damage_node(damage, label)?,
            EffectNodeDef::ApplyStatus(apply) => FlatNode {
                kind: EffectNode::ApplyStatus {
                    status: self.applied_status(&apply.status, &label)?,
                    unit: apply.unit,
                },
                require: self.require(apply.require.as_ref(), &label)?,
            },
            EffectNodeDef::RemoveStatus(remove) => FlatNode {
                kind: EffectNode::RemoveStatus {
                    status: self.applied_status(&remove.status, &label)?,
                    unit: remove.unit,
                },
                require: self.require(remove.require.as_ref(), &label)?,
            },
            EffectNodeDef::ModifyVitals(vitals) => self.vitals_node(vitals, label)?,
            EffectNodeDef::CancelOrders(cancel) => FlatNode {
                kind: EffectNode::CancelOrders {
                    force_unburrow: cancel.force_unburrow,
                    stop_channel: cancel.stop_channel,
                    restore_plane: cancel.restore_plane,
                },
                require: self.require(cancel.require.as_ref(), &label)?,
            },
            EffectNodeDef::QueueLarvaInject(inject) => {
                if inject.count == 0
                    || inject.delay_ticks <= SimScalar::ZERO
                    || inject.stack_gap_ticks < SimScalar::ZERO
                {
                    return Err(CatalogError::InvalidLarvaInject { effect: label });
                }
                FlatNode {
                    kind: EffectNode::QueueLarvaInject {
                        count: inject.count,
                        delay_ticks: inject.delay_ticks,
                        stack_gap_ticks: inject.stack_gap_ticks,
                    },
                    require: self.require(inject.require.as_ref(), &label)?,
                }
            }
            EffectNodeDef::Teleport(teleport) => self.teleport_node(teleport, label)?,
            EffectNodeDef::EnumPassengers(enumerate) => {
                let require = self.require(enumerate.require.as_ref(), &label)?;
                let child = self.child(&enumerate.child, root, counter)?;
                FlatNode {
                    kind: EffectNode::EnumPassengers { child },
                    require,
                }
            }
            EffectNodeDef::Displace(displace) => {
                if displace.flight_ticks == 0 || displace.flight_ticks > MAX_FLIGHT_TICKS {
                    return Err(CatalogError::InvalidDisplacement { effect: label });
                }
                let require = self.require(displace.require.as_ref(), &label)?;
                let on_land = self.optional_child(displace.on_land.as_deref(), root, counter)?;
                FlatNode {
                    kind: EffectNode::Displace {
                        flight_ticks: displace.flight_ticks,
                        tether: displace.tether,
                        on_land,
                    },
                    require,
                }
            }
        };
        self.nodes[usize::from(id.0)] = Some(node);
        Ok(())
    }

    fn set_node(
        &mut self,
        set: &SetDef,
        label: String,
        root: &str,
        counter: &mut usize,
    ) -> Result<FlatNode, CatalogError> {
        if set.children.is_empty() {
            return Err(CatalogError::EmptySet { effect: label });
        }
        if set.children.len() > MAX_SET_CHILDREN {
            return Err(CatalogError::SetTooWide {
                effect: label,
                len: set.children.len(),
            });
        }
        let require = self.require(set.require.as_ref(), &label)?;
        let ids = set
            .children
            .iter()
            .map(|child| self.child(child, root, counter))
            .collect::<Result<Vec<_>, _>>()?;
        let first =
            u16::try_from(self.children.len()).map_err(|_| CatalogError::TooManyEffectNodes)?;
        let len = u8::try_from(ids.len()).map_err(|_| CatalogError::TooManyEffectNodes)?;
        self.children.extend(ids);
        Ok(FlatNode {
            kind: EffectNode::Set { first, len },
            require,
        })
    }

    fn search_node(
        &mut self,
        search: &SearchDef,
        label: String,
        root: &str,
        counter: &mut usize,
    ) -> Result<FlatNode, CatalogError> {
        if search.radius <= SimScalar::ZERO
            || search.radius > SimScalar::from_i32(MAX_SEARCH_RADIUS)
        {
            return Err(CatalogError::InvalidSearch {
                effect: label,
                reason: "radius must be above 0 and at most 16",
            });
        }
        if search
            .max_count
            .is_some_and(|count| count == 0 || count > MAX_SEARCH_COUNT)
        {
            return Err(CatalogError::InvalidSearch {
                effect: label,
                reason: "max_count must be between 1 and 256",
            });
        }
        let filter = self.filter(&search.filter, &label)?;
        let require = self.require(search.require.as_ref(), &label)?;
        let child = self.child(&search.child, root, counter)?;
        Ok(FlatNode {
            kind: EffectNode::Search {
                radius: search.radius,
                extend_by_unit_radius: search.extend_by_unit_radius,
                filter,
                max_count: search.max_count,
                breaks_barriers: search.breaks_barriers,
                child,
            },
            require,
        })
    }

    fn persistent_node(
        &mut self,
        persistent: &PersistentDef,
        label: String,
        root: &str,
        counter: &mut usize,
    ) -> Result<FlatNode, CatalogError> {
        let barrier = persistent
            .barrier
            .as_ref()
            .map(|barrier| barrier_spec(barrier, persistent, &label))
            .transpose()?;
        let reveal = persistent
            .reveal
            .map(|reveal| checked_reveal(reveal, persistent, &label))
            .transpose()?;
        let stands = barrier.is_some() || reveal.is_some();
        if persistent.initial.is_none() && persistent.periodic.is_none() && !stands {
            return Err(CatalogError::EmptyPersistent { effect: label });
        }
        let invalid = |reason| CatalogError::InvalidPeriod {
            definition: label.clone(),
            reason,
        };
        if persistent.count > MAX_PERSISTENT_COUNT {
            return Err(invalid("count must be at most 1024"));
        }
        // A channelled persistent may pulse with no effect: its periods time the channel
        // (5.0.14 `NeuralParasitePersistent`, whose one periodic effect destroys itself; plan
        // `2026-12-08-control-spells` D-7). Any other count without a periodic effect does
        // nothing, and a periodic effect without a count never runs. The periods of a barrier or
        // a reveal time its stand.
        let timer = (persistent.channelled || stands) && persistent.periodic.is_none();
        if persistent.periodic.is_some() != (persistent.count >= 1) && !timer {
            return Err(invalid(
                "periodic is set exactly when count is at least 1, unless channelled, a barrier or a reveal",
            ));
        }
        if persistent.count >= 1 && persistent.period_ticks < SimScalar::ONE {
            return Err(invalid("period_ticks must be at least 1"));
        }
        let require = self.require(persistent.require.as_ref(), &label)?;
        let initial = self.optional_child(persistent.initial.as_deref(), root, counter)?;
        let periodic = self.optional_child(persistent.periodic.as_deref(), root, counter)?;
        Ok(FlatNode {
            kind: EffectNode::Persistent {
                anchor: persistent.anchor,
                initial,
                periodic,
                period_ticks: persistent.period_ticks,
                count: persistent.count,
                channelled: persistent.channelled,
                barrier,
                reveal,
            },
            require,
        })
    }

    fn damage_node(&self, damage: &DamageDef, label: String) -> Result<FlatNode, CatalogError> {
        if damage.amount < SimScalar::ZERO
            || damage
                .attribute_bonus
                .iter()
                .any(|(_, bonus)| *bonus < SimScalar::ZERO)
        {
            return Err(CatalogError::NegativeDamage { effect: label });
        }
        let attribute_bonus = damage.attribute_bonus.iter().fold(
            AttributeBonuses::NONE,
            |acc, (attribute, bonus)| {
                acc.with(*attribute, acc.get(*attribute).saturating_add(*bonus))
            },
        );
        Ok(FlatNode {
            kind: EffectNode::Damage {
                amount: damage.amount,
                attribute_bonus,
                responses: damage.responses,
                visibility: visibility(damage.visibility, &label)?,
            },
            require: self.require(damage.require.as_ref(), &label)?,
        })
    }

    fn vitals_node(
        &self,
        vitals: &ModifyVitalsDef,
        label: String,
    ) -> Result<FlatNode, CatalogError> {
        let changes = [vitals.life, vitals.shields, vitals.energy];
        if changes.iter().all(Option::is_none) {
            return Err(CatalogError::InvalidVitalChange {
                effect: label,
                reason: "names no vital",
            });
        }
        if changes
            .iter()
            .flatten()
            .any(|change| !fraction_in_bounds(*change))
        {
            return Err(CatalogError::InvalidVitalChange {
                effect: label,
                reason: "change_fraction must be between -1 and 1",
            });
        }
        Ok(FlatNode {
            kind: EffectNode::ModifyVitals {
                life: vitals.life,
                shields: vitals.shields,
                energy: vitals.energy,
            },
            require: self.require(vitals.require.as_ref(), &label)?,
        })
    }
}

fn fraction_in_bounds(change: VitalChange) -> bool {
    change.change_fraction >= -SimScalar::ONE && change.change_fraction <= SimScalar::ONE
}

/// A spell damage's or missile's visibility, refused when `Visible` for no tick: it would reveal
/// its caster to no one (plan `2026-11-27-launch-and-spell-visibility` D-1).
fn visibility(value: AttackVisibility, label: &str) -> Result<AttackVisibility, CatalogError> {
    if value == (AttackVisibility::Visible { reveal_ticks: 0 }) {
        return Err(CatalogError::ZeroReveal {
            effect: label.to_owned(),
            field: "visibility",
        });
    }
    Ok(value)
}

/// Checks the `reveal` of `persistent` (node `label`).
fn checked_reveal(
    reveal: RevealDef,
    persistent: &PersistentDef,
    label: &str,
) -> Result<RevealDef, CatalogError> {
    let invalid = |reason| CatalogError::InvalidReveal {
        effect: label.to_owned(),
        reason,
    };
    if reveal.radius <= SimScalar::ZERO
        || reveal.radius > SimScalar::from_num(sim_map::MAX_SIGHT_RADIUS_CELLS)
    {
        return Err(invalid(
            "radius must be above 0 and at most the largest sight radius",
        ));
    }
    if persistent.anchor != EffectAnchor::TargetPoint {
        return Err(invalid("a reveal stands at a point"));
    }
    if persistent.count == 0 {
        return Err(invalid("a reveal needs a count of at least 1"));
    }
    Ok(reveal)
}

/// Resolves and checks the barrier of `persistent` (node `label`).
fn barrier_spec(
    barrier: &BarrierDef,
    persistent: &PersistentDef,
    label: &str,
) -> Result<BarrierSpec, CatalogError> {
    let invalid = |reason| CatalogError::InvalidBarrier {
        effect: label.to_owned(),
        reason,
    };
    if barrier.radius <= SimScalar::ZERO || barrier.radius > SimScalar::from_i32(MAX_SEARCH_RADIUS)
    {
        return Err(invalid("radius must be above 0 and at most 16"));
    }
    if barrier.push_per_tick <= SimScalar::ZERO || barrier.push_per_tick > SimScalar::ONE {
        return Err(invalid("push_per_tick must be above 0 and at most 1"));
    }
    if persistent.anchor != EffectAnchor::TargetPoint {
        return Err(invalid("a barrier stands at a point"));
    }
    if persistent.count == 0 {
        return Err(invalid("a barrier needs a count of at least 1"));
    }
    Ok(BarrierSpec {
        radius: barrier.radius,
        push_per_tick: barrier.push_per_tick,
        broken_by: attribute_flags(&barrier.broken_by),
    })
}
