//! # Target Availability, Acquisition and Combat Retaliation
//!
//! Decides who shoots at whom. This module owns tick phase 4 (automatic acquisition), the
//! one availability gate every attack stage consults, and the reaction of units to damage.
//!
//! ## How it fits
//! Acquisition runs after vision and before movement, so pursuit acts on this tick's targets.
//! Orders it creates carry [`AttackOrigin::Acquired`]; [`crate::combat_resolution`] then fires
//! at whatever the orders and `Entity::current_target` name.
//!
//! ## Invariants Maintained
//! 1. Player orders are never rewritten: only [`AttackOrigin::Acquired`] attacks are replaced,
//!    and an explicit attack ends only when it can no longer be carried out.
//! 2. A holding or immobile unit, a unit tracking a target outside an attack order (plan
//!    `2026-11-23-turret-wind-up` D-4), and a unit choosing its weapon's own target inside an
//!    attack order (plan `2026-11-24-fire-rules` D-5), only considers targets its weapon reaches
//!    from where it stands. Acquisition never moves a unit off a hold order and never changes the
//!    order of a unit it tracks for: only its `current_target`, and only for a weapon whose data
//!    lets it fire under that order. An own weapon target (`Entity::weapon_target`) changes
//!    neither the order nor `current_target`, so pursuit keeps chasing the order's target; it
//!    exists only while that target cannot be worked, and for a chasing unit only with a weapon
//!    that fires while moving. The enemy a turret tracks (`SimWorld::tracked_targets`, plan
//!    `2026-11-26-turret-tracking-weapon` D-3) is chosen the same way, from where the unit
//!    stands, only for a weapon whose turret tracks any enemy and only while the unit's own
//!    weapon has no workable target; it is chosen anew every tick, released for every unit this
//!    phase skips, and changes no order, `current_target` or own weapon target.
//! 3. Candidates are ranked by [`TargetPriorityKey`], so the choice is deterministic. As in
//!    `StarCraft` II (Liquipedia "Automatic Targeting"), a unit keeps a target while it is valid
//!    and inside weapon reach, unless a candidate of higher rank (threat, then attack target
//!    priority) is in scan range; once the target is lost or out of reach, the unit takes the
//!    best candidate by the whole key; among equals, the archetype's tie-break decides (closest,
//!    least turning, or closest to the previous target).
//!    Whenever an automatic choice is made from the scan (a unit seeking a target, or an
//!    automatic chase that re-sorts), a candidate inside weapon reach from where the unit stands
//!    goes before one outside it among the candidates of the top rank: the choice is the best by
//!    the whole key among the in-reach candidates when one of them has the rank of the scan's
//!    best, otherwise the scan's best (rule `D-H29`, plan `2026-11-28-unified-crowd-horizon`
//!    Amendment 58, §62.2; `StarCraft` II 5.0.14 sets `ContinuousScan` on no unit weapon the
//!    catalog models, so a chase switches when a candidate enters weapon range, §31.5). Rank still
//!    decides before reach, so reach never lifts a lower rank over a higher one.
//!    Under `MovementPipeline::Horizon` an automatic chase that is not in reach, with a weapon
//!    against its target that is not a melee weapon, keeps its target until a candidate enters
//!    weapon reach, the target is lost, or the target leaves the reach it was in (rule `D-H11′`,
//!    plan `2026-11-28-unified-crowd-horizon` Amendment 28; [`SimWorld::keeps_non_melee_chase`]):
//!    `StarCraft` II 5.0.14's scan range bounds acquisition, not the chase.
//! 4. Damage from a unit's own side never causes retaliation, flight or alerts.
//! 5. Scan range, like weapon reach, is measured between the two units' edges: the centre
//!    distance minus both collision radii (`StarCraft` II `MinScanRange`, Q0057). A weapon
//!    scans at least to its own effective range.
//! 6. Weapons strike only what their player sees ([`SimWorld::passes_weapon_filters`], 5.0.14
//!    `TargetFilters Visible`); pursuit's gate, [`SimWorld::is_entity_available_for_combat`], does
//!    not ask for vision (plan `2026-11-24-weapon-validation` D-3, B-195). An automatic attack
//!    whose target is lost to fog gives way to the best seen candidate or, with none, is dropped
//!    so that the order below it resumes (D-5, Q0106 part 2's answer (a)).
//! 7. A player's attack order remembers where its player last saw the target
//!    (`MovementMemory::last_seen`), written here from this tick's vision before movement reads
//!    it: movement walks a unit whose target is lost to fog to that point, where the order ends
//!    (plan `2026-11-24-weapon-validation` Amendment 2, B-195, Q0106 part 1 (a)).
//! 8. An automatic choice (seek, hold, track, a weapon's own target, a tracked turret target, an
//!    answer to a call for help) never takes a target whose attributes the weapon it would use
//!    excludes from acquisition (`WeaponSpec::acquire_excludes`, 5.0.14 `AcquireFilters`) while
//!    no exclusion is lifted for the unit ([`SimWorld::acquire_lifted`]); an automatic attack on
//!    such a target is dropped at the next acquisition. A player's attack order is never touched
//!    (plan `2026-12-07-autocast-toggle` Amendment 1, D-A4; Q0199 (a), answered).

use crate::catalog::{AcquireLevel, AcquireTieBreak, UnitArchetype, WeaponSpec};
use crate::combat::{fires_without_attack_order, weapon_aim, TargetPriorityKey};
use crate::entity::Entity;
use crate::weapon_timing::SimulationDiagnostic;
use crate::world::SimWorld;
use sim_map::{PlayerVisionMap, SimMap};
use sim_types::{
    AllowedMovement, AttackOrigin, AutocastKey, EntityId, FollowKind, PerPlayer, PlayerId,
    SimAngle, SimScalar, SimVec2, Tick, UnitOrder, VisibilityState,
};
use std::collections::BTreeMap;

/// Radius within which a unit under attack calls allies for help, squared, in world units
/// (centre to centre; [`SimWorld::call_for_help`]). Not in the 5.0.14 data copies the project holds
/// (plan `2026-11-28-unified-crowd-horizon` §18.3, D10): the project's value, B-13.
const CALL_FOR_HELP_RADIUS_SQ: i32 = 25;

/// Distance a helpless unit flees from its attacker, in world units.
const HELPLESS_FLEE_DISTANCE: i32 = 5;

/// What acquisition may do for a unit, given its front order.
#[derive(Clone, Copy)]
enum Engagement {
    /// Idle or attack-moving: any visible enemy may become an acquired attack order.
    Seek,
    /// Holding: `current_target` tracks an enemy in reach; the order never changes.
    Hold,
    /// Under an automatic attack, which a better target may replace.
    Acquired(EntityId),
    /// Under a player's attack order, which only impossibility ends.
    Explicit(EntityId),
    /// Under an order that is no attack, with a weapon that may fire under it
    /// ([`fires_without_attack_order`]; `walking` is whether the order walks the unit):
    /// `current_target` tracks an enemy that weapon reaches from where the unit is, as for a
    /// holder; the order never changes (plan `2026-11-23-turret-wind-up` D-4).
    Track {
        /// Whether the unit's front order walks it ([`Entity::order_walks`]).
        walking: bool,
    },
    /// The front order leaves no room for automatic targeting.
    Busy,
}

/// The acquisition outcome for one unit, applied after the read-only scan.
#[derive(Clone, Copy)]
pub(crate) enum Acquisition {
    /// Attack this enemy.
    Engage(EntityId),
    /// Forget the target of a holding or tracking unit, which left its reach.
    ReleaseHoldTarget,
    /// End an attack order an immobile unit can never carry out.
    AbandonAttack,
    /// Record where the unit's current target stands, for the tie-break
    /// [`AcquireTieBreak::ClosestToPrevious`].
    RememberTarget(SimVec2),
    /// Let the unit's weapon work against this enemy while its attack order's target cannot be
    /// worked ([`Entity::weapon_target`], plan `2026-11-24-fire-rules` D-5).
    SetWeaponTarget(EntityId),
    /// Forget the unit's own weapon target.
    ReleaseWeaponTarget,
    /// Let the unit's turret track this enemy while its weapon leaves the turret free
    /// ([`SimWorld::tracked_targets`], plan `2026-11-26-turret-tracking-weapon` D-3).
    SetTrackedTarget(EntityId),
    /// Forget the enemy the unit's turret tracks.
    ReleaseTrackedTarget,
    /// Record what the unit's player sees of the target of its player's attack order: where it
    /// stands when seen, `None` when not ([`crate::entity::MovementMemory::sight`], plan
    /// `2026-11-24-weapon-validation` Amendment 2, B-195).
    Sight(EntityId, Option<SimVec2>),
}

/// Facts about the whole catalog that every unit's acquisition reads, gathered once per tick.
#[derive(Clone, Copy)]
struct CatalogBounds {
    /// The highest attack target priority of any archetype.
    top_priority: u8,
    /// The largest collision radius of any archetype, in world units: how far beyond a scan
    /// range a candidate's centre can lie while its edge is inside it.
    largest_radius: SimScalar,
}

/// Where one unit's neighbourhood scan looks.
#[derive(Clone, Copy)]
struct ScanScope {
    /// Whether the unit stays where it stands (holding or immobile), or tracks outside an attack
    /// order, so only enemies inside its weapon reach qualify.
    stationary: bool,
    /// Under [`Engagement::Track`], whether the order walks the unit: only enemies whose plane
    /// the unit meets with a weapon that may fire under that order qualify. `None` otherwise.
    tracking: Option<bool>,
    /// For a scan for the unit's own weapon target inside an attack order: only enemies whose
    /// plane the unit meets with a weapon that may fire at other targets (and, while the unit
    /// chases, fires while moving) qualify, ranked from the order's target. `None` otherwise.
    own_target: Option<OwnTargetScan>,
    /// For a scan for the enemy a turret tracks: only enemies whose plane the unit meets with a
    /// weapon whose turret tracks any enemy qualify (plan `2026-11-26-turret-tracking-weapon`
    /// D-3).
    tracked: bool,
    /// Whether no acquisition exclusion is in force for the unit ([`SimWorld::acquire_lifted`]):
    /// when `false`, an enemy whose attributes the chosen weapon's `acquire_excludes` names does
    /// not qualify (plan `2026-12-07-autocast-toggle` Amendment 1, D-A4).
    lifted: bool,
    /// The catalog's largest collision radius in world units ([`CatalogBounds::largest_radius`]).
    largest_radius: SimScalar,
}

/// The licence and anchor of a scan for a unit's own weapon target (plan
/// `2026-11-24-fire-rules` D-5).
#[derive(Clone, Copy)]
struct OwnTargetScan {
    /// Whether the unit chases its order's target (mobile, the target out of reach): only a
    /// weapon that fires while moving may then fire at another enemy.
    chasing: bool,
    /// Where the order's target stands, world units: "the previous target" of the tie-break
    /// [`AcquireTieBreak::ClosestToPrevious`] (5.0.14's `ByDistanceFromTarget`).
    anchor: SimVec2,
}

impl OwnTargetScan {
    /// Whether `weapon` may fire at another enemy under this scan.
    fn licenses(self, weapon: &WeaponSpec) -> bool {
        weapon.fires_at_other_targets
            && (!self.chasing || weapon.allowed_movement == AllowedMovement::Moving)
    }
}

/// Best candidates from one neighbourhood scan.
#[derive(Clone, Copy, Default)]
struct ScanResult {
    /// Top-ranked candidate.
    best: Option<TargetPriorityKey>,
    /// The unit's current target, if it is still a candidate.
    current: Option<TargetPriorityKey>,
    /// Top-ranked candidate among those the unit's weapon reaches from where it stands
    /// ([`within_weapon_reach`]); rule `D-H29` prefers it within the top rank.
    best_in_reach: Option<TargetPriorityKey>,
}

impl ScanResult {
    /// The candidate an automatic choice from this scan takes (rule `D-H29`, plan
    /// `2026-11-28-unified-crowd-horizon` §62.2): the best in weapon reach when it has the rank of
    /// the best (within the top rank a candidate in reach goes first), otherwise the best; `None`
    /// when the scan found no candidate.
    fn choice(self) -> Option<TargetPriorityKey> {
        let best = self.best?;
        Some(
            self.best_in_reach
                .filter(|in_reach| in_reach.rank() == best.rank())
                .unwrap_or(best),
        )
    }
}

/// Whether a weapon of effective range `range` reaches a target whose centre lies `distance` from
/// its unit's, both radii together being `radii` and its minimum range `min_range` (all world
/// units): edge to edge within the range and, for a weapon with a minimum range, not inside it.
/// The one reach test of [`SimWorld::reaches_from_here`] and of the scan's in-reach candidate
/// (rule `D-H29`, plan `2026-11-28-unified-crowd-horizon` §62.2 item 5).
fn within_weapon_reach(
    distance: SimScalar,
    range: SimScalar,
    radii: SimScalar,
    min_range: SimScalar,
) -> bool {
    distance <= range + radii && (min_range <= SimScalar::ZERO || distance >= min_range + radii)
}

impl SimWorld {
    /// Whether an entity can take damage at all: alive, not hidden (carried, or inside a
    /// structure while it gathers; plan `2026-11-24-hidden-harvesters` D-4) and not invulnerable.
    ///
    /// Area damage uses this gate alone, because a blast needs no aim: it reaches cloaked
    /// units whether or not anyone detects them.
    #[must_use]
    #[inline]
    pub(crate) fn is_damageable(target: &Entity) -> bool {
        target.is_alive()
            && !target.is_hidden()
            && !target.is_invulnerable
            // A status's invulnerability (plan `2026-12-15-hellbat-archon-battlecruiser` D-8).
            && !target.status_modifiers().invulnerable
    }

    /// Whether `viewer` sees the enemy `target`: a viewer without a vision map sees everything;
    /// otherwise the target's cell is `Visible` to the viewer, or the target's own attacks reveal
    /// it to the viewer (plan `2026-11-23-vision-and-detection` D-5). Concealment is not judged
    /// here: a concealed target still needs [`Self::is_cloak_revealed`].
    #[must_use]
    pub(crate) fn sees_enemy(
        map: &SimMap,
        vision_maps: &PerPlayer<PlayerVisionMap>,
        viewer: PlayerId,
        target: &Entity,
    ) -> bool {
        Self::sees_point(
            map,
            vision_maps,
            viewer,
            target.position,
            target.is_attack_revealed_to(viewer),
        )
    }

    /// Whether `viewer`'s interface shows the enemy `target` itself: `viewer` sees it
    /// ([`Self::sees_enemy`]: its cell `Visible`, or attack-revealed) and it is either
    /// unconcealed or cloak-revealed to `viewer` ([`Self::is_cloak_revealed`]). The rule the
    /// client's fog copies; the attack snapshot's record and drop rules read it, and nothing
    /// else (plan `2026-11-24-attacker-snapshot` D-2). Whether `target` lives or is hidden is
    /// the caller's question.
    #[must_use]
    pub(crate) fn shown_to(
        map: &SimMap,
        vision_maps: &PerPlayer<PlayerVisionMap>,
        viewer: PlayerId,
        target: &Entity,
    ) -> bool {
        Self::sees_enemy(map, vision_maps, viewer, target)
            && (!target.is_concealed()
                || Self::is_cloak_revealed(
                    map,
                    vision_maps,
                    viewer,
                    target.position,
                    target.is_attack_revealed_to(viewer),
                ))
    }

    /// The rule of [`Self::sees_enemy`] for an enemy at `position` (world units) that is
    /// `attack_revealed` to `viewer` or not, for callers holding a snapshot rather than the
    /// entity.
    #[must_use]
    pub(crate) fn sees_point(
        map: &SimMap,
        vision_maps: &PerPlayer<PlayerVisionMap>,
        viewer: PlayerId,
        position: SimVec2,
        attack_revealed: bool,
    ) -> bool {
        let Some(vision) = vision_maps.get(viewer) else {
            return true;
        };
        attack_revealed
            || map
                .world_to_cell(position)
                .is_ok_and(|(cx, cy)| vision.visibility_at(cx, cy) == VisibilityState::Visible)
    }

    /// The weapon filter: whether a weapon of `attacker_owner` may start, land or keep a strike
    /// on `target`. It passes [`Self::is_entity_targetable`] (alive, unloaded, vulnerable and, if
    /// concealed, detected) and `attacker_owner` sees it ([`Self::sees_enemy`]: its cell
    /// `Visible`, or attack-revealed). 5.0.14's `CWeapon` default `TargetFilters Visible;-`
    /// (`core` WeaponData:29), which every one of the 146 `TargetFilters` rows keeps (plan
    /// `2026-11-24-weapon-validation` D-3, S4).
    #[must_use]
    pub(crate) fn passes_weapon_filters(
        target: &Entity,
        map: &SimMap,
        vision_maps: &PerPlayer<PlayerVisionMap>,
        attacker_owner: PlayerId,
    ) -> bool {
        Self::is_entity_targetable(target, map, vision_maps, attacker_owner)
            && Self::sees_enemy(map, vision_maps, attacker_owner, target)
    }

    /// [`Self::passes_weapon_filters`] for the entity `target_id`; `false` when it does not
    /// exist.
    #[must_use]
    pub(crate) fn is_weapon_target_available(
        &self,
        attacker_owner: PlayerId,
        target_id: EntityId,
    ) -> bool {
        self.entities.get(&target_id).is_some_and(|target| {
            Self::passes_weapon_filters(target, &self.map, &self.vision_maps, attacker_owner)
        })
    }

    /// Whether `target_id` is lost to `viewer`'s fog: it exists and passes
    /// [`Self::is_entity_targetable`] but `viewer` does not see it (plan
    /// `2026-11-24-weapon-validation` D-5).
    fn is_lost_to_fog(&self, viewer: PlayerId, target_id: EntityId) -> bool {
        self.entities.get(&target_id).is_some_and(|target| {
            Self::is_entity_targetable(target, &self.map, &self.vision_maps, viewer)
                && !Self::sees_enemy(&self.map, &self.vision_maps, viewer, target)
        })
    }

    /// The attack gate for an already resolved entity; see
    /// [`Self::is_entity_available_for_combat`] for its meaning.
    #[must_use]
    pub(crate) fn is_entity_targetable(
        target: &Entity,
        map: &SimMap,
        vision_maps: &PerPlayer<PlayerVisionMap>,
        attacker_owner: PlayerId,
    ) -> bool {
        // An untargetable unit is lost as a vanished target (plan
        // `2026-12-15-hellbat-archon-battlecruiser` D-8).
        if !Self::is_damageable(target) || target.status_modifiers().untargetable {
            return false;
        }
        !target.is_concealed()
            || Self::is_cloak_revealed(
                map,
                vision_maps,
                attacker_owner,
                target.position,
                target.is_attack_revealed_to(attacker_owner),
            )
    }

    /// Whether `viewer` sees the concealed unit at `position` (world units) and detects it: its
    /// cell is `Visible` to `viewer` or it is `attack_revealed` to `viewer` (plan
    /// `2026-11-23-vision-and-detection` D-5), and its cell is detected. Detection alone is not
    /// sight, and the reveal never gives detection (owner answer Q0101 2(b); plan
    /// `2026-11-24-owner-answers-cliff-and-vision` D-4). A viewer without a vision map detects
    /// nothing.
    #[must_use]
    pub(crate) fn is_cloak_revealed(
        map: &SimMap,
        vision_maps: &PerPlayer<PlayerVisionMap>,
        viewer: PlayerId,
        position: SimVec2,
        attack_revealed: bool,
    ) -> bool {
        let Some(vision) = vision_maps.get(viewer) else {
            return false;
        };
        Self::sees_point(map, vision_maps, viewer, position, attack_revealed)
            && map
                .world_to_cell(position)
                .is_ok_and(|(cx, cy)| vision.is_detected(cx, cy))
    }

    /// Checks whether an entity is available to be tracked, acquired, or hit in combat
    /// by an attacker belonging to `attacker_owner` without whole-struct borrowing.
    #[must_use]
    pub fn is_target_available_for_combat(
        entities: &BTreeMap<EntityId, Entity>,
        map: &SimMap,
        vision_maps: &PerPlayer<PlayerVisionMap>,
        attacker_owner: PlayerId,
        target_id: EntityId,
    ) -> bool {
        entities.get(&target_id).is_some_and(|target| {
            Self::is_entity_targetable(target, map, vision_maps, attacker_owner)
        })
    }

    /// Checks whether an entity is available to be tracked, acquired, or hit in combat
    /// by an attacker belonging to `attacker_owner`.
    ///
    /// An entity is available if and only if:
    /// - It exists and is alive (`hp > 0`),
    /// - It is not hidden: loaded in a transport craft, or inside a structure while it gathers,
    /// - It is not invulnerable (e.g. stasis, phase shift),
    /// - If cloaked, the attacker's player possesses active detector vision at the entity's map cell.
    #[must_use]
    #[inline]
    pub fn is_entity_available_for_combat(
        &self,
        attacker_owner: PlayerId,
        target_id: EntityId,
    ) -> bool {
        Self::is_target_available_for_combat(
            &self.entities,
            &self.map,
            &self.vision_maps,
            attacker_owner,
            target_id,
        )
    }

    /// Triggers combat retaliation aggro and allied call-for-help ([`Self::call_for_help`]) when a
    /// unit sustains damage.
    ///
    /// If the victim is idle, mobile, and cannot retaliate against the attacker (e.g. ground vs air,
    /// unarmed, or attacker is untargetable/undetected), the victim automatically flees directly
    /// away from the threat origin. Damage from the victim's own side changes nothing.
    pub fn apply_combat_retaliation(&mut self, victim_id: EntityId, attacker_id: EntityId) {
        if let Err(source) = self.validate_transport_links() {
            self.report_transport_invariant(source);
            return;
        }
        self.apply_combat_retaliation_prevalidated(victim_id, attacker_id);
    }

    // Called from valid combat/effect phases; no relation fields are mutated.
    pub(crate) fn apply_combat_retaliation_prevalidated(
        &mut self,
        victim_id: EntityId,
        attacker_id: EntityId,
    ) {
        let attacker_id = self.answered_attacker(attacker_id);
        let Some(victim) = self.entities.get(&victim_id).filter(|v| !v.is_hidden()) else {
            return;
        };
        let Some(attacker) = self.entities.get(&attacker_id).filter(|a| a.is_alive()) else {
            return;
        };
        if attacker.owner == victim.owner {
            return;
        }
        let Ok(attacker_arch) = self.catalog.get(attacker.unit_type_id) else {
            return;
        };
        let Ok(victim_arch) = self.catalog.get(victim.unit_type_id) else {
            return;
        };

        let victim_owner = victim.owner;
        let victim_pos = victim.position;
        let attacker_pos = attacker.position;
        let attacker_targetable = self.is_attacker_visible_to(victim_owner, attacker);
        let victim_can_hit = attacker_targetable
            && victim_arch
                .weapon_against(attacker.combat_plane(attacker_arch), None)
                .is_some_and(|w| w.target_flags.intersects(attacker_arch.attributes));
        let helpless = !victim_can_hit
            && matches!(victim.order_queue.front(), None | Some(UnitOrder::Idle))
            && !victim.is_holding_position
            && !victim.is_immobile
            && self.stance_speed_positive(victim, victim_arch);

        if helpless {
            self.flee_from_attacker(victim_id, attacker_pos);
        }
        // If attacker is not targetable, nearby allies cannot target it either
        if attacker_targetable {
            self.call_for_help(victim_id, victim_owner, victim_pos, attacker_id);
        }
    }

    /// The responses of spell damage (plan `2026-11-10-spellcaster-mechanics` D-9): with
    /// `flee`, an idle victim that cannot hit the caster (or has none to hit) and may move
    /// flees from `source_point`; with `acquire`, the victim and the allies answering its call
    /// for help ([`Self::call_for_help`]) attack the caster when they see it. Own and allied
    /// casters raise nothing.
    pub(crate) fn apply_spell_responses(
        &mut self,
        victim_id: EntityId,
        caster: Option<EntityId>,
        source_point: SimVec2,
        responses: sim_types::DamageResponses,
    ) {
        let Some(victim) = self
            .entities
            .get(&victim_id)
            .filter(|v| v.is_alive() && !v.is_hidden())
        else {
            return;
        };
        let Ok(victim_arch) = self.catalog.get(victim.unit_type_id) else {
            return;
        };
        let attacker = caster
            .map(|id| self.answered_attacker(id))
            .and_then(|id| self.entities.get(&id).map(|a| (id, a)))
            .filter(|(_, a)| a.is_alive() && a.owner != victim.owner);
        let visible = attacker.filter(|(_, a)| self.is_attacker_visible_to(victim.owner, a));
        let can_hit = visible.is_some_and(|(_, a)| {
            self.catalog.get(a.unit_type_id).is_ok_and(|attacker_arch| {
                victim_arch
                    .weapon_against(a.combat_plane(attacker_arch), None)
                    .is_some_and(|w| w.target_flags.intersects(attacker_arch.attributes))
            })
        });
        let helpless = !can_hit
            && matches!(victim.order_queue.front(), None | Some(UnitOrder::Idle))
            && !victim.is_holding_position
            && !victim.is_immobile
            && self.stance_speed_positive(victim, victim_arch);
        let owner = victim.owner;
        let position = victim.position;
        let visible = visible.map(|(id, _)| id);
        if responses.flee && helpless {
            self.flee_from_attacker(victim_id, source_point);
        }
        if let (true, Some(attacker_id)) = (responses.acquire, visible) {
            self.call_for_help(victim_id, owner, position, attacker_id);
        }
    }

    /// The unit a struck victim answers for an attack by `attacker`: the attacker itself, or,
    /// when it fires from cargo, its carrier (plan `2026-12-09-bunker-garrison` D-9, Q0201 U-12):
    /// the victim flees from, and calls help against, the Bunker. Kill credit and the strike's
    /// source stay the attacker's.
    fn answered_attacker(&self, attacker: EntityId) -> EntityId {
        self.entities
            .get(&attacker)
            .filter(|entity| entity.fires_from_cargo())
            .and_then(Entity::transport_carrier)
            .unwrap_or(attacker)
    }

    /// Whether `viewer` sees `attacker` well enough to shoot back at it.
    fn is_attacker_visible_to(&self, viewer: PlayerId, attacker: &Entity) -> bool {
        if attacker.is_hidden() {
            return false;
        }
        if self.vision_maps.get(viewer).is_none() {
            return true;
        }
        Self::sees_enemy(&self.map, &self.vision_maps, viewer, attacker)
            && (!attacker.is_concealed()
                || Self::is_cloak_revealed(
                    &self.map,
                    &self.vision_maps,
                    viewer,
                    attacker.position,
                    attacker.is_attack_revealed_to(viewer),
                ))
    }

    /// Sends a helpless victim directly away from its attacker.
    fn flee_from_attacker(&mut self, victim_id: EntityId, attacker_pos: SimVec2) {
        let flee = self.compute_entity_flee_destination_prevalidated(
            victim_id,
            attacker_pos,
            SimScalar::from_i32(HELPLESS_FLEE_DISTANCE),
        );
        match flee {
            Err(source) => self
                .tick_diagnostics
                .push(SimulationDiagnostic::MovementInvariant {
                    tick: Tick(self.current_tick),
                    source,
                }),
            Ok(Some(flee_target)) => {
                if let Some(victim) = self.entities.get_mut(&victim_id) {
                    victim.order_queue.clear();
                    victim.enqueue_order(UnitOrder::Move {
                        target: flee_target,
                    });
                    victim.current_funnel_waypoints.clear();
                    victim.current_target = None;
                    victim.weapon_target = None;
                }
            }
            Ok(None) => {}
        }
    }

    /// The call for help of a struck unit (plan `2026-11-28-unified-crowd-horizon` Amendment 14,
    /// `D-H7r`, with Amendment 15's predicate `D-H7r′`, §19.6–§19.7 and §22.7): the victim answers its attacker when it stands idle, and every ally within
    /// [`CALL_FOR_HELP_RADIUS_SQ`] of the victim (world units squared, centre to centre) that can
    /// acquire by itself answers too.
    ///
    /// `StarCraft` II 5.0.14 (plan §18.3): weapon damage built on the `DU_WEAP` template, and the
    /// weapon area search `EA_WEAP`, set the search flag `CallForHelp`, which "causes enemy units hit
    /// by the attack to recruit nearby units to help kill their attacker" (D1, D2, D7); a unit's
    /// `Response` defaults to `Acquire` (D4, D6); the recruits answer through weapon acquisition
    /// (D8), which runs only for a unit that is scanning: stopped, attack-moving or Scan Moving,
    /// holding or patrolling (D9). So an ally answers when it is alive, not hidden, mobile, not
    /// holding (a holder never moves, and acquisition already gives it every enemy in weapon
    /// reach), its front order is one acquisition classes as seeking (empty, `Idle`,
    /// `AttackMove`, or a Scan Move: `Follow` of kind `AcquireMove`), and a weapon of it can strike
    /// the attacker. `current_target` is not read: an attack puts its order in front, so a unit
    /// already attacking is not seeking, and `current_target` could name an attack that had
    /// ended (B-295, now fixed), which `D-H7r`'s first predicate wrongly read as engaged. It is committed through [`Self::engage_remembering`], so an
    /// attack-mover keeps its order behind the attack, which resumes when the attack ends, and
    /// the Horizon pipeline's `left_target` bookkeeping applies.
    ///
    /// The victim's own response is the earlier one, unchanged: an idle or empty victim that may
    /// move and can strike the attacker takes the attack as its only order. A helpless victim's
    /// flight is decided by the caller. The radius is not in the 5.0.14 data copies the project
    /// holds (D10) and stays the project's (B-13).
    fn call_for_help(
        &mut self,
        victim_id: EntityId,
        owner: PlayerId,
        victim_pos: SimVec2,
        attacker_id: EntityId,
    ) {
        let Some((attacker_arch, attacker_plane)) = self.entities.get(&attacker_id).and_then(|a| {
            let arch = self.catalog.get(a.unit_type_id).ok()?;
            Some((arch, a.combat_plane(arch)))
        }) else {
            return;
        };
        let horizon = self
            .catalog
            .movement_rules()
            .contact()
            .pipeline
            .runs_horizon();
        let call_radius_sq = SimScalar::from_i32(CALL_FOR_HELP_RADIUS_SQ);
        let mut answering = std::mem::take(&mut self.scratch_neighbors);
        answering.clear();
        for (&id, entity) in &self.entities {
            if entity.owner != owner
                || !entity.is_alive()
                || entity.is_holding_position
                || entity.is_immobile
                || entity.is_hidden()
            {
                continue;
            }
            let Ok(arch) = self.catalog.get(entity.unit_type_id) else {
                continue;
            };
            let called = if id == victim_id {
                matches!(entity.order_queue.front(), None | Some(UnitOrder::Idle))
            } else {
                matches!(Self::engagement_of(entity, arch), Engagement::Seek)
                    && entity.position.distance_sq(victim_pos) <= call_radius_sq
            };
            // Plan `2026-12-07-autocast-toggle` Amendment 1, D-A4: an answer is an automatic
            // attack, so a weapon that excludes the attacker from acquisition does not answer.
            let can_answer = called
                && arch
                    .weapon_in_stance(attacker_plane, entity.stance_weapons(arch))
                    .is_some_and(|w| {
                        w.target_flags.intersects(attacker_arch.attributes)
                            && (!w.acquire_excludes.intersects(attacker_arch.attributes)
                                || self.acquire_lifted(entity, arch))
                    });
            if can_answer {
                answering.push(id);
            }
        }
        for &unit_id in &answering {
            let Some(unit) = self.entities.get_mut(&unit_id) else {
                continue;
            };
            if unit_id == victim_id {
                unit.order_queue.clear();
                unit.order_queue.push_back(UnitOrder::AttackTarget {
                    target: attacker_id,
                    origin: AttackOrigin::Acquired,
                });
                unit.current_target = Some(attacker_id);
                unit.weapon_target = None;
                unit.current_funnel_waypoints.clear();
            } else {
                Self::engage_remembering(unit, attacker_id, horizon);
            }
        }
        self.scratch_neighbors = answering;
    }

    /// Phase 4: Deterministic target acquisition.
    /// Direct phase callers must establish `validate_transport_links` beforehand;
    /// normal `step_into` establishes this precondition once for its phase sequence.
    pub fn acquire_targets(&mut self) {
        // Populate spatial hash grid with current entity positions, and list the garrisons
        // whose cargo fires and so ranks as a threat this tick (plan
        // `2026-12-09-bunker-garrison` Amendment 1, A1.2).
        self.spatial_hash.clear();
        self.transport.garrison_threats.clear();
        for (id, entity) in &self.entities {
            if !entity.is_hidden() {
                self.spatial_hash.insert(*id, entity.position);
            } else if let Some(entry) = Self::cargo_threat_entry(&self.catalog, entity) {
                self.transport.garrison_threats.push(entry);
            }
        }
        self.finish_garrison_threats();

        let mut acquisitions = std::mem::take(&mut self.scratch_acquisitions);
        acquisitions.clear();
        let mut neighbors = std::mem::take(&mut self.scratch_neighbors);
        let mut candidates = std::mem::take(&mut self.scratch_targets);
        let bounds = self.catalog.archetypes().fold(
            CatalogBounds {
                top_priority: 0,
                largest_radius: SimScalar::ZERO,
            },
            |bounds, archetype| CatalogBounds {
                top_priority: bounds.top_priority.max(archetype.attack_target_priority),
                largest_radius: bounds.largest_radius.max(archetype.collision_radius),
            },
        );
        for (&id, entity) in &self.entities {
            let arch = self.catalog.get(entity.unit_type_id);
            // An unpowered structure acquires nothing (plan
            // `2026-12-02-morphs-larva-warpin-power` D-12).
            let acquires = Self::acquires_for(entity) && !self.power.is_unpowered(id);
            let (Ok(arch), true) = (arch, acquires) else {
                // The tracked enemy never outlives the tick it was chosen in (plan
                // `2026-11-26-turret-tracking-weapon` D-2).
                if self.tracked_targets.get(id).is_some() {
                    acquisitions.push((id, Acquisition::ReleaseTrackedTarget));
                }
                continue;
            };
            if let Some(sighting) = self.sighting(entity, arch) {
                acquisitions.push((id, sighting));
            }
            let decision =
                self.decide_acquisition(entity, arch, bounds, &mut neighbors, &mut candidates);
            let order_kept = decision.is_none();
            let engages = matches!(decision, Some(Acquisition::Engage(_)));
            if let Some(decision) = decision.or_else(|| self.target_to_remember(entity, arch)) {
                acquisitions.push((id, decision));
            }
            let own = self.decide_weapon_target(
                entity,
                arch,
                order_kept,
                bounds.largest_radius,
                &mut neighbors,
                &mut candidates,
            );
            if let Some(own) = own {
                acquisitions.push((id, own));
            }
            let tracked = self.decide_tracked_target(
                entity,
                arch,
                engages,
                bounds.largest_radius,
                &mut neighbors,
                &mut candidates,
            );
            if let Some(tracked) = tracked {
                acquisitions.push((id, tracked));
            }
        }
        self.scratch_neighbors = neighbors;
        self.scratch_targets = candidates;

        let horizon = self
            .catalog
            .movement_rules()
            .contact()
            .pipeline
            .runs_horizon();
        for &(unit_id, decision) in &acquisitions {
            if let Some(unit) = self.entities.get_mut(&unit_id) {
                match decision {
                    Acquisition::Engage(target) => Self::engage_remembering(unit, target, horizon),
                    Acquisition::ReleaseHoldTarget => unit.current_target = None,
                    Acquisition::AbandonAttack => {
                        unit.order_queue.pop_front();
                        unit.current_target = None;
                        unit.weapon_target = None;
                    }
                    Acquisition::RememberTarget(position) => {
                        unit.previous_target_position = Some(position);
                    }
                    Acquisition::SetWeaponTarget(target) => unit.weapon_target = Some(target),
                    Acquisition::ReleaseWeaponTarget => unit.weapon_target = None,
                    Acquisition::SetTrackedTarget(target) => {
                        self.tracked_targets.set(unit_id, target);
                    }
                    Acquisition::ReleaseTrackedTarget => self.tracked_targets.release(unit_id),
                    Acquisition::Sight(target, seen_at) => unit.movement.sight(target, seen_at),
                }
            }
        }
        self.scratch_acquisitions = acquisitions;
    }

    /// What `entity`'s player sees this tick of the target of its player's attack order (plan
    /// `2026-11-24-weapon-validation` Amendment 2, B-195; Q0106 part 1 (a)): its position when the
    /// player sees it ([`Self::sees_enemy`]: the cell at its centre, Q0106 part 4 (a)), `None` when
    /// it is targetable but unseen, lost to fog. A target that is gone or unavailable for another
    /// reason (concealed, loaded) is pursuit's to end, so nothing is recorded for it.
    ///
    /// A follow of another player's unit records its sighting the same way (plan
    /// `2026-11-26-follow-order` D-5, D-6): "seen" is then what the player's interface shows
    /// ([`Self::shown_to`]), so a concealed, undetected target counts as lost.
    fn sighting(&self, entity: &Entity, arch: &UnitArchetype) -> Option<Acquisition> {
        if let Some(&UnitOrder::Follow { target, .. }) = entity.order_queue.front() {
            let followed = self.entities.get(&target)?;
            if followed.owner == entity.owner || !followed.is_alive() || followed.is_hidden() {
                return None;
            }
            let shown = Self::shown_to(&self.map, &self.vision_maps, entity.owner, followed);
            return Some(Acquisition::Sight(
                target,
                shown.then_some(followed.position),
            ));
        }
        let Engagement::Explicit(target_id) = Self::engagement_of(entity, arch) else {
            return None;
        };
        let target = self.entities.get(&target_id)?;
        if Self::sees_enemy(&self.map, &self.vision_maps, entity.owner, target) {
            Some(Acquisition::Sight(target_id, Some(target.position)))
        } else if Self::is_entity_targetable(target, &self.map, &self.vision_maps, entity.owner) {
            Some(Acquisition::Sight(target_id, None))
        } else {
            None
        }
    }

    /// Where `entity`'s current target stands, if its archetype breaks ties by the previous
    /// target's position and the target still exists.
    fn target_to_remember(&self, entity: &Entity, arch: &UnitArchetype) -> Option<Acquisition> {
        if arch.acquire_tie_break != AcquireTieBreak::ClosestToPrevious {
            return None;
        }
        let target = self.entities.get(&entity.current_target?)?;
        Some(Acquisition::RememberTarget(target.position))
    }

    /// The tie-break measure of `candidate` for `entity` (see [`TargetPriorityKey::tie_break`]),
    /// given the weapon it would use against the candidate and where the previous target stands
    /// for [`AcquireTieBreak::ClosestToPrevious`] (`previous`, world units).
    fn tie_break(
        entity: &Entity,
        arch: &UnitArchetype,
        weapon: &WeaponSpec,
        candidate: &Entity,
        previous: Option<SimVec2>,
    ) -> SimScalar {
        let distance_sq = entity.position.distance_sq(candidate.position);
        match arch.acquire_tie_break {
            AcquireTieBreak::Closest => distance_sq,
            AcquireTieBreak::LeastTurning => {
                let delta = candidate.position - entity.position;
                let bearing = SimAngle::atan2(delta.y, delta.x);
                let turn = weapon_aim(entity, weapon).diff(bearing).unsigned_abs();
                SimScalar::from_i32(i32::from(turn))
            }
            AcquireTieBreak::ClosestToPrevious => previous.map_or(distance_sq, |previous| {
                previous.distance_sq(candidate.position)
            }),
        }
    }

    /// Whether `entity` acquires no target on its own: an archetype with the defensive acquire
    /// level (`StarCraft` II's workers) acquires automatically only while it attack-moves
    /// (Liquipedia "Automatic Targeting", Notes). Idle or holding, it leaves enemies alone; an
    /// attack it already carries out goes on. A Scan Move on a unit is an attack-move here too
    /// (plan `2026-11-26-follow-order` D-6).
    fn holds_fire(entity: &Entity, arch: &UnitArchetype, engagement: Engagement) -> bool {
        arch.acquire_level == AcquireLevel::Defensive
            && matches!(engagement, Engagement::Seek | Engagement::Hold)
            && !matches!(
                entity.order_queue.front(),
                Some(
                    UnitOrder::AttackMove { .. }
                        | UnitOrder::Follow {
                            kind: FollowKind::AcquireMove,
                            ..
                        }
                )
            )
    }

    /// Classifies what acquisition may do for `entity` (of archetype `arch`). A Scan Move on a
    /// unit (`Follow` of kind `AcquireMove`) seeks like an attack-move; a plain follow is a move
    /// (plan `2026-11-26-follow-order` D-6).
    fn engagement_of(entity: &Entity, arch: &UnitArchetype) -> Engagement {
        match entity.order_queue.front() {
            None
            | Some(
                UnitOrder::Idle
                | UnitOrder::AttackMove { .. }
                | UnitOrder::Follow {
                    kind: FollowKind::AcquireMove,
                    ..
                },
            ) => Engagement::Seek,
            Some(UnitOrder::HoldPosition) => Engagement::Hold,
            Some(UnitOrder::AttackTarget { target, origin }) => match origin {
                AttackOrigin::Acquired => Engagement::Acquired(*target),
                AttackOrigin::Explicit => Engagement::Explicit(*target),
            },
            Some(_) => {
                let walking = entity.order_walks();
                let tracks = [
                    arch.ground_weapon.as_ref(),
                    arch.air_weapon.as_ref(),
                    arch.weapon.as_ref(),
                    entity.active_siege_weapon(),
                ]
                .into_iter()
                .flatten()
                .any(|weapon| fires_without_attack_order(weapon, walking));
                if tracks {
                    Engagement::Track { walking }
                } else {
                    Engagement::Busy
                }
            }
        }
    }

    /// Whether `entity` may work against `target` under `engagement`: always, except under
    /// [`Engagement::Track`], where the weapon it would use against `target`'s plane must be one
    /// that may fire under the unit's order.
    fn licensed(
        &self,
        engagement: Engagement,
        entity: &Entity,
        arch: &UnitArchetype,
        target: &Entity,
    ) -> bool {
        let Engagement::Track { walking } = engagement else {
            return true;
        };
        self.catalog
            .get(target.unit_type_id)
            .is_ok_and(|target_arch| {
                arch.weapon_in_stance(
                    target.combat_plane(target_arch),
                    entity.stance_weapons(arch),
                )
                .is_some_and(|weapon| fires_without_attack_order(weapon, walking))
            })
    }

    /// Whether no acquisition exclusion is in force for `entity` (of archetype `arch`): none of
    /// its weapons (its own, or its active siege weapon) excludes anything from acquisition
    /// (`WeaponSpec::acquire_excludes`), or its archetype declares the
    /// [`AutocastKey::AcquireExcluded`] autocast and the unit's switch for it is on (5.0.14's
    /// `VolatileBurstBuilding` behaviour swaps in the weapon without the exclusion; plan
    /// `2026-12-07-autocast-toggle` Amendment 1, D-A2, D-A4). Read once per scanning unit.
    #[must_use]
    pub(crate) fn acquire_lifted(&self, entity: &Entity, arch: &UnitArchetype) -> bool {
        let excludes = [
            arch.ground_weapon.as_ref(),
            arch.air_weapon.as_ref(),
            arch.weapon.as_ref(),
            entity.active_siege_weapon(),
        ]
        .into_iter()
        .flatten()
        .any(|weapon| !weapon.acquire_excludes.is_empty());
        !excludes
            || self
                .catalog
                .autocast_index(arch, AutocastKey::AcquireExcluded)
                .is_some_and(|index| entity.autocast().is_on(index))
    }

    /// Whether the weapon `entity` would use against `target` excludes `target`'s attributes
    /// from acquisition (`WeaponSpec::acquire_excludes`), regardless of the switch: the caller
    /// asks only while no exclusion is lifted ([`Self::acquire_lifted`]).
    fn acquire_excluded(&self, entity: &Entity, arch: &UnitArchetype, target: &Entity) -> bool {
        self.catalog
            .get(target.unit_type_id)
            .is_ok_and(|target_arch| {
                arch.weapon_in_stance(
                    target.combat_plane(target_arch),
                    entity.stance_weapons(arch),
                )
                .is_some_and(|weapon| weapon.acquire_excludes.intersects(target_arch.attributes))
            })
    }

    /// Whether `current`, the target of `entity`'s automatic engagement (`Acquired`, `Hold` or
    /// `Track`), is one its weapon may not acquire (plan `2026-12-07-autocast-toggle`
    /// Amendment 1, D-A4): such a target is never kept, and the attack is dropped when no
    /// candidate replaces it. A player's attack order is never excluded (A1.2 rule 3). The
    /// caller asks only while no exclusion is lifted ([`Self::acquire_lifted`]).
    fn automatic_target_excluded(
        &self,
        engagement: Engagement,
        entity: &Entity,
        arch: &UnitArchetype,
        current: Option<EntityId>,
    ) -> bool {
        matches!(
            engagement,
            Engagement::Acquired(_) | Engagement::Hold | Engagement::Track { .. }
        ) && current
            .and_then(|id| self.entities.get(&id))
            .is_some_and(|target| self.acquire_excluded(entity, arch, target))
    }

    /// Whether `entity`'s weapon can engage `target` from where it stands right now: in reach
    /// and, for a unit in a zoned mode, inside its zone ([`SimWorld::zone_admits`], plan
    /// `2026-12-08-liberator-defender-viking-landing` D-3: an anchored unit's attack on a unit
    /// it cannot engage ends, so does one on a unit outside the zone).
    fn reaches_from_here(&self, entity: &Entity, arch: &UnitArchetype, target: &Entity) -> bool {
        let Ok(target_arch) = self.catalog.get(target.unit_type_id) else {
            return false;
        };
        if !self.zone_admits(entity, arch, target) {
            return false;
        }
        let Some(weapon) = arch
            .weapon_in_stance(
                target.combat_plane(target_arch),
                entity.stance_weapons(arch),
            )
            .filter(|weapon| entity.weapon_usable(weapon))
        else {
            return false;
        };
        within_weapon_reach(
            entity.position.distance(target.position),
            self.entity_weapon_range_of(entity, weapon, arch),
            entity.firing_radius(arch) + target_arch.collision_radius,
            weapon.min_range,
        )
    }

    /// Whether `target`, held in reach by `entity`, is a threat of the catalog's highest attack
    /// target priority (`bounds.top_priority`) that `entity`'s primary weapon reaches: nothing
    /// can outrank it, so [`Self::decide_acquisition`] skips the scan.
    fn is_top_threat(
        &self,
        entity: &Entity,
        arch: &UnitArchetype,
        bounds: CatalogBounds,
        target: &Entity,
    ) -> bool {
        self.catalog
            .get(target.unit_type_id)
            .is_ok_and(|target_arch| {
                target_arch.attack_target_priority >= bounds.top_priority
                    && arch.primary_weapon_reaches(target.combat_plane(target_arch))
                    && self.threatens(target_arch, target, (arch, entity))
            })
    }

    /// Scans for a better target and returns what should change, without mutating.
    ///
    /// The scan's best is read through rule `D-H29` (plan `2026-11-28-unified-crowd-horizon`
    /// Amendment 58, §62.2; module invariant 3): when a candidate the unit's weapon reaches from
    /// where it stands has the rank of the scan's best, the best such candidate by the whole key
    /// stands in for the scan's best, and every later step (`D-H11′`'s keep, the in-reach keep
    /// against an equal, `D-H7e`, the engage) reads it. A held or tracked unit's scan admits only
    /// candidates in reach, so its choice is unchanged; a player's attack order returns before the
    /// scan. Basis (§31.5, §62.2 item 3): `StarCraft` II 5.0.14 sets `ContinuousScan` on no unit
    /// weapon the catalog models, so a chase switches when a candidate enters weapon range, and
    /// the acquisition sorts rank units outside weapon range after those inside it.
    ///
    // PERFORMANCE RATIONALE:
    // Why: The neighbourhood scan is the costliest step of this phase, and in a battle nearly
    // every unit is under an automatic attack.
    // What: A unit already engaging an in-reach threat of the catalog's highest attack target
    // priority (`top_priority`), for its primary weapon, skips the scan, because nothing can outrank it and an in-reach
    // target is never traded for an equal.
    // Trade-off: One pass over the catalog per tick and one threat test per engaged unit, for
    // far fewer scans.
    fn decide_acquisition(
        &self,
        entity: &Entity,
        arch: &UnitArchetype,
        bounds: CatalogBounds,
        neighbors: &mut Vec<EntityId>,
        candidates: &mut Vec<(TargetPriorityKey, EntityId)>,
    ) -> Option<Acquisition> {
        let engagement = Self::engagement_of(entity, arch);
        if Self::holds_fire(entity, arch, engagement) {
            return None;
        }
        let current = match engagement {
            Engagement::Busy => return None,
            Engagement::Seek => None,
            Engagement::Hold | Engagement::Track { .. } => entity.current_target,
            Engagement::Acquired(target) | Engagement::Explicit(target) => Some(target),
        };
        let lifted = self.acquire_lifted(entity, arch);
        let current_excluded =
            !lifted && self.automatic_target_excluded(engagement, entity, arch, current);
        let reachable_current = current
            .and_then(|id| self.entities.get(&id))
            .filter(|target| {
                !current_excluded
                    && Self::passes_weapon_filters(
                        target,
                        &self.map,
                        &self.vision_maps,
                        entity.owner,
                    )
                    && self.reaches_from_here(entity, arch, target)
                    && self.licensed(engagement, entity, arch, target)
            });

        if matches!(engagement, Engagement::Explicit(_)) {
            let abandoned = entity.stands_fast() && reachable_current.is_none();
            return abandoned.then_some(Acquisition::AbandonAttack);
        }
        if reachable_current.is_some_and(|target| self.is_top_threat(entity, arch, bounds, target))
        {
            return None;
        }

        let stationary = entity.stands_fast()
            || matches!(engagement, Engagement::Hold | Engagement::Track { .. });
        let tracking = match engagement {
            Engagement::Track { walking } => Some(walking),
            _ => None,
        };
        let scan = self.scan_candidates(
            entity,
            arch,
            current,
            ScanScope {
                stationary,
                tracking,
                own_target: None,
                tracked: false,
                lifted,
                largest_radius: bounds.largest_radius,
            },
            neighbors,
            candidates,
        );
        let Some(best) = scan.choice() else {
            return self.without_candidate(
                engagement,
                entity,
                reachable_current.is_some(),
                current_excluded,
            );
        };
        if self.keeps_non_melee_chase(
            entity,
            arch,
            engagement,
            reachable_current.is_some(),
            best.entity_id,
        ) {
            return None;
        }
        if current == Some(best.entity_id) {
            return None;
        }
        // A valid target in reach is kept unless a candidate outranks it.
        let outranked = scan.current.is_none_or(|held| best.rank() > held.rank());
        if reachable_current.is_some() && !outranked {
            return None;
        }
        // Under `MovementPipeline::Horizon`, an out-of-range automatic chase whose frontier slot
        // is on its valid equal-rank target keeps it while `best`, not inside weapon reach, is
        // the enemy the chase last left (`MovementMemory::left_target`); any other `best`
        // replaces it as above (plan `2026-11-28-unified-crowd-horizon` Amendment 7, `D-H7e`).
        if self
            .catalog
            .movement_rules()
            .contact()
            .pipeline
            .runs_horizon()
            && matches!(engagement, Engagement::Acquired(_))
            && !outranked
            && current.is_some_and(|cur| entity.movement.slot.is_some_and(|s| s.target == cur))
            && entity.movement.left_target == Some(best.entity_id)
            && self
                .entities
                .get(&best.entity_id)
                .is_none_or(|cand| !self.reaches_from_here(entity, arch, cand))
        {
            return None;
        }
        Some(Acquisition::Engage(best.entity_id))
    }

    /// Whether `entity`'s automatic chase of its held target is kept against the scan's `best`
    /// (rule `D-H11′`, plan `2026-11-28-unified-crowd-horizon` Amendment 28, §32.5: Amendment
    /// 27's §31.7 scoped by the weapon's melee flag). It applies under
    /// `MovementPipeline::Horizon` only, to an [`Engagement::Acquired`] chase whose target is not
    /// in reach (`current_in_reach` is false: not reachable from where the unit stands) and whose
    /// unit's weapon against that target is not a melee weapon (`WeaponSpec::melee` is false;
    /// the weapon of the unit's stance against the target's present locomotion,
    /// [`UnitArchetype::weapon_in_stance`]; a unit with no weapon against it is outside the
    /// rule). Such a chase
    /// keeps its target, whether or not the target is still a scan candidate and whatever
    /// `best`'s rank, unless
    /// 1. `best` is inside weapon reach from where the unit stands (a target enters the weapon
    ///    range);
    /// 2. the held target is lost: dead, gone, or failing the weapon's filters (not seen); the
    ///    fog path ([`Self::without_candidate`]) and movement's leash (`abandon_pursuit`) are
    ///    unchanged;
    /// 3. the held target left reach: the pursuit stood in its weapon's band of it at the end of
    ///    the previous tick (`MovementMemory::chase_in_reach`), so B-9's re-sort by the whole key
    ///    applies, with `D-H7e`, as before the rule.
    ///
    /// Source, the keep (§31.5): in `StarCraft` II 5.0.14 no unit weapon the catalog models sets
    /// `ContinuousScan` (only `PointDefenseLaser` and `BuildingShield` do), and without it a
    /// weapon asks for a new target only when its target is dead or invalid, lost, out of the
    /// range it was in, or when a candidate enters weapon range: scan range bounds acquisition,
    /// not the chase. Source, the scope (§32.2): 5.0.14 marks every weapon that must touch its
    /// target `Options Melee` (all of `Range` at most 1 that a playable unit uses, none longer),
    /// which the catalog carries as `WeaponSpec::melee`; a melee chase keeps the re-pick and the
    /// frontier's spill-over that wrap a full ring (§31.13 item 2). `Solver` and `Legacy`,
    /// explicit attacks, holds and tracking are unchanged.
    fn keeps_non_melee_chase(
        &self,
        entity: &Entity,
        arch: &UnitArchetype,
        engagement: Engagement,
        current_in_reach: bool,
        best: EntityId,
    ) -> bool {
        let Engagement::Acquired(current) = engagement else {
            return false;
        };
        if current_in_reach
            || entity.movement.chase_in_reach
            || !self
                .catalog
                .movement_rules()
                .contact()
                .pipeline
                .runs_horizon()
        {
            return false;
        }
        let Some(target) = self.entities.get(&current) else {
            return false;
        };
        if !target.is_alive()
            || !Self::passes_weapon_filters(target, &self.map, &self.vision_maps, entity.owner)
        {
            return false;
        }
        let non_melee = self
            .catalog
            .get(target.unit_type_id)
            .ok()
            .and_then(|target_arch| {
                arch.weapon_in_stance(
                    target.combat_plane(target_arch),
                    entity.stance_weapons(arch),
                )
            })
            .is_some_and(|weapon| !weapon.melee);
        non_melee
            && self
                .entities
                .get(&best)
                .is_none_or(|candidate| !self.reaches_from_here(entity, arch, candidate))
    }

    /// What changes for `entity` under `engagement` when its scan found no candidate, given
    /// whether its current target is still `reachable` (passes the weapon filter and is in
    /// reach): a holding or tracking unit releases a target it cannot reach; an automatic attack
    /// ends when its unit is immobile and cannot reach the target, or when the target is lost
    /// to fog (plan `2026-11-24-weapon-validation` D-5), or when its weapon may no longer acquire
    /// the target (`excluded`; plan `2026-12-07-autocast-toggle` Amendment 1, D-A4, Q0199 (a),
    /// answered): the order below it resumes, and an idle unit stays idle. A target merely out of
    /// reach and seen is still chased.
    fn without_candidate(
        &self,
        engagement: Engagement,
        entity: &Entity,
        reachable: bool,
        excluded: bool,
    ) -> Option<Acquisition> {
        match engagement {
            Engagement::Hold | Engagement::Track { .. }
                if entity.current_target.is_some() && !reachable =>
            {
                Some(Acquisition::ReleaseHoldTarget)
            }
            Engagement::Acquired(_) if excluded => Some(Acquisition::AbandonAttack),
            Engagement::Acquired(_) if entity.stands_fast() && !reachable => {
                Some(Acquisition::AbandonAttack)
            }
            Engagement::Acquired(target) if self.is_lost_to_fog(entity.owner, target) => {
                Some(Acquisition::AbandonAttack)
            }
            _ => None,
        }
    }

    /// What changes for `entity`'s own weapon target ([`Entity::weapon_target`], plan
    /// `2026-11-24-fire-rules` D-5), given whether this tick's decision for its order kept the
    /// order (`order_kept`).
    ///
    /// Only a mobile unit under an attack order that acquisition keeps, with a weapon that may
    /// fire at other targets, has one. It has none while the order's target passes the weapon
    /// filter and lies in reach (the order's target first, Q0109 part 3), and none while it
    /// chases the target (mobile, target out of reach) unless such a weapon fires while moving.
    /// Otherwise the best enemy it reaches from where it stands is chosen, ranked as
    /// acquisition ranks with "the previous target" read as the order's target. An immobile
    /// unit's order on a target it cannot work ends instead (rule 6), so it never has one.
    fn decide_weapon_target(
        &self,
        entity: &Entity,
        arch: &UnitArchetype,
        order_kept: bool,
        largest_radius: SimScalar,
        neighbors: &mut Vec<EntityId>,
        candidates: &mut Vec<(TargetPriorityKey, EntityId)>,
    ) -> Option<Acquisition> {
        let release = entity
            .weapon_target
            .is_some()
            .then_some(Acquisition::ReleaseWeaponTarget);
        let order_target = match Self::engagement_of(entity, arch) {
            Engagement::Acquired(target) | Engagement::Explicit(target) if order_kept => target,
            _ => return release,
        };
        let weapons = || {
            [
                arch.ground_weapon.as_ref(),
                arch.air_weapon.as_ref(),
                arch.weapon.as_ref(),
                entity.active_siege_weapon(),
            ]
            .into_iter()
            .flatten()
        };
        let immobile = entity.stands_fast() || !self.stance_speed_positive(entity, arch);
        if immobile || !weapons().any(|weapon| weapon.fires_at_other_targets) {
            return release;
        }
        let Some(target) = self.entities.get(&order_target) else {
            return release;
        };
        let reaches = self.reaches_from_here(entity, arch, target);
        if reaches
            && Self::passes_weapon_filters(target, &self.map, &self.vision_maps, entity.owner)
        {
            return release;
        }
        let scan = OwnTargetScan {
            chasing: !reaches,
            anchor: target.position,
        };
        if !weapons().any(|weapon| scan.licenses(weapon)) {
            return release;
        }
        let best = self
            .scan_candidates(
                entity,
                arch,
                None,
                ScanScope {
                    stationary: true,
                    tracking: None,
                    own_target: Some(scan),
                    tracked: false,
                    lifted: self.acquire_lifted(entity, arch),
                    largest_radius,
                },
                neighbors,
                candidates,
            )
            .best;
        match best {
            Some(best) if entity.weapon_target == Some(best.entity_id) => None,
            Some(best) => Some(Acquisition::SetWeaponTarget(best.entity_id)),
            None => release,
        }
    }

    /// Whether acquisition decides for `entity` this tick: it is not channelling, locked after a
    /// cast, morphing (plan `2026-12-02-morphs-larva-warpin-power` D-5), hidden (unless it fires
    /// from cargo, plan `2026-12-09-bunker-garrison` D-5) or under construction.
    fn acquires_for(entity: &Entity) -> bool {
        entity.channeling_remaining_ticks == 0
            && !entity.is_action_locked()
            && !entity.is_morphing()
            && (!entity.is_hidden() || entity.fires_from_cargo())
            && entity.is_completed
    }

    /// What changes for the enemy `entity`'s turret tracks ([`SimWorld::tracked_targets`], plan
    /// `2026-11-26-turret-tracking-weapon` D-3), given whether this tick's decision for its order
    /// engages a target (`engages`).
    ///
    /// Only a unit carrying a weapon whose turret tracks any enemy (5.0.14's hidden
    /// `90mmCannonsFake`) has one, and none while its own weapon owns the turret: this tick's
    /// decision engages a target, or the target of its attack order, or the `current_target` of
    /// a holding or tracking unit, passes the weapon filter and lies in reach (the combat phase
    /// re-checks ownership exactly; this only saves the scan). Otherwise the best enemy a
    /// tracking weapon reaches from where the unit stands, ranked as acquisition ranks, taken
    /// anew every tick: the turret turns to the nearest enemy as the nearest changes (5.0.14
    /// reverted 5.0.13's "tracks previously attacked unit").
    fn decide_tracked_target(
        &self,
        entity: &Entity,
        arch: &UnitArchetype,
        engages: bool,
        largest_radius: SimScalar,
        neighbors: &mut Vec<EntityId>,
        candidates: &mut Vec<(TargetPriorityKey, EntityId)>,
    ) -> Option<Acquisition> {
        let held = self.tracked_targets.get(entity.id);
        let release = held.is_some().then_some(Acquisition::ReleaseTrackedTarget);
        let carries = [
            arch.ground_weapon.as_ref(),
            arch.air_weapon.as_ref(),
            arch.weapon.as_ref(),
            entity.active_siege_weapon(),
        ]
        .into_iter()
        .flatten()
        .any(|weapon| weapon.turret_tracks_any_enemy);
        if !carries || engages || self.has_workable_target(entity, arch) {
            return release;
        }
        let best = self
            .scan_candidates(
                entity,
                arch,
                None,
                ScanScope {
                    stationary: true,
                    tracking: None,
                    own_target: None,
                    tracked: true,
                    lifted: self.acquire_lifted(entity, arch),
                    largest_radius,
                },
                neighbors,
                candidates,
            )
            .best;
        match best {
            Some(best) if held == Some(best.entity_id) => None,
            Some(best) => Some(Acquisition::SetTrackedTarget(best.entity_id)),
            None => release,
        }
    }

    /// Whether `entity`'s own weapon has a workable target on acquisition's reading (plan
    /// `2026-11-26-turret-tracking-weapon` D-3 step 2): the target of its attack order, or the
    /// `current_target` of a holding or tracking unit, passes the weapon filter and lies in reach
    /// from where it stands.
    fn has_workable_target(&self, entity: &Entity, arch: &UnitArchetype) -> bool {
        let target = match Self::engagement_of(entity, arch) {
            Engagement::Acquired(target) | Engagement::Explicit(target) => Some(target),
            Engagement::Hold | Engagement::Track { .. } => entity.current_target,
            Engagement::Seek | Engagement::Busy => None,
        };
        target
            .and_then(|id| self.entities.get(&id))
            .is_some_and(|target| {
                Self::passes_weapon_filters(target, &self.map, &self.vision_maps, entity.owner)
                    && self.reaches_from_here(entity, arch, target)
            })
    }

    /// The farthest `entity` scans beyond both edges against any candidate, in world units: the
    /// greatest, over its weapons (the siege weapon while sieged), of the scan range it scans
    /// with that weapon (its stance's, plus the weapon's researched scan delta, plan
    /// `2026-12-10-weapon-and-ability-range-upgrades` Amendment 1, A1.2) and that weapon's
    /// effective range (upgrades included); its stance's scan range without a weapon.
    fn scan_extent(&self, entity: &Entity, arch: &UnitArchetype) -> SimScalar {
        [
            arch.ground_weapon.as_ref(),
            arch.air_weapon.as_ref(),
            arch.weapon.as_ref(),
            entity.active_siege_weapon(),
        ]
        .into_iter()
        .flatten()
        .map(|weapon| {
            let (range, scan) = self.acquisition_reach(entity, arch, weapon);
            range.max(scan)
        })
        .fold(entity.scan_range(arch), SimScalar::max)
    }

    /// Ranks every enemy `entity` could attack, returning the best, the best its weapon reaches from
    /// where it stands (rule `D-H29`) and the current target.
    ///
    /// An enemy is a candidate when its edge lies within the scan range of `entity`'s edge: the
    /// centre distance minus both collision radii, as weapon reach is measured (`StarCraft` II
    /// `MinScanRange`, Q0057). The scan range against a candidate is the archetype's, or the
    /// effective range of the weapon `entity` would use against it when that is greater, the
    /// scan raised by the weapon's researched scan delta (`SimWorld::effective_scan_range`): in
    /// `StarCraft` II a weapon scans to its `MinScanRange` or its `Range`, whichever is greater
    /// (audit §11.1), so a sieged unit scans as far as its siege weapon reaches. The catalog's
    /// largest collision radius in `scope` bounds how far beyond that range a candidate's centre
    /// can lie. With `scope.stationary` set, only enemies inside weapon reach qualify.
    fn scan_candidates(
        &self,
        entity: &Entity,
        arch: &UnitArchetype,
        current: Option<EntityId>,
        scope: ScanScope,
        neighbors: &mut Vec<EntityId>,
        candidates: &mut Vec<(TargetPriorityKey, EntityId)>,
    ) -> ScanResult {
        // The ranking key ends in the entity ID, so visiting order cannot change the winner.
        self.spatial_hash.query_radius_unordered(
            entity.position,
            self.scan_extent(entity, arch) + entity.firing_radius(arch) + scope.largest_radius,
            neighbors,
        );
        candidates.clear();
        let mut result = ScanResult::default();

        for &neighbor_id in neighbors.iter() {
            let Some(neighbor) = self.entities.get(&neighbor_id) else {
                continue;
            };
            if neighbor.owner == entity.owner
                || entity.movement.abandoned_target == Some(neighbor_id)
                || !Self::is_entity_targetable(neighbor, &self.map, &self.vision_maps, entity.owner)
            {
                continue;
            }
            let dist = entity.position.distance(neighbor.position);
            if self.map.world_to_cell(neighbor.position).is_err()
                || !Self::sees_enemy(&self.map, &self.vision_maps, entity.owner, neighbor)
            {
                continue;
            }
            let Ok(target_arch) = self.catalog.get(neighbor.unit_type_id) else {
                continue;
            };
            let Some(weapon) = arch
                .weapon_in_stance(
                    neighbor.combat_plane(target_arch),
                    entity.stance_weapons(arch),
                )
                .filter(|weapon| entity.weapon_usable(weapon))
            else {
                continue;
            };
            let radii = entity.firing_radius(arch) + target_arch.collision_radius;
            // The weapon's scan (with its researched `MinScanRange` delta) or its range,
            // whichever is greater (plan `2026-12-10-weapon-and-ability-range-upgrades` A1.2).
            let (range, scan) = self.acquisition_reach(entity, arch, weapon);
            let scan_range = scan.max(range);
            if dist > scan_range + radii {
                continue;
            }
            if !weapon.target_flags.intersects(target_arch.attributes)
                || !self.zone_admits(entity, arch, neighbor)
            {
                continue;
            }
            // PERFORMANCE RATIONALE:
            // Why: this is the hottest loop of acquisition, and the acquisition exclusion (plan
            // `2026-12-07-autocast-toggle` Amendment 1, D-A4) applies to every candidate.
            // What: whether an exclusion is in force is read once per scanning unit
            // (`scope.lifted`); per candidate the test is one flag test and one `AttributeFlags`
            // intersection, on a field that is empty for every shipped weapon but one.
            // Trade-off: the result is threaded through `ScanScope` rather than re-derived per
            // candidate, so every scan's scope must carry it.
            if !scope.lifted && weapon.acquire_excludes.intersects(target_arch.attributes) {
                continue;
            }
            if scope
                .tracking
                .is_some_and(|walking| !fires_without_attack_order(weapon, walking))
                || scope.own_target.is_some_and(|own| !own.licenses(weapon))
                || (scope.tracked && !weapon.turret_tracks_any_enemy)
            {
                continue;
            }
            if weapon.min_range > SimScalar::ZERO && dist < weapon.min_range + radii {
                continue;
            }
            // The zone and the weapon were checked above; this is `reaches_from_here`'s test
            // read from the loop's own figures (§62.2 item 5).
            let in_reach = within_weapon_reach(dist, range, radii, weapon.min_range);
            if scope.stationary && !in_reach {
                continue;
            }

            let key = TargetPriorityKey {
                threat: self.threatens(target_arch, neighbor, (arch, entity)),
                attack_target_priority: target_arch.attack_target_priority,
                primary: arch.primary_weapon_reaches(neighbor.combat_plane(target_arch)),
                tie_break: Self::tie_break(
                    entity,
                    arch,
                    weapon,
                    neighbor,
                    scope
                        .own_target
                        .map_or(entity.previous_target_position, |own| Some(own.anchor)),
                ),
                entity_id: neighbor_id,
            };
            if Some(neighbor_id) == current {
                result.current = Some(key);
            }
            if result.best.is_none_or(|best| key < best) {
                result.best = Some(key);
            }
            if in_reach && result.best_in_reach.is_none_or(|best| key < best) {
                result.best_in_reach = Some(key);
            }
        }
        result
    }

    /// Commits the acquired `target` to `unit` through [`Self::engage`]. Under the horizon
    /// pipeline (`horizon`), when the unit's front order is an automatic (`Acquired`) attack on a
    /// different target, that target is remembered as `MovementMemory::left_target`, which
    /// acquisition will not swap straight back to (plan `2026-11-28-unified-crowd-horizon`
    /// Amendment 7, `D-H7e`); otherwise `left_target` is cleared. Under `Solver` nothing beyond
    /// [`Self::engage`] is recorded.
    fn engage_remembering(unit: &mut Entity, target: EntityId, horizon: bool) {
        let left = match unit.order_queue.front() {
            Some(UnitOrder::AttackTarget {
                target: held,
                origin: AttackOrigin::Acquired,
            }) if *held != target => Some(*held),
            _ => None,
        };
        Self::engage(unit, target);
        if horizon {
            unit.movement.left_target = left;
        }
    }

    /// Commits the acquired `target` to `unit` (its `current_target`, with any `weapon_target`
    /// cleared) according to its front order: an attack-move or an acquiring Follow (Scan Move)
    /// gets the attack put in front of it, to resume when the attack ends; an automatic or
    /// ordered attack is replaced by the new one; an idle or empty queue takes the attack as its
    /// only order. Any other front order (e.g. Hold Position) is kept and only the targets
    /// change. When the order changes, the unit's funnel waypoints are cleared and its movement
    /// memory restarts for the new walk (`MovementMemory::restart`).
    fn engage(unit: &mut Entity, target: EntityId) {
        unit.current_target = Some(target);
        unit.weapon_target = None;
        let acquired = UnitOrder::AttackTarget {
            target,
            origin: AttackOrigin::Acquired,
        };
        match unit.order_queue.front_mut() {
            // The attack goes in front of an attack-move or a Scan Move on a unit, which resume
            // when it ends (plan `2026-11-26-follow-order` D-6).
            Some(
                UnitOrder::AttackMove { .. }
                | UnitOrder::Follow {
                    kind: FollowKind::AcquireMove,
                    ..
                },
            ) => unit.order_queue.push_front(acquired),
            Some(order @ UnitOrder::AttackTarget { .. }) => *order = acquired,
            None | Some(UnitOrder::Idle) => {
                unit.order_queue.clear();
                unit.order_queue.push_back(acquired);
            }
            // A holder only tracks `current_target`: its order must survive.
            Some(_) => return,
        }
        unit.current_funnel_waypoints.clear();
        unit.movement.restart();
    }
}

#[cfg(test)]
mod weapon_filter_tests {
    //! Plan `2026-11-24-weapon-validation` D-3 (P-6): the weapon filter asks for vision only of
    //! a player that has a vision map; every player slot has one, so this is the only place the
    //! other case can be reached.
    use crate::test_support::world;
    use crate::world::SimWorld;
    use sim_map::{CliffLevel, GameMap, MapCell};
    use sim_types::{MoverType, PlayerId, SimScalar, SimVec2, Tick, TickBundle};

    #[test]
    fn a_player_without_a_vision_map_sees_every_enemy() -> Result<(), Box<dyn std::error::Error>> {
        let map = GameMap::new(32, 32, MapCell::default_ground(CliffLevel(0)))?;
        let mut world = world(map, 9);
        let kind = world
            .catalog
            .archetypes()
            .find(|arch| {
                arch.default_locomotion.mover_type == MoverType::Ground
                    && arch.default_locomotion.max_speed > SimScalar::ZERO
            })
            .map(|arch| arch.unit_type_id)
            .ok_or("the shipped catalog has a mobile ground archetype")?;
        let target = world.spawn_unit(kind, PlayerId(1), SimVec2::from_i32(28, 28))?;
        world.step(&TickBundle {
            tick: Tick(1),
            commands: Vec::new(),
            state_checksum: None,
        });
        let entity = world.entities.get(&target).ok_or("spawned")?;
        assert!(
            !SimWorld::passes_weapon_filters(entity, &world.map, &world.vision_maps, PlayerId(0)),
            "player 0, with no unit, does not see the target"
        );
        assert!(
            SimWorld::passes_weapon_filters(entity, &world.map, &world.vision_maps, PlayerId(8)),
            "an owner outside the slots has no vision map and sees everything"
        );
        assert!(world.is_weapon_target_available(PlayerId(8), target));
        assert!(!world.is_weapon_target_available(PlayerId(0), target));
        Ok(())
    }
}

#[cfg(test)]
mod chase_reading_tests {
    //! Plan `2026-11-24-fire-rules` D-4 (**verify**): acquisition reads "the unit chases its
    //! order's target" as "the target lies outside [`SimWorld::reaches_from_here`]", measured on
    //! the positions acquisition sees, while pursuit stands a unit when the target lies in its
    //! band (`Pursuit::aim_if_in_range`) on the positions the movement phase sees. For a standing
    //! target the two agree on every constructed case, the band's edge included. A target that
    //! crosses the edge in the movement phase before its attacker's pursuit runs (the legacy
    //! pipeline moves units one by one) splits them for that tick: that is the gate mismatch
    //! that starts the plan's WP6, which reads the chase from pursuit itself. Under the solver
    //! pipeline, the default since plan `2026-11-20-contact-solver` WP6, pursuit reads its
    //! target's tick-start position (that plan's WP5), the positions acquisition saw, so the two
    //! readings agree on crossing targets too; the split is pinned on the legacy pipeline.
    use crate::catalog::{ContactRules, MovementPipeline};
    use crate::test_support::world;
    use crate::world::SimWorld;
    use sim_map::{CliffLevel, GameMap, MapCell};
    use sim_types::{
        EntityId, MoverType, PlayerCommand, PlayerId, SimScalar, SimVec2, Tick, TickBundle,
        UnitOrder, UnitTypeId,
    };

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// The shipped mobile ground archetype of lowest type id with a ranged ground weapon (at
    /// least 4 of reach, no minimum range), and that weapon's reach against its own kind:
    /// range plus both radii.
    fn ranged(world: &SimWorld) -> Result<(UnitTypeId, SimScalar), String> {
        world
            .catalog
            .archetypes()
            .filter(|arch| {
                arch.default_locomotion.mover_type == MoverType::Ground
                    && arch.default_locomotion.max_speed > SimScalar::ZERO
            })
            .filter_map(|arch| {
                let weapon = arch.weapon_against(MoverType::Ground, None)?;
                (weapon.max_range >= SimScalar::from_i32(4)
                    && weapon.min_range == SimScalar::ZERO
                    && weapon.target_flags.intersects(arch.attributes))
                .then(|| {
                    (
                        arch.unit_type_id,
                        weapon.max_range + arch.collision_radius + arch.collision_radius,
                    )
                })
            })
            .min_by_key(|(id, _)| *id)
            .ok_or_else(|| "a shipped ranged ground archetype".to_owned())
    }

    /// One case: a unit at (10, 20) under a player's attack on a unit of its kind standing
    /// `offset` beyond its reach in +x, holding (`walk` 0) or walking towards +x (`walk` 1) or
    /// −x (`walk` −1), spawned first so that the movement phase moves it before the attacker.
    /// Returns (reaches before the tick, stood on the tick), under `pipeline`.
    fn case(
        offset: f64,
        walk: i32,
        pipeline: MovementPipeline,
    ) -> Result<(bool, bool), Box<dyn std::error::Error>> {
        let map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))?;
        let mut world = world(map, 11);
        let rules = world.catalog.movement_rules();
        world
            .catalog
            .set_movement_rules(rules.with_contact(ContactRules {
                pipeline,
                ..rules.contact()
            })?);
        let (kind, reach) = ranged(&world)?;
        let at = SimVec2::new(
            SimScalar::from_i32(10) + reach + SimScalar::from_num(offset),
            SimScalar::from_i32(20),
        );
        let target = world.spawn_unit(kind, PlayerId(1), at)?;
        let unit = world.spawn_unit(kind, PlayerId(0), SimVec2::from_i32(10, 20))?;
        let reaches = {
            let entity = world.entities.get(&unit).ok_or("unit")?;
            let arch = world.catalog.get(kind)?;
            let other = world.entities.get(&target).ok_or("target")?;
            world.reaches_from_here(entity, arch, other)
        };
        let command = |player: u8, id: EntityId, order: UnitOrder| PlayerCommand {
            player_id: PlayerId(player),
            entities: vec![id],
            order,
            queue: false,
        };
        let target_order = match walk {
            0 => UnitOrder::HoldPosition,
            _ => UnitOrder::Move {
                target: SimVec2::from_i32(if walk > 0 { 60 } else { 2 }, 21),
            },
        };
        world.step(&TickBundle {
            tick: Tick(0),
            commands: vec![
                command(0, unit, UnitOrder::attack(target)),
                command(1, target, target_order),
            ],
            state_checksum: None,
        });
        let stood = world.entities.get(&unit).ok_or("unit")?.position == SimVec2::from_i32(10, 20);
        Ok((reaches, stood))
    }

    #[test]
    fn reach_agrees_with_pursuit_for_a_standing_target() -> TestResult {
        for offset in [-0.5, -0.01, 0.0, 0.01, 0.5] {
            let (reaches, stood) = case(offset, 0, MovementPipeline::Solver)?;
            assert_eq!(
                (reaches, stood),
                case(offset, 0, MovementPipeline::Legacy)?,
                "offset {offset}: both pipelines"
            );
            assert_eq!(reaches, offset <= 0.0, "premise: offset {offset}");
            assert_eq!(
                reaches, stood,
                "offset {offset}: reach {reaches}, pursuit stood {stood}"
            );
        }
        Ok(())
    }

    #[test]
    fn a_target_that_crosses_the_band_edge_first_splits_the_readings() -> TestResult {
        let legacy = MovementPipeline::Legacy;
        assert_eq!(
            case(-0.05, 1, legacy)?,
            (true, false),
            "walking out: in reach for acquisition, chased by pursuit"
        );
        assert_eq!(
            case(0.05, -1, legacy)?,
            (false, true),
            "walking in: out of reach for acquisition, stood by pursuit"
        );
        assert_eq!(
            case(-0.5, 1, legacy)?,
            (true, true),
            "well inside, both stand"
        );
        assert_eq!(
            case(0.5, -1, legacy)?,
            (false, false),
            "well outside, both chase"
        );
        Ok(())
    }

    /// Under the solver pipeline pursuit reads the target's tick-start position, so a target that
    /// crosses the band's edge in the movement phase does not split the readings.
    #[test]
    fn under_the_solver_a_crossing_target_does_not_split_the_readings() -> TestResult {
        let solver = MovementPipeline::Solver;
        assert_eq!(
            case(-0.05, 1, solver)?,
            (true, true),
            "walking out: both stand"
        );
        assert_eq!(
            case(0.05, -1, solver)?,
            (false, false),
            "walking in: both chase"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tracked_target_tests {
    //! Plan `2026-11-26-turret-tracking-weapon` D-3: the carrier test and the release of a unit
    //! this phase skips, through whole ticks on a flat world with the shipped
    //! catalog. The licence (an enemy on a plane no tracking weapon meets) is T-9's transport in
    //! `turret_tracking_tests.rs`; ownership is T-5's.
    use crate::test_support::world;
    use crate::world::SimWorld;
    use sim_map::{CliffLevel, GameMap, MapCell};
    use sim_types::{EntityId, MoverType, PlayerId, SimScalar, SimVec2, UnitOrder, UnitTypeId};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// One whole tick (vision, then acquisition), without commands.
    fn step(world: &mut SimWorld) {
        world.step(&sim_types::TickBundle {
            tick: sim_types::Tick(world.current_tick),
            commands: Vec::new(),
            state_checksum: None,
        });
    }

    /// The shipped mobile ground archetype of lowest id whose ground weapon passes `pick`.
    fn ground_unit(
        world: &SimWorld,
        pick: impl Fn(&crate::catalog::WeaponSpec) -> bool,
    ) -> Result<UnitTypeId, String> {
        world
            .catalog
            .archetypes()
            .filter(|arch| {
                arch.default_locomotion.mover_type == MoverType::Ground
                    && arch.default_locomotion.max_speed > SimScalar::ZERO
            })
            .filter(|arch| {
                arch.weapon_against(MoverType::Ground, None)
                    .is_some_and(&pick)
            })
            .map(|arch| arch.unit_type_id)
            .min()
            .ok_or_else(|| "a shipped ground unit with the picked weapon".to_owned())
    }

    /// A unit of `kind` for player 0 at (10, 10) under a Move, and an enemy of `enemy` holding
    /// 3 north of it; acquisition runs once.
    fn scene(
        kind: UnitTypeId,
        enemy: UnitTypeId,
    ) -> Result<(SimWorld, EntityId, EntityId), Box<dyn std::error::Error>> {
        let map = GameMap::new(32, 32, MapCell::default_ground(CliffLevel(0)))?;
        let mut world = world(map, 5);
        let unit = world.spawn_unit(kind, PlayerId(0), SimVec2::from_i32(10, 10))?;
        let other = world.spawn_unit(enemy, PlayerId(1), SimVec2::from_i32(10, 13))?;
        let entity = world.entities.get_mut(&unit).ok_or("unit")?;
        entity.order_queue = [UnitOrder::Move {
            target: SimVec2::from_i32(30, 10),
        }]
        .into_iter()
        .collect();
        world.entities.get_mut(&other).ok_or("enemy")?.order_queue =
            [UnitOrder::HoldPosition].into_iter().collect();
        Ok((world, unit, other))
    }

    #[test]
    fn only_a_carrier_tracks_and_a_skipped_unit_is_released() -> TestResult {
        let map = GameMap::new(8, 8, MapCell::default_ground(CliffLevel(0)))?;
        let probe = world(map, 5);
        // Any carrier tracks the enemy in reach under a Move (the tank's hidden weapon and the
        // Immortal's and Colossus' own weapons alike, plan Amendment 2): the claim needs a
        // turreted weapon with the flag, not the catalog's order.
        let tracker = ground_unit(&probe, |w| w.turret_tracks_any_enemy && w.has_turret)?;
        let other = ground_unit(&probe, |w| {
            !w.turret_tracks_any_enemy && w.max_range >= SimScalar::from_i32(4)
        })?;
        let (mut world, unit, enemy) = scene(tracker, other)?;
        step(&mut world);
        assert_eq!(
            world.tracked_target(unit),
            Some(enemy),
            "the carrier tracks"
        );
        world
            .entities
            .get_mut(&unit)
            .ok_or("unit")?
            .channeling_remaining_ticks = 5;
        step(&mut world);
        assert_eq!(
            world.tracked_target(unit),
            None,
            "a channelling unit is released"
        );

        let (mut world, unit, _) = scene(other, tracker)?;
        step(&mut world);
        assert_eq!(
            world.tracked_target(unit),
            None,
            "a weapon without the flag tracks nothing"
        );
        Ok(())
    }
}

#[cfg(test)]
mod call_for_help_tests {
    //! Plan `2026-11-28-unified-crowd-horizon` Amendment 14, `D-H7r` (§18.5 tests 1–3): a struck
    //! unit's call for help reaches every ally within the radius that can acquire by itself
    //! (empty or `Idle` queue, `AttackMove`, Scan Move) and has no target; an attack-mover keeps its
    //! order behind the attack. Scenes on a flat world with the shipped catalog; the hit is
    //! [`SimWorld::apply_combat_retaliation`], after one whole tick has given both players vision.
    use crate::test_support::world;
    use crate::world::SimWorld;
    use sim_map::{CliffLevel, GameMap, MapCell};
    use sim_types::{
        AttackOrigin, EntityId, FollowKind, MoverType, PlayerId, SimScalar, SimVec2, Tick,
        TickBundle, UnitOrder, UnitTypeId,
    };
    use std::collections::VecDeque;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// The victim's position, world units.
    const VICTIM_AT: (i32, i32) = (10, 10);

    /// The shipped mobile ground archetype of lowest type id with a ranged ground weapon (at least
    /// 4 of range) that strikes its own kind, and sight of at least 8: the attacker 7 from the
    /// ally is then seen and outside every scan range of the scene.
    fn ranged(world: &SimWorld) -> Result<UnitTypeId, String> {
        world
            .catalog
            .archetypes()
            .filter(|arch| {
                arch.default_locomotion.mover_type == MoverType::Ground
                    && arch.default_locomotion.max_speed > SimScalar::ZERO
            })
            .filter(|arch| arch.capabilities.harvester.is_none())
            .filter(|arch| arch.sight_radius >= SimScalar::from_i32(8))
            .filter(|arch| {
                arch.weapon_against(MoverType::Ground, None)
                    .is_some_and(|w| {
                        w.max_range >= SimScalar::from_i32(4)
                            && w.min_range == SimScalar::ZERO
                            && w.target_flags.intersects(arch.attributes)
                    })
            })
            .map(|arch| arch.unit_type_id)
            .min()
            .ok_or_else(|| "a shipped ranged ground archetype with sight 8".to_owned())
    }

    /// One whole tick without commands.
    fn step(world: &mut SimWorld) {
        world.step(&TickBundle {
            tick: Tick(world.current_tick),
            commands: Vec::new(),
            state_checksum: None,
        });
    }

    /// A flat world with an idle victim of `kind` for player 0 at [`VICTIM_AT`], an ally of `kind`
    /// at `ally_at`, and an attacker of `attacker_kind` for player 1 at `attacker_at`, after one
    /// tick (vision); then the ally's queue is set to `orders`. Returns (world, victim, ally,
    /// attacker).
    fn scene(
        kind: UnitTypeId,
        ally_at: SimVec2,
        attacker_kind: UnitTypeId,
        attacker_at: SimVec2,
        orders: &[UnitOrder],
    ) -> Result<(SimWorld, EntityId, EntityId, EntityId), Box<dyn std::error::Error>> {
        let map = GameMap::new(32, 32, MapCell::default_ground(CliffLevel(0)))?;
        let mut world = world(map, 3);
        let victim = world.spawn_unit(
            kind,
            PlayerId(0),
            SimVec2::from_i32(VICTIM_AT.0, VICTIM_AT.1),
        )?;
        let ally = world.spawn_unit(kind, PlayerId(0), ally_at)?;
        let attacker = world.spawn_unit(attacker_kind, PlayerId(1), attacker_at)?;
        world
            .entities
            .get_mut(&attacker)
            .ok_or("attacker")?
            .order_queue = [UnitOrder::HoldPosition].into_iter().collect();
        step(&mut world);
        let unit = world.entities.get_mut(&ally).ok_or("ally")?;
        unit.order_queue = orders.iter().cloned().collect();
        let attacker_entity = world.entities.get(&attacker).ok_or("attacker")?;
        assert!(
            world.is_attacker_visible_to(PlayerId(0), attacker_entity),
            "premise: player 0 sees the attacker"
        );
        Ok((world, victim, ally, attacker))
    }

    /// The scene of tests 1–3: the ally 2 east of the victim, the attacker 7 north of the ally.
    fn standard(
        orders: &[UnitOrder],
    ) -> Result<(SimWorld, EntityId, EntityId, EntityId), Box<dyn std::error::Error>> {
        let probe = world(
            GameMap::new(8, 8, MapCell::default_ground(CliffLevel(0)))?,
            3,
        );
        let kind = ranged(&probe)?;
        scene(
            kind,
            SimVec2::from_i32(12, 10),
            kind,
            SimVec2::from_i32(12, 17),
            orders,
        )
    }

    fn queue(world: &SimWorld, id: EntityId) -> Result<VecDeque<UnitOrder>, String> {
        world
            .entities
            .get(&id)
            .map(|e| e.order_queue.clone())
            .ok_or_else(|| format!("entity {id:?}"))
    }

    fn far_east() -> SimVec2 {
        SimVec2::from_i32(30, 10)
    }

    /// Test 1 (red before `D-H7r`): an attack-moving ally answers, the attack in front of its
    /// attack-move.
    #[test]
    fn an_attack_moving_ally_answers_a_call_for_help_and_keeps_its_attack_move() -> TestResult {
        let attack_move = UnitOrder::AttackMove { target: far_east() };
        let (mut world, victim, ally, attacker) = standard(std::slice::from_ref(&attack_move))?;
        world.apply_combat_retaliation(victim, attacker);
        let expected: VecDeque<UnitOrder> = [
            UnitOrder::AttackTarget {
                target: attacker,
                origin: AttackOrigin::Acquired,
            },
            attack_move.clone(),
        ]
        .into_iter()
        .collect();
        assert_eq!(queue(&world, ally)?, expected);
        assert_eq!(world.entities[&ally].current_target, Some(attacker));
        Ok(())
    }

    /// Test 2 (red before `D-H7r`): a Scan Move follower answers and keeps following after.
    #[test]
    fn a_scan_move_follower_answers_a_call_for_help() -> TestResult {
        let probe = world(
            GameMap::new(8, 8, MapCell::default_ground(CliffLevel(0)))?,
            3,
        );
        let kind = ranged(&probe)?;
        let (mut world, victim, ally, attacker) = scene(
            kind,
            SimVec2::from_i32(12, 10),
            kind,
            SimVec2::from_i32(12, 17),
            &[],
        )?;
        let follow = UnitOrder::Follow {
            target: victim,
            kind: FollowKind::AcquireMove,
        };
        world.entities.get_mut(&ally).ok_or("ally")?.order_queue =
            [follow.clone()].into_iter().collect();
        world.apply_combat_retaliation(victim, attacker);
        let first = queue(&world, ally)?;
        assert_eq!(
            first.front(),
            Some(&UnitOrder::AttackTarget {
                target: attacker,
                origin: AttackOrigin::Acquired,
            })
        );
        assert_eq!(first.get(1), Some(&follow));
        assert_eq!(world.entities[&ally].current_target, Some(attacker));
        Ok(())
    }

    /// Guard: an ally that already has a target keeps it.
    #[test]
    fn an_engaged_ally_keeps_its_target_on_a_call_for_help() -> TestResult {
        let (mut world, victim, ally, attacker) = standard(&[])?;
        let kind = world.entities[&ally].unit_type_id;
        let other = world.spawn_unit(kind, PlayerId(1), SimVec2::from_i32(20, 10))?;
        let engaged = UnitOrder::AttackTarget {
            target: other,
            origin: AttackOrigin::Acquired,
        };
        let unit = world.entities.get_mut(&ally).ok_or("ally")?;
        unit.order_queue = [engaged.clone()].into_iter().collect();
        unit.current_target = Some(other);
        world.apply_combat_retaliation(victim, attacker);
        assert_eq!(
            queue(&world, ally)?,
            [engaged].into_iter().collect::<VecDeque<_>>()
        );
        assert_eq!(world.entities[&ally].current_target, Some(other));
        Ok(())
    }

    /// Guard: an attack-mover with a target already keeps it. Acquisition puts the attack in
    /// front of the attack-move, so the unit is not seeking and is not recruited (`D-H7r′`).
    #[test]
    fn an_attack_mover_with_a_target_does_not_answer() -> TestResult {
        let attack_move = UnitOrder::AttackMove { target: far_east() };
        let (mut world, victim, ally, attacker) = standard(std::slice::from_ref(&attack_move))?;
        let kind = world.entities[&ally].unit_type_id;
        let other = world.spawn_unit(kind, PlayerId(1), SimVec2::from_i32(20, 10))?;
        let engaged = UnitOrder::AttackTarget {
            target: other,
            origin: AttackOrigin::Acquired,
        };
        let unit = world.entities.get_mut(&ally).ok_or("ally")?;
        unit.order_queue.push_front(engaged.clone());
        unit.current_target = Some(other);
        world.apply_combat_retaliation(victim, attacker);
        assert_eq!(
            queue(&world, ally)?,
            [engaged, attack_move].into_iter().collect::<VecDeque<_>>()
        );
        assert_eq!(world.entities[&ally].current_target, Some(other));
        Ok(())
    }

    /// `D-H7r′` (plan §19.6): an attack-mover whose `current_target` names an attack that has
    /// ended (the state B-295 left before its fix, set by hand here) is seeking, so it answers. Red under
    /// `D-H7r`'s first predicate, which read the stale name as engaged.
    #[test]
    fn an_attack_mover_with_a_stale_target_name_answers() -> TestResult {
        let attack_move = UnitOrder::AttackMove { target: far_east() };
        let (mut world, victim, ally, attacker) = standard(std::slice::from_ref(&attack_move))?;
        let kind = world.entities[&ally].unit_type_id;
        let other = world.spawn_unit(kind, PlayerId(1), SimVec2::from_i32(20, 10))?;
        world.entities.get_mut(&ally).ok_or("ally")?.current_target = Some(other);
        world.apply_combat_retaliation(victim, attacker);
        let expected: VecDeque<UnitOrder> = [
            UnitOrder::AttackTarget {
                target: attacker,
                origin: AttackOrigin::Acquired,
            },
            attack_move,
        ]
        .into_iter()
        .collect();
        assert_eq!(queue(&world, ally)?, expected);
        assert_eq!(world.entities[&ally].current_target, Some(attacker));
        Ok(())
    }

    /// Guard: a plain move acquires nothing, so it is not recruited (D9).
    #[test]
    fn a_moving_ally_does_not_answer_a_call_for_help() -> TestResult {
        let walk = UnitOrder::Move { target: far_east() };
        let (mut world, victim, ally, attacker) = standard(std::slice::from_ref(&walk))?;
        world.apply_combat_retaliation(victim, attacker);
        assert_eq!(
            queue(&world, ally)?,
            [walk].into_iter().collect::<VecDeque<_>>()
        );
        assert_eq!(world.entities[&ally].current_target, None);
        Ok(())
    }

    /// Guard: a holder never moves and is not recruited to a target it cannot reach.
    #[test]
    fn a_holding_ally_is_not_recruited() -> TestResult {
        let (mut world, victim, ally, attacker) = standard(&[UnitOrder::HoldPosition])?;
        world
            .entities
            .get_mut(&ally)
            .ok_or("ally")?
            .is_holding_position = true;
        world.apply_combat_retaliation(victim, attacker);
        assert_eq!(
            queue(&world, ally)?,
            [UnitOrder::HoldPosition]
                .into_iter()
                .collect::<VecDeque<_>>()
        );
        assert_eq!(world.entities[&ally].current_target, None);
        Ok(())
    }

    /// Guard: an attack-mover 6 from the victim (radius 5) does not answer; the idle victim does.
    #[test]
    fn an_ally_beyond_the_call_radius_does_not_answer() -> TestResult {
        let probe = world(
            GameMap::new(8, 8, MapCell::default_ground(CliffLevel(0)))?,
            3,
        );
        let kind = ranged(&probe)?;
        let attack_move = UnitOrder::AttackMove { target: far_east() };
        let (mut world, victim, ally, attacker) = scene(
            kind,
            SimVec2::from_i32(16, 10),
            kind,
            SimVec2::from_i32(12, 17),
            std::slice::from_ref(&attack_move),
        )?;
        world.apply_combat_retaliation(victim, attacker);
        assert_eq!(
            queue(&world, ally)?,
            [attack_move].into_iter().collect::<VecDeque<_>>()
        );
        assert_eq!(
            queue(&world, victim)?,
            [UnitOrder::AttackTarget {
                target: attacker,
                origin: AttackOrigin::Acquired,
            }]
            .into_iter()
            .collect::<VecDeque<_>>(),
            "the idle victim's own response is unchanged"
        );
        Ok(())
    }

    /// Guard: an idle harvester struck by an attacker it cannot hit flees (the helpless flight,
    /// unchanged) and takes no attack; an idle harvester beside it that cannot hit the attacker
    /// does not answer either.
    #[test]
    fn a_harvester_flees_rather_than_answers() -> TestResult {
        let probe = world(
            GameMap::new(8, 8, MapCell::default_ground(CliffLevel(0)))?,
            3,
        );
        let harvester = probe
            .catalog
            .archetypes()
            .filter(|arch| arch.capabilities.harvester.is_some())
            .filter(|arch| {
                arch.default_locomotion.mover_type == MoverType::Ground
                    && arch.default_locomotion.max_speed > SimScalar::ZERO
            })
            .filter(|arch| arch.weapon_against(MoverType::Air, None).is_none())
            .map(|arch| arch.unit_type_id)
            .min()
            .ok_or("a shipped ground harvester that cannot strike air")?;
        let flyer = probe
            .catalog
            .archetypes()
            .filter(|arch| {
                arch.default_locomotion.mover_type == MoverType::Air
                    && arch.default_locomotion.max_speed > SimScalar::ZERO
            })
            .filter(|arch| arch.weapon_against(MoverType::Ground, None).is_some())
            .map(|arch| arch.unit_type_id)
            .min()
            .ok_or("a shipped air unit with a ground weapon")?;
        let (mut world, victim, ally, attacker) = scene(
            harvester,
            SimVec2::from_i32(11, 10),
            flyer,
            SimVec2::from_i32(10, 13),
            &[],
        )?;
        world.apply_combat_retaliation(victim, attacker);
        let fled = queue(&world, victim)?;
        assert!(
            matches!(fled.front(), Some(UnitOrder::Move { .. })),
            "the helpless victim flees: {fled:?}"
        );
        assert_eq!(world.entities[&victim].current_target, None);
        assert!(
            queue(&world, ally)?.is_empty(),
            "the harvester beside it does not answer"
        );
        assert_eq!(world.entities[&ally].current_target, None);
        Ok(())
    }
}

#[cfg(test)]
mod melee_scope_tests {
    //! Plan `2026-11-28-unified-crowd-horizon` Amendment 28, rule `D-H11′` (§32.7 tests 2 and 3):
    //! the keep of a non-melee chase never reaches a chase whose weapon carries `StarCraft` II's
    //! `Options Melee` flag (`WeaponSpec::melee`), whatever its reach. Scenes on a flat world with
    //! the shipped catalog (`Horizon`), archetypes chosen by their properties (C5): the melee
    //! weapon of reach above the frontier's melee cutoff is the Ultralisk analogue's class
    //! (§32.2), the only catalog weapon on which the cutoff and the flag disagree.
    use crate::movement::tuning::FRONTIER_MELEE_REACH_CUTOFF;
    use crate::test_support::world;
    use crate::world::SimWorld;
    use sim_map::{CliffLevel, GameMap, MapCell};
    use sim_types::{
        AttackOrigin, EntityId, MoverType, PlayerCommand, PlayerId, SimScalar, SimVec2, Tick,
        TickBundle, UnitOrder, UnitTypeId,
    };

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// The shipped mobile ground archetype of lowest type id whose ground weapon carries the
    /// melee flag and whose reach satisfies `reach` (`max_range`, world units).
    fn melee_kind(
        world: &SimWorld,
        reach: impl Fn(SimScalar) -> bool,
    ) -> Result<UnitTypeId, String> {
        world
            .catalog
            .archetypes()
            .filter(|arch| {
                arch.default_locomotion().mover_type == MoverType::Ground
                    && arch.default_locomotion().max_speed > SimScalar::ZERO
            })
            .filter(|arch| arch.harvester.is_none())
            .filter(|arch| {
                arch.weapon_against(MoverType::Ground, None)
                    .is_some_and(|w| w.melee && reach(w.max_range))
            })
            .map(|arch| arch.unit_type_id)
            .min()
            .ok_or_else(|| "a shipped melee ground archetype of that reach".to_owned())
    }

    /// A flat 64 × 64 world with the shipped catalog.
    fn flat() -> Result<SimWorld, Box<dyn std::error::Error>> {
        Ok(world(
            GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))?,
            11,
        ))
    }

    /// One whole tick with `commands`.
    fn step(world: &mut SimWorld, commands: Vec<PlayerCommand>) {
        world.step(&TickBundle {
            tick: Tick(world.current_tick),
            commands,
            state_checksum: None,
        });
    }

    /// The target of `unit`'s automatic attack, if its front order is one.
    fn acquired(world: &SimWorld, unit: EntityId) -> Option<EntityId> {
        match world.entities.get(&unit)?.order_queue.front()? {
            UnitOrder::AttackTarget {
                target,
                origin: AttackOrigin::Acquired,
            } => Some(*target),
            _ => None,
        }
    }

    /// Test 2 (green before and after `D-H11′`), in the scene of §32.7 test 1: a chooser whose
    /// weapon is melee with a reach above the frontier's melee cutoff acquires an enemy of its
    /// own kind, holding, between its reach and its scan; the enemy steps beyond the scan but
    /// stays seen; a second enemy of that kind appears inside the scan, out of reach. The chooser
    /// switches to it as before the rule: the held target is no longer a scan candidate, and the
    /// keep does not reach a melee chase.
    #[test]
    fn a_melee_chooser_of_long_reach_switches_as_before() -> TestResult {
        let mut world = flat()?;
        let kind = melee_kind(&world, |r| r > FRONTIER_MELEE_REACH_CUTOFF)?;
        let arch = world.catalog.get(kind)?;
        let weapon = arch
            .weapon_against(MoverType::Ground, None)
            .ok_or("the chooser's weapon")?;
        let reach = weapon.max_range + arch.collision_radius * 2;
        let scan = arch.scan_range.max(weapon.max_range) + arch.collision_radius * 2;
        let beyond = scan + SimScalar::ONE;
        assert!(
            scan > reach + SimScalar::ONE,
            "premise: room between reach and scan"
        );
        assert!(arch.sight_radius > beyond, "premise: seen beyond the scan");
        let far = (reach + scan) / 2;
        let near = reach + (far - reach) / 2;
        let origin = SimVec2::from_i32(16, 32);
        let chooser = world.spawn_unit(kind, PlayerId(0), origin)?;
        let first = world.spawn_unit(kind, PlayerId(1), SimVec2::new(origin.x + far, origin.y))?;
        world.entities.get_mut(&first).ok_or("first")?.order_queue =
            [UnitOrder::HoldPosition].into_iter().collect();
        step(&mut world, Vec::new());
        assert_eq!(acquired(&world, chooser), Some(first));
        let at = world.entities.get(&chooser).ok_or("chooser")?.position;
        let gone = world.entities.get_mut(&first).ok_or("first")?;
        gone.position = SimVec2::new(at.x + beyond, at.y);
        gone.pos_at_tick_start = gone.position;
        let second = world.spawn_unit(kind, PlayerId(1), SimVec2::new(at.x, at.y + near))?;
        world.entities.get_mut(&second).ok_or("second")?.order_queue =
            [UnitOrder::HoldPosition].into_iter().collect();
        step(&mut world, Vec::new());
        assert_eq!(acquired(&world, chooser), Some(second));
        Ok(())
    }

    /// Test 3's world checksum after [`SMALL_BATTLE_27_TICKS`] ticks, recorded on the tree
    /// before `D-H11′` (branch `kprime-land`, checksum schema 84, the flag hashed and read by no
    /// rule): the rule leaves the scene's every switch as it was. Re-pinned for checksum schema 85
    /// (plan `2026-12-08-control-spells` §6, 84 -> 85): the spell state and the schema number are
    /// hashed; behaviour unchanged (the trace-identity probe, that state unhashed at schema 84,
    /// reproduces the previous value).
    /// Re-pinned for checksum schema 87 (plan `2026-12-09-nydus-network` §6, 86 -> 87): each carrier's load
    /// countdown (`Entity::load_cooldown`), each unload here's boarding bound (`UnloadHere::boarded_before`) and
    /// the schema number are hashed; behaviour unchanged (the trace-identity probe, that state unhashed at
    /// schema 86, reproduces the previous value).
    /// Re-pinned for checksum schema 88 (plan `2026-12-10-faction-construction` §6, 87 -> 88,
    /// provisional, on plan `2026-12-09-nydus-network`'s 87): each construction record's raiser, hidden
    /// builder and shield gain, each entity's foundation and the schema number are hashed; behaviour
    /// unchanged (the trace-identity probe, that state unhashed at schema 87, reproduces the previous
    /// value). Re-pinned for checksum schema 89 (plan `2026-12-10-cliff-walkers-and-jumpers` §6,
    /// 88 -> 89): each entity's cliff jump and the schema number are hashed; behaviour unchanged
    /// (the latency probe, the jump unhashed at schema 88, reproduces the previous value).
    /// Re-pinned for checksum schema 90 (plan `2026-12-12-sc2-mechanic-gaps` §6, 89 -> 90): each
    /// entity's salvage countdown and the schema number are hashed; behaviour unchanged (WP5's
    /// trace-identity probe reproduces the previous value at schema 89, and the plan's §8 counters
    /// find no event of WP6 or WP7 here; evidence §3, §4).
    /// Re-pinned for checksum schema 91 (plan `2026-12-13-sc2-ability-mode-and-slop-gaps` §6, 90 -> 91):
    /// the autocast disabler's countdown, a spell missile's flight state, each weapon's release slop
    /// and the schema number are hashed; behaviour unchanged (WP6's trace-identity probe reproduces
    /// the previous value at schema 90, and WP7's (e) counter finds no release here that the
    /// per-weapon slop decides differently; evidence §4, §5).
    /// Re-pinned for checksum schema 92 (plan `2026-12-14-morph-sections` §6, 91 -> 92): each
    /// entity's zone search state and the schema number are hashed; behaviour unchanged (WP3's
    /// trace-identity probe reproduces the previous value at schema 91, and no Defender Mode channel
    /// starts here; evidence §1.4, §3).
    /// Re-pinned for checksum schema 93 (plan `2026-12-15-swarm-playable` §6, 92 -> 93): each placed
    /// structure's open footprint, each player's placement-only memory and the schema number are hashed;
    /// behaviour unchanged (WP4's trace-identity probe reproduces the previous value at schema 92, and no
    /// tumor burrows here; evidence §5).
    /// Re-pinned for checksum schema 94 (plan `2026-12-15-hellbat-archon-battlecruiser` WP8, 93 -> 94):
    /// each entity's merge and cast holds, each effect context's cast point and the merge command's
    /// tag are hashed; behaviour unchanged (WP5's trace-identity probe, all of them unhashed at
    /// schema 93, reproduces the previous value).
    /// Re-pinned for rule `D-H29` (plan `2026-11-28-unified-crowd-horizon` Amendment 58, `WP108`; schema
    /// 94 unchanged): a chooser chasing out of reach now takes an equal-rank enemy in reach; the scene's
    /// first substitution is at tick 34 (unit 3 took enemy 15 for the whole-key best 16), and 13 live
    /// switches remain (evidence §10.74).
    const SMALL_BATTLE_27_CHECKSUM: u64 = 17_063_621_266_998_944_145;

    /// Ticks test 3 plays.
    const SMALL_BATTLE_27_TICKS: u32 = 200;

    /// Test 3 (green before and after `D-H11′`): battle 27 in small, four choosers of the long
    /// melee class against twelve touch-range melee enemies, attack-moving through each other:
    /// the choosers' rings fill and they switch targets, by automatic targeting and the
    /// frontier's spill-over, exactly as before the rule (the world checksum after
    /// [`SMALL_BATTLE_27_TICKS`] ticks equals the one recorded without it).
    #[test]
    fn battle_27_in_small_switches_as_before() -> TestResult {
        let mut world = flat()?;
        let big = melee_kind(&world, |r| r > FRONTIER_MELEE_REACH_CUTOFF)?;
        let small = melee_kind(&world, |r| r <= FRONTIER_MELEE_REACH_CUTOFF)?;
        let big_gap = world.catalog.get(big)?.collision_radius * 2 + SimScalar::from_num(0.5);
        let small_gap = world.catalog.get(small)?.collision_radius * 2 + SimScalar::from_num(0.2);
        let mut choosers = Vec::new();
        for row in 0..4_i32 {
            let y = SimScalar::from_i32(28) + big_gap * row;
            choosers.push(world.spawn_unit(
                big,
                PlayerId(0),
                SimVec2::new(SimScalar::from_i32(24), y),
            )?);
        }
        let mut enemies = Vec::new();
        for index in 0..12_i32 {
            let x = SimScalar::from_i32(36) + small_gap * (index % 2);
            let y = SimScalar::from_i32(26) + small_gap * (index / 2);
            enemies.push(world.spawn_unit(small, PlayerId(1), SimVec2::new(x, y))?);
        }
        let orders = vec![
            PlayerCommand {
                player_id: PlayerId(0),
                entities: choosers.clone(),
                order: UnitOrder::AttackMove {
                    target: SimVec2::from_i32(48, 32),
                },
                queue: false,
            },
            PlayerCommand {
                player_id: PlayerId(1),
                entities: enemies,
                order: UnitOrder::AttackMove {
                    target: SimVec2::from_i32(12, 32),
                },
                queue: false,
            },
        ];
        step(&mut world, orders);
        let mut held: Vec<Option<EntityId>> =
            choosers.iter().map(|&c| acquired(&world, c)).collect();
        let mut switches = 0_u32;
        for _ in 1..SMALL_BATTLE_27_TICKS {
            step(&mut world, Vec::new());
            for (index, &chooser) in choosers.iter().enumerate() {
                let now = acquired(&world, chooser);
                let alive = |id: Option<EntityId>| {
                    id.and_then(|id| world.entities.get(&id))
                        .is_some_and(crate::entity::Entity::is_alive)
                };
                if now.is_some() && now != held[index] && alive(held[index]) {
                    switches += 1;
                }
                held[index] = now;
            }
        }
        assert!(
            switches > 0,
            "premise: the choosers switch between live targets"
        );
        assert_eq!(
            world.compute_checksum(),
            SMALL_BATTLE_27_CHECKSUM,
            "{switches} switches"
        );
        Ok(())
    }
}

#[cfg(test)]
mod in_reach_tests {
    //! Plan `2026-11-28-unified-crowd-horizon` Amendment 58, rule `D-H29`, §62.6 test 6: the
    //! scan's in-reach candidate ([`ScanResult::best_in_reach`]) is read with exactly the test of
    //! [`SimWorld::reaches_from_here`]. For every shipped mobile archetype, in its default stance
    //! and in each of its modes (a zoned mode without marks admits nothing), against a ground and
    //! an air target, before any research and after each shipped upgrade in turn: the range the
    //! scan reads (`acquisition_reach(..).0`) equals `entity_weapon_range_of`, and on a grid of
    //! distances around the reach and minimum-range boundaries a scanned target is in reach for
    //! the scan exactly when `reaches_from_here` says so.
    use super::{ScanResult, ScanScope};
    use crate::test_support::world;
    use crate::world::SimWorld;
    use sim_map::{CliffLevel, GameMap, MapCell};
    use sim_types::{EntityId, MoverType, PlayerId, ShapeKind, SimScalar, SimVec2, UnitTypeId};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// Where every chooser stands, world units.
    fn post() -> SimVec2 {
        SimVec2::from_i32(32, 64)
    }

    /// The shipped mobile archetype of lowest type id moving on `mover`.
    fn target_kind(world: &SimWorld, mover: MoverType) -> Result<UnitTypeId, String> {
        world
            .catalog
            .archetypes()
            .filter(|a| {
                a.default_locomotion.mover_type == mover
                    && a.default_locomotion.max_speed > SimScalar::ZERO
                    && !matches!(a.shape, ShapeKind::BuildingDome { .. })
            })
            .map(|a| a.unit_type_id)
            .min()
            .ok_or_else(|| format!("a mobile {mover:?} archetype"))
    }

    /// `chooser`'s scan with `target` alone in the spatial hash.
    fn scan_of(world: &mut SimWorld, chooser: EntityId, target: EntityId) -> Option<ScanResult> {
        let at = world.entities.get(&target)?.position;
        world.spatial_hash.clear();
        world.spatial_hash.insert(target, at);
        let entity = world.entities.get(&chooser)?;
        let arch = world.catalog.get(entity.unit_type_id).ok()?;
        let largest_radius = world
            .catalog
            .archetypes()
            .map(|a| a.collision_radius)
            .fold(SimScalar::ZERO, SimScalar::max);
        let scope = ScanScope {
            stationary: false,
            tracking: None,
            own_target: None,
            tracked: false,
            lifted: world.acquire_lifted(entity, arch),
            largest_radius,
        };
        Some(world.scan_candidates(entity, arch, None, scope, &mut Vec::new(), &mut Vec::new()))
    }

    /// Counts of the comparisons one pass made: (scanned and in reach, scanned and out of reach).
    #[derive(Default)]
    struct Tally {
        inside: u32,
        outside: u32,
    }

    /// One pass over every chooser and both targets; fails on the first disagreement.
    fn check_all(
        world: &mut SimWorld,
        choosers: &[EntityId],
        targets: &[EntityId],
        tally: &mut Tally,
    ) -> TestResult {
        let epsilon = SimScalar::ONE / 64;
        for &chooser in choosers {
            for &target in targets {
                let (entity, target_entity) = (
                    world.entities.get(&chooser).ok_or("chooser")?,
                    world.entities.get(&target).ok_or("target")?,
                );
                let arch = world.catalog.get(entity.unit_type_id)?.clone();
                let target_arch = world.catalog.get(target_entity.unit_type_id)?.clone();
                let Some(weapon) = arch
                    .weapon_in_stance(
                        target_entity.combat_plane(&target_arch),
                        entity.stance_weapons(&arch),
                    )
                    .filter(|weapon| entity.weapon_usable(weapon))
                    .cloned()
                else {
                    continue;
                };
                let range = world.entity_weapon_range_of(entity, &weapon, &arch);
                assert_eq!(
                    world.acquisition_reach(entity, &arch, &weapon).0,
                    range,
                    "{} ({:?}): the scan's range is the weapon's effective range",
                    arch.slug,
                    entity.active_mode
                );
                let radii = entity.firing_radius(&arch) + target_arch.collision_radius;
                let mut distances = vec![
                    range + radii - epsilon,
                    range + radii,
                    range + radii + epsilon,
                ];
                if weapon.min_range > SimScalar::ZERO {
                    let inner = weapon.min_range + radii;
                    distances.extend([inner - epsilon, inner, inner + epsilon]);
                }
                for distance in distances {
                    let at = SimVec2::new(post().x + distance, post().y);
                    let placed = world.entities.get_mut(&target).ok_or("target")?;
                    placed.position = at;
                    placed.pos_at_tick_start = at;
                    let Some(scan) = scan_of(world, chooser, target) else {
                        return Err("scan".into());
                    };
                    if scan.best.is_none() {
                        continue;
                    }
                    let (entity, target_entity) = (
                        world.entities.get(&chooser).ok_or("chooser")?,
                        world.entities.get(&target).ok_or("target")?,
                    );
                    let reaches = world.reaches_from_here(entity, &arch, target_entity);
                    assert_eq!(
                        scan.best_in_reach.is_some(),
                        reaches,
                        "{} ({:?}) against {} at {distance:?}",
                        arch.slug,
                        entity.active_mode,
                        target_arch.slug
                    );
                    if reaches {
                        tally.inside += 1;
                    } else {
                        tally.outside += 1;
                    }
                }
            }
        }
        Ok(())
    }

    /// Test 6.
    #[test]
    fn the_scans_reach_is_reaches_from_here() -> TestResult {
        let map = GameMap::new(128, 128, MapCell::default_ground(CliffLevel(0)))?;
        let mut world = world(map, 29);
        let me = PlayerId(0);
        let kinds: Vec<(UnitTypeId, Vec<Option<String>>)> = world
            .catalog
            .archetypes()
            .filter(|a| {
                !matches!(a.shape, ShapeKind::BuildingDome { .. })
                    && a.default_locomotion.max_speed > SimScalar::ZERO
                    && (a.ground_weapon.is_some() || a.air_weapon.is_some() || a.weapon.is_some())
            })
            .map(|a| {
                let modes = std::iter::once(None)
                    .chain(a.modes.iter().map(|m| Some(m.mode_name.clone())))
                    .collect();
                (a.unit_type_id, modes)
            })
            .collect();
        let mut choosers = Vec::new();
        for (kind, modes) in kinds {
            for mode in modes {
                let id = world.spawn_unit(kind, me, post())?;
                let entity = world.entities.get_mut(&id).ok_or("chooser")?;
                entity.active_mode = mode;
                entity.channeling_remaining_ticks = 0;
                choosers.push(id);
            }
        }
        // Spotters along the row light every boundary the grid visits.
        let spotter = target_kind(&world, MoverType::Ground)?;
        for x in (36..=60).step_by(6) {
            world.spawn_unit(spotter, me, SimVec2::from_i32(x, 72))?;
        }
        world.update_vision();
        let targets = [
            world.spawn_unit(target_kind(&world, MoverType::Ground)?, PlayerId(1), post())?,
            world.spawn_unit(target_kind(&world, MoverType::Air)?, PlayerId(1), post())?,
        ];
        let mut tally = Tally::default();
        check_all(&mut world, &choosers, &targets, &mut tally)?;
        let slugs: Vec<String> = world
            .upgrade_catalog
            .upgrades()
            .map(|u| u.slug.clone())
            .collect();
        let mut researched = 0_u32;
        for slug in slugs {
            if world.research_upgrade(me, &slug).is_ok() {
                researched += 1;
                check_all(&mut world, &choosers, &targets, &mut tally)?;
            }
        }
        assert!(researched > 0, "premise: upgrades were researched");
        assert!(
            tally.inside > 0 && tally.outside > 0,
            "premise: both sides of the boundary were compared ({}, {})",
            tally.inside,
            tally.outside
        );
        Ok(())
    }
}
