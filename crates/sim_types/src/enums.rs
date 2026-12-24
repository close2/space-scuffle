//! Categorical enums for geometry, silhouettes, animation, weapons, and classification.

use bitflags::bitflags;
use serde::{Deserialize, Serialize};

use crate::footprint::FootprintShape;

/// Geometric shape category determining base model geometry and collision bounds.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ShapeKind {
    /// Floating 3D holographic sphere for mobile units.
    UnitSphere,
    /// Grounded hemisphere mounted on a foundation grid plate for structures.
    BuildingDome {
        /// Foundation width in 1x1 map cells: the cells the structure takes from the placement
        /// grid (5.0.14's `Place` layer).
        footprint_w: u8,
        /// Foundation height in 1x1 map cells.
        footprint_h: u8,
        /// The pathing shape centred on those cells (5.0.14's `Shape`, plan
        /// `2026-11-18-contour-footprints` D-2): what the structure cuts from the navigation
        /// mesh and what ground units meet.
        shape: FootprintShape,
    },
}

impl ShapeKind {
    /// A dome's footprint cells, width and height; `None` for a unit sphere.
    #[must_use]
    pub const fn footprint(self) -> Option<(u8, u8)> {
        match self {
            Self::BuildingDome {
                footprint_w,
                footprint_h,
                ..
            } => Some((footprint_w, footprint_h)),
            Self::UnitSphere => None,
        }
    }
}

/// Distinct geometric collar/attachment on the bubble rim for swarm readability.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SilhouetteClass {
    /// Slender triangular prongs for light infantry (e.g., Marine).
    LightProngs,
    /// Reinforced heavy hexagonal bracket for armored assault (e.g., Marauder, Roach).
    HeavyHex,
    /// Floating glowing halo ring for spellcasters and support units (e.g., Sentry, Raven).
    CasterHalo,
    /// Radial curved spikes for melee assault units (e.g., Zealot, Zergling).
    MeleeSpikes,
    /// Foundation structural ring with industrial anchoring plates for buildings.
    StructureBase,
}

/// High-level unit action state driving inner video playback and procedural shaders.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum AnimState {
    /// Blueprint assembly / foundation welding (buildings only).
    Constructing,
    /// Ambient idling loop.
    Idle,
    /// Locomotion / movement cycle.
    Walk,
    /// Attack windup, damage execution, and recoil cycle.
    Attack,
    /// Ability channel or casting cycle.
    Cast,
    /// Shatter collapse / explosion cycle before entity destruction.
    Die,
}

impl AnimState {
    /// Every action, in declaration order.
    ///
    /// A consumer that must cover each action the simulation can publish iterates this. The
    /// `every_action_is_listed_in_order` test ties it to the declaration.
    pub const ALL: [Self; 6] = [
        Self::Constructing,
        Self::Idle,
        Self::Walk,
        Self::Attack,
        Self::Cast,
        Self::Die,
    ];
}

/// Type of natural resource node, and of the cargo a harvester takes from one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ResourceKind {
    /// Standard mineral crystal cluster.
    Mineral,
    /// High-energy vespene gas geyser.
    Gas,
}

/// Visual category of an active weapon attack.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WeaponVisualKind {
    /// No weapon visual active.
    None,
    /// Instant directional tracer line + muzzle flash (e.g., Marine Gauss Rifle).
    Hitscan,
    /// Physical traveling projectile bolt (e.g., Stalker Particle Disruptor).
    Projectile,
    /// Continuous sustained energy beam (e.g., Void Ray Prismatic Beam).
    LaserBeam,
    /// Jagged electric branch arc (e.g., High Templar Psionic Storm / Lightning Sentry).
    LightningArc,
    /// Crescent shockwave slash at close range (e.g., Zealot Psi-Blade).
    MeleeSlash,
}

/// Terrain traversal capabilities of a unit.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MoverType {
    /// Standard ground unit obeying `NavMesh` boundaries and cliff heights.
    Ground,
    /// Aerial unit floating above terrain, ignoring cliffs, ground pathing, and ramps.
    Air,
    /// Ground unit capable of hopping up/down cliff edges (e.g., Reaper).
    CliffJumper,
    /// Tall unit walking over cliffs while retaining ground footprint (e.g., Colossus).
    CliffWalker,
}

bitflags! {
    /// Bitflags representing unit combat and armor classification attributes (`StarCraft` II
    /// `CUnit` `Attributes`). Units author them as bits in `units.ron`, structures as a list of
    /// names in `structures.ron`; weapon bonuses, target flags and effect filters read them.
    #[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    pub struct AttributeFlags: u16 {
        /// Light units susceptible to anti-light weapon bonuses.
        const LIGHT       = 1 << 0;
        /// Armored units susceptible to anti-armor weapon bonuses.
        const ARMORED     = 1 << 1;
        /// Living organic units susceptible to biological abilities.
        const BIOLOGICAL  = 1 << 2;
        /// Mechanical units and structures; the game's Repair targets them.
        const MECHANICAL  = 1 << 3;
        /// Psionic units, vulnerable to feedback and EMP.
        const PSIONIC     = 1 << 4;
        /// Massive tier-3 units immune to concussive slow and certain crowd controls.
        const MASSIVE     = 1 << 5;
        /// Structures, and only structures: catalog validation requires it on every
        /// `structures.ron` row and refuses it on every unit row, so it marks exactly the
        /// archetypes with a building shape (plan `2026-11-23-structure-attributes` D-3).
        const STRUCTURE   = 1 << 6;
        /// Special campaign or commander heroes.
        const HEROIC      = 1 << 7;
    }
}

/// Fog-of-war visibility state of a map tile or entity for a specific player.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum VisibilityState {
    /// Black shroud: never seen by player, no terrain or units visible.
    Unexplored,
    /// Fogged: terrain and static structures previously explored; dynamic units hidden.
    Fogged,
    /// Fully revealed by allied line-of-sight.
    Visible,
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    /// Declaration position of `state`. The exhaustive match stops a new variant from compiling
    /// until it is given a position here, and the test below then requires it in `ALL`.
    const fn declared_position(state: AnimState) -> usize {
        match state {
            AnimState::Constructing => 0,
            AnimState::Idle => 1,
            AnimState::Walk => 2,
            AnimState::Attack => 3,
            AnimState::Cast => 4,
            AnimState::Die => 5,
        }
    }

    #[test]
    fn every_action_is_listed_in_order() {
        const LAST: AnimState = AnimState::Die;
        assert_eq!(AnimState::ALL.len(), declared_position(LAST) + 1);
        for (position, state) in AnimState::ALL.into_iter().enumerate() {
            assert_eq!(declared_position(state), position, "{state:?}");
        }
    }

    #[test]
    fn test_attribute_bitflags() {
        let flags = AttributeFlags::LIGHT | AttributeFlags::BIOLOGICAL;
        assert!(flags.contains(AttributeFlags::LIGHT));
        assert!(flags.contains(AttributeFlags::BIOLOGICAL));
        assert!(!flags.contains(AttributeFlags::ARMORED));

        let ron_str = ron::to_string(&flags).expect("invariant: valid ron serialization");
        let decoded: AttributeFlags =
            ron::from_str(&ron_str).expect("invariant: valid ron deserialization");
        assert_eq!(flags, decoded);
    }

    #[test]
    fn test_enums_serde() {
        let shape = ShapeKind::BuildingDome {
            footprint_w: 3,
            footprint_h: 3,
            shape: FootprintShape::Box {
                half_width_q: 6,
                half_height_q: 6,
                chamfer_q: 2,
            },
        };
        let shape_ron = ron::to_string(&shape).expect("invariant: valid ron serialization");
        let shape_dec: ShapeKind =
            ron::from_str(&shape_ron).expect("invariant: valid ron deserialization");
        assert_eq!(shape, shape_dec);

        let silhouette = SilhouetteClass::CasterHalo;
        let sil_ron = ron::to_string(&silhouette).expect("invariant: valid ron serialization");
        let sil_dec: SilhouetteClass =
            ron::from_str(&sil_ron).expect("invariant: valid ron deserialization");
        assert_eq!(silhouette, sil_dec);

        let anim = AnimState::Attack;
        let anim_ron = ron::to_string(&anim).expect("invariant: valid ron serialization");
        let anim_dec: AnimState =
            ron::from_str(&anim_ron).expect("invariant: valid ron deserialization");
        assert_eq!(anim, anim_dec);

        let weapon = WeaponVisualKind::LightningArc;
        let weapon_ron = ron::to_string(&weapon).expect("invariant: valid ron serialization");
        let weapon_dec: WeaponVisualKind =
            ron::from_str(&weapon_ron).expect("invariant: valid ron deserialization");
        assert_eq!(weapon, weapon_dec);

        let mover = MoverType::CliffWalker;
        let mover_ron = ron::to_string(&mover).expect("invariant: valid ron serialization");
        let mover_dec: MoverType =
            ron::from_str(&mover_ron).expect("invariant: valid ron deserialization");
        assert_eq!(mover, mover_dec);

        let vis = VisibilityState::Visible;
        let vis_ron = ron::to_string(&vis).expect("invariant: valid ron serialization");
        let vis_dec: VisibilityState =
            ron::from_str(&vis_ron).expect("invariant: valid ron deserialization");
        assert_eq!(vis, vis_dec);
    }
}
