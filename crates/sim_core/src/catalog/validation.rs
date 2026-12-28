//! Safe authored-data validation before lossy catalog DTO conversion.
//!
//! Preserves existing valid f32/f64 quantization while rejecting nonfinite and
//! out-of-range fixed-point input, narrowing identifier/footprint conversions and
//! blank identities. It also rejects every value the tick loop cannot handle: a
//! zero divisor, an empty attack cadence, an inverted range or a body with no size
//! fails here, once, instead of on every peer during a match. This is safety
//! validation, not a balance audit: odd but runnable authored values remain legal.

use super::placement_rules::{
    PlacementRulesFile, ResourceFootprintDef, MAX_REACH_SIDE, MAX_RESOURCE_SIDE,
};
use super::transport_validation::MAX_CARGO_SIZE;
use super::CatalogError;
use super::{
    MissilePhaseDef, PhaseEndDef, PrimaryWeapon, SplashShapeDef, SplashSpecDef,
    StructureArchetypeDef, ThrowDef, TurretIdleDef, UnitArchetypeDef, UnitModeSpecDef,
    WeaponSpecDef,
};
use crate::error::{SimCoreError, SimResult};
use crate::movement::tuning::STALL_REPATH_TICKS;
use crate::weapon_timing::AttackRate;
use sim_map::MAX_SIGHT_RADIUS_CELLS;
use sim_types::{
    AbilityEffectSpec, AbilitySpec, AbilityTargetKind, AttackCommand, AttackVisibility, Attribute,
    AttributeFlags, MissileValidation, MoverType, PlacementFlag, ProjectileTargetLossBehavior,
    ResourceKind, ShapeKind, SimAngle, SimScalar, SplashCliff, SplashImpact, WeaponVisualKind,
    MAX_UNEVEN_STRIKE_GAPS,
};

/// Most movers a weapon's missile may choose from, and most phases a mover may have (plan
/// `2026-11-27-weapon-delivery` D-4): the Phoenix's launch has three movers counting its ammo
/// unit's, and three phases; bounded lists keep a launch's clone and the flight time small.
const MAX_MISSILE_MOVERS: usize = 4;

/// Checks one mover's phases (plan `2026-11-27-weapon-delivery` D-4) under `field`: at least one
/// and at most [`MAX_MISSILE_MOVERS`]; each start speed not negative and not above its top speed,
/// each acceleration not negative, each top speed positive; every phase but the last ends, and
/// the last does not ([`validate_phase_end`]). Returns the mover's top speed.
fn validate_mover_phases(
    definition: &str,
    field: &str,
    phases: &[MissilePhaseDef],
) -> SimResult<SimScalar> {
    let list = format!("{field}.phases");
    if phases.is_empty() || phases.len() > MAX_MISSILE_MOVERS {
        return Err(invalid(definition, &list, "one to four phases"));
    }
    let mut previous_end: Option<PhaseEndDef> = None;
    let mut top = SimScalar::ZERO;
    for (index, phase) in phases.iter().enumerate() {
        let field = format!("{list}[{index}]");
        positive(definition, &format!("{field}.max_speed"), phase.max_speed)?;
        nonnegative(
            definition,
            &format!("{field}.acceleration"),
            f64::from(phase.acceleration),
        )?;
        if let Some(speed) = phase.speed {
            nonnegative(definition, &format!("{field}.speed"), f64::from(speed))?;
            if speed > phase.max_speed {
                return Err(invalid(
                    definition,
                    &format!("{field}.speed"),
                    "must not exceed max_speed",
                ));
            }
        }
        let end = format!("{field}.ends");
        match (phase.ends, index + 1 == phases.len()) {
            (None, false) => {
                return Err(invalid(definition, &end, "every phase but the last ends"));
            }
            (Some(_), true) => {
                return Err(invalid(definition, &end, "the last phase does not end"))
            }
            (Some(ends), false) => {
                validate_phase_end(definition, &end, previous_end, ends)?;
                previous_end = Some(ends);
            }
            (None, true) => {}
        }
        validate_phase_shape(definition, &field, phase, index + 1 == phases.len())?;
        top = top.max(SimScalar::from_f32_lossy(phase.max_speed));
    }
    let banded = phases
        .iter()
        .filter(|phase| {
            phase
                .throw
                .is_some_and(|throw| throw.yaw_band.is_some() || throw.pitch_band.is_some())
        })
        .count();
    if banded > 1 {
        return Err(invalid(
            definition,
            &list,
            "at most one phase draws a banded throw (one draw per missile)",
        ));
    }
    Ok(top)
}

/// Checks one phase's path shape under `field` (plan `2026-11-27-missile-throws-and-escorts`
/// D-1): a throw has a `Flown` end, so it is never the last phase and never ends by nearing the
/// target, a vector with a horizontal direction ([`validate_throw`]); a turn rate only on a
/// phase without a throw, above zero and below 180° per tick (a faster turn is authored
/// `None`: it re-aims at once).
fn validate_phase_shape(
    definition: &str,
    field: &str,
    phase: &MissilePhaseDef,
    last: bool,
) -> SimResult<()> {
    if let Some(throw) = phase.throw {
        let at = format!("{field}.throw");
        if last {
            return Err(invalid(
                definition,
                &at,
                "a throw is never the last phase: a missile ends guided",
            ));
        }
        if !matches!(phase.ends, Some(PhaseEndDef::Flown(_))) {
            return Err(invalid(
                definition,
                &format!("{field}.ends"),
                "a throw phase ends after a path flown",
            ));
        }
        validate_throw(definition, &at, throw)?;
    }
    if let Some(rate) = phase.turn_rate {
        let at = format!("{field}.turn_rate");
        if phase.throw.is_some() {
            return Err(invalid(
                definition,
                &at,
                "a throw flies a straight line and does not turn",
            ));
        }
        positive(definition, &at, rate)?;
        if rate >= 180.0 {
            return Err(invalid(
                definition,
                &at,
                "must be below 180 degrees per tick (a faster turn is authored None)",
            ));
        }
    }
    Ok(())
}

/// Checks a throw under `field`: every component finite, the vector's horizontal part not zero
/// once quantized (a vertical throw has no direction in the plane: refused, not guessed), the
/// gravity not negative, and each band `0 < inner ≤ outer ≤ 90` degrees.
fn validate_throw(definition: &str, field: &str, throw: ThrowDef) -> SimResult<()> {
    let (x, y, z) = throw.vector;
    for (axis, value) in [("x", x), ("y", y), ("z", z)] {
        scalar(
            definition,
            &format!("{field}.vector.{axis}"),
            f64::from(value),
        )?;
    }
    if SimScalar::from_f32_lossy(x) == SimScalar::ZERO
        && SimScalar::from_f32_lossy(y) == SimScalar::ZERO
    {
        return Err(invalid(
            definition,
            &format!("{field}.vector"),
            "must have a horizontal part (a vertical or zero throw has no direction)",
        ));
    }
    nonnegative(
        definition,
        &format!("{field}.gravity"),
        f64::from(throw.gravity),
    )?;
    for (name, band) in [
        ("yaw_band", throw.yaw_band),
        ("pitch_band", throw.pitch_band),
    ] {
        if let Some(band) = band {
            let at = format!("{field}.{name}");
            positive(definition, &format!("{at}.inner"), band.inner)?;
            positive(definition, &format!("{at}.outer"), band.outer)?;
            if band.inner > band.outer || band.outer > 90.0 {
                return Err(invalid(
                    definition,
                    &at,
                    "needs 0 < inner <= outer <= 90 degrees",
                ));
            }
        }
    }
    Ok(())
}

/// Checks one phase end under `field` against the previous phase's (plan
/// `2026-11-28-missile-movers-b52` D-4): its distance positive; a `Flown` end beyond a previous
/// `Flown` one, a `Remaining` end nearer the target than a previous `Remaining` one, and never a
/// `Flown` end after a `Remaining` one, whose order would depend on the launch distance.
fn validate_phase_end(
    definition: &str,
    field: &str,
    previous: Option<PhaseEndDef>,
    end: PhaseEndDef,
) -> SimResult<()> {
    positive(definition, field, end.distance())?;
    match (previous, end) {
        (Some(PhaseEndDef::Flown(before)), PhaseEndDef::Flown(after)) if after <= before => Err(
            invalid(definition, field, "must exceed the previous phase's end"),
        ),
        (Some(PhaseEndDef::Remaining(before)), PhaseEndDef::Remaining(after))
            if after >= before =>
        {
            Err(invalid(
                definition,
                field,
                "must be nearer the target than the previous phase's end",
            ))
        }
        (Some(PhaseEndDef::Remaining(_)), PhaseEndDef::Flown(_)) => Err(invalid(
            definition,
            field,
            "the path flown cannot be ordered after a distance to the target",
        )),
        _ => Ok(()),
    }
}

pub(super) fn invalid(definition: &str, field: &str, reason: &'static str) -> SimCoreError {
    SimCoreError::CatalogInvalidValue {
        definition: definition.to_owned(),
        field: field.to_owned(),
        reason,
    }
}

pub(crate) fn validate_slug(slug: &str) -> SimResult<()> {
    if slug.trim().is_empty() {
        return Err(invalid(slug, "slug", "must not be blank"));
    }
    Ok(())
}

fn scalar(definition: &str, field: &str, value: f64) -> SimResult<()> {
    if !value.is_finite() || value < f64::from(i32::MIN) || value >= f64::from(i32::MAX) + 1.0 {
        return Err(invalid(
            definition,
            field,
            "must be finite and representable in Q32.32 simulation units",
        ));
    }
    Ok(())
}

/// Rejects a start energy above the maximum: a new entity starts with at most a full pool.
/// Both values are authored decimals, already checked finite and nonnegative.
fn start_energy(definition: &str, start: f64, max: f64) -> SimResult<()> {
    if start > max {
        return Err(invalid(
            definition,
            "start_energy",
            "must not exceed max_energy",
        ));
    }
    Ok(())
}

pub(super) fn nonnegative(definition: &str, field: &str, value: f64) -> SimResult<()> {
    scalar(definition, field, value)?;
    if value < 0.0 {
        return Err(invalid(definition, field, "must be nonnegative"));
    }
    Ok(())
}

/// Rejects a value that would not remain strictly positive once quantized to Q32.32.
pub(super) fn positive(definition: &str, field: &str, value: f32) -> SimResult<()> {
    scalar(definition, field, f64::from(value))?;
    if SimScalar::from_f32_lossy(value) <= SimScalar::ZERO {
        return Err(invalid(
            definition,
            field,
            "must remain strictly positive after Q32.32 conversion",
        ));
    }
    Ok(())
}

/// Rejects a sight radius that vision would have to shorten.
fn sight(definition: &str, field: &str, value: f64) -> SimResult<()> {
    nonnegative(definition, field, value)?;
    if value > f64::from(MAX_SIGHT_RADIUS_CELLS) {
        return Err(invalid(
            definition,
            field,
            "must not exceed the maximum sight radius supported by vision",
        ));
    }
    Ok(())
}

/// Rejects an authored detection radius that is not above zero once quantized, or that vision
/// would have to shorten (plan `2026-11-23-vision-and-detection` D-2). `None` detects nothing.
fn detection(definition: &str, value: Option<f64>) -> SimResult<()> {
    let Some(value) = value else {
        return Ok(());
    };
    sight(definition, "detection_radius", value)?;
    if SimScalar::from_num(value) <= SimScalar::ZERO {
        return Err(invalid(
            definition,
            "detection_radius",
            "must lie above zero; omit the field for a unit that does not detect",
        ));
    }
    Ok(())
}

fn angle(definition: &str, field: &str, value: f32) -> SimResult<()> {
    if !value.is_finite() {
        return Err(invalid(
            definition,
            field,
            "angle in degrees must be finite",
        ));
    }
    Ok(())
}

/// Checks an angular rate in degrees per tick: finite, above 0 and at most 180.
///
/// 180 degrees per tick is half a turn, which reaches any facing in one tick (no two facings
/// are further apart), so a larger rate would mean nothing more. A rate of 0 would never
/// turn at all. Values outside the range are rejected rather than clamped.
fn rate_per_tick(definition: &str, field: &str, value: f32) -> SimResult<()> {
    angle(definition, field, value)?;
    if value <= 0.0 || value > 180.0 {
        return Err(invalid(
            definition,
            field,
            "must lie in 0 < degrees per tick <= 180",
        ));
    }
    Ok(())
}

/// Requires `shield_regen_delay_ticks` exactly when the archetype has shields: a shielded
/// archetype without it would never know when to regenerate, and an unshielded one with it
/// carries a value nothing reads. `has_shields` is `max_shields > 0` as authored.
fn shield_regen_delay(definition: &str, has_shields: bool, delay: Option<u16>) -> SimResult<()> {
    match (has_shields, delay) {
        (true, None) => Err(invalid(
            definition,
            "shield_regen_delay_ticks",
            "must be set when max_shields is positive",
        )),
        (false, Some(_)) => Err(invalid(
            definition,
            "shield_regen_delay_ticks",
            "must be absent when max_shields is zero",
        )),
        _ => Ok(()),
    }
}

/// Requires a structure's `scan_range` exactly when it is `armed` (has a ground or an air
/// weapon), as a finite, nonnegative world-unit value: an unarmed structure acquires nothing, so
/// a scan range on it is a value nothing reads.
fn structure_scan_range(definition: &str, armed: bool, scan_range: Option<f64>) -> SimResult<()> {
    match (armed, scan_range) {
        (true, None) => Err(invalid(
            definition,
            "scan_range",
            "must be set on a structure with a weapon",
        )),
        (false, Some(_)) => Err(invalid(
            definition,
            "scan_range",
            "must be absent on a structure without a weapon",
        )),
        (true, Some(value)) => {
            scalar(definition, "scan_range", value)?;
            nonnegative(definition, "scan_range", value)
        }
        (false, None) => Ok(()),
    }
}

/// Requires `energy_regen_per_tick` to be 0 when the archetype has no energy (`max_energy` 0):
/// a rate nothing can show is a value nothing reads (plan `2026-11-23-regeneration` D-2). Both
/// values are authored decimals, already checked finite and nonnegative.
fn energy_regen(definition: &str, max_energy: f64, rate: f64) -> SimResult<()> {
    if max_energy == 0.0 && rate > 0.0 {
        return Err(invalid(
            definition,
            "energy_regen_per_tick",
            "must be zero when max_energy is zero",
        ));
    }
    Ok(())
}

/// Requires `hp_regen_delay_ticks` to be 0 when the archetype does not regenerate life: a delay
/// on an archetype with no life regeneration is a value nothing reads. `regenerates` is
/// `hp_regen_per_tick > 0` as authored; any delay, 0 included, is legal when it regenerates.
fn hp_regen_delay(definition: &str, regenerates: bool, delay: u16) -> SimResult<()> {
    if !regenerates && delay > 0 {
        return Err(invalid(
            definition,
            "hp_regen_delay_ticks",
            "must be zero when hp_regen_per_tick is zero",
        ));
    }
    Ok(())
}

/// Checks `turn_before_move` against the unit's speed and hull rates. Runs after both rates are
/// validated, so each lies in `0 < degrees per tick <= 180`.
///
/// A flag on a unit that cannot move is a value nothing reads. A flagged unit gains no ground
/// while it turns in place, so the stall counter of an order counts those ticks: a hull that
/// needed more than `STALL_REPATH_TICKS` ticks to take the first step of a reversal would drop
/// its route mid-turn (and at very low rates abandon the order). It turns in place at the
/// stationary rate `s` until the rest of the half turn fits in one moving tick `r`, and steps on
/// the next tick: `ceil(max(0, 32 768 − r) ÷ s) + 1` ticks, in binary units per tick computed
/// with the loader's own conversion.
fn turn_before_move(
    definition: &str,
    flagged: bool,
    max_speed: f32,
    turn_rate_deg_per_tick: f32,
    stationary_turn_rate_deg_per_tick: f32,
) -> SimResult<()> {
    if !flagged {
        return Ok(());
    }
    if max_speed <= 0.0 {
        return Err(invalid(
            definition,
            "turn_before_move",
            "must be false when max_speed is zero",
        ));
    }
    let moving = u32::from(super::binary_angle(turn_rate_deg_per_tick).raw());
    let stationary = u32::from(super::binary_angle(stationary_turn_rate_deg_per_tick).raw());
    let half_turn = u32::from(SimAngle::DEG_180.raw());
    let rest = half_turn.saturating_sub(moving);
    let in_place = (stationary > 0).then(|| rest.div_ceil(stationary));
    if in_place.is_none_or(|ticks| ticks + 1 > u32::from(STALL_REPATH_TICKS)) {
        return Err(invalid(
            definition,
            "turn_before_move",
            "requires hull rates that take the first step of a reversal within the stall repath window (25 ticks)",
        ));
    }
    Ok(())
}

fn positive_rate(definition: &str, field: &str, rate: SimScalar) -> SimResult<()> {
    AttackRate::new(rate).map_err(|_| {
        invalid(
            definition,
            field,
            "attack rate must remain strictly positive after Q32.32 conversion",
        )
    })?;
    Ok(())
}

/// Checks a structure row's attributes (plan `2026-11-23-structure-attributes` D-2): at least one,
/// none twice, and `Structure` among them. Any other attribute is allowed, because the game puts
/// `Light` on a structure (the Creep Tumor); `Structure` is the one every structure has.
fn structure_attributes(definition: &str, attributes: &[Attribute]) -> SimResult<()> {
    if attributes.is_empty() {
        return Err(invalid(
            definition,
            "attributes",
            "must name at least one attribute",
        ));
    }
    for (index, attribute) in attributes.iter().enumerate() {
        if attributes[..index].contains(attribute) {
            return Err(invalid(
                definition,
                &format!("attributes.{attribute:?}"),
                "listed twice",
            ));
        }
    }
    if !attributes.contains(&Attribute::Structure) {
        return Err(invalid(
            definition,
            "attributes",
            "a structure has the Structure attribute",
        ));
    }
    Ok(())
}

/// Checks a unit row's authored attribute `bits` (plan `2026-11-23-structure-attributes` D-3):
/// every bit names an attribute, at least one is set (an archetype with none matches no weapon's
/// target flags, so nothing could attack it), and `Structure` is not among them, which only a
/// structure row has.
fn unit_attributes(definition: &str, bits: u16) -> SimResult<()> {
    let Some(flags) = AttributeFlags::from_bits(bits) else {
        return Err(invalid(
            definition,
            "attributes",
            "names a bit no attribute has",
        ));
    };
    if flags.is_empty() {
        return Err(invalid(
            definition,
            "attributes",
            "must name at least one attribute; an archetype without one matches no weapon's \
             target flags",
        ));
    }
    if flags.contains(AttributeFlags::STRUCTURE) {
        return Err(invalid(
            definition,
            "attributes",
            "only a structure row has the Structure attribute",
        ));
    }
    Ok(())
}

fn ability_rates(definition: &str, prefix: &str, abilities: &[AbilitySpec]) -> SimResult<()> {
    for (index, ability) in abilities.iter().enumerate() {
        for (field, value) in [
            ("energy_cost", ability.energy_cost),
            ("cast_range", ability.cast_range),
        ] {
            if value < SimScalar::ZERO {
                return Err(invalid(
                    definition,
                    &format!("{prefix}[{index}].{field}"),
                    "must be nonnegative",
                ));
            }
        }
        if let AbilityEffectSpec::BlinkTeleport {
            max_range,
            placement_range,
            ..
        } = &ability.effect
        {
            for (field, value) in [
                ("max_range", max_range),
                ("placement_range", placement_range),
            ] {
                if *value < SimScalar::ZERO {
                    return Err(invalid(
                        definition,
                        &format!("{prefix}[{index}].effect.{field}"),
                        "must be nonnegative",
                    ));
                }
            }
        }
        if let AbilityEffectSpec::Overclock(spec) = &ability.effect {
            for (field, value) in [
                ("speed_multiplier", spec.speed_multiplier),
                ("hp_cost", spec.hp_cost),
            ] {
                if value < SimScalar::ZERO {
                    return Err(invalid(
                        definition,
                        &format!("{prefix}[{index}].effect.{field}"),
                        "must be nonnegative",
                    ));
                }
            }
            positive_rate(
                definition,
                &format!("{prefix}[{index}].effect.attack_rate_multiplier"),
                spec.attack_rate_multiplier,
            )?;
        }
    }
    Ok(())
}

impl UnitArchetypeDef {
    /// Checks the Overclock capability's rates, when authored: each finite, the HP cost and speed
    /// multiplier nonnegative, and the attack-rate multiplier a positive rate.
    fn validate_overclock(&self) -> SimResult<()> {
        if let Some(overclock) = &self.capabilities.overclock {
            for (field, value) in [
                ("capabilities.overclock.hp_cost", overclock.hp_cost),
                (
                    "capabilities.overclock.speed_multiplier",
                    overclock.speed_multiplier,
                ),
                (
                    "capabilities.overclock.attack_rate_multiplier",
                    overclock.attack_rate_multiplier,
                ),
            ] {
                scalar(&self.slug, field, f64::from(value))?;
            }
            nonnegative(
                &self.slug,
                "capabilities.overclock.speed_multiplier",
                f64::from(overclock.speed_multiplier),
            )?;
            nonnegative(
                &self.slug,
                "capabilities.overclock.hp_cost",
                f64::from(overclock.hp_cost),
            )?;
            positive_rate(
                &self.slug,
                "capabilities.overclock.attack_rate_multiplier",
                SimScalar::from_f32_lossy(overclock.attack_rate_multiplier),
            )?;
        }
        Ok(())
    }

    /// Checks the attributes ([`unit_attributes`]) and that the shape is not a building's: the
    /// structure conversion alone builds that shape, so with [`structure_attributes`] an
    /// archetype has `Structure` exactly when it has a building shape (plan
    /// `2026-11-23-structure-attributes` D-3).
    fn validate_attributes(&self) -> SimResult<()> {
        unit_attributes(&self.slug, self.attributes.bits())?;
        if matches!(self.shape, ShapeKind::BuildingDome { .. }) {
            return Err(invalid(
                &self.slug,
                "shape",
                "only a structure row has a building shape",
            ));
        }
        Ok(())
    }

    /// A barrier absorbs a positive amount, stays raised at least one tick, and cannot be
    /// raised again while it is still up.
    fn validate_barrier(&self) -> SimResult<()> {
        let Some(barrier) = &self.capabilities.barrier else {
            return Ok(());
        };
        positive(
            &self.slug,
            "capabilities.barrier.absorb_limit",
            barrier.absorb_limit,
        )?;
        if barrier.duration_ticks == 0 {
            return Err(invalid(
                &self.slug,
                "capabilities.barrier.duration_ticks",
                "must be positive",
            ));
        }
        if barrier.cooldown_ticks < barrier.duration_ticks {
            return Err(invalid(
                &self.slug,
                "capabilities.barrier.cooldown_ticks",
                "must be at least duration_ticks",
            ));
        }
        Ok(())
    }

    /// A harvester's acquire radius is finite and nonnegative, and its acquired kinds name no
    /// kind twice; an empty list is a worker that never looks for another node (plan
    /// `2026-11-23-harvest-occupancy` D-4).
    fn validate_harvester(&self) -> SimResult<()> {
        let Some(harvester) = &self.capabilities.harvester else {
            return Ok(());
        };
        nonnegative(
            &self.slug,
            "capabilities.harvester.acquire_radius",
            f64::from(harvester.acquire_radius),
        )?;
        for (index, kind) in harvester.acquires.iter().enumerate() {
            if harvester.acquires[..index].contains(kind) {
                return Err(invalid(
                    &self.slug,
                    "capabilities.harvester.acquires",
                    "must not name a resource kind twice",
                ));
            }
        }
        Ok(())
    }

    /// An attack dash speeds its unit up, lasts at least a tick, and reaches some distance;
    /// its minimum gap may be 0 (every target beyond contact).
    fn validate_attack_dash(&self) -> SimResult<()> {
        let Some(dash) = &self.capabilities.attack_dash else {
            return Ok(());
        };
        positive(
            &self.slug,
            "capabilities.attack_dash.speed_multiplier",
            dash.speed_multiplier,
        )?;
        positive(
            &self.slug,
            "capabilities.attack_dash.max_distance",
            dash.max_distance,
        )?;
        nonnegative(
            &self.slug,
            "capabilities.attack_dash.min_gap",
            f64::from(dash.min_gap),
        )?;
        if dash.duration_ticks == 0 {
            return Err(invalid(
                &self.slug,
                "capabilities.attack_dash.duration_ticks",
                "must be positive",
            ));
        }
        Ok(())
    }

    /// Checks an authored terrain radius (`StarCraft` II `InnerRadius`, plan
    /// `2026-11-18-inner-radius` D-2): finite and strictly positive after Q32.32 conversion,
    /// strictly below the collision radius (the game uses `min(InnerRadius, Radius)`, so an equal
    /// or larger value has no effect and is omitted instead), and on a ground mover only (terrain
    /// does not touch an air body). Runs after `collision_radius` is checked positive.
    fn validate_terrain_radius(&self) -> SimResult<()> {
        let Some(terrain_radius) = self.terrain_radius else {
            return Ok(());
        };
        positive(&self.slug, "terrain_radius", terrain_radius)?;
        if SimScalar::from_f32_lossy(terrain_radius)
            >= SimScalar::from_f32_lossy(self.collision_radius)
        {
            return Err(invalid(
                &self.slug,
                "terrain_radius",
                "must be smaller than collision_radius; omit it when equal",
            ));
        }
        if self.mover_type == MoverType::Air {
            return Err(invalid(
                &self.slug,
                "terrain_radius",
                "terrain does not touch air bodies; omit it on an air unit",
            ));
        }
        Ok(())
    }

    /// Checks an authored look radius: finite, and above the collision radius, since it exists only
    /// to make a body visible that is too small at its own size. Runs after `collision_radius` is
    /// checked positive.
    fn validate_look_radius(&self) -> SimResult<()> {
        let Some(look_radius) = self.look_radius else {
            return Ok(());
        };
        positive(&self.slug, "look_radius", look_radius)?;
        if look_radius <= self.collision_radius {
            return Err(invalid(
                &self.slug,
                "look_radius",
                "must be larger than collision_radius; omit it when equal",
            ));
        }
        Ok(())
    }

    /// Checks the hull rate, the stationary hull rate when authored, and `turn_before_move`
    /// against both. Runs after `max_speed` is checked nonnegative.
    fn validate_hull_turning(&self) -> SimResult<()> {
        let hull_rate = self.turn_rate_deg_per_tick;
        rate_per_tick(&self.slug, "turn_rate_deg_per_tick", hull_rate)?;
        let stationary_rate = self.stationary_turn_rate_deg_per_tick.unwrap_or(hull_rate);
        if self.stationary_turn_rate_deg_per_tick.is_some() {
            rate_per_tick(
                &self.slug,
                "stationary_turn_rate_deg_per_tick",
                stationary_rate,
            )?;
        }
        turn_before_move(
            &self.slug,
            self.turn_before_move,
            self.max_speed,
            hull_rate,
            stationary_rate,
        )?;
        Ok(())
    }

    /// Checks each authored weapon slot, then the primary weapon.
    fn validate_weapons(&self) -> SimResult<()> {
        for (name, weapon) in [
            ("weapon", &self.weapon),
            ("ground_weapon", &self.ground_weapon),
            ("air_weapon", &self.air_weapon),
        ] {
            if let Some(weapon) = weapon {
                weapon.validate(&self.slug, name)?;
            }
        }
        self.validate_primary_weapon()
    }

    /// Checks that a named primary weapon is a distinct slot beside another armed one: `Ground`
    /// and `Air` need both a ground weapon (`ground_weapon` or `weapon`) and an `air_weapon`.
    fn validate_primary_weapon(&self) -> SimResult<()> {
        let has_ground = self.ground_weapon.is_some() || self.weapon.is_some();
        let has_air = self.air_weapon.is_some();
        match self.primary_weapon {
            PrimaryWeapon::Either => Ok(()),
            PrimaryWeapon::Ground | PrimaryWeapon::Air if has_ground && has_air => Ok(()),
            PrimaryWeapon::Ground | PrimaryWeapon::Air => Err(invalid(
                &self.slug,
                "primary_weapon",
                "a primary weapon slot needs both a ground and an air weapon; use Either",
            )),
        }
    }

    /// Checks the life and shield regeneration delays against the authored rate and shields.
    /// Runs after the nonnegative checks, so a negative rate is reported under its own field.
    fn validate_regeneration_delays(&self) -> SimResult<()> {
        hp_regen_delay(
            &self.slug,
            self.hp_regen_per_tick > 0.0,
            self.hp_regen_delay_ticks,
        )?;
        shield_regen_delay(
            &self.slug,
            self.max_shields > 0.0,
            self.shield_regen_delay_ticks,
        )
    }

    pub(super) fn validate(&self) -> SimResult<()> {
        validate_slug(&self.slug)?;
        self.validate_attributes()?;
        for (field, value) in [
            ("max_hp", self.max_hp),
            ("max_shields", self.max_shields),
            ("max_energy", self.max_energy),
            ("start_energy", self.start_energy),
            ("life_armor", self.life_armor),
            ("shield_armor", self.shield_armor),
            ("hp_regen_per_tick", self.hp_regen_per_tick),
            ("shield_regen_per_tick", self.shield_regen_per_tick),
            ("energy_regen_per_tick", self.energy_regen_per_tick),
            ("max_speed", self.max_speed),
            ("acceleration", self.acceleration),
            ("deceleration", self.deceleration),
            ("collision_radius", self.collision_radius),
            ("separation_radius", self.separation_radius),
            ("sight_radius", self.sight_radius),
            ("scan_range", self.scan_range),
        ] {
            scalar(&self.slug, field, f64::from(value))?;
        }
        for (field, value) in [
            ("max_hp", self.max_hp),
            ("collision_radius", self.collision_radius),
        ] {
            positive(&self.slug, field, value)?;
        }
        for (field, value) in [
            ("max_shields", self.max_shields),
            ("max_energy", self.max_energy),
            ("start_energy", self.start_energy),
            ("hp_regen_per_tick", self.hp_regen_per_tick),
            ("shield_regen_per_tick", self.shield_regen_per_tick),
            ("energy_regen_per_tick", self.energy_regen_per_tick),
            ("max_speed", self.max_speed),
            ("acceleration", self.acceleration),
            ("deceleration", self.deceleration),
            ("separation_radius", self.separation_radius),
            ("scan_range", self.scan_range),
        ] {
            nonnegative(&self.slug, field, f64::from(value))?;
        }
        sight(&self.slug, "sight_radius", f64::from(self.sight_radius))?;
        detection(&self.slug, self.detection_radius.map(f64::from))?;
        start_energy(
            &self.slug,
            f64::from(self.start_energy),
            f64::from(self.max_energy),
        )?;
        energy_regen(
            &self.slug,
            f64::from(self.max_energy),
            f64::from(self.energy_regen_per_tick),
        )?;
        if self.cargo_size > MAX_CARGO_SIZE {
            return Err(invalid(
                &self.slug,
                "cargo_size",
                "must be at most MAX_CARGO_SIZE (8, the largest 5.0.14 CargoSize)",
            ));
        }
        self.validate_terrain_radius()?;
        self.validate_look_radius()?;
        if let Some(lateral) = self.lateral_acceleration {
            positive(&self.slug, "lateral_acceleration", lateral)?;
        }
        self.validate_hull_turning()?;
        self.validate_regeneration_delays()?;
        self.validate_weapons()?;
        self.validate_barrier()?;
        self.validate_harvester()?;
        self.validate_attack_dash()?;
        self.validate_overclock()?;
        self.validate_hangar()?;
        self.validate_strike_magazine()?;
        if let Some(spawn) = &self.capabilities.death_spawn {
            spawn.validate(&self.slug)?;
        }
        if self.creep_speed_multiplier < SimScalar::ONE {
            return Err(invalid(
                &self.slug,
                "creep_speed_multiplier",
                "must be at least 1",
            ));
        }
        ability_rates(&self.slug, "abilities", &self.abilities)?;
        ability_rates(
            &self.slug,
            "capabilities.abilities",
            &self.capabilities.abilities,
        )?;
        for mode in self.modes.iter().chain(&self.capabilities.modes) {
            mode.validate(&self.slug)?;
        }
        self.validate_stance_orders()?;
        self.validate_permanent_cloak()?;
        self.validate_mode_abilities()
    }

    /// A permanently cloaked archetype authors no cloaked mode (plan
    /// `2026-12-09-permanent-cloak-and-thor-modes` D-1): it would be a switch that does nothing,
    /// or one that uncloaks a unit 5.0.14's `Cloaked` unit flag never uncloaks. (The ability
    /// variant that once toggled a cloak is gone, plan `2026-12-13-sc2-ability-mode-and-slop-gaps`
    /// D-1.)
    fn validate_permanent_cloak(&self) -> SimResult<()> {
        if !self.permanently_cloaked {
            return Ok(());
        }
        if let Some(mode) = self
            .modes
            .iter()
            .chain(&self.capabilities.modes)
            .find(|mode| mode.is_cloaked)
        {
            return Err(CatalogError::PermanentCloakWithCloakedMode {
                definition: self.slug.clone(),
                mode: mode.mode_name.clone(),
            }
            .into());
        }
        Ok(())
    }

    /// Every authored stance with Scan Move has Hold Position: both are commands of `StarCraft`
    /// II's `move` ability (`core` AbilData:555-557), so no unit type has one without the other
    /// (plan `2026-11-24-attack-orders` D-1). Checks the authored default stance and every mode.
    fn validate_stance_orders(&self) -> SimResult<()> {
        let modes = self.modes.iter().chain(&self.capabilities.modes);
        let stances = self
            .default_stance_orders
            .map(|orders| (None, orders))
            .into_iter()
            .chain(modes.map(|mode| (Some(mode.mode_name.as_str()), mode.orders)));
        for (mode, orders) in stances {
            if orders.attack == AttackCommand::ScanMove && !orders.hold_position {
                return Err(CatalogError::ScanMoveWithoutHoldPosition {
                    definition: self.slug.clone(),
                    stance: mode.map_or_else(
                        || "default_stance_orders".to_owned(),
                        |name| format!("modes.{name}.orders"),
                    ),
                }
                .into());
            }
        }
        Ok(())
    }

    /// A mode toggle switches one of the archetype's own modes and names the command that
    /// leaves it; no other ability names one (plan `2026-11-09-client-mode-commands` D-2).
    ///
    /// The client builds its command card from these abilities, so a toggle it could not
    /// label or switch would be a button that does nothing. Each ability list is checked
    /// against the modes the archetype will hold: `capabilities.modes` when authored,
    /// otherwise `modes`, as `UnitArchetypeDef::capabilities` resolves them.
    fn validate_mode_abilities(&self) -> SimResult<()> {
        let modes = if self.capabilities.modes.is_empty() {
            &self.modes
        } else {
            &self.capabilities.modes
        };
        for (prefix, abilities) in [
            ("abilities", &self.abilities),
            ("capabilities.abilities", &self.capabilities.abilities),
        ] {
            for (index, ability) in abilities.iter().enumerate() {
                mode_ability(&self.slug, &format!("{prefix}[{index}]"), ability, modes)?;
            }
        }
        super::modes::validate_mode_zones(
            &self.slug,
            modes,
            &[
                ("abilities", &self.abilities),
                ("capabilities.abilities", &self.capabilities.abilities),
            ],
        )?;
        // A unit's mode changes no footprint (plan `2026-12-15-swarm-playable` D-8).
        super::modes::validate_mode_footprints(&self.slug, false, modes, &self.abilities)?;
        super::modes::validate_mode_locomotion(
            &self.slug,
            (self.mover_type, self.collision_radius),
            modes,
        )
    }
}

/// Checks the mode-toggle rule of [`UnitArchetypeDef::validate_mode_abilities`] for one ability
/// at `field` of `definition`, whose archetype holds `modes`, its usage ([`ability_usage`]) and
/// its cast-stopping flags ([`cast_stopping_flags`]).
fn mode_ability(
    definition: &str,
    field: &str,
    ability: &AbilitySpec,
    modes: &[UnitModeSpecDef],
) -> SimResult<()> {
    ability_usage(definition, field, ability, modes)?;
    cast_stopping_flags(definition, field, ability)?;
    cast_holds(definition, field, ability)?;
    facing_arc(definition, field, ability, modes)?;
    if !matches!(ability.target_kind, AbilityTargetKind::ToggleMode) {
        return if ability.leave_name.is_some() {
            Err(invalid(
                definition,
                &format!("{field}.leave_name"),
                "only a ToggleMode ability names a leave command",
            ))
        } else {
            Ok(())
        };
    }
    let AbilityEffectSpec::SwitchMode { mode_name } = &ability.effect else {
        return Err(invalid(
            definition,
            &format!("{field}.effect"),
            "a ToggleMode ability must have a SwitchMode effect",
        ));
    };
    if !modes.iter().any(|mode| mode.mode_name == *mode_name) {
        return Err(invalid(
            definition,
            &format!("{field}.effect.mode_name"),
            "must name a mode of the same archetype",
        ));
    }
    if ability.usage.automatic {
        // Entered once by the unit itself and never left: no command leaves it.
        return if ability.leave_name.is_some() {
            Err(invalid(
                definition,
                &format!("{field}.leave_name"),
                "an automatic mode switch is never left, so it names no leave command",
            ))
        } else {
            Ok(())
        };
    }
    if ability
        .leave_name
        .as_deref()
        .is_none_or(|name| name.trim().is_empty())
    {
        return Err(invalid(
            definition,
            &format!("{field}.leave_name"),
            "a ToggleMode ability must name its leave command",
        ));
    }
    Ok(())
}

/// Checks every transient ability of the resolved `archetype` (plan
/// `2026-11-05-sc2-deviation-fixes` Amendment 31, D-31-2): a transient ability is a `ToggleMode`
/// switch, and its mode keeps the default stance, so a switch that leaves the unit's orders,
/// velocity and target as they were cannot leave it in a stance that refuses them. The mode
/// replaces no weapon, does not anchor, root, burrow or re-class the body, changes no mover,
/// takes no channel in either direction, and accepts exactly the default stance's orders.
///
/// # Errors
/// [`SimCoreError::CatalogInvalidValue`] naming the ability's `transient` field for a transient
/// ability that is not a mode toggle, or the mode's first field that changes the stance.
pub(super) fn transient_abilities(archetype: &super::UnitArchetype) -> SimResult<()> {
    let slug = &archetype.slug;
    for (index, ability) in archetype.abilities.iter().enumerate() {
        if !ability.transient {
            continue;
        }
        let AbilityEffectSpec::SwitchMode { mode_name } = &ability.effect else {
            return Err(invalid(
                slug,
                &format!("abilities[{index}].transient"),
                "only a ToggleMode ability is transient",
            ));
        };
        if !matches!(ability.target_kind, AbilityTargetKind::ToggleMode) {
            return Err(invalid(
                slug,
                &format!("abilities[{index}].transient"),
                "only a ToggleMode ability is transient",
            ));
        }
        let Some(mode) = archetype.get_mode(mode_name) else {
            // `mode_ability` refuses a toggle of a mode the archetype lacks.
            continue;
        };
        let changes = [
            (
                "ground_weapon_override",
                mode.ground_weapon_override.is_some(),
            ),
            ("air_weapon_override", mode.air_weapon_override.is_some()),
            ("is_immobile", mode.is_immobile),
            ("unpushable", mode.unpushable),
            ("burrowed", mode.burrowed),
            ("collision_class", mode.collision_class.is_some()),
            ("locomotion", mode.locomotion.is_some()),
            ("landing", mode.landing.is_some()),
            ("scan_range_override", mode.scan_range_override.is_some()),
            (
                "sight_radius_override",
                mode.sight_radius_override.is_some(),
            ),
            (
                "detection_radius_override",
                mode.detection_radius_override.is_some(),
            ),
            ("hp_regen_per_tick", mode.hp_regen_per_tick.is_some()),
            (
                "abilities",
                mode.abilities != sim_types::StanceAbilities::All,
            ),
            ("cast_ticks", mode.cast_ticks > 0),
            ("leave_cast_ticks", mode.leave_cast_ticks > 0),
            (
                "cast_random_delay_max_ticks",
                mode.cast_random_delay_max_ticks > SimScalar::ZERO,
            ),
            (
                "leave_random_delay_max_ticks",
                mode.leave_random_delay_max_ticks > SimScalar::ZERO,
            ),
            ("orders", mode.orders != archetype.stance_orders(None)),
        ];
        if let Some((field, _)) = changes.into_iter().find(|&(_, changes)| changes) {
            return Err(invalid(
                slug,
                &format!("modes.{mode_name}.{field}"),
                "the mode of a transient ability keeps the default stance",
            ));
        }
    }
    Ok(())
}

/// Refuses a cast-stopping flag (`stops_without_deceleration`, `casts_while_moving`; plan
/// `2026-12-07-ability-no-deceleration` D-1) on an ability at `field` of `definition` that is not
/// a targeted cast ([`AbilityEffectSpec::is_targeted_cast`]): only a targeted cast approaches its
/// target, so on any other ability the flag would claim an effect it does not have.
fn cast_stopping_flags(definition: &str, field: &str, ability: &AbilitySpec) -> SimResult<()> {
    if ability.is_targeted_cast() {
        return Ok(());
    }
    let flags = [
        (
            "stops_without_deceleration",
            ability.stops_without_deceleration,
        ),
        ("casts_while_moving", ability.casts_while_moving),
    ];
    match flags.into_iter().find(|&(_, set)| set) {
        Some((name, _)) => Err(invalid(
            definition,
            &format!("{field}.{name}"),
            "only a targeted cast approaches its target",
        )),
        None => Ok(()),
    }
}

/// Checks a cast's prep and finish hold (plan `2026-12-15-hellbat-archon-battlecruiser` D-7, D-8)
/// of an ability at `field` of `definition`: a prep (`prep_ticks`) or a finish hold
/// (`finish_ticks`) is authored only on a targeted effect cast (an effect tree aimed at a point
/// or a unit), and never with a spell channel, which holds the caster its own way; a range slop
/// is at least 0 and authored only with a prep; `uninterruptible` only with a prep or a finish
/// hold, the phases it protects.
fn cast_holds(definition: &str, field: &str, ability: &AbilitySpec) -> SimResult<()> {
    let refuse = |name: &str, reason: &'static str| {
        Err(invalid(definition, &format!("{field}.{name}"), reason))
    };
    let effect_cast =
        ability.is_targeted_cast() && matches!(ability.effect, AbilityEffectSpec::Effect(_));
    for (name, ticks) in [
        ("prep_ticks", ability.prep_ticks),
        ("finish_ticks", ability.finish_ticks),
    ] {
        if ticks > 0 && (!effect_cast || ability.channel.is_some()) {
            return refuse(
                name,
                "only a targeted effect cast without a spell channel holds a prep or a finish",
            );
        }
    }
    if ability.range_slop < SimScalar::ZERO {
        return refuse("range_slop", "must be at least 0");
    }
    if ability.range_slop > SimScalar::ZERO && ability.prep_ticks == 0 {
        return refuse("range_slop", "only a prep reads a cast's range slop");
    }
    if ability.uninterruptible && ability.prep_ticks == 0 && ability.finish_ticks == 0 {
        return refuse(
            "uninterruptible",
            "only a prep or a finish hold can be uninterrupted",
        );
    }
    Ok(())
}

/// Checks the cast facing arc (`facing_arc_deg`; plan `2026-12-14-cast-facing` D-1) of an
/// ability at `field` of `definition`, whose archetype holds `modes`: the width lies in
/// `0..=360` degrees, and a non-zero width is authored only where the gate reads it, on a
/// targeted effect cast (an effect tree aimed at a point or a unit, or a healer; plan
/// `2026-12-16-heal-and-repair` D-5), on a teleport aimed at a
/// point (Amendment 1) or on a switch into a zoned mode. The default `0` is accepted
/// everywhere, because nothing else reads it.
fn facing_arc(
    definition: &str,
    field: &str,
    ability: &AbilitySpec,
    modes: &[UnitModeSpecDef],
) -> SimResult<()> {
    let arc = ability.facing_arc_deg;
    let refuse = |reason: &'static str| {
        Err(invalid(
            definition,
            &format!("{field}.facing_arc_deg"),
            reason,
        ))
    };
    if arc < SimScalar::ZERO || arc > SimScalar::from_i32(360) {
        return refuse("an arc is between 0 and 360 degrees wide");
    }
    if arc == SimScalar::ZERO {
        return Ok(());
    }
    let gated = match &ability.effect {
        AbilityEffectSpec::Effect(_) | AbilityEffectSpec::Healer(_) => ability.is_targeted_cast(),
        AbilityEffectSpec::BlinkTeleport { .. } => ability.is_point_teleport(),
        AbilityEffectSpec::SwitchMode { mode_name } => modes
            .iter()
            .any(|mode| mode.mode_name == *mode_name && mode.zone.is_some()),
        _ => false,
    };
    if gated {
        Ok(())
    } else {
        refuse(
            "only a targeted effect cast, a teleport aimed at a point or a switch into a zoned \
             mode faces its target",
        )
    }
}

/// Checks the usage of one ability at `field` of `definition`, whose archetype holds `modes`
/// (plan `2026-12-02-creep` D-10): an automatic ability is a `ToggleMode` switch with no charge
/// limit and no mode of its own (it is cast from the default stance); a charge limit is at
/// least one use; `in_mode` names one of the archetype's modes; and a `PlaceStructure` effect
/// aims at a point and names a structure (whether the slug names a structure row placed by an
/// ability is checked against the complete catalog, `UnitCatalog::validate_production_references`).
fn ability_usage(
    definition: &str,
    field: &str,
    ability: &AbilitySpec,
    modes: &[UnitModeSpecDef],
) -> SimResult<()> {
    let usage = &ability.usage;
    if usage.automatic
        && (!matches!(ability.target_kind, AbilityTargetKind::ToggleMode)
            || usage.charges.is_some()
            || usage.in_mode.is_some())
    {
        return Err(invalid(
            definition,
            &format!("{field}.usage.automatic"),
            "only a ToggleMode ability without charges or a mode of its own is automatic",
        ));
    }
    if usage.charges == Some(0) {
        return Err(invalid(
            definition,
            &format!("{field}.usage.charges"),
            "a charge limit allows at least one use",
        ));
    }
    if let Some(mode) = &usage.in_mode {
        if !modes.iter().any(|held| held.mode_name == *mode) {
            return Err(invalid(
                definition,
                &format!("{field}.usage.in_mode"),
                "must name a mode of the same archetype",
            ));
        }
    }
    if let AbilityEffectSpec::PlaceStructure(spec) = &ability.effect {
        if !matches!(ability.target_kind, AbilityTargetKind::TargetPosition) {
            return Err(invalid(
                definition,
                &format!("{field}.target_kind"),
                "a PlaceStructure ability aims at a point",
            ));
        }
        if spec.structure.trim().is_empty() {
            return Err(invalid(
                definition,
                &format!("{field}.effect.structure"),
                "must name a structure",
            ));
        }
        distinct_flags(
            definition,
            &format!("{field}.effect.site_excludes"),
            &spec.site_excludes,
        )?;
    }
    Ok(())
}

impl WeaponSpecDef {
    /// Checks the attack cycle: at least one strike, at least one tick, and a period longer
    /// than the damage point.
    fn validate_cadence(&self, definition: &str, prefix: &str) -> SimResult<()> {
        if self.attacks_count == 0 {
            return Err(invalid(
                definition,
                &format!("{prefix}.attacks_count"),
                "a weapon must strike at least once per attack cycle",
            ));
        }
        if self.period_ticks == 0 {
            return Err(invalid(
                definition,
                &format!("{prefix}.period_ticks"),
                "an attack cycle must last at least one tick",
            ));
        }
        // The cooldown a release charges is `period - damage point`. Without at least one tick
        // of it the weapon would have no cooldown to speak of, and a release could not be told
        // from the weapon's state (the cooldown rises only at a release).
        if self.period_ticks <= self.damage_point_ticks {
            return Err(invalid(
                definition,
                &format!("{prefix}.period_ticks"),
                "must be longer than damage_point_ticks",
            ));
        }
        Ok(())
    }

    /// Checks the random delay `(min, max)` in ticks: both finite fixed-point values, `min <=
    /// max`, and `min` greater than minus the cooldown a release charges (`period − damage
    /// point`), so no draw can take the whole cooldown away (B-3).
    fn validate_random_delay(&self, definition: &str, prefix: &str) -> SimResult<()> {
        let field = &format!("{prefix}.random_delay_ticks");
        let (min, max) = self.random_delay_ticks;
        scalar(definition, field, f64::from(min))?;
        scalar(definition, field, f64::from(max))?;
        if min > max {
            return Err(invalid(definition, field, "min must not exceed max"));
        }
        let cooldown = f64::from(self.period_ticks) - f64::from(self.damage_point_ticks);
        if f64::from(min) <= -cooldown {
            return Err(invalid(
                definition,
                field,
                "min must leave part of the period − damage point cooldown",
            ));
        }
        Ok(())
    }

    /// Checks the timing of the strikes of one attack: an interval needs a second strike, the
    /// whole burst (its first strike's delay included) ends before the next attack can start, a
    /// follow-up distance belongs to strikes that land after the release tick and is positive,
    /// and a weapon that removes its attacker when it fires delays no strike (plan
    /// `2026-11-23-strike-delays` D-3) and fires only in an attack order (plan
    /// `2026-11-23-turret-wind-up` D-8).
    fn validate_strikes(&self, definition: &str, prefix: &str) -> SimResult<()> {
        let interval = &format!("{prefix}.strike_interval_ticks");
        let delay = &format!("{prefix}.first_strike_delay_ticks");
        let gaps = &format!("{prefix}.uneven_strike_intervals_ticks");
        if self.strike_interval_ticks > 0 && self.attacks_count < 2 {
            return Err(invalid(
                definition,
                interval,
                "a single-strike weapon has no interval between strikes; author 0",
            ));
        }
        self.validate_uneven_gaps(definition, prefix)?;
        // The last strike lands `delay + (attacks_count - 1) × interval` (or the uneven gaps'
        // sum) ticks after the release; the next release comes a whole period later at the
        // earliest, so a burst never overlaps the next one.
        let span = if self.uneven_strike_intervals_ticks.is_empty() {
            u32::from(self.attacks_count.saturating_sub(1)) * u32::from(self.strike_interval_ticks)
        } else {
            self.uneven_strike_intervals_ticks
                .iter()
                .map(|&gap| u32::from(gap))
                .sum()
        };
        let burst = u32::from(self.first_strike_delay_ticks) + span;
        if burst >= u32::from(self.period_ticks) {
            return Err(invalid(
                definition,
                if self.first_strike_delay_ticks > 0 {
                    delay
                } else if self.uneven_strike_intervals_ticks.is_empty() {
                    interval
                } else {
                    gaps
                },
                "the last strike must land before the attack period ends",
            ));
        }
        if self.first_strike_delay_ticks > 0 && self.suicide_on_attack {
            return Err(invalid(
                definition,
                delay,
                "a weapon that removes its attacker when it fires has no attacker to strike from later",
            ));
        }
        // Plan `2026-11-23-turret-wind-up` D-8: such a unit would detonate at a target it never
        // chose; no 5.0.14 weapon combines the two (the Baneling's keeps the option).
        if self.fires_outside_attack_order && self.suicide_on_attack {
            return Err(invalid(
                definition,
                &format!("{prefix}.fires_outside_attack_order"),
                "a weapon that removes its attacker when it fires fires only in an attack order",
            ));
        }
        if let Some(distance) = self.followup_max_distance {
            let field = &format!("{prefix}.followup_max_distance");
            if self.strike_interval_ticks == 0
                && self.uneven_strike_intervals_ticks.is_empty()
                && self.first_strike_delay_ticks == 0
            {
                return Err(invalid(
                    definition,
                    field,
                    "only a strike that lands after the release tick has a distance condition",
                ));
            }
            positive(definition, field, distance)?;
        }
        Ok(())
    }

    /// Checks the uneven gaps between strikes, when any are authored (plan
    /// `2026-12-09-permanent-cloak-and-thor-modes` D-3, P-9): at least two strikes, exactly
    /// `attacks_count − 1` gaps and at most [`MAX_UNEVEN_STRIKE_GAPS`], each at least one tick,
    /// and no even `strike_interval_ticks` beside them (one way to say it).
    fn validate_uneven_gaps(&self, definition: &str, prefix: &str) -> SimResult<()> {
        let gaps = &self.uneven_strike_intervals_ticks;
        if gaps.is_empty() {
            return Ok(());
        }
        let field = &format!("{prefix}.uneven_strike_intervals_ticks");
        let rules: [(bool, &'static str); 5] = [
            (
                self.attacks_count >= 2,
                "a single-strike weapon has no gaps between strikes",
            ),
            (
                gaps.len() <= MAX_UNEVEN_STRIKE_GAPS,
                "at most MAX_UNEVEN_STRIKE_GAPS (7) gaps",
            ),
            (
                gaps.len() == usize::from(self.attacks_count.saturating_sub(1)),
                "exactly one gap fewer than attacks_count",
            ),
            (
                gaps.iter().all(|&gap| gap >= 1),
                "every gap is at least one tick",
            ),
            (
                self.strike_interval_ticks == 0,
                "uneven gaps replace strike_interval_ticks, which must be 0 beside them",
            ),
        ];
        match rules.into_iter().find(|(holds, _)| !holds) {
            Some((_, reason)) => Err(invalid(definition, field, reason)),
            None => Ok(()),
        }
    }

    /// Checks the attribute bonuses: each finite and nonnegative, at most one per attribute.
    fn validate_attribute_bonuses(&self, definition: &str, prefix: &str) -> SimResult<()> {
        let field = &format!("{prefix}.attribute_bonuses");
        for (index, &(attribute, bonus)) in self.attribute_bonuses.iter().enumerate() {
            nonnegative(definition, field, f64::from(bonus))?;
            if self.attribute_bonuses[..index]
                .iter()
                .any(|&(earlier, _)| earlier == attribute)
            {
                return Err(invalid(
                    definition,
                    &format!("{field}.{attribute:?}"),
                    "listed twice; a weapon has one bonus per attribute",
                ));
            }
        }
        Ok(())
    }

    /// Checks the two firing arcs, half angles in degrees: the engaged arc lies in `0..=360`, and
    /// the acquisition arc (`Arc` ÷ 2) in `0..=firing_arc_deg`, because `ArcSlop` only widens it.
    fn validate_arcs(&self, definition: &str, prefix: &str) -> SimResult<()> {
        let engaged = format!("{prefix}.firing_arc_deg");
        angle(definition, &engaged, self.firing_arc_deg)?;
        if !(0.0..=360.0).contains(&self.firing_arc_deg) {
            return Err(invalid(definition, &engaged, "must lie in 0..=360 degrees"));
        }
        let acquisition = format!("{prefix}.acquire_arc_deg");
        angle(definition, &acquisition, self.acquire_arc_deg)?;
        if !(0.0..=self.firing_arc_deg).contains(&self.acquire_arc_deg) {
            return Err(invalid(
                definition,
                &acquisition,
                "must lie in 0..=firing_arc_deg degrees: the engaged arc only widens it",
            ));
        }
        Ok(())
    }

    /// Checks the turret's idle behaviour: a hull weapon has no turret to move and authors
    /// `Hold`; a turret's idle rate lies in `0 < |rate| <= 180` degrees per tick, and only `Spin`
    /// may turn clockwise (a negative rate).
    fn validate_turret_idle(&self, definition: &str, prefix: &str) -> SimResult<()> {
        let field = format!("{prefix}.turret_idle");
        if !self.has_turret && self.turret_idle != TurretIdleDef::Hold {
            return Err(invalid(
                definition,
                &field,
                "must be Hold on a weapon without a turret",
            ));
        }
        match self.turret_idle {
            TurretIdleDef::Spin(rate) => rate_per_tick(definition, &field, rate.abs()),
            idle => idle
                .rate()
                .map_or(Ok(()), |rate| rate_per_tick(definition, &field, rate)),
        }
    }

    /// Checks the fire rules of plan `2026-11-24-fire-rules` (D-7): a lock needs a turret to lock
    /// (5.0.14's only `LockTurretWhileFiring` weapon is turreted), and a weapon that removes its
    /// attacker when it fires may not fire at a target its attack order did not name (its unit
    /// would detonate on a target it never chose; no 5.0.14 weapon combines the two). A turret
    /// that tracks any enemy needs a turret too (plan `2026-11-26-turret-tracking-weapon` D-7).
    fn validate_fire_rules(&self, definition: &str, prefix: &str) -> SimResult<()> {
        if self.locks_turret_while_firing && !self.has_turret {
            return Err(invalid(
                definition,
                &format!("{prefix}.locks_turret_while_firing"),
                "a weapon without a turret has no turret to lock",
            ));
        }
        if self.turret_tracks_any_enemy && !self.has_turret {
            return Err(invalid(
                definition,
                &format!("{prefix}.turret_tracks_any_enemy"),
                "a weapon without a turret has no turret to track with; a tracking hull would \
                 turn the hull, which belongs to movement",
            ));
        }
        if self.fires_at_other_targets && self.suicide_on_attack {
            return Err(invalid(
                definition,
                &format!("{prefix}.fires_at_other_targets"),
                "a weapon that removes its attacker when it fires fires only at its order's target",
            ));
        }
        self.validate_acquire_excludes(definition, prefix)
    }

    /// Checks the acquisition exclusions (plan `2026-12-07-autocast-toggle` A1, D-A1): every
    /// authored bit is one `target_flags` also authors, since excluding from acquisition what
    /// the weapon cannot strike at all is meaningless (and an unknown bit is refused with it).
    fn validate_acquire_excludes(&self, definition: &str, prefix: &str) -> SimResult<()> {
        if self.acquire_excludes.bits() & !self.target_flags.bits() != 0 {
            return Err(invalid(
                definition,
                &format!("{prefix}.acquire_excludes"),
                "must be a subset of target_flags: a weapon never acquires what it cannot strike",
            ));
        }
        Ok(())
    }

    /// Checks the turret rate: a turreted weapon turns at a rate in `0 < rate <= 180` degrees
    /// per tick; a hull-mounted weapon turns with the hull and authors exactly 0.
    fn validate_turret(&self, definition: &str, prefix: &str) -> SimResult<()> {
        self.validate_turret_idle(definition, prefix)?;
        let field = format!("{prefix}.turret_turn_rate_deg_per_tick");
        if self.has_turret {
            return rate_per_tick(definition, &field, self.turret_turn_rate_deg_per_tick);
        }
        angle(definition, &field, self.turret_turn_rate_deg_per_tick)?;
        if self.turret_turn_rate_deg_per_tick != 0.0 {
            return Err(invalid(
                definition,
                &field,
                "must be 0 on a weapon without a turret, which turns with the hull",
            ));
        }
        Ok(())
    }

    /// The fields of a weapon's missile launch: an instant weapon launches no missile, so a
    /// missile validation (plan `2026-11-24-weapon-validation` D-1) or a launch visibility (plan
    /// `2026-11-27-launch-and-spell-visibility` D-1) it authors would be read by nothing; a
    /// visible launch reveals its attacker for at least one tick.
    fn validate_launch(&self, definition: &str, prefix: &str) -> SimResult<()> {
        if self.projectile_speed.is_none()
            && self.missile_validation != MissileValidation::default()
        {
            return Err(invalid(
                definition,
                &format!("{prefix}.missile_validation"),
                "an instant weapon launches no missile to validate",
            ));
        }
        if self.launch_visibility == (AttackVisibility::Visible { reveal_ticks: 0 }) {
            return Err(invalid(
                definition,
                &format!("{prefix}.launch_visibility"),
                "a visible launch reveals its attacker for at least one tick",
            ));
        }
        // A launch weapon (plan `2026-11-28-carrier-interceptors` D-4) is held to `Hidden` by
        // its own rule.
        if self.projectile_speed.is_none()
            && self.magazine_launch.is_none()
            && self.launch_visibility != AttackVisibility::default()
        {
            return Err(invalid(
                definition,
                &format!("{prefix}.launch_visibility"),
                "an instant weapon launches no missile to show",
            ));
        }
        self.validate_movers(definition, prefix)?;
        self.validate_magazine_launch(definition, prefix)?;
        self.validate_impact_spawn(definition, prefix)
    }

    /// The missile movers (plan `2026-11-27-weapon-delivery` D-4): only a missile weapon has
    /// them; at most [`MAX_MISSILE_MOVERS`], their range bounds ascending and not negative, every
    /// bound but the last's set and the last's open, so that every release finds a mover; each
    /// mover's phases well formed ([`validate_mover_phases`]); and the weapon's speed their top
    /// speed (D-5).
    fn validate_movers(&self, definition: &str, prefix: &str) -> SimResult<()> {
        if self.missile_movers.is_empty() {
            return Ok(());
        }
        let field = format!("{prefix}.missile_movers");
        let Some(speed) = self.projectile_speed else {
            return Err(invalid(
                definition,
                &field,
                "an instant weapon launches no missile to move",
            ));
        };
        if self.missile_movers.len() > MAX_MISSILE_MOVERS {
            return Err(invalid(definition, &field, "at most four movers"));
        }
        let last = self.missile_movers.len() - 1;
        let mut previous: Option<f32> = None;
        let mut top = SimScalar::ZERO;
        for (index, mover) in self.missile_movers.iter().enumerate() {
            let field = format!("{field}[{index}]");
            let bound = format!("{field}.up_to_range");
            match mover.up_to_range {
                None if index != last => {
                    return Err(invalid(
                        definition,
                        &bound,
                        "only the last mover admits any distance",
                    ));
                }
                Some(_) if index == last => {
                    return Err(invalid(
                        definition,
                        &bound,
                        "the last mover admits any distance, so every release finds one",
                    ));
                }
                Some(range) => {
                    nonnegative(definition, &bound, f64::from(range))?;
                    if previous.is_some_and(|previous| range <= previous) {
                        return Err(invalid(definition, &bound, "range bounds must ascend"));
                    }
                    previous = Some(range);
                }
                None => {}
            }
            top = top.max(validate_mover_phases(definition, &field, &mover.phases)?);
        }
        if SimScalar::from_f32_lossy(speed) != top {
            return Err(invalid(
                definition,
                &format!("{prefix}.projectile_speed"),
                "a weapon with movers flies at most its movers' top speed, which it must equal",
            ));
        }
        Ok(())
    }

    fn validate(&self, definition: &str, prefix: &str) -> SimResult<()> {
        for (field, value) in [
            ("min_range", self.min_range),
            ("max_range", self.max_range),
            ("range_slop", self.range_slop),
            ("base_damage", self.base_damage),
            ("upgrade_bonus_per_level", self.upgrade_bonus_per_level),
            ("bonus_upgrade_per_level", self.bonus_upgrade_per_level),
        ] {
            scalar(definition, &format!("{prefix}.{field}"), f64::from(value))?;
        }
        for (field, value) in [
            ("min_range", self.min_range),
            ("max_range", self.max_range),
            ("range_slop", self.range_slop),
            ("base_damage", self.base_damage),
        ] {
            nonnegative(definition, &format!("{prefix}.{field}"), f64::from(value))?;
        }
        if self.min_range > self.max_range {
            return Err(invalid(
                definition,
                &format!("{prefix}.min_range"),
                "must not exceed max_range",
            ));
        }
        self.validate_cadence(definition, prefix)?;
        if self.attack_visibility == (AttackVisibility::Visible { reveal_ticks: 0 }) {
            return Err(invalid(
                definition,
                &format!("{prefix}.attack_visibility"),
                "a visible attack reveals its attacker for at least one tick",
            ));
        }
        self.validate_random_delay(definition, prefix)?;
        self.validate_strikes(definition, prefix)?;
        self.validate_attribute_bonuses(definition, prefix)?;
        if let Some(strike) = &self.structure_strike {
            if strike.damage <= SimScalar::ZERO || strike.upgrade_per_level < SimScalar::ZERO {
                return Err(invalid(
                    definition,
                    &format!("{prefix}.structure_strike"),
                    "damage must be positive and upgrade_per_level not negative",
                ));
            }
        }
        self.validate_arcs(definition, prefix)?;
        self.validate_turret(definition, prefix)?;
        self.validate_fire_rules(definition, prefix)?;
        // B-123 (plan `2026-11-17-effect-snapshot-identity` D-7): the delivery path is chosen by
        // the speed, and an instant hit publishes its event by `visual_kind`, which has no event
        // for `Projectile`: such a weapon would fire with no look at all.
        if self.projectile_speed.is_none() && self.visual_kind == WeaponVisualKind::Projectile {
            return Err(invalid(
                definition,
                &format!("{prefix}.visual_kind"),
                "an instant weapon publishes no projectile",
            ));
        }
        self.validate_launch(definition, prefix)?;
        if let Some(speed) = self.projectile_speed {
            positive(definition, &format!("{prefix}.projectile_speed"), speed)?;
            if self.max_projectile_lifetime_ticks == 0 {
                return Err(invalid(
                    definition,
                    &format!("{prefix}.max_projectile_lifetime_ticks"),
                    "a projectile must live for at least one tick",
                ));
            }
        }
        if let ProjectileTargetLossBehavior::RetargetNearest { search_radius } =
            self.target_loss_behavior
        {
            if search_radius < SimScalar::ZERO {
                return Err(invalid(
                    definition,
                    &format!("{prefix}.target_loss_behavior.search_radius"),
                    "must be nonnegative",
                ));
            }
        }
        if let Some(splash) = &self.splash {
            let field = format!("{prefix}.splash");
            splash.validate(definition, &field)?;
            // Plan `2026-11-05-sc2-deviation-fixes` Amendment 30 D-30-3: a spaced line keeps one
            // pending line per attacker, so several strikes would replace each other's searches;
            // no 5.0.14 weapon this catalog models combines the two.
            if self.attacks_count >= 2
                && matches!(splash.shape, SplashShapeDef::Line { period_ticks, .. } if period_ticks > 0)
            {
                return Err(invalid(
                    definition,
                    &format!("{field}.shape.period_ticks"),
                    "a spaced line belongs to a single-strike weapon",
                ));
            }
            if splash.impact == SplashImpact::Attacker && self.projectile_speed.is_some() {
                return Err(invalid(
                    definition,
                    &format!("{field}.impact"),
                    "an area at the attacker needs an instant weapon",
                ));
            }
        }
        Ok(())
    }
}

impl SplashSpecDef {
    /// Checks the zones: at least one; each radius finite and nonnegative and larger than the
    /// one before; each fraction in `0 < fraction <= 1`, the share of a strike a zone can deal.
    /// A line needs at least one search point, each offset a finite fixed-point value. Then the
    /// centre, the condition and the cliff rule ([`Self::validate_centre`]).
    fn validate(&self, definition: &str, prefix: &str) -> SimResult<()> {
        self.validate_zones(definition, prefix)?;
        self.validate_centre(definition, prefix)
    }

    /// Checks where the area is centred and when it opens (plan `2026-11-23-splash-centres` D-1,
    /// D-3): an attacker-centred area is a circle or an arc facing along the attacker's heading
    /// (a line's searches are placed by its own origin; plan
    /// `2026-12-15-hellbat-archon-battlecruiser` V-1) and is not offset by a radius (the attacker is its own impact unit, so no edge
    /// faces anything); a target radius condition is positive and finite; then the cliff rule
    /// ([`Self::validate_cliff`]). The weapon checks that an attacker-centred area is on an
    /// instant weapon.
    fn validate_centre(&self, definition: &str, prefix: &str) -> SimResult<()> {
        if self.impact == SplashImpact::Attacker {
            // An arc at the attacker faces along the attacker's heading, its apex on the
            // attacker: 5.0.14's `CEffectEnumArea` at the source unit with an `Arc`, the
            // Hellbat's `HellionTankSearch` (`swarm` EffectData:2082–2115; plan
            // `2026-12-15-hellbat-archon-battlecruiser` D-1, V-1).
            if matches!(self.shape, SplashShapeDef::Line { .. }) {
                return Err(invalid(
                    definition,
                    &format!("{prefix}.impact"),
                    "a line's searches are placed by its origin; impact applies to a circle or \
                     an arc",
                ));
            }
            if self.offset_by_unit_radius {
                return Err(invalid(
                    definition,
                    &format!("{prefix}.offset_by_unit_radius"),
                    "an area centred on the attacker is not offset by a radius",
                ));
            }
        }
        if let Some(radius) = self.target_radius_below {
            positive(definition, &format!("{prefix}.target_radius_below"), radius)?;
        }
        self.validate_cliff(definition, prefix)
    }

    /// Checks the cliff rule (plan `2026-11-23-splash-cliff-levels` D-3): either level rule
    /// suits either shape, but the other-level target strike needs an area centred on the
    /// attacker (a target-centred area strikes its target directly already) that keeps to its
    /// level (an area reaching every level always reaches its target).
    fn validate_cliff(&self, definition: &str, prefix: &str) -> SimResult<()> {
        if !self.strike_target_on_other_level {
            return Ok(());
        }
        let field = format!("{prefix}.strike_target_on_other_level");
        if self.impact != SplashImpact::Attacker {
            return Err(invalid(
                definition,
                &field,
                "a target-centred area strikes its target directly already; needs impact Attacker",
            ));
        }
        if self.cliff != SplashCliff::Same {
            return Err(invalid(
                definition,
                &field,
                "an area reaching every level always reaches its target; needs cliff Same",
            ));
        }
        Ok(())
    }

    /// The zone and line checks of [`Self::validate`].
    fn validate_zones(&self, definition: &str, prefix: &str) -> SimResult<()> {
        if self.zones.is_empty() {
            return Err(invalid(
                definition,
                &format!("{prefix}.zones"),
                "a splash needs at least one zone",
            ));
        }
        for (index, zone) in self.zones.iter().enumerate() {
            let field = format!("{prefix}.zones[{index}]");
            nonnegative(
                definition,
                &format!("{field}.radius"),
                f64::from(zone.radius),
            )?;
            if index > 0 && zone.radius <= self.zones[index - 1].radius {
                return Err(invalid(
                    definition,
                    &format!("{field}.radius"),
                    "splash zone radii must increase from one zone to the next",
                ));
            }
            positive(definition, &format!("{field}.fraction"), zone.fraction)?;
            if zone.fraction > 1.0 {
                return Err(invalid(
                    definition,
                    &format!("{field}.fraction"),
                    "a splash zone deals at most the whole strike",
                ));
            }
        }
        if let SplashShapeDef::Line { offsets, count, .. } = &self.shape {
            if offsets.is_empty() {
                return Err(invalid(
                    definition,
                    &format!("{prefix}.shape.offsets"),
                    "a line splash needs at least one search point",
                ));
            }
            // Plan `2026-12-10-weapon-and-ability-range-upgrades` D-6: a line runs 1 to all of
            // its offsets.
            if count.is_some_and(|count| count == 0 || usize::from(count) > offsets.len()) {
                return Err(invalid(
                    definition,
                    &format!("{prefix}.shape.count"),
                    "a line runs at least one and at most all of its offsets",
                ));
            }
            for (index, &offset) in offsets.iter().enumerate() {
                scalar(
                    definition,
                    &format!("{prefix}.shape.offsets[{index}]"),
                    f64::from(offset),
                )?;
            }
        }
        if let SplashShapeDef::Arc { arc_deg } = self.shape {
            let field = format!("{prefix}.shape.arc_deg");
            angle(definition, &field, arc_deg)?;
            if !(arc_deg > 0.0 && arc_deg <= 180.0) {
                return Err(invalid(
                    definition,
                    &field,
                    "an arc is wider than 0 and at most 180 degrees; a wider area is a circle",
                ));
            }
        }
        Ok(())
    }
}

impl UnitModeSpecDef {
    fn validate(&self, definition: &str) -> SimResult<()> {
        let prefix = format!("modes.{}", self.mode_name);
        for (field, value) in [
            (
                "cast_random_delay_max_ticks",
                self.cast_random_delay_max_ticks,
            ),
            (
                "leave_random_delay_max_ticks",
                self.leave_random_delay_max_ticks,
            ),
        ] {
            let field = format!("{prefix}.{field}");
            nonnegative(definition, &field, f64::from(value))?;
            if f64::from(value) > f64::from(u16::MAX) {
                return Err(invalid(definition, &field, "must not exceed 65535 ticks"));
            }
        }
        scalar(
            definition,
            &format!("{prefix}.energy_cost_per_second"),
            f64::from(self.energy_cost_per_second),
        )?;
        if let Some(radius) = self.sight_radius_override {
            sight(
                definition,
                &format!("{prefix}.sight_radius_override"),
                f64::from(radius),
            )?;
        }
        if let Some(radius) = self.detection_radius_override {
            sight(
                definition,
                &format!("{prefix}.detection_radius_override"),
                f64::from(radius),
            )?;
        }
        if let Some(rate) = self.hp_regen_per_tick {
            nonnegative(
                definition,
                &format!("{prefix}.hp_regen_per_tick"),
                f64::from(rate),
            )?;
        }
        for (name, weapon) in [
            ("ground_weapon_override", &self.ground_weapon_override),
            ("air_weapon_override", &self.air_weapon_override),
        ] {
            if let Some(Some(weapon)) = weapon {
                weapon.validate(definition, &format!("{prefix}.{name}"))?;
            }
        }
        // The simulation applies a mode's stance flags, zone, weapons (replaced or removed), sight,
        // regeneration and ability list (plans `2026-12-08-liberator-defender-viking-landing`
        // D-2, `2026-12-08-zerg-burrow` D-1 to D-3). Data asking for anything else must fail
        // here rather than silently do nothing in a match.
        if self.mover_type_override.is_some() {
            return Err(invalid(
                definition,
                &format!("{prefix}.mover_type_override"),
                "this mode override has no simulation effect",
            ));
        }
        Ok(())
    }
}

impl StructureArchetypeDef {
    /// Checks the authored footprint shape (plan `2026-11-18-contour-footprints` D-2): every value
    /// finite and a multiple of 1/4 world unit, so it is exact in quarter cells and every vertex
    /// lies on the navigation mesh's lattice; `0 < half_width ≤ width / 2` and
    /// `0 < half_height ≤ height / 2`, so the shape lies in its cells; and
    /// `0 ≤ chamfer < min(half_width, half_height)`, so every face keeps a positive length. Runs
    /// after the footprint is checked.
    fn validate_footprint_shape(&self) -> SimResult<()> {
        let shape = self.footprint_shape;
        let refuse = |reason: &'static str| Err(invalid(&self.slug, "footprint_shape", reason));
        for value in [shape.half_width, shape.half_height, shape.chamfer] {
            if !value.is_finite() || (value * 4.0).fract() != 0.0 {
                return refuse("every value must be a finite multiple of 1/4 world unit");
            }
        }
        let (width, height) = (f64::from(self.footprint.0), f64::from(self.footprint.1));
        if shape.half_width <= 0.0
            || shape.half_height <= 0.0
            || shape.half_width > width * 0.5
            || shape.half_height > height * 0.5
        {
            return refuse("the shape must be a nonempty box inside the footprint's cells");
        }
        if shape.chamfer < 0.0 || shape.chamfer >= shape.half_width.min(shape.half_height) {
            return refuse("the chamfer must be shorter than the smaller half-extent");
        }
        Ok(())
    }

    /// Checks the authored structure radius (plan `2026-11-18-structure-radius` D-2): finite and
    /// strictly positive; a multiple of 1/16 world unit, as every 5.0.14 engine radius is, so it
    /// converts exactly; and covering the footprint shape, `radius² ≥ max(hw² + (hh − c)²,
    /// (hw − c)² + hh²)`, so a unit touching any point of the shape is within reach of a melee
    /// weapon (plan `2026-11-18-contour-footprints` D-10, replacing that plan's floor at half the
    /// footprint). Runs after the footprint and its shape are checked.
    fn validate_radius(&self) -> SimResult<()> {
        scalar(&self.slug, "radius", self.radius)?;
        if self.radius <= 0.0 {
            return Err(invalid(&self.slug, "radius", "must be strictly positive"));
        }
        if (self.radius * 16.0).fract() != 0.0 {
            return Err(invalid(
                &self.slug,
                "radius",
                "must be a multiple of 1/16 world unit",
            ));
        }
        // The farthest vertex of the footprint shape, squared. Every value is a multiple of 1/4
        // and the radius of 1/16 (checked above and in `validate_footprint_shape`), so these
        // squares are exact in `f64`.
        let shape = self.footprint_shape;
        let (hw, hh, c) = (shape.half_width, shape.half_height, shape.chamfer);
        let farthest = (hw * hw + (hh - c) * (hh - c)).max((hw - c) * (hw - c) + hh * hh);
        if self.radius * self.radius < farthest {
            return Err(invalid(
                &self.slug,
                "radius",
                "must cover the footprint shape, so a unit touching any point of it is within \
                 reach",
            ));
        }
        Ok(())
    }

    /// Checks the authored auto-rally (plan `2026-11-23-production-queue` D-7): a finite,
    /// nonnegative radius, no resource kind twice, and only on a structure that trains units,
    /// since only those have a rally (D-3).
    fn validate_auto_rally(&self) -> SimResult<()> {
        let Some(rally) = &self.auto_rally else {
            return Ok(());
        };
        nonnegative(&self.slug, "auto_rally.radius", rally.radius)?;
        if rally
            .kinds
            .iter()
            .enumerate()
            .any(|(index, kind)| rally.kinds[..index].contains(kind))
        {
            return Err(invalid(
                &self.slug,
                "auto_rally.kinds",
                "must not name a resource kind twice",
            ));
        }
        if self.trains_units.is_empty() {
            return Err(invalid(
                &self.slug,
                "auto_rally",
                "only a structure that trains units has a rally",
            ));
        }
        Ok(())
    }

    /// Checks the authored rally ability (plan `2026-11-25-rallies` D-1): only on a structure that
    /// trains units or carries passengers (5.0.14 gives every structure carrier a `Rally` for the
    /// units it sets down; plan `2026-12-09-nydus-network` D-5), at least one waypoint, between
    /// one and `u8::MAX` slots, every label non-empty, every exclusion named once and not blank,
    /// and the auto-rally's slot below the slot count (one slot without a spec). Whether an exclusion names a unit is checked
    /// against the complete catalog ([`super::UnitCatalog::validate_production_references`]).
    fn validate_rally(&self) -> SimResult<()> {
        let slots = match &self.rally {
            None => 1,
            Some(rally) => {
                if self.trains_units.is_empty() && self.transport.is_none() {
                    return Err(invalid(
                        &self.slug,
                        "rally",
                        "only a structure that trains units or carries passengers has a rally",
                    ));
                }
                if rally.max_waypoints == 0 {
                    return Err(invalid(
                        &self.slug,
                        "rally.max_waypoints",
                        "a rally holds at least one waypoint",
                    ));
                }
                if rally.slots.is_empty() || rally.slots.len() > usize::from(u8::MAX) {
                    return Err(invalid(
                        &self.slug,
                        "rally.slots",
                        "a rally ability has between one and 255 slots",
                    ));
                }
                for slot in &rally.slots {
                    Self::validate_rally_slot(&self.slug, slot)?;
                }
                rally.slots.len()
            }
        };
        if self
            .auto_rally
            .as_ref()
            .is_some_and(|auto| usize::from(auto.slot) >= slots)
        {
            return Err(invalid(
                &self.slug,
                "auto_rally.slot",
                "must name one of the structure's rally slots",
            ));
        }
        Ok(())
    }

    /// Checks one authored rally slot: a label, and each exclusion named once and not blank.
    fn validate_rally_slot(slug: &str, slot: &sim_types::RallySlotSpec) -> SimResult<()> {
        if slot.label.trim().is_empty() {
            return Err(invalid(slug, "rally.slots.label", "must not be empty"));
        }
        for (index, excluded) in slot.excludes.iter().enumerate() {
            if excluded.trim().is_empty() {
                return Err(invalid(slug, "rally.slots.excludes", "must not be blank"));
            }
            if slot.excludes[..index].contains(excluded) {
                return Err(invalid(
                    slug,
                    "rally.slots.excludes",
                    "must not name a unit twice",
                ));
            }
        }
        Ok(())
    }

    /// A structure never moves, so its authored default stance (plan `2026-12-09-nydus-network`
    /// Amendment 3, B-349) carries neither Hold Position nor Scan Move, both commands of
    /// `StarCraft` II's `move` ability, which no structure has (`core` AbilData:555-557).
    fn validate_stance_orders(&self) -> SimResult<()> {
        let Some(orders) = self.default_stance_orders else {
            return Ok(());
        };
        if orders.hold_position || orders.attack == AttackCommand::ScanMove {
            return Err(invalid(
                &self.slug,
                "default_stance_orders",
                "a structure never moves; it takes neither hold_position nor ScanMove",
            ));
        }
        Ok(())
    }

    /// A structure is never cargo, so its row authors no `cargo_size` (plan
    /// `2026-12-09-bunker-garrison` D-2); the conversion sets it to 0.
    fn validate_not_cargo(&self) -> SimResult<()> {
        if self.cargo_size.is_some() {
            return Err(invalid(
                &self.slug,
                "cargo_size",
                "a structure is never cargo; omit cargo_size on a structure row",
            ));
        }
        Ok(())
    }

    /// Checks that only a gas extractor hides its harvesters (plan `2026-11-24-hidden-harvesters`
    /// D-1): in 5.0.14 `HideHarvesters` is a flag of a resource behaviour, which only a structure
    /// holding a resource carries.
    fn validate_hidden_harvesters(&self) -> SimResult<()> {
        if self.hides_harvesters && !self.is_gas_extractor {
            return Err(CatalogError::HidesHarvestersWithoutExtractor {
                definition: self.slug.clone(),
            }
            .into());
        }
        Ok(())
    }

    pub(super) fn validate(&self) -> SimResult<()> {
        validate_slug(&self.slug)?;
        self.validate_not_cargo()?;
        self.validate_stance_orders()?;
        if self.raised_body.is_present() {
            return Err(CatalogError::RaisedBodyRequiresUnitSphere {
                definition: self.slug.clone(),
            }
            .into());
        }
        structure_attributes(&self.slug, &self.attributes)?;
        self.validate_auto_rally()?;
        self.validate_rally()?;
        self.validate_hidden_harvesters()?;
        if let Some(spawn) = &self.death_spawn {
            spawn.validate(&self.slug)?;
        }
        nonnegative(&self.slug, "hp_regen_per_tick", self.hp_regen_per_tick)?;
        hp_regen_delay(
            &self.slug,
            self.hp_regen_per_tick > 0.0,
            self.hp_regen_delay_ticks,
        )?;
        nonnegative(
            &self.slug,
            "shield_regen_per_tick",
            self.shield_regen_per_tick,
        )?;
        ability_rates(&self.slug, "abilities", &self.abilities)?;
        if u16::try_from(self.structure_type_id).is_err() {
            return Err(invalid(
                &self.slug,
                "structure_type_id",
                "must fit the unsigned 16-bit UnitTypeId",
            ));
        }
        if self.footprint.0 == 0
            || self.footprint.1 == 0
            || u8::try_from(self.footprint.0).is_err()
            || u8::try_from(self.footprint.1).is_err()
        {
            return Err(invalid(
                &self.slug,
                "footprint",
                "width and height must be nonzero unsigned 8-bit cell counts",
            ));
        }
        for (field, value) in [
            ("max_hp", self.max_hp),
            ("max_shields", self.max_shields),
            ("max_energy", self.max_energy),
            ("start_energy", self.start_energy),
            ("energy_regen_per_tick", self.energy_regen_per_tick),
            ("life_armor", self.life_armor),
            ("shield_armor", self.shield_armor),
            ("sight_radius", self.sight_radius),
        ] {
            scalar(&self.slug, field, value)?;
        }
        for (field, value) in [
            ("max_hp", self.max_hp),
            ("max_shields", self.max_shields),
            ("max_energy", self.max_energy),
            ("start_energy", self.start_energy),
            ("energy_regen_per_tick", self.energy_regen_per_tick),
        ] {
            nonnegative(&self.slug, field, value)?;
        }
        self.validate_footprint_shape()?;
        self.validate_radius()?;
        sight(&self.slug, "sight_radius", self.sight_radius)?;
        detection(&self.slug, self.detection_radius)?;
        structure_scan_range(
            &self.slug,
            self.ground_weapon.is_some() || self.air_weapon.is_some(),
            self.scan_range,
        )?;
        start_energy(&self.slug, self.start_energy, self.max_energy)?;
        energy_regen(&self.slug, self.max_energy, self.energy_regen_per_tick)?;
        shield_regen_delay(
            &self.slug,
            self.max_shields > 0.0,
            self.shield_regen_delay_ticks,
        )?;
        if self.max_hp <= 0.0 {
            return Err(invalid(&self.slug, "max_hp", "must be strictly positive"));
        }
        for (name, weapon) in [
            ("ground_weapon", &self.ground_weapon),
            ("air_weapon", &self.air_weapon),
        ] {
            if let Some(weapon) = weapon {
                weapon.validate(&self.slug, name)?;
            }
        }
        distinct_flags(&self.slug, "placement_excludes", &self.placement_excludes)?;
        self.validate_creep()?;
        self.validate_modes()?;
        self.validate_foundation()
    }

    /// A structure's modes (plan `2026-12-02-creep` D-10) validate as a unit's and override no
    /// weapon, mover, sight or collision class, which no structure rule reads; its abilities
    /// follow the mode-toggle and usage rules of a unit's ([`mode_ability`]).
    fn validate_modes(&self) -> SimResult<()> {
        for mode in &self.modes {
            mode.validate(&self.slug)?;
            if mode.ground_weapon_override.is_some()
                || mode.air_weapon_override.is_some()
                || mode.mover_type_override.is_some()
                || mode.sight_radius_override.is_some()
                || mode.detection_radius_override.is_some()
                || mode.collision_class.is_some()
                || mode.zone.is_some()
                || mode.locomotion.is_some()
                || mode.landing.is_some()
                || mode.scan_range_override.is_some()
                || mode.hp_regen_per_tick.is_some()
            {
                return Err(invalid(
                    &self.slug,
                    &format!("modes.{}", mode.mode_name),
                    "a structure's mode overrides no weapon, locomotion, sight, scan range, \
                     regeneration or collision class and has no zone or landing",
                ));
            }
        }
        for (index, ability) in self.abilities.iter().enumerate() {
            mode_ability(
                &self.slug,
                &format!("abilities[{index}]"),
                ability,
                &self.modes,
            )?;
        }
        // The burrowed Creep Tumor's walkable footprint (plan `2026-12-15-swarm-playable` D-8).
        super::modes::validate_mode_footprints(&self.slug, true, &self.modes, &self.abilities)
    }

    /// The foundation fields (plan `2026-12-09-nydus-network` D-8): `build_vital_start` a whole
    /// number of thousandths in (0, 1] and `constructing_armor_bonus` finite and not negative.
    /// A structure only an ability lays may cost minerals and gas, which the cast pays (D-7: the
    /// Nydus Worm's 75/75; the Creep Tumor has no `CostResource` and costs nothing); the rule of
    /// plan `2026-12-02-creep` D-10 that it costs nothing is relaxed, so nothing is checked for it.
    fn validate_foundation(&self) -> SimResult<()> {
        self.foundation().map(|_| ())
    }

    /// The creep fields (plan `2026-12-02-creep` D-2, D-6, D-9): required flags distinct, none
    /// also excluded and none but `Creep` (no 5.0.14 melee footprint requires `NearResources`,
    /// and a site cannot require that its builder not see it), and
    /// an off-creep damage of a positive amount every tick or slower. Source names are checked
    /// against `creep_rules.ron` once it is loaded (`UnitCatalog::set_creep_rules`).
    fn validate_creep(&self) -> SimResult<()> {
        distinct_flags(&self.slug, "placement_requires", &self.placement_requires)?;
        if self
            .placement_requires
            .iter()
            .any(|flag| self.placement_excludes.contains(flag))
        {
            return Err(invalid(
                &self.slug,
                "placement_requires",
                "must not name a flag placement_excludes names",
            ));
        }
        if self
            .placement_requires
            .iter()
            .any(|flag| *flag != PlacementFlag::Creep)
        {
            return Err(invalid(
                &self.slug,
                "placement_requires",
                "may require only Creep: no 5.0.14 melee footprint requires another modelled flag, \
                 and Fogged is a state of the placing player's vision",
            ));
        }
        if self
            .off_creep_damage
            .is_some_and(|damage| !damage.is_valid())
        {
            return Err(invalid(
                &self.slug,
                "off_creep_damage",
                "must deal a positive amount every 1 tick or slower",
            ));
        }
        Ok(())
    }
}

/// Refuses a flag list that names a flag twice (plan `2026-11-19-footprint-flags` D-2).
fn distinct_flags(definition: &str, field: &str, flags: &[PlacementFlag]) -> SimResult<()> {
    if flags
        .iter()
        .enumerate()
        .any(|(index, flag)| flags[..index].contains(flag))
    {
        return Err(invalid(definition, field, "must not name a flag twice"));
    }
    Ok(())
}

impl PlacementRulesFile {
    /// Checks every resource row (plans `2026-11-19-footprint-flags` D-2 and
    /// `2026-11-20-resource-footprints` D-1): each kind exactly once, a rectangular mask of `.`,
    /// `x` and `o` at most [`MAX_REACH_SIDE`] cells a side whose `x` cells form one rectangle of at
    /// most [`MAX_RESOURCE_SIDE`] cells a side holding the anchor, a shape that lies in those cells
    /// (an outline simple, 3 to 16 vertices on the quarter lattice, edges along axes and
    /// diagonals), a non-empty list of distinct applied flags without the engine's `Fogged` or
    /// the creep sources' `Creep`, and
    /// a harvest of at least one tick and one unit (plan `2026-11-22-harvest-timing` D-2).
    pub(super) fn validate(&self) -> SimResult<()> {
        for (index, ring) in self.resource_footprints.iter().enumerate() {
            let definition = format!("{:?}", ring.kind);
            if self.resource_footprints[..index]
                .iter()
                .any(|earlier| earlier.kind == ring.kind)
            {
                return Err(invalid(&definition, "kind", "must have at most one row"));
            }
            ring.validate(&definition)?;
        }
        // Every resource kind has a row: a node of a kind without one could not be placed.
        for kind in [ResourceKind::Mineral, ResourceKind::Gas] {
            if !self.resource_footprints.iter().any(|row| row.kind == kind) {
                return Err(invalid(
                    &format!("{kind:?}"),
                    "resource_footprints",
                    "every resource kind must have a row",
                ));
            }
        }
        Ok(())
    }
}

impl ResourceFootprintDef {
    fn validate(&self, definition: &str) -> SimResult<()> {
        if self.applies.is_empty() {
            return Err(invalid(
                definition,
                "applies",
                "must name at least one flag",
            ));
        }
        distinct_flags(definition, "applies", &self.applies)?;
        if self.applies.contains(&PlacementFlag::Fogged) {
            return Err(invalid(
                definition,
                "applies",
                "must not apply Fogged, a state of the placing player's vision",
            ));
        }
        if self.applies.contains(&PlacementFlag::Creep) {
            return Err(invalid(
                definition,
                "applies",
                "must not apply Creep, which creep sources apply (creep_rules.ron)",
            ));
        }
        self.validate_rows(definition)?;
        self.validate_own_cells(definition)?;
        self.validate_shape(definition)?;
        self.validate_harvest(definition)
    }

    /// The harvest: a gather that takes no time or yields nothing would loop forever without
    /// earning. A return delay of 0 is no wait.
    fn validate_harvest(&self, definition: &str) -> SimResult<()> {
        if self.harvest_time_ticks == 0 {
            return Err(invalid(
                definition,
                "harvest_time_ticks",
                "must be at least 1 tick",
            ));
        }
        if self.harvest_amount == 0 {
            return Err(invalid(definition, "harvest_amount", "must be positive"));
        }
        Ok(())
    }

    /// The mask: 1 to 15 rows of equal length 1 to 15, of `.`, `x` and `o` only.
    fn validate_rows(&self, definition: &str) -> SimResult<()> {
        let width = self.rows.first().map_or(0, |row| row.chars().count());
        if width == 0 || self.rows.len() > MAX_REACH_SIDE || width > MAX_REACH_SIDE {
            return Err(invalid(
                definition,
                "rows",
                "must hold 1 to 15 rows of 1 to 15 cells",
            ));
        }
        if self.rows.iter().any(|row| row.chars().count() != width) {
            return Err(invalid(definition, "rows", "must all have the same length"));
        }
        if self
            .rows
            .iter()
            .any(|row| row.chars().any(|mark| !matches!(mark, '.' | 'x' | 'o')))
        {
            return Err(invalid(
                definition,
                "rows",
                "must hold only `.`, `x` and `o`",
            ));
        }
        Ok(())
    }

    /// The own cells: at least one `x`, all of them one rectangle of at most 4 × 4, and the
    /// anchor on one of them.
    fn validate_own_cells(&self, definition: &str) -> SimResult<()> {
        let Some((_, _, width, height)) = self.own_rectangle() else {
            return Err(invalid(
                definition,
                "rows",
                "must hold the node's own cells, `x`",
            ));
        };
        let filled = self.marked('x').count() == width * height;
        if !filled || width > MAX_RESOURCE_SIDE || height > MAX_RESOURCE_SIDE {
            return Err(invalid(
                definition,
                "rows",
                "the own cells `x` must form one rectangle of at most 4 x 4 cells",
            ));
        }
        let anchored = usize::try_from(self.anchor.1)
            .ok()
            .and_then(|row| self.rows.get(row))
            .zip(usize::try_from(self.anchor.0).ok())
            .and_then(|(row, column)| row.chars().nth(column));
        match anchored {
            Some('x') => {}
            Some(_) => return Err(invalid(definition, "anchor", "must name an `x` cell")),
            None => return Err(invalid(definition, "anchor", "must lie inside the rows")),
        }
        Ok(())
    }

    /// The shape: every value a finite multiple of 1/4, and the resolved shape inside the own
    /// cells by `sim_map`'s placement rule (a box nonempty with a chamfer shorter than its smaller
    /// half extent; an outline simple, 3 to 16 vertices, edges along axes and diagonals).
    fn validate_shape(&self, definition: &str) -> SimResult<()> {
        if self
            .shape
            .values()
            .iter()
            .any(|value| !value.is_finite() || (value * 4.0).fract() != 0.0)
        {
            return Err(invalid(
                definition,
                "shape",
                "every value must be a finite multiple of 1/4 world unit",
            ));
        }
        let (_, _, width, height) = self.own_rectangle().unwrap_or((0, 0, 0, 0));
        let fits = self.shape.resolve().is_some_and(|shape| {
            sim_map::StructureFootprint {
                width: u8::try_from(width).unwrap_or(0),
                height: u8::try_from(height).unwrap_or(0),
                shape,
            }
            .validate()
            .is_ok()
        });
        if fits {
            Ok(())
        } else {
            Err(invalid(
                definition,
                "shape",
                "must lie in the own cells: a nonempty box, or a simple outline of 3 to 16 \
                 vertices with every edge along an axis or a diagonal",
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{angle, rate_per_tick, scalar, validate_slug};

    #[test]
    fn authored_overclock_rates_reject_invalid_values_in_every_ability_location(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use crate::catalog::{CatalogFile, StructureCatalogFile};
        use sim_types::{
            AbilityEffectSpec, AbilitySpec, AbilityTargetKind, OverclockSpec, SimScalar,
        };
        let units = include_str!("../../../../assets/catalog/units.ron");
        let structures = include_str!("../../../../assets/catalog/structures.ron");
        for rate in [0.0_f32, -1.0, 1e-30] {
            let mut file: CatalogFile = ron::from_str(units)?;
            let unit = file
                .units
                .iter_mut()
                .find(|unit| unit.capabilities.overclock.is_some())
                .ok_or("real catalog has no overclock capability")?;
            unit.capabilities
                .overclock
                .as_mut()
                .ok_or("capability missing")?
                .attack_rate_multiplier = rate;
            assert!(
                unit.validate().is_err(),
                "rate {rate} must fail after quantization"
            );
        }
        for rate in [SimScalar::ZERO, -SimScalar::ONE] {
            let ability = AbilitySpec {
                name: "validation-fixture".into(),
                target_kind: AbilityTargetKind::InstantSelf,
                energy_cost: SimScalar::ZERO,
                cooldown_ticks: 1,
                cast_range: SimScalar::ZERO,
                effect: AbilityEffectSpec::Overclock(OverclockSpec {
                    hp_cost: SimScalar::ZERO,
                    duration_ticks: 1,
                    speed_multiplier: SimScalar::ONE,
                    attack_rate_multiplier: rate,
                }),
                leave_name: None,
                cast_backswing_ticks: 0,
                single_caster: true,
                target_filter: None,
                origin: None,
                usage: sim_types::AbilityUsage::default(),
                stops_without_deceleration: false,
                casts_while_moving: false,
                facing_arc_deg: SimScalar::ZERO,
                transient: false,
                channel: None,
                prep_ticks: 0,
                range_slop: SimScalar::ZERO,
                uninterruptible: false,
                silences_weapons: false,
                finish_ticks: 0,
            };
            for capability_list in [false, true] {
                let mut file: CatalogFile = ron::from_str(units)?;
                let unit = file.units.first_mut().ok_or("unit catalog empty")?;
                if capability_list {
                    unit.capabilities.abilities.push(ability.clone());
                } else {
                    unit.abilities.push(ability.clone());
                }
                assert!(unit.validate().is_err());
            }
            let mut file: StructureCatalogFile = ron::from_str(structures)?;
            let structure = file
                .structures
                .first_mut()
                .ok_or("structure catalog empty")?;
            structure.abilities.push(ability);
            assert!(structure.validate().is_err());
        }
        Ok(())
    }

    /// Asserts that `result` is the typed invalid-value error naming `expected_field`, a
    /// regeneration delay or rate field.
    fn assert_rejects_delay_field(
        result: &crate::error::SimResult<()>,
        expected_field: &str,
        case: &str,
    ) {
        let field = match result {
            Err(crate::error::SimCoreError::CatalogInvalidValue { field, .. }) => Some(field),
            _ => None,
        };
        assert_eq!(
            field.map(String::as_str),
            Some(expected_field),
            "{case}: expected a typed delay error, got {result:?}"
        );
    }

    /// Asserts that `result` is the typed invalid-value error naming the shield delay field.
    fn assert_rejects_delay(result: &crate::error::SimResult<()>, case: &str) {
        assert_rejects_delay_field(result, "shield_regen_delay_ticks", case);
    }

    #[test]
    fn a_unit_has_a_shield_regeneration_delay_exactly_when_it_has_shields(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use crate::catalog::CatalogFile;
        let units = include_str!("../../../../assets/catalog/units.ron");
        let mut file: CatalogFile = ron::from_str(units)?;
        for unit in &file.units {
            unit.validate()?;
        }
        let shielded = file
            .units
            .iter_mut()
            .find(|unit| unit.max_shields > 0.0)
            .ok_or("real catalog has no shielded unit")?;
        shielded.shield_regen_delay_ticks = None;
        assert_rejects_delay(&shielded.validate(), "shielded unit without a delay");
        let unshielded = file
            .units
            .iter_mut()
            .find(|unit| unit.max_shields == 0.0)
            .ok_or("real catalog has no unshielded unit")?;
        unshielded.shield_regen_delay_ticks = Some(10);
        assert_rejects_delay(&unshielded.validate(), "unshielded unit with a delay");
        Ok(())
    }

    /// Plan `2026-11-23-production-queue` D-7: an auto-rally has a finite, nonnegative radius,
    /// names each kind once, and sits only on a structure that trains units. Each refusal names
    /// its field.
    #[test]
    fn an_auto_rally_is_refused_unless_its_radius_kinds_and_owner_are_valid(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use crate::catalog::{AutoRallySpecDef, StructureCatalogFile};
        use sim_types::ResourceKind;
        let structures = include_str!("../../../../assets/catalog/structures.ron");
        let mut file: StructureCatalogFile = ron::from_str(structures)?;
        let trainer = file
            .structures
            .iter()
            .position(|structure| !structure.trains_units.is_empty())
            .ok_or("real catalog has no structure that trains units")?;
        let idle = file
            .structures
            .iter()
            .position(|structure| structure.trains_units.is_empty())
            .ok_or("real catalog has no structure that trains nothing")?;
        let cases = [
            (
                trainer,
                -0.5,
                vec![ResourceKind::Mineral],
                Some("auto_rally.radius"),
            ),
            (
                trainer,
                f64::NAN,
                vec![ResourceKind::Mineral],
                Some("auto_rally.radius"),
            ),
            (
                trainer,
                6.5,
                vec![ResourceKind::Mineral, ResourceKind::Mineral],
                Some("auto_rally.kinds"),
            ),
            (idle, 6.5, vec![ResourceKind::Mineral], Some("auto_rally")),
            (trainer, 0.0, vec![], None),
            (
                trainer,
                6.5,
                vec![ResourceKind::Mineral, ResourceKind::Gas],
                None,
            ),
        ];
        for (row, radius, kinds, rejected) in cases {
            let case = format!("row {row}, {radius} {kinds:?}");
            let structure = &mut file.structures[row];
            structure.auto_rally = Some(AutoRallySpecDef {
                radius,
                kinds,
                slot: 0,
            });
            let refused = match structure.validate() {
                Ok(()) => None,
                Err(crate::error::SimCoreError::CatalogInvalidValue { field, .. }) => Some(field),
                Err(other) => return Err(format!("{case}: {other}").into()),
            };
            assert_eq!(refused.as_deref(), rejected, "{case}");
            structure.auto_rally = None;
        }
        Ok(())
    }

    /// Plan `2026-11-25-rallies` D-1: a rally ability sits only on a structure that trains units
    /// or, by plan `2026-12-09-nydus-network` D-5, carries passengers, holds at least one
    /// waypoint, has a slot, labels every slot and names each exclusion once,
    /// and the auto-rally fills one of its slots. Each refusal names its field.
    #[test]
    fn a_rally_ability_is_refused_unless_its_slots_cap_and_owner_are_valid(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use crate::catalog::{AutoRallySpecDef, StructureCatalogFile};
        use sim_types::{RallySlotSpec, RallySpec, RallyUsers, ResourceKind};
        let structures = include_str!("../../../../assets/catalog/structures.ron");
        let mut file: StructureCatalogFile = ron::from_str(structures)?;
        let trainer = file
            .structures
            .iter()
            .position(|structure| !structure.trains_units.is_empty())
            .ok_or("real catalog has no structure that trains units")?;
        let idle = file
            .structures
            .iter()
            .position(|structure| {
                structure.trains_units.is_empty() && structure.transport.is_none()
            })
            .ok_or("real catalog has no structure that trains and carries nothing")?;
        let carrier = file
            .structures
            .iter()
            .position(|structure| {
                structure.trains_units.is_empty() && structure.transport.is_some()
            })
            .ok_or("real catalog has no carrier that trains nothing")?;
        let slot = |label: &str, excludes: &[&str]| RallySlotSpec {
            label: label.to_owned(),
            used_by: RallyUsers::All,
            excludes: excludes.iter().map(|&slug| slug.to_owned()).collect(),
            on_resources: true,
            smart_on_ground: true,
        };
        let spec = |max_waypoints, slots| {
            Some(RallySpec {
                max_waypoints,
                slots,
            })
        };
        let auto = |slot| {
            Some(AutoRallySpecDef {
                radius: 6.5,
                kinds: vec![ResourceKind::Mineral],
                slot,
            })
        };
        let cases = [
            (idle, spec(4, vec![slot("a", &[])]), None, Some("rally")),
            (carrier, spec(4, vec![slot("a", &[])]), None, None),
            (
                trainer,
                spec(0, vec![slot("a", &[])]),
                None,
                Some("rally.max_waypoints"),
            ),
            (trainer, spec(4, vec![]), None, Some("rally.slots")),
            (
                trainer,
                spec(4, vec![slot(" ", &[])]),
                None,
                Some("rally.slots.label"),
            ),
            (
                trainer,
                spec(4, vec![slot("a", &["x", "x"])]),
                None,
                Some("rally.slots.excludes"),
            ),
            (
                trainer,
                spec(4, vec![slot("a", &[""])]),
                None,
                Some("rally.slots.excludes"),
            ),
            (
                trainer,
                spec(4, vec![slot("a", &[])]),
                auto(1),
                Some("auto_rally.slot"),
            ),
            (trainer, None, auto(1), Some("auto_rally.slot")),
            (trainer, None, auto(0), None),
            (
                trainer,
                spec(1, vec![slot("a", &["x"]), slot("b", &[])]),
                auto(1),
                None,
            ),
        ];
        for (row, rally, auto_rally, rejected) in cases {
            let case = format!("row {row}, {rally:?} {auto_rally:?}");
            let structure = &mut file.structures[row];
            structure.rally = rally;
            structure.auto_rally = auto_rally;
            let refused = match structure.validate() {
                Ok(()) => None,
                Err(crate::error::SimCoreError::CatalogInvalidValue { field, .. }) => Some(field),
                Err(other) => return Err(format!("{case}: {other}").into()),
            };
            assert_eq!(refused.as_deref(), rejected, "{case}");
        }
        Ok(())
    }

    /// Plan `2026-11-24-hidden-harvesters` D-1: only a gas extractor may hide its harvesters; a
    /// shipped extractor that hides them validates, and any other structure that does is refused
    /// with the typed error naming it.
    #[test]
    fn only_a_gas_extractor_hides_its_harvesters() -> Result<(), Box<dyn std::error::Error>> {
        use crate::catalog::StructureCatalogFile;
        let structures = include_str!("../../../../assets/catalog/structures.ron");
        let mut file: StructureCatalogFile = ron::from_str(structures)?;
        let extractor = file
            .structures
            .iter()
            .position(|structure| structure.is_gas_extractor && structure.hides_harvesters)
            .ok_or("real catalog has no extractor that hides its harvesters")?;
        let other = file
            .structures
            .iter()
            .position(|structure| !structure.is_gas_extractor)
            .ok_or("real catalog has no structure that is not an extractor")?;
        file.structures[extractor].validate()?;
        let structure = &mut file.structures[other];
        structure.hides_harvesters = true;
        let slug = structure.slug.clone();
        assert!(matches!(
            structure.validate(),
            Err(crate::error::SimCoreError::SpellCatalog(
                crate::catalog::CatalogError::HidesHarvestersWithoutExtractor { definition }
            )) if definition == slug
        ));
        Ok(())
    }

    #[test]
    fn a_structure_has_a_shield_regeneration_delay_exactly_when_it_has_shields(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use crate::catalog::StructureCatalogFile;
        let structures = include_str!("../../../../assets/catalog/structures.ron");
        let mut file: StructureCatalogFile = ron::from_str(structures)?;
        for structure in &file.structures {
            structure.validate()?;
        }
        let shielded = file
            .structures
            .iter_mut()
            .find(|structure| structure.max_shields > 0.0)
            .ok_or("real catalog has no shielded structure")?;
        shielded.shield_regen_delay_ticks = None;
        assert_rejects_delay(&shielded.validate(), "shielded structure without a delay");
        let unshielded = file
            .structures
            .iter_mut()
            .find(|structure| structure.max_shields == 0.0)
            .ok_or("real catalog has no unshielded structure")?;
        unshielded.shield_regen_delay_ticks = Some(10);
        assert_rejects_delay(&unshielded.validate(), "unshielded structure with a delay");
        Ok(())
    }

    #[test]
    fn a_unit_without_life_regeneration_rejects_a_life_regeneration_delay(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use crate::catalog::CatalogFile;
        let units = include_str!("../../../../assets/catalog/units.ron");
        let mut file: CatalogFile = ron::from_str(units)?;
        for unit in &file.units {
            unit.validate()?;
        }
        let static_unit = file
            .units
            .iter_mut()
            .find(|unit| unit.hp_regen_per_tick == 0.0)
            .ok_or("real catalog has no unit without life regeneration")?;
        static_unit.hp_regen_delay_ticks = 10;
        assert_rejects_delay_field(
            &static_unit.validate(),
            "hp_regen_delay_ticks",
            "unit without life regeneration with a delay",
        );
        let regenerating = file
            .units
            .iter_mut()
            .find(|unit| unit.hp_regen_per_tick > 0.0)
            .ok_or("real catalog has no unit with life regeneration")?;
        regenerating.hp_regen_delay_ticks = 10;
        regenerating.validate()?;
        Ok(())
    }

    #[test]
    fn a_structure_without_life_regeneration_rejects_a_life_regeneration_delay(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use crate::catalog::StructureCatalogFile;
        let structures = include_str!("../../../../assets/catalog/structures.ron");
        let mut file: StructureCatalogFile = ron::from_str(structures)?;
        for structure in &file.structures {
            structure.validate()?;
        }
        let static_structure = file
            .structures
            .iter_mut()
            .find(|structure| structure.hp_regen_per_tick == 0.0)
            .ok_or("real catalog has no structure without life regeneration")?;
        static_structure.hp_regen_delay_ticks = 10;
        assert_rejects_delay_field(
            &static_structure.validate(),
            "hp_regen_delay_ticks",
            "structure without life regeneration with a delay",
        );
        let regenerating = file
            .structures
            .iter_mut()
            .find(|structure| structure.hp_regen_per_tick > 0.0)
            .ok_or("real catalog has no structure with life regeneration")?;
        regenerating.hp_regen_delay_ticks = 10;
        regenerating.validate()?;
        Ok(())
    }

    /// The shipped catalog text with every authored `hp_regen_delay_ticks` line removed, so each
    /// archetype omits the field.
    fn without_life_regeneration_delays(text: &str) -> String {
        text.lines()
            .filter(|line| !line.trim_start().starts_with("hp_regen_delay_ticks:"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn an_omitted_life_regeneration_delay_reads_as_zero() -> Result<(), Box<dyn std::error::Error>>
    {
        use crate::catalog::{CatalogFile, StructureCatalogFile};
        let units: CatalogFile = ron::from_str(&without_life_regeneration_delays(include_str!(
            "../../../../assets/catalog/units.ron"
        )))?;
        assert!(!units.units.is_empty());
        for unit in &units.units {
            assert_eq!(unit.hp_regen_delay_ticks, 0, "unit {}", unit.slug);
        }
        let structures: StructureCatalogFile = ron::from_str(&without_life_regeneration_delays(
            include_str!("../../../../assets/catalog/structures.ron"),
        ))?;
        assert!(!structures.structures.is_empty());
        for structure in &structures.structures {
            assert_eq!(
                structure.hp_regen_delay_ticks, 0,
                "structure {}",
                structure.slug
            );
        }
        Ok(())
    }

    /// Plan `2026-11-23-regeneration` D-2: a structure regenerates energy only if it has energy,
    /// and never at a negative rate. Each refusal names `energy_regen_per_tick`.
    #[test]
    fn a_structure_without_energy_rejects_an_energy_rate() -> Result<(), Box<dyn std::error::Error>>
    {
        use crate::catalog::StructureCatalogFile;
        let structures = include_str!("../../../../assets/catalog/structures.ron");
        let mut file: StructureCatalogFile = ron::from_str(structures)?;
        for structure in &file.structures {
            structure.validate()?;
        }
        let without = file
            .structures
            .iter_mut()
            .find(|structure| structure.max_energy == 0.0)
            .ok_or("real catalog has no structure without energy")?;
        without.energy_regen_per_tick = 0.0315;
        assert_rejects_delay_field(
            &without.validate(),
            "energy_regen_per_tick",
            "structure without energy with an energy rate",
        );
        let with = file
            .structures
            .iter_mut()
            .find(|structure| structure.max_energy > 0.0)
            .ok_or("real catalog has no structure with energy")?;
        with.energy_regen_per_tick = -0.0315;
        assert_rejects_delay_field(
            &with.validate(),
            "energy_regen_per_tick",
            "structure with a negative energy rate",
        );
        with.energy_regen_per_tick = 0.063;
        with.validate()?;
        Ok(())
    }

    /// Plan `2026-11-23-regeneration` D-2: the rule applies to units alike, and every shipped
    /// unit with a rate has energy.
    #[test]
    fn a_unit_without_energy_rejects_an_energy_rate() -> Result<(), Box<dyn std::error::Error>> {
        use crate::catalog::CatalogFile;
        let units = include_str!("../../../../assets/catalog/units.ron");
        let mut file: CatalogFile = ron::from_str(units)?;
        for unit in &file.units {
            unit.validate()?;
            assert!(
                unit.energy_regen_per_tick == 0.0 || unit.max_energy > 0.0,
                "unit {}",
                unit.slug
            );
        }
        let without = file
            .units
            .iter_mut()
            .find(|unit| unit.max_energy == 0.0)
            .ok_or("real catalog has no unit without energy")?;
        without.energy_regen_per_tick = 0.0315;
        assert_rejects_delay_field(
            &without.validate(),
            "energy_regen_per_tick",
            "unit without energy with an energy rate",
        );
        without.energy_regen_per_tick = -0.0315;
        assert_rejects_delay_field(
            &without.validate(),
            "energy_regen_per_tick",
            "unit with a negative energy rate",
        );
        Ok(())
    }

    #[test]
    fn an_omitted_structure_energy_rate_reads_as_zero() -> Result<(), Box<dyn std::error::Error>> {
        use crate::catalog::StructureCatalogFile;
        let text = include_str!("../../../../assets/catalog/structures.ron");
        let shipped: StructureCatalogFile = ron::from_str(text)?;
        for structure in shipped.structures.iter().filter(|s| s.max_energy == 0.0) {
            assert_eq!(
                structure.energy_regen_per_tick, 0.0,
                "structure {}",
                structure.slug
            );
        }
        let stripped = text
            .lines()
            .filter(|line| !line.trim_start().starts_with("energy_regen_per_tick:"))
            .collect::<Vec<_>>()
            .join("\n");
        let omitted: StructureCatalogFile = ron::from_str(&stripped)?;
        assert!(!omitted.structures.is_empty());
        for structure in &omitted.structures {
            assert_eq!(
                structure.energy_regen_per_tick, 0.0,
                "structure {}",
                structure.slug
            );
        }
        Ok(())
    }

    #[test]
    fn fixed_point_input_bounds_are_checked_before_conversion() {
        for valid in [f64::from(i32::MIN), -0.5, 0.0, f64::from(i32::MAX)] {
            assert!(scalar("fixture", "value", valid).is_ok());
        }
        for invalid in [
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::from(i32::MIN) - 1.0,
            f64::from(i32::MAX) + 1.0,
        ] {
            assert!(scalar("fixture", "value", invalid).is_err());
        }
    }

    #[test]
    fn angles_must_be_finite() {
        assert!(angle("fixture", "arc", 0.0).is_ok());
        assert!(angle("fixture", "arc", 360.0).is_ok());
        assert!(angle("fixture", "arc", f32::NAN).is_err());
        assert!(angle("fixture", "arc", f32::INFINITY).is_err());
    }

    /// The field a typed invalid-value error names, or `None` for any other result.
    fn rejected_field(result: &crate::error::SimResult<()>) -> Option<&str> {
        match result {
            Err(crate::error::SimCoreError::CatalogInvalidValue { field, .. }) => Some(field),
            _ => None,
        }
    }

    #[test]
    fn rates_per_tick_lie_above_zero_and_at_most_half_a_turn() {
        for valid in [0.01_f32, 20.16, 55.99, 84.0, 180.0] {
            assert!(rate_per_tick("fixture", "rate", valid).is_ok(), "{valid}");
        }
        for invalid in [0.0_f32, -1.0, 180.5, 360.0, 999.0, f32::NAN, f32::INFINITY] {
            assert_eq!(
                rejected_field(&rate_per_tick("fixture", "rate", invalid)),
                Some("rate"),
                "{invalid}"
            );
        }
    }

    #[test]
    fn a_unit_rejects_a_hull_rate_outside_the_range_naming_the_field(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use crate::catalog::CatalogFile;
        let units = include_str!("../../../../assets/catalog/units.ron");
        for (rate, valid) in [
            (0.0_f32, false),
            (180.5, false),
            (55.99, true),
            (180.0, true),
        ] {
            let mut file: CatalogFile = ron::from_str(units)?;
            let unit = file.units.first_mut().ok_or("unit catalog empty")?;
            unit.turn_rate_deg_per_tick = rate;
            let result = unit.validate();
            if valid {
                assert!(result.is_ok(), "{rate}: {result:?}");
            } else {
                assert_eq!(
                    rejected_field(&result),
                    Some("turn_rate_deg_per_tick"),
                    "{rate}"
                );
            }
        }
        Ok(())
    }

    /// The first shipped unit that moves, as authored.
    fn shipped_mobile_unit() -> Result<crate::catalog::UnitArchetypeDef, Box<dyn std::error::Error>>
    {
        use crate::catalog::CatalogFile;
        let units = include_str!("../../../../assets/catalog/units.ron");
        let file: CatalogFile = ron::from_str(units)?;
        Ok(file
            .units
            .into_iter()
            .find(|unit| unit.max_speed > 0.0)
            .ok_or("real catalog has no unit that moves")?)
    }

    #[test]
    fn turn_before_move_is_rejected_on_a_unit_that_cannot_move(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let mut unit = shipped_mobile_unit()?;
        unit.turn_before_move = true;
        unit.validate()?;
        unit.max_speed = 0.0;
        assert_eq!(rejected_field(&unit.validate()), Some("turn_before_move"));
        Ok(())
    }

    #[test]
    fn turn_before_move_needs_a_half_turn_within_the_stall_repath_window(
    ) -> Result<(), Box<dyn std::error::Error>> {
        // 7.2° is 1 311 units: 25 ticks to face a reversal; 7.19° is 1 309 units: 26 ticks.
        for (rate, valid) in [(7.2_f32, true), (7.19, false), (20.16, true), (180.0, true)] {
            let mut unit = shipped_mobile_unit()?;
            unit.turn_before_move = true;
            unit.turn_rate_deg_per_tick = rate;
            let result = unit.validate();
            if valid {
                assert!(result.is_ok(), "{rate}: {result:?}");
            } else {
                assert_eq!(rejected_field(&result), Some("turn_before_move"), "{rate}");
            }
            unit.turn_before_move = false;
            assert!(unit.validate().is_ok(), "{rate} unflagged");
        }
        Ok(())
    }

    #[test]
    fn a_stationary_turn_rate_outside_the_range_is_rejected_naming_the_field(
    ) -> Result<(), Box<dyn std::error::Error>> {
        for (rate, valid) in [
            (0.0_f32, false),
            (180.5, false),
            (40.32, true),
            (180.0, true),
        ] {
            let mut unit = shipped_mobile_unit()?;
            unit.stationary_turn_rate_deg_per_tick = Some(rate);
            let result = unit.validate();
            if valid {
                assert!(result.is_ok(), "{rate}: {result:?}");
            } else {
                assert_eq!(
                    rejected_field(&result),
                    Some("stationary_turn_rate_deg_per_tick"),
                    "{rate}"
                );
            }
        }
        Ok(())
    }

    #[test]
    fn an_omitted_stationary_turn_rate_reads_as_the_hull_rate(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use crate::catalog::UnitCatalog;
        let text = include_str!("../../../../assets/catalog/units.ron")
            .lines()
            .filter(|line| {
                !line
                    .trim_start()
                    .starts_with("stationary_turn_rate_deg_per_tick:")
            })
            .collect::<Vec<_>>()
            .join("\n");
        let factions = crate::test_support::shipped_factions();
        let catalog = UnitCatalog::from_ron_str(&factions, &text)?;
        let mut count = 0;
        for unit in catalog.archetypes() {
            assert_eq!(
                unit.default_locomotion.stationary_turn_rate, unit.default_locomotion.turn_rate,
                "unit {}",
                unit.slug
            );
            count += 1;
        }
        assert!(count > 0);
        Ok(())
    }

    #[test]
    fn turn_before_move_counts_the_turn_in_place_at_the_stationary_rate(
    ) -> Result<(), Box<dyn std::error::Error>> {
        // 7° is 1 274 units: 26 ticks to the first step of a reversal at that rate alone. With
        // a stationary rate of 20° (3 641 units), 9 ticks in place leave less than 1 274, so the
        // first step comes on tick 10.
        for (stationary, valid) in [(None, false), (Some(7.0_f32), false), (Some(20.0), true)] {
            let mut unit = shipped_mobile_unit()?;
            unit.turn_before_move = true;
            unit.turn_rate_deg_per_tick = 7.0;
            unit.stationary_turn_rate_deg_per_tick = stationary;
            let result = unit.validate();
            if valid {
                assert!(result.is_ok(), "{stationary:?}: {result:?}");
            } else {
                assert_eq!(
                    rejected_field(&result),
                    Some("turn_before_move"),
                    "{stationary:?}"
                );
            }
        }
        Ok(())
    }

    #[test]
    fn an_omitted_turn_before_move_reads_as_false() -> Result<(), Box<dyn std::error::Error>> {
        use crate::catalog::CatalogFile;
        let text = include_str!("../../../../assets/catalog/units.ron")
            .lines()
            .filter(|line| !line.trim_start().starts_with("turn_before_move:"))
            .collect::<Vec<_>>()
            .join("\n");
        let file: CatalogFile = ron::from_str(&text)?;
        assert!(!file.units.is_empty());
        for unit in &file.units {
            assert!(!unit.turn_before_move, "unit {}", unit.slug);
        }
        Ok(())
    }

    #[test]
    fn a_turret_rate_is_authored_exactly_on_turreted_weapons(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use crate::catalog::CatalogFile;
        let units = include_str!("../../../../assets/catalog/units.ron");
        let cases = [
            (false, 10.0_f32, false),
            (false, 0.0, true),
            (true, 0.0, false),
            (true, 180.5, false),
            (true, 40.32, true),
        ];
        for (has_turret, rate, valid) in cases {
            let mut file: CatalogFile = ron::from_str(units)?;
            let unit = file
                .units
                .iter_mut()
                .find(|unit| unit.weapon.is_some())
                .ok_or("real catalog has no weapon")?;
            let weapon = unit.weapon.as_mut().ok_or("weapon missing")?;
            weapon.has_turret = has_turret;
            weapon.turret_turn_rate_deg_per_tick = rate;
            let result = unit.validate();
            if valid {
                assert!(result.is_ok(), "{has_turret} {rate}: {result:?}");
            } else {
                assert_eq!(
                    rejected_field(&result),
                    Some("weapon.turret_turn_rate_deg_per_tick"),
                    "{has_turret} {rate}"
                );
            }
        }
        Ok(())
    }

    #[test]
    fn b29_the_acquisition_arc_lies_within_the_engaged_arc(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use crate::catalog::CatalogFile;
        let units = include_str!("../../../../assets/catalog/units.ron");
        // (engaged, acquisition, valid): `Arc` ÷ 2 never exceeds `Arc` ÷ 2 + `ArcSlop`.
        let cases = [
            (11.25_f32, 0.0_f32, true),
            (11.25, 11.25, true),
            (360.0, 180.0, true),
            (11.25, 11.3, false),
            (11.25, -1.0, false),
            (11.25, f32::NAN, false),
        ];
        for (engaged, acquisition, valid) in cases {
            let mut file: CatalogFile = ron::from_str(units)?;
            let unit = file
                .units
                .iter_mut()
                .find(|unit| unit.weapon.is_some())
                .ok_or("real catalog has no weapon")?;
            let weapon = unit.weapon.as_mut().ok_or("weapon missing")?;
            weapon.firing_arc_deg = engaged;
            weapon.acquire_arc_deg = acquisition;
            let result = unit.validate();
            if valid {
                assert!(result.is_ok(), "{engaged} {acquisition}: {result:?}");
            } else {
                assert_eq!(
                    rejected_field(&result),
                    Some("weapon.acquire_arc_deg"),
                    "{engaged} {acquisition}"
                );
            }
        }
        Ok(())
    }

    /// Plan `2026-11-23-harvest-occupancy` D-4: the acquire radius is finite and nonnegative,
    /// the acquired kinds are not repeated, and an empty list is a valid worker that never moves
    /// on.
    #[test]
    fn a_harvester_acquires_within_a_finite_radius_and_names_each_kind_once(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use crate::catalog::{CatalogFile, HarvesterSpecDef};
        use sim_types::ResourceKind::{self, Gas, Mineral};
        let units = include_str!("../../../../assets/catalog/units.ron");
        let cases: [(f32, Vec<ResourceKind>, Option<&str>); 7] = [
            (10.0, vec![Mineral], None),
            (0.0, vec![Mineral, Gas], None),
            (10.0, vec![], None),
            (
                -1.0,
                vec![Mineral],
                Some("capabilities.harvester.acquire_radius"),
            ),
            (
                f32::NAN,
                vec![Mineral],
                Some("capabilities.harvester.acquire_radius"),
            ),
            (
                f32::INFINITY,
                vec![],
                Some("capabilities.harvester.acquire_radius"),
            ),
            (
                10.0,
                vec![Gas, Mineral, Gas],
                Some("capabilities.harvester.acquires"),
            ),
        ];
        for (acquire_radius, acquires, rejected) in cases {
            let mut file: CatalogFile = ron::from_str(units)?;
            let unit = file.units.first_mut().ok_or("real catalog has no unit")?;
            let case = format!("{acquire_radius} {acquires:?}");
            unit.capabilities.harvester = Some(HarvesterSpecDef {
                acquire_radius,
                acquires,
            });
            let result = unit.validate();
            match rejected {
                None => assert!(result.is_ok(), "{case}: {result:?}"),
                Some(field) => assert_eq!(rejected_field(&result), Some(field), "{case}"),
            }
        }
        Ok(())
    }

    /// Both acquire fields are required: a harvester row without one fails to load.
    #[test]
    fn a_harvester_row_without_its_acquire_fields_is_refused() {
        for row in ["(acquires: [Mineral])", "(acquire_radius: 10.0)", "()"] {
            let parsed = ron::from_str::<crate::catalog::HarvesterSpecDef>(row);
            assert!(parsed.is_err(), "{row} loaded");
        }
        let parsed = ron::from_str::<crate::catalog::HarvesterSpecDef>(
            "(acquire_radius: 10.0, acquires: [])",
        );
        assert!(parsed.is_ok(), "{parsed:?}");
    }

    #[test]
    fn b41_a_barrier_absorbs_something_for_at_least_a_tick_within_its_cooldown(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use crate::catalog::{BarrierSpecDef, CatalogFile};
        let units = include_str!("../../../../assets/catalog/units.ron");
        let cases = [
            (100.0_f32, 54, 804, None),
            (100.0, 54, 54, None),
            (0.0, 54, 804, Some("capabilities.barrier.absorb_limit")),
            (f32::NAN, 54, 804, Some("capabilities.barrier.absorb_limit")),
            (100.0, 0, 804, Some("capabilities.barrier.duration_ticks")),
            (100.0, 54, 53, Some("capabilities.barrier.cooldown_ticks")),
        ];
        for (absorb_limit, duration_ticks, cooldown_ticks, rejected) in cases {
            let mut file: CatalogFile = ron::from_str(units)?;
            let unit = file.units.first_mut().ok_or("real catalog has no unit")?;
            unit.capabilities.barrier = Some(BarrierSpecDef {
                absorb_limit,
                duration_ticks,
                cooldown_ticks,
                disabled_by_statuses: Vec::new(),
            });
            let result = unit.validate();
            match rejected {
                None => assert!(result.is_ok(), "{absorb_limit}: {result:?}"),
                Some(field) => assert_eq!(rejected_field(&result), Some(field)),
            }
        }
        Ok(())
    }

    #[test]
    fn b43_an_attack_dash_speeds_up_for_at_least_a_tick_and_reaches_somewhere(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use crate::catalog::{AttackDashSpecDef, CatalogFile};
        let units = include_str!("../../../../assets/catalog/units.ron");
        let cases = [
            (2.2_f32, 63, 0.6_f32, 4.0_f32, None),
            (2.2, 63, 0.0, 4.0, None),
            (
                0.0,
                63,
                0.6,
                4.0,
                Some("capabilities.attack_dash.speed_multiplier"),
            ),
            (
                f32::NAN,
                63,
                0.6,
                4.0,
                Some("capabilities.attack_dash.speed_multiplier"),
            ),
            (
                2.2,
                0,
                0.6,
                4.0,
                Some("capabilities.attack_dash.duration_ticks"),
            ),
            (2.2, 63, -0.1, 4.0, Some("capabilities.attack_dash.min_gap")),
            (
                2.2,
                63,
                0.6,
                0.0,
                Some("capabilities.attack_dash.max_distance"),
            ),
        ];
        for (speed_multiplier, duration_ticks, min_gap, max_distance, rejected) in cases {
            let mut file: CatalogFile = ron::from_str(units)?;
            let unit = file.units.first_mut().ok_or("real catalog has no unit")?;
            unit.capabilities.attack_dash = Some(AttackDashSpecDef {
                speed_multiplier,
                duration_ticks,
                cooldown_ticks: 179,
                min_gap,
                max_distance,
            });
            let result = unit.validate();
            match rejected {
                None => assert!(result.is_ok(), "{speed_multiplier}: {result:?}"),
                Some(field) => assert_eq!(rejected_field(&result), Some(field)),
            }
        }
        Ok(())
    }

    #[test]
    fn b4_mode_random_extras_are_nonnegative_and_bounded() -> Result<(), Box<dyn std::error::Error>>
    {
        use crate::catalog::CatalogFile;
        let units = include_str!("../../../../assets/catalog/units.ron");
        for (extra, valid) in [
            (0.0_f32, true),
            (8.9286, true),
            (-0.5, false),
            (f32::NAN, false),
        ] {
            let mut file: CatalogFile = ron::from_str(units)?;
            let unit = file
                .units
                .iter_mut()
                .find(|unit| !unit.modes.is_empty())
                .ok_or("real catalog has no mode")?;
            let name = format!(
                "modes.{}.leave_random_delay_max_ticks",
                unit.modes[0].mode_name
            );
            unit.modes[0].leave_random_delay_max_ticks = extra;
            let result = unit.validate();
            if valid {
                assert!(result.is_ok(), "{extra}: {result:?}");
            } else {
                assert_eq!(rejected_field(&result), Some(name.as_str()), "{extra}");
            }
        }
        Ok(())
    }

    #[test]
    fn b30_turret_idle_rates_are_bounded_and_hull_weapons_hold(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use crate::catalog::{CatalogFile, TurretIdleDef};
        let units = include_str!("../../../../assets/catalog/units.ron");
        let cases = [
            (false, TurretIdleDef::Hold, true),
            (false, TurretIdleDef::FollowMovement(20.16), false),
            (true, TurretIdleDef::Hold, true),
            (true, TurretIdleDef::FollowMovement(20.16), true),
            (true, TurretIdleDef::ResetIfMoving(0.0), false),
            (true, TurretIdleDef::Reset(180.5), false),
            (true, TurretIdleDef::Spin(-2.52), true),
            (true, TurretIdleDef::Spin(0.0), false),
            (true, TurretIdleDef::FollowMovement(-5.0), false),
        ];
        for (has_turret, idle, valid) in cases {
            let mut file: CatalogFile = ron::from_str(units)?;
            let unit = file
                .units
                .iter_mut()
                .find(|unit| unit.weapon.is_some())
                .ok_or("real catalog has no weapon")?;
            let weapon = unit.weapon.as_mut().ok_or("weapon missing")?;
            weapon.has_turret = has_turret;
            weapon.turret_turn_rate_deg_per_tick = if has_turret { 40.32 } else { 0.0 };
            weapon.turret_idle = idle;
            let result = unit.validate();
            if valid {
                assert!(result.is_ok(), "{has_turret} {idle:?}: {result:?}");
            } else {
                assert_eq!(
                    rejected_field(&result),
                    Some("weapon.turret_idle"),
                    "{has_turret} {idle:?}"
                );
            }
        }
        Ok(())
    }

    /// Plan `2026-11-09-client-mode-commands` D-2: a mode toggle switches one of its own
    /// archetype's modes and names its leave command; no other ability names one.
    #[test]
    fn a_mode_toggle_switches_its_own_mode_and_names_its_leave_command(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use crate::catalog::CatalogFile;
        use sim_types::{AbilityEffectSpec, AbilityTargetKind};
        type Edit = fn(&mut sim_types::AbilitySpec);
        let units = include_str!("../../../../assets/catalog/units.ron");
        let shipped: CatalogFile = ron::from_str(units)?;
        let toggles = shipped
            .units
            .iter()
            .filter(|unit| {
                unit.abilities
                    .iter()
                    .any(|a| matches!(a.target_kind, AbilityTargetKind::ToggleMode))
            })
            .count();
        assert!(toggles >= 2, "the shipped catalog has mode toggles");
        for unit in &shipped.units {
            unit.validate()?;
        }
        let cases: [(Edit, Option<&str>); 6] = [
            (|_| {}, None),
            (|a| a.leave_name = None, Some("abilities[0].leave_name")),
            (
                |a| a.leave_name = Some("  ".into()),
                Some("abilities[0].leave_name"),
            ),
            (
                |a| {
                    a.effect = AbilityEffectSpec::SwitchMode {
                        mode_name: "no_such_mode".into(),
                    };
                },
                Some("abilities[0].effect.mode_name"),
            ),
            (
                |a| a.effect = AbilityEffectSpec::Detonate,
                Some("abilities[0].effect"),
            ),
            (
                |a| a.target_kind = AbilityTargetKind::InstantSelf,
                Some("abilities[0].leave_name"),
            ),
        ];
        for (index, (edit, rejected)) in cases.into_iter().enumerate() {
            let mut file: CatalogFile = ron::from_str(units)?;
            let unit = file
                .units
                .iter_mut()
                .find(|unit| {
                    unit.abilities
                        .first()
                        .is_some_and(|a| matches!(a.target_kind, AbilityTargetKind::ToggleMode))
                })
                .ok_or("real catalog has no mode toggle")?;
            edit(&mut unit.abilities[0]);
            let result = unit.validate();
            match rejected {
                None => assert!(result.is_ok(), "case {index}: {result:?}"),
                Some(field) => assert_eq!(rejected_field(&result), Some(field), "case {index}"),
            }
        }
        Ok(())
    }

    #[test]
    fn blank_slugs_are_rejected_without_renaming_valid_identifiers() {
        assert!(validate_slug("").is_err());
        assert!(validate_slug(" \t\n").is_err());
        assert!(validate_slug("Fixture-Identity").is_ok());
    }

    /// B-123 (plan `2026-11-17-effect-snapshot-identity` D-7): a weapon without a projectile
    /// speed is delivered instantly, so it may not author `visual_kind: Projectile`; with a speed
    /// it may. The shipped catalogs load under the rule.
    #[test]
    fn an_instant_weapon_may_not_publish_a_projectile() -> Result<(), Box<dyn std::error::Error>> {
        use crate::catalog::CatalogFile;
        let units = include_str!("../../../../assets/catalog/units.ron");
        let mut file: CatalogFile = ron::from_str(units)?;
        for unit in &file.units {
            unit.validate()?;
        }
        crate::test_support::shipped_catalogs();
        let unit = file
            .units
            .iter_mut()
            .find(|unit| {
                unit.weapon
                    .as_ref()
                    .is_some_and(|weapon| weapon.projectile_speed.is_none())
            })
            .ok_or("the shipped catalog has an instant weapon")?;
        let weapon = unit.weapon.as_mut().ok_or("armed")?;
        weapon.visual_kind = sim_types::WeaponVisualKind::Projectile;
        let field = match unit.validate() {
            Err(crate::error::SimCoreError::CatalogInvalidValue { field, .. }) => Some(field),
            _ => None,
        };
        assert_eq!(field.as_deref(), Some("weapon.visual_kind"));
        let weapon = unit.weapon.as_mut().ok_or("armed")?;
        weapon.projectile_speed = Some(1.0);
        weapon.max_projectile_lifetime_ticks = weapon.max_projectile_lifetime_ticks.max(1);
        unit.validate()?;
        Ok(())
    }

    /// The shipped unit catalog with every authored `terrain_radius` removed and
    /// `terrain_radius: <value>` authored on the first unit whose `mover_type` is `mover`,
    /// inserted before its `collision_radius`. Returns the edited text,
    /// that unit's slug and its authored collision radius; the slug is read from the file, so no
    /// identity is named here (charter §3.3).
    fn units_with_terrain_radius(
        mover: &str,
        value: &str,
    ) -> Result<(String, String, f32), Box<dyn std::error::Error>> {
        let text = include_str!("../../../../assets/catalog/units.ron");
        let mover_line = format!("mover_type: {mover},");
        let mut out = Vec::new();
        let mut slug = None;
        let mut armed = false;
        let mut found = None;
        // Authored terrain radii are dropped first, so each test sees exactly one: its own.
        for line in text
            .lines()
            .filter(|line| !line.trim_start().starts_with("terrain_radius:"))
        {
            let trimmed = line.trim_start();
            if found.is_none() {
                if let Some(rest) = trimmed.strip_prefix("slug: ") {
                    slug = Some(rest.trim_end_matches(',').trim_matches('"').to_owned());
                }
                if trimmed == mover_line {
                    armed = true;
                }
                if armed {
                    if let Some(rest) = trimmed.strip_prefix("collision_radius: ") {
                        let indent = &line[..line.len() - trimmed.len()];
                        out.push(format!("{indent}terrain_radius: Some({value}),"));
                        let radius: f32 = rest.trim_end_matches(',').parse()?;
                        found = Some((slug.clone().ok_or("no slug before the radius")?, radius));
                    }
                }
            }
            out.push(line.to_owned());
        }
        let (slug, radius) = found.ok_or("no unit of that mover type")?;
        Ok((out.join("\n"), slug, radius))
    }

    fn load_units(text: &str) -> crate::error::SimResult<crate::catalog::UnitCatalog> {
        let factions = crate::test_support::shipped_factions();
        crate::catalog::UnitCatalog::from_ron_str(&factions, text)
    }

    /// The field a catalog load refused, or the whole outcome as text when it was not a field
    /// refusal (a load that succeeded, or another error), so the assertion shows it.
    fn rejected_load_field(result: crate::error::SimResult<crate::catalog::UnitCatalog>) -> String {
        match result {
            Err(crate::error::SimCoreError::CatalogInvalidValue { field, .. }) => field,
            Err(other) => format!("other error: {other}"),
            Ok(_) => "loaded".to_owned(),
        }
    }

    #[test]
    fn a_terrain_radius_is_read_and_defaults_to_the_collision_radius(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use sim_types::SimScalar;
        let (text, slug, radius) = units_with_terrain_radius("Ground", "0.3125")?;
        assert!(
            radius > 0.3125,
            "{slug} must be larger than the authored value"
        );
        let catalog = load_units(&text)?;
        let mut others = 0;
        for unit in catalog.archetypes() {
            if unit.slug == slug {
                assert_eq!(
                    unit.default_locomotion.terrain_radius,
                    SimScalar::from_f32_lossy(0.3125)
                );
                assert_eq!(unit.collision_radius, SimScalar::from_f32_lossy(radius));
            } else {
                // Every other authored value was removed, so every other unit reads its
                // collision radius.
                assert_eq!(
                    unit.default_locomotion.terrain_radius, unit.collision_radius,
                    "{}",
                    unit.slug
                );
                others += 1;
            }
        }
        assert!(others > 0);
        Ok(())
    }

    /// Plan `2026-12-19-lateral-acceleration-and-separation` T-1: the shipped lateral rates load,
    /// a row without one reads unbounded, and a zero, negative or non-finite rate is refused.
    #[test]
    fn a_lateral_acceleration_is_read_and_must_be_positive(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use sim_types::SimScalar;
        let text = include_str!("../../../../assets/catalog/units.ron");
        let shipped = load_units(text)?;
        let bounded = shipped
            .archetypes()
            .filter(|u| u.default_locomotion.lateral_acceleration.is_some())
            .count();
        assert!(bounded > 0, "the shipped catalog sets lateral rates");
        assert!(shipped
            .archetypes()
            .filter_map(|u| u.default_locomotion.lateral_acceleration)
            .all(|rate| rate > SimScalar::ZERO));
        let first = text
            .lines()
            .find(|l| l.trim_start().starts_with("lateral_acceleration: Some("))
            .ok_or("a shipped lateral rate")?;
        let without = text.replacen(first, "", 1);
        let loaded = load_units(&without)?;
        let unbounded = loaded
            .archetypes()
            .filter(|u| u.default_locomotion.lateral_acceleration.is_none())
            .count();
        let shipped_unbounded = shipped.archetypes().count() - bounded;
        assert_eq!(
            unbounded,
            shipped_unbounded + 1,
            "omitted reads as unbounded"
        );
        let indent = &first[..first.len() - first.trim_start().len()];
        for value in ["0.0", "-0.1", "NaN", "inf", "1e-30"] {
            let edited = text.replacen(
                first,
                &format!("{indent}lateral_acceleration: Some({value}),"),
                1,
            );
            assert_eq!(
                rejected_load_field(load_units(&edited)),
                "lateral_acceleration",
                "{value}"
            );
        }
        Ok(())
    }

    #[test]
    fn a_terrain_radius_must_be_positive_and_finite() -> Result<(), Box<dyn std::error::Error>> {
        for value in ["0.0", "-0.1", "NaN", "inf", "1e-30"] {
            let (text, _, _) = units_with_terrain_radius("Ground", value)?;
            assert_eq!(
                rejected_load_field(load_units(&text)),
                "terrain_radius",
                "{value}"
            );
        }
        Ok(())
    }

    #[test]
    fn a_terrain_radius_must_be_smaller_than_the_collision_radius(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let (_, _, radius) = units_with_terrain_radius("Ground", "0.1")?;
        for value in [radius, radius + 0.25] {
            let (text, _, _) = units_with_terrain_radius("Ground", &format!("{value}"))?;
            assert_eq!(
                rejected_load_field(load_units(&text)),
                "terrain_radius",
                "{value}"
            );
        }
        // Just below the collision radius (one sixteenth less) is accepted.
        let (text, _, _) = units_with_terrain_radius("Ground", &format!("{}", radius - 0.0625))?;
        assert!(load_units(&text).is_ok());
        Ok(())
    }

    #[test]
    fn an_air_unit_may_not_have_a_terrain_radius() -> Result<(), Box<dyn std::error::Error>> {
        let (_, _, radius) = units_with_terrain_radius("Air", "0.1")?;
        let (text, _, _) = units_with_terrain_radius("Air", &format!("{}", radius / 2.0))?;
        assert_eq!(rejected_load_field(load_units(&text)), "terrain_radius");
        Ok(())
    }
}

/// Structure radius rules (plan `2026-11-18-structure-radius` D-1, D-2, D-5): the authored
/// `radius` is the structure's collision radius, required, finite and positive, a multiple of
/// 1/16, and at least half the footprint's smaller side; the terrain radius is that half.
#[cfg(test)]
mod structure_radius_tests {
    use sim_types::SimScalar;

    /// The shipped structure catalog with every authored `radius` removed and `radius:`
    /// authored after the footprint of every structure: `value` on the first structure whose
    /// footprint is `width` cells wide (none when `value` is `None`), half the footprint's
    /// smaller side on every other. Returns the edited text and that structure's slug; the slug
    /// is read from the file, so no identity is named here (charter §3.3).
    fn structures_with_radius(
        width: u32,
        value: Option<&str>,
    ) -> Result<(String, String), Box<dyn std::error::Error>> {
        let text = include_str!("../../../../assets/catalog/structures.ron");
        let mut out = Vec::new();
        let mut slug = None;
        let mut chosen = None;
        for line in text
            .lines()
            .filter(|line| !line.trim_start().starts_with("radius:"))
        {
            out.push(line.to_owned());
            let trimmed = line.trim_start();
            if let Some(rest) = trimmed.strip_prefix("slug: ") {
                slug = Some(rest.trim_end_matches(',').trim_matches('"').to_owned());
            }
            let Some(rest) = trimmed.strip_prefix("footprint: (") else {
                continue;
            };
            let (w, _) = rest
                .trim_end_matches("),")
                .split_once(',')
                .ok_or("a footprint is a pair")?;
            let w: u32 = w.trim().parse()?;
            let indent = &line[..line.len() - trimmed.len()];
            if chosen.is_none() && w == width {
                chosen = Some(slug.clone().ok_or("no slug before the footprint")?);
                if let Some(value) = value {
                    out.push(format!("{indent}radius: {value},"));
                }
            } else {
                // Every other row keeps its shipped radius, which covers its shape.
                out.push(shipped_radius_after(text, &out)?);
            }
        }
        let slug = chosen.ok_or("no structure of that footprint width")?;
        Ok((out.join("\n"), slug))
    }

    fn load(structures: &str) -> crate::error::SimResult<crate::catalog::UnitCatalog> {
        crate::catalog::UnitCatalog::from_ron_str_bundle(
            &crate::test_support::shipped_factions(),
            include_str!("../../../../assets/catalog/units.ron"),
            structures,
        )
    }

    /// The field a catalog load refused, or the whole outcome as text when it was not a field
    /// refusal (a load that succeeded, or another error), so the assertion shows it.
    fn rejected_field(result: crate::error::SimResult<crate::catalog::UnitCatalog>) -> String {
        match result {
            Err(crate::error::SimCoreError::CatalogInvalidValue { field, .. }) => field,
            Err(other) => format!("other error: {other}"),
            Ok(_) => "loaded".to_owned(),
        }
    }

    fn archetype<'a>(
        catalog: &'a crate::catalog::UnitCatalog,
        slug: &str,
    ) -> Result<&'a crate::catalog::UnitArchetype, Box<dyn std::error::Error>> {
        Ok(catalog
            .archetypes()
            .find(|archetype| archetype.slug == slug)
            .ok_or("the edited structure is in the catalog")?)
    }

    #[test]
    fn a_structure_radius_is_read_into_the_collision_radius(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let (text, slug) = structures_with_radius(3, Some("1.8125"))?;
        let catalog = load(&text)?;
        let structure = archetype(&catalog, &slug)?;
        assert_eq!(structure.collision_radius, SimScalar::from_num(1.8125));
        assert_eq!(structure.separation_radius, SimScalar::from_num(1.8125));
        Ok(())
    }

    /// A structure's terrain radius is its shape's smaller half-extent (plan
    /// `2026-11-18-contour-footprints` WP6; half its footprint's smaller side for a full box, as
    /// plan `2026-11-18-structure-radius` D-5 set it).
    #[test]
    fn a_structures_terrain_radius_is_its_shapes_smaller_half_extent(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let (text, slug) = structures_with_radius(5, Some("2.75"))?;
        let catalog = load(&text)?;
        let structure = archetype(&catalog, &slug)?;
        assert_eq!(structure.collision_radius, SimScalar::from_num(2.75));
        assert_eq!(
            structure.default_locomotion.terrain_radius,
            SimScalar::from_num(2.5)
        );
        Ok(())
    }

    #[test]
    fn a_structure_radius_is_required() -> Result<(), Box<dyn std::error::Error>> {
        let (text, slug) = structures_with_radius(3, None)?;
        let result = load(&text);
        assert!(
            matches!(
                &result,
                Err(crate::error::SimCoreError::RonDeserializationError(message))
                    if message.contains("radius")
            ),
            "{slug} without `radius` must fail to parse, naming the field, got {result:?}"
        );
        Ok(())
    }

    #[test]
    fn a_structure_radius_must_be_positive_and_finite() -> Result<(), Box<dyn std::error::Error>> {
        for value in ["0.0", "-0.5", "NaN", "inf"] {
            let (text, _) = structures_with_radius(3, Some(value))?;
            assert_eq!(rejected_field(load(&text)), "radius", "{value}");
        }
        Ok(())
    }

    #[test]
    fn a_structure_radius_must_be_a_multiple_of_a_sixteenth(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let (text, _) = structures_with_radius(3, Some("1.8"))?;
        assert_eq!(rejected_field(load(&text)), "radius");
        let (text, _) = structures_with_radius(3, Some("1.8125"))?;
        assert_eq!(rejected_field(load(&text)), "loaded");
        Ok(())
    }

    /// The shipped structures with the radius of the first structure whose footprint is `width`
    /// cells wide and whose shape has chamfer `chamfer` set to `value`; every other row as
    /// shipped. Returns the edited text and that structure's slug, read from the file (charter
    /// §3.3).
    fn structures_with_one_radius(
        width: u32,
        chamfer: &str,
        value: &str,
    ) -> Result<(String, String), Box<dyn std::error::Error>> {
        let text = include_str!("../../../../assets/catalog/structures.ron");
        let mut out = Vec::new();
        let mut slug = None;
        let mut chosen: Option<String> = None;
        let mut wide = false;
        let mut edited = false;
        for line in text.lines() {
            let trimmed = line.trim_start();
            if let Some(rest) = trimmed.strip_prefix("slug: ") {
                slug = Some(rest.trim_end_matches(',').trim_matches('"').to_owned());
            }
            if let Some(rest) = trimmed.strip_prefix("footprint: (") {
                let (w, _) = rest
                    .trim_end_matches("),")
                    .split_once(',')
                    .ok_or("a footprint is a pair")?;
                wide = w.trim().parse::<u32>()? == width;
            }
            if chosen.is_none()
                && wide
                && trimmed.starts_with("footprint_shape:")
                && trimmed.contains(&format!("chamfer: {chamfer})"))
            {
                chosen = Some(slug.clone().ok_or("no slug before the footprint")?);
            }
            if chosen.is_some() && !edited && trimmed.starts_with("radius:") {
                let indent = &line[..line.len() - trimmed.len()];
                out.push(format!("{indent}radius: {value},"));
                edited = true;
                continue;
            }
            out.push(line.to_owned());
        }
        let slug = chosen.ok_or("no structure of that footprint width")?;
        Ok((out.join("\n"), slug))
    }

    /// Plan `2026-11-18-contour-footprints` D-10: a structure radius must cover its footprint
    /// shape, `radius² ≥ max(hw² + (hh − c)², (hw − c)² + hh²)`, so a unit touching any point of
    /// the shape is within its reach; this replaces the floor at half the footprint.
    #[test]
    fn a_structure_radius_must_cover_its_shape() -> Result<(), Box<dyn std::error::Error>> {
        // The one-cell footprint, a full 1×1 box: bound √0.5 ≈ 0.7071.
        let (text, _) = structures_with_one_radius(1, "0.0", "0.75")?;
        assert_eq!(rejected_field(load(&text)), "loaded");
        let (text, _) = structures_with_one_radius(1, "0.0", "0.6875")?;
        assert_eq!(rejected_field(load(&text)), "radius");
        // A 3×3 contour cut by 0.5: bound √3.25 ≈ 1.803.
        let (text, _) = structures_with_one_radius(3, "0.5", "1.8125")?;
        assert_eq!(rejected_field(load(&text)), "loaded");
        let (text, _) = structures_with_one_radius(3, "0.5", "1.75")?;
        assert_eq!(rejected_field(load(&text)), "radius");
        Ok(())
    }

    /// The shipped line starting with `prefix` that follows the `out.len()`-th kept line of
    /// `text` (the line the filtering helpers removed there), indent included.
    fn shipped_line_after(
        text: &str,
        out: &[String],
        prefix: &str,
    ) -> Result<String, Box<dyn std::error::Error>> {
        let last = out.last().ok_or("a kept line")?;
        let slug = out
            .iter()
            .rev()
            .find_map(|line| line.trim().strip_prefix("slug: "))
            .ok_or("a slug before the footprint")?;
        let mut in_block = false;
        let mut after_footprint = false;
        for line in text.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("slug: ") {
                in_block = rest == slug;
            }
            if in_block && line == last {
                after_footprint = true;
                continue;
            }
            if after_footprint && trimmed.starts_with(prefix) {
                return Ok(line.to_owned());
            }
        }
        Err(format!("no shipped `{prefix}` after the footprint of {slug}").into())
    }

    fn shipped_radius_after(
        text: &str,
        out: &[String],
    ) -> Result<String, Box<dyn std::error::Error>> {
        shipped_line_after(text, out, "radius:")
    }

    /// The shipped structures with `footprint_shape` removed from every structure whose footprint
    /// is `width` cells wide but the first, which gets `value` (or none), and every other set to
    /// the full box of its cells. Returns the edited text and the first structure's slug, read
    /// from the file (charter §3.3).
    fn structures_with_shape(
        width: u32,
        value: Option<&str>,
    ) -> Result<(String, String), Box<dyn std::error::Error>> {
        let text = include_str!("../../../../assets/catalog/structures.ron");
        let mut out = Vec::new();
        let mut slug = None;
        let mut chosen = None;
        for line in text
            .lines()
            .filter(|line| !line.trim_start().starts_with("footprint_shape:"))
        {
            out.push(line.to_owned());
            let trimmed = line.trim_start();
            if let Some(rest) = trimmed.strip_prefix("slug: ") {
                slug = Some(rest.trim_end_matches(',').trim_matches('"').to_owned());
            }
            let Some(rest) = trimmed.strip_prefix("footprint: (") else {
                continue;
            };
            let (w, _) = rest
                .trim_end_matches("),")
                .split_once(',')
                .ok_or("a footprint is a pair")?;
            let w: u32 = w.trim().parse()?;
            let indent = &line[..line.len() - trimmed.len()];
            if chosen.is_none() && w == width {
                chosen = Some(slug.clone().ok_or("no slug before the footprint")?);
                if let Some(value) = value {
                    out.push(format!("{indent}footprint_shape: {value},"));
                }
            } else {
                // Every other row keeps its shipped shape, which its radius covers.
                out.push(shipped_line_after(text, &out, "footprint_shape:")?);
            }
        }
        let slug = chosen.ok_or("no structure of that footprint width")?;
        Ok((out.join("\n"), slug))
    }

    #[test]
    fn a_footprint_shape_is_required() -> Result<(), Box<dyn std::error::Error>> {
        let (text, slug) = structures_with_shape(3, None)?;
        let result = load(&text);
        assert!(
            matches!(
                &result,
                Err(crate::error::SimCoreError::RonDeserializationError(message))
                    if message.contains("footprint_shape")
            ),
            "{slug} without `footprint_shape` must fail to parse, naming the field, got {result:?}"
        );
        Ok(())
    }

    #[test]
    fn a_footprint_shape_must_be_on_the_quarter_lattice() -> Result<(), Box<dyn std::error::Error>>
    {
        for value in [
            "(half_width: 1.5, half_height: 1.5, chamfer: 0.3)",
            "(half_width: 1.4, half_height: 1.5, chamfer: 0.5)",
            "(half_width: 1.5, half_height: NaN, chamfer: 0.5)",
        ] {
            let (text, _) = structures_with_shape(3, Some(value))?;
            assert_eq!(rejected_field(load(&text)), "footprint_shape", "{value}");
        }
        let (text, _) = structures_with_shape(
            3,
            Some("(half_width: 1.5, half_height: 1.5, chamfer: 0.75)"),
        )?;
        assert_eq!(rejected_field(load(&text)), "loaded");
        Ok(())
    }

    #[test]
    fn a_footprint_shape_must_lie_in_its_cells() -> Result<(), Box<dyn std::error::Error>> {
        for value in [
            "(half_width: 1.25, half_height: 1.0, chamfer: 0.0)",
            "(half_width: 1.0, half_height: 0.0, chamfer: 0.0)",
            "(half_width: -1.0, half_height: 1.0, chamfer: 0.0)",
        ] {
            let (text, _) = structures_with_shape(2, Some(value))?;
            assert_eq!(rejected_field(load(&text)), "footprint_shape", "{value}");
        }
        let (text, _) = structures_with_shape(
            2,
            Some("(half_width: 0.5, half_height: 0.5, chamfer: 0.25)"),
        )?;
        assert_eq!(rejected_field(load(&text)), "loaded");
        Ok(())
    }

    #[test]
    fn a_chamfer_must_leave_every_face() -> Result<(), Box<dyn std::error::Error>> {
        for value in [
            "(half_width: 1.0, half_height: 1.0, chamfer: 1.0)",
            "(half_width: 1.0, half_height: 1.0, chamfer: -0.25)",
        ] {
            let (text, _) = structures_with_shape(2, Some(value))?;
            assert_eq!(rejected_field(load(&text)), "footprint_shape", "{value}");
        }
        let (text, _) = structures_with_shape(
            2,
            Some("(half_width: 1.0, half_height: 1.0, chamfer: 0.75)"),
        )?;
        assert_eq!(rejected_field(load(&text)), "loaded");
        Ok(())
    }

    #[test]
    fn a_footprint_shape_is_read_into_the_dome() -> Result<(), Box<dyn std::error::Error>> {
        let (text, slug) = structures_with_shape(
            3,
            Some("(half_width: 1.5, half_height: 1.5, chamfer: 0.75)"),
        )?;
        let catalog = load(&text)?;
        let structure = archetype(&catalog, &slug)?;
        assert_eq!(
            structure.shape,
            sim_types::ShapeKind::BuildingDome {
                footprint_w: 3,
                footprint_h: 3,
                shape: sim_types::FootprintShape::Box {
                    half_width_q: 6,
                    half_height_q: 6,
                    chamfer_q: 3,
                },
            }
        );
        Ok(())
    }
}

/// Plan `2026-11-19-footprint-flags` WP1: the authored placement flags and resource rings.
#[cfg(test)]
mod placement_flag_tests {
    use crate::catalog::PlacementRules;
    use crate::error::SimCoreError;
    use sim_types::{PlacementFlag, PlacementFlags, ResourceKind, SimScalar};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    const STRUCTURES: &str = include_str!("../../../../assets/catalog/structures.ron");
    const RULES: &str = include_str!("../../../../assets/catalog/placement_rules.ron");

    fn load(structures: &str) -> crate::error::SimResult<crate::catalog::UnitCatalog> {
        crate::catalog::UnitCatalog::from_ron_str_bundle(
            &crate::test_support::shipped_factions(),
            include_str!("../../../../assets/catalog/units.ron"),
            structures,
        )
    }

    /// The shipped structures with the first row's `placement_excludes` line replaced by
    /// `line` (or removed), and that row's slug.
    fn first_row_with(line: Option<&str>) -> Result<(String, String), Box<dyn std::error::Error>> {
        first_row_field("placement_excludes:", line)
    }

    /// The shipped structures with the first row's line starting with `field` replaced by
    /// `line` (or removed), and that row's slug.
    fn first_row_field(
        field: &str,
        line: Option<&str>,
    ) -> Result<(String, String), Box<dyn std::error::Error>> {
        let mut out = Vec::new();
        let mut slug = None;
        let mut edited = false;
        for text in STRUCTURES.lines() {
            let trimmed = text.trim_start();
            if slug.is_none() {
                slug = trimmed
                    .strip_prefix("slug: ")
                    .map(|rest| rest.trim_end_matches(',').trim_matches('"').to_owned());
            }
            if !edited && trimmed.starts_with(field) {
                edited = true;
                if let Some(line) = line {
                    let indent = &text[..text.len() - trimmed.len()];
                    out.push(format!("{indent}{line}"));
                }
                continue;
            }
            out.push(text.to_owned());
        }
        Ok((out.join("\n"), slug.ok_or("a slug")?))
    }

    /// A full box on a one-cell row: the shape `rules_with` gives a ring that names none.
    const ONE_CELL_SHAPE: &str =
        "shape: Box(half_width: 0.5, half_height: 0.5, chamfer: 0.0), remove_when_empty: false";

    /// A valid harvest (plan `2026-11-22-harvest-timing` D-2): what `rules_with` gives a ring
    /// that names none.
    const A_HARVEST: &str =
        "harvest_time_ticks: 50, harvest_amount: 5, return_delay_ticks: 0, handoff_ticks: 0";

    /// The shipped rules with the row of `kind` replaced by `ring` (the text inside its
    /// parentheses after `kind: …,`); a ring that names no shape gets [`ONE_CELL_SHAPE`], and one
    /// that names no harvest [`A_HARVEST`].
    fn rules_with(kind: &str, ring: &str) -> Result<String, Box<dyn std::error::Error>> {
        let start = RULES
            .find(&format!("(kind: {kind},"))
            .ok_or("the shipped row of that kind")?;
        let removal = start
            + RULES[start..]
                .find("remove_when_empty: ")
                .ok_or("the row's removal flag")?;
        let end = removal + RULES[removal..].find("),").ok_or("the row's end")? + "),".len();
        let ring = if ring.contains("shape:") {
            ring.to_owned()
        } else {
            format!("{ring}, {ONE_CELL_SHAPE}")
        };
        let ring = if ring.contains("harvest_time_ticks:") {
            ring
        } else {
            format!("{ring}, {A_HARVEST}")
        };
        Ok(format!(
            "{}(kind: {kind}, {ring}),{}",
            &RULES[..start],
            &RULES[end..]
        ))
    }

    fn refused_field(result: crate::error::SimResult<PlacementRules>) -> String {
        match result {
            Err(SimCoreError::CatalogInvalidValue { field, .. }) => field,
            Err(other) => format!("other error: {other}"),
            Ok(_) => "loaded".to_owned(),
        }
    }

    #[test]
    fn placement_excludes_is_required() -> TestResult {
        let (text, slug) = first_row_with(None)?;
        let result = load(&text);
        assert!(
            matches!(
                &result,
                Err(SimCoreError::RonDeserializationError(message))
                    if message.contains("placement_excludes")
            ),
            "{slug} without `placement_excludes` must fail to parse, naming the field, got {result:?}"
        );
        Ok(())
    }

    #[test]
    fn an_unknown_flag_is_refused() -> TestResult {
        for name in ["DropOff", "Masked", "NoBuild", "NoCreep"] {
            let (text, _) = first_row_with(Some(&format!("placement_excludes: [{name}],")))?;
            let result = load(&text);
            assert!(
                matches!(
                    &result,
                    Err(SimCoreError::RonDeserializationError(message)) if message.contains(name)
                ),
                "{name} must be refused as an unknown flag, got {result:?}"
            );
            let rules = rules_with(
                "Mineral",
                &format!(r#"applies: [{name}], anchor: (0, 0), rows: ["x"]"#),
            )?;
            assert!(
                matches!(
                    PlacementRules::from_ron_str(&rules),
                    Err(SimCoreError::RonDeserializationError(_))
                ),
                "{name} applied by a resource"
            );
        }
        Ok(())
    }

    #[test]
    fn duplicate_flags_are_refused() -> TestResult {
        let (text, slug) = first_row_with(Some("placement_excludes: [Fogged, Fogged],"))?;
        assert!(
            matches!(
                load(&text),
                Err(SimCoreError::CatalogInvalidValue { definition, field, .. })
                    if definition == slug && field == "placement_excludes"
            ),
            "{slug}"
        );
        let (text, _) = first_row_with(Some("placement_excludes: [Fogged, NearResources],"))?;
        let catalog = load(&text)?;
        assert!(catalog.archetypes().any(|arch| arch.placement_excludes
            == PlacementFlags::NEAR_RESOURCES | PlacementFlags::FOGGED));
        let rules = rules_with(
            "Gas",
            r#"applies: [NearResources, NearResources], anchor: (0, 0), rows: ["x"]"#,
        )?;
        assert_eq!(
            refused_field(PlacementRules::from_ron_str(&rules)),
            "applies"
        );
        Ok(())
    }

    #[test]
    fn fogged_and_creep_are_never_applied() -> TestResult {
        for applies in [
            "[Fogged]",
            "[NearResources, Fogged]",
            "[Creep]",
            "[NearResources, Creep]",
        ] {
            let rules = rules_with(
                "Mineral",
                &format!(r#"applies: {applies}, anchor: (0, 0), rows: ["x"]"#),
            )?;
            assert_eq!(
                refused_field(PlacementRules::from_ron_str(&rules)),
                "applies",
                "{applies}"
            );
        }
        Ok(())
    }

    /// Plan `2026-12-02-creep` D-6: `placement_requires` is required on every structure row,
    /// names a flag once, never one the row excludes and none but `Creep`; `[Creep]` loads.
    #[test]
    fn placement_requires_is_required_and_checked() -> TestResult {
        let (text, slug) = first_row_field("placement_requires:", None)?;
        assert!(
            matches!(
                &load(&text),
                Err(SimCoreError::RonDeserializationError(message))
                    if message.contains("placement_requires")
            ),
            "{slug} without `placement_requires` must fail to parse"
        );
        for line in [
            "placement_requires: [Creep, Creep],",
            "placement_requires: [Fogged],",
            "placement_requires: [NearResources],",
        ] {
            let (text, slug) = first_row_field("placement_requires:", Some(line))?;
            assert!(
                matches!(
                    load(&text),
                    Err(SimCoreError::CatalogInvalidValue { definition, field, .. })
                        if definition == slug && field == "placement_requires"
                ),
                "{line}"
            );
        }
        // The first row (a town hall analogue of a faction that refuses creep) excludes
        // `Creep`: requiring it too is refused.
        let (both, slug) =
            first_row_field("placement_requires:", Some("placement_requires: [Creep],"))?;
        assert!(matches!(
            load(&both),
            Err(SimCoreError::CatalogInvalidValue { field, .. }) if field == "placement_requires"
        ));
        let text = both.replacen(
            "placement_excludes: [NearResources, Creep],",
            "placement_excludes: [NearResources],",
            1,
        );
        assert_ne!(text, both, "the first row excludes NearResources and Creep");
        let catalog = load(&text)?;
        let arch = catalog.get_by_slug(&slug).ok_or("the edited row")?;
        assert_eq!(arch.placement_requires, PlacementFlags::CREEP);
        assert_eq!(arch.placement_excludes, PlacementFlags::NEAR_RESOURCES);
        Ok(())
    }

    /// Plan `2026-12-02-creep` D-9: an off-creep damage must hit for a positive amount at most
    /// once a tick; a valid one loads onto the archetype's capabilities.
    #[test]
    fn off_creep_damage_is_checked() -> TestResult {
        let with = |damage: &str| {
            first_row_field(
                "placement_requires:",
                Some(&format!(
                    "placement_requires: [], off_creep_damage: Some({damage}),"
                )),
            )
        };
        for damage in [
            "(amount: 0.0, period_ticks: 5.95)",
            "(amount: 1.0, period_ticks: 0.5)",
        ] {
            let (text, slug) = with(damage)?;
            assert!(
                matches!(
                    load(&text),
                    Err(SimCoreError::CatalogInvalidValue { definition, field, .. })
                        if definition == slug && field == "off_creep_damage"
                ),
                "{damage}"
            );
        }
        let (text, slug) = with("(amount: 1.0, period_ticks: 5.95)")?;
        let catalog = load(&text)?;
        let damage = catalog
            .get_by_slug(&slug)
            .and_then(|arch| arch.capabilities.off_creep_damage)
            .ok_or("the loaded damage")?;
        assert_eq!(damage.amount, SimScalar::ONE);
        assert!(damage.period_ticks > SimScalar::from_i32(5));
        assert!(damage.period_ticks < SimScalar::from_i32(6));
        Ok(())
    }

    #[test]
    fn resource_reach_rows_are_validated() -> TestResult {
        let cases = [
            (
                r#"applies: [NearResources], anchor: (0, 0), rows: ["xx", "x"]"#,
                "rows",
            ),
            (
                r#"applies: [NearResources], anchor: (0, 0), rows: ["xq"]"#,
                "rows",
            ),
            ("applies: [NearResources], anchor: (0, 0), rows: []", "rows"),
            (
                r#"applies: [NearResources], anchor: (0, 0), rows: [""]"#,
                "rows",
            ),
            (
                r#"applies: [NearResources], anchor: (0, 0), rows: ["xxxxxxxxxxxxxxxx"]"#,
                "rows",
            ),
            (
                r#"applies: [NearResources], anchor: (2, 0), rows: ["xx"]"#,
                "anchor",
            ),
            (
                r#"applies: [NearResources], anchor: (0, 1), rows: ["xx"]"#,
                "anchor",
            ),
            (
                r#"applies: [NearResources], anchor: (1, 0), rows: ["x."]"#,
                "anchor",
            ),
            (r#"applies: [], anchor: (0, 0), rows: ["x"]"#, "applies"),
            (
                r#"applies: [NearResources], anchor: (0, 0), rows: ["x"]"#,
                "loaded",
            ),
        ];
        for (ring, field) in cases {
            let rules = rules_with("Mineral", ring)?;
            assert_eq!(
                refused_field(PlacementRules::from_ron_str(&rules)),
                field,
                "{ring}"
            );
        }
        let tall = format!(
            "applies: [NearResources], anchor: (0, 0), rows: [{}]",
            vec!["\"x\""; 16].join(", ")
        );
        assert_eq!(
            refused_field(PlacementRules::from_ron_str(&rules_with("Mineral", &tall)?)),
            "rows"
        );
        // A kind twice: the gas ring renamed to the mineral kind.
        let twice = RULES.replace("(kind: Gas,", "(kind: Mineral,");
        assert_eq!(refused_field(PlacementRules::from_ron_str(&twice)), "kind");
        Ok(())
    }

    // ---- Plan `2026-11-20-resource-footprints` WP2: the footprint rows (D-1). ----

    #[test]
    fn a_resource_row_needs_own_cells() -> TestResult {
        // A ring of `o` cells only, the anchor on one of them.
        let rules = rules_with(
            "Mineral",
            r#"applies: [NearResources], anchor: (0, 0), rows: ["oo", "oo"]"#,
        )?;
        assert_eq!(refused_field(PlacementRules::from_ron_str(&rules)), "rows");
        Ok(())
    }

    #[test]
    fn own_cells_must_be_one_rectangle_with_the_anchor() -> TestResult {
        let cases = [
            // Two separate own cells.
            (r#"anchor: (0, 0), rows: ["xox"]"#, "rows"),
            // An L of three.
            (r#"anchor: (0, 0), rows: ["xx", "xo"]"#, "rows"),
            // Five wide.
            (r#"anchor: (0, 0), rows: ["xxxxx"]"#, "rows"),
            // The anchor on a ring cell.
            (r#"anchor: (1, 0), rows: ["xo"]"#, "anchor"),
            // A 4 × 4 with the anchor inside it, and a 2 × 1 anchored on its east cell.
            (
                r#"anchor: (2, 1), rows: ["xxxx", "xxxx", "xxxx", "xxxx"]"#,
                "loaded",
            ),
            (r#"anchor: (1, 0), rows: ["xx"]"#, "loaded"),
        ];
        for (ring, field) in cases {
            let rules = rules_with("Mineral", &format!("applies: [NearResources], {ring}"))?;
            assert_eq!(
                refused_field(PlacementRules::from_ron_str(&rules)),
                field,
                "{ring}"
            );
        }
        // The loaded footprint is the rectangle from the anchor.
        let rules = PlacementRules::from_ron_str(&rules_with(
            "Mineral",
            r#"applies: [NearResources], anchor: (1, 0), rows: ["xx"],
               shape: Box(half_width: 1.0, half_height: 0.5, chamfer: 0.0),
               remove_when_empty: true"#,
        )?)?;
        let footprint = rules
            .resource_footprints()
            .get(ResourceKind::Mineral)
            .ok_or("a mineral footprint")?;
        assert_eq!(footprint.cells, (-1, 0, 2, 1));
        Ok(())
    }

    #[test]
    fn a_resource_shape_must_lie_in_its_cells() -> TestResult {
        let row = |shape: &str| {
            format!(
                r#"applies: [NearResources], anchor: (0, 0), rows: ["xx"], shape: {shape},
                   remove_when_empty: true"#
            )
        };
        let cases = [
            (
                "Box(half_width: 1.25, half_height: 0.5, chamfer: 0.0)",
                "shape",
            ),
            (
                "Box(half_width: 1.0, half_height: 0.75, chamfer: 0.0)",
                "shape",
            ),
            (
                "Box(half_width: 0.0, half_height: 0.5, chamfer: 0.0)",
                "shape",
            ),
            (
                "Box(half_width: 1.0, half_height: 0.5, chamfer: 0.5)",
                "shape",
            ),
            (
                "Box(half_width: 0.9, half_height: 0.5, chamfer: 0.0)",
                "shape",
            ),
            (
                "Box(half_width: 1.0, half_height: 0.5, chamfer: 0.25)",
                "loaded",
            ),
            ("Outline([(-1.0, -0.5), (1.0, -0.5), (1.0, 0.75)])", "shape"),
            ("Outline([(-1.0, -0.5), (1.0, -0.5)])", "shape"),
            (
                "Outline([(-1.0, -0.5), (0.5, -0.5), (-0.125, 0.25)])",
                "shape",
            ),
            ("Outline([(-1.0, -0.5), (0.0, -0.5), (0.0, 0.5)])", "loaded"),
        ];
        for (shape, field) in cases {
            let rules = rules_with("Mineral", &row(shape))?;
            assert_eq!(
                refused_field(PlacementRules::from_ron_str(&rules)),
                field,
                "{shape}"
            );
        }
        Ok(())
    }

    #[test]
    fn an_outline_edge_must_be_axis_or_diagonal() -> TestResult {
        let row = |outline: &str| {
            format!(
                r#"applies: [NearResources], anchor: (1, 1), rows: ["xxx", "xxx", "xxx"],
                   shape: Outline([{outline}]), remove_when_empty: false"#
            )
        };
        let cases = [
            // An edge of slope 2.
            ("(-1.0, -1.0), (1.0, -1.0), (0.0, 1.0)", "shape"),
            // Two edges crossing.
            (
                "(-1.0, -1.0), (1.0, 1.0), (1.0, -1.0), (-1.0, 1.0)",
                "shape",
            ),
            // Seventeen vertices.
            (
                "(-1.0, -1.0), (-0.75, -1.0), (-0.5, -1.0), (-0.25, -1.0), (0.0, -1.0), \
                 (0.25, -1.0), (0.5, -1.0), (0.75, -1.0), (1.0, -1.0), (1.0, -0.5), (1.0, 0.0), \
                 (1.0, 0.5), (1.0, 1.0), (0.5, 1.0), (0.0, 1.0), (-0.5, 1.0), (-1.0, 1.0)",
                "shape",
            ),
            // The diagonals and axes of a chamfered square.
            (
                "(-0.5, -1.0), (0.5, -1.0), (1.0, -0.5), (1.0, 0.5), (0.5, 1.0), (-0.5, 1.0), \
                 (-1.0, 0.5), (-1.0, -0.5)",
                "loaded",
            ),
        ];
        for (outline, field) in cases {
            let rules = rules_with("Gas", &row(outline))?;
            assert_eq!(
                refused_field(PlacementRules::from_ron_str(&rules)),
                field,
                "{outline}"
            );
        }
        Ok(())
    }

    #[test]
    fn both_kinds_need_a_row() -> TestResult {
        for kind in ["Mineral", "Gas"] {
            let start = RULES
                .find(&format!("(kind: {kind},"))
                .ok_or("the shipped row")?;
            let removal = start
                + RULES[start..]
                    .find("remove_when_empty: ")
                    .ok_or("the row's removal flag")?;
            let end = removal + RULES[removal..].find("),").ok_or("the row's end")? + 2;
            let without = format!("{}{}", &RULES[..start], &RULES[end..]);
            assert_eq!(
                refused_field(PlacementRules::from_ron_str(&without)),
                "resource_footprints",
                "{kind}"
            );
        }
        Ok(())
    }

    /// Whether `cells` is unchanged by mirroring `dx` about `twice_centre_x / 2` and `dy` about
    /// `twice_centre_y / 2` (the centre of the node's own cells, doubled).
    fn symmetric(cells: &[(i8, i8)], (twice_centre_x, twice_centre_y): (i8, i8)) -> bool {
        cells.iter().all(|&(dx, dy)| {
            cells.contains(&(twice_centre_x - dx, dy)) && cells.contains(&(dx, twice_centre_y - dy))
        })
    }

    #[test]
    fn the_shipped_reaches_are_the_5_0_14_rings() -> TestResult {
        let rules = PlacementRules::from_ron_str(RULES)?;
        let mineral = rules
            .reach(ResourceKind::Mineral)
            .ok_or("a mineral reach")?;
        let gas = rules.reach(ResourceKind::Gas).ok_or("a gas reach")?;
        // FootprintMineralsRounded (plan `2026-11-20-resource-footprints` D-1): the 8 × 7 rows
        // round the 2×1 field anchored on its west cell, less their four corners: 56 − 4.
        assert_eq!(mineral.cells.len(), 52);
        for dy in -3_i64..=3 {
            for dx in -3_i64..=4 {
                let corner = (dx == -3 || dx == 4) && dy.abs() == 3;
                assert_eq!(mineral.covers(dx, dy), !corner, "mineral ({dx}, {dy})");
            }
        }
        assert!(!mineral.covers(5, 0) && !mineral.covers(-4, 0) && !mineral.covers(0, -4));
        // FootprintGeyserRounded with void's rounded rows: 81 − 2 × 4 − 2 × 2.
        assert_eq!(gas.cells.len(), 69);
        assert!(gas.covers(2, 4) && !gas.covers(3, 4));
        assert!(gas.covers(3, 3) && !gas.covers(4, 3));
        assert!(gas.covers(4, 2) && !gas.covers(5, 0));
        for (reach, centre) in [(mineral, (1, 0)), (gas, (0, 0))] {
            assert!(symmetric(&reach.cells, centre), "{:?}", reach.kind);
            assert!(reach.covers(0, 0), "{:?} holds its node's cell", reach.kind);
            assert_eq!(reach.applies, PlacementFlag::NearResources.bit());
        }
        Ok(())
    }
}

/// Attribute rules (plan `2026-11-23-structure-attributes` D-2, D-3, P-4): a structure row
/// authors a non-empty list without repeats that names `Structure`; a unit row authors known bits,
/// at least one, never `Structure`, and no building shape.
#[cfg(test)]
mod attribute_tests {
    use crate::catalog::{AttributeFlagsDef, StructureCatalogFile, UnitArchetypeDef};
    use crate::error::{SimCoreError, SimResult};
    use sim_types::{Attribute, ShapeKind};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    const STRUCTURES: &str = include_str!("../../../../assets/catalog/structures.ron");

    fn shipped_structures() -> Result<StructureCatalogFile, Box<dyn std::error::Error>> {
        let file: StructureCatalogFile = ron::from_str(STRUCTURES)?;
        assert!(
            !file.structures.is_empty(),
            "the shipped catalog has structures"
        );
        Ok(file)
    }

    /// The first shipped unit row, which validates as authored.
    fn shipped_unit() -> Result<UnitArchetypeDef, Box<dyn std::error::Error>> {
        let file: crate::catalog::CatalogFile =
            ron::from_str(include_str!("../../../../assets/catalog/units.ron"))?;
        let unit = file
            .units
            .into_iter()
            .next()
            .ok_or("the shipped catalog has units")?;
        unit.validate()?;
        Ok(unit)
    }

    /// Asserts that `result` is a refusal naming `field` with `reason`.
    fn assert_refused(result: &SimResult<()>, field: &str, reason: &str) {
        assert!(
            matches!(
                result,
                Err(SimCoreError::CatalogInvalidValue { field: f, reason: r, .. })
                    if f == field && *r == reason
            ),
            "expected `{field}`: {reason}; got {result:?}"
        );
    }

    #[test]
    fn a_structure_without_the_attributes_field_does_not_parse() {
        let stripped = STRUCTURES
            .lines()
            .filter(|line| !line.trim_start().starts_with("attributes:"))
            .collect::<Vec<_>>()
            .join("\n");
        let error = ron::from_str::<StructureCatalogFile>(&stripped)
            .err()
            .map(|error| error.to_string());
        assert!(
            error
                .as_deref()
                .is_some_and(|error| error.contains("attributes")),
            "a structure row without `attributes` must fail to parse naming it; got {error:?}"
        );
    }

    #[test]
    fn a_structure_with_no_attribute_is_refused() -> TestResult {
        let mut file = shipped_structures()?;
        for structure in &mut file.structures {
            structure.validate()?;
            structure.attributes.clear();
            assert_refused(
                &structure.validate(),
                "attributes",
                "must name at least one attribute",
            );
        }
        Ok(())
    }

    #[test]
    fn a_structure_attribute_listed_twice_is_refused() -> TestResult {
        let mut file = shipped_structures()?;
        for structure in &mut file.structures {
            let first = *structure
                .attributes
                .first()
                .ok_or("an authored attribute")?;
            structure.attributes.push(first);
            assert_refused(
                &structure.validate(),
                &format!("attributes.{first:?}"),
                "listed twice",
            );
        }
        Ok(())
    }

    #[test]
    fn a_structure_without_the_structure_attribute_is_refused() -> TestResult {
        let mut file = shipped_structures()?;
        for structure in &mut file.structures {
            structure
                .attributes
                .retain(|&attribute| attribute != Attribute::Structure);
            assert!(!structure.attributes.is_empty(), "{}", structure.slug);
            assert_refused(
                &structure.validate(),
                "attributes",
                "a structure has the Structure attribute",
            );
        }
        Ok(())
    }

    #[test]
    fn a_structure_may_author_any_attribute_besides_structure() -> TestResult {
        // The game's Creep Tumor is Light, Biological, Structure (plan §2.2 rule 3), so no
        // attribute but `Structure` is required or refused on a structure row.
        let mut file = shipped_structures()?;
        let structure = file.structures.first_mut().ok_or("a structure")?;
        structure.attributes = Attribute::ALL.to_vec();
        structure.validate()?;
        structure.attributes = vec![Attribute::Structure];
        structure.validate()?;
        Ok(())
    }

    #[test]
    fn a_unit_with_the_structure_attribute_is_refused() -> TestResult {
        let mut unit = shipped_unit()?;
        unit.attributes = AttributeFlagsDef::Bits {
            bits: unit.attributes.bits() | sim_types::AttributeFlags::STRUCTURE.bits(),
        };
        assert_refused(
            &unit.validate(),
            "attributes",
            "only a structure row has the Structure attribute",
        );
        Ok(())
    }

    #[test]
    fn a_unit_with_no_attribute_is_refused() -> TestResult {
        let mut unit = shipped_unit()?;
        unit.attributes = AttributeFlagsDef::Bits { bits: 0 };
        assert_refused(
            &unit.validate(),
            "attributes",
            "must name at least one attribute; an archetype without one matches no weapon's \
             target flags",
        );
        Ok(())
    }

    #[test]
    fn a_unit_with_an_unknown_attribute_bit_is_refused() -> TestResult {
        let mut unit = shipped_unit()?;
        for attributes in [
            AttributeFlagsDef::Bits { bits: 256 },
            AttributeFlagsDef::Num(unit.attributes.bits() | 256),
        ] {
            unit.attributes = attributes;
            assert_refused(
                &unit.validate(),
                "attributes",
                "names a bit no attribute has",
            );
        }
        Ok(())
    }

    #[test]
    fn a_unit_with_a_building_shape_is_refused() -> TestResult {
        let mut unit = shipped_unit()?;
        let structure = shipped_structures()?
            .structures
            .into_iter()
            .next()
            .ok_or("a structure")?;
        unit.shape = ShapeKind::BuildingDome {
            footprint_w: 2,
            footprint_h: 2,
            shape: structure.footprint_shape.resolve(),
        };
        assert_refused(
            &unit.validate(),
            "shape",
            "only a structure row has a building shape",
        );
        Ok(())
    }
}

/// Splash centre and condition rules (plan `2026-11-23-splash-centres` D-1, D-3): an
/// attacker-centred area is a circle, not offset by a radius, on an instant weapon; a target
/// radius condition is positive; both fields default when omitted.
#[cfg(test)]
mod splash_centre_tests {
    use crate::catalog::{CatalogFile, SplashShapeDef, SplashSpecDef, UnitArchetypeDef};
    use crate::error::SimCoreError;
    use sim_types::{SplashImpact, SplashLineAxis, SplashLineOrigin};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// The first shipped unit row whose ground weapon (`weapon` or `ground_weapon`) is instant
    /// with a circular splash; it validates as authored.
    fn instant_splash_unit() -> Result<UnitArchetypeDef, Box<dyn std::error::Error>> {
        let file: CatalogFile =
            ron::from_str(include_str!("../../../../assets/catalog/units.ron"))?;
        let unit = file
            .units
            .into_iter()
            .find(|unit| {
                [&unit.weapon, &unit.ground_weapon]
                    .into_iter()
                    .any(|weapon| {
                        weapon.as_ref().is_some_and(|weapon| {
                            weapon.projectile_speed.is_none()
                                && weapon.splash.as_ref().is_some_and(|splash| {
                                    matches!(splash.shape, SplashShapeDef::Circle)
                                })
                        })
                    })
            })
            .ok_or("the shipped catalog has an instant circular splash weapon")?;
        unit.validate()?;
        Ok(unit)
    }

    /// The field `unit` fails validation on after `edit` changes its instant splash weapon.
    fn refused_field(
        edit: impl FnOnce(&mut crate::catalog::WeaponSpecDef),
    ) -> Result<String, Box<dyn std::error::Error>> {
        let mut unit = instant_splash_unit()?;
        let weapon = [&mut unit.weapon, &mut unit.ground_weapon]
            .into_iter()
            .flatten()
            .find(|weapon| weapon.projectile_speed.is_none() && weapon.splash.is_some())
            .ok_or("chosen for it")?;
        edit(weapon);
        Ok(match unit.validate() {
            Err(SimCoreError::CatalogInvalidValue { field, .. }) => field,
            other => format!("not a field refusal: {other:?}"),
        })
    }

    #[test]
    fn omitted_fields_read_the_target_and_no_condition() -> TestResult {
        let def: SplashSpecDef = ron::from_str("(zones: [(radius: 1.0, fraction: 1.0)])")?;
        assert_eq!(def.impact, SplashImpact::Target);
        assert_eq!(def.target_radius_below, None);
        let def: SplashSpecDef = ron::from_str(
            "(zones: [(radius: 1.0, fraction: 1.0)], impact: Attacker, target_radius_below: Some(1.25))",
        )?;
        assert_eq!(def.impact, SplashImpact::Attacker);
        assert_eq!(def.target_radius_below, Some(1.25));
        Ok(())
    }

    #[test]
    fn an_attacker_centred_area_on_an_instant_circle_is_accepted() -> TestResult {
        let field = refused_field(|weapon| {
            let Some(splash) = weapon.splash.as_mut() else {
                return;
            };
            splash.impact = SplashImpact::Attacker;
            splash.offset_by_unit_radius = false;
        })?;
        assert!(field.starts_with("not a field refusal: Ok"), "{field}");
        Ok(())
    }

    #[test]
    fn an_attacker_centred_line_is_refused() -> TestResult {
        let field = refused_field(|weapon| {
            let Some(splash) = weapon.splash.as_mut() else {
                return;
            };
            splash.impact = SplashImpact::Attacker;
            splash.offset_by_unit_radius = false;
            splash.shape = SplashShapeDef::Line {
                count: None,
                origin: SplashLineOrigin::Attacker,
                axis: SplashLineAxis::Along,
                offsets: vec![1.0],
                period_ticks: 0,
            };
        })?;
        assert!(field.ends_with("splash.impact"), "{field}");
        Ok(())
    }

    #[test]
    fn an_attacker_centred_area_offset_by_a_radius_is_refused() -> TestResult {
        let field = refused_field(|weapon| {
            let Some(splash) = weapon.splash.as_mut() else {
                return;
            };
            splash.impact = SplashImpact::Attacker;
            splash.offset_by_unit_radius = true;
        })?;
        assert!(field.ends_with("splash.offset_by_unit_radius"), "{field}");
        Ok(())
    }

    #[test]
    fn an_attacker_centred_area_on_a_projectile_is_refused() -> TestResult {
        let field = refused_field(|weapon| {
            weapon.projectile_speed = Some(1.0);
            weapon.visual_kind = sim_types::WeaponVisualKind::Projectile;
            weapon.max_projectile_lifetime_ticks = 10;
            let Some(splash) = weapon.splash.as_mut() else {
                return;
            };
            splash.impact = SplashImpact::Attacker;
            splash.offset_by_unit_radius = false;
        })?;
        assert!(field.ends_with("splash.impact"), "{field}");
        Ok(())
    }

    #[test]
    fn a_target_radius_condition_must_be_positive_and_finite() -> TestResult {
        for value in [0.0_f32, -1.25, f32::NAN, f32::INFINITY, 1e-30] {
            let field = refused_field(|weapon| {
                if let Some(splash) = weapon.splash.as_mut() {
                    splash.target_radius_below = Some(value);
                }
            })?;
            assert!(
                field.ends_with("splash.target_radius_below"),
                "{value}: {field}"
            );
        }
        let field = refused_field(|weapon| {
            if let Some(splash) = weapon.splash.as_mut() {
                splash.target_radius_below = Some(1.25);
            }
        })?;
        assert!(field.starts_with("not a field refusal: Ok"), "{field}");
        Ok(())
    }
}

/// Splash cliff rules (plan `2026-11-23-splash-cliff-levels` D-1, D-3): both cliff fields
/// default when omitted; the other-level target strike needs an attacker-centred area kept to
/// its level, and each refusal names the field.
#[cfg(test)]
mod splash_cliff_tests {
    use crate::catalog::{CatalogFile, SplashShapeDef, SplashSpecDef, UnitArchetypeDef};
    use crate::error::SimCoreError;
    use sim_types::{SplashCliff, SplashImpact};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// The first shipped unit row whose ground weapon (`weapon` or `ground_weapon`) is instant
    /// with a circular splash; it validates as authored.
    fn instant_splash_unit() -> Result<UnitArchetypeDef, Box<dyn std::error::Error>> {
        let file: CatalogFile =
            ron::from_str(include_str!("../../../../assets/catalog/units.ron"))?;
        let unit = file
            .units
            .into_iter()
            .find(|unit| {
                [&unit.weapon, &unit.ground_weapon]
                    .into_iter()
                    .any(|weapon| {
                        weapon.as_ref().is_some_and(|weapon| {
                            weapon.projectile_speed.is_none()
                                && weapon.splash.as_ref().is_some_and(|splash| {
                                    matches!(splash.shape, SplashShapeDef::Circle)
                                })
                        })
                    })
            })
            .ok_or("the shipped catalog has an instant circular splash weapon")?;
        unit.validate()?;
        Ok(unit)
    }

    /// The field `unit` fails validation on after `edit` changes the splash of its instant
    /// splash weapon, or a description of a result that is not a field refusal.
    fn refused_field(
        edit: impl FnOnce(&mut SplashSpecDef),
    ) -> Result<String, Box<dyn std::error::Error>> {
        let mut unit = instant_splash_unit()?;
        let splash = [&mut unit.weapon, &mut unit.ground_weapon]
            .into_iter()
            .flatten()
            .filter(|weapon| weapon.projectile_speed.is_none())
            .find_map(|weapon| weapon.splash.as_mut())
            .ok_or("chosen for it")?;
        edit(splash);
        Ok(match unit.validate() {
            Err(SimCoreError::CatalogInvalidValue { field, .. }) => field,
            other => format!("not a field refusal: {other:?}"),
        })
    }

    #[test]
    fn omitted_fields_read_the_same_level_and_no_other_level_strike() -> TestResult {
        let def: SplashSpecDef = ron::from_str("(zones: [(radius: 1.0, fraction: 1.0)])")?;
        assert_eq!(def.cliff, SplashCliff::Same);
        assert!(!def.strike_target_on_other_level);
        let def: SplashSpecDef = ron::from_str(
            "(zones: [(radius: 1.0, fraction: 1.0)], cliff: Any, strike_target_on_other_level: true)",
        )?;
        assert_eq!(def.cliff, SplashCliff::Any);
        assert!(def.strike_target_on_other_level);
        Ok(())
    }

    #[test]
    fn either_level_rule_is_accepted_for_a_circle_and_a_line() -> TestResult {
        for cliff in [SplashCliff::Same, SplashCliff::Any] {
            // The other-level strike is cleared: it needs `Same` (tested below), and the row
            // chosen may be the burst that carries it.
            let field = refused_field(|splash| {
                splash.cliff = cliff;
                splash.strike_target_on_other_level = false;
            })?;
            assert!(
                field.starts_with("not a field refusal: Ok"),
                "{cliff:?}: {field}"
            );
            let field = refused_field(|splash| {
                splash.cliff = cliff;
                splash.strike_target_on_other_level = false;
                splash.impact = SplashImpact::Target;
                splash.shape = SplashShapeDef::Line {
                    count: None,
                    origin: sim_types::SplashLineOrigin::Attacker,
                    axis: sim_types::SplashLineAxis::Along,
                    offsets: vec![1.0],
                    period_ticks: 0,
                };
            })?;
            assert!(
                field.starts_with("not a field refusal: Ok"),
                "line {cliff:?}: {field}"
            );
        }
        Ok(())
    }

    #[test]
    fn the_other_level_strike_on_an_attacker_centred_area_kept_to_its_level_is_accepted(
    ) -> TestResult {
        let field = refused_field(|splash| {
            splash.impact = SplashImpact::Attacker;
            splash.offset_by_unit_radius = false;
            splash.cliff = SplashCliff::Same;
            splash.strike_target_on_other_level = true;
        })?;
        assert!(field.starts_with("not a field refusal: Ok"), "{field}");
        Ok(())
    }

    #[test]
    fn the_other_level_strike_on_a_target_centred_area_is_refused() -> TestResult {
        let field = refused_field(|splash| {
            splash.impact = SplashImpact::Target;
            splash.cliff = SplashCliff::Same;
            splash.strike_target_on_other_level = true;
        })?;
        assert!(
            field.ends_with("splash.strike_target_on_other_level"),
            "{field}"
        );
        Ok(())
    }

    #[test]
    fn the_other_level_strike_on_an_area_reaching_every_level_is_refused() -> TestResult {
        let field = refused_field(|splash| {
            splash.impact = SplashImpact::Attacker;
            splash.offset_by_unit_radius = false;
            splash.cliff = SplashCliff::Any;
            splash.strike_target_on_other_level = true;
        })?;
        assert!(
            field.ends_with("splash.strike_target_on_other_level"),
            "{field}"
        );
        Ok(())
    }
}

/// Plan `2026-11-05-sc2-deviation-fixes` Amendment 30 D-30-3 (B-18, P-10): a line whose
/// searches are spaced in time keeps one pending line per attacker, so it belongs to a
/// single-strike weapon; a weapon of two or more strikes with one is refused at
/// `splash.shape.period_ticks`, and either alone is accepted.
#[cfg(test)]
mod spaced_line_strike_tests {
    use crate::catalog::{CatalogFile, SplashShapeDef, UnitArchetypeDef};
    use crate::error::SimCoreError;
    use sim_types::{SplashImpact, SplashLineAxis, SplashLineOrigin};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// What validation says of the first shipped unit row with an instant splash weapon that
    /// does not remove its attacker, once that weapon strikes `attacks` times on one tick and
    /// its area is a target-centred line of three searches `period_ticks` apart: `accepted`, or
    /// the refused field and its reason.
    fn verdict(attacks: u8, period_ticks: u16) -> Result<String, Box<dyn std::error::Error>> {
        let file: CatalogFile =
            ron::from_str(include_str!("../../../../assets/catalog/units.ron"))?;
        let instant_splash = |unit: &UnitArchetypeDef| {
            [&unit.weapon, &unit.ground_weapon]
                .into_iter()
                .flatten()
                .any(|weapon| {
                    weapon.projectile_speed.is_none()
                        && weapon.splash.is_some()
                        && !weapon.suicide_on_attack
                })
        };
        let mut unit = file
            .units
            .into_iter()
            .find(instant_splash)
            .ok_or("the shipped catalog has an instant splash weapon")?;
        unit.validate()?;
        let weapon = [&mut unit.weapon, &mut unit.ground_weapon]
            .into_iter()
            .flatten()
            .find(|weapon| {
                weapon.projectile_speed.is_none()
                    && weapon.splash.is_some()
                    && !weapon.suicide_on_attack
            })
            .ok_or("chosen for it")?;
        weapon.attacks_count = attacks;
        weapon.strike_interval_ticks = 0;
        let splash = weapon.splash.as_mut().ok_or("chosen for its splash")?;
        splash.impact = SplashImpact::Target;
        splash.strike_target_on_other_level = false;
        splash.shape = SplashShapeDef::Line {
            count: None,
            origin: SplashLineOrigin::Target,
            axis: SplashLineAxis::Across,
            offsets: vec![-1.0, 0.0, 1.0],
            period_ticks,
        };
        Ok(match unit.validate() {
            Ok(()) => "accepted".to_owned(),
            Err(SimCoreError::CatalogInvalidValue { field, reason, .. }) => {
                format!("{field}: {reason}")
            }
            Err(other) => format!("not a field refusal: {other:?}"),
        })
    }

    #[test]
    fn a_spaced_line_on_a_weapon_of_several_strikes_is_refused() -> TestResult {
        for attacks in [2, 3] {
            let verdict = verdict(attacks, 1)?;
            assert!(
                verdict.ends_with(
                    "splash.shape.period_ticks: a spaced line belongs to a single-strike weapon"
                ),
                "{attacks} strikes: {verdict}"
            );
        }
        Ok(())
    }

    #[test]
    fn a_spaced_line_of_one_strike_and_an_unspaced_line_of_several_are_accepted() -> TestResult {
        assert_eq!(verdict(1, 1)?, "accepted", "a spaced line of one strike");
        assert_eq!(
            verdict(2, 0)?,
            "accepted",
            "an unspaced line of two strikes"
        );
        Ok(())
    }
}

#[cfg(test)]
mod strike_delay_tests {
    //! D-3 of plan `2026-11-23-strike-delays` (P-7): the bound with the first strike's delay,
    //! a delay on one strike, a distance with a delay and no interval, a delay on a suicide
    //! weapon, and the omitted field.
    use crate::catalog::{CatalogFile, UnitArchetypeDef, WeaponSpecDef};
    use crate::error::SimCoreError;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// The shipped unit rows, every weapon of each in a list.
    pub(super) fn shipped_units() -> Result<Vec<UnitArchetypeDef>, Box<dyn std::error::Error>> {
        let file: CatalogFile =
            ron::from_str(include_str!("../../../../assets/catalog/units.ron"))?;
        Ok(file.units)
    }

    /// The weapons of `unit`, in slot order.
    pub(super) fn weapons(unit: &mut UnitArchetypeDef) -> impl Iterator<Item = &mut WeaponSpecDef> {
        [
            &mut unit.weapon,
            &mut unit.ground_weapon,
            &mut unit.air_weapon,
        ]
        .into_iter()
        .flatten()
    }

    /// The field the first shipped unit with a weapon that `pick` chooses fails validation on,
    /// after `edit` changes that weapon; "accepted" when it validates.
    pub(super) fn refused_field(
        pick: impl Fn(&WeaponSpecDef) -> bool,
        edit: impl FnOnce(&mut WeaponSpecDef),
    ) -> Result<String, Box<dyn std::error::Error>> {
        let mut unit = shipped_units()?
            .into_iter()
            .find(|unit| {
                [&unit.weapon, &unit.ground_weapon, &unit.air_weapon]
                    .into_iter()
                    .flatten()
                    .any(&pick)
            })
            .ok_or("no shipped weapon has the picked property")?;
        unit.validate()?;
        let weapon = weapons(&mut unit)
            .find(|weapon| pick(weapon))
            .ok_or("picked above")?;
        edit(weapon);
        Ok(match unit.validate() {
            Err(SimCoreError::CatalogInvalidValue { field, .. }) => field,
            Ok(()) => "accepted".to_owned(),
            Err(other) => format!("not a field refusal: {other}"),
        })
    }

    /// A weapon whose strikes land on separate ticks.
    fn spaced(weapon: &WeaponSpecDef) -> bool {
        weapon.attacks_count >= 2 && weapon.strike_interval_ticks > 0
    }

    #[test]
    fn the_last_strike_lands_before_the_period_ends_counting_the_delay() -> TestResult {
        // The last strike lands `delay + (n - 1) x interval` ticks after the release; one tick
        // before the period ends is the latest it may land.
        let span = |weapon: &WeaponSpecDef| {
            u16::from(weapon.attacks_count - 1) * weapon.strike_interval_ticks
        };
        let field = refused_field(spaced, |weapon| {
            weapon.first_strike_delay_ticks = weapon.period_ticks - 1 - span(weapon);
        })?;
        assert_eq!(field, "accepted", "the boundary is accepted");
        let field = refused_field(spaced, |weapon| {
            weapon.first_strike_delay_ticks = weapon.period_ticks - span(weapon);
        })?;
        assert!(field.ends_with(".first_strike_delay_ticks"), "{field}");
        let field = refused_field(spaced, |weapon| {
            weapon.first_strike_delay_ticks = weapon.period_ticks;
            weapon.attacks_count = 1;
            weapon.strike_interval_ticks = 0;
        })?;
        assert!(
            field.ends_with(".first_strike_delay_ticks"),
            "the delay alone breaks the bound: {field}"
        );
        Ok(())
    }

    #[test]
    fn a_delay_on_a_single_strike_is_accepted() -> TestResult {
        let field = refused_field(spaced, |weapon| {
            weapon.attacks_count = 1;
            weapon.strike_interval_ticks = 0;
            weapon.followup_max_distance = None;
            weapon.first_strike_delay_ticks = 3;
        })?;
        assert_eq!(field, "accepted");
        Ok(())
    }

    #[test]
    fn a_distance_needs_a_strike_after_the_release_tick() -> TestResult {
        let field = refused_field(spaced, |weapon| {
            weapon.strike_interval_ticks = 0;
            weapon.followup_max_distance = Some(2.1);
            weapon.first_strike_delay_ticks = 2;
        })?;
        assert_eq!(field, "accepted", "a delayed volley may name a distance");
        let field = refused_field(spaced, |weapon| {
            weapon.strike_interval_ticks = 0;
            weapon.followup_max_distance = Some(2.1);
            weapon.first_strike_delay_ticks = 0;
        })?;
        assert!(field.ends_with(".followup_max_distance"), "{field}");
        Ok(())
    }

    #[test]
    fn a_delay_on_a_suicide_weapon_is_refused() -> TestResult {
        let suicide = |weapon: &WeaponSpecDef| weapon.suicide_on_attack;
        let field = refused_field(suicide, |_| {})?;
        assert_eq!(field, "accepted", "premise: the shipped row validates");
        let field = refused_field(suicide, |weapon| weapon.first_strike_delay_ticks = 1)?;
        assert!(field.ends_with(".first_strike_delay_ticks"), "{field}");
        Ok(())
    }

    #[test]
    fn an_omitted_delay_reads_zero() -> TestResult {
        let text: String = include_str!("../../../../assets/catalog/units.ron")
            .lines()
            .filter(|line| !line.contains("first_strike_delay_ticks"))
            .collect::<Vec<_>>()
            .join("\n");
        let file: CatalogFile = ron::from_str(&text)?;
        let mut checked = 0_usize;
        for mut unit in file.units {
            for weapon in weapons(&mut unit) {
                assert_eq!(weapon.first_strike_delay_ticks, 0, "{}", weapon.name);
                checked += 1;
            }
        }
        assert!(checked > 0, "premise: the catalog has weapons");
        Ok(())
    }
}

#[cfg(test)]
mod weapon_movement_tests {
    //! D-8 of plan `2026-11-23-turret-wind-up` (P-8): a weapon that removes its attacker when it
    //! fires may not fire outside an attack order, and both fields read the engine defaults when
    //! omitted.
    use super::strike_delay_tests::{refused_field, weapons};
    use crate::catalog::{CatalogFile, WeaponSpecDef};
    use sim_types::AllowedMovement;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn a_suicide_weapon_may_not_fire_outside_an_attack_order() -> TestResult {
        let suicide = |weapon: &WeaponSpecDef| weapon.suicide_on_attack;
        let field = refused_field(suicide, |_| {})?;
        assert_eq!(field, "accepted", "premise: the shipped row validates");
        let field = refused_field(suicide, |weapon| {
            weapon.fires_outside_attack_order = true;
        })?;
        assert!(field.ends_with(".fires_outside_attack_order"), "{field}");
        let field = refused_field(suicide, |weapon| {
            weapon.allowed_movement = AllowedMovement::Stopped;
        })?;
        assert_eq!(
            field, "accepted",
            "any movement rule suits a suicide weapon"
        );
        Ok(())
    }

    #[test]
    fn the_option_and_moving_are_independent() -> TestResult {
        let other = |weapon: &WeaponSpecDef| !weapon.suicide_on_attack;
        for (movement, outside) in [
            (AllowedMovement::Moving, false),
            (AllowedMovement::Slowing, true),
            (AllowedMovement::Stopped, true),
            (AllowedMovement::Moving, true),
        ] {
            let field = refused_field(other, |weapon| {
                weapon.allowed_movement = movement;
                weapon.fires_outside_attack_order = outside;
            })?;
            assert_eq!(field, "accepted", "{movement:?} with the option {outside}");
        }
        Ok(())
    }

    #[test]
    fn omitted_fields_read_the_engine_defaults() -> TestResult {
        let text: String = include_str!("../../../../assets/catalog/units.ron")
            .lines()
            .filter(|line| {
                !line.contains("allowed_movement") && !line.contains("fires_outside_attack_order")
            })
            .collect::<Vec<_>>()
            .join("\n");
        let file: CatalogFile = ron::from_str(&text)?;
        let mut checked = 0_usize;
        for mut unit in file.units {
            for weapon in weapons(&mut unit) {
                assert_eq!(
                    (weapon.allowed_movement, weapon.fires_outside_attack_order),
                    (AllowedMovement::Stopped, false),
                    "{}",
                    weapon.name
                );
                checked += 1;
            }
        }
        assert!(checked > 0, "premise: the catalog has weapons");
        Ok(())
    }
}

/// Detection radii (plan `2026-11-23-vision-and-detection` D-2): a unit or structure row that
/// detects authors a radius above zero and at most the vision bound; every refusal names
/// `detection_radius`.
#[cfg(test)]
mod detection_tests {
    use crate::catalog::{CatalogFile, StructureCatalogFile};
    use crate::error::{SimCoreError, SimResult};
    use sim_map::MAX_SIGHT_RADIUS_CELLS;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn refused_field(result: &SimResult<()>) -> Option<&str> {
        match result {
            Err(SimCoreError::CatalogInvalidValue { field, .. }) => Some(field.as_str()),
            _ => None,
        }
    }

    fn refused_radii() -> [f64; 4] {
        [0.0, -1.0, f64::from(MAX_SIGHT_RADIUS_CELLS) + 0.5, f64::NAN]
    }

    #[test]
    fn a_unit_detection_radius_lies_above_zero_within_vision() -> TestResult {
        let file: CatalogFile =
            ron::from_str(include_str!("../../../../assets/catalog/units.ron"))?;
        let mut unit = file.units.into_iter().next().ok_or("shipped units")?;
        for radius in refused_radii() {
            #[allow(clippy::cast_possible_truncation, reason = "test values are small")]
            let radius = radius as f32;
            unit.detection_radius = Some(radius);
            assert_eq!(
                refused_field(&unit.validate()),
                Some("detection_radius"),
                "unit radius {radius}"
            );
        }
        unit.detection_radius = Some(11.0);
        unit.validate()?;
        unit.detection_radius = None;
        unit.validate()?;
        Ok(())
    }

    #[test]
    fn a_structure_detection_radius_lies_above_zero_within_vision() -> TestResult {
        let file: StructureCatalogFile =
            ron::from_str(include_str!("../../../../assets/catalog/structures.ron"))?;
        let mut structure = file
            .structures
            .into_iter()
            .next()
            .ok_or("shipped structures")?;
        for radius in refused_radii() {
            structure.detection_radius = Some(radius);
            assert_eq!(
                refused_field(&structure.validate()),
                Some("detection_radius"),
                "structure radius {radius}"
            );
        }
        structure.detection_radius = Some(11.0);
        structure.validate()?;
        Ok(())
    }
}

/// Attack visibility (plan `2026-11-23-vision-and-detection` D-4): a `Visible` weapon reveals its
/// attacker for at least one tick; zero is refused naming the field.
#[cfg(test)]
mod attack_visibility_tests {
    use crate::catalog::CatalogFile;
    use crate::error::SimCoreError;
    use sim_types::AttackVisibility;

    #[test]
    fn a_visible_weapon_reveals_for_at_least_a_tick() -> Result<(), Box<dyn std::error::Error>> {
        let file: CatalogFile =
            ron::from_str(include_str!("../../../../assets/catalog/units.ron"))?;
        let mut unit = file
            .units
            .into_iter()
            .find(|unit| unit.ground_weapon.is_some())
            .ok_or("a shipped unit with a ground weapon")?;
        let weapon = unit
            .ground_weapon
            .as_mut()
            .ok_or("invariant: the unit was chosen for its ground weapon")?;
        weapon.attack_visibility = AttackVisibility::Visible { reveal_ticks: 0 };
        let refused = match unit.validate() {
            Err(SimCoreError::CatalogInvalidValue { field, .. }) => Some(field),
            _ => None,
        };
        assert!(
            refused
                .as_deref()
                .is_some_and(|field| field.ends_with("attack_visibility")),
            "a zero reveal is refused naming the field, got {refused:?}"
        );
        if let Some(weapon) = unit.ground_weapon.as_mut() {
            weapon.attack_visibility = AttackVisibility::Visible { reveal_ticks: 54 };
        }
        unit.validate()?;
        Ok(())
    }

    /// The field a shipped unit's validation refuses once its first ground weapon that `pick`
    /// admits is changed by `edit`, or `"accepted"`.
    fn refused_ground_weapon(
        pick: fn(&crate::catalog::WeaponSpecDef) -> bool,
        edit: impl Fn(&mut crate::catalog::WeaponSpecDef),
    ) -> Result<String, Box<dyn std::error::Error>> {
        let file: CatalogFile =
            ron::from_str(include_str!("../../../../assets/catalog/units.ron"))?;
        let mut unit = file
            .units
            .into_iter()
            .find(|unit| unit.ground_weapon.as_ref().is_some_and(pick))
            .ok_or("a shipped unit with such a ground weapon")?;
        let weapon = unit
            .ground_weapon
            .as_mut()
            .ok_or("invariant: the unit was chosen for its ground weapon")?;
        edit(weapon);
        Ok(match unit.validate() {
            Err(SimCoreError::CatalogInvalidValue { field, .. }) => field,
            Err(other) => format!("{other}"),
            Ok(()) => "accepted".to_owned(),
        })
    }

    /// V-17 (plan `2026-11-27-launch-and-spell-visibility` D-1): an instant weapon launches no
    /// missile, so a launch visibility other than the default is refused on it; a missile
    /// weapon's visible launch reveals for at least one tick; every value of a missile weapon's
    /// launch visibility is otherwise accepted.
    #[test]
    fn a_launch_visibility_needs_a_missile_and_a_visible_one_a_tick(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let instant = |weapon: &crate::catalog::WeaponSpecDef| weapon.projectile_speed.is_none();
        let missile = |weapon: &crate::catalog::WeaponSpecDef| weapon.projectile_speed.is_some();
        for visibility in [
            AttackVisibility::Hidden,
            AttackVisibility::Visible { reveal_ticks: 54 },
        ] {
            let field = refused_ground_weapon(instant, |weapon| {
                weapon.launch_visibility = visibility;
            })?;
            assert!(
                field.ends_with(".launch_visibility"),
                "{visibility:?}: {field}"
            );
            let field = refused_ground_weapon(missile, |weapon| {
                weapon.launch_visibility = visibility;
            })?;
            assert_eq!(field, "accepted", "{visibility:?} on a missile weapon");
        }
        let field = refused_ground_weapon(missile, |weapon| {
            weapon.launch_visibility = AttackVisibility::Visible { reveal_ticks: 0 };
        })?;
        assert!(field.ends_with(".launch_visibility"), "{field}");
        let field = refused_ground_weapon(instant, |weapon| {
            weapon.launch_visibility = AttackVisibility::Snapshot;
        })?;
        assert_eq!(
            field, "accepted",
            "the default is accepted on an instant weapon"
        );
        Ok(())
    }
}

#[cfg(test)]
mod fire_rule_tests {
    //! D-7 of plan `2026-11-24-fire-rules` (P-11): a lock needs a turret, a weapon that removes
    //! its attacker may not fire at a target its attack order did not name, and both fields read
    //! the engine defaults when omitted.
    use super::strike_delay_tests::{refused_field, weapons};
    use crate::catalog::{CatalogFile, WeaponSpecDef};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn a_lock_needs_a_turret() -> TestResult {
        let hull = |weapon: &WeaponSpecDef| !weapon.has_turret;
        let field = refused_field(hull, |weapon| weapon.locks_turret_while_firing = true)?;
        assert!(field.ends_with(".locks_turret_while_firing"), "{field}");
        let turret = |weapon: &WeaponSpecDef| weapon.has_turret;
        let field = refused_field(turret, |weapon| weapon.locks_turret_while_firing = true)?;
        assert_eq!(field, "accepted", "a turret may lock");
        Ok(())
    }

    #[test]
    fn a_suicide_weapon_fires_only_at_its_orders_target() -> TestResult {
        let suicide = |weapon: &WeaponSpecDef| weapon.suicide_on_attack;
        let field = refused_field(suicide, |weapon| weapon.fires_at_other_targets = true)?;
        assert!(field.ends_with(".fires_at_other_targets"), "{field}");
        let other = |weapon: &WeaponSpecDef| !weapon.suicide_on_attack;
        for outside in [false, true] {
            let field = refused_field(other, |weapon| {
                weapon.fires_at_other_targets = true;
                weapon.fires_outside_attack_order = outside;
            })?;
            assert_eq!(
                field, "accepted",
                "the target option is independent of the order option ({outside})"
            );
        }
        Ok(())
    }

    #[test]
    fn omitted_fire_rules_read_the_engine_defaults() -> TestResult {
        let text: String = include_str!("../../../../assets/catalog/units.ron")
            .lines()
            .filter(|line| {
                !line.contains("fires_at_other_targets")
                    && !line.contains("locks_turret_while_firing")
                    && !line.contains("turret_tracks_any_enemy")
            })
            .collect::<Vec<_>>()
            .join("\n");
        let file: CatalogFile = ron::from_str(&text)?;
        let mut checked = 0_usize;
        for mut unit in file.units {
            for weapon in weapons(&mut unit) {
                assert_eq!(
                    (
                        weapon.fires_at_other_targets,
                        weapon.locks_turret_while_firing,
                        weapon.turret_tracks_any_enemy
                    ),
                    (false, false, false),
                    "{}",
                    weapon.name
                );
                checked += 1;
            }
        }
        assert!(checked > 0, "premise: the catalog has weapons");
        Ok(())
    }
}

#[cfg(test)]
mod acquire_exclusion_tests {
    //! A-7 of plan `2026-12-07-autocast-toggle` Amendment 1 (D-A1): a weapon's acquisition
    //! exclusions are a subset of what it may strike; a subset loads, anything else is refused
    //! with the field named.
    use super::strike_delay_tests::refused_field;
    use crate::catalog::{AttributeFlagsDef, WeaponSpecDef};
    use sim_types::AttributeFlags;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn exclusions_must_be_a_subset_of_the_target_flags() -> TestResult {
        let strikes_structures = |weapon: &WeaponSpecDef| {
            weapon.target_flags.bits() & AttributeFlags::STRUCTURE.bits() != 0
        };
        let field = refused_field(strikes_structures, |weapon| {
            weapon.acquire_excludes = AttributeFlagsDef::Bits {
                bits: AttributeFlags::STRUCTURE.bits(),
            };
        })?;
        assert_eq!(field, "accepted", "a subset of target_flags loads");
        let field = refused_field(strikes_structures, |weapon| {
            weapon.acquire_excludes = AttributeFlagsDef::Bits {
                bits: weapon.target_flags.bits(),
            };
        })?;
        assert_eq!(field, "accepted", "target_flags itself is a subset");
        let field = refused_field(strikes_structures, |weapon| {
            let outside = !weapon.target_flags.bits() & AttributeFlags::all().bits();
            // An attribute the weapon cannot strike, or, if it strikes every one, a bit no
            // attribute has.
            let bits = if outside == 0 { 1 << 15 } else { outside };
            weapon.acquire_excludes = AttributeFlagsDef::Bits { bits };
        })?;
        assert!(field.ends_with(".acquire_excludes"), "{field}");
        let field = refused_field(strikes_structures, |weapon| {
            weapon.target_flags = AttributeFlagsDef::Bits {
                bits: AttributeFlags::LIGHT.bits(),
            };
            weapon.acquire_excludes = AttributeFlagsDef::Bits {
                bits: AttributeFlags::STRUCTURE.bits(),
            };
        })?;
        assert!(field.ends_with(".acquire_excludes"), "{field}");
        Ok(())
    }
}

#[cfg(test)]
mod turret_tracking_tests {
    //! D-7 of plan `2026-11-26-turret-tracking-weapon` (T-12): a weapon whose turret tracks any
    //! enemy needs a turret, since a tracking hull would turn the hull, which belongs to
    //! movement; the refusal names the field.
    use super::strike_delay_tests::refused_field;
    use crate::catalog::WeaponSpecDef;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn tracking_needs_a_turret() -> TestResult {
        let hull = |weapon: &WeaponSpecDef| !weapon.has_turret;
        let field = refused_field(hull, |weapon| weapon.turret_tracks_any_enemy = true)?;
        assert!(field.ends_with(".turret_tracks_any_enemy"), "{field}");
        let turret = |weapon: &WeaponSpecDef| weapon.has_turret;
        let field = refused_field(turret, |weapon| weapon.turret_tracks_any_enemy = true)?;
        assert_eq!(field, "accepted", "a turret may track");
        let field = refused_field(turret, |weapon| {
            weapon.turret_tracks_any_enemy = true;
            weapon.locks_turret_while_firing = true;
            weapon.fires_at_other_targets = true;
        })?;
        assert_eq!(
            field, "accepted",
            "tracking is coherent with the other flags"
        );
        Ok(())
    }
}

#[cfg(test)]
mod missile_mover_tests {
    //! W-5 of plan `2026-11-27-weapon-delivery` (D-4): every rule a weapon's missile movers
    //! must keep is refused with a typed error naming the field; a well-formed list is accepted
    //! on a missile weapon whose speed is its movers' top speed; an omitted list reads empty.
    //! M-5 of plan `2026-11-28-missile-movers-b52` (D-4): the rules of target-relative ends, and
    //! a stale `ends_after` or any other unknown field of a mover or phase refused.
    use super::strike_delay_tests::refused_field;
    use crate::catalog::{
        AngleBandDef, CatalogFile, MissileMoverDef, MissilePhaseDef, PhaseEndDef, ThrowDef,
        WeaponSpecDef,
    };

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// One edit of the well-formed list.
    type Edit = fn(&mut Vec<MissileMoverDef>);

    /// A phase with the given values, its end (if any) a path flown.
    fn phase(
        speed: Option<f32>,
        acceleration: f32,
        max: f32,
        ends: Option<f32>,
    ) -> MissilePhaseDef {
        MissilePhaseDef {
            speed,
            acceleration,
            max_speed: max,
            ends: ends.map(PhaseEndDef::Flown),
            throw: None,
            turn_rate: None,
        }
    }

    /// A phase without a start speed ending once `remaining` is left to the impact.
    fn phase_remaining(acceleration: f32, max: f32, remaining: f32) -> MissilePhaseDef {
        MissilePhaseDef {
            ends: Some(PhaseEndDef::Remaining(remaining)),
            ..phase(None, acceleration, max, None)
        }
    }

    /// A well-formed list: a constant short band, then an unbounded two-phase band whose top
    /// speed is 2.
    fn movers() -> Vec<MissileMoverDef> {
        vec![
            MissileMoverDef {
                up_to_range: Some(1.0),
                phases: vec![phase(Some(1.0), 0.0, 1.0, None)],
            },
            MissileMoverDef {
                up_to_range: None,
                phases: vec![
                    phase(Some(0.25), 0.0, 0.25, Some(1.25)),
                    phase(None, 0.25, 2.0, None),
                ],
            },
        ]
    }

    fn missile(weapon: &WeaponSpecDef) -> bool {
        weapon.projectile_speed.is_some()
    }

    fn instant(weapon: &WeaponSpecDef) -> bool {
        weapon.projectile_speed.is_none()
    }

    /// The field refused once a shipped missile weapon carries `movers()` changed by `edit`,
    /// with its speed set to 2, the list's top speed.
    fn refused(
        edit: impl FnOnce(&mut Vec<MissileMoverDef>),
    ) -> Result<String, Box<dyn std::error::Error>> {
        let mut list = movers();
        edit(&mut list);
        refused_field(missile, |weapon| {
            weapon.projectile_speed = Some(2.0);
            weapon.missile_movers = list;
        })
    }

    #[test]
    fn a_well_formed_list_is_accepted_and_an_omitted_one_reads_empty() -> TestResult {
        assert_eq!(refused(|_| {})?, "accepted");
        let text = include_str!("../../../../assets/catalog/units.ron");
        let file: CatalogFile = ron::from_str(text)?;
        // A row whose text authors no movers: its block, from its slug to the next, never names
        // the field (plan `2026-11-28-broodlings` WP2 gave the first missile row movers).
        let authors_none = |slug: &str| {
            let start = text.find(&format!("slug: \"{slug}\"")).unwrap_or(0);
            let rest = &text[start + 1..];
            let block = rest.find("slug: \"").map_or(rest, |end| &rest[..end]);
            !block.contains("missile_movers")
        };
        let unit = file
            .units
            .into_iter()
            .find(|unit| {
                unit.ground_weapon.as_ref().is_some_and(missile) && authors_none(&unit.slug)
            })
            .ok_or("a shipped missile ground weapon that authors no movers")?;
        let weapon = unit.ground_weapon.as_ref().ok_or("picked above")?;
        assert_eq!(weapon.missile_movers.len(), 0, "omitted reads empty");
        Ok(())
    }

    #[test]
    fn an_instant_weapon_launches_no_missile_to_move() -> TestResult {
        let field = refused_field(instant, |weapon| weapon.missile_movers = movers())?;
        assert!(field.ends_with(".missile_movers"), "{field}");
        Ok(())
    }

    #[test]
    fn every_phase_rule_names_its_field() -> TestResult {
        let cases: [(&str, Edit); 9] = [
            (".missile_movers[0].phases", |l| l[0].phases.clear()),
            (".missile_movers[1].phases[1].max_speed", |l| {
                l[1].phases[1].max_speed = 0.0;
            }),
            (".missile_movers[1].phases[1].acceleration", |l| {
                l[1].phases[1].acceleration = -0.1;
            }),
            (".missile_movers[1].phases[0].speed", |l| {
                l[1].phases[0].speed = Some(-0.1);
            }),
            (".missile_movers[1].phases[0].speed", |l| {
                l[1].phases[0].speed = Some(0.5);
            }),
            (".missile_movers[1].phases[0].ends", |l| {
                l[1].phases[0].ends = None;
            }),
            (".missile_movers[1].phases[1].ends", |l| {
                l[1].phases[1].ends = Some(PhaseEndDef::Flown(3.0));
            }),
            (".missile_movers[1].phases[0].ends", |l| {
                l[1].phases[0].ends = Some(PhaseEndDef::Flown(0.0));
            }),
            (".missile_movers[1].phases[1].ends", |l| {
                l[1].phases.insert(1, phase(None, 0.25, 2.0, Some(1.0)));
            }),
        ];
        for (expected, edit) in cases {
            let field = refused(edit)?;
            assert!(field.ends_with(expected), "{expected}: {field}");
        }
        Ok(())
    }

    /// A throw along `vector` with no bands and no gravity.
    fn throw(vector: (f32, f32, f32)) -> ThrowDef {
        ThrowDef {
            vector,
            yaw_band: None,
            pitch_band: None,
            gravity: 0.0,
        }
    }

    /// A band from `inner` to `outer` degrees.
    const fn band(inner: f32, outer: f32) -> AngleBandDef {
        AngleBandDef { inner, outer }
    }

    /// T-8 of plan `2026-11-27-missile-throws-and-escorts` (D-1): a throw on a phase with a
    /// `Flown` end that is not the last, with bands, gravity and a turn-limited guidance phase
    /// after it, is accepted; each refusal names its field: a zero or vertical vector, an empty
    /// or inverted band or one above 90°, a throw on the last phase, a throw with a `Remaining`
    /// end, a turn rate on a throw, a turn rate of 180° or more or not above zero, and two
    /// banded phases in one mover.
    #[test]
    fn every_throw_and_turn_rule_names_its_field() -> TestResult {
        let accepted: [Edit; 2] = [
            |l| {
                l[1].phases[0].throw = Some(ThrowDef {
                    yaw_band: Some(band(65.0, 75.0)),
                    pitch_band: Some(band(5.0, 45.0)),
                    gravity: 0.01568,
                    ..throw((0.0, -1.0, 0.0))
                });
                l[1].phases[1].turn_rate = Some(20.12);
            },
            |l| {
                l[1].phases[0].throw = Some(throw((1.75, -1.25, -0.7)));
                l[1].phases[1].turn_rate = Some(179.9);
            },
        ];
        for edit in accepted {
            assert_eq!(refused(edit)?, "accepted");
        }
        let cases: [(&str, Edit); 14] = [
            (".missile_movers[1].phases[0].throw.vector", |l| {
                l[1].phases[0].throw = Some(throw((0.0, 0.0, 0.0)));
            }),
            (".missile_movers[1].phases[0].throw.vector", |l| {
                l[1].phases[0].throw = Some(throw((0.0, 0.0, 1.0)));
            }),
            (".missile_movers[1].phases[0].throw.vector.y", |l| {
                l[1].phases[0].throw = Some(throw((0.0, f32::NAN, 0.0)));
            }),
            (".missile_movers[1].phases[0].throw.yaw_band.inner", |l| {
                l[1].phases[0].throw = Some(ThrowDef {
                    yaw_band: Some(band(0.0, 10.0)),
                    ..throw((0.0, -1.0, 0.0))
                });
            }),
            (".missile_movers[1].phases[0].throw.yaw_band", |l| {
                l[1].phases[0].throw = Some(ThrowDef {
                    yaw_band: Some(band(20.0, 10.0)),
                    ..throw((0.0, -1.0, 0.0))
                });
            }),
            (".missile_movers[1].phases[0].throw.pitch_band", |l| {
                l[1].phases[0].throw = Some(ThrowDef {
                    pitch_band: Some(band(10.0, 91.0)),
                    ..throw((0.0, -1.0, 0.0))
                });
            }),
            (".missile_movers[1].phases[0].throw.gravity", |l| {
                l[1].phases[0].throw = Some(ThrowDef {
                    gravity: -1.0,
                    ..throw((0.0, -1.0, 0.0))
                });
            }),
            (".missile_movers[1].phases[1].throw", |l| {
                l[1].phases[1].throw = Some(throw((0.0, -1.0, 0.0)));
            }),
            (".missile_movers[1].phases[0].ends", |l| {
                l[1].phases[0] = phase_remaining(0.0, 0.25, 4.0);
                l[1].phases[0].throw = Some(throw((0.0, -1.0, 0.0)));
            }),
            (".missile_movers[1].phases[0].turn_rate", |l| {
                l[1].phases[0].throw = Some(throw((0.0, -1.0, 0.0)));
                l[1].phases[0].turn_rate = Some(10.0);
            }),
            (".missile_movers[1].phases[1].turn_rate", |l| {
                l[1].phases[1].turn_rate = Some(180.0);
            }),
            (".missile_movers[1].phases[1].turn_rate", |l| {
                l[1].phases[1].turn_rate = Some(0.0);
            }),
            (".missile_movers[1].phases[1].turn_rate", |l| {
                l[1].phases[1].turn_rate = Some(-5.0);
            }),
            (".missile_movers[1].phases", |l| {
                let banded = Some(ThrowDef {
                    yaw_band: Some(band(65.0, 75.0)),
                    ..throw((0.0, -1.0, 0.0))
                });
                l[1].phases[0].throw = banded;
                l[1].phases.insert(1, phase(None, 0.25, 2.0, Some(2.0)));
                l[1].phases[1].throw = banded;
            }),
        ];
        for (expected, edit) in cases {
            let field = refused(edit)?;
            assert!(field.ends_with(expected), "{expected}: {field}");
        }
        Ok(())
    }

    /// T-10 (D-1): a phase's throw and turn rate read in their RON forms, the throw's bands and
    /// gravity optional, and an unknown field of a throw or band is refused.
    #[test]
    fn a_throw_reads_its_ron_forms_and_refuses_unknown_fields() -> TestResult {
        let full = "(speed: Some(0.448), acceleration: 0.0, max_speed: 0.448, ends: Some(Flown(3.0)), \
                    throw: Some((vector: (0.0, -1.0, 0.0), yaw_band: Some((inner: 64.995, outer: 74.9926)), \
                    pitch_band: Some((inner: 4.9987, outer: 45.0)), gravity: 0.0)))";
        let read: MissilePhaseDef = ron::from_str(full)?;
        let thrown = read.throw.ok_or("the throw reads")?;
        assert_eq!(thrown.vector, (0.0, -1.0, 0.0));
        assert!(thrown.yaw_band.is_some() && thrown.pitch_band.is_some());
        let short = "(speed: None, acceleration: 0.0, max_speed: 1.0, ends: Some(Flown(1.0)), \
                     throw: Some((vector: (0.8, -1.0, 0.75))), turn_rate: Some(20.12))";
        let read: MissilePhaseDef = ron::from_str(short)?;
        assert_eq!(read.turn_rate, Some(20.12));
        assert!(read
            .throw
            .is_some_and(|t| t.yaw_band.is_none() && t.gravity == 0.0));
        for stale in [
            "(speed: None, acceleration: 0.0, max_speed: 1.0, ends: None, throw: Some((vector: (0.0, -1.0, 0.0), yaw: 1.0)))",
            "(speed: None, acceleration: 0.0, max_speed: 1.0, ends: None, throw: Some((vector: (0.0, -1.0, 0.0), yaw_band: Some((inner: 1.0, outer: 2.0, side: 1.0)))))",
        ] {
            assert!(ron::from_str::<MissilePhaseDef>(stale).is_err(), "{stale}");
        }
        Ok(())
    }

    /// M-5 (D-4): a target-relative end is accepted alone, after a `Flown` end and before a
    /// nearer one; each rule it must keep is refused under `….ends`, and an end on the last
    /// phase is refused whichever its reference.
    #[test]
    fn every_target_relative_end_rule_names_its_field() -> TestResult {
        let accepted: [Edit; 3] = [
            |l| l[1].phases[0] = phase_remaining(0.0, 0.25, 4.0),
            |l| l[1].phases.insert(1, phase_remaining(0.25, 2.0, 4.0)),
            |l| {
                l[1].phases[0] = phase_remaining(0.0, 0.25, 4.0);
                l[1].phases.insert(1, phase_remaining(0.25, 2.0, 1.0));
            },
        ];
        for edit in accepted {
            assert_eq!(refused(edit)?, "accepted");
        }
        let cases: [(&str, Edit); 6] = [
            (".missile_movers[1].phases[0].ends", |l| {
                l[1].phases[0] = phase_remaining(0.0, 0.25, 0.0);
            }),
            (".missile_movers[1].phases[0].ends", |l| {
                l[1].phases[0] = phase_remaining(0.0, 0.25, -1.0);
            }),
            (".missile_movers[1].phases[1].ends", |l| {
                l[1].phases[1].ends = Some(PhaseEndDef::Remaining(1.0));
            }),
            // Consecutive `Remaining` ends must come nearer the target.
            (".missile_movers[1].phases[1].ends", |l| {
                l[1].phases[0] = phase_remaining(0.0, 0.25, 4.0);
                l[1].phases.insert(1, phase_remaining(0.25, 2.0, 4.0));
            }),
            (".missile_movers[1].phases[1].ends", |l| {
                l[1].phases[0] = phase_remaining(0.0, 0.25, 2.0);
                l[1].phases.insert(1, phase_remaining(0.25, 2.0, 3.0));
            }),
            // A path flown cannot follow a distance to the target.
            (".missile_movers[1].phases[1].ends", |l| {
                l[1].phases[0] = phase_remaining(0.0, 0.25, 2.0);
                l[1].phases.insert(1, phase(None, 0.25, 2.0, Some(5.0)));
            }),
        ];
        for (expected, edit) in cases {
            let field = refused(edit)?;
            assert!(field.ends_with(expected), "{expected}: {field}");
        }
        Ok(())
    }

    /// M-5 (D-2): a mover or phase with a field it does not know, the stale `ends_after` among
    /// them, is refused when read, never read as a default.
    #[test]
    fn a_stale_or_unknown_mover_field_is_refused() {
        let phase = "(speed: Some(1.0), acceleration: 0.0, max_speed: 1.0, ends: None)";
        assert!(
            ron::from_str::<MissilePhaseDef>(phase).is_ok(),
            "premise: {phase}"
        );
        for stale in [
            "(speed: Some(1.0), acceleration: 0.0, max_speed: 1.0, ends_after: None)",
            "(speed: Some(1.0), acceleration: 0.0, max_speed: 1.0, ends_after: Some(1.0))",
            "(speed: Some(1.0), acceleration: 0.0, max_speed: 1.0, ends: None, blend: 1.0)",
        ] {
            assert!(ron::from_str::<MissilePhaseDef>(stale).is_err(), "{stale}");
        }
        let mover = format!("(up_to_range: None, phases: [{phase}])");
        assert!(
            ron::from_str::<MissileMoverDef>(&mover).is_ok(),
            "premise: {mover}"
        );
        let unknown = format!("(up_to_range: None, if_range_lte: None, phases: [{phase}])");
        assert!(
            ron::from_str::<MissileMoverDef>(&unknown).is_err(),
            "{unknown}"
        );
    }

    #[test]
    fn every_band_rule_names_its_field() -> TestResult {
        let cases: [(&str, Edit); 6] = [
            (".missile_movers[1].up_to_range", |l| {
                l[1].up_to_range = Some(3.0);
            }),
            (".missile_movers[0].up_to_range", |l| {
                l[0].up_to_range = None;
            }),
            (".missile_movers[0].up_to_range", |l| {
                l[0].up_to_range = Some(-1.0);
            }),
            (".missile_movers[1].up_to_range", |l| {
                l[1].up_to_range = Some(0.5);
                l.push(MissileMoverDef {
                    up_to_range: None,
                    phases: vec![phase(Some(1.0), 0.0, 1.0, None)],
                });
            }),
            (".missile_movers", |l| {
                for _ in 0..3 {
                    l.insert(
                        0,
                        MissileMoverDef {
                            up_to_range: Some(0.5),
                            phases: vec![phase(Some(1.0), 0.0, 1.0, None)],
                        },
                    );
                }
            }),
            (".missile_movers[1].phases", |l| {
                let mut phases: Vec<MissilePhaseDef> = (1_u8..=4)
                    .map(|n| phase(None, 0.25, 2.0, Some(f32::from(n))))
                    .collect();
                phases.push(phase(None, 0.25, 2.0, None));
                l[1].phases = phases;
            }),
        ];
        for (expected, edit) in cases {
            let field = refused(edit)?;
            assert!(field.ends_with(expected), "{expected}: {field}");
        }
        Ok(())
    }

    #[test]
    fn the_speed_of_a_weapon_with_movers_is_their_top_speed() -> TestResult {
        let list = movers();
        let field = refused_field(missile, |weapon| {
            weapon.projectile_speed = Some(1.5);
            weapon.missile_movers = list;
        })?;
        assert!(field.ends_with(".projectile_speed"), "{field}");
        Ok(())
    }
}

/// Frontal arc rules (plan `2026-11-05-sc2-deviation-fixes` `WP8c`, B-19): an authored arc is
/// wider than 0 and at most 180 degrees, finite, centred on the target, and resolves to half
/// its width as a binary angle.
#[cfg(test)]
mod splash_arc_tests {
    use crate::catalog::{CatalogFile, SplashShapeDef, SplashSpecDef, UnitArchetypeDef};
    use crate::error::SimCoreError;
    use sim_types::{
        SimAngle, SplashArc, SplashImpact, SplashLineAxis, SplashLineOrigin, SplashShape,
    };

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// The first shipped unit row with a target-centred splash weapon; it validates as authored.
    fn splash_unit() -> Result<UnitArchetypeDef, Box<dyn std::error::Error>> {
        let file: CatalogFile =
            ron::from_str(include_str!("../../../../assets/catalog/units.ron"))?;
        let unit = file
            .units
            .into_iter()
            .find(|unit| {
                unit.weapon.as_ref().is_some_and(|weapon| {
                    weapon
                        .splash
                        .as_ref()
                        .is_some_and(|splash| splash.impact == SplashImpact::Target)
                })
            })
            .ok_or("the shipped catalog has a target-centred splash weapon")?;
        unit.validate()?;
        Ok(unit)
    }

    /// The field validation refuses after `edit` changes the unit's splash, or a description
    /// of the result when it refuses no field.
    fn refused_field(
        edit: impl FnOnce(&mut SplashSpecDef),
    ) -> Result<String, Box<dyn std::error::Error>> {
        let mut unit = splash_unit()?;
        let splash = unit
            .weapon
            .as_mut()
            .and_then(|weapon| weapon.splash.as_mut())
            .ok_or("chosen for it")?;
        edit(splash);
        Ok(match unit.validate() {
            Err(SimCoreError::CatalogInvalidValue { field, .. }) => field,
            other => format!("not a field refusal: {other:?}"),
        })
    }

    #[test]
    fn b19_an_authored_arc_resolves_to_half_its_width() -> TestResult {
        // Half the width in binary units, 65,536 to the turn: 90°, 22.5° and 45°.
        for (degrees, half) in [(180.0_f32, 16_384_u16), (45.0, 4_096), (90.0, 8_192)] {
            let def: SplashSpecDef = ron::from_str(&format!(
                "(zones: [(radius: 2.0, fraction: 0.33)], shape: Arc(arc_deg: {degrees:?}))"
            ))?;
            assert_eq!(
                def.shape.resolve(),
                SplashShape::Arc(SplashArc {
                    half_angle: SimAngle::from_raw(half)
                }),
                "{degrees}"
            );
        }
        Ok(())
    }

    #[test]
    fn b19_an_arc_up_to_180_degrees_is_accepted() -> TestResult {
        for arc_deg in [180.0_f32, 45.0, 0.5] {
            let field = refused_field(|splash| splash.shape = SplashShapeDef::Arc { arc_deg })?;
            assert!(
                field.starts_with("not a field refusal: Ok"),
                "{arc_deg}: {field}"
            );
        }
        Ok(())
    }

    #[test]
    fn b19_an_arc_of_no_width_beyond_180_degrees_or_not_finite_is_refused() -> TestResult {
        for arc_deg in [0.0_f32, -45.0, 180.5, 360.0, f32::NAN, f32::INFINITY] {
            let field = refused_field(|splash| splash.shape = SplashShapeDef::Arc { arc_deg })?;
            assert!(
                field.ends_with("splash.shape.arc_deg"),
                "{arc_deg}: {field}"
            );
        }
        Ok(())
    }

    /// Plan `2026-12-15-hellbat-archon-battlecruiser` V-1: an arc at the attacker (the
    /// Hellbat's `HellionTankSearch`, a `CEffectEnumArea` at the source unit) is accepted and
    /// faces along the attacker's heading; a line at the attacker is still refused.
    #[test]
    fn an_attacker_centred_arc_is_accepted_and_a_line_refused() -> TestResult {
        let field = refused_field(|splash| {
            splash.shape = SplashShapeDef::Arc { arc_deg: 45.0 };
            splash.impact = SplashImpact::Attacker;
            splash.offset_by_unit_radius = false;
        })?;
        assert!(field.starts_with("not a field refusal: Ok"), "{field}");
        let field = refused_field(|splash| {
            splash.shape = SplashShapeDef::Line {
                origin: SplashLineOrigin::Attacker,
                axis: SplashLineAxis::Along,
                offsets: vec![1.0],
                period_ticks: 0,
                count: None,
            };
            splash.impact = SplashImpact::Attacker;
            splash.offset_by_unit_radius = false;
        })?;
        assert!(field.ends_with("splash.impact"), "{field}");
        Ok(())
    }
}

#[cfg(test)]
mod cast_stopping_flag_tests {
    //! Plan `2026-12-07-ability-no-deceleration` P-7: the cast-stopping flags only on a targeted
    //! cast. Plan `2026-12-14-cast-facing` P-9: the cast facing arc between 0 and 360 degrees,
    //! and non-zero only on a targeted effect cast or a switch into a zoned mode.
    use crate::catalog::{CatalogFile, UnitArchetypeDef};
    use crate::error::SimCoreError;
    use sim_types::{AbilityEffectSpec, AbilitySpec, AbilityTargetKind, OverclockSpec, SimScalar};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn shipped_units() -> Result<Vec<UnitArchetypeDef>, Box<dyn std::error::Error>> {
        let file: CatalogFile =
            ron::from_str(include_str!("../../../../assets/catalog/units.ron"))?;
        Ok(file.units)
    }

    /// Both ability lists of `unit`.
    fn abilities(unit: &mut UnitArchetypeDef) -> impl Iterator<Item = &mut AbilitySpec> {
        unit.abilities
            .iter_mut()
            .chain(unit.capabilities.abilities.iter_mut())
    }

    /// The field validation refuses on `unit` after `edit` changes its first ability `pick`
    /// chooses, "accepted" when the unit validates.
    fn refused_field(
        mut unit: UnitArchetypeDef,
        pick: impl Fn(&AbilitySpec) -> bool,
        edit: impl Fn(&mut AbilitySpec),
    ) -> Result<String, Box<dyn std::error::Error>> {
        unit.validate()?;
        edit(abilities(&mut unit).find(|a| pick(a)).ok_or("picked")?);
        Ok(match unit.validate() {
            Err(SimCoreError::CatalogInvalidValue { field, .. }) => field,
            Ok(()) => "accepted".to_owned(),
            Err(other) => format!("not a field refusal: {other}"),
        })
    }

    /// The first shipped unit with an ability `pick` chooses.
    fn shipped_with(
        pick: impl Fn(&AbilitySpec) -> bool,
    ) -> Result<UnitArchetypeDef, Box<dyn std::error::Error>> {
        shipped_units()?
            .into_iter()
            .find(|unit| {
                unit.abilities
                    .iter()
                    .chain(&unit.capabilities.abilities)
                    .any(&pick)
            })
            .ok_or_else(|| "no shipped ability has the picked property".into())
    }

    fn toggle(ability: &AbilitySpec) -> bool {
        ability.target_kind == AbilityTargetKind::ToggleMode
    }

    fn instant(ability: &AbilitySpec) -> bool {
        ability.target_kind == AbilityTargetKind::InstantSelf
    }

    /// A shipped unit given a valid instant ability (no shipped unit row carries one).
    fn with_instant() -> Result<UnitArchetypeDef, Box<dyn std::error::Error>> {
        let mut unit = shipped_units()?
            .into_iter()
            .next()
            .ok_or("unit catalog empty")?;
        unit.abilities.push(AbilitySpec {
            name: "validation-fixture".into(),
            target_kind: AbilityTargetKind::InstantSelf,
            energy_cost: SimScalar::ZERO,
            cooldown_ticks: 1,
            cast_range: SimScalar::ZERO,
            effect: AbilityEffectSpec::Overclock(OverclockSpec {
                hp_cost: SimScalar::ZERO,
                duration_ticks: 1,
                speed_multiplier: SimScalar::ONE,
                attack_rate_multiplier: SimScalar::ONE,
            }),
            leave_name: None,
            cast_backswing_ticks: 0,
            single_caster: true,
            target_filter: None,
            origin: None,
            usage: sim_types::AbilityUsage::default(),
            stops_without_deceleration: false,
            casts_while_moving: false,
            facing_arc_deg: SimScalar::ZERO,
            transient: false,
            channel: None,
            prep_ticks: 0,
            range_slop: SimScalar::ZERO,
            uninterruptible: false,
            silences_weapons: false,
            finish_ticks: 0,
        });
        Ok(unit)
    }

    #[test]
    fn either_flag_on_a_mode_toggle_or_an_instant_ability_is_refused() -> TestResult {
        type Unit = Result<UnitArchetypeDef, Box<dyn std::error::Error>>;
        type Build = fn() -> Unit;
        type Pick = fn(&AbilitySpec) -> bool;
        let cases: [(Build, Pick); 2] =
            [(|| shipped_with(toggle), toggle), (with_instant, instant)];
        for (unit, pick) in cases {
            let field = refused_field(unit()?, pick, |a| a.stops_without_deceleration = true)?;
            assert!(field.ends_with(".stops_without_deceleration"), "{field}");
            let field = refused_field(unit()?, pick, |a| a.casts_while_moving = true)?;
            assert!(field.ends_with(".casts_while_moving"), "{field}");
        }
        Ok(())
    }

    /// Plan `2026-12-15-hellbat-archon-battlecruiser` D-7, D-8: a prep or a finish hold only on a
    /// targeted effect cast without a channel; a range slop at least 0 and only with a prep;
    /// `uninterruptible` only with a prep or a finish. The shipped cannon validates.
    #[test]
    fn a_cast_hold_is_checked() -> TestResult {
        type Unit = Result<UnitArchetypeDef, Box<dyn std::error::Error>>;
        type Build = fn() -> Unit;
        type Pick = fn(&AbilitySpec) -> bool;
        let cases: [(Build, Pick); 2] =
            [(|| shipped_with(toggle), toggle), (with_instant, instant)];
        for (unit, pick) in cases {
            let field = refused_field(unit()?, pick, |a| a.prep_ticks = 3)?;
            assert!(field.ends_with(".prep_ticks"), "{field}");
            let field = refused_field(unit()?, pick, |a| a.finish_ticks = 3)?;
            assert!(field.ends_with(".finish_ticks"), "{field}");
        }
        let held = |ability: &AbilitySpec| ability.prep_ticks > 0;
        let unit = || shipped_with(held);
        assert_eq!(refused_field(unit()?, held, |_| {})?, "accepted");
        let field = refused_field(unit()?, held, |a| a.range_slop = -SimScalar::ONE)?;
        assert!(field.ends_with(".range_slop"), "{field}");
        let field = refused_field(unit()?, held, |a| a.prep_ticks = 0)?;
        assert!(field.ends_with(".range_slop"), "{field}");
        let field = refused_field(unit()?, held, |a| {
            a.prep_ticks = 0;
            a.range_slop = SimScalar::ZERO;
        })?;
        assert!(field.ends_with(".uninterruptible"), "{field}");
        let channelled = |ability: &AbilitySpec| ability.channel.is_some();
        let field = refused_field(shipped_with(channelled)?, channelled, |a| a.prep_ticks = 3)?;
        assert!(field.ends_with(".prep_ticks"), "{field}");
        Ok(())
    }

    /// A targeted effect cast: an effect tree aimed at a point or a unit.
    fn effect_cast(ability: &AbilitySpec) -> bool {
        ability.is_targeted_cast() && matches!(ability.effect, AbilityEffectSpec::Effect(_))
    }

    /// The switch into a zoned mode: validation lets exactly one `ToggleMode` ability with a
    /// positive cast range enter a zone (`catalog::modes`).
    fn zoned_switch(ability: &AbilitySpec) -> bool {
        toggle(ability) && ability.cast_range > SimScalar::ZERO
    }

    fn placed_structure(ability: &AbilitySpec) -> bool {
        matches!(ability.effect, AbilityEffectSpec::PlaceStructure(_))
    }

    /// A toggle that enters no zone.
    fn plain_toggle(ability: &AbilitySpec) -> bool {
        toggle(ability) && !zoned_switch(ability)
    }

    fn arc(degrees: i32) -> impl Fn(&mut AbilitySpec) {
        move |a: &mut AbilitySpec| a.facing_arc_deg = SimScalar::from_i32(degrees)
    }

    #[test]
    fn a_facing_arc_outside_zero_to_a_full_circle_is_refused() -> TestResult {
        for degrees in [-1, 361, 720] {
            let field = refused_field(shipped_with(effect_cast)?, effect_cast, arc(degrees))?;
            assert!(field.ends_with(".facing_arc_deg"), "{degrees}: {field}");
        }
        Ok(())
    }

    /// A teleport aimed at a point (plan `2026-12-14-cast-facing` Amendment 1).
    fn point_teleport(ability: &AbilitySpec) -> bool {
        ability.is_point_teleport()
    }

    #[test]
    fn a_facing_arc_is_accepted_on_effect_casts_point_teleports_and_zoned_switches() -> TestResult {
        for degrees in [0, 15, 180, 360] {
            let picks: [fn(&AbilitySpec) -> bool; 3] = [effect_cast, point_teleport, zoned_switch];
            for pick in picks {
                let field = refused_field(shipped_with(pick)?, pick, arc(degrees))?;
                assert_eq!(field, "accepted", "{degrees}");
            }
        }
        Ok(())
    }

    #[test]
    fn a_non_zero_facing_arc_elsewhere_is_refused_and_zero_accepted() -> TestResult {
        type Unit = Result<UnitArchetypeDef, Box<dyn std::error::Error>>;
        type Build = fn() -> Unit;
        type Pick = fn(&AbilitySpec) -> bool;
        let cases: [(Build, Pick); 3] = [
            (|| shipped_with(plain_toggle), plain_toggle),
            (with_instant, instant),
            (|| shipped_with(placed_structure), placed_structure),
        ];
        for (unit, pick) in cases {
            let field = refused_field(unit()?, pick, arc(90))?;
            assert!(field.ends_with(".facing_arc_deg"), "{field}");
            assert_eq!(refused_field(unit()?, pick, arc(0))?, "accepted");
        }
        Ok(())
    }

    #[test]
    fn either_flag_on_a_targeted_cast_is_accepted() -> TestResult {
        let targeted = |a: &AbilitySpec| a.is_targeted_cast();
        for (stops, moving) in [(true, false), (false, true), (true, true), (false, false)] {
            let field = refused_field(shipped_with(targeted)?, targeted, |a| {
                a.stops_without_deceleration = stops;
                a.casts_while_moving = moving;
            })?;
            assert_eq!(field, "accepted", "{stops} {moving}");
        }
        Ok(())
    }
}

/// Permanent cloak (plan `2026-12-09-permanent-cloak-and-thor-modes` D-1, P-4): a permanently
/// cloaked row authors no cloaked mode, and the refusal is typed and names the offending mode.
#[cfg(test)]
mod permanent_cloak_tests {
    use super::UnitArchetypeDef;
    use crate::catalog::{CatalogError, CatalogFile};
    use crate::error::SimCoreError;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// The shipped row `slug` (a test may name a row by slug).
    fn row(slug: &str) -> Result<UnitArchetypeDef, Box<dyn std::error::Error>> {
        let file: CatalogFile =
            ron::from_str(include_str!("../../../../assets/catalog/units.ron"))?;
        Ok(file
            .units
            .into_iter()
            .find(|unit| unit.slug == slug)
            .ok_or("a shipped row")?)
    }

    #[test]
    fn the_shipped_permanently_cloaked_rows_validate() -> TestResult {
        for slug in ["shadow_visitor", "stealth_eye_orb"] {
            let unit = row(slug)?;
            assert!(unit.permanently_cloaked, "{slug}");
            unit.validate()?;
        }
        Ok(())
    }

    #[test]
    fn a_permanently_cloaked_row_with_a_cloaked_mode_is_refused() -> TestResult {
        // The Ghost analogue authors its cloak as the mode `cloaked`.
        let mut unit = row("specter_android")?;
        unit.validate()?;
        unit.permanently_cloaked = true;
        assert_eq!(
            unit.validate(),
            Err(SimCoreError::SpellCatalog(
                CatalogError::PermanentCloakWithCloakedMode {
                    definition: "specter_android".into(),
                    mode: "cloaked".into(),
                }
            ))
        );
        Ok(())
    }
}
