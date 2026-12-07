//! Laravel PHP produced, Laravel Rust consumes: the fixtures in `compat/fixtures/php`, written by
//! `php compat/php/cognate-compat.php generate`.
//!
//! Each test pins today's behaviour. A test named `..._known_incompatibility` passes while the
//! incompatibility exists; if an upstream release removes it, the test fails and `docs/compat.md`
//! needs the good news.

use std::fs;
use std::path::Path;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use cognate_compat::app;
use cognate_compat::fixtures::{
    Cookies, Encryption, Hashing, Keys, PHP_USER_KEY, RUST_USER_KEY, SESSION_COOKIE, Sessions,
    StoredSession, cookie_pair, fixtures_dir, read_json,
};
use laravel::Application;
use laravel::crypt::{Cipher, Encrypter};
use laravel::testing::{MakesHttpRequests, TestResponse};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

fn php<T: DeserializeOwned>(file: &str) -> T {
    read_json(&fixtures_dir("php").join(file)).unwrap_or_else(|error| {
        panic!("{error}\nrun `php compat/php/cognate-compat.php generate` first")
    })
}

/// An application with the cipher's `APP_KEY` and `APP_PREVIOUS_KEYS`, as a Laravel Rust app
/// sharing the PHP app's `.env` would have.
fn application(cipher: &str) -> Application {
    app::application(app::env(Keys::load().for_cipher(cipher), cipher), None)
}

fn envelope(payload: &str) -> Map<String, Value> {
    let json = BASE64.decode(payload).expect("the payload is base64");
    serde_json::from_slice(&json).expect("the payload is a JSON object")
}

#[tokio::test]
async fn encrypt_string_payloads_from_php_decrypt_in_rust() {
    let fixtures: Encryption = php("encryption.json");
    let keys = Keys::load();
    assert!(fixtures.strings.len() >= 24, "every cipher has its cases");

    for case in &fixtures.strings {
        let app = application(&case.cipher);
        let decrypted = app
            .scope(async || laravel::crypt::decrypt_string(&case.payload))
            .await
            .unwrap_or_else(|error| panic!("{}: {error}", case.name));
        assert_eq!(decrypted, case.plaintext, "{}", case.name);

        // The same through an explicit Encrypter with only the key that encrypted the payload.
        let pair = keys.for_cipher(&case.cipher);
        let key = if case.key == "current" {
            &pair.current
        } else {
            &pair.previous
        };
        let cipher: Cipher = case.cipher.parse().unwrap();
        let encrypter = Encrypter::new(key, cipher).unwrap();
        assert_eq!(
            encrypter.decrypt_string(&case.payload).unwrap(),
            case.plaintext,
            "{}",
            case.name
        );
    }
}

#[test]
fn envelopes_have_the_same_shape_on_both_sides() {
    let fixtures: Encryption = php("encryption.json");
    let keys = Keys::load();

    for cipher_name in cognate_compat::fixtures::CIPHERS {
        let case = fixtures
            .strings
            .iter()
            .find(|case| case.cipher == cipher_name && case.key == "current")
            .unwrap();
        let cipher: Cipher = cipher_name.parse().unwrap();
        let rust_payload = Encrypter::new(&keys.for_cipher(cipher_name).current, cipher)
            .unwrap()
            .encrypt_string(&case.plaintext)
            .unwrap();
        let (php, rust) = (envelope(&case.payload), envelope(&rust_payload));

        let keys_of = |envelope: &Map<String, Value>| envelope.keys().cloned().collect::<Vec<_>>();
        assert_eq!(
            keys_of(&php),
            ["iv", "value", "mac", "tag"],
            "{cipher_name}"
        );
        assert_eq!(keys_of(&php), keys_of(&rust), "{cipher_name}");

        let aead = cipher_name.ends_with("gcm");
        for envelope in [&php, &rust] {
            let mac = envelope["mac"].as_str().unwrap();
            let tag = envelope["tag"].as_str().unwrap();
            if aead {
                assert_eq!(mac, "", "{cipher_name}: GCM has no MAC");
                assert_eq!(
                    BASE64.decode(tag).unwrap().len(),
                    16,
                    "{cipher_name}: 16-byte tag"
                );
            } else {
                assert_eq!(mac.len(), 64, "{cipher_name}: hex HMAC-SHA256");
                assert!(
                    mac.bytes()
                        .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
                );
                assert_eq!(tag, "", "{cipher_name}: CBC has no tag");
            }
        }
    }
}

#[tokio::test]
async fn php_encrypt_with_serialize_is_a_known_incompatibility() {
    let fixtures: Encryption = php("encryption.json");
    let app = application("aes-256-cbc");
    let cases: Vec<_> = fixtures
        .values
        .iter()
        .filter(|case| case.format == "php-serialize")
        .collect();
    assert_eq!(cases.len(), 2, "an array and a string");

    for case in cases {
        let (plaintext, as_json) = app
            .scope(async || {
                (
                    laravel::crypt::decrypt_string(&case.payload),
                    laravel::crypt::decrypt::<Value>(&case.payload),
                )
            })
            .await;

        // The key and the envelope are fine; the plaintext is PHP serialize() output, not JSON.
        let plaintext = plaintext.unwrap_or_else(|error| panic!("{}: {error}", case.name));
        assert!(
            plaintext.starts_with("s:") || plaintext.starts_with("a:"),
            "{}: expected PHP serialize() output, got {plaintext}",
            case.name
        );
        assert!(
            as_json.is_err(),
            "{}: crypt::decrypt() can't parse serialize() output",
            case.name
        );
    }
}

#[tokio::test]
async fn php_encrypt_string_of_json_decrypts_as_a_value() {
    let fixtures: Encryption = php("encryption.json");
    let app = application("aes-256-cbc");
    let cases: Vec<_> = fixtures
        .values
        .iter()
        .filter(|case| case.format == "json")
        .collect();
    assert!(!cases.is_empty());

    for case in cases {
        let value = app
            .scope(async || laravel::crypt::decrypt::<Value>(&case.payload))
            .await
            .unwrap_or_else(|error| panic!("{}: {error}", case.name));
        assert_eq!(value, case.value, "{}", case.name);
    }
}

async fn send_cookie(app: &Application, name: &str, value: &str) -> TestResponse {
    app.get("/cookies")
        .header("cookie", format!("{name}={value}"))
        .await
}

#[tokio::test]
async fn encrypted_cookies_from_php_decrypt_in_rust() {
    let fixtures: Cookies = php("cookies.json");
    let app = application("aes-256-cbc");
    assert_eq!(
        fixtures.cookies.len(),
        4,
        "two cookies, from the current and the previous key"
    );
    assert!(
        fixtures
            .cookies
            .iter()
            .any(|cookie| cookie.key == "previous")
    );

    for cookie in &fixtures.cookies {
        let (name, value) = cookie_pair(&cookie.set_cookie);
        let response = send_cookie(&app, name, value).await;
        assert_eq!(
            response.json()[name],
            Value::String(cookie.value.clone()),
            "{name} ({} key)",
            cookie.key
        );
    }
}

#[tokio::test]
async fn php_cookie_values_are_bound_to_their_names() {
    let fixtures: Cookies = php("cookies.json");
    let theme = fixtures
        .cookies
        .iter()
        .find(|cookie| cookie.name == "theme" && cookie.key == "current")
        .unwrap();
    let (_, value) = cookie_pair(&theme.set_cookie);

    let response = send_cookie(&application("aes-256-cbc"), "locale", value).await;

    assert_eq!(response.json()["locale"], Value::Null);
}

#[tokio::test]
async fn bcrypt_hashes_from_php_verify_in_rust() {
    let fixtures: Hashing = php("hashing.json");
    let bcrypt: Vec<_> = fixtures
        .hashes
        .iter()
        .filter(|case| case.algorithm == "bcrypt")
        .collect();
    assert!(bcrypt.iter().any(|case| case.rounds == Some(10)));
    assert!(bcrypt.iter().any(|case| case.rounds == Some(12)));

    for case in bcrypt {
        assert!(
            case.hash.starts_with("$2y$"),
            "{}: Laravel PHP writes $2y$",
            case.name
        );
        assert!(
            laravel::hash::check(&case.password, &case.hash).await,
            "{}",
            case.name
        );
        assert!(
            !laravel::hash::check("wrong password", &case.hash).await,
            "{}",
            case.name
        );
    }
}

#[tokio::test]
async fn needs_rehash_follows_bcrypt_rounds() {
    let fixtures: Hashing = php("hashing.json");
    let mut env = app::env(&Keys::load().aes256, "aes-256-cbc");
    env.push(("BCRYPT_ROUNDS".into(), "12".into()));
    let app = app::application(env, None);
    let bcrypt: Vec<_> = fixtures
        .hashes
        .iter()
        .filter(|case| case.algorithm == "bcrypt")
        .collect();
    assert_eq!(bcrypt.len(), 4);

    for case in bcrypt {
        let needs_rehash = app
            .scope(async || laravel::hash::needs_rehash(&case.hash))
            .await;
        assert_eq!(needs_rehash, case.rounds != Some(12), "{}", case.name);
    }
}

#[tokio::test]
async fn long_passwords_verify_but_rust_refuses_to_hash_them() {
    let fixtures: Hashing = php("hashing.json");
    let case = fixtures
        .hashes
        .iter()
        .find(|case| case.name == "bcrypt-10-long-password")
        .unwrap();
    assert!(case.password.len() > laravel::hash::MAX_PASSWORD_BYTES);

    // bcrypt only uses the first 72 bytes, on both sides.
    assert!(laravel::hash::check(&case.password, &case.hash).await);
    assert!(
        laravel::hash::check(
            &case.password[..laravel::hash::MAX_PASSWORD_BYTES],
            &case.hash
        )
        .await
    );

    // Laravel PHP hashed it without complaint; Laravel Rust's make() refuses (a 422 error).
    let app = application("aes-256-cbc");
    let made = app
        .scope(async || laravel::hash::make(&case.password).await)
        .await;
    assert!(made.is_err());
}

#[tokio::test]
async fn argon2_hashes_are_a_known_incompatibility() {
    let fixtures: Hashing = php("hashing.json");
    let argon: Vec<_> = fixtures
        .hashes
        .iter()
        .filter(|case| case.algorithm.starts_with("argon2"))
        .collect();
    assert!(!argon.is_empty(), "the PHP fixtures include Argon2 hashes");

    for case in argon {
        // Laravel Rust hashes with bcrypt only: an Argon2 hash never matches.
        assert!(
            !laravel::hash::check(&case.password, &case.hash).await,
            "{}",
            case.name
        );
    }
}

/// A Laravel Rust app with the `file` session driver over a copy of the PHP session file, so the
/// driver sees a fresh modification time and the fixture stays untouched.
struct SharedSessionStore {
    directory: tempfile::TempDir,
    app: Application,
}

impl SharedSessionStore {
    fn new(session: &StoredSession, encrypt: bool) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let source = fixtures_dir("php")
            .join(&session.directory)
            .join(&session.id);
        fs::copy(&source, directory.path().join(&session.id))
            .unwrap_or_else(|error| panic!("{}: {error}", source.display()));

        let mut env = app::env(&Keys::load().aes256, "aes-256-cbc");
        env.push(("SESSION_DRIVER".into(), "file".into()));
        env.push(("SESSION_ENCRYPT".into(), encrypt.to_string()));
        let app = app::application(env, Some(directory.path().to_path_buf()));

        Self { directory, app }
    }

    /// Send the PHP app's session cookie to the Rust app; returns the session's ID and data.
    async fn visit(&self, session: &StoredSession) -> (String, Map<String, Value>) {
        let (name, value) = cookie_pair(&session.set_cookie);
        assert_eq!(name, SESSION_COOKIE);

        let response = self
            .app
            .get("/session")
            .header("cookie", format!("{name}={value}"))
            .await;
        assert_eq!(response.status(), 200);
        let json = response.json();

        (
            json["id"].as_str().unwrap().to_owned(),
            json["attributes"].as_object().unwrap().clone(),
        )
    }

    fn stored(&self, id: &str) -> String {
        fs::read_to_string(self.directory.path().join(id)).unwrap()
    }
}

fn php_session(variant: &str) -> StoredSession {
    let fixtures: Sessions = php("sessions.json");
    fixtures
        .sessions
        .into_iter()
        .find(|session| session.variant == variant)
        .unwrap_or_else(|| panic!("no `{variant}` session in the PHP fixtures"))
}

fn keys_of(attributes: &Map<String, Value>) -> Vec<&str> {
    attributes.keys().map(String::as_str).collect()
}

#[tokio::test]
async fn php_session_cookies_carry_the_session_id_to_rust() {
    for variant in ["php", "json", "json-encrypted"] {
        let session = php_session(variant);
        let store = SharedSessionStore::new(&session, session.encrypted);

        let (id, _) = store.visit(&session).await;

        assert_eq!(
            id, session.id,
            "{variant}: the cookie decrypts to the PHP session's ID"
        );
    }
}

#[tokio::test]
async fn php_serialized_sessions_are_a_known_incompatibility() {
    let session = php_session("php");
    let store = SharedSessionStore::new(&session, false);
    assert!(
        store.stored(&session.id).starts_with("a:"),
        "the PHP payload is serialize() output"
    );

    let (_, attributes) = store.visit(&session).await;

    // Laravel Rust can't decode the payload, starts an empty session under the same ID...
    assert_eq!(keys_of(&attributes), ["_token"]);
    assert_ne!(attributes["_token"], session.attributes["_token"]);

    // ...and saves it over the PHP session: the PHP data (and login) is gone for both apps.
    let stored: Map<String, Value> = serde_json::from_str(&store.stored(&session.id)).unwrap();
    assert!(!stored.contains_key("theme"));
    assert!(!stored.contains_key(PHP_USER_KEY));
}

#[tokio::test]
async fn php_json_sessions_load_in_rust_but_the_login_does_not() {
    let session = php_session("json");
    let store = SharedSessionStore::new(&session, false);

    let (_, attributes) = store.visit(&session).await;

    assert_eq!(attributes["theme"], "dark");
    assert_eq!(attributes["cart"], session.attributes["cart"]);
    assert_eq!(
        attributes["_token"], session.attributes["_token"],
        "the CSRF token carries over"
    );
    assert_eq!(
        attributes["_previous"]["url"],
        session.attributes["_previous"]["url"]
    );

    // The flash message from the PHP request is there for this request, with the same
    // bookkeeping, and expires when Rust saves the session, as it would in PHP.
    assert_eq!(attributes["status"], "Saved!");
    assert_eq!(attributes["_flash"], session.attributes["_flash"]);

    // Laravel PHP's guard key means nothing to Laravel Rust, whose guard reads `_auth.web`.
    assert_eq!(attributes[PHP_USER_KEY], session.user_id);
    assert!(
        !attributes.contains_key("_auth"),
        "no {RUST_USER_KEY}: the Rust app sees a guest"
    );

    // Rust keeps the PHP keys it doesn't know when it saves the session back.
    let stored: Map<String, Value> = serde_json::from_str(&store.stored(&session.id)).unwrap();
    assert_eq!(stored[PHP_USER_KEY], session.user_id);
    assert!(!stored.contains_key("status"), "the flash message expired");
}

#[tokio::test]
async fn php_encrypted_sessions_are_a_known_incompatibility() {
    let session = php_session("json-encrypted");
    let store = SharedSessionStore::new(&session, true);

    // Laravel PHP's EncryptedStore encrypts serialize()d data (Encrypter::encrypt with its default
    // $serialize = true), so even the `json` serialization decrypts to `s:N:"{...}";`.
    let stored = store.stored(&session.id);
    let plaintext = Encrypter::new(&Keys::load().aes256.current, Cipher::Aes256Cbc)
        .unwrap()
        .decrypt_string(&stored)
        .unwrap();
    assert!(plaintext.starts_with("s:"), "{plaintext}");

    let (_, attributes) = store.visit(&session).await;

    assert_eq!(keys_of(&attributes), ["_token"]);
}

#[test]
fn php_fixtures_name_their_producer() {
    let fixtures: Encryption = php("encryption.json");

    assert_eq!(fixtures.producer.side, "php");
    assert!(Path::new(&fixtures_dir("php")).join("sessions").is_dir());
}
