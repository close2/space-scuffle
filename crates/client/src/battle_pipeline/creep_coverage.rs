//! One creep coverage byte per map cell, the form the terrain draws creep from (plan
//! `2026-12-02-creep` §4, D-11, WP8).
//!
//! # Responsibility
//! Owns [`CreepCoverage`]: per map cell, row-major, the **target** coverage of the cell (255
//! where the creep bits say creep, 0 elsewhere) and the **shown** coverage it is drawn at, which
//! blends toward its target over the look's `blend_seconds` (5.0.14 `CreepBlendTime` 1 s, creep
//! plan §2.1 S10), so a cell claimed by a source grows in and a receding cell fades out. The
//! terrain samples the shown bytes as a filtered `R8Unorm` texture (`creep.wgsl`), uploaded in
//! place by the render world, only the rows that changed, whenever [`CreepCoverage::generation`]
//! moves (`crate::creep::upload`); the minimap tints its cells by the same texture.
//!
//! # Where the bits come from
//! - A battle presented to a player (a [`BattleFog`] exists): the creep the viewer **knows**, as
//!   the view published it (creep plan D-12, [`BattleFog::creep`]). Visible cells hold the true
//!   creep, explored cells in fog the creep last seen there (so remembered creep stays drawn,
//!   and the fog of war, applied after lighting, dims it like the ground under it), unexplored
//!   cells none. Nothing here reads the truth for such a battle, so nothing can leak.
//! - The sandbox (no fog): the true creep of the session's world, as every other part of the
//!   sandbox shows the truth.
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
//!   reaches it within `blend_seconds` plus one frame. A new session or map size shows its
//!   targets at once (no creep fades in from a previous battle).
//! - It fails closed: bits that do not fit the map (more words than its cells need) show no
//!   creep.
//! - [`CreepCoverage::dirty_rows`] holds every row whose shown bytes changed at the latest
//!   generation; [`CreepCoverage::generation`] moves exactly when some shown byte may have
//!   changed.
//! - After the first refresh of a map, refreshing and blending allocate nothing.

use bevy::prelude::*;

use super::commands::SessionGeneration;
use super::fog_field::{ease_level, fade_step};

/// The coverage byte of a cell with creep.
pub const FULL_COVERAGE: u8 = u8::MAX;

/// Cells per bit word of the creep bits.
const WORD_CELLS: usize = 64;

/// What the targets were last built from: the session, the map's size and a stamp that moves
/// whenever the bits may have changed (the fog's refill count, or the world's tick).
type CoverageKey = (Option<SessionGeneration>, UVec2, u64);

/// What the shown bytes belong to: the session and the map's size. A change of either shows the
/// new targets at once.
type ShownBasis = (Option<SessionGeneration>, UVec2);

/// An inclusive range of map rows, `(first, last)`.
pub type RowRange = (u32, u32);

/// The coverage of every map cell by the creep the presentation shows, row-major with the
/// map's width as stride.
#[derive(Resource, Debug, Default)]
pub struct CreepCoverage {
    /// Map width and height in cells; zero before the first refresh.
    size: UVec2,
    /// The bits the targets were built from, one per cell, as the source gave them.
    bits: Vec<u64>,
    /// The coverage each cell's bit asks for: [`FULL_COVERAGE`] or `0`.
    targets: Vec<u8>,
    /// The coverage each cell is drawn at, blending toward its target.
    shown: Vec<u8>,
    /// What the targets were last built from.
    key: Option<CoverageKey>,
    /// What the shown bytes belong to.
    basis: Option<ShownBasis>,
    /// Rows holding a cell whose shown byte differs from its target; `None` when none does.
    blending: Option<RowRange>,
    /// Rows whose shown bytes changed at the latest generation.
    dirty: Option<RowRange>,
    /// Moves whenever the shown bytes may have changed.
    generation: u64,
    /// How many refreshes changed some target.
    rebuilds: u64,
    /// How many blend steps moved some shown byte (evidence for the steady-state tests).
    blend_steps: u64,
}

impl CreepCoverage {
    /// Map width and height in cells that [`Self::levels`] covers; zero before the first refresh.
    #[must_use]
    pub const fn size(&self) -> UVec2 {
        self.size
    }

    /// The coverage every cell is drawn at, `0` bare to [`FULL_COVERAGE`] creep, row-major with
    /// [`Self::size`]'s width as stride. Empty before the first refresh.
    #[must_use]
    pub fn levels(&self) -> &[u8] {
        &self.shown
    }

    /// The coverage each cell's creep bit asks for, row-major like [`Self::levels`].
    #[must_use]
    pub fn targets(&self) -> &[u8] {
        &self.targets
    }

    /// Moves whenever the shown bytes may have changed; the render world uploads
    /// [`Self::dirty_rows`] when it moves by one, and every row otherwise.
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// The rows whose shown bytes changed at the latest generation, inclusive; `None` before
    /// the first refresh.
    #[must_use]
    pub const fn dirty_rows(&self) -> Option<RowRange> {
        self.dirty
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
        ]
        .into_iter()
    }

    // PERFORMANCE RATIONALE:
    // Why: The source's bits are rewritten up to 25 times a second, and the terrain reads one
    // byte per cell on every ground fragment it draws.
    // What: The retained bits are compared a word (64 cells) at a time, and only the cells of a
    // changed word are rewritten; a frame whose stamp did not move costs one comparison.
    // Trade-off: The bits are held a second time beside the source's own copy, so the
    // comparison needs no history from the source.
    /// Brings the targets up to date with `words`, the creep bits of a map of `size` cells for
    /// `session`, read when the source's `stamp` was as given.
    ///
    /// Returns whether some target changed. `size` is `None` when no battle is committed; the
    /// coverage then holds nothing. `words` may be shorter than the map needs (a missing word
    /// has no creep, and an empty slice is no creep at all); longer, it does not fit the map and
    /// shows no creep. A new session or map size shows its targets at once; otherwise the
    /// changed cells blend toward them ([`Self::ease`]).
    pub fn refresh(
        &mut self,
        session: Option<SessionGeneration>,
        size: Option<UVec2>,
        stamp: u64,
        words: &[u64],
    ) -> bool {
        let size = size.unwrap_or(UVec2::ZERO);
        let key = (session, size, stamp);
        if self.key == Some(key) {
            return false;
        }
        self.key = Some(key);
        let cells = size.x as usize * size.y as usize;
        let needed = cells.div_ceil(WORD_CELLS);
        let fits = words.len() <= needed;
        let basis = (session, size);
        let fresh = self.basis != Some(basis) || self.targets.len() != cells;
        if fresh {
            self.reset(basis, cells, needed);
        }
        let mut changed: Option<RowRange> = None;
        for index in 0..needed {
            let word = if fits {
                words.get(index).copied().unwrap_or(0)
            } else {
                0
            };
            let Some(held) = self.bits.get_mut(index) else {
                break;
            };
            let flipped = *held ^ word;
            if flipped == 0 {
                continue;
            }
            *held = word;
            let first = index * WORD_CELLS;
            for bit in 0..WORD_CELLS {
                let cell = first + bit;
                if cell >= cells {
                    break;
                }
                if flipped & (1 << bit) == 0 {
                    continue;
                }
                if let Some(target) = self.targets.get_mut(cell) {
                    *target = if word & (1 << bit) == 0 {
                        0
                    } else {
                        FULL_COVERAGE
                    };
                }
                changed = Some(union_row(changed, row_of(cell, size.x)));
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
        } else {
            self.blending = Some(match self.blending {
                Some(blending) => union_range(Some(blending), rows),
                None => rows,
            });
        }
        true
    }

    // PERFORMANCE RATIONALE:
    // Why: A blend runs on every frame for a second after creep changes, and a Swarm base's
    // creep changes every few ticks while it grows or recedes.
    // What: Only the rows that hold a blending cell are visited, and the rows that changed are
    // handed to the upload, which writes only those; a frame without a blend costs one test.
    // Trade-off: A row range rather than a list of cells: a blend in two far corners visits the
    // rows between them too.
    /// Moves every shown byte toward its target by one frame of `dt_seconds` (seconds of the
    /// presentation clock) of a blend that takes `blend_seconds` from bare to full creep.
    ///
    /// Returns whether any shown byte moved. With `dt_seconds` zero (the clock paused) nothing
    /// moves; with `blend_seconds` zero every cell reaches its target at once. A byte never
    /// passes its target, so each cell moves monotonically.
    pub fn ease(&mut self, dt_seconds: f32, blend_seconds: f32) -> bool {
        let Some((first, last)) = self.blending else {
            return false;
        };
        let step = fade_step(dt_seconds, blend_seconds);
        if step == 0 {
            return false;
        }
        let width = self.size.x as usize;
        let start = first as usize * width;
        let end = ((last as usize + 1) * width).min(self.shown.len());
        let mut still: Option<RowRange> = None;
        let rows = self
            .shown
            .get_mut(start..end)
            .zip(self.targets.get(start..end));
        if let Some((shown, targets)) = rows {
            for (offset, (shown, target)) in shown.iter_mut().zip(targets).enumerate() {
                *shown = ease_level(*target, *shown, step);
                if *shown != *target {
                    still = Some(union_row(still, row_of(start + offset, self.size.x)));
                }
            }
        }
        self.blending = still;
        self.dirty = Some((first, last));
        self.generation += 1;
        self.blend_steps += 1;
        true
    }

    /// Starts a fresh picture for `basis`: every cell bare, nothing blending, every row dirty.
    fn reset(&mut self, basis: ShownBasis, cells: usize, words: usize) {
        self.basis = Some(basis);
        self.size = basis.1;
        self.bits.clear();
        self.bits.resize(words, 0);
        self.targets.clear();
        self.targets.resize(cells, 0);
        self.shown.clear();
        self.shown.resize(cells, 0);
        self.blending = None;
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
        coverage.refresh(SESSION, SIZE, 1, &bits(cells));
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
        assert!(coverage.refresh(SESSION, SIZE, 2, &bits(&[0, 35])));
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
        assert!(coverage.refresh(SESSION, SIZE, 3, &bits(&[35])));
        while coverage.ease(0.25, 1.0) {}
        assert_eq!(coverage.levels()[0], 0, "receded");
        assert_eq!(coverage.levels()[35], FULL_COVERAGE, "kept");
    }

    /// With the clock paused nothing moves; with no blend time a change shows at once.
    #[test]
    fn a_paused_clock_holds_and_no_blend_time_cuts() {
        let mut coverage = started(&[]);
        coverage.refresh(SESSION, SIZE, 2, &bits(&[5]));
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
            !coverage.refresh(SESSION, SIZE, 1, &bits(&[3, 4])),
            "same stamp"
        );
        assert_eq!(coverage.targets()[4], 0, "an unchanged stamp is not read");
        assert!(
            !coverage.refresh(SESSION, SIZE, 2, &bits(&[3])),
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
            coverage.refresh(SESSION, SIZE, 1, &words);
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
        coverage.refresh(SESSION, SIZE, 2, &bits(&[1])[..1]);
        while coverage.ease(1.0, 1.0) {}
        assert_eq!(coverage.levels()[1], FULL_COVERAGE);
        assert_eq!(coverage.levels()[70], 0, "a missing word is no creep");
        coverage.refresh(SESSION, SIZE, 3, &[u64::MAX; 3]);
        while coverage.ease(1.0, 1.0) {}
        assert!(coverage.levels().iter().all(|level| *level == 0));
        coverage.refresh(None, None, 4, &[]);
        assert_eq!(coverage.levels().len(), 0, "no battle, no cells");
        assert_eq!(coverage.size(), UVec2::ZERO);
    }

    /// A new session starts a fresh picture: its creep shows at once and the previous battle's
    /// creep does not fade out over it.
    #[test]
    fn a_new_session_does_not_blend_from_the_previous_one() {
        let mut coverage = started(&[2]);
        let next = Some(SessionGeneration::FIRST.next().expect("a second session"));
        coverage.refresh(next, SIZE, 1, &bits(&[9]));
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
            coverage.refresh(SESSION, SIZE, stamp, &bits(&[cell, 79 - cell]));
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
