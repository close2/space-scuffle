//! Detonation: a unit releases its weapon's area where it stands and dies (plan
//! `2026-12-12-sc2-mechanic-gaps` D-3; 5.0.14's `Explode` command and `BanelingExplode` death
//! response, both running the weapon effect `VolatileBurst`).
//!
//! # Responsibility
//! Owns [`SimWorld::resolve_detonation`], the release of one unit's
//! [`sim_types::DetonationSpec`] weapon with no target, and [`SimWorld::release_death_bursts`],
//! the reap-phase pass that detonates every dead unit whose detonation runs on death.
//!
//! # How it fits
//! The `Detonate` ability effect (`world/abilities.rs` `commit_cast`) calls the release for the
//! caster. The reap (`SimWorld::reap_dead_and_emit_shatter`) runs the death pass first, before
//! anything removes the dead. The release builds the same [`HitSource`] and [`ResolvedHit`] the
//! weapon phase builds for an attacker-centred area whose target is gone (`area_at_attacker`:
//! the unit's position, its combat plane, its heading, radius 0) and calls the attack's own
//! `apply_splash`, so damage, upgrades, armour, the structure strike (B-82), the level rule and
//! the splash look are the attack's; the other-level strike, which needs a target, is not run
//! (evidence V-1).
//!
//! # Invariants
//! - A unit detonates at most once: every release, and the suicide of an attack
//!   (`dispatch_shot`), sets `Entity::detonated`, and neither path releases a unit that has it.
//! - A hidden unit (loaded, inside a structure) does not burst on death (5.0.14
//!   `CasterIsNotHidden`).
//! - The death pass walks the dead in `EntityId` order and repeats until a pass finds no new
//!   burster, so a chain resolves in one tick, independent of insertion order; it ends because
//!   each pass marks every unit it releases.
//! - `Entity::detonated` is set only on a unit whose life is then 0, which the same tick's reap
//!   removes, so the checksum never reads it.

use super::{HitSource, ResolvedHit};
use crate::world::SimWorld;
use sim_types::{EffectSource, EntityId, SimScalar, WeaponKey};

impl SimWorld {
    /// Releases `unit`'s detonation (D-3): the area of its [`sim_types::DetonationSpec`] weapon
    /// around its position, with no target, then sets its life and shields to 0 and marks it
    /// detonated. A unit that is gone, has no detonation, or has detonated already is left as
    /// it was.
    pub(crate) fn resolve_detonation(&mut self, unit: EntityId) {
        let Some(entity) = self.entities.get(&unit).filter(|entity| !entity.detonated) else {
            return;
        };
        let Ok(arch) = self.catalog.get(entity.unit_type_id) else {
            return;
        };
        let Some(spec) = arch.capabilities.detonation else {
            return;
        };
        let Some(weapon) = arch.weapon_in_slot(spec.weapon).cloned() else {
            return;
        };
        let Some(splash) = weapon.splash.clone() else {
            return;
        };
        let slug = arch.slug.clone();
        let plane = entity.combat_plane(arch);
        let area = ResolvedHit {
            position: entity.position,
            angle: entity.heading,
            plane,
            radius: SimScalar::ZERO,
        };
        let source = HitSource {
            weapon: &weapon,
            slug: Some(&slug),
            owner: entity.owner,
            attacker: Some(unit),
            origin: entity.position,
            strikes: weapon.attacks_count.max(1),
            effect: EffectSource {
                unit_type: arch.unit_type_id,
                weapon: WeaponKey {
                    slot: spec.weapon,
                    mode: None,
                },
            },
            attacker_plane: plane,
        };
        self.apply_splash(source, &splash, area, None);
        if let Some(entity) = self.entities.get_mut(&unit) {
            entity.detonated = true;
            entity.hp = SimScalar::ZERO;
            entity.shields = SimScalar::ZERO;
        }
    }

    /// Reap phase: detonates every dead unit whose detonation runs on death and that has not
    /// detonated and is not hidden (D-3, 5.0.14 `BanelingExplode`), in `EntityId` order, and
    /// again for the units those bursts killed, until a pass finds none (module invariants).
    // PERFORMANCE RATIONALE:
    // Why: The pass runs every tick; the bursters cannot be released while the entity map is
    //      walked, and a fresh list each tick would allocate.
    // What: One walk over the entities fills a retained list, then each listed unit is
    //      released; a tick with no dead burster writes nothing and allocates nothing.
    // Trade-off: An O(N) scan of the entities each tick with a catalog lookup only for the
    //      dead, and the list's high-water capacity.
    pub(crate) fn release_death_bursts(&mut self) {
        let mut bursters = std::mem::take(&mut self.combat.bursters);
        loop {
            bursters.clear();
            bursters.extend(
                self.entities
                    .values()
                    .filter(|entity| {
                        !entity.is_alive()
                            && !entity.detonated
                            && !entity.is_hidden()
                            && self.catalog.get(entity.unit_type_id).is_ok_and(|arch| {
                                arch.capabilities
                                    .detonation
                                    .is_some_and(|spec| spec.on_death)
                            })
                    })
                    .map(|entity| entity.id),
            );
            if bursters.is_empty() {
                break;
            }
            for &unit in &bursters {
                self.resolve_detonation(unit);
            }
        }
        self.combat.bursters = bursters;
    }
}
