//! Orders given on the minimap (plan `2026-12-01-minimap` D-7).
//!
//! # Responsibility
//! Turns this frame's [`MinimapIntent`] presses into orders through the **same functions** a
//! world press uses: a right press runs [`issue_pointer_order`](super::issue_pointer_order), the
//! world's right click; a left press with a command mode armed runs
//! [`targeting_press`](super::targeting_press), the world's mode click; a right press with a
//! mode armed cancels the mode. A mode the minimap may not carry out
//! ([`CommandMode::allows_minimap`]: a warp-in, 5.0.14 `AllowMinimap 0`) ignores a left press
//! there and stays armed. Only where the pointer aims differs: the aim is built by
//! [`minimap::pick::aim_at`](crate::minimap::pick::aim_at) from the minimap's retained marks
//! instead of along a world ray.
//!
//! # How it fits
//! Registered by the [`MinimapPlugin`](crate::minimap::MinimapPlugin), so only under the player's
//! profile. Runs in [`BattleSet::CollectIntent`](crate::battle_pipeline::BattleSet::CollectIntent)
//! after the HUD wrote the intent and before the world's pointer system. The world never sees these
//! presses: the pointer is over the HUD, so [`InputOwnership`](crate::input_policy::InputOwnership)
//! denies it the pointer.
//!
//! # Invariants
//! - The world's rules hold: orders only while the battle's controls are open and orders are
//!   open (the match not over), only to the local player's selection, and only at what the
//!   viewer may pick.
//! - An armed Attack aims at the place here, never at the unit or structure whose square lies there,
//!   as it may in the world: an attack-move fights what it meets on the way.
//! - A right press and an armed rally pass over one's own mobile units that carry nobody: one dot
//!   hides the ground of a whole crowd, and a move would become a follow of one soldier.
//! - Runs its O(marks) pick only on a frame with a press; other frames return at once.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use super::command_mode::{orders_open, CommandMode, ShiftKept};
use super::context_order::is_passed_over;
use super::order_marker::OrderMarkers;
use super::{issue_pointer_order, targeting_press, BattleView, PointerAim, PointerFrame};
use crate::battle_pipeline::session::BattleSession;
use crate::battle_selection::BattleSelection;
use crate::minimap::pick::{aim_at, AimSources};
use crate::minimap::{MinimapFrame, MinimapIntent};
use crate::runtime_battle::MapPresentation;
use crate::terrain::TerrainState;

/// Which units a minimap press aims past, at what lies under them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AimPast {
    /// None: a cast, a pickup or a merge names a unit.
    Nothing,
    /// The player's own mobile ones that carry nobody ([`is_passed_over`]).
    Crowd,
    /// Every unit and structure of every player.
    Everyone,
}

impl AimPast {
    /// What a press aims past: `right` for the right button, else the left with `mode` armed.
    const fn of_press(right: bool, mode: CommandMode) -> Self {
        if right {
            return Self::Crowd;
        }
        match mode {
            CommandMode::Rally { .. } => Self::Crowd,
            // An armed Attack goes to the place, not at what stands there: a base's marks hide its
            // ground. An army sent to defend its own base would shoot it down, and one sent to
            // the enemy's would attack that one building and let everything on the way pass.
            CommandMode::AttackMove => Self::Everyone,
            _ => Self::Nothing,
        }
    }
}

/// What a minimap press is resolved against, besides the battle view.
#[derive(SystemParam)]
pub struct MinimapAimInputs<'w> {
    intent: Option<Res<'w, MinimapIntent>>,
    frame: Option<Res<'w, MinimapFrame>>,
    objects: Option<Res<'w, MapPresentation>>,
    terrain: Option<Res<'w, TerrainState>>,
}

impl MinimapAimInputs<'_> {
    /// The aim of a press at map point `point`, or `None` before the minimap has a layout.
    /// `past` names the units it aims past.
    fn aim(
        &self,
        view: &BattleView<'_, '_>,
        session: &BattleSession,
        point: Vec2,
        past: AimPast,
    ) -> Option<PointerAim> {
        let frame = self.frame.as_deref()?;
        let terrain = self.terrain.as_deref()?;
        let world = session.world()?;
        let owner = view.owner()?;
        let sources = AimSources {
            layout: frame.layout()?,
            marks: frame.marks(),
            subjects: frame.subjects(),
            bubbles: &session.frames.presented().bubbles,
            objects: self
                .objects
                .as_deref()
                .map_or(&[], |objects| objects.objects.as_slice()),
            map: &terrain.map,
        };
        Some(aim_at(&sources, point, |id, unit_owner| {
            let passed = match past {
                AimPast::Nothing => false,
                AimPast::Crowd => is_passed_over(world, owner, id),
                AimPast::Everyone => true,
            };
            !passed && BattleView::can_pick(world, owner, id, unit_owner)
        }))
    }
}

/// Issues the orders of this frame's minimap presses.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn collect_minimap_orders(
    inputs: MinimapAimInputs<'_>,
    view: BattleView<'_, '_>,
    selection: Res<'_, BattleSelection>,
    mut session: ResMut<'_, BattleSession>,
    mut markers: OrderMarkers<'_, '_>,
    (mut mode, mut kept): (ResMut<'_, CommandMode>, ResMut<'_, ShiftKept>),
) {
    let Some(intent) = inputs.intent.as_deref().copied() else {
        return;
    };
    let (Some(point), Some(owner)) = (intent.aim_left.or(intent.aim_right), view.owner()) else {
        return;
    };
    if !view.is_open(&session) {
        return;
    }
    if intent.aim_right.is_some() && *mode != CommandMode::Normal {
        *mode = CommandMode::Normal;
        return;
    }
    let past = AimPast::of_press(intent.aim_right.is_some(), *mode);
    let Some(aim) = inputs.aim(&view, &session, point, past) else {
        return;
    };
    let frame = PointerFrame {
        owner,
        shift: intent.shift,
        cursor: None,
    };
    if intent.aim_right.is_some() {
        if !selection.ids().is_empty() && session.world().is_none_or(orders_open) {
            issue_pointer_order(aim, frame, &selection, &mut session, &mut markers);
        }
    } else if *mode != CommandMode::Normal && mode.allows_minimap() {
        // A warp-in is aimed in the world only (5.0.14 `AllowMinimap 0`); the press does nothing
        // and the mode stays armed.
        targeting_press(
            aim,
            frame,
            (&mut mode, &mut kept),
            &selection,
            &mut session,
            &mut markers,
        );
    }
}
