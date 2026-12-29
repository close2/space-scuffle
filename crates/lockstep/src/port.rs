//! One open UDP socket, and the address of this computer that each of its datagrams was sent to.
//!
//! # Responsibility
//! [`Port`] reads a datagram together with its [`Way`], and sends one along a way.
//!
//! # Why the own address matters
//! A computer can have several addresses, and gets new ones: systems renew the temporary IPv6 address
//! while the old one goes on working. A socket that is open on all of them sends from the one the system
//! prefers now. The other player's router lets in only what comes from the address they wrote to, so an
//! answer has to come from there. Binding the socket to one address would do that too, and shut out
//! everybody who uses another one.
//!
//! # Invariants
//! - An address of this computer that is gone holds nothing up: the system chooses then, for each
//!   datagram anew, so the address is used again once it is back.
//! - Where the system does not tell the address, a way has none, and the system chooses.
//! - One read gives one datagram. Linux hands several of one sender over at once when `quinn-udp` has
//!   opened the socket, and they are taken apart here.

use crate::sockets::settled;
use quinn_udp::{RecvMeta, Transmit, UdpSocketState};
use std::io::{self, ErrorKind, IoSliceMut};
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::ops::Range;

/// The most bytes a system hands over at once, however many datagrams they are.
const MAX_READ: usize = u16::MAX as usize;

/// Both ends of what goes to and fro between this computer and another one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Way {
    /// The other end.
    pub(crate) peer: SocketAddr,
    /// The address of this computer that the peer writes to. The system chooses one if it is `None`.
    pub(crate) own: Option<IpAddr>,
}

impl Way {
    /// The way to `peer` from the address that the system chooses.
    pub(crate) const fn to(peer: SocketAddr) -> Self {
        Self { peer, own: None }
    }
}

/// Whether answers can come from `own`, where a datagram was sent to. Not from a group's address, and
/// a link-local one is left to the system: it is the only one of its interface, whose number would have
/// to go with it.
const fn can_answer(own: IpAddr) -> bool {
    match own {
        IpAddr::V4(own) => !own.is_multicast() && !own.is_broadcast() && !own.is_unspecified(),
        IpAddr::V6(own) => {
            !own.is_multicast() && !own.is_unicast_link_local() && !own.is_unspecified()
        }
    }
}

/// What one read brought: datagrams of equal length from one sender, of which the last may be shorter.
#[derive(Debug)]
struct Batch {
    bytes: Box<[u8]>,
    /// The part of `bytes` that nobody has taken yet.
    rest: Range<usize>,
    /// The length of each datagram but the last.
    stride: usize,
    way: Way,
}

impl Batch {
    /// Copies the next datagram into `buffer`, as far as it has room, and returns the length copied.
    fn take(&mut self, buffer: &mut [u8]) -> usize {
        let end = self.rest.end.min(self.rest.start + self.stride);
        let datagram = &self.bytes[self.rest.start..end];
        self.rest.start = end;
        let length = datagram.len().min(buffer.len());
        buffer[..length].copy_from_slice(&datagram[..length]);
        length
    }
}

/// An open socket of one family. No call blocks.
#[derive(Debug)]
pub(crate) struct Port {
    socket: UdpSocket,
    /// Whether the socket is open on every address of this computer. Otherwise there is no choice.
    is_everywhere: bool,
    /// What it takes to read and set the own address, unless the system has no way to.
    ways: Option<Box<(UdpSocketState, Batch)>>,
}

impl Port {
    pub(crate) fn new(socket: UdpSocket) -> io::Result<Self> {
        socket.set_nonblocking(true)?;
        let own = socket.local_addr()?;
        let batch = || Batch {
            bytes: vec![0; MAX_READ].into(),
            rest: 0..0,
            stride: 0,
            way: Way::to(own),
        };
        let state = UdpSocketState::new((&socket).into()).ok();
        Ok(Self {
            is_everywhere: own.ip().is_unspecified(),
            ways: state.map(|state| Box::new((state, batch()))),
            socket,
        })
    }

    /// The local address of the socket.
    pub(crate) fn local_address(&self) -> io::Result<SocketAddr> {
        self.socket.local_addr()
    }

    /// Reads one datagram and the way it came. What does not fit into `buffer` is cut off or an error,
    /// as the system has it. [`ErrorKind::WouldBlock`] if there is none.
    pub(crate) fn receive(&mut self, buffer: &mut [u8]) -> io::Result<(usize, Way)> {
        let Some((state, batch)) = self.ways.as_deref_mut() else {
            let (length, sender) = self.socket.recv_from(buffer)?;
            return Ok((length, Way::to(settled(sender))));
        };
        if batch.rest.is_empty() {
            let mut meta = [RecvMeta::default()];
            let mut slices = [IoSliceMut::new(&mut batch.bytes)];
            state.recv((&self.socket).into(), &mut slices, &mut meta)?;
            let [meta] = meta;
            batch.rest = 0..meta.len;
            batch.stride = if meta.stride == 0 {
                meta.len
            } else {
                meta.stride
            };
            batch.way = Way {
                peer: settled(meta.addr),
                own: meta
                    .dst_ip
                    .filter(|own| self.is_everywhere && can_answer(*own)),
            };
        }
        Ok((batch.take(buffer), batch.way))
    }

    /// Sends one datagram along `way`, from the address the system chooses if this computer has the
    /// one of the way no longer.
    pub(crate) fn send(&self, datagram: &[u8], way: Way) -> io::Result<()> {
        if let (Some((state, _)), Some(own)) = (self.ways.as_deref(), way.own) {
            let transmit = Transmit {
                destination: way.peer,
                ecn: None,
                contents: datagram,
                segment_size: None,
                src_ip: Some(own),
            };
            // Systems disagree about the error of an address that is gone, so any error is taken for it.
            // The queue is as full for the other address.
            match state.try_send((&self.socket).into(), &transmit) {
                Err(error) if error.kind() != ErrorKind::WouldBlock => {}
                result => return result,
            }
        }
        self.socket.send_to(datagram, way.peer).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread::sleep;
    use std::time::Duration;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// Reads the next datagram, for up to two seconds.
    fn read(port: &mut Port, buffer: &mut [u8]) -> io::Result<(usize, Way)> {
        for _ in 0..200 {
            match port.receive(buffer) {
                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                    sleep(Duration::from_millis(10));
                }
                result => return result,
            }
        }
        Err(ErrorKind::TimedOut.into())
    }

    fn everywhere() -> io::Result<(Port, u16)> {
        let port = Port::new(UdpSocket::bind("0.0.0.0:0")?)?;
        let number = port.local_address()?.port();
        Ok((port, number))
    }

    #[test]
    fn an_own_address_that_does_not_exist_leaves_the_choice_to_the_system() -> TestResult {
        let (port, _) = everywhere()?;
        let mut peer = Port::new(UdpSocket::bind("127.0.0.1:0")?)?;
        // An address for documentation, which no computer has.
        let gone = Way {
            peer: peer.local_address()?,
            own: Some("192.0.2.1".parse()?),
        };
        let mut buffer = [0; 8];
        for word in [b"one", b"two"] {
            port.send(word, gone)?;
            let (length, way) = read(&mut peer, &mut buffer)?;
            assert_eq!(&buffer[..length], word);
            assert!(way.peer.ip().is_loopback());
        }
        Ok(())
    }

    #[test]
    fn answers_come_only_from_an_address_of_one_computer() -> TestResult {
        for (own, can) in [
            ("192.168.1.20", true),
            ("2001:db8::1", true),
            ("::1", true),
            ("224.0.0.1", false),
            ("255.255.255.255", false),
            ("ff02::1", false),
            ("fe80::1", false),
        ] {
            assert_eq!(can_answer(own.parse()?), can, "{own}");
        }
        Ok(())
    }

    /// A sender that lets the system cut one buffer into datagrams is what makes Linux hand them over
    /// at once for certain. Elsewhere they are sent one by one.
    #[test]
    fn datagrams_that_arrive_together_are_read_one_by_one() -> TestResult {
        let (mut port, number) = everywhere()?;
        let sender = Port::new(UdpSocket::bind("127.0.0.1:0")?)?;
        let to = SocketAddr::from(([127, 0, 0, 1], number));
        let words = b"aaaabbbbcccc!!";
        let (state, _) = sender
            .ways
            .as_deref()
            .ok_or("this system tells no address")?;
        if state.max_gso_segments() >= 4 {
            let transmit = Transmit {
                destination: to,
                ecn: None,
                contents: words,
                segment_size: Some(4),
                src_ip: None,
            };
            state.try_send((&sender.socket).into(), &transmit)?;
        } else {
            for word in words.chunks(4) {
                sender.send(word, Way::to(to))?;
            }
        }
        sender.send(b"", Way::to(to))?;
        sender.send(b"overlong", Way::to(to))?;
        sender.send(b"end", Way::to(to))?;
        let mut buffer = [0; 5];
        for word in [&b"aaaa"[..], b"bbbb", b"cccc", b"!!", b"", b"overl", b"end"] {
            let (length, way) = read(&mut port, &mut buffer)?;
            assert_eq!(&buffer[..length], word);
            assert_eq!(way.peer, sender.local_address()?);
        }
        Ok(())
    }

    #[test]
    fn probe() -> TestResult {
        for (all, client, owns) in [
            ("0.0.0.0:0", "127.0.0.1:0", vec!["127.0.0.1", "127.0.0.2", "127.0.0.3"]),
            ("0.0.0.0:0", "10.77.0.1:0", vec!["10.77.0.1", "10.77.0.2", "10.77.0.3", "192.0.2.1"]),
            ("[::]:0", "[fd77::1]:0", vec!["fd77::1", "fd77::2", "fd77::3", "2001:db8::1"]),
        ] {
            for own in owns {
                let own: IpAddr = own.parse()?;
                let mut port = Port::new(UdpSocket::bind(all)?)?;
                let number = port.local_address()?.port();
                let socket = match UdpSocket::bind(client) {
                    Ok(socket) => socket,
                    Err(error) => { println!("PROBE {client}: bind {error}"); continue; }
                };
                socket.set_read_timeout(Some(Duration::from_millis(500)))?;
                let sent = socket.send_to(b"ask", (own, number));
                let mut buffer = [0; 8];
                let heard = read(&mut port, &mut buffer);
                let peer = socket.local_addr()?;
                let (state, _) = port.ways.as_deref().ok_or("no ways")?;
                let transmit = Transmit { destination: peer, ecn: None, contents: b"yes", segment_size: None, src_ip: Some(own) };
                let raw = state.try_send((&port.socket).into(), &transmit);
                let pinned = socket.recv_from(&mut buffer);
                let plain = port.socket.send_to(b"yes", peer);
                let chosen = socket.recv_from(&mut buffer);
                let bound = UdpSocket::bind((own, 0)).and_then(|it| it.send_to(b"yes", peer));
                let from_bound = socket.recv_from(&mut buffer);
                println!("PROBE {client} -> {own}: sent {sent:?}; heard {heard:?}; pinned {raw:?} from {pinned:?}; plain {plain:?} from {chosen:?}; bound {bound:?} from {from_bound:?}");
            }
        }
        Ok(())
    }
}
