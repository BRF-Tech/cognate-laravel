//! The fixture files both sides of the kit read and write.
//!
//! Each side writes its fixtures under `compat/fixtures/<side>/`: `encryption.json`,
//! `cookies.json`, `hashing.json`, `sessions.json`, and the session files under `sessions/`
//! (`php/` also `session-ids.json`: what becomes of an ID no live session has).
//! The PHP harness (`compat/php/cognate-compat.php`) writes `php/` and verifies `rust/`; this
//! crate writes `rust/` and its tests verify `php/`.

use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The error type of the kit's fallible helpers. `laravel::Error` converts into it.
pub type BoxError = Box<dyn Error + Send + Sync>;

/// The ciphers Laravel PHP and Laravel Rust both support, by their `APP_CIPHER` names.
pub const CIPHERS: [&str; 4] = ["aes-256-cbc", "aes-128-cbc", "aes-256-gcm", "aes-128-gcm"];

/// The session cookie name both sides use in the fixtures (Laravel PHP's default for an app named
/// "Laravel").
pub const SESSION_COOKIE: &str = "laravel_session";

/// The session key where Laravel PHP's `SessionGuard` for the `web` guard keeps the user ID:
/// `'login_web_'.sha1(Illuminate\Auth\SessionGuard::class)`.
pub const PHP_USER_KEY: &str = "login_web_59ba36addc2b2f9401580f014c7f58ea4e30989d";

/// The session key where Laravel Rust's session guard keeps the user ID (`USER_ID_KEY` in
/// `laravel-rust-http`, which the umbrella crate doesn't re-export).
pub const RUST_USER_KEY: &str = "_auth.web.id";

/// The kit's `compat/` directory: `COGNATE_COMPAT_DIR`, or the one in this repository.
#[must_use]
pub fn compat_dir() -> PathBuf {
    match std::env::var_os("COGNATE_COMPAT_DIR") {
        Some(dir) => PathBuf::from(dir),
        None => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../compat"),
    }
}

/// The fixtures one side wrote: `compat/fixtures/php` or `compat/fixtures/rust`.
#[must_use]
pub fn fixtures_dir(side: &str) -> PathBuf {
    compat_dir().join("fixtures").join(side)
}

/// Read a JSON file.
///
/// # Errors
///
/// Fails when the file can't be read or isn't the expected JSON.
pub fn read_json<T: DeserializeOwned>(path: &Path) -> Result<T, BoxError> {
    let text = fs::read_to_string(path)
        .map_err(|error| format!("couldn't read {}: {error}", path.display()))?;

    Ok(serde_json::from_str(&text)
        .map_err(|error| format!("{} isn't a valid fixture: {error}", path.display()))?)
}

/// Write a JSON file, pretty-printed and ending with a newline.
///
/// # Errors
///
/// Fails when the file can't be written.
pub fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), BoxError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut json = serde_json::to_string_pretty(value)?;
    json.push('\n');
    fs::write(path, json)?;

    Ok(())
}

/// A current key and the previous key it replaced, as `APP_KEY` and `APP_PREVIOUS_KEYS` hold them.
#[derive(Debug, Clone, Deserialize)]
pub struct KeyPair {
    pub current: String,
    pub previous: String,
}

/// The test-only keys in `compat/keys.json`.
#[derive(Debug, Clone, Deserialize)]
pub struct Keys {
    #[serde(rename = "aes-256")]
    pub aes256: KeyPair,
    #[serde(rename = "aes-128")]
    pub aes128: KeyPair,
}

impl Keys {
    /// Load `compat/keys.json`.
    ///
    /// # Panics
    ///
    /// Panics when the file is missing or invalid.
    #[must_use]
    pub fn load() -> Self {
        read_json(&compat_dir().join("keys.json")).unwrap_or_else(|error| panic!("{error}"))
    }

    /// The keys for a cipher: the AES-128 keys for the `aes-128-*` ciphers, else the AES-256 keys.
    #[must_use]
    pub fn for_cipher(&self, cipher: &str) -> &KeyPair {
        if cipher.starts_with("aes-128") {
            &self.aes128
        } else {
            &self.aes256
        }
    }
}

/// Which framework produced a fixture file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Producer {
    /// `php` or `rust`.
    pub side: String,
    /// The framework package, such as `illuminate/encryption` or `laravel-rust`.
    pub framework: String,
    /// The framework's version.
    pub version: String,
    /// The language runtime, such as `PHP 8.4.15` or `rustc 1.100.1`.
    pub runtime: String,
}

/// `encryption.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Encryption {
    pub producer: Producer,
    /// Strings encrypted without serialization: PHP `encryptString`, Rust `encrypt_string`.
    pub strings: Vec<EncryptedString>,
    /// Values encrypted with serialization: PHP `encrypt` (PHP `serialize`), Rust `encrypt` (JSON).
    pub values: Vec<EncryptedValue>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EncryptedString {
    pub name: String,
    pub cipher: String,
    /// `current` or `previous`: the key of the cipher's pair that encrypted the payload.
    pub key: String,
    pub plaintext: String,
    pub payload: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EncryptedValue {
    pub name: String,
    pub cipher: String,
    /// How the value was serialized before encryption: `php-serialize` or `json`.
    pub format: String,
    pub value: Value,
    pub payload: String,
}

/// `cookies.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Cookies {
    pub producer: Producer,
    pub cookies: Vec<EncryptedCookie>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EncryptedCookie {
    pub name: String,
    /// The value the application set, before `EncryptCookies` encrypted it.
    pub value: String,
    /// `current` or `previous`: the AES-256 key the producing application had as `APP_KEY`.
    pub key: String,
    /// The `Set-Cookie` header the framework sent.
    pub set_cookie: String,
}

/// `hashing.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Hashing {
    pub producer: Producer,
    pub hashes: Vec<PasswordHashCase>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PasswordHashCase {
    pub name: String,
    /// `bcrypt`, `argon2i` or `argon2id`.
    pub algorithm: String,
    /// The bcrypt cost, for bcrypt hashes.
    pub rounds: Option<u32>,
    pub password: String,
    pub hash: String,
}

/// `sessions.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Sessions {
    pub producer: Producer,
    pub sessions: Vec<StoredSession>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredSession {
    /// `php`, `json` or `json-encrypted`.
    pub variant: String,
    /// The producer's payload serialization: `php` or `json`.
    pub serialization: String,
    /// Whether the producer encrypted the payload (`SESSION_ENCRYPT` / `EncryptedStore`).
    pub encrypted: bool,
    /// The directory, relative to the producer's fixtures directory, that holds the session file
    /// named by the ID, as the `file` driver stores it.
    pub directory: String,
    pub id: String,
    /// The `Set-Cookie` header of the session cookie, which `EncryptCookies` encrypted.
    pub set_cookie: String,
    /// The session data as the producer saved it.
    pub attributes: Value,
    /// The logged-in user's ID.
    pub user_id: Value,
    /// The session key where the producer's guard keeps the user ID.
    pub user_key: String,
}

/// The `name=value` pair of a `Set-Cookie` header, as a browser sends it back in a `Cookie` header.
///
/// # Panics
///
/// Panics when the header has no `=`.
#[must_use]
pub fn cookie_pair(set_cookie: &str) -> (&str, &str) {
    let pair = set_cookie.split(';').next().unwrap_or_default().trim();

    pair.split_once('=')
        .unwrap_or_else(|| panic!("`{set_cookie}` isn't a Set-Cookie header"))
}

/// Whether a file name is a session ID, as both frameworks generate them: 40 ASCII letters and
/// digits.
#[must_use]
pub fn is_session_id(name: &str) -> bool {
    name.len() == 40 && name.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cookie_pairs_are_the_part_before_the_attributes() {
        assert_eq!(
            cookie_pair("theme=eyJpdiI6%3D; path=/; httponly; samesite=lax"),
            ("theme", "eyJpdiI6%3D")
        );
    }

    #[test]
    fn session_ids_are_forty_letters_and_digits() {
        assert!(is_session_id(&"a1".repeat(20)));
        assert!(!is_session_id(&"a1".repeat(19)));
        assert!(!is_session_id(&format!("{}-", "a".repeat(39))));
    }

    #[test]
    fn keys_load_for_every_cipher() {
        let keys = Keys::load();
        for cipher in CIPHERS {
            assert!(keys.for_cipher(cipher).current.starts_with("base64:"));
        }
    }
}
