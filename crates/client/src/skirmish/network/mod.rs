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
//! a guest asks          -> the host reads who, and says yes or no: NetRequest::Answer. The guest
//!                          reads whom it waits for, view Asking
//! Phase::Loading        -> after the yes, view Agreed; the match loads on both sides
//! battle committed      -> `link` begins it, view Playing
//! Phase::Ended          -> before the match began: back to the setup screen with the reason, and a
//!                          host whose guest is gone waits for the next one there;
//!                          afterwards a window over the match that says so, from which a host
//!                          whose guest is gone waits again with one press
//! a decided match       -> the result window offers another one with the same player ([`again`])
//! leaving in any way    -> NetRequest::Leave or Decline, view Off
//! a closed game's match -> offered on the setup screen, and entered again from there ([`back`])
//! ```
//!
//! # Invariants
//! - No request is made, and so no socket opened, before the player presses `Host`, `Join` or `Back
//!   into the match`.
//! - Reports count only while [`NetScreens::is_on`]: a session that is still saying goodbye cannot
//!   bring back a screen the player has left.

pub mod addresses;
pub mod again;
pub mod back;
pub mod draw;
pub mod entry;
pub(super) mod kept_view;
pub mod link;
pub mod names;
pub mod pace;
pub mod parting;
mod seeking;
pub mod shown_addresses;
pub mod ticket;
pub mod view;

use std::collections::VecDeque;
use std::time::Duration;

use bevy::prelude::*;
use lockstep::{EndReason, MatchKey, Phase, Question, ReturnStage, Seat, OUTAGE_LIMIT};

use super::content::SkirmishContent;
use super::{Choices, Notice, SetupPhase, SkirmishSetup};
use crate::runtime_battle::loading::MatchLoad;
use addresses::host_addresses;
use again::LastMatch;
use back::{Looking, Offer};
use entry::{Entry, EntryError, HostRequest, JoinAddress, JoinRequest};
use names::{Named, Players};
use pace::{CatchUpPace, TimeLeft};
use parting::Parting;
use shown_addresses::ShownAddresses;
use ticket::OtherVersion;
use view::{AgreedMatch, Guest, Leaving, NetView, Role, Search, SessionReport, Sign, Stand};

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

    /// Its name in the player's settings.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Computer => "computer",
            Self::Host => "host",
            Self::Join => "join",
        }
    }

    /// The one of this [`Self::name`].
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|pane| pane.name() == name)
    }
}

/// What the player asked of the session's owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetRequest {
    /// Open a port and wait for a guest.
    Host(HostRequest),
    /// Ask a host.
    Join(JoinRequest),
    /// Go back into the match of the offered ticket ([`back::WayBack`]), and look for its host at this
    /// address too.
    Return(Option<JoinAddress>),
    /// Look for the lost host of the running match at this address too.
    Seek(JoinAddress),
    /// Forget that ticket, and tell the other player, a host at this address too.
    GiveUp(Option<JoinAddress>),
    /// The same for one that only another version of the game can use.
    GiveUpOther(Box<OtherVersion>),
    /// Say to a guest whether they may play.
    Answer {
        /// The question that is answered.
        question: u64,
        /// Whether they may.
        yes: bool,
    },
    /// Pause the match, or end the local player's pause.
    SetPaused(bool),
    /// End the session because its match cannot be played here.
    Decline,
    /// Look no longer for the other player of the match this player wants back into, whose ticket stays.
    StopLooking,
    /// End the session.
    Leave,
}

/// The state of the screens of a network match.
#[derive(Resource, Debug, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each says one thing of the session that the others do not follow from"
)]
pub struct NetScreens {
    /// What the setup screen shows. Kept between matches.
    pub pane: Pane,
    /// What was typed. Kept between matches.
    pub entry: Entry,
    /// The address typed for a host whose match is interrupted. The last known one until then.
    pub host_address: String,
    /// The match of the ticket that was typed for.
    typed_for: Option<MatchKey>,
    /// How the search for the lost host beside the address it had stands, and where it is looked for.
    search: Option<(Search, JoinAddress)>,
    /// What is wrong with the address typed over a running match.
    address_fault: Option<EntryError>,
    /// Whether the other player is in this home network.
    peer_is_near: bool,
    role: Option<Role>,
    view: NetView,
    /// What this machine hosts, to wait for another guest with.
    hosted: Option<HostRequest>,
    /// What this machine asked a host for last.
    joined: Option<JoinRequest>,
    /// The last decided match, while its two players may still find together again.
    last: Option<LastMatch>,
    /// Whether the player asked for another match with the player of the last one.
    wants_again: bool,
    /// Whether this session is open to the player of the last match, on the port or at the address
    /// they know.
    returns: bool,
    /// Why the last guest is gone, once the host is to wait for another.
    host_again: Option<String>,
    /// Who plays, once this side knows the match.
    players: Option<Players>,
    /// The address a guest asked.
    address: JoinAddress,
    pause_left: Duration,
    /// How fast whoever comes back catches up with the match.
    pace: CatchUpPace,
    /// The match a closed game was in, while the setup screen offers it.
    offer: Option<Box<Offer>>,
    /// How the search for the other player of the match this player wants back into stands.
    looking: Looking,
    /// Whether this session is the way back into a match, until that goes on.
    coming_back: bool,
    /// The way out of an interrupted match the player is asked about, if it is still open
    /// ([`Self::parting`]).
    parting: Option<Parting>,
    /// What the player wants to host or join in place of the offered match, while they are asked
    /// about giving that up.
    next: Option<NetRequest>,
    /// How long the match had been interrupted at the latest report, once its first tick has run here.
    stood: Option<Duration>,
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

    /// Who plays and what they are called, from the first news of the match until the session is
    /// left.
    #[must_use]
    pub fn players(&self) -> Option<&Players> {
        self.players.as_ref().filter(|_| self.is_on())
    }

    /// How long the player who comes back into the match, on this side or the other, still needs to catch
    /// up with it. `None` while nobody does or it cannot be told.
    #[must_use]
    pub fn catch_up_left(&self) -> Option<TimeLeft> {
        self.pace.left()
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

    /// Asks to host the match of `choices`. A player with an offered match is asked about that first.
    ///
    /// # Errors
    /// Says what the player has to change. Nothing was asked then.
    pub fn host(&mut self, choices: &Choices, content: &SkirmishContent) -> Result<(), EntryError> {
        let request = self.entry.host(choices, content)?;
        self.arrange_or_ask(NetRequest::Host(request));
        Ok(())
    }

    /// Begins to host or join as `request` says.
    fn arrange(&mut self, request: NetRequest) {
        match request {
            NetRequest::Host(request) => self.wait_for_guest(request, None),
            NetRequest::Join(request) => self.ask_host(request),
            _ => {}
        }
    }

    /// Hosts the match of `request`. `last_match` says why there is no guest from the one before.
    fn wait_for_guest(&mut self, request: HostRequest, last_match: Option<String>) {
        let view = NetView::Hosting {
            port: request.port,
            addresses: ShownAddresses::new(host_addresses(request.port)),
            guest: None,
            last_guest: None,
            quiet: false,
            reached: last_match.is_some() || request.last_match.is_some(),
            last_match,
        };
        self.hosted = Some(request.clone());
        self.begin(Role::Host, view, NetRequest::Host(request));
    }

    /// Hosts the same match again if the last guest went away before it began, or the player asked
    /// to wait again, and has done nothing else since.
    fn resume_hosting(&mut self) {
        if self.resume_again() {
            return;
        }
        if let (false, Some(why), Some(request)) =
            (self.is_on(), self.host_again.take(), self.hosted.clone())
        {
            self.wait_for_guest(request, Some(why));
        }
    }

    /// Whether this host's session ended because the guest went away. Before the match began that
    /// is no reason to stop waiting, and afterwards the player may wait again.
    const fn lost_its_guest(&self) -> bool {
        matches!(self.role, Some(Role::Host))
            && !self.coming_back
            && matches!(
                self.view,
                NetView::Ended {
                    reason: EndReason::PeerLeft
                        | EndReason::PeerGaveUp
                        | EndReason::PeerUnplayable
                        | EndReason::NotLoaded
                        | EndReason::TimedOut,
                    ..
                }
            )
    }

    /// Asks the typed address for a match, as [`Self::host`] does.
    ///
    /// # Errors
    /// As [`Self::host`].
    pub fn join(&mut self, choices: &Choices) -> Result<(), EntryError> {
        let mut request = self.entry.join(choices)?;
        request.last_match = self.key_for(&NetRequest::Join(request.clone()));
        self.arrange_or_ask(NetRequest::Join(request));
        Ok(())
    }

    /// Asks the host of `request`.
    fn ask_host(&mut self, request: JoinRequest) {
        self.address = request.address.clone();
        self.host_address = self.address.to_string();
        let view = NetView::Joining {
            address: self.address.to_string(),
        };
        self.joined = Some(request.clone());
        self.begin(Role::Guest, view, NetRequest::Join(request));
    }

    fn begin(&mut self, role: Role, view: NetView, request: NetRequest) {
        self.role = Some(role);
        self.view = view;
        self.host_again = None;
        self.wants_again = false;
        self.returns = self.key_for(&request).is_some();
        self.players = None;
        self.pause_left = Duration::ZERO;
        self.surrender_waits = false;
        self.stood = None;
        self.coming_back = false;
        self.parting = None;
        self.search = None;
        self.looking = Looking::default();
        self.address_fault = None;
        self.requests.push_back(request);
    }

    /// Says to the guest whose question is on screen whether they may play.
    pub fn answer(&mut self, yes: bool) {
        if let Some(question) = self.question() {
            self.requests
                .push_back(NetRequest::Answer { question, yes });
        }
    }

    /// The address a waiting host copies for a friend elsewhere, which the screen then says it has.
    pub fn copy_address(&mut self) -> Option<String> {
        match &mut self.view {
            NetView::Hosting { addresses, .. } => addresses.copy(),
            _ => None,
        }
    }

    /// The question on screen that the player has not answered.
    #[must_use]
    pub fn question(&self) -> Option<u64> {
        match &self.view {
            NetView::Hosting {
                guest: Some(guest), ..
            } if !guest.accepted => Some(guest.question),
            _ => None,
        }
    }

    /// Leaves a match whose guest is gone, to wait for a player on the same port and with the same
    /// choices as soon as the setup screen is open.
    pub fn wait_again(&mut self) {
        if self.lost_its_guest() {
            let why = match &self.view {
                NetView::Ended { reason, .. } => {
                    view::end_words(reason, (None, None), self.peer(), &self.address, None).0
                }
                _ => return,
            };
            self.leave();
            // Anybody may come now, so everybody asks.
            if let Some(hosted) = &mut self.hosted {
                hosted.last_match = None;
            }
            self.host_again = Some(format!("{why}."));
        }
    }

    /// Ends the session, if one is on, because its match cannot be played here.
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
            self.parting = None;
            self.part_from_last();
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

    /// What becomes of the match if the player leaves now, which is asked about first. `None`
    /// unless it has begun on both sides and is not over.
    #[must_use]
    pub const fn leaving(&self) -> Option<Leaving> {
        match self.view {
            NetView::Playing(Stand::PeerLoads) => None,
            NetView::Playing(Stand::Resuming { .. }) => Some(Leaving::NoWinner),
            NetView::Playing(stand) if stand.outage().is_some() => Some(Leaving::NoWinner),
            NetView::Playing(_) => Some(Leaving::Loses),
            _ => None,
        }
    }

    /// Takes in what the session says on this frame. Allocates nothing while a match runs.
    pub fn observe(&mut self, report: &SessionReport<'_>) {
        let Some(role) = self.role else {
            return;
        };
        self.pause_left = report.pause_left;
        self.peer_is_near = report.peer_is_near;
        let is_heard = matches!(report.phase, Phase::Playing(_)) && report.outage_left.is_none();
        self.follow_search(report.search, is_heard);
        let progress = match report.coming_back {
            Some(ReturnStage::Replays { done, of }) => Some((done, of)),
            _ => None,
        };
        self.pace.follow(progress, report.since);
        if self.is_over() {
            return;
        }
        let is_news = match (report.phase, &self.view) {
            (Phase::Asking(setup), NetView::Asking { setup: known, .. }) => **known != *setup,
            (Phase::Loading(_) | Phase::Replaying(_), NetView::Agreed { .. }) => false,
            (Phase::Playing(_), _) => self.players.is_none(),
            _ => true,
        };
        if let (true, Phase::Asking(setup) | Phase::Loading(setup) | Phase::Playing(setup)) =
            (is_news, report.phase)
        {
            self.players = Some(Players::of(setup, role));
        }
        if matches!(report.phase, Phase::Playing(_)) {
            let left = report.outage_left.unwrap_or(OUTAGE_LIMIT);
            // The countdown after an interruption is a part of it: this game saw the
            // interruption, and so it never reads as none while the countdown runs.
            let stood = OUTAGE_LIMIT.saturating_sub(left).max(report.countdown_left);
            self.stood = report.has_ticked.then_some(stood);
        }
        match (report.phase, &mut self.view) {
            (Phase::Waiting, _) => self.observe_guests(report),
            (Phase::Joining, _) => {}
            (Phase::Returning, view) => {
                self.looking.follow(report);
                if let Some(stage) = report.coming_back {
                    *view = NetView::Returning(stage);
                }
            }
            (Phase::Busy, view) => *view = NetView::Busy,
            (Phase::Asking(_), NetView::Asking { map_differs, .. }) if !is_news => {
                *map_differs = report.map_differs;
            }
            (Phase::Asking(setup), view) => {
                *view = NetView::Asking {
                    setup: Box::new(setup.clone()),
                    map_differs: report.map_differs,
                };
            }
            (Phase::Loading(_) | Phase::Replaying(_), NetView::Agreed { map_differs, .. }) => {
                *map_differs = report.map_differs;
            }
            (Phase::Loading(setup) | Phase::Replaying(setup), view) => {
                *view = NetView::Agreed {
                    setup: Box::new(setup.clone()),
                    map_differs: report.map_differs,
                };
            }
            (Phase::Playing(_), NetView::Playing(stand)) => *stand = Stand::of(report),
            (Phase::Playing(_), view) => {
                *view = NetView::Playing(Stand::of(report));
                self.coming_back = false;
            }
            (Phase::Ended(reason), view) => {
                log_doubt(reason, view);
                *view = NetView::Ended {
                    reason: reason.clone(),
                    // A match the other side never came to has not begun: nobody won it.
                    played: matches!(view, NetView::Playing(stand) if !matches!(stand, Stand::PeerLoads)),
                    detail: report.detail.map(str::to_owned),
                };
            }
        }
    }

    /// Takes in who asks to play, and who does not any more.
    fn observe_guests(&mut self, report: &SessionReport<'_>) {
        let NetView::Hosting {
            guest,
            last_guest,
            last_match,
            quiet,
            reached,
            ..
        } = &mut self.view
        else {
            return;
        };
        if last_guest.as_ref() != report.last_guest {
            *last_guest = report.last_guest.cloned();
        }
        *reached |= report.question.is_some() || last_guest.is_some();
        *quiet = !*reached && report.waited >= view::QUIET_NOTICE;
        let Some(Question {
            id,
            name,
            loadout,
            accepted,
            others,
        }) = report.question
        else {
            *guest = None;
            return;
        };
        // Newer news than of the match before.
        *last_match = None;
        match guest {
            Some(guest) if guest.question == id => {
                guest.accepted = accepted;
                guest.others = others;
            }
            _ => {
                *guest = self.hosted.as_ref().map(|hosted| {
                    let seat = Seat {
                        slot: hosted.guest_slot,
                        name: name.clone(),
                        loadout: loadout.clone(),
                    };
                    Box::new(Guest {
                        question: id,
                        named: Named::new(&seat, Role::Guest),
                        seat,
                        accepted,
                        others,
                    })
                });
            }
        }
    }

    /// What the setup screen shows in place of the choices while a session is being arranged.
    #[must_use]
    pub fn lobby_sign(&self, content: &SkirmishContent) -> Option<Sign> {
        let question = self.parting_sign();
        if question.is_some() {
            return question;
        }
        match &self.view {
            NetView::Hosting {
                guest: Some(guest), ..
            } => {
                let own = self.hosted.as_ref().map(|hosted| hosted.loadout.as_str());
                Some(view::question_sign(guest, own.unwrap_or_default(), content))
            }
            NetView::Hosting {
                port,
                addresses,
                last_guest,
                last_match,
                quiet,
                ..
            } => {
                let last_guest = last_guest.as_ref();
                let mut sign = view::hosting_sign(*port, addresses, last_guest, *quiet);
                sign.lines.splice(0..0, last_match.clone());
                self.name_expected_guest(&mut sign);
                Some(sign)
            }
            NetView::Joining { address } => {
                let expected = self.expected_host_sign();
                Some(expected.unwrap_or_else(|| view::joining_sign(address)))
            }
            NetView::Asking { setup, .. } => Some(view::asking_sign(setup, self.peer(), content)),
            NetView::Busy => {
                let host = self.players.as_ref().map(|players| players.peer.shown());
                let expected = self.expected_host_sign();
                Some(expected.unwrap_or_else(|| view::busy_sign(host)))
            }
            NetView::Returning(stage) => Some(self.returning_sign(*stage)),
            NetView::Off => self.offer_sign(content),
            // Shown until the match loads, which it does at once.
            NetView::Agreed { .. } if self.coming_back => {
                let there = ReturnStage::Receives;
                Some(self.returning_sign(there))
            }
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
                let mut sign = view::stand_sign(*stand, self.peer(), self.catch_up_left())?;
                if self.surrender_waits {
                    sign.lines.push(view::SURRENDER_WAITS_NOTE.into());
                }
                if let Some(outage) = stand.outage() {
                    self.add_move(&mut sign, outage);
                }
                Some(sign)
            }
            NetView::Ended { played: true, .. } => {
                let (title, lines) = self.end_words()?;
                Some(Sign {
                    title,
                    lines,
                    buttons: if self.lost_its_guest() {
                        &[
                            view::NetButton::WaitAgain,
                            view::NetButton::Setup,
                            view::NetButton::Exit,
                        ]
                    } else {
                        &[view::NetButton::Setup, view::NetButton::Exit]
                    },
                    ..Sign::default()
                })
            }
            _ => None,
        }
    }

    /// Why a session ended before its match began, for the setup screen: a fault, or how the
    /// match ended that this side did not get back into.
    #[must_use]
    pub fn failure(&self) -> Option<Notice> {
        let NetView::Ended {
            reason,
            played: false,
            detail,
        } = &self.view
        else {
            return None;
        };
        if self.coming_back {
            return Some(self.way_back_failure(reason, detail.as_deref()));
        }
        let (title, lines) = self.end_words()?;
        Some(Notice::fault(if lines.is_empty() {
            format!("{title}.")
        } else {
            format!("{title}. {}", lines.join(" "))
        }))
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
        // Only a match that was played has a winner to name.
        let players = self.players.as_ref().filter(|_| *played);
        let winner = players.map(|players| players.own.shown());
        let detail = detail.as_deref();
        let begun = (winner, self.stood);
        let words = view::end_words(reason, begun, peer, &self.address, detail);
        Some(words)
    }
}

/// Writes down that the other player left with a word that this side's match, last shown as `view`, does
/// not bear out.
fn log_doubt(reason: &EndReason, view: &NetView) {
    let runs = matches!(view, NetView::Playing(Stand::Running));
    match reason {
        EndReason::Disputed(told) => warn!(
            "The other player left and says that the match ended so: {told:?}. It did not in this game, so it \
             has no winner"
        ),
        EndReason::PeerGaveUp if runs => warn!(
            "The other player left and says that the match was interrupted. Here it ran at that moment. It has \
             no winner"
        ),
        _ => {}
    }
}

/// Leaves a match that is loading, on the player's word. The other side is told.
pub(super) fn back_out(net: &mut NetScreens, setup: &mut SkirmishSetup, load: &mut MatchLoad) {
    net.leave();
    setup.put_match_away(load);
}

/// Moves the setup screen along with the session: starts the agreed match, brings the player back
/// with the reason when a session ends before its match began, and withdraws the question for a
/// match that cannot be played here.
pub(super) fn follow_session(
    mut net: ResMut<'_, NetScreens>,
    mut setup: ResMut<'_, SkirmishSetup>,
    mut load: ResMut<'_, MatchLoad>,
) {
    if setup.phase == SetupPhase::Open {
        net.resume_hosting();
    }
    if !net.is_on() || load.has_outcome() {
        return;
    }
    if let Some(why) = net.waits_in_vain() {
        net.leave();
        setup.notice = Some(Notice::fault(why));
        return;
    }
    if let Some(failure) = net.failure() {
        let waits_on = net.lost_its_guest();
        net.leave();
        if waits_on {
            // Taken up once the screen is open and the match of the last guest is put away.
            net.host_again = Some(failure.to_string());
        } else {
            setup.notice = Some(failure);
        }
        setup.put_match_away(&mut load);
        return;
    }
    let (NetView::Agreed {
        setup: agreed,
        map_differs,
    }
    | NetView::Asking {
        setup: agreed,
        map_differs,
    }) = net.view()
    else {
        return;
    };
    let Some(role) = net.role else {
        return;
    };
    if setup.phase != SetupPhase::Open || load.covers_window() {
        return;
    }
    match AgreedMatch::find(agreed, role, *map_differs, &setup.content) {
        // It is not agreed yet.
        Ok(_) if matches!(net.view(), NetView::Asking { .. }) => {}
        Ok(agreed) => {
            setup.agreed = Some(agreed);
            setup.phase = SetupPhase::Starting;
        }
        Err(problem) => {
            let peer = net.peer();
            setup.notice = Some(Notice::fault(format!(
                "You cannot play this match with {peer}. {problem}"
            )));
            net.decline();
        }
    }
}

#[cfg(test)]
mod tests;
