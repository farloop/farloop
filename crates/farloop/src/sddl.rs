//! Who may open what Farloop makes on Windows, in the words Windows reads.
//!
//! Windows takes an access rule as a short text, a security descriptor string. Each one
//! here names a single account, the one Farloop runs as, and nobody else: no group, no
//! "Everyone", and nothing passed down from the folder above. They are plain functions so
//! that the exact text is tested on every system, not only where it is used.
//!
//! - `O:` names the owner. A program can only name its own account there, so an object
//!   owned by this account was made by this account.
//! - `D:P` starts the list of who gets in, and `P` refuses whatever the parent would add.
//! - `(A;;GA;;;sid)` lets that one account do everything. `OICI` hands the same rule to
//!   the files and folders made inside a folder.

/// True for an account's identifier in its text form, such as
/// `S-1-5-21-1004336348-1177238915-682003330-1001`. Nothing else is ever put in a rule.
pub fn is_sid(text: &str) -> bool {
    let number = |part: &&str| !part.is_empty() && part.len() <= 15 && part.bytes().all(|byte| byte.is_ascii_digit());
    let mut parts = text.split('-');
    let starts_right = parts.next() == Some("S") && parts.next() == Some("1");
    let numbers: Vec<&str> = parts.collect();
    starts_right && (2..=16).contains(&numbers.len()) && numbers.iter().all(number)
}

/// The daemon's pipe: owned by this account and open to it alone.
pub fn pipe(sid: &str) -> Option<String> {
    is_sid(sid).then(|| format!("O:{sid}D:P(A;;GA;;;{sid})"))
}

/// Farloop's folder: owned by this account and open to it alone, and so is everything
/// made inside it later.
pub fn directory(sid: &str) -> Option<String> {
    is_sid(sid).then(|| format!("O:{sid}D:P(A;OICI;FA;;;{sid})"))
}

/// One file, such as the key or the pairing: open to this account alone, whatever the
/// folder around it says.
pub fn file(sid: &str) -> Option<String> {
    is_sid(sid).then(|| format!("D:P(A;;FA;;;{sid})"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SID: &str = "S-1-5-21-1004336348-1177238915-682003330-1001";

    #[test]
    fn each_rule_names_one_account_and_nothing_else() {
        assert_eq!(pipe(SID).unwrap(), format!("O:{SID}D:P(A;;GA;;;{SID})"));
        assert_eq!(directory(SID).unwrap(), format!("O:{SID}D:P(A;OICI;FA;;;{SID})"));
        assert_eq!(file(SID).unwrap(), format!("D:P(A;;FA;;;{SID})"));
        for rule in [pipe(SID).unwrap(), directory(SID).unwrap(), file(SID).unwrap()] {
            // One entry that allows, none that names a group, and nothing inherited.
            assert_eq!(rule.matches("(A;").count(), 1, "{rule}");
            assert_eq!(rule.matches('(').count(), 1, "{rule}");
            assert!(rule.contains("D:P("), "{rule}");
            for anyone_else in ["WD", "BU", "AU", "BA", "SY", "AN", "IU", "NU", "AC"] {
                assert!(!rule.replace(SID, "").contains(anyone_else), "{rule} names {anyone_else}");
            }
        }
    }

    #[test]
    fn only_an_account_identifier_goes_into_a_rule() {
        for good in [SID, "S-1-5-18", "S-1-12-1-1234567890-1234567890-1234567890-1234567890"] {
            assert!(is_sid(good), "{good}");
        }
        for bad in [
            "",
            "S-1",
            "S-1-5",
            "s-1-5-18",
            "S-2-5-18",
            "S-1-5-18-",
            "S-1--18",
            "S-1-5-18)(A;;GA;;;WD",
            "S-1-5-18;",
            "S-1-5-1x",
            "WD",
            "Everyone",
            " S-1-5-18",
            "S-1-5-99999999999999999999",
        ] {
            assert!(!is_sid(bad), "{bad}");
            assert_eq!(pipe(bad), None);
            assert_eq!(directory(bad), None);
            assert_eq!(file(bad), None);
        }
    }
}
