//! Where the revealed buildings of the viewer's opponents stand, so the game can point at them.
//!
//! # Responsibility
//! A player who has gone too long without a town hall has every structure shown to the others
//! (`sim_core::match_state`). What is left is often one small square among the squares of the
//! minerals, and the match drags on while the winner looks for it. [`Revealed`] keeps the
//! **places** worth looking at, says when the minimap rings them, and which one Space shows next.
//! The [`AlertLog`](super::alerts::AlertLog) owns it, draws its rings among the pings and lets a
//! newer alert go first.
//!
//! # Places
//! Structures that stand together are one place: walking the structures in entity order, one
//! within `group_radius` of an earlier place belongs to it. A place stands on a real structure, so
//! Space never shows the empty middle of a ring of buildings.
//!
//! # Invariants
//! - Only what the caller lists is known here, and it lists only what the minimap draws.
//! - The places are sorted by entity and keep their capacity: a steady state allocates nothing.

use bevy::math::Vec2;
use sim_types::{EntityId, PlayerId};

use super::style::RevealedStyle;

/// Ticks from the reveal to the first rings. The rule reveals a player at the end of a tick, and
/// the viewer's sight shows the structures from the next one on.
const SETTLE_TICKS: u32 = 5;

/// One structure that stands for those around it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    /// The structure.
    pub id: EntityId,
    /// Where it stands, map point in world units.
    pub at: Vec2,
}

/// The opponents revealed to the viewer and the places of their structures (see the module docs).
#[derive(Debug, Default)]
pub struct Revealed {
    /// The revealed opponents, one bit per player.
    owners: u64,
    /// Presented tick the latest reveal began on.
    since: u32,
    /// Presented tick the next rings start on.
    ring_due: u32,
    places: Vec<Place>,
    /// The structure Space showed last.
    shown: Option<EntityId>,
}

impl Revealed {
    /// Whether `owner` is an opponent whose structures are revealed.
    #[must_use]
    pub fn is_revealed(&self, owner: PlayerId) -> bool {
        1_u64
            .checked_shl(u32::from(owner.0))
            .is_some_and(|bit| self.owners & bit != 0)
    }

    /// Presented tick the latest reveal began on, while there is a place to look at.
    #[must_use]
    pub fn since(&self) -> Option<u32> {
        (!self.places.is_empty()).then_some(self.since)
    }

    /// The places, sorted by entity.
    #[must_use]
    pub fn places(&self) -> &[Place] {
        &self.places
    }

    /// The retained buffer of the places.
    pub(super) const fn buffer(&self) -> &Vec<Place> {
        &self.places
    }

    /// Forgets everything, for a new session.
    pub fn clear(&mut self) {
        self.owners = 0;
        self.places.clear();
        self.shown = None;
    }

    /// Takes the revealed opponents `owners`, one bit per player, and their structures in entity
    /// order as of presented tick `tick`. Returns whether the places are to be ringed now: soon
    /// after a reveal began, and every `repeat_ticks` while it lasts.
    pub fn follow(
        &mut self,
        style: &RevealedStyle,
        owners: u64,
        structures: impl Iterator<Item = Place>,
        tick: u32,
    ) -> bool {
        if owners & !self.owners != 0 {
            self.since = tick;
            self.ring_due = tick.saturating_add(SETTLE_TICKS);
        }
        self.owners = owners;
        self.places.clear();
        let reach = style.group_radius * style.group_radius;
        for structure in structures {
            let known = |place: &Place| place.at.distance_squared(structure.at) <= reach;
            if !self.places.iter().any(known) {
                self.places.push(structure);
            }
        }
        let due = !self.places.is_empty() && tick >= self.ring_due;
        if due {
            self.ring_due = tick.saturating_add(style.repeat_ticks);
        }
        due
    }

    /// Where Space looks next: the place after the one shown last, and the first one after the
    /// last. `None` without a place.
    pub fn next_place(&mut self) -> Option<Vec2> {
        let after = self.shown.map_or(0, |shown| {
            self.places.partition_point(|place| place.id <= shown)
        });
        let place = self.places.get(after).or_else(|| self.places.first())?;
        self.shown = Some(place.id);
        Some(place.at)
    }
}
