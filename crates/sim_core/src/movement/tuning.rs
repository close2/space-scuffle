//! Named movement constants: distances in world units, durations in 25 Hz ticks.
//!
//! This module owns every tuning value of arrival, steering, contact and stall detection, so a
//! rule reads by name at its use and is changed in one place. It holds no logic beyond the exact
//! rational constructor below.
//!
//! # Invariants
//! - Values are exact Q32.32 rationals fixed at compile time. Nothing here goes through a float,
//!   so the tick loop cannot pick up platform-dependent rounding from these constants.

use sim_types::{SimScalar, TICKS_PER_SECOND};

/// Exact `numerator / denominator` in Q32.32, rounded toward zero.
const fn ratio(numerator: i64, denominator: i64) -> SimScalar {
    SimScalar::from_raw((numerator << 32) / denominator)
}

/// Extra reach beyond touching at which a blocker starts to steer a unit.
pub(crate) const STEERING_LOOKAHEAD: SimScalar = ratio(35, 100);
/// Half-width added to the unit's corridor when deciding whether a blocker lies in its path.
pub(crate) const STEERING_CORRIDOR_MARGIN: SimScalar = ratio(5, 100);
/// Extra reach beyond touching at which a co-moving neighbour separates a unit.
pub(crate) const FLOCK_SHELL: SimScalar = ratio(8, 100);
/// Minimum cosine between a unit's heading and a neighbour's velocity to call them co-moving.
/// About 60 degrees: a unit crossing or opposing this one is an obstacle, not a flockmate.
pub(crate) const COMOVING_MIN_COSINE: SimScalar = ratio(1, 2);
/// Sideways steering weight applied by a touching flockmate.
pub(crate) const FLOCK_WEIGHT_TOUCHING: SimScalar = ratio(25, 100);
/// Sideways steering weight applied by a deeply overlapping flockmate.
pub(crate) const FLOCK_WEIGHT_OVERLAPPING: SimScalar = ratio(35, 100);
/// Sideways steering weight applied by an obstacle, about 40 degrees of deflection.
pub(crate) const OBSTACLE_WEIGHT: SimScalar = ratio(85, 100);
/// Fraction of touching distance below which a neighbour exerts its full weight.
pub(crate) const EMERGENCY_SEPARATION: SimScalar = ratio(85, 100);

/// How far from its witness's centre, beyond touching, a unit still counts as stopped by it.
pub(crate) const ARRIVAL_TOUCH_MARGIN: SimScalar = ratio(15, 100);
/// How far from the destination, beyond touching, a settled unit may stand and still stop others.
pub(crate) const ARRIVAL_WITNESS_REACH: SimScalar = ratio(3, 2);

/// Share of its step below which a unit blocked by bodies that will not yield waits instead of
/// moving: one eighth (plan `2026-11-09-friendly-blocking` D-1.3). A named tuning value of our own,
/// not a sourced one (U-23).
pub(crate) const WAIT_THRESHOLD: SimScalar = ratio(1, 8);

/// Displacement per tick, in world units, up to which a body counts as standing for walls and the
/// surround walk: contact nudges a waiting body in a crowd by a few thousandths, while a walking
/// one moves by its step, a tenth or more (plan `2026-11-09-friendly-blocking` Amendment 4). A
/// named tuning value of our own, not a sourced one (U-23).
pub(crate) const STANDING_DRIFT: SimScalar = ratio(1, 64);

/// Ticks a surround walk's side must stay closed before the unit tries the other side, the
/// repath cooldown (plan `2026-11-09-friendly-blocking` D-2.4). A named tuning value of our own,
/// not a sourced one (U-23).
pub(crate) const FLANK_REVERSE_TICKS: u16 = 12;

/// Route length a unit must gain to count as progress.
pub(crate) const STALL_PROGRESS: SimScalar = ratio(1, 10);
/// Ticks without progress before a unit rebuilds its route, one second.
pub(crate) const STALL_REPATH_TICKS: u16 = TICKS_PER_SECOND;
/// Ticks without progress before a unit gives its order up, ten seconds.
pub(crate) const STALL_ABANDON_TICKS: u16 = 10 * TICKS_PER_SECOND;
/// Distance from the destination inside which a stalled unit on its last leg counts as arrived.
pub(crate) const STALL_ARRIVAL_REACH: SimScalar = SimScalar::from_raw(3 << 32);

/// Ticks a unit waits between route searches, half a second.
pub(crate) const REPATH_COOLDOWN_TICKS: u16 = 12;
/// A long route is re-checked this many ticks apart, spread across units by entity ID.
pub(crate) const ROUTE_CHECK_PERIOD: u32 = 8;
/// Distance a chased target may move from a route's end before the route is rebuilt.
pub(crate) const PURSUIT_ROUTE_DRIFT: SimScalar = SimScalar::from_raw(2 << 32);
/// Ticks a unit ignores a target it gave up on, two seconds.
pub(crate) const ABANDONED_TARGET_TICKS: u16 = 2 * TICKS_PER_SECOND;

/// Waypoints are dropped once a unit is this far from them, beyond two of its radii, provided the
/// next waypoint is already in clear view: another unit may be parked on the waypoint.
pub(crate) const WAYPOINT_HANDOFF_MARGIN: SimScalar = ratio(1, 10);
/// A route's first waypoint within this distance of the unit is its own start point.
pub(crate) const ROUTE_START_TOLERANCE: SimScalar = ratio(1, 5);
/// How far ahead the terrain guard looks along a leg after local steering deflects a unit.
pub(crate) const TERRAIN_GUARD_HORIZON: SimScalar = SimScalar::from_raw(2 << 32);

/// Share of a dynamic pair's overlap resolved per tick, closing overlaps over about three ticks.
pub const PUSH_RELAXATION: SimScalar = ratio(35, 100);
/// Sideways share of the direction a unit slides along an immovable friendly body.
pub(crate) const FIXED_BODY_TANGENT_WEIGHT: SimScalar = ratio(85, 100);
/// Share of effective speed that friendly pushes may add per tick.
pub(crate) const SOFT_PUSH_SPEED_SHARE: SimScalar = ratio(65, 100);
/// Floor on the friendly push per tick, so very slow units still separate.
pub(crate) const SOFT_PUSH_FLOOR: SimScalar = ratio(15, 1000);

/// Rounding allowance of the wall contact rule, in world units (2⁻²⁰): a move whose end is at most
/// this much nearer a wall than its start is not deepening (plan `2026-11-11-contact-and-missiles`
/// D-2). It absorbs the rounding of the contact point and of the projection.
pub(crate) const WALL_CONTACT_TOLERANCE: SimScalar = SimScalar::from_raw(1 << 12);
/// Projections at most per settled move: one per wall pressing at a concave corner, plus one.
pub(crate) const WALL_CONTACT_PASSES: usize = 3;
/// Slack of steering's disc probe, in world units (2⁻¹⁴, four units of the mesh predicate's Q16
/// lattice): a body touching a wall is probed at its clearance less this much, so the
/// predicate's rounding of the point down and of the radius up to that lattice cannot refuse a
/// step along the wall (plan `2026-11-11-contact-and-missiles` D-3, R-3).
pub(crate) const WALL_PROBE_SLACK: SimScalar = SimScalar::from_raw(1 << 18);

// --- Unified SC2 Horizon (`MovementPipeline::Horizon`, plan `2026-11-28-unified-crowd-horizon`) ---

/// Signed binary-angle deadzone (`~4.3°`) within which `side_pref` decays instead of latching.
pub(crate) const HORIZON_SIDE_TURN_DEADZONE: u16 = 780;
/// Full Q10 commitment magnitude of `MovementMemory::side_pref`.
pub(crate) const HORIZON_SIDE_MAX: i16 = 1_024;
/// Q10 magnitude (`512`) of `MovementMemory::side_pref` from which a walker's side counts as
/// committed (plan `2026-11-28-unified-crowd-horizon` `D-B304`, §26.4): `update_side_pref` moves
/// the preference halfway to [`HORIZON_SIDE_MAX`] on every turn past its dead zone, so this is what
/// one turn from neutral gives; a walker is committed once it has turned that way at least once
/// since its preference last decayed. Half of an existing constant by the update rule's own
/// midpoint; nothing is fitted.
pub(crate) const HORIZON_SIDE_COMMITTED: i16 = HORIZON_SIDE_MAX / 2;
/// Q10 binary-angle hysteresis weight per unit of `side_pref` (`30°` at full `1024` commitment).
pub(crate) const HORIZON_SIDE_HYST_WEIGHT: i32 = 5_460;
/// Numerator of the per-tick `MovementMemory::side_pref` decay (`4 / 5`).
pub(crate) const HORIZON_SIDE_DECAY_NUM: i16 = 4;
/// Denominator of the per-tick `MovementMemory::side_pref` decay (`4 / 5`).
pub(crate) const HORIZON_SIDE_DECAY_DEN: i16 = 5;
/// Numerator of the fraction (`7 / 20`) of a narrow free arc's span allowed as endpoint margin.
pub(crate) const HORIZON_ARC_MARGIN_NUM: u32 = 7;
/// Denominator of the fraction (`7 / 20`) of a narrow free arc's span allowed as endpoint margin.
pub(crate) const HORIZON_ARC_MARGIN_DEN: u32 = 20;

/// Maximum angular clearance margin (`~2.87°`) kept from blocked horizon shadow endpoints.
pub(crate) const HORIZON_CLEARANCE_MARGIN: u16 = 522;
/// Maximum deflection (`~160°`) accepted by local polar-horizon steering: admits wide `90°–155°`
/// wraps round multi-unit `HoldPosition` barriers and firing ranks while rejecting `~180°`
/// pure-backward corridor dead-ends (`E2-T5`).
/// An unengaged attack-mover blocked by allies takes it only when the hard shadows alone (walls,
/// enemies, ground-holders, higher-priority allies) close every bearing within
/// [`HORIZON_HALF_PLANE_TURN`] (closure attribution, plan `2026-11-28-unified-crowd-horizon`
/// `D-H7s`).
pub(crate) const HORIZON_MAX_TURN: u16 = 29_127;
/// Turn limit (`16_907`, `~92.87°`) for an unengaged attack-mover (`AttackMove`, Scan Move) whose
/// forward half-plane only allies close (plan `2026-11-28-unified-crowd-horizon` `D-H7s′`,
/// Amendment 16 §20.7): one body's shadow is at most [`HORIZON_BODY_MAX_HALF`] (`±90°`, a
/// touching body); a shadow's interval includes its ends, so the first free bearing beside it
/// lies one binary-angle unit past its edge; and the step keeps [`HORIZON_CLEARANCE_MARGIN`] from
/// every shadow edge. The sum of the three is the smallest limit under which one ally, however
/// close and wherever it stands (centred exactly on the bearing included), leaves the tangent
/// beside it free, and the largest under which no step loses more than `sin 2.87° ≈ 5 %` of its
/// length to the goal. Only a pocket of several allies can close the half-plane; the walker then
/// waits behind them. The `1` is the interval convention's inclusive edge and the other addends
/// are existing constants; nothing is fitted.
pub(crate) const HORIZON_HALF_PLANE_TURN: u16 =
    HORIZON_BODY_MAX_HALF + 1 + HORIZON_CLEARANCE_MARGIN;
/// Maximum span (`13 / 4 = 3.25` world units) of the bounding box of the targets nearby engaged
/// allies fire at, below which they count as focusing one point or cluster rather than trading
/// along a battle line: about two large bodies side by side (two ultralisk-class diameters with
/// a ring margin), so a cluster of at most a few touching targets qualifies and a line does not.
/// Examples: `S01`/`S02` (focus) against battle 31 (a line).
pub(crate) const HORIZON_CONCAVE_FOCUS_SPAN: SimScalar = ratio(13, 4);
/// Open-field clearance (`5` world units) around an unengaged `AttackMove` walker required before it
/// steers towards a nearby engaged squadmate's target cluster: where terrain is nearer, the walker
/// is in a corridor or on a ramp and its only way in is its own approach axis, so the assist (a
/// sideways goal) is not taken. Five units exceeds a corridor's half-width plus a weapon's reach.
/// Examples: `deep-queue` queues and battle 40's ramp crest (`WP9`).
pub(crate) const HORIZON_ASSIST_CLEAR_MARGIN: SimScalar = ratio(5, 1);
/// Forward shell (`3 / 20 = 0.15` world units) beyond touching within which a rear `AttackMove`
/// walker blocked by its own firing line waits cleanly behind Rank 1/2 (`WP9`).
pub(crate) const HORIZON_FIRING_LINE_WAIT_SHELL: SimScalar = ratio(3, 20);
/// Heading-change knee (`~80°`) from previous tick's achieved step above which `horizon_step`
/// penalizes sharp lateral side flips across V-pockets (`T1`).
pub(crate) const HORIZON_CONTINUITY_KNEE: u16 = 14_564;
/// Q10 binary-angle cost multiplier (`2x`) per binary unit above [`HORIZON_CONTINUITY_KNEE`].
pub(crate) const HORIZON_CONTINUITY_WEIGHT: i32 = 2_048;
/// Snap-back angle (`~95°`, leaving `25°` margin inside `M1`'s `120°` cone) from previous tick's
/// velocity above which a continuing pursuit/open order settles for one tick (`T1`).
pub(crate) const HORIZON_REVERSE_SETTLE_ANGLE: u16 = 17_292;
/// Relaxed snap-back angle (`~113° < 120°`) when a non-pursuit march actively rounds a blocking
/// terrain wall corner (`wall_contact_tests`).
pub(crate) const HORIZON_WALL_CORNER_SETTLE_ANGLE: u16 = 20_570;
/// Maximum angular offset (`~32°`) within which an unobstructed non-pursuit march eases back onto
/// `desired_angle` after a neighbour contact deflection instead of snapping in one tick.
pub(crate) const HORIZON_MARCH_RECOVERY_MAX_DIFF: u16 = 5_825;
/// Per-tick angular recovery step (`~7.14° < 8°`) when easing back onto `desired_angle` on march.
pub(crate) const HORIZON_MARCH_RECOVERY_RATE: u16 = 1_300;
/// Maximum half-angle (`~86.8°`) of a single wall contact shadow on `S^1`.
pub(crate) const HORIZON_WALL_MAX_HALF: u16 = 15_800;
/// Minimum wall edge length, in world units, subdivided into interior horizon shadow samples.
pub(crate) const HORIZON_WALL_SUBDIV_MIN_LEN: SimScalar = ratio(9, 20);
/// Minimum reachable wall span, in world units, subdivided into interior horizon shadow samples.
pub(crate) const HORIZON_WALL_SUBDIV_MIN_SPAN: SimScalar = ratio(1, 5);
/// Interior sample subdivisions along a nearby blocking wall segment.
pub(crate) const HORIZON_WALL_SUBDIV_STEPS: i32 = 8;

/// Close pursuit target exemption shell beyond `r_a + r_b`, in world units.
pub(crate) const HORIZON_CLOSE_TARGET_SHELL: SimScalar = ratio(3, 4);
/// Heavy-mover forward parting shell factor (`23 / 20 = 1.15`).
pub(crate) const HORIZON_HEAVY_SHELL_FACTOR: SimScalar = ratio(23, 20);
/// Reduced shadow radius factor (`11 / 20 = 0.55`) for `D-δ` allies engaged on the same target.
pub(crate) const HORIZON_SAME_TARGET_NUDGE_FACTOR: SimScalar = ratio(11, 20);
/// Small clearance pad added to body shadow radii, in world units (`1 / 200 = 0.005`).
pub(crate) const HORIZON_BODY_SHADOW_PAD: SimScalar = ratio(1, 200);
/// Maximum half-angle (`90°`) of a single unpushable body shadow on `S^1`.
pub(crate) const HORIZON_BODY_MAX_HALF: u16 = 16_384;
/// Half-cone (`~30°`) within which a yielding `idle` friend directly ahead occludes a farther
/// stationary body (`E2-T5` open-field press).
pub(crate) const HORIZON_IDLE_OCCLUDER_CONE: u16 = 5_461;
/// Maximum half-angle (`~70°`) of the deflection shadow round a lone idle ally: below `90°`, so the
/// walker is turned aside but never back, and wide enough to clear the ally's disc at the shell's
/// near edge. The built value adopted by Amendment 7 `WP17` item 3 (the plan said `30°`).
pub(crate) const HORIZON_IDLE_PART_MAX_HALF: u16 = 12_743;
/// Distance shell (`2` world units) beyond `r_a + r_b` within which a lone open-terrain `idle` ally
/// turns approaching walkers aside: about one step-to-stop of a walker at top speed plus a body,
/// so the walker turns before it would press the ally. Built value adopted by Amendment 7 `WP17`
/// item 3 (the plan said `1.5`). Example: battle 38b's idle caster (`WP9`).
pub(crate) const HORIZON_IDLE_PART_SHELL: SimScalar = ratio(2, 1);
/// Wall clearance margin (`3 / 2 = 1.5` world units) required around an `idle` ally before casting
/// a lone-idle deflection shadow, suppressing it in corridors and chokes (`E2-T5`, `S10`).
pub(crate) const HORIZON_IDLE_CLEAR_MARGIN: SimScalar = ratio(3, 2);
/// Forward reach (`5 / 2 = 2.5` world units) ahead of an `idle` ally within which an enemy or
/// holding/immobile body suppresses lone-idle deflection (`E2-T5`).
pub(crate) const HORIZON_IDLE_BACKSTOP_REACH: SimScalar = ratio(5, 2);
/// Neighbour gap (`1 / 2 = 0.5` world units) distinguishing a lone `idle` ally from a multi-unit
/// `idle` cluster (`S06`).
pub(crate) const HORIZON_IDLE_CLUSTER_GAP: SimScalar = ratio(1, 2);

/// Minimum fraction (`1 / 5`) of top speed for a peer to count as actively moving in horizon scans.
pub(crate) const HORIZON_MOVING_PEER_SPEED_FRAC: SimScalar = ratio(1, 5);
/// Heading cosine above which a moving ally is co-moving (`7 / 20 = 0.35`).
pub(crate) const HORIZON_COMOVING_COS: SimScalar = ratio(7, 20);
/// Heading cosine below which a moving ally is oncoming or crossing (`3 / 20 = 0.15`).
pub(crate) const HORIZON_ONCOMING_COS: SimScalar = ratio(3, 20);
/// Distance multiple of `r_a + r_b` (`16 / 5 = 3.2`) within which oncoming rotary shadows apply.
pub(crate) const HORIZON_ONCOMING_DIST_FACTOR: SimScalar = ratio(16, 5);
/// Forward cone (`~56°`) within which oncoming peers cast rotary counterflow shadows.
pub(crate) const HORIZON_ONCOMING_CONE: u16 = 10_200;
/// Effective radius scale (`17 / 20 = 0.85`) for oncoming rotary counterflow shadows.
pub(crate) const HORIZON_ROTARY_RADIUS_FACTOR: SimScalar = ratio(17, 20);
/// Maximum half-angle (`~75.6°`) of an oncoming rotary shadow.
pub(crate) const HORIZON_ROTARY_MAX_HALF: u16 = 13_762;
/// Numerator (`7`) of the clockwise rotary shadow shift (`7 / 20`).
pub(crate) const HORIZON_ROTARY_SHIFT_NUM: u16 = 7;
/// Denominator (`20`) of the clockwise rotary shadow shift (`7 / 20`).
pub(crate) const HORIZON_ROTARY_SHIFT_DEN: u16 = 20;
/// Numerator (`3`) of the oncoming rotary shadow half-width scale (`3 / 4`).
pub(crate) const HORIZON_ROTARY_HALF_NUM: u16 = 3;
/// Denominator (`4`) of the oncoming rotary shadow half-width scale (`3 / 4`).
pub(crate) const HORIZON_ROTARY_HALF_DEN: u16 = 4;
/// Clockwise Q10 binary-angle cost bonus (`-10.3°`) encouraging right-hand counterflow lanes.
pub(crate) const HORIZON_RIGHT_HAND_BIAS: i32 = -1_872 * 1_024;
/// Forward cone (`~12°`) of the overlapping co-moving pursuit bumper (`< 22.5°` so radial 16-unit
/// ambush rings `S22` are never deflected).
pub(crate) const HORIZON_BUMPER_CONE: u16 = 2_184;
/// Effective radius scale (`4 / 5 = 0.80`) of the overlapping co-moving pursuit bumper.
pub(crate) const HORIZON_BUMPER_RADIUS_FACTOR: SimScalar = ratio(4, 5);
/// Maximum half-angle (`~20°`) of the overlapping co-moving pursuit bumper.
pub(crate) const HORIZON_BUMPER_MAX_HALF: u16 = 3_640;
/// Distance shell (`11 / 20 = 0.55`) around slow pursuing peers while wrapping a ring.
pub(crate) const HORIZON_SLOW_PEER_SHELL: SimScalar = ratio(11, 20);
/// Effective radius scale (`19 / 25 = 0.76`) for slow pursuing peers while wrapping a ring.
pub(crate) const HORIZON_SLOW_PEER_RADIUS_FACTOR: SimScalar = ratio(19, 25);
/// Maximum half-angle (`~76.9°`) of a slow pursuing peer shadow.
pub(crate) const HORIZON_SLOW_PEER_MAX_HALF: u16 = 14_000;

/// Ticks of top speed (`18` ticks = `0.72` s) used for wall horizon lookahead.
pub(crate) const HORIZON_WALL_SPEED_TICKS: SimScalar = SimScalar::from_raw(18 << 32);
/// Radius multiple (`7 / 2 = 3.5`) floor for wall horizon lookahead.
pub(crate) const HORIZON_WALL_RADIUS_FACTOR: SimScalar = ratio(7, 2);
/// Absolute floor (`17 / 10 = 1.7` world units) for wall horizon lookahead.
pub(crate) const HORIZON_WALL_MIN_LOOKAHEAD: SimScalar = ratio(17, 10);
/// Minimum body horizon lookahead (`18 / 5 = 3.6` world units).
pub(crate) const HORIZON_BODY_MIN_LOOKAHEAD: SimScalar = ratio(18, 5);
/// Overshoot slack (`1 / 4 = 0.25` world units) added to `gap` when capping horizon lookahead.
pub(crate) const HORIZON_GAP_OVERSHOOT: SimScalar = ratio(1, 4);
/// Step throttle (`9 / 50 = 0.18`) when 360° boxed or blocked across the forward hemisphere.
pub(crate) const HORIZON_BOXED_THROTTLE: SimScalar = ratio(9, 50);
/// Turn-angle speed drop numerator (`9 / 25 = 0.36` over `180°`).
pub(crate) const HORIZON_TURN_DROP_NUM: SimScalar = SimScalar::from_raw(9 << 32);
/// Turn-angle speed drop denominator (`25 * 32_768`).
pub(crate) const HORIZON_TURN_DROP_DEN: SimScalar = SimScalar::from_raw((25 * 32_768) << 32);
/// Minimum turn-angle speed factor (`11 / 20 = 0.55`).
pub(crate) const HORIZON_TURN_MIN_SCALE: SimScalar = ratio(11, 20);
/// Radius multiplier (`4`) of the melee tangential-nudge reach cutoff (`4 * radius + 2`).
pub(crate) const HORIZON_MELEE_NUDGE_RADIUS_FACTOR: SimScalar = SimScalar::from_raw(4 << 32);
/// Additive slack (`2` world units) of the melee tangential-nudge reach cutoff (`4 * radius + 2`).
pub(crate) const HORIZON_MELEE_NUDGE_MAX_SLACK: SimScalar = SimScalar::from_raw(2 << 32);

/// Maximum visible enemy candidates evaluated per `AttackOrigin::Acquired` tick (`frontier.rs`).
pub(crate) const FRONTIER_MAX_CANDIDATES: usize = 8;
/// Open-ring binary units below which pocket-occlusion penalty ramps up (`~22%` of `65_536`).
pub(crate) const FRONTIER_POCKET_OPEN_UNITS: u32 = 14_418;
/// Evenly spaced lattice samples (`(s + ½) · 15°`) that classify a ground engagement ring's
/// terrain as fitting or failing; the boundaries between them are located to one binary angle
/// unit (`frontier/terrain.rs`, plan `2026-11-28-unified-crowd-horizon` Amendment 8, `D-H7f`).
pub(crate) const FRONTIER_TERRAIN_SAMPLES: u32 = 24;
/// Engagement-band threshold (`5 / 4 = 1.25`) separating tight melee margin from ranged margin.
pub(crate) const FRONTIER_RANGED_BAND_CUTOFF: SimScalar = ratio(5, 4);
/// Ranged engagement-ring safety margin inside `band.max` (`1 / 50 = 0.02`).
pub(crate) const FRONTIER_RANGED_RING_MARGIN: SimScalar = ratio(1, 50);
/// Melee engagement-ring safety margin inside `band.max` (`3 / 50 = 0.06`).
pub(crate) const FRONTIER_MELEE_RING_MARGIN: SimScalar = ratio(3, 50);
/// Minimum clearance above ` band.min ` (`1 / 25 = 0.04`).
pub(crate) const FRONTIER_MIN_RANGE_MARGIN: SimScalar = ratio(1, 25);
/// Weapon reach cutoff (`11 / 20 = 0.55` world units) classifying a pursuit as melee.
pub(crate) const FRONTIER_MELEE_REACH_CUTOFF: SimScalar = ratio(11, 20);
/// Target velocity floor (`1 / 50 = 0.02` world units/tick) below which lead prediction is skipped.
pub(crate) const FRONTIER_LEAD_DRIFT_FLOOR: SimScalar = ratio(1, 50);
/// Maximum raw pursuit lead horizon (`9` ticks) before damping.
pub(crate) const FRONTIER_LEAD_MAX_TICKS: SimScalar = SimScalar::from_raw(9 << 32);
/// Lead damping factor (`13 / 20 = 0.65`) preventing overshoot when target turns.
pub(crate) const FRONTIER_LEAD_DAMPING: SimScalar = ratio(13, 20);
/// Radial slack (`2 / 25 = 0.08`) for ahead-tie ordering on an engagement ring.
pub(crate) const FRONTIER_AHEAD_SLACK: SimScalar = ratio(2, 25);
/// Outer melee ring shadow cutoff (`41 / 50 = 0.82`) of `r_actor + r_other` (`S22`).
pub(crate) const FRONTIER_MELEE_OUTER_FACTOR: SimScalar = ratio(41, 50);
/// Outer ranged ring shadow margin (`7 / 20 = 0.35` world units) beyond `r_actor + r_other`.
pub(crate) const FRONTIER_RANGED_OUTER_MARGIN: SimScalar = ratio(7, 20);
/// Inner ring shadow cutoff (`3 / 5 = 0.60` world units) inside `r_eng`.
pub(crate) const FRONTIER_INNER_RING_CUTOFF: SimScalar = ratio(3, 5);
/// Melee `D-δ` sliding ring chord factor (`29 / 50 = 0.58` of `r_actor + r_other`) on medium/large
/// targets (`r_eng >= (4 / 3) * (r_actor + r_other)`), matching surround capacity (`S22`).
pub(crate) const FRONTIER_MELEE_PACK_FACTOR: SimScalar = ratio(29, 50);
/// Minimum `r_eng / (r_actor + r_other)` ratio (`4 / 3`) for sliding melee chord packing; smaller
/// single-unit rings (`r_eng < (4 / 3) * r_sum`) use `1.0 * r_sum` so 8 discs do not form a
/// self-wedging octagon arch outside `band.max`.
pub(crate) const FRONTIER_MELEE_SLIDE_RING_RATIO: SimScalar = ratio(4, 3);
/// Endpoint margin (`260` binary units, `~1.4°`) inside free engagement-ring arcs.
pub(crate) const FRONTIER_ARC_ENDPOINT_MARGIN: u32 = 260;
/// Standby ring extra offset (`1 / 2 = 0.5` world units) beyond `r_eng + 2 * r_actor`.
pub(crate) const FRONTIER_STANDBY_OFFSET: SimScalar = ratio(1, 2);
/// Penalty (`60` world units) added to full-ring standby evaluations so open targets always win.
pub(crate) const FRONTIER_STANDBY_PENALTY: SimScalar = SimScalar::from_raw(60 << 32);
/// Current-target stickiness bonus (`9 / 20 = 0.45` world units) preventing retarget ping-pong.
pub(crate) const FRONTIER_STICKINESS_BONUS: SimScalar = ratio(9, 20);
/// Kept-slot stickiness bonus (`7 / 10 = 0.70` world units) within [`FRONTIER_KEPT_SLOT_TOL`].
pub(crate) const FRONTIER_KEPT_SLOT_BONUS: SimScalar = ratio(7, 10);
/// Angular tolerance (`3_640` binary units, `~20°`) matching `kept_slot` as ring shadows shift.
pub(crate) const FRONTIER_KEPT_SLOT_TOL: u16 = 3_640;
/// Score penalty (`5 / 2 = 2.5` world units) when a ring candidate reverses previous tick's walk.
pub(crate) const FRONTIER_REVERSE_VEL_PENALTY: SimScalar = ratio(5, 2);
/// Direct-distance weight (`3 / 5 = 0.60`) in frontier candidate scoring.
pub(crate) const FRONTIER_DIRECT_DIST_WEIGHT: SimScalar = ratio(3, 5);
/// Binary-angle-to-radian divisor (`65_536 / (2 * pi) ≈ 10_430`).
pub(crate) const FRONTIER_RAD_DIVISOR: SimScalar = SimScalar::from_raw(10_430 << 32);
/// Terrain-blocked chord penalty (`6` world units) in frontier candidate scoring.
pub(crate) const FRONTIER_TERRAIN_CHORD_PENALTY: SimScalar = SimScalar::from_raw(6 << 32);
/// Pocket-spike occlusion threshold (`26 / 5 = 5.2` world units) on `Acquired` melee targets.
pub(crate) const FRONTIER_POCKET_SPIKE_THRESHOLD: SimScalar = ratio(26, 5);
/// Pocket-spike score penalty (`18` world units) encouraging spillover out of choked pockets.
pub(crate) const FRONTIER_POCKET_SPIKE_PENALTY: SimScalar = SimScalar::from_raw(18 << 32);
/// Chord-corridor half-width factor (`9 / 10 = 0.90`) of `r_actor + r_other`.
pub(crate) const FRONTIER_CHORD_WIDTH_FACTOR: SimScalar = ratio(9, 10);
/// Target-body chord occlusion weight (`13 / 5 = 2.6`).
pub(crate) const FRONTIER_CHORD_TARGET_WEIGHT: SimScalar = ratio(13, 5);
/// Non-target unpushable chord occlusion weight (`11 / 5 = 2.2`).
pub(crate) const FRONTIER_CHORD_BLOCKER_WEIGHT: SimScalar = ratio(11, 5);
/// Base penetration offset (`9 / 20 = 0.45`) in chord occlusion cost.
pub(crate) const FRONTIER_CHORD_BASE_PEN: SimScalar = ratio(9, 20);
/// Minimum turn (`6_900` binary units, `~38°`) before melee outer-skirt tangent aim activates.
pub(crate) const FRONTIER_SKIRT_MIN_TURN: u16 = 6_900;
/// Maximum per-tick angular lead (`10_800` binary units, `~59°`) of melee outer-skirt aim.
pub(crate) const FRONTIER_SKIRT_MAX_STEP: u16 = 10_800;
/// Maximum distance beyond `r_eng` (`16 / 5 = 3.2` world units) for melee outer-skirt aim.
pub(crate) const FRONTIER_SKIRT_MAX_GAP: SimScalar = ratio(16, 5);
/// Outer skirt radius offset factor (`33 / 20 = 1.65`) of `r_actor`.
pub(crate) const FRONTIER_SKIRT_RADIUS_FACTOR: SimScalar = ratio(33, 20);
/// Minimum radial offset (`1 / 20 = 0.05` world units) above `r_eng` for melee outer-skirt aim.
pub(crate) const FRONTIER_SKIRT_MIN_OFFSET: SimScalar = ratio(1, 20);
/// Minimum chord length (`1 / 20 = 0.05` world units) scanned by `chord_occlusion_cost`.
pub(crate) const FRONTIER_MIN_CHORD_LEN: SimScalar = ratio(1, 20);
/// Endpoint trim divisor (`25`, i.e. `4%` at each end) along `[actor_pos, ring_pt]` chords.
pub(crate) const FRONTIER_CHORD_END_MARGIN_DIV: SimScalar = SimScalar::from_raw(25 << 32);
/// Score offset (`50` world units) on out-of-leash direct-bearing standby evaluations.
pub(crate) const FRONTIER_UNLEASHED_STANDBY_PENALTY: SimScalar = SimScalar::from_raw(50 << 32);
/// Numerator (`5`) of the linear pocket-deficit score penalty (`5 * deficit / (2 * open_units)`).
pub(crate) const FRONTIER_POCKET_DEFICIT_NUM: i32 = 5;
/// Denominator factor (`2`) of the linear pocket-deficit score penalty.
pub(crate) const FRONTIER_POCKET_DEFICIT_DEN: i32 = 2;
/// Divisor (`4`) gating velocity-reversal penalty at `1 / 4` step speed and `-1 / 4` alignment.
pub(crate) const FRONTIER_REVERSE_VEL_DIV: SimScalar = SimScalar::from_raw(4 << 32);
/// Divisor (`8_192`) converting Q10 `side_pref * signum(turn)` into `±0.125` world-unit score bias.
pub(crate) const FRONTIER_SIDE_PREF_DIV: SimScalar = SimScalar::from_raw(8_192 << 32);
/// Largest score bonus (`1 / 8` world units) the lateral side preference can give a frontier
/// candidate: [`HORIZON_SIDE_MAX`] (`1_024`) over [`FRONTIER_SIDE_PREF_DIV`] (`8_192`). The
/// spillover search subtracts it from a spillover target's distance term to bound the target's
/// best score from below before evaluating its ring. The arc, pocket, terrain and reversal terms
/// are never negative, and a spillover target is never the current target, so it earns no
/// [`FRONTIER_STICKINESS_BONUS`]. The bound does not subtract [`FRONTIER_KEPT_SLOT_BONUS`], which
/// a spillover target holding the unit's kept slot could also earn (plan
/// `2026-11-28-unified-crowd-horizon` §15.3 records this; the value is unchanged).
pub(crate) const FRONTIER_SPILL_SIDE_BONUS_MAX: SimScalar = ratio(HORIZON_SIDE_MAX as i64, 8_192);

/// Default C-3' adaptive crowd iteration ceiling under `Horizon` when `crowd_iterations == iterations`.
pub(crate) const SOLVER_HORIZON_CROWD_ITERATIONS: u16 = 96;
/// C-3' crowd iteration ceiling when a large (`>= 64`) crowd is already pinched against walls.
pub(crate) const SOLVER_HORIZON_TERRAIN_PINCH_ITERATIONS: u16 = 22;
/// Fewest bodies (`64`) in a solve for the C-3' crowd extension to treat it as possibly
/// terrain-pinched. The pinch cap and its stricter plateau test exist for cost (Amendment 6): each
/// extension iteration is a pass over every pair of the crowd, so only a large crowd makes the
/// extension's iterations expensive; a smaller crowd runs to its own convergence.
pub(crate) const SOLVER_PINCH_MIN_BODIES: usize = 64;
/// Fewest bodies (`4`) a wall or structure must hold (`held_by_terrain`) for a large crowd to
/// count as pinched: one or two bodies brushing a wall do not stop a crowd's pressure, while a
/// crowd that bears on terrain at several contacts can only press them harder, not relax.
pub(crate) const SOLVER_PINCH_MIN_WALL_HELD: usize = 4;
/// Iterations (`1`) a terrain-pinched crowd may run without dropping its summed excess by
/// [`SOLVER_PINCHED_EXCESS_DROP_DIV`]'s share before the extension stops: a crowd the terrain
/// holds does not resume converging, and each further iteration costs a pass over the crowd.
pub(crate) const SOLVER_PINCHED_FLAT_ITERATIONS: u8 = 1;
/// Iterations (`4`) an unpinched crowd may run without a new lowest summed excess before the
/// extension stops: in the averaged Jacobi pass a push takes several iterations to travel
/// through a crowd several bodies deep, so the excess can stall briefly before it falls again.
pub(crate) const SOLVER_CROWD_FLAT_ITERATIONS: u8 = 4;
/// Initial Jacobi iterations applying perpendicular lateral lane-parting impulses.
pub(crate) const SOLVER_LATERAL_PARTING_ITERATIONS: u16 = 6;
/// Heavy-vs-light friendly push shares (`8` vs `92` parts of `100`).
pub(crate) const SOLVER_HEAVY_PUSHER_SHARE: i128 = 8;
/// Yielding share (`92` parts of `100`) of a lower-priority friendly body.
pub(crate) const SOLVER_LIGHT_YIELDER_SHARE: i128 = 92;
/// Yielding share (`98` parts of `100`) of an `idle_standing` ally parted by a moving friend.
pub(crate) const SOLVER_IDLE_YIELDER_SHARE: i128 = 98;
/// Residual share (`2` parts of `100`) kept on a moving friend against an `idle_standing` ally so
/// two crossing movers sandwiching one idle friend still separate cleanly (`cross`).
pub(crate) const SOLVER_MOVER_IDLE_SHARE: i128 = 2;
/// Lateral parting dead-centre tie threshold (`1 / 1000` world units).
pub(crate) const SOLVER_LATERAL_TIE_EPS: SimScalar = ratio(1, 1_000);
/// Unidirectional rear-approach tie-break cone (`1 / 2 = sin(30°)`): a mover approaching an idle
/// ally from behind within `30°` of its own line parts it to the side its id selects, so two
/// columns straddling the ally do not cancel their lateral impulses and push it ahead of them.
/// Example: battle 38b's caster between two marching columns (`WP9`).
pub(crate) const SOLVER_LATERAL_PINCH_CONE: SimScalar = ratio(1, 2);
/// Per-iteration lateral parting impulse cap (`11 / 200 = 0.055` world units).
pub(crate) const SOLVER_LATERAL_IMPULSE_CAP: SimScalar = ratio(11, 200);
/// Lateral parting overlap gain (`19 / 20 = 0.95`).
pub(crate) const SOLVER_LATERAL_OVERLAP_GAIN: SimScalar = ratio(19, 20);
/// Per-iteration body displacement cap (`9 / 20 = 0.45` of collision radius).
pub(crate) const SOLVER_STEP_RADIUS_CAP: SimScalar = ratio(9, 20);
/// Anti-tunneling centre-distance ratio (`7 / 20 = 0.35`) below which Sub-Pass B reads `start`.
pub(crate) const SOLVER_ANTITUNNEL_RATIO: SimScalar = ratio(7, 20);
/// Raw L1 displacement threshold (`~0.001` world units, `2^-10`) below which an `E-2`-shortened
/// walk or Jacobi step marks its body `held_by_enemy` for friendly `A-2` share transfer (`E2-T5`).
pub(crate) const SOLVER_HELD_BY_ENEMY_MAX_L1: i128 = 1_i128 << 22;
/// Minimum raw L1 Jacobi step (`2^-18` world units, inside `WALL_CONTACT_TOLERANCE` and `2500x`
/// smaller than the `1%` dead band) below which a body is treated as settled.
pub(crate) const SOLVER_SETTLED_STEP_MIN_L1: i128 = 1_i128 << 14;
/// Maximum backward speed (`7 / 32 = 0.21875 < 1 / 4` of top speed) allowed on wall-clipped
/// friendly Jacobi steps so wall contact never triggers an `M1` reversal (`>= v / 4`).
pub(crate) const SOLVER_REVERSE_SPEED_CAP: SimScalar = ratio(7, 32);
/// Divisor (`4`) defining `M1`'s `top_speed / 4` active-movement threshold across `Horizon`.
pub(crate) const SOLVER_M1_MIN_SPEED_DIV: SimScalar = SimScalar::from_raw(4 << 32);
/// Slope divisor (`2`) of the `-1 / sqrt(5)` friendly backward-to-lateral velocity cone.
pub(crate) const SOLVER_REVERSE_CONE_SLOPE: SimScalar = SimScalar::from_raw(2 << 32);
/// L1 contraction ratio (`8`) marking a ringed step `pinned` when `bound_friendly_horizon_step`
/// shortens it below `1 / 8` of the unconstrained tangential step.
pub(crate) const SOLVER_RING_PIN_RATIO: i128 = 8;
/// Q32.32 ulp safety slack (`64` raw units = `2^-26` world units) in `resolve_wall_body_pinch`.
pub(crate) const SOLVER_WALL_PINCH_SLACK: SimScalar = SimScalar::from_raw(64);

/// Damped Jacobi numerator of the horizon contact pass. With `c` contacts on a body, its correction
/// is `min(125, d) / d` of its summed push, `d = max(95 c, 100)`: exactly the push for one contact
/// (`100 / 100`), and `125 / (95 c)`, about `1.32 / c`, for two or more, so the corrections of `c`
/// simultaneous contacts sum to a contraction instead of overshooting.
pub(crate) const SOLVER_JACOBI_NUM: i128 = 125;
/// Per-contact term of that damping denominator (see [`SOLVER_JACOBI_NUM`]).
pub(crate) const SOLVER_JACOBI_PER_CONTACT: i128 = 95;
/// Floor of that damping denominator, which makes a single contact's correction exactly its push
/// (see [`SOLVER_JACOBI_NUM`]).
pub(crate) const SOLVER_JACOBI_FLOOR: i128 = 100;
/// A mover slower than its top speed divided by this (a tenth) parts no idle ally aside: it is
/// effectively stopped, and a stopped body pushing allies sideways would only jitter them.
pub(crate) const SOLVER_LATERAL_MIN_SPEED_DIV: i32 = 10;
/// Absolute floor (`1 / 64` world units per tick) of that speed, for movers whose top speed is
/// tiny: below it a step is within the solver's settling noise.
pub(crate) const SOLVER_LATERAL_MIN_SPEED_FLOOR: SimScalar = SimScalar::from_raw(1 << 26);
/// Numerator of the share (`4 / 5`) of `moving_overlap_permille` above which two moving friends'
/// overlap counts as excess for the horizon pass's convergence test: the pass drives such pairs a
/// margin below the tolerated overlap, so they do not hover at the threshold and flip each tick.
pub(crate) const SOLVER_MOVING_EXCESS_SHARE_NUM: i32 = 4;
/// Denominator of that share.
pub(crate) const SOLVER_MOVING_EXCESS_SHARE_DEN: i32 = 5;
/// In a terrain-pinched crowd the pass continues only while the total excess drops by at least
/// the best excess divided by this (`1 / 64`) per iteration: slower progress is a pinch the
/// terrain holds, not one the iterations resolve.
pub(crate) const SOLVER_PINCHED_EXCESS_DROP_DIV: i128 = 64;
/// Top speed (`1 / 8` world units per tick) assumed for a body the movement phase recorded none
/// for; the movement phase records one for every body each tick, so only tests that drive the
/// solver directly read it.
pub(crate) const SOLVER_UNRECORDED_TOP_SPEED: SimScalar = SimScalar::from_raw(1 << 29);
/// How far (`4` world units) beyond the farther of the pursuer's scan range and its current
/// target the spill-over scan reaches: far enough to include the enemies standing round the
/// current target's full ring, the candidates a spill can take (B-192).
pub(crate) const FRONTIER_SPILL_SCAN_MARGIN: SimScalar = SimScalar::from_raw(4 << 32);
/// How far (`3` world units) outside the acquire leash a spill-over candidate's centre may stand:
/// the leash bounds where the chaser goes, a point on the candidate's engagement ring, which lies
/// up to an engagement radius from the centre.
pub(crate) const FRONTIER_SPILL_LEASH_SLACK: SimScalar = SimScalar::from_raw(3 << 32);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::movement::concave::{ArcInterval, FreeArcList};
    use sim_types::SimAngle;

    /// Plan Amendment 16 §20.7 (`D-H7s′`): a touching ally's shadow (half
    /// [`HORIZON_BODY_MAX_HALF`]) centred exactly on the desired bearing leaves
    /// `closest_angle_with_margin` an answer within [`HORIZON_HALF_PLANE_TURN`] and none within one
    /// binary-angle unit less: the limit is exactly the inclusive shadow edge plus the margin.
    #[test]
    fn the_half_plane_turn_is_the_first_bearing_beside_a_touching_ally_on_the_bearing() {
        let desired = SimAngle::from_raw(12_000);
        let shadow = [ArcInterval {
            centre: desired,
            half: HORIZON_BODY_MAX_HALF,
        }];
        let mut scratch = Vec::new();
        let free = FreeArcList::subtract_intervals(&shadow, &mut scratch);
        let pick = |limit: u16| {
            free.closest_angle_with_margin(desired, HORIZON_CLEARANCE_MARGIN, limit, 0, 0, None)
        };
        let answer = pick(HORIZON_HALF_PLANE_TURN);
        assert!(
            answer.is_some_and(|(a, _)| a.diff(desired).unsigned_abs() == HORIZON_HALF_PLANE_TURN),
            "the first admissible bearing lies exactly at the limit: {answer:?}"
        );
        assert_eq!(pick(HORIZON_HALF_PLANE_TURN - 1), None);
    }
}
