//! The question before a player gives up the way back into an interrupted match.
//!
//! # Responsibility
//! [`Parting`] is what the player is asked about once more, and [`NetScreens`] keeps the question:
//! on the setup screen and on the loading screen, which both draw its [`Sign`]. A match that runs or
//! waits for the other player is asked about in the match menu instead
//! ([`Leaving`](super::view::Leaving)).
//!
//! # Invariants
//! - Nothing that ends an interrupted match works by one press.
//! - The question goes with what it is about: when the match goes on, when the way back has ended,
//!   or when the match is not offered any more.

use super::view::{NetButton, Sign, LEAVE_NOTE};
use super::NetScreens;

/// A way out of an interrupted match.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Parting {
    /// Leaving the way back for the setup screen.
    Leave,
    /// Leaving it and the game.
    Exit,
    /// Giving up the match the setup screen offers.
    GiveUp,
}

impl NetScreens {
    /// Asks the player whether they mean `parting`.
    pub fn ask_about(&mut self, parting: Parting) {
        self.parting = Some(parting);
        self.next = None;
    }

    /// Takes the question back: the player stays with the match.
    pub fn keep_match(&mut self) {
        self.parting = None;
        self.next = None;
    }

    /// What the player is asked about, while it can still be done.
    #[must_use]
    pub fn parting(&self) -> Option<Parting> {
        let is_open = match self.parting {
            Some(Parting::Leave | Parting::Exit) => self.is_coming_back() && !self.is_over(),
            Some(Parting::GiveUp) => self.offers_way_back(),
            None => false,
        };
        if is_open {
            self.parting
        } else {
            None
        }
    }

    /// The question on screen, if there is one.
    #[must_use]
    pub fn parting_sign(&self) -> Option<Sign> {
        let parting = self.parting()?;
        let peer = match parting {
            Parting::GiveUp => self.offered_peer(),
            Parting::Leave | Parting::Exit => self.peer(),
        };
        let mut lines = vec![LEAVE_NOTE.to_owned()];
        let (title, buttons): (_, &[NetButton]) = match parting {
            Parting::Leave => (
                format!("Leave the match with {peer}?"),
                &[NetButton::YesLeave, NetButton::Keep],
            ),
            Parting::Exit => (
                format!("Leave the match with {peer} and exit the game?"),
                &[NetButton::YesExit, NetButton::Keep],
            ),
            Parting::GiveUp => {
                lines = vec!["If you give it up, it ends for good and has no winner.".into()];
                if self.next.is_some() {
                    let one = "You can only be in one match with another player at a time.";
                    lines.insert(0, one.into());
                }
                lines.extend(self.unheard_note());
                (
                    format!("Give up the match with {peer}?"),
                    &[NetButton::YesGiveUp, NetButton::Keep],
                )
            }
        };
        Some(Sign {
            title,
            lines,
            buttons,
            ..Sign::default()
        })
    }
}
