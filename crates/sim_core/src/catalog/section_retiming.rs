//! The validation of research that re-times a section inside a mode's channel: the landing
//! glide (plan `2026-12-13-sc2-ability-mode-and-slop-gaps` D-2: 5.0.14's Smart Servos on the
//! Viking's `AssaultMode` `Mover` section) and the `Collide` tick (plan
//! `2026-12-14-morph-sections` D-2: Smart Servos on `FighterMode`'s `Collide` section).
//!
//! # Responsibility
//! [`UnitCatalog::validate_landing_retimings`] refuses, with a typed
//! [`SimCoreError::CatalogInvalidValue`] naming the upgrade and the field, every
//! [`UpgradeEffect::ModifyModeTiming`] whose landing glide the simulation could not apply under
//! some set of completed upgrades: a glide delta on a mode without a `landing`; a glide that
//! could start before the channel's tick 0; a re-timed glide that could end at or before its
//! start; and a glide that could end after the shorter of the mode's two channels, entering or
//! leaving (the landing reads the window against the channel of the direction it places).
//! [`UnitCatalog::validate_collide_retimings`] refuses, the same way, a collide delta on a
//! direction that authors no `Collide` tick, and one that could move the tick before the
//! channel's tick 0 or to or past the re-timed channel's end.
//!
//! # How it fits
//! [`UnitCatalog::validate_upgrade_references`] runs both after the channel re-timings are
//! checked (`validate_mode_timings`, which keeps each channel non-negative). The readers,
//! `world::abilities::researched_landing`, `researched_collide_ticks` and
//! `researched_channel_ticks`, read only re-timings that passed them.
//!
//! # Invariants
//! - Each bound is linear in the completed set, so its least value over every set is the
//!   authored value plus the negative parts of each upgrade's own contribution; the check is
//!   exact, not a sample of sets.
//! - A mode without glide deltas keeps the authored check (`catalog/modes.rs`,
//!   `0 <= glide_from_ticks <= glide_until_ticks`); only the channel bounds are added for it.
//!   A mode without collide deltas keeps the authored check of `catalog/modes.rs` (the tick
//!   lies below its channel).

use super::UnitCatalog;
use crate::error::{SimCoreError, SimResult};
use crate::upgrades::UpgradeCatalog;
use sim_types::{SimScalar, UpgradeEffect};
use std::collections::BTreeMap;

/// The least value, over every set of completed upgrades seen so far, of each bound of one
/// mode's landing glide, in ticks of the channel.
#[derive(Debug, Clone, Copy)]
struct GlideReach {
    /// The glide's start.
    start: SimScalar,
    /// The glide's end less its start.
    length: SimScalar,
    /// The entering channel's fixed time less the glide's end.
    enter_slack: SimScalar,
    /// The leaving channel's fixed time less the glide's end.
    leave_slack: SimScalar,
    /// Whether an upgrade seen so far moves the glide (a glide delta that is not zero).
    retimed: bool,
}

/// Adds `delta`'s negative part to `least`: the least value of a bound once one more upgrade may
/// or may not be completed.
fn lower(least: SimScalar, delta: SimScalar) -> SimScalar {
    least.saturating_add(delta.min(SimScalar::ZERO))
}

impl UnitCatalog {
    /// Rejects landing re-timings that could leave the channel or the glide's own order (module
    /// docs), naming the upgrade whose delta first crosses a bound, in upgrade-id order. Run
    /// after `validate_upgrade_effect` has resolved every target and mode.
    pub(super) fn validate_landing_retimings(&self, upgrades: &UpgradeCatalog) -> SimResult<()> {
        let mut reach: BTreeMap<(&str, &str), GlideReach> = BTreeMap::new();
        for upgrade in upgrades.upgrades() {
            for effect in &upgrade.effects {
                let UpgradeEffect::ModifyModeTiming {
                    target_slug,
                    mode_name,
                    cast_ticks_delta,
                    leave_cast_ticks_delta,
                    glide_from_ticks_delta: from,
                    glide_until_ticks_delta: until,
                    ..
                } = effect
                else {
                    continue;
                };
                let invalid = |field: &str, reason| SimCoreError::CatalogInvalidValue {
                    definition: upgrade.slug.clone(),
                    field: format!("ModifyModeTiming.{field}"),
                    reason,
                };
                let Some(mode) = self
                    .get_by_slug(target_slug)
                    .and_then(|target| target.get_mode(mode_name))
                else {
                    continue;
                };
                let moves_glide = *from != SimScalar::ZERO || *until != SimScalar::ZERO;
                let Some(landing) = mode.landing else {
                    if moves_glide {
                        let field = if *from == SimScalar::ZERO {
                            "glide_until_ticks_delta"
                        } else {
                            "glide_from_ticks_delta"
                        };
                        return Err(invalid(field, "needs a mode that authors a landing"));
                    }
                    continue;
                };
                let entry = reach
                    .entry((target_slug.as_str(), mode_name.as_str()))
                    .or_insert_with(|| GlideReach {
                        start: landing.glide_from_ticks,
                        length: landing
                            .glide_until_ticks
                            .saturating_sub(landing.glide_from_ticks),
                        enter_slack: SimScalar::from_num(mode.cast_ticks)
                            .saturating_sub(landing.glide_until_ticks),
                        leave_slack: SimScalar::from_num(mode.leave_cast_ticks)
                            .saturating_sub(landing.glide_until_ticks),
                        retimed: false,
                    });
                entry.start = lower(entry.start, *from);
                entry.length = lower(entry.length, until.saturating_sub(*from));
                let enter = SimScalar::from_num(*cast_ticks_delta);
                let leave = SimScalar::from_num(*leave_cast_ticks_delta);
                entry.enter_slack = lower(entry.enter_slack, enter.saturating_sub(*until));
                entry.leave_slack = lower(entry.leave_slack, leave.saturating_sub(*until));
                entry.retimed |= moves_glide;
                if entry.start < SimScalar::ZERO {
                    return Err(invalid(
                        "glide_from_ticks_delta",
                        "must not start the landing glide before the channel's tick 0",
                    ));
                }
                if entry.retimed && entry.length <= SimScalar::ZERO {
                    return Err(invalid(
                        "glide_until_ticks_delta",
                        "must keep the landing glide's end after its start",
                    ));
                }
                if entry.enter_slack < SimScalar::ZERO || entry.leave_slack < SimScalar::ZERO {
                    return Err(invalid(
                        "glide_until_ticks_delta",
                        "must keep the landing glide's end within the mode's channels",
                    ));
                }
            }
        }
        Ok(())
    }
}

/// The least value, over every set of completed upgrades seen so far, of each bound of one
/// direction's `Collide` tick, in ticks of the channel.
#[derive(Debug, Clone, Copy)]
struct CollideReach {
    /// The tick itself.
    tick: i64,
    /// The channel's fixed time less the tick.
    slack: i64,
}

impl UnitCatalog {
    /// Rejects `Collide` re-timings that could leave the channel (module docs), naming the
    /// upgrade whose delta first crosses a bound, in upgrade-id order. Run after
    /// `validate_upgrade_effect` has resolved every target and mode.
    pub(super) fn validate_collide_retimings(&self, upgrades: &UpgradeCatalog) -> SimResult<()> {
        let mut reach: BTreeMap<(&str, &str, bool), CollideReach> = BTreeMap::new();
        for upgrade in upgrades.upgrades() {
            for effect in &upgrade.effects {
                let UpgradeEffect::ModifyModeTiming {
                    target_slug,
                    mode_name,
                    cast_ticks_delta,
                    leave_cast_ticks_delta,
                    collide_ticks_delta,
                    leave_collide_ticks_delta,
                    ..
                } = effect
                else {
                    continue;
                };
                let Some(mode) = self
                    .get_by_slug(target_slug)
                    .and_then(|target| target.get_mode(mode_name))
                else {
                    continue;
                };
                for (leaving, field, delta, channel_delta) in [
                    (
                        false,
                        "collide_ticks_delta",
                        *collide_ticks_delta,
                        *cast_ticks_delta,
                    ),
                    (
                        true,
                        "leave_collide_ticks_delta",
                        *leave_collide_ticks_delta,
                        *leave_cast_ticks_delta,
                    ),
                ] {
                    let invalid = |reason| SimCoreError::CatalogInvalidValue {
                        definition: upgrade.slug.clone(),
                        field: format!("ModifyModeTiming.{field}"),
                        reason,
                    };
                    let Some(authored) = mode.collide_ticks_for(leaving) else {
                        if delta != 0 {
                            return Err(invalid("needs a mode that authors that Collide tick"));
                        }
                        continue;
                    };
                    let channel = if leaving {
                        mode.leave_cast_ticks
                    } else {
                        mode.cast_ticks
                    };
                    let entry = reach
                        .entry((target_slug.as_str(), mode_name.as_str(), leaving))
                        .or_insert_with(|| CollideReach {
                            tick: i64::from(authored),
                            slack: i64::from(channel) - i64::from(authored),
                        });
                    entry.tick += i64::from(delta.min(0));
                    entry.slack += (i64::from(channel_delta) - i64::from(delta)).min(0);
                    if entry.tick < 0 {
                        return Err(invalid(
                            "must not move the Collide tick before the channel's tick 0",
                        ));
                    }
                    if entry.slack < 1 {
                        return Err(invalid(
                            "must keep the Collide tick below the channel's end",
                        ));
                    }
                }
            }
        }
        Ok(())
    }
}
