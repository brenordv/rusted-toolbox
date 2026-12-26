use if_addrs::Interface;
use std::net::{IpAddr, SocketAddr};
use tracing::{debug, warn};

/// Lists the addresses another device can use to reach a server bound to
/// `bind`. Only an unspecified bind (`0.0.0.0` or `::`) has any: a specific
/// bind already names its one address, so `lookup` is not called for it.
/// `lookup` reads the machine's network interfaces.
pub fn reachable_addresses(
    bind: IpAddr,
    lookup: impl FnOnce() -> std::io::Result<Vec<Interface>>,
) -> Vec<IpAddr> {
    if !bind.is_unspecified() {
        return Vec::new();
    }

    let interfaces = match lookup() {
        Ok(interfaces) => interfaces,
        // Best-effort: the list only decorates the startup banner, and the
        // server starts the same without it.
        Err(error) => {
            warn!(
                error = %error,
                "Reachable addresses not listed: reading the network interfaces failed"
            );
            return Vec::new();
        }
    };

    let reachable = filter_reachable(
        bind,
        interfaces
            .iter()
            .map(|interface| (interface.ip(), interface.is_oper_up())),
    );
    if reachable.is_empty() {
        debug!(
            interfaces = interfaces.len(),
            "No reachable address listed: no interface that is up has an address of the bound family besides loopback and link-local"
        );
    }
    reachable
}

/// Keeps the addresses of interfaces that are up, of the same family as
/// `bind`, and neither loopback nor link-local, sorted and without repeats.
/// A link-local address is left out because it only works inside one network
/// segment, and an IPv6 one needs a zone id a URL cannot carry portably.
fn filter_reachable(bind: IpAddr, candidates: impl Iterator<Item = (IpAddr, bool)>) -> Vec<IpAddr> {
    let mut reachable: Vec<IpAddr> = candidates
        .filter(|(ip, oper_up)| {
            *oper_up && ip.is_ipv4() == bind.is_ipv4() && is_beyond_this_link(ip)
        })
        .map(|(ip, _)| ip)
        .collect();
    reachable.sort();
    reachable.dedup();
    reachable
}

fn is_beyond_this_link(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => !v4.is_loopback() && !v4.is_link_local(),
        IpAddr::V6(v6) => !v6.is_loopback() && !v6.is_unicast_link_local(),
    }
}

/// Builds the startup banner: the bound address, then one line per reachable
/// address.
pub fn banner(addr: SocketAddr, reachable: &[IpAddr]) -> String {
    let mut text = format!("Server running at http://{addr}\n");
    for ip in reachable {
        text.push_str(&format!(
            "Reachable at http://{}\n",
            SocketAddr::new(*ip, addr.port())
        ));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};

    const ANY_V4: IpAddr = IpAddr::V4(Ipv4Addr::UNSPECIFIED);
    const ANY_V6: IpAddr = IpAddr::V6(Ipv6Addr::UNSPECIFIED);

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    #[test]
    fn filter_reachable_ipv4_bind_keeps_a_private_ipv4_of_an_up_interface() {
        let reachable = filter_reachable(ANY_V4, [(ip("192.168.1.20"), true)].into_iter());

        assert_eq!(reachable, vec![ip("192.168.1.20")]);
    }

    #[test]
    fn filter_reachable_ipv4_bind_drops_loopback_link_local_down_and_ipv6() {
        let candidates = [
            (ip("127.0.0.1"), true),
            (ip("169.254.10.5"), true),
            (ip("10.0.0.7"), false),
            (ip("2001:db8::1"), true),
        ];

        let reachable = filter_reachable(ANY_V4, candidates.into_iter());

        assert!(reachable.is_empty());
    }

    #[test]
    fn filter_reachable_ipv6_bind_keeps_a_global_ipv6_and_drops_the_rest() {
        let candidates = [
            (ip("2001:db8::1"), true),
            (ip("::1"), true),
            (ip("fe80::1"), true),
            (ip("febf::1"), true),
            (ip("192.168.1.20"), true),
        ];

        let reachable = filter_reachable(ANY_V6, candidates.into_iter());

        assert_eq!(reachable, vec![ip("2001:db8::1")]);
    }

    #[test]
    fn filter_reachable_sorts_and_removes_repeats() {
        let candidates = [
            (ip("192.168.1.20"), true),
            (ip("10.0.0.7"), true),
            (ip("192.168.1.20"), true),
        ];

        let reachable = filter_reachable(ANY_V4, candidates.into_iter());

        assert_eq!(reachable, vec![ip("10.0.0.7"), ip("192.168.1.20")]);
    }

    #[test]
    fn reachable_addresses_specific_bind_is_empty_and_never_reads_the_interfaces() {
        let mut looked_up = false;

        let reachable = reachable_addresses(ip("192.168.1.20"), || {
            looked_up = true;
            Ok(Vec::new())
        });

        assert!(reachable.is_empty());
        assert!(!looked_up);
    }

    #[test]
    fn reachable_addresses_failed_lookup_is_empty() {
        let reachable = reachable_addresses(ANY_V4, || {
            Err(std::io::Error::other("interfaces unavailable"))
        });

        assert!(reachable.is_empty());
    }

    #[test]
    fn reachable_addresses_unspecified_bind_with_no_interface_is_empty() {
        let reachable = reachable_addresses(ANY_V4, || Ok(Vec::new()));

        assert!(reachable.is_empty());
    }

    #[test]
    fn banner_without_reachable_addresses_is_the_bound_address_line() {
        let text = banner(SocketAddr::new(ip("127.0.0.1"), 4200), &[]);

        assert_eq!(text, "Server running at http://127.0.0.1:4200\n");
    }

    #[test]
    fn banner_lists_each_reachable_ipv4_address_with_the_port() {
        let text = banner(
            SocketAddr::new(ANY_V4, 4200),
            &[ip("10.0.0.7"), ip("192.168.1.20")],
        );

        assert_eq!(
            text,
            "Server running at http://0.0.0.0:4200\n\
             Reachable at http://10.0.0.7:4200\n\
             Reachable at http://192.168.1.20:4200\n"
        );
    }

    #[test]
    fn banner_writes_a_reachable_ipv6_address_in_brackets() {
        let text = banner(SocketAddr::new(ANY_V6, 8080), &[ip("2001:db8::1")]);

        assert_eq!(
            text,
            "Server running at http://[::]:8080\n\
             Reachable at http://[2001:db8::1]:8080\n"
        );
    }
}
