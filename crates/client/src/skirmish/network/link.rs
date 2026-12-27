//! Between the screens of a network match and the session that plays it.
//!
//! # Responsibility
//! [`SessionLink`] opens the socket a [`NetRequest`] asks for, puts the [`NetMatch`] in place and
//! takes it away again, starts it with the battle that was loaded for it, reports it to
//! [`NetScreens`], and keeps the [`CommandLog`] that is written when the two games part and the
//! ticket back into the match ([`super::ticket`]).
//!
//! # How it fits
//! ```text
//! CommitSession        serve_requests, after the flow of the setup screen: a match that is left
//!                      goes together with its battle
//! PreparePresentation  report_session, once the frame's ticks have run
//! ```
//!
//! # Invariants
//! - Files are digested and names looked up on a thread of their own, because each can take
//!   seconds. One that is not wanted any more is dropped with what it opened.
//! - A match the player leaves goes on saying goodbye behind the next one ([`Farewells`]).
//! - Nothing is opened before the player asked for it.

use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{sync_channel, Receiver, TryRecvError};
use std::sync::Mutex;
use std::time::Duration;

use bevy::prelude::*;
use lockstep::{
    Desync, EndReason, GuestConfig, HostConfig, Identity, Lockstep, MatchKey, Phase, RulesDigest,
    Seat, Slug, UdpLink,
};

use super::ticket::{Course, ReturnTicket, TicketFolder, TicketKeeper};
use super::view::{Role, SessionReport};
use super::{NetRequest, NetScreens};
use crate::battle_pipeline::session::BattleSession;
use crate::command_log::{log_directory, CommandLog, MatchHeader};
use crate::content_identity::{identity, map_digest, ContentError};
use crate::net_match::farewells::{part_from_match, Farewells};
use crate::net_match::trial::{NetTrial, RoughLink};
use crate::net_match::NetMatch;
use crate::runtime_battle::loading::MatchLoad;
use crate::skirmish::match_up::fresh_seed;
use crate::skirmish::{SetupPhase, SkirmishSetup};
use crate::ResolvedAssetsRoot;
use sim_types::MatchResult;

/// Where a session's datagrams go.
enum Place {
    /// A guest's socket to its host.
    Joined(UdpLink),
    /// The address a host is to open. That takes no time, and an earlier match may still have it.
    Host(SocketAddr),
}

/// A session ready to be driven.
struct Opened {
    session: Lockstep,
    place: Place,
    identity: Identity,
}

/// Why no session could be opened.
#[derive(Debug, thiserror::Error)]
enum OpenError {
    #[error("The game's files cannot be compared: {0}.")]
    Content(#[from] ContentError),
    #[error(
        "UDP port {0} is already in use on this computer. Perhaps the game is open twice: close \
         the other one, or type another port."
    )]
    PortInUse(u16),
    #[error("This computer does not let the game open UDP port {0}. Type another port.")]
    PortForbidden(u16),
    #[error("UDP port {0} cannot be opened on this computer: {1}.")]
    Port(u16, #[source] io::Error),
    #[error("{0} cannot be reached: {1}.")]
    Address(String, #[source] io::Error),
    #[error(transparent)]
    Session(#[from] lockstep::CallError),
}

impl OpenError {
    /// Why the UDP port `port` could not be opened.
    fn port(port: u16, error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::AddrInUse => Self::PortInUse(port),
            io::ErrorKind::PermissionDenied => Self::PortForbidden(port),
            _ => Self::Port(port, error),
        }
    }
}

/// What accompanies the session of [`NetMatch`].
#[derive(Resource, Default)]
pub struct SessionLink {
    opening: Option<Mutex<Receiver<Result<Opened, OpenError>>>>,
    identity: Option<Identity>,
    /// The map of the match, by its name and digest, and whether the one here differs, once it
    /// was compared.
    compared: Option<(Slug, RulesDigest, bool)>,
    log: Option<CommandLog>,
    ticket: TicketKeeper,
    /// Whether the match has run a tick.
    has_run: bool,
    /// Ticks between an order and its effect, as last logged.
    delay: Option<u32>,
    /// The local end of the socket.
    address: Option<SocketAddr>,
    /// How long the open socket has waited for a guest.
    waited: Duration,
    /// What else the screen should say about the end.
    detail: Option<String>,
}

/// `session` as the next one after the match of `key`, if there is one.
fn after(session: Lockstep, key: Option<MatchKey>) -> Lockstep {
    match key {
        Some(key) => session.again_after(key),
        None => session,
    }
}

/// Opens what `request` asks for. Runs on its own thread.
fn open(root: &Path, trial: &NetTrial, request: NetRequest) -> Option<Result<Opened, OpenError>> {
    Some(match request {
        NetRequest::Host(request) => (|| {
            let identity = identity(root)?;
            let config = HostConfig {
                identity: identity.clone(),
                seat: Seat {
                    slot: request.host_slot,
                    name: request.name,
                    loadout: request.loadout,
                },
                guest_slot: request.guest_slot,
                guest_loadouts: request.guest_loadouts,
                map_digest: map_digest(root, &request.map)?,
                map: request.map,
                seed: fresh_seed(),
            };
            let session = after(Lockstep::host(config, fresh_seed())?, request.last_match);
            let everywhere = SocketAddr::from((Ipv4Addr::UNSPECIFIED, request.port));
            let address = trial.host_address.unwrap_or(everywhere);
            Ok(Opened {
                session,
                place: Place::Host(address),
                identity,
            })
        })(),
        NetRequest::Join(request) => (|| {
            let identity = identity(root)?;
            let config = GuestConfig {
                identity: identity.clone(),
                name: request.name,
                loadout: request.loadout,
            };
            let address = &request.address;
            let socket = UdpLink::join((address.host.as_str(), address.port))
                .map_err(|error| OpenError::Address(address.to_string(), error))?;
            Ok(Opened {
                session: after(Lockstep::join(config, fresh_seed()), request.last_match),
                place: Place::Joined(socket),
                identity,
            })
        })(),
        NetRequest::Answer { .. }
        | NetRequest::SetPaused(_)
        | NetRequest::Decline
        | NetRequest::Leave => return None,
    })
}

impl SessionLink {
    /// Begins to open what `request` asks for, in place of whatever was there.
    fn begin(&mut self, root: PathBuf, trial: NetTrial, request: NetRequest) {
        self.ticket.discard();
        *self = Self::default();
        let (sender, receiver) = sync_channel(1);
        self.opening = Some(Mutex::new(receiver));
        std::thread::spawn(move || {
            if let Some(opened) = open(&root, &trial, request) {
                // Nobody listens when the player has given up meanwhile.
                let _ = sender.send(opened);
            }
        });
    }

    /// The local end of the socket, as long as a session is on. Its port may be the operating
    /// system's choice.
    #[must_use]
    pub const fn address(&self) -> Option<SocketAddr> {
        self.address
    }

    /// Ends whatever is there, and writes the match down if every match is recorded.
    fn close(&mut self, trial: &NetTrial) {
        self.write_down(None, trial);
        self.ticket.discard();
        *self = Self::default();
    }

    /// Keeps the ticket back into the match of `net` up to date with a frame that took `elapsed`.
    fn follow_ticket(
        &mut self,
        net: &mut NetMatch,
        battle: &BattleSession,
        folder: Option<&TicketFolder>,
        elapsed: Duration,
    ) {
        let is_decided = || battle.frames.presented().match_result != MatchResult::InProgress;
        let course = if net.carrier_error().is_some() {
            Course::Lost
        } else if net.end_reason().is_some() || (net.is_started() && is_decided()) {
            Course::Over
        } else if self.has_run {
            Course::Runs {
                interrupted: net.outage_left().is_some(),
            }
        } else {
            Course::Ahead
        };
        let (identity, address) = (self.identity.as_ref(), self.address);
        self.ticket.follow(folder, course, elapsed, || {
            let setup = net.setup()?.clone();
            let is_host = net.local_slot()? == setup.host.slot;
            Some(ReturnTicket {
                identity: identity?.clone(),
                role: if is_host { Role::Host } else { Role::Guest },
                own: address?,
                peer: net.peer_address()?,
                setup,
                key: net.match_key()?,
            })
        });
    }

    /// Writes the record of a match that is over, if it is wanted, and says where it is.
    fn write_down(&mut self, desync: Option<Desync>, trial: &NetTrial) {
        let Some(log) = self.log.take() else {
            return;
        };
        let directory = match (&trial.record_to, desync) {
            (Some(directory), _) => Ok(directory.clone()),
            (None, Some(_)) => log_directory(),
            (None, None) => return,
        };
        let written = directory.and_then(|directory| log.write(&directory, desync));
        let detail = match written {
            Ok(path) => format!("The match is recorded in {}", path.display()),
            Err(error) => format!("The match could not be recorded: {error}"),
        };
        info!("{detail}");
        self.detail = Some(detail);
    }

    /// What has been opened, once it is.
    fn opened(&mut self) -> Option<Opened> {
        let receiver = self.opening.as_mut()?.get_mut().ok()?;
        match receiver.try_recv() {
            Err(TryRecvError::Empty) => return None,
            Ok(Ok(opened)) => {
                self.opening = None;
                return Some(opened);
            }
            Ok(Err(error)) => self.detail = Some(error.to_string()),
            Err(TryRecvError::Disconnected) => {
                self.detail = Some("The session could not be opened.".into());
            }
        }
        self.opening = None;
        None
    }

    /// The match of what has been opened, with its socket.
    fn connect(
        &mut self,
        opened: Opened,
        trial: &NetTrial,
        farewells: &mut Farewells,
    ) -> Option<NetMatch> {
        let socket = match opened.place {
            Place::Joined(socket) => socket,
            Place::Host(address) => match farewells.host(address) {
                Ok(socket) => socket,
                Err(error) => {
                    self.detail = Some(OpenError::port(address.port(), error).to_string());
                    return None;
                }
            },
        };
        self.identity = Some(opened.identity);
        self.address = socket.local_address().ok();
        Some(if trial.is_rough() {
            let rough = RoughLink::new(socket, trial, fresh_seed());
            NetMatch::new(opened.session, rough)
        } else {
            NetMatch::new(opened.session, socket)
        })
    }

    /// Begins `net` in the battle that was loaded for it.
    fn start(&mut self, net: &mut NetMatch, battle: &BattleSession) {
        if let Err(error) = net.start(battle) {
            self.detail = Some(format!("{error}."));
            net.decline();
            return;
        }
        let parts = (self.identity.as_ref(), net.local_slot(), net.setup());
        if let ((Some(identity), Some(local), Some(setup)), Some(world)) = (parts, battle.world()) {
            self.log = Some(CommandLog::new(MatchHeader {
                build: identity.build.clone(),
                rules: identity.rules,
                local,
                setup: setup.clone(),
                start_checksum: world.last_checksum(),
            }));
        }
    }

    /// Compares the map of the match with the one here. A guest that asks on may hear of another
    /// match, when the host has gone back to the setup screen and waits again.
    fn compare_map(&mut self, phase: Phase<'_>, root: &Path) {
        let (Phase::Asking(setup) | Phase::Loading(setup)) = phase else {
            return;
        };
        let known = |(map, digest, _): &(Slug, RulesDigest, bool)| {
            *map == setup.map && *digest == setup.map_digest
        };
        if !self.compared.as_ref().is_some_and(known) {
            // A map that is not here at all is found missing by its name.
            let here = map_digest(root, &setup.map).ok();
            let differs = here.is_some_and(|digest| digest != setup.map_digest);
            self.compared = Some((setup.map.clone(), setup.map_digest, differs));
        }
    }

    /// Adds the frame's ticks to the record, and writes it down once the match is over.
    fn record(&mut self, net: &NetMatch, trial: &NetTrial) {
        self.has_run |= !net.ran().is_empty();
        if let Some(log) = &mut self.log {
            for tick in net.ran() {
                log.record(&tick.bundle.commands, tick.checksum);
            }
        }
        match net.end_reason() {
            Some(EndReason::Desync(desync)) => self.write_down(Some(*desync), trial),
            Some(_) => self.write_down(None, trial),
            None => {}
        }
    }
}

/// Does what the player asked, and moves the session on to its battle.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
#[expect(
    clippy::too_many_arguments,
    reason = "each Bevy system parameter is a separate declared data dependency"
)]
pub(in crate::skirmish) fn serve_requests(
    mut commands: Commands<'_, '_>,
    mut screens: ResMut<'_, NetScreens>,
    mut link: ResMut<'_, SessionLink>,
    mut net: Option<ResMut<'_, NetMatch>>,
    setup: Res<'_, SkirmishSetup>,
    load: Res<'_, MatchLoad>,
    battle: Res<'_, BattleSession>,
    (root, trial): (Res<'_, ResolvedAssetsRoot>, Res<'_, NetTrial>),
    mut farewells: ResMut<'_, Farewells>,
) {
    while let Some(request) = screens.take_request() {
        match request {
            NetRequest::Host(_) | NetRequest::Join(_) => {
                link.begin(root.as_path().to_path_buf(), trial.clone(), request);
            }
            NetRequest::Answer { question, yes } => {
                if let Some(net) = &mut net {
                    net.answer(question, yes);
                }
            }
            NetRequest::SetPaused(paused) => {
                if let Some(Err(error)) = net.as_mut().map(|net| net.set_paused(paused)) {
                    warn!("The match goes on: {error}");
                }
            }
            NetRequest::Decline | NetRequest::Leave => {
                if let (NetRequest::Decline, Some(net)) = (&request, &mut net) {
                    net.decline();
                }
                link.close(&trial);
                // It tells the other side until that has heard it.
                commands.queue(part_from_match);
                net = None;
            }
        }
    }
    if let Some(opened) = link.opened() {
        if let Some(net) = link.connect(opened, &trial, &mut farewells) {
            commands.insert_resource(net);
        }
        return;
    }
    let Some(net) = &mut net else {
        return;
    };
    let shown = setup.phase() == SetupPhase::Closed && !load.covers_window();
    if shown && screens.is_on() && matches!(net.phase(), Phase::Loading(_)) {
        link.start(net, &battle);
    }
}

/// Tells the screens how the session stands after the frame's ticks.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub(in crate::skirmish) fn report_session(
    mut screens: ResMut<'_, NetScreens>,
    mut link: ResMut<'_, SessionLink>,
    net: Option<ResMut<'_, NetMatch>>,
    battle: Res<'_, BattleSession>,
    (root, trial): (Res<'_, ResolvedAssetsRoot>, Res<'_, NetTrial>),
    folder: Option<Res<'_, TicketFolder>>,
    time: Res<'_, Time<Real>>,
) {
    let Some(mut net) = net else {
        if link.opening.is_none() && link.detail.is_some() {
            screens.observe(&SessionReport {
                phase: Phase::Ended(&EndReason::Left),
                wait: None,
                outage_left: None,
                gone_hint: None,
                coming_back: None,
                pause_left: Duration::ZERO,
                peer_pause_left: Duration::ZERO,
                waited: Duration::ZERO,
                question: None,
                last_guest: None,
                map_differs: false,
                detail: link.detail.as_deref(),
            });
        }
        return;
    };
    link.record(&net, &trial);
    link.follow_ticket(&mut net, &battle, folder.as_deref(), time.delta());
    if matches!(net.phase(), Phase::Waiting) {
        link.waited += time.delta();
    }
    let delay = net.input_delay();
    if let Some(ticks) = delay.filter(|_| delay != link.delay) {
        link.delay = delay;
        info!("Orders take effect after {ticks} ticks");
    }
    link.compare_map(net.phase(), root.as_path());
    if let (None, Some(error)) = (&link.detail, net.carrier_error()) {
        link.detail = Some(format!("{error}."));
    }
    let surrender = net
        .local_slot()
        .and_then(|slot| battle.commands.pending_surrender(slot.id()));
    screens.note_surrender(surrender.is_some());
    screens.observe(&SessionReport {
        phase: net.phase(),
        wait: net.wait(),
        outage_left: net.outage_left(),
        gone_hint: net.gone_hint(),
        coming_back: net.coming_back_stage(),
        pause_left: net.pause_left().unwrap_or_default(),
        peer_pause_left: net.peer_pause_left().unwrap_or_default(),
        waited: link.waited,
        question: net.question(),
        last_guest: net.last_guest(),
        map_differs: link
            .compared
            .as_ref()
            .is_some_and(|(_, _, differs)| *differs),
        detail: link.detail.as_deref(),
    });
}

/// Writes down a match that the program's end cuts short, if every match is recorded, and leaves
/// its ticket if the other player could not hear the goodbye.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub(in crate::skirmish) fn close_at_exit(
    exits: EventReader<'_, '_, AppExit>,
    mut link: ResMut<'_, SessionLink>,
    trial: Res<'_, NetTrial>,
) {
    if !exits.is_empty() {
        link.ticket.close();
        link.close(&trial);
    }
}
