//! Where a bake of an identity's clips puts its damaged clips, and with how many frames (plan
//! `docs/plans/2026-12-16-damaged-media-state.md`, WP2, as amended by Amendments 1 and 2).
//!
//! # Responsibility
//! [`plan_unit_bake`] checks the slices one `bake-unit-videos` run is given and decides the
//! atlas it writes and the frame budget it bakes with:
//! - **packed** (D-2 (a), still accepted): the identity's own atlas `<slug>`, its states then
//!   their damaged variants; every damaged variant's base state is baked in the same run, and
//!   each slice keeps `frames_per_state(slices)` frames, damaged slices counted;
//! - **companion** (`--companion damaged`, Amendment 1, the default for the owner's clips):
//!   the identity's damaged companion `<slug>.damaged`, damaged variants only; the identity's
//!   own atlas is not re-baked, must already exist with each base state, and has the same
//!   frame size; each companion slice keeps `composed_frames_per_state(identity slices,
//!   companion slices)` frames (Amendment 2 §A2.1), so the array the client composes stays
//!   within `max_per_atlas` layers.
//!
//! # How it fits
//! The `bake-unit-videos` command (binary `main.rs`) calls it before reading any clip, then
//! bakes with [`crate::provenance::bake_slices_with_provenance`] under the plan's name and
//! budget. The GPU encode that follows (`gpu_texture::encode_identity`) encodes the identity
//! and its companions together and enforces the composed-layer cap again, for a companion
//! baked after its identity changed.
//!
//! # Invariants
//! - A planned bake holds at least one slice and no morph (morphs belong to mode atlases).
//! - Every damaged slice is the variant of a state in [`DAMAGED_STATES`].
//! - A planned packed atlas passes [`FlipbookAtlasMeta::validate`]'s damaged rules, and a
//!   planned companion [`FlipbookAtlasMeta::validate_companion`] against its identity, by
//!   construction of the checks here.

use crate::frame_budget::AtlasFrameBudget;
use crate::manifest::{damaged_companion_name, FlipbookAtlasMeta, SliceKey, DAMAGED_STATES};
use sim_types::enums::AnimState;
use thiserror::Error;

/// Which atlas a bake of an identity writes its damaged clips into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DamagedLayout {
    /// The identity's own atlas, after its states (D-2 (a)).
    Packed,
    /// The identity's damaged companion atlas `<slug>.damaged` (Amendment 1).
    Companion,
}

/// What one `bake-unit-videos` run writes: the atlas's name and the frame budget its slices
/// share.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnitBakePlan<'a> {
    /// The identity's catalog slug.
    pub slug: &'a str,
    /// Where the damaged clips go.
    pub layout: DamagedLayout,
    /// The frame budget to bake with: `media_style.ron`'s, or for a companion the same with
    /// `per_slice` lowered to the composed share (§A2.1).
    pub budget: AtlasFrameBudget,
}

impl UnitBakePlan<'_> {
    /// The name of the atlas the bake writes: the slug, or `<slug>.damaged` for a companion.
    #[must_use]
    pub fn atlas_name(&self) -> String {
        match self.layout {
            DamagedLayout::Packed => self.slug.to_string(),
            DamagedLayout::Companion => damaged_companion_name(self.slug),
        }
    }
}

/// Why [`plan_unit_bake`] refused a bake. Nothing has been read or written then.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum DamagedBakeError {
    /// The run was given no clip.
    #[error(
        "at least one clip (--idle, --walk, --attack, --constructing, --cast, --damaged) is needed"
    )]
    NoClips,
    /// A slice of a mode atlas was named for a default atlas.
    #[error("{slot} is a slice of a mode atlas, not of '{slug}'s atlas")]
    Morph {
        /// The identity.
        slug: String,
        /// The morph named.
        slot: SliceKey,
    },
    /// A damaged variant of a state that has none (Constructing, Die; D-1).
    #[error("{state:?} has no damaged variant (only Idle, Walk, Attack and Cast have one)")]
    NoDamagedVariant {
        /// The state named.
        state: AnimState,
    },
    /// A packed damaged slice whose base state is not baked in the same atlas.
    #[error(
        "{slot} needs the {state:?} clip in the same bake (a damaged slice is shown only beside its state), or bake it into the companion with --companion damaged"
    )]
    PackedWithoutBase {
        /// The damaged slice.
        slot: SliceKey,
        /// Its base state.
        state: AnimState,
    },
    /// A packed bake with damaged clips only.
    #[error("a bake of '{slug}' without --companion needs at least one state clip")]
    PackedWithoutStates {
        /// The identity.
        slug: String,
    },
    /// A companion bake was given state clips: the identity's own atlas is not re-baked.
    #[error(
        "--companion damaged bakes only damaged clips into '{companion}'; {slot} belongs to '{slug}'s own atlas, which a companion bake leaves as it is"
    )]
    CompanionWithState {
        /// The identity.
        slug: String,
        /// The companion's name.
        companion: String,
        /// The state slice given.
        slot: SliceKey,
    },
    /// A companion bake without the identity's own atlas in the output directory.
    #[error(
        "--companion damaged needs '{slug}'s own atlas in the output directory: bake its states first"
    )]
    CompanionWithoutIdentity {
        /// The identity.
        slug: String,
    },
    /// The identity's atlas already packs damaged slices, so a companion would show twice.
    #[error(
        "'{slug}' already packs damaged slices in its own atlas; re-bake it without them before baking a companion"
    )]
    CompanionOverPacked {
        /// The identity.
        slug: String,
    },
    /// A companion slice whose base state the identity's atlas lacks.
    #[error("'{slug}'s atlas has no {state:?} slice, so {slot} could never be shown")]
    CompanionWithoutBase {
        /// The identity.
        slug: String,
        /// The damaged slice.
        slot: SliceKey,
        /// Its base state.
        state: AnimState,
    },
    /// A companion of another frame size than its identity: the client composes one array.
    #[error(
        "the companion would have {given}-pixel frames, but '{slug}'s atlas has {identity}-pixel frames"
    )]
    CompanionFrameSize {
        /// The identity.
        slug: String,
        /// The identity's frame size, in pixels.
        identity: u32,
        /// The frame size asked for, in pixels.
        given: u32,
    },
}

/// The identity a companion bake joins: its own atlas's manifest, as loaded from the output
/// directory, or `None` when that directory holds none.
#[derive(Debug, Clone, Copy)]
pub struct CompanionTarget<'a> {
    /// The identity's own manifest.
    pub identity: Option<&'a FlipbookAtlasMeta>,
    /// The frame size the bake is asked for, in pixels.
    pub frame_size: u32,
}

/// Checks the slices `slots` of one bake of `slug` and plans it (see the module docs):
/// packed when `companion` is `None`, else into the companion beside `companion`'s identity.
/// `budget` is `media_style.ron`'s frame budget.
///
/// # Errors
/// The first [`DamagedBakeError`] the slices break.
pub fn plan_unit_bake<'a>(
    slug: &'a str,
    slots: &[SliceKey],
    budget: AtlasFrameBudget,
    companion: Option<CompanionTarget<'_>>,
) -> Result<UnitBakePlan<'a>, DamagedBakeError> {
    if slots.is_empty() {
        return Err(DamagedBakeError::NoClips);
    }
    let mut states = Vec::new();
    let mut damaged = Vec::new();
    for slot in slots {
        match *slot {
            SliceKey::Action(state) => states.push(state),
            SliceKey::Damaged(state) if DAMAGED_STATES.contains(&state) => damaged.push(state),
            SliceKey::Damaged(state) => return Err(DamagedBakeError::NoDamagedVariant { state }),
            SliceKey::Morph(_) => {
                return Err(DamagedBakeError::Morph {
                    slug: slug.to_string(),
                    slot: *slot,
                })
            }
        }
    }
    let Some(target) = companion else {
        if states.is_empty() {
            return Err(DamagedBakeError::PackedWithoutStates {
                slug: slug.to_string(),
            });
        }
        if let Some(state) = damaged.iter().find(|state| !states.contains(state)) {
            return Err(DamagedBakeError::PackedWithoutBase {
                slot: SliceKey::Damaged(*state),
                state: *state,
            });
        }
        return Ok(UnitBakePlan {
            slug,
            layout: DamagedLayout::Packed,
            budget,
        });
    };
    let companion_budget = companion_budget(slug, &states, &damaged, budget, target)?;
    Ok(UnitBakePlan {
        slug,
        layout: DamagedLayout::Companion,
        budget: companion_budget,
    })
}

/// The checks and budget of a companion bake ([`plan_unit_bake`] with a target).
fn companion_budget(
    slug: &str,
    states: &[AnimState],
    damaged: &[AnimState],
    budget: AtlasFrameBudget,
    target: CompanionTarget<'_>,
) -> Result<AtlasFrameBudget, DamagedBakeError> {
    if let Some(state) = states.first() {
        return Err(DamagedBakeError::CompanionWithState {
            slug: slug.to_string(),
            companion: damaged_companion_name(slug),
            slot: SliceKey::Action(*state),
        });
    }
    let identity = target
        .identity
        .ok_or_else(|| DamagedBakeError::CompanionWithoutIdentity {
            slug: slug.to_string(),
        })?;
    if !identity.damaged.is_empty() {
        return Err(DamagedBakeError::CompanionOverPacked {
            slug: slug.to_string(),
        });
    }
    if let Some(state) = damaged
        .iter()
        .find(|state| !identity.actions.contains_key(state))
    {
        return Err(DamagedBakeError::CompanionWithoutBase {
            slug: slug.to_string(),
            slot: SliceKey::Damaged(*state),
            state: *state,
        });
    }
    if identity.frame_width != target.frame_size {
        return Err(DamagedBakeError::CompanionFrameSize {
            slug: slug.to_string(),
            identity: identity.frame_width,
            given: target.frame_size,
        });
    }
    let identity_slices = identity.actions.len() + identity.morphs.len();
    let share = budget.composed_frames_per_state(identity_slices, damaged.len());
    Ok(budget.with_per_slice(u32::try_from(share).unwrap_or(u32::MAX)))
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::manifest::{ActionSlice, AtlasAlpha, FlipbookLayout};
    use std::collections::BTreeMap;

    const BUDGET: AtlasFrameBudget = AtlasFrameBudget {
        per_slice: 48,
        max_per_atlas: 256,
        trim_margin_mip: 3,
    };

    fn identity(states: &[AnimState], frame: u32) -> FlipbookAtlasMeta {
        let actions: BTreeMap<AnimState, ActionSlice> = states
            .iter()
            .enumerate()
            .map(|(i, state)| {
                let start = u32::try_from(i).expect("invariant: a few states") * 48;
                (
                    *state,
                    ActionSlice {
                        start_frame: start,
                        frame_count: 48,
                        looping: true,
                        hold_last_frame: false,
                        duration_ms: None,
                    },
                )
            })
            .collect();
        FlipbookAtlasMeta {
            name: "rhino".to_string(),
            frame_width: frame,
            frame_height: frame,
            fps: 15,
            total_frames: 48 * u32::try_from(states.len()).expect("invariant: a few states"),
            layout: FlipbookLayout::VerticalStrip,
            actions,
            damaged: BTreeMap::new(),
            morphs: BTreeMap::new(),
            alpha: AtlasAlpha::Straight,
        }
    }

    const IDLE: SliceKey = SliceKey::Action(AnimState::Idle);
    const DAMAGED: SliceKey = SliceKey::Damaged(AnimState::Idle);

    #[test]
    fn a_packed_bake_keeps_the_budget_and_the_slug() {
        let plan = plan_unit_bake("rhino", &[IDLE, DAMAGED], BUDGET, None).expect("packed");
        assert_eq!(plan.layout, DamagedLayout::Packed);
        assert_eq!(plan.atlas_name(), "rhino");
        assert_eq!(plan.budget, BUDGET);
        // The bake divides the budget over every slice, the damaged one included.
        assert_eq!(plan.budget.frames_per_state(2), 48);
        assert_eq!(plan.budget.frames_per_state(6), 42);
    }

    #[test]
    fn a_packed_damaged_slice_needs_its_base_and_a_state() {
        let walk = SliceKey::Damaged(AnimState::Walk);
        assert_eq!(
            plan_unit_bake("rhino", &[IDLE, walk], BUDGET, None),
            Err(DamagedBakeError::PackedWithoutBase {
                slot: walk,
                state: AnimState::Walk
            })
        );
        assert_eq!(
            plan_unit_bake("rhino", &[DAMAGED], BUDGET, None),
            Err(DamagedBakeError::PackedWithoutStates {
                slug: "rhino".to_string()
            })
        );
        assert_eq!(
            plan_unit_bake("rhino", &[], BUDGET, None),
            Err(DamagedBakeError::NoClips)
        );
    }

    #[test]
    fn morphs_and_states_without_a_damaged_variant_are_refused() {
        let enter = SliceKey::Morph(crate::manifest::Morph::Enter);
        assert!(matches!(
            plan_unit_bake("rhino", &[IDLE, enter], BUDGET, None),
            Err(DamagedBakeError::Morph { .. })
        ));
        for state in [AnimState::Constructing, AnimState::Die] {
            assert_eq!(
                plan_unit_bake("rhino", &[IDLE, SliceKey::Damaged(state)], BUDGET, None),
                Err(DamagedBakeError::NoDamagedVariant { state })
            );
        }
    }

    #[test]
    fn a_companion_takes_the_composed_share_of_the_layers() {
        let four = identity(
            &[
                AnimState::Idle,
                AnimState::Walk,
                AnimState::Attack,
                AnimState::Constructing,
            ],
            512,
        );
        let target = CompanionTarget {
            identity: Some(&four),
            frame_size: 512,
        };
        let plan = plan_unit_bake("rhino", &[DAMAGED], BUDGET, Some(target)).expect("companion");
        assert_eq!(plan.layout, DamagedLayout::Companion);
        assert_eq!(plan.atlas_name(), "rhino.damaged");
        // 4 slices + 1 companion slice: 256 / 5 = 51 > 48, so 48 frames (240 layers).
        assert_eq!(plan.budget.frames_per_state(1), 48);
        let tight = AtlasFrameBudget {
            max_per_atlas: 200,
            ..BUDGET
        };
        let plan = plan_unit_bake("rhino", &[DAMAGED], tight, Some(target)).expect("companion");
        // 200 / 5 = 40 frames, as the composed array divides them.
        assert_eq!(plan.budget.frames_per_state(1), 40);
        assert_eq!(plan.budget.max_per_atlas, 200);
    }

    #[test]
    fn a_companion_is_refused_unless_its_identity_can_show_it() {
        let idle_only = identity(&[AnimState::Idle], 512);
        let target = |identity| CompanionTarget {
            identity,
            frame_size: 512,
        };
        assert!(matches!(
            plan_unit_bake(
                "rhino",
                &[IDLE, DAMAGED],
                BUDGET,
                Some(target(Some(&idle_only)))
            ),
            Err(DamagedBakeError::CompanionWithState { .. })
        ));
        assert!(matches!(
            plan_unit_bake("rhino", &[DAMAGED], BUDGET, Some(target(None))),
            Err(DamagedBakeError::CompanionWithoutIdentity { .. })
        ));
        let walk = SliceKey::Damaged(AnimState::Walk);
        assert!(matches!(
            plan_unit_bake("rhino", &[walk], BUDGET, Some(target(Some(&idle_only)))),
            Err(DamagedBakeError::CompanionWithoutBase { .. })
        ));
        let smaller = CompanionTarget {
            identity: Some(&idle_only),
            frame_size: 256,
        };
        assert!(matches!(
            plan_unit_bake("rhino", &[DAMAGED], BUDGET, Some(smaller)),
            Err(DamagedBakeError::CompanionFrameSize {
                identity: 512,
                given: 256,
                ..
            })
        ));
        let mut packed = idle_only.clone();
        packed.damaged.insert(
            AnimState::Idle,
            *packed.actions.get(&AnimState::Idle).expect("idle"),
        );
        assert!(matches!(
            plan_unit_bake("rhino", &[DAMAGED], BUDGET, Some(target(Some(&packed)))),
            Err(DamagedBakeError::CompanionOverPacked { .. })
        ));
    }
}
