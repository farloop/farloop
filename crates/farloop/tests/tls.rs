//! The relay link over TLS. Needs the internet, so it only runs when asked:
//! `cargo test -p farloop --test tls -- --ignored`.

use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;

/// The deployed relay is reached at a `wss://` address. This checks that the TLS setup
/// this build ships with can complete a handshake and exchange a frame.
#[tokio::test]
#[ignore = "needs the internet"]
async fn a_wss_address_can_be_reached() {
    // Starting a link is what selects the TLS backend, as in the daemon.
    let _link = farloop::relay_link::RelayLink::start("wss://ws.postman-echo.com/raw".into());
    let (mut socket, _) = tokio::time::timeout(Duration::from_secs(15), connect_async("wss://ws.postman-echo.com/raw"))
        .await
        .expect("connected within fifteen seconds")
        .expect("the TLS handshake and the upgrade succeed");
    socket.send(Message::Text("ping".into())).await.unwrap();
    let echoed = tokio::time::timeout(Duration::from_secs(10), socket.next()).await.unwrap().unwrap().unwrap();
    assert_eq!(echoed, Message::Text("ping".into()));
}
