//! The package matrix, end to end: every package the example's PHP app installs, called from Rust
//! through the generated adapters (`adapter_call`) or forwarded (`http_forward`), against the
//! running PHP app (`examples/packages/e2e.sh` starts it and sets `COGNATE_BRIDGE_E2E_PHP_URL`). Without
//! that variable, the tests pass without doing anything.

use std::collections::BTreeMap;
use std::time::Duration;

use laravel::config::Env;
use laravel::testing::prelude::*;
use packages_example::php;
use cognate::{BridgeConfig, HttpBridge, PhpBridge, PhpUserData, Upload};
use serde_json::json;

fn php_url() -> Option<String> {
    let url = std::env::var("COGNATE_BRIDGE_E2E_PHP_URL")
        .ok()
        .filter(|url| !url.is_empty());
    if url.is_none() {
        eprintln!("COGNATE_BRIDGE_E2E_PHP_URL isn't set: run examples/packages/e2e.sh");
    }
    url
}

fn app_key() -> String {
    std::env::var("APP_KEY").expect("e2e.sh exports the example's test APP_KEY")
}

fn bridge(url: &str) -> HttpBridge {
    let mut config = BridgeConfig::new(url);
    config.timeout = Duration::from_secs(25);
    HttpBridge::new(config, &app_key()).unwrap()
}

/// The seeded users (database/seeders/DatabaseSeeder.php): Ada (1) and Bob (2, a reader).
fn user(id: i64) -> PhpUserData {
    serde_json::from_value(json!({ "type": "user", "id": id })).unwrap()
}

#[tokio::test]
async fn maatwebsite_excel_exports_and_imports() {
    let Some(url) = php_url() else { return };
    let bridge = bridge(&url);

    let export = php::excel(&bridge).export_users(None).await.unwrap();
    assert_eq!(export.name, "users.xlsx");
    let bytes = export.bytes().await.unwrap();
    assert!(bytes.starts_with(b"PK\x03\x04"), "an xlsx is a zip");
    assert!(
        bytes
            .windows(b"xl/worksheets/sheet1.xml".len())
            .any(|window| window == b"xl/worksheets/sheet1.xml")
    );

    let before = php::excel(&bridge).count_users().await.unwrap();
    let csv = format!(
        "name,email\nCarol Example,carol-{}@example.com\n",
        std::process::id()
    );
    php::excel(&bridge)
        .import_users(Upload::new("users.csv", "text/csv", csv.into_bytes()))
        .await
        .unwrap();
    assert_eq!(php::excel(&bridge).count_users().await.unwrap(), before + 1);
}

#[tokio::test]
async fn barryvdh_dompdf_renders_a_pdf() {
    let Some(url) = php_url() else { return };

    let pdf = php::pdf(&bridge(&url))
        .invoice(BTreeMap::from([
            ("number".to_owned(), "2026-001".to_owned()),
            ("customer".to_owned(), "Ada Example".to_owned()),
            ("total".to_owned(), "42.00".to_owned()),
        ]))
        .await
        .unwrap();

    assert_eq!(
        (pdf.name.as_str(), pdf.content_type.as_str()),
        ("invoice.pdf", "application/pdf")
    );
    assert!(pdf.bytes().await.unwrap().starts_with(b"%PDF-"));
}

#[tokio::test]
async fn intervention_image_resizes_an_upload() {
    let Some(url) = php_url() else { return };

    let thumbnail = php::image(&bridge(&url))
        .thumbnail(Upload::new("photo.png", "image/png", png(4, 2)), Some(2))
        .await
        .unwrap();

    assert_eq!(thumbnail.content_type, "image/png");
    let bytes = thumbnail.bytes().await.unwrap();
    assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
    let width = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
    let height = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
    assert_eq!((width, height), (2, 1), "scaled to a width of 2");
}

#[tokio::test]
async fn spatie_permission_roles_and_the_gate() {
    let Some(url) = php_url() else { return };
    let bridge = bridge(&url);
    let permission = php::permission(&bridge);

    permission
        .assign_role(php::UserRef::new(1), "editor")
        .await
        .unwrap();
    assert!(
        permission
            .has_permission(php::UserRef::new(1), "edit articles")
            .await
            .unwrap()
    );
    assert!(
        !permission
            .has_permission(php::UserRef::new(2), "edit articles")
            .await
            .unwrap()
    );

    // `acting_as`: Laravel's Gate, which the package feeds, sees the user the call names.
    assert!(
        php::permission(&bridge)
            .acting_as(&user(1))
            .can("edit articles")
            .await
            .unwrap()
    );
    assert!(
        !php::permission(&bridge)
            .acting_as(&user(2))
            .can("edit articles")
            .await
            .unwrap()
    );
    // Without a user, the client refuses, and so does PHP.
    assert!(php::permission(&bridge).can("edit articles").await.is_err());
    let error = bridge
        .call("permission", "can", json!({ "ability": "edit articles" }))
        .await
        .unwrap_err();
    assert_eq!(
        (error.status(), error.code()),
        (Some(401), Some("unauthenticated"))
    );
}

#[tokio::test]
async fn spatie_activitylog_records_the_acting_user() {
    let Some(url) = php_url() else { return };
    let bridge = bridge(&url);

    let logged = php::activity(&bridge)
        .acting_as(&user(1))
        .log("exported the users")
        .await
        .unwrap();
    assert_eq!(logged.description, "exported the users");
    assert_eq!(
        (logged.causer_type.as_deref(), logged.causer_id),
        (Some("user"), Some(1))
    );

    let anonymous = php::activity(&bridge).log("a guest call").await.unwrap();
    assert_eq!((anonymous.causer_type, anonymous.causer_id), (None, None));
}

#[tokio::test]
async fn laravel_socialite_builds_the_redirect() {
    let Some(url) = php_url() else { return };

    let target = php::socialite(&bridge(&url))
        .redirect_url("github")
        .await
        .unwrap();
    assert!(
        target.starts_with("https://github.com/login/oauth/authorize?client_id=example-client-id"),
        "{target}"
    );

    // The package's own route, forwarded: its state goes into PHP's session.
    let app = packages_example::configure()
        .replace_env(Env::from_iter([
            ("APP_KEY".to_owned(), app_key()),
            ("APP_ENV".to_owned(), "testing".to_owned()),
            (
                "SESSION_COOKIE".to_owned(),
                "packages_rust_session".to_owned(),
            ),
            ("COGNATE_BRIDGE_URL".to_owned(), url.clone()),
            ("COGNATE_BRIDGE_TIMEOUT".to_owned(), "25".to_owned()),
            ("COGNATE_BRIDGE_FORWARD".to_owned(), "/auth".to_owned()),
        ]))
        .create();
    let response = app.get("/auth/github/redirect").await;
    response.assert_status(302);
    let location = response.headers()["location"].to_str().unwrap().to_owned();
    assert!(
        location.starts_with("https://github.com/login/oauth/authorize?")
            && location.contains("state="),
        "{location}"
    );
    assert!(
        response
            .headers()
            .get_all("set-cookie")
            .iter()
            .any(|cookie| cookie
                .to_str()
                .unwrap()
                .starts_with("packages_php_session="))
    );
}

/// A `width` x `height` PNG (RGBA, stored deflate blocks), made here so the test needs no image
/// crate.
fn png(width: u32, height: u32) -> Vec<u8> {
    let mut raw = Vec::new();
    for y in 0..height {
        raw.push(0);
        for x in 0..width {
            raw.extend_from_slice(&[(x * 60) as u8, (y * 120) as u8, 200, 255]);
        }
    }
    let mut zlib = vec![0x78, 0x01];
    let length = u16::try_from(raw.len()).unwrap();
    zlib.push(1);
    zlib.extend_from_slice(&length.to_le_bytes());
    zlib.extend_from_slice(&(!length).to_le_bytes());
    zlib.extend_from_slice(&raw);
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut header = Vec::new();
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    header.extend_from_slice(&[8, 6, 0, 0, 0]);

    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    for (kind, data) in [
        (&b"IHDR"[..], header),
        (&b"IDAT"[..], zlib),
        (&b"IEND"[..], Vec::new()),
    ] {
        png.extend_from_slice(&u32::try_from(data.len()).unwrap().to_be_bytes());
        let mut chunk = kind.to_vec();
        chunk.extend_from_slice(&data);
        png.extend_from_slice(&chunk);
        png.extend_from_slice(&crc32(&chunk).to_be_bytes());
    }
    png
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for byte in data {
        a = (a + u32::from(*byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    (b << 16) | a
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for byte in data {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}
