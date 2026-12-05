use russh::keys::ssh_key::{HashAlg, PublicKey};

#[derive(Debug, PartialEq)]
pub enum KeyCheck {
    /// No key was pinned yet, so the offered key is trusted on first use
    Unknown,
    Match,
    Changed,
}

/// Compares the host key a guest offers against the key pinned in the
/// instance config. Only the key data counts, the comment may differ.
#[derive(Default)]
pub struct HostKeyChecker;

impl HostKeyChecker {
    pub fn new() -> Self {
        Self
    }

    pub fn check_key(&self, pinned: Option<&PublicKey>, offered: &PublicKey) -> KeyCheck {
        match pinned {
            None => KeyCheck::Unknown,
            Some(pinned) if pinned.key_data() == offered.key_data() => KeyCheck::Match,
            Some(_) => KeyCheck::Changed,
        }
    }

    /// Formats a key the way OpenSSH shows it.
    pub fn get_fingerprint(&self, key: &PublicKey) -> String {
        key.fingerprint(HashAlg::Sha256).to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ssh::TestKeys;

    #[test]
    fn test_check_key_without_pinned_key_is_unknown() {
        let check = HostKeyChecker::new().check_key(None, &TestKeys::build_public_key(1));
        assert_eq!(check, KeyCheck::Unknown);
    }

    #[test]
    fn test_check_key_with_same_key_and_other_comment_matches() {
        let pinned = TestKeys::build_public_key(1);
        let mut offered = TestKeys::build_public_key(1);
        offered.set_comment("root@guest");

        let check = HostKeyChecker::new().check_key(Some(&pinned), &offered);
        assert_eq!(check, KeyCheck::Match);
    }

    #[test]
    fn test_check_key_with_other_key_has_changed() {
        let pinned = TestKeys::build_public_key(1);
        let offered = TestKeys::build_public_key(2);

        let check = HostKeyChecker::new().check_key(Some(&pinned), &offered);
        assert_eq!(check, KeyCheck::Changed);
    }
}
