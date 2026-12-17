//! The facts about a map that decide where a decoration may stand (plan
//! `docs/plans/2026-12-16-map-look.md` D-9): per cell its terrain kind, whether ground units walk
//! on it, whether it blocks sight and whether it is a ramp, and the keep-out areas around
//! resources, start locations and watchtowers.
//!
//! # Responsibility
//! [`DecorSite`] is built once from a map document ([`DecorSite::from_document`]) and answers
//! the questions [`super::decor`]'s validation and [`super::scatter`] ask: the cell of an anchor,
//! its kind and flags, and the first keep-out an anchor lies inside ([`DecorSite::keep_out_at`]).
//!
//! # How it fits
//! It reads the authored [`MapDocument`], not the simulation's `GameMap`, because start locations
//! live only in the document; the two agree on every cell's kind and flags. The simulation never
//! sees this module (D-9).
//!
//! # Invariants
//! - Every distance is measured in integer 1/64 units (the sidecar's grid), so a keep-out test
//!   gives the same answer on every host.
//! - A keep-out is open: an anchor exactly at the clearance distance is outside it.

use super::decor::POSITION_STEPS_PER_UNIT;
use sim_map::map_format::MapDocument;
use sim_map::{CellFlags, TerrainKind};

/// Clearance around a resource node's cell, in 1/64 unit (D-9: 2.5 units).
pub const RESOURCE_CLEARANCE_64THS: i64 = 160;

/// Clearance around a start location's footprint, in 1/64 unit (D-9: 5 units).
pub const START_CLEARANCE_64THS: i64 = 320;

/// Clearance around a watchtower's cell, in 1/64 unit (D-9: 2 units).
pub const WATCHTOWER_CLEARANCE_64THS: i64 = 128;

/// Clearance around a ramp cell, in 1/64 unit (D-9: 1 unit).
pub const RAMP_CLEARANCE_64THS: i64 = 64;

/// What a keep-out area surrounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeepOutKind {
    /// A resource node's anchor cell.
    Resource,
    /// A player's start location footprint.
    StartLocation,
    /// A watchtower's cell.
    Watchtower,
    /// A ramp cell.
    Ramp,
}

/// One map cell as decoration sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SiteCell {
    /// The cell's terrain kind.
    pub kind: TerrainKind,
    /// Ground units may walk on it.
    pub ground_pathable: bool,
    /// It blocks line of sight.
    pub los_blocker: bool,
    /// It is a ramp cell.
    pub ramp: bool,
}

/// A rectangle of cells with the clearance kept around it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeepOut {
    /// What it surrounds.
    pub kind: KeepOutKind,
    /// The rectangle `(x0, z0, x1, z1)` in 1/64 unit, `x0 <= x1`, `z0 <= z1`.
    pub rect_64ths: [i64; 4],
    /// The clearance around the rectangle in 1/64 unit.
    pub clearance_64ths: i64,
}

impl KeepOut {
    /// A keep-out of `kind` around the cells `(x, y)` to `(x + w, y + h)`.
    #[must_use]
    pub fn around_cells(kind: KeepOutKind, (x, y): (u32, u32), (w, h): (u32, u32)) -> Self {
        let step = i64::from(POSITION_STEPS_PER_UNIT);
        let clearance_64ths = match kind {
            KeepOutKind::Resource => RESOURCE_CLEARANCE_64THS,
            KeepOutKind::StartLocation => START_CLEARANCE_64THS,
            KeepOutKind::Watchtower => WATCHTOWER_CLEARANCE_64THS,
            KeepOutKind::Ramp => RAMP_CLEARANCE_64THS,
        };
        Self {
            kind,
            rect_64ths: [
                i64::from(x) * step,
                i64::from(y) * step,
                i64::from(x + w) * step,
                i64::from(y + h) * step,
            ],
            clearance_64ths,
        }
    }

    /// True when the point `(x, z)` (1/64 unit) lies closer to the rectangle than the
    /// clearance.
    #[must_use]
    pub fn contains(&self, x: i64, z: i64) -> bool {
        let [x0, z0, x1, z1] = self.rect_64ths;
        let dx = (x0 - x).max(x - x1).max(0);
        let dz = (z0 - z).max(z - z1).max(0);
        dx * dx + dz * dz < self.clearance_64ths * self.clearance_64ths
    }
}

/// The facts about one map that decoration rules read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecorSite {
    width: u32,
    height: u32,
    cells: Vec<SiteCell>,
    keep_outs: Vec<KeepOut>,
}

impl DecorSite {
    /// A site of `width` × `height` cells (row-major `cells`) with no keep-out besides its ramp
    /// cells', or `None` when `cells` does not hold `width * height` entries.
    #[must_use]
    pub fn from_cells(width: u32, height: u32, cells: Vec<SiteCell>) -> Option<Self> {
        if cells.len() != (width as usize) * (height as usize) {
            return None;
        }
        Some(Self {
            width,
            height,
            cells,
            keep_outs: Vec::new(),
        })
    }

    /// The site of the authored map `doc`: its cells, and keep-outs around every resource
    /// node's anchor cell, start location footprint and watchtower cell.
    #[must_use]
    pub fn from_document(doc: &MapDocument) -> Self {
        let cells = doc
            .cells
            .iter()
            .map(|cell| SiteCell {
                kind: cell.terrain,
                ground_pathable: cell.flags.contains(CellFlags::GROUND_PATHABLE),
                los_blocker: cell.flags.contains(CellFlags::LOS_BLOCKER),
                ramp: cell.ramp.is_some(),
            })
            .collect();
        let mut keep_outs = Vec::new();
        for resource in &doc.resources {
            keep_outs.push(KeepOut::around_cells(
                KeepOutKind::Resource,
                resource.cell,
                (1, 1),
            ));
        }
        for start in &doc.start_locations {
            let size = (u32::from(start.footprint.0), u32::from(start.footprint.1));
            keep_outs.push(KeepOut::around_cells(
                KeepOutKind::StartLocation,
                start.cell,
                size,
            ));
        }
        for tower in &doc.watchtowers {
            keep_outs.push(KeepOut::around_cells(
                KeepOutKind::Watchtower,
                tower.cell,
                (1, 1),
            ));
        }
        Self {
            width: doc.width,
            height: doc.height,
            cells,
            keep_outs,
        }
    }

    /// Adds a keep-out (fixtures and tools that build a site by hand).
    pub fn add_keep_out(&mut self, keep_out: KeepOut) {
        self.keep_outs.push(keep_out);
    }

    /// Width in cells.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Height in cells.
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// The cell at column `x`, row `y`, if inside the map.
    #[must_use]
    pub fn cell(&self, x: u32, y: u32) -> Option<&SiteCell> {
        if x >= self.width || y >= self.height {
            return None;
        }
        self.cells
            .get((y as usize) * (self.width as usize) + x as usize)
    }

    /// The cell holding the point `(x, z)` in 1/64 unit, if inside the map.
    #[must_use]
    pub fn cell_of(&self, x_64ths: i32, z_64ths: i32) -> Option<(u32, u32)> {
        let x = u32::try_from(x_64ths.div_euclid(POSITION_STEPS_PER_UNIT)).ok()?;
        let y = u32::try_from(z_64ths.div_euclid(POSITION_STEPS_PER_UNIT)).ok()?;
        (x < self.width && y < self.height).then_some((x, y))
    }

    /// The first keep-out the point `(x, z)` (1/64 unit) lies inside: the listed resources,
    /// start locations and watchtowers in that order, then a ramp cell among the eight
    /// neighbours of the point's cell and the cell itself.
    #[must_use]
    pub fn keep_out_at(&self, x_64ths: i32, z_64ths: i32) -> Option<KeepOut> {
        let (x, z) = (i64::from(x_64ths), i64::from(z_64ths));
        if let Some(hit) = self.keep_outs.iter().find(|k| k.contains(x, z)) {
            return Some(*hit);
        }
        // A ramp cell two or more cells away is at least 65/64 units from any point of this
        // cell, outside the ramp clearance of one unit, so the 3x3 block is enough.
        let (cx, cy) = self.cell_of(x_64ths, z_64ths)?;
        for y in cy.saturating_sub(1)..=(cy + 1).min(self.height - 1) {
            for xx in cx.saturating_sub(1)..=(cx + 1).min(self.width - 1) {
                if !self.cell(xx, y).is_some_and(|c| c.ramp) {
                    continue;
                }
                let ramp = KeepOut::around_cells(KeepOutKind::Ramp, (xx, y), (1, 1));
                if ramp.contains(x, z) {
                    return Some(ramp);
                }
            }
        }
        None
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "a failed invariant should fail the test")]
mod tests {
    use super::*;

    fn open() -> SiteCell {
        SiteCell {
            kind: TerrainKind::Dirt,
            ground_pathable: true,
            los_blocker: false,
            ramp: false,
        }
    }

    fn site_with_ramp_at(x: u32, y: u32) -> DecorSite {
        let mut cells = vec![open(); 64];
        cells[(y * 8 + x) as usize].ramp = true;
        DecorSite::from_cells(8, 8, cells).expect("invariant: 64 cells for 8x8")
    }

    #[test]
    fn a_keep_out_is_open_at_its_clearance() {
        let k = KeepOut::around_cells(KeepOutKind::Watchtower, (4, 4), (1, 1));
        // The cell spans 256..320; the clearance is 128.
        assert!(k.contains(300, 300));
        assert!(k.contains(256 - 127, 300));
        assert!(!k.contains(256 - 128, 300));
        // Diagonal: 90² + 90² = 16200 < 16384 inside, 91² + 91² = 16562 outside.
        assert!(k.contains(256 - 90, 256 - 90));
        assert!(!k.contains(256 - 91, 256 - 91));
    }

    #[test]
    fn the_ramp_search_finds_neighbours_and_no_farther_cell() {
        let site = site_with_ramp_at(3, 3);
        // Inside the ramp cell and one unit around it.
        assert_eq!(
            site.keep_out_at(3 * 64 + 10, 3 * 64 + 10).map(|k| k.kind),
            Some(KeepOutKind::Ramp)
        );
        assert!(site.keep_out_at(4 * 64 + 63, 3 * 64 + 10).is_some());
        assert!(site.keep_out_at(5 * 64, 3 * 64 + 10).is_none());
        // Brute force: the 3x3 search agrees with testing every ramp cell.
        let ramp = KeepOut::around_cells(KeepOutKind::Ramp, (3, 3), (1, 1));
        for z in 0..512 {
            for x in 0..512 {
                assert_eq!(
                    site.keep_out_at(x, z).is_some(),
                    ramp.contains(i64::from(x), i64::from(z)),
                    "({x}, {z})"
                );
            }
        }
    }

    #[test]
    fn listed_keep_outs_come_before_ramps_and_outside_points_have_no_cell() {
        let mut site = site_with_ramp_at(1, 1);
        site.add_keep_out(KeepOut::around_cells(
            KeepOutKind::Resource,
            (1, 1),
            (1, 1),
        ));
        assert_eq!(
            site.keep_out_at(90, 90).map(|k| k.kind),
            Some(KeepOutKind::Resource)
        );
        assert_eq!(site.cell_of(-1, 0), None);
        assert_eq!(site.cell_of(8 * 64, 0), None);
        assert_eq!(site.cell_of(8 * 64 - 1, 0), Some((7, 0)));
        assert!(DecorSite::from_cells(8, 8, vec![open(); 63]).is_none());
    }
}
