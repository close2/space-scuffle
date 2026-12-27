//! # Combat Systems, Weapon State Machine & Damage Resolution
//!
//! Enforces `StarCraft` II-parity weapon state machines, angular turret tracking,
//! target acquisition ranking, shield spillover (B-15: the shield-mitigated remainder, then life
//! armour), and splash falloff.
//!
//! ## Invariants Maintained
//! 1. All calculations use deterministic fixed-point math with zero floating-point operations.
//! 2. Target ranking is strictly deterministic: `(threat DESC, attack target priority DESC,
//!    primary weapon DESC, tie-break ASC, id ASC)`.
//! 3. Minimum damage is clamped to 0.5 HP for non-zero attacks.
//! 4. Shield and life regeneration wait for the archetype's catalog delays
//!    (`shield_regen_delay_ticks`, `hp_regen_delay_ticks`) after sustaining damage; any damage,
//!    to shields or life, restarts both. No vital regenerates before the entity is completed,
//!    and energy regenerates without a delay (`world::upkeep`).
//! 5. A weapon works against a target outside an attack order only when its data lets it
//!    ([`fires_without_attack_order`]), and then a hull weapon never turns the hull: it fires at
//!    what lies in its arc ([`Mandate::OwnInitiative`], plan `2026-11-23-turret-wind-up` D-5).
//! 6. A turret whose weapon locks it while firing ([`WeaponSpec::locks_turret_while_firing`])
//!    does not turn from the start of a swing to the end of its backswing, or until a new swing
//!    starts out of the backswing (plan `2026-11-24-fire-rules` D-2).
//! 7. Between shots (backswing and cooldown) every other turret faces its target at its own
//!    rate, so the next swing never waits for a turn the cooldown left undone (D-3, B-197); a
//!    turret never turns by more than its rate in one tick.
//! 8. A turret whose weapon tracks any enemy ([`WeaponSpec::turret_tracks_any_enemy`]) turns
//!    towards the enemy acquisition chose for it ([`TrackingAim`]) only on a tick the real
//!    weapon leaves it free: no target, or a `Ready` or `RotatingToTarget` weapon whose target
//!    lies outside its engagement band, and never during the swing of a weapon that locks its
//!    turret. It then replaces the idle, so the turret still turns by at most one rate; nothing
//!    else changes: no phase, cooldown, swing, shot or random draw (plan
//!    `2026-11-26-turret-tracking-weapon` D-4). The capability models either a hidden tracking
//!    weapon (the Siege Tank's) or a weapon whose attack-order options are cleared while its
//!    movement gate blocks its fire as its unit walks (the Immortal's and the Colossus', plan
//!    Amendment 2): the only channel to the real weapon is the turret's angle, so a turret
//!    pre-aimed while walking may start the first swing after the unit stops earlier.

use crate::catalog::{AcquireLevel, SplashSpec, UnitArchetype, WeaponSpec};
use crate::entity::{Entity, WeaponPhase};
use rand::Rng;
use sim_types::{
    AllowedMovement, AttackOrigin, AttributeFlags, EntityId, MoverType, PlayerUpgradeState,
    SimAngle, SimScalar, SimVec2, StructureStrike, TurretIdle, UnitOrder,
};

// PERFORMANCE RATIONALE:
// Why: Combat damage resolution happens up to hundreds of times per tick in large engagements.
// What: Pure fixed-point scalar math with no heap allocations or intermediate buffers.
// Trade-off: Exact branch structure mimics SC2 engine execution precisely.

/// A weapon as it acts this tick: its catalog (or siege) spec with the range and the attack
/// period that upgrades and attack-rate buffs resolve to.
///
/// The combat phase and the render snapshot obtain it from `SimWorld::resolved_weapon`, so the
/// cycle combat runs and the cycle the snapshot publishes cannot differ; the weapon state
/// machine steps it as it is. Authored facts are read through [`Self::spec`]; the two resolved
/// values only through this type, never through the spec's own fields of the same names.
// PERFORMANCE RATIONALE:
// Why: Combat steps every armed entity's weapon each tick; an owned spec with the resolved values
// written in copied the whole `WeaponSpec` and allocated its `name` per entity per tick, so any
// new field cost about 2 % of the throughput bench's instructions, whatever it did.
// What: Borrow the spec and carry the two resolved values beside it in a `Copy` view the state
// machine takes by value; `to_spec` builds an owned spec only for a discharged shot.
// Trade-off: Two fields shadow the spec's own: authored facts are read through `spec`, the range
// and period through the view, a split reviewers must keep.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ResolvedWeapon<'a> {
    /// The authored weapon: siege override, ground, generic or air spec.
    pub(crate) spec: &'a WeaponSpec,
    /// Maximum range after the owner's range upgrades and statuses, in world units.
    pub(crate) max_range: SimScalar,
    /// Attack period after cooldown upgrades and attack-rate buffs, in ticks; at least 1.
    pub(crate) period_ticks: u16,
    /// Whether the unit's own motion lets the weapon start a swing this tick
    /// ([`motion_allows_swing`]); `true` for a weapon stepped without its unit's archetype.
    pub(crate) motion_allows_swing: bool,
}

impl<'a> ResolvedWeapon<'a> {
    /// `spec` acting with its authored range and period, as a caller that resolves nothing
    /// steps it ([`step_entity_weapon`]).
    pub(crate) const fn authored(spec: &'a WeaponSpec) -> Self {
        Self {
            spec,
            max_range: spec.max_range,
            period_ticks: spec.period_ticks,
            motion_allows_swing: true,
        }
    }

    /// The spec with the resolved range and period written in, for a discharged shot, which
    /// outlives the borrow of the spec.
    pub(crate) fn to_spec(self) -> WeaponSpec {
        WeaponSpec {
            max_range: self.max_range,
            range_slop: SimScalar::ONE,
            period_ticks: self.period_ticks,
            ..self.spec.clone()
        }
    }
}

/// The result of an applied weapon hit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DamageResolution {
    /// Damage absorbed by plasma shields.
    pub shield_damage: SimScalar,
    /// Damage penetrating to hull hit points.
    pub life_damage: SimScalar,
    /// Whether the target was eliminated by this hit.
    pub killed: bool,
}

/// Minimum damage clamp applied to any penetrating attack in `StarCraft` II.
pub const MIN_DAMAGE_CLAMP: SimScalar = SimScalar::HALF;

/// The structure strike `spec` deals to `target_archetype`, if the target is a structure and
/// the weapon has one (B-82).
fn structure_strike_against<'a>(
    spec: &'a WeaponSpec,
    target_archetype: &UnitArchetype,
) -> Option<&'a StructureStrike> {
    spec.structure_strike.as_ref().filter(|_| {
        target_archetype
            .attributes
            .contains(AttributeFlags::STRUCTURE)
    })
}

/// Raw damage of one strike before falloff and armor, in hit points.
///
/// Sums the base damage, weapon-level scaling and attribute bonuses. Each bonus `spec` authors
/// against an attribute the target has applies with its per-level growth. The attacker's
/// researched bonus damage belongs to those bonuses: it is added once when at least one of them
/// applies, else not at all. A structure struck by a weapon with a
/// structure strike takes that strike and its own per-level growth instead (B-82).
pub(crate) fn raw_strike_damage(
    spec: &WeaponSpec,
    attacker_slug: Option<&str>,
    attacker_upgrades: &PlayerUpgradeState,
    target_archetype: &UnitArchetype,
) -> SimScalar {
    let weapon_lvl = spec
        .weapon_class
        .and_then(|wc| attacker_upgrades.weapon_levels.get(&wc).copied())
        .unwrap_or(0);
    let level = SimScalar::from_i32(i32::from(weapon_lvl));
    if let Some(strike) = structure_strike_against(spec, target_archetype) {
        return strike.damage + strike.upgrade_per_level * level;
    }
    let stat_bonus_dmg = attacker_slug
        .and_then(|slug| attacker_upgrades.unit_stat_modifiers.get(slug))
        .map_or(SimScalar::ZERO, |m| m.bonus_damage_delta);

    // Every attribute bonus the target matches applies, each with its upgrade (B-14).
    let mut raw_damage = spec.base_damage + spec.upgrade_bonus_per_level * level;
    let mut bonus_applies = false;
    for bonus in spec.attribute_bonuses.against(target_archetype.attributes) {
        raw_damage += bonus + spec.bonus_upgrade_per_level * level;
        bonus_applies = true;
    }
    if bonus_applies {
        raw_damage += stat_bonus_dmg;
    }
    raw_damage
}

/// Calculates the exact damage applied by an incoming weapon strike against a target,
/// incorporating attacker weapon levels, target armor levels, target shield levels,
/// and unit-specific stat modifications.
#[must_use]
pub fn calculate_hit_damage_upgraded(
    attacker_spec: &WeaponSpec,
    attacker_slug: Option<&str>,
    attacker_upgrades: &PlayerUpgradeState,
    target_archetype: &UnitArchetype,
    target_upgrades: &PlayerUpgradeState,
    target_shields: SimScalar,
    target_hp: SimScalar,
) -> DamageResolution {
    mitigate_weapon_strike(
        raw_strike_damage(
            attacker_spec,
            attacker_slug,
            attacker_upgrades,
            target_archetype,
        ),
        attacker_spec,
        (target_archetype, ArmorDuring::Bonus(SimScalar::ZERO)),
        target_upgrades,
        target_shields,
        target_hp,
    )
}

/// Mitigates `raw_damage` of one strike of `attacker_spec`: shield armour, spillover, life
/// armour and the minimum clamp, as [`calculate_hit_damage_upgraded`] does after its raw sum.
///
/// The world calls it between the raw sum and the mitigation when the target's barrier
/// ([`crate::entity::BarrierState`]) has absorbed part of the strike: a damage response acts
/// on the damage before defence, as Hardened Shield's cap does in Liquipedia's "Damage
/// Calculation" ("Damage Capped", then defence).
///
/// `target` is the target's archetype and the life armour it holds now beside the archetype's
/// own: [`constructing_armor`].
pub(crate) fn mitigate_weapon_strike(
    raw_damage: SimScalar,
    attacker_spec: &WeaponSpec,
    (target_archetype, armor_during): (&UnitArchetype, ArmorDuring),
    target_upgrades: &PlayerUpgradeState,
    target_shields: SimScalar,
    target_hp: SimScalar,
) -> DamageResolution {
    mitigate_strike(
        raw_damage,
        (target_archetype, armor_during),
        target_upgrades,
        target_shields,
        target_hp,
        structure_strike_against(attacker_spec, target_archetype).is_some_and(|s| s.ignores_armor),
    )
}

/// The life armour a target holds now beside its archetype's own (see [`constructing_armor`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ArmorDuring {
    /// Its archetype's life armour and upgrades, plus this bonus (0 for a completed entity).
    Bonus(SimScalar),
    /// No life armour at all, upgrades included: a foundation whose row disables its armour
    /// while it is built (plan `2026-12-12-sc2-mechanic-gaps` D-8, Q0216 U-43).
    Disabled,
}

/// The life armour a structure of `archetype` holds while it is a foundation
/// (`under_construction`): none when its row disables armour while constructing (5.0.14
/// `ArmorDisabledWhileConstructing`, plan `2026-12-12-sc2-mechanic-gaps` D-8), else its own plus
/// its row's `constructing_armor_bonus` (plan `2026-12-09-nydus-network` D-8; 5.0.14's Nydus
/// Worm, a buff removed by `IsConstructing`); its own alone once it completes and for every row
/// that authors neither.
#[must_use]
pub(crate) fn constructing_armor(
    archetype: &UnitArchetype,
    under_construction: bool,
) -> ArmorDuring {
    if !under_construction {
        ArmorDuring::Bonus(SimScalar::ZERO)
    } else if archetype.foundation.armor_disabled_while_constructing {
        ArmorDuring::Disabled
    } else {
        ArmorDuring::Bonus(archetype.foundation.constructing_armor_bonus)
    }
}

/// The target's life armour: base `life_armor`, plus its armour-class upgrade level, plus its
/// per-unit stat modifier.
fn effective_life_armor(
    target_archetype: &UnitArchetype,
    target_upgrades: &PlayerUpgradeState,
) -> SimScalar {
    let armor_lvl = target_archetype
        .armor_class
        .and_then(|ac| target_upgrades.armor_levels.get(&ac).copied())
        .unwrap_or(0);
    let stat_armor = target_upgrades
        .unit_stat_modifiers
        .get(&target_archetype.slug)
        .map_or(SimScalar::ZERO, |m| m.armor_delta);
    target_archetype.life_armor + SimScalar::from_i32(i32::from(armor_lvl)) + stat_armor
}

/// Applies shield armor, spillover, life armor and the minimum-damage clamp to `raw_damage`.
///
/// A strike against standing shields is first reduced by shield armour (at least 0.5). If that
/// exceeds the shields, the shields take what they have and the rest of the *shield-mitigated*
/// damage, less life armour, reaches life (B-15; Liquipedia "Damage Calculation", "Total
/// Damage"). The 0.5 minimum on that life part is kept pending Q0062. With `ignores_armor`
/// (a structure strike with `ArmorReduction` 0, B-82) neither armour applies, nor the
/// foundation's bonus, the life armour the target holds beyond its archetype's now; a
/// foundation whose armour is [`ArmorDuring::Disabled`] has no life armour (shield armour
/// unchanged, Q0216 U-43).
fn mitigate_strike(
    raw_damage: SimScalar,
    (target_archetype, armor_during): (&UnitArchetype, ArmorDuring),
    target_upgrades: &PlayerUpgradeState,
    target_shields: SimScalar,
    target_hp: SimScalar,
    ignores_armor: bool,
) -> DamageResolution {
    let half = MIN_DAMAGE_CLAMP;
    let life_armor = match armor_during {
        ArmorDuring::Bonus(bonus) if !ignores_armor => {
            effective_life_armor(target_archetype, target_upgrades) + bonus
        }
        ArmorDuring::Bonus(_) | ArmorDuring::Disabled => SimScalar::ZERO,
    };

    let (applied_shield_damage, applied_life_damage) = if target_shields > SimScalar::ZERO {
        let effective_shield_armor = if ignores_armor {
            SimScalar::ZERO
        } else {
            target_archetype.shield_armor
                + SimScalar::from_i32(i32::from(target_upgrades.shield_level))
        };
        let shield_mitigated = (raw_damage - effective_shield_armor).max(half);
        if shield_mitigated <= target_shields {
            (shield_mitigated, SimScalar::ZERO)
        } else {
            let remainder = shield_mitigated - target_shields;
            (target_shields, (remainder - life_armor).max(half))
        }
    } else {
        (SimScalar::ZERO, (raw_damage - life_armor).max(half))
    };

    let remaining_hp = target_hp - applied_life_damage;
    DamageResolution {
        shield_damage: applied_shield_damage,
        life_damage: applied_life_damage,
        killed: remaining_hp <= SimScalar::ZERO,
    }
}

/// Calculates the exact damage applied by an incoming weapon strike against a target.
///
/// Implements `StarCraft` II armor mitigation and shield spillover with default (unupgraded) player state:
/// 1. Computes raw damage including the weapon's bonus against each attribute the target has.
/// 2. If target has active shields, mitigates by `target.shield_armor` (clamped to 0.5 minimum).
/// 3. If that exceeds the remaining shields, the shield-mitigated damage minus the shields spills
///    over into HP, mitigated by `target.life_armor` (clamped to 0.5 minimum; B-15, Q0062).
/// 4. If shields were already 0, raw damage is mitigated directly by `target.life_armor` (clamped to 0.5 minimum).
#[must_use]
pub fn calculate_hit_damage(
    attacker_spec: &WeaponSpec,
    target_archetype: &UnitArchetype,
    target_shields: SimScalar,
    target_hp: SimScalar,
) -> DamageResolution {
    let empty_upgrades = PlayerUpgradeState::default();
    calculate_hit_damage_upgraded(
        attacker_spec,
        None,
        &empty_upgrades,
        target_archetype,
        &empty_upgrades,
        target_shields,
        target_hp,
    )
}

/// Calculates the damage of `splash` to a unit `distance` world units from the impact point:
/// the fraction of the innermost zone that reaches it (see [`SplashSpec::fraction_at`]) of the
/// strike's raw damage with every active upgrade, then mitigated. `None` beyond the last zone.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn calculate_splash_damage_upgraded(
    attacker_spec: &WeaponSpec,
    attacker_slug: Option<&str>,
    attacker_upgrades: &PlayerUpgradeState,
    splash: &SplashSpec,
    distance: SimScalar,
    target_archetype: &UnitArchetype,
    target_upgrades: &PlayerUpgradeState,
    target_shields: SimScalar,
    target_hp: SimScalar,
) -> Option<DamageResolution> {
    let raw_damage = splash_raw_damage(
        attacker_spec,
        attacker_slug,
        attacker_upgrades,
        splash,
        distance,
        target_archetype,
    )?;
    Some(mitigate_weapon_strike(
        raw_damage,
        attacker_spec,
        (target_archetype, ArmorDuring::Bonus(SimScalar::ZERO)),
        target_upgrades,
        target_shields,
        target_hp,
    ))
}

/// The raw damage of `splash` to a unit `distance` world units from the impact point, before
/// armour: the strike's raw damage scaled by the fraction of the innermost zone that reaches
/// it. `None` beyond the last zone.
pub(crate) fn splash_raw_damage(
    attacker_spec: &WeaponSpec,
    attacker_slug: Option<&str>,
    attacker_upgrades: &PlayerUpgradeState,
    splash: &SplashSpec,
    distance: SimScalar,
    target_archetype: &UnitArchetype,
) -> Option<SimScalar> {
    let damage_multiplier = splash.fraction_at(distance)?;

    // PERFORMANCE RATIONALE:
    // Why: Splash runs once per entity in the blast, and a scaled `WeaponSpec` clone allocates.
    // What: Scale the summed raw damage, which also covers the unit-specific stat bonus.
    // Trade-off: None for readability: one multiplication replaces one per damage component.
    Some(
        raw_strike_damage(
            attacker_spec,
            attacker_slug,
            attacker_upgrades,
            target_archetype,
        ) * damage_multiplier,
    )
}

/// Whether area damage centred on a `primary` entity reaches an `other` entity.
///
/// Ground and air are separate planes. A [`MoverType::CliffWalker`] stands in both, so it
/// shares a plane with everything.
#[must_use]
pub const fn shares_combat_plane(primary: MoverType, other: MoverType) -> bool {
    match (primary, other) {
        (MoverType::CliffWalker, _)
        | (_, MoverType::CliffWalker)
        | (MoverType::Air, MoverType::Air) => true,
        (MoverType::Air, _) | (_, MoverType::Air) => false,
        _ => true,
    }
}

/// Calculates the damage of `splash` to a unit `distance` world units from the impact point,
/// without upgrades; see [`calculate_splash_damage_upgraded`].
#[must_use]
pub fn calculate_splash_damage(
    attacker_spec: &WeaponSpec,
    splash: &SplashSpec,
    distance: SimScalar,
    target_archetype: &UnitArchetype,
    target_shields: SimScalar,
    target_hp: SimScalar,
) -> Option<DamageResolution> {
    let empty_upgrades = PlayerUpgradeState::default();
    calculate_splash_damage_upgraded(
        attacker_spec,
        None,
        &empty_upgrades,
        splash,
        distance,
        target_archetype,
        &empty_upgrades,
        target_shields,
        target_hp,
    )
}

/// Key used to deterministically sort target acquisition candidates; the smaller key is the
/// better target.
///
/// Order preference, as `StarCraft` II's automatic targeting (Liquipedia "Automatic
/// Targeting"):
/// 1. `threat` (a threat first; see [`is_threat_to`])
/// 2. `attack_target_priority` (higher first; `CUnit` `AttackTargetPriority`)
/// 3. `primary` (a target for the unit's primary weapon first; `CUnit` `WeaponArray` order)
/// 4. `tie_break` (smaller first): the archetype's tie-break measure (`CWeapon`
///    `AcquirePrioritization`, see [`crate::catalog::AcquireTieBreak`]). It decides only when the
///    unit chooses anew; a kept target is never compared on it.
/// 5. `entity_id` (lower first). Not a game rule: it only decides exact ties, deterministically.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TargetPriorityKey {
    /// Whether the candidate threatens the unit choosing.
    pub threat: bool,
    /// The candidate archetype's attack target priority.
    pub attack_target_priority: u8,
    /// Whether the unit's primary weapon can be used against the candidate.
    pub primary: bool,
    /// The tie-break measure, smaller first: the squared distance to the candidate
    /// (`Closest`), the turn of the firing facing towards it in binary angle units
    /// (`LeastTurning`), or the squared distance from the previous target's last position to
    /// it (`ClosestToPrevious`; the squared distance to the candidate while there is none).
    pub tie_break: SimScalar,
    /// Entity ID tie-breaker.
    pub entity_id: EntityId,
}

impl TargetPriorityKey {
    /// The criteria that let a candidate displace a target the unit keeps: threat, attack
    /// target priority, then the primary weapon (Liquipedia "Automatic Targeting": "a more
    /// important target (according to the first 3 criteria)"). A candidate replaces a kept
    /// target only if this is strictly greater.
    #[must_use]
    pub const fn rank(&self) -> (bool, u8, bool) {
        (self.threat, self.attack_target_priority, self.primary)
    }
}

impl Ord for TargetPriorityKey {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        other
            .rank()
            .cmp(&self.rank())
            .then_with(|| self.tie_break.cmp(&other.tie_break))
            .then_with(|| self.entity_id.0.cmp(&other.entity_id.0))
    }
}

impl PartialOrd for TargetPriorityKey {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// Whether `candidate`, an entity of archetype `candidate_archetype`, threatens a unit of
/// archetype `chooser_archetype` on the plane `chooser_plane` (its stance's, plan
/// `2026-12-08-liberator-defender-viking-landing` D-7; criterion 1 of `StarCraft` II's automatic
/// targeting).
///
/// A candidate is a threat if its archetype is flagged always a threat (`AlwaysThreatens`), or
/// if it has a weapon for which the chooser is a legal target: a weapon against the chooser's
/// mover type whose target flags meet the chooser's attributes. A candidate whose acquire level
/// is [`AcquireLevel::Defensive`] (the workers') threatens only while it is attack-moving
/// (Liquipedia "Automatic Targeting", Threats and Notes). Range and the candidate's order
/// otherwise play no part.
#[must_use]
pub fn is_threat_to(
    candidate_archetype: &UnitArchetype,
    candidate: &Entity,
    chooser_archetype: &UnitArchetype,
    chooser_plane: MoverType,
) -> bool {
    if candidate_archetype.always_a_threat {
        return true;
    }
    if candidate_archetype.acquire_level == AcquireLevel::Defensive && !is_attack_moving(candidate)
    {
        return false;
    }
    candidate_archetype
        .weapon_in_stance(chooser_plane, candidate.stance_weapons(candidate_archetype))
        .is_some_and(|weapon| weapon.target_flags.intersects(chooser_archetype.attributes))
}

/// Whether `entity` carries out an attack-move: its front order is one, or it is an automatic
/// attack that acquisition put in front of one.
fn is_attack_moving(entity: &Entity) -> bool {
    let mut orders = entity.order_queue.iter();
    match orders.next() {
        Some(UnitOrder::AttackMove { .. }) => true,
        Some(UnitOrder::AttackTarget {
            origin: AttackOrigin::Acquired,
            ..
        }) => matches!(orders.next(), Some(UnitOrder::AttackMove { .. })),
        _ => false,
    }
}

/// Checks whether an attacker can engage `target` given range, attributes, and line of fire.
#[must_use]
pub fn is_in_weapon_range(
    attacker_pos: SimVec2,
    attacker_radius: SimScalar,
    target_pos: SimVec2,
    target_radius: SimScalar,
    weapon: &WeaponSpec,
) -> bool {
    let dist = attacker_pos.distance(target_pos);
    let effective_max = weapon.max_range + attacker_radius + target_radius;
    let effective_min = if weapon.min_range > SimScalar::ZERO {
        weapon.min_range + attacker_radius + target_radius
    } else {
        SimScalar::ZERO
    };

    dist <= effective_max && dist >= effective_min
}

/// Checks whether the weapon or turret is oriented within the allowed firing arc.
#[must_use]
pub fn is_within_firing_arc(
    current_aim: SimAngle,
    attacker_pos: SimVec2,
    target_pos: SimVec2,
    firing_arc: SimAngle,
) -> bool {
    let delta = target_pos - attacker_pos;
    if delta.length_sq() <= SimScalar::EPSILON {
        return true;
    }
    let target_angle = SimAngle::atan2(delta.y, delta.x);
    let diff = current_aim.diff(target_angle).unsigned_abs();
    diff <= firing_arc.raw()
}

/// The enemy a weapon cycle is working against, resolved by the combat phase.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WeaponTarget {
    /// Target entity handle.
    pub id: EntityId,
    /// Target centre in world coordinates.
    pub position: SimVec2,
    /// Attacker and target collision radii combined, in world units.
    pub combined_radius: SimScalar,
}

/// Why a weapon works against its target this tick, decided by the combat phase from the unit's
/// orders and passed to [`step_entity_weapon`] (plan `2026-11-23-turret-wind-up` D-5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mandate {
    /// The unit's front order attacks the target, or the unit holds position: the weapon turns
    /// its mount towards the target, a hull weapon by turning the hull.
    AttackOrder,
    /// The weapon fires at a target acquisition tracks for it outside an attack order
    /// ([`fires_without_attack_order`]). The hull belongs to the unit's order, so a hull weapon
    /// starts a swing only at a target already inside its arc and never turns the hull; a
    /// turret slews as under an attack order.
    OwnInitiative,
}

/// Where a turret that tracks any enemy aims this tick, resolved by the combat phase from the
/// enemy acquisition chose for it (`SimWorld::tracked_targets`, plan
/// `2026-11-26-turret-tracking-weapon` D-4): 5.0.14's hidden `90mmCannonsFake`, which shares the
/// Siege Tank's turret and never fires.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrackingAim {
    /// The tracked enemy's centre in world coordinates.
    pub position: SimVec2,
    /// The tracking weapon's turret rate, the most the turret turns in one tick (binary angle).
    pub turn_rate: SimAngle,
}

/// Turns the turret towards `aim` by at most its rate; a target at the turret's own position
/// leaves it as it is.
fn track_turret(entity: &mut Entity, aim: TrackingAim) {
    let delta = aim.position - entity.position;
    if delta.length_sq() <= SimScalar::EPSILON {
        return;
    }
    let bearing = SimAngle::atan2(delta.y, delta.x);
    entity.turret_angle = entity
        .turret_angle
        .rotate_towards(bearing, aim.turn_rate.raw());
}

impl Mandate {
    /// Whether `weapon` may turn its mount towards a target: a turret always, a hull weapon only
    /// under an attack order.
    const fn may_slew(self, weapon: &WeaponSpec) -> bool {
        weapon.has_turret || matches!(self, Self::AttackOrder)
    }
}

/// Whether `weapon` may fire while its unit is in no attack order (plan
/// `2026-11-23-turret-wind-up` D-2): its data clears `StarCraft` II's
/// `OnlyFireWhileInAttackOrder` ([`WeaponSpec::fires_outside_attack_order`]), and, while the
/// unit's order walks it (`walking`, [`Entity::order_walks`]), it is
/// [`AllowedMovement::Moving`]: a `Slowing` weapon's unit may still glide, but not be walked by
/// its order, and a `Stopped` weapon also waits for its unit to come to rest
/// ([`motion_allows_swing`], plan `2026-12-03-slowing-and-no-deceleration` D-6). The mount
/// plays no part.
#[must_use]
pub(crate) fn fires_without_attack_order(weapon: &WeaponSpec, walking: bool) -> bool {
    weapon.fires_outside_attack_order
        && (weapon.allowed_movement == AllowedMovement::Moving || !walking)
}

/// Rotates the weapon mount towards `angle`: a turret by at most its own rate, a hull-mounted
/// weapon by turning the hull within what is left of this tick's hull budget
/// ([`Entity::turn_hull_towards`]).
fn slew_towards(entity: &mut Entity, weapon: &WeaponSpec, angle: SimAngle) {
    if weapon.has_turret {
        let step = weapon.turret_turn_rate.raw();
        entity.turret_angle = entity.turret_angle.rotate_towards(angle, step);
    } else {
        entity.turn_hull_towards(angle);
    }
}

/// Moves a turret whose weapon has no target this tick, as its [`TurretIdle`] says (plan
/// `2026-11-05-sc2-deviation-fixes` WP10, B-30). "Moving" is a tick on which the unit was
/// displaced (`Entity::velocity`, which the movement phase leaves as the displacement achieved),
/// and the default position is the hull's facing. A hull weapon's idle is always `Hold`.
fn idle_turret(entity: &mut Entity, weapon: &WeaponSpec) {
    if !weapon.has_turret {
        return;
    }
    let moving = entity.velocity != SimVec2::ZERO;
    let towards_hull = |rate: SimAngle| {
        entity
            .turret_angle
            .rotate_towards(entity.heading, rate.raw())
    };
    entity.turret_angle = match weapon.turret_idle {
        TurretIdle::Spin { step } => entity.turret_angle + step,
        TurretIdle::Reset { rate } => towards_hull(rate),
        TurretIdle::ResetIfMoving { rate } | TurretIdle::FollowMovement { rate } if moving => {
            towards_hull(rate)
        }
        TurretIdle::Hold | TurretIdle::ResetIfMoving { .. } | TurretIdle::FollowMovement { .. } => {
            entity.turret_angle
        }
    };
}

/// Current aim of the weapon mount: the turret's angle for a turreted weapon, else the hull's.
pub(crate) fn weapon_aim(entity: &Entity, weapon: &WeaponSpec) -> SimAngle {
    if weapon.has_turret {
        entity.turret_angle
    } else {
        entity.heading
    }
}

/// Whether `distance` lies in the engagement band, with `slop` extra reach at the far end.
fn in_engagement_band(
    distance: SimScalar,
    weapon: ResolvedWeapon<'_>,
    combined_radius: SimScalar,
    slop: SimScalar,
) -> bool {
    within_band(
        distance,
        weapon.spec.min_range,
        weapon.max_range + slop,
        combined_radius,
    )
}

/// Whether a centre `distance` (world units) lies in the band a weapon of `min_range` and
/// `max_range` engages from, both measured between the edges, so `combined_radius` (both
/// collision radii) is added to each; a `min_range` of 0 has no near limit. The combat phase
/// asks it with the range its owner's upgrades resolve to.
pub(crate) fn within_band(
    distance: SimScalar,
    min_range: SimScalar,
    max_range: SimScalar,
    combined_radius: SimScalar,
) -> bool {
    let closest = if min_range > SimScalar::ZERO {
        min_range + combined_radius
    } else {
        SimScalar::ZERO
    };
    distance <= max_range + combined_radius && distance >= closest
}

/// Releases the swing against `target`. Returns true when the shot discharges.
///
/// The release is the one place a shot leaves the weapon: a target that left the engagement band
/// plus the weapon's own `RangeSlop` ([`sim_types::WeaponSpec::range_slop`], plan
/// `2026-12-13-sc2-ability-mode-and-slop-gaps` D-9) cancels the swing (phase `Ready`, no
/// cooldown charged); otherwise the cooldown is charged with `period − damage point`, so that
/// the cycle from the start of the swing to the start of the next one is `period_ticks`, and
/// the phase becomes `Backswing` (or `Cooldown` for a weapon without one).
fn release_swing(entity: &mut Entity, weapon: ResolvedWeapon<'_>, target: WeaponTarget) -> bool {
    let distance = entity.position.distance(target.position);
    // An attacker stands still through its wind-up while its target keeps walking; the slop is
    // the reach the swing keeps for that, 1 by default in 5.0.14 (`core` WeaponData:13).
    if !in_engagement_band(
        distance,
        weapon,
        target.combined_radius,
        weapon.spec.range_slop,
    ) {
        entity.weapon_phase = WeaponPhase::Ready;
        return false;
    }
    entity.weapon_cooldown_remaining = weapon
        .period_ticks
        .saturating_sub(weapon.spec.damage_point_ticks);
    entity.weapon_phase = if weapon.spec.backswing_ticks > 0 {
        WeaponPhase::Backswing {
            target_id: target.id,
            remaining_ticks: weapon.spec.backswing_ticks,
        }
    } else {
        WeaponPhase::Cooldown
    };
    true
}

/// Adds the random firing delay of `weapon` to the cooldown its release just charged.
///
/// `StarCraft` II draws a delay from `RandomDelayMin..=RandomDelayMax` before each attack
/// (`core` WeaponData:35–36; the `SC2Mapster` reference: "a random value between the maximum and
/// minimum is selected and used as a delay before firing the weapon"), so volleys drift apart and
/// the mean cycle is `Period` plus the mean delay (plan `2026-11-05-sc2-deviation-fixes` WP11,
/// B-3). The draw is uniform over the fixed-point values of the range, from `rng`, which must be
/// the world's seeded generator; the combat phase calls this in entity order, once per release,
/// so the draws are deterministic. Equal bounds add a fixed delay without a draw, so a weapon
/// without a delay leaves the generator untouched.
///
/// The delay is added to [`Entity::weapon_delay_carry`] and its whole ticks move into the
/// cooldown, so the cycles are the exact sums quantised to ticks. Catalog validation keeps
/// `random_delay_min` above minus the charged cooldown; a cooldown is never taken below 0.
/// Must be called only on the step a shot discharges ([`step_entity_weapon`] returned true).
pub fn charge_random_delay(entity: &mut Entity, weapon: &WeaponSpec, rng: &mut impl Rng) {
    let (min, max) = (weapon.random_delay_min, weapon.random_delay_max);
    if min == SimScalar::ZERO && max == SimScalar::ZERO {
        return;
    }
    let delay = if min == max {
        min
    } else {
        SimScalar::from_raw(rng.gen_range::<i64, _>(min.raw()..=max.raw()))
    };
    let carried = entity.weapon_delay_carry.saturating_add(delay);
    // Q32.32: the whole ticks are the raw value shifted down by 32 (rounding towards −∞).
    let whole = carried.raw() >> 32;
    entity.weapon_delay_carry = carried.saturating_sub(SimScalar::from_raw(whole << 32));
    let cooldown = i64::from(entity.weapon_cooldown_remaining).saturating_add(whole);
    entity.weapon_cooldown_remaining = u16::try_from(cooldown.max(0)).unwrap_or(u16::MAX);
}

/// Starts a swing against `target`. Returns true when the shot discharges in this call.
///
/// A damage point of 0 means the damage lands on the tick the attack starts, as in `StarCraft`
/// II, so such a swing releases at once and never shows a `Windup` (plan
/// `2026-11-04-combat-sc2-alignment` D-3, Q0036). Any other swing winds up for
/// `damage_point_ticks` ticks and releases in [`step_windup`]. Either way the release falls
/// `damage_point_ticks` after the start, which is what keeps the cycle at `period_ticks`.
fn start_swing(entity: &mut Entity, weapon: ResolvedWeapon<'_>, target: WeaponTarget) -> bool {
    entity.engaged_target = Some(target.id);
    // An attack dash ends when the weapon starts to fire (B-43).
    entity.end_attack_dash();
    if weapon.spec.damage_point_ticks == 0 {
        return release_swing(entity, weapon, target);
    }
    entity.weapon_phase = WeaponPhase::Windup {
        target_id: target.id,
        remaining_ticks: weapon.spec.damage_point_ticks,
    };
    false
}

/// The arc within which `weapon` may start a swing against `target`, a half angle: the engaged
/// arc (`StarCraft` II `Arc` ÷ 2 + `ArcSlop`) while the weapon is engaged with `target`, else the
/// acquisition arc (`Arc` ÷ 2). Plan `2026-11-05-sc2-deviation-fixes` WP10, B-29: the `SC2Mapster`
/// editor reference defines `Arc` as the angle within which a weapon acquires a target without
/// turning, and `ArcSlop` as how far outside it the target may go before the weapon loses it.
fn swing_arc(entity: &Entity, weapon: &WeaponSpec, target: WeaponTarget) -> SimAngle {
    if entity.engaged_target == Some(target.id) {
        weapon.firing_arc
    } else {
        weapon.acquire_arc
    }
}

/// Steps a ready weapon: starts the swing if aimed, or begins rotating and starts the swing on
/// this same tick if the turn aligns it ([`slew_and_try_swing`]). Returns true when the shot
/// discharges in this call (a swing with damage point 0, [`start_swing`]).
///
/// A weapon engaged with `target` whose aim has fallen outside the engaged arc has lost it: it
/// must bring the target within the acquisition arc again ([`swing_arc`]). A mount that may not
/// turn under `mandate` ([`Mandate::OwnInitiative`] on the hull) waits for the target to come
/// into its arc instead.
fn step_ready_weapon(
    entity: &mut Entity,
    weapon: ResolvedWeapon<'_>,
    target: WeaponTarget,
    mandate: Mandate,
) -> bool {
    let distance = entity.position.distance(target.position);
    if !in_engagement_band(distance, weapon, target.combined_radius, SimScalar::ZERO) {
        return false;
    }
    let delta = target.position - entity.position;
    let target_angle = SimAngle::atan2(delta.y, delta.x);
    let aim = weapon_aim(entity, weapon.spec);
    if entity.engaged_target == Some(target.id)
        && !is_within_firing_arc(
            aim,
            entity.position,
            target.position,
            weapon.spec.firing_arc,
        )
    {
        entity.engaged_target = None;
    }
    let arc = swing_arc(entity, weapon.spec, target);
    if is_within_firing_arc(aim, entity.position, target.position, arc) {
        // An unrestricted arc removes the aiming gate, not the aiming: the turret
        // or hull keeps slewing, so a firing weapon never stays pointed away.
        if arc >= SimAngle::DEG_180 && mandate.may_slew(weapon.spec) {
            slew_towards(entity, weapon.spec, target_angle);
        }
        // CRITICAL COOLDOWN GUARD:
        // An entity may align with a target while its weapon is on cooldown,
        // but MUST NOT start a swing until cooldown has fully elapsed!
        may_start_swing(entity, weapon) && start_swing(entity, weapon, target)
    } else if !mandate.may_slew(weapon.spec) {
        false
    } else {
        entity.weapon_phase = WeaponPhase::RotatingToTarget {
            target_id: target.id,
        };
        slew_and_try_swing(entity, weapon, target, target_angle)
    }
}

/// Turns the weapon mount towards `target_angle`, then starts the swing at once if that turn
/// brought `target` inside the firing arc and the cooldown has run out.
///
/// This is the one place a rotating weapon checks its alignment, shared by a weapon that starts
/// rotating this tick ([`step_ready_weapon`]) and one that was already rotating
/// ([`step_rotating_weapon`]). `StarCraft` II turns and attacks in one motion: the swing starts
/// on the game loop the target enters the arc (`CWeapon` `Arc`/`ArcSlop`), with no extra loop
/// after the turn (remediation plan §4.2 M-22; plan `2026-11-05-sc2-deviation-fixes` WP1, B-1).
/// An aligned weapon still cooling down returns to `Ready` to wait. Returns true when the shot
/// discharges in this call (a swing with damage point 0, [`start_swing`]).
fn slew_and_try_swing(
    entity: &mut Entity,
    weapon: ResolvedWeapon<'_>,
    target: WeaponTarget,
    target_angle: SimAngle,
) -> bool {
    slew_towards(entity, weapon.spec, target_angle);
    let aim = weapon_aim(entity, weapon.spec);
    let arc = swing_arc(entity, weapon.spec, target);
    if is_within_firing_arc(aim, entity.position, target.position, arc) {
        if may_start_swing(entity, weapon) {
            return start_swing(entity, weapon, target);
        }
        entity.weapon_phase = WeaponPhase::Ready;
    }
    false
}

/// Whether an aimed weapon may start its swing this tick: its cooldown has run out, for a unit
/// with a strike magazine a charge is armed (plan `2026-11-28-broodlings` D-3), and its unit's
/// own motion allows it ([`ResolvedWeapon::motion_allows_swing`], plan
/// `2026-12-03-slowing-and-no-deceleration` D-6). A weapon held by any of them waits as a weapon
/// on cooldown does: it keeps its target and its place in its cycle, and swings on the first tick
/// all allow.
fn may_start_swing(entity: &Entity, weapon: ResolvedWeapon<'_>) -> bool {
    entity.weapon_cooldown_remaining == 0
        && !entity.strike_magazine_empty()
        && weapon.motion_allows_swing
}

/// Whether `entity` stands at rest for `weapon`, a weapon of its archetype `arch` (plan
/// `2026-12-03-slowing-and-no-deceleration` D-6): it took no own step this tick
/// ([`Entity::own_velocity`], written by this tick's movement phase, so pushes never count), its
/// deceleration is instant, the weapon stops it without deceleration, or its own speed is at
/// most its deceleration, so its next glide step is zero ("still decelerating" read with the
/// glide's own law, no constant).
#[must_use]
pub(crate) fn at_rest(entity: &Entity, arch: &UnitArchetype, weapon: &WeaponSpec) -> bool {
    let own = entity.own_velocity;
    own == SimVec2::ZERO
        || entity.locomotion(arch).deceleration >= entity.locomotion(arch).max_speed
        || weapon.stops_without_deceleration
        || own.length() <= entity.locomotion(arch).deceleration
}

/// Whether `entity`'s own motion lets `weapon` start a swing (plan
/// `2026-12-03-slowing-and-no-deceleration` D-6, B-178; `StarCraft` II's `AllowedMovement`):
/// a `Moving` weapon at any time; a `Slowing` weapon while its unit still decelerates, so at any
/// time the order's own rule allows; a `Stopped` weapon only once its unit is [`at_rest`]. Both
/// mandates read it: under an attack order it is the only motion condition; outside one it adds
/// to [`fires_without_attack_order`]'s.
#[must_use]
pub(crate) fn motion_allows_swing(
    entity: &Entity,
    arch: &UnitArchetype,
    weapon: &WeaponSpec,
) -> bool {
    weapon.allowed_movement != AllowedMovement::Stopped || at_rest(entity, arch, weapon)
}

/// Steps a rotating weapon until it is aligned, or returns it to ready if the target left.
/// Returns true when the shot discharges in this call (a swing with damage point 0 that starts
/// on the call it is aligned, [`start_swing`]). A mount that may no longer turn under `mandate`
/// stops rotating and steps as a ready weapon.
fn step_rotating_weapon(
    entity: &mut Entity,
    weapon: ResolvedWeapon<'_>,
    target: WeaponTarget,
    mandate: Mandate,
) -> bool {
    if !mandate.may_slew(weapon.spec) {
        entity.weapon_phase = WeaponPhase::Ready;
        return step_ready_weapon(entity, weapon, target, mandate);
    }
    let distance = entity.position.distance(target.position);
    if !in_engagement_band(distance, weapon, target.combined_radius, SimScalar::ZERO) {
        entity.weapon_phase = WeaponPhase::Ready;
        return false;
    }
    let delta = target.position - entity.position;
    slew_and_try_swing(entity, weapon, target, SimAngle::atan2(delta.y, delta.x))
}

/// Steps a swing bound to `bound`. Returns true when the shot discharges.
///
/// `target_opt` must be `bound` or absent. A turret follows the target through the wind-up,
/// unless its weapon locks it while firing ([`WeaponSpec::locks_turret_while_firing`]). A swing
/// without its target, or whose target left
/// the engagement band, is cancelled: no shot, and no cooldown is charged. A wind-up releases
/// on the step that brings `remaining_ticks` to 0 ([`release_swing`]). The rule never creates
/// a `Windup` with 0 ticks left (a damage point of 0 releases in [`start_swing`]); one set
/// from outside still releases on its next step.
fn step_windup(
    entity: &mut Entity,
    weapon: ResolvedWeapon<'_>,
    target_opt: Option<WeaponTarget>,
    bound: EntityId,
    remaining_ticks: u16,
) -> bool {
    let Some(target) = target_opt.filter(|target| target.id == bound) else {
        entity.weapon_phase = WeaponPhase::Ready;
        return false;
    };
    // A locked turret holds while its weapon fires (plan `2026-11-24-fire-rules` D-2, B-179):
    // the release checks the band, not the arc, so the lock changes no damage.
    if weapon.spec.has_turret && !weapon.spec.locks_turret_while_firing {
        let delta = target.position - entity.position;
        slew_towards(entity, weapon.spec, SimAngle::atan2(delta.y, delta.x));
    }

    let remaining_ticks = remaining_ticks.saturating_sub(1);
    if remaining_ticks > 0 {
        entity.weapon_phase = WeaponPhase::Windup {
            target_id: bound,
            remaining_ticks,
        };
        return false;
    }
    release_swing(entity, weapon, target)
}

/// Advances the weapon state machine for an entity for a single tick.
///
/// `target_opt` is the available enemy this weapon should work against; during a swing the
/// caller passes the swing's bound target. `mandate` says why: under an attack order (or a hold)
/// the mount turns towards the target, outside one a hull weapon never turns the hull
/// ([`Mandate`]). Returns true when a shot discharges this tick. A hidden actor (carried, or inside
/// a structure while it gathers) returns false without changing any field, including cooldown.
///
/// The attack cycle is `weapon.period_ticks` for every damage point: a swing that starts on
/// tick T releases on T + `damage_point_ticks` (on T itself for a damage point of 0) and charges
/// `period − damage point` ticks of cooldown, so the next swing can start on T + `period_ticks`.
pub fn step_entity_weapon(
    entity: &mut Entity,
    weapon: &WeaponSpec,
    target_opt: Option<WeaponTarget>,
    mandate: Mandate,
) -> bool {
    step_entity_weapon_tracking(entity, weapon, target_opt, mandate, None)
}

/// [`step_entity_weapon`] for a unit whose turret also tracks an enemy, `tracking` (plan
/// `2026-11-26-turret-tracking-weapon` D-4; module invariant 8).
///
/// The real weapon owns the turret on a tick it has a target and is in `Windup`, `Backswing` or
/// `Cooldown`, or its target lies in its engagement band. Otherwise the turret is free: with no
/// target the tracking aim replaces the idle ([`TurretIdle`]); with a target out of band (the
/// ready step turns nothing) the turret turns towards the aim after the step. A weapon that locks
/// its turret holds it for tracking too through its wind-up and backswing. Tracking changes no
/// phase, cooldown, engagement or swing, and draws nothing. Returns what [`step_entity_weapon`]
/// returns.
///
/// `weapon` acts with its authored range and period; the combat phase, which resolves them for
/// upgrades and buffs, steps the weapon through [`step_resolved_weapon`].
pub fn step_entity_weapon_tracking(
    entity: &mut Entity,
    weapon: &WeaponSpec,
    target_opt: Option<WeaponTarget>,
    mandate: Mandate,
    tracking: Option<TrackingAim>,
) -> bool {
    step_resolved_weapon(
        entity,
        ResolvedWeapon::authored(weapon),
        target_opt,
        mandate,
        tracking,
    )
}

/// [`step_entity_weapon_tracking`] for a weapon whose range and period are resolved for its
/// owner's upgrades and its attack-rate buffs ([`ResolvedWeapon`]): the combat phase's step,
/// which borrows the authored spec instead of building an owned one.
pub(crate) fn step_resolved_weapon(
    entity: &mut Entity,
    weapon: ResolvedWeapon<'_>,
    target_opt: Option<WeaponTarget>,
    mandate: Mandate,
    tracking: Option<TrackingAim>,
) -> bool {
    // A hidden unit (valid cargo, or a gatherer inside a structure; plan
    // `2026-11-24-hidden-harvesters` D-4) has no weapon participation; even cooldown/phase
    // remain frozen. A garrisoned passenger fires out (plan `2026-12-09-bunker-garrison` D-5).
    if entity.is_hidden() && !entity.fires_from_cargo() {
        return false;
    }
    // A weapon working against another target, or none, is no longer engaged (B-29).
    if entity.engaged_target.is_some() && entity.engaged_target != target_opt.map(|t| t.id) {
        entity.engaged_target = None;
    }
    let locked = weapon.spec.locks_turret_while_firing
        && matches!(
            entity.weapon_phase,
            WeaponPhase::Windup { .. } | WeaponPhase::Backswing { .. }
        );
    let tracking = tracking.filter(|_| !locked);
    if target_opt.is_none() {
        match tracking {
            Some(aim) => track_turret(entity, aim),
            None => idle_turret(entity, weapon.spec),
        }
    }
    // Decrement weapon cooldown if running
    entity.weapon_cooldown_remaining = entity.weapon_cooldown_remaining.saturating_sub(1);

    // If cooldown has elapsed, promote Cooldown phase to Ready immediately
    // so that target acquisition and windup can begin without a 1-tick latency.
    if entity.weapon_phase == WeaponPhase::Cooldown && entity.weapon_cooldown_remaining == 0 {
        entity.weapon_phase = WeaponPhase::Ready;
    }

    // A ready or rotating weapon whose target lies outside its band turns nothing this tick
    // (D-4 rule 2), so the turret is free for tracking after the step.
    let free_with_target = tracking.and_then(|aim| {
        let target = target_opt?;
        let distance = entity.position.distance(target.position);
        (matches!(
            entity.weapon_phase,
            WeaponPhase::Ready | WeaponPhase::RotatingToTarget { .. }
        ) && !in_engagement_band(distance, weapon, target.combined_radius, SimScalar::ZERO))
        .then_some(aim)
    });
    let released = step_weapon_phase(entity, weapon, target_opt, mandate);
    if let Some(aim) = free_with_target {
        track_turret(entity, aim);
    }
    released
}

/// Steps the weapon's phase machine for one tick once the cooldown has been counted down: the
/// dispatch of [`step_entity_weapon`]. Returns true when a shot discharges this tick.
fn step_weapon_phase(
    entity: &mut Entity,
    weapon: ResolvedWeapon<'_>,
    target_opt: Option<WeaponTarget>,
    mandate: Mandate,
) -> bool {
    match entity.weapon_phase {
        WeaponPhase::Ready => {
            target_opt.is_some_and(|target| step_ready_weapon(entity, weapon, target, mandate))
        }
        WeaponPhase::RotatingToTarget { .. } => {
            if let Some(target) = target_opt {
                step_rotating_weapon(entity, weapon, target, mandate)
            } else {
                entity.weapon_phase = WeaponPhase::Ready;
                false
            }
        }
        WeaponPhase::Windup {
            target_id,
            remaining_ticks,
        } => step_windup(entity, weapon, target_opt, target_id, remaining_ticks),
        WeaponPhase::Backswing {
            target_id,
            remaining_ticks,
        } => step_backswing(
            entity,
            weapon,
            target_opt,
            target_id,
            remaining_ticks,
            mandate,
        ),
        WeaponPhase::Cooldown => {
            face_target_between_shots(entity, weapon.spec, target_opt, mandate);
            false
        }
    }
}

/// Turns a weapon's mount towards its target between shots, without changing the weapon's
/// phase: 5.0.14's `CWeaponLegacy` default `LegacyOptions FaceTargetWhileInCooldown 1` (`core`
/// WeaponData:34), which no weapon clears.
///
/// A turret turns at its own rate (plan `2026-11-24-fire-rules` D-3, B-197). A hull weapon turns
/// the hull, within what is left of this tick's hull budget ([`Entity::turn_hull_towards`]: the
/// stationary rate for a standing unit, none for a structure), only when it works for an attack
/// order (`mandate`, [`Mandate::AttackOrder`]) and no pursuit aims the hull
/// ([`Entity::hull_aimed_by_weapon`]: the unit holds or is immobile); pursuit aims the hull of
/// every other unit under an attack order in its band (plan `2026-11-25-wind-up-and-hold-facing`
/// D-4, B-199). With no target nothing turns.
fn face_target_between_shots(
    entity: &mut Entity,
    weapon: &WeaponSpec,
    target_opt: Option<WeaponTarget>,
    mandate: Mandate,
) {
    let Some(target) = target_opt else {
        return;
    };
    let hull_is_the_weapons =
        matches!(mandate, Mandate::AttackOrder) && entity.hull_aimed_by_weapon();
    if weapon.has_turret || hull_is_the_weapons {
        let delta = target.position - entity.position;
        slew_towards(entity, weapon, SimAngle::atan2(delta.y, delta.x));
    }
}

/// Steps a backswing: a lock on orders that never delays the next attack.
///
/// The backswing loses one tick. While the cooldown runs, it is only the follow-through of the
/// last shot: it ends in `Cooldown`, or carries on, and the mount faces its target meanwhile
/// ([`face_target_between_shots`]), a turret unless its weapon locks it while firing (plan
/// `2026-11-24-fire-rules` D-2, D-3; the lock never holds a hull). Once the cooldown has run
/// out, the weapon
/// steps exactly as a `Ready` weapon would this tick. If that starts a swing or turns the
/// weapon towards `target_opt`, the backswing has ended; if nothing starts (no target, or the
/// target is out of the engagement band), the backswing runs on to its end as before, so the
/// unit stays anchored and presented as attacking for its full follow-through.
///
/// This matches `StarCraft` II, where the cooldown runs from the start of the attack in
/// parallel with the backswing, so the next attack is never delayed by it (plan
/// `2026-11-04-combat-sc2-alignment` D-2, Q0038). `bound` is the target of the swing whose
/// follow-through this is; `remaining_ticks` is the backswing left before this tick. Returns
/// true when the shot discharges in this call: a swing with damage point 0 that starts out of
/// the backswing releases at once (D-3). `mandate` is passed on to the ready step and to the
/// facing between shots.
fn step_backswing(
    entity: &mut Entity,
    weapon: ResolvedWeapon<'_>,
    target_opt: Option<WeaponTarget>,
    bound: EntityId,
    remaining_ticks: u16,
    mandate: Mandate,
) -> bool {
    let remaining_ticks = remaining_ticks.saturating_sub(1);
    if entity.weapon_cooldown_remaining == 0 {
        if let Some(target) = target_opt {
            entity.weapon_phase = WeaponPhase::Ready;
            let released = step_ready_weapon(entity, weapon, target, mandate);
            if entity.weapon_phase != WeaponPhase::Ready {
                return released;
            }
        }
    }
    // Nothing started, so the ready step turned nothing: the mount faces its target as between
    // any two shots, unless its weapon locks its turret until the follow-through ends (D-2).
    if !(weapon.spec.has_turret && weapon.spec.locks_turret_while_firing) {
        face_target_between_shots(entity, weapon.spec, target_opt, mandate);
    }
    entity.weapon_phase = match (remaining_ticks, entity.weapon_cooldown_remaining) {
        (0, 0) => WeaponPhase::Ready,
        (0, _) => WeaponPhase::Cooldown,
        (remaining_ticks, _) => WeaponPhase::Backswing {
            target_id: bound,
            remaining_ticks,
        },
    };
    false
}

#[cfg(test)]
mod tests {
    //! Unit tests of the motion gate of plan `2026-12-03-slowing-and-no-deceleration` D-6, on a
    //! scratch copy of the first shipped armed mobile archetype.

    use super::{at_rest, fires_without_attack_order, motion_allows_swing};
    use crate::catalog::UnitArchetype;
    use crate::entity::Entity;
    use sim_types::{AllowedMovement, EntityId, PlayerId, SimScalar, SimVec2, WeaponSpec};

    /// A scratch archetype of top speed 0.1 braking at 0.01, and its weapon with `movement`.
    fn glider(movement: AllowedMovement) -> Result<(UnitArchetype, WeaponSpec), &'static str> {
        let catalogs = crate::test_support::shipped_catalogs();
        let mut arch = catalogs
            .units
            .archetypes()
            .find(|arch| {
                arch.weapon.is_some() && arch.default_locomotion.max_speed > SimScalar::ZERO
            })
            .ok_or("a shipped armed unit")?
            .clone();
        arch.default_locomotion.max_speed = SimScalar::from_num(0.1);
        arch.default_locomotion.deceleration = SimScalar::from_num(0.01);
        let mut weapon = arch.weapon.clone().ok_or("its weapon")?;
        weapon.allowed_movement = movement;
        weapon.stops_without_deceleration = false;
        weapon.fires_outside_attack_order = true;
        Ok((arch, weapon))
    }

    /// A unit of `arch` whose own motion this tick was `own` world units per tick along x.
    fn moving(arch: &UnitArchetype, own: f64) -> Entity {
        let mut entity = Entity::from_archetype(EntityId(1), PlayerId(0), SimVec2::ZERO, arch);
        entity.own_velocity = SimVec2::new(SimScalar::from_num(own), SimScalar::ZERO);
        entity
    }

    #[test]
    fn a_unit_is_at_rest_once_its_next_glide_step_is_zero() -> Result<(), &'static str> {
        let (arch, weapon) = glider(AllowedMovement::Stopped)?;
        assert!(at_rest(&moving(&arch, 0.0), &arch, &weapon));
        assert!(at_rest(&moving(&arch, 0.01), &arch, &weapon));
        assert!(!at_rest(&moving(&arch, 0.02), &arch, &weapon));
        let mut halting = weapon.clone();
        halting.stops_without_deceleration = true;
        assert!(at_rest(&moving(&arch, 0.05), &arch, &halting));
        let mut instant = arch.clone();
        instant.default_locomotion.deceleration = instant.default_locomotion.max_speed;
        assert!(at_rest(&moving(&instant, 0.05), &instant, &weapon));
        Ok(())
    }

    #[test]
    fn only_a_stopped_weapon_waits_for_rest() -> Result<(), &'static str> {
        for (movement, waits) in [
            (AllowedMovement::Stopped, true),
            (AllowedMovement::Slowing, false),
            (AllowedMovement::Moving, false),
        ] {
            let (arch, weapon) = glider(movement)?;
            assert_eq!(
                motion_allows_swing(&moving(&arch, 0.05), &arch, &weapon),
                !waits,
                "{movement:?}"
            );
            assert!(motion_allows_swing(&moving(&arch, 0.0), &arch, &weapon));
        }
        Ok(())
    }

    #[test]
    fn outside_an_attack_order_a_gliding_unit_fires_only_by_both_rules() -> Result<(), &'static str>
    {
        // P-12's own-initiative branch: the order no longer walks the unit, but it glides; a
        // `Stopped` weapon also waits for rest, a `Slowing` one fires while it glides.
        for (movement, fires) in [
            (AllowedMovement::Stopped, false),
            (AllowedMovement::Slowing, true),
        ] {
            let (arch, weapon) = glider(movement)?;
            let unit = moving(&arch, 0.05);
            let allowed = fires_without_attack_order(&weapon, false)
                && motion_allows_swing(&unit, &arch, &weapon);
            assert_eq!(allowed, fires, "{movement:?}");
        }
        Ok(())
    }

    /// Plan `2026-12-12-sc2-mechanic-gaps` D-8: a foundation whose row disables its armour while
    /// it is built holds none; one that does not (the Nydus Worm analogue) holds its bonus; a
    /// completed structure holds its own.
    #[test]
    fn a_foundation_holds_its_rows_construction_armour() -> Result<(), &'static str> {
        use super::{constructing_armor, ArmorDuring};
        let catalogs = crate::test_support::shipped_catalogs();
        let mut disabled = 0;
        for arch in catalogs.units.archetypes() {
            let foundation = arch.foundation;
            let during = constructing_armor(arch, true);
            if foundation.armor_disabled_while_constructing {
                disabled += 1;
                assert_eq!(during, ArmorDuring::Disabled, "{}", arch.slug);
            } else {
                assert_eq!(
                    during,
                    ArmorDuring::Bonus(foundation.constructing_armor_bonus),
                    "{}",
                    arch.slug
                );
            }
            assert_eq!(
                constructing_armor(arch, false),
                ArmorDuring::Bonus(SimScalar::ZERO)
            );
        }
        if disabled == 0 {
            return Err("some shipped row disables its armour while built");
        }
        Ok(())
    }
}
