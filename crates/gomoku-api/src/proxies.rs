//! Whose word on a client's address counts (`[api] trusted_proxies`).

use std::net::{IpAddr, Ipv6Addr};

use gomoku_core::settings::SettingsError;

/// Proxies whose `X-Forwarded-For` is believed: those on this machine and
/// the listed ones.
#[derive(Debug, Clone, Default)]
pub struct TrustedProxies(Vec<Network>);

impl TrustedProxies {
    /// `entries` are addresses (`192.0.2.1`) and networks (`172.16.0.0/12`).
    pub fn parse(entries: &[String]) -> Result<Self, SettingsError> {
        let network = |entry: &String| {
            Network::parse(entry).ok_or_else(|| SettingsError::Invalid {
                field: "api.trusted_proxies".to_owned(),
                reason: format!(
                    "{entry:?} is not an address such as \"192.0.2.1\", nor a network such as \"172.16.0.0/12\""
                ),
            })
        };
        Ok(Self(entries.iter().map(network).collect::<Result<_, _>>()?))
    }

    /// Whether `address`, in its canonical form, is one of them.
    pub fn trusts(&self, address: IpAddr) -> bool {
        address.is_loopback() || self.0.iter().any(|network| network.contains(address))
    }
}

/// The addresses that start with the first `prefix` bits of `address`.
#[derive(Debug, Clone, Copy)]
struct Network {
    address: IpAddr,
    prefix: u32,
}

impl Network {
    fn parse(text: &str) -> Option<Self> {
        let Some((address, prefix)) = text.split_once('/') else {
            let address = text.parse::<IpAddr>().ok()?.to_canonical();
            let prefix = bits(address);
            return Some(Self { address, prefix });
        };
        // Clients are compared in canonical form, which a network of
        // IPv4-mapped addresses would never match.
        let address: IpAddr = address.parse().ok()?;
        if address.to_canonical() != address {
            return None;
        }
        // `u32::from_str` also takes a sign.
        let digits = prefix.bytes().all(|byte| byte.is_ascii_digit());
        let prefix = digits.then(|| prefix.parse().ok())??;
        (prefix <= bits(address)).then_some(Self { address, prefix })
    }

    fn contains(self, address: IpAddr) -> bool {
        let rest = bits(self.address) - self.prefix;
        // A shift by all 128 bits is none in Rust: `/0` has no bits to compare.
        let start = |address| number(address).checked_shr(rest).unwrap_or(0);
        address.is_ipv4() == self.address.is_ipv4() && start(address) == start(self.address)
    }
}

fn bits(address: IpAddr) -> u32 {
    if address.is_ipv4() {
        32
    } else {
        Ipv6Addr::BITS
    }
}

fn number(address: IpAddr) -> u128 {
    match address {
        IpAddr::V4(address) => address.to_bits().into(),
        IpAddr::V6(address) => address.to_bits(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trusts(entry: &str, address: &str) -> bool {
        let proxies = TrustedProxies::parse(&[entry.to_owned()]).unwrap();
        proxies.trusts(address.parse().unwrap())
    }

    #[test]
    fn a_network_ends_where_its_prefix_says() {
        for (network, inside, outside) in [
            (
                "172.16.0.0/12",
                &["172.16.0.0", "172.31.255.255"] as &[_],
                &["172.15.255.255", "172.32.0.0"] as &[_],
            ),
            // Bits after the prefix do not matter.
            ("172.18.0.5/16", &["172.18.255.1"], &["172.19.0.5"]),
            ("192.0.2.1/32", &["192.0.2.1"], &["192.0.2.0", "192.0.2.2"]),
            ("192.0.2.1", &["192.0.2.1"], &["192.0.2.0", "192.0.2.2"]),
            ("::ffff:192.0.2.1", &["192.0.2.1"], &["192.0.2.2"]),
            (
                "0.0.0.0/0",
                &["0.0.0.0", "255.1.2.3"],
                &["2001:db8::1", "::"],
            ),
            ("fd00::/8", &["fd00::1", "fdff::"], &["fe00::", "253.0.0.1"]),
            ("2001:db8::1", &["2001:db8::1"], &["2001:db8::2"]),
            ("::/0", &["::", "ffff::"], &["192.0.2.1"]),
        ] {
            for address in inside {
                assert!(trusts(network, address), "{network} {address}");
            }
            for address in outside {
                assert!(!trusts(network, address), "{network} {address}");
            }
        }
    }

    #[test]
    fn this_machine_is_always_trusted() {
        for address in ["127.0.0.1", "127.1.2.3", "::1"] {
            assert!(TrustedProxies::default().trusts(address.parse().unwrap()));
        }
        assert!(!TrustedProxies::default().trusts("192.0.2.1".parse().unwrap()));
    }

    #[test]
    fn other_texts_are_refused() {
        for bad in [
            "",
            "*",
            "edge",
            "192.0.2",
            "192.0.2.1:80",
            " 192.0.2.1",
            "192.0.2.0/",
            "192.0.2.0/33",
            "192.0.2.0/+8",
            "192.0.2.0/-1",
            "192.0.2.0/255.255.255.0",
            "/8",
            "fd00::/129",
            "::ffff:192.0.2.0/120",
        ] {
            let error = TrustedProxies::parse(&[bad.to_owned()]).unwrap_err();
            assert_eq!(error.field(), Some("api.trusted_proxies"), "{bad}");
        }
    }
}
