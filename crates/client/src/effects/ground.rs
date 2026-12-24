//! The terrain under the effects: how high it lies, and the bed a card on the ground lies on.
//!
//! # Responsibility
//! An effect is built round one anchor, at one height. On flat ground every card that lies on the
//! ground lies at that height; on a ramp, or across a cliff edge, the terrain rises through such a
//! card on one side and falls away under it on the other. [`EffectGround::lay`] finds the terrain's
//! range of heights under a card: where it is level the card stays the flat quad it is (moved to
//! that level), elsewhere it is flagged [`FLAG_DRAPED`] and carries its [`Bed`], and the shader
//! (`sprite.wgsl`) projects it onto the terrain. [`EffectGround::stand`] sets a standing card's
//! foot on the terrain at the card's own place.
//!
//! # How it fits
//! The runtime ([`super::runtime`]) asks once per lying or standing card while it builds the
//! frame. A scene without terrain (the unit lab) has no [`EffectGround`]; its cards stay flat.
//!
//! # Invariants
//! - On level ground at the effect's own height a card is unchanged, bit for bit.
//! - Reads the drawn map only and allocates nothing.
//! - A card's height over the ground is kept: a ring 0.04 above the anchor's ground lies 0.04
//!   above the slope.

use super::instances::{SpriteInstance, FLAG_DRAPED};
use super::pool::EffectInstance;
use bevy::prelude::{Vec2, Vec3};
use sim_map::GameMap;
use sim_types::SimScalar;

/// Farthest above (or below) the ground of its effect that a card still belongs to the ground,
/// world units. A hit lands half a unit up; a flyer hovers well above this, and a card round it
/// stays level in the air.
pub const GROUND_REACH: f32 = 1.0;

/// The terrain a card on the ground lies on, all heights in world units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bed {
    /// Height of the card above the terrain.
    pub lift: f32,
    /// Lowest terrain under the card.
    pub low: f32,
    /// Highest terrain under the card.
    pub high: f32,
}

/// The drawn map as the ground effects lie on.
#[derive(Debug, Clone, Copy)]
pub struct EffectGround<'a> {
    /// The map the terrain is meshed from.
    map: &'a GameMap,
}

impl<'a> EffectGround<'a> {
    /// The ground of `map`.
    #[must_use]
    pub const fn new(map: &'a GameMap) -> Self {
        Self { map }
    }

    /// Terrain height at world `(x, z)`; beyond the map, of the nearest cell in it.
    #[must_use]
    pub fn height(&self, at: Vec2) -> f32 {
        let inside = |value: f32, cells: u32| {
            #[expect(clippy::cast_precision_loss, reason = "a map side is a small integer")]
            let last = cells as f32 - 1e-3;
            value.clamp(0.0, last.max(0.0))
        };
        crate::doodads::ground_height(
            self.map,
            inside(at.x, self.map.width()),
            inside(at.y, self.map.height()),
        )
    }

    /// Height of the ground the effect `instance` was built on, below or above its point
    /// `position`: the terrain under its anchor, or for a line, which runs from the ground at its
    /// one end to the ground at the other, the height between the two beside `position`.
    #[must_use]
    pub fn built_on(&self, instance: &EffectInstance, position: Vec3) -> f32 {
        let anchor = self.height(xz(instance.anchor));
        let Some(line) = instance.line else {
            return anchor;
        };
        let from = xz(line.from);
        let along = xz(line.to) - from;
        let (start, end) = (self.height(from), self.height(xz(line.to)));
        let share = (xz(position) - from).dot(along) / along.length_squared().max(1e-6);
        start + (end - start) * share.clamp(0.0, 1.0)
    }

    /// Lowest and highest terrain in the rectangle of half sides `half` round `center`, world
    /// `(x, z)`.
    // PERFORMANCE RATIONALE:
    // Why: Every lying card asks each frame, and nearly all of them lie on level ground.
    // What: Reads one level per level cell; only a ramp cell walks its run for its slope. A small
    // card covers one to four cells.
    // Trade-off: A large area's card reads some hundred cells; no table is kept beside the map, so
    // nothing has to follow the editor's changes.
    #[must_use]
    pub fn range(&self, center: Vec2, half: Vec2) -> (f32, f32) {
        let (min, max) = (center - half, center + half);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "floored, clamped non-negative map coordinates are small integers"
        )]
        let cell = |value: f32, cells: u32| (value.floor().max(0.0) as u32).min(cells - 1);
        let columns = cell(min.x, self.map.width())..=cell(max.x, self.map.width());
        let rows = cell(min.y, self.map.height())..=cell(max.y, self.map.height());
        let (mut low, mut high) = (f32::INFINITY, f32::NEG_INFINITY);
        for y in rows {
            for x in columns.clone() {
                let Ok(cell) = self.map.cell(x, y) else {
                    continue;
                };
                let Some(ramp) = cell.ramp.and_then(|_| self.map.ramp_profile(x, y)) else {
                    let height = cell.cliff_level.height_f32();
                    low = low.min(height);
                    high = high.max(height);
                    continue;
                };
                // A ramp is a plane over its cell, so its extremes over the covered part lie at
                // that part's corners.
                #[expect(clippy::cast_precision_loss, reason = "a map side is a small integer")]
                let (left, top) = (x as f32, y as f32);
                let part = |value: f32, start: f32| {
                    SimScalar::from_f32_lossy((value - start).clamp(0.0, 1.0))
                };
                for px in [part(min.x, left), part(max.x, left)] {
                    for py in [part(min.y, top), part(max.y, top)] {
                        let height = ramp.height_at(px, py).to_f32();
                        low = low.min(height);
                        high = high.max(height);
                    }
                }
            }
        }
        (low, high)
    }

    /// Lays `card`, which lies on the ground within `half` of its centre (half sides along world
    /// `(x, z)`) and was placed over ground of height `built_on`, on the terrain below it. A card
    /// farther than [`GROUND_REACH`] from that ground is in the air and stays as it is.
    pub fn lay(&self, card: &mut SpriteInstance, half: Vec2, built_on: f32) {
        let lift = card.center[1] - built_on;
        if lift.abs() > GROUND_REACH {
            return;
        }
        let center = Vec2::new(card.center[0], card.center[2]);
        let (low, high) = self.range(center, half);
        #[expect(
            clippy::float_cmp,
            reason = "heights of level cells are the same exact multiples of the level height"
        )]
        let (level, own) = (low == high, low == built_on);
        if level && own {
            return;
        }
        let lift = lift.max(0.0);
        if level {
            card.center[1] = low + lift;
            return;
        }
        card.center[1] = self.height(center) + lift;
        card.flags |= FLAG_DRAPED;
        card.bed = Bed { lift, low, high }.lanes();
    }

    /// How far a card standing at `position`, placed over ground of height `built_on`, is raised
    /// to stand on the terrain at its own place; 0 for one in the air.
    #[must_use]
    pub fn stand(&self, position: Vec3, built_on: f32) -> f32 {
        if (position.y - built_on).abs() > GROUND_REACH {
            return 0.0;
        }
        self.height(xz(position)) - built_on
    }
}

impl Bed {
    /// The bed as [`SpriteInstance::bed`] holds it.
    const fn lanes(self) -> [f32; 4] {
        [self.lift, self.low, self.high, 0.0]
    }
}

/// The world `(x, z)` of `point`.
fn xz(point: Vec3) -> Vec2 {
    Vec2::new(point.x, point.z)
}
