//! Just enough DNS to learn whether a brand-new name exists yet, without asking a resolver
//! that would remember the answer.
//!
//! A quick tunnel gets a name that did not exist a second earlier. Ask the system for it
//! too soon and the answer is "no such name", which the system, the router and the
//! provider's resolver may all go on repeating for minutes, long after the name works.
//! The servers that own the zone remember nothing: they say what is true now. So the
//! daemon asks them, and connects to the address they give, and the ordinary resolvers
//! first hear of the name when the phone asks, by which time it exists.
//!
//! Answers here are not authenticated, and need not be: the address is only used for a
//! TLS connection that checks the certificate against the name, and the tunnel still has
//! to pass its proof.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use tokio::net::UdpSocket;
use tokio::time::timeout;

const A: u16 = 1;
const NS: u16 = 2;
const CNAME: u16 = 5;
const AAAA: u16 = 28;
const NO_SUCH_NAME: u8 = 3;
const PATIENCE: Duration = Duration::from_millis(1500);

/// What the owners of a name's zone say about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AtTheSource {
    /// The name exists and these are its addresses.
    Found(Vec<IpAddr>),
    /// The name exists, but its addresses have to come from somewhere else.
    Exists,
    /// There is no such name, at least not yet.
    NotYet,
    /// Nobody could be asked.
    Unknown,
}

/// One record of an answer that this module cares about.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Record {
    Address(IpAddr),
    NameServer(String),
    Alias,
}

#[derive(Debug, PartialEq, Eq)]
struct Answer {
    code: u8,
    records: Vec<Record>,
}

/// Builds a query for one name and type. `recurse` asks the server to look the answer up
/// elsewhere; a zone's own servers are asked without it.
fn question(id: u16, name: &str, kind: u16, recurse: bool) -> Option<Vec<u8>> {
    let mut packet = Vec::with_capacity(32 + name.len());
    packet.extend_from_slice(&id.to_be_bytes());
    packet.extend_from_slice(&[u8::from(recurse), 0, 0, 1, 0, 0, 0, 0, 0, 0]);
    for label in name.trim_end_matches('.').split('.') {
        if label.is_empty() || label.len() > 63 {
            return None;
        }
        packet.push(label.len() as u8);
        packet.extend_from_slice(label.as_bytes());
    }
    packet.push(0);
    packet.extend_from_slice(&kind.to_be_bytes());
    packet.extend_from_slice(&[0, 1]);
    Some(packet)
}

/// Reads a name at `at`, following the pointers DNS uses to avoid repeating itself.
/// Returns the name and where the bytes after it start.
fn name(packet: &[u8], mut at: usize) -> Option<(String, usize)> {
    let mut text = String::new();
    let mut after = None;
    // A packet holds at most this many pointers that all lead backwards.
    for _ in 0..64 {
        let length = *packet.get(at)? as usize;
        match length {
            0 => return Some((text, after.unwrap_or(at + 1))),
            1..=63 => {
                let label = packet.get(at + 1..at + 1 + length)?;
                if !text.is_empty() {
                    text.push('.');
                }
                text.push_str(&String::from_utf8_lossy(label).to_ascii_lowercase());
                at += 1 + length;
            }
            _ if length & 0xC0 == 0xC0 => {
                let target = ((length & 0x3F) << 8) | *packet.get(at + 1)? as usize;
                after.get_or_insert(at + 2);
                at = target;
            }
            _ => return None,
        }
    }
    None
}

/// Reads the answer section of a reply to the question with this ID.
fn answer(packet: &[u8], id: u16) -> Option<Answer> {
    let number = |at: usize| Some(u16::from_be_bytes([*packet.get(at)?, *packet.get(at + 1)?]));
    let is_reply = packet.get(2)? & 0x80 != 0;
    let cut_short = packet.get(2)? & 0x02 != 0;
    if number(0)? != id || !is_reply || cut_short {
        return None;
    }
    let code = packet.get(3)? & 0x0F;
    let mut at = 12;
    for _ in 0..number(4)? {
        at = name(packet, at)?.1 + 4;
    }
    let mut records = Vec::new();
    for _ in 0..number(6)? {
        at = name(packet, at)?.1;
        let (kind, length) = (number(at)?, number(at + 8)? as usize);
        let data = at + 10;
        let bytes = packet.get(data..data + length)?;
        match kind {
            A => records.push(Record::Address(IpAddr::V4(Ipv4Addr::from(<[u8; 4]>::try_from(bytes).ok()?)))),
            AAAA => records.push(Record::Address(IpAddr::V6(Ipv6Addr::from(<[u8; 16]>::try_from(bytes).ok()?)))),
            NS => records.push(Record::NameServer(name(packet, data)?.0)),
            CNAME => records.push(Record::Alias),
            _ => {}
        }
        at = data + length;
    }
    Some(Answer { code, records })
}

async fn ask(server: SocketAddr, name: &str, kind: u16, recurse: bool) -> Option<Answer> {
    let mut id = [0u8; 2];
    getrandom::fill(&mut id).ok()?;
    let id = u16::from_be_bytes(id);
    let local: SocketAddr = if server.is_ipv4() { (Ipv4Addr::UNSPECIFIED, 0).into() } else { (Ipv6Addr::UNSPECIFIED, 0).into() };
    let socket = UdpSocket::bind(local).await.ok()?;
    // Connected, so that only this server's reply is read.
    socket.connect(server).await.ok()?;
    socket.send(&question(id, name, kind, recurse)?).await.ok()?;
    let mut reply = [0u8; 1500];
    let read = timeout(PATIENCE, socket.recv(&mut reply)).await.ok()?.ok()?;
    answer(&reply[..read], id)
}

/// The resolvers this computer is set up to use, then two public ones.
fn resolvers() -> Vec<SocketAddr> {
    let mut servers: Vec<IpAddr> = crate::platform::dns_servers();
    servers.extend([IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)), IpAddr::V6(Ipv6Addr::new(0x2606, 0x4700, 0x4700, 0, 0, 0, 0, 0x1111))]);
    servers.dedup();
    servers.into_iter().take(4).map(|ip| SocketAddr::new(ip, 53)).collect()
}

/// The servers that own the zone `host` is in: the name servers of the nearest parent
/// domain that has any. Asking for those is safe, the parent has existed all along.
async fn owners(host: &str) -> Vec<SocketAddr> {
    let labels: Vec<&str> = host.split('.').collect();
    let resolvers = resolvers();
    // From the direct parent up to, and not including, the top-level domain.
    for start in 1..labels.len().saturating_sub(1) {
        let zone = labels[start..].join(".");
        for resolver in &resolvers {
            let Some(reply) = ask(*resolver, &zone, NS, true).await else { continue };
            let names: Vec<String> =
                reply.records.into_iter().filter_map(|record| if let Record::NameServer(name) = record { Some(name) } else { None }).collect();
            if names.is_empty() {
                // This resolver answered and the zone starts higher up.
                break;
            }
            let mut owners = Vec::new();
            for name in names.iter().take(3) {
                if let Ok(found) = tokio::net::lookup_host((name.as_str(), 53)).await {
                    owners.extend(found);
                }
            }
            if !owners.is_empty() {
                return owners;
            }
        }
    }
    Vec::new()
}

/// Asks the servers that own `host`'s zone whether the name exists, and for its addresses.
pub async fn at_the_source(host: &str) -> AtTheSource {
    for owner in owners(host).await.into_iter().take(4) {
        let (Some(v4), v6) = (ask(owner, host, A, false).await, ask(owner, host, AAAA, false).await) else { continue };
        if v4.code == NO_SUCH_NAME {
            return AtTheSource::NotYet;
        }
        if v4.code != 0 {
            // It would not say: it is not the owner after all, or it is unwell.
            continue;
        }
        let records: Vec<Record> = v4.records.into_iter().chain(v6.into_iter().flat_map(|reply| reply.records)).collect();
        let addresses: Vec<IpAddr> = records.iter().filter_map(|record| if let Record::Address(ip) = record { Some(*ip) } else { None }).collect();
        return match (addresses.is_empty(), records.contains(&Record::Alias)) {
            (false, _) => AtTheSource::Found(addresses),
            (true, true) => AtTheSource::Exists,
            // The name is there with no address of either kind: as good as not there yet.
            (true, false) => AtTheSource::NotYet,
        };
    }
    AtTheSource::Unknown
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A reply as a server sends it: the header, the question, then records whose names
    /// point back at the question's.
    fn reply(id: u16, flags: [u8; 2], asked: &str, kind: u16, records: &[(u16, Vec<u8>)]) -> Vec<u8> {
        let mut packet = question(id, asked, kind, false).unwrap();
        packet[2] = flags[0];
        packet[3] = flags[1];
        packet[6..8].copy_from_slice(&(records.len() as u16).to_be_bytes());
        for (kind, data) in records {
            packet.extend_from_slice(&[0xC0, 12]);
            packet.extend_from_slice(&kind.to_be_bytes());
            packet.extend_from_slice(&[0, 1, 0, 0, 1, 44]);
            packet.extend_from_slice(&(data.len() as u16).to_be_bytes());
            packet.extend_from_slice(data);
        }
        packet
    }

    #[test]
    fn a_question_is_laid_out_as_dns_expects() {
        let packet = question(0xBEEF, "quiet-river.trycloudflare.com", A, false).unwrap();
        assert_eq!(&packet[..12], &[0xBE, 0xEF, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
        assert_eq!(&packet[12..24], b"\x0bquiet-river");
        assert_eq!(&packet[packet.len() - 5..], &[0, 0, 1, 0, 1]);
        assert_eq!(question(1, "example.com.", NS, true).unwrap()[2], 1, "recursion is asked for");
        assert_eq!(question(1, "a..b", A, false), None);
        assert_eq!(question(1, &format!("{}.com", "x".repeat(64)), A, false), None);
    }

    #[test]
    fn addresses_are_read_from_a_reply() {
        let packet = reply(7, [0x84, 0], "t.example.com", A, &[(A, vec![104, 16, 230, 132]), (A, vec![104, 16, 231, 132])]);
        let read = answer(&packet, 7).unwrap();
        assert_eq!(read.code, 0);
        assert_eq!(read.records, vec![Record::Address("104.16.230.132".parse().unwrap()), Record::Address("104.16.231.132".parse().unwrap())]);

        let v6 = reply(7, [0x84, 0], "t.example.com", AAAA, &[(AAAA, "2606:4700::6810:e784".parse::<Ipv6Addr>().unwrap().octets().to_vec())]);
        assert_eq!(answer(&v6, 7).unwrap().records, vec![Record::Address("2606:4700::6810:e784".parse().unwrap())]);
    }

    #[test]
    fn name_servers_and_aliases_are_read_with_their_pointers() {
        // "ns1" followed by a pointer to "example.com" inside the question.
        let ns1 = [&[3u8][..], b"ns1", &[0xC0, 14]].concat();
        let packet = reply(9, [0x81, 0x80], "t.example.com", NS, &[(NS, ns1), (CNAME, vec![0xC0, 12]), (16, b"\x04text".to_vec())]);
        assert_eq!(answer(&packet, 9).unwrap().records, vec![Record::NameServer("ns1.example.com".into()), Record::Alias]);
    }

    #[test]
    fn a_name_that_does_not_exist_is_told_apart_from_no_reply() {
        let missing = reply(3, [0x84, 0x03], "nope.example.com", A, &[]);
        assert_eq!(answer(&missing, 3), Some(Answer { code: NO_SUCH_NAME, records: vec![] }));
    }

    #[test]
    fn replies_that_are_not_for_us_or_broken_are_dropped() {
        let good = reply(7, [0x84, 0], "t.example.com", A, &[(A, vec![1, 2, 3, 4])]);
        assert!(answer(&good, 8).is_none(), "another question's reply");
        assert!(answer(&reply(7, [0x04, 0], "t.example.com", A, &[]), 7).is_none(), "not a reply at all");
        assert!(answer(&reply(7, [0x86, 0], "t.example.com", A, &[]), 7).is_none(), "cut short");
        for end in 0..good.len() {
            assert!(answer(&good[..end], 7).is_none(), "cut at {end}");
        }
        // A pointer that points at itself must not spin forever.
        let mut looping = good.clone();
        let pointer = looping.len() - 16;
        looping[pointer + 1] = pointer as u8;
        assert!(answer(&looping, 7).is_none());
        // An address of the wrong length is not an address.
        assert!(answer(&reply(7, [0x84, 0], "t.example.com", A, &[(A, vec![1, 2, 3])]), 7).is_none());
    }

    /// Asks the real owners of a real zone. It needs the internet, so it runs only when
    /// asked: `cargo test -p farloop -- --ignored`.
    #[tokio::test]
    #[ignore]
    async fn the_owners_of_a_zone_answer_for_names_in_it() {
        assert!(matches!(at_the_source("api.trycloudflare.com").await, AtTheSource::Found(_) | AtTheSource::Exists));
        assert_eq!(at_the_source("farloop-no-such-name-0000.trycloudflare.com").await, AtTheSource::NotYet);
    }
}
