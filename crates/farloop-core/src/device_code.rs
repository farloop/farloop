//! Device-code logins: the CLI prints a short code and a web address, then waits.
//!
//! There is no callback to carry, so nothing is replayed. Farloop only gets the code and
//! the address to the phone. The code is found in the output of a command that
//! `farloop run` started; this module does the finding and the checking.

use std::fmt;

use crate::login::sign_in_host;
use crate::text::is_plain;

/// A code to type and the page to type it on.
#[derive(Clone, PartialEq, Eq)]
pub struct DeviceCode {
    pub verification_url: String,
    /// Host of the page, for showing to the person.
    pub host: String,
    pub user_code: String,
}

impl fmt::Debug for DeviceCode {
    /// The code is left out: whoever enters it signs the waiting CLI in.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DeviceCode({})", self.host)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotADeviceCode {
    /// Not a plain `https` address on a domain name.
    Address,
    /// Not a short code of capital letters, digits and dashes.
    Code,
}

impl fmt::Display for NotADeviceCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            NotADeviceCode::Address => "the address is not a plain https address",
            NotADeviceCode::Code => "the code is not a short code of capital letters and digits",
        })
    }
}

fn is_code(text: &str) -> bool {
    let plain = text.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'-');
    let letters_or_digits = text.bytes().filter(|b| *b != b'-').count();
    plain && (6..=12).contains(&letters_or_digits) && text.len() <= 14 && !text.starts_with('-') && !text.ends_with('-') && !text.contains("--")
}

impl DeviceCode {
    /// Checks an address and a code, as the computer does before sending them and as the
    /// phone does again before showing them. The phone opens nothing but a plain `https`
    /// page on a domain name.
    pub fn read(verification_url: &str, user_code: &str) -> Result<Self, NotADeviceCode> {
        if verification_url.len() > 512 || !is_plain(verification_url) || verification_url.contains('#') {
            return Err(NotADeviceCode::Address);
        }
        let rest = verification_url.strip_prefix("https://").ok_or(NotADeviceCode::Address)?;
        let authority = &rest[..rest.find(['/', '?']).unwrap_or(rest.len())];
        let host = sign_in_host(authority).ok_or(NotADeviceCode::Address)?;
        if !is_code(user_code) {
            return Err(NotADeviceCode::Code);
        }
        Ok(Self { verification_url: verification_url.to_owned(), host, user_code: user_code.to_owned() })
    }

    /// Looks for a device-code prompt in what a command printed. It needs four things
    /// close together: the word "code", a word that says what to do with it ("enter",
    /// "copy", "one-time"…), a code, and an `https` address. Anything less is not a
    /// prompt, and a miss only means the person reads the terminal as before.
    pub fn find(output: &str) -> Option<Self> {
        let clean = strip_escapes(output);
        let lines: Vec<&str> = clean.lines().collect();
        for (index, line) in lines.iter().enumerate() {
            let lower = line.to_ascii_lowercase();
            if !lower.contains("code") {
                continue;
            }
            // The code is on the line that says "code"; the address may be a line or two away.
            let Some(code) = code_in(line) else { continue };
            let nearby = &lines[index.saturating_sub(2)..(index + 3).min(lines.len())];
            let Some((address, address_line)) = std::iter::once(line).chain(nearby).find_map(|candidate| Some((address_in(candidate)?, candidate)))
            else {
                continue;
            };
            let cued = [lower, address_line.to_ascii_lowercase()].iter().any(|text| CUES.iter().any(|cue| text.contains(cue)));
            if cued && let Ok(found) = Self::read(&address, &code) {
                return Some(found);
            }
        }
        None
    }
}

/// Words that tell a prompt ("enter this code") from a report ("exit code 1").
const CUES: [&str; 8] = ["one-time", "enter", "copy", "device", "verification", "authenticate", "activate", "sign in"];

/// Removes terminal colour and cursor sequences, which CLIs wrap their prompts in.
fn strip_escapes(text: &str) -> String {
    let mut clean = String::with_capacity(text.len());
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        if character == '\u{1b}' {
            if characters.peek() == Some(&'[') {
                characters.next();
                // Parameters, then one final letter.
                while characters.next_if(|c| !c.is_ascii_alphabetic()).is_some() {}
                characters.next();
            }
        } else if character == '\r' {
            clean.push('\n');
        } else {
            clean.push(character);
        }
    }
    clean
}

/// The start and end of the first `https` address on a line.
fn address_span(line: &str) -> Option<(usize, usize)> {
    let start = line.find("https://")?;
    let end = line[start..]
        .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | ')' | ']'))
        .map_or(line.len(), |offset| start + offset);
    Some((start, end))
}

/// A code on a line that mentions one. Words inside an address do not count. A code has
/// groups of three to five characters joined by dashes, or holds a digit; a plain word in
/// capitals counts only right after the word "code".
fn code_in(line: &str) -> Option<String> {
    let mut text = line.to_owned();
    while let Some((start, end)) = address_span(&text) {
        text.replace_range(start..end, " ");
    }
    let words: Vec<&str> =
        text.split(|c: char| c.is_whitespace() || matches!(c, ':' | ',' | '"' | '\'' | '(' | ')' | '=')).filter(|w| !w.is_empty()).collect();
    for (index, word) in words.iter().enumerate() {
        let candidate = word.trim_matches(|c: char| !c.is_ascii_alphanumeric());
        if !is_code(candidate) {
            continue;
        }
        let grouped = candidate.contains('-') && candidate.split('-').all(|group| (3..=5).contains(&group.len()));
        let has_digit =
            !candidate.contains('-') && candidate.bytes().any(|b| b.is_ascii_digit()) && candidate.bytes().any(|b| b.is_ascii_uppercase());
        let follows_code = index > 0 && words[index - 1].to_ascii_lowercase().ends_with("code") && candidate.len() >= 8 && !candidate.contains('-');
        if grouped || has_digit || follows_code {
            return Some(candidate.to_owned());
        }
    }
    None
}

/// An `https` address on a line, without trailing punctuation.
fn address_in(line: &str) -> Option<String> {
    let (start, end) = address_span(line)?;
    let address = line[start..end].trim_end_matches(['.', ',', ';', ':', '!']);
    (address.len() > "https://".len()).then(|| address.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_prompts_real_clis_print() {
        let github = "! First copy your one-time code: 1A2B-3C4D\nOpen this URL to continue in your web browser: https://github.com/login/device\n";
        let found = DeviceCode::find(github).unwrap();
        assert_eq!(
            (found.user_code.as_str(), found.verification_url.as_str(), found.host.as_str()),
            ("1A2B-3C4D", "https://github.com/login/device", "github.com")
        );

        let azure =
            "To sign in, use a web browser to open the page https://microsoft.com/devicelogin and enter the code E7HKL2QZX to authenticate.\n";
        let found = DeviceCode::find(azure).unwrap();
        assert_eq!((found.user_code.as_str(), found.verification_url.as_str()), ("E7HKL2QZX", "https://microsoft.com/devicelogin"));

        let docker = "\nYour one-time device confirmation code is: ABCD-EFGH\nPress ENTER to open your browser or submit your device code here: https://login.docker.com/activate\n\nWaiting for authentication in the browser…\n";
        let found = DeviceCode::find(docker).unwrap();
        assert_eq!((found.user_code.as_str(), found.host.as_str()), ("ABCD-EFGH", "login.docker.com"));

        let coloured =
            "\u{1b}[33m!\u{1b}[0m First copy your one-time code: \u{1b}[1mWXYZ-9876\u{1b}[0m\r\nOpen this URL: https://github.com/login/device\r\n";
        assert_eq!(DeviceCode::find(coloured).unwrap().user_code, "WXYZ-9876");

        let all_letters = "Open https://microsoft.com/devicelogin and enter the code ABCDEFGHJ to authenticate.";
        assert_eq!(DeviceCode::find(all_letters).unwrap().user_code, "ABCDEFGHJ");
    }

    #[test]
    fn ordinary_output_is_not_a_prompt() {
        for output in [
            "",
            "Cloning into 'repo'...\nremote: Enumerating objects: 12, done.\n",
            "error code: E1234-5678\n",
            "See https://example.com/docs for details.\n",
            "Exit code 1. See https://example.com/TROUBLE-SHOOT\n",
            "Your code is ready at https://example.com/download\n",
            "Enter the code PLEASE at https://example.com/device\n",
            "one-time code: 1A2B-3C4D\n\n\n\nmuch later: https://github.com/login/device\n",
            "code: 1A2B-3C4D at http://github.com/login/device\n",
            "code: abcd-efgh at https://github.com/login/device\n",
            "HTTP-2 response code 200 from https://example.com/\n",
            "error code: E1234-5678, see https://example.com/help\n",
            "Build AB12-CD34 failed with code 2: https://ci.example.com/run/1\n",
            "Enter the code at https://example.com/CODE-1234\n",
        ] {
            assert_eq!(DeviceCode::find(output), None, "{output:?}");
        }
    }

    #[test]
    fn addresses_and_codes_are_checked() {
        assert!(DeviceCode::read("https://github.com/login/device", "1A2B-3C4D").is_ok());
        assert!(DeviceCode::read("https://vercel.com/oauth/device?user_code=ABCD-EFGH", "ABCD-EFGH").is_ok());
        for address in [
            "http://github.com/login/device",
            "https://user@github.com/login/device",
            "https://github.com\\@evil.example/device",
            "https://127.0.0.1/device",
            "https://localhost/device",
            "https://github.com/login/device#frag",
            "javascript:alert(1)",
            "farloop:pair?x",
            "",
        ] {
            assert_eq!(DeviceCode::read(address, "1A2B-3C4D"), Err(NotADeviceCode::Address), "{address}");
        }
        for code in ["", "abc", "1A2B", "1a2b-3c4d", "AAAA BBBB", "A1B2-C3D4-E5F6-G7H8", "-A1B2C3D", "A1B2--C3D4", "<script>", "A1B2C3\n"] {
            assert_eq!(DeviceCode::read("https://github.com/login/device", code), Err(NotADeviceCode::Code), "{code:?}");
        }
    }

    #[test]
    fn debug_output_hides_the_code() {
        let text = format!("{:?}", DeviceCode::read("https://github.com/login/device", "1A2B-3C4D").unwrap());
        assert!(!text.contains("1A2B"), "{text}");
    }
}
