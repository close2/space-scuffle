//! Structure construction: site admission, foundations and their completion.
//!
//! # The life of a building
//! 1. **Order.** `Build` is admitted against cost, tech, a capable builder and the site, all
//!    before anything changes. Nothing is paid yet; two orders may promise the same minerals.
//! 2. **Walk.** The builder walks to the edge of the site, or, if its `BuilderSpec` lays from
//!    the centre (the Drone analogue's, plan `2026-12-10-faction-construction` D-4), onto it.
//! 3. **Payment.** On arrival every check is repeated, and the foundation appears in one
//!    transaction with its payment. This is the moment resources are spent. If the site or
//!    the money has gone, the order ends with a [`TaskEventKind::BuildAbandoned`] event.
//!    The owner's idle units on the site walk off it first, and for others the builder waits
//!    a while (`production::site_clear`).
//! 4. **Raising.** Who advances the foundation is fixed when it is laid, in its record's
//!    [`Raising`] (plan `2026-12-10-faction-construction` D-2), by the builder's
//!    `BuilderSpec`. A maintained builder's (the SCV analogue's, 5.0.14 `PeonMaintained 1`)
//!    is raised by its builders: its countdown advances one tick for each tick a builder works
//!    at its edge, however many are there. A released builder's (the Probe analogue's,
//!    `PeonMaintained 0`) raises itself one tick per production phase, and its builder's
//!    `Build` ends as the foundation is laid (D-3). A consumed builder's (the Drone analogue's,
//!    `PeonHide 1`) raises itself too, and its builder is hidden inside it with no supply
//!    until it completes, is cancelled or dies (D-4, `production::consumed`). Hit points and
//!    shields rise with it from the row's `build_vital_start` of their maxima (a tenth by
//!    default, plan `2026-12-10-faction-construction` D-8, B-350; the whole for a structure that
//!    emerges at full life, plan `2026-12-09-nydus-network` D-8), and damage taken stays taken.
//!    Nothing regenerates until completion: life and shields move only with the work and with
//!    damage, and energy holds the archetype's start energy. Supply, weapons and production
//!    wait for completion.
//! 5. **Completion.** Each builder's `Construct` order ends. A builder at the edge of a gas
//!    extractor that has just completed, able to gather and with nothing queued behind its
//!    order, gathers from it instead (plan `2026-12-03-worker-to-unfinished-extractor` D-5).
//!    A foundation that raises itself reports its own completion (D-9). The builder hidden
//!    inside a consumed builder's foundation leaves the world (`PeonKillFinish 1`).
//!
//! # Interruptions
//! - **Builder lost or called away:** construction of a foundation raised by its builders
//!   pauses. The foundation keeps its progress, stays damageable and counts as a structure, and
//!   any capable unit resumes it with `Construct`. A foundation that raises itself never pauses,
//!   and `Construct` on it is refused (D-5).
//! - **Builder given other work** (`Build`, `Construct`, `Harvest`, `ReturnCargo`) with an
//!   unqueued order: the work waits behind the construction, and a `Build` goes to a selected
//!   worker with no building in hand first. Otherwise a player who orders several buildings with
//!   the same workers selected, or right-clicks the unfinished extractor or the minerals with
//!   them, takes the builder off, and the foundation stands at a few per cent. `Stop`, `Move`
//!   and attack orders still call it away.
//! - **`CancelConstruction`:** the foundation is removed through the normal death path and
//!   [`CONSTRUCTION_CANCEL_REFUND_PERCENT`] of its payment returns, unless its row is not
//!   `cancelable` (plan `2026-12-09-nydus-network` D-8), which refuses the whole command. A
//!   builder hidden inside comes back out at the site's centre with its supply.
//! - **Foundation destroyed:** nothing is refunded, and its builder's order ends. A builder
//!   hidden inside dies with it.
//!
//! # Invariants
//! - A foundation contributes no supply until it completes, so the supply ledger only ever
//!   counts finished providers.
//! - Admission and arrival run the same [`SimWorld::check_build`], differing only in whose
//!   [`Knowledge`] of structures counts. Money, tech, terrain and resources are judged alike.
//! - Admission answers from what the player knows, so refusing an order can never reveal a
//!   structure the player has not seen. The truth is applied on arrival, when the builder is
//!   there to see it.
//! - Sites never cover a resource node, except an extractor, which must cover a gas node.
//! - A site has no cell carrying a placement flag its structure refuses (plan
//!   `2026-11-19-footprint-flags` D-4): `NearResources` within a node's authored ring, `Fogged`
//!   where the player does not see now. The flags are derived on demand, never stored.

use super::site_clear::HELD_UP_SPEED;
use super::{PreparedSpawn, ProductionInvariant, STANDARD_SUPPLY_CAP};
use crate::catalog::VitalStartFactor;
use crate::economy::{Footprint, GameCommandError, GameCommandReceipt, TaskEventKind, TaskPlace};
use crate::world::presentation::StructureAlertRecord;
use crate::{SimWorld, UnitArchetype};
use sim_map::PlacementFailureReason;
use sim_types::Supply;
use sim_types::{
    AnimState, BuildApproach, BuilderSpec, EntityId, PeonRule, PlacementFlag, PlacementFlags,
    PlayerId, ResourceKind, ResourceNodeId, ShapeKind, SimScalar, SimVec2, Tick, UnitOrder,
    UnitTypeId, VisibilityState,
};
use thiserror::Error;

/// Whose knowledge of structures decides a site.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Knowledge {
    /// Every structure counts: the builder is at the site.
    Full,
    /// Only the player's own structures and those it remembers count.
    Player,
}

/// Share of a foundation's payment that `CancelConstruction` returns, rounded down.
pub const CONSTRUCTION_CANCEL_REFUND_PERCENT: u32 = 75;

/// An unfinished building's construction record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Construction {
    /// Worked 25 Hz ticks still needed.
    pub remaining_ticks: u32,
    /// Total worked ticks, from the catalog build time at placement.
    pub total_ticks: u32,
    /// Hit points gained per worked tick.
    pub hp_per_tick: SimScalar,
    /// Hit points the final worked tick adds beyond `hp_per_tick` to absorb rounding.
    pub final_hp_residue: SimScalar,
    /// Minerals paid at placement, the base of a cancellation refund.
    pub paid_minerals: u32,
    /// Gas paid at placement, the base of a cancellation refund.
    pub paid_gas: u32,
    /// Latest tick a builder advanced this foundation, so two builders cannot double its rate.
    pub last_worked_tick: Option<Tick>,
    /// Who advances this foundation (plan `2026-12-10-faction-construction` D-2): its builders
    /// at its edge, or the foundation itself on every production phase. Fixed at laying.
    pub raising: Raising,
    /// The builder hidden inside this foundation, if any (plan `2026-12-10-faction-construction`
    /// D-4: a `PeonRule::Consumed` builder, 5.0.14 `PeonHide`). `None` for every foundation a
    /// maintained or released builder or an ability lays.
    pub consumed_builder: Option<ConsumedBuilder>,
    /// Shields gained per worked tick (plan `2026-12-10-faction-construction` D-8, B-350): the
    /// shields a foundation lacks at laying spread over its worked ticks, as life is. Zero for a
    /// structure without shields.
    pub shields_per_tick: SimScalar,
    /// Shields the final worked tick adds beyond `shields_per_tick` to absorb rounding (D-8).
    pub final_shields_residue: SimScalar,
}

/// Who advances a foundation (plan `2026-12-10-faction-construction` D-2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Raising {
    /// A builder must work at the foundation's edge for every tick it advances (5.0.14
    /// `PeonMaintained 1`, the SCV's): construction pauses when none is there, and any capable
    /// unit of the faction resumes it with `Construct`.
    Builders,
    /// The foundation advances by itself on every production phase, with no builder (5.0.14
    /// `PeonMaintained 0`: the Probe's warp-in, the Drone's morph and a structure an ability
    /// lays). `Construct` on it is refused.
    Itself,
}

/// The builder hidden inside a foundation it became (plan `2026-12-10-faction-construction`
/// D-4; 5.0.14 `PeonHide 1`, `PeonKillFinish 1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConsumedBuilder {
    /// The hidden unit.
    pub unit: EntityId,
    /// Whether the unit comes back out when the foundation leaves the world: set by a cancel;
    /// otherwise the unit dies with its foundation, or is removed at completion.
    pub release: bool,
}

impl Construction {
    /// Whether this foundation advances by itself, with no builder ([`Raising::Itself`]): a
    /// Probe's warp-in, a Drone's morph or a structure an ability lays. Presentation reads it
    /// (plan `2026-12-10-faction-construction` D-11): `Construct` on such a foundation is
    /// refused, so the client never offers it.
    #[must_use]
    pub fn raises_itself(&self) -> bool {
        self.raising == Raising::Itself
    }

    /// Whether a builder advanced this foundation on `latest_tick`, the world's latest simulated
    /// tick (`SimWorld::current_tick` between steps): someone is working at it now, rather than
    /// it standing paused. Presentation reads it to choose a right click's order on one's own
    /// unfinished extractor (plan `2026-12-03-worker-to-unfinished-extractor` D-6).
    #[must_use]
    pub fn is_worked_on(&self, latest_tick: Tick) -> bool {
        self.last_worked_tick == Some(latest_tick)
    }

    /// Hit points this construction has built so far on a structure whose maximum is `max_hp`:
    /// the health an unhurt foundation has now. A foundation is laid with health `max_hp` less
    /// what its worked ticks add (every tick `hp_per_tick`, the last also `final_hp_residue`),
    /// so what it has built is `max_hp` less what its `remaining_ticks` would still add. An
    /// upgrade that raises `max_hp` raises health by as much, so the identity survives it.
    ///
    /// Presentation reads it (the dome's damage look measures health against it, B-210); the
    /// simulation's own growth is `SimWorld::work_on_foundation`'s.
    #[must_use]
    pub fn built_hp(&self, max_hp: SimScalar) -> SimScalar {
        if self.remaining_ticks == 0 {
            return max_hp;
        }
        let remaining = i32::try_from(self.remaining_ticks).unwrap_or(i32::MAX);
        max_hp - self.final_hp_residue - self.hp_per_tick * SimScalar::from_i32(remaining)
    }

    /// Shields this construction has built so far on a structure whose maximum shields are
    /// `max_shields` (plan `2026-12-10-faction-construction` D-8, B-350): the shields an unhurt
    /// foundation has now, `max_shields` less what its `remaining_ticks` would still add (every
    /// tick `shields_per_tick`, the last also `final_shields_residue`). It mirrors
    /// [`Self::built_hp`] for presentation; the simulation's own growth is
    /// `SimWorld::work_on_foundation`'s.
    #[must_use]
    pub fn built_shields(&self, max_shields: SimScalar) -> SimScalar {
        if self.remaining_ticks == 0 {
            return max_shields;
        }
        let remaining = i32::try_from(self.remaining_ticks).unwrap_or(i32::MAX);
        max_shields
            - self.final_shields_residue
            - self.shields_per_tick * SimScalar::from_i32(remaining)
    }
}

/// How one vital of a foundation grows (plan `2026-12-10-faction-construction` D-8): the value it
/// is laid with, what each worked tick adds and what the final tick adds beyond that.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct VitalGrowth {
    /// The vital at laying: `factor` of the maximum.
    start: SimScalar,
    /// Gained on every worked tick.
    per_tick: SimScalar,
    /// Added by the final worked tick beyond `per_tick`, so the last tick reaches the maximum
    /// exactly.
    final_residue: SimScalar,
}

impl VitalGrowth {
    /// The growth of a vital of maximum `max` that starts at `factor` of it and is built over
    /// `ticks` worked ticks (at least one). Life and shields share it, so both start at the
    /// same fraction (5.0.14 `VitalStartFactor`, one field for both; plan
    /// `2026-12-09-nydus-network` D-8) and reach their maxima on the same tick.
    fn of(max: SimScalar, factor: VitalStartFactor, ticks: u32) -> Self {
        let start = factor.of(max);
        let gained = max - start;
        let divisor = i32::try_from(ticks.max(1)).unwrap_or(i32::MAX);
        let per_tick = gained / SimScalar::from_i32(divisor);
        Self {
            start,
            per_tick,
            final_residue: gained - per_tick * SimScalar::from_i32(divisor),
        }
    }
}

/// Why a structure cannot be started, at admission or on the builder's arrival.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum BuildRejection {
    /// The identity is not in the catalog.
    #[error("unknown structure {0:?}")]
    UnknownStructure(UnitTypeId),
    /// The identity is a mobile unit, which `Produce` trains.
    #[error("{0:?} is not a structure")]
    NotAStructure(UnitTypeId),
    /// The structure comes into being only by a morph (plan
    /// `2026-12-02-morphs-larva-warpin-power` D-3).
    #[error("{0:?} is reached only by a morph")]
    MorphOnly(UnitTypeId),
    /// A completed prerequisite structure is absent.
    #[error("missing prerequisite structure {0:?}")]
    MissingPrerequisite(UnitTypeId),
    /// Minerals are insufficient.
    #[error("insufficient minerals: need {required}, have {available}")]
    Minerals {
        /// Required minerals.
        required: u32,
        /// Current minerals.
        available: u32,
    },
    /// Gas is insufficient.
    #[error("insufficient gas: need {required}, have {available}")]
    Gas {
        /// Required gas.
        required: u32,
        /// Current gas.
        available: u32,
    },
    /// The footprint is outside the map.
    #[error("site lies outside the map")]
    OutOfBounds,
    /// Terrain or an existing structure refuses the footprint.
    #[error("site is blocked: {0:?}")]
    Blocked(PlacementFailureReason),
    /// The player remembers a structure here and has not seen the site empty since.
    #[error("site holds a remembered structure")]
    RememberedStructure,
    /// A non-extractor footprint would bury a resource node.
    #[error("site covers a resource node")]
    CoversResource,
    /// An extractor must stand on a gas node and on no mineral node.
    #[error("an extractor needs a gas node under it")]
    ExtractorNeedsGas,
    /// A cell of the site carries a placement flag the structure refuses (plan
    /// `2026-11-19-footprint-flags` D-4). The first such cell, by `y` then `x`, and its lowest
    /// refused flag in [`PlacementFlag`] order.
    #[error("site cell {cell:?} is {flag:?}, which the structure refuses")]
    FlaggedSite {
        /// The refused flag.
        flag: PlacementFlag,
        /// The cell, in grid cells.
        cell: (u32, u32),
    },
    /// A cell of the site lacks a placement flag the structure requires (plan
    /// `2026-12-02-creep` D-6: the Zerg footprints require `Creep`). The first such cell, by `y`
    /// then `x`, and its lowest missing flag in [`PlacementFlag`] order. A cell that carries a
    /// refused flag is reported as [`Self::FlaggedSite`] first.
    #[error("site cell {cell:?} is not {flag:?}, which the structure requires")]
    MissingFlag {
        /// The required flag the cell lacks.
        flag: PlacementFlag,
        /// The cell, in grid cells.
        cell: (u32, u32),
    },
    /// The structure is a power user and the site's centre lacks its `place_level` of the
    /// player's power (plan `2026-12-02-morphs-larva-warpin-power` D-12; 5.0.14
    /// `PlacementMinPowerLevel`).
    #[error("site is not powered")]
    Unpowered,
    /// The structure is a module that adds production lines ([`sim_types::ExtraLinesSpec`]), and
    /// the site touches no structure of the player's that it could serve and that has no module.
    #[error("site touches no structure the module could serve")]
    NothingToServe,
    /// A ground unit stands on the site of a structure an ability lays (plan `2026-12-02-creep`
    /// D-10): the cast is refused rather than lay a foundation on the unit. A worker's `Build`
    /// waits for the site to clear instead and never reports it.
    #[error("a unit stands on the site")]
    Obstructed,
    /// Authoritative state is malformed.
    #[error(transparent)]
    Invariant(#[from] ProductionInvariant),
}

impl SimWorld {
    /// The footprint `structure_type` would have with its minimum corner at the given cell.
    pub(crate) fn site_of(
        &self,
        structure_type: UnitTypeId,
        cell_x: u32,
        cell_y: u32,
    ) -> Result<Footprint, BuildRejection> {
        let arch = self
            .catalog
            .get(structure_type)
            .map_err(|_| BuildRejection::UnknownStructure(structure_type))?;
        let ShapeKind::BuildingDome {
            footprint_w,
            footprint_h,
            ..
        } = arch.shape
        else {
            return Err(BuildRejection::NotAStructure(structure_type));
        };
        if u64::from(cell_x) + u64::from(footprint_w) > u64::from(self.map.width())
            || u64::from(cell_y) + u64::from(footprint_h) > u64::from(self.map.height())
        {
            return Err(BuildRejection::OutOfBounds);
        }
        Ok(Footprint {
            left: cell_x,
            bottom: cell_y,
            width: u32::from(footprint_w),
            height: u32::from(footprint_h),
        })
    }

    /// Everything `player` needs to start `structure_type` here, apart from a builder.
    ///
    /// `knowledge` decides which structures count against the site; everything else is the
    /// same at admission and on arrival.
    fn check_build(
        &self,
        player: PlayerId,
        structure_type: UnitTypeId,
        cell_x: u32,
        cell_y: u32,
        knowledge: Knowledge,
    ) -> Result<Footprint, BuildRejection> {
        let site = self.site_of(structure_type, cell_x, cell_y)?;
        let resources = self
            .player_resources
            .get(player)
            .ok_or(ProductionInvariant::InvalidPlayer { player })?;
        let arch = self
            .catalog
            .get(structure_type)
            .map_err(|_| BuildRejection::UnknownStructure(structure_type))?;
        if arch.morph_only {
            return Err(BuildRejection::MorphOnly(structure_type));
        }
        if let Some(missing) =
            self.missing_prerequisite(player, structure_type, &arch.requires_structures)?
        {
            return Err(BuildRejection::MissingPrerequisite(missing));
        }
        Self::check_affordable(resources, arch)?;
        self.check_site(player, arch, site, knowledge)?;
        Ok(site)
    }

    /// Whether `resources` pay for `arch`'s minerals and gas, minerals first. The one cost rule
    /// a worker's `Build` and a laid structure's cast share (plan `2026-12-09-nydus-network`
    /// D-7).
    ///
    /// # Errors
    /// [`BuildRejection::Minerals`] or [`BuildRejection::Gas`] naming the shortfall.
    pub(crate) fn check_affordable(
        resources: &crate::world::PlayerResources,
        arch: &UnitArchetype,
    ) -> Result<(), BuildRejection> {
        if resources.minerals < arch.mineral_cost {
            return Err(BuildRejection::Minerals {
                required: arch.mineral_cost,
                available: resources.minerals,
            });
        }
        if resources.gas < arch.gas_cost {
            return Err(BuildRejection::Gas {
                required: arch.gas_cost,
                available: resources.gas,
            });
        }
        Ok(())
    }

    /// Whether `site` suits `arch`, with `knowledge` deciding which structures count.
    ///
    /// Terrain and the position and kind of every node are public, so they are always judged.
    pub(crate) fn check_site(
        &self,
        player: PlayerId,
        arch: &UnitArchetype,
        site: Footprint,
        knowledge: Knowledge,
    ) -> Result<(), BuildRejection> {
        self.check_site_excluding(player, arch, site, knowledge, PlacementFlags::empty())
    }

    /// [`Self::check_site`] with the placement flags in `extra_excludes` refused besides the
    /// structure's own (a `PlaceStructure` ability's `site_excludes`, plan `2026-12-02-creep`
    /// D-10).
    pub(crate) fn check_site_excluding(
        &self,
        player: PlayerId,
        arch: &UnitArchetype,
        site: Footprint,
        knowledge: Knowledge,
        extra_excludes: PlacementFlags,
    ) -> Result<(), BuildRejection> {
        let width = self.map.width() as usize;
        // Placement reads both memories (plan `2026-12-15-swarm-playable` Amendment 1): a
        // remembered open footprint is unbuildable though walkable.
        let memories = [
            self.known_blocked_cells.get(player),
            self.known_unbuildable_cells.get(player),
        ];
        let remembered = |cell_x: u32, cell_y: u32| {
            let index = cell_y as usize * width + cell_x as usize;
            memories
                .iter()
                .flatten()
                .any(|cells| cells.get(index).copied().unwrap_or(false))
        };
        let counts = |cell_x: u32, cell_y: u32, occupant: EntityId| match knowledge {
            Knowledge::Full => true,
            // Ownership comes first: on tick zero the player has seen nothing yet.
            Knowledge::Player => {
                self.entities
                    .get(&occupant)
                    .is_some_and(|structure| structure.owner == player)
                    || remembered(cell_x, cell_y)
            }
        };
        // The node rule runs first and keeps its reasons (plan `2026-11-20-resource-footprints`
        // D-5 P2): nodes are public, so the grid's resource occupant is never what a player hears.
        let over_node = self.site_node(arch, site)?;
        #[expect(
            clippy::cast_possible_truncation,
            reason = "footprint sides were read from u8 fields in site_of"
        )]
        let grid = if over_node.is_some() {
            // An extractor exactly over a standing geyser: the node's cells are open, buildable
            // ground it was placed on, so only a structure on them refuses the site.
            self.site_structure(site, counts)
        } else {
            self.map.can_place_building_where(
                site.left,
                site.bottom,
                site.width as u8,
                site.height as u8,
                counts,
            )
        };
        grid.map_err(|error| match error {
            sim_map::MapError::PlacementBlocked { reason, .. } => BuildRejection::Blocked(reason),
            _ => BuildRejection::OutOfBounds,
        })?;
        // The landing point of a cliff jump in progress is reserved against structures from
        // launch to the end of post-land (plan `2026-12-10-cliff-walkers-and-jumpers` Amendment
        // 1 C-3). Judged on the truth only, where the site is placed: a preview under the
        // player's knowledge does not read other players' jumps.
        if knowledge == Knowledge::Full {
            if let Some(jumper) =
                self.landing_reserved_against(|land, radius| site_meets_disc(site, land, radius))
            {
                return Err(BuildRejection::Blocked(
                    PlacementFailureReason::OccupiedByStructure(jumper),
                ));
            }
        }
        if knowledge == Knowledge::Player {
            // A remembered structure stands until the player sees the cell empty. Answering from
            // the truth here would reveal, from any distance, that it had gone.
            let forgotten = (site.bottom..site.bottom + site.height)
                .any(|y| (site.left..site.left + site.width).any(|x| remembered(x, y)));
            if forgotten {
                return Err(BuildRejection::RememberedStructure);
            }
        }
        self.check_flags(
            player,
            arch.placement_excludes | extra_excludes,
            arch.placement_requires,
            site,
        )?;
        // A power user needs its place level at the site's centre (plan
        // `2026-12-02-morphs-larva-warpin-power` D-12). A player always knows its own fields, so
        // every knowledge judges power alike: the preview, admission and arrival.
        if let Some(user) = arch.capabilities.power_user {
            if !self.placement_powered(player, user, site.centre()) {
                return Err(BuildRejection::Unpowered);
            }
        }
        match &arch.capabilities.extra_lines {
            Some(spec) if self.partner_at(player, spec, site).is_none() => {
                Err(BuildRejection::NothingToServe)
            }
            _ => Ok(()),
        }
    }

    /// The node rule of a site (plan `2026-11-20-resource-footprints` D-5 P2): a site may not
    /// cover any cell of a standing node, except that a gas extractor must cover exactly one
    /// standing gas node's footprint. Returns that node for an extractor.
    fn site_node(
        &self,
        arch: &UnitArchetype,
        site: Footprint,
    ) -> Result<Option<ResourceNodeId>, BuildRejection> {
        let mut over = None;
        for (index, node) in (0_u32..).zip(self.map.resources()) {
            let Some(placed) = node.placed else {
                continue;
            };
            let cells = placed.footprint;
            let meets = (cells.top_left.1..cells.top_left.1 + u32::from(cells.height)).any(|y| {
                (cells.top_left.0..cells.top_left.0 + u32::from(cells.width))
                    .any(|x| site.contains_cell((x, y)))
            });
            if !meets {
                continue;
            }
            if !arch.capabilities.is_gas_extractor {
                return Err(BuildRejection::CoversResource);
            }
            let exact = (site.left, site.bottom, site.width, site.height)
                == (
                    cells.top_left.0,
                    cells.top_left.1,
                    u32::from(cells.width),
                    u32::from(cells.height),
                );
            if node.kind != ResourceKind::Gas || !exact || over.is_some() {
                return Err(BuildRejection::ExtractorNeedsGas);
            }
            over = Some(ResourceNodeId(index));
        }
        if arch.capabilities.is_gas_extractor && over.is_none() {
            return Err(BuildRejection::ExtractorNeedsGas);
        }
        Ok(over)
    }

    /// Whether a structure `counts` refuses stands on a cell of `site`, as the grid check
    /// reports it.
    fn site_structure(
        &self,
        site: Footprint,
        counts: impl Fn(u32, u32, EntityId) -> bool,
    ) -> sim_map::Result<()> {
        for y in site.bottom..site.bottom + site.height {
            for x in site.left..site.left + site.width {
                if let Some(occupant) = self.map.cell(x, y)?.occupying_structure {
                    if counts(x, y, occupant) {
                        return Err(sim_map::MapError::PlacementBlocked {
                            cell_x: site.left,
                            cell_y: site.bottom,
                            reason: PlacementFailureReason::OccupiedByStructure(occupant),
                        });
                    }
                }
            }
        }
        Ok(())
    }

    /// Whether any cell of `site` carries a placement flag in `refused`, or lacks one in
    /// `required`, for `player`.
    ///
    /// A cell carries the flags every standing resource node's ring applies on it (nodes are
    /// public; a mined-out field that has left the map applies nothing, plan
    /// `2026-11-20-resource-footprints` D-5 P3), `Fogged` when `player` does not see it now, and
    /// `Creep` when the creep field has creep on it (creep is neutral and judged from the truth,
    /// like the nodes; plan `2026-12-02-creep` D-6). Knowledge of the site's structures plays no
    /// part: the flags are the same at admission, on arrival and in the preview. Cells are
    /// visited by `y` then `x`, and a cell's refused flag is reported before its missing one, so
    /// the reported cell and flag are deterministic.
    ///
    /// 5.0.14's `Masked` (a cell not yet explored, refused by every footprint's `Check`) has no
    /// flag of its own: a melee map reveals all its terrain at the start, so no cell of a match
    /// is unexplored, and an `Unexplored` cell counts as not seen for `Fogged` (B-148, closed).
    fn check_flags(
        &self,
        player: PlayerId,
        refused: PlacementFlags,
        required: PlacementFlags,
        site: Footprint,
    ) -> Result<(), BuildRejection> {
        let judged = refused | required;
        if judged.is_empty() {
            return Ok(());
        }
        let rules = self.catalog.placement_rules();
        let vision = if judged.has(PlacementFlag::Fogged) {
            Some(
                self.vision_maps
                    .get(player)
                    .ok_or(ProductionInvariant::InvalidPlayer { player })?,
            )
        } else {
            None
        };
        let creep = judged
            .has(PlacementFlag::Creep)
            .then(|| self.creep().field());
        for y in site.bottom..site.bottom + site.height {
            for x in site.left..site.left + site.width {
                let mut flags = PlacementFlags::empty();
                for node in self.map.resources().iter().filter(|n| n.placed.is_some()) {
                    if let Some(reach) = rules.reach(node.kind) {
                        let dx = i64::from(x) - i64::from(node.cell.0);
                        let dy = i64::from(y) - i64::from(node.cell.1);
                        if reach.applies.intersects(judged) && reach.covers(dx, dy) {
                            flags |= reach.applies;
                        }
                    }
                }
                if vision.is_some_and(|map| map.visibility_at(x, y) != VisibilityState::Visible) {
                    flags |= PlacementFlags::FOGGED;
                }
                if creep.is_some_and(|field| field.has_creep(x, y)) {
                    flags |= PlacementFlags::CREEP;
                }
                if let Some(flag) = (flags & refused).first() {
                    return Err(BuildRejection::FlaggedSite { flag, cell: (x, y) });
                }
                if let Some(flag) = required.difference(flags).first() {
                    return Err(BuildRejection::MissingFlag { flag, cell: (x, y) });
                }
            }
        }
        Ok(())
    }

    /// Admits a `Build` order for the nearest capable selected unit, one with no building in hand
    /// before one that has ([`SimWorld::nearest_recipient`]); a builder raising a foundation
    /// finishes it first ([`SimWorld::commit_work_order`]).
    ///
    /// The site is judged by what `player` knows, so a hidden structure takes the order and
    /// ends it on arrival. A builder must satisfy [`UnitArchetype::can_raise`]. Only that one
    /// unit takes the order; the rest of the selection is left alone. Nothing is paid yet.
    pub(crate) fn admit_build(
        &mut self,
        player: PlayerId,
        recipients: &[EntityId],
        order: &UnitOrder,
        queue: bool,
    ) -> Result<GameCommandReceipt, GameCommandError> {
        let &UnitOrder::Build {
            structure_type,
            cell_x,
            cell_y,
        } = order
        else {
            return Err(GameCommandError::UnsupportedOrder);
        };
        self.validate_selection(player, recipients)?;
        let site = self.check_build(player, structure_type, cell_x, cell_y, Knowledge::Player)?;
        let structure = self
            .catalog
            .get(structure_type)
            .map_err(|_| BuildRejection::UnknownStructure(structure_type))?;
        let builder = self
            .nearest_recipient(recipients, site, None, |arch| arch.can_raise(structure))
            .ok_or(GameCommandError::NoCapableBuilder)?;
        self.commit_work_order(builder, order.clone(), queue)?;
        Ok(GameCommandReceipt::Accepted { recipients: 1 })
    }

    /// Admits a `Construct` order: the nearest capable selected unit resumes a foundation.
    pub(crate) fn admit_construct(
        &mut self,
        player: PlayerId,
        recipients: &[EntityId],
        foundation: EntityId,
        queue: bool,
    ) -> Result<GameCommandReceipt, GameCommandError> {
        self.validate_selection(player, recipients)?;
        let target = self
            .entities
            .get(&foundation)
            .filter(|target| target.owner == player && target.is_alive())
            .filter(|target| target.construction.is_some())
            .ok_or(GameCommandError::NotAFoundation(foundation))?;
        // Plan `2026-12-10-faction-construction` D-5: nobody works a foundation that raises
        // itself.
        if target
            .construction
            .is_some_and(|record| record.raising == Raising::Itself)
        {
            return Err(GameCommandError::RaisesItself(foundation));
        }
        let faction = self
            .catalog
            .get(target.unit_type_id)
            .map_err(|_| GameCommandError::NotAFoundation(foundation))?
            .faction;
        let site = self
            .map
            .structures()
            .get(&foundation)
            .map(Footprint::of_structure)
            .ok_or(GameCommandError::NotAFoundation(foundation))?;
        let builder = self
            .nearest_recipient(recipients, site, Some(foundation), |arch| {
                arch.capabilities.can_construct() && arch.faction == faction
            })
            .ok_or(GameCommandError::NoCapableBuilder)?;
        self.commit_work_order(builder, UnitOrder::Construct { foundation }, queue)?;
        Ok(GameCommandReceipt::Accepted { recipients: 1 })
    }

    /// Abandons the selected foundations, returning the documented share of their payment.
    ///
    /// All-or-nothing: if any selection is not this player's foundation, none is cancelled.
    pub(crate) fn cancel_foundations(
        &mut self,
        player: PlayerId,
        recipients: &[EntityId],
    ) -> Result<GameCommandReceipt, GameCommandError> {
        let slot = self.validate_selection(player, recipients)?;
        let mut economy = self.player_resources[slot];
        let mut refund = (0_u32, 0_u32);
        let share = |paid: u32| {
            let scaled = u64::from(paid) * u64::from(CONSTRUCTION_CANCEL_REFUND_PERCENT) / 100;
            u32::try_from(scaled).unwrap_or(u32::MAX)
        };
        let mut cancelled = Vec::with_capacity(recipients.len());
        for &id in recipients {
            if cancelled.contains(&id) {
                continue;
            }
            let entity = self
                .entities
                .get(&id)
                .filter(|entity| entity.construction.is_some())
                .ok_or(GameCommandError::NotAFoundation(id))?;
            // A row that may not be cancelled refuses the whole command (plan
            // `2026-12-09-nydus-network` D-8; 5.0.14 `Cancelable 0` on the Worm's build).
            if self
                .catalog
                .get(entity.unit_type_id)
                .is_ok_and(|arch| !arch.foundation.cancelable)
            {
                return Err(GameCommandError::NotCancelable(id));
            }
            let Some(record) = entity.construction else {
                return Err(GameCommandError::NotAFoundation(id));
            };
            let overflow = ProductionInvariant::Arithmetic {
                operation: "construction refund",
            };
            refund.0 = refund
                .0
                .checked_add(share(record.paid_minerals))
                .ok_or_else(|| overflow.clone())?;
            refund.1 = refund
                .1
                .checked_add(share(record.paid_gas))
                .ok_or_else(|| overflow.clone())?;
            cancelled.push(id);
        }
        let overflow = ProductionInvariant::Arithmetic {
            operation: "construction refund",
        };
        economy.minerals = economy
            .minerals
            .checked_add(refund.0)
            .ok_or_else(|| overflow.clone())?;
        economy.gas = economy.gas.checked_add(refund.1).ok_or(overflow)?;
        for id in cancelled {
            // The normal reap removes it this tick, releasing the footprint and any watcher,
            // and returns the builder hidden inside, if any (D-4).
            if let Some(entity) = self.entities.get_mut(&id) {
                entity.hp = SimScalar::ZERO;
                if let Some(builder) = entity
                    .construction
                    .as_mut()
                    .and_then(|record| record.consumed_builder.as_mut())
                {
                    builder.release = true;
                }
            }
        }
        self.player_resources[slot] = economy;
        Ok(GameCommandReceipt::Refunded {
            minerals: refund.0,
            gas: refund.1,
        })
    }

    /// Prepares a foundation: a spawn with no provider credit and a construction record.
    fn prepare_foundation(
        &self,
        structure_type: UnitTypeId,
        owner: PlayerId,
        site: Footprint,
        raising: Raising,
    ) -> Result<PreparedSpawn, ProductionInvariant> {
        let mut prepared =
            self.prepare_spawn(structure_type, owner, site.centre(), Supply::ZERO)?;
        let arch = self.catalog.get(structure_type).map_err(|_| {
            ProductionInvariant::MissingArchetype {
                entity: prepared.entity.id,
                unit_type: structure_type,
            }
        })?;
        prepared.economy.supply_provided_total = prepared
            .economy
            .supply_provided_total
            .checked_sub(arch.supply_provided)
            .ok_or(ProductionInvariant::Arithmetic {
                operation: "foundation provider credit",
            })?;
        prepared.economy.supply_max = prepared
            .economy
            .supply_provided_total
            .min(STANDARD_SUPPLY_CAP);
        // check_build proved both costs affordable against these same reserves.
        prepared.economy.minerals -= arch.mineral_cost;
        prepared.economy.gas -= arch.gas_cost;

        let entity = &mut prepared.entity;
        // The pair is made with the foundation, so a second module laid in this tick is refused.
        entity.serves = arch
            .capabilities
            .extra_lines
            .as_ref()
            .and_then(|spec| self.partner_at(owner, spec, site));
        let ticks = arch.build_time_ticks;
        // Life and shields start at the row's `build_vital_start` of their maxima and rise with
        // each worked tick (plan `2026-12-10-faction-construction` D-8, B-350; 5.0.14
        // `VitalStartFactor Life 0.1`, `Shields 0.1`).
        let factor = arch.foundation.build_vital_start;
        let life = VitalGrowth::of(entity.max_hp, factor, ticks);
        let shields = VitalGrowth::of(arch.max_shields, factor, ticks);
        entity.hp = life.start;
        entity.shields = shields.start;
        entity.is_completed = false;
        entity.captured_supply_provided = Supply::ZERO;
        entity.current_anim = AnimState::Constructing;
        entity.construction = Some(Construction {
            remaining_ticks: ticks,
            total_ticks: ticks,
            hp_per_tick: life.per_tick,
            final_hp_residue: life.final_residue,
            paid_minerals: arch.mineral_cost,
            paid_gas: arch.gas_cost,
            last_worked_tick: None,
            raising,
            consumed_builder: None,
            shields_per_tick: shields.per_tick,
            final_shields_residue: shields.final_residue,
        });
        Ok(prepared)
    }

    /// Lays the foundation and takes its payment in one transaction. `raising` says who advances
    /// it (plan `2026-12-10-faction-construction` D-2): its builders for a maintained builder's
    /// `Build`, itself for a released or consumed builder's and for an ability's cast.
    pub(crate) fn place_foundation(
        &mut self,
        structure_type: UnitTypeId,
        owner: PlayerId,
        site: Footprint,
        raising: Raising,
    ) -> Result<EntityId, BuildRejection> {
        let prepared = self.prepare_foundation(structure_type, owner, site, raising)?;
        // The foundation takes the structure's cells and cuts its catalog shape (plan
        // `2026-11-18-contour-footprints` D-2).
        let Ok(ShapeKind::BuildingDome { shape, .. }) =
            self.catalog.get(structure_type).map(|arch| arch.shape)
        else {
            return Err(BuildRejection::NotAStructure(structure_type));
        };
        #[expect(
            clippy::cast_possible_truncation,
            reason = "footprint sides were read from u8 fields in site_of"
        )]
        let footprint = sim_map::StructureFootprint {
            width: site.width as u8,
            height: site.height as u8,
            shape,
        };
        let extractor = self
            .catalog
            .get(structure_type)
            .is_ok_and(|arch| arch.capabilities.is_gas_extractor);
        self.place_structure_cells(
            prepared.entity.id,
            extractor,
            (site.left, site.bottom),
            footprint,
        )
        .map_err(|_| BuildRejection::OutOfBounds)?;
        let id = self.commit_spawn(prepared);
        // A town hall rallies itself when it is created (plan `2026-11-23-production-queue` D-7).
        self.apply_auto_rally(id);
        self.pathfinder.recompute_clearance(&self.map);
        Ok(id)
    }

    /// Whether `entity` is a living ground body whose terrain disc overlaps `site`: a structure
    /// meets a unit at its terrain radius (plan `2026-11-18-inner-radius` T8).
    pub(crate) fn stands_on(&self, entity: &crate::Entity, site: Footprint) -> bool {
        if !entity.is_alive() || entity.is_hidden() {
            return false;
        }
        self.catalog.get(entity.unit_type_id).is_ok_and(|arch| {
            crate::movement::MovementLayer::from_mover(entity.locomotion(arch).mover_type)
                == crate::movement::MovementLayer::Ground
                && !matches!(arch.shape, ShapeKind::BuildingDome { .. })
                && site
                    .gap(entity.position)
                    .is_some_and(|gap| gap < entity.locomotion(arch).terrain_radius)
        })
    }

    /// One tick of a `Build` order at the front of `id`'s queue.
    pub(crate) fn step_build(
        &mut self,
        id: EntityId,
        structure_type: UnitTypeId,
        cell_x: u32,
        cell_y: u32,
    ) {
        let Some(owner) = self.entities.get(&id).map(|actor| actor.owner) else {
            return;
        };
        let site = match self.site_of(structure_type, cell_x, cell_y) {
            Ok(site) => site,
            Err(reason) => {
                self.end_task(id, Some(TaskEventKind::BuildAbandoned(reason)));
                return;
            }
        };
        let spec = self.builder_spec(id);
        let from_centre = spec.is_some_and(|spec| spec.approach == BuildApproach::Centre);
        if !from_centre
            && self
                .entities
                .get(&id)
                .is_some_and(|actor| self.stands_on(actor, site))
        {
            // The builder has wandered onto its own site: step off before laying anything.
            self.leave_footprint(id, site);
            return;
        }
        let approach = if from_centre {
            self.approach_site_centre(id, site)
        } else {
            self.approach_footprint(id, site, Self::approach_edge)
        };
        match approach {
            crate::economy::Approach::Walking => return,
            crate::economy::Approach::Unreachable => {
                self.give_up_site(id, site, TaskEventKind::Unreachable(TaskPlace::Site));
                return;
            }
            crate::economy::Approach::Arrived => {}
        }
        if let Err(reason) =
            self.check_build(owner, structure_type, cell_x, cell_y, Knowledge::Full)
        {
            self.give_up_site(id, site, TaskEventKind::BuildAbandoned(reason));
            return;
        }
        // A builder that lays from the centre stands on its own site and is about to be hidden
        // inside it, so it never obstructs it (D-4); every other body does.
        // The owner's idle units are sent off it.
        if self.site_is_held(id, site, from_centre) {
            return;
        }
        if spec.is_some_and(|spec| spec.peon == PeonRule::Consumed) {
            // The builder becomes the foundation (D-4).
            self.lay_consumed_foundation(id, structure_type, owner, site);
            return;
        }
        let raising = Self::raising_of(spec);
        match self.place_foundation(structure_type, owner, site, raising) {
            // A maintained builder stays to work the foundation it laid.
            Ok(foundation) if raising == Raising::Builders => {
                self.replace_task_order(id, UnitOrder::Construct { foundation });
            }
            // A released builder is free at once (D-3; 5.0.14 `PeonMaintained 0`, Q0207 U-27):
            // its order ends with no event, and the next order in its queue starts on its next
            // task step.
            Ok(_) => self.end_task(id, None),
            Err(reason) => {
                if let BuildRejection::Invariant(source) = &reason {
                    self.report_production_failure(source.clone());
                }
                self.give_up_site(id, site, TaskEventKind::BuildAbandoned(reason));
            }
        }
    }

    /// The `BuilderSpec` of builder `id`'s archetype, if it has one (D-1).
    fn builder_spec(&self, id: EntityId) -> Option<BuilderSpec> {
        self.entities
            .get(&id)
            .and_then(|actor| self.catalog.get(actor.unit_type_id).ok())
            .and_then(|arch| arch.capabilities.builder)
    }

    /// Who advances a foundation laid by a builder with `spec` (plan
    /// `2026-12-10-faction-construction` D-2 to D-4): a `Released` or `Consumed` builder's
    /// foundation raises itself, a `Maintained` builder's is raised by its builders. A unit
    /// with no spec cannot hold an admitted `Build`; it is answered as a maintained builder.
    fn raising_of(spec: Option<BuilderSpec>) -> Raising {
        match spec.map(|spec| spec.peon) {
            Some(PeonRule::Released | PeonRule::Consumed) => Raising::Itself,
            Some(PeonRule::Maintained) | None => Raising::Builders,
        }
    }

    /// Walks builder `id`, which lays from the site's centre (`BuildApproach::Centre`, 5.0.14
    /// `RangeIncludesBuilding 0`), onto `site`, reporting how that stands this tick (D-4). It
    /// has arrived once its centre lies inside the footprint (`Footprint::contains`). A site
    /// whose centre cell no ground unit can stand on (a gas node under an extractor) is
    /// approached at its edge as an edge builder's is, and the builder is set at the centre
    /// when it lays the foundation.
    fn approach_site_centre(&mut self, id: EntityId, site: Footprint) -> crate::economy::Approach {
        let centre = site.centre();
        let cell = (site.left + site.width / 2, site.bottom + site.height / 2);
        if !self.cell_is_walkable(cell.0, cell.1) {
            return self.approach_footprint(id, site, Self::approach_edge);
        }
        let Some(actor) = self.entities.get(&id) else {
            return crate::economy::Approach::Unreachable;
        };
        if site.contains(actor.position) {
            self.halt_task(id);
            return crate::economy::Approach::Arrived;
        }
        if actor.task.goal.is_some() {
            return crate::economy::Approach::Walking;
        }
        if actor.task.legs >= crate::economy::MAX_TASK_LEGS {
            return crate::economy::Approach::Unreachable;
        }
        self.set_task_goal(id, centre);
        crate::economy::Approach::Walking
    }

    /// One tick of a `Construct` order at the front of `id`'s queue.
    pub(crate) fn step_construct(&mut self, id: EntityId, foundation: EntityId) {
        let Some(owner) = self.entities.get(&id).map(|actor| actor.owner) else {
            return;
        };
        let workable = self
            .entities
            .get(&foundation)
            .filter(|target| target.owner == owner && target.is_alive());
        let Some(target) = workable else {
            self.end_task(id, Some(TaskEventKind::FoundationLost));
            return;
        };
        let finished = target.construction.is_none();
        let Some(site) = self
            .map
            .structures()
            .get(&foundation)
            .map(Footprint::of_structure)
        else {
            self.end_task(id, Some(TaskEventKind::FoundationLost));
            return;
        };
        if finished {
            self.end_construct(id, foundation, site, None);
            return;
        }
        match self.approach_footprint(id, site, Self::approach_edge) {
            crate::economy::Approach::Walking => {}
            crate::economy::Approach::Unreachable => {
                self.end_task(id, Some(TaskEventKind::Unreachable(TaskPlace::Site)));
            }
            crate::economy::Approach::Arrived => {
                if let Some(actor) = self.entities.get_mut(&id) {
                    actor.current_anim = AnimState::Cast;
                }
                if self.work_on_foundation(foundation) {
                    let completed = TaskEventKind::StructureCompleted { foundation };
                    self.end_construct(id, foundation, site, Some(completed));
                }
            }
        }
    }

    /// Ends builder `id`'s `Construct` order on `foundation`, which has completed, raising
    /// `event` if any. A builder at the edge of a gas extractor completed this tick, able to
    /// gather and with nothing queued behind, gathers from it instead: its order is replaced by
    /// `Harvest` on the node beneath, and it claims with the extractor's waiters on the next tick
    /// (plan `2026-12-03-worker-to-unfinished-extractor` D-5; 5.0.14's refinery check finds the
    /// worker constructing it, `WorkerConstructingThisRefinery`).
    fn end_construct(
        &mut self,
        id: EntityId,
        foundation: EntityId,
        site: Footprint,
        event: Option<TaskEventKind>,
    ) {
        let Some(target) = self.builder_gathers_at(id, foundation, site) else {
            self.end_task(id, event);
            return;
        };
        if let Some(event) = event {
            self.report_task_event(id, event);
        }
        self.replace_task_order(id, UnitOrder::Harvest { target });
        if let Some(actor) = self.entities.get_mut(&id) {
            actor.current_anim = AnimState::Idle;
        }
    }

    /// Advances `foundation` by one worked tick at most once per tick; true when it completes.
    /// Each worked tick adds the record's life and shield gains, each capped at its maximum
    /// (plan `2026-12-10-faction-construction` D-8, B-350); damage taken meanwhile stays taken.
    pub(crate) fn work_on_foundation(&mut self, foundation: EntityId) -> bool {
        let tick = Tick(self.current_tick);
        let Some(unit_type) = self.entities.get(&foundation).map(|e| e.unit_type_id) else {
            return false;
        };
        let Ok((max_shields, counts)) = self
            .catalog
            .get(unit_type)
            .map(|arch| (arch.max_shields, !arch.capabilities.ignored_for_defeat))
        else {
            self.report_production_failure(ProductionInvariant::MissingArchetype {
                entity: foundation,
                unit_type,
            });
            return false;
        };
        let Some(entity) = self.entities.get_mut(&foundation) else {
            return false;
        };
        let Some(record) = entity.construction.as_mut() else {
            return false;
        };
        if record.last_worked_tick == Some(tick) {
            return false;
        }
        record.last_worked_tick = Some(tick);
        if counts {
            self.match_state.note_progress(tick.0);
        }
        record.remaining_ticks = record.remaining_ticks.saturating_sub(1);
        let finished = record.remaining_ticks == 0;
        let (hp_gain, shield_gain) = if finished {
            (
                record.hp_per_tick + record.final_hp_residue,
                record.shields_per_tick + record.final_shields_residue,
            )
        } else {
            (record.hp_per_tick, record.shields_per_tick)
        };
        entity.hp = (entity.hp + hp_gain).min(entity.max_hp);
        entity.shields = (entity.shields + shield_gain).min(max_shields);
        if finished {
            self.finish_structure(foundation);
        }
        finished
    }

    /// Turns a worked-out foundation into a working building.
    fn finish_structure(&mut self, foundation: EntityId) {
        let Some(entity) = self.entities.get(&foundation) else {
            return;
        };
        let Ok(arch) = self.catalog.get(entity.unit_type_id) else {
            self.report_production_failure(ProductionInvariant::MissingArchetype {
                entity: foundation,
                unit_type: entity.unit_type_id,
            });
            return;
        };
        let provided = arch.supply_provided;
        let consumed = entity
            .construction
            .and_then(|record| record.consumed_builder);
        let alert = arch.foundation.completion_alert.then_some((
            entity.owner,
            entity.unit_type_id,
            entity.position,
        ));
        let Some(slot) = entity.supply_owner().slot() else {
            self.report_production_failure(ProductionInvariant::InvalidPlayer {
                player: entity.supply_owner(),
            });
            return;
        };
        let mut economy = self.player_resources[slot];
        let Some(total) = economy.supply_provided_total.checked_add(provided) else {
            self.report_production_failure(ProductionInvariant::Arithmetic {
                operation: "completed provider total",
            });
            return;
        };
        economy.supply_provided_total = total;
        economy.supply_max = total.min(STANDARD_SUPPLY_CAP);
        self.player_resources[slot] = economy;
        // A waiter stepped after this builder must not gather before one stepped before it:
        // the structure stays a pending site to the end of the task phase (plan
        // `2026-12-03-worker-to-unfinished-extractor` D-2).
        self.economy.completed_this_phase.push(foundation);
        if let Some(entity) = self.entities.get_mut(&foundation) {
            entity.construction = None;
            entity.is_completed = true;
            entity.captured_supply_provided = provided;
            // Shields are what the construction built less the damage taken (D-8, B-350);
            // regeneration starts from there as on any completed structure.
            entity.current_anim = AnimState::Idle;
        }
        // The builder hidden inside leaves the world with its completion (D-4, 5.0.14
        // `PeonKillFinish`).
        if let Some(builder) = consumed {
            self.remove_consumed_builder(builder);
        }
        // Plan `2026-12-09-nydus-network` D-8, Amendment 1: a completion that raises an alert
        // tells its owner's enemies where (presentation only, never hashed).
        if let Some((owner, unit_type, position)) = alert {
            self.presentation
                .record_structure_alert(StructureAlertRecord {
                    owner,
                    unit_type,
                    position,
                });
        }
    }

    /// Walks `id` off a site it is standing on. One held on it by a crowd (a mining crew on the
    /// cell it makes for) waits only as long as for bodies on the site: the movement phase never
    /// ends such a leg, since the builder is pushed to and fro rather than stalled.
    fn leave_footprint(&mut self, id: EntityId, site: Footprint) {
        let Some(actor) = self.entities.get(&id) else {
            return;
        };
        if actor.task.goal.is_some() {
            if actor.velocity.length_sq() < HELD_UP_SPEED * HELD_UP_SPEED {
                self.wait_at_site(id, site);
            }
            return;
        }
        match self.approach_edge(actor.position, site) {
            Some(goal) if actor.task.legs < crate::economy::MAX_TASK_LEGS => {
                self.set_task_goal(id, goal);
            }
            _ => self.give_up_site(id, site, TaskEventKind::Unreachable(TaskPlace::Site)),
        }
    }
}

/// Whether the open disc of `radius` (world units) centred at `centre` meets the closed
/// footprint rectangle of `site` (cells, one world unit each): the nearest point of the
/// rectangle lies closer than `radius`. Exact on the fixed-point grid.
fn site_meets_disc(site: Footprint, centre: SimVec2, radius: SimScalar) -> bool {
    let clamp = |value: i128, low: u32, extent: u32| {
        let low = i128::from(low) << 32;
        value.clamp(low, low + (i128::from(extent) << 32))
    };
    let (x, y) = (i128::from(centre.x.raw()), i128::from(centre.y.raw()));
    let dx = x - clamp(x, site.left, site.width);
    let dy = y - clamp(y, site.bottom, site.height);
    let r = i128::from(radius.raw());
    dx * dx + dy * dy < r * r
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A record laid for `max_hp` over `ticks` worked ticks, exactly as `prepare_foundation`
    /// lays it, and the health it starts with.
    fn laid(max_hp: SimScalar, ticks: u32) -> (Construction, SimScalar) {
        let life = VitalGrowth::of(max_hp, VitalStartFactor::DEFAULT, ticks);
        let start = life.start;
        let record = Construction {
            remaining_ticks: ticks,
            total_ticks: ticks,
            hp_per_tick: life.per_tick,
            final_hp_residue: life.final_residue,
            paid_minerals: 0,
            paid_gas: 0,
            last_worked_tick: None,
            raising: Raising::Builders,
            consumed_builder: None,
            shields_per_tick: SimScalar::ZERO,
            final_shields_residue: SimScalar::ZERO,
        };
        (record, start)
    }

    /// The built health is the start health at placement, follows each worked tick's gain
    /// exactly, rounding residue included, and is the maximum once nothing remains.
    #[test]
    fn built_hp_tracks_the_growth_of_an_unhurt_foundation() {
        for (max, ticks) in [(1000, 1000), (1500, 1300), (400, 7), (1, 1), (550, 3)] {
            let max_hp = SimScalar::from_i32(max);
            let (mut record, mut hp) = laid(max_hp, ticks);
            assert_eq!(record.built_hp(max_hp), hp, "laid: {max} over {ticks}");
            while record.remaining_ticks > 0 {
                record.remaining_ticks -= 1;
                hp += record.hp_per_tick;
                if record.remaining_ticks == 0 {
                    hp += record.final_hp_residue;
                }
                assert_eq!(
                    record.built_hp(max_hp),
                    hp,
                    "{max} over {ticks}, {} left",
                    record.remaining_ticks
                );
            }
            assert_eq!(hp, max_hp, "the last tick reaches the maximum exactly");
        }
    }

    /// An upgrade adds as much to health as to the maximum, so the unhurt foundation still
    /// stands at its built health.
    #[test]
    fn built_hp_follows_a_raised_maximum() {
        let max_hp = SimScalar::from_i32(1000);
        let (mut record, start) = laid(max_hp, 100);
        record.remaining_ticks = 40;
        let hp = start + record.hp_per_tick * SimScalar::from_i32(60);
        let delta = SimScalar::from_i32(150);
        assert_eq!(record.built_hp(max_hp), hp);
        assert_eq!(record.built_hp(max_hp + delta), hp + delta);
    }
}
