//! The addresses on a waiting host's screen, kept those of now.
//!
//! # Responsibility
//! Owns [`ShownAddresses`]: which addresses the host reads out, which of those shown before are no
//! longer good, and which one is in the clipboard. [`follow_addresses`] asks the operating system
//! again every [`INTERVAL`] while a host waits, because a computer's address can change meanwhile:
//! IPv6 renews it by itself, and a router may hand out another one.
//!
//! # Invariants
//! - The operating system is asked on a thread, so that a slow answer delays no frame.
//! - A reading counts only once it has been the same several times in a row, so that a network that
//!   is gone for a moment changes nothing on the screen.

use std::sync::mpsc::{sync_channel, Receiver, TryRecvError};
use std::sync::Mutex;
use std::time::Duration;

use bevy::prelude::*;

use super::addresses::{host_addresses, HostAddress, Reach};
use super::view::{joined, NetView};
use super::NetScreens;

/// Time from one reading of the addresses to the next.
const INTERVAL: Duration = Duration::from_secs(2);

/// Readings in a row after which an address that was not there before is shown.
const READINGS_OF_NEW: u8 = 2;

/// The same if addresses are only missing: a cable or a radio network is often back by then.
const READINGS_OF_LOSS: u8 = 5;

/// A reading of one [`Reach`] that differs from what is shown, and how often in a row it was made.
type Pending = (Vec<HostAddress>, u8);

/// What a waiting host's screen says of this computer's addresses.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ShownAddresses {
    /// The addresses to pass on, the likeliest first.
    now: Vec<HostAddress>,
    /// Those that were shown since the host began to wait and are not this computer's any more.
    outdated: Vec<HostAddress>,
    /// The text the player has put into the clipboard.
    copied: Option<String>,
    /// What may soon be shown, for each of [`Reach::ALL`].
    pending: [Pending; Reach::ALL.len()],
}

impl ShownAddresses {
    /// Shows `addresses`, which are in the order of [`Reach`].
    #[must_use]
    pub fn new(addresses: Vec<HostAddress>) -> Self {
        Self {
            now: addresses,
            ..Self::default()
        }
    }

    /// The addresses to pass on, the likeliest first.
    #[must_use]
    pub fn now(&self) -> &[HostAddress] {
        &self.now
    }

    /// The address for a friend elsewhere, which counts as copied from now on.
    pub(super) fn copy(&mut self) -> Option<String> {
        self.copied = joined(&self.now, Reach::Everywhere);
        self.copied.clone()
    }

    /// Whether the player has copied the address for a friend elsewhere that is shown now.
    #[must_use]
    pub fn is_copied(&self) -> bool {
        self.copied.is_some() && self.copied == joined(&self.now, Reach::Everywhere)
    }

    /// Takes in what the operating system says now.
    pub(super) fn take(&mut self, reading: &[HostAddress]) {
        let of = |all: &[HostAddress], reach| -> Vec<HostAddress> {
            let those = all.iter().filter(|known| known.reach == reach);
            those.copied().collect()
        };
        let mut now = Vec::with_capacity(reading.len());
        for (reach, (pending, readings)) in Reach::ALL.into_iter().zip(&mut self.pending) {
            let (shown, found) = (of(&self.now, reach), of(reading, reach));
            if found == shown {
                *readings = 0;
                now.extend(shown);
                continue;
            }
            *readings = if *readings > 0 && *pending == found {
                *readings + 1
            } else {
                1
            };
            let is_new = found.iter().any(|address| !shown.contains(address));
            let enough = if is_new {
                READINGS_OF_NEW
            } else {
                READINGS_OF_LOSS
            };
            if *readings >= enough {
                *readings = 0;
                now.extend(found);
            } else {
                *pending = found;
                now.extend(shown);
            }
        }
        let gone = std::mem::replace(&mut self.now, now);
        self.outdated.extend(gone);
        let now = &self.now;
        self.outdated.retain(|address| !now.contains(address));
    }

    /// What the player reads if they may have passed on an address that is no longer good.
    pub(super) fn change_words(&self) -> Option<String> {
        let first = self.outdated.first()?;
        let is_one_kind = self.outdated.iter().all(|it| it.reach == first.reach);
        // A screen without any address says so itself.
        if self.now.is_empty() {
            return None;
        }
        let kind = match first.reach {
            _ if !is_one_kind => {
                return Some(
                    "Your addresses have changed: whoever has an old one needs the new one.".into(),
                )
            }
            Reach::Home => "home",
            Reach::Everywhere => "IPv6",
            Reach::PrivateNetwork => "VPN",
        };
        Some(if self.now.iter().any(|it| it.reach == first.reach) {
            format!("Your {kind} address has changed: whoever has the old one needs the new one.")
        } else {
            format!("Your {kind} address is gone: nobody can join it any more.")
        })
    }
}

/// Reads the addresses of a waiting host again and again.
#[derive(Debug)]
pub(in crate::skirmish) struct AddressReader {
    /// Asks for the addresses with a port.
    source: fn(u16) -> Vec<HostAddress>,
    /// The port hosted on, while a host waits.
    port: Option<u16>,
    /// When to read next, on the clock of [`Self::poll`].
    due: Duration,
    /// The thread that reads.
    reading: Option<Mutex<Receiver<Vec<HostAddress>>>>,
}

impl Default for AddressReader {
    fn default() -> Self {
        Self::of(host_addresses)
    }
}

impl AddressReader {
    const fn of(source: fn(u16) -> Vec<HostAddress>) -> Self {
        Self {
            source,
            port: None,
            due: Duration::ZERO,
            reading: None,
        }
    }

    /// The addresses for `port`, on the frame at `now` on which a reading is there. `port` is
    /// `None` while nobody waits.
    fn poll(&mut self, port: Option<u16>, now: Duration) -> Option<Vec<HostAddress>> {
        if self.port != port {
            // What is still being read is of another wait.
            self.reading = None;
            self.port = port;
            self.due = now + INTERVAL;
        }
        let port = port?;
        if let Some(reading) = &mut self.reading {
            let answer = reading.get_mut().ok()?.try_recv();
            if answer == Err(TryRecvError::Empty) {
                return None;
            }
            self.reading = None;
            self.due = now + INTERVAL;
            return answer.ok();
        }
        if now >= self.due {
            let (sender, receiver) = sync_channel(1);
            self.reading = Some(Mutex::new(receiver));
            let source = self.source;
            std::thread::spawn(move || {
                // Nobody listens when the host has stopped waiting meanwhile.
                let _ = sender.send(source(port));
            });
        }
        None
    }
}

/// Keeps the addresses on a waiting host's screen those of now.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub(in crate::skirmish) fn follow_addresses(
    mut reader: Local<'_, AddressReader>,
    time: Res<'_, Time<Real>>,
    mut net: ResMut<'_, NetScreens>,
) {
    let port = match net.view() {
        NetView::Hosting { port, .. } => Some(*port),
        _ => None,
    };
    if let Some(reading) = reader.poll(port, time.elapsed()) {
        if let NetView::Hosting { addresses, .. } = &mut net.view {
            addresses.take(&reading);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), std::net::AddrParseError>;

    const HOME: &str = "192.168.1.20:7250";
    const OLD: &str = "[2001:db8::a]:7250";
    const NEW: &str = "[2001:db8::b]:7250";

    /// The addresses of `texts`: IPv4 ones are of the home network, IPv6 ones public.
    fn known(texts: &[&str]) -> Result<Vec<HostAddress>, std::net::AddrParseError> {
        let one = |text: &&str| {
            let address: std::net::SocketAddr = text.parse()?;
            let reach = if address.is_ipv4() {
                Reach::Home
            } else {
                Reach::Everywhere
            };
            Ok(HostAddress { address, reach })
        };
        texts.iter().map(one).collect()
    }

    /// Takes in `texts` so often in a row.
    fn read(shown: &mut ShownAddresses, texts: &[&str], times: u8) -> TestResult {
        let reading = known(texts)?;
        for _ in 0..times {
            shown.take(&reading);
        }
        Ok(())
    }

    #[test]
    fn a_new_address_replaces_the_old_one_and_the_copied_one_is_no_longer_right() -> TestResult {
        let mut shown = ShownAddresses::new(known(&[HOME, OLD])?);
        assert_eq!(shown.copy().as_deref(), Some(OLD));
        let before = shown.clone();
        read(&mut shown, &[HOME, OLD], 9)?;
        assert_eq!(shown, before, "nothing has changed");

        read(&mut shown, &[HOME, NEW], READINGS_OF_NEW)?;
        assert_eq!(shown.now(), known(&[HOME, NEW])?);
        assert!(!shown.is_copied());
        let words = shown.change_words().unwrap_or_default();
        assert!(
            words.starts_with("Your IPv6 address has changed"),
            "{words}"
        );
        // Copying the new one does not reach the friend who has the old one.
        assert_eq!(shown.copy().as_deref(), Some(NEW));
        assert!(shown.is_copied() && shown.change_words().is_some());
        Ok(())
    }

    #[test]
    fn a_network_that_is_gone_for_a_moment_changes_nothing() -> TestResult {
        let mut shown = ShownAddresses::new(known(&[HOME, OLD])?);
        shown.copy();
        let screen = |shown: &ShownAddresses| {
            let words = shown.change_words();
            (shown.now().to_vec(), shown.is_copied(), words)
        };
        let before = screen(&shown);
        for (gone, times) in [
            (&[][..], READINGS_OF_LOSS - 1),
            (&[HOME], READINGS_OF_LOSS - 1),
            // Another network takes its place until it is back.
            (&["10.0.0.5:7250", NEW], READINGS_OF_NEW - 1),
        ] {
            read(&mut shown, gone, times)?;
            assert_eq!(screen(&shown), before, "{gone:?}");
            read(&mut shown, &[HOME, OLD], 1)?;
            assert_eq!(screen(&shown), before, "{gone:?}");
        }
        Ok(())
    }

    #[test]
    fn a_lost_address_is_said_to_be_gone_until_it_is_back() -> TestResult {
        let mut shown = ShownAddresses::new(known(&[HOME, OLD])?);
        shown.copy();
        read(&mut shown, &[HOME], READINGS_OF_LOSS)?;
        assert_eq!(shown.now(), known(&[HOME])?);
        let words = shown.change_words().unwrap_or_default();
        assert!(words.starts_with("Your IPv6 address is gone"), "{words}");
        read(&mut shown, &[], READINGS_OF_LOSS)?;
        assert_eq!(shown.now(), []);
        assert_eq!(shown.change_words(), None);

        read(&mut shown, &[HOME, OLD], READINGS_OF_NEW)?;
        assert_eq!(shown.now(), known(&[HOME, OLD])?);
        assert_eq!(shown.change_words(), None, "what was passed on is right");
        assert!(shown.is_copied());
        // One more address makes none of the others wrong.
        read(&mut shown, &[HOME, "10.0.0.5:7250", OLD], READINGS_OF_NEW)?;
        assert_eq!((shown.now().len(), shown.change_words()), (3, None));
        // Two kinds at once.
        read(&mut shown, &["10.0.0.5:7250", NEW], READINGS_OF_LOSS)?;
        let words = shown.change_words().unwrap_or_default();
        assert!(words.starts_with("Your addresses have changed"), "{words}");
        Ok(())
    }

    #[test]
    fn the_addresses_are_read_every_interval_while_a_host_waits() {
        let mut reader = AddressReader::of(|port| {
            vec![HostAddress {
                address: ([192, 168, 1, 20], port).into(),
                reach: Reach::Home,
            }]
        });
        let begun = Duration::from_secs(100);
        let moment = Duration::from_millis(1);
        let almost = INTERVAL.saturating_sub(moment);
        assert_eq!(reader.poll(None, begun), None);
        assert!(reader.reading.is_none(), "nobody waits");
        assert_eq!(reader.poll(Some(7250), begun), None);
        assert_eq!(reader.poll(Some(7250), begun + almost), None);
        assert!(reader.reading.is_none(), "read when Host was pressed");

        let due = begun + INTERVAL;
        let answer = |reader: &mut AddressReader| {
            // The thread may take its time on a busy machine.
            (0..10_000).find_map(|_| {
                std::thread::sleep(moment);
                reader.poll(Some(7250), due)
            })
        };
        let ports = answer(&mut reader).map(|all| all[0].address.port());
        assert_eq!(ports, Some(7250));
        assert_eq!(reader.poll(Some(7250), due + almost), None);
        assert!(reader.reading.is_none(), "not on every frame");
        assert_eq!(reader.poll(Some(7250), due + INTERVAL), None);
        assert!(reader.reading.is_some());
        assert_eq!(reader.poll(None, due + INTERVAL), None);
        assert!(reader.reading.is_none(), "the host has stopped waiting");
    }
}
