//! Clearing a construction site: the owner's units leave it or stop beside it, and the builder waits.
//!
//! # Responsibility
//! 1. **Asking.** A builder that has arrived at a site it can pay for asks every idle unit of its
//!    owner that stands there to leave ([`SimWorld::clear_site`]). Each gets a `Move` to the
//!    nearest free point just off the footprint ([`SimWorld::place_beside`]) and stands idle again
//!    there. The outermost go first, so they take the nearest places and those behind them the next.
//! 2. **No new arrivals.** While the builder waits, the site is ground where its owner's units do
//!    not stop: a last `Move` or `AttackMove` that would end on it is given an end beside it once
//!    the unit is within [`TURN_ASIDE_REACH`]. An idle unit that gave way from a place on the site
//!    does not go back there, also once the building is laid.
//! 3. **Who is not asked.** A unit with another order, one that fights, and every unit of another
//!    player. For these the builder waits. One of its owner's own that holds its position or is
//!    anchored in its stance stands there by the player's will: the order ends at once and says so
//!    ([`TaskEventKind::SiteKept`]).
//! 4. **Patience.** The builder gives up after [`SITE_PATIENCE_TICKS`] ticks with a body standing on
//!    the site. While the site is getting free ([`SimWorld::is_getting_free`]) only one tick in
//!    [`PASSING_SHARE`] counts, so a crowd has the time to leave and passers-by do not use the
//!    patience up, and an endless stream of them still ends the wait.
//!    An enemy body its owner cannot see always counts as standing: the wait tells nothing of it.
//! 5. **Afterwards.** A builder whose order ends without a foundation leaves the site too, so it is
//!    not in the way of the next try.
//!
//! # Units
//! World units; durations in 25 Hz ticks.
//!
//! # Invariants
//! - Integer only, and every choice is ordered by distance and then by entity id or by the fixed
//!   order of the candidate points.
//! - Nothing is remembered between ticks but the builder's `task.wait_ticks` and the orders given.

use crate::economy::{Footprint, SiteKeeper, TaskEventKind};
use crate::movement::geometry::ground_footprint_connected;
use crate::{Entity, SimWorld, WeaponPhase};
use sim_types::{EntityId, PlayerId, SimScalar, SimVec2, UnitOrder};

/// Ticks a builder waits at its site, for bodies to leave it or for a crowd to let the builder
/// itself off it, before giving the order up.
const SITE_PATIENCE_TICKS: u16 = 50;

/// One tick in this many counts against the patience while the site is getting free.
const PASSING_SHARE: u32 = 8;

/// World units per tick below which a body is not on its way: it stands or is held up by others.
pub(super) const HELD_UP_SPEED: SimScalar = SimScalar::from_raw(1 << 26);

/// How far beyond touching the footprint a unit that leaves it goes, world units (1/8): more than
/// a walk's end may fall short by.
const CLEARANCE: SimScalar = SimScalar::from_raw(1 << 29);

/// How near the footprint a unit whose order ends on it is given another end, world units: near
/// enough that the site is most likely still wanted when it comes, far enough that it need not turn back.
const TURN_ASIDE_REACH: SimScalar = SimScalar::from_raw(6 << 32);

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
    /// the owner's units are sent off it and kept from stopping there, and the tick is counted
    /// against the builder's patience, or the order ends at once (module documentation).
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
        let Some(owner) = self.entities.get(&builder).map(|actor| actor.owner) else {
            return !on_site.is_empty();
        };
        self.forget_places_on(owner, site);
        if on_site.is_empty() {
            return false;
        }
        let keeper = on_site
            .iter()
            .filter_map(|id| self.entities.get(id))
            .filter(|body| body.owner == owner)
            .find_map(|body| self.keeps_its_place(body));
        if let Some(keeper) = keeper {
            self.give_up_site(builder, site, TaskEventKind::SiteKept(keeper));
            return true;
        }
        let getting_free = self.is_getting_free(owner, &on_site);
        self.clear_site(owner, &on_site, site);
        self.turn_aside(owner, site);
        if !getting_free || self.current_tick.is_multiple_of(PASSING_SHARE) {
            self.wait_at_site(builder, site);
        }
        true
    }

    /// Why `body` stays where it is by its owner's will, if it does.
    fn keeps_its_place(&self, body: &Entity) -> Option<SiteKeeper> {
        if body.is_on_hold() {
            return Some(SiteKeeper::OnHold);
        }
        let arch = self.catalog.get(body.unit_type_id).ok()?;
        let mode = body.settled_mode(arch)?;
        (mode.is_immobile || self.stance_cannot_move(body, arch)).then_some(if mode.burrowed {
            SiteKeeper::Burrowed
        } else {
            SiteKeeper::Sieged
        })
    }

    /// Whether some body of `on_site` is seen by `owner` to be on its way and none stands there
    /// for good: `owner`'s own that are idle or on a walk wait for room in the crowd and will
    /// leave, while one with other work, or any standing one of another player, will not.
    fn is_getting_free(&self, owner: PlayerId, on_site: &[EntityId]) -> bool {
        let mut any_moves = false;
        for body in on_site.iter().filter_map(|id| self.entities.get(id)) {
            let moves = body.velocity.length_sq() >= HELD_UP_SPEED * HELD_UP_SPEED
                && (body.owner == owner || self.is_attacker_visible_to(owner, body));
            let will_leave = body.owner == owner
                && (self.may_be_sent_off(body)
                    || matches!(body.order_queue.front(), Some(UnitOrder::Move { .. })));
            if !moves && !will_leave {
                return false;
            }
            any_moves |= moves;
        }
        any_moves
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

    /// Lets `owner`'s units that gave way from a place on `site` stay where they are now: the
    /// building takes that place.
    fn forget_places_on(&mut self, owner: PlayerId, site: Footprint) {
        let Self {
            entities, catalog, ..
        } = self;
        for body in entities.values_mut().filter(|body| body.owner == owner) {
            let on_site = body.cleanroom.give_way.post.is_some_and(|post| {
                catalog.get(body.unit_type_id).is_ok_and(|arch| {
                    let radius = body.locomotion(arch).terrain_radius;
                    site.gap(post).is_some_and(|gap| gap < radius)
                })
            });
            if on_site {
                body.cleanroom.give_way.post = None;
            }
        }
    }

    /// Keeps `owner`'s units from stopping on `site`: those near it whose last order is a walk
    /// that ends there go to a place beside it instead.
    fn turn_aside(&mut self, owner: PlayerId, site: Footprint) {
        let mut coming: Vec<(SimScalar, EntityId, bool)> = Vec::new();
        for body in self.entities.values().filter(|body| body.owner == owner) {
            let Ok(arch) = self.catalog.get(body.unit_type_id) else {
                continue;
            };
            let radius = body.locomotion(arch).terrain_radius;
            let on_site = |point| site.gap(point).is_some_and(|gap| gap < radius);
            let Some((end, attack)) = last_walk(body) else {
                continue;
            };
            let gap = site.gap(body.position);
            let near = gap.filter(|&gap| gap <= TURN_ASIDE_REACH && on_site(end));
            if let Some(gap) = near.filter(|_| body.is_alive() && !body.is_hidden()) {
                coming.push((gap, body.id, attack));
            }
        }
        coming.sort_unstable();
        for (_, id, attack) in coming {
            let target = self
                .entities
                .get(&id)
                .and_then(|body| self.place_beside(body, site));
            // The unit is on such an order already, so it may be given another of its kind.
            if let (Some(target), Some(body)) = (target, self.entities.get_mut(&id)) {
                body.commit_movement_order(target, attack, false);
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
                let place = last_walk(other).map_or(other.position, |(end, _)| end);
                if site.gap(place)? > reach {
                    return None;
                }
                let yields = self.may_be_sent_off(other);
                // One that stands on the site or walks there is about to get a place of its own.
                let leaves = (yields || last_walk(other).is_some())
                    && site.gap(place)? < other.locomotion(arch).terrain_radius;
                (!leaves).then_some(Occupant {
                    place,
                    radius: arch.collision_radius,
                    yields,
                })
            })
            .collect()
    }
}

/// Where the walk of `body` ends, world units, and whether it is an attack-move, if a walk that
/// nothing interrupts is the last thing it has to do: its own spot in its group once it has one,
/// else the point it was sent to.
fn last_walk(body: &Entity) -> Option<(SimVec2, bool)> {
    let (target, attack) = match body.order_queue.front()? {
        UnitOrder::Move { target } => (*target, false),
        UnitOrder::AttackMove { target } => (*target, true),
        _ => return None,
    };
    let undisturbed = body.order_queue.len() == 1
        && body.weapon_phase == WeaponPhase::Ready
        && body.current_target.is_none();
    let spot = body
        .cleanroom
        .travel
        .filter(|travel| travel.ordinal == body.active_route_ordinal())
        .map_or(target, |travel| travel.spot);
    undisturbed.then_some((spot, attack))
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
