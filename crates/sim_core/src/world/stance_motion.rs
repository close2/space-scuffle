//! The motion of a unit's stance under its owner's research (plan `2026-12-08-zerg-burrow` D-4,
//! D-5).
//!
//! # Responsibility
//! Owns [`StanceMotion`], the one answer to "how fast, how sharply and in which collision class
//! does this unit move in this stance": the stance's locomotion (`Entity::locomotion`, plan
//! `2026-12-08-liberator-defender-viking-landing` D-7), the owner's completed
//! [`sim_types::UpgradeEffect::ModifyModeMotion`] changes for that stance (5.0.14's Tunneling
//! Claws), and, in a stance that reads the archetype's default locomotion, the owner's
//! `ModifyUnitStat` speed delta. It also owns rule M of D-5: a stance that may move but whose
//! researched speed is zero is anchored for movement.
//!
//! # How it fits
//! [`StanceResearch`] borrows the two parts of the world the answer needs (every player's
//! upgrade state and the upgrade catalog's index), so the movement phase, which holds the entity
//! map mutably, can still ask. `MotionPolicy::resolve` reads the class through
//! `collision_class_of`; the motion entry of the movement phase, the overclock admissions and
//! the research staging read the speeds; command admission reads rule M; and the mode
//! transitions and research completion call [`SimWorld::settle_stance_anchor`] and
//! [`SimWorld::settle_researched_stances`].
//!
//! # Invariants
//! - A unit in its default stance, or in a mode whose upgrades its owner has not researched,
//!   moves exactly as its locomotion and `ModifyUnitStat` say: no shipped world changes.
//! - Research only adds (catalog validation refuses negative deltas), so a stance's researched
//!   speed is never below its authored one.

use super::SimWorld;
use crate::catalog::{UnitArchetype, UnitCatalog};
use crate::entity::Entity;
use crate::movement::MovementMathError;
use crate::upgrades::{ModeMotionUnlock, ModeTimingUnlock, UpgradeCatalog};
use sim_types::{CollisionClass, PerPlayer, PlayerId, PlayerUpgradeState, SimScalar, UnitModeSpec};
use std::collections::BTreeSet;

/// How a unit moves in one stance under its owner's research (plan `2026-12-08-zerg-burrow`
/// D-4). Speeds are world units per tick, accelerations world units per tick per tick, before
/// buffs, creep and statuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StanceMotion {
    /// The greatest speed with research: [`Self::stance_speed`], plus the owner's
    /// `ModifyUnitStat` speed delta in a stance that reads the archetype's default locomotion
    /// (D-4 item 4: a mode with a locomotion of its own takes only its `ModifyModeMotion`).
    pub max_speed: SimScalar,
    /// The stance's own greatest speed, its locomotion's plus the researched
    /// `ModifyModeMotion` deltas: the speed the acceleration and braking rules compare against
    /// (an acceleration at or above it is instant, a deceleration at or above it stops within a
    /// tick), as they compared against the authored speed alone before research could change
    /// it.
    pub stance_speed: SimScalar,
    /// Speed gained per tick while the unit speeds up, with research.
    pub acceleration: SimScalar,
    /// Speed lost per tick while the unit brakes into its destination, with research.
    pub deceleration: SimScalar,
    /// The collision class research gives the stance instead of its own (5.0.14's
    /// `RoachBurrow` under Tunneling Claws); `None` keeps the class `collision_class_of`
    /// resolves.
    pub collision_class: Option<CollisionClass>,
}

/// The parts of the world a stance's motion reads: every player's upgrade state and the upgrade
/// catalog's index of stance motion changes. Two borrows, so a phase that holds the entities
/// mutably can still build it from the world's other fields.
#[derive(Debug, Clone, Copy)]
pub(crate) struct StanceResearch<'a> {
    upgrades: &'a PerPlayer<PlayerUpgradeState>,
    unlocks: &'a UpgradeCatalog,
}

impl<'a> StanceResearch<'a> {
    /// The research context of `upgrades` (the world's `player_upgrades`) and `unlocks` (its
    /// upgrade catalog).
    pub(crate) const fn new(
        upgrades: &'a PerPlayer<PlayerUpgradeState>,
        unlocks: &'a UpgradeCatalog,
    ) -> Self {
        Self { upgrades, unlocks }
    }

    /// The motion of a unit of `arch` owned by `owner` in `stance` (`None` is the default
    /// stance).
    ///
    /// # Errors
    /// [`MovementMathError::InvalidOwner`] for an owner without a player slot, as
    /// `SimWorld::effective_max_speed` refuses one; [`MovementMathError::NegativeSpeed`] or
    /// [`MovementMathError::Unrepresentable`] as [`stance_motion_with_state`] says.
    pub(crate) fn motion(
        self,
        catalog: &UnitCatalog,
        arch: &UnitArchetype,
        stance: Option<&UnitModeSpec>,
        owner: PlayerId,
    ) -> Result<StanceMotion, MovementMathError> {
        let state = self
            .upgrades
            .get(owner)
            .ok_or(MovementMathError::InvalidOwner(owner))?;
        stance_motion_with_state(catalog, self.unlocks, state, arch, stance)
    }

    /// The motion of `entity` (of archetype `arch`) in the stance it is in.
    ///
    /// # Errors
    /// As [`Self::motion`].
    pub(crate) fn entity_motion(
        self,
        catalog: &UnitCatalog,
        entity: &Entity,
        arch: &UnitArchetype,
    ) -> Result<StanceMotion, MovementMathError> {
        self.motion(catalog, arch, active_stance(entity, arch), entity.owner)
    }

    /// The collision class `entity`'s owner's research gives the stance `entity` (of archetype
    /// `arch`) is in, if any. Returns at once for a unit in its default stance.
    ///
    // PERFORMANCE RATIONALE:
    // Why: `MotionPolicy::resolve` runs per body per tick; a scan of the owner's upgrades for
    //   every body would multiply its cost.
    // What: Only a unit in a mode with a locomotion reads the catalog's index of stance motion
    //   changes (one ordered-map lookup by slug, usually empty) and tests the owner's researched
    //   set by slug for each entry of its mode.
    // Trade-off: An index kept beside the upgrade catalog and one more indirection there.
    pub(crate) fn class_override(
        self,
        catalog: &UnitCatalog,
        entity: &Entity,
        arch: &UnitArchetype,
    ) -> Option<CollisionClass> {
        self.class_override_in(catalog, entity.owner, arch, active_stance(entity, arch))
    }

    /// The collision class `owner`'s research gives `stance` (`None`: the default stance) of a
    /// unit of `arch`, if any: [`Self::class_override`] for a stance named directly, as the
    /// stance a switch leads to (plan `2026-12-14-morph-sections` D-1). Returns at once for the
    /// default stance or a mode without a locomotion.
    pub(crate) fn class_override_in(
        self,
        catalog: &UnitCatalog,
        owner: PlayerId,
        arch: &UnitArchetype,
        stance: Option<&UnitModeSpec>,
    ) -> Option<CollisionClass> {
        let mode = stance.filter(|mode| mode.locomotion.is_some())?;
        let state = SimWorld::upgrades_of(self.upgrades, owner);
        researched(self.unlocks, state, arch, &mode.mode_name)
            .filter_map(|unlock| unlock.collision_class.as_deref())
            .last()
            .and_then(|name| catalog.collision_class_named(name))
    }

    /// What a mode channel of a unit of `arch` owned by `owner` is timed by: the archetype's mode
    /// re-timings ([`UpgradeCatalog::mode_timings`]) and the owner's completed upgrades (plan
    /// `2026-12-13-sc2-ability-mode-and-slop-gaps` D-2, D-3). An owner without a player slot
    /// has completed nothing.
    pub(crate) fn mode_timing(
        self,
        arch: &UnitArchetype,
        owner: PlayerId,
    ) -> (&'a [ModeTimingUnlock], &'a BTreeSet<String>) {
        (
            self.unlocks.mode_timings(&arch.slug),
            &SimWorld::upgrades_of(self.upgrades, owner).completed_upgrade_slugs,
        )
    }
}

/// The mode `entity` (of archetype `arch`) is in, `None` for its default stance.
fn active_stance<'a>(entity: &Entity, arch: &'a UnitArchetype) -> Option<&'a UnitModeSpec> {
    entity
        .active_mode
        .as_deref()
        .and_then(|mode| arch.get_mode(mode))
}

/// The stance motion changes of `arch`'s mode `mode_name` that `state` has researched, in
/// upgrade-id order.
fn researched<'a>(
    unlocks: &'a UpgradeCatalog,
    state: &'a PlayerUpgradeState,
    arch: &UnitArchetype,
    mode_name: &'a str,
) -> impl Iterator<Item = &'a ModeMotionUnlock> {
    unlocks
        .mode_motions(&arch.slug)
        .iter()
        .filter(move |unlock| {
            unlock.mode_name == mode_name
                && state.completed_upgrade_slugs.contains(&unlock.upgrade_slug)
        })
}

/// The motion of a unit of `arch` in `stance` (`None` is the default stance) under the research
/// `state`, with `unlocks` the upgrade catalog and `catalog` the unit catalog naming the classes.
///
/// # Errors
/// [`MovementMathError::NegativeSpeed`] for a negative authored or effective speed;
/// [`MovementMathError::Unrepresentable`] when a sum overflows.
pub(crate) fn stance_motion_with_state(
    catalog: &UnitCatalog,
    unlocks: &UpgradeCatalog,
    state: &PlayerUpgradeState,
    arch: &UnitArchetype,
    stance: Option<&UnitModeSpec>,
) -> Result<StanceMotion, MovementMathError> {
    let locomotion = arch.locomotion_in(stance);
    if locomotion.max_speed < SimScalar::ZERO {
        return Err(MovementMathError::NegativeSpeed);
    }
    let mut motion = StanceMotion {
        max_speed: locomotion.max_speed,
        stance_speed: locomotion.max_speed,
        acceleration: locomotion.acceleration,
        deceleration: locomotion.deceleration,
        collision_class: None,
    };
    let add =
        |a: SimScalar, b: SimScalar| a.checked_add(b).ok_or(MovementMathError::Unrepresentable);
    if let Some(mode) = stance.filter(|mode| mode.locomotion.is_some()) {
        for unlock in researched(unlocks, state, arch, &mode.mode_name) {
            motion.stance_speed = add(motion.stance_speed, unlock.max_speed_delta)?;
            motion.acceleration = add(motion.acceleration, unlock.acceleration_delta)?;
            motion.deceleration = add(motion.deceleration, unlock.acceleration_delta)?;
            if let Some(name) = &unlock.collision_class {
                motion.collision_class = catalog.collision_class_named(name);
            }
        }
        motion.max_speed = motion.stance_speed;
    } else {
        let delta = state
            .unit_stat_modifiers
            .get(&arch.slug)
            .map_or(SimScalar::ZERO, |m| m.move_speed_delta);
        motion.max_speed = add(motion.stance_speed, delta)?;
    }
    if motion.max_speed < SimScalar::ZERO {
        return Err(MovementMathError::NegativeSpeed);
    }
    Ok(motion)
}

impl SimWorld {
    /// The research context of this world, for [`StanceResearch`] readers.
    pub(crate) fn stance_research(&self) -> StanceResearch<'_> {
        StanceResearch::new(&self.player_upgrades, &self.upgrade_catalog)
    }

    /// How `entity` moves in the stance it is in, under its owner's research (plan
    /// `2026-12-08-zerg-burrow` D-4): see [`StanceMotion`]. `None` when its archetype is not in
    /// the catalog, its owner has no player slot, or a speed is negative or unrepresentable.
    #[must_use]
    pub fn stance_motion(&self, entity: &Entity) -> Option<StanceMotion> {
        let arch = self.catalog.get(entity.unit_type_id).ok()?;
        self.stance_research()
            .entity_motion(&self.catalog, entity, arch)
            .ok()
    }

    /// Whether `entity` (of archetype `arch`) moves at a positive speed in the stance it is in:
    /// [`StanceMotion::stance_speed`] above zero, so research counts and `ModifyUnitStat`
    /// does not, as the authored speed these readers compared before. The readers that ask
    /// whether a unit can walk away (a helpless unit flees, a carrier walks to its unload) use
    /// it.
    ///
    // PERFORMANCE RATIONALE:
    // Why: Acquisition asks this of every struck idle unit; a full stance motion would read the
    //   owner's `ModifyUnitStat` map for an answer that does not need it.
    // What: A unit in its default stance, or in a mode without a locomotion, answers from its
    //   locomotion at once; only a unit in a moving mode reads the research index.
    // Trade-off: A second, narrower entry point beside `stance_motion`.
    #[must_use]
    pub(crate) fn stance_speed_positive(&self, entity: &Entity, arch: &UnitArchetype) -> bool {
        match active_stance(entity, arch).filter(|mode| mode.locomotion.is_some()) {
            None => entity.locomotion(arch).max_speed > SimScalar::ZERO,
            Some(mode) => self
                .stance_research()
                .motion(&self.catalog, arch, Some(mode), entity.owner)
                .is_ok_and(|motion| motion.stance_speed > SimScalar::ZERO),
        }
    }

    /// Rule M of plan `2026-12-08-zerg-burrow` D-5: whether `entity` (of archetype `arch`) is
    /// anchored for movement because the stance it is in or is switching to
    /// (`Entity::settled_mode`) may move (it is not immobile) yet its researched speed is zero
    /// (5.0.14's burrowed Roach before Tunneling Claws). Such a unit takes no Move, Scan Move,
    /// follow or Stop, and friends do not push it.
    #[must_use]
    pub fn stance_cannot_move(&self, entity: &Entity, arch: &UnitArchetype) -> bool {
        Self::settled_stance_cannot_move(self.stance_research(), &self.catalog, entity, arch)
    }

    /// [`Self::stance_cannot_move`] from the research context alone.
    pub(crate) fn settled_stance_cannot_move(
        research: StanceResearch<'_>,
        catalog: &UnitCatalog,
        entity: &Entity,
        arch: &UnitArchetype,
    ) -> bool {
        let Some(mode) = entity.settled_mode(arch) else {
            return false;
        };
        if mode.is_immobile || mode.locomotion.is_none() {
            return false;
        }
        research
            .motion(catalog, arch, Some(mode), entity.owner)
            .is_ok_and(|motion| motion.max_speed <= SimScalar::ZERO)
    }

    /// Re-anchors `entity` (of archetype `arch`) after its stance changed: in a mode with a
    /// locomotion that is not immobile, it is unpushable when the mode authors so or when rule M
    /// anchors it (its researched speed is zero); every other stance keeps what its transition
    /// set. Run after each mode transition and, for the owner's settled units, after a research
    /// completes, so the contact passes read rule M through the flag they already read.
    pub(crate) fn settle_stance_anchor(
        research: StanceResearch<'_>,
        catalog: &UnitCatalog,
        entity: &mut Entity,
        arch: &UnitArchetype,
    ) {
        if entity.channeling_remaining_ticks > 0 {
            return;
        }
        let Some(mode) = active_stance(entity, arch) else {
            return;
        };
        if mode.is_immobile || mode.locomotion.is_none() {
            return;
        }
        let zero_speed = research
            .motion(catalog, arch, Some(mode), entity.owner)
            .is_ok_and(|motion| motion.max_speed <= SimScalar::ZERO);
        entity.unpushable = mode.unpushable || zero_speed;
    }

    /// After `owner` completed `upgrade`, settles each of its units whose stance the upgrade's
    /// stance motion changes name (plan `2026-12-08-zerg-burrow` D-5): a unit whose collision
    /// class changes forgets its per-unit movement memory, and every such unit is re-anchored
    /// ([`Self::settle_stance_anchor`]), so a settled burrowed unit moves at its new speed on the
    /// next tick without re-burrowing. `before` is the owner's upgrade state before the
    /// research.
    pub(crate) fn settle_researched_stances(
        &mut self,
        owner: PlayerId,
        upgrade: &str,
        before: &PlayerUpgradeState,
    ) {
        let research = StanceResearch::new(&self.player_upgrades, &self.upgrade_catalog);
        let catalog = &self.catalog;
        for entity in self.entities.values_mut() {
            if entity.owner != owner || entity.active_mode.is_none() {
                continue;
            }
            let Ok(arch) = catalog.get(entity.unit_type_id) else {
                continue;
            };
            let Some(mode) = active_stance(entity, arch) else {
                continue;
            };
            let named = self
                .upgrade_catalog
                .mode_motions(&arch.slug)
                .iter()
                .any(|unlock| unlock.upgrade_slug == upgrade && unlock.mode_name == mode.mode_name);
            if !named {
                continue;
            }
            let class_before = researched(&self.upgrade_catalog, before, arch, &mode.mode_name)
                .filter_map(|unlock| unlock.collision_class.as_deref())
                .last()
                .and_then(|name| catalog.collision_class_named(name));
            if research.class_override(catalog, entity, arch) != class_before {
                entity.forget_layer_memory();
            }
            Self::settle_stance_anchor(research, catalog, entity, arch);
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use sim_types::{MoverType, StanceLocomotion, UpgradeEffect};

    /// A shipped ground archetype with a mode `dug` of its own ground locomotion at `speed`.
    fn digger(speed: f64) -> UnitArchetype {
        let catalog = sim_fixtures_free_catalog();
        let mut arch = catalog
            .archetypes()
            .find(|arch| {
                arch.default_locomotion().mover_type == MoverType::Ground
                    && arch.default_locomotion().max_speed > SimScalar::ZERO
                    && arch.modes.is_empty()
            })
            .cloned()
            .expect("invariant: the shipped catalog has a mobile ground unit without modes");
        let mut locomotion: StanceLocomotion = *arch.default_locomotion();
        locomotion.max_speed = SimScalar::from_num(speed);
        let mut mode = arch_mode("dug");
        mode.locomotion = Some(locomotion);
        arch.modes = vec![mode];
        arch
    }

    fn sim_fixtures_free_catalog() -> UnitCatalog {
        let map = sim_map::GameMap::new(
            8,
            8,
            sim_map::MapCell::default_ground(sim_map::CliffLevel(0)),
        )
        .expect("invariant: a flat map");
        crate::test_support::world(map, 1).catalog
    }

    fn arch_mode(name: &str) -> UnitModeSpec {
        UnitModeSpec {
            mode_name: name.to_owned(),
            cast_ticks: 0,
            leave_cast_ticks: 0,
            cast_random_delay_max_ticks: SimScalar::ZERO,
            leave_random_delay_max_ticks: SimScalar::ZERO,
            is_immobile: false,
            unpushable: false,
            is_cloaked: true,
            burrowed: true,
            collision_class: None,
            sight_radius_override: None,
            ground_weapon_override: None,
            air_weapon_override: None,
            zone: None,
            locomotion: None,
            landing: None,
            scan_range_override: None,
            detection_radius_override: None,
            energy_cost_per_second: SimScalar::ZERO,
            orders: sim_types::StanceOrders::default(),
            abilities: sim_types::StanceAbilities::All,
            hp_regen_per_tick: None,
            interruptible_enter: false,
            interruptible_leave: false,
            glides_to_rest: false,
            collide_ticks: None,
            leave_collide_ticks: None,
            auto_leave: None,
            footprint: None,
            footprint_ticks: None,
        }
    }

    fn unlocks(slug: &str, speed: f64, accel: f64) -> UpgradeCatalog {
        UpgradeCatalog::from_definitions([crate::upgrades::UpgradeDef {
            upgrade_id: 1,
            slug: "claws".to_owned(),
            name: "claws".to_owned(),
            display_name: "claws".to_owned(),
            faction: sim_types::FactionId(0),
            level: 1,
            mineral_cost: 0,
            gas_cost: 0,
            research_ticks: 1,
            researched_at: "lab".to_owned(),
            requires_structures: Vec::new(),
            effects: vec![UpgradeEffect::ModifyModeMotion {
                target_slug: slug.to_owned(),
                mode_name: "dug".to_owned(),
                max_speed_delta: SimScalar::from_num(speed),
                acceleration_delta: SimScalar::from_num(accel),
                collision_class: None,
            }],
        }])
        .expect("invariant: one upgrade is a valid catalog")
    }

    #[test]
    fn a_mode_motion_adds_only_once_researched_and_only_in_its_mode() {
        let catalog = sim_fixtures_free_catalog();
        let arch = digger(0.0);
        let unlocks = unlocks(&arch.slug, 0.25, 2.0);
        let mut state = PlayerUpgradeState::new();
        state.unit_stat_modifiers.insert(
            arch.slug.clone(),
            sim_types::UnitStatDeltas {
                move_speed_delta: SimScalar::from_num(0.5),
                ..Default::default()
            },
        );
        let dug = arch.get_mode("dug");
        let before = stance_motion_with_state(&catalog, &unlocks, &state, &arch, dug)
            .expect("representable");
        assert_eq!(
            before.max_speed,
            SimScalar::ZERO,
            "ModifyUnitStat skips a moving mode"
        );
        state.completed_upgrade_slugs.insert("claws".to_owned());
        let after = stance_motion_with_state(&catalog, &unlocks, &state, &arch, dug)
            .expect("representable");
        assert_eq!(after.max_speed, SimScalar::from_num(0.25));
        assert_eq!(after.stance_speed, SimScalar::from_num(0.25));
        let authored = arch.locomotion_in(dug);
        assert_eq!(
            after.acceleration,
            authored.acceleration + SimScalar::from_num(2)
        );
        assert_eq!(
            after.deceleration,
            authored.deceleration + SimScalar::from_num(2)
        );
        let default = stance_motion_with_state(&catalog, &unlocks, &state, &arch, None)
            .expect("representable");
        assert_eq!(
            default.max_speed,
            arch.default_locomotion().max_speed + SimScalar::from_num(0.5),
            "the default stance keeps ModifyUnitStat and takes no mode motion"
        );
        assert_eq!(default.stance_speed, arch.default_locomotion().max_speed);
    }

    #[test]
    fn a_negative_authored_speed_is_refused() {
        let catalog = sim_fixtures_free_catalog();
        let arch = digger(-0.1);
        let unlocks = UpgradeCatalog::default();
        let state = PlayerUpgradeState::new();
        assert_eq!(
            stance_motion_with_state(&catalog, &unlocks, &state, &arch, arch.get_mode("dug")),
            Err(MovementMathError::NegativeSpeed)
        );
    }
}
