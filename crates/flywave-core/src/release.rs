//! Signed releases: only what Fly Labs signed can replace the app.
use ring::signature::{UnparsedPublicKey, ED25519};

/// Public half of the release key. The private one never enters the repository.
const PUBLIC_KEY: &str = "aab6f7f51a08886ac47ba2484245dbf2f7d2a1e4fc70d180046617011564779a";

/// What gets signed. Naming the version keeps an old release from posing as new.
pub fn message(version: &str, sha256: &str) -> String {
    format!("FlyWave {version} windows-x86_64 {sha256}\n")
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn unhex(text: &str) -> Option<Vec<u8>> {
    let text = text.trim().as_bytes();
    if text.len() % 2 != 0 {
        return None;
    }
    text.chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok())
        .collect()
}

fn verify_with(key: &str, version: &str, sha256: &str, signature: &str) -> bool {
    let (Some(key), Some(signature)) = (unhex(key), unhex(signature)) else {
        return false;
    };
    UnparsedPublicKey::new(&ED25519, key)
        .verify(message(version, sha256).as_bytes(), &signature)
        .is_ok()
}

/// Whether Fly Labs signed this file as this version.
pub fn verify(version: &str, sha256: &str, signature: &str) -> bool {
    verify_with(PUBLIC_KEY, version, sha256, signature)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::{rand::SystemRandom, signature::{Ed25519KeyPair, KeyPair}};

    #[test]
    fn only_the_signed_version_and_file_pass() {
        let new = || {
            let pkcs8 = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
            Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap()
        };
        let (pair, other) = (new(), new());
        let key = hex(pair.public_key().as_ref());
        let sum = "a".repeat(64);
        let sig = hex(pair.sign(message("0.2.0", &sum).as_bytes()).as_ref());
        assert!(verify_with(&key, "0.2.0", &sum, &sig));
        assert!(verify_with(&key, "0.2.0", &sum, &format!("{sig}\n")));
        assert!(!verify_with(&key, "0.3.0", &sum, &sig));
        assert!(!verify_with(&key, "0.2.0", &"b".repeat(64), &sig));
        assert!(!verify_with(&hex(other.public_key().as_ref()), "0.2.0", &sum, &sig));
        for bad in ["", "zz", "abc", "ñ1"] {
            assert!(!verify_with(&key, "0.2.0", &sum, bad));
        }
        assert_eq!(unhex(PUBLIC_KEY).unwrap().len(), 32);
        assert!(!verify("0.2.0", &sum, &sig));
    }
}
