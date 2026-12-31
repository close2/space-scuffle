//! The Bevy side of the effect system: loading, event wiring, the per-frame build and lights.
//!
//! # Responsibility
//! - [`load_effect_catalog`] reads the vocabulary at startup (from [`EffectCatalogSource`], or
//!   `catalog/effects.ron` under the assets root), resolves the units' presentation blocks and
//!   sizes the [`EffectRuntime`]; a failure is logged and exits the app (charter §1.2).
//! - [`spawn_effects_from_events`] turns each admitted [`CombatVisualEvent`] into an effect
//!   spawn through [`UnitEffectTables`]: a `SplashVisual` spawns its weapon's `splash` effect
//!   sized by its zones; a tracer, beam, projectile or melee event spawns its weapon's `impact`
//!   effect where it lands; a `BubbleShatter` spawns the dead unit's `death` effect, sized by
//!   its radius, where it stood (plan WP9), and the legacy glass shatter is then left out
//!   ([`replaces_shatter`]); a `SpellImpact` lays its ability's missile impact where the
//!   simulation ran it (`effects::areas::lay_spell_impact`); a `Teleport` lays the vocabulary's
//!   departure and arrival looks (`effects::teleport::lay_teleport`). A tracer, beam or projectile also spawns its weapon's `travel`
//!   effect along the shot's line from the muzzle to where it lands ([`travel_request`], plan
//!   WP11), and the legacy combat card of an event whose unit names its weapon's looks is left
//!   out ([`replaces_legacy`]). An instant hit's, a blow's or a projectile's point is first
//!   moved from the struck unit's centre to its bubble's near surface (`effects::struck`, the
//!   bubble found by the struck entity's id), so the slug, the beam, the projectile and the
//!   impact meet the glass instead of being drawn inside it or below a flyer; a projectile's
//!   start is moved onto its shooter's bubble the same way, found by the shooter's id (B-133).
//! - [`spawn_mode_trails`] lays the `moving` effect of a unit that moves in a mode naming one
//!   (a burrowed unit's ground-disturbance trail, plan Amendment 2, R5), where the viewer sees
//!   the ground, at the effect's `repeat` period.
//! - [`build_effect_frame`] ages the effects to `Time<Virtual>` and rebuilds the frame for the
//!   active 3D camera; [`apply_effect_lights`] writes the frame's lights into the pooled
//!   point-light entities.
//!
//! # Fog (plan D-5)
//! Events arrive already admitted by `BattleFog::reveals`, judged where they land
//! (`CombatEventVisual::anchor`). Every effect here is anchored at that landing point (a
//! splash's centre, a line's first search point, a shot's impact or arrival); none is
//! anchored at the source, so an undetected attacker is never drawn. A line is admitted point
//! by point: it spawns once from any admitted search point and draws only at the points the
//! viewer sees ([`LineAssembly`], plan Amendment 2, R6), so an undetected burrowed attacker's
//! line shows wherever it is seen, from its first point on. A death is anchored where the unit
//! stood, which is where the fog judged it. A shot's travel starts at its muzzle, but it is
//! admitted with its event where it lands and cut where the viewer stops seeing its path
//! ([`shot_clip`], plan WP11): a shot out of the fog is drawn from the fog's edge on. Its
//! source is not drawn, only the light of its round; as in `StarCraft II`, a cloaked attacker's
//! shots are seen (the legacy cards drew them from the source too).
//!
//! # Invariants
//! - Without effects named in data, nothing is spawned and nothing new is drawn.
//! - The steady state allocates nothing: events are read in place, the runtime's buffers are
//!   retained, and the light pool's entities exist from startup.

use super::binding::BoundValues;
use super::catalog::schema::{Binding, EventKind};
use super::catalog::{EffectCatalog, ShotReach, UnitEffectTables, EFFECTS_CATALOG_PATH};
use super::ground::EffectGround;
use super::particles::LineClip;
use super::placement::WorldLine;
use super::render::EffectCatalogVersion;
use super::runtime::{CameraView, EffectRuntime, SpawnRequest, NO_CLIP};
use crate::vfx::{CombatLightEffect, CombatVisualEvent};
use crate::{CatalogResource, ResolvedAssetsRoot};
use bevy::prelude::*;
use sim_types::snapshot::CombatEventVisual;
use sim_types::EffectSource;
use std::path::PathBuf;

/// An explicit vocabulary file, replacing the shipped `catalog/effects.ron` (tests and tools).
#[derive(Resource, Debug, Clone, PartialEq, Eq)]
pub struct EffectCatalogSource(pub PathBuf);

/// The pooled point lights of the `Light` block, spawned hidden at load when any effect has a
/// light layer (none otherwise).
#[derive(Resource, Debug, Clone, Default, PartialEq, Eq)]
pub struct EffectLightPool {
    /// The light entities.
    pub lights: Vec<Entity>,
}

/// Marks a pooled effect light.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct EffectLight;

/// Reads the vocabulary and the units' blocks, sizes the runtime and spawns the light pool.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn load_effect_catalog(
    mut commands: Commands<'_, '_>,
    root: Res<'_, ResolvedAssetsRoot>,
    source: Option<Res<'_, EffectCatalogSource>>,
    units: Option<Res<'_, CatalogResource>>,
    version: Res<'_, EffectCatalogVersion>,
    mut exit: EventWriter<'_, AppExit>,
) {
    let path = source.map_or_else(
        || root.as_path().join(EFFECTS_CATALOG_PATH),
        |source| source.0.clone(),
    );
    let loaded = EffectCatalog::load(&path, root.as_path()).and_then(|catalog| {
        let tables = units.as_ref().map_or_else(
            || Ok(UnitEffectTables::default()),
            |units| UnitEffectTables::build(&units.0, &catalog),
        )?;
        // The held beams' table, sized from the catalog and the effect budget (R2-2).
        let beams = units
            .as_ref()
            .map_or_else(super::beams::HeldBeams::default, |units| {
                super::beams::HeldBeams::with_capacity(super::beams::HeldBeams::capacity_for(
                    &units.0, &catalog,
                ))
            });
        Ok((catalog, tables, beams))
    });
    let (catalog, tables, beams) = match loaded {
        Ok(loaded) => loaded,
        Err(error) => {
            error!("Effect catalog rejected: {error}");
            exit.send(AppExit::error());
            return;
        }
    };
    // The pool exists only when some effect has a light layer, so a vocabulary without lights
    // (the shipped one today) adds no light entity to any scene.
    let uses_lights = catalog.effects.iter().any(|effect| {
        effect
            .layers
            .iter()
            .any(|layer| matches!(layer.block, super::catalog::Block::Light { .. }))
    });
    let lights = (0..if uses_lights {
        catalog.budget.lights
    } else {
        0
    })
        .map(|_| {
            commands
                .spawn((
                    EffectLight,
                    CombatLightEffect,
                    PointLight {
                        intensity: 0.0,
                        shadows_enabled: false,
                        ..default()
                    },
                    Transform::default(),
                    Visibility::Hidden,
                ))
                .id()
        })
        .collect();
    commands.insert_resource(EffectLightPool { lights });
    commands.insert_resource(EffectCatalogVersion(version.0.wrapping_add(1)));
    commands.insert_resource(EffectRuntime::new(&catalog));
    commands.insert_resource(tables);
    commands.insert_resource(beams);
    commands.insert_resource(catalog);
}

/// Snapshot `[x, y, altitude]` as a Bevy world position (Y up).
fn world(position: [f32; 3]) -> Vec3 {
    Vec3::new(position[0], position[2], position[1])
}

/// Merges the admitted search points of one line into one spawn (plan Amendment 2, R6).
///
/// The simulation emits every search point of a line on the same tick, one after another, and
/// the fog admits each by where it lands, so the points a viewer may see arrive consecutively.
/// Each becomes a request for the whole line that sees only its own point; this merges a run of
/// requests for the same line into one whose `seen` mask holds every admitted point. A line
/// whose first point is fogged still shows where the viewer sees it.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LineAssembly {
    pending: Option<SpawnRequest>,
}

/// How far, in world units, two requests' far ends may lie and still be one line. Every
/// search point of a line publishes the same far end; the anchors are not compared, because
/// each is recomputed from its point by the line's spacing, which an unevenly spaced line (the
/// flame line's last search lies a double spacing beyond the one before it) does not hold.
const SAME_LINE_TOLERANCE: f32 = 1e-4;

impl LineAssembly {
    /// Takes `request` and returns what is ready to spawn: a request without a line at once,
    /// a line's request once a request of another line arrives, and nothing while the same
    /// line goes on.
    pub fn push(&mut self, request: SpawnRequest) -> Option<SpawnRequest> {
        let Some(line) = request.line else {
            return Some(request);
        };
        if let Some(pending) = self.pending.as_mut() {
            if let Some(pending_line) = pending.line.as_mut() {
                if pending.effect == request.effect
                    && pending_line.to.distance(line.to) <= SAME_LINE_TOLERANCE
                {
                    pending_line.seen |= line.seen;
                    return None;
                }
            }
        }
        self.pending.replace(request)
    }

    /// The line still being merged, if any; call once the frame's events are read.
    pub fn finish(&mut self) -> Option<SpawnRequest> {
        self.pending.take()
    }
}

/// [`spawn_request_struck`] for an event whose struck bubble is not known: an impact binds
/// [`super::struck::DEFAULT_STRUCK_RADIUS`] as `UnitRadius`.
#[must_use]
pub fn spawn_request(
    event: &CombatEventVisual,
    tables: &UnitEffectTables,
    catalog: &EffectCatalog,
) -> Option<SpawnRequest> {
    spawn_request_struck(event, None, tables, catalog)
}

/// The bubble radius of the unit `source` names, world units, for its hit to bind
/// (`AttackerRadius`); [`super::struck::DEFAULT_STRUCK_RADIUS`] for one the catalog does not have.
fn attacker_radius(tables: &UnitEffectTables, source: EffectSource) -> f32 {
    let radius = tables.muzzle(source.unit_type);
    if radius > 0.0 {
        radius
    } else {
        super::struck::DEFAULT_STRUCK_RADIUS
    }
}

/// The spawn an admitted `event` asks for, if its source unit (or the defaults) names one. A
/// line's search point asks for the whole line seen only at that point; [`LineAssembly`]
/// merges the points of one line.
#[must_use]
pub fn spawn_request_struck(
    event: &CombatEventVisual,
    struck_radius: Option<f32>,
    tables: &UnitEffectTables,
    catalog: &EffectCatalog,
) -> Option<SpawnRequest> {
    let facing = super::struck::hit_facing(event).unwrap_or(0.0);
    let impact = |source: &EffectSource, at: [f32; 3], delay: f32| {
        tables.impact(*source).map(|effect| SpawnRequest {
            effect,
            anchor: world(at),
            bound: BoundValues::default()
                .with(Binding::FlightTime, delay)
                .with(Binding::Facing, facing)
                .with(
                    Binding::UnitRadius,
                    struck_radius.unwrap_or(super::struck::DEFAULT_STRUCK_RADIUS),
                )
                .with(Binding::AttackerRadius, attacker_radius(tables, *source)),
            line: None,
            delay,
        })
    };
    match event {
        CombatEventVisual::SplashVisual {
            center,
            zones,
            line,
            arc,
            source,
            ..
        } => {
            let effect = tables.splash(*source)?;
            let kind = catalog.effect(effect)?.event;
            let mut bound = BoundValues::default()
                .with(Binding::SplashFull, zones[0])
                .with(Binding::SplashMid, zones[1])
                .with(Binding::SplashReach, zones[2]);
            // A frontal arc's splash is drawn within its sector (B-257); every other splash
            // binds neither value and draws its whole disc.
            if let Some(arc) = arc {
                bound.set(Binding::Facing, arc.facing_rad);
                bound.set(Binding::SplashArc, arc.half_angle_rad);
            }
            let mut anchor = world(*center);
            let world_line = match (kind, line) {
                (EventKind::Line, Some(line)) => {
                    // Any search point of the line stands for the whole line: the effect is
                    // anchored at the first point, found back along the line's axis, and sees
                    // only this point until [`LineAssembly`] merges the line's other admitted
                    // points (plan Amendment 2, R6).
                    let to = world(line.to);
                    let axis = (to - world(line.from)).normalize_or_zero();
                    anchor -= axis * line.spacing * f32::from(line.index);
                    bound.set(Binding::LineLength, anchor.distance(to));
                    bound.set(Binding::LineSpacing, line.spacing);
                    Some(WorldLine {
                        from: anchor,
                        to,
                        seen: 1 << line.index.min(63),
                        control: None,
                    })
                }
                _ => None,
            };
            Some(SpawnRequest {
                effect,
                anchor,
                bound,
                line: world_line,
                delay: 0.0,
            })
        }
        // An instant shot's impact waits for its slug to arrive (review 1, E1-1).
        CombatEventVisual::HitscanTracer { to, source, .. }
        | CombatEventVisual::BeamVisual { to, source, .. } => {
            impact(source, *to, tables.impact_delay(*source))
        }
        CombatEventVisual::MeleeSlashVisual { pos, source, .. } => impact(source, *pos, 0.0),
        CombatEventVisual::ProjectileVisual {
            pos,
            vel,
            duration_secs,
            source,
            ..
        } => {
            let flight = duration_secs.unwrap_or(0.0).max(0.0);
            let arrival = [
                pos[0] + vel[0] * flight,
                pos[1] + vel[1] * flight,
                pos[2] + vel[2] * flight,
            ];
            impact(source, arrival, flight)
        }
        CombatEventVisual::BubbleShatter {
            pos,
            radius,
            unit_type,
            ..
        } => tables.death(*unit_type).map(|effect| SpawnRequest {
            effect,
            anchor: world(*pos),
            bound: BoundValues::default()
                .with(Binding::UnitRadius, *radius)
                .with(Binding::UnitHeight, *radius * 2.0),
            line: None,
            delay: 0.0,
        }),
        // A spell missile's impact is the impact of its ability's missile look, laid by
        // `effects::areas::lay_spell_impact`, not by a weapon's tables: it asks for no weapon
        // spawn (plan `2026-11-17-effect-snapshot-identity` D-6). Nor does a teleport, whose
        // looks `effects::teleport::lay_teleport` lays (plan `2026-11-05-sc2-deviation-fixes`
        // Amendment 32, N-32-2).
        CombatEventVisual::SpellImpact { .. } | CombatEventVisual::Teleport { .. } => None,
    }
}

/// Distance in world units between the fog samples [`shot_clip`] takes along a shot.
const SHOT_FOG_STEP: f32 = 0.05;

/// Least distance in world units either side of a shot's path at which [`shot_clip`] asks the
/// fog; a shot's own reach (`Effect::reach`, its widest layers) is used when it is larger.
const SHOT_FOG_HALF_WIDTH: f32 = 0.35;

/// World units a shot's fog cut keeps beyond the last unseen sample: the clip's anti-aliased
/// edge reaches a little past its end (as `areas::CUT_MARGIN`).
const SHOT_FOG_MARGIN: f32 = 0.05;

/// The travel spawn of an admitted weapon `event`, if its source unit's block names a `travel`
/// effect for the weapon (plan WP11): the shot along a line from the muzzle to where it lands,
/// bent through a thrown missile's `bend` ([`WorldLine::bent`]).
///
/// A tracer's or a beam's line starts where the shot leaves its source's bubble (the event
/// publishes the source's centre; the bubble's radius comes from the catalog, at most
/// 0.8 of the shot's length) and ends at the impact; a projectile's runs from where it was
/// launched (the simulation already publishes it on the source's bubble) to where it arrives,
/// and binds its flight time. A melee strike, a splash and a death have no travel.
#[must_use]
pub fn travel_request(
    event: &CombatEventVisual,
    tables: &UnitEffectTables,
    catalog: &EffectCatalog,
) -> Option<SpawnRequest> {
    let (line, flight, source) = match event {
        CombatEventVisual::HitscanTracer {
            from, to, source, ..
        }
        | CombatEventVisual::BeamVisual {
            from, to, source, ..
        } => {
            let (from, to) = (world(*from), world(*to));
            let length = from.distance(to);
            let muzzle = tables.muzzle(source.unit_type).min(0.8 * length);
            let from = from + (to - from).normalize_or_zero() * muzzle;
            (WorldLine::whole(from, to), 0.0, source)
        }
        CombatEventVisual::ProjectileVisual {
            pos,
            vel,
            duration_secs,
            source,
            bend,
            ..
        } => {
            let flight = duration_secs.unwrap_or(0.0).max(0.0);
            let from = world(*pos);
            let to = from + world(*vel) * flight;
            // A thrown missile's travel bends through where its throw ends (plan
            // `2026-11-27-missile-throws-and-escorts` D-6).
            let line = bend.map_or_else(
                || WorldLine::whole(from, to),
                |bend| WorldLine::bent(from, world(bend), to),
            );
            (line, flight, source)
        }
        CombatEventVisual::MeleeSlashVisual { .. }
        | CombatEventVisual::SplashVisual { .. }
        | CombatEventVisual::BubbleShatter { .. }
        | CombatEventVisual::SpellImpact { .. }
        | CombatEventVisual::Teleport { .. } => return None,
    };
    let effect = tables.travel(*source)?;
    catalog.effect(effect)?;
    Some(SpawnRequest {
        effect,
        anchor: line.from,
        bound: BoundValues::default()
            .with(Binding::LineLength, line.path_length())
            .with(Binding::FlightTime, flight),
        line: Some(line),
        delay: 0.0,
    })
}

/// The fog clip of a shot along `line` (Bevy world space) whose layers draw up to `reach`
/// world units from it (`Effect::reach`), for a viewer who sees map point `(x, y)` when
/// `sees(x, y)` (plan WP11, D-5): the shot is admitted where it lands, so it is drawn from its
/// landing point back to where it leaves the viewer's sight, and no further.
///
/// The fog is asked every [`SHOT_FOG_STEP`] from the landing point back towards the muzzle,
/// on the path and at its reach (at least [`SHOT_FOG_HALF_WIDTH`]) either side of it. Returns
/// [`NO_CLIP`] when every sample is seen, and otherwise a clip window along the shot's
/// horizontal direction that starts [`SHOT_FOG_MARGIN`] past the last seen sample before the
/// first unseen one (closer to the landing point). Fail-closed across the path too: unseen
/// ground anywhere within the reach beside the path cuts everything behind it, so a shot running
/// along a fog edge within its reach draws nothing over it (review 1, E1-2 (b)).
///
/// The clip is computed once, when the shot spawns: a projectile flies its flight under the
/// fog of that moment (at most a second or so; recorded in Amendment 25, E1-2 (c)).
#[must_use]
pub fn shot_clip(line: WorldLine, reach: ShotReach, sees: impl Fn(f32, f32) -> bool) -> LineClip {
    if line.control.is_some() {
        return bent_shot_clip(line, reach, sees);
    }
    let along = Vec2::new(line.to.x - line.from.x, line.to.z - line.from.z);
    let length = along.length();
    if length <= SHOT_FOG_STEP {
        return NO_CLIP;
    }
    let axis = along / length;
    let normal = Vec2::new(-axis.y, axis.x);
    let start = Vec2::new(line.from.x, line.from.z);
    // Samples across the path every half cell out to the reach there, so no unseen cell beside
    // the path within the reach is stepped over: the flying layers' reach along the whole path,
    // and the muzzle layers' as well within their reach of the muzzle (review 2, E2-1).
    let seen_at = |distance: f32| {
        let half = if distance <= reach.muzzle {
            reach.muzzle.max(reach.path)
        } else {
            reach.path
        }
        .max(SHOT_FOG_HALF_WIDTH);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a reach of a few world units over half a cell"
        )]
        let across = (half / 0.5).ceil() as i32;
        let point = start + axis * distance;
        (-across..=across).all(|step| {
            #[expect(clippy::cast_precision_loss, reason = "a step below a few dozen")]
            let offset = (step as f32 / across.max(1) as f32) * half;
            let sample = point + normal * offset;
            sees(sample.x, sample.y)
        })
    };
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a shot of at most a few dozen world units over a step of 0.05"
    )]
    let steps = (length / SHOT_FOG_STEP).ceil() as u32;
    for step in 0..=steps {
        #[expect(
            clippy::cast_precision_loss,
            reason = "a step count below a few thousand is exact in f32"
        )]
        let distance = (length - step as f32 * SHOT_FOG_STEP).max(0.0);
        if !seen_at(distance) {
            let cut = (distance + SHOT_FOG_STEP + SHOT_FOG_MARGIN).min(length);
            let origin = axis.dot(start);
            return [axis.x, axis.y, origin + cut, origin + length + 1.0e3];
        }
    }
    NO_CLIP
}

/// Whether map point `point` is seen at `half` world units either side of a shot whose
/// horizontal direction there is `axis` ([`shot_clip`]'s samples across the path: every half
/// cell out to `half`, at least [`SHOT_FOG_HALF_WIDTH`]).
fn seen_across(point: Vec2, axis: Vec2, half: f32, sees: &impl Fn(f32, f32) -> bool) -> bool {
    let half = half.max(SHOT_FOG_HALF_WIDTH);
    let normal = Vec2::new(-axis.y, axis.x);
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a reach of a few world units over half a cell"
    )]
    let across = (half / 0.5).ceil() as i32;
    (-across..=across).all(|step| {
        #[expect(clippy::cast_precision_loss, reason = "a step below a few dozen")]
        let offset = (step as f32 / across.max(1) as f32) * half;
        let sample = point + normal * offset;
        sees(sample.x, sample.y)
    })
}

/// [`shot_clip`] of a bent shot (a thrown missile's travel, plan
/// `2026-11-27-missile-throws-and-escorts` D-6): the fog is asked every [`SHOT_FOG_STEP`] of
/// the path from the landing point back towards the muzzle, on the path and across it at the
/// curve's own direction, as for a straight shot. The window still runs along the chord, so at
/// the first unseen sample it starts [`SHOT_FOG_STEP`] and [`SHOT_FOG_MARGIN`] past the farthest
/// point along the chord of the whole path up to that sample: everything flown before it is cut,
/// and a seen stretch after it that doubles back along the chord is cut with it (fail closed).
/// A bent shot whose chord has no horizontal length is not cut, as a vertical straight one.
fn bent_shot_clip(line: WorldLine, reach: ShotReach, sees: impl Fn(f32, f32) -> bool) -> LineClip {
    let chord = Vec2::new(line.to.x - line.from.x, line.to.z - line.from.z);
    let chord_length = chord.length();
    let length = line.path_length();
    if chord_length <= SHOT_FOG_STEP || length <= SHOT_FOG_STEP {
        return NO_CLIP;
    }
    let axis = chord / chord_length;
    let origin = axis.dot(Vec2::new(line.from.x, line.from.z));
    let flat = |t: f32| {
        let point = line.point_at(t);
        Vec2::new(point.x, point.z)
    };
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a shot of at most a few dozen world units over a step of 0.05"
    )]
    let steps = (length / SHOT_FOG_STEP).ceil() as u32;
    #[expect(
        clippy::cast_precision_loss,
        reason = "a step count below a few thousand is exact in f32"
    )]
    let at = |step: u32| step as f32 / steps as f32;
    for step in (0..=steps).rev() {
        let t = at(step);
        let direction = line.direction_at(t);
        let tangent = Vec2::new(direction.x, direction.z).normalize_or(axis);
        let half = if t * length <= reach.muzzle {
            reach.muzzle.max(reach.path)
        } else {
            reach.path
        };
        if !seen_across(flat(t), tangent, half, &sees) {
            let farthest = (0..=step)
                .map(|back| axis.dot(flat(at(back))) - origin)
                .fold(f32::MIN, f32::max);
            let cut = farthest + SHOT_FOG_STEP + SHOT_FOG_MARGIN;
            return [
                axis.x,
                axis.y,
                origin + cut,
                origin + cut.max(length) + 1.0e3,
            ];
        }
    }
    NO_CLIP
}

/// Whether the effect system draws the delivery of weapon `event` in place of its legacy
/// combat card (plan WP11): a tracer, beam, projectile or melee event whose source unit names
/// its weapon's looks in data ([`UnitEffectTables::names_weapon`]), or a death whose unit has
/// a death effect ([`replaces_shatter`]). Without the effect tables nothing is replaced.
#[must_use]
pub fn replaces_legacy(tables: Option<&UnitEffectTables>, event: &CombatEventVisual) -> bool {
    match event {
        CombatEventVisual::BubbleShatter { unit_type, .. } => replaces_shatter(tables, *unit_type),
        CombatEventVisual::HitscanTracer { source, .. }
        | CombatEventVisual::BeamVisual { source, .. }
        | CombatEventVisual::ProjectileVisual { source, .. }
        | CombatEventVisual::MeleeSlashVisual { source, .. } => {
            tables.is_some_and(|tables| tables.names_weapon(*source))
        }
        CombatEventVisual::SplashVisual { .. }
        | CombatEventVisual::SpellImpact { .. }
        | CombatEventVisual::Teleport { .. } => false,
    }
}

/// Whether the death of a unit of `unit_type` draws its own `death` effect instead of the
/// legacy glass shatter (plan WP9: the default stays the shatter; a unit's presentation block,
/// or the vocabulary's `defaults.death`, may name an effect that replaces it). Without the
/// effect tables (an app without the effect system) the shatter is drawn.
#[must_use]
pub fn replaces_shatter(
    tables: Option<&UnitEffectTables>,
    unit_type: sim_types::UnitTypeId,
) -> bool {
    tables.is_some_and(|tables| tables.death(unit_type).is_some())
}

/// Raised-body and strike-plane resources plus live bubble ripple state read by
/// [`spawn_effects_from_events`].
#[derive(bevy::ecs::system::SystemParam)]
pub struct RaisedStrikeContext<'w, 's> {
    raised_looks: Option<Res<'w, crate::raised::RaisedLooks>>,
    strike_planes: Option<Res<'w, crate::raised::StrikePlanes>>,
    render_entities: Option<Res<'w, crate::render_pool::RenderEntityMap>>,
    ripples: Query<
        'w,
        's,
        (
            &'static crate::scene_controller::LiveBattleBubble,
            Option<&'static crate::bubble_shader::BubbleInstance>,
            &'static mut crate::raised::FootRippleState,
        ),
    >,
}

/// Records a foot-hit ripple on the live bubble entity struck by `event` when it hits a raised
/// target in [`StrikePlane::Foot`](crate::raised::StrikePlane::Foot), using `battle_time` on
/// the presented battle clock.
fn record_foot_hit(
    event: &CombatEventVisual,
    looks: Option<&crate::raised::RaisedLooks>,
    planes: Option<&crate::raised::StrikePlanes>,
    battle_time: f32,
    render_entities: Option<&crate::render_pool::RenderEntityMap>,
    ripples: &mut Query<
        '_,
        '_,
        (
            &'static crate::scene_controller::LiveBattleBubble,
            Option<&'static crate::bubble_shader::BubbleInstance>,
            &'static mut crate::raised::FootRippleState,
        ),
    >,
    presented: &[sim_types::BubbleRenderInstance],
) {
    let (Some(ends), Some(looks), Some(planes)) =
        (super::struck::strike_ends(event), looks, planes)
    else {
        return;
    };
    if planes.for_event(event) != crate::raised::StrikePlane::Foot {
        return;
    }
    let unit_type_of = |bubble: Option<&crate::bubble_shader::BubbleInstance>| {
        bubble.map(|b| b.0.unit_type).or_else(|| {
            presented
                .binary_search_by_key(&ends.target, |b| b.entity_id)
                .ok()
                .map(|idx| presented[idx].unit_type)
        })
    };
    if let Some(map) = render_entities.filter(|map| !map.is_empty()) {
        if let Some(entity) = map.get(ends.target) {
            if let Ok((_, bubble, mut ripple)) = ripples.get_mut(entity) {
                if unit_type_of(bubble).is_some_and(|unit_type| looks.is_raised(unit_type)) {
                    ripple.record_hit(battle_time);
                }
            }
        }
        return;
    }
    for (live, bubble, mut ripple) in ripples.iter_mut() {
        if live.entity_id != ends.target {
            continue;
        }
        if unit_type_of(bubble).is_some_and(|unit_type| looks.is_raised(unit_type)) {
            ripple.record_hit(battle_time);
        }
        break;
    }
}

/// What the event wiring reads to put a hit on the struck bubble's glass: the battle (its
/// presented frame and previous snapshot), the last frame's bubbles, the battle camera (its
/// view direction), and the held beams a sustained beam's strikes refresh (plan
/// `2026-11-17-effect-snapshot-identity` D-4).
type StruckContext<'w, 's> = (
    Option<Res<'w, crate::battle_pipeline::session::BattleSession>>,
    Option<ResMut<'w, super::struck::StruckBubbles>>,
    Query<'w, 's, &'static GlobalTransform, With<crate::RtsCamera>>,
    Option<ResMut<'w, super::beams::HeldBeams>>,
);

/// Resolves `event` against live bubbles and spawns its travel, impact, beam or spell effects.
#[expect(
    clippy::too_many_arguments,
    reason = "event dispatch reads several immutable tables alongside mutable runtime state"
)]
fn dispatch_combat_event(
    event: &CombatEventVisual,
    catalog: &EffectCatalog,
    tables: &UnitEffectTables,
    runtime: &mut EffectRuntime,
    fog: Option<&crate::battle_pipeline::fog::BattleFog>,
    struck: Option<&mut super::struck::StruckBubbles>,
    mut beams: Option<&mut super::beams::HeldBeams>,
    lines: &mut LineAssembly,
    presented: &[sim_types::BubbleRenderInstance],
    previous: Option<&[sim_types::BubbleRenderInstance]>,
    looks: Option<&crate::raised::RaisedLooks>,
    planes: Option<&crate::raised::StrikePlanes>,
    view: Option<Vec3>,
    now: f64,
    delta: f64,
    battle_now: f64,
) {
    let (event, struck_radius) = super::struck::on_bubbles_with_raised(
        event, struck, presented, previous, looks, planes, view,
    );
    let shot = travel_request(&event, tables, catalog);
    let held = beams.as_deref_mut().is_some_and(|beams| {
        let mut context = super::beams::BeamContext {
            catalog,
            tables,
            runtime,
            now,
            battle_now,
        };
        beams.strike(
            &event,
            shot.and_then(|shot| shot.line),
            presented,
            &mut context,
        )
    });
    if let Some(shot) = shot.filter(|_| !held) {
        let owner = event.owner();
        let clip = match fog {
            Some(fog) if fog.viewer() != Some(owner) => shot_clip(
                shot.line
                    .unwrap_or(WorldLine::whole(shot.anchor, shot.anchor)),
                catalog
                    .effect(shot.effect)
                    .map_or(ShotReach::default(), |effect| effect.shot_reach),
                |x, y| fog.sees(x, y),
            ),
            _ => NO_CLIP,
        };
        if let Some(handle) = runtime.spawn(catalog, &shot, now) {
            runtime.set_fog_clip(handle, clip);
            runtime.set_shooter(handle, event.source());
        }
    }
    if let Some(ready) = spawn_request_struck(&event, struck_radius, tables, catalog)
        .and_then(|request| lines.push(request))
    {
        let burn = runtime.spawn(catalog, &ready, now);
        if let (
            Some(death),
            CombatEventVisual::BubbleShatter {
                is_dome: true,
                unit_type,
                ..
            },
        ) = (burn, &event)
        {
            runtime.set_fallen(death, *unit_type);
        }
        // A held beam's burn follows the beam's end (review round 2, R3-1).
        if let (true, Some(burn), Some(beams)) = (held, burn, beams) {
            beams.attach_burn(&event, burn);
        }
    }
    // A spell missile's impact, where and when the simulation ran it (plan
    // `2026-11-17-effect-snapshot-identity` D-6, B-124), cut by the fog as an area.
    if matches!(event, CombatEventVisual::SpellImpact { .. }) {
        let mut keep = super::areas::Keep {
            catalog,
            tables,
            runtime,
            now,
            delta,
            fraction: 0.0,
        };
        super::areas::lay_spell_impact(&event, fog, &mut keep);
    }
    // A teleport's departure and arrival (plan `2026-11-05-sc2-deviation-fixes` Amendment 32).
    super::teleport::lay_teleport(&event, fog, catalog, runtime, now);
}

/// Spawns the effect of every admitted combat event.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
#[expect(
    clippy::too_many_arguments,
    reason = "each Bevy system parameter is a separate declared data dependency"
)]
pub fn spawn_effects_from_events(
    mut events: EventReader<'_, '_, CombatVisualEvent>,
    catalog: Option<Res<'_, EffectCatalog>>,
    tables: Option<Res<'_, UnitEffectTables>>,
    runtime: Option<ResMut<'_, EffectRuntime>>,
    fog: Option<Res<'_, crate::battle_pipeline::fog::BattleFog>>,
    time: Res<'_, Time<Virtual>>,
    (session, mut struck, cameras, mut beams): StruckContext<'_, '_>,
    mut raised: RaisedStrikeContext<'_, '_>,
) {
    // The last frame's bubbles name entities of the session they were kept for; a new
    // session's ids restart (plan `2026-11-17-effect-snapshot-identity` Amendment 3).
    if let Some(struck) = struck.as_deref_mut() {
        struck.follow(
            session
                .as_deref()
                .and_then(|session| session.frames.generation()),
        );
    }
    let (Some(catalog), Some(tables), Some(mut runtime)) = (catalog, tables, runtime) else {
        events.clear();
        return;
    };
    let now = time.elapsed_secs_f64();
    if let Some(beams) = beams.as_deref_mut() {
        beams.follow(
            session
                .as_deref()
                .and_then(|session| session.frames.generation()),
            &mut runtime,
        );
    }
    let mut lines = LineAssembly::default();
    let view = cameras
        .get_single()
        .ok()
        .map(|transform| transform.forward().as_vec3());
    let frames = session.as_deref().map(|session| &session.frames);
    let presented = frames.map_or(&[][..], |frames| frames.presented().bubbles.as_slice());
    let previous = frames
        .and_then(|frames| frames.previous())
        .map(|snapshot| snapshot.bubbles.as_slice());
    let looks = session
        .as_deref()
        .map(crate::battle_pipeline::session::BattleSession::raised_looks)
        .filter(|looks| !looks.is_empty())
        .or(raised.raised_looks.as_deref());
    let planes = session
        .as_deref()
        .map(crate::battle_pipeline::session::BattleSession::strike_planes)
        .filter(|planes| !planes.is_empty())
        .or(raised.strike_planes.as_deref());
    let battle_now = frames.map_or(0.0, |frames| {
        super::beams::battle_seconds(frames.presented_instant())
    });
    #[expect(
        clippy::cast_possible_truncation,
        reason = "presented battle seconds for ripple timing fit f32"
    )]
    let battle_now_f32 = battle_now as f32;
    let delta = time.delta_secs_f64();
    for event in events.read() {
        record_foot_hit(
            &event.0,
            looks,
            planes,
            battle_now_f32,
            raised.render_entities.as_deref(),
            &mut raised.ripples,
            presented,
        );
        dispatch_combat_event(
            &event.0,
            &catalog,
            &tables,
            &mut runtime,
            fog.as_deref(),
            struck.as_deref_mut(),
            beams.as_deref_mut(),
            &mut lines,
            presented,
            previous,
            looks,
            planes,
            view,
            now,
            delta,
            battle_now,
        );
    }
    if let Some(ready) = lines.finish() {
        runtime.spawn(&catalog, &ready, now);
    }
    // A later frame's killing hit finds its target among this frame's bubbles (plan
    // `2026-11-17-effect-snapshot-identity` Amendment 2).
    if let Some(struck) = struck.as_deref_mut() {
        struck.remember(presented);
    }
}

/// Speed in world units per second below which a published velocity counts as standing still.
const MOVING_SPEED: f32 = 1e-3;

/// The trail `bubble` lays in the frame that ran from `now - delta` to `now` (seconds of
/// `Time<Virtual>`), if it lays one (plan Amendment 2, R5).
///
/// A unit lays its mode's `moving` effect while its published velocity is not zero, once per
/// the effect's `repeat` period, at a phase of its own (so a group's trails do not pulse
/// together), where it stands on the ground. Under fog, the trail of another player's unit is
/// laid only where the viewer sees the ground; whether the viewer detects the unit does not
/// matter, because the unit is not drawn, only the ground it disturbs.
#[must_use]
pub fn trail_request(
    bubble: &sim_types::BubbleRenderInstance,
    fog: Option<&crate::battle_pipeline::fog::BattleFog>,
    tables: &UnitEffectTables,
    catalog: &EffectCatalog,
    now: f64,
    delta: f64,
) -> Option<SpawnRequest> {
    let mode = bubble.stance.mode?;
    let effect = tables.mode(bubble.unit_type, mode)?.moving?;
    let period = f64::from(catalog.effect(effect)?.repeat?);
    let [vx, vy] = bubble.velocity;
    if vx.hypot(vy) < MOVING_SPEED {
        return None;
    }
    let [x, y, _] = bubble.world_pos;
    if fog.is_some_and(|fog| !fog.shows(bubble.owner, x, y)) {
        return None;
    }
    let phase = f64::from(super::placement::unit_float(super::placement::hash3(
        bubble.entity_id.0,
        0x7A11,
        0,
    ))) * period;
    let beat = |time: f64| ((time + phase) / period).floor();
    if beat(now) <= beat(now - delta.max(0.0)) {
        return None;
    }
    Some(SpawnRequest {
        effect,
        anchor: Vec3::new(x, bubble.ground_z, y),
        bound: BoundValues::default().with(Binding::UnitRadius, bubble.radius),
        line: None,
        delay: 0.0,
    })
}

/// Lays the trails of the units that move in a mode whose block names a `moving` effect.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn spawn_mode_trails(
    bubbles: Query<
        '_,
        '_,
        &crate::bubble_shader::BubbleInstance,
        With<crate::scene_controller::LiveBattleBubble>,
    >,
    fog: Option<Res<'_, crate::battle_pipeline::fog::BattleFog>>,
    catalog: Option<Res<'_, EffectCatalog>>,
    tables: Option<Res<'_, UnitEffectTables>>,
    runtime: Option<ResMut<'_, EffectRuntime>>,
    time: Res<'_, Time<Virtual>>,
) {
    let (Some(catalog), Some(tables), Some(mut runtime)) = (catalog, tables, runtime) else {
        return;
    };
    if !tables.has_trails() {
        return;
    }
    let now = time.elapsed_secs_f64();
    let delta = time.delta_secs_f64();
    for bubble in &bubbles {
        if let Some(request) =
            trail_request(&bubble.0, fog.as_deref(), &tables, &catalog, now, delta)
        {
            runtime.spawn(&catalog, &request, now);
        }
    }
}

/// The active 3D camera as a [`CameraView`].
fn camera_view(
    cameras: &Query<'_, '_, (&Camera, &GlobalTransform, &Projection), With<Camera3d>>,
) -> Option<CameraView> {
    let (camera, transform, projection) = cameras
        .iter()
        .filter(|(camera, _, _)| camera.is_active)
        .max_by_key(|(camera, _, _)| camera.order)?;
    let Projection::Perspective(perspective) = projection else {
        return None;
    };
    let viewport = camera
        .physical_viewport_size()
        .map_or(Vec2::new(1280.0, 720.0), |size| size.as_vec2());
    Some(CameraView::new(
        transform.translation(),
        transform.forward().as_vec3(),
        perspective.fov,
        viewport.y.max(1.0),
        viewport.x / viewport.y.max(1.0),
    ))
}

/// Ages the effects and rebuilds this frame's instances; under
/// [`super::render::EffectDecalSource::Cpu`] also ages the decal rows on the CPU.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn build_effect_frame(
    catalog: Option<Res<'_, EffectCatalog>>,
    runtime: Option<ResMut<'_, EffectRuntime>>,
    source: Option<Res<'_, super::render::EffectDecalSource>>,
    terrain: Option<Res<'_, crate::terrain::TerrainState>>,
    time: Res<'_, Time<Virtual>>,
    cameras: Query<'_, '_, (&Camera, &GlobalTransform, &Projection), With<Camera3d>>,
) {
    let (Some(catalog), Some(mut runtime)) = (catalog, runtime) else {
        return;
    };
    if runtime.pool().live_total() == 0
        && runtime.particles.is_empty()
        && runtime.frame.sorted.is_empty()
        && runtime.decal_table().live() == 0
        && runtime.frame.lights.is_empty()
    {
        return;
    }
    let camera = camera_view(&cameras);
    let ground = terrain
        .as_ref()
        .map(|terrain| EffectGround::new(&terrain.map));
    runtime.build_frame_on(&catalog, time.elapsed_secs_f64(), camera.as_ref(), ground);
    if source.as_deref() == Some(&super::render::EffectDecalSource::Cpu) {
        runtime.age_decals_on_cpu(&catalog);
    }
}

/// Writes the frame's lights into the pooled light entities and hides the rest.
pub fn apply_effect_lights(
    runtime: Option<Res<'_, EffectRuntime>>,
    pool: Option<Res<'_, EffectLightPool>>,
    mut lights: Query<
        '_,
        '_,
        (
            &mut PointLight,
            &mut Transform,
            &mut GlobalTransform,
            &mut Visibility,
        ),
        With<EffectLight>,
    >,
) {
    let (Some(runtime), Some(pool)) = (runtime, pool) else {
        return;
    };
    if !runtime.is_changed() {
        return;
    }
    let frame_lights = &runtime.frame.lights;
    for (index, entity) in pool.lights.iter().enumerate() {
        let Ok((mut light, mut transform, mut global, mut visibility)) = lights.get_mut(*entity)
        else {
            continue;
        };
        if let Some(wanted) = frame_lights.get(index) {
            light.color = Color::linear_rgb(wanted.color[0], wanted.color[1], wanted.color[2]);
            light.intensity = wanted.intensity;
            light.range = wanted.range.max(0.01);
            transform.translation = Vec3::from_array(wanted.position);
            *global = GlobalTransform::from(*transform);
            visibility.set_if_neq(Visibility::Visible);
        } else {
            visibility.set_if_neq(Visibility::Hidden);
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    clippy::panic,
    reason = "a failed test is a panic"
)]
mod tests {
    use super::*;
    use crate::battle_pipeline::commands::SessionGeneration;
    use crate::battle_pipeline::session::BattleSession;
    use crate::effects::struck::{StruckBubbles, StruckFrom};
    use sim_types::{
        AnimState, BubbleRenderInstance, Concealment, EntityId, PlayerId, ShapeKind,
        SilhouetteClass, StanceView, StatusFlags, StrikeEnds, Tick, UnitTypeId, WeaponVisualKind,
    };

    /// A presented unit bubble of entity `id` at map `at`, standing `altitude` up.
    fn bubble(id: u32, at: [f32; 2], altitude: f32, radius: f32) -> BubbleRenderInstance {
        BubbleRenderInstance {
            entity_id: EntityId(id),
            shape: ShapeKind::UnitSphere,
            silhouette: SilhouetteClass::HeavyHex,
            unit_type: UnitTypeId::default(),
            owner: PlayerId(1),
            world_pos: [at[0], at[1], altitude],
            ground_z: 0.0,
            radius,
            velocity: [0.0; 2],
            heading_angle_rad: 0.0,
            aim_angle_rad: 0.0,
            is_attacking: false,
            weapon_visual: WeaponVisualKind::Hitscan,
            attack_target_pos: None,
            anim_state: AnimState::Idle,
            attack_swing: None,
            hp_ratio: 1.0,
            shield_ratio: 1.0,
            shield_hit_flash: 0.0,
            hull_hit_angle_rad: 0.0,
            hull_hit_flash: 0.0,
            build_or_queue_progress: None,
            selected: false,
            concealment: Concealment::None,
            speed_boosted: false,
            stance: StanceView::default(),
            status: StatusFlags::default(),
            construction_hp_ratio: None,
            raises_itself: false,
            barrier_ratio: 0.0,
            housed: false,
            mode_zone: None,
            cliff_jump: None,
            carried: None,
        }
    }

    /// An app that runs [`spawn_effects_from_events`] alone, on the shipped vocabulary and
    /// units' tables, with a battle session in `frames`' first generation.
    fn spawn_app() -> App {
        let root = ResolvedAssetsRoot::resolve().expect("the assets root resolves");
        let catalog =
            EffectCatalog::load(&root.as_path().join(EFFECTS_CATALOG_PATH), root.as_path())
                .expect("the shipped vocabulary loads");
        let units = sim_fixtures::shipped_catalogs().units;
        let tables = UnitEffectTables::build(&units, &catalog).expect("every block resolves");
        let mut app = App::new();
        app.add_event::<CombatVisualEvent>()
            .init_resource::<Time<Virtual>>()
            .init_resource::<StruckBubbles>()
            .insert_resource(EffectRuntime::new(&catalog))
            .insert_resource(tables)
            .insert_resource(catalog)
            .insert_resource(BattleSession::default())
            .add_systems(Update, spawn_effects_from_events);
        app
    }

    /// Review condition 1 (plan `2026-11-17-effect-snapshot-identity` Amendment 3): the system
    /// remembers the presented bubbles only after the frame's lookups. A killing hit's target
    /// is reaped on the hit's tick; on the frame its event is shown, while the presentation
    /// interpolates from that tick, neither snapshot lists it, and only the bubbles remembered
    /// on the frame before do. Remembering this frame's bubbles first would lose it.
    #[test]
    fn the_presented_bubbles_are_remembered_only_after_the_frames_lookups() {
        let mut app = spawn_app();
        let target = bubble(30, [4.0, 4.0], 2.5, 0.7);
        let shooter = bubble(31, [1.0, 4.0], 0.0, 0.4);
        let hit = CombatEventVisual::HitscanTracer {
            from: [1.0, 4.0, 0.5],
            to: [4.0, 4.0, 0.5],
            owner: PlayerId(0),
            source: EffectSource::default(),
            ends: Some(StrikeEnds {
                attacker: EntityId(31),
                target: EntityId(30),
            }),
        };
        {
            let mut session = app.world_mut().resource_mut::<BattleSession>();
            let frames = &mut session.frames;
            let initial = frames.initialize(SessionGeneration::FIRST).expect("fresh");
            initial.bubbles = vec![target, shooter.clone()];
            frames.finish_initialization().expect("initialized");
            // Tick 1: the hit kills the target, which is reaped on that tick.
            let tick = frames.begin_tick().expect("ready");
            tick.tick = Tick(1);
            tick.bubbles = vec![shooter.clone()];
            tick.combat_events = vec![hit];
            frames.finish_tick().expect("published");
            // This frame shows tick 0 interpolated towards tick 1: the target is presented.
            frames.present(0.5).expect("presented");
            assert!(frames.pop_presented_event().is_none(), "not yet shown");
        }
        app.update();
        let event = {
            let mut session = app.world_mut().resource_mut::<BattleSession>();
            let frames = &mut session.frames;
            // The next frame shows tick 1 interpolated towards tick 2: the hit pops.
            let tick = frames.begin_tick().expect("ready");
            tick.tick = Tick(2);
            tick.bubbles = vec![shooter];
            frames.finish_tick().expect("published");
            frames.present(0.25).expect("presented");
            frames
                .pop_presented_event()
                .expect("the hit is shown")
                .event
        };
        app.world_mut().send_event(CombatVisualEvent(event.clone()));
        app.update();
        let struck = app.world().resource::<StruckBubbles>();
        assert_eq!(
            StruckFrom::ALL.map(|from| struck.found_in(from)),
            [0, 0, 1, 0],
            "found among the bubbles remembered on the frame before"
        );
        // This frame's bubbles were remembered after its lookup: a frame later the target is
        // gone from them too.
        app.world_mut().send_event(CombatVisualEvent(event));
        app.update();
        let struck = app.world().resource::<StruckBubbles>();
        assert_eq!(struck.found_in(StruckFrom::Nowhere), 1);
    }

    /// A shot along +x (map x) at map y = 5.5, from x = 1.5 to x = 9.5.
    fn shot() -> WorldLine {
        WorldLine::whole(Vec3::new(1.5, 0.5, 5.5), Vec3::new(9.5, 0.5, 5.5))
    }

    #[test]
    fn a_shot_seen_whole_is_not_cut() {
        assert_eq!(
            shot_clip(shot(), ShotReach::uniform(0.0), |_, _| true),
            NO_CLIP
        );
    }

    #[test]
    fn a_shot_out_of_the_fog_is_drawn_from_the_fog_edge_to_where_it_lands() {
        // The viewer sees map x >= 5 only: the muzzle is in the fog, the landing point seen.
        let clip = shot_clip(shot(), ShotReach::uniform(0.0), |x, _| x >= 5.0);
        let [x, z, min, max] = clip;
        assert!(
            (x - 1.0).abs() < 1e-6 && z.abs() < 1e-6,
            "cut along the shot: {clip:?}"
        );
        assert!(
            min >= 5.0,
            "nothing drawn over the unseen ground: cut at {min}"
        );
        assert!(min <= 5.0 + 0.15, "the seen part is kept: cut at {min}");
        assert!(max >= 9.5, "drawn to where it lands: {max}");
    }

    #[test]
    fn the_fog_beside_a_shot_cuts_it_too() {
        // Unseen cells just beside the path (map y < 5.3) left of x = 4: the shot's glow
        // would reach over them, so the cut lies beyond them.
        let clip = shot_clip(shot(), ShotReach::uniform(0.0), |x, y| y >= 5.3 || x >= 4.0);
        assert!(clip[2] >= 4.0, "cut at {}", clip[2]);
    }

    #[test]
    fn a_shot_along_a_fog_edge_within_its_reach_draws_nothing() {
        // Unseen ground 0.8 units beside the whole path (map y < 4.7): a shot reaching 1 unit
        // across draws nothing, one reaching 0.4 draws whole.
        let clip = shot_clip(shot(), ShotReach::uniform(1.0), |_, y| y >= 4.7);
        assert!(clip[2] >= 9.5, "cut past the landing point: {}", clip[2]);
        assert_eq!(
            shot_clip(shot(), ShotReach::uniform(0.4), |_, y| y >= 4.7),
            NO_CLIP
        );
    }

    #[test]
    fn a_shots_muzzle_reach_counts_only_near_its_muzzle() {
        // Review 3, E3-4. The muzzle layers reach 1 unit, the flying ones 0.2. Unseen ground 0.6
        // units beside the landing half (map y < 4.9 where x > 5.5) lies between the two
        // reaches: the shot draws whole there.
        let reach = ShotReach {
            muzzle: 1.0,
            path: 0.2,
        };
        assert_eq!(
            shot_clip(shot(), reach, |x, y| x <= 5.5 || y >= 4.9),
            NO_CLIP
        );
        // The same ground beside the muzzle (x < 2.0): the shot is cut behind it, drawn from
        // past the muzzle's reach to its landing point.
        let clip = shot_clip(shot(), reach, |x, y| x >= 2.0 || y >= 4.9);
        assert!(
            clip[2] > 1.5 && clip[2] < 9.5,
            "cut behind the muzzle's reach: {}",
            clip[2]
        );
        // With the muzzle's reach along the whole path, as a single reach would have it, the
        // landing half's fog cuts the whole shot.
        let whole = shot_clip(shot(), ShotReach::uniform(1.0), |x, y| x <= 5.5 || y >= 4.9);
        assert!(
            whole[2] >= 9.5,
            "a single reach cuts it whole: {}",
            whole[2]
        );
    }

    #[test]
    fn a_shot_seen_only_where_it_lands_draws_at_most_its_end() {
        let clip = shot_clip(shot(), ShotReach::uniform(0.0), |x, _| x >= 9.45);
        assert!(clip[2] >= 9.45, "cut at {}", clip[2]);
    }

    #[test]
    fn a_vertical_shot_is_not_cut() {
        let line = WorldLine::whole(Vec3::new(2.0, 3.0, 2.0), Vec3::new(2.0, 0.5, 2.0));
        assert_eq!(
            shot_clip(line, ShotReach::uniform(0.0), |_, _| false),
            NO_CLIP
        );
    }

    /// A shot along `shot` bent through map `(4.0, 8.5)`, 1 unit above it.
    fn bent_shot() -> WorldLine {
        WorldLine::bent(
            Vec3::new(1.5, 0.5, 5.5),
            Vec3::new(4.0, 1.5, 8.5),
            Vec3::new(9.5, 0.5, 5.5),
        )
    }

    /// T-14 (plan `2026-11-27-missile-throws-and-escorts` D-6): a bent shot seen whole is not
    /// cut.
    #[test]
    fn a_bent_shot_seen_whole_is_not_cut() {
        assert_eq!(
            shot_clip(bent_shot(), ShotReach::uniform(0.0), |_, _| true),
            NO_CLIP
        );
    }

    /// T-14: the fog over a bent shot's bend (map y above 7.5) leaves its chord seen, so the
    /// straight shot is not cut, but the bent one is, fail closed: every point of its path up
    /// to the last unseen one lies before the drawn window, and its landing point inside it.
    #[test]
    fn a_bent_shot_is_cut_behind_the_fog_over_its_bend() {
        let sees = |_: f32, y: f32| y <= 7.5;
        assert_eq!(shot_clip(shot(), ShotReach::uniform(0.0), sees), NO_CLIP);
        let line = bent_shot();
        let clip = shot_clip(line, ShotReach::uniform(0.0), sees);
        assert_ne!(clip, NO_CLIP, "the bend is in the fog");
        let axis = Vec2::new(clip[0], clip[1]);
        let along = |t: f32| {
            let point = line.point_at(t);
            (
                axis.dot(Vec2::new(point.x, point.z)),
                sees(point.x, point.z),
            )
        };
        let samples: Vec<f32> = (0..=1000_u16).map(|k| f32::from(k) / 1000.0).collect();
        let last_unseen = samples
            .iter()
            .copied()
            .filter(|&t| !along(t).1)
            .fold(0.0_f32, f32::max);
        assert!(last_unseen > 0.0, "some of the path is unseen");
        for &t in samples.iter().filter(|&&t| t <= last_unseen) {
            assert!(along(t).0 < clip[2], "{t} is drawn: {clip:?}");
        }
        let (landing, _) = along(1.0);
        assert!(
            landing >= clip[2] && landing <= clip[3],
            "the landing is drawn: {landing} in {clip:?}"
        );
    }

    fn ripple_test_app() -> (App, Entity, Entity, UnitTypeId, UnitTypeId) {
        use crate::raised::{
            FootRippleState, MuzzleLookF32, PillarLookF32, RaisedLook, RaisedLooks, StrikePlane,
            StrikePlanes,
        };
        use crate::scene_controller::LiveBattleBubble;
        use sim_types::{WeaponKey, WeaponSlot};

        let mut app = spawn_app();
        let (raised_type, plain_type) = (UnitTypeId(28), UnitTypeId(1));
        let (ground_attacker, air_attacker) = (UnitTypeId(2), UnitTypeId(3));
        let look = RaisedLook {
            hover_height: 3.0,
            glide_radius: 1.6,
            drawn_radius: 1.0,
            sheet_radius: 0.85 * 1.45,
            column_proxy_radius: 2.1,
            sheet_proxy_radius: 2.4,
            pillar: PillarLookF32 {
                top_radius: 1.0,
                foot_radius: 0.85,
                spread: 1.45,
                flow_speed: 1.8,
                density: 1.2,
                noise_scale: 3.7,
                lean_seconds: 0.35,
                lean_limit: 0.8,
                ripple_speed: 7.5,
            },
            muzzle: MuzzleLookF32 {
                drop: 0.8,
                reach: 0.35,
            },
        };
        app.insert_resource(RaisedLooks::from_entries([(raised_type, look)]));
        app.insert_resource(StrikePlanes::from_entries([
            (
                ground_attacker,
                vec![(
                    WeaponKey {
                        slot: WeaponSlot::Primary,
                        mode: None,
                    },
                    StrikePlane::Foot,
                )],
            ),
            (
                air_attacker,
                vec![(
                    WeaponKey {
                        slot: WeaponSlot::Air,
                        mode: None,
                    },
                    StrikePlane::Aloft,
                )],
            ),
        ]));

        let mut raised_bubble = bubble(10, [4.0, 4.0], 2.0, 1.0);
        raised_bubble.unit_type = raised_type;
        let mut plain_bubble = bubble(11, [6.0, 4.0], 0.0, 0.5);
        plain_bubble.unit_type = plain_type;
        let raised_entity = app
            .world_mut()
            .spawn((
                LiveBattleBubble {
                    entity_id: EntityId(10),
                },
                crate::bubble_shader::BubbleInstance(raised_bubble.clone()),
                FootRippleState::default(),
            ))
            .id();
        let plain_entity = app
            .world_mut()
            .spawn((
                LiveBattleBubble {
                    entity_id: EntityId(11),
                },
                crate::bubble_shader::BubbleInstance(plain_bubble.clone()),
                FootRippleState::default(),
            ))
            .id();

        let mut session = app.world_mut().resource_mut::<BattleSession>();
        let frames = &mut session.frames;
        let initial = frames.initialize(SessionGeneration::FIRST).expect("fresh");
        initial.bubbles = vec![raised_bubble.clone(), plain_bubble.clone()];
        frames.finish_initialization().expect("initialized");
        for step in 1..=2_u32 {
            let tick = frames.begin_tick().expect("ready");
            tick.tick = Tick(step);
            tick.bubbles = vec![raised_bubble.clone(), plain_bubble.clone()];
            frames.finish_tick().expect("published");
        }
        // Presented instant is (Tick(1), 0.5) => 1.5 / 25 = 0.06 s.
        frames.present(0.5).expect("presented");

        (
            app,
            raised_entity,
            plain_entity,
            ground_attacker,
            air_attacker,
        )
    }

    #[test]
    fn foot_strike_records_ripple_on_presented_battle_clock() {
        use crate::raised::FootRippleState;
        use sim_types::{WeaponKey, WeaponSlot};

        let (mut app, raised_entity, plain_entity, ground_attacker, air_attacker) =
            ripple_test_app();
        let tracer_for = |attacker_type, slot, target| {
            CombatVisualEvent(CombatEventVisual::HitscanTracer {
                from: [0.0, 4.0, 0.5],
                to: [4.0, 4.0, 0.5],
                owner: PlayerId(0),
                source: EffectSource {
                    unit_type: attacker_type,
                    weapon: WeaponKey { slot, mode: None },
                },
                ends: Some(StrikeEnds {
                    attacker: EntityId(1),
                    target: EntityId(target),
                }),
            })
        };

        // 1. Air strike on raised target and foot strike on plain target do not record a ripple.
        app.world_mut()
            .send_event(tracer_for(air_attacker, WeaponSlot::Air, 10));
        app.world_mut()
            .send_event(tracer_for(ground_attacker, WeaponSlot::Primary, 11));
        app.update();
        assert_eq!(
            app.world()
                .get::<FootRippleState>(raised_entity)
                .expect("ripple")
                .last_foot_hit,
            None
        );
        assert_eq!(
            app.world()
                .get::<FootRippleState>(plain_entity)
                .expect("ripple")
                .last_foot_hit,
            None
        );

        // 2. Foot strike on raised target records presented battle time (1 + 0.5) / 25 = 0.06 s.
        app.world_mut()
            .send_event(tracer_for(ground_attacker, WeaponSlot::Primary, 10));
        app.update();
        let recorded = app
            .world()
            .get::<FootRippleState>(raised_entity)
            .expect("ripple")
            .last_foot_hit
            .expect("foot hit recorded");
        assert!((recorded - 0.06).abs() < 1e-5, "recorded {recorded}");
    }
}
