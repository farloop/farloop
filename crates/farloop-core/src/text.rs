//! Strict text handling shared by the two rules.
//!
//! Farloop does not use a general URL parser. Browsers rewrite URLs as they parse them
//! (tabs and newlines vanish, `\` becomes `/`, `0x7f.1` becomes `127.0.0.1`), and a rule
//! that reads a URL differently from the browser that later opens it is a hole. So only
//! URLs already in the plain form every parser agrees on are accepted.

/// Longer URLs are refused. Real authorize URLs are one to two kilobytes.
pub const MAX_URL_LEN: usize = 8 * 1024;

/// True when every byte is printable ASCII and none is a character that browsers strip,
/// rewrite or percent-encode on their own.
pub(crate) fn is_plain(text: &str) -> bool {
    text.bytes().all(|byte| matches!(byte, 0x21..=0x7e) && !matches!(byte, b'\\' | b'"' | b'<' | b'>' | b'`'))
}

/// Decodes one `application/x-www-form-urlencoded` name or value. A `%` must be followed
/// by two hex digits and the result must be UTF-8; otherwise there is no answer.
pub(crate) fn form_decode(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => decoded.push(b' '),
            b'%' => {
                let high = hex_value(*bytes.get(index + 1)?)?;
                let low = hex_value(*bytes.get(index + 2)?)?;
                decoded.push(high << 4 | low);
                index += 2;
            }
            byte => decoded.push(byte),
        }
        index += 1;
    }
    String::from_utf8(decoded).ok()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Splits a query string into decoded pairs. Empty segments (`a=1&&b=2`) are skipped, as
/// servers skip them. `None` means some name or value was not validly encoded.
pub(crate) fn query_pairs(query: &str) -> Option<Vec<(String, String)>> {
    query
        .split('&')
        .filter(|segment| !segment.is_empty())
        .map(|segment| {
            let (name, value) = segment.split_once('=').unwrap_or((segment, ""));
            Some((form_decode(name)?, form_decode(value)?))
        })
        .collect()
}

/// The values a parameter has in a decoded query, in order.
pub(crate) fn values<'a>(pairs: &'a [(String, String)], name: &str) -> Vec<&'a str> {
    pairs.iter().filter(|(key, _)| key == name).map(|(_, value)| value.as_str()).collect()
}

/// A decimal port with no sign, no leading zero and nothing else: what every parser reads
/// the same way.
pub(crate) fn parse_port(text: &str) -> Option<u16> {
    if text.is_empty() || text.len() > 5 || text.starts_with('0') || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_form_encoding() {
        assert_eq!(form_decode("a%3Ab+c").as_deref(), Some("a:b c"));
        assert_eq!(form_decode("%e2%82%ac").as_deref(), Some("€"));
        assert_eq!(form_decode(""), Some(String::new()));
    }

    #[test]
    fn refuses_broken_encoding() {
        for raw in ["%", "%4", "%zz", "abc%2", "%ff", "%c3%28"] {
            assert_eq!(form_decode(raw), None, "{raw}");
        }
    }

    #[test]
    fn ports_are_plain_decimal() {
        assert_eq!(parse_port("8085"), Some(8085));
        assert_eq!(parse_port("65535"), Some(65535));
        for text in ["", "0", "080", "65536", "+80", " 80", "80 ", "8_0", "0x50", "１２３"] {
            assert_eq!(parse_port(text), None, "{text:?}");
        }
    }

    #[test]
    fn plain_excludes_what_browsers_rewrite() {
        assert!(is_plain("https://a.example/x?y=%20&z=~!*'()"));
        for text in ["a b", "a\tb", "a\nb", "a\\b", "a\"b", "a<b", "é", "a\u{0}b", "a\u{7f}"] {
            assert!(!is_plain(text), "{text:?}");
        }
    }
}
