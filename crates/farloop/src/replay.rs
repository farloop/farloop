//! The one request Farloop sends to a CLI's listener.
//!
//! Written by hand instead of with an HTTP client so that what goes out is exactly known:
//! one connection, the request target the phone's browser asked for, no retry, no proxy,
//! no cookie, and no redirect followed anywhere but back to the same port.

use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use farloop_core::ReplayRequest;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;
use zeroize::Zeroize;

/// The listener's answer to the callback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Replayed {
    pub status: u16,
    /// How many of the listener's own redirects were followed afterwards.
    pub followed: u8,
}

const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
/// A CLI may exchange the code for tokens before it answers, so this is generous.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(60);
const DRAIN_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_HEAD: usize = 64 * 1024;
const MAX_FOLLOWED: u8 = 3;

/// Sends the callback once. An error means no answer could be read; the caller must not
/// try again, because the listener may have received the request.
pub async fn replay(address: IpAddr, port: u16, request: &ReplayRequest) -> Result<Replayed, String> {
    let first = get(address, port, &request.target, &request.host_header).await?;
    // Some listeners answer with a redirect to a page of their own and only finish once
    // that page is fetched (Codex and its /success). The callback itself is already
    // answered, so a failure from here on changes nothing.
    let mut next = first.same_port_redirect;
    let mut followed = 0;
    while let Some(path) = next.take() {
        if followed == MAX_FOLLOWED {
            break;
        }
        match get(address, port, &path, &request.host_header).await {
            Ok(answer) => next = answer.same_port_redirect,
            Err(_) => break,
        }
        followed += 1;
    }
    Ok(Replayed { status: first.status, followed })
}

struct Answer {
    status: u16,
    /// The path of a redirect that points back at the same listener.
    same_port_redirect: Option<String>,
}

async fn get(address: IpAddr, port: u16, target: &str, host_header: &str) -> Result<Answer, String> {
    let mut stream = timeout(CONNECT_TIMEOUT, TcpStream::connect(SocketAddr::new(address, port)))
        .await
        .map_err(|_| "connecting to the CLI's listener timed out".to_owned())?
        .map_err(|error| format!("could not connect to the CLI's listener: {error}"))?;

    let mut request = format!("GET {target} HTTP/1.1\r\nHost: {host_header}\r\nAccept: */*\r\nUser-Agent: farloop\r\nConnection: close\r\n\r\n");
    let sent = stream.write_all(request.as_bytes()).await;
    request.zeroize();
    sent.map_err(|error| format!("could not send the callback: {error}"))?;

    // The answer can carry secrets (Codex redirects to a URL holding an ID token), so it
    // is parsed in place, wiped, and never returned, logged or stored.
    let mut head = Vec::with_capacity(2048);
    let read = timeout(ANSWER_TIMEOUT, read_head(&mut stream, &mut head)).await;
    let answer = match read {
        Err(_) => Err("the CLI's listener did not answer in time".to_owned()),
        Ok(Err(error)) => Err(format!("could not read the CLI's answer: {error}")),
        Ok(Ok(())) => parse_head(&head, port).ok_or_else(|| "the CLI's listener did not answer with HTTP".to_owned()),
    };
    head.zeroize();

    // Read the rest like a browser would, so the listener finishes writing, and drop it.
    let mut scratch = [0u8; 4096];
    let _ = timeout(DRAIN_TIMEOUT, async { while matches!(stream.read(&mut scratch).await, Ok(count) if count > 0) {} }).await;
    scratch.zeroize();
    answer
}

async fn read_head(stream: &mut TcpStream, head: &mut Vec<u8>) -> std::io::Result<()> {
    let mut chunk = [0u8; 2048];
    loop {
        let count = stream.read(&mut chunk).await?;
        head.extend_from_slice(&chunk[..count]);
        let complete = head.windows(4).any(|window| window == b"\r\n\r\n");
        if complete || count == 0 || head.len() >= MAX_HEAD {
            chunk.zeroize();
            return Ok(());
        }
    }
}

fn parse_head(head: &[u8], port: u16) -> Option<Answer> {
    let end = head.windows(4).position(|window| window == b"\r\n\r\n").unwrap_or(head.len());
    let text = std::str::from_utf8(&head[..end]).ok()?;
    let mut lines = text.split("\r\n");
    let status_line = lines.next()?;
    let status: u16 = status_line.strip_prefix("HTTP/1.")?.get(2..5)?.parse().ok()?;
    if !(100..=599).contains(&status) {
        return None;
    }
    let same_port_redirect = matches!(status, 301 | 302 | 303 | 307 | 308)
        .then(|| {
            lines
                .filter_map(|line| line.split_once(':'))
                .find(|(name, _)| name.eq_ignore_ascii_case("location"))
                .and_then(|(_, value)| same_port_path(value.trim(), port))
        })
        .flatten();
    Some(Answer { status, same_port_redirect })
}

/// The path of a redirect target, if it points at this same loopback port. The query is
/// dropped on purpose: it is where Codex puts an ID token, and Farloop passes no token on.
fn same_port_path(location: &str, port: u16) -> Option<String> {
    let rest = if location.starts_with('/') && !location.starts_with("//") {
        location
    } else {
        let rest = location.strip_prefix("http://")?;
        let rest = ["localhost", "127.0.0.1", "[::1]"].iter().find_map(|host| rest.strip_prefix(host))?;
        let rest = rest.strip_prefix(':')?.strip_prefix(port.to_string().as_str())?;
        // Refuses `…:14550/` for port 1455, and `…:1455@elsewhere/`.
        rest.starts_with('/').then_some(rest)?
    };
    let path = rest.split(['?', '#']).next()?;
    let plain = path.bytes().all(|byte| byte.is_ascii_graphic() && !matches!(byte, b'\\' | b'"' | b'<' | b'>' | b'`'));
    plain.then(|| path.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_status() {
        assert_eq!(parse_head(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n", 5000).unwrap().status, 200);
        assert_eq!(parse_head(b"HTTP/1.0 400 Bad Request\r\n\r\nbody", 5000).unwrap().status, 400);
        assert_eq!(parse_head(b"HTTP/1.1 302 Found", 5000).unwrap().status, 302);
        for head in [&b"SSH-2.0-OpenSSH"[..], b"HTTP/2 200\r\n\r\n", b"HTTP/1.1 abc\r\n\r\n", b"HTTP/1.1 999 X\r\n\r\n", b"", b"\xff\xfe"] {
            assert!(parse_head(head, 5000).is_none(), "{head:?}");
        }
    }

    #[test]
    fn follows_only_redirects_back_to_the_same_port() {
        let redirect = |location: &str| {
            parse_head(format!("HTTP/1.1 302 Found\r\nServer: x\r\nLOCATION: {location}\r\n\r\n").as_bytes(), 1455).unwrap().same_port_redirect
        };
        assert_eq!(redirect("http://127.0.0.1:1455/success").as_deref(), Some("/success"));
        assert_eq!(redirect("http://localhost:1455/done/").as_deref(), Some("/done/"));
        assert_eq!(redirect("http://[::1]:1455/x").as_deref(), Some("/x"));
        assert_eq!(redirect("/success").as_deref(), Some("/success"));
        for elsewhere in [
            "https://platform.claude.com/oauth/code/success?app=claude-code",
            "https://127.0.0.1:1455/success",
            "http://127.0.0.1:14550/success",
            "http://127.0.0.1:145/success",
            "http://127.0.0.1:1455@evil.example/success",
            "http://127.0.0.1:1455.evil.example/success",
            "http://127.0.0.1/success",
            "http://127.0.0.1:1455",
            "http://evil.example:1455/success",
            "http://127.0.0.2:1455/success",
            "//evil.example/success",
            "success",
            "",
            "/a b",
            "/a\\b",
        ] {
            assert_eq!(redirect(elsewhere), None, "{elsewhere}");
        }
    }

    #[test]
    fn a_followed_redirect_never_carries_the_query() {
        let head = b"HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:1455/success?id_token=SECRET.JWT.VALUE&needs_setup=false\r\n\r\n";
        assert_eq!(parse_head(head, 1455).unwrap().same_port_redirect.as_deref(), Some("/success"));
    }

    #[test]
    fn a_location_on_a_normal_answer_is_ignored() {
        let head = b"HTTP/1.1 200 OK\r\nLocation: /success\r\n\r\n";
        assert_eq!(parse_head(head, 1455).unwrap().same_port_redirect, None);
    }
}
