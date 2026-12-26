//! The addresses under which other computers reach this one, as a host passes them on.
//!
//! # Responsibility
//! [`host_addresses`] asks the operating system for the addresses of all its network interfaces
//! and puts them in the order in which a guest should try them: the home network first, a VPN or
//! the network of virtual machines last ([`HostAddress::is_private_network`]).
//!
//! # Invariants
//! - Nothing is sent, and nobody outside this computer is asked.
//! - Only IPv4 addresses are given, because a match is hosted on IPv4, and never one that another
//!   computer cannot use: loopback, link-local, or of an interface that is not connected.

use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};

use bevy::log::warn;

/// Beginnings of the names Linux and macOS give the interfaces of VPNs.
const TUNNEL_PREFIXES: [&str; 11] = [
    "tun",
    "tap",
    "utun",
    "wg",
    "ppp",
    "zt",
    "ham0",
    "tailscale",
    "nordlynx",
    "proton",
    "ipsec",
];

/// Parts of the names VPNs give their interfaces on Windows, which shows the player's own names.
const TUNNEL_WORDS: [&str; 9] = [
    "vpn",
    "tailscale",
    "zerotier",
    "hamachi",
    "wireguard",
    "nordlynx",
    "protun",
    "cloudflare",
    "tap-windows",
];

/// Beginnings of the names Linux and macOS give the networks of virtual machines and containers.
/// macOS counts those bridges from 100; `br-` is Docker's, while `br0` is usually a player's own.
const VIRTUAL_PREFIXES: [&str; 13] = [
    "docker", "br-", "veth", "virbr", "vboxnet", "vmnet", "vmenet", "bridge1", "lxc", "lxd",
    "incus", "podman", "cni",
];

/// Parts of the names of the same networks on Windows.
const VIRTUAL_WORDS: [&str; 5] = ["vethernet", "virtualbox", "vmware", "hyper-v", "wsl"];

/// An address at which a guest can try to reach this computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostAddress {
    /// The IPv4 address and the UDP port of the host.
    pub address: SocketAddr,
    /// Whether it belongs to a VPN or to virtual machines, so that only computers in the same
    /// one reach it.
    pub is_private_network: bool,
}

/// One address of one network interface.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Found {
    /// The interface's name; on Windows the one the player sees.
    name: String,
    ip: IpAddr,
    /// Whether the interface leads to one other machine only, as a tunnel does.
    point_to_point: bool,
}

/// Every address under which another computer may reach `port` here, the likeliest first. Empty
/// without a network.
#[must_use]
pub fn host_addresses(port: u16) -> Vec<HostAddress> {
    let interfaces = if_addrs::get_if_addrs().unwrap_or_else(|error| {
        warn!("The network interfaces cannot be listed: {error}");
        Vec::new()
    });
    let found = interfaces
        .into_iter()
        .filter(if_addrs::Interface::is_oper_up)
        .map(|interface| Found {
            ip: interface.ip(),
            point_to_point: interface.is_p2p(),
            name: interface.name,
        });
    in_order(found, outward_address(), port)
}

/// The address the operating system sends from to the internet, if it has a way there.
///
/// Connecting a UDP socket sends nothing: it only makes the system choose. The target belongs to
/// a range reserved for documentation (RFC 5737).
fn outward_address() -> Option<IpAddr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    socket.local_addr().ok().map(|address| address.ip())
}

/// The usable addresses of `found` with `port`: the home network's before those of VPNs and
/// virtual machines, and among each the one that leads `outward` first.
fn in_order(
    found: impl IntoIterator<Item = Found>,
    outward: Option<IpAddr>,
    port: u16,
) -> Vec<HostAddress> {
    let mut addresses: Vec<HostAddress> = Vec::new();
    for found in found {
        let IpAddr::V4(ip) = found.ip else {
            continue;
        };
        let address = SocketAddr::from((ip, port));
        let known = addresses.iter().any(|known| known.address == address);
        if known || ip.is_loopback() || ip.is_link_local() || ip.is_unspecified() {
            continue;
        }
        // Windows can lead its own home network through a virtual switch, which then is the way out.
        let leads_out = outward == Some(found.ip);
        addresses.push(HostAddress {
            address,
            is_private_network: is_tunnel(&found, ip) || (is_virtual(&found.name) && !leads_out),
        });
    }
    addresses.sort_by_key(|known| {
        let leads_out = outward == Some(known.address.ip());
        (known.is_private_network, !leads_out)
    });
    addresses
}

/// Whether an interface is a VPN's, by its kind, its name or its address.
fn is_tunnel(found: &Found, ip: Ipv4Addr) -> bool {
    // 100.64.0.0/10 is shared by providers (RFC 6598); on a computer's own interface it is
    // almost always Tailscale's.
    let [first, second, ..] = ip.octets();
    let shared = first == 100 && (64..128).contains(&second);
    found.point_to_point || shared || is_named(&found.name, &TUNNEL_PREFIXES, &TUNNEL_WORDS)
}

/// Whether the interface `name` belongs to virtual machines or containers.
fn is_virtual(name: &str) -> bool {
    is_named(name, &VIRTUAL_PREFIXES, &VIRTUAL_WORDS)
}

/// Whether `name` begins with one of `prefixes` or holds one of `words`, in any case.
fn is_named(name: &str, prefixes: &[&str], words: &[&str]) -> bool {
    let name = name.to_lowercase();
    prefixes.iter().any(|prefix| name.starts_with(prefix))
        || words.iter().any(|word| name.contains(word))
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), std::net::AddrParseError>;

    /// The addresses of interfaces given as name and address, a VPN's marked with `*`.
    fn listed(
        interfaces: &[(&str, &str)],
        outward: Option<&str>,
    ) -> Result<Vec<String>, std::net::AddrParseError> {
        let mut found = Vec::new();
        for &(name, ip) in interfaces {
            found.push(Found {
                name: name.into(),
                ip: ip.parse()?,
                point_to_point: false,
            });
        }
        let outward = outward.map(str::parse).transpose()?;
        let shown = |known: HostAddress| {
            let mark = if known.is_private_network { "*" } else { "" };
            format!("{}{mark}", known.address)
        };
        Ok(in_order(found, outward, 7250)
            .into_iter()
            .map(shown)
            .collect())
    }

    #[test]
    fn the_home_network_comes_before_a_vpn_that_leads_out() -> TestResult {
        let interfaces = [
            ("lo", "127.0.0.1"),
            ("tun0", "10.8.0.2"),
            ("docker0", "172.17.0.1"),
            ("wlan0", "192.168.178.44"),
            ("eth0", "169.254.3.4"),
            ("eth0", "fd00::20"),
            ("eth0", "192.168.1.20"),
            ("eth0:1", "192.168.1.20"),
        ];
        assert_eq!(
            listed(&interfaces, Some("10.8.0.2"))?,
            [
                "192.168.178.44:7250",
                "192.168.1.20:7250",
                "10.8.0.2:7250*",
                "172.17.0.1:7250*",
            ]
        );
        // The one that leads out is the likeliest of a home's, and none has to.
        assert_eq!(
            listed(&interfaces, Some("192.168.1.20"))?[0],
            "192.168.1.20:7250"
        );
        assert_eq!(listed(&interfaces, None)?.len(), 4);
        assert_eq!(listed(&interfaces[..1], None)?.len(), 0);
        Ok(())
    }

    #[test]
    fn a_vpn_is_known_by_its_kind_its_name_or_its_address() -> TestResult {
        for (name, ip, marked) in [
            ("Ethernet", "192.168.1.20", false),
            ("Wi-Fi", "10.0.0.5", false),
            ("en0", "172.16.0.5", false),
            ("enp3s0", "100.20.0.1", false),
            ("br0", "192.168.1.20", false),
            ("bridge100", "192.168.64.1", true),
            ("Radmin VPN", "26.1.2.3", true),
            ("eth7", "100.64.0.1", true),
            ("br-1f2e3d", "172.18.0.1", true),
            ("vEthernet (WSL)", "172.20.0.1", true),
        ] {
            let shown = listed(&[(name, ip)], None)?;
            assert_eq!(shown[0].ends_with('*'), marked, "{name}");
        }
        // A virtual switch that carries the home network, but not a VPN, is told by its way out.
        for (name, marked) in [("vEthernet (Home)", false), ("wg0", true)] {
            let shown = listed(&[(name, "192.168.1.20")], Some("192.168.1.20"))?;
            assert_eq!(shown[0].ends_with('*'), marked, "{name}");
        }
        let tunnel = Found {
            name: "work".into(),
            ip: "10.1.1.1".parse()?,
            point_to_point: true,
        };
        assert!(in_order([tunnel], None, 1)[0].is_private_network);
        Ok(())
    }
}
