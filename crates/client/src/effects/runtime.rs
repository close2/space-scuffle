//! The live effects of a session and the instances they draw this frame (plan §5.6).
//!
//! # Responsibility
//! Owns [`EffectRuntime`]: the [`EffectInstancePool`], the [`ParticlePool`], the spawn
//! sequence, the retained [`EffectFrame`] (cards and lights of this frame, the cards sorted
//! back to front) and the retained decal table ([`super::decal_table`]: one row per lasting
//! decal, rewritten only when its effect changes). [`EffectRuntime::spawn`] starts an effect;
//! [`EffectRuntime::build_frame`] ages everything, brings the decal rows up to date and
//! rebuilds the cards from the effects' state. The decals themselves are aged where they are
//! drawn, on the GPU (plan `2026-11-19-retained-effect-instances` D-5);
//! [`EffectRuntime::evaluate_decals`] ages them with the Rust reference for tests and tools.
//!
//! # How it fits
//! Layers keep no per-instance state: every frame each live effect's layers are evaluated from
//! its birth time, bound values and seed, so the picture is a pure function of the event
//! stream and `Time<Virtual>`. Particles are the exception (they integrate), held in their `SoA`
//! pool. The renderer uploads the frame and the decal rows' changes; the light pool applies its
//! lights.
//!
//! # Budget and level of detail
//! `Critical` layers are written first, then `Detail` layers, each pool up to its budget. A
//! detail card that finds no room is skipped, and the oldest `Minor` or `Ambient` effect's
//! detail is retired (it erodes out over 0.1 s). A class cap counts an effect only while its
//! fire (its non-decal layers) is alive; an effect spawned over its class cap keeps its detail
//! and the oldest burning effect of its class gives its detail up instead (Amendment 7).
//! Decals are reserved whole at birth ([`super::ledger`]): above the pool's pressure mark the
//! oldest lasting marks erode out over 0.25 s to make room, an effect that still finds no room
//! draws no decal at all, and a reserved decal is drawn every frame until it ends or erodes.
//! Layers smaller than `min_screen_px` are skipped (a decal by the aging pass, which decides
//! its level of detail every frame on the GPU); bursts
//! scale with projected size and halve in a crowd of `Major` effects (`budget` functions).
//!
//! # Invariants
//! - All vectors are allocated at construction from the budget and only cleared and refilled,
//!   so a steady frame allocates nothing.
//! - Cards are sorted back to front by view depth in place (`sort_unstable_by` on a retained
//!   index list), once per frame.

use super::binding::{resolve_value, BoundValues};
use super::budget::{
    burst_count, crowd_factor, layer_admitted, lod_skips, particle_scale, projected_px_with,
    retire_fade,
};
use super::catalog::schema::{
    Binding, CardShape, EffectClass, EventKind, Orient, ParticleOrient, Priority, RingMapping,
    RotationDef,
};
use super::catalog::{
    Block, Breakup, CardLook, CurveId, DistortionLook, EffectCatalog, EffectId, ElementRef, Layer,
    Pool, RibbonLook,
};
use super::decal_table::DecalTable;
use super::ground::EffectGround;
use super::indices::{OldestHeap, RecentLines};
use super::instances::{
    DecalInstance, LightInstance, SpriteInstance, FLAG_ARC, FLAG_CRESCENT, FLAG_DARKEN,
    FLAG_FOG_CLIP, FLAG_MIRROR, FLAG_POLAR, NO_NOISE, ORIENT_CAMERA, ORIENT_GROUND, ORIENT_RIBBON,
    ORIENT_RIBBON_GROUND, ORIENT_STRETCHED, ORIENT_UPRIGHT, ORIENT_VERTICAL, SHAPE_FRONT,
    SHAPE_MEMBRANE, SHAPE_RADIAL, SHAPE_TEXTURE,
};
use super::ledger::{mark_fade, BudgetLedger, MARK_RETIRE_SECS};
use super::particles::{Burst, LineClip, ParticlePool};
use super::placement::{hash3, instance_count, place, placed_seen, unit_float, WorldLine};
use super::pool::{EffectHandle, EffectInstance, EffectInstancePool, LineFrame, MarksCache};
use super::sector::{Opening, Sector};
use bevy::math::{Vec2, Vec3};
use bevy::prelude::Resource;
use sim_types::{EffectSource, UnitTypeId};

/// Soft-step width of the erosion threshold of an element without breakup.
const DEFAULT_SOFTNESS: f32 = 0.08;

/// The most newborn effects remembered for whoever asks for them once a frame.
const NEWBORNS: usize = 512;

/// An effect born since the sounds last asked ([`EffectRuntime::newborns`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Newborn {
    /// The effect.
    pub effect: EffectHandle,
    /// For a shot, who fired it and with which weapon.
    pub shooter: Option<EffectSource>,
    /// For the death of a structure, its type.
    pub fallen: Option<UnitTypeId>,
    /// Whether it began before it was born here: a stance or status that was there before it came
    /// into view.
    pub late: bool,
}

/// The camera the frame is built for. Made by [`CameraView::new`], which caches the tangent of
/// half its field of view (plan `2026-11-19-retained-effect-instances` D-3).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraView {
    /// Position in world space.
    pub position: Vec3,
    /// Unit view direction.
    pub forward: Vec3,
    /// Vertical field of view, radians.
    pub fov_y: f32,
    /// Viewport height in pixels.
    pub viewport_px: f32,
    /// Viewport width over height.
    pub aspect: f32,
    /// `tan(fov_y / 2)`, computed once.
    // PERFORMANCE RATIONALE:
    // Why: `pixels` and `sees` computed `tan(fov_y / 2)` per call, several times per instance.
    // What: Computed once in `new`; `fov_y` stays public for reading.
    // Trade-off: Assigning `fov_y` after `new` would leave it stale; cameras are made by `new`.
    half_tan: f32,
}

impl CameraView {
    /// A camera at `position` (world space) looking along the unit `forward`, with vertical
    /// field of view `fov_y` (radians), a viewport `viewport_px` pixels high and `aspect` its
    /// width over its height.
    #[must_use]
    pub fn new(position: Vec3, forward: Vec3, fov_y: f32, viewport_px: f32, aspect: f32) -> Self {
        Self {
            position,
            forward,
            fov_y,
            viewport_px,
            aspect,
            half_tan: (fov_y * 0.5).tan(),
        }
    }

    /// `tan(fov_y / 2)`.
    #[must_use]
    pub const fn half_tan(&self) -> f32 {
        self.half_tan
    }

    /// Depth of `point` along the view direction.
    #[must_use]
    pub fn depth(&self, point: Vec3) -> f32 {
        (point - self.position).dot(self.forward)
    }

    /// Projected height in pixels of a world length `size` at `point`.
    #[must_use]
    pub fn pixels(&self, size: f32, point: Vec3) -> f32 {
        projected_px_with(size, self.depth(point), self.half_tan, self.viewport_px)
    }

    /// Whether `point` is inside the view cone.
    #[must_use]
    pub fn sees(&self, point: Vec3) -> bool {
        let depth = self.depth(point);
        if depth <= 0.0 {
            return false;
        }
        let lateral = (point - self.position - self.forward * depth).length();
        let half_height = depth * self.half_tan;
        lateral <= half_height * self.aspect.max(1.0) * 1.05
    }
}

/// Counters of what the budget did, for diagnostics and tests.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EffectStats {
    /// Effects spawned.
    pub spawned: u64,
    /// Effects refused because the instance pool was full.
    pub refused: u64,
    /// Critical instances that found their pool full (a sizing defect).
    pub critical_overflow: u64,
    /// Detail instances skipped for want of room.
    pub detail_skipped: u64,
    /// Card and particle instances skipped as too small on screen. Decals are not counted: their
    /// level of detail is decided where they are aged, on the GPU, every frame (plan
    /// `2026-11-19-retained-effect-instances` D-15).
    pub lod_skipped: u64,
    /// Effects whose detail was retired.
    pub retired: u64,
    /// Line requests merged into a live effect of the same line (a line whose searches land
    /// on several ticks).
    pub merged_lines: u64,
    /// Lasting marks retired (eroded out) to make room in the decal pool.
    pub marks_retired: u64,
    /// Effects that found no room for their decals and draw none.
    pub marks_refused: u64,
}

/// What one frame draws.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EffectFrame {
    /// Cards in build order.
    cards: Vec<SpriteInstance>,
    /// Depth of each card along the view.
    depth: Vec<f32>,
    /// Retained sort keys of `cards`: [`card_sort_key`] of each card's depth and index.
    order: Vec<u64>,
    /// Cards back to front: what the renderer uploads.
    pub sorted: Vec<SpriteInstance>,
    /// Whether the decal rows are drawn this frame: set by every build; a test's bare picture
    /// clears it after the build (the decals are aged on the GPU from the retained rows, so
    /// there is no per-frame decal list to empty).
    pub draw_decals: bool,
    /// The rows of the decal table aged on the CPU, one per row of its order (a row that draws
    /// nothing as [`super::decal_table::hidden_decal`]); filled only under
    /// [`super::render::EffectDecalSource::Cpu`] by [`EffectRuntime::age_decals_on_cpu`], and
    /// uploaded in place of the compute pass's output (D-10 check 2). Empty otherwise.
    pub aged_decals: Vec<DecalInstance>,
    /// Point lights.
    pub lights: Vec<LightInstance>,
    /// Distortion discs (drawn in the transmissive phase, unsorted: each only bends the
    /// opaque scene, so their order does not matter).
    pub distortions: Vec<SpriteInstance>,
    /// Cards written this frame (not particles).
    card_count: u32,
    /// Cards this frame that darken what lies under them: the first this many of `sorted`
    /// (they sort as the farthest), which the renderer draws in its darkening item.
    pub darkening_cards: u32,
    /// Live decal rows that darken what lies under them (the table's count, D-15).
    pub darkening_decals: u32,
}

impl EffectFrame {
    /// A frame with room for `cards` cards (cards and particles), `decals`, `lights` and
    /// `distortions`.
    fn with_capacity(cards: usize, decals: usize, lights: usize, distortions: usize) -> Self {
        Self {
            cards: Vec::with_capacity(cards),
            depth: Vec::with_capacity(cards),
            order: Vec::with_capacity(cards),
            sorted: Vec::with_capacity(cards),
            draw_decals: true,
            aged_decals: Vec::with_capacity(decals),
            lights: Vec::with_capacity(lights),
            distortions: Vec::with_capacity(distortions),
            card_count: 0,
            darkening_cards: 0,
            darkening_decals: 0,
        }
    }

    /// Address and capacity of every retained vector, which an allocation would change.
    #[must_use]
    pub fn buffers(&self) -> [(usize, usize); 7] {
        [
            (self.cards.as_ptr() as usize, self.cards.capacity()),
            (self.depth.as_ptr() as usize, self.depth.capacity()),
            (self.order.as_ptr() as usize, self.order.capacity()),
            (self.sorted.as_ptr() as usize, self.sorted.capacity()),
            (
                self.aged_decals.as_ptr() as usize,
                self.aged_decals.capacity(),
            ),
            (self.lights.as_ptr() as usize, self.lights.capacity()),
            (
                self.distortions.as_ptr() as usize,
                self.distortions.capacity(),
            ),
        ]
    }
}

/// The session's live effects.
#[derive(Resource, Debug, Clone, PartialEq)]
pub struct EffectRuntime {
    /// Live effect instances: private, so that every change of an effect goes through the
    /// runtime's API, which marks its decal rows dirty (D-5); read through [`Self::pool`].
    pool: EffectInstancePool,
    /// Live particles.
    pub particles: ParticlePool,
    /// Effects spawned since the runtime was made; seeds the layers' hash.
    sequence: u32,
    /// The frame being drawn.
    pub frame: EffectFrame,
    /// Budget counters.
    pub stats: EffectStats,
    /// Burning effects per class and decal reservations, recounted every frame.
    pub ledger: BudgetLedger,
    /// Time of the last build, seconds.
    last_build: Option<f64>,
    /// The camera of the last build (the GPU ages the decal rows for it, D-5).
    last_camera: Option<CameraView>,
    /// When set, only layers of this priority are drawn and fired (diagnostics: the effect
    /// lab and the GPU tests isolate the `Critical` layers to measure their footprint); set
    /// through [`Self::set_only`].
    only: Option<Priority>,
    /// Effects spawned or held since the runtime was made, by effect id (diagnostics and tests:
    /// which effect a death or a status laid).
    pub spawned_per_effect: Vec<u32>,
    /// The spawn path's bounded indices (D-4).
    indices: SpawnIndices,
    /// The retained decal rows (D-5).
    table: DecalTable,
    /// Effects born since [`Self::forget_newborns`], at most [`NEWBORNS`].
    newborns: Vec<Newborn>,
}

/// The live effects the spawn path asks for, indexed (plan
/// `2026-11-19-retained-effect-instances` D-4).
#[derive(Debug, Clone, PartialEq, Eq)]
struct SpawnIndices {
    /// Live line effects a line request may join.
    lines: RecentLines,
    /// Oldest burning effect per class, by [`EffectClass::index`].
    fire: [OldestHeap; 3],
    /// Oldest effect holding decal slots.
    marks: OldestHeap,
    /// Oldest effect drawing detail.
    detail: OldestHeap,
}

impl SpawnIndices {
    /// Empty indices for a pool of `capacity` slots.
    fn with_capacity(capacity: u32) -> Self {
        Self {
            lines: RecentLines::with_capacity(capacity),
            fire: [
                OldestHeap::with_capacity(capacity),
                OldestHeap::with_capacity(capacity),
                OldestHeap::with_capacity(capacity),
            ],
            marks: OldestHeap::with_capacity(capacity),
            detail: OldestHeap::with_capacity(capacity),
        }
    }

    /// Removes every entry.
    fn clear(&mut self) {
        self.lines.clear();
        for heap in &mut self.fire {
            heap.clear();
        }
        self.marks.clear();
        self.detail.clear();
    }
}

/// Where and how an effect is spawned.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpawnRequest {
    /// The effect.
    pub effect: EffectId,
    /// Anchor in world space.
    pub anchor: Vec3,
    /// Values bound from the event.
    pub bound: BoundValues,
    /// The event's line, from the anchor onward.
    pub line: Option<WorldLine>,
    /// Extra delay before the effect starts, seconds (a projectile's flight).
    pub delay: f32,
}

impl EffectRuntime {
    /// An empty runtime sized by `catalog`'s budget.
    #[must_use]
    pub fn new(catalog: &EffectCatalog) -> Self {
        let budget = &catalog.budget;
        let cards = (budget.sprites + budget.particles) as usize;
        Self {
            pool: EffectInstancePool::with_capacity(budget.effects),
            particles: ParticlePool::with_capacity(budget.particles),
            sequence: 0,
            frame: EffectFrame::with_capacity(
                cards,
                budget.decals as usize,
                budget.lights as usize,
                budget.distortions as usize,
            ),
            stats: EffectStats::default(),
            ledger: BudgetLedger::default(),
            last_build: None,
            last_camera: None,
            only: None,
            spawned_per_effect: vec![0; catalog.effects.len()],
            indices: SpawnIndices::with_capacity(budget.effects),
            table: DecalTable::with_capacity(budget.decals, budget.effects),
            newborns: Vec::with_capacity(NEWBORNS),
        }
    }

    /// The live effect instances.
    #[must_use]
    pub const fn pool(&self) -> &EffectInstancePool {
        &self.pool
    }

    /// The priority filter: when set, only layers of this priority are drawn and fired.
    #[must_use]
    pub const fn only(&self) -> Option<Priority> {
        self.only
    }

    /// Sets the priority filter; every effect's decal rows are rewritten at the next frame.
    pub fn set_only(&mut self, only: Option<Priority>) {
        if self.only != only {
            self.only = only;
            self.table.mark_all();
        }
    }

    /// The retained decal rows.
    #[must_use]
    pub const fn decal_table(&self) -> &DecalTable {
        &self.table
    }

    /// Marks every effect's decal rows dirty, so the next frame rewrites the whole table
    /// (tests: a table rebuilt from scratch).
    pub fn rewrite_all_decals(&mut self) {
        self.table.mark_all();
    }

    /// Address and capacity of every index of the spawn path, which an allocation would change
    /// (tests: the indices never grow).
    #[must_use]
    pub fn index_buffers(&self) -> [(usize, usize); 6] {
        let indices = &self.indices;
        [
            indices.lines.buffer(),
            indices.fire[0].buffer(),
            indices.fire[1].buffer(),
            indices.fire[2].buffer(),
            indices.marks.buffer(),
            indices.detail.buffer(),
        ]
    }

    /// How many instances of `effect` were spawned or held since the runtime was made.
    #[must_use]
    pub fn spawned_of(&self, effect: EffectId) -> u32 {
        self.spawned_per_effect
            .get(usize::from(effect.0))
            .copied()
            .unwrap_or(0)
    }

    /// Spawns `request` at time `now` (seconds of `Time<Virtual>`). A request for a line
    /// that a live effect already draws (the same effect and the same far end) adds the
    /// search points it sees to that effect instead and returns `None`: a line whose searches
    /// land one after another on several ticks (the spine line, B-85) is one effect whose
    /// travel delays already place each search's instances at its time.
    pub fn spawn(
        &mut self,
        catalog: &EffectCatalog,
        request: &SpawnRequest,
        now: f64,
    ) -> Option<EffectHandle> {
        if let Some(line) = request.line {
            if self.merge_line(catalog, request.effect, line, now) {
                self.stats.merged_lines += 1;
                return None;
            }
        }
        let effect = catalog.effect(request.effect)?;
        let birth = now + f64::from(request.delay);
        let line_delay = max_line_delay(&effect.layers, request.line);
        let lifetime = one_shot_lifetime(effect, &request.bound);
        let spans = effect_spans(effect, request);
        // A newborn effect is never the one stripped: over its class cap, the oldest burning
        // effect of its class gives its detail up (Amendment 7).
        let over_cap = self.ledger.burning(effect.class)
            >= catalog.budget.class_caps[effect.class.index()]
            && !self.retire_oldest_fire(effect.class, now);
        let burning = spans.fire > 0.0 && !over_cap;
        let decal_slots = self.reserve_marks(catalog, effect.class, burning, spans.decals, now);
        let instance = EffectInstance {
            effect: request.effect,
            class: effect.class,
            birth,
            end: birth + f64::from(lifetime + line_delay),
            anchor: request.anchor,
            bound: request.bound,
            line: request.line,
            seed: instance_seed(self.sequence, effect.salt),
            detail_retired_at: over_cap.then_some(birth),
            has_detail: effect
                .layers
                .iter()
                .any(|layer| layer.priority == Priority::Detail),
            fire_end: birth + f64::from(spans.fire),
            decal_end: birth + f64::from(spans.decal),
            decal_slots,
            marks_retired_at: None,
            bursts_through: f32::NEG_INFINITY,
            held: false,
            released_at: None,
            held_exit: 0.0,
            oneshot_end: birth,
            fog_clip: NO_CLIP,
            fog_feather: 0.0,
            line_frame: LineFrame::of(request.line),
            marks: MarksCache::UNSET,
        };
        self.place(&instance, effect.event == EventKind::Line)
    }

    /// The effects born since [`Self::forget_newborns`], for the sounds ([`crate::sound`]). A client
    /// without sound never forgets them and keeps the first few.
    #[must_use]
    pub fn newborns(&self) -> &[Newborn] {
        &self.newborns
    }

    /// Notes that `shooter` fired the shot `effect`, which was born last.
    pub fn set_shooter(&mut self, effect: EffectHandle, shooter: Option<EffectSource>) {
        if let Some(born) = self
            .newborns
            .last_mut()
            .filter(|born| born.effect == effect)
        {
            born.shooter = shooter;
        }
    }

    /// Notes that `effect`, which was born last, is the death of a structure of the type `fallen`.
    pub fn set_fallen(&mut self, effect: EffectHandle, fallen: UnitTypeId) {
        if let Some(born) = self
            .newborns
            .last_mut()
            .filter(|born| born.effect == effect)
        {
            born.fallen = Some(fallen);
        }
    }

    /// Starts the list of [`Self::newborns`] again.
    pub fn forget_newborns(&mut self) {
        self.newborns.clear();
    }

    /// The held effect `handle`, if it is still live (held or eroding out after release).
    #[must_use]
    pub fn held(&self, handle: EffectHandle) -> Option<&EffectInstance> {
        self.pool.get(handle).filter(|instance| instance.held)
    }

    /// Places `instance` in the pool and in the spawn path's indices (in the line index when it
    /// is an effect of a `line` event), and advances the spawn sequence.
    fn place(&mut self, instance: &EffectInstance, line: bool) -> Option<EffectHandle> {
        self.sequence = self.sequence.wrapping_add(1);
        let effect = usize::from(instance.effect.0);
        if let Ok(handle) = self.pool.spawn(*instance) {
            let (pool, indices) = (&self.pool, &mut self.indices);
            indices.fire[instance.class.index()].push(handle, instance.birth, pool);
            indices.marks.push(handle, instance.birth, pool);
            indices.detail.push(handle, instance.birth, pool);
            if line {
                indices.lines.push(handle, pool);
            }
            self.table.mark(handle.index);
            if self.newborns.len() < NEWBORNS {
                self.newborns.push(Newborn {
                    effect: handle,
                    shooter: None,
                    fallen: None,
                    late: instance.bursts_through != f32::NEG_INFINITY,
                });
            }
            self.stats.spawned += 1;
            if let Some(count) = self.spawned_per_effect.get_mut(effect) {
                *count = count.saturating_add(1);
            }
            Some(handle)
        } else {
            self.stats.refused += 1;
            None
        }
    }

    /// Holds `request`'s effect on a unit from time `now` until [`Self::release`]: its held
    /// layers come in and stay, its other layers play once (plan §5.4, WP8). With `settled`,
    /// the effect is shown as if it had been held long ago: its one-shot layers and bursts are
    /// over and its held layers are fully in (a unit first seen already in its stance).
    ///
    /// A held effect counts against no class cap and is never retired by the budget: it shows
    /// a unit's state, and there is at most one of each kind per unit. Its decals are reserved
    /// whole at once, as any effect's are.
    pub fn hold(
        &mut self,
        catalog: &EffectCatalog,
        request: &SpawnRequest,
        now: f64,
        settled: bool,
    ) -> Option<EffectHandle> {
        let age = if settled {
            f64::from(catalog.effect(request.effect)?.lifetime) + SETTLED_AGE
        } else {
            0.0
        };
        self.hold_aged(catalog, request, now, (age, settled))
    }

    /// Holds `request`'s effect from time `now` as one that began `age` seconds ago: every layer
    /// is drawn as if the effect had been watched from its start. With `late`, the particle
    /// bursts that fell due before `now` are over and are not fired.
    pub fn hold_aged(
        &mut self,
        catalog: &EffectCatalog,
        request: &SpawnRequest,
        now: f64,
        (age, late): (f64, bool),
    ) -> Option<EffectHandle> {
        let effect = catalog.effect(request.effect)?;
        let birth = now - age;
        let spans = effect_spans(effect, request);
        let decal_slots = self.reserve_marks(catalog, effect.class, false, spans.decals, now);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "an effect's age in seconds fits f32"
        )]
        let bursts_through = if late {
            (now - birth) as f32
        } else {
            f32::NEG_INFINITY
        };
        let instance = EffectInstance {
            effect: request.effect,
            class: effect.class,
            birth,
            end: f64::INFINITY,
            anchor: request.anchor,
            bound: request.bound,
            line: request.line,
            seed: instance_seed(self.sequence, effect.salt),
            detail_retired_at: None,
            has_detail: false,
            fire_end: birth + f64::from(spans.fire),
            decal_end: if spans.held_decals {
                f64::INFINITY
            } else {
                birth + f64::from(spans.decal)
            },
            decal_slots,
            marks_retired_at: None,
            bursts_through,
            held: true,
            released_at: None,
            held_exit: effect.held_exit,
            oneshot_end: birth + f64::from(effect.lifetime),
            fog_clip: NO_CLIP,
            fog_feather: 0.0,
            line_frame: LineFrame::of(request.line),
            marks: MarksCache::UNSET,
        };
        self.place(&instance, effect.event == EventKind::Line)
    }

    /// Moves the held effect `handle` to `anchor` (world space) with the values `bound`; a
    /// released or stale handle does nothing. Returns whether the effect is still held.
    pub fn update_held(&mut self, handle: EffectHandle, anchor: Vec3, bound: BoundValues) -> bool {
        match self.pool.get_mut(handle) {
            Some(instance) if instance.held && instance.released_at.is_none() => {
                if instance.anchor != anchor {
                    instance.anchor = anchor;
                    self.table.mark(handle.index);
                }
                if instance.bound != bound {
                    instance.bound = bound;
                    instance.marks.valid = false;
                    self.table.mark(handle.index);
                }
                true
            }
            _ => false,
        }
    }

    /// Makes the held effect `handle` `age` seconds old at `now`, so that its layers follow a
    /// clock other than `Time<Virtual>` (a countdown keeps to the simulation's ticks: it stands
    /// still in a pause and catches up when ticks arrive in a bunch). A burst already fired is
    /// not fired again. A released or stale handle does nothing.
    pub fn set_held_age(&mut self, handle: EffectHandle, now: f64, age: f64) {
        let Some(instance) = self.pool.get_mut(handle) else {
            return;
        };
        let shift = now - age - instance.birth;
        if !instance.held || instance.released_at.is_some() || shift == 0.0 {
            return;
        }
        instance.birth += shift;
        instance.fire_end += shift;
        instance.decal_end += shift;
        instance.oneshot_end += shift;
        if instance.decal_slots > 0 {
            instance.marks.valid = false;
            self.table.mark(handle.index);
        }
    }

    /// Moves the held tether `handle` to `line` (world space; its anchor is the line's start)
    /// with the values `bound`; a released or stale handle does nothing. Returns whether the
    /// effect is still held (WP10: a tether's ends follow its two bubbles every frame).
    pub fn update_held_line(
        &mut self,
        handle: EffectHandle,
        line: WorldLine,
        bound: BoundValues,
    ) -> bool {
        match self.pool.get_mut(handle) {
            Some(instance) if instance.held && instance.released_at.is_none() => {
                if instance.anchor != line.from {
                    instance.anchor = line.from;
                    self.table.mark(handle.index);
                }
                if instance.line != Some(line) {
                    instance.line = Some(line);
                    instance.line_frame = LineFrame::of(Some(line));
                    instance.marks.valid = false;
                    self.table.mark(handle.index);
                }
                if instance.bound != bound {
                    instance.bound = bound;
                    instance.marks.valid = false;
                    self.table.mark(handle.index);
                }
                true
            }
            _ => false,
        }
    }

    /// Moves the live effect `handle` (held or not) to `anchor` (world space); a stale handle does
    /// nothing. Returns whether the effect is still live. A held beam's per-strike burns follow
    /// the beam's end with it (plan `2026-11-17-effect-snapshot-identity`, review round 2, R3-1).
    pub fn move_anchor(&mut self, handle: EffectHandle, anchor: Vec3) -> bool {
        match self.pool.get_mut(handle) {
            Some(instance) => {
                if instance.anchor != anchor {
                    instance.anchor = anchor;
                    self.table.mark(handle.index);
                }
                true
            }
            None => false,
        }
    }

    /// Cuts every layer of the live effect `handle` that has no clip of its own to `clip` (an
    /// area the viewer sees in part, WP10); [`NO_CLIP`] draws it whole. A stale handle does
    /// nothing.
    pub fn set_fog_clip(&mut self, handle: EffectHandle, clip: LineClip) {
        self.set_fog_cut(handle, clip, 0.0);
    }

    /// As [`Self::set_fog_clip`], with the cut's ends faded over `feather` world units wholly
    /// inside `clip` ([`with_fog`]): an area the viewer sees in part, so its cut along the fog's
    /// cells reads as fog, not a ruled line (note N-2 of plan `2026-12-02-small-fixes-round`,
    /// B-132). A stale handle does nothing.
    pub fn set_fog_cut(&mut self, handle: EffectHandle, clip: LineClip, feather: f32) {
        if let Some(instance) = self.pool.get_mut(handle) {
            if instance.fog_clip.map(f32::to_bits) != clip.map(f32::to_bits)
                || instance.fog_feather.to_bits() != feather.to_bits()
            {
                instance.fog_clip = clip;
                instance.fog_feather = feather;
                self.table.mark(handle.index);
            }
        }
    }

    /// Ends the live effect `handle` at once: nothing of it is drawn from this frame (a tether
    /// whose end the viewer stopped seeing, WP10). A stale handle does nothing.
    pub fn retire(&mut self, handle: EffectHandle) {
        if self.pool.get(handle).is_some() {
            self.pool.free(handle);
            self.table.mark(handle.index);
        }
    }

    /// Releases the held effect `handle` at `now`: its held layers erode out over their exit
    /// and the effect ends once they and its one-shot layers are over. A stale or already
    /// released handle does nothing.
    pub fn release(&mut self, handle: EffectHandle, now: f64) {
        let Some(instance) = self.pool.get_mut(handle) else {
            return;
        };
        if !instance.held || instance.released_at.is_some() {
            return;
        }
        let exit_end = now + f64::from(instance.held_exit);
        instance.released_at = Some(now);
        instance.marks.valid = false;
        self.table.mark(handle.index);
        instance.end = exit_end.max(instance.oneshot_end);
        if instance.decal_end.is_infinite() {
            instance.decal_end = exit_end.max(instance.oneshot_end);
        }
    }

    /// Adds `line`'s seen search points to the live effect `effect` drawing the same line, if
    /// there is one still laying the line out (younger than its longest travel delay plus
    /// [`LINE_MERGE_SLACK`]); returns whether there was. A later attack along the very same
    /// line (a unit firing again from where it stands) is a new effect.
    // PERFORMANCE RATIONALE:
    // Why: A line request must find the live effect of its line, if any; a scan of the pool's
    // 6 144 slots per request was a share of the spawn path at 200 splashes a second (B-137).
    // What: A scan of the recent line effects only ([`RecentLines`], pruned once a frame of
    // effects past their merge window), in ascending slot order as the pool scan went.
    // Trade-off: A second structure kept in step with the pool in exchange for scanning the
    // last second's lines instead of every slot.
    fn merge_line(
        &mut self,
        catalog: &EffectCatalog,
        effect: EffectId,
        line: WorldLine,
        now: f64,
    ) -> bool {
        // Only a splash line's searches join one effect: two shots along one path (a unit
        // firing twice at a target that stands still) are two shots (plan WP11).
        let Some(layers) = catalog
            .effect(effect)
            .filter(|effect| effect.event == EventKind::Line)
            .map(|effect| &effect.layers)
        else {
            return false;
        };
        let joins = |instance: &EffectInstance| {
            instance.line.is_some_and(|live| {
                let window = f64::from(max_line_delay(layers, Some(live)) + LINE_MERGE_SLACK);
                instance.effect == effect
                    && live.to.distance(line.to) <= SAME_LINE_END
                    && now - instance.birth <= window
            })
        };
        let pool = &self.pool;
        let found = self
            .indices
            .lines
            .in_slot_order()
            .iter()
            .copied()
            .find(|handle| pool.get(*handle).is_some_and(joins));
        #[cfg(test)]
        {
            assert_eq!(
                found.map(|handle| handle.index as usize),
                super::indices::tests::oracle_merge(&self.pool, joins),
                "the recent lines choose as the pool scan did"
            );
            super::indices::tests::compared(0);
        }
        let Some(handle) = found else {
            return false;
        };
        let Some(live) = self
            .pool
            .get_mut(handle)
            .and_then(|instance| instance.line.as_mut())
        else {
            return false;
        };
        if live.seen | line.seen != live.seen {
            live.seen |= line.seen;
            self.table.mark(handle.index);
        }
        true
    }

    /// Removes every effect and particle and restarts the spawn sequence, so the next effects
    /// draw the same random choices as the first ones did (the effect lab's takes).
    pub fn reset(&mut self) {
        self.clear();
        self.sequence = 0;
    }

    /// Removes every effect and particle.
    pub fn clear(&mut self) {
        self.pool.clear();
        self.newborns.clear();
        self.particles.clear();
        self.frame.cards.clear();
        self.frame.sorted.clear();
        self.frame.aged_decals.clear();
        self.frame.lights.clear();
        self.frame.distortions.clear();
        self.frame.darkening_cards = 0;
        self.frame.darkening_decals = 0;
        self.ledger.clear();
        self.indices.clear();
        self.table.clear();
        self.last_build = None;
        self.last_camera = None;
    }

    /// Ages every effect to `now` and rebuilds the frame for `camera` (`None` draws every
    /// layer at full detail and sorts nothing).
    pub fn build_frame(&mut self, catalog: &EffectCatalog, now: f64, camera: Option<&CameraView>) {
        self.build_frame_on(catalog, now, camera, None);
    }

    /// [`Self::build_frame`] over the terrain `ground`, which the cards that lie or stand on the
    /// ground follow ([`super::ground`]); without one the ground is level everywhere.
    pub fn build_frame_on(
        &mut self,
        catalog: &EffectCatalog,
        now: f64,
        camera: Option<&CameraView>,
        ground: Option<EffectGround<'_>>,
    ) {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a frame step in seconds fits f32"
        )]
        let dt = self
            .last_build
            .map_or(0.0, |last| (now - last).max(0.0) as f32);
        self.last_build = Some(now);
        self.last_camera = camera.copied();
        let table = &mut self.table;
        self.pool.free_ended(now, |slot| table.mark(slot));
        self.prune_lines(catalog, now);
        self.settle_ledger(catalog, now);
        self.fire_bursts(catalog, now, camera, ground);
        self.particles.step(dt, &catalog.emitters);
        self.spawn_landings(catalog, now);
        self.table.expire(&self.pool, now);
        self.table.rewrite(&self.pool, catalog, now, self.only);
        self.frame.cards.clear();
        self.frame.depth.clear();
        self.frame.aged_decals.clear();
        self.frame.lights.clear();
        self.frame.distortions.clear();
        self.frame.card_count = 0;
        self.frame.darkening_cards = 0;
        self.frame.draw_decals = true;
        self.frame.darkening_decals = self.table.darkening();
        self.stats.critical_overflow += self.table.failed;
        self.table.failed = 0;
        let overflowed_critical =
            self.write_layers(catalog, now, (camera, ground), Priority::Critical);
        let overflowed_detail = self.write_layers(catalog, now, (camera, ground), Priority::Detail);
        self.stats.critical_overflow += u64::from(overflowed_critical);
        self.stats.detail_skipped += u64::from(overflowed_detail);
        if overflowed_detail > 0 {
            self.retire_one(now);
        }
        self.write_particles(catalog, camera, ground);
        self.sort_cards();
    }

    /// Drops from the line index the effects past their merge window at `now`: a request at
    /// `now` or later can no longer join them.
    fn prune_lines(&mut self, catalog: &EffectCatalog, now: f64) {
        self.indices.lines.prune(&self.pool, |instance| {
            let (Some(effect), Some(line)) = (catalog.effect(instance.effect), instance.line)
            else {
                return false;
            };
            let window = f64::from(max_line_delay(&effect.layers, Some(line)) + LINE_MERGE_SLACK);
            now - instance.birth <= window
        });
    }

    /// Spawns the `land` effect of every particle that landed in the last step, at its
    /// landing point.
    fn spawn_landings(&mut self, catalog: &EffectCatalog, now: f64) {
        for index in 0..self.particles.landings().len() {
            let landing = self.particles.landings()[index];
            let request = SpawnRequest {
                effect: landing.effect,
                anchor: landing.position,
                bound: BoundValues::default(),
                line: None,
                delay: 0.0,
            };
            self.spawn(catalog, &request, now);
        }
    }

    /// Gives back the decal slots of marks that ended or finished eroding out, and recounts
    /// the ledger from the live effects (once per frame). An effect holds the slots of its decal
    /// layers that have not ended yet: a short layer (embers) gives its slots back when it ends,
    /// a lasting one keeps them to its end.
    fn settle_ledger(&mut self, catalog: &EffectCatalog, now: f64) {
        self.ledger.clear();
        for slot in 0..self.pool.capacity() as usize {
            let Some(instance) = self.pool.slot_mut(slot) else {
                continue;
            };
            let eroded = instance
                .marks_retired_at
                .is_some_and(|retired| now - retired >= f64::from(MARK_RETIRE_SECS));
            if (now > instance.decal_end || eroded) && instance.decal_slots > 0 {
                instance.decal_slots = 0;
                self.table.mark(u32::try_from(slot).unwrap_or(u32::MAX));
            }
            let held = match catalog.effect(instance.effect) {
                Some(effect) if instance.decal_slots > 0 => cached_marks(effect, instance, now),
                _ => 0,
            };
            let burning =
                !instance.held && now < instance.fire_end && instance.detail_retired_at.is_none();
            self.ledger.count(
                instance.class,
                burning,
                held,
                instance.marks_retired_at.is_some(),
            );
        }
    }

    /// Retires the detail of the oldest burning effect of `class`; returns whether there was
    /// one.
    // PERFORMANCE RATIONALE:
    // Why: Over a class cap the oldest burning effect must be found among the live ones; a scan
    // of the pool's 6 144 slots per such spawn was a share of the spawn path (B-137).
    // What: The class's [`OldestHeap`], whose entries that stopped burning are dropped as they
    // reach the top.
    // Trade-off: A heap per class kept in step with the pool in exchange for O(log n) per
    // spawn over the cap.
    fn retire_oldest_fire(&mut self, class: EffectClass, now: f64) -> bool {
        let burning = |instance: &EffectInstance| {
            instance.class == class
                && !instance.held
                && instance.has_detail
                && instance.detail_retired_at.is_none()
                && now < instance.fire_end
        };
        let oldest = self.indices.fire[class.index()].oldest(&self.pool, burning);
        #[cfg(test)]
        {
            assert_eq!(
                oldest.map(|handle| handle.index as usize),
                super::indices::tests::oracle_oldest_fire(&self.pool, class, now),
                "the class heap chooses as the pool scan did"
            );
            super::indices::tests::compared(1);
        }
        let Some(instance) = oldest.and_then(|handle| self.pool.get_mut(handle)) else {
            return false;
        };
        instance.detail_retired_at = Some(now);
        self.ledger.quench(class);
        if let Some(handle) = oldest {
            self.table.mark(handle.index);
        }
        self.stats.retired += 1;
        true
    }

    /// Reserves `need` decal slots for a new effect of `class` (burning when `burning`):
    /// first retiring the oldest lasting marks while the pool is above its pressure mark, then
    /// granting all of them or none. Returns the slots granted.
    fn reserve_marks(
        &mut self,
        catalog: &EffectCatalog,
        class: EffectClass,
        burning: bool,
        need: u32,
        now: f64,
    ) -> u32 {
        let capacity = catalog.budget.decals;
        while need > 0 && self.ledger.needs_room(need, capacity) {
            if !self.retire_oldest_mark(now) {
                break;
            }
        }
        let granted = self.ledger.grant(class, burning, need, capacity);
        if need > 0 && granted == 0 {
            self.stats.marks_refused += 1;
        }
        granted
    }

    /// Retires the oldest lasting marks still holding decal slots: they erode out over
    /// [`MARK_RETIRE_SECS`] and then give their slots back. Returns whether there were any.
    // PERFORMANCE RATIONALE:
    // Why: Making room needs the oldest effect holding decal slots; a scan of the pool's 6 144
    // slots per retirement ran on every spawn above the pressure mark at 200 splashes a second.
    // What: The marks' [`OldestHeap`], whose entries that gave their slots up or began eroding
    // are dropped as they reach the top.
    // Trade-off: A heap kept in step with the pool in exchange for O(log n) per retirement.
    fn retire_oldest_mark(&mut self, now: f64) -> bool {
        let holding = |instance: &EffectInstance| {
            instance.decal_slots > 0 && instance.marks_retired_at.is_none() && !instance.held
        };
        let oldest = self.indices.marks.oldest(&self.pool, holding);
        #[cfg(test)]
        {
            assert_eq!(
                oldest.map(|handle| handle.index as usize),
                super::indices::tests::oracle_oldest_mark(&self.pool),
                "the marks heap chooses as the pool scan did"
            );
            super::indices::tests::compared(2);
        }
        let Some(instance) = oldest.and_then(|handle| self.pool.get_mut(handle)) else {
            return false;
        };
        instance.marks_retired_at = Some(now);
        self.ledger.retire_marks(instance.decal_slots);
        if let Some(handle) = oldest {
            self.table.mark(handle.index);
        }
        self.stats.marks_retired += 1;
        true
    }

    /// Retires the detail of the oldest `Minor` or `Ambient` effect still drawing it: the
    /// choice of `budget::retirement_candidate` (the oldest by birth, the lowest slot among
    /// equal births), from the detail heap.
    // PERFORMANCE RATIONALE:
    // Why: Every frame whose detail overflowed scanned the pool's 6 144 slots for the oldest
    // detail (B-137).
    // What: The detail [`OldestHeap`], whose entries that retired their detail are dropped as
    // they reach the top.
    // Trade-off: A heap kept in step with the pool in exchange for O(log n) per retirement.
    fn retire_one(&mut self, now: f64) {
        let drawing = |instance: &EffectInstance| {
            instance.class != EffectClass::Major
                && instance.has_detail
                && !instance.held
                && instance.detail_retired_at.is_none()
        };
        let candidate = self.indices.detail.oldest(&self.pool, drawing);
        #[cfg(test)]
        {
            assert_eq!(
                candidate.map(|handle| handle.index as usize),
                super::indices::tests::oracle_oldest_detail(&self.pool),
                "the detail heap chooses as retirement_candidate did"
            );
            super::indices::tests::compared(3);
        }
        if let Some(instance) = candidate.and_then(|handle| self.pool.get_mut(handle)) {
            instance.detail_retired_at = Some(now);
            if let Some(handle) = candidate {
                self.table.mark(handle.index);
            }
            self.stats.retired += 1;
        }
    }

    /// Spawns every particle burst that fell due since the previous build: each placed
    /// instance of a particle layer is due at the layer's start plus its placement delay.
    fn fire_bursts(
        &mut self,
        catalog: &EffectCatalog,
        now: f64,
        camera: Option<&CameraView>,
        ground: Option<EffectGround<'_>>,
    ) {
        let crowd = camera.map_or(1.0, |camera| {
            let majors = self
                .pool
                .iter()
                .filter(|(_, instance)| {
                    instance.class == EffectClass::Major && camera.sees(instance.anchor)
                })
                .count();
            crowd_factor(
                u32::try_from(majors).unwrap_or(u32::MAX),
                catalog.budget.crowd_threshold,
            )
        });
        let Self {
            pool,
            particles,
            only,
            ..
        } = self;
        for slot in 0..pool.capacity() as usize {
            let Some(instance) = pool.slot_mut(slot) else {
                continue;
            };
            #[expect(
                clippy::cast_possible_truncation,
                reason = "an effect's age in seconds fits f32"
            )]
            let age = (now - instance.birth) as f32;
            let through = instance.bursts_through;
            if age < 0.0 || age <= through {
                continue;
            }
            instance.bursts_through = age;
            let instance = &*instance;
            let Some(effect) = catalog.effect(instance.effect) else {
                continue;
            };
            for (index, layer) in effect.layers.iter().enumerate() {
                let shown = only.is_none_or(|only| only == layer.priority);
                if !matches!(layer.block, Block::Particles(_)) || layer.start > age || !shown {
                    continue;
                }
                // Every burst of the layer fell due at or before `through`: none is due now
                // (D-3: skipped before any placement).
                let last_due =
                    layer.start + max_placed_delay(layer, &instance.bound, instance.line);
                if last_due <= through {
                    continue;
                }
                let window = (through, age);
                let around = (crowd, camera, ground);
                burst(particles, catalog, instance, (layer, index), around, window);
            }
        }
    }
}

/// Spawns into `particles` the bursts of one particle layer's placed instances that fall due
/// in `window` (exclusive start, inclusive end, seconds of the effect's age).
fn burst(
    particles: &mut ParticlePool,
    catalog: &EffectCatalog,
    instance: &EffectInstance,
    (layer, layer_index): (&Layer, usize),
    (crowd, camera, ground): (f32, Option<&CameraView>, Option<EffectGround<'_>>),
    window: (f32, f32),
) {
    let Block::Particles(emitter_id) = layer.block else {
        return;
    };
    let Some(emitter) = catalog.emitters.get(usize::from(emitter_id.0)) else {
        return;
    };
    if layer.priority == Priority::Detail && instance.detail_retired_at.is_some() {
        return;
    }
    let radius = resolve_value(&layer.size, &instance.bound);
    let size_scale = camera.map_or(1.0, |camera| {
        particle_scale(
            camera.pixels(radius * 2.0, instance.anchor),
            catalog.budget.full_particle_px,
        )
    });
    let crowd = if layer.priority == Priority::Detail {
        crowd
    } else {
        1.0
    };
    let count = burst_count(&emitter.count, radius, size_scale * crowd);
    let layer_salt = u32::try_from(layer_index).unwrap_or(0);
    for (placement_index, placement) in layer.placements.iter().enumerate() {
        let placement_salt = u32::try_from(placement_index).unwrap_or(0);
        for index in 0..instance_count(placement, &instance.bound, instance.line) {
            if !placed_seen(placement, index, instance.line, &instance.bound) {
                continue;
            }
            let seed = hash3(instance.seed, layer_salt * 64 + placement_salt, index);
            #[cfg(test)]
            PLACE_CALLS.with(|calls| calls.set(calls.get() + 1));
            let placed = place(placement, index, seed, &instance.bound, instance.line);
            let due = layer.start + placed.delay;
            if due <= window.0 || due > window.1 {
                continue;
            }
            let own = clip_window(
                instance,
                layer.clip_to_line,
                instance.anchor + placed.offset,
            );
            let clip = with_fog(own, instance.fog_clip, instance.fog_feather);
            let origin = instance.anchor + placed.offset;
            let burst = Burst {
                emitter: emitter_id,
                origin,
                built_on: ground.map_or(origin.y, |ground| ground.built_on(instance, origin)),
                radius,
                count,
                seed,
                clip,
                fog_clip: fog_clip_flag(own, instance.fog_clip) != 0,
                opening: Opening::of(&instance.bound),
                sector: Sector::of(instance.anchor, &instance.bound),
            };
            particles.spawn(&burst, emitter);
        }
    }
}

impl EffectRuntime {
    /// Ages every decal row of the last build on the CPU into [`EffectFrame::aged_decals`],
    /// one decal per row of the order: what [`super::render::EffectDecalSource::Cpu`] uploads
    /// in place of the compute pass's output (D-10 check 2). Production never calls it.
    ///
    /// No admission is needed here or on the GPU: `write_layer` admitted a `Detail` layer
    /// while its pool had room, and the rows can never outnumber the pool (an effect has no
    /// more rows than its grant, and the ledger grants no more than the budget), so every
    /// layer's decals are admitted (D-5).
    pub fn age_decals_on_cpu(&mut self, catalog: &EffectCatalog) {
        let Some(now) = self.last_build else {
            self.frame.aged_decals.clear();
            return;
        };
        self.table.age_rows(
            now,
            catalog,
            self.last_camera.as_ref(),
            &mut self.frame.aged_decals,
        );
    }

    /// The decals the table's rows draw at `now` from `camera`, in draw order, each with its
    /// effect's pool slot: the CPU reference of the decals for tests and tools (D-15). The
    /// renderer ages the rows on the GPU instead.
    pub fn evaluate_decals(
        &self,
        catalog: &EffectCatalog,
        now: f64,
        camera: Option<&CameraView>,
        out: &mut Vec<(u32, DecalInstance)>,
    ) {
        self.table.evaluate(now, catalog, camera, out);
    }

    /// [`Self::evaluate_decals`] at the last build's time and camera, without the owners, in a
    /// new vector (tests and tools; it allocates).
    #[must_use]
    pub fn current_decals(&self, catalog: &EffectCatalog) -> Vec<DecalInstance> {
        let Some(now) = self.last_build else {
            return Vec::new();
        };
        let mut out = Vec::new();
        self.evaluate_decals(catalog, now, self.last_camera.as_ref(), &mut out);
        out.into_iter().map(|(_, decal)| decal).collect()
    }

    /// The time of the last build, seconds of `Time<Virtual>`, if there was one.
    #[must_use]
    pub const fn last_build(&self) -> Option<f64> {
        self.last_build
    }

    /// The camera of the last build, if it had one.
    #[must_use]
    pub const fn last_camera(&self) -> Option<&CameraView> {
        self.last_camera.as_ref()
    }

    /// Writes every live effect's layers of `priority` but its decals; returns how many
    /// instances found their pool full.
    fn write_layers(
        &mut self,
        catalog: &EffectCatalog,
        now: f64,
        (camera, ground): (Option<&CameraView>, Option<EffectGround<'_>>),
        priority: Priority,
    ) -> u32 {
        let mut overflow = 0;
        let budget = &catalog.budget;
        let Self {
            pool,
            frame,
            stats,
            only,
            ..
        } = self;
        let mut writer = Writer { frame, stats };
        for slot in 0..pool.capacity() as usize {
            let Some(instance) = pool.slot(slot) else {
                continue;
            };
            let Some(effect) = catalog.effect(instance.effect) else {
                continue;
            };
            #[expect(
                clippy::cast_possible_truncation,
                reason = "an effect's age in seconds fits f32"
            )]
            let age = (now - instance.birth) as f32;
            let fade = match (priority, instance.detail_retired_at) {
                (Priority::Detail, Some(retired)) => {
                    #[expect(
                        clippy::cast_possible_truncation,
                        reason = "seconds since retirement fit f32"
                    )]
                    let since = (now - retired) as f32;
                    retire_fade(since)
                }
                _ => 1.0,
            };
            if fade <= 0.0 {
                continue;
            }
            for (layer_index, layer) in effect.layers.iter().enumerate() {
                if layer.priority != priority || only.is_some_and(|only| only != priority) {
                    continue;
                }
                let frame = &writer.frame;
                let free = match layer.block.pool() {
                    Pool::Sprites => budget.sprites.saturating_sub(frame.card_count),
                    Pool::Lights => budget.lights.saturating_sub(len32(frame.lights.len())),
                    Pool::Distortions => budget
                        .distortions
                        .saturating_sub(len32(frame.distortions.len())),
                    // Decals are written from the retained table (`write_decals`).
                    Pool::Decals | Pool::Particles | Pool::Bubble => continue,
                };
                if layer_ended(layer, instance, age)
                    || (instance.bound.on_tile() && layer.rings_foot())
                {
                    continue;
                }
                let Some(fade) = marks_fade(instance, layer, fade, now) else {
                    continue;
                };
                let context = LayerContext {
                    catalog,
                    instance,
                    layer,
                    layer_index,
                    now,
                    fade,
                    camera,
                    ground,
                    exit: layer_clock(layer, instance, now, 0.0).map_or(0.0, |clock| clock.exit),
                };
                overflow += writer.write_layer(&context, free);
            }
        }
        overflow
    }
}

/// The frame being written and the counters, borrowed apart from the pool so that a live
/// effect is read in place while its instances are written (D-3: no copy of an
/// [`EffectInstance`] per effect per frame).
struct Writer<'a> {
    /// The frame.
    frame: &'a mut EffectFrame,
    /// The budget counters.
    stats: &'a mut EffectStats,
}

impl Writer<'_> {
    /// Writes one layer's placed instances while `free` lasts; returns those that found no
    /// room (critical ones are written past the soft cap up to the hard capacity).
    fn write_layer(&mut self, context: &LayerContext<'_>, mut free: u32) -> u32 {
        let mut overflow = 0;
        let layer = context.layer;
        let instance = context.instance;
        for (placement_index, placement) in layer.placements.iter().enumerate() {
            let layer_index = u32::try_from(context.layer_index).unwrap_or(0);
            let placement_index = u32::try_from(placement_index).unwrap_or(0);
            for index in 0..instance_count(placement, &instance.bound, instance.line) {
                if !placed_seen(placement, index, instance.line, &instance.bound) {
                    continue;
                }
                let seed = placed_seed(instance.seed, layer_index, placement_index, index);
                #[cfg(test)]
                PLACE_CALLS.with(|calls| calls.set(calls.get() + 1));
                let placed = place(placement, index, seed, &instance.bound, instance.line);
                let Some(clock) = layer_clock(layer, instance, context.now, placed.delay) else {
                    continue;
                };
                if !layer_admitted(layer.priority, free) {
                    overflow += 1;
                    continue;
                }
                let position = instance.anchor + placed.offset;
                match self.write_instance(context, position, clock, seed) {
                    Written::Yes => free = free.saturating_sub(1),
                    Written::Full => overflow += 1,
                    Written::Skipped => {}
                }
            }
        }
        overflow
    }

    /// Writes one placed instance of a layer.
    fn write_instance(
        &mut self,
        context: &LayerContext<'_>,
        position: Vec3,
        clock: LayerClock,
        seed: u32,
    ) -> Written {
        let layer = context.layer;
        let catalog = context.catalog;
        let LayerClock { age, life, exit } = clock;
        // A released held layer erodes out (its erosion rises with `exit`, see `push_card` and
        // `push_decal`) and dims with it, so it never pops.
        let intensity = catalog.sample(layer.curve, life, 1.0)
            * context.fade
            * (1.0 - exit * exit)
            * layer_strength(layer, &context.instance.bound);
        let jitter = 1.0 + layer.size_jitter * (2.0 * unit_float(hash3(seed, 0x51CE, 0)) - 1.0);
        let size = resolve_value(&layer.size, &context.instance.bound)
            * catalog.sample(layer.size_curve, life, 1.0)
            * layer_size_strength(layer, &context.instance.bound)
            * jitter;
        let extent = match &layer.block {
            Block::Ring { .. } => layer.radius.map_or(size, |radius| {
                let from = resolve_value(&radius.from, &context.instance.bound);
                let to = resolve_value(&radius.to, &context.instance.bound);
                from + (to - from) * catalog.sample(radius.curve, life, life)
            }),
            _ => size,
        };
        // A ribbon is as large on screen as its line is long, however thin it is; a card drawn
        // out along its line (a needle in flight) as large as its length.
        let lod_extent = match (&layer.block, context.instance.line) {
            (Block::Ribbon(_), Some(line)) => extent.max(0.5 * line.path_length()),
            (Block::Sprite(look), Some(_)) => extent * look.stretch,
            _ => extent,
        };
        if let Some(camera) = context.camera {
            if lod_skips(
                camera.pixels(lod_extent * 2.0, position),
                context.catalog.budget.min_screen_px,
            ) {
                self.stats.lod_skipped += 1;
                return Written::Skipped;
            }
        }
        match &layer.block {
            Block::Sprite(look) => self.push_card(
                context,
                look,
                position,
                extent,
                age,
                life,
                intensity,
                seed,
                RingShape::NONE,
            ),
            Block::Ring { look, height, .. } => self.push_card(
                context,
                look,
                position + Vec3::Y * *height,
                extent,
                age,
                life,
                intensity,
                seed,
                RingShape::of(context, life),
            ),
            Block::Ribbon(look) => self.push_ribbon(context, look, extent, age, life, intensity),
            Block::Distortion(look) => {
                self.push_distortion(look, position, extent, age, intensity, seed)
            }
            Block::Light {
                color,
                intensity: peak,
                height,
            } => {
                if self.frame.lights.len() == self.frame.lights.capacity() {
                    return Written::Full;
                }
                // No mask cuts a light: an arc's light stands ahead of the struck point, so its
                // glow ends behind it where its cards' soft edge does (B-257).
                let lead = Sector::of(context.instance.anchor, &context.instance.bound)
                    .map_or(Vec3::ZERO, |sector| sector.lead());
                self.frame.lights.push(LightInstance {
                    position: (position + lead + Vec3::Y * *height).to_array(),
                    color: color.to_array(),
                    intensity: peak * intensity,
                    range: extent,
                });
                Written::Yes
            }
            // Decals are written from the retained table (`write_decals`).
            Block::Decal(_) | Block::Particles(_) | Block::Shell(_) => Written::Skipped,
        }
    }

    /// Pushes a sprite or ring card.
    #[expect(
        clippy::too_many_arguments,
        reason = "the evaluated values of one card, each a separate input of its record"
    )]
    fn push_card(
        &mut self,
        context: &LayerContext<'_>,
        look: &CardLook,
        position: Vec3,
        extent: f32,
        age: f32,
        life: f32,
        intensity: f32,
        seed: u32,
        ring: RingShape,
    ) -> Written {
        let ring_inner = ring.inner;
        if self.frame.cards.len() == self.frame.cards.capacity() {
            return Written::Full;
        }
        let catalog = context.catalog;
        let (layer_a, layer_b, frame_mix) = card_frame(catalog, look, age, life, seed);
        let (rotation, mut flags) = card_roll(look.rotation, seed, context.instance, ring.arc_full);
        if ring_inner > 0.0 && look.mapping == RingMapping::Polar {
            flags |= FLAG_POLAR;
        }
        if ring.darken {
            flags |= FLAG_DARKEN;
            self.frame.darkening_cards += 1;
        }
        let line = context.instance.line;
        // A riding card is carried along its line with its life (a projectile, plan WP11), along
        // a bent line's curve, and drawn out along the curve where it rides (plan
        // `2026-11-27-missile-throws-and-escorts` D-6); any other card along the line's start.
        let along = if look.ride { life } else { 0.0 };
        let line_axis = line.map_or(Vec3::ZERO, |line| line.direction_at(along));
        let position = match line {
            Some(line) if look.ride => position + line.offset_at(life),
            _ => position,
        };
        let stretched = look.stretch > 1.0 && line_axis != Vec3::ZERO;
        let standing = matches!(look.orient, Orient::VerticalAlongLine | Orient::Upright);
        // A standing card clipped to its line stands whole inside it (review round 5).
        let (position, extent) = match line {
            Some(line) if standing && look.clip_to_line => fit_inside_line(line, position, extent),
            _ => (position, extent),
        };
        let lift = match look.lift_curve {
            Some(curve) => catalog.sample(Some(curve), life, 0.0),
            None => look.lift.unwrap_or(if standing { 1.0 } else { 0.0 }),
        };
        let lean = look.lean * (2.0 * unit_float(hash3(seed, 0x1EA4, 0)) - 1.0);
        let outward = spread_offset(look.spread, position - context.instance.anchor, life, seed);
        let mut center = position + Vec3::Y * extent * lift + outward + look.drift * age;
        if let (true, Some(ground)) = (standing, context.ground) {
            let built_on = ground.built_on(context.instance, position);
            center.y += ground.stand(position, built_on);
        }
        let (orient, axis) = card_orient(look.orient, stretched, line_axis);
        let shape = card_shape(look, ring_inner);
        // A standing card (a clump of spikes) is drawn only at a seen point and kept whole: cut
        // at the fog's edge it would read as half a clump (review round 4, fog capture). Only
        // the line's own ends cut it; ground-hugging cards end where the fog begins.
        let own = match line {
            Some(_) if standing && look.clip_to_line => context.instance.line_frame.window,
            _ => clip_window(context.instance, look.clip_to_line, position),
        };
        let clip = with_fog(own, context.instance.fog_clip, context.instance.fog_feather);
        let flags = flags | fog_clip_flag(own, context.instance.fog_clip);
        let surface = Surface::of(look.breakup.as_ref(), seed);
        let mut card = SpriteInstance {
            center: center.to_array(),
            half_size: extent,
            axis: axis.to_array(),
            stretch: if standing {
                lift
            } else if stretched {
                look.stretch
            } else {
                1.0
            },
            layer_a,
            layer_b,
            frame_mix,
            ramp_row: u32::from(look.ramp.0),
            intensity,
            erosion: catalog.sample(look.erosion, life, 0.0).max(context.exit),
            soft_depth: look.soft_depth,
            ring_inner,
            rotation: rotation + lean,
            orient,
            ramp_scale: catalog.sample(context.layer.ramp_curve, life, 1.0),
            flags: match (ring.arc.is_some(), ring.crescent) {
                (true, true) => flags | FLAG_ARC | FLAG_CRESCENT,
                (true, false) => flags | FLAG_ARC,
                _ => flags,
            },
            arc: ring.arc.unwrap_or(0.0),
            warp: ring.waver,
            clip_axis: [clip[0], clip[1]],
            clip_min: clip[2],
            clip_max: clip[3],
            shape,
            front_edge: if shape == SHAPE_FRONT {
                ring.edge_noise
            } else {
                0.0
            },
            front_seed: seed,
            ..in_sector(surface.card(), context.instance)
        };
        if let (ORIENT_GROUND, Some(ground)) = (orient, context.ground) {
            let built_on = ground.built_on(context.instance, center);
            let half = rolled_half(extent, card.rotation);
            ground.lay(&mut card, half, built_on);
        }
        self.push_sorted_card(card, context.camera, look.sort_bias);
        self.frame.card_count += 1;
        Written::Yes
    }

    /// Pushes a distortion disc of radius `extent` at `position`.
    fn push_distortion(
        &mut self,
        look: &DistortionLook,
        position: Vec3,
        extent: f32,
        age: f32,
        intensity: f32,
        seed: u32,
    ) -> Written {
        if self.frame.distortions.len() == self.frame.distortions.capacity() {
            return Written::Full;
        }
        let phase = Vec2::new(
            unit_float(hash3(seed, 0xD157_0001, 0)),
            unit_float(hash3(seed, 0xD157_0002, 0)),
        ) + look.scroll * age;
        self.frame.distortions.push(SpriteInstance {
            center: (position + Vec3::Y * look.height).to_array(),
            half_size: extent,
            intensity,
            orient: if look.ground {
                ORIENT_GROUND
            } else {
                ORIENT_CAMERA
            },
            noise_offset: phase.to_array(),
            noise_scale: look.scale,
            noise_amount: look.strength,
            noise_layer: look.noise_layer,
            warp: look.lens,
            ..SpriteInstance::default()
        });
        Written::Yes
    }

    /// Pushes a ribbon of half width `extent` along the effect's line: the span its head and
    /// tail have reached at `age`, clipped to the run of search points the viewer sees around
    /// the first seen one (plan Amendment 2, R6).
    fn push_ribbon(
        &mut self,
        context: &LayerContext<'_>,
        look: &RibbonLook,
        extent: f32,
        age: f32,
        life: f32,
        intensity: f32,
    ) -> Written {
        let Some(line) = context.instance.line else {
            return Written::Skipped;
        };
        if self.frame.cards.len() == self.frame.cards.capacity() {
            return Written::Full;
        }
        let length = line.path_length();
        let direction = line.direction_at(0.0);
        let (tail, head) = ribbon_span(look, length, age, life);
        if head - tail <= RIBBON_MIN_LENGTH || direction == Vec3::ZERO || extent <= 0.0 {
            return Written::Skipped;
        }
        let spacing = context.instance.bound.get(Binding::LineSpacing);
        let Some(first_seen) = (0..64).find(|point| line.sees_point(*point)) else {
            return Written::Skipped;
        };
        #[expect(
            clippy::cast_precision_loss,
            reason = "a point index below 64 is exact in f32"
        )]
        let seen_at = line.from + direction * spacing * first_seen as f32;
        // The strip itself ends at the line's ends (its tapers round them); only a line the
        // viewer sees in part is cut, where the fog begins.
        let fog_flag = if line.seen == u64::MAX {
            fog_clip_flag(NO_CLIP, context.instance.fog_clip)
        } else {
            0
        };
        let clip = if line.seen == u64::MAX {
            fog_window(context.instance.fog_clip, context.instance.fog_feather)
        } else {
            seen_clip_window_in(
                context.instance.line_frame.window,
                line.seen,
                spacing,
                Vec2::new(seen_at.x, seen_at.z),
            )
        };
        let catalog = context.catalog;
        let (layer_a, layer_b, frame_mix) = variant_frame(&look.element, context.instance.seed)
            .unwrap_or_else(|| flipbook_frame(&look.element, None, age, life, true));
        let drawn = head - tail;
        let (center, axis, span) = ribbon_card(line, direction, length, (tail, head));
        let center = center + Vec3::Y * look.height;
        let mut card = SpriteInstance {
            center: center.to_array(),
            half_size: extent,
            axis: axis.to_array(),
            stretch: 0.5 * span / extent,
            layer_a,
            layer_b,
            frame_mix,
            ramp_row: u32::from(look.ramp.0),
            intensity,
            erosion: catalog.sample(look.erosion, life, 0.0),
            soft_depth: look.soft_depth,
            orient: if look.ground {
                ORIENT_RIBBON_GROUND
            } else {
                ORIENT_RIBBON
            },
            ramp_scale: catalog.sample(context.layer.ramp_curve, life, 1.0),
            clip_axis: [clip[0], clip[1]],
            clip_min: clip[2],
            clip_max: clip[3],
            // A ribbon never draws a membrane (refused at load); it would read as its core.
            shape: match look.shape {
                CardShape::Radial | CardShape::Membrane => SHAPE_RADIAL,
                CardShape::Texture => SHAPE_TEXTURE,
            },
            strip_repeats: drawn / look.repeat,
            strip_offset: tail / look.repeat - look.scroll * age,
            taper_tail: look.taper.0,
            taper_head: look.taper.1,
            flags: fog_flag,
            ..Surface::of(look.breakup.as_ref(), context.instance.seed).card()
        };
        if let (true, Some(ground)) = (look.ground, context.ground) {
            let along = Vec2::new(axis.x, axis.z).abs();
            let half =
                along * 0.5 * span + Vec2::new(along.y, along.x).normalize_or_zero() * extent;
            ground.lay(&mut card, half, ground.built_on(context.instance, center));
        }
        self.push_sorted_card(card, context.camera, look.sort_bias);
        self.frame.card_count += 1;
        Written::Yes
    }

    /// Appends a card and its depth, moved `bias` world units towards the camera in the sort.
    ///
    /// A darkening card ([`FLAG_DARKEN`]) sorts as the farthest of all, so the darkening cards
    /// are the first [`EffectFrame::darkening_cards`] of `sorted`: the renderer draws that
    /// prefix in one darkening item before every other transparent item (WP8 review 3, E3-1),
    /// and multiplication does not depend on their order.
    fn push_sorted_card(&mut self, card: SpriteInstance, camera: Option<&CameraView>, bias: f32) {
        let depth = if card.flags & FLAG_DARKEN != 0 {
            DARKENING_DEPTH
        } else {
            sort_depth(camera.map_or(0.0, |camera| {
                camera.depth(Vec3::from_array(card.center)) - bias
            }))
        };
        self.frame.cards.push(card);
        self.frame.depth.push(depth);
    }
}

impl EffectRuntime {
    /// Writes every live particle as a card.
    fn write_particles(
        &mut self,
        catalog: &EffectCatalog,
        camera: Option<&CameraView>,
        ground: Option<EffectGround<'_>>,
    ) {
        let Self {
            particles, frame, ..
        } = self;
        for particle in particles.iter() {
            if frame.cards.len() == frame.cards.capacity() {
                break;
            }
            let Some(emitter) = catalog.emitters.get(usize::from(particle.emitter.0)) else {
                continue;
            };
            let life = particle.life_fraction;
            let (orient, axis, stretch) = match emitter.orient {
                ParticleOrient::Camera => (ORIENT_CAMERA, Vec3::ZERO, 1.0),
                ParticleOrient::Ground => (ORIENT_GROUND, Vec3::ZERO, 1.0),
                ParticleOrient::VelocityStretched(factor) => {
                    let speed = particle.velocity.length();
                    (
                        ORIENT_STRETCHED,
                        particle.velocity.normalize_or_zero(),
                        1.0 + factor * speed * 0.1,
                    )
                }
            };
            let (layer_a, layer_b, frame_mix) = variant_frame(&emitter.element, particle.seed)
                .unwrap_or_else(|| flipbook_frame(&emitter.element, None, 0.0, life, true));
            let (roll, flags) = roll_and_mirror(emitter.rotation, particle.seed);
            let mut card = SpriteInstance {
                center: particle.position.to_array(),
                half_size: particle.size * catalog.sample(emitter.size_curve, life, 1.0),
                axis: axis.to_array(),
                stretch,
                layer_a,
                layer_b,
                frame_mix,
                ramp_row: u32::from(emitter.ramp.0),
                intensity: catalog.sample(emitter.curve, life, 1.0),
                erosion: 0.0,
                soft_depth: 0.0,
                ring_inner: 0.0,
                rotation: emitter.roll + roll,
                orient,
                ramp_scale: 1.0 - life,
                flags: if particle.fog_clip {
                    flags | FLAG_FOG_CLIP
                } else {
                    flags
                },
                clip_axis: [particle.clip[0], particle.clip[1]],
                clip_min: particle.clip[2],
                clip_max: particle.clip[3],
                ..Surface::NONE.card()
            };
            if let Some(sector) = particle.sector {
                sector.write_card(&mut card);
            }
            if let (ORIENT_GROUND, Some(ground)) = (orient, ground) {
                let half = rolled_half(card.half_size, card.rotation);
                ground.lay(&mut card, half, particle.built_on);
            }
            let depth = sort_depth(camera.map_or(0.0, |camera| camera.depth(particle.position)));
            frame.cards.push(card);
            frame.depth.push(depth);
        }
    }

    /// Sorts the cards back to front into `sorted`.
    // PERFORMANCE RATIONALE:
    // Why: An index sort whose comparison reads two depths through the indices costs a cache
    // miss pair per comparison on 1 800 cards a frame (B-137).
    // What: One `u64` key per card, its depth mapped to an order-preserving integer (farthest
    // first) above its index, sorted directly; keys are unique, so the order is total.
    // Trade-off: Equal depths now keep build order (the old unstable sort left their order to
    // the sort); a retained key vector of 8 bytes per card.
    fn sort_cards(&mut self) {
        let frame = &mut self.frame;
        frame.order.clear();
        frame.order.extend(
            frame
                .depth
                .iter()
                .zip(0..len32(frame.cards.len()))
                .map(|(depth, index)| card_sort_key(*depth, index)),
        );
        frame.order.sort_unstable();
        frame.sorted.clear();
        let cards = &frame.cards;
        frame.sorted.extend(
            frame
                .order
                .iter()
                .map(|key| cards[(*key & 0xFFFF_FFFF) as usize]),
        );
    }
}

/// The `ORIENT_*` code and the axis of a card oriented as `orient`, drawn out along its line or not
/// (`stretched`); `line_axis` is the line's direction where the card is, zero without a line.
fn card_orient(orient: Orient, stretched: bool, line_axis: Vec3) -> (u32, Vec3) {
    match orient {
        Orient::Camera if stretched => (ORIENT_STRETCHED, line_axis),
        Orient::Ground => (ORIENT_GROUND, Vec3::ZERO),
        Orient::Upright => (ORIENT_UPRIGHT, Vec3::ZERO),
        Orient::VerticalAlongLine if line_axis != Vec3::ZERO => (ORIENT_VERTICAL, line_axis),
        Orient::Camera | Orient::VerticalAlongLine => (ORIENT_CAMERA, Vec3::ZERO),
    }
}

/// The `SHAPE_*` code of a card of `look` whose ring's inner radius is `ring_inner` (0: no ring).
fn card_shape(look: &CardLook, ring_inner: f32) -> u32 {
    match (look.shape, look.mapping) {
        (CardShape::Radial, _) => SHAPE_RADIAL,
        (CardShape::Membrane, _) => SHAPE_MEMBRANE,
        (_, RingMapping::Front) if ring_inner > 0.0 => SHAPE_FRONT,
        _ => SHAPE_TEXTURE,
    }
}

/// The half sides, along the world axes, of the square that a ground card of half size `extent`
/// rolled by `rotation` radians covers.
fn rolled_half(extent: f32, rotation: f32) -> Vec2 {
    let (sin, cos) = rotation.sin_cos();
    Vec2::splat(extent * (sin.abs() + cos.abs()))
}

/// The ring mask of a card: none for a sprite.
#[derive(Debug, Clone, Copy, PartialEq)]
struct RingShape {
    /// Inner radius as a fraction of the card's half size; 0 for a plain card.
    inner: f32,
    /// Depth of a `Front` ring's leading-edge noise, as a fraction of its band's width.
    edge_noise: f32,
    /// Share of the turn an arc draws, in [0, 1]; `None` for the whole ring.
    arc: Option<f32>,
    /// The arc's share without its curve (its full sweep), which a `Facing` roll centres; 0
    /// without an arc.
    arc_full: f32,
    /// Whether the arc's band tapers to points at both ends.
    crescent: bool,
    /// How much the band wavers round the turn; 0 for an even band.
    waver: f32,
    /// Whether the ring darkens the ground under it.
    darken: bool,
}

impl RingShape {
    /// The ring mask of `context`'s layer at `life` (its share of its span, [0, 1]): its band
    /// thinned by its size curve, its arc swept by its arc curve. [`Self::NONE`] for a layer
    /// that is not a ring.
    fn of(context: &LayerContext<'_>, life: f32) -> Self {
        let catalog = context.catalog;
        let Block::Ring {
            thickness,
            edge_noise,
            arc,
            arc_curve,
            crescent,
            waver,
            darken,
            ..
        } = &context.layer.block
        else {
            return Self::NONE;
        };
        Self {
            inner: 1.0
                - (thickness * catalog.sample(context.layer.size_curve, life, 1.0))
                    .clamp(0.01, 0.99),
            edge_noise: *edge_noise,
            arc: arc.map(|arc| {
                (resolve_value(&arc, &context.instance.bound)
                    * catalog.sample(*arc_curve, life, 1.0))
                .clamp(0.0, 1.0)
            }),
            arc_full: arc.map_or(0.0, |arc| {
                resolve_value(&arc, &context.instance.bound).clamp(0.0, 1.0)
            }),
            crescent: *crescent,
            waver: *waver,
            darken: *darken,
        }
    }

    /// A plain card.
    const NONE: Self = Self {
        inner: 0.0,
        edge_noise: 0.0,
        arc: None,
        arc_full: 0.0,
        crescent: false,
        waver: 0.0,
        darken: false,
    };
}

/// Outcome of writing one instance.
enum Written {
    /// Written.
    Yes,
    /// Its pool was full.
    Full,
    /// Skipped by level of detail.
    Skipped,
}

/// What evaluating one layer of one effect needs.
struct LayerContext<'a> {
    /// The vocabulary.
    catalog: &'a EffectCatalog,
    /// The live effect.
    instance: &'a EffectInstance,
    /// The layer.
    layer: &'a Layer,
    /// Its index in the effect.
    layer_index: usize,
    /// Time now, seconds.
    now: f64,
    /// Retirement fade.
    fade: f32,
    /// The camera.
    camera: Option<&'a CameraView>,
    /// The terrain under it, if the scene has one.
    ground: Option<EffectGround<'a>>,
    /// Share of a released held layer's exit gone (0 otherwise): its erosion is at least this.
    exit: f32,
}

/// The fade of `layer` of `instance` given its retirement fade `fade`: a decal layer draws
/// only while its effect holds its decal slots (`None` otherwise: refused room, or ended), and
/// erodes out with them once they are retired to make room.
fn marks_fade(instance: &EffectInstance, layer: &Layer, fade: f32, now: f64) -> Option<f32> {
    if layer.block.pool() != Pool::Decals {
        return Some(fade);
    }
    if instance.decal_slots == 0 {
        return None;
    }
    Some(instance.marks_retired_at.map_or(fade, |retired| {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "seconds since retirement fit f32"
        )]
        let since = (now - retired) as f32;
        fade * mark_fade(since)
    }))
}

/// [`held_marks`] of `instance` at `now`, from its [`MarksCache`] while that holds, otherwise
/// recounted and cached with the span it holds for.
///
/// The count changes only when a counted layer ends: a layer that is not held ends once the
/// effect's age passes its `start + span + max_line_delay`, a held layer of a released effect
/// once the time since release passes its exit. An uncounted layer stays uncounted while time
/// runs forward. So the cache holds while the age stays in `[from_age, until_age]` and the time
/// since release within `until_exit`; the APIs that change the inputs (`update_held`,
/// `update_held_line`, `release`) clear it.
fn cached_marks(effect: &super::catalog::Effect, instance: &mut EffectInstance, now: f64) -> u32 {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "an effect's age in seconds fits f32"
    )]
    let age = (now - instance.birth) as f32;
    let cache = instance.marks;
    let released_ok = match instance.released_at {
        Some(released) => now - released <= f64::from(cache.until_exit),
        None => true,
    };
    let count = if cache.valid && age >= cache.from_age && age <= cache.until_age && released_ok {
        cache.count
    } else {
        let (count, until_age, until_exit) = held_marks_until(effect, instance, now);
        instance.marks = MarksCache {
            valid: true,
            count,
            from_age: age,
            until_age,
            until_exit,
        };
        count
    };
    #[cfg(test)]
    assert_eq!(
        count,
        held_marks(effect, instance, now),
        "the cached decal ledger equals the recount"
    );
    count
}

/// [`held_marks`] with the span it holds for: the earliest end of a counted layer that is not
/// held (in the effect's age as [`held_marks`] computes it) and the shortest exit of a counted
/// held layer (infinite when there is none).
fn held_marks_until(
    effect: &super::catalog::Effect,
    instance: &EffectInstance,
    now: f64,
) -> (u32, f32, f32) {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "an effect's age in seconds fits f32"
    )]
    let age = (now - instance.birth) as f32;
    let (mut count, mut until_age, mut until_exit) = (0, f32::INFINITY, f32::INFINITY);
    for layer in effect
        .layers
        .iter()
        .filter(|layer| layer.block.pool() == Pool::Decals)
    {
        if layer.held && instance.held {
            let counted = instance
                .released_at
                .is_none_or(|released| now - released <= f64::from(layer.exit));
            if !counted {
                continue;
            }
            if instance.released_at.is_some() {
                until_exit = until_exit.min(layer.exit);
            }
        } else {
            let end = layer.start
                + layer.span(&instance.bound)
                + max_line_delay(std::slice::from_ref(layer), instance.line);
            if age > end {
                continue;
            }
            until_age = until_age.min(end);
        }
        count += layer
            .placements
            .iter()
            .map(|placement| instance_count(placement, &instance.bound, instance.line))
            .sum::<u32>();
    }
    (count, until_age, until_exit)
}

/// The decal slots `instance` of `effect` holds at `now`: those of its decal layers that have
/// not ended yet (the reference [`cached_marks`] keeps).
#[cfg(test)]
fn held_marks(effect: &super::catalog::Effect, instance: &EffectInstance, now: f64) -> u32 {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "an effect's age in seconds fits f32"
    )]
    let age = (now - instance.birth) as f32;
    effect
        .layers
        .iter()
        .filter(|layer| layer.block.pool() == Pool::Decals)
        .filter(|layer| {
            if layer.held && instance.held {
                return instance
                    .released_at
                    .is_none_or(|released| now - released <= f64::from(layer.exit));
            }
            age <= layer.start
                + layer.span(&instance.bound)
                + max_line_delay(std::slice::from_ref(*layer), instance.line)
        })
        .map(|layer| {
            layer
                .placements
                .iter()
                .map(|placement| instance_count(placement, &instance.bound, instance.line))
                .sum::<u32>()
        })
        .sum()
}

/// How long an effect's fire and its decals last, in seconds from its birth, and how many
/// decals its decal layers place in all.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Spans {
    /// The end of its last non-decal layer.
    fire: f32,
    /// The end of its last decal layer.
    decal: f32,
    /// Decals its decal layers place over its life.
    decals: u32,
    /// Whether a held layer is a decal (its marks last until the effect is released).
    held_decals: bool,
}

/// The spans of `effect` spawned by `request`. Held layers add their decals but no span: they
/// last until their effect is released.
fn effect_spans(effect: &super::catalog::Effect, request: &SpawnRequest) -> Spans {
    let mut spans = Spans {
        fire: 0.0,
        decal: 0.0,
        decals: 0,
        held_decals: false,
    };
    for layer in &effect.layers {
        let end = layer.start
            + layer.span(&request.bound)
            + max_line_delay(std::slice::from_ref(layer), request.line);
        match layer.block.pool() {
            Pool::Decals => {
                spans.decals += layer
                    .placements
                    .iter()
                    .map(|placement| instance_count(placement, &request.bound, request.line))
                    .sum::<u32>();
                if layer.held {
                    spans.held_decals = true;
                } else {
                    spans.decal = spans.decal.max(end);
                }
            }
            Pool::Bubble => {}
            _ if layer.held => {}
            _ => spans.fire = spans.fire.max(end),
        }
    }
    spans
}

/// How far a held effect is shown as born in the past when it is held `settled`, beyond its
/// one-shot lifetime, seconds: every one-shot layer and burst is over, every held layer in.
const SETTLED_AGE: f64 = 60.0;

/// When one layer of one live effect is drawn, for a placed instance delayed by `delay`
/// seconds: its age and life, and how far a released held layer has eroded out.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayerClock {
    /// Seconds since the layer started.
    pub age: f32,
    /// Share of the layer's duration gone, in [0, 1]; a held layer stays at 1 once in.
    pub life: f32,
    /// Share of a released held layer's exit gone, in [0, 1); 0 while held or not held.
    pub exit: f32,
}

/// The [`LayerClock`] of `layer` of `instance` at `now` for an instance placed `delay` seconds
/// late, or `None` when it is not drawn: not started, past its duration (a layer that is not
/// held), or eroded out (a released held layer).
#[must_use]
pub fn layer_clock(
    layer: &Layer,
    instance: &EffectInstance,
    now: f64,
    delay: f32,
) -> Option<LayerClock> {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "an effect's age in seconds fits f32"
    )]
    let age = (now - instance.birth) as f32 - layer.start - delay;
    if age < 0.0 {
        return None;
    }
    let held = layer.held && instance.held;
    let duration = layer.span(&instance.bound);
    if !held {
        if age > duration {
            return None;
        }
        return Some(LayerClock {
            age,
            life: (age / duration).clamp(0.0, 1.0),
            exit: 0.0,
        });
    }
    let exit = match instance.released_at {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "seconds since release fit f32"
        )]
        Some(released) => ((now - released) as f32 / layer.exit.max(1e-3)).max(0.0),
        None => 0.0,
    };
    if exit >= 1.0 {
        return None;
    }
    Some(LayerClock {
        age,
        life: (age / duration).clamp(0.0, 1.0),
        exit,
    })
}

/// Seconds from the event until the last layer of `effect` that is not held ends, for an
/// effect bound to `bound`: [`super::catalog::Effect::lifetime`], except that a layer lasting
/// a bound span lasts it (plan WP11), so a projectile's effect lives as long as it flies.
#[must_use]
pub fn one_shot_lifetime(effect: &super::catalog::Effect, bound: &BoundValues) -> f32 {
    if !effect.layers.iter().any(|layer| layer.lasts.is_some()) {
        return effect.lifetime;
    }
    effect
        .layers
        .iter()
        .filter(|layer| !layer.held)
        .map(|layer| layer.start + layer.span(bound))
        .fold(0.0_f32, f32::max)
}

/// The factor `layer`'s `strength` puts on its intensity for the values `bound`:
/// `floor + (1 - floor) · clamp(value, 0, 1)`, or 1 without one (plan WP9: a barrier's shell
/// thins as it absorbs).
#[must_use]
pub fn layer_strength(layer: &Layer, bound: &BoundValues) -> f32 {
    layer.strength.map_or(1.0, |strength| {
        let value = (bound.get(strength.bind) / strength.span).clamp(0.0, 1.0);
        strength.floor + (1.0 - strength.floor) * value
    })
}

/// The factor `layer`'s bound strength puts on its size: [`layer_strength`] when the strength
/// scales the size too, otherwise 1.
#[must_use]
pub fn layer_size_strength(layer: &Layer, bound: &BoundValues) -> f32 {
    match layer.strength {
        Some(strength) if strength.size => layer_strength(layer, bound),
        _ => 1.0,
    }
}

/// The seed of the effect instance spawned as number `sequence` of the runtime, for an effect
/// whose random choices are salted by `salt` ([`super::catalog::Effect::salt`]).
#[must_use]
pub const fn instance_seed(sequence: u32, salt: u32) -> u32 {
    hash3(sequence, 0x5EED_0F1E, salt)
}

/// The seed of placed instance `index` of placement `placement_index` of layer `layer_index` of
/// an effect instance seeded `instance_seed`: what a card's or decal's own random choices (and a
/// torn front's crests) are drawn from.
#[must_use]
pub const fn placed_seed(
    instance_seed: u32,
    layer_index: u32,
    placement_index: u32,
    index: u32,
) -> u32 {
    hash3(
        instance_seed,
        layer_index.wrapping_mul(4).wrapping_add(placement_index),
        index,
    )
}

/// A length as `u32`, saturating.
fn len32(len: usize) -> u32 {
    u32::try_from(len).unwrap_or(u32::MAX)
}

/// The longest extra delay the line placements of `layers` add on `line`.
pub fn max_line_delay(layers: &[Layer], line: Option<WorldLine>) -> f32 {
    let Some(line) = line else {
        return 0.0;
    };
    let length = line.from.distance(line.to);
    layers
        .iter()
        .flat_map(|layer| layer.placements.iter())
        .map(|placement| match placement {
            super::catalog::schema::PlacementDef::Line {
                travel,
                delay_jitter,
                ..
            } if *travel > f32::EPSILON => length / travel + delay_jitter,
            super::catalog::schema::PlacementDef::Line { delay_jitter, .. } => *delay_jitter,
            _ => 0.0,
        })
        .fold(0.0, f32::max)
}

/// No clip window.
pub const NO_CLIP: LineClip = [0.0; 4];

/// Share of a clipped decal's end feather that lies beyond the clip's end: `decal.wgsl`'s
/// `CLIP_FEATHER_OUTSIDE`, which this mirrors (a unit test reads the shader).
pub const CLIP_FEATHER_OUTSIDE: f32 = 0.6;

/// `clip`, or the effect's fog clip when the layer has none of its own: a line's own clip
/// already ends where the fog begins (WP10: an area seen in part is cut where the fog begins).
///
/// A fog clip with a `fog_feather` (world units) above 0 is drawn as [`fog_window`]: its ends
/// moved inward by [`CLIP_FEATHER_OUTSIDE`] × `fog_feather`, so a decal fading over
/// `fog_feather` across them fades wholly inside the window the fog allows, and the sprites
/// and particles, whose fade lies inside their window, end within it too (note N-2 of plan
/// `2026-12-02-small-fixes-round`, B-132; fail-closed E1-3 holds).
#[must_use]
pub(super) fn with_fog(clip: LineClip, fog: LineClip, fog_feather: f32) -> LineClip {
    if clip[0] == 0.0 && clip[1] == 0.0 {
        fog_window(fog, fog_feather)
    } else {
        clip
    }
}

/// [`with_fog`] for a decal whose own end feather is `own_feather` (world units): the window,
/// and the feather its ends are drawn with, `fog_feather` where the fog's window applies and is
/// feathered, `own_feather` otherwise.
#[must_use]
pub(super) fn decal_window(
    clip: LineClip,
    fog: LineClip,
    fog_feather: f32,
    own_feather: f32,
) -> (LineClip, f32) {
    let feathered = clip[0] == 0.0 && clip[1] == 0.0 && (fog[0] != 0.0 || fog[1] != 0.0);
    let feather = if feathered && fog_feather > 0.0 {
        fog_feather
    } else {
        own_feather
    };
    (with_fog(clip, fog, fog_feather), feather)
}

/// The fog window `fog` with both ends moved inward by [`CLIP_FEATHER_OUTSIDE`] × `feather`
/// world units; no clip, or no feather, is returned as it is.
#[must_use]
pub(super) fn fog_window(fog: LineClip, feather: f32) -> LineClip {
    if (fog[0] == 0.0 && fog[1] == 0.0) || feather <= 0.0 {
        return fog;
    }
    let inward = CLIP_FEATHER_OUTSIDE * feather;
    [fog[0], fog[1], fog[2] + inward, fog[3] - inward]
}

/// [`FLAG_FOG_CLIP`] when [`with_fog`] picks the fog cut `fog` over the card's own window
/// `own` and `fog` cuts something, else `0` (fog plan `2026-12-02-fog-of-war-presentation`
/// Amendment 1): only the cut at the viewer's sight is also judged where the card's picture
/// falls on the ground; a window along an event line (a beam cut to its ends) is not.
pub(super) fn fog_clip_flag(own: LineClip, fog: LineClip) -> u32 {
    let own_absent = own[0] == 0.0 && own[1] == 0.0;
    let fog_cuts = fog[0] != 0.0 || fog[1] != 0.0;
    if own_absent && fog_cuts {
        FLAG_FOG_CLIP
    } else {
        0
    }
}

/// How far, in world units, the far ends of two requests for one line may lie apart: every
/// search point of a line publishes the same far end.
const SAME_LINE_END: f32 = 1e-4;

/// Seconds after a line effect's last travel delay during which a request for its line still
/// joins it: a search lands on the simulation's tick, up to a frame after the presentation
/// time its travel delay predicts.
const LINE_MERGE_SLACK: f32 = 0.1;

/// Shortest ribbon span drawn, world units: a span this short is the head just leaving the
/// tail (or the tail catching the head), not yet or no longer a strip.
const RIBBON_MIN_LENGTH: f32 = 1e-3;

/// The span of a ribbon along a line of `length` world units at `age` seconds of its layer
/// (`life` of its duration, 0..1), as distances from the line's start: `(tail, head)`. The
/// head races out at the look's `travel` (the whole line at once without one); after
/// `tail_delay` the tail follows at the same speed, so the strip becomes a segment sweeping
/// along the line and then shrinks into its end. Without travel the tail stays at the start.
/// A strip with a `trail` rides the line instead: its head at `life` of the line and its tail
/// `trail` behind it, never before the start (plan WP11).
#[must_use]
pub fn ribbon_span(look: &RibbonLook, length: f32, age: f32, life: f32) -> (f32, f32) {
    if let Some(trail) = look.trail {
        let head = length * life.clamp(0.0, 1.0);
        return ((head - trail).max(0.0), head);
    }
    if look.travel <= 0.0 {
        return (0.0, length);
    }
    let head = (look.travel * age).clamp(0.0, length);
    let tail = look.tail_delay.map_or(0.0, |delay| {
        (look.travel * (age - delay)).clamp(0.0, length)
    });
    (tail.min(head), head)
}

/// The card of a ribbon spanning `(tail, head)` world units of `line`'s path, whose length is
/// `length` and whose direction at its start is `direction`: its centre, axis and drawn length.
/// On a straight line the span lies along `direction` from `from`; on a bent one (plan
/// `2026-11-27-missile-throws-and-escorts` D-6) it is the chord between the curve's points at
/// those shares of its path, one card as on a straight line (a trail short against the curve's
/// bend cuts it by little).
fn ribbon_card(
    line: WorldLine,
    direction: Vec3,
    length: f32,
    span: (f32, f32),
) -> (Vec3, Vec3, f32) {
    let (tail, head) = span;
    if line.control.is_none() || length <= f32::EPSILON {
        return (
            line.from + direction * f32::midpoint(tail, head),
            direction,
            head - tail,
        );
    }
    let (start, end) = (line.point_at(tail / length), line.point_at(head / length));
    let chord = end - start;
    (
        start.midpoint(end),
        chord.normalize_or(line.direction_at(head / length)),
        chord.length(),
    )
}

/// The clip window of `line`: its XZ direction and the range of `dot(xz, direction)` from its
/// start to its end; no clip for a line without horizontal length.
#[must_use]
pub fn line_clip_window(line: WorldLine) -> LineClip {
    let along = Vec2::new(line.to.x - line.from.x, line.to.z - line.from.z);
    let length = along.length();
    if length <= f32::EPSILON {
        return NO_CLIP;
    }
    let axis = along / length;
    let start = axis.dot(Vec2::new(line.from.x, line.from.z));
    [axis.x, axis.y, start, start + length]
}

/// A standing card of half width `extent` (world units) at `position` on `line`, made smaller
/// and moved inward when the line's nearer end would cut it, so that it stands whole between
/// the line's ends (review round 5: the first clump, cut at the line's start, read as a lone
/// spike). Such a card keeps its far edge and spans from the end to that edge, so it stays
/// over its own point; it is never wider than the line. Returns the card's position and half
/// width; unchanged when the card already fits or the line has no horizontal length.
#[must_use]
pub fn fit_inside_line(line: WorldLine, position: Vec3, extent: f32) -> (Vec3, f32) {
    let window = line_clip_window(line);
    if window == NO_CLIP {
        return (position, extent);
    }
    let [x, z, start, end] = window;
    let along = x * position.x + z * position.z;
    let (behind, ahead) = ((along - start).max(0.0), (end - along).max(0.0));
    if behind >= extent && ahead >= extent {
        return (position, extent);
    }
    let room = behind.min(ahead);
    let fitted = f32::midpoint(extent, room).min(0.5 * (end - start));
    let centre = if behind <= ahead {
        start + fitted
    } else {
        end - fitted
    };
    (position + Vec3::new(x, 0.0, z) * (centre - along), fitted)
}

/// The clip window of an instance at `position` of a layer of `instance` that `clips` to the
/// event's line: [`seen_clip_window`] with the line's bound spacing (from the effect's cached
/// [`LineFrame`]), or no clip.
pub(super) fn clip_window(instance: &EffectInstance, clips: bool, position: Vec3) -> LineClip {
    match instance.line {
        Some(line) if clips => seen_clip_window_in(
            instance.line_frame.window,
            line.seen,
            instance.bound.get(Binding::LineSpacing),
            Vec2::new(position.x, position.z),
        ),
        _ => NO_CLIP,
    }
}

/// [`seen_clip_window`] of a line whose [`line_clip_window`] is `whole` and whose seen mask is
/// `seen`, with the seen run around the instance's point found by bit operations
/// ([`seen_run`]) instead of a walk: the same window, bit for bit.
#[must_use]
pub fn seen_clip_window_in(whole: LineClip, seen: u64, spacing: f32, position: Vec2) -> LineClip {
    if whole == NO_CLIP || seen == u64::MAX || spacing <= f32::EPSILON {
        return whole;
    }
    let [x, z, start, end] = whole;
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a point index of a line of at most a few hundred spacings, clamped at 0"
    )]
    let (point, last) = (
        ((position.dot(Vec2::new(x, z)) - start) / spacing)
            .round()
            .max(0.0) as u32,
        ((end - start) / spacing + 1e-3).floor().max(0.0) as u32,
    );
    let point = point.min(last);
    let (low, high) = seen_run(seen, last, point);
    #[expect(
        clippy::cast_precision_loss,
        reason = "a small point index is exact in f32"
    )]
    let (low_at, high_at) = (
        if low == 0 {
            start
        } else {
            start + (low as f32 - 0.5) * spacing
        },
        if high == last {
            end
        } else {
            start + (high as f32 + 0.5) * spacing
        },
    );
    [x, z, low_at, high_at]
}

/// The run of points around `point` (at most `last`) whose neighbours toward it are seen, on
/// a line whose seen mask is `seen` (points from 63 on share bit 63, as
/// [`WorldLine::sees_point`] reads it): `(low, high)`, where every point in `low..point` and in
/// `point + 1..=high` is seen and the next one beyond each end is not (or is past the line).
/// This is the walk of [`seen_clip_window`], done with bit counts.
// PERFORMANCE RATIONALE:
// Why: The walk ran outward bit by bit from every clipped instance's point every frame.
// What: Two shifts and a leading- or trailing-ones count per end.
// Trade-off: Bit arithmetic in place of an obvious loop, tied to it by a test over every point
// of 10 000 random lines.
#[must_use]
pub fn seen_run(seen: u64, last: u32, point: u32) -> (u32, u32) {
    // Consecutive seen points from bit `bit` downward.
    let ones_down = |bit: u32| (seen << (63 - bit)).leading_ones();
    let low = if point == 0 {
        0
    } else if point - 1 < 63 {
        point - ones_down(point - 1)
    } else if seen >> 63 == 1 {
        63 - ones_down(62)
    } else {
        point
    };
    let high = if point >= last {
        point
    } else if point + 1 < 63 {
        let run = (seen >> (point + 1)).trailing_ones();
        if run == 64 - (point + 1) {
            last
        } else {
            (point + run).min(last)
        }
    } else if seen >> 63 == 1 {
        last
    } else {
        point
    };
    (low, high)
}

/// Whether `layer` of `instance` has no instance with a clock at the effect's age `age`
/// (seconds, `(now - birth) as f32`): a layer that is not held, whose latest-placed instance
/// ended too. [`layer_clock`] computes each instance's age as `age - start - delay` and refuses
/// it past the layer's span; this evaluates the same expression with the largest delay any
/// placement gives ([`max_placed_delay`]), and IEEE subtraction is monotone, so when it is
/// past the span every instance's is (D-3: skipped before placement, bit-identical).
// PERFORMANCE RATIONALE:
// Why: An effect lives until its last mark ends, and its ended fire layers were placed instance
// by instance every frame before their clocks refused them.
// What: One test per layer with its largest placed delay, before any placement.
// Trade-off: A second expression of a layer's end, which must bound `place`'s delays.
pub(super) fn layer_ended(layer: &Layer, instance: &EffectInstance, age: f32) -> bool {
    if layer.held && instance.held {
        return false;
    }
    let latest = age - layer.start - max_placed_delay(layer, &instance.bound, instance.line);
    latest > layer.span(&instance.bound)
}

/// The largest delay [`place`] gives any instance of `layer`'s placements for an effect bound to
/// `bound` on `line`, evaluated as `place` evaluates it at its farthest point (so no placed
/// delay exceeds it, in floating point as in exact arithmetic): a line placement's travel time
/// to its last point plus its whole delay jitter; 0 for the others.
fn max_placed_delay(layer: &Layer, bound: &BoundValues, line: Option<WorldLine>) -> f32 {
    let Some(line) = line else {
        return 0.0;
    };
    layer
        .placements
        .iter()
        .map(|placement| match placement {
            super::catalog::schema::PlacementDef::Line {
                spacing,
                travel,
                between,
                per_point,
                delay_jitter,
                ..
            } => {
                let count = instance_count(placement, bound, Some(line));
                let point = count.saturating_sub(1) / (*per_point).max(1);
                #[expect(clippy::cast_precision_loss, reason = "point is below 32")]
                let steps = point as f32 + if *between { 0.5 } else { 0.0 };
                let distance = resolve_value(spacing, bound) * steps;
                let delay = if *travel > f32::EPSILON {
                    distance / travel
                } else {
                    0.0
                };
                delay + *delay_jitter
            }
            _ => 0.0,
        })
        .fold(0.0, f32::max)
}

/// The effect's age (seconds, `(now - birth) as f32`) by which the instances of `layer` of
/// `instance`, not held, have all ended, as one expression; [`layer_ended`] decides exactly.
pub(super) fn layer_end_age(layer: &Layer, instance: &EffectInstance) -> f32 {
    layer.start
        + max_placed_delay(layer, &instance.bound, instance.line)
        + layer.span(&instance.bound)
}

#[cfg(test)]
thread_local! {
    /// Calls of [`place`] by the frame build, counted for the test that ended layers are never
    /// placed.
    static PLACE_CALLS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// The clip window of an instance at `position` (XZ) on `line`, whose search points lie
/// `spacing` apart from its start: the whole line when the viewer sees every point, otherwise
/// the run of seen points around the instance's own point, ending half a spacing beyond its
/// outermost seen points (where the fog's cell edge lies for points at cell centres), so the
/// ground-hugging layers of the line (marks, dust, chips) end at the same place where the line
/// runs into the fog (plan Amendment 2, R6; review round 4). No clip for a line without
/// horizontal length.
#[must_use]
pub fn seen_clip_window(line: WorldLine, spacing: f32, position: Vec2) -> LineClip {
    let whole = line_clip_window(line);
    if whole == NO_CLIP || line.seen == u64::MAX || spacing <= f32::EPSILON {
        return whole;
    }
    let [x, z, start, end] = whole;
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a point index of a line of at most a few hundred spacings, clamped at 0"
    )]
    let (point, last) = (
        ((position.dot(Vec2::new(x, z)) - start) / spacing)
            .round()
            .max(0.0) as u32,
        ((end - start) / spacing + 1e-3).floor().max(0.0) as u32,
    );
    let point = point.min(last);
    let mut low = point;
    while low > 0 && line.sees_point(low - 1) {
        low -= 1;
    }
    let mut high = point;
    while high < last && line.sees_point(high + 1) {
        high += 1;
    }
    #[expect(
        clippy::cast_precision_loss,
        reason = "a small point index is exact in f32"
    )]
    let (low_at, high_at) = (
        if low == 0 {
            start
        } else {
            start + (low as f32 - 0.5) * spacing
        },
        if high == last {
            end
        } else {
            start + (high as f32 + 0.5) * spacing
        },
    );
    [x, z, low_at, high_at]
}

/// Offset of a card that moves `spread` world units away from its anchor over its life,
/// easing out; `from_anchor` is its placed offset (a hashed direction when it is at the anchor).
fn spread_offset(spread: f32, from_anchor: Vec3, life: f32, seed: u32) -> Vec3 {
    if spread <= 0.0 {
        return Vec3::ZERO;
    }
    let flat = Vec3::new(from_anchor.x, 0.0, from_anchor.z);
    let direction = flat.try_normalize().unwrap_or_else(|| {
        let angle = std::f32::consts::TAU * unit_float(hash3(seed, 0x5B2E, 0));
        Vec3::new(angle.cos(), 0.0, angle.sin())
    });
    let eased = 1.0 - (1.0 - life.clamp(0.0, 1.0)).powi(2);
    direction * spread * eased
}

/// `card` with the sector fields of `instance`'s frontal sector, if it has one (B-257).
fn in_sector(mut card: SpriteInstance, instance: &EffectInstance) -> SpriteInstance {
    if let Some(sector) = Sector::of(instance.anchor, &instance.bound) {
        sector.write_card(&mut card);
    }
    card
}

/// The breakup fields of one card or decal: its noise layer and parameters and its own noise
/// phase drawn from its hash.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Surface {
    /// Noise phase in tiles.
    offset: [f32; 2],
    /// Noise repeats.
    scale: f32,
    /// Weight of the noise in the erosion order.
    amount: f32,
    /// Soft-step width of the erosion threshold.
    softness: f32,
    /// Self-shading.
    shade: f32,
    /// Noise layer.
    layer: u32,
}

impl Surface {
    /// No breakup: the baked erosion order with the default soft step.
    const NONE: Self = Self {
        offset: [0.0; 2],
        scale: 1.0,
        amount: 0.0,
        softness: DEFAULT_SOFTNESS,
        shade: 0.0,
        layer: NO_NOISE,
    };

    /// The fields of `breakup` with a phase drawn from `seed`.
    pub(super) fn of(breakup: Option<&Breakup>, seed: u32) -> Self {
        breakup.map_or(Self::NONE, |breakup| Self {
            offset: [
                unit_float(hash3(seed, 0x4015_E001, 0)),
                unit_float(hash3(seed, 0x4015_E002, 0)),
            ],
            scale: breakup.scale,
            amount: breakup.amount,
            softness: breakup.softness,
            shade: breakup.shade,
            layer: breakup.noise_layer,
        })
    }

    /// A card with these fields and every other field zero.
    fn card(self) -> SpriteInstance {
        SpriteInstance {
            noise_offset: self.offset,
            noise_scale: self.scale,
            noise_amount: self.amount,
            softness: self.softness,
            shade: self.shade,
            noise_layer: self.layer,
            ..SpriteInstance::default()
        }
    }

    /// A decal with these fields and every other field zero.
    pub(super) fn decal(self) -> DecalInstance {
        DecalInstance {
            noise_offset: self.offset,
            noise_scale: self.scale,
            noise_amount: self.amount,
            softness: self.softness,
            shade: self.shade,
            noise_layer: self.layer,
            ..DecalInstance::default()
        }
    }
}

/// The roll and mirror bit of a card under `rotation`: drawn from the card's hash `seed`; for
/// [`RotationDef::Together`], from its effect instance's hash, so every card of the instance so
/// rolled turns as one; for [`RotationDef::Facing`], turned so that the middle of an arc of
/// `arc` turns (0 for a card's local `-x`) points along the instance's bound `Facing`.
fn card_roll(rotation: RotationDef, seed: u32, instance: &EffectInstance, arc: f32) -> (f32, u32) {
    match rotation {
        RotationDef::Together => roll_and_mirror(rotation, instance.seed),
        RotationDef::Facing => {
            let (_, mirror) = roll_and_mirror(RotationDef::Random, instance.seed);
            (
                facing_roll(instance.bound.get(Binding::Facing), arc, mirror != 0),
                mirror,
            )
        }
        _ => roll_and_mirror(rotation, seed),
    }
}

/// The roll that points the middle of an arc of `arc` turns at ground direction `facing`
/// (radians, Bevy `atan2(z, x)`) on a ground card, mirrored or not.
///
/// A ground card's texel at polar angle `phi` (its arc runs from `phi = -pi` over `arc` turns)
/// lies, rolled by `theta`, at ground direction `phi - theta`; mirrored, at `pi - phi - theta`.
/// The arc's middle is at `phi = arc * pi - pi`.
#[must_use]
pub fn facing_roll(facing: f32, arc: f32, mirrored: bool) -> f32 {
    let middle = arc * std::f32::consts::PI - std::f32::consts::PI;
    let roll = if mirrored {
        std::f32::consts::PI - middle - facing
    } else {
        middle - facing
    };
    roll.rem_euclid(std::f32::consts::TAU)
}

/// The roll in radians and the `FLAG_*` mirror bit of a card under `rotation`, drawn from
/// the card's hash `seed`.
#[must_use]
pub fn roll_and_mirror(rotation: RotationDef, seed: u32) -> (f32, u32) {
    let mirror = if hash3(seed, 0x0303, 0) & 1 == 1 {
        FLAG_MIRROR
    } else {
        0
    };
    match rotation {
        RotationDef::Fixed => (0.0, 0),
        RotationDef::Random | RotationDef::Together | RotationDef::Facing => (
            std::f32::consts::TAU * unit_float(hash3(seed, 0x0207, 0)),
            mirror,
        ),
        RotationDef::Mirror => (0.0, mirror),
    }
}

/// The frame of a variant set (see [`ElementRef::is_variant_set`]) shown by the instance
/// hashed `seed`, as `(layer, layer, 0.0)`; `None` for a flipbook or a still.
#[must_use]
pub fn variant_frame(element: &ElementRef, seed: u32) -> Option<(u32, u32, f32)> {
    if !element.is_variant_set() {
        return None;
    }
    let layer = element.first_layer + hash3(seed, 0x7A41, 0) % element.frames;
    Some((layer, layer, 0.0))
}

/// The frame of a card: its variant, its flipbook position from the layer's frame curve, or
/// its flipbook frame by `fps` or fitted to the layer.
fn card_frame(
    catalog: &EffectCatalog,
    look: &CardLook,
    age: f32,
    life: f32,
    seed: u32,
) -> (u32, u32, f32) {
    if let Some(frame) = variant_frame(&look.element, seed) {
        return frame;
    }
    match look.frame_curve {
        Some(curve) => curve_frame(catalog, &look.element, curve, life, look.frame_blend),
        None => flipbook_frame(&look.element, look.fps, age, life, look.frame_blend),
    }
}

/// The frame of `element` at the flipbook position the curve `curve` gives at `life` (0 the
/// first frame, 1 the last).
fn curve_frame(
    catalog: &EffectCatalog,
    element: &ElementRef,
    curve: CurveId,
    life: f32,
    blend: bool,
) -> (u32, u32, f32) {
    let frames = element.frames.max(1);
    #[expect(
        clippy::cast_precision_loss,
        reason = "frame counts are far below 2^24"
    )]
    let last = (frames - 1) as f32;
    let position = catalog.sample(Some(curve), life, 0.0).clamp(0.0, 1.0) * last;
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "position is clamped to 0..frames-1"
    )]
    let whole = position.floor() as u32;
    let next = (whole + 1).min(frames - 1);
    let mix = if blend {
        position - position.floor()
    } else {
        0.0
    };
    (element.first_layer + whole, element.first_layer + next, mix)
}

/// The two array layers and their blend for element `element` at `age` seconds into a layer
/// at life fraction `life`: at `fps`, or fitted to the layer's life when `fps` is `None`.
#[must_use]
pub fn flipbook_frame(
    element: &ElementRef,
    fps: Option<f32>,
    age: f32,
    life: f32,
    blend: bool,
) -> (u32, u32, f32) {
    let frames = element.frames.max(1);
    #[expect(
        clippy::cast_precision_loss,
        reason = "frame counts are far below 2^24"
    )]
    let frame_count = frames as f32;
    let position = fps.map_or(life * frame_count, |fps| age * fps);
    let last = frame_count - 1.0;
    let position = position.clamp(0.0, last);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "position is clamped to 0..frames-1"
    )]
    let whole = position.floor() as u32;
    let next = (whole + 1).min(frames - 1);
    let mix = if blend {
        position - position.floor()
    } else {
        0.0
    };
    (element.first_layer + whole, element.first_layer + next, mix)
}

/// The sort key of card `index` at sort depth `depth`: the depth mapped to an integer whose
/// order is `f32::total_cmp`'s, inverted so the farthest card sorts first, above the index, so
/// that equal depths keep build order (D-3: `(key, index)` order).
#[must_use]
pub fn card_sort_key(depth: f32, index: u32) -> u64 {
    let bits = depth.to_bits();
    let ascending = if bits >> 31 == 1 {
        !bits
    } else {
        bits | (1 << 31)
    };
    (u64::from(!ascending) << 32) | u64::from(index)
}

/// The sort depth of every darkening card: above every other card's ([`sort_depth`]), so the
/// darkening cards lead the sorted cards.
const DARKENING_DEPTH: f32 = f32::MAX;

/// The sort depth of an ordinary card at view depth `depth`: finite and below
/// [`DARKENING_DEPTH`], so no card (one with a non-finite centre included) can sort before a
/// darkening card and push it out of the prefix the renderer draws (WP8 review 4, A4-1). A
/// non-finite depth sorts as 0 (at the camera plane).
fn sort_depth(depth: f32) -> f32 {
    if depth.is_finite() {
        depth.min(f32::MAX / 2.0)
    } else {
        0.0
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "a failed test is a panic")]
mod tests {
    use super::*;
    use crate::effects::catalog::ElementRef;
    use crate::effects::test_streams::{run_stream, shipped_catalog, StreamKind};

    /// A deterministic `SplitMix64` step for the randomized tests.
    fn next(state: &mut u64) -> u64 {
        *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = *state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A float in `[lo, hi)` from `state`.
    #[expect(
        clippy::cast_precision_loss,
        reason = "24 random bits are exact in f32"
    )]
    fn uniform(state: &mut u64, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * ((next(state) >> 40) as f32 / (1u64 << 24) as f32)
    }

    #[test]
    fn the_keyed_card_sort_is_back_to_front_and_equals_the_indirect_sort_on_distinct_depths() {
        let mut state = 0x50E7_0003;
        for round in 0..2000 {
            let count = 1 + (next(&mut state) % 300) as usize;
            let ties = round % 2 == 1;
            let depths: Vec<f32> = (0..count)
                .map(|_| {
                    if ties {
                        f32::from(u8::try_from(next(&mut state) % 7).unwrap_or(0)) - 2.0
                    } else {
                        uniform(&mut state, -50.0, 200.0)
                    }
                })
                .map(sort_depth)
                .collect();
            let mut keys: Vec<u64> = depths
                .iter()
                .zip(0..u32::try_from(count).unwrap_or(0))
                .map(|(depth, index)| card_sort_key(*depth, index))
                .collect();
            keys.sort_unstable();
            let order: Vec<usize> = keys
                .iter()
                .map(|key| (*key & 0xFFFF_FFFF) as usize)
                .collect();
            assert!(
                order
                    .windows(2)
                    .all(|pair| depths[pair[0]] >= depths[pair[1]]),
                "back to front"
            );
            if ties {
                assert!(
                    order
                        .windows(2)
                        .all(|pair| depths[pair[0]] > depths[pair[1]] || pair[0] < pair[1]),
                    "equal depths keep build order"
                );
            } else {
                let mut indirect: Vec<usize> = (0..count).collect();
                indirect.sort_unstable_by(|a, b| depths[*b].total_cmp(&depths[*a]));
                let distinct = depths.windows(2).count() == 0 || {
                    let mut sorted = depths.clone();
                    sorted.sort_by(f32::total_cmp);
                    sorted
                        .windows(2)
                        .all(|pair| pair[0].to_bits() != pair[1].to_bits())
                };
                if distinct {
                    assert_eq!(order, indirect, "distinct depths sort as before");
                }
            }
        }
        let darkening = card_sort_key(DARKENING_DEPTH, 5);
        assert!(
            darkening < card_sort_key(sort_depth(f32::MAX), 0),
            "darkening cards lead"
        );
    }

    #[test]
    fn the_seen_run_lookup_equals_the_walk_bit_for_bit() {
        let mut state = 0x5EE4_0001;
        let mut compared = 0_u32;
        for _ in 0..10_000 {
            let seen = match next(&mut state) % 4 {
                0 => next(&mut state),
                1 => u64::MAX << (next(&mut state) % 64),
                2 => !(1 << (next(&mut state) % 64)) & next(&mut state) | (1 << 63),
                _ => next(&mut state) & next(&mut state),
            };
            let spacing = uniform(&mut state, 0.05, 1.5);
            let length = uniform(&mut state, 0.0, 80.0);
            let angle = uniform(&mut state, 0.0, std::f32::consts::TAU);
            let from = Vec3::new(
                uniform(&mut state, -50.0, 50.0),
                0.0,
                uniform(&mut state, -50.0, 50.0),
            );
            let line = WorldLine {
                from,
                to: from + Vec3::new(angle.cos(), 0.0, angle.sin()) * length,
                seen,
                control: None,
            };
            let whole = line_clip_window(line);
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a few hundred points"
            )]
            let points = (length / spacing) as u32 + 2;
            for point in 0..points {
                #[expect(clippy::cast_precision_loss, reason = "a small point index")]
                let at = from + (line.to - from).normalize_or_zero() * spacing * point as f32;
                let position = Vec2::new(at.x, at.z);
                let walked = seen_clip_window(line, spacing, position);
                let looked_up = seen_clip_window_in(whole, seen, spacing, position);
                assert_eq!(
                    walked.map(f32::to_bits),
                    looked_up.map(f32::to_bits),
                    "seen {seen:#x}, length {length}, spacing {spacing}, point {point}"
                );
                compared += 1;
            }
        }
        assert!(compared > 100_000, "{compared} points compared");
    }

    #[test]
    fn the_cached_half_tangent_projects_and_culls_bit_for_bit() {
        let mut state = 0xCA3E_0002;
        for _ in 0..1000 {
            let position = Vec3::new(
                uniform(&mut state, -50.0, 50.0),
                uniform(&mut state, 1.0, 90.0),
                uniform(&mut state, -50.0, 50.0),
            );
            let forward = Vec3::new(
                uniform(&mut state, -1.0, 1.0),
                uniform(&mut state, -1.0, -0.1),
                uniform(&mut state, -1.0, 1.0),
            )
            .normalize();
            let fov_y = uniform(&mut state, 0.3, 1.6);
            let (viewport_px, aspect) = (
                uniform(&mut state, 200.0, 2200.0),
                uniform(&mut state, 0.5, 3.0),
            );
            let camera = CameraView::new(position, forward, fov_y, viewport_px, aspect);
            for _ in 0..20 {
                let point = Vec3::new(
                    uniform(&mut state, -80.0, 80.0),
                    uniform(&mut state, 0.0, 3.0),
                    uniform(&mut state, -80.0, 80.0),
                );
                let size = uniform(&mut state, 0.01, 10.0);
                let reference = super::super::budget::projected_px(
                    size,
                    camera.depth(point),
                    fov_y,
                    viewport_px,
                );
                assert_eq!(camera.pixels(size, point).to_bits(), reference.to_bits());
                let depth = camera.depth(point);
                let sees = depth > 0.0 && {
                    let lateral = (point - position - forward * depth).length();
                    lateral <= depth * (fov_y * 0.5).tan() * aspect.max(1.0) * 1.05
                };
                assert_eq!(camera.sees(point), sees);
            }
        }
    }

    /// The decal layers' slots counted in time: `cached_marks` asserts in tests that its cached
    /// count equals the recount on every call, so every frame of both streams checks it.
    #[test]
    fn the_cached_ledger_equals_the_recount_over_both_streams() {
        for kind in [StreamKind::Splashes, StreamKind::Plan] {
            let mut marks = 0_u64;
            run_stream(kind, 600, |_, runtime, _| {
                marks += u64::from(runtime.ledger.marks_reserved());
            });
            assert!(marks > 0, "{kind:?}: the stream holds decal slots");
        }
    }

    #[test]
    fn an_ended_layer_of_a_live_effect_is_never_placed() {
        let catalog = shipped_catalog();
        // A shipped look whose every layer is placed without a line and whose lasting decal
        // outlives some other layer.
        let bound = BoundValues::default()
            .with(Binding::SplashFull, 0.6)
            .with(Binding::SplashMid, 0.9)
            .with(Binding::SplashReach, 1.2)
            .with(Binding::UnitRadius, 0.5);
        let ends = |layer: &Layer| layer.start + layer.span(&bound);
        let (id, effect) = catalog
            .effects
            .iter()
            .enumerate()
            .find(|(_, effect)| {
                effect.event == EventKind::Splash
                    && effect.layers.iter().all(|layer| !layer.held)
                    && effect
                        .layers
                        .iter()
                        .any(|layer| layer.block.pool() == Pool::Decals)
                    && effect.layers.iter().any(|layer| {
                        layer.block.pool() != Pool::Decals && ends(layer) < 0.6 * effect.lifetime
                    })
            })
            .expect("a splash look with a lasting mark");
        let id = EffectId(u16::try_from(id).expect("a small vocabulary"));
        let mut runtime = EffectRuntime::new(&catalog);
        let request = SpawnRequest {
            effect: id,
            anchor: Vec3::ZERO,
            bound,
            line: None,
            delay: 0.0,
        };
        runtime.spawn(&catalog, &request, 0.0).expect("spawned");
        runtime.build_frame(&catalog, 0.0, None);
        let late = f64::from(0.6 * effect.lifetime);
        let previous = late - 1.0 / 60.0;
        runtime.build_frame(&catalog, previous, None);
        PLACE_CALLS.with(|calls| calls.set(0));
        runtime.build_frame(&catalog, late, None);
        let placed = PLACE_CALLS.with(std::cell::Cell::get);
        #[expect(clippy::cast_possible_truncation, reason = "seconds fit f32")]
        let (age, through) = (late as f32, previous as f32);
        let count = |layer: &Layer| -> u64 {
            layer
                .placements
                .iter()
                .map(|placement| u64::from(instance_count(placement, &bound, None)))
                .sum()
        };
        let expected: u64 = effect
            .layers
            .iter()
            .filter(|layer| match layer.block.pool() {
                Pool::Particles => layer.start <= age && layer.start > through,
                // Decals are placed only when their effect's rows are rewritten (WP4).
                Pool::Bubble | Pool::Decals => false,
                _ => age - layer.start <= layer.span(&bound),
            })
            .map(count)
            .sum();
        let every: u64 = effect.layers.iter().map(count).sum();
        assert_eq!(placed, expected, "only the layers still drawing are placed");
        assert!(expected < every, "some layer of {} has ended", effect.name);
    }

    /// A held shell layer of one second with `strength`.
    fn shell_layer(strength: Option<crate::effects::catalog::schema::StrengthDef>) -> Layer {
        use crate::effects::catalog::schema::Binding;
        Layer {
            block: Block::Shell(super::super::catalog::ShellLook {
                sink: 0.0,
                tint: bevy::math::Vec4::ZERO,
                rim: bevy::math::Vec4::ZERO,
                veil: 0.0,
                soil: 0.0,
                progress: false,
                clip_sink: None,
                matte: 0.0,
                shadow: 0.0,
                pulse: None,
            }),
            start: 0.0,
            duration: 1.0,
            curve: None,
            priority: Priority::Critical,
            size: crate::effects::catalog::schema::ValueDef {
                bind: Binding::Const,
                scale: 1.0,
            },
            size_curve: None,
            ramp_curve: None,
            size_jitter: 0.0,
            radius: None,
            placements: Vec::new(),
            clip_to_line: false,
            held: true,
            exit: 0.3,
            strength,
            lasts: None,
        }
    }

    #[test]
    fn a_bound_strength_scales_the_intensity_down_to_its_floor() {
        use crate::effects::catalog::schema::{Binding, StrengthDef};
        let layer = shell_layer;
        let bound = |ratio: f32| BoundValues::default().with(Binding::BarrierRatio, ratio);
        assert_eq!(layer_strength(&layer(None), &bound(0.2)), 1.0);
        let barrier = layer(Some(StrengthDef {
            bind: Binding::BarrierRatio,
            floor: 0.4,
            span: 1.0,
            size: false,
        }));
        assert!((layer_strength(&barrier, &bound(1.0)) - 1.0).abs() < 1e-6);
        assert!((layer_strength(&barrier, &bound(0.5)) - 0.7).abs() < 1e-6);
        assert!((layer_strength(&barrier, &bound(0.0)) - 0.4).abs() < 1e-6);
        assert!(
            (layer_strength(&barrier, &bound(3.0)) - 1.0).abs() < 1e-6,
            "the value is read as a fraction"
        );
        assert_eq!(
            layer_size_strength(&barrier, &bound(0.5)),
            1.0,
            "a strength without `size` leaves the size alone"
        );
    }

    #[test]
    fn a_strength_over_a_span_reaches_one_at_the_span_and_can_scale_the_size() {
        use crate::effects::catalog::schema::{Binding, StrengthDef};
        let grip = Layer {
            strength: Some(StrengthDef {
                bind: Binding::LinkLength,
                floor: 0.0,
                span: 0.5,
                size: true,
            }),
            ..shell_layer(None)
        };
        let length = |value: f32| BoundValues::default().with(Binding::LinkLength, value);
        assert_eq!(
            layer_strength(&grip, &length(0.0)),
            0.0,
            "a touching tether"
        );
        assert!((layer_strength(&grip, &length(0.25)) - 0.5).abs() < 1e-6);
        assert_eq!(layer_strength(&grip, &length(0.5)), 1.0);
        assert_eq!(
            layer_strength(&grip, &length(7.0)),
            1.0,
            "at any longer range"
        );
        assert!((layer_size_strength(&grip, &length(0.1)) - 0.2).abs() < 1e-6);
    }

    #[test]
    fn no_card_sorts_before_a_darkening_card() {
        for depth in [
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::MAX,
            1.0e30,
            -3.0,
        ] {
            let sorted = sort_depth(depth);
            assert!(sorted.is_finite(), "{depth} sorts at {sorted}");
            assert!(
                sorted.total_cmp(&DARKENING_DEPTH).is_lt(),
                "{depth} sorts at {sorted}, not below the darkening cards"
            );
        }
        assert_eq!(sort_depth(-3.0), -3.0, "an ordinary depth is kept");
        assert_eq!(sort_depth(f32::NAN), 0.0);
    }

    fn ribbon(travel: f32, tail_delay: Option<f32>) -> RibbonLook {
        RibbonLook {
            element: ElementRef {
                first_layer: 0,
                frames: 1,
                duration_secs: None,
            },
            ramp: super::super::catalog::RampId(0),
            ground: false,
            repeat: 1.0,
            scroll: 0.0,
            travel,
            tail_delay,
            taper: (0.1, 0.1),
            height: 0.0,
            soft_depth: 0.0,
            erosion: None,
            sort_bias: 0.0,
            shape: CardShape::Radial,
            breakup: None,
            trail: None,
        }
    }

    #[test]
    fn a_trailing_ribbon_rides_its_line_with_its_life() {
        let slug = RibbonLook {
            trail: Some(0.5),
            ..ribbon(0.0, None)
        };
        assert_eq!(
            ribbon_span(&slug, 6.0, 0.0, 0.0),
            (0.0, 0.0),
            "at the muzzle"
        );
        let (tail, head) = ribbon_span(&slug, 6.0, 0.0, 0.05);
        assert!(
            tail.abs() < 1e-6 && (head - 0.3).abs() < 1e-5,
            "never behind the start"
        );
        let (tail, head) = ribbon_span(&slug, 6.0, 0.0, 0.5);
        assert!(
            (tail - 2.5).abs() < 1e-5 && (head - 3.0).abs() < 1e-5,
            "half way, half a unit long: {tail}..{head}"
        );
        let (tail, head) = ribbon_span(&slug, 6.0, 0.0, 1.5);
        assert!(
            (tail - 5.5).abs() < 1e-5 && (head - 6.0).abs() < 1e-5,
            "held at the end"
        );
    }

    #[test]
    fn a_ribbon_races_out_then_sweeps_and_shrinks_into_its_end() {
        assert_eq!(
            ribbon_span(&ribbon(0.0, None), 6.0, 0.3, 0.0),
            (0.0, 6.0),
            "no travel"
        );
        assert_eq!(
            ribbon_span(&ribbon(0.0, Some(0.1)), 6.0, 0.3, 0.0),
            (0.0, 6.0),
            "without travel the tail stays"
        );
        let racing = ribbon(10.0, Some(0.2));
        assert_eq!(
            ribbon_span(&racing, 6.0, 0.0, 0.0),
            (0.0, 0.0),
            "nothing at once"
        );
        let (tail, head) = ribbon_span(&racing, 6.0, 0.1, 0.0);
        assert!(
            tail.abs() < 1e-6 && (head - 1.0).abs() < 1e-5,
            "head out 1 unit"
        );
        let (tail, head) = ribbon_span(&racing, 6.0, 0.5, 0.0);
        assert!(
            (tail - 3.0).abs() < 1e-5 && (head - 5.0).abs() < 1e-5,
            "a segment sweeping: {tail}..{head}"
        );
        let (tail, head) = ribbon_span(&racing, 6.0, 1.0, 0.0);
        assert!(
            (tail - 6.0).abs() < 1e-5 && (head - 6.0).abs() < 1e-5,
            "shrunk into the end"
        );
        let (tail, head) = ribbon_span(&ribbon(10.0, None), 6.0, 5.0, 0.0);
        assert!(tail.abs() < 1e-6 && (head - 6.0).abs() < 1e-5, "held whole");
    }

    /// Fog plan Amendment 1: only the cut at the viewer's sight is flagged to be judged on the
    /// ground behind a card. A card's own window along its event line (a beam cut to its ends)
    /// keeps no flag, so it renders as before, whether or not a fog cut is also set; no cut at
    /// all keeps none either.
    #[test]
    fn only_a_selected_fog_cut_is_flagged_to_be_judged_on_the_ground() {
        let line_window: LineClip = [1.0, 0.0, 2.0, 9.0];
        let fog: LineClip = [0.0, 1.0, -3.0, 4.0];
        assert_eq!(
            with_fog(NO_CLIP, fog, 0.0),
            fog,
            "premise: the fog cut is selected"
        );
        assert_eq!(fog_clip_flag(NO_CLIP, fog), FLAG_FOG_CLIP);
        assert_ne!(
            with_fog(NO_CLIP, fog, 0.6),
            NO_CLIP,
            "premise: a feathered fog cut is selected and still cuts (note N-2)"
        );
        assert_eq!(
            with_fog(line_window, fog, 0.6),
            line_window,
            "premise: the line window wins"
        );
        assert_eq!(
            fog_clip_flag(line_window, fog),
            0,
            "a line window is not flagged"
        );
        assert_eq!(fog_clip_flag(line_window, NO_CLIP), 0);
        assert_eq!(fog_clip_flag(NO_CLIP, NO_CLIP), 0, "no cut, no flag");
    }

    #[test]
    fn a_line_clip_window_spans_the_line_from_its_start_to_its_end() {
        let line = WorldLine::whole(Vec3::new(2.0, 1.0, 3.0), Vec3::new(2.0, 1.0, 11.0));
        let [x, z, min, max] = line_clip_window(line);
        assert!(x.abs() < 1e-6 && (z - 1.0).abs() < 1e-6, "along +z");
        assert!((min - 3.0).abs() < 1e-5 && (max - 11.0).abs() < 1e-5);
        let point = Vec3::new(2.0, 0.0, 3.0);
        assert!(((Vec2::new(point.x, point.z).dot(Vec2::new(x, z))) - min).abs() < 1e-5);
        let vertical = WorldLine::whole(Vec3::ZERO, Vec3::new(0.0, 4.0, 0.0));
        assert_eq!(
            line_clip_window(vertical),
            NO_CLIP,
            "no horizontal length, no clip"
        );
    }

    #[test]
    fn a_standing_card_at_a_line_end_is_fitted_whole_inside_the_line() {
        let line = WorldLine::whole(Vec3::new(2.0, 0.0, 1.0), Vec3::new(2.0, 0.0, 9.0));
        let middle = Vec3::new(2.0, 0.0, 5.0);
        assert_eq!(
            fit_inside_line(line, middle, 0.9),
            (middle, 0.9),
            "a card that fits is unchanged"
        );
        // At the first point: half as wide, spanning from the start to its old far edge.
        let (position, extent) = fit_inside_line(line, Vec3::new(2.0, 0.0, 1.0), 0.9);
        assert!((extent - 0.45).abs() < 1e-6, "{extent}");
        assert!(
            position.distance(Vec3::new(2.0, 0.0, 1.45)) < 1e-5,
            "{position}"
        );
        // Near the last point, 0.3 short of it: it keeps its far edge 0.9 behind its point.
        let (position, extent) = fit_inside_line(line, Vec3::new(2.0, 0.0, 8.7), 0.9);
        assert!((extent - 0.6).abs() < 1e-6, "{extent}");
        assert!(
            (position.z - 8.4).abs() < 1e-5 && (position.z - extent - 7.8).abs() < 1e-5,
            "{position}"
        );
        // Never wider than a short line.
        let short = WorldLine::whole(Vec3::ZERO, Vec3::new(0.6, 0.0, 0.0));
        let (position, extent) = fit_inside_line(short, Vec3::ZERO, 0.9);
        assert!((extent - 0.3).abs() < 1e-6 && (position.x - 0.3).abs() < 1e-6);
        // A line without horizontal length leaves the card alone.
        let vertical = WorldLine::whole(Vec3::ZERO, Vec3::Y);
        assert_eq!(
            fit_inside_line(vertical, Vec3::ZERO, 0.9),
            (Vec3::ZERO, 0.9)
        );
    }

    #[test]
    fn a_partly_seen_line_is_clipped_to_the_seen_run_around_each_instance() {
        let mut line = WorldLine::whole(Vec3::new(0.0, 0.0, 0.0), Vec3::new(8.0, 0.0, 0.0));
        assert_eq!(
            seen_clip_window(line, 1.0, Vec2::new(3.0, 0.0)),
            line_clip_window(line),
            "a wholly seen line keeps its whole window"
        );
        // Points 0..=3 fogged, 4..=6 seen, 7 fogged, 8 seen.
        line.seen = 0b1_0111_0000;
        let [_, _, min, max] = seen_clip_window(line, 1.0, Vec2::new(5.2, 0.3));
        assert!(
            (min - 3.5).abs() < 1e-5 && (max - 6.5).abs() < 1e-5,
            "{min} {max}"
        );
        let [_, _, min, max] = seen_clip_window(line, 1.0, Vec2::new(8.0, 0.0));
        assert!(
            (min - 7.5).abs() < 1e-5 && (max - 8.0).abs() < 1e-5,
            "the end point keeps the line's end: {min} {max}"
        );
        line.seen = 0b0_0000_0111;
        let [_, _, min, max] = seen_clip_window(line, 1.0, Vec2::new(-0.4, 0.0));
        assert!(
            min.abs() < 1e-5 && (max - 2.5).abs() < 1e-5,
            "the first point keeps the line's start"
        );
        assert_eq!(
            seen_clip_window(line, 0.0, Vec2::ZERO),
            line_clip_window(line),
            "no spacing bound: the whole window"
        );
    }

    #[test]
    fn spreading_cards_move_outward_and_ease_out() {
        assert_eq!(spread_offset(0.0, Vec3::X, 0.5, 1), Vec3::ZERO);
        let half = spread_offset(1.0, Vec3::new(0.0, 0.0, 2.0), 0.5, 1);
        let end = spread_offset(1.0, Vec3::new(0.0, 0.0, 2.0), 1.0, 1);
        assert!(
            (end - Vec3::Z).length() < 1e-6,
            "the whole spread along the placed offset"
        );
        assert!(
            (half.z - 0.75).abs() < 1e-6,
            "eased out: three quarters at half life"
        );
        let from_anchor = spread_offset(1.0, Vec3::ZERO, 1.0, 9);
        assert!((from_anchor.length() - 1.0).abs() < 1e-5 && from_anchor.y.abs() < 1e-6);
    }

    #[test]
    fn breakup_gives_every_instance_its_own_noise_phase() {
        let breakup = Breakup {
            noise_layer: 5,
            scale: 2.0,
            amount: 0.4,
            softness: 0.1,
            shade: 0.3,
        };
        let a = Surface::of(Some(&breakup), 1);
        let b = Surface::of(Some(&breakup), 2);
        assert_ne!(a.offset, b.offset, "phases differ per instance");
        assert!(a.offset.iter().all(|value| (0.0..1.0).contains(value)));
        assert_eq!(a.layer, 5);
        let card = a.card();
        assert_eq!(card.noise_layer, 5);
        assert!((card.noise_amount - 0.4).abs() < f32::EPSILON);
        let none = Surface::of(None, 1).decal();
        assert_eq!(none.noise_layer, NO_NOISE);
        assert!(none.noise_amount.abs() < f32::EPSILON);
        assert!((none.softness - DEFAULT_SOFTNESS).abs() < f32::EPSILON);
    }

    #[test]
    fn variant_sets_pick_one_whole_variant_and_flipbooks_none() {
        let variants = ElementRef {
            first_layer: 10,
            frames: 4,
            duration_secs: None,
        };
        let picks: std::collections::BTreeSet<u32> = (0..64)
            .filter_map(|seed| variant_frame(&variants, seed))
            .map(|(a, b, mix)| {
                assert_eq!(a, b);
                assert!(mix.abs() < f32::EPSILON);
                a
            })
            .collect();
        assert_eq!(picks, (10..14).collect(), "every variant is used");
        let flipbook = ElementRef {
            duration_secs: Some(1.0),
            ..variants
        };
        assert!(variant_frame(&flipbook, 3).is_none());
        let still = ElementRef {
            frames: 1,
            ..variants
        };
        assert!(variant_frame(&still, 3).is_none());
    }

    #[test]
    fn mirror_never_rolls_and_fixed_never_mirrors() {
        let mut mirrored = 0;
        for seed in 0..64 {
            let (roll, flags) = roll_and_mirror(RotationDef::Mirror, seed);
            assert!(roll.abs() < f32::EPSILON);
            mirrored += flags & FLAG_MIRROR;
            assert_eq!(roll_and_mirror(RotationDef::Fixed, seed), (0.0, 0));
            let (roll, _) = roll_and_mirror(RotationDef::Random, seed);
            assert!((0.0..std::f32::consts::TAU).contains(&roll));
            assert_eq!(
                roll_and_mirror(RotationDef::Together, seed),
                roll_and_mirror(RotationDef::Random, seed),
                "a shared roll is drawn as a random one, from the instance's seed"
            );
        }
        assert!(
            mirrored > 16 && mirrored < 48,
            "about half are mirrored: {mirrored}"
        );
    }

    /// Note N-2 of plan `2026-12-02-small-fixes-round` (B-132): a fog window drawn with a
    /// feather is moved inward so the decal's fade, `CLIP_FEATHER_OUTSIDE` of which lies beyond
    /// the drawn end, never passes the window the fog allows (the cut's threshold), at either
    /// end, for any axis, threshold and feather; and the sprites' fade, inside the drawn window,
    /// stays inside it too. A layer's own clip, no fog and an unfeathered fog (a shot's) keep
    /// their window and the layer's own feather.
    #[test]
    fn the_moved_fog_window_never_passes_the_threshold() {
        let mut state = 0x0B13_2F06;
        for _ in 0..4096 {
            let turn = uniform(&mut state, 0.0, std::f32::consts::TAU);
            let threshold = uniform(&mut state, -300.0, 300.0);
            let far = threshold + uniform(&mut state, 2.0, 60.0);
            let feather = uniform(&mut state, 0.005, 2.0);
            let own = uniform(&mut state, 0.005, 0.5);
            let fog = [turn.cos(), turn.sin(), threshold, far];
            let (drawn, used) = decal_window(NO_CLIP, fog, feather, own);
            assert_eq!(used.to_bits(), feather.to_bits());
            assert_eq!(drawn, with_fog(NO_CLIP, fog, feather));
            assert_eq!(drawn[..2], fog[..2], "the axis is kept");
            let slack = 1e-4 * threshold.abs().max(far.abs()).max(1.0);
            let outside = CLIP_FEATHER_OUTSIDE * used;
            assert!(
                drawn[2] - outside >= threshold - slack,
                "the near fade starts at or past the threshold: {drawn:?} {used}"
            );
            assert!(
                drawn[3] + outside <= far + slack,
                "the far fade ends within the window: {drawn:?} {used}"
            );
            assert!(drawn[2] > threshold && drawn[3] < far, "{drawn:?}");
        }
        let fog = [1.0, 0.0, 3.0, 9.0];
        let own_clip = [0.0, 1.0, -2.0, 2.0];
        assert_eq!(decal_window(own_clip, fog, 0.6, 0.02), (own_clip, 0.02));
        assert_eq!(decal_window(NO_CLIP, NO_CLIP, 0.6, 0.02), (NO_CLIP, 0.02));
        assert_eq!(decal_window(NO_CLIP, fog, 0.0, 0.02), (fog, 0.02));
        assert_eq!(fog_window(NO_CLIP, 0.6), NO_CLIP);
    }

    /// [`CLIP_FEATHER_OUTSIDE`] is the share `decal.wgsl` draws beyond a clip's end.
    #[test]
    fn clip_feather_outside_mirrors_the_decal_shader() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/shaders/effects/decal.wgsl");
        let shader = std::fs::read_to_string(&path).expect("the decal shader is readable");
        let line = shader
            .lines()
            .find(|line| line.starts_with("const CLIP_FEATHER_OUTSIDE: f32 = "))
            .expect("decal.wgsl declares CLIP_FEATHER_OUTSIDE");
        let value: f32 = line
            .trim_start_matches("const CLIP_FEATHER_OUTSIDE: f32 = ")
            .trim_end_matches(';')
            .parse()
            .expect("a float literal");
        assert_eq!(value.to_bits(), CLIP_FEATHER_OUTSIDE.to_bits());
    }
}
