//! Held beams: one beam per attacker and weapon while it keeps striking, its ends following
//! both units (plan `2026-11-17-effect-snapshot-identity` D-4, B-126).
//!
//! # Responsibility
//! Owns [`HeldBeams`], the client-local table of the beams held now. The simulation publishes a
//! beam weapon's every strike as a `BeamVisual` that names its attacker and target
//! ([`StrikeEnds`]). A strike whose weapon's `travel` look is sustained (`sustain` in
//! `effects.ron`) does not spawn a shot of its own:
//! - [`HeldBeams::strike`] refreshes the beam held for the strike's attacker and weapon,
//!   moving its far end to the strike's target (a retarget, as the game's channelled beam may
//!   switch target without ending), or holds a new one. The beam's deadline becomes the
//!   strike's presented battle time plus the attacker's presented attack period
//!   (`attack_swing.period_ticks`, so attack-rate buffs count; the look's own duration without a
//!   swing) plus the look's grace. Deadlines run on the presented battle clock
//!   ([`battle_seconds`]), not on `Time<Virtual>`: a paused battle (speed 0) or a presentation
//!   hitch freezes them, as it freezes every other held look's facts, so a channelling beam
//!   neither erodes while paused nor replays its onset on resume (review round 1, R2-3);
//! - [`HeldBeams::keep`], once a frame after the frame's strikes, puts every held beam's line
//!   from its attacker's bubble to its target's outline, and recomputes its fog cut, because a
//!   held beam lives for as long as its attacker keeps firing. It releases a beam whose
//!   attacker or target is not presented (death, load, gone) or whose deadline has passed; the
//!   look's held layers then erode out over their exit (at most
//!   [`super::catalog::MAX_SUSTAIN_EXIT`]), and the beam is ended when its exit is over, so
//!   the one-shot pulses of its onset do not outlive it.
//!
//! The per-strike impact (the burn on the target) is still laid once per strike by the event
//! wiring, on the struck surface; the beam keeps the burns of its last two strikes
//! ([`HeldBeams::attach_burn`]) and moves them with its end every frame, so a moving target does
//! not leave them behind (review round 2, R3-1).
//!
//! # How it fits
//! `effects::systems::spawn_effects_from_events` hands every admitted strike to
//! [`HeldBeams::strike`] before it asks for a travel shot; [`keep_beams`] runs after it in the
//! battle's present stage. Presentation only: nothing is written back to the simulation.
//!
//! # Invariants
//! - At most one beam per `(attacker, weapon source)`; slots are sorted by that key and found by
//!   binary search. At most [`HeldBeams::capacity`] are held, sized at load from the catalog
//!   and the effect budget ([`HeldBeams::capacity_for`]): a strike that finds the table full,
//!   or whose look the effect pool cannot hold, is refused and counted
//!   ([`HeldBeams::refused`]), and draws no travel.
//! - The table's buffer is reserved once and never grows, so steady state allocates nothing.
//! - Entity ids restart in a new battle session, so every beam is ended when the presented
//!   session changes ([`HeldBeams::follow`]).

use super::binding::BoundValues;
use super::catalog::schema::Binding;
use super::catalog::{EffectCatalog, EffectId, ShotReach, UnitEffectTables};
use super::placement::WorldLine;
use super::pool::EffectHandle;
use super::runtime::{EffectRuntime, NO_CLIP};
use super::struck::{foot_hit_point, onto_struck_outline, StruckBubble, MOST_PULL};
use crate::battle_pipeline::commands::SessionGeneration;
use crate::battle_pipeline::fog::BattleFog;
use crate::raised::{RaisedLooks, StrikePlane, StrikePlanes};
use bevy::prelude::*;
use sim_types::snapshot::{BubbleRenderInstance, CombatEventVisual};
use sim_types::{EffectSource, EntityId, PlayerId, StrikeEnds};

/// Beams held at once by a table made without a catalog ([`HeldBeams::default`]: tests and
/// apps that load no units). A battle's table is sized by [`HeldBeams::capacity_for`].
pub const HELD_BEAMS: usize = 64;

/// The share of the effect pool held beams may take at most: the rest stays for the hits,
/// splashes, deaths and areas a battle with that many beams also spawns.
const BEAM_POOL_SHARE: u32 = 4;

/// Seconds of one simulation tick.
const TICK_SECONDS: f32 = 1.0 / sim_types::TICKS_PER_SECOND as f32;

/// One held beam.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BeamSlot {
    /// The attacking entity.
    pub attacker: EntityId,
    /// The attacker's weapon.
    pub source: EffectSource,
    /// The entity it strikes now.
    pub target: EntityId,
    /// The attacker's owner, for the fog cut.
    pub owner: PlayerId,
    /// The look.
    pub effect: EffectId,
    /// Its live instance.
    pub handle: EffectHandle,
    /// Seconds of the presented battle clock ([`battle_seconds`]) after which, with no further
    /// strike, it is released.
    pub deadline: f64,
    /// The burns (per-strike impacts) of its last two strikes, newest first: they follow the
    /// beam's end until they end, so a moving target does not leave them behind (review round
    /// 2, R3-1). Two, because a burn (0.46 s shipped) outlives the next strike (0.36 s).
    pub burns: [Option<EffectHandle>; 2],
}

/// The beams held now (see the module docs).
#[derive(Resource, Debug, Clone, PartialEq)]
pub struct HeldBeams {
    /// Held beams, sorted by `(attacker, source)`.
    slots: Vec<BeamSlot>,
    /// Strikes not held: the table was full, or the effect pool had no room for the look.
    pub refused: u64,
    /// The battle session the beams were held in; `None` when none is presented.
    session: Option<SessionGeneration>,
    /// Released beams eroding out, with when their exit ends: each is then ended at once, with
    /// whatever one-shot layers it still plays (the pulses of its onset), so nothing of a beam
    /// outlives its exit.
    fading: Vec<(EffectHandle, f64)>,
    /// The most beams held (and fading) at once; both buffers are reserved for it.
    limit: usize,
}

impl Default for HeldBeams {
    fn default() -> Self {
        Self::with_capacity(HELD_BEAMS)
    }
}

/// What holding and keeping beams works with.
pub struct BeamContext<'a> {
    /// The vocabulary.
    pub catalog: &'a EffectCatalog,
    /// The units' choices.
    pub tables: &'a UnitEffectTables,
    /// Live effects.
    pub runtime: &'a mut EffectRuntime,
    /// Seconds of `Time<Virtual>`: the effects' own clock (a beam's onset and its exit).
    pub now: f64,
    /// Seconds of the presented battle clock ([`battle_seconds`]): the beams' deadlines.
    pub battle_now: f64,
}

/// Seconds of the presented battle clock at the presented instant `(tick, fraction)`
/// (`BattleFrameState::presented_instant`): it stands still while the battle is paused or the
/// presentation waits for a tick, and runs at the battle's speed otherwise.
#[must_use]
pub fn battle_seconds((tick, fraction): (sim_types::Tick, f32)) -> f64 {
    (f64::from(tick.0) + f64::from(fraction)) / f64::from(sim_types::TICKS_PER_SECOND)
}

/// The bubble of entity `id` among `bubbles`, which are in entity id order.
fn bubble_of(bubbles: &[BubbleRenderInstance], id: EntityId) -> Option<&BubbleRenderInstance> {
    bubbles
        .binary_search_by_key(&id, |bubble| bubble.entity_id)
        .ok()
        .and_then(|index| bubbles.get(index))
}

/// [`beam_line_with_looks`] without raised-body lookups.
#[must_use]
pub fn beam_line(
    attacker: &BubbleRenderInstance,
    target: &BubbleRenderInstance,
    muzzle: f32,
    view: Option<Vec3>,
) -> WorldLine {
    beam_line_for(attacker, target, muzzle, None, None, view)
}

/// The line of a beam from `attacker`'s bubble to `target`'s, in Bevy world space: when
/// `attacker` has an entry in `looks`, the start is its raised underside muzzle
/// `centre - up * muzzle.drop * R + towards_target * muzzle.reach * R` (plan
/// `2026-11-28-raised-bubble-mist-pillar` D-13); otherwise it starts `muzzle` world units from its
/// drawn centre towards the target end.
#[must_use]
pub fn beam_line_with_looks(
    attacker: &BubbleRenderInstance,
    target: &BubbleRenderInstance,
    muzzle: f32,
    looks: Option<&RaisedLooks>,
    view: Option<Vec3>,
) -> WorldLine {
    beam_line_for(attacker, target, muzzle, looks, None, view)
}

/// Computes a beam's [`WorldLine`] with optional raised-shooter `looks` and optional
/// `target_foot` `(foot_radius, foot_lean)` when the beam lands on a raised target's pillar foot.
fn beam_line_for(
    attacker: &BubbleRenderInstance,
    target: &BubbleRenderInstance,
    muzzle: f32,
    looks: Option<&RaisedLooks>,
    target_foot: Option<(f32, [f32; 2])>,
    view: Option<Vec3>,
) -> WorldLine {
    let from = StruckBubble::of(attacker);
    let [ax, ay, _] = attacker.world_pos;
    let [tx, ty, _] = target.world_pos;
    let end = if let Some((foot_radius, foot_lean)) = target_foot {
        let target_xy = Vec2::new(tx, ty);
        let foot_centre = target_xy + Vec2::new(foot_lean[0], foot_lean[1]);
        let back = Vec2::new(ax - foot_centre.x, ay - foot_centre.y);
        let length = back.length();
        if length > f32::EPSILON {
            foot_hit_point(
                target_xy,
                foot_lean,
                target.ground_z,
                foot_radius,
                back / length,
                length * MOST_PULL,
            )
        } else {
            [
                foot_centre.x,
                foot_centre.y,
                target.ground_z + super::struck::FOOT_HIT_HEIGHT,
            ]
        }
    } else {
        let back = Vec2::new(ax - tx, ay - ty);
        let length = back.length();
        let target_bubble = StruckBubble::of(target);
        let mut end = [tx, ty, target_bubble.height];
        if length > f32::EPSILON {
            onto_struck_outline(
                &mut end,
                target_bubble,
                back / length,
                length * MOST_PULL,
                view,
            );
        }
        end
    };
    let centre = Vec3::new(ax, from.height, ay);
    let end = Vec3::new(end[0], end[2], end[1]);
    let from = if let Some(look) = looks.and_then(|looks| looks.get(attacker.unit_type)) {
        let dir = Vec2::new(end.x - ax, end.z - ay).normalize_or_zero();
        let towards_target = Vec3::new(dir.x, 0.0, dir.y);
        let r = attacker.radius;
        centre - Vec3::Y * (look.muzzle.drop * r) + towards_target * (look.muzzle.reach * r)
    } else {
        let span = centre.distance(end);
        centre + (end - centre).normalize_or_zero() * muzzle.min(0.8 * span)
    };
    WorldLine::whole(from, end)
}

/// The values a held beam along `line` binds: its length; it does not fly.
fn beam_bound(line: WorldLine) -> BoundValues {
    BoundValues::default()
        .with(Binding::LineLength, line.from.distance(line.to))
        .with(Binding::FlightTime, 0.0)
}

impl HeldBeams {
    /// An empty table of `capacity` beams (and as many fading ones), reserved at once.
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            slots: Vec::with_capacity(capacity),
            refused: 0,
            session: None,
            fading: Vec::with_capacity(capacity),
            limit: capacity,
        }
    }

    /// The most beams this table holds at once.
    #[must_use]
    pub const fn capacity(&self) -> usize {
        self.limit
    }

    /// The table size a battle of `units` drawn with `effects` needs (review round 1, R2-2).
    ///
    /// A battle holds at most one beam per sustained weapon of each unit fielding one. A player
    /// fields at most [`sim_core::production::STANDARD_SUPPLY_CAP`] supply, so the most beams
    /// any one beam unit type can hold is `MAX_PLAYERS × cap / its supply cost × its sustained
    /// weapons` (a free unit counts as costing 1); the bound is the largest over the catalog's
    /// types, an army of only that unit. A hangar's member costs no supply and is fielded only
    /// through its hangar units (plan `2026-11-28-carrier-interceptors` D-11), so a player
    /// fields at most `cap / the hangar unit's supply cost × max_count` of it, the largest over
    /// the hangars that launch it ([`units_per_player`]). The shipped Saucer Interceptor, 8 per
    /// 6-supply Carrier with two beam weapons, gives `8 × 33 × 8 × 2 = 4224`, above every
    /// supply-bounded beam unit (the cheapest cost 2 supply: 800). That bound is then limited to
    /// a [`BEAM_POOL_SHARE`]th of the effect pool (`budget.effects`, 6144 shipped: 1536),
    /// because every held beam is a live effect instance and a battle with that many beams still
    /// spawns its hits and splashes. A catalog with no sustained look needs none.
    #[must_use]
    pub fn capacity_for(units: &sim_core::catalog::UnitCatalog, effects: &EffectCatalog) -> usize {
        let sustained = |name: &Option<String>| {
            name.as_ref()
                .and_then(|name| effects.effect_id(name))
                .and_then(|id| effects.effect(id))
                .is_some_and(|effect| effect.sustain.is_some())
        };
        let players = u32::try_from(sim_types::MAX_PLAYERS).unwrap_or(u32::MAX);
        let bound = units
            .archetypes()
            .map(|archetype| {
                let weapons = archetype
                    .effects
                    .weapons
                    .iter()
                    .filter(|entry| sustained(&entry.travel))
                    .count();
                let weapons = u32::try_from(weapons).unwrap_or(u32::MAX);
                units_per_player(units, archetype)
                    .saturating_mul(players)
                    .saturating_mul(weapons)
            })
            .max()
            .unwrap_or(0);
        let share = effects.budget.effects / BEAM_POOL_SHARE;
        usize::try_from(bound.min(share)).unwrap_or(usize::MAX)
    }

    /// Follows the presented battle session (`None`: none is presented): when it changes,
    /// every beam is ended at once (the old session's battle is no longer shown), because
    /// entity ids restart in a new session. Call once a frame, before that frame's strikes.
    pub fn follow(&mut self, session: Option<SessionGeneration>, runtime: &mut EffectRuntime) {
        if self.session != session {
            self.session = session;
            for slot in self.slots.drain(..) {
                runtime.retire(slot.handle);
            }
            for (handle, _) in self.fading.drain(..) {
                runtime.retire(handle);
            }
        }
    }

    /// Takes the admitted strike `event` (its points already on the struck surface) if its
    /// weapon's travel look is sustained: refreshes the beam its attacker and weapon hold, or
    /// holds a new one along `line` (the strike's travel line). `presented` (in entity id
    /// order) gives the attacker's attack period. Returns whether the strike was taken, so the
    /// caller spawns no travel shot for it; a `BeamVisual` without [`StrikeEnds`] or with a look
    /// that is not sustained is not taken. A strike refused for a full table or a full effect
    /// pool is taken (counted in [`Self::refused`], drawn without a travel), and so is one
    /// without a travel `line` (none is held at the world origin; the next strike holds it).
    pub fn strike(
        &mut self,
        event: &CombatEventVisual,
        line: Option<WorldLine>,
        presented: &[BubbleRenderInstance],
        context: &mut BeamContext<'_>,
    ) -> bool {
        let CombatEventVisual::BeamVisual {
            source,
            owner,
            ends: Some(StrikeEnds { attacker, target }),
            ..
        } = *event
        else {
            return false;
        };
        let Some(effect) = context.tables.travel(source) else {
            return false;
        };
        let Some((sustain, look)) = context
            .catalog
            .effect(effect)
            .and_then(|look| look.sustain.map(|sustain| (sustain, look)))
        else {
            return false;
        };
        let period = bubble_of(presented, attacker)
            .and_then(|bubble| bubble.attack_swing)
            .map_or_else(
                || {
                    look.layers
                        .iter()
                        .map(|layer| layer.start + layer.duration)
                        .fold(0.0_f32, f32::max)
                },
                |swing| f32::from(swing.period_ticks) * TICK_SECONDS,
            );
        let deadline = context.battle_now + f64::from(period + sustain.grace);
        let key = (attacker, source);
        match self
            .slots
            .binary_search_by_key(&key, |slot| (slot.attacker, slot.source))
        {
            Ok(index) if self.slots[index].effect == effect => {
                let slot = &mut self.slots[index];
                slot.target = target;
                slot.deadline = deadline;
                true
            }
            found => {
                let index = match found {
                    Ok(index) => {
                        // The weapon's look changed (a mode switch): the old beam goes.
                        let old = self.slots.remove(index);
                        fade(
                            (&mut self.fading, self.limit),
                            old,
                            context.catalog,
                            context.runtime,
                            context.now,
                        );
                        index
                    }
                    Err(index) => index,
                };
                if self.slots.len() >= self.limit {
                    self.refused += 1;
                    return true;
                }
                // Review round 1, R2-7: no line, no beam at the world origin.
                let Some(line) = line else {
                    return true;
                };
                let request = super::runtime::SpawnRequest {
                    effect,
                    anchor: line.from,
                    bound: beam_bound(line),
                    line: Some(line),
                    delay: 0.0,
                };
                let held = context
                    .runtime
                    .hold(context.catalog, &request, context.now, false);
                let Some(handle) = held else {
                    // The effect pool is full: refused, as a full table is (R2-2).
                    self.refused += 1;
                    return true;
                };
                {
                    self.slots.insert(
                        index,
                        BeamSlot {
                            attacker,
                            source,
                            target,
                            owner,
                            effect,
                            handle,
                            deadline,
                            burns: [None; 2],
                        },
                    );
                }
                true
            }
        }
    }

    /// [`Self::keep_with_looks`] without raised-body or strike-plane lookups.
    pub fn keep(
        &mut self,
        presented: &[BubbleRenderInstance],
        fog: Option<&BattleFog>,
        view: Option<Vec3>,
        context: &mut BeamContext<'_>,
    ) {
        self.keep_with_looks(presented, fog, view, None, None, context);
    }

    /// Keeps every held beam on its two bubbles in `presented` (the presented frame, in entity
    /// id order), seen by the camera looking along `view`, and cut by `fog` where the viewer
    /// does not see another player's beam; releases the beams whose attacker or target is not
    /// presented or whose deadline has passed. Raised attackers use their underside muzzle from
    /// `looks`; foot-plane beams against raised targets end on the pillar foot.
    pub fn keep_with_looks(
        &mut self,
        presented: &[BubbleRenderInstance],
        fog: Option<&BattleFog>,
        view: Option<Vec3>,
        looks: Option<&RaisedLooks>,
        planes: Option<&StrikePlanes>,
        context: &mut BeamContext<'_>,
    ) {
        let (catalog, tables, now) = (context.catalog, context.tables, context.now);
        let battle_now = context.battle_now;
        let runtime = &mut *context.runtime;
        self.fading.retain(|(handle, until)| {
            let over = *until <= now;
            if over {
                runtime.retire(*handle);
            }
            !over
        });
        let fading = (&mut self.fading, self.limit);
        self.slots.retain_mut(|slot| {
            let ends = bubble_of(presented, slot.attacker).zip(bubble_of(presented, slot.target));
            let Some((attacker, target)) = ends.filter(|_| battle_now <= slot.deadline) else {
                fade((&mut *fading.0, fading.1), *slot, catalog, runtime, now);
                return false;
            };
            let target_foot = match (looks, planes) {
                (Some(looks), Some(planes))
                    if planes.plane_for(slot.source) == StrikePlane::Foot =>
                {
                    looks
                        .get(target.unit_type)
                        .map(|look| (look.pillar.foot_radius, [0.0, 0.0]))
                }
                _ => None,
            };
            let line = beam_line_for(
                attacker,
                target,
                tables.muzzle(attacker.unit_type),
                looks,
                target_foot,
                view,
            );
            if !runtime.update_held_line(slot.handle, line, beam_bound(line)) {
                return false;
            }
            let clip = match fog {
                Some(fog) if fog.viewer() != Some(slot.owner) => super::systems::shot_clip(
                    line,
                    catalog
                        .effect(slot.effect)
                        .map_or(ShotReach::default(), |effect| effect.shot_reach),
                    |x, y| fog.sees(x, y),
                ),
                _ => NO_CLIP,
            };
            runtime.set_fog_clip(slot.handle, clip);
            // The strikes' burns stay on the beam's end, on the struck bubble's outline.
            for burn in &mut slot.burns {
                if let Some(handle) = *burn {
                    if !runtime.move_anchor(handle, line.to) {
                        *burn = None;
                    }
                }
            }
            true
        });
    }

    /// Gives the beam that strike `event` refreshed or held its burn, `burn` (the strike's
    /// impact, just spawned), so [`Self::keep`] moves it with the beam's end; the slot's older
    /// burn is kept as its second, and the one before is left where it is (it has ended, or
    /// ends within a frame or two). A strike of no held beam does nothing.
    pub fn attach_burn(&mut self, event: &CombatEventVisual, burn: EffectHandle) {
        let CombatEventVisual::BeamVisual {
            source,
            ends: Some(StrikeEnds { attacker, .. }),
            ..
        } = *event
        else {
            return;
        };
        if let Ok(index) = self
            .slots
            .binary_search_by_key(&(attacker, source), |slot| (slot.attacker, slot.source))
        {
            let burns = &mut self.slots[index].burns;
            burns[1] = burns[0];
            burns[0] = Some(burn);
        }
    }

    /// The beams held now, sorted by attacker and weapon.
    #[must_use]
    pub fn slots(&self) -> &[BeamSlot] {
        &self.slots
    }

    /// The table's retained buffers, as `(name, address, capacity in elements)`, which an
    /// allocation would move or grow: the held beams and the released ones fading out.
    #[must_use]
    pub fn buffers(&self) -> [(&'static str, usize, usize); 2] {
        [
            (
                "beams.slots",
                self.slots.as_ptr().addr(),
                self.slots.capacity(),
            ),
            (
                "beams.fading",
                self.fading.as_ptr().addr(),
                self.fading.capacity(),
            ),
        ]
    }
}

/// Releases the beam held in `slot` at `now`: its held layers erode out over the look's exit,
/// and the beam is ended once that exit is over ([`HeldBeams::keep`]), or at once when as many
/// beams as the table holds are already fading.
fn fade(
    (fading, limit): (&mut Vec<(EffectHandle, f64)>, usize),
    slot: BeamSlot,
    catalog: &EffectCatalog,
    runtime: &mut EffectRuntime,
    now: f64,
) {
    if fading.len() >= limit {
        runtime.retire(slot.handle);
        return;
    }
    runtime.release(slot.handle, now);
    let exit = catalog
        .effect(slot.effect)
        .map_or(0.0, |effect| effect.held_exit);
    fading.push((slot.handle, now + f64::from(exit)));
}

/// What [`keep_beams`] reads to put the held beams on their bubbles: the battle, the fog,
/// the battle camera (its view direction), and the raised-body and strike-plane tables.
type BeamWorld<'w, 's> = (
    Option<Res<'w, crate::battle_pipeline::session::BattleSession>>,
    Option<Res<'w, BattleFog>>,
    Query<'w, 's, &'static GlobalTransform, With<crate::RtsCamera>>,
    Option<Res<'w, RaisedLooks>>,
    Option<Res<'w, StrikePlanes>>,
);

/// Keeps the held beams on their bubbles once a frame, after the frame's strikes.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn keep_beams(
    beams: Option<ResMut<'_, HeldBeams>>,
    catalog: Option<Res<'_, EffectCatalog>>,
    tables: Option<Res<'_, UnitEffectTables>>,
    runtime: Option<ResMut<'_, EffectRuntime>>,
    time: Res<'_, Time<Virtual>>,
    (session, fog, cameras, raised_looks, strike_planes): BeamWorld<'_, '_>,
) {
    let (Some(mut beams), Some(catalog), Some(tables), Some(mut runtime)) =
        (beams, catalog, tables, runtime)
    else {
        return;
    };
    let view = cameras
        .get_single()
        .ok()
        .map(|transform| transform.forward().as_vec3());
    let presented = session.as_deref().map_or(&[][..], |session| {
        session.frames.presented().bubbles.as_slice()
    });
    let battle_now = session.as_deref().map_or(0.0, |session| {
        battle_seconds(session.frames.presented_instant())
    });
    let looks = session
        .as_deref()
        .map(crate::battle_pipeline::session::BattleSession::raised_looks)
        .filter(|looks| !looks.is_empty())
        .or(raised_looks.as_deref());
    let planes = session
        .as_deref()
        .map(crate::battle_pipeline::session::BattleSession::strike_planes)
        .filter(|planes| !planes.is_empty())
        .or(strike_planes.as_deref());
    let mut context = BeamContext {
        catalog: &catalog,
        tables: &tables,
        runtime: &mut runtime,
        now: time.elapsed_secs_f64(),
        battle_now,
    };
    beams.keep_with_looks(presented, fog.as_deref(), view, looks, planes, &mut context);
}

/// The most units of `archetype` one player fields at the standard supply cap
/// ([`sim_core::production::STANDARD_SUPPLY_CAP`]): `cap / its supply cost`, divided in half
/// units (a free unit counts as costing 1; plan `2026-12-05-half-unit-supply` D-8), or, for a hangar's member, which is fielded only through its hangar units
/// (plan `2026-11-28-carrier-interceptors` D-11), `cap / the hangar unit's supply cost ×
/// max_count`, the largest over the hangars that launch it. Runs once at load over the catalog.
fn units_per_player(
    units: &sim_core::catalog::UnitCatalog,
    archetype: &sim_core::catalog::UnitArchetype,
) -> u32 {
    let cap = sim_core::production::STANDARD_SUPPLY_CAP.halves();
    // A free unit counts as costing one whole supply, two halves.
    let cost = |unit: &sim_core::catalog::UnitArchetype| {
        if unit.supply_cost.is_zero() {
            2
        } else {
            unit.supply_cost.halves()
        }
    };
    let launched = units
        .archetypes()
        .filter_map(|host| {
            host.capabilities
                .hangar
                .filter(|hangar| hangar.member == archetype.unit_type_id)
                .map(|hangar| (cap / cost(host)).saturating_mul(u32::from(hangar.max_count)))
        })
        .max();
    launched.unwrap_or(cap / cost(archetype))
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    clippy::panic,
    reason = "a failed test is a panic"
)]
mod tests {
    use super::*;
    use sim_types::{
        AnimState, Concealment, ShapeKind, SilhouetteClass, StanceView, StatusFlags, UnitTypeId,
        WeaponVisualKind,
    };

    /// A unit bubble of entity `id` at map `(x, y)` standing at altitude `altitude`.
    fn bubble(id: u32, x: f32, y: f32, altitude: f32, radius: f32) -> BubbleRenderInstance {
        BubbleRenderInstance {
            entity_id: EntityId(id),
            shape: ShapeKind::UnitSphere,
            silhouette: SilhouetteClass::HeavyHex,
            unit_type: UnitTypeId::default(),
            owner: PlayerId(0),
            world_pos: [x, y, altitude],
            ground_z: 0.0,
            radius,
            velocity: [0.0; 2],
            heading_angle_rad: 0.0,
            aim_angle_rad: 0.0,
            is_attacking: true,
            weapon_visual: WeaponVisualKind::LaserBeam,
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
            barrier_ratio: 1.0,
            housed: false,
            mode_zone: None,
            cliff_jump: None,
            carried: None,
        }
    }

    #[test]
    fn a_flyers_beam_leaves_its_own_bubble_and_ends_on_the_targets_glass() {
        // A flyer hovering 2.5 above the ground beams at a ground unit 6 units away.
        let flyer = bubble(1, 0.0, 0.0, 2.5, 0.6);
        let ground = bubble(2, 6.0, 0.0, 0.0, 0.5);
        let line = beam_line(&flyer, &ground, 0.6, None);
        let centre = Vec3::new(0.0, 3.1, 0.0);
        assert!(
            (line.from.distance(centre) - 0.6).abs() < 1e-4,
            "the muzzle is on the flyer's own glass, not below it: {:?}",
            line.from
        );
        let target = Vec3::new(6.0, 0.5, 0.0);
        let reach = 0.5 + super::super::struck::SURFACE_MARGIN;
        assert!(
            (line.to.distance(target) - reach).abs() < 1e-4,
            "{:?}",
            line.to
        );
        assert!(line.to.x < 6.0, "the end faces the attacker");
        assert_eq!(line.seen, u64::MAX, "a beam is drawn whole");
    }

    #[test]
    fn the_muzzle_never_passes_four_fifths_of_a_short_beam() {
        let attacker = bubble(1, 0.0, 0.0, 0.0, 0.5);
        let target = bubble(2, 0.9, 0.0, 0.0, 0.5);
        let line = beam_line(&attacker, &target, 5.0, None);
        let start = Vec3::new(0.0, 0.5, 0.0);
        let span = start.distance(line.to);
        assert!((line.from.distance(start) - 0.8 * span).abs() < 1e-4);
    }

    #[test]
    fn units_standing_on_one_point_still_give_a_line() {
        let attacker = bubble(1, 2.0, 2.0, 0.0, 0.5);
        let target = bubble(2, 2.0, 2.0, 0.0, 0.5);
        let line = beam_line(&attacker, &target, 0.5, None);
        assert!(line.from.is_finite() && line.to.is_finite());
    }

    #[test]
    fn u10_raised_shooter_beam_starts_at_underside_and_others_unchanged() {
        use crate::raised::{MuzzleLookF32, PillarLookF32, RaisedLook};
        let raised_type = UnitTypeId(28);
        let other_type = UnitTypeId(1);
        let look = RaisedLook {
            hover_height: 3.0,
            glide_radius: 1.6,
            drawn_radius: 1.0,
            sheet_radius: 0.85 * 1.45,
            column_proxy_radius: 1.0 + 0.8 + 0.3,
            sheet_proxy_radius: 0.85 * 1.45 + 0.8 + 0.3,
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
        let looks = RaisedLooks::from_entries([(raised_type, look)]);

        // Raised shooter at (1.0, 2.0), lifted bottom 2.0, radius 1.0 -> centre (1.0, 3.0, 2.0).
        let mut raised = bubble(1, 1.0, 2.0, 2.0, 1.0);
        raised.unit_type = raised_type;
        let target = bubble(2, 1.0, 8.0, 0.0, 0.5);
        let line = beam_line_with_looks(&raised, &target, 1.0, Some(&looks), None);
        // Target is along +map_y (+Z in Bevy world space): start is (1.0, 3.0 - 0.8, 2.0 + 0.35).
        assert!(
            line.from.distance(Vec3::new(1.0, 2.2, 2.35)) < 1e-4,
            "raised underside muzzle: {:?}",
            line.from
        );

        // Non-raised shooter stays identical with or without RaisedLooks.
        let mut plain = bubble(3, 1.0, 2.0, 0.0, 0.5);
        plain.unit_type = other_type;
        let expected = beam_line(&plain, &target, 0.5, None);
        let with_looks = beam_line_with_looks(&plain, &target, 0.5, Some(&looks), None);
        assert_eq!(with_looks, expected);
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "a failed test is a panic")]
mod bound_tests {
    //! The per-player bound of [`super::units_per_player`]: supply for a trained unit, the
    //! hangar for a member (plan `2026-11-28-carrier-interceptors` D-11).
    use super::units_per_player;
    use sim_core::production::STANDARD_SUPPLY_CAP;

    #[test]
    fn a_member_is_bounded_by_its_hangar_and_a_trained_unit_by_its_supply() {
        let mut units = sim_fixtures::shipped_catalogs().units;
        let (host, hangar) = units
            .archetypes()
            .find_map(|arch| {
                arch.capabilities
                    .hangar
                    .map(|hangar| (arch.unit_type_id, hangar))
            })
            .expect("the shipped catalog has a hangar unit");
        // Whole in the shipped catalog: the bound divides in half units, which equals this.
        let host_supply = units.get(host).expect("the host").supply_cost.ceil_whole();
        let member = units.get(hangar.member).expect("the member");
        assert_eq!(
            units_per_player(&units, member),
            STANDARD_SUPPLY_CAP.ceil_whole() / host_supply * u32::from(hangar.max_count),
            "a member is fielded only through its hangar units"
        );
        let trained = units.get(host).expect("the host");
        assert_eq!(
            units_per_player(&units, trained),
            STANDARD_SUPPLY_CAP.ceil_whole() / host_supply
        );
        // A bigger magazine raises the member's bound in the same binary (data, not code).
        units
            .get_mut(host)
            .expect("the host")
            .capabilities
            .hangar
            .as_mut()
            .expect("its hangar")
            .max_count = 16;
        let member = units.get(hangar.member).expect("the member");
        assert_eq!(
            units_per_player(&units, member),
            STANDARD_SUPPLY_CAP.ceil_whole() / host_supply * 16
        );
    }

    /// Plan `2026-12-05-half-unit-supply` D-8: the bound divides in half units, so a unit of
    /// half a supply is fielded 400 times at the cap, and a free one 200 times.
    #[test]
    fn a_half_supply_unit_is_fielded_four_hundred_times() {
        let mut units = sim_fixtures::shipped_catalogs().units;
        let id = units
            .archetypes()
            .find(|a| a.capabilities.hangar.is_none() && !a.supply_cost.is_zero())
            .map(|a| a.unit_type_id)
            .expect("a unit with supply");
        units.get_mut(id).expect("the unit").supply_cost = sim_types::Supply::HALF;
        let half = units.get(id).expect("the unit");
        assert_eq!(units_per_player(&units, half), 400);
        units.get_mut(id).expect("the unit").supply_cost = sim_types::Supply::ZERO;
        let free = units.get(id).expect("the unit");
        assert_eq!(units_per_player(&units, free), 200);
    }
}
