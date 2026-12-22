//! Splits the melee units that share an engagement field into fronts that each fit one field.
//!
//! # Responsibility
//! A field's window is capped ([`super::engagement::MAX_WINDOW_SIDE`]), so on a map wider than
//! the window the units of one player and type may fight in places no single window covers.
//! [`split`] cuts such a set at its widest gaps until every part fits; `super::intent` keeps one
//! field per part. A set that fits stays whole, as every set does on a map the window covers.
//!
//! # How it fits
//! **Pure**: positions in, lists out; no `SimWorld`.
//!
//! # Invariants
//! - Every seeker is in exactly one front; each front is in ascending id and not empty.
//! - The fronts' order and content depend on the positions and ids only.

use sim_types::{SimScalar, SimVec2};

use super::engagement::Seeker;

/// The largest extent of one front along x and y, world units; `None` where the field's window
/// covers the whole map.
pub type FrontSpan = (Option<SimScalar>, Option<SimScalar>);

/// The fronts of `seekers` (module documentation).
#[must_use]
pub fn split(seekers: Vec<Seeker>, span: FrontSpan) -> Vec<Vec<Seeker>> {
    let mut fronts = Vec::new();
    let mut open = vec![seekers];
    while let Some(mut part) = open.pop() {
        let Some(axis) = widest_excess(&part, span) else {
            if !part.is_empty() {
                part.sort_unstable_by_key(|s| s.id);
                fronts.push(part);
            }
            continue;
        };
        part.sort_unstable_by_key(|s| (axis(s.position), s.id));
        let upper = part.split_off(widest_gap(&part, axis));
        // The lower part is taken next, so the fronts come out in ascending position.
        open.push(upper);
        open.push(part);
    }
    fronts
}

type Axis = fn(SimVec2) -> SimScalar;

/// The axis along which `part` exceeds `span` most, if it exceeds it at all.
fn widest_excess(part: &[Seeker], span: FrontSpan) -> Option<Axis> {
    let excess = |axis: Axis, limit: Option<SimScalar>| {
        let along = || part.iter().map(|s| axis(s.position));
        let extent = along().max()? - along().min()?;
        let over = extent - limit?;
        (over > SimScalar::ZERO).then_some(over)
    };
    let x: Axis = |p| p.x;
    let y: Axis = |p| p.y;
    match (excess(x, span.0), excess(y, span.1)) {
        (Some(a), Some(b)) => Some(if b > a { y } else { x }),
        (Some(_), None) => Some(x),
        (None, Some(_)) => Some(y),
        (None, None) => None,
    }
}

/// The index at which `part`, sorted along `axis`, is cut: behind its widest gap, and of equal
/// gaps the one nearest the middle.
fn widest_gap(part: &[Seeker], axis: Axis) -> usize {
    let middle = part.len() / 2;
    part.windows(2)
        .zip(1_usize..)
        .filter_map(|(pair, index)| match pair {
            [a, b] => {
                let gap = axis(b.position) - axis(a.position);
                Some((gap, std::cmp::Reverse(index.abs_diff(middle)), index))
            }
            _ => None,
        })
        .max()
        .map_or(middle, |(_, _, index)| index)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_types::EntityId;

    fn seekers(at: &[(i32, i32)]) -> Vec<Seeker> {
        (1..)
            .zip(at)
            .map(|(id, &(x, y))| Seeker {
                id: EntityId(id),
                position: SimVec2::from_i32(x, y),
            })
            .collect()
    }

    fn ids(fronts: &[Vec<Seeker>]) -> Vec<Vec<u32>> {
        let of = |front: &Vec<Seeker>| front.iter().map(|s| s.id.0).collect();
        fronts.iter().map(of).collect()
    }

    const WIDE: FrontSpan = (Some(SimScalar::from_i32(20)), None);

    #[test]
    fn a_set_that_fits_stays_whole() {
        let all = seekers(&[(30, 60), (10, 0), (12, 5)]);
        assert_eq!(ids(&split(all, WIDE)), [[1, 2, 3]]);
        assert_eq!(split(Vec::new(), WIDE).len(), 0);
    }

    #[test]
    fn two_far_groups_are_cut_at_the_gap_between_them() {
        let all = seekers(&[(90, 4), (10, 0), (92, 5), (12, 5), (11, 9)]);
        assert_eq!(ids(&split(all, WIDE)), [vec![2, 4, 5], vec![1, 3]]);
    }

    #[test]
    fn an_even_line_is_halved_until_it_fits() {
        let line: Vec<(i32, i32)> = (0..64).map(|x| (x, 0)).collect();
        let fronts = split(seekers(&line), WIDE);
        let sizes: Vec<usize> = fronts.iter().map(Vec::len).collect();
        assert_eq!(sizes, [16, 16, 16, 16]);
    }
}
