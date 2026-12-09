//! Rule one: which URLs are logins Farloop may carry to a phone.

use std::fmt;

use crate::text::{MAX_URL_LEN, is_plain, parse_port, query_pairs, values};

/// The loopback spellings a redirect may use. Nothing else counts: not `LOCALHOST`, not
/// `127.1`, not `localhost.`, not a decimal or hex address.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LoopbackHost {
    Localhost,
    V4,
    V6,
}

impl LoopbackHost {
    pub fn as_str(self) -> &'static str {
        match self {
            LoopbackHost::Localhost => "localhost",
            LoopbackHost::V4 => "127.0.0.1",
            LoopbackHost::V6 => "[::1]",
        }
    }

    fn parse_prefix(text: &str) -> Option<(Self, &str)> {
        [LoopbackHost::Localhost, LoopbackHost::V4, LoopbackHost::V6]
            .into_iter()
            .find_map(|host| text.strip_prefix(host.as_str()).map(|rest| (host, rest)))
    }
}

/// Where the browser ends up after the sign-in: the CLI's own listener.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LoopbackRedirect {
    pub host: LoopbackHost,
    pub port: u16,
    /// Always starts with `/`.
    pub path: String,
}

impl LoopbackRedirect {
    /// `http://host:port`, exactly as a callback URL must start.
    pub fn origin(&self) -> String {
        format!("http://{}:{}", self.host.as_str(), self.port)
    }

    /// The `Host` header a browser would send to this listener.
    pub fn host_header(&self) -> String {
        format!("{}:{}", self.host.as_str(), self.port)
    }

    /// Unprivileged ports only: a CLI's listener never sits on a system port.
    const MIN_PORT: u16 = 1024;

    fn parse(redirect_uri: &str) -> Result<Self, NotALogin> {
        if !is_plain(redirect_uri) {
            return Err(NotALogin::RedirectNotLoopback);
        }
        let rest = redirect_uri.strip_prefix("http://").ok_or(NotALogin::RedirectNotLoopback)?;
        let (host, rest) = LoopbackHost::parse_prefix(rest).ok_or(NotALogin::RedirectNotLoopback)?;
        // The host must be followed by a port. This is also what refuses
        // `http://localhost.evil.example` and `http://localhost@evil.example`.
        let rest = rest.strip_prefix(':').ok_or(NotALogin::RedirectNotLoopback)?;
        if rest.contains(['?', '#']) {
            return Err(NotALogin::RedirectHasQuery);
        }
        let (port, path) = match rest.find('/') {
            Some(slash) => rest.split_at(slash),
            None => (rest, "/"),
        };
        let port = parse_port(port).filter(|port| *port >= Self::MIN_PORT).ok_or(NotALogin::RedirectPort)?;
        Ok(Self { host, port, path: path.to_owned() })
    }
}

/// A login a CLI started, in the one shape Farloop carries: authorization-code flow,
/// redirect to an `http` loopback listener, with a `state` to match the callback against.
#[derive(Clone, PartialEq, Eq)]
pub struct LoginRequest {
    /// The URL exactly as the CLI opened it. It is what the phone's browser will load.
    pub authorize_url: String,
    /// Host of the sign-in page, for showing to the person who approves.
    pub sign_in_host: String,
    pub redirect: LoopbackRedirect,
    pub state: String,
}

impl fmt::Debug for LoginRequest {
    /// Never prints the URL or the state: this type ends up in logs and error messages.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LoginRequest").field("sign_in_host", &self.sign_in_host).field("redirect", &self.redirect).finish_non_exhaustive()
    }
}

/// Why a URL is not such a login. All of these send the URL to the local browser.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotALogin {
    TooLong,
    /// Contains a character browsers strip or rewrite, or one outside printable ASCII.
    NotPlainAscii,
    NotHttps,
    HasFragment,
    /// The sign-in host is not a plain lowercase domain name, or carries a user name.
    BadSignInHost,
    NoQuery,
    BadEncoding,
    Missing(&'static str),
    Duplicate(&'static str),
    /// `response_type` is not exactly `code`. Flows that return tokens in the URL are
    /// never carried.
    NotCodeFlow,
    /// `response_mode` asks for something other than the query string (a form post, a
    /// fragment), so the callback is not a URL that can be replayed.
    NotQueryResponse,
    RedirectNotLoopback,
    RedirectPort,
    RedirectHasQuery,
    EmptyState,
}

impl fmt::Display for NotALogin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NotALogin::TooLong => write!(f, "the URL is longer than {MAX_URL_LEN} bytes"),
            NotALogin::NotPlainAscii => f.write_str("the URL has characters outside plain ASCII"),
            NotALogin::NotHttps => f.write_str("the URL is not https"),
            NotALogin::HasFragment => f.write_str("the URL has a fragment"),
            NotALogin::BadSignInHost => f.write_str("the sign-in host is not a plain domain name"),
            NotALogin::NoQuery => f.write_str("the URL has no query"),
            NotALogin::BadEncoding => f.write_str("the query is not validly encoded"),
            NotALogin::Missing(name) => write!(f, "there is no {name}"),
            NotALogin::Duplicate(name) => write!(f, "{name} appears more than once"),
            NotALogin::NotCodeFlow => f.write_str("response_type is not code"),
            NotALogin::NotQueryResponse => f.write_str("the response is not returned in the query string"),
            NotALogin::RedirectNotLoopback => f.write_str("redirect_uri is not http on localhost, 127.0.0.1 or [::1]"),
            NotALogin::RedirectPort => f.write_str("redirect_uri has no usable port"),
            NotALogin::RedirectHasQuery => f.write_str("redirect_uri has a query or fragment"),
            NotALogin::EmptyState => f.write_str("state is empty"),
        }
    }
}

impl LoginRequest {
    /// Reads an authorize URL. This covers the parts of rule one that depend on the URL
    /// alone; whether a local process is listening on the redirect port is checked by the
    /// caller, which can see the machine.
    pub fn parse(url: &str) -> Result<Self, NotALogin> {
        if url.len() > MAX_URL_LEN {
            return Err(NotALogin::TooLong);
        }
        if !is_plain(url) {
            return Err(NotALogin::NotPlainAscii);
        }
        let rest = url.strip_prefix("https://").ok_or(NotALogin::NotHttps)?;
        if rest.contains('#') {
            return Err(NotALogin::HasFragment);
        }
        let authority_end = rest.find(['/', '?']).unwrap_or(rest.len());
        let sign_in_host = sign_in_host(&rest[..authority_end]).ok_or(NotALogin::BadSignInHost)?;
        let (_path, query) = rest[authority_end..].split_once('?').ok_or(NotALogin::NoQuery)?;
        let pairs = query_pairs(query).ok_or(NotALogin::BadEncoding)?;

        let only = |name: &'static str| match values(&pairs, name)[..] {
            [] => Ok(None),
            [value] => Ok(Some(value)),
            _ => Err(NotALogin::Duplicate(name)),
        };
        if only("response_type")?.ok_or(NotALogin::Missing("response_type"))? != "code" {
            return Err(NotALogin::NotCodeFlow);
        }
        if only("response_mode")?.is_some_and(|mode| mode != "query") {
            return Err(NotALogin::NotQueryResponse);
        }
        let redirect = LoopbackRedirect::parse(only("redirect_uri")?.ok_or(NotALogin::Missing("redirect_uri"))?)?;
        let state = only("state")?.ok_or(NotALogin::Missing("state"))?;
        if state.is_empty() {
            return Err(NotALogin::EmptyState);
        }

        Ok(Self { authorize_url: url.to_owned(), sign_in_host, redirect, state: state.to_owned() })
    }
}

/// Accepts `name.example` or `name.example:8443` and returns the name. The host must be a
/// lowercase domain name whose last label starts with a letter: browsers read a host that
/// ends in a number (`2130706433`, `0x7f.1`) as an IP address.
pub(crate) fn sign_in_host(authority: &str) -> Option<String> {
    let (host, port) = match authority.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (authority, None),
    };
    if port.is_some_and(|port| parse_port(port).is_none()) || host.len() > 253 {
        return None;
    }
    let labels: Vec<&str> = host.split('.').collect();
    let label_ok = |label: &&str| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };
    let last = labels.last()?;
    (labels.len() >= 2 && labels.iter().all(label_ok) && last.as_bytes()[0].is_ascii_lowercase()).then(|| host.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shapes the supported CLIs really open, with made-up identifiers.
    const CLAUDE: &str = "https://claude.com/cai/oauth/authorize?code=true&client_id=9d1c250a-0000-4000-8000-000000000000&response_type=code&redirect_uri=http%3A%2F%2Flocalhost%3A61412%2Fcallback&scope=org%3Acreate_api_key+user%3Aprofile+user%3Ainference&code_challenge=AbCdEfGhIjKlMnOpQrStUvWxYz0123456789-_abcde&code_challenge_method=S256&state=xYz_0123456789-abcdefghijklmnopqrstuvwxyzABC";
    const CODEX: &str = "https://auth.openai.com/oauth/authorize?response_type=code&client_id=app_EXAMPLE&redirect_uri=http%3A%2F%2F127.0.0.1%3A1455%2Fauth%2Fcallback&scope=openid%20profile%20email%20offline_access&code_challenge=abc&code_challenge_method=S256&id_token_add_organizations=true&codex_cli_simplified_flow=true&state=st4te&originator=codex_cli_rs";
    const GCLOUD: &str = "https://accounts.google.com/o/oauth2/auth?response_type=code&client_id=123.apps.googleusercontent.com&redirect_uri=http%3A%2F%2Flocalhost%3A8085%2F&scope=openid+https%3A%2F%2Fwww.googleapis.com%2Fauth%2Fcloud-platform&state=AbC123&access_type=offline&code_challenge=xyz&code_challenge_method=S256";

    fn base(redirect_uri: &str) -> String {
        format!("https://id.example/authorize?response_type=code&redirect_uri={redirect_uri}&state=s1")
    }

    #[test]
    fn reads_the_supported_clis() {
        let claude = LoginRequest::parse(CLAUDE).unwrap();
        assert_eq!(claude.sign_in_host, "claude.com");
        assert_eq!(claude.redirect, LoopbackRedirect { host: LoopbackHost::Localhost, port: 61412, path: "/callback".into() });
        assert_eq!(claude.state, "xYz_0123456789-abcdefghijklmnopqrstuvwxyzABC");
        assert_eq!(claude.authorize_url, CLAUDE);

        let codex = LoginRequest::parse(CODEX).unwrap();
        assert_eq!(codex.sign_in_host, "auth.openai.com");
        assert_eq!(codex.redirect, LoopbackRedirect { host: LoopbackHost::V4, port: 1455, path: "/auth/callback".into() });

        let gcloud = LoginRequest::parse(GCLOUD).unwrap();
        assert_eq!(gcloud.redirect, LoopbackRedirect { host: LoopbackHost::Localhost, port: 8085, path: "/".into() });
    }

    #[test]
    fn accepts_an_unencoded_redirect_and_an_ipv6_one() {
        let raw = LoginRequest::parse(&base("http://localhost:5000/cb")).unwrap();
        assert_eq!(raw.redirect.path, "/cb");
        let v6 = LoginRequest::parse(&base("http%3A%2F%2F%5B%3A%3A1%5D%3A5000")).unwrap();
        assert_eq!(v6.redirect, LoopbackRedirect { host: LoopbackHost::V6, port: 5000, path: "/".into() });
        assert_eq!(v6.redirect.origin(), "http://[::1]:5000");
    }

    #[test]
    fn ordinary_links_are_not_logins() {
        for url in [
            "https://example.com/",
            "https://example.com/?q=redirect_uri",
            "https://news.example/article?id=5&state=x",
            "http://localhost:3000/",
            "file:///etc/passwd",
            "mailto:a@example.com",
            "",
        ] {
            assert!(LoginRequest::parse(url).is_err(), "{url}");
        }
    }

    #[test]
    fn only_https_authorize_urls() {
        let http = CLAUDE.replacen("https://", "http://", 1);
        assert_eq!(LoginRequest::parse(&http), Err(NotALogin::NotHttps));
        let upper = CLAUDE.replacen("https://", "HTTPS://", 1);
        assert_eq!(LoginRequest::parse(&upper), Err(NotALogin::NotHttps));
    }

    #[test]
    fn refuses_redirects_that_are_not_exactly_loopback() {
        for redirect in [
            "https://localhost:5000/cb",
            "http://localhost.evil.example:5000/cb",
            "http://localhost:5000@evil.example/cb",
            "http://user@localhost:5000/cb",
            "http://evil.example:5000/cb",
            "http://evil.example/?http://localhost:5000/cb",
            "http://LOCALHOST:5000/cb",
            "http://localhost.:5000/cb",
            "http://127.0.0.2:5000/cb",
            "http://127.1:5000/cb",
            "http://2130706433:5000/cb",
            "http://0x7f.0.0.1:5000/cb",
            "http://0177.0.0.1:5000/cb",
            "http://0.0.0.0:5000/cb",
            "http://[::ffff:127.0.0.1]:5000/cb",
            "http://[0:0:0:0:0:0:0:1]:5000/cb",
            "http://::1:5000/cb",
            "http://192.168.1.10:5000/cb",
            "http://localhost/cb",
            "http://localhost:/cb",
            "//localhost:5000/cb",
            "localhost:5000/cb",
            "myapp://localhost:5000/cb",
            "urn:ietf:wg:oauth:2.0:oob",
        ] {
            let url = base(&redirect.replace(':', "%3A").replace('/', "%2F").replace('@', "%40").replace('?', "%3F"));
            let result = LoginRequest::parse(&url);
            assert!(
                matches!(result, Err(NotALogin::RedirectNotLoopback | NotALogin::RedirectPort | NotALogin::RedirectHasQuery)),
                "{redirect} -> {result:?}"
            );
        }
    }

    #[test]
    fn refuses_unusable_redirect_ports() {
        for port in ["0", "80", "443", "1023", "65536", "99999", "08085", "8085a", "%2B8085", "0x1f95", "-1"] {
            let result = LoginRequest::parse(&base(&format!("http://localhost:{port}/cb")));
            assert_eq!(result, Err(NotALogin::RedirectPort), "{port}");
        }
        assert!(LoginRequest::parse(&base("http://localhost:1024/cb")).is_ok());
        assert!(LoginRequest::parse(&base("http://localhost:65535/cb")).is_ok());
    }

    #[test]
    fn refuses_a_redirect_with_its_own_query_or_fragment() {
        for redirect in ["http://localhost:5000/cb%3Fx%3D1", "http://localhost:5000/cb%23frag", "http://localhost:5000%3Fx"] {
            assert_eq!(LoginRequest::parse(&base(redirect)), Err(NotALogin::RedirectHasQuery), "{redirect}");
        }
    }

    #[test]
    fn refuses_redirects_with_characters_browsers_rewrite() {
        for redirect in
            ["http://localhost:5000/c%0Ab", "http://localhost:5000/c%09b", "http://localhost:5000%5C@evil.example/", "http://localhost:5000/c%20b"]
        {
            assert!(LoginRequest::parse(&base(redirect)).is_err(), "{redirect}");
        }
    }

    #[test]
    fn only_the_code_flow() {
        for response_type in ["token", "id_token", "code+id_token", "code%20token", "Code", ""] {
            let url = format!("https://id.example/authorize?response_type={response_type}&redirect_uri=http://localhost:5000/cb&state=s");
            assert_eq!(LoginRequest::parse(&url), Err(NotALogin::NotCodeFlow), "{response_type}");
        }
        let missing = "https://id.example/authorize?redirect_uri=http://localhost:5000/cb&state=s";
        assert_eq!(LoginRequest::parse(missing), Err(NotALogin::Missing("response_type")));
    }

    #[test]
    fn only_query_responses() {
        for mode in ["form_post", "fragment", "web_message", ""] {
            let url = format!("{}&response_mode={mode}", base("http://localhost:5000/cb"));
            assert_eq!(LoginRequest::parse(&url), Err(NotALogin::NotQueryResponse), "{mode}");
        }
        assert!(LoginRequest::parse(&format!("{}&response_mode=query", base("http://localhost:5000/cb"))).is_ok());
    }

    #[test]
    fn state_is_required_and_single() {
        let none = "https://id.example/authorize?response_type=code&redirect_uri=http://localhost:5000/cb";
        assert_eq!(LoginRequest::parse(none), Err(NotALogin::Missing("state")));
        assert_eq!(LoginRequest::parse(&format!("{none}&state=")), Err(NotALogin::EmptyState));
        assert_eq!(LoginRequest::parse(&format!("{none}&state=a&state=b")), Err(NotALogin::Duplicate("state")));
    }

    #[test]
    fn duplicated_parameters_are_ambiguous() {
        let url = base("http://localhost:5000/cb");
        assert_eq!(LoginRequest::parse(&format!("{url}&redirect_uri=http://localhost:6000/cb")), Err(NotALogin::Duplicate("redirect_uri")));
        assert_eq!(LoginRequest::parse(&format!("{url}&response_type=token")), Err(NotALogin::Duplicate("response_type")));
        assert_eq!(LoginRequest::parse(&format!("{url}&response_mode=query&response_mode=form_post")), Err(NotALogin::Duplicate("response_mode")));
        // A name spelled with percent-encoding is still the same name to the server.
        assert_eq!(LoginRequest::parse(&format!("{url}&redirect%5Furi=http://evil.example/")), Err(NotALogin::Duplicate("redirect_uri")));
    }

    #[test]
    fn the_sign_in_host_is_a_plain_domain_name() {
        for authority in [
            "user@id.example",
            "user:pw@id.example",
            "id.example@evil.example",
            "ID.example",
            "localhost",
            "127.0.0.1",
            "2130706433",
            "0x7f.1",
            "id.example.123",
            "[::1]",
            "id..example",
            "-id.example",
            "id.example:0",
            "id.example:port",
            "id.example:",
            "",
            "xn--.example-",
        ] {
            let url = format!("https://{authority}/authorize?response_type=code&redirect_uri=http://localhost:5000/cb&state=s");
            let result = LoginRequest::parse(&url);
            assert!(matches!(result, Err(NotALogin::BadSignInHost | NotALogin::NotPlainAscii)), "{authority} -> {result:?}");
        }
        let with_port = "https://id.example:8443/authorize?response_type=code&redirect_uri=http://localhost:5000/cb&state=s";
        assert_eq!(LoginRequest::parse(with_port).unwrap().sign_in_host, "id.example");
        let punycode = "https://xn--bcher-kva.example/a?response_type=code&redirect_uri=http://localhost:5000/cb&state=s";
        assert_eq!(LoginRequest::parse(punycode).unwrap().sign_in_host, "xn--bcher-kva.example");
    }

    #[test]
    fn refuses_what_browsers_would_rewrite() {
        let good = base("http://localhost:5000/cb");
        for url in [
            good.replacen("https://id.example", "https://id.example\\@evil.example", 1),
            good.replacen("https://", "https://\t", 1),
            format!("{good}\n"),
            format!(" {good}"),
            format!("{good}&x=é"),
            format!("{good}#fragment"),
            format!("{good}&x=%zz"),
        ] {
            assert!(LoginRequest::parse(&url).is_err(), "{url:?}");
        }
    }

    #[test]
    fn refuses_oversized_urls() {
        let long = format!("{}&pad={}", base("http://localhost:5000/cb"), "a".repeat(MAX_URL_LEN));
        assert_eq!(LoginRequest::parse(&long), Err(NotALogin::TooLong));
    }

    #[test]
    fn debug_output_hides_the_url_and_state() {
        let text = format!("{:?}", LoginRequest::parse(CLAUDE).unwrap());
        assert!(!text.contains("xYz_0123456789"), "{text}");
        assert!(!text.contains("code_challenge"), "{text}");
    }
}
