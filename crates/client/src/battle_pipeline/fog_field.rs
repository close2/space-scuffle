//! One fog level per map cell, the form the world view's fog of war is drawn from (plan
//! `2026-12-02-fog-of-war-presentation` D-1).
//!
//! # Responsibility
//! Owns [`FogField`]: a row-major byte per map cell, the brightness level of the cell's
//! [`VisibilityState`] for the viewer, as [`FogLevels`] says (the levels are data,
//! `assets/catalog/fog_of_war.ron`, read by [`crate::fog_of_war::look`]). The terrain samples it
//! as a filtered `R8Unorm` texture (`fog_of_war.wgsl`), and the render world uploads it in place
//! whenever [`FogField::generation`] moves ([`crate::fog_of_war::upload`]).
//!
//! # How it fits
//! [`BattleFog`] stays the single reader of the viewer's `PlayerView`; the field reads only
//! [`BattleFog::cell_states`], so it can know nothing the view did not say. It lives in the
//! pipeline beside the fog, below the HUD and the minimap, which may read it and never the
//! reverse. It exists only under
//! [`BattleProfile::Player`](crate::battle_presentation::BattleProfile::Player); the sandbox, the
//! editor and the headless check have none, so their terrain is drawn as it is.
//!
//! The creep package (D-9) masks a creep layer with the same bytes through [`FogField::levels`].
//!
//! # Invariants
//! - The bytes are rebuilt only when the fog was refilled or closed, or the map's size or the
//!   levels moved, and [`FogField::generation`] moves exactly then.
//! - A cell holds the visible level only where the view says `Visible`.
//! - It fails closed: with no view written, or a view of another size, every cell holds the
//!   unexplored level.
//! - After the first rebuild of a session, rebuilding allocates nothing.

use bevy::prelude::*;
use sim_types::VisibilityState;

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

/// The viewer's fog level of every map cell, row-major with the map's width as stride.
#[derive(Resource, Debug, Default)]
pub struct FogField {
    /// Map width and height in cells; zero before the first rebuild.
    size: UVec2,
    /// One level per cell.
    levels: Vec<u8>,
    /// What the bytes were last built from.
    key: Option<FieldKey>,
    /// Moves on every rebuild, so the render world uploads only what changed.
    generation: u64,
}

impl FogField {
    /// Map width and height in cells that [`Self::levels`] covers; zero before the first rebuild.
    #[must_use]
    pub const fn size(&self) -> UVec2 {
        self.size
    }

    /// The level of every cell, row-major with [`Self::size`]'s width as stride. Empty before the
    /// first rebuild.
    #[must_use]
    pub fn levels(&self) -> &[u8] {
        &self.levels
    }

    /// The level of the cell under the map point `point` (world units, the map plane's x and
    /// y), or `None` off the map or before the first rebuild.
    ///
    /// The snapshot pool reads it to shade an image by its cell's fog (plan
    /// `2026-12-02-fog-of-war-presentation` D-5), and the map billboards to dim themselves
    /// (D-4).
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a point on the map floors to a cell index far below u32::MAX; others are refused first"
    )]
    pub fn level_at(&self, point: Vec2) -> Option<u8> {
        if !(point.x >= 0.0 && point.y >= 0.0) {
            return None;
        }
        let (x, y) = (point.x.floor() as u32, point.y.floor() as u32);
        if x >= self.size.x || y >= self.size.y {
            return None;
        }
        self.levels
            .get(y as usize * self.size.x as usize + x as usize)
            .copied()
    }

    /// How many times the bytes were rebuilt; the render world uploads when it moves.
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// Every growable buffer this field retains, as `(name, address, capacity in elements)`.
    ///
    /// Evidence for the steady-state tests that a rebuild reuses storage. Not part of the
    /// field's interface.
    #[doc(hidden)]
    pub fn retained_buffers(&self) -> impl Iterator<Item = (&'static str, usize, usize)> + '_ {
        std::iter::once((
            "fog_field.levels",
            self.levels.as_ptr().addr(),
            self.levels.capacity(),
        ))
    }

    // PERFORMANCE RATIONALE:
    // Why: The view is rewritten up to 25 times a second, and the terrain reads one byte per cell
    // on every fragment it draws.
    // What: A retained byte per cell, rebuilt in place only when the fog's refill count, the
    // map's size or the levels moved; every other frame costs one comparison.
    // Trade-off: One more byte per cell held beside the fog's own copy of the states, so that the
    // fog keeps the states its readers ask about and the GPU gets the levels it draws.
    /// Rebuilds the bytes from `fog` for a map of `size` cells, if anything they depend on moved.
    ///
    /// Returns whether the bytes were rebuilt. `size` is `None` when no battle is committed; the
    /// field then holds nothing. When the fog's states do not cover the map (no view written
    /// yet, or the fog closed), every cell holds the unexplored level, so an unwritten view hides
    /// rather than shows.
    pub fn refresh(&mut self, fog: &BattleFog, size: Option<UVec2>, levels: FogLevels) -> bool {
        let size = size.unwrap_or(UVec2::ZERO);
        let key = (fog.refills(), fog.cell_states().len(), size, levels);
        if self.key == Some(key) {
            return false;
        }
        let cells = size.x as usize * size.y as usize;
        let states = fog.cell_states();
        self.levels.clear();
        if states.len() == cells {
            self.levels
                .extend(states.iter().map(|state| levels.of(*state)));
        } else {
            self.levels.resize(cells, levels.unexplored);
        }
        self.size = size;
        self.key = Some(key);
        self.generation += 1;
        true
    }
}

#[cfg(test)]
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
            field.level_at(Vec2::new(0.5, 0.5)),
            None,
            "nothing built yet"
        );
        let mut fog = BattleFog::default();
        refill(&mut fog, &view(1));
        field.refresh(&fog, SIZE, LEVELS);
        assert_eq!(field.level_at(Vec2::new(0.0, 0.0)), Some(115));
        assert_eq!(field.level_at(Vec2::new(1.99, 0.5)), Some(255));
        assert_eq!(field.level_at(Vec2::new(2.0, 0.999)), Some(13));
        assert_eq!(field.level_at(Vec2::new(2.5, 1.5)), Some(255));
        for off in [
            Vec2::new(-0.01, 0.5),
            Vec2::new(0.5, -0.01),
            Vec2::new(3.0, 0.5),
            Vec2::new(0.5, 2.0),
            Vec2::new(f32::NAN, 0.5),
        ] {
            assert_eq!(field.level_at(off), None, "{off}");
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

    /// F-3: the bytes are rebuilt only when the refill count moved, and the generation with them.
    #[test]
    fn the_bytes_are_rebuilt_only_when_the_refill_count_moves() {
        let mut fog = BattleFog::default();
        refill(&mut fog, &view(1));
        let mut field = FogField::default();
        assert!(field.refresh(&fog, SIZE, LEVELS));
        let generation = field.generation();
        for _ in 0..3 {
            assert!(!field.refresh(&fog, SIZE, LEVELS), "nothing moved");
        }
        assert_eq!(field.generation(), generation);
        let mut next = view(2);
        next.visibility[0] = VisibilityState::Visible;
        refill(&mut fog, &next);
        assert!(field.refresh(&fog, SIZE, LEVELS));
        assert_eq!(field.generation(), generation + 1);
        assert_eq!(field.levels()[0], 255);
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
}
