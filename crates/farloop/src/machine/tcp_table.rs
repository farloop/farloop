//! Reads the tables in which Windows lists its listening TCP sockets.
//!
//! Windows fills a block of memory: a count, then one fixed-size row per socket, each
//! naming the process that bound it (`GetExtendedTcpTable` with the class
//! `TCP_TABLE_OWNER_PID_LISTENER`). This file reads such a block and nothing else, so it
//! is tested on every system with blocks made by hand. Asking Windows for the block is
//! in `windows.rs`.
//!
//! IPv4 row (`MIB_TCPROW_OWNER_PID`, 24 bytes): state, local address, local port, remote
//! address, remote port, process. IPv6 row (`MIB_TCP6ROW_OWNER_PID`, 56 bytes): local
//! address (16 bytes), scope, local port, remote address (16), scope, remote port, state,
//! process. A port sits in the first two bytes of its field, high byte first.

/// A process with a listening socket that a connection to 127.0.0.1 or ::1 would reach.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bound {
    pub pid: u32,
    pub on_ipv4: bool,
    pub on_ipv6: bool,
}

/// The state Windows gives a socket that waits for connections (`MIB_TCP_STATE_LISTEN`).
pub const LISTENING: u32 = 2;
pub const IPV4_ROW: usize = 24;
pub const IPV6_ROW: usize = 56;

fn number(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_ne_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn port(row: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*row.get(at)?, *row.get(at + 1)?]))
}

/// The rows of a table: as many as it says it has, and never more than are really there.
fn rows(table: &[u8], size: usize) -> impl Iterator<Item = &[u8]> {
    let count = number(table, 0).unwrap_or(0) as usize;
    table.get(4..).unwrap_or(&[]).chunks_exact(size).take(count)
}

/// Processes listening on `port` at 127.0.0.1 or on every IPv4 address.
pub fn listeners_v4(table: &[u8], port: u16) -> Vec<Bound> {
    rows(table, IPV4_ROW)
        .filter_map(|row| {
            let listening = number(row, 0)? == LISTENING;
            let address = row.get(4..8)?;
            let same_port = self::port(row, 8)? == port;
            let reachable = address == [127, 0, 0, 1] || address == [0, 0, 0, 0];
            (listening && same_port && reachable).then_some(Bound { pid: number(row, 20)?, on_ipv4: true, on_ipv6: false })
        })
        .collect()
}

/// Processes listening on `port` at ::1 or on every IPv6 address. A socket on every
/// address may take IPv4 too; Windows then lists it in the IPv4 table as well.
pub fn listeners_v6(table: &[u8], port: u16) -> Vec<Bound> {
    rows(table, IPV6_ROW)
        .filter_map(|row| {
            let address = row.get(0..16)?;
            let same_port = self::port(row, 20)? == port;
            let listening = number(row, 48)? == LISTENING;
            let every_address = address.iter().all(|byte| *byte == 0);
            let loopback = address[..15].iter().all(|byte| *byte == 0) && address[15] == 1;
            (listening && same_port && (every_address || loopback)).then_some(Bound { pid: number(row, 52)?, on_ipv4: false, on_ipv6: true })
        })
        .collect()
}

/// One entry per process, in the order they first appear.
pub fn by_process(sockets: Vec<Bound>) -> Vec<Bound> {
    let mut processes: Vec<Bound> = Vec::new();
    for socket in sockets {
        match processes.iter_mut().find(|process| process.pid == socket.pid) {
            Some(process) => {
                process.on_ipv4 |= socket.on_ipv4;
                process.on_ipv6 |= socket.on_ipv6;
            }
            None => processes.push(socket),
        }
    }
    processes
}

#[cfg(test)]
mod tests {
    use std::net::Ipv6Addr;

    use super::*;

    const CONNECTED: u32 = 5;

    /// A table as Windows lays it out: the count, then the rows.
    fn table(rows: &[Vec<u8>]) -> Vec<u8> {
        let mut bytes = (rows.len() as u32).to_ne_bytes().to_vec();
        rows.iter().for_each(|row| bytes.extend_from_slice(row));
        bytes
    }

    /// A port as Windows stores it: two bytes, high byte first, in a four-byte field.
    fn port_field(port: u16) -> [u8; 4] {
        let [high, low] = port.to_be_bytes();
        [high, low, 0, 0]
    }

    fn v4(state: u32, address: [u8; 4], port: u16, pid: u32) -> Vec<u8> {
        let row = [&state.to_ne_bytes()[..], &address, &port_field(port), &[0; 4], &[0; 4], &pid.to_ne_bytes()].concat();
        assert_eq!(row.len(), IPV4_ROW);
        row
    }

    fn v6(state: u32, address: &str, port: u16, pid: u32) -> Vec<u8> {
        let address = address.parse::<Ipv6Addr>().unwrap().octets();
        let row = [&address[..], &[0; 4], &port_field(port), &[0; 16], &[0; 4], &[0; 4], &state.to_ne_bytes(), &pid.to_ne_bytes()].concat();
        assert_eq!(row.len(), IPV6_ROW);
        row
    }

    #[test]
    fn reads_the_ipv4_table() {
        let listeners = table(&[
            v4(LISTENING, [127, 0, 0, 1], 8085, 4242),
            v4(LISTENING, [0, 0, 0, 0], 22, 4),
            // On a LAN address: a connection to 127.0.0.1 would not reach it.
            v4(LISTENING, [10, 0, 2, 15], 8085, 5555),
            // Connected, not listening.
            v4(CONNECTED, [127, 0, 0, 1], 8085, 4299),
            v4(LISTENING, [0, 0, 0, 0], 8086, 4300),
            // Another loopback address is not the one a login's redirect names.
            v4(LISTENING, [127, 0, 0, 2], 8085, 6000),
        ]);
        assert_eq!(listeners_v4(&listeners, 8085), vec![Bound { pid: 4242, on_ipv4: true, on_ipv6: false }]);
        // A socket on every address counts.
        assert_eq!(listeners_v4(&listeners, 8086), vec![Bound { pid: 4300, on_ipv4: true, on_ipv6: false }]);
        assert_eq!(listeners_v4(&listeners, 22).len(), 1);
        assert!(listeners_v4(&listeners, 9999).is_empty());
    }

    #[test]
    fn the_port_is_read_high_byte_first() {
        // Port 8085 is 0x1F95. Read the other way round it would be 0x951F, port 38175.
        let listeners = table(&[v4(LISTENING, [127, 0, 0, 1], 8085, 1)]);
        assert_eq!(&listeners[12..16], &[0x1F, 0x95, 0, 0]);
        assert_eq!(listeners_v4(&listeners, 8085).len(), 1);
        assert!(listeners_v4(&listeners, 38175).is_empty());
    }

    #[test]
    fn reads_the_ipv6_table() {
        let listeners = table(&[
            v6(LISTENING, "::1", 8085, 4242),
            v6(LISTENING, "::", 8086, 4300),
            v6(LISTENING, "fe80::ff:5450:b6ad:1dfe", 8085, 5555),
            v6(CONNECTED, "::1", 8085, 4299),
        ]);
        assert_eq!(listeners_v6(&listeners, 8085), vec![Bound { pid: 4242, on_ipv4: false, on_ipv6: true }]);
        assert_eq!(listeners_v6(&listeners, 8086), vec![Bound { pid: 4300, on_ipv4: false, on_ipv6: true }]);
        assert!(listeners_v6(&listeners, 9999).is_empty());
    }

    #[test]
    fn a_process_on_both_kinds_of_address_is_one_process_and_two_are_two() {
        let both = [
            listeners_v4(&table(&[v4(LISTENING, [127, 0, 0, 1], 8085, 4242)]), 8085),
            listeners_v6(&table(&[v6(LISTENING, "::1", 8085, 4242)]), 8085),
        ]
        .concat();
        assert_eq!(by_process(both), vec![Bound { pid: 4242, on_ipv4: true, on_ipv6: true }]);

        // Two processes on one port stay two: the caller then treats the port as nobody's.
        let shared = table(&[v4(LISTENING, [127, 0, 0, 1], 8085, 4242), v4(LISTENING, [0, 0, 0, 0], 8085, 7000)]);
        assert_eq!(by_process(listeners_v4(&shared, 8085)).iter().map(|process| process.pid).collect::<Vec<_>>(), vec![4242, 7000]);
        assert!(by_process(Vec::new()).is_empty());
    }

    #[test]
    fn a_damaged_table_is_read_as_far_as_it_goes_and_never_past_its_end() {
        let good = table(&[v4(LISTENING, [127, 0, 0, 1], 8085, 4242), v4(LISTENING, [127, 0, 0, 1], 8085, 4243)]);
        // Cut anywhere: only whole rows count.
        for end in 0..good.len() {
            let whole_rows = end.saturating_sub(4) / IPV4_ROW;
            assert_eq!(listeners_v4(&good[..end], 8085).len(), whole_rows.min(2), "cut at {end}");
        }
        // A count larger than the table.
        let mut lying = good.clone();
        lying[..4].copy_from_slice(&1000u32.to_ne_bytes());
        assert_eq!(listeners_v4(&lying, 8085).len(), 2);
        // A count smaller than the table: what is past it is not read.
        lying[..4].copy_from_slice(&1u32.to_ne_bytes());
        assert_eq!(listeners_v4(&lying, 8085).len(), 1);
        // An IPv4 table read as IPv6, and noise, give nothing.
        assert!(listeners_v6(&good, 8085).is_empty());
        assert!(listeners_v4(&[0xFF; 3], 8085).is_empty());
        assert!(listeners_v6(&[], 8085).is_empty());
        assert!(listeners_v4(&[0xAB; 100], 0xABAB).is_empty(), "noise is not in the listening state");
    }
}
