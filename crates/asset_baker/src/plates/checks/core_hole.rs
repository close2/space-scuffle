//! P-9, persistent core hole: refuses a hole that stays open inside the subject's solid core
//! (plan `docs/plans/2026-12-09-grey-backdrop-ml-matting.md`, Amendment 5, the owner's S-P3
//! remedy).
//!
//! # Responsibility
//! [`CoreHoleTracker`] follows, frame by frame, the holes of the matte inside the subject's
//! core and keeps the longest chain of frames a hole persists through ([`CoreHole`]). P-5
//! cannot see such a hole when the pixels behind it look like the backdrop (a wall seen
//! through passing smoke loses its alpha, and its colour is close to the haze), and P-6 looks
//! only at kept pixels; P-9 judges the alpha's shape alone.
//!
//! # Definitions
//! - **Silhouette** of a frame: alpha ≥ `silhouette_alpha`, as for P-5 and P-6.
//! - **Core:** the silhouette of frame 0 eroded by `core_erode_px` (a square of side
//!   `2·r + 1`). Frame 0 is the frame the tool seeds from the keyframe's alpha, so it is the
//!   matte's most trustworthy frame, and on these locked-camera, in-place loops the subject
//!   stays where frame 0 has it, give or take its moving parts. The erosion keeps the core
//!   off the outline and away from thin gaps between limbs, which are open in frame 0 and so
//!   widened, not covered. A per-pixel minimum over a window of frames would drop the moving
//!   parts too, but measured no better than frame 0 alone on the pilot sets (evidence §11)
//!   and needs one more parameter; the seed mask itself is not in the plate set.
//! - **Hole** of frame `t`: an 8-connected component of the pixels that are inside the core,
//!   below the silhouette's alpha in frame `t`, and enclosed: their component of the frame's
//!   non-silhouette pixels touches no edge of the frame. A moving limb leaves core pixels
//!   that open onto the backdrop around the subject, so they are not enclosed; measured
//!   without this condition, the walks and attacks of the pilot showed open core pixels for
//!   up to 75 frames and no limit separated them from the S-P3 hole (evidence §11).
//! - **Chain:** a hole of at least `min_core_hole_px` pixels in frame `t` continues the
//!   longest chain among the qualifying holes of frame `t − 1` it shares a pixel with, or
//!   starts a chain of one frame.
//!
//! # Invariants
//! - Every figure is an integer count, components are numbered in scan order and ties go to
//!   the earlier chain or the lower component number, so the figures are deterministic.
//! - Frames must arrive in order from frame 0 ([`super::super::measure_plates`] decodes the
//!   clip in order); frame 0 defines the core and, the core lying inside its silhouette, has
//!   no hole.

use super::{dilate, label_components, Bounds, PlatesSpec};
use serde::{Deserialize, Serialize};
use std::fmt;

/// The longest chain of frames a qualifying core hole persisted through: its frames and the
/// union of its holes' bounding boxes, in the clip's own frame (x to the right, y down from
/// the top-left pixel).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CoreHole {
    /// The chain's first source frame, from 0.
    pub first_frame: u32,
    /// The chain's last source frame.
    pub last_frame: u32,
    /// How many consecutive frames the chain spans (`last_frame − first_frame + 1`).
    pub frames: u32,
    /// The smallest hole along the chain, in pixels.
    pub min_px: u32,
    /// The largest hole along the chain, in pixels.
    pub max_px: u32,
    /// Leftmost column of any hole of the chain.
    pub x_min: u32,
    /// Topmost row.
    pub y_min: u32,
    /// Rightmost column.
    pub x_max: u32,
    /// Bottom row.
    pub y_max: u32,
}

impl fmt::Display for CoreHole {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "frames {}..={}, {}..{} px, x {}..={}, y {}..={}",
            self.first_frame,
            self.last_frame,
            self.min_px,
            self.max_px,
            self.x_min,
            self.x_max,
            self.y_min,
            self.y_max
        )
    }
}

impl CoreHole {
    /// The chain of one frame: a hole of `px` pixels at `frame` within `bounds`.
    fn start(frame: u32, px: u32, [x_min, y_min, x_max, y_max]: [u32; 4]) -> Self {
        Self {
            first_frame: frame,
            last_frame: frame,
            frames: 1,
            min_px: px,
            max_px: px,
            x_min,
            y_min,
            x_max,
            y_max,
        }
    }

    /// This chain continued by a hole of `px` pixels at `frame` within `bounds`.
    fn extend(self, frame: u32, px: u32, [x_min, y_min, x_max, y_max]: [u32; 4]) -> Self {
        Self {
            first_frame: self.first_frame,
            last_frame: frame,
            frames: self.frames + 1,
            min_px: self.min_px.min(px),
            max_px: self.max_px.max(px),
            x_min: self.x_min.min(x_min),
            y_min: self.y_min.min(y_min),
            x_max: self.x_max.max(x_max),
            y_max: self.y_max.max(y_max),
        }
    }
}

/// Follows the core holes of one clip, frame by frame (see the module docs).
#[derive(Debug, Clone, Default)]
pub struct CoreHoleTracker {
    /// The core, once frame 0 has been seen.
    core: Option<Vec<bool>>,
    /// The previous frame's qualifying holes: per pixel, an index into `chains` plus one, or 0.
    previous: Vec<u32>,
    /// The chains the previous frame's qualifying holes end.
    chains: Vec<CoreHole>,
    /// The longest chain so far; the earliest on equal lengths.
    longest: Option<CoreHole>,
}

impl CoreHoleTracker {
    /// Adds source frame `frame` (frames in order from 0), given its `silhouette` (alpha ≥
    /// `silhouette_alpha`, `width·height` pixels in row order).
    pub fn add_frame(
        &mut self,
        frame: u32,
        silhouette: &[bool],
        size: (u32, u32),
        spec: &PlatesSpec,
    ) {
        let core = self
            .core
            .get_or_insert_with(|| erode(silhouette, size, spec.core_erode_px));
        let holes = core_holes(silhouette, core, size);
        let (labels, count) = label_components(&holes, size.0);
        let (areas, bounds) = measure(&labels, count, size.0);
        // The chain each qualifying hole continues: the longest previous chain it touches.
        let mut continues: Vec<Option<u32>> = vec![None; count + 1];
        for (index, label) in labels.iter().enumerate() {
            let previous = self.previous.get(index).copied().unwrap_or(0);
            if *label == 0 || previous == 0 {
                continue;
            }
            let candidate = previous - 1;
            let slot = &mut continues[*label as usize];
            let longer = |held: u32| {
                let (a, b) = (
                    &self.chains[candidate as usize],
                    &self.chains[held as usize],
                );
                a.frames > b.frames || (a.frames == b.frames && candidate < held)
            };
            if slot.is_none_or(longer) {
                *slot = Some(candidate);
            }
        }
        let mut chains = Vec::new();
        let mut chain_of = vec![0_u32; count + 1];
        for label in 1..=count {
            let px = areas[label];
            let Some(box_) = bounds[label].0 else {
                continue;
            };
            if px < spec.min_core_hole_px {
                continue;
            }
            let chain = match continues[label] {
                Some(previous) => self.chains[previous as usize].extend(frame, px, box_),
                None => CoreHole::start(frame, px, box_),
            };
            if self.longest.is_none_or(|l| chain.frames > l.frames) {
                self.longest = Some(chain);
            }
            chains.push(chain);
            chain_of[label] = u32::try_from(chains.len()).unwrap_or(u32::MAX);
        }
        self.previous = labels.iter().map(|l| chain_of[*l as usize]).collect();
        self.chains = chains;
    }

    /// The longest chain of qualifying core holes; `None` when no frame had one.
    #[must_use]
    pub fn longest(&self) -> Option<CoreHole> {
        self.longest
    }
}

/// `mask` eroded by a square of radius `radius`: a pixel stays when every pixel of its
/// square within the frame is in the mask (the frame's edge erodes nothing).
#[must_use]
pub fn erode(mask: &[bool], size: (u32, u32), radius: u32) -> Vec<bool> {
    let outside: Vec<bool> = mask.iter().map(|m| !m).collect();
    dilate(&outside, size, radius)
        .into_iter()
        .map(|o| !o)
        .collect()
}

/// The core pixels of one frame that are below the silhouette and enclosed: their component
/// of the frame's non-silhouette pixels touches no edge of the frame.
fn core_holes(silhouette: &[bool], core: &[bool], (width, height): (u32, u32)) -> Vec<bool> {
    let outside: Vec<bool> = silhouette.iter().map(|s| !s).collect();
    let (labels, count) = label_components(&outside, width);
    let (w, h) = (width as usize, height as usize);
    let mut open = vec![false; count + 1];
    let edge = (0..w)
        .flat_map(|x| [x, (h - 1) * w + x])
        .chain((0..h).flat_map(|y| [y * w, y * w + w - 1]));
    for index in edge {
        open[labels[index] as usize] = true;
    }
    labels
        .iter()
        .zip(core)
        .map(|(label, in_core)| *in_core && *label != 0 && !open[*label as usize])
        .collect()
}

/// Each component's pixel count and bounding box, indexed by its number (index 0 unused).
fn measure(labels: &[u32], count: usize, width: u32) -> (Vec<u32>, Vec<Bounds>) {
    let w = width as usize;
    let mut areas = vec![0_u32; count + 1];
    let mut bounds = vec![Bounds::default(); count + 1];
    for (index, label) in labels.iter().enumerate().filter(|(_, l)| **l != 0) {
        let label = *label as usize;
        areas[label] += 1;
        bounds[label].include(
            u32::try_from(index % w).unwrap_or(u32::MAX),
            u32::try_from(index / w).unwrap_or(u32::MAX),
        );
    }
    (areas, bounds)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    /// A small frame keeps the tests fast; the subject sits well inside it.
    const SIZE: (u32, u32) = (200, 160);

    /// The subject: a solid block, inclusive bounds `[x0, y0, x1, y1]`.
    const SUBJECT: [u32; 4] = [40, 30, 159, 129];

    /// The limits under test: the shipped erosion and limits (`media_style.ron`).
    fn spec() -> PlatesSpec {
        let mut spec = PlatesSpec::for_tests();
        spec.core_erode_px = 8;
        spec.min_core_hole_px = 200;
        spec.min_core_hole_frames = 24;
        spec
    }

    /// The subject's silhouette with the rectangles of `cuts` (inclusive) left out.
    fn frame(cuts: &[[u32; 4]]) -> Vec<bool> {
        let mut mask = vec![false; (SIZE.0 * SIZE.1) as usize];
        let [x0, y0, x1, y1] = SUBJECT;
        for y in y0..=y1 {
            for x in x0..=x1 {
                let cut = cuts
                    .iter()
                    .any(|[a, b, c, d]| (*a..=*c).contains(&x) && (*b..=*d).contains(&y));
                mask[(y * SIZE.0 + x) as usize] = !cut;
            }
        }
        mask
    }

    /// The tracker after `frames`.
    fn track(frames: &[Vec<bool>]) -> CoreHoleTracker {
        let spec = spec();
        let mut tracker = CoreHoleTracker::default();
        for (index, silhouette) in frames.iter().enumerate() {
            tracker.add_frame(u32::try_from(index).unwrap(), silhouette, SIZE, &spec);
        }
        tracker
    }

    /// A 30×30 hole in the subject's middle.
    const HOLE: [u32; 4] = [85, 65, 114, 94];

    #[test]
    fn u_h1_a_persistent_30x30_hole_is_followed_through_every_frame() {
        let mut frames = vec![frame(&[])];
        frames.extend((1..40).map(|_| frame(&[HOLE])));
        let longest = track(&frames).longest().unwrap();
        assert_eq!(
            longest,
            CoreHole {
                first_frame: 1,
                last_frame: 39,
                frames: 39,
                min_px: 900,
                max_px: 900,
                x_min: 85,
                y_min: 65,
                x_max: 114,
                y_max: 94,
            }
        );
        assert!(longest.frames >= spec().min_core_hole_frames);
    }

    #[test]
    fn u_h2_a_drifting_hole_keeps_its_chain_and_a_gap_frame_breaks_it() {
        // The hole moves one pixel per frame: consecutive holes overlap, so one chain.
        let mut frames = vec![frame(&[])];
        frames.extend((0..30).map(|i| frame(&[[70 + i, 65, 99 + i, 94]])));
        let drifting = track(&frames).longest().unwrap();
        assert_eq!(
            (drifting.frames, drifting.x_min, drifting.x_max),
            (30, 70, 128)
        );
        // A frame without the hole splits the run into two chains of 15 and 14.
        let mut frames = vec![frame(&[])];
        frames.extend((1..31).map(|i| if i == 16 { frame(&[]) } else { frame(&[HOLE]) }));
        let split = track(&frames).longest().unwrap();
        assert_eq!(
            (split.first_frame, split.last_frame, split.frames),
            (1, 15, 15)
        );
    }

    #[test]
    fn u_h3_a_flickering_hole_is_never_more_than_one_frame_long() {
        let frames: Vec<Vec<bool>> = (0..48)
            .map(|i| {
                if i % 2 == 1 {
                    frame(&[HOLE])
                } else {
                    frame(&[])
                }
            })
            .collect();
        assert_eq!(track(&frames).longest().unwrap().frames, 1);
    }

    #[test]
    fn u_h4_a_thin_gap_between_limbs_lies_outside_the_core() {
        // A 4-pixel gap reaching from the subject's middle up to its edge, as between an arm
        // and the body: open in frame 0, so the erosion keeps the core away from it, and its
        // closed part in later frames is no hole.
        let gap = [98, 30, 101, 100];
        let mut frames = vec![frame(&[gap])];
        // Later the arm closes the gap's top: an enclosed slot, still outside the core.
        frames.extend((1..40).map(|_| frame(&[[98, 40, 101, 100]])));
        assert_eq!(track(&frames).longest(), None);
    }

    #[test]
    fn u_h5_a_limb_that_moves_away_leaves_no_hole() {
        // The block's right part (a limb) is gone from frame 1 on: the core pixels it leaves
        // open onto the backdrop, so they are not enclosed.
        let mut frames = vec![frame(&[])];
        frames.extend((1..40).map(|_| frame(&[[120, 30, 159, 129]])));
        assert_eq!(track(&frames).longest(), None);
    }

    #[test]
    fn u_h6_holes_below_the_area_limit_start_no_chain() {
        // 14×14 = 196 pixels, below 200.
        let mut frames = vec![frame(&[])];
        frames.extend((1..40).map(|_| frame(&[[85, 65, 98, 78]])));
        assert_eq!(track(&frames).longest(), None);
    }

    #[test]
    fn u_h7_a_hole_continues_the_longer_of_two_chains_it_touches() {
        // Two holes, one present from frame 1 and one from frame 10, merge at frame 20: the
        // merged hole continues the older chain.
        let (a, b) = ([60, 60, 79, 79], [110, 60, 129, 79]);
        let merged = [60, 60, 129, 79];
        let mut frames = vec![frame(&[])];
        frames.extend((1..20).map(|i| if i < 10 { frame(&[a]) } else { frame(&[a, b]) }));
        frames.extend((20..30).map(|_| frame(&[merged])));
        let longest = track(&frames).longest().unwrap();
        assert_eq!(
            (
                longest.first_frame,
                longest.last_frame,
                longest.min_px,
                longest.max_px
            ),
            (1, 29, 400, 1400)
        );
    }

    #[test]
    fn erosion_keeps_the_frame_edge_and_peels_the_outline() {
        let mut mask = vec![false; 25];
        for (index, m) in mask.iter_mut().enumerate() {
            *m = index % 5 != 4;
        }
        let eroded = erode(&mask, (5, 5), 1);
        // Columns 0 to 2 stay (the frame edge erodes nothing), column 3 touches column 4.
        let kept: Vec<usize> = (0..5).filter(|x| eroded[*x]).collect();
        assert_eq!(kept, vec![0, 1, 2]);
    }
}
