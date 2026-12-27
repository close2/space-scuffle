//! The names of the two players of a network match.
//!
//! # Responsibility
//! [`Players`] keeps who plays in which slot and what the screens call them. [`fit_names`] keeps
//! those names, and the one being typed, to letters this computer can draw, borrowing a font of the
//! system for the others. [`follow_text_field`] lets the player compose a name with the system's
//! input method, which Chinese, Japanese and Korean need.
//!
//! # Invariants
//! - A name is the other machine's data: it is here only after [`shown_name`], as one bounded line,
//!   and is drawn as plain text.
//! - Names are presentation: they never reach the world, its checksum or the content identity.
//! - A letter that cannot be drawn is left out, and a player none of whose letters can is called by
//!   their part in the match, so no empty boxes stand where a name is.

use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use bevy_egui::EguiContexts;
use lockstep::{MatchSetup, Seat};
use sim_types::PlayerId;

use super::entry::NAME_CHARACTERS;
use super::view::{shown_name, Role};
use super::NetScreens;
use crate::battle_hud::look::HudFonts;
use crate::skirmish::{SetupPhase, SkirmishSetup};

/// One bit for each letter of a name.
type Letters = u32;
const _: () = assert!(NAME_CHARACTERS <= Letters::BITS as usize);

/// A player as the screens name them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Named {
    /// The player in the match.
    pub player: PlayerId,
    role: Role,
    /// The name in full.
    full: String,
    /// The letters of `full` that are left out, the first in the lowest bit.
    left_out: Letters,
    shown: String,
}

impl Named {
    pub(super) fn new(seat: &Seat, role: Role) -> Self {
        let full = shown_name(&seat.name);
        Self {
            player: seat.slot.id(),
            role,
            shown: full.clone(),
            left_out: 0,
            full,
        }
    }

    /// The name, without what cannot be drawn here.
    #[must_use]
    pub fn shown(&self) -> &str {
        &self.shown
    }

    /// Leaves out the letters that `draws` refuses. Allocates only when those are others than
    /// before.
    fn fit(&mut self, draws: impl Fn(char) -> bool) {
        let mut left_out = 0;
        for (index, letter) in self.full.chars().enumerate() {
            left_out |= Letters::from(!draws(letter)) << index;
        }
        if left_out == self.left_out {
            return;
        }
        self.left_out = left_out;
        let letters = self.full.chars().enumerate();
        let kept: String = letters
            .filter(|(index, _)| left_out & (1 << index) == 0)
            .map(|(_, letter)| letter)
            .collect();
        let words: Vec<&str> = kept.split_whitespace().collect();
        self.shown = words.join(" ");
        if self.shown.trim_matches('…').is_empty() {
            self.shown = match self.role {
                Role::Host => "Host".into(),
                Role::Guest => "Guest".into(),
            };
        }
    }
}

/// The two players of a match, agreed on or asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Players {
    /// The player at this machine.
    pub own: Named,
    /// The other one.
    pub peer: Named,
}

impl Players {
    /// The players of `setup`, seen from the side that is `role`.
    #[must_use]
    pub fn of(setup: &MatchSetup, role: Role) -> Self {
        let host = Named::new(&setup.host, Role::Host);
        let guest = Named::new(&setup.guest, Role::Guest);
        match role {
            Role::Host => Self {
                own: host,
                peer: guest,
            },
            Role::Guest => Self {
                own: guest,
                peer: host,
            },
        }
    }

    /// As [`Named::fit`], for both.
    pub(super) fn fit(&mut self, draws: impl Fn(char) -> bool) {
        self.own.fit(&draws);
        self.peer.fit(&draws);
    }
}

/// Looks for the letters of the names on screen that the game lacks, and leaves out of the players'
/// names what cannot be drawn.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub(in crate::skirmish) fn fit_names(
    mut contexts: EguiContexts<'_, '_>,
    mut fonts: ResMut<'_, HudFonts>,
    mut net: ResMut<'_, NetScreens>,
    setup: Res<'_, SkirmishSetup>,
) {
    let is_typing = setup.phase() == SetupPhase::Open;
    if !is_typing && !net.is_on() {
        return;
    }
    // `lab_ui_system` reports a live window without a context.
    let Some(ctx) = contexts.try_ctx_mut() else {
        return;
    };
    let net = &mut *net;
    if is_typing {
        fonts.seek(ctx, &net.entry.name);
        net.entry.lacks_letters = fonts.lacks(ctx, &net.entry.name);
    }
    if let Some(guest) = net.view.guest_mut() {
        fonts.seek(ctx, &guest.full);
        guest.fit(|letter| fonts.draws(ctx, letter));
    }
    let offered = net.offer.as_mut().and_then(|offer| offer.players.as_mut());
    for players in net.players.iter_mut().chain(offered) {
        for named in [&players.own, &players.peer] {
            fonts.seek(ctx, &named.full);
        }
        players.fit(|letter| fonts.draws(ctx, letter));
    }
}

/// Turns the system's input method on while a text field has the keyboard, and puts its window at
/// the text cursor. It stays off otherwise, because it would swallow the keys of the match.
pub(in crate::skirmish) fn follow_text_field(
    mut contexts: EguiContexts<'_, '_>,
    mut windows: Query<'_, '_, &mut Window, With<PrimaryWindow>>,
) {
    let Ok(mut window) = windows.get_single_mut() else {
        return;
    };
    let Some(ctx) = contexts.try_ctx_mut() else {
        return;
    };
    let field = ctx.output(|output| output.ime);
    if window.ime_enabled != field.is_some() {
        window.ime_enabled = field.is_some();
    }
    if let Some(field) = field {
        let scale = ctx.pixels_per_point() / window.scale_factor();
        let at = field.cursor_rect.left_bottom() * scale;
        let at = Vec2::new(at.x, at.y);
        if window.ime_position != at {
            window.ime_position = at;
        }
    }
}
