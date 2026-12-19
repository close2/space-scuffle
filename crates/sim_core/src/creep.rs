//! Creep: the neutral ground cover Zerg sources spread and lose (plan `2026-12-02-creep` D-1,
//! D-3 to D-5, §3.2; `StarCraft` II 5.0.14's `CBehaviorCreepSource`).
//!
//! # Responsibility
//! Owns the world's creep state, [`CreepWorld`]:
//! - [`CreepField`]: one bit per map cell (creep or none, D-1) and, per cell, how many active
//!   sources support it.
//! - [`CreepSourceState`]: one per structure whose archetype names a creep source rule
//!   (`capabilities.creep_source`, resolved against `creep_rules.ron`), and one per unit whose
//!   creep generation switch is on while it stays still over ground-pathable cells
//!   (`capabilities.creep_generation`, WP6), with its growth order, the claimed prefix of that
//!   order and its accumulator (towards the rule's delay first, then towards each period).
//! - [`RecessionPatch`]: the cells a stopped source left without support, removed farthest
//!   first, one decay step at a time (D-5).
//!
//! The growth order of a source ([`order`]) is a Dijkstra search from its initial mask over the
//! eligible cells of its grown mask (D-4): nearest first, ties by row-major index. A source's
//! support is exactly the prefix `order[..cursor]`; each growth step moves the cursor past cells
//! that already have creep (free) until it has claimed `cells_per_period` cells without creep.
//! Overlapping sources therefore fill shared cells faster, and a cell keeps its creep while any
//! source supports it.
//!
//! # How it fits
//! [`crate::SimWorld`] holds one [`CreepWorld`]; the creep phase ([`phase`]) runs in
//! `SimWorld::step_into` right after production and buffs and before unit tasks, so the
//! placement and movement of the same tick read the final creep. A completed structure spawned
//! at setup (`SimWorld::spawn_structure`) applies its source's start mask at once (D-3). The
//! generation switch is admitted by [`commands`] (`UnitOrder::SetCreepGeneration`). Every
//! rate is catalog data (`assets/catalog/creep_rules.ron`, owner answer Q0166 (a)); nothing
//! here names a source, structure or faction. The checksum hashes the cell bits, the sources
//! (sorted by entity) and the patches (in creation order); the support counts and each source's
//! order are derived and not hashed ([`CreepWorld::rebuilt_support`] recomputes the counts).
//!
//! # Invariants
//! - `support[c]` equals the number of sources whose claimed prefix holds `c`; a cell with
//!   support has creep. Creep leaves a cell only through a patch, and only while its support is
//!   zero.
//! - Sources are sorted by entity id, one per entity. A source's order holds each cell at most
//!   once; its first cells are the ones its initial mask claims at once ([`order`]).
//! - Periods and decay steps accumulate exactly in fixed point: one tick is added per tick, and
//!   while the accumulator is at least the period, the source acts once and the period is
//!   subtracted (the statuses' rule, D-2).
//! - Retired order and patch buffers return to a pool, so a world in steady state allocates
//!   nothing here.

pub mod attribution;
mod commands;
mod effects;
mod knowledge;
mod order;
mod phase;

pub use commands::CreepGenerationRejection;

use crate::weapon_timing::SimulationDiagnostic;
use attribution::CreepAttribution;
use order::OrderScratch;
use sim_map::SimMap;
use sim_types::{CreepSourceId, EntityId, FactionId, SimScalar, SimVec2, Tick};

use crate::catalog::{CreepDecay, CreepRules, CreepSourceRule};

/// A creep state that breaks this module's invariants, or a catalog the creep phase cannot
/// read. Reported as [`SimulationDiagnostic::CreepInvariant`]; the tick goes on with the
/// offending source or patch left as it was.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CreepError {
    /// A structure's archetype names a creep source the loaded creep rules lack. Loading a
    /// catalog refuses this (`UnitCatalog::set_creep_rules`); only a catalog edited after load
    /// can reach it.
    #[error("entity {entity:?} names creep source '{name}', which creep_rules.ron lacks")]
    UnknownSource {
        /// The structure naming the source.
        entity: EntityId,
        /// The name it gives.
        name: String,
    },
    /// A live source refers to a rule index the creep rules do not hold.
    #[error("creep source rule {rule:?} is not in the loaded creep rules")]
    UnknownRule {
        /// The index that does not resolve.
        rule: CreepSourceId,
    },
    /// An initial mask has a cell outside the grown mask, which loading refuses.
    #[error("creep source rule {rule:?} has an initial cell ({dx}, {dy}) outside its grown mask")]
    MaskOutsideGrown {
        /// The rule whose masks disagree.
        rule: CreepSourceId,
        /// The cell's x offset from the anchor, grid cells.
        dx: i8,
        /// The cell's y offset from the anchor, grid cells.
        dy: i8,
    },
    /// More than 255 sources would support one cell; the source's claim stopped before it.
    #[error("creep cell {cell} would be supported by more than 255 sources")]
    SupportOverflow {
        /// The row-major cell index.
        cell: u32,
    },
    /// A source released a cell whose support was already zero.
    #[error("creep cell {cell} lost support it did not have")]
    SupportUnderflow {
        /// The row-major cell index.
        cell: u32,
    },
    /// A patch must recede but the creep rules carry no decay rule (`CreepRules::NONE`).
    #[error("a creep patch must recede but the creep rules have no decay rule")]
    NoDecayRule,
}

// PERFORMANCE RATIONALE:
// Why: The checksum hashes every cell's creep each tick, and the knowledge update (D-12) folds
//      it into each player's memory per tick; a `Vec<bool>` is 64 times the bytes for both.
// What: One bit per cell in `u64` words, row-major; the support counts stay one byte per cell,
//       as they are only touched where a source claims or releases.
// Trade-off: Bit arithmetic on every read instead of an index.
/// The creep of every map cell (D-1), and how many sources support each.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreepField {
    width: u32,
    height: u32,
    /// Bit `i % 64` of word `i / 64` is set when row-major cell `i` has creep. Hashed.
    pub(crate) cells: Vec<u64>,
    /// Per row-major cell, the number of sources whose claimed prefix holds it. Derived.
    support: Vec<u8>,
}

impl CreepField {
    /// A field of `width` × `height` cells without creep.
    #[must_use]
    pub fn new(width: u32, height: u32) -> Self {
        let cells = (width as usize) * (height as usize);
        Self {
            width,
            height,
            cells: vec![0; cells.div_ceil(64)],
            support: vec![0; cells],
        }
    }

    /// The field's width, grid cells.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// The field's height, grid cells.
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// The creep bits, row-major: bit `i % 64` of word `i / 64` is cell `i`.
    #[must_use]
    pub fn words(&self) -> &[u64] {
        &self.cells
    }

    /// The number of cells with creep.
    #[must_use]
    pub fn count(&self) -> u32 {
        self.cells.iter().map(|word| word.count_ones()).sum()
    }

    /// Whether row-major cell `index` has creep; `false` past the map.
    #[must_use]
    pub fn has_creep_index(&self, index: u32) -> bool {
        self.cells
            .get((index / 64) as usize)
            .is_some_and(|word| word & (1 << (index % 64)) != 0)
    }

    /// Whether grid cell `(x, y)` has creep; `false` outside the map.
    #[must_use]
    pub fn has_creep(&self, x: u32, y: u32) -> bool {
        x < self.width && y < self.height && self.has_creep_index(y * self.width + x)
    }

    /// Whether the cell holding world point `pos` (world units; a whole coordinate lies in the
    /// cell that starts there) has creep; `false` outside the map.
    #[must_use]
    pub fn has_creep_at(&self, pos: SimVec2) -> bool {
        if pos.x < SimScalar::ZERO || pos.y < SimScalar::ZERO {
            return false;
        }
        self.has_creep(pos.x.saturating_to_u32(), pos.y.saturating_to_u32())
    }

    /// Whether any cell with creep reaches within `radius` world units of `pos`: a cell counts
    /// when its closest point lies within the radius. For Larva's `DeathOffCreep` (plan §11,
    /// B-63b); a negative radius reads as zero.
    #[must_use]
    pub fn has_creep_near(&self, pos: SimVec2, radius: SimScalar) -> bool {
        if self.width == 0 || self.height == 0 {
            return false;
        }
        let radius = radius.max(SimScalar::ZERO);
        let last = |extent: u32| SimScalar::from_num(extent - 1);
        let clamp = |value: SimScalar, extent: u32| {
            value
                .max(SimScalar::ZERO)
                .min(last(extent))
                .saturating_to_u32()
        };
        let (x0, x1) = (
            clamp(pos.x - radius, self.width),
            clamp(pos.x + radius, self.width),
        );
        let (y0, y1) = (
            clamp(pos.y - radius, self.height),
            clamp(pos.y + radius, self.height),
        );
        let reach = radius * radius;
        (y0..=y1).any(|y| {
            (x0..=x1).any(|x| {
                if !self.has_creep(x, y) {
                    return false;
                }
                let near = |p: SimScalar, cell: u32| {
                    let low = SimScalar::from_num(cell);
                    p.max(low).min(low + SimScalar::ONE) - p
                };
                let (dx, dy) = (near(pos.x, x), near(pos.y, y));
                dx * dx + dy * dy <= reach
            })
        })
    }

    /// How many sources support grid cell `(x, y)`; 0 outside the map.
    #[must_use]
    pub fn support_at(&self, x: u32, y: u32) -> u8 {
        if x >= self.width || y >= self.height {
            return 0;
        }
        self.support
            .get((y * self.width + x) as usize)
            .copied()
            .unwrap_or(0)
    }

    /// Every cell's support count, row-major.
    #[must_use]
    pub fn support(&self) -> &[u8] {
        &self.support
    }

    fn set(&mut self, index: u32) {
        if let Some(word) = self.cells.get_mut((index / 64) as usize) {
            *word |= 1 << (index % 64);
        }
    }

    fn clear(&mut self, index: u32) {
        if let Some(word) = self.cells.get_mut((index / 64) as usize) {
            *word &= !(1 << (index % 64));
        }
    }

    /// Adds one source's support to `index` and gives it creep. Returns whether the cell had
    /// no creep before (a claimed cell rather than a free one).
    fn add_support(&mut self, index: u32) -> Result<bool, CreepError> {
        let slot = self
            .support
            .get_mut(index as usize)
            .ok_or(CreepError::SupportOverflow { cell: index })?;
        *slot = slot
            .checked_add(1)
            .ok_or(CreepError::SupportOverflow { cell: index })?;
        let claimed = !self.has_creep_index(index);
        self.set(index);
        Ok(claimed)
    }

    /// Removes one source's support from `index`; its creep stays until a patch removes it.
    fn remove_support(&mut self, index: u32) -> Result<(), CreepError> {
        let slot = self
            .support
            .get_mut(index as usize)
            .ok_or(CreepError::SupportUnderflow { cell: index })?;
        *slot = slot
            .checked_sub(1)
            .ok_or(CreepError::SupportUnderflow { cell: index })?;
        Ok(())
    }

    fn unsupported(&self, index: u32) -> bool {
        self.support.get(index as usize).is_some_and(|&n| n == 0)
    }
}

/// How far a source has come (D-3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CreepPhase {
    /// Waiting out its rule's `delay_ticks` before its first mask (5.0.14 `Delay`; the
    /// Overlord's 1.5 s, plan AB-12): no cells yet, its accumulator counting towards the delay.
    Delay,
    /// Its structure is under construction: the build mask's cells, no growth.
    Build,
    /// Active and claiming cells each period.
    Growing,
    /// Active and every cell of its order claimed.
    Grown,
}

/// One live creep source: a structure whose archetype names a source rule (§3.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreepSourceState {
    /// The structure; sources are sorted by it.
    pub(crate) entity: EntityId,
    /// The rule of `creep_rules.ron`.
    pub(crate) rule: CreepSourceId,
    /// The grid cell the masks are offset from: the cell holding the structure's position.
    pub(crate) anchor: (u32, u32),
    /// Build, growing or grown.
    pub(crate) phase: CreepPhase,
    /// Ticks accumulated towards the delay while [`CreepPhase::Delay`], and towards the next
    /// growth step afterwards, `0 ≤ acc < period` between ticks.
    pub(crate) period_acc: SimScalar,
    /// The length of the claimed prefix of `order`.
    pub(crate) cursor: u32,
    /// Row-major cells in growth order; derived from the map at activation, not hashed.
    pub(crate) order: Vec<u32>,
    /// The faction of the source's archetype, read when it activated: whose look its creep is
    /// drawn with (plan `2026-12-16-per-faction-creep` D-3). Presentation only, not hashed.
    pub(crate) faction: FactionId,
}

impl CreepSourceState {
    /// The structure that is the source.
    #[must_use]
    pub const fn entity(&self) -> EntityId {
        self.entity
    }

    /// The source rule's index in `creep_rules.ron`.
    #[must_use]
    pub const fn rule(&self) -> CreepSourceId {
        self.rule
    }

    /// The anchor grid cell.
    #[must_use]
    pub const fn anchor(&self) -> (u32, u32) {
        self.anchor
    }

    /// The source's phase.
    #[must_use]
    pub const fn phase(&self) -> CreepPhase {
        self.phase
    }

    /// The number of cells of the order the source supports.
    #[must_use]
    pub const fn cursor(&self) -> u32 {
        self.cursor
    }

    /// The row-major cells in growth order, nearest first.
    #[must_use]
    pub fn order(&self) -> &[u32] {
        &self.order
    }

    /// The faction of the source's archetype (plan `2026-12-16-per-faction-creep` D-3).
    #[must_use]
    pub const fn faction(&self) -> FactionId {
        self.faction
    }

    /// The supported cells: the claimed prefix of the order.
    fn claimed(&self) -> &[u32] {
        self.order
            .get(..self.cursor as usize)
            .unwrap_or(&self.order)
    }
}

/// Cells a stopped source left without support, removed farthest first (D-5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecessionPatch {
    /// Row-major cells, farthest from their source first.
    pub(crate) cells: Vec<u32>,
    /// How many of `cells` the patch has passed.
    pub(crate) cursor: u32,
    /// Ticks accumulated towards the next decay step.
    pub(crate) acc: SimScalar,
    /// The faction of the source whose stop made the patch: whose look its cells are drawn with
    /// (plan `2026-12-16-per-faction-creep` D-3). Presentation only, not hashed.
    pub(crate) faction: FactionId,
}

impl RecessionPatch {
    /// The patch's cells, farthest first.
    #[must_use]
    pub fn cells(&self) -> &[u32] {
        &self.cells
    }

    /// How many cells the patch has passed.
    #[must_use]
    pub const fn cursor(&self) -> u32 {
        self.cursor
    }

    /// The faction of the source whose stop made the patch.
    #[must_use]
    pub const fn faction(&self) -> FactionId {
        self.faction
    }
}

/// Which initial mask a source applies when it activates (D-3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CreepStage {
    /// Construction started: the build mask, without growth.
    Build,
    /// The structure completed: the birth mask, then growth.
    Birth,
    /// Present when the match starts: the start mask's cells growth from the birth mask
    /// reaches, then growth.
    Start,
}

/// The world's creep: the field, the live sources and the receding patches.
#[derive(Debug, Clone, Default)]
pub struct CreepWorld {
    pub(crate) field: CreepField,
    pub(crate) sources: Vec<CreepSourceState>,
    pub(crate) patches: Vec<RecessionPatch>,
    /// Retired order and patch buffers, reused before a new one is allocated. Not state.
    pool: Vec<Vec<u32>>,
    /// The order search's reused buffers. Not state.
    scratch: OrderScratch,
    /// What each player knows of creep (D-12, WP7): presentation, never hashed.
    pub(crate) remembered: knowledge::RememberedCreep,
    /// Whose creep each cell is (plan `2026-12-16-per-faction-creep` D-3): derived,
    /// presentation only, never hashed.
    pub(crate) attribution: CreepAttribution,
}

impl Default for CreepField {
    fn default() -> Self {
        Self::new(0, 0)
    }
}

impl CreepWorld {
    /// Creep state for a `width` × `height` map: no creep, no source, no patch.
    #[must_use]
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            field: CreepField::new(width, height),
            attribution: CreepAttribution::new((width as usize) * (height as usize)),
            ..Self::default()
        }
    }

    /// The creep field.
    #[must_use]
    pub const fn field(&self) -> &CreepField {
        &self.field
    }

    /// The live sources, sorted by entity id.
    #[must_use]
    pub fn sources(&self) -> &[CreepSourceState] {
        &self.sources
    }

    /// The receding patches, in creation order.
    #[must_use]
    pub fn patches(&self) -> &[RecessionPatch] {
        &self.patches
    }

    /// The live source of `entity`, if it is one.
    #[must_use]
    pub fn source_of(&self, entity: EntityId) -> Option<&CreepSourceState> {
        self.sources
            .binary_search_by_key(&entity, |state| state.entity)
            .ok()
            .and_then(|index| self.sources.get(index))
    }

    /// The support counts recomputed from the sources alone: for each cell, the number of
    /// sources whose claimed prefix holds it. Equal to [`CreepField::support`] whenever the
    /// invariants hold; tests compare the two (CR-4).
    #[must_use]
    pub fn rebuilt_support(&self) -> Vec<u8> {
        let mut support = vec![0_u8; self.field.support.len()];
        for state in &self.sources {
            for &cell in state.claimed() {
                if let Some(slot) = support.get_mut(cell as usize) {
                    *slot = slot.saturating_add(1);
                }
            }
        }
        support
    }

    /// Whose creep each cell is, kept as the creep changes (plan `2026-12-16-per-faction-creep`
    /// D-3).
    #[must_use]
    pub const fn attribution(&self) -> &CreepAttribution {
        &self.attribution
    }

    /// The attribution recomputed from the sources and patches alone; agrees with
    /// [`Self::attribution`] whenever the invariants hold ([`CreepAttribution::agrees_with`]).
    #[must_use]
    pub fn rebuilt_attribution(&self) -> CreepAttribution {
        CreepAttribution::rebuilt(&self.field, &self.sources, &self.patches)
    }

    /// Whether nothing is live: no source and no patch.
    fn is_idle(&self) -> bool {
        self.sources.is_empty() && self.patches.is_empty()
    }

    fn take_buffer(&mut self) -> Vec<u32> {
        self.pool.pop().unwrap_or_default()
    }

    fn give_back(&mut self, mut buffer: Vec<u32>) {
        buffer.clear();
        self.pool.push(buffer);
    }

    /// Activates `entity` as a source of `rule` at `anchor` with the initial mask of `stage`,
    /// replacing (and stopping) a source it already has. The new prefix is supported before the
    /// old one is released, so cells both share never lose their creep.
    ///
    /// # Errors
    /// [`CreepError::UnknownRule`] or [`CreepError::MaskOutsideGrown`] leave the world as it
    /// was; [`CreepError::SupportOverflow`] leaves the source holding the prefix it could
    /// support.
    pub(crate) fn activate(
        &mut self,
        map: &SimMap,
        rules: &CreepRules,
        (entity, rule, anchor, faction): (EntityId, CreepSourceId, (u32, u32), FactionId),
        stage: CreepStage,
    ) -> Result<(), CreepError> {
        let source = rules.source(rule).ok_or(CreepError::UnknownRule { rule })?;
        self.attribution.resolve_stale(faction, &self.sources);
        let (mask, claimed, grow) = match stage {
            CreepStage::Build => (source.build.as_ref(), None, false),
            CreepStage::Birth => (Some(&source.birth), None, true),
            CreepStage::Start => (Some(&source.birth), Some(&source.start), true),
        };
        let mut order = self.take_buffer();
        let seeds = match order::growth_order(
            map,
            order::OrderRequest {
                anchor,
                rule,
                seeds: mask,
                claimed,
                grown: &source.grown,
                grow,
            },
            &mut self.scratch,
            &mut order,
        ) {
            Ok(seeds) => seeds,
            Err(error) => {
                self.give_back(order);
                return Err(error);
            }
        };
        let mut state = CreepSourceState {
            entity,
            rule,
            anchor,
            phase: CreepPhase::Build,
            period_acc: SimScalar::ZERO,
            cursor: 0,
            order,
            faction,
        };
        let supported = self.advance(&mut state, seeds);
        state.phase = match stage {
            CreepStage::Build => CreepPhase::Build,
            _ if state.cursor as usize == state.order.len() => CreepPhase::Grown,
            _ => CreepPhase::Growing,
        };
        let released = match self
            .sources
            .binary_search_by_key(&entity, |state| state.entity)
        {
            Ok(index) => {
                let old = self.sources.remove(index);
                self.sources.insert(index, state);
                self.stop(old)
            }
            Err(index) => {
                self.sources.insert(index, state);
                Ok(())
            }
        };
        supported.and(released)
    }

    /// Makes `entity` a source of `rule` at `anchor` that waits out the rule's delay before its
    /// first mask: [`CreepPhase::Delay`], no cells, the accumulator at zero. Does nothing when
    /// `entity` already has a source.
    pub(crate) fn wait(
        &mut self,
        (entity, rule, anchor, faction): (EntityId, CreepSourceId, (u32, u32), FactionId),
    ) {
        let Err(index) = self
            .sources
            .binary_search_by_key(&entity, |state| state.entity)
        else {
            return;
        };
        let order = self.take_buffer();
        self.sources.insert(
            index,
            CreepSourceState {
                entity,
                rule,
                anchor,
                phase: CreepPhase::Delay,
                period_acc: SimScalar::ZERO,
                cursor: 0,
                order,
                faction,
            },
        );
    }

    /// Whether `entity`'s source waits in [`CreepPhase::Delay`] and has reached `delay` ticks.
    pub(crate) fn delay_elapsed(&self, entity: EntityId, delay: SimScalar) -> bool {
        self.source_of(entity)
            .is_some_and(|state| state.phase == CreepPhase::Delay && state.period_acc >= delay)
    }

    /// Starts `entity`'s waiting source with the initial mask of `stage` (as [`Self::activate`])
    /// and carries the ticks it waited past `delay` into its first period, so its growth steps
    /// fall exactly where the delay and the periods add up to.
    ///
    /// # Errors
    /// As [`Self::activate`].
    pub(crate) fn activate_after_delay(
        &mut self,
        map: &SimMap,
        rules: &CreepRules,
        (entity, rule, anchor, faction): (EntityId, CreepSourceId, (u32, u32), FactionId),
        stage: CreepStage,
    ) -> Result<(), CreepError> {
        let source = rules.source(rule).ok_or(CreepError::UnknownRule { rule })?;
        let carry = self.source_of(entity).map_or(SimScalar::ZERO, |state| {
            (state.period_acc - source.delay_ticks).max(SimScalar::ZERO)
        });
        let result = self.activate(map, rules, (entity, rule, anchor, faction), stage);
        let started = self
            .sources
            .binary_search_by_key(&entity, |state| state.entity)
            .ok()
            .and_then(|index| self.sources.get_mut(index));
        if let Some(state) = started.filter(|state| state.phase == CreepPhase::Growing) {
            state.period_acc = carry;
        }
        result
    }

    /// Supports the next `count` cells of `state`'s order (all of them unconditionally: an
    /// initial mask, not a growth step).
    fn advance(&mut self, state: &mut CreepSourceState, count: usize) -> Result<(), CreepError> {
        let end = count.min(state.order.len());
        while (state.cursor as usize) < end {
            let Some(&cell) = state.order.get(state.cursor as usize) else {
                break;
            };
            let was_unsupported = self.field.unsupported(cell);
            self.field.add_support(cell)?;
            self.attribution
                .claim(cell, (state.entity, state.faction), was_unsupported);
            state.cursor += 1;
        }
        Ok(())
    }

    /// Releases a source's prefix and turns the cells left without support into a patch,
    /// farthest first. The source's order buffer becomes the patch's.
    fn stop(&mut self, state: CreepSourceState) -> Result<(), CreepError> {
        let CreepSourceState {
            mut order,
            cursor,
            entity,
            faction,
            ..
        } = state;
        order.truncate(cursor as usize);
        let mut result = Ok(());
        for &cell in &order {
            if let Err(error) = self.field.remove_support(cell) {
                result = result.and(Err(error));
            }
            self.attribution.release(cell, entity, &self.field);
        }
        self.attribution.settle(faction, &self.sources);
        let field = &self.field;
        order.retain(|&cell| field.unsupported(cell) && field.has_creep_index(cell));
        order.reverse();
        if order.is_empty() {
            self.give_back(order);
        } else {
            self.patches.push(RecessionPatch {
                cells: order,
                cursor: 0,
                acc: SimScalar::ZERO,
                faction,
            });
        }
        result
    }

    /// One tick of growth for every growing source, by entity id (D-4).
    fn grow(
        &mut self,
        rules: &CreepRules,
        tick: Tick,
        diagnostics: &mut Vec<SimulationDiagnostic>,
    ) {
        for state in &mut self.sources {
            if state.phase == CreepPhase::Delay {
                // The add step starts the source once the delay is reached (`activate_after_delay`).
                state.period_acc += SimScalar::ONE;
                continue;
            }
            if state.phase != CreepPhase::Growing {
                continue;
            }
            let Some(rule) = rules.source(state.rule) else {
                diagnostics.push(SimulationDiagnostic::CreepInvariant {
                    tick,
                    source: CreepError::UnknownRule { rule: state.rule },
                });
                continue;
            };
            if let Err(source) = grow_source(&mut self.field, &mut self.attribution, state, rule) {
                diagnostics.push(SimulationDiagnostic::CreepInvariant { tick, source });
            }
        }
    }

    /// One tick of recession for the first `existing` patches, in creation order (D-5); a
    /// finished patch's buffer returns to the pool.
    fn recede(
        &mut self,
        decay: Option<CreepDecay>,
        existing: usize,
        tick: Tick,
        diagnostics: &mut Vec<SimulationDiagnostic>,
    ) {
        let Some(decay) = decay else {
            if existing > 0 {
                diagnostics.push(SimulationDiagnostic::CreepInvariant {
                    tick,
                    source: CreepError::NoDecayRule,
                });
            }
            return;
        };
        for patch in self.patches.iter_mut().take(existing) {
            recede_patch(&mut self.field, &mut self.attribution, patch, decay);
        }
        let mut index = 0;
        while index < self.patches.len() {
            let done = self
                .patches
                .get(index)
                .is_some_and(|patch| patch.cursor as usize >= patch.cells.len());
            if done {
                let patch = self.patches.remove(index);
                self.give_back(patch.cells);
            } else {
                index += 1;
            }
        }
    }
}

/// Adds a tick to `state`'s accumulator and takes each growth step it completes: the cursor
/// passes cells that already have creep and stops after `cells_per_period` cells without.
fn grow_source(
    field: &mut CreepField,
    attribution: &mut CreepAttribution,
    state: &mut CreepSourceState,
    rule: &CreepSourceRule,
) -> Result<(), CreepError> {
    state.period_acc += SimScalar::ONE;
    while state.phase == CreepPhase::Growing && state.period_acc >= rule.period_ticks {
        state.period_acc -= rule.period_ticks;
        let mut claimed = 0_u16;
        while claimed < rule.cells_per_period {
            let Some(&cell) = state.order.get(state.cursor as usize) else {
                break;
            };
            let was_unsupported = field.unsupported(cell);
            if field.add_support(cell)? {
                claimed += 1;
            }
            attribution.claim(cell, (state.entity, state.faction), was_unsupported);
            state.cursor += 1;
        }
        if state.cursor as usize >= state.order.len() {
            state.phase = CreepPhase::Grown;
            state.period_acc = SimScalar::ZERO;
        }
    }
    Ok(())
}

/// Adds a tick to `patch`'s accumulator and takes each decay step it completes: the next
/// `cells_per_step` cells still without support lose their creep; a cell supported again is
/// passed and keeps it.
fn recede_patch(
    field: &mut CreepField,
    attribution: &mut CreepAttribution,
    patch: &mut RecessionPatch,
    decay: CreepDecay,
) {
    patch.acc += SimScalar::ONE;
    while patch.acc >= decay.step_ticks && (patch.cursor as usize) < patch.cells.len() {
        patch.acc -= decay.step_ticks;
        let mut removed = 0_u16;
        while removed < decay.cells_per_step {
            let Some(&cell) = patch.cells.get(patch.cursor as usize) else {
                break;
            };
            patch.cursor += 1;
            if field.unsupported(cell) && field.has_creep_index(cell) {
                field.clear(cell);
                attribution.remove(cell);
                removed += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests;
