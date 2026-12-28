//! Writes what one player may know into a [`PlayerView`], and answers site questions for them.
//!
//! # Responsibility
//! The simulation's only viewer-scoped output. It decides what a player's interface may read:
//! fog policy and tech rules live here, where a headless test can reach them, rather than in a
//! client copy that would drift.
//!
//! # How it fits
//! The client writes a view once per executed tick and its HUD reads that record, never the
//! world. The placement ghost is the one exception: it calls [`SimWorld::preview_site`] (a
//! builder's site) or [`SimWorld::preview_placed_site`] (a site an ability lays a structure on),
//! because its input is a cursor and not a tick. They share the admission rules in
//! `production::construction` and `production::placed`. The structure alerts a tick raised are
//! also offered per tick ([`SimWorld::raised_structure_alerts`]), for a client that steps several
//! ticks between two views; [`SimWorld::structure_alert_reaches`] is the one rule of who hears
//! them.
//!
//! # Invariants
//! - Both entry points take `&self`, so reading them cannot change a checksum.
//! - Hidden state does not reach the output: entities are filtered by owner (other players'
//!   concealed entities by detection), nodes by `Visible` cells, and a site is judged with
//!   [`Knowledge::Player`]. An attack snapshot is the viewer's own record of what struck it
//!   unseen (plan `2026-11-24-attacker-snapshot` D-4): its pose at the strike, never the
//!   attacker's state now. A remembered structure (plan `2026-12-01-minimap` D-16) is created
//!   only from the viewer's own sight and holds the pose that sight showed, so nothing hidden
//!   reaches the view through it. An order path's place on another player's unit is listed
//!   only while the viewer is shown that unit (plan `2026-12-02-small-fixes-round` N-4). A
//!   structure alert (plan `2026-12-09-nydus-network` D-11) tells an enemy of the owner only a
//!   completed structure's type and centre, as 5.0.14's alert does, and grants no vision.
//! - A warmed [`PlayerView`] is refilled without allocating unless a list grows.
//! - A viewer outside the player slots gets an empty view and no panic.

use crate::production::construction::{BuildRejection, Knowledge};
use crate::production::{ProductionBlock, ProductionItem};
use crate::upgrades::{ATTACK_DASH_ABILITY_SLUG, OVERCLOCK_ABILITY_SLUG};
use crate::{Entity, SimWorld, UnitCatalog};
use sim_map::PlacementFailureReason;
use sim_types::Supply;
use sim_types::{
    AbilityEffectSpec, AbilityLockView, AttackOrigin, AttackSnapshotView, AutocastMask,
    AutocastSource, AutocastView, BuildSite, CarrierView, CastStateView, ChannelStateView,
    CommandOptionView, CommandSubject, CreepGenerationView, EnergyView, EntityId, HangarView,
    LarvaSpawnerView, LarvaView, ModeStateView, OptionLock, OrderPathKind, OrderPathView,
    PlaceStructureSpec, PlacementFlag, PlacementFlags, PlannedSiteView, PlayerId, PlayerView,
    QueuedItem, QueuedJobView, RallyTarget, RallyView, RememberedStructureView, ResourceNodeId,
    ShapeKind, SimScalar, SimVec2, SiteRefusal, StructureAlertView, StructureQueueView, Tick,
    UnitMorphView, UnitOrder, UnitTypeId, VisibilityState, VisibleNodeView, WarpGateView,
};

impl SimWorld {
    /// Fills `out` with what `viewer` may know. Reads no hidden state and allocates only on growth.
    ///
    /// Everything in `out` is replaced. A viewer outside the player slots yields an empty view.
    pub fn write_player_view(&self, viewer: PlayerId, out: &mut PlayerView) {
        out.clear();
        out.tick = Tick(self.current_tick);
        out.viewer = viewer;
        let Some(slot) = viewer.slot() else {
            return;
        };
        let vision = &self.vision_maps[slot];
        out.status = self.player_status(slot);
        out.map_width = self.map.width();
        out.map_height = self.map.height();
        out.visibility.extend_from_slice(vision.states());

        for entity in self.entities.values().filter(|entity| {
            entity.owner == viewer && entity.is_alive() && !entity.is_loaded_in_transport()
        }) {
            self.record_entity(entity, out);
        }
        out.completed_types.sort_unstable();
        out.completed_types.dedup();
        self.record_options(out);
        self.record_creep_generation(viewer, out);
        self.record_autocasts(viewer, out);
        self.record_power_fields(viewer, &mut out.power_fields);
        // Entity-ID order, so the list is sorted (plan `2026-11-09-effect-visualization` D-5).
        out.revealed.extend(
            self.entities
                .values()
                .filter(|entity| {
                    entity.owner != viewer
                        && entity.is_concealed()
                        && entity.is_alive()
                        && !entity.is_hidden()
                        && Self::is_cloak_revealed(
                            &self.map,
                            &self.vision_maps,
                            viewer,
                            entity.position,
                            entity.is_attack_revealed_to(viewer),
                        )
                })
                .map(|entity| entity.id),
        );
        // Entity-ID order, so the list is sorted (plan `2026-11-23-vision-and-detection` D-6).
        out.attack_revealed.extend(
            self.entities
                .values()
                .filter(|entity| {
                    entity.owner != viewer
                        && entity.is_alive()
                        && !entity.is_hidden()
                        && entity.is_attack_revealed_to(viewer)
                })
                .map(|entity| entity.id),
        );
        // Entity-ID order, so the list is sorted.
        out.casting_others.extend(
            self.entities
                .values()
                .filter(|entity| {
                    entity.owner != viewer
                        && (entity.channel.is_some()
                            || entity.healing.is_some()
                            || entity.holds.prep.is_some())
                        && entity.is_alive()
                        && !entity.is_hidden()
                        && Self::shown_to(&self.map, &self.vision_maps, viewer, entity)
                })
                .map(|entity| entity.id),
        );
        self.record_attack_snapshots(viewer, out);
        self.record_remembered_structures(viewer, out);
        self.record_known_creep(viewer, out);
        self.record_structure_alerts(viewer, out);
        for (node, index) in self.map.resources().iter().zip(0_u32..) {
            if vision.visibility_at(node.cell.0, node.cell.1) == VisibilityState::Visible {
                out.visible_nodes.push(VisibleNodeView {
                    id: ResourceNodeId(index),
                    remaining: node.remaining,
                });
            }
        }
    }

    /// Fills `out.structure_alerts` with the alerts the latest tick raised for `viewer`: every
    /// completion of a structure owned by one of its enemies (plan `2026-12-09-nydus-network`
    /// D-11, Amendment 1). The game has no alliances, so every other player is an enemy and the
    /// owner alone is left out. Nothing about the structure but its type and centre is told.
    fn record_structure_alerts(&self, viewer: PlayerId, out: &mut PlayerView) {
        out.structure_alerts.extend(
            self.raised_structure_alerts()
                .filter(|(owner, _)| Self::structure_alert_reaches(*owner, viewer))
                .map(|(_, alert)| alert),
        );
    }

    /// Every structure alert the latest tick raised, with the player whose structure completed
    /// (plan `2026-12-09-nydus-network` D-11): the per-tick record a client that steps several
    /// ticks in one frame collects, as it collects channel ends, before it knows whose screen
    /// shows them. Filter each with [`Self::structure_alert_reaches`]; nothing hidden is in the
    /// record but its owner, which the filter consumes. Positions are world units, converted
    /// from fixed point for presentation (charter §3.2).
    pub fn raised_structure_alerts(
        &self,
    ) -> impl Iterator<Item = (PlayerId, StructureAlertView)> + '_ {
        self.presentation.structure_alerts().iter().map(|alert| {
            (
                alert.owner,
                StructureAlertView {
                    unit_type: alert.unit_type,
                    position: alert.position.to_f32_array(),
                },
            )
        })
    }

    /// Whether a structure alert raised for `owner`'s structure reaches `viewer` (plan
    /// `2026-12-09-nydus-network` Amendment 1, 5.0.14 `Display Enemy 1, Self 0, Other 0`): only
    /// an enemy of the owner hears it. The game has no alliances, so every other player is an
    /// enemy; the one rule the player view and a client's per-tick collection share.
    #[must_use]
    pub fn structure_alert_reaches(owner: PlayerId, viewer: PlayerId) -> bool {
        owner != viewer
    }

    /// Fills `out.attack_snapshots` with `viewer`'s attack snapshots, sorted by attacker, each
    /// as the attacker's still render record at its strike (plan `2026-11-24-attacker-snapshot`
    /// D-4). The archetype is found by the snapshot's type, so a dead attacker's image is built.
    ///
    /// A snapshot whose attacker the viewer is shown now is left out: the vision phase drops it
    /// on the next tick, but the attacker may have walked into sight after this tick's vision
    /// phase, and the view must never hold both the unit and its image (plan R-7).
    fn record_attack_snapshots(&self, viewer: PlayerId, out: &mut PlayerView) {
        for record in self.presentation.attack_snapshots_of(viewer) {
            if Self::snapshot_attacker_shown(&self.map, &self.vision_maps, &self.entities, record) {
                continue;
            }
            let Ok(arch) = self.catalog.get(record.pose.unit_type) else {
                continue;
            };
            out.attack_snapshots.push(AttackSnapshotView {
                entity: record.attacker,
                struck: record.struck,
                bubble: crate::world::snapshot::snapshot_bubble(
                    record.attacker,
                    &record.pose,
                    arch,
                    &self.map,
                    None,
                ),
            });
        }
    }

    /// Fills `out.remembered_structures` with `viewer`'s remembered structures, sorted by entity,
    /// each as the structure's still render record when last seen (plan `2026-12-01-minimap`
    /// Amendment 1, D-16). Call after [`Self::record_attack_snapshots`].
    ///
    /// A record is left out while its structure is shown to the viewer, so the view never holds
    /// both the structure and its image, and while the same entity is listed in
    /// `out.attack_snapshots`: the attack image is newer and wins, and the remembered one returns
    /// when the attack image ends. One image per entity, never two.
    fn record_remembered_structures(&self, viewer: PlayerId, out: &mut PlayerView) {
        for record in self.presentation.remembered_structures_of(viewer) {
            let shown = self.entities.get(&record.structure).is_some_and(|entity| {
                entity.is_alive()
                    && !entity.is_hidden()
                    && Self::shown_to(&self.map, &self.vision_maps, viewer, entity)
            });
            let attack_image = out
                .attack_snapshots
                .binary_search_by_key(&record.structure, |entry| entry.entity)
                .is_ok();
            if shown || attack_image {
                continue;
            }
            let Ok(arch) = self.catalog.get(record.pose.unit_type) else {
                continue;
            };
            out.remembered_structures.push(RememberedStructureView {
                entity: record.structure,
                seen: record.seen,
                bubble: crate::world::snapshot::snapshot_bubble(
                    record.structure,
                    &record.pose,
                    arch,
                    &self.map,
                    record.construction,
                ),
            });
        }
    }

    /// Adds one of the viewer's entities to the per-entity lists of `out`.
    fn record_entity(&self, entity: &Entity, out: &mut PlayerView) {
        if !entity.production_queue.is_empty() {
            let first_job = u32::try_from(out.jobs.len()).unwrap_or(u32::MAX);
            out.jobs
                .extend(entity.production_queue.iter().map(|job| QueuedJobView {
                    item: match job.item {
                        ProductionItem::Unit(unit_type) => QueuedItem::Unit(unit_type),
                        ProductionItem::Research(upgrade) => QueuedItem::Research(upgrade),
                        ProductionItem::Morph(target) => QueuedItem::Morph(target),
                    },
                    remaining_ticks: job.remaining_ticks,
                    total_ticks: job.total_ticks,
                    running: job.in_production,
                }));
            out.queues.push(StructureQueueView {
                entity: entity.id,
                first_job,
                job_count: u32::try_from(entity.production_queue.len()).unwrap_or(u32::MAX),
                exit_blocked: self.production_blocks().iter().any(|block| {
                    matches!(block, ProductionBlock::ExitObstructed { producer }
                        if *producer == entity.id)
                }),
                supply_blocked: self.production_blocks().iter().any(|block| {
                    matches!(block, ProductionBlock::SupplyWait { producer }
                        if *producer == entity.id)
                }),
            });
        }
        out.module_links.extend(self.module_link(entity));
        if entity.cargo.is_some() {
            out.laden.push(entity.id);
        }
        // Plan `2026-11-25-rallies` D-7: one entry per waypoint that resolves, so the list is
        // sorted by entity, slot and index.
        for route in &entity.rallies {
            for (&waypoint, index) in route.waypoints.iter().zip(0_u8..) {
                if !self.waypoint_shown_to(entity.owner, waypoint) {
                    continue;
                }
                if let Some(point) = self.waypoint_point(waypoint) {
                    out.rallies.push(RallyView {
                        entity: entity.id,
                        slot: route.slot,
                        index,
                        point: point.to_f32_array(),
                    });
                }
            }
        }
        self.record_order_paths(entity, out);
        self.record_planned_sites(entity, out);
        if let Ok(arch) = self.catalog.get(entity.unit_type_id) {
            // The effective spec, with the owner's upgrades' slots (plan
            // `2026-12-07-transport-unload-cadence` Amendment 1, D-A9).
            if let Some(spec) = self.transport_spec(entity.id) {
                let (slots_used, passengers) = self.carrier_counts(entity, out);
                out.carriers.push(CarrierView {
                    entity: entity.id,
                    slots_used,
                    passengers,
                    hold: spec.hold.is_some(),
                    capacity: spec.cargo_space,
                    unloading: entity.unload_here.is_some()
                        || matches!(entity.order_queue.front(), Some(UnitOrder::UnloadAt { .. })),
                    // Only a garrison that redirects Stim is asked (plan
                    // `2026-12-09-bunker-garrison` D-12), so other carriers pay one test.
                    cargo_stim: spec.garrison.is_some_and(|garrison| garrison.redirect_stim)
                        && self.cargo_takes_order(entity.owner, entity.id, &UnitOrder::UseStim),
                });
            }
            if let (Some(state), Some(spec)) = (entity.hangar(), arch.capabilities.hangar) {
                out.hangars.push(hangar_view(entity.id, state, &spec));
            }
            if !arch.modes.is_empty() {
                let settled = entity.settled_mode(arch);
                out.mode_states.push(ModeStateView {
                    entity: entity.id,
                    settled_mode: settled.and_then(|mode| {
                        arch.modes
                            .iter()
                            .position(|candidate| candidate.mode_name == mode.mode_name)
                            .and_then(|index| u8::try_from(index).ok())
                    }),
                    channeling: entity.channeling_remaining_ticks > 0,
                });
            }
            if entity.is_completed {
                Self::record_cast_states(entity, arch, out);
                Self::record_energy(entity, arch, out);
            }
            Self::record_channel_and_salvage(entity, arch, out);
            self.record_morph_larva_and_warp(entity, arch, out);
            self.record_forming_and_prep(entity, arch, out);
        }
        self.record_status_times(entity.id, out);
        if entity.is_completed {
            out.completed_types.push(entity.unit_type_id);
        }
    }

    /// Adds the ticks left of each status `entity` bears to `out`. The effect engine keeps its
    /// statuses sorted by `(entity, status)` and `record_entity` is called in entity order, so the
    /// list is sorted.
    fn record_status_times(&self, entity: EntityId, out: &mut PlayerView) {
        for active in self.effects.statuses_of(entity) {
            let elapsed = self.current_tick.wrapping_sub(active.applied_tick.0);
            let left = active
                .expires_at
                .saturating_sub(SimScalar::from_num(elapsed));
            out.status_times.push(sim_types::StatusTimeView {
                entity,
                status: active.status,
                remaining_ticks: whole_ticks(left).max(1),
            });
        }
    }

    /// Adds `entity`'s merge forming and cast prep records to `out`, in entity order (plan
    /// `2026-12-15-hellbat-archon-battlecruiser` §5): a merged unit's forming countdown over its
    /// merge's whole duration, read from the merge that names its archetype as `into` (D-5),
    /// and a cast prep's ticks left over its ability's `prep_ticks` (D-7).
    fn record_forming_and_prep(
        &self,
        entity: &Entity,
        arch: &crate::UnitArchetype,
        out: &mut PlayerView,
    ) {
        if let Some(remaining) = entity.merging_remaining() {
            let total = self
                .catalog
                .archetypes()
                .find_map(|source| {
                    source
                        .capabilities
                        .merge
                        .as_ref()
                        .filter(|spec| spec.into == arch.slug)
                })
                .map_or(remaining, |spec| spec.ticks);
            out.forming.push(sim_types::FormingView {
                entity: entity.id,
                remaining_ticks: whole_ticks(remaining),
                total_ticks: whole_ticks(total),
            });
        }
        if let Some(prep) = entity.holds.prep {
            let total = arch
                .abilities
                .get(usize::from(prep.ability))
                .map_or(prep.remaining, |ability| ability.prep_ticks);
            out.ability_preps.push(sim_types::AbilityPrepView {
                entity: entity.id,
                ability_index: prep.ability,
                remaining_ticks: u32::from(prep.remaining),
                total_ticks: u32::from(total),
            });
        }
        // Plan `2026-12-16-heal-and-repair` §5: the healing's target, for the order line.
        if let Some(healing) = entity.healing {
            out.healings.push(sim_types::HealingView {
                entity: entity.id,
                ability_index: healing.ability,
                target: healing.target,
            });
        }
    }

    /// The merges completed on the latest tick, in completion order (plan
    /// `2026-12-15-hellbat-archon-battlecruiser` D-5, §10), for a client that steps several ticks
    /// per frame: each names its owner, so a client keeps only its own player's.
    #[must_use]
    pub fn completed_merges(&self) -> &[sim_types::MergedView] {
        self.presentation.merges()
    }

    /// Adds `entity`'s channel and salvage records to `out`, in entity order: the spell channel
    /// it holds (plan `2026-12-08-control-spells` D-10), or else an interruptible mode channel,
    /// cancelable, the unit its own target (plan `2026-12-12-sc2-mechanic-gaps` D-11, V-8); and
    /// its salvage countdown with the whole duration of its ability (D-11).
    fn record_channel_and_salvage(
        entity: &Entity,
        arch: &crate::UnitArchetype,
        out: &mut PlayerView,
    ) {
        if let Some(channel) = entity.channel {
            out.channel_states.push(ChannelStateView {
                entity: entity.id,
                ability_index: channel.ability_index,
                target: channel.target,
                cancelable: arch
                    .abilities
                    .get(usize::from(channel.ability_index))
                    .and_then(|ability| ability.channel)
                    .is_some_and(|spec| spec.cancelable),
            });
        } else if let Some((index, _, _)) = entity
            .pending_ability
            .filter(|_| crate::world::mode_switch::mode_channel_interruptible(entity, arch))
        {
            out.channel_states.push(ChannelStateView {
                entity: entity.id,
                ability_index: index,
                target: entity.id,
                cancelable: true,
            });
        }
        if entity.is_salvaging() {
            let total_ticks = arch
                .abilities
                .iter()
                .find_map(|ability| match ability.effect {
                    AbilityEffectSpec::Salvage(spec) => Some(spec.duration_ticks),
                    _ => None,
                })
                .unwrap_or(entity.salvage_remaining_ticks);
            out.salvages.push(sim_types::SalvageView {
                entity: entity.id,
                remaining_ticks: entity.salvage_remaining_ticks,
                total_ticks,
            });
        }
    }

    /// Adds `entity`'s unit morph, larva spawner and warp gate records to `out` (plan
    /// `2026-12-02-morphs-larva-warpin-power` WP8), each list in entity order because
    /// `record_entity` is called in that order.
    /// The slots used and passengers aboard carrier `entity`, for its [`CarrierView`]: a hold
    /// exit's are its hold's (plan `2026-12-09-nydus-network` D-11), copied from an exit of the
    /// same hold already in `out` when there is one.
    // PERFORMANCE RATIONALE:
    // Why: Every exit of a hold shows the same counts, and each count is a scan of the entity
    //      map; scanning once per exit would repeat the same scan for every exit of a hold.
    // What: The view is filled in id order, so an exit looks back over the hold exits already
    //       recorded and copies the first one of its hold; only the first exit of a hold scans.
    // Trade-off: One O(N) scan per hold and per carrier without one (as before), plus an O(H)
    //            look-back over the recorded hold exits; no buffer and no allocation.
    fn carrier_counts(&self, entity: &Entity, out: &PlayerView) -> (u32, u32) {
        let key = crate::transport::live_exit_hold(&self.entities, &self.catalog, entity.id);
        if key.is_some() {
            let recorded = out.carriers.iter().find(|view| {
                view.hold
                    && crate::transport::live_exit_hold(&self.entities, &self.catalog, view.entity)
                        == key
            });
            if let Some(view) = recorded {
                return (view.slots_used, view.passengers);
            }
        }
        (
            self.carrier_slots_used(entity.id),
            self.carrier_passenger_count(entity.id),
        )
    }

    fn record_morph_larva_and_warp(
        &self,
        entity: &Entity,
        arch: &crate::UnitArchetype,
        out: &mut PlayerView,
    ) {
        if let Some(morph) = entity.morph() {
            let spec = self
                .catalog
                .get(morph.source)
                .ok()
                .and_then(|source| self.catalog.morph_spec(source, morph.target));
            out.unit_morphs.push(UnitMorphView {
                entity: entity.id,
                target: morph.target,
                remaining_ticks: whole_ticks(morph.remaining),
                total_ticks: whole_ticks(morph.total),
                count: spec.map_or(1, |spec| spec.count),
                hatches: spec.is_some_and(|spec| spec.hatch_range.is_some()),
            });
        }
        // A standing larva and its spawner (plan `2026-12-15-swarm-playable` D-10): an egg keeps
        // its link but is no longer a larva to select.
        if let Some(link) = entity.larva_of().filter(|_| entity.morph().is_none()) {
            out.larva.push(LarvaView {
                entity: entity.id,
                larva_of: link.spawner,
            });
        }
        if let (Some(state), Some(spec)) = (entity.larva(), arch.capabilities.larva.as_ref()) {
            let front = state.injects.first();
            let standing = self.standing_count(entity.id);
            // At a production rate above 1 the same work takes fewer ticks (`LarvaState::advance`).
            let rate = entity.status_modifiers().production_rate_factor;
            let at_rate = |work: SimScalar| {
                if rate > SimScalar::ZERO {
                    whole_ticks(work / rate)
                } else {
                    0
                }
            };
            let spawns = entity.is_completed && standing < usize::from(spec.natural_cap);
            out.larva_spawners.push(LarvaSpawnerView {
                entity: entity.id,
                larva: u8::try_from(standing).unwrap_or(u8::MAX),
                natural_cap: spec.natural_cap,
                injects: u8::try_from(state.injects.len()).unwrap_or(u8::MAX),
                inject_larva: front.map_or(0, |inject| inject.count),
                inject_remaining_ticks: front.map_or(0, |inject| whole_ticks(inject.remaining)),
                releasing: u8::try_from(state.pending_release).unwrap_or(u8::MAX),
                spawn_remaining_ticks: if spawns {
                    at_rate(spec.period_ticks - state.spawn_progress)
                } else {
                    0
                },
                spawn_total_ticks: at_rate(spec.period_ticks),
            });
        }
        if entity.is_completed && arch.capabilities.warp_train.is_some() {
            out.warp_gates.push(WarpGateView {
                entity: entity.id,
                charge_ticks: whole_ticks(entity.warp_charge.remaining),
                unpowered: self.is_unpowered(entity.id),
            });
        }
    }

    /// Fills `out.creep_generation` with `viewer`'s living, completed units outside any carrier
    /// whose archetype has a creep generation switch, by entity ID (plan `2026-12-02-creep`
    /// WP6): the switch and, when it may not be turned on, the first structure missing.
    fn record_creep_generation(&self, viewer: PlayerId, out: &mut PlayerView) {
        for entity in self.entities.values().filter(|entity| {
            entity.owner == viewer
                && entity.is_alive()
                && entity.is_completed
                && !entity.is_loaded_in_transport()
        }) {
            let Some(spec) = self
                .catalog
                .get(entity.unit_type_id)
                .ok()
                .and_then(|arch| arch.capabilities.creep_generation.as_ref())
            else {
                continue;
            };
            out.creep_generation.push(CreepGenerationView {
                entity: entity.id,
                on: entity.generating_creep,
                lock: self
                    .missing_generation_structure(viewer, spec)
                    .map(OptionLock::MissingStructure),
            });
        }
    }

    /// Fills `out.autocasts` with `viewer`'s living, completed units outside any carrier whose
    /// archetype declares at least one autocast, by entity ID, with their switches (plan
    /// `2026-12-07-autocast-toggle` D-7).
    fn record_autocasts(&self, viewer: PlayerId, out: &mut PlayerView) {
        for entity in self.entities.values().filter(|entity| {
            entity.owner == viewer
                && entity.is_alive()
                && entity.is_completed
                && !entity.is_loaded_in_transport()
        }) {
            let Ok(arch) = self.catalog.get(entity.unit_type_id) else {
                continue;
            };
            if arch.capabilities.autocasts.is_empty() {
                continue;
            }
            let locked = arch.capabilities.autocasts.iter().enumerate().fold(
                AutocastMask::NONE,
                |mask, (index, spec)| {
                    mask.with(index, !self.autocast_researched(arch, viewer, &spec.source))
                },
            );
            out.autocasts.push(AutocastView {
                entity: entity.id,
                on: entity.autocast(),
                locked,
            });
        }
    }

    /// Whether `viewer` has the research the ability behind an autocast `source` of `arch`
    /// needs (plan `2026-12-07-autocast-toggle` D-7, D-8): the attack dash's unlock (5.0.14
    /// Charge's `UseCharge`), or every upgrade the named morph requires (`UseWarpGate`); the
    /// lifted acquisition exclusions need none (5.0.14 `VolatileBurstBuilding` has no
    /// requirement; plan Amendment 1, D-A5). The switch itself is never locked; the card locks
    /// its entry by this.
    fn autocast_researched(
        &self,
        arch: &crate::UnitArchetype,
        viewer: PlayerId,
        source: &AutocastSource,
    ) -> bool {
        match source {
            AutocastSource::AttackDash => {
                self.is_ability_unlocked(arch, viewer, ATTACK_DASH_ABILITY_SLUG)
            }
            AutocastSource::AcquireExcluded => true,
            // The leave of a mode needs what the mode's switch needs (plan
            // `2026-12-12-sc2-mechanic-gaps` D-4: the burrow-up's research is the Burrow's).
            AutocastSource::LeaveMode(name) => arch.abilities.iter().any(|ability| {
                matches!(&ability.effect, AbilityEffectSpec::SwitchMode { mode_name }
                    if mode_name == name)
                    && self.is_ability_unlocked(arch, viewer, &ability.name)
            }),
            // A healer ability needs what its cast needs (plan `2026-12-16-heal-and-repair` D-6).
            AutocastSource::Ability(name) => self.is_ability_unlocked(arch, viewer, name),
            AutocastSource::Morph(_) => {
                let researched =
                    &Self::upgrades_of(&self.player_upgrades, viewer).completed_upgrade_slugs;
                arch.capabilities
                    .morphs
                    .iter()
                    .find(|morph| source.is_morph_into(&morph.into))
                    .is_none_or(|morph| {
                        morph
                            .requires_upgrades
                            .iter()
                            .all(|slug| researched.contains(slug))
                    })
            }
        }
    }

    /// Whether `viewer` may see where a rally waypoint of its own structure lies (plan
    /// `2026-11-25-rallies` D-6): a point, a node and a unit of the viewer's own always; another
    /// player's unit only while the viewer is shown it ([`SimWorld::shown_to`], the rule of the
    /// client's fog) and it is not hidden inside a structure. The simulation acts on the true
    /// position; only the view is filtered, so it leaks nothing.
    fn waypoint_shown_to(&self, viewer: PlayerId, waypoint: RallyTarget) -> bool {
        let RallyTarget::Unit(unit) = waypoint else {
            return true;
        };
        self.unit_shown_to(viewer, unit)
    }

    /// Whether `viewer` may see where `unit` stands, as the target of a rally waypoint or an
    /// order of its own: always for its own unit, another player's only while the viewer is
    /// shown it ([`SimWorld::shown_to`]) and it is not hidden inside a structure. The rule of
    /// [`Self::waypoint_shown_to`], generalised for order paths (plan
    /// `2026-12-02-small-fixes-round` N-4).
    fn unit_shown_to(&self, viewer: PlayerId, unit: EntityId) -> bool {
        self.entities.get(&unit).is_some_and(|target| {
            target.owner == viewer
                || (!target.is_hidden()
                    && Self::shown_to(&self.map, &self.vision_maps, viewer, target))
        })
    }

    /// Adds the place of each queued order of the viewer's unit `entity` to `out.order_paths`,
    /// front of the queue first (plan `2026-12-02-small-fixes-round` N-4, B-249), so the list
    /// stays sorted by `(entity, index)`. Orders without a place are left out.
    fn record_order_paths(&self, entity: &Entity, out: &mut PlayerView) {
        for (order, index) in entity.order_queue.iter().zip(0_u8..) {
            let Some((kind, point)) = self.order_place(entity.owner, order) else {
                continue;
            };
            out.order_paths.push(OrderPathView {
                entity: entity.id,
                index,
                kind,
                point: point.to_f32_array(),
            });
        }
    }

    /// The structure `order`, held by unit `holder`, is to raise and where: a building order's,
    /// or that of a cast whose ability lays one (`AbilityEffectSpec::PlaceStructure`), on the
    /// site the cast itself takes. `None` for every other order, and for a cast whose holder is
    /// gone or whose site leaves the map. Neither the order's admission nor the site is judged.
    #[must_use]
    pub fn planned_site(&self, holder: EntityId, order: &UnitOrder) -> Option<BuildSite> {
        let UnitOrder::CastAbility {
            ability_index,
            target_pos,
            ..
        } = *order
        else {
            return BuildSite::of_order(order);
        };
        let holder = self.entities.get(&holder)?;
        let arch = self.catalog.get(holder.unit_type_id).ok()?;
        let ability = arch.abilities.get(usize::from(ability_index))?;
        let AbilityEffectSpec::PlaceStructure(spec) = &ability.effect else {
            return None;
        };
        let structure = self.placed_structure(spec)?;
        let site = self.placed_site(structure, target_pos?).ok()?;
        Some(BuildSite {
            structure: structure.unit_type_id,
            cell_x: site.left,
            cell_y: site.bottom,
        })
    }

    /// Adds each order in the queue of the viewer's unit `entity` that is to raise a structure
    /// ([`Self::planned_site`]) to `out.planned_sites`, front first. An order leaves the queue
    /// when its foundation is laid; another unit's order for the same structure on the same site
    /// stays until that unit gives up, and is left out while the viewer's structure stands there.
    fn record_planned_sites(&self, entity: &Entity, out: &mut PlayerView) {
        out.planned_sites.extend(
            entity
                .order_queue
                .iter()
                .filter_map(|order| self.planned_site(entity.id, order))
                .filter(|&site| !self.stands_at(entity.owner, site))
                .map(|site| PlannedSiteView {
                    entity: entity.id,
                    site,
                }),
        );
    }

    /// Whether a structure of `owner`, of the kind `site` names, stands with its minimum corner
    /// on `site`'s.
    fn stands_at(&self, owner: PlayerId, site: BuildSite) -> bool {
        let corner = (site.cell_x, site.cell_y);
        self.map.structures().values().any(|placed| {
            placed.top_left == corner
                && self.entities.get(&placed.id).is_some_and(|structure| {
                    structure.owner == owner && structure.unit_type_id == site.structure
                })
        })
    }

    /// Where `order`, of a unit of `viewer`, leads and how its leg is drawn, if it has a place
    /// the viewer may see: a move or attack-move its point; an attack, follow or load its unit,
    /// only while [`Self::unit_shown_to`] passes, so no enemy in fog leaks; a harvest its node;
    /// a build its site's centre. An attack on a target the unit found by itself has none: a path
    /// shows what the player ordered, and a fighting army's would cover the fight (Q0289).
    fn order_place(&self, viewer: PlayerId, order: &UnitOrder) -> Option<(OrderPathKind, SimVec2)> {
        let on_unit = |kind, unit: EntityId| {
            self.unit_shown_to(viewer, unit)
                .then(|| self.waypoint_point(RallyTarget::Unit(unit)))
                .flatten()
                .map(|point| (kind, point))
        };
        match *order {
            UnitOrder::Move { target } => Some((OrderPathKind::Move, target)),
            UnitOrder::AttackMove { target } => Some((OrderPathKind::Attack, target)),
            UnitOrder::AttackTarget {
                target,
                origin: AttackOrigin::Explicit,
            } => on_unit(OrderPathKind::Attack, target),
            UnitOrder::Follow { target, .. } => on_unit(OrderPathKind::Other, target),
            UnitOrder::LoadUnit { passenger } => on_unit(OrderPathKind::Other, passenger),
            // Plan `2026-12-07-transport-unload-cadence` D-7: where the carrier will drop.
            UnitOrder::UnloadAt { target } => Some((OrderPathKind::Other, target)),
            UnitOrder::Harvest { target } => self
                .waypoint_point(RallyTarget::Node(target))
                .map(|point| (OrderPathKind::Other, point)),
            UnitOrder::Build {
                structure_type,
                cell_x,
                cell_y,
            } => self
                .site_of(structure_type, cell_x, cell_y)
                .ok()
                .map(|site| (OrderPathKind::Other, site.centre())),
            _ => None,
        }
    }

    /// Adds the readiness of each cast ability of `entity` (`AbilitySpec::is_cast_command`: a
    /// targeted effect tree or placed structure, an effect tree on the caster, a teleport) to
    /// `out.cast_states`, in ability order (plan `2026-11-10-spellcaster-mechanics`
    /// D-10). The cooldown is the one `would_accept_cast_order` reads, and the energy test is
    /// its comparison. An ability whose charges are spent, whose mode the unit is neither in nor
    /// switching to (plan `2026-12-02-creep` D-10), or which the stance it is in or switching to
    /// does not keep (`UnitArchetype::stance_admits_ability`, plan
    /// `2026-12-13-sc2-ability-mode-and-slop-gaps` D-11) is `unavailable`.
    fn record_cast_states(entity: &Entity, arch: &crate::UnitArchetype, out: &mut PlayerView) {
        for (ability, index) in arch.abilities.iter().zip(0_u8..) {
            if !ability.is_cast_command() {
                continue;
            }
            let slot = usize::from(index);
            let spent = ability.usage.charges.is_some_and(|charges| {
                entity
                    .ability_uses
                    .get(slot)
                    .is_some_and(|&used| used >= charges)
            });
            let settled = entity.settled_mode(arch);
            let out_of_mode = ability
                .usage
                .in_mode
                .as_deref()
                .is_some_and(|mode| settled.is_none_or(|settled| settled.mode_name != mode));
            // A stance that lists the abilities it keeps (`StanceAbilities::Only`) shows no other
            // cast (plan `2026-12-13-sc2-ability-mode-and-slop-gaps` D-11: the burrowed Infestor
            // analogue's card holds Neural Parasite alone, 5.0.14 `InfestorBurrowed`).
            let out_of_stance = !arch.stance_admits_ability(settled, slot);
            out.cast_states.push(CastStateView {
                entity: entity.id,
                ability_index: index,
                cooldown_ticks: entity.ability_cooldowns.get(slot).copied().unwrap_or(0),
                short_of_energy: entity.energy < ability.energy_cost,
                unavailable: spent || out_of_mode || out_of_stance,
            });
        }
    }

    /// Adds `entity`'s energy to `out.energies`, if its archetype has any.
    fn record_energy(entity: &Entity, arch: &crate::UnitArchetype, out: &mut PlayerView) {
        if arch.max_energy > SimScalar::ZERO {
            // Flooring: the short-of-energy lock compares the exact values.
            out.energies.push(EnergyView {
                entity: entity.id,
                energy: entity.energy.0.to_num::<u32>(),
                max_energy: arch.max_energy.0.to_num::<u32>(),
            });
        }
    }

    /// Derives `options`, `overclock_ready` and `ability_locks` from the sorted
    /// `completed_types` of `out`.
    // PERFORMANCE RATIONALE:
    // Why: The writer takes `&self` so that reading cannot touch authoritative state, which
    // rules out scratch buffers held in the world, and this runs once per executed tick.
    // What: `completed_types` already holds each type once, and the catalog is walked directly
    // for structures, so `options` needs no scratch list of its own.
    // Trade-off: O(types x catalog) over small sets, in exchange for no allocation when warm.
    fn record_options(&self, out: &mut PlayerView) {
        let PlayerView {
            viewer,
            completed_types,
            options,
            overclock_ready,
            ability_locks,
            ..
        } = out;
        for &unit_type in completed_types.iter() {
            let Ok(arch) = self.catalog.get(unit_type) else {
                continue;
            };
            let products = arch
                .trains_units
                .iter()
                .filter_map(|slug| self.catalog.get_by_slug(slug))
                .filter(|product| !matches!(product.shape, ShapeKind::BuildingDome { .. }));
            for product in products {
                options.push(CommandOptionView {
                    subject: CommandSubject::Train(product.unit_type_id),
                    lock: self.prerequisite_lock(&product.requires_structures, completed_types),
                    minerals: product.mineral_cost,
                    gas: product.gas_cost,
                    supply: product.supply_cost,
                    count: 1,
                });
            }
            for def in arch
                .researches_upgrades
                .iter()
                .filter_map(|slug| self.upgrade_catalog.get_by_slug(slug))
            {
                options.push(CommandOptionView {
                    subject: CommandSubject::Research(def.upgrade_id),
                    lock: self.upgrade_lock(*viewer, def, completed_types),
                    minerals: def.mineral_cost,
                    gas: def.gas_cost,
                    supply: Supply::ZERO,
                    count: 1,
                });
            }
            // A morph-only row is never raised (plan `2026-12-02-morphs-larva-warpin-power` D-3):
            // it is offered as its source's morph below, not here.
            for structure in self
                .catalog
                .archetypes()
                .filter(|s| arch.can_raise(s) && !s.morph_only)
            {
                options.push(CommandOptionView {
                    subject: CommandSubject::Raise(structure.unit_type_id),
                    lock: self.prerequisite_lock(&structure.requires_structures, completed_types),
                    minerals: structure.mineral_cost,
                    gas: structure.gas_cost,
                    supply: Supply::ZERO,
                    count: 1,
                });
            }
            self.record_morph_options(arch, completed_types, options);
            // A spawner offers its larva's products whether or not a larva stands now, so its
            // card can show them locked (plan WP8; the hatchery command stands in for larva's
            // conjoined selection, B-281). Equal subjects of a standing larva merge below.
            if let Some(larva) = arch
                .capabilities
                .larva
                .as_ref()
                .and_then(|spec| self.catalog.get(spec.larva).ok())
            {
                self.record_morph_options(larva, completed_types, options);
            }
            // A gate's warp-in products, at the unit's own cost and locked by its required
            // structures, which warp-in admission checks (plan D-13, WP8).
            let warps = arch
                .capabilities
                .warp_train
                .iter()
                .flat_map(|spec| spec.products.iter())
                .filter_map(|product| self.catalog.get(product.unit).ok());
            for product in warps {
                options.push(CommandOptionView {
                    subject: CommandSubject::Warp(product.unit_type_id),
                    lock: self.prerequisite_lock(&product.requires_structures, completed_types),
                    minerals: product.mineral_cost,
                    gas: product.gas_cost,
                    supply: product.supply_cost,
                    count: 1,
                });
            }
            if arch.overclock.is_some()
                && self.is_ability_unlocked(arch, *viewer, OVERCLOCK_ABILITY_SLUG)
            {
                overclock_ready.push(unit_type);
            }
            for (ability, index) in arch.abilities.iter().zip(0_u8..) {
                if !self.is_ability_unlocked(arch, *viewer, &ability.name) {
                    ability_locks.push(AbilityLockView {
                        unit_type,
                        ability_index: index,
                    });
                }
            }
        }
        options.sort_unstable_by_key(|option| option.subject);
        options.dedup_by_key(|option| option.subject);
    }

    /// Pushes one option per authored morph of `arch`, priced at its increment and locked by
    /// the morph's own required structures (plan `2026-12-02-morphs-larva-warpin-power` WP3).
    fn record_morph_options(
        &self,
        arch: &crate::UnitArchetype,
        completed_types: &[UnitTypeId],
        options: &mut Vec<CommandOptionView>,
    ) {
        for spec in &arch.capabilities.morphs {
            let Some(target) = self.catalog.get_by_slug(&spec.into) else {
                continue;
            };
            let Some(increment) = UnitCatalog::morph_increment(arch, target, spec.count) else {
                continue;
            };
            // A hatching morph may make several units (plan `2026-12-05-half-unit-supply`
            // D-4): the price is the order's, and `count` says how many it makes.
            options.push(CommandOptionView {
                subject: CommandSubject::Morph(target.unit_type_id),
                lock: self.prerequisite_lock(&spec.requires_structures, completed_types),
                minerals: increment.minerals,
                gas: increment.gas,
                supply: increment.supply,
                count: spec.count,
            });
        }
    }

    /// Whether `viewer` may order `structure` at this minimum corner, by what `viewer` knows.
    ///
    /// Terrain and resource nodes are public. A structure counts only if `viewer` owns it or
    /// remembers it, so the answer can never reveal a hidden one. Money and prerequisites are
    /// not judged here: the command card shows those.
    ///
    /// `cell_x` and `cell_y` are grid cells.
    ///
    /// # Errors
    /// The [`SiteRefusal`] saying why the site cannot be ordered.
    pub fn preview_site(
        &self,
        viewer: PlayerId,
        structure: UnitTypeId,
        cell_x: u32,
        cell_y: u32,
    ) -> Result<(), SiteRefusal> {
        if viewer.slot().is_none() {
            return Err(SiteRefusal::InvalidRequest);
        }
        let site = self
            .site_of(structure, cell_x, cell_y)
            .map_err(|rejection| site_refusal(&rejection))?;
        let arch = self
            .catalog
            .get(structure)
            .map_err(|_| SiteRefusal::InvalidRequest)?;
        self.check_site(viewer, arch, site, Knowledge::Player)
            .map_err(|rejection| site_refusal(&rejection))
    }

    /// The minimum corner, in grid cells, of the site a cast of the ability `spec` at `point`
    /// (world units) would lay its structure on: the rule the cast itself applies (plan
    /// `2026-12-02-creep` D-10, the footprint centred on the cell under the point). `None` for a
    /// structure no ability lays, one without a footprint, or a site that leaves the map. The
    /// placement ghost of a `PlaceStructure` cast stands here (plan `2026-12-09-nydus-network`
    /// D-11).
    #[must_use]
    pub fn placed_site_corner(
        &self,
        spec: &PlaceStructureSpec,
        point: SimVec2,
    ) -> Option<(u32, u32)> {
        let arch = self.placed_structure(spec)?;
        let site = self.placed_site(arch, point).ok()?;
        Some((site.left, site.bottom))
    }

    /// Whether `viewer` may lay the structure `spec` names at `point` (world units) by an
    /// ability, by what `viewer` knows: the site rule of [`Self::preview_site`] with the
    /// ability's own refused flags (`site_excludes`) added, on the site of
    /// [`Self::placed_site_corner`]. Money, prerequisites and units standing on the site are not
    /// judged here: the card shows the first two, and the cast judges the third with the truth.
    ///
    /// # Errors
    /// The [`SiteRefusal`] saying why the site cannot be ordered; `InvalidRequest` for a viewer
    /// outside the player slots or a structure no ability lays.
    pub fn preview_placed_site(
        &self,
        viewer: PlayerId,
        spec: &PlaceStructureSpec,
        point: SimVec2,
    ) -> Result<(), SiteRefusal> {
        if viewer.slot().is_none() {
            return Err(SiteRefusal::InvalidRequest);
        }
        let arch = self
            .placed_structure(spec)
            .ok_or(SiteRefusal::InvalidRequest)?;
        let site = self
            .placed_site(arch, point)
            .map_err(|rejection| site_refusal(&rejection))?;
        let extra = PlacementFlags::of(&spec.site_excludes);
        self.check_site_excluding(viewer, arch, site, Knowledge::Player, extra)
            .map_err(|rejection| site_refusal(&rejection))
    }
}

/// The viewer's account of a rejection, without the occupant's identity.
fn site_refusal(rejection: &BuildRejection) -> SiteRefusal {
    match rejection {
        BuildRejection::OutOfBounds
        | BuildRejection::Blocked(PlacementFailureReason::OutOfBounds) => SiteRefusal::OutOfBounds,
        // Walkable ground is a condition of buildable ground (plan
        // `2026-11-18-contour-footprints` D-5), and a diagonal cliff's cut cell is neither (plan
        // `2026-12-02-diagonal-cliff-walkability` D-6); the viewer hears one reason for all.
        BuildRejection::Blocked(
            PlacementFailureReason::UnbuildableTerrain
            | PlacementFailureReason::UnpathableTerrain
            | PlacementFailureReason::DiagonalCliff,
        ) => SiteRefusal::UnbuildableTerrain,
        BuildRejection::Blocked(PlacementFailureReason::CliffLevelMismatch) => {
            SiteRefusal::CliffLevelMismatch
        }
        BuildRejection::Blocked(PlacementFailureReason::OverlapsRamp) => SiteRefusal::OverlapsRamp,
        BuildRejection::Blocked(PlacementFailureReason::OccupiedByStructure(_))
        | BuildRejection::RememberedStructure => SiteRefusal::KnownStructure,
        // A resource node is public, so a site on one hears the node rule's reason (plan
        // `2026-11-20-resource-footprints` D-5 P1, P2).
        BuildRejection::CoversResource
        | BuildRejection::Blocked(PlacementFailureReason::OccupiedByResource(_)) => {
            SiteRefusal::CoversResource
        }
        BuildRejection::ExtractorNeedsGas => SiteRefusal::ExtractorNeedsGas,
        BuildRejection::Unpowered => SiteRefusal::Unpowered,
        BuildRejection::NothingToServe => SiteRefusal::NothingToServe,
        BuildRejection::FlaggedSite { flag, .. } => match flag {
            PlacementFlag::NearResources => SiteRefusal::NearResources,
            PlacementFlag::Fogged => SiteRefusal::NotVisible,
            PlacementFlag::Creep => SiteRefusal::OnCreep,
        },
        BuildRejection::MissingFlag { flag, .. } => match flag {
            PlacementFlag::Creep => SiteRefusal::NeedsCreep,
            // A loaded catalog requires no other flag (`placement_requires` names only `Creep`),
            // so only an archetype edited in memory reaches these; it is the caller's error.
            PlacementFlag::NearResources | PlacementFlag::Fogged => SiteRefusal::InvalidRequest,
        },
        // Site checks raise none of these except the identity pair, which is the caller's error.
        BuildRejection::UnknownStructure(_)
        | BuildRejection::NotAStructure(_)
        | BuildRejection::MorphOnly(_)
        | BuildRejection::MissingPrerequisite(_)
        | BuildRejection::Minerals { .. }
        | BuildRejection::Gas { .. }
        | BuildRejection::Invariant(_)
        // Only a cast judged with the truth reports a unit on the site; the preview judges with
        // the viewer's knowledge and never does (plan `2026-12-02-creep` D-10).
        | BuildRejection::Obstructed => SiteRefusal::InvalidRequest,
    }
}

/// Whole ticks of an exact tick counter, rounded up; 0 for a counter at or below zero.
fn whole_ticks(ticks: SimScalar) -> u32 {
    ticks.saturating_ceil().saturating_to_u32()
}

/// The view of one hangar unit `entity` with state `state` and hangar `spec` (plan
/// `2026-12-01-death-spawns-and-hangar-commands` D-10). A docked count beyond `u8` cannot occur
/// (it is bounded by `max_count`) and saturates.
fn hangar_view(
    entity: EntityId,
    state: &crate::hangar::HangarState,
    spec: &sim_types::HangarSpec,
) -> HangarView {
    HangarView {
        entity,
        docked: u8::try_from(state.docked.len()).unwrap_or(u8::MAX),
        launched: state.launched,
        queued: state.queued,
        max_count: spec.max_count,
        queue_size: spec.queue_size,
        build_progress: state.build_progress,
        build_ticks: spec.build_ticks,
        auto_build: state.auto_build,
        auto_build_toggle: spec.auto_build_toggle,
    }
}
