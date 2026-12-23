//! Clearing a construction site: the owner's idle units walk off it, and the builder waits.
//!
//! # Responsibility
//! 1. **Asking.** A builder that has arrived at a site it can pay for asks every idle unit of its
//!    owner that stands there to leave ([`SimWorld::clear_site`]). Each gets a `Move` to the
//!    nearest free point just off the footprint ([`SimWorld::place_beside`]) and stands idle again
//!    there. The outermost go first, so they take the nearest places and those behind them the next.
//! 2. **Who is not asked.** A unit with an order of its own, one that holds its position, fights,
//!    or cannot move in its stance, and every unit of another player. For these the builder waits.
//! 3. **Patience.** The builder gives up after [`SITE_PATIENCE_TICKS`] ticks with a body standing on
//!    the site. While all that is there is on its way, only one tick in [`PASSING_SHARE`] counts,
//!    so passers-by do not use the patience up and an endless stream of them still ends the wait.
//!    An enemy body its owner cannot see always counts as standing: the wait tells nothing of it.
//! 4. **Afterwards.** A builder whose order ends without a foundation leaves the site too, so it is
//!    not in the way of the next try.
//!
//! # Units
//! World units; durations in 25 Hz ticks.
//!
//! # Invariants
//! - Integer only, and every choice is ordered by distance and then by entity id or by the fixed
//!   order of the candidate points.
//! - Nothing is remembered between ticks but the builder's `task.wait_ticks`.

use crate::economy::{Footprint, TaskEventKind};
use crate::movement::geometry::ground_footprint_connected;
use crate::{Entity, SimWorld, WeaponPhase};
use sim_types::{EntityId, PlayerId, SimScalar, SimVec2, UnitOrder};

/// Ticks a builder waits at its site, for bodies to leave it or for a crowd to let the builder
/// itself off it, before giving the order up.
const SITE_PATIENCE_TICKS: u16 = 50;

/// One tick in this many counts against the patience while everything on the site is moving.
const PASSING_SHARE: u32 = 8;

/// World units per tick below which a body is not on its way: it stands or is held up by others.
pub(super) const HELD_UP_SPEED: SimScalar = SimScalar::from_raw(1 << 26);

/// How far beyond touching the footprint a unit that leaves it goes, world units (1/8): more than
/// a walk's end may fall short by.
const CLEARANCE: SimScalar = SimScalar::from_raw(1 << 29);

/// Rings of places around a site that are searched for a free one, half a world unit apart.
const PLACE_RINGS: i32 = 5;

/// What a unit's body may be inside a wall by at the start of its walk, world units (1/32): the
/// movement phase holds bodies off walls only up to rounding.
const WALL_ROUNDING: SimScalar = SimScalar::from_raw(1 << 27);

/// A body a place beside the site must keep clear of.
#[derive(Debug, Clone, Copy)]
struct Occupant {
    /// Where it stands or is about to stand, world units.
    place: SimVec2,
    /// Its collision radius, world units.
    radius: SimScalar,
    /// Whether it steps aside for a friend, so its place may be taken when no other is free.
    yields: bool,
}

impl SimWorld {
    /// Whether anything but `builder` itself, if it lays `from_centre`, stands on `site`. If so,
    /// the owner's idle units there are sent off it and the tick is counted against the
    /// builder's patience (module documentation).
    pub(super) fn site_is_held(
        &mut self,
        builder: EntityId,
        site: Footprint,
        from_centre: bool,
    ) -> bool {
        let on_site: Vec<EntityId> = self
            .entities
            .values()
            .filter(|body| !(from_centre && body.id == builder) && self.stands_on(body, site))
            .map(|body| body.id)
            .collect();
        if on_site.is_empty() {
            return false;
        }
        let passing = on_site.iter().all(|&id| self.is_passing(builder, id));
        if let Some(owner) = self.entities.get(&builder).map(|actor| actor.owner) {
            self.clear_site(owner, &on_site, site);
        }
        if !passing || self.current_tick.is_multiple_of(PASSING_SHARE) {
            self.wait_at_site(builder, site);
        }
        true
    }

    /// Whether the owner of `builder` sees `body` moving on its way.
    fn is_passing(&self, builder: EntityId, body: EntityId) -> bool {
        let (Some(builder), Some(body)) = (self.entities.get(&builder), self.entities.get(&body))
        else {
            return false;
        };
        body.velocity.length_sq() >= HELD_UP_SPEED * HELD_UP_SPEED
            && (body.owner == builder.owner || self.is_attacker_visible_to(builder.owner, body))
    }

    /// Counts one tick `id` waits for its site to clear, and gives the order up when that took
    /// too long.
    pub(super) fn wait_at_site(&mut self, id: EntityId, site: Footprint) {
        let waited = self.entities.get_mut(&id).map_or(u16::MAX, |actor| {
            actor.task.wait_ticks = actor.task.wait_ticks.saturating_add(1);
            actor.task.wait_ticks
        });
        if waited > SITE_PATIENCE_TICKS {
            self.give_up_site(id, site, TaskEventKind::SiteObstructed);
        }
    }

    /// Ends the `Build` order of `id` with `reason` and without a foundation. With nothing else
    /// to do it leaves `site`, where it would be in the way of the next try.
    pub(super) fn give_up_site(&mut self, id: EntityId, site: Footprint, reason: TaskEventKind) {
        self.end_task(id, Some(reason));
        let Some(builder) = self.entities.get(&id) else {
            return;
        };
        if self.stands_on(builder, site) {
            self.clear_site(builder.owner, &[id], site);
        }
    }

    /// Sends `owner`'s idle units among `on_site`, which stand on `site`, to places just off it.
    fn clear_site(&mut self, owner: PlayerId, on_site: &[EntityId], site: Footprint) {
        let mut leaving: Vec<(SimScalar, EntityId)> = on_site
            .iter()
            .filter_map(|id| self.entities.get(id))
            .filter(|body| body.owner == owner && self.may_be_sent_off(body))
            .map(|body| (depth(site, body.position), body.id))
            .collect();
        if leaving.is_empty() {
            return;
        }
        leaving.sort_unstable();
        for (_, id) in leaving {
            let target = self
                .entities
                .get(&id)
                .and_then(|body| self.place_beside(body, site));
            // One unit forms no route group, and `may_be_sent_off` is the admission of its move.
            if let (Some(target), Some(body)) = (target, self.entities.get_mut(&id)) {
                body.commit_movement_order(target, false, false);
            }
        }
    }

    /// Whether `body` has nothing to do and can walk: the units that step aside for a friend
    /// (`movement::cleanroom::give_way`), except one resting under a follow, which has an order.
    fn may_be_sent_off(&self, body: &Entity) -> bool {
        body.is_idle()
            && body.order_queue.len() <= 1
            && body.weapon_phase == WeaponPhase::Ready
            && body.current_target.is_none()
            && !body.cannot_be_pushed()
            && self.catalog.get(body.unit_type_id).is_ok_and(|arch| {
                self.stance_speed_positive(body, arch)
                    && !body.immobile_after_channel(arch)
                    && !self.stance_cannot_move(body, arch)
            })
    }

    /// The point nearest `body` just off `site` that it reaches in a straight line and where no
    /// unit of its owner stands or is about to stand; when all are taken, the nearest one held
    /// only by units that step aside. `None` when walls leave no such point.
    ///
    /// Units of other players are not looked at, so the choice cannot give an unseen one away.
    fn place_beside(&self, body: &Entity, site: Footprint) -> Option<SimVec2> {
        let arch = self.catalog.get(body.unit_type_id).ok()?;
        let terrain = body.locomotion(arch).terrain_radius;
        let class = self.step_class(body.id)?;
        let mut places = Vec::new();
        for ring in 0..PLACE_RINGS {
            let out = terrain + CLEARANCE + SimScalar::HALF * SimScalar::from_i32(ring);
            push_ring(&mut places, site, out, body.position);
        }
        // The sort is stable: equally near places keep the order the rings were walked in.
        places.sort_by_key(|&place| (place - body.position).length_sq());
        let occupants = self.occupants_near(body, site);
        let free_of = |place: SimVec2, yielding_too: bool| {
            occupants
                .iter()
                .filter(|other| yielding_too || !other.yields)
                .all(|other| {
                    let apart = arch.collision_radius + other.radius;
                    (place - other.place).length_sq() >= apart * apart
                })
        };
        let walk = (terrain - WALL_ROUNDING).max(SimScalar::ZERO);
        let reached = |place: SimVec2| {
            let clear = |from, radius| {
                ground_footprint_connected(&self.map, class, from, place, radius, None)
            };
            clear(place, terrain) && clear(body.position, walk)
        };
        let nearest = |yielding_too| {
            places
                .iter()
                .copied()
                .find(|&place| free_of(place, yielding_too) && reached(place))
        };
        nearest(true).or_else(|| nearest(false))
    }

    /// The ground units of `body`'s owner around `site`, other than itself and those that are
    /// still to be sent off it, each where it stands or, on a move, where that ends.
    fn occupants_near(&self, body: &Entity, site: Footprint) -> Vec<Occupant> {
        let reach = SimScalar::from_i32(PLACE_RINGS + 4);
        self.entities
            .values()
            .filter(|other| other.owner == body.owner && other.id != body.id)
            .filter_map(|other| {
                if !other.is_alive() || other.is_hidden() {
                    return None;
                }
                let arch = self.catalog.get(other.unit_type_id).ok()?;
                // `None` for an air body. Structures are walls, not occupants.
                self.step_class(other.id)?;
                if self.map.structures().contains_key(&other.id) {
                    return None;
                }
                let place = match other.order_queue.front() {
                    Some(UnitOrder::Move { target }) => *target,
                    _ => other.position,
                };
                if site.gap(place)? > reach {
                    return None;
                }
                let yields = self.may_be_sent_off(other);
                (!yields || !self.stands_on(other, site)).then_some(Occupant {
                    place,
                    radius: arch.collision_radius,
                    yields,
                })
            })
            .collect()
    }
}

/// How far `point` inside `site` is from its nearest side, world units; zero or less outside.
fn depth(site: Footprint, point: SimVec2) -> SimScalar {
    let (low, high) = corners(site);
    (point.x - low.x)
        .min(high.x - point.x)
        .min(point.y - low.y)
        .min(high.y - point.y)
}

/// The minimum and maximum corner of `site`, world units.
fn corners(site: Footprint) -> (SimVec2, SimVec2) {
    let point = |x, y| SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y));
    (
        point(site.left, site.bottom),
        point(site.left + site.width, site.bottom + site.height),
    )
}

/// Adds the places on the rectangle `out` world units around `site`: on each side the point
/// straight across from `from`, then points half a world unit apart from corner to corner.
fn push_ring(places: &mut Vec<SimVec2>, site: Footprint, out: SimScalar, from: SimVec2) {
    let (low, high) = corners(site);
    let (low, high) = (
        SimVec2::new(low.x - out, low.y - out),
        SimVec2::new(high.x + out, high.y + out),
    );
    let mut across = |x: SimScalar| {
        places.push(SimVec2::new(x, low.y));
        places.push(SimVec2::new(x, high.y));
    };
    across(from.x.clamp(low.x, high.x));
    let mut x = low.x;
    while x < high.x {
        across(x);
        x += SimScalar::HALF;
    }
    across(high.x);
    let mut along = |y: SimScalar| {
        places.push(SimVec2::new(low.x, y));
        places.push(SimVec2::new(high.x, y));
    };
    along(from.y.clamp(low.y, high.y));
    let mut y = low.y;
    while y < high.y {
        along(y);
        y += SimScalar::HALF;
    }
}
