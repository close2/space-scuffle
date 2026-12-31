//! What a player types to host or join a match, and what is made of it.
//!
//! # Responsibility
//! Owns the typed texts ([`Entry`]), which are kept between matches like the picks on the setup
//! screen, the checks that turn them into a [`HostRequest`] or a [`JoinRequest`], and the reasons
//! for refusing them ([`EntryError`]).
//!
//! # Invariants
//! - Nothing here looks up a name or sends anything.
//! - Only names of files and loadouts that are legal [`Slug`]s are ever sent.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::PathBuf;

use lockstep::{Label, LabelError, MatchKey, Slug};
use sim_types::PlayerSlot;

use crate::content_identity::map_slug;
use crate::net_match::look_up::{LookUp, NameServer};
use crate::skirmish::content::{MapChoice, SkirmishContent};
use crate::skirmish::Choices;

/// The UDP port a host opens unless the player types another. No known service uses it.
pub const DEFAULT_PORT: u16 = 7250;

/// Most characters of a player's name, typed or shown.
pub const NAME_CHARACTERS: usize = 24;

/// Longest host name the internet's name service allows, in bytes.
const HOST_NAME_BYTES: usize = 253;

/// Longest part of a host name between two dots, in bytes.
const HOST_PART_BYTES: usize = 63;

/// Why nobody can host or join with what was typed and picked.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EntryError {
    /// The name is empty.
    #[error("Type your name first.")]
    NoName,
    /// The name is too long for a name to show.
    #[error("Your name may have at most {NAME_CHARACTERS} letters.")]
    LongName,
    /// The name has few enough letters, but those take more bytes than are sent.
    #[error("Your name is too long to be sent. Take a few letters off.")]
    LargeName,
    /// The name cannot be sent.
    #[error("Your name cannot be used: {0}.")]
    Name(#[from] LabelError),
    /// The address is empty.
    #[error("Type the address the host gave you.")]
    NoAddress,
    /// The address is neither a number nor a name of a computer.
    #[error(
        "This is not an address. It looks like 192.168.1.20, 192.168.1.20:{DEFAULT_PORT}, \
         [2001:db8::1]:{DEFAULT_PORT} or a name like ada-pc.local."
    )]
    Address,
    /// The address has a letter that is not looked up here, such as an umlaut.
    #[error(
        "The address may have only the letters a to z, without accents. Type the host's number, like \
         192.168.1.20."
    )]
    Letters,
    /// The address is written like one of a web page.
    #[error(
        "Type the address without \"http://\", like 192.168.1.20 or 192.168.1.20:{DEFAULT_PORT}."
    )]
    WebAddress,
    /// The address is an IPv6 one that means nothing without the interface it is reached over, whose
    /// name differs on every computer.
    #[error(
        "An address that begins with fe80 does not lead to the host. Type another one that the \
         host's screen shows."
    )]
    LinkLocal,
    /// The port is no number a port can have.
    #[error("The port must be a number from 1 to 65535.")]
    Port,
    /// A faction or a map is not picked.
    #[error("Pick a faction and a map first.")]
    NothingPicked,
    /// The picked map or faction has a name that no other machine would accept.
    #[error("{0} cannot be played over a network: its file name may only hold a-z, 0-9, _ and -.")]
    Unsendable(String),
}

/// The texts as typed. Kept for the next match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The player's name.
    pub name: String,
    /// Whether this computer has no letters for a part of the name, which the field then shows as
    /// boxes.
    pub lacks_letters: bool,
    /// The address to join, with or without a port.
    pub address: String,
    /// The port to host on.
    pub port: String,
}

impl Default for Entry {
    fn default() -> Self {
        Self {
            name: String::new(),
            lacks_letters: false,
            address: String::new(),
            port: DEFAULT_PORT.to_string(),
        }
    }
}

/// Where a host can be reached.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JoinAddress {
    /// An IPv4 address, an IPv6 address without brackets, or the name of a computer, which has yet to be
    /// looked up. The number of an interface may follow an IPv6 address behind a `%`.
    pub host: String,
    /// The host's UDP port.
    pub port: u16,
}

impl JoinAddress {
    /// Reads `text`, which names [`DEFAULT_PORT`] when it holds no port. An IPv6 address stands in
    /// brackets before a port and may do so without one.
    ///
    /// # Errors
    /// Refuses what cannot be an address, without looking it up.
    pub fn parse(text: &str) -> Result<Self, EntryError> {
        Self::parse_at(text, DEFAULT_PORT)
    }

    /// As [`Self::parse`], where `usual` is the port of a `text` that holds none.
    ///
    /// # Errors
    /// As [`Self::parse`].
    pub fn parse_at(text: &str, usual: u16) -> Result<Self, EntryError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(EntryError::NoAddress);
        }
        if text.contains("://") {
            return Err(EntryError::WebAddress);
        }
        let (host, port) = if let Some(rest) = text.strip_prefix('[') {
            let (host, rest) = rest.split_once(']').ok_or(EntryError::Address)?;
            let port = match rest.strip_prefix(':') {
                None if !rest.is_empty() => return Err(EntryError::Address),
                port => port,
            };
            (parse_ipv6(host)?, port)
        } else if text.matches(':').count() > 1 {
            // Without brackets, every colon is the address's own.
            (parse_ipv6(text)?, None)
        } else {
            let (host, port) = match text.split_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (text, None),
            };
            // A name may end in a dot, which says that it is whole. A number may not.
            let whole = host.strip_suffix('.').filter(|name| is_host_name(name));
            let host = whole.unwrap_or(host);
            if host.parse::<Ipv4Addr>().is_err() && !is_host_name(host) {
                let is_foreign = |letter: char| letter.is_alphabetic() && !letter.is_ascii();
                return Err(if host.contains(is_foreign) {
                    EntryError::Letters
                } else {
                    EntryError::Address
                });
            }
            (host.to_owned(), port)
        };
        let port = port.map_or(Ok(usual), parse_port)?;
        Ok(Self { host, port })
    }

    /// The computer called `host`, if that can be a name and is no IP address.
    pub(super) fn named(host: &str, port: u16) -> Option<Self> {
        let host = host.to_owned();
        (is_host_name(&host) && port != 0)
            .then_some(Self { host, port })
            .filter(Self::is_name)
    }

    /// Begins to ask `names` where this is.
    pub(super) fn look_up(&self, names: &NameServer) -> LookUp {
        names.look_up(&self.host, self.port, self.is_name())
    }

    /// Whether this is a name, which may stand for another address each time it is looked up.
    #[must_use]
    pub fn is_name(&self) -> bool {
        !self.host.contains(':') && self.host.parse::<IpAddr>().is_err()
    }
}

impl From<SocketAddr> for JoinAddress {
    /// Where a host was heard. A link-local address leads there only with the number of its interface.
    fn from(address: SocketAddr) -> Self {
        let host = match address {
            SocketAddr::V6(given) if given.scope_id() != 0 => {
                format!("{}%{}", given.ip(), given.scope_id())
            }
            _ => address.ip().to_string(),
        };
        let port = address.port();
        Self { host, port }
    }
}

impl fmt::Display for JoinAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.host.contains(':') {
            write!(f, "[{}]:{}", self.host, self.port)
        } else {
            write!(f, "{}:{}", self.host, self.port)
        }
    }
}

/// Reads an IPv6 address without brackets, in its shortest form.
fn parse_ipv6(text: &str) -> Result<String, EntryError> {
    // The name of an interface may follow, after a `%`.
    let (address, interface) = match text.split_once('%') {
        Some((address, interface)) => (address, Some(interface)),
        None => (text, None),
    };
    let address: Ipv6Addr = address.parse().map_err(|_| EntryError::Address)?;
    if address.is_unicast_link_local() {
        return Err(EntryError::LinkLocal);
    }
    if interface.is_some() || address.is_unspecified() || address.is_multicast() {
        return Err(EntryError::Address);
    }
    Ok(address.to_canonical().to_string())
}

/// Whether `text` could name a computer. A name whose last part is a number is a mistyped IP
/// address, because no such name exists.
fn is_host_name(text: &str) -> bool {
    let part = |part: &str| {
        (1..=HOST_PART_BYTES).contains(&part.len())
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    };
    let last = text.rsplit('.').next().unwrap_or_default();
    text.len() <= HOST_NAME_BYTES
        && text.split('.').all(part)
        && !last.bytes().all(|byte| byte.is_ascii_digit())
}

/// Reads a port, which 0 is not.
pub(in crate::skirmish) fn parse_port(text: &str) -> Result<u16, EntryError> {
    let port = text.trim().parse().map_err(|_| EntryError::Port)?;
    if port == 0 {
        return Err(EntryError::Port);
    }
    Ok(port)
}

/// Checks the player's own name.
pub(in crate::skirmish) fn parse_name(text: &str) -> Result<Label, EntryError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(EntryError::NoName);
    }
    if text.chars().count() > NAME_CHARACTERS {
        return Err(EntryError::LongName);
    }
    Label::new(text).map_err(|error| match error {
        LabelError::Length(_) => EntryError::LargeName,
        LabelError::Character(_) => error.into(),
    })
}

/// Everything needed to host a match, checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostRequest {
    /// The host's name.
    pub name: Label,
    /// The UDP port to open.
    pub port: u16,
    /// The host's start loadout.
    pub loadout: Slug,
    /// The start loadouts a guest may bring.
    pub guest_loadouts: Vec<Slug>,
    /// The map as it is named to the guest.
    pub map: Slug,
    /// The map's path relative to the assets root.
    pub map_path: PathBuf,
    /// The host's start position: the map's lowest.
    pub host_slot: PlayerSlot,
    /// The guest's start position: the map's next.
    pub guest_slot: PlayerSlot,
    /// The last match, whose guest plays again without a question.
    pub last_match: Option<MatchKey>,
}

/// Everything needed to join a match, checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinRequest {
    /// The guest's name.
    pub name: Label,
    /// Where the host is.
    pub address: JoinAddress,
    /// The guest's start loadout.
    pub loadout: Slug,
    /// The last match, if it was with this host.
    pub last_match: Option<MatchKey>,
}

impl Entry {
    /// The match to host on `choices` out of `content`.
    ///
    /// # Errors
    /// Says what the player has to change.
    pub fn host(
        &self,
        choices: &Choices,
        content: &SkirmishContent,
    ) -> Result<HostRequest, EntryError> {
        let name = parse_name(&self.name)?;
        let port = parse_port(&self.port)?;
        let own = choices.own.as_ref().ok_or(EntryError::NothingPicked)?;
        let map: &MapChoice = choices
            .chosen_map(content)
            .ok_or(EntryError::NothingPicked)?;
        let [host, guest, ..] = map.start_slots[..] else {
            return Err(EntryError::NothingPicked);
        };
        let slot = |raw| PlayerSlot::new(raw).ok_or(EntryError::NothingPicked);
        Ok(HostRequest {
            name,
            port,
            loadout: sendable(own)?,
            guest_loadouts: content
                .factions
                .iter()
                .filter_map(|faction| Slug::new(&faction.loadout_slug).ok())
                .collect(),
            map: map_slug(&map.path).ok_or_else(|| EntryError::Unsendable(map.title.clone()))?,
            map_path: map.path.clone(),
            host_slot: slot(host)?,
            guest_slot: slot(guest)?,
            last_match: None,
        })
    }

    /// The match to join with the faction of `choices`.
    ///
    /// # Errors
    /// Says what the player has to change.
    pub fn join(&self, choices: &Choices) -> Result<JoinRequest, EntryError> {
        let own = choices.own.as_ref().ok_or(EntryError::NothingPicked)?;
        Ok(JoinRequest {
            name: parse_name(&self.name)?,
            address: JoinAddress::parse(&self.address)?,
            loadout: sendable(own)?,
            last_match: None,
        })
    }
}

/// `loadout` as it is named to the other machine.
fn sendable(loadout: &str) -> Result<Slug, EntryError> {
    Slug::new(loadout).map_err(|_| EntryError::Unsendable(loadout.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_read_with_and_without_a_port() {
        for (text, shown) in [
            ("192.168.1.20", "192.168.1.20:7250"),
            (" 192.168.1.20:99 ", "192.168.1.20:99"),
            ("bens-pc.local", "bens-pc.local:7250"),
            ("bens-pc:8000", "bens-pc:8000"),
            ("ada.example.", "ada.example:7250"),
            ("ada.example.:99", "ada.example:99"),
            ("ada-pc.", "ada-pc:7250"),
            ("[2001:db8::1]:99", "[2001:db8::1]:99"),
            ("[2001:db8::1]", "[2001:db8::1]:7250"),
            (" 2001:0DB8:0::1 ", "[2001:db8::1]:7250"),
            ("fd00::20", "[fd00::20]:7250"),
            ("::1", "[::1]:7250"),
            ("::ffff:192.168.1.20", "192.168.1.20:7250"),
        ] {
            let read = JoinAddress::parse(text).map(|address| address.to_string());
            assert_eq!(read.as_deref(), Ok(shown), "{text:?}");
            // What a screen shows can be typed.
            let again = JoinAddress::parse(shown).map(|address| address.to_string());
            assert_eq!(again.as_deref(), Ok(shown));
        }
    }

    #[test]
    fn a_host_that_was_heard_can_be_joined_again() -> Result<(), Box<dyn std::error::Error>> {
        use std::net::ToSocketAddrs;
        for heard in ["192.168.1.20:7250", "[2001:db8::1]:99", "[fe80::1%3]:7250"] {
            let address = JoinAddress::from(heard.parse::<SocketAddr>()?);
            assert_eq!(address.to_string(), heard);
            let mut found = (address.host.as_str(), address.port).to_socket_addrs()?;
            assert_eq!(found.next(), Some(heard.parse()?));
        }
        Ok(())
    }

    #[test]
    fn what_cannot_be_an_address_is_refused_with_the_reason() {
        for (text, reason) in [
            ("  ", EntryError::NoAddress),
            ("192.168.1.300", EntryError::Address),
            ("192.168.1", EntryError::Address),
            ("ben's pc", EntryError::Address),
            ("http://192.168.1.20", EntryError::WebAddress),
            ("http://ben:80", EntryError::WebAddress),
            ("fe80::1", EntryError::LinkLocal),
            ("fe80::1%eth0", EntryError::LinkLocal),
            ("[fe80::1%12]:7250", EntryError::LinkLocal),
            ("2001:db8::1%eth0", EntryError::Address),
            ("::", EntryError::Address),
            ("ff02::1", EntryError::Address),
            ("2001:db8::1::2", EntryError::Address),
            ("2001:db8:1:2:3:4:5:6:7250", EntryError::Address),
            ("[2001:db8::1", EntryError::Address),
            ("[2001:db8::1]7250", EntryError::Address),
            ("[192.168.1.20]:7250", EntryError::Address),
            ("192.168.1.20:7250:1", EntryError::Address),
            ("[2001:db8::1]:", EntryError::Port),
            ("[2001:db8::1]:0", EntryError::Port),
            ("192.168.1.300:80", EntryError::Address),
            ("a..b", EntryError::Address),
            ("a..", EntryError::Address),
            (".", EntryError::Address),
            ("1.2.3.4.", EntryError::Address),
            ("jörgs-pc", EntryError::Letters),
            ("jörgs-pc.local.:80", EntryError::Letters),
            ("пк", EntryError::Letters),
            (":80", EntryError::Address),
            ("ben:", EntryError::Port),
            ("ben:0", EntryError::Port),
            ("1.2.3.4:0", EntryError::Port),
            ("ben:65536", EntryError::Port),
            ("192.168.1.20:99999", EntryError::Port),
            ("192.168.1.20:", EntryError::Port),
        ] {
            assert_eq!(JoinAddress::parse(text), Err(reason), "{text:?}");
        }
        let long = "a".repeat(HOST_PART_BYTES + 1);
        assert_eq!(JoinAddress::parse(&long), Err(EntryError::Address));
    }

    #[test]
    fn a_name_is_trimmed_and_bounded_and_holds_no_marks() {
        assert_eq!(parse_name(" Zoë ").as_ref().map(Label::as_str), Ok("Zoë"));
        assert_eq!(parse_name(" "), Err(EntryError::NoName));
        assert_eq!(
            parse_name(&"a".repeat(NAME_CHARACTERS + 1)),
            Err(EntryError::LongName)
        );
        assert!(matches!(
            parse_name("a\u{202E}b"),
            Err(EntryError::Name(LabelError::Character(_)))
        ));
        // Few characters can still be too many bytes to send.
        assert_eq!(
            parse_name(&"\u{1F600}".repeat(NAME_CHARACTERS)),
            Err(EntryError::LargeName)
        );
        assert_eq!(
            parse_name(" 李小龍 ").as_ref().map(Label::as_str),
            Ok("李小龍")
        );
    }
}
