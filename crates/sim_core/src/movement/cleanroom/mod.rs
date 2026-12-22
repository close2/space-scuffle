//! The clean-room movement pipeline (plan `2026-12-20-cleanroom-movement`, design
//! `docs/research/movement-cleanroom/DESIGN.md`): ground bodies, and since WP-C6b (Amendment 18)
//! air bodies and cliff walkers and jumpers on their own layers.
//!
//! # Responsibility
//! Owns the five-layer `MovementPipeline::Cleanroom` (route fields, intent, steering, contact,
//! clamp) and its tick entry:
//! - [`tick`] (WP-C5): the workspace and the two hooks the world calls in place of the other
//!   pipelines' movement and contact phases (plan §2.1), [`step`] and [`resolve_contact`];
//! - [`snapshot`] (WP-C2): the previous-tick snapshot layers 1–3 read (D-3);
//! - [`memory`] (WP-C2, reshaped by WP-C5): the hashed per-unit state, `Entity::cleanroom`
//!   (checksum schema 98);
//! - [`route`] (WP-C4), layer 1: the per-player belief, component labels and portal graph per
//!   radius class, the corridor-field cache and the budgeted route work; the tick keeps one
//!   such layer per route terrain class (ground, and a cliff walker's or jumper's step; WP-C6b),
//!   and an air body takes no route at all;
//! - [`orders`] (WP-C5, completed by WP-C7b): the order bridge — travel with group spots,
//!   pursuit, hold, follow, task legs, casts and every order another phase acts on, classified
//!   with no catch-all; the gates every pipeline shares (action lock, anchored casts, wind-up,
//!   last-seen walks, cast approaches) are the movement phase's own
//!   (`movement::locomotion::shared_gates`), never reimplemented here;
//! - [`engagement`] (WP-C7, pure) and `intent` (WP-C7, world-bound), the rest of layer 2: the
//!   melee engagement fields (places, rounds, standing rows) and the seek decision;
//! - [`steer`] (WP-C5), layer 3; [`contact`] (WP-C5), layers 4 and 5; [`neighbours`], the
//!   bucket grid both scan with;
//! - [`locomotion`] (WP-C6): the body's limits on the committed velocity (B-92's lateral bound,
//!   acceleration and deceleration, the `turn_before_move` gate).
//!
//! The pure kernels of WP-C1: [`fixed`] (division and shift rounding, Q32.32 products, the
//! id-derived fallback direction), [`arcs`] (pseudo-angle, disc tangents, blocked arcs, the union
//! connected to the desired direction, the truncated hit test), [`places`] (the melee place
//! count and positions, used from WP-C7).
//!
//! The pure modules read no `SimWorld`, `Entity` or catalog (plan §2.3), so the `sim_motion`
//! split (plan §12.3) can move them by path.
//!
//! # Invariants
//! - No floats, no `HashMap`, no clock, no randomness.
//! - Every division states its rounding through [`fixed`]; no signed value is shifted
//!   (enforced by the unit test `cleanroom_sources_shift_no_signed_values`).

pub mod arcs;
pub mod contact;
pub mod engagement;
pub mod fixed;
pub mod fronts;
pub(crate) mod intent;
pub mod locomotion;
pub mod memory;
pub mod neighbours;
pub mod orders;
mod place_count_table;
pub mod places;
pub mod route;
pub mod snapshot;
pub mod steer;
pub(crate) mod tick;

pub(crate) use tick::{resolve_contact, step};

use sim_types::EntityId;
use thiserror::Error;

/// A failure of the clean-room pipeline, reported as a movement diagnostic
/// (`MovementInvariant::Cleanroom`); the phase it ends moves no unit.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CleanroomError {
    /// A unit's order is not built under `Cleanroom` yet (plan `2026-12-20-cleanroom-movement`
    /// §7; every mover is built since WP-C6b); the unit stands this tick, and no other pipeline
    /// answers.
    #[error(
        "clean-room {what} of {entity:?} is not built yet (plan 2026-12-20-cleanroom-movement \
         {work_package}); the unit stands"
    )]
    Unsupported {
        /// The unit.
        entity: EntityId,
        /// What is missing.
        what: &'static str,
        /// The work package that builds it.
        work_package: &'static str,
    },
    /// The route layer failed.
    #[error("clean-room route: {0}")]
    Route(#[from] route::RouteError),
    /// A fixed-point kernel failed (a position beyond the map's range).
    #[error("clean-room arithmetic: {0:?}")]
    Math(#[from] fixed::CleanroomMathError),
    /// `Cleanroom` is selected but the movement rules carry no `cleanroom` section. The rules'
    /// validation refuses that combination, so this means the rules were replaced unchecked.
    #[error("the Cleanroom pipeline is selected but the movement rules have no cleanroom section")]
    MissingRules,
    /// A moving unit's terrain radius is not one of the route layer's radius classes (the
    /// classes are read from the catalog when the layer is built; plan D-5′).
    #[error("clean-room entity {0:?} has a terrain radius outside the route classes")]
    NoRadiusClass(EntityId),
    /// A locomotion limit's arithmetic failed (a velocity beyond Q32.32).
    #[error("clean-room locomotion: {0}")]
    Kinematics(#[from] crate::movement::math::MovementMathError),
    /// The engagement field failed.
    #[error("clean-room engagement field: {0}")]
    Engagement(#[from] engagement::EngagementError),
    /// A registered structure is not immobile: a foundation never moves itself.
    #[error("clean-room registered foundation {0:?} is not immobile")]
    MobileFoundation(EntityId),
    /// An entity references an archetype the catalog does not have.
    #[error("clean-room entity {0:?} references a missing archetype")]
    MissingArchetype(EntityId),
}
