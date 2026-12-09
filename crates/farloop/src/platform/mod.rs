//! What the daemon and the command ask of the system they run on, beyond files and the
//! local connection: starting and stopping programs, signals, the browser, the terminal.
//!
//! Each system has a file with the same names in it:
//!
//! - `start_daemon`: starts `farloop daemon` so that it outlives the command and the terminal.
//! - `Parent::current` and `Parent::gone`: the program that started this one, and its end.
//! - `stop_signal`: waits until the system asks this program to stop.
//! - `Stopper`: stops a command that `farloop run` started.
//! - `become_command`: hands the terminal over to a command.
//! - `open_locally`: opens a URL in the person's own browser.
//! - `install_alias`, `executable_name`, `program_name`: the name `farloop run` gives itself
//!   as a `BROWSER`.
//! - `computer_name`, `print_drawing`, `dns_servers`, `CLIPBOARD`.

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
pub use unix::*;
#[cfg(windows)]
pub use windows::*;

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// The address in a socket address as Windows lays it out in memory: the family in the
/// first two bytes, then for IPv4 a port and four bytes, for IPv6 a port, four more bytes
/// and sixteen. Used for the name servers Windows reports. Addresses that only work on one
/// link, and the placeholders Windows lists when it knows no IPv6 server, are left out.
pub fn address_in_sockaddr(bytes: &[u8]) -> Option<IpAddr> {
    const IPV4: u16 = 2;
    const IPV6: u16 = 23;
    match u16::from_ne_bytes([*bytes.first()?, *bytes.get(1)?]) {
        IPV4 => Some(IpAddr::V4(Ipv4Addr::from(<[u8; 4]>::try_from(bytes.get(4..8)?).ok()?))),
        IPV6 => {
            let address = Ipv6Addr::from(<[u8; 16]>::try_from(bytes.get(8..24)?).ok()?);
            let first = address.segments()[0];
            let link_local = first & 0xffc0 == 0xfe80;
            let site_local = first & 0xffc0 == 0xfec0;
            (!link_local && !site_local).then_some(IpAddr::V6(address))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sockaddr(family: u16, after_family: &[u8]) -> Vec<u8> {
        [&family.to_ne_bytes()[..], after_family].concat()
    }

    #[test]
    fn name_servers_are_read_from_socket_addresses() {
        // Port 53, then the address.
        let v4 = sockaddr(2, &[0, 53, 192, 168, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(address_in_sockaddr(&v4), Some("192.168.1.1".parse().unwrap()));

        let mut after = vec![0, 53, 0, 0, 0, 0];
        after.extend_from_slice(&"2606:4700:4700::1111".parse::<Ipv6Addr>().unwrap().octets());
        after.extend_from_slice(&[0, 0, 0, 0]);
        assert_eq!(address_in_sockaddr(&sockaddr(23, &after)), Some("2606:4700:4700::1111".parse().unwrap()));
    }

    #[test]
    fn addresses_that_cannot_be_asked_are_left_out() {
        let v6 = |text: &str| {
            let mut after = vec![0, 53, 0, 0, 0, 0];
            after.extend_from_slice(&text.parse::<Ipv6Addr>().unwrap().octets());
            after.extend_from_slice(&[0, 0, 0, 0]);
            sockaddr(23, &after)
        };
        assert_eq!(address_in_sockaddr(&v6("fe80::1")), None, "only on one link");
        assert_eq!(address_in_sockaddr(&v6("fec0:0:0:ffff::1")), None, "the placeholder Windows lists");
        assert_eq!(address_in_sockaddr(&sockaddr(17, &[0; 14])), None, "another kind of address");
        assert_eq!(address_in_sockaddr(&[]), None);
        assert_eq!(address_in_sockaddr(&[2, 0, 0, 53, 10]), None, "cut short");
        assert_eq!(address_in_sockaddr(&v6("2606:4700:4700::1111")[..20]), None, "cut short");
    }
}
