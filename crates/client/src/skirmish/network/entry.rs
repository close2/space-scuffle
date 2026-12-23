//! What a player types to host or join a match, and what is made of it.
//!
//! # Responsibility
//! Owns the typed texts ([`Entry`]), which are kept between matches like the picks on the setup
//! screen, the checks that turn them into a [`HostRequest`] or a [`JoinRequest`], and the reasons
//! for refusing them ([`EntryError`]).
//!
//! # Invariants
//! - Nothing here looks up a name or sends anything. [`local_addresses`] asks the operating system
//!   which of its addresses leads outwards, and is called only once a player hosts.
//! - Only names of files and loadouts that are legal [`Slug`]s are ever sent.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};

use lockstep::{Label, LabelError, Slug};
use sim_types::PlayerSlot;

use crate::skirmish::content::{MapChoice, SkirmishContent, MAP_SUFFIX};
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
    /// The name cannot be sent.
    #[error("Your name cannot be used: {0}.")]
    Name(#[from] LabelError),
    /// The address is empty.
    #[error("Type the address the host gave you.")]
    NoAddress,
    /// The address is neither a number nor a name of a computer.
    #[error("This is not an address. It looks like 192.168.1.20 or 192.168.1.20:{DEFAULT_PORT}.")]
    Address,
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
    /// The address to join, with or without a port.
    pub address: String,
    /// The port to host on.
    pub port: String,
}

impl Default for Entry {
    fn default() -> Self {
        Self {
            name: String::new(),
            address: String::new(),
            port: DEFAULT_PORT.to_string(),
        }
    }
}

/// Where a host can be reached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinAddress {
    /// An IP address, or the name of a computer, which has yet to be looked up.
    pub host: String,
    /// The host's UDP port.
    pub port: u16,
}

impl JoinAddress {
    /// Reads `text`, which names [`DEFAULT_PORT`] when it holds no port.
    ///
    /// # Errors
    /// Refuses what cannot be an address, without looking it up.
    pub fn parse(text: &str) -> Result<Self, EntryError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(EntryError::NoAddress);
        }
        let bare = text
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
            .unwrap_or(text);
        if let Ok(ip) = bare.parse::<IpAddr>() {
            return Ok(Self {
                host: ip.to_string(),
                port: DEFAULT_PORT,
            });
        }
        if let Ok(address) = text.parse::<SocketAddr>() {
            return Ok(Self {
                host: address.ip().to_string(),
                port: Some(address.port())
                    .filter(|&port| port != 0)
                    .ok_or(EntryError::Port)?,
            });
        }
        let (host, port) = match text.rsplit_once(':') {
            Some((host, _)) if !is_host_name(host) => return Err(EntryError::Address),
            Some((host, port)) => (host, parse_port(port)?),
            None => (text, DEFAULT_PORT),
        };
        if !is_host_name(host) {
            return Err(EntryError::Address);
        }
        Ok(Self {
            host: host.to_owned(),
            port,
        })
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
fn parse_port(text: &str) -> Result<u16, EntryError> {
    let port = text.trim().parse().map_err(|_| EntryError::Port)?;
    if port == 0 {
        return Err(EntryError::Port);
    }
    Ok(port)
}

/// Checks the player's own name.
fn parse_name(text: &str) -> Result<Label, EntryError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(EntryError::NoName);
    }
    if text.chars().count() > NAME_CHARACTERS {
        return Err(EntryError::LongName);
    }
    Ok(Label::new(text)?)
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
}

/// The name a map goes by between two machines: its file name without the ending.
#[must_use]
pub fn map_slug(path: &Path) -> Option<Slug> {
    let name = path.file_name()?.to_str()?.strip_suffix(MAP_SUFFIX)?;
    Slug::new(name).ok()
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
        })
    }
}

/// `loadout` as it is named to the other machine.
fn sendable(loadout: &str) -> Result<Slug, EntryError> {
    Slug::new(loadout).map_err(|_| EntryError::Unsendable(loadout.to_owned()))
}

/// The addresses under which other computers of the home network reach `port` here, as a guest
/// types them. Empty without a network.
///
/// Connecting a UDP socket sends nothing: it only makes the operating system choose the address
/// it would send from. The target belongs to a range reserved for documentation (RFC 5737).
#[must_use]
pub fn local_addresses(port: u16) -> Vec<String> {
    let chosen = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).and_then(|socket| {
        socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9))?;
        socket.local_addr()
    });
    chosen
        .ok()
        .map(|address| address.ip())
        .filter(|ip| !ip.is_unspecified() && !ip.is_loopback())
        .map(|ip| SocketAddr::new(ip, port).to_string())
        .into_iter()
        .collect()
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
            ("::1", "[::1]:7250"),
            ("[fe80::1]", "[fe80::1]:7250"),
            ("[::1]:80", "[::1]:80"),
        ] {
            let read = JoinAddress::parse(text).map(|address| address.to_string());
            assert_eq!(read.as_deref(), Ok(shown), "{text:?}");
        }
    }

    #[test]
    fn what_cannot_be_an_address_is_refused_with_the_reason() {
        for (text, reason) in [
            ("  ", EntryError::NoAddress),
            ("192.168.1.300", EntryError::Address),
            ("192.168.1", EntryError::Address),
            ("ben's pc", EntryError::Address),
            ("http://ben:80", EntryError::Address),
            ("a..b", EntryError::Address),
            (":80", EntryError::Address),
            ("ben:", EntryError::Port),
            ("ben:0", EntryError::Port),
            ("1.2.3.4:0", EntryError::Port),
            ("ben:65536", EntryError::Port),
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
        assert!(matches!(
            parse_name(&"\u{1F600}".repeat(NAME_CHARACTERS)),
            Err(EntryError::Name(LabelError::Length(_)))
        ));
    }

    #[test]
    fn a_map_goes_by_its_file_name() {
        let slug = map_slug(Path::new("maps/sunken_quarry.scmap.ron"));
        assert_eq!(slug.as_ref().map(Slug::as_str), Some("sunken_quarry"));
        assert_eq!(map_slug(Path::new("maps/My Map.scmap.ron")), None);
        assert_eq!(map_slug(Path::new("maps/other.ron")), None);
    }
}
