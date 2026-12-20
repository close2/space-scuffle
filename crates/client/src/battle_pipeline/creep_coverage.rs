//! The creep coverage, one byte per map cell and look layer, the form the terrain draws creep
//! from (plan `2026-12-02-creep` §4, D-11, WP8; plan `2026-12-16-per-faction-creep` D-5).
//!
//! # Responsibility
//! Owns [`CreepCoverage`]: per look layer and map cell, layer-major and row-major within a layer,
//! the **target** coverage of the cell (255 where a faction drawn in that layer holds the cell's
//! creep, 0 elsewhere) and the **shown** coverage it is drawn at, which blends toward its target
//! over the looks' `blend_seconds` (5.0.14 `CreepBlendTime` 1 s, creep plan §2.1 S10), so a cell
//! claimed by a source grows in, a receding cell fades out, and a cell whose faction changes
//! eases down in one layer while it eases up in the other: it cross-fades instead of popping.
//! The terrain samples the shown bytes as a filtered `R8Unorm` texture array, one array layer per
//! look layer (`creep.wgsl`), uploaded in place by the render world, only the rows and layers
//! that changed, whenever [`CreepCoverage::generation`] moves (`crate::creep::upload`); the
//! minimap tints its cells by the same texture.
//!
//! # Where the bits come from
//! - A battle presented to a player (a [`BattleFog`](super::fog::BattleFog) exists): the creep
//!   the viewer **knows**, split by faction as the view published it (creep plan D-12,
//!   per-faction plan D-4). Visible cells hold the true creep, explored cells in fog the creep
//!   last seen there with the faction it had then (so remembered creep stays drawn in its look,
//!   and the fog of war, applied after lighting, dims it like the ground under it), unexplored
//!   cells none. Nothing here reads the truth for such a battle, so nothing can leak.
//! - The sandbox (no fog): the true creep of the session's world, split by the world's
//!   attribution, as every other part of the sandbox shows the truth.
//!
//! Each faction's bits go to the layer its look is drawn in ([`LayerBits`]); factions that share
//! a look share a layer. With one layer, the coverage is exactly the former single coverage.
//!
//! # How it fits
//! The coverage lives in the pipeline beside the fog field and reads only the fog and the
//! session's world; the creep presentation (`crate::creep`) refreshes it in
//! `PreparePresentation` and the render world uploads it. It decides nothing of the simulation,
//! and no float flows back.
//!
//! # Invariants
//! - The targets change only where the bits changed; a frame whose source did not move costs one
//!   comparison, and a frame with nothing blending one flag test.
//! - A shown byte moves only toward its target, never past it, only while the clock runs, and
//!   reaches it within `blend_seconds` plus one frame. A new session, map size or layer count
//!   shows its targets at once (no creep fades in from a previous battle).
//! - It fails closed: bits that do not fit the map (more words than its cells need) show no
//!   creep.
//! - [`CreepCoverage::dirty_rows`] holds every row whose shown bytes changed at the latest
//!   generation in any layer, and [`CreepCoverage::dirty_layers`] every such layer;
//!   [`CreepCoverage::generation`] moves exactly when some shown byte may have changed.
//! - After the first refresh of a map, refreshing and blending allocate nothing.

use bevy::prelude::*;
use sim_types::FactionId;

use super::commands::SessionGeneration;
use super::fog_field::{ease_level, fade_step};

/// The coverage byte of a cell with creep.
pub const FULL_COVERAGE: u8 = u8::MAX;

/// Cells per bit word of the creep bits.
const WORD_CELLS: usize = 64;

/// What the targets were last built from: the session, the map's size, the layer count and a
/// stamp that moves whenever the bits may have changed (the fog's refill count, or the world's
/// tick).
type CoverageKey = (Option<SessionGeneration>, UVec2, usize, u64);

/// What the shown bytes belong to: the session, the map's size and the layer count. A change of
/// any shows the new targets at once.
type ShownBasis = (Option<SessionGeneration>, UVec2, usize);

/// An inclusive range of map rows, `(first, last)`.
pub type RowRange = (u32, u32);

/// The creep bits of each look layer, as a coverage reads them.
pub trait LayerBits {
    /// The number of words each layer's bits hold; more than the map needs does not fit it.
    fn word_count(&self) -> usize;
    /// Word `index` of layer `layer`'s bits: the union of the bits of every faction drawn in
    /// that layer; `0` past the end.
    fn word(&self, layer: usize, index: usize) -> u64;
}

/// One layer's bits: the whole slice is layer 0, and every other layer is bare.
impl LayerBits for [u64] {
    fn word_count(&self) -> usize {
        self.len()
    }

    fn word(&self, layer: usize, index: usize) -> u64 {
        if layer == 0 {
            self.get(index).copied().unwrap_or(0)
        } else {
            0
        }
    }
}

/// Creep bits split by faction, each faction's drawn in the layer `layer_of` gives it.
///
/// A faction without a layer is drawn in none: [`Self::unmapped`] names it, and the creep
/// presentation reports it.
pub struct FactionBits<'a, L: Fn(FactionId) -> Option<usize>> {
    /// Each faction and its bits.
    split: FactionSplit<'a>,
    /// The layer of a faction, if it has a look.
    layer_of: L,
}

/// The two layouts per-faction creep bits come in.
enum FactionSplit<'a> {
    /// The view's layout: the factions, and their bitsets concatenated in that order.
    Concatenated {
        factions: &'a [FactionId],
        words: &'a [u64],
    },
    /// The world's attribution: each faction beside its own bitset.
    Paired(&'a [(FactionId, Vec<u64>)]),
}

impl<'a, L: Fn(FactionId) -> Option<usize>> FactionBits<'a, L> {
    /// The view's layout: `words` holds one bitset per entry of `factions`, in that order, each
    /// the same length (`PlayerView::creep_by_faction`). Bitsets whose lengths do not divide
    /// evenly do not fit and show no creep.
    pub const fn concatenated(factions: &'a [FactionId], words: &'a [u64], layer_of: L) -> Self {
        Self {
            split: FactionSplit::Concatenated { factions, words },
            layer_of,
        }
    }

    /// The world's attribution: each faction with its own bitset
    /// (`CreepAttribution::factions`).
    pub const fn paired(factions: &'a [(FactionId, Vec<u64>)], layer_of: L) -> Self {
        Self {
            split: FactionSplit::Paired(factions),
            layer_of,
        }
    }

    /// The number of factions.
    fn len(&self) -> usize {
        match &self.split {
            FactionSplit::Concatenated { factions, .. } => factions.len(),
            FactionSplit::Paired(pairs) => pairs.len(),
        }
    }

    /// Faction `index` and its bitset; `None` when the layout does not fit.
    fn faction(&self, index: usize) -> Option<(FactionId, &[u64])> {
        match &self.split {
            FactionSplit::Concatenated { factions, words } => {
                let stride = words.len().checked_div(factions.len())?;
                if stride * factions.len() != words.len() {
                    return None;
                }
                let faction = *factions.get(index)?;
                Some((faction, words.get(index * stride..(index + 1) * stride)?))
            }
            FactionSplit::Paired(pairs) => pairs
                .get(index)
                .map(|(faction, words)| (*faction, words.as_slice())),
        }
    }

    /// The first faction whose bits name a cell and that has no layer, if any.
    pub fn unmapped(&self) -> Option<FactionId> {
        (0..self.len())
            .filter_map(|index| self.faction(index))
            .find(|(faction, words)| {
                (self.layer_of)(*faction).is_none() && words.iter().any(|&word| word != 0)
            })
            .map(|(faction, _)| faction)
    }
}

impl<L: Fn(FactionId) -> Option<usize>> LayerBits for FactionBits<'_, L> {
    fn word_count(&self) -> usize {
        (0..self.len())
            .map(|index| {
                self.faction(index)
                    .map_or(usize::MAX, |(_, words)| words.len())
            })
            .max()
            .unwrap_or(0)
    }

    fn word(&self, layer: usize, index: usize) -> u64 {
        (0..self.len())
            .filter_map(|faction| self.faction(faction))
            .filter(|(faction, _)| (self.layer_of)(*faction) == Some(layer))
            .fold(0, |word, (_, words)| {
                word | words.get(index).copied().unwrap_or(0)
            })
    }
}

/// The coverage of every map cell by the creep the presentation shows, per look layer:
/// layer-major, row-major within a layer with the map's width as stride.
#[derive(Resource, Debug, Default)]
pub struct CreepCoverage {
    /// Map width and height in cells; zero before the first refresh.
    size: UVec2,
    /// The number of look layers; zero before the first refresh.
    layers: usize,
    /// The bits the targets were built from, per layer, one per cell.
    bits: Vec<u64>,
    /// The coverage each cell's bit asks for in each layer: [`FULL_COVERAGE`] or `0`.
    targets: Vec<u8>,
    /// The coverage each cell is drawn at in each layer, blending toward its target.
    shown: Vec<u8>,
    /// What the targets were last built from.
    key: Option<CoverageKey>,
    /// What the shown bytes belong to.
    basis: Option<ShownBasis>,
    /// Rows holding a cell whose shown byte differs from its target, in any layer; `None` when
    /// none does.
    blending: Option<RowRange>,
    /// Per layer, whether it holds a blending cell.
    blending_layers: Vec<bool>,
    /// Rows whose shown bytes changed at the latest generation, in any layer.
    dirty: Option<RowRange>,
    /// Per layer, whether its shown bytes changed at the latest generation.
    dirty_layers: Vec<bool>,
    /// Moves whenever the shown bytes may have changed.
    generation: u64,
    /// How many refreshes changed some target.
    rebuilds: u64,
    /// How many blend steps moved some shown byte (evidence for the steady-state tests).
    blend_steps: u64,
}

impl CreepCoverage {
    /// Map width and height in cells that each layer of [`Self::levels`] covers; zero before the
    /// first refresh.
    #[must_use]
    pub const fn size(&self) -> UVec2 {
        self.size
    }

    /// The number of look layers; zero before the first refresh.
    #[must_use]
    pub const fn layers(&self) -> usize {
        self.layers
    }

    /// The coverage every cell is drawn at in every layer, `0` bare to [`FULL_COVERAGE`] creep,
    /// layer-major, row-major within a layer with [`Self::size`]'s width as stride. With one
    /// layer, one byte per cell. Empty before the first refresh.
    #[must_use]
    pub fn levels(&self) -> &[u8] {
        &self.shown
    }

    /// The shown coverage of layer `layer` alone, row-major; empty past the layers.
    #[must_use]
    pub fn layer_levels(&self, layer: usize) -> &[u8] {
        self.layer_slice(&self.shown, layer)
    }

    /// The coverage each cell's creep bit asks for, laid out like [`Self::levels`].
    #[must_use]
    pub fn targets(&self) -> &[u8] {
        &self.targets
    }

    /// The target coverage of layer `layer` alone, row-major; empty past the layers.
    #[must_use]
    pub fn layer_targets(&self, layer: usize) -> &[u8] {
        self.layer_slice(&self.targets, layer)
    }

    /// Layer `layer`'s part of `bytes`.
    fn layer_slice<'b>(&self, bytes: &'b [u8], layer: usize) -> &'b [u8] {
        let cells = self.size.x as usize * self.size.y as usize;
        bytes
            .get(layer * cells..(layer + 1) * cells)
            .unwrap_or_default()
    }

    /// Moves whenever the shown bytes may have changed; the render world uploads
    /// [`Self::dirty_rows`] of [`Self::dirty_layers`] when it moves by one, and every row of
    /// every layer otherwise.
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// The rows whose shown bytes changed at the latest generation, inclusive, in any layer;
    /// `None` before the first refresh.
    #[must_use]
    pub const fn dirty_rows(&self) -> Option<RowRange> {
        self.dirty
    }

    /// Per layer, whether its shown bytes changed at the latest generation.
    #[must_use]
    pub fn dirty_layers(&self) -> &[bool] {
        &self.dirty_layers
    }

    /// Whether some cell is still on its way to its target.
    #[must_use]
    pub const fn is_blending(&self) -> bool {
        self.blending.is_some()
    }

    /// How many refreshes changed some target.
    #[must_use]
    pub const fn rebuilds(&self) -> u64 {
        self.rebuilds
    }

    /// How many blend steps moved some shown byte. Evidence for the steady-state tests that a
    /// window held a blend. Not part of the coverage's interface.
    #[doc(hidden)]
    #[must_use]
    pub const fn blend_steps(&self) -> u64 {
        self.blend_steps
    }

    /// Every growable buffer this coverage retains, as `(name, address, capacity in elements)`.
    ///
    /// Evidence for the steady-state tests that a refresh reuses storage. Not part of the
    /// coverage's interface.
    #[doc(hidden)]
    pub fn retained_buffers(&self) -> impl Iterator<Item = (&'static str, usize, usize)> + '_ {
        [
            (
                "creep_coverage.bits",
                self.bits.as_ptr().addr(),
                self.bits.capacity(),
            ),
            (
                "creep_coverage.targets",
                self.targets.as_ptr().addr(),
                self.targets.capacity(),
            ),
            (
                "creep_coverage.shown",
                self.shown.as_ptr().addr(),
                self.shown.capacity(),
            ),
            (
                "creep_coverage.blending_layers",
                self.blending_layers.as_ptr().addr(),
                self.blending_layers.capacity(),
            ),
            (
                "creep_coverage.dirty_layers",
                self.dirty_layers.as_ptr().addr(),
                self.dirty_layers.capacity(),
            ),
        ]
        .into_iter()
    }

    // PERFORMANCE RATIONALE:
    // Why: The source's bits are rewritten up to 25 times a second, and the terrain reads one
    // byte per cell and layer on every ground fragment it draws.
    // What: The retained bits are compared a word (64 cells) at a time per layer, and only the
    // cells of a changed word are rewritten; a frame whose stamp did not move costs one
    // comparison.
    // Trade-off: The bits are held a second time beside the source's own copy, so the
    // comparison needs no history from the source.
    /// Brings the targets of `layers` look layers up to date with `bits`, the creep of a map of
    /// `size` cells for `session`, read when the source's `stamp` was as given.
    ///
    /// Returns whether some target changed. `size` is `None` when no battle is committed; the
    /// coverage then holds nothing. Each layer's bits may be shorter than the map needs (a
    /// missing word has no creep, and no bits are no creep at all); longer, they do not fit the
    /// map and show no creep. A new session, map size or layer count shows its targets at once;
    /// otherwise the changed cells blend toward them ([`Self::ease`]).
    pub fn refresh<B: LayerBits + ?Sized>(
        &mut self,
        session: Option<SessionGeneration>,
        size: Option<UVec2>,
        stamp: u64,
        (layers, bits): (usize, &B),
    ) -> bool {
        let size = size.unwrap_or(UVec2::ZERO);
        let key = (session, size, layers, stamp);
        if self.key == Some(key) {
            return false;
        }
        self.key = Some(key);
        let cells = size.x as usize * size.y as usize;
        let needed = cells.div_ceil(WORD_CELLS);
        let fits = bits.word_count() <= needed;
        let basis = (session, size, layers);
        let fresh = self.basis != Some(basis) || self.targets.len() != cells * layers;
        if fresh {
            self.reset(basis, cells, needed);
        }
        let mut changed: Option<RowRange> = None;
        for layer in 0..layers {
            for index in 0..needed {
                let word = if fits { bits.word(layer, index) } else { 0 };
                if let Some(rows) = self.retarget(layer, index, word, (cells, size.x)) {
                    changed = Some(union_range(changed, rows));
                    if let Some(blending) = self.blending_layers.get_mut(layer) {
                        *blending = true;
                    }
                }
            }
        }
        let Some(rows) = changed else {
            return false;
        };
        self.rebuilds += 1;
        if fresh {
            // A new session or map shows what it starts with at once; the reset already marked
            // every row dirty and moved the generation.
            self.shown.clone_from(&self.targets);
            self.blending_layers.fill(false);
        } else {
            self.blending = Some(union_range(self.blending, rows));
        }
        true
    }

    /// Takes `word` as word `index` of layer `layer`'s bits on a map of `cells` cells, `width`
    /// wide, rewriting the targets of the cells whose bit flipped. Returns the rows of those
    /// cells, if any.
    fn retarget(
        &mut self,
        layer: usize,
        index: usize,
        word: u64,
        (cells, width): (usize, u32),
    ) -> Option<RowRange> {
        let needed = cells.div_ceil(WORD_CELLS);
        let held = self.bits.get_mut(layer * needed + index)?;
        let flipped = *held ^ word;
        if flipped == 0 {
            return None;
        }
        *held = word;
        let first = index * WORD_CELLS;
        let mut rows = None;
        for bit in 0..WORD_CELLS {
            let cell = first + bit;
            if cell >= cells {
                break;
            }
            if flipped & (1 << bit) == 0 {
                continue;
            }
            if let Some(target) = self.targets.get_mut(layer * cells + cell) {
                *target = if word & (1 << bit) == 0 {
                    0
                } else {
                    FULL_COVERAGE
                };
                rows = Some(union_row(rows, row_of(cell, width)));
            }
        }
        rows
    }

    // PERFORMANCE RATIONALE:
    // Why: A blend runs on every frame for a second after creep changes, and a Swarm base's
    // creep changes every few ticks while it grows or recedes.
    // What: Only the rows that hold a blending cell are visited, in the layers that hold one,
    // and the rows and layers that changed are handed to the upload, which writes only those; a
    // frame without a blend costs one test.
    // Trade-off: A row range shared by every layer rather than a list of cells: a blend in two
    // far corners visits the rows between them too.
    /// Moves every shown byte toward its target by one frame of `dt_seconds` (seconds of the
    /// presentation clock) of a blend that takes `blend_seconds` from bare to full creep.
    ///
    /// Returns whether any shown byte moved. With `dt_seconds` zero (the clock paused) nothing
    /// moves; with `blend_seconds` zero every cell reaches its target at once. A byte never
    /// passes its target, so each cell moves monotonically, and a cell moving from one layer to
    /// another eases down in one while it eases up in the other at the same rate.
    pub fn ease(&mut self, dt_seconds: f32, blend_seconds: f32) -> bool {
        let Some((first, last)) = self.blending else {
            return false;
        };
        let step = fade_step(dt_seconds, blend_seconds);
        if step == 0 {
            return false;
        }
        let width = self.size.x as usize;
        let cells = width * self.size.y as usize;
        let mut still: Option<RowRange> = None;
        for layer in 0..self.layers {
            let blending = self.blending_layers.get(layer).copied().unwrap_or(false);
            if let Some(dirty) = self.dirty_layers.get_mut(layer) {
                *dirty = blending;
            }
            if !blending {
                continue;
            }
            let base = layer * cells;
            let start = base + first as usize * width;
            let end = (base + (last as usize + 1) * width).min(base + cells);
            let mut layer_still = false;
            let rows = self
                .shown
                .get_mut(start..end)
                .zip(self.targets.get(start..end));
            if let Some((shown, targets)) = rows {
                for (offset, (shown, target)) in shown.iter_mut().zip(targets).enumerate() {
                    *shown = ease_level(*target, *shown, step);
                    if *shown != *target {
                        let row = row_of(start - base + offset, self.size.x);
                        still = Some(union_row(still, row));
                        layer_still = true;
                    }
                }
            }
            if let Some(blending) = self.blending_layers.get_mut(layer) {
                *blending = layer_still;
            }
        }
        self.blending = still;
        self.dirty = Some((first, last));
        self.generation += 1;
        self.blend_steps += 1;
        true
    }

    /// Starts a fresh picture for `basis`: every cell of every layer bare, nothing blending,
    /// every row of every layer dirty.
    fn reset(&mut self, basis: ShownBasis, cells: usize, words: usize) {
        self.basis = Some(basis);
        self.size = basis.1;
        self.layers = basis.2;
        let layers = self.layers;
        self.bits.clear();
        self.bits.resize(words * layers, 0);
        self.targets.clear();
        self.targets.resize(cells * layers, 0);
        self.shown.clear();
        self.shown.resize(cells * layers, 0);
        self.blending = None;
        self.blending_layers.clear();
        self.blending_layers.resize(layers, false);
        self.dirty_layers.clear();
        self.dirty_layers.resize(layers, true);
        self.dirty = (self.size.y > 0).then(|| (0, self.size.y - 1));
        self.generation += 1;
    }
}

/// The row of row-major cell `cell` on a map `width` cells wide.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a cell index of a map whose sides fit u32 has a row that fits u32"
)]
fn row_of(cell: usize, width: u32) -> u32 {
    (cell / (width.max(1) as usize)) as u32
}

/// `range` grown to hold `row`.
fn union_row(range: Option<RowRange>, row: u32) -> RowRange {
    union_range(range, (row, row))
}

/// `range` grown to hold `rows`.
fn union_range(range: Option<RowRange>, rows: RowRange) -> RowRange {
    match range {
        Some((first, last)) => (first.min(rows.0), last.max(rows.1)),
        None => rows,
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "a failed test is a panic")]
mod tests {
    use super::*;

    const SESSION: Option<SessionGeneration> = Some(SessionGeneration::FIRST);
    /// A map 10 cells wide and 8 high: 80 cells over two words, the second partly used.
    const SIZE: Option<UVec2> = Some(UVec2::new(10, 8));

    /// One layer of `words`.
    fn one(words: &[u64]) -> (usize, &[u64]) {
        (1, words)
    }

    /// The bits of `cells` on the 10 by 8 map.
    fn bits(cells: &[usize]) -> Vec<u64> {
        let mut words = vec![0_u64; 2];
        for cell in cells {
            words[cell / 64] |= 1 << (cell % 64);
        }
        words
    }

    /// A coverage that has shown `cells` since its session began.
    fn started(cells: &[usize]) -> CreepCoverage {
        let mut coverage = CreepCoverage::default();
        coverage.refresh(SESSION, SIZE, 1, one(&bits(cells)));
        coverage
    }

    /// The first refresh of a session shows its creep at once: start creep is there on the
    /// first frame (creep plan CR-6), with no blend in from bare ground.
    #[test]
    fn a_new_session_shows_its_creep_at_once() {
        let coverage = started(&[0, 11, 63, 64, 79]);
        for (cell, level) in coverage.levels().iter().enumerate() {
            let expected = if [0, 11, 63, 64, 79].contains(&cell) {
                FULL_COVERAGE
            } else {
                0
            };
            assert_eq!(*level, expected, "cell {cell}");
        }
        assert!(!coverage.is_blending());
        assert_eq!(coverage.dirty_rows(), Some((0, 7)), "the whole map is new");
        assert_eq!(coverage.size(), UVec2::new(10, 8));
    }

    /// A cell claimed later blends in over the blend time, monotonically, and only the rows
    /// holding it are handed to the upload; a receding cell blends out the same way.
    #[test]
    fn a_claimed_cell_blends_in_and_a_receding_cell_blends_out() {
        let mut coverage = started(&[0]);
        let generation = coverage.generation();
        assert!(coverage.refresh(SESSION, SIZE, 2, one(&bits(&[0, 35]))));
        assert_eq!(coverage.targets()[35], FULL_COVERAGE);
        assert_eq!(coverage.levels()[35], 0, "not yet blended");
        assert!(coverage.is_blending());
        assert_eq!(
            coverage.generation(),
            generation,
            "nothing shown changed yet"
        );
        let mut previous = 0;
        let mut frames = 0;
        while coverage.is_blending() {
            assert!(coverage.ease(0.1, 1.0));
            assert_eq!(coverage.dirty_rows(), Some((3, 3)), "cell 35 is on row 3");
            let level = coverage.levels()[35];
            assert!(level > previous, "monotonic");
            previous = level;
            frames += 1;
        }
        assert_eq!(previous, FULL_COVERAGE);
        assert_eq!(frames, 10, "one second at 0.1 s a frame");
        assert!(coverage.refresh(SESSION, SIZE, 3, one(&bits(&[35]))));
        while coverage.ease(0.25, 1.0) {}
        assert_eq!(coverage.levels()[0], 0, "receded");
        assert_eq!(coverage.levels()[35], FULL_COVERAGE, "kept");
    }

    /// With the clock paused nothing moves; with no blend time a change shows at once.
    #[test]
    fn a_paused_clock_holds_and_no_blend_time_cuts() {
        let mut coverage = started(&[]);
        coverage.refresh(SESSION, SIZE, 2, one(&bits(&[5])));
        let generation = coverage.generation();
        assert!(!coverage.ease(0.0, 1.0), "paused");
        assert_eq!(coverage.generation(), generation);
        assert_eq!(coverage.levels()[5], 0);
        assert!(coverage.ease(0.016, 0.0), "no blend time");
        assert_eq!(coverage.levels()[5], FULL_COVERAGE);
        assert!(!coverage.is_blending());
    }

    /// An unchanged stamp costs nothing; a moved stamp with the same bits changes no target.
    #[test]
    fn the_targets_change_only_where_the_bits_did() {
        let mut coverage = started(&[3]);
        let rebuilds = coverage.rebuilds();
        assert!(
            !coverage.refresh(SESSION, SIZE, 1, one(&bits(&[3, 4]))),
            "same stamp"
        );
        assert_eq!(coverage.targets()[4], 0, "an unchanged stamp is not read");
        assert!(
            !coverage.refresh(SESSION, SIZE, 2, one(&bits(&[3]))),
            "same bits"
        );
        assert_eq!(coverage.rebuilds(), rebuilds);
        assert!(!coverage.is_blending());
    }

    /// A word boundary and the unused tail of the last word: bit 63 is cell 63, bit 0 of the
    /// second word cell 64, and bits past the map's 80 cells are ignored.
    #[test]
    fn bits_map_to_cells_across_word_boundaries() {
        let mut words = bits(&[63, 64]);
        words[1] |= 1 << 20; // cell 84, past the map
        let coverage = {
            let mut coverage = CreepCoverage::default();
            coverage.refresh(SESSION, SIZE, 1, one(&words));
            coverage
        };
        let set: Vec<usize> = coverage
            .levels()
            .iter()
            .enumerate()
            .filter(|(_, level)| **level == FULL_COVERAGE)
            .map(|(cell, _)| cell)
            .collect();
        assert_eq!(set, vec![63, 64]);
        assert_eq!(coverage.levels().len(), 80);
    }

    /// Fewer words than the map needs read as no creep past them; more words do not fit the map
    /// and show no creep at all (fails closed); no session shows nothing.
    #[test]
    fn bits_that_do_not_fit_show_no_creep() {
        let mut coverage = started(&[1, 70]);
        coverage.refresh(SESSION, SIZE, 2, one(&bits(&[1])[..1]));
        while coverage.ease(1.0, 1.0) {}
        assert_eq!(coverage.levels()[1], FULL_COVERAGE);
        assert_eq!(coverage.levels()[70], 0, "a missing word is no creep");
        coverage.refresh(SESSION, SIZE, 3, one(&[u64::MAX; 3]));
        while coverage.ease(1.0, 1.0) {}
        assert!(coverage.levels().iter().all(|level| *level == 0));
        coverage.refresh(None, None, 4, one(&[]));
        assert_eq!(coverage.levels().len(), 0, "no battle, no cells");
        assert_eq!(coverage.size(), UVec2::ZERO);
    }

    /// A new session starts a fresh picture: its creep shows at once and the previous battle's
    /// creep does not fade out over it.
    #[test]
    fn a_new_session_does_not_blend_from_the_previous_one() {
        let mut coverage = started(&[2]);
        let next = Some(SessionGeneration::FIRST.next().expect("a second session"));
        coverage.refresh(next, SIZE, 1, one(&bits(&[9])));
        assert_eq!(coverage.levels()[2], 0);
        assert_eq!(coverage.levels()[9], FULL_COVERAGE);
        assert!(!coverage.is_blending());
    }

    /// A blend reuses every retained buffer, and a settled coverage does not move.
    #[test]
    fn a_blend_allocates_nothing_and_a_settled_coverage_does_not_move() {
        let mut coverage = started(&[0, 1, 2]);
        let buffers: Vec<_> = coverage.retained_buffers().collect();
        for stamp in 2..40_u64 {
            let cell = usize::try_from(stamp % 80).expect("small");
            coverage.refresh(SESSION, SIZE, stamp, one(&bits(&[cell, 79 - cell])));
            coverage.ease(0.05, 1.0);
        }
        let after: Vec<_> = coverage.retained_buffers().collect();
        assert_eq!(after, buffers, "no retained buffer moved or grew");
        while coverage.ease(1.0, 1.0) {}
        let generation = coverage.generation();
        assert!(!coverage.ease(0.016, 1.0));
        assert_eq!(coverage.generation(), generation);
    }
}
