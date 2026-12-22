//! The exact squared Euclidean distance transform shared by the clearance field and the
//! clean-room wall-distance field.
//!
//! # Responsibility
//! Given a rectangular lattice of points and a set of *source* points, this module computes for
//! every point the exact squared Euclidean distance, in squared lattice steps, to the nearest
//! source. It owns the one implementation of the two-pass transform of Meijster, Roerdink and
//! Hesselink (2000) in the crate: [`crate::pathfinding`]'s clearance field runs it on the
//! half-cell lattice, [`super::WallDistanceField`] on the quarter-cell lattice, once from the
//! walls and once from the free points (the depth inside a wall).
//!
//! # Invariants
//! - Integer arithmetic only, so every target computes the same distances (charter §3.1).
//! - A point with no source anywhere on the lattice gets a value of at least
//!   [`EdtScratch::unreached_square`]; every reached point's value is below it. A lattice whose
//!   border is all sources, as the clearance lattice's is, never produces such a value.
//! - The scratch buffers are retained between runs; a run allocates nothing once they are sized.

/// Retained buffers of the transform, sized for one lattice.
#[derive(Debug, Clone)]
pub(crate) struct EdtScratch {
    columns: usize,
    rows: usize,
    /// One-dimensional distance to the nearest source along each column, capped.
    column_distance: Vec<u32>,
    /// The same for horizontal source pairs ([`Self::run_midpoints`]); empty until first used.
    pair_distance: Vec<u32>,
    /// Column index of each parabola in the row's lower envelope.
    envelope_column: Vec<usize>,
    /// First row position at which each parabola is the minimum.
    envelope_start: Vec<usize>,
    /// The squared heights of one doubled row ([`Self::run_midpoints`]); empty until first used.
    squared_heights: Vec<i64>,
}

impl EdtScratch {
    /// Buffers for a lattice of `columns × rows` points (both at least 1).
    pub(crate) fn new(columns: usize, rows: usize) -> Self {
        Self {
            columns,
            rows,
            column_distance: vec![0; columns * rows],
            pair_distance: Vec::new(),
            envelope_column: vec![0; columns],
            envelope_start: vec![0; columns],
            squared_heights: Vec::new(),
        }
    }

    /// The column distance a column with no source carries: one more than any real distance on
    /// the lattice, so that the parabola arithmetic stays far inside `i64`.
    fn cap(&self) -> u32 {
        u32::try_from(self.columns + self.rows).unwrap_or(u32::MAX / 4)
    }

    /// The smallest squared distance a point with no source on the lattice can report: every
    /// reached point's squared distance is at most `(columns − 1)² + (rows − 1)²`, below this.
    pub(crate) fn unreached_square(&self) -> u32 {
        self.cap().saturating_mul(self.cap())
    }

    /// Writes into `out` (one value per point, row-major, `columns · rows` long) the exact squared
    /// distance from every point to the nearest point for which `is_source(index)` holds.
    // PERFORMANCE RATIONALE:
    // Why: The clearance field and the wall-distance field are recomputed for the whole map on
    // every structure change, and a naive nearest-source search visits O(points · sources) pairs.
    // What: The two-pass transform of Meijster et al. runs in O(points). The first pass finds
    // the nearest source along each column; the second takes the lower envelope of the resulting
    // parabolas along each row. All arithmetic is integer, so the result is deterministic.
    // Trade-off: Retained scratch buffers and an algorithm that needs explaining, in exchange
    // for an exact field with no heap allocation per recomputation.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_possible_wrap,
        clippy::cast_sign_loss,
        reason = "lattice coordinates are at most a few thousand, far below i64::MAX, and \
                  `first` is past a valid start and below `columns` where it is converted"
    )]
    pub(crate) fn run(&mut self, is_source: impl Fn(usize) -> bool, out: &mut [u32]) {
        let (columns, rows) = (self.columns, self.rows);
        let cap = self.cap();
        column_pass(columns, rows, cap, &is_source, &mut self.column_distance);

        for y in 0..rows {
            let row = y * columns;
            let height = |x: usize| i64::from(self.column_distance[row + x]);
            let parabola = |at: usize, x: usize| {
                let across = at as i64 - x as i64;
                across * across + height(x) * height(x)
            };
            let crossing = |left: usize, right: usize| {
                let (l, r) = (left as i64, right as i64);
                (r * r - l * l + height(right) * height(right) - height(left) * height(left))
                    .div_euclid(2 * (r - l))
            };

            let mut top = 0_usize;
            self.envelope_column[0] = 0;
            self.envelope_start[0] = 0;
            for x in 1..columns {
                loop {
                    let start = self.envelope_start[top];
                    if parabola(start, self.envelope_column[top]) <= parabola(start, x) {
                        let first = crossing(self.envelope_column[top], x) + 1;
                        if first < columns as i64 {
                            top += 1;
                            self.envelope_column[top] = x;
                            self.envelope_start[top] = first as usize;
                        }
                        break;
                    }
                    if top == 0 {
                        self.envelope_column[0] = x;
                        break;
                    }
                    top -= 1;
                }
            }
            for x in (0..columns).rev() {
                let squared = parabola(x, self.envelope_column[top]);
                out[row + x] = u32::try_from(squared).unwrap_or(u32::MAX);
                if top > 0 && x == self.envelope_start[top] {
                    top -= 1;
                }
            }
        }
    }
    /// After [`Self::run`] with the same `is_source`, writes the exact squared distance, in
    /// squared **half** lattice steps, from the midpoint of every lattice edge and the centre of
    /// every lattice cell to the nearest
    /// source **or source segment**: the closed segment between two 4-adjacent sources counts as
    /// a source, as a wall line through them does. `east[y · columns + x]` is the edge from
    /// `(x, y)` to `(x + 1, y)` and `north[y · columns + x]` the edge from `(x, y)` to
    /// `(x, y + 1)`; `centre[y · columns + x]` is the cell from `(x, y)` to `(x + 1, y + 1)`. The
    /// entries of the last column (`east`, `centre`) and of the last row (`north`, `centre`) have
    /// no edge or cell and are left unchanged. An edge with nothing on the lattice gets at least
    /// [`Self::unreached_half_square`]. (At a lattice point the nearest point of a segment is a
    /// source, so [`Self::run`]'s values need no segments.)
    ///
    /// On the doubled lattice (half steps) the sources are the even points, the midpoints of
    /// horizontal source pairs (odd column, even row) and of vertical pairs (even column, odd
    /// row). Every query lies on that lattice, and the foot of a query on an axis segment does
    /// too, so these points give the segment distances exactly. Along a doubled column, the
    /// distance from an even row is that of [`Self::run`]'s column pass (doubled) in an even
    /// column, and of a second column pass over the horizontal pairs in an odd one; from an odd
    /// row `2y + 1` it is 0 on a vertical pair, else one more than the nearer of rows `2y` and
    /// `2y + 2`. The row pass takes the lower envelope over the doubled row, as [`Self::run`]
    /// does over a row, and reads it at the odd columns of even rows (`east`), the even columns
    /// of odd rows (`north`) and the odd columns of odd rows (`centre`).
    // PERFORMANCE RATIONALE:
    // Why: A wall-distance field needs the exact distance at edge midpoints (plan
    // `2026-12-20-cleanroom-movement` Amendment 24 (C8c), B-439) on every belief change, for
    // the whole lattice.
    // What: The column pass of the last `run` is reused and one more 1-D pass covers the
    // horizontal pairs; the doubled lattice's column distances are derived from them, never
    // stored, so only the row passes run on the doubled rows.
    // Trade-off: A call order (`run` first, same sources) the caller must keep, and a second
    // envelope routine with a query stride beside `run`'s.
    pub(crate) fn run_midpoints(
        &mut self,
        is_source: impl Fn(usize) -> bool,
        east: &mut [u32],
        north: &mut [u32],
        centre: &mut [u32],
    ) {
        let (columns, rows) = (self.columns, self.rows);
        let cap = self.cap();
        let doubled = 2 * columns - 1;
        self.pair_distance.resize(columns * rows, 0);
        self.envelope_column.resize(doubled, 0);
        self.envelope_start.resize(doubled, 0);
        let pair = |p: usize| p % columns + 1 < columns && is_source(p) && is_source(p + 1);
        column_pass(columns, rows, cap, pair, &mut self.pair_distance);
        let Self {
            column_distance,
            pair_distance,
            envelope_column,
            envelope_start,
            squared_heights,
            ..
        } = self;
        let even_row = |y: usize, j: usize| {
            let p = y * columns + j / 2;
            2 * i64::from(if j.is_multiple_of(2) {
                column_distance[p]
            } else {
                pair_distance[p]
            })
        };
        for y in 0..rows {
            squared_heights.clear();
            squared_heights.extend((0..doubled).map(|j| even_row(y, j).pow(2)));
            envelope(
                squared_heights,
                envelope_column,
                envelope_start,
                (1, 2),
                |j, s| {
                    east[y * columns + j / 2] = s;
                },
            );
        }
        for y in 0..rows.saturating_sub(1) {
            let height = |j: usize| {
                let p = y * columns + j / 2;
                if j.is_multiple_of(2) && is_source(p) && is_source(p + columns) {
                    0
                } else {
                    even_row(y, j).min(even_row(y + 1, j)) + 1
                }
            };
            squared_heights.clear();
            squared_heights.extend((0..doubled).map(|j| height(j).pow(2)));
            envelope(
                squared_heights,
                envelope_column,
                envelope_start,
                (0, 1),
                |j, s| {
                    let out = if j.is_multiple_of(2) {
                        &mut *north
                    } else {
                        &mut *centre
                    };
                    out[y * columns + j / 2] = s;
                },
            );
        }
    }

    /// The smallest squared half-step distance an edge midpoint with nothing on the lattice
    /// can report ([`Self::run_midpoints`]): every reached midpoint's value is below it.
    pub(crate) fn unreached_half_square(&self) -> u32 {
        self.unreached_square().saturating_mul(4)
    }
}

/// The 1-D distance along each column to the nearest point for which `is_source` holds, capped
/// at `cap`, into `out` (row-major).
fn column_pass(
    columns: usize,
    rows: usize,
    cap: u32,
    is_source: impl Fn(usize) -> bool,
    out: &mut [u32],
) {
    for x in 0..columns {
        let mut distance = cap;
        for y in 0..rows {
            distance = if is_source(y * columns + x) {
                0
            } else {
                distance.saturating_add(1).min(cap)
            };
            out[y * columns + x] = distance;
        }
        for y in (0..rows.saturating_sub(1)).rev() {
            let above = out[(y + 1) * columns + x].saturating_add(1).min(cap);
            let here = &mut out[y * columns + x];
            *here = (*here).min(above);
        }
    }
}

/// One doubled row of [`EdtScratch::run_midpoints`]: the lower envelope of the parabolas of the
/// sites at positions `0..squares.len()` with squared heights `squares[j]`, read at the positions
/// `first, first + stride, …` below that count. `emit(j, squared)` receives each, in decreasing `j`.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "doubled lattice coordinates are at most a few thousand, far below i64::MAX, and \
              `first` is past a valid start and below `count` where it is converted"
)]
fn envelope(
    squares: &[i64],
    envelope_column: &mut [usize],
    envelope_start: &mut [usize],
    (first, stride): (usize, usize),
    mut emit: impl FnMut(usize, u32),
) {
    let count = squares.len();
    let parabola = |at: usize, j: usize| {
        let across = at as i64 - j as i64;
        across * across + squares[j]
    };
    let mut top = 0_usize;
    envelope_column[0] = 0;
    envelope_start[0] = 0;
    for j in 1..count {
        loop {
            let start = envelope_start[top];
            let left = envelope_column[top];
            if parabola(start, left) <= parabola(start, j) {
                let (l, r) = (left as i64, j as i64);
                let crossing =
                    (r * r - l * l + squares[j] - squares[left]).div_euclid(2 * (r - l)) + 1;
                if crossing < count as i64 {
                    top += 1;
                    envelope_column[top] = j;
                    envelope_start[top] = crossing as usize;
                }
                break;
            }
            if top == 0 {
                envelope_column[0] = j;
                break;
            }
            top -= 1;
        }
    }
    if first >= count {
        return;
    }
    let mut at = first + stride * ((count - 1 - first) / stride);
    loop {
        while top > 0 && envelope_start[top] > at {
            top -= 1;
        }
        emit(
            at,
            u32::try_from(parabola(at, envelope_column[top])).unwrap_or(u32::MAX),
        );
        if at < first + stride {
            break;
        }
        at -= stride;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Brute-force reference: the minimum squared distance over every source.
    fn brute(columns: usize, rows: usize, sources: &[bool]) -> Vec<Option<u32>> {
        (0..columns * rows)
            .map(|p| {
                let (px, py) = (
                    i64::try_from(p % columns).unwrap_or(0),
                    i64::try_from(p / columns).unwrap_or(0),
                );
                sources
                    .iter()
                    .enumerate()
                    .filter(|(_, &s)| s)
                    .map(|(q, _)| {
                        let (qx, qy) = (
                            i64::try_from(q % columns).unwrap_or(0),
                            i64::try_from(q / columns).unwrap_or(0),
                        );
                        u32::try_from((px - qx).pow(2) + (py - qy).pow(2)).unwrap_or(u32::MAX)
                    })
                    .min()
            })
            .collect()
    }

    fn check(columns: usize, rows: usize, sources: &[bool]) {
        let mut scratch = EdtScratch::new(columns, rows);
        let mut out = vec![0; columns * rows];
        scratch.run(|i| sources[i], &mut out);
        for (i, (got, want)) in out.iter().zip(brute(columns, rows, sources)).enumerate() {
            match want {
                Some(want) => assert_eq!(*got, want, "point {i} of {columns}x{rows}"),
                None => assert!(*got >= scratch.unreached_square(), "point {i}"),
            }
        }
    }

    #[test]
    fn matches_brute_force_on_generated_small_lattices() {
        // A fixed linear congruential sequence: deterministic and dependency free.
        let mut state = 0x2545_f491_u64;
        for case in 0..400 {
            let (columns, rows) = (1 + case % 9, 1 + (case / 9) % 7);
            let sources: Vec<bool> = (0..columns * rows)
                .map(|_| {
                    state = state
                        .wrapping_mul(6_364_136_223_846_793_005)
                        .wrapping_add(1_442_695_040_888_963_407);
                    (state >> 59) < 3
                })
                .collect();
            check(columns, rows, &sources);
        }
    }

    /// Brute-force midpoint reference, squared half steps: `(dx, dy)` is the edge direction, or
    /// `(1, 1)` for the cell's centre.
    /// The sources are every source point and the midpoint of every 4-adjacent source pair, on
    /// the doubled lattice (where they give the segment distances exactly).
    fn brute_midpoint(
        columns: usize,
        sources: &[bool],
        p: usize,
        (dx, dy): (i64, i64),
    ) -> Option<u32> {
        let at = |q: usize| {
            (
                i64::try_from(q % columns).unwrap_or(0),
                i64::try_from(q / columns).unwrap_or(0),
            )
        };
        let (px, py) = at(p);
        let (px, py) = (2 * px + dx, 2 * py + dy);
        let mut doubled = Vec::new();
        for (q, _) in sources.iter().enumerate().filter(|(_, &s)| s) {
            let (qx, qy) = at(q);
            doubled.push((2 * qx, 2 * qy));
            if q % columns + 1 < columns && sources[q + 1] {
                doubled.push((2 * qx + 1, 2 * qy));
            }
            if q + columns < sources.len() && sources[q + columns] {
                doubled.push((2 * qx, 2 * qy + 1));
            }
        }
        doubled
            .iter()
            .map(|&(qx, qy)| u32::try_from((px - qx).pow(2) + (py - qy).pow(2)).unwrap_or(0))
            .min()
    }

    #[test]
    fn midpoints_match_brute_force_on_generated_small_lattices() {
        let mut state = 0x9e37_79b9_u64;
        for case in 0..400 {
            let (columns, rows) = (1 + case % 9, 1 + (case / 9) % 7);
            let sources: Vec<bool> = (0..columns * rows)
                .map(|_| {
                    state = state
                        .wrapping_mul(6_364_136_223_846_793_005)
                        .wrapping_add(1_442_695_040_888_963_407);
                    (state >> 59) < 3
                })
                .collect();
            let mut scratch = EdtScratch::new(columns, rows);
            let mut out = vec![0; columns * rows];
            scratch.run(|i| sources[i], &mut out);
            let empty = || vec![0; columns * rows];
            let (mut east, mut north, mut centre) = (empty(), empty(), empty());
            scratch.run_midpoints(|i| sources[i], &mut east, &mut north, &mut centre);
            for p in 0..columns * rows {
                for (middles, has, step) in [
                    (&east, p % columns + 1 < columns, (1, 0)),
                    (&north, p / columns + 1 < rows, (0, 1)),
                    (
                        &centre,
                        p % columns + 1 < columns && p / columns + 1 < rows,
                        (1, 1),
                    ),
                ] {
                    if !has {
                        continue;
                    }
                    match brute_midpoint(columns, &sources, p, step) {
                        Some(want) => {
                            assert_eq!(middles[p], want, "edge {step:?} of {p}, {columns}x{rows}");
                        }
                        None => assert!(middles[p] >= scratch.unreached_half_square(), "{p}"),
                    }
                }
            }
        }
    }

    #[test]
    fn a_lattice_without_sources_reports_every_point_unreached() {
        check(5, 4, &[false; 20]);
    }

    #[test]
    fn a_single_source_gives_squared_distances() {
        let mut sources = [false; 25];
        sources[12] = true;
        check(5, 5, &sources);
    }
}
