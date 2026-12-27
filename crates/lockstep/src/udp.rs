//! A session's datagrams over a UDP socket.
//!
//! # Responsibility
//! [`UdpLink`] owns a non-blocking socket and moves datagrams between it and a [`Lockstep`]. It
//! adds nothing to them. It outlives a session: the [`Farewell`]s of earlier ones go on over the
//! same socket, alone or beside the next session, because their peers know no other address.
//!
//! # Why UDP
//! TCP resends a lost segment after a round trip or more and holds back everything behind it, so
//! one loss stops the match. The session repeats what is unconfirmed in every datagram and needs
//! neither the order nor the repeats of TCP.
//!
//! # Invariants
//! - A host answers whoever writes to it until the session accepts a guest. From then on each side
//!   writes to one address only. It changes when a datagram from another one proves to be the
//!   peer's ([`Lockstep::receive_from_elsewhere`]). No other sender is believed, and none is
//!   answered but a guest that asks for a match ([`Lockstep::answer_elsewhere`]).
//! - A session on the way back into a match takes nobody for its partner who has not proved it,
//!   whether it knows the partner's address or not ([`UdpLink::reopen`]).
//! - A port is never shared with another program on purpose: no socket here asks to reuse an address.
//! - While a match with a peer in the same home network is interrupted, a [`Knock`] finds out
//!   whether anything listens at the peer's port. What it hears changes no session's course.
//! - Without a session nobody is answered but the peers of the farewells, among them a guest that
//!   asks its last host for another match and shows that it is the one, and a player who wants to
//!   come back into an earlier match, or give it up, and shows that it was theirs.
//! - A datagram of an earlier session goes to its farewell and never reaches the current one. The
//!   session's tag tells them apart, not the address.
//! - No call blocks, and each reads a bounded number of datagrams.
//! - UDP may lose any datagram, so an error of the socket is one more loss unless the socket can
//!   never work again ([`is_final`]). The session's limits on silence judge the rest.

use crate::again::{MatchKey, Whereabouts};
use crate::farewell::{Farewell, Reception};
use crate::message::{Message, MAX_DATAGRAM, OPEN_KEY};
use crate::session::{Lockstep, Phase};
use std::io::{self, ErrorKind};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs, UdpSocket};
use std::time::Duration;

/// Most datagrams read in one call, so that a flood cannot hold up the frame.
const MAX_READS: usize = 256;

/// Most farewells kept on one socket; the oldest goes first.
const MAX_FAREWELLS: usize = 8;

/// How long a port of a closed game may still be held by it: while the system writes down a crash,
/// or a program that hangs is being ended. The port is free as soon as the program is gone.
const PORT_GRACE: Duration = Duration::from_secs(10);

/// Why [`UdpLink::reopen`] cannot open the port a player had.
#[derive(Debug, thiserror::Error)]
pub enum ReopenError {
    /// The port is in use, perhaps by the closed game that is still ending. Try again next frame.
    #[error("{0} is still held, perhaps by the game that was closed")]
    Held(SocketAddr),
    /// The port has been in use for so long that another program must have it, or a game that hangs.
    #[error("{0} is taken by another program")]
    Taken(SocketAddr),
    /// The system keeps the port from this program: on Windows also when another one has it for
    /// itself alone.
    #[error("the system does not allow {0}")]
    Barred(SocketAddr),
    /// This computer does not have the address any more.
    #[error("this computer no longer has the address {0}")]
    Moved(SocketAddr),
    /// Anything else.
    #[error("cannot open the port: {0}")]
    Failed(io::Error),
}

/// A UDP socket that carries one session at a time.
#[derive(Debug)]
pub struct UdpLink {
    socket: UdpSocket,
    /// Where the peer was last heard, once there is one: the only address written to.
    peer: Option<SocketAddr>,
    /// What earlier sessions still say, and where their peers were last heard.
    farewells: Vec<(SocketAddr, Farewell)>,
    /// Asks the silent peer's computer about its port.
    knock: Option<Knock>,
}

/// Time between two knocks. A computer answers only about one datagram a second that finds a port
/// closed, and the updates of the session arrive there too. So many knocks have a good chance to
/// be the one that is answered.
const KNOCK_AGAIN: Duration = Duration::from_millis(20);

/// Knocks at the port of a peer that has fallen silent.
///
/// A computer without a program at the port usually says so (ICMP "port unreachable"), and the
/// system tells a socket that is connected to that one address. The session's own socket is not
/// connected, because the peer may move. Only a home network is asked: elsewhere a router stands
/// between the two and says the same of a port it does not forward.
#[derive(Debug)]
struct Knock {
    socket: UdpSocket,
    peer: SocketAddr,
    since: Duration,
}

impl Knock {
    fn new(peer: SocketAddr) -> io::Result<Self> {
        let socket = UdpSocket::bind((unspecified_for(peer), 0))?;
        socket.set_nonblocking(true)?;
        socket.connect(peer)?;
        Ok(Self {
            socket,
            peer,
            since: KNOCK_AGAIN,
        })
    }

    /// Lets `elapsed` time pass and returns whether the computer has said that the port is closed.
    fn is_refused(&mut self, elapsed: Duration) -> bool {
        let refused = |result: io::Result<usize>| {
            result.is_err_and(|error| {
                matches!(
                    error.kind(),
                    ErrorKind::ConnectionRefused | ErrorKind::ConnectionReset
                )
            })
        };
        let mut closed = refused(self.socket.recv(&mut [0; 1]));
        self.since += elapsed;
        if self.since >= KNOCK_AGAIN {
            self.since = Duration::ZERO;
            // The system reports a refusal once, to whichever call comes next.
            closed |= refused(self.socket.send(&[0]));
        }
        closed
    }
}

/// Whether `address` is in this computer or its home network.
fn is_near(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => {
            address.is_loopback() || address.is_private() || address.is_link_local()
        }
        IpAddr::V6(address) => {
            address.is_loopback() || address.is_unique_local() || address.is_unicast_link_local()
        }
    }
}

/// The address a socket that speaks to `peer` is opened on. One that speaks within this machine
/// opens nothing to the network.
const fn unspecified_for(peer: SocketAddr) -> IpAddr {
    match (peer.is_ipv4(), peer.ip().is_loopback()) {
        (true, true) => IpAddr::V4(Ipv4Addr::LOCALHOST),
        (true, false) => IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        (false, true) => IpAddr::V6(Ipv6Addr::LOCALHOST),
        (false, false) => IpAddr::V6(Ipv6Addr::UNSPECIFIED),
    }
}

impl UdpLink {
    /// Opens `address` for a guest to join, such as `0.0.0.0:7250`.
    ///
    /// # Errors
    /// Propagates the operating system's refusal, for example of a port in use.
    pub fn host(address: impl ToSocketAddrs) -> io::Result<Self> {
        Self::open(UdpSocket::bind(address)?, None)
    }

    /// Opens a socket to the host at `address`. Of a name with several addresses an IPv4 one is
    /// taken: a match is hosted on IPv4, and Windows and macOS often name an IPv6 address first.
    ///
    /// # Errors
    /// Fails when `address` names no host, or propagates the operating system's refusal.
    pub fn join(address: impl ToSocketAddrs) -> io::Result<Self> {
        let peer = address
            .to_socket_addrs()?
            .min_by_key(SocketAddr::is_ipv6)
            .ok_or_else(|| io::Error::new(ErrorKind::NotFound, "the address names no host"))?;
        Self::open(UdpSocket::bind((unspecified_for(peer), 0))?, Some(peer))
    }

    /// Opens `own`, the [`Self::local_address`] this player had in a match, to come back into it
    /// ([`Lockstep::coming_back`]). `peer` is where the partner was last heard
    /// ([`Self::peer_address`]). Either side may do so: what the partner still sends to the old port
    /// arrives, and this side speaks first.
    ///
    /// `waited` is the time since the first try. No system tells whose a port in use is, but a
    /// closed game soon lets go of it, so the time tells [`ReopenError::Held`] from
    /// [`ReopenError::Taken`]. A guest, or a host in a home network, may come back from any port
    /// instead ([`Self::join`] the partner).
    ///
    /// The socket sets no option on address reuse, because each means something else elsewhere: on
    /// Windows `SO_REUSEADDR` takes the port from whoever has it, on Linux two programs that set it
    /// share the port, and macOS shares it by `SO_REUSEPORT`. Without them all three refuse an
    /// address and port in use. One gap is left on Windows: a program that has the port on a single
    /// address of this computer does not keep this one from opening it on all, and gets what is
    /// sent to that address.
    ///
    /// # Errors
    /// Why the port cannot be opened. Nothing is held then.
    pub fn reopen(
        own: SocketAddr,
        peer: SocketAddr,
        waited: Duration,
    ) -> Result<Self, ReopenError> {
        let socket = UdpSocket::bind(own).map_err(|error| match error.kind() {
            ErrorKind::AddrInUse if waited < PORT_GRACE => ReopenError::Held(own),
            ErrorKind::AddrInUse => ReopenError::Taken(own),
            ErrorKind::PermissionDenied => ReopenError::Barred(own),
            ErrorKind::AddrNotAvailable => ReopenError::Moved(own),
            _ => ReopenError::Failed(error),
        })?;
        Self::open(socket, Some(peer)).map_err(ReopenError::Failed)
    }

    fn open(socket: UdpSocket, peer: Option<SocketAddr>) -> io::Result<Self> {
        socket.set_nonblocking(true)?;
        Ok(Self {
            socket,
            peer,
            farewells: Vec::new(),
            knock: None,
        })
    }

    /// The local address, whose port the operating system may have chosen.
    ///
    /// # Errors
    /// Propagates the operating system's failure.
    pub fn local_address(&self) -> io::Result<SocketAddr> {
        self.socket.local_addr()
    }

    /// Where the peer was last heard, once there is one.
    #[must_use]
    pub const fn peer_address(&self) -> Option<SocketAddr> {
        self.peer
    }

    /// Passes everything that has arrived to `session`, then lets `elapsed` time pass there. Call
    /// [`Self::send`] after the frame's ticks.
    ///
    /// # Errors
    /// Propagates a failure that no later attempt can undo, such as a missing permission. An
    /// unreachable peer or a full queue is none: the session notices the silence.
    pub fn receive(&mut self, session: &mut Lockstep, elapsed: Duration) -> io::Result<()> {
        // One byte more than allowed, so that an overlong datagram is not mistaken for a whole one.
        let mut buffer = [0; MAX_DATAGRAM + 1];
        let mut reads = 0;
        while let Some((length, sender)) = self.read(&mut buffer, &mut reads)? {
            let is_elsewhere = self.peer.map_or_else(
                || matches!(session.phase(), Phase::Returning),
                |peer| peer != sender,
            );
            if is_elsewhere {
                if session.receive_from_elsewhere(&buffer[..length]) {
                    self.peer = Some(sender);
                } else if let Some(answer) = session.answer_elsewhere(&buffer[..length]) {
                    // That a stranger cannot be answered is no fault of this session's socket.
                    send_to(&self.socket, &answer, sender).ok();
                }
                continue;
            }
            session.receive(sender.ip(), &buffer[..length]);
            if self.peer.is_none() {
                while let Some(datagram) = session.outgoing() {
                    send_to(&self.socket, &datagram, sender)?;
                }
                if !matches!(session.phase(), Phase::Waiting) {
                    self.peer = Some(sender);
                }
            }
        }
        session.advance(elapsed);
        self.knock(session, elapsed);
        self.tend_farewells(elapsed);
        Ok(())
    }

    /// Tells `session`, while its match is interrupted, if the peer's port is closed. A failure
    /// here is none of the session's.
    fn knock(&mut self, session: &mut Lockstep, elapsed: Duration) {
        let silent = self
            .peer
            .filter(|peer| session.outage_left().is_some() && is_near(peer.ip()));
        let Some(peer) = silent else {
            self.knock = None;
            return;
        };
        if self.knock.as_ref().is_none_or(|knock| knock.peer != peer) {
            self.knock = Knock::new(peer).ok();
        }
        if self
            .knock
            .as_mut()
            .is_some_and(|knock| knock.is_refused(elapsed))
        {
            session.note_closed_port();
        }
    }

    /// Reads up to the next datagram that is not an earlier session's. `reads` counts what this
    /// frame has read.
    fn read(
        &mut self,
        buffer: &mut [u8],
        reads: &mut usize,
    ) -> io::Result<Option<(usize, SocketAddr)>> {
        while *reads < MAX_READS {
            *reads += 1;
            let (length, sender) = match self.socket.recv_from(buffer) {
                Ok(received) => received,
                Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                Err(error) if is_final(System::HERE, error.raw_os_error()) => return Err(error),
                Err(_) => continue,
            };
            // Nobody can be answered at port 0: the attempt would look like a useless socket.
            if sender.port() == 0 {
                continue;
            }
            let is_earlier = self.farewells.iter_mut().any(|(address, farewell)| {
                let reception = farewell.receive(&buffer[..length]);
                if reception == Reception::New {
                    *address = sender;
                }
                reception != Reception::Foreign
            });
            if is_earlier {
                continue;
            }
            let datagram = &buffer[..length];
            let mut farewells = self.farewells.iter();
            let Some(answer) = farewells.find_map(|(_, it)| it.answer_return(datagram)) else {
                return Ok(Some((length, sender)));
            };
            // Whoever wants back into an earlier match, or gives it up, hears that it is over, if UDP
            // allows. Whoever waits in one that this side gives up hears that.
            send_to(&self.socket, &answer, sender).ok();
        }
        Ok(None)
    }

    /// Lets `elapsed` time pass for the farewells and sends what they say. One that is over goes,
    /// and so does one that cannot be sent, since the current session has nothing to do with it.
    fn tend_farewells(&mut self, elapsed: Duration) {
        let socket = &self.socket;
        self.farewells.retain_mut(|(address, farewell)| {
            farewell.advance(elapsed);
            while let Some(datagram) = farewell.outgoing() {
                if send_to(socket, &datagram, *address).is_err() {
                    return false;
                }
            }
            !farewell.is_over()
        });
    }

    /// Parts from the current session, whose `farewell` goes on from here if there is one. The
    /// socket is then free for a host's next session.
    pub fn part(&mut self, farewell: Option<Farewell>) {
        if let Some((peer, farewell)) = self.peer.take().zip(farewell) {
            self.carry(peer, farewell);
        }
    }

    /// Has `farewell`, of a session that was never on this socket, said to `peer` from here, beside
    /// whatever else goes on.
    pub fn carry(&mut self, peer: SocketAddr, farewell: Farewell) {
        self.farewells.push((peer, farewell));
        if self.farewells.len() > MAX_FAREWELLS {
            self.farewells.remove(0);
        }
    }

    /// Whether an earlier session still has something to say.
    #[must_use]
    pub fn has_farewells(&self) -> bool {
        !self.farewells.is_empty()
    }

    /// Goes on with the farewells alone, in place of [`Self::receive`] and [`Self::send`] while
    /// there is no session. A guest of one of those matches that asks for another one hears that
    /// this host has not hosted it yet. Anything else is dropped unanswered.
    ///
    /// # Errors
    /// As [`Self::receive`].
    pub fn linger(&mut self, elapsed: Duration) -> io::Result<()> {
        let mut buffer = [0; MAX_DATAGRAM + 1];
        let mut reads = 0;
        while let Some((length, sender)) = self.read(&mut buffer, &mut reads)? {
            if let Some(answer) = self.answer_last_guest(&buffer[..length]) {
                send_to(&self.socket, &answer, sender).ok();
            }
        }
        self.tend_farewells(elapsed);
        Ok(())
    }

    /// The answer to a hello of the guest of an earlier session, shorter than the hello.
    fn answer_last_guest(&self, datagram: &[u8]) -> Option<Vec<u8>> {
        let Ok(Message::Hello {
            token,
            again: Some(proof),
            ..
        }) = Message::decode(datagram, OPEN_KEY)
        else {
            return None;
        };
        let farewells = self.farewells.iter();
        farewells
            .filter_map(|(_, farewell)| farewell.link())
            .any(|link| link.key.proof(token) == proof)
            .then(|| Message::Busy.encode(token))
    }

    /// Tells the peer of the earlier match of `key` where this side's player is, and those of all
    /// others, as far as they are still told anything, that the player has parted from them.
    pub fn tell_whereabouts(&mut self, key: MatchKey, place: Whereabouts) {
        for (_, farewell) in &mut self.farewells {
            let Some(link) = farewell.link() else {
                continue;
            };
            if link.key == key {
                farewell.set_place(place);
            } else if link.place.is_some_and(|told| !told.is_final()) {
                farewell.set_place(Whereabouts::Elsewhere);
            }
        }
    }

    /// Tells every peer of an earlier match that was told where this side's player is that the
    /// program closes.
    pub fn tell_closed(&mut self) {
        for (_, farewell) in &mut self.farewells {
            if farewell.link().is_some_and(|link| link.place.is_some()) {
                farewell.set_place(Whereabouts::Closed);
            }
        }
    }

    /// Where the other player of the earlier match of `key` is
    /// ([`Lockstep::peer_whereabouts`]).
    #[must_use]
    pub fn peer_whereabouts(&self, key: MatchKey) -> Option<Whereabouts> {
        let mut farewells = self.farewells.iter();
        let is_of_match = |farewell: &Farewell| farewell.link().is_some_and(|it| it.key == key);
        let (_, farewell) = farewells.find(|(_, farewell)| is_of_match(farewell))?;
        farewell.peer_place()
    }

    /// Sends everything `session` has to say.
    ///
    /// # Errors
    /// As [`Self::receive`].
    pub fn send(&self, session: &mut Lockstep) -> io::Result<()> {
        while let Some(datagram) = session.outgoing() {
            self.send_datagram(&datagram)?;
        }
        Ok(())
    }

    /// Sends one datagram that a session gave out earlier, for a caller that holds them back.
    /// Without a peer it goes nowhere.
    ///
    /// # Errors
    /// As [`Self::receive`].
    pub fn send_datagram(&self, datagram: &[u8]) -> io::Result<()> {
        self.peer
            .map_or(Ok(()), |peer| send_to(&self.socket, datagram, peer))
    }
}

/// Sends one datagram. One that the system cannot take now is lost like any other.
fn send_to(socket: &UdpSocket, datagram: &[u8], address: SocketAddr) -> io::Result<()> {
    match socket.send_to(datagram, address) {
        Err(error) if is_final(System::HERE, error.raw_os_error()) => Err(error),
        _ => Ok(()),
    }
}

/// A family of operating systems with the same numbers for the errors of a socket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum System {
    Linux,
    /// macOS, and the BSDs it has its numbers from.
    Bsd,
    Windows,
}

impl System {
    /// The system this is built for.
    const HERE: Self = if cfg!(windows) {
        Self::Windows
    } else if cfg!(any(target_os = "linux", target_os = "android")) {
        Self::Linux
    } else {
        Self::Bsd
    };
}

/// Whether the error `code` of `system` says that this socket, used this way, can never work:
/// - no permission: `EPERM` (a firewall on this machine), `EACCES`;
/// - an address of the wrong kind: `EINVAL`, `EDESTADDRREQ`, `EPROTONOSUPPORT`, `EOPNOTSUPP`,
///   `EPFNOSUPPORT`, `EAFNOSUPPORT`;
/// - no usable socket or memory: `EBADF`, `EFAULT`, `EPIPE`, `ENOTSOCK`, `ENOTCONN`, `ESHUTDOWN`,
///   `WSANOTINITIALISED`.
///
/// Everything else may pass: a peer asleep, a cable pulled, an address lost for a moment, a full
/// queue, a datagram too long. An error without a code is the standard library's own refusal of
/// the arguments, and final.
fn is_final(system: System, code: Option<i32>) -> bool {
    let Some(code) = code else {
        return true;
    };
    match system {
        System::Linux => matches!(
            code,
            1 | 9 | 13 | 14 | 22 | 32 | 88 | 89 | 93 | 95 | 96 | 97 | 107 | 108
        ),
        System::Bsd => matches!(
            code,
            1 | 9 | 13 | 14 | 22 | 32 | 38 | 39 | 43 | 45 | 46 | 47 | 57 | 58 | 102
        ),
        System::Windows => matches!(
            code,
            10009
                | 10013
                | 10014
                | 10022
                | 10038
                | 10039
                | 10043
                | 10045
                | 10046
                | 10047
                | 10057
                | 10058
                | 10093
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lost_datagram_ends_no_match_and_a_useless_socket_does() {
        // In this order: would block, message too long, address not available, network down,
        // network unreachable, reset by the network, connection reset, no buffer space,
        // connection refused, host down, host unreachable.
        let passing = [
            (
                System::Linux,
                [11, 90, 99, 100, 101, 102, 104, 105, 111, 112, 113],
            ),
            (System::Bsd, [35, 40, 49, 50, 51, 52, 54, 55, 61, 64, 65]),
            (
                System::Windows,
                [
                    10035, 10040, 10049, 10050, 10051, 10052, 10054, 10055, 10061, 10064, 10065,
                ],
            ),
        ];
        for (system, codes) in passing {
            for code in codes {
                assert!(!is_final(system, Some(code)), "{system:?} {code}");
            }
        }
        // No permission, bad socket, invalid argument, not a socket, address family.
        let last = [
            (System::Linux, [13, 9, 22, 88, 97]),
            (System::Bsd, [13, 9, 22, 38, 47]),
            (System::Windows, [10013, 10009, 10022, 10038, 10047]),
        ];
        for (system, codes) in last {
            for code in codes {
                assert!(is_final(system, Some(code)), "{system:?} {code}");
            }
        }
        assert!(is_final(System::HERE, None));
    }
}
