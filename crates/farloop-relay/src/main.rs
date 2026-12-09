//! Runs the relay. It speaks plain WebSocket and expects to sit behind something that
//! terminates TLS, as hosting platforms and reverse proxies do.
//!
//! Settings, all from the environment:
//!
//! * `FARLOOP_RELAY_ADDR`: the address to listen on (default `127.0.0.1:8787`). A bare
//!   `PORT`, as hosting platforms provide, listens on every interface at that port.
//! * `FARLOOP_RELAY_STATE`: a file to keep push registrations in across restarts.
//! * `FARLOOP_APNS_KEY_FILE`, `FARLOOP_APNS_KEY_ID`, `FARLOOP_APNS_TEAM_ID`, and
//!   optionally `FARLOOP_APNS_TOPIC` (default `dev.farloop.ios`): Apple's push service.
//! * `FARLOOP_FCM_SERVICE_ACCOUNT_FILE`: Google's push service.
//!
//! Without the push settings the relay still carries envelopes; phones then get their
//! requests when the app is opened by hand.

use std::sync::Arc;

use farloop_relay::push::{Apns, Fcm, HttpPusher};
use farloop_relay::{ENVELOPE_LIFETIME, serve_stored};
use tokio::net::TcpListener;

fn setting(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

fn apns() -> Result<Option<Apns>, String> {
    let Some(key_file) = setting("FARLOOP_APNS_KEY_FILE") else { return Ok(None) };
    let key = std::fs::read_to_string(&key_file).map_err(|error| format!("cannot read {key_file}: {error}"))?;
    let key_id = setting("FARLOOP_APNS_KEY_ID").ok_or("FARLOOP_APNS_KEY_ID is not set")?;
    let team_id = setting("FARLOOP_APNS_TEAM_ID").ok_or("FARLOOP_APNS_TEAM_ID is not set")?;
    let topic = setting("FARLOOP_APNS_TOPIC").unwrap_or_else(|| "dev.farloop.ios".to_owned());
    Apns::new(&key, &key_id, &team_id, &topic).map(Some)
}

fn fcm() -> Result<Option<Fcm>, String> {
    let Some(account_file) = setting("FARLOOP_FCM_SERVICE_ACCOUNT_FILE") else { return Ok(None) };
    let account = std::fs::read_to_string(&account_file).map_err(|error| format!("cannot read {account_file}: {error}"))?;
    Fcm::new(&account).map(Some)
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let services = apns().and_then(|apns| Ok((apns, fcm()?)));
    let (apns, fcm) = match services {
        Ok(services) => services,
        Err(problem) => {
            eprintln!("farloop-relay: {problem}");
            std::process::exit(1);
        }
    };
    // Only failures are logged, and never a device token.
    let pusher = HttpPusher::new(apns, fcm, |platform, result| {
        if let Err(problem) = result {
            eprintln!("farloop-relay: a push through {platform} failed: {problem}");
        }
    });
    let address = match (setting("FARLOOP_RELAY_ADDR"), setting("PORT")) {
        (Some(address), _) => address,
        (_, Some(port)) => format!("0.0.0.0:{port}"),
        _ => "127.0.0.1:8787".to_owned(),
    };
    let listener = TcpListener::bind(&address).await?;
    eprintln!("farloop-relay {} listening on ws://{}/v1, {}", env!("CARGO_PKG_VERSION"), listener.local_addr()?, pusher.describe());
    let state = setting("FARLOOP_RELAY_STATE").map(Into::into);
    tokio::select! {
        served = serve_stored(listener, Arc::new(pusher), ENVELOPE_LIFETIME, state) => served,
        _ = tokio::signal::ctrl_c() => Ok(()),
    }
}
