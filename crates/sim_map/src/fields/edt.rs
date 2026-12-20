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
    /// Column index of each parabola in the row's lower envelope.
    envelope_column: Vec<usize>,
    /// First row position at which each parabola is the minimum.
    envelope_start: Vec<usize>,
}

impl EdtScratch {
    /// Buffers for a lattice of `columns × rows` points (both at least 1).
    pub(crate) fn new(columns: usize, rows: usize) -> Self {
        Self {
            columns,
            rows,
            column_distance: vec![0; columns * rows],
            envelope_column: vec![0; columns],
            envelope_start: vec![0; columns],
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
        for x in 0..columns {
            let mut distance = cap;
            for y in 0..rows {
                distance = if is_source(y * columns + x) {
                    0
                } else {
                    distance.saturating_add(1).min(cap)
                };
                self.column_distance[y * columns + x] = distance;
            }
            for y in (0..rows.saturating_sub(1)).rev() {
                let above = self.column_distance[(y + 1) * columns + x]
                    .saturating_add(1)
                    .min(cap);
                let here = &mut self.column_distance[y * columns + x];
                *here = (*here).min(above);
            }
        }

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
