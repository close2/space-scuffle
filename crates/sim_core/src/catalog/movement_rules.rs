//! Authored movement rules that belong to no single archetype: `assets/catalog/movement_rules.ron`.
//!
//! The file holds the group-routing tolerance of plan `2026-11-10-group-routing` (D-7, sanctioned
//! deviation S-7), the leash of an automatic chase (5.0.14's `AcquireLeashRadius`, plan
//! `2026-11-18-contour-footprints` Amendment 4, B-142), the follow's resume drift (5.0.14's
//! `FollowRangeSlop`, plan `2026-11-26-follow-order` D-4), the range within which a follower of an
//! enemy it can attack switches to attacking it (5.0.14's `FollowAcquireRange`, the same plan's
//! Amendment 1, B-221) and the contact rules of plan
//! `2026-11-20-contact-solver` (§3.6): which movement pipeline runs, the contact solver's
//! iteration count, its dead band and moving-overlap bound (sanctioned deviation D-α), the side
//! rule's horizon factor, the D-β switch, the crowd extension C-3′ of plan
//! `2026-11-26-friend-crowd-overlap` (`crowd_iterations`, `crowd_depth`), and rule `D-H8`'s
//! open-corner route margin of plan `2026-11-28-unified-crowd-horizon` §24.5
//! (`open_corner_margin_permille`, honoured under the Horizon pipeline only), and the optional
//! `cleanroom` section of plan `2026-12-20-cleanroom-movement` §5.2
//! ([`CleanroomRules`](super::CleanroomRules), required under the `Cleanroom` pipeline). It is
//! parsed into
//! [`MovementRules`], validated, and carried by the [`UnitCatalog`](super::UnitCatalog) the
//! world is built with. Like every catalog it is not hashed; lockstep peers must load equal files.
//!
//! Invariants: a [`MovementRules`] value always has a tolerance in `0..=1000` permille, a leash
//! radius of at least one world unit, a whole follow slop and a whole follow-acquire range of at
//! least zero world units, and
//! [`ContactRules`] with at least one iteration,
//! `0 < dead_band_permille < moving_overlap_permille < 1000`, a horizon factor of at least 1,
//! `iterations ≤ crowd_iterations ≤ 1000`, a crowd depth of at least 1 and an open-corner margin
//! of at most 1000 permille; and its pipeline is `Cleanroom` only if it carries clean-room rules.

use super::cleanroom_rules::{CleanroomRules, CleanroomRulesFile};
use crate::error::{SimCoreError, SimResult};
use serde::{Deserialize, Serialize};
use sim_map::CornerRule;
use sim_types::SimScalar;

/// The largest accepted lane tolerance, in permille (a lane twice as long as the own route).
pub const MAX_LANE_TOLERANCE_PERMILLE: u16 = 1000;

/// 5.0.14's leash of an automatically acquired chase, in world units: `CGame`
/// `AcquireLeashRadius` 21 (core `GameData.xml`:9 at `5444e12f13`). The rules a catalog is built
/// with before `movement_rules.ron` replaces them carry it; the file authors the shipped value.
pub const STARCRAFT_ACQUIRE_LEASH_RADIUS: u16 = 21;

/// 5.0.14's follow slop, in world units: `CAbilMove` `FollowRangeSlop` 1 (core `AbilData.xml`:1371–1377
/// at `5444e12f13`). The rules a catalog is built with before `movement_rules.ron` replaces them
/// carry it; the file authors the shipped value.
pub const STARCRAFT_FOLLOW_RANGE_SLOP: u16 = 1;

/// 5.0.14's follow-acquire range, in world units: `CAbilMove` `FollowAcquireRange` 6 (core
/// `AbilData.xml`:1371–1377 at `5444e12f13`). The rules a catalog is built with before
/// `movement_rules.ron` replaces them carry it; the file authors the shipped value.
pub const STARCRAFT_FOLLOW_ACQUIRE_RANGE: u16 = 6;

/// The largest accepted open-corner margin, in permille of the disc's radius (rule `D-H8`, plan
/// `2026-11-28-unified-crowd-horizon` §24.5): a margin of a whole radius.
pub const MAX_OPEN_CORNER_MARGIN_PERMILLE: u16 = 1000;

/// The most averaged iterations per tick C-3′ may run (plan `2026-11-26-friend-crowd-overlap`
/// §4.1): a bound on the cost of one tick, far above any derived value.
pub const MAX_CROWD_ITERATIONS: u16 = 1000;

/// C-3′a's reference crowd depth, in bodies (plan `2026-11-26-friend-crowd-overlap` §4.1): the
/// throughput reference army of 400 units packed as a disc against a front, `⌈√(400 / π)⌉ = 12`.
/// The depth a file that omits `crowd_depth` reads.
pub const REFERENCE_CROWD_DEPTH: u16 = 12;

/// Which local movement pipeline the tick runs (plan `2026-11-20-contact-solver` §3.6, a
/// migration switch until the legacy pipeline is deleted).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MovementPipeline {
    /// Today's pipeline: steering with its proposal-time velocity limit, the waiting rule, the
    /// surround walk and the separate soft collision pass.
    Legacy,
    /// The plan's pipeline: intent steering with one time-to-collision side rule, and one
    /// position-based contact solver after every unit moved.
    Solver,
    /// Plan `2026-11-28-unified-crowd-horizon`: open-arc engagement frontier with spillover
    /// retargeting, analytical 1D polar horizon steering, immediate choke-shoulder funnel unwrap,
    /// and hierarchical push-priority Jacobi relaxation with unilateral non-tunneling hard clamp.
    Horizon,
    /// Plan `2026-12-20-cleanroom-movement` (D-1): the five-layer clean-room pipeline (route
    /// fields, intent, steering, contact, terrain clamp). Its rules are the file's `cleanroom`
    /// section, required when this pipeline is selected. WP-C5 builds it for ground units on
    /// `Move`, `AttackMove`, `AttackTarget`, Hold Position and Stop, WP-C6 adds `Follow` and the
    /// catalog's locomotion limits, WP-C6b air and cliff-crossing movers on their own layers
    /// (plan Amendment 18); any other order is reported as `CleanroomError::Unsupported` and
    /// stands, never handled by another pipeline.
    Cleanroom,
}

impl MovementPipeline {
    /// Whether the tick runs a snapshot-based local steering pass and the post-move contact
    /// solver: [`Self::Solver`] and [`Self::Horizon`].
    #[must_use]
    pub const fn runs_solver(self) -> bool {
        matches!(self, Self::Solver | Self::Horizon)
    }

    /// Whether the tick runs the unified polar-horizon frontier and hierarchical contact pipeline
    /// ([`Self::Horizon`]).
    #[must_use]
    pub const fn runs_horizon(self) -> bool {
        matches!(self, Self::Horizon)
    }

    /// Whether the tick runs the clean-room pipeline ([`Self::Cleanroom`]), which replaces the
    /// movement and contact phases of the other three as a whole.
    #[must_use]
    pub const fn runs_cleanroom(self) -> bool {
        matches!(self, Self::Cleanroom)
    }
}

/// The contact rules of `movement_rules.ron` (plan `2026-11-20-contact-solver` §3.3, §3.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(from = "ContactRulesFile")]
pub struct ContactRules {
    /// The pipeline the tick runs.
    pub pipeline: MovementPipeline,
    /// C-3 (plan Amendment 1): Jacobi iterations of the contact solver per tick, the smallest
    /// count that passes the solver's generated-crowd property for the catalog's worst injected
    /// overlap `ρ`; never below the closed-form bound `⌈ln(moving / ρ) / ln(5/6)⌉`.
    pub iterations: u8,
    /// C-4, D-α at rest: an overlap of at most this many thousandths of the radius sum is not
    /// corrected.
    pub dead_band_permille: u16,
    /// D-α while moving: the bound, in thousandths of the radius sum, that `iterations` is
    /// derived for.
    pub moving_overlap_permille: u16,
    /// I-3a: a threat counts from `factor · (r + r_b) / speed` ticks before contact (2: at most a
    /// 30° turn).
    pub side_horizon_factor: u8,
    /// D-β: moving friends push each other by priority (`true`), or each yields its own approach
    /// (`false`).
    pub moving_friends_push: bool,
    /// Deviation D-δ (Q0095, Q0052 addendum): allies may nudge an engaged melee unit along its
    /// attack ring, never out of range, never by enemies, never on Hold Position. On when absent.
    pub nudge_engaged_along_ring: bool,
    /// C-3′ (plan `2026-11-26-friend-crowd-overlap` §4.1): the most averaged iterations per tick
    /// in all. Past `iterations`, the solver keeps iterating while a friend pair overlaps by more
    /// than `moving_overlap_permille` and the friends' summed excess over it still falls. Equal
    /// to `iterations` switches the extension off; a file that omits it reads `iterations`.
    pub crowd_iterations: u16,
    /// C-3′a: the depth, in bodies, of the deepest crowd behind a front for which
    /// `crowd_iterations` is derived; [`REFERENCE_CROWD_DEPTH`] when the file omits it. Read by
    /// the derivation test only.
    pub crowd_depth: u16,
    /// Rule `D-H8` (plan `2026-11-28-unified-crowd-horizon` §24.5): the largest extra margin a
    /// route keeps round an open corner, in thousandths of the walker's radius (the margin is
    /// `min(r · this / 1000, max(CORNER_SAFETY_MARGIN, (c − 4r) / 2))` world units, `c` the far
    /// clearance). Honoured under [`MovementPipeline::Horizon`] only ([`Self::corner_rule`]);
    /// 0, the value a file that omits it reads, rounds every corner at the uniform margin.
    pub open_corner_margin_permille: u16,
}

/// The contact section as `movement_rules.ron` writes it: `nudge_engaged_along_ring`,
/// `crowd_iterations` and `crowd_depth` may be absent.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ContactRulesFile {
    pipeline: MovementPipeline,
    iterations: u8,
    dead_band_permille: u16,
    moving_overlap_permille: u16,
    side_horizon_factor: u8,
    moving_friends_push: bool,
    #[serde(default = "nudge_default")]
    nudge_engaged_along_ring: bool,
    #[serde(default, deserialize_with = "present")]
    crowd_iterations: Option<u16>,
    #[serde(default = "crowd_depth_default")]
    crowd_depth: u16,
    #[serde(default)]
    open_corner_margin_permille: u16,
}

impl From<ContactRulesFile> for ContactRules {
    fn from(file: ContactRulesFile) -> Self {
        Self {
            pipeline: file.pipeline,
            iterations: file.iterations,
            dead_band_permille: file.dead_band_permille,
            moving_overlap_permille: file.moving_overlap_permille,
            side_horizon_factor: file.side_horizon_factor,
            moving_friends_push: file.moving_friends_push,
            nudge_engaged_along_ring: file.nudge_engaged_along_ring,
            crowd_iterations: file.crowd_iterations.unwrap_or(u16::from(file.iterations)),
            crowd_depth: file.crowd_depth,
            open_corner_margin_permille: file.open_corner_margin_permille,
        }
    }
}

/// D-δ is on unless the file switches it off (Q0095).
const fn nudge_default() -> bool {
    true
}

/// A field the file writes as a plain value, `None` only when it is absent (`serde(default)`).
fn present<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<u16>, D::Error> {
    u16::deserialize(deserializer).map(Some)
}

/// C-3′a's depth when the file omits it.
const fn crowd_depth_default() -> u16 {
    REFERENCE_CROWD_DEPTH
}

impl ContactRules {
    /// The rules a catalog carries before `movement_rules.ron` replaces them: the legacy
    /// pipeline, with the plan's derived values for the solver.
    pub const LEGACY: Self = Self {
        pipeline: MovementPipeline::Legacy,
        iterations: 21,
        dead_band_permille: 10,
        moving_overlap_permille: 50,
        side_horizon_factor: 2,
        moving_friends_push: true,
        nudge_engaged_along_ring: true,
        crowd_iterations: 21,
        crowd_depth: REFERENCE_CROWD_DEPTH,
        open_corner_margin_permille: 0,
    };

    /// The corner rule the world's routes use (rule `D-H8`, plan
    /// `2026-11-28-unified-crowd-horizon` §24.5): [`CornerRule::Open`] with
    /// `open_corner_margin_permille` under the Horizon pipeline when that is above 0, else
    /// [`CornerRule::Uniform`] (the `Solver` and `Legacy` pipelines route as before, S-H7).
    #[must_use]
    pub fn corner_rule(&self) -> CornerRule {
        if self.pipeline == MovementPipeline::Horizon && self.open_corner_margin_permille > 0 {
            CornerRule::Open {
                per_radius_permille: self.open_corner_margin_permille,
            }
        } else {
            CornerRule::Uniform
        }
    }

    /// Whether C-3′ is switched on: `crowd_iterations` above `iterations`.
    #[must_use]
    pub fn crowd_extension_on(&self) -> bool {
        self.crowd_iterations > u16::from(self.iterations)
    }

    /// These rules if they are valid (§3.6).
    ///
    /// # Errors
    /// [`SimCoreError::CatalogInvalidValue`] naming the first field out of range.
    pub fn validated(self) -> SimResult<Self> {
        let invalid = |field: &str, reason| SimCoreError::CatalogInvalidValue {
            definition: "contact".to_owned(),
            field: field.to_owned(),
            reason,
        };
        if self.iterations == 0 {
            return Err(invalid("iterations", "must be at least 1"));
        }
        if self.dead_band_permille == 0 || self.dead_band_permille >= self.moving_overlap_permille {
            return Err(invalid(
                "dead_band_permille",
                "must be above 0 and below moving_overlap_permille",
            ));
        }
        if self.moving_overlap_permille >= 1000 {
            return Err(invalid("moving_overlap_permille", "must be below 1000"));
        }
        if self.side_horizon_factor == 0 {
            return Err(invalid("side_horizon_factor", "must be at least 1"));
        }
        if self.crowd_iterations < u16::from(self.iterations) {
            return Err(invalid("crowd_iterations", "must be at least iterations"));
        }
        if self.crowd_iterations > MAX_CROWD_ITERATIONS {
            return Err(invalid("crowd_iterations", "must be at most 1000"));
        }
        if self.crowd_depth == 0 {
            return Err(invalid("crowd_depth", "must be at least 1"));
        }
        if self.open_corner_margin_permille > MAX_OPEN_CORNER_MARGIN_PERMILLE {
            return Err(invalid(
                "open_corner_margin_permille",
                "must be at most 1000",
            ));
        }
        Ok(self)
    }
}

/// Movement rules loaded from `movement_rules.ron`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MovementRules {
    lane_tolerance_permille: u16,
    acquire_leash_radius: u16,
    follow_range_slop: u16,
    follow_acquire_range: u16,
    contact: ContactRules,
    cleanroom: Option<CleanroomRules>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MovementRulesFile {
    group_routing: GroupRoutingFile,
    pursuit: PursuitFile,
    contact: ContactRules,
    #[serde(default, deserialize_with = "present_section")]
    cleanroom: Option<CleanroomRulesFile>,
}

/// The `cleanroom` section, written as a plain section; `None` only when it is absent
/// (`serde(default)`).
fn present_section<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<CleanroomRulesFile>, D::Error> {
    CleanroomRulesFile::deserialize(deserializer).map(Some)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PursuitFile {
    acquire_leash_radius: u32,
    follow_range_slop: u32,
    follow_acquire_range: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GroupRoutingFile {
    lane_tolerance_permille: u32,
}

impl MovementRules {
    /// Per-unit routing, `StarCraft` II's behaviour: tolerance 0, so no command forms a route
    /// group. A [`UnitCatalog`](super::UnitCatalog) built from unit definitions alone carries
    /// these rules until [`UnitCatalog::set_movement_rules`](super::UnitCatalog::set_movement_rules)
    /// replaces them; the runtime loader always reads the file and has no fallback.
    pub const PER_UNIT: Self = Self {
        lane_tolerance_permille: 0,
        acquire_leash_radius: STARCRAFT_ACQUIRE_LEASH_RADIUS,
        follow_range_slop: STARCRAFT_FOLLOW_RANGE_SLOP,
        follow_acquire_range: STARCRAFT_FOLLOW_ACQUIRE_RANGE,
        contact: ContactRules::LEGACY,
        cleanroom: None,
    };

    /// Rules with the given group-routing tolerance, in permille of the member's own route length.
    ///
    /// # Errors
    /// [`SimCoreError::CatalogInvalidValue`] when `permille` exceeds
    /// [`MAX_LANE_TOLERANCE_PERMILLE`].
    pub fn with_lane_tolerance(permille: u32) -> SimResult<Self> {
        let lane_tolerance_permille = u16::try_from(permille)
            .ok()
            .filter(|value| *value <= MAX_LANE_TOLERANCE_PERMILLE)
            .ok_or_else(|| SimCoreError::CatalogInvalidValue {
                definition: "group_routing".to_owned(),
                field: "lane_tolerance_permille".to_owned(),
                reason: "must be between 0 and 1000 permille",
            })?;
        Ok(Self {
            lane_tolerance_permille,
            acquire_leash_radius: STARCRAFT_ACQUIRE_LEASH_RADIUS,
            follow_range_slop: STARCRAFT_FOLLOW_RANGE_SLOP,
            follow_acquire_range: STARCRAFT_FOLLOW_ACQUIRE_RANGE,
            contact: ContactRules::LEGACY,
            cleanroom: None,
        })
    }

    /// These rules with the leash of an automatic chase set to `radius` world units.
    ///
    /// # Errors
    /// [`SimCoreError::CatalogInvalidValue`] for a radius of 0 or above `u16::MAX`.
    pub fn with_acquire_leash_radius(self, radius: u32) -> SimResult<Self> {
        let acquire_leash_radius = u16::try_from(radius)
            .ok()
            .filter(|value| *value > 0)
            .ok_or_else(|| SimCoreError::CatalogInvalidValue {
                definition: "pursuit".to_owned(),
                field: "acquire_leash_radius".to_owned(),
                reason: "must be a whole number of world units from 1 to 65535",
            })?;
        Ok(Self {
            acquire_leash_radius,
            ..self
        })
    }

    /// These rules with the follow's resume drift set to `slop` world units (plan
    /// `2026-11-26-follow-order` D-4).
    ///
    /// # Errors
    /// [`SimCoreError::CatalogInvalidValue`] for a slop above `u16::MAX`.
    pub fn with_follow_range_slop(self, slop: u32) -> SimResult<Self> {
        let follow_range_slop =
            u16::try_from(slop).map_err(|_| SimCoreError::CatalogInvalidValue {
                definition: "pursuit".to_owned(),
                field: "follow_range_slop".to_owned(),
                reason: "must be a whole number of world units from 0 to 65535",
            })?;
        Ok(Self {
            follow_range_slop,
            ..self
        })
    }

    /// These rules with the follow-acquire range set to `range` world units, edge to edge (plan
    /// `2026-11-26-follow-order` Amendment 1, B-221).
    ///
    /// # Errors
    /// [`SimCoreError::CatalogInvalidValue`] for a range above `u16::MAX`.
    pub fn with_follow_acquire_range(self, range: u32) -> SimResult<Self> {
        let follow_acquire_range =
            u16::try_from(range).map_err(|_| SimCoreError::CatalogInvalidValue {
                definition: "pursuit".to_owned(),
                field: "follow_acquire_range".to_owned(),
                reason: "must be a whole number of world units from 0 to 65535",
            })?;
        Ok(Self {
            follow_acquire_range,
            ..self
        })
    }

    /// These rules with the contact rules `contact`, validated.
    ///
    /// # Errors
    /// [`SimCoreError::CatalogInvalidValue`] when `contact` is out of range
    /// ([`ContactRules::validated`]), or when it selects [`MovementPipeline::Cleanroom`] and
    /// these rules have no `cleanroom` section ([`Self::with_cleanroom`] first).
    pub fn with_contact(self, contact: ContactRules) -> SimResult<Self> {
        let contact = contact.validated()?;
        if contact.pipeline.runs_cleanroom() && self.cleanroom.is_none() {
            return Err(SimCoreError::CatalogInvalidValue {
                definition: "contact".to_owned(),
                field: "pipeline".to_owned(),
                reason: "Cleanroom needs the cleanroom section",
            });
        }
        Ok(Self { contact, ..self })
    }

    /// These rules with the clean-room section `cleanroom` (plan `2026-12-20-cleanroom-movement`
    /// §5.2), already validated by [`CleanroomRules::from_file`]. The section is read only under
    /// [`MovementPipeline::Cleanroom`].
    #[must_use]
    pub const fn with_cleanroom(self, cleanroom: CleanroomRules) -> Self {
        Self {
            cleanroom: Some(cleanroom),
            ..self
        }
    }

    /// Parses and validates the text of `movement_rules.ron`.
    ///
    /// # Errors
    /// [`SimCoreError::RonDeserializationError`] for malformed RON or unknown or missing fields,
    /// and [`SimCoreError::CatalogInvalidValue`] for a tolerance above 1000 permille, contact
    /// rules out of range, a `cleanroom` section out of range, or the `Cleanroom` pipeline
    /// without that section.
    pub fn from_ron_str(ron_data: &str) -> SimResult<Self> {
        let file: MovementRulesFile = ron::from_str(ron_data)
            .map_err(|e| SimCoreError::RonDeserializationError(e.to_string()))?;
        let mut rules = Self::with_lane_tolerance(file.group_routing.lane_tolerance_permille)?
            .with_acquire_leash_radius(file.pursuit.acquire_leash_radius)?
            .with_follow_range_slop(file.pursuit.follow_range_slop)?
            .with_follow_acquire_range(file.pursuit.follow_acquire_range)?;
        if let Some(section) = file.cleanroom {
            rules = rules.with_cleanroom(CleanroomRules::from_file(section)?);
        }
        rules.with_contact(file.contact)
    }

    /// The clean-room rules (plan `2026-12-20-cleanroom-movement` §5.2), if the file has the
    /// section; always `Some` when the pipeline is [`MovementPipeline::Cleanroom`].
    #[must_use]
    pub const fn cleanroom(self) -> Option<CleanroomRules> {
        self.cleanroom
    }

    /// The contact rules (plan `2026-11-20-contact-solver` §3.6).
    #[must_use]
    pub const fn contact(self) -> ContactRules {
        self.contact
    }

    /// The leash of an automatically acquired chase, world units: the chase is given up when
    /// the pursuer stands farther than this from where it began (B-142).
    #[must_use]
    pub fn acquire_leash_radius(self) -> SimScalar {
        SimScalar::from_i32(i32::from(self.acquire_leash_radius))
    }

    /// The follow's resume drift, world units: a follower at rest walks again once its target
    /// stands more than this from where it stood when the follower came to rest (5.0.14's
    /// `FollowRangeSlop`; plan `2026-11-26-follow-order` D-4).
    #[must_use]
    pub fn follow_range_slop(self) -> SimScalar {
        SimScalar::from_i32(i32::from(self.follow_range_slop))
    }

    /// The follow-acquire range, world units, edge to edge: a follower of an enemy it can attack
    /// switches its follow to an attack on that enemy once the gap between their edges is at
    /// most this (5.0.14's `FollowAcquireRange`; plan `2026-11-26-follow-order` Amendment 1).
    #[must_use]
    pub fn follow_acquire_range(self) -> SimScalar {
        SimScalar::from_i32(i32::from(self.follow_acquire_range))
    }

    /// The group-routing tolerance in permille: a member adopts its group's lane when the lane
    /// route is at most this many thousandths longer than its own route. 0 disables groups.
    #[must_use]
    pub const fn lane_tolerance_permille(self) -> u16 {
        self.lane_tolerance_permille
    }

    /// Whether multi-unit movement commands form route groups (tolerance above 0).
    #[must_use]
    pub const fn groups_enabled(self) -> bool {
        self.lane_tolerance_permille > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_file_parses() -> SimResult<()> {
        let rules = MovementRules::from_ron_str(include_str!(
            "../../../../assets/catalog/movement_rules.ron"
        ))?;
        assert!(rules.lane_tolerance_permille() <= MAX_LANE_TOLERANCE_PERMILLE);
        Ok(())
    }

    #[test]
    fn bounds_are_inclusive() -> SimResult<()> {
        assert_eq!(
            MovementRules::with_lane_tolerance(0)?,
            MovementRules::PER_UNIT
        );
        assert!(!MovementRules::PER_UNIT.groups_enabled());
        let most = MovementRules::with_lane_tolerance(1000)?;
        assert_eq!(most.lane_tolerance_permille(), 1000);
        assert!(most.groups_enabled());
        assert!(matches!(
            MovementRules::with_lane_tolerance(1001),
            Err(SimCoreError::CatalogInvalidValue { .. })
        ));
        assert!(MovementRules::with_lane_tolerance(u32::MAX).is_err());
        Ok(())
    }

    /// A `movement_rules.ron` text with the given leash and contact section, the follow slop 1
    /// and the follow-acquire range 6.
    fn text(leash: u32, contact: &str) -> String {
        text_with_slop(leash, "1", contact)
    }

    /// A `movement_rules.ron` text with the given leash, follow slop and contact section, and the
    /// follow-acquire range 6.
    fn text_with_slop(leash: u32, slop: &str, contact: &str) -> String {
        text_with_follow(leash, slop, "6", contact)
    }

    /// A `movement_rules.ron` text with the given leash, follow slop, follow-acquire range and
    /// contact section.
    fn text_with_follow(leash: u32, slop: &str, acquire: &str, contact: &str) -> String {
        format!(
            "(group_routing: (lane_tolerance_permille: 75), pursuit: (acquire_leash_radius: \
             {leash}, follow_range_slop: {slop}, follow_acquire_range: {acquire}), contact: \
             {contact})"
        )
    }

    /// Plan `2026-11-26-follow-order` Amendment 1 (B-221): the follow-acquire range is a whole
    /// number of world units from 0 to 65535, read from the file, and required; any other value
    /// is refused.
    #[test]
    fn the_follow_acquire_range_is_read_and_must_be_whole_and_in_range() -> SimResult<()> {
        let rules = MovementRules::from_ron_str(&text_with_follow(21, "1", "3", CONTACT))?;
        assert_eq!(rules.follow_acquire_range(), SimScalar::from_i32(3));
        let touching = MovementRules::from_ron_str(&text_with_follow(21, "1", "0", CONTACT))?;
        assert_eq!(touching.follow_acquire_range(), SimScalar::ZERO);
        assert_eq!(
            MovementRules::PER_UNIT.follow_acquire_range(),
            SimScalar::from_i32(i32::from(STARCRAFT_FOLLOW_ACQUIRE_RANGE))
        );
        assert!(matches!(
            MovementRules::from_ron_str(&text_with_follow(21, "1", "65536", CONTACT)),
            Err(SimCoreError::CatalogInvalidValue { .. })
        ));
        for refused in ["-1", "1.5"] {
            assert!(
                matches!(
                    MovementRules::from_ron_str(&text_with_follow(21, "1", refused, CONTACT)),
                    Err(SimCoreError::RonDeserializationError(_))
                ),
                "{refused}"
            );
        }
        let missing = text(21, CONTACT).replace(", follow_acquire_range: 6", "");
        assert!(matches!(
            MovementRules::from_ron_str(&missing),
            Err(SimCoreError::RonDeserializationError(_))
        ));
        Ok(())
    }

    /// Plan `2026-11-26-follow-order` D-4: the follow slop is a whole number of world units from
    /// 0 to 65535, read from the file; any other value is refused.
    #[test]
    fn the_follow_slop_is_read_and_must_be_whole_and_in_range() -> SimResult<()> {
        let rules = MovementRules::from_ron_str(&text_with_slop(21, "1", CONTACT))?;
        assert_eq!(rules.follow_range_slop(), SimScalar::ONE);
        let none = MovementRules::from_ron_str(&text_with_slop(21, "0", CONTACT))?;
        assert_eq!(none.follow_range_slop(), SimScalar::ZERO);
        assert_eq!(
            MovementRules::PER_UNIT.follow_range_slop(),
            SimScalar::from_i32(i32::from(STARCRAFT_FOLLOW_RANGE_SLOP))
        );
        assert!(matches!(
            MovementRules::from_ron_str(&text_with_slop(21, "65536", CONTACT)),
            Err(SimCoreError::CatalogInvalidValue { .. })
        ));
        for refused in ["-1", "1.5"] {
            assert!(
                matches!(
                    MovementRules::from_ron_str(&text_with_slop(21, refused, CONTACT)),
                    Err(SimCoreError::RonDeserializationError(_))
                ),
                "{refused}"
            );
        }
        Ok(())
    }

    /// The shipped contact section's values, as RON.
    const CONTACT: &str = "(pipeline: Legacy, iterations: 21, dead_band_permille: 10, \
        moving_overlap_permille: 50, side_horizon_factor: 2, moving_friends_push: true)";

    #[test]
    fn the_leash_is_read_and_must_be_positive() -> SimResult<()> {
        let rules = MovementRules::from_ron_str(&text(21, CONTACT))?;
        assert_eq!(rules.acquire_leash_radius(), SimScalar::from_i32(21));
        assert_eq!(rules.lane_tolerance_permille(), 75);
        assert!(matches!(
            MovementRules::from_ron_str(&text(0, CONTACT)),
            Err(SimCoreError::CatalogInvalidValue { .. })
        ));
        Ok(())
    }

    /// Plan `2026-11-28-unified-crowd-horizon` §24.9 test 9 (rule `D-H8`): the open-corner
    /// margin parses, reads 0 when absent, accepts 1000 and refuses 1001 with a typed error; the
    /// corner rule is `Open` only under `Horizon` with a non-zero margin.
    #[test]
    fn the_open_corner_margin_is_read_validated_and_honoured_under_horizon_only() -> SimResult<()> {
        let absent = MovementRules::from_ron_str(&text(21, CONTACT))?;
        assert_eq!(absent.contact().open_corner_margin_permille, 0);
        assert_eq!(absent.contact().corner_rule(), CornerRule::Uniform);
        let with = |pipeline: &str, permille: u32| {
            let contact = CONTACT.replace("Legacy", pipeline).replace(
                "moving_friends_push: true)",
                &format!("moving_friends_push: true, open_corner_margin_permille: {permille})"),
            );
            MovementRules::from_ron_str(&text(21, &contact))
        };
        let horizon = with("Horizon", 500)?.contact();
        assert_eq!(horizon.open_corner_margin_permille, 500);
        assert_eq!(
            horizon.corner_rule(),
            CornerRule::Open {
                per_radius_permille: 500
            }
        );
        assert_eq!(
            with("Horizon", 0)?.contact().corner_rule(),
            CornerRule::Uniform
        );
        assert_eq!(
            with("Horizon", 1000)?.contact().open_corner_margin_permille,
            MAX_OPEN_CORNER_MARGIN_PERMILLE
        );
        for pipeline in ["Solver", "Legacy"] {
            assert_eq!(
                with(pipeline, 500)?.contact().corner_rule(),
                CornerRule::Uniform
            );
        }
        assert!(matches!(
            with("Horizon", 1001),
            Err(SimCoreError::CatalogInvalidValue { .. })
        ));
        assert!(matches!(
            with("Horizon", 70_000),
            Err(SimCoreError::RonDeserializationError(_))
        ));
        Ok(())
    }

    /// Plan `2026-11-20-contact-solver` §3.6: the contact section is read whole and validated:
    /// `iterations` ≥ 1, `0 < dead_band_permille < moving_overlap_permille < 1000` and
    /// `side_horizon_factor` ≥ 1; the pipeline is `Legacy` or `Solver`.
    #[test]
    fn the_contact_section_is_read_and_validated() -> SimResult<()> {
        let rules = MovementRules::from_ron_str(&text(21, CONTACT))?;
        assert_eq!(rules.contact(), ContactRules::LEGACY);
        let solver = CONTACT.replace("Legacy", "Solver").replace("true", "false");
        let rules = MovementRules::from_ron_str(&text(21, &solver))?;
        assert_eq!(rules.contact().pipeline, MovementPipeline::Solver);
        assert!(!rules.contact().moving_friends_push);
        for (from, to) in [
            ("iterations: 21", "iterations: 0"),
            ("dead_band_permille: 10", "dead_band_permille: 0"),
            ("dead_band_permille: 10", "dead_band_permille: 50"),
            (
                "moving_overlap_permille: 50",
                "moving_overlap_permille: 1000",
            ),
            ("side_horizon_factor: 2", "side_horizon_factor: 0"),
        ] {
            assert!(
                matches!(
                    MovementRules::from_ron_str(&text(21, &CONTACT.replace(from, to))),
                    Err(SimCoreError::CatalogInvalidValue { .. })
                ),
                "{to}"
            );
        }
        for broken in [
            CONTACT.replace("Legacy", "Other"),
            CONTACT.replace(", moving_friends_push: true", ""),
            CONTACT.replace("true)", "true, extra: 1)"),
        ] {
            assert!(
                matches!(
                    MovementRules::from_ron_str(&text(21, &broken)),
                    Err(SimCoreError::RonDeserializationError(_))
                ),
                "{broken}"
            );
        }
        Ok(())
    }

    #[test]
    fn malformed_text_and_unknown_or_missing_fields_are_rejected() {
        for text in [
            "(",
            "(group_routing: (lane_tolerance_permille: -1))",
            "(group_routing: (lane_tolerance_permille: 75, extra: 1))",
            "(group_routing: ())",
            "(group_routing: (lane_tolerance_permille: 75))",
            "(group_routing: (lane_tolerance_permille: 75), pursuit: ())",
            "(group_routing: (lane_tolerance_permille: 75), pursuit: (acquire_leash_radius: 21))",
            "()",
        ] {
            assert!(
                matches!(
                    MovementRules::from_ron_str(text),
                    Err(SimCoreError::RonDeserializationError(_))
                ),
                "{text}"
            );
        }
    }
    /// P-4 (plan `2026-11-26-friend-crowd-overlap` WP1): `crowd_iterations` absent reads
    /// `iterations` (the extension off) and `crowd_depth` absent reads the reference depth; a
    /// value below `iterations`, above 1,000 or a zero depth is refused with a typed error naming
    /// the field.
    #[test]
    fn the_crowd_fields_default_off_and_are_validated() -> SimResult<()> {
        let absent = MovementRules::from_ron_str(&text(21, CONTACT))?.contact();
        assert_eq!(absent.crowd_iterations, 21);
        assert!(!absent.crowd_extension_on());
        assert_eq!(absent.crowd_depth, REFERENCE_CROWD_DEPTH);
        let with = |fields: &str| CONTACT.replace("true)", &format!("true, {fields})"));
        let on =
            MovementRules::from_ron_str(&text(21, &with("crowd_iterations: 120, crowd_depth: 9")))?
                .contact();
        assert_eq!((on.crowd_iterations, on.crowd_depth), (120, 9));
        assert!(on.crowd_extension_on());
        let most = MovementRules::from_ron_str(&text(21, &with("crowd_iterations: 1000")))?;
        assert_eq!(most.contact().crowd_iterations, MAX_CROWD_ITERATIONS);
        for (fields, field) in [
            ("crowd_iterations: 20", "crowd_iterations"),
            ("crowd_iterations: 1001", "crowd_iterations"),
            ("crowd_depth: 0", "crowd_depth"),
        ] {
            let result = MovementRules::from_ron_str(&text(21, &with(fields)));
            assert!(
                matches!(
                    &result,
                    Err(SimCoreError::CatalogInvalidValue { field: named, .. }) if named == field
                ),
                "{fields}: {result:?}"
            );
        }
        Ok(())
    }

    /// Deviation D-δ (Q0095): the nudge switch is on when the file omits it, and the file can
    /// switch it off.
    #[test]
    fn the_nudge_switch_defaults_on_and_can_be_switched_off() -> SimResult<()> {
        let absent = MovementRules::from_ron_str(&text(21, CONTACT))?;
        assert!(absent.contact().nudge_engaged_along_ring);
        let off = CONTACT.replace("true)", "true, nudge_engaged_along_ring: false)");
        let rules = MovementRules::from_ron_str(&text(21, &off))?;
        assert!(!rules.contact().nudge_engaged_along_ring);
        Ok(())
    }

    /// Q0150 (a): the `Gated` pipeline and its `gated` section are gone, so a file that still
    /// names either is refused, not read as another pipeline; `Solver` and `Horizon` run the
    /// solver, and only `Horizon` runs the horizon pipeline.
    #[test]
    fn a_file_naming_the_deleted_gated_pipeline_is_refused() -> SimResult<()> {
        assert!(!MovementPipeline::Legacy.runs_solver());
        assert!(!MovementPipeline::Legacy.runs_horizon());
        assert!(MovementPipeline::Solver.runs_solver());
        assert!(!MovementPipeline::Solver.runs_horizon());
        assert!(MovementPipeline::Horizon.runs_solver());
        assert!(MovementPipeline::Horizon.runs_horizon());
        let horizon_cfg = CONTACT.replace("Legacy", "Horizon");
        let parsed_horizon = MovementRules::from_ron_str(&text(21, &horizon_cfg))?;
        assert_eq!(parsed_horizon.contact().pipeline, MovementPipeline::Horizon);
        for broken in [
            CONTACT.replace("Legacy", "Gated"),
            CONTACT
                .replace("Legacy", "Solver")
                .replace("true)", "true, gated: (crowd_iterations: 151))"),
        ] {
            assert!(
                matches!(
                    MovementRules::from_ron_str(&text(21, &broken)),
                    Err(SimCoreError::RonDeserializationError(_))
                ),
                "{broken}"
            );
        }
        Ok(())
    }
}
