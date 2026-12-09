//! Whatever arrives from outside (a URL a program asks to open, a callback from a phone, a
//! scanned code, a frame from a relay, a command's output) is read without panicking, and
//! a damaged login is never taken for a good one.
//!
//! This is not a proof. It feeds each reader many thousands of made-up and damaged inputs,
//! the same ones on every run.

use farloop_core::{DeviceCode, Identity, LoginRequest, PairingOffer, PhoneEngine, ScannedOffer, SetupKey, check_callback, peek, unhex_bytes};

/// A small generator of repeatable noise (xorshift), so a failure can be run again.
struct Noise(u64);

impl Noise {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, limit: usize) -> usize {
        (self.next() % limit as u64) as usize
    }

    /// Text made of the pieces URLs and codes are made of, in no sensible order.
    fn text(&mut self) -> String {
        const PIECES: &[&str] = &[
            "https://",
            "http://",
            "farloop:pair?",
            "flkey1_",
            "AAAA",
            "-_",
            "localhost",
            "127.0.0.1",
            "[::1]",
            ":",
            "/",
            "?",
            "&",
            "=",
            "#",
            "%",
            "%2F",
            "%3A",
            "%00",
            "%zz",
            "redirect_uri",
            "state",
            "code",
            "response_type",
            "response_mode",
            "form_post",
            "error",
            "v=1",
            "k=",
            "s=",
            "r=",
            "n=",
            "h=1",
            "wss://",
            "@",
            "..",
            "\\",
            " ",
            "\n",
            "\t",
            "é",
            "🙂",
            "A",
            "z",
            "0",
            "9",
            "-",
            "_",
            ".",
            "id.example",
            "8080",
            "65536",
            "0",
            "ABCD-1234",
            "enter",
            "one-time",
            "device",
            "https://github.com/login/device",
        ];
        (0..self.below(24)).map(|_| PIECES[self.below(PIECES.len())]).collect()
    }

    /// The text with a few characters removed, repeated or replaced.
    fn damaged(&mut self, text: &str) -> String {
        let mut characters: Vec<char> = text.chars().collect();
        for _ in 0..1 + self.below(3) {
            if characters.is_empty() {
                break;
            }
            let at = self.below(characters.len());
            match self.below(3) {
                0 => drop(characters.remove(at)),
                1 => characters.insert(at, characters[at]),
                _ => characters[at] = ['%', '&', '=', '/', ':', '?', '#', 'x', '0', ' '][self.below(10)],
            }
        }
        characters.into_iter().collect()
    }

    fn bytes(&mut self, limit: usize) -> Vec<u8> {
        (0..self.below(limit)).map(|_| self.next() as u8).collect()
    }
}

const AUTHORIZE: &str = "https://id.example/authorize?client_id=x&response_type=code&redirect_uri=http%3A%2F%2F127.0.0.1%3A49152%2Fcb&state=S-123";
const CALLBACK: &str = "http://127.0.0.1:49152/cb?code=THE-CODE&state=S-123";

#[test]
fn made_up_urls_are_read_without_a_panic() {
    let mut noise = Noise(0x9E37_79B9_7F4A_7C15);
    let login = LoginRequest::parse(AUTHORIZE).unwrap();
    for _ in 0..20_000 {
        let text = noise.text();
        let _ = LoginRequest::parse(&text);
        let _ = check_callback(&login.redirect, "S-123", &text);
        let _ = ScannedOffer::parse(&text);
        let _ = SetupKey::parse(&text);
        assert!(SetupKey::parse(&format!("flkey1_{text}")).is_err());
        let _ = DeviceCode::find(&text);
        let _ = DeviceCode::read(&text, &noise.text());
    }
}

#[test]
fn a_damaged_callback_is_never_replayed_as_another_address() {
    let mut noise = Noise(0x2545_F491_4F6C_DD1D);
    let login = LoginRequest::parse(AUTHORIZE).unwrap();
    for _ in 0..20_000 {
        let damaged = noise.damaged(CALLBACK);
        if let Ok(replay) = check_callback(&login.redirect, "S-123", &damaged) {
            // Whatever is accepted still goes to the login's own port and path, with its state.
            assert!(damaged.starts_with("http://127.0.0.1:49152/cb?"), "{damaged}");
            assert!(damaged.contains("state=S-123"), "{damaged}");
            let _ = replay;
        }
    }
}

#[test]
fn a_damaged_login_keeps_its_redirect_on_this_machine() {
    let mut noise = Noise(0xD1B5_4A32_D192_ED03);
    for _ in 0..20_000 {
        let damaged = noise.damaged(AUTHORIZE);
        if let Ok(login) = LoginRequest::parse(&damaged) {
            assert!(damaged.starts_with("https://"), "{damaged}");
            assert!(login.redirect.port >= 1024, "{damaged}");
            assert!(
                ["http://127.0.0.1:", "http://localhost:", "http://[::1]:"].iter().any(|prefix| login.redirect.origin().starts_with(prefix)),
                "{damaged}"
            );
        }
    }
}

#[test]
fn noise_from_a_relay_changes_nothing_on_the_phone() {
    let mut noise = Noise(0x94D0_49BB_1331_11EB);
    let computer = Identity::generate();
    let offer = PairingOffer::generate();
    const RELAY: &str = "wss://relay.example/v1";
    let mut phone = PhoneEngine::new(None);
    phone.begin_pairing(&offer.code(RELAY, &computer, "Mac"), "Phone").unwrap();
    let mailbox = offer.outbox().id;
    for round in 0..5_000u64 {
        let data: String = noise.bytes(300).iter().map(|byte| format!("{byte:02x}")).collect();
        let frame = match round % 4 {
            0 => format!(r#"{{"event":"message","mailbox":"{mailbox}","seq":{round},"data":"{data}"}}"#),
            1 => format!(r#"{{"event":"message","mailbox":"{data}","seq":{round},"data":"{data}"}}"#),
            2 => noise.text(),
            _ => String::from_utf8_lossy(&noise.bytes(200)).into_owned(),
        };
        let _ = phone.received(RELAY, &frame);
        let _ = phone.take_outgoing();
        let _ = peek(&noise.bytes(64));
        let _ = unhex_bytes(&noise.text());
    }
    assert!(phone.computers().is_empty(), "noise must not pair the phone with anything");
}
