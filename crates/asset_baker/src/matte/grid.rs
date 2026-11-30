//! Breadth-first searches on a frame's pixel grid, shared by the matte's topology (D-6), its
//! R-4 clearance and the despill and padding bands (D-7).
//!
//! # Responsibility
//! - [`reach`] gives every pixel its Chebyshev distance (8-neighbour steps) to the nearest
//!   source pixel, up to a limit, and which source that is.
//! - [`components`] labels the 8-connected components of a pixel set.
//!
//! # How it fits
//! `alpha` and `refine` call these on one frame at a time with buffers kept in
//! [`super::alpha::FrameScratch`].
//!
//! # Invariants
//! - **Deterministic ties.** Sources are seeded in scan order and neighbours visited in one
//!   fixed order, so when two sources are equally near, the same one wins on every host.

use std::collections::VecDeque;

/// Marks a pixel no source reaches within the limit.
pub const UNREACHED: u32 = u32::MAX;

/// The 8 neighbours of a pixel, in the fixed order every search visits them.
const NEIGHBOURS: [(isize, isize); 8] = [
    (-1, -1),
    (0, -1),
    (1, -1),
    (-1, 0),
    (1, 0),
    (-1, 1),
    (0, 1),
    (1, 1),
];

/// The in-frame 8-neighbours of pixel `index` in a frame `width` pixels wide and `height` high.
pub fn neighbours(index: usize, (width, height): (usize, usize)) -> impl Iterator<Item = usize> {
    let x = index % width.max(1);
    let y = index / width.max(1);
    NEIGHBOURS.iter().filter_map(move |(dx, dy)| {
        let nx = x.checked_add_signed(*dx).filter(|nx| *nx < width)?;
        let ny = y.checked_add_signed(*dy).filter(|ny| *ny < height)?;
        Some(ny * width + nx)
    })
}

/// Fills `distance[i]` with the Chebyshev distance from pixel `i` to the nearest pixel for which
/// `is_source` holds, and `source[i]` with that pixel's index, for every pixel within `limit`
/// steps; farther pixels get [`UNREACHED`] in both.
pub fn reach(
    size: (usize, usize),
    is_source: impl Fn(usize) -> bool,
    limit: u32,
    (distance, source): (&mut Vec<u32>, &mut Vec<u32>),
    queue: &mut VecDeque<usize>,
) {
    let count = size.0 * size.1;
    distance.clear();
    distance.resize(count, UNREACHED);
    source.clear();
    source.resize(count, UNREACHED);
    queue.clear();
    for index in (0..count).filter(|index| is_source(*index)) {
        distance[index] = 0;
        source[index] = u32::try_from(index).unwrap_or(UNREACHED);
        queue.push_back(index);
    }
    while let Some(index) = queue.pop_front() {
        let next = distance[index] + 1;
        if next > limit {
            continue;
        }
        for neighbour in neighbours(index, size) {
            if distance[neighbour] == UNREACHED {
                distance[neighbour] = next;
                source[neighbour] = source[index];
                queue.push_back(neighbour);
            }
        }
    }
}

/// Labels the 8-connected components of the pixels for which `member` holds: `label[i]` is the
/// component's number (from 0, in scan order of each component's first pixel) or [`UNREACHED`]
/// for a pixel outside the set. Calls `visit(component, pixels)` once per component with its
/// pixels in search order.
pub fn components(
    size: (usize, usize),
    member: impl Fn(usize) -> bool,
    label: &mut Vec<u32>,
    stack: &mut Vec<usize>,
    pixels: &mut Vec<usize>,
    mut visit: impl FnMut(u32, &[usize]),
) {
    let count = size.0 * size.1;
    label.clear();
    label.resize(count, UNREACHED);
    let mut next = 0_u32;
    for start in 0..count {
        if label[start] != UNREACHED || !member(start) {
            continue;
        }
        pixels.clear();
        stack.clear();
        stack.push(start);
        label[start] = next;
        while let Some(index) = stack.pop() {
            pixels.push(index);
            for neighbour in neighbours(index, size) {
                if label[neighbour] == UNREACHED && member(neighbour) {
                    label[neighbour] = next;
                    stack.push(neighbour);
                }
            }
        }
        visit(next, pixels);
        next += 1;
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn reach_is_the_chebyshev_distance_up_to_the_limit() {
        let size = (7, 5);
        let (mut distance, mut source) = (Vec::new(), Vec::new());
        reach(
            size,
            |i| i == 2 * 7 + 3,
            2,
            (&mut distance, &mut source),
            &mut VecDeque::new(),
        );
        assert_eq!(distance[2 * 7 + 3], 0);
        assert_eq!(distance[2 * 7 + 5], 2);
        assert_eq!(distance[4 * 7 + 5], 2);
        assert_eq!(distance[2 * 7 + 6], UNREACHED);
        assert_eq!(source[1], 2 * 7 + 3);
    }

    #[test]
    fn components_are_eight_connected_and_numbered_in_scan_order() {
        // Two diagonal pixels form one component; a separate pixel another.
        let size = (4, 3);
        let set = [0_usize, 5, 3];
        let mut label = Vec::new();
        let mut sizes = Vec::new();
        components(
            size,
            |i| set.contains(&i),
            &mut label,
            &mut Vec::new(),
            &mut Vec::new(),
            |_, pixels| sizes.push(pixels.len()),
        );
        assert_eq!(sizes, vec![2, 1]);
        assert_eq!(label[0], label[5]);
        assert_ne!(label[0], label[3]);
        assert_eq!(label[1], UNREACHED);
    }
}
