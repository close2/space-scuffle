//! The screens of a match against a player on another machine.
//!
//! # Responsibility
//! Owns [`NetScreens`]: what the player typed ([`entry`]), what they see of the session
//! ([`view`]), and what they asked for ([`NetRequest`]). [`draw`] draws it on the setup screen and
//! over the match. The session itself, its socket and its ticks are not here: [`link`] takes the
//! requests with [`NetScreens::take_request`] and reports with [`NetScreens::observe`].
//!
//! # How it fits
//! ```text
//! Host or Join pressed  -> NetRequest::Host or Join, view Hosting or Joining
//! Phase::Loading        -> view Agreed; the host's match loads at once, the guest's on Accept
//! battle committed      -> `link` begins it, view Playing
//! Phase::Ended          -> before the match began: back to the setup screen with the reason, and a
//!                          host whose guest is gone waits for the next one there;
//!                          afterwards a window over the match that says so
//! leaving in any way    -> NetRequest::Leave or Decline, view Off
//! ```
//!
//! # Invariants
//! - No request is made, and so no socket opened, before the player presses `Host` or `Join`.
//! - Reports count only while [`NetScreens::is_on`]: a session that is still saying goodbye cannot
//!   bring back a screen the player has left.

pub mod addresses;
pub mod draw;
pub mod entry;
pub mod link;
pub mod names;
pub mod view;

use std::collections::VecDeque;
use std::time::Duration;

use bevy::prelude::*;
use lockstep::{EndReason, Phase};

use super::content::SkirmishContent;
use super::{Choices, SetupPhase, SkirmishSetup};
use crate::runtime_battle::loading::MatchLoad;
use addresses::host_addresses;
use entry::{Entry, EntryError, HostRequest, JoinAddress, JoinRequest};
use names::Players;
use view::{AgreedMatch, NetView, Role, SessionReport, Sign, Stand};

/// Whom the setup screen prepares a match against.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Pane {
    /// The computer.
    #[default]
    Computer,
    /// A player who joins this machine.
    Host,
    /// A player who hosts on another machine.
    Join,
}

impl Pane {
    /// All of them, in the order they are offered.
    pub const ALL: [Self; 3] = [Self::Computer, Self::Host, Self::Join];

    /// The words the setup screen offers it with.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Computer => "Against the computer",
            Self::Host => "Host a match",
            Self::Join => "Join a match",
        }
    }
}

/// What the player asked of the session's owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetRequest {
    /// Open a port and wait for a guest.
    Host(HostRequest),
    /// Ask a host.
    Join(JoinRequest),
    /// Tell the host that the offered match is played.
    Accept,
    /// Pause the match, or end the local player's pause.
    SetPaused(bool),
    /// End the session because the agreed match is not played here.
    Decline,
    /// End the session.
    Leave,
}

/// The state of the screens of a network match.
#[derive(Resource, Debug, Default)]
pub struct NetScreens {
    /// What the setup screen shows. Kept between matches.
    pub pane: Pane,
    /// What was typed. Kept between matches.
    pub entry: Entry,
    role: Option<Role>,
    view: NetView,
    /// Whether the guest accepted the offered match.
    accepted: bool,
    /// What this machine hosts, to wait for another guest with.
    hosted: Option<HostRequest>,
    /// Why the last guest is gone, once the host is to wait for another.
    host_again: Option<String>,
    /// Who plays, once the match is agreed.
    players: Option<Players>,
    /// The address a guest asked.
    address: JoinAddress,
    pause_left: Duration,
    /// Whether the local player's surrender waits for its tick.
    surrender_waits: bool,
    requests: VecDeque<NetRequest>,
}

impl NetScreens {
    /// Whether a session is on, from `Host` or `Join` until the player is back in the setup.
    #[must_use]
    pub const fn is_on(&self) -> bool {
        self.role.is_some()
    }

    /// Whether the session has ended and the player has not gone on yet.
    #[must_use]
    pub const fn is_over(&self) -> bool {
        matches!(self.view, NetView::Ended { .. })
    }

    /// Which side this machine is, while a session is on.
    #[must_use]
    pub const fn role(&self) -> Option<Role> {
        self.role
    }

    /// Who plays and what they are called, from the agreement on a match until the session is
    /// left.
    #[must_use]
    pub fn players(&self) -> Option<&Players> {
        self.players.as_ref().filter(|_| self.is_on())
    }

    /// The other player's name.
    fn peer(&self) -> &str {
        let peer = self.players.as_ref().map(|players| players.peer.shown());
        peer.unwrap_or("The other player")
    }

    /// What is kept of the session.
    #[must_use]
    pub const fn view(&self) -> &NetView {
        &self.view
    }

    /// The oldest request not taken yet.
    pub fn take_request(&mut self) -> Option<NetRequest> {
        self.requests.pop_front()
    }

    /// Asks to host the match of `choices`.
    ///
    /// # Errors
    /// Says what the player has to change. Nothing was asked then.
    pub fn host(&mut self, choices: &Choices, content: &SkirmishContent) -> Result<(), EntryError> {
        let request = self.entry.host(choices, content)?;
        self.wait_for_guest(request, None);
        Ok(())
    }

    /// Hosts the match of `request`. `last_guest` says why the one before is gone.
    fn wait_for_guest(&mut self, request: HostRequest, last_guest: Option<String>) {
        let view = NetView::Hosting {
            port: request.port,
            addresses: host_addresses(request.port),
            turned_away: None,
            last_guest,
            quiet: false,
        };
        self.hosted = Some(request.clone());
        self.begin(Role::Host, view, NetRequest::Host(request));
    }

    /// Hosts the same match again if the last guest went away before it began and the player has
    /// done nothing else since.
    fn resume_hosting(&mut self) {
        if let (false, Some(why), Some(request)) =
            (self.is_on(), self.host_again.take(), self.hosted.clone())
        {
            self.wait_for_guest(request, Some(why));
        }
    }

    /// Whether the session ended because the guest went away before the match began, which is no
    /// reason for the host to stop waiting.
    const fn lost_its_guest(&self) -> bool {
        matches!(self.role, Some(Role::Host))
            && matches!(
                self.view,
                NetView::Ended {
                    played: false,
                    reason: EndReason::PeerLeft
                        | EndReason::PeerGaveUp
                        | EndReason::PeerUnplayable
                        | EndReason::Unanswered
                        | EndReason::NotLoaded
                        | EndReason::TimedOut,
                    ..
                }
            )
    }

    /// Asks the typed address for a match.
    ///
    /// # Errors
    /// As [`Self::host`].
    pub fn join(&mut self, choices: &Choices) -> Result<(), EntryError> {
        let request = self.entry.join(choices)?;
        self.address = request.address.clone();
        let view = NetView::Joining {
            address: self.address.to_string(),
        };
        self.begin(Role::Guest, view, NetRequest::Join(request));
        Ok(())
    }

    fn begin(&mut self, role: Role, view: NetView, request: NetRequest) {
        self.role = Some(role);
        self.view = view;
        self.accepted = false;
        self.host_again = None;
        self.players = None;
        self.pause_left = Duration::ZERO;
        self.surrender_waits = false;
        self.requests.push_back(request);
    }

    /// Accepts the offered match, which then loads.
    pub fn accept(&mut self) {
        self.accepted = matches!(self.view, NetView::Agreed { .. });
        if self.accepted {
            self.requests.push_back(NetRequest::Accept);
        }
    }

    /// Ends the session, if one is on, because the agreed match is not played here.
    pub fn decline(&mut self) {
        self.close(NetRequest::Decline);
    }

    /// Ends the session, if one is on.
    pub fn leave(&mut self) {
        self.close(NetRequest::Leave);
    }

    fn close(&mut self, request: NetRequest) {
        if self.role.take().is_some() {
            self.view = NetView::Off;
            self.requests.push_back(request);
        }
    }

    /// Pauses the match, or ends the local player's pause.
    pub fn set_paused(&mut self, paused: bool) {
        if self.is_on() {
            self.requests.push_back(NetRequest::SetPaused(paused));
        }
    }

    /// Whether the local player has paused the match.
    #[must_use]
    pub const fn paused_by_us(&self) -> bool {
        matches!(
            self.view,
            NetView::Playing(Stand::Paused { by_us: true, .. })
        )
    }

    /// Whether the local player may pause: a match runs and some of their time is left.
    #[must_use]
    pub const fn can_pause(&self) -> bool {
        matches!(self.view, NetView::Playing(_)) && !self.pause_left.is_zero()
    }

    /// Whether leaving now gives the match away: it has begun on both sides, is not over and is
    /// not interrupted.
    #[must_use]
    pub const fn leaving_loses(&self) -> bool {
        matches!(
            self.view,
            NetView::Playing(stand)
                if !matches!(stand, Stand::PeerLoads { .. }) && stand.outage_left().is_none()
        )
    }

    /// Takes in what the session says on this frame. Allocates nothing while a match runs.
    pub fn observe(&mut self, report: &SessionReport<'_>) {
        let Some(role) = self.role else {
            return;
        };
        self.pause_left = report.pause_left;
        if self.is_over() {
            return;
        }
        if let (None, Phase::Loading(setup) | Phase::Playing(setup)) = (&self.players, report.phase)
        {
            self.players = Some(Players::of(setup, role));
        }
        match (report.phase, &mut self.view) {
            (
                Phase::Waiting,
                NetView::Hosting {
                    turned_away, quiet, ..
                },
            ) => {
                *quiet = report.waited >= view::QUIET_NOTICE;
                if turned_away.as_ref() != report.last_refusal {
                    *turned_away = report.last_refusal.cloned();
                }
            }
            (Phase::Waiting | Phase::Joining, _) => {}
            (Phase::Loading(_), NetView::Agreed { map_differs, .. }) => {
                *map_differs = report.map_differs;
            }
            (Phase::Loading(setup), view) => {
                *view = NetView::Agreed {
                    setup: Box::new(setup.clone()),
                    map_differs: report.map_differs,
                };
            }
            (Phase::Playing(_), NetView::Playing(stand)) => *stand = Stand::of(report),
            (Phase::Playing(_), view) => *view = NetView::Playing(Stand::of(report)),
            (Phase::Ended(reason), view) => {
                *view = NetView::Ended {
                    reason: reason.clone(),
                    // A match the other side never came to has not begun: nobody won it.
                    played: matches!(view, NetView::Playing(stand) if !matches!(stand, Stand::PeerLoads { .. })),
                    detail: report.detail.map(str::to_owned),
                };
            }
        }
    }

    /// What the setup screen shows in place of the choices while a session is being arranged.
    #[must_use]
    pub fn lobby_sign(&self, content: &SkirmishContent) -> Option<Sign> {
        match &self.view {
            NetView::Hosting {
                port,
                addresses,
                turned_away,
                last_guest,
                quiet,
            } => {
                let mut sign = view::hosting_sign(*port, addresses, turned_away.as_ref(), *quiet);
                sign.lines.splice(0..0, last_guest.clone());
                Some(sign)
            }
            NetView::Joining { address } => Some(view::joining_sign(address)),
            NetView::Agreed { setup, map_differs } if self.role == Some(Role::Guest) => {
                Some(view::offer_sign(setup, self.peer(), *map_differs, content))
            }
            // Shown until the match loads, which the host's does at once.
            NetView::Agreed { .. } => Some(Sign {
                title: format!("{} joins", self.peer()),
                ..Sign::default()
            }),
            _ => None,
        }
    }

    /// Says whether the local player's surrender waits for its tick, so that the sign of a match
    /// that stands still can say it is not lost.
    pub fn note_surrender(&mut self, waits: bool) {
        self.surrender_waits = waits;
    }

    /// What is shown over the match: why it stands still, or how the session ended.
    #[must_use]
    pub fn match_sign(&self) -> Option<Sign> {
        match &self.view {
            NetView::Playing(stand) => {
                let mut sign = view::stand_sign(*stand, self.peer())?;
                if self.surrender_waits {
                    sign.lines.push(view::SURRENDER_WAITS_NOTE.into());
                }
                Some(sign)
            }
            NetView::Ended { played: true, .. } => {
                let (title, lines) = self.end_words()?;
                Some(Sign {
                    title,
                    lines,
                    buttons: &[view::NetButton::Setup, view::NetButton::Exit],
                    ..Sign::default()
                })
            }
            _ => None,
        }
    }

    /// Why a session ended before its match began, for the setup screen.
    #[must_use]
    pub fn failure(&self) -> Option<String> {
        let NetView::Ended { played: false, .. } = self.view else {
            return None;
        };
        let (title, lines) = self.end_words()?;
        Some(if lines.is_empty() {
            format!("{title}.")
        } else {
            format!("{title}. {}", lines.join(" "))
        })
    }

    fn end_words(&self) -> Option<(String, Vec<String>)> {
        let NetView::Ended {
            reason,
            played,
            detail,
        } = &self.view
        else {
            return None;
        };
        let peer = self.peer();
        if (reason, self.role) == (&EndReason::Unanswered, Some(Role::Guest)) {
            return Some(view::unanswered_words(peer));
        }
        // Only a match that was played has a winner to name.
        let players = self.players.as_ref().filter(|_| *played);
        let winner = players.map(|players| players.own.shown());
        let detail = detail.as_deref();
        let words = view::end_words(reason, winner, peer, &self.address, detail);
        Some(words)
    }
}

/// Moves the setup screen along with the session: starts the agreed match, and brings the player
/// back with the reason when a session ends before its match began.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub(super) fn follow_session(
    mut net: ResMut<'_, NetScreens>,
    mut setup: ResMut<'_, SkirmishSetup>,
    load: Res<'_, MatchLoad>,
) {
    if setup.phase == SetupPhase::Open {
        net.resume_hosting();
    }
    // A match that is loading is brought to its end first.
    if !net.is_on() || load.covers_window() || load.has_outcome() {
        return;
    }
    if let Some(failure) = net.failure() {
        let waits_on = net.lost_its_guest();
        net.leave();
        if waits_on {
            // Taken up once the screen is open and the match of the last guest is put away.
            net.host_again = Some(failure);
        } else {
            setup.failure = Some(failure);
        }
        setup.request_open();
        return;
    }
    let NetView::Agreed {
        setup: agreed,
        map_differs,
    } = net.view()
    else {
        return;
    };
    let Some(role) = net.role.filter(|role| net.accepted || *role == Role::Host) else {
        return;
    };
    if setup.phase != SetupPhase::Open {
        return;
    }
    match AgreedMatch::find(agreed, role, *map_differs, &setup.content) {
        Ok(agreed) => {
            setup.agreed = Some(agreed);
            setup.phase = SetupPhase::Starting;
        }
        Err(problem) => {
            net.decline();
            setup.failure = Some(problem);
        }
    }
}

#[cfg(test)]
mod tests;
