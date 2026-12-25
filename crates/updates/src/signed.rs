//! The signature of `update.json`, which makes the packages for Windows and
//! Linux genuine. They have no certificate, unlike the app for macOS.
//!
//! The list names the checksum of each package, so the signature of the list
//! is enough. Its private key is only in the workflow for releases, and
//! `cargo xtask update-key` makes both.

use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};

use crate::{Release, Result};

/// The public key as hexadecimal digits. Without one, no update installs itself.
pub const KEY: &str = include_str!("../../../assets/update-key.txt");
/// What follows the address of the list.
pub const END: &str = ".sig";

pub fn has_key() -> bool {
    !KEY.trim().is_empty()
}

/// Reads the list only if the owner of `key` has signed it.
pub fn read(text: &str, signature: &str, key: &str) -> Result<Release> {
    let is_genuine = bytes(key).zip(bytes(signature)).is_some_and(|(key, sign)| {
        let key = UnparsedPublicKey::new(&ED25519, key);
        key.verify(text.as_bytes(), &sign).is_ok()
    });
    if !is_genuine {
        return Err("The signature of the new version is not valid, so it was refused".into());
    }
    Release::read(text)
}

fn bytes(digits: &str) -> Option<Vec<u8>> {
    let digits = digits.trim().as_bytes();
    let pairs = digits.chunks(2).map(|pair| {
        let pair = std::str::from_utf8(pair).ok().filter(|p| p.len() == 2)?;
        u8::from_str_radix(pair, 16).ok()
    });
    pairs.collect()
}

#[cfg(test)]
mod tests {
    use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair as _};

    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    #[test]
    fn refuses_a_list_that_somebody_else_wrote() {
        let list = r#"{"version":"9.0.0","notes":"https://example.com","packages":{}}"#;
        let (own, other) = (
            Ed25519KeyPair::generate().unwrap(),
            Ed25519KeyPair::generate().unwrap(),
        );
        let key = hex(own.public_key().as_ref());
        let sign = |pair: &Ed25519KeyPair| hex(pair.sign(list.as_bytes()).as_ref());
        assert_eq!(read(list, &sign(&own), &key).unwrap().version, "9.0.0");
        assert!(read(list, &format!("{}\n", sign(&own)), &format!("{key}\n")).is_ok());

        let changed = list.replace("9.0.0", "9.0.1");
        assert!(read(&changed, &sign(&own), &key).is_err());
        assert!(read(list, &sign(&other), &key).is_err());
        for wrong in ["", "zz", "a", "é"] {
            assert!(read(list, wrong, &key).is_err());
            assert!(read(list, &sign(&own), wrong).is_err(), "no key: {wrong}");
        }
    }
}
