//! The generator against the example app's real schema (written by `php artisan cognate:schema`
//! in examples/medialibrary/php): the output must match the golden file byte for byte, and the
//! golden file must compile and work against the `cognate` crate.
//!
//! After a deliberate change to the generator or to the example's PHP signatures, write the
//! files again: `COGNATE_UPDATE_GOLDEN=1 cargo test -p cognate-bridge-gen --test golden`.

use std::sync::Mutex;

use cognate::{BridgeFuture, CallOptions, PhpBridge};
use serde_json::{Value, json};

#[rustfmt::skip]
#[path = "fixtures/medialibrary.rs"]
mod generated;

const SCHEMA: &str = include_str!("fixtures/medialibrary.schema.json");
const GOLDEN: &str = include_str!("fixtures/medialibrary.rs");

fn schema() -> Value {
    cognate_bridge_gen::unwrap_schema(serde_json::from_str(SCHEMA).expect("the fixture is JSON"))
}

#[test]
fn the_generated_module_matches_the_golden_file() {
    let code = cognate_bridge_gen::generate(&schema()).unwrap();

    if std::env::var_os("COGNATE_UPDATE_GOLDEN").is_some() {
        std::fs::write(
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/fixtures/medialibrary.rs"
            ),
            &code,
        )
        .unwrap();
        return;
    }
    assert!(
        GOLDEN.replace("\r\n", "\n") == code,
        "the generator's output changed; if that's intended, run COGNATE_UPDATE_GOLDEN=1 cargo test -p cognate-bridge-gen --test golden"
    );
}

#[test]
fn rust_and_php_compute_the_same_digest() {
    let schema = schema();

    assert_eq!(
        schema["digest"].as_str(),
        Some(cognate_bridge_gen::digest(&schema).as_str())
    );
    assert_eq!(
        generated::SCHEMA_DIGEST,
        cognate_bridge_gen::digest(&schema)
    );
}

/// Records each call, and answers like the example's PHP app.
#[derive(Default)]
struct Recorder {
    calls: Mutex<Vec<(String, String, Value, CallOptions)>>,
}

impl PhpBridge for Recorder {
    fn call_with<'a>(
        &'a self,
        service: &'a str,
        method: &'a str,
        args: Value,
        options: CallOptions,
    ) -> BridgeFuture<'a, Value> {
        self.calls.lock().unwrap().push((
            service.to_owned(),
            method.to_owned(),
            args.clone(),
            options,
        ));
        let media = json!({
            "id": 1,
            "uuid": "8d7c5c1e-0d8e-4c55-9d43-1f6d6f8d2b10",
            "owner": { "type": "post", "id": 3 },
            "collection": "attachments",
            "fileName": "notes.txt",
            "mimeType": "text/plain",
            "size": 24,
            "generatedConversions": {},
            "createdAt": "2026-12-02T10:00:00.000+00:00",
        });
        Box::pin(async move {
            Ok(match (service, method) {
                ("media", "add") => media,
                ("media", "list") => json!([media]),
                ("diagnostics", "echo") => args["sample"].clone(),
                _ => Value::Null,
            })
        })
    }
}

#[tokio::test]
async fn generated_clients_send_named_arguments_and_decode_results() {
    let recorder = Recorder::default();

    let media = generated::media(&recorder)
        .add(
            generated::PostRef::new(3),
            "notes.txt",
            Some("attachments".to_owned()),
        )
        .await
        .unwrap();
    assert_eq!(media.owner, generated::PostRef::new(3));
    assert_eq!(media.file_name, "notes.txt");
    assert_eq!(media.mime_type.as_deref(), Some("text/plain"));

    let listed = generated::media(&recorder)
        .list(generated::PostRef::new(3), None)
        .await
        .unwrap();
    assert_eq!(listed, vec![media]);

    let calls = recorder.calls.lock().unwrap();
    let (service, method, args, options) = &calls[0];
    assert_eq!((service.as_str(), method.as_str()), ("media", "add"));
    assert_eq!(
        args,
        &json!({ "post": { "type": "post", "id": 3 }, "path": "notes.txt", "collection": "attachments" })
    );
    assert_eq!(options.schema.as_deref(), Some(generated::SCHEMA_DIGEST));
    assert!(!options.idempotent, "media.add isn't idempotent");

    let (_, _, args, options) = &calls[1];
    assert_eq!(
        args,
        &json!({ "post": { "type": "post", "id": 3 } }),
        "a None argument is left out"
    );
    assert!(options.idempotent, "media.list is idempotent");
}

#[tokio::test]
async fn enums_dates_lists_and_maps_round_trip() {
    let recorder = Recorder::default();
    let sample = generated::Sample {
        title: "Merhaba".to_owned(),
        visibility: generated::Visibility::Unlisted,
        priority: generated::Priority::High,
        numbers: vec![1, 2],
        labels: [("tr".to_owned(), "Merhaba".to_owned())]
            .into_iter()
            .collect(),
        history: vec![generated::Priority::Low],
        ratio: 0.5,
        pinned: true,
        published_at: Some("2026-12-02T10:00:00.000+00:00".to_owned()),
        note: None,
    };

    let echoed = generated::diagnostics(&recorder)
        .echo(sample.clone())
        .await
        .unwrap();

    assert_eq!(echoed, sample);
    let calls = recorder.calls.lock().unwrap();
    assert_eq!(calls[0].2["sample"]["visibility"], json!("unlisted"));
    assert_eq!(calls[0].2["sample"]["priority"], json!(3));
    assert_eq!(
        calls[0].2["sample"]["publishedAt"],
        json!("2026-12-02T10:00:00.000+00:00")
    );
    assert!(
        calls[0].2["sample"].get("note").is_none(),
        "an optional None property is left out"
    );
    assert_eq!(
        generated::Priority::from_value(2),
        Some(generated::Priority::Normal)
    );
    assert_eq!(generated::Priority::from_value(9), None);
}

#[test]
fn model_references_refuse_another_models_alias() {
    let error = serde_json::from_value::<generated::PostRef>(json!({ "type": "user", "id": 3 }))
        .unwrap_err();

    assert!(
        error.to_string().contains("expected a `post` reference"),
        "{error}"
    );
}
