//! Writes the Laravel Rust fixtures that the PHP harness verifies.
//!
//! Every value is produced by Laravel Rust's own public API: `Encrypter` and the application-level
//! `laravel::crypt` functions, `laravel::hash::make`, and requests through the `web` middleware
//! group of a [test application](crate::app), whose `Set-Cookie` headers and session files are
//! recorded as they are.

use std::fs;
use std::path::Path;

use laravel::crypt::{Cipher, Encrypter};
use laravel::testing::MakesHttpRequests;
use serde_json::{Value, json};

use crate::app::{self, COOKIE_NAMES, COOKIE_VALUES, USER_ID};
use crate::fixtures::{
    BoxError, CIPHERS, Cookies, EncryptedCookie, EncryptedString, EncryptedValue, Encryption,
    Hashing, KeyPair, Keys, PasswordHashCase, Producer, RUST_USER_KEY, SESSION_COOKIE, Sessions,
    StoredSession, is_session_id, write_json,
};

/// The plaintexts every cipher encrypts, by case name. PHP's harness uses the same ones.
pub const PLAINTEXTS: [(&str, &str); 5] = [
    ("ascii", "Hello from Laravel"),
    ("utf8", "Türkçe: ğüşıöç İĞÜŞÖÇ, emoji 🚀"),
    ("empty", ""),
    ("json-like", r#"{"a":"b/c","d":[1,2]}"#),
    ("long", LONG_TEXT),
];

/// 1 KiB of text, to cross many AES blocks.
const LONG_TEXT: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\
0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\
0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\
0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\
0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\
0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\
0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\
0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\
0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\
0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\
0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\
0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\
0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\
0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\
0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\
0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

/// The passwords the hashing fixtures use.
pub const PASSWORD: &str = "correct horse battery staple";
pub const UNICODE_PASSWORD: &str = "Türkçe parola ğüşıöç";

/// The `laravel-rust` version this crate was built against, from `Cargo.lock`.
pub const LARAVEL_RUST_VERSION: &str = env!("COGNATE_COMPAT_LARAVEL_RUST_VERSION");

fn producer() -> Producer {
    Producer {
        side: "rust".into(),
        framework: "laravel-rust".into(),
        version: LARAVEL_RUST_VERSION.into(),
        runtime: env!("COGNATE_COMPAT_RUSTC_VERSION").into(),
    }
}

/// Write every Rust fixture into `out` (normally `compat/fixtures/rust`).
///
/// # Errors
///
/// Fails when a value can't be produced or a file can't be written.
pub async fn generate(out: &Path) -> Result<(), BoxError> {
    let keys = Keys::load();
    fs::create_dir_all(out)?;

    write_json(&out.join("encryption.json"), &encryption(&keys).await?)?;
    write_json(&out.join("cookies.json"), &cookies(&keys).await?)?;
    write_json(&out.join("hashing.json"), &hashing(&keys).await?)?;
    write_json(&out.join("sessions.json"), &sessions(&keys, out).await?)?;

    Ok(())
}

async fn encryption(keys: &Keys) -> Result<Encryption, BoxError> {
    let mut strings = Vec::new();

    for cipher_name in CIPHERS {
        let cipher: Cipher = cipher_name.parse()?;
        let pair = keys.for_cipher(cipher_name);
        let current = Encrypter::new(&pair.current, cipher)?;

        for (name, plaintext) in PLAINTEXTS {
            strings.push(EncryptedString {
                name: format!("{cipher_name}/{name}"),
                cipher: cipher_name.into(),
                key: "current".into(),
                plaintext: plaintext.into(),
                payload: current.encrypt_string(plaintext)?,
            });
        }

        // A payload from before a key rotation: encrypted with what is now the previous key.
        let previous = Encrypter::new(&pair.previous, cipher)?;
        strings.push(EncryptedString {
            name: format!("{cipher_name}/rotated"),
            cipher: cipher_name.into(),
            key: "previous".into(),
            plaintext: "encrypted before the key rotation".into(),
            payload: previous.encrypt_string("encrypted before the key rotation")?,
        });
    }

    // The application-level helpers, which read APP_KEY and APP_CIPHER.
    let app = app::application(app::env(&keys.aes256, "aes-256-cbc"), None);
    let (app_string, values) = app
        .scope(async || -> laravel::Result<(String, Vec<EncryptedValue>)> {
            let string =
                laravel::crypt::encrypt_string("encrypted by laravel::crypt::encrypt_string")?;
            let value = json!({ "user_id": 42, "roles": ["admin", "editor"] });
            let values = vec![
                EncryptedValue {
                    name: "app/encrypt-object".into(),
                    cipher: "aes-256-cbc".into(),
                    format: "json".into(),
                    payload: laravel::crypt::encrypt(&value)?,
                    value,
                },
                EncryptedValue {
                    name: "app/encrypt-string".into(),
                    cipher: "aes-256-cbc".into(),
                    format: "json".into(),
                    payload: laravel::crypt::encrypt("hello")?,
                    value: json!("hello"),
                },
            ];
            Ok((string, values))
        })
        .await?;
    strings.push(EncryptedString {
        name: "app/encrypt_string".into(),
        cipher: "aes-256-cbc".into(),
        key: "current".into(),
        plaintext: "encrypted by laravel::crypt::encrypt_string".into(),
        payload: app_string,
    });

    Ok(Encryption {
        producer: producer(),
        strings,
        values,
    })
}

async fn cookies(keys: &Keys) -> Result<Cookies, BoxError> {
    let mut cookies = Vec::new();

    // Cookies from the current key, and from an application that still had the previous key.
    let before_rotation = KeyPair {
        current: keys.aes256.previous.clone(),
        previous: String::new(),
    };
    for (key, pair) in [("current", &keys.aes256), ("previous", &before_rotation)] {
        let mut env = app::env(pair, "aes-256-cbc");
        env.retain(|(name, value)| name != "APP_PREVIOUS_KEYS" || !value.is_empty());
        let app = app::application(env, None);
        let response = app.get("/cookies/set").await;

        for (name, value) in COOKIE_NAMES.iter().zip(COOKIE_VALUES) {
            let set_cookie = response
                .headers()
                .get_all("set-cookie")
                .iter()
                .filter_map(|header| header.to_str().ok())
                .find(|header| header.starts_with(&format!("{name}=")))
                .ok_or_else(|| format!("the response didn't set the `{name}` cookie"))?;

            cookies.push(EncryptedCookie {
                name: (*name).into(),
                value: value.into(),
                key: key.into(),
                set_cookie: set_cookie.into(),
            });
        }
    }

    Ok(Cookies {
        producer: producer(),
        cookies,
    })
}

async fn hashing(keys: &Keys) -> Result<Hashing, BoxError> {
    let mut hashes = Vec::new();

    for rounds in [12, 10] {
        let mut env = app::env(&keys.aes256, "aes-256-cbc");
        env.push(("BCRYPT_ROUNDS".into(), rounds.to_string()));
        let app = app::application(env, None);

        let passwords: &[(&str, &str)] = if rounds == 12 {
            &[
                ("bcrypt-12", PASSWORD),
                ("bcrypt-12-unicode", UNICODE_PASSWORD),
            ]
        } else {
            &[("bcrypt-10", PASSWORD)]
        };

        for (name, password) in passwords {
            let hash = app
                .scope(async || laravel::hash::make(password).await)
                .await?;
            hashes.push(PasswordHashCase {
                name: (*name).into(),
                algorithm: "bcrypt".into(),
                rounds: Some(rounds),
                password: (*password).into(),
                hash: hash.into_string(),
            });
        }
    }

    // Not Laravel Rust: what the plain `bcrypt` crate writes by default, as other Rust code might.
    hashes.push(PasswordHashCase {
        name: "bcrypt-crate-2b".into(),
        algorithm: "bcrypt".into(),
        rounds: Some(10),
        password: PASSWORD.into(),
        hash: bcrypt::hash(PASSWORD, 10)?,
    });

    Ok(Hashing {
        producer: producer(),
        hashes,
    })
}

async fn sessions(keys: &Keys, out: &Path) -> Result<Sessions, BoxError> {
    let mut sessions = Vec::new();

    for (variant, encrypted) in [("json", false), ("json-encrypted", true)] {
        let store = tempfile::tempdir()?;
        let mut env = app::env(&keys.aes256, "aes-256-cbc");
        env.push(("SESSION_DRIVER".into(), "file".into()));
        env.push(("SESSION_ENCRYPT".into(), encrypted.to_string()));
        let app = app::application(env, Some(store.path().to_path_buf()));

        let response = app.get("/session/write").await;
        let id = response.json()["id"]
            .as_str()
            .ok_or("the session route didn't report an ID")?
            .to_owned();
        let set_cookie = response
            .headers()
            .get_all("set-cookie")
            .iter()
            .filter_map(|header| header.to_str().ok())
            .find(|header| header.starts_with(&format!("{SESSION_COOKIE}=")))
            .ok_or("the response didn't set the session cookie")?
            .to_owned();

        let payload = fs::read_to_string(store.path().join(&id))?;
        let json = if encrypted {
            Encrypter::new(&keys.aes256.current, Cipher::Aes256Cbc)?.decrypt_string(&payload)?
        } else {
            payload.clone()
        };
        let attributes: Value = serde_json::from_str(&json)?;

        let directory = format!("sessions/{variant}");
        let target = out.join(&directory);
        replace_session_files(&target, &id, &payload)?;

        sessions.push(StoredSession {
            variant: variant.into(),
            serialization: "json".into(),
            encrypted,
            directory,
            id,
            set_cookie,
            attributes,
            user_id: json!(USER_ID),
            user_key: RUST_USER_KEY.into(),
        });
    }

    Ok(Sessions {
        producer: producer(),
        sessions,
    })
}

/// Put a session file in a fixture directory, removing the session files (and only those) that an
/// earlier run left there.
fn replace_session_files(directory: &Path, id: &str, payload: &str) -> Result<(), BoxError> {
    fs::create_dir_all(directory)?;
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        if entry.file_type()?.is_file() && is_session_id(&entry.file_name().to_string_lossy()) {
            fs::remove_file(entry.path())?;
        }
    }
    fs::write(directory.join(id), payload)?;

    Ok(())
}
