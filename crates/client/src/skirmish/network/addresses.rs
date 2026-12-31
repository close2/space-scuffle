//! The addresses under which other computers reach this one, as a host passes them on.
//!
//! # Responsibility
//! [`host_addresses`] asks the operating system for the addresses of all its network interfaces
//! and says who can use each ([`Reach`]): the home network, everyone who has IPv6, or a VPN.
//!
//! # Invariants
//! - Nothing is sent, and nobody outside this computer is asked.
//! - Never given is an address that another computer cannot use: link-local, of the loopback
//!   interface, or of an interface that is not connected.
//! - Of the IPv6 addresses only one is given, a public one: at home the shorter IPv4 one serves, and
//!   of several public ones only that which this computer sends from is sure to work. A guest hears
//!   the answer from there, whichever it asked, and believes no other.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};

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

/// Who can use an address, in the order in which guests should try them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reach {
    /// Computers in the home network. Its address is an IPv4 one.
    Home,
    /// Every computer with IPv6, if the router lets it through. Its address is an IPv6 one.
    Everywhere,
    /// Computers in the same VPN or network of virtual machines. Its address is an IPv4 one.
    PrivateNetwork,
}

impl Reach {
    /// All of them, in their order.
    pub const ALL: [Self; 3] = [Self::Home, Self::Everywhere, Self::PrivateNetwork];
}

/// An address at which a guest can try to reach this computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostAddress {
    /// The IP address and the UDP port of the host.
    pub address: SocketAddr,
    /// Who can use it.
    pub reach: Reach,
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
    in_order(found, &outward_addresses(), port)
}

/// The addresses the operating system sends from to the internet, one of each family that has a way
/// there.
///
/// Connecting a UDP socket sends nothing: it only makes the system choose. The targets belong to
/// ranges reserved for documentation (RFC 5737 and RFC 3849).
fn outward_addresses() -> Vec<IpAddr> {
    let from = |own: IpAddr, target: IpAddr| {
        let socket = UdpSocket::bind((own, 0)).ok()?;
        socket.connect((target, 9)).ok()?;
        socket.local_addr().ok().map(|address| address.ip())
    };
    let ipv4 = from(
        Ipv4Addr::UNSPECIFIED.into(),
        Ipv4Addr::new(192, 0, 2, 1).into(),
    );
    let ipv6 = from(
        Ipv6Addr::UNSPECIFIED.into(),
        Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1).into(),
    );
    ipv4.into_iter().chain(ipv6).collect()
}

/// The usable addresses of `found` with `port` in the order of [`Reach`], and for each the one that
/// leads `outward` first.
fn in_order(
    found: impl IntoIterator<Item = Found>,
    outward: &[IpAddr],
    port: u16,
) -> Vec<HostAddress> {
    let found: Vec<Found> = found.into_iter().collect();
    // Whatever else the loopback interface carries is this computer's own too: WSL gives its `lo`
    // a second address, 10.255.255.254.
    let loopback: Vec<String> = found
        .iter()
        .filter(|found| found.ip.is_loopback())
        .map(|found| interface_of(&found.name).to_owned())
        .collect();
    let mut addresses: Vec<HostAddress> = Vec::new();
    for found in found {
        if loopback.iter().any(|own| own == interface_of(&found.name)) {
            continue;
        }
        let address = SocketAddr::from((found.ip, port));
        if addresses.iter().any(|known| known.address == address) {
            continue;
        }
        // Windows can lead its own home network through a virtual switch, which then is the way out.
        let leads_out = outward.contains(&found.ip);
        let is_private = is_tunnel(&found) || (is_virtual(&found.name) && !leads_out);
        let reach = match found.ip {
            IpAddr::V4(ip) if ip.is_link_local() || ip.is_unspecified() => continue,
            IpAddr::V4(_) if is_private => Reach::PrivateNetwork,
            IpAddr::V4(_) => Reach::Home,
            IpAddr::V6(ip) if is_public(ip) && leads_out && !is_private => Reach::Everywhere,
            IpAddr::V6(_) => continue,
        };
        addresses.push(HostAddress { address, reach });
    }
    addresses.sort_by_key(|known| (known.reach, !outward.contains(&known.address.ip())));
    addresses
}

/// The interface that `name` belongs to: Linux names a further address of `lo` `lo:0`.
fn interface_of(name: &str) -> &str {
    name.split_once(':')
        .map_or(name, |(interface, _)| interface)
}

/// Whether `ip` is of the range that is reached from everywhere (`2000::/3`), and no address of
/// Teredo (`2001::/32`) or 6to4 (`2002::/16`), which pack IPv6 into IPv4 and seldom let a guest in.
fn is_public(ip: Ipv6Addr) -> bool {
    let [first, second, ..] = ip.segments();
    first & 0xe000 == 0x2000 && first != 0x2002 && (first, second) != (0x2001, 0)
}

/// Whether an interface is a VPN's, by its kind, its name or its address.
fn is_tunnel(found: &Found) -> bool {
    // 100.64.0.0/10 is shared by providers (RFC 6598); on a computer's own interface it is
    // almost always Tailscale's.
    let shared = matches!(found.ip, IpAddr::V4(ip)
        if matches!(ip.octets(), [100, second, ..] if (64..128).contains(&second)));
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

    /// The addresses of interfaces given as name and address, a VPN's marked with `*` and a public one
    /// with `+`.
    fn listed(
        interfaces: &[(&str, &str)],
        outward: &[&str],
    ) -> Result<Vec<String>, std::net::AddrParseError> {
        let mut found = Vec::new();
        for &(name, ip) in interfaces {
            found.push(Found {
                name: name.into(),
                ip: ip.parse()?,
                point_to_point: false,
            });
        }
        let outward = outward
            .iter()
            .map(|ip| ip.parse())
            .collect::<Result<Vec<_>, _>>()?;
        let shown = |known: HostAddress| {
            let mark = match known.reach {
                Reach::Home => "",
                Reach::Everywhere => "+",
                Reach::PrivateNetwork => "*",
            };
            format!("{}{mark}", known.address)
        };
        Ok(in_order(found, &outward, 7250)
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
            listed(&interfaces, &["10.8.0.2"])?,
            [
                "192.168.178.44:7250",
                "192.168.1.20:7250",
                "10.8.0.2:7250*",
                "172.17.0.1:7250*",
            ]
        );
        // The one that leads out is the likeliest of a home's, and none has to.
        assert_eq!(
            listed(&interfaces, &["192.168.1.20"])?[0],
            "192.168.1.20:7250"
        );
        assert_eq!(listed(&interfaces, &[])?.len(), 4);
        assert_eq!(listed(&interfaces[..1], &[])?.len(), 0);
        Ok(())
    }

    /// Of two public addresses the one that is sent from, and none that a friend elsewhere cannot use.
    #[test]
    fn one_public_ipv6_address_is_named_after_the_home_network() -> TestResult {
        let interfaces = [
            ("tun0", "10.8.0.2"),
            ("eth0", "fe80::20"),
            ("eth0", "fd00::20"),
            ("eth0", "2001:db8::20"),
            ("eth0", "2001:db8::aaaa:20"),
            ("eth0", "192.168.1.20"),
        ];
        let home = "192.168.1.20:7250";
        let (public, vpn) = ("[2001:db8::aaaa:20]:7250+", "10.8.0.2:7250*");
        assert_eq!(
            listed(&interfaces, &["192.168.1.20", "2001:db8::aaaa:20"])?,
            [home, public, vpn]
        );
        // Without a way out over IPv6 no friend comes in over it.
        assert_eq!(listed(&interfaces, &["192.168.1.20"])?, [home, vpn]);
        for useless in ["fd00::20", "fe80::20"] {
            assert_eq!(listed(&interfaces, &[useless])?, [home, vpn], "{useless}");
        }
        for (name, ip) in [
            ("tun0", "2001:db8::30"),
            ("Teredo", "2001:0:4136::30"),
            ("6to4", "2002:c000:201::30"),
        ] {
            assert!(listed(&[(name, ip)], &[ip])?.is_empty(), "{name}");
        }
        Ok(())
    }

    /// WSL's second address on `lo` is left out, and no other address of any computer with it.
    #[test]
    fn nothing_on_the_loopback_interface_is_given() -> TestResult {
        let wsl = [
            ("lo", "127.0.0.1"),
            ("lo", "10.255.255.254"),
            ("lo:0", "10.255.255.253"),
            ("lo", "::1"),
            ("eth0", "172.29.12.34"),
        ];
        assert_eq!(listed(&wsl, &[])?, ["172.29.12.34:7250"]);
        for (computer, interfaces, given) in [
            (
                "Linux",
                &[("lo", "127.0.0.1"), ("enp3s0", "192.168.1.20")][..],
                &["192.168.1.20:7250"][..],
            ),
            (
                "Windows",
                &[
                    ("Loopback Pseudo-Interface 1", "127.0.0.1"),
                    ("Loopback Pseudo-Interface 1", "::1"),
                    ("Ethernet", "192.168.1.20"),
                ],
                &["192.168.1.20:7250"],
            ),
            (
                "two network cards",
                &[
                    ("lo0", "127.0.0.1"),
                    ("en0", "192.168.1.20"),
                    ("en1", "10.0.0.5"),
                ],
                &["192.168.1.20:7250", "10.0.0.5:7250"],
            ),
            (
                "a tunnel",
                &[
                    ("lo", "127.0.0.1"),
                    ("eth0", "192.168.1.20"),
                    ("tun0", "10.8.0.2"),
                ],
                &["192.168.1.20:7250", "10.8.0.2:7250*"],
            ),
        ] {
            assert_eq!(listed(interfaces, &[])?, given, "{computer}");
        }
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
            let shown = listed(&[(name, ip)], &[])?;
            assert_eq!(shown[0].ends_with('*'), marked, "{name}");
        }
        // A virtual switch that carries the home network, but not a VPN, is told by its way out.
        for (name, marked) in [("vEthernet (Home)", false), ("wg0", true)] {
            let shown = listed(&[(name, "192.168.1.20")], &["192.168.1.20"])?;
            assert_eq!(shown[0].ends_with('*'), marked, "{name}");
        }
        let tunnel = Found {
            name: "work".into(),
            ip: "10.1.1.1".parse()?,
            point_to_point: true,
        };
        assert_eq!(in_order([tunnel], &[], 1)[0].reach, Reach::PrivateNetwork);
        Ok(())
    }
}
