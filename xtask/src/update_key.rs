//! The key that makes updates for Windows and Linux genuine. `crates/updates`
//! checks its signature with the public half.

use std::{env, fs, io::Write as _, path::Path};

use aws_lc_rs::signature::{ED25519, Ed25519KeyPair, KeyPair as _, UnparsedPublicKey};

const PUBLIC: &str = "assets/update-key.txt";
/// The secret of the workflow for releases.
const SECRET: &str = "BLINKWRIGHT_UPDATE_KEY";

/// Makes a new key. The private half goes into `file`, never on the screen.
pub fn create(root: &Path, file: Option<&str>) -> Result<String, String> {
    let file = Path::new(file.ok_or("usage: cargo xtask update-key <new file for the secret>")?);
    let file = std::path::absolute(file).map_err(|error| error.to_string())?;
    let repository = std::path::absolute(root).map_err(|error| error.to_string())?;
    if file.starts_with(repository) {
        return Err("The secret must not lie in the repository. Name a file outside of it.".into());
    }
    let public = root.join(PUBLIC);
    if fs::read_to_string(&public).is_ok_and(|text| !text.trim().is_empty()) {
        return Err(format!(
            "{PUBLIC} has a key already. With another one, installed versions refuse all updates. \
             See docs/release.md."
        ));
    }
    let pair = Ed25519KeyPair::generate().map_err(|_| "No key could be made")?;
    let secret = pair.to_pkcs8().map_err(|_| "No key could be made")?;
    let mut options = fs::File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
        .open(&file)
        .and_then(|mut to| writeln!(to, "{}", hex(secret.as_ref())))
        .map_err(|error| format!("{}: {error}", file.display()))?;
    fs::write(&public, hex(pair.public_key().as_ref()) + "\n").map_err(|e| e.to_string())?;
    Ok(format!(
        "The secret is in {}. Keep a copy in a safe place, give it to GitHub as {SECRET}, and \
         delete the file. {PUBLIC} belongs into the repository. See docs/release.md.",
        file.display()
    ))
}

/// Writes the signature beside `update.json`.
pub fn sign(root: &Path, folder: Option<&str>) -> Result<String, String> {
    let folder = Path::new(folder.ok_or("usage: cargo xtask sign-update <folder of packages>")?);
    let secret = env::var(SECRET).unwrap_or_default();
    let public = fs::read_to_string(root.join(PUBLIC)).map_err(|error| error.to_string())?;
    let list = fs::read(folder.join("update.json")).map_err(|error| error.to_string())?;
    let signature = signature(&list, &secret, &public)?;
    let file = folder.join("update.json.sig");
    fs::write(&file, signature + "\n").map_err(|error| error.to_string())?;
    Ok(format!("{} is written", file.display()))
}

fn signature(list: &[u8], secret: &str, public: &str) -> Result<String, String> {
    let secret = bytes(secret).filter(|secret| !secret.is_empty());
    let secret = secret.ok_or(format!("{SECRET} has no key. See docs/release.md."))?;
    let pair = Ed25519KeyPair::from_pkcs8(&secret)
        .map_err(|_| format!("{SECRET} is not a key of `cargo xtask update-key`"))?;
    let signature = pair.sign(list);
    // Installed versions know only the public key of the repository.
    let public = UnparsedPublicKey::new(&ED25519, bytes(public).unwrap_or_default());
    public
        .verify(list, signature.as_ref())
        .map_err(|_| format!("{SECRET} does not belong to {PUBLIC}"))?;
    Ok(hex(signature.as_ref()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn bytes(digits: &str) -> Option<Vec<u8>> {
    let digits = digits.trim();
    let pair = |at| u8::from_str_radix(digits.get(at..at + 2)?, 16).ok();
    (0..digits.len()).step_by(2).map(pair).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn makes_a_key_once_and_signs_with_it() {
        let folder = env::temp_dir().join(format!("blinkwright-key-{}", std::process::id()));
        let root = folder.join("repository");
        fs::create_dir_all(root.join("assets")).unwrap();
        let secret = folder.join("secret");
        let inside = root.join("secret");
        assert!(create(&root, inside.to_str()).is_err(), "in the repository");
        let told = create(&root, secret.to_str()).unwrap();
        let text = fs::read_to_string(&secret).unwrap();
        assert!(!told.contains(text.trim()), "nobody sees the secret");
        let again = folder.join("again");
        assert!(create(&root, again.to_str()).is_err(), "only once");

        let public = fs::read_to_string(root.join(PUBLIC)).unwrap();
        let list = r#"{"version":"9.0.0","notes":"https://example.com","packages":{}}"#;
        let signature = signature(list.as_bytes(), &text, &public).unwrap();
        #[cfg(not(target_os = "macos"))]
        assert!(updates::signed::read(list, &signature, &public).is_ok());
        assert_eq!(signature.len(), 128);
        let other = "00".repeat(32);
        assert!(super::signature(b"", &text, &other).is_err());
        assert!(super::signature(b"", "", &public).is_err());
        fs::remove_dir_all(folder).unwrap();
    }
}
