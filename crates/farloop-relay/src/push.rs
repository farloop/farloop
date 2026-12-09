//! Sending the push that says "open the app", through Apple's and Google's services.
//!
//! The push never says which computer, which program or which service. The relay could
//! not say: it does not know. The phone learns the rest only after the person opens the
//! app and the app fetches and opens the sealed request.

use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use ring::rand::SystemRandom;
use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, RSA_PKCS1_SHA256, RsaKeyPair};
use serde_json::{Value, json};

use crate::{PushTarget, Pusher};

/// What the notification shows. The same words for every login.
const TITLE: &str = "Sign-in request";
const BODY: &str = "A program on your computer is waiting for you to sign in.";
/// A push not delivered within a login's lifetime is worthless.
const PUSH_LIFETIME_SECONDS: u64 = 600;

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|elapsed| elapsed.as_secs()).unwrap_or(0)
}

/// The DER bytes inside a PEM file's first block.
fn pem_to_der(pem: &str) -> Result<Vec<u8>, String> {
    let body: String = pem.lines().filter(|line| !line.starts_with("-----")).collect::<Vec<_>>().concat();
    STANDARD.decode(body.trim()).map_err(|_| "the key file is not valid PEM".to_owned())
}

fn jwt(header: Value, claims: Value, sign: impl FnOnce(&[u8]) -> Result<Vec<u8>, String>) -> Result<String, String> {
    let unsigned = format!("{}.{}", URL_SAFE_NO_PAD.encode(header.to_string()), URL_SAFE_NO_PAD.encode(claims.to_string()));
    let signature = sign(unsigned.as_bytes())?;
    Ok(format!("{unsigned}.{}", URL_SAFE_NO_PAD.encode(signature)))
}

/// Apple's push service, with a token made from a `.p8` key.
pub struct Apns {
    key: EcdsaKeyPair,
    key_id: String,
    team_id: String,
    /// The app's bundle identifier.
    topic: String,
    production: String,
    sandbox: String,
    /// Apple wants the token reused for a while, not minted per push.
    token: Mutex<Option<(String, u64)>>,
}

impl Apns {
    pub fn new(key_pem: &str, key_id: &str, team_id: &str, topic: &str) -> Result<Self, String> {
        let key = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &pem_to_der(key_pem)?, &SystemRandom::new())
            .map_err(|_| "the Apple key is not a P-256 private key".to_owned())?;
        Ok(Self {
            key,
            key_id: key_id.to_owned(),
            team_id: team_id.to_owned(),
            topic: topic.to_owned(),
            production: "https://api.push.apple.com".to_owned(),
            sandbox: "https://api.sandbox.push.apple.com".to_owned(),
            token: Mutex::new(None),
        })
    }

    /// Points both of Apple's addresses somewhere else. For tests.
    pub fn at(mut self, production: &str, sandbox: &str) -> Self {
        self.production = production.to_owned();
        self.sandbox = sandbox.to_owned();
        self
    }

    fn token(&self) -> Result<String, String> {
        let mut cached = self.token.lock().unwrap();
        // Apple accepts a token for an hour and objects to one refreshed too often.
        if let Some((token, made)) = cached.as_ref().filter(|(_, made)| now().saturating_sub(*made) < 45 * 60) {
            let _ = made;
            return Ok(token.clone());
        }
        let made = now();
        let token = jwt(json!({"alg": "ES256", "kid": self.key_id}), json!({"iss": self.team_id, "iat": made}), |message| {
            self.key.sign(&SystemRandom::new(), message).map(|signature| signature.as_ref().to_vec()).map_err(|_| "signing failed".to_owned())
        })?;
        *cached = Some((token.clone(), made));
        Ok(token)
    }

    async fn send(&self, client: &reqwest::Client, target: &PushTarget) -> Result<(), String> {
        let base = if target.sandbox { &self.sandbox } else { &self.production };
        let body = json!({"aps": {"alert": {"title": TITLE, "body": BODY}, "sound": "default", "interruption-level": "time-sensitive"}});
        let response = client
            .post(format!("{base}/3/device/{}", target.device_token))
            .bearer_auth(self.token()?)
            .header("apns-topic", &self.topic)
            .header("apns-push-type", "alert")
            .header("apns-priority", "10")
            .header("apns-expiration", (now() + PUSH_LIFETIME_SECONDS).to_string())
            .json(&body)
            .send()
            .await
            .map_err(|error| format!("Apple's push service could not be reached: {error}"))?;
        if response.status().is_success() { Ok(()) } else { Err(format!("Apple's push service answered {}", response.status().as_u16())) }
    }
}

/// Google's push service, with a token made from a service account file.
pub struct Fcm {
    key: RsaKeyPair,
    client_email: String,
    token_url: String,
    send_url: String,
    token: tokio::sync::Mutex<Option<(String, u64)>>,
}

impl Fcm {
    /// `service_account` is the JSON file Firebase gives for a service account.
    pub fn new(service_account: &str) -> Result<Self, String> {
        let account: Value = serde_json::from_str(service_account).map_err(|_| "the service account file is not JSON".to_owned())?;
        let field = |name: &str| account[name].as_str().map(str::to_owned).ok_or(format!("the service account file has no {name}"));
        let key = RsaKeyPair::from_pkcs8(&pem_to_der(&field("private_key")?)?)
            .map_err(|_| "the service account's key is not an RSA private key".to_owned())?;
        Ok(Self {
            key,
            client_email: field("client_email")?,
            token_url: field("token_uri").unwrap_or_else(|_| "https://oauth2.googleapis.com/token".to_owned()),
            send_url: format!("https://fcm.googleapis.com/v1/projects/{}/messages:send", field("project_id")?),
            token: tokio::sync::Mutex::new(None),
        })
    }

    /// Points both of Google's addresses somewhere else. For tests.
    pub fn at(mut self, token_url: &str, send_url: &str) -> Self {
        self.token_url = token_url.to_owned();
        self.send_url = send_url.to_owned();
        self
    }

    /// Trades a signed statement for a short-lived access token, and keeps it while it lasts.
    async fn token(&self, client: &reqwest::Client) -> Result<String, String> {
        let mut cached = self.token.lock().await;
        if let Some((token, _)) = cached.as_ref().filter(|(_, expires)| now() + 60 < *expires) {
            return Ok(token.clone());
        }
        let issued = now();
        let claims = json!({
            "iss": self.client_email,
            "scope": "https://www.googleapis.com/auth/firebase.messaging",
            "aud": self.token_url,
            "iat": issued,
            "exp": issued + 3600,
        });
        let assertion = jwt(json!({"alg": "RS256", "typ": "JWT"}), claims, |message| {
            let mut signature = vec![0u8; self.key.public().modulus_len()];
            self.key.sign(&RSA_PKCS1_SHA256, &SystemRandom::new(), message, &mut signature).map_err(|_| "signing failed".to_owned())?;
            Ok(signature)
        })?;
        let response = client
            .post(&self.token_url)
            .header("content-type", "application/x-www-form-urlencoded")
            .body(format!("grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Ajwt-bearer&assertion={assertion}"))
            .send()
            .await
            .map_err(|error| format!("Google's token service could not be reached: {error}"))?;
        if !response.status().is_success() {
            return Err(format!("Google's token service answered {}", response.status().as_u16()));
        }
        let answer: Value = response.json().await.map_err(|_| "Google's token service did not answer with JSON".to_owned())?;
        let token = answer["access_token"].as_str().ok_or("Google's token service gave no token")?.to_owned();
        *cached = Some((token.clone(), issued + answer["expires_in"].as_u64().unwrap_or(3600)));
        Ok(token)
    }

    async fn send(&self, client: &reqwest::Client, target: &PushTarget) -> Result<(), String> {
        // A data message: the app wakes and posts its own notification, in its own words.
        let body = json!({"message": {
            "token": target.device_token,
            "android": {"priority": "HIGH", "ttl": format!("{PUSH_LIFETIME_SECONDS}s")},
            "data": {"farloop": "sign-in"},
        }});
        let response = client
            .post(&self.send_url)
            .bearer_auth(self.token(client).await?)
            .json(&body)
            .send()
            .await
            .map_err(|error| format!("Google's push service could not be reached: {error}"))?;
        if response.status().is_success() { Ok(()) } else { Err(format!("Google's push service answered {}", response.status().as_u16())) }
    }
}

/// Told the platform and how a push went.
type Report = dyn Fn(&str, Result<(), String>) + Send + Sync;

struct Services {
    apns: Option<Apns>,
    fcm: Option<Fcm>,
    client: reqwest::Client,
}

/// Sends pushes through whichever services are set up. A push for a service that is not
/// set up is dropped: the phone still gets its request when the app is opened by hand.
#[derive(Clone)]
pub struct HttpPusher {
    services: Arc<Services>,
    /// Told how each push went. The relay's `main` logs it; tests read it.
    report: Arc<Report>,
}

impl HttpPusher {
    pub fn new(apns: Option<Apns>, fcm: Option<Fcm>, report: impl Fn(&str, Result<(), String>) + Send + Sync + 'static) -> Self {
        // The TLS library needs its crypto backend chosen once per process.
        let _ = rustls::crypto::ring::default_provider().install_default();
        let client = reqwest::Client::builder().timeout(Duration::from_secs(15)).build().expect("an HTTP client can be built");
        Self { services: Arc::new(Services { apns, fcm, client }), report: Arc::new(report) }
    }

    /// Which services are set up, for the startup line.
    pub fn describe(&self) -> &'static str {
        match (&self.services.apns, &self.services.fcm) {
            (Some(_), Some(_)) => "push through Apple and Google",
            (Some(_), None) => "push through Apple only",
            (None, Some(_)) => "push through Google only",
            (None, None) => "no push service set up",
        }
    }
}

impl Pusher for HttpPusher {
    fn push(&self, target: &PushTarget) {
        let (services, report, target) = (self.services.clone(), self.report.clone(), target.clone());
        tokio::spawn(async move {
            let sent = match (target.platform.as_str(), &services.apns, &services.fcm) {
                ("apns", Some(apns), _) => apns.send(&services.client, &target).await,
                ("fcm", _, Some(fcm)) => fcm.send(&services.client, &target).await,
                _ => return,
            };
            report(&target.platform, sent);
        });
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex as StdMutex;

    use axum::Router;
    use axum::body::Bytes;
    use axum::extract::{Path, State};
    use axum::http::HeaderMap;
    use axum::routing::post;
    use ring::signature::{ECDSA_P256_SHA256_FIXED, KeyPair, RSA_PKCS1_2048_8192_SHA256, UnparsedPublicKey};
    use tokio::net::TcpListener;
    use tokio::sync::mpsc;

    use super::*;

    const RSA_KEY: &str = include_str!("../tests/fixtures/test-only-rsa-key.pem");

    /// What a stand-in for Apple or Google received.
    #[derive(Debug, Clone)]
    struct Got {
        path: String,
        headers: HeaderMap,
        body: String,
    }

    type Seen = Arc<StdMutex<Vec<Got>>>;

    async fn record(
        State(seen): State<Seen>,
        path: Option<Path<String>>,
        uri: axum::http::Uri,
        headers: HeaderMap,
        body: Bytes,
    ) -> axum::Json<Value> {
        let _ = path;
        seen.lock().unwrap().push(Got { path: uri.path().to_owned(), headers, body: String::from_utf8_lossy(&body).into_owned() });
        axum::Json(json!({"access_token": "ACCESS-TOKEN", "expires_in": 3599}))
    }

    /// A local server that records what it is sent. Returns its address.
    async fn stand_in() -> (String, Seen) {
        let seen: Seen = Arc::default();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let router = Router::new().route("/{*path}", post(record)).with_state(seen.clone());
        tokio::spawn(async move { axum::serve(listener, router).await });
        (address, seen)
    }

    fn pem(label: &str, der: &[u8]) -> String {
        format!("-----BEGIN {label}-----\n{}\n-----END {label}-----\n", STANDARD.encode(der))
    }

    fn jwt_parts(token: &str) -> (Value, Value, Vec<u8>, String) {
        let parts: Vec<&str> = token.split('.').collect();
        assert_eq!(parts.len(), 3);
        let decode = |part: &str| URL_SAFE_NO_PAD.decode(part).unwrap();
        (
            serde_json::from_slice(&decode(parts[0])).unwrap(),
            serde_json::from_slice(&decode(parts[1])).unwrap(),
            decode(parts[2]),
            format!("{}.{}", parts[0], parts[1]),
        )
    }

    type Reports = mpsc::UnboundedReceiver<(String, Result<(), String>)>;

    fn pusher(apns: Option<Apns>, fcm: Option<Fcm>) -> (HttpPusher, Reports) {
        let (reports, reported) = mpsc::unbounded_channel();
        let pusher = HttpPusher::new(apns, fcm, move |platform, result| {
            let _ = reports.send((platform.to_owned(), result));
        });
        (pusher, reported)
    }

    #[tokio::test]
    async fn an_apple_push_is_signed_and_says_nothing_about_the_login() {
        let (address, seen) = stand_in().await;
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &SystemRandom::new()).unwrap();
        let public =
            EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8.as_ref(), &SystemRandom::new()).unwrap().public_key().as_ref().to_vec();
        let apns = Apns::new(&pem("PRIVATE KEY", pkcs8.as_ref()), "KEYID12345", "TEAMID6789", "dev.farloop.ios")
            .unwrap()
            .at(&format!("{address}/production"), &format!("{address}/sandbox"));
        let (pusher, mut reported) = pusher(Some(apns), None);

        pusher.push(&PushTarget { platform: "apns".into(), device_token: "abc123".into(), sandbox: true });
        assert_eq!(reported.recv().await, Some(("apns".to_owned(), Ok(()))));
        pusher.push(&PushTarget { platform: "apns".into(), device_token: "def456".into(), sandbox: false });
        assert_eq!(reported.recv().await, Some(("apns".to_owned(), Ok(()))));

        let got = seen.lock().unwrap().clone();
        assert_eq!(got[0].path, "/sandbox/3/device/abc123");
        assert_eq!(got[1].path, "/production/3/device/def456");
        let header = |name: &str| got[0].headers.get(name).and_then(|value| value.to_str().ok()).unwrap_or_default().to_owned();
        assert_eq!(
            (header("apns-topic").as_str(), header("apns-push-type").as_str(), header("apns-priority").as_str()),
            ("dev.farloop.ios", "alert", "10")
        );

        let token = header("authorization").strip_prefix("Bearer ").unwrap().to_owned();
        let (jwt_header, claims, signature, signed) = jwt_parts(&token);
        assert_eq!(jwt_header, json!({"alg": "ES256", "kid": "KEYID12345"}));
        assert_eq!(claims["iss"], "TEAMID6789");
        assert!(now().abs_diff(claims["iat"].as_u64().unwrap()) < 5);
        UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, &public).verify(signed.as_bytes(), &signature).expect("the token is signed by the key");
        // The same token serves the next push.
        assert_eq!(got[1].headers.get("authorization"), got[0].headers.get("authorization"));

        // The notification is the same fixed words for every login.
        let body: Value = serde_json::from_str(&got[0].body).unwrap();
        assert_eq!(body, json!({"aps": {"alert": {"title": TITLE, "body": BODY}, "sound": "default", "interruption-level": "time-sensitive"}}));
    }

    #[tokio::test]
    async fn a_google_push_trades_a_signed_statement_for_a_token_first() {
        let (address, seen) = stand_in().await;
        let account =
            json!({"client_email": "relay@farloop.iam.gserviceaccount.com", "private_key": RSA_KEY, "project_id": "farloop", "token_uri": "ignored"})
                .to_string();
        let fcm = Fcm::new(&account).unwrap().at(&format!("{address}/token"), &format!("{address}/send"));
        let public = RsaKeyPair::from_pkcs8(&pem_to_der(RSA_KEY).unwrap()).unwrap().public().as_ref().to_vec();
        let (pusher, mut reported) = pusher(None, Some(fcm));

        pusher.push(&PushTarget { platform: "fcm".into(), device_token: "device-token-1".into(), sandbox: false });
        assert_eq!(reported.recv().await, Some(("fcm".to_owned(), Ok(()))));
        pusher.push(&PushTarget { platform: "fcm".into(), device_token: "device-token-2".into(), sandbox: false });
        assert_eq!(reported.recv().await, Some(("fcm".to_owned(), Ok(()))));

        let got = seen.lock().unwrap().clone();
        assert_eq!(
            got.iter().map(|request| request.path.as_str()).collect::<Vec<_>>(),
            vec!["/token", "/send", "/send"],
            "the token is fetched once"
        );
        let assertion = got[0].body.split("assertion=").nth(1).unwrap();
        assert!(got[0].body.starts_with("grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Ajwt-bearer&"));
        let (jwt_header, claims, signature, signed) = jwt_parts(assertion);
        assert_eq!(jwt_header["alg"], "RS256");
        assert_eq!(claims["iss"], "relay@farloop.iam.gserviceaccount.com");
        assert_eq!(claims["scope"], "https://www.googleapis.com/auth/firebase.messaging");
        assert_eq!(claims["exp"].as_u64().unwrap() - claims["iat"].as_u64().unwrap(), 3600);
        UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, &public)
            .verify(signed.as_bytes(), &signature)
            .expect("the statement is signed by the key");

        assert_eq!(got[1].headers.get("authorization").unwrap(), "Bearer ACCESS-TOKEN");
        let body: Value = serde_json::from_str(&got[1].body).unwrap();
        assert_eq!(
            body,
            json!({"message": {"token": "device-token-1", "android": {"priority": "HIGH", "ttl": "600s"}, "data": {"farloop": "sign-in"}}})
        );
    }

    #[tokio::test]
    async fn a_push_for_a_service_that_is_not_set_up_goes_nowhere() {
        let (address, seen) = stand_in().await;
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &SystemRandom::new()).unwrap();
        let apns = Apns::new(&pem("PRIVATE KEY", pkcs8.as_ref()), "K", "T", "dev.farloop.ios").unwrap().at(&address, &address);
        let (pusher, mut reported) = pusher(Some(apns), None);
        assert_eq!(pusher.describe(), "push through Apple only");

        pusher.push(&PushTarget { platform: "fcm".into(), device_token: "x".into(), sandbox: false });
        pusher.push(&PushTarget { platform: "pigeon".into(), device_token: "x".into(), sandbox: false });
        pusher.push(&PushTarget { platform: "apns".into(), device_token: "last".into(), sandbox: false });
        assert_eq!(reported.recv().await, Some(("apns".to_owned(), Ok(()))));
        assert_eq!(seen.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_refusal_from_the_service_is_reported() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let router = Router::new().route("/{*path}", post(|| async { (axum::http::StatusCode::GONE, "{\"reason\":\"Unregistered\"}") }));
        tokio::spawn(async move { axum::serve(listener, router).await });
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &SystemRandom::new()).unwrap();
        let apns = Apns::new(&pem("PRIVATE KEY", pkcs8.as_ref()), "K", "T", "dev.farloop.ios").unwrap().at(&address, &address);
        let (pusher, mut reported) = pusher(Some(apns), None);

        pusher.push(&PushTarget { platform: "apns".into(), device_token: "gone".into(), sandbox: false });
        assert_eq!(reported.recv().await, Some(("apns".to_owned(), Err("Apple's push service answered 410".to_owned()))));
    }

    #[test]
    fn bad_keys_are_refused_at_startup() {
        assert!(Apns::new("not a key", "K", "T", "topic").is_err());
        assert!(Apns::new(RSA_KEY, "K", "T", "topic").is_err(), "an RSA key is not an Apple push key");
        assert!(Fcm::new("not json").is_err());
        assert!(Fcm::new("{}").is_err());
        assert!(Fcm::new(&json!({"client_email": "a", "private_key": "junk", "project_id": "p"}).to_string()).is_err());
    }
}
