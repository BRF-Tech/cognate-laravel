//! Routes of the example's Laravel Rust app.
//!
//! - `POST /posts/{post}/media` writes the upload to the inbox both apps share, attaches it with
//!   `media.add` (medialibrary on the PHP side), and reads the `media` row it wrote back from the
//!   shared database.
//! - `GET /posts/{post}/media` lists a post's media through `media.list`.
//! - `GET /me` (in the `web` group, whose `EncryptCookies` decrypts the PHP session cookie) and
//!   `GET /api/me` (no middleware: the cookie stays encrypted) answer who is logged in to the PHP
//!   app, through `PhpUser`.
//! - `adapter_call`: `POST /posts/{post}/photos` attaches an upload through the adapter generated
//!   from `cognate/bridge-adapters.json` (`medialibrary.addMedia`).
//! - `http_forward`: every path under `COGNATE_BRIDGE_FORWARD` (`/panel`, Livewire's endpoints)
//!   goes to the PHP app whole, with `cognate::forward_routes`.
//! - `tenant_context`: `/tenants/{domain}/notes` resolves a stancl/tenancy tenant by domain and
//!   reads and writes its notes in it; `/tenants/{domain}/panel/tenant` forwards in it.
//! - `acting_as`: `POST /posts/{post}/title` renames a post as the user logged in to PHP, and
//!   PHP's PostPolicy decides.
//! - Files: `POST /files/{name}/inspect` sends the body to PHP as an uploaded file;
//!   `GET /exports/{name}` downloads a file PHP makes.
//! - Queued calls: `POST /jobs/increment/{counter}` puts `diagnostics.increment` on PHP's queue.
//! - Callbacks: `POST /_cognate-bridge/callback/{name}` takes the PHP app's signed callbacks
//!   (`media.converted`, the `cognate.job` outcomes, `example.ping`) and records each in the
//!   shared database's `rust_callbacks` table; `GET /callbacks/{name}` lists them.

use std::path::PathBuf;

use laravel::container::Inject;
use laravel::db::{self, col};
use laravel::foundation::ApplicationBuilder;
use laravel::http::Json;
use laravel::routing::{Params, Router};
use laravel::validation::Valid;
use cognate::{
    BridgeConfig, Callback, Callbacks, DispatchOptions, ForwardContexts, PhpBridge,
    PhpBridgeServiceProvider, PhpUser,
};
use serde::Serialize;
use serde_json::{Value, json};

/// The generated clients: `cargo cognate bridge generate --schema ... --out src/php`.
#[rustfmt::skip]
pub mod php;
/// The textkit Go package, served by a Go package host (go/bridge/peertest): the typed client
/// `cargo cognate bridge generate` wrote from the host's schema.
#[rustfmt::skip]
pub mod textkit;

/// The application, before `create` or `run`.
pub fn configure() -> ApplicationBuilder {
    laravel::Application::configure()
        .with_providers(|providers| {
            providers.add(PhpBridgeServiceProvider::expecting(php::SCHEMA_DIGEST));
        })
        .with_routing(|routing, config| {
            routing.web(|route| {
                route.get("/me", me);
            });
            routing.routes(routes);
            // Outside the `web` group, so the browser's cookies reach PHP as they are.
            let forwarded = config.section::<BridgeConfig>().forward.clone();
            routing.routes(move |route| cognate::forward_routes(route, &forwarded));
            // Outside the `web` group too: PHP sends no session and no CSRF token.
            routing.routes(cognate::callback_routes(config, callbacks()));
        })
}

/// The callbacks this app accepts from the PHP app. Each is recorded in `rust_callbacks`.
pub fn callbacks() -> Callbacks {
    Callbacks::new()
        .on("media.converted", record)
        .on("example.ping", record)
        .on_job(|_outcome, callback| record(callback))
}

async fn record(callback: Callback) -> laravel::Result<Value> {
    let name = callback.name.clone();
    let id = callback.id.clone();
    let data = callback.data.to_string();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs() as i64);
    db::query!(
        "INSERT INTO rust_callbacks (name, callback_id, data, received_at) VALUES ({name}, {id}, {data}, {now})"
    )
    .insert()
    .await?;

    Ok(json!({ "recorded": true }))
}

fn routes(route: &mut Router) {
    route.get("/api/me", me);
    route.post("/posts/{post}/media", attach);
    route.get("/posts/{post}/media", list);
    route.post("/posts/{post}/photos", attach_photo);
    route.post("/tenants/{domain}/notes", add_note);
    route.get("/tenants/{domain}/notes", notes);
    route.any("/tenants/{domain}/panel/tenant", forward_in_tenant);
    route.post("/posts/{post}/title", rename);
    route.post("/files/{name}/inspect", inspect);
    route.get("/exports/{name}", export);
    route.post("/jobs/increment/{counter}", queue_increment);
    route.get("/callbacks/{name}", received);
    route.post("/textkit/record/{mode}", textkit_record);
}

/// The bridge to the Go package host that serves textkit (`go/bridge/peertest`), signed for its
/// audience: `HttpBridge::peer(config, app_key, cognate::protocol::AUDIENCE_GO)`. The app
/// registers it (`app.instance(TextkitHost(bridge))`) when it uses the package.
pub struct TextkitHost(pub cognate::HttpBridge);

/// Calls textkit's `record`, a package call that writes the host's database (`db: write`),
/// outside a database transaction (`mode` `outside`) or inside one (`inside`), where the client
/// refuses to send it: the route answers 500, as if the call had failed here.
async fn textkit_record(
    host: Inject<TextkitHost>,
    Params(mode): Params<String>,
) -> laravel::Result<Json<Value>> {
    let client = textkit::textkit(&host.0);
    let total = if mode == "inside" {
        db::transaction(async |_| Ok::<_, laravel::Error>(client.record("note").await?)).await?
    } else {
        client.record("note").await?
    };

    Ok(Json(json!({ "total": total })))
}

/// A callback this app recorded.
#[derive(Debug, Serialize, db::FromRow)]
struct Received {
    callback_id: String,
    data: String,
    received_at: i64,
}

/// The callbacks recorded under a name, oldest first: `{id, data, received_at}`.
async fn received(Params(name): Params<String>) -> laravel::Result<Json<Vec<Value>>> {
    let rows: Vec<Received> = db::table("rust_callbacks")
        .filter(col("name").eq(name))
        .order_by("id")
        .get()
        .await?;

    Ok(Json(
        rows.into_iter()
            .map(|row| {
                json!({
                    "id": row.callback_id,
                    "data": serde_json::from_str::<Value>(&row.data).unwrap_or(Value::Null),
                    "received_at": row.received_at,
                })
            })
            .collect(),
    ))
}

/// A post's new title.
#[laravel::input]
#[validate(anyone)]
struct Title {
    #[validate(required, max_length(200))]
    title: String,
}

/// Rename a post as the user logged in to PHP (`acting_as`): PHP's PostPolicy lets only the
/// author do it, so another user gets 403 and a guest 401.
async fn rename(
    bridge: Inject<dyn PhpBridge>,
    user: PhpUser,
    Params(post): Params<i64>,
    Valid(input): Valid<Title>,
) -> laravel::Result<Json<Value>> {
    let title = php::account(&*bridge)
        .acting_as(&user)
        .rename_post(php::PostRef::new(post), input.title)
        .await
        .map_err(|error| match error.status() {
            Some(403) => laravel::abort(403),
            _ => error.into(),
        })?;

    Ok(Json(json!({ "title": title, "by": user.id })))
}

/// Send the request's body to PHP as an uploaded file, and answer what PHP saw.
async fn inspect(
    bridge: Inject<dyn PhpBridge>,
    Params(name): Params<String>,
    body: laravel::axum::body::Bytes,
) -> laravel::Result<Json<php::FileInfo>> {
    let file = cognate::Upload::new(name, "text/plain", body);
    let info = php::files(&*bridge)
        .inspect(file, Some("from rust".to_owned()))
        .await?;

    Ok(Json(info))
}

/// A file PHP makes, streamed to the browser.
async fn export(
    bridge: Inject<dyn PhpBridge>,
    Params(name): Params<String>,
) -> laravel::Result<laravel::axum::response::Response> {
    let download = php::files(&*bridge)
        .export(
            name,
            vec!["made in PHP".to_owned(), "sent by Rust".to_owned()],
        )
        .await?;

    Ok(download.into_response())
}

/// Put `diagnostics.increment` on PHP's queue; the outcome comes back as a callback.
async fn queue_increment(
    bridge: Inject<dyn PhpBridge>,
    Params(counter): Params<String>,
) -> laravel::Result<Json<Value>> {
    let job = bridge
        .dispatch(
            "diagnostics",
            "increment",
            json!({ "name": counter }),
            DispatchOptions::new().schema(php::SCHEMA_DIGEST),
        )
        .await?;

    Ok(Json(json!({ "job": job.job, "replayed": job.replayed })))
}

/// The user logged in to the PHP app.
async fn me(user: PhpUser) -> Json<Value> {
    Json(json!({
        "type": user.model_type,
        "id": user.id,
        "name": user.attribute::<String>("name"),
        "email": user.attribute::<String>("email"),
    }))
}

/// An upload: a plain file name (no directory, no leading dot) and its text.
#[laravel::input]
#[validate(anyone)]
struct Upload {
    #[validate(required, max_length(100), regex(r"\A[A-Za-z0-9_][A-Za-z0-9._-]*\z"))]
    name: String,
    #[validate(max_length(65536))]
    content: String,
}

/// The `media` row medialibrary wrote, read straight from the shared database.
#[derive(Debug, Serialize, db::FromRow)]
struct MediaRow {
    id: i64,
    model_type: String,
    model_id: i64,
    collection_name: String,
    file_name: String,
    mime_type: Option<String>,
    disk: String,
    size: i64,
}

/// Attach an upload to a post: write it to the inbox, let medialibrary take it, read the row.
async fn attach(
    bridge: Inject<dyn PhpBridge>,
    Params(post): Params<i64>,
    Valid(upload): Valid<Upload>,
) -> laravel::Result<Json<Value>> {
    std::fs::write(inbox().join(&upload.name), upload.content.as_bytes())?;

    let media = php::media(&*bridge)
        .add(
            php::PostRef::new(post),
            upload.name,
            Some("attachments".to_owned()),
        )
        .await?;
    let row: Option<MediaRow> = db::table("media")
        .filter(col("id").eq(media.id))
        .first()
        .await?;

    Ok(Json(json!({ "media": media, "row": row })))
}

/// A post's media, through the PHP app.
async fn list(
    bridge: Inject<dyn PhpBridge>,
    Params(post): Params<i64>,
) -> laravel::Result<Json<Vec<php::MediaDto>>> {
    let media = php::media(&*bridge)
        .list(php::PostRef::new(post), Some("attachments".to_owned()))
        .await?;

    Ok(Json(media))
}

/// Attach an upload through the generated adapter (`adapter_call`): the same medialibrary call a
/// PHP controller made, `$post->addMedia($file)->toMediaCollection('photos')`.
async fn attach_photo(
    bridge: Inject<dyn PhpBridge>,
    Params(post): Params<i64>,
    Valid(upload): Valid<Upload>,
) -> laravel::Result<Json<php::AddedMedia>> {
    std::fs::write(inbox().join(&upload.name), upload.content.as_bytes())?;

    let media = php::medialibrary(&*bridge)
        .add_media(
            php::PostRef::new(post),
            upload.name,
            Some("photos".to_owned()),
        )
        .await?;

    Ok(Json(media))
}

/// A note's text.
#[laravel::input]
#[validate(anyone)]
struct Note {
    #[validate(required, max_length(200))]
    body: String,
}

/// The tenant a domain belongs to, resolved by the PHP app (stancl/tenancy), or 404.
async fn tenant(bridge: &dyn PhpBridge, domain: &str) -> laravel::Result<cognate::PhpContext> {
    bridge
        .resolve_context("tenant", "domain", domain)
        .await?
        .ok_or_else(|| laravel::abort(404))
}

/// Add a note in a tenant (`tenant_context`): PHP runs `notes.add` between
/// `tenancy()->initialize()` and `end()`, so it writes to the tenant's database.
async fn add_note(
    bridge: Inject<dyn PhpBridge>,
    Params(domain): Params<String>,
    Valid(note): Valid<Note>,
) -> laravel::Result<Json<Value>> {
    let tenant = tenant(&*bridge, &domain).await?;
    let tenant_bridge = bridge.in_context(&tenant);
    let id = php::notes(&tenant_bridge).add(note.body).await?;

    Ok(Json(json!({ "tenant": tenant, "id": id })))
}

/// A tenant's notes.
async fn notes(
    bridge: Inject<dyn PhpBridge>,
    Params(domain): Params<String>,
) -> laravel::Result<Json<Value>> {
    let tenant = tenant(&*bridge, &domain).await?;
    let tenant_bridge = bridge.in_context(&tenant);
    let notes = php::notes(&tenant_bridge).all().await?;
    let current = php::notes(&tenant_bridge).tenant().await?;

    Ok(Json(json!({ "tenant": current, "notes": notes })))
}

/// Forward `/panel/tenant` to PHP in a tenant: the forwarded request carries the context in its
/// signed envelope.
async fn forward_in_tenant(
    bridge: Inject<dyn PhpBridge>,
    Params(domain): Params<String>,
    request: laravel::axum::extract::Request,
) -> laravel::Result<laravel::axum::response::Response> {
    let tenant = tenant(&*bridge, &domain).await?;
    let mut request = cognate::forward::from_laravel(request);
    *request.uri_mut() = laravel::axum::http::Uri::from_static("/panel/tenant");
    request
        .extensions_mut()
        .insert(ForwardContexts([(tenant.name, tenant.id)].into()));

    let response = bridge.forward(request).await?;
    Ok(response.map(laravel::axum::body::Body::new))
}

/// The directory both apps share for uploads (`MEDIA_EXAMPLE_INBOX`, the PHP app's
/// `media-example.inbox`).
fn inbox() -> PathBuf {
    std::env::var_os("MEDIA_EXAMPLE_INBOX")
        .map_or_else(|| PathBuf::from("../php/storage/app/inbox"), PathBuf::from)
}
