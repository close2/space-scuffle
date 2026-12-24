//! The melee engagement field (plan `2026-12-20-cleanroom-movement` WP-C7, Amendment 15;
//! design CR-§3.2 "Melee: one shared field", CR-§8; prototype `sim.js` `meleeFields()`,
//! `freePlaces()`, `buildMF()`, `mfCell()`, `mfLos()`, `mfQuery()`).
//!
//! # Responsibility
//! All melee units of one player and type that look for a fight share one field. A field:
//! 1. lays out the **attack places** of every candidate target: `K = ⌊π / asin((r + pad) / ρ)⌋`
//!    evenly spaced places on the ring `ρ = R_target + r + ½·range` from the target's fixed
//!    phase, the free ones (no terrain, enemy, holder or anchored attacker on them), or, when
//!    none is free, every angular gap wide enough for one body packed against its neighbour;
//! 2. stamps a **local grid** (cell ¼ world unit) round the seekers and targets with the belief's
//!    walls and every hard body, so gaps closed by attackers are not walkable;
//! 3. runs a **multi-source Dijkstra** from the free places (10 / 14 per straight / diagonal
//!    step, no corner cutting, ties by cell index) that gives every cell its walking distance and
//!    nearest place, stopping once every cell near a pending seeker is settled;
//! 4. **assigns** each place to the seeker with the shortest walk to it; the losers try the
//!    remaining places in a further round (three rounds, the last hands out every remaining place
//!    nearest first). Targets of a higher rank ([`FieldTarget::rank`]) come first: their places go
//!    to the seekers that have such a target in scan range, three rounds of their own, and only
//!    what those leave over looks at the next rank with the others; seekers still without a place get **standing places** in a second and a
//!    third row behind the attackers by the same procedure (two rounds per row).
//!
//! A seeker with a ticket walks down its round's distances ([`EngagementField::query`]): straight
//! at its place when the stamped grid shows a clear line, else along the steepest descent with a
//! line-of-sight shortcut.
//!
//! # Work bounds (CR-§8)
//! The prototype ran every round of a rebuild in one tick (worst 38,000 settled cells). Here a
//! build is staged: [`EngagementField::start`] stamps the grid and [`EngagementField::advance`]
//! runs **at most one assignment round per call**, one call per tick, and the caller keeps the
//! previous field active until the new one is done. The window is capped at
//! [`MAX_WINDOW_SIDE`] world units per axis, so no tick settles or stamps more than
//! `(4 · MAX_WINDOW_SIDE)²` cells for one field.
//!
//! # How it fits
//! **Pure** (plan §2.3): plain inputs (seekers, targets, stamped bodies, wall fields), no
//! `SimWorld`, `Entity` or catalog. The world-bound half (`super::intent`) gathers the inputs,
//! owns the fields per key and turns queries into decisions.
//!
//! # Units
//! Positions world units ([`SimVec2`]); angles binary ([`SimAngle`], 65 536 per turn); wall
//! distances 1/64 world unit; walking distances tenths of a grid cell (10 per straight step).
//!
//! # Invariants
//! - Every loop is bounded by the window cap; no float, clock or randomness; every order is
//!   fixed (seekers and targets ascending id, heap ties by cell index, assignment ties by id).

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use sim_map::fields::WallDistanceField;
use sim_types::{EntityId, SimAngle, SimScalar, SimVec2};

use super::fixed::{
    length, milli, mul_toward_zero, normalize_or_fallback, shorter_than, shr_floor,
    CleanroomMathError,
};
use super::places::place_position;

/// Grid cells per world unit along an axis (cell ¼ world unit, plan D-6).
pub const CELLS_PER_UNIT: i32 = 4;

/// Angular padding of a place (prototype `slotPad` 0.03, plan §5.2 `PLACE_PAD`), world units of
/// radius.
pub const PLACE_PAD: SimScalar = milli(30);

/// Gap between two standing rows beyond the body diameter (prototype 0.08), world units.
pub const ROW_GAP: SimScalar = milli(80);

/// A field is rebuilt this often while it has seekers (prototype `mfEvery` 8), ticks.
pub const FIELD_PERIOD_TICKS: u64 = 8;

/// A stale field (someone anchored, released or died, or a target moved) is rebuilt once it is
/// this old (prototype 2), ticks.
pub const FIELD_STALE_TICKS: u64 = 2;

/// A target that moved this far (sum of the axis distances) since the build makes the field stale
/// (prototype 0.25), world units.
pub const TARGET_MOVED: SimScalar = milli(250);

/// Assignment rounds for the attack places (prototype `mfRounds` 3).
pub const ATTACK_ROUNDS: u8 = 3;

/// The last standing row (prototype `mfRanks` 3): rows 2 and 3 stand behind the attackers.
pub const LAST_ROW: u8 = 3;

/// Assignment rounds per standing row (prototype 2).
pub const ROW_ROUNDS: u8 = 2;

/// Margin of the window round the seekers and targets (prototype 5), world units.
pub const WINDOW_MARGIN: i32 = 5;

// PERFORMANCE RATIONALE:
// Why: CR-§8 measured a worst tick of 38,000 settled cells for one field in the surround scenes
//      and asked for a capped window and at most one assignment round per tick.
// What: the stamped window is at most 64 × 64 world units (256 × 256 cells); seekers outside it
//       get no place from it. Acquired chases never fall outside: `super::fronts` gives units
//       too far apart for one window a field each. The far attackers of an explicit target walk
//       the route until they are inside.
// Trade-off: an army wider than a window fights as several fronts, each with the targets nearest
//            to it, and a unit changes fronts only at the next build.
/// The largest window side, world units.
pub const MAX_WINDOW_SIDE: i32 = 64;

/// Cells round a pending seeker that a round must settle before it stops (prototype 4).
pub const NEED_REACH: i32 = 4;

/// Steps of the descent walk of a query (prototype 48).
pub const QUERY_CHAIN: usize = 48;

/// Enemies within the seekers' acquisition range plus this distance are an acquiring field's
/// targets (prototype `acq + 8`), world units.
pub const TARGET_REACH: SimScalar = SimScalar::from_i32(8);

/// A body is stamped this much smaller than the sum of radii (prototype 0.06), world units.
pub const STAMP_SHRINK: SimScalar = milli(60);

/// The line-of-sight stamp extends this much beyond the hard stamp (prototype 0.2), world units.
pub const SIGHT_PAD: SimScalar = milli(200);

/// Step of the line-of-sight test along a segment (prototype 0.12), world units.
pub const SIGHT_STEP: SimScalar = milli(120);

/// Unreached cells carry this distance.
pub const UNREACHED: u32 = 0x3fff_ffff;

/// No place labels the cell.
const NO_LABEL: u16 = u16::MAX;

/// Ring samples of the static test (prototype `N` 32).
const STATIC_SAMPLES: u32 = 32;

/// Errors of the field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum EngagementError {
    /// An arithmetic error of the fixed-point kernels.
    #[error(transparent)]
    Math(#[from] CleanroomMathError),
    /// A field was started without a seeker.
    #[error("an engagement field needs at least one seeker")]
    NoSeeker,
}

/// A unit looking for a place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seeker {
    /// The unit.
    pub id: EntityId,
    /// Its position, world units.
    pub position: SimVec2,
}

/// A candidate target of the field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FieldTarget {
    /// The target.
    pub id: EntityId,
    /// Its position, world units.
    pub position: SimVec2,
    /// Its body radius, world units.
    pub radius: SimScalar,
    /// The phase of its evenly spaced places (fixed at the first field that used it).
    pub phase: SimAngle,
    /// How urgent a target it is, larger first: the acquisition's rank of it.
    pub rank: u32,
}

/// A hard body: an enemy of the seekers, a holder, or an anchored attacker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HardBody {
    /// The unit.
    pub id: EntityId,
    /// Its position, world units.
    pub position: SimVec2,
    /// Its body radius, world units.
    pub radius: SimScalar,
    /// The target it attacks while anchored, if any: it does not block that target's ring.
    pub attacking: Option<EntityId>,
}

/// The angular arc an anchored melee attacker occupies on its target's ring.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnchoredArc {
    /// The target.
    pub target: EntityId,
    /// The attacker's bearing from the target.
    pub angle: SimAngle,
    /// Its angular half-width, `asin((r + pad) / ρ)` of its own ring.
    pub half_width: SimAngle,
}

/// What a field is built from.
#[derive(Debug, Clone, Copy)]
pub struct FieldInput<'a> {
    /// The seekers, ascending id; at least one.
    pub seekers: &'a [Seeker],
    /// Their body radius, world units.
    pub radius: SimScalar,
    /// Their terrain clearance, 1/64 world unit (their radius class).
    pub clearance: i32,
    /// Their weapon range, world units.
    pub range: SimScalar,
    /// Their scan range between body edges, world units: a seeker looks for a place on the
    /// highest rank it scans first.
    pub scan: SimScalar,
    /// The candidate targets, ascending id.
    pub targets: &'a [FieldTarget],
    /// Every hard body, ascending id.
    pub hard: &'a [HardBody],
    /// The arcs of melee attackers anchored on the targets.
    pub anchored: &'a [AnchoredArc],
    /// The seekers' player's belief walls (the grid's terrain stamp).
    pub belief: &'a WallDistanceField,
    /// The true walls (the static test of the places).
    pub walls: &'a WallDistanceField,
    /// The map's size, whole world units.
    pub map_size: (i32, i32),
}

/// One place of the field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    /// The target it belongs to.
    pub target: EntityId,
    /// Its bearing from the target.
    pub angle: SimAngle,
    /// Its ring radius, world units.
    pub ring_radius: SimScalar,
    /// Its position at the build, world units.
    pub position: SimVec2,
    /// 0 an attack place; 2 and 3 a standing place in that row (prototype `rank`).
    pub row: u8,
    /// Its grid cell.
    cell: u32,
}

/// The answer of [`EngagementField::query`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FieldAnswer {
    /// The index of the place in the field.
    pub index: u16,
    /// The place.
    pub place: Place,
    /// Whether the stamped grid shows a clear line to the place (aim at it directly).
    pub direct: bool,
    /// The descent direction when not direct, a unit vector.
    pub direction: SimVec2,
    /// The remaining walking distance when not direct, world units.
    pub distance: SimScalar,
}

/// The grid window, whole world units.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    /// The lower corner, whole world units.
    pub origin: (i32, i32),
    /// Cells along x.
    pub nx: u32,
    /// Cells along y.
    pub ny: u32,
}

/// One Dijkstra round's result.
#[derive(Debug, Clone, Default)]
struct Round {
    dist: Vec<u32>,
    label: Vec<u16>,
}

/// Where a build stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// Round `round` over the attack places of rank `ranks[tier]`.
    Attack {
        tier: usize,
        round: u8,
    },
    Rows {
        row: u8,
        round: u8,
    },
    Done,
}

/// The geometry of one target's ring for the seekers' size.
#[derive(Debug, Clone, Copy)]
struct Ring {
    id: EntityId,
    position: SimVec2,
    radius: SimScalar,
    phase: SimAngle,
    rank: u32,
}

/// A melee engagement field, possibly still being built (module documentation).
#[derive(Debug, Clone)]
pub struct EngagementField {
    window: Window,
    occ: Vec<bool>,
    occ2: Vec<bool>,
    places: Vec<Place>,
    rounds: Vec<Round>,
    tickets: Vec<(EntityId, u8)>,
    stage: Stage,
    pending: Vec<Seeker>,
    /// The distinct ranks of the targets, highest first.
    ranks: Vec<u32>,
    /// The highest rank each seeker scans, ascending id.
    seeker_ranks: Vec<(EntityId, u32)>,
    free: Vec<u16>,
    rings: Vec<Ring>,
    radius: SimScalar,
    started: u64,
    built_at: Vec<(EntityId, SimVec2)>,
    work: u64,
}

impl EngagementField {
    /// Starts a build at `tick`: the window, the stamps and the attack places. No round runs yet.
    ///
    /// # Errors
    /// [`EngagementError::NoSeeker`], or a math error for positions beyond the map's range.
    pub fn start(input: &FieldInput<'_>, tick: u64) -> Result<Self, EngagementError> {
        if input.seekers.is_empty() {
            return Err(EngagementError::NoSeeker);
        }
        let window = window_of(input);
        let cells = window.nx as usize * window.ny as usize;
        let mut field = Self {
            window,
            occ: vec![false; cells],
            occ2: vec![false; cells],
            places: Vec::new(),
            rounds: Vec::new(),
            tickets: Vec::new(),
            stage: Stage::Attack { tier: 0, round: 0 },
            pending: input.seekers.to_vec(),
            ranks: distinct_ranks(input.targets),
            seeker_ranks: seeker_ranks(input),
            free: Vec::new(),
            rings: Vec::with_capacity(input.targets.len()),
            radius: input.radius,
            started: tick,
            built_at: input.targets.iter().map(|t| (t.id, t.position)).collect(),
            work: 0,
        };
        field.stamp(input)?;
        for target in input.targets {
            let ring_radius = ring_radius(target.radius, input.radius, input.range);
            field.rings.push(Ring {
                id: target.id,
                position: target.position,
                radius: ring_radius,
                phase: target.phase,
                rank: target.rank,
            });
            for angle in free_places(input, target, ring_radius)? {
                let position = place_position(target.position, ring_radius, angle)?;
                let Some(cell) = field.cell_of(position) else {
                    continue;
                };
                field.occ[cell as usize] = false;
                field.free.push(index_u16(field.places.len()));
                field.places.push(Place {
                    target: target.id,
                    angle,
                    ring_radius,
                    position,
                    row: 0,
                    cell,
                });
            }
        }
        Ok(field)
    }

    /// Runs the next assignment round, at most one (module documentation); returns whether the
    /// build is done.
    ///
    /// # Errors
    /// A math error for positions beyond the map's range.
    pub fn advance(&mut self) -> Result<bool, EngagementError> {
        loop {
            match self.stage {
                Stage::Done => return Ok(true),
                Stage::Attack { tier, round } => {
                    let Some(&rank) = self.ranks.get(tier) else {
                        self.stage = Stage::Rows { row: 2, round: 0 };
                        continue;
                    };
                    if round < ATTACK_ROUNDS && self.assign_rank(rank, round + 1 == ATTACK_ROUNDS) {
                        self.stage = Stage::Attack {
                            tier,
                            round: round + 1,
                        };
                        return Ok(false);
                    }
                    self.stage = Stage::Attack {
                        tier: tier + 1,
                        round: 0,
                    };
                }
                Stage::Rows { row, round } => {
                    if row > LAST_ROW || self.pending.is_empty() {
                        self.stage = Stage::Done;
                        continue;
                    }
                    if round == 0 {
                        self.add_row(row)?;
                    }
                    if round >= ROW_ROUNDS || self.free.is_empty() {
                        self.stage = Stage::Rows {
                            row: row + 1,
                            round: 0,
                        };
                        continue;
                    }
                    self.assign_round(round + 1 == ROW_ROUNDS);
                    self.stage = Stage::Rows {
                        row,
                        round: round + 1,
                    };
                    return Ok(false);
                }
            }
        }
    }

    /// Whether every round has run.
    #[must_use]
    pub fn is_done(&self) -> bool {
        self.stage == Stage::Done
    }

    /// The tick the build started.
    #[must_use]
    pub const fn started(&self) -> u64 {
        self.started
    }

    /// Cells settled and stamped so far (the cost measure of CR-§8).
    #[must_use]
    pub const fn work(&self) -> u64 {
        self.work
    }

    /// The window.
    #[must_use]
    pub const fn window(&self) -> Window {
        self.window
    }

    /// The places, attack places first.
    #[must_use]
    pub fn places(&self) -> &[Place] {
        &self.places
    }

    /// Whether `id` got a place in this field.
    #[must_use]
    pub fn has_ticket(&self, id: EntityId) -> bool {
        self.ticket(id).is_some()
    }

    fn ticket(&self, id: EntityId) -> Option<u8> {
        self.tickets
            .binary_search_by_key(&id, |&(t, _)| t)
            .ok()
            .and_then(|i| self.tickets.get(i))
            .map(|&(_, round)| round)
    }

    /// Whether any target moved [`TARGET_MOVED`] or more since the build, given the targets'
    /// present positions (a target not given is gone, which makes the field stale too).
    #[must_use]
    pub fn targets_moved(&self, position_of: impl Fn(EntityId) -> Option<SimVec2>) -> bool {
        self.built_at.iter().any(|&(id, at)| {
            position_of(id).is_none_or(|now| {
                let d = now - at;
                d.x.abs() + d.y.abs() > TARGET_MOVED
            })
        })
    }

    /// Whether `position` lies in a cell stamped hard (a field-guided unit treats those cells
    /// like terrain when it picks a side, prototype `mfFeas`).
    #[must_use]
    pub fn occupied(&self, position: SimVec2) -> bool {
        self.cell_of(position)
            .is_some_and(|c| self.occ.get(c as usize).copied().unwrap_or(false))
    }

    /// The way of `id` standing at `position` to its place (prototype `mfQuery`); `None` without
    /// a ticket or when the unit stands outside the reached cells.
    ///
    /// # Errors
    /// A math error for positions beyond the map's range.
    pub fn query(
        &self,
        id: EntityId,
        position: SimVec2,
    ) -> Result<Option<FieldAnswer>, EngagementError> {
        let Some(round) = self
            .ticket(id)
            .and_then(|r| self.rounds.get(usize::from(r)))
        else {
            return Ok(None);
        };
        let Some((mut k, d0)) = self.settled_cell(round, position) else {
            return Ok(None);
        };
        let Some(index) = round.label.get(k as usize).copied() else {
            return Ok(None);
        };
        let Some(&place) = self.places.get(usize::from(index)) else {
            return Ok(None);
        };
        let direct = |answer_place: Place| FieldAnswer {
            index,
            place: answer_place,
            direct: true,
            direction: SimVec2::ZERO,
            distance: SimScalar::ZERO,
        };
        if self.clear_line(position, place.position, true)? {
            return Ok(Some(direct(place)));
        }
        let mut aim = None;
        let mut seen = false;
        for step in 0..QUERY_CHAIN {
            let Some(next) = self.descend(round, k) else {
                break;
            };
            k = next;
            let centre = self.centre(k);
            if aim.is_none() {
                aim = Some(centre);
            }
            if self.clear_line(position, centre, false)? {
                aim = Some(centre);
                seen = true;
            } else if seen || step > 6 {
                break;
            }
        }
        let Some(aim) = aim else {
            return Ok(Some(direct(place)));
        };
        let offset = aim - position;
        let walked = SimScalar::from_raw(i64::from(d0) * (SimScalar::ONE.raw() / 40));
        Ok(Some(FieldAnswer {
            index,
            place,
            direct: false,
            direction: normalize_or_fallback(offset, id.0),
            distance: length(offset).max(walked),
        }))
    }

    /// One assignment round over the free places of rank `rank` for the pending seekers that
    /// scan a target of at least that rank; returns whether there was anything to assign.
    fn assign_rank(&mut self, rank: u32, last: bool) -> bool {
        let of_rank = |place: Option<&Place>| {
            place.is_some_and(|place| {
                let ring = self.rings.binary_search_by_key(&place.target, |r| r.id);
                ring.is_ok_and(|i| self.rings[i].rank == rank)
            })
        };
        let scans = |seeker: &Seeker| {
            let found = self
                .seeker_ranks
                .binary_search_by_key(&seeker.id, |&(id, _)| id);
            found.is_ok_and(|i| self.seeker_ranks[i].1 >= rank)
        };
        let (free, other_free): (Vec<u16>, Vec<u16>) = self
            .free
            .iter()
            .partition(|&&i| of_rank(self.places.get(usize::from(i))));
        let (pending, other_pending): (Vec<Seeker>, Vec<Seeker>) =
            self.pending.iter().partition(|seeker| scans(seeker));
        if free.is_empty() || pending.is_empty() {
            return false;
        }
        (self.free, self.pending) = (free, pending);
        self.assign_round(last);
        self.free.extend(other_free);
        self.free.sort_unstable();
        self.pending.extend(other_pending);
        self.pending.sort_unstable_by_key(|s| s.id);
        true
    }

    /// One assignment round over the free places (prototype `buildMF` round body).
    fn assign_round(&mut self, last: bool) {
        let need = self.need_mask();
        let round = self.dijkstra(&need);
        let round_index = u8::try_from(self.rounds.len()).unwrap_or(u8::MAX);
        let mut ranked: Vec<(u32, EntityId, u32)> = self
            .pending
            .iter()
            .filter_map(|s| {
                self.settled_cell(&round, s.position)
                    .map(|(k, d)| (d, s.id, k))
            })
            .collect();
        ranked.sort_unstable();
        let mut taken = vec![false; self.places.len()];
        let mut extra = self.free.len();
        let mut spill = Vec::new();
        for &(_, id, k) in &ranked {
            let label = round.label.get(k as usize).copied().unwrap_or(NO_LABEL);
            let slot = taken.get_mut(usize::from(label));
            let Some(slot) = slot else {
                continue;
            };
            if !*slot {
                *slot = true;
                self.tickets.push((id, round_index));
                extra = extra.saturating_sub(1);
            } else if last && extra > 0 {
                self.tickets.push((id, round_index));
                extra -= 1;
            } else if let Some(&seeker) = self.pending.iter().find(|s| s.id == id) {
                spill.push(seeker);
            }
        }
        self.tickets.sort_unstable_by_key(|&(id, _)| id);
        self.free
            .retain(|&i| !taken.get(usize::from(i)).copied().unwrap_or(false));
        spill.sort_unstable_by_key(|s| s.id);
        self.pending = spill;
        self.rounds.push(round);
    }

    /// The cells near every pending seeker that are open.
    fn need_mask(&self) -> Vec<bool> {
        let mut need = vec![false; self.occ.len()];
        for seeker in &self.pending {
            let Some((i, j)) = self.cell_xy(seeker.position) else {
                continue;
            };
            for dj in -NEED_REACH..=NEED_REACH {
                for di in -NEED_REACH..=NEED_REACH {
                    if let Some(c) = self.index(i + di, j + dj) {
                        if !self.occ[c as usize] {
                            need[c as usize] = true;
                        }
                    }
                }
            }
        }
        need
    }

    /// Multi-source Dijkstra from the free places, stopping once every needed cell is settled.
    fn dijkstra(&mut self, need: &[bool]) -> Round {
        let cells = self.occ.len();
        let mut round = Round {
            dist: vec![UNREACHED; cells],
            label: vec![NO_LABEL; cells],
        };
        let mut left = need.iter().filter(|&&n| n).count();
        let mut heap: BinaryHeap<Reverse<(u32, u32)>> = BinaryHeap::new();
        for &index in &self.free {
            let Some(place) = self.places.get(usize::from(index)) else {
                continue;
            };
            let k = place.cell as usize;
            if round.dist[k] > 0 {
                round.dist[k] = 0;
                round.label[k] = index;
                heap.push(Reverse((0, place.cell)));
            }
        }
        while left > 0 {
            let Some(Reverse((settled, cell))) = heap.pop() else {
                break;
            };
            if settled > round.dist[cell as usize] {
                continue;
            }
            self.work += 1;
            if need[cell as usize] {
                left -= 1;
            }
            let (x, y) = self.xy(cell);
            for dy in -1..=1 {
                for dx in -1..=1 {
                    if dx == 0 && dy == 0 {
                        continue;
                    }
                    let Some(next) = self.index(x + dx, y + dy) else {
                        continue;
                    };
                    let diagonal = dx != 0 && dy != 0;
                    if self.occ[next as usize] || (diagonal && self.corner_cut(x, y, dx, dy)) {
                        continue;
                    }
                    let reached = settled + if diagonal { 14 } else { 10 };
                    if reached < round.dist[next as usize] {
                        round.dist[next as usize] = reached;
                        round.label[next as usize] = round.label[cell as usize];
                        heap.push(Reverse((reached, next)));
                    }
                }
            }
        }
        round
    }

    /// Whether the diagonal step `(di, dj)` from cell `(i, j)` cuts a stamped corner.
    fn corner_cut(&self, x: i32, y: i32, dx: i32, dy: i32) -> bool {
        let blocked = |cx: i32, cy: i32| self.index(cx, cy).is_none_or(|c| self.occ[c as usize]);
        blocked(x + dx, y) || blocked(x, y + dy)
    }

    /// The neighbour of `k` with the smallest distance below `k`'s (prototype descent).
    fn descend(&self, round: &Round, cell: u32) -> Option<u32> {
        let (x, y) = self.xy(cell);
        let mut best = round.dist.get(cell as usize).copied()?;
        let mut next = None;
        for dy in -1..=1 {
            for dx in -1..=1 {
                if dx == 0 && dy == 0 {
                    continue;
                }
                let Some(neighbour) = self.index(x + dx, y + dy) else {
                    continue;
                };
                let walk = round.dist[neighbour as usize];
                if walk >= best || (dx != 0 && dy != 0 && self.corner_cut(x, y, dx, dy)) {
                    continue;
                }
                best = walk;
                next = Some(neighbour);
            }
        }
        next
    }

    /// The grid coordinates of cell `cell`.
    fn xy(&self, cell: u32) -> (i32, i32) {
        let nx = self.window.nx.max(1);
        (
            i32::try_from(cell % nx).unwrap_or(0),
            i32::try_from(cell / nx).unwrap_or(0),
        )
    }

    /// The window's size in cells as signed integers.
    fn size(&self) -> (i32, i32) {
        (
            i32::try_from(self.window.nx).unwrap_or(0),
            i32::try_from(self.window.ny).unwrap_or(0),
        )
    }

    /// The cell of `position` with its distance, or the best reached neighbour within
    /// [`NEED_REACH`] when the unit stands in an unreached cell (prototype `mfCell`).
    fn settled_cell(&self, round: &Round, position: SimVec2) -> Option<(u32, u32)> {
        let (x, y) = self.cell_xy(position)?;
        let cell = self.index(x, y)?;
        let walk = round.dist[cell as usize];
        if walk < UNREACHED {
            return Some((cell, walk));
        }
        let mut best: Option<(u32, u32)> = None;
        for dy in -NEED_REACH..=NEED_REACH {
            for dx in -NEED_REACH..=NEED_REACH {
                let Some(near) = self.index(x + dx, y + dy) else {
                    continue;
                };
                let walk = round.dist[near as usize];
                if walk >= UNREACHED {
                    continue;
                }
                let total = walk + tenths_of_step(dx, dy);
                if best.is_none_or(|(_, b)| total < b) {
                    best = Some((near, total));
                }
            }
        }
        best
    }

    /// Whether the segment is clear of the sight stamp, sampled every [`SIGHT_STEP`] from the
    /// third sample; `trim` leaves the last four samples (the place itself) unchecked.
    fn clear_line(
        &self,
        from: SimVec2,
        to: SimVec2,
        trim: bool,
    ) -> Result<bool, CleanroomMathError> {
        let delta = to - from;
        let span = length(delta).raw();
        let step = SIGHT_STEP.raw();
        let n = (span + step - 1) / step;
        let last = if trim { n - 4 } else { n };
        for s in 3..=last {
            let along = |c: SimScalar| {
                let raw = i128::from(c.raw()) * i128::from(s) / i128::from(n.max(1));
                i64::try_from(raw).map_err(|_| CleanroomMathError::Overflow)
            };
            let p = from
                + SimVec2::new(
                    SimScalar::from_raw(along(delta.x)?),
                    SimScalar::from_raw(along(delta.y)?),
                );
            let blocked = self
                .cell_of(p)
                .is_none_or(|c| self.occ2.get(c as usize).copied().unwrap_or(true));
            if blocked {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Stamps the belief's walls and every hard body (prototype `buildMF` stamping).
    fn stamp(&mut self, input: &FieldInput<'_>) -> Result<(), CleanroomMathError> {
        let (nx, ny) = self.size();
        for j in 0..ny {
            for i in 0..nx {
                let Some(k) = self.index(i, j) else {
                    continue;
                };
                let w = input.belief.sample(self.centre(k));
                self.occ[k as usize] = w < input.clearance - 1;
                self.occ2[k as usize] = w < input.clearance + 6;
                self.work += 1;
            }
        }
        for body in input.hard {
            let reach = body.radius + input.radius - STAMP_SHRINK;
            let sight = reach + SIGHT_PAD;
            let lo = self.cell_xy_unclamped(body.position - SimVec2::new(sight, sight));
            let hi = self.cell_xy_unclamped(body.position + SimVec2::new(sight, sight));
            let reach_sq = mul_toward_zero(reach, reach)?;
            let sight_sq = mul_toward_zero(sight, sight)?;
            for j in lo.1.max(0)..=hi.1.min(ny - 1) {
                for i in lo.0.max(0)..=hi.0.min(nx - 1) {
                    let Some(k) = self.index(i, j) else {
                        continue;
                    };
                    let d = (self.centre(k) - body.position).length_sq();
                    if d < reach_sq {
                        self.occ[k as usize] = true;
                    }
                    if d < sight_sq {
                        self.occ2[k as usize] = true;
                    }
                }
            }
        }
        Ok(())
    }

    /// Lays out standing row `row` behind every target and makes its places the free ones.
    fn add_row(&mut self, row: u8) -> Result<(), CleanroomMathError> {
        self.free.clear();
        let first = self.places.len();
        let diameter = self.radius + self.radius;
        let spacing = diameter - milli(20);
        let behind = mul_toward_zero(SimScalar::from_i32(i32::from(row) - 1), diameter + ROW_GAP)?;
        for r in 0..self.rings.len() {
            let ring = self.rings[r];
            let ring_radius = ring.radius + behind;
            let half = half_width(self.radius, ring_radius)?;
            let count = place_count_of(half);
            for i in 0..count {
                let step = u16::try_from(u32::from(i) * 65_536 / u32::from(count)).unwrap_or(0);
                let angle = SimAngle::from_raw(ring.phase.raw().wrapping_add(step));
                let position = place_position(ring.position, ring_radius, angle)?;
                let Some(cell) = self.cell_of(position) else {
                    continue;
                };
                if self.occ[cell as usize] {
                    continue;
                }
                let crowded = self.places[first..]
                    .iter()
                    .any(|q| shorter_than(q.position - position, spacing));
                if crowded {
                    continue;
                }
                self.free.push(index_u16(self.places.len()));
                self.places.push(Place {
                    target: ring.id,
                    angle,
                    ring_radius,
                    position,
                    row,
                    cell,
                });
            }
        }
        Ok(())
    }

    /// The grid coordinates of `position`, if inside the window.
    fn cell_xy(&self, position: SimVec2) -> Option<(i32, i32)> {
        let (i, j) = self.cell_xy_unclamped(position);
        self.index(i, j).map(|_| (i, j))
    }

    fn cell_xy_unclamped(&self, position: SimVec2) -> (i32, i32) {
        let ox = SimScalar::from_i32(self.window.origin.0);
        let oy = SimScalar::from_i32(self.window.origin.1);
        // floor(4 · d) is the arithmetic shift of the Q32.32 raw value by 30.
        let i = shr_floor((position.x - ox).raw(), 30);
        let j = shr_floor((position.y - oy).raw(), 30);
        (
            i32::try_from(i).unwrap_or(i32::MIN),
            i32::try_from(j).unwrap_or(i32::MIN),
        )
    }

    fn cell_of(&self, position: SimVec2) -> Option<u32> {
        let (i, j) = self.cell_xy_unclamped(position);
        self.index(i, j)
    }

    fn index(&self, i: i32, j: i32) -> Option<u32> {
        let (nx, ny) = self.size();
        (i >= 0 && j >= 0 && i < nx && j < ny)
            .then(|| u32::try_from(j * nx + i).ok())
            .flatten()
    }

    /// The centre of cell `k`, world units.
    fn centre(&self, k: u32) -> SimVec2 {
        let nx = self.window.nx;
        let (i, j) = (k % nx, k / nx);
        let eighth = SimScalar::ONE.raw() / 8;
        let quarter = SimScalar::ONE.raw() / 4;
        let coordinate = |origin: i32, cell: u32| {
            SimScalar::from_raw(
                i64::from(origin) * SimScalar::ONE.raw() + i64::from(cell) * quarter + eighth,
            )
        };
        SimVec2::new(
            coordinate(self.window.origin.0, i),
            coordinate(self.window.origin.1, j),
        )
    }
}

/// The distinct ranks of `targets`, highest first.
fn distinct_ranks(targets: &[FieldTarget]) -> Vec<u32> {
    let mut ranks: Vec<u32> = targets.iter().map(|t| t.rank).collect();
    ranks.sort_unstable_by_key(|&rank| Reverse(rank));
    ranks.dedup();
    ranks
}

/// The highest rank among the targets each seeker scans, or the lowest of all for one that scans
/// none (its target has just left its scan range), ascending id.
fn seeker_ranks(input: &FieldInput<'_>) -> Vec<(EntityId, u32)> {
    let ranks = distinct_ranks(input.targets);
    let lowest = ranks.last().copied().unwrap_or(0);
    let rank_of = |seeker: &Seeker| {
        if ranks.len() < 2 {
            return lowest;
        }
        let scanned = input.targets.iter().filter(|t| {
            let reach = input.scan + t.radius + input.radius;
            length(t.position - seeker.position) <= reach
        });
        scanned.map(|t| t.rank).max().unwrap_or(lowest)
    };
    input.seekers.iter().map(|s| (s.id, rank_of(s))).collect()
}

/// `round(10 · √(di² + dj²))`: the walking distance of a straight hop across the grid.
fn tenths_of_step(di: i32, dj: i32) -> u32 {
    let s = u64::try_from(100 * (di * di + dj * dj)).unwrap_or(0);
    let mut r = 0u64;
    while (r + 1) * (r + 1) <= s {
        r += 1;
    }
    let rounded = if r * r + r < s { r + 1 } else { r };
    u32::try_from(rounded).unwrap_or(u32::MAX)
}

fn index_u16(index: usize) -> u16 {
    u16::try_from(index).unwrap_or(NO_LABEL - 1)
}

/// The ring radius `ρ = R_target + r + ½·range` (CR-§3.2), world units.
#[must_use]
pub fn ring_radius(target_radius: SimScalar, radius: SimScalar, range: SimScalar) -> SimScalar {
    target_radius + radius + SimScalar::from_raw(range.raw() / 2)
}

/// The angular half-width `asin(min(1, (r + pad) / ρ))` of a body of radius `radius` on a ring
/// of radius `ring_radius`: the smallest binary angle whose sine reaches the ratio.
///
/// # Errors
/// [`CleanroomMathError::InvalidRing`] for a ring radius that is not positive.
pub fn half_width(
    radius: SimScalar,
    ring_radius: SimScalar,
) -> Result<SimAngle, CleanroomMathError> {
    if ring_radius <= SimScalar::ZERO {
        return Err(CleanroomMathError::InvalidRing);
    }
    let ratio_raw = (i128::from((radius + PLACE_PAD).raw()) << 32) / i128::from(ring_radius.raw());
    let ratio = SimScalar::from_raw(i64::try_from(ratio_raw.min(1 << 32)).unwrap_or(1 << 32));
    let (mut lo, mut hi) = (0u16, SimAngle::DEG_90.raw());
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if SimAngle::from_raw(mid).sin() >= ratio {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    Ok(SimAngle::from_raw(lo.max(1)))
}

/// `K = max(1, ⌊π / half⌋)` for a half-width in binary units.
fn place_count_of(half: SimAngle) -> u16 {
    (SimAngle::DEG_180.raw() / half.raw().max(1)).max(1)
}

/// The free attack places of `target` (prototype `freePlaces`): evenly spaced ones first, else
/// every gap wide enough for one body packed against its neighbour.
///
/// An anchored attacker keeps a body's centre away by both half-widths; terrain and other hard
/// bodies are sampled for the centre itself ([`static_arcs`]), so they take no half-width on top:
/// in a corridor hardly wider than the body the one place in its middle is a place.
fn free_places(
    input: &FieldInput<'_>,
    target: &FieldTarget,
    ring_radius: SimScalar,
) -> Result<Vec<SimAngle>, CleanroomMathError> {
    let half = half_width(input.radius, ring_radius)?;
    let hw = i32::from(half.raw());
    // The angles a centre may not take, each as its middle and half its width.
    let mut arcs: Vec<(i32, i32)> = input
        .anchored
        .iter()
        .filter(|a| a.target == target.id)
        .map(|a| (i32::from(a.angle.raw()), i32::from(a.half_width.raw()) + hw))
        .collect();
    static_arcs(input, target, ring_radius, &mut arcs)?;
    let free = |c: i32| {
        arcs.iter().all(|&(a, h)| {
            let d = i32::from(SimAngle::from_raw(wrap(a)).diff(SimAngle::from_raw(wrap(c))));
            d.abs() >= h
        })
    };
    let count = place_count_of(half);
    let mut out = Vec::new();
    for i in 0..count {
        let step = i32::try_from(u32::from(i) * 65_536 / u32::from(count)).unwrap_or(0);
        let c = i32::from(target.phase.raw()) + step;
        if free(c) {
            out.push(SimAngle::from_raw(wrap(c)));
        }
    }
    if out.is_empty() {
        pack_gaps(&arcs, 2 * hw + 1, &mut out);
    }
    Ok(out)
}

/// Fills every gap between `arcs` (the angles a centre may not take: middle and half width) with
/// centres `spacing` apart, from the gap's first angle on.
fn pack_gaps(arcs: &[(i32, i32)], spacing: i32, out: &mut Vec<SimAngle>) {
    for (from, to) in open_spans(arcs) {
        let mut c = from;
        while c <= to {
            out.push(SimAngle::from_raw(wrap(c)));
            c += spacing;
        }
    }
}

/// The gaps between `arcs` (the angles a centre may not take: middle and half width), each as its
/// first and its last angle, which may lie past the turn; none when nothing is blocked.
pub(super) fn open_spans(arcs: &[(i32, i32)]) -> Vec<(i32, i32)> {
    const TURN: i32 = 65_536;
    let mut blocked: Vec<(i32, i32)> = arcs
        .iter()
        .map(|&(a, h)| {
            let from = i32::from(wrap(a - h));
            (from, from + 2 * h)
        })
        .collect();
    blocked.sort_unstable();
    let mut spans = Vec::new();
    let (Some(&(first, _)), Some(last)) = (blocked.first(), blocked.iter().map(|b| b.1).max())
    else {
        return spans;
    };
    // An arc that runs past the full turn covers the turn's beginning too.
    let mut covered = last - TURN;
    let ends = std::iter::once((first + TURN, first + TURN));
    for (from, to) in blocked.into_iter().chain(ends) {
        if from > first && covered + 1 < from {
            spans.push((covered + 1, from - 1));
        }
        covered = covered.max(to);
    }
    spans
}

/// Adds the arcs of the ring on which terrain or a hard body not attacking `target` leaves no
/// room for a body's centre (prototype `statics`): 32 samples, each blocking ±π/32.
fn static_arcs(
    input: &FieldInput<'_>,
    target: &FieldTarget,
    ring_radius: SimScalar,
    arcs: &mut Vec<(i32, i32)>,
) -> Result<(), CleanroomMathError> {
    // One more than half the spacing: the angle midway between two blocked samples is blocked.
    let half = i32::try_from(65_536 / (2 * STATIC_SAMPLES) + 1).unwrap_or(0);
    // PERFORMANCE RATIONALE:
    // Why: every target's 32 ring samples were tested against every hard body of the field,
    // one root each, the largest cost of a field build on crowded maps (Amendment 25 (d)).
    // What: a sample lies within `ring_radius` of the target on each axis (`place_position`
    // scales a sine and cosine of magnitude ≤ 1 toward zero), so a body closer to a sample than
    // its bound `b` is within `b + ring_radius` of the target on each axis. Bodies outside that
    // box are dropped once per target, and the remaining tests compare squares
    // ([`shorter_than`]). The set of blocked samples is unchanged by construction (A25-5).
    // Trade-off: one short per-target list allocated per call, and the box argument above must
    // stay true if `place_position` ever changes.
    let near: Vec<(SimVec2, SimScalar)> = input
        .hard
        .iter()
        .filter(|o| o.id != target.id && o.attacking != Some(target.id))
        .map(|o| (o.position, o.radius + input.radius - milli(50)))
        .filter(|&(position, bound)| {
            let reach = bound.saturating_add(ring_radius);
            let offset = position - target.position;
            bound > SimScalar::ZERO && offset.x.abs() < reach && offset.y.abs() < reach
        })
        .collect();
    for i in 0..STATIC_SAMPLES {
        let raw = (32_768 + (2 * i + 1) * (65_536 / (2 * STATIC_SAMPLES))) % 65_536;
        let angle = SimAngle::from_raw(u16::try_from(raw).unwrap_or(0));
        let point = place_position(target.position, ring_radius, angle)?;
        let mut bad = input.walls.sample(point) < input.clearance - 1;
        if !bad {
            bad = near
                .iter()
                .any(|&(position, bound)| shorter_than(position - point, bound));
        }
        if bad {
            arcs.push((i32::from(angle.raw()), half));
        }
    }
    Ok(())
}

/// A binary angle from an unwrapped integer angle.
fn wrap(angle: i32) -> u16 {
    u16::try_from(angle.rem_euclid(65_536)).unwrap_or(0)
}

/// The window round the seekers and targets (prototype `buildMF`), capped at
/// [`MAX_WINDOW_SIDE`] per axis on the targets' side.
fn window_of(input: &FieldInput<'_>) -> Window {
    let seekers = input.seekers.iter().map(|s| s.position);
    let targets = input.targets.iter().map(|t| t.position);
    let all: Vec<SimVec2> = seekers.clone().chain(targets.clone()).collect();
    let axis = |pick: fn(SimVec2) -> SimScalar, size: i32| {
        let floor = |v: SimScalar| i32::try_from(shr_floor(v.raw(), 32)).unwrap_or(0);
        let ceil = |v: SimScalar| {
            let f = floor(v);
            if SimScalar::from_i32(f) == v {
                f
            } else {
                f + 1
            }
        };
        let lo_all = all
            .iter()
            .map(|&p| pick(p))
            .min()
            .unwrap_or(SimScalar::ZERO);
        let hi_all = all
            .iter()
            .map(|&p| pick(p))
            .max()
            .unwrap_or(SimScalar::ZERO);
        let mut lo = (floor(lo_all) - WINDOW_MARGIN).max(0);
        let mut hi = (ceil(hi_all) + WINDOW_MARGIN).min(size);
        if hi - lo > MAX_WINDOW_SIDE {
            let t_lo = input.targets.iter().map(|t| pick(t.position)).min();
            let t_hi = input.targets.iter().map(|t| pick(t.position)).max();
            let mean = |it: &mut dyn Iterator<Item = SimScalar>| {
                let (sum, n) =
                    it.fold((0i128, 0i128), |(s, n), v| (s + i128::from(v.raw()), n + 1));
                sum / n.max(1)
            };
            let s_mean = mean(&mut input.seekers.iter().map(|s| pick(s.position)));
            let t_mean = mean(&mut input.targets.iter().map(|t| pick(t.position)));
            if s_mean < t_mean {
                hi = (ceil(t_hi.unwrap_or(hi_all)) + WINDOW_MARGIN).min(size);
                lo = (hi - MAX_WINDOW_SIDE).max(0);
            } else {
                lo = (floor(t_lo.unwrap_or(lo_all)) - WINDOW_MARGIN).max(0);
                hi = (lo + MAX_WINDOW_SIDE).min(size);
            }
        }
        (lo, (hi - lo).max(0))
    };
    let (x0, w) = axis(|p| p.x, input.map_size.0);
    let (y0, h) = axis(|p| p.y, input.map_size.1);
    let cells = |units: i32| u32::try_from(units * CELLS_PER_UNIT).unwrap_or(0);
    Window {
        origin: (x0, y0),
        nx: cells(w),
        ny: cells(h),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_map::fields::{FineLattice, WallMask};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn at(x: i32, y: i32) -> SimVec2 {
        SimVec2::from_i32(x, y)
    }

    fn open(w: u32, h: u32) -> Result<WallDistanceField, Box<dyn std::error::Error>> {
        let lattice = FineLattice::with_points(4 * w + 1, 4 * h + 1)?;
        Ok(WallDistanceField::build(&WallMask::open(lattice)))
    }

    fn input<'a>(
        seekers: &'a [Seeker],
        targets: &'a [FieldTarget],
        hard: &'a [HardBody],
        walls: &'a WallDistanceField,
    ) -> FieldInput<'a> {
        FieldInput {
            seekers,
            radius: milli(375),
            clearance: 24,
            range: milli(100),
            scan: SimScalar::from_i32(6),
            targets,
            hard,
            anchored: &[],
            belief: walls,
            walls,
            map_size: (64, 40),
        }
    }

    fn target(id: u32, position: SimVec2) -> FieldTarget {
        FieldTarget {
            id: EntityId(id),
            position,
            radius: SimScalar::ONE,
            phase: SimAngle::ZERO,
            rank: 0,
        }
    }

    fn run(field: &mut EngagementField) -> Result<u32, EngagementError> {
        let mut rounds = 0;
        while !field.advance()? {
            rounds += 1;
        }
        Ok(rounds)
    }

    #[test]
    fn the_half_width_is_the_smallest_angle_whose_sine_reaches_the_ratio() -> TestResult {
        for (r, rho) in [(375, 1425), (500, 1550), (1000, 2500), (375, 300)] {
            let half = half_width(milli(r), milli(rho))?;
            let ratio = ((f64::from(r) + 30.0) / f64::from(rho)).min(1.0);
            let float = ratio.asin() / std::f64::consts::TAU * 65_536.0;
            assert!(
                (f64::from(half.raw()) - float).abs() < 3.0,
                "{r}/{rho}: {half:?} vs {float}"
            );
        }
        Ok(())
    }

    #[test]
    fn walking_hops_round_ten_times_the_euclidean_length() {
        assert_eq!(tenths_of_step(0, 0), 0);
        assert_eq!(tenths_of_step(1, 0), 10);
        assert_eq!(tenths_of_step(1, 1), 14);
        assert_eq!(tenths_of_step(4, 4), 57);
        assert_eq!(tenths_of_step(-3, 4), 50);
    }

    #[test]
    fn a_lone_target_offers_evenly_spaced_places_from_its_phase() -> TestResult {
        let walls = open(64, 40)?;
        let seekers = [Seeker {
            id: EntityId(1),
            position: at(20, 20),
        }];
        let targets = [target(9, at(30, 20))];
        let hard = [HardBody {
            id: EntityId(9),
            position: at(30, 20),
            radius: SimScalar::ONE,
            attacking: None,
        }];
        let field = EngagementField::start(&input(&seekers, &targets, &hard, &walls), 0)?;
        let rho = ring_radius(SimScalar::ONE, milli(375), milli(100));
        let count = place_count_of(half_width(milli(375), rho)?);
        assert_eq!(field.places().len(), usize::from(count));
        assert_eq!(field.places()[0].angle, SimAngle::ZERO);
        for place in field.places() {
            let d = length(place.position - at(30, 20));
            assert!((d - rho).abs() < milli(1), "{d:?}");
            assert_eq!(place.row, 0);
        }
        Ok(())
    }

    #[test]
    fn anchored_attackers_leave_only_gaps_packed_against_them() -> TestResult {
        let walls = open(64, 40)?;
        let seekers = [Seeker {
            id: EntityId(1),
            position: at(20, 20),
        }];
        let targets = [target(9, at(30, 20))];
        let rho = ring_radius(SimScalar::ONE, milli(375), milli(100));
        let half = half_width(milli(375), rho)?;
        let count = place_count_of(half);
        // Anchor an attacker half a step off every evenly spaced place: none stays free.
        let anchored: Vec<AnchoredArc> = (0..count)
            .map(|i| AnchoredArc {
                target: EntityId(9),
                angle: SimAngle::from_raw(
                    u16::try_from(u32::from(i) * 65_536 / u32::from(count))
                        .unwrap_or(0)
                        .wrapping_add(half.raw() / 2),
                ),
                half_width: half,
            })
            .collect();
        let mut inp = input(&seekers, &targets, &[], &walls);
        inp.anchored = &anchored;
        let field = EngagementField::start(&inp, 0)?;
        for place in field.places() {
            for arc in &anchored {
                let d = i32::from(arc.angle.diff(place.angle)).abs();
                assert!(d > 2 * i32::from(half.raw()), "{place:?} overlaps {arc:?}");
            }
        }
        Ok(())
    }

    #[test]
    fn gaps_are_packed_from_their_first_angle_and_arcs_past_the_turn_cover_its_beginning() {
        let pack = |arcs: &[(i32, i32)]| {
            let mut out = Vec::new();
            pack_gaps(arcs, 10_000, &mut out);
            out.iter().map(|a| a.raw()).collect::<Vec<u16>>()
        };
        assert_eq!(pack(&[]), [0_u16; 0], "nothing blocked, nothing to pack");
        // One free gap, 20,001 to 39,999, beside an arc that crosses the turn's beginning and one
        // that lies inside another.
        let arcs = [(0, 20_000), (10_000, 500), (50_000, 10_000)];
        assert_eq!(pack(&arcs), [20_001, 30_001]);
        // A narrow gap has one place, a closed ring none.
        assert_eq!(pack(&[(0, 16_000), (32_768, 16_000)]), [48_769, 16_001]);
        assert_eq!(pack(&[(0, 16_384), (32_768, 16_384)]), [0_u16; 0]);
    }

    #[test]
    fn each_place_goes_to_the_nearest_walker_and_the_rest_stand_behind() -> TestResult {
        let walls = open(64, 40)?;
        // Two seekers, one target boxed so that one attack place is open (statics block the rest).
        let seekers = [
            Seeker {
                id: EntityId(1),
                position: at(20, 20),
            },
            Seeker {
                id: EntityId(2),
                position: at(18, 20),
            },
        ];
        let targets = [target(9, at(30, 20))];
        let mut hard = vec![HardBody {
            id: EntityId(9),
            position: at(30, 20),
            radius: SimScalar::ONE,
            attacking: None,
        }];
        // Enemy posts round the ring except on the west side.
        for (k, (x, y)) in [
            (32, 20),
            (31, 22),
            (31, 18),
            (30, 22),
            (30, 18),
            (29, 22),
            (29, 18),
        ]
        .into_iter()
        .enumerate()
        {
            hard.push(HardBody {
                id: EntityId(100 + u32::try_from(k)?),
                position: at(x, y),
                radius: SimScalar::ONE,
                attacking: None,
            });
        }
        let mut field = EngagementField::start(&input(&seekers, &targets, &hard, &walls), 0)?;
        let attack_places = field.places().iter().filter(|p| p.row == 0).count();
        run(&mut field)?;
        assert!(field.is_done());
        let a = field
            .query(EntityId(1), at(20, 20))?
            .ok_or("no answer for 1")?;
        let b = field
            .query(EntityId(2), at(18, 20))?
            .ok_or("no answer for 2")?;
        if attack_places == 1 {
            assert_eq!(a.place.row, 0, "the nearer walker attacks");
            assert!(b.place.row >= 2, "the other stands behind");
        }
        assert!(field.work() > 0);
        Ok(())
    }

    #[test]
    fn one_round_runs_per_advance_and_the_build_ends() -> TestResult {
        let walls = open(64, 40)?;
        let seekers: Vec<Seeker> = (0..40)
            .map(|i: i32| Seeker {
                id: EntityId(i.unsigned_abs()),
                position: at(8 + i % 8, 16 + i / 8),
            })
            .collect();
        let targets = [target(90, at(40, 20))];
        let hard = [HardBody {
            id: EntityId(90),
            position: at(40, 20),
            radius: SimScalar::ONE,
            attacking: None,
        }];
        let mut field = EngagementField::start(&input(&seekers, &targets, &hard, &walls), 5)?;
        assert_eq!(field.started(), 5);
        let rounds = run(&mut field)?;
        // At most three attack rounds and two rounds in each of two standing rows.
        assert!(rounds <= 7, "{rounds}");
        assert!(rounds >= 1);
        assert_eq!(field.rounds.len(), usize::try_from(rounds)?);
        Ok(())
    }

    #[test]
    fn the_window_is_capped_on_the_targets_side() -> TestResult {
        let walls = open(256, 64)?;
        let seekers = [
            Seeker {
                id: EntityId(1),
                position: at(10, 20),
            },
            Seeker {
                id: EntityId(2),
                position: at(150, 20),
            },
        ];
        let targets = [target(9, at(200, 20))];
        let mut inp = input(&seekers, &targets, &[], &walls);
        inp.map_size = (256, 64);
        let field = EngagementField::start(&inp, 0)?;
        let w = field.window();
        assert_eq!(w.nx, u32::try_from(MAX_WINDOW_SIDE * CELLS_PER_UNIT)?);
        assert!(w.origin.0 + MAX_WINDOW_SIDE >= 205, "{w:?}");
        // The far seeker stands outside the window and never gets a place this build.
        let mut field = field;
        run(&mut field)?;
        assert!(!field.has_ticket(EntityId(1)));
        Ok(())
    }

    #[test]
    fn the_worst_tick_of_a_build_is_bounded_by_the_window_cap() -> TestResult {
        // The densest case the cap allows: a full 64 × 64 window, many seekers and targets.
        let walls = open(64, 64)?;
        let seekers: Vec<Seeker> = (0..200)
            .map(|i: i32| Seeker {
                id: EntityId(i.unsigned_abs()),
                position: at(2 + i % 20, 2 + i / 20),
            })
            .collect();
        let targets: Vec<FieldTarget> = (0..8)
            .map(|i: i32| {
                target(
                    1000 + i.unsigned_abs(),
                    at(40 + 2 * (i % 4), 40 + 4 * (i / 4)),
                )
            })
            .collect();
        let hard: Vec<HardBody> = targets
            .iter()
            .map(|t| HardBody {
                id: t.id,
                position: t.position,
                radius: t.radius,
                attacking: None,
            })
            .collect();
        let mut inp = input(&seekers, &targets, &hard, &walls);
        inp.map_size = (64, 64);
        let mut field = EngagementField::start(&inp, 0)?;
        let cap = u64::try_from(MAX_WINDOW_SIDE * CELLS_PER_UNIT)?.pow(2);
        let mut before = field.work();
        assert!(before <= cap, "stamping {before} > {cap}");
        loop {
            let done = field.advance()?;
            let tick = field.work() - before;
            assert!(tick <= cap, "one tick settled {tick} > {cap}");
            before = field.work();
            if done {
                break;
            }
        }
        Ok(())
    }

    #[test]
    fn a_field_reports_moved_and_gone_targets() -> TestResult {
        let walls = open(64, 40)?;
        let seekers = [Seeker {
            id: EntityId(1),
            position: at(20, 20),
        }];
        let targets = [target(9, at(30, 20))];
        let field = EngagementField::start(&input(&seekers, &targets, &[], &walls), 0)?;
        assert!(!field.targets_moved(|_| Some(at(30, 20))));
        assert!(!field.targets_moved(|_| Some(at(30, 20) + SimVec2::new(milli(100), milli(100)))));
        assert!(field.targets_moved(|_| Some(at(30, 20) + SimVec2::new(milli(200), milli(100)))));
        assert!(field.targets_moved(|_| None));
        Ok(())
    }

    #[test]
    fn a_walker_behind_a_wall_of_bodies_descends_round_it() -> TestResult {
        let walls = open(64, 40)?;
        let seekers = [Seeker {
            id: EntityId(1),
            position: at(20, 20),
        }];
        let targets = [target(9, at(30, 20))];
        let mut hard = vec![HardBody {
            id: EntityId(9),
            position: at(30, 20),
            radius: SimScalar::ONE,
            attacking: None,
        }];
        for y in 18..=22 {
            hard.push(HardBody {
                id: EntityId(200 + u32::try_from(y)?),
                position: at(24, y),
                radius: SimScalar::ONE,
                attacking: None,
            });
        }
        let mut field = EngagementField::start(&input(&seekers, &targets, &hard, &walls), 0)?;
        run(&mut field)?;
        let answer = field.query(EntityId(1), at(20, 20))?.ok_or("no answer")?;
        assert!(!answer.direct);
        assert!(answer.distance > SimScalar::from_i32(10));
        assert!(field.occupied(at(24, 20)));
        assert!(!field.occupied(at(20, 20)));
        Ok(())
    }
}
