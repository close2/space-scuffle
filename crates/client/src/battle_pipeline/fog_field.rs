//! One fog level per map cell, the form the world view's fog of war is drawn from (plan
//! `2026-12-02-fog-of-war-presentation` D-1, D-7).
//!
//! # Responsibility
//! Owns [`FogField`]: per map cell, row-major, the **target** brightness level of the cell's
//! [`VisibilityState`] for the viewer, as [`FogLevels`] says (the levels are data,
//! `assets/catalog/fog_of_war.ron`, read by [`crate::fog_of_war::look`]), and the **shown** level
//! the cell is drawn at, which fades toward its target over the look's `fade_seconds`
//! ([`FogField::ease`]). The terrain samples the shown levels as a filtered `R8Unorm` texture
//! (`fog_of_war.wgsl`), uploaded in place by the render world whenever [`FogField::generation`]
//! moves ([`crate::fog_of_war::upload`]), and the minimap darkens its cells by the same shown
//! levels (`minimap::refresh_minimap_fog`), so the two views draw one fog.
//!
//! # How it fits
//! [`BattleFog`] stays the single reader of the viewer's `PlayerView`; the field reads only
//! [`BattleFog::cell_states`] and [`BattleFog::session`], so it can know nothing the view did not
//! say. It lives in the pipeline beside the fog, below the HUD and the minimap, which may read it
//! and never the reverse. It exists only under
//! [`BattleProfile::Player`](crate::battle_presentation::BattleProfile::Player); the sandbox, the
//! editor and the headless check have none, so their terrain is drawn as it is.
//!
//! Creep (fog plan D-9; creep plan WP8) needs no mask from this field: the terrain draws only
//! the creep the view says the viewer knows
//! ([`CreepCoverage`](super::creep_coverage::CreepCoverage)), composed before lighting, so this
//! field's darkening, applied after lighting, dims remembered creep like the ground under it.
//!
//! # Invariants
//! - The targets are rebuilt only when the fog was refilled or closed, or the map's size or the
//!   levels moved; [`FogField::rebuilds`] counts them.
//! - A cell's target is the visible level only where the view says `Visible`.
//! - It fails closed: with no view written, or a view of another size, every target is the
//!   unexplored level.
//! - A shown level moves only toward its target, never past it, only while the clock runs, and
//!   reaches it within `fade_seconds` plus one frame. A new session, map size or set of levels
//!   shows its targets at once. [`FogField::generation`] moves whenever a shown level may have
//!   changed.
//! - After the first rebuild of a session, rebuilding and fading allocate nothing.

use bevy::prelude::*;
use sim_types::VisibilityState;

use super::commands::SessionGeneration;
use super::fog::BattleFog;

/// The byte each visibility state is drawn at, `0` black and `255` the ground as lit.
///
/// A loaded value keeps `unexplored < fogged < visible`, so the terrain shader can tell the
/// states apart from the level alone ([`crate::fog_of_war::look::FogOfWarLook`] checks it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FogLevels {
    /// Level of a cell the viewer sees now.
    pub visible: u8,
    /// Level of a cell the viewer saw and does not see now.
    pub fogged: u8,
    /// Level of a cell the viewer never saw.
    pub unexplored: u8,
}

impl FogLevels {
    /// The level of `state`.
    #[must_use]
    pub const fn of(self, state: VisibilityState) -> u8 {
        match state {
            VisibilityState::Visible => self.visible,
            VisibilityState::Fogged => self.fogged,
            VisibilityState::Unexplored => self.unexplored,
        }
    }
}

/// What a rebuild was made from: the fog's refill count and number of states (closing the fog
/// empties its states without a refill), the map's size in cells and the levels.
type FieldKey = (u64, usize, UVec2, FogLevels);

/// What the shown levels belong to: the session the fog was written for, the map's size and the
/// levels. A change of any of them shows the new levels at once instead of fading to them (D-10:
/// a new session starts with a fresh picture).
type ShownBasis = (Option<SessionGeneration>, UVec2, FogLevels);

/// The viewer's fog level of every map cell, row-major with the map's width as stride.
///
/// Each cell has two levels: its **target**, the level of the state the view gives it, and the
/// level it is **shown** at, which eases toward the target over the look's fade time (plan
/// `2026-12-02-fog-of-war-presentation` D-7). The terrain and the minimap draw the shown levels;
/// the map billboards and the snapshot images, which appear and vanish with the state itself,
/// read the target ([`Self::target_at`]).
#[derive(Resource, Debug, Default)]
pub struct FogField {
    /// Map width and height in cells; zero before the first rebuild.
    size: UVec2,
    /// The level of each cell's state, as the view gives it.
    targets: Vec<u8>,
    /// The level each cell is drawn at, easing toward its target.
    shown: Vec<u8>,
    /// What the targets were last built from.
    key: Option<FieldKey>,
    /// What the shown levels belong to.
    basis: Option<ShownBasis>,
    /// Whether some cell's shown level differs from its target.
    fading: bool,
    /// Moves whenever the shown levels may have changed, so the render world and the minimap
    /// copy them only then.
    generation: u64,
    /// How many times the targets were rebuilt.
    rebuilds: u64,
    /// How many fade steps moved some shown level (evidence for the steady-state tests).
    fade_steps: u64,
}

impl FogField {
    /// Map width and height in cells that [`Self::levels`] covers; zero before the first rebuild.
    #[must_use]
    pub const fn size(&self) -> UVec2 {
        self.size
    }

    /// The level every cell is drawn at, row-major with [`Self::size`]'s width as stride: the
    /// target of its state, or on the way to it while the cell fades (D-7). Empty before the
    /// first rebuild.
    #[must_use]
    pub fn levels(&self) -> &[u8] {
        &self.shown
    }

    /// The level of every cell's state as the view gives it, row-major like [`Self::levels`].
    #[must_use]
    pub fn targets(&self) -> &[u8] {
        &self.targets
    }

    /// The levels the targets were last built with, or `None` before the first rebuild. A reader
    /// that maps a shown level to its own scale (the minimap's darkening) anchors it on these.
    #[must_use]
    pub fn fog_levels(&self) -> Option<FogLevels> {
        self.key.map(|(.., levels)| levels)
    }

    /// The target level of the cell under the map point `point` (world units, the map plane's x
    /// and y), or `None` off the map or before the first rebuild.
    ///
    /// The snapshot pool reads it to shade an image by its cell's fog (plan
    /// `2026-12-02-fog-of-war-presentation` D-5), and the map billboards to dim themselves
    /// (D-4). Both appear and vanish with their cell's state, so they take its level at once
    /// rather than the fading one, and their materials change only when a state does.
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a point on the map floors to a cell index far below u32::MAX; others are refused first"
    )]
    pub fn target_at(&self, point: Vec2) -> Option<u8> {
        if !(point.x >= 0.0 && point.y >= 0.0) {
            return None;
        }
        let (x, y) = (point.x.floor() as u32, point.y.floor() as u32);
        if x >= self.size.x || y >= self.size.y {
            return None;
        }
        self.targets
            .get(y as usize * self.size.x as usize + x as usize)
            .copied()
    }

    /// Moves whenever the shown levels may have changed; the render world uploads and the
    /// minimap rebuilds its fog when it moves.
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// How many times the targets were rebuilt from the fog.
    #[must_use]
    pub const fn rebuilds(&self) -> u64 {
        self.rebuilds
    }

    /// Whether some cell is still on its way to its target.
    #[must_use]
    pub const fn is_fading(&self) -> bool {
        self.fading
    }

    /// How many fade steps moved some shown level. Evidence for the steady-state tests that a
    /// window held a fade. Not part of the field's interface.
    #[doc(hidden)]
    #[must_use]
    pub const fn fade_steps(&self) -> u64 {
        self.fade_steps
    }

    /// Every growable buffer this field retains, as `(name, address, capacity in elements)`.
    ///
    /// Evidence for the steady-state tests that a rebuild reuses storage. Not part of the
    /// field's interface.
    #[doc(hidden)]
    pub fn retained_buffers(&self) -> impl Iterator<Item = (&'static str, usize, usize)> + '_ {
        [
            (
                "fog_field.targets",
                self.targets.as_ptr().addr(),
                self.targets.capacity(),
            ),
            (
                "fog_field.shown",
                self.shown.as_ptr().addr(),
                self.shown.capacity(),
            ),
        ]
        .into_iter()
    }

    // PERFORMANCE RATIONALE:
    // Why: The view is rewritten up to 25 times a second, and the terrain reads one byte per cell
    // on every fragment it draws.
    // What: A retained byte per cell, rebuilt in place only when the fog's refill count, the
    // map's size or the levels moved; every other frame costs one comparison.
    // Trade-off: One more byte per cell held beside the fog's own copy of the states, so that the
    // fog keeps the states its readers ask about and the GPU gets the levels it draws.
    /// Rebuilds the target levels from `fog` for a map of `size` cells, if anything they depend
    /// on moved.
    ///
    /// Returns whether the targets were rebuilt. `size` is `None` when no battle is committed;
    /// the field then holds nothing. When the fog's states do not cover the map (no view written
    /// yet, or the fog closed), every cell's target is the unexplored level, so an unwritten view
    /// hides rather than shows.
    ///
    /// The shown levels keep fading toward the new targets ([`Self::ease`]), except when the
    /// session, the map's size or the levels changed: then the targets are shown at once.
    pub fn refresh(&mut self, fog: &BattleFog, size: Option<UVec2>, levels: FogLevels) -> bool {
        let size = size.unwrap_or(UVec2::ZERO);
        let key = (fog.refills(), fog.cell_states().len(), size, levels);
        if self.key == Some(key) {
            return false;
        }
        let cells = size.x as usize * size.y as usize;
        let states = fog.cell_states();
        self.targets.clear();
        if states.len() == cells {
            self.targets
                .extend(states.iter().map(|state| levels.of(*state)));
        } else {
            self.targets.resize(cells, levels.unexplored);
        }
        self.size = size;
        self.key = Some(key);
        self.rebuilds += 1;
        let basis = (fog.session(), size, levels);
        if self.basis == Some(basis) && self.shown.len() == cells {
            self.fading = self.shown != self.targets;
        } else {
            // `clone_from` reuses the shown buffer's storage once it holds a map's cells.
            self.shown.clone_from(&self.targets);
            self.basis = Some(basis);
            self.fading = false;
            self.generation += 1;
        }
        true
    }

    // PERFORMANCE RATIONALE:
    // Why: A fade runs on every frame for a quarter of a second after each change of sight, over
    // every cell of the map.
    // What: One pass over the retained bytes, only while some cell differs from its target; a
    // frame without a fade costs one test of a flag.
    // Trade-off: Cells already at their target are visited too during a fade, instead of keeping
    // a list of fading cells that would need its own storage and bookkeeping.
    /// Moves every shown level toward its target by one frame of `dt_seconds` (seconds of the
    /// presentation clock) of a fade that takes `fade_seconds` from black to full sight (D-7).
    ///
    /// Returns whether any shown level moved. With `dt_seconds` zero (the clock paused) nothing
    /// moves; with `fade_seconds` zero every cell reaches its target at once. A level never
    /// passes its target, so each cell moves monotonically, and it reaches the target within
    /// `fade_seconds` plus one frame.
    pub fn ease(&mut self, dt_seconds: f32, fade_seconds: f32) -> bool {
        if !self.fading {
            return false;
        }
        let step = fade_step(dt_seconds, fade_seconds);
        if step == 0 {
            return false;
        }
        let mut fading = false;
        for (shown, target) in self.shown.iter_mut().zip(&self.targets) {
            *shown = ease_level(*target, *shown, step);
            fading |= *shown != *target;
        }
        self.fading = fading;
        self.generation += 1;
        self.fade_steps += 1;
        true
    }
}

/// The most a shown level moves in one frame of `dt_seconds` of a fade that crosses the whole
/// range, `0` to `255`, in `fade_seconds`. Rounded up, so a fade never takes longer than its time
/// plus one frame; `0` for a paused or invalid clock, the whole range for no fade time.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the value is clamped to [0, 255] first"
)]
pub fn fade_step(dt_seconds: f32, fade_seconds: f32) -> u8 {
    // NaN compares as neither greater nor smaller: a clock that is not a number moves nothing,
    // and a fade time that is not a number cuts at once.
    if dt_seconds.is_nan() || dt_seconds <= 0.0 {
        return 0;
    }
    if fade_seconds.is_nan() || fade_seconds <= 0.0 {
        return u8::MAX;
    }
    let step = (f32::from(u8::MAX) * dt_seconds / fade_seconds).ceil();
    step.clamp(1.0, f32::from(u8::MAX)) as u8
}

/// `shown` moved toward `target` by at most `step`, never past it: one cell's fade step, a pure
/// function of its target, its shown level and the frame's step.
#[must_use]
pub const fn ease_level(target: u8, shown: u8, step: u8) -> u8 {
    if shown < target {
        let next = shown.saturating_add(step);
        if next > target {
            target
        } else {
            next
        }
    } else {
        let next = shown.saturating_sub(step);
        if next < target {
            target
        } else {
            next
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "a failed test is a panic")]
mod tests {
    use super::*;
    use crate::battle_pipeline::commands::SessionGeneration;
    use sim_types::{PlayerId, PlayerView, Tick};

    const LEVELS: FogLevels = FogLevels {
        visible: 255,
        fogged: 115,
        unexplored: 13,
    };

    /// A 3 by 2 view on which only cells `(1, 0)` and `(2, 1)` are in sight, at `tick`.
    fn view(tick: u32) -> PlayerView {
        use VisibilityState::{Fogged, Unexplored, Visible};
        PlayerView {
            viewer: PlayerId(0),
            tick: Tick(tick),
            map_width: 3,
            map_height: 2,
            visibility: vec![Fogged, Visible, Unexplored, Unexplored, Fogged, Visible],
            ..PlayerView::default()
        }
    }

    fn refill(fog: &mut BattleFog, view: &PlayerView) {
        fog.refill(SessionGeneration::FIRST, view, std::iter::empty());
    }

    const SIZE: Option<UVec2> = Some(UVec2::new(3, 2));

    /// A point reads the level of the cell it lies in; a point off the map, or any point
    /// before the first rebuild, reads none (plan `2026-12-02-fog-of-war-presentation` WP2).
    #[test]
    fn a_point_reads_the_level_of_its_cell() {
        let mut field = FogField::default();
        assert_eq!(
            field.target_at(Vec2::new(0.5, 0.5)),
            None,
            "nothing built yet"
        );
        let mut fog = BattleFog::default();
        refill(&mut fog, &view(1));
        field.refresh(&fog, SIZE, LEVELS);
        assert_eq!(field.target_at(Vec2::new(0.0, 0.0)), Some(115));
        assert_eq!(field.target_at(Vec2::new(1.99, 0.5)), Some(255));
        assert_eq!(field.target_at(Vec2::new(2.0, 0.999)), Some(13));
        assert_eq!(field.target_at(Vec2::new(2.5, 1.5)), Some(255));
        for off in [
            Vec2::new(-0.01, 0.5),
            Vec2::new(0.5, -0.01),
            Vec2::new(3.0, 0.5),
            Vec2::new(0.5, 2.0),
            Vec2::new(f32::NAN, 0.5),
        ] {
            assert_eq!(field.target_at(off), None, "{off}");
        }
    }

    /// F-3: the bytes are the data's level of each cell's state.
    #[test]
    fn each_cell_holds_the_level_of_its_state() {
        let mut fog = BattleFog::default();
        refill(&mut fog, &view(1));
        let mut field = FogField::default();
        assert!(field.refresh(&fog, SIZE, LEVELS));
        assert_eq!(field.levels(), &[115, 255, 13, 13, 115, 255]);
        assert_eq!(field.size(), UVec2::new(3, 2));
    }

    /// F-3: a cell holds the visible level only where the view says `Visible`.
    #[test]
    fn only_a_visible_cell_holds_the_visible_level() {
        let mut fog = BattleFog::default();
        refill(&mut fog, &view(1));
        let mut field = FogField::default();
        field.refresh(&fog, SIZE, LEVELS);
        for (level, state) in field.levels().iter().zip(fog.cell_states()) {
            assert_eq!(
                *level == LEVELS.visible,
                *state == VisibilityState::Visible,
                "{state:?}"
            );
        }
    }

    /// F-3: the bytes are rebuilt only when the refill count moved, and the count with them.
    #[test]
    fn the_bytes_are_rebuilt_only_when_the_refill_count_moves() {
        let mut fog = BattleFog::default();
        refill(&mut fog, &view(1));
        let mut field = FogField::default();
        assert!(field.refresh(&fog, SIZE, LEVELS));
        let rebuilds = field.rebuilds();
        for _ in 0..3 {
            assert!(!field.refresh(&fog, SIZE, LEVELS), "nothing moved");
        }
        assert_eq!(field.rebuilds(), rebuilds);
        let mut next = view(2);
        next.visibility[0] = VisibilityState::Visible;
        refill(&mut fog, &next);
        assert!(field.refresh(&fog, SIZE, LEVELS));
        assert_eq!(field.rebuilds(), rebuilds + 1);
        assert_eq!(field.targets()[0], 255);
    }

    /// The levels are data: new levels rebuild the bytes with the same states.
    #[test]
    fn new_levels_rebuild_the_bytes() {
        let mut fog = BattleFog::default();
        refill(&mut fog, &view(1));
        let mut field = FogField::default();
        field.refresh(&fog, SIZE, LEVELS);
        let darker = FogLevels {
            fogged: 90,
            ..LEVELS
        };
        assert!(field.refresh(&fog, SIZE, darker));
        assert_eq!(field.levels(), &[90, 255, 13, 13, 90, 255]);
    }

    /// It fails closed: no view, a closed fog or a view of another size reads as unexplored.
    #[test]
    fn an_unwritten_closed_or_mismatched_fog_is_unexplored_everywhere() {
        let mut fog = BattleFog::default();
        let mut field = FogField::default();
        field.refresh(&fog, SIZE, LEVELS);
        assert_eq!(field.levels(), &[13; 6], "no view written");
        refill(&mut fog, &view(1));
        field.refresh(&fog, Some(UVec2::new(4, 2)), LEVELS);
        assert_eq!(field.levels(), &[13; 8], "a view of another size");
        field.refresh(&fog, SIZE, LEVELS);
        assert_eq!(field.levels()[1], 255, "premise: the view is drawn");
        fog.close();
        assert!(field.refresh(&fog, SIZE, LEVELS), "closing is a change");
        assert_eq!(field.levels(), &[13; 6], "a closed fog");
        field.refresh(&fog, None, LEVELS);
        assert!(field.levels().is_empty(), "no battle");
    }

    /// After the first rebuild, rebuilding reuses the same storage.
    #[test]
    fn a_rebuild_reuses_the_bytes() {
        let mut fog = BattleFog::default();
        refill(&mut fog, &view(1));
        let mut field = FogField::default();
        field.refresh(&fog, SIZE, LEVELS);
        let before: Vec<_> = field.retained_buffers().collect();
        for tick in 2..10 {
            refill(&mut fog, &view(tick));
            assert!(field.refresh(&fog, SIZE, LEVELS));
        }
        assert_eq!(field.retained_buffers().collect::<Vec<_>>(), before);
    }

    /// The field after `view(1)`, then a view in which cell 0 (fogged) and cell 2 (unexplored)
    /// turn visible and cell 1 (visible) turns fogged, refreshed: three cells fading.
    fn fading_field() -> (BattleFog, FogField) {
        let mut fog = BattleFog::default();
        refill(&mut fog, &view(1));
        let mut field = FogField::default();
        field.refresh(&fog, SIZE, LEVELS);
        let mut next = view(2);
        next.visibility[0] = VisibilityState::Visible;
        next.visibility[1] = VisibilityState::Fogged;
        next.visibility[2] = VisibilityState::Visible;
        refill(&mut fog, &next);
        assert!(field.refresh(&fog, SIZE, LEVELS), "premise: a new view");
        (fog, field)
    }

    /// F-9 (D-7): a cell turning `Visible` keeps its old level on the frame its state changes,
    /// then rises monotonically and reaches the visible level within `fade_seconds` plus one
    /// frame, for any frame length; a cell leaving sight falls the same way. The other cells
    /// never move.
    #[test]
    fn a_cell_turning_visible_reaches_its_level_within_the_fade_monotonically() {
        const FADE: f32 = 0.25;
        for dt in [1.0 / 144.0, 1.0 / 60.0, 0.04, 0.1, 0.3] {
            let (_, mut field) = fading_field();
            assert_eq!(field.targets(), &[255, 115, 255, 13, 115, 255]);
            assert_eq!(
                field.levels(),
                &[115, 255, 13, 13, 115, 255],
                "not eased yet"
            );
            assert!(field.is_fading());
            let mut previous = field.levels().to_vec();
            let mut elapsed = 0.0_f32;
            while field.is_fading() {
                assert!(field.ease(dt, FADE), "a fading frame moves something");
                elapsed += dt;
                let now = field.levels();
                assert!(
                    now[0] >= previous[0] && now[2] >= previous[2],
                    "rising: {now:?}"
                );
                assert!(now[1] <= previous[1], "falling: {now:?}");
                assert_eq!(&now[3..], &previous[3..], "steady cells stay");
                assert!(
                    elapsed <= FADE + dt + 1e-6,
                    "dt {dt}: still fading at {elapsed}"
                );
                previous.copy_from_slice(now);
            }
            assert_eq!(field.levels(), field.targets(), "dt {dt}");
            if dt < FADE / 2.0 {
                assert!(
                    elapsed > FADE / 2.0,
                    "dt {dt}: a fade, not a cut ({elapsed})"
                );
            }
        }
    }

    /// F-9 (D-7): with the clock paused (or a clock that is not a number) no byte changes and
    /// the generation stays, however many frames pass; the fade resumes with the clock.
    #[test]
    fn with_the_clock_paused_the_bytes_do_not_change() {
        let (_, mut field) = fading_field();
        field.ease(0.04, 0.25);
        let held = field.levels().to_vec();
        let generation = field.generation();
        for dt in [0.0, -0.04, f32::NAN] {
            for _ in 0..10 {
                assert!(!field.ease(dt, 0.25), "dt {dt}");
            }
        }
        assert_eq!(field.levels(), held.as_slice());
        assert_eq!(field.generation(), generation);
        assert!(field.is_fading(), "the fade waits for the clock");
        assert!(field.ease(0.04, 0.25));
        assert_ne!(field.levels(), held.as_slice());
    }

    /// F-9 (D-7, D-8): fading reuses the field's storage, and a settled field costs nothing: no
    /// step, no generation.
    #[test]
    fn a_fade_allocates_nothing_and_a_settled_field_does_not_move() {
        let (mut fog, mut field) = fading_field();
        let before: Vec<_> = field.retained_buffers().collect();
        for tick in 3..30 {
            let mut next = view(tick);
            if tick % 2 == 0 {
                next.visibility[3] = VisibilityState::Visible;
            }
            refill(&mut fog, &next);
            field.refresh(&fog, SIZE, LEVELS);
            for _ in 0..3 {
                field.ease(0.04, 0.25);
            }
        }
        assert_eq!(field.retained_buffers().collect::<Vec<_>>(), before);
        while field.ease(0.04, 0.25) {}
        let generation = field.generation();
        assert!(!field.ease(0.04, 0.25), "nothing to fade");
        assert_eq!(field.generation(), generation);
    }

    /// No fade time cuts at once; a new session, map size or set of levels shows its levels at
    /// once rather than fading from the old picture (D-10).
    #[test]
    fn no_fade_time_or_a_new_session_shows_the_targets_at_once() {
        let (_, mut field) = fading_field();
        assert!(field.ease(0.04, 0.0));
        assert_eq!(field.levels(), field.targets());

        let (mut fog, mut field) = fading_field();
        let generation = field.generation();
        let mut next = view(3);
        next.visibility[0] = VisibilityState::Visible;
        let second = SessionGeneration::FIRST
            .next()
            .expect("invariant: the first session has a successor");
        fog.refill(second, &next, std::iter::empty());
        assert!(field.refresh(&fog, SIZE, LEVELS));
        assert_eq!(field.levels(), field.targets(), "a new session");
        assert!(!field.is_fading());
        assert!(field.generation() > generation);
    }

    /// One cell's step never passes its target, whichever side it comes from.
    #[test]
    fn a_step_never_passes_its_target() {
        assert_eq!(ease_level(200, 100, 41), 141);
        assert_eq!(ease_level(120, 100, 41), 120);
        assert_eq!(ease_level(13, 255, 41), 214);
        assert_eq!(ease_level(13, 30, 41), 13);
        assert_eq!(ease_level(255, 250, 255), 255);
        assert_eq!(ease_level(0, 5, 255), 0);
        assert_eq!(ease_level(90, 90, 41), 90);
        assert_eq!(fade_step(0.04, 0.25), 41, "255 x 0.16 = 40.8, rounded up");
        assert_eq!(fade_step(0.0, 0.25), 0);
        assert_eq!(fade_step(1.0e-6, 0.25), 1, "a running clock always moves");
        assert_eq!(fade_step(1.0, 0.25), 255);
        assert_eq!(fade_step(0.04, 0.0), 255);
    }
}
