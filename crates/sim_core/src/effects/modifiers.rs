//! The combined modifiers of the statuses a unit carries (plan
//! `2026-11-10-spellcaster-mechanics` D-3, §6): stun, movement speed, weapon range, reveal,
//! the suppressions of detection, collision, boarding, Blink and attacks, and (plan
//! `2026-12-08-control-spells` D-5 to D-8) the combat plane, command, energy regeneration,
//! the suppressions of transport and morph, the factor on weapon strikes from the air, the
//! change of ranged weapon strikes, and the rate of production. Control transfer (D-7) is not a modifier: it moves
//! hashed ownership, which `crate::effects::control` settles beside this fold.
//!
//! # Responsibility
//! Folds a unit's statuses into one [`StatusModifiers`] and states how each modifier changes
//! the quantity it governs ([`StatusModifiers::weapon_range`]). Every system that a status may
//! change reads the fold through `Entity::status_modifiers`, never a status by name (C5).
//!
//! # How it fits
//! The fold is a cache on each entity, derived from the hashed status table
//! (`SimWorld::effects`) and the spell catalog, and so left out of the checksum. The effect
//! engine refreshes it whenever it inserts or removes a status of the entity
//! ([`crate::SimWorld::refresh_status_modifiers`]); a refresh of an existing status changes
//! only its duration, which no modifier reads.
//!
//! # Invariants
//! - An entity without statuses carries [`StatusModifiers::NEUTRAL`], under which every
//!   reader computes exactly what it computed before statuses existed.
//! - The fold is independent of the order statuses were applied in: factors multiply, deltas
//!   add, flags or, the range floor is the greatest floor of the statuses that change a range,
//!   and a plane is the one of the bearer's plane-setting status listed last in the catalog
//!   (the table is sorted by status id; validation lets an effect tree apply at most one).

use super::state::EffectWorld;
use crate::catalog::SpellCatalog;
use crate::combat::MIN_DAMAGE_CLAMP;
use sim_types::{EntityId, SimScalar, StatusSpec, TargetPlane};

/// What a unit's statuses do to it, combined.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent modifiers of the status data (stun, reveal, seven suppressions, \
              uncommandable), each read by a different system"
)]
pub struct StatusModifiers {
    /// The unit cannot move, attack or cast (its orders wait).
    pub stun: bool,
    /// Product of the statuses' movement speed factors, non-negative: below 1 slows, above 1
    /// speeds up (saturating).
    pub move_speed_factor: SimScalar,
    /// Sum of the range changes of ranged (non-melee) weapons, world units.
    pub ranged_weapon_range_delta: SimScalar,
    /// Sum of the range changes of every weapon, world units.
    pub weapon_range_delta: SimScalar,
    /// The least range a reduction leaves, world units: the greatest floor among the statuses
    /// that change a range.
    pub range_floor: SimScalar,
    /// The unit is seen through cloak and burrow by every player with vision of it.
    pub reveal: bool,
    /// The unit does not detect.
    pub suppress_detection: bool,
    /// The unit neither pushes nor is pushed, and nothing steers around it.
    pub suppress_collision: bool,
    /// The unit cannot board a transport.
    pub suppress_boarding: bool,
    /// The unit cannot Blink.
    pub suppress_blink: bool,
    /// The unit starts no weapon swing (plan `2026-11-05-sc2-deviation-fixes` Amendment 31,
    /// D-31-4).
    pub suppress_attack: bool,
    /// The unit's melee weapons do not fire: it is aboard a garrison that disables them (plan
    /// `2026-12-09-bunker-garrison` D-4; 5.0.14 `WeaponDisableArray`).
    pub suppress_melee_weapons: bool,
    /// The plane a status puts the unit in for combat and sight (plan
    /// `2026-12-08-control-spells` D-5); `None` leaves its own (`Entity::combat_plane`).
    pub plane: Option<TargetPlane>,
    /// The unit's owner cannot command it (plan `2026-12-08-control-spells` D-6).
    pub uncommandable: bool,
    /// Sum of the statuses' energy regeneration deltas, energy per tick (saturating); the
    /// regeneration it changes is clamped at zero by its reader.
    pub energy_regen_delta_per_tick: SimScalar,
    /// The unit neither loads nor unloads as a transport (plan `2026-12-08-control-spells`
    /// D-7).
    pub suppress_transport: bool,
    /// The unit starts no morph, warp-in or construction (plan `2026-12-08-control-spells`
    /// D-7).
    pub suppress_morph: bool,
    /// Product of the statuses' factors on weapon strikes from air attackers, non-negative
    /// (saturating; plan `2026-12-08-control-spells` D-8).
    pub air_weapon_damage_factor: SimScalar,
    /// Sum of the statuses' changes of each ranged weapon strike on the unit, damage points
    /// (saturating).
    pub ranged_weapon_damage_delta: SimScalar,
    /// Product of the statuses' production rate factors, non-negative (saturating): how many
    /// ticks of production one tick is worth to the unit.
    pub production_rate_factor: SimScalar,
    /// The unit takes no damage (plan `2026-12-15-hellbat-archon-battlecruiser` D-8).
    pub invulnerable: bool,
    /// No weapon, acquisition or ability admits the unit as a target (plan D-8).
    pub untargetable: bool,
    /// The unit neither walks nor turns, nor acts of its own accord (plan D-8).
    pub suppress_moving: bool,
}

impl Default for StatusModifiers {
    fn default() -> Self {
        Self::NEUTRAL
    }
}

impl StatusModifiers {
    /// The modifiers of a unit without statuses: nothing changes.
    pub const NEUTRAL: Self = Self {
        stun: false,
        move_speed_factor: SimScalar::ONE,
        ranged_weapon_range_delta: SimScalar::ZERO,
        weapon_range_delta: SimScalar::ZERO,
        range_floor: SimScalar::ZERO,
        reveal: false,
        suppress_detection: false,
        suppress_collision: false,
        suppress_boarding: false,
        suppress_blink: false,
        suppress_attack: false,
        suppress_melee_weapons: false,
        plane: None,
        uncommandable: false,
        energy_regen_delta_per_tick: SimScalar::ZERO,
        suppress_transport: false,
        suppress_morph: false,
        air_weapon_damage_factor: SimScalar::ONE,
        ranged_weapon_damage_delta: SimScalar::ZERO,
        production_rate_factor: SimScalar::ONE,
        invulnerable: false,
        untargetable: false,
        suppress_moving: false,
    };

    /// Folds the statuses `entity` carries in `effects`, reading their specs from `spells`.
    #[must_use]
    pub fn of(effects: &EffectWorld, spells: &SpellCatalog, entity: EntityId) -> Self {
        effects
            .statuses_of(entity)
            .iter()
            .filter_map(|active| spells.status(active.status))
            .fold(Self::NEUTRAL, |folded, status| folded.with(&status.spec))
    }

    /// These modifiers with a garrison's (plan `2026-12-09-bunker-garrison` D-4): its range
    /// bonus joins the sum of every weapon's range changes (5.0.14 sums the modifications of a
    /// unit's buffs, then the floor applies), and melee weapons stop firing unless it lets them.
    /// `None` leaves them as they are.
    #[must_use]
    pub fn with_garrison(self, garrison: Option<sim_types::GarrisonSpec>) -> Self {
        let Some(garrison) = garrison else {
            return self;
        };
        Self {
            weapon_range_delta: self
                .weapon_range_delta
                .saturating_add(garrison.weapon_range_bonus),
            suppress_melee_weapons: self.suppress_melee_weapons || !garrison.melee_weapons_fire,
            ..self
        }
    }

    /// These modifiers with one more status's.
    #[must_use]
    fn with(self, spec: &StatusSpec) -> Self {
        let changes_range = spec.ranged_weapon_range_delta != SimScalar::ZERO
            || spec.weapon_range_delta != SimScalar::ZERO;
        Self {
            stun: self.stun || spec.stun,
            move_speed_factor: self
                .move_speed_factor
                .saturating_mul(spec.move_speed_factor),
            ranged_weapon_range_delta: self
                .ranged_weapon_range_delta
                .saturating_add(spec.ranged_weapon_range_delta),
            weapon_range_delta: self
                .weapon_range_delta
                .saturating_add(spec.weapon_range_delta),
            range_floor: if changes_range {
                self.range_floor.max(spec.range_floor)
            } else {
                self.range_floor
            },
            reveal: self.reveal || spec.reveal,
            suppress_detection: self.suppress_detection || spec.suppress_detection,
            suppress_collision: self.suppress_collision || spec.suppress_collision,
            suppress_boarding: self.suppress_boarding || spec.suppress_boarding,
            suppress_blink: self.suppress_blink || spec.suppress_blink,
            suppress_attack: self.suppress_attack || spec.suppress_attack,
            suppress_melee_weapons: self.suppress_melee_weapons,
            plane: spec.plane.or(self.plane),
            uncommandable: self.uncommandable || spec.uncommandable,
            energy_regen_delta_per_tick: self
                .energy_regen_delta_per_tick
                .saturating_add(spec.energy_regen_delta_per_tick),
            suppress_transport: self.suppress_transport || spec.suppress_transport,
            suppress_morph: self.suppress_morph || spec.suppress_morph,
            air_weapon_damage_factor: self
                .air_weapon_damage_factor
                .saturating_mul(spec.air_weapon_damage_factor),
            ranged_weapon_damage_delta: self
                .ranged_weapon_damage_delta
                .saturating_add(spec.ranged_weapon_damage_delta),
            production_rate_factor: self
                .production_rate_factor
                .saturating_mul(spec.production_rate_factor),
            invulnerable: self.invulnerable || spec.invulnerable,
            untargetable: self.untargetable || spec.untargetable,
            suppress_moving: self.suppress_moving || spec.suppress_moving,
        }
    }

    /// The raw damage, before shields and armour, a weapon strike of `raw` deals to a unit under
    /// these modifiers when its attacker is in the air plane (plan `2026-12-08-control-spells`
    /// D-8, V-3): `raw` times the factor. A factor of exactly 1 returns `raw` itself, so a unit
    /// without such a status takes every strike as before.
    #[must_use]
    pub fn air_weapon_damage(self, raw: SimScalar) -> SimScalar {
        if self.air_weapon_damage_factor == SimScalar::ONE {
            raw
        } else {
            raw.saturating_mul(self.air_weapon_damage_factor)
        }
    }

    /// The raw damage, before shields and armour, a ranged weapon strike of `raw` deals to a unit
    /// under these modifiers: `raw` plus the statuses' delta. A reduction leaves at least the 0.5
    /// every strike deals ([`MIN_DAMAGE_CLAMP`]), or `raw` itself when that is less, so a strike
    /// never vanishes or heals.
    #[must_use]
    pub fn ranged_weapon_damage(self, raw: SimScalar) -> SimScalar {
        if self.ranged_weapon_damage_delta == SimScalar::ZERO {
            return raw;
        }
        raw.saturating_add(self.ranged_weapon_damage_delta)
            .max(MIN_DAMAGE_CLAMP.min(raw))
    }

    /// The energy regeneration, per tick, of a unit whose archetype regenerates `rate`, under
    /// these modifiers: `rate` plus the statuses' delta, never below zero. With no delta it is
    /// `rate` exactly.
    #[must_use]
    pub fn energy_regen(self, rate: SimScalar) -> SimScalar {
        if self.energy_regen_delta_per_tick == SimScalar::ZERO {
            return rate;
        }
        rate.saturating_add(self.energy_regen_delta_per_tick)
            .max(SimScalar::ZERO)
    }

    /// The range, in world units, of a weapon of `range` (upgrades included) that is `melee` or
    /// ranged, under these modifiers (plan §6.4): range plus the deltas that apply to it, then
    /// no less than the floor. A weapon already at or below the floor keeps its range, and a
    /// weapon no delta applies to is returned unchanged.
    #[must_use]
    pub fn weapon_range(self, range: SimScalar, melee: bool) -> SimScalar {
        let delta = if melee {
            self.weapon_range_delta
        } else {
            self.weapon_range_delta
                .saturating_add(self.ranged_weapon_range_delta)
        };
        if delta == SimScalar::ZERO || range <= self.range_floor {
            return range;
        }
        range.saturating_add(delta).max(self.range_floor)
    }

    /// The movement speed, in world units per tick, of a unit whose speed is `speed` before its
    /// statuses.
    #[must_use]
    pub fn move_speed(self, speed: SimScalar) -> SimScalar {
        if self.move_speed_factor == SimScalar::ONE {
            speed
        } else {
            speed.saturating_mul(self.move_speed_factor)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::StatusModifiers;
    use sim_types::SimScalar;

    fn reduced(ranged: i32, all: i32) -> StatusModifiers {
        StatusModifiers {
            ranged_weapon_range_delta: SimScalar::from_i32(ranged),
            weapon_range_delta: SimScalar::from_i32(all),
            range_floor: SimScalar::from_raw(SimScalar::ONE.raw() / 10),
            ..StatusModifiers::NEUTRAL
        }
    }

    #[test]
    fn neutral_modifiers_change_nothing() {
        let neutral = StatusModifiers::NEUTRAL;
        for range in [0, 1, 6, 13] {
            let range = SimScalar::from_i32(range);
            assert_eq!(neutral.weapon_range(range, false), range);
            assert_eq!(neutral.weapon_range(range, true), range);
        }
        assert_eq!(neutral.move_speed(SimScalar::HALF), SimScalar::HALF);
    }

    #[test]
    fn a_ranged_reduction_spares_melee_and_stops_at_the_floor() {
        let cloud = reduced(-20, 0);
        let floor = cloud.range_floor;
        assert_eq!(cloud.weapon_range(SimScalar::from_i32(5), false), floor);
        assert_eq!(
            cloud.weapon_range(SimScalar::from_i32(5), true),
            SimScalar::from_i32(5)
        );
        // A weapon already at or below the floor keeps its range.
        let short = SimScalar::from_raw(floor.raw() / 2);
        assert_eq!(cloud.weapon_range(short, false), short);
        // A smaller reduction leaves the difference.
        assert_eq!(
            reduced(-2, 0).weapon_range(SimScalar::from_i32(5), false),
            SimScalar::from_i32(3)
        );
    }

    #[test]
    fn an_all_weapons_reduction_reaches_melee_too() {
        let structure = reduced(0, -20);
        assert_eq!(
            structure.weapon_range(SimScalar::from_i32(7), true),
            structure.range_floor
        );
        assert_eq!(
            structure.weapon_range(SimScalar::from_i32(7), false),
            structure.range_floor
        );
    }

    #[test]
    fn an_energy_delta_adds_to_regeneration_and_stops_at_zero() {
        let rate = SimScalar::from_raw(SimScalar::ONE.raw() / 32);
        assert_eq!(StatusModifiers::NEUTRAL.energy_regen(rate), rate);
        let stopped = StatusModifiers {
            energy_regen_delta_per_tick: -rate,
            ..StatusModifiers::NEUTRAL
        };
        assert_eq!(stopped.energy_regen(rate), SimScalar::ZERO);
        let drained = StatusModifiers {
            energy_regen_delta_per_tick: SimScalar::from_i32(-1),
            ..StatusModifiers::NEUTRAL
        };
        assert_eq!(
            drained.energy_regen(rate),
            SimScalar::ZERO,
            "clamped at zero"
        );
        let boosted = StatusModifiers {
            energy_regen_delta_per_tick: rate,
            ..StatusModifiers::NEUTRAL
        };
        assert_eq!(boosted.energy_regen(rate), rate + rate);
    }

    #[test]
    fn an_air_damage_factor_scales_only_when_it_is_not_one() {
        let raw = SimScalar::from_raw(SimScalar::ONE.raw() * 6 + 3);
        assert_eq!(StatusModifiers::NEUTRAL.air_weapon_damage(raw), raw);
        let shrouded = StatusModifiers {
            air_weapon_damage_factor: SimScalar::HALF,
            ..StatusModifiers::NEUTRAL
        };
        assert_eq!(
            shrouded.air_weapon_damage(SimScalar::from_i32(6)),
            SimScalar::from_i32(3)
        );
        let none = StatusModifiers {
            air_weapon_damage_factor: SimScalar::ZERO,
            ..StatusModifiers::NEUTRAL
        };
        assert_eq!(none.air_weapon_damage(raw), SimScalar::ZERO);
    }

    #[test]
    fn a_ranged_damage_delta_leaves_the_minimum_strike() {
        let whole = SimScalar::from_i32;
        assert_eq!(
            StatusModifiers::NEUTRAL.ranged_weapon_damage(whole(6)),
            whole(6)
        );
        let shielded = StatusModifiers {
            ranged_weapon_damage_delta: whole(-2),
            ..StatusModifiers::NEUTRAL
        };
        assert_eq!(shielded.ranged_weapon_damage(whole(6)), whole(4));
        assert_eq!(shielded.ranged_weapon_damage(whole(2)), SimScalar::HALF);
        assert_eq!(shielded.ranged_weapon_damage(whole(1)), SimScalar::HALF);
        // What a barrier leaves of a strike can be less than the minimum: it is never raised.
        let sliver = SimScalar::from_raw(SimScalar::HALF.raw() / 2);
        assert_eq!(shielded.ranged_weapon_damage(sliver), sliver);
        assert_eq!(
            shielded.ranged_weapon_damage(SimScalar::ZERO),
            SimScalar::ZERO
        );
    }

    #[test]
    fn a_speed_factor_scales_speed() {
        let slow = StatusModifiers {
            move_speed_factor: SimScalar::from_raw(SimScalar::ONE.raw() / 4),
            ..StatusModifiers::NEUTRAL
        };
        assert_eq!(slow.move_speed(SimScalar::ONE), slow.move_speed_factor);
    }
}
