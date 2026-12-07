//! The Laravel Rust side produces every fixture, and its own output reads back, so the plain
//! `cargo test` run (without PHP) exercises the generator too.

use cognate_compat::fixtures::{Cookies, Encryption, Hashing, Keys, Sessions, read_json};
use cognate_compat::generate::generate;

#[tokio::test]
async fn the_generator_writes_every_fixture() {
    let out = tempfile::tempdir().unwrap();

    generate(out.path()).await.unwrap();

    let encryption: Encryption = read_json(&out.path().join("encryption.json")).unwrap();
    let cookies: Cookies = read_json(&out.path().join("cookies.json")).unwrap();
    let hashing: Hashing = read_json(&out.path().join("hashing.json")).unwrap();
    let sessions: Sessions = read_json(&out.path().join("sessions.json")).unwrap();

    assert_eq!(encryption.producer.framework, "laravel-rust");
    assert_eq!(encryption.strings.len(), 4 * 6 + 1);
    assert_eq!(cookies.cookies.len(), 4);
    assert!(
        hashing
            .hashes
            .iter()
            .any(|case| case.hash.starts_with("$2y$12$"))
    );
    assert_eq!(sessions.sessions.len(), 2);
    for session in &sessions.sessions {
        assert!(
            out.path()
                .join(&session.directory)
                .join(&session.id)
                .is_file()
        );
    }

    // Rust reads back what Rust wrote.
    let encrypter = laravel::crypt::Encrypter::new(
        &Keys::load().aes256.current,
        laravel::crypt::Cipher::Aes256Cbc,
    )
    .unwrap();
    let case = encryption
        .strings
        .iter()
        .find(|case| case.name == "aes-256-cbc/utf8")
        .unwrap();
    assert_eq!(
        encrypter.decrypt_string(&case.payload).unwrap(),
        case.plaintext
    );
}
